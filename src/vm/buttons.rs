// SPDX-License-Identifier: LGPL-2.1-only

use serde::{Deserialize, Serialize};

use super::{AudioEvent, ChoiceSound, Exec, Pause, Sprite, Vm};

/// Keys a script can request as results from a button wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ButtonKey {
    Enter,
    Tab,
    Function(u8),
    Up,
    Right,
    Down,
    Left,
    PageUp,
    PageDown,
    Insert,
    /// ASCII letter, in either case.
    Letter(u8),
    /// Decimal digit, from 0 through 9.
    Digit(u8),
    Shift,
    Ctrl,
    Escape,
    Space,
}

impl ButtonKey {
    pub(super) fn event_name(self) -> String {
        match self {
            Self::Enter => "RETURN",
            Self::Tab => "TAB",
            Self::Function(n) => return format!("F{n}"),
            Self::Up => "UP",
            Self::Right => "RIGHT",
            Self::Down => "DOWN",
            Self::Left => "LEFT",
            Self::PageUp => "PAGEUP",
            Self::PageDown => "PAGEDOWN",
            Self::Insert => "INSERT",
            Self::Letter(letter) => return char::from(letter.to_ascii_uppercase()).to_string(),
            Self::Digit(digit) => return digit.to_string(),
            Self::Shift => "SHIFT",
            Self::Ctrl => "CTRL",
            Self::Escape => "ESC",
            Self::Space => "SPACE",
        }
        .to_owned()
    }
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub(super) struct ButtonKeys {
    pub(super) enter: bool,
    pub(super) tab: bool,
    pub(super) function: bool,
    pub(super) cursor: bool,
    #[serde(default)]
    pub(super) page_up: bool,
    #[serde(default)]
    pub(super) page_down: bool,
    #[serde(default)]
    pub(super) middle_click: bool,
    #[serde(default)]
    pub(super) insert: bool,
    #[serde(default)]
    pub(super) zxc: bool,
    #[serde(default)]
    pub(super) space_click: bool,
}

impl ButtonKeys {
    pub(super) fn accepts_bexec(self, key: ButtonKey) -> bool {
        match key {
            ButtonKey::Enter
            | ButtonKey::PageUp
            | ButtonKey::PageDown
            | ButtonKey::Function(1..=12)
            | ButtonKey::Digit(0..=9)
            | ButtonKey::Shift
            | ButtonKey::Ctrl
            | ButtonKey::Space => true,
            ButtonKey::Letter(letter) => letter.is_ascii_alphabetic(),
            _ => self.result(key).is_some(),
        }
    }

