// SPDX-License-Identifier: LGPL-2.1-only

use std::borrow::Cow;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use rnscripter::NsaArchive;

pub type HostResult<T> = Result<T, Box<dyn std::error::Error>>;

pub struct GameFiles {
    root: PathBuf,
    archives: Vec<Vec<u8>>,
}

impl GameFiles {
    pub fn open(root: &Path) -> HostResult<Self> {
        let root = root.canonicalize()?;
        let mut archives = Vec::new();
        for index in 0..=9 {
            let name = if index == 0 {
                "arc.nsa".to_owned()
            } else {
                format!("arc{index}.nsa")
            };
            if let Some(path) = find_file(&root, &name)? {
                archives.push(fs::read(path)?);
            }
        }
        Ok(Self { root, archives })
    }

    pub fn script(&self) -> HostResult<(PathBuf, Vec<u8>)> {
        for name in ["0.txt", "00.txt", "nscript.dat"] {
            if let Some(path) = find_file(&self.root, name)? {
                return Ok((path.clone(), fs::read(path)?));
            }
        }
        Err("no 0.txt, 00.txt, or nscript.dat in the game folder".into())
    }

    pub fn assets(&self) -> HostResult<Assets<'_>> {
        let archives = self
            .archives
            .iter()
            .map(|bytes| NsaArchive::parse(bytes))
            .collect::<Result<_, _>>()?;
        Ok(Assets {
            root: &self.root,
            archives,
        })
    }
}

pub struct Assets<'a> {
    root: &'a Path,
    archives: Vec<NsaArchive<'a>>,
}

impl Assets<'_> {
    pub fn read(&self, path: &str) -> HostResult<Cow<'_, [u8]>> {
        if let Some(full) = find_file(self.root, path)? {
            return Ok(Cow::Owned(fs::read(full)?));
        }
        for archive in &self.archives {
            if let Some(bytes) = archive.decode(path)? {
                return Ok(bytes);
            }
        }
        Err(format!("game asset {path:?} is missing").into())
    }
}

fn find_file(root: &Path, name: &str) -> io::Result<Option<PathBuf>> {
    let normalized = name.replace('\\', "/");
    let mut current = root.to_owned();
    let mut found = false;
    for part in Path::new(&normalized).components() {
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
    Ok((found && current.is_file()).then_some(current))
}
