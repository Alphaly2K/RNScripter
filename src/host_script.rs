// SPDX-License-Identifier: LGPL-2.1-only

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use rnscripter::ScriptFormat;

pub fn read_script(path: &Path) -> io::Result<(ScriptFormat, Vec<u8>)> {
    let directory = path.is_dir();
    let name = path.file_name().and_then(|name| name.to_str());
    let root = if directory {
        path
    } else if name.is_some_and(|name| {
        name.eq_ignore_ascii_case("0.txt") || name.eq_ignore_ascii_case("00.txt")
    }) {
        path.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
    } else {
        let format = if name.is_some_and(|name| name.eq_ignore_ascii_case("nscript.dat")) {
            ScriptFormat::NscriptDat
        } else {
            ScriptFormat::Plain
        };
        return Ok((format, fs::read(path)?));
    };

    let mut scripts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let key = name.to_ascii_lowercase();
        let numbered = key.strip_suffix(".txt").is_some_and(|stem| {
            (1..=2).contains(&stem.len()) && stem.bytes().all(|byte| byte.is_ascii_digit())
        });
        if (numbered || key == "nscript.dat") && !entry.file_type()?.is_dir() {
            scripts.entry(key).or_default().push(name);
        }
    }
    let find = |expected: &str| -> io::Result<Option<&str>> {
        let Some(names) = scripts.get(expected) else {
            return Ok(None);
        };
        if let [name] = names.as_slice() {
            return Ok(Some(name));
        }
        if let Some(name) = names.iter().find(|name| name.as_str() == expected) {
            return Ok(Some(name));
        }
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("ambiguous script filename {expected:?}"),
        ))
    };

    let mut bytes = if directory {
        let entry = match find("0.txt")? {
            Some(name) => Some(name),
            None => find("00.txt")?,
        };
        if let Some(name) = entry {
            fs::read(root.join(name))?
        } else if let Some(name) = find("nscript.dat")? {
            return Ok((ScriptFormat::NscriptDat, fs::read(root.join(name))?));
        } else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "no 0.txt, 00.txt, or nscript.dat in the game folder",
            ));
        }
    } else {
        fs::read(path)?
    };
    for index in 1..100 {
        let name = match find(&format!("{index}.txt"))? {
            Some(name) => Some(name),
            None if index < 10 => find(&format!("{index:02}.txt"))?,
            None => None,
        };
        if let Some(name) = name {
            let part = fs::read(root.join(name))?;
            if !bytes.is_empty() && !bytes.ends_with(b"\n") {
                bytes.push(b'\n');
            }
            bytes.extend_from_slice(part.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&part));
        }
    }
    Ok((ScriptFormat::Plain, bytes))
}
