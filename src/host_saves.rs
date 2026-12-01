// SPDX-License-Identifier: LGPL-2.1-only

use std::path::PathBuf;
use std::time::UNIX_EPOCH;
use std::{fs, io};

use chrono::{Datelike, Local, TimeZone, Timelike};

use crate::Vm;

use super::{HostResult, write_atomic};

const GLOBALS: &str = "globals.rns";
const LABEL_LOG: &str = "labels.rns";
const FILE_LOG: &str = "files.rns";

pub struct Saves {
    directory: PathBuf,
    last_globals: Vec<u8>,
    last_script_log_count: usize,
    last_image_count: usize,
}

impl Saves {
    /// Use the Host's directory for this game's slots and persistent state.
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            last_globals: Vec::new(),
            last_script_log_count: 0,
            last_image_count: 0,
        }
    }

    fn slot_name(slot: usize) -> String {
        format!("slot-{slot}.rns")
    }

    pub fn has_slot(&self, slot: usize) -> bool {
        self.directory.join(Self::slot_name(slot)).is_file()
    }

    pub fn slot_time(&self, slot: usize) -> Option<[u8; 4]> {
        let metadata = fs::metadata(self.directory.join(Self::slot_name(slot))).ok()?;
        if !metadata.is_file() {
            return None;
        }
        let seconds = match metadata.modified().ok()?.duration_since(UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_secs()).ok()?,
            Err(before) => {
                let duration = before.duration();
                let elapsed = duration
                    .as_secs()
                    .checked_add(u64::from(duration.subsec_nanos() != 0))?;
                -i64::try_from(elapsed).ok()?
            }
        };
        let utc = chrono::DateTime::from_timestamp(seconds, 0)?.naive_utc();
        let local = utc.checked_add_offset(Local.offset_from_utc_datetime(&utc))?;
        Some([
            local.month() as u8,
            local.day() as u8,
            local.hour() as u8,
            local.minute() as u8,
        ])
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
                self.write(GLOBALS, &data)?;
                self.last_globals = data;
            }
        }
        Ok(())
    }

    pub fn restore_label_log(&mut self, vm: &mut Vm<'_>) -> HostResult<()> {
        match self.read(LABEL_LOG) {
            Ok(data) => vm.restore_label_log(&data)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        self.last_script_log_count = vm.script_log_entry_count();
        Ok(())
    }

    pub fn persist_label_log(&mut self, vm: &Vm<'_>) -> HostResult<()> {
        let count = vm.script_log_entry_count();
        if count != self.last_script_log_count {
            self.write(LABEL_LOG, &vm.save_label_log()?)?;
            self.last_script_log_count = count;
        }
        Ok(())
    }

    pub fn restore_file_log(&mut self, vm: &mut Vm<'_>) -> HostResult<()> {
        match self.read(FILE_LOG) {
            Ok(data) => vm.restore_file_log(&data)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        self.last_image_count = vm.accessed_image_count();
        Ok(())
    }

    pub fn persist_file_log(&mut self, vm: &Vm<'_>) -> HostResult<()> {
        let count = vm.accessed_image_count();
        if count != self.last_image_count {
            self.write(FILE_LOG, &vm.save_file_log()?)?;
            self.last_image_count = count;
        }
        Ok(())
    }

    fn read(&self, name: &str) -> io::Result<Vec<u8>> {
        fs::read(self.directory.join(name))
    }

    fn write(&self, name: &str, data: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.directory)?;
        write_atomic(&self.directory.join(name), data)
    }
}
