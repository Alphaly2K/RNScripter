// SPDX-License-Identifier: LGPL-2.1-only

//! A platform independent NScripter interpreter. The caller owns the clock,
//! asset reads, input dispatch, audio playback, and presentation.

#![forbid(unsafe_code)]

mod nsa;
mod script;
mod vm;

pub use nsa::{NsaArchive, NsaError};
pub use script::{Program, ScriptEncoding, ScriptError, ScriptFormat, TextWait};
pub use vm::{
    AudioEvent, Background, Effect, Input, Scene, Sprite, StandingPosition, TextWindow, Vm,
    VmError, Yield,
};
