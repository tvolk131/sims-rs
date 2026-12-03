//! Reading the neighborhood's IFF files: the stream reader, resources, the
//! lot filter mask and string tables.

use super::*;
use std::borrow::Cow;

/// Native serialized chunk stream matching `0x464f49` + `0x464ec1` + `0x464885`:
/// - when `flags & 0x10 == 0` (and `run_swap_callback` is true, as in `0x464e7a`),
///   native `0x464f49` sets `byte[0] = 1` and byte-swaps `version` (`bytes[4..8]`),
/// - otherwise `version` is little-endian and `big_endian = bytes[0] != 0`,
/// - stream reads start at byte 12 without inspecting `bytes[8..12]`.
pub(super) struct NativeStream<'a> {
    bytes: &'a [u8],
    pub(super) pos: usize,
    big_endian: bool,
}

impl<'a> NativeStream<'a> {
    pub(super) fn open(
        bytes: &'a [u8],
        flags: u16,
        run_swap_callback: bool,
    ) -> Option<(Self, i32)> {
        if bytes.len() < 12 {
            return None;
        }
        let swapped_header = run_swap_callback && (flags & 0x10) == 0;
        let version = if swapped_header {
            i32::from_be_bytes(bytes[4..8].try_into().unwrap())
        } else {
            i32::from_le_bytes(bytes[4..8].try_into().unwrap())
        };
        let big_endian = swapped_header || bytes[0] != 0;
        Some((
            Self {
                bytes,
                pos: 12,
                big_endian,
            },
            version,
        ))
    }

