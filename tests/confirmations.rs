// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{Input, Program, Vm, Yield};

#[test]
fn script_confirmations_wait_for_an_answer_and_restore_the_destination() {
    let program = Program::parse(
        r#"*define
        dim ?0[1]
        game
        *start
        mov %1,9
        yesnobox %1,"Resume reading?","Continue"
        okcancelbox ?0[1],"Select Cancel to stay here.","Choice"
        mov %2,?0[1]
        click
        end
        "#,
    )
    .unwrap();
    let mut vm = Vm::new(&program);
    let resume = Yield::Confirm {
        title: "Continue",
        text: "Resume reading?",
        yes_no: true,
    };
    assert_eq!(vm.run(0, None, 50).unwrap(), resume);
    assert_eq!(vm.run(100, Some(Input::Advance), 50).unwrap(), resume);
    assert_eq!(vm.number(1), 9);
    let choice = Yield::Confirm {
        title: "Choice",
        text: "Select Cancel to stay here.",
        yes_no: false,
    };
    assert_eq!(
        vm.run(100, Some(Input::Confirm(false)), 50).unwrap(),
        choice
    );
    assert_eq!(vm.number(1), 0);
    let mut reopened = Vm::new(&program);
    reopened
        .restore_state(&vm.save_state().unwrap(), 0)
        .unwrap();
    assert_eq!(reopened.run(0, None, 50).unwrap(), choice);
    assert_eq!(
        reopened.run(0, Some(Input::Confirm(true)), 50).unwrap(),
        Yield::Advance
    );
    assert_eq!(reopened.number(2), 1);
}
