// SPDX-License-Identifier: LGPL-2.1-only

use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::Path;

use fontdue::{Font, FontSettings, Metrics};
use image::{ImageReader, Limits, RgbaImage};
use rnscripter::{Background, Button, Scene, StandingPosition};
use sdl2::pixels::{Color, PixelFormatEnum};
use sdl2::rect::Rect;
use sdl2::render::{BlendMode, Canvas, Texture, TextureCreator};
use sdl2::video::{Window, WindowContext};

use crate::assets::{Assets, HostResult};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Transparency {
    Copy,
    KeyTopLeft,
    KeyTopRight,
    Alpha,
}

pub struct Draw<'a, 'assets> {
    creator: &'a TextureCreator<WindowContext>,
    assets: &'a Assets<'assets>,
    images: HashMap<(String, Transparency), Texture<'a>>,
    glyphs: HashMap<(char, u16), Glyph<'a>>,
    font: Font,
    size: (u32, u32),
}

struct TextStyle {
    font: u16,
    line_height: i32,
    max_width: i32,
    shadow: bool,
}

struct Glyph<'a> {
    metrics: Metrics,
    texture: Option<Texture<'a>>,
}

impl<'a, 'assets> Draw<'a, 'assets> {
    pub fn new(
        creator: &'a TextureCreator<WindowContext>,
        assets: &'a Assets<'assets>,
        font: Option<&Path>,
        size: (u32, u32),
    ) -> HostResult<Self> {
        Ok(Self {
            creator,
            assets,
            images: HashMap::new(),
            glyphs: HashMap::new(),
            font: Font::from_bytes(load_font(assets, font)?, FontSettings::default())?,
            size,
        })
    }

    pub fn scene(
        &mut self,
        canvas: &mut Canvas<Window>,
        scene: &Scene,
        hide_text: bool,
    ) -> HostResult<()> {
        let (width, height) = self.size;
        let clear = match &scene.background {
            Background::Color([r, g, b]) => Color::RGB(*r, *g, *b),
            Background::Image(_) => Color::BLACK,
        };
        canvas.set_draw_color(clear);
        canvas.clear();
        if let Background::Image(path) = &scene.background {
            let texture = self.image(path, Transparency::Copy)?;
            let query = texture.query();
            canvas.copy(
                texture,
                None,
                Rect::new(
                    (width as i32 - query.width as i32) / 2,
                    (height as i32 - query.height as i32) / 2,
                    query.width,
                    query.height,
                ),
            )?;
        }
        for (&position, path) in &scene.standing {
            let texture = self.image(path, Transparency::KeyTopLeft)?;
            let query = texture.query();
            let center = match position {
                StandingPosition::Left => width / 4,
                StandingPosition::Center => width / 2,
                StandingPosition::Right => width * 3 / 4,
            } as i32;
            let dst = Rect::new(
                center - query.width as i32 / 2,
                height as i32 - query.height as i32,
                query.width,
                query.height,
            );
            canvas.copy(texture, None, dst)?;
        }
        for sprite in scene
            .sprites
            .values()
            .rev()
            .chain(scene.extended_sprites.values().rev())
            .filter(|sprite| sprite.visible)
        {
            let texture = self.image(&sprite.image, Transparency::KeyTopLeft)?;
            let query = texture.query();
            texture.set_alpha_mod(sprite.opacity);
            let result = if let Some(transform) = sprite.transform {
                let [scale_x, scale_y] = transform.scale_percent;
                if scale_x == 0 || scale_y == 0 {
                    texture.set_alpha_mod(255);
                    continue;
                }
                let dimension = |size: u32, percent: i32| {
                    let result = u64::from(size) * u64::from(percent.unsigned_abs()) / 100;
                    result.clamp(1, u64::from(i32::MAX as u32 / 2)) as u32
                };
                let width = dimension(query.width, scale_x);
                let height = dimension(query.height, scale_y);
                canvas.copy_ex(
                    texture,
                    None,
                    Rect::new(
                        sprite.x.saturating_sub(width as i32 / 2),
                        sprite.y.saturating_sub(height as i32 / 2),
                        width,
                        height,
                    ),
                    -f64::from(transform.angle_degrees_ccw % 360),
                    None,
                    scale_x < 0,
                    scale_y < 0,
                )
            } else {
                canvas.copy(
                    texture,
                    None,
                    Rect::new(sprite.x, sprite.y, query.width, query.height),
                )
            };
            texture.set_alpha_mod(255);
            result?;
        }
        if scene.text_window_visible && !hide_text {
            self.text_window(canvas, scene)?;
        }
        Ok(())
    }

