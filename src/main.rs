// SPDX-License-Identifier: LGPL-2.1-only

use std::error::Error;
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Instant;

use rnscripter::{Input, Program, ScriptEncoding, ScriptFormat, Vm, Yield};

fn main() -> Result<(), Box<dyn Error>> {
    let mut encoding = ScriptEncoding::Utf8;
    let mut trace = false;
    let mut path = None;
    for arg in std::env::args_os().skip(1) {
        match arg.to_str() {
            Some("--shift-jis") => encoding = ScriptEncoding::ShiftJis,
            Some("--trace") => trace = true,
            Some("--help" | "-h") => {
                println!("Usage: rnscripter [--shift-jis] [--trace] SCRIPT");
                return Ok(());
            }
            Some(other) if other.starts_with('-') => {
                return Err(format!("unknown option {other}").into());
            }
            _ if path.is_none() => path = Some(PathBuf::from(arg)),
            _ => return Err("only one script path can be specified".into()),
        }
    }
    let path = path.ok_or("Usage: rnscripter [--shift-jis] [--trace] SCRIPT")?;
    let format = if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("nscript.dat"))
    {
        ScriptFormat::NscriptDat
    } else {
        ScriptFormat::Plain
    };
    let program = Program::from_bytes(&std::fs::read(path)?, format, encoding)?;
    let mut vm = Vm::new(&program);
    let start = Instant::now();
    let mut input = None;
    loop {
        let now = start.elapsed().as_millis() as u64;
        let state = vm.run(now, input.take(), 10_000)?;
        if matches!(state, Yield::Budget) {
            continue;
        }
        let state = match state {
            Yield::Choice(options) => Some(options.to_vec()),
            Yield::Advance => None,
            Yield::Timer { until_ms } => {
                std::thread::sleep(std::time::Duration::from_millis(
                    until_ms.saturating_sub(now),
                ));
                continue;
            }
            Yield::End => break,
            Yield::Budget => unreachable!(),
        };
        if trace {
            for event in vm.take_audio() {
                println!("audio {event:?}");
            }
            let scene = vm.scene();
            println!("background {:?}", scene.background);
            for (position, path) in &scene.standing {
                println!("standing {position:?} {path:?}");
            }
            for (slot, sprite) in scene
                .sprites
                .iter()
                .rev()
                .filter(|(_, sprite)| sprite.visible)
            {
                println!("sprite {slot} {sprite:?}");
            }
        } else {
            vm.take_audio();
        }
        let text = vm.scene().text.trim_end();
        if !text.is_empty() {
            println!("{text}");
        }
        input = if let Some(options) = state {
            for (index, option) in options.iter().enumerate() {
                println!("{}. {option}", index + 1);
            }
            loop {
                let Some(line) = prompt("Choice: ")? else {
                    return Ok(());
                };
                if let Some(index) = line
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (1..=options.len()).contains(n))
                {
                    break Some(Input::Choose(index - 1));
                }
            }
        } else {
            let Some(_) = prompt("[Enter] ")? else {
                return Ok(());
            };
            Some(Input::Advance)
        };
    }
    Ok(())
}

fn prompt(message: &str) -> io::Result<Option<String>> {
    print!("{message}");
    io::stdout().flush()?;
    let mut response = String::new();
    let count = io::stdin().read_line(&mut response)?;
    Ok((count > 0).then_some(response))
}
