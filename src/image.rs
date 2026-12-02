// SPDX-License-Identifier: LGPL-2.1-only

use serde::{Deserialize, Serialize};

use crate::script::strip_display_marker;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImageTransparency {
    Copy,
    #[default]
    KeyTopLeft,
    KeyTopRight,
    Alpha,
}

impl ImageTransparency {
    pub(crate) fn resolve_default(self, image: String) -> String {
        if image.is_empty() {
            return image;
        }
        let tag = match self {
            // The published sprite and portrait contract already defaults to left-up.
            Self::KeyTopLeft => return image,
            Self::Copy => 'c',
            Self::KeyTopRight => 'r',
            Self::Alpha => 'a',
        };
        if let Some(tagged) = image.strip_prefix(':') {
            let tagged = tagged.trim_start();
            if tagged.starts_with(['/', ';']) {
                return format!(":{tag}{tagged}");
            }
            image
        } else {
            format!(":{tag};{image}")
        }
    }
}

/// Asset name and layout for an NScripter image. Cells are arranged left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageSpec<'a> {
    pub path: &'a str,
    pub transparency: ImageTransparency,
    pub cells: u16,
    pub(crate) timing: Option<&'a str>,
}

impl<'a> ImageSpec<'a> {
    pub fn parse(raw: &'a str, default: ImageTransparency) -> Result<Self, String> {
        let Some(tagged) = raw.strip_prefix(':') else {
            return Ok(Self {
                path: raw,
                transparency: default,
                cells: 1,
                timing: None,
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
        let (cells, timing) = if tag.contains('/') {
            let (count, timing) = layout
                .split_once(',')
                .map_or((layout, None), |(count, timing)| (count, Some(timing)));
            let cells: u16 = count
                .trim()
                .parse()
                .map_err(|_| "invalid image cell count")?;
            if cells == 0 {
                return Err("image needs at least one cell".into());
            }
            (cells, timing)
        } else {
            (1, None)
        };
        Ok(Self {
            path,
            transparency,
            cells,
            timing,
        })
    }
}

/// A text image has one cell per color, using the same glyph layout in each cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextImageSpec<'a> {
    pub text: &'a str,
    pub colors: Vec<[u8; 3]>,
    pub font_size: Option<[u16; 2]>,
    pub spacing: i16,
    pub antialias: bool,
}

impl<'a> TextImageSpec<'a> {
    pub fn is_tagged(raw: &str) -> bool {
        raw.strip_prefix(':')
            .is_some_and(|raw| raw.trim_ascii_start().starts_with('s'))
    }

    pub fn parse(raw: &'a str) -> Result<Self, String> {
        let tagged = raw
            .strip_prefix(':')
            .and_then(|raw| raw.trim_ascii_start().strip_prefix('s'))
            .ok_or("expected a text image")?;
        let first = tagged
            .find('#')
            .ok_or("text image needs at least one color")?;
        let options = tagged[..first].trim();
        let options = options.strip_suffix(';').unwrap_or(options).trim_end();
        let (font_size, spacing, antialias) = if options.is_empty() {
            (None, 0, true)
        } else {
            let options = options
                .strip_prefix('/')
                .ok_or("invalid text image font options")?;
            let options: Vec<i32> = options
                .split(',')
                .map(|value| value.trim().parse())
                .collect::<Result<_, _>>()
                .map_err(|_| "invalid text image font options")?;
            match options.as_slice() {
                [width, height, tail @ ..]
                    if tail.len() <= 2
                        && (1..=256).contains(width)
                        && (1..=256).contains(height) =>
                {
                    let spacing = i16::try_from(tail.first().copied().unwrap_or_default())
                        .map_err(|_| "text image spacing is out of range")?;
                    (
                        Some([*width as u16, *height as u16]),
                        spacing,
                        tail.get(1) != Some(&1),
                    )
                }
                _ => return Err("invalid text image font dimensions".into()),
            }
        };
        let mut text = &tagged[first..];
        let mut colors = Vec::new();
        while let Some(hex) = text.strip_prefix('#').and_then(|text| text.get(..6))
            && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            let rgb = u32::from_str_radix(hex, 16).map_err(|_| "invalid text image color")?;
            let [_, r, g, b] = rgb.to_be_bytes();
            colors.push([r, g, b]);
            text = &text[7..];
        }
        if colors.is_empty() || colors.len() > usize::from(u16::MAX) {
            return Err("invalid text image color count".into());
        }
        Ok(Self {
            text: strip_display_marker(text),
            colors,
            font_size,
            spacing,
            antialias,
        })
    }
}
