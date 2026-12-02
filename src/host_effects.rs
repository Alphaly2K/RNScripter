// SPDX-License-Identifier: LGPL-2.1-only

//! Timing and stage offsets for effects presented by the Host.

use crate::{NegativeFilter, OldMovieSettings, SceneFilter, Shake, ShakeAxis};

/// Apply the scene filter to one pixel in the script's RGB color space.
/// Monochrome uses the ONScripter-EN luma weights and integer tint scaling.
pub fn filter_rgb(filter: SceneFilter, mut rgb: [u8; 3]) -> [u8; 3] {
    if filter.negative == NegativeFilter::BeforeMonochrome {
        rgb = rgb.map(|channel| 255 - channel);
    }
    if let Some(tint) = filter.monochrome {
        let [r, g, b] = rgb.map(u16::from);
        let luma = (85 * r + 86 * g + 85 * b) >> 8;
        rgb = tint.map(|channel| ((u16::from(channel) * luma) >> 8) as u8);
    }
    if filter.negative == NegativeFilter::AfterMonochrome {
        rgb = rgb.map(|channel| 255 - channel);
    }
    rgb
}

/// One vertical scratch in stage coordinates, with a signed RGB channel delta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OldMovieScratch {
    pub top_x: u32,
    pub bottom_x: u32,
    pub delta: i16,
}

/// One copy of the dust sprite at a stage position and sheet cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OldMovieDust {
    pub position: [i32; 2],
    pub cell: u16,
}

/// Parameters for one old movie update. Split out the compositing and asset
/// lookup so different Host renderers can present the same frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldMovieFrame {
    pub blur_offset: [i32; 2],
    pub noise: u8,
    pub glow: i16,
    pub seed: u32,
    pub scratches: Vec<OldMovieScratch>,
    pub dust: Vec<OldMovieDust>,
    pub next_update_ms: u64,
}

/// First script time at which the currently visible layer can change.
pub fn old_movie_next_update(interval_ms: u32, now_ms: u64) -> u64 {
    let interval = u64::from(interval_ms.max(1));
    now_ms.saturating_add(interval - now_ms % interval)
}

/// Sample the layer at a script time and stage size. Pass zero dust cells when
/// the effect has no usable dust sprite sheet.
pub fn old_movie_frame(
    interval_ms: u32,
    settings: OldMovieSettings,
    layer_id: u16,
    now_ms: u64,
    [width, height]: [u32; 2],
    dust_cells: u16,
) -> OldMovieFrame {
    let tick = now_ms / u64::from(interval_ms.max(1));
    let layer_seed = mix(u32::from(layer_id));
    let tick_seed = |tick| mix((tick as u32) ^ ((tick >> 32) as u32) ^ layer_seed);
    let seed = tick_seed(tick);
    let blur = i32::from(settings.blur);
    let blur_offset = [
        (seed % (2 * blur + 1) as u32) as i32 - blur,
        (mix(seed) % (2 * blur + 1) as u32) as i32 - blur,
    ];
    let glow = (mix(seed ^ 0x61ca_4257) % (u32::from(settings.glow) + 1)) as i16;
    let scratches = if width == 0 || height == 0 || settings.scratches == 0 {
        Vec::new()
    } else {
        // Keep a scratch near its previous position for several updates.
        (0..4)
            .filter_map(|slot| {
                let age = tick.saturating_add(u64::from(slot));
                let random = mix(tick_seed(age / 3) ^ mix(slot + 1));
                if random % 1600 >= u32::from(settings.scratches) {
                    return None;
                }
                let top_x = mix(random) % width;
                let drift = (mix(random ^ 0x3ed4_67cd) % 17) as i32 - 8;
                Some(OldMovieScratch {
                    top_x,
                    bottom_x: top_x.saturating_add_signed(drift).min(width - 1),
                    delta: if random & 1 == 0 { 32 } else { -32 },
                })
            })
            .collect()
    };
    let dust = if width == 0 || height == 0 || dust_cells == 0 || settings.dust == 0 {
        Vec::new()
    } else {
        (0..8)
            .filter_map(|slot| {
                let random = mix(seed ^ mix(slot + 0x42));
                if random % 800 >= u32::from(settings.dust) {
                    return None;
                }
                Some(OldMovieDust {
                    position: [
                        (mix(random) % width) as i32,
                        (mix(random ^ 0x7cd4_a182) % height) as i32,
                    ],
                    cell: (mix(random ^ 0x62b5_1fcc) % u32::from(dust_cells)) as u16,
                })
            })
            .collect()
    };
    OldMovieFrame {
        blur_offset,
        noise: settings.noise,
        glow,
        seed,
        scratches,
        dust,
        next_update_ms: old_movie_next_update(interval_ms, now_ms),
    }
}

