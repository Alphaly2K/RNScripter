// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{Input, Program, Vm, Yield};

#[test]
fn file_check_observes_the_host_reply_before_following_commands() {
    let program = Program::parse(
        r#"*define
filelog
game
*start
fileexist %9,"Art/ExistsOnly.bmp"
notif fchk "art/existsOnly.bmp" mov %8,1
lsph 0,":a/2;Art\Gallery.bmp",0,0
mov $0,"art/gallery"
if %8=1 && fchk ":c;"+$0+".BMP" mov %0,1
lsph 1,"art/missing.bmp",0,0
notif fchk "ART\MISSING.BMP" mov %1,1
lsph 2,":s#ffffffSynthetic",0,0
notif fchk ":s#ffffffSynthetic" mov %2,1
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(
        vm.run(0, None, 100).unwrap(),
        Yield::FileExists("Art/ExistsOnly.bmp")
    );
    assert_eq!(
        vm.run(0, Some(Input::FileExists(true)), 100).unwrap(),
        Yield::ImageAccess("Art\\Gallery.bmp")
    );
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::ImageAccess("Art\\Gallery.bmp")
    );
    assert_eq!(vm.number(0), 0);
    assert_eq!(
        vm.run(0, Some(Input::ImageAccessed(true)), 100).unwrap(),
        Yield::ImageAccess("art/missing.bmp")
    );
    assert_eq!(vm.number(0), 1);
    assert_eq!(
        vm.run(0, Some(Input::ImageAccessed(false)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(vm.number(1), 1);
    assert_eq!(vm.number(2), 1);
    assert_eq!(vm.accessed_image_count(), 1);
}

#[test]
fn file_history_is_shared_across_slots_and_restores_separately() {
    let program = Program::parse(
        r#"*define
filelog
game
*start
if fchk "cover.bmp" goto *seen
bg "cover.bmp",0
if fchk "cover.bmp" mov %0,1
end
*seen
mov %0,2
end
"#,
    )
    .unwrap();
    let mut live = Vm::new(&program);
    assert_eq!(
        live.run(0, None, 100).unwrap(),
        Yield::ImageAccess("cover.bmp")
    );
    let slot = live.save_state().unwrap();
    assert_eq!(
        live.run(0, Some(Input::ImageAccessed(true)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(live.number(0), 1);
    let progress = live.save_file_log().unwrap();

    // Loading a slot captured before the successful access retains session progress.
    live.restore_state(&slot, 0).unwrap();
    assert_eq!(live.accessed_image_count(), 1);
    assert_eq!(
        live.run(0, Some(Input::ImageAccessed(false)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(live.number(0), 1);
    live.reset_game().unwrap();
    assert_eq!(live.run(0, None, 100).unwrap(), Yield::End);
    assert_eq!(live.number(0), 2);

    let mut restarted = Vm::new(&program);
    restarted.restore_state(&slot, 50).unwrap();
    assert_eq!(restarted.accessed_image_count(), 0);
    assert_eq!(
        restarted.run(50, None, 100).unwrap(),
        Yield::ImageAccess("cover.bmp")
    );
    restarted.restore_file_log(&progress).unwrap();
    restarted.reset_game().unwrap();
    assert_eq!(restarted.run(50, None, 100).unwrap(), Yield::End);
    assert_eq!(restarted.number(0), 2);
}
