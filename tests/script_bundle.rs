// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{ScriptBundleError, ScriptFormat, read_script_bundle};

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