/// Per-pixel grain in signed RGB units for an old movie update.
pub fn old_movie_grain(seed: u32, x: u32, y: u32, noise: u8) -> i16 {
    let pixel_seed = seed ^ x.wrapping_mul(0x9e37_79b9) ^ y.wrapping_mul(0x85eb_ca6b);
    -((mix(pixel_seed) % (u32::from(noise) + 1)) as i16)
}

fn mix(mut value: u32) -> u32 {
    value = (value ^ (value >> 16)).wrapping_mul(0x7feb_352d);
    value = (value ^ (value >> 15)).wrapping_mul(0x846c_a68b);
    value ^ (value >> 16)
}

fn elapsed_ms(duration_ms: u32, until_ms: u64, now_ms: u64) -> u64 {
    u64::from(duration_ms).saturating_sub(until_ms.saturating_sub(now_ms))
}

/// Return the visible fraction of a transition using the deadline from `Yield::Timer`.
/// A zero duration is already complete.
pub fn transition_progress(duration_ms: u32, until_ms: u64, now_ms: u64) -> f32 {
    if duration_ms == 0 {
        return 1.0;
    }
    elapsed_ms(duration_ms, until_ms, now_ms) as f32 / duration_ms as f32
}

/// Return a quake's offset in stage pixels using the deadline from `Yield::Timer`.
/// The scene returns to its original position when the timer ends.
pub fn shake_offset(shake: Shake, until_ms: u64, now_ms: u64, size: [u32; 2]) -> [i32; 2] {
    if now_ms >= until_ms || shake.duration_ms == 0 {
        return [0, 0];
    }
    let elapsed = elapsed_ms(shake.duration_ms, until_ms, now_ms);
    if shake.axis != ShakeAxis::Both {
        let axis = usize::from(shake.axis == ShakeAxis::Vertical);
        let cycles = u64::from(shake.amplitude);
        let duration = u64::from(shake.duration_ms);
        let phase = (elapsed * cycles % duration) as f64 / duration as f64;
        let decay = (duration - elapsed) as f64 / duration as f64;
        let distance = (std::f64::consts::TAU * phase).sin() * (12.0 * cycles as f64 * decay);
        let limit = f64::from(size[axis].min(i32::MAX as u32));
        let mut offset = [0, 0];
        offset[axis] = distance.clamp(-limit, limit) as i32;
        return offset;
    }

    // Hold each sample for 16 ms so the displacement is independent of the frame rate.
    let tick = (elapsed / 16) as u32;
    let amplitude = shake
        .amplitude
        .min(size[0].max(size[1]))
        .min(i32::MAX as u32);
    let sample = |seed: u32| {
        let position = mix(tick.wrapping_add(seed)) % (2 * amplitude + 1);
        (i64::from(position) - i64::from(amplitude)) as i32
    };
    [sample(1), sample(2)]
}

/// Iterate over the visible parts of the destination for effect kinds 2 through 9.
/// Each rectangle uses `[x, y, width, height]` in stage pixels and samples the same
/// region of the destination frame. Other effect kinds produce no rectangles.
pub fn reveal_rects(
    kind: u16,
    progress: f32,
    [width, height]: [u32; 2],
) -> impl Iterator<Item = [u32; 4]> {
    let horizontal = matches!(kind, 2 | 3 | 6 | 7);
    let reverse = matches!(kind, 3 | 4 | 7 | 9);
    let axis = if horizontal { width } else { height };
    let curtain = matches!(kind, 6..=9);
    let strip = if curtain { 24 } else { 16 };
    let count = if matches!(kind, 2..=9) && width != 0 && height != 0 {
        axis.div_ceil(strip)
    } else {
        0
    };
    let progress = progress.clamp(0.0, 1.0);
    let opening = (progress * (2 * strip) as f32) as u32;
    (0..count).filter_map(move |index| {
        let start = index * strip;
        let span = (axis - start).min(strip);
        let advance = if curtain {
            let lag = (u64::from(strip) * u64::from(start) / u64::from(axis)) as u32;
            opening.saturating_sub(lag).min(span)
        } else {
            (progress * span as f32) as u32
        };
        if advance == 0 {
            return None;
        }
        let offset = if reverse {
            axis - start - advance
        } else {
            start
        };
        Some(if horizontal {
            [offset, 0, advance, height]
        } else {
            [0, offset, width, advance]
        })
    })
}

