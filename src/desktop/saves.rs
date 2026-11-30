// SPDX-License-Identifier: LGPL-2.1-only

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rnscripter::Vm;
use sha2::{Digest, Sha256};

use crate::assets::HostResult;

pub const SLOT_COUNT: usize = 6;
const GLOBALS: &str = "globals.rns";

pub struct Saves {
    directory: PathBuf,
    last_globals: Vec<u8>,
}

impl Saves {
    pub fn new(game: &Path, override_dir: Option<PathBuf>) -> HostResult<Self> {
        let directory = match override_dir {
            Some(directory) => directory,
            None => {
                let root = game.canonicalize()?;
                let id = Sha256::digest(root.as_os_str().as_encoded_bytes());
                let base = sdl2::filesystem::pref_path("RNScripter", "RNScripter")?;
                PathBuf::from(base).join(format!("{id:x}"))
            }
        };
        Ok(Self {
            directory,
            last_globals: Vec::new(),
        })
    }

    fn slot_name(slot: usize) -> String {
        format!("slot-{slot}.rns")
    }

    pub fn has_slot(&self, slot: usize) -> bool {
        self.directory.join(Self::slot_name(slot)).is_file()
    }

    pub fn load_slot(&self, slot: usize) -> io::Result<Vec<u8>> {
        self.read(&Self::slot_name(slot))
    }

    pub fn write_slot(&self, slot: usize, data: &[u8]) -> io::Result<()> {
        self.write(&Self::slot_name(slot), data)
    }

    pub fn restore_globals(&mut self, vm: &mut Vm<'_>) -> HostResult<()> {
        match self.read(GLOBALS) {
            Ok(data) => vm.restore_globals(&data)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        self.last_globals = vm.save_globals()?;
        Ok(())
    }

    pub fn persist_globals(&mut self, vm: &Vm<'_>) -> HostResult<()> {
        if vm.globals_enabled() {
            let data = vm.save_globals()?;
            if data != self.last_globals {
                self.last_globals = data;
                self.write(GLOBALS, &self.last_globals)?;
            }
        }
        Ok(())
    }

    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        fs::read(self.directory.join(name))
    }

    fn write(&self, name: &str, data: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.directory)?;
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp = self
            .directory
            .join(format!(".{name}.{}.{nonce}", std::process::id()));
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let result = file.write_all(data).and_then(|()| file.sync_all());
        drop(file);
        let result = result.and_then(|()| fs::rename(&tmp, self.directory.join(name)));
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }
}
