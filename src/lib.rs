// SPDX-License-Identifier: LGPL-2.1-only

//! A platform independent NScripter interpreter. The caller owns the clock,
//! asset reads, input dispatch, audio playback, and presentation.

#![forbid(unsafe_code)]

#[cfg(feature = "image-decoding")]
mod decode_image;
pub mod host_effects;
#[cfg(feature = "desktop-io")]
extern crate self as rnscripter;
#[cfg(feature = "desktop-io")]
#[path = "host_assets.rs"]
pub mod host_io;
pub mod host_menu;
mod image;
mod nsa;
mod script;
mod script_bundle;
mod vm;

#[cfg(feature = "image-decoding")]
pub use decode_image::{decode_image, decode_rule_mask};
pub use image::{ImageSpec, ImageTransparency, TextImageSpec};
pub use nsa::{Ns2Archive, NsaArchive, NsaError, SarArchive};
pub use script::{Program, ScriptEncoding, ScriptError, ScriptFormat, TextWait};
pub use script_bundle::{ScriptBundleError, is_numbered_script_entry, read_script_bundle};
pub use vm::{
    AudioBus, AudioEvent, Background, Bar, Button, ButtonKey, ClickMode, DialogueGlyph,
    DialogueLink, Effect, Input, LayerEffect, MAX_SCREENSHOT_DIMENSION, MenuBarAction,
    MenuBarEntry, MenuItem, MenuSelectColors, MenuSound, MenuWindowStyle, MultilineTextStyle,
    NegativeFilter, OldMovieSettings, SaveError, SaveMenu, Scene, SceneFilter, ScreenBlit, Shake,
    ShakeAxis, Sprite, SpriteButton, SpriteTransform, StandingPosition, SystemRequest,
    TextChoiceButton, TextDirection, TextSpeed, TextSpriteFont, TextSpriteMetrics, TextWindow, Vm,
    VmError, Yield,
};
