// SPDX-License-Identifier: LGPL-2.1-only

use std::borrow::Cow;
use std::cell::RefCell;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use rnscripter::{Input, Ns2Archive, NsaArchive, SarArchive, Vm, Yield};

#[cfg(feature = "desktop-io")]
#[path = "host_clock.rs"]
mod clock;
#[cfg(feature = "desktop-io")]
#[path = "host_saves.rs"]
mod saves;

#[cfg(feature = "desktop-io")]
pub use clock::local_time;
#[cfg(feature = "desktop-io")]
pub use saves::Saves;

pub type HostResult<T> = Result<T, Box<dyn std::error::Error>>;

#[path = "host_screenshot.rs"]
mod screenshot;
pub use screenshot::Screenshot;

pub enum AssetRequest {
    Exists(String),
    Image(String),
    ReadCsv(String),
    WriteCsv { path: String, bytes: Vec<u8> },
}

impl AssetRequest {
    pub fn from_yield(request: Yield<'_>) -> Option<Self> {
        match request {
            Yield::FileExists(path) => Some(Self::Exists(path.to_owned())),
            Yield::ImageAccess(path) => Some(Self::Image(path.to_owned())),
            Yield::ReadCsv(path) => Some(Self::ReadCsv(path.to_owned())),
            Yield::WriteCsv { path, bytes } => Some(Self::WriteCsv {
                path: path.to_owned(),
                bytes: bytes.to_owned(),
            }),
            _ => None,
        }
    }
}

/// Desktop resource access for one game directory and its packed assets.
pub struct Assets {
    root: PathBuf,
    archives: Vec<PackedArchive>,
    script_nsa: RefCell<ScriptNsa>,
    default_sar: Option<Rc<SarArchive>>,
    script_sar: RefCell<ScriptSar>,
}

