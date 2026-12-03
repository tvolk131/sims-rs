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
/// The proximities, `max_size` and `unknown` come in from version 5
/// (`0x46e1da..0x46e217`), the gradient from 7, the height from 8, the
/// facing from 9 and the resolution from 10. A field a stored version
/// predates takes the port's default below, not 1.91's: 1.91's entry
/// constructor starts the maximum size at 0 and the proximities at 16,
/// and below version 10 it shifts the proximities left by 4 and scales
/// the gradient (`0x46e28b..0x46e2b0`). Fields stay in stored units here.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Slot {
    pub kind: u16,
    pub offset: [f32; 3],
    pub standing: i32,
    pub sitting: i32,
    pub ground: i32,
    pub flags: u32,
    pub snap_target: i32,
    /// Proximities remain in the units of the stored SLOT version.
    /// Version 5 on; `[0; 3]` before (the port's default).
    pub proximity: [i32; 3],
    /// Version 5 on; 100 before (the port's default).
    pub max_size: i32,
    /// The word after `max_size`, loaded to the entry's `+0x14`
    /// (`0x46e210`). Version 5 on; 0 before. For a container entry
    /// (kind 0) it is the flags of the object record the constructor makes
    /// from that entry (`0x46e348..0x46e36c` → `0x46debb`), whose bit 2
    /// marks a person's head slot (`0x44678d`, `0x45966d`). See
    /// [`Slot::container_flags`].
    pub unknown: i32,
    pub gradient: f32,
    pub height: i32,
    pub facing: i32,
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
            let kind = r.u16()?;
            let offset = [r.f32()?, r.f32()?, r.f32()?];
            let standing = r.i32()?;
            let sitting = r.i32()?;
            let ground = r.i32()?;
            let flags = r.u32()?;
            let snap_target = r.i32()?;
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
