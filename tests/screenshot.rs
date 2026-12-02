// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{Input, Program, Vm, Yield};

#[cfg(all(feature = "desktop-io", feature = "image-decoding"))]
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    time::SystemTime,
};

#[cfg(all(feature = "desktop-io", feature = "image-decoding"))]
struct GameDir(PathBuf);

#[cfg(all(feature = "desktop-io", feature = "image-decoding"))]
impl GameDir {
    fn new() -> Self {
        static NEXT_DIRECTORY: AtomicUsize = AtomicUsize::new(0);
        let sequence = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
        let nonce = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "rnscripter-shot-{}-{nonce}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

#[cfg(all(feature = "desktop-io", feature = "image-decoding"))]
impl Drop for GameDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn screenshot_commands_wait_for_the_host_in_script_order() {
    let program = Program::parse(
        "*start\nmov %1,1280\ngetscreenshot %1,0\nsavescreenshot \"first.bmp\"\n\
         savescreenshot2 \"copy.bmp\"\ndeletescreenshot\nend\n",
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    let capture = Yield::CaptureScreenshot {
        width: 1280,
        height: 1,
    };
    assert_eq!(vm.run(0, None, 100).unwrap(), capture);
    assert_eq!(vm.run(1, None, 100).unwrap(), capture);
    for expected in [
        Yield::SaveScreenshot("first.bmp"),
        Yield::SaveScreenshot("copy.bmp"),
        Yield::DeleteScreenshot,
        Yield::End,
    ] {
        assert_eq!(vm.run(2, Some(Input::Advance), 100).unwrap(), expected);
    }
}

#[cfg(all(feature = "desktop-io", feature = "image-decoding"))]
#[test]
fn saved_bmp_can_be_loaded_as_a_game_asset() {
    use rnscripter::host_io::{Assets, Screenshot};

    let root = GameDir::new();
    let assets = Assets::open(&root.0).unwrap();
    let mut screenshot = Screenshot::new(640, 480);
    let rgba = [
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
    ];
    screenshot.capture([3, 2], [2, 2], &rgba).unwrap();
    screenshot.save(&assets, r"capture\preview.bmp").unwrap();
    screenshot.save(&assets, "copy.bmp").unwrap();
    let bytes = assets.read("Capture/Preview.bmp").unwrap();
    assert_eq!(assets.read("copy.bmp").unwrap(), bytes);
    let pixels = image::load_from_memory(&bytes).unwrap().to_rgb8();
    assert_eq!(pixels.dimensions(), (3, 2));
    assert_eq!(pixels.get_pixel(0, 0).0, [255, 0, 0]);
    assert_eq!(pixels.get_pixel(2, 0).0, [0, 255, 0]);
    assert_eq!(pixels.get_pixel(0, 1).0, [0, 0, 255]);
    assert_eq!(pixels.get_pixel(2, 1).0, [255, 255, 0]);
    assert!(screenshot.save(&assets, "rejected/../escape.bmp").is_err());
    assert!(!root.0.join("rejected").exists());

    screenshot.clear();
    screenshot.save(&assets, "cleared.bmp").unwrap();
    let bytes = assets.read("cleared.bmp").unwrap();
    let pixels = image::load_from_memory(&bytes).unwrap().to_rgb8();
    assert_eq!(pixels.dimensions(), (3, 2));
    assert!(pixels.into_raw().iter().all(|channel| *channel == 0));
}

#[cfg(all(feature = "desktop", any(target_os = "macos", target_os = "linux")))]
#[test]
fn desktop_capture_reads_the_just_published_scene() {
    let root = GameDir::new();
    fs::write(
        root.0.join("0.txt"),
        "*define\ngame\n*start\nbg #aa0203,1\nwait 20\nbg #04bb06,1\n\
         getscreenshot 3,2\nsavescreenshot \"capture\\latest.bmp\"\nend\n",
    )
    .unwrap();
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_rnscripter-play"))
        .env("SDL_VIDEODRIVER", "dummy")
        .args(["--software", "--mute"])
        .arg(&root.0)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let pixels = image::open(root.0.join("capture/latest.bmp"))
        .unwrap()
        .to_rgb8();
    assert_eq!(pixels.dimensions(), (3, 2));
    assert!(pixels.pixels().all(|pixel| pixel.0 == [4, 187, 6]));
}
