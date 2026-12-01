// SPDX-License-Identifier: LGPL-2.1-only

use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::ops::Bound::{Excluded, Unbounded};
use std::path::Path;

use fontdue::{Font, FontSettings, Metrics};
use image::{ImageFormat, ImageReader, Limits, RgbaImage};
use rnscripter::{
    Background, Button, ImageSpec, ImageTransparency as Transparency, MenuWindowStyle, Scene,
    Sprite, SpriteButton, StandingPosition, TextImageSpec,
};
use sdl2::pixels::{Color, PixelFormatEnum};
use sdl2::rect::Rect;
use sdl2::render::{BlendMode, Canvas, Texture, TextureCreator};
use sdl2::video::{Window, WindowContext};

use crate::assets::{Assets, HostResult};

#[derive(Clone, Copy)]
pub enum ButtonHit {
    Atlas(Button),
    Sprite(SpriteButton),
    Choice(i32),
}

impl ButtonHit {
    pub fn id(self) -> i32 {
        match self {
            Self::Atlas(button) => button.id,
            Self::Sprite(button) => button.id,
            Self::Choice(id) => id,
        }
    }
}

pub struct Draw<'a, 'assets> {
    creator: &'a TextureCreator<WindowContext>,
    assets: &'a Assets<'assets>,
    images: HashMap<(String, Transparency, u16), Texture<'a>>,
    glyphs: HashMap<(char, u16), Glyph<'a>>,
    text_images: HashMap<TextImageKey, Texture<'a>>,
    text_image_pixels: u32,
    font: Font,
    size: (u32, u32),
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct TextImageKey {
    text: String,
    size: [u16; 2],
    spacing: i16,
    antialias: bool,
}

struct TextStyle {
    font: u16,
    line_height: i32,
    max_width: i32,
    shadow: bool,
    menu_style: Option<MenuWindowStyle>,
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
            text_images: HashMap::new(),
            text_image_pixels: 0,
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
            let (texture, source) = self.image(path, Transparency::Copy, 0)?;
            canvas.copy(
                texture,
                source,
                Rect::new(
                    (width as i32 - source.width() as i32) / 2,
                    (height as i32 - source.height() as i32) / 2,
                    source.width(),
                    source.height(),
                ),
            )?;
        }
        let background_sprites = scene
            .sprites
            .range((Excluded(scene.standing_layer), Unbounded));
        for (_, sprite) in background_sprites
            .rev()
            .filter(|(_, sprite)| sprite.visible)
        {
            self.sprite(canvas, sprite)?;
        }
        for (&position, path) in &scene.standing {
            let (texture, source) = self.image(path, Transparency::KeyTopLeft, 0)?;
            let center = match position {
                StandingPosition::Left => width / 4,
                StandingPosition::Center => width / 2,
                StandingPosition::Right => width * 3 / 4,
            } as i32;
            let dst = Rect::new(
                center - source.width() as i32 / 2,
                height as i32 - source.height() as i32,
                source.width(),
                source.height(),
            );
            canvas.copy(texture, source, dst)?;
        }
        let draw_dialogue = scene.text_window_visible && !hide_text;
        if scene.window_behind_sprites {
            self.extended_sprites(canvas, scene)?;
            if draw_dialogue {
                self.text_window(canvas, scene)?;
            }
        }
        let foreground_sprites = scene.sprites.range(..=scene.standing_layer);
        for (_, sprite) in foreground_sprites
            .rev()
            .filter(|(_, sprite)| sprite.visible)
        {
            self.sprite(canvas, sprite)?;
        }
        if !scene.window_behind_sprites {
            self.extended_sprites(canvas, scene)?;
            if draw_dialogue {
                self.text_window(canvas, scene)?;
            }
        }
        if !hide_text {
            for button in scene.choice_buttons.values() {
                let (texture, source) =
                    self.text_image(&button.caption, button.font_size, 0, true)?;
                let color = if button.hovered { 255 } else { 204 };
                texture.set_color_mod(color, color, color);
                let [x, y] = button.position;
                let result = canvas.copy(
                    texture,
                    source,
                    Rect::new(x, y, source.width(), source.height()),
                );
                texture.set_color_mod(255, 255, 255);
                result?;
            }
        }
        Ok(())
    }

    fn extended_sprites(&mut self, canvas: &mut Canvas<Window>, scene: &Scene) -> HostResult<()> {
        for sprite in scene
            .extended_sprites
            .values()
            .rev()
            .filter(|sprite| sprite.visible)
        {
            self.sprite(canvas, sprite)?;
        }
        Ok(())
    }

    fn sprite(&mut self, canvas: &mut Canvas<Window>, sprite: &Sprite) -> HostResult<()> {
        let (texture, source, [r, g, b]) = self.sprite_image(sprite)?;
        texture.set_alpha_mod(sprite.opacity);
        texture.set_color_mod(r, g, b);
        let result = if let Some(transform) = sprite.transform {
            let [scale_x, scale_y] = transform.scale_percent;
            if scale_x == 0 || scale_y == 0 {
                texture.set_alpha_mod(255);
                texture.set_color_mod(255, 255, 255);
                return Ok(());
            }
            let dimension = |size: u32, percent: i32| {
                let result = u64::from(size) * u64::from(percent.unsigned_abs()) / 100;
                result.clamp(1, u64::from(i32::MAX as u32 / 2)) as u32
            };
            let width = dimension(source.width(), scale_x);
            let height = dimension(source.height(), scale_y);
            canvas.copy_ex(
                texture,
                source,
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
                source,
                Rect::new(sprite.x, sprite.y, source.width(), source.height()),
            )
        };
        texture.set_alpha_mod(255);
        texture.set_color_mod(255, 255, 255);
        result?;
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
                        let (texture, source) = self.image(path, Transparency::Copy, 0)?;
                        canvas.copy(
                            texture,
                            source,
                            Rect::new(left, top, source.width(), source.height()),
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
                menu_style: None,
            },
        )
    }

    pub fn hit_button(&mut self, scene: &Scene, x: i32, y: i32) -> HostResult<Option<ButtonHit>> {
        for (&id, button) in &scene.choice_buttons {
            let (_, size) = self.text_image(&button.caption, button.font_size, 0, true)?;
            let [left, top] = button.position;
            if Rect::new(left, top, size.width(), size.height()).contains_point((x, y)) {
                return Ok(Some(ButtonHit::Choice(id)));
            }
        }
        for &button in &scene.sprite_buttons {
            let Some(sprite) = scene.sprites.get(&button.sprite_slot) else {
                continue;
            };
            let (_, size, _) = self.sprite_image(sprite)?;
            let [x0, y0] = button.hit_origin.unwrap_or([sprite.x, sprite.y]);
            let rect = Rect::new(x0, y0, size.width(), size.height());
            if rect.contains_point((x, y)) {
                return Ok(Some(ButtonHit::Sprite(button)));
            }
        }
        Ok(scene
            .buttons
            .iter()
            .copied()
            .find(|button| button.contains(x, y))
            .map(ButtonHit::Atlas))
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
            let (texture, _) = self.image(path, Transparency::KeyTopLeft, 0)?;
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
                menu_style: None,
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
                    let [r, g, b] = choice.background;
                    Color::RGBA(r, g, b, 220)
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
                    shadow: choice.shadow,
                    menu_style: choice.menu_style,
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
            menu_style,
        }: TextStyle,
    ) -> HostResult<()> {
        let (horizontal_scale, spacing, bold) = menu_style.map_or((1.0, 0, false), |style| {
            let [width, height] = style.font_size.map(|size| size.clamp(1, 256) as f32);
            (width / height, style.spacing[0], style.bold)
        });
        let mut x = start_x;
        let mut y = start_y.saturating_add(i32::from(font));
        for ch in text.chars() {
            if ch == '\n' {
                x = start_x;
                y = y.saturating_add(line_height);
                continue;
            }
            let glyph = self.glyph(ch, font)?;
            let advance = ((glyph.metrics.advance_width * horizontal_scale).ceil() as i32)
                .saturating_add(spacing)
                .max(1);
            if x != start_x && x.saturating_add(advance) > start_x.saturating_add(max_width) {
                x = start_x;
                y = y.saturating_add(line_height);
            }
            if let Some(texture) = &mut glyph.texture {
                let metrics = &glyph.metrics;
                let left =
                    x.saturating_add((metrics.xmin as f32 * horizontal_scale).floor() as i32);
                let top = y.saturating_sub(metrics.ymin + metrics.height as i32);
                let glyph_width = (metrics.width as f32 * horizontal_scale).ceil() as u32;
                let area = Rect::new(left, top, glyph_width, metrics.height as u32);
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
                if bold {
                    canvas.copy(
                        texture,
                        None,
                        Rect::new(left.saturating_add(1), top, area.width(), area.height()),
                    )?;
                }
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

    fn sprite_image(&mut self, sprite: &Sprite) -> HostResult<(&mut Texture<'a>, Rect, [u8; 3])> {
        if !TextImageSpec::is_tagged(&sprite.image) {
            let (texture, rect) =
                self.image(&sprite.image, Transparency::KeyTopLeft, sprite.cell)?;
            return Ok((texture, rect, [255; 3]));
        }
        let spec = TextImageSpec::parse(&sprite.image)?;
        let size = sprite.text_font_size.or(spec.font_size).unwrap_or([24; 2]);
        let color = spec.colors[usize::from(sprite.cell).min(spec.colors.len() - 1)];
        let (texture, rect) = self.text_image(spec.text, size, spec.spacing, spec.antialias)?;
        Ok((texture, rect, color))
    }

    fn text_image(
        &mut self,
        text: &str,
        size: [u16; 2],
        spacing: i16,
        antialias: bool,
    ) -> HostResult<(&mut Texture<'a>, Rect)> {
        let key = TextImageKey {
            text: text.to_owned(),
            size: size.map(|dimension| dimension.clamp(1, 256)),
            spacing,
            antialias,
        };
        if !self.text_images.contains_key(&key) {
            let rgba = rasterize_text_image(&self.font, &key)?;
            let pixels = rgba.width() * rgba.height();
            if self.text_images.len() >= 256 || self.text_image_pixels + pixels > 16 * 1024 * 1024 {
                self.text_images.clear();
                self.text_image_pixels = 0;
            }
            let texture = make_texture(self.creator, rgba.width(), rgba.height(), &rgba)?;
            self.text_image_pixels += pixels;
            self.text_images.insert(key.clone(), texture);
        }
        let texture = self.text_images.get_mut(&key).expect("texture is cached");
        let query = texture.query();
        Ok((texture, Rect::new(0, 0, query.width, query.height)))
    }

    fn image(
        &mut self,
        raw: &str,
        default: Transparency,
        cell: u16,
    ) -> HostResult<(&mut Texture<'a>, Rect)> {
        let spec = ImageSpec::parse(raw, default)?;
        let key = (
            spec.path.replace('\\', "/").to_lowercase(),
            spec.transparency,
            spec.cells,
        );
        let texture = match self.images.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let bytes = self.assets.read(spec.path)?;
                let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
                let png = reader.format() == Some(ImageFormat::Png);
                let mut limits = Limits::default();
                limits.max_image_width = Some(4096);
                limits.max_image_height = Some(4096);
                limits.max_alloc = Some(96 * 1024 * 1024);
                reader.limits(limits);
                let image = reader.decode()?;
                let has_alpha = png || image.color().has_alpha();
                let rgba =
                    prepare_image(image.into_rgba8(), spec.transparency, spec.cells, has_alpha)?;
                let texture = make_texture(self.creator, rgba.width(), rgba.height(), &rgba)?;
                entry.insert(texture)
            }
        };
        let query = texture.query();
        let cell_width = query.width / u32::from(spec.cells);
        let x = u32::from(cell.min(spec.cells - 1)) * cell_width;
        Ok((texture, Rect::new(x as i32, 0, cell_width, query.height)))
    }
}

