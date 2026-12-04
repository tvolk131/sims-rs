//! HIT programs: the bytecode of the sound scripts.
//!
//! A HIT file is a 16-byte header (`HIT!`, version 1, 8, `TRAX`) and then
//! code. Addresses are byte offsets into the file; the first instruction
//! is at 16. There is no table of entry points in the file: the HOT
//! file's `[TrackData]` maps each track data ID to an address.
//!
//! An instruction is one opcode byte and its operands. The opcode names
//! and numbers are the ones each HSM file lists (`note 1` to `waitle
//! 82`). *(code)* The operand layouts are the original's: its step
//! (0x57e0e3) takes the opcode less 1 through an 83-entry table
//! (0x57f40f), and each handler reads its own operands. Decoding each
//! install HIT file from byte 16 to its end lands on every entry point
//! its HOT file lists, and every branch and call names a track data ID
//! whose address is an instruction (the gated test). Of note:
//!
//! - `loadb`'s byte is unsigned (0x57e1c6).
//! - `error` (27) has no operand and fades the track out and kills it
//!   (0x57edc8); `assert` (28) reads its register and does the same.
//! - `add_to_group`, `remove_from_group` (29, 30) and `seqgroup_wait`
//!   (70) do nothing and have no operands (0x57f408).
//! - `smart_add` (35) has one register (0x57f0a8); `smart_removeall`
//!   (37) has none (0x57f114).
//! - `max` (45) and `min` (46) take a register and a 4-byte number, and
//!   compute the other way round: 45 writes the smaller (its error text
//!   names `Min`, 0x57ed67), 46 the larger (0x57ed21).
//! - `callentrypoint` (10), 26 and `push` to `pop` (52..57) are illegal
//!   instructions (0x57f3f4); the track is killed.
//! - Opcode 83, which no HSM file lists, chains a patch (0x57e116, one
//!   register); here it is `chain_patch`.
//!
//! Branches, calls and jumps name a track data ID, not an address. *(code)*
//! The original's `jump` (0x57e3ae) always takes a 4-byte ID and looks it
//! up (0x57cdb0); an unknown one leaves a null address, which faults and
//! kills the track (0x57d8e5 → 0x57bd45). For a listing, [`Program::decode`]
//! still takes one register byte when the 4 bytes are not a track data
//! ID of the program: 399 of the install's 401 jumps name one, and the
//! other two (in `simsgeneratedhitsource.hit`) only decode in line as
//! register jumps. The player runs a jump as the original does
//! ([`Program::jump_target`]).

use crate::{Error, Result};

/// The header's length; the first instruction's address.
pub const HEADER: usize = 16;

/// What one operand is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operand {
    /// A register number (one byte).
    Register,
    /// An unsigned byte (`loadb`, 0x57e1c6).
    Byte,
    /// A signed 32-bit little-endian number.
    Long,
    /// A track data ID (four bytes).
    Target,
}

use Operand::{Byte, Long, Register as R, Target};

/// The instruction names, by opcode, as the HSM files list them, with
/// their operands. Opcodes 0, 26 and above 83 are not instructions.
pub const OPCODES: [Option<(&str, &[Operand])>; 84] = [
    None,
    Some(("note", &[R, R])),
    Some(("note_on", &[R])),
    Some(("note_off", &[R])),
    Some(("loadb", &[R, Byte])),
    Some(("loadl", &[R, Long])),
    Some(("set", &[R, R])),
    Some(("call", &[Target])),
    Some(("return", &[])),
    Some(("wait", &[R])),
    Some(("callentrypoint", &[Target])),
    Some(("wait_samp", &[])),
    Some(("end", &[])),
    Some(("jump", &[Target])),
    Some(("test", &[R])),
    Some(("nop", &[])),
    Some(("add", &[R, R])),
    Some(("sub", &[R, R])),
    Some(("div", &[R, R])),
    Some(("mul", &[R, R])),
    Some(("cmp", &[R, R])),
    Some(("less", &[R, R])),
    Some(("greater", &[R, R])),
    Some(("not", &[R])),
    Some(("rand", &[R, R, R])),
    Some(("abs", &[R])),
    None,
    Some(("error", &[])),
    Some(("assert", &[R])),
    Some(("add_to_group", &[])),
    Some(("remove_from_group", &[])),
    Some(("get_var", &[R, R])),
    Some(("loop", &[])),
    Some(("set_loop", &[])),
    Some(("callback", &[R, R])),
    Some(("smart_add", &[R])),
    Some(("smart_remove", &[R])),
    Some(("smart_removeall", &[])),
    Some(("smart_setcrit", &[R])),
    Some(("smart_choose", &[R])),
    Some(("and", &[R, R])),
    Some(("nand", &[R, R])),
    Some(("or", &[R, R])),
    Some(("nor", &[R, R])),
    Some(("xor", &[R, R])),
    Some(("max", &[R, Long])),
    Some(("min", &[R, Long])),
    Some(("inc", &[R])),
    Some(("dec", &[R])),
    Some(("printreg", &[R])),
    Some(("play_trk", &[R])),
    Some(("kill_trk", &[R])),
    Some(("push", &[R])),
    Some(("push_mask", &[R, R])),
    Some(("push_vars", &[R, R])),
    Some(("call_mask", &[Target, R])),
    Some(("call_push", &[Target, R])),
    Some(("pop", &[R])),
    Some(("test1", &[])),
    Some(("test2", &[])),
    Some(("test3", &[])),
    Some(("test4", &[])),
    Some(("ifeq", &[Target])),
    Some(("ifne", &[Target])),
    Some(("ifgt", &[Target])),
    Some(("iflt", &[Target])),
    Some(("ifge", &[Target])),
    Some(("ifle", &[Target])),
    Some(("smart_setlist", &[R])),
    Some(("seqgroup_kill", &[R])),
    Some(("seqgroup_wait", &[])),
    Some(("seqgroup_return", &[R])),
    Some(("getsrcdatafield", &[R, R, R])),
    Some(("seqgroup_trkid", &[R, R])),
    Some(("setll", &[R, R])),
    Some(("setlt", &[R, R])),
    Some(("settl", &[R, R])),
    Some(("waiteq", &[R, R])),
    Some(("waitne", &[R, R])),
    Some(("waitgt", &[R, R])),
    Some(("waitlt", &[R, R])),
    Some(("waitge", &[R, R])),
    Some(("waitle", &[R, R])),
    Some(("chain_patch", &[R])),
];

