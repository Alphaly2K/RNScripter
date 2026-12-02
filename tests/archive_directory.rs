// SPDX-License-Identifier: LGPL-2.1-only

#![cfg(feature = "desktop-io")]

use std::{env, fs, path::PathBuf, time::SystemTime};

use rnscripter::{Input, Program, Vm, Yield, host_io::Assets};

struct GameDir(PathBuf);

impl GameDir {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            env::temp_dir().join(format!("rnscripter-archive-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for GameDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ns2(name: &str, payload: &[u8]) -> Vec<u8> {
    let header = format!("\"{name}\"");
    let base = (4 + header.len() + 4 + 1) as u32;
    let mut bytes = base.to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes.push(b'e');
    bytes.extend_from_slice(payload);
    bytes
}

#[test]
fn packed_directory_changes_take_effect_on_open_and_survive_load() {
    let game = GameDir::new();
    let nested = game.0.join("Data/Packs");
    fs::create_dir_all(&nested).unwrap();
    fs::write(game.0.join("00.ns2"), ns2("title.bmp", b"root")).unwrap();
    fs::write(nested.join("00.NS2"), ns2("title.bmp", b"nested")).unwrap();
    let program = Program::parse(
        r#"*define
nsadir "data\packs"
nsa
nsadir ""
game
*start
fileexist %0,"title.bmp"
nsa
fileexist %1,"title.bmp"
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    let assets = Assets::open(&game.0).unwrap();
    assert_eq!(assets.read("title.bmp").unwrap().as_ref(), b"root");
    assert_eq!(
        vm.run(0, None, 100).unwrap(),
        Yield::FileExists("title.bmp")
    );
    assert!(
        assets
            .sync_archives(vm.nsa_directory(), vm.sar_paths())
            .unwrap()
    );
    assert_eq!(assets.read("title.bmp").unwrap().as_ref(), b"nested");

    let state = vm.save_state().unwrap();
    let mut loaded = Vm::new(&program);
    loaded.restore_state(&state, 20).unwrap();
    let assets = Assets::open(&game.0).unwrap();
    assert!(
        assets
            .sync_archives(loaded.nsa_directory(), loaded.sar_paths())
            .unwrap()
    );
    assert_eq!(assets.read("title.bmp").unwrap().as_ref(), b"nested");
    assert!(assets.sync_archives("../packs", &[]).is_err());
    assert_eq!(assets.read("title.bmp").unwrap().as_ref(), b"nested");
    assert_eq!(
        loaded.run(20, Some(Input::FileExists(true)), 100).unwrap(),
        Yield::FileExists("title.bmp")
    );
    assert!(
        assets
            .sync_archives(loaded.nsa_directory(), loaded.sar_paths())
            .unwrap()
    );
    assert_eq!(assets.read("title.bmp").unwrap().as_ref(), b"root");
}
