// SPDX-License-Identifier: LGPL-2.1-only

use std::io::Cursor;

use image::{ImageReader, Limits};
use rnscripter::{Effect, Shake, ShakeAxis};
use sdl2::pixels::{Color, PixelFormatEnum};
use sdl2::rect::Rect;
use sdl2::render::{BlendMode, Canvas, Texture, TextureCreator};
use sdl2::video::{Window, WindowContext};

use crate::assets::{Assets, HostResult};

pub struct Transitions<'a> {
    from: Texture<'a>,
    to: Texture<'a>,
    geometry: Texture<'a>,
    composite: Texture<'a>,
    size: (u32, u32),
    active: Option<Active>,
    shake: Option<(Shake, u64)>,
    has_frame: bool,
}

struct Active {
    effect: u16,
    duration: u64,
    until: u64,
    mask: Option<Vec<u8>>,
    pixels: Option<Vec<u8>>,
}

impl<'a> Transitions<'a> {
    pub fn new(creator: &'a TextureCreator<WindowContext>, size: (u32, u32)) -> HostResult<Self> {
        let target = || creator.create_texture_target(PixelFormatEnum::RGBA32, size.0, size.1);
        Ok(Self {
            from: target()?,
            to: target()?,
            geometry: target()?,
            composite: creator.create_texture_streaming(PixelFormatEnum::RGBA32, size.0, size.1)?,
            size,
            active: None,
            shake: None,
            has_frame: false,
        })
    }

    /// Start a timed effect just after the VM yields the destination, before redrawing it.
    pub fn start(
        &mut self,
        canvas: &mut Canvas<Window>,
        effect: &Effect,
        until: u64,
        assets: &Assets<'_>,
    ) -> HostResult<()> {
        self.active = None;
        self.shake = None;
        if effect.duration_ms == 0 || effect.kind < 2 {
            return Ok(());
        }
        let mut kind = effect.kind;
        let mask = if matches!(kind, 15 | 18) {
            let result = effect
                .mask
                .as_deref()
                .ok_or_else(|| "transition mask is missing".into())
                .and_then(|path| read_mask(assets, path, self.size));
            match result {
                Ok(mask) => Some(mask),
                Err(error) => {
                    eprintln!("Could not load transition mask: {error}");
                    kind = 10;
                    None
                }
            }
        } else {
            None
        };
        // Keep the last complete scene, including its text and button overlay.
        // The first script command can start a transition before the first frame.
        let mut pixels = None;
        if !self.has_frame || kind == 16 {
            let mut result = Ok(());
            canvas.with_texture_canvas(&mut self.to, |target| {
                if !self.has_frame {
                    target.set_draw_color(Color::BLACK);
                    target.clear();
                }
                if kind == 16 {
                    result = target
                        .read_pixels(
                            Rect::new(0, 0, self.size.0, self.size.1),
                            PixelFormatEnum::RGBA32,
                        )
                        .map(|data| pixels = Some(data));
                }
            })?;
            result?;
        }
        std::mem::swap(&mut self.from, &mut self.to);
        self.active = Some(Active {
            effect: kind,
            duration: u64::from(effect.duration_ms),
            until,
            mask,
            pixels,
        });
        Ok(())
    }

    pub fn start_shake(&mut self, shake: Shake, until: u64) {
        self.active = None;
        self.shake = (shake.amplitude > 0 && shake.duration_ms > 0).then_some((shake, until));
    }

    pub fn finish(&mut self) {
        self.active = None;
        self.shake = None;
    }

    pub fn is_active(&self) -> bool {
        self.active.is_some() || self.shake.is_some()
    }

