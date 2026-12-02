// SPDX-License-Identifier: LGPL-2.1-only

use std::collections::{HashMap, HashSet};
use std::fs;
use std::ops::Bound::{Excluded, Unbounded};
use std::path::Path;

use fontdb::{Database, Family, Query};
use fontdue::{Font, FontSettings, Metrics};
use image::{GrayImage, RgbaImage};
use rnscripter::{
    Background, Button, ImageSpec, ImageTransparency as Transparency, LayerEffect, MenuWindowStyle,
    Scene, SceneFilter, ScreenBlit, Sprite, SpriteButton, StandingPosition, TextDirection,
    TextImageSpec, TextWindow, decode_image,
    host_effects::{filter_rgb, old_movie_frame, old_movie_grain},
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
    Dialogue(i32),
}

impl ButtonHit {
    pub fn id(self) -> i32 {
        match self {
            Self::Atlas(button) => button.id,
            Self::Sprite(button) => button.id,
            Self::Choice(id) | Self::Dialogue(id) => id,
        }
    }
}

type ImageKey = (String, Transparency, u16);

struct TextImage<'a> {
    texture: Texture<'a>,
    alpha: GrayImage,
}

pub struct Draw<'a> {
    creator: &'a TextureCreator<WindowContext>,
    assets: &'a Assets,
    images: HashMap<ImageKey, Texture<'a>>,
    alpha_masks: HashMap<ImageKey, GrayImage>,
    glyphs: HashMap<(char, u16, Option<usize>), Glyph<'a>>,
    text_images: HashMap<TextImageKey, TextImage<'a>>,
    text_image_pixels: u32,
    font: Font,
    script_fonts: Vec<Font>,
    system_fonts: Option<Database>,
    font_override: bool,
    player_font: Option<Font>,
    dialogue_font: Option<usize>,
    shadow_offset: [i32; 2],
    script_font_ids: HashMap<String, Option<usize>>,
    filtered_frame: Option<Texture<'a>>,
    next_layer_update: Option<u64>,
    blit_sources: HashMap<ImageKey, RgbaImage>,
    size: (u32, u32),
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct TextImageKey {
    text: String,
    size: [u16; 2],
    spacing: [i32; 2],
    antialias: bool,
    direction: TextDirection,
    grid: Option<[i32; 2]>,
    font: Option<usize>,
    bold: bool,
    shadow: bool,
}

struct TextStyle {
    font: u16,
    color: [u8; 3],
    line_height: i32,
    max_width: i32,
    shadow: bool,
    menu_style: Option<MenuWindowStyle>,
}

#[derive(Clone, Copy)]
struct WindowGlyphStyle {
    font_size: [i32; 2],
    color: [u8; 3],
    direction: TextDirection,
    shadow: bool,
    bold: bool,
}

struct Glyph<'a> {
    metrics: Metrics,
    texture: Option<Texture<'a>>,
}

impl<'a> Draw<'a> {
    pub fn new(
        creator: &'a TextureCreator<WindowContext>,
        assets: &'a Assets,
        font: Option<&Path>,
        size: (u32, u32),
    ) -> HostResult<Self> {
        Ok(Self {
            creator,
            assets,
            images: HashMap::new(),
            alpha_masks: HashMap::new(),
            glyphs: HashMap::new(),
            text_images: HashMap::new(),
            text_image_pixels: 0,
            font: Font::from_bytes(load_font(assets, font)?, FontSettings::default())?,
            script_fonts: Vec::new(),
            system_fonts: None,
            font_override: font.is_some(),
            player_font: None,
            dialogue_font: None,
            shadow_offset: [1, 2],
            script_font_ids: HashMap::new(),
            filtered_frame: None,
            next_layer_update: None,
            blit_sources: HashMap::new(),
            size,
        })
    }

    pub fn clear_asset_cache(&mut self) {
        self.images.clear();
        self.blit_sources.clear();
        self.alpha_masks.clear();
        self.glyphs.clear();
        self.script_fonts.clear();
        self.script_font_ids.clear();
        self.dialogue_font = None;
        self.text_images.clear();
        self.text_image_pixels = 0;
    }

    fn sync_text_style(&mut self, scene: &Scene) {
        self.dialogue_font = if self.font_override || self.player_font.is_some() {
            None
        } else {
            scene
                .dialogue_font
                .as_deref()
                .and_then(|name| self.script_font_id(name))
        };
        self.shadow_offset = scene.text_shadow_offset;
    }