/// The `jump` opcode, whose operand has two forms.
pub const JUMP: u8 = 13;

/// One decoded instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    pub address: u32,
    pub opcode: u8,
    /// The operands with their kinds, in order. A register jump has one
    /// [`Operand::Register`].
    pub operands: Vec<(Operand, i64)>,
    /// The instruction's length in bytes.
    pub length: u32,
}

impl Instruction {
    pub fn name(&self) -> &'static str {
        OPCODES[usize::from(self.opcode)].map_or("?", |(name, _)| name)
    }

    /// The operand values alone.
    pub fn values(&self) -> Vec<i64> {
        self.operands.iter().map(|(_, v)| *v).collect()
    }
}

impl Program {
    /// The track data ID a `jump` at `address` names: always the 4 bytes
    /// after the opcode, as the original reads them (0x57e3ae), whatever
    /// form [`Program::decode`] lists it in. None past the end.
    pub fn jump_target(&self, address: u32) -> Option<u32> {
        let at = address as usize + 1;
        self.code
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")))
    }
}

/// A HIT program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub major: u32,
    pub minor: u32,
    pub code: Vec<u8>,
}

impl Program {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < HEADER || &bytes[..4] != b"HIT!" || &bytes[12..16] != b"TRAX" {
            return Err(Error::format("HIT", 0, "not a HIT file"));
        }
        let word = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().expect("4 bytes"));
        Ok(Self {
            major: word(4),
            minor: word(8),
            code: bytes.to_vec(),
        })
    }

    /// Decodes the instruction at `address`. `is_target` says whether a
    /// number is one of the program's track data IDs, which decides the
    /// form of a `jump`.
    pub fn decode(&self, address: u32, is_target: &dyn Fn(u32) -> bool) -> Result<Instruction> {
        let at = address as usize;
        let fail = |offset: usize, message: &str| Err(Error::format("HIT", offset, message));
        if at < HEADER || at >= self.code.len() {
            return fail(at, "address outside the program");
        }
        let opcode = self.code[at];
        let Some((_, layout)) = OPCODES.get(usize::from(opcode)).copied().flatten() else {
            return fail(at, &format!("unknown opcode {opcode}"));
        };
        let mut operands = Vec::with_capacity(layout.len());
        let mut pos = at + 1;
        let long = |pos: usize| {
            self.code
                .get(pos..pos + 4)
                .map(|b| i32::from_le_bytes(b.try_into().expect("4 bytes")))
        };
        for &kind in layout {
            let kind = if opcode == JUMP {
                match long(pos) {
                    Some(id) if is_target(id as u32) => Target,
                    _ => R,
                }
            } else {
                kind
            };
            let (value, size) = match kind {
                R => (self.code.get(pos).map(|&b| i64::from(b)), 1),
                Byte => (self.code.get(pos).map(|&b| i64::from(b)), 1),
                Long => (long(pos).map(i64::from), 4),
                Target => (long(pos).map(|v| i64::from(v as u32)), 4),
            };
            let Some(value) = value else {
                return fail(pos, "operand runs past the end");
            };
            operands.push((kind, value));
            pos += size;
        }
        Ok(Instruction {
            address,
            opcode,
            operands,
            length: (pos - at) as u32,
        })
    }

    /// Decodes the whole program from its first instruction to its end.
    pub fn disassemble(&self, is_target: &dyn Fn(u32) -> bool) -> Result<Vec<Instruction>> {
        let mut out = Vec::new();
        let mut address = HEADER as u32;
        while (address as usize) < self.code.len() {
            let instruction = self.decode(address, is_target)?;
            address += instruction.length;
            out.push(instruction);
        }
        Ok(out)
    }
}
