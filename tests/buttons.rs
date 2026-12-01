// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{Input, Program, Vm, Yield};

#[test]
fn button_wait_modes_write_results_and_clear_definitions_only_after_a_hit() {
    let program = Program::parse(
        r#"*define
numalias clicked,7
game
*start
btndef "buttons.bmp"
btn 3,20,22,40,32,64,6
lsp 2,"guide.bmp",20,22
btnwait2 %clicked
btnwait %clicked
click
btnwait %clicked
btndef clear
btn 4,40,22,40,32,0,0
btnwait2 %clicked
btndef ""
btnwait2 %clicked
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);

    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    let button = vm.scene().buttons[0];
    assert_eq!(button.id, 3);
    assert_eq!(button.rect, [20, 22, 40, 32]);
    assert_eq!(button.source, [64, 6]);
    assert!(button.contains(20, 22));
    assert!(!button.contains(60, 22));
    assert_eq!(vm.scene().button_atlas.as_deref(), Some("buttons.bmp"));
    assert_eq!(vm.scene().sprites[&2].image, "guide.bmp");

    for input in [Some(Input::Advance), Some(Input::Button(99)), None] {
        assert_eq!(vm.run(0, input, 100).unwrap(), Yield::Button);
    }
    assert_eq!(
        vm.run(0, Some(Input::Button(3)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(vm.number(7), 3);
    assert_eq!(vm.scene().buttons, [button]);
    assert_eq!(
        vm.run(0, Some(Input::Button(3)), 100).unwrap(),
        Yield::Advance
    );
    assert!(vm.scene().buttons.is_empty());
    assert_eq!(vm.scene().selected_button, Some(button));

    assert_eq!(vm.run(0, Some(Input::Advance), 100).unwrap(), Yield::Button);
    assert!(vm.scene().buttons.is_empty());
    assert_eq!(
        vm.run(0, Some(Input::Button(0)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(vm.number(7), 0);
    assert_eq!(vm.scene().buttons[0].id, 4);
    assert_eq!(vm.scene().button_atlas.as_deref(), Some("buttons.bmp"));
    assert_eq!(
        vm.run(0, Some(Input::Button(-1)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(vm.number(7), -1);
    assert!(vm.scene().buttons.is_empty());
    assert_eq!(vm.scene().button_atlas, None);
    assert_eq!(vm.run(0, Some(Input::Button(0)), 100).unwrap(), Yield::End);
}

#[test]
fn sprite_buttons_keep_their_cells_and_wait_rules_after_restore() {
    let program = Program::parse(
        r#"*start
lsph 4,":c/2;choice.bmp",30,40
lsph 5,":c;single.bmp",90,40
cellcheckspbtn 5,12
cellcheckspbtn 4,9
spbtn 5,10
btnwait2 %0
btnwait %0
click
btnwait %0
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert!(vm.scene().sprites[&4].visible);
    assert_eq!(vm.scene().sprites[&4].cell, 0);
    assert_eq!(
        vm.scene()
            .sprite_buttons
            .iter()
            .map(|button| button.id)
            .collect::<Vec<_>>(),
        [9, 10]
    );
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 0)
        .unwrap();
    assert_eq!(
        restored.run(0, Some(Input::Button(12)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(restored.number(0), 0);
    assert_eq!(
        restored.run(0, Some(Input::Button(9)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(restored.number(0), 9);
    assert_eq!(restored.scene().sprites[&4].cell, 0);
    assert_eq!(
        restored.run(0, Some(Input::Button(9)), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.scene().sprites[&4].cell, 1);
    assert!(restored.scene().sprite_buttons.is_empty());
    assert_eq!(
        restored.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(
        restored.run(0, Some(Input::Button(9)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(
        restored.run(0, Some(Input::Button(0)), 100).unwrap(),
        Yield::End
    );
}
