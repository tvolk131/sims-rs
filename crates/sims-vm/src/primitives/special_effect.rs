//! Special Effect (opcode 35, 0x44aaa6, from the general table at
//! 0x45246a; a person's dispatcher, 0x45cbb3, sends it there too): show an
//! effect over an object, such as the floating text of money earned.
//!
//! Operands: word 0 the index of the effect's duration, byte 4 flags,
//! byte 5 an entry of the tree owner's STR# 0x131 to show (0 for none),
//! bytes 2 and 3 the effect's kind and size.
//!
//! The primitive is a small machine on the frame's primitive state:
//!
//! - State 0: global 11 becomes 1 (0x46d9c4 on the lot's globals), the
//!   state becomes 1 and the primitive yields.
//! - State 1: the state becomes 2 first. The stack object must exist
//!   (0x40743b, native error 0x17). The duration is read (0x453141, from
//!   scope 25 with flag 0x20 and from scope 7 without). Then the effect
//!   is shown only:
//!   - if the game's options show effects (options +4, 0x4cfe18) or flag 8
//!     is set; and then
//!   - if the lot is residential (0x40745f: its zoning is 1, and lot 0
//!     always is) or flag 8 is set, or else if I am a person whose
//!     family (person word 61) is the lot's (global 9), or, when the lot
//!     has no family, whose word 77 is not 0.
//!
//!   A shown effect yields; one not shown takes the true branch at once.
//! - Any other state: the true branch.
//!
//! The options' flag is the Options panel's live picture-in-picture
//! check box (options +4, setter 0x4e62fa). The options' constructor
//! (0x4e5f63) writes 0, but in the frozen image of the running game the
//! options (0x6f2628) hold 1 at +4, and a saved options file older than
//! version 3 turns it on (0x4e6814). The Goth day recording agrees: at
//! tick 2747 objects 12 and 334 run Special Effect (flags 0x43) on the
//! residential Goth lot, and state 1 yields once more before their next
//! sleep, which only a shown effect does. It is the player's choice, so
//! it is an input ([`crate::Interpreter::live_pip`]): on unless a booted
//! lot outside co-op is told otherwise. Turning it off changes how long a
//! script waits here, so a co-op lot keeps it on for every player. See
//! docs/decisions/20261115-snap-offset-order.md and
//! docs/decisions/20261201-special-effect-pip-autocenter-snapshot.md.
//!
//! When the effect is shown and flag 0x40 is clear, the primitive broadcasts
//! message 0x10c to the game's listeners (0x44abda to 0x44abee, 0x40760d).
//! Of the eight listeners registered on that list (0x407577), only the
//! control panel's handler (0x4f65bf → 0x4f684c) handles 0x10c: it reads
//! normal speed (760, 0x4425a2), compares it with the lot's speed
//! (global 16, 0x46d78b), and when they differ calls the speed setter
//! (0x46d697, [`sims_sim::World::set_speed`]), which writes global 16 and,
//! while non-negative, global 18, then marks the panel dirty (0x4ceceb,
//! 0x4ce41b, presentation). Thus a shown effect without flag 0x40 drops the
//! lot from idle/fast/ultra speed back to normal speed (for instance at
//! tick 39610 of the Goth day when the raccoon runs Special Effect with
//! flag 0x40 clear while everyone sleeps at speed 1000).
//!
//! What else showing does is presentation: the primitive formats the
//! caption, entry byte 5 of the tree's STR# 0x131 (0x44abf5 to 0x44ac86,
//! through 0x44bf1a), and hands the effect to the lot view (0x44ac86 to
//! 0x44acd3, 0x4a6950 → 0x4d3816), which centres on the target, takes a
//! snapshot, or shows or takes down its picture-in-picture window. That
//! is noted as a [`UiEffectEvent::SpecialEffect`] for the game to draw,
//! without changing the world.
//!
//! Ported from the original's code (above). The old prototype's port
//! (legacy-final:crates/sims-vm/src/effect.rs) agrees on the states and gates.

use crate::fault::Trap;
use crate::interpreter::{Flow, Machine, word};
use crate::primitives::ui_effect::{SpecialEffect, UiEffectEvent};
use sims_sim::speed::NORMAL;