    fn text_window(&mut self, canvas: &mut Canvas<Window>, scene: &Scene) -> HostResult<()> {
        let (width, height) = self.size;
        let (origin, font, line_height, max_width, shadow) =
            if let Some(window) = &scene.text_window {
                let [left, top, right, bottom] = window.bounds;
                match &window.surface {
                    Background::Color([r, g, b]) => {
                        let rect = Rect::new(
                            left,
                            top,
                            right.saturating_sub(left).saturating_add(1).max(1) as u32,
                            bottom.saturating_sub(top).saturating_add(1).max(1) as u32,
                        );
                        if [*r, *g, *b] != [255, 255, 255] {
                            canvas.set_draw_color(Color::RGBA(*r, *g, *b, 104));
                            canvas.fill_rect(rect)?;
                        }
                    }
                    Background::Image(path) => {
                        let texture = self.image(path, Transparency::Copy)?;
                        let query = texture.query();
                        canvas.copy(
                            texture,
                            None,
                            Rect::new(left, top, query.width, query.height),
                        )?;
                    }
                }
                let font = window.font_size[1].clamp(8, 128) as u16;
                let spacing = window.font_size[0].saturating_add(window.spacing[0]).max(1);
                let max_width = window.grid[0]
                    .saturating_mul(spacing)
                    .clamp(1, width as i32);
                let line_height = (i32::from(font).saturating_add(window.spacing[1])).clamp(8, 256);
                (window.origin, font, line_height, max_width, window.shadow)
            } else {
                let panel = Rect::new(
                    16,
                    height.saturating_sub(140) as i32,
                    width.saturating_sub(32).max(1),
                    124,
                );
                canvas.set_draw_color(Color::RGBA(10, 16, 24, 212));
                canvas.fill_rect(panel)?;
                (
                    [32, panel.y + 12],
                    23,
                    30,
                    width.saturating_sub(64) as i32,
                    true,
                )
            };
        self.text(
            canvas,
            &scene.text,
            origin,
            TextStyle {
                font,
                line_height,
                max_width,
                shadow,
            },
        )
    }

    pub fn button(
        &mut self,
        canvas: &mut Canvas<Window>,
        scene: &Scene,
        button: Button,
    ) -> HostResult<()> {
        if let Some(path) = &scene.button_atlas {
            let [x, y, width, height] = button.rect;
            let [sx, sy] = button.source;
            let texture = self.image(path, Transparency::KeyTopLeft)?;
            let source = Rect::new(sx, sy, width as u32, height as u32);
            canvas.copy(
                texture,
                source,
                Rect::new(x, y, width as u32, height as u32),
            )?;
        }
        Ok(())
    }

    pub fn history(&mut self, canvas: &mut Canvas<Window>, page: &str) -> HostResult<()> {
        let (width, height) = self.size;
        let margin = (width / 16) as i32;
        let font = (height / 24).clamp(12, 22) as u16;
        canvas.set_clip_rect(Rect::new(0, 0, width, height * 2 / 3));
        let result = self.text(
            canvas,
            page,
            [margin, margin],
            TextStyle {
                font,
                line_height: i32::from(font) + 6,
                max_width: width as i32 - 2 * margin,
                shadow: true,
            },
        );
        canvas.set_clip_rect(None);
        result
    }

    pub fn choices(
        &mut self,
        canvas: &mut Canvas<Window>,
        choice: &ChoiceLayout,
        options: &[String],
        selected: usize,
    ) -> HostResult<()> {
        for (index, (option, area)) in options.iter().zip(&choice.rows).enumerate() {
            let active = index == selected;
            if !choice.script_positioned || active {
                canvas.set_draw_color(if active {
                    Color::RGBA(46, 79, 100, 224)
                } else {
                    Color::RGBA(12, 20, 30, 220)
                });
                canvas.fill_rect(*area)?;
            }
            self.text(
                canvas,
                option,
                [area.x + 8, area.y + 2],
                TextStyle {
                    font: choice.font,
                    line_height: area.height() as i32,
                    max_width: (area.width() as i32 - 16).max(1),
                    shadow: true,
                },
            )?;
        }
        Ok(())
    }

