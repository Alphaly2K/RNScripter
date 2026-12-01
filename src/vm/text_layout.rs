// SPDX-License-Identifier: LGPL-2.1-only

use serde::{Deserialize, Serialize};

use super::{DialogueLink, Scene, TextWindow};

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
    pub link: Option<DialogueLink>,
    /// Advance in pixels along the current writing direction.
    pub advance: i32,
}

fn character_cells(ch: char) -> i64 {
    if ch.is_ascii() || ('\u{ff61}'..='\u{ff9f}').contains(&ch) {
        1
    } else {
        2
    }
}

impl Scene {
    /// Visit the positioned dialogue glyphs and return the next cursor. Returns
    /// the logical cursor without emitting glyphs if there is no text window.
    pub fn position_dialogue<E>(
        &self,
        mut visit: impl FnMut(DialogueGlyph<'_>) -> Result<(), E>,
    ) -> Result<[i32; 2], E> {
        let Some(window) = &self.text_window else {
            return Ok(self.text_cursor);
        };
        window.position_annotated_text(
            &self.text,
            self.text_cursor,
            self.text_direction,
            &self.ruby_spans,
            |index, mut glyph| {
                glyph.link = self.text_buttons.link_at(index);
                visit(glyph)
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
        self.position_annotated_text(text, initial_cursor, direction, &[], |_, glyph| {
            visit(glyph.character, glyph.origin)
        })
    }

    fn position_annotated_text<E>(
        &self,
        text: &str,
        initial_cursor: [i32; 2],
        direction: TextDirection,
        annotations: &[RubySpan],
        mut visit: impl FnMut(usize, DialogueGlyph<'_>) -> Result<(), E>,
    ) -> Result<[i32; 2], E> {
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
        let limit = i64::from(self.grid[inline].max(1)) * pitch[inline] * 2;
        let next_line = |cursor: &mut [i64; 2]| {
            cursor[inline] = 0;
            let step = if direction == TextDirection::Vertical {
                -2
            } else {
                2
            };
            cursor[block] = cursor[block].saturating_add(step * pitch[block]);
        };
        let position = |cursor: [i64; 2]| {
            [0, 1].map(|axis| {
                (i64::from(self.origin[axis]) + cursor[axis] / 2)
                    .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
            })
        };
        let pixels = |advance: i64| (advance / 2).clamp(1, i64::from(i32::MAX)) as i32;
        let mut chars = text.char_indices().peekable();
        let mut annotations = annotations.iter().peekable();
        while let Some((index, ch)) = chars.next() {
            if ch == '\n' {
                next_line(&mut cursor);
                continue;
            }
            let annotation = annotations
                .next_if(|span| span.start == index)
                .and_then(|span| {
                    text.get(span.start..span.end)
                        .filter(|base| !base.is_empty())
                        .map(|base| (span, base))
                });
            let Some((span, base)) = annotation else {
                let advance = pitch[inline] * character_cells(ch);
                if cursor[inline].saturating_add(advance) > limit {
                    next_line(&mut cursor);
                }
                visit(
                    index,
                    DialogueGlyph {
                        character: ch,
                        origin: position(cursor),
                        size: self.font_size,
                        font: None,
                        link: None,
                        advance: pixels(advance),
                    },
                )?;
                cursor[inline] = cursor[inline].saturating_add(advance);
                continue;
            };
            let ruby_size = [0, 1].map(|axis| {
                let size = span.style.size[axis];
                if size == -1 {
                    self.font_size[axis] / 2
                } else {
                    size
                }
                .clamp(1, 256)
            });
            let body_width = width(base, pitch[inline]);
            let ruby_pitch = i64::from(ruby_size[inline]);
            let ruby_width = width(&span.reading, ruby_pitch);
            let run_width = body_width.max(ruby_width);
            if cursor[inline] != 0 && cursor[inline].saturating_add(run_width) > limit {
                next_line(&mut cursor);
            }
            let mut body = cursor;
            body[inline] = body[inline].saturating_add((run_width - body_width) / 2);
            for ch in base.chars() {
                let advance = pitch[inline] * character_cells(ch);
                visit(
                    index,
                    DialogueGlyph {
                        character: ch,
                        origin: position(body),
                        size: self.font_size,
                        font: None,
                        link: None,
                        advance: pixels(advance),
                    },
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
            for ch in span.reading.chars() {
                let advance = ruby_pitch * character_cells(ch) + extra;
                visit(
                    index,
                    DialogueGlyph {
                        character: ch,
                        origin: position(ruby),
                        size: ruby_size,
                        font: span.style.font.as_deref(),
                        link: None,
                        advance: pixels(advance),
                    },
                )?;
                ruby[inline] = ruby[inline].saturating_add(advance);
            }
            cursor[inline] = cursor[inline].saturating_add(run_width);
            while chars.next_if(|(index, _)| *index < span.end).is_some() {}
        }
        if cursor[inline] >= limit {
            next_line(&mut cursor);
        }
        Ok(position(cursor))
    }
}

fn width(text: &str, pitch: i64) -> i64 {
    text.chars()
        .map(character_cells)
        .sum::<i64>()
        .saturating_mul(pitch)
}
