//! `FAMh`: a family's daily history, one record per game day.
//!
//! The daily append (0x42a21b, producer 0x429f14) adds one record per day.
//! The cheat-console dump (0x4f9e13 → 0x410fb7) prints it. No gameplay code
//! reads it. The loader (0x410305) keeps only a resource handle at family
//! +0x140, for both `Neighborhood.iff` (0x424bfc) and `.FAM` import
//! (0x428fbb). The lazy decode (0x4109a9 → 0x4113d8 → 0x41180a, 0x411411
//! per record) runs when the vector is first needed and frees the handle.
//! The writer (0x410696) copies the payload unchanged while the handle is
//! still set (0x4107a8) and otherwise re-encodes it (0x4107ee), as
//! [`FamilyHistory::to_bytes`] does.
//!
//! Container: byte 0 is the byte-order byte (0x464ec1). A nonzero byte
//! swaps raw (unpacked) values only. The writer stores zero in bytes 0–3
//! (0x464d40). Bytes 4..8 hold the version as a little-endian word (the
//! writer stores 1). Bytes 8..12 hold the tag word 0x46414d68, which the
//! reader ignores. Byte 12 is the packed flag (0x464860/0x4647a7). The body
//! starts at byte 13. Packed bodies use [`crate::field`]'s stream. Raw
//! bodies use fixed-width values.
use crate::field::{FieldWriter, Fields};
use crate::reader::{Out, Reader};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// The record limit. The daily append drops the oldest record first when
/// the vector holds this many (0x410f98, 0x41165f).
pub const MAX_RECORDS: usize = 1024;

/// The most records [`FamilyHistory::parse`] decodes. The game never writes
/// more than [`MAX_RECORDS`], but its reader (0x4109a9) takes any count;
/// a packed record can be 30 bits, so without a bound a few megabytes of
/// hostile data would ask for gigabytes of records.
pub const MAX_PARSED_RECORDS: usize = 64 * MAX_RECORDS;

/// Offset of the body, after the header and the packed flag.
const BODY: usize = 13;

/// Values in one record (0x411411).
const FIELDS: usize = 30;

/// How each record value is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Width {
    /// A 16-bit field (0x464885).
    Short,
    /// A 32-bit field from version 1, otherwise a sign-extended 16-bit field.
    Wide,
    /// A 32-bit field in every version (0x464970).
    Int,
}

use Width::{Int, Short, Wide};

/// Record values in stream order. Each value's in-memory offset is listed
/// on the matching [`HistoryRecord`] field.
#[rustfmt::skip]
const LAYOUT: [Width; FIELDS] = [
    Short, Short, Short, Short, Short, Short, Short, Short, // +00..+0e
    Wide, Wide, // +10, +14
    Short, Short, Short, Short, Short, Short, Short, // +18..+24
    Wide, Wide, Wide, Wide, Wide, Wide, // +28..+3c
    Int, Int, // +40, +44
    Short, Short, Short, Short, Short, // +48..+50
];

/// The smallest record size in bits: one clear bit per packed value.
const MIN_PACKED_BITS: usize = FIELDS;

