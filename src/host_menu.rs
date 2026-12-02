// SPDX-License-Identifier: LGPL-2.1-only

//! Host menu labels and actions for the script's system menu and save slots.

use std::{borrow::Cow, collections::BTreeMap};

use crate::script::strip_display_marker;
use crate::{MenuItem, MenuSound, SaveMenu, SystemRequest};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuConfirmation {
    Save(usize),
    Load(usize),
    Reset,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    System(SystemRequest),
    ScriptEntry(usize),
    SlotPage { saving: bool, page: usize },
    EmptySlot,
    History(usize),
    Confirm(MenuConfirmation),
    Confirmed(MenuConfirmation),
    Answer(bool),
    Back,
}

/// An open menu page. The Host presents it and handles the chosen action.
#[derive(Debug)]
pub struct MenuModal {
    labels: Vec<String>,
    source_labels: BTreeMap<usize, String>,
    actions: Vec<MenuAction>,
    title: Option<String>,
    body: Option<String>,
    selected: usize,
}

impl MenuModal {
    fn new(items: impl IntoIterator<Item = (String, MenuAction)>, back: &str) -> Self {
        let (labels, actions) = items
            .into_iter()
            .chain([(back.into(), MenuAction::Back)])
            .unzip();
        Self {
            labels,
            source_labels: BTreeMap::new(),
            actions,
            title: None,
            body: None,
            selected: 0,
        }
    }

    /// Show script-defined actions, or the desktop default actions when no menu is defined.
    pub fn system(items: &[MenuItem], saving_allowed: bool) -> Self {
        use SystemRequest::*;
        let fallback = [
            ("Save game", Save),
            ("Load game", Load),
            ("History", Lookback),
            ("Quit", End),
        ];
        let rows = if items.is_empty() {
            fallback.as_slice()
        } else {
            &[]
        };
        let actions = rows.iter().copied().chain(
            items
                .iter()
                .map(|item| (item.caption.as_str(), item.action)),
        );
        let mut menu = Self::new(
            actions
                .filter(|(_, request)| *request != Save || saving_allowed)
                .map(|(label, request)| (label.into(), MenuAction::System(request))),
            "Resume",
        );
        menu.strip_caption_markers();
        menu
    }

    /// Show supported entries from one level of a script menu. Identifiers refer to the original entries.
    pub fn script_entries<'a>(
        rows: impl IntoIterator<Item = (usize, &'a str)>,
        root: bool,
    ) -> Self {
        let mut menu = Self::new(
            rows.into_iter()
                .map(|(index, label)| (label.to_owned(), MenuAction::ScriptEntry(index))),
            if root { "Resume" } else { "Back" },
        );
        menu.strip_caption_markers();
        menu
    }

    fn strip_caption_markers(&mut self) {
        for (index, label) in self.labels.iter_mut().enumerate() {
            let display = strip_display_marker(label);
            if display.len() != label.len() {
                let source = std::mem::replace(label, display.to_owned());
                self.source_labels.insert(index, source);
            }
        }
    }

    /// Show a zero-based page of one-based slots, using the Host's slot inventory.
    pub fn slots(
        saving: bool,
        settings: &SaveMenu,
        page: usize,
        mut has_slot: impl FnMut(usize) -> bool,
    ) -> Self {
        const PER_PAGE: usize = 9;
        let names = settings.names.as_ref();
        let default_label = if saving { "Save" } else { "Load" };
        let slot_label = names.map_or(default_label, |names| strip_display_marker(&names[2]));
        let count = usize::from(settings.slots);
        let last_page = count.saturating_sub(1) / PER_PAGE;
        let page = page.min(last_page);
        let first = page * PER_PAGE + 1;
        let last = (first + PER_PAGE - 1).min(count);
        let mut items: Vec<_> = (first..=last)
            .map(|slot| {
                let exists = has_slot(slot);
                let status = if exists { "Saved" } else { "Empty" };
                let action = if saving {
                    MenuAction::Confirm(MenuConfirmation::Save(slot))
                } else if exists {
                    MenuAction::Confirm(MenuConfirmation::Load(slot))
                } else {
                    MenuAction::EmptySlot
                };
                (format!("{slot_label} {slot}  ·  {status}"), action)
            })
            .collect();
        if page > 0 {
            items.push((
                "Previous page".into(),
                MenuAction::SlotPage {
                    saving,
                    page: page - 1,
                },
            ));
        }
        if page < last_page {
            items.push((
                "Next page".into(),
                MenuAction::SlotPage {
                    saving,
                    page: page + 1,
                },
            ));
        }
        let mut menu = Self::new(items, "Back");
        menu.title =
            names.map(|names| strip_display_marker(&names[usize::from(!saving)]).to_owned());
        menu
    }

    /// Show a script message and wait for acknowledgement.
    pub fn message(title: &str, text: &str) -> Self {
        let mut menu = Self::new([], "OK");
        menu.title = (!title.is_empty()).then(|| title.to_owned());
        menu.body = Some(text.to_owned());
        menu
    }