enum PackedArchive {
    Nsa(NsaArchive<'static>),
    Ns2(Ns2Archive<'static>),
}

#[derive(Default)]
struct ScriptNsa {
    directory: String,
    archives: Option<Vec<PackedArchive>>,
}

#[derive(Default)]
struct ScriptSar {
    paths: Vec<String>,
    archives: Vec<(String, Rc<SarArchive>)>,
}

impl Assets {
    pub fn open(root: &Path) -> HostResult<Self> {
        let root = root.canonicalize()?;
        let archives = read_packed_archives(&root)?;
        let default_sar = find_file(&root, "arc.sar")?
            .map(|path| read_sar(&path))
            .transpose()?;
        Ok(Self {
            root,
            archives,
            script_nsa: RefCell::new(ScriptNsa::default()),
            default_sar,
            script_sar: RefCell::new(ScriptSar::default()),
        })
    }

    pub fn sync_archives(&self, nsa_directory: &str, sar_paths: &[String]) -> HostResult<bool> {
        let nsa_changed = self.sync_nsa(nsa_directory)?;
        let sar_changed = self.sync_sar(sar_paths)?;
        Ok(nsa_changed || sar_changed)
    }

    fn sync_nsa(&self, directory: &str) -> HostResult<bool> {
        let mut script = self.script_nsa.borrow_mut();
        if script.directory == directory {
            return Ok(false);
        }
        let normalized = directory.replace('\\', "/");
        let relative = Path::new(&normalized);
        if normalized.contains([':', '\0'])
            || relative
                .components()
                .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
        {
            return Err("NSA directory must be inside the game directory".into());
        }
        let archives = if relative.components().all(|part| part == Component::CurDir) {
            None
        } else {
            Some(match find_path(&self.root, relative)? {
                Some(path) if path.is_dir() => read_packed_archives(&path)?,
                _ => Vec::new(),
            })
        };
        script.directory = directory.to_owned();
        script.archives = archives;
        Ok(true)
    }

    pub fn sync_sar(&self, paths: &[String]) -> HostResult<bool> {
        let mut script = self.script_sar.borrow_mut();
        if script.paths == paths {
            return Ok(false);
        }
        let mut archives = Vec::new();
        for name in paths {
            let previous = script.archives.iter().find(|(path, _)| path == name);
            let archive = if let Some((_, archive)) = previous {
                Some(Rc::clone(archive))
            } else if name.eq_ignore_ascii_case("arc.sar") {
                self.default_sar.clone()
            } else {
                find_file(&self.root, name)?
                    .map(|path| read_sar(&path))
                    .transpose()?
            };
            if let Some(archive) = archive {
                archives.push((name.clone(), archive));
            } else {
                eprintln!("SAR archive {name:?} is missing");
            }
        }
        script.paths = paths.to_owned();
        script.archives = archives;
        Ok(true)
    }

    pub fn complete(&self, request: AssetRequest, vm: &mut Vm<'_>) -> HostResult<Option<Input>> {
        match request {
            AssetRequest::Exists(path) => Ok(Some(Input::FileExists(self.exists(&path)?))),
            AssetRequest::Image(path) => Ok(Some(Input::ImageAccessed(
                self.read(&path).is_ok_and(|bytes| !bytes.is_empty()),
            ))),
            AssetRequest::ReadCsv(path) => {
                vm.provide_csv(&self.read(&path)?)?;
                Ok(None)
            }
            AssetRequest::WriteCsv { path, bytes } => {
                self.write_csv(&path, &bytes)?;
                Ok(Some(Input::Advance))
            }
        }
    }

    fn write_csv(&self, path: &str, bytes: &[u8]) -> HostResult<()> {
        let relative = path.replace('\\', "/");
        let relative = Path::new(&relative);
        let target = find_file(&self.root, path)?.unwrap_or_else(|| self.root.join(relative));
        let name = target.file_name().ok_or("CSV path needs a filename")?;
        let parent = target
            .parent()
            .ok_or("CSV path has no parent")?
            .canonicalize()?;
        if !parent.starts_with(&self.root) || parent.join(name) == self.root {
            return Err("CSV destination must be inside the game directory".into());
        }
        write_atomic(&parent.join(name), bytes)?;
        Ok(())
    }

    fn write_screenshot(&self, path: &str, bytes: &[u8]) -> HostResult<()> {
        let normalized = path.replace('\\', "/");
        let relative = Path::new(&normalized);
        let name = relative
            .file_name()
            .ok_or("screenshot path needs a filename")?;
        if normalized.contains([':', '\0'])
            || relative
                .components()
                .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
        {
            return Err("screenshot destination must be inside the game directory".into());
        }
        let mut directory = self.root.clone();
        for part in relative
            .parent()
            .expect("relative filename has a parent")
            .components()
        {
            let Component::Normal(part) = part else {
                continue;
            };
            directory = match find_path(&directory, Path::new(part))? {
                Some(existing) if existing.is_dir() => existing,
                Some(_) => return Err("screenshot parent is not a directory".into()),
                None => {
                    let pending = directory.join(part);
                    match fs::create_dir(&pending) {
                        Ok(()) => {}
                        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(error.into()),
                    }
                    pending.canonicalize()?
                }
            };
            if !directory.starts_with(&self.root) {
                return Err("screenshot destination must be inside the game directory".into());
            }
        }
        let target =
            find_path(&directory, Path::new(name))?.unwrap_or_else(|| directory.join(name));
        write_atomic(&target, bytes)?;
        Ok(())
    }

    fn exists(&self, path: &str) -> HostResult<bool> {
        if let Some(full) = find_file(&self.root, path)? {
            let metadata = fs::metadata(full)?;
            if metadata.is_file() && metadata.len() != 0 {
                return Ok(true);
            }
        }
        let script = self.script_sar.borrow();
        let present = |bytes: Option<&[u8]>| bytes.is_some_and(|bytes| !bytes.is_empty());
        if script.paths.is_empty() {
            let active = self.script_nsa.borrow();
            let archives = active.archives.as_deref().unwrap_or(&self.archives);
            Ok(archives.iter().any(|archive| match archive {
                PackedArchive::Nsa(archive) => archive.contains_nonempty(path),
                PackedArchive::Ns2(archive) => present(archive.read(path)),
            }) || present(
                self.default_sar
                    .as_ref()
                    .and_then(|archive| archive.read(path)),
            ))
        } else {
            Ok(script
                .archives
                .iter()
                .any(|(_, archive)| present(archive.read(path))))
        }
    }

    pub fn read(&self, path: &str) -> HostResult<Cow<'_, [u8]>> {
        if let Some(full) = find_file(&self.root, path)? {
            return Ok(Cow::Owned(fs::read(full)?));
        }
        let script = self.script_sar.borrow();
        if script.paths.is_empty() {
            let active = self.script_nsa.borrow();
            if let Some(archives) = &active.archives {
                if let Some(bytes) = read_packed(archives, path)? {
                    return Ok(Cow::Owned(bytes.into_owned()));
                }
            } else if let Some(bytes) = read_packed(&self.archives, path)? {
                return Ok(bytes);
            }
            if let Some(bytes) = self
                .default_sar
                .as_ref()
                .and_then(|archive| archive.read(path))
            {
                return Ok(Cow::Borrowed(bytes));
            }
        } else {
            for (_, archive) in &script.archives {
                if let Some(bytes) = archive.read(path) {
                    return Ok(Cow::Owned(bytes.to_vec()));
                }
            }
        }
        Err(format!("game asset {path:?} is missing").into())
    }
}

fn read_packed_archives(root: &Path) -> HostResult<Vec<PackedArchive>> {
    let mut archives = Vec::new();
    for index in 0..100 {
        let Some(path) = find_file(root, &format!("{index:02}.ns2"))? else {
            break;
        };
        archives.push(PackedArchive::Ns2(Ns2Archive::from_owned(fs::read(path)?)?));
    }
    if archives.is_empty() {
        for index in 0..=9 {
            let name = if index == 0 {
                "arc.nsa".to_owned()
            } else {
                format!("arc{index}.nsa")
            };
            if let Some(path) = find_file(root, &name)? {
                archives.push(PackedArchive::Nsa(NsaArchive::from_owned(fs::read(path)?)?));
            }
        }
    }
    Ok(archives)
}

fn read_packed<'a>(archives: &'a [PackedArchive], path: &str) -> HostResult<Option<Cow<'a, [u8]>>> {
    for archive in archives {
        let bytes = match archive {
            PackedArchive::Nsa(archive) => archive.decode(path)?,
            PackedArchive::Ns2(archive) => archive.read(path).map(Cow::Borrowed),
        };
        if bytes.is_some() {
            return Ok(bytes);
        }
    }
    Ok(None)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = path.with_file_name(format!(".rnscripter.{}.{nonce}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn read_sar(path: &Path) -> HostResult<Rc<SarArchive>> {
    Ok(Rc::new(SarArchive::parse(fs::read(path)?)?))
}

fn find_file(root: &Path, name: &str) -> io::Result<Option<PathBuf>> {
    let normalized = name.replace('\\', "/");
    Ok(find_path(root, Path::new(&normalized))?.filter(|path| path.is_file()))
}

fn find_path(root: &Path, path: &Path) -> io::Result<Option<PathBuf>> {
    let mut current = root.to_owned();
    let mut found = false;
    for part in path.components() {
        match part {
            Component::Normal(part) => {
                let exact = current.join(part);
                if exact.exists() {
                    current = exact;
                } else if current.is_dir() {
                    let expected = part.to_string_lossy().to_lowercase();
                    let mut matches = Vec::new();
                    for candidate in fs::read_dir(&current)? {
                        let candidate = candidate?;
                        if candidate.file_name().to_string_lossy().to_lowercase() == expected {
                            matches.push(candidate.path());
                        }
                    }
                    if matches.len() > 1 {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "ambiguous game asset path",
                        ));
                    }
                    let Some(path) = matches.pop() else {
                        return Ok(None);
                    };
                    current = path;
                } else {
                    return Ok(None);
                }
                found = true;
            }
            Component::CurDir => {}
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "game asset path must be relative",
                ));
            }
        }
        if found {
            current = current.canonicalize()?;
            if !current.starts_with(root) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "game asset path escapes the game folder",
                ));
            }
        }
    }
    Ok(found.then_some(current))
}
