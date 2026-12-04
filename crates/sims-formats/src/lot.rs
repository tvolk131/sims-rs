//! Saved-house chunk readers. This layer preserves serialized data; loading
//! live engine objects and deciding when to reset them belongs in sims-content.
use crate::reader::{Reader, western};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Widened 14-byte wall cell; old saves widen its six byte-sized words on load.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct WallTile {
    pub segments: u8,
    pub flags: u8,
    pub styles: [u16; 2],
    pub patterns: [u16; 4],
}

pub(crate) fn header(r: &mut Reader<'_>, magic: &[u8; 4]) -> Result<u32> {
    r.u32()?;
    let version = r.u32()?;
    if r.take(4)? != magic {
        return r.fail("invalid saved-resource signature");
    }
    Ok(version)
}
pub(crate) fn padded_string(r: &mut Reader<'_>) -> Result<String> {
    let s = western(r.cstr()?);
    if r.pos & 1 != 0 {
        r.skip(1)?;
    }
    Ok(s)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Array {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    pub encoding: u32,
    /// Native order is column-major: (x * height + y) * stride.
    pub data: Vec<u8>,
}
impl Array {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        r.u32()?;
        let width = r.u32()? as usize;
        let height = r.u32()? as usize;
        let stride = r.u32()? as usize;
        let encoding = r.u32()?;
        // Explicit allocation cap for untrusted custom lots, not a world-size rule.
        let len = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(stride))
            .filter(|&n| n > 0 && n <= 64 * 1024 * 1024)
            .ok_or_else(|| Error::new(4, "invalid/oversized array dimensions"))?;
        let data = match encoding {
            0 => r.take(len)?.to_vec(),
            1 => {
                // Each 4-byte RLE repeat command emits at most 32,767 bytes.
                // Reject impossible streams before allocating, and grow
                // incrementally past 64 KiB so truncated RLE headers cannot
                // force a 64 MiB upfront allocation.
                let min_bytes = len.div_ceil(0x7fff).saturating_mul(4);
                if r.remaining() < min_bytes {
                    return r.fail("truncated RLE array stream");
                }
                let mut data = Vec::with_capacity(len.min(65_536));
                while data.len() < len {
                    let command = r.u16()?;
                    let count = usize::from(command & 0x7fff);
                    if count == 0 {
                        return r.fail("zero-length array run");
                    }
                    if count > len - data.len() {
                        return r.fail("array run exceeds dimensions");
                    }
                    if command & 0x8000 != 0 {
                        let value = r.u8()?;
                        r.skip(1)?;
                        data.resize(data.len() + count, value);
                    } else {
                        data.extend_from_slice(r.take(count)?);
                        if count & 1 != 0 {
                            r.skip(1)?;
                        }
                    }
                }
                data
            }
            _ => return r.fail(format!("unsupported array encoding {encoding}")),
        };
        if r.remaining() != 0 {
            return r.fail("trailing array data");
        }
        Ok(Self {
            width,
            height,
            stride,
            encoding,
            data,
        })
    }
    pub fn cell(&self, x: usize, y: usize) -> Option<&[u8]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let start = x
            .checked_mul(self.height)?
            .checked_add(y)?
            .checked_mul(self.stride)?;
        let end = start.checked_add(self.stride)?;
        self.data.get(start..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn array_header(width: u32, height: u32, stride: u32, encoding: u32) -> Vec<u8> {
        [0, width, height, stride, encoding]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect()
    }
    #[test]
    fn rle_is_bytewise_even_for_walls_and_truncation_never_fills_zeros() {
        let mut input = array_header(2, 1, 8, 1);
        input.extend_from_slice(&[0x09, 0x80, 0xab, 0, 7, 0, 1, 2, 3, 4, 5, 6, 7, 0]);
        let array = Array::parse(&input).unwrap();
        assert_eq!(array.cell(0, 0).unwrap(), &[0xab; 8]);
        assert_eq!(array.cell(1, 0).unwrap(), &[0xab, 1, 2, 3, 4, 5, 6, 7]);
        for end in 0..input.len() {
            assert!(Array::parse(&input[..end]).is_err(), "truncation {end}");
        }
        input[20] = 17;
        assert!(Array::parse(&input).is_err());
        assert!(Array::parse(&array_header(u32::MAX, u32::MAX, 14, 1)).is_err());
    }
    #[test]
    fn rectangular_array_addresses_columns_and_rejects_trailing_data() {
        let mut input = array_header(2, 3, 1, 0);
        input.extend_from_slice(&[1, 2, 3, 4, 5, 6]);
        let array = Array::parse(&input).unwrap();
        assert_eq!(array.cell(1, 1).unwrap(), &[5]);
        assert!(array.cell(2, 0).is_none());
        input.push(0);
        assert!(Array::parse(&input).is_err());
    }
}

