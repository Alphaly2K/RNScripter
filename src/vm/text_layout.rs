// SPDX-License-Identifier: LGPL-2.1-only

use serde::{Deserialize, Serialize};

use super::TextWindow;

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

fn character_cells(ch: char) -> i32 {
    if ch.is_ascii() || ('\u{ff61}'..='\u{ff9f}').contains(&ch) {
        1
    } else {
        2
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
        let inline = direction.inline_axis();
        let block = 1 - inline;
        let step = if direction == TextDirection::Vertical {
            -2
        } else {
            2
        };
        let mut cursor = initial_cursor.map(|cell| cell.saturating_mul(2));
        let pitch = [0, 1].map(|axis| {
            self.font_size[axis]
                .saturating_add(self.spacing[axis])
                .max(1)
        });
        let limit = self.grid[inline].saturating_mul(2).max(2);
        let position = |cursor: [i32; 2]| {
            [0, 1].map(|axis| {
                self.origin[axis].saturating_add(cursor[axis].saturating_mul(pitch[axis]) / 2)
            })
        };
        let next_line = |cursor: &mut [i32; 2]| {
            cursor[inline] = 0;
            cursor[block] = cursor[block].saturating_add(step);
        };
        for ch in text.chars() {
            if ch == '\n' {
                next_line(&mut cursor);
                continue;
            }
            let cells = character_cells(ch);
            if cursor[inline].saturating_add(cells) > limit {
                next_line(&mut cursor);
            }
            visit(ch, position(cursor))?;
            cursor[inline] = cursor[inline].saturating_add(cells);
        }
        if cursor[inline] >= limit {
            next_line(&mut cursor);
        }
        Ok(position(cursor))
    }
}
