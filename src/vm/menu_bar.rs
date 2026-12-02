// SPDX-License-Identifier: LGPL-2.1-only

use serde::{Deserialize, Serialize};

use super::{Background, Exec, SystemRequest, Vm};

/// Script-provided style for the in-game menu window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuWindowStyle {
    pub font_size: [i32; 2],
    pub spacing: [i32; 2],
    pub bold: bool,
    pub shadow: bool,
    pub color: [u8; 3],
}

/// Label colors for the game's system menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuSelectColors {
    pub selected: [u8; 3],
    pub normal: [u8; 3],
    pub unavailable: [u8; 3],
}

/// Script settings for the host's save and load menus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveMenu {
    pub slots: u8,
    /// Save heading, load heading, and slot label.
    pub names: Option<[String; 3]>,
}

impl Default for SaveMenu {
    fn default() -> Self {
        Self {
            slots: 9,
            names: None,
        }
    }
}

/// Events with an optional script sound in the in-game system menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuSound {
    Open,
    Cancel,
    Hover,
    Choose,
    Unavailable,
    Yes,
    No,
}

/// The player's choice of script-defined character speed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextSpeed {
    Slow,
    #[default]
    Middle,
    Fast,
}

impl TextSpeed {
    pub fn next(self) -> Self {
        match self {
            Self::Slow => Self::Middle,
            Self::Middle => Self::Fast,
            Self::Fast => Self::Slow,
        }
    }

    fn from_menu_command(command: &str) -> Option<Self> {
        match command {
            "TEXTSLOW" => Some(Self::Slow),
            "TEXTMIDDLE" => Some(Self::Middle),
            "TEXTFAST" => Some(Self::Fast),
            _ => None,
        }
    }
}

/// Whether dialogue pauses within a page or waits at page boundaries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClickMode {
    #[default]
    Normal,
    Page,
}

impl ClickMode {
    fn from_menu_command(command: &str) -> Option<Self> {
        match command {
            "CLICKDEF" => Some(Self::Normal),
            "CLICKPAGE" => Some(Self::Page),
            _ => None,
        }
    }
}

/// A script-defined entry in the desktop menu bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuBarEntry {
    pub caption: String,
    pub action: MenuBarAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MenuBarAction {
    Submenu(Vec<MenuBarEntry>),
    System(SystemRequest),
    Fullscreen(bool),
    WaveEnabled(bool),
    WaveVolume,
    Font,
    TextSpeed(TextSpeed),
    ClickMode(ClickMode),
    Version,
    /// The script's action code, for a host that recognizes other menu actions.
    Other(String),
}

impl MenuBarAction {
    pub fn text_speed(&self) -> Option<TextSpeed> {
        match self {
            Self::TextSpeed(speed) => Some(*speed),
            Self::Other(command) => TextSpeed::from_menu_command(command),
            _ => None,
        }
    }

    /// Resolve a click setting, including actions from saves made before it was supported.
    pub fn click_mode(&self) -> Option<ClickMode> {
        match self {
            Self::ClickMode(mode) => Some(*mode),
            Self::Other(command) => ClickMode::from_menu_command(command),
            _ => None,
        }
    }

    fn parse(value: &str) -> Self {
        let value = value.to_ascii_uppercase();
        if let Some(speed) = TextSpeed::from_menu_command(&value) {
            return Self::TextSpeed(speed);
        }
        if let Some(mode) = ClickMode::from_menu_command(&value) {
            return Self::ClickMode(mode);
        }
        match value.as_str() {
            "SUB" => Self::Submenu(Vec::new()),
            "FULL" => Self::Fullscreen(true),
            "WINDOW" => Self::Fullscreen(false),
            "FONT" => Self::Font,
            "DWAVEVOLUME" => Self::WaveVolume,
            "WAVEON" => Self::WaveEnabled(true),
            "WAVEOFF" => Self::WaveEnabled(false),
            "VERSION" => Self::Version,
            "AUTO" => Self::System(SystemRequest::AutoMode),
            _ => SystemRequest::from_action(&value).map_or(Self::Other(value), Self::System),
        }
    }
}

impl Vm<'_> {
    pub fn menu_window_style(&self) -> Option<MenuWindowStyle> {
        self.menu_window_style
    }

    pub fn menu_select_colors(&self) -> Option<MenuSelectColors> {
        self.menu_select_colors
    }

    pub fn save_menu(&self) -> &SaveMenu {
        &self.save_menu
    }

    pub fn menu_sound(&self, event: MenuSound) -> Option<&str> {
        let path = self.menu_sounds[event as usize].as_str();
        (!path.is_empty()).then_some(path)
    }

    pub(super) fn set_menu_sounds(&mut self, args: &[&str]) -> Exec {
        let mut sounds: [String; 7] = Default::default();
        for (sound, arg) in sounds.iter_mut().zip(args) {
            *sound = self.string_expr(arg)?;
        }
        self.menu_sounds = sounds;
        Ok(())
    }

    pub(super) fn set_menu_select_colors(&mut self, args: &[&str]) -> Exec {
        self.menu_select_colors = Some(MenuSelectColors {
            selected: self.color_expr(args[0])?,
            normal: self.color_expr(args[1])?,
            unavailable: self.color_expr(args[2])?,
        });
        Ok(())
    }

    pub(super) fn set_menu_window_style(&mut self, args: &[&str]) -> Exec {
        let mut values = [0; 6];
        for (value, expression) in values.iter_mut().zip(args) {
            *value = self.number_expr(expression)?;
        }
        let [width, height, x_spacing, y_spacing, bold, shadow] = values;
        let color = if let Some(value) = args.get(6) {
            let Background::Color(color) = self.background(value)? else {
                return Err("menusetwindow expects a color".into());
            };
            color
        } else {
            [0x99; 3]
        };
        self.menu_window_style = Some(MenuWindowStyle {
            font_size: [width, height],
            spacing: [x_spacing, y_spacing],
            bold: bold != 0,
            shadow: shadow != 0,
            color,
        });
        Ok(())
    }

    /// The script-defined menu bar, separate from the in-game right-click menu.
    pub fn menu_bar(&self) -> Option<&[MenuBarEntry]> {
        self.menu_bar.as_deref()
    }

    pub(super) fn insert_menu_bar_entry(&mut self, args: &[&str]) -> Exec {
        let caption = self.string_expr(args[0])?;
        let action = MenuBarAction::parse(args[1]);
        let depth = args
            .get(2)
            .map(|value| self.number_expr(value))
            .transpose()?
            .unwrap_or(0);
        if !(0..=24).contains(&depth) {
            return Err("menu depth is out of range".into());
        }
        let mut menu = self.menu_bar.get_or_insert_with(Vec::new);
        for _ in 0..depth {
            match menu.first_mut().map(|entry| &mut entry.action) {
                Some(MenuBarAction::Submenu(children)) => menu = children,
                _ => return Err("menu insertion requires a submenu at the previous level".into()),
            }
        }
        menu.insert(0, MenuBarEntry { caption, action });
        Ok(())
    }
}
