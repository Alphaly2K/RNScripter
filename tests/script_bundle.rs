// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{Program, ScriptBundleError, ScriptFormat, Vm, Yield, read_script_bundle};

#[test]
fn numbered_scripts_keep_entry_and_part_precedence() {
    let files = [
        ("99.txt", &b"last"[..]),
        ("03.TXT", &b"\xef\xbb\xbfthird\n"[..]),
        ("01.txt", &b"unused padded part"[..]),
        ("1.TXT", &b"first"[..]),
        ("0.TXT", &b"unused case variant"[..]),
        ("0.txt", &b"entry"[..]),
        ("00.TXT", &b"explicit entry\n"[..]),
        ("nscript.dat", &b"unused encrypted entry"[..]),
        ("00.np", &b"unused patch"[..]),
    ];
    let read = |name| {
        files
            .iter()
            .find(|(file, _)| *file == name)
            .map(|(_, data)| data.to_vec())
            .ok_or("unexpected read")
    };
    let names = || files.iter().map(|(name, _)| *name);
    let (format, bytes) = read_script_bundle(names(), None, read).unwrap();
    assert_eq!(format, ScriptFormat::Plain);
    assert_eq!(bytes, b"entry\nfirst\nthird\nlast");
    let (format, bytes) = read_script_bundle(names(), Some("00.TXT"), read).unwrap();
    assert_eq!(format, ScriptFormat::Plain);
    assert_eq!(bytes, b"explicit entry\nfirst\nthird\nlast");
}

#[test]
fn bundle_only_reads_selected_names_and_preserves_reader_failures() {
    let read = |name: &str| match name {
        "NSCRIPT.DAT" => Ok(vec![0x84, 0x00]),
        _ => Err("cannot read selected file"),
    };
    let files = ["2.txt", "NSCRIPT.DAT"];
    let (format, bytes) = read_script_bundle(files, None, read).unwrap();
    assert_eq!(format, ScriptFormat::NscriptDat);
    assert_eq!(bytes, [0x84, 0x00]);

    assert!(matches!(
        read_script_bundle(["0.TxT", "0.TXT", "NSCRIPT.DAT"], None, read),
        Err(ScriptBundleError::AmbiguousName(name)) if name == "0.txt"
    ));
    assert!(matches!(
        read_script_bundle(["2.txt"], None, read),
        Err(ScriptBundleError::MissingEntry)
    ));
    assert!(matches!(
        read_script_bundle(files, Some("custom.txt"), read),
        Err(ScriptBundleError::Read("cannot read selected file"))
    ));
}

#[test]
fn utf8_entry_loads_only_its_own_numbered_script_family() {
    let files = [
        ("0.txt", "old entry"),
        ("1.txt", "legacy part"),
        ("0.UTF", "\u{feff}*start\nmov $0,\"雪\""),
        ("0.utf.txt", "*start\nmov $0,\"rain\""),
        ("01.UTF", "\u{feff}mov $1,\"étoile\"\nend\n"),
        ("1.utf.txt", "mov $1,\"wind\"\nend\n"),
    ];
    let names = || files.iter().map(|(name, _)| *name);
    let read = |name| {
        files
            .iter()
            .find(|(file, _)| *file == name)
            .map(|(_, data)| data.as_bytes().to_vec())
            .ok_or("unexpected read")
    };
    for (entry, expected) in [
        (None, ["雪", "étoile"]),
        (Some("0.utf.txt"), ["rain", "wind"]),
    ] {
        let (format, bytes) = read_script_bundle(names(), entry, read).unwrap();
        assert_eq!(format, ScriptFormat::Utf8);
        let program = Program::from_bytes_auto(&bytes, format).unwrap();
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
        assert_eq!([vm.string(0), vm.string(1)], expected);
    }
    let error = Program::from_bytes_auto(b"*start\nmov $0,\"\x82\xa0\"\nend", ScriptFormat::Utf8)
        .unwrap_err();
    assert_eq!(error.message, "script contains invalid Utf8 bytes");
}

#[test]
fn labelexist_lets_the_game_select_an_optional_script_part() {
    let entry = br#"*define
stralias route,"*EXTRA"
mov %0,99
labelexist %0,route
game
*start
if %0=1 goto route
if %0=0 mov %1,10
end
"#;
    let extra = b"*extra\nmov %2,99\nlabelexist %2,*missing\nif %2=0 mov %1,20\nend\n";
    for (names, expected) in [(&["0.txt"][..], 10), (&["0.txt", "2.txt"][..], 20)] {
        let (format, script) = read_script_bundle(names.iter().copied(), None, |name| {
            Ok::<_, std::convert::Infallible>(if name == "0.txt" {
                entry.to_vec()
            } else {
                extra.to_vec()
            })
        })
        .unwrap();
        let program = Program::from_bytes_auto(&script, format).unwrap();
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
        assert_eq!(vm.number(1), expected);
    }
}

#[test]
fn encrypted_patch_parts_extend_nscript_in_numeric_order() {
    let files = [
        ("100.NP", &b"*extra\nmov %1,20\nend"[..]),
        ("09.np", &b"*first\ninc %0\ngoto *extra"[..]),
        ("009.np", &b"ignored noncanonical patch"[..]),
        (
            "NSCRIPT.DAT",
            &b"*start\nlabelexist %0,*first\nif %0=1 goto *first\nend"[..],
        ),
    ];
    let read = |name| {
        files
            .iter()
            .find(|(file, _)| *file == name)
            .map(|(_, data)| data.iter().map(|b| b ^ 0x84).collect())
            .ok_or("unexpected read")
    };
    for entry in [None, Some("NSCRIPT.DAT")] {
        let (format, bytes) =
            read_script_bundle(files.iter().map(|(name, _)| *name), entry, read).unwrap();
        assert_eq!(format, ScriptFormat::NscriptDat);
        let plain: Vec<_> = bytes.iter().map(|byte| byte ^ 0x84).collect();
        let expected = [files[3].1, files[1].1, files[0].1, &b""[..]].join(&b'\n');
        assert_eq!(plain, expected);
        let program = Program::from_bytes_auto(&bytes, format).unwrap();
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
        assert_eq!([vm.number(0), vm.number(1)], [2, 20]);
    }
}
