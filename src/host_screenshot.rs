// SPDX-License-Identifier: LGPL-2.1-only

use super::{Assets, HostResult};
use rnscripter::MAX_SCREENSHOT_DIMENSION;

const HEADER_SIZE: usize = 54;

/// The script's most recent screenshot. Captures and coordinates use game pixels.
pub struct Screenshot {
    width: u32,
    height: u32,
    bmp: Option<Vec<u8>>,
}

impl Screenshot {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width: width.clamp(1, MAX_SCREENSHOT_DIMENSION),
            height: height.clamp(1, MAX_SCREENSHOT_DIMENSION),
            bmp: None,
        }
    }

    /// Store tightly packed, top-down RGBA pixels at the script-requested size.
    pub fn capture(
        &mut self,
        [width, height]: [u32; 2],
        [source_width, source_height]: [u32; 2],
        rgba: &[u8],
    ) -> HostResult<()> {
        if !(1..=MAX_SCREENSHOT_DIMENSION).contains(&width)
            || !(1..=MAX_SCREENSHOT_DIMENSION).contains(&height)
        {
            return Err("invalid screenshot output dimensions".into());
        }
        let source_width = source_width as usize;
        let source_height = source_height as usize;
        if source_width == 0
            || source_height == 0
            || source_width
                .checked_mul(source_height)
                .and_then(|len| len.checked_mul(4))
                != Some(rgba.len())
        {
            return Err("invalid screenshot RGBA dimensions".into());
        }
        let (mut bmp, stride) = bmp_header(width, height);
        for (row, destination) in bmp[HEADER_SIZE..]
            .chunks_exact_mut(stride)
            .rev()
            .enumerate()
        {
            let y = (row as u64 * source_height as u64 / u64::from(height)) as usize;
            for (column, pixel) in destination[..width as usize * 3]
                .chunks_exact_mut(3)
                .enumerate()
            {
                let x = (column as u64 * source_width as u64 / u64::from(width)) as usize;
                let offset = (y * source_width + x) * 4;
                pixel[0] = rgba[offset + 2];
                pixel[1] = rgba[offset + 1];
                pixel[2] = rgba[offset];
            }
        }
        self.width = width;
        self.height = height;
        self.bmp = Some(bmp);
        Ok(())
    }

    /// Discard the pixels while retaining the last requested screenshot size.
    pub fn clear(&mut self) {
        self.bmp = None;
    }

    /// Store a BMP within the game directory. A capture is retained for subsequent saves.
    pub fn save(&self, assets: &Assets, path: &str) -> HostResult<()> {
        if let Some(bmp) = &self.bmp {
            assets.write_screenshot(path, bmp)
        } else {
            assets.write_screenshot(path, &bmp_header(self.width, self.height).0)
        }
    }
}

fn bmp_header(width: u32, height: u32) -> (Vec<u8>, usize) {
    let stride = (width as usize * 3).next_multiple_of(4);
    let size = HEADER_SIZE + stride * height as usize;
    let mut bytes = vec![0; size];
    bytes[..2].copy_from_slice(b"BM");
    bytes[2..6].copy_from_slice(&(size as u32).to_le_bytes());
    bytes[10..14].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
    bytes[14..18].copy_from_slice(&40u32.to_le_bytes());
    bytes[18..22].copy_from_slice(&width.to_le_bytes());
    bytes[22..26].copy_from_slice(&height.to_le_bytes());
    bytes[26..28].copy_from_slice(&1u16.to_le_bytes());
    bytes[28..30].copy_from_slice(&24u16.to_le_bytes());
    bytes[34..38].copy_from_slice(&((size - HEADER_SIZE) as u32).to_le_bytes());
    (bytes, stride)
}