    pub fn scene(
        &mut self,
        canvas: &mut Canvas<Window>,
        scene: &Scene,
        hide_text: bool,
        now_ms: u64,
    ) -> HostResult<()> {
        self.sync_text_style(scene);
        self.next_layer_update = None;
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
            .filter(|(_, sprite)| !scene.sprites_hidden && sprite.visible)
        {
            self.scene_sprite(canvas, scene, sprite, now_ms)?;
        }
        for (position, path) in scene.standing_back_to_front() {
            let opacity = scene.standing_opacity(position);
            if opacity == 0 {
                continue;
            }
            let (texture, source) = self.image(
                path,
                Transparency::KeyTopLeft,
                scene.standing_cell(position),
            )?;
            let center = match position {
                StandingPosition::Left => width / 4,
                StandingPosition::Center => width / 2,
                StandingPosition::Right => width * 3 / 4,
            } as i32;
            let dst = Rect::new(
                center - source.width() as i32 / 2,
                scene
                    .standing_baseline(position)
                    .unwrap_or(height as i32)
                    .saturating_sub(source.height() as i32),
                source.width(),
                source.height(),
            );
            texture.set_alpha_mod(opacity);
            let result = canvas.copy(texture, source, dst);
            texture.set_alpha_mod(255);
            result?;
        }
        let draw_dialogue = scene.text_window_visible && !hide_text;
        if scene.window_behind_sprites {
            self.apply_scene_filter(canvas, scene.filter)?;
            self.extended_sprites(canvas, scene, now_ms)?;
            if draw_dialogue {
                self.text_window(canvas, scene)?;
            }
        }
        let foreground_sprites = scene.sprites.range(..=scene.standing_layer);
        for (_, sprite) in foreground_sprites
            .rev()
            .filter(|(_, sprite)| !scene.sprites_hidden && sprite.visible)
        {
            self.scene_sprite(canvas, scene, sprite, now_ms)?;
        }
        if !scene.window_behind_sprites {
            self.extended_sprites(canvas, scene, now_ms)?;
            self.apply_scene_filter(canvas, scene.filter)?;
        }
        for bar in scene.bars.values() {
            let [x, y, width, height] = bar.rect;
            if width > 0 && height > 0 {
                let [r, g, b] = bar.color;
                canvas.set_draw_color(Color::RGB(r, g, b));
                canvas.fill_rect(Rect::new(x, y, width as u32, height as u32))?;
            }
        }
        for display in scene.number_displays.values() {
            self.scene_sprite(canvas, scene, display, now_ms)?;
        }
        if !scene.window_behind_sprites && draw_dialogue {
            self.text_window(canvas, scene)?;
        }
        if !hide_text {
            for button in scene.choice_buttons.values() {
                let (texture, source) = self.text_image(
                    button.presentation_caption(),
                    button.font_size,
                    0,
                    true,
                    button.direction,
                )?;
                let [r, g, b] = button.label_color();
                texture.set_color_mod(r, g, b);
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
        self.screen_blits(canvas, &scene.screen_blits)?;
        Ok(())
    }

    fn screen_blits(
        &mut self,
        canvas: &mut Canvas<Window>,
        blits: &[ScreenBlit],
    ) -> HostResult<()> {
        let size = self.size;
        let mut covered = HashSet::new();
        let mut visible = Vec::new();
        // A scrolling strip can replace the same destination many times before a scene update.
        for blit in blits.iter().rev() {
            let Some(area) = blit_rect(blit.destination, size) else {
                continue;
            };
            if covered.contains(&area) {
                continue;
            }
            let [_, _, dw, dh] = blit.destination;
            let [_, _, sw, sh] = blit.source;
            if dw == sw && dh == sh && dw > 0 && dh > 0 {
                let (texture, _) = self.image(&blit.image, Transparency::Copy, 0)?;
                let atlas = texture.query();
                if let Some((source, destination)) =
                    clip_atlas_copy(blit, area, (atlas.width, atlas.height))
                {
                    if destination == area {
                        covered.insert(area);
                    }
                    visible.push((blit, Some(source), destination));
                }
            } else {
                covered.insert(area);
                visible.push((blit, None, area));
            }
        }
        for (blit, source, destination) in visible.into_iter().rev() {
            if let Some(source) = source {
                let (texture, _) = self.image(&blit.image, Transparency::Copy, 0)?;
                let blend = texture.blend_mode();
                texture.set_blend_mode(BlendMode::None);
                let result = canvas.copy(texture, source, destination);
                texture.set_blend_mode(blend);
                result?;
            } else {
                self.scaled_blit(canvas, blit, destination)?;
            }
        }
        Ok(())
    }

    fn scaled_blit(
        &mut self,
        canvas: &mut Canvas<Window>,
        blit: &ScreenBlit,
        destination: Rect,
    ) -> HostResult<()> {
        let spec = ImageSpec::parse(&blit.image, Transparency::Copy)?;
        let key = image_key(spec);
        let atlas = match self.blit_sources.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let bytes = self.assets.read(spec.path)?;
                entry.insert(decode_image(&bytes, spec)?)
            }
        };
        let [dx, dy, dw, dh] = blit.destination.map(i64::from);
        let [sx, sy, sw, sh] = blit.source.map(i64::from);
        let pixels = RgbaImage::from_fn(destination.width(), destination.height(), |x, y| {
            let x = sx + sw * (i64::from(destination.x()) + i64::from(x) - dx) / dw;
            let y = sy + sh * (i64::from(destination.y()) + i64::from(y) - dy) / dh;
            let pixel = u32::try_from(x)
                .ok()
                .zip(u32::try_from(y).ok())
                .and_then(|(x, y)| atlas.get_pixel_checked(x, y));
            pixel.copied().unwrap_or(image::Rgba([0, 0, 0, 255]))
        });
        let mut texture = make_texture(
            self.creator,
            destination.width(),
            destination.height(),
            &pixels,
        )?;
        texture.set_blend_mode(BlendMode::None);
        canvas.copy(&texture, None, destination)?;
        Ok(())
    }

