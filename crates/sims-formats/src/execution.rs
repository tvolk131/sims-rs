//! Data needed by the headless VM: GLOB links, constants, and slot records.
//! Format references and scope limitations are recorded in docs/architecture.md.
use crate::{
    Result,
    reader::{Reader, western},
};
use serde::{Deserialize, Serialize};

/// The semi-global file a GLOB chunk names, or None for an empty name
/// (EP5 `ParkRockers.iff` links to nothing with a lone zero byte).
pub fn global_link(data: &[u8]) -> Result<Option<String>> {
    let mut r = Reader::new(data);
    let first = r.u8()?;
    let raw = if first < 48 {
        r.take(first as usize)?
    } else {
        // Both terminated and whole-payload filenames occur in reference readers.
        let n = data.iter().position(|b| *b == 0).unwrap_or(data.len());
        &data[..n]
    };
    if raw.contains(&0) {
        return r.fail("embedded NUL in GLOB name");
    }
    Ok((!raw.is_empty()).then(|| western(raw)))
}

pub fn constants(data: &[u8]) -> Result<Vec<i16>> {
    let mut r = Reader::new(data);
    let n = r.u8()? as usize;
    r.u8()?; // Flags remain in the original IFF.
    r.count(n, 2)?;
    (0..n).map(|_| r.i16()).collect()
}

/// Event table metadata. Loading/overriding object callbacks is a separate engine service.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ObjectFunction {
    pub condition: u16,
    pub action: u16,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ObjectFunctions {
    pub version: u32,
    pub entries: Vec<ObjectFunction>,
}
impl ObjectFunctions {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        r.u32()?;
        let version = r.u32()?;
        if version != 0 {
            return r.fail(format!("unsupported OBJf version {version}"));
        }
        if r.take(4)? != b"fJBO" {
            return r.fail("invalid OBJf magic");
        }
        let count = r.u32()? as usize;
        r.count(count, 4)?;
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            entries.push(ObjectFunction {
                condition: r.u16()?,
                action: r.u16()?,
            });
        }
        Ok(Self { version, entries })
    }
}

/// One SLOT entry, as 1.91's entry reader (`0x46e0de`) loads it.
///
/// Versions 0 to 2 (`0x46e0f4..0x46e178`) store only the offset and the
/// kind: x and y as floats, z as a float from version 1 and a signed
/// 16-bit word before it (`0x46e121..0x46e142`), then the kind, then from
/// version 2 one more word that is read and dropped (`0x46e154`). The
/// standing, sitting and ground words and the flags are 0 there
/// (`0x46e164..0x46e178`). Version 3 on (`0x46e180`) stores the kind, the
/// offset, those three words and the flags; the snap target comes in from
/// version 4 (`0x46e1c8`), -1 (the entry constructor's, `0x46dd48`)
/// before.
///
/// The proximities, `max_size` and `unknown` come in from version 5
/// (`0x46e1da..0x46e217`), the gradient from 7, the height from 8, the
/// facing from 9 and the resolution from 10. A field a stored version
/// predates takes the port's default below, not 1.91's: 1.91's entry
/// constructor (`0x46e068`, from the template `0x46dd48` builds) starts
/// the maximum size at 0, the proximities at 16 and the gradient at
/// 0.1875. Below version 9 it takes the facing from flag 0x200 (-3) or
/// else 0x400 (-1) and clears that flag (`0x46e254..0x46e274`), and below
/// version 10 it shifts the proximities left by 4 and scales the gradient
/// by 0.0625 (`0x46e28b..0x46e2b0`), stored or default alike. Neither is
/// done here: fields stay as stored, and `sims-vm` applies the defaults
/// and the conversions when it loads the table.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Slot {
    pub kind: u16,
    /// The entry's position. Its z is a whole number before version 1.
    pub offset: [f32; 3],
    /// Version 3 on; 0 before.
    pub standing: i32,
    /// Version 3 on; 0 before.
    pub sitting: i32,
    /// Version 3 on; 0 before.
    pub ground: i32,
    /// Version 3 on; 0 before.
    pub flags: u32,
    /// Version 4 on; -1 before.
    pub snap_target: i32,
    /// The three proximities (entry `+0x30`, `+0x34`, `+0x38`,
    /// `0x46e1e0..0x46e1ff`), as stored. Version 5 on; `[0; 3]` before
    /// (the port's default; 1.91's constructor starts them at 16).
    ///
    /// Version 10 stores them in the units 1.91 routes by. Below version
    /// 10 each unit is 16 of those: 1.91 shifts each proximity left by 4
    /// at load (`shl eax, 4` at `0x46e297..0x46e2ac`, the bits shifted out
    /// lost), stored or default alike, so a stored 1 below version 10 is
    /// 16 to the router. This field is the stored word, not the shifted one;
    /// `sims-vm`'s loader applies the shift.
    pub proximity: [i32; 3],
    /// Entry `+0x10` (`0x46e204`). Version 5 on; 100 before (the port's
    /// default; 1.91's constructor starts it at 0).
    pub max_size: i32,
    /// The word after `max_size`, loaded to the entry's `+0x14`
    /// (`0x46e210`). Version 5 on; 0 before. For a container entry
    /// (kind 0) it is the flags of the object record the constructor makes
    /// from that entry (`0x46e348..0x46e36c` → `0x46debb`), whose bit 2
    /// marks a person's head slot (`0x44678d`, `0x45966d`). See
    /// [`Slot::container_flags`].
    pub unknown: i32,
    /// Entry `+0x3c` (`0x46e222`). Version 7 on; 0.0 before (the port's
    /// default; 1.91's constructor starts it at 0.1875). As stored: below
    /// version 10, 1.91 scales it by 0.0625 at load (`0x46e28e..0x46e2a3`).
    pub gradient: f32,
    /// Version 8 on; 0 before.
    pub height: i32,
    /// Version 9 on; -2 before.
    pub facing: i32,
    /// Version 10 on; 16 before.
    pub resolution: i32,
}
impl Slot {
    /// [`Slot::unknown`] as the flags word 1.91 copies into the object
    /// record a container entry (kind 0) makes (`0x46debb`, from the
    /// entry's `+0x14`). Bit 2 there marks a person's head slot
    /// (`0x44678d..0x4467a1`). 0 for a SLOT older than version 5.
    pub fn container_flags(&self) -> u32 {
        self.unknown as u32
    }
}

