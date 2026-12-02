// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::host_io as assets;
mod audio;
mod draw;
#[path = "../host_script.rs"]
mod host_script;
#[path = "../host_translation.rs"]
mod host_translation;
mod menu;
mod saves;
mod transition;

use std::collections::HashSet;
use std::env;
use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;
use std::time::Instant;

use rnscripter::{
    AudioEvent, ButtonKey, Input, MenuSound, Program, ScriptEncoding, SystemRequest, TextSpeed, Vm,
    Yield,
};
use sdl2::event::Event;
use sdl2::keyboard::{KeyboardState, Keycode, Scancode};
use sdl2::messagebox::{MessageBoxFlag, show_simple_message_box};
use sdl2::mouse::{MouseButton, MouseWheelDirection};
use sdl2::pixels::Color;
use sdl2::render::BlendMode;
use sdl2::video::FullscreenType;

use assets::{Assets, HostResult};
use audio::Playback;
use draw::{ButtonHit, ChoiceLayout, Draw};
use menu::{Action, Confirmation, Menu};
use rnscripter::host_io::local_time;
use transition::Transitions;

const SKIP_INTERVAL_MS: u64 = 60;

struct Options {
    root: PathBuf,
    font: Option<PathBuf>,
    encoding: Option<ScriptEncoding>,
    software: bool,
    mute: bool,
    strict_script: bool,
    save_dir: Option<PathBuf>,
    translation_patch: Option<PathBuf>,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("rnscripter-play: {error}");
        std::process::exit(1);
    }
}

