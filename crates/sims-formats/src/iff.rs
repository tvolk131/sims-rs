use crate::Result;
use crate::reader::{Reader, western};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// A chunk flag: the chunk is deleted, free space to be reused.
pub const DELETED: u16 = 4;

const FILE_HEADER_SIZE: usize = 64;
const CHUNK_HEADER_SIZE: usize = 76;
/// Upper bound on distinct 4-byte chunk type groups in a resource map.
/// Real Maxis IFFs use at most a few dozen types; capping here prevents
/// hostile sparse maps with millions of empty type groups from exhausting
/// memory in `types` / `seen_tags`.
const MAX_RSMP_TYPES: usize = 65_536;
const SIGNATURE_25: &[u8; 60] = b"IFF FILE 2.5:TYPE FOLLOWED BY SIZE\0 JAMIE DOORNBOS & MAXIS 1";

/// A chunk's header fields and payload, independent of an IFF's layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkData {
    pub tag: [u8; 4],
    pub id: u16,
    pub flags: u16,
    pub label: String,
    pub data: Vec<u8>,
}

/// Writes a fresh Maxis IFF 2.5 in the supplied chunk order, without a
/// resource map. Labels use the same Windows-1252 encoding as [`Iff::parse`].
pub fn write(chunks: &[ChunkData]) -> Result<Vec<u8>> {
    let mut bytes = SIGNATURE_25.to_vec();
    bytes.resize(FILE_HEADER_SIZE, 0);
    for chunk in chunks {
        let offset = bytes.len();
        let size = u32::try_from(chunk.data.len())
            .ok()
            .and_then(|size| size.checked_add(CHUNK_HEADER_SIZE as u32))
            .ok_or_else(|| crate::Error::new(offset, "IFF chunk size exceeds 32 bits"))?;
        let label = crate::far::encode_name(&chunk.label)
            .filter(|label| label.len() <= 64 && !label.contains(&0))
            .ok_or_else(|| crate::Error::new(offset, "invalid IFF chunk label"))?;
        bytes.extend(chunk.tag);
        bytes.extend(size.to_be_bytes());
        bytes.extend(chunk.id.to_be_bytes());
        bytes.extend(chunk.flags.to_be_bytes());
        bytes.extend(label);
        bytes.resize(offset + CHUNK_HEADER_SIZE, 0);
        bytes.extend(&chunk.data);
    }
    Ok(bytes)
}

#[derive(Debug, Clone)]
pub struct Chunk {
    pub tag: [u8; 4],
    pub id: u16,
    pub flags: u16,
    pub label: String,
    pub offset: usize,
    pub payload: Range<usize>,
}
impl Chunk {
    pub fn kind(&self) -> String {
        String::from_utf8_lossy(&self.tag).into_owned()
    }
}
#[derive(Debug, Clone)]
pub struct Iff {
    pub bytes: Vec<u8>,
    /// Every chunk in file order, deleted and replaced ones included. The
    /// game's resources are [`Iff::get`], [`Iff::all`] and
    /// [`Iff::resource_order`].
    pub chunks: Vec<Chunk>,
    resources: Resources,
}

/// The resources an IFF file holds, as the original's IFFResFile3 table
/// keeps them (the open is 0x41c252, the map reader 0x41be90). A
/// resource's key is its type, its ID and the high byte of its flags
/// (0x41d92b compares exactly those).
///
/// - Without a resource map, the live chunks in file order (0x41c506
///   loop). A deleted chunk is skipped whatever its key: its size only
///   counts as free space (0x41c542). A chunk whose key an earlier chunk
///   has replaces it and takes its place in the order: the table insert
///   hands back the entry already there (0x41b886, 0x41b975), and the
///   open overwrites its offset, flags and label (0x41c57f..0x41c5db).
/// - With a version-0 resource map, the map's entries in its order. The
///   reader empties the table first (0x41bee7). Of two entries with one
///   key, the first is kept: the second's insert into the type's table
///   (0x41c032) leaves the first. A live chunk the map does not list is
///   not a resource. A map that lists a resource map with ID 0 and flags'
///   high byte 0 is ignored: the open finds that key (0x41c4c2), empties
///   the table (0x41c4ce) and reads the chunks as if there were no map.
///
/// Either way the open then drops the `rsmp` type (0x41c5f8).
#[derive(Debug, Clone, Default)]
struct Resources {
    /// Indices into [`Iff::chunks`] by type, in resource order.
    order: BTreeMap<[u8; 4], Vec<usize>>,
    /// Indices into [`Iff::chunks`] by key.
    by_key: BTreeMap<([u8; 4], u16, u8), usize>,
    /// The flags the resource map lists for a resource, by index into
    /// [`Iff::chunks`]; see [`Iff::resource_flags`].
    map_flags: BTreeMap<usize, u16>,
    /// Where in [`Iff::bytes`] the label the resource map lists for a
    /// resource is, by index into [`Iff::chunks`]; see
    /// [`Iff::resource_label_bytes`].
    map_labels: BTreeMap<usize, Range<usize>>,
    /// Why the resource map could not be used. The table is then the
    /// chunks read as if there were no map, so lookups still work, but
    /// [`Iff::resource_order`] fails.
    map_error: Option<crate::Error>,
}

/// Compact header metadata for a single chunk used by both [`Iff::parse`] and
/// the streaming [`Iff::scan_types`] / [`Iff::scan_types_from_reader`] scanners.
#[derive(Debug, Clone, Copy)]
struct ChunkStub {
    tag: [u8; 4],
    id: u16,
    flags: u16,
    offset: usize,
    payload_start: usize,
    payload_end: usize,
}

#[derive(Debug, Clone, Copy)]
struct RawRsmpEntry {
    offset: u32,
    id: u16,
    flags: u16,
    /// Where the entry's label (without its NUL) starts and ends within the
    /// map's payload. The streaming scanner, which keeps no labels, leaves
    /// it empty.
    label: (usize, usize),
}

struct RawRsmp {
    types: Vec<([u8; 4], Range<usize>)>,
    entries: Vec<RawRsmpEntry>,
}