/// A SLOT chunk: a 16-byte header, then `count` entries of one size per
/// version.
///
/// 1.91 reads the chunk through its resource stream (`0x464ec1`) and
/// the entry list at `0x46e5ec`. Where this reader differs:
///
/// - The version is the little-endian word at byte 4 (`0x464f21`), which
///   `0x46e0de` compares as signed: 1.91 reads 11 to `0x7fffffff` with
///   the version-10 layout and `0x80000000` on with the version-0 one.
///   Those are refused here: no installed chunk has one, and nothing says
///   what a later writer would add.
/// - 1.91 does not look at the magic; `TOLS` is required here.
/// - A non-zero first byte makes 1.91's stream byte-swap the integers it
///   reads (`0x464edd`; 16-bit at `0x464936..0x46494f`, 32-bit at
///   `0x464a23..0x464a46`): the count and every 16- and 32-bit word of an
///   entry. The version is read directly (`0x464f21`), and the floats are
///   copied as they are (`0x464ae7..0x464aef`, `0x464af9..0x464b13`).
///   Here the first word is read and dropped, and every field is
///   little-endian.
/// - 1.91 reads past the end of a short chunk (`0x464917`); refused here.
/// - 1.91 never checks that the offset or gradient is finite: the offset
///   is kept as read, and the gradient goes through the version-10
///   scaling below version 10. A non-finite one is refused here.
///
/// Every SLOT chunk in the installed Complete Collection (1,714, none
/// with trailing bytes) has version 4, 6, 7, 8, 9 or 10, the `TOLS`
/// magic, a zero first byte and finite geometry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Slots {
    pub version: u32,
    pub entries: Vec<Slot>,
}
impl Slots {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        r.u32()?;
        let version = r.u32()?;
        let stride = match version {
            // 0x46e0f4: x and y, z as a 16-bit word, the kind.
            0 => 12,
            // z as a float, and from version 2 a dropped word.
            1 => 14,
            2 => 16,
            // 0x46e180: the kind, the offset, three words and the flags.
            3 => 30,
            // 0x46e1c8: the snap target.
            4 => 34,
            // 0x46e1da: the proximities, the maximum size and the word
            // after it come in from version 5, 20 bytes more.
            5 | 6 => 54,
            7 => 58,
            8 => 62,
            9 => 66,
            10 => 70,
            _ => return r.fail(format!("unsupported SLOT version {version}")),
        };
        if r.take(4)? != b"TOLS" {
            return r.fail("invalid SLOT magic");
        }
        let count = r.u32()? as usize;
        r.count(count, stride)?;
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let (kind, offset, standing, sitting, ground, flags, snap_target) = if version <= 2 {
                let (x, y) = (r.f32()?, r.f32()?);
                let z = if version >= 1 {
                    r.f32()?
                } else {
                    f32::from(r.i16()?)
                };
                let kind = r.u16()?;
                if version >= 2 {
                    r.u16()?;
                }
                (kind, [x, y, z], 0, 0, 0, 0, -1)
            } else {
                let kind = r.u16()?;
                let offset = [r.f32()?, r.f32()?, r.f32()?];
                let (standing, sitting, ground, flags) = (r.i32()?, r.i32()?, r.i32()?, r.u32()?);
                let snap_target = if version >= 4 { r.i32()? } else { -1 };
                (kind, offset, standing, sitting, ground, flags, snap_target)
            };
            let (proximity, max_size, unknown) = if version >= 5 {
                ([r.i32()?, r.i32()?, r.i32()?], r.i32()?, r.i32()?)
            } else {
                ([0; 3], 100, 0)
            };
            let gradient = if version >= 7 { r.f32()? } else { 0.0 };
            let height = if version >= 8 { r.i32()? } else { 0 };
            let facing = if version >= 9 { r.i32()? } else { -2 };
            let resolution = if version >= 10 { r.i32()? } else { 16 };
            if !gradient.is_finite() || offset.iter().any(|n| !n.is_finite()) {
                return r.fail("non-finite SLOT geometry");
            }
            entries.push(Slot {
                kind,
                offset,
                standing,
                sitting,
                ground,
                flags,
                snap_target,
                proximity,
                max_size,
                unknown,
                gradient,
                height,
                facing,
                resolution,
            });
        }
        Ok(Self { version, entries })
    }
    /// The `index`th routing entry (kind 3).
    pub fn routing(&self, index: usize) -> Option<&Slot> {
        self.entries.iter().filter(|s| s.kind == 3).nth(index)
    }
}
