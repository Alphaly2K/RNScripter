// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{MenuBarAction, MenuBarEntry, MenuItem, SystemRequest, TextSpeed};

use crate::saves::{SLOT_COUNT, Saves};

#[derive(Clone, Copy)]
pub enum Action {
    SaveSlot(usize),
    LoadSlot(usize),
    System(SystemRequest),
    History(usize),
    MenuBranch(usize),
    Fullscreen(bool),
    WaveEnabled(bool),
    TextSpeed(TextSpeed),
    Version,
    Back,
}

pub struct Menu {
    pub labels: Vec<String>,
    actions: Vec<Action>,
    pub selected: usize,
    pub body: Option<String>,
    pub bar_path: Option<Vec<usize>>,
}

impl Menu {
    pub fn new(items: impl IntoIterator<Item = (String, Action)>, back: &str) -> Self {
        let (labels, actions) = items
            .into_iter()
            .chain([(back.into(), Action::Back)])
            .unzip();
        Self {
            labels,
            actions,
            selected: 0,
            body: None,
            bar_path: None,
        }
    }

    pub fn system(items: &[MenuItem], saving_allowed: bool) -> Self {
        use SystemRequest::*;
        if items.is_empty() {
            return Self::new(
                [
                    ("Save game", Save),
                    ("Load game", Load),
                    ("History", Lookback),
                    ("Quit", End),
                ]
                .into_iter()
                .filter(|(_, request)| *request != Save || saving_allowed)
                .map(|(label, request)| (label.into(), Action::System(request))),
                "Resume",
            );
        }
        Self::new(
            items
                .iter()
                .filter(|item| item.action != Save || saving_allowed)
                .map(|item| (item.caption.clone(), Action::System(item.action))),
            "Resume",
        )
    }

    pub fn bar(mut entries: &[MenuBarEntry], path: Vec<usize>) -> Option<Self> {
        for &index in &path {
            let MenuBarAction::Submenu(children) = &entries.get(index)?.action else {
                return None;
            };
            entries = children;
        }
        let items = entries.iter().enumerate().filter_map(|(index, entry)| {
            let action = match &entry.action {
                MenuBarAction::Submenu(children) if has_supported_action(children) => {
                    Action::MenuBranch(index)
                }
                MenuBarAction::System(request) => Action::System(*request),
                MenuBarAction::Fullscreen(enabled) => Action::Fullscreen(*enabled),
                MenuBarAction::WaveEnabled(enabled) => Action::WaveEnabled(*enabled),
                MenuBarAction::Version => Action::Version,
                MenuBarAction::TextSpeed(_) | MenuBarAction::Other(_) => {
                    Action::TextSpeed(entry.action.text_speed()?)
                }
                MenuBarAction::Submenu(_) => return None,
            };
            Some((entry.caption.clone(), action))
        });
        let mut menu = Self::new(items, if path.is_empty() { "Resume" } else { "Back" });
        menu.bar_path = Some(path);
        Some(menu)
    }

    pub fn history(pages: &std::collections::VecDeque<String>, index: usize) -> Self {
        let mut items = Vec::new();
        if index > 0 {
            items.push(("Earlier".into(), Action::History(index - 1)));
        }
        if index + 1 < pages.len() {
            items.push(("Later".into(), Action::History(index + 1)));
        }
        let mut panel = Self::new(items, "Back");
        panel.body = Some(
            pages
                .get(index)
                .cloned()
                .unwrap_or_else(|| "No dialogue yet".into()),
        );
        panel
    }

    pub fn slots(saves: &Saves, saving: bool) -> Self {
        Self::new(
            (1..=SLOT_COUNT).map(|slot| {
                let status = if saves.has_slot(slot) {
                    "Saved"
                } else {
                    "Empty"
                };
                let verb = if saving { "Save" } else { "Load" };
                let action = if saving {
                    Action::SaveSlot(slot)
                } else {
                    Action::LoadSlot(slot)
                };
                (format!("{verb} {slot}  ·  {status}"), action)
            }),
            "Back",
        )
    }

    pub fn move_selection(&mut self, backwards: bool) {
        let len = self.labels.len();
        self.selected = if backwards {
            (self.selected + len - 1) % len
        } else {
            (self.selected + 1) % len
        };
    }

    pub fn action(&self, index: usize) -> Option<Action> {
        self.actions.get(index).copied()
    }
}

fn has_supported_action(entries: &[MenuBarEntry]) -> bool {
    entries.iter().any(|entry| match &entry.action {
        MenuBarAction::Submenu(children) => has_supported_action(children),
        MenuBarAction::Other(_) => entry.action.text_speed().is_some(),
        _ => true,
    })
}
