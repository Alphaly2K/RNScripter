// SPDX-License-Identifier: LGPL-2.1-only

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::Cursor;

use rnscripter::{AudioBus, AudioEvent};
use sdl2::Sdl;
use sdl2::audio::{
    AudioCVT, AudioCallback, AudioDevice, AudioFormat, AudioSpecDesired, AudioSpecWAV,
};
use sdl2::rwops::RWops;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::formats::{TrackType, probe::Hint};
use symphonia::core::io::MediaSourceStream;

use crate::assets::{Assets, HostResult};

const MAX_AUDIO_FILE_BYTES: usize = 64 * 1024 * 1024;
const MAX_DECODED_PCM_BYTES: usize = 256 * 1024 * 1024;

pub struct Playback {
    device: AudioDevice<Mixer>,
    next_bgm_fade_ms: u32,
    #[cfg(target_os = "macos")]
    midi_fade: Option<(std::time::Instant, GainFade)>,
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
            |spec| Mixer {
                channels: usize::from(spec.channels),
                ..Mixer::default()
            },
        )?;
        device.resume();
        Ok(Self {
            device,
            next_bgm_fade_ms: 0,
            #[cfg(target_os = "macos")]
            midi_fade: None,
            #[cfg(target_os = "macos")]
            midi: None,
        })
    }

    pub fn handle(&mut self, event: AudioEvent, assets: &Assets) -> HostResult<()> {
        match event {
            AudioEvent::StopAll => {
                self.stop_bgm();
                let mut mixer = self.device.lock();
                mixer.loop_bgm = None;
                mixer.waves.clear();
                mixer.preloaded_waves.clear();
                mixer.interface_sound = None;
                mixer.legacy_wave = None;
            }
            AudioEvent::Bgm { path, repeat } => self.play_bgm(assets, &path, repeat, 0)?,
            AudioEvent::BgmLoopPoint { path, offset_ms } => {
                self.play_bgm(assets, &path, true, offset_ms)?
            }
            AudioEvent::StopBgm => self.stop_bgm(),
            AudioEvent::BgmFadeOut { duration_ms } => self.fade_out_bgm(duration_ms),
            AudioEvent::BgmFadeIn { duration_ms } => self.next_bgm_fade_ms = duration_ms,
            AudioEvent::LoopBgm { intro, body } => {
                let body = self.load(assets.read(&body)?, &body, true)?;
                let intro = self.load(assets.read(&intro)?, &intro, false)?;
                self.device.lock().loop_bgm = Some(IntroLoop {
                    intro: Some(intro),
                    body,
                });
            }
            AudioEvent::StopLoopBgm => self.device.lock().loop_bgm = None,
            AudioEvent::Volume { bus, percent } => {
                let gain = f32::from(percent) / 100.0;
                let mut mixer = self.device.lock();
                mixer.volumes[bus.index()] = gain;
                mixer.reset_wave_gain(bus);
                drop(mixer);
                #[cfg(target_os = "macos")]
                if bus == AudioBus::Music
                    && self.midi_fade.is_none()
                    && let Some(player) = &self.midi
                {
                    player.set_volume(gain)?;
                }
            }
            AudioEvent::InterfaceSound { path } => {
                let clip = self.load(assets.read(&path)?, &path, false)?;
                self.device.lock().interface_sound = Some(clip);
            }
            AudioEvent::LegacyWave { path, repeat } => {
                self.device.lock().legacy_wave = None;
                let clip = self.load(assets.read(&path)?, &path, repeat)?;
                self.device.lock().legacy_wave = Some(clip);
            }
            AudioEvent::StopLegacyWave => self.device.lock().legacy_wave = None,
            AudioEvent::ChannelVolume { channel, percent } => {
                let mut mixer = self.device.lock();
                let volume = Some(f32::from(percent) / 100.0);
                if let Some(clip) = mixer.waves.get_mut(&channel) {
                    clip.volume = volume;
                }
                if let Some(clip) = mixer.preloaded_waves.get_mut(&channel) {
                    clip.volume = volume;
                }
            }

            AudioEvent::Wave {
                channel,
                path,
                repeat,
            } => {
                self.device.lock().remove_wave(channel);
                let clip = self.load(assets.read(&path)?, &path, repeat)?;
                self.device.lock().waves.insert(channel, clip);
            }
            AudioEvent::LoadWave { channel, path } => {
                self.device.lock().remove_wave(channel);
                let clip = self.load(assets.read(&path)?, &path, false)?;
                self.device.lock().preloaded_waves.insert(channel, clip);
            }
            AudioEvent::PlayLoadedWave { channel, repeat } => {
                self.device.lock().play_loaded_wave(channel, repeat);
            }
            AudioEvent::StopWave { channel } => self.device.lock().remove_wave(channel),
        }
        Ok(())
    }

    pub fn bgm_playing(&mut self) -> bool {
        #[cfg(target_os = "macos")]
        if self.midi.is_some() {
            return true;
        }
        self.device.lock().bgm.is_some()
    }

    pub fn voice_playing(&mut self) -> bool {
        self.device.lock().waves.contains_key(&0)
    }

    pub fn set_wave_enabled(&mut self, enabled: bool) {
        self.device.lock().wave_muted = !enabled;
    }

    pub fn set_wave_volume(&mut self, percent: u8) {
        self.device.lock().wave_gain = f32::from(percent.min(100)) / 100.0;
    }

    pub fn tick(&mut self) -> HostResult<()> {
        #[cfg(target_os = "macos")]
        if let Some(player) = &self.midi {
            if let Some((start, mut fade)) = self.midi_fade {
                fade.elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
                if fade.finished() && fade.target == 0.0 {
                    self.stop_bgm();
                    return Ok(());
                }
                let volume = self.device.lock().volumes[AudioBus::Music.index()];
                player.set_volume(volume * fade.gain())?;
                if fade.finished() {
                    self.midi_fade = None;
                }
            }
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

    fn play_bgm(
        &mut self,
        assets: &Assets,
        path: &str,
        repeat: bool,
        offset_ms: u32,
    ) -> HostResult<()> {
        let fade_ms = self.next_bgm_fade_ms;
        self.stop_bgm();
        let bytes = assets.read(path)?;
        if bytes.starts_with(b"MThd") {
            #[cfg(target_os = "macos")]
            {
                let volume = self.device.lock().volumes[AudioBus::Music.index()];
                let initial_volume = if fade_ms > 0 { 0.0 } else { volume };
                self.midi = Some(midi::Player::start(
                    &bytes,
                    repeat,
                    initial_volume,
                    offset_ms,
                )?);
                self.midi_fade = GainFade::new(0.0, 1.0, u64::from(fade_ms))
                    .map(|fade| (std::time::Instant::now(), fade));
            }
            #[cfg(not(target_os = "macos"))]
            return Err(format!("cannot play {path:?}: MIDI playback is unavailable").into());
        } else {
            let mut clip = self.load(bytes, path, repeat)?;
            let spec = self.device.spec();
            let frames = u64::from(offset_ms) * spec.freq as u64 / 1000;
            let samples = frames * u64::from(spec.channels);
            if samples < clip.samples.len() as u64 {
                clip.loop_start = samples as usize;
            }
            let fade_frames = u64::from(fade_ms) * spec.freq as u64 / 1000;
            let mut mixer = self.device.lock();
            mixer.bgm = Some(clip);
            mixer.bgm_fade = GainFade::new(0.0, 1.0, fade_frames);
        }
        Ok(())
    }

    fn stop_bgm(&mut self) {
        self.next_bgm_fade_ms = 0;
        let mut mixer = self.device.lock();
        mixer.bgm = None;
        mixer.bgm_fade = None;
        #[cfg(target_os = "macos")]
        {
            self.midi = None;
            self.midi_fade = None;
        }
    }

    fn fade_out_bgm(&mut self, duration_ms: u32) {
        if duration_ms == 0 {
            self.stop_bgm();
            return;
        }
        #[cfg(target_os = "macos")]
        if self.midi.is_some() {
            let gain = self.midi_fade.map_or(1.0, |(start, mut fade)| {
                fade.elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
                fade.gain()
            });
            self.midi_fade = GainFade::new(gain, 0.0, u64::from(duration_ms))
                .map(|fade| (std::time::Instant::now(), fade));
            return;
        }
        let frames = u64::from(duration_ms) * self.device.spec().freq as u64 / 1000;
        let mut mixer = self.device.lock();
        let gain = mixer.bgm_fade.map_or(1.0, |fade| fade.gain());
        mixer.bgm_fade = GainFade::new(gain, 0.0, frames);
    }

    fn load(&self, bytes: Cow<'_, [u8]>, path: &str, repeat: bool) -> HostResult<Clip> {
        let spec = self.device.spec();
        decode_clip(bytes, spec.freq, spec.channels, repeat)
            .map_err(|error| format!("cannot play {path:?}: {error}").into())
    }
}

fn decode_clip(bytes: Cow<'_, [u8]>, rate: i32, channels: u8, repeat: bool) -> HostResult<Clip> {
    if bytes.len() > MAX_AUDIO_FILE_BYTES {
        return Err("audio file exceeds size limit".into());
    }
    let samples = if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") {
        let source = AudioSpecWAV::load_wav_rw(&mut RWops::from_bytes(&bytes)?)?;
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
        convert_pcm(converter, source.buffer().into(), MAX_AUDIO_FILE_BYTES)?
    } else {
        decode_compressed(bytes.into_owned(), rate, channels)?
    };
    if samples.is_empty() || !samples.len().is_multiple_of(usize::from(channels)) {
        return Err("audio has no complete sample frames".into());
    }
    Ok(Clip {
        samples,
        cursor: 0,
        loop_start: 0,
        volume: None,
        repeat,
    })
}

