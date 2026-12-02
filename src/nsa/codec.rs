// SPDX-License-Identifier: LGPL-2.1-only

use super::NsaError;

const MAX_ENTRY_OUTPUT: usize = 256 * 1024 * 1024;
const TRUNCATED: NsaError = NsaError::InvalidArchive("truncated compressed entry");
const INVALID_SIZE: NsaError = NsaError::InvalidArchive("invalid decoded entry size");

struct BitReader<'a> {
    bytes: &'a [u8],
    bit_offset: u8,
}

impl<'a> BitReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            bit_offset: 0,
        }
    }

    fn read(&mut self, count: u8) -> Result<u8, NsaError> {
        let first = u16::from(*self.bytes.first().ok_or(TRUNCATED)?);
        let end = self.bit_offset + count;
        let word = if end > 8 {
            (first << 8) | u16::from(*self.bytes.get(1).ok_or(TRUNCATED)?)
        } else {
            first << 8
        };
        let value = (word >> (16 - end)) & ((1 << count) - 1);
        self.bit_offset = end % 8;
        self.bytes = &self.bytes[usize::from(end / 8)..];
        Ok(value as u8)
    }
}

fn buffer(length: usize) -> Result<Vec<u8>, NsaError> {
    if length > MAX_ENTRY_OUTPUT {
        return Err(NsaError::InvalidArchive("decoded entry exceeds size limit"));
    }
    let mut output = Vec::new();
    output
        .try_reserve_exact(length)
        .map_err(|_| NsaError::InvalidArchive("cannot allocate decoded entry"))?;
    Ok(output)
}

pub(super) fn lzss(bytes: &[u8], length: usize) -> Result<Vec<u8>, NsaError> {
    // A match costs 13 bits for up to 17 bytes; a one-byte tail can use a 9-bit literal.
    let minimum_bits = (length as u64 / 17) * 13
        + match length % 17 {
            0 => 0,
            1 => 9,
            _ => 13,
        };
    if minimum_bits > (bytes.len() as u64).saturating_mul(8) {
        return Err(TRUNCATED);
    }
    let mut bits = BitReader::new(bytes);
    let mut output = buffer(length)?;
    let mut window = [0u8; 256];
    let mut next = 239u8;
    while output.len() < length {
        if bits.read(1)? == 1 {
            let byte = bits.read(8)?;
            output.push(byte);
            window[usize::from(next)] = byte;
            next = next.wrapping_add(1);
            continue;
        }
        let start = bits.read(8)?;
        let count = bits.read(4)? + 2;
        if usize::from(count) > length - output.len() {
            return Err(INVALID_SIZE);
        }
        for offset in 0..count {
            let byte = window[usize::from(start.wrapping_add(offset))];
            output.push(byte);
            window[usize::from(next)] = byte;
            next = next.wrapping_add(1);
        }
    }
    Ok(output)
}

pub(super) fn spb(bytes: &[u8], length: usize) -> Result<Vec<u8>, NsaError> {
    let (dimensions, payload) = bytes.split_first_chunk::<4>().ok_or(TRUNCATED)?;
    let width = usize::from(u16::from_be_bytes([dimensions[0], dimensions[1]]));
    let height = usize::from(u16::from_be_bytes([dimensions[2], dimensions[3]]));
    if width == 0 || height == 0 {
        return Err(NsaError::InvalidArchive("invalid SPB dimensions"));
    }
    const HEADER: usize = 54;
    let stride = (width * 3).next_multiple_of(4);
    let total = stride
        .checked_mul(height)
        .and_then(|pixels| HEADER.checked_add(pixels))
        // Some NSA entries round the BMP file size up to a four-byte boundary.
        .filter(|&total| total == length || total.checked_next_multiple_of(4) == Some(length))
        .ok_or(INVALID_SIZE)?;
    let pixel_count = width * height;
    let minimum_bits = 3 * (8 + 3 * ((pixel_count - 1).div_ceil(4) as u64));
    if minimum_bits > (payload.len() as u64).saturating_mul(8) {
        return Err(TRUNCATED);
    }

    let mut bitmap = buffer(total)?;
    bitmap.resize(total, 0);
    bitmap[..2].copy_from_slice(b"BM");
    bitmap[2..6].copy_from_slice(&(total as u32).to_le_bytes());
    bitmap[10..14].copy_from_slice(&(HEADER as u32).to_le_bytes());
    bitmap[14..18].copy_from_slice(&40u32.to_le_bytes());
    bitmap[18..22].copy_from_slice(&(width as u32).to_le_bytes());
    bitmap[22..26].copy_from_slice(&(height as u32).to_le_bytes());
    bitmap[26..28].copy_from_slice(&1u16.to_le_bytes());
    bitmap[28..30].copy_from_slice(&24u16.to_le_bytes());

    let mut bits = BitReader::new(payload);
    for channel in 0..3 {
        let mut write_pixel = |index: usize, value: u8| {
            let row = index / width;
            let column = index % width;
            // SPB alternates row direction; a positive-height BMP stores the bottom row first.
            let column = if row.is_multiple_of(2) {
                column
            } else {
                width - column - 1
            };
            let offset = HEADER + (height - row - 1) * stride + column * 3 + channel;
            bitmap[offset] = value;
        };
        let mut value = bits.read(8)?;
        write_pixel(0, value);
        for group in (1..pixel_count).step_by(4) {
            let mode = bits.read(3)?;
            let bits_per_value = match mode {
                0 => 0,
                7 => bits.read(1)? + 1,
                _ => mode + 2,
            };
            for delta_index in 0..4 {
                if bits_per_value == 8 {
                    value = bits.read(8)?;
                } else if bits_per_value != 0 {
                    let code = bits.read(bits_per_value)?;
                    value = if code & 1 == 1 {
                        value.wrapping_add(code / 2 + 1)
                    } else {
                        value.wrapping_sub(code / 2)
                    };
                }
                let pixel = group + delta_index;
                if pixel < pixel_count {
                    write_pixel(pixel, value);
                }
            }
        }
    }
    Ok(bitmap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lzss_accepts_literal_followed_by_overlapping_match() {
        // Literal 0x41, then a 17-byte match beginning on that literal's window slot.
        let packed = [0xa0, 0xbb, 0xfc];
        assert_eq!(lzss(&packed, 18).unwrap(), b"AAAAAAAAAAAAAAAAAA");
        assert!(lzss(&packed, 17).is_err());
        assert!(lzss(&packed[..2], 18).is_err());
    }

    #[test]
    fn spb_flips_odd_scanlines_and_pads_bmp_rows() {
        // Three 2x2 planes. Blue uses +1 deltas, green and red repeat their initial byte.
        let packed = [0, 2, 0, 2, 1, 0xef, 0x0a, 0x02, 0x80];
        let bmp = spb(&packed, 70).unwrap();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(
            &bmp[54..],
            [4, 10, 20, 3, 10, 20, 0, 0, 1, 10, 20, 2, 10, 20, 0, 0]
        );
        assert_eq!(spb(&packed, 72).unwrap(), bmp);
        assert!(spb(&packed, 69).is_err());
        assert!(spb(&packed, 71).is_err());
        assert!(spb(&packed[..8], 70).is_err());
    }
}
