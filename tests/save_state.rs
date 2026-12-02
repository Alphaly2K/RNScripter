// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{
    AudioBus, AudioEvent, Background, Input, Program, SaveError, SystemRequest, Vm, Yield,
};

const SCRIPT: &str = r#"*define
nsa
caption "Example"
numalias count,10
stralias location,"garden"
effect 2,10,5
game
*start
mov %count,4
mov $1,location
bgm "music.ogg"
dwaveloop 2,"rain.wav"
dwave 3,"voice.wav"
lsp 1,"first.bmp",2,4
print 1
lsp 1,"second.bmp",8,16
gosub *wait_here
select "Continue",*ending
*ending
systemcall load
add %count,2
end
*wait_here
wait 50
add %count,3
print 2
return
"#;

#[test]
fn save_restores_a_fresh_vm_with_rebased_timing_and_staged_graphics() {
    let program = Program::parse(SCRIPT).unwrap();
    let mut original = Vm::new(&program);
    assert_eq!(
        original.run(100, None, 100).unwrap(),
        Yield::Timer { until_ms: 150 }
    );
    assert_eq!(original.take_audio().len(), 3);
    let saved = original.save_state_at(120).unwrap();

    let mut restored = Vm::new(&program);
    restored.restore_state(&saved, 1000).unwrap();
    assert_eq!(restored.save_state().unwrap(), saved);
    assert_eq!(restored.title(), Some("Example"));
    assert!(restored.archive_enabled());
    assert_eq!(restored.string(1), "garden");
    assert_eq!(restored.number(10), 4);
    assert_eq!(restored.scene().sprites[&1].image, "first.bmp");
    assert_eq!(
        restored.take_audio(),
        [
            AudioEvent::StopAll,
            AudioEvent::Bgm {
                path: "music.ogg".into(),
                repeat: true
            },
            AudioEvent::Wave {
                channel: 2,
                path: "rain.wav".into(),
                repeat: true
            },
        ],
    );
    assert_eq!(
        restored.run(1029, None, 100).unwrap(),
        Yield::Timer { until_ms: 1030 }
    );
    assert_eq!(
        restored.run(1030, None, 100).unwrap(),
        Yield::Timer { until_ms: 1035 }
    );
    assert_eq!(restored.number(10), 7);
    assert_eq!(restored.scene().sprites[&1].image, "second.bmp");
    assert_eq!(
        restored.run(1035, None, 100).unwrap(),
        Yield::Choice(&["Continue".into()])
    );
    let choice_save = restored.save_state().unwrap();
    original.restore_state(&choice_save, 2000).unwrap();
    assert_eq!(
        original.run(2000, Some(Input::Choose(0)), 100).unwrap(),
        Yield::System(SystemRequest::Load)
    );
    assert_eq!(
        original.run(2000, None, 100).unwrap(),
        Yield::System(SystemRequest::Load)
    );
    assert_eq!(
        original.run(2000, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert_eq!(original.number(10), 9);
}

#[test]
fn invalid_saves_leave_the_live_vm_intact() {
    let program = Program::parse(SCRIPT).unwrap();
    let other_program = Program::parse(&format!("{SCRIPT}\n")).unwrap();
    let other_save = Vm::new(&other_program).save_state().unwrap();
    let mut live = Vm::new(&program);
    live.run(0, None, 100).unwrap();
    let valid = live.save_state().unwrap();
    let body_start = valid.iter().position(|&byte| byte == b'{').unwrap();
    let mut body: serde_json::Value = serde_json::from_slice(&valid[body_start..]).unwrap();
    body["pc"] = serde_json::Value::from(u32::MAX);
    let mut bad_address = valid[..body_start].to_vec();
    serde_json::to_writer(&mut bad_address, &body).unwrap();

    assert!(matches!(
        live.restore_state(&other_save, 100),
        Err(SaveError::WrongScript)
    ));
    assert!(matches!(
        live.restore_state(&bad_address, 100),
        Err(SaveError::InvalidState(_))
    ));
    assert_eq!(live.save_state().unwrap(), valid);
    assert_eq!(live.take_audio().len(), 3);
}

#[test]
fn loading_progress_and_reset_keep_global_values() {
    let program = Program::parse(
        r#";value250
*define
globalon
game
*start
mov %249,3
add %250,1
mov $250,"seen"
click
add %250,1
reset
"#,
    )
    .unwrap();
    let mut live = Vm::new(&program);
    assert_eq!(live.run(0, None, 100).unwrap(), Yield::Advance);
    assert!(live.globals_enabled());
    let progress = live.save_state().unwrap();
    assert_eq!(
        live.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(live.take_audio(), [AudioEvent::StopAll]);
    assert_eq!(live.number(250), 3);
    live.restore_state(&progress, 100).unwrap();
    assert_eq!(live.number(250), 3);

    let globals = live.save_globals().unwrap();
    let mut restored = Vm::new(&program);
    restored.restore_globals(&globals).unwrap();
    restored.restore_state(&progress, 0).unwrap();
    assert_eq!(restored.number(249), 3);
    assert_eq!(restored.number(250), 3);
    assert_eq!(restored.string(250), "seen");
    restored.reset_game().unwrap();
    assert_eq!(restored.number(249), 0);
    assert_eq!(restored.number(250), 3);
}

#[test]
fn label_visits_follow_execution_and_survive_reset_and_slot_rollback() {
    let program = Program::parse(
        r#"*define
labellog
game
*start
mov $0,"*FERRY"
if lchk $0 mov %0,1
select "Ferry",*ferry,"Shore",*shore
*shore
end
*skipped
*ferry
if lchk "*ferry" & %0=0 mov %1,1
*fallthrough
if lchk *fallthrough mov %2,1
if lchk *skipped mov %3,1
if lchk *shore mov %4,1
end
"#,
    )
    .unwrap();
    let mut live = Vm::new(&program);
    assert!(matches!(live.run(0, None, 100).unwrap(), Yield::Choice(_)));
    let before_choice = live.save_state().unwrap();
    assert_eq!(
        live.run(1, Some(Input::Choose(0)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(
        [
            live.number(1),
            live.number(2),
            live.number(3),
            live.number(4)
        ],
        [1, 1, 0, 0]
    );
    live.restore_state(&before_choice, 10).unwrap();
    live.reset_game().unwrap();
    assert!(matches!(live.run(11, None, 100).unwrap(), Yield::Choice(_)));
    assert_eq!(live.number(0), 1);

    let mut reopened = Vm::new(&program);
    reopened
        .restore_label_log(&live.save_label_log().unwrap())
        .unwrap();
    assert!(matches!(
        reopened.run(0, None, 100).unwrap(),
        Yield::Choice(_)
    ));
    assert_eq!(reopened.number(0), 1);
}

#[test]
fn loading_a_save_from_systemcall_resumes_the_script() {
    let program = Program::parse("*start\nsystemcall save\nlookbackflush\nclick\nend\n").unwrap();
    let mut original = Vm::new(&program);
    assert_eq!(
        original.run(0, None, 100).unwrap(),
        Yield::System(SystemRequest::Save)
    );
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&original.save_state().unwrap(), 500)
        .unwrap();
    assert!(restored.take_lookback_flush());
    assert_eq!(restored.run(500, None, 100).unwrap(), Yield::Advance);
    assert!(restored.take_lookback_flush());
    assert!(!restored.take_lookback_flush());
}

#[test]
fn pretext_hook_reads_tags_before_dialogue_and_resumes_after_save() {
    let program = Program::parse(
        r#"*define
pretextgosub *before
numalias routenum,17
 game
*start
mov %3,9
[花子/voice@001.ogg/24/RouteNum/%3]最初@続き@
名前なし@
end
*before
 gosub *metadata
 saveon
 return
*metadata
 inc %0
 click
 gettag $0,$1,%1,%4,%5,$2
 return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert!(vm.scene().visible_text().is_empty());
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(
        restored.run(10, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.scene().visible_text(), "最初");
    assert_eq!(restored.number(0), 1);
    assert_eq!(restored.string(0), "花子");
    assert_eq!(restored.string(1), "voice@001.ogg");
    assert_eq!(
        [restored.number(1), restored.number(4), restored.number(5)],
        [24, 17, 9]
    );
    assert_eq!(restored.string(2), "");

    assert_eq!(
        restored.run(10, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.scene().visible_text(), "最初続き");
    assert_eq!(restored.number(0), 1);
    assert_eq!(
        restored.run(10, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.scene().visible_text(), "最初続き\n");
    assert_eq!(restored.number(0), 2);
    assert_eq!(
        restored.run(10, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.scene().visible_text(), "最初続き\n名前なし");
    assert_eq!(restored.string(0), "");
    assert_eq!(restored.string(1), "");
    assert_eq!(
        [restored.number(1), restored.number(4), restored.number(5)],
        [0, 0, 0]
    );
}

#[test]
fn page_tag_history_restores_the_current_tag_and_eviction_order() {
    let program = Program::parse(
        r#"*define
pretextgosub *before
pagetag
zenkakko
maxkaisoupage 1
game
*start
【花子/01】一行目
【次郎/02】二行目\
【太郎/03】その次
同じ頁\
【桜/04】現在@
gettaglog $1,0
gettaglog $2,1
gettaglog $3,2
getlog $4,1
getlogtext $5,1
checkpage %1,1
checkpage %2,2
click
lookbackflush
checkpage %3,1
gettaglog $6,1
getlog $7,0
end
*before
 inc %0
 saveon
 return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().visible_text(), "一行目\n二行目");
    assert_eq!(vm.number(0), 1);
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().visible_text(), "その次\n同じ頁");
    assert_eq!(vm.number(0), 2);
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().visible_text(), "現在");
    assert_eq!(vm.number(0), 3);

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(
        restored.run(10, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.string(1), "桜/04");
    assert_eq!(restored.string(2), "太郎/03");
    assert_eq!(restored.string(3), "");
    assert_eq!(restored.string(4), "その次\n同じ頁");
    assert_eq!(restored.string(5), "その次同じ頁");
    assert_eq!(restored.number(1), 1);
    assert_eq!(restored.number(2), 0);
    assert_eq!(
        restored
            .lookback_pages()
            .map(|page| page.trim_end().to_owned())
            .collect::<Vec<_>>(),
        ["現在", "その次\n同じ頁"]
    );
    assert_eq!(
        restored.run(10, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert_eq!(restored.string(6), "");
    assert_eq!(restored.string(7), "");
    assert!(restored.lookback_pages().next().is_none());
    assert_eq!(restored.number(3), 0);
}

#[test]
fn setwindow3_keeps_lookback_while_resetting_the_current_page() {
    let program = Program::parse(
        r##"*start
mov $0,"#112233"
setwindow 10,20,12,3,16,16,0,0,0,0,0,$0,0,0,319,79
`Previous page\
`Current page@
mov $0,"#445566"
setwindow3 20,30,12,3,16,16,0,0,0,0,0,$0,0,0,319,89
click
end
"##,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert!(vm.take_lookback_flush());
    let window = vm.scene().text_window.as_ref().unwrap();
    assert_eq!(window.surface, Background::Color([0x11, 0x22, 0x33]));
    assert_eq!(window.bounds, [0, 0, 319, 79]);
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().text, "Current page");
    assert_eq!(
        vm.run(2, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(!vm.take_lookback_flush());
    assert!(vm.scene().text.is_empty());
    assert_eq!(vm.lookback_pages().collect::<Vec<_>>(), ["Previous page"]);
    let window = vm.scene().text_window.as_ref().unwrap();
    assert_eq!(window.origin, [20, 30]);
    assert_eq!(window.surface, Background::Color([0x44, 0x55, 0x66]));
    assert_eq!(window.bounds, [0, 0, 319, 89]);
}

#[test]
fn setwindow2_swaps_surfaces_without_resetting_the_dialogue() {
    let program = Program::parse(
        r#"*start
setwindow 10,20,12,3,16,16,0,0,0,1,1,":c;first.bmp",3,4
`Keep this dialogue@
setwindow2 ":c;second.bmp"
click
setwindow2 #aabbcc
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert!(vm.take_lookback_flush());
    let mut window = vm.scene().text_window.clone().unwrap();
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    window.surface = Background::Image(":c;second.bmp".into());
    assert_eq!(vm.scene().text_window.as_ref(), Some(&window));
    let text = vm.scene().text.clone();
    let cursor = vm.scene().text_cursor;
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    window.surface = Background::Color([0xaa, 0xbb, 0xcc]);
    window.bounds_image = Some(":c;second.bmp".into());
    assert_eq!(vm.scene().text_window.as_ref(), Some(&window));
    assert_eq!(vm.scene().text, text);
    assert_eq!(vm.scene().text_cursor, cursor);
    assert!(!vm.take_lookback_flush());

    let save = vm.save_state().unwrap();
    let mut restored = Vm::new(&program);
    restored.restore_state(&save, 0).unwrap();
    assert_eq!(restored.scene().text_window.as_ref(), Some(&window));
    assert_eq!(restored.scene().text, text);
}

#[test]
fn nested_for_loops_resume_with_their_original_bounds_after_save() {
    let program = Program::parse(
        r#"*start
for %0=5 to 1
    for %1=1 to 2
        inc %9
    next
    inc %9
next
mov %3,1
for %0=3 to %3 step -1
    gosub *inner
next
for %2=1 to 3
    break *done
    inc %9
next
*done
end
*inner
for %1=1 to 3
    if %1=2 break
    add %8,%0
    mov %3,99
    wait 10
next
return
"#,
    )
    .unwrap();
    let mut original = Vm::new(&program);
    assert_eq!(
        original.run(10, None, 100).unwrap(),
        Yield::Timer { until_ms: 20 }
    );
    assert_eq!(original.number(8), 3);

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&original.save_state_at(15).unwrap(), 100)
        .unwrap();
    assert_eq!(
        restored.run(104, None, 100).unwrap(),
        Yield::Timer { until_ms: 105 }
    );
    assert_eq!(
        restored.run(105, None, 100).unwrap(),
        Yield::Timer { until_ms: 115 }
    );
    assert_eq!(
        restored.run(115, None, 100).unwrap(),
        Yield::Timer { until_ms: 125 }
    );
    assert_eq!(restored.run(125, None, 100).unwrap(), Yield::End);
    assert_eq!(restored.number(0), 0);
    assert_eq!(restored.number(1), 2);
    assert_eq!(restored.number(2), 1);
    assert_eq!(restored.number(8), 6);
    assert_eq!(restored.number(9), 0);
}

#[test]
fn text_hook_return_uses_an_optional_label_after_restore() {
    let program = Program::parse(
        r#"*define
textgosub *hook
game
*start
`First@Continued/
mov $0,"*branch"
`Second@Hidden
mov %0,99
end
*branch
mov %0,2
end
*hook
click
return $0
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().visible_text(), "First");
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 100)
        .unwrap();
    assert_eq!(
        restored.run(100, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(restored.scene().visible_text().contains("Continued"));
    assert_eq!(
        restored.run(101, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert_eq!(restored.number(0), 2);
    assert!(!restored.scene().visible_text().contains("Hidden"));
}

#[test]
fn subroutine_arguments_survive_a_save_before_getparam() {
    for (definitions, multiply, append) in [
        (
            "defsub *mul\ndefsub append\n",
            "mul %0,4",
            r#"append $0," second""#,
        ),
        ("", "gosub *mul,%0,4", r#"gosub *append,$0," second""#),
    ] {
        let program = Program::parse(&format!(
            r#"*define
{definitions}game
*start
mov %0,3
mov $0,"first"
mov %52,99
{multiply}
{append}
end
*mul
click
getparam i%50,%51
_mul %%50,%51
return
*append
getparam2 s%50,$51,%52
add $%50,$51
return
"#,
        ))
        .unwrap();
        let mut original = Vm::new(&program);
        assert_eq!(original.run(0, None, 100).unwrap(), Yield::Advance);
        assert_eq!(original.number(0), 3);
        let mut restored = Vm::new(&program);
        restored
            .restore_state(&original.save_state().unwrap(), 100)
            .unwrap();
        assert_eq!(
            restored.run(100, Some(Input::Advance), 100).unwrap(),
            Yield::End
        );
        assert_eq!(restored.number(0), 12);
        assert_eq!(restored.string(0), "first second");
        assert_eq!(restored.number(52), 0);
    }
}

#[test]
fn script_menu_bar_preserves_nested_order_and_host_actions_on_restore() {
    use rnscripter::{MenuBarAction, MenuSelectColors, MenuSound, TextSpeed};

    let program = Program::parse(
        r#"*define
resetmenu
insertmenu "Obsolete exit",END
insertmenu "Exit",END
insertmenu "Obsolete fullscreen",FULL
insertmenu "Options",SUB
insertmenu "Display",SUB,1
insertmenu "Fullscreen",FULL,2
insertmenu "Windowed",WINDOW,2
insertmenu "Font",FONT,2
insertmenu "Audio",SUB,1
insertmenu "Mute effects",WAVEOFF,2
insertmenu "Effect volume",DWAVEVOLUME,2
insertmenu "Legacy action",SOMEACTION,2
insertmenu "Text",SUB,1
insertmenu "Fast",TEXTFAST,2
insertmenu "About",VERSION,2
versionstr "試作版, 1.0","制作チーム"
killmenu 1
killmenu 2
stralias selected,#ff0000
menuselectcolor selected,#00ff00,#0000ff
menuselectvoice "open.wav","","hover.wav","choose.wav","warning.wav","yes.wav","no.wav"
rmenu "Save",save
game
*start
click
`Reveal@
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 100)
        .unwrap();
    assert_eq!(
        restored.menu_select_colors(),
        Some(MenuSelectColors {
            selected: [255, 0, 0],
            normal: [0, 255, 0],
            unavailable: [0, 0, 255],
        })
    );
    assert_eq!(restored.menu_sound(MenuSound::Open), Some("open.wav"));
    assert_eq!(restored.menu_sound(MenuSound::Cancel), None);
    assert_eq!(restored.menu_sound(MenuSound::Hover), Some("hover.wav"));
    assert_eq!(restored.menu_sound(MenuSound::Choose), Some("choose.wav"));
    assert_eq!(
        restored.menu_sound(MenuSound::Unavailable),
        Some("warning.wav")
    );
    assert_eq!(restored.menu_sound(MenuSound::Yes), Some("yes.wav"));
    assert_eq!(restored.menu_sound(MenuSound::No), Some("no.wav"));
    let [options, exit] = restored.menu_bar().unwrap() else {
        panic!("expected the submenu before Exit");
    };
    assert_eq!(exit.action, MenuBarAction::System(SystemRequest::End));
    let MenuBarAction::Submenu(groups) = &options.action else {
        panic!("Options should be a submenu");
    };
    assert_eq!(
        groups
            .iter()
            .map(|item| item.caption.as_str())
            .collect::<Vec<_>>(),
        ["Text", "Audio", "Display"]
    );
    let MenuBarAction::Submenu(text) = &groups[0].action else {
        panic!("Text should be a submenu");
    };
    assert_eq!(text[0].action, MenuBarAction::Version);
    assert_eq!(text[1].action.text_speed(), Some(TextSpeed::Fast));
    assert_eq!(restored.version_text(), Some("試作版, 1.0\n制作チーム"));
    let MenuBarAction::Submenu(audio) = &groups[1].action else {
        panic!("Audio should be a submenu");
    };
    assert_eq!(audio[0].action, MenuBarAction::Other("SOMEACTION".into()));
    assert_eq!(audio[1].action, MenuBarAction::WaveVolume);
    assert_eq!(audio[2].action, MenuBarAction::WaveEnabled(false));
    let MenuBarAction::Submenu(display) = &groups[2].action else {
        panic!("Display should be a submenu");
    };
    assert_eq!(display[0].action, MenuBarAction::Font);
    assert_eq!(display[1].action, MenuBarAction::Fullscreen(false));
    assert_eq!(display[2].action, MenuBarAction::Fullscreen(true));
    assert_eq!(
        restored.right_menu().unwrap()[0].action,
        SystemRequest::Save
    );
    restored.set_text_speed(TextSpeed::Fast);
    assert_eq!(
        restored.run(100, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 110 }
    );
}

#[test]
fn choice_sounds_follow_input_without_replaying_open_on_restore() {
    let program = Program::parse(
        r#"*define
selectvoice "open.wav","hover.wav","confirm.wav"
selectcolor #123456+"",#abcdef
game
*start
selnum %0,"One","Two"
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    let options = [String::from("One"), String::from("Two")];
    let sounds = |vm: &mut Vm<'_>| {
        vm.take_audio()
            .into_iter()
            .filter_map(|event| match event {
                AudioEvent::InterfaceSound { path } => Some(path),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Choice(&options));
    assert_eq!(vm.choice_hover(), Some(0));
    assert_eq!(sounds(&mut vm), ["open.wav"]);
    assert!(!vm.set_choice_hover(Some(0)));
    assert!(vm.set_choice_hover(Some(1)));
    assert!(!vm.set_choice_hover(Some(1)));
    assert!(!vm.set_choice_hover(Some(2)));
    assert_eq!(vm.choice_hover(), Some(1));
    assert!(vm.set_choice_hover(None));
    assert_eq!(vm.choice_hover(), None);
    assert_eq!(sounds(&mut vm), ["hover.wav"]);

    let saved = vm.save_state().unwrap();
    let mut vm = Vm::new(&program);
    vm.restore_state(&saved, 100).unwrap();
    assert_eq!(vm.choice_hover(), Some(0));
    assert_eq!(vm.scene().choice_color(true), [0x12, 0x34, 0x56]);
    assert_eq!(vm.scene().choice_color(false), [0xab, 0xcd, 0xef]);
    assert_eq!(
        vm.run(100, Some(Input::Choose(2)), 100).unwrap(),
        Yield::Choice(&options)
    );
    assert!(!vm.set_choice_hover(Some(0)));
    assert!(sounds(&mut vm).is_empty());
    assert!(vm.set_choice_hover(Some(1)));
    assert_eq!(
        vm.run(101, Some(Input::Choose(1)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(sounds(&mut vm), ["hover.wav", "confirm.wav"]);
    assert_eq!(vm.number(0), 1);
    assert_eq!(vm.choice_hover(), None);
}

#[test]
fn restored_choices_preserve_numbering_and_subroutine_returns() {
    let program = Program::parse(
        r#"*start
selnum %0,"First",
           ""

         , "Third"
selgosub "Record",*record
add %1,10
end
*record
mov %1,5
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(
        vm.run(0, None, 100).unwrap(),
        Yield::Choice(&["First".into(), "Third".into()])
    );
    // Older snapshots could keep auto mode enabled through a choice.
    vm.set_auto_mode(true, 0);

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 100)
        .unwrap();
    assert!(!restored.auto_mode());
    assert_eq!(
        restored.run(100, Some(Input::Choose(1)), 100).unwrap(),
        Yield::Choice(&["Record".into()])
    );
    assert_eq!(restored.number(0), 2);

    let mut resumed = Vm::new(&program);
    resumed
        .restore_state(&restored.save_state().unwrap(), 200)
        .unwrap();
    assert_eq!(
        resumed.run(200, Some(Input::Choose(0)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(resumed.number(1), 15);
}

#[test]
fn text_hook_resumes_inline_dialogue_and_clears_pages_after_restore() {
    let program = Program::parse(
        "*define\ntextgosub *hook\nlinepage\ngame\n*start\nbr\n`First@second\n`Third\\\nend\n*hook\ntextbtnwait %0\nif %0=-1 goto *hook\ngosub *inspect\ntexec\nreturn\n*inspect\nispage %1\ngettext $1\nreturn\n",
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.scene().text, "\nFirst");
    assert!(vm.is_text_button_wait());
    assert!(!vm.saving_allowed());
    assert_eq!(
        vm.run(0, Some(Input::Button(-1)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(vm.scene().text, "\nFirst");
    assert_eq!(vm.run(0, Some(Input::Advance), 100).unwrap(), Yield::Button);
    assert_eq!(vm.scene().text, "\nFirstsecond");
    assert_eq!(vm.number(1), 0);
    assert_eq!(vm.string(1), "First");

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 100)
        .unwrap();
    assert!(restored.is_text_button_wait());
    assert_eq!(
        restored.run(100, Some(Input::Advance), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(restored.scene().text, "Third");
    assert_eq!(restored.number(1), 1);
    assert_eq!(restored.string(1), "Firstsecond");
    assert_eq!(
        restored.run(100, Some(Input::Button(0)), 100).unwrap(),
        Yield::End
    );
    assert!(restored.scene().text.is_empty());
    assert!(restored.saving_allowed());
}

#[test]
fn ruby_preserves_visible_readings_and_the_next_cursor_across_save() {
    let program = Program::parse(
        r#"*start
setwindow 10,30,4,3,20,16,0,8,0,0,0,#ffffff,0,0,120,120
rubyon 12,8,"reading.ttf"
文(字/あいう)@/
getcursorpos %0,%1
getcursorpos2 %2,%3
br
(漢/かん)@
rubyoff
(音/おと)@
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 100)
        .unwrap();
    assert_eq!(
        restored.run(100, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!([restored.number(0), restored.number(1)], [66, 30]);
    assert_eq!(
        restored.run(100, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!([restored.number(2), restored.number(3)], [38, 30]);
    assert_eq!(restored.scene().text, "文字\n漢\n音");
    let mut readings = Vec::new();
    restored
        .scene()
        .position_dialogue(|glyph| {
            if let Some(font) = glyph.font {
                readings.push((glyph.character, glyph.origin, glyph.size, font.to_owned()));
            }
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap();
    let readings: Vec<_> = readings
        .iter()
        .map(|(ch, xy, size, font)| (*ch, *xy, *size, font.as_str()))
        .collect();
    assert_eq!(
        readings,
        [
            ('あ', [30, 22], [12, 8], "reading.ttf"),
            ('い', [42, 22], [12, 8], "reading.ttf"),
            ('う', [54, 22], [12, 8], "reading.ttf"),
            ('か', [10, 46], [12, 8], "reading.ttf"),
            ('ん', [22, 46], [12, 8], "reading.ttf"),
        ]
    );
}

#[test]
fn loop_bgm_is_restored_until_the_script_stops_it() {
    let program = Program::parse(
        r#"*start
loopbgm "intro.wav","body.wav"
click
loopbgmstop
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    let track = AudioEvent::LoopBgm {
        intro: "intro.wav".into(),
        body: "body.wav".into(),
    };
    assert_eq!(vm.take_audio().as_slice(), std::slice::from_ref(&track));
    let mut resumed = Vm::new(&program);
    resumed.restore_state(&vm.save_state().unwrap(), 1).unwrap();
    assert_eq!(resumed.take_audio(), [AudioEvent::StopAll, track]);
    assert_eq!(
        resumed.run(2, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(resumed.take_audio(), [AudioEvent::StopLoopBgm]);
    vm.restore_state(&resumed.save_state().unwrap(), 3).unwrap();
    assert_eq!(vm.take_audio(), [AudioEvent::StopAll]);
}

#[test]
fn absolute_wait_and_button_elapsed_time_survive_a_new_host_clock() {
    let program = Program::parse(
        r#"*start
resettimer
wait 70
gettimer %0
waittimer 200
gettimer %1
btntime 90
btnwait2 %2
getbtntimer %3
gettimer %4
waittimer 100
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(
        vm.run(1000, None, 100).unwrap(),
        Yield::Timer { until_ms: 1070 }
    );
    assert_eq!(
        vm.run(1070, None, 100).unwrap(),
        Yield::Timer { until_ms: 1200 }
    );
    assert_eq!(vm.number(0), 70);
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state_at(1100).unwrap(), 10)
        .unwrap();
    assert_eq!(
        restored.run(109, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 110 }
    );
    assert_eq!(restored.run(110, None, 100).unwrap(), Yield::Button);
    assert_eq!(restored.number(1), 200);

    vm.restore_state(&restored.save_state_at(150).unwrap(), 5)
        .unwrap();
    assert_eq!(
        vm.run(15, Some(Input::Button(999)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(vm.run(55, None, 100).unwrap(), Yield::End);
    assert_eq!([vm.number(2), vm.number(3), vm.number(4)], [-2, 90, 290]);
}

#[test]
fn loading_a_slot_keeps_the_active_session_volume() {
    let program = Program::parse(
        r#"*start
mp3vol 60
click
getmp3vol %0
mp3vol 30
chvol 5,33
voicevol 120
getvoicevol %1
end
"#,
    )
    .unwrap();
    let saved = Vm::new(&program).save_state().unwrap();
    let mut vm = Vm::new(&program);
    vm.restore_state(&saved, 0).unwrap();
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        vm.take_audio(),
        [
            AudioEvent::StopAll,
            AudioEvent::Volume {
                bus: AudioBus::Music,
                percent: 60
            }
        ]
    );
    let slot = vm.save_state().unwrap();
    assert_eq!(vm.run(1, Some(Input::Advance), 100).unwrap(), Yield::End);
    assert_eq!(
        vm.take_audio(),
        [
            AudioEvent::Volume {
                bus: AudioBus::Music,
                percent: 30
            },
            AudioEvent::ChannelVolume {
                channel: 5,
                percent: 33
            },
            AudioEvent::Volume {
                bus: AudioBus::Voice,
                percent: 100
            }
        ]
    );
    vm.restore_state(&slot, 2).unwrap();
    assert_eq!(vm.run(2, Some(Input::Advance), 100).unwrap(), Yield::End);
    assert_eq!([vm.number(0), vm.number(1)], [30, 100]);
}

#[test]
fn array_operands_and_pending_input_destinations_survive_a_save() {
    let program = Program::parse(
        r#"*define
dim ?0[1][2]
dim ?1[0]
game
*start
mov3 ?0[1][0],10,20,30
mov ?1[0],1
add ?0[?1[0]][0],?0[1][2]
selnum ?0[?1[0]][1],"First","Second"
btn 7,0,0,10,10,0,0
btnwait2 ?0[1][2]
mov3 %10,?0[1][0],?0[1][1],?0[1][2]
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert!(matches!(vm.run(0, None, 100).unwrap(), Yield::Choice(_)));
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(
        restored.run(11, Some(Input::Choose(1)), 100).unwrap(),
        Yield::Button
    );
    vm.restore_state(&restored.save_state().unwrap(), 20)
        .unwrap();
    assert_eq!(vm.run(21, Some(Input::Button(7)), 100).unwrap(), Yield::End);
    assert_eq!([vm.number(10), vm.number(11), vm.number(12)], [40, 1, 7]);
}

#[test]
fn random_commands_resume_the_same_sequence_after_restoring() {
    let program = Program::parse(
        r#"*start
rnd %10,7
click
rnd %0,1
rnd2 %1,-4,-4
rnd2 %2,-1000000,1000000
rnd %3,19
end
"#,
    )
    .unwrap();
    let mut vm = Vm::with_seed(&program, 99);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    let mut restored = Vm::with_seed(&program, 2);
    restored
        .restore_state(&vm.save_state().unwrap(), 100)
        .unwrap();
    assert_eq!(vm.run(1, Some(Input::Advance), 100).unwrap(), Yield::End);
    assert_eq!(
        restored.run(100, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert_eq!([vm.number(0), vm.number(1)], [0, -4]);
    assert!((-1000000..=1000000).contains(&vm.number(2)));
    assert!((0..19).contains(&vm.number(3)));
    assert_eq!(
        [vm.number(2), vm.number(3)],
        [restored.number(2), restored.number(3)]
    );
}

#[test]
fn a_saved_file_check_waits_for_the_host_and_writes_its_array_result() {
    let program = Program::parse(
        r#"*start
dim ?0[1]
fileexist ?0[1],"data.bmp"
mov %0,?0[1]
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::FileExists("data.bmp"));
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 5)
        .unwrap();
    assert_eq!(
        restored.run(6, Some(Input::Advance), 100).unwrap(),
        Yield::FileExists("data.bmp")
    );
    assert_eq!(
        restored.run(7, Some(Input::FileExists(true)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(restored.number(0), 1);
}

#[test]
fn autoclick_rebases_dialogue_and_advances_through_text_hooks() {
    let program = Program::parse(
        r#"*start
autoclick 120
`First\
textgosub *wait_for_text
`Second\
click
end
*wait_for_text
textbtnwait %0
texec
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.input_wait_deadline(), Some(120));
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state_at(80).unwrap(), 1000)
        .unwrap();
    assert_eq!(restored.input_wait_deadline(), Some(1040));
    assert_eq!(restored.run(1039, None, 100).unwrap(), Yield::Advance);
    assert_eq!(restored.run(1040, None, 100).unwrap(), Yield::Button);
    assert_eq!(restored.scene().text, "Second");
    assert_eq!(restored.input_wait_deadline(), Some(1160));
    assert_eq!(restored.run(1160, None, 100).unwrap(), Yield::Advance);
    assert_eq!(restored.number(0), 0);
    assert!(restored.scene().text.is_empty());
    assert_eq!(restored.input_wait_deadline(), None);
}

#[test]
fn dialogue_reveal_restores_visible_glyphs_and_keeps_the_next_click_for_the_script() {
    let program = Program::parse(
        r#"*start
setwindow 10,20,12,3,16,16,0,8,0,0,0,#ffffff,0,0,199,199
defaultspeed 40,10,2
textspeeddefault
rubyon 6,6
(漢字/かん)録@/
mov %10,1
end
"#,
    )
    .unwrap();
    let drawn = |vm: &Vm<'_>| {
        let mut glyphs = String::new();
        vm.scene()
            .position_dialogue(|glyph| {
                glyphs.push(glyph.character);
                Ok::<_, std::convert::Infallible>(())
            })
            .unwrap();
        glyphs
    };
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 10 });
    assert_eq!(vm.scene().visible_text(), "漢");
    assert_eq!(drawn(&vm), "漢");
    assert_eq!(
        vm.run(10, None, 100).unwrap(),
        Yield::Timer { until_ms: 20 }
    );
    assert_eq!(drawn(&vm), "漢字かん");

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state_at(12).unwrap(), 100)
        .unwrap();
    assert_eq!(
        restored.run(107, None, 100).unwrap(),
        Yield::Timer { until_ms: 108 }
    );
    assert_eq!(restored.scene().visible_text(), "漢字");
    assert_eq!(
        restored.run(107, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.scene().visible_text(), "漢字録");
    assert_eq!(restored.number(10), 0);
    assert_eq!(
        restored.run(108, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert_eq!(restored.number(10), 1);
}

#[test]
fn old_movie_layer_uses_its_sprite_slot_and_restores_settings() {
    use rnscripter::{LayerEffect, OldMovieSettings};

    let program = Program::parse(
        r#"*define
setlayer 2,100,"oldmovie.dll/0"
filelog
game
*start
lsp 9,":c;still.bmp",20,30
lsp 4,"*2"
layermessage 2,"s|6,12,0,25,500,9"
print 1
click
csp 4
print 1
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(
        vm.run(0, None, 100).unwrap(),
        Yield::ImageAccess("still.bmp")
    );
    assert_eq!(
        vm.run(0, Some(Input::ImageAccessed(true)), 100).unwrap(),
        Yield::Advance
    );
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 0)
        .unwrap();
    let scene = restored.scene();
    assert_eq!(scene.sprites[&4].layer_id(), Some(2));
    assert_eq!(scene.sprites[&9].layer_id(), None);
    assert_eq!((scene.sprites[&9].x, scene.sprites[&9].y), (20, 30));
    assert_eq!(
        scene.layers[&2],
        LayerEffect::OldMovie {
            interval_ms: 100,
            settings: Some(OldMovieSettings {
                blur: 3,
                noise: 12,
                glow: 0,
                scratches: 25,
                dust: 400,
                dust_sprite: Some(9),
            }),
        }
    );
    assert_eq!(
        restored.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert!(!restored.scene().sprites.contains_key(&4));
    assert!(restored.scene().sprites.contains_key(&9));
}

#[test]
fn atlas_blits_survive_a_timed_save_and_end_at_the_next_graphics_update() {
    let program = Program::parse(
        r#"*start
btndef "credits.jpg"
blt 140,0,360,480,0,5,360,480
wait 10
blt 140,0,360,480,0,6,360,480
ofscpy
print 0
click
print 1
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 10 });
    let frame = &vm.scene().screen_blits[0];
    assert_eq!(frame.image, "credits.jpg");
    assert_eq!(frame.destination, [140, 0, 360, 480]);
    assert_eq!(frame.source, [0, 5, 360, 480]);
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_game_at(5).unwrap(), 50)
        .unwrap();
    assert!(restored.scene().screen_blits.is_empty());
    restored
        .restore_state(&vm.save_state_at(5).unwrap(), 50)
        .unwrap();
    assert_eq!(restored.scene().screen_blits, vm.scene().screen_blits);
    assert_eq!(restored.run(55, None, 100).unwrap(), Yield::Advance);
    assert_eq!(restored.scene().screen_blits.last().unwrap().source[1], 6);
    assert_eq!(
        restored.run(56, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert!(restored.scene().screen_blits.is_empty());
}

#[test]
fn click_mode_restores_with_engine_state_and_follows_the_current_setting_on_slot_load() {
    use rnscripter::ClickMode;

    let program = Program::parse("*start\nclick\n甲@乙\\\nend\n").unwrap();
    let mut vm = Vm::new(&program);
    vm.set_click_mode(ClickMode::Page);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    let snapshot = vm.save_state().unwrap();
    let slot = vm.save_game_at(0).unwrap();

    let mut restored = Vm::new(&program);
    restored.restore_state(&snapshot, 10).unwrap();
    assert_eq!(
        restored.run(10, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.scene().visible_text(), "甲乙");

    restored.set_click_mode(ClickMode::Normal);
    restored.load_game_at(&slot, 20).unwrap();
    assert_eq!(
        restored.run(20, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.scene().visible_text(), "甲");

    let mut json: serde_json::Value = serde_json::from_slice(&snapshot[5..]).unwrap();
    json.as_object_mut().unwrap().remove("click_mode");
    let mut legacy = snapshot[..5].to_vec();
    serde_json::to_writer(&mut legacy, &json).unwrap();
    restored.set_click_mode(ClickMode::Page);
    restored.restore_state(&legacy, 30).unwrap();
    assert_eq!(
        restored.run(30, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.scene().visible_text(), "甲");
}

#[test]
fn scene_filters_publish_with_graphics_and_restore_pending_changes() {
    use rnscripter::{NegativeFilter, SceneFilter, host_effects::filter_rgb};

    let program = Program::parse(
        r#"*start
monocro #996633
nega 1
print 0
click
print 1
monocro off
nega 2
click
print 1
click
nega 0
print 1
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert!(vm.scene().filter.is_identity());
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 0)
        .unwrap();
    assert_eq!(
        restored.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(
        restored.scene().filter,
        SceneFilter {
            monochrome: Some([153, 102, 51]),
            negative: NegativeFilter::BeforeMonochrome,
        }
    );
    assert_eq!(
        filter_rgb(restored.scene().filter, [255, 0, 0]),
        [101, 67, 33]
    );
    vm.restore_state(&restored.save_state().unwrap(), 0)
        .unwrap();
    assert_eq!(vm.scene().filter, restored.scene().filter);
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().filter.monochrome, None);
    assert_eq!(vm.scene().filter.negative, NegativeFilter::AfterMonochrome);
    assert_eq!(vm.run(2, Some(Input::Advance), 100).unwrap(), Yield::End);
    assert!(vm.scene().filter.is_identity());
}

#[test]
fn dialogue_colors_style_glyphs_and_survive_restore_and_page_breaks() {
    let program = Program::parse(
        r##"*start
setwindow 10,20,12,3,16,16,0,8,0,0,0,#ffffff,0,0,199,199
textcolor #010203
赤#040506 青@
mov $0,"#aBcDeF"
textcolor $0
' "After"\
次@
end
"##,
    )
    .unwrap();
    let glyphs = |vm: &Vm<'_>| {
        let mut glyphs = Vec::new();
        vm.scene()
            .position_dialogue(|glyph| {
                glyphs.push((glyph.character, glyph.color));
                Ok::<_, std::convert::Infallible>(())
            })
            .unwrap();
        glyphs
    };
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().visible_text(), "赤青");
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 0)
        .unwrap();
    assert_eq!(glyphs(&restored), [('赤', [1, 2, 3]), ('青', [4, 5, 6])]);
    assert_eq!(
        restored.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.scene().visible_text(), "赤青\n\"After\"");
    let styled = glyphs(&restored);
    assert_eq!(styled[..2], [('赤', [1, 2, 3]), ('青', [4, 5, 6])]);
    assert_eq!(styled.last(), Some(&('"', [0xab, 0xcd, 0xef])));
    assert_eq!(
        restored.run(2, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(glyphs(&restored), [('次', [0xab, 0xcd, 0xef])]);
}

#[test]
fn automatic_dialogue_uses_its_character_count_and_waits_for_voice() {
    let program = Program::parse(
        r#"*start
automode_time -30
menu_automode
`One@/
textgosub *hook
`Two\
end
*hook
textbtnwait %0
texec
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.input_wait_deadline(), Some(90));
    vm.set_voice_playing(true);
    assert_eq!(vm.input_wait_deadline(), None);
    assert_eq!(vm.run(100, None, 100).unwrap(), Yield::Advance);
    vm.set_voice_playing(false);
    assert_eq!(vm.run(100, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.input_wait_deadline(), Some(190));

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state_at(120).unwrap(), 200)
        .unwrap();
    assert!(restored.auto_mode());
    assert_eq!(restored.input_wait_deadline(), Some(270));
    restored.set_voice_playing(true);
    assert_eq!(restored.run(300, None, 100).unwrap(), Yield::Button);
    restored.set_voice_playing(false);
    assert_eq!(restored.run(301, None, 100).unwrap(), Yield::End);
    assert_eq!(restored.number(0), 0);
}

#[test]
fn csv_round_trip_preserves_quoted_fields_and_saved_reader_position() {
    let program = Program::parse(
        r#"*start
csvopen "state.csv","w"
csvwrite "a,b",7
csvwrite "",-2
csvclose
csvopen "state.csv","r"
csvread $0,%0
click
csvread $1,%1
csveof %2
csvclose
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    let csv = b"\"a,b\",7\r\n\"\",-2";
    assert_eq!(
        vm.run(0, None, 100).unwrap(),
        Yield::WriteCsv {
            path: "state.csv",
            bytes: csv
        }
    );
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::ReadCsv("state.csv")
    );
    vm.provide_csv(csv).unwrap();
    assert_eq!(vm.run(2, None, 100).unwrap(), Yield::Advance);
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 100)
        .unwrap();
    assert_eq!(
        restored.run(101, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert_eq!((restored.string(0), restored.number(0)), ("a,b", 7));
    assert_eq!(
        (restored.string(1), restored.number(1), restored.number(2)),
        ("", -2, 1)
    );
}

#[test]
fn text_sprites_keep_their_font_settings_after_clear_and_restore() {
    let program = Program::parse(
        r#"*start
spfont "wide.ttf",32,26,4,3,1,1
lsp 1,":s#ffffffA",0,0
spfont clear
lsp 2,":s#ffffffB",0,32
print 1
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    let sprites = &restored.scene().sprites;
    let font = sprites[&1].text_font.as_ref().unwrap();
    assert_eq!(font.name, "wide.ttf");
    assert_eq!(font.metrics.unwrap().spacing, [4, 3]);
    assert_eq!(sprites[&1].text_font_size, Some([32, 26]));
    assert!(sprites[&2].text_font.is_none());
    assert_eq!(sprites[&2].text_font_size, Some([24, 24]));
}

#[test]
fn clickvoice_distinguishes_waits_and_does_not_play_on_automatic_advance() {
    let program = Program::parse(
        r#"*define
clickvoice "click.wav","page.wav"
autoclick 120
game
*start
`Click@
`Page\
`Skip@
`Timeout\
click
end
"#,
    )
    .unwrap();
    let click = AudioEvent::InterfaceSound {
        path: "click.wav".into(),
    };
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.take_audio().as_slice(), std::slice::from_ref(&click));

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state_at(1).unwrap(), 100)
        .unwrap();
    assert_eq!(restored.take_audio(), [AudioEvent::StopAll]);
    assert_eq!(
        restored.run(101, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(
        restored.take_audio(),
        [AudioEvent::InterfaceSound {
            path: "page.wav".into()
        }]
    );
    assert_eq!(
        restored
            .run(102, Some(Input::AdvanceSilently), 100)
            .unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.run(222, None, 100).unwrap(), Yield::Advance);
    assert!(restored.take_audio().is_empty());
    assert_eq!(
        restored.run(223, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert_eq!(restored.take_audio(), [click]);
}

#[test]
fn hidden_sprite_size_request_survives_save_and_returns_cell_count() {
    let program = Program::parse(
        r#"*start
dim ?0[1]
lsph 2,":c/3,10,3;sheet.png",-4,9
getsppos 2,%0,%1
getspmode %2,2
getspsize 2,?0[0],?0[1],%3
mov %4,?0[0]
mov %5,?0[1]
vsp 2,1
getspmode %6,2
getspsize 99,%7,%8,%9
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    let Yield::SpriteSize(sprite) = vm.run(0, None, 100).unwrap() else {
        panic!("expected host measurement of the hidden sprite");
    };
    assert_eq!(sprite.image, ":c/3,10,3;sheet.png");
    assert!(!sprite.visible);
    assert_eq!([vm.number(0), vm.number(1), vm.number(2)], [-4, 9, 0]);
    assert!(vm.scene().sprites.is_empty());

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert!(matches!(
        restored.run(10, None, 100).unwrap(),
        Yield::SpriteSize(_)
    ));
    assert_eq!(
        restored
            .run(10, Some(Input::SpriteSize([20, 30])), 100)
            .unwrap(),
        Yield::End
    );
    assert_eq!(
        (3..=9)
            .map(|slot| restored.number(slot))
            .collect::<Vec<_>>(),
        [3, 20, 30, 1, 0, 0, 0]
    );
}

#[test]
fn custom_save_menu_and_pending_slot_check_survive_restore() {
    let program = Program::parse(
        r#"*define
savenumber 12
savename "Write progress","Continue from file","Bookmark"
game
*start
dim ?0[0]
savefileexist ?0[0],12
mov %0,?0[0]
mov %1,10
savefileexist %1,0
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.save_menu().slots, 9);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::SaveSlotExists(12));

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(restored.save_menu().slots, 12);
    assert_eq!(
        restored
            .save_menu()
            .names
            .as_ref()
            .unwrap()
            .each_ref()
            .map(String::as_str),
        ["Write progress", "Continue from file", "Bookmark"]
    );
    assert_eq!(
        restored.run(10, None, 100).unwrap(),
        Yield::SaveSlotExists(12)
    );
    assert_eq!(
        restored
            .run(10, Some(Input::SaveSlotExists(true)), 100)
            .unwrap(),
        Yield::End
    );
    assert_eq!([restored.number(0), restored.number(1)], [1, 0]);
}

#[test]
fn direct_save_resumes_after_the_write_and_load_can_replace_live_state() {
    let program = Program::parse(
        r#"*start
mov %0,7
savegame 3
click
mov %0,9
loadgame 3
mov %0,99
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(
        vm.run(1, None, 100).unwrap(),
        Yield::SaveSlot {
            slot: 3,
            write: true
        }
    );
    let save = vm.save_state_at(1).unwrap();
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(
        vm.run(2, Some(Input::Advance), 100).unwrap(),
        Yield::SaveSlot {
            slot: 3,
            write: false
        }
    );
    assert_eq!(vm.number(0), 9);
    vm.restore_state(&save, 20).unwrap();
    assert_eq!(vm.run(20, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.number(0), 7);
}

#[test]
fn loading_a_slot_runs_the_hook_once_and_rebases_the_suspended_wait() {
    let program = Program::parse(
        r#"*define
loadgosub *loaded
game
*start
wait 50
add %0,1
end
*loaded
add %1,1
gosub *nested
return
*nested
savegame 4
wait 100
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(
        vm.run(100, None, 100).unwrap(),
        Yield::Timer { until_ms: 150 }
    );
    let slot = vm.save_state_at(120).unwrap();

    vm.restore_state(&slot, 500).unwrap();
    assert_eq!(
        vm.run(500, None, 100).unwrap(),
        Yield::Timer { until_ms: 530 }
    );
    assert_eq!(vm.number(1), 0);

    vm.load_game_at(&slot, 1000).unwrap();
    assert_eq!(
        vm.run(1000, None, 100).unwrap(),
        Yield::SaveSlot {
            slot: 4,
            write: true
        }
    );
    let inside_hook = vm.save_game_at(1000).unwrap();
    vm.load_game_at(&inside_hook, 2000).unwrap();
    assert_eq!(
        vm.run(2000, None, 100).unwrap(),
        Yield::Timer { until_ms: 2100 }
    );
    assert_eq!(
        vm.run(2100, None, 100).unwrap(),
        Yield::Timer { until_ms: 2130 }
    );
    assert_eq!(vm.run(2130, None, 100).unwrap(), Yield::End);
    assert_eq!([vm.number(0), vm.number(1)], [1, 1]);
}

#[test]
fn loading_a_game_slot_exits_auto_mode_before_the_load_hook() {
    let program = Program::parse(
        r#"*define
loadgosub *loaded
game
*start
automode_time 30
mov %1,-1
menu_automode
`Wait for input@
isskip %0
end
*loaded
isskip %1
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.input_wait_deadline(), Some(30));
    let slot = vm.save_game_at(10).unwrap();

    vm.load_game_at(&slot, 100).unwrap();
    assert_eq!(vm.run(100, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.number(1), 0);
    assert_eq!(vm.input_wait_deadline(), None);
    assert_eq!(vm.run(200, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.run(200, Some(Input::Advance), 100).unwrap(), Yield::End);
    assert_eq!(vm.number(0), 0);
}

#[test]
fn loading_during_dialogue_reveal_preserves_the_click_after_the_hook() {
    let program = Program::parse(
        r#"*define
loadgosub *loaded
game
*start
setwindow 12,12,20,4,16,16,0,0,25,0,0,#000000,0,0,319,79
`Before the click@
add %0,1
end
*loaded
add %1,1
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 25 });
    let slot = vm.save_state_at(10).unwrap();

    vm.load_game_at(&slot, 100).unwrap();
    assert_eq!(vm.run(100, None, 100).unwrap(), Yield::Advance);
    assert_eq!([vm.number(0), vm.number(1)], [0, 1]);
    assert_eq!(vm.run(100, Some(Input::Advance), 100).unwrap(), Yield::End);
    assert_eq!(vm.number(0), 1);
}

#[test]
fn save_caption_reads_preserve_the_live_state_and_handle_unlabeled_slots() {
    let program = Program::parse(
        r#"*start
savegame2 3,"Chapter 2"
mov %0,7
getsavestr $0,3
mov $1,"stale"
getsavestr $1,4
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    let unlabeled = vm.save_state().unwrap();
    assert_eq!(
        vm.run(0, None, 100).unwrap(),
        Yield::SaveSlot {
            slot: 3,
            write: true
        }
    );
    let labeled = vm.save_state().unwrap();
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::SaveSlotCaption(3)
    );
    assert_eq!(vm.number(0), 7);
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 20)
        .unwrap();
    assert_eq!(
        restored.run(20, None, 100).unwrap(),
        Yield::SaveSlotCaption(3)
    );
    restored.provide_save_caption(restored.saved_caption(&labeled).unwrap());
    assert_eq!(
        restored.run(20, None, 100).unwrap(),
        Yield::SaveSlotCaption(4)
    );
    assert_eq!(restored.string(0), "Chapter 2");
    assert_eq!(restored.number(0), 7);
    restored.provide_save_caption(restored.saved_caption(&unlabeled).unwrap());
    assert_eq!(restored.run(20, None, 100).unwrap(), Yield::End);
    assert!(restored.string(1).is_empty());
}

#[test]
fn left_or_right_click_wait_resumes_with_the_legacy_return_value() {
    let program = Program::parse("*start\nlrclick\ngetret %0\nlrclick\ngetret %1\nend\n").unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert!(vm.waiting_for_right_click());
    assert!(vm.take_stop_skip_request());
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.number(0), 1);

    let mut resumed = Vm::new(&program);
    resumed
        .restore_state(&vm.save_state().unwrap(), 20)
        .unwrap();
    assert!(resumed.waiting_for_right_click());
    assert_eq!(
        resumed.run(21, Some(Input::RightClick), 100).unwrap(),
        Yield::End
    );
    assert_eq!([resumed.number(0), resumed.number(1)], [1, 0]);
}

#[test]
fn manual_save_points_preserve_dialogue_and_explicit_checkpoints() {
    let program = Program::parse(
        r#"*define
autosaveoff
game
*start
mov %0,1
`First page@
mov %0,2
saveoff
saveon
savegame 1
mov %0,3
savepoint
mov %0,4
click
savegame2 2,"Map checkpoint"
textclear
mov %0,5
`Next page@
mov %0,6
savegame 3
end
"#,
    )
    .unwrap();
    let save_slot = |slot| Yield::SaveSlot { slot, write: true };
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.run(1, Some(Input::Advance), 100).unwrap(), save_slot(1));
    assert!(vm.saving_allowed());
    assert_eq!(vm.number(0), 2);
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_game_at(1).unwrap(), 100)
        .unwrap();
    assert_eq!(restored.number(0), 1);
    assert_eq!(restored.run(100, None, 100).unwrap(), Yield::Advance);
    assert_eq!(restored.scene().visible_text(), "First page");

    assert_eq!(
        vm.run(2, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    let live = vm.save_state().unwrap();
    vm.restore_state(&live, 200).unwrap();
    assert_eq!(vm.number(0), 4);
    assert_eq!(
        vm.run(201, Some(Input::Advance), 100).unwrap(),
        save_slot(2)
    );
    let checkpoint = vm.save_game_at(201).unwrap();
    assert_eq!(
        vm.saved_caption(&checkpoint).unwrap().as_deref(),
        Some("Map checkpoint")
    );
    restored.restore_state(&checkpoint, 300).unwrap();
    assert_eq!(restored.number(0), 3);
    assert_eq!(restored.run(300, None, 100).unwrap(), Yield::Advance);
    assert_eq!(restored.number(0), 4);
    let checkpoint_again = restored.save_game_at(300).unwrap();
    restored.restore_state(&checkpoint_again, 400).unwrap();
    assert_eq!(restored.number(0), 3);

    assert_eq!(
        vm.run(202, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(
        vm.run(203, Some(Input::Advance), 100).unwrap(),
        save_slot(3)
    );
    restored
        .restore_state(&vm.save_game_at(203).unwrap(), 500)
        .unwrap();
    assert_eq!(restored.number(0), 5);
    assert_eq!(restored.run(500, None, 100).unwrap(), Yield::Advance);
    assert_eq!(restored.scene().visible_text(), "Next page");
}

#[test]
fn saving_from_a_custom_dialogue_menu_restores_the_story_page() {
    let program = Program::parse(
        r#"*define
textgosub *dialogue_input
game
*start
`Saved page\
`Later page\
end
*dialogue_input
btnwait %0
if %0==-1 gosub *save_menu
if %0==-1 goto *dialogue_input
texec
return
*save_menu
btn 1,0,0,10,10,0,0
btnwait %1
savegame 1
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(
        vm.run(1, Some(Input::Button(-1)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(
        vm.run(2, Some(Input::Button(1)), 100).unwrap(),
        Yield::SaveSlot {
            slot: 1,
            write: true
        }
    );
    let data = vm.save_game_at(2).unwrap();

    let mut reopened = Vm::new(&program);
    reopened.load_game_at(&data, 100).unwrap();
    assert_eq!(reopened.run(100, None, 100).unwrap(), Yield::Button);
    assert_eq!(reopened.scene().visible_text(), "Saved page");
    assert!(reopened.scene().buttons.is_empty());
    assert_eq!(
        reopened.run(101, Some(Input::Button(0)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(reopened.scene().visible_text(), "Later page");
}

#[test]
fn loading_a_slot_saved_in_custom_selection_reopens_the_choice() {
    let program = Program::parse(
        r#"*start
mov %7,1
csel "Continue",*story
*customsel
inc %7
cselbtn 0,7,10,10
btnwait2 %0
if %0=-1 savegame 4
if %0=7 saveon:cselgoto 0
goto *customsel
*story
mov %1,2
savegame 5
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(
        vm.run(1, Some(Input::Button(-1)), 100).unwrap(),
        Yield::SaveSlot {
            slot: 4,
            write: true
        }
    );
    let slot = vm.save_game_at(1).unwrap();

    let mut reopened = Vm::new(&program);
    reopened.load_game_at(&slot, 100).unwrap();
    assert_eq!(reopened.number(7), 1);
    assert_eq!(reopened.run(100, None, 100).unwrap(), Yield::Button);
    assert!(!reopened.saving_allowed());
    assert_eq!([reopened.number(0), reopened.number(7)], [0, 2]);
    assert_eq!(
        reopened.run(101, Some(Input::Button(7)), 100).unwrap(),
        Yield::SaveSlot {
            slot: 5,
            write: true
        }
    );
    assert!(reopened.saving_allowed());
    reopened
        .load_game_at(&reopened.save_game_at(101).unwrap(), 200)
        .unwrap();
    assert_eq!(reopened.run(200, None, 100).unwrap(), Yield::End);
    assert_eq!(reopened.number(1), 2);
}

#[test]
fn system_menu_can_save_the_dialogue_checkpoint_inside_a_text_hook() {
    use rnscripter::host_menu::{MenuAction, MenuModal};

    let program = Program::parse(
        r#"*define
rmenu "Save",SAVE,"Load",LOAD
textgosub *dialogue_input
game
*start
`First page\
`Second page\
end
*dialogue_input
textbtnwait %0
if %0==-1 systemcall rmenu:goto *dialogue_input
texec
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert!(!vm.saving_allowed());
    assert_eq!(
        vm.run(1, Some(Input::Button(-1)), 100).unwrap(),
        Yield::System(SystemRequest::Menu)
    );
    let menu = MenuModal::system(vm.right_menu().unwrap(), vm.saving_allowed());
    assert_eq!(
        menu.action(0),
        Some(MenuAction::System(SystemRequest::Save))
    );
    let saved = vm.save_game_at(1).unwrap();

    let mut reopened = Vm::new(&program);
    reopened.load_game_at(&saved, 100).unwrap();
    assert_eq!(reopened.run(100, None, 100).unwrap(), Yield::Button);
    assert_eq!(reopened.scene().visible_text(), "First page");
    assert_eq!(
        reopened.run(101, Some(Input::Button(0)), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(reopened.scene().visible_text(), "Second page");
}

#[test]
fn saveoff_pins_slot_progress_across_host_snapshots_until_saveon() {
    let program = Program::parse(
        r#"*start
mov %0,7
saveoff
mov %0,9
click
savegame2 2,"Visible caption"
saveon
savegame 3
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert!(!vm.saving_allowed());
    assert_eq!(vm.number(0), 9);
    let mut resumed = Vm::new(&program);
    resumed
        .restore_state(&vm.save_state().unwrap(), 20)
        .unwrap();
    assert_eq!(resumed.number(0), 9);
    assert_eq!(
        resumed.run(21, Some(Input::Advance), 100).unwrap(),
        Yield::SaveSlot {
            slot: 2,
            write: true
        }
    );

    let pinned = resumed.save_game_at(21).unwrap();
    assert_eq!(
        resumed.saved_caption(&pinned).unwrap().as_deref(),
        Some("Visible caption")
    );
    let mut game = Vm::new(&program);
    game.restore_state(&pinned, 40).unwrap();
    assert_eq!(game.number(0), 7);
    assert!(game.saving_allowed());

    assert_eq!(
        resumed.run(22, Some(Input::Advance), 100).unwrap(),
        Yield::SaveSlot {
            slot: 3,
            write: true
        }
    );
    let live = resumed.save_game_at(22).unwrap();
    game.restore_state(&live, 40).unwrap();
    assert_eq!(game.number(0), 9);
    assert_eq!(game.run(40, None, 100).unwrap(), Yield::End);
}

#[test]
fn bgm_loop_point_is_restored_and_empty_path_clears_it() {
    let program =
        Program::parse("*start\nbgm \"(1.25)music.ogg\"\nclick\nbgm \"\"\nclick\nend\n").unwrap();
    let event = AudioEvent::BgmLoopPoint {
        path: "music.ogg".into(),
        offset_ms: 1250,
    };
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.take_audio().as_slice(), std::slice::from_ref(&event));
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(restored.take_audio(), [AudioEvent::StopAll, event]);
    assert_eq!(
        restored.run(10, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(restored.take_audio(), [AudioEvent::StopBgm]);
    vm.restore_state(&restored.save_state().unwrap(), 20)
        .unwrap();
    assert_eq!(vm.take_audio(), [AudioEvent::StopAll]);
}

#[test]
fn legacy_wave_loop_restores_and_stops_independently() {
    let script = Program::parse(
        r#"*start
bgm "music.ogg"
dwaveloop 0,"voice.wav"
waveloop "ambience.wav"
click
wavestop
click
waveloop "ambience.wav"
wave "cue.wav"
click
waveloop "ambience.wav"
stop
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&script);
    let mut restored = Vm::new(&script);
    let bgm = AudioEvent::Bgm {
        path: "music.ogg".into(),
        repeat: true,
    };
    let voice = AudioEvent::Wave {
        channel: 0,
        path: "voice.wav".into(),
        repeat: true,
    };
    let wave = AudioEvent::LegacyWave {
        path: "ambience.wav".into(),
        repeat: true,
    };
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.take_audio(), [bgm.clone(), voice.clone(), wave.clone()]);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(
        restored.take_audio(),
        [
            AudioEvent::StopAll,
            bgm.clone(),
            wave.clone(),
            voice.clone()
        ]
    );
    for (time, expected, replay) in [
        (
            11,
            vec![AudioEvent::StopLegacyWave],
            vec![bgm.clone(), voice.clone()],
        ),
        (
            12,
            vec![
                wave.clone(),
                AudioEvent::LegacyWave {
                    path: "cue.wav".into(),
                    repeat: false,
                },
            ],
            vec![bgm, voice.clone()],
        ),
        (
            13,
            vec![wave, AudioEvent::StopBgm, AudioEvent::StopLegacyWave],
            vec![voice],
        ),
    ] {
        assert_eq!(
            restored.run(time, Some(Input::Advance), 100).unwrap(),
            Yield::Advance
        );
        assert_eq!(restored.take_audio(), expected);
        vm.restore_state(&restored.save_state().unwrap(), time)
            .unwrap();
        assert_eq!(
            vm.take_audio(),
            [vec![AudioEvent::StopAll], replay].concat()
        );
    }
}

#[test]
fn preloaded_wave_restores_silently_and_only_restarts_once_looping() {
    let program = Program::parse(
        r#"*start
dwaveload 2,"sample.wav"
click
dwaveplayloop 2
click
dwavestop 2
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    let load = AudioEvent::LoadWave {
        channel: 2,
        path: "sample.wav".into(),
    };
    assert_eq!(vm.take_audio().as_slice(), std::slice::from_ref(&load));

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(restored.take_audio(), [AudioEvent::StopAll, load]);
    assert_eq!(
        restored.run(11, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(
        restored.take_audio(),
        [AudioEvent::PlayLoadedWave {
            channel: 2,
            repeat: true
        }]
    );
    vm.restore_state(&restored.save_state().unwrap(), 20)
        .unwrap();
    assert_eq!(
        vm.take_audio(),
        [
            AudioEvent::StopAll,
            AudioEvent::Wave {
                channel: 2,
                path: "sample.wav".into(),
                repeat: true
            }
        ]
    );
    assert_eq!(
        vm.run(21, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    restored
        .restore_state(&vm.save_state().unwrap(), 30)
        .unwrap();
    assert_eq!(restored.take_audio(), [AudioEvent::StopAll]);
}

#[test]
fn save_time_query_restores_its_destinations_and_marks_empty_slots() {
    let program = Program::parse(
        r#"*start
dim ?0[3]
savetime 2,?0[0],?0[1],?0[2],?0[3]
mov %0,?0[0]
mov %1,?0[1]
mov %2,?0[2]
mov %3,?0[3]
savetime 3,%0,%1,%2,%3
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::SaveSlotTime(2));
    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(restored.run(10, None, 100).unwrap(), Yield::SaveSlotTime(2));
    assert_eq!(
        restored
            .run(10, Some(Input::SaveSlotTime(Some([2, 29, 23, 49]))), 100)
            .unwrap(),
        Yield::SaveSlotTime(3)
    );
    assert_eq!(
        [
            restored.number(0),
            restored.number(1),
            restored.number(2),
            restored.number(3)
        ],
        [2, 29, 23, 49]
    );
    assert_eq!(
        restored
            .run(10, Some(Input::SaveSlotTime(None)), 100)
            .unwrap(),
        Yield::End
    );
    assert_eq!(
        [
            restored.number(0),
            restored.number(1),
            restored.number(2),
            restored.number(3)
        ],
        [0, 29, 23, 49]
    );
}

#[test]
fn date_and_time_request_local_calendar_values_from_the_host() {
    let program = Program::parse("*start\ndate %0,%1,%2\ntime %3,%4,%5\nend\n").unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::LocalClock);
    let mut resumed = Vm::new(&program);
    resumed
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    let february = Input::LocalClock([2040, 2, 29, 23, 59, 58]);
    assert_eq!(
        resumed.run(10, Some(february), 100).unwrap(),
        Yield::LocalClock
    );
    let march = Input::LocalClock([2040, 3, 1, 0, 1, 2]);
    assert_eq!(resumed.run(11, Some(march), 100).unwrap(), Yield::End);
    assert_eq!(
        (0..6).map(|slot| resumed.number(slot)).collect::<Vec<_>>(),
        [40, 2, 29, 0, 1, 2]
    );
}

#[test]
fn integer_limits_apply_to_script_writes_and_input_after_restore() {
    let program = Program::parse(
        r#"*define
intlimit 0,-2,3
intlimit 1,1,4
game
*start
mov %0,12
add %0,-20
btndef ""
btn 9,0,0,20,20,0,0
btnwait2 %1
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.number(0), -2);
    let mut resumed = Vm::new(&program);
    resumed
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(
        resumed.run(10, Some(Input::Button(9)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(resumed.number(1), 4);
}

#[test]
fn for_loops_use_the_clamped_counter_after_loading() {
    let program = Program::parse(
        r#"*define
intlimit 0,0,2
game
*start
for %0=1 to 2
inc %1
if %1=3 break
click
next
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!([vm.number(0), vm.number(1)], [2, 2]);

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 10)
        .unwrap();
    assert_eq!(
        restored.run(10, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert_eq!([restored.number(0), restored.number(1)], [2, 3]);
}

#[test]
fn clickstr_page_wait_reveals_one_segment_and_restores_the_text_hook() {
    for (columns, rows, direction) in [(10, 2, 0), (2, 10, 1)] {
        let program = Program::parse(&format!(
            r#"*define
textgosub *hook
clickstr "。",1
game
*start
setwindow 0,0,{columns},{rows},16,16,0,0,0,0,0,#ffffff,0,0,319,239
tateyoko {direction}
textspeed 10
automode_time 20
menu_automode
br
文。続く
end
*hook
ispage %0
textbtnwait %1
texec
return
"#
        ))
        .unwrap();
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 10 });
        assert_eq!(vm.scene().visible_text(), "\n文");
        assert_eq!(vm.run(20, None, 100).unwrap(), Yield::Button);
        assert_eq!(vm.scene().visible_text(), "\n文。");
        assert_eq!(vm.number(0), 1);
        assert_eq!(vm.input_wait_deadline(), Some(40));

        let mut restored = Vm::new(&program);
        restored
            .restore_state(&vm.save_state_at(25).unwrap(), 100)
            .unwrap();
        assert_eq!(restored.input_wait_deadline(), Some(115));
        assert_eq!(
            restored.run(115, None, 100).unwrap(),
            Yield::Timer { until_ms: 125 }
        );
        assert_eq!(restored.scene().visible_text(), "続");
        assert_eq!(restored.run(135, None, 100).unwrap(), Yield::End);
        assert_eq!(restored.scene().text, "続く\n");
        assert!(restored.lookback_pages().any(|page| page == "\n文。"));
    }
}

#[test]
fn clickstr_and_text_hooks_resume_after_real_waits_when_explicit_waits_are_escaped() {
    let program = Program::parse(
        r#"*define
pretextgosub *before
textgosub *hook
clickstr "。",0
game
*start
[名前_@]文。_@次_\章@続
end
*before
gettag $8
inc %8
return
*hook
inc %9
ispage %10
textbtnwait %1
texec
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Button);
    assert_eq!(vm.scene().text, "文。");
    assert_eq!((vm.number(8), vm.number(9), vm.number(10)), (1, 1, 0));
    assert_eq!(vm.string(8), "名前_@");

    let mut restored = Vm::new(&program);
    restored
        .restore_state(&vm.save_state().unwrap(), 0)
        .unwrap();
    assert_eq!(
        restored.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Button
    );
    assert_eq!(restored.scene().text, "文。次章");
    assert_eq!(
        (restored.number(8), restored.number(9), restored.number(10)),
        (1, 2, 0)
    );
    assert_eq!(
        restored.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert_eq!(restored.scene().text, "文。次章続\n");
}

#[test]
fn linepage2_restarts_after_the_saved_line_break_in_both_writing_directions() {
    for (columns, rows, direction) in [(10, 2, 0), (2, 10, 1)] {
        let program = Program::parse(&format!(
            r#"*define
linepage2 1
textgosub *hook
game
*start
setwindow 0,0,{columns},{rows},16,16,0,0,0,0,0,#ffffff,0,0,319,239
tateyoko {direction}
textspeed 10
甲
乙
end
*hook
ispage %0
inc %1
textbtnwait %2
texec
return
"#
        ))
        .unwrap();
        let mut vm = Vm::new(&program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 10 });
        assert_eq!(vm.run(10, None, 100).unwrap(), Yield::Button);
        assert_eq!(vm.scene().text, "甲");
        assert_eq!([vm.number(0), vm.number(1)], [0, 1]);

        let slot = vm.save_state_at(10).unwrap();
        let mut restored = Vm::new(&program);
        restored.restore_state(&slot, 20).unwrap();
        assert_eq!(
            restored.run(20, Some(Input::Advance), 100).unwrap(),
            Yield::Timer { until_ms: 30 }
        );
        assert_eq!(restored.run(30, None, 100).unwrap(), Yield::Button);
        assert_eq!(restored.scene().text, "甲\n乙");
        assert_eq!([restored.number(0), restored.number(1)], [1, 2]);
        assert_eq!(
            restored.run(30, Some(Input::Advance), 100).unwrap(),
            Yield::End
        );
        assert!(restored.scene().text.is_empty());
        assert!(restored.lookback_pages().any(|page| page == "甲\n乙"));
    }
}

#[test]
fn puttext_preserves_the_evaluated_string_through_waits_and_restore() {
    let program = Program::parse(
        r#"*define
textgosub *wait
game
*start
mov %0,1
mov $0,"First@Second\Third %0_@"
if %0=1 puttext $0:mov %2,7 ; puttext "Comment"
if %0=1 puttext "Skipped"
if %0=0 puttext "Literal:;":mov %3,4 ; puttext "Comment"
click
end
*wait
mov %0,0
mov $0,"Changed"
ispage %1
click
if %1=1 textclear
return
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().visible_text(), "First");
    assert_eq!(vm.number(0), 0);
    assert_eq!(vm.number(1), 0);
    let saved = vm.save_state().unwrap();
    let mut vm = Vm::new(&program);
    vm.restore_state(&saved, 100).unwrap();
    assert_eq!(
        vm.run(100, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().visible_text(), "FirstSecond");
    assert_eq!(vm.number(1), 1);
    assert_eq!(vm.number(2), 0);
    let page_wait = vm.save_state().unwrap();
    vm.restore_state(&page_wait, 101).unwrap();
    assert_eq!(
        vm.run(101, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().visible_text(), "Third %0\nLiteral:;\n");
    assert_eq!([vm.number(2), vm.number(3)], [7, 4]);
    assert_eq!(vm.run(102, Some(Input::Advance), 100).unwrap(), Yield::End);
}

#[test]
fn standing_opacity_is_saved_before_and_after_it_is_published() {
    use rnscripter::StandingPosition::{Center, Left};

    let program = Program::parse(
        r#"*define
effect 2,10,40
game
*start
ld c,":c;portrait.bmp",0
ld l,":c;portrait.bmp",1
tal c,128,0
click
print 2
click
tal c,0,1
click
ld c,":c;portrait.bmp",1
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().standing_opacity(Center), 255);

    let staged = vm.save_state().unwrap();
    let mut restored = Vm::new(&program);
    restored.restore_state(&staged, 100).unwrap();
    assert_eq!(restored.scene().standing_opacity(Center), 255);
    assert!(matches!(
        restored.run(100, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { .. }
    ));
    assert_eq!(restored.scene().standing_opacity(Center), 128);
    assert_eq!(restored.scene().standing_opacity(Left), 255);
    assert_eq!(restored.run(140, None, 100).unwrap(), Yield::Advance);

    let published = restored.save_state().unwrap();
    vm.restore_state(&published, 200).unwrap();
    assert_eq!(vm.scene().standing_opacity(Center), 128);
    assert_eq!(vm.run(200, Some(Input::Advance), 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().standing_opacity(Center), 0);
    assert_eq!(vm.run(200, Some(Input::Advance), 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().standing_opacity(Center), 255);
}

#[test]
fn number_displays_keep_independent_slots_and_staged_updates_after_load() {
    let program = Program::parse(
        r#"*define
game
*start
prnum 1,7,10,20,16,18,#ff0000
print 1
prnum 1,-1234,10,20,16,18,#00ff00
prnum 3,1254,10,48,16,18,#0000ff
click
print 1
click
prnumclear
print 1
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().number_displays[&1].image, "  7");
    assert!(!vm.scene().number_displays.contains_key(&3));

    let slot = vm.save_state().unwrap();
    let mut resumed = Vm::new(&program);
    resumed.restore_state(&slot, 100).unwrap();
    assert_eq!(resumed.scene().number_displays[&1].image, "  7");
    assert_eq!(
        resumed.run(100, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(resumed.scene().number_displays[&1].image, "-12");
    assert_eq!(resumed.scene().number_displays[&3].image, "125");
    assert_eq!(
        resumed.run(100, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert!(resumed.scene().number_displays.is_empty());
}

#[test]
fn lookback_keeps_its_own_text_color_after_load() {
    let program = Program::parse(
        "*define\nlookbackcolor #16de48\ngame\n*start\ntextcolor #3480cf\n`History@\nend\n",
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.lookback_color(), [255, 255, 0]);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    let save = vm.save_state().unwrap();

    let mut restored = Vm::new(&program);
    restored.restore_state(&save, 100).unwrap();
    assert_eq!(restored.lookback_color(), [0x16, 0xde, 0x48]);
    assert_eq!(restored.scene().dialogue_color(), [0x34, 0x80, 0xcf]);
}
