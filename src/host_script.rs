// SPDX-License-Identifier: LGPL-2.1-only

use std::fs;
use std::io;
use std::path::Path;

use rnscripter::{ScriptBundleError, ScriptFormat, is_numbered_script_entry, read_script_bundle};

pub fn read_script(path: &Path) -> io::Result<(ScriptFormat, Vec<u8>)> {
    let directory = path.is_dir();
    let name = path.file_name().and_then(|name| name.to_str());
    let root = if directory {
        path
    } else if name.is_some_and(|name| {
        is_numbered_script_entry(name) || name.eq_ignore_ascii_case("nscript.dat")
    }) {
        path.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
    } else {
        return read_script_bundle([], Some(name.unwrap_or_default()), |_| fs::read(path))
            .map_err(io_error);
    };

    let mut files = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if let Ok(name) = entry.file_name().into_string()
            && !entry.file_type()?.is_dir()
        {
            files.push(name);
        }
    }
    read_script_bundle(
        files.iter().map(String::as_str),
        if directory { None } else { name },
        |name| fs::read(root.join(name)),
    )
    .map_err(io_error)
}

fn io_error(error: ScriptBundleError<io::Error>) -> io::Error {
    let kind = match error {
        ScriptBundleError::Read(error) => return error,
        ScriptBundleError::MissingEntry => io::ErrorKind::NotFound,
        ScriptBundleError::AmbiguousName(_) => io::ErrorKind::InvalidData,
    };
    io::Error::new(kind, error)
}
