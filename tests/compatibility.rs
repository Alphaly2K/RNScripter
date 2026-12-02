// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{Background, Input, Program, Shake, ShakeAxis, SystemRequest, Vm, Yield};

#[test]
fn legacy_plugin_declarations_and_quoted_dialogue_allow_startup() {
    let program = Program::parse(
        r#"*define
spi "image.dll|jpg"
spi "sound.dll|bin"soundpressplgin "sound.dll|bin"
game
*start
"Voilà."@
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().visible_text(), "\"Voilà.\"");
}

#[test]
fn compatibility_skips_unknown_statements_and_validates_known_commands() {
    let program = Program::parse(
        "*start\nunknown first,,last:mov %0,5\nif %0=5 another_unknown remainder\nclick\nwait ,1\nend\n",
    )
    .unwrap();
    let mut strict = Vm::new(&program);
    let fault = strict.run(0, None, 100).unwrap_err();
    assert_eq!(fault.line, 2);
    assert_eq!(fault.message, "unsupported command \"unknown\"");
    assert_eq!(strict.number(0), 0);

    let mut compatible = Vm::new(&program);
    compatible.set_allow_unknown_commands(true);
    assert_eq!(compatible.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(compatible.number(0), 5);
    let warnings = compatible.take_script_warnings();
    assert_eq!(warnings.len(), 2);
    assert_eq!(warnings[0].line, 2);
    assert_eq!(warnings[0].message, "unsupported command \"unknown\"");
    assert_eq!(warnings[1].line, 3);
    assert_eq!(
        warnings[1].message,
        "unsupported command \"another_unknown\""
    );
    assert!(compatible.take_script_warnings().is_empty());

    let fault = compatible.run(1, Some(Input::Advance), 100).unwrap_err();
    assert_eq!(fault.line, 5);
    assert_eq!(fault.message, "missing argument");
}

#[test]
fn legacy_ascii_markers_are_hidden_in_title_buttons_and_menus() {
    use rnscripter::{TextImageSpec, host_menu::MenuModal};

    let program = Program::parse(
        r##"*define
rmenu "`Save",save,"`Load",load
savename "`Write progress","`Read progress","`Slot"
game
*start
lsp 1,":s/22,22,0;#999999#ffffff`Begin",100,200
print 1
click
end
"##,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    let button = TextImageSpec::parse(&vm.scene().sprites[&1].image).unwrap();
    assert_eq!(button.text, "Begin");
    assert_eq!(button.colors, [[153; 3], [255; 3]]);

    let save = vm.save_state().unwrap();
    vm.restore_state(&save, 5).unwrap();
    let menu = MenuModal::system(vm.right_menu().unwrap(), true);
    assert_eq!(menu.labels(), ["Save", "Load", "Resume"]);
    assert_eq!(menu.source_label(0), Some("`Save"));
    assert_eq!(menu.source_label(1), Some("`Load"));
    let menu = MenuModal::system(vm.right_menu().unwrap(), false);
    assert_eq!(menu.labels(), ["Load", "Resume"]);
    assert_eq!(menu.source_label(0), Some("`Load"));
    assert_eq!(menu.source_label(1), Some("Resume"));
    assert_eq!(menu.source_label(2), None);
    let slots = MenuModal::slots(false, vm.save_menu(), 0, |_| false);
    assert_eq!(slots.title(), Some("Read progress"));
    assert_eq!(slots.labels()[0], "Slot 1  ·  Empty");
}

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
fn dialogue_timing_preserves_prefix_and_wait_after_restore() {
    let program = Program::parse(
        r#"*define
defaultspeed 20,20,20
game
*start
!s0
あい!w40 う!d50 え!sd おか@
`!w100 and !sd remain literal\
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 40 });
    assert_eq!(vm.scene().visible_text(), "あい");
    assert_eq!(
        vm.run(10, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 40 }
    );

    let saved = vm.save_state_at(15).unwrap();
    vm.restore_state(&saved, 100).unwrap();
    assert_eq!(
        vm.run(124, None, 100).unwrap(),
        Yield::Timer { until_ms: 125 }
    );
    assert_eq!(vm.scene().visible_text(), "あい");
    assert_eq!(
        vm.run(125, None, 100).unwrap(),
        Yield::Timer { until_ms: 175 }
    );
    assert_eq!(vm.scene().visible_text(), "あいう");
    assert_eq!(
        vm.run(130, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 150 }
    );
    assert_eq!(vm.scene().visible_text(), "あいうえお");
    assert_eq!(
        vm.run(150, None, 100).unwrap(),
        Yield::Timer { until_ms: 170 }
    );
    assert_eq!(vm.scene().visible_text(), "あいうえおか");
    assert_eq!(vm.run(170, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        vm.run(170, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 190 }
    );
    assert_eq!(
        vm.run(170, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(
        vm.scene()
            .visible_text()
            .ends_with("!w100 and !sd remain literal")
    );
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
fn page_click_mode_skips_inline_waits_and_keeps_page_and_script_clicks() {
    use rnscripter::ClickMode;

    let program = Program::parse(
        r#"*start
甲@乙!w500丙\
click
丁@戊\
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(10, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().visible_text(), "甲");

    vm.set_click_mode(ClickMode::Page);
    assert!(vm.input_wait_deadline().is_some_and(|at| at <= 10));
    assert_eq!(vm.run(10, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().visible_text(), "甲乙丙");
    assert_eq!(vm.input_wait_deadline(), None);
    assert_eq!(
        vm.run(11, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().visible_text(), "");
    assert_eq!(vm.input_wait_deadline(), None);

    vm.set_click_mode(ClickMode::Normal);
    assert_eq!(
        vm.run(12, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().visible_text(), "丁");
}

#[test]
fn repaint_presents_staged_sprites_before_continuing_with_text_visible() {
    let program = Program::parse(
        r#"*start
texton
erasetextwindow 0
lsp 2,"hero.bmp",12,34
repaint
mov %0,1
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);

    assert_eq!(
        vm.run(73, None, 100).unwrap(),
        Yield::Timer { until_ms: 73 }
    );
    assert_eq!(vm.scene().sprites[&2].image, "hero.bmp");
    assert!(vm.scene().text_window_visible);
    assert!(vm.scene().effect.is_none());
    assert_eq!(vm.number(0), 0);
    assert_eq!(vm.run(73, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.number(0), 1);
}

#[test]
fn effectblank_waits_after_presentation_and_rebases_across_saves() {
    let program = Program::parse(
        r#"*define
effectblank 40
game
*start
bg #112233,10,100
mov %0,1
bg #445566,1
mov %0,2
bg #778899,10,100
mov %0,3
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(
        vm.run(0, None, 100).unwrap(),
        Yield::Timer { until_ms: 100 }
    );
    assert!(vm.scene().effect.is_some());

    let mut restored = Vm::new(&program);
    restored
        .load_game_at(&vm.save_game_at(60).unwrap(), 1000)
        .unwrap();
    assert_eq!(
        restored.run(1050, None, 100).unwrap(),
        Yield::Timer { until_ms: 1080 }
    );
    assert_eq!(restored.scene().background, Background::Color([17, 34, 51]));
    assert!(restored.scene().effect.is_none());
    assert_eq!(restored.number(0), 0);

    vm.load_game_at(&restored.save_game_at(1060).unwrap(), 2000)
        .unwrap();
    assert_eq!(
        vm.run(2010, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 2020 }
    );
    assert_eq!(
        vm.run(2020, None, 100).unwrap(),
        Yield::Timer { until_ms: 2120 }
    );
    assert_eq!(vm.number(0), 2);
    assert_eq!(
        vm.run(2030, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 2070 }
    );
    assert_eq!(vm.scene().background, Background::Color([119, 136, 153]));
    assert!(vm.scene().effect.is_none());
    assert_eq!(vm.run(2070, None, 100).unwrap(), Yield::End);
    assert_eq!(vm.number(0), 3);
}

#[test]
fn effect_clicks_and_fast_forward_follow_the_script_settings() {
    let program = Program::parse(
        r#"*define
effect 2,10,150
effectcut
game
*start
effectskip 0
bg #112233,2
effectskip 1
bg #445566,2
click
bg #778899,2
quake 5,100
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(
        vm.run(0, None, 100).unwrap(),
        Yield::Timer { until_ms: 150 }
    );
    let saved = vm.save_state_at(50).unwrap();
    vm.restore_state(&saved, 200).unwrap();
    assert_eq!(
        vm.run(210, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 300 }
    );
    assert_eq!(
        vm.run(300, None, 100).unwrap(),
        Yield::Timer { until_ms: 450 }
    );
    assert_eq!(
        vm.run(320, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(vm.scene().effect.is_none());
    assert_eq!(vm.scene().background, Background::Color([68, 85, 102]));
    vm.set_fast_forwarding(true);
    assert_eq!(
        vm.run(320, Some(Input::AdvanceSilently), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().background, Background::Color([119, 136, 153]));
    assert!(vm.scene().effect.is_none());
    assert!(vm.scene().shake.is_none());

    let program = Program::parse("*start\nbg #112233,10,150\nwait 20\nend\n").unwrap();
    let mut vm = Vm::new(&program);
    vm.set_fast_forwarding(true);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 15 });
    assert_eq!(vm.scene().effect.as_ref().unwrap().duration_ms, 15);
    assert_eq!(
        vm.run(15, None, 100).unwrap(),
        Yield::Timer { until_ms: 35 }
    );
    assert_eq!(
        vm.run(20, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 35 }
    );
}

#[test]
fn settings_bars_publish_and_restore_with_the_game_window_state() {
    use rnscripter::Bar;

    let program = Program::parse(
        r##"*start
isfull %0
mov $2,"#44"+"88FF"
bar 2,35,10,20,200,6,100,$2
click
print 1
click
barclear
print 1
end
"##,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    vm.set_fullscreen(true);
    assert_eq!(vm.run(1, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.number(0), 1);
    assert!(vm.scene().bars.is_empty());
    let staged = vm.save_state().unwrap();
    vm.restore_state(&staged, 100).unwrap();
    assert_eq!(
        vm.run(101, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(
        vm.scene().bars[&2],
        Bar {
            rect: [10, 20, 70, 6],
            color: [68, 136, 255]
        }
    );
    assert_eq!(vm.run(102, Some(Input::Advance), 100).unwrap(), Yield::End);
    assert!(vm.scene().bars.is_empty());
}

#[test]
fn game_window_requests_wait_for_host_acknowledgement() {
    let program =
        Program::parse("*define\nmode_ext\ngame\n*start\nmenu_full\nmenu_window\nend").unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(
        vm.run(0, None, 100).unwrap(),
        Yield::System(SystemRequest::Fullscreen(true))
    );
    assert!(vm.auto_mode_menu());
    assert!(!vm.auto_mode());
    assert_eq!(
        vm.run(10, None, 100).unwrap(),
        Yield::System(SystemRequest::Fullscreen(true))
    );
    assert_eq!(
        vm.run(11, Some(Input::Advance), 100).unwrap(),
        Yield::System(SystemRequest::Fullscreen(false))
    );
    assert_eq!(vm.run(12, Some(Input::Advance), 100).unwrap(), Yield::End);
}

#[test]
fn kidoku_skips_read_text_and_stops_at_unread_text_after_reopening() {
    let program =
        Program::parse("*define\nkidokuskip\ngame\n*start\nclick\n`Read\\\n`Unread\\\nend")
            .unwrap();
    let mut live = Vm::new(&program);
    assert_eq!(live.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        live.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(live.scene().visible_text(), "Read");
    let mut restored = Vm::new(&program);
    restored
        .restore_label_log(&live.save_label_log().unwrap())
        .unwrap();
    assert_eq!(restored.run(0, None, 100).unwrap(), Yield::Advance);
    restored.set_fast_forwarding(true);
    assert_eq!(
        restored.run(1, Some(Input::AdvanceSilently), 100).unwrap(),
        Yield::Advance
    );
    assert!(!restored.take_stop_skip_request());
    assert_eq!(
        restored.run(2, Some(Input::AdvanceSilently), 100).unwrap(),
        Yield::Advance
    );
    assert!(restored.take_stop_skip_request());
    assert_eq!(restored.scene().visible_text(), "Unread");
}

#[test]
fn script_click_stops_fast_forward_until_the_player_advances() {
    let program = Program::parse("*start\n`Lead-in@\nclick\nisskip %0\nend\n").unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    vm.set_fast_forwarding(true);
    assert_eq!(
        vm.run(1, Some(Input::AdvanceSilently), 100).unwrap(),
        Yield::Advance
    );
    assert!(vm.take_stop_skip_request());
    assert_eq!(vm.run(100, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.run(101, Some(Input::Advance), 100).unwrap(), Yield::End);
    assert_eq!(vm.number(0), 0);
}

#[test]
fn fast_forward_bypasses_delay_but_respects_wait() {
    let program = Program::parse("*start\ndelay 1000\nwait 25\nend\n").unwrap();
    let mut normal = Vm::new(&program);
    assert_eq!(
        normal.run(0, None, 100).unwrap(),
        Yield::Timer { until_ms: 1000 }
    );
    assert_eq!(
        normal.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 26 }
    );

    let mut skipping = Vm::new(&program);
    skipping.set_fast_forwarding(true);
    assert_eq!(
        skipping.run(0, None, 100).unwrap(),
        Yield::Timer { until_ms: 25 }
    );
    assert_eq!(
        skipping.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 25 }
    );
    assert_eq!(skipping.run(25, None, 100).unwrap(), Yield::End);
}

#[test]
fn voice_shorthand_preserves_filenames_and_selects_the_right_channel() {
    use rnscripter::AudioEvent;

    let program = Program::parse("*start\nv0007:if 1=1 dv0009\nend\n").unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
    assert_eq!(
        vm.take_audio(),
        [
            AudioEvent::LegacyWave {
                path: "wav/0007.wav".into(),
                repeat: false,
            },
            AudioEvent::Wave {
                channel: 0,
                path: "voice/0009.wav".into(),
                repeat: false,
            },
        ]
    );
}

#[test]
fn wave_demo_keeps_script_wave_playback_during_fast_forward() {
    use rnscripter::AudioEvent;

    for (define, expects_wave) in [("", false), ("mode_wave_demo\n", true)] {
        let source = format!("*define\n{define}game\n*start\nclick\ndwave 0,\"line.wav\"\nend");
        let program = Program::parse(&source).unwrap();
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
        vm.set_fast_forwarding(true);
        assert_eq!(
            vm.run(1, Some(Input::AdvanceSilently), 100).unwrap(),
            Yield::End
        );
        assert_eq!(
            vm.take_audio()
                .iter()
                .any(|event| matches!(event, AudioEvent::Wave { .. })),
            expects_wave
        );
    }
}

#[test]
fn background_resolves_string_expressions_before_loading_an_image() {
    let program = Program::parse(
        r##"*define
filelog
stralias palette,#12AB34
stralias filename,"cover"
game
*start
bg palette,1
click
mov $0,"#11"+"2233"
bg $0,1
click
bg #123456+"",1
click
bg "white",1
click
bg filename+".bmp",1
end
"##,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().background, Background::Color([0x12, 0xab, 0x34]));
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().background, Background::Color([0x11, 0x22, 0x33]));
    assert_eq!(
        vm.run(2, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().background, Background::Color([0x12, 0x34, 0x56]));
    assert_eq!(
        vm.run(3, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().background, Background::Color([255; 3]));
    assert_eq!(
        vm.run(4, Some(Input::Advance), 100).unwrap(),
        Yield::ImageAccess("cover.bmp")
    );
    assert_eq!(
        vm.run(5, Some(Input::ImageAccessed(true)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(vm.scene().background, Background::Image("cover.bmp".into()));
}

#[test]
fn dll_effects_use_a_timed_crossfade_in_inline_and_tagged_transitions() {
    use rnscripter::Effect;

    let program = Program::parse(
        r#"*define
filelog
effect 2,99,500,"plug-in.dll/option"
game
*start
bg black,1
click
bg white,99,1000,"effectdll.dll"
click
bg black,2
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        vm.run(2, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 1002 }
    );
    assert_eq!(
        vm.scene().effect.as_ref(),
        Some(&Effect {
            kind: 10,
            duration_ms: 1000,
            mask: None
        })
    );
    assert_eq!(
        vm.run(1001, None, 100).unwrap(),
        Yield::Timer { until_ms: 1002 }
    );
    assert_eq!(vm.run(1002, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        vm.run(1003, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 1503 }
    );
    assert_eq!(
        vm.scene().effect.as_ref(),
        Some(&Effect {
            kind: 10,
            duration_ms: 500,
            mask: None
        })
    );
    assert_eq!(vm.run(1503, None, 100).unwrap(), Yield::End);
}

#[test]
fn dialogue_waits_for_the_automatic_window_effect_before_revealing() {
    let program = Program::parse(
        r#"*define
windoweffect 10,1000
linepage
pretextgosub *before_text
game
*start
setwindow 10,20,20,3,16,16,0,0,0,0,0,#888888,0,0,319,239
bg white,1
[speed]!s0
[dialogue]甲乙@
end
*before_text
inc %0
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(
        vm.run(10, None, 100).unwrap(),
        Yield::Timer { until_ms: 1010 }
    );
    assert!(vm.scene().text_window_visible);
    assert_eq!(vm.scene().visible_text(), "");
    assert_eq!(vm.number(0), 1);

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state_at(500).unwrap(), 900)
        .unwrap();
    assert_eq!(
        restored.run(1409, None, 100).unwrap(),
        Yield::Timer { until_ms: 1410 }
    );
    assert_eq!(restored.scene().visible_text(), "");
    assert_eq!(restored.run(1410, None, 100).unwrap(), Yield::Advance);
    assert_eq!(restored.scene().visible_text(), "甲乙");
    assert_eq!(restored.number(0), 2);
}

#[test]
fn sprite_loading_waits_for_the_window_to_close() {
    let program = Program::parse(
        r#"*define
filelog
windoweffect 10,8
game
*start
texton
lsp 3,"sprite.bmp",12,24
print 1
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 8 });
    assert_eq!(vm.run(8, None, 100).unwrap(), Yield::Timer { until_ms: 16 });
    assert!(!vm.scene().text_window_visible);
    assert!(vm.scene().sprites.is_empty());
    assert_eq!(
        vm.run(16, None, 100).unwrap(),
        Yield::ImageAccess("sprite.bmp")
    );
    assert_eq!(
        vm.run(16, Some(Input::ImageAccessed(true)), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().sprites[&3].image, "sprite.bmp");
}

#[test]
fn scene_effect_waits_for_the_dialogue_window_to_close() {
    let program = Program::parse(
        r#"*define
windoweffect 10,8
game
*start
bg white,1
texton
if 1=1 bg black,10,40
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 8 });
    assert!(vm.scene().text_window_visible);
    assert_eq!(vm.run(8, None, 100).unwrap(), Yield::Timer { until_ms: 16 });
    assert!(!vm.scene().text_window_visible);
    assert_eq!(vm.scene().background, Background::Color([255; 3]));

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state_at(12).unwrap(), 100)
        .unwrap();
    assert_eq!(
        restored.run(103, None, 100).unwrap(),
        Yield::Timer { until_ms: 104 }
    );
    assert_eq!(restored.scene().background, Background::Color([255; 3]));
    assert_eq!(
        restored.run(104, None, 100).unwrap(),
        Yield::Timer { until_ms: 144 }
    );
    assert_eq!(restored.scene().background, Background::Color([0; 3]));
    assert_eq!(restored.run(144, None, 100).unwrap(), Yield::Advance);
}

#[test]
fn button_wait_starts_after_the_window_closes() {
    for command in ["btnwait", "btnwait2"] {
        let program = Program::parse(&format!(
            "*define\nwindoweffect 10,8\ngame\n*start\ntexton\n\
             btntime 30\n{command} %0\ngetbtntimer %1\nend\n"
        ))
        .unwrap();
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 8 });
        assert_eq!(vm.run(8, None, 100).unwrap(), Yield::Timer { until_ms: 16 });
        assert!(!vm.scene().text_window_visible);
        assert_eq!(vm.run(16, None, 100).unwrap(), Yield::Button);
        assert_eq!(vm.run(45, None, 100).unwrap(), Yield::Button);
        assert_eq!(vm.run(46, None, 100).unwrap(), Yield::End);
        assert_eq!(vm.number(1), 30);

        for preserve in ["erasetextwindow 0", "btnnowindowerase"] {
            let program = Program::parse(&format!(
                "*define\nwindoweffect 10,8\ngame\n*start\ntexton\n{preserve}\n{command} %0\nend\n"
            ))
            .unwrap();
            let mut vm = Vm::new(&program);
            assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 8 });
            assert_eq!(vm.run(8, None, 100).unwrap(), Yield::Button);
            assert!(vm.scene().text_window_visible);
        }
    }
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

#[test]
fn texthide_and_textshow_toggle_dialogue_without_changing_its_window() {
    let program = Program::parse(
        r#"*start
setwindow 10,20,12,3,16,16,0,0,0,0,0,#808080,0,0,159,79
`Line@
texthide
gettext $0
click
textshow
click
textoff
textshow
click
end
"#,
    )
    .unwrap();
    let glyphs = |vm: &Vm<'_>| {
        let mut text = String::new();
        vm.scene()
            .position_dialogue(|glyph| {
                text.push(glyph.character);
                Ok::<_, std::convert::Infallible>(())
            })
            .unwrap();
        text
    };
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(glyphs(&vm), "Line");
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(vm.scene().text_window_visible);
    assert!(glyphs(&vm).is_empty());
    assert_eq!(vm.string(0), "Line");

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert!(restored.scene().text_window_visible);
    assert!(glyphs(&restored).is_empty());
    assert_eq!(
        restored.run(11, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(glyphs(&restored), "Line");
    assert_eq!(
        restored.run(12, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(!restored.scene().text_window_visible);
}

#[test]
fn windowchip_follows_text_window_transitions_after_restore() {
    let program = Program::parse(
        r#"*define
windowchip 2
windoweffect 10,8
game
*start
lsph 2,"chip.bmp",0,0
lsp 3,"unrelated.bmp",0,0
texton
click
systemcall windowerase
textoff
print 1
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 8 });
    assert!(vm.scene().text_window_visible);
    assert!(vm.scene().sprites[&2].visible);
    assert!(!vm.scene().sprites.contains_key(&3));

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 100)
        .unwrap();
    assert_eq!(restored.run(108, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        restored.run(109, Some(Input::Advance), 100).unwrap(),
        Yield::System(SystemRequest::WindowErase)
    );
    restored.set_window_erased(true);
    assert!(!restored.scene().sprites[&2].visible);
    restored.set_window_erased(false);
    assert!(restored.scene().sprites[&2].visible);
    assert_eq!(
        restored.run(110, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 118 }
    );
    assert!(!restored.scene().text_window_visible);
    assert!(!restored.scene().sprites[&2].visible);
    assert_eq!(restored.run(118, None, 100).unwrap(), Yield::Advance);
    assert!(!restored.scene().sprites[&2].visible);
    assert!(restored.scene().sprites[&3].visible);
}

#[test]
fn sprite_motion_preserves_separate_layers_and_pending_transforms_across_save() {
    let program = Program::parse(
        r#"*define
    game
    *start
    lsp 3,"a.bmp",10,20,120
    lsph2 3,"b.bmp",300,200,100,100,0
    vsp2 3,1
    print 1
    msp 3,4,-2,200
    msp2 3,15,-10,-150,20,90,-100
    click
    print 1
    click
    amsp 3,5,2,110
    amsp2 3,150,100,100,200,45
    print 1
    click
    csp2 -1
    print 1
    click
    end
    "#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().sprites[&3].x, 10);
    assert_eq!(vm.scene().extended_sprites[&3].x, 300);
    let saved = vm.save_state().unwrap();
    let mut vm = Vm::new(&program);
    vm.restore_state(&saved, 0).unwrap();

    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    let ordinary = &vm.scene().sprites[&3];
    assert_eq!((ordinary.x, ordinary.y, ordinary.opacity), (14, 18, 255));
    let extended = &vm.scene().extended_sprites[&3];
    assert_eq!((extended.x, extended.y, extended.opacity), (315, 190, 155));
    let transform = extended.transform.unwrap();
    assert_eq!(transform.scale_percent, [-50, 120]);
    assert_eq!(transform.angle_degrees_ccw, 90);

    assert_eq!(
        vm.run(2, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    let extended = &vm.scene().extended_sprites[&3];
    assert_eq!((extended.x, extended.y, extended.opacity), (150, 100, 155));
    assert_eq!(extended.transform.unwrap().scale_percent, [100, 200]);
    assert_eq!(vm.scene().sprites[&3].x, 5);
    assert_eq!(
        vm.run(3, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(vm.scene().extended_sprites.is_empty());
    assert!(vm.scene().sprites.contains_key(&3));
}

#[test]
fn sprite_cell_changes_are_published_and_restored_with_the_scene() {
    let program = Program::parse(
        "*start\nlsp 1,\":a/3,0,3;sheet.jpg\",10,20\nprint 1\ncell 1,8\nclick\nprint 1\nclick\ncell 1,-1\nprint 1\nclick\nend",
    )
    .unwrap();
    let mut original = Vm::new(&program);
    assert_eq!(original.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(original.scene().sprites[&1].cell, 0);
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&original.save_state().unwrap(), 0)
        .unwrap();
    assert_eq!(
        restored.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.scene().sprites[&1].cell, 2);
    assert_eq!(
        restored.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.scene().sprites[&1].cell, 0);
}

#[test]
fn timed_sprite_cells_continue_during_dialogue_and_resume_after_load() {
    let program = Program::parse(
        r#"*start
lsp 1,":c/3,<10,20,30>,0;sheet.png",0,0
lsp 2,":c/3,<10,20,30>,1;sheet.png",12,0
lsp 3,":c/3,<10,20,30>,2;sheet.png",24,0
print 1
click
end
"#,
    )
    .unwrap();
    let cells = |vm: &Vm<'_>| [1, 2, 3].map(|slot| vm.scene().sprites[&slot].cell);
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(100, None, 100).unwrap(), Yield::Advance);
    assert_eq!(cells(&vm), [0, 0, 0]);
    assert_eq!(vm.next_animation_update(), Some(110));
    assert!(!vm.update_animations(109));
    assert!(vm.update_animations(110));
    assert_eq!(cells(&vm), [1, 1, 1]);
    assert!(vm.update_animations(160));
    assert_eq!(cells(&vm), [0, 2, 1]);

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state_at(175).unwrap(), 1000)
        .unwrap();
    assert_eq!(cells(&restored), [1, 2, 1]);
    assert_eq!(restored.next_animation_update(), Some(1005));
    assert!(!restored.update_animations(1004));
    assert!(restored.update_animations(1005));
    assert_eq!(cells(&restored), [1, 2, 0]);
    assert!(restored.update_animations(1015));
    assert_eq!(cells(&restored), [2, 2, 1]);

    let late = 240_001_015;
    assert_eq!(restored.run(late, None, 100).unwrap(), Yield::Advance);
    assert_eq!(cells(&restored), [2, 2, 1]);
    assert_eq!(restored.next_animation_update(), Some(late + 20));
}

#[test]
fn locate_moves_the_insertion_cursor_without_moving_existing_dialogue() {
    let program = Program::parse(
        r#"*start
setwindow 10,20,4,8,20,20,0,0,0,0,0,#ffffff,0,0,199,199
`A/
locate 3,1
getcursorpos %0,%1
`B/
locate -1,2
click
`C/
locate -1,3
getcursorpos %2,%3
end
"#,
    )
    .unwrap();
    let positions = |vm: &Vm<'_>| {
        let mut positions = Vec::new();
        vm.scene()
            .position_dialogue(|glyph| {
                positions.push((glyph.character, glyph.origin));
                Ok::<_, std::convert::Infallible>(())
            })
            .unwrap();
        positions
    };
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!([vm.number(0), vm.number(1)], [70, 40]);
    assert_eq!(positions(&vm), [('A', [10, 20]), ('B', [70, 40])]);

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(
        restored.run(11, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert_eq!([restored.number(2), restored.number(3)], [10, 100]);
    assert_eq!(
        positions(&restored),
        [('A', [10, 20]), ('B', [70, 40]), ('C', [80, 60])]
    );
    restored.set_text_translator(|text| (text == "A").then(|| "甲乙".into()));
    assert_eq!(
        positions(&restored),
        [
            ('甲', [10, 20]),
            ('乙', [30, 20]),
            ('B', [70, 40]),
            ('C', [80, 60])
        ]
    );
}

#[test]
fn japanese_line_break_rules_keep_punctuation_with_its_text() {
    let program = Program::parse(
        r#"*start
setwindow 10,20,2,3,16,20,4,0,0,0,0,#ffffff,0,0,199,199
甲乙、@/
getcursorpos %0,%1
textclear
kinsoku off
甲乙、@/
getcursorpos %2,%3
setwindow 10,20,3,2,16,20,4,0,0,0,0,#ffffff,0,0,199,199
tateyoko 1
setkinsoku "！","（"
addkinsoku "。",""
kinsoku on
甲乙。@/
getcursorpos %4,%5
end
"#,
    )
    .unwrap();
    let positions = |vm: &Vm<'_>| {
        let mut positions = Vec::new();
        vm.scene()
            .position_dialogue(|glyph| {
                positions.push((glyph.character, glyph.origin));
                Ok::<_, std::convert::Infallible>(())
            })
            .unwrap();
        positions
    };
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        positions(&vm),
        [('甲', [10, 20]), ('乙', [10, 40]), ('、', [30, 40])]
    );
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!([vm.number(0), vm.number(1)], [10, 60]);
    assert_eq!(
        positions(&vm),
        [('甲', [10, 20]), ('乙', [30, 20]), ('、', [10, 40])]
    );
    assert_eq!(
        vm.run(2, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!([vm.number(2), vm.number(3)], [30, 40]);
    assert_eq!(
        positions(&vm),
        [('甲', [50, 20]), ('乙', [30, 20]), ('。', [30, 40])]
    );
    assert_eq!(vm.run(3, Some(Input::Advance), 100).unwrap(), Yield::End);
    assert_eq!([vm.number(4), vm.number(5)], [10, 20]);
}

#[test]
fn standing_portrait_animation_rebases_staged_and_visible_cells() {
    use rnscripter::StandingPosition::{Center, Left};

    let program = Program::parse(
        r#"*start
ld l,":c/2,10,0;left.png",1
ld c,":c/2,15,0;center.png",0
click
print 1
click
cl l,1
click
bg #111111,1
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(100, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().standing_cell(Left), 0);
    assert!(!vm.scene().standing.contains_key(&Center));
    assert_eq!(vm.next_animation_update(), Some(110));

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state_at(125).unwrap(), 1000)
        .unwrap();
    assert_eq!(restored.scene().standing_cell(Left), 0);
    assert!(!restored.scene().standing.contains_key(&Center));
    assert_eq!(restored.next_animation_update(), Some(1005));
    assert_eq!(
        restored.run(1000, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(restored.scene().standing.contains_key(&Center));
    assert_eq!(restored.scene().standing_cell(Center), 1);
    assert!(restored.update_animations(1005));
    assert_eq!(restored.scene().standing_cell(Left), 1);
    assert_eq!(restored.scene().standing_cell(Center), 0);

    assert_eq!(
        restored.run(1005, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(!restored.scene().standing.contains_key(&Left));
    assert_eq!(restored.next_animation_update(), Some(1020));
    assert_eq!(
        restored.run(1005, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(restored.scene().standing.is_empty());
    assert_eq!(restored.next_animation_update(), None);
}

#[test]
fn standing_order_and_load_time_baselines_survive_save() {
    use rnscripter::StandingPosition::{Center, Left, Right};

    let program = Program::parse(
        r#"*start
underline 100
ld l,"left.png",1
underline 120
ld c,"center.png",1
underline 140
ld r,"right.png",1
humanorder "l-r",0
click
print 1
click
ld c,"new-center.png",1
humanorder "clr",1
click
end
"#,
    )
    .unwrap();
    let order = |vm: &Vm<'_>| {
        vm.scene()
            .standing_back_to_front()
            .map(|(position, _)| position)
            .collect::<Vec<_>>()
    };
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(1, None, 100).unwrap(), Yield::Advance);
    assert_eq!(order(&vm), [Left, Center, Right]);
    assert_eq!(vm.scene().standing_baseline(Left), Some(100));
    assert_eq!(vm.scene().standing_baseline(Center), Some(120));
    assert_eq!(vm.scene().standing_baseline(Right), Some(140));

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(order(&restored), [Left, Center, Right]);
    assert_eq!(
        restored.run(10, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(order(&restored), [Right, Left]);
    assert_eq!(restored.scene().standing_baseline(Center), Some(120));
    assert_eq!(
        restored.run(10, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(order(&restored), [Right, Left, Center]);
    assert_eq!(restored.scene().standing_baseline(Center), Some(140));
}

#[test]
fn sprite_masks_are_independent_and_preserve_each_sprites_visibility_after_load() {
    let program = Program::parse(
        r#"*start
lsp 1,":c/2,20,0;normal.bmp",0,0
lsph 2,"hidden.bmp",0,0
lsp2 1,":c/2,50,0;extended.bmp",10,10,100,100,0
ld c,"portrait.bmp",1
allsphide
getspmode %0,1
getspmode %1,2
click
allsp2hide
click
allspresume
click
allsp2resume
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!([vm.number(0), vm.number(1)], [1, 0]);
    assert!(vm.scene().sprites_hidden);
    assert!(!vm.scene().extended_sprites_hidden);
    assert_eq!(vm.scene().standing_back_to_front().count(), 0);
    assert_eq!(vm.next_animation_update(), Some(50));
    assert!(!vm.update_animations(20));
    assert_eq!(vm.scene().sprites[&1].cell, 1);
    assert_eq!(
        vm.run(20, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.next_animation_update(), None);
    let saved = vm.save_state().unwrap();

    vm.restore_state(&saved, 100).unwrap();
    assert!(vm.scene().sprites_hidden);
    assert!(vm.scene().extended_sprites_hidden);
    assert_eq!(
        vm.run(100, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(!vm.scene().sprites_hidden);
    assert!(vm.scene().extended_sprites_hidden);
    assert!(vm.scene().sprites[&1].visible);
    assert!(!vm.scene().sprites[&2].visible);
    assert_eq!(vm.scene().standing_back_to_front().count(), 1);
    assert_eq!(vm.next_animation_update(), Some(120));
    assert_eq!(
        vm.run(100, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(!vm.scene().extended_sprites_hidden);
    assert!(vm.scene().extended_sprites[&1].visible);
}

#[test]
fn getnextline_follows_the_dialogue_grid_without_skipping_a_full_row() {
    let program = Program::parse(
        r#"*start
setwindow 10,20,2,4,16,18,4,2,0,0,0,#ffffff,0,0,319,239
あい/
getcursorpos %0,%1
getnextline %2,%3
tateyoko 1
textclear
あいうえお/
getnextline %4,%5
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!([vm.number(0), vm.number(1)], [10, 40]);
    assert_eq!([vm.number(2), vm.number(3)], [10, 40]);
    assert_eq!([vm.number(4), vm.number(5)], [-10, 20]);
}

#[test]
fn english_dialogue_preserves_ascii_text_and_wait_markers() {
    let source = "*define\n*setup\nenglish\ngame\n*start\n>Peter:\t 50%; $2@ Next page\\\nend\n";
    for encoding in [
        rnscripter::ScriptEncoding::Utf8,
        rnscripter::ScriptEncoding::ShiftJis,
    ] {
        let program =
            Program::from_bytes(source.as_bytes(), rnscripter::ScriptFormat::Plain, encoding)
                .unwrap();
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
        assert_eq!(vm.scene().visible_text(), "Peter: 50%; $2");
        assert_eq!(
            vm.run(0, Some(Input::Advance), 100).unwrap(),
            Yield::Advance
        );
        assert_eq!(vm.scene().visible_text(), "Peter: 50%; $2 Next page");
        assert_eq!(vm.run(0, Some(Input::Advance), 100).unwrap(), Yield::End);
        assert!(vm.scene().visible_text().is_empty());
    }
    assert_eq!(
        Program::parse("*define\ngame\n*start\nenglish\nend")
            .unwrap_err()
            .line,
        Some(4)
    );
}

#[test]
fn string_commands_follow_the_scripts_byte_encoding() {
    use rnscripter::{ScriptEncoding, ScriptFormat};

    for (encoding, byte_length, second_start, formatted, ordering) in [
        (ScriptEncoding::ShiftJis, 4, 2, "－４２", -1),
        (ScriptEncoding::Utf8, 7, 3, "-42", 1),
    ] {
        let script = format!(
            r#"*start
mov $0,"日Aｶ"
len %0,$0
mid $1,$0,0,{second_start}
mid $2,$0,{second_start},-1
mid $3,$0,-1,2
itoa2 $4,-42
atoi %1,"  -17px"
atoi %2,"+8ms"
atoi %3,"-2147483648"
atoi %4,"x12"
mov $5,"ｶ"
cmp %5,$5,"躾"
cmp %6,"躾",$5
cmp %7,$5,"ｶ"
if $5<"躾" mov %8,1
notif "躾">$5 mov %9,1
mid $6,$0,0,1
if $6=$6 mov %10,1
end
"#,
        );
        let bytes = if encoding == ScriptEncoding::ShiftJis {
            encoding_rs::SHIFT_JIS.encode(&script).0.into_owned()
        } else {
            script.as_bytes().to_vec()
        };
        let program = Program::from_bytes(&bytes, ScriptFormat::Plain, encoding).unwrap();
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
        assert_eq!(vm.number(0), byte_length);
        assert_eq!(
            [vm.string(1), vm.string(2), vm.string(3), vm.string(4)],
            ["日", "Aｶ", "", formatted]
        );
        assert_eq!(
            [vm.number(1), vm.number(2), vm.number(3), vm.number(4)],
            [-17, 8, i32::MIN, 0]
        );
        assert_eq!(
            [vm.number(5), vm.number(6), vm.number(7)],
            [ordering, -ordering, 0]
        );
        assert_eq!(
            [vm.number(8), vm.number(9)],
            [i32::from(ordering < 0), i32::from(ordering > 0)],
            "{encoding:?}"
        );
        assert_eq!(vm.number(10), 1);
    }
}

#[test]
fn split_assigns_mixed_destinations_and_trig_uses_fixed_point() {
    let program = Program::parse(
        r#"*start
dim ?0[1]
split "日本語|  -15px||3|unused","|",$0,?0[0],$1,%0
splitstring "甲、乙","、",$2,$3,$4,%1
mov %2,?0[0]
sin %3,90
cos %4,180
tan ?0[1],30
mov %5,?0[1]
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
    assert_eq!(
        [
            vm.string(0),
            vm.string(1),
            vm.string(2),
            vm.string(3),
            vm.string(4)
        ],
        ["日本語", "", "甲", "乙", ""]
    );
    assert_eq!(
        (0..6).map(|slot| vm.number(slot)).collect::<Vec<_>>(),
        [3, 0, -15, 1000, -1000, 577]
    );
}

#[test]
fn transparency_defaults_follow_new_assets_and_preserve_explicit_tags() {
    use rnscripter::{ImageSpec, ImageTransparency, StandingPosition};

    let program = Program::parse(
        r#"*define
transmode alpha
filelog
game
*start
lsph 0,":/2;Art\Sheet.bmp",0,0
if fchk "art/sheet.BMP" mov %0,1
`Save here.\
lsp2 1,"plain.bmp",80,80,100,100,0
lsp 2,":r;explicit.bmp",0,0
ld c,"portrait.bmp",1
`Sprites loaded.\
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(
        vm.run(0, None, 100).unwrap(),
        Yield::ImageAccess("Art\\Sheet.bmp")
    );
    assert_eq!(
        vm.run(0, Some(Input::ImageAccessed(true)), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.number(0), 1);
    let saved = vm.save_state().unwrap();
    let mut vm = Vm::new(&program);
    vm.restore_state(&saved, 0).unwrap();
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::ImageAccess("plain.bmp")
    );
    assert_eq!(
        vm.run(0, Some(Input::ImageAccessed(true)), 100).unwrap(),
        Yield::ImageAccess("explicit.bmp")
    );
    assert_eq!(
        vm.run(0, Some(Input::ImageAccessed(true)), 100).unwrap(),
        Yield::ImageAccess("portrait.bmp")
    );
    assert_eq!(
        vm.run(0, Some(Input::ImageAccessed(true)), 100).unwrap(),
        Yield::Advance
    );
    let image = |raw| ImageSpec::parse(raw, ImageTransparency::KeyTopLeft).unwrap();
    let scene = vm.scene();
    let sheet = image(&scene.sprites[&0].image);
    assert_eq!(sheet.path, "Art\\Sheet.bmp");
    assert_eq!(sheet.cells, 2);
    assert_eq!(sheet.transparency, ImageTransparency::Alpha);
    assert_eq!(
        image(&scene.extended_sprites[&1].image).transparency,
        ImageTransparency::Alpha
    );
    assert_eq!(
        image(&scene.sprites[&2].image).transparency,
        ImageTransparency::KeyTopRight
    );
    assert_eq!(
        image(&scene.standing[&StandingPosition::Center]).transparency,
        ImageTransparency::Alpha
    );
}

#[test]
fn getversion_allows_scripts_to_pass_the_reference_version_check() {
    let program = Program::parse(
        r#"*start
getversion %0
if %0<296 goto *unsupported
`Title@
end
*unsupported
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    vm.set_allow_unknown_commands(true);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().visible_text(), "Title");
    assert_eq!(vm.number(0), 296);
}

#[test]
fn infix_mod_works_in_assignments_and_conditions() {
    let program = Program::parse(
        r#"*start
mov %0,12 mod 5
mov %1,1+12mod5*2
mov %2,%1mod%0
if %1 mod 3=2 goto *match
end
*match
if %2=1 mode_ext
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
    assert_eq!([vm.number(0), vm.number(1), vm.number(2)], [2, 5, 1]);
    assert!(vm.auto_mode_menu());
}

#[test]
fn condition_chains_support_or_and_negate_each_notif_comparison() {
    let program = Program::parse(
        r#"*define
game
*start
if %0=1 || %0=0 mov %1,1
if %0=1 | %0=2 mov %2,1:mov %3,1
notif %0=0 && %0=1 mov %4,1
notif %0=1 & %0=2 mov %5,1
notif %0=0 || %0=1 mov %6,1
notif %0=0 | %0=0 mov %7,1
if %0=1 && 1/0=0 mov %8,1
if "a|b"="a|b" | %0=1 mov %9,1
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
    assert_eq!(
        (1..=9).map(|id| vm.number(id)).collect::<Vec<_>>(),
        [1, 0, 0, 0, 1, 1, 0, 0, 1]
    );

    let mixed = Program::parse("*start\nif 1=1 & 1=1 | 1=1 end\n").unwrap();
    let mut vm = Vm::new(&mixed);
    let error = vm.run(0, None, 100).unwrap_err();
    assert_eq!(error.message, "cannot mix & and | in a condition");
}

#[test]
fn skip_counts_source_lines_and_discards_same_line_commands() {
    let program = Program::parse(
        r#"*define
labellog
game
*start
*repeat
inc %0
if %0<2 skip -2
skip 2:mov %1,99
; The target is two source lines below the skip.
*landing
if lchk *landing mov %1,1
skip 0:mov %2,99
mov %2,2
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
    assert_eq!([vm.number(0), vm.number(1), vm.number(2)], [2, 1, 2]);

    let program = Program::parse("*start\nskip -20\nend\n").unwrap();
    let error = Vm::new(&program).run(0, None, 100).unwrap_err();
    assert_eq!(error.message, "skip target is outside the script");
}

#[test]
fn nested_conditions_guard_the_rest_of_the_source_line() {
    let program = Program::parse(
        r#"*start
if 1=1 notif 0=1 _if 2=2 mov %0,1:mov %1,1
if 1=1 if 2=0 mov %2,1:mov %3,1
if 1=0 if 1/0=0 mov %4,1:mov %5,1
mov %6,1
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
    assert_eq!(
        (0..=6).map(|index| vm.number(index)).collect::<Vec<_>>(),
        [1, 1, 0, 0, 0, 0, 1]
    );
}

#[test]
fn concatenated_strings_work_in_commands_and_conditions_after_loading() {
    let program = Program::parse(
        r#"*define
labellog
stralias prefix,"画面"
stralias marker,"+|"
stralias route,"*rou"
stralias palette,#12AB34
game
*start
mov $1,"終"
mov $2,"te"
mov $0,prefix + marker + $1
mov $4,palette + #567890
add $0,"/"+$1
click
if prefix + marker + $1 + "/" + $1 = $0 + "" && %0+1=1 mov %0,1
gosub *Han + "dle",* Ta + "il"
mov %0,99
*resume
if lchk *Han + "dle" goto route + $2
end
*route
if #12AB34 + #567890 = $4 if *Ta + "il"=$3 & $3="*tail" & lchk "*ROU" + $2 mov %1,2
end
*handle
click
getparam $3
goto * + "continue"
*continue
return *r + "esume"
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.string(0), "画面+|終/終");
    let saved = vm.save_state().unwrap();
    let mut restored = Vm::new(&program);
    restored.restore_state(&saved, 0).unwrap();
    assert_eq!(
        restored.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    let saved = restored.save_state().unwrap();
    let label_log = restored.save_label_log().unwrap();
    let mut restored = Vm::new(&program);
    restored.restore_label_log(&label_log).unwrap();
    restored.restore_state(&saved, 0).unwrap();
    assert_eq!(
        restored.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert_eq!([restored.number(0), restored.number(1)], [1, 2]);
}

#[test]
fn jumpb_restores_the_last_visited_marker_across_a_forward_jump_and_save() {
    let program = Program::parse(
        r#"*start
~: inc %0
if %0=2 goto *finish
jumpf
mov %0,99
~ click
jumpb
*finish
jumpf
mov %0,100
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.number(0), 1);
    let saved = vm.save_state().unwrap();
    let mut restored = Vm::new(&program);
    restored.restore_state(&saved, 0).unwrap();
    assert_eq!(
        restored.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert_eq!(restored.number(0), 2);
}

#[test]
fn clickstr_groups_punctuation_and_resumes_expanded_dialogue_after_a_save() {
    use rnscripter::{ScriptEncoding, ScriptFormat};

    let source = r#"*start
clickstr "。？！`!",0
mov $0,"？！"
あ$0 {%2,3}次_。は。@後!終
clickstr "",0
次!行
end
"#;
    for encoding in [ScriptEncoding::Utf8, ScriptEncoding::ShiftJis] {
        let bytes = if encoding == ScriptEncoding::ShiftJis {
            encoding_rs::SHIFT_JIS.encode(source).0.into_owned()
        } else {
            source.as_bytes().to_vec()
        };
        let program = Program::from_bytes(&bytes, ScriptFormat::Plain, encoding).unwrap();
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
        assert_eq!(vm.scene().text, "あ？！");
        assert_eq!(vm.number(2), 0);
        let mut restored = Vm::new(&program);
        restored
            .restore_state(&vm.save_state().unwrap(), 0)
            .unwrap();
        assert_eq!(
            restored.run(0, Some(Input::Advance), 100).unwrap(),
            Yield::Advance
        );
        assert_eq!(restored.scene().text, "あ？！次。は。");
        assert_eq!(restored.number(2), 3);
        assert_eq!(
            restored.run(0, Some(Input::Advance), 100).unwrap(),
            Yield::Advance
        );
        assert_eq!(restored.scene().text, "あ？！次。は。後!");
        assert_eq!(
            restored.run(0, Some(Input::Advance), 100).unwrap(),
            Yield::End
        );
        assert_eq!(restored.scene().text, "あ？！次。は。後!終\n次!行\n");
    }
}

#[test]
fn explicit_wait_escapes_preserve_text_and_variable_boundaries_in_both_encodings() {
    use rnscripter::{ScriptEncoding, ScriptFormat};

    for (encoding, formatted) in [
        (ScriptEncoding::Utf8, "7"),
        (ScriptEncoding::ShiftJis, "７"),
    ] {
        let source = r#"*start
numalias slot_,2
mov %2,7
_@ソ_\続
`left_@center_\right_keep
前%2_@3%slot_@後
end
"#;
        let bytes = if encoding == ScriptEncoding::ShiftJis {
            encoding_rs::SHIFT_JIS.encode(source).0.into_owned()
        } else {
            source.as_bytes().to_vec()
        };
        let program = Program::from_bytes(&bytes, ScriptFormat::Plain, encoding).unwrap();
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
        let prefix = format!("ソ続\nleftcenterright_keep\n前{formatted}3{formatted}");
        assert_eq!(vm.scene().text, prefix);
        assert_eq!(vm.run(0, Some(Input::Advance), 100).unwrap(), Yield::End);
        assert_eq!(vm.scene().text, format!("{prefix}後\n"));
    }
}

#[test]
fn tablegoto_selects_a_label_by_zero_based_index_and_falls_through_outside_the_table() {
    let program = Program::parse(
        r#"*define
stralias route,"*second"
game
*start
tablegoto -1,*missing:inc %0
tablegoto 2,*missing,*missing:inc %0
tablegoto 0:inc %0
tablegoto %0-2,*missing,route
mov %0,99
*second
tablegoto 0,*done,*missing
mov %0,100
*done
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
    assert_eq!(vm.number(0), 3);
}

#[test]
fn tablegosub_calls_the_selected_label_and_returns_to_the_next_command() {
    let program = Program::parse(
        r#"*start
tablegosub -1,*missing:inc %0
tablegosub 2,*missing,*missing:inc %0
tablegosub 0,*plain,*unused:inc %0
tablegosub %0-2,*missing,*with_args,42,"selected":inc %0
end
*plain
mov %1,1
return
*unused
mov %1,99
return
*with_args
getparam %2,$3
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
    assert_eq!([vm.number(0), vm.number(1), vm.number(2)], [4, 1, 42]);
    assert_eq!(vm.string(3), "selected");
}

#[test]
fn standard_choices_stop_automatic_playback_before_the_player_chooses() {
    for command in [
        r#"select "Continue",*branch"#,
        r#"selgosub "Continue",*branch"#,
        r#"selnum %1,"Continue""#,
    ] {
        let program = Program::parse(&format!(
            "*start\n{command}\nisskip %0\nend\n*branch\nisskip %0\nend\n"
        ))
        .unwrap();
        for auto_mode in [true, false] {
            let mut vm = Vm::new(&program);
            vm.set_auto_mode(auto_mode, 0);
            vm.set_fast_forwarding(!auto_mode);
            assert!(matches!(vm.run(0, None, 100).unwrap(), Yield::Choice(_)));
            assert!(!vm.auto_mode(), "{command}");
            assert_eq!(vm.take_stop_skip_request(), !auto_mode, "{command}");
            assert_eq!(vm.run(1, Some(Input::Choose(0)), 100).unwrap(), Yield::End);
            assert_eq!(vm.number(0), 0, "{command}");
        }
    }
}

#[test]
fn isskip_reports_live_playback_mode_with_auto_mode_taking_priority() {
    let program = Program::parse(
        r#"*start
isskip %0
click
isskip %1
click
isskip %2
click
skipoff
isskip %3
autoclick 25
isskip %4
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.number(0), 0);

    vm.set_fast_forwarding(true);
    assert_eq!(
        vm.run(0, Some(Input::AdvanceSilently), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.number(1), 1);

    vm.set_auto_mode(true, 0);
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.number(2), 2);

    vm.set_auto_mode(false, 0);
    assert_eq!(
        vm.run(0, Some(Input::AdvanceSilently), 100).unwrap(),
        Yield::End
    );
    assert_eq!([vm.number(3), vm.number(4)], [0, 0]);
    assert!(vm.take_stop_skip_request());
}

#[test]
fn linepage2_keeps_its_line_wait_after_a_punctuation_wait() {
    let program = Program::parse(
        r#"*define
clickstr "。",1
linepage2 1
game
*start
setwindow 0,0,2,2,16,16,0,0,0,0,0,#ffffff,0,0,319,239
甲乙。後
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().text, "甲乙。");
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(vm.scene().text.ends_with('後'));
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(vm.scene().text.ends_with("後\n"));
}

#[test]
fn extended_header_sets_the_stage_and_pointer_bounds() {
    let program = Program::parse(
        "\u{feff};$v2000G1000s1280,720L10000\n*start\nmovemousecursor 1200,680\nend\n",
    )
    .unwrap();
    assert_eq!(program.screen_size(), (1280, 720));
    let mut vm = Vm::new(&program);
    assert_eq!(
        vm.run(0, None, 100).unwrap(),
        Yield::MovePointer([1200, 680])
    );

    for header in [";$S0,720", ";$S1280,4097"] {
        let invalid = Program::parse(&format!("{header}\n*start\nend\n")).unwrap();
        assert_eq!(invalid.screen_size(), (640, 480));
    }
}