/// Parses a version-0 `rsmp` chunk without allocating a `BTreeMap` or decoding
/// entry label `String`s, enforcing the exact same validation and error
/// offsets as [`ResourceMap::parse`].
///
/// Returns `Ok(None)` when the map lists an `rsmp` entry with ID 0 and high
/// flag byte 0 (causing the map to be ignored).
/// The most label bytes the original keeps: it reads a resource's label
/// into a 64-byte buffer (`0x41c14f`, `0x41c582`), and the copy
/// (`0x46f748`) stops one short to keep the NUL.
const RESOURCE_LABEL_MAX: usize = 63;
/// How 0x464c3e reads a resource-map label starting at `start` of `data`:
/// the length it keeps and where it moves on to, before aligning. It keeps
/// the bytes before the NUL, at most 63 (0x46f748), and moves on by those
/// and one (0x464ccb). Only those 63 bytes are looked at: a label with no
/// NUL among them is cut there, whatever follows (1.91 measures on to the
/// NUL, past the map when there is none, but keeps no more). `None` when
/// the map ends first.
fn map_label(data: &[u8], start: usize) -> Option<(usize, usize)> {
    let rest = data.get(start..)?;
    match rest.iter().take(RESOURCE_LABEL_MAX).position(|&b| b == 0) {
        Some(len) => Some((len, start + len + 1)),
        None if rest.len() > RESOURCE_LABEL_MAX => {
            Some((RESOURCE_LABEL_MAX, start + RESOURCE_LABEL_MAX + 1))
        }
        None => None,
    }
}
/// Whether the map's bytes from `pos` on, after its last entry, are the
/// unread end of that entry's label cut at 63 bytes: the rest of it, its
/// NUL and the pad to an even offset. 1.91 stops after the last entry and
/// never reads them; any other leftover bytes are still refused.
fn is_cut_label_tail(data: &[u8], pos: usize) -> bool {
    data[pos..].iter().position(|&b| b == 0).is_some_and(|nul| {
        let end = pos + nul + 1;
        end + (end & 1) == data.len()
    })
}
fn parse_rsmp_raw(data: &[u8]) -> Result<Option<RawRsmp>> {
    let mut r = Reader::new(data);
    if r.take(8)? != [0; 8] || r.take(4)? != b"pmsr" {
        return r.fail("unsupported resource-map stream header");
    }
    let _unused_bytes = r.u32()?;
    let count = r.u32()? as usize;
    if count > MAX_RSMP_TYPES {
        return r.fail("resource map exceeds type-group limit");
    }
    r.count(count, 8)?;
    let mut types: Vec<([u8; 4], Range<usize>)> = Vec::with_capacity(count);
    let mut seen_tags: Option<BTreeSet<[u8; 4]>> = (count > 32).then(BTreeSet::new);
    let mut entries: Vec<RawRsmpEntry> = Vec::new();
    // The kept length of the last label read, while it is the last thing
    // read.
    let mut last_label = 0;
    for _ in 0..count {
        let tag = r.u32()?.to_be_bytes();
        let n = r.u32()? as usize;
        r.count(n, 10)?;
        last_label = 0;
        let start = entries.len();
        entries.reserve(n);
        for _ in 0..n {
            let offset = r.u32()?;
            let id = r.u16()?;
            let flags = r.u16()?;
            // 0x464c3e copies at most 63 of the label's bytes and moves on
            // by the bytes it copied and one for the NUL (0x464ccb), so a
            // longer label's next entry starts inside it.
            let start = r.pos;
            let Some((len, next)) = map_label(data, start) else {
                return r.fail("unterminated string");
            };
            r.pos = next;
            last_label = len;
            let label = (start, start + len);
            if r.pos & 1 != 0 {
                r.skip(1)?;
            }
            entries.push(RawRsmpEntry {
                offset,
                id,
                flags,
                label,
            });
        }
        let duplicate = match &mut seen_tags {
            Some(set) => !set.insert(tag),
            None => types.iter().any(|(existing, _)| *existing == tag),
        };
        if duplicate {
            return r.fail("duplicate resource-map type");
        }
        types.push((tag, start..entries.len()));
    }
    if r.remaining() != 0 && !(last_label == RESOURCE_LABEL_MAX && is_cut_label_tail(data, r.pos)) {
        return r.fail("unconsumed resource-map bytes");
    }
    // Sort by tag to match `ResourceMap`'s `BTreeMap<[u8; 4], _>` iteration order.
    types.sort_unstable_by_key(|(tag, _)| *tag);
    if let Ok(pos) = types.binary_search_by_key(b"rsmp", |(tag, _)| *tag) {
        let range = types[pos].1.clone();
        if entries[range]
            .iter()
            .any(|e| e.id == 0 && e.flags >> 8 == 0)
        {
            return Ok(None);
        }
    }
    Ok(Some(RawRsmp { types, entries }))
}

fn decode_label_fast(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        String::new()
    } else if bytes.is_ascii() {
        // SAFETY-FREE: every ASCII byte is valid UTF-8.
        std::str::from_utf8(bytes)
            .expect("ASCII is valid UTF-8")
            .to_owned()
    } else {
        western(bytes)
    }
}

impl Resources {
    /// Adds a resource, or replaces the one with its key where it stands.
    /// With `first_wins`, a resource whose key is taken is dropped instead.
    fn add_stub(&mut self, tag: [u8; 4], id: u16, flags: u16, index: usize, first_wins: bool) {
        let key = (tag, id, (flags >> 8) as u8);
        let order = self.order.entry(tag).or_default();
        match self.by_key.insert(key, index) {
            None => order.push(index),
            Some(old) if first_wins => {
                self.by_key.insert(key, old);
            }
            Some(old) => {
                let at = order.iter().position(|&i| i == old).expect("listed");
                order[at] = index;
            }
        }
    }

    fn physical(chunks: &[Chunk]) -> Self {
        let mut resources = Self::default();
        for (index, chunk) in chunks.iter().enumerate() {
            if chunk.flags & DELETED == 0 {
                resources.add_stub(chunk.tag, chunk.id, chunk.flags, index, false);
            }
        }
        resources
    }

    /// The table for `bytes`: from its resource map if it has one. A
    /// resource map is never a resource itself: the open removes its type.
    fn build(bytes: &[u8], chunks: &[Chunk]) -> Self {
        let mut resources = Self::with_map(bytes, chunks);
        resources.order.remove(b"rsmp");
        resources.by_key.retain(|key, _| key.0 != *b"rsmp");
        resources
    }

    fn with_map(bytes: &[u8], chunks: &[Chunk]) -> Self {
        // Only 2.5 headers carry a map offset, in bytes 60..64. In 2.0
        // headers those bytes are the end of the signature text
        // ("...MAXIS 1996\0").
        let offset = if bytes.starts_with(b"IFF FILE 2.5:") {
            u32::from_be_bytes(bytes[60..64].try_into().unwrap()) as usize
        } else {
            0
        };
        if offset == 0 {
            return Self::physical(chunks);
        }
        match Self::mapped(bytes, chunks, offset) {
            Ok(Some(resources)) => resources,
            Ok(None) => Self::physical(chunks),
            Err(error) => Self {
                map_error: Some(error),
                ..Self::physical(chunks)
            },
        }
    }

    /// The table from the resource map at `offset`, or None when the map
    /// lists a map with ID 0.
    fn mapped(bytes: &[u8], chunks: &[Chunk], offset: usize) -> Result<Option<Self>> {
        // Chunks are in file order, so by offset.
        let at = |offset: usize| {
            chunks
                .binary_search_by_key(&offset, |c| c.offset)
                .ok()
                .map(|i| (i, &chunks[i]))
        };
        let map = at(offset)
            .filter(|(_, c)| c.tag == *b"rsmp" && c.flags & DELETED == 0)
            .ok_or_else(|| crate::Error::new(offset, "IFF resource map not found"))?
            .1;
        let Some(RawRsmp { types, entries }) = parse_rsmp_raw(&bytes[map.payload.clone()])? else {
            return Ok(None);
        };
        let mut resources = Self::default();
        for (tag, range) in types {
            for entry in &entries[range] {
                // A later entry with a key already listed is dropped
                // unread, as the original's table insert drops it.
                let key = (tag, entry.id, (entry.flags >> 8) as u8);
                if resources.by_key.contains_key(&key) {
                    continue;
                }
                // The entry's chunk must be there with the entry's key. Its
                // low flag bits are the map's to state. Kept stricter than
                // the original on purpose: 1.91 keys the resource by the
                // map entry's ID and flags' high byte alone (0x41b7cb,
                // 0x41bfdd), reads the chunk header wherever the entry's
                // offset points and checks only its type (0x41d313,
                // 0x41d33b). So there a chunk whose ID or high flag byte
                // differs is read under the map's key. An entry whose
                // offset lands on another type fails when it is read, and
                // one inside a chunk is read if a header of its type
                // happens to be there. Here such a map is refused
                // (`map_error`), and [`Iff::chunks`] keeps each chunk's
                // own ID. No file of the install has such an entry.
                let index = at(entry.offset as usize)
                    .filter(|(_, c)| {
                        c.tag == tag && c.id == entry.id && c.flags >> 8 == entry.flags >> 8
                    })
                    .ok_or_else(|| {
                        crate::Error::new(
                            entry.offset as usize,
                            "resource map entry disagrees with chunk header",
                        )
                    })?
                    .0;
                resources.add_stub(tag, entry.id, chunks[index].flags, index, true);
                resources.map_flags.insert(index, entry.flags);
                let (start, end) = entry.label;
                resources
                    .map_labels
                    .insert(index, map.payload.start + start..map.payload.start + end);
            }
        }
        Ok(Some(resources))
    }

    fn physical_stubs(stubs: &[ChunkStub], tags: &[[u8; 4]]) -> Self {
        let mut resources = Self::default();
        for (index, stub) in stubs.iter().enumerate() {
            if stub.flags & DELETED == 0 && tags.contains(&stub.tag) {
                resources.add_stub(stub.tag, stub.id, stub.flags, index, false);
            }
        }
        resources
    }

    fn mapped_stubs(
        rsmp_payload: &[u8],
        stubs: &[ChunkStub],
        tags: &[[u8; 4]],
    ) -> Result<Option<Self>> {
        let Some(raw) = parse_rsmp_raw(rsmp_payload)? else {
            return Ok(None);
        };
        Self::mapped_stubs_raw(raw, stubs, tags)
    }

