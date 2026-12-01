// SPDX-License-Identifier: LGPL-2.1-only

use serde::{Deserialize, Serialize};

use super::{Exec, SystemRequest, Vm};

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
    Version,
    /// The script's action code, for a host that recognizes other menu actions.
    Other(String),
}

impl MenuBarAction {
    fn parse(value: &str) -> Self {
        let value = value.to_ascii_uppercase();
        match value.as_str() {
            "SUB" => Self::Submenu(Vec::new()),
            "FULL" => Self::Fullscreen(true),
            "WINDOW" => Self::Fullscreen(false),
            "WAVEON" => Self::WaveEnabled(true),
            "WAVEOFF" => Self::WaveEnabled(false),
            "VERSION" => Self::Version,
            "AUTO" => Self::System(SystemRequest::AutoMode),
            _ => SystemRequest::from_action(&value).map_or(Self::Other(value), Self::System),
        }
    }
}

impl Vm<'_> {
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