fn decode_compressed(bytes: Vec<u8>, rate: i32, channels: u8) -> HostResult<Vec<f32>> {
    let input = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut format = symphonia::default::get_probe().probe(
        &Hint::new(),
        input,
        Default::default(),
        Default::default(),
    )?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("no audio track")?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or("audio track has no codec parameters")?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())?;
    let mut source_spec = None;
    let mut samples = Vec::new();
    let mut packet_samples = Vec::<f32>::new();
    while let Some(packet) = format.next_packet()? {
        if packet.track_id != track_id {
            continue;
        }
        let audio = decoder.decode(&packet)?;
        let sample_rate = i32::try_from(audio.spec().rate())?;
        let channel_count = u8::try_from(audio.spec().channels().count())?;
        let spec = (sample_rate, channel_count);
        if sample_rate <= 0 || channel_count == 0 || *source_spec.get_or_insert(spec) != spec {
            return Err("invalid or changing audio sample format".into());
        }
        if audio.samples_interleaved() > MAX_DECODED_PCM_BYTES / size_of::<f32>() - samples.len() {
            return Err("decoded audio exceeds size limit".into());
        }
        audio.copy_to_vec_interleaved(&mut packet_samples);
        samples.extend_from_slice(&packet_samples);
    }
    let (source_rate, source_channels) = source_spec.ok_or("audio has no playable samples")?;
    if (source_rate, source_channels) == (rate, channels) {
        return Ok(samples);
    }
    let converter = AudioCVT::new(
        AudioFormat::f32_sys(),
        source_channels,
        source_rate,
        AudioFormat::f32_sys(),
        channels,
        rate,
    )?;
    let bytes: Vec<_> = samples.into_iter().flat_map(f32::to_ne_bytes).collect();
    convert_pcm(converter, bytes.into(), MAX_DECODED_PCM_BYTES)
}

