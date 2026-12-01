// SPDX-License-Identifier: LGPL-2.1-only

use serde::{Deserialize, Serialize};

use super::{Exec, TextDirection, Vm};

/// A text button with a script-supplied position and ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextChoiceButton {
    pub caption: String,
    pub position: [i32; 2],
    pub font_size: [u16; 2],
    pub hovered: bool,
    #[serde(default)]
    pub direction: TextDirection,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct CustomChoice {
    pub caption: String,
    pub target: usize,
}

impl Vm<'_> {
    pub(super) fn begin_custom_choice(&mut self, args: &[&str]) -> Exec {
        if args.is_empty() || !args.len().is_multiple_of(2) {
            return Err("csel expects text and label pairs".into());
        }
        let routine = self.label("*customsel")?;
        self.custom_choices = args
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[caption, label]| {
                Ok(CustomChoice {
                    caption: self.string_expr(caption)?,
                    target: self.label(label)?,
                })
            })
            .collect::<Exec<_>>()?;
        self.choice_buttons.clear();
        self.scene.choice_buttons.clear();
        self.scene.text_window_visible = true;
        self.pc = routine;
        Ok(())
    }

    pub(super) fn custom_choice(&self, index: &str) -> Exec<Option<&CustomChoice>> {
        let index = self.number_expr(index)?;
        Ok(usize::try_from(index)
            .ok()
            .and_then(|index| self.custom_choices.get(index)))
    }

    pub(super) fn add_choice_button(&mut self, args: &[&str]) -> Exec {
        let Some(choice) = self.custom_choice(args[0])? else {
            return Ok(());
        };
        let id = self.number_expr(args[1])?;
        if id <= 0 || choice.caption.is_empty() {
            return Ok(());
        }
        let button = TextChoiceButton {
            caption: choice.caption.clone(),
            position: [self.number_expr(args[2])?, self.number_expr(args[3])?],
            font_size: self.text_font_size(),
            hovered: false,
            direction: self.scene.text_direction,
        };
        self.choice_buttons.insert(id, button);
        Ok(())
    }

    pub(super) fn text_font_size(&self) -> [u16; 2] {
        self.scene.text_window.as_ref().map_or([24; 2], |window| {
            window.font_size.map(|size| size.clamp(1, 256) as u16)
        })
    }

    pub(super) fn text_cursor_position(&self) -> [i32; 2] {
        let Some(window) = &self.scene.text_window else {
            return self.scene.text_cursor;
        };
        window
            .position_text(
                &self.scene.text,
                self.scene.text_cursor,
                self.scene.text_direction,
                |_, _| Ok::<(), std::convert::Infallible>(()),
            )
            .unwrap_or_else(|never| match never {})
    }
}