/// Return the signed stage offsets of the old and new frames, in that order.
/// Offsets are available for scroll effect kinds 11 through 14.
pub fn scroll_offsets(kind: u16, progress: f32, size: [u32; 2]) -> Option<[[i32; 2]; 2]> {
    let [w, h] = size.map(|edge| edge.min(i32::MAX as u32) as i32);
    let progress = progress.clamp(0.0, 1.0);
    let x = (w as f32 * progress) as i32;
    let y = (h as f32 * progress) as i32;
    match kind {
        11 => Some([[-x, 0], [w - x, 0]]),
        12 => Some([[x, 0], [x - w, 0]]),
        13 => Some([[0, -y], [0, h - y]]),
        14 => Some([[0, y], [0, y - h]]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_time_follows_the_vm_deadline() {
        assert_eq!(transition_progress(100, 1100, 900), 0.0);
        assert_eq!(transition_progress(100, 1100, 1050), 0.5);
        assert_eq!(transition_progress(100, 1100, 1150), 1.0);
        assert_eq!(transition_progress(0, 1100, 1100), 1.0);

        let quake = Shake {
            axis: ShakeAxis::Both,
            amplitude: 7,
            duration_ms: 64,
        };
        let offset = |now_ms| shake_offset(quake, 1064, now_ms, [640, 480]);
        let first_sample = offset(1000);
        assert_ne!(first_sample, [0, 0]);
        assert_eq!(offset(1015), first_sample);
        assert_ne!(offset(1016), first_sample);
        assert_eq!(offset(1064), [0, 0]);
    }

    #[test]
    fn curtain_strips_open_along_the_specified_edge() {
        let size = [96, 72];
        let expected = [
            [[0, 0, 12, 72], [24, 0, 6, 72]],
            [[84, 0, 12, 72], [66, 0, 6, 72]],
            [[0, 0, 96, 12], [0, 24, 96, 4]],
            [[0, 60, 96, 12], [0, 44, 96, 4]],
        ];
        for (kind, strips) in (6..=9).zip(expected) {
            assert_eq!(reveal_rects(kind, 0.25, size).collect::<Vec<_>>(), strips);
            assert_eq!(reveal_rects(kind, 0.0, size).next(), None);
            let area: u32 = reveal_rects(kind, 1.0, size)
                .map(|[_, _, w, h]| w * h)
                .sum();
            assert_eq!(area, size[0] * size[1]);
        }
    }

    #[test]
    fn directional_quakes_follow_the_script_cycle_count_and_decay() {
        use crate::{Program, Vm, Yield};

        for (command, duration, samples) in [
            (
                "quakey 1,100",
                100,
                [(25, [0, 9]), (50, [0, 0]), (75, [0, -3])],
            ),
            (
                "quakex 2,200",
                200,
                [(25, [21, 0]), (75, [-15, 0]), (125, [9, 0])],
            ),
        ] {
            let program = Program::parse(&format!("*start\n{command}\nend\n")).unwrap();
            let mut vm = Vm::new(&program);
            let deadline = 1000 + duration;
            assert_eq!(
                vm.run(1000, None, 16).unwrap(),
                Yield::Timer { until_ms: deadline }
            );
            let quake = vm.scene().shake.unwrap();
            let offset = |elapsed: u64| shake_offset(quake, deadline, 1000 + elapsed, [640, 480]);
            assert_eq!(offset(0), [0, 0]);
            for (elapsed, expected) in samples {
                assert_eq!(offset(elapsed), expected);
            }
            assert_eq!(offset(duration), [0, 0]);
        }
    }
}