fn convert_pcm(converter: AudioCVT, input: Cow<'_, [u8]>, limit: usize) -> HostResult<Vec<f32>> {
    if input.len() > limit || converter.capacity(input.len()) > limit {
        return Err("converted audio exceeds size limit".into());
    }
    let converted = converter.convert(input.into_owned());
    Ok(converted
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(f32::from_ne_bytes)
        .collect())
}

#[derive(Clone, Copy)]
struct GainFade {
    start: f32,
    target: f32,
    duration: u64,
    elapsed: u64,
}

impl GainFade {
    fn new(start: f32, target: f32, duration: u64) -> Option<Self> {
        (duration > 0).then_some(Self {
            start,
            target,
            duration,
            elapsed: 0,
        })
    }

    fn gain(self) -> f32 {
        let progress = self.elapsed.min(self.duration) as f32 / self.duration as f32;
        self.start + (self.target - self.start) * progress
    }

    fn finished(self) -> bool {
        self.elapsed >= self.duration
    }
}

struct Mixer {
    bgm: Option<Clip>,
    bgm_fade: Option<GainFade>,
    channels: usize,
    loop_bgm: Option<IntroLoop>,
    waves: BTreeMap<u16, Clip>,
    preloaded_waves: BTreeMap<u16, Clip>,
    interface_sound: Option<Clip>,
    legacy_wave: Option<Clip>,
    volumes: [f32; 3],
    wave_muted: bool,
    wave_gain: f32,
}

