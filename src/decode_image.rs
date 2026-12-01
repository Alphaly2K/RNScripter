// SPDX-License-Identifier: LGPL-2.1-only

use std::error::Error;
use std::io::Cursor;

use image::{ImageFormat, ImageReader, Limits, RgbaImage};

use crate::{ImageSpec, ImageTransparency as Transparency};

/// Decode an image supplied by the Host and apply its NScripter cell and transparency tags.
/// The result contains straight-alpha RGBA pixels and keeps the cells in a horizontal strip.
pub fn decode_image(
    bytes: &[u8],
    spec: ImageSpec<'_>,
) -> Result<RgbaImage, Box<dyn Error>> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let png = reader.format() == Some(ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode()?;
    let has_alpha = png || image.color().has_alpha();
    prepare_image(image.into_rgba8(), spec.transparency, spec.cells, has_alpha)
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
