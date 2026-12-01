// SPDX-License-Identifier: LGPL-2.1-only

//! Timing and stage offsets for effects presented by the Host.

use crate::{Shake, ShakeAxis};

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
    // Hold each sample for 16 ms so the displacement is independent of the frame rate.
    let tick = (elapsed_ms(shake.duration_ms, until_ms, now_ms) / 16) as u32;
    let amplitude = shake
        .amplitude
        .min(size[0].max(size[1]))
        .min(i32::MAX as u32);
    let sample = |seed: u32| {
        let mut value = tick.wrapping_add(seed);
        value = (value ^ (value >> 16)).wrapping_mul(0x7feb_352d);
        value = (value ^ (value >> 15)).wrapping_mul(0x846c_a68b);
        let position = (value ^ (value >> 16)) % (2 * amplitude + 1);
        (i64::from(position) - i64::from(amplitude)) as i32
    };
    match shake.axis {
        ShakeAxis::Horizontal => [sample(1), 0],
        ShakeAxis::Vertical => [0, sample(2)],
        ShakeAxis::Both => [sample(1), sample(2)],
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
            axis: ShakeAxis::Vertical,
            amplitude: 7,
            duration_ms: 64,
        };
        let offset = |now_ms| shake_offset(quake, 1064, now_ms, [640, 480]);
        let first_sample = offset(1000);
        assert_eq!(first_sample[0], 0);
        assert_ne!(first_sample[1], 0);
        assert_eq!(offset(1015), first_sample);
        assert_ne!(offset(1016), first_sample);
        assert_eq!(offset(1064), [0, 0]);
    }
}
