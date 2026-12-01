// SPDX-License-Identifier: LGPL-2.1-only

use std::error::Error;
use std::io::{self, Cursor};

use image::{ImageFormat, ImageReader, Limits, RgbaImage};

use crate::{ImageSpec, ImageTransparency as Transparency};

const MAX_IMAGE_SIDE: u32 = 4096;
const MAX_DECODE_BYTES: u64 = 96 * 1024 * 1024;

fn image_reader(bytes: &[u8]) -> io::Result<ImageReader<Cursor<&[u8]>>> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    Ok(reader)
}

/// Decode an image supplied by the Host and apply its NScripter cell and transparency tags.
/// The result contains straight-alpha RGBA pixels and keeps the cells in a horizontal strip.
pub fn decode_image(bytes: &[u8], spec: ImageSpec<'_>) -> Result<RgbaImage, Box<dyn Error>> {
    let reader = image_reader(bytes)?;
    let png = reader.format() == Some(ImageFormat::Png);
    let image = reader.decode()?;
    let has_alpha = png || image.color().has_alpha();
    prepare_image(image.into_rgba8(), spec.transparency, spec.cells, has_alpha)
}

/// Decode a transition rule into one luma byte per stage pixel, repeating the
/// image in both directions as needed. Stage dimensions must be in `1..=4096`.
pub fn decode_rule_mask(
    bytes: &[u8],
    [width, height]: [u32; 2],
) -> Result<Vec<u8>, Box<dyn Error>> {
    if width == 0 || height == 0 || width > MAX_IMAGE_SIDE || height > MAX_IMAGE_SIDE {
        return Err("transition mask stage dimensions are out of range".into());
    }
    let mask = image_reader(bytes)?.decode()?.into_luma8();
    let (mask_width, mask_height) = mask.dimensions();
    if mask_width == 0 || mask_height == 0 {
        return Err("transition mask has no pixels".into());
    }
    if (mask_width, mask_height) == (width, height) {
        return Ok(mask.into_raw());
    }
    let mut tiled = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            tiled.push(mask.get_pixel(x % mask_width, y % mask_height).0[0]);
        }
    }
    Ok(tiled)
}

fn prepare_image(
    mut image: RgbaImage,
    mode: Transparency,
    cells: u16,
    has_alpha: bool,
) -> Result<RgbaImage, Box<dyn Error>> {
    let cells = u32::from(cells);
    let cell_width = image.width().checked_div(cells).unwrap_or(0);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_mask_converts_to_luma_and_repeats_in_both_axes() {
        let row = [
            [0, 0, 0, 255],
            [80, 80, 80, 0],
            [160, 160, 160, 255],
            [255, 255, 255, 255],
        ];
        let mask = RgbaImage::from_raw(2, 2, row.into_iter().flatten().collect()).unwrap();
        let mut bytes = Cursor::new(Vec::new());
        mask.write_to(&mut bytes, ImageFormat::Png).unwrap();
        let bytes = bytes.into_inner();
        assert_eq!(
            decode_rule_mask(&bytes, [5, 3]).unwrap(),
            [0, 80, 0, 80, 0, 160, 255, 160, 255, 160, 0, 80, 0, 80, 0]
        );
        assert!(decode_rule_mask(&bytes, [4097, 1]).is_err());
    }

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