    /// Draw the updated scene into a logical-size texture, then composite it into the window.
    pub fn render(
        &mut self,
        canvas: &mut Canvas<Window>,
        now: u64,
        redraw: bool,
        draw: impl FnOnce(&mut Canvas<Window>) -> HostResult<()>,
    ) -> HostResult<()> {
        let (w, h) = self.size;
        if self
            .active
            .as_ref()
            .is_some_and(|effect| now >= effect.until)
        {
            self.active = None;
        }
        if self.shake.is_some_and(|(_, until)| now >= until) {
            self.shake = None;
        }
        if redraw {
            let needs_pixels = self
                .active
                .as_ref()
                .is_some_and(|effect| matches!(effect.effect, 15 | 17 | 18));
            let mut captured = None;
            let mut result = Ok(());
            canvas.with_texture_canvas(&mut self.to, |target| {
                result = draw(target).and_then(|()| {
                    if needs_pixels {
                        captured = Some(
                            target.read_pixels(Rect::new(0, 0, w, h), PixelFormatEnum::RGBA32)?,
                        );
                    }
                    Ok(())
                });
            })?;
            result?;
            self.has_frame = true;
            if needs_pixels && let Some(effect) = &mut self.active {
                effect.pixels = captured;
            }
        }

        let area = Rect::new(0, 0, w, h);
        canvas.set_draw_color(Color::BLACK);
        canvas.clear();
        if let Some((shake, until)) = self.shake {
            let elapsed = u64::from(shake.duration_ms).saturating_sub(until - now);
            let (x, y) = shake_offset(shake, elapsed, self.size);
            return copy_shifted(canvas, &self.to, area, x, y);
        }
        let Some(effect) = &self.active else {
            canvas.copy(&self.to, None, area)?;
            return Ok(());
        };
        let elapsed = effect
            .duration
            .saturating_sub(effect.until.saturating_sub(now));
        let progress = elapsed as f32 / effect.duration as f32;
        match effect.effect {
            kind @ (2..=9 | 11..=14) => {
                // Scale the finished frame once so adjacent regions share the same pixel edge.
                let mut result = Ok(());
                canvas.with_texture_canvas(&mut self.geometry, |target| {
                    result = if kind <= 9 {
                        target
                            .copy(&self.from, None, area)
                            .map_err(Into::into)
                            .and_then(|()| reveal(target, &self.to, area, kind, progress))
                    } else {
                        scroll(target, &self.from, &self.to, area, kind, progress)
                    };
                })?;
                result?;
                canvas.copy(&self.geometry, None, area)?;
            }
            kind @ (15 | 18) => self.masked(canvas, area, kind, progress)?,
            16 => self.mosaic(canvas, area, progress)?,
            17 => self.mosaic(canvas, area, 1.0 - progress)?,
            _ => {
                canvas.copy(&self.from, None, area)?;
                self.to.set_blend_mode(BlendMode::Blend);
                self.to.set_alpha_mod((progress * 255.0).round() as u8);
                let result = canvas.copy(&self.to, None, area);
                self.to.set_alpha_mod(255);
                self.to.set_blend_mode(BlendMode::None);
                result?;
            }
        }
        Ok(())
    }

    fn masked(
        &mut self,
        canvas: &mut Canvas<Window>,
        area: Rect,
        kind: u16,
        progress: f32,
    ) -> HostResult<()> {
        let Some(effect) = &self.active else {
            return Ok(());
        };
        let Some((mask, pixels)) = effect.mask.as_deref().zip(effect.pixels.as_deref()) else {
            canvas.copy(&self.from, None, area)?;
            return Ok(());
        };
        let width = area.width() as usize;
        self.composite.with_lock(None, |target, pitch| {
            for (row, (pixels, mask)) in pixels
                .chunks_exact(width * 4)
                .zip(mask.chunks_exact(width))
                .enumerate()
            {
                for (x, (&level, color)) in mask.iter().zip(pixels.as_chunks::<4>().0).enumerate() {
                    let offset = row * pitch + x * 4;
                    target[offset..offset + 3].copy_from_slice(&color[..3]);
                    target[offset + 3] = if kind == 15 {
                        if progress * 256.0 > f32::from(level) {
                            255
                        } else {
                            0
                        }
                    } else {
                        (progress * 510.0 - f32::from(level)).clamp(0.0, 255.0) as u8
                    };
                }
            }
        })?;
        self.composite.set_blend_mode(BlendMode::Blend);
        canvas.copy(&self.from, None, area)?;
        canvas.copy(&self.composite, None, area)?;
        Ok(())
    }

    fn mosaic(&mut self, canvas: &mut Canvas<Window>, area: Rect, progress: f32) -> HostResult<()> {
        let Some(pixels) = self
            .active
            .as_ref()
            .and_then(|effect| effect.pixels.as_deref())
        else {
            canvas.copy(&self.from, None, area)?;
            return Ok(());
        };
        let block = 1 << (progress * 6.0).ceil() as usize;
        let (width, height) = (area.width() as usize, area.height() as usize);
        self.composite.with_lock(None, |target, pitch| {
            for y in 0..height {
                let source_row = y / block * block * width * 4;
                for x in 0..width {
                    let source = source_row + x / block * block * 4;
                    let destination = y * pitch + x * 4;
                    target[destination..destination + 4]
                        .copy_from_slice(&pixels[source..source + 4]);
                }
            }
        })?;
        self.composite.set_blend_mode(BlendMode::None);
        canvas.copy(&self.composite, None, area)?;
        Ok(())
    }
}

