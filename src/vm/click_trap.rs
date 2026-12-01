// SPDX-License-Identifier: LGPL-2.1-only

use super::*;

// The trap belongs to the running session. Loading a slot does not rewind it.
#[derive(Default)]
pub(super) struct ClickTrap {
    target: Option<String>,
    buttons: [bool; 2],
    stopped: bool,
    pending: bool,
}

impl Vm<'_> {
    pub(super) fn configure_click_trap(&mut self, name: &str, args: &[&str]) -> Exec {
        count(args, 1, 1)?;
        let buttons = [name != "r_trap", name != "trap"];
        let pending = self.click_trap.pending;
        match args[0].to_ascii_lowercase().as_str() {
            "off" => {
                self.click_trap.buttons = [false; 2];
                self.click_trap.stopped = false;
                self.click_trap.pending = false;
            }
            "stop" => {
                self.click_trap.buttons = buttons;
                self.click_trap.stopped = true;
                self.click_trap.pending = false;
            }
            "resume" => {
                self.click_trap.buttons = buttons;
                self.click_trap.stopped = false;
                self.click_trap.pending = false;
                if pending {
                    self.jump_click_trap();
                }
            }
            _ => {
                let target = self.label_name(args[0])?;
                if !self.program.labels.contains_key(&target) {
                    return Err(format!("unknown label *{target}"));
                }
                self.click_trap = ClickTrap {
                    target: Some(target),
                    buttons,
                    stopped: false,
                    pending: false,
                };
            }
        }
        Ok(())
    }

    /// Offer a physical left or right activation before normal Host input routing.
    /// Returns true if the trap jumped and discarded the current wait. A suspended
    /// trap remembers a matching activation and leaves the original event available.
    pub fn trigger_click_trap(&mut self, right: bool) -> bool {
        if self.fault.is_some()
            || self.auto_mode
            || !self.click_trap.buttons[usize::from(right)]
            || self.click_trap.target.is_none()
        {
            return false;
        }
        let eligible = match self.pause {
            Some(Pause::Advance { dialogue, .. }) => !dialogue || self.autoclick_ms.is_some(),
            Some(Pause::LeftOrRightClick | Pause::RevealText { .. } | Pause::Timer { .. }) => true,
            _ => false,
        };
        if !eligible {
            return false;
        }
        if self.click_trap.stopped {
            self.click_trap.pending = true;
            return false;
        }
        self.jump_click_trap()
    }

    fn jump_click_trap(&mut self) -> bool {
        let Some(target) = self
            .click_trap
            .target
            .as_ref()
            .and_then(|label| self.program.labels.get(label))
            .copied()
        else {
            return false;
        };
        self.click_trap.buttons = [false; 2];
        self.click_trap.pending = false;
        self.pause = None;
        self.scene.effect = None;
        self.scene.shake = None;
        if let Some(visible_end) = self.scene.visible_text_end.take() {
            self.scene.text.truncate(visible_end);
            self.scene.ruby_spans.retain(|span| span.end <= visible_end);
            self.scene.text_buttons.discard_unrevealed(visible_end);
            self.scene
                .translation_spans
                .retain(|span| span.source.start < visible_end);
            if let Some(span) = self.scene.translation_spans.last_mut()
                && span.source.end > visible_end
            {
                span.source.end = visible_end;
                span.replacement = translate(
                    self.translator.as_ref(),
                    &self.scene.text[span.source.clone()],
                );
            }
        }
        self.deferred_click_text.remove(&self.calls.len());
        self.dialogue_continued = false;
        self.dialogue_characters = 0;
        self.fast_forwarding = false;
        self.stop_skip_pending = true;
        self.pc = target;
        true
    }
}