/// One entry of a house's type table (`objt`), as 0x43a516 reads it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectType {
    pub guid: u32,
    /// Two native 32-bit values compared during resource linking to decide
    /// whether saved object execution needs resetting (0x0043a516).
    pub init_signature: u32,
    pub main_signature: u32,
    pub id: u16,
    /// The saved definition kind. A version-1 table has none, and the
    /// original then takes -1 (0x43a6cd), kept here as `u16::MAX`.
    pub kind: u16,
    pub name: String,
    /// The word a version-3 or later table adds; `None` before version 3,
    /// where the original takes 0 (0x43a6f1).
    pub extra: Option<u32>,
}
/// A house's type table (`objt`), read as 1.91's reader 0x43a516 reads it.
///
/// The chunk reader 0x464ec1 passes the header's version, read as a
/// signed little-endian word, and the data after the 12-byte header. It
/// takes the payload's first byte, sign-extended, as the byte order: when it
/// is not zero, every number the entries hold is read byte-swapped (the
/// readers 0x464970 and 0x464885 swap while that word is set, 0x464936),
/// but the version is not (0x464f19, 0x464f21 pass the raw word). So a
/// table whose first byte is not zero is read here with big-endian GUIDs,
/// signatures, IDs, kinds and extra words, and its layout is still that of
/// its little-endian version: one written whole big-endian, version 2,
/// reads as version 0x02000000, with version 3's layout. (That is the
/// table as `0x464ec1` sees it. A big-endian resource, one without flag
/// 0x10, has its header swapped before that; read it with
/// [`ObjectTypes::parse_chunk`].) The names are bytes either way. The
/// reader then takes one entry after another for as long as the GUID it
/// reads is not zero (0x43a67e, 0x43a7f7). Each entry is:
///
/// - the GUID;
/// - the two signatures, when the version is above 0 (0x43a68f);
/// - the type ID, a 16-bit word;
/// - the kind, a 16-bit word, when the version is above 1 (0x43a6ba);
/// - the name, NUL-terminated and padded to an even offset (0x464b96);
/// - one more 32-bit word when the version is 3 or more (0x43a6dd).
///
/// So the zero GUID ends the table, and any bytes after it are not read.
/// A table that ends without one also ends, between two entries, as the
/// clean-room house writer's tables do; the original reads on past the
/// end of its buffer there (0x464970 has no bound).
///
/// Every entry is kept, in file order. The original checks no entry
/// against another: each one sets its definition's ID (0x43a784), so a
/// GUID's last entry decides its ID, and the lot's ID table is then rebuilt
/// from the definitions in catalog order (0x43de14..0x43de89). An entry
/// that repeats an earlier one's GUID and type ID changes nothing there,
/// and is kept.
///
/// **Kept boundaries.** This parser refuses three tables the original reads:
///
/// - Entries that repeat a GUID with another type ID, or a type ID with
///   another GUID. Which definition an ID names then depends on the
///   GUID's last entry and on catalog order. The VM's type reader
///   resolves that as the original does, but readers that map IDs in file
///   order (`World::from_house` in sims-sim) do not. The check is on the
///   GUIDs as stored: a house's GUID table (`GuidTable`), applied by the
///   caller, can still make two of them one.
///
/// - A version of 0 or below (signed). Such a table has no signatures, and
///   the original then flags a type changed by its definition alone
///   (0x4575d2: word +0x12 is 2). The loader's change test compares the
///   saved signatures, and there is no field to say a table has none. A
///   header written big-endian whose version's low byte is 128 or more
///   reads as negative, and is refused the same way.
/// - A header tag other than `tjbo` as `0x464ec1` sees it (so `objt` as
///   stored in a big-endian resource). The original does not check it.
///
/// No table of the Complete Collection reaches any of these: its 849
/// `objt` chunks (798 in houses, 51 in family files) have byte order 0,
/// version 2 or 3 and the tag, end with one zero GUID and repeat no GUID
/// or type ID.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectTypes {
    pub version: u32,
    pub entries: Vec<ObjectType>,
}
impl ObjectTypes {
    /// Reads a type table resource as the house loader does (`0x43de04` →
    /// `0x464e6d`), given its flags ([`crate::iff::Iff::resource_flags`]).
    ///
    /// With flag 0x10 set, as on every type table of the Complete
    /// Collection, this is [`ObjectTypes::parse`]. Without it the resource
    /// is big-endian: before `0x464ec1` reads it, the load (`0x41d3a7`)
    /// calls `0x464f49`, which sets its first byte to 1 and byte-swaps its
    /// version and its tag (`0x472fbf`). So such a table is read with its
    /// version, tag and every entry number big-endian: version 2 written
    /// big-endian is version 2, with the tag stored as `objt`.
    pub fn parse_chunk(bytes: &[u8], flags: u16) -> Result<Self> {
        if flags & 0x10 != 0 || bytes.len() < 12 {
            return Self::parse(bytes);
        }
        let mut normal = bytes.to_vec();
        normal[0] = 1;
        normal[4..8].reverse();
        normal[8..12].reverse();
        Self::parse(&normal)
    }
    /// Reads a type table as `0x464ec1` is handed it; see [`ObjectTypes`]
    /// and, for a resource's flags, [`ObjectTypes::parse_chunk`].
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        // 0x464ec1: the first byte is the byte order, and the version is
        // the raw little-endian word whatever it says.
        let swapped = bytes.first().is_some_and(|&order| order != 0);
        let version = header(&mut r, b"tjbo")?;
        let word = |r: &mut Reader<'_>| if swapped { r.be32() } else { r.u32() };
        let half = |r: &mut Reader<'_>| if swapped { r.be16() } else { r.u16() };
        // 0x43a516 compares the version as a signed word.
        let layout = version as i32;
        if layout < 1 {
            return r.fail(format!("unsupported objt version {version}"));
        }
        let mut entries = Vec::new();
        let (mut id_of, mut guid_of) = (BTreeMap::new(), BTreeMap::new());
        while r.remaining() != 0 {
            let guid = word(&mut r)?;
            if guid == 0 {
                break;
            }
            let init_signature = word(&mut r)?;
            let main_signature = word(&mut r)?;
            let id = half(&mut r)?;
            let kind = if layout >= 2 { half(&mut r)? } else { u16::MAX };
            let name = padded_string(&mut r)?;
            let extra = if layout >= 3 {
                Some(word(&mut r)?)
            } else {
                None
            };
            // An entry may repeat an earlier one only in both GUID and ID.
            if *id_of.entry(guid).or_insert(id) != id || *guid_of.entry(id).or_insert(guid) != guid
            {
                return r.fail("objt entry repeats a GUID or type ID without the other");
            }
            entries.push(ObjectType {
                guid,
                init_signature,
                main_signature,
                id,
                kind,
                name,
                extra,
            });
        }
        Ok(Self { version, entries })
    }
}