fn run() -> HostResult<()> {
    let Some(options) = options()? else {
        return Ok(());
    };
    let assets = Assets::open(&options.root)?;
    let (format, script) = host_script::read_script(&options.root)?;
    let program = match options.encoding {
        Some(encoding) => Program::from_bytes(&script, format, encoding),
        None => Program::from_bytes_auto(&script, format),
    }?;
    let mut vm = Vm::with_seed(&program, RandomState::new().hash_one(()));
    vm.set_allow_unknown_commands(!options.strict_script);
    if let Some(path) = &options.translation_patch {
        let patch = host_translation::read_patch(path)?;
        vm.set_text_translator(move |source| patch.get(source).cloned());
    }
    let (width, height) = program.screen_size();
    let size = (width, height);
    let mut screenshot = assets::Screenshot::new(width, height);
    let sdl = sdl2::init()?;
    let video = sdl.video()?;
    let window = video
        .window("RNScripter", width, height)
        .position_centered()
        .resizable()
        .build()?;
    let mut canvas = if options.software {
        window.into_canvas().software().build()?
    } else {
        window.into_canvas().build()?
    };
    canvas.set_logical_size(width, height)?;
    canvas.set_blend_mode(BlendMode::Blend);
    let creator = canvas.texture_creator();
    let mut transitions = Transitions::new(&creator, size)?;
    let mut draw = Draw::new(&creator, &assets, options.font.as_deref(), size)?;
    let mut events = sdl.event_pump()?;
    let mut saves = saves::open(&options.root, options.save_dir, &vm)?;
    if let Err(error) = saves.restore_globals(&mut vm) {
        eprintln!("Could not load global variables: {error}");
    }
    if let Err(error) = saves.restore_label_log(&mut vm) {
        eprintln!("Could not load the label log: {error}");
    }
    if let Err(error) = saves.restore_file_log(&mut vm) {
        eprintln!("Could not load the file log: {error}");
    }
    let mut menu: Option<Menu> = None;
    let mut menu_sound = None;
    let mut wave_volume = 100u8;
    let mut font_families = None;
    let mut hide_text = false;
    let mut skipping = false;
    let mut advance_at = 0;
    let clock = Instant::now();
    let mut input = None;
    let mut current = State::Budget;
    let mut selected = 0;
    let mut highlighted_choice = Some(0);
    let mut pointer = None;
    let mut hovered_at = None;
    let mut hover = None;
    let mut last_pointer_position = [0, 0];
    let mut wait_presses = HashSet::new();
    let mut dirty = true;
    let mut set_title = false;
    let mut playback = if options.mute {
        None
    } else {
        match Playback::new(&sdl) {
            Ok(playback) => Some(playback),
            Err(error) => {
                eprintln!("Audio device unavailable: {error}");
                None
            }
        }
    };

    loop {
        let now = clock.elapsed().as_millis() as u64;
        let mut action = None;
        let mut asset_request = None;
        let mut sprite_to_measure = None;
        let mut capture_screenshot = None;
        if skipping
            && menu.is_none()
            && (matches!(current, State::Advance) || vm.is_text_button_wait() || vm.is_bexec_wait())
            && now >= advance_at
            && !hide_text
        {
            input = Some(Input::AdvanceSilently);
        }
        if skipping && menu.is_none() && !hide_text && vm.is_revealing_text() {
            input = Some(Input::AdvanceSilently);
        }
        vm.set_voice_playing(playback.as_mut().is_some_and(Playback::voice_playing));
        vm.set_bgm_playing(playback.as_mut().is_some_and(Playback::bgm_playing));
        let input_deadline = vm.input_wait_deadline();
        if menu.is_none()
            && !hide_text
            && (input.is_some() || current.ready(now) || input_deadline.is_some_and(|at| now >= at))
        {
            let previous_timer = if let State::Timer(until) = current {
                Some(until)
            } else {
                None
            };
            wait_presses.clear();
            hovered_at = None;
            vm.set_pointer_position(last_pointer_position);
            vm.set_fast_forwarding(skipping);
            vm.set_fullscreen(canvas.window().fullscreen_state() != FullscreenType::Off);
            let state = match vm.run(now, input.take(), 8192) {
                Ok(state) => state,
                Err(error) => {
                    log_script_warnings(&mut vm);
                    return Err(error.into());
                }
            };
            current = match state {
                Yield::End => State::End,
                Yield::Advance => State::Advance,
                Yield::Button => State::Button,
                Yield::Timer { until_ms } => State::Timer(until_ms),
                Yield::Budget => State::Budget,
                request @ (Yield::FileExists(_)
                | Yield::ImageAccess(_)
                | Yield::ReadCsv(_)
                | Yield::WriteCsv { .. }) => {
                    asset_request = assets::AssetRequest::from_yield(request);
                    State::Budget
                }
                Yield::CaptureScreenshot { width, height } => {
                    capture_screenshot = Some([width, height]);
                    State::Budget
                }
                Yield::SaveScreenshot(path) => {
                    if let Err(error) = screenshot.save(&assets, path) {
                        eprintln!("Could not save screenshot {path:?}: {error}");
                    }
                    input = Some(Input::Advance);
                    State::Budget
                }
                Yield::DeleteScreenshot => {
                    screenshot.clear();
                    input = Some(Input::Advance);
                    State::Budget
                }
                Yield::SaveSlot { slot, write } => {
                    let slot = usize::from(slot);
                    action = Some(if write {
                        Action::ScriptSave(slot)
                    } else {
                        Action::ScriptLoad(slot)
                    });
                    State::System
                }
                Yield::CheckKey(name) => {
                    events.pump_events();
                    input = Some(Input::KeyPressed(
                        canvas.window().has_input_focus()
                            && key_pressed(&events.keyboard_state(), name),
                    ));
                    State::Budget
                }
                Yield::LocalClock => {
                    input = Some(local_time());
                    State::Budget
                }
                Yield::SaveSlotTime(slot) => {
                    input = Some(Input::SaveSlotTime(saves.slot_time(usize::from(slot))));
                    State::Budget
                }
                Yield::SaveSlotCaption(slot) => {
                    let caption = saves
                        .load_slot(usize::from(slot))
                        .ok()
                        .and_then(|data| vm.saved_caption(&data).ok().flatten());
                    vm.provide_save_caption(caption);
                    State::Budget
                }
                Yield::SaveSlotExists(slot) => {
                    input = Some(Input::SaveSlotExists(saves.has_slot(usize::from(slot))));
                    State::Budget
                }
                Yield::MovePointer([x, y]) => {
                    let (mut window_x, mut window_y) = (0, 0);
                    // SDL reads the live renderer and writes to the two local integers.
                    unsafe {
                        sdl2::sys::SDL_RenderLogicalToWindow(
                            canvas.raw(),
                            x as f32,
                            y as f32,
                            &mut window_x,
                            &mut window_y,
                        );
                    }
                    sdl.mouse()
                        .warp_mouse_in_window(canvas.window(), window_x, window_y);
                    last_pointer_position = [x, y];
                    pointer = Some((x, y));
                    input = Some(Input::Advance);
                    State::Budget
                }
                Yield::SpriteSize(sprite) => {
                    sprite_to_measure = Some(sprite.clone());
                    State::Budget
                }
                Yield::Message { title, text } => {
                    if let Err(error) = show_simple_message_box(
                        MessageBoxFlag::INFORMATION,
                        title,
                        text,
                        canvas.window(),
                    ) {
                        eprintln!("{error}");
                    }
                    input = Some(Input::Advance);
                    State::System
                }
                Yield::Confirm {
                    title,
                    text,
                    yes_no,
                } => {
                    menu = Some(Menu::script_confirmation(title, text, yes_no));
                    State::System
                }
                Yield::System(request) => {
                    action = Some(Action::System(request));
                    State::System
                }
                Yield::Choice(options) => {
                    selected = 0;
                    highlighted_choice = Some(0);
                    State::Choice(options.to_vec())
                }
            };
            log_script_warnings(&mut vm);
            if assets.sync_archives(vm.nsa_directory(), vm.sar_paths())? {
                draw.clear_asset_cache();
            }
            if let Some(request) = asset_request {
                input = assets.complete(request, &mut vm)?;
            }
            if let Some(sprite) = sprite_to_measure {
                input = Some(Input::SpriteSize(draw.sprite_size(vm.scene(), &sprite)?));
            }
            if let Some(dimensions) = capture_screenshot {
                let rgba = transitions.screenshot(&mut canvas, |target| {
                    draw.scene(target, vm.scene(), hide_text, now)
                })?;
                screenshot.capture(dimensions, [width, height], &rgba)?;
                input = Some(Input::Advance);
            }
            if vm.take_stop_skip_request() {
                skipping = false;
            }
            if skipping {
                advance_at = now.saturating_add(SKIP_INTERVAL_MS);
            }
            let scene = vm.scene();
            if let State::Timer(until) = current
                && (scene.effect.is_some() || scene.shake.is_some())
            {
                if previous_timer != Some(until) {
                    if let Some(effect) = &scene.effect {
                        transitions.start(&mut canvas, effect, until, &assets)?;
                    }
                    if let Some(shake) = scene.shake {
                        transitions.start_shake(shake, until);
                    }
                }
            } else {
                transitions.finish();
            }
            if let Err(error) = saves.persist_globals(&vm) {
                eprintln!("Could not store global variables: {error}");
            }
            if let Err(error) = saves.persist_label_log(&vm) {
                eprintln!("Could not store the label log: {error}");
            }
            if let Err(error) = saves.persist_file_log(&vm) {
                eprintln!("Could not store the file log: {error}");
            }
            if matches!(current, State::End) {
                return Ok(());
            }
            if !set_title && let Some(title) = vm.title() {
                canvas.window_mut().set_title(title)?;
                set_title = true;
            }
            dirty = true;
        }

        if let Some(playback) = &mut playback
            && let Err(error) = playback.tick()
        {
            eprintln!("{error}");
        }
        dirty |= vm.update_animations(now);
        dirty |= draw.next_layer_update().is_some_and(|until| now >= until);
        let hover_position = match (&current, pointer) {
            (State::Button, Some(position)) if menu.is_none() => Some(position),
            _ => None,
        };
        if let Some((x, y)) = hover_position {
            if hover_position != hovered_at || !vm.scene().transparent_button_hits {
                hover = draw.hit_button(vm.scene(), x, y)?;
            }
        } else {
            hover = None;
        }
        hovered_at = hover_position;
        dirty |= vm.set_button_hover(hover.map(ButtonHit::id));
        for event in vm.take_audio().into_iter().chain(menu_sound.take()) {
            if let Some(playback) = &mut playback
                && let Err(error) = playback.handle(event, &assets)
            {
                eprintln!("{error}");
            }
        }
        let scene = vm.scene();
        let choices = match &current {
            State::Choice(options) => Some(ChoiceLayout::new(scene, size, options.len())),
            _ => None,
        };
        let menu_layout = menu.as_ref().map(|menu| {
            ChoiceLayout::menu(
                size,
                menu.labels.len(),
                menu.body.is_some(),
                vm.menu_window_style(),
            )
        });
        if (dirty || transitions.is_active()) && !matches!(input, Some(Input::ImageAccessed(_))) {
            transitions.render(&mut canvas, now, dirty, |canvas| {
                draw.scene(canvas, scene, hide_text, now)?;
                if let (State::Choice(options), Some(layout)) = (&current, &choices) {
                    draw.choices(
                        canvas,
                        layout,
                        options,
                        highlighted_choice.unwrap_or(usize::MAX),
                        |index| scene.choice_color(highlighted_choice == Some(index)),
                    )?;
                }
                let atlas_hover = match hover {
                    Some(ButtonHit::Atlas(button)) => Some(button),
                    _ => None,
                };
                if let Some(button) = atlas_hover.or(scene.selected_button) {
                    draw.button(canvas, scene, button)?;
                }
                Ok(())
            })?;
            if let (Some(menu), Some(layout)) = (&menu, &menu_layout) {
                canvas.set_draw_color(Color::RGBA(0, 0, 0, 168));
                canvas.fill_rect(None)?;
                if let Some(body) = &menu.body {
                    draw.menu_body(&mut canvas, body, menu.body_color)?;
                }
                let colors = vm.menu_select_colors().filter(|_| menu.is_system());
                draw.choices(&mut canvas, layout, &menu.labels, menu.selected, |index| {
                    colors.map_or([255; 3], |colors| menu.label_color(colors, index))
                })?;
            }
            canvas.present();
            dirty = false;
        }

        let delay = match current {
            State::Budget if !hide_text => 0,
            State::Timer(until) if !hide_text => until.saturating_sub(now).min(16) as u32,
            _ => 32,
        };
        let until_animation = vm
            .next_animation_update()
            .into_iter()
            .chain(draw.next_layer_update())
            .min()
            .map_or(u64::MAX, |next| next.saturating_sub(now).max(1));
        let until_input = vm
            .input_wait_deadline()
            .filter(|_| menu.is_none() && !hide_text)
            .map_or(u64::MAX, |at| at.saturating_sub(now));
        let delay = u64::from(delay).min(until_animation).min(until_input) as u32;
        let initial = if delay == 0 || action.is_some() || input.is_some() {
            events.poll_event()
        } else {
            events.wait_event_timeout(delay)
        };
        let mut menu_cue = None;
        for event in initial.into_iter().chain(events.poll_iter()) {
            if matches!(event, Event::Quit { .. }) {
                return Ok(());
            }
            if let Event::MouseMotion { x, y, .. }
            | Event::MouseButtonDown { x, y, .. }
            | Event::MouseButtonUp { x, y, .. } = event
            {
                last_pointer_position = [x, y];
            }
            if menu.is_some()
                || matches!(
                    event,
                    Event::Window {
                        win_event: sdl2::event::WindowEvent::FocusLost,
                        ..
                    }
                )
            {
                wait_presses.clear();
                dirty |= vm.set_button_pressed(None);
            }
            if let Some(open) = &mut menu {
                match event {
                    Event::Window { .. } => dirty = true,
                    Event::MouseMotion { x, y, .. } => {
                        if let Some(index) =
                            menu_layout.as_ref().and_then(|layout| layout.hit(x, y))
                            && index != open.selected
                        {
                            open.selected = index;
                            if open.is_system() {
                                menu_cue = Some(MenuSound::Hover);
                            }
                            dirty = true;
                        }
                    }
                    Event::MouseButtonDown {
                        mouse_btn: MouseButton::Left,
                        x,
                        y,
                        ..
                    } => {
                        action = menu_layout
                            .as_ref()
                            .and_then(|layout| layout.hit(x, y))
                            .and_then(|index| open.action(index));
                    }
                    Event::MouseButtonDown {
                        mouse_btn: MouseButton::Right,
                        ..
                    }
                    | Event::KeyDown {
                        keycode: Some(Keycode::Escape),
                        repeat: false,
                        ..
                    } => {
                        action = Some(open.back_action());
                    }
                    Event::KeyDown {
                        keycode: Some(key),
                        repeat: false,
                        ..
                    } => match key {
                        Keycode::Up | Keycode::Down => {
                            open.move_selection(key == Keycode::Up);
                            if open.is_system() && open.labels.len() > 1 {
                                menu_cue = Some(MenuSound::Hover);
                            }
                            dirty = true;
                        }
                        Keycode::Return | Keycode::KpEnter | Keycode::Space => {
                            action = open.action(open.selected);
                        }
                        _ => {}
                    },
                    _ => {}
                }
                if action.is_some() {
                    break;
                }
                continue;
            }
            if action.is_some() {
                continue;
            }
            if hide_text
                && matches!(
                    event,
                    Event::MouseButtonDown { .. } | Event::KeyDown { repeat: false, .. }
                )
            {
                hide_text = false;
                vm.set_window_erased(false);
                if matches!(current, State::System) {
                    input = Some(Input::Advance);
                }
                dirty = true;
                break;
            }
            let trap_button = match event {
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Left,
                    ..
                }
                | Event::KeyDown {
                    keycode: Some(Keycode::Return | Keycode::KpEnter | Keycode::Space),
                    repeat: false,
                    ..
                } => Some(false),
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Right,
                    ..
                }
                | Event::KeyDown {
                    keycode: Some(Keycode::Escape),
                    repeat: false,
                    ..
                } => Some(true),
                _ => None,
            };
            if vm.auto_mode()
                && (trap_button.is_some() || matches!(event, Event::MouseWheel { y, .. } if y != 0))
            {
                vm.set_auto_mode(false, now);
                continue;
            }
            if input.is_none()
                && let Some(right) = trap_button
                && vm.trigger_click_trap(right)
            {
                current = State::Budget;
                skipping = false;
                break;
            }
            if input.is_none()
                && matches!(current, State::Button)
                && let Some((control, pressed)) = WaitControl::from_event(&event, &vm)
            {
                if pressed && vm.auto_mode() {
                    vm.set_auto_mode(false, now);
                    continue;
                }
                let activates_on_press = match control {
                    WaitControl::Key(_, Some(key)) => vm.button_key_activates_on_press(key),
                    _ => vm.button_activates_on_press(),
                };
                let activate = if activates_on_press {
                    pressed
                } else if pressed {
                    wait_presses.insert(control);
                    false
                } else {
                    wait_presses.remove(&control)
                };
                let hit_position = match control {
                    WaitControl::Mouse(MouseButton::Left) => {
                        let [x, y] = last_pointer_position;
                        pointer = Some((x, y));
                        pointer
                    }
                    WaitControl::Key(_, Some(ButtonKey::Enter | ButtonKey::Space))
                    | WaitControl::Key(Keycode::Return | Keycode::KpEnter | Keycode::Space, None)
                        if activate =>
                    {
                        pointer
                    }
                    _ => None,
                };
                let hit = if let Some((x, y)) = hit_position {
                    if hit_position != hovered_at || !vm.scene().transparent_button_hits {
                        hover = draw.hit_button(vm.scene(), x, y)?;
                        hovered_at = hit_position;
                    }
                    hover.map(ButtonHit::id)
                } else {
                    None
                };
                if matches!(control, WaitControl::Mouse(MouseButton::Left)) {
                    if pressed {
                        dirty |= vm.set_button_pressed(hit);
                    } else if !activate || hit.is_none() {
                        dirty |= vm.set_button_pressed(None);
                    }
                }
                if activate {
                    input = match control {
                        WaitControl::Mouse(MouseButton::Left) if pressed => {
                            Some(Input::ButtonDown(hit))
                        }
                        WaitControl::Mouse(MouseButton::Left) => {
                            Some(hit.map_or(Input::Button(0), Input::ButtonHit))
                        }
                        WaitControl::Mouse(MouseButton::Right)
                        | WaitControl::Key(Keycode::Escape, None) => Some(Input::Button(-1)),
                        WaitControl::Mouse(MouseButton::Middle) => Some(Input::MiddleClick),
                        WaitControl::Key(_, Some(key)) => {
                            if matches!(key, ButtonKey::Enter | ButtonKey::Space) {
                                dirty |= vm.set_button_hover(hit);
                            }
                            Some(if pressed {
                                Input::ButtonKeyDown(key)
                            } else {
                                Input::ButtonKey(key)
                            })
                        }
                        WaitControl::Key(Keycode::Return | Keycode::KpEnter, None)
                            if pressed && (hit.is_some() || !vm.is_text_button_wait()) =>
                        {
                            Some(Input::ButtonDown(hit))
                        }
                        WaitControl::Key(key, None) => hit.map(Input::ButtonHit).or_else(|| {
                            if vm.is_text_button_wait() {
                                Some(Input::Advance)
                            } else {
                                matches!(key, Keycode::Return | Keycode::KpEnter)
                                    .then_some(Input::Button(0))
                            }
                        }),
                        _ => None,
                    };
                }
                continue;
            }
            match event {
                Event::Window {
                    win_event: sdl2::event::WindowEvent::Leave,
                    ..
                } => {
                    pointer = None;
                    hovered_at = None;
                    if matches!(current, State::Choice(_)) {
                        highlighted_choice = None;
                        vm.set_choice_hover(None);
                    }
                    dirty = true;
                }
                Event::Window { .. } => {
                    dirty = true;
                }
                Event::MouseMotion { x, y, .. } => {
                    pointer = Some((x, y));
                    if input.is_none()
                        && let Some(range) = vm.hover_activation_range()
                    {
                        let hit = draw.hit_button(vm.scene(), x, y)?.map(ButtonHit::id);
                        if let Some(id) = hit.filter(|id| range.contains(id)) {
                            input = Some(Input::ButtonHit(id));
                        }
                    }
                    if let Some(layout) = &choices {
                        let hovered = layout.hit(x, y);
                        if highlighted_choice != hovered {
                            highlighted_choice = hovered;
                            vm.set_choice_hover(hovered);
                        }
                        if let Some(choice) = hovered {
                            selected = choice;
                        }
                    }
                    dirty = true;
                }
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } if input.is_none() => {
                    input = match current {
                        State::Choice(_) => choices
                            .as_ref()
                            .and_then(|layout| layout.hit(x, y))
                            .map(Input::Choose),
                        State::Button => None,
                        State::Advance | State::Timer(_) => Some(Input::Advance),
                        State::Budget | State::System | State::End => None,
                    }
                }
                Event::MouseWheel { y, direction, .. }
                    if y != 0 && input.is_none() && vm.captures_wheel() =>
                {
                    input = Some(Input::Wheel {
                        up: (y > 0) != (direction == MouseWheelDirection::Flipped),
                    });
                }
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Right,
                    ..
                } if input.is_none() && vm.waiting_for_right_click() => {
                    input = Some(Input::RightClick);
                }
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Right,
                    ..
                } if input.is_none() && matches!(current, State::Advance | State::Choice(_)) => {
                    if let Some(items) = vm.right_menu() {
                        skipping = false;
                        menu = Some(Menu::system(items, vm.saving_allowed()));
                        menu_cue = Some(MenuSound::Open);
                        vm.set_auto_mode(false, now);
                        dirty = true;
                        break;
                    }
                }
                Event::KeyDown {
                    keycode: Some(key),
                    repeat: false,
                    ..
                } if input.is_none() => match (&current, key) {
                    (State::Advance, Keycode::Escape) if vm.waiting_for_right_click() => {
                        input = Some(Input::RightClick);
                    }
                    (State::Advance | State::Choice(_), Keycode::Escape) => {
                        if let Some(items) = vm.right_menu() {
                            skipping = false;
                            menu = Some(Menu::system(items, vm.saving_allowed()));
                            menu_cue = Some(MenuSound::Open);
                            vm.set_auto_mode(false, now);
                            dirty = true;
                            break;
                        }
                    }
                    (State::Advance | State::Choice(_) | State::Button, Keycode::F10) => {
                        let auto = [rnscripter::MenuBarEntry {
                            caption: String::from("Auto mode"),
                            action: rnscripter::MenuBarAction::System(SystemRequest::AutoMode),
                        }];
                        if let Some(entries) = vm
                            .menu_bar()
                            .or_else(|| vm.auto_mode_menu().then_some(auto.as_slice()))
                        {
                            skipping = false;
                            menu = Menu::bar(entries, Vec::new());
                            vm.set_auto_mode(false, now);
                            dirty = true;
                            break;
                        }
                    }
                    (
                        State::Advance | State::Choice(_) | State::Button,
                        Keycode::F5 | Keycode::F9,
                    ) => {
                        if key == Keycode::F5 && !vm.saving_allowed() {
                            continue;
                        }
                        skipping = false;
                        vm.set_auto_mode(false, now);
                        menu = Some(Menu::slots(&saves, key == Keycode::F5, vm.save_menu(), 0));
                        dirty = true;
                        break;
                    }
                    (_, Keycode::A)
                        if matches!(current, State::Advance) || vm.is_text_button_wait() =>
                    {
                        skipping = false;
                        vm.set_auto_mode(!vm.auto_mode(), now);
                        break;
                    }
                    (_, Keycode::Num0 | Keycode::Num1 | Keycode::Num2 | Keycode::Num3)
                        if matches!(current, State::Advance) || vm.is_text_button_wait() =>
                    {
                        let speed = match key {
                            Keycode::Num1 => TextSpeed::Slow,
                            Keycode::Num2 => TextSpeed::Middle,
                            Keycode::Num3 => TextSpeed::Fast,
                            _ => vm.text_speed().next(),
                        };
                        action = Some(Action::TextSpeed(speed));
                        break;
                    }
                    (State::Choice(options), Keycode::Up | Keycode::Down) => {
                        let count = options.len();
                        selected = if key == Keycode::Up {
                            (selected + count - 1) % count
                        } else {
                            (selected + 1) % count
                        };
                        if highlighted_choice != Some(selected) {
                            highlighted_choice = Some(selected);
                            vm.set_choice_hover(highlighted_choice);
                        }
                        dirty = true;
                    }
                    (State::Choice(_), Keycode::Return | Keycode::KpEnter | Keycode::Space) => {
                        input = Some(Input::Choose(selected))
                    }
                    (
                        State::Advance | State::Timer(_),
                        Keycode::Return | Keycode::KpEnter | Keycode::Space,
                    ) => input = Some(Input::Advance),
                    _ => {}
                },
                _ => {}
            }
        }
        if let Some(action) = action {
            menu_cue = match &menu {
                Some(open) if open.is_system() => Some(open.activation_sound(action)),
                _ if matches!(action, Action::System(SystemRequest::Menu)) => Some(MenuSound::Open),
                _ => None,
            };
        }
        menu_sound = menu_cue
            .and_then(|cue| vm.menu_sound(cue))
            .map(|path| AudioEvent::InterfaceSound { path: path.into() });
        if let Some(action) = action {
            dirty = true;
            match action {
                Action::System(request) => {
                    menu = None;
                    match request {
                        SystemRequest::Save if !vm.saving_allowed() => {}
                        SystemRequest::Save | SystemRequest::Load => {
                            menu = Some(Menu::slots(
                                &saves,
                                request == SystemRequest::Save,
                                vm.save_menu(),
                                0,
                            ));
                        }
                        SystemRequest::Menu => {
                            menu = Some(Menu::system(
                                vm.right_menu().unwrap_or_default(),
                                vm.saving_allowed(),
                            ));
                        }
                        SystemRequest::Reset => menu = Some(Menu::confirm(Confirmation::Reset)),
                        SystemRequest::WindowErase => {
                            hide_text = true;
                            vm.set_window_erased(true);
                        }
                        SystemRequest::Lookback => {
                            menu = Some(Menu::history(vm.lookback_pages(), 0, vm.lookback_color()));
                        }
                        SystemRequest::Skip => {
                            skipping = true;
                            vm.set_auto_mode(false, now);
                        }
                        SystemRequest::AutoMode => {
                            skipping = false;
                            vm.set_auto_mode(true, now);
                        }
                        SystemRequest::Fullscreen(enabled) => {
                            let mode = if enabled {
                                FullscreenType::Desktop
                            } else {
                                FullscreenType::Off
                            };
                            let result =
                                canvas.window_mut().set_fullscreen(mode).map_err(Into::into);
                            report(result, canvas.window());
                        }
                        SystemRequest::End => menu = Some(Menu::confirm(Confirmation::Quit)),
                    }
                    if menu.is_none() && !hide_text && matches!(current, State::System) {
                        input = Some(Input::Advance);
                    }
                }
                Action::MenuBranch(index) => {
                    if let Some(mut path) = menu.as_ref().and_then(|menu| menu.bar_path.clone()) {
                        path.push(index);
                        menu = vm.menu_bar().and_then(|entries| Menu::bar(entries, path));
                    }
                }
                Action::WaveEnabled(enabled) => {
                    if let Some(playback) = &mut playback {
                        playback.set_wave_enabled(enabled);
                    }
                }
                Action::WaveVolume(step) => {
                    if let Some(open) = &menu
                        && let Some(parent) = open.back_to_bar.as_ref().or(open.bar_path.as_ref())
                    {
                        wave_volume = wave_volume.saturating_add_signed(step).min(100);
                        if let Some(playback) = &mut playback {
                            playback.set_wave_volume(wave_volume);
                        }
                        let mut panel = Menu::wave_volume(parent.clone(), wave_volume);
                        if step != 0 {
                            panel.selected = usize::from(step > 0);
                        }
                        menu = Some(panel);
                    }
                }
                Action::FontPage(page) => {
                    if let Some(open) = &menu
                        && let Some(parent) = open.back_to_bar.as_ref().or(open.bar_path.as_ref())
                    {
                        let families =
                            font_families.get_or_insert_with(|| draw.system_font_families());
                        menu = Some(Menu::fonts(parent.clone(), families, page));
                    }
                }
                Action::SetFont(index) => {
                    let family = index.and_then(|index| font_families.as_ref()?.get(index));
                    if report(
                        draw.set_player_font(family.map(String::as_str)),
                        canvas.window(),
                    ) && let Some(parent) =
                        menu.as_ref().and_then(|open| open.back_to_bar.clone())
                    {
                        menu = vm.menu_bar().and_then(|entries| Menu::bar(entries, parent));
                    }
                }
                Action::TextSpeed(speed) => vm.set_text_speed(speed),
                Action::ClickMode(mode) => {
                    vm.set_click_mode(mode);
                    menu = None;
                }
                Action::Version => {
                    let result = show_simple_message_box(
                        MessageBoxFlag::INFORMATION,
                        "RNScripter",
                        vm.version_text()
                            .unwrap_or(concat!("RNScripter ", env!("CARGO_PKG_VERSION"))),
                        canvas.window(),
                    );
                    if let Err(error) = result {
                        eprintln!("{error}");
                    }
                }
                Action::History(index) => {
                    menu = Some(Menu::history(vm.lookback_pages(), index, vm.lookback_color()));
                }
                Action::SlotPage { saving, page } => {
                    menu = Some(Menu::slots(&saves, saving, vm.save_menu(), page));
                }
                Action::Confirm(action) => menu = Some(Menu::confirm(action)),
                Action::Confirmed(Confirmation::Quit) => return Ok(()),
                Action::Confirmed(Confirmation::Reset) => {
                    skipping = false;
                    vm.set_auto_mode(false, now);
                    if report(vm.reset_game().map_err(Into::into), canvas.window()) {
                        current = State::Budget;
                        menu = None;
                    }
                }
                Action::Confirmed(Confirmation::Save(slot)) | Action::ScriptSave(slot) => {
                    let result = vm
                        .save_game_at(now)
                        .map_err(Into::into)
                        .and_then(|data| saves.write_slot(slot, &data).map_err(Into::into));
                    if report(result, canvas.window()) || matches!(action, Action::ScriptSave(_)) {
                        menu = None;
                        if matches!(current, State::System) {
                            input = Some(Input::Advance);
                        }
                    }
                }
                Action::ScriptLoad(slot) if !saves.has_slot(slot) => input = Some(Input::Advance),
                Action::Confirmed(Confirmation::Load(slot)) | Action::ScriptLoad(slot) => {
                    let result = saves
                        .load_slot(slot)
                        .map_err(Into::into)
                        .and_then(|data| vm.load_game_at(&data, now).map_err(Into::into));
                    if report(result, canvas.window()) {
                        current = State::Budget;
                        menu = None;
                        skipping = false;
                        hide_text = false;
                    } else if matches!(action, Action::ScriptLoad(_)) {
                        input = Some(Input::Advance);
                    }
                }
                Action::Answer(accepted) => {
                    input = Some(Input::Confirm(accepted));
                    menu = None;
                }
                Action::EmptySlot => {}
                Action::Back => {
                    if let Some(path) = menu.as_ref().and_then(|menu| {
                        menu.back_to_bar.clone().or_else(|| {
                            let mut path = menu.bar_path.clone()?;
                            path.pop()?;
                            Some(path)
                        })
                    }) {
                        menu = vm.menu_bar().and_then(|entries| Menu::bar(entries, path));
                        continue;
                    }
                    if matches!(current, State::System) {
                        input = Some(Input::Advance);
                    }
                    menu = None;
                }
            }
        }
    }
}

