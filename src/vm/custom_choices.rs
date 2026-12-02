// SPDX-License-Identifier: LGPL-2.1-only

use serde::{Deserialize, Serialize};

use super::{ChoiceSound, Exec, TextDirection, Vm, translate};
use crate::script::strip_display_marker;

/// A text button with a script-supplied position and ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextChoiceButton {
    pub caption: String,
    #[serde(skip)]
    pub(crate) translation: Option<String>,
    pub position: [i32; 2],
    pub font_size: [u16; 2],
    pub hovered: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    colors: Option<[[u8; 3]; 2]>,
    #[serde(default)]
    pub direction: TextDirection,
}

impl TextChoiceButton {
    /// Text color for the button's current hover state.
    pub fn label_color(&self) -> [u8; 3] {
        let colors = self.colors.unwrap_or([[255; 3], [204; 3]]);
        colors[usize::from(!self.hovered)]
    }

    pub fn presentation_caption(&self) -> &str {
        self.translation
            .as_deref()
            .unwrap_or_else(|| strip_display_marker(&self.caption))
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct CustomChoice {
    pub caption: String,
    pub target: usize,
}

impl Vm<'_> {
    pub(super) fn begin_custom_choice(&mut self, args: &[&str], now_ms: u64) -> Exec {
        if args.is_empty() || !args.len().is_multiple_of(2) {
            return Err("csel expects text and label pairs".into());
        }
        let routine = self.label("*customsel")?;
        let choices = args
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
        if self.saving_allowed && self.save_checkpoint.is_none() {
            self.capture_save_checkpoint(now_ms, self.pc - 1)
                .map_err(|error| error.to_string())?;
        }
        self.saving_allowed = false;
        self.page_save_point_pending = false;
        self.custom_choices = choices;
        self.choice_buttons.clear();
        self.scene.choice_buttons.clear();
        self.scene.text_window_visible = true;
        self.play_choice_sound(ChoiceSound::Open);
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
            translation: translate(self.translator.as_ref(), &choice.caption),
            caption: choice.caption.clone(),
            position: [self.number_expr(args[2])?, self.number_expr(args[3])?],
            font_size: self.text_font_size(),
            hovered: false,
            colors: self.scene.choice_colors,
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
        self.scene.source_cursor()
    }
}