    fn mapped_stubs_raw(
        RawRsmp { types, entries }: RawRsmp,
        stubs: &[ChunkStub],
        tags: &[[u8; 4]],
    ) -> Result<Option<Self>> {
        let mut resources = Self::default();
        let mut skipped_keys: BTreeSet<(u16, u8)> = BTreeSet::new();
        let mut hint = 0usize;
        for (tag, range) in types {
            let group = &entries[range];
            let keep = tags.contains(&tag);
            let track_dups = !keep && group.len() > 1;
            if track_dups {
                skipped_keys.clear();
            }
            for entry in group {
                let flags_hi = (entry.flags >> 8) as u8;
                if keep {
                    let key = (tag, entry.id, flags_hi);
                    if resources.by_key.contains_key(&key) {
                        continue;
                    }
                } else if track_dups && !skipped_keys.insert((entry.id, flags_hi)) {
                    continue;
                }
                let offset = entry.offset as usize;
                let found = if stubs.get(hint).is_some_and(|c| c.offset == offset) {
                    Some((hint, &stubs[hint]))
                } else {
                    stubs
                        .binary_search_by_key(&offset, |c| c.offset)
                        .ok()
                        .map(|i| (i, &stubs[i]))
                };
                let index = found
                    .filter(|(_, c)| {
                        c.tag == tag && c.id == entry.id && c.flags >> 8 == entry.flags >> 8
                    })
                    .ok_or_else(|| {
                        crate::Error::new(offset, "resource map entry disagrees with chunk header")
                    })?
                    .0;
                hint = index + 1;
                if keep {
                    resources.add_stub(tag, entry.id, stubs[index].flags, index, true);
                    resources.map_flags.insert(index, entry.flags);
                }
            }
        }
        Ok(Some(resources))
    }
}
impl Iff {
    pub fn parse(bytes: Vec<u8>) -> Result<Self> {
        let mut r = Reader::new(&bytes);
        let header = r.take(FILE_HEADER_SIZE)?;
        if !header.starts_with(b"IFF FILE 2.5:") && !header.starts_with(b"IFF FILE 2.0:") {
            return r.fail("invalid Maxis IFF signature");
        }
        let mut chunks = Vec::new();
        while r.remaining() > 0 {
            let offset = r.pos;
            let tag = r.take(4)?.try_into().unwrap();
            let length = r.be32()? as usize;
            if length < CHUNK_HEADER_SIZE {
                return r.fail("IFF chunk shorter than its 76-byte header");
            }
            let id = r.be16()?;
            let flags = r.be16()?;
            let label_bytes = r.take(64)?;
            let end = label_bytes.iter().position(|b| *b == 0).unwrap_or(64);
            let label = decode_label_fast(&label_bytes[..end]);
            let start = r.pos;
            r.skip(length - CHUNK_HEADER_SIZE)?;
            chunks.push(Chunk {
                tag,
                id,
                flags,
                label,
                offset,
                payload: start..r.pos,
            });
        }
        let resources = Resources::build(&bytes, &chunks);
        Ok(Self {
            bytes,
            chunks,
            resources,
        })
    }
    /// The flags the original reads a resource's byte order from
    /// (0x41d3a7): its resource map entry's when the file's map is used,
    /// else the chunk header's.
    pub fn resource_flags(&self, chunk: &Chunk) -> u16 {
        self.chunks
            .binary_search_by_key(&chunk.offset, |c| c.offset)
            .ok()
            .and_then(|index| self.resources.map_flags.get(&index))
            .copied()
            .unwrap_or(chunk.flags)
    }
    pub fn data(&self, chunk: &Chunk) -> &[u8] {
        &self.bytes[chunk.payload.clone()]
    }
    /// The label the original reads for the resource `chunk` (0x41cbe8, the
    /// table entry's +0x10), as raw Windows-1252 bytes without the NUL.
    ///
    /// When the file's resource map is used, that is the label the map lists
    /// for the resource: the map reader reads each entry's label into the
    /// entry (0x41b7cb, by 0x464c3e), and the chunk's own header label is
    /// never read. Without a map (or when the map is ignored or unusable),
    /// the open copies the label from the chunk header (0x41c57f..0x41c5db),
    /// so this is [`Iff::label_bytes`].
    ///
    /// Either way it is at most 63 bytes: both copy into a 64-byte buffer
    /// (`0x41c14f`, `0x41c582`), and the copy (`0x46f748`) keeps room for
    /// the NUL. A longer map label also moves where the map's next entry
    /// is read from: 0x464c3e moves on by the bytes it copied
    /// (`0x464ccb`), not by the label's length, and this reader does the
    /// same.
    ///
    /// `chunk` should be a resource ([`Iff::get`], [`Iff::all`]). For a
    /// chunk the map does not list, which the original cannot look up, this
    /// gives its header's label.
    pub fn resource_label_bytes(&self, chunk: &Chunk) -> &[u8] {
        let label = self
            .chunks
            .binary_search_by_key(&chunk.offset, |c| c.offset)
            .ok()
            .and_then(|index| self.resources.map_labels.get(&index))
            .map_or_else(
                || self.label_bytes(chunk),
                |range| &self.bytes[range.clone()],
            );
        &label[..label.len().min(RESOURCE_LABEL_MAX)]
    }
    /// Raw NUL-terminated Windows-1252 label bytes of `chunk` sliced directly
    /// from [`Iff::bytes`] without allocating. This is the chunk header's
    /// label; the original reads a resource's from the resource map when
    /// there is one ([`Iff::resource_label_bytes`]).
    pub fn label_bytes(&self, chunk: &Chunk) -> &[u8] {
        let raw = &self.bytes[chunk.offset + 12..chunk.offset + CHUNK_HEADER_SIZE];
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        &raw[..end]
    }
    /// Decodes `chunk`'s label lazily from [`Iff::bytes`], borrowing directly
    /// when pure ASCII.
    pub fn chunk_label(&self, chunk: &Chunk) -> Cow<'_, str> {
        let raw = self.label_bytes(chunk);
        if raw.is_ascii() {
            Cow::Borrowed(std::str::from_utf8(raw).expect("ASCII is valid UTF-8"))
        } else {
            Cow::Owned(western(raw))
        }
    }
    /// Walks chunk headers identically to [`Iff::parse`] (validating the
    /// complete file framing without allocating chunk labels or parsing `rsmp`)
    /// and returns the payload of the first physical chunk matching `tag`.
    /// Matches `Iff::parse(bytes)?.chunks.iter().find(|c| &c.tag == tag)`.
    pub fn find_first_physical(bytes: &[u8], target: &[u8; 4]) -> Result<Option<Vec<u8>>> {
        let mut r = Reader::new(bytes);
        let header = r.take(FILE_HEADER_SIZE)?;
        if !header.starts_with(b"IFF FILE 2.5:") && !header.starts_with(b"IFF FILE 2.0:") {
            return r.fail("invalid Maxis IFF signature");
        }
        let mut found: Option<Range<usize>> = None;
        while r.remaining() > 0 {
            let tag: [u8; 4] = r.take(4)?.try_into().unwrap();
            let length = r.be32()? as usize;
            if length < CHUNK_HEADER_SIZE {
                return r.fail("IFF chunk shorter than its 76-byte header");
            }
            let _id = r.be16()?;
            let _flags = r.be16()?;
            let _label = r.take(64)?;
            let start = r.pos;
            r.skip(length - CHUNK_HEADER_SIZE)?;
            if found.is_none() && &tag == target {
                found = Some(start..r.pos);
            }
        }
        Ok(found.map(|range| bytes[range].to_vec()))
    }
    /// Scans only the requested chunk `tags` from an in-memory IFF buffer,
    /// reading headers and `rsmp` zero-copy directly from `bytes` (zero chunk
    /// label allocations, zero `ResourceMap` `BTreeMap`s, zero non-target
    /// payload copies) while preserving the exact validation, resource
    /// ordering, and error diagnostics of [`Iff::parse`].
    pub fn scan_types(bytes: &[u8], tags: &[[u8; 4]]) -> Result<ScannedIff> {
        let file_len = bytes.len();
        if file_len < FILE_HEADER_SIZE {
            return Err(crate::Error::new(
                0,
                format!("need {FILE_HEADER_SIZE} bytes; only {file_len} remain"),
            ));
        }
        let header = &bytes[..FILE_HEADER_SIZE];
        if !header.starts_with(b"IFF FILE 2.5:") && !header.starts_with(b"IFF FILE 2.0:") {
            return Err(crate::Error::new(
                FILE_HEADER_SIZE,
                "invalid Maxis IFF signature",
            ));
        }
        let rsmp_offset = if header.starts_with(b"IFF FILE 2.5:") {
            u32::from_be_bytes(header[60..64].try_into().unwrap()) as usize
        } else {
            0
        };

        let mut stubs = Vec::new();
        let mut pos = FILE_HEADER_SIZE;
        while pos < file_len {
            let remaining = file_len - pos;
            if remaining < 4 {
                return Err(crate::Error::new(
                    pos,
                    format!("need 4 bytes; only {remaining} remain"),
                ));
            }
            if remaining < 8 {
                return Err(crate::Error::new(
                    pos + 4,
                    format!("need 4 bytes; only {} remain", remaining - 4),
                ));
            }
            let tag: [u8; 4] = bytes[pos..pos + 4].try_into().unwrap();
            let length = u32::from_be_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
            if length < CHUNK_HEADER_SIZE {
                return Err(crate::Error::new(
                    pos + 8,
                    "IFF chunk shorter than its 76-byte header",
                ));
            }
            if remaining < 10 {
                return Err(crate::Error::new(
                    pos + 8,
                    format!("need 2 bytes; only {} remain", remaining - 8),
                ));
            }
            if remaining < 12 {
                return Err(crate::Error::new(
                    pos + 10,
                    format!("need 2 bytes; only {} remain", remaining - 10),
                ));
            }
            if remaining < CHUNK_HEADER_SIZE {
                return Err(crate::Error::new(
                    pos + 12,
                    format!("need 64 bytes; only {} remain", remaining - 12),
                ));
            }
            let id = u16::from_be_bytes(bytes[pos + 8..pos + 10].try_into().unwrap());
            let flags = u16::from_be_bytes(bytes[pos + 10..pos + 12].try_into().unwrap());
            let payload_start = pos + CHUNK_HEADER_SIZE;
            let payload_len = length - CHUNK_HEADER_SIZE;
            let payload_end = payload_start
                .checked_add(payload_len)
                .ok_or_else(|| crate::Error::new(payload_start, "size overflow"))?;
            if payload_end > file_len {
                return Err(crate::Error::new(
                    payload_start,
                    format!(
                        "need {payload_len} bytes; only {} remain",
                        file_len - payload_start
                    ),
                ));
            }
            stubs.push(ChunkStub {
                tag,
                id,
                flags,
                offset: pos,
                payload_start,
                payload_end,
            });
            pos = payload_end;
        }

        let mut resources = if rsmp_offset == 0 {
            Resources::physical_stubs(&stubs, tags)
        } else {
            let map_stub = stubs
                .binary_search_by_key(&rsmp_offset, |c| c.offset)
                .ok()
                .map(|i| stubs[i])
                .filter(|c| c.tag == *b"rsmp" && c.flags & DELETED == 0);
            match map_stub {
                None => Resources {
                    map_error: Some(crate::Error::new(rsmp_offset, "IFF resource map not found")),
                    ..Resources::physical_stubs(&stubs, tags)
                },
                Some(stub) => match Resources::mapped_stubs(
                    &bytes[stub.payload_start..stub.payload_end],
                    &stubs,
                    tags,
                ) {
                    Ok(Some(res)) => res,
                    Ok(None) => Resources::physical_stubs(&stubs, tags),
                    Err(error) => Resources {
                        map_error: Some(error),
                        ..Resources::physical_stubs(&stubs, tags)
                    },
                },
            }
        };
        resources.order.remove(b"rsmp");
        resources.by_key.retain(|key, _| key.0 != *b"rsmp");

        let mut chunks = Vec::new();
        let mut order: BTreeMap<[u8; 4], Vec<usize>> = BTreeMap::new();
        for (tag, indices) in resources.order {
            let mut mapped_indices = Vec::with_capacity(indices.len());
            for stub_idx in indices {
                let stub = stubs[stub_idx];
                let out_idx = chunks.len();
                chunks.push(ScannedChunk {
                    tag: stub.tag,
                    id: stub.id,
                    flags: stub.flags,
                    offset: stub.offset,
                    data: bytes[stub.payload_start..stub.payload_end].to_vec(),
                });
                mapped_indices.push(out_idx);
            }
            order.insert(tag, mapped_indices);
        }
        Ok(ScannedIff {
            chunks,
            order,
            map_error: resources.map_error,
        })
    }
    /// Streaming header-only IFF scanner over a random-access byte source
    /// (`read_at(offset, buf)`). Walks every physical chunk header via a 4 KiB
    /// stack sliding window, skips megabytes of non-target payloads (such as
    /// `SPR2`), and reads only `rsmp` (if present) plus the resolved payloads
    /// of `tags`, preserving exact [`Iff::parse`] validation, resource
    /// ordering, and diagnostics on every byte sequence.
    pub fn scan_types_from_reader<E, F>(
        file_len: usize,
        read_at: F,
        tags: &[[u8; 4]],
    ) -> std::result::Result<ScannedIff, ScanError<E>>
    where
        F: FnMut(usize, &mut [u8]) -> std::result::Result<(), E>,
    {
        const WINDOW: usize = 4_096;
        struct WindowReader<F> {
            file_len: usize,
            read_at: F,
            window: [u8; WINDOW],
            win_start: usize,
            win_len: usize,
        }
        impl<E, F: FnMut(usize, &mut [u8]) -> std::result::Result<(), E>> WindowReader<F> {
            fn read_exact(
                &mut self,
                offset: usize,
                dst: &mut [u8],
                refill: bool,
            ) -> std::result::Result<(), E> {
                if dst.is_empty() {
                    return Ok(());
                }
                if offset >= self.win_start
                    && offset
                        .checked_add(dst.len())
                        .is_some_and(|end| end <= self.win_start + self.win_len)
                {
                    let rel = offset - self.win_start;
                    dst.copy_from_slice(&self.window[rel..rel + dst.len()]);
                    return Ok(());
                }
                if !refill || dst.len() > WINDOW {
                    return (self.read_at)(offset, dst);
                }
                let fill = WINDOW.min(self.file_len - offset);
                (self.read_at)(offset, &mut self.window[..fill])?;
                self.win_start = offset;
                self.win_len = fill;
                dst.copy_from_slice(&self.window[..dst.len()]);
                Ok(())
            }
        }
        let mut reader = WindowReader {
            file_len,
            read_at,
            window: [0u8; WINDOW],
            win_start: 0,
            win_len: 0,
        };

        if file_len < FILE_HEADER_SIZE {
            return Err(ScanError::Format(crate::Error::new(
                0,
                format!("need {FILE_HEADER_SIZE} bytes; only {file_len} remain"),
            )));
        }
        let mut header = [0u8; FILE_HEADER_SIZE];
        reader
            .read_exact(0, &mut header, true)
            .map_err(ScanError::Io)?;
        if !header.starts_with(b"IFF FILE 2.5:") && !header.starts_with(b"IFF FILE 2.0:") {
            return Err(ScanError::Format(crate::Error::new(
                FILE_HEADER_SIZE,
                "invalid Maxis IFF signature",
            )));
        }
        let rsmp_offset = if header.starts_with(b"IFF FILE 2.5:") {
            u32::from_be_bytes(header[60..64].try_into().unwrap()) as usize
        } else {
            0
        };

        let mut stubs = Vec::new();
        let mut pos = FILE_HEADER_SIZE;
        let mut head = [0u8; 12];
        while pos < file_len {
            let remaining = file_len - pos;
            if remaining < 4 {
                return Err(ScanError::Format(crate::Error::new(
                    pos,
                    format!("need 4 bytes; only {remaining} remain"),
                )));
            }
            if remaining < 8 {
                return Err(ScanError::Format(crate::Error::new(
                    pos + 4,
                    format!("need 4 bytes; only {} remain", remaining - 4),
                )));
            }
            let head_len = remaining.min(12);
            reader
                .read_exact(pos, &mut head[..head_len], true)
                .map_err(ScanError::Io)?;
            let tag: [u8; 4] = head[0..4].try_into().unwrap();
            let length = u32::from_be_bytes(head[4..8].try_into().unwrap()) as usize;
            if length < CHUNK_HEADER_SIZE {
                return Err(ScanError::Format(crate::Error::new(
                    pos + 8,
                    "IFF chunk shorter than its 76-byte header",
                )));
            }
            if remaining < 10 {
                return Err(ScanError::Format(crate::Error::new(
                    pos + 8,
                    format!("need 2 bytes; only {} remain", remaining - 8),
                )));
            }
            if remaining < 12 {
                return Err(ScanError::Format(crate::Error::new(
                    pos + 10,
                    format!("need 2 bytes; only {} remain", remaining - 10),
                )));
            }
            if remaining < CHUNK_HEADER_SIZE {
                return Err(ScanError::Format(crate::Error::new(
                    pos + 12,
                    format!("need 64 bytes; only {} remain", remaining - 12),
                )));
            }
            let id = u16::from_be_bytes(head[8..10].try_into().unwrap());
            let flags = u16::from_be_bytes(head[10..12].try_into().unwrap());
            let payload_start = pos + CHUNK_HEADER_SIZE;
            let payload_len = length - CHUNK_HEADER_SIZE;
            let payload_end = payload_start.checked_add(payload_len).ok_or_else(|| {
                ScanError::Format(crate::Error::new(payload_start, "size overflow"))
            })?;
            if payload_end > file_len {
                return Err(ScanError::Format(crate::Error::new(
                    payload_start,
                    format!(
                        "need {payload_len} bytes; only {} remain",
                        file_len - payload_start
                    ),
                )));
            }
            stubs.push(ChunkStub {
                tag,
                id,
                flags,
                offset: pos,
                payload_start,
                payload_end,
            });
            pos = payload_end;
        }

        let mut resources = if rsmp_offset == 0 {
            Resources::physical_stubs(&stubs, tags)
        } else {
            let map_stub = stubs
                .binary_search_by_key(&rsmp_offset, |c| c.offset)
                .ok()
                .map(|i| stubs[i])
                .filter(|c| c.tag == *b"rsmp" && c.flags & DELETED == 0);
            match map_stub {
                None => Resources {
                    map_error: Some(crate::Error::new(rsmp_offset, "IFF resource map not found")),
                    ..Resources::physical_stubs(&stubs, tags)
                },
                Some(stub) => {
                    const SMALL_RSMP: usize = 64 * 1024;
                    let rsmp_len = stub.payload_end - stub.payload_start;
                    let mapped = if rsmp_len <= SMALL_RSMP {
                        let mut rsmp_buf = vec![0u8; rsmp_len];
                        reader
                            .read_exact(stub.payload_start, &mut rsmp_buf, false)
                            .map_err(ScanError::Io)?;
                        Resources::mapped_stubs(&rsmp_buf, &stubs, tags)
                    } else {
                        // Validate the 20-byte header and stream large rsmp chunks
                        // through the sliding window instead of allocating up to
                        // 128 MiB before inspecting the signature.
                        let mut stream_raw =
                            || -> std::result::Result<Result<Option<RawRsmp>>, E> {
                                let mut head = [0u8; 20];
                                reader.read_exact(stub.payload_start, &mut head, true)?;
                                if head[0..8] != [0; 8] {
                                    return Ok(Err(crate::Error::new(
                                        8,
                                        "unsupported resource-map stream header",
                                    )));
                                }
                                if &head[8..12] != b"pmsr" {
                                    return Ok(Err(crate::Error::new(
                                        12,
                                        "unsupported resource-map stream header",
                                    )));
                                }
                                let count =
                                    u32::from_le_bytes(head[16..20].try_into().unwrap()) as usize;
                                let mut pos = 20usize;
                                if count > MAX_RSMP_TYPES {
                                    return Ok(Err(crate::Error::new(
                                        pos,
                                        "resource map exceeds type-group limit",
                                    )));
                                }
                                if count == 0 {
                                    return Ok(Err(crate::Error::new(
                                        pos,
                                        "unconsumed resource-map bytes",
                                    )));
                                }
                                let remaining = rsmp_len - pos;
                                if count.checked_mul(8).is_none_or(|need| need > remaining) {
                                    return Ok(Err(crate::Error::new(
                                        pos,
                                        format!(
                                            "count {count} exceeds remaining {remaining} bytes"
                                        ),
                                    )));
                                }
                                let mut types: Vec<([u8; 4], Range<usize>)> =
                                    Vec::with_capacity(count.min(4096));
                                let mut seen_tags: Option<BTreeSet<[u8; 4]>> =
                                    (count > 32).then(BTreeSet::new);
                                let mut entries: Vec<RawRsmpEntry> = Vec::new();
                                let mut seen_in_group: BTreeSet<(u16, u8)> = BTreeSet::new();
                                let mut excess_entries = false;
                                let mut lists_rsmp_zero = false;
                                let mut group_head = [0u8; 8];
                                let mut entry_head = [0u8; 8];
                                let mut scan_buf = [0u8; 64];
                                // As in `parse_rsmp_raw`.
                                let mut last_label = 0;
                                for _ in 0..count {
                                    if rsmp_len - pos < 8 {
                                        return Ok(Err(crate::Error::new(
                                            pos,
                                            format!("need 8 bytes; only {} remain", rsmp_len - pos),
                                        )));
                                    }
                                    reader.read_exact(
                                        stub.payload_start + pos,
                                        &mut group_head,
                                        true,
                                    )?;
                                    pos += 8;
                                    let tag =
                                        u32::from_le_bytes(group_head[0..4].try_into().unwrap())
                                            .to_be_bytes();
                                    let n = u32::from_le_bytes(group_head[4..8].try_into().unwrap())
                                        as usize;
                                    last_label = 0;
                                    let rem = rsmp_len - pos;
                                    if n.checked_mul(10).is_none_or(|need| need > rem) {
                                        return Ok(Err(crate::Error::new(
                                            pos,
                                            format!("count {n} exceeds remaining {rem} bytes"),
                                        )));
                                    }
                                    let start = entries.len();
                                    seen_in_group.clear();
                                    for _ in 0..n {
                                        if rsmp_len - pos < 8 {
                                            return Ok(Err(crate::Error::new(
                                                pos,
                                                format!(
                                                    "need 8 bytes; only {} remain",
                                                    rsmp_len - pos
                                                ),
                                            )));
                                        }
                                        reader.read_exact(
                                            stub.payload_start + pos,
                                            &mut entry_head,
                                            true,
                                        )?;
                                        pos += 8;
                                        let offset = u32::from_le_bytes(
                                            entry_head[0..4].try_into().unwrap(),
                                        );
                                        let id = u16::from_le_bytes(
                                            entry_head[4..6].try_into().unwrap(),
                                        );
                                        let flags = u16::from_le_bytes(
                                            entry_head[6..8].try_into().unwrap(),
                                        );
                                        // The label as `map_label` reads
                                        // it, from at most 64 bytes.
                                        let label_start = pos;
                                        let step = scan_buf.len().min(rsmp_len - pos);
                                        reader.read_exact(
                                            stub.payload_start + pos,
                                            &mut scan_buf[..step],
                                            true,
                                        )?;
                                        let Some((len, next)) = map_label(&scan_buf[..step], 0)
                                        else {
                                            return Ok(Err(crate::Error::new(
                                                label_start,
                                                "unterminated C string",
                                            )));
                                        };
                                        pos = label_start + next;
                                        last_label = len;
                                        if pos & 1 != 0 {
                                            if pos >= rsmp_len {
                                                return Ok(Err(crate::Error::new(
                                                    pos,
                                                    "need 1 bytes; only 0 remain",
                                                )));
                                            }
                                            pos += 1;
                                        }
                                        if tag == *b"rsmp" && id == 0 && (flags >> 8) == 0 {
                                            lists_rsmp_zero = true;
                                        }
                                        if !excess_entries
                                            && seen_in_group.insert((id, (flags >> 8) as u8))
                                        {
                                            if entries.len() >= stubs.len() {
                                                excess_entries = true;
                                                seen_in_group.clear();
                                            } else {
                                                entries.push(RawRsmpEntry {
                                                    offset,
                                                    id,
                                                    flags,
                                                    label: (0, 0),
                                                });
                                            }
                                        }
                                    }
                                    let duplicate = match &mut seen_tags {
                                        Some(set) => !set.insert(tag),
                                        None => types.iter().any(|(existing, _)| *existing == tag),
                                    };
                                    if duplicate {
                                        return Ok(Err(crate::Error::new(
                                            pos,
                                            "duplicate resource-map type",
                                        )));
                                    }
                                    types.push((tag, start..entries.len()));
                                }
                                // As in `parse_rsmp_raw`: the rest of a
                                // cut final label is left unread.
                                let mut cut_tail = false;
                                if pos != rsmp_len && last_label == RESOURCE_LABEL_MAX {
                                    let mut at = pos;
                                    while at < rsmp_len {
                                        let step = scan_buf.len().min(rsmp_len - at);
                                        reader.read_exact(
                                            stub.payload_start + at,
                                            &mut scan_buf[..step],
                                            true,
                                        )?;
                                        if let Some(nul) =
                                            scan_buf[..step].iter().position(|&b| b == 0)
                                        {
                                            let end = at + nul + 1;
                                            cut_tail = end + (end & 1) == rsmp_len;
                                            break;
                                        }
                                        at += step;
                                    }
                                }
                                if pos != rsmp_len && !cut_tail {
                                    return Ok(Err(crate::Error::new(
                                        pos,
                                        "unconsumed resource-map bytes",
                                    )));
                                }
                                if lists_rsmp_zero {
                                    return Ok(Ok(None));
                                }
                                if excess_entries {
                                    return Ok(Err(crate::Error::new(
                                        0,
                                        "resource map entry disagrees with chunk header",
                                    )));
                                }
                                types.sort_unstable_by_key(|(tag, _)| *tag);
                                Ok(Ok(Some(RawRsmp { types, entries })))
                            };
                        match stream_raw().map_err(ScanError::Io)? {
                            Ok(Some(raw)) => Resources::mapped_stubs_raw(raw, &stubs, tags),
                            Ok(None) => Ok(None),
                            Err(error) => Err(error),
                        }
                    };
                    match mapped {
                        Ok(Some(res)) => res,
                        Ok(None) => Resources::physical_stubs(&stubs, tags),
                        Err(error) => Resources {
                            map_error: Some(error),
                            ..Resources::physical_stubs(&stubs, tags)
                        },
                    }
                }
            }
        };
        resources.order.remove(b"rsmp");
        resources.by_key.retain(|key, _| key.0 != *b"rsmp");

        let mut chunks = Vec::new();
        let mut order: BTreeMap<[u8; 4], Vec<usize>> = BTreeMap::new();
        for (tag, indices) in resources.order {
            let mut mapped_indices = Vec::with_capacity(indices.len());
            for stub_idx in indices {
                let stub = stubs[stub_idx];
                let mut data = vec![0u8; stub.payload_end - stub.payload_start];
                reader
                    .read_exact(stub.payload_start, &mut data, false)
                    .map_err(ScanError::Io)?;
                let out_idx = chunks.len();
                chunks.push(ScannedChunk {
                    tag: stub.tag,
                    id: stub.id,
                    flags: stub.flags,
                    offset: stub.offset,
                    data,
                });
                mapped_indices.push(out_idx);
            }
            order.insert(tag, mapped_indices);
        }
        Ok(ScannedIff {
            chunks,
            order,
            map_error: resources.map_error,
        })
    }
    /// The resource of type `tag` with ID `id` (and flags whose high byte
    /// is 0), as the original looks one up (see `Resources`).
    pub fn get(&self, tag: &[u8; 4], id: u16) -> Option<&Chunk> {
        self.resources
            .by_key
            .get(&(*tag, id, 0))
            .map(|&i| &self.chunks[i])
    }
    /// Why the file's resource map could not be used, if it could not. The
    /// original reads the map as it is (0x41bfdd to 0x41c032), so the
    /// resources [`Iff::get`] and [`Iff::all`] give are then not the
    /// original's.
    pub fn map_error(&self) -> Option<&crate::Error> {
        self.resources.map_error.as_ref()
    }
    /// The resources of type `tag` in the original's order. When the
    /// resource map cannot be used, the chunks as if there were no map.
    pub fn all<'a>(&'a self, tag: &'a [u8; 4]) -> impl Iterator<Item = &'a Chunk> {
        self.resources
            .order
            .get(tag)
            .into_iter()
            .flatten()
            .map(|&i| &self.chunks[i])
    }
    /// Native IFFResFile3 enumeration. A version-0 resource map supplies its
    /// own per-type order (0x41be90/0x41bbc5); without a map, 0x41c252 appends
    /// live chunks in physical file order. Resource IDs are not sort keys.
    /// Fails when the file names a resource map that cannot be used.
    pub fn resource_order(&self, tag: &[u8; 4]) -> Result<Vec<&Chunk>> {
        match &self.resources.map_error {
            Some(error) => Err(error.clone()),
            None => Ok(self
                .resources
                .order
                .get(tag)
                .into_iter()
                .flatten()
                .map(|&i| &self.chunks[i])
                .collect()),
        }
    }
}