/// One day's record (0x54 bytes in memory), as produced by 0x429f14 and
/// labelled by the dump at 0x410fb7. Budget values follow the budget
/// categories: spending is positive and earnings are negative.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryRecord {
    /// +00: the family's lot (house) number (family +0x110, the `FAMI` house).
    pub lot: i16,
    /// +02: family members on the lot.
    pub members: i16,
    /// +04: adult males.
    pub adult_males: i16,
    /// +06: adult females.
    pub adult_females: i16,
    /// +08: child males.
    pub child_males: i16,
    /// +0a: child females.
    pub child_females: i16,
    /// +0c: adults with a job.
    pub workers: i16,
    /// +0e: object count.
    pub objects: i16,
    /// +10: value of the objects. 16-bit before version 1.
    pub objects_value: i32,
    /// +14: value of the architecture. 16-bit before version 1.
    pub architecture_value: i32,
    /// +18: house square footage.
    pub square_footage: i16,
    /// +1a: house size.
    pub house_size: i16,
    /// +1c: furnishings rating.
    pub furnishings_rating: i16,
    /// +1e: size rating.
    pub size_rating: i16,
    /// +20: yard rating.
    pub yard_rating: i16,
    /// +22: upkeep rating.
    pub upkeep_rating: i16,
    /// +24: layout rating.
    pub layout_rating: i16,
    /// +28: the day's income (budget category 1). 16-bit before version 1.
    pub income: i32,
    /// +2c: bills (category 4). 16-bit before version 1.
    pub bills: i32,
    /// +30: food (category 3). 16-bit before version 1.
    pub food: i32,
    /// +34: maintenance (category 5). 16-bit before version 1.
    pub maintenance: i32,
    /// +38: object spending (category 6). 16-bit before version 1.
    pub object_spending: i32,
    /// +3c: miscellaneous (categories 0 and 2). 16-bit before version 1.
    pub misc: i32,
    /// +40: architecture spending (category 7). 32-bit in every version.
    pub architecture_spending: i32,
    /// +44: family funds. 32-bit in every version.
    pub funds: i32,
    /// +48: romances out.
    pub romances_out: i16,
    /// +4a: romances in.
    pub romances_in: i16,
    /// +4c: friendships out.
    pub friendships_out: i16,
    /// +4e: friendships in.
    pub friendships_in: i16,
    /// +50: family friend count.
    pub friend_count: i16,
}

impl HistoryRecord {
    /// Builds a record from values in [`LAYOUT`] order. Short values are
    /// already 16-bit.
    fn from_values(v: [i32; FIELDS]) -> Self {
        let s = |i: usize| v[i] as i16;
        Self {
            lot: s(0),
            members: s(1),
            adult_males: s(2),
            adult_females: s(3),
            child_males: s(4),
            child_females: s(5),
            workers: s(6),
            objects: s(7),
            objects_value: v[8],
            architecture_value: v[9],
            square_footage: s(10),
            house_size: s(11),
            furnishings_rating: s(12),
            size_rating: s(13),
            yard_rating: s(14),
            upkeep_rating: s(15),
            layout_rating: s(16),
            income: v[17],
            bills: v[18],
            food: v[19],
            maintenance: v[20],
            object_spending: v[21],
            misc: v[22],
            architecture_spending: v[23],
            funds: v[24],
            romances_out: s(25),
            romances_in: s(26),
            friendships_out: s(27),
            friendships_in: s(28),
            friend_count: s(29),
        }
    }

    /// The record's values in [`LAYOUT`] order.
    fn values(&self) -> [i32; FIELDS] {
        let s = i32::from;
        [
            s(self.lot),
            s(self.members),
            s(self.adult_males),
            s(self.adult_females),
            s(self.child_males),
            s(self.child_females),
            s(self.workers),
            s(self.objects),
            self.objects_value,
            self.architecture_value,
            s(self.square_footage),
            s(self.house_size),
            s(self.furnishings_rating),
            s(self.size_rating),
            s(self.yard_rating),
            s(self.upkeep_rating),
            s(self.layout_rating),
            self.income,
            self.bills,
            self.food,
            self.maintenance,
            self.object_spending,
            self.misc,
            self.architecture_spending,
            self.funds,
            s(self.romances_out),
            s(self.romances_in),
            s(self.friendships_out),
            s(self.friendships_in),
            s(self.friend_count),
        ]
    }
}

/// A decoded `FAMh` payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyHistory {
    /// Byte 0. Nonzero reads raw values big-endian.
    pub byte_order: u8,
    /// Bytes 4..8. From 1, the eight [`Width::Wide`] values are 32-bit.
    pub version: u32,
    /// Byte 12.
    pub packed: bool,
    /// Records, oldest first.
    pub records: Vec<HistoryRecord>,
    /// Bytes read, through the last record's partly used byte. The writer
    /// leaves nothing after it, so a whole payload has `consumed == len`.
    pub consumed: usize,
}