    fn apply_scene_filter(
        &mut self,
        canvas: &mut Canvas<Window>,
        filter: SceneFilter,
    ) -> HostResult<()> {
        if filter.is_identity() {
            return Ok(());
        }
        let (width, height) = self.size;
        let area = Rect::new(0, 0, width, height);
        let mut pixels = canvas.read_pixels(area, PixelFormatEnum::RGBA32)?;
        for pixel in pixels.chunks_exact_mut(4) {
            let rgb = filter_rgb(filter, [pixel[0], pixel[1], pixel[2]]);
            pixel[..3].copy_from_slice(&rgb);
        }
        let frame = self.filter_texture()?;
        frame.update(None, &pixels, width as usize * 4)?;
        canvas.copy(frame, None, area)?;
        Ok(())
    }

    fn filter_texture(&mut self) -> HostResult<&mut Texture<'a>> {
        if self.filtered_frame.is_none() {
            self.filtered_frame = Some(self.creator.create_texture_streaming(
                PixelFormatEnum::RGBA32,
                self.size.0,
                self.size.1,
            )?);
        }
        Ok(self
            .filtered_frame
            .as_mut()
            .expect("filter texture created"))
    }

    pub fn next_layer_update(&self) -> Option<u64> {
        self.next_layer_update
    }

    fn extended_sprites(
        &mut self,
        canvas: &mut Canvas<Window>,
        scene: &Scene,
        now_ms: u64,
    ) -> HostResult<()> {
        for sprite in scene
            .extended_sprites
            .values()
            .rev()
            .filter(|sprite| !scene.extended_sprites_hidden && sprite.visible)
        {
            self.scene_sprite(canvas, scene, sprite, now_ms)?;
        }
        Ok(())
    }

    fn old_movie(
        &mut self,
        canvas: &mut Canvas<Window>,
        scene: &Scene,
        layer_id: u16,
        now_ms: u64,
    ) -> HostResult<()> {
        let Some(&LayerEffect::OldMovie {
            interval_ms,
            settings: Some(settings),
        }) = scene.layers.get(&layer_id)
        else {
            return Ok(());
        };
        let (width, height) = self.size;
        let dust_sheet = settings
            .dust_sprite
            .and_then(|slot| scene.sprites.get(&slot))
            .filter(|sprite| sprite.layer_id().is_none() && sprite.multiline_text.is_none())
            .and_then(|sprite| {
                ImageSpec::parse(&sprite.image, Transparency::KeyTopLeft)
                    .ok()
                    .map(|image| (sprite.image.as_str(), image.cells))
            });
        if settings.blur == 0
            && settings.noise == 0
            && settings.glow == 0
            && settings.scratches == 0
            && (settings.dust == 0 || dust_sheet.is_none())
        {
            return Ok(());
        }
        let frame = old_movie_frame(
            interval_ms,
            settings,
            layer_id,
            now_ms,
            [width, height],
            dust_sheet.map_or(0, |(_, cells)| cells),
        );
        self.next_layer_update = Some(
            self.next_layer_update
                .map_or(frame.next_update_ms, |current| {
                    current.min(frame.next_update_ms)
                }),
        );
        if frame.blur_offset != [0, 0]
            || frame.noise != 0
            || frame.glow != 0
            || !frame.scratches.is_empty()
        {
            let area = Rect::new(0, 0, width, height);
            let source = canvas.read_pixels(area, PixelFormatEnum::RGBA32)?;
            let texture = self.filter_texture()?;
            let stride = width as usize * 4;
            let lines = u64::from(height.saturating_sub(1).max(1));
            let [dx, dy] = frame.blur_offset;
            texture.with_lock(None, |target, pitch| {
                for (y, row) in target
                    .chunks_exact_mut(pitch)
                    .take(height as usize)
                    .enumerate()
                {
                    let shifted_y = (y as u32).saturating_add_signed(dy).min(height - 1) as usize;
                    for (x, pixel) in row[..stride].chunks_exact_mut(4).enumerate() {
                        let original = y * stride + x * 4;
                        let shifted_x =
                            (x as u32).saturating_add_signed(dx).min(width - 1) as usize;
                        let shifted = shifted_y * stride + shifted_x * 4;
                        let delta = frame.glow
                            + old_movie_grain(frame.seed, x as u32, y as u32, frame.noise);
                        for channel in 0..3 {
                            let average = (i16::from(source[original + channel])
                                + i16::from(source[shifted + channel]))
                                / 2;
                            pixel[channel] = (average + delta).clamp(0, 255) as u8;
                        }
                        pixel[3] = source[original + 3];
                    }
                    for scratch in &frame.scratches {
                        let y = y as u64;
                        let x = (u64::from(scratch.top_x) * (lines - y)
                            + u64::from(scratch.bottom_x) * y
                            + lines / 2)
                            / lines;
                        for channel in &mut row[x as usize * 4..x as usize * 4 + 3] {
                            *channel = (i16::from(*channel) + scratch.delta).clamp(0, 255) as u8;
                        }
                    }
                }
            })?;
            canvas.copy(texture, None, area)?;
        }
        if let Some((image, _)) = dust_sheet {
            for dust in frame.dust {
                let (texture, source) = self.image(image, Transparency::KeyTopLeft, dust.cell)?;
                let [x, y] = dust.position;
                canvas.copy(
                    texture,
                    source,
                    Rect::new(x, y, source.width(), source.height()),
                )?;
            }
        }
        Ok(())
    }

    fn scene_sprite(
        &mut self,
        canvas: &mut Canvas<Window>,
        scene: &Scene,
        sprite: &Sprite,
        now_ms: u64,
    ) -> HostResult<()> {
        if let Some(layer_id) = sprite.layer_id() {
            return self.old_movie(canvas, scene, layer_id, now_ms);
        }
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
        if let Some(window) = &scene.text_window {
            let [left, top, right, bottom] = window.bounds;
            match &window.surface {
                Background::Color([r, g, b]) => {
                    if [*r, *g, *b] != [255, 255, 255] {
                        let (width, height) = if let Some(path) = &window.bounds_image {
                            let (_, source) = self.image(path, Transparency::Copy, 0)?;
                            source.size()
                        } else {
                            (
                                right.saturating_sub(left).saturating_add(1).max(1) as u32,
                                bottom.saturating_sub(top).saturating_add(1).max(1) as u32,
                            )
                        };
                        canvas.set_draw_color(Color::RGBA(*r, *g, *b, 104));
                        canvas.fill_rect(Rect::new(left, top, width, height))?;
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
            scene.position_dialogue(|glyph| {
                let font = glyph
                    .font
                    .and_then(|name| self.script_font_id(name))
                    .or(self.dialogue_font);
                self.draw_window_glyph(
                    canvas,
                    glyph.character,
                    glyph.origin,
                    WindowGlyphStyle {
                        font_size: glyph.size.map(|size| size.clamp(1, 256)),
                        color: glyph.color,
                        direction: scene.text_direction,
                        shadow: window.shadow,
                        bold: window.bold,
                    },
                    font,
                )
            })?;
            return Ok(());
        }
        let panel = Rect::new(
            16,
            height.saturating_sub(140) as i32,
            width.saturating_sub(32).max(1),
            124,
        );
        canvas.set_draw_color(Color::RGBA(10, 16, 24, 212));
        canvas.fill_rect(panel)?;
        if scene.dialogue_text_hidden() {
            return Ok(());
        }
        self.text(
            canvas,
            scene.presentation_text().as_ref(),
            [32, panel.y + 12],
            TextStyle {
                font: 23,
                color: scene.dialogue_color(),
                line_height: 30,
                max_width: width.saturating_sub(64) as i32,
                shadow: true,
                menu_style: None,
            },
        )
    }

    fn draw_window_glyph(
        &mut self,
        canvas: &mut Canvas<Window>,
        ch: char,
        origin: [i32; 2],
        WindowGlyphStyle {
            font_size,
            color: [r, g, b],
            direction,
            shadow,
            bold,
        }: WindowGlyphStyle,
        font: Option<usize>,
    ) -> HostResult<()> {
        let [shadow_x, shadow_y] = self.shadow_offset;
        let glyph = self.glyph(ch, font_size[1] as u16, font)?;
        let Some(texture) = &mut glyph.texture else {
            return Ok(());
        };
        let scale = font_size[0] as f32 / font_size[1] as f32;
        let width = (glyph.metrics.width as f32 * scale).ceil() as i32;
        let height = glyph.metrics.height as i32;
        let (offset, rotated) = glyph_offset(ch, glyph.metrics, font_size, width, direction);
        let copy = |canvas: &mut Canvas<Window>, texture: &Texture<'_>, dx: i32, dy: i32| {
            let mut x = origin[0].saturating_add(offset[0]).saturating_add(dx);
            let mut y = origin[1].saturating_add(offset[1]).saturating_add(dy);
            if rotated {
                x = x.saturating_add((height - width) / 2);
                y = y.saturating_add((width - height) / 2);
            }
            canvas.copy_ex(
                texture,
                None,
                Rect::new(x, y, width as u32, height as u32),
                if rotated { 90.0 } else { 0.0 },
                None,
                false,
                false,
            )
        };
        if shadow {
            texture.set_color_mod(20, 17, 18);
            let result = copy(canvas, texture, shadow_x, shadow_y);
            texture.set_color_mod(255, 255, 255);
            result?;
        }
        texture.set_color_mod(r, g, b);
        let result = copy(canvas, texture, 0, 0).and_then(|()| {
            if bold {
                copy(canvas, texture, 1, 0)
            } else {
                Ok(())
            }
        });
        texture.set_color_mod(255, 255, 255);
        result?;
        Ok(())
    }

    pub fn hit_button(&mut self, scene: &Scene, x: i32, y: i32) -> HostResult<Option<ButtonHit>> {
        self.sync_text_style(scene);
        for (&id, button) in &scene.choice_buttons {
            let (_, size) = self.text_image(
                button.presentation_caption(),
                button.font_size,
                0,
                true,
                button.direction,
            )?;
            let [left, top] = button.position;
            if Rect::new(left, top, size.width(), size.height()).contains_point((x, y)) {
                return Ok(Some(ButtonHit::Choice(id)));
            }
        }
        let transparent = scene.transparent_button_hits;
        let mut best = None;
        let mut best_alpha = 0;
        for &button in &scene.sprite_buttons {
            let Some(sprite) = scene.sprites.get(&button.sprite_slot) else {
                continue;
            };
            if transparent && (!sprite.visible || scene.sprites_hidden) {
                continue;
            }
            let (_, size, _) = self.sprite_image(sprite)?;
            let [x0, y0] = button.hit_origin.unwrap_or([sprite.x, sprite.y]);
            let rect = Rect::new(x0, y0, size.width(), size.height());
            if !rect.contains_point((x, y)) {
                continue;
            }
            let hit = ButtonHit::Sprite(button);
            if !transparent {
                return Ok(Some(hit));
            }
            let alpha = self.sprite_alpha(
                sprite,
                [
                    i64::from(x) - i64::from(sprite.x),
                    i64::from(y) - i64::from(sprite.y),
                ],
            )?;
            if alpha > best_alpha {
                best_alpha = alpha;
                best = Some(hit);
            }
        }
        if best.is_none() && scene.text_buttons_enabled() {
            let axis = scene.text_direction.inline_axis();
            let hit = scene.position_dialogue(|glyph| {
                if let Some(link) = glyph.link {
                    let mut size = glyph.size.map(|size| size.clamp(1, 256) as u32);
                    size[axis] = glyph.advance as u32;
                    let [left, top] = glyph.origin;
                    if Rect::new(left, top, size[0], size[1]).contains_point((x, y)) {
                        return Err(link.id);
                    }
                }
                Ok(())
            });
            if let Err(id) = hit {
                return Ok(Some(ButtonHit::Dialogue(id)));
            }
        }
        let atlas_hits = scene
            .buttons
            .iter()
            .copied()
            .filter(|button| button.contains(x, y));
        if !transparent {
            return Ok(atlas_hits.map(ButtonHit::Atlas).next());
        }
        if let Some(path) = &scene.button_atlas {
            for button in atlas_hits {
                let [left, top, _, _] = button.rect;
                let [source_x, source_y] = button.source;
                let alpha = self.image_alpha(
                    path,
                    None,
                    [
                        i64::from(source_x) + i64::from(x) - i64::from(left),
                        i64::from(source_y) + i64::from(y) - i64::from(top),
                    ],
                )?;
                if alpha > best_alpha {
                    best_alpha = alpha;
                    best = Some(ButtonHit::Atlas(button));
                }
            }
        }
        Ok(best)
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

    pub fn menu_body(
        &mut self,
        canvas: &mut Canvas<Window>,
        page: &str,
        color: [u8; 3],
    ) -> HostResult<()> {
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
                color,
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
        label_color: impl Fn(usize) -> [u8; 3],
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
                    color: label_color(index),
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
            color: [r, g, b],
        }: TextStyle,
    ) -> HostResult<()> {
        let (horizontal_scale, spacing, bold) = menu_style.map_or((1.0, 0, false), |style| {
            let [width, height] = style.font_size.map(|size| size.clamp(1, 256) as f32);
            (width / height, style.spacing[0], style.bold)
        });
        let [shadow_x, shadow_y] = self.shadow_offset;
        let mut x = start_x;
        let mut y = start_y.saturating_add(i32::from(font));
        for ch in text.chars() {
            if ch == '\n' {
                x = start_x;
                y = y.saturating_add(line_height);
                continue;
            }
            let glyph = self.glyph(ch, font, self.dialogue_font)?;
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
                    let result = canvas.copy(
                        texture,
                        None,
                        Rect::new(
                            left.saturating_add(shadow_x),
                            top.saturating_add(shadow_y),
                            area.width(),
                            area.height(),
                        ),
                    );
                    texture.set_color_mod(255, 255, 255);
                    result?;
                }
                texture.set_color_mod(r, g, b);
                let result = canvas.copy(texture, None, area).and_then(|()| {
                    if bold {
                        canvas.copy(
                            texture,
                            None,
                            Rect::new(left.saturating_add(1), top, area.width(), area.height()),
                        )?;
                    }
                    Ok(())
                });
                texture.set_color_mod(255, 255, 255);
                result?;
            }
            x = x.saturating_add(advance);
        }
        Ok(())
    }

    fn script_font_id(&mut self, name: &str) -> Option<usize> {
        if let Some(&id) = self.script_font_ids.get(name) {
            return id;
        }
        let font = load_asset_font(self.assets, name)
            .or_else(|| load_system_font(self.system_font_database(), name));
        let id = font.map(|font| {
            let id = self.script_fonts.len();
            self.script_fonts.push(font);
            id
        });
        self.script_font_ids.insert(name.to_owned(), id);
        id
    }

    fn system_font_database(&mut self) -> &Database {
        self.system_fonts.get_or_insert_with(|| {
            let mut database = Database::new();
            database.load_system_fonts();
            database
        })
    }

    pub fn system_font_families(&mut self) -> Vec<String> {
        let mut families: Vec<_> = self
            .system_font_database()
            .faces()
            .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
            .collect();
        families.sort_unstable();
        families.dedup();
        families
    }

    pub fn set_player_font(&mut self, family: Option<&str>) -> HostResult<()> {
        self.player_font = match family {
            Some(name) => Some(
                load_system_font(self.system_font_database(), name)
                    .ok_or_else(|| format!("Could not open font {name:?}"))?,
            ),
            None => None,
        };
        self.glyphs.clear();
        self.text_images.clear();
        self.text_image_pixels = 0;
        Ok(())
    }

    fn glyph(&mut self, ch: char, size: u16, font: Option<usize>) -> HostResult<&mut Glyph<'a>> {
        let key = (ch, size, font);
        if self.glyphs.len() >= 4096 && !self.glyphs.contains_key(&key) {
            self.glyphs.clear();
        }
        match self.glyphs.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => Ok(entry.into_mut()),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let font = font.map_or(self.player_font.as_ref().unwrap_or(&self.font), |id| {
                    &self.script_fonts[id]
                });
                let (metrics, coverage) = font.rasterize(ch, f32::from(size));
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

    pub fn sprite_size(&mut self, scene: &Scene, sprite: &Sprite) -> HostResult<[u32; 2]> {
        if sprite.layer_id().is_some() {
            return Ok([0; 2]);
        }
        self.sync_text_style(scene);
        let (_, rect, _) = self.sprite_image(sprite)?;
        Ok([rect.width(), rect.height()])
    }

    fn sprite_image(&mut self, sprite: &Sprite) -> HostResult<(&mut Texture<'a>, Rect, [u8; 3])> {
        if let Some((key, color)) = self.sprite_text_image(sprite)? {
            let (texture, rect) = self.cached_text_image(key)?;
            Ok((texture, rect, color))
        } else {
            let (texture, rect) =
                self.image(&sprite.image, Transparency::KeyTopLeft, sprite.cell)?;
            Ok((texture, rect, [255; 3]))
        }
    }

    fn sprite_text_image(
        &mut self,
        sprite: &Sprite,
    ) -> HostResult<Option<(TextImageKey, [u8; 3])>> {
        let font = sprite
            .text_font
            .as_ref()
            .and_then(|style| self.script_font_id(&style.name))
            .or(self.dialogue_font);
        if let Some(style) = &sprite.multiline_text {
            let color = style
                .colors
                .get(usize::from(sprite.cell))
                .copied()
                .unwrap_or([255; 3]);
            return Ok(Some((
                TextImageKey {
                    text: sprite.image.clone(),
                    size: style.font_size.map(|size| size.clamp(1, 256)),
                    spacing: style.spacing,
                    antialias: true,
                    direction: TextDirection::Horizontal,
                    grid: Some(style.grid),
                    font,
                    bold: style.bold,
                    shadow: style.shadow,
                },
                color,
            )));
        }
        if !TextImageSpec::is_tagged(&sprite.image) {
            return Ok(None);
        }
        let spec = TextImageSpec::parse(&sprite.image)?;
        let size = sprite.text_font_size.or(spec.font_size).unwrap_or([24; 2]);
        let color = spec.colors[usize::from(sprite.cell).min(spec.colors.len() - 1)];
        let typography = sprite.text_font.as_ref().and_then(|font| font.metrics);
        let spacing = match (spec.font_size, typography) {
            (Some(_), Some(style)) => [i32::from(spec.spacing), style.spacing[1]],
            (None, Some(style)) => style.spacing,
            (_, None) => [i32::from(spec.spacing), 0],
        };
        Ok(Some((
            TextImageKey {
                text: spec.text.to_owned(),
                size: size.map(|dimension| dimension.clamp(1, 256)),
                spacing,
                antialias: spec.antialias,
                direction: TextDirection::Horizontal,
                grid: None,
                font,
                bold: typography.is_some_and(|style| style.bold),
                shadow: typography.is_some_and(|style| style.shadow),
            },
            color,
        )))
    }

    fn sprite_alpha(&mut self, sprite: &Sprite, position: [i64; 2]) -> HostResult<u8> {
        if sprite.layer_id().is_some() {
            return Ok(0);
        }
        if let Some((key, _)) = self.sprite_text_image(sprite)? {
            return Ok(self
                .text_images
                .get(&key)
                .map_or(0, |image| pixel_alpha(&image.alpha, position)));
        }
        self.image_alpha(&sprite.image, Some(sprite.cell), position)
    }

    fn image_alpha(&mut self, raw: &str, cell: Option<u16>, [x, y]: [i64; 2]) -> HostResult<u8> {
        let spec = ImageSpec::parse(raw, Transparency::KeyTopLeft)?;
        let key = image_key(spec);
        if !self.alpha_masks.contains_key(&key) {
            let bytes = self.assets.read(spec.path)?;
            let rgba = decode_image(&bytes, spec)?;
            let area = u64::from(rgba.width()) * u64::from(rgba.height());
            let cached_area = self
                .alpha_masks
                .values()
                .map(|mask| u64::from(mask.width()) * u64::from(mask.height()))
                .sum::<u64>();
            if cached_area + area > 16 * 1024 * 1024 {
                self.alpha_masks.clear();
            }
            self.alpha_masks.insert(key.clone(), alpha_mask(&rgba));
        }
        let alpha = &self.alpha_masks[&key];
        let x = if let Some(cell) = cell {
            let width = i64::from(alpha.width() / u32::from(spec.cells));
            if !(0..width).contains(&x) {
                return Ok(0);
            }
            x + i64::from(cell.min(spec.cells - 1)) * width
        } else {
            x
        };
        Ok(pixel_alpha(alpha, [x, y]))
    }

    fn text_image(
        &mut self,
        text: &str,
        size: [u16; 2],
        spacing: i16,
        antialias: bool,
        direction: TextDirection,
    ) -> HostResult<(&mut Texture<'a>, Rect)> {
        self.cached_text_image(TextImageKey {
            text: text.to_owned(),
            size: size.map(|dimension| dimension.clamp(1, 256)),
            spacing: [i32::from(spacing), 0],
            antialias,
            direction,
            grid: None,
            font: self.dialogue_font,
            bold: false,
            shadow: false,
        })
    }

    fn cached_text_image(&mut self, key: TextImageKey) -> HostResult<(&mut Texture<'a>, Rect)> {
        if !self.text_images.contains_key(&key) {
            let font = key
                .font
                .map_or(self.player_font.as_ref().unwrap_or(&self.font), |id| {
                    &self.script_fonts[id]
                });
            let rgba = rasterize_text_image(font, &key)?;
            let pixels = rgba.width() * rgba.height();
            if self.text_images.len() >= 256 || self.text_image_pixels + pixels > 16 * 1024 * 1024 {
                self.text_images.clear();
                self.text_image_pixels = 0;
            }
            let texture = make_texture(self.creator, rgba.width(), rgba.height(), &rgba)?;
            self.text_image_pixels += pixels;
            self.text_images.insert(
                key.clone(),
                TextImage {
                    texture,
                    alpha: alpha_mask(&rgba),
                },
            );
        }
        let texture = &mut self
            .text_images
            .get_mut(&key)
            .expect("texture is cached")
            .texture;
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
        let key = image_key(spec);
        let texture = match self.images.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let bytes = self.assets.read(spec.path)?;
                let rgba = decode_image(&bytes, spec)?;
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

fn blit_rect([x, y, width, height]: [i32; 4], size: (u32, u32)) -> Option<Rect> {
    let [x, y, width, height] = [x, y, width, height].map(i64::from);
    let left = x.min(x + width).max(0);
    let top = y.min(y + height).max(0);
    let right = x.max(x + width).min(i64::from(size.0));
    let bottom = y.max(y + height).min(i64::from(size.1));
    rect_from_edges(left, top, right, bottom)
}

fn clip_atlas_copy(blit: &ScreenBlit, area: Rect, size: (u32, u32)) -> Option<(Rect, Rect)> {
    let [dx, dy, _, _] = blit.destination.map(i64::from);
    let [sx, sy, _, _] = blit.source.map(i64::from);
    let offset = [sx - dx, sy - dy];
    let left = i64::from(area.x()).max(-offset[0]);
    let top = i64::from(area.y()).max(-offset[1]);
    let right = (i64::from(area.x()) + i64::from(area.width())).min(i64::from(size.0) - offset[0]);
    let bottom =
        (i64::from(area.y()) + i64::from(area.height())).min(i64::from(size.1) - offset[1]);
    Some((
        rect_from_edges(
            left + offset[0],
            top + offset[1],
            right + offset[0],
            bottom + offset[1],
        )?,
        rect_from_edges(left, top, right, bottom)?,
    ))
}

fn rect_from_edges(left: i64, top: i64, right: i64, bottom: i64) -> Option<Rect> {
    (right > left && bottom > top).then(|| {
        Rect::new(
            left as i32,
            top as i32,
            (right - left) as u32,
            (bottom - top) as u32,
        )
    })
}

fn image_key(spec: ImageSpec<'_>) -> ImageKey {
    (
        spec.path.replace('\\', "/").to_lowercase(),
        spec.transparency,
        spec.cells,
    )
}

fn alpha_mask(rgba: &RgbaImage) -> GrayImage {
    GrayImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        image::Luma([rgba.get_pixel(x, y).0[3]])
    })
}

