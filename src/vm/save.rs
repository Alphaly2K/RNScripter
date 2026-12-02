// SPDX-License-Identifier: LGPL-2.1-only

use super::*;

const MAGIC: &[u8] = b"RNS\0";
const GLOBAL_MAGIC: &[u8] = b"RNG\0";
const LABEL_LOG_MAGIC: &[u8] = b"RNL\0";
const FILE_LOG_MAGIC: &[u8] = b"RNF\0";
const VERSION: u8 = 1;

#[derive(Deserialize)]
struct SlotHeader {
    script: [u8; 32],
    #[serde(default)]
    slot_caption: Option<String>,
}

#[cfg(feature = "desktop-io")]
pub(crate) fn slot_script_digest(data: &[u8]) -> Result<[u8; 32], SaveError> {
    Ok(decode::<SlotHeader>(MAGIC, data)?.script)
}

#[derive(Debug)]
pub enum SaveError {
    Faulted,
    InvalidHeader,
    UnsupportedVersion(u8),
    WrongScript,
    InvalidState(&'static str),
    Format(serde_json::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Faulted => f.write_str("cannot save a VM that has stopped with an error"),
            Self::InvalidHeader => f.write_str("invalid RNScripter save header"),
            Self::UnsupportedVersion(version) => write!(f, "unsupported save version {version}"),
            Self::WrongScript => f.write_str("save was created from a different script"),
            Self::InvalidState(message) => write!(f, "invalid save state: {message}"),
            Self::Format(error) => write!(f, "invalid save data: {error}"),
        }
    }
}

