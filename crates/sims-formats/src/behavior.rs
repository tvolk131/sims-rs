use crate::reader::Reader;
use crate::{Error, Result};

#[derive(Debug, Clone, serde::Serialize)]
pub struct Instruction {
    pub opcode: u16,
    pub on_true: u8,
    pub on_false: u8,
    pub operands: [u8; 8],
}
#[derive(Debug, Clone, serde::Serialize)]
pub struct Behavior {
    pub format: u16,
    pub kind: u8,
    pub args: u8,
    pub locals: u16,
    /// The header word at offset 8. The original sums these into the
    /// signatures a save keeps per object type (0x4026ed).
    pub revision: u32,
    pub instructions: Vec<Instruction>,
}
impl Behavior {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        let format = r.u16()?;
        if !matches!(format, 0x8000..=0x8002) {
            return r.fail(format!("unsupported BHAV version {format:#06x}"));
        }
        let count = r.u16()? as usize;
        // Native 1.91 consults kind in all versions, and argument/local bytes in
        // 0x8001 too. Preserve raw header fields; execution applies version limits.
        let kind = r.u8()?;
        let args = r.u8()?;
        let locals = r.u16()?;
        let revision = r.u32()?;
        r.count(count, 12)?;
        let mut instructions = Vec::with_capacity(count);
        for _ in 0..count {
            instructions.push(Instruction {
                opcode: r.u16()?,
                on_true: r.u8()?,
                on_false: r.u8()?,
                operands: r.take(8)?.try_into().unwrap(),
            });
        }
        Ok(Self {
            format,
            kind,
            args,
            locals,
            revision,
            instructions,
        })
    }
    pub fn disassemble(&self, resolve: impl Fn(u16) -> Option<String>) -> String {
        use std::fmt::Write;
        let mut out = format!(
            "BHAV {:#06x} · {} instructions · {} arguments · {} locals\n\n",
            self.format,
            self.instructions.len(),
            self.args,
            self.locals
        );
        for (i, ins) in self.instructions.iter().enumerate() {
            let operation = if ins.opcode < 256 {
                format!("primitive {:#06x}", ins.opcode)
            } else {
                let scope = if ins.opcode < 4096 {
                    "global"
                } else if ins.opcode < 8192 {
                    "local"
                } else {
                    "semiglobal"
                };
                format!(
                    "call {scope} {:#06x}{}",
                    ins.opcode,
                    resolve(ins.opcode)
                        .map(|s| format!("  {s}"))
                        .unwrap_or_default()
                )
            };
            let operands = ins
                .operands
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<Vec<_>>()
                .join(" ");
            let _ = writeln!(
                out,
                "{i:03}  {operation}\n     true → {}   false → {}\n     operands  {operands}",
                branch(ins.on_true, self.instructions.len()),
                branch(ins.on_false, self.instructions.len())
            );
        }
        out
    }
}
pub fn branch(target: u8, count: usize) -> String {
    match target {
        0xFD => "ERROR".into(),
        0xFE => "RETURN TRUE".into(),
        0xFF => "RETURN FALSE".into(),
        n if (n as usize) < count => format!("{n:03}"),
        n => format!("INVALID ({n})"),
    }
}

/// Which library the VM looks a tree ID up in, for a running tree and for a callee
/// alike (`sims_vm`'s `behavior_from_owner`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TreeScope {
    /// `256..=4095`: `Global.iff`.
    Global,
    /// `4096..=8191`: the code owner's own file.
    Private,
    /// `8192..`: the code owner's `GLOB`-linked semi-global file.
    SemiGlobal,
}

impl TreeScope {
    /// The library tree `id` is looked up in, or `None` for a primitive (`0..=255`).
    #[must_use]
    pub fn of(id: u16) -> Option<Self> {
        match id {
            0..=255 => None,
            256..=4095 => Some(Self::Global),
            4096..=8191 => Some(Self::Private),
            _ => Some(Self::SemiGlobal),
        }
    }
}

/// The instruction-opcode bit the VM refuses before dispatching the instruction
/// (0x474bf4 -> 0x474b33 writes to the shared BHAV resource).
pub const INSTRUCTION_FLAG: u16 = 0x8000;

