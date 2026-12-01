// SPDX-License-Identifier: LGPL-2.1-only

use crate::Input;
use chrono::{Datelike, Local, Timelike};

pub fn local_time() -> Input {
    let now = Local::now();
    Input::LocalClock([
        now.year(),
        now.month() as i32,
        now.day() as i32,
        now.hour() as i32,
        now.minute() as i32,
        now.second() as i32,
    ])
}
