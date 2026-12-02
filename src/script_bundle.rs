// SPDX-License-Identifier: LGPL-2.1-only

use std::{collections::BTreeMap, error::Error, fmt};

use crate::ScriptFormat;

/// An error selecting or reading a game's script files.
#[derive(Debug)]
pub enum ScriptBundleError<E> {
    MissingEntry,
    AmbiguousName(String),
    Read(E),
}

impl<E: fmt::Display> fmt::Display for ScriptBundleError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingEntry => {
                f.write_str("no 0.utf, 0.utf.txt, 0.txt, or nscript.dat in the game folder")
            }
            Self::AmbiguousName(name) => write!(f, "ambiguous script filename {name:?}"),
            Self::Read(error) => error.fmt(f),
        }
    }
}

impl<E: Error + 'static> Error for ScriptBundleError<E> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Read(error) => Some(error),
            _ => None,
        }
    }
}

const SCRIPT_SUFFIXES: [(&str, ScriptFormat); 3] = [
    ("utf", ScriptFormat::Utf8),
    ("utf.txt", ScriptFormat::Utf8),
    ("txt", ScriptFormat::Plain),
];

fn numbered_script(name: &str) -> Option<(&str, &str, ScriptFormat)> {
    let (index, extension) = name.split_once('.')?;
    if !(1..=2).contains(&index.len()) || !index.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    SCRIPT_SUFFIXES
        .iter()
        .find(|(suffix, _)| extension.eq_ignore_ascii_case(suffix))
        .map(|&(suffix, format)| (index, suffix, format))
}

/// Whether the name identifies the first file of a numbered script bundle.
pub fn is_numbered_script_entry(name: &str) -> bool {
    numbered_script(name).is_some_and(|(index, _, _)| matches!(index, "0" | "00"))
}

/// Assemble script bytes using the names and reader supplied by the Host.
///
/// List the file names from a single game directory, with their original casing.
/// With no explicit `entry`, the loader searches for a `0` or `00` entry with
/// the `utf`, `utf.txt`, or `txt` suffix, in that order, then for `nscript.dat`.
/// Numbered scripts include parts 1 through 99 with the selected suffix in numeric
/// order, preferring the unpadded name and skipping missing parts. The bundle
/// adds a newline between parts if needed and strips UTF-8 BOMs from appended parts.
/// An `nscript.dat` entry includes `.np` patches in numeric order. Use two
/// digits for indices 0 through 99 and no padding for 100 through 9999.
/// The combined bytes retain the `NscriptDat` format.
/// A named entry is passed directly to the reader and overrides auto selection.
/// Other explicitly named scripts are read as single files.
///
/// Name matching is ASCII case insensitive. If multiple names match, the exact
/// lowercase name takes precedence. The reader receives the exact selected name.
pub fn read_script_bundle<'a, E>(
    files: impl IntoIterator<Item = &'a str>,
    entry: Option<&'a str>,
    mut read: impl FnMut(&'a str) -> Result<Vec<u8>, E>,
) -> Result<(ScriptFormat, Vec<u8>), ScriptBundleError<E>> {
    let encrypted_entry = entry.filter(|name| name.eq_ignore_ascii_case("nscript.dat"));
    if let Some(name) = entry
        && !is_numbered_script_entry(name)
        && encrypted_entry.is_none()
    {
        return read(name)
            .map(|bytes| (ScriptFormat::Plain, bytes))
            .map_err(ScriptBundleError::Read);
    }

    let mut scripts: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for name in files {
        let key = name.to_ascii_lowercase();
        if numbered_script(&key).is_some() || key == "nscript.dat" || key.ends_with(".np") {
            scripts.entry(key).or_default().push(name);
        }
    }
    let find = |expected: &str| -> Result<Option<&'a str>, ScriptBundleError<E>> {
        match scripts.get(expected).map(Vec::as_slice) {
            None => Ok(None),
            Some([name]) => Ok(Some(name)),
            Some(names) => names
                .iter()
                .copied()
                .find(|name| *name == expected)
                .map(Some)
                .ok_or_else(|| ScriptBundleError::AmbiguousName(expected.to_owned())),
        }
    };
    let first = match entry {
        Some(_) if encrypted_entry.is_some() => None,
        Some(name) => Some(name),
        None => {
            let mut first = None;
            for (suffix, _) in SCRIPT_SUFFIXES {
                first = find(&format!("0.{suffix}"))?;
                if first.is_none() {
                    first = find(&format!("00.{suffix}"))?;
                }
                if first.is_some() {
                    break;
                }
            }
            first
        }
    };
    let Some(first) = first else {
        let name = match encrypted_entry {
            Some(name) => name,
            None => find("nscript.dat")?.ok_or(ScriptBundleError::MissingEntry)?,
        };
        let mut bytes = read(name).map_err(ScriptBundleError::Read)?;
        let mut patches: Vec<_> = scripts
            .keys()
            .filter_map(|name| {
                let index = name.strip_suffix(".np")?;
                if !(2..=4).contains(&index.len())
                    || (index.len() > 2 && index.starts_with('0'))
                    || !index.bytes().all(|byte| byte.is_ascii_digit())
                {
                    return None;
                }
                Some((index.parse::<u16>().ok()?, name))
            })
            .collect();
        patches.sort_unstable();
        if !patches.is_empty() {
            // Insert LF in the encoded stream so a patch always starts on a new line.
            const ENCODED_LF: u8 = b'\n' ^ 0x84;
            bytes.push(ENCODED_LF);
            for (_, filename) in patches {
                let name = find(filename)?.expect("indexed patch filename");
                bytes.extend(read(name).map_err(ScriptBundleError::Read)?);
                bytes.push(ENCODED_LF);
            }
        }
        return Ok((ScriptFormat::NscriptDat, bytes));
    };
    let (_, suffix, format) = numbered_script(first).expect("numbered script entry");
    let mut bytes = read(first).map_err(ScriptBundleError::Read)?;
    for index in 1..100 {
        let name = match find(&format!("{index}.{suffix}"))? {
            Some(name) => Some(name),
            None if index < 10 => find(&format!("{index:02}.{suffix}"))?,
            None => None,
        };
        if let Some(name) = name {
            let part = read(name).map_err(ScriptBundleError::Read)?;
            if !bytes.is_empty() && !bytes.ends_with(b"\n") {
                bytes.push(b'\n');
            }
            bytes.extend_from_slice(part.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&part));
        }
    }
    Ok((format, bytes))
}