#[cfg(test)]
mod object_type_tests {
    use super::*;

    /// A type table: the header, then each entry as `version` lays it out
    /// (0x43a516), then `tail`.
    fn table(version: u32, entries: &[(u32, u16, &str)], tail: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 4];
        bytes.extend(version.to_le_bytes());
        bytes.extend(b"tjbo");
        let layout = version as i32;
        for &(guid, id, name) in entries {
            bytes.extend(guid.to_le_bytes());
            bytes.extend(0x0101_0101u32.to_le_bytes());
            bytes.extend(0x0202_0202u32.to_le_bytes());
            bytes.extend(id.to_le_bytes());
            if layout >= 2 {
                bytes.extend(4u16.to_le_bytes());
            }
            bytes.extend(name.as_bytes());
            bytes.push(0);
            if !bytes.len().is_multiple_of(2) {
                bytes.push(0);
            }
            if layout >= 3 {
                bytes.extend(9u32.to_le_bytes());
            }
        }
        bytes.extend(tail);
        bytes
    }

    fn ids(types: &ObjectTypes) -> Vec<(u32, u16)> {
        types.entries.iter().map(|e| (e.guid, e.id)).collect()
    }

    #[test]
    fn a_zero_guid_ends_the_table() {
        // What follows the zero GUID is not read (0x43a67e, 0x43a7f7),
        // even bytes that would not read as an entry.
        let mut tail = 0u32.to_le_bytes().to_vec();
        tail.extend(table(3, &[(0x30, 3, "c")], &[])[12..].iter());
        tail.extend([0xff; 3]);
        let types = ObjectTypes::parse(&table(3, &[(0x10, 1, "a"), (0x20, 2, "bb")], &tail));
        assert_eq!(ids(&types.unwrap()), [(0x10, 1), (0x20, 2)]);
        // A zero GUID first is an empty table.
        let types = ObjectTypes::parse(&table(2, &[], &[0, 0, 0, 0, 1, 2, 3])).unwrap();
        assert!(types.entries.is_empty());
    }

    #[test]
    fn a_table_without_a_zero_guid_ends_between_entries() {
        // As the clean-room house writer's tables do.
        let bytes = table(3, &[(0x10, 1, "a"), (0x20, 2, "bb")], &[]);
        assert_eq!(
            ids(&ObjectTypes::parse(&bytes).unwrap()),
            [(0x10, 1), (0x20, 2)]
        );
        // Inside an entry, the end is an error.
        let first = table(3, &[(0x10, 1, "a")], &[]).len();
        for end in (13..first).chain(first + 1..bytes.len()) {
            assert!(ObjectTypes::parse(&bytes[..end]).is_err(), "{end}");
        }
        assert_eq!(
            ids(&ObjectTypes::parse(&bytes[..first]).unwrap()),
            [(0x10, 1)]
        );
        assert!(ObjectTypes::parse(&bytes[..12]).unwrap().entries.is_empty());
    }

    #[test]
    fn an_entry_may_repeat_both_its_guid_and_its_type_id() {
        // Setting a definition's ID again (0x43a784) changes nothing.
        let bytes = table(
            2,
            &[(0x10, 7, "a"), (0x20, 8, "b"), (0x10, 7, "a")],
            &[0; 4],
        );
        let types = ObjectTypes::parse(&bytes).unwrap();
        assert_eq!(ids(&types), [(0x10, 7), (0x20, 8), (0x10, 7)]);
        // A GUID with another ID, or an ID with another GUID, is a kept
        // boundary: what it names depends on catalog order.
        for entries in [
            &[(0x10, 7, "a"), (0x20, 7, "b")][..],
            &[(0x10, 7, "a"), (0x10, 8, "a")],
            &[(0x10, 7, "a"), (0x20, 7, "b"), (0x20, 8, "b")],
        ] {
            let error = ObjectTypes::parse(&table(2, entries, &[0; 4])).unwrap_err();
            assert!(error.message.contains("without the other"), "{error:?}");
        }
    }

    #[test]
    fn each_version_reads_its_own_layout() {
        let entry = |version| {
            let types = ObjectTypes::parse(&table(version, &[(0x10, 7, "ab")], &[0; 4])).unwrap();
            assert_eq!(types.version, version);
            let e = types.entries.into_iter().next().unwrap();
            assert_eq!(
                (
                    e.guid,
                    e.init_signature,
                    e.main_signature,
                    e.id,
                    e.name.as_str()
                ),
                (0x10, 0x0101_0101, 0x0202_0202, 7, "ab")
            );
            (e.kind, e.extra)
        };
        // Version 1 has no kind: -1 (0x43a6cd). Before version 3 there is
        // no extra word (0x43a6f1).
        assert_eq!(entry(1), (u16::MAX, None));
        assert_eq!(entry(2), (4, None));
        assert_eq!(entry(3), (4, Some(9)));
        // Any later version reads as version 3 (0x43a6dd: `jl`).
        assert_eq!(entry(4), (4, Some(9)));
        assert_eq!(entry(i32::MAX as u32), (4, Some(9)));
    }

    /// A type table whose first byte is not zero: `version` as the raw
    /// little-endian word, then each entry with big-endian numbers, laid
    /// out by that word.
    fn swapped_table(entries: &[(u32, u16, &str)], version: u32) -> Vec<u8> {
        let mut bytes = vec![1, 0, 0, 0];
        bytes.extend(version.to_le_bytes());
        bytes.extend(b"tjbo");
        let layout = version as i32;
        for &(guid, id, name) in entries {
            bytes.extend(guid.to_be_bytes());
            bytes.extend(0x0101_0102u32.to_be_bytes());
            bytes.extend(0x0202_0203u32.to_be_bytes());
            bytes.extend(id.to_be_bytes());
            if layout >= 2 {
                bytes.extend(4u16.to_be_bytes());
            }
            bytes.extend(name.as_bytes());
            bytes.push(0);
            if !bytes.len().is_multiple_of(2) {
                bytes.push(0);
            }
            if layout >= 3 {
                bytes.extend(9u32.to_be_bytes());
            }
        }
        bytes.extend([0; 4]);
        bytes
    }

    #[test]
    fn a_nonzero_first_byte_swaps_every_number_but_the_version() {
        let entries = [
            (0x1234_5678, 0x0102, "one"),
            (0x0a0b_0c0d, 0x0304, "second"),
        ];
        for version in [1, 2, 3, 0x0200_0000] {
            let types = ObjectTypes::parse(&swapped_table(&entries, version)).unwrap();
            assert_eq!(types.version, version);
            assert_eq!(ids(&types), [(0x1234_5678, 0x0102), (0x0a0b_0c0d, 0x0304)]);
            let first = &types.entries[0];
            assert_eq!(
                (first.init_signature, first.main_signature),
                (0x0101_0102, 0x0202_0203)
            );
            assert_eq!(first.name, "one");
            assert_eq!(types.entries[1].name, "second");
            let layout = version as i32;
            assert_eq!(first.kind, if layout >= 2 { 4 } else { u16::MAX });
            assert_eq!(first.extra, (layout >= 3).then_some(9));
        }
        // Any nonzero byte, a negative one included, is the swapped order.
        let mut negative = swapped_table(&entries, 2);
        negative[0] = 0xff;
        assert_eq!(
            ids(&ObjectTypes::parse(&negative).unwrap()),
            [(0x1234_5678, 0x0102), (0x0a0b_0c0d, 0x0304)]
        );
        // A header written big-endian, version 2, has the raw version
        // 0x02000000: version 3's layout, with its extra word.
        let mut big = swapped_table(&entries, 3);
        big[4..8].copy_from_slice(&2u32.to_be_bytes());
        let types = ObjectTypes::parse(&big).unwrap();
        assert_eq!(types.version, 0x0200_0000);
        assert_eq!(types.entries[1].extra, Some(9));
        // The repeat check reads the swapped numbers.
        let repeat = swapped_table(&[(7, 1, "a"), (7, 2, "b")], 2);
        assert!(ObjectTypes::parse(&repeat).is_err());
        // Read little-endian, the same bytes are other numbers.
        let mut little = swapped_table(&entries, 2);
        little[0] = 0;
        assert_ne!(
            ObjectTypes::parse(&little).map(|t| ids(&t)).ok(),
            Some(vec![(0x1234_5678, 0x0102), (0x0a0b_0c0d, 0x0304)])
        );
    }

    #[test]
    fn a_resource_without_flag_0x10_is_read_big_endian() {
        let entries = [
            (0x1234_5678, 0x0102, "one"),
            (0x0a0b_0c0d, 0x0304, "second"),
        ];
        // Written whole big-endian: order byte 0, version 2 and the tag
        // byte-swapped, entries big-endian in version 2's layout.
        let mut big = swapped_table(&entries, 2);
        big[0] = 0;
        big[4..8].copy_from_slice(&2u32.to_be_bytes());
        big[8..12].copy_from_slice(b"objt");
        let types = ObjectTypes::parse_chunk(&big, 0).unwrap();
        assert_eq!(types.version, 2);
        assert_eq!(ids(&types), [(0x1234_5678, 0x0102), (0x0a0b_0c0d, 0x0304)]);
        assert_eq!(types.entries[1].kind, 4);
        assert_eq!(types.entries[1].extra, None);
        // Any other flag bits change nothing; flag 0x10 reads it as is.
        assert_eq!(
            ids(&ObjectTypes::parse_chunk(&big, 0xffef).unwrap()),
            ids(&types)
        );
        assert!(ObjectTypes::parse_chunk(&big, 0x10).is_err());
        // With flag 0x10 it is `parse`.
        let little = table(2, &[(7, 1, "a")], &[0; 4]);
        assert_eq!(
            ids(&ObjectTypes::parse_chunk(&little, 0x10).unwrap()),
            ids(&ObjectTypes::parse(&little).unwrap())
        );
        // A little-endian table without the flag is swapped all the same,
        // and its tag no longer reads as the tag.
        assert!(ObjectTypes::parse_chunk(&little, 0).is_err());
        // Too short for a header, it is refused as `parse` refuses it.
        assert!(ObjectTypes::parse_chunk(&big[..11], 0).is_err());
    }

    #[test]
    fn kept_boundaries_are_refused() {
        // Versions 0 and below have no signatures (0x43a68f is signed).
        for version in [0, u32::MAX, 0x8000_0000] {
            let error = ObjectTypes::parse(&table(version, &[], &[0; 4])).unwrap_err();
            assert!(
                error.message.contains("unsupported objt version"),
                "{error:?}"
            );
        }
        // So is a big-endian header whose version's low byte is 128 or
        // more: its raw word is negative.
        let mut big = swapped_table(&[], 0);
        big[4..8].copy_from_slice(&128u32.to_be_bytes());
        let error = ObjectTypes::parse(&big).unwrap_err();
        assert!(
            error.message.contains("unsupported objt version"),
            "{error:?}"
        );
        // The tag is checked.
        let mut tag = table(2, &[], &[0; 4]);
        tag[8] = b'x';
        assert!(ObjectTypes::parse(&tag).is_err());
    }
}

