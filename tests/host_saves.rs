// SPDX-License-Identifier: LGPL-2.1-only

#![cfg(feature = "desktop-io")]

use std::{env, fs, io, path::PathBuf, time::SystemTime};

use rnscripter::{Input, Program, ScriptFormat, Vm, Yield, host_io::Saves, read_script_bundle};

struct SaveDir(PathBuf);

impl SaveDir {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("rnscripter-saves-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for SaveDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn program(updated: bool) -> Program {
    let (format, bytes) = read_script_bundle(
        ["nscript.dat", "09.np"]
            .into_iter()
            .take(if updated { 2 } else { 1 }),
        None,
        |name| {
            let script = match name {
                "nscript.dat" => {
                    "*define\nglobalon\nlabellog\nfilelog\ngame\n*start\n\
                     labelexist %0,*updated\nif %0=1 goto *updated\n\
                     mov %200,7\nbg \"base.bmp\",0\nclick\nend\n"
                }
                "09.np" => "*updated\nmov %200,99\nbg \"updated.bmp\",0\nclick\nend\n",
                _ => unreachable!(),
            };
            Ok::<_, io::Error>(script.bytes().map(|byte| byte ^ 0x84).collect())
        },
    )
    .unwrap();
    assert_eq!(format, ScriptFormat::NscriptDat);
    Program::from_bytes_auto(&bytes, format).unwrap()
}

fn play(vm: &mut Vm<'_>, image: &str) {
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::ImageAccess(image));
    assert_eq!(
        vm.run(0, Some(Input::ImageAccessed(true)), 100).unwrap(),
        Yield::Advance
    );
}

fn restore(saves: &mut Saves, vm: &mut Vm<'_>) {
    saves.restore_globals(vm).unwrap();
    saves.restore_label_log(vm).unwrap();
    saves.restore_file_log(vm).unwrap();
}

#[test]
fn update_parts_keep_slots_and_automatic_progress_separate() {
    let dir = SaveDir::new();
    let base_program = program(false);
    let mut base = Vm::new(&base_program);
    play(&mut base, "base.bmp");
    let legacy = [
        ("slot-1.rns", base.save_state().unwrap()),
        ("globals.rns", base.save_globals().unwrap()),
        ("labels.rns", base.save_label_log().unwrap()),
        ("files.rns", base.save_file_log().unwrap()),
    ];
    for (name, bytes) in &legacy {
        fs::write(dir.0.join(name), bytes).unwrap();
    }

    let updated_program = program(true);
    let mut updated = Vm::new(&updated_program);
    let mut saves = Saves::new(dir.0.clone(), &updated);
    let empty_labels = updated.save_label_log().unwrap();
    restore(&mut saves, &mut updated);
    assert_eq!(updated.number(200), 0);
    assert_eq!(updated.save_label_log().unwrap(), empty_labels);
    assert_eq!(updated.accessed_image_count(), 0);
    assert!(!saves.has_slot(1));
    assert!(saves.slot_time(1).is_none());
    assert_eq!(
        saves.load_slot(1).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );

    play(&mut updated, "updated.bmp");
    let updated_slot = updated.save_state().unwrap();
    saves.write_slot(1, &updated_slot).unwrap();
    saves.persist_globals(&updated).unwrap();
    saves.persist_label_log(&updated).unwrap();
    saves.persist_file_log(&updated).unwrap();
    for (name, bytes) in &legacy {
        assert_eq!(&fs::read(dir.0.join(name)).unwrap(), bytes);
    }

    let mut reverted = Vm::new(&base_program);
    let mut saves = Saves::new(dir.0.clone(), &reverted);
    restore(&mut saves, &mut reverted);
    assert_eq!(reverted.number(200), 7);
    assert_eq!(reverted.save_label_log().unwrap(), legacy[2].1);
    assert_eq!(reverted.save_file_log().unwrap(), legacy[3].1);
    assert!(saves.has_slot(1));
    assert!(saves.slot_time(1).is_some());
    let slot = saves.load_slot(1).unwrap();
    assert_eq!(slot, legacy[0].1);
    reverted.load_game_at(&slot, 0).unwrap();
    assert_eq!(reverted.run(0, None, 100).unwrap(), Yield::Advance);
    let new_base_slot = reverted.save_state().unwrap();
    saves.write_slot(1, &new_base_slot).unwrap();
    assert_eq!(saves.load_slot(1).unwrap(), new_base_slot);

    let mut reopened = Vm::new(&updated_program);
    let mut saves = Saves::new(dir.0.clone(), &reopened);
    restore(&mut saves, &mut reopened);
    assert_eq!(reopened.number(200), 99);
    assert_eq!(
        reopened.save_label_log().unwrap(),
        updated.save_label_log().unwrap()
    );
    assert_eq!(
        reopened.save_file_log().unwrap(),
        updated.save_file_log().unwrap()
    );
    assert_eq!(saves.load_slot(1).unwrap(), updated_slot);
}