fn report(result: HostResult<()>, window: &sdl2::video::Window) -> bool {
    if let Err(error) = result {
        eprintln!("{error}");
        let _ = show_simple_message_box(
            MessageBoxFlag::ERROR,
            "RNScripter",
            &error.to_string(),
            window,
        );
        return false;
    }
    true
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum WaitControl {
    Mouse(MouseButton),
    Key(Keycode, Option<ButtonKey>),
}

impl WaitControl {
    fn from_event(event: &Event, vm: &Vm<'_>) -> Option<(Self, bool)> {
        match *event {
            Event::MouseButtonDown {
                mouse_btn: button @ (MouseButton::Left | MouseButton::Right | MouseButton::Middle),
                ..
            }
            | Event::MouseButtonUp {
                mouse_btn: button @ (MouseButton::Left | MouseButton::Right | MouseButton::Middle),
                ..
            } if button != MouseButton::Middle || vm.captures_middle_click() => Some((
                Self::Mouse(button),
                matches!(event, Event::MouseButtonDown { .. }),
            )),
            Event::KeyDown {
                keycode: Some(key),
                repeat: false,
                ..
            }
            | Event::KeyUp {
                keycode: Some(key), ..
            } => {
                let shortcut = button_key(key).filter(|&key| vm.captures_button_key(key));
                if shortcut.is_some()
                    || matches!(
                        key,
                        Keycode::Escape | Keycode::Return | Keycode::KpEnter | Keycode::Space
                    )
                {
                    Some((
                        Self::Key(key, shortcut),
                        matches!(event, Event::KeyDown { .. }),
                    ))
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

fn key_pressed(state: &KeyboardState<'_>, name: &str) -> bool {
    let down = |key| state.is_scancode_pressed(key);
    match name.to_ascii_uppercase().as_str() {
        " " | "SPACE" => down(Scancode::Space),
        "RETURN" | "ENTER" => down(Scancode::Return) || down(Scancode::KpEnter),
        "CTRL" => down(Scancode::LCtrl) || down(Scancode::RCtrl),
        "SHIFT" => down(Scancode::LShift) || down(Scancode::RShift),
        "PAGEUP" => down(Scancode::PageUp),
        "PAGEDOWN" => down(Scancode::PageDown),
        name => Keycode::from_name(name)
            .and_then(Scancode::from_keycode)
            .is_some_and(down),
    }
}

fn button_key(key: Keycode) -> Option<ButtonKey> {
    Some(match key {
        Keycode::Return | Keycode::KpEnter => ButtonKey::Enter,
        Keycode::Tab => ButtonKey::Tab,
        Keycode::Up => ButtonKey::Up,
        Keycode::Right => ButtonKey::Right,
        Keycode::Down => ButtonKey::Down,
        Keycode::Left => ButtonKey::Left,
        Keycode::F1 => ButtonKey::Function(1),
        Keycode::F2 => ButtonKey::Function(2),
        Keycode::F3 => ButtonKey::Function(3),
        Keycode::F4 => ButtonKey::Function(4),
        Keycode::F5 => ButtonKey::Function(5),
        Keycode::F6 => ButtonKey::Function(6),
        Keycode::F7 => ButtonKey::Function(7),
        Keycode::F8 => ButtonKey::Function(8),
        Keycode::F9 => ButtonKey::Function(9),
        Keycode::F10 => ButtonKey::Function(10),
        Keycode::F11 => ButtonKey::Function(11),
        Keycode::F12 => ButtonKey::Function(12),
        Keycode::PageUp => ButtonKey::PageUp,
        Keycode::PageDown => ButtonKey::PageDown,
        Keycode::Insert => ButtonKey::Insert,
        Keycode::LShift | Keycode::RShift => ButtonKey::Shift,
        Keycode::LCtrl | Keycode::RCtrl => ButtonKey::Ctrl,
        Keycode::Space => ButtonKey::Space,
        Keycode::Escape => ButtonKey::Escape,
        _ => match key.into_i32() {
            letter @ 97..=122 => ButtonKey::Letter(letter as u8),
            digit @ 48..=57 => ButtonKey::Digit((digit - 48) as u8),
            _ => return None,
        },
    })
}

enum State {
    Budget,
    End,
    Advance,
    Choice(Vec<String>),
    Button,
    System,
    Timer(u64),
}

impl State {
    fn ready(&self, now: u64) -> bool {
        match self {
            Self::Budget => true,
            Self::Timer(until) => now >= *until,
            _ => false,
        }
    }
}

fn log_script_warnings(vm: &mut Vm<'_>) {
    for warning in vm.take_script_warnings() {
        eprintln!("rnscripter-play: warning: {warning}");
    }
}

fn options() -> HostResult<Option<Options>> {
    let mut font = None;
    let mut root = None;
    let mut encoding = None;
    let mut software = false;
    let mut mute = false;
    let mut strict_script = false;
    let mut save_dir = None;
    let mut translation_patch = None;
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => {
                println!(
                    "Usage: rnscripter-play [--font FONT] [--shift-jis | --utf8 | --latin1] [--software] [--mute] [--strict-script] [--save-dir DIRECTORY] [--translation-patch PATH] GAME_DIRECTORY"
                );
                return Ok(None);
            }
            Some("--font") => {
                font = Some(PathBuf::from(args.next().ok_or("--font requires a path")?))
            }
            Some("--shift-jis") => encoding = Some(ScriptEncoding::ShiftJis),
            Some("--utf8") => encoding = Some(ScriptEncoding::Utf8),
            Some("--latin1") => encoding = Some(ScriptEncoding::Latin1),
            Some("--software") => software = true,
            Some("--mute") => mute = true,
            Some("--strict-script") => strict_script = true,
            Some("--save-dir") => {
                save_dir = Some(PathBuf::from(
                    args.next().ok_or("--save-dir requires a path")?,
                ));
            }
            Some("--translation-patch") => {
                translation_patch = Some(PathBuf::from(
                    args.next().ok_or("--translation-patch requires a path")?,
                ));
            }
            Some(flag) if flag.starts_with('-') => {
                return Err(format!("unknown option {flag}").into());
            }
            _ if root.is_none() => root = Some(PathBuf::from(arg)),
            _ => return Err("only one game directory can be specified".into()),
        }
    }
    Ok(Some(Options {
        root: root.ok_or("specify a game directory or use --help")?,
        font,
        encoding,
        software,
        mute,
        strict_script,
        save_dir,
        translation_patch,
    }))
}