/// A house's GUID translation table (`Gtab` chunk 1), written by the
/// family import (0x4297f7) so a lot saved under a family's exported GUIDs
/// names the types the import made. The house read loads it (0x43ddc2,
/// 0x41578e) and passes every type-table GUID through
/// [`GuidTable::translate`] before looking up its definition (0x43a6fb).
///
/// The read (0x4158a4, through the stream at 0x464ec1) takes the byte
/// order from the payload's first byte: nonzero means each number is
/// stored big-endian (0x464970 swaps it). It skips the version and the
/// "batG" tag without checking them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuidTable {
    /// The header's version, in the payload's byte order. Not checked.
    pub version: u32,
    /// Old GUID, new GUID, in the file's order (0x4158a4: a 32-bit count,
    /// then the pairs).
    pub pairs: Vec<(u32, u32)>,
}

impl GuidTable {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        let swapped = r.take(4)?[0] != 0;
        let number = |r: &mut Reader<'_>| -> Result<u32> {
            let n = r.u32()?;
            Ok(if swapped { n.swap_bytes() } else { n })
        };
        let version = number(&mut r)?;
        r.take(4)?;
        let count = number(&mut r)? as usize;
        r.count(count, 8)?;
        let mut pairs = Vec::with_capacity(count);
        for _ in 0..count {
            pairs.push((number(&mut r)?, number(&mut r)?));
        }
        Ok(Self { version, pairs })
    }

    /// Writes the original's little-endian stream (0x4157b6, 0x415835).
    /// The four stream-header bytes are zero, and the version is always 0.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = vec![0; 8];
        bytes.extend(b"batG");
        let count = u32::try_from(self.pairs.len()).expect("Gtab pair count exceeds u32");
        bytes.extend(count.to_le_bytes());
        for &(old, new) in &self.pairs {
            bytes.extend(old.to_le_bytes());
            bytes.extend(new.to_le_bytes());
        }
        bytes
    }

    /// The GUID `guid` reads as (0x415751). The first pair not yet used
    /// whose old GUID matches replaces it, and the search starts over from
    /// the first pair, until no unused pair matches. So translations
    /// chain, and each pair is used at most once per GUID, which ends a
    /// cycle.
    pub fn translate(&self, mut guid: u32) -> u32 {
        let mut used = vec![false; self.pairs.len()];
        while let Some(at) = self
            .pairs
            .iter()
            .zip(&used)
            .position(|(&(old, _), &done)| old == guid && !done)
        {
            used[at] = true;
            guid = self.pairs[at].1;
        }
        guid
    }
}