    pub(super) fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    pub(super) fn u8(&mut self) -> Option<u8> {
        let &b = self.bytes.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn i16(&mut self) -> Option<i16> {
        let b = self.bytes.get(self.pos..self.pos + 2)?;
        self.pos += 2;
        Some(if self.big_endian {
            i16::from_be_bytes([b[0], b[1]])
        } else {
            i16::from_le_bytes([b[0], b[1]])
        })
    }

    pub(super) fn i32(&mut self) -> Option<i32> {
        let b = self.bytes.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(if self.big_endian {
            i32::from_be_bytes([b[0], b[1], b[2], b[3]])
        } else {
            i32::from_le_bytes([b[0], b[1], b[2], b[3]])
        })
    }

    pub(super) fn skip_cstr_padded(&mut self) -> Option<()> {
        let rel_nul = self.bytes[self.pos..].iter().position(|&b| b == 0)?;
        self.pos += rel_nul + 1;
        if (self.pos & 1) != 0 && self.pos < self.bytes.len() {
            self.pos += 1;
        }
        Some(())
    }
}

pub(super) fn read_lot_filter_mask(iff: &NativeIff) -> Option<u16> {
    // 0x427f21 / 0x464e6d / 0x4e1e58..0x4e1e62: requires SIMI 1 to be present;
    // once found, 0x464ec1 opens the stream at byte 12 using byte[0] (or
    // 0x464f49 when flags & 0x10 == 0) for byte order without checking `IMIS`,
    // and 0x46cfb3 reads 64 globals for any version >= 0x41 (globals[37] at 0x427f46).
    let (data, flags) = iff.get(b"SIMI", 1)?;
    let Some((mut s, version)) = NativeStream::open(data, flags, true) else {
        return Some(0);
    };
    if version < 0x41 {
        return Some(0);
    }
    s.pos = s.pos.saturating_add(37 * 2);
    Some(s.i16().unwrap_or(0) as u16)
}

#[derive(Debug, Clone, Copy)]
struct NativeResource {
    offset: usize,
    tag: [u8; 4],
    id: u16,
    flags: u16,
}

/// Native IFF 2.0/2.5 reader matching `0x41c2d6..0x41c601` and `0x41d316..0x41d36e`:
/// - checks all 64 header bytes against the wildcard template at `0x6c2128` and
///   requires version `2.0` or `2.5`,
/// - for 2.5 with a nonzero resource-map offset, reads the `rsmp` chunk at that
///   offset and skips the physical scan (`0x41c500`), rejecting invalid offsets,
/// - on resource lookup, seeks to the entry's offset and checks only the chunk's
///   4-byte type tag and bounds (`0x41d32a..0x41d341`), matching native lookup.
pub(super) struct NativeIff {
    bytes: Vec<u8>,
    by_key: BTreeMap<([u8; 4], u16, u8), NativeResource>,
}

impl NativeIff {
    pub(super) fn parse(bytes: Vec<u8>) -> Option<Self> {
        const HEADER_TEMPLATE: &[u8; 64] =
            b"IFF FILE *.*:TYPE FOLLOWED BY SIZE\0 JAMIE DOORNBOS & MAXIS 1****";
        const CHUNK_HEADER_SIZE: usize = 76;
        const MAX_PAYLOAD_SIZE: usize = 0x4000_0000;

        let header = bytes.get(..64)?;
        for (&expected, &actual) in HEADER_TEMPLATE.iter().zip(header.iter()) {
            if expected != b'*' && expected != actual {
                return None;
            }
        }
        let is_25 = match (header[9], header[11]) {
            (b'2', b'0') => false,
            (b'2', b'5') => true,
            _ => return None,
        };

        let mut by_key: BTreeMap<([u8; 4], u16, u8), NativeResource> = BTreeMap::new();
        let mut used_map = false;

        if is_25 {
            let rsmp_offset = u32::from_be_bytes(header[60..64].try_into().unwrap()) as usize;
            if rsmp_offset != 0 {
                // 0x41c3c3..0x41c3dd: rsmp chunk header must exist at rsmp_offset,
                // be live (not deleted), and carry tag `rsmp`.
                let hdr = bytes.get(rsmp_offset..rsmp_offset.checked_add(CHUNK_HEADER_SIZE)?)?;
                let tag: [u8; 4] = hdr[0..4].try_into().unwrap();
                let length = u32::from_be_bytes(hdr[4..8].try_into().unwrap()) as usize;
                let flags = u16::from_be_bytes(hdr[10..12].try_into().unwrap());
                if tag != *b"rsmp" || (flags & IFF_DELETED) != 0 {
                    return None;
                }
                // 0x41c468..0x41c4dd: reading or parsing the rsmp payload may
                // succeed (skipping physical scan) or fall back to physical scan
                // when the map payload is unusable or lists `rsmp` ID 0.
                let payload_len = length.checked_sub(CHUNK_HEADER_SIZE);
                let payload = payload_len
                    .filter(|&n| n <= MAX_PAYLOAD_SIZE)
                    .and_then(|_| {
                        bytes.get(rsmp_offset + CHUNK_HEADER_SIZE..rsmp_offset.checked_add(length)?)
                    });
                if let Some(payload) = payload
                    && let Some((parsed_by_key, lists_self)) = parse_native_rsmp(payload)
                    && !lists_self
                {
                    by_key = parsed_by_key;
                    used_map = true;
                }
            }
        }

        if !used_map {
            // 0x41c510..0x41c5f8: physical chunk scan from offset 64 until EOF
            // or invalid chunk size; deleted chunks are skipped and `rsmp` is dropped.
            let mut pos = 64usize;
            while let Some(hdr) = pos
                .checked_add(CHUNK_HEADER_SIZE)
                .and_then(|end| bytes.get(pos..end))
            {
                let tag: [u8; 4] = hdr[0..4].try_into().unwrap();
                let length = u32::from_be_bytes(hdr[4..8].try_into().unwrap()) as usize;
                let id = u16::from_be_bytes(hdr[8..10].try_into().unwrap());
                let flags = u16::from_be_bytes(hdr[10..12].try_into().unwrap());
                if !(CHUNK_HEADER_SIZE..=MAX_PAYLOAD_SIZE).contains(&length) {
                    break;
                }
                if (flags & IFF_DELETED) == 0 && tag != *b"rsmp" {
                    let key = (tag, id, (flags >> 8) as u8);
                    let res = NativeResource {
                        offset: pos,
                        tag,
                        id,
                        flags,
                    };
                    by_key.insert(key, res);
                }
                let Some(next) = pos.checked_add(length) else {
                    break;
                };
                pos = next;
            }
        }

        Some(Self { bytes, by_key })
    }

