// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{ButtonKey, Input, Program, Vm, Yield};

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
existspbtn 7,13
existspbtn 5,10
btnwait2 %0
btnwait %0
click
btnwait %0
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    vm.set_allow_unknown_commands(true);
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
    for id in [12, 13] {
        assert_eq!(
            restored.run(0, Some(Input::Button(id)), 100).unwrap(),
            Yield::Button
        );
    }
    assert_eq!(restored.number(0), 0);
    assert_eq!(
        restored.run(0, Some(Input::Button(10)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(restored.number(0), 10);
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

#[test]
fn clearing_sprites_removes_only_their_buttons_and_actions_across_restore() {
    for (command, retained, extended) in [
        ("csp 7", &[8][..], true),
        ("csp -1", &[][..], true),
        ("csp2 7", &[17, 8][..], false),
        ("csp2 -1", &[17, 8][..], false),
    ] {
        let program = Program::parse(&format!(
            r#"*start
lsp 7,":c/2;menu.bmp",0,0
lsp 8,":c/3;menu.bmp",30,0
lsp2 7,":c;rotated.bmp",0,0,100,100,0
exbtn 7,17,"S6,(hover.ogg)"
bsp 8,"","P8,2"
{command}
lsp 7,":c/2;portrait.bmp",0,0
lsp 8,":c/3;portrait.bmp",30,0
click
btnwait2 %0
spbtn 7,17
spbtn 8,8
btnwait2 %1
end
"#,
        ))
        .unwrap();
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
        let mut restored = Vm::new(&program);
        restored
            .restore_state(&vm.save_state().unwrap(), 100)
            .unwrap();
        restored.take_audio();
        assert_eq!(
            restored.run(100, Some(Input::Advance), 100).unwrap(),
            Yield::Button
        );
        let scene = restored.scene();
        let buttons: Vec<_> = scene
            .sprite_buttons
            .iter()
            .map(|button| button.id)
            .collect();
        assert_eq!(buttons, retained, "{command}");
        assert_eq!(
            scene.extended_sprites.contains_key(&7),
            extended,
            "{command}"
        );
        assert_eq!(
            restored.run(101, Some(Input::Button(0)), 100).unwrap(),
            Yield::Button
        );
        assert!(restored.set_button_hover(Some(17)));
        assert_eq!(
            restored.take_audio().is_empty(),
            !retained.contains(&17),
            "{command}"
        );
        assert!(restored.set_button_hover(Some(8)));
        let expected_cell = if retained.contains(&8) { 2 } else { 1 };
        assert_eq!(
            restored.scene().sprites[&8].cell,
            expected_cell,
            "{command}"
        );
    }
}

#[test]
fn shift_jis_dialogue_displays_button_values_as_full_width_digits() {
    use rnscripter::{ScriptEncoding, ScriptFormat};

    let source =
        "*start\nbtn 7,0,0,10,10,0,0\nbtnwait2 %0\nmov $1,\"選択\"\n$1の結果は%0です。@\nend\n";
    let (source, _, _) = encoding_rs::SHIFT_JIS.encode(source);
    let program =
        Program::from_bytes(&source, ScriptFormat::Plain, ScriptEncoding::ShiftJis).unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(
        vm.run(0, Some(Input::Button(7)), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().text, "選択の結果は７です。");
}

#[test]
fn extended_button_hover_changes_other_sprites_without_replaying_audio() {
    use rnscripter::AudioEvent;

    let program = Program::parse(
        r#"*start
lsph 1,":s/21,22,1;#888888#FFFFFFPREVIEW",10,20
lsph 2,":c/3;preview.bmp",100,120
lsph 3,":c;badge.bmp",0,0
exbtn_d "P2,0C3"
exbtn 1,7,"P2,2M1,25,35M3,80,90S6,(hover.ogg)"
btnwait %0
click
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert!(vm.scene().sprites[&2].visible);
    assert!(!vm.scene().sprites[&3].visible);
    assert!(vm.set_button_hover(Some(7)));
    assert!(!vm.set_button_hover(Some(7)));
    assert_eq!(vm.scene().sprites[&2].cell, 2);
    assert!(vm.scene().sprites[&3].visible);
    assert_eq!(vm.scene().sprites[&3].x, 80);
    assert_eq!(vm.scene().sprite_buttons[0].hit_origin, Some([10, 20]));
    assert_eq!(vm.scene().sprites[&1].x, 25);
    assert_eq!(vm.scene().sprites[&1].text_font_size, Some([21, 22]));
    assert_eq!(vm.scene().sprites[&1].cell, 1);
    assert_eq!(
        vm.take_audio(),
        [AudioEvent::Wave {
            channel: 6,
            path: "hover.ogg".into(),
            repeat: false
        }]
    );

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 100)
        .unwrap();
    assert_eq!(restored.take_audio(), [AudioEvent::StopAll]);
    assert!(!restored.set_button_hover(Some(7)));
    assert!(restored.set_button_hover(None));
    assert_eq!(restored.scene().sprites[&1].cell, 0);
    assert_eq!(restored.scene().sprites[&2].cell, 0);
    assert!(!restored.scene().sprites[&3].visible);
    assert!(restored.take_audio().is_empty());
    assert_eq!(
        restored.run(100, Some(Input::Button(7)), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.number(0), 7);
}

#[test]
fn button_deadline_rebases_on_restore_and_btndef_clears_it() {
    let program = Program::parse(
        "*start\nbtn 1,0,0,24,24,0,0\nbtntime 50\nbtnwait2 %0\nbtndef clear\nbtnwait %1\nend\n",
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(100, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.button_wait_deadline(), Some(150));
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state_at(120).unwrap(), 1000)
        .unwrap();
    assert_eq!(restored.button_wait_deadline(), Some(1030));
    assert_eq!(restored.run(1029, None, 100).unwrap(), Yield::Button);
    assert_eq!(restored.run(1030, None, 100).unwrap(), Yield::Button);
    assert_eq!(restored.number(0), -2);
    assert_eq!(restored.button_wait_deadline(), None);
    assert_eq!(restored.run(2000, None, 100).unwrap(), Yield::Button);
    assert_eq!(
        restored.run(2000, Some(Input::Button(0)), 100).unwrap(),
        Yield::End
    );
}

#[test]
fn spstr_only_publishes_sprite_changes_on_print() {
    let program = Program::parse(
        r#"*start
lsp 1,":c/2;sheet.bmp",10,20
print 1
spstr "M1,30,40P1,1"
click
print 1
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    let sprite = &vm.scene().sprites[&1];
    assert_eq!((sprite.x, sprite.y, sprite.cell), (10, 20, 0));
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    let sprite = &vm.scene().sprites[&1];
    assert_eq!((sprite.x, sprite.y, sprite.cell), (30, 40, 1));
}

#[test]
fn usewheel_distinguishes_wheel_directions_from_button_timeout() {
    let program = Program::parse(
        "*define\nusewheel\ngame\n*start\nbtnwait2 %0\nbtnwait2 %1\nbtntime 40\nbtnwait2 %2\nend",
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(
        vm.run(0, Some(Input::Wheel { up: true }), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(vm.number(0), -2);
    let saved = vm.save_state().unwrap();
    let mut restored = Vm::new(&program);
    restored.restore_state(&saved, 100).unwrap();
    assert_eq!(
        restored
            .run(110, Some(Input::Wheel { up: false }), 100)
            .unwrap(),
        Yield::Button
    );
    assert_eq!(restored.number(1), -3);
    assert_eq!(restored.run(150, None, 100).unwrap(), Yield::End);
    assert_eq!(restored.number(2), -5);
}

#[test]
fn active_automatic_playback_changes_the_button_timeout_result() {
    let program = Program::parse(
        r#"*define
usewheel
game
*start
btntime 100
btnwait2 %0
autoclick 1000
btnwait2 %1
autoclick 0
menu_automode
textbtnwait %2
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.run(100, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.number(0), -5);
    assert_eq!(vm.input_wait_deadline(), Some(200));
    assert_eq!(vm.run(200, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.number(1), 0);
    assert_eq!(vm.input_wait_deadline(), Some(300));
    assert_eq!(vm.run(300, None, 100).unwrap(), Yield::End);
    assert_eq!(vm.number(2), 0);
}

#[test]
fn repeated_button_waits_reset_the_character_count_for_automatic_dialogue() {
    let program = Program::parse(
        r#"*start
btnnowindowerase
automode_time -30
menu_automode
puttext "Before"
btn 7,0,0,24,24,0,0
btnwait2 %0
btnwait2 %1
puttext "New"
textbtnwait %2
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(
        vm.run(10, Some(Input::Button(7)), 100).unwrap(),
        Yield::Button
    );

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 100)
        .unwrap();
    assert_eq!(
        restored.run(110, Some(Input::Button(7)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!([restored.number(0), restored.number(1)], [7, 7]);
    assert_eq!(restored.input_wait_deadline(), Some(200));
    assert_eq!(restored.run(200, None, 100).unwrap(), Yield::End);
}

#[test]
fn custom_choices_keep_script_positions_and_targets_across_save() {
    let program = Program::parse(
        r##"*start
setwindow 10,20,16,5,16,18,0,2,0,0,0,#ffffff,0,0,319,239
`Select a route.
selectvoice "","","confirm.wav"
csel "`First",*first,
     "`#ff0000 Second",*second
*customsel
btndef clear
getcselnum %2
getcselstr $3,1
getcursorpos %4,%5
cselbtn 0,10,%4,%5
selectcolor #ff0000,#005599
add %5,20
cselbtn 1,11,%4,%5
selectbtnwait %6
if %6=10 cselgoto 0
if %6=11 cselgoto 1
goto *customsel
*first
mov %0,1
end
*second
mov %0,2
end
"##,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.number(2), 2);
    assert_eq!(vm.string(3), "`#ff0000 Second");
    assert_eq!(
        vm.scene().choice_buttons[&10].presentation_caption(),
        "First"
    );
    assert!(vm.scene().text_window_visible);
    assert_eq!(vm.scene().choice_buttons[&10].position, [10, 40]);
    assert_eq!(vm.scene().choice_buttons[&11].position, [10, 60]);
    assert_eq!(vm.scene().choice_buttons[&10].label_color(), [204; 3]);
    assert_eq!(vm.scene().choice_buttons[&11].label_color(), [0, 85, 153]);
    assert!(vm.set_button_hover(Some(10)));
    assert_eq!(vm.scene().choice_buttons[&10].label_color(), [255; 3]);
    assert!(vm.set_button_hover(Some(11)));
    assert!(vm.scene().choice_buttons[&11].hovered);
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 100)
        .unwrap();
    assert_eq!(restored.scene().choice_buttons, vm.scene().choice_buttons);
    assert_eq!(
        restored.scene().choice_buttons[&11].presentation_caption(),
        "#ff0000 Second"
    );
    assert_eq!(
        restored.scene().choice_buttons[&11].label_color(),
        [255, 0, 0]
    );
    assert_eq!(
        restored.run(100, Some(Input::Button(11)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(restored.number(0), 2);
    assert_eq!(restored.number(6), 11);
    assert!(restored.scene().choice_buttons.is_empty());
    assert!(!restored.take_audio().iter().any(|event| {
        matches!(event, rnscripter::AudioEvent::InterfaceSound { path } if path == "confirm.wav")
    }));
}

#[test]
fn text_hook_detects_the_choice_after_a_click_without_skipping_inline_dialogue() {
    let program = Program::parse(
        r#"*define
textgosub *hook
game
*start
`Wait@along the way@
csel "Continue",*ending
*hook
nextcsel %0
textbtnwait %1
return
*customsel
click
end
*ending
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.number(0), 0);
    assert_eq!(vm.run(1, Some(Input::Advance), 100).unwrap(), Yield::Button);
    assert_eq!(vm.number(0), 1);
    assert_eq!(
        vm.run(2, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().text, "Waitalong the way\n");
}

#[test]
fn vertical_choices_follow_the_shared_dialogue_cursor_after_wrap() {
    let program = Program::parse(
        r#"*start
setwindow 10,20,4,2,16,18,4,2,0,0,0,#ffffff,0,0,319,239
tateyoko 1
あいう/
csel "一つ",*first
*customsel
getcursorpos %0,%1
cselbtn 0,30,%0,%1
selectbtnwait %2
*first
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    let scene = vm.scene();
    let button = &scene.choice_buttons[&30];
    assert_eq!(button.direction, rnscripter::TextDirection::Vertical);
    assert_eq!(button.position, [50, 40]);
    let mut positions = Vec::new();
    let cursor = scene
        .text_window
        .as_ref()
        .unwrap()
        .position_text(
            &scene.text,
            scene.text_cursor,
            scene.text_direction,
            |character, position| {
                positions.push((character, position));
                Ok::<(), std::convert::Infallible>(())
            },
        )
        .unwrap();
    assert_eq!(
        positions,
        [('あ', [70, 20]), ('い', [70, 40]), ('う', [50, 20])]
    );
    assert_eq!(cursor, button.position);
}

#[test]
fn textbtnoff_keeps_visible_links_out_of_the_next_button_wait() {
    let program = Program::parse(
        r#"*start
setwindow 10,20,4,3,20,18,0,2,0,0,0,#ffffff,0,0,199,199
btnnowindowerase
<4文章>/
btndef clear
btn 7,5,5,10,10,0,0
textbtnoff
click
btnwait2 %0
btnwait2 %1
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    let mut resumed = Vm::new(&program);
    resumed
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(
        resumed.run(11, Some(Input::Advance), 100).unwrap(),
        Yield::Button
    );
    assert!(resumed.scene().text_window_visible);
    assert!(!resumed.scene().text_buttons_enabled());
    assert_eq!(
        resumed.run(12, Some(Input::Button(4)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(
        resumed.run(13, Some(Input::Button(7)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(resumed.number(0), 7);
    assert!(resumed.scene().text_buttons_enabled());
    assert_eq!(
        resumed.run(14, Some(Input::Button(4)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(resumed.number(1), 4);
}

#[test]
fn textbtnwait_keeps_registered_buttons_for_the_next_wait() {
    let program = Program::parse(
        r#"*define
textgosub *wait
game
*start
btndef "atlas.bmp"
btn 7,0,0,10,10,0,0
<4リンク>@
end
*wait
textbtnwait %0
textbtnwait %1
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.scene().buttons[0].id, 7);
    assert_eq!(
        vm.run(1, Some(Input::Button(4)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(vm.number(0), 4);
    assert_eq!(vm.run(2, Some(Input::Button(7)), 100).unwrap(), Yield::End);
    assert_eq!(vm.number(1), 7);
}

#[test]
fn dialogue_buttons_keep_their_caption_and_color_across_hover_and_load() {
    let program = Program::parse(
        r#"*start
setwindow 10,20,4,3,20,18,0,2,0,0,0,#ffffff,0,0,199,199
linkcolor #ff0000,#00ffff
textbtnstart 100
<4文章>の<次項>/
textbtnwait %0
gettextbtnstr $0,%0
mesbox $0,"Link"
erasetextbtn
click
end
"#,
    )
    .unwrap();
    let link_colors = |vm: &Vm<'_>| {
        let mut colors = Vec::new();
        vm.scene()
            .position_dialogue(|glyph| {
                if let Some(link) = glyph.link {
                    colors.push((glyph.character, link.id, link.color));
                }
                Ok::<_, std::convert::Infallible>(())
            })
            .unwrap();
        colors
    };
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.scene().text, "文章の次項");
    assert!(vm.set_button_hover(Some(100)));
    let mut resumed = Vm::new(&program);
    resumed
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert!(resumed.scene().text_buttons_enabled());
    assert_eq!(
        link_colors(&resumed),
        [
            ('文', 4, [255, 0, 0]),
            ('章', 4, [255, 0, 0]),
            ('次', 100, [0, 255, 255]),
            ('項', 100, [0, 255, 255]),
        ]
    );
    assert_eq!(
        resumed.run(11, Some(Input::Button(100)), 100).unwrap(),
        Yield::Message {
            title: "Link",
            text: "次項"
        }
    );
    assert!(!resumed.scene().text_buttons_enabled());
    assert_eq!(link_colors(&resumed)[2].2, [0, 255, 255]);
    assert_eq!(
        resumed.run(12, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(link_colors(&resumed)[2].2, [255, 0, 0]);
}

#[test]
fn texec2_keeps_dialogue_until_the_next_line_even_after_restoring_a_choice() {
    let program = Program::parse(
        r#"*define
textgosub *wait
game
*start
`First@ page\
`Second page
end
*wait
ispage %0
texec2
if %0=0 return
btndef ""
btn 1,10,10,20,20,0,0
btnwait %1
wait 20
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.scene().text, "First page");

    let mut restored = Vm::new(&program);
    restored
        .load_game_at(&vm.save_game_at(0).unwrap(), 10)
        .unwrap();
    assert_eq!(restored.scene().text, "First page");
    assert_eq!(
        restored.run(11, Some(Input::Button(1)), 100).unwrap(),
        Yield::Timer { until_ms: 31 }
    );
    assert_eq!(restored.number(1), 1);
    assert_eq!(restored.scene().text, "First page");
    assert_eq!(restored.run(31, None, 100).unwrap(), Yield::End);
    assert_eq!(restored.scene().text, "Second page\n");
    assert_eq!(
        restored.lookback_pages().collect::<Vec<_>>(),
        ["Second page\n", "First page"]
    );
}

#[test]
fn texec2_breaks_the_page_when_puttext_resumes_with_more_dialogue() {
    let program = Program::parse(
        r#"*define
textgosub *wait
game
*start
puttext `First page\Second page
end
*wait
texec2
wait 20
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 20 });
    assert_eq!(vm.scene().text, "First page");
    assert_eq!(vm.run(20, None, 100).unwrap(), Yield::End);
    assert_eq!(vm.scene().text, "Second page\n");
}

#[test]
fn automatic_dialogue_button_ids_restart_on_the_next_page_after_loading() {
    let program = Program::parse(
        r#"*define
textgosub *wait
textbtnstart 100
game
*start
<用語>と<補足>。\
<詳細>と<参照>。\
end
*wait
gettextbtnstr $10,100
gettextbtnstr $11,101
textbtnwait %0
texec
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!((vm.string(10), vm.string(11)), ("用語", "補足"));

    let mut resumed = Vm::new(&program);
    resumed
        .load_game_at(&vm.save_game_at(10).unwrap(), 100)
        .unwrap();
    assert_eq!(resumed.run(100, None, 100).unwrap(), Yield::Button);
    assert_eq!(
        resumed.run(101, Some(Input::Button(0)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!((resumed.string(10), resumed.string(11)), ("詳細", "参照"));
}

#[test]
fn dialogue_assignments_feed_multiline_hover_sprites_without_ending_the_page() {
    let program = Program::parse(
        r#"*define
textgosub *wait
textbtnstart 20
game
*start
erasetextwindow 0
<詳細>{$50,一行目\二行目,%51,7}です。\
end
*wait
if %51 != 7 goto *wrong
strsph 1,$50,10,20,12,2,16,18,0,2,1,1,#ffff00,#00ff00
itoa $1,1
mov $2,"P"
add $2,$1
add $2,",1"
textexbtn 20,$2
exbtn_d "C1"
textbtnwait %0
texec
return
*wrong
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.scene().text, "詳細です。");
    let sprite = &vm.scene().sprites[&1];
    assert_eq!(sprite.image, "一行目\n二行目");
    assert_eq!(sprite.multiline_text.as_ref().unwrap().grid, [12, 2]);
    assert!(!sprite.visible);
    assert!(vm.set_button_hover(Some(20)));
    assert!(vm.scene().sprites[&1].visible);
    assert_eq!(vm.scene().sprites[&1].cell, 1);
    assert!(vm.set_button_hover(None));
    assert!(!vm.scene().sprites[&1].visible);
    assert_eq!(vm.run(1, Some(Input::Advance), 100).unwrap(), Yield::End);
}

#[test]
fn button_activation_flags_apply_to_one_wait_and_survive_restore() {
    let program = Program::parse(
        r#"*start
btndef ""
btn 2,10,10,20,20,0,0
getmouseover 2,4
btndown 1
btnwait2 %0
btnwait2 %1
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(restored.hover_activation_range(), Some(2..=4));
    assert!(restored.button_activates_on_press());
    assert_eq!(
        restored.run(11, Some(Input::Button(2)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(restored.number(0), 2);
    assert_eq!(restored.hover_activation_range(), None);
    assert!(!restored.button_activates_on_press());
}

#[test]
fn voice_timed_button_wait_finishes_at_voice_end_or_uses_its_timer() {
    let program = Program::parse(
        r#"*start
btntime2 100
btnwait2 %0
btime 100,1
btnwait2 %1
btntime2 100
btnwait2 %2
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    vm.set_voice_playing(true);
    assert_eq!(vm.button_wait_deadline(), None);
    assert_eq!(vm.run(110, None, 100).unwrap(), Yield::Button);

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 1000)
        .unwrap();
    restored.set_voice_playing(true);
    assert_eq!(restored.button_wait_deadline(), None);
    restored.set_voice_playing(false);
    assert_eq!(restored.run(1010, None, 100).unwrap(), Yield::Button);
    assert_eq!(restored.number(0), -2);

    restored.set_voice_playing(true);
    assert_eq!(restored.run(1040, None, 100).unwrap(), Yield::Button);
    restored.set_voice_playing(false);
    assert_eq!(restored.run(1041, None, 100).unwrap(), Yield::Button);
    assert_eq!(restored.number(1), -2);
    assert_eq!(restored.button_wait_deadline(), Some(1141));
    assert_eq!(restored.run(1141, None, 100).unwrap(), Yield::End);
    assert_eq!(restored.number(2), -2);
}

#[test]
fn requested_keys_take_precedence_for_one_button_wait_and_survive_a_save() {
    let program = Program::parse(
        r#"*start
btndef clear
getenter
gettab
getfunction
getcursor
btnwait2 %0
btnwait2 %1
getcursor
btndef clear
btnwait2 %2
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    let saved = vm.save_state().unwrap();
    for (key, code) in [
        (ButtonKey::Enter, -19),
        (ButtonKey::Tab, -20),
        (ButtonKey::Function(1), -21),
        (ButtonKey::Function(12), -32),
        (ButtonKey::Up, -40),
        (ButtonKey::Right, -41),
        (ButtonKey::Down, -42),
        (ButtonKey::Left, -43),
    ] {
        vm.restore_state(&saved, 100).unwrap();
        assert!(vm.captures_button_key(key));
        assert_eq!(
            vm.run(100, Some(Input::ButtonKey(key)), 100).unwrap(),
            Yield::Button
        );
        assert_eq!(vm.number(0), code);
        assert!(!vm.captures_button_key(key));
        assert_eq!(
            vm.run(100, Some(Input::ButtonKey(key)), 100).unwrap(),
            Yield::Button
        );
        assert_eq!(
            vm.run(100, Some(Input::Button(0)), 100).unwrap(),
            Yield::Button
        );
        assert!(!vm.captures_button_key(ButtonKey::Left));
        assert_eq!(
            vm.run(100, Some(Input::Button(0)), 100).unwrap(),
            Yield::End
        );
    }
}

#[test]
fn extended_keys_and_middle_click_only_end_the_requested_button_wait() {
    let page_up = Input::ButtonKey(ButtonKey::PageUp);
    let page_down = Input::ButtonKey(ButtonKey::PageDown);
    let middle = Input::MiddleClick;
    let insert = Input::ButtonKey(ButtonKey::Insert);
    let z = Input::ButtonKey(ButtonKey::Letter(b'z'));
    let x = Input::ButtonKey(ButtonKey::Letter(b'X'));
    let c = Input::ButtonKey(ButtonKey::Letter(b'c'));
    let a = Input::ButtonKey(ButtonKey::Letter(b'A'));
    for (request, input, rejected, code, event) in [
        (
            "getpageup",
            page_up,
            &[page_down, middle][..],
            -12,
            "PAGEUP",
        ),
        (
            "getpagedown",
            page_down,
            &[page_up, middle][..],
            -13,
            "PAGEDOWN",
        ),
        ("getpage", page_up, &[middle][..], -12, "PAGEUP"),
        ("getpage", page_down, &[middle][..], -13, "PAGEDOWN"),
        (
            "getmclick",
            middle,
            &[page_up, page_down][..],
            -70,
            "MCLICK",
        ),
        ("getinsert", insert, &[z, a][..], -50, "INSERT"),
        ("getzxc", z, &[insert, a][..], -51, "Z"),
        ("getzxc", x, &[insert, a][..], -52, "X"),
        ("getzxc", c, &[insert, a][..], -53, "C"),
    ] {
        let program = Program::parse(&format!(
            "*start\n{request}\nbtnwait2 %0\ncheckkey %1,\"{event}\"\nbtnwait %2\n\
             {request}\nbtndef clear\nbtnwait %3\nend\n"
        ))
        .unwrap();
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
        let saved = vm.save_state().unwrap();
        vm.restore_state(&saved, 100).unwrap();
        let captures = |vm: &Vm<'_>, input| match input {
            Input::ButtonKey(key) => vm.captures_button_key(key),
            Input::MiddleClick => vm.captures_middle_click(),
            _ => unreachable!(),
        };
        assert!(captures(&vm, input));
        for &other in rejected {
            assert!(!captures(&vm, other));
            assert_eq!(vm.run(100, Some(other), 100).unwrap(), Yield::Button);
        }
        assert_eq!(vm.run(100, Some(input), 100).unwrap(), Yield::Button);
        assert_eq!([vm.number(0), vm.number(1)], [code, 1]);
        for (now, next) in [(101, Yield::Button), (102, Yield::End)] {
            assert!(!captures(&vm, input));
            assert_eq!(vm.run(now, Some(input), 100).unwrap(), Yield::Button);
            assert_eq!(vm.run(now, Some(Input::Button(0)), 100).unwrap(), next);
        }
    }
}

#[test]
fn useescspc_preserves_mouse_results_and_survives_restore_and_reset() {
    let program = Program::parse(
        r#"*define
useescspc
game
*start
btnwait2 %0
btnwait2 %1
checkkey %2,"SPACE"
btnwait2 %3
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    let saved = vm.save_state().unwrap();
    let mut vm = Vm::new(&program);
    vm.restore_state(&saved, 100).unwrap();
    for (slot, input, code, next) in [
        (0, Input::ButtonKey(ButtonKey::Escape), -10, Yield::Button),
        (1, Input::ButtonKey(ButtonKey::Space), -11, Yield::Button),
        (3, Input::Button(-1), -1, Yield::End),
    ] {
        if let Input::ButtonKey(key) = input {
            assert!(vm.captures_button_key(key));
            assert!(!vm.button_key_activates_on_press(key));
        }
        assert_eq!(vm.run(100, Some(input), 100).unwrap(), next);
        assert_eq!(vm.number(slot), code);
    }
    assert_eq!(vm.number(2), 1);
    vm.reset_game().unwrap();
    assert_eq!(vm.run(200, None, 100).unwrap(), Yield::Button);
    assert!(vm.captures_button_key(ButtonKey::Escape));
}

#[test]
fn space_returns_an_empty_click_in_a_standard_button_wait_after_restore() {
    let program = Program::parse(
        r#"*start
mov %0,99
btn 7,0,0,24,24,0,0
btnwait2 %0
checkkey %1,"SPACE"
btnwait2 %2
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 100)
        .unwrap();
    assert!(restored.set_button_hover(Some(7)));
    assert!(restored.captures_button_key(ButtonKey::Space));
    assert!(restored.button_key_activates_on_press(ButtonKey::Space));
    assert_eq!(
        restored
            .run(101, Some(Input::ButtonKey(ButtonKey::Space)), 100)
            .unwrap(),
        Yield::Button
    );
    assert_eq!([restored.number(0), restored.number(1)], [0, 1]);
    assert!(restored.set_button_hover(Some(7)));
    assert_eq!(
        restored.run(102, Some(Input::Button(7)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(restored.number(2), 7);
}

#[test]
fn spclclk_overrides_useescspc_for_one_wait() {
    let program = Program::parse(
        r#"*define
useescspc
game
*start
btndef "buttons.bmp"
btn 7,0,0,20,20,0,0
spclclk
btnwait2 %0
btnwait2 %1
spclclk
btnwait2 %2
spclclk
btndef "buttons.bmp"
btn 7,0,0,20,20,0,0
btnwait2 %3
spclclk
bexec $0,%4
bexec $1,%5
bexec $2,%6
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    let space = Some(Input::ButtonKey(ButtonKey::Space));
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    let saved = vm.save_state().unwrap();
    vm.restore_state(&saved, 100).unwrap();
    for (slot, hover, on_press, expected) in [
        (0, Some(7), true, 7),
        (1, Some(7), false, -11),
        (2, None, true, 0),
        (3, Some(7), false, -11),
        (4, Some(7), true, 7),
        (5, Some(7), false, -1),
    ] {
        vm.set_button_hover(hover);
        assert!(vm.captures_button_key(ButtonKey::Space));
        assert_eq!(vm.button_key_activates_on_press(ButtonKey::Space), on_press);
        assert_eq!(vm.run(100, space, 100).unwrap(), Yield::Button);
        assert_eq!(vm.number(slot), expected);
    }
    assert_eq!(
        vm.run(100, Some(Input::ButtonKey(ButtonKey::Escape)), 100)
            .unwrap(),
        Yield::End
    );
    assert_eq!(
        [vm.string(0), vm.string(1), vm.string(2)],
        ["S7", "SPACE", "ESC"]
    );
    assert_eq!(vm.number(6), -1);
}

#[test]
fn key_polling_reissues_a_saved_host_request() {
    let program = Program::parse(
        r#"*start
dim ?0[0]
checkkey ?0[0],"CTRL"
mov %0,?0[0]
checkkey %1," "
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::CheckKey("CTRL"));
    let saved = vm.save_state().unwrap();
    vm.restore_state(&saved, 500).unwrap();
    assert_eq!(
        vm.run(500, Some(Input::Advance), 100).unwrap(),
        Yield::CheckKey("CTRL")
    );
    assert_eq!(
        vm.run(500, Some(Input::KeyPressed(true)), 100).unwrap(),
        Yield::CheckKey(" ")
    );
    assert_eq!(
        vm.run(501, Some(Input::KeyPressed(false)), 100).unwrap(),
        Yield::End
    );
    assert_eq!([vm.number(0), vm.number(1)], [1, 0]);
}

#[test]
fn bexec_keeps_buttons_and_restores_the_pending_wait_and_last_event() {
    let program = Program::parse(
        r#"*start
btndef "buttons.bmp"
btn 7,0,0,20,20,0,0
dim ?0[0]
bexec $0,?0[0]
mov %0,?0[0]
click
checkkey %1,"S7"
checkkey %2,"s7"
bexec $1,%3
bexec $2
btnwait %4
checkkey %5,"LCLICK"
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    let pending = vm.save_state().unwrap();
    vm.restore_state(&pending, 100).unwrap();
    assert!(vm.captures_button_key(ButtonKey::Enter));
    assert!(vm.set_button_hover(Some(7)));
    assert_eq!(
        vm.run(101, Some(Input::ButtonKey(ButtonKey::Enter)), 100)
            .unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.string(0), "S7");
    assert_eq!(vm.number(0), 7);

    let after_event = vm.save_state().unwrap();
    vm.restore_state(&after_event, 200).unwrap();
    assert_eq!(
        vm.run(201, Some(Input::Advance), 100).unwrap(),
        Yield::Button
    );
    assert_eq!([vm.number(1), vm.number(2)], [1, 0]);
    assert_eq!(vm.scene().buttons[0].id, 7);
    assert_eq!(
        vm.run(202, Some(Input::Button(0)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(vm.string(1), "LCLICK");
    assert_eq!(vm.number(3), -1);
    let string_only = vm.save_state().unwrap();
    vm.restore_state(&string_only, 250).unwrap();
    assert_eq!(
        vm.run(251, Some(Input::Button(7)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(vm.string(2), "S7");
    assert!(!vm.captures_button_key(ButtonKey::Enter));
    assert_eq!(
        vm.run(252, Some(Input::Button(0)), 100).unwrap(),
        Yield::End
    );
    assert_eq!([vm.number(4), vm.number(5)], [0, 1]);
}

#[test]
fn bexec_captures_named_inputs_without_changing_btnwait_codes() {
    let program = Program::parse(
        r#"*start
bexec $0,%0
bexec $1,%1
bexec $2,%2
bexec $3,%3
bexec $4,%4
bexec $5,%5
bexec $6,%6
bexec $7,%7
bexec $8,%8
bexec $9,%9
bexec $10,%10
bexec $11,%11
btime 5
bexec $12,%12
usewheel
btnwait %13
checkkey %14,"TIMEOUT"
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert!(vm.captures_middle_click());
    assert!(!vm.captures_button_key(ButtonKey::Up));
    assert!(!vm.captures_button_key(ButtonKey::Digit(10)));
    assert_eq!(
        vm.run(0, Some(Input::Button(99)), 100).unwrap(),
        Yield::Button
    );
    for (slot, (input, name, value)) in [
        (Input::ButtonKey(ButtonKey::Enter), "RETURN", -1),
        (Input::ButtonKey(ButtonKey::Space), "SPACE", -1),
        (Input::Button(-1), "RCLICK", -1),
        (Input::MiddleClick, "MCLICK", -1),
        (Input::Wheel { up: true }, "WHEELUP", -1),
        (Input::Wheel { up: false }, "WHEELDOWN", -1),
        (Input::ButtonKey(ButtonKey::PageUp), "PAGEUP", -1),
        (Input::ButtonKey(ButtonKey::Function(12)), "F12", -1),
        (Input::ButtonKey(ButtonKey::Letter(b'y')), "Y", -1),
        (Input::ButtonKey(ButtonKey::Digit(9)), "9", -1),
        (Input::ButtonKey(ButtonKey::Shift), "SHIFT", -1),
        (Input::ButtonKey(ButtonKey::Ctrl), "CTRL", 0),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(vm.run(0, Some(input), 100).unwrap(), Yield::Button);
        assert_eq!(vm.string(slot as u16), name);
        assert_eq!(vm.number(slot as u16), value);
    }
    assert_eq!(vm.run(5, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.string(12), "TIMEOUT");
    assert_eq!(vm.number(12), -1);
    assert!(!vm.captures_middle_click());
    assert_eq!(
        vm.run(6, Some(Input::MiddleClick), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(vm.run(10, None, 100).unwrap(), Yield::End);
    assert_eq!([vm.number(13), vm.number(14)], [-5, 1]);
}

#[test]
fn bsp_distinguishes_sprite_zero_and_applies_custom_actions_once() {
    let program = Program::parse(
        r#"*start
lsp 0,":c/3;button.bmp",0,0
lsp 1,":c/3;button.bmp",32,0
lsp 2,":c/3;button.bmp",64,0
bsp 0
bsp 1,"P2,1","","P2,2S0,(press.wav)"
bdef "C2"
bexec $0,%0
bexec $1,%1
bexec $2,%2
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.scene().sprite_buttons[0].id, 0);
    assert!(!vm.scene().sprites[&2].visible);
    assert!(vm.set_button_hover(Some(0)));
    assert_eq!(vm.scene().sprites[&0].cell, 1);
    assert!(vm.set_button_pressed(Some(0)));
    assert_eq!(vm.scene().sprites[&0].cell, 2);
    let held = vm.save_state().unwrap();
    vm.restore_state(&held, 100).unwrap();
    assert_eq!(vm.scene().sprites[&0].cell, 1);
    assert_eq!(
        vm.run(100, Some(Input::ButtonHit(0)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(vm.string(0), "S0");
    assert_eq!(vm.number(0), 0);
    assert!(vm.set_button_hover(Some(1)));
    assert_eq!(vm.scene().sprites[&1].cell, 0);
    assert!(vm.set_button_pressed(Some(1)));
    assert_eq!(vm.scene().sprites[&2].cell, 2);
    assert!(!vm.set_button_pressed(Some(1)));
    assert_eq!(
        vm.run(101, Some(Input::ButtonHit(1)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(vm.string(1), "S1");
    assert_eq!(vm.number(1), 1);
    let press_sounds = vm.take_audio().into_iter().filter(
        |event| matches!(event, rnscripter::AudioEvent::Wave { path, .. } if path == "press.wav"),
    );
    assert_eq!(press_sounds.count(), 1);
    assert!(vm.set_button_hover(Some(1)));
    assert!(vm.set_button_hover(Some(0)));
    assert_eq!(vm.scene().sprites[&2].cell, 1);
    assert!(vm.scene().sprites[&2].visible);
    assert!(vm.set_button_hover(None));
    assert!(!vm.scene().sprites[&2].visible);
    assert_eq!(
        vm.run(102, Some(Input::Button(0)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(vm.string(2), "LCLICK");
    assert_eq!(vm.number(2), -1);
}

#[test]
fn bclear_keeps_the_atlas_and_clears_button_wait_settings() {
    let program = Program::parse(
        r#"*start
btndef "atlas.bmp"
btn 3,0,0,20,20,0,0
lsp 0,"button.bmp",0,0
bsp 0
bdef "C0"
bdown
getenter
btime 5
bclear
bexec $0,%0
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.scene().button_atlas.as_deref(), Some("atlas.bmp"));
    assert!(vm.scene().buttons.is_empty());
    assert!(vm.scene().sprite_buttons.is_empty());
    assert!(vm.scene().sprites[&0].visible);
    assert!(!vm.button_activates_on_press());
    assert_eq!(vm.input_wait_deadline(), None);
    assert_eq!(
        vm.run(10, Some(Input::ButtonHit(0)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(
        vm.run(10, Some(Input::ButtonKey(ButtonKey::Enter)), 100)
            .unwrap(),
        Yield::End
    );
    assert_eq!(vm.string(0), "RETURN");
    assert_eq!(vm.number(0), -1);
}

#[test]
fn ordinary_button_waits_stop_fast_forward_before_accepting_input() {
    for command in ["btnwait", "btnwait2"] {
        let program = Program::parse(&format!(
            "*start\nisskip %0\nbtn 7,0,0,10,10,0,0\n{command} %1\nisskip %2\nend\n"
        ))
        .unwrap();
        let mut vm = Vm::new(&program);
        vm.set_fast_forwarding(true);

        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
        assert_eq!(vm.number(0), 1);
        assert!(vm.take_stop_skip_request(), "{command}");
        assert_eq!(
            vm.run(1, Some(Input::AdvanceSilently), 100).unwrap(),
            Yield::Button
        );
        assert_eq!(vm.run(2, Some(Input::Button(7)), 100).unwrap(), Yield::End);
        assert_eq!([vm.number(1), vm.number(2)], [7, 0], "{command}");
    }
}

#[test]
fn fast_forward_completes_textbtnwait_before_a_button_timeout() {
    let program = Program::parse(
        "*start\nmov %0,99\nbtntime 0\ntextbtnwait %0\nisskip %1\ncheckkey %2,\"SKIP\"\nend\n",
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    vm.set_fast_forwarding(true);

    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::End);
    assert_eq!([vm.number(0), vm.number(1), vm.number(2)], [0, 1, 1]);
    assert!(!vm.take_stop_skip_request());
}

#[test]
fn page_click_mode_runs_text_hooks_and_only_bypasses_inline_button_waits() {
    use rnscripter::ClickMode;

    let program = Program::parse(
        r#"*define
textgosub *hook
game
*start
甲@乙\
end
*hook
inc %0
ispage %1
textbtnwait %2
bexec $0,%3
texec
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!((vm.number(0), vm.number(1)), (1, 0));
    assert_eq!(vm.scene().visible_text(), "甲");

    vm.set_click_mode(ClickMode::Page);
    assert_eq!(vm.run(1, None, 100).unwrap(), Yield::Button);
    assert_eq!((vm.number(0), vm.number(1)), (2, 1));
    assert_eq!(vm.number(2), 0);
    assert_eq!(vm.number(3), -1);
    assert_eq!(vm.string(0), "SKIP");
    assert_eq!(vm.scene().visible_text(), "甲乙");
    assert_eq!(vm.input_wait_deadline(), None);
    assert_eq!(
        vm.run(2, Some(Input::Button(0)), 100).unwrap(),
        Yield::Button
    );
    assert!(vm.is_bexec_wait());
    assert_eq!(vm.run(3, Some(Input::Button(0)), 100).unwrap(), Yield::End);
}

#[test]
fn fast_forward_completes_bexec_and_keeps_btnwait_pending() {
    let program = Program::parse("*start\nbexec $0,%0\nbtnwait %1\nend\n").unwrap();
    for already_skipping in [false, true] {
        let mut vm = Vm::new(&program);
        vm.set_fast_forwarding(already_skipping);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
        assert_eq!(vm.is_bexec_wait(), !already_skipping);
        assert_eq!(
            vm.run(1, Some(Input::AdvanceSilently), 100).unwrap(),
            Yield::Button
        );
        assert_eq!(vm.string(0), "SKIP");
        assert_eq!(vm.number(0), -1);
        assert!(!vm.is_bexec_wait());
        assert_eq!(vm.run(2, Some(Input::Button(-1)), 100).unwrap(), Yield::End);
        assert_eq!(vm.number(1), -1);
    }
}

#[test]
fn transparent_button_mode_survives_restore_and_resets_with_definitions() {
    let program = Program::parse(
        r#"*start
btndef "atlas.bmp"
transbtn
bexec $0
bexec $1
bclear
bexec $2
btrans
bexec $3
btndef clear
btnwait %0
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    let saved = vm.save_state().unwrap();
    let mut vm = Vm::new(&program);
    vm.restore_state(&saved, 100).unwrap();
    for (index, transparent) in [true, true, false, true, false].into_iter().enumerate() {
        assert_eq!(vm.scene().transparent_button_hits, transparent);
        let next = vm.run(100, Some(Input::Button(0)), 100).unwrap();
        assert_eq!(
            next,
            if index == 4 {
                Yield::End
            } else {
                Yield::Button
            }
        );
    }
    vm.reset_game().unwrap();
    assert!(!vm.scene().transparent_button_hits);
}

#[test]
fn isdown_reports_the_input_that_completed_the_button_wait() {
    let program = Program::parse(
        "*start\nbtndown 1\nbtnwait2 %0\nmov %8,0\nisdown %1\n\
         btnwait2 %2\nisdown %3\nbtndown 1\ngetenter\nbtnwait2 %4\nisdown %5\n\
         btndown 1\nbtntime 20\nbtnwait2 %6\nisdown %7\nspclclk\nbtnwait2 %8\nisdown %9\nend\n",
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(
        vm.run(0, Some(Input::ButtonDown(None)), 1).unwrap(),
        Yield::Budget
    );
    let state = vm.save_state().unwrap();
    let mut resumed = Vm::new(&program);
    resumed.restore_state(&state, 10).unwrap();
    assert_eq!(resumed.run(10, None, 100).unwrap(), Yield::Button);
    assert_eq!(resumed.number(1), 1);
    assert_eq!(resumed.run(10, Some(Input::Button(0)), 100).unwrap(), Yield::Button);
    assert_eq!(resumed.number(3), 0);
    assert_eq!(resumed.run(10, Some(Input::ButtonKeyDown(ButtonKey::Enter)), 100).unwrap(), Yield::Button);
    assert_eq!(resumed.number(4), -19);
    assert_eq!(resumed.number(5), 0);
    assert_eq!(
        resumed.run(30, Some(Input::ButtonDown(None)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(resumed.number(6), -2);
    assert_eq!(resumed.number(7), 0);
    assert_eq!(
        resumed
            .run(30, Some(Input::ButtonKeyDown(ButtonKey::Space)), 100)
            .unwrap(),
        Yield::End
    );
    assert_eq!(resumed.number(9), 1);
}
