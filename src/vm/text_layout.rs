// SPDX-License-Identifier: LGPL-2.1-only

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use super::{DialogueLink, Scene, TextWindow, default_dialogue_color, translation::TranslatedText};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextDirection {
    #[default]
    Horizontal,
    Vertical,
}

impl TextDirection {
    /// Horizontal dialogue advances along X, vertical dialogue along Y.
    pub fn inline_axis(self) -> usize {
        usize::from(self == Self::Vertical)
    }
}

/// Size and optional game asset for a ruby reading. A size of -1 uses half
/// the dialogue font size on that axis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct RubyStyle {
    pub size: [i32; 2],
    pub font: Option<String>,
}

impl Default for RubyStyle {
    fn default() -> Self {
        Self {
            size: [-1; 2],
            font: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct RubySpan {
    pub start: usize,
    pub end: usize,
    pub reading: String,
    pub style: RubyStyle,
}

/// A glyph positioned in script coordinates. The host resolves the font and
/// rasterizes it at the specified size.
#[derive(Debug, Clone, Copy)]
pub struct DialogueGlyph<'a> {
    pub character: char,
    pub origin: [i32; 2],
    pub size: [i32; 2],
    pub font: Option<&'a str>,
    /// Resolved RGB color, including any text button highlight.
    pub color: [u8; 3],
    pub link: Option<DialogueLink>,
    /// Advance in pixels along the current writing direction.
    pub advance: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct LineBreakRules {
    pub enabled: bool,
    custom: Option<[String; 2]>,
    // Changes affect future wraps, so retain their offsets when redrawing the page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    indents: Vec<(usize, i32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cursor_moves: Vec<CursorMove>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CursorMove {
    index: usize,
    cells: [i32; 2],
}

impl Default for LineBreakRules {
    fn default() -> Self {
        Self {
            enabled: true,
            custom: None,
            indents: Vec::new(),
            cursor_moves: Vec::new(),
        }
    }
}

impl LineBreakRules {
    const DEFAULT: [&str; 2] = ["」』）］｝、。，．・？！ヽヾゝゞ々ー", "「『（［｛"];

    pub fn set(&mut self, rules: [String; 2], append: bool) {
        if append {
            let current = self
                .custom
                .get_or_insert_with(|| Self::DEFAULT.map(str::to_owned));
            for (target, chars) in current.iter_mut().zip(rules) {
                target.push_str(&chars);
            }
        } else {
            self.custom = Some(rules);
        }
    }

    pub fn indent(&mut self, index: usize, cells: i32) {
        if self
            .indents
            .last()
            .is_some_and(|&(offset, _)| offset == index)
        {
            self.indents.pop();
        }
        if self.indents.last().map_or(0, |&(_, cells)| cells) != cells {
            self.indents.push((index, cells));
        }
    }

    pub fn locate(&mut self, index: usize, cells: [i32; 2]) {
        if cells == [-1; 2] {
            return;
        }
        if let Some(previous) = self.cursor_moves.last_mut()
            && previous.index == index
        {
            for (target, cell) in previous.cells.iter_mut().zip(cells) {
                if cell != -1 {
                    *target = cell;
                }
            }
        } else {
            self.cursor_moves.push(CursorMove { index, cells });
        }
    }

    pub fn clear_page(&mut self) {
        let cells = self.indents.last().map_or(0, |&(_, cells)| cells);
        self.reset_page();
        self.indent(0, cells);
    }

    pub fn reset_page(&mut self) {
        self.indents.clear();
        self.cursor_moves.clear();
    }

    pub fn valid_for_text(&self, text: &str) -> bool {
        self.indents
            .iter()
            .all(|&(index, cells)| cells >= 0 && text.is_char_boundary(index))
            && self.indents.windows(2).all(|pair| pair[0].0 < pair[1].0)
            && self
                .cursor_moves
                .iter()
                .all(|move_to| text.is_char_boundary(move_to.index))
            && self
                .cursor_moves
                .windows(2)
                .all(|pair| pair[0].index < pair[1].index)
    }

    fn for_translation(&self, text: &TranslatedText<'_>) -> Cow<'_, Self> {
        if self.indents.is_empty() && self.cursor_moves.is_empty() {
            return Cow::Borrowed(self);
        }
        let mut translated = self.clone();
        for (index, _) in &mut translated.indents {
            *index = text.display_offset(*index);
        }
        for move_to in &mut translated.cursor_moves {
            move_to.index = text.display_offset(move_to.index);
        }
        Cow::Owned(translated)
    }

    fn keeps_together(&self, previous: char, following: char) -> bool {
        let [start, end] = self
            .custom
            .as_ref()
            .map_or(Self::DEFAULT, |rules| rules.each_ref().map(String::as_str));
        self.enabled && following != '\n' && (end.contains(previous) || start.contains(following))
    }
}

#[derive(Clone, Copy)]
struct TextRun<'a> {
    index: usize,
    base: &'a str,
    advance: i64,
    ruby: Option<(&'a RubySpan, [i32; 2])>,
}

struct TextPositions {
    cursor: [i32; 2],
    next_line: [i32; 2],
}

fn character_cells(ch: char) -> i64 {
    if ch.is_ascii() || ('\u{ff61}'..='\u{ff9f}').contains(&ch) {
        1
    } else {
        2
    }
}

impl Scene {
    /// The portion of the current page revealed so far.
    pub fn visible_text(&self) -> &str {
        self.visible_text_end
            .and_then(|end| self.text.get(..end))
            .unwrap_or(&self.text)
    }

    /// The revealed dialogue with available Host translations applied.
    pub fn presentation_text(&self) -> Cow<'_, str> {
        TranslatedText::new(&self.text, &self.translation_spans).text(self.visible_text().len())
    }

    /// Whether the script hid the dialogue glyphs with `texthide`.
    pub fn dialogue_text_hidden(&self) -> bool {
        self.dialogue_text_hidden
    }

    /// Visit the positioned dialogue glyphs and return the next cursor. A hidden
    /// text layer or absent text window emits no glyphs.
    pub fn position_dialogue<E>(
        &self,
        mut visit: impl FnMut(DialogueGlyph<'_>) -> Result<(), E>,
    ) -> Result<[i32; 2], E> {
        let text = TranslatedText::new(&self.text, &self.translation_spans);
        let Some(window) = &self.text_window else {
            return Ok(self.text_cursor);
        };
        let mut visit = |glyph: DialogueGlyph<'_>| {
            if self.dialogue_text_hidden {
                Ok(())
            } else {
                visit(glyph)
            }
        };
        if !text.has_replacements() {
            return self
                .visit_dialogue(|glyph, _| visit(glyph))
                .map(|positions| positions.cursor);
        }
        let display_end = text.display_offset(self.visible_text().len());
        let display_text = text.text(self.text.len());
        let colors: Vec<_> = self
            .dialogue_colors
            .iter()
            .map(|(offset, color)| (text.display_offset(*offset), *color))
            .collect();
        let ruby_spans = self
            .ruby_spans
            .iter()
            .filter(|span| !text.replaces(span.start..span.end))
            .map(|span| RubySpan {
                start: text.display_offset(span.start),
                end: text.display_offset(span.end),
                reading: span.reading.clone(),
                style: span.style.clone(),
            })
            .collect::<Vec<_>>();
        window
            .position_annotated_text(
                &display_text,
                self.text_cursor,
                self.text_direction,
                &ruby_spans,
                &self.line_break_rules.for_translation(&text),
                |index, mut glyph, _| {
                    if index >= display_end {
                        return Ok(());
                    }
                    glyph.link = self.text_buttons.link_at(text.source_offset(index));
                    glyph.color = glyph
                        .link
                        .map_or_else(|| self.dialogue_color_at(&colors, index), |link| link.color);
                    visit(glyph)
                },
            )
            .map(|positions| positions.cursor)
    }

    pub(super) fn source_cursor(&self) -> [i32; 2] {
        self.visit_dialogue(|_, _| Ok::<(), std::convert::Infallible>(()))
            .unwrap_or_else(|never| match never {})
            .cursor
    }

    pub(super) fn next_dialogue_line(&self) -> [i32; 2] {
        self.visit_dialogue(|_, _| Ok::<(), std::convert::Infallible>(()))
            .unwrap_or_else(|never| match never {})
            .next_line
    }

    pub(super) fn last_dialogue_origin(&self) -> [i32; 2] {
        let mut last = self
            .text_window
            .as_ref()
            .map_or(self.text_cursor, |window| window.origin);
        self.visit_dialogue(|glyph, ruby| {
            if !ruby {
                last = glyph.origin;
            }
            Ok::<(), std::convert::Infallible>(())
        })
        .unwrap_or_else(|never| match never {});
        last
    }

    fn style_dialogue_glyph(&self, glyph: &mut DialogueGlyph<'_>, index: usize) {
        glyph.link = self.text_buttons.link_at(index);
        glyph.color = glyph.link.map_or_else(
            || self.dialogue_color_at(&self.dialogue_colors, index),
            |link| link.color,
        );
    }

    fn dialogue_color_at(&self, colors: &[(usize, [u8; 3])], index: usize) -> [u8; 3] {
        let end = colors.partition_point(|(offset, _)| *offset <= index);
        colors[..end]
            .last()
            .map_or(self.dialogue_color(), |entry| entry.1)
    }

    fn visit_dialogue<E>(
        &self,
        mut visit: impl FnMut(DialogueGlyph<'_>, bool) -> Result<(), E>,
    ) -> Result<TextPositions, E> {
        let Some(window) = &self.text_window else {
            return Ok(TextPositions {
                cursor: self.text_cursor,
                next_line: self.text_cursor,
            });
        };
        window.position_annotated_text(
            &self.text,
            self.text_cursor,
            self.text_direction,
            &self.ruby_spans,
            &self.line_break_rules,
            |index, mut glyph, ruby| {
                if self.visible_text_end.is_some_and(|end| index >= end) {
                    return Ok(());
                }
                self.style_dialogue_glyph(&mut glyph, index);
                visit(glyph, ruby)
            },
        )
    }
}

impl TextWindow {
    /// Visit each character at its logical position, then return the next cursor.
    /// The initial cursor uses whole cells while narrow characters advance by half a cell.
    pub fn position_text<E>(
        &self,
        text: &str,
        initial_cursor: [i32; 2],
        direction: TextDirection,
        mut visit: impl FnMut(char, [i32; 2]) -> Result<(), E>,
    ) -> Result<[i32; 2], E> {
        self.position_annotated_text(
            text,
            initial_cursor,
            direction,
            &[],
            &LineBreakRules::default(),
            |_, glyph, _| visit(glyph.character, glyph.origin),
        )
        .map(|positions| positions.cursor)
    }

    fn position_annotated_text<E>(
        &self,
        text: &str,
        initial_cursor: [i32; 2],
        direction: TextDirection,
        annotations: &[RubySpan],
        rules: &LineBreakRules,
        mut visit: impl FnMut(usize, DialogueGlyph<'_>, bool) -> Result<(), E>,
    ) -> Result<TextPositions, E> {
        let inline = direction.inline_axis();
        let block = 1 - inline;
        let pitch = [0, 1].map(|axis| {
            i64::from(
                self.font_size[axis]
                    .saturating_add(self.spacing[axis])
                    .max(1),
            )
        });
        // Half pixels preserve half-width advances at odd pitches.
        let mut cursor = [0, 1].map(|axis| i64::from(initial_cursor[axis]) * pitch[axis] * 2);
        let cells = self.grid[inline].max(1);
        let limit = i64::from(cells) * pitch[inline] * 2;
        let mut indents = rules.indents.iter().peekable();
        let mut indent = 0;
        let mut indent_at = |index| {
            while let Some(&(_, count)) = indents.next_if(|&&(offset, _)| offset <= index) {
                indent = i64::from(count.min(cells - 1)) * pitch[inline] * 2;
            }
            indent
        };
        let next_line = |cursor: &mut [i64; 2], indent| {
            cursor[inline] = indent;
            let step = if direction == TextDirection::Vertical {
                -2
            } else {
                2
            };
            cursor[block] = cursor[block].saturating_add(step * pitch[block]);
        };
        let relocate = |cursor: &mut [i64; 2], moves: &mut &[CursorMove], index| {
            let mut moved = false;
            while let Some((move_to, remaining)) = moves.split_first()
                && move_to.index <= index
            {
                for (axis, cell) in move_to.cells.into_iter().enumerate() {
                    if cell != -1 {
                        cursor[axis] = i64::from(cell) * pitch[axis] * 2;
                    }
                }
                *moves = remaining;
                moved = true;
            }
            moved
        };
        let position = |cursor: [i64; 2]| {
            [0, 1].map(|axis| {
                (i64::from(self.origin[axis]) + cursor[axis] / 2)
                    .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
            })
        };
        let pixels = |advance: i64| (advance / 2).clamp(1, i64::from(i32::MAX)) as i32;
        let mut spans = annotations.iter().peekable();
        let mut skip_until = 0;
        let mut runs = text.char_indices().filter_map(move |(index, ch)| {
            if index < skip_until {
                return None;
            }
            let span = spans.next_if(|span| span.start == index);
            if let Some((span, base)) = span.and_then(|span| {
                text.get(span.start..span.end)
                    .filter(|base| !base.is_empty())
                    .map(|base| (span, base))
            }) {
                skip_until = span.end;
                let size = [0, 1].map(|axis| {
                    let size = span.style.size[axis];
                    if size == -1 {
                        self.font_size[axis] / 2
                    } else {
                        size
                    }
                    .clamp(1, 256)
                });
                return Some(TextRun {
                    index,
                    base,
                    advance: width(base, pitch[inline])
                        .max(width(&span.reading, i64::from(size[inline]))),
                    ruby: Some((span, size)),
                });
            }
            Some(TextRun {
                index,
                base: &text[index..index + ch.len_utf8()],
                advance: pitch[inline] * character_cells(ch),
                ruby: None,
            })
        });
        let mut moves = rules.cursor_moves.as_slice();
        let mut protected_until = 0;
        let mut line_start = 0;
        while let Some(TextRun {
            index,
            base,
            advance: run_width,
            ruby,
        }) = runs.next()
        {
            let indent = indent_at(index);
            if relocate(&mut cursor, &mut moves, index) {
                line_start = 0;
            }
            if base == "\n" {
                next_line(&mut cursor, 0);
                line_start = 0;
                continue;
            }
            if index >= protected_until {
                let mut group_width = run_width;
                if rules.enabled {
                    let available = limit - indent.min(cursor[inline].max(0));
                    let mut last = base.chars().next_back().expect("nonempty text run");
                    for next in runs.clone() {
                        let first = next.base.chars().next().expect("nonempty text run");
                        let total = group_width.saturating_add(next.advance);
                        if total > available
                            || !rules.keeps_together(last, first)
                            || moves
                                .first()
                                .is_some_and(|move_to| move_to.index <= next.index)
                        {
                            break;
                        }
                        group_width = total;
                        last = next.base.chars().next_back().expect("nonempty text run");
                        protected_until = next.index + next.base.len();
                    }
                }
                if cursor[inline] != line_start
                    && cursor[inline].saturating_add(group_width) > limit
                {
                    next_line(&mut cursor, indent);
                    line_start = indent;
                }
            }
            let Some((span, ruby_size)) = ruby else {
                let character = base.chars().next().expect("nonempty text run");
                visit(
                    index,
                    DialogueGlyph {
                        character,
                        origin: position(cursor),
                        size: self.font_size,
                        font: None,
                        color: default_dialogue_color(),
                        link: None,
                        advance: pixels(run_width),
                    },
                    false,
                )?;
                cursor[inline] = cursor[inline].saturating_add(run_width);
                continue;
            };
            let body_width = width(base, pitch[inline]);
            let ruby_pitch = i64::from(ruby_size[inline]);
            let ruby_width = width(&span.reading, ruby_pitch);
            let mut body = cursor;
            body[inline] = body[inline].saturating_add((run_width - body_width) / 2);
            for (offset, ch) in base.char_indices() {
                let advance = pitch[inline] * character_cells(ch);
                visit(
                    index + offset,
                    DialogueGlyph {
                        character: ch,
                        origin: position(body),
                        size: self.font_size,
                        font: None,
                        color: default_dialogue_color(),
                        link: None,
                        advance: pixels(advance),
                    },
                    false,
                )?;
                body[inline] = body[inline].saturating_add(advance);
            }
            let mut ruby = cursor;
            let offset = if direction == TextDirection::Horizontal {
                -ruby_size[1]
            } else {
                self.font_size[0]
            };
            ruby[block] = ruby[block].saturating_add(i64::from(offset) * 2);
            let count = span.reading.chars().count() as i64;
            let extra = (run_width - ruby_width) / count;
            ruby[inline] = ruby[inline].saturating_add(extra / 2);
            let last_base = index
                + base
                    .char_indices()
                    .next_back()
                    .map_or(0, |(offset, _)| offset);
            for ch in span.reading.chars() {
                let advance = ruby_pitch * character_cells(ch) + extra;
                visit(
                    last_base,
                    DialogueGlyph {
                        character: ch,
                        origin: position(ruby),
                        size: ruby_size,
                        font: span.style.font.as_deref(),
                        color: default_dialogue_color(),
                        link: None,
                        advance: pixels(advance),
                    },
                    true,
                )?;
                ruby[inline] = ruby[inline].saturating_add(advance);
            }
            cursor[inline] = cursor[inline].saturating_add(run_width);
        }
        relocate(&mut cursor, &mut moves, text.len());
        let mut following_line = cursor;
        next_line(&mut following_line, 0);
        if cursor[inline] >= limit {
            cursor = following_line;
            cursor[inline] = indent_at(text.len());
        }
        Ok(TextPositions {
            cursor: position(cursor),
            next_line: position(following_line),
        })
    }
}

fn width(text: &str, pitch: i64) -> i64 {
    text.chars()
        .map(character_cells)
        .sum::<i64>()
        .saturating_mul(pitch)
}