/// Global 9: the family of the lot.
const FAMILY: usize = 9;
/// Global 10: the lot's number.
const LOT: usize = 10;
/// Global 11, which state 0 sets (0x46d9c4 with 0xb and 1). The idle
/// loop clears it before the next update and ends its frame there
/// (0x46da98, `crate::boot`).
const EFFECT: usize = 11;
/// Operand flag bit 0x40: when set, suppresses broadcasting message 0x10c
/// (0x44abe1 to 0x44abee).
const KEEP_SPEED: u8 = 0x40;
/// Person data words.
mod person {
    pub const FAMILY: usize = 61;
    pub const DATE: usize = 77;
}
/// The caption's string table (0x44ac2c).
const CAPTIONS: u16 = 0x131;

impl Machine<'_, '_> {
    pub(crate) fn special_effect(&mut self, operands: &[u8; 8]) -> Result<Flow, Trap> {
        match self.frame()?.primitive_state {
            0 => {
                *self
                    .world
                    .globals
                    .get_mut(EFFECT)
                    .ok_or_else(|| Trap::invalid("the lot has no globals".into()))? = 1;
                self.frame_mut()?.primitive_state = 1;
                Ok(Flow::Yield)
            }
            1 => {
                self.frame_mut()?.primitive_state = 2;
                let target = self.frame()?.stack_object;
                if !u16::try_from(target).is_ok_and(|id| self.world.objects.contains_key(&id)) {
                    return Err(Trap::native(0x17, "Special Effect has no stack object"));
                }
                let flags = operands[4];
                let scope = if flags & 0x20 != 0 { 25 } else { 7 };
                let duration = self.read(scope, word(operands, 0))?;
                if self.shows_effect(flags)? {
                    // 0x44abda to 0x44abee → 0x4f684c to 0x4f6873: message
                    // 0x10c resets speed to normal unless flag 0x40 is set.
                    if flags & KEEP_SPEED == 0 && self.world.speed() != NORMAL {
                        self.world.set_speed(i32::from(NORMAL));
                    }
                    let effect = SpecialEffect {
                        target: target as u16,
                        show: flags & 1 != 0,
                        centre: flags & 8 != 0,
                        only_unseen: flags & 4 == 0,
                        snapshot: flags & 0x10 != 0,
                        duration_ms: i32::from(duration) * 1000,
                        size: operands[2],
                        style: operands[3],
                        caption: self.caption(operands[5]),
                    };
                    self.emit_ui_effect(UiEffectEvent::SpecialEffect(effect));
                    Ok(Flow::Yield)
                } else {
                    Ok(Flow::Branch(true))
                }
            }
            _ => Ok(Flow::Branch(true)),
        }
    }

    /// Whether Special Effect shows its effect (0x44ab42 to 0x44abcc).
    fn shows_effect(&self, flags: u8) -> Result<bool, Trap> {
        let forced = flags & 8 != 0;
        if !self.live_pip && !forced {
            return Ok(false);
        }
        let global = |index: usize| {
            self.world
                .globals
                .get(index)
                .copied()
                .ok_or_else(|| Trap::invalid("the lot has no globals".into()))
        };
        let lot = global(LOT)?;
        if lot == 0 || self.program.zoning.get(&lot) == Some(&1) || forced {
            return Ok(true);
        }
        let Some(me) = self.me()?.person.as_ref() else {
            return Ok(false);
        };
        let word = |index: usize| {
            me.data
                .get(index)
                .copied()
                .ok_or_else(|| Trap::invalid(format!("no person data word {index}")))
        };
        let family = global(FAMILY)?;
        Ok(word(person::FAMILY)? == family || (family == 0 && word(person::DATE)? != 0))
    }

    /// The caption (0x44abf5 to 0x44ac86): entry `entry` (1-based,
    /// 0x4704fa) of the tree's STR# 0x131 (0x47028b), formatted through
    /// 0x44bf1a when it is not empty. It is presentation: a table the
    /// loader reads by a path that is not ported, or a text whose tokens
    /// are not, gives no caption or the text as it is, and never stops the
    /// script.
    fn caption(&self, entry: u8) -> Option<String> {
        let index = usize::from(entry).checked_sub(1)?;
        let text = self
            .string_table(CAPTIONS, "Special Effect's")
            .ok()
            .flatten()?
            .get(index)
            .filter(|text| !text.is_empty())?
            .clone();
        Some(
            self.format_text(text.clone(), "Special Effect's", false)
                .map_or(text, |formatted| formatted.text),
        )
    }
}
