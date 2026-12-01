// SPDX-License-Identifier: LGPL-2.1-only

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageTransparency {
    Copy,
    KeyTopLeft,
    KeyTopRight,
    Alpha,
}

/// Asset name and layout for an NScripter image. Cells are arranged left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageSpec<'a> {
    pub path: &'a str,
    pub transparency: ImageTransparency,
    pub cells: u16,
}

impl<'a> ImageSpec<'a> {
    pub fn parse(raw: &'a str, default: ImageTransparency) -> Result<Self, String> {
        let Some(tagged) = raw.strip_prefix(':') else {
            return Ok(Self {
                path: raw,
                transparency: default,
                cells: 1,
            });
        };
        let (tag, path) = tagged.split_once(';').ok_or("invalid tagged image name")?;
        let (mode, layout) = tag.trim().split_once('/').unwrap_or((tag.trim(), ""));
        let transparency = match mode {
            "" => default,
            "a" => ImageTransparency::Alpha,
            "l" => ImageTransparency::KeyTopLeft,
            "r" => ImageTransparency::KeyTopRight,
            "c" => ImageTransparency::Copy,
            _ => return Err(format!("unsupported image transparency {mode:?}")),
        };
        let cells = if tag.contains('/') {
            let (count, timing) = layout.split_once(',').unwrap_or((layout, ""));
            let cells: u16 = count
                .trim()
                .parse()
                .map_err(|_| "invalid image cell count")?;
            if cells == 0 {
                return Err("image needs at least one cell".into());
            }
            if !timing.is_empty() && !timing.trim_end().ends_with(",3") {
                return Err("automatic image animation is unsupported".into());
            }
            cells
        } else {
            1
        };
        Ok(Self {
            path,
            transparency,
            cells,
        })
    }
}