/// Whether the VM refuses an instruction with `opcode` before dispatching it.
#[must_use]
pub fn instruction_refused(opcode: u16) -> bool {
    opcode & INSTRUCTION_FLAG != 0
}

/// Why the VM cannot build a call frame for a tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameDimensionsError {
    /// The tree has no instructions.
    Empty,
    /// The format word is not one the interpreter runs.
    Format(u16),
}

impl Behavior {
    /// A call frame's argument and local counts, as the interpreter takes them before a
    /// call reads its arguments (legacy lib.rs:1550). Format 0x8000 always has four
    /// arguments and no locals, and 0x8001 caps both at four. The local count is a byte.
    pub fn frame_dimensions(&self) -> std::result::Result<(usize, usize), FrameDimensionsError> {
        if self.instructions.is_empty() {
            return Err(FrameDimensionsError::Empty);
        }
        let locals = self.locals as u8;
        let (args, locals) = match self.format {
            0x8000 => (4, 0),
            0x8001 => (self.args.min(4), locals.min(4)),
            0x8002 => (self.args, locals),
            format => return Err(FrameDimensionsError::Format(format)),
        };
        Ok((usize::from(args), usize::from(locals)))
    }
}

#[derive(Debug, Clone)]
pub struct ObjectDefinition {
    pub stand_function: u16,
    /// 2 is a person.
    pub object_type: u16,
    /// Nonzero for every tile of a multi-tile object: the group it belongs to.
    pub master_id: u16,
    pub animation_table: u16,
    pub version: u32,
    pub graphic: u16,
    pub graphics: u16,
    pub table: u16,
    pub guid: u32,
    pub price: u16,
    pub catalog: u16,
    pub slots: u16,
}
impl ObjectDefinition {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        let version = r.u32()?;
        // 0x431759 in Sims.exe 1.91 upgrades versions 136 (0x88) and 137 (0x89)
        // to 138 (0x8a); early custom content uses 137.
        if !(136..=142).contains(&version) {
            return r.fail(format!("unsupported OBJD version {version}"));
        }
        r.skip(2)?;
        let graphic = r.u16()?;
        let graphics = r.u16()?;
        r.skip(4)?;
        let table = r.u16()?;
        r.skip(2)?; // interaction group
        let object_type = r.u16()?;
        let master_id = r.u16()?;
        r.skip(4)?; // sub-index, wash-hands tree
        let animation_table = r.u16()?;
        let guid = r.u32()?;
        r.skip(4)?;
        let price = r.u16()?;
        r.skip(2)?;
        let slots = r.u16()?;
        // CatalogStringsID is word 39 after the version; preceding fields stay raw in IFF.
        let mut fields = Reader::new(data);
        fields.skip(4 + 31 * 2)?;
        let stand_function = fields.u16()?;
        fields.skip(7 * 2)?;
        let catalog = fields.u16()?;
        Ok(Self {
            stand_function,
            object_type,
            master_id,
            animation_table,
            version,
            graphic,
            graphics,
            table,
            guid,
            price,
            catalog,
            slots,
        })
    }
}
#[derive(Debug, Clone)]
pub struct MotiveAdvertisement {
    pub minimum: i16,
    pub delta: i16,
    pub personality: u16,
}
#[derive(Debug, Clone)]
pub struct Interaction {
    pub action: u16,
    pub test: u16,
    pub string_index: u32,
    pub flags: u32,
    pub autonomy: u32,
    pub attenuation_code: u32,
    pub attenuation: f32,
    pub joining_index: i32,
    pub motives: Vec<MotiveAdvertisement>,
    pub flags2: u32,
}
#[derive(Debug, Clone)]
pub struct InteractionTable {
    pub version: u16,
    pub interactions: Vec<Interaction>,
}
impl InteractionTable {
    /// Reads a `TTAB` as Sims.exe 1.91 loads one (0x475a9c, 0x475cc0).
    ///
    /// The header is the entry count and the version; from version 9 a
    /// byte follows that turns on field compression. Each entry is then
    /// read by 0x475f37:
    ///
    /// - From version 6, by 0x475f57: action and test words, then motive
    ///   count, flags, string index, attenuation code, attenuation (a
    ///   float), autonomy threshold and joining index (dwords), then the
    ///   minimum, delta and personality words of each motive. Version 7
    ///   also links the strings to a `TTAs` resource, which reads no bytes
    ///   here.
    /// - Before version 6, by 0x47603d (see `before_version_6`).
    ///
    /// Version 10 adds a second flags dword after the motives, which 1.91
    /// does not read. Versions above 10 are refused.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        let count = r.u16()? as usize;
        if count == 0 {
            // The original's reader (0x475cc0) reads the version whatever
            // the count, and an empty table loads with no entries. A chunk
            // that ends before the version word is read past its end by
            // the original (0x464917), so it is rejected here. The install
            // has two such chunks, both of length 0.
            let version = r.u16()?;
            return Ok(Self {
                version,
                interactions: Vec::new(),
            });
        }
        let version = r.u16()?;
        if version > 10 {
            return r.fail(format!("unsupported TTAB version {version}"));
        }
        if version < 6 {
            let interactions = before_version_6(&mut r, count, version)?;
            return Ok(Self {
                version,
                interactions,
            });
        }
        let compressed = version >= 9 && r.u8()? == 1;
        let mut fields = Fields {
            data: &data[r.pos..],
            bit: 0,
            compressed,
        };
        let remaining = data.len() - r.pos;
        let min_entry_bytes = if compressed {
            // Even a fully zero-compressed interaction takes >= 8 field bits
            // (1 byte) for action, test, motives, flags, string_index,
            // attenuation, autonomy, and joining_index.
            1
        } else if version > 9 {
            36
        } else {
            32
        };
        if count > remaining / min_entry_bytes {
            return r.fail("impossible TTAB entry count");
        }
        let mut interactions = Vec::with_capacity(count.min(4096));
        for _ in 0..count {
            let action = fields.read(16)? as u16;
            let test = fields.read(16)? as u16;
            let motives = fields.read(32)? as usize;
            if motives > 256 {
                return r.fail("TTAB motive count exceeds limit");
            }
            let flags = fields.read(32)?;
            let string_index = fields.read(32)?;
            let attenuation_code = fields.read(32)?;
            let attenuation = f32::from_bits(fields.read(32)?);
            let autonomy = fields.read(32)?;
            let joining_index = fields.read(32)? as i32;
            let mut advertisements = Vec::with_capacity(motives);
            for _ in 0..motives {
                let minimum = fields.read(16)? as i16;
                let delta = fields.read(16)? as i16;
                let personality = fields.read(16)? as u16;
                advertisements.push(MotiveAdvertisement {
                    minimum,
                    delta,
                    personality,
                });
            }
            let flags2 = if version > 9 { fields.read(32)? } else { 0 };
            interactions.push(Interaction {
                action,
                test,
                string_index,
                flags,
                autonomy,
                attenuation_code,
                attenuation,
                joining_index,
                motives: advertisements,
                flags2,
            });
        }
        Ok(Self {
            version,
            interactions,
        })
    }
}
/// The motive slots of an entry made by the table (0x4755a7, whose two
/// callers, 0x43d79e and 0x456a02, both push 16). An entry made by the
/// entry constructor (0x475e23) has this many advertisements, each zero.
/// A reader before version 6 fills them in; from version 6 the file's
/// count replaces it.
const MOTIVE_SLOTS: usize = 16;

