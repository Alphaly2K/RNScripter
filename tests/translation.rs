// SPDX-License-Identifier: LGPL-2.1-only

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, RwLock};

use rnscripter::{Input, Program, Vm, Yield};

#[test]
fn late_dialogue_translation_preserves_reveal_timing_and_link_ids() {
    let program = Program::parse(
        r#"*start
setwindow 10,20,16,3,16,16,0,2,20,0,0,#ffffff,0,0,319,239
月夜@<5入口>/
gettext $0
textbtnwait %0
end
"#,
    )
    .unwrap();
    let lookup = Arc::new(RwLock::new(BTreeMap::new()));
    let mut vm = Vm::new(&program);
    let cache = lookup.clone();
    vm.set_text_translator(move |source| cache.read().unwrap().get(source).cloned());
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Timer { until_ms: 20 });
    assert_eq!(vm.scene().presentation_text(), "月");

    lookup
        .write()
        .unwrap()
        .extend([("月夜", "Mond🌙nacht".into()), ("入口", "Entrance".into())]);
    vm.refresh_text_translations();
    assert_eq!(vm.scene().presentation_text(), "Mond🌙");
    assert_eq!(vm.scene().visible_text(), "月");
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().presentation_text(), "Mond🌙nacht");
    assert_eq!(
        vm.run(2, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 22 }
    );
    assert_eq!(vm.run(3, Some(Input::Advance), 100).unwrap(), Yield::Button);
    assert_eq!(vm.string(0), "月夜入口");

    let mut links = String::new();
    vm.scene()
        .position_dialogue(|glyph| {
            if let Some(link) = glyph.link {
                assert_eq!(link.id, 5);
                links.push(glyph.character);
            }
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap();
    assert_eq!(links, "Entrance");
    assert_eq!(vm.run(3, Some(Input::Button(5)), 100).unwrap(), Yield::End);
    assert_eq!(vm.number(0), 5);
}

#[test]
fn translated_dialogue_keeps_inline_color_changes() {
    let program = Program::parse(
        r"*start
setwindow 10,20,20,3,16,16,0,2,0,0,0,#ffffff,0,0,319,239
textcolor #ff0000
赤#00ff00青@
end
",
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    vm.set_text_translator(|source| (source == "赤青").then(|| "Red🌙Blue".into()));

    let mut glyphs = Vec::new();
    vm.scene()
        .position_dialogue(|glyph| {
            glyphs.push((glyph.character, glyph.color));
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap();
    assert_eq!(
        glyphs.iter().map(|entry| entry.0).collect::<String>(),
        "Red🌙Blue"
    );
    assert_eq!(
        glyphs[..4].iter().map(|entry| entry.1).collect::<Vec<_>>(),
        [[255, 0, 0]; 4]
    );
    assert_eq!(
        glyphs[4..].iter().map(|entry| entry.1).collect::<Vec<_>>(),
        [[0, 255, 0]; 4]
    );
}

#[test]
fn dialogue_translation_keeps_indentation_and_spaces_around_clickable_links() {
    let program = Program::parse(concat!(
        "*start\n",
        "setwindow 10,20,32,4,16,16,0,2,0,0,0,#ffffff,0,0,639,479\n",
        "`\tIndented text\\\n",
        "案内 <5入口> を選ぶ@/\n",
        "gettextbtnstr $0,5\n",
        "textbtnwait %0\n",
        "end\n",
    ))
    .unwrap();
    let mut vm = Vm::new(&program);
    vm.set_text_translator(|source| {
        let translation = match source {
            "\tIndented text" => "译文",
            "案内 " => "Choose",
            "入口" => "Entrance",
            " を選ぶ" => "to continue",
            _ => return None,
        };
        Some(translation.into())
    });
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(vm.scene().presentation_text(), "\t译文");
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(
        vm.scene().presentation_text(),
        "Choose Entrance to continue"
    );

    vm.refresh_text_translations();
    assert_eq!(
        vm.scene().presentation_text(),
        "Choose Entrance to continue"
    );
    assert_eq!(vm.lookback_pages().nth(1).as_deref(), Some("\t译文"));
    assert_eq!(vm.run(2, Some(Input::Advance), 100).unwrap(), Yield::Button);
    assert_eq!(vm.string(0), "入口");
    assert_eq!(
        vm.run(3, Some(Input::ButtonHit(5)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(vm.number(0), 5);
}

#[test]
fn translated_ruby_keeps_the_original_reading_only_for_untranslated_text() {
    let program = Program::parse(
        r#"*start
setwindow 10,20,20,3,16,16,0,2,0,0,0,#ffffff,0,0,319,239
rubyon 8,8
(漢字/かんじ)@(歌/うた)@
gettext $0
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    vm.set_text_translator(|text| (text == "漢字").then(|| "Letters".into()));
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.scene().presentation_text(), "Letters歌");
    let mut glyphs = String::new();
    vm.scene()
        .position_dialogue(|glyph| {
            glyphs.push(glyph.character);
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap();
    assert_eq!(glyphs, "Letters歌うた");
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    assert_eq!(vm.string(0), "漢字歌");
}

#[test]
fn loading_a_translated_choice_uses_current_host_settings_and_the_original_target() {
    let program = Program::parse(
        r#"*start
説明\
getlog $0,1
selnum %1,"`戻る","","進む"
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    vm.set_text_translator(|text| match text {
        "説明" => Some("Explanation".into()),
        "`戻る" => Some("Back".into()),
        "進む" => Some("Continue".into()),
        _ => None,
    });
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    let dialogue = vm.save_state().unwrap();
    assert_eq!(vm.scene().presentation_text(), "Explanation");
    assert_eq!(
        vm.run(0, Some(Input::Advance), 100).unwrap(),
        Yield::Choice(&["Back".into(), "Continue".into()])
    );
    let choice = vm.save_state().unwrap();
    let mut restored = Vm::new(&program);
    restored.set_text_translator(|text| match text {
        "説明" => Some("说明".into()),
        "進む" => Some("继续".into()),
        _ => None,
    });
    restored.restore_state(&dialogue, 2).unwrap();
    assert_eq!(restored.scene().presentation_text(), "说明");
    restored.restore_state(&choice, 2).unwrap();
    assert_eq!(restored.lookback_pages().next().as_deref(), Some("说明"));
    assert_eq!(restored.string(0), "説明");
    assert_eq!(
        restored.run(2, None, 100).unwrap(),
        Yield::Choice(&["戻る".into(), "继续".into()])
    );
    assert_eq!(
        restored.run(2, Some(Input::Choose(1)), 100).unwrap(),
        Yield::End
    );
    assert_eq!(restored.number(1), 2);
}

#[test]
fn pending_choices_get_translation_before_history_fills_the_request_budget() {
    let program =
        Program::parse("*start\n前のページ\\\nselnum %0,\"戻る\",\"進む\"\nend\n").unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert!(matches!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Choice(_)
    ));

    let remaining = Mutex::new(2usize);
    vm.set_text_translator(move |source| {
        let mut remaining = remaining.lock().unwrap();
        *remaining = remaining.checked_sub(1)?;
        let translation = match source {
            "戻る" => "Back",
            "進む" => "Continue",
            "前のページ" => "Previous page",
            _ => unreachable!(),
        };
        Some(translation.into())
    });
    assert_eq!(
        vm.run(2, None, 100).unwrap(),
        Yield::Choice(&["Back".into(), "Continue".into()])
    );
}

#[test]
fn enabling_translation_after_a_save_updates_current_and_previous_dialogue() {
    let program =
        Program::parse("*start\n前のページ\\\n<7現在のページ>@/\ntextbtnwait %0\nend\n").unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );
    let save = vm.save_state().unwrap();

    let body_start = save.iter().position(|&byte| byte == b'{').unwrap();
    let mut body: serde_json::Value = serde_json::from_slice(&save[body_start..]).unwrap();
    body["scene"]
        .as_object_mut()
        .unwrap()
        .remove("translation_spans");
    body["dialogue_log"]["pages"][0]
        .as_object_mut()
        .unwrap()
        .remove("translations");
    let mut legacy_save = save[..body_start].to_vec();
    serde_json::to_writer(&mut legacy_save, &body).unwrap();

    for data in [&save, &legacy_save] {
        let mut restored = Vm::new(&program);
        restored.restore_state(data, 100).unwrap();
        restored.set_text_translator(|source| match source {
            "前のページ" => Some("Previous page".into()),
            "現在のページ" => Some("Current page".into()),
            _ => None,
        });
        assert_eq!(restored.scene().presentation_text(), "Current page");
        assert_eq!(
            restored.lookback_pages().nth(1).as_deref(),
            Some("Previous page")
        );
        assert_eq!(
            restored.run(101, Some(Input::Advance), 100).unwrap(),
            Yield::Button
        );
        assert_eq!(
            restored.run(102, Some(Input::Button(7)), 100).unwrap(),
            Yield::End
        );
        assert_eq!(restored.number(0), 7);
    }
}

#[test]
fn indent_only_changes_future_automatic_wraps_even_after_restoring_translated_text() {
    let program = Program::parse(
        r#"*start
setwindow 10,20,3,6,16,16,0,2,0,0,0,#ffffff,0,0,319,239
indent 1
甲乙丙丁戊
己@/
indent 0
庚辛壬癸@/
getcursorpos %0,%1
end
"#,
    )
    .unwrap();
    let lookup = |source: &str| (source == "甲乙丙丁戊").then(|| "ABCDEFGH".to_owned());
    let mut vm = Vm::new(&program);
    vm.set_text_translator(lookup);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Advance
    );

    let mut restored = Vm::new(&program);
    restored.set_text_translator(lookup);
    restored
        .restore_state(&vm.save_state_at(1).unwrap(), 100)
        .unwrap();
    let mut positions = BTreeMap::new();
    restored
        .scene()
        .position_dialogue(|glyph| {
            positions.insert(glyph.character, glyph.origin);
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap();
    assert_eq!(positions[&'A'], [10, 20]);
    assert_eq!(positions[&'G'], [26, 38]);
    assert_eq!(positions[&'己'], [10, 56]);
    assert_eq!(positions[&'壬'], [10, 74]);
    assert_eq!(
        restored.run(101, Some(Input::Advance), 100).unwrap(),
        Yield::End
    );
    assert_eq!([restored.number(0), restored.number(1)], [42, 74]);
}