/// Error returned by [`Iff::scan_types_from_reader`], distinguishing I/O
/// callback failures from IFF format errors.
#[derive(Debug)]
pub enum ScanError<E> {
    Io(E),
    Format(crate::Error),
}

/// One resolved chunk payload extracted by [`Iff::scan_types`] or
/// [`Iff::scan_types_from_reader`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedChunk {
    pub tag: [u8; 4],
    pub id: u16,
    pub flags: u16,
    pub offset: usize,
    pub data: Vec<u8>,
}

/// Subset of an IFF file's resolved resources returned by [`Iff::scan_types`]
/// and [`Iff::scan_types_from_reader`].
#[derive(Debug, Clone)]
pub struct ScannedIff {
    chunks: Vec<ScannedChunk>,
    order: BTreeMap<[u8; 4], Vec<usize>>,
    map_error: Option<crate::Error>,
}

impl ScannedIff {
    pub fn map_error(&self) -> Option<&crate::Error> {
        self.map_error.as_ref()
    }

    pub fn all<'a>(&'a self, tag: &'a [u8; 4]) -> impl Iterator<Item = &'a ScannedChunk> {
        self.order
            .get(tag)
            .into_iter()
            .flatten()
            .map(|&i| &self.chunks[i])
    }

    pub fn resource_order(&self, tag: &[u8; 4]) -> Result<Vec<&ScannedChunk>> {
        match &self.map_error {
            Some(error) => Err(error.clone()),
            None => Ok(self
                .order
                .get(tag)
                .into_iter()
                .flatten()
                .map(|&i| &self.chunks[i])
                .collect()),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct ResourceMapEntry {
    pub offset: u32,
    pub id: u16,
    pub flags: u16,
    pub label: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceMap {
    pub unused_bytes: u32,
    pub types: std::collections::BTreeMap<[u8; 4], Vec<ResourceMapEntry>>,
}
impl ResourceMap {
    /// Raw version-0 rsmp stream, 0x41be90 and 0x41b7cb. String alignment is
    /// relative to the enclosing payload, including its twelve-byte header.
    /// A label keeps at most 63 bytes, and the next entry is read after
    /// those and one more for the NUL (0x464c3e, 0x46f748, 0x464ccb), even
    /// when that is inside a longer label.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        if r.take(8)? != [0; 8] || r.take(4)? != b"pmsr" {
            return r.fail("unsupported resource-map stream header");
        }
        let unused_bytes = r.u32()?;
        let count = r.u32()? as usize;
        if count > MAX_RSMP_TYPES {
            return r.fail("resource map exceeds type-group limit");
        }
        r.count(count, 8)?;
        let mut types = std::collections::BTreeMap::new();
        let mut last_label = 0;
        for _ in 0..count {
            let tag = r.u32()?.to_be_bytes();
            let n = r.u32()? as usize;
            r.count(n, 10)?;
            last_label = 0;
            let mut entries = vec![];
            for _ in 0..n {
                let offset = r.u32()?;
                let id = r.u16()?;
                let flags = r.u16()?;
                // As in `parse_rsmp_raw`: at most 63 bytes, and on by those.
                let start = r.pos;
                let Some((len, next)) = map_label(data, start) else {
                    return r.fail("unterminated string");
                };
                r.pos = next;
                last_label = len;
                let label = western(&data[start..start + len]);
                if r.pos & 1 != 0 {
                    r.skip(1)?;
                }
                entries.push(ResourceMapEntry {
                    offset,
                    id,
                    flags,
                    label,
                });
            }
            if types.insert(tag, entries).is_some() {
                return r.fail("duplicate resource-map type");
            }
        }
        if r.remaining() != 0
            && !(last_label == RESOURCE_LABEL_MAX && is_cut_label_tail(data, r.pos))
        {
            return r.fail("unconsumed resource-map bytes");
        }
        Ok(Self {
            unused_bytes,
            types,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_iff_round_trips_headers_payloads_and_resource_order() {
        let chunks = [
            ChunkData {
                tag: *b"BMP_",
                id: 0x1234,
                flags: 0x0210,
                label: "Café".into(),
                data: vec![0, 1, 2],
            },
            ChunkData {
                tag: *b"BMP_",
                id: 0x1234,
                flags: 0,
                label: "X".repeat(64),
                data: Vec::new(),
            },
            ChunkData {
                tag: *b"XXXX",
                id: 17,
                flags: DELETED,
                label: String::new(),
                data: vec![255],
            },
        ];
        let bytes = write(&chunks).unwrap();
        assert_eq!(&bytes[..60], SIGNATURE_25);
        assert_eq!(&bytes[60..64], &[0; 4]);
        let iff = Iff::parse(bytes).unwrap();
        assert_eq!(iff.chunks.len(), chunks.len());
        for (actual, expected) in iff.chunks.iter().zip(&chunks) {
            assert_eq!(actual.tag, expected.tag);
            assert_eq!(actual.id, expected.id);
            assert_eq!(actual.flags, expected.flags);
            assert_eq!(actual.label, expected.label);
            assert_eq!(iff.data(actual), expected.data);
        }
        let bitmaps = iff.resource_order(b"BMP_").unwrap();
        assert_eq!(bitmaps[0].flags, 0x0210);
        assert_eq!(bitmaps[1].flags, 0);
        assert_eq!(iff.get(b"BMP_", 0x1234).unwrap().flags, 0);
        assert!(iff.resource_order(b"XXXX").unwrap().is_empty());

        // Verify zero-alloc label helpers & streaming scanner parity.
        for (actual, expected) in iff.chunks.iter().zip(&chunks) {
            assert_eq!(iff.chunk_label(actual).as_ref(), expected.label);
        }
        let scanned = Iff::scan_types(&iff.bytes, &[*b"BMP_"]).unwrap();
        let scanned_bmps = scanned.resource_order(b"BMP_").unwrap();
        assert_eq!(scanned_bmps.len(), bitmaps.len());
        for (a, b) in scanned_bmps.iter().zip(&bitmaps) {
            assert_eq!(a.tag, b.tag);
            assert_eq!(a.id, b.id);
            assert_eq!(a.flags, b.flags);
            assert_eq!(a.offset, b.offset);
            assert_eq!(a.data.as_slice(), iff.data(b));
        }
    }

    #[test]
    fn scan_types_from_reader_skips_non_target_payloads_and_matches_full_parse() {
        let big_spr2 = vec![0xABu8; 32_768];
        let chunks = [
            ChunkData {
                tag: *b"SPR2",
                id: 100,
                flags: 0,
                label: "big sprite".into(),
                data: big_spr2,
            },
            ChunkData {
                tag: *b"OBJD",
                id: 1,
                flags: 0,
                label: "chair".into(),
                data: vec![1, 2, 3, 4],
            },
            ChunkData {
                tag: *b"SPR2",
                id: 101,
                flags: 0,
                label: "big sprite 2".into(),
                data: vec![0xCDu8; 32_768],
            },
            ChunkData {
                tag: *b"GLOB",
                id: 256,
                flags: 0,
                label: "semi".into(),
                data: b"ChairGlobals".to_vec(),
            },
        ];
        let bytes = write(&chunks).unwrap();
        let full = Iff::parse(bytes.clone()).unwrap();
        let mut bytes_read = 0usize;
        let scanned = Iff::scan_types_from_reader(
            bytes.len(),
            |offset, dst| {
                bytes_read += dst.len();
                dst.copy_from_slice(&bytes[offset..offset + dst.len()]);
                Ok::<(), std::convert::Infallible>(())
            },
            &[*b"OBJD", *b"GLOB"],
        )
        .unwrap();
        assert!(
            bytes_read < bytes.len() / 2,
            "streaming scanner must skip large SPR2 payloads: read {bytes_read} of {} bytes",
            bytes.len()
        );
        let objds = scanned.resource_order(b"OBJD").unwrap();
        let full_objds = full.resource_order(b"OBJD").unwrap();
        assert_eq!(objds.len(), full_objds.len());
        assert_eq!(objds[0].data.as_slice(), full.data(full_objds[0]));
        let globs: Vec<_> = scanned.all(b"GLOB").collect();
        let full_globs: Vec<_> = full.all(b"GLOB").collect();
        assert_eq!(globs.len(), full_globs.len());
        assert_eq!(globs[0].data.as_slice(), full.data(full_globs[0]));
    }

    type RsmpGroup<'a> = ([u8; 4], Vec<(u32, u16, u16, &'a str)>);

    fn build_rsmp_payload(groups: &[RsmpGroup<'_>]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&[0u8; 8]);
        out.extend_from_slice(b"pmsr");
        out.extend_from_slice(&0u32.to_le_bytes()); // unused_bytes
        out.extend_from_slice(&(groups.len() as u32).to_le_bytes());
        for (tag, entries) in groups {
            out.extend_from_slice(&u32::from_be_bytes(*tag).to_le_bytes());
            out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
            for &(offset, id, flags, label) in entries {
                out.extend_from_slice(&offset.to_le_bytes());
                out.extend_from_slice(&id.to_le_bytes());
                out.extend_from_slice(&flags.to_le_bytes());
                out.extend_from_slice(label.as_bytes());
                out.push(0);
                if out.len() & 1 != 0 {
                    out.push(0);
                }
            }
        }
        out
    }

    fn write_with_rsmp(chunks: &[ChunkData], rsmp_payload: Vec<u8>, rsmp_flags: u16) -> Vec<u8> {
        let mut all = chunks.to_vec();
        let prefix = write(chunks).unwrap();
        let rsmp_offset = prefix.len() as u32;
        all.push(ChunkData {
            tag: *b"rsmp",
            id: 0,
            flags: rsmp_flags,
            label: String::new(),
            data: rsmp_payload,
        });
        let mut bytes = write(&all).unwrap();
        bytes[60..64].copy_from_slice(&rsmp_offset.to_be_bytes());
        bytes
    }

    #[test]
    fn scan_types_from_reader_skips_large_spr2_payloads_and_matches_full_parse() {
        let mut chunks = Vec::new();
        // Put 20 large SPR2 chunks in the middle so the 4 KiB sliding window
        // skips the bulk of non-target payloads while still walking every
        // physical chunk header identically to `Iff::parse`.
        for i in 0..20u16 {
            chunks.push(ChunkData {
                tag: *b"SPR2",
                id: 100 + i,
                flags: 0,
                label: format!("spr-{i}"),
                data: vec![i as u8; 16_384],
            });
        }
        chunks.push(ChunkData {
            tag: *b"OBJD",
            id: 10,
            flags: 0x0010,
            label: "first".into(),
            data: vec![1, 2, 3, 4],
        });
        chunks.push(ChunkData {
            tag: *b"OBJD",
            id: 20,
            flags: 0x0200,
            label: "second".into(),
            data: vec![5, 6, 7, 8, 9],
        });
        chunks.push(ChunkData {
            tag: *b"GLOB",
            id: 256,
            flags: 0,
            label: "semi".into(),
            data: b"SynthGlobals".to_vec(),
        });
        let prefix = Iff::parse(write(&chunks).unwrap()).unwrap();
        let spr_entries: Vec<_> = prefix
            .chunks
            .iter()
            .filter(|c| c.tag == *b"SPR2")
            .map(|c| (c.offset as u32, c.id, c.flags, c.label.as_str()))
            .collect();
        let objd1 = &prefix.chunks[20];
        let objd2 = &prefix.chunks[21];
        let glob = &prefix.chunks[22];
        // Deliberately reverse OBJD order in rsmp and include a duplicate key
        // (first-wins must keep objd2, ignoring the duplicate).
        let rsmp = build_rsmp_payload(&[
            (*b"SPR2", spr_entries),
            (
                *b"OBJD",
                vec![
                    (objd2.offset as u32, objd2.id, objd2.flags, "second"),
                    (objd1.offset as u32, objd1.id, objd1.flags, "first"),
                    (objd1.offset as u32, objd2.id, objd2.flags, "dup-ignored"),
                ],
            ),
            (
                *b"GLOB",
                vec![(glob.offset as u32, glob.id, glob.flags, "semi")],
            ),
        ]);
        let bytes = write_with_rsmp(&chunks, rsmp, 0);
        let full = Iff::parse(bytes.clone()).unwrap();
        assert!(full.map_error().is_none());

        let mut bytes_read = 0usize;
        let scanned = Iff::scan_types_from_reader(
            bytes.len(),
            |offset, dst| {
                bytes_read += dst.len();
                dst.copy_from_slice(&bytes[offset..offset + dst.len()]);
                Ok::<(), std::convert::Infallible>(())
            },
            &[*b"OBJD", *b"GLOB"],
        )
        .unwrap();

        assert!(scanned.map_error().is_none());
        assert!(
            bytes_read < bytes.len() / 3,
            "streaming header walk must skip non-target SPR2 payloads: read {bytes_read} of {} bytes",
            bytes.len()
        );
        let objds = scanned.resource_order(b"OBJD").unwrap();
        let full_objds = full.resource_order(b"OBJD").unwrap();
        assert_eq!(objds.len(), 2);
        assert_eq!(objds.len(), full_objds.len());
        for (a, b) in objds.iter().zip(&full_objds) {
            assert_eq!(a.id, b.id);
            assert_eq!(a.flags, b.flags);
            assert_eq!(a.offset, b.offset);
            assert_eq!(a.data.as_slice(), full.data(b));
        }
        let globs: Vec<_> = scanned.all(b"GLOB").collect();
        let full_globs: Vec<_> = full.all(b"GLOB").collect();
        assert_eq!(globs.len(), full_globs.len());
        assert_eq!(globs[0].data.as_slice(), full.data(full_globs[0]));
    }

    #[test]
    fn scan_types_from_reader_matches_full_parse_on_malformed_rsmp_and_trailing_bytes() {
        let chunks = vec![
            ChunkData {
                tag: *b"SPR2",
                id: 1,
                flags: 0,
                label: "spr".into(),
                data: vec![0xAA; 4_096],
            },
            ChunkData {
                tag: *b"OBJD",
                id: 7,
                flags: 0x0100,
                label: "obj".into(),
                data: vec![9, 8, 7],
            },
        ];
        let base = Iff::parse(write(&chunks).unwrap()).unwrap();
        let spr = &base.chunks[0];
        let objd = &base.chunks[1];

        let cases: Vec<(&str, Vec<u8>)> = vec![
            {
                let mut b = write(&chunks).unwrap();
                let bad_off = (b.len() as u32) + 512;
                b[60..64].copy_from_slice(&bad_off.to_be_bytes());
                ("oob rsmp offset", b)
            },
            (
                "deleted rsmp",
                write_with_rsmp(
                    &chunks,
                    build_rsmp_payload(&[(
                        *b"OBJD",
                        vec![(objd.offset as u32, objd.id, objd.flags, "obj")],
                    )]),
                    DELETED,
                ),
            ),
            (
                "corrupt rsmp payload",
                write_with_rsmp(&chunks, vec![0xFF; 24], 0),
            ),
            (
                "mismatched entry id",
                write_with_rsmp(
                    &chunks,
                    build_rsmp_payload(&[(
                        *b"OBJD",
                        vec![(objd.offset as u32, objd.id + 1, objd.flags, "obj")],
                    )]),
                    0,
                ),
            ),
            (
                "mismatched unrequested SPR2 id",
                write_with_rsmp(
                    &chunks,
                    build_rsmp_payload(&[
                        (
                            *b"SPR2",
                            vec![(spr.offset as u32, spr.id + 99, spr.flags, "spr")],
                        ),
                        (
                            *b"OBJD",
                            vec![(objd.offset as u32, objd.id, objd.flags, "obj")],
                        ),
                    ]),
                    0,
                ),
            ),
            (
                "mismatched entry flags_hi",
                write_with_rsmp(
                    &chunks,
                    build_rsmp_payload(&[(
                        *b"OBJD",
                        vec![(objd.offset as u32, objd.id, objd.flags ^ 0x0100, "obj")],
                    )]),
                    0,
                ),
            ),
            (
                "mismatched entry tag",
                write_with_rsmp(
                    &chunks,
                    build_rsmp_payload(&[(
                        *b"OBJD",
                        vec![(spr.offset as u32, objd.id, objd.flags, "obj")],
                    )]),
                    0,
                ),
            ),
            (
                "self-listed rsmp id 0",
                write_with_rsmp(
                    &chunks,
                    build_rsmp_payload(&[
                        (*b"rsmp", vec![(0, 0, 0, "")]),
                        (
                            *b"OBJD",
                            vec![(objd.offset as u32, objd.id, objd.flags, "obj")],
                        ),
                    ]),
                    0,
                ),
            ),
            (
                "colliding unrequested offset",
                write_with_rsmp(
                    &chunks,
                    build_rsmp_payload(&[
                        (
                            *b"OBJD",
                            vec![(objd.offset as u32, objd.id, objd.flags, "obj")],
                        ),
                        (
                            *b"SPR2",
                            vec![(objd.offset as u32, spr.id, spr.flags, "spr")],
                        ),
                    ]),
                    0,
                ),
            ),
        ];

        for (label, bytes) in cases {
            let full = Iff::parse(bytes.clone()).unwrap();
            let scanned = Iff::scan_types_from_reader(
                bytes.len(),
                |offset, dst| {
                    dst.copy_from_slice(&bytes[offset..offset + dst.len()]);
                    Ok::<(), std::convert::Infallible>(())
                },
                &[*b"OBJD"],
            )
            .unwrap();
            assert_eq!(
                scanned.map_error().map(ToString::to_string),
                full.map_error().map(ToString::to_string),
                "map_error mismatch for case {label}"
            );
            let got: Vec<_> = scanned.all(b"OBJD").collect();
            let want: Vec<_> = full.all(b"OBJD").collect();
            assert_eq!(got.len(), want.len(), "chunk count mismatch for {label}");
            for (a, b) in got.iter().zip(&want) {
                assert_eq!(a.id, b.id, "{label}");
                assert_eq!(a.flags, b.flags, "{label}");
                assert_eq!(a.offset, b.offset, "{label}");
                assert_eq!(a.data.as_slice(), full.data(b), "{label}");
            }
        }

        // Trailing garbage byte after an EOF rsmp must produce the exact same
        // truncated-header format error as `Iff::parse`.
        let mut with_trailing = write_with_rsmp(
            &chunks,
            build_rsmp_payload(&[
                (
                    *b"SPR2",
                    vec![(spr.offset as u32, spr.id, spr.flags, "spr")],
                ),
                (
                    *b"OBJD",
                    vec![(objd.offset as u32, objd.id, objd.flags, "obj")],
                ),
            ]),
            0,
        );
        with_trailing.push(0x42);
        let full_err = Iff::parse(with_trailing.clone()).unwrap_err().to_string();
        match Iff::scan_types_from_reader(
            with_trailing.len(),
            |offset, dst| {
                dst.copy_from_slice(&with_trailing[offset..offset + dst.len()]);
                Ok::<(), std::convert::Infallible>(())
            },
            &[*b"OBJD"],
        ) {
            Err(ScanError::Format(err)) => assert_eq!(err.to_string(), full_err),
            other => panic!("expected format error for trailing byte, got {other:?}"),
        }
    }
}
