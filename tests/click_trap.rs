// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{Input, Program, Vm, Yield};

#[test]
fn a_trap_intercepts_one_physical_activation_at_an_eligible_wait() {
    let program = Program::parse(
        r#"*start
trap *caught
btnwait %0
select "Route",*selected
*selected
`Wait@
click
mov %1,99
*caught
inc %1
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert!(!vm.trigger_click_trap(false));
    assert_eq!(
        vm.run(0, Some(Input::Button(0)), 100).unwrap(),
        Yield::Choice(&["Route".into()])
    );
    assert!(!vm.trigger_click_trap(false));
    assert_eq!(
        vm.run(0, Some(Input::Choose(0)), 100).unwrap(),
        Yield::Advance
    );
    assert!(!vm.trigger_click_trap(false));
    assert_eq!(
        vm.run(0, Some(Input::AdvanceSilently), 100).unwrap(),
        Yield::Advance
    );
    assert!(!vm.trigger_click_trap(true));
    assert!(vm.trigger_click_trap(false));
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.number(1), 1);
    assert!(!vm.trigger_click_trap(false));
}

#[test]
fn a_stopped_trap_queues_one_jump_without_consuming_the_original_click() {
    let program = Program::parse(
        r#"*start
r_trap *caught
r_trap stop
mov %0,7
lrclick
getret %0
r_trap resume
mov %1,99
*caught
inc %1
lr_trap *caught
lr_trap off
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert!(!vm.trigger_click_trap(true));
    assert_eq!(
        vm.run(0, Some(Input::RightClick), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!([vm.number(0), vm.number(1)], [0, 1]);
    assert!(!vm.trigger_click_trap(false));
    assert!(!vm.trigger_click_trap(true));
}

#[test]
fn traps_can_interrupt_reveals_and_effects_and_drop_the_old_wait() {
    let program = Program::parse(
        r#"*start
lr_trap *continue
textspeed 10
clickstr "。",0
文書。続き
mov %0,99
*continue
gettext $0
r_trap *caught
bg white,10,1000
mov %0,99
*caught
inc %0
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 10 });
    assert_eq!(vm.scene().visible_text(), "文");
    assert!(vm.trigger_click_trap(false));
    assert_eq!(
        vm.run(0, None, 100).unwrap(),
        Yield::Timer { until_ms: 1000 }
    );
    assert_eq!(vm.string(0), "文");
    assert!(vm.scene().effect.is_some());
    assert!(vm.trigger_click_trap(true));
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.number(0), 1);
    assert!(vm.scene().effect.is_none());
    let slot = vm.save_state().unwrap();
    Vm::new(&program).restore_state(&slot, 0).unwrap();
}

#[test]
fn traps_survive_loading_in_the_running_session_and_clear_on_reset() {
    let program = Program::parse(
        r#"*start
click
lr_trap *caught
click
end
*caught
mov %0,1
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    let before = vm.save_state().unwrap();
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    let armed = vm.save_state().unwrap();
    let mut fresh = Vm::new(&program);
    fresh.load_game_at(&armed, 0).unwrap();
    assert!(!fresh.trigger_click_trap(true));
    vm.load_game_at(&before, 0).unwrap();
    assert!(vm.trigger_click_trap(true));
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
    assert_eq!(vm.number(0), 1);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
    vm.reset_game().unwrap();
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    vm.reset_game().unwrap();
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert!(!vm.trigger_click_trap(true));
}