#[cfg(test)]
mod guid_table_tests {
    use super::*;

    fn table(pairs: &[(u32, u32)]) -> Vec<u8> {
        let mut b = vec![0; 8];
        b.extend(b"batG");
        b.extend((pairs.len() as u32).to_le_bytes());
        for (old, new) in pairs {
            b.extend(old.to_le_bytes());
            b.extend(new.to_le_bytes());
        }
        b
    }

    #[test]
    fn writes_version_zero_and_round_trips_pairs_in_order() {
        let t = GuidTable {
            version: 7,
            pairs: vec![(0x1122_3344, 0x5566_7788), (0x1122_3344, 0x99aa_bbcc)],
        };
        let bytes = t.to_bytes();
        assert_eq!(bytes, table(&t.pairs));
        let parsed = GuidTable::parse(&bytes).unwrap();
        assert_eq!(parsed.version, 0);
        assert_eq!(parsed.pairs, t.pairs);
    }

    #[test]
    fn translations_chain_and_each_pair_is_used_once() {
        let t = GuidTable::parse(&table(&[(1, 2), (2, 3), (3, 1), (7, 8), (7, 9)])).unwrap();
        assert_eq!(t.pairs.len(), 5);
        // 1 -> 2 -> 3 -> 1, then (1, 2) is used: the cycle ends at 1.
        assert_eq!(t.translate(1), 1);
        assert_eq!(t.translate(2), 2);
        // The first matching pair wins.
        assert_eq!(t.translate(7), 8);
        assert_eq!(t.translate(5), 5);
    }