    /// Show a script confirmation with the negative response initially selected.
    pub fn script_confirmation(title: &str, text: &str, yes_no: bool) -> Self {
        let (accept, decline) = if yes_no {
            ("Yes", "No")
        } else {
            ("OK", "Cancel")
        };
        Self {
            labels: vec![accept.into(), decline.into()],
            source_labels: BTreeMap::new(),
            actions: vec![MenuAction::Answer(true), MenuAction::Answer(false)],
            title: (!title.is_empty()).then(|| title.to_owned()),
            body: Some(text.to_owned()),
            selected: 1,
        }
    }

    /// The action for Escape or a secondary click.
    pub fn back_action(&self) -> MenuAction {
        self.actions.last().copied().unwrap_or(MenuAction::Back)
    }

    /// Show one page of dialogue, indexed from the newest page.
    pub fn history<'a>(pages: impl Iterator<Item = Cow<'a, str>>, index: usize) -> Self {
        let mut pages = pages.skip(index);
        let page = pages.next();
        let mut items = Vec::new();
        if pages.next().is_some() {
            items.push(("Earlier".into(), MenuAction::History(index + 1)));
        }
        if index > 0 {
            items.push(("Later".into(), MenuAction::History(index - 1)));
        }
        let mut menu = Self::new(items, "Back");
        menu.body = Some(page.map_or_else(
            || "No dialogue yet".into(),
            |text| text.trim_end().to_owned(),
        ));
        menu
    }

    /// Ask for confirmation, with the negative response initially selected.
    pub fn confirm(action: MenuConfirmation) -> Self {
        let prompt = match action {
            MenuConfirmation::Save(slot) => format!("Save to slot {slot}?"),
            MenuConfirmation::Load(slot) => format!("Load slot {slot}?"),
            MenuConfirmation::Reset => "Return to the title?".into(),
            MenuConfirmation::Quit => "Quit the game?".into(),
        };
        let mut menu = Self::new([("Yes".into(), MenuAction::Confirmed(action))], "No");
        menu.title = Some(prompt);
        menu.selected = 1;
        menu
    }

    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    /// Return the original caption for a script system menu row.
    /// Other rows use their display label. An invalid index returns `None`.
    pub fn source_label(&self, index: usize) -> Option<&str> {
        self.source_labels
            .get(&index)
            .or_else(|| self.labels.get(index))
            .map(String::as_str)
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn body(&self) -> Option<&str> {
        self.body.as_deref()
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    /// Update focus if the row exists. Returns whether focus changed.
    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.labels.len() || index == self.selected {
            return false;
        }
        self.selected = index;
        true
    }

    /// Move focus by one row, wrapping at each end. Returns whether focus changed.
    pub fn move_selection(&mut self, backwards: bool) -> bool {
        let len = self.labels.len();
        let next = if backwards {
            (self.selected + len - 1) % len
        } else {
            (self.selected + 1) % len
        };
        self.select(next)
    }

    pub fn action(&self, index: usize) -> Option<MenuAction> {
        self.actions.get(index).copied()
    }

    /// The script sound to use for a selected action or for closing the modal with Back.
    pub fn activation_sound(&self, action: MenuAction) -> MenuSound {
        match action {
            MenuAction::Back if matches!(self.actions.first(), Some(MenuAction::Confirmed(_))) => {
                MenuSound::No
            }
            MenuAction::Back => MenuSound::Cancel,
            MenuAction::Confirmed(_) | MenuAction::Answer(true) => MenuSound::Yes,
            MenuAction::Answer(false) => MenuSound::No,
            MenuAction::EmptySlot => MenuSound::Unavailable,
            _ => MenuSound::Choose,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saveoff_does_not_replace_a_script_menu_with_default_actions() {
        let save_only = [MenuItem {
            caption: "Write progress".into(),
            action: SystemRequest::Save,
        }];
        let mut menu = MenuModal::system(&save_only, false);
        assert_eq!(menu.labels(), ["Resume"]);
        assert_eq!(menu.action(menu.selected()), Some(MenuAction::Back));
        assert!(!menu.move_selection(true));
    }

    #[test]
    fn later_load_page_resolves_slot_indices_and_defaults_confirmation_to_no() {
        let settings = SaveMenu {
            slots: 11,
            names: Some(["Record".into(), "Restore".into(), "Slot".into()]),
        };
        let menu = MenuModal::slots(false, &settings, 1, |slot| slot == 11);
        assert_eq!(menu.title(), Some("Restore"));
        assert_eq!(
            menu.labels(),
            [
                "Slot 10  ·  Empty",
                "Slot 11  ·  Saved",
                "Previous page",
                "Back"
            ]
        );
        assert_eq!(menu.action(0), Some(MenuAction::EmptySlot));
        assert_eq!(
            menu.action(2),
            Some(MenuAction::SlotPage {
                saving: false,
                page: 0
            })
        );
        let Some(MenuAction::Confirm(confirmation)) = menu.action(1) else {
            panic!("the occupied slot should request confirmation");
        };
        assert_eq!(confirmation, MenuConfirmation::Load(11));
        let mut menu = MenuModal::confirm(confirmation);
        assert_eq!(menu.action(menu.selected()), Some(MenuAction::Back));
        assert!(menu.move_selection(true));
        assert_eq!(
            menu.action(menu.selected()),
            Some(MenuAction::Confirmed(confirmation))
        );
    }
}
