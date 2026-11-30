// SPDX-License-Identifier: LGPL-2.1-only

use std::collections::BTreeMap;

use rnscripter::AudioEvent;
use sdl2::Sdl;
use sdl2::audio::{
    AudioCVT, AudioCallback, AudioDevice, AudioFormat, AudioSpecDesired, AudioSpecWAV,
};
use sdl2::rwops::RWops;

use crate::assets::{Assets, HostResult};

const MAX_CLIP_BYTES: usize = 64 * 1024 * 1024;

pub struct Playback {
    device: AudioDevice<Mixer>,
    #[cfg(target_os = "macos")]
    midi: Option<midi::Player>,
}

impl Playback {
    pub fn new(sdl: &Sdl) -> HostResult<Self> {
        let audio = sdl.audio()?;
        let device = audio.open_playback(
            None,
            &AudioSpecDesired {
                freq: Some(48_000),
                channels: Some(2),
                samples: Some(512),
            },
            |_| Mixer::default(),
        )?;
        device.resume();
        Ok(Self {
            device,
            #[cfg(target_os = "macos")]
            midi: None,
        })
    }

    pub fn handle(&mut self, event: AudioEvent, assets: &Assets<'_>) -> HostResult<()> {
        match event {
            AudioEvent::StopAll => {
                *self.device.lock() = Mixer::default();
                #[cfg(target_os = "macos")]
                {
                    self.midi = None;
                }
            }
            AudioEvent::Bgm { path, repeat } => {
                self.stop_bgm();
                let bytes = assets.read(&path)?;
                if bytes.starts_with(b"MThd") {
                    #[cfg(target_os = "macos")]
                    {
                        self.midi = Some(midi::Player::start(&bytes, repeat)?);
                    }
                    #[cfg(not(target_os = "macos"))]
                    return Err(
                        format!("cannot play {path:?}: MIDI playback is unavailable").into(),
                    );
                } else {
                    let clip = self.load(&bytes, &path, repeat)?;
                    self.device.lock().bgm = Some(clip);
                }
            }
            AudioEvent::StopBgm => self.stop_bgm(),
            AudioEvent::Wave {
                channel,
                path,
                repeat,
            } => {
                self.device.lock().waves.remove(&channel);
                let clip = self.load(&assets.read(&path)?, &path, repeat)?;
                self.device.lock().waves.insert(channel, clip);
            }
            AudioEvent::StopWave { channel } => {
                self.device.lock().waves.remove(&channel);
            }
        }
        Ok(())
    }