    #[test]
    fn the_first_byte_picks_the_byte_order_and_the_tag_is_not_checked() {
        // 0x464ec1 takes the order from byte 0; 0x464970 swaps each number.
        let mut b = vec![1, 0, 0, 0, 0, 0, 0, 7, b'x', b'x', b'x', b'x'];
        b.extend(1u32.to_be_bytes());
        b.extend(0x1122_3344u32.to_be_bytes());
        b.extend(0x5566_7788u32.to_be_bytes());
        let t = GuidTable::parse(&b).unwrap();
        assert_eq!((t.version, t.pairs), (7, vec![(0x1122_3344, 0x5566_7788)]));
    }

    #[test]
    fn a_short_table_is_an_error() {
        let mut b = table(&[(1, 2)]);
        b.truncate(b.len() - 1);
        assert!(GuidTable::parse(&b).is_err());
        let mut b = table(&[]);
        b[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(GuidTable::parse(&b).is_err());
        assert!(GuidTable::parse(&b[..10]).is_err());
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Simulator {
    pub version: u32,
    pub globals: Vec<i16>,
    pub ticks: u32,
    /// Native lot +0x1a8, sign-extended by 46cfb3. Zero starts a new registry
    /// pass; a false object Update can preserve a one-based slot here.
    pub scheduler_cursor: i16,
    pub funds: i32,
    pub lot_rng: u32,
    pub global_rng: u32,
    pub pending_funds: i32,
    pub lot_value: i32,
    pub objects_value: i32,
    pub architecture_value: i32,
    pub budget_days: Vec<Option<[i32; 8]>>,
    pub tail: Vec<u8>,
}
impl Simulator {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        let version = header(&mut r, b"IMIS")?;
        // 0x33 and 0x38 occur only in the base game's template houses. Their
        // fields through the budget read plausibly with this layout; 0x33's
        // unread tail is 24 bytes shorter. Not yet checked against the
        // original loader.
        if !(0x33..=0x49).contains(&version) {
            return r.fail(format!("unsupported SIMI version {version}"));
        }
        let mut globals = Vec::new();
        for _ in 0..if version >= 0x41 { 64 } else { 32 } {
            globals.push(r.i16()?);
        }
        let ticks = r.u32()?;
        let scheduler_cursor = r.i16()?;
        let funds = r.i32()?;
        let lot_rng = r.u32()?;
        let global_rng = r.u32()?;
        let pending_funds = r.i32()?;
        let lot_value = r.i32()?;
        let objects_value = r.i32()?;
        let architecture_value = r.i32()?;
        let mut budget_days = Vec::new();
        for _ in 0..6 {
            let valid = r.i32()?;
            if valid == 0 {
                budget_days.push(None);
            } else {
                let mut day = [0; 8];
                for value in &mut day {
                    *value = r.i32()?;
                }
                budget_days.push(Some(day));
            }
        }
        let tail = r.take(r.remaining())?.to_vec();
        Ok(Self {
            version,
            globals,
            ticks,
            scheduler_cursor,
            funds,
            lot_rng,
            global_rng,
            pending_funds,
            lot_value,
            objects_value,
            architecture_value,
            budget_days,
            tail,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HouseView {
    pub version: u32,
    pub fields: [i32; 4],
    pub camera_direction: i16,
    pub unknown_shorts: [i16; 2],
    pub unknown_word: u32,
    pub roof: String,
    pub tail: Vec<u8>,
}
impl HouseView {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        let version = header(&mut r, b"SUOH")?;
        let mut fields = [0; 4];
        for f in &mut fields {
            *f = r.i32()?;
        }
        let camera_direction = r.i16()?;
        let unknown_shorts = [r.i16()?, r.i16()?];
        let unknown_word = r.u32()?;
        let roof = western(r.cstr()?);
        let tail = r.take(r.remaining())?.to_vec();
        Ok(Self {
            version,
            fields,
            camera_direction,
            unknown_shorts,
            unknown_word,
            roof,
            tail,
        })
    }
}

/// HOUS 1 is the House model, distinct from the HOUS 0 viewer resource.
/// The native 0x00416568 stores an aligned string then six pairs of i32s.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct House {
    pub version: u32,
    pub name: String,
    pub pairs: [[i32; 2]; 6],
    pub tail: Vec<u8>,
}
impl House {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        let version = header(&mut r, b"SUOH")?;
        if !(0x26..=0x49).contains(&version) {
            return r.fail(format!("unsupported house model version {version}"));
        }
        let name = padded_string(&mut r)?;
        let mut pairs = [[0; 2]; 6];
        for pair in &mut pairs {
            pair[0] = r.i32()?;
            pair[1] = r.i32()?;
        }
        let tail = r.take(r.remaining())?.to_vec();
        Ok(Self {
            version,
            name,
            pairs,
            tail,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceEntry {
    /// Saved lot ID; resource catalogs assign different runtime IDs on load.
    pub id: u16,
    /// Material number inside the named file, independent of zoom offsets.
    pub local: u16,
    /// Native nearest-material fallback key (category and RGB channels).
    pub fallback: u32,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceMapping {
    pub name: String,
    pub entries: Vec<SurfaceEntry>,
}
pub fn surface_map(bytes: &[u8], chunk_id: u16, floor: bool) -> Result<Vec<SurfaceMapping>> {
    let mut r = Reader::new(bytes);
    let version = header(&mut r, if floor { b"mRLF" } else { b"mLAW" })?;
    if version != 0 || chunk_id > 1 {
        return r.fail("unsupported surface map version/id");
    }
    let count = r.u32()? as usize;
    // Empty names and empty per-file vectors are both serializable. Bound
    // allocations by remaining bytes without inventing a nonempty record.
    r.count(count, 6)?;
    let mut entries = Vec::new();
    for _ in 0..count {
        let name = padded_string(&mut r)?;
        let n = r.u32()? as usize;
        r.count(n, if chunk_id == 0 { 6 } else { 8 })?;
        let mut materials = Vec::with_capacity(n);
        for _ in 0..n {
            // 0x4a34a4 reads byte IDs for legacy chunk 0. 0x4a32a3
            // reads both IDs as words for chunk 1; neither is a flags byte.
            let (id, local) = if chunk_id == 0 {
                (u16::from(r.u8()?), u16::from(r.u8()?))
            } else {
                (r.u16()?, r.u16()?)
            };
            materials.push(SurfaceEntry {
                id,
                local,
                fallback: r.u32()?,
            });
        }
        entries.push(SurfaceMapping {
            name,
            entries: materials,
        });
    }
    if r.remaining() != 0 {
        return r.fail("trailing surface map bytes");
    }
    Ok(entries)
}

#[cfg(test)]
mod simulator_tests {
    use super::*;

    fn simulator(version: u32) -> Vec<u8> {
        let mut b = vec![0; 4];
        b.extend(version.to_le_bytes());
        b.extend(b"IMIS");
        let globals = if version >= 0x41 { 64 } else { 32 };
        for g in 0..globals {
            b.extend((g as i16).to_le_bytes());
        }
        b.extend(9175u32.to_le_bytes());
        b.extend(0i16.to_le_bytes());
        for n in [94500u32, 0xea8b_32d0, 0xeb1b, 0, 4500, 0, 0] {
            b.extend(n.to_le_bytes());
        }
        b.extend(1i32.to_le_bytes());
        for n in 1..=8i32 {
            b.extend(n.to_le_bytes());
        }
        for _ in 0..5 {
            b.extend(0i32.to_le_bytes());
        }
        b.extend([7; 3]);
        b
    }

    #[test]
    fn reads_template_house_versions() {
        for version in [0x33, 0x38, 0x3e, 0x41, 0x49] {
            let sim = Simulator::parse(&simulator(version)).unwrap();
            assert_eq!(sim.globals.len(), if version >= 0x41 { 64 } else { 32 });
            assert_eq!(sim.globals[31], 31);
            assert_eq!(sim.ticks, 9175);
            assert_eq!(sim.funds, 94500);
            assert_eq!(sim.lot_rng, 0xea8b_32d0);
            assert_eq!(sim.lot_value, 4500);
            assert_eq!(sim.budget_days[0], Some([1, 2, 3, 4, 5, 6, 7, 8]));
            assert!(sim.budget_days[1..].iter().all(Option::is_none));
            assert_eq!(sim.tail, [7; 3]);
        }
        for version in [0x32, 0x4a] {
            assert!(Simulator::parse(&simulator(version)).is_err());
        }
    }

    #[test]
    fn a_saved_surface_name_keeps_a_leading_byte_order_mark() {
        let mut b = Vec::new();
        b.extend(0u32.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend(b"mRLF");
        b.extend(1u32.to_le_bytes());
        b.extend(b"\xef\xbb\xbfplain.flr\0\0");
        b.extend(0u32.to_le_bytes());
        let map = surface_map(&b, 1, true).unwrap();
        assert_eq!(map[0].name, "\u{ef}\u{bb}\u{bf}plain.flr");
    }
}
