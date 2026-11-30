// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{Background, Input, Program, Shake, ShakeAxis, SystemRequest, Vm, Yield};

#[test]
fn crossing_matches_both_reference_routes() {
    let program = Program::parse(include_str!("../demos/crossing/0.txt")).unwrap();
    for (choice, background, dialogue) in [
        (0, [28, 83, 73], "You cross the river."),
        (1, [118, 71, 41], "You follow the quiet shore."),
    ] {
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
        assert_eq!(vm.scene().text, "The lantern is lit.");
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
        let Yield::Choice(options) = vm.run(0, Some(Input::Advance), 100).unwrap() else {
            panic!("the arrival page should open the route menu");
        };
        assert_eq!(options, ["Take the ferry", "Follow the shore"]);
        assert_eq!(
            vm.run(0, Some(Input::Choose(choice)), 100).unwrap(),
            Yield::Advance
        );
        assert_eq!(vm.scene().background, Background::Color(background));
        assert_eq!(vm.scene().text, dialogue);
        assert_eq!(
            vm.run(0, Some(Input::Advance), 100).unwrap(),
            Yield::Advance
        );
        assert_eq!(vm.scene().text, "The light stays with you.");
        assert_eq!(vm.run(0, Some(Input::Advance), 100).unwrap(), Yield::End);
    }
}

#[test]
fn publishing_an_effect_yields_a_frame_and_keeps_script_waits_distinct() {
    let program = Program::parse(
        r#"*define
        effect 3,10,50
        game
        *start
        bg #112233,0
        lsp 2,"hero.bmp",12,34
        click
        print 3
        wait 10
        delay 20
        end
        "#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().background, Background::Color([0; 3]));
    assert!(vm.scene().sprites.is_empty());
    assert_eq!(
        vm.run(12, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 62 }
    );
    assert_eq!(vm.scene().background, Background::Color([17, 34, 51]));
    assert_eq!(vm.scene().sprites[&2].image, "hero.bmp");
    assert_eq!(vm.scene().effect.as_ref().unwrap().duration_ms, 50);
    assert_eq!(
        vm.run(62, None, 100).unwrap(),
        Yield::Timer { until_ms: 72 }
    );
    assert!(vm.scene().effect.is_none());
    assert_eq!(
        vm.run(63, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 72 }
    );
    assert_eq!(
        vm.run(72, None, 100).unwrap(),
        Yield::Timer { until_ms: 92 }
    );
    assert_eq!(vm.run(73, Some(Input::Advance), 100).unwrap(), Yield::End);
}

#[test]
fn window_effect_and_quake_expose_distinct_host_state() {
    let program = Program::parse(
        r#"*define
windoweffect 10,8
rmenu "Save",save,"Restore",load
game
*start
rmode 0
texton
rmode 1
quakey 5,10
textoff
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 8 });
    assert!(vm.right_menu().is_none());
    assert!(vm.scene().text_window_visible);
    assert_eq!(vm.scene().effect.as_ref().unwrap().duration_ms, 8);
    assert_eq!(vm.run(8, None, 100).unwrap(), Yield::Timer { until_ms: 28 });
    let menu = vm.right_menu().unwrap();
    assert_eq!(menu[1].caption, "Restore");
    assert_eq!(menu[1].action, SystemRequest::Load);
    assert_eq!(
        vm.scene().shake,
        Some(Shake {
            axis: ShakeAxis::Vertical,
            amplitude: 5,
            duration_ms: 20,
        })
    );
    assert!(vm.scene().effect.is_none());
    assert_eq!(
        vm.run(28, None, 100).unwrap(),
        Yield::Timer { until_ms: 36 }
    );
    assert!(vm.scene().shake.is_none());
    assert!(!vm.scene().text_window_visible);
    assert_eq!(vm.run(36, None, 100).unwrap(), Yield::End);
}