impl Default for Mixer {
    fn default() -> Self {
        Self {
            bgm: None,
            bgm_fade: None,
            channels: 2,
            loop_bgm: None,
            waves: BTreeMap::new(),
            preloaded_waves: BTreeMap::new(),
            interface_sound: None,
            legacy_wave: None,
            volumes: [1.0; 3],
            wave_muted: false,
            wave_gain: 1.0,
        }
    }
}

impl Mixer {
    fn remove_wave(&mut self, channel: u16) {
        self.waves.remove(&channel);
        self.preloaded_waves.remove(&channel);
    }

    fn reset_wave_gain(&mut self, bus: AudioBus) {
        for (&channel, clip) in self.waves.iter_mut().chain(self.preloaded_waves.iter_mut()) {
            if wave_bus(channel) == bus {
                clip.volume = None;
            }
        }
    }

    fn play_loaded_wave(&mut self, channel: u16, repeat: bool) {
        if let Some(clip) = self.preloaded_waves.remove(&channel) {
            self.waves.insert(channel, clip);
        }
        if let Some(clip) = self.waves.get_mut(&channel) {
            clip.cursor = 0;
            clip.repeat = repeat;
        }
    }
}

fn wave_bus(channel: u16) -> AudioBus {
    if channel == 0 {
        AudioBus::Voice
    } else {
        AudioBus::Effects
    }
}

impl AudioCallback for Mixer {
    type Channel = f32;

    fn callback(&mut self, output: &mut [f32]) {
        output.fill(0.0);
        if let Some(clip) = &mut self.bgm
            && !clip.mix(output, self.volumes[AudioBus::Music.index()])
        {
            self.bgm = None;
        }
        if let Some(fade) = &mut self.bgm_fade {
            for frame in output.chunks_mut(self.channels) {
                let gain = fade.gain();
                for sample in frame {
                    *sample *= gain;
                }
                fade.elapsed = fade.elapsed.saturating_add(1);
            }
            if fade.finished() || self.bgm.is_none() {
                if fade.target == 0.0 {
                    self.bgm = None;
                }
                self.bgm_fade = None;
            }
        }
        if let Some(track) = &mut self.loop_bgm {
            track.mix(output, self.volumes[AudioBus::Effects.index()]);
        }
        let effect_gain = if self.wave_muted {
            0.0
        } else {
            self.wave_gain * self.volumes[AudioBus::Effects.index()]
        };
        for slot in [&mut self.interface_sound, &mut self.legacy_wave] {
            if slot
                .as_mut()
                .is_some_and(|clip| !clip.mix(output, effect_gain))
            {
                *slot = None;
            }
        }
        self.waves.retain(|channel, clip| {
            let gain = if self.wave_muted {
                0.0
            } else {
                clip.volume
                    .unwrap_or(self.volumes[wave_bus(*channel).index()])
            };
            clip.mix(output, gain * self.wave_gain)
        });
        for sample in output {
            *sample = sample.clamp(-1.0, 1.0);
        }
    }
}

struct IntroLoop {
    intro: Option<Clip>,
    body: Clip,
}

impl IntroLoop {
    fn mix(&mut self, output: &mut [f32], gain: f32) {
        let mut filled = 0;
        if let Some(intro) = &mut self.intro {
            filled = output.len().min(intro.samples.len() - intro.cursor);
            if !intro.mix(&mut output[..filled], gain) {
                self.intro = None;
            }
        }
        self.body.mix(&mut output[filled..], gain);
    }
}

struct Clip {
    samples: Vec<f32>,
    cursor: usize,
    loop_start: usize,
    volume: Option<f32>,
    repeat: bool,
}