fn pixel_alpha(mask: &GrayImage, [x, y]: [i64; 2]) -> u8 {
    match (u32::try_from(x), u32::try_from(y)) {
        (Ok(x), Ok(y)) => mask.get_pixel_checked(x, y).map_or(0, |pixel| pixel.0[0]),
        _ => 0,
    }
}

fn glyph_offset(
    ch: char,
    metrics: Metrics,
    [font_width, font_height]: [i32; 2],
    width: i32,
    direction: TextDirection,
) -> ([i32; 2], bool) {
    let height = metrics.height as i32;
    let scale = font_width as f32 / font_height as f32;
    let left = (metrics.xmin as f32 * scale).floor() as i32;
    let top = font_height - metrics.ymin - height;
    if direction == TextDirection::Horizontal {
        return ([left, top], false);
    }
    if ch.is_ascii() || "ー―‐〜～…‥()（）［］〔〕「」『』【】〈〉《》".contains(ch)
    {
        ([(font_width - height) / 2, (font_height - width) / 2], true)
    } else if "、。，．".contains(ch) {
        (
            [
                font_width.saturating_sub(width + font_width / 8),
                font_height / 8,
            ],
            false,
        )
    } else {
        ([left, top], false)
    }
}

fn rasterize_text_image(font: &Font, key: &TextImageKey) -> HostResult<RgbaImage> {
    const LIMIT: i32 = 4096;
    let dimensions = key.size.map(i32::from);
    let [font_width, font_height] = key.size.map(f32::from);
    let scale = font_width / font_height;
    let mut origins = Vec::new();
    let (mut left, mut top, mut right, mut bottom) = (0, 0, 1, dimensions[1]);
    if let Some(grid) = key.grid {
        let window = TextWindow {
            origin: [0, 0],
            grid,
            font_size: dimensions,
            spacing: key.spacing,
            char_delay_ms: 0,
            bold: key.bold,
            shadow: key.shadow,
            surface: Background::Color([0; 3]),
            bounds: [0; 4],
            bounds_image: None,
        };
        let row_pitch = dimensions[1].saturating_add(key.spacing[1]).max(1);
        let height = row_pitch.saturating_mul(grid[1]);
        let done = window.position_text(&key.text, [0, 0], key.direction, |ch, origin| {
            if origin[1] >= height {
                return Err(false);
            }
            if origin[0] >= LIMIT || origin[1] >= LIMIT || origins.len() >= LIMIT as usize {
                return Err(true);
            }
            origins.push((ch, origin));
            Ok(())
        });
        if done == Err(true) {
            return Err("text image exceeds the raster size limit".into());
        }
    } else {
        let inline = key.direction.inline_axis();
        let vertical = key.direction == TextDirection::Vertical;
        let mut cursor = [0, 0];
        for ch in key.text.chars() {
            if ch == '\n' {
                cursor[inline] = 0;
                let block = 1 - inline;
                let pitch = dimensions[block]
                    .saturating_add(key.spacing[block])
                    .clamp(1, LIMIT + 1);
                cursor[block] += if vertical { -pitch } else { pitch };
            } else {
                origins.push((ch, cursor));
                let advance = if vertical {
                    dimensions[1] / if ch.is_ascii() { 2 } else { 1 }
                } else {
                    (font.metrics(ch, font_height).advance_width * scale).ceil() as i32
                };
                cursor[inline] += advance
                    .saturating_add(key.spacing[inline])
                    .clamp(1, LIMIT + 1);
            }
            left = left.min(cursor[0]);
            right = right.max(cursor[0] + if vertical { dimensions[0] } else { 0 });
            bottom = bottom.max(cursor[1] + if vertical { 0 } else { dimensions[1] });
            if right - left > LIMIT || bottom - top > LIMIT || origins.len() > LIMIT as usize {
                return Err("text image exceeds the raster size limit".into());
            }
        }
    }
    let shadow = key.shadow;
    let bold = key.bold;
    let mut glyphs = Vec::new();
    for (ch, origin) in origins {
        let metrics = font.metrics(ch, font_height);
        let width = (metrics.width as f32 * scale).ceil() as i32;
        if width == 0 || metrics.height == 0 {
            continue;
        }
        let (offset, rotated) = glyph_offset(ch, metrics, dimensions, width, key.direction);
        let [x, y] = [origin[0] + offset[0], origin[1] + offset[1]];
        let height = metrics.height as i32;
        let (drawn_width, drawn_height) = if rotated {
            (height, width)
        } else {
            (width, height)
        };
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + drawn_width + i32::from(bold || shadow));
        bottom = bottom.max(y + drawn_height + 2 * i32::from(shadow));
        glyphs.push((ch, x, y, width, rotated));
    }
    if right - left > LIMIT || bottom - top > LIMIT {
        return Err("text image exceeds the raster size limit".into());
    }
    let mut rgba = RgbaImage::new((right - left) as u32, (bottom - top) as u32);
    for (ch, x, y, width, rotated) in glyphs {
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
                let [draw_x, draw_y] = if rotated {
                    [metrics.height - row - 1, col]
                } else {
                    [col, row]
                };
                let x = (x - left) as u32 + draw_x as u32;
                let y = (y - top) as u32 + draw_y as u32;
                if shadow {
                    blend_text_pixel(rgba.get_pixel_mut(x + 1, y + 2), 0, coverage);
                }
                blend_text_pixel(rgba.get_pixel_mut(x, y), 255, coverage);
                if bold {
                    blend_text_pixel(rgba.get_pixel_mut(x + 1, y), 255, coverage);
                }
            }
        }
    }
    Ok(rgba)
}