    fn text(
        &mut self,
        canvas: &mut Canvas<Window>,
        text: &str,
        [start_x, start_y]: [i32; 2],
        TextStyle {
            font,
            line_height,
            max_width,
            shadow,
        }: TextStyle,
    ) -> HostResult<()> {
        let mut x = start_x;
        let mut y = start_y.saturating_add(i32::from(font));
        for ch in text.chars() {
            if ch == '\n' {
                x = start_x;
                y = y.saturating_add(line_height);
                continue;
            }
            let glyph = self.glyph(ch, font)?;
            let advance = glyph.metrics.advance_width.ceil() as i32;
            if x != start_x && x.saturating_add(advance) > start_x.saturating_add(max_width) {
                x = start_x;
                y = y.saturating_add(line_height);
            }
            if let Some(texture) = &mut glyph.texture {
                let metrics = &glyph.metrics;
                let left = x.saturating_add(metrics.xmin);
                let top = y.saturating_sub(metrics.ymin + metrics.height as i32);
                let area = Rect::new(left, top, metrics.width as u32, metrics.height as u32);
                if shadow {
                    texture.set_color_mod(20, 17, 18);
                    canvas.copy(
                        texture,
                        None,
                        Rect::new(
                            left.saturating_add(1),
                            top.saturating_add(2),
                            area.width(),
                            area.height(),
                        ),
                    )?;
                    texture.set_color_mod(255, 255, 255);
                }
                canvas.copy(texture, None, area)?;
            }
            x = x.saturating_add(advance);
        }
        Ok(())
    }

    fn glyph(&mut self, ch: char, size: u16) -> HostResult<&mut Glyph<'a>> {
        if self.glyphs.len() >= 4096 && !self.glyphs.contains_key(&(ch, size)) {
            self.glyphs.clear();
        }
        match self.glyphs.entry((ch, size)) {
            std::collections::hash_map::Entry::Occupied(entry) => Ok(entry.into_mut()),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let (metrics, coverage) = self.font.rasterize(ch, f32::from(size));
                let texture = if metrics.width > 0 && metrics.height > 0 {
                    let pixels: Vec<_> = coverage
                        .iter()
                        .flat_map(|&alpha| [255, 255, 255, alpha])
                        .collect();
                    Some(make_texture(
                        self.creator,
                        metrics.width as u32,
                        metrics.height as u32,
                        &pixels,
                    )?)
                } else {
                    None
                };
                Ok(entry.insert(Glyph { metrics, texture }))
            }
        }
    }

    fn image(&mut self, raw: &str, default: Transparency) -> HostResult<&mut Texture<'a>> {
        let (path, mode) = image_spec(raw, default)?;
        let key = (path.replace('\\', "/").to_lowercase(), mode);
        match self.images.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => Ok(entry.into_mut()),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let bytes = self.assets.read(path)?;
                let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
                let mut limits = Limits::default();
                limits.max_image_width = Some(4096);
                limits.max_image_height = Some(4096);
                limits.max_alloc = Some(96 * 1024 * 1024);
                reader.limits(limits);
                let rgba = reader.decode()?.into_rgba8();
                let rgba = prepare_image(rgba, mode);
                let texture = make_texture(self.creator, rgba.width(), rgba.height(), &rgba)?;
                Ok(entry.insert(texture))
            }
        }
    }
}

fn make_texture<'a>(
    creator: &'a TextureCreator<WindowContext>,
    width: u32,
    height: u32,
    pixels: &[u8],
) -> HostResult<Texture<'a>> {
    let mut texture = creator.create_texture_static(PixelFormatEnum::RGBA32, width, height)?;
    texture.update(None, pixels, width as usize * 4)?;
    texture.set_blend_mode(BlendMode::Blend);
    Ok(texture)
}

fn image_spec(raw: &str, default: Transparency) -> HostResult<(&str, Transparency)> {
    if !raw.starts_with(':') {
        return Ok((raw, default));
    }
    let (mode, path) = raw[1..]
        .split_once(';')
        .ok_or("invalid tagged image name")?;
    let mode = match mode {
        "a" => Transparency::Alpha,
        "l" => Transparency::KeyTopLeft,
        "r" => Transparency::KeyTopRight,
        "c" => Transparency::Copy,
        _ => return Err(format!("unsupported image tag {mode:?}").into()),
    };
    Ok((path, mode))
}