impl Clip {
    /// Return whether the clip has further samples after filling this buffer.
    fn mix(&mut self, mut output: &mut [f32], gain: f32) -> bool {
        while !output.is_empty() {
            if self.cursor == self.samples.len() {
                if !self.repeat {
                    return false;
                }
                self.cursor = self.loop_start;
            }
            let length = output.len().min(self.samples.len() - self.cursor);
            if gain != 0.0 {
                for (target, source) in output[..length]
                    .iter_mut()
                    .zip(&self.samples[self.cursor..self.cursor + length])
                {
                    if source.is_finite() {
                        *target += source * gain;
                    }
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

    use super::{HostResult, MAX_AUDIO_FILE_BYTES};

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDataCreate(allocator: *const c_void, bytes: *const u8, length: isize)
        -> *const c_void;
        fn CFRelease(value: *const c_void);
    }

    #[repr(C)]
    #[derive(Default)]
    struct AudioComponentDescription {
        component_type: u32,
        subtype: u32,
        manufacturer: u32,
        flags: u32,
        flags_mask: u32,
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
        fn MusicSequenceGetAUGraph(sequence: *mut c_void, graph: *mut *mut c_void) -> i32;
        fn AUGraphGetNodeCount(graph: *mut c_void, count: *mut u32) -> i32;
        fn AUGraphGetIndNode(graph: *mut c_void, index: u32, node: *mut i32) -> i32;
        fn AUGraphNodeInfo(
            graph: *mut c_void,
            node: i32,
            description: *mut AudioComponentDescription,
            unit: *mut *mut c_void,
        ) -> i32;
        fn AudioUnitSetParameter(
            unit: *mut c_void,
            parameter: u32,
            scope: u32,
            element: u32,
            value: f32,
            buffer_offset: u32,
        ) -> i32;
        fn MusicSequenceGetBeatsForSeconds(
            sequence: *mut c_void,
            seconds: f64,
            beats: *mut f64,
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
    const DLS_MUSIC_DEVICE: u32 = u32::from_be_bytes(*b"dls ");
    const DLS_VOLUME: u32 = 1;

    pub(super) struct Player {
        sequence: *mut c_void,
        player: *mut c_void,
        length: f64,
        loop_start: f64,
        repeat: bool,
    }

    impl Player {
        pub(super) fn start(
            bytes: &[u8],
            repeat: bool,
            gain: f32,
            offset_ms: u32,
        ) -> HostResult<Self> {
            if bytes.len() > MAX_AUDIO_FILE_BYTES {
                return Err("MIDI exceeds audio size limit".into());
            }
            let mut playback = Self {
                sequence: null_mut(),
                player: null_mut(),
                length: 0.0,
                loop_start: 0.0,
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
                if repeat && offset_ms > 0 {
                    let mut beats = 0.0;
                    check(
                        MusicSequenceGetBeatsForSeconds(
                            playback.sequence,
                            f64::from(offset_ms) / 1000.0,
                            &mut beats,
                        ),
                        "convert loop position",
                    )?;
                    if (0.0..playback.length).contains(&beats) {
                        playback.loop_start = beats;
                    }
                }
                check(NewMusicPlayer(&mut playback.player), "create player")?;
                check(
                    MusicPlayerSetSequence(playback.player, playback.sequence),
                    "attach sequence",
                )?;
                check(MusicPlayerPreroll(playback.player), "prepare playback")?;
            }
            if gain != 1.0 {
                playback.set_volume(gain)?;
            }
            unsafe { check(MusicPlayerStart(playback.player), "start playback")? };
            Ok(playback)
        }

        pub(super) fn set_volume(&self, gain: f32) -> HostResult<()> {
            // The sequence owns the graph and its DLS synthesizer.
            unsafe {
                let mut graph = null_mut();
                check(
                    MusicSequenceGetAUGraph(self.sequence, &mut graph),
                    "get MIDI audio graph",
                )?;
                if graph.is_null() {
                    return Err("MIDI has no audio graph".into());
                }
                let mut count = 0;
                check(
                    AUGraphGetNodeCount(graph, &mut count),
                    "count MIDI audio nodes",
                )?;
                for index in 0..count {
                    let mut node = 0;
                    check(
                        AUGraphGetIndNode(graph, index, &mut node),
                        "read MIDI audio node",
                    )?;
                    let mut description = AudioComponentDescription::default();
                    let mut unit = null_mut();
                    check(
                        AUGraphNodeInfo(graph, node, &mut description, &mut unit),
                        "read MIDI audio unit",
                    )?;
                    if description.subtype == DLS_MUSIC_DEVICE && !unit.is_null() {
                        let decibels = 20.0 * gain.max(0.000_001).log10();
                        return check(
                            AudioUnitSetParameter(unit, DLS_VOLUME, 0, 0, decibels, 0),
                            "set MIDI volume",
                        );
                    }
                }
            }
            Err("the MIDI audio graph has no DLS synthesizer".into())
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
                    check(
                        MusicPlayerSetTime(self.player, self.loop_start),
                        "repeat playback",
                    )?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bgm_fade_stops_at_silence_without_affecting_wave_playback() {
        let clip = |sample| Clip {
            samples: vec![sample; 4],
            cursor: 0,
            loop_start: 0,
            volume: None,
            repeat: true,
        };
        let mut mixer = Mixer {
            bgm: Some(clip(0.5)),
            bgm_fade: GainFade::new(1.0, 0.0, 2),
            legacy_wave: Some(clip(0.25)),
            ..Mixer::default()
        };
        let mut buffer = [0.0; 8];
        mixer.callback(&mut buffer);
        assert_eq!(buffer, [0.75, 0.75, 0.5, 0.5, 0.25, 0.25, 0.25, 0.25]);
        assert!(mixer.bgm.is_none());
        mixer.callback(&mut buffer);
        assert_eq!(buffer, [0.25; 8]);
    }

    #[test]
    fn intro_and_loop_share_the_output_buffer_at_the_boundary() {
        let mut mixer = Mixer {
            loop_bgm: Some(IntroLoop {
                intro: Some(Clip {
                    samples: vec![0.1, 0.2, 0.3],
                    cursor: 0,
                    loop_start: 0,
                    volume: None,
                    repeat: false,
                }),
                body: Clip {
                    samples: vec![0.4, 0.5],
                    cursor: 0,
                    loop_start: 0,
                    volume: None,
                    repeat: true,
                },
            }),
            ..Mixer::default()
        };
        let mut first = [0.0; 2];
        let mut second = [0.0; 5];
        let mut third = [0.0; 2];
        mixer.callback(&mut first);
        mixer.callback(&mut second);
        mixer.callback(&mut third);
        assert_eq!(first, [0.1, 0.2]);
        assert_eq!(second, [0.3, 0.4, 0.5, 0.4, 0.5]);
        assert_eq!(third, [0.4, 0.5]);
    }

    #[test]
    fn rounded_buffer_boundary_repeats_only_the_loop_segment() {
        let mut mixer = Mixer {
            bgm: Some(Clip {
                samples: vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6],
                cursor: 0,
                loop_start: 2,
                volume: None,
                repeat: true,
            }),
            ..Mixer::default()
        };
        let mut first = [0.0; 8];
        let mut second = [0.0; 6];
        mixer.callback(&mut first);
        mixer.callback(&mut second);
        assert_eq!(first, [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.3, 0.4]);
        assert_eq!(second, [0.5, 0.6, 0.3, 0.4, 0.5, 0.6]);
    }

    #[test]
    fn playing_a_preloaded_wave_reuses_its_samples_and_releases_them_on_completion() {
        let clip = Clip {
            samples: vec![0.25, 0.5],
            cursor: 0,
            loop_start: 0,
            volume: None,
            repeat: false,
        };
        let samples = clip.samples.as_ptr();
        let mut mixer = Mixer::default();
        mixer.preloaded_waves.insert(2, clip);
        let mut output = [0.0; 2];
        mixer.callback(&mut output);
        assert_eq!(output, [0.0; 2]);

        mixer.play_loaded_wave(2, false);
        assert_eq!(mixer.waves[&2].samples.as_ptr(), samples);
        mixer.callback(&mut output);
        assert_eq!(output, [0.25, 0.5]);
        mixer.play_loaded_wave(2, false);
        mixer.callback(&mut output);
        assert_eq!(output, [0.0; 2]);
    }

    #[test]
    fn mixer_applies_each_bus_and_channel_gain_independently() {
        let clip = |volume| Clip {
            samples: vec![0.25],
            cursor: 0,
            loop_start: 0,
            volume,
            repeat: true,
        };
        let mut mixer = Mixer {
            bgm: Some(clip(None)),
            loop_bgm: Some(IntroLoop {
                intro: None,
                body: clip(None),
            }),
            waves: BTreeMap::from([(0, clip(None)), (1, clip(Some(0.25)))]),
            volumes: [0.0, 1.0, 0.5],
            ..Mixer::default()
        };
        let mut output = [0.0];
        mixer.callback(&mut output);
        assert_eq!(output, [0.4375]);
        mixer.wave_gain = 0.5;
        mixer.interface_sound = Some(Clip {
            repeat: false,
            ..clip(None)
        });
        mixer.callback(&mut output);
        assert_eq!(output, [0.34375]);
        assert!(mixer.interface_sound.is_none());
        assert!(mixer.waves.contains_key(&0));
        mixer.callback(&mut output);
        assert_eq!(output, [0.28125]);
        mixer.wave_muted = true;
        mixer.callback(&mut output);
        assert_eq!(output, [0.125]);
    }
}