impl Error for SaveError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Format(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct LoopingAudio {
    bgm: Option<String>,
    #[serde(default)]
    bgm_loop_offset_ms: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    loop_bgm: Option<[String; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    legacy_wave: Option<String>,
    waves: BTreeMap<u16, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    preloaded_waves: BTreeMap<u16, String>,
}

impl LoopingAudio {
    pub(super) fn update(&mut self, event: &AudioEvent) {
        match event {
            AudioEvent::StopAll => *self = Self::default(),
            AudioEvent::Volume { .. }
            | AudioEvent::ChannelVolume { .. }
            | AudioEvent::InterfaceSound { .. }
            | AudioEvent::BgmFadeIn { .. } => {}
            AudioEvent::Bgm { path, repeat } => {
                self.bgm = repeat.then(|| path.clone());
                self.bgm_loop_offset_ms = 0;
            }
            AudioEvent::BgmLoopPoint { path, offset_ms } => {
                self.bgm = Some(path.clone());
                self.bgm_loop_offset_ms = *offset_ms;
            }
            AudioEvent::StopBgm | AudioEvent::BgmFadeOut { .. } => {
                self.bgm = None;
                self.bgm_loop_offset_ms = 0;
            }
            AudioEvent::LoopBgm { intro, body } => {
                self.loop_bgm = Some([intro.clone(), body.clone()]);
            }
            AudioEvent::StopLoopBgm => self.loop_bgm = None,
            AudioEvent::LegacyWave { path, repeat } => {
                self.legacy_wave = repeat.then(|| path.clone());
            }
            AudioEvent::StopLegacyWave => self.legacy_wave = None,
            AudioEvent::Wave {
                channel,
                path,
                repeat,
            } => {
                self.preloaded_waves.remove(channel);
                if *repeat {
                    self.waves.insert(*channel, path.clone());
                } else {
                    self.waves.remove(channel);
                }
            }
            AudioEvent::LoadWave { channel, path } => {
                self.waves.remove(channel);
                self.preloaded_waves.insert(*channel, path.clone());
            }
            AudioEvent::PlayLoadedWave { channel, repeat } => {
                let loaded = self.preloaded_waves.remove(channel);
                if !repeat {
                    self.waves.remove(channel);
                } else if let Some(path) = loaded {
                    self.waves.insert(*channel, path);
                }
            }
            AudioEvent::StopWave { channel } => {
                self.waves.remove(channel);
                self.preloaded_waves.remove(channel);
            }
        }
    }

    fn restart(&self) -> Vec<AudioEvent> {
        let bgm = self.bgm.iter().map(|path| {
            if self.bgm_loop_offset_ms == 0 {
                AudioEvent::Bgm {
                    path: path.clone(),
                    repeat: true,
                }
            } else {
                AudioEvent::BgmLoopPoint {
                    path: path.clone(),
                    offset_ms: self.bgm_loop_offset_ms,
                }
            }
        });
        let loop_bgm = self
            .loop_bgm
            .iter()
            .map(|[intro, body]| AudioEvent::LoopBgm {
                intro: intro.clone(),
                body: body.clone(),
            });
        let legacy_wave = self.legacy_wave.iter().map(|path| AudioEvent::LegacyWave {
            path: path.clone(),
            repeat: true,
        });
        let preloaded_waves =
            self.preloaded_waves
                .iter()
                .map(|(&channel, path)| AudioEvent::LoadWave {
                    channel,
                    path: path.clone(),
                });
        let waves = self.waves.iter().map(|(&channel, path)| AudioEvent::Wave {
            channel,
            path: path.clone(),
            repeat: true,
        });
        std::iter::once(AudioEvent::StopAll)
            .chain(bgm)
            .chain(loop_bgm)
            .chain(legacy_wave)
            .chain(preloaded_waves)
            .chain(waves)
            .collect()
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct LoadReturn {
    depth: usize,
    pause: Option<SavedPause>,
    effect: Option<Effect>,
    shake: Option<Shake>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Snapshot {
    script: [u8; 32],
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    wait_escapes: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    slot_caption: Option<String>,
    pc: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_jump_marker: Option<usize>,
    calls: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text_hook: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pretext_hook: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pretext_depth: Option<usize>,
    #[serde(default)]
    dialogue_continued: bool,
    #[serde(default)]
    dialogue_page_break_pending: bool,
    #[serde(default)]
    dialogue_log: DialogueLog,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    load_hook: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    load_return: Option<LoadReturn>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    text_waits: BTreeMap<usize, bool>,
    #[serde(default)]
    linepage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    linepage2: bool,
    #[serde(default, skip_serializing_if = "ClickText::is_default")]
    click_text: ClickText,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    deferred_click_text: BTreeMap<usize, DeferredClickText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    autoclick_ms: Option<u32>,
    #[serde(default)]
    auto_mode: bool,
    #[serde(default)]
    click_mode: ClickMode,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    auto_mode_menu: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    read_tracking: bool,
    #[serde(default = "default_true")]
    skip_read_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    wave_during_skip: bool,
    #[serde(default = "default_auto_mode_time")]
    auto_mode_time: i32,
    #[serde(default)]
    dialogue_characters: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text_delay_ms: Option<i32>,
    #[serde(default = "default_text_speeds")]
    default_text_speeds: [u32; 3],
    #[serde(default = "default_true")]
    saving_allowed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    manual_save_points: bool,
    #[serde(default = "default_true")]
    page_save_point_pending: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    restore_save_point: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    save_checkpoint: Option<Box<Snapshot>>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    subroutines: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    call_arguments: BTreeMap<usize, Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    loops: Vec<ForLoop>,
    numbers: BTreeMap<u16, i32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    numeric_limits: BTreeMap<u16, [i32; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    arrays: BTreeMap<u16, NumericArray>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    csv: Option<CsvFile>,
    strings: BTreeMap<u16, String>,
    number_aliases: BTreeMap<String, i32>,
    string_aliases: BTreeMap<String, String>,
    scene: Scene,
    staged_background: Background,
    #[serde(default, skip_serializing_if = "SceneFilter::is_identity")]
    staged_filter: SceneFilter,
    staged_sprites: BTreeMap<u16, Sprite>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    staged_extended_sprites: BTreeMap<u16, Sprite>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    staged_bars: BTreeMap<u16, Bar>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    staged_number_displays: BTreeMap<u16, Sprite>,
    staged_standing: BTreeMap<StandingPosition, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    staged_standing_animations: BTreeMap<StandingPosition, StandingAnimation>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    staged_standing_baselines: BTreeMap<StandingPosition, i32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    staged_standing_opacity: BTreeMap<StandingPosition, u8>,
    #[serde(default = "default_standing_order")]
    staged_standing_order: [Option<StandingPosition>; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    standing_baseline: Option<i32>,
    buttons: Vec<Button>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sprite_buttons: Vec<SpriteButton>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    choice_buttons: BTreeMap<i32, TextChoiceButton>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    custom_choices: Vec<CustomChoice>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    button_controls: BTreeMap<i32, Vec<SpriteControl>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    button_poses: BTreeMap<i32, ButtonPoses>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    button_default_controls: Option<Vec<SpriteControl>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pressed_button: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hovered_button: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    button_timeout_ms: Option<u32>,
    #[serde(default)]
    button_timeout_waits_for_voice: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    button_hover_range: Option<[i32; 2]>,
    #[serde(default)]
    button_on_press: bool,
    #[serde(default)]
    button_keys: ButtonKeys,
    #[serde(default)]
    button_wheel_enabled: bool,
    #[serde(default)]
    button_escape_space_enabled: bool,
    effects: BTreeMap<u16, Effect>,
    #[serde(default)]
    effect_blank_ms: u32,
    #[serde(default)]
    effect_skip_disabled: bool,
    #[serde(default)]
    effect_cut: bool,
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version_text: Option<String>,
    archive_enabled: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    nsa_directory: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    active_nsa_directory: String,
    #[serde(default)]
    file_log_enabled: bool,
    #[serde(default)]
    image_transparency: ImageTransparency,
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    pending_image_reads: VecDeque<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sar_paths: Vec<String>,
    globals_enabled: bool,
    right_menu_enabled: bool,
    #[serde(default)]
    keep_text_during_effects: bool,
    #[serde(default)]
    keep_text_during_buttons: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_chip: Option<u16>,
    right_menu: Vec<MenuItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    menu_bar: Option<Vec<MenuBarEntry>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    menu_window_style: Option<MenuWindowStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    menu_select_colors: Option<MenuSelectColors>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lookback_color: Option<[u8; 3]>,
    #[serde(default)]
    menu_sounds: [String; 7],
    #[serde(default)]
    choice_sounds: [String; 3],
    #[serde(default)]
    save_menu: SaveMenu,
    #[serde(default)]
    click_sounds: [String; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text_sprite_font: Option<TextSpriteFont>,
    looping_audio: LoopingAudio,
    #[serde(default)]
    bgm_fade_in_ms: u32,
    #[serde(default)]
    bgm_fade_out_ms: u32,
    #[serde(default)]
    script_elapsed_ms: u64,
    #[serde(default)]
    last_button_wait_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_button_event: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    last_button_down: bool,
    #[serde(default)]
    return_value: i32,
    #[serde(default)]
    random_state: u64,
    pause: Option<SavedPause>,
}

fn default_true() -> bool {
    true
}

impl Snapshot {
    fn sprites_mut(&mut self) -> impl Iterator<Item = &mut Sprite> {
        self.scene
            .sprites
            .values_mut()
            .chain(self.scene.extended_sprites.values_mut())
            .chain(self.scene.number_displays.values_mut())
            .chain(self.staged_sprites.values_mut())
            .chain(self.staged_extended_sprites.values_mut())
            .chain(self.staged_number_displays.values_mut())
    }
}

#[derive(Serialize, Deserialize)]
struct Globals {
    script: [u8; 32],
    numbers: BTreeMap<u16, i32>,
    strings: BTreeMap<u16, String>,
}

#[derive(Serialize, Deserialize)]
struct FileLog {
    script: [u8; 32],
    images: BTreeSet<String>,
}

#[derive(Serialize, Deserialize)]
struct LabelLog {
    script: [u8; 32],
    labels: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    read_positions: BTreeSet<(usize, usize)>,
}

#[derive(Clone, Serialize, Deserialize)]
enum SavedPause {
    Advance {
        clear_page: bool,
        #[serde(default)]
        dialogue: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remaining_ms: Option<u64>,
    },
    LeftOrRightClick,
    Choice {
        options: Vec<String>,
        targets: Vec<usize>,
        #[serde(default, skip_serializing_if = "ChoiceMode::is_jump")]
        mode: ChoiceMode,
    },
    Button {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slot: Option<NumberTarget>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        event_slot: Option<u16>,
        preserve: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remaining_ms: Option<u64>,
        #[serde(default)]
        elapsed_ms: u64,
        #[serde(default)]
        timeout_advances_text: bool,
        #[serde(default)]
        text_wait: bool,
        #[serde(default)]
        wait_for_voice: bool,
        #[serde(default)]
        voice_started: bool,
    },
    RevealText {
        remaining_ms: u64,
        delay_ms: u32,
        wait: TextWait,
    },
    Timer {
        remaining_ms: u64,
        skippable: bool,
    },
    System(SystemRequest),
    ReadCsv(String),
    WriteCsv {
        path: String,
        bytes: Vec<u8>,
    },
    CaptureScreenshot {
        width: u32,
        height: u32,
    },
    SaveScreenshot(String),
    DeleteScreenshot,
    FileExists {
        path: String,
        destination: NumberTarget,
    },
    CheckKey {
        name: String,
        destination: NumberTarget,
    },
    SaveSlot {
        slot: u16,
        write: bool,
    },
    LocalClock {
        date: bool,
        fields: [NumberTarget; 3],
    },
    SaveSlotTime {
        slot: u16,
        fields: [NumberTarget; 4],
    },
    SaveSlotCaption {
        slot: u16,
        destination: u16,
    },
    SaveSlotExists {
        slot: u16,
        destination: NumberTarget,
    },
    MovePointer([i32; 2]),
    SpriteSize {
        sprite: u16,
        width: NumberTarget,
        height: NumberTarget,
        cells: Option<NumberTarget>,
    },
    Message {
        title: String,
        text: String,
    },
    Confirm {
        title: String,
        text: String,
        yes_no: bool,
        destination: NumberTarget,
    },
    End,
}

impl SavedPause {
    fn validate(
        &self,
        arrays: &BTreeMap<u16, NumericArray>,
        staged_sprites: &BTreeMap<u16, Sprite>,
        eof: usize,
        csv_open: bool,
    ) -> Result<(), SaveError> {
        if csv_open && matches!(self, Self::ReadCsv(_) | Self::WriteCsv { .. }) {
            return Err(SaveError::InvalidState("invalid CSV state"));
        }
        if matches!(self, Self::WriteCsv { bytes, .. } if bytes.len() > csv::MAX_BYTES) {
            return Err(SaveError::InvalidState("CSV output exceeds its size limit"));
        }
        if matches!(self, Self::CaptureScreenshot { width, height }
            if !(1..=super::MAX_SCREENSHOT_DIMENSION).contains(width)
                || !(1..=super::MAX_SCREENSHOT_DIMENSION).contains(height))
        {
            return Err(SaveError::InvalidState("screenshot exceeds its size limit"));
        }
        let pending_targets = match self {
            SavedPause::Choice {
                mode: ChoiceMode::Number(target),
                ..
            } => [Some(*target), None, None, None],
            SavedPause::Button {
                slot: None,
                event_slot: None,
                ..
            } => {
                return Err(SaveError::InvalidState("button wait has no destination"));
            }
            SavedPause::Button { slot, .. } => [*slot, None, None, None],
            SavedPause::FileExists { destination, .. }
            | SavedPause::CheckKey { destination, .. }
            | SavedPause::Confirm { destination, .. } => [Some(*destination), None, None, None],
            SavedPause::SaveSlot { slot: 0, .. }
            | SavedPause::SaveSlotCaption { slot: 0, .. }
            | SavedPause::SaveSlotTime { slot: 0, .. } => {
                return Err(SaveError::InvalidState("invalid save slot request"));
            }
            SavedPause::SaveSlotTime { fields, .. } => fields.map(Some),
            SavedPause::LocalClock { fields, .. } => {
                let [first, second, third] = fields.map(Some);
                [first, second, third, None]
            }
            SavedPause::SaveSlotExists { slot, destination } => {
                if *slot == 0 {
                    return Err(SaveError::InvalidState("invalid save slot request"));
                }
                [Some(*destination), None, None, None]
            }
            SavedPause::SpriteSize {
                sprite,
                width,
                height,
                cells,
            } => {
                if staged_sprites
                    .get(sprite)
                    .is_none_or(|info| info.cell_count().is_err())
                {
                    return Err(SaveError::InvalidState("invalid sprite size request"));
                }
                [Some(*width), Some(*height), *cells, None]
            }
            _ => [None; 4],
        };
        if pending_targets.into_iter().flatten().any(|target| {
            let NumberTarget::Array { slot, index } = target else {
                return false;
            };
            !arrays
                .get(&slot)
                .is_some_and(|array| array.contains_offset(index))
        }) {
            return Err(SaveError::InvalidState("invalid array destination"));
        }
        if let SavedPause::Choice {
            options,
            targets,
            mode,
        } = self
            && (options.is_empty()
                || options.len() != targets.len()
                || targets.iter().any(|&target| match mode {
                    ChoiceMode::Number(_) => target > i32::MAX as usize,
                    _ => target > eof,
                }))
        {
            return Err(SaveError::InvalidState("invalid choice targets"));
        }
        Ok(())
    }

    fn capture(pause: &Pause, now_ms: u64) -> Self {
        match pause {
            Pause::Advance {
                clear_page,
                dialogue,
                deadline_ms,
            } => Self::Advance {
                clear_page: *clear_page,
                dialogue: *dialogue,
                remaining_ms: deadline_ms.map(|at| at.saturating_sub(now_ms)),
            },
            Pause::LeftOrRightClick => Self::LeftOrRightClick,
            Pause::Choice {
                options,
                targets,
                mode,
                ..
            } => Self::Choice {
                options: options.clone(),
                targets: targets.clone(),
                mode: *mode,
            },
            Pause::Button {
                slot,
                event_slot,
                preserve,
                deadline_ms,
                started_ms,
                timeout_advances_text,
                text_wait,
                wait_for_voice,
                voice_started,
            } => Self::Button {
                slot: *slot,
                event_slot: *event_slot,
                preserve: *preserve,
                text_wait: *text_wait,
                remaining_ms: deadline_ms.map(|deadline| deadline.saturating_sub(now_ms)),
                elapsed_ms: super::elapsed_ms(now_ms, *started_ms),
                timeout_advances_text: *timeout_advances_text,
                wait_for_voice: *wait_for_voice,
                voice_started: *voice_started,
            },
            Pause::RevealText {
                next_at_ms,
                delay_ms,
                wait,
            } => Self::RevealText {
                remaining_ms: next_at_ms.saturating_sub(now_ms),
                delay_ms: *delay_ms,
                wait: *wait,
            },
            Pause::Timer {
                until_ms,
                skippable,
            } => Self::Timer {
                remaining_ms: until_ms.saturating_sub(now_ms),
                skippable: *skippable,
            },
            Pause::System(request) => Self::System(*request),
            Pause::ReadCsv(path) => Self::ReadCsv(path.clone()),
            Pause::WriteCsv { path, bytes } => Self::WriteCsv {
                path: path.clone(),
                bytes: bytes.clone(),
            },
            Pause::CaptureScreenshot { width, height } => Self::CaptureScreenshot {
                width: *width,
                height: *height,
            },
            Pause::SaveScreenshot(path) => Self::SaveScreenshot(path.clone()),
            Pause::DeleteScreenshot => Self::DeleteScreenshot,
            Pause::FileExists { path, destination } => Self::FileExists {
                path: path.clone(),
                destination: *destination,
            },
            Pause::CheckKey { name, destination } => Self::CheckKey {
                name: name.clone(),
                destination: *destination,
            },
            Pause::SaveSlot { slot, write, .. } => Self::SaveSlot {
                slot: *slot,
                write: *write,
            },
            Pause::LocalClock { date, fields } => Self::LocalClock {
                date: *date,
                fields: *fields,
            },
            Pause::SaveSlotTime { slot, fields } => Self::SaveSlotTime {
                slot: *slot,
                fields: *fields,
            },
            Pause::SaveSlotCaption { slot, destination } => Self::SaveSlotCaption {
                slot: *slot,
                destination: *destination,
            },
            Pause::SaveSlotExists { slot, destination } => Self::SaveSlotExists {
                slot: *slot,
                destination: *destination,
            },
            Pause::MovePointer(position) => Self::MovePointer(*position),
            Pause::SpriteSize {
                sprite,
                width,
                height,
                cells,
            } => Self::SpriteSize {
                sprite: *sprite,
                width: *width,
                height: *height,
                cells: *cells,
            },
            Pause::Message { title, text } => Self::Message {
                title: title.clone(),
                text: text.clone(),
            },
            Pause::Confirm {
                title,
                text,
                yes_no,
                destination,
            } => Self::Confirm {
                title: title.clone(),
                text: text.clone(),
                yes_no: *yes_no,
                destination: *destination,
            },
            Pause::End => Self::End,
        }
    }

    fn restore(self, now_ms: u64) -> Pause {
        match self {
            Self::Advance {
                clear_page,
                dialogue,
                remaining_ms,
            } => Pause::Advance {
                clear_page,
                dialogue,
                deadline_ms: remaining_ms.map(|remaining| now_ms.saturating_add(remaining)),
            },
            Self::LeftOrRightClick => Pause::LeftOrRightClick,
            Self::Choice {
                options,
                targets,
                mode,
            } => Pause::Choice {
                options,
                display_options: None,
                targets,
                mode,
            },
            Self::Button {
                slot,
                event_slot,
                preserve,
                remaining_ms,
                elapsed_ms,
                timeout_advances_text,
                text_wait,
                wait_for_voice,
                voice_started,
            } => Pause::Button {
                slot,
                event_slot,
                // Older saves marked textbtnwait as clearing button definitions.
                preserve: preserve || text_wait,
                text_wait,
                deadline_ms: remaining_ms.map(|remaining| now_ms.saturating_add(remaining)),
                started_ms: i128::from(now_ms) - i128::from(elapsed_ms),
                timeout_advances_text,
                wait_for_voice,
                voice_started,
            },
            Self::RevealText {
                remaining_ms,
                delay_ms,
                wait,
            } => Pause::RevealText {
                next_at_ms: now_ms.saturating_add(remaining_ms),
                delay_ms,
                wait,
            },
            Self::Timer {
                remaining_ms,
                skippable,
            } => Pause::Timer {
                until_ms: now_ms.saturating_add(remaining_ms),
                skippable,
            },
            Self::System(request) => Pause::System(request),
            Self::ReadCsv(path) => Pause::ReadCsv(path),
            Self::WriteCsv { path, bytes } => Pause::WriteCsv { path, bytes },
            Self::CaptureScreenshot { width, height } => Pause::CaptureScreenshot { width, height },
            Self::SaveScreenshot(path) => Pause::SaveScreenshot(path),
            Self::DeleteScreenshot => Pause::DeleteScreenshot,
            Self::FileExists { path, destination } => Pause::FileExists { path, destination },
            Self::CheckKey { name, destination } => Pause::CheckKey { name, destination },
            Self::SaveSlot { slot, write } => Pause::SaveSlot {
                slot,
                write,
                caption: None,
            },
            Self::LocalClock { date, fields } => Pause::LocalClock { date, fields },
            Self::SaveSlotTime { slot, fields } => Pause::SaveSlotTime { slot, fields },
            Self::SaveSlotCaption { slot, destination } => {
                Pause::SaveSlotCaption { slot, destination }
            }
            Self::SaveSlotExists { slot, destination } => {
                Pause::SaveSlotExists { slot, destination }
            }
            Self::MovePointer(position) => Pause::MovePointer(position),
            Self::SpriteSize {
                sprite,
                width,
                height,
                cells,
            } => Pause::SpriteSize {
                sprite,
                width,
                height,
                cells,
            },
            Self::Message { title, text } => Pause::Message { title, text },
            Self::Confirm {
                title,
                text,
                yes_no,
                destination,
            } => Pause::Confirm {
                title,
                text,
                yes_no,
                destination,
            },
            Self::End => Pause::End,
        }
    }
}

impl Vm<'_> {
    #[cfg(feature = "desktop-io")]
    pub(crate) fn script_digest(&self) -> [u8; 32] {
        self.program.digest
    }

    /// Serialize the state using the most recently supplied clock.
    pub fn save_state(&self) -> Result<Vec<u8>, SaveError> {
        self.save_state_at(self.last_now_ms)
    }

    /// Serialize the state and capture the timer delay remaining at `now_ms`.
    pub fn save_state_at(&self, now_ms: u64) -> Result<Vec<u8>, SaveError> {
        encode(MAGIC, &self.snapshot_at(now_ms, true)?)
    }

    /// Serialize a slot write, using the script's last save point when one is active.
    pub fn save_game_at(&self, now_ms: u64) -> Result<Vec<u8>, SaveError> {
        if self.fault.is_some() {
            return Err(SaveError::Faulted);
        }
        let mut state = if let Some(checkpoint) = &self.save_checkpoint {
            let mut state = checkpoint.as_ref().clone();
            state.slot_caption = self.pending_save_caption();
            state.restore_save_point = state.manual_save_points;
            state
        } else {
            self.snapshot_at(now_ms, true)?
        };
        state.scene.screen_blits.clear();
        encode(MAGIC, &state)
    }

    fn pending_save_caption(&self) -> Option<String> {
        match &self.pause {
            Some(Pause::SaveSlot {
                write: true,
                caption,
                ..
            }) => caption.clone(),
            _ => None,
        }
    }

    pub(super) fn capture_save_checkpoint(
        &mut self,
        now_ms: u64,
        pc: usize,
    ) -> Result<(), SaveError> {
        let mut checkpoint = self.snapshot_at(now_ms, false)?;
        checkpoint.scene.screen_blits.clear();
        checkpoint.pc = pc;
        checkpoint.saving_allowed = true;
        self.save_checkpoint = Some(Box::new(checkpoint));
        Ok(())
    }

    fn snapshot_at(&self, now_ms: u64, include_save_point: bool) -> Result<Snapshot, SaveError> {
        if self.fault.is_some() {
            return Err(SaveError::Faulted);
        }
        let mut numbers = self.numbers.clone();
        let mut strings = self.strings.clone();
        if self.globals_enabled {
            let start = self.program.global_start;
            numbers.split_off(&start);
            strings.split_off(&start);
        }
        let mut state = Snapshot {
            script: self.program.digest,
            wait_escapes: self.program.has_wait_escapes,
            slot_caption: self.pending_save_caption(),
            pc: self.pc,
            last_jump_marker: self.last_jump_marker,
            calls: self.calls.clone(),
            text_hook: self.text_hook,
            pretext_hook: self.pretext_hook,
            pretext_depth: self.pretext_depth,
            dialogue_continued: self.dialogue_continued,
            dialogue_page_break_pending: self.dialogue_page_break_pending,
            dialogue_log: self.dialogue_log.clone(),
            load_hook: self.load_hook,
            load_return: self.load_return.clone(),
            text_waits: self.text_waits.clone(),
            linepage: self.linepage,
            linepage2: self.linepage2,
            click_text: self.click_text.clone(),
            deferred_click_text: self.deferred_click_text.clone(),
            autoclick_ms: self.autoclick_ms,
            auto_mode: self.auto_mode,
            click_mode: self.click_mode,
            auto_mode_menu: self.auto_mode_menu,
            read_tracking: self.read_tracking,
            skip_read_only: self.skip_read_only,
            wave_during_skip: self.wave_during_skip,
            auto_mode_time: self.auto_mode_time,
            dialogue_characters: self.dialogue_characters,
            text_delay_ms: self.text_delay_ms,
            default_text_speeds: self.default_text_speeds,
            saving_allowed: self.saving_allowed,
            manual_save_points: self.manual_save_points,
            page_save_point_pending: self.page_save_point_pending,
            restore_save_point: false,
            save_checkpoint: if include_save_point {
                self.save_checkpoint.clone()
            } else {
                None
            },
            subroutines: self.subroutines.clone(),
            call_arguments: self.call_arguments.clone(),
            loops: self.loops.clone(),
            numbers,
            numeric_limits: self.numeric_limits.clone(),
            arrays: self.arrays.clone(),
            csv: self.csv.clone(),
            strings,
            number_aliases: self.number_aliases.clone(),
            string_aliases: self.string_aliases.clone(),
            scene: self.scene.clone(),
            staged_background: self.staged_background.clone(),
            staged_filter: self.staged_filter,
            staged_sprites: self.staged_sprites.clone(),
            staged_extended_sprites: self.staged_extended_sprites.clone(),
            staged_bars: self.staged_bars.clone(),
            staged_number_displays: self.staged_number_displays.clone(),
            staged_standing: self.staged_standing.clone(),
            staged_standing_animations: self.staged_standing_animations.clone(),
            staged_standing_baselines: self.staged_standing_baselines.clone(),
            staged_standing_opacity: self.staged_standing_opacity.clone(),
            staged_standing_order: self.staged_standing_order,
            standing_baseline: self.standing_baseline,
            buttons: self.buttons.clone(),
            sprite_buttons: self.sprite_buttons.clone(),
            choice_buttons: self.choice_buttons.clone(),
            custom_choices: self.custom_choices.clone(),
            button_controls: self.button_controls.clone(),
            button_poses: self.button_poses.clone(),
            button_default_controls: self.button_default_controls.clone(),
            pressed_button: self.pressed_button,
            hovered_button: self.hovered_button,
            button_timeout_ms: self.button_timeout_ms,
            button_timeout_waits_for_voice: self.button_timeout_waits_for_voice,
            button_hover_range: self.button_hover_range,
            button_on_press: self.button_on_press,
            button_keys: self.button_keys,
            button_wheel_enabled: self.button_wheel_enabled,
            button_escape_space_enabled: self.button_escape_space_enabled,
            effects: self.effects.clone(),
            effect_blank_ms: self.effect_blank_ms,
            effect_skip_disabled: self.effect_skip_disabled,
            effect_cut: self.effect_cut,
            title: self.title.clone(),
            version_text: self.version_text.clone(),
            archive_enabled: self.archive_enabled,
            nsa_directory: self.nsa_directory.clone(),
            active_nsa_directory: self.active_nsa_directory.clone(),
            file_log_enabled: self.file_log_enabled,
            image_transparency: self.image_transparency,
            pending_image_reads: self.pending_image_reads.clone(),
            sar_paths: self.sar_paths.clone(),
            globals_enabled: self.globals_enabled,
            right_menu_enabled: self.right_menu_enabled,
            keep_text_during_effects: self.keep_text_during_effects,
            keep_text_during_buttons: self.keep_text_during_buttons,
            window_chip: self.window_chip,
            right_menu: self.right_menu.clone(),
            menu_bar: self.menu_bar.clone(),
            menu_window_style: self.menu_window_style,
            menu_select_colors: self.menu_select_colors,
            lookback_color: self.lookback_color,
            menu_sounds: self.menu_sounds.clone(),
            choice_sounds: self.choice_sounds.clone(),
            save_menu: self.save_menu.clone(),
            click_sounds: self.click_sounds.clone(),
            text_sprite_font: self.text_sprite_font.clone(),
            looping_audio: self.looping_audio.clone(),
            bgm_fade_in_ms: self.bgm_fade_in_ms,
            bgm_fade_out_ms: self.bgm_fade_out_ms,
            script_elapsed_ms: self.script_elapsed_ms(now_ms),
            last_button_wait_ms: self.last_button_wait_ms,
            last_button_event: self.last_button_event.clone(),
            last_button_down: self.last_button_down,
            return_value: self.return_value,
            random_state: self.random_state,
            pause: self
                .pause
                .as_ref()
                .filter(|pause| {
                    !matches!(
                        pause,
                        Pause::System(SystemRequest::Save) | Pause::SaveSlot { write: true, .. }
                    )
                })
                .map(|pause| SavedPause::capture(pause, now_ms)),
        };
        for sprite in state.sprites_mut() {
            sprite.capture_animation(now_ms);
        }
        for portrait in state
            .scene
            .standing_animations
            .values_mut()
            .chain(state.staged_standing_animations.values_mut())
        {
            portrait.capture(now_ms);
        }
        Ok(state)
    }

    /// Restore a save for the same script at the caller's current clock.
    /// The next `take_audio()` begins with `StopAll`, followed by the saved
    /// looping tracks, which restart from their beginning.
    pub fn restore_state(&mut self, data: &[u8], now_ms: u64) -> Result<(), SaveError> {
        let mut state: Snapshot = decode(MAGIC, data)?;
        if state.script != self.program.digest {
            return Err(SaveError::WrongScript);
        }
        let program = self
            .program
            .for_save(state.wait_escapes)
            .ok_or(SaveError::InvalidState(
                "incompatible dialogue instructions",
            ))?;
        if (!state.file_log_enabled && !state.pending_image_reads.is_empty())
            || state.pending_image_reads.iter().any(String::is_empty)
        {
            return Err(SaveError::InvalidState("invalid pending image access"));
        }
        if state.restore_save_point
            && (!state.manual_save_points
                || !state.saving_allowed
                || state.save_checkpoint.is_some())
        {
            return Err(SaveError::InvalidState("invalid save point"));
        }
        if state.save_checkpoint.as_ref().is_some_and(|checkpoint| {
            !checkpoint.saving_allowed
                || checkpoint.script != state.script
                || checkpoint.wait_escapes != state.wait_escapes
                || checkpoint.save_checkpoint.is_some()
                || checkpoint.restore_save_point
        }) {
            return Err(SaveError::InvalidState("invalid save checkpoint"));
        }
        if state.restore_save_point {
            // A slot already contains the checkpoint, so the file stores one copy.
            state.restore_save_point = false;
            state.save_checkpoint = Some(Box::new(state.clone()));
        }
        if !state
            .scene
            .line_break_rules
            .valid_for_text(&state.scene.text)
        {
            return Err(SaveError::InvalidState("invalid dialogue layout"));
        }
        let mut previous_end = 0;
        for span in &state.scene.ruby_spans {
            if span.start < previous_end
                || span.start >= span.end
                || span.reading.is_empty()
                || state
                    .scene
                    .text
                    .get(span.start..span.end)
                    .is_none_or(|base| base.contains('\n'))
            {
                return Err(SaveError::InvalidState("invalid ruby annotation"));
            }
            previous_end = span.end;
        }
        let valid_reveal = match (&state.pause, state.scene.visible_text_end) {
            (Some(SavedPause::RevealText { delay_ms, .. }), Some(end)) => {
                *delay_ms > 0 && end > 0 && state.scene.text.is_char_boundary(end)
            }
            (Some(SavedPause::RevealText { .. }), None) | (_, Some(_)) => false,
            _ => true,
        };
        if !valid_reveal {
            return Err(SaveError::InvalidState("invalid dialogue reveal"));
        }
        if !translation::valid_spans(&state.scene.text, &state.scene.translation_spans)
            || !state.dialogue_log.valid_translation_spans()
        {
            return Err(SaveError::InvalidState(
                "invalid dialogue translation range",
            ));
        }
        let eof = program.ops.len();
        if state.pc > eof || state.calls.iter().any(|&target| target > eof) {
            return Err(SaveError::InvalidState("instruction address out of range"));
        }
        if state.deferred_click_text.iter().any(|(&depth, deferred)| {
            let address = if depth == state.calls.len() {
                Some(state.pc)
            } else {
                state.calls.get(depth).copied()
            };
            address != Some(deferred.address)
                || !match program.ops.get(deferred.address).map(|located| &located.op) {
                    Some(Op::Command { name, .. }) => {
                        deferred.puttext
                            && matches!(
                                name.strip_prefix('_').unwrap_or(name),
                                "puttext" | "if" | "notif"
                            )
                    }
                    Some(Op::Text { .. }) => !deferred.puttext,
                    _ => false,
                }
        }) {
            return Err(SaveError::InvalidState("invalid clickstr continuation"));
        }
        if state.last_jump_marker.is_some_and(|marker| {
            !matches!(
                program.ops.get(marker).map(|located| &located.op),
                Some(Op::JumpMarker)
            )
        }) {
            return Err(SaveError::InvalidState("invalid jump marker"));
        }
        if state.load_hook.is_some_and(|target| target > eof) {
            return Err(SaveError::InvalidState("invalid load callback target"));
        }
        if state.pretext_hook.is_some_and(|target| target > eof)
            || state.pretext_depth.is_some_and(|depth| {
                depth == 0
                    || depth > state.calls.len()
                    || Self::pretext_line(&program, state.calls[depth - 1]).is_none()
            })
        {
            return Err(SaveError::InvalidState("invalid pretext callback"));
        }
        if state.text_hook.is_some_and(|target| target > eof)
            || state
                .text_waits
                .keys()
                .any(|&depth| depth == 0 || depth > state.calls.len())
        {
            return Err(SaveError::InvalidState("invalid dialogue continuation"));
        }
        if state
            .call_arguments
            .keys()
            .any(|&depth| depth == 0 || depth > state.calls.len())
        {
            return Err(SaveError::InvalidState("invalid user command continuation"));
        }
        if state.loops.iter().any(|frame| {
            frame.body == 0 || frame.body > eof || frame.call_depth > state.calls.len()
        }) || state
            .loops
            .windows(2)
            .any(|pair| pair[0].call_depth > pair[1].call_depth)
        {
            return Err(SaveError::InvalidState("invalid for loop continuation"));
        }
        if state.csv.as_ref().is_some_and(|csv| !csv.valid()) {
            return Err(SaveError::InvalidState("invalid CSV state"));
        }
        if state.numeric_limits.values().any(|[min, max]| min > max) {
            return Err(SaveError::InvalidState("invalid numeric limits"));
        }
        if state.arrays.values().any(|array| !array.valid()) {
            return Err(SaveError::InvalidState("invalid numeric array"));
        }
        if state.save_menu.slots > 20 {
            return Err(SaveError::InvalidState("invalid save slot count"));
        }
        if let Some(pause) = &state.pause {
            pause.validate(
                &state.arrays,
                &state.staged_sprites,
                eof,
                state.csv.is_some(),
            )?;
        }
        if let Some(continuation) = &state.load_return {
            if continuation.depth == 0
                || continuation.depth > state.calls.len()
                || matches!(continuation.pause, Some(SavedPause::RevealText { .. }))
            {
                return Err(SaveError::InvalidState(
                    "invalid load callback continuation",
                ));
            }
            if let Some(pause) = &continuation.pause {
                pause.validate(
                    &state.arrays,
                    &state.staged_sprites,
                    eof,
                    state.csv.is_some(),
                )?;
            }
        }
        if state
            .custom_choices
            .iter()
            .any(|choice| choice.target > eof)
        {
            return Err(SaveError::InvalidState("invalid custom choice target"));
        }
        for sprite in state.sprites_mut() {
            if let Some(animation) = &mut sprite.animation {
                animation
                    .rebase(sprite.cell, now_ms)
                    .map_err(|_| SaveError::InvalidState("invalid image animation state"))?;
            }
        }
        for (portraits, animations) in [
            (&state.scene.standing, &mut state.scene.standing_animations),
            (
                &state.staged_standing,
                &mut state.staged_standing_animations,
            ),
        ] {
            for (position, portrait) in animations {
                if !portraits.contains_key(position) {
                    return Err(SaveError::InvalidState(
                        "standing animation without a portrait",
                    ));
                }
                portrait
                    .animation
                    .rebase(portrait.cell, now_ms)
                    .map_err(|_| SaveError::InvalidState("invalid standing animation state"))?;
            }
        }
        if state.globals_enabled {
            let start = self.program.global_start;
            if state.numbers.range(start..).next().is_some()
                || state.strings.range(start..).next().is_some()
            {
                return Err(SaveError::InvalidState("global variables in game save"));
            }
            state.numbers.append(&mut self.numbers.split_off(&start));
            state.strings.append(&mut self.strings.split_off(&start));
        }
        self.program = program;
        self.pc = state.pc;
        self.last_jump_marker = state.last_jump_marker;
        self.calls = state.calls;
        self.text_hook = state.text_hook;
        self.pretext_hook = state.pretext_hook;
        self.pretext_depth = state.pretext_depth;
        self.dialogue_continued = state.dialogue_continued;
        self.dialogue_page_break_pending = state.dialogue_page_break_pending;
        self.dialogue_log = state.dialogue_log;
        self.load_hook = state.load_hook;
        self.load_return = state.load_return;
        self.text_waits = state.text_waits;
        self.linepage = state.linepage;
        self.linepage2 = state.linepage2;
        self.click_text = state.click_text;
        self.deferred_click_text = state.deferred_click_text;
        self.autoclick_ms = state.autoclick_ms;
        // Older saves could leave auto mode running during a built-in choice.
        self.auto_mode = state.auto_mode && !matches!(state.pause, Some(SavedPause::Choice { .. }));
        self.auto_mode_menu = state.auto_mode_menu;
        self.click_mode = state.click_mode;
        self.read_tracking = state.read_tracking;
        self.skip_read_only = state.skip_read_only;
        self.wave_during_skip = state.wave_during_skip;
        self.auto_mode_time = state.auto_mode_time;
        self.dialogue_characters = state.dialogue_characters;
        self.text_delay_ms = state.text_delay_ms;
        self.default_text_speeds = state.default_text_speeds;
        self.saving_allowed = state.saving_allowed;
        self.manual_save_points = state.manual_save_points;
        self.page_save_point_pending = state.page_save_point_pending;
        self.save_checkpoint = state.save_checkpoint;
        self.subroutines = state.subroutines;
        self.call_arguments = state.call_arguments;
        self.loops = state.loops;
        self.numbers = state.numbers;
        self.numeric_limits = state.numeric_limits;
        self.arrays = state.arrays;
        self.csv = state.csv;
        self.strings = state.strings;
        self.number_aliases = state.number_aliases;
        self.string_aliases = state.string_aliases;
        self.scene = state.scene;
        self.staged_background = state.staged_background;
        self.staged_filter = state.staged_filter;
        self.staged_sprites = state.staged_sprites;
        self.staged_extended_sprites = state.staged_extended_sprites;
        self.staged_bars = state.staged_bars;
        self.staged_number_displays = state.staged_number_displays;
        self.staged_standing = state.staged_standing;
        self.staged_standing_animations = state.staged_standing_animations;
        self.staged_standing_baselines = state.staged_standing_baselines;
        self.staged_standing_opacity = state.staged_standing_opacity;
        self.staged_standing_order = state.staged_standing_order;
        self.standing_baseline = state.standing_baseline;
        self.buttons = state.buttons;
        self.sprite_buttons = state.sprite_buttons;
        self.choice_buttons = state.choice_buttons;
        self.custom_choices = state.custom_choices;
        self.button_controls = state.button_controls;
        self.button_poses = state.button_poses;
        self.button_default_controls = state.button_default_controls;
        self.pressed_button = state.pressed_button;
        self.hovered_button = state.hovered_button;
        self.button_timeout_ms = state.button_timeout_ms;
        self.button_timeout_waits_for_voice = state.button_timeout_waits_for_voice;
        self.button_hover_range = state.button_hover_range;
        self.button_on_press = state.button_on_press;
        self.button_keys = state.button_keys;
        self.button_wheel_enabled = state.button_wheel_enabled;
        self.button_escape_space_enabled = state.button_escape_space_enabled;
        self.effects = state.effects;
        self.effect_blank_ms = state.effect_blank_ms;
        self.effect_skip_disabled = state.effect_skip_disabled;
        self.effect_cut = state.effect_cut;
        self.title = state.title;
        self.version_text = state.version_text;
        self.archive_enabled = state.archive_enabled;
        self.nsa_directory = state.nsa_directory;
        self.active_nsa_directory = state.active_nsa_directory;
        self.file_log_enabled = state.file_log_enabled;
        self.image_transparency = state.image_transparency;
        self.pending_image_reads = state.pending_image_reads;
        self.sar_paths = state.sar_paths;
        self.globals_enabled = state.globals_enabled;
        self.right_menu_enabled = state.right_menu_enabled;
        self.keep_text_during_effects = state.keep_text_during_effects;
        self.keep_text_during_buttons = state.keep_text_during_buttons;
        self.window_chip = state.window_chip;
        self.right_menu = state.right_menu;
        self.menu_bar = state.menu_bar;
        self.menu_window_style = state.menu_window_style;
        self.menu_select_colors = state.menu_select_colors;
        self.lookback_color = state.lookback_color;
        self.menu_sounds = state.menu_sounds;
        self.choice_sounds = state.choice_sounds;
        self.save_menu = state.save_menu;
        self.click_sounds = state.click_sounds;
        self.text_sprite_font = state.text_sprite_font;
        self.stop_skip_pending = false;
        self.fast_forwarding = false;
        self.lookback_flush_pending = true;
        self.audio
            .retain(|event| matches!(event, AudioEvent::Volume { .. }));
        self.audio.extend(state.looping_audio.restart());
        self.bgm_is_ogg = state.looping_audio.bgm.as_deref().map(is_ogg);
        self.looping_audio = state.looping_audio;
        self.bgm_fade_in_ms = state.bgm_fade_in_ms;
        self.bgm_fade_out_ms = state.bgm_fade_out_ms;
        self.last_now_ms = now_ms;
        self.script_timer_origin_ms =
            Some(i128::from(now_ms) - i128::from(state.script_elapsed_ms));
        self.last_button_wait_ms = state.last_button_wait_ms;
        self.last_button_event = state.last_button_event;
        self.last_button_down = state.last_button_down;
        self.return_value = state.return_value;
        self.random_state = state.random_state;
        self.pause = state.pause.map(|pause| pause.restore(now_ms));
        self.choice_hover = matches!(self.pause, Some(Pause::Choice { .. })).then_some(0);
        if self.pressed_button.is_some() {
            let audio_count = self.audio.len();
            let looping_audio = self.looping_audio.clone();
            self.set_button_pressed(None);
            self.audio.truncate(audio_count);
            self.looping_audio = looping_audio;
        }
        if self.scene.translation_spans.is_empty() {
            self.scene.translation_spans =
                translation::legacy_spans(&self.scene.text, self.scene.text_buttons.ranges_from(0));
        }
        self.dialogue_log.recover_legacy_translation_spans();
        self.refresh_text_translations();
        self.fault = None;
        Ok(())
    }

    /// Load a game slot, exit auto mode, and run its `loadgosub` callback before resuming play.
    /// A save made inside the callback continues the existing invocation.
    pub fn load_game_at(&mut self, data: &[u8], now_ms: u64) -> Result<(), SaveError> {
        let click_mode = self.click_mode;
        self.restore_state(data, now_ms)?;
        self.click_mode = click_mode;
        if self.auto_mode {
            self.set_auto_mode(false, now_ms);
            // Older slots made inside a load hook can also hold an auto-mode deadline.
            let autoclick = self.autoclick_ms.map(u64::from);
            if let Some(continuation) = &mut self.load_return {
                match &mut continuation.pause {
                    Some(SavedPause::Advance {
                        dialogue: true,
                        remaining_ms,
                        ..
                    }) => *remaining_ms = autoclick,
                    Some(SavedPause::Button {
                        text_wait: true,
                        remaining_ms,
                        timeout_advances_text,
                        ..
                    }) if *timeout_advances_text => {
                        *remaining_ms = autoclick;
                        *timeout_advances_text = autoclick.is_some();
                    }
                    _ => {}
                }
            }
        }
        if let Some(target) = self.load_hook
            && self.load_return.is_none()
        {
            // Finish the reveal before the callback can replace the dialogue.
            if let Some(Pause::RevealText { wait, .. }) = self.pause {
                self.pause = None;
                self.finish_text(wait, now_ms);
            }
            self.calls.push(self.pc);
            self.load_return = Some(LoadReturn {
                depth: self.calls.len(),
                pause: self
                    .pause
                    .take()
                    .as_ref()
                    .map(|pause| SavedPause::capture(pause, now_ms)),
                effect: self.scene.effect.take(),
                shake: self.scene.shake.take(),
            });
            self.pc = target;
        }
        Ok(())
    }

    pub(super) fn finish_load_return(&mut self, depth: usize, resume: bool, now_ms: u64) -> Exec {
        if self
            .load_return
            .as_ref()
            .is_none_or(|continuation| continuation.depth != depth)
        {
            return Ok(());
        }
        let continuation = self.load_return.take().unwrap();
        if resume {
            if let Some(pause) = &continuation.pause {
                pause
                    .validate(
                        &self.arrays,
                        &self.staged_sprites,
                        self.program.ops.len(),
                        self.csv.is_some(),
                    )
                    .map_err(|error| error.to_string())?;
            }
            self.pause = continuation.pause.map(|pause| pause.restore(now_ms));
            self.choice_hover = matches!(self.pause, Some(Pause::Choice { .. })).then_some(0);
            self.refresh_text_translations();
            self.scene.effect = continuation.effect;
            self.scene.shake = continuation.shake;
        }
        Ok(())
    }

    /// Read a caption without restoring the saved game.
    pub fn saved_caption(&self, data: &[u8]) -> Result<Option<String>, SaveError> {
        let header: SlotHeader = decode(MAGIC, data)?;
        if header.script != self.program.digest {
            return Err(SaveError::WrongScript);
        }
        Ok(header.slot_caption)
    }

    /// Complete a pending caption read. Use `None` for an empty or missing slot.
    pub fn provide_save_caption(&mut self, caption: Option<String>) {
        if let Some(Pause::SaveSlotCaption { destination, .. }) = self.pause {
            self.strings
                .insert(destination, caption.unwrap_or_default());
            self.pause = None;
        }
    }

    /// Serialize the script's global variables for the host's persistent storage.
    pub fn save_globals(&self) -> Result<Vec<u8>, SaveError> {
        let start = self.program.global_start;
        encode(
            GLOBAL_MAGIC,
            &Globals {
                script: self.program.digest,
                numbers: self
                    .numbers
                    .range(start..)
                    .map(|(&slot, &value)| (slot, value))
                    .collect(),
                strings: self
                    .strings
                    .range(start..)
                    .map(|(&slot, value)| (slot, value.clone()))
                    .collect(),
            },
        )
    }

    /// Import globals before the first `run` or replace the current global values.
    pub fn restore_globals(&mut self, data: &[u8]) -> Result<(), SaveError> {
        let mut globals: Globals = decode(GLOBAL_MAGIC, data)?;
        if globals.script != self.program.digest {
            return Err(SaveError::WrongScript);
        }
        let start = self.program.global_start;
        if globals.numbers.range(..start).next().is_some()
            || globals.strings.range(..start).next().is_some()
        {
            return Err(SaveError::InvalidState("local variables in global save"));
        }
        self.numbers.split_off(&start);
        self.strings.split_off(&start);
        self.numbers.append(&mut globals.numbers);
        self.strings.append(&mut globals.strings);
        Ok(())
    }

    /// Serialize image access history independently of game slots.
    pub fn save_file_log(&self) -> Result<Vec<u8>, SaveError> {
        encode(
            FILE_LOG_MAGIC,
            &FileLog {
                script: self.program.digest,
                images: self.accessed_images.clone(),
            },
        )
    }

    /// Merge image access history for this script into the current session.
    pub fn restore_file_log(&mut self, data: &[u8]) -> Result<(), SaveError> {
        let log: FileLog = decode(FILE_LOG_MAGIC, data)?;
        if log.script != self.program.digest {
            return Err(SaveError::WrongScript);
        }
        if log
            .images
            .iter()
            .any(|key| key.is_empty() || *key != image_log_key(key))
        {
            return Err(SaveError::InvalidState("invalid image name in file log"));
        }
        self.accessed_images.extend(log.images);
        Ok(())
    }

    /// Serialize script progress separately from individual save slots.
    pub fn save_label_log(&self) -> Result<Vec<u8>, SaveError> {
        encode(
            LABEL_LOG_MAGIC,
            &LabelLog {
                script: self.program.digest,
                labels: self.visited_labels.clone(),
                read_positions: self.read_positions.clone(),
            },
        )
    }

    /// Import script progress for the same script without clearing live progress.
    pub fn restore_label_log(&mut self, data: &[u8]) -> Result<(), SaveError> {
        let log: LabelLog = decode(LABEL_LOG_MAGIC, data)?;
        if log.script != self.program.digest {
            return Err(SaveError::WrongScript);
        }
        if log
            .labels
            .iter()
            .any(|label| !self.program.labels.contains_key(label))
        {
            return Err(SaveError::InvalidState("unknown label in label log"));
        }
        if log.read_positions.iter().any(|&(line, offset)| {
            let ops = &self.program.root().ops;
            let first = ops.partition_point(|op| op.line < line);
            first
                .checked_add(offset)
                .and_then(|address| ops.get(address))
                .is_none_or(|op| op.line != line)
        }) {
            return Err(SaveError::InvalidState(
                "unknown read position in label log",
            ));
        }
        self.visited_labels.extend(log.labels);
        self.read_positions.extend(log.read_positions);
        Ok(())
    }
}

fn encode<T: Serialize>(magic: &[u8], value: &T) -> Result<Vec<u8>, SaveError> {
    let mut data = magic.to_vec();
    data.push(VERSION);
    serde_json::to_writer(&mut data, value).map_err(SaveError::Format)?;
    Ok(data)
}

fn decode<T: serde::de::DeserializeOwned>(magic: &[u8], data: &[u8]) -> Result<T, SaveError> {
    let (&version, body) = data
        .strip_prefix(magic)
        .and_then(|data| data.split_first())
        .ok_or(SaveError::InvalidHeader)?;
    if version != VERSION {
        return Err(SaveError::UnsupportedVersion(version));
    }
    serde_json::from_slice(body).map_err(SaveError::Format)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_an_older_slot_uses_the_addresses_it_was_saved_with() {
        let program = Program::parse(
            "*define\nloadgosub *loaded\ngame\n*start\n`left_@right\nclick\nmov %0,42\nend\n*loaded\ninc %1\nreturn\n",
        )
        .unwrap();
        let earlier_slot = {
            let legacy = program.legacy_wait_layout.as_deref().unwrap();
            let mut earlier = Vm::new(legacy);
            assert_eq!(earlier.run(0, None, 100).unwrap(), Yield::Advance);
            assert_eq!(earlier.scene().text, "left_");
            earlier.save_state().unwrap()
        };

        let mut vm = Vm::from_owned(program);
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
        assert_eq!(vm.scene().text, "leftright\n");
        let current_slot = vm.save_state().unwrap();

        vm.load_game_at(&earlier_slot, 0).unwrap();
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
        assert_eq!(vm.number(1), 1);
        assert_eq!(
            vm.run(0, Some(Input::Advance), 100).unwrap(),
            Yield::Advance
        );
        assert_eq!(vm.scene().text, "left_right\n");
        assert_eq!(vm.run(0, Some(Input::Advance), 100).unwrap(), Yield::End);
        assert_eq!(vm.number(0), 42);

        vm.reset_game().unwrap();
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
        assert_eq!(vm.scene().text, "left_");

        vm.load_game_at(&current_slot, 0).unwrap();
        assert_eq!(vm.run(0, None, 100).unwrap(), Yield::Advance);
        assert_eq!(vm.scene().text, "leftright\n");
        assert_eq!(vm.number(1), 1);
        assert_eq!(vm.run(0, Some(Input::Advance), 100).unwrap(), Yield::End);
        assert_eq!(vm.number(0), 42);
    }
}