fn prepare_image(mut image: RgbaImage, mode: Transparency) -> RgbaImage {
    if image.is_empty() {
        return image;
    }
    match mode {
        Transparency::Copy => {
            for pixel in image.pixels_mut() {
                pixel.0[3] = 255;
            }
        }
        Transparency::KeyTopLeft | Transparency::KeyTopRight => {
            let x = if mode == Transparency::KeyTopLeft {
                0
            } else {
                image.width() - 1
            };
            let key = image.get_pixel(x, 0).0;
            for pixel in image.pixels_mut() {
                if pixel.0[..3] == key[..3] {
                    pixel.0[3] = 0;
                }
            }
        }
        Transparency::Alpha
            if image.width().is_multiple_of(2) && image.pixels().all(|p| p.0[3] == 255) =>
        {
            let half = image.width() / 2;
            return RgbaImage::from_fn(half, image.height(), |x, y| {
                let mut color = *image.get_pixel(x, y);
                color.0[3] = 255 - image.get_pixel(x + half, y).0[0];
                color
            });
        }
        Transparency::Alpha => {}
    }
    image
}

fn load_font(assets: &Assets<'_>, requested: Option<&Path>) -> HostResult<Vec<u8>> {
    if let Some(path) = requested {
        return Ok(fs::read(path)?);
    }
    if let Ok(font) = assets.read("default.ttf") {
        return Ok(font.into_owned());
    }
    let candidates = [
        "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "C:/Windows/Fonts/meiryo.ttc",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "C:/Windows/Fonts/arial.ttf",
    ];
    for path in candidates {
        if let Ok(font) = fs::read(path) {
            return Ok(font);
        }
    }
    Err("provide a TrueType font with --font or put default.ttf in the game folder".into())
}

pub struct ChoiceLayout {
    pub rows: Vec<Rect>,
    font: u16,
    script_positioned: bool,
}

impl ChoiceLayout {
    pub fn new(scene: &Scene, size: (u32, u32), count: usize) -> Self {
        let (width, height) = size;
        let script_positioned = scene.text_window.is_some();
        let (x, y, font, row_height, row_width) = if let Some(window) = &scene.text_window {
            let font = window.font_size[1].clamp(8, 128) as u16;
            let row_height = (i32::from(font).saturating_add(window.spacing[1])).clamp(12, 256);
            let col_width = window.font_size[0].saturating_add(window.spacing[0]).max(1);
            let x = window.origin[0].saturating_add(col_width.saturating_mul(scene.text_cursor[0]));
            let y =
                window.origin[1].saturating_add(row_height.saturating_mul(scene.text_cursor[1]));
            (
                x,
                y,
                font,
                row_height,
                width as i32 - x.clamp(0, width as i32 - 1),
            )
        } else {
            (
                width as i32 / 6,
                height as i32 / 3,
                23,
                36,
                width as i32 * 2 / 3,
            )
        };
        let x = x.clamp(0, width.saturating_sub(1) as i32);
        let y = y.clamp(0, height.saturating_sub(row_height as u32) as i32);
        let row_width = row_width.clamp(1, width as i32 - x);
        let rows = (0..count)
            .map(|index| {
                Rect::new(
                    x,
                    y.saturating_add((index as i32).saturating_mul(row_height)),
                    row_width as u32,
                    row_height as u32,
                )
            })
            .collect();
        Self {
            rows,
            font,
            script_positioned,
        }
    }

    pub fn menu((width, height): (u32, u32), count: usize, body: bool) -> Self {
        let row_height = (height / (count as u32 + 2)).clamp(12, 42);
        let row_width = (width * 2 / 3).min(460);
        let room = height.saturating_sub(row_height * count as u32);
        let top = if body {
            room.saturating_sub(8)
        } else {
            room / 2
        };
        let rows = (0..count)
            .map(|index| {
                Rect::new(
                    ((width - row_width) / 2) as i32,
                    (top + index as u32 * row_height) as i32,
                    row_width,
                    row_height - 2,
                )
            })
            .collect();
        Self {
            rows,
            font: (row_height * 3 / 5) as u16,
            script_positioned: false,
        }
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.rows.iter().position(|r| r.contains_point((x, y)))
    }
}
