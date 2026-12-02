// SPDX-License-Identifier: LGPL-2.1-only

use std::ops::Range;

use serde::{Deserialize, Serialize};

use super::{Background, Exec, Scene, Vm};
use crate::script::text_button_prefix;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialogueLink {
    pub id: i32,
    pub color: [u8; 3],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct TextButton {
    id: i32,
    start: usize,
    end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct TextButtons {
    links: Vec<TextButton>,
    colors: [[u8; 3]; 2],
    next_id: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start_id: Option<i32>,
    enabled: bool,
    #[serde(default)]
    skip_next_wait: bool,
    highlight: Option<i32>,
}

impl Default for TextButtons {
    fn default() -> Self {
        Self {
            links: Vec::new(),
            colors: [[255, 255, 0], [0, 255, 255]],
            next_id: 1,
            start_id: Some(1),
            enabled: false,
            skip_next_wait: false,
            highlight: None,
        }
    }
}

impl TextButtons {
    pub(super) fn enable(&mut self, enabled: bool) {
        self.enabled = enabled;
        if enabled {
            self.highlight = None;
        }
    }

    pub(super) fn skip_next_wait(&mut self, skip: bool) {
        self.skip_next_wait = skip;
    }

    pub(super) fn begin_wait(&mut self, window_visible: bool) {
        let skip = std::mem::take(&mut self.skip_next_wait);
        self.enable(window_visible && !skip);
    }

    pub(super) fn discard_unrevealed(&mut self, visible_end: usize) {
        self.links.retain(|link| link.end <= visible_end);
        self.highlight(self.highlight);
    }

    pub(super) fn clear_page(&mut self) {
        // Older snapshots only stored the current counter.
        if let Some(start) = self.start_id {
            self.next_id = start;
        }
        self.links.clear();
        self.enable(false);
        self.highlight(None);
    }

    pub(super) fn any_enabled(&self, mut condition: impl FnMut(i32) -> bool) -> bool {
        self.enabled && self.links.iter().any(|button| condition(button.id))
    }

    pub(super) fn accepts(&self, id: i32) -> bool {
        self.enabled && self.contains(id)
    }

    pub(super) fn contains(&self, id: i32) -> bool {
        self.links.iter().any(|button| button.id == id)
    }

    pub(super) fn highlight(&mut self, id: Option<i32>) {
        self.highlight = id.filter(|&id| self.accepts(id));
    }

    pub(super) fn ranges_from(&self, start: usize) -> impl Iterator<Item = Range<usize>> + '_ {
        let index = self.links.partition_point(|link| link.start < start);
        self.links[index..].iter().map(|link| link.start..link.end)
    }

    pub(super) fn link_at(&self, index: usize) -> Option<DialogueLink> {
        let slot = self.links.partition_point(|link| link.end <= index);
        let link = self.links.get(slot).filter(|link| link.start <= index)?;
        Some(DialogueLink {
            id: link.id,
            color: self.colors[usize::from(self.highlight == Some(link.id))],
        })
    }
}

impl Scene {
    /// Whether the links emitted by `position_dialogue` can receive clicks.
    pub fn text_buttons_enabled(&self) -> bool {
        self.text_window_visible
            && !self.dialogue_text_hidden
            && self.text_buttons.enabled
            && !self.text_buttons.links.is_empty()
    }
}

impl Vm<'_> {
    pub(super) fn append_dialogue(&mut self, mut text: &str) {
        while let Some(start) = text.find('<') {
            self.append_annotated_text(&text[..start]);
            text = &text[start..];
            let Some((id, caption, remaining)) = text_button_prefix(text) else {
                self.scene.text.push('<');
                text = &text[1..];
                continue;
            };
            let start = self.scene.text.len();
            self.append_annotated_text(caption);
            let end = self.scene.text.len();
            let state = &mut self.scene.text_buttons;
            let id = id.unwrap_or_else(|| {
                let next = state.next_id;
                state.next_id = next.saturating_add(1);
                next
            });
            if id > 0 && start < end {
                state.links.push(TextButton { id, start, end });
            }
            text = remaining;
        }
        self.append_annotated_text(text);
    }

    pub(super) fn text_button_colors(&mut self, args: &[&str]) -> Exec {
        let mut colors = [[0; 3]; 2];
        for (color, argument) in colors.iter_mut().zip(args) {
            let Background::Color(value) = self.background(argument)? else {
                return Err("linkcolor expects two colors".into());
            };
            *color = value;
        }
        self.scene.text_buttons.colors = colors;
        Ok(())
    }

    pub(super) fn text_button_start(&mut self, id: i32) {
        let id = id.max(1);
        let buttons = &mut self.scene.text_buttons;
        buttons.start_id = Some(id);
        buttons.next_id = id;
    }

    pub(super) fn text_button_caption(&self, id: i32) -> &str {
        self.scene
            .text_buttons
            .links
            .iter()
            .find(|link| link.id == id)
            .and_then(|link| self.scene.text.get(link.start..link.end))
            .unwrap_or_default()
    }
}
