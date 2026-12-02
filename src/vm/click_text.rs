// SPDX-License-Identifier: LGPL-2.1-only

use super::*;
use crate::script::{
    DialogueTiming, dialogue_color_prefix, dialogue_timing_prefix, text_button_prefix,
};

enum TextBreak<'a> {
    Click(&'a str),
    Timing(DialogueTiming, &'a str, &'a str),
    Color([u8; 3], &'a str),
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct ClickText {
    punctuation: String,
    page_threshold: i32,
}

impl ClickText {
    pub(super) fn new(punctuation: &str, page_threshold: i32) -> Self {
        Self {
            punctuation: punctuation.replace('`', ""),
            page_threshold,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.punctuation.is_empty()
    }

    pub(super) fn is_default(&self) -> bool {
        self.is_empty() && self.page_threshold == 0
    }

    pub(super) fn set_page_threshold(&mut self, threshold: i32) {
        self.page_threshold = threshold;
    }

    fn split<'a>(
        &self,
        mut text: &'a str,
        literal: bool,
        ruby: bool,
        explicit_wait: bool,
        legacy_waits: bool,
    ) -> (String, Option<TextBreak<'a>>) {
        let mut head = String::new();
        while let Some(ch) = text.chars().next() {
            let original = text;
            text = &text[ch.len_utf8()..];
            if !legacy_waits && explicit_wait_escape(original) {
                head.push_str(&original[..2]);
                text = &original[2..];
            } else if (ruby && ch == '(' || !literal && ch == '<')
                && let Some(tail) = if ch == '(' {
                    ruby_prefix(original).map(|(_, _, tail)| tail)
                } else {
                    text_button_prefix(original).map(|(_, _, tail)| tail)
                }
            {
                head.push_str(&original[..original.len() - tail.len()]);
                text = tail;
            } else if !literal
                && ch == '!'
                && let Some((timing, tail)) = dialogue_timing_prefix(original)
            {
                return (head, Some(TextBreak::Timing(timing, original, tail)));
            } else if !literal
                && ch == '#'
                && let Some((color, tail)) = dialogue_color_prefix(original)
            {
                return (
                    head,
                    Some(TextBreak::Color(
                        color,
                        tail.trim_start_matches([' ', '\t']),
                    )),
                );
            } else if ch == '_'
                && let Some(escaped) = text.chars().next()
                && self.punctuation.contains(escaped)
            {
                head.push(escaped);
                text = &text[escaped.len_utf8()..];
            } else {
                head.push(ch);
                if self.punctuation.contains(ch)
                    && !text
                        .chars()
                        .next()
                        .map_or(explicit_wait, |next| self.punctuation.contains(next))
                {
                    return (
                        head,
                        Some(TextBreak::Click(if literal {
                            text.trim_start_matches('\t')
                        } else {
                            text.trim_start_matches([' ', '\t'])
                        })),
                    );
                }
            }
        }
        (head, None)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct DeferredClickText {
    pub(super) address: usize,
    expanded: String,
    raw: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) linepage_wait: Option<TextWait>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) line_break: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) puttext: bool,
}

impl DeferredClickText {
    pub(super) fn after_pretext(address: usize, text: &str, literal: bool) -> Self {
        let (expanded, raw) = if literal {
            (text.to_owned(), String::new())
        } else {
            (String::new(), text.to_owned())
        };
        Self {
            address,
            expanded,
            raw,
            linepage_wait: None,
            line_break: false,
            puttext: false,
        }
    }

    pub(super) fn puttext(address: usize, text: String) -> Self {
        Self {
            address,
            expanded: text,
            raw: String::new(),
            linepage_wait: None,
            line_break: false,
            puttext: true,
        }
    }
}

impl Vm<'_> {
    pub(super) fn append_click_text(
        &mut self,
        text: &str,
        wait: TextWait,
        literal: bool,
        deferred: Option<DeferredClickText>,
        linepage_wait: Option<TextWait>,
        now_ms: u64,
    ) -> Exec<TextWait> {
        let deferred = match deferred {
            Some(text) if text.puttext => return Ok(self.append_puttext(&text.expanded)),
            rest => rest,
        };
        let (mut expanded, raw) = match deferred {
            Some(deferred) => (deferred.expanded, Cow::Owned(deferred.raw)),
            None if literal => (text.to_owned(), Cow::Borrowed("")),
            None => (String::new(), Cow::Borrowed(text)),
        };
        let mut raw = raw.as_ref();
        let start = self.scene.text.len();
        loop {
            let explicit_wait = raw.is_empty() && matches!(wait, TextWait::Click | TextWait::Page);
            let (head, tail) = self.click_text.split(
                &expanded,
                literal,
                self.scene.ruby_style.is_some() || !literal,
                explicit_wait,
                self.program.legacy_waits,
            );
            self.append_text(&head, literal);
            let resume = match tail {
                Some(TextBreak::Click(tail)) => Some((
                    tail,
                    self.click_text_wait_at(self.scene.last_dialogue_origin()),
                )),
                Some(TextBreak::Color(color, tail)) => {
                    self.scene.set_dialogue_color(color);
                    expanded = tail.to_owned();
                    continue;
                }
                Some(TextBreak::Timing(timing, original, tail)) => {
                    if self.scene.text.len() != start {
                        Some((original, TextWait::Continue))
                    } else {
                        match timing {
                            DialogueTiming::Speed(delay) => self.text_delay_ms = Some(delay),
                            DialogueTiming::Wait { millis, skippable }
                                if millis > 0
                                    && !self.fast_forwarding
                                    && self.click_mode != ClickMode::Page =>
                            {
                                self.pause = Some(Pause::Timer {
                                    until_ms: now_ms.saturating_add(u64::from(millis)),
                                    skippable,
                                });
                            }
                            DialogueTiming::Wait { .. } => {}
                        }
                        if self.pause.is_some() {
                            Some((tail, TextWait::Continue))
                        } else {
                            expanded = tail.to_owned();
                            continue;
                        }
                    }
                }
                None => None,
            };
            if let Some((tail, wait)) = resume {
                self.pc -= 1;
                self.deferred_click_text.insert(
                    self.calls.len(),
                    DeferredClickText {
                        address: self.pc,
                        expanded: tail.to_owned(),
                        raw: raw.to_owned(),
                        linepage_wait,
                        line_break: false,
                        puttext: false,
                    },
                );
                return Ok(wait);
            }
            if raw.is_empty() {
                return Ok(wait);
            }
            if let Some((fields, remaining)) = dialogue_assignment_prefix(raw) {
                self.assign_dialogue_variables(fields)?;
                raw = remaining;
            }
            let end = raw
                .match_indices('{')
                .find(|&(index, _)| dialogue_assignment_prefix(&raw[index..]).is_some())
                .map_or(raw.len(), |(index, _)| index);
            expanded = self.expand_text(&raw[..end])?;
            raw = &raw[end..];
        }
    }

    fn append_puttext(&mut self, text: &str) -> TextWait {
        let (marker, _) =
            crate::script::dialogue_wait_index(text, true, !self.program.legacy_waits);
        let part = marker.map_or(text, |index| &text[..index]);
        let (head, unfinished) = self.click_text.split(
            part,
            true,
            self.scene.ruby_style.is_some(),
            marker.is_some(),
            self.program.legacy_waits,
        );
        self.append_text(&head, true);
        let (wait, remaining) = if let Some(TextBreak::Click(tail)) = unfinished {
            (
                self.click_text_wait_at(self.scene.last_dialogue_origin()),
                Some(&text[part.len() - tail.len()..]),
            )
        } else if let Some(index) = marker {
            let rest = &text[index + 1..];
            if text.as_bytes()[index] == b'@' {
                (TextWait::Click, Some(rest))
            } else {
                (TextWait::Page, (!rest.is_empty()).then_some(rest))
            }
        } else {
            (TextWait::None, None)
        };
        if let Some(remaining) = remaining {
            self.pc -= 1;
            self.deferred_click_text.insert(
                self.calls.len(),
                DeferredClickText::puttext(self.pc, remaining.to_owned()),
            );
        }
        wait
    }

    pub(super) fn defer_line_break(&mut self) {
        self.pc -= 1;
        self.deferred_click_text.insert(
            self.calls.len(),
            DeferredClickText {
                address: self.pc,
                expanded: String::new(),
                raw: String::new(),
                linepage_wait: None,
                line_break: true,
                puttext: false,
            },
        );
    }

    pub(super) fn click_text_wait_at(&self, position: [i32; 2]) -> TextWait {
        let Some(window) = &self.scene.text_window else {
            return TextWait::Click;
        };
        let vertical = self.scene.text_direction == TextDirection::Vertical;
        let axis = 1 - self.scene.text_direction.inline_axis();
        let pitch = i64::from(
            window.font_size[axis]
                .saturating_add(window.spacing[axis])
                .max(1),
        );
        let line = (i64::from(position[axis]) - i64::from(window.origin[axis])) / pitch;
        let remaining = if vertical {
            line + 1
        } else {
            i64::from(window.grid[axis]) - line
        };
        if remaining <= i64::from(self.click_text.page_threshold) {
            TextWait::Page
        } else {
            TextWait::Click
        }
    }
}
