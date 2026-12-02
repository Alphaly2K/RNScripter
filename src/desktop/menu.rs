// SPDX-License-Identifier: LGPL-2.1-only

pub use rnscripter::host_menu::MenuConfirmation as Confirmation;
use rnscripter::host_menu::{MenuAction, MenuModal};
use rnscripter::{
    ClickMode, MenuBarAction, MenuBarEntry, MenuItem, MenuSelectColors, MenuSound, SaveMenu,
    SystemRequest, TextSpeed,
};

use crate::saves::Saves;

#[derive(Clone, Copy)]
pub enum Action {
    Confirm(Confirmation),
    Confirmed(Confirmation),
    Answer(bool),
    ScriptSave(usize),
    ScriptLoad(usize),
    EmptySlot,
    SlotPage { saving: bool, page: usize },
    System(SystemRequest),
    History(usize),
    MenuBranch(usize),
    WaveEnabled(bool),
    WaveVolume(i8),
    FontPage(usize),
    SetFont(Option<usize>),
    TextSpeed(TextSpeed),
    ClickMode(ClickMode),
    Version,
    Back,
}

pub struct Menu {
    pub labels: Vec<String>,
    actions: Vec<Action>,
    pub selected: usize,
    pub body: Option<String>,
    pub body_color: [u8; 3],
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
            body_color: [255; 3],
            bar_path: None,
            back_to_bar: None,
        }
    }

    fn from_modal(modal: MenuModal) -> Self {
        Self::from_modal_entries(modal, &[])
    }

    fn from_modal_entries(modal: MenuModal, entries: &[MenuBarEntry]) -> Self {
        let (labels, actions) = modal
            .labels()
            .iter()
            .enumerate()
            .filter_map(|(index, label)| {
                let action = match modal.action(index)? {
                    MenuAction::System(request) => Action::System(request),
                    MenuAction::ScriptEntry(index) => {
                        bar_action(&entries.get(index)?.action, index)?
                    }
                    MenuAction::SlotPage { saving, page } => Action::SlotPage { saving, page },
                    MenuAction::EmptySlot => Action::EmptySlot,
                    MenuAction::History(index) => Action::History(index),
                    MenuAction::Confirm(action) => Action::Confirm(action),
                    MenuAction::Confirmed(action) => Action::Confirmed(action),
                    MenuAction::Answer(answer) => Action::Answer(answer),
                    MenuAction::Back => Action::Back,
                };
                Some((label.clone(), action))
            })
            .unzip();
        Self {
            labels,
            actions,
            selected: modal.selected(),
            body: modal.body().or_else(|| modal.title()).map(str::to_owned),
            body_color: [255; 3],
            bar_path: None,
            back_to_bar: None,
        }
    }

    pub fn system(items: &[MenuItem], saving_allowed: bool) -> Self {
        Self::from_modal(MenuModal::system(items, saving_allowed))
    }

    pub fn bar(mut entries: &[MenuBarEntry], path: Vec<usize>) -> Option<Self> {
        for &index in &path {
            let MenuBarAction::Submenu(children) = &entries.get(index)?.action else {
                return None;
            };
            entries = children;
        }
        let rows = entries
            .iter()
            .enumerate()
            .filter(|(index, entry)| bar_action(&entry.action, *index).is_some())
            .map(|(index, entry)| (index, entry.caption.as_str()));
        let modal = MenuModal::script_entries(rows, path.is_empty());
        let mut menu = Self::from_modal_entries(modal, entries);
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
        color: [u8; 3],
    ) -> Self {
        let mut menu = Self::from_modal(MenuModal::history(pages, index));
        menu.body_color = color;
        menu
    }

    pub fn slots(saves: &Saves, saving: bool, settings: &SaveMenu, page: usize) -> Self {
        Self::from_modal(MenuModal::slots(saving, settings, page, |slot| {
            saves.has_slot(slot)
        }))
    }

    pub fn confirm(action: Confirmation) -> Self {
        Self::from_modal(MenuModal::confirm(action))
    }

    pub fn script_confirmation(title: &str, text: &str, yes_no: bool) -> Self {
        let mut menu = Self::from_modal(MenuModal::script_confirmation(title, text, yes_no));
        if !title.is_empty() && !text.is_empty() {
            menu.body = Some(format!("{title}\n{text}"));
        }
        menu
    }

    pub fn back_action(&self) -> Action {
        self.actions.last().copied().unwrap_or(Action::Back)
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
            Action::Confirmed(_) | Action::Answer(true) => MenuSound::Yes,
            Action::Answer(false) => MenuSound::No,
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
        MenuBarAction::Fullscreen(enabled) => Action::System(SystemRequest::Fullscreen(*enabled)),
        MenuBarAction::WaveEnabled(enabled) => Action::WaveEnabled(*enabled),
        MenuBarAction::Version => Action::Version,
        MenuBarAction::WaveVolume => Action::WaveVolume(0),
        MenuBarAction::Font => Action::FontPage(0),
        MenuBarAction::Other(command) if command == "DWAVEVOLUME" => Action::WaveVolume(0),
        MenuBarAction::Other(command) if command == "FONT" => Action::FontPage(0),
        MenuBarAction::ClickMode(mode) => Action::ClickMode(*mode),
        MenuBarAction::TextSpeed(_) | MenuBarAction::Other(_) => {
            if let Some(mode) = action.click_mode() {
                Action::ClickMode(mode)
            } else {
                Action::TextSpeed(action.text_speed()?)
            }
        }
    })
}