    pub(super) fn result(self, key: ButtonKey) -> Option<i32> {
        match key {
            ButtonKey::PageUp if self.page_up => Some(-12),
            ButtonKey::PageDown if self.page_down => Some(-13),
            ButtonKey::Enter if self.enter => Some(-19),
            ButtonKey::Tab if self.tab => Some(-20),
            ButtonKey::Function(n @ 1..=12) if self.function => Some(-20 - i32::from(n)),
            ButtonKey::Up if self.cursor => Some(-40),
            ButtonKey::Right if self.cursor => Some(-41),
            ButtonKey::Down if self.cursor => Some(-42),
            ButtonKey::Left if self.cursor => Some(-43),
            ButtonKey::Insert if self.insert => Some(-50),
            ButtonKey::Letter(letter) if self.zxc => match letter.to_ascii_uppercase() {
                b'Z' => Some(-51),
                b'X' => Some(-52),
                b'C' => Some(-53),
                _ => None,
            },
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum ButtonPose {
    Off,
    Hover,
    Pressed,
}

pub(super) type ButtonPoses = [Option<Vec<SpriteControl>>; 3];

#[derive(Clone, Serialize, Deserialize)]
pub(super) enum SpriteControl {
    Hide(u16, u16),
    Show(u16, i32),
    Move(u16, i32, i32),
    Sound(u16, String),
}

impl SpriteControl {
    pub(super) fn parse(mut rest: &str) -> Exec<Vec<Self>> {
        let mut controls = Vec::new();
        while let Some(command) = rest.trim_ascii_start().chars().next() {
            rest = &rest.trim_ascii_start()[command.len_utf8()..];
            let (slot, remaining) = number(rest)?;
            let slot = u16::try_from(slot).map_err(|_| "sprite or sound slot out of range")?;
            rest = remaining;
            let control = match command.to_ascii_uppercase() {
                'C' => {
                    let last = if let Some(remaining) = rest.strip_prefix('-') {
                        let (last, remaining) = number(remaining)?;
                        rest = remaining;
                        u16::try_from(last).map_err(|_| "sprite slot out of range")?
                    } else {
                        slot
                    };
                    Self::Hide(slot, last)
                }
                'P' => {
                    let cell = if rest.starts_with(',') {
                        let (cell, remaining) = coordinate(rest)?;
                        rest = remaining;
                        cell
                    } else {
                        0
                    };
                    Self::Show(slot, cell)
                }
                'M' => {
                    let (x, remaining) = coordinate(rest)?;
                    let (y, remaining) = coordinate(remaining)?;
                    rest = remaining;
                    Self::Move(slot, x, y)
                }
                'S' => {
                    let (path, remaining) = rest
                        .strip_prefix(',')
                        .unwrap_or(rest)
                        .trim_ascii_start()
                        .strip_prefix('(')
                        .and_then(|rest| rest.split_once(')'))
                        .ok_or("expected a sound filename in parentheses")?;
                    rest = remaining;
                    Self::Sound(slot, path.to_owned())
                }
                _ => return Err(format!("unsupported sprite control {command:?}")),
            };
            controls.push(control);
        }
        Ok(controls)
    }
}

fn number(rest: &str) -> Exec<(i32, &str)> {
    let rest = rest.trim_ascii_start();
    let sign = usize::from(rest.starts_with(['-', '+']));
    let end = sign + rest[sign..].bytes().take_while(u8::is_ascii_digit).count();
    let value = rest[..end]
        .parse()
        .map_err(|_| "expected a sprite control number")?;
    Ok((value, rest[end..].trim_ascii_start()))
}

fn coordinate(rest: &str) -> Exec<(i32, &str)> {
    number(
        rest.strip_prefix(',')
            .ok_or("expected ',' in sprite control")?,
    )
}

impl Vm<'_> {
    /// Update a button wait's hovered button by ID without advancing the script.
    /// The host supplies the ID after hit testing and consumes any queued audio.
    pub fn set_button_hover(&mut self, button_id: Option<i32>) -> bool {
        if !matches!(self.pause, Some(Pause::Button { .. })) {
            return false;
        }
        let button_id = button_id.filter(|&id| self.has_button(id));
        if self.hovered_button == button_id {
            return false;
        }
        self.pressed_button = None;
        if let Some(previous) = self.hovered_button {
            self.apply_button_pose(previous, ButtonPose::Off);
        }
        self.hovered_button = button_id;
        self.scene.text_buttons.highlight(button_id);
        self.apply_button_default();
        if let Some(id) = button_id {
            self.apply_button_pose(id, ButtonPose::Hover);
            if self.scene.choice_buttons.contains_key(&id) {
                self.play_choice_sound(ChoiceSound::Hover);
            }
        }
        true
    }

    /// Publish the pressed state for a left button hit or clear an unconsumed press.
    /// On activation, submit `Input::ButtonHit` and let the wait consume the press.
    pub fn set_button_pressed(&mut self, button_id: Option<i32>) -> bool {
        if !matches!(self.pause, Some(Pause::Button { .. })) {
            return false;
        }
        let button_id =
            button_id.filter(|id| self.button_poses.contains_key(id) && self.has_button(*id));
        if self.pressed_button == button_id {
            return false;
        }
        if let Some(id) = button_id {
            self.set_button_hover(Some(id));
            self.pressed_button = Some(id);
            self.apply_button_pose(id, ButtonPose::Pressed);
        } else if let Some(previous) = self.pressed_button.take() {
            if self.hovered_button == Some(previous) {
                self.apply_button_pose(previous, ButtonPose::Hover);
            }
        }
        true
    }

    pub(super) fn remove_sprite_buttons(&mut self, slot: Option<u16>) {
        let removed_ids: Vec<_> = self
            .sprite_buttons
            .extract_if(.., |button| slot.is_none_or(|slot| button.sprite_slot == slot))
            .map(|button| button.id)
            .collect();
        for id in removed_ids {
            if self.sprite_buttons.iter().any(|button| button.id == id) {
                continue;
            }
            self.button_poses.remove(&id);
            if id != 0 && !self.scene.text_buttons.contains(id) {
                self.button_controls.remove(&id);
            }
        }
    }

    pub(super) fn has_button(&self, id: i32) -> bool {
        self.scene.text_buttons.accepts(id)
            || self.scene.choice_buttons.contains_key(&id)
            || self.scene.buttons.iter().any(|button| button.id == id)
            || self
                .scene
                .sprite_buttons
                .iter()
                .any(|button| button.id == id)
    }

    pub(super) fn apply_button_pose(&mut self, id: i32, pose: ButtonPose) {
        if let Some(poses) = self.button_poses.get(&id) {
            if let Some(controls) = &poses[pose as usize] {
                self.apply_sprite_controls(controls.clone(), true);
            } else if let ButtonPose::Pressed = pose {
                if let Some(button) = self
                    .scene
                    .sprite_buttons
                    .iter()
                    .find(|button| button.id == id)
                {
                    self.change_sprite(button.sprite_slot, true, |sprite| {
                        if sprite.cell_count().is_ok_and(|cells| cells >= 3) {
                            set_cell(sprite, 2);
                        }
                    });
                }
            } else {
                self.pose_button_sprite(id, pose as i32);
            }
        } else {
            self.pose_button_sprite(id, pose as i32);
            if let ButtonPose::Hover = pose
                && let Some(controls) = self.button_controls.get(&id).cloned()
            {
                self.apply_sprite_controls(controls, true);
            }
        }
    }

    fn pose_button_sprite(&mut self, id: i32, cell: i32) {
        if let Some(button) = self.scene.choice_buttons.get_mut(&id) {
            button.hovered = cell != 0;
        }
        if let Some(button) = self
            .scene
            .sprite_buttons
            .iter()
            .find(|button| button.id == id)
        {
            self.change_sprite(button.sprite_slot, true, |sprite| set_cell(sprite, cell));
        }
    }

    pub(super) fn apply_button_default(&mut self) {
        let has_controls = self
            .scene
            .sprite_buttons
            .iter()
            .any(|button| button.id != 0 && self.button_controls.contains_key(&button.id))
            || self
                .scene
                .text_buttons
                .any_enabled(|id| self.button_controls.contains_key(&id));
        if has_controls && let Some(controls) = self.button_controls.get(&0).cloned() {
            self.apply_sprite_controls(controls, true);
        }
        let hovering_sprite = self.hovered_button.is_some_and(|id| {
            self.scene
                .sprite_buttons
                .iter()
                .any(|button| button.id == id)
        });
        if !hovering_sprite && let Some(controls) = self.button_default_controls.clone() {
            self.apply_sprite_controls(controls, true);
        }
    }

    pub(super) fn apply_sprite_controls(&mut self, controls: Vec<SpriteControl>, publish: bool) {
        for control in controls {
            match control {
                SpriteControl::Hide(first, last) => {
                    if first <= last {
                        for (_, sprite) in self.staged_sprites.range_mut(first..=last) {
                            sprite.visible = false;
                        }
                        if publish {
                            for (_, sprite) in self.scene.sprites.range_mut(first..=last) {
                                sprite.visible = false;
                            }
                        }
                    }
                }
                SpriteControl::Show(slot, cell) => {
                    self.change_sprite(slot, publish, |sprite| set_cell(sprite, cell))
                }
                SpriteControl::Move(slot, x, y) => self.change_sprite(slot, publish, |sprite| {
                    (sprite.x, sprite.y) = (x, y);
                    sprite.visible = true;
                }),
                SpriteControl::Sound(channel, path) => {
                    self.queue_audio(AudioEvent::Wave {
                        channel,
                        path,
                        repeat: false,
                    });
                }
            }
        }
    }

    fn change_sprite(&mut self, slot: u16, publish: bool, edit: impl Fn(&mut Sprite)) {
        if let Some(sprite) = self.staged_sprites.get_mut(&slot) {
            edit(sprite);
        }
        if publish && let Some(sprite) = self.scene.sprites.get_mut(&slot) {
            edit(sprite);
        }
    }
}

fn set_cell(sprite: &mut Sprite, cell: i32) {
    sprite.visible = true;
    if let Ok(cells) = sprite.cell_count() {
        sprite.cell = cell.clamp(0, i32::from(cells) - 1) as u16;
    }
}