fn rasterize_text_image(font: &Font, key: &TextImageKey) -> HostResult<RgbaImage> {
    const LIMIT: i32 = 4096;
    let [font_width, font_height] = key.size.map(f32::from);
    let scale = font_width / font_height;
    let mut glyphs = Vec::new();
    let (mut x, mut baseline) = (0, i32::from(key.size[1]));
    let (mut left, mut top, mut right, mut bottom) = (0, 0, 1, baseline);
    for ch in key.text.chars() {
        if ch == '\n' {
            x = 0;
            baseline += i32::from(key.size[1]);
            bottom = bottom.max(baseline);
        } else {
            let metrics = font.metrics(ch, font_height);
            let glyph_x = x + (metrics.xmin as f32 * scale).floor() as i32;
            let glyph_y = baseline - metrics.ymin - metrics.height as i32;
            let width = (metrics.width as f32 * scale).ceil() as i32;
            if width > 0 && metrics.height > 0 {
                left = left.min(glyph_x);
                top = top.min(glyph_y);
                right = right.max(glyph_x + width);
                bottom = bottom.max(glyph_y + metrics.height as i32);
                glyphs.push((ch, glyph_x, glyph_y, width));
            }
            x += ((metrics.advance_width * scale).ceil() as i32 + i32::from(key.spacing)).max(1);
            right = right.max(x);
        }
        if right - left > LIMIT || bottom - top > LIMIT || glyphs.len() > LIMIT as usize {
            return Err("text image exceeds the raster size limit".into());
        }
    }
    let mut rgba = RgbaImage::new((right - left) as u32, (bottom - top) as u32);
    for (ch, x, y, width) in glyphs {
        let (metrics, mask) = font.rasterize(ch, font_height);
        for row in 0..metrics.height {
            for col in 0..width as usize {
                let coverage = mask[row * metrics.width + col * metrics.width / width as usize];
                let coverage = if key.antialias {
                    coverage
                } else {
                    u8::from(coverage >= 128) * 255
                };
                if coverage == 0 {
                    continue;
                }
                let target = rgba.get_pixel_mut(
                    (x - left) as u32 + col as u32,
                    (y - top) as u32 + row as u32,
                );
                let alpha = u16::from(coverage)
                    + u16::from(target.0[3]) * (255 - u16::from(coverage)) / 255;
                *target = image::Rgba([255, 255, 255, alpha as u8]);
            }
        }
    }
    Ok(rgba)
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

fn prepare_image(
    mut image: RgbaImage,
    mode: Transparency,
    cells: u16,
    has_alpha: bool,
) -> HostResult<RgbaImage> {
    let cells = u32::from(cells);
    let cell_width = image.width() / cells;
    if cell_width == 0 || image.height() == 0 {
        return Err("image is too small for its cell count".into());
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
                pixel.0[3] = if pixel.0[..3] == key[..3] { 0 } else { 255 };
            }
        }
        Transparency::Alpha if !has_alpha => {
            let half = cell_width / 2;
            if half == 0 {
                return Err("image cell has no room for its alpha mask".into());
            }
            return Ok(RgbaImage::from_fn(half * cells, image.height(), |x, y| {
                let source_x = x / half * cell_width + x % half;
                let mut color = *image.get_pixel(source_x, y);
                color.0[3] = 255 - image.get_pixel(source_x + half, y).0[0];
                color
            }));
        }
        Transparency::Alpha => {}
    }
    Ok(image)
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
    background: [u8; 3],
    shadow: bool,
    menu_style: Option<MenuWindowStyle>,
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
            background: [12, 20, 30],
            shadow: true,
            menu_style: None,
        }
    }

    pub fn menu(
        (width, height): (u32, u32),
        count: usize,
        body: bool,
        style: Option<MenuWindowStyle>,
    ) -> Self {
        let max_height = (height / (count as u32 + 2)).max(12);
        let row_height = style.map_or(max_height.min(42), |style| {
            style.font_size[1]
                .saturating_add(style.spacing[1])
                .saturating_add(6)
                .clamp(12, max_height as i32) as u32
        });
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
            font: style.map_or((row_height * 3 / 5) as u16, |style| {
                style.font_size[1].clamp(8, (row_height - 4) as i32) as u16
            }),
            script_positioned: false,
            background: style.map_or([12, 20, 30], |style| style.color),
            shadow: style.is_none_or(|style| style.shadow),
            menu_style: style,
        }
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.rows.iter().position(|r| r.contains_point((x, y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_cell_has_its_own_legacy_alpha_mask() {
        let row = [
            [255, 0, 0, 255],
            [0, 0, 0, 255],
            [0, 255, 0, 255],
            [128, 128, 128, 255],
            [0, 0, 255, 255],
            [255, 255, 255, 255],
        ];
        let sheet = RgbaImage::from_raw(6, 1, row.into_iter().flatten().collect()).unwrap();
        let rgba = prepare_image(sheet, Transparency::Alpha, 3, false).unwrap();
        assert_eq!(rgba.dimensions(), (3, 1));
        assert_eq!(
            rgba.into_raw(),
            [255, 0, 0, 255, 0, 255, 0, 127, 0, 0, 255, 0]
        );
    }
}