    pub fn tick(&mut self) -> HostResult<()> {
        #[cfg(target_os = "macos")]
        if let Some(player) = &self.midi {
            match player.tick() {
                Ok(true) => {}
                Ok(false) => self.midi = None,
                Err(error) => {
                    self.midi = None;
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    fn stop_bgm(&mut self) {
        self.device.lock().bgm = None;
        #[cfg(target_os = "macos")]
        {
            self.midi = None;
        }
    }

    fn load(&self, bytes: &[u8], path: &str, repeat: bool) -> HostResult<Clip> {
        let spec = self.device.spec();
        decode_wave(bytes, spec.freq, spec.channels, repeat)
            .map_err(|error| format!("cannot play {path:?}: {error}").into())
    }
}

fn decode_wave(bytes: &[u8], rate: i32, channels: u8, repeat: bool) -> HostResult<Clip> {
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err("unsupported audio format".into());
    }
    if bytes.len() > MAX_CLIP_BYTES {
        return Err("WAV exceeds audio size limit".into());
    }
    let source = AudioSpecWAV::load_wav_rw(&mut RWops::from_bytes(bytes)?)?;
    if source.freq <= 0 || source.channels == 0 || source.buffer().is_empty() {
        return Err("WAV has no playable samples".into());
    }
    let converter = AudioCVT::new(
        source.format,
        source.channels,
        source.freq,
        AudioFormat::f32_sys(),
        channels,
        rate,
    )?;
    let input = source.buffer();
    if input.len() > MAX_CLIP_BYTES || converter.capacity(input.len()) > MAX_CLIP_BYTES {
        return Err("converted WAV exceeds audio size limit".into());
    }
    let converted = converter.convert(input.to_vec());
    let samples = converted
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(f32::from_ne_bytes)
        .collect::<Vec<_>>();
    if samples.is_empty() || !samples.len().is_multiple_of(channels as usize) {
        return Err("WAV has incomplete sample frames".into());
    }
    Ok(Clip {
        samples,
        cursor: 0,
        repeat,
    })
}

#[derive(Default)]
struct Mixer {
    bgm: Option<Clip>,
    waves: BTreeMap<u16, Clip>,
}

impl AudioCallback for Mixer {
    type Channel = f32;

    fn callback(&mut self, output: &mut [f32]) {
        output.fill(0.0);
        if let Some(clip) = &mut self.bgm
            && !clip.mix(output)
        {
            self.bgm = None;
        }
        self.waves.retain(|_, clip| clip.mix(output));
        for sample in output {
            *sample = sample.clamp(-1.0, 1.0);
        }
    }
}

struct Clip {
    samples: Vec<f32>,
    cursor: usize,
    repeat: bool,
}

impl Clip {
    /// Return whether the clip has further samples after filling this buffer.
    fn mix(&mut self, mut output: &mut [f32]) -> bool {
        while !output.is_empty() {
            if self.cursor == self.samples.len() {
                if !self.repeat {
                    return false;
                }
                self.cursor = 0;
            }
            let length = output.len().min(self.samples.len() - self.cursor);
            for (target, source) in output[..length]
                .iter_mut()
                .zip(&self.samples[self.cursor..self.cursor + length])
            {
                if source.is_finite() {
                    *target += source;
                }
            }
            self.cursor += length;
            output = &mut output[length..];
        }
        self.repeat || self.cursor < self.samples.len()
    }
}

#[cfg(target_os = "macos")]
mod midi {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use super::{HostResult, MAX_CLIP_BYTES};

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDataCreate(allocator: *const c_void, bytes: *const u8, length: isize)
        -> *const c_void;
        fn CFRelease(value: *const c_void);
    }

    #[link(name = "AudioToolbox", kind = "framework")]
    unsafe extern "C" {
        fn NewMusicSequence(sequence: *mut *mut c_void) -> i32;
        fn DisposeMusicSequence(sequence: *mut c_void) -> i32;
        fn MusicSequenceFileLoadData(
            sequence: *mut c_void,
            data: *const c_void,
            file_type: u32,
            flags: u32,
        ) -> i32;
        fn MusicSequenceGetTrackCount(sequence: *mut c_void, count: *mut u32) -> i32;
        fn MusicSequenceGetIndTrack(
            sequence: *mut c_void,
            index: u32,
            track: *mut *mut c_void,
        ) -> i32;
        fn MusicTrackGetProperty(
            track: *mut c_void,
            property: u32,
            value: *mut c_void,
            length: *mut u32,
        ) -> i32;
        fn NewMusicPlayer(player: *mut *mut c_void) -> i32;
        fn DisposeMusicPlayer(player: *mut c_void) -> i32;
        fn MusicPlayerSetSequence(player: *mut c_void, sequence: *mut c_void) -> i32;
        fn MusicPlayerPreroll(player: *mut c_void) -> i32;
        fn MusicPlayerStart(player: *mut c_void) -> i32;
        fn MusicPlayerStop(player: *mut c_void) -> i32;
        fn MusicPlayerGetTime(player: *mut c_void, time: *mut f64) -> i32;
        fn MusicPlayerSetTime(player: *mut c_void, time: f64) -> i32;
    }

    const MIDI_FILE_TYPE: u32 = u32::from_be_bytes(*b"midi");
    const TRACK_LENGTH: u32 = 5;

    pub(super) struct Player {
        sequence: *mut c_void,
        player: *mut c_void,
        length: f64,
        repeat: bool,
    }

    impl Player {
        pub(super) fn start(bytes: &[u8], repeat: bool) -> HostResult<Self> {
            if bytes.len() > MAX_CLIP_BYTES {
                return Err("MIDI exceeds audio size limit".into());
            }
            let mut playback = Self {
                sequence: null_mut(),
                player: null_mut(),
                length: 0.0,
                repeat,
            };
            // The C API returns owned sequence and player handles. Keep both alive until Drop.
            unsafe {
                check(NewMusicSequence(&mut playback.sequence), "create sequence")?;
                let data = CFDataCreate(null(), bytes.as_ptr(), bytes.len() as isize);
                if data.is_null() {
                    return Err("cannot allocate MIDI data".into());
                }
                let result = MusicSequenceFileLoadData(playback.sequence, data, MIDI_FILE_TYPE, 0);
                CFRelease(data);
                check(result, "load sequence")?;
                playback.length = sequence_length(playback.sequence)?;
                check(NewMusicPlayer(&mut playback.player), "create player")?;
                check(
                    MusicPlayerSetSequence(playback.player, playback.sequence),
                    "attach sequence",
                )?;
                check(MusicPlayerPreroll(playback.player), "prepare playback")?;
                check(MusicPlayerStart(playback.player), "start playback")?;
            }
            Ok(playback)
        }

        pub(super) fn tick(&self) -> HostResult<bool> {
            let mut time = 0.0;
            // The player remains live for this call. Its clock keeps advancing after the final event.
            unsafe {
                check(MusicPlayerGetTime(self.player, &mut time), "read position")?;
                if time < self.length {
                    return Ok(true);
                }
                if self.repeat {
                    check(MusicPlayerSetTime(self.player, 0.0), "repeat playback")?;
                }
            }
            Ok(self.repeat)
        }
    }

    impl Drop for Player {
        fn drop(&mut self) {
            // The player borrows the sequence. Dispose of the player first.
            unsafe {
                if !self.player.is_null() {
                    MusicPlayerStop(self.player);
                    DisposeMusicPlayer(self.player);
                }
                if !self.sequence.is_null() {
                    DisposeMusicSequence(self.sequence);
                }
            }
        }
    }

    unsafe fn sequence_length(sequence: *mut c_void) -> HostResult<f64> {
        let mut count = 0;
        let mut longest = 0.0_f64;
        // Each track is borrowed from the live sequence. The length property is written as f64.
        unsafe {
            check(
                MusicSequenceGetTrackCount(sequence, &mut count),
                "count tracks",
            )?;
            for index in 0..count {
                let mut track = null_mut();
                check(
                    MusicSequenceGetIndTrack(sequence, index, &mut track),
                    "read track",
                )?;
                let mut length = 0.0_f64;
                let mut size = size_of::<f64>() as u32;
                check(
                    MusicTrackGetProperty(
                        track,
                        TRACK_LENGTH,
                        (&mut length as *mut f64).cast(),
                        &mut size,
                    ),
                    "read track length",
                )?;
                longest = longest.max(length);
            }
        }
        if !longest.is_finite() || longest <= 0.0 {
            return Err("MIDI does not contain a playable track".into());
        }
        Ok(longest)
    }

    fn check(status: i32, operation: &str) -> HostResult<()> {
        if status == 0 {
            Ok(())
        } else {
            Err(format!("MIDI {operation} failed ({status})").into())
        }
    }
}
