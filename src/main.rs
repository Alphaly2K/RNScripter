// SPDX-License-Identifier: LGPL-2.1-only

use std::cell::OnceCell;
use std::error::Error;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use rnscripter::{ButtonKey, Input, Program, ScriptEncoding, SystemRequest, Vm, Yield};

#[cfg(feature = "desktop-io")]
use rnscripter::host_io as host_assets;
#[cfg(not(feature = "desktop-io"))]
mod host_assets;
mod host_script;
mod host_translation;

const USAGE: &str = "Usage: rnscripter [--shift-jis|--utf8|--latin1] [--trace] [--translation-patch PATH] SCRIPT_OR_GAME_DIRECTORY";

fn main() -> Result<(), Box<dyn Error>> {
    let mut encoding = None;
    let mut trace = false;
    let mut path = None;
    let mut translation_patch = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--shift-jis") => encoding = Some(ScriptEncoding::ShiftJis),
            Some("--utf8") => encoding = Some(ScriptEncoding::Utf8),
            Some("--latin1") => encoding = Some(ScriptEncoding::Latin1),
            Some("--trace") => trace = true,
            Some("--translation-patch") => {
                translation_patch = Some(PathBuf::from(
                    args.next().ok_or("--translation-patch requires a path")?,
                ));
            }
            Some("--help" | "-h") => {
                println!("{USAGE}");
                return Ok(());
            }
            Some(other) if other.starts_with('-') => {
                return Err(format!("unknown option {other}").into());
            }
            _ if path.is_none() => path = Some(PathBuf::from(arg)),
            _ => return Err("only one script path can be specified".into()),
        }
    }
    let path = path.ok_or(USAGE)?;
    let (format, script) = host_script::read_script(&path)?;
    let program = match encoding {
        Some(encoding) => Program::from_bytes(&script, format, encoding),
        None => Program::from_bytes_auto(&script, format),
    }?;
    let mut vm = Vm::with_seed(&program, RandomState::new().hash_one(()));
    let (width, height) = program.screen_size();
    let mut screenshot = host_assets::Screenshot::new(width, height);
    if let Some(path) = translation_patch {
        let patch = host_translation::read_patch(&path)?;
        vm.set_text_translator(move |source| patch.get(source).cloned());
    }
    let root = if path.is_dir() {
        path.as_path()
    } else {
        path.parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
    };
    let assets = OnceCell::new();
    let console = Console::new();
    let start = Instant::now();
    let mut input = None;
    loop {
        let now = start.elapsed().as_millis() as u64;
        vm.set_voice_playing(false);
        let state = vm.run(now, input.take(), 10_000)?;
        if matches!(state, Yield::Budget) {
            continue;
        }
        let state = match state {
            Yield::Choice(options) => Some(options.to_vec()),
            Yield::Advance => None,
            Yield::Button => {
                show_scene(&mut vm, trace);
                let timeout = vm.button_wait_deadline().map(|deadline| {
                    let now = start.elapsed().as_millis() as u64;
                    Duration::from_millis(deadline.saturating_sub(now))
                });
                let line = match console.prompt(
                    "Button ID (0 for outside, -1 for cancel, up/down for wheel): ",
                    timeout,
                ) {
                    Ok(Some(line)) => line,
                    Ok(None) => return Ok(()),
                    Err(error) if error.kind() == io::ErrorKind::TimedOut => continue,
                    Err(error) => return Err(error.into()),
                };
                input = match line.trim() {
                    "" if vm.is_bexec_wait() => Some(Input::ButtonKey(ButtonKey::Enter)),
                    "middle" if vm.is_bexec_wait() => Some(Input::MiddleClick),
                    "" if vm.is_text_button_wait() => Some(Input::Advance),
                    "up" => Some(Input::Wheel { up: true }),
                    "down" => Some(Input::Wheel { up: false }),
                    id => id.parse().ok().map(Input::Button),
                };
                continue;
            }
            request @ (Yield::FileExists(_)
            | Yield::ImageAccess(_)
            | Yield::ReadCsv(_)
            | Yield::WriteCsv { .. }) => {
                let request =
                    host_assets::AssetRequest::from_yield(request).expect("asset request");
                let assets = assets.get_or_init(|| host_assets::Assets::open(root));
                let assets = assets.as_ref().map_err(ToString::to_string)?;
                assets.sync_archives(vm.nsa_directory(), vm.sar_paths())?;
                input = assets.complete(request, &mut vm)?;
                continue;
            }
            Yield::CaptureScreenshot { width, height } => {
                screenshot.capture([width, height], [1, 1], &[0, 0, 0, 255])?;
                input = Some(Input::Advance);
                continue;
            }
            Yield::SaveScreenshot(path) => {
                let assets = assets.get_or_init(|| host_assets::Assets::open(root));
                let assets = assets.as_ref().map_err(ToString::to_string)?;
                if let Err(error) = screenshot.save(assets, path) {
                    eprintln!("Could not save screenshot {path:?}: {error}");
                }
                input = Some(Input::Advance);
                continue;
            }
            Yield::DeleteScreenshot => {
                screenshot.clear();
                input = Some(Input::Advance);
                continue;
            }
            Yield::SaveSlot { .. } => {
                return Err("scripted save slots require the desktop host".into());
            }
            Yield::CheckKey(_) => {
                input = Some(Input::KeyPressed(false));
                continue;
            }
            Yield::LocalClock => {
                #[cfg(feature = "desktop-io")]
                {
                    input = Some(host_assets::local_time());
                    continue;
                }
                #[cfg(not(feature = "desktop-io"))]
                return Err("local clock support requires the desktop-io feature".into());
            }
            Yield::SaveSlotTime(_) => {
                input = Some(Input::SaveSlotTime(None));
                continue;
            }
            Yield::SaveSlotCaption(_) => {
                vm.provide_save_caption(None);
                continue;
            }
            Yield::SaveSlotExists(_) => {
                input = Some(Input::SaveSlotExists(false));
                continue;
            }
            Yield::MovePointer(position) => {
                vm.set_pointer_position(position);
                input = Some(Input::Advance);
                continue;
            }
            Yield::SpriteSize(_) => return Err("sprite size requires the desktop host".into()),
            Yield::Message { title, text } => {
                println!("{title}\n{text}");
                let Some(_) = console.prompt("[Enter] ", None)? else {
                    return Ok(());
                };
                input = Some(Input::Advance);
                continue;
            }
            Yield::Confirm {
                title,
                text,
                yes_no,
            } => {
                println!("{title}\n{text}");
                let prompt = if yes_no { "[y/N] " } else { "[OK/Cancel] " };
                let Some(answer) = console.prompt(prompt, None)? else {
                    return Ok(());
                };
                let answer = answer.trim().to_ascii_lowercase();
                let accepted = if yes_no {
                    matches!(answer.as_str(), "y" | "yes")
                } else {
                    answer == "ok"
                };
                input = Some(Input::Confirm(accepted));
                continue;
            }
            Yield::System(SystemRequest::Load) => {
                let Some(line) = console.prompt("Save file path (Enter to cancel): ", None)? else {
                    return Ok(());
                };
                let path = line.trim();
                if path.is_empty() {
                    input = Some(Input::Advance);
                } else {
                    let restored = std::fs::read(path)
                        .map_err(|error| -> Box<dyn Error> { Box::new(error) })
                        .and_then(|data| {
                            vm.load_game_at(&data, start.elapsed().as_millis() as u64)
                                .map_err(|error| error.into())
                        });
                    if let Err(error) = restored {
                        eprintln!("Could not load save: {error}");
                    }
                }
                continue;
            }
            Yield::System(SystemRequest::Reset) => {
                vm.reset_game()?;
                continue;
            }
            Yield::System(SystemRequest::AutoMode) => {
                vm.set_auto_mode(true, now);
                input = Some(Input::Advance);
                continue;
            }
            Yield::System(SystemRequest::Fullscreen(enabled)) => {
                vm.set_fullscreen(enabled);
                input = Some(Input::Advance);
                continue;
            }
            Yield::System(SystemRequest::End) => break,
            Yield::System(_) => {
                input = Some(Input::Advance);
                continue;
            }
            Yield::Timer { until_ms } => {
                std::thread::sleep(std::time::Duration::from_millis(
                    until_ms.saturating_sub(now),
                ));
                continue;
            }
            Yield::End => break,
            Yield::Budget => unreachable!(),
        };
        show_scene(&mut vm, trace);
        input = if let Some(options) = state {
            for (index, option) in options.iter().enumerate() {
                println!("{}. {option}", index + 1);
            }
            loop {
                let Some(line) = console.prompt("Choice: ", None)? else {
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
            let timeout = vm.input_wait_deadline().map(|deadline| {
                let now = start.elapsed().as_millis() as u64;
                Duration::from_millis(deadline.saturating_sub(now))
            });
            let right_click = vm.waiting_for_right_click();
            let prompt = if right_click {
                "[Enter], or r to right-click: "
            } else {
                "[Enter] "
            };
            match console.prompt(prompt, timeout) {
                Ok(Some(line)) if right_click && line.trim().eq_ignore_ascii_case("r") => {
                    Some(Input::RightClick)
                }
                Ok(Some(_)) => Some(Input::Advance),
                Ok(None) => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::TimedOut => None,
                Err(error) => return Err(error.into()),
            }
        };
    }
    Ok(())
}

fn show_scene(vm: &mut Vm<'_>, trace: bool) {
    if trace {
        for event in vm.take_audio() {
            println!("audio {event:?}");
        }
        let scene = vm.scene();
        println!("background {:?}", scene.background);
        for (position, path) in scene.standing_back_to_front() {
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
    if vm.scene().dialogue_text_hidden() {
        return;
    }
    let presentation = vm.scene().presentation_text();
    let text = presentation.trim_end();
    if !text.is_empty() {
        println!("{text}");
    }
}

struct Console {
    lines: Receiver<io::Result<String>>,
}

impl Console {
    fn new() -> Self {
        let (send, lines) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            for line in io::stdin().lines() {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Self { lines }
    }

    fn prompt(&self, message: &str, timeout: Option<Duration>) -> io::Result<Option<String>> {
        print!("{message}");
        io::stdout().flush()?;
        let waiting_since = Instant::now();
        let result = match timeout {
            Some(timeout) => self.lines.recv_timeout(timeout),
            None => self
                .lines
                .recv()
                .map_err(|_| RecvTimeoutError::Disconnected),
        };
        match result {
            Ok(line) => line.map(Some),
            Err(RecvTimeoutError::Disconnected) => match timeout {
                Some(timeout) => {
                    std::thread::sleep(timeout.saturating_sub(waiting_since.elapsed()));
                    Err(io::ErrorKind::TimedOut.into())
                }
                None => Ok(None),
            },
            Err(RecvTimeoutError::Timeout) => Err(io::ErrorKind::TimedOut.into()),
        }
    }
}