enum Stream<'a> {
    Packed(Fields<'a>),
    Raw { reader: Reader<'a>, big: bool },
}

impl Stream<'_> {
    fn read(&mut self, width: Width, wide: bool) -> Result<i32> {
        let int = matches!(width, Int) || (wide && width == Wide);
        match self {
            Self::Packed(fields) => {
                let value = if int {
                    fields.i32()
                } else {
                    fields.i16().map(i32::from)
                };
                // Field errors count from the start of the body.
                value.map_err(|error| Error::new(BODY + error.offset, error.message))
            }
            Self::Raw { reader, big } => Ok(match (int, *big) {
                (true, false) => reader.i32()?,
                (true, true) => reader.be32()? as i32,
                (false, false) => i32::from(reader.i16()?),
                (false, true) => i32::from(reader.be16()? as i16),
            }),
        }
    }
    fn position(&self) -> usize {
        match self {
            Self::Packed(fields) => BODY + fields.byte_position(),
            Self::Raw { reader, .. } => reader.pos,
        }
    }
    /// Whether `count` records can fit in what remains.
    fn fits(&self, count: usize, wide: bool) -> bool {
        match self {
            Self::Packed(fields) => count <= fields.remaining_bits() / MIN_PACKED_BITS,
            Self::Raw { reader, .. } => {
                let size: usize = LAYOUT
                    .iter()
                    .map(|&width| match width {
                        Short => 2,
                        Wide if !wide => 2,
                        Wide | Int => 4,
                    })
                    .sum();
                count <= reader.remaining() / size
            }
        }
    }
}

