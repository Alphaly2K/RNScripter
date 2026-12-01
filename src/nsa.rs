// SPDX-License-Identifier: LGPL-2.1-only

mod codec;

use std::{borrow::Cow, collections::HashMap, error::Error, fmt, ops::Range};

/// A standard NSA index over archive bytes supplied by the caller.
#[derive(Debug)]
pub struct NsaArchive<'a> {
    bytes: Cow<'a, [u8]>,
    entries: HashMap<String, Entry>,
}

/// A SAR archive owns the bytes supplied by the host.
#[derive(Debug)]
pub struct SarArchive {
    bytes: Vec<u8>,
    entries: HashMap<String, Entry>,
}

/// A plain NS2 archive over bytes supplied by the host.
#[derive(Debug)]
pub struct Ns2Archive<'a> {
    bytes: Cow<'a, [u8]>,
    entries: HashMap<String, Range<usize>>,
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
            bytes: Cow::Borrowed(bytes),
            entries: parse_index(bytes, true)?,
        })
    }

    /// Parse an archive and retain ownership of the supplied bytes.
    pub fn from_owned(bytes: Vec<u8>) -> Result<NsaArchive<'static>, NsaError> {
        let entries = parse_index(&bytes, true)?;
        Ok(NsaArchive {
            bytes: Cow::Owned(bytes),
            entries,
        })
    }

    /// Check whether the index names a resource with a nonempty payload.
    pub fn contains_nonempty(&self, path: &str) -> bool {
        self.entries
            .get(&normalize(path))
            .is_some_and(|entry| !entry.range.is_empty())
    }

    /// Borrow an uncompressed resource by its case-insensitive archive path.
    pub fn read(&self, path: &str) -> Result<Option<&[u8]>, NsaError> {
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
    pub fn decode(&self, path: &str) -> Result<Option<Cow<'_, [u8]>>, NsaError> {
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

impl<'a> Ns2Archive<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, NsaError> {
        Self::parse_bytes(Cow::Borrowed(bytes))
    }

    /// Parse an archive and retain ownership of the supplied bytes.
    pub fn from_owned(bytes: Vec<u8>) -> Result<Ns2Archive<'static>, NsaError> {
        Ns2Archive::parse_bytes(Cow::Owned(bytes))
    }

    fn parse_bytes(bytes: Cow<'a, [u8]>) -> Result<Self, NsaError> {
        let error = match Self::parse_index(&bytes) {
            Ok(entries) => return Ok(Self { bytes, entries }),
            Err(error) => error,
        };
        // Some editions reserve one or two bytes before the archive header.
        for prefix in 1..=2 {
            if let Some((header, payload)) = bytes.split_at_checked(prefix)
                && header.iter().all(|&byte| byte == 0)
                && let Ok(mut entries) = Self::parse_index(payload)
            {
                for range in entries.values_mut() {
                    range.start += prefix;
                    range.end += prefix;
                }
                return Ok(Self { bytes, entries });
            }
        }
        Err(error)
    }

    fn parse_index(bytes: &[u8]) -> Result<HashMap<String, Range<usize>>, NsaError> {
        let Some((base, _)) = bytes.split_first_chunk::<4>() else {
            return Err(NsaError::InvalidArchive("truncated NS2 header"));
        };
        let base = u32::from_le_bytes(*base) as usize;
        let mut index = bytes
            .get(4..base)
            .ok_or(NsaError::InvalidArchive("NS2 data offset outside archive"))?;
        let mut start = base;
        let mut entries = HashMap::new();
        while let Some(rest) = index.strip_prefix(b"\"") {
            let quote = rest
                .iter()
                .position(|&byte| byte == b'"')
                .ok_or(NsaError::InvalidArchive("unterminated NS2 entry name"))?;
            let name = decode_archive_name(&rest[..quote])?;
            let Some((stored, next)) = rest[quote + 1..].split_first_chunk::<4>() else {
                return Err(NsaError::InvalidArchive("truncated NS2 entry length"));
            };
            let end = start
                .checked_add(u32::from_le_bytes(*stored) as usize)
                .filter(|&end| end <= bytes.len())
                .ok_or(NsaError::InvalidArchive("NS2 entry outside archive"))?;
            if entries.insert(normalize(&name), start..end).is_some() {
                return Err(NsaError::InvalidArchive("duplicate NS2 entry name"));
            }
            start = end;
            index = next;
        }
        if entries.is_empty() || index.len() > 1 {
            return Err(NsaError::InvalidArchive("invalid NS2 index"));
        }
        Ok(entries)
    }

    /// Borrow an asset by its case-insensitive path.
    pub fn read(&self, path: &str) -> Option<&[u8]> {
        Some(&self.bytes[self.entries.get(&normalize(path))?.clone()])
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
        let name = decode_archive_name(&index[..end])?;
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

fn decode_archive_name(bytes: &[u8]) -> Result<Cow<'_, str>, NsaError> {
    encoding_rs::SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(bytes)
        .filter(|name| !name.is_empty())
        .ok_or(NsaError::InvalidArchive("invalid CP932 entry name"))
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
    fn ns2_entries_follow_the_index_order_and_validate_their_boundaries() {
        let mut index = Vec::new();
        for (name, length) in [
            (b"\"bg\\\x83\x5c.bmp\"".as_slice(), 3_u32),
            (b"\"data.bin\"", 4),
        ] {
            index.extend_from_slice(name);
            index.extend_from_slice(&length.to_le_bytes());
        }
        index.push(b'e');
        let mut bytes = vec![0, 0];
        bytes.extend_from_slice(&((4 + index.len()) as u32).to_le_bytes());
        bytes.extend(index);
        bytes.extend(b"rgbDATA");
        for slice in [&bytes[..], &bytes[2..]] {
            let archive = Ns2Archive::parse(slice).unwrap();
            assert_eq!(archive.read("BG/ソ.BMP"), Some(&b"rgb"[..]));
            assert_eq!(archive.read("data.bin"), Some(&b"DATA"[..]));
            assert!(Ns2Archive::parse(&slice[..slice.len() - 1]).is_err());
        }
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
