// SPDX-License-Identifier: LGPL-2.1-only

mod codec;

use std::{borrow::Cow, collections::HashMap, error::Error, fmt, ops::Range};

/// A standard NSA index borrowing the archive bytes supplied by the caller.
#[derive(Debug)]
pub struct NsaArchive<'a> {
    bytes: &'a [u8],
    entries: HashMap<String, Entry>,
}

/// A SAR archive owns the bytes supplied by the host.
#[derive(Debug)]
pub struct SarArchive {
    bytes: Vec<u8>,
    entries: HashMap<String, Entry>,
}

#[derive(Debug)]
struct Entry {
    range: Range<usize>,
    codec: u8,
    unpacked: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NsaError {
    InvalidArchive(&'static str),
    UnsupportedCodec(u8),
}

impl fmt::Display for NsaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArchive(reason) => write!(f, "invalid resource archive: {reason}"),
            Self::UnsupportedCodec(codec) => write!(f, "unsupported NSA compression type {codec}"),
        }
    }
}

impl Error for NsaError {}

impl<'a> NsaArchive<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, NsaError> {
        Ok(Self {
            bytes,
            entries: parse_index(bytes, true)?,
        })
    }

    /// Borrow an uncompressed resource by its case-insensitive archive path.
    pub fn read(&self, path: &str) -> Result<Option<&'a [u8]>, NsaError> {
        let Some(entry) = self.entries.get(&normalize(path)) else {
            return Ok(None);
        };
        if entry.codec != 0 {
            return Err(NsaError::UnsupportedCodec(entry.codec));
        }
        Ok(Some(&self.bytes[entry.range.clone()]))
    }

    /// Borrow an uncompressed resource or decode it into an owned buffer.
    /// SPB entries produce 24-bit BMP data. Compressed output is limited to 256 MiB per entry.
    pub fn decode(&self, path: &str) -> Result<Option<Cow<'a, [u8]>>, NsaError> {
        let Some(entry) = self.entries.get(&normalize(path)) else {
            return Ok(None);
        };
        let bytes = &self.bytes[entry.range.clone()];
        let data = match entry.codec {
            0 => Cow::Borrowed(bytes),
            1 => Cow::Owned(codec::spb(bytes, entry.unpacked)?),
            2 => Cow::Owned(codec::lzss(bytes, entry.unpacked)?),
            id => return Err(NsaError::UnsupportedCodec(id)),
        };
        Ok(Some(data))
    }
}

impl SarArchive {
    pub fn parse(bytes: Vec<u8>) -> Result<Self, NsaError> {
        let entries = parse_index(&bytes, false)?;
        Ok(Self { bytes, entries })
    }

    /// Borrow a resource by its case-insensitive archive path.
    pub fn read(&self, path: &str) -> Option<&[u8]> {
        let entry = self.entries.get(&normalize(path))?;
        Some(&self.bytes[entry.range.clone()])
    }
}