fn reveal(
    canvas: &mut Canvas<Window>,
    to: &Texture<'_>,
    area: Rect,
    kind: u16,
    progress: f32,
) -> HostResult<()> {
    let horizontal = matches!(kind, 2 | 3 | 6 | 7);
    let reverse = matches!(kind, 3 | 4 | 6 | 8);
    let axis = if horizontal {
        area.width()
    } else {
        area.height()
    };
    let strip = if kind <= 5 { 16 } else { 24 };
    for index in 0..axis.div_ceil(strip) {
        let start = index * strip;
        let span = (axis - start).min(strip);
        let advance = if kind <= 5 {
            progress * span as f32
        } else {
            (progress * (axis + strip) as f32 - start as f32).clamp(0.0, span as f32)
        } as u32;
        if advance == 0 {
            continue;
        }
        let offset = if reverse {
            axis - start - advance
        } else {
            start
        } as i32;
        let region = if horizontal {
            Rect::new(offset, 0, advance, area.height())
        } else {
            Rect::new(0, offset, area.width(), advance)
        };
        canvas.copy(to, region, region)?;
    }
    Ok(())
}

fn scroll(
    canvas: &mut Canvas<Window>,
    from: &Texture<'_>,
    to: &Texture<'_>,
    area: Rect,
    kind: u16,
    progress: f32,
) -> HostResult<()> {
    let (w, h) = (area.width() as i32, area.height() as i32);
    let x = (w as f32 * progress) as i32;
    let y = (h as f32 * progress) as i32;
    let (old_x, old_y, new_x, new_y) = match kind {
        11 => (-x, 0, w - x, 0),
        12 => (x, 0, x - w, 0),
        13 => (0, -y, 0, h - y),
        _ => (0, y, 0, y - h),
    };
    copy_shifted(canvas, from, area, old_x, old_y)?;
    copy_shifted(canvas, to, area, new_x, new_y)
}

fn copy_shifted(
    canvas: &mut Canvas<Window>,
    texture: &Texture<'_>,
    area: Rect,
    x: i32,
    y: i32,
) -> HostResult<()> {
    let width = area.width().saturating_sub(x.unsigned_abs());
    let height = area.height().saturating_sub(y.unsigned_abs());
    if width != 0 && height != 0 {
        let source = Rect::new((-x).max(0), (-y).max(0), width, height);
        let destination = Rect::new(x.max(0), y.max(0), width, height);
        canvas.copy(texture, source, destination)?;
    }
    Ok(())
}

fn shake_offset(shake: Shake, elapsed: u64, size: (u32, u32)) -> (i32, i32) {
    // Hold each sample across frames so the offsets do not depend on the renderer's frame rate.
    let tick = (elapsed / 16) as u32;
    let amplitude = shake.amplitude.min(size.0.max(size.1)) as i32;
    let sample = |seed: u32| {
        let mut value = tick.wrapping_add(seed);
        value = (value ^ (value >> 16)).wrapping_mul(0x7feb_352d);
        value = (value ^ (value >> 15)).wrapping_mul(0x846c_a68b);
        ((value ^ (value >> 16)) % (2 * amplitude as u32 + 1)) as i32 - amplitude
    };
    match shake.axis {
        ShakeAxis::Horizontal => (sample(1), 0),
        ShakeAxis::Vertical => (0, sample(2)),
        ShakeAxis::Both => (sample(1), sample(2)),
    }
}

fn read_mask(assets: &Assets<'_>, path: &str, size: (u32, u32)) -> HostResult<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(assets.read(path)?)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let mask = reader.decode()?.into_luma8();
    let (w, h) = size;
    if mask.dimensions() == size {
        return Ok(mask.into_raw());
    }
    if mask.width() == 0 || mask.height() == 0 {
        return Err("transition mask has no pixels".into());
    }
    let mut tiled = Vec::with_capacity(w as usize * h as usize);
    for y in 0..h {
        for x in 0..w {
            tiled.push(mask.get_pixel(x % mask.width(), y % mask.height()).0[0]);
        }
    }
    Ok(tiled)
}