/// The entries of a table before version 6, as 0x47603d reads them.
///
/// Each entry starts from the constructor's defaults (0x475e23): test 0,
/// flags 0, attenuation code 3, autonomy threshold 50, joining index -1,
/// and [`MOTIVE_SLOTS`] zero advertisements. The constructor leaves the
/// string index and the attenuation float unwritten. Before version 4 the
/// table reader sets the string index to the entry's place (0x475dff);
/// from version 4 the entry's own dword does. Only code 0 reads the
/// attenuation float (0x475ec6), so 0.0 stands in for it in versions 0
/// and 1. Words
/// are read as signed, and a motive count below 1 reads no motives.
///
/// - Version 0: action, motive count, then (motive, value) word pairs.
/// - Version 1: as 0 with the test word after the action.
/// - Version 2: action, test, motive count, attenuation (float, code 0),
///   a word that is read and dropped, then one value word per motive.
/// - Version 3: action, test, motive count, flags (a word, sign-extended),
///   attenuation (code 0), then one value word per motive.
/// - Version 4: action, test, motive count, flags and string index
///   (dwords), attenuation (code 0), autonomy threshold (a dword), then
///   one value word per motive.
/// - Version 5: as 4 with the joining index (a dword) after the autonomy
///   threshold.
///
/// A value word sets the motive's delta to the value less its minimum,
/// which is 0 here. From version 2, values past the 16th are read and
/// dropped. Versions 0 and 1 name each motive and do not check the index;
/// the original then writes outside the entry's slots, so an index
/// outside 0..16 is refused here.
fn before_version_6(r: &mut Reader, count: usize, version: u16) -> Result<Vec<Interaction>> {
    // The fewest bytes an entry of each version takes.
    let least = [4, 6, 12, 12, 22, 26][usize::from(version)];
    if count > r.remaining() / least {
        return r.fail("impossible TTAB entry count");
    }
    let mut interactions = Vec::with_capacity(count);
    for place in 0..count {
        let mut entry = Interaction {
            action: r.u16()?,
            test: 0,
            string_index: if version < 4 { place as u32 } else { 0 },
            flags: 0,
            autonomy: 50,
            attenuation_code: if version < 2 { 3 } else { 0 },
            attenuation: 0.0,
            joining_index: -1,
            motives: vec![
                MotiveAdvertisement {
                    minimum: 0,
                    delta: 0,
                    personality: 0,
                };
                MOTIVE_SLOTS
            ],
            flags2: 0,
        };
        if version > 0 {
            entry.test = r.u16()?;
        }
        let motives = r.i16()?;
        if version < 2 {
            for _ in 0..motives {
                let motive = r.i16()?;
                let value = r.i16()?;
                let Some(slot) = usize::try_from(motive)
                    .ok()
                    .and_then(|m| entry.motives.get_mut(m))
                else {
                    return r.fail(format!(
                        "TTAB version {version} motive {motive} is outside the entry's \
                         {MOTIVE_SLOTS} slots"
                    ));
                };
                slot.delta = value.wrapping_sub(slot.minimum);
            }
        } else {
            match version {
                2 => {
                    entry.attenuation = r.f32()?;
                    r.u16()?;
                }
                3 => {
                    entry.flags = r.i16()? as i32 as u32;
                    entry.attenuation = r.f32()?;
                }
                _ => {
                    entry.flags = r.u32()?;
                    entry.string_index = r.u32()?;
                    entry.attenuation = r.f32()?;
                    entry.autonomy = r.u32()?;
                    if version == 5 {
                        entry.joining_index = r.i32()?;
                    }
                }
            }
            for motive in 0..usize::try_from(motives).unwrap_or(0) {
                let value = r.i16()?;
                if let Some(slot) = entry.motives.get_mut(motive) {
                    slot.delta = value.wrapping_sub(slot.minimum);
                }
            }
        }
        interactions.push(entry);
    }
    Ok(interactions)
}
struct Fields<'a> {
    data: &'a [u8],
    bit: usize,
    compressed: bool,
}
impl Fields<'_> {
    fn bits(&mut self, n: usize) -> Result<u32> {
        if n > self.data.len().saturating_mul(8).saturating_sub(self.bit) {
            return Err(Error::new(self.bit / 8, "truncated TTAB bit field"));
        }
        let mut value = 0;
        for _ in 0..n {
            value = (value << 1) | u32::from((self.data[self.bit / 8] >> (7 - self.bit % 8)) & 1);
            self.bit += 1;
        }
        Ok(value)
    }
    fn read(&mut self, size: usize) -> Result<u32> {
        if !self.compressed {
            let p = self.bit / 8;
            let mut r = Reader::new(&self.data[p..]);
            let v = if size == 16 {
                u32::from(r.u16()?)
            } else {
                r.u32()?
            };
            self.bit += size;
            return Ok(v);
        }
        if self.bits(1)? == 0 {
            return Ok(0);
        }
        let code = self.bits(2)? as usize;
        let width = if size == 16 {
            [5, 8, 13, 16][code]
        } else {
            [6, 11, 21, 32][code]
        };
        let value = self.bits(width)?;
        let signed = if width < 32 && value & (1 << (width - 1)) != 0 {
            value | (!0u32 << width)
        } else {
            value
        };
        Ok(if size == 16 { signed & 0xFFFF } else { signed })
    }
}
