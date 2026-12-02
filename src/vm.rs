// SPDX-License-Identifier: LGPL-2.1-only

mod animation;
mod arrays;
mod buttons;
mod click_text;
mod click_trap;
mod csv;
mod custom_choices;
mod dialogue_log;
mod menu_bar;
mod save;
mod text_buttons;
mod text_layout;
mod translation;

use animation::{Animation, StandingAnimation};
use arrays::{NumberTarget, NumericArray};
pub use buttons::ButtonKey;
use buttons::{ButtonKeys, ButtonPose, ButtonPoses, SpriteControl};
use click_text::{ClickText, DeferredClickText};
use click_trap::ClickTrap;
use csv::CsvFile;
use custom_choices::CustomChoice;
pub use custom_choices::TextChoiceButton;
use dialogue_log::DialogueLog;

pub use menu_bar::{
    ClickMode, MenuBarAction, MenuBarEntry, MenuSelectColors, MenuSound, MenuWindowStyle, SaveMenu,
    TextSpeed,
};
pub use save::SaveError;
#[cfg(feature = "desktop-io")]
pub(crate) use save::slot_script_digest;
use save::{LoadReturn, Snapshot};
pub use text_buttons::DialogueLink;
use text_buttons::TextButtons;
pub use text_layout::{DialogueGlyph, TextDirection};
use text_layout::{LineBreakRules, RubySpan, RubyStyle};
use translation::{TranslationSpan, Translator, translate};

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::error::Error;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use crate::image::{ImageSpec, ImageTransparency, TextImageSpec};
use crate::script::{
    Op, Program, ScriptEncoding, TextWait, command, dialogue_assignment_prefix,
    dialogue_color_prefix, dialogue_tag_prefix, dialogue_timing_prefix, dialogue_variable_length,
    explicit_wait_escape, ruby_prefix, strip_display_marker,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Background {
    Color([u8; 3]),
    Image(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sprite {
    pub image: String,
    pub x: i32,
    pub y: i32,
    pub opacity: u8,
    pub visible: bool,
    /// Zero-based cell in the image sheet.
    #[serde(default)]
    pub cell: u16,
    /// Font dimensions captured when a text sprite is loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_font_size: Option<[u16; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_font: Option<TextSpriteFont>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiline_text: Option<MultilineTextStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    animation: Option<Animation>,
    /// Extended sprites use a center origin and provide an affine transform.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<SpriteTransform>,
}

impl Sprite {
    /// The effect layer referenced by this slot, if the slot contains a layer.
    pub fn layer_id(&self) -> Option<u16> {
        if self.multiline_text.is_some() {
            return None;
        }
        layer_sprite_id(&self.image)
    }

    fn cell_count(&self) -> Exec<u16> {
        if self.layer_id().is_some() {
            Ok(1)
        } else if let Some(style) = &self.multiline_text {
            Ok(style.colors.len() as u16)
        } else if TextImageSpec::is_tagged(&self.image) {
            Ok(TextImageSpec::parse(&self.image)?.colors.len() as u16)
        } else {
            Ok(ImageSpec::parse(&self.image, ImageTransparency::KeyTopLeft)?.cells)
        }
    }
}

/// Optional font asset and typography captured when a text sprite is created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextSpriteFont {
    pub name: String,
    pub metrics: Option<TextSpriteMetrics>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextSpriteMetrics {
    pub size: [u16; 2],
    pub spacing: [i32; 2],
    pub bold: bool,
    pub shadow: bool,
}

/// Layout and palette for a text sprite. Its `image` field holds the text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MultilineTextStyle {
    pub grid: [i32; 2],
    pub font_size: [u16; 2],
    pub spacing: [i32; 2],
    pub bold: bool,
    pub shadow: bool,
    pub colors: Vec<[u8; 3]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpriteTransform {
    pub scale_percent: [i32; 2],
    pub angle_degrees_ccw: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum StandingPosition {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effect {
    pub kind: u16,
    pub duration_ms: u32,
    pub mask: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextWindow {
    pub origin: [i32; 2],
    pub grid: [i32; 2],
    pub font_size: [i32; 2],
    pub spacing: [i32; 2],
    pub char_delay_ms: i32,
    pub bold: bool,
    pub shadow: bool,
    pub surface: Background,
    pub bounds: [i32; 4],
    /// Use this image's first cell for the tint size when a color replaces a window image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds_image: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Button {
    pub id: i32,
    /// Screen coordinates in the order x, y, width, height.
    pub rect: [i32; 4],
    /// The top-left position in the button atlas. The size comes from `rect`.
    pub source: [i32; 2],
}

impl Button {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        let [left, top, width, height] = self.rect;
        let x = i64::from(x) - i64::from(left);
        let y = i64::from(y) - i64::from(top);
        (0..i64::from(width)).contains(&x) && (0..i64::from(height)).contains(&y)
    }
}

/// An ordinary sprite used as a button. The host resolves its image dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpriteButton {
    pub id: i32,
    pub sprite_slot: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_origin: Option<[i32; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShakeAxis {
    Horizontal,
    Vertical,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shake {
    pub axis: ShakeAxis,
    /// Cycle count for one-axis quakes, maximum pixel displacement for two-axis quakes.
    pub amplitude: u32,
    pub duration_ms: u32,
}

fn default_shadow_offset() -> [i32; 2] {
    [1, 2]
}

const fn default_standing_layer() -> u16 {
    499
}

const fn default_standing_order() -> [Option<StandingPosition>; 3] {
    [
        Some(StandingPosition::Right),
        Some(StandingPosition::Center),
        Some(StandingPosition::Left),
    ]
}

/// Scene-wide color operations in presentation order. With `windowback`, apply
/// them after standing portraits. Otherwise, apply them after extended sprites.
/// Draw the dialogue window and bars without this filter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monochrome: Option<[u8; 3]>,
    #[serde(default)]
    pub negative: NegativeFilter,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NegativeFilter {
    #[default]
    Off,
    BeforeMonochrome,
    AfterMonochrome,
}

impl SceneFilter {
    pub fn is_identity(&self) -> bool {
        self.monochrome.is_none() && self.negative == NegativeFilter::Off
    }
}

/// A direct copy from the button atlas into the displayed frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenBlit {
    pub image: String,
    /// `[x, y, width, height]` in script coordinates. Signed sizes can reverse an axis.
    pub destination: [i32; 4],
    /// `[x, y, width, height]` in atlas pixels.
    pub source: [i32; 4],
}

/// State for a filter drawn at the slot of a matching layer sprite.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayerEffect {
    OldMovie {
        interval_ms: u32,
        settings: Option<OldMovieSettings>,
    },
}

/// Script parameters for the old movie filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldMovieSettings {
    pub blur: u8,
    pub noise: u8,
    pub glow: u8,
    pub scratches: u16,
    pub dust: u16,
    pub dust_sprite: Option<u16>,
}

impl OldMovieSettings {
    fn parse(message: &str) -> Option<Self> {
        let mut values = message.strip_prefix("s|")?.split(',');
        let mut next = || values.next()?.trim().parse::<i32>().ok();
        Some(Self {
            blur: next()?.clamp(0, 3) as u8,
            noise: next()?.clamp(0, 24) as u8,
            glow: next()?.clamp(0, 24) as u8,
            scratches: next()?.clamp(0, 400) as u16,
            dust: next()?.clamp(0, 400) as u16,
            dust_sprite: u16::try_from(next()?).ok(),
        })
    }
}

fn layer_sprite_id(image: &str) -> Option<u16> {
    image.strip_prefix('*')?.parse().ok()
}

/// The published frame in script coordinates. Paint sprites from largest slot to smallest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scene {
    pub background: Background,
    #[serde(default, skip_serializing_if = "SceneFilter::is_identity")]
    pub filter: SceneFilter,
    pub sprites: BTreeMap<u16, Sprite>,
    /// Look up a layer here when a visible sprite refers to its ID.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layers: BTreeMap<u16, LayerEffect>,
    /// Separate extended sprite slots, drawn above the ordinary sprites.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extended_sprites: BTreeMap<u16, Sprite>,
    /// Published script bars in ascending draw order.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bars: BTreeMap<u16, Bar>,
    /// Script number displays drawn above bars in ascending slot order.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub number_displays: BTreeMap<u16, Sprite>,
    /// Temporarily mask ordinary sprites and standing portraits during presentation.
    #[serde(default)]
    pub sprites_hidden: bool,
    /// Temporarily mask extended sprites during presentation.
    #[serde(default)]
    pub extended_sprites_hidden: bool,
    pub standing: BTreeMap<StandingPosition, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    standing_animations: BTreeMap<StandingPosition, StandingAnimation>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    standing_baselines: BTreeMap<StandingPosition, i32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    standing_opacity: BTreeMap<StandingPosition, u8>,
    #[serde(default = "default_standing_order")]
    standing_order: [Option<StandingPosition>; 3],
    /// Ordinary sprite slots above this threshold are behind standing portraits.
    #[serde(default = "default_standing_layer")]
    pub standing_layer: u16,
    /// Place the dialogue window behind the foreground ordinary sprites.
    #[serde(default)]
    pub window_behind_sprites: bool,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    translation_spans: Vec<TranslationSpan>,
    #[serde(
        default = "default_dialogue_color",
        skip_serializing_if = "is_default_dialogue_color"
    )]
    dialogue_color: [u8; 3],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dialogue_colors: Vec<(usize, [u8; 3])>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialogue_font: Option<String>,
    #[serde(default = "default_shadow_offset")]
    pub text_shadow_offset: [i32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    visible_text_end: Option<usize>,
    pub text_window: Option<TextWindow>,
    pub text_window_visible: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    dialogue_text_hidden: bool,
    pub window_effect: Option<Effect>,
    pub text_cursor: [i32; 2],
    #[serde(default)]
    pub text_direction: TextDirection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ruby_style: Option<RubyStyle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ruby_spans: Vec<RubySpan>,
    #[serde(default)]
    text_buttons: TextButtons,
    #[serde(default)]
    line_break_rules: LineBreakRules,
    pub effect: Option<Effect>,
    pub shake: Option<Shake>,
    pub button_atlas: Option<String>,
    /// Paint these direct screen copies after the script scene, in the listed order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screen_blits: Vec<ScreenBlit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    choice_colors: Option<[[u8; 3]; 2]>,
    /// Hit test sprite and atlas buttons by their source pixel opacity.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub transparent_button_hits: bool,
    /// Buttons currently available for hit testing. Paint the atlas slice on hover.
    pub buttons: Vec<Button>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sprite_buttons: Vec<SpriteButton>,
    /// Text buttons published by a custom selection, keyed by button ID.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub choice_buttons: BTreeMap<i32, TextChoiceButton>,
    /// Atlas slice retained by `btnwait` after a button is selected.
    pub selected_button: Option<Button>,
}

/// A filled rectangle in logical script coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bar {
    /// Position and size, in `[x, y, width, height]` order.
    pub rect: [i32; 4],
    pub color: [u8; 3],
}

const DEFAULT_LOOKBACK_COLOR: [u8; 3] = [255, 255, 0];

fn default_dialogue_color() -> [u8; 3] {
    [255; 3]
}

fn is_default_dialogue_color(color: &[u8; 3]) -> bool {
    *color == default_dialogue_color()
}

impl Scene {
    fn set_dialogue_color(&mut self, color: [u8; 3]) {
        if color == self.dialogue_color {
            return;
        }
        let offset = self.text.len();
        if offset > 0 && self.dialogue_colors.is_empty() {
            self.dialogue_colors.push((0, self.dialogue_color));
        }
        if let Some(last) = self
            .dialogue_colors
            .last_mut()
            .filter(|last| last.0 == offset)
        {
            last.1 = color;
        } else {
            self.dialogue_colors.push((offset, color));
        }
        self.dialogue_color = color;
    }

    /// The color set for subsequent dialogue.
    pub fn dialogue_color(&self) -> [u8; 3] {
        self.dialogue_color
    }

    /// Text color for a choice label in its highlighted or normal state.
    pub fn choice_color(&self, highlighted: bool) -> [u8; 3] {
        self.choice_colors
            .map_or([255; 3], |colors| colors[usize::from(!highlighted)])
    }

    /// Loaded portraits in the order the host should paint them.
    pub fn standing_back_to_front(&self) -> impl Iterator<Item = (StandingPosition, &str)> {
        self.standing_order
            .iter()
            .rev()
            .flatten()
            .filter(|_| !self.sprites_hidden)
            .filter_map(|&position| {
                self.standing
                    .get(&position)
                    .map(|image| (position, image.as_str()))
            })
    }

    /// Bottom edge of a portrait in script coordinates, if set by `underline`.
    pub fn standing_baseline(&self, position: StandingPosition) -> Option<i32> {
        self.standing_baselines.get(&position).copied()
    }

    /// The standing portrait’s alpha on a scale from 0 to 255.
    pub fn standing_opacity(&self, position: StandingPosition) -> u8 {
        self.standing_opacity.get(&position).copied().unwrap_or(255)
    }

    /// Current zero-based image cell for a standing portrait.
    pub fn standing_cell(&self, position: StandingPosition) -> u16 {
        self.standing_animations
            .get(&position)
            .map_or(0, |state| state.cell)
    }
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            background: Background::Color([0, 0, 0]),
            filter: SceneFilter::default(),
            sprites: BTreeMap::new(),
            layers: BTreeMap::new(),
            extended_sprites: BTreeMap::new(),
            bars: BTreeMap::new(),
            number_displays: BTreeMap::new(),
            sprites_hidden: false,
            extended_sprites_hidden: false,
            standing: BTreeMap::new(),
            standing_animations: BTreeMap::new(),
            standing_baselines: BTreeMap::new(),
            standing_opacity: BTreeMap::new(),
            standing_order: default_standing_order(),
            standing_layer: default_standing_layer(),
            window_behind_sprites: false,
            text: String::new(),
            translation_spans: Vec::new(),
            dialogue_color: default_dialogue_color(),
            dialogue_colors: Vec::new(),
            dialogue_font: None,
            text_shadow_offset: default_shadow_offset(),
            visible_text_end: None,
            text_window: None,
            text_window_visible: false,
            dialogue_text_hidden: false,
            window_effect: None,
            text_cursor: [0, 0],
            text_direction: TextDirection::Horizontal,
            ruby_style: None,
            ruby_spans: Vec::new(),
            text_buttons: TextButtons::default(),
            line_break_rules: LineBreakRules::default(),
            effect: None,
            shake: None,
            button_atlas: None,
            screen_blits: Vec::new(),
            choice_colors: None,
            transparent_button_hits: false,
            buttons: Vec::new(),
            sprite_buttons: Vec::new(),
            choice_buttons: BTreeMap::new(),
            selected_button: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioBus {
    Music,
    Voice,
    Effects,
}

impl AudioBus {
    pub const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioEvent {
    /// Stop every channel before starting a restored or reset session.
    StopAll,
    Bgm {
        path: String,
        repeat: bool,
    },
    /// Play from the beginning, then return to the specified time on each repeat.
    BgmLoopPoint {
        path: String,
        offset_ms: u32,
    },
    StopBgm,
    /// Ramp the current BGM to silence, then stop it.
    BgmFadeOut {
        duration_ms: u32,
    },
    /// Start the following BGM event at silence and ramp it to the music volume.
    BgmFadeIn {
        duration_ms: u32,
    },
    /// Play the introduction once, then repeat the second clip without a gap.
    LoopBgm {
        intro: String,
        body: String,
    },
    StopLoopBgm,
    Volume {
        bus: AudioBus,
        percent: u8,
    },
    /// Play a one-shot interface sound independently of the script wave channels.
    InterfaceSound {
        path: String,
    },
    /// Play on the dedicated channel used by `wave` and `waveloop`.
    LegacyWave {
        path: String,
        repeat: bool,
    },
    StopLegacyWave,
    ChannelVolume {
        channel: u16,
        percent: u8,
    },
    Wave {
        channel: u16,
        path: String,
        repeat: bool,
    },
    LoadWave {
        channel: u16,
        path: String,
    },
    PlayLoadedWave {
        channel: u16,
        repeat: bool,
    },
    StopWave {
        channel: u16,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SystemRequest {
    Save,
    Load,
    Skip,
    Reset,
    Lookback,
    WindowErase,
    Menu,
    AutoMode,
    Fullscreen(bool),
    End,
}

impl SystemRequest {
    fn from_action(action: &str) -> Exec<Self> {
        match action.trim_start_matches('*').to_ascii_lowercase().as_str() {
            "save" => Ok(Self::Save),
            "load" => Ok(Self::Load),
            "skip" => Ok(Self::Skip),
            "reset" => Ok(Self::Reset),
            "lookback" => Ok(Self::Lookback),
            "windowerase" => Ok(Self::WindowErase),
            "rmenu" => Ok(Self::Menu),
            "automode" => Ok(Self::AutoMode),
            "end" => Ok(Self::End),
            _ => Err(format!("unsupported system action {action:?}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuItem {
    pub caption: String,
    pub action: SystemRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Advance,
    /// Advance for fast-forward without playing the configured click sound.
    AdvanceSilently,
    /// A right click during a left-or-right-click wait.
    RightClick,
    /// Response to a script confirmation. A dismissal is a negative response.
    Confirm(bool),
    FileExists(bool),
    /// Whether the Host read a nonempty image resource requested by `Yield::ImageAccess`.
    ImageAccessed(bool),
    KeyPressed(bool),
    SpriteSize([u32; 2]),
    SaveSlotExists(bool),
    /// Local month, day, hour, and minute for the slot, if available.
    SaveSlotTime(Option<[u8; 4]>),
    /// Local calendar year, month, day, hour, minute, and second.
    LocalClock([i32; 6]),
    /// Zero-based index into the current choice list.
    Choose(usize),
    /// Script button ID, zero for a click outside, or negative one for cancel.
    Button(i32),
    /// A hit on a registered button, including sprite button zero.
    ButtonHit(i32),
    /// A button wait completed by a left press or an uncaptured Enter press.
    ButtonDown(Option<i32>),
    /// A captured key press completed a button wait.
    ButtonKeyDown(ButtonKey),
    /// A key captured for this wait by a script input command.
    ButtonKey(ButtonKey),
    /// Middle mouse button during a button wait that captures it.
    MiddleClick,
    /// Vertical mouse wheel direction during a button wait.
    Wheel {
        up: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Yield<'a> {
    /// The instruction budget was consumed. Call `run` again to continue.
    Budget,
    Advance,
    Choice(&'a [String]),
    Button,
    System(SystemRequest),
    /// Check a game resource and return the result with `Input::FileExists`.
    FileExists(&'a str),
    /// Read an image resource and respond with `Input::ImageAccessed` before execution resumes.
    ImageAccess(&'a str),
    /// Query a named key in the host and answer with `Input::KeyPressed`.
    CheckKey(&'a str),
    /// Move the host pointer to a position in script coordinates and resume with `Input::Advance`.
    MovePointer([i32; 2]),
    /// Measure one sprite cell in script pixels and return it with `Input::SpriteSize`.
    SpriteSize(&'a Sprite),
    /// Check a slot in the host's save storage and answer with `Input::SaveSlotExists`.
    SaveSlotExists(u16),
    /// Read a slot caption and answer with `Vm::provide_save_caption`.
    SaveSlotCaption(u16),
    /// Return the slot modification time with `Input::SaveSlotTime`.
    SaveSlotTime(u16),
    /// Read the host’s local calendar clock and answer with `Input::LocalClock`.
    LocalClock,
    /// Save or load the requested host slot. Resume with `Input::Advance` after writing or if loading fails.
    SaveSlot {
        slot: u16,
        write: bool,
    },
    /// Read game resource bytes, then call `Vm::provide_csv`.
    ReadCsv(&'a str),
    /// Save CSV bytes, then resume with `Input::Advance`.
    WriteCsv {
        path: &'a str,
        bytes: &'a [u8],
    },
    /// Capture the current game frame at the requested size and resume with `Input::Advance`.
    CaptureScreenshot {
        width: u32,
        height: u32,
    },
    /// Save the captured frame as a BMP and resume with `Input::Advance`.
    SaveScreenshot(&'a str),
    /// Discard the captured frame and resume with `Input::Advance`.
    DeleteScreenshot,
    /// Display a modal message and resume when the host sends `Input::Advance`.
    Message {
        title: &'a str,
        text: &'a str,
    },
    /// Show two response buttons and continue with `Input::Confirm`.
    Confirm {
        title: &'a str,
        text: &'a str,
        yes_no: bool,
    },
    /// Resume once the caller's monotonic clock reaches this millisecond deadline.
    Timer {
        until_ms: u64,
    },
    End,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl Error for VmError {}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
enum ChoiceMode {
    #[default]
    Jump,
    Call,
    Number(NumberTarget),
}

impl ChoiceMode {
    fn is_jump(&self) -> bool {
        matches!(self, Self::Jump)
    }
}

#[derive(Clone, Copy)]
enum ChoiceSound {
    Open,
    Hover,
    Confirm,
}

enum Pause {
    Advance {
        clear_page: bool,
        dialogue: bool,
        deadline_ms: Option<u64>,
    },
    LeftOrRightClick,
    Choice {
        options: Vec<String>,
        display_options: Option<Vec<String>>,
        targets: Vec<usize>,
        mode: ChoiceMode,
    },
    Button {
        slot: Option<NumberTarget>,
        event_slot: Option<u16>,
        preserve: bool,
        deadline_ms: Option<u64>,
        started_ms: i128,
        timeout_advances_text: bool,
        text_wait: bool,
        wait_for_voice: bool,
        voice_started: bool,
    },
    RevealText {
        next_at_ms: u64,
        delay_ms: u32,
        wait: TextWait,
    },
    Timer {
        until_ms: u64,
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
        caption: Option<String>,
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

#[derive(Clone, Copy, Serialize, Deserialize)]
struct ForLoop {
    body: usize,
    call_depth: usize,
    slot: u16,
    limit: i32,
    step: i32,
}

impl ForLoop {
    fn is_past_end(self, value: i32) -> bool {
        (self.step > 0 && value > self.limit) || (self.step < 0 && value < self.limit)
    }
}

#[derive(Clone)]
enum ProgramSource<'a> {
    Borrowed(&'a Program),
    Owned(Arc<Program>),
}

#[derive(Clone)]
struct ProgramHandle<'a> {
    source: ProgramSource<'a>,
    legacy_waits: bool,
}

impl<'a> ProgramHandle<'a> {
    fn new(source: ProgramSource<'a>) -> Self {
        Self {
            source,
            legacy_waits: false,
        }
    }

    fn root(&self) -> &Program {
        match &self.source {
            ProgramSource::Borrowed(program) => program,
            ProgramSource::Owned(program) => program,
        }
    }

    fn for_save(&self, wait_escapes: bool) -> Option<Self> {
        let program = self.root();
        let legacy_waits = program.has_wait_escapes != wait_escapes;
        if legacy_waits && (wait_escapes || program.legacy_wait_layout.is_none()) {
            return None;
        }
        Some(Self {
            source: self.source.clone(),
            legacy_waits,
        })
    }
}

impl Deref for ProgramHandle<'_> {
    type Target = Program;

    fn deref(&self) -> &Program {
        let program = self.root();
        if self.legacy_waits {
            program
                .legacy_wait_layout
                .as_deref()
                .expect("validated legacy instructions")
        } else {
            program
        }
    }
}

pub struct Vm<'a> {
    program: ProgramHandle<'a>,
    translator: Option<Translator<'a>>,
    pc: usize,
    last_jump_marker: Option<usize>,
    calls: Vec<usize>,
    text_hook: Option<usize>,
    pretext_hook: Option<usize>,
    pretext_depth: Option<usize>,
    dialogue_continued: bool,
    dialogue_page_break_pending: bool,
    dialogue_log: DialogueLog,
    load_hook: Option<usize>,
    load_return: Option<LoadReturn>,
    text_waits: BTreeMap<usize, bool>,
    linepage: bool,
    linepage2: bool,
    click_text: ClickText,
    click_trap: ClickTrap,
    deferred_click_text: BTreeMap<usize, DeferredClickText>,
    autoclick_ms: Option<u32>,
    auto_mode: bool,
    auto_mode_menu: bool,
    read_tracking: bool,
    skip_read_only: bool,
    read_positions: BTreeSet<(usize, usize)>,
    wave_during_skip: bool,
    voice_playing: bool,
    auto_mode_time: i32,
    dialogue_characters: u64,
    text_delay_ms: Option<i32>,
    default_text_speeds: [u32; 3],
    text_speed: TextSpeed,
    saving_allowed: bool,
    manual_save_points: bool,
    page_save_point_pending: bool,
    save_checkpoint: Option<Box<Snapshot>>,
    subroutines: BTreeSet<String>,
    call_arguments: BTreeMap<usize, Vec<String>>,
    loops: Vec<ForLoop>,
    numbers: BTreeMap<u16, i32>,
    numeric_limits: BTreeMap<u16, [i32; 2]>,
    arrays: BTreeMap<u16, NumericArray>,
    csv: Option<CsvFile>,
    strings: BTreeMap<u16, String>,
    number_aliases: BTreeMap<String, i32>,
    string_aliases: BTreeMap<String, String>,
    scene: Scene,
    staged_background: Background,
    staged_filter: SceneFilter,
    staged_sprites: BTreeMap<u16, Sprite>,
    staged_extended_sprites: BTreeMap<u16, Sprite>,
    staged_bars: BTreeMap<u16, Bar>,
    staged_number_displays: BTreeMap<u16, Sprite>,
    fullscreen: bool,
    staged_standing: BTreeMap<StandingPosition, String>,
    staged_standing_animations: BTreeMap<StandingPosition, StandingAnimation>,
    staged_standing_baselines: BTreeMap<StandingPosition, i32>,
    staged_standing_opacity: BTreeMap<StandingPosition, u8>,
    staged_standing_order: [Option<StandingPosition>; 3],
    standing_baseline: Option<i32>,
    buttons: Vec<Button>,
    sprite_buttons: Vec<SpriteButton>,
    choice_buttons: BTreeMap<i32, TextChoiceButton>,
    custom_choices: Vec<CustomChoice>,
    button_controls: BTreeMap<i32, Vec<SpriteControl>>,
    button_poses: BTreeMap<i32, ButtonPoses>,
    button_default_controls: Option<Vec<SpriteControl>>,
    hovered_button: Option<i32>,
    pressed_button: Option<i32>,
    button_timeout_ms: Option<u32>,
    button_timeout_waits_for_voice: bool,
    button_hover_range: Option<[i32; 2]>,
    button_on_press: bool,
    button_keys: ButtonKeys,
    button_wheel_enabled: bool,
    button_escape_space_enabled: bool,
    effects: BTreeMap<u16, Effect>,
    effect_blank_ms: u32,
    effect_skip_disabled: bool,
    effect_cut: bool,
    title: Option<String>,
    version_text: Option<String>,
    archive_enabled: bool,
    nsa_directory: String,
    active_nsa_directory: String,
    sar_paths: Vec<String>,
    globals_enabled: bool,
    visited_labels: BTreeSet<String>,
    file_log_enabled: bool,
    image_transparency: ImageTransparency,
    accessed_images: BTreeSet<String>,
    pending_image_reads: VecDeque<String>,
    right_menu_enabled: bool,
    keep_text_during_effects: bool,
    keep_text_during_buttons: bool,
    window_chip: Option<u16>,
    right_menu: Vec<MenuItem>,
    menu_bar: Option<Vec<MenuBarEntry>>,
    menu_window_style: Option<MenuWindowStyle>,
    menu_select_colors: Option<MenuSelectColors>,
    menu_sounds: [String; 7],
    choice_sounds: [String; 3],
    choice_hover: Option<usize>,
    save_menu: SaveMenu,
    click_sounds: [String; 2],
    text_sprite_font: Option<TextSpriteFont>,
    lookback_flush_pending: bool,
    lookback_color: Option<[u8; 3]>,
    stop_skip_pending: bool,
    fast_forwarding: bool,
    click_mode: ClickMode,
    audio: Vec<AudioEvent>,
    random_state: u64,
    volumes: [u8; 3],
    looping_audio: save::LoopingAudio,
    bgm_fade_in_ms: u32,
    bgm_fade_out_ms: u32,
    bgm_is_ogg: Option<bool>,
    last_now_ms: u64,
    pointer_position: [i32; 2],
    return_value: i32,
    script_timer_origin_ms: Option<i128>,
    last_button_wait_ms: u64,
    last_button_event: Option<String>,
    last_button_down: bool,
    pause: Option<Pause>,
    fault: Option<VmError>,
    allow_unknown_commands: bool,
    script_warnings: Vec<VmError>,
}

type Exec<T = ()> = Result<T, String>;

const MAX_SCRIPT_WARNINGS: usize = 256;
const SCRIPT_COMPATIBILITY_VERSION: i32 = 296;

// Validate arguments after recognizing the command so unknown statements can be skipped.
macro_rules! dispatch_commands {
    ($name:ident, $args:ident = $arguments:expr, $unknown:block; $($pattern:pat => $body:block)*) => {
        match $name {
            $( $pattern => {
                #[allow(unused_variables)]
                let $args = $arguments?;
                $body
            } )*
            _ => $unknown,
        }
    };
}

fn default_auto_mode_time() -> i32 {
    1000
}

fn default_text_speeds() -> [u32; 3] {
    [40, 20, 10]
}

fn elapsed_ms(now_ms: u64, origin_ms: i128) -> u64 {
    (i128::from(now_ms) - origin_ms).clamp(0, i128::from(u64::MAX)) as u64
}

impl<'a> Vm<'a> {
    /// Create a VM with a fixed seed for reproducible runs.
    pub fn new(program: &'a Program) -> Self {
        Self::with_seed(program, 0)
    }

    /// Start the script with randomness supplied by the host.
    pub fn with_seed(program: &'a Program, seed: u64) -> Self {
        Self::with_program(ProgramHandle::new(ProgramSource::Borrowed(program)), seed)
    }

    /// Create a VM that owns the script and uses a fixed seed for reproducible runs.
    pub fn from_owned(program: Program) -> Self {
        Self::with_program(
            ProgramHandle::new(ProgramSource::Owned(Arc::new(program))),
            0,
        )
    }

    fn with_program(program: ProgramHandle<'a>, seed: u64) -> Self {
        let pc = program
            .labels
            .get("define")
            .or_else(|| program.labels.get("start"))
            .copied()
            .unwrap_or(0);
        Self {
            program,
            translator: None,
            pc,
            last_jump_marker: None,
            calls: Vec::new(),
            text_hook: None,
            pretext_hook: None,
            pretext_depth: None,
            dialogue_continued: false,
            dialogue_page_break_pending: false,
            dialogue_log: DialogueLog::default(),
            load_hook: None,
            load_return: None,
            text_waits: BTreeMap::new(),
            linepage: false,
            linepage2: false,
            click_text: ClickText::default(),
            click_trap: ClickTrap::default(),
            deferred_click_text: BTreeMap::new(),
            autoclick_ms: None,
            auto_mode: false,
            auto_mode_menu: false,
            read_tracking: false,
            skip_read_only: true,
            read_positions: BTreeSet::new(),
            wave_during_skip: false,
            voice_playing: false,
            auto_mode_time: default_auto_mode_time(),
            dialogue_characters: 0,
            text_delay_ms: None,
            default_text_speeds: default_text_speeds(),
            text_speed: TextSpeed::default(),
            saving_allowed: true,
            manual_save_points: false,
            page_save_point_pending: true,
            save_checkpoint: None,
            subroutines: BTreeSet::new(),
            call_arguments: BTreeMap::new(),
            loops: Vec::new(),
            numbers: BTreeMap::new(),
            numeric_limits: BTreeMap::new(),
            arrays: BTreeMap::new(),
            csv: None,
            strings: BTreeMap::new(),
            number_aliases: BTreeMap::new(),
            string_aliases: BTreeMap::new(),
            scene: Scene::default(),
            staged_background: Background::Color([0; 3]),
            staged_filter: SceneFilter::default(),
            staged_sprites: BTreeMap::new(),
            staged_extended_sprites: BTreeMap::new(),
            staged_bars: BTreeMap::new(),
            staged_number_displays: BTreeMap::new(),
            fullscreen: false,
            staged_standing: BTreeMap::new(),
            staged_standing_animations: BTreeMap::new(),
            staged_standing_baselines: BTreeMap::new(),
            staged_standing_opacity: BTreeMap::new(),
            staged_standing_order: default_standing_order(),
            standing_baseline: None,
            buttons: Vec::new(),
            sprite_buttons: Vec::new(),
            choice_buttons: BTreeMap::new(),
            custom_choices: Vec::new(),
            button_controls: BTreeMap::new(),
            button_poses: BTreeMap::new(),
            button_default_controls: None,
            hovered_button: None,
            pressed_button: None,
            button_timeout_ms: None,
            button_timeout_waits_for_voice: false,
            button_hover_range: None,
            button_on_press: false,
            button_keys: ButtonKeys::default(),
            button_wheel_enabled: false,
            button_escape_space_enabled: false,
            effects: BTreeMap::new(),
            effect_blank_ms: 0,
            effect_skip_disabled: false,
            effect_cut: false,
            title: None,
            version_text: None,
            archive_enabled: false,
            nsa_directory: String::new(),
            active_nsa_directory: String::new(),
            sar_paths: Vec::new(),
            globals_enabled: false,
            visited_labels: BTreeSet::new(),
            file_log_enabled: false,
            image_transparency: ImageTransparency::default(),
            accessed_images: BTreeSet::new(),
            pending_image_reads: VecDeque::new(),
            right_menu_enabled: true,
            keep_text_during_effects: false,
            keep_text_during_buttons: false,
            window_chip: None,
            right_menu: Vec::new(),
            menu_bar: None,
            menu_window_style: None,
            menu_select_colors: None,
            menu_sounds: Default::default(),
            choice_sounds: Default::default(),
            choice_hover: None,
            save_menu: SaveMenu::default(),
            click_sounds: Default::default(),
            text_sprite_font: None,
            lookback_flush_pending: false,
            lookback_color: None,
            stop_skip_pending: false,
            fast_forwarding: false,
            click_mode: ClickMode::Normal,
            audio: Vec::new(),
            random_state: seed,
            volumes: [100; 3],
            looping_audio: save::LoopingAudio::default(),
            bgm_fade_in_ms: 0,
            bgm_fade_out_ms: 0,
            bgm_is_ogg: None,
            last_now_ms: 0,
            pointer_position: [0, 0],
            return_value: 0,
            script_timer_origin_ms: None,
            last_button_wait_ms: 0,
            last_button_event: None,
            last_button_down: false,
            pause: None,
            fault: None,
            allow_unknown_commands: false,
            script_warnings: Vec::new(),
        }
    }

    fn script_elapsed_ms(&self, now_ms: u64) -> u64 {
        self.script_timer_origin_ms
            .map_or(0, |origin| elapsed_ms(now_ms, origin))
    }

    /// Install a Host lookup for display text. An absent or empty result displays the source.
    /// The callback should return promptly. The Host owns translation data and I/O.
    pub fn set_text_translator(
        &mut self,
        translator: impl Fn(&str) -> Option<String> + Send + Sync + 'a,
    ) {
        self.translator = Some(Box::new(translator));
        self.refresh_text_translations();
    }

    /// Supply the actual fullscreen state before running script window queries.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// Update the associated sprite as the Host hides or restores the dialogue window.
    pub fn set_window_erased(&mut self, erased: bool) {
        self.set_window_chip_visible(!erased);
    }

    /// Dialogue pages in newest-first order, including the visible part of the current page.
    pub fn lookback_pages(&self) -> impl Iterator<Item = Cow<'_, str>> {
        let current = self.scene.presentation_text();
        (!current.trim().is_empty())
            .then_some(current)
            .into_iter()
            .chain(self.dialogue_log.pages())
    }

    /// The color for dialogue displayed in the script's lookback menu.
    pub fn lookback_color(&self) -> [u8; 3] {
        self.lookback_color.unwrap_or(DEFAULT_LOOKBACK_COLOR)
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Script-defined About text, with a newline between the two lines.
    pub fn version_text(&self) -> Option<&str> {
        self.version_text.as_deref()
    }

    /// Directory for the active NSA or NS2 archives, relative to the game root.
    pub fn nsa_directory(&self) -> &str {
        &self.active_nsa_directory
    }

    pub fn archive_enabled(&self) -> bool {
        self.archive_enabled || !self.sar_paths.is_empty()
    }

    /// Archive paths declared by the script, in search order.
    pub fn sar_paths(&self) -> &[String] {
        &self.sar_paths
    }

    pub fn globals_enabled(&self) -> bool {
        self.globals_enabled
    }

    /// Number of labels visited. Hosts can compare it with the last stored log.
    pub fn visited_label_count(&self) -> usize {
        self.visited_labels.len()
    }

    #[cfg(feature = "desktop-io")]
    pub(crate) fn script_log_entry_count(&self) -> usize {
        self.visited_label_count() + self.read_positions.len()
    }

    /// Number of distinct image resources read while file logging was enabled.
    pub fn accessed_image_count(&self) -> usize {
        self.accessed_images.len()
    }

    fn queue_image_read(&mut self, raw: &str) {
        if self.file_log_enabled
            && !TextImageSpec::is_tagged(raw)
            && let Ok(spec) = ImageSpec::parse(raw, ImageTransparency::Copy)
            && !spec.path.is_empty()
            && !self.accessed_images.contains(&image_log_key(spec.path))
        {
            self.pending_image_reads.push_back(spec.path.to_owned());
        }
    }

    /// Available right-click actions, if the script allows a right-click menu.
    pub fn right_menu(&self) -> Option<&[MenuItem]> {
        self.right_menu_enabled.then_some(&self.right_menu)
    }

    /// Whether the Host can offer in-game save slots at the current pause.
    /// A script's save menu can write an existing checkpoint while automatic saves are suspended.
    pub fn saving_allowed(&self) -> bool {
        self.saving_allowed
            || (self.save_checkpoint.is_some()
                && (self.manual_save_points
                    || matches!(
                        self.pause,
                        Some(Pause::System(SystemRequest::Menu | SystemRequest::Save))
                    )))
    }

    /// Whether the current button wait also accepts ordinary dialogue advance.
    pub fn is_text_button_wait(&self) -> bool {
        matches!(
            self.pause,
            Some(Pause::Button {
                text_wait: true,
                ..
            })
        )
    }

    /// Return and clear a pending request to discard the host's dialogue history.
    pub fn take_lookback_flush(&mut self) -> bool {
        std::mem::take(&mut self.lookback_flush_pending)
    }

    /// Supply the host's fast-forward state before advancing the script.
    pub fn set_fast_forwarding(&mut self, enabled: bool) {
        self.fast_forwarding = enabled;
    }

    /// Consume a script request to stop fast-forwarding dialogue.
    pub fn take_stop_skip_request(&mut self) -> bool {
        std::mem::take(&mut self.stop_skip_pending)
    }

    /// Continue past unknown script commands and queue a warning for each one.
    /// Library callers use strict command validation by default.
    pub fn set_allow_unknown_commands(&mut self, allow: bool) {
        self.allow_unknown_commands = allow;
    }

    /// Consume the queued warnings. Once the queue is full, one final warning
    /// reports that additional warnings were omitted until the next call.
    pub fn take_script_warnings(&mut self) -> Vec<VmError> {
        std::mem::take(&mut self.script_warnings)
    }

    pub fn take_audio(&mut self) -> Vec<AudioEvent> {
        std::mem::take(&mut self.audio)
    }

    fn queue_audio(&mut self, event: AudioEvent) {
        if self.fast_forwarding
            && !self.wave_during_skip
            && matches!(
                event,
                AudioEvent::LegacyWave { .. }
                    | AudioEvent::Wave { .. }
                    | AudioEvent::LoadWave { .. }
            )
        {
            return;
        }
        match &event {
            AudioEvent::Bgm { path, .. } | AudioEvent::BgmLoopPoint { path, .. } => {
                self.bgm_is_ogg = Some(is_ogg(path));
            }
            AudioEvent::StopBgm | AudioEvent::StopAll | AudioEvent::BgmFadeOut { .. } => {
                self.bgm_is_ogg = None;
            }
            _ => {}
        }
        self.looping_audio.update(&event);
        self.audio.push(event);
    }

    /// Report when the host has no active BGM, for example after a one-shot ends.
    pub fn set_bgm_playing(&mut self, playing: bool) {
        if !playing
            && !self.audio.iter().any(|event| {
                matches!(
                    event,
                    AudioEvent::Bgm { .. } | AudioEvent::BgmLoopPoint { .. }
                )
            })
        {
            self.bgm_is_ogg = None;
        }
    }

    fn fade_out_bgm(&mut self, now_ms: u64) -> bool {
        if self.fast_forwarding || self.bgm_fade_out_ms == 0 {
            return false;
        }
        let Some(ogg) = self.bgm_is_ogg else {
            return false;
        };
        let duration_ms = self.bgm_fade_out_ms;
        self.queue_audio(AudioEvent::BgmFadeOut { duration_ms });
        if !ogg {
            self.pause = Some(Pause::Timer {
                until_ms: now_ms.saturating_add(u64::from(duration_ms)),
                skippable: false,
            });
        }
        true
    }

    pub fn number(&self, slot: u16) -> i32 {
        self.numbers.get(&slot).copied().unwrap_or(0)
    }

    pub fn string(&self, slot: u16) -> &str {
        self.strings
            .get(&slot)
            .map(String::as_str)
            .unwrap_or_default()
    }

    /// Advance up to `budget` instructions. An input is consumed only by an
    /// already active pause; input and clocks are supplied by the caller.
    pub fn run(
        &mut self,
        now_ms: u64,
        input: Option<Input>,
        budget: usize,
    ) -> Result<Yield<'_>, VmError> {
        if let Some(error) = &self.fault {
            return Err(error.clone());
        }
        self.script_timer_origin_ms
            .get_or_insert(i128::from(now_ms));
        self.update_animations(now_ms);
        let input = if !self.pending_image_reads.is_empty() {
            if let Some(Input::ImageAccessed(accessed)) = input {
                let path = self.pending_image_reads.pop_front().unwrap();
                if accessed {
                    self.accessed_images.insert(image_log_key(&path));
                }
            }
            None
        } else {
            input
        };
        if self.pending_image_reads.is_empty() {
            self.resume(now_ms, input);
        }
        // Keep instruction data alive while commands mutate the VM.
        let program = self.program.clone();
        for _ in 0..budget {
            if self.pause.is_some() || !self.pending_image_reads.is_empty() {
                break;
            }
            let Some(located) = program.ops.get(self.pc) else {
                self.pause = Some(Pause::End);
                break;
            };
            if self.read_tracking {
                let first = program.ops[..self.pc].partition_point(|op| op.line < located.line);
                let unread = self.read_positions.insert((located.line, self.pc - first));
                if unread && self.skip_read_only && self.fast_forwarding {
                    self.fast_forwarding = false;
                    self.stop_skip_pending = true;
                }
            }
            self.pc += 1;
            let result = match &located.op {
                Op::Label(name) => {
                    if !self.visited_labels.contains(name) {
                        self.visited_labels.insert(name.clone());
                    }
                    Ok(())
                }
                Op::JumpMarker => {
                    self.last_jump_marker = Some(self.pc - 1);
                    Ok(())
                }
                Op::Command { name, args } => {
                    let depth = self.calls.len();
                    if self
                        .deferred_click_text
                        .get(&depth)
                        .is_some_and(|text| text.puttext && text.address == self.pc - 1)
                    {
                        let deferred = self.deferred_click_text.remove(&depth);
                        self.show_text("", TextWait::Continue, true, deferred, now_ms)
                    } else {
                        self.execute(name, args, located.line, now_ms)
                    }
                }
                Op::Text {
                    text,
                    wait,
                    literal,
                    starts_line,
                } => self
                    .prepare_dialogue_line(*starts_line, now_ms)
                    .and_then(|()| {
                        let depth = self.calls.len();
                        let tag = if *starts_line && self.pretext_hook.is_some() {
                            dialogue_tag_prefix(text, self.dialogue_log.wide_tags)
                        } else {
                            None
                        };
                        let body = tag.map_or(text.as_str(), |(_, tail)| tail);
                        if self
                            .deferred_click_text
                            .get(&depth)
                            .is_some_and(|deferred| deferred.address == self.pc - 1)
                        {
                            let deferred = self.deferred_click_text.remove(&depth);
                            self.show_text(body, *wait, *literal, deferred, now_ms)
                        } else if let Some(target) = self.pretext_hook
                            && *starts_line
                            && !self.dialogue_continued
                            && self.pretext_depth.is_none()
                            && (!self.dialogue_log.pagetag || self.dialogue_log.tag.is_none())
                        {
                            let tag = tag.map_or("", |(name, _)| name);
                            self.dialogue_log.tag = Some(tag.to_owned());
                            self.calls.push(self.pc);
                            self.pretext_depth = Some(self.calls.len());
                            self.pc = target;
                            self.saving_allowed = false;
                            Ok(())
                        } else {
                            self.show_text(body, *wait, *literal, None, now_ms)
                        }
                    }),
            };
            if let Err(message) = result {
                let error = VmError {
                    line: located.line,
                    message,
                };
                self.fault = Some(error.clone());
                return Err(error);
            }
        }
        if let Some(path) = self.pending_image_reads.front() {
            return Ok(Yield::ImageAccess(path));
        }
        Ok(match &self.pause {
            None => Yield::Budget,
            Some(Pause::Advance { .. } | Pause::LeftOrRightClick) => Yield::Advance,
            Some(Pause::Choice {
                options,
                display_options,
                ..
            }) => Yield::Choice(display_options.as_deref().unwrap_or(options)),
            Some(Pause::Button { .. }) => Yield::Button,
            Some(Pause::System(request)) => Yield::System(*request),
            Some(Pause::FileExists { path, .. }) => Yield::FileExists(path),
            Some(Pause::CheckKey { name, .. }) => Yield::CheckKey(name),
            Some(Pause::SaveSlot { slot, write, .. }) => Yield::SaveSlot {
                slot: *slot,
                write: *write,
            },
            Some(Pause::LocalClock { .. }) => Yield::LocalClock,
            Some(Pause::SaveSlotTime { slot, .. }) => Yield::SaveSlotTime(*slot),
            Some(Pause::SaveSlotCaption { slot, .. }) => Yield::SaveSlotCaption(*slot),
            Some(Pause::SaveSlotExists { slot, .. }) => Yield::SaveSlotExists(*slot),
            Some(Pause::MovePointer(position)) => Yield::MovePointer(*position),
            Some(Pause::SpriteSize { sprite, .. }) => {
                Yield::SpriteSize(&self.staged_sprites[sprite])
            }
            Some(Pause::ReadCsv(path)) => Yield::ReadCsv(path),
            Some(Pause::WriteCsv { path, bytes }) => Yield::WriteCsv { path, bytes },
            Some(Pause::CaptureScreenshot { width, height }) => Yield::CaptureScreenshot {
                width: *width,
                height: *height,
            },
            Some(Pause::SaveScreenshot(path)) => Yield::SaveScreenshot(path),
            Some(Pause::DeleteScreenshot) => Yield::DeleteScreenshot,
            Some(Pause::Message { title, text }) => Yield::Message { title, text },
            Some(Pause::Confirm {
                title,
                text,
                yes_no,
                ..
            }) => Yield::Confirm {
                title,
                text,
                yes_no: *yes_no,
            },
            Some(
                Pause::Timer { until_ms, .. }
                | Pause::RevealText {
                    next_at_ms: until_ms,
                    ..
                },
            ) => Yield::Timer {
                until_ms: *until_ms,
            },
            Some(Pause::End) => Yield::End,
        })
    }

    fn present_options(&self, options: &[String]) -> Option<Vec<String>> {
        let translator = self.translator.as_ref();
        if translator.is_none() && !options.iter().any(|source| source.starts_with('`')) {
            return None;
        }
        Some(
            options
                .iter()
                .map(|source| {
                    translate(translator, source)
                        .unwrap_or_else(|| strip_display_marker(source).to_owned())
                })
                .collect(),
        )
    }

    /// Re-read translation results after the Host updates its cache.
    pub fn refresh_text_translations(&mut self) {
        translation::refresh(
            &self.scene.text,
            &mut self.scene.translation_spans,
            self.translator.as_ref(),
        );
        if let Some(Pause::Choice { options, .. }) = &self.pause {
            let presented = self.present_options(options);
            if let Some(Pause::Choice {
                display_options, ..
            }) = &mut self.pause
            {
                *display_options = presented;
            }
        }
        for button in self
            .choice_buttons
            .values_mut()
            .chain(self.scene.choice_buttons.values_mut())
        {
            button.translation = translate(self.translator.as_ref(), &button.caption);
        }
        // The Host may have a bounded translation queue. Submit visible text first.
        self.dialogue_log
            .refresh_translations(self.translator.as_ref());
    }

    fn pretext_line(program: &Program, address: usize) -> Option<&Op> {
        // The callback saves the address after the text it delays.
        let op = &program.ops.get(address.checked_sub(1)?)?.op;
        matches!(
            op,
            Op::Text {
                starts_line: true,
                ..
            }
        )
        .then_some(op)
    }

    fn assign_fields<'b>(
        &mut self,
        args: &[&str],
        mut pieces: impl Iterator<Item = &'b str>,
        parse_number: impl Fn(&Self, &str) -> i32,
    ) -> Exec {
        for arg in args {
            let piece = pieces.next().unwrap_or_default();
            if arg.starts_with('$') {
                let slot = self.slot(arg, '$')?;
                self.strings.insert(slot, piece.to_owned());
            } else {
                let destination = self.number_target(arg)?;
                self.write_number(destination, parse_number(self, piece));
            }
        }
        Ok(())
    }

    fn prepare_dialogue_line(&mut self, starts_line: bool, now_ms: u64) -> Exec {
        if !starts_line {
            return Ok(());
        }
        if self.dialogue_page_break_pending {
            self.advance_page();
        }
        if !self.page_save_point_pending {
            return Ok(());
        }
        if self.manual_save_points {
            self.page_save_point_pending = false;
            self.capture_save_checkpoint(now_ms, self.pc - 1)
                .map_err(|error| error.to_string())?;
        } else if self.text_hook.is_some() && self.saving_allowed {
            // A custom text menu can save while the live state is inside the menu.
            self.capture_save_checkpoint(now_ms, self.pc - 1)
                .map_err(|error| error.to_string())?;
            self.page_save_point_pending = false;
        }
        Ok(())
    }

    fn show_text(
        &mut self,
        text: &str,
        wait: TextWait,
        literal: bool,
        deferred: Option<DeferredClickText>,
        now_ms: u64,
    ) -> Exec {
        if self.set_text_window_visible(true, now_ms) {
            self.pc -= 1;
            if let Some(deferred) = deferred {
                self.deferred_click_text.insert(self.calls.len(), deferred);
            }
            return Ok(());
        }
        if deferred.as_ref().is_some_and(|text| text.line_break) {
            self.finish_text(TextWait::None, now_ms);
            return Ok(());
        }
        if self.dialogue_page_break_pending {
            self.advance_page();
        }
        let start = self.scene.text.len();
        let controls_only = !literal && {
            let mut remaining = text;
            while let Some(tail) = dialogue_timing_prefix(remaining)
                .map(|(_, tail)| tail)
                .or_else(|| {
                    dialogue_color_prefix(remaining).map(|(_, tail)| tail.trim_ascii_start())
                })
            {
                remaining = tail;
            }
            !text.is_empty() && remaining.is_empty()
        };
        let linepage_wait = deferred
            .as_ref()
            .and_then(|text| text.linepage_wait)
            .or_else(|| {
                if self.linepage
                    && !controls_only
                    && wait == TextWait::None
                    && (!text.is_empty() || deferred.is_some())
                {
                    Some(if self.linepage2 {
                        self.click_text_wait_at(self.scene.source_cursor())
                    } else {
                        TextWait::Page
                    })
                } else {
                    None
                }
            });
        let wait = linepage_wait.unwrap_or(wait);
        let wait = if !self.click_text.is_empty()
            || deferred.is_some()
            || (!literal && text.contains(['!', '$', '#']))
        {
            self.append_click_text(text, wait, literal, deferred, linepage_wait, now_ms)?
        } else {
            if literal {
                self.append_text(text, true);
            } else {
                self.append_dialogue_with_assignments(text)?;
            }
            wait
        };
        if linepage_wait == Some(TextWait::Click)
            && !self.deferred_click_text.contains_key(&self.calls.len())
        {
            self.defer_line_break();
        }
        let wait = if controls_only
            && wait == TextWait::None
            && (self.scene.text.is_empty() || self.scene.text.ends_with('\n'))
        {
            self.dialogue_continued = false;
            TextWait::Continue
        } else {
            self.dialogue_continued = wait == TextWait::Continue;
            wait
        };
        let end = self.scene.text.len();
        let source = &self.scene.text[start..end];
        let mut cursor = start;
        let links = self.scene.text_buttons.ranges_from(start);
        let spans = links.chain(std::iter::once(end..end)).flat_map(|link| {
            let plain = cursor..link.start;
            cursor = link.end;
            [plain, link]
        });
        for span in spans {
            let text = &self.scene.text[span.clone()];
            if !text.trim().is_empty() {
                self.scene.translation_spans.push(TranslationSpan {
                    source: span,
                    replacement: translation::translate_dialogue(self.translator.as_ref(), text),
                });
            }
        }
        self.dialogue_characters = self
            .dialogue_characters
            .saturating_add(source.chars().count() as u64);
        let delay = match self.text_delay_ms.or_else(|| {
            self.scene
                .text_window
                .as_ref()
                .map(|window| window.char_delay_ms)
        }) {
            Some(-1) => self.default_text_speeds[self.text_speed as usize],
            Some(delay) => delay.max(0) as u32,
            None => 0,
        };
        if self.click_mode != ClickMode::Page
            && delay > 0
            && let Some(first) = self.scene.text[start..].chars().next()
        {
            self.scene.visible_text_end = Some(start + first.len_utf8());
            self.pause = Some(Pause::RevealText {
                next_at_ms: now_ms.saturating_add(u64::from(delay)),
                delay_ms: delay,
                wait,
            });
        } else {
            self.finish_text(wait, now_ms);
        }
        Ok(())
    }

    fn finish_text(&mut self, wait: TextWait, now_ms: u64) {
        self.scene.visible_text_end = None;
        match wait {
            TextWait::None => self.scene.text.push('\n'),
            TextWait::Continue => {}
            TextWait::Click | TextWait::Page => {
                let clear_page = wait == TextWait::Page;
                if let Some(target) = self.text_hook {
                    self.calls.push(self.pc);
                    self.text_waits.insert(self.calls.len(), clear_page);
                    self.saving_allowed = false;
                    self.pc = target;
                } else if !clear_page && self.click_mode == ClickMode::Page {
                    self.dialogue_characters = 0;
                } else {
                    self.pause = Some(Pause::Advance {
                        clear_page,
                        dialogue: true,
                        deadline_ms: self.dialogue_deadline(now_ms),
                    });
                }
            }
        }
    }

    fn append_text(&mut self, text: &str, literal: bool) {
        let text = if self.program.legacy_waits {
            Cow::Borrowed(text)
        } else {
            remove_wait_escapes(text)
        };
        if !literal {
            self.append_dialogue(&text);
        } else if self.scene.ruby_style.is_some() {
            self.append_annotated_text(&text);
        } else {
            self.scene.text.push_str(&text);
        }
    }

    fn append_dialogue_with_assignments(&mut self, mut text: &str) -> Exec {
        while let Some(start) = text.find('{') {
            self.expand_dialogue_segment(&text[..start])?;
            text = &text[start..];
            if let Some((fields, remaining)) = dialogue_assignment_prefix(text) {
                self.assign_dialogue_variables(fields)?;
                text = remaining;
            } else {
                self.scene.text.push('{');
                text = &text[1..];
            }
        }
        self.expand_dialogue_segment(text)
    }

    fn expand_dialogue_segment(&mut self, text: &str) -> Exec {
        if text.contains(['%', '$']) {
            self.append_text(&self.expand_text(text)?, false);
        } else {
            self.append_text(text, false);
        }
        Ok(())
    }

    fn assign_dialogue_variables(&mut self, fields: &str) -> Exec {
        let mut fields = fields.split(',');
        while let Some(variable) = fields.next() {
            let value = fields
                .next()
                .ok_or("expected a dialogue assignment value")?;
            let variable = variable.trim_ascii();
            let Some(sigil) = variable
                .chars()
                .next()
                .filter(|sigil| matches!(sigil, '$' | '%'))
            else {
                return Err("expected a dialogue assignment variable".into());
            };
            let slot = variable[1..]
                .parse::<u16>()
                .map_err(|_| "invalid dialogue assignment slot")?;
            if sigil == '$' {
                self.strings.insert(slot, value.to_owned());
            } else {
                self.write_number(NumberTarget::Scalar(slot), self.number_expr(value)?);
            }
        }
        Ok(())
    }

    fn append_annotated_text(&mut self, mut text: &str) {
        while let Some(start) = text.find('(') {
            self.scene.text.push_str(&text[..start]);
            text = &text[start..];
            if let Some((base, reading, remaining)) = ruby_prefix(text) {
                let start = self.scene.text.len();
                self.scene.text.push_str(base);
                if let Some(style) = &self.scene.ruby_style {
                    self.scene.ruby_spans.push(RubySpan {
                        start,
                        end: self.scene.text.len(),
                        reading: reading.to_owned(),
                        style: style.clone(),
                    });
                }
                text = remaining;
            } else {
                self.scene.text.push('(');
                text = &text[1..];
            }
        }
        self.scene.text.push_str(text);
    }

    fn expand_text(&self, mut remaining: &str) -> Exec<String> {
        let mut expanded = String::with_capacity(remaining.len());
        while let Some(index) = remaining.find(['%', '$']) {
            expanded.push_str(&remaining[..index]);
            remaining = &remaining[index..];
            let sigil = char::from(remaining.as_bytes()[0]);
            let name = &remaining[1..];
            let len = dialogue_variable_length(name);
            if len == 0 {
                expanded.push(sigil);
                remaining = name;
                continue;
            }
            let slot = self.slot(&remaining[..len + 1], sigil)?;
            if sigil == '%' {
                expanded.push_str(&format_script_number(
                    self.number(slot),
                    self.program.encoding,
                ));
            } else {
                expanded.push_str(self.string(slot));
            }
            remaining = remaining[len + 1..].trim_ascii_start();
        }
        expanded.push_str(remaining);
        Ok(expanded)
    }

    /// Zero-based index of the highlighted choice during a standard choice wait.
    pub fn choice_hover(&self) -> Option<usize> {
        match self.pause {
            Some(Pause::Choice { .. }) => self.choice_hover,
            _ => None,
        }
    }

    /// Report a change in the highlighted standard choice, by zero-based index.
    pub fn set_choice_hover(&mut self, choice: Option<usize>) -> bool {
        let Some(Pause::Choice { options, .. }) = &self.pause else {
            return false;
        };
        if choice.is_some_and(|index| index >= options.len()) || self.choice_hover == choice {
            return false;
        }
        self.choice_hover = choice;
        if choice.is_some() {
            self.play_choice_sound(ChoiceSound::Hover);
        }
        true
    }

    fn play_choice_sound(&mut self, sound: ChoiceSound) {
        let path = &self.choice_sounds[sound as usize];
        if !path.is_empty() {
            self.queue_audio(AudioEvent::InterfaceSound { path: path.clone() });
        }
    }

    /// Whether the current script button wait activates on a press instead of a release.
    pub fn button_activates_on_press(&self) -> bool {
        matches!(self.pause, Some(Pause::Button { .. })) && self.button_on_press
    }

    /// Whether the current button wait accepts a named event instead of a numeric code.
    pub fn is_bexec_wait(&self) -> bool {
        matches!(
            self.pause,
            Some(Pause::Button {
                event_slot: Some(_),
                ..
            })
        )
    }

    /// Whether this key should be routed to the current button wait.
    pub fn captures_button_key(&self, key: ButtonKey) -> bool {
        matches!(self.pause, Some(Pause::Button { .. }))
            && (self.button_key_code(key).is_some()
                || key == ButtonKey::Space
                || (self.is_bexec_wait() && self.button_keys.accepts_bexec(key)))
    }

    /// Whether a captured keyboard input completes the wait on key down.
    pub fn button_key_activates_on_press(&self, key: ButtonKey) -> bool {
        self.button_activates_on_press()
            || match key {
                ButtonKey::Ctrl => self.is_bexec_wait(),
                ButtonKey::Space => {
                    self.captures_button_key(key)
                        && (self.button_keys.space_click || !self.button_escape_space_enabled)
                }
                _ => false,
            }
    }

    fn button_key_code(&self, key: ButtonKey) -> Option<i32> {
        match key {
            ButtonKey::Escape if self.button_escape_space_enabled => Some(-10),
            ButtonKey::Space
                if self.button_escape_space_enabled && !self.button_keys.space_click =>
            {
                Some(-11)
            }
            _ => self.button_keys.result(key),
        }
    }

    /// Whether to route a middle click to the current button wait.
    pub fn captures_middle_click(&self) -> bool {
        self.is_bexec_wait()
            || (self.button_keys.middle_click && matches!(self.pause, Some(Pause::Button { .. })))
    }

    /// Whether the current button wait accepts a wheel event.
    pub fn captures_wheel(&self) -> bool {
        self.is_bexec_wait()
            || (self.button_wheel_enabled && matches!(self.pause, Some(Pause::Button { .. })))
    }

    /// Button IDs that should complete the current wait when the pointer moves over them.
    pub fn hover_activation_range(&self) -> Option<std::ops::RangeInclusive<i32>> {
        if !matches!(self.pause, Some(Pause::Button { .. })) {
            return None;
        }
        self.button_hover_range.map(|[first, last]| first..=last)
    }

    /// Whether a secondary click should advance the script instead of opening a host menu.
    pub fn waiting_for_right_click(&self) -> bool {
        matches!(self.pause, Some(Pause::LeftOrRightClick))
    }

    /// Supply the most recent pointer position in script coordinates.
    pub fn set_pointer_position(&mut self, position: [i32; 2]) {
        self.pointer_position = position;
    }

    /// Advance image cells without consuming input or resuming script execution.
    /// Returns whether a visible cell changed in the published scene.
    pub fn update_animations(&mut self, now_ms: u64) -> bool {
        self.last_now_ms = now_ms;
        for sprite in self
            .staged_sprites
            .values_mut()
            .chain(self.staged_extended_sprites.values_mut())
        {
            sprite.advance_animation(now_ms);
        }
        for portrait in self.staged_standing_animations.values_mut() {
            portrait.advance(now_ms);
        }
        let mut changed = false;
        for portrait in self.scene.standing_animations.values_mut() {
            changed |= portrait.advance(now_ms) && !self.scene.sprites_hidden;
        }
        for (sprites, hidden) in [
            (&mut self.scene.sprites, self.scene.sprites_hidden),
            (
                &mut self.scene.extended_sprites,
                self.scene.extended_sprites_hidden,
            ),
        ] {
            for sprite in sprites.values_mut() {
                changed |= sprite.advance_animation(now_ms) && !hidden;
            }
        }
        changed
    }

    /// Earliest clock deadline for a visible animation in the published scene.
    pub fn next_animation_update(&self) -> Option<u64> {
        let scene = &self.scene;
        scene
            .sprites
            .values()
            .filter(|_| !scene.sprites_hidden)
            .chain(
                scene
                    .extended_sprites
                    .values()
                    .filter(|_| !scene.extended_sprites_hidden),
            )
            .filter(|sprite| sprite.visible)
            .filter_map(|sprite| sprite.animation.as_ref()?.next_update())
            .chain(
                scene
                    .standing_animations
                    .values()
                    .filter(|_| !scene.sprites_hidden)
                    .filter_map(|portrait| portrait.animation.next_update()),
            )
            .min()
    }

    /// The current button wait expires at this clock time. The result is -5
    /// when `usewheel` is enabled and -2 otherwise.
    pub fn button_wait_deadline(&self) -> Option<u64> {
        match &self.pause {
            Some(Pause::Button {
                wait_for_voice: true,
                ..
            }) if self.voice_playing => None,
            Some(Pause::Button { deadline_ms, .. }) => *deadline_ms,
            _ => None,
        }
    }

    /// Whether the script enables the built-in auto mode menu item.
    pub fn auto_mode_menu(&self) -> bool {
        self.auto_mode_menu
    }

    pub fn auto_mode(&self) -> bool {
        self.auto_mode
    }

    /// Toggle automatic advancement and update the current dialogue wait.
    pub fn set_auto_mode(&mut self, enabled: bool, now_ms: u64) {
        if enabled == self.auto_mode {
            return;
        }
        self.auto_mode = enabled;
        let scheduled = self.dialogue_deadline(now_ms);
        match &mut self.pause {
            Some(Pause::Advance {
                dialogue: true,
                deadline_ms,
                ..
            }) => {
                *deadline_ms = scheduled;
            }
            Some(Pause::Button {
                text_wait: true,
                deadline_ms,
                timeout_advances_text,
                ..
            }) if self.button_timeout_ms.is_none() => {
                *deadline_ms = scheduled;
                *timeout_advances_text = scheduled.is_some();
            }
            _ => {}
        }
    }

    /// Update the voice channel state for automatic dialogue and voice-sensitive button waits.
    pub fn set_voice_playing(&mut self, playing: bool) {
        self.voice_playing = playing;
        if let Some(Pause::Button {
            wait_for_voice: true,
            voice_started,
            deadline_ms,
            ..
        }) = &mut self.pause
        {
            if playing {
                *voice_started = true;
            } else if std::mem::take(voice_started) {
                *deadline_ms = Some(self.last_now_ms);
            }
        }
    }

    fn hold_dialogue_for_voice(&self) -> bool {
        self.auto_mode && self.voice_playing
    }

    fn dialogue_deadline(&self, now_ms: u64) -> Option<u64> {
        let delay = if self.auto_mode {
            let time = u64::from(self.auto_mode_time.unsigned_abs());
            if self.auto_mode_time < 0 {
                time.saturating_mul(self.dialogue_characters)
            } else {
                time
            }
        } else {
            u64::from(self.autoclick_ms?)
        };
        Some(now_ms.saturating_add(delay))
    }

    fn page_click_skips_pause(&self) -> bool {
        if self.click_mode != ClickMode::Page {
            return false;
        }
        match self.pause {
            Some(
                Pause::Advance {
                    dialogue: true,
                    clear_page: false,
                    ..
                }
                | Pause::RevealText { .. },
            ) => true,
            Some(Pause::Button {
                text_wait,
                event_slot,
                ..
            }) if text_wait || event_slot.is_some() => self
                .text_waits
                .last_key_value()
                .is_some_and(|(_, page)| !page),
            _ => false,
        }
    }

    /// A pending wait can complete without input at this time.
    pub fn input_wait_deadline(&self) -> Option<u64> {
        if self.page_click_skips_pause() {
            return Some(self.last_now_ms);
        }
        match &self.pause {
            Some(Pause::Advance {
                deadline_ms,
                dialogue,
                ..
            }) => {
                if *dialogue && self.hold_dialogue_for_voice() {
                    None
                } else {
                    *deadline_ms
                }
            }
            Some(Pause::Button {
                timeout_advances_text: true,
                ..
            }) if self.hold_dialogue_for_voice() => None,
            _ => self.button_wait_deadline(),
        }
    }

    fn resume(&mut self, now_ms: u64, input: Option<Input>) {
        let input = if self.page_click_skips_pause() {
            Some(Input::AdvanceSilently)
        } else {
            input
        };
        let silent_advance = input == Some(Input::AdvanceSilently);
        let input = if silent_advance {
            Some(Input::Advance)
        } else {
            input
        };
        if let Some(Pause::RevealText {
            next_at_ms,
            delay_ms,
            wait,
        }) = self.pause
        {
            if input == Some(Input::Advance) {
                self.pause = None;
                self.finish_text(wait, now_ms);
            } else if now_ms >= next_at_ms {
                self.reveal_text(now_ms, next_at_ms, delay_ms, wait);
            }
            return;
        }
        let (input, button_down) = match input {
            Some(Input::ButtonDown(hit)) => {
                (Some(hit.map_or(Input::Button(0), Input::ButtonHit)), true)
            }
            Some(Input::ButtonKeyDown(key)) => {
                let click = match key {
                    ButtonKey::Enter => !self.button_keys.enter,
                    ButtonKey::Space => self.button_keys.space_click,
                    _ => false,
                };
                (Some(Input::ButtonKey(key)), click)
            }
            input => (input, false),
        };
        let deadline_reached = self.input_wait_deadline().is_some_and(|at| now_ms >= at);
        let mut click_sound = None;
        match (&self.pause, input) {
            (Some(Pause::Confirm { destination, .. }), Some(Input::Confirm(accepted))) => {
                self.write_number(*destination, i32::from(accepted));
            }
            (Some(Pause::CheckKey { destination, .. }), Some(Input::KeyPressed(pressed))) => {
                self.write_number(*destination, i32::from(pressed));
            }
            (Some(Pause::FileExists { destination, .. }), Some(Input::FileExists(exists)))
            | (
                Some(Pause::SaveSlotExists { destination, .. }),
                Some(Input::SaveSlotExists(exists)),
            ) => {
                self.write_number(*destination, i32::from(exists));
            }

            (
                Some(Pause::LocalClock { date, fields }),
                Some(Input::LocalClock([year, month, day, hour, minute, second])),
            ) => {
                let values = if *date {
                    [((i64::from(year) - 1900) % 100) as i32, month, day]
                } else {
                    [hour, minute, second]
                };
                for (field, value) in (*fields).into_iter().zip(values) {
                    self.write_number(field, value);
                }
            }
            (Some(Pause::SaveSlotTime { fields, .. }), Some(Input::SaveSlotTime(time))) => {
                let fields = *fields;
                if let Some(time) = time {
                    for (field, number) in fields.into_iter().zip(time) {
                        self.write_number(field, i32::from(number));
                    }
                } else {
                    self.write_number(fields[0], 0);
                }
            }
            (
                Some(Pause::SpriteSize {
                    sprite,
                    width,
                    height,
                    cells,
                }),
                Some(Input::SpriteSize([px_width, px_height])),
            ) => {
                let (width, height, cells) = (*width, *height, *cells);
                let cell_count = self.staged_sprites[sprite].cell_count().unwrap_or(0);
                self.write_number(width, i32::try_from(px_width).unwrap_or(i32::MAX));
                self.write_number(height, i32::try_from(px_height).unwrap_or(i32::MAX));
                if let Some(cells) = cells {
                    self.write_number(cells, i32::from(cell_count));
                }
            }
            (
                Some(
                    Pause::System(_)
                    | Pause::Message { .. }
                    | Pause::WriteCsv { .. }
                    | Pause::CaptureScreenshot { .. }
                    | Pause::SaveScreenshot(_)
                    | Pause::DeleteScreenshot
                    | Pause::SaveSlot { .. }
                    | Pause::MovePointer(_),
                ),
                Some(Input::Advance),
            ) => {}
            (
                Some(Pause::Advance {
                    clear_page,
                    dialogue,
                    ..
                }),
                input,
            ) if input == Some(Input::Advance) || deadline_reached => {
                if !silent_advance && input == Some(Input::Advance) {
                    click_sound = Some(usize::from(*clear_page));
                }
                if *dialogue {
                    self.dialogue_characters = 0;
                }
                if *clear_page {
                    self.advance_page();
                }
            }
            (
                Some(Pause::LeftOrRightClick),
                Some(button @ (Input::Advance | Input::RightClick)),
            ) => {
                self.return_value = i32::from(button == Input::Advance);
                if !silent_advance {
                    click_sound = Some(0);
                }
            }
            (Some(Pause::Choice { targets, mode, .. }), Some(Input::Choose(index))) => {
                let Some(&target) = targets.get(index) else {
                    return;
                };
                match *mode {
                    ChoiceMode::Jump => self.pc = target,
                    ChoiceMode::Call => {
                        self.calls.push(self.pc);
                        self.pc = target;
                    }
                    ChoiceMode::Number(slot) => {
                        self.write_number(slot, target as i32);
                    }
                }
                self.choice_hover = None;
                self.play_choice_sound(ChoiceSound::Confirm);
                self.advance_page();
            }
            (
                Some(Pause::Button {
                    slot,
                    event_slot,
                    preserve,
                    started_ms,
                    text_wait,
                    ..
                }),
                _,
            ) => {
                let (slot, event_slot, preserve) = (*slot, *event_slot, *preserve);
                let bexec = event_slot.is_some();
                let skipping = (bexec || *text_wait)
                    && input == Some(Input::Advance)
                    && (self.fast_forwarding || silent_advance);
                let (id, event, selected) = if skipping {
                    (if bexec { -1 } else { 0 }, "SKIP".to_owned(), false)
                } else if deadline_reached {
                    let id = if self.auto_mode || self.autoclick_ms.is_some() {
                        0
                    } else if self.button_wheel_enabled {
                        -5
                    } else {
                        -2
                    };
                    (id, "TIMEOUT".to_owned(), false)
                } else {
                    match input {
                        Some(Input::Button(id @ 1..) | Input::ButtonHit(id @ 0..)) => {
                            (id, format!("S{id}"), true)
                        }
                        Some(Input::Button(0)) => {
                            (if bexec { -1 } else { 0 }, "LCLICK".to_owned(), false)
                        }
                        Some(Input::Button(-1)) => (-1, "RCLICK".to_owned(), false),
                        Some(Input::MiddleClick) if self.captures_middle_click() => {
                            (-70, "MCLICK".to_owned(), false)
                        }
                        Some(Input::ButtonKey(key)) if self.captures_button_key(key) => {
                            if let Some(id) = self.button_key_code(key) {
                                (id, key.event_name(), false)
                            } else if key == ButtonKey::Enter
                                || (key == ButtonKey::Space && self.button_keys.space_click)
                            {
                                if let Some(id) = self.hovered_button {
                                    (id, format!("S{id}"), true)
                                } else {
                                    (
                                        if bexec { -1 } else { 0 },
                                        ButtonKey::Enter.event_name(),
                                        false,
                                    )
                                }
                            } else {
                                let id = match key {
                                    ButtonKey::Ctrl => 0,
                                    ButtonKey::Space if !bexec => 0,
                                    _ => -1,
                                };
                                (id, key.event_name(), false)
                            }
                        }
                        Some(Input::Advance) if *text_wait => (0, "RETURN".to_owned(), false),
                        Some(Input::Wheel { up }) if self.captures_wheel() => {
                            if up {
                                (-2, "WHEELUP".to_owned(), false)
                            } else {
                                (-3, "WHEELDOWN".to_owned(), false)
                            }
                        }
                        _ => return,
                    }
                };
                let atlas = self
                    .scene
                    .buttons
                    .iter()
                    .find(|button| button.id == id)
                    .copied();
                if selected && !self.has_button(id) {
                    return;
                }
                self.last_button_wait_ms = elapsed_ms(now_ms, *started_ms);
                self.button_hover_range = None;
                self.button_on_press = false;
                self.button_keys = ButtonKeys::default();
                self.dialogue_characters = 0;
                if *text_wait && !deadline_reached && !silent_advance && !selected && id == 0 {
                    click_sound = Some(usize::from(self.text_hook_is_page()));
                }
                if selected {
                    self.set_button_hover(Some(id));
                    self.set_button_pressed(Some(id));
                    if !preserve {
                        self.buttons.clear();
                        self.sprite_buttons.clear();
                        self.choice_buttons.clear();
                        self.button_controls.clear();
                        self.button_poses.clear();
                        self.button_default_controls = None;
                        self.scene.selected_button = atlas;
                    }
                } else if id != -1 || self.pressed_button.is_some() {
                    self.set_button_hover(None);
                }
                self.hovered_button = None;
                self.pressed_button = None;
                self.scene.text_buttons.enable(false);
                self.scene.buttons.clear();
                self.scene.sprite_buttons.clear();
                self.scene.choice_buttons.clear();
                if let Some(slot) = slot {
                    self.write_number(slot, if bexec { id.max(-1) } else { id });
                }
                if let Some(slot) = event_slot {
                    self.strings.insert(slot, event.clone());
                }
                self.last_button_event = Some(event);
                self.last_button_down = button_down && !deadline_reached;
            }
            (
                Some(Pause::Timer {
                    until_ms,
                    skippable,
                }),
                _,
            ) if now_ms >= *until_ms || (*skippable && input == Some(Input::Advance)) => {
                let completed_shake = self.scene.shake.take().is_some();
                let completed_effect = self.scene.effect.take().is_some();
                if completed_shake || completed_effect {
                    let until_ms = (*until_ms)
                        .min(now_ms)
                        .saturating_add(u64::from(self.effect_blank_ms));
                    if now_ms < until_ms {
                        self.pause = Some(Pause::Timer {
                            until_ms,
                            skippable: false,
                        });
                        return;
                    }
                }
            }
            _ => return,
        }
        if let Some(index) = click_sound {
            let path = &self.click_sounds[index];
            if !path.is_empty() {
                self.queue_audio(AudioEvent::InterfaceSound { path: path.clone() });
            }
        }
        self.pause = None;
    }

    pub fn text_speed(&self) -> TextSpeed {
        self.text_speed
    }

    /// Select one of the game's default speeds for subsequent dialogue.
    pub fn set_text_speed(&mut self, speed: TextSpeed) {
        self.text_speed = speed;
        self.text_delay_ms = Some(-1);
    }

    /// Apply the player's click setting for dialogue in the current game session.
    pub fn set_click_mode(&mut self, mode: ClickMode) {
        self.click_mode = mode;
    }

    /// Whether the current timer is revealing dialogue glyphs.
    pub fn is_revealing_text(&self) -> bool {
        matches!(self.pause, Some(Pause::RevealText { .. }))
    }

    fn reveal_text(&mut self, now_ms: u64, next_at_ms: u64, delay_ms: u32, wait: TextWait) {
        let delay = u64::from(delay_ms);
        let steps = ((now_ms - next_at_ms) / delay).saturating_add(1);
        let visible_end = self
            .scene
            .visible_text_end
            .expect("active text reveal needs a cursor");
        let remaining = &self.scene.text[visible_end..];
        if let Ok(last) = usize::try_from(steps - 1)
            && let Some((offset, character)) = remaining.char_indices().nth(last)
        {
            self.scene.visible_text_end = Some(visible_end + offset + character.len_utf8());
            self.pause = Some(Pause::RevealText {
                next_at_ms: next_at_ms.saturating_add(steps.saturating_mul(delay)),
                delay_ms,
                wait,
            });
        } else {
            self.pause = None;
            self.finish_text(wait, now_ms);
        }
    }

    fn text_hook_is_page(&self) -> bool {
        self.text_waits
            .last_key_value()
            .is_some_and(|(_, page)| *page)
    }

    fn advance_page(&mut self) {
        self.dialogue_log.advance(
            std::mem::take(&mut self.scene.text),
            std::mem::take(&mut self.scene.translation_spans),
        );
        self.clear_text();
    }

    fn clear_text(&mut self) {
        self.dialogue_page_break_pending = false;
        self.page_save_point_pending = true;
        self.dialogue_log.tag = None;
        self.dialogue_continued = false;
        self.scene.text.clear();
        self.scene.line_break_rules.clear_page();
        self.scene.translation_spans.clear();
        self.scene.dialogue_colors.clear();
        self.dialogue_characters = 0;
        self.scene.visible_text_end = None;
        self.scene.ruby_spans.clear();
        self.scene.text_buttons.clear_page();
        self.scene.text_cursor = self.text_start_cursor();
    }

    fn text_start_cursor(&self) -> [i32; 2] {
        let column = match (&self.scene.text_window, self.scene.text_direction) {
            (Some(window), TextDirection::Vertical) => window.grid[0].max(1) - 1,
            _ => 0,
        };
        [column, 0]
    }

    /// Restart at `*start` and keep the script's definitions and globals.
    pub fn reset_game(&mut self) -> Result<(), VmError> {
        self.reset().map_err(|message| VmError { line: 0, message })
    }

    fn reset(&mut self) -> Exec {
        let start = self.label("*start")?;
        if self.globals_enabled {
            let global_start = self.program.global_start;
            self.numbers = self.numbers.split_off(&global_start);
            self.strings = self.strings.split_off(&global_start);
        } else {
            self.numbers.clear();
            self.strings.clear();
        }
        self.pc = start;
        self.last_jump_marker = None;
        self.calls.clear();
        self.pretext_depth = None;
        self.dialogue_continued = false;
        self.dialogue_page_break_pending = false;
        self.text_waits.clear();
        self.deferred_click_text.clear();
        self.click_trap = ClickTrap::default();
        self.load_return = None;
        self.fast_forwarding = false;
        self.click_mode = ClickMode::Normal;
        self.page_save_point_pending = true;
        self.saving_allowed = true;
        self.save_checkpoint = None;
        self.call_arguments.clear();
        self.keep_text_during_effects = false;
        self.text_delay_ms = None;
        self.csv = None;
        self.auto_mode = false;
        self.dialogue_characters = 0;
        self.loops.clear();
        self.scene.line_break_rules.enabled = true;
        self.scene.line_break_rules.reset_page();
        self.choice_hover = None;
        let mut layers = std::mem::take(&mut self.scene.layers);
        for layer in layers.values_mut() {
            let LayerEffect::OldMovie { settings, .. } = layer;
            *settings = None;
        }
        self.scene = Scene {
            layers,
            line_break_rules: std::mem::take(&mut self.scene.line_break_rules),
            dialogue_font: self.scene.dialogue_font.take(),
            text_shadow_offset: self.scene.text_shadow_offset,
            window_effect: self.scene.window_effect.take(),
            standing_layer: self.scene.standing_layer,
            window_behind_sprites: self.scene.window_behind_sprites,
            choice_colors: self.scene.choice_colors,
            ..Scene::default()
        };
        self.staged_background = Background::Color([0; 3]);
        self.staged_filter = SceneFilter::default();
        self.staged_sprites.clear();
        self.staged_extended_sprites.clear();
        self.staged_bars.clear();
        self.staged_number_displays.clear();
        self.clear_staged_standing();
        self.staged_standing_order = default_standing_order();
        self.buttons.clear();
        self.sprite_buttons.clear();
        self.choice_buttons.clear();
        self.custom_choices.clear();
        self.button_controls.clear();
        self.button_poses.clear();
        self.button_default_controls = None;
        self.hovered_button = None;
        self.pressed_button = None;
        self.button_timeout_ms = None;
        self.button_timeout_waits_for_voice = false;
        self.button_hover_range = None;
        self.button_on_press = false;
        self.button_keys = ButtonKeys::default();
        self.last_button_wait_ms = 0;
        self.last_button_event = None;
        self.last_button_down = false;
        self.return_value = 0;
        self.dialogue_log.clear();
        self.lookback_flush_pending = true;
        self.audio
            .retain(|event| matches!(event, AudioEvent::Volume { .. }));
        self.queue_audio(AudioEvent::StopAll);
        self.pause = None;
        self.pending_image_reads.clear();
        self.fault = None;
        Ok(())
    }

    fn execute(&mut self, name: &str, raw: &str, line: usize, now_ms: u64) -> Exec {
        if self.subroutines.contains(name) {
            let target = self.label(&format!("*{name}"))?;
            self.call_subroutine(target, &arguments(raw)?);
            return Ok(());
        }
        let name = name.strip_prefix('_').unwrap_or(name);
        if name.eq_ignore_ascii_case("if") || name.eq_ignore_ascii_case("notif") {
            return self.conditional(name, raw, line, now_ms);
        }
        if name == "for" {
            return self.start_loop(raw);
        }
        if let Some((clip, numbered_channel)) = name
            .strip_prefix("dv")
            .map(|clip| (clip, true))
            .or_else(|| name.strip_prefix('v').map(|clip| (clip, false)))
            && clip.as_bytes().first().is_some_and(u8::is_ascii_digit)
        {
            count(&arguments(raw)?, 0, 0)?;
            let event = if numbered_channel {
                AudioEvent::Wave {
                    channel: 0,
                    path: format!("voice/{clip}.wav"),
                    repeat: false,
                }
            } else {
                AudioEvent::LegacyWave {
                    path: format!("wav/{clip}.wav"),
                    repeat: false,
                }
            };
            self.queue_audio(event);
            return Ok(());
        }
        let parse_arguments = || {
            if name == "puttext" && raw.starts_with('`') {
                Ok(vec![raw])
            } else {
                arguments(raw)
            }
        };
        dispatch_commands!(name, args = parse_arguments(), {
            if !self.allow_unknown_commands {
                return Err(format!("unsupported command {name:?}"));
            }
            let message = match self.script_warnings.len() {
                ..MAX_SCRIPT_WARNINGS => format!("unsupported command {name:?}"),
                MAX_SCRIPT_WARNINGS => "additional script warnings omitted".into(),
                _ => return Ok(()),
            };
            self.script_warnings.push(VmError { line, message });
        };
            "english" | "labellog" => {
                count(&args, 0, 0)?;
            }
            // The portable ONScripter release ignores these Windows plug-in declarations.
            "spi" => {}
            "filelog" => {
                count(&args, 0, 0)?;
                self.file_log_enabled = true;
            }
            "transmode" => {
                count(&args, 1, 1)?;
                self.image_transparency = match args[0].to_ascii_lowercase().as_str() {
                    "leftup" => ImageTransparency::KeyTopLeft,
                    "copy" => ImageTransparency::Copy,
                    "alpha" => ImageTransparency::Alpha,
                    "righttup" => ImageTransparency::KeyTopRight,
                    _ => return Err("unknown transmode transparency mode".into()),
                };
            }
            "setlayer" => {
                count(&args, 3, 3)?;
                let id = self.sprite_slot(args[0])?;
                let interval_ms = self.number_expr(args[1])?.max(0) as u32;
                let plugin = self.string_expr(args[2])?;
                if plugin
                    .split(['/', '\\'])
                    .any(|part| part.eq_ignore_ascii_case("oldmovie.dll"))
                {
                    self.scene.layers.insert(
                        id,
                        LayerEffect::OldMovie {
                            interval_ms,
                            settings: None,
                        },
                    );
                }
            }
            "layermessage" => {
                count(&args, 2, 2)?;
                let id = self.sprite_slot(args[0])?;
                let message = self.string_expr(args[1])?;
                if let Some(LayerEffect::OldMovie { settings, .. }) = self.scene.layers.get_mut(&id)
                {
                    if let Some(next) = OldMovieSettings::parse(&message) {
                        *settings = Some(next);
                    }
                    self.return_value = 0;
                }
            }
            "game" => {
                count(&args, 0, 0)?;
                self.pc = self.label("*start")?;
            }
            "nsadir" => {
                count(&args, 1, 1)?;
                self.nsa_directory = self.string_expr(args[0])?;
            }
            "nsa" | "ns2" | "ns3" => {
                count(&args, 0, 0)?;
                self.archive_enabled = true;
                self.active_nsa_directory.clone_from(&self.nsa_directory);
                self.sar_paths.clear();
            }
            "arc" => {
                count(&args, 1, 1)?;
                let argument = self.string_expr(args[0])?;
                let path = argument.split('|').next().unwrap_or_default();
                if !self.archive_enabled
                    && !path.is_empty()
                    && !self
                        .sar_paths
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case(path))
                {
                    self.sar_paths.push(path.to_owned());
                }
            }
            "caption" => {
                count(&args, 1, 1)?;
                self.title = Some(self.string_expr(args[0])?);
            }
            "getversion" => {
                count(&args, 1, 1)?;
                let destination = self.number_target(args[0])?;
                self.write_number(destination, SCRIPT_COMPATIBILITY_VERSION);
            }
            "versionstr" => {
                count(&args, 2, 2)?;
                let first = self.string_expr(args[0])?;
                let second = self.string_expr(args[1])?;
                self.version_text = Some(format!("{first}\n{second}"));
            }
            "effect" => {
                count(&args, 2, 4)?;
                let tag = self.sprite_slot(args[0])?;
                if !(2..=255).contains(&tag) {
                    return Err("effect tag out of range".into());
                }
                let effect = self.effect_parameters(&args[1..])?;
                self.effects.insert(tag, effect);
            }
            "resetmenu" => {
                count(&args, 0, 0)?;
                self.menu_bar = Some(Vec::new());
            }
            "insertmenu" => {
                count(&args, 2, 3)?;
                self.insert_menu_bar_entry(&args)?;
            }
            "killmenu" => {
                count(&args, 1, 1)?;
                let index = self.number_expr(args[0])?;
                if let Ok(index) = usize::try_from(index)
                    && let Some(menu) = self.menu_bar.as_mut()
                    && index < menu.len()
                {
                    menu.remove(index);
                }
            }
            "menusetwindow" => {
                count(&args, 6, 7)?;
                self.set_menu_window_style(&args)?;
            }
            "selectcolor" => {
                count(&args, 2, 2)?;
                self.scene.choice_colors =
                    Some([self.color_expr(args[0])?, self.color_expr(args[1])?]);
            }
            "selectvoice" => {
                count(&args, 3, 3)?;
                self.choice_sounds = [
                    self.string_expr(args[0])?,
                    self.string_expr(args[1])?,
                    self.string_expr(args[2])?,
                ];
            }
            "menuselectcolor" => {
                count(&args, 3, 3)?;
                self.set_menu_select_colors(&args)?;
            }
            "menuselectvoice" => {
                count(&args, 7, 7)?;
                self.set_menu_sounds(&args)?;
            }
            "rmenu" => {
                if args.is_empty() || !args.len().is_multiple_of(2) {
                    return Err("rmenu expects caption/action pairs".into());
                }
                self.right_menu = args
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|[caption, action]| {
                        Ok(MenuItem {
                            caption: self.string_expr(caption)?,
                            action: SystemRequest::from_action(action)?,
                        })
                    })
                    .collect::<Exec<_>>()?;
            }
            "rmode" => {
                count(&args, 1, 1)?;
                self.right_menu_enabled = self.number_expr(args[0])? == 1;
            }
            "roff" => {
                count(&args, 0, 0)?;
                self.right_menu_enabled = false;
            }
            "csvopen" => {
                self.csv_open(&args)?;
            }
            "csvread" => {
                self.csv_read(&args)?;
            }
            "csvwrite" => {
                self.csv_write(&args)?;
            }
            "csveof" => {
                self.csv_eof(&args)?;
            }
            "csvclose" => {
                self.csv_close(&args)?;
            }
            "isdown" => {
                count(&args, 1, 1)?;
                let destination = self.number_target(args[0])?;
                self.write_number(destination, i32::from(self.last_button_down));
            }
            "checkkey" => {
                count(&args, 2, 2)?;
                let destination = self.number_target(args[0])?;
                let name = self.string_expr(args[1])?;
                if let Some(event) = &self.last_button_event {
                    self.write_number(destination, i32::from(event == &name));
                } else {
                    self.pause = Some(Pause::CheckKey { destination, name });
                }
            }
            "fileexist" => {
                count(&args, 2, 2)?;
                self.pause = Some(Pause::FileExists {
                    destination: self.number_target(args[0])?,
                    path: self.string_expr(args[1])?,
                });
            }
            "yesnobox" | "okcancelbox" => {
                count(&args, 3, 3)?;
                self.pause = Some(Pause::Confirm {
                    destination: self.number_target(args[0])?,
                    text: self.string_expr(args[1])?,
                    title: self.string_expr(args[2])?,
                    yes_no: name == "yesnobox",
                });
            }
            "mesbox" => {
                count(&args, 2, 2)?;
                self.pause = Some(Pause::Message {
                    text: self.string_expr(args[0])?,
                    title: self.string_expr(args[1])?,
                });
            }
            "defaultfont" => {
                count(&args, 1, 1)?;
                self.scene.dialogue_font =
                    Some(self.string_expr(args[0])?).filter(|name| !name.is_empty());
            }
            "spfont" => {
                self.set_sprite_font(&args)?;
            }
            "shadedistance" => {
                count(&args, 2, 2)?;
                self.scene.text_shadow_offset =
                    [self.number_expr(args[0])?, self.number_expr(args[1])?];
            }
            "globalon" => {
                count(&args, 0, 0)?;
                self.globals_enabled = true;
            }
            "loadgosub" => {
                count(&args, 1, 1)?;
                self.load_hook = Some(self.label(args[0])?);
            }
            "textgosub" | "pretextgosub" => {
                count(&args, 1, 1)?;
                let target = self.label(args[0])?;
                if name == "pretextgosub" {
                    self.pretext_hook = Some(target);
                } else {
                    self.text_hook = Some(target);
                }
            }
            "gettag" => {
                count(&args, 1, usize::MAX)?;
                let depth = self
                    .pretext_depth
                    .ok_or("gettag requires a pretextgosub callback")?;
                let program = self.program.clone();
                let Some(Op::Text { text, .. }) =
                    Self::pretext_line(&program, self.calls[depth - 1])
                else {
                    return Err("invalid dialogue continuation".into());
                };
                let tag = dialogue_tag_prefix(text, self.dialogue_log.wide_tags)
                    .map_or("", |(tag, _)| tag);
                self.assign_fields(&args, tag.split('/'), |vm, piece| {
                    NumberParser::parse_atom(vm, piece.trim_start())
                        .unwrap_or_else(|_| decimal_prefix(piece))
                })?;
            }
            "pagetag" | "zenkakko" => {
                count(&args, 0, 0)?;
                if name == "pagetag" {
                    self.dialogue_log.pagetag = true;
                } else {
                    self.dialogue_log.wide_tags = true;
                }
            }
            "ispage" => {
                count(&args, 1, 1)?;
                let destination = self.number_target(args[0])?;
                self.write_number(destination, i32::from(self.text_hook_is_page()));
            }
            "texec" | "texec2" => {
                count(&args, 0, 0)?;
                let next_page = self.text_hook_is_page();
                if next_page {
                    if name == "texec2" {
                        self.dialogue_page_break_pending = true;
                    } else {
                        self.advance_page();
                    }
                }
                self.saving_allowed = true;
                if !self.manual_save_points && (next_page || self.text_waits.is_empty()) {
                    self.save_checkpoint = None;
                }
            }
            "clickstr" => {
                count(&args, 2, 2)?;
                self.click_text =
                    ClickText::new(&self.string_expr(args[0])?, self.number_expr(args[1])?);
            }
            "linepage" | "linepage2" => {
                self.linepage2 = name == "linepage2";
                if self.linepage2 {
                    count(&args, 1, 1)?;
                    self.click_text
                        .set_page_threshold(self.number_expr(args[0])?);
                } else {
                    count(&args, 0, 0)?;
                }
                self.linepage = true;
            }
            "savenumber" => {
                count(&args, 1, 1)?;
                let slots = self.number_expr(args[0])?;
                if !(0..=20).contains(&slots) {
                    return Err("savenumber expects 0 to 20 slots".into());
                }
                self.save_menu.slots = slots as u8;
            }
            "savename" => {
                count(&args, 3, 3)?;
                self.save_menu.names = Some([
                    self.string_expr(args[0])?,
                    self.string_expr(args[1])?,
                    self.string_expr(args[2])?,
                ]);
            }
            "savegame" | "savegame2" | "loadgame" => {
                let parameters = if name == "savegame2" { 2 } else { 1 };
                count(&args, parameters, parameters)?;
                let slot = u16::try_from(self.number_expr(args[0])?)
                    .ok()
                    .filter(|&slot| slot != 0)
                    .ok_or("save slot number is out of range")?;
                self.pause = Some(Pause::SaveSlot {
                    slot,
                    write: name != "loadgame",
                    caption: args.get(1).map(|arg| self.string_expr(arg)).transpose()?,
                });
            }
            "date" | "time" => {
                count(&args, 3, 3)?;
                self.pause = Some(Pause::LocalClock {
                    date: name == "date",
                    fields: [
                        self.number_target(args[0])?,
                        self.number_target(args[1])?,
                        self.number_target(args[2])?,
                    ],
                });
            }
            "savetime" => {
                count(&args, 5, 5)?;
                let fields = [
                    self.number_target(args[1])?,
                    self.number_target(args[2])?,
                    self.number_target(args[3])?,
                    self.number_target(args[4])?,
                ];
                match u16::try_from(self.number_expr(args[0])?) {
                    Ok(slot) if slot != 0 => {
                        self.pause = Some(Pause::SaveSlotTime { slot, fields })
                    }
                    _ => self.write_number(fields[0], 0),
                }
            }
            "getsavestr" => {
                count(&args, 2, 2)?;
                let destination = self.slot(args[0], '$')?;
                match u16::try_from(self.number_expr(args[1])?) {
                    Ok(slot) if slot != 0 => {
                        self.pause = Some(Pause::SaveSlotCaption { slot, destination })
                    }
                    _ => {
                        self.strings.remove(&destination);
                    }
                }
            }
            "savefileexist" => {
                count(&args, 2, 2)?;
                let destination = self.number_target(args[0])?;
                match u16::try_from(self.number_expr(args[1])?) {
                    Ok(slot) if slot != 0 => {
                        self.pause = Some(Pause::SaveSlotExists { slot, destination })
                    }
                    _ => self.write_number(destination, 0),
                }
            }
            "autosaveoff" => {
                count(&args, 0, 0)?;
                self.manual_save_points = true;
            }
            "savepoint" => {
                count(&args, 0, 0)?;
                self.capture_save_checkpoint(now_ms, self.pc)
                    .map_err(|error| error.to_string())?;
            }
            "saveon" | "saveoff" => {
                count(&args, 0, 0)?;
                if !self.manual_save_points {
                    if name == "saveon" {
                        self.save_checkpoint = None;
                        self.saving_allowed = true;
                    } else if self.saving_allowed {
                        self.capture_save_checkpoint(now_ms, self.pc)
                            .map_err(|error| error.to_string())?;
                        self.saving_allowed = false;
                    }
                }
            }
            "maxkaisoupage" => {
                count(&args, 1, 1)?;
                let limit = usize::try_from(self.number_expr(args[0])?)
                    .map_err(|_| "maxkaisoupage requires a nonnegative page count")?;
                self.dialogue_log.set_limit(limit);
            }
            "lookbackcolor" => {
                count(&args, 1, 1)?;
                self.lookback_color = Some(self.color_expr(args[0])?);
            }
            "lookbackflush" => {
                count(&args, 0, 0)?;
                self.dialogue_log.clear();
                self.clear_text();
                self.lookback_flush_pending = true;
            }
            "systemcall" => {
                count(&args, 1, 1)?;
                self.pause = Some(Pause::System(SystemRequest::from_action(args[0])?));
            }
            "end" => {
                count(&args, 0, 0)?;
                self.pause = Some(Pause::End);
            }
            "defsub" => {
                count(&args, 1, 1)?;
                let name = args[0].strip_prefix('*').unwrap_or(args[0]);
                if !valid_alias(name) || name.starts_with('_') {
                    return Err(format!("invalid subroutine name {name:?}"));
                }
                self.subroutines.insert(name.to_ascii_lowercase());
            }
            "getparam" | "getparam2" => {
                self.get_parameters(&args, name == "getparam2")?;
            }
            "reset" => {
                count(&args, 0, 0)?;
                self.reset()?;
            }
            "labelexist" => {
                count(&args, 2, 2)?;
                let destination = self.number_target(args[0])?;
                let name = self.label_name(args[1])?;
                self.write_number(destination, i32::from(self.program.labels.contains_key(&name)));
            }
            "goto" => {
                count(&args, 1, 1)?;
                self.pc = self.label(args[0])?;
            }
            "gosub" => {
                let (label, args) = args.split_first().ok_or("gosub expects a label")?;
                self.call_subroutine(self.label(label)?, args);
            }
            "tablegoto" | "tablegosub" => {
                count(&args, 1, usize::MAX)?;
                let operands = &args[1..];
                if let Ok(index) = usize::try_from(self.number_expr(args[0])?)
                    && let Some(target) = operands.get(index)
                {
                    let target = self.label(target)?;
                    if name == "tablegosub" {
                        self.call_subroutine(target, &operands[index + 1..]);
                    } else {
                        self.pc = target;
                    }
                }
            }
            "jumpf" => {
                count(&args, 0, 0)?;
                let ops = &self.program.ops;
                self.pc = ops[self.pc..]
                    .iter()
                    .position(|located| matches!(located.op, Op::JumpMarker))
                    .map_or(ops.len(), |offset| self.pc + offset + 1);
            }
            "jumpb" => {
                count(&args, 0, 0)?;
                self.pc = self.last_jump_marker.ok_or("no visited jump marker")? + 1;
            }
            "skip" => {
                count(&args, 1, 1)?;
                let offset = self.number_expr(args[0])?;
                let offset = if offset == 0 { 1 } else { offset };
                let target_line = line
                    .checked_add_signed(offset as isize)
                    .filter(|&target| (1..=self.program.source_line_count + 1).contains(&target))
                    .ok_or("skip target is outside the script")?;
                self.pc = self.program.ops.partition_point(|op| op.line < target_line);
            }
            "return" => {
                count(&args, 0, 1)?;
                if self.current_loop().is_some() {
                    return Err("return inside an unfinished for loop".into());
                }
                let saved = self.calls.last().copied().ok_or("return without gosub")?;
                let target = if let Some(argument) = args.first() {
                    let label = self.string_expr(argument)?;
                    if label.starts_with('*') {
                        let name = normalize_label(&label)?;
                        Some(self.label_index(&name)?)
                    } else {
                        None
                    }
                } else {
                    None
                };
                let depth = self.calls.len();
                self.calls.pop();
                self.call_arguments.remove(&depth);
                self.text_waits.remove(&depth);
                if target.is_some()
                    && self
                        .deferred_click_text
                        .get(&(depth - 1))
                        .is_some_and(|deferred| deferred.address == saved)
                {
                    self.deferred_click_text.remove(&(depth - 1));
                }
                self.pc = target.unwrap_or(saved);
                self.finish_load_return(depth, target.is_none(), now_ms)?;
                let leaving_pretext = self.pretext_depth == Some(depth);
                if leaving_pretext {
                    self.pretext_depth = None;
                }
                if leaving_pretext && target.is_none() {
                    let program = self.program.clone();
                    let Some(Op::Text {
                        text,
                        wait,
                        literal,
                        ..
                    }) = Self::pretext_line(&program, saved)
                    else {
                        return Err("invalid dialogue continuation".into());
                    };
                    let text = dialogue_tag_prefix(text, self.dialogue_log.wide_tags)
                        .map_or(text.as_str(), |(_, tail)| tail);
                    if self.set_text_window_visible(true, now_ms) {
                        self.pc = saved - 1;
                        self.deferred_click_text.insert(
                            self.calls.len(),
                            DeferredClickText::after_pretext(self.pc, text, *literal),
                        );
                    } else {
                        self.show_text(text, *wait, *literal, None, now_ms)?;
                    }
                }
            }
            "next" => {
                count(&args, 0, 0)?;
                let frame = self.current_loop().ok_or("next without for")?;
                let value = self.number(frame.slot).wrapping_add(frame.step);
                self.write_number(NumberTarget::Scalar(frame.slot), value);
                if frame.is_past_end(self.number(frame.slot)) {
                    self.loops.pop();
                } else {
                    self.pc = frame.body;
                }
            }
            "break" => {
                count(&args, 0, 1)?;
                self.current_loop().ok_or("break without for")?;
                match args.first() {
                    Some(label) => self.pc = self.label(label)?,
                    None => self.skip_loop_body()?,
                }
                self.loops.pop();
            }
            "intlimit" => {
                count(&args, 3, 3)?;
                let slot = self.sprite_slot(args[0])?;
                let min = self.number_expr(args[1])?;
                let max = self.number_expr(args[2])?;
                if min > max {
                    return Err("intlimit minimum exceeds maximum".into());
                }
                self.numeric_limits.insert(slot, [min, max]);
            }
            "numalias" | "stralias" => {
                count(&args, 2, 2)?;
                let alias = args[0];
                if !valid_alias(alias) {
                    return Err(format!("invalid alias {alias:?}"));
                }
                let alias = alias.to_ascii_lowercase();
                if name == "numalias" {
                    let value = self.number_expr(args[1])?;
                    self.number_aliases.insert(alias, value);
                } else {
                    let value = self.string_expr(args[1])?;
                    self.string_aliases.insert(alias, value);
                }
            }
            "rnd" | "rnd2" => {
                let arguments = if name == "rnd" { 2 } else { 3 };
                count(&args, arguments, arguments)?;
                let destination = self.number_target(args[0])?;
                let (lower, upper) = if name == "rnd" {
                    let count = self.number_expr(args[1])?;
                    if count < 0 {
                        return Err("rnd expects a nonnegative count".into());
                    }
                    (0, (count - 1).max(0))
                } else {
                    (self.number_expr(args[1])?, self.number_expr(args[2])?)
                };
                if lower > upper {
                    return Err("rnd2 bounds are reversed".into());
                }
                let result = self.random_inclusive(lower, upper);
                self.write_number(destination, result);
            }
            "dim" => {
                count(&args, 1, 1)?;
                self.declare_array(args[0])?;
            }
            "mov" | "movl" | "mov3" | "mov4" | "mov5" | "mov6" | "mov7" | "mov8" | "mov9"
            | "mov10" => {
                let limit = match name {
                    "mov" => 1,
                    "movl" => usize::MAX - 1,
                    others => others[3..].parse().expect("valid mov count"),
                };
                count(&args, 2, limit + 1)?;
                if args[0].starts_with('$') {
                    count(&args, 2, 2)?;
                    let slot = self.slot(args[0], '$')?;
                    let value = self.string_expr(args[1])?;
                    self.strings.insert(slot, value);
                } else {
                    let first = self.number_target(args[0])?;
                    self.target_offset(first, args.len() - 2)?;
                    for (offset, argument) in args[1..].iter().enumerate() {
                        let target = self.target_offset(first, offset)?;
                        let value = self.number_expr(argument)?;
                        self.write_number(target, value);
                    }
                }
            }
            "itoa" | "itoa2" => {
                count(&args, 2, 2)?;
                let slot = self.slot(args[0], '$')?;
                let value = self.number_expr(args[1])?;
                let text = if name == "itoa2" {
                    format_script_number(value, self.program.encoding)
                } else {
                    value.to_string()
                };
                self.strings.insert(slot, text);
            }
            "atoi" | "len" => {
                count(&args, 2, 2)?;
                let destination = self.number_target(args[0])?;
                let text = self.string_expr(args[1])?;
                let value = if name == "atoi" {
                    decimal_prefix(&text)
                } else {
                    i32::try_from(script_bytes(&text, self.program.encoding)?.len())
                        .unwrap_or(i32::MAX)
                };
                self.write_number(destination, value);
            }
            "cmp" => {
                count(&args, 3, 3)?;
                let destination = self.number_target(args[0])?;
                let left = self.string_expr(args[1])?;
                let right = self.string_expr(args[2])?;
                let encoding = self.program.encoding;
                let value =
                    match script_bytes(&left, encoding)?.cmp(&script_bytes(&right, encoding)?) {
                        std::cmp::Ordering::Less => -1,
                        std::cmp::Ordering::Equal => 0,
                        std::cmp::Ordering::Greater => 1,
                    };
                self.write_number(destination, value);
            }
            "mid" => {
                count(&args, 4, 4)?;
                let destination = self.slot(args[0], '$')?;
                let text = self.string_expr(args[1])?;
                let start = usize::try_from(self.number_expr(args[2])?).unwrap_or(usize::MAX);
                let length = usize::try_from(self.number_expr(args[3])?).unwrap_or(usize::MAX);
                let bytes = script_bytes(&text, self.program.encoding)?;
                let end = start.saturating_add(length).min(bytes.len());
                let part = bytes.get(start..end).unwrap_or_default();
                let part = match self.program.encoding {
                    ScriptEncoding::ShiftJis => {
                        encoding_rs::SHIFT_JIS.decode_without_bom_handling(part).0
                    }
                    ScriptEncoding::Utf8 => String::from_utf8_lossy(part),
                    ScriptEncoding::Latin1 => crate::script::decode_latin1(part),
                };
                self.strings.insert(destination, part.into_owned());
            }
            "split" | "splitstring" => {
                count(&args, 3, usize::MAX)?;
                let text = self.string_expr(args[0])?;
                let separator = self.string_expr(args[1])?.chars().next();
                self.assign_fields(
                    &args[2..],
                    text.split(|character| Some(character) == separator),
                    |_, piece| decimal_prefix(piece),
                )?;
            }
            "sin" | "cos" | "tan" => {
                count(&args, 2, 2)?;
                let destination = self.number_target(args[0])?;
                let degrees = f64::from(self.number_expr(args[1])?);
                let radians = std::f64::consts::PI * degrees / 180.0;
                let value = match name {
                    "sin" => radians.sin(),
                    "cos" => radians.cos(),
                    _ => radians.tan(),
                };
                self.write_number(destination, (value * 1000.0) as i32);
            }
            "add" | "sub" | "mul" | "div" | "mod" | "inc" | "dec" => {
                self.arithmetic(name, &args)?
            }
            "defaultspeed" => {
                count(&args, 3, 3)?;
                for (index, argument) in args.iter().enumerate() {
                    self.default_text_speeds[index] = self.number_expr(argument)?.max(0) as u32;
                }
            }
            "textcolor" => {
                count(&args, 1, 1)?;
                let value = if args[0].starts_with('#') {
                    Cow::Borrowed(args[0])
                } else {
                    Cow::Owned(self.string_expr(args[0])?)
                };
                let Some((color, "")) = dialogue_color_prefix(&value) else {
                    return Err("textcolor expects a #RRGGBB color".into());
                };
                self.scene.set_dialogue_color(color);
            }
            "textspeed" => {
                count(&args, 1, 1)?;
                self.text_delay_ms = Some(self.number_expr(args[0])?);
            }
            "textspeeddefault" => {
                count(&args, 0, 0)?;
                self.text_delay_ms = Some(-1);
            }
            "isskip" => {
                count(&args, 1, 1)?;
                let destination = self.number_target(args[0])?;
                let mode = if self.auto_mode {
                    2
                } else {
                    i32::from(self.fast_forwarding)
                };
                self.write_number(destination, mode);
            }
            "kidokuskip" => {
                count(&args, 0, 0)?;
                self.read_tracking = true;
            }
            "kidokumode" => {
                count(&args, 1, 1)?;
                self.skip_read_only = self.number_expr(args[0])? == 1;
            }
            "automode" | "mode_ext" => {
                count(&args, 0, 0)?;
                self.auto_mode_menu = true;
            }
            "isfull" => {
                count(&args, 1, 1)?;
                let destination = self.number_target(args[0])?;
                self.write_number(destination, i32::from(self.fullscreen));
            }
            "menu_full" | "menu_window" => {
                count(&args, 0, 0)?;
                self.pause = Some(Pause::System(SystemRequest::Fullscreen(
                    name == "menu_full",
                )));
            }
            "automode_time" => {
                count(&args, 1, 1)?;
                self.auto_mode_time = self.number_expr(args[0])?;
            }
            "menu_automode" => {
                count(&args, 0, 0)?;
                self.set_auto_mode(true, now_ms);
                self.stop_skip_pending = true;
                self.fast_forwarding = false;
            }
            "autoclick" => {
                count(&args, 1, 1)?;
                self.autoclick_ms = u32::try_from(self.number_expr(args[0])?)
                    .ok()
                    .filter(|&delay| delay > 0);
            }
            "clickvoice" => {
                count(&args, 2, 2)?;
                self.click_sounds = [self.string_expr(args[0])?, self.string_expr(args[1])?];
            }
            "trap" | "lr_trap" | "r_trap" => {
                self.configure_click_trap(name, &args)?;
            }
            "lrclick" => {
                count(&args, 0, 0)?;
                self.stop_skip_pending = true;
                self.fast_forwarding = false;
                self.pause = Some(Pause::LeftOrRightClick);
            }
            "getret" => {
                count(&args, 1, 1)?;
                if args[0].starts_with('$') {
                    let destination = self.slot(args[0], '$')?;
                    self.strings.remove(&destination);
                } else {
                    let destination = self.number_target(args[0])?;
                    self.write_number(destination, self.return_value);
                }
            }
            "click" => {
                count(&args, 0, 0)?;
                if self.fast_forwarding {
                    self.stop_skip_pending = true;
                    self.fast_forwarding = false;
                }
                self.pause = Some(Pause::Advance {
                    clear_page: false,
                    dialogue: false,
                    deadline_ms: None,
                });
            }
            "gettext" => {
                count(&args, 1, 1)?;
                let destination = self.slot(args[0], '$')?;
                let text = self.scene.visible_text().replace('\n', "");
                self.strings.insert(destination, text);
            }
            "checkpage" => {
                count(&args, 2, 2)?;
                let destination = self.number_target(args[0])?;
                let previous = self.number_expr(args[1])?.max(0) as usize;
                self.write_number(destination, i32::from(self.dialogue_log.has_page(previous)));
            }
            "getlog" | "getlogtext" | "gettaglog" => {
                count(&args, 2, 2)?;
                let destination = self.slot(args[0], '$')?;
                let previous = self.number_expr(args[1])?.max(0) as usize;
                let text = match name {
                    "gettaglog" => self.dialogue_log.tag(previous),
                    _ if previous == 0 => self.scene.visible_text(),
                    _ => self.dialogue_log.text(previous),
                };
                let text = if name == "getlogtext" {
                    text.replace('\n', "")
                } else {
                    text.to_owned()
                };
                self.strings.insert(destination, text);
            }
            "puttext" => {
                count(&args, 1, 1)?;
                let text = if let Some(text) = args[0].strip_prefix('`') {
                    text.to_owned()
                } else {
                    self.string_expr(args[0])?
                };
                let text = DeferredClickText::puttext(self.pc - 1, text);
                self.show_text("", TextWait::Continue, true, Some(text), now_ms)?;
            }
            "br" | "textclear" => {
                count(&args, 0, 0)?;
                if name == "br" {
                    self.scene.text.push('\n');
                    self.dialogue_continued = false;
                } else {
                    self.advance_page();
                }
            }
            "select" | "selgosub" | "selnum" => {
                let mut options = Vec::new();
                let mut targets = Vec::new();
                let mode = if name == "selnum" {
                    let (destination, captions) = args
                        .split_first()
                        .ok_or("selnum expects a destination variable")?;
                    let slot = self.number_target(destination)?;
                    for (index, caption) in captions.iter().enumerate() {
                        let caption = self.string_expr(caption)?;
                        if !caption.is_empty() {
                            options.push(caption);
                            targets.push(index);
                        }
                    }
                    ChoiceMode::Number(slot)
                } else {
                    if args.is_empty() || !args.len().is_multiple_of(2) {
                        return Err(format!("{name} expects text and label pairs"));
                    }
                    for [caption, label] in args.as_chunks::<2>().0 {
                        let caption = self.string_expr(caption)?;
                        if !caption.is_empty() {
                            options.push(caption);
                            targets.push(self.label(label)?);
                        }
                    }
                    if name == "selgosub" {
                        ChoiceMode::Call
                    } else {
                        ChoiceMode::Jump
                    }
                };
                if options.is_empty() {
                    return Err(format!("{name} has no visible choices"));
                }
                self.set_auto_mode(false, now_ms);
                if self.fast_forwarding {
                    self.stop_skip_pending = true;
                    self.fast_forwarding = false;
                }
                let display_options = self.present_options(&options);
                self.choice_hover = Some(0);
                self.play_choice_sound(ChoiceSound::Open);
                self.pause = Some(Pause::Choice {
                    options,
                    display_options,
                    targets,
                    mode,
                });
            }
            "csel" => {
                self.begin_custom_choice(&args, now_ms)?;
            }
            "nextcsel" => {
                count(&args, 1, 1)?;
                let destination = self.number_target(args[0])?;
                let next = self.calls.last().and_then(|&address| {
                    let line_break = self
                        .deferred_click_text
                        .get(&(self.calls.len() - 1))
                        .is_some_and(|text| text.address == address && text.line_break);
                    self.program.ops[address + usize::from(line_break)..]
                        .iter()
                        .find(|located| {
                            // The parser emits an empty text operation for the newline after `@`.
                            match &located.op {
                                Op::Label(_) | Op::JumpMarker => false,
                                Op::Text {
                                    text,
                                    wait: TextWait::None,
                                    ..
                                } if text.is_empty() => false,
                                _ => true,
                            }
                        })
                });
                let is_choice = matches!(next, Some(located) if matches!(&located.op, Op::Command { name, .. } if name == "csel"));
                self.write_number(destination, i32::from(is_choice));
            }
            "getcselnum" => {
                count(&args, 1, 1)?;
                let slot = self.number_target(args[0])?;
                self.write_number(slot, self.custom_choices.len() as i32);
            }
            "getcselstr" => {
                count(&args, 2, 2)?;
                let slot = self.slot(args[0], '$')?;
                let caption = self
                    .custom_choice(args[1])?
                    .map(|choice| choice.caption.clone())
                    .unwrap_or_default();
                self.strings.insert(slot, caption);
            }
            "cselbtn" => {
                count(&args, 4, 4)?;
                self.add_choice_button(&args)?;
            }
            "cselgoto" => {
                count(&args, 1, 1)?;
                self.pc = self
                    .custom_choice(args[0])?
                    .ok_or("custom choice index out of range")?
                    .target;
                self.custom_choices.clear();
                self.choice_buttons.clear();
                self.scene.choice_buttons.clear();
                self.advance_page();
            }
            "movemousecursor" => {
                count(&args, 2, 2)?;
                let (width, height) = self.program.screen_size();
                self.pause = Some(Pause::MovePointer([
                    self.number_expr(args[0])?.clamp(0, width as i32 - 1),
                    self.number_expr(args[1])?.clamp(0, height as i32 - 1),
                ]));
            }
            "getscreenshot" => {
                count(&args, 2, 2)?;
                self.pause = Some(Pause::CaptureScreenshot {
                    width: screenshot_dimension(self.number_expr(args[0])?)?,
                    height: screenshot_dimension(self.number_expr(args[1])?)?,
                });
            }
            "savescreenshot" | "savescreenshot2" => {
                count(&args, 1, 1)?;
                self.pause = Some(Pause::SaveScreenshot(self.string_expr(args[0])?));
            }
            "deletescreenshot" => {
                count(&args, 0, 0)?;
                self.pause = Some(Pause::DeleteScreenshot);
            }
            "getmousepos" => {
                count(&args, 2, 2)?;
                let x_out = self.number_target(args[0])?;
                let y_out = self.number_target(args[1])?;
                let [x, y] = self.pointer_position;
                self.write_number(x_out, x);
                self.write_number(y_out, y);
            }
            "getcursorpos" | "getcursorpos2" | "getnextline" => {
                count(&args, 2, 2)?;
                let [x, y] = match name {
                    "getcursorpos2" => self.scene.last_dialogue_origin(),
                    "getnextline" => self.scene.next_dialogue_line(),
                    _ => self.text_cursor_position(),
                };
                let column = self.number_target(args[0])?;
                let row = self.number_target(args[1])?;
                self.write_number(column, x);
                self.write_number(row, y);
            }
            "blt" => {
                count(&args, 8, 8)?;
                let rect = |offset| -> Exec<[i32; 4]> {
                    Ok([
                        self.number_expr(args[offset])?,
                        self.number_expr(args[offset + 1])?,
                        self.number_expr(args[offset + 2])?,
                        self.number_expr(args[offset + 3])?,
                    ])
                };
                let destination = rect(0)?;
                let source = rect(4)?;
                if let Some(image) = &self.scene.button_atlas
                    && !destination[2..].contains(&0)
                    && !source[2..].contains(&0)
                {
                    self.scene.screen_blits.push(ScreenBlit {
                        image: image.clone(),
                        destination,
                        source,
                    });
                }
            }
            "ofscopy" | "ofscpy" => {
                count(&args, 0, 0)?;
                // The host keeps the presented frame as the source of the next effect.
            }
            "btndef" | "bclear" => {
                let expected = usize::from(name == "btndef");
                count(&args, expected, expected)?;
                if name == "btndef" && !args[0].eq_ignore_ascii_case("clear") {
                    let path = self.string_expr(args[0])?;
                    self.queue_image_read(&path);
                    self.scene.button_atlas = (!path.is_empty()).then_some(path);
                }
                self.buttons.clear();
                self.sprite_buttons.clear();
                self.choice_buttons.clear();
                self.button_controls.clear();
                self.button_poses.clear();
                self.button_default_controls = None;
                self.hovered_button = None;
                self.pressed_button = None;
                self.scene.transparent_button_hits = false;
                self.button_timeout_ms = None;
                self.button_timeout_waits_for_voice = false;
                self.button_hover_range = None;
                self.button_on_press = false;
                self.button_keys = ButtonKeys::default();
                self.scene.buttons.clear();
                self.scene.sprite_buttons.clear();
                self.scene.choice_buttons.clear();
                self.scene.selected_button = None;
                self.scene.text_buttons.skip_next_wait(false);
            }
            "btn" => {
                count(&args, 7, 7)?;
                let id = self.number_expr(args[0])?;
                let rect = [
                    self.number_expr(args[1])?,
                    self.number_expr(args[2])?,
                    self.number_expr(args[3])?,
                    self.number_expr(args[4])?,
                ];
                let source = [self.number_expr(args[5])?, self.number_expr(args[6])?];
                if id <= 0 || rect[2] <= 0 || rect[3] <= 0 || source.iter().any(|&x| x < 0) {
                    return Err("invalid button ID or geometry".into());
                }
                self.buttons.push(Button { id, rect, source });
            }
            "spbtn" | "existspbtn" | "cellcheckspbtn" | "exbtn" | "cellcheckexbtn" => {
                let required = if name.ends_with("exbtn") { 3 } else { 2 };
                count(&args, required, required)?;
                let sprite_slot = self.number_expr(args[0])?;
                let id = self.number_expr(args[1])?;
                let Ok(sprite_slot) = u16::try_from(sprite_slot) else {
                    return Ok(());
                };
                if id > 0
                    && let Some(sprite) = self.staged_sprites.get(&sprite_slot)
                    && (sprite.cell_count()? > 1 || !name.starts_with("cellcheck"))
                {
                    if let Some(control) = args.get(2) {
                        self.button_controls
                            .insert(id, SpriteControl::parse(&self.string_expr(control)?)?);
                    }
                    self.sprite_buttons.push(SpriteButton {
                        id,
                        sprite_slot,
                        hit_origin: Some([sprite.x, sprite.y]),
                    });
                }
            }
            "bsp" => {
                count(&args, 1, 4)?;
                let id = self.number_expr(args[0])?;
                let Ok(sprite_slot) = u16::try_from(id) else {
                    return Ok(());
                };
                if let Some(sprite) = self.staged_sprites.get(&sprite_slot) {
                    let mut poses = [None, None, None];
                    for (pose, arg) in poses.iter_mut().zip(args.iter().skip(1)) {
                        *pose = Some(SpriteControl::parse(&self.string_expr(arg)?)?);
                    }
                    self.button_poses.insert(id, poses);
                    self.sprite_buttons.push(SpriteButton {
                        id,
                        sprite_slot,
                        hit_origin: Some([sprite.x, sprite.y]),
                    });
                }
            }
            "transbtn" | "btrans" => {
                count(&args, 0, 0)?;
                self.scene.transparent_button_hits = true;
            }
            "bdef" => {
                count(&args, 1, 1)?;
                self.button_default_controls =
                    Some(SpriteControl::parse(&self.string_expr(args[0])?)?);
            }
            "exbtn_d" => {
                count(&args, 1, 1)?;
                self.button_controls
                    .insert(0, SpriteControl::parse(&self.string_expr(args[0])?)?);
            }
            "spstr" => {
                count(&args, 1, 1)?;
                let controls = SpriteControl::parse(&self.string_expr(args[0])?)?;
                self.apply_sprite_controls(controls, false);
            }
            "btndown" => {
                count(&args, 1, 1)?;
                self.button_on_press = self.number_expr(args[0])? == 1;
            }
            "bdown" => {
                count(&args, 0, 0)?;
                self.button_on_press = true;
            }
            "getenter" | "gettab" | "getfunction" | "getcursor" | "bcursor" | "getpageup"
            | "getpagedown" | "getpage" | "getmclick" | "getinsert" | "getzxc" => {
                count(&args, 0, 0)?;
                match name {
                    "getenter" => self.button_keys.enter = true,
                    "gettab" => self.button_keys.tab = true,
                    "getfunction" => self.button_keys.function = true,
                    "getpageup" => self.button_keys.page_up = true,
                    "getpagedown" => self.button_keys.page_down = true,
                    "getpage" => {
                        self.button_keys.page_up = true;
                        self.button_keys.page_down = true;
                    }
                    "getmclick" => self.button_keys.middle_click = true,
                    "getinsert" => self.button_keys.insert = true,
                    "getzxc" => self.button_keys.zxc = true,
                    _ => self.button_keys.cursor = true,
                }
            }
            "getmouseover" => {
                count(&args, 2, 2)?;
                self.button_hover_range =
                    Some([self.number_expr(args[0])?, self.number_expr(args[1])?]);
            }
            "useescspc" => {
                count(&args, 0, 0)?;
                self.button_escape_space_enabled = true;
            }
            "spclclk" => {
                count(&args, 0, 0)?;
                self.button_keys.space_click = true;
            }
            "usewheel" => {
                count(&args, 0, 0)?;
                self.button_wheel_enabled = true;
            }
            "btntime" | "btntime2" | "btime" => {
                count(&args, 1, if name == "btime" { 2 } else { 1 })?;
                self.button_timeout_ms = u32::try_from(self.number_expr(args[0])?).ok();
                self.button_timeout_waits_for_voice = name == "btntime2"
                    || args.get(1).map(|arg| self.number_expr(arg)).transpose()? == Some(1);
            }
            "btnnowindowerase" => {
                count(&args, 0, 0)?;
                self.keep_text_during_buttons = true;
            }
            "linkcolor" => {
                count(&args, 2, 2)?;
                self.text_button_colors(&args)?;
            }
            "textbtnstart" => {
                count(&args, 1, 1)?;
                self.text_button_start(self.number_expr(args[0])?);
            }
            "gettextbtnstr" | "gettextbtn" => {
                count(&args, 2, 2)?;
                let slot = self.slot(args[0], '$')?;
                let caption = self
                    .text_button_caption(self.number_expr(args[1])?)
                    .to_owned();
                self.strings.insert(slot, caption);
            }
            "textexbtn" => {
                count(&args, 2, 2)?;
                let id = self.number_expr(args[0])?;
                if id > 0 {
                    let controls = SpriteControl::parse(&self.string_expr(args[1])?)?;
                    self.button_controls.insert(id, controls);
                }
            }
            "textbtnoff" => {
                count(&args, 0, 0)?;
                self.scene.text_buttons.skip_next_wait(true);
            }
            "erasetextbtn" => {
                count(&args, 0, 0)?;
                self.scene.text_buttons.highlight(None);
            }
            "btnwait" | "btnwait2" | "selectbtnwait" | "textbtnwait" | "bexec" => {
                let (slot, event_slot) = if name == "bexec" {
                    count(&args, 1, 2)?;
                    (
                        args.get(1).map(|arg| self.number_target(arg)).transpose()?,
                        Some(self.slot(args[0], '$')?),
                    )
                } else {
                    count(&args, 1, 1)?;
                    (Some(self.number_target(args[0])?), None)
                };
                let ordinary_wait = matches!(name, "btnwait" | "btnwait2");
                if ordinary_wait && !self.keep_text_during_buttons {
                    self.scene.text_window_visible = false;
                }
                self.scene.sprite_buttons.clear();
                for &button in &self.sprite_buttons {
                    if let Some(sprite) = self.staged_sprites.get_mut(&button.sprite_slot) {
                        if !self.button_poses.contains_key(&button.id) {
                            sprite.visible = true;
                            sprite.cell = 0;
                        }
                        self.scene.sprite_buttons.push(button);
                    }
                }
                self.publish(self.effect(&["1"])?, now_ms);
                self.scene.buttons.clone_from(&self.buttons);
                self.scene.choice_buttons.clone_from(&self.choice_buttons);
                self.scene.selected_button = None;
                self.hovered_button = None;
                let text_buttons_visible =
                    self.scene.text_window_visible && !self.scene.dialogue_text_hidden;
                self.scene.text_buttons.begin_wait(text_buttons_visible);
                self.pressed_button = None;
                for id in self
                    .scene
                    .sprite_buttons
                    .iter()
                    .map(|button| button.id)
                    .collect::<Vec<_>>()
                {
                    if self.button_poses.contains_key(&id) {
                        self.apply_button_pose(id, ButtonPose::Off);
                    }
                }
                self.apply_button_default();
                if ordinary_wait && self.fast_forwarding {
                    self.stop_skip_pending = true;
                    self.fast_forwarding = false;
                }
                let text_wait = name == "textbtnwait";
                let automatic = (text_wait && self.button_timeout_ms.is_none())
                    .then(|| self.dialogue_deadline(now_ms))
                    .flatten();
                let wait_for_voice =
                    self.button_timeout_ms.is_some() && self.button_timeout_waits_for_voice;
                self.pause = Some(Pause::Button {
                    slot,
                    event_slot,
                    wait_for_voice,
                    voice_started: wait_for_voice && self.voice_playing,
                    preserve: name != "btnwait",
                    text_wait,
                    started_ms: i128::from(now_ms),
                    timeout_advances_text: automatic.is_some(),
                    deadline_ms: self
                        .button_timeout_ms
                        .map(|delay| now_ms.saturating_add(u64::from(delay)))
                        .or(automatic),
                });
                if self.page_click_skips_pause()
                    || ((text_wait || event_slot.is_some()) && self.fast_forwarding)
                {
                    self.resume(now_ms, Some(Input::AdvanceSilently));
                }
            }
            "setwindow2" => {
                count(&args, 1, 1)?;
                self.set_window_surface(args[0])?;
            }
            "setwindow" | "setwindow3" => {
                self.set_window(&args)?;
                if name == "setwindow" {
                    self.dialogue_log.clear();
                    self.lookback_flush_pending = true;
                }
            }
            "erasetextwindow" => {
                count(&args, 1, 1)?;
                self.keep_text_during_effects = self.number_expr(args[0])? == 0;
            }
            "underline" => {
                count(&args, 1, 1)?;
                self.standing_baseline = Some(self.number_expr(args[0])?);
            }
            "humanorder" => {
                count(&args, 2, 4)?;
                let order = self.string_expr(args[0])?;
                let effect = self.effect(&args[1..])?;
                let mut positions = order.chars();
                self.staged_standing_order = std::array::from_fn(|_| match positions.next() {
                    Some('l') => Some(StandingPosition::Left),
                    Some('c') => Some(StandingPosition::Center),
                    Some('r') => Some(StandingPosition::Right),
                    _ => None,
                });
                if !self.keep_text_during_effects {
                    self.scene.text_window_visible = false;
                }
                self.publish(effect, now_ms);
            }
            "humanz" => {
                count(&args, 1, 1)?;
                self.scene.standing_layer = self.sprite_slot(args[0])?;
            }
            "windowback" => {
                count(&args, 0, 0)?;
                self.scene.window_behind_sprites = true;
            }
            "skipoff" => {
                count(&args, 0, 0)?;
                self.stop_skip_pending = true;
                self.fast_forwarding = false;
            }
            "effectblank" => {
                count(&args, 1, 1)?;
                self.effect_blank_ms = u32::try_from(self.number_expr(args[0])?)
                    .map_err(|_| "negative effect blank duration")?;
            }
            "effectskip" => {
                count(&args, 1, 1)?;
                self.effect_skip_disabled = self.number_expr(args[0])? == 0;
            }
            "effectcut" => {
                count(&args, 0, 0)?;
                self.effect_cut = true;
            }
            "windoweffect" => {
                count(&args, 1, 3)?;
                self.scene.window_effect = self.effect(&args)?;
            }
            "windowchip" => {
                count(&args, 1, 1)?;
                let slot = self.number_expr(args[0])?;
                self.window_chip = if slot < 0 {
                    None
                } else {
                    Some(u16::try_from(slot).map_err(|_| "slot out of range")?)
                };
            }
            "texton" | "textoff" => {
                count(&args, 0, 0)?;
                let visible = name == "texton";
                self.set_window_chip_visible(visible);
                self.set_text_window_visible(visible, now_ms);
            }
            "textshow" | "texthide" => {
                count(&args, 0, 0)?;
                self.scene.dialogue_text_hidden = name == "texthide";
            }
            "rubyon" => {
                let mut style = RubyStyle::default();
                if !args.is_empty() {
                    count(&args, 2, 3)?;
                    style.size = [self.number_expr(args[0])?, self.number_expr(args[1])?];
                    if let Some(font) = args.get(2) {
                        style.font = Some(self.string_expr(font)?).filter(|name| !name.is_empty());
                    }
                }
                self.scene.ruby_style = Some(style);
            }
            "rubyoff" => {
                count(&args, 0, 0)?;
                self.scene.ruby_style = None;
            }
            "indent" => {
                count(&args, 1, 1)?;
                let cells = self.number_expr(args[0])?.max(0);
                self.scene
                    .line_break_rules
                    .indent(self.scene.text.len(), cells);
            }
            "kinsoku" => {
                count(&args, 1, 1)?;
                self.scene.line_break_rules.enabled = match args[0] {
                    "on" => true,
                    "off" => false,
                    _ => return Err("kinsoku expects on or off".into()),
                };
            }
            "setkinsoku" | "addkinsoku" => {
                count(&args, 2, 2)?;
                let rules = [self.string_expr(args[0])?, self.string_expr(args[1])?];
                self.scene.line_break_rules.set(rules, name == "addkinsoku");
            }
            "tateyoko" => {
                count(&args, 1, 1)?;
                self.scene.text_direction = match self.number_expr(args[0])? {
                    0 => TextDirection::Horizontal,
                    1 => TextDirection::Vertical,
                    _ => return Err("tateyoko expects 0 or 1".into()),
                };
                self.scene.text_cursor = self.text_start_cursor();
            }
            "locate" => {
                count(&args, 2, 2)?;
                let cells = [self.number_expr(args[0])?, self.number_expr(args[1])?];
                if self.scene.text.is_empty() || self.scene.text_window.is_none() {
                    for (position, cell) in self.scene.text_cursor.iter_mut().zip(cells) {
                        if cell != -1 {
                            *position = cell;
                        }
                    }
                } else {
                    self.scene.line_break_rules.locate(self.scene.text.len(), cells);
                }
            }
            "monocro" => {
                count(&args, 1, 1)?;
                self.staged_filter.monochrome = if args[0].eq_ignore_ascii_case("off") {
                    None
                } else {
                    let value = if args[0].starts_with('#') {
                        Cow::Borrowed(args[0])
                    } else {
                        Cow::Owned(self.string_expr(args[0])?)
                    };
                    let (color, _) = dialogue_color_prefix(&value)
                        .filter(|(_, tail)| tail.is_empty())
                        .ok_or("monocro expects a color or off")?;
                    Some(color)
                };
            }
            "nega" => {
                count(&args, 1, 1)?;
                self.staged_filter.negative = match self.number_expr(args[0])? {
                    1 => NegativeFilter::BeforeMonochrome,
                    2 => NegativeFilter::AfterMonochrome,
                    _ => NegativeFilter::Off,
                };
            }
            "bg" => {
                count(&args, 2, 4)?;
                let effect = self.effect(&args[1..])?;
                let name = match args[0] {
                    "black" | "white" => args[0].to_owned(),
                    expression => self.string_expr(expression)?,
                };
                let background = if name.starts_with('#') || matches!(name.as_str(), "black" | "white")
                {
                    self.background(&name)?
                } else {
                    Background::Image(name)
                };
                if let Background::Image(path) = &background {
                    self.queue_image_read(path);
                }
                self.staged_background = background;
                self.clear_staged_standing();
                if !self.keep_text_during_effects {
                    self.scene.text_window_visible = false;
                }
                self.publish(effect, now_ms);
            }
            "ld" => {
                count(&args, 3, 5)?;
                let position = standing_position(args[0])?;
                let image = self
                    .image_transparency
                    .resolve_default(self.string_expr(args[1])?);
                let effect = self.effect(&args[2..])?;
                if let Some(animation) = Animation::start(&image, now_ms)? {
                    self.staged_standing_animations
                        .insert(position, StandingAnimation { cell: 0, animation });
                } else {
                    self.staged_standing_animations.remove(&position);
                }
                if let Some(baseline) = self.standing_baseline {
                    self.staged_standing_baselines.insert(position, baseline);
                } else {
                    self.staged_standing_baselines.remove(&position);
                }
                self.queue_image_read(&image);
                self.staged_standing.insert(position, image);
                self.staged_standing_opacity.remove(&position);
                if !self.keep_text_during_effects {
                    self.scene.text_window_visible = false;
                }
                self.publish(effect, now_ms);
            }
            "tal" => {
                count(&args, 3, 5)?;
                let position = standing_position(args[0])?;
                let opacity = self.number_expr(args[1])?.clamp(0, 255) as u8;
                let effect = self.effect(&args[2..])?;
                if opacity == 255 {
                    self.staged_standing_opacity.remove(&position);
                } else if self.staged_standing.contains_key(&position) {
                    self.staged_standing_opacity.insert(position, opacity);
                }
                if !self.keep_text_during_effects {
                    self.scene.text_window_visible = false;
                }
                self.publish(effect, now_ms);
            }
            "cl" => {
                count(&args, 2, 4)?;
                let effect = self.effect(&args[1..])?;
                if args[0].eq_ignore_ascii_case("a") {
                    self.clear_staged_standing();
                } else {
                    let position = standing_position(args[0])?;
                    self.staged_standing.remove(&position);
                    self.staged_standing_animations.remove(&position);
                    self.staged_standing_baselines.remove(&position);
                    self.staged_standing_opacity.remove(&position);
                }
                if !self.keep_text_during_effects {
                    self.scene.text_window_visible = false;
                }
                self.publish(effect, now_ms);
            }
            "getsppos" => {
                count(&args, 3, 3)?;
                let slot = self.sprite_slot(args[0])?;
                let x_out = self.number_target(args[1])?;
                let y_out = self.number_target(args[2])?;
                let (x, y) = self
                    .staged_sprites
                    .get(&slot)
                    .map_or((0, 0), |sprite| (sprite.x, sprite.y));
                self.write_number(x_out, x);
                self.write_number(y_out, y);
            }
            "getspmode" => {
                count(&args, 2, 2)?;
                let output = self.number_target(args[0])?;
                let slot = self.sprite_slot(args[1])?;
                let visible = self
                    .staged_sprites
                    .get(&slot)
                    .is_some_and(|sprite| sprite.visible);
                self.write_number(output, i32::from(visible));
            }
            "bar" => {
                count(&args, 8, 8)?;
                let id = self.sprite_slot(args[0])?;
                let mut numbers = [0; 6];
                for (number, argument) in numbers.iter_mut().zip(&args[1..]) {
                    *number = self.number_expr(argument)?;
                }
                let [value, x, y, max_width, height, max_value] = numbers;
                let color = self.color_expr(args[7])?;
                if max_width > 0 && height > 0 && value > 0 && max_value > 0 {
                    let width = i64::from(max_width) * i64::from(value) / i64::from(max_value);
                    let width = width.min(i64::from(i32::MAX)) as i32;
                    if width > 0 {
                        self.staged_bars.insert(
                            id,
                            Bar {
                                rect: [x, y, width, height],
                                color,
                            },
                        );
                    } else {
                        self.staged_bars.remove(&id);
                    }
                } else {
                    self.staged_bars.remove(&id);
                }
            }
            "barclear" => {
                count(&args, 0, 0)?;
                self.staged_bars.clear();
            }
            "prnum" => {
                count(&args, 7, 7)?;
                let id = self.number_expr(args[0])?;
                if (0..100).contains(&id) {
                    let value = self.number_expr(args[1])?;
                    let x = self.number_expr(args[2])?;
                    let y = self.number_expr(args[3])?;
                    let width = self.number_expr(args[4])?.clamp(1, 256) as u16;
                    let height = self.number_expr(args[5])?.clamp(1, 256) as u16;
                    let color = self.color_expr(args[6])?;
                    let digits = value.to_string();
                    let digits = &digits[..digits.len().min(3)];
                    let text = format_script_digits(format!("{digits:>3}"), self.program.encoding);
                    self.staged_number_displays.insert(
                        id as u16,
                        Sprite {
                            image: text,
                            x,
                            y,
                            opacity: 255,
                            visible: true,
                            cell: 0,
                            text_font_size: None,
                            text_font: None,
                            multiline_text: Some(MultilineTextStyle {
                                grid: [3, 1],
                                font_size: [width, height],
                                spacing: [0, 0],
                                bold: false,
                                shadow: false,
                                colors: vec![color],
                            }),
                            animation: None,
                            transform: None,
                        },
                    );
                }
            }
            "prnumclear" => {
                count(&args, 0, 0)?;
                self.staged_number_displays.clear();
            }
            "getspsize" => {
                count(&args, 3, 4)?;
                let sprite = self.sprite_slot(args[0])?;
                let width = self.number_target(args[1])?;
                let height = self.number_target(args[2])?;
                let cells = args.get(3).map(|arg| self.number_target(arg)).transpose()?;
                if let Some(info) = self.staged_sprites.get(&sprite) {
                    info.cell_count()?;
                    self.pause = Some(Pause::SpriteSize {
                        sprite,
                        width,
                        height,
                        cells,
                    });
                } else {
                    self.write_number(width, 0);
                    self.write_number(height, 0);
                    if let Some(cells) = cells {
                        self.write_number(cells, 0);
                    }
                }
            }
            "strsp" | "strsph" => {
                self.add_multiline_text_sprite(&args, name == "strsp")?;
            }
            "lsp" | "lsph" | "lsp2" | "lsph2" => {
                let extended = name.ends_with('2');
                let required = if extended { 7 } else { 4 };
                count(&args, 2, required + 1)?;
                let slot = self.sprite_slot(args[0])?;
                let image = self.string_expr(args[1])?;
                if layer_sprite_id(&image).is_some() {
                    self.staged_sprite_layer(extended).insert(
                        slot,
                        Sprite {
                            image,
                            x: 0,
                            y: 0,
                            opacity: 255,
                            visible: matches!(name, "lsp" | "lsp2"),
                            cell: 0,
                            text_font_size: None,
                            text_font: None,
                            multiline_text: None,
                            animation: None,
                            transform: None,
                        },
                    );
                    return Ok(());
                }
                count(&args, required, required + 1)?;
                let transform = if extended {
                    Some(self.sprite_transform(&args[4..7])?)
                } else {
                    None
                };
                let image = self.image_transparency.resolve_default(image);
                let mut text_font = None;
                let text_font_size = if TextImageSpec::is_tagged(&image) {
                    let spec = TextImageSpec::parse(&image)?;
                    text_font = self.text_sprite_font.clone();
                    let defaults = text_font
                        .as_ref()
                        .and_then(|font| font.metrics.map(|metrics| metrics.size));
                    Some(
                        spec.font_size
                            .or(defaults)
                            .unwrap_or_else(|| self.text_font_size()),
                    )
                } else {
                    None
                };
                let sprite = Sprite {
                    animation: Animation::start(&image, now_ms)?,
                    image,
                    x: self.number_expr(args[2])?,
                    y: self.number_expr(args[3])?,
                    opacity: self.opacity(args.get(required).copied())?,
                    visible: matches!(name, "lsp" | "lsp2"),
                    cell: 0,
                    text_font_size,
                    text_font,
                    multiline_text: None,
                    transform,
                };
                self.queue_image_read(&sprite.image);
                self.staged_sprite_layer(extended).insert(slot, sprite);
            }
            "cell" => {
                count(&args, 2, 2)?;
                let slot = self.sprite_slot(args[0])?;
                let cell = self.number_expr(args[1])?;
                if let Some(sprite) = self.staged_sprites.get_mut(&slot) {
                    sprite.cell = cell.clamp(0, i32::from(sprite.cell_count()?) - 1) as u16;
                }
            }
            "msp" | "amsp" | "msp2" | "amsp2" => {
                self.move_sprite(name, &args)?;
            }
            "csp" | "csp2" => {
                count(&args, 1, 1)?;
                let slot = self.number_expr(args[0])?;
                let slot = if slot == -1 {
                    None
                } else {
                    Some(u16::try_from(slot).map_err(|_| "invalid sprite slot")?)
                };
                let extended = name == "csp2";
                let sprites = self.staged_sprite_layer(extended);
                if let Some(slot) = slot {
                    sprites.remove(&slot);
                } else {
                    sprites.clear();
                }
                if !extended {
                    self.remove_sprite_buttons(slot);
                }
            }
            "allsphide" | "allspresume" => {
                count(&args, 0, 0)?;
                self.scene.sprites_hidden = name == "allsphide";
            }
            "allsp2hide" | "allsp2resume" => {
                count(&args, 0, 0)?;
                self.scene.extended_sprites_hidden = name == "allsp2hide";
            }
            "vsp" | "vsp2" => {
                count(&args, 2, 2)?;
                let slot = self.sprite_slot(args[0])?;
                let visible = self.number_expr(args[1])? != 0;
                if let Some(sprite) = self.staged_sprite_layer(name == "vsp2").get_mut(&slot) {
                    sprite.visible = visible;
                }
            }
            "print" => {
                count(&args, 1, 3)?;
                let effect = self.effect(&args)?;
                if !self.keep_text_during_effects {
                    self.scene.text_window_visible = false;
                }
                self.publish(effect, now_ms);
            }
            "repaint" => {
                count(&args, 0, 0)?;
                self.commit_scene();
                // Let the host present this frame before the next script command.
                self.pause = Some(Pause::Timer {
                    until_ms: now_ms,
                    skippable: false,
                });
            }
            "quakex" | "quakey" | "quake" => {
                count(&args, 2, 2)?;
                let amplitude = u32::try_from(self.number_expr(args[0])?)
                    .map_err(|_| "negative quake amplitude")?;
                let duration_ms = u32::try_from(self.number_expr(args[1])?)
                    .map_err(|_| "negative quake duration")?
                    .max(amplitude.saturating_mul(4));
                let duration_ms = self.effect_duration(duration_ms);
                if duration_ms > 0 {
                    let axis = match name {
                        "quakex" => ShakeAxis::Horizontal,
                        "quakey" => ShakeAxis::Vertical,
                        _ => ShakeAxis::Both,
                    };
                    self.scene.shake = Some(Shake {
                        axis,
                        amplitude,
                        duration_ms,
                    });
                    self.pause = Some(Pause::Timer {
                        until_ms: now_ms.saturating_add(u64::from(duration_ms)),
                        skippable: !self.effect_skip_disabled,
                    });
                }
            }
            "resettimer" => {
                count(&args, 0, 0)?;
                self.script_timer_origin_ms = Some(i128::from(now_ms));
            }
            "gettimer" | "getbtntimer" => {
                count(&args, 1, 1)?;
                let millis = if name == "gettimer" {
                    self.script_elapsed_ms(now_ms)
                } else {
                    self.last_button_wait_ms
                };
                let slot = self.number_target(args[0])?;
                self.write_number(slot, i32::try_from(millis).unwrap_or(i32::MAX));
            }
            "waittimer" => {
                count(&args, 1, 1)?;
                let target = self.number_expr(args[0])?.max(0) as u64;
                let remaining = target.saturating_sub(self.script_elapsed_ms(now_ms));
                if remaining > 0 {
                    self.pause = Some(Pause::Timer {
                        until_ms: now_ms.saturating_add(remaining),
                        skippable: false,
                    });
                }
            }
            "wait" | "delay" => {
                count(&args, 1, 1)?;
                let ms = self.number_expr(args[0])?;
                let skippable = name == "delay";
                if ms > 0 && !(skippable && self.fast_forwarding) {
                    self.pause = Some(Pause::Timer {
                        until_ms: now_ms.saturating_add(ms as u64),
                        skippable,
                    });
                }
            }
            "mp3vol" | "bgmvol" | "defmp3vol" | "getmp3vol" | "getbgmvol" | "voicevol"
            | "defvoicevol" | "getvoicevol" | "sevol" | "defsevol" | "getsevol" => {
                count(&args, 1, 1)?;
                let bus = if name.ends_with("voicevol") {
                    AudioBus::Voice
                } else if name.ends_with("sevol") {
                    AudioBus::Effects
                } else {
                    AudioBus::Music
                };
                if name.starts_with("get") {
                    let slot = self.number_target(args[0])?;
                    self.write_number(slot, i32::from(self.volumes[bus.index()]));
                } else {
                    let percent = self.number_expr(args[0])?.clamp(0, 100) as u8;
                    self.volumes[bus.index()] = percent;
                    self.queue_audio(AudioEvent::Volume { bus, percent });
                }
            }
            "chvol" => {
                count(&args, 2, 2)?;
                let channel = self.sprite_slot(args[0])?;
                let percent = self.number_expr(args[1])?.clamp(0, 100) as u8;
                self.queue_audio(AudioEvent::ChannelVolume { channel, percent });
            }
            "mp3fadein" | "bgmfadein" | "mp3fadeout" | "bgmfadeout" => {
                count(&args, 1, 1)?;
                let duration = self.number_expr(args[0])?.max(0) as u32;
                if name.ends_with("fadein") {
                    self.bgm_fade_in_ms = duration;
                } else {
                    self.bgm_fade_out_ms = duration;
                }
            }
            "bgm" | "bgmonce" | "mp3" | "mp3loop" | "play" | "playonce" => {
                count(&args, 1, 1)?;
                let raw = self.string_expr(args[0])?;
                let (path, offset_ms) = bgm_path(&raw);
                let repeat = matches!(name, "bgm" | "mp3loop" | "play");
                let uses_fade = !matches!(name, "play" | "playonce");
                let fading = uses_fade && self.fade_out_bgm(now_ms);
                if fading && self.pause.is_some() {
                    if !path.is_empty() {
                        // Start the replacement only after the previous music fades out.
                        self.pc -= 1;
                    }
                    return Ok(());
                }
                if fading && path.is_empty() {
                    return Ok(());
                }
                if uses_fade && !path.is_empty() && self.bgm_fade_in_ms > 0 && !self.fast_forwarding
                {
                    let duration_ms = self.bgm_fade_in_ms;
                    self.queue_audio(AudioEvent::BgmFadeIn { duration_ms });
                    if !is_ogg(path) {
                        self.pause = Some(Pause::Timer {
                            until_ms: now_ms.saturating_add(u64::from(duration_ms)),
                            skippable: false,
                        });
                    }
                }
                let event = if path.is_empty() {
                    AudioEvent::StopBgm
                } else if repeat && offset_ms > 0 {
                    AudioEvent::BgmLoopPoint {
                        path: path.into(),
                        offset_ms,
                    }
                } else {
                    AudioEvent::Bgm {
                        path: path.into(),
                        repeat,
                    }
                };
                self.queue_audio(event);
            }
            "bgmstop" | "mp3stop" | "playstop" | "stop" => {
                count(&args, 0, 0)?;
                let fading = name != "playstop" && self.fade_out_bgm(now_ms);
                if !fading {
                    self.queue_audio(AudioEvent::StopBgm);
                }
                if name == "stop" {
                    self.queue_audio(AudioEvent::StopLegacyWave);
                }
            }
            "cdfadeout" => {
                count(&args, 1, 1)?;
                // This setting applies to CD audio, which has no playback channel.
                self.number_expr(args[0])?;
            }
            "mode_wave_demo" => {
                count(&args, 0, 0)?;
                self.wave_during_skip = true;
            }
            "wave" | "waveloop" => {
                count(&args, 1, 1)?;
                let path = self.string_expr(args[0])?;
                self.queue_audio(if path.is_empty() {
                    AudioEvent::StopLegacyWave
                } else {
                    AudioEvent::LegacyWave {
                        path,
                        repeat: name == "waveloop",
                    }
                });
            }
            "wavestop" => {
                count(&args, 0, 0)?;
                self.queue_audio(AudioEvent::StopLegacyWave);
            }
            "loopbgm" => {
                count(&args, 2, 2)?;
                self.queue_audio(AudioEvent::LoopBgm {
                    intro: self.string_expr(args[0])?,
                    body: self.string_expr(args[1])?,
                });
            }
            "loopbgmstop" => {
                count(&args, 0, 0)?;
                self.queue_audio(AudioEvent::StopLoopBgm);
            }
            "dwave" | "dwaveloop" => {
                count(&args, 2, 2)?;
                self.queue_audio(AudioEvent::Wave {
                    channel: self.sprite_slot(args[0])?,
                    path: self.string_expr(args[1])?,
                    repeat: name == "dwaveloop",
                });
            }
            "dwaveload" => {
                count(&args, 2, 2)?;
                self.queue_audio(AudioEvent::LoadWave {
                    channel: self.sprite_slot(args[0])?,
                    path: self.string_expr(args[1])?,
                });
            }
            "dwaveplay" | "dwaveplayloop" => {
                count(&args, 1, 1)?;
                self.queue_audio(AudioEvent::PlayLoadedWave {
                    channel: self.sprite_slot(args[0])?,
                    repeat: name == "dwaveplayloop",
                });
            }
            "dwavestop" => {
                count(&args, 1, 1)?;
                self.queue_audio(AudioEvent::StopWave {
                    channel: self.sprite_slot(args[0])?,
                });
            }
        );
        Ok(())
    }

    fn call_subroutine(&mut self, target: usize, args: &[&str]) {
        self.calls.push(self.pc);
        let arguments = args.iter().map(|&arg| arg.to_owned()).collect();
        self.call_arguments.insert(self.calls.len(), arguments);
        self.pc = target;
    }

    fn get_parameters(&mut self, destinations: &[&str], fill_defaults: bool) -> Exec {
        if self.current_loop().is_some() {
            return Err("getparam inside a for loop".into());
        }
        let depth = self.calls.len();
        let arguments = self
            .call_arguments
            .remove(&depth)
            .ok_or("getparam outside a script subroutine")?;
        if arguments.len() > destinations.len() {
            return Err("more call arguments than getparam destinations".into());
        }
        for (index, &destination) in destinations.iter().enumerate() {
            let argument = arguments.get(index).map(String::as_str);
            if argument.is_none() && !fill_defaults {
                break;
            }
            if let Some(target) = destination
                .strip_prefix('i')
                .or_else(|| destination.strip_prefix('s'))
            {
                let sigil = if destination.starts_with('i') {
                    '%'
                } else {
                    '$'
                };
                let value = argument
                    .map(|argument| self.slot(argument, sigil))
                    .transpose()?
                    .unwrap_or(0);
                let slot = self.slot(target, '%')?;
                self.write_number(NumberTarget::Scalar(slot), i32::from(value));
            } else if destination.starts_with('$') {
                let slot = self.slot(destination, '$')?;
                let value = argument
                    .map(|argument| self.string_expr(argument))
                    .transpose()?
                    .unwrap_or_default();
                self.strings.insert(slot, value);
            } else {
                let slot = self.number_target(destination)?;
                let value = argument
                    .map(|argument| self.number_expr(argument))
                    .transpose()?
                    .unwrap_or(0);
                self.write_number(slot, value);
            }
        }
        Ok(())
    }

    fn current_loop(&self) -> Option<ForLoop> {
        self.loops
            .last()
            .copied()
            .filter(|frame| frame.call_depth == self.calls.len())
    }

    fn start_loop(&mut self, raw: &str) -> Exec {
        let (variable, raw) = raw.split_once('=').ok_or("for expects '='")?;
        let slot = self.slot(variable.trim(), '%')?;
        let (start, offset) = NumberParser::parse(self, raw)?;
        self.write_number(NumberTarget::Scalar(slot), start);

        let (keyword, raw) = command(&raw[offset..]);
        if !keyword.eq_ignore_ascii_case("to") {
            return Err("for expects 'to'".into());
        }
        let (limit, offset) = NumberParser::parse(self, raw)?;
        let remaining = &raw[offset..];
        let step = if remaining.is_empty() {
            1
        } else {
            let (keyword, step) = command(remaining);
            if !keyword.eq_ignore_ascii_case("step") {
                return Err("for expects 'step'".into());
            }
            self.number_expr(step)?
        };
        let frame = ForLoop {
            body: self.pc,
            call_depth: self.calls.len(),
            slot,
            limit,
            step,
        };
        if frame.is_past_end(start) {
            self.skip_loop_body()
        } else {
            self.loops.push(frame);
            Ok(())
        }
    }

    fn skip_loop_body(&mut self) -> Exec {
        let mut nested = 0;
        for (offset, located) in self.program.ops[self.pc..].iter().enumerate() {
            if let Op::Command { name, .. } = &located.op {
                match name.as_str() {
                    "for" => nested += 1,
                    "next" if nested == 0 => {
                        self.pc += offset + 1;
                        return Ok(());
                    }
                    "next" => nested -= 1,
                    _ => {}
                }
            }
        }
        Err("for loop has no matching next".into())
    }

    fn random_inclusive(&mut self, lower: i32, upper: i32) -> i32 {
        let count = (i64::from(upper) - i64::from(lower) + 1) as u64;
        let threshold = count.wrapping_neg() % count;
        loop {
            // SplitMix64 needs only one word of state, including for a zero seed.
            self.random_state = self.random_state.wrapping_add(0x9e3779b97f4a7c15);
            let mut value = self.random_state;
            value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
            value ^= value >> 31;
            if value >= threshold {
                return (i64::from(lower) + (value % count) as i64) as i32;
            }
        }
    }

    fn arithmetic(&mut self, name: &str, args: &[&str]) -> Exec {
        if name == "add" && args.first().is_some_and(|arg| arg.starts_with('$')) {
            count(args, 2, 2)?;
            let slot = self.slot(args[0], '$')?;
            let suffix = self.string_expr(args[1])?;
            self.strings.entry(slot).or_default().push_str(&suffix);
            return Ok(());
        }
        let unary = matches!(name, "inc" | "dec");
        let len = if unary { 1 } else { 2 };
        count(args, len, len)?;
        let slot = self.number_target(args[0])?;
        let a = self.read_number(slot);
        let b = if unary { 1 } else { self.number_expr(args[1])? };
        let value = match name {
            "add" | "inc" => a.wrapping_add(b),
            "sub" | "dec" => a.wrapping_sub(b),
            "mul" => a.wrapping_mul(b),
            "div" if b != 0 => a.wrapping_div(b),
            "mod" if b != 0 => a.wrapping_rem(b),
            _ => return Err("division by zero".into()),
        };
        self.write_number(slot, value);
        Ok(())
    }

    fn conditional(&mut self, name: &str, raw: &str, line: usize, now_ms: u64) -> Exec {
        let mut pending = raw;
        let mut expected = name == "if";
        while let Some(tail) = self.match_condition(pending, expected)? {
            let (cmd, args) = command(tail);
            if cmd.is_empty() {
                return Err("condition requires an inline command".into());
            }
            let command = cmd.to_ascii_lowercase();
            let builtin = command.strip_prefix('_').unwrap_or(&command);
            if matches!(builtin, "if" | "notif") && !self.subroutines.contains(&command) {
                expected = builtin == "if";
                pending = args;
            } else {
                return self.execute(&command, args, line, now_ms);
            }
        }
        while self
            .program
            .ops
            .get(self.pc)
            .is_some_and(|op| op.line == line)
        {
            self.pc += 1;
        }
        Ok(())
    }

    fn match_condition<'b>(&self, mut rest: &'b str, expected: bool) -> Exec<Option<&'b str>> {
        let mut chain = None;
        let mut any_matched = false;
        loop {
            let (value, tail) = self.comparison(rest)?;
            rest = tail;
            let matched = value == expected;
            any_matched |= matched;
            let Some(join) = rest.chars().next().filter(|ch| matches!(ch, '&' | '|')) else {
                let satisfied = if chain == Some('|') {
                    any_matched
                } else {
                    matched
                };
                return Ok(satisfied.then_some(rest));
            };
            if chain.is_some_and(|previous| previous != join) {
                return Err("cannot mix & and | in a condition".into());
            }
            if join == '&' && !matched {
                return Ok(None);
            }
            chain = Some(join);
            rest = rest.trim_start_matches(join);
        }
    }

    fn comparison<'b>(&self, input: &'b str) -> Exec<(bool, &'b str)> {
        use std::cmp::Ordering::{Equal, Greater, Less};
        let input = input.trim_start();
        let (command, operand) = command(input);
        if command.eq_ignore_ascii_case("lchk") {
            let (label, tail) = self.string_prefix(operand)?;
            let name = normalize_label(&label)?;
            return Ok((self.visited_labels.contains(&name), tail));
        }
        if command.eq_ignore_ascii_case("fchk") {
            let (raw, tail) = self.string_prefix(operand)?;
            let seen = !TextImageSpec::is_tagged(&raw)
                && ImageSpec::parse(&raw, ImageTransparency::Copy)
                    .is_ok_and(|spec| self.accessed_images.contains(&image_log_key(spec.path)));
            return Ok((seen, tail));
        }
        enum Value {
            Text(String),
            Number(i32),
        }
        let alias = command.to_ascii_lowercase();
        let is_string = input.starts_with(['"', '$', '*', '#'])
            || (self.string_aliases.contains_key(&alias)
                && !self.number_aliases.contains_key(&alias));
        let (left, rhs) = if is_string {
            let (value, tail) = self.string_prefix(input)?;
            (Value::Text(value), tail)
        } else {
            let (value, end) = NumberParser::parse(self, input)?;
            (Value::Number(value), input[end..].trim_start())
        };
        let (op, rhs) = [">=", "<=", "==", "!=", "<>", "=", ">", "<"]
            .into_iter()
            .find_map(|op| rhs.strip_prefix(op).map(|next| (op, next.trim_start())))
            .ok_or("expected comparison operator")?;
        let (ordering, tail) = match left {
            Value::Text(left) => {
                let (right, tail) = self.string_prefix(rhs)?;
                let encoding = self.program.encoding;
                let encoded = encoding.encode(&left).zip(encoding.encode(&right));
                // A byte slice taken by `mid` can contain a replacement character.
                let ordering = match encoded {
                    Some((left, right)) => left.cmp(&right),
                    None => left.cmp(&right),
                };
                (ordering, tail)
            }
            Value::Number(left) => {
                let (right, end) = NumberParser::parse(self, rhs)?;
                (left.cmp(&right), rhs[end..].trim_start())
            }
        };
        let matched = match op {
            "=" | "==" => ordering == Equal,
            "!=" | "<>" => ordering != Equal,
            ">" => ordering == Greater,
            "<" => ordering == Less,
            ">=" => ordering != Less,
            "<=" => ordering != Greater,
            _ => unreachable!(),
        };
        Ok((matched, tail))
    }

    fn label_name(&self, input: &str) -> Exec<String> {
        normalize_label(&self.string_expr(input)?)
    }

    fn label(&self, input: &str) -> Exec<usize> {
        self.label_index(&self.label_name(input)?)
    }

    fn label_index(&self, name: &str) -> Exec<usize> {
        self.program
            .labels
            .get(name)
            .copied()
            .ok_or_else(|| format!("unknown label *{name}"))
    }

    fn slot(&self, value: &str, sigil: char) -> Exec<u16> {
        let ident = value
            .strip_prefix(sigil)
            .ok_or_else(|| format!("expected {sigil} variable"))?;
        let base = ident.trim_start_matches('%');
        let mut value = self.constant(base)?;
        for _ in base.len()..ident.len() {
            let slot = u16::try_from(value).map_err(|_| "variable slot out of range")?;
            value = self.number(slot);
        }
        u16::try_from(value).map_err(|_| "variable slot out of range".into())
    }

    fn constant(&self, name: &str) -> Exec<i32> {
        name.parse::<i32>()
            .ok()
            .or_else(|| self.number_aliases.get(&name.to_ascii_lowercase()).copied())
            .ok_or_else(|| format!("unknown number {name:?}"))
    }

    fn number_expr(&self, input: &str) -> Exec<i32> {
        let (number, end) = NumberParser::parse(self, input)?;
        if !input[end..].trim().is_empty() {
            return Err(format!("unexpected text in expression {input:?}"));
        }
        Ok(number)
    }

    fn string_expr(&self, input: &str) -> Exec<String> {
        let (value, tail) = self.string_prefix(input.trim_start())?;
        if !tail.is_empty() {
            return Err(format!("invalid string {input:?}"));
        }
        Ok(value)
    }

    fn string_prefix<'b>(&self, mut input: &'b str) -> Exec<(String, &'b str)> {
        let mut result = String::new();
        loop {
            let end = string_atom_end(input)?;
            let atom = &input[..end];
            if let Some(label) = atom.strip_prefix('*') {
                result.push('*');
                result.push_str(&label.trim_start().to_ascii_lowercase());
            } else {
                let value = if atom.starts_with('"') {
                    &atom[1..end - 1]
                } else if atom.starts_with('#') {
                    atom
                } else if atom.starts_with('$') {
                    self.string(self.slot(atom, '$')?)
                } else {
                    self.string_aliases
                        .get(&atom.to_ascii_lowercase())
                        .ok_or_else(|| format!("unknown string {atom:?}"))?
                };
                result.push_str(value);
            }
            let tail = input[end..].trim_start();
            let Some(next) = tail.strip_prefix('+') else {
                return Ok((result, tail));
            };
            input = next.trim_start();
        }
    }

    fn color_expr(&self, input: &str) -> Exec<[u8; 3]> {
        match input {
            "black" => return Ok([0; 3]),
            "white" => return Ok([255; 3]),
            _ => {}
        }
        let value = self.string_expr(input)?;
        match dialogue_color_prefix(&value) {
            Some((color, "")) => Ok(color),
            _ => Err(format!("expected a #RRGGBB color, got {value:?}")),
        }
    }

    fn background(&self, input: &str) -> Exec<Background> {
        if let Some(color) = input.strip_prefix('#') {
            if color.len() != 6 || !color.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!("invalid background color {input:?}"));
            }
            let rgb = u32::from_str_radix(color, 16).map_err(|e| e.to_string())?;
            let [_, r, g, b] = rgb.to_be_bytes();
            return Ok(Background::Color([r, g, b]));
        }
        match input {
            "black" => Ok(Background::Color([0, 0, 0])),
            "white" => Ok(Background::Color([255; 3])),
            _ => Ok(Background::Image(self.string_expr(input)?)),
        }
    }

    fn set_sprite_font(&mut self, args: &[&str]) -> Exec {
        count(args, 1, 7)?;
        if args[0].eq_ignore_ascii_case("clear") {
            count(args, 1, 1)?;
            self.text_sprite_font = None;
            return Ok(());
        }
        let name = self.string_expr(args[0])?;
        let metrics = if args.len() == 1 {
            None
        } else {
            count(args, 7, 7)?;
            let mut numbers = [0; 6];
            for (value, argument) in numbers.iter_mut().zip(&args[1..]) {
                *value = self.number_expr(argument)?;
            }
            let [width, height, sx, sy, bold, shadow] = numbers;
            if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
                return Err("invalid text sprite font dimensions".into());
            }
            Some(TextSpriteMetrics {
                size: [width as u16, height as u16],
                spacing: [sx, sy],
                bold: bold != 0,
                shadow: shadow != 0,
            })
        };
        self.text_sprite_font = Some(TextSpriteFont { name, metrics });
        Ok(())
    }

    fn add_multiline_text_sprite(&mut self, args: &[&str], visible: bool) -> Exec {
        count(args, 12, 12 + usize::from(u16::MAX))?;
        let slot = self.sprite_slot(args[0])?;
        let text = self.string_expr(args[1])?.replace('\\', "\n");
        let mut values = [0; 10];
        for (value, argument) in values.iter_mut().zip(&args[2..12]) {
            *value = self.number_expr(argument)?;
        }
        let [x, y, cols, rows, width, height, sx, sy, bold, shadow] = values;
        if cols <= 0 || rows <= 0 || !(1..=256).contains(&width) || !(1..=256).contains(&height) {
            return Err("invalid multiline text sprite geometry".into());
        }
        let mut colors = Vec::new();
        for color in &args[12..] {
            let Background::Color(color) = self.background(color)? else {
                return Err("expected a text sprite color".into());
            };
            colors.push(color);
        }
        if colors.is_empty() {
            colors.push([255; 3]);
        }
        self.staged_sprites.insert(
            slot,
            Sprite {
                image: text,
                x,
                y,
                opacity: 255,
                visible,
                cell: 0,
                text_font_size: None,
                text_font: self.text_sprite_font.clone(),
                multiline_text: Some(MultilineTextStyle {
                    grid: [cols, rows],
                    font_size: [width as u16, height as u16],
                    spacing: [sx, sy],
                    bold: bold != 0,
                    shadow: shadow != 0,
                    colors,
                }),
                animation: None,
                transform: None,
            },
        );
        Ok(())
    }

    fn set_text_window_visible(&mut self, visible: bool, now_ms: u64) -> bool {
        if self.scene.text_window_visible == visible {
            return false;
        }
        self.scene.text_window_visible = visible;
        if let Some(effect) = self.scene.window_effect.clone() {
            self.begin_effect(effect, now_ms);
            self.scene.effect.is_some()
        } else {
            false
        }
    }

    fn set_window_chip_visible(&mut self, visible: bool) {
        let Some(slot) = self.window_chip else { return };
        if let Some(sprite) = self.staged_sprites.get_mut(&slot) {
            sprite.visible = visible;
            if visible {
                self.scene.sprites.insert(slot, sprite.clone());
                return;
            }
        }
        if let Some(sprite) = self.scene.sprites.get_mut(&slot) {
            sprite.visible = false;
        }
    }

    fn parse_window_surface(&self, arg: &str) -> Exec<Background> {
        match self.background(arg)? {
            Background::Image(path) if path.starts_with('#') => self.background(&path),
            surface => Ok(surface),
        }
    }

    fn set_window_surface(&mut self, arg: &str) -> Exec {
        let surface = self.parse_window_surface(arg)?;
        if let Background::Image(path) = &surface {
            self.queue_image_read(path);
        }
        let (width, height) = self.program.screen_size();
        let window = self.scene.text_window.get_or_insert_with(|| TextWindow {
            origin: [21, 16],
            grid: [23, 16],
            font_size: [26; 2],
            spacing: [0, 2],
            char_delay_ms: 20,
            bold: true,
            shadow: true,
            surface: Background::Color([0x99; 3]),
            bounds: [0, 0, width as i32 - 1, height as i32 - 1],
            bounds_image: None,
        });
        match (&surface, &window.surface) {
            (Background::Image(_), _) => window.bounds_image = None,
            (Background::Color(_), Background::Image(path)) => {
                window.bounds_image = Some(path.clone());
            }
            _ => {}
        }
        window.surface = surface;
        Ok(())
    }

    fn set_window(&mut self, args: &[&str]) -> Exec {
        count(args, 14, 16)?;
        let mut settings = [0; 11];
        for (number, expression) in settings.iter_mut().zip(args) {
            *number = self.number_expr(expression)?;
        }
        let [x, y, cols, rows, fw, fh, sx, sy, delay, bold, shadow] = settings;
        let surface = self.parse_window_surface(args[11])?;
        let x0 = self.number_expr(args[12])?;
        let y0 = self.number_expr(args[13])?;
        let bounds = match (&surface, args.len()) {
            (Background::Color(_), 16) => [
                x0,
                y0,
                self.number_expr(args[14])?,
                self.number_expr(args[15])?,
            ],
            (Background::Image(_), 14) => [x0, y0, x0, y0],
            _ => return Err("invalid geometry for text window surface".into()),
        };
        self.text_delay_ms = None;
        if let Background::Image(path) = &surface {
            self.queue_image_read(path);
        }
        self.scene.text_window = Some(TextWindow {
            origin: [x, y],
            grid: [cols, rows],
            font_size: [fw, fh],
            spacing: [sx, sy],
            char_delay_ms: delay,
            bold: bold != 0,
            shadow: shadow != 0,
            surface,
            bounds,
            bounds_image: None,
        });
        self.scene.line_break_rules.reset_page();
        self.clear_text();
        Ok(())
    }

    fn effect_parameters(&self, args: &[&str]) -> Exec<Effect> {
        let kind = self.sprite_slot(args[0])?;
        if !matches!(kind, 1..=18 | 99) {
            return Err(format!("unsupported effect kind {kind}"));
        }
        let duration_ms = match (kind, args.get(1)) {
            (1, _) | (_, None) => 0,
            (_, Some(raw)) => {
                u32::try_from(self.number_expr(raw)?).map_err(|_| "negative effect duration")?
            }
        };
        let variant = args.get(2).map(|raw| self.string_expr(raw)).transpose()?;
        // An unavailable DLL transition falls back to a crossfade.
        let (kind, mask) = if kind == 99 {
            (10, None)
        } else {
            (kind, variant)
        };
        Ok(Effect {
            kind,
            duration_ms,
            mask,
        })
    }

    fn effect(&self, args: &[&str]) -> Exec<Option<Effect>> {
        if args.len() > 1 {
            return self.effect_parameters(args).map(Some);
        }
        match self.sprite_slot(args[0])? {
            0 => Ok(None),
            1 => Ok(Some(Effect {
                kind: 1,
                duration_ms: 0,
                mask: None,
            })),
            tag => self
                .effects
                .get(&tag)
                .cloned()
                .map(Some)
                .ok_or_else(|| format!("unknown effect {tag}")),
        }
    }

    fn clear_staged_standing(&mut self) {
        self.staged_standing.clear();
        self.staged_standing_animations.clear();
        self.staged_standing_baselines.clear();
        self.staged_standing_opacity.clear();
    }

    fn publish(&mut self, effect: Option<Effect>, now_ms: u64) {
        let Some(effect) = effect else { return };
        self.commit_scene();
        self.scene.selected_button = None;
        self.begin_effect(effect, now_ms);
    }

    fn commit_scene(&mut self) {
        self.scene.background.clone_from(&self.staged_background);
        self.scene.filter = self.staged_filter;
        self.scene.screen_blits.clear();
        self.scene.sprites.clone_from(&self.staged_sprites);
        self.scene
            .extended_sprites
            .clone_from(&self.staged_extended_sprites);
        self.scene.bars.clone_from(&self.staged_bars);
        self.scene
            .number_displays
            .clone_from(&self.staged_number_displays);
        self.scene.standing.clone_from(&self.staged_standing);
        self.scene
            .standing_animations
            .clone_from(&self.staged_standing_animations);
        self.scene
            .standing_baselines
            .clone_from(&self.staged_standing_baselines);
        self.scene
            .standing_opacity
            .clone_from(&self.staged_standing_opacity);
        self.scene.standing_order = self.staged_standing_order;
    }

    fn effect_duration(&self, duration: u32) -> u32 {
        if duration == 0 || !self.fast_forwarding {
            duration
        } else if self.effect_cut {
            0
        } else if duration > 100 {
            duration / 10
        } else if duration > 10 {
            10
        } else {
            1
        }
    }

    fn begin_effect(&mut self, mut effect: Effect, now_ms: u64) {
        effect.duration_ms = self.effect_duration(effect.duration_ms);
        if effect.duration_ms > 0 {
            if matches!(effect.kind, 15 | 18)
                && let Some(mask) = &effect.mask
            {
                self.queue_image_read(mask);
            }
            self.pause = Some(Pause::Timer {
                until_ms: now_ms.saturating_add(u64::from(effect.duration_ms)),
                skippable: !self.effect_skip_disabled,
            });
            self.scene.effect = Some(effect);
        } else {
            self.scene.effect = None;
        }
    }

    fn staged_sprite_layer(&mut self, extended: bool) -> &mut BTreeMap<u16, Sprite> {
        if extended {
            &mut self.staged_extended_sprites
        } else {
            &mut self.staged_sprites
        }
    }

    fn sprite_transform(&self, args: &[&str]) -> Exec<SpriteTransform> {
        Ok(SpriteTransform {
            scale_percent: [self.number_expr(args[0])?, self.number_expr(args[1])?],
            angle_degrees_ccw: self.number_expr(args[2])?,
        })
    }

    fn move_sprite(&mut self, name: &str, args: &[&str]) -> Exec {
        let extended = name.ends_with('2');
        let absolute = name.starts_with('a');
        let required = if extended { 6 } else { 3 };
        count(args, required, required + 1)?;
        let slot = self.sprite_slot(args[0])?;
        let x = self.number_expr(args[1])?;
        let y = self.number_expr(args[2])?;
        let transform = if extended {
            Some(self.sprite_transform(&args[3..6])?)
        } else {
            None
        };
        let opacity = args
            .get(required)
            .map(|value| self.number_expr(value))
            .transpose()?;
        let Some(sprite) = self.staged_sprite_layer(extended).get_mut(&slot) else {
            return Ok(());
        };
        let adjust = |old: i32, amount: i32| {
            if absolute {
                amount
            } else {
                old.saturating_add(amount)
            }
        };
        sprite.x = adjust(sprite.x, x);
        sprite.y = adjust(sprite.y, y);
        if let Some((previous, next)) = sprite.transform.as_mut().zip(transform) {
            let [x, y] = previous.scale_percent;
            let [dx, dy] = next.scale_percent;
            previous.scale_percent = [adjust(x, dx), adjust(y, dy)];
            previous.angle_degrees_ccw = adjust(previous.angle_degrees_ccw, next.angle_degrees_ccw);
        }
        if let Some(value) = opacity {
            sprite.opacity = adjust(i32::from(sprite.opacity), value).clamp(0, 255) as u8;
        }
        Ok(())
    }

    fn sprite_slot(&self, input: &str) -> Exec<u16> {
        u16::try_from(self.number_expr(input)?).map_err(|_| "slot out of range".into())
    }

    fn opacity(&self, input: Option<&str>) -> Exec<u8> {
        match input {
            None => Ok(255),
            Some(raw) => {
                u8::try_from(self.number_expr(raw)?).map_err(|_| "opacity out of range".into())
            }
        }
    }
}

fn remove_wait_escapes(text: &str) -> Cow<'_, str> {
    let mut escapes = text.match_indices(['@', '\\']).filter_map(|(index, _)| {
        index
            .checked_sub(1)
            .filter(|&start| text.as_bytes()[start] == b'_')
    });
    let Some(first) = escapes.next() else {
        return Cow::Borrowed(text);
    };
    let mut clean = String::from(&text[..first]);
    let mut start = first + 2;
    for escape in escapes {
        clean.push_str(&text[start..escape]);
        start = escape + 2;
    }
    clean.push_str(&text[start..]);
    Cow::Owned(clean)
}

fn script_bytes(text: &str, encoding: ScriptEncoding) -> Exec<Cow<'_, [u8]>> {
    encoding
        .encode(text)
        .ok_or_else(|| format!("string contains characters outside {encoding:?}"))
}

fn format_script_number(value: i32, encoding: ScriptEncoding) -> String {
    format_script_digits(value.to_string(), encoding)
}

fn format_script_digits(text: String, encoding: ScriptEncoding) -> String {
    if encoding != ScriptEncoding::ShiftJis {
        return text;
    }
    text.bytes()
        .map(|byte| match byte {
            b'-' => '－',
            b' ' => '　',
            digit => char::from_u32('０' as u32 + u32::from(digit - b'0')).expect("decimal digit"),
        })
        .collect()
}

fn decimal_prefix(text: &str) -> i32 {
    let text = text.trim_start_matches(|character: char| character.is_ascii_whitespace());
    let (negative, digits) = if let Some(digits) = text.strip_prefix('-') {
        (true, digits)
    } else {
        (false, text.strip_prefix('+').unwrap_or(text))
    };
    digits
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0i32, |value, digit| {
            let digit = i32::from(digit - b'0');
            let value = value.saturating_mul(10);
            if negative {
                value.saturating_sub(digit)
            } else {
                value.saturating_add(digit)
            }
        })
}

fn is_ogg(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("ogg"))
}

fn bgm_path(raw: &str) -> (&str, u32) {
    let Some((prefix, path)) = raw.strip_prefix('(').and_then(|text| text.split_once(')')) else {
        return (raw, 0);
    };
    let Ok(seconds) = prefix.parse::<f64>() else {
        return (raw, 0);
    };
    if !seconds.is_finite() || seconds < 0.0 {
        return (raw, 0);
    }
    (path, (seconds * 1000.0).round() as u32)
}

fn standing_position(value: &str) -> Exec<StandingPosition> {
    match value.to_ascii_lowercase().as_str() {
        "l" => Ok(StandingPosition::Left),
        "c" => Ok(StandingPosition::Center),
        "r" => Ok(StandingPosition::Right),
        _ => Err(format!("invalid standing picture position {value:?}")),
    }
}

pub const MAX_SCREENSHOT_DIMENSION: u32 = 4096;

fn screenshot_dimension(value: i32) -> Exec<u32> {
    let value = value.max(1) as u32;
    if value > MAX_SCREENSHOT_DIMENSION {
        return Err(format!(
            "screenshot dimensions exceed {MAX_SCREENSHOT_DIMENSION} pixels"
        ));
    }
    Ok(value)
}

fn count(args: &[&str], min: usize, max: usize) -> Exec {
    if (min..=max).contains(&args.len()) {
        Ok(())
    } else if min == max {
        Err(format!("expected {min} arguments, got {}", args.len()))
    } else {
        Err(format!(
            "expected {min} to {max} arguments, got {}",
            args.len()
        ))
    }
}

fn arguments(raw: &str) -> Exec<Vec<&str>> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let mut start = 0;
    let mut quoted = false;
    let mut args = Vec::new();
    for (index, byte) in raw.bytes().enumerate() {
        match byte {
            b'"' => quoted = !quoted,
            b',' if !quoted => {
                args.push(raw[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    if quoted {
        return Err("unterminated string".into());
    }
    args.push(raw[start..].trim());
    if args.contains(&"") {
        return Err("missing argument".into());
    }
    Ok(args)
}

fn normalize_label(name: &str) -> Exec<String> {
    Ok(name
        .strip_prefix('*')
        .ok_or("expected *label")?
        .to_ascii_lowercase())
}

fn string_atom_end(input: &str) -> Exec<usize> {
    if let Some(quoted) = input.strip_prefix('"') {
        return quoted
            .find('"')
            .map(|i| i + 2)
            .ok_or_else(|| "unterminated string".into());
    }
    if input.starts_with('#') {
        return dialogue_color_prefix(input)
            .map(|(_, tail)| input.len() - tail.len())
            .ok_or_else(|| "expected #RRGGBB color".into());
    }
    let rest = if let Some(label) = input.strip_prefix('*') {
        label.trim_start()
    } else {
        input
            .strip_prefix('$')
            .map_or(input, |name| name.trim_start_matches('%'))
    };
    let prefix = input.len() - rest.len();
    let len = rest.bytes().take_while(|&byte| ident_byte(byte)).count();
    if len == 0 && !input.starts_with('*') {
        Err("expected string".into())
    } else {
        Ok(prefix + len)
    }
}

fn ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn valid_alias(value: &str) -> bool {
    value
        .as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && value.bytes().all(ident_byte)
}

struct NumberParser<'a, 'b, 'c> {
    vm: &'a Vm<'b>,
    input: &'c str,
    offset: usize,
}

impl<'a, 'b, 'c> NumberParser<'a, 'b, 'c> {
    fn parse(vm: &'a Vm<'b>, input: &'c str) -> Exec<(i32, usize)> {
        let mut parser = Self {
            vm,
            input,
            offset: 0,
        };
        let number = parser.expression(0, 0)?;
        Ok((number, parser.offset))
    }

    fn expression(&mut self, precedence: u8, depth: u8) -> Exec<i32> {
        if depth >= 64 {
            return Err("expression nesting limit exceeded".into());
        }
        let mut lhs = match self.peek() {
            Some(b'+') => {
                self.offset += 1;
                self.expression(3, depth + 1)?
            }
            Some(b'-') => {
                self.offset += 1;
                self.expression(3, depth + 1)?.wrapping_neg()
            }
            Some(b'(') => {
                self.offset += 1;
                let number = self.expression(0, depth + 1)?;
                if self.peek() != Some(b')') {
                    return Err("expected ')'".into());
                }
                self.offset += 1;
                number
            }
            Some(b'?') => {
                let (slot, indices) = self.array_indices(depth)?;
                self.vm.read_number(self.vm.array_target(slot, &indices)?)
            }
            _ => self.atom()?,
        };
        while let Some(op) = self.peek() {
            let (op, width, next) = match op {
                b'+' | b'-' => (op, 1, 1),
                b'*' | b'/' | b'%' => (op, 1, 2),
                b'm' if matches!(
                    &self.input.as_bytes()[self.offset..],
                    [
                        b'm',
                        b'o',
                        b'd',
                        b' ' | b'\t' | b'%' | b'?' | b'0'..=b'9',
                        ..
                    ]
                ) =>
                {
                    (b'%', 3, 2)
                }
                _ => break,
            };
            if next < precedence {
                break;
            }
            self.offset += width;
            let rhs = self.expression(next + 1, depth + 1)?;
            lhs = match op {
                b'+' => lhs.wrapping_add(rhs),
                b'-' => lhs.wrapping_sub(rhs),
                b'*' => lhs.wrapping_mul(rhs),
                b'/' if rhs != 0 => lhs.wrapping_div(rhs),
                b'%' if rhs != 0 => lhs.wrapping_rem(rhs),
                _ => return Err("division by zero".into()),
            };
        }
        Ok(lhs)
    }

    fn peek(&mut self) -> Option<u8> {
        self.offset += self.input[self.offset..]
            .bytes()
            .take_while(u8::is_ascii_whitespace)
            .count();
        self.input.as_bytes().get(self.offset).copied()
    }

    fn parse_array(vm: &'a Vm<'b>, input: &'c str) -> Exec<(u16, Vec<i32>, usize)> {
        let mut parser = Self {
            vm,
            input,
            offset: 0,
        };
        let (slot, indices) = parser.array_indices(0)?;
        Ok((slot, indices, parser.offset))
    }

    fn array_indices(&mut self, depth: u8) -> Exec<(u16, Vec<i32>)> {
        if self.peek() != Some(b'?') {
            return Err("expected an array variable".into());
        }
        self.offset += 1;
        let start = self.offset;
        self.offset += self.input[self.offset..]
            .bytes()
            .take_while(|&byte| ident_byte(byte))
            .count();
        let slot = u16::try_from(self.vm.constant(&self.input[start..self.offset])?)
            .map_err(|_| "array slot out of range")?;
        let mut indices = Vec::new();
        while self.peek() == Some(b'[') {
            if indices.len() == NumericArray::MAX_DIMENSIONS {
                return Err("too many array dimensions".into());
            }
            self.offset += 1;
            indices.push(self.expression(0, depth + 1)?);
            if self.peek() != Some(b']') {
                return Err("expected ']' after array index".into());
            }
            self.offset += 1;
        }
        if indices.is_empty() {
            return Err("array variable needs an index".into());
        }
        Ok((slot, indices))
    }

    fn parse_atom(vm: &'a Vm<'b>, input: &'c str) -> Exec<i32> {
        Self {
            vm,
            input,
            offset: 0,
        }
        .atom()
    }

    fn atom(&mut self) -> Exec<i32> {
        let start = self.offset;
        let var = self.peek() == Some(b'%');
        if var {
            self.offset += self.input[self.offset..]
                .bytes()
                .take_while(|&byte| byte == b'%')
                .count();
        }
        let tail = &self.input[self.offset..];
        self.offset += if tail.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            tail.bytes().take_while(u8::is_ascii_digit).count()
        } else {
            tail.bytes().take_while(|&byte| ident_byte(byte)).count()
        };
        let token = &self.input[start..self.offset];
        if var {
            Ok(self.vm.number(self.vm.slot(token, '%')?))
        } else {
            self.vm.constant(token)
        }
    }
}

fn image_log_key(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}
