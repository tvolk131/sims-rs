//! Get Distance To (opcode 11, 0x451f27): the distance from an object to
//! the stack object, into a temp.
//!
//! Operands: the temp that takes the result (word 0, 0 to 7; anything
//! else is native error 2); flags (byte 2); and, with flag bit 0, the
//! scope (byte 3) and index (word 2) that name the object to measure
//! from. Without that bit the object is the one in my object data word
//! 11 (scope 3, index 11), which is my own ID.
//!
//! Either object missing is native error 0x17. The branch is always true.
//!
//! The distance (0x434148), with positions in sixteenths of a tile and
//! levels counted 20 apart:
//!
//! - to an object whose definition has object type 7, 0.0;
//! - otherwise `sqrt((dx² + dy²) / 256 + (20 · dlevel)²)`. The sum of
//!   squares is 32-bit integer arithmetic; the rest is the FPU's, which
//!   runs in single precision here, so every operation rounds to single
//!   precision.
//!
//! The result is truncated toward zero (`__ftol`, 0x636128) and its low
//! word stored.
//!
//! Ported from the original's code (above); the old prototype has no
//! version of it. Verified against the 1.91 disassembly (general table
//! 0x45246a entry 11 -> 0x4523d7 -> 0x451f27): the temp bound check
//! (0x451f3a..0x451f4a, error 2 at 0x451ff7), the operand read
//! (0x453141 with write 0, 0x451f6d), both registry lookups (0x40743b,
//! error 0x17 at 0x451f96 and 0x451fc2), the object type of the stack
//! object's definition (+0x118, +0x12) and the zero at 0x66657c, the
//! level difference times 20 (0x434179..0x43419b), the scale 1/256 at
//! 0x666dbc and the one `fsqrt` (0x4341be), then `__ftol` and the store
//! into the temp (0x451fe1). That every FPU step rounds to single
//! precision is the game's control word, set by 0x4fad5c (called at
//! 0x4f1af7), as the port assumes throughout ([`sims_core::Ext::single`]). No live capture exercises
//! the primitive on its own yet: the comparisons that cover it are whole
//! ticks.

use crate::fault::Trap;
use crate::interpreter::{Machine, word};
use sims_core::{Ext, F32};

/// My object data word 11, which holds my own ID.
const MY_ID: (u8, i16) = (3, 11);

/// The object type whose distance is always zero.
const NO_DISTANCE_TYPE: i16 = 7;

/// Definition word 9: the object type (OBJD byte 0x12).
const OBJECT_TYPE: usize = 9;

/// The float at 0x666dbc, 1/256: turns squared sixteenths into squared
/// tiles.
const SIXTEENTHS_SQUARED: f32 = 0.003_906_25;

impl Machine<'_, '_> {
    pub(crate) fn get_distance_to(&mut self, operands: &[u8; 8]) -> Result<bool, Trap> {
        let temp = usize::try_from(word(operands, 0))
            .ok()
            .filter(|&t| t < 8)
            .ok_or_else(|| Trap::native(2, "invalid Get Distance To temp"))?;
        let (scope, index) = if operands[2] & 1 != 0 {
            (operands[3], word(operands, 4))
        } else {
            MY_ID
        };
        let from = self.read(scope, index)?;
        let object = |id: i16| {
            u16::try_from(id)
                .ok()
                .and_then(|id| self.world.objects.get(&id))
                .ok_or_else(|| Trap::native(0x17, "Get Distance To object is missing"))
        };
        let from = object(from)?;
        let to = object(self.frame()?.stack_object)?;
        let zero = self.definition_words(to.guid)?[OBJECT_TYPE] == NO_DISTANCE_TYPE;
        let distance = distance(from.position, to.position, zero);
        let value = distance.to_i32_truncate() as i16;
        self.me_mut()?.temps[temp] = value;
        Ok(true)
    }
}

/// The distance from one position to another in tiles (0x434148), or 0
/// when `zero` (the second object's type is 7).
pub(crate) fn distance(from: [i32; 3], to: [i32; 3], zero: bool) -> Ext {
    if zero {
        return Ext::ZERO;
    }
    let [ax, ay, alevel] = from;
    let [bx, by, blevel] = to;
    let (dx, dy) = (ax.wrapping_sub(bx), ay.wrapping_sub(by));
    let squares = dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy));
    let rise = Ext::from_i32(blevel.wrapping_sub(alevel).wrapping_mul(20));
    let flat = (Ext::from_i32(squares) * F32::from_f32(SIXTEENTHS_SQUARED).ext()).single();
    (flat + (rise * rise).single()).single().sqrt().single()
}
