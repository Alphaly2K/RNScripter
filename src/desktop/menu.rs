// SPDX-License-Identifier: LGPL-2.1-only

use rnscripter::{
    MenuBarAction, MenuBarEntry, MenuItem, MenuSelectColors, MenuSound, SaveMenu, SystemRequest,
    TextSpeed,
};

use crate::saves::Saves;

#[derive(Clone, Copy)]
pub enum Action {
    Confirm(Confirmation),
    Confirmed(Confirmation),
    ScriptSave(usize),
    ScriptLoad(usize),
    EmptySlot,
    SlotPage { saving: bool, page: usize },
    System(SystemRequest),
    History(usize),
    MenuBranch(usize),
    Fullscreen(bool),
    WaveEnabled(bool),
    WaveVolume(i8),
    FontPage(usize),
    SetFont(Option<usize>),
    TextSpeed(TextSpeed),
    Version,
    Back,
}

#[derive(Clone, Copy)]
pub enum Confirmation {
    Save(usize),
    Load(usize),
    Reset,
    Quit,
}

pub struct Menu {
    pub labels: Vec<String>,
    actions: Vec<Action>,
    pub selected: usize,
    pub body: Option<String>,
    pub bar_path: Option<Vec<usize>>,
    pub back_to_bar: Option<Vec<usize>>,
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
            back_to_bar: None,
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
            Some((entry.caption.clone(), bar_action(&entry.action, index)?))
        });
        let mut menu = Self::new(items, if path.is_empty() { "Resume" } else { "Back" });
        menu.bar_path = Some(path);
        Some(menu)
    }

    pub fn wave_volume(parent: Vec<usize>, percent: u8) -> Self {
        let mut menu = Self::new(
            [
                (
                    format!("Lower wave volume ({percent}%)"),
                    Action::WaveVolume(-10),
                ),
                (
                    format!("Raise wave volume ({percent}%)"),
                    Action::WaveVolume(10),
                ),
            ],
            "Back",
        );
        menu.back_to_bar = Some(parent);
        menu
    }

    pub fn fonts(parent: Vec<usize>, families: &[String], page: usize) -> Self {
        const PER_PAGE: usize = 8;
        let first = page * PER_PAGE;
        let mut items = vec![("Default font".into(), Action::SetFont(None))];
        items.extend(
            families
                .iter()
                .enumerate()
                .skip(first)
                .take(PER_PAGE)
                .map(|(index, family)| (family.clone(), Action::SetFont(Some(index)))),
        );
        if page > 0 {
            items.push(("Previous page".into(), Action::FontPage(page - 1)));
        }
        if first + PER_PAGE < families.len() {
            items.push(("Next page".into(), Action::FontPage(page + 1)));
        }
        let mut menu = Self::new(items, "Back");
        menu.back_to_bar = Some(parent);
        menu
    }

    pub fn history<'a>(
        pages: impl Iterator<Item = std::borrow::Cow<'a, str>>,
        index: usize,
    ) -> Self {
        let mut pages = pages.skip(index);
        let page = pages.next();
        let mut items = Vec::new();
        if pages.next().is_some() {
            items.push(("Earlier".into(), Action::History(index + 1)));
        }
        if index > 0 {
            items.push(("Later".into(), Action::History(index - 1)));
        }
        let mut panel = Self::new(items, "Back");
        panel.body = Some(page.map_or_else(
            || "No dialogue yet".into(),
            |text| text.trim_end().to_owned(),
        ));
        panel
    }

    pub fn slots(saves: &Saves, saving: bool, settings: &SaveMenu, page: usize) -> Self {
        const PER_PAGE: usize = 9;
        let names = settings.names.as_ref();
        let default_label = if saving { "Save" } else { "Load" };
        let slot_label = names.map_or(default_label, |names| names[2].as_str());
        let count = usize::from(settings.slots);
        let first = page * PER_PAGE + 1;
        let last = (first + PER_PAGE - 1).min(count);
        let mut items: Vec<_> = (first..=last)
            .map(|slot| {
                let exists = saves.has_slot(slot);
                let status = if exists { "Saved" } else { "Empty" };
                let action = if saving {
                    Action::Confirm(Confirmation::Save(slot))
                } else if exists {
                    Action::Confirm(Confirmation::Load(slot))
                } else {
                    Action::EmptySlot
                };
                (format!("{slot_label} {slot}  ·  {status}"), action)
            })
            .collect();
        if page > 0 {
            items.push((
                "Previous page".into(),
                Action::SlotPage {
                    saving,
                    page: page - 1,
                },
            ));
        }
        if last < count {
            items.push((
                "Next page".into(),
                Action::SlotPage {
                    saving,
                    page: page + 1,
                },
            ));
        }
        let mut menu = Self::new(items, "Back");
        menu.body = names.map(|names| names[usize::from(!saving)].clone());
        menu
    }

    pub fn confirm(action: Confirmation) -> Self {
        let prompt = match action {
            Confirmation::Save(slot) => format!("Save to slot {slot}?"),
            Confirmation::Load(slot) => format!("Load slot {slot}?"),
            Confirmation::Reset => "Return to the title?".into(),
            Confirmation::Quit => "Quit the game?".into(),
        };
        let mut menu = Self::new([("Yes".into(), Action::Confirmed(action))], "No");
        menu.body = Some(prompt);
        menu.selected = 1;
        menu
    }

    pub fn is_system(&self) -> bool {
        self.bar_path.is_none() && self.back_to_bar.is_none()
    }

    pub fn activation_sound(&self, action: Action) -> MenuSound {
        match action {
            Action::Back if matches!(self.actions.first(), Some(Action::Confirmed(_))) => {
                MenuSound::No
            }
            Action::Back => MenuSound::Cancel,
            Action::Confirmed(_) => MenuSound::Yes,
            Action::EmptySlot => MenuSound::Unavailable,
            _ => MenuSound::Choose,
        }
    }

    pub fn label_color(&self, colors: MenuSelectColors, index: usize) -> [u8; 3] {
        if matches!(self.actions[index], Action::EmptySlot) {
            colors.unavailable
        } else if index == self.selected {
            colors.selected
        } else {
            colors.normal
        }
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

fn bar_action(action: &MenuBarAction, index: usize) -> Option<Action> {
    Some(match action {
        MenuBarAction::Submenu(children) => {
            if !children
                .iter()
                .any(|entry| bar_action(&entry.action, 0).is_some())
            {
                return None;
            }
            Action::MenuBranch(index)
        }
        MenuBarAction::System(request) => Action::System(*request),
        MenuBarAction::Fullscreen(enabled) => Action::Fullscreen(*enabled),
        MenuBarAction::WaveEnabled(enabled) => Action::WaveEnabled(*enabled),
        MenuBarAction::Version => Action::Version,
        MenuBarAction::WaveVolume => Action::WaveVolume(0),
        MenuBarAction::Font => Action::FontPage(0),
        MenuBarAction::Other(command) if command == "DWAVEVOLUME" => Action::WaveVolume(0),
        MenuBarAction::Other(command) if command == "FONT" => Action::FontPage(0),
        MenuBarAction::TextSpeed(_) | MenuBarAction::Other(_) => {
            Action::TextSpeed(action.text_speed()?)
        }
    })
}