fn parse_index(bytes: &[u8], nsa: bool) -> Result<HashMap<String, Entry>, NsaError> {
    let Some((header, _)) = bytes.split_first_chunk::<6>() else {
        return Err(NsaError::InvalidArchive("truncated header"));
    };
    let count = usize::from(u16::from_be_bytes([header[0], header[1]]));
    let base = u32::from_be_bytes([header[2], header[3], header[4], header[5]]) as usize;
    let mut index = bytes
        .get(header.len()..base)
        .ok_or(NsaError::InvalidArchive("data offset outside archive"))?;
    let field_size = if nsa { 13 } else { 8 };
    if count > index.len() / (field_size + 2) {
        return Err(NsaError::InvalidArchive("truncated index"));
    }
    let mut entries = HashMap::with_capacity(count);
    for _ in 0..count {
        let end = index
            .iter()
            .position(|&byte| byte == 0)
            .ok_or(NsaError::InvalidArchive("unterminated entry name"))?;
        let name = encoding_rs::SHIFT_JIS
            .decode_without_bom_handling_and_without_replacement(&index[..end])
            .filter(|name| !name.is_empty())
            .ok_or(NsaError::InvalidArchive("invalid CP932 entry name"))?;
        let Some((fields, next)) = index[end + 1..].split_at_checked(field_size) else {
            return Err(NsaError::InvalidArchive("truncated entry fields"));
        };
        index = next;

        let (codec, fields) = if nsa {
            (fields[0], &fields[1..])
        } else {
            (0, fields)
        };
        let relative = u32::from_be_bytes(fields[..4].try_into().unwrap()) as usize;
        let stored = u32::from_be_bytes(fields[4..8].try_into().unwrap()) as usize;
        let unpacked = if nsa {
            u32::from_be_bytes(fields[8..12].try_into().unwrap()) as usize
        } else {
            stored
        };
        if codec == 0 && stored != unpacked {
            return Err(NsaError::InvalidArchive(
                "uncompressed entry length mismatch",
            ));
        }
        let start = base
            .checked_add(relative)
            .ok_or(NsaError::InvalidArchive("entry offset overflow"))?;
        let end = start
            .checked_add(stored)
            .filter(|&end| end <= bytes.len())
            .ok_or(NsaError::InvalidArchive("entry outside archive"))?;
        let entry = Entry {
            range: start..end,
            codec,
            unpacked,
        };
        if entries.insert(normalize(&name), entry).is_some() {
            return Err(NsaError::InvalidArchive("duplicate entry name"));
        }
    }

    let mut ranges: Vec<_> = entries
        .values()
        .map(|entry| &entry.range)
        .filter(|range| !range.is_empty())
        .collect();
    ranges.sort_unstable_by_key(|range| range.start);
    if ranges.windows(2).any(|pair| pair[0].end > pair[1].start) {
        return Err(NsaError::InvalidArchive("overlapping entry data"));
    }
    Ok(entries)
}

fn normalize(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(second_offset: u32) -> Vec<u8> {
        let first = b"DATA\\\x83\x5c.TXT\0";
        let second = b"packed.bmp\0";
        let base = (6 + first.len() + second.len() + 2 * 13) as u32;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&2_u16.to_be_bytes());
        bytes.extend_from_slice(&base.to_be_bytes());
        for (name, codec, offset, stored, unpacked) in [
            (&first[..], 0, 0_u32, 4_u32, 4_u32),
            (&second[..], 1, second_offset, 3, 12),
        ] {
            bytes.extend_from_slice(name);
            bytes.push(codec);
            bytes.extend_from_slice(&offset.to_be_bytes());
            bytes.extend_from_slice(&stored.to_be_bytes());
            bytes.extend_from_slice(&unpacked.to_be_bytes());
        }
        bytes.extend_from_slice(b"text123");
        bytes
    }

    #[test]
    fn reads_cp932_name_and_exact_indexed_span() {
        let bytes = archive(4);
        let archive = NsaArchive::parse(&bytes).unwrap();
        assert_eq!(archive.read("data/ソ.txt").unwrap(), Some(&b"text"[..]));
        assert_eq!(archive.read("missing").unwrap(), None);
        assert_eq!(
            archive.read("PACKED.BMP"),
            Err(NsaError::UnsupportedCodec(1))
        );
    }

    #[test]
    fn sar_entries_use_eight_metadata_bytes_and_preserve_cp932_paths() {
        let name = b"BG\\\x83\x5c.BMP\0";
        let base = (6 + name.len() + 8) as u32;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&1_u16.to_be_bytes());
        bytes.extend_from_slice(&base.to_be_bytes());
        bytes.extend_from_slice(name);
        bytes.extend_from_slice(&0_u32.to_be_bytes());
        bytes.extend_from_slice(&3_u32.to_be_bytes());
        bytes.extend_from_slice(b"bmp");
        let archive = SarArchive::parse(bytes.clone()).unwrap();
        assert_eq!(archive.read("bg/ソ.bmp"), Some(&b"bmp"[..]));
        bytes.pop();
        assert!(matches!(
            SarArchive::parse(bytes),
            Err(NsaError::InvalidArchive("entry outside archive"))
        ));
    }

    #[test]
    fn rejects_overlapping_and_truncated_data() {
        assert!(matches!(
            NsaArchive::parse(&archive(3)),
            Err(NsaError::InvalidArchive("overlapping entry data"))
        ));
        let bytes = archive(4);
        assert!(matches!(
            NsaArchive::parse(&bytes[..bytes.len() - 1]),
            Err(NsaError::InvalidArchive("entry outside archive"))
        ));
    }
}