impl FamilyHistory {
    /// Decodes a payload as 0x4109a9 does. The count is a 32-bit field.
    /// A negative count, a count past [`MAX_PARSED_RECORDS`] or the
    /// remaining data, or a truncated record is an error.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        let byte_order = reader.u8()?;
        reader.skip(3)?;
        let version = reader.u32()?;
        reader.skip(4)?; // The tag, which the reader ignores.
        let packed = reader.u8()? != 0;
        // The reference decoder compares the version as a signed word.
        let wide = version as i32 >= 1;
        let mut stream = if packed {
            Stream::Packed(Fields::new(&bytes[BODY..], BODY))
        } else {
            Stream::Raw {
                reader,
                big: byte_order != 0,
            }
        };
        let count = stream.read(Int, wide)?;
        if count < 0 || count as usize > MAX_PARSED_RECORDS || !stream.fits(count as usize, wide) {
            return Err(Error::new(
                stream.position(),
                format!("invalid FAMh record count {count}"),
            ));
        }
        let mut records = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let mut values = [0; FIELDS];
            for (value, &width) in values.iter_mut().zip(&LAYOUT) {
                *value = stream.read(width, wide)?;
            }
            records.push(HistoryRecord::from_values(values));
        }
        Ok(Self {
            byte_order,
            version,
            packed,
            records,
            consumed: stream.position(),
        })
    }

    /// The payload 0x4107ee writes: four zero bytes, version 1, the tag
    /// word, the packed flag 1, then in packed fields the record count and
    /// each record's values (0x464dbd, 0x464cdf). `byte_order`, `version`,
    /// `packed` and `consumed` are not written. More than
    /// [`MAX_PARSED_RECORDS`] records is an error, as [`Self::parse`]
    /// would refuse the payload.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Out::header(1, b"hMAF");
        out.u8(1);
        let mut fields = FieldWriter::new();
        let count = i32::try_from(self.records.len())
            .ok()
            .filter(|&count| count as usize <= MAX_PARSED_RECORDS)
            .ok_or_else(|| {
                Error::new(
                    0,
                    format!(
                        "FAMh record count {} past {MAX_PARSED_RECORDS}",
                        self.records.len()
                    ),
                )
            })?;
        fields.i32(count);
        for record in &self.records {
            for (value, &width) in record.values().into_iter().zip(&LAYOUT) {
                match width {
                    Short => fields.i16(value as i16),
                    Wide | Int => fields.i32(value),
                }
            }
        }
        out.0.extend(fields.finish());
        Ok(out.0)
    }

    /// Appends a day's record as 0x42a21b does, dropping the oldest record
    /// first when [`MAX_RECORDS`] are already held.
    pub fn push_daily(&mut self, record: HistoryRecord) {
        if self.records.len() >= MAX_RECORDS {
            self.records.remove(0);
        }
        self.records.push(record);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY_RECORD: [u8; 18] = [
        0, 0, 0, 0, 1, 0, 0, 0, 0x68, 0x4d, 0x41, 0x46, 1, 0x80, 0x80, 0, 0, 0,
    ];
    const MIXED: [u8; 26] = [
        0, 0, 0, 0, 1, 0, 0, 0, 0x68, 0x4d, 0x41, 0x46, 1, 0x80, 0xcf, 0x80, 0xc1, 0x11, 0x70, 0,
        0x01, 0x83, 0x0d, 0x40, 0x10, 0x60,
    ];

    fn mixed_record() -> HistoryRecord {
        HistoryRecord {
            lot: -1,
            objects_value: 70000,
            funds: 100_000,
            friend_count: 3,
            ..HistoryRecord::default()
        }
    }

    /// A raw (unpacked) payload with the given byte-order byte and version.
    fn raw(order: u8, version: u32, records: &[HistoryRecord]) -> Vec<u8> {
        let big = order != 0;
        let mut bytes = vec![order, 0, 0, 0];
        bytes.extend(version.to_le_bytes());
        bytes.extend(b"hMAF");
        bytes.push(0);
        let int = |bytes: &mut Vec<u8>, value: i32| {
            bytes.extend(if big {
                value.to_be_bytes()
            } else {
                value.to_le_bytes()
            });
        };
        int(&mut bytes, records.len() as i32);
        for record in records {
            for (value, &width) in record.values().into_iter().zip(&LAYOUT) {
                if width == Int || (width == Wide && version >= 1) {
                    int(&mut bytes, value);
                } else if big {
                    bytes.extend((value as i16).to_be_bytes());
                } else {
                    bytes.extend((value as i16).to_le_bytes());
                }
            }
        }
        bytes
    }

    #[test]
    fn an_empty_record_round_trips() {
        let history = FamilyHistory::parse(&EMPTY_RECORD).unwrap();
        assert_eq!(history.version, 1);
        assert!(history.packed);
        assert_eq!(history.records, [HistoryRecord::default()]);
        assert_eq!(history.consumed, EMPTY_RECORD.len());
        assert_eq!(history.to_bytes().unwrap(), EMPTY_RECORD);
    }

    #[test]
    fn mixed_widths_round_trip() {
        let history = FamilyHistory::parse(&MIXED).unwrap();
        assert_eq!(history.records, [mixed_record()]);
        assert_eq!(history.consumed, MIXED.len());
        assert_eq!(history.to_bytes().unwrap(), MIXED);
    }

    #[test]
    fn version_zero_reads_wide_values_as_shorts() {
        // Packed, version 0: count 1, lot -1, seven zeros, objects value -2
        // as a 16-bit field (1 00 11110), then 21 zeros.
        let mut writer = FieldWriter::new();
        writer.i32(1);
        writer.i16(-1);
        for _ in 0..7 {
            writer.i16(0);
        }
        writer.i16(-2);
        for _ in 0..21 {
            writer.i16(0);
        }
        let mut bytes = vec![0, 0, 0, 0, 0, 0, 0, 0];
        bytes.extend(b"hMAF");
        bytes.push(1);
        bytes.extend(writer.finish());
        let history = FamilyHistory::parse(&bytes).unwrap();
        assert_eq!(history.version, 0);
        let expected = HistoryRecord {
            lot: -1,
            objects_value: -2,
            ..HistoryRecord::default()
        };
        assert_eq!(history.records, [expected]);
        assert_eq!(history.consumed, bytes.len());

        // Raw, version 0: wide values take two bytes; the two Int values four.
        let record = HistoryRecord {
            objects_value: -300,
            misc: 1234,
            architecture_spending: 70000,
            funds: -100_000,
            ..mixed_record()
        };
        let bytes = raw(0, 0, &[record]);
        assert_eq!(bytes.len(), BODY + 4 + 64);
        let history = FamilyHistory::parse(&bytes).unwrap();
        assert_eq!(history.records, [record]);
        assert_eq!(history.consumed, bytes.len());
    }

    #[test]
    fn unpacked_payloads_in_both_byte_orders() {
        let records = [
            mixed_record(),
            HistoryRecord {
                members: 4,
                adult_males: 1,
                adult_females: 1,
                child_males: 1,
                child_females: 1,
                workers: 2,
                objects: 40,
                architecture_value: 12345,
                square_footage: 300,
                layout_rating: -2,
                income: -500,
                bills: 120,
                architecture_spending: 9,
                funds: 20000,
                romances_in: 1,
                friendships_out: 2,
                ..HistoryRecord::default()
            },
        ];
        for order in [0, 1] {
            let bytes = raw(order, 1, &records);
            assert_eq!(bytes.len(), BODY + 4 + 2 * 80);
            let history = FamilyHistory::parse(&bytes).unwrap();
            assert_eq!(history.byte_order, order);
            assert!(!history.packed);
            assert_eq!(history.records, records);
            assert_eq!(history.consumed, bytes.len());
            // The writer always packs.
            let packed = history.to_bytes().unwrap();
            assert_eq!(FamilyHistory::parse(&packed).unwrap().records, records);
        }
        // The byte-order byte changes how raw values read.
        let mut swapped = raw(0, 1, &records);
        swapped[0] = 1;
        assert!(FamilyHistory::parse(&swapped).is_err());
    }

    #[test]
    fn rejects_bad_counts_and_truncation() {
        // Count -1 (1 00 111111).
        let mut negative = EMPTY_RECORD[..BODY].to_vec();
        negative.extend([0x9f, 0x80]);
        let error = FamilyHistory::parse(&negative).unwrap_err();
        assert!(error.message.contains("count -1"), "{error}");

        // Count 2 with room for one record.
        let mut writer = FieldWriter::new();
        writer.i32(2);
        let mut bytes = EMPTY_RECORD[..BODY].to_vec();
        bytes.extend(writer.finish());
        bytes.extend([0; 4]);
        assert!(FamilyHistory::parse(&bytes).is_err());

        // A count past the parse bound, with room for every record.
        let mut writer = FieldWriter::new();
        writer.i32((MAX_PARSED_RECORDS + 1) as i32);
        let mut bytes = EMPTY_RECORD[..BODY].to_vec();
        bytes.extend(writer.finish());
        bytes.extend(vec![0; (MAX_PARSED_RECORDS + 1) * FIELDS / 8 + 8]);
        let error = FamilyHistory::parse(&bytes).unwrap_err();
        assert!(error.message.contains("record count"), "{error}");
        // ... which the writer refuses too, and takes at the bound.
        let mut history = FamilyHistory {
            records: vec![HistoryRecord::default(); MAX_PARSED_RECORDS + 1],
            ..FamilyHistory::default()
        };
        assert!(history.to_bytes().is_err());
        history.records.pop();
        let bytes = history.to_bytes().expect("at the bound");
        assert_eq!(
            FamilyHistory::parse(&bytes).expect("parses").records.len(),
            MAX_PARSED_RECORDS
        );

        for len in 0..MIXED.len() {
            assert!(FamilyHistory::parse(&MIXED[..len]).is_err(), "{len}");
        }
        let unpacked = raw(0, 1, &[mixed_record()]);
        for len in 0..unpacked.len() {
            assert!(FamilyHistory::parse(&unpacked[..len]).is_err(), "{len}");
        }
    }

    #[test]
    fn the_daily_append_keeps_the_newest_records() {
        let mut history = FamilyHistory::default();
        for day in 0..MAX_RECORDS + 3 {
            history.push_daily(HistoryRecord {
                funds: day as i32,
                ..HistoryRecord::default()
            });
        }
        assert_eq!(history.records.len(), MAX_RECORDS);
        assert_eq!(history.records[0].funds, 3);
        assert_eq!(
            history.records.last().unwrap().funds,
            (MAX_RECORDS + 2) as i32
        );
    }
}
