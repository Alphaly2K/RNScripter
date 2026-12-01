// SPDX-License-Identifier: LGPL-2.1-only

use super::{Exec, Sprite};
use crate::image::{ImageSpec, ImageTransparency, TextImageSpec};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum LoopMode {
    Repeat,
    Once,
    PingPong,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Animation {
    durations_ms: Vec<u32>,
    mode: LoopMode,
    backward: bool,
    next_ms: Option<u64>,
}

impl Animation {
    pub fn start(raw: &str, now_ms: u64) -> Exec<Option<Self>> {
        if TextImageSpec::is_tagged(raw) {
            return Ok(None);
        }
        let Some((tag, _)) = raw.strip_prefix(':').and_then(|raw| raw.split_once(';')) else {
            return Ok(None);
        };
        if !tag.contains('/') {
            return Ok(None);
        }
        let spec = ImageSpec::parse(raw, ImageTransparency::KeyTopLeft)?;
        let Some(timing) = spec.timing else {
            return Ok(None);
        };
        let (duration, mode) = timing.rsplit_once(',').ok_or("missing image loop mode")?;
        let mode = match mode.trim() {
            "0" => LoopMode::Repeat,
            "1" => LoopMode::Once,
            "2" => LoopMode::PingPong,
            "3" => return Ok(None),
            _ => return Err("invalid image loop mode".into()),
        };
        let parse_duration = |value: &str| {
            value
                .trim()
                .parse::<u32>()
                .map_err(|_| "invalid image cell duration")
        };
        let duration = duration.trim();
        let durations_ms = if let Some(list) = duration
            .strip_prefix('<')
            .and_then(|value| value.strip_suffix('>'))
        {
            let values: Vec<_> = list
                .split(',')
                .map(parse_duration)
                .collect::<Result<_, _>>()?;
            if values.len() != usize::from(spec.cells) {
                return Err("image duration count must match its cell count".into());
            }
            values
        } else {
            vec![parse_duration(duration)?; usize::from(spec.cells)]
        };
        if spec.cells == 1 {
            return Ok(None);
        }
        Ok(Some(Self {
            next_ms: now_ms.checked_add(u64::from(durations_ms[0])),
            durations_ms,
            mode,
            backward: false,
        }))
    }

    fn advance(&mut self, cell: &mut u16, now_ms: u64) -> bool {
        let Some(mut deadline) = self.next_ms.filter(|&next| next <= now_ms) else {
            return false;
        };
        let previous = *cell;
        let last = (self.durations_ms.len() - 1) as u16;
        if self.mode != LoopMode::Once && !self.durations_ms.contains(&0) {
            let forward: u64 = self.durations_ms.iter().copied().map(u64::from).sum();
            let cycle = if self.mode == LoopMode::PingPong {
                forward * 2
                    - u64::from(self.durations_ms[0])
                    - u64::from(self.durations_ms[usize::from(last)])
            } else {
                forward
            };
            deadline = now_ms - (now_ms - deadline) % cycle;
        }
        self.next_ms = loop {
            *cell = match (self.mode, *cell, self.backward) {
                (LoopMode::Once, at, _) if at == last => break None,
                (LoopMode::Repeat, at, _) if at == last => 0,
                (LoopMode::PingPong, at, _) if at == last => {
                    self.backward = true;
                    last - 1
                }
                (LoopMode::PingPong, 0, true) => {
                    self.backward = false;
                    1
                }
                (_, at, true) => at - 1,
                (_, at, false) => at + 1,
            };
            let duration = self.durations_ms[usize::from(*cell)];
            if duration == 0 {
                break now_ms.checked_add(1);
            }
            let Some(next) = deadline.checked_add(u64::from(duration)) else {
                break None;
            };
            if next > now_ms {
                break Some(next);
            }
            deadline = next;
        };
        *cell != previous
    }

    fn capture(&mut self, cell: &mut u16, now_ms: u64) {
        self.advance(cell, now_ms);
        self.next_ms = self.next_ms.map(|next| next.saturating_sub(now_ms));
    }

    pub fn next_update(&self) -> Option<u64> {
        self.next_ms
    }

    pub fn rebase(&mut self, cell: u16, now_ms: u64) -> Exec {
        if self.durations_ms.len() < 2
            || usize::from(cell) >= self.durations_ms.len()
            || self.durations_ms.len() > usize::from(u16::MAX)
            || (self.backward && self.mode != LoopMode::PingPong)
        {
            return Err("invalid image animation state".into());
        }
        self.next_ms = self.next_ms.and_then(|delay| now_ms.checked_add(delay));
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct StandingAnimation {
    pub cell: u16,
    pub animation: Animation,
}

impl StandingAnimation {
    pub fn advance(&mut self, now_ms: u64) -> bool {
        self.animation.advance(&mut self.cell, now_ms)
    }

    pub fn capture(&mut self, now_ms: u64) {
        self.animation.capture(&mut self.cell, now_ms);
    }
}

impl Sprite {
    pub(super) fn advance_animation(&mut self, now_ms: u64) -> bool {
        self.visible
            && self
                .animation
                .as_mut()
                .is_some_and(|animation| animation.advance(&mut self.cell, now_ms))
    }

    pub(super) fn capture_animation(&mut self, now_ms: u64) {
        if let Some(animation) = &mut self.animation {
            animation.capture(&mut self.cell, now_ms);
        }
    }
}