fn blend_text_pixel(target: &mut image::Rgba<u8>, shade: u8, coverage: u8) {
    let coverage = u32::from(coverage);
    let remainder = u32::from(target.0[3]) * (255 - coverage) / 255;
    let alpha = coverage + remainder;
    let shade = (u32::from(shade) * coverage + u32::from(target.0[0]) * remainder) / alpha;
    *target = image::Rgba([shade as u8, shade as u8, shade as u8, alpha as u8]);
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

fn load_asset_font(assets: &Assets, name: &str) -> Option<Font> {
    let load = |path: &str| Font::from_bytes(assets.read(path).ok()?, FontSettings::default()).ok();
    load(name).or_else(|| {
        if Path::new(name).extension().is_some() {
            return None;
        }
        ["ttf", "otf", "ttc"]
            .into_iter()
            .find_map(|extension| load(&format!("{name}.{extension}")))
    })
}

fn load_system_font(database: &Database, name: &str) -> Option<Font> {
    let query = |name| {
        database.query(&Query {
            families: &[Family::Name(name)],
            ..Query::default()
        })
    };
    let id = query(name).or_else(|| {
        let canonical_name = database
            .faces()
            .flat_map(|face| &face.families)
            .find(|(family, _)| family.eq_ignore_ascii_case(name))?;
        query(&canonical_name.0)
    })?;
    database.with_face_data(id, |bytes, collection_index| {
        let settings = FontSettings {
            collection_index,
            ..FontSettings::default()
        };
        Font::from_bytes(bytes, settings).ok()
    })?
}

fn load_font(assets: &Assets, requested: Option<&Path>) -> HostResult<Vec<u8>> {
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
        let reserved = if body { height / 5 } else { 0 };
        let max_height = ((height - reserved) / (count as u32 + 2)).max(12);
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
