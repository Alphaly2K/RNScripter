// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{AudioEvent, Input, Program, Vm, Yield};

#[test]
fn mp3_replacement_waits_for_fade_out_and_then_fades_in() {
    let program = Program::parse(
        r#"*start
bgm "first.mp3"
click
mp3fadeout 40
mp3fadein 60
bgm "second.mp3"
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        vm.take_audio(),
        [AudioEvent::Bgm {
            path: "first.mp3".into(),
            repeat: true,
        }]
    );
    assert_eq!(
        vm.run(1, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 41 }
    );
    assert_eq!(
        vm.take_audio(),
        [AudioEvent::BgmFadeOut { duration_ms: 40 }]
    );

    let saved = vm.save_state_at(11).unwrap();
    vm.restore_state(&saved, 100).unwrap();
    assert_eq!(vm.take_audio(), [AudioEvent::StopAll]);
    assert_eq!(
        vm.run(129, Some(Input::Advance), 100).unwrap(),
        Yield::Timer { until_ms: 130 }
    );
    assert_eq!(
        vm.run(130, None, 100).unwrap(),
        Yield::Timer { until_ms: 190 }
    );
    assert_eq!(
        vm.take_audio(),
        [
            AudioEvent::BgmFadeIn { duration_ms: 60 },
            AudioEvent::Bgm {
                path: "second.mp3".into(),
                repeat: true,
            },
        ]
    );
    assert_eq!(vm.run(190, None, 100).unwrap(), Yield::Advance);
}

#[test]
fn ogg_fades_continue_without_blocking_script() {
    let program = Program::parse(
        r#"*start
mp3fadein 50
bgm "theme.OGG"
mp3fadeout 50
bgmstop
click
end
"#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
    assert_eq!(
        vm.take_audio(),
        [
            AudioEvent::BgmFadeIn { duration_ms: 50 },
            AudioEvent::Bgm {
                path: "theme.OGG".into(),
                repeat: true,
            },
            AudioEvent::BgmFadeOut { duration_ms: 50 },
        ]
    );
}
