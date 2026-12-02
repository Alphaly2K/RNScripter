// SPDX-License-Identifier: LGPL-2.1-only

use std::path::{Path, PathBuf};

use rnscripter::Vm;
pub use rnscripter::host_io::Saves;
use sha2::{Digest, Sha256};

use crate::assets::HostResult;

pub fn open(game: &Path, override_dir: Option<PathBuf>, vm: &Vm<'_>) -> HostResult<Saves> {
    let directory = match override_dir {
        Some(directory) => directory,
        None => {
            let root = game.canonicalize()?;
            let id = Sha256::digest(root.as_os_str().as_encoded_bytes());
            let base = sdl2::filesystem::pref_path("RNScripter", "RNScripter")?;
            PathBuf::from(base).join(format!("{id:x}"))
        }
    };
    Ok(Saves::new(directory, vm))
}