    /// Reads the payload for `res`, verifying only bounds and matching chunk
    /// tag (`0x41d316..0x41d36e`), without requiring physical chunk ID parity.
    fn payload(&self, res: NativeResource) -> Option<&[u8]> {
        const CHUNK_HEADER_SIZE: usize = 76;
        const MAX_PAYLOAD_SIZE: usize = 0x4000_0000;

        let hdr_end = res.offset.checked_add(CHUNK_HEADER_SIZE)?;
        let hdr = self.bytes.get(res.offset..hdr_end)?;
        if &hdr[0..4] != res.tag.as_slice() {
            return None;
        }
        let length = u32::from_be_bytes(hdr[4..8].try_into().unwrap()) as usize;
        let payload_len = length.checked_sub(CHUNK_HEADER_SIZE)?;
        if payload_len > MAX_PAYLOAD_SIZE {
            return None;
        }
        let end = res.offset.checked_add(length)?;
        self.bytes.get(hdr_end..end)
    }

    pub(super) fn get(&self, tag: &[u8; 4], id: u16) -> Option<(&[u8], u16)> {
        let &res = self.by_key.get(&(*tag, id, 0))?;
        Some((self.payload(res)?, res.flags))
    }

    /// Returns every variant-0 (`(flags >> 8) == 0`) resource of `tag` with a
    /// non-negative signed 16-bit ID (`0..=32767`), sorted by ascending ID
    /// (`0x424b75..0x424c0b`, `0x41031b`, `0x41bad8`).
    pub(super) fn all_variant_zero_sorted(&self, tag: &[u8; 4]) -> Vec<(u16, &[u8], u16)> {
        self.by_key
            .range((*tag, 0, 0)..=(*tag, i16::MAX as u16, 0))
            .filter(|&(&(_, _, variant), _)| variant == 0)
            .filter_map(|(_, &res)| Some((res.id, self.payload(res)?, res.flags)))
            .collect()
    }
}

type ParsedRsmp = (BTreeMap<([u8; 4], u16, u8), NativeResource>, bool);

/// Parses a native `rsmp` stream (`0x41be90..0x41c04c`, `0x41b7cb..0x41b826`),
/// stopping immediately after the declared type/entry counts so trailing
/// padding bytes inside the `rsmp` chunk do not invalidate the index.
fn parse_native_rsmp(payload: &[u8]) -> Option<ParsedRsmp> {
    // 0x41c465 pushes 0 for the load callback, so rsmp uses payload[0] for byte order.
    let (mut s, _version) = NativeStream::open(payload, 0x10, false)?;
    let _unused_bytes = s.i32()?;
    let type_count = s.i32()?;
    let mut by_key: BTreeMap<([u8; 4], u16, u8), NativeResource> = BTreeMap::new();
    let mut lists_self = false;
    if type_count <= 0 {
        return Some((by_key, false));
    }
    let type_count = type_count as usize;
    if type_count.saturating_mul(8) > s.remaining() {
        return None;
    }
    for _ in 0..type_count {
        let entry_tag = (s.i32()? as u32).to_be_bytes();
        let entry_count = s.i32()?;
        if entry_count <= 0 {
            continue;
        }
        let entry_count = entry_count as usize;
        // Each entry holds 8 fixed bytes + NUL-terminated label (at least 1 byte;
        // 0x464c3e advances past the optional alignment byte without reading past EOF).
        if entry_count.saturating_mul(9) > s.remaining() {
            return None;
        }
        for _ in 0..entry_count {
            let offset = s.i32()? as u32 as usize;
            let id = s.i16()? as u16;
            let flags = s.i16()? as u16;
            s.skip_cstr_padded()?;
            if entry_tag == *b"rsmp" {
                if id == 0 && (flags >> 8) == 0 {
                    lists_self = true;
                }
                continue;
            }
            let key = (entry_tag, id, (flags >> 8) as u8);
            by_key.entry(key).or_insert(NativeResource {
                offset,
                tag: entry_tag,
                id,
                flags,
            });
        }
    }
    Some((by_key, lists_self))
}

pub(super) fn open_iff(path: &Path) -> Option<NativeIff> {
    NativeIff::parse(fs::read(path).ok()?)
}

/// Parses a legacy `\0CST` string-table chunk (`0x470178..0x470209`),
/// extracting `^...^`-delimited strings in file order.
pub(super) fn parse_cst_chunk(data: &[u8]) -> StringTable {
    let mut entries = Vec::new();
    let mut start: Option<usize> = None;
    for (i, &b) in data.iter().enumerate() {
        if b == b'^' {
            if let Some(s) = start.take() {
                let raw = &data[s..i];
                entries.push(TextEntry {
                    language: US_ENGLISH,
                    text: sims_formats::strings::decode(raw, US_ENGLISH),
                    comment: String::new(),
                    raw_text: raw.to_vec(),
                    raw_comment: Vec::new(),
                });
            } else {
                start = Some(i + 1);
            }
        }
    }
    StringTable {
        format: StringTableFormat::Terminated,
        entries,
    }
}

/// Loads a string table as the string loader 0x4702f9 does: `STR#` `id`
/// first (0x47031a), and a legacy `\0CST` chunk of the same ID
/// (`0x00435354`, 0x47033b) only when the `STR#` cannot be loaded.
///
/// The loader 0x46feac fails, and so lets the second call run, only when
/// the file has no such resource (0x46ff01..0x46ff15). Here that is a
/// resource [`NativeIff::get`] does not find or cannot read: none is
/// listed, or its entry points outside the file, at a chunk of another
/// tag or at an oversized one (0x41d316..0x41d36e). Whether each of those
/// read failures also makes the original's lookup return nothing is not
/// traced. A `STR#` that is there is always the table: the original reads
/// whatever bytes it holds. One that [`StringTable::parse_chunk`] cannot
/// read gives no table here, not the `CST` one.
pub(super) fn load_native_string_table(iff: &NativeIff, id: u16) -> Option<StringTable> {
    if let Some((data, flags)) = iff.get(b"STR#", id) {
        return StringTable::parse_chunk(data, flags).ok();
    }
    iff.get(b"\0CST", id).map(|(data, _)| parse_cst_chunk(data))
}

/// The bytes of the US English rows of a loaded string table, in the order
/// the loader 0x46feac files them:
///
/// - **Version -3** (`Format::Localized`, `0x46ffd5..0x470069`,
///   `0x470482`): each language transition resets the insertion cursor to
///   0, and later entries go in ahead of earlier blocks of the same
///   language.
/// - **Length-prefixed rows** (`Format::Pascal` and `Format::MacResource`,
///   0x4700d7): bytes 0xa1 become `o` and 0xd5 become `'`
///   (0x4700f5..0x47010b).
/// - Every other table keeps its rows and their bytes.
///
/// A row's bytes are its raw text, or its decoded text when it has no raw
/// bytes.
pub(super) fn native_us_entries(table: &StringTable) -> Vec<Cow<'_, [u8]>> {
    fn bytes(entry: &TextEntry) -> &[u8] {
        if entry.raw_text.is_empty() {
            entry.text.as_bytes()
        } else {
            &entry.raw_text
        }
    }
    let us = || table.entries.iter().filter(|e| e.language == US_ENGLISH);
    match table.format {
        StringTableFormat::Localized => {
            let mut out = Vec::new();
            let mut prev_lang: Option<u8> = None;
            let mut idx: usize = 0;
            for entry in &table.entries {
                if prev_lang != Some(entry.language) {
                    idx = 0;
                    prev_lang = Some(entry.language);
                }
                if entry.language != US_ENGLISH {
                    continue;
                }
                let pos = idx.min(out.len());
                out.insert(pos, Cow::Borrowed(bytes(entry)));
                idx += 1;
            }
            out
        }
        StringTableFormat::Pascal | StringTableFormat::MacResource => us()
            .map(|entry| {
                let raw = bytes(entry);
                if raw.iter().any(|&b| b == 0xa1 || b == 0xd5) {
                    Cow::Owned(
                        raw.iter()
                            .map(|&b| match b {
                                0xa1 => b'o',
                                0xd5 => b'\'',
                                b => b,
                            })
                            .collect(),
                    )
                } else {
                    Cow::Borrowed(raw)
                }
            })
            .collect(),
        StringTableFormat::Terminated | StringTableFormat::Commented => {
            us().map(|entry| Cow::Borrowed(bytes(entry))).collect()
        }
    }
}
