//! Animate Sim (opcode 44, 0x58950b): a person plays a clip and the
//! script follows its events.
//!
//! The person's own dispatcher (0x45cbb3) runs this opcode on the person's
//! animator (person +0xadc, virtual function 0x28); for an object that is not
//! a person the general table (0x452248, jump table 0x45246a) has no entry
//! for 44 and raises native error 5 (0x452455).
//!
//! Operands: word 0 the clip's number, byte 4 where its name is listed,
//! byte 5 flags, byte 6 how many numbered events the clip sends (signed),
//! byte 2 a local. Flag bits: 0x01 and 0x10 pick the slot (neither the
//! foreground, 0x01 the base, 0x10 the carry, both the foreground with a
//! pickup); 0x02 plays backward; 0x04 takes the number from the parameter
//! word 0 names; 0x08 lets an interrupt end the clip; 0x20 stores events
//! in the local instead of parameter 0; 0x40 makes the clip follow the
//! animator's speed; 0x80 slows the animator's clock.
//!
//! Returns 2 (the thread yields, to run this again next tick) while the
//! animator walks or turns (state above 3) and while the clip plays with
//! nothing to report. Otherwise, in order:
//!
//! 1. If no clip is playing (animator +0xa0), the clip is looked up
//!    (0x5893b3, which first reads the person's appearance again if the
//!    animator says so: [`sims_sim::animator::Animator::profile_stale`]),
//!    the event queue emptied, the foreground slot cleared (0x586b63: a
//!    finished clip left there is removed at once) and the clip started
//!    there (0x592726) at the animator's clock. The
//!    animator's state becomes 0, Animate Sim's count of events seen 0.
//! 2. An event waiting in the queue (virtual function 0x80) is taken. A
//!    numbered event (below 100) must be the next one expected, counting
//!    down when backward; any other is dropped and the thread yields. The
//!    event is stored and the false branch taken.
//! 3. With no event, a clip that has not finished (0x586d41) yields,
//!    unless it may be interrupted and the person wants to be (0x45d7c0,
//!    [`Machine::wants_interrupt`]).
//! 4. A finished or interrupted clip first sends, one per run, the
//!    numbered events it did not send, each stored with the false branch.
//!    Then the clip is done (0x589c25), with the true branch: nothing
//!    plays, the animator takes the state of the person's posture
//!    (0x592904: 3 standing, 1 or 2 for postures 1 and 2), the base layer
//!    is brought up to date (virtual function 0x58, 0x590430, as the
//!    animator's tick does), and the pickup flag (+0x1a4) and person word
//!    19 are cleared. The finished layer stays in the foreground slot
//!    until the next clip clears it.
//!
//! Clip number 0 stops the foreground clip instead (0x5897aa): the
//! foreground slot is cleared as in step 1, the animator takes the state
//! of the person's posture, the pickup flag and person word 19 are
//! cleared, and the true branch is taken. It does not touch whether a
//! clip plays (+0xa0), nor the base layer.
//!
//! The carry slot (flag bit 0x10 alone) and the base slot (flag bit 0x01
//! alone) play their clips on their own, as `Machine::animate_carry` and
//! `Machine::animate_base` describe.
//!
//! **Missing clips and out-of-range sources (0x58944b, 0x4f6e5b, 0x452bed,
//! 0x592625):** when the source is outside 0..=3, the string table entry is
//! missing/empty, or no animation file defines the clip, `0x5893b3` returns
//! null and `0x592726` fails without starting a layer:
//! - all three slots set `a.slow` and run the person's `"missing animation
//!   tree"` tree synchronously with `stack_object = 0` and the person's temps
//!   as default arguments (`0x452bed` -> `0x4748eb`), if the person's
//!   definition file has one (an empty BHAV or negative kind-4 entry is
//!   declined per `0x474921`/`0x474917`, leaving the mark and running the
//!   pop hook `0x474ae5`);
//! - the carry and base slots keep any existing layer in place (re-applying
//!   repeat/priority and `carry_mode = 6` / `carry_selection = -1` when a
//!   layer is already present) and take the true branch;
//! - the foreground slot clears events and the foreground slot, then starts
//!   stand-in clip `0x25` (`0x592625(0x25)` -> `0x59db2f`, forward). If
//!   stand-in clip `0x25` is also unavailable (where 1.91 dereferences null
//!   at `0x5898e0`), the port fails with `Trap::Unsupported`.
//!
//! **Not ported**, failing loudly: content-integrity errors (missing `.cfp`
//! samples, conflicting clip definitions across files, case-only ambiguity),
//! an absent stand-in clip `0x25` on a missing foreground clip, and the timed
//! events `clip_events.rs` does not port. The original also notes a missing
//! clip or unexpected event in its log when logging is on (`0x6f2a44`,
//! `0x6f2a45`); that is not modeled.

use super::reach::start_foreground;
use crate::animator::clear_base;
use crate::fault::Trap;
use crate::interpreter::{Flow, Machine, word};
use crate::people::read_appearance_if_stale;
use sims_sim::animator::{Animator, Base, LOADED, Layer};

/// Person data words: the posture, and word 19 (person +0x5b2), which
/// the end of a clip clears with the animator's pickup flag.
const POSTURE: usize = 0;
const PICKUP_WORD: usize = 19;

/// The global file's tables of clip names loaded into `[0x6f7698]`
/// (0x59d8a0..0x59d970):
/// - source 1 (0x59defc, +0x2f4): `STR# 128` (0x80, "Animations")
/// - source 2 (0x59deb4, +0x288): `STR# 130` (0x82, "PersonAnimations")
/// - source 3 (0x59dd16, +0x360/+0x3cc): `STR# 156` (0x9c, "MiscAdult")
///   and `STR# 157` (0x9d, "MiscChild", person word 58 at most 17).
const GLOBAL_CLIPS: u16 = 128;
const PERSON_CLIPS: u16 = 130;
const ADULT_CLIPS: u16 = 156;
const CHILD_CLIPS: u16 = 157;

/// Person word 58: the person's age.
const AGE: usize = 58;

/// An object's own tables of clip names (0x59dd6d, through 0x457b60,
/// 0x457ba8, 0x457bcc and 0x457bf0): an adult's, a child's, an adult's
/// with a child, and a child's with an adult.
const OWN_CLIPS: u16 = 129;
const OWN_CHILD_CLIPS: u16 = 130;
const OWN_CLIPS_WITH_CHILD: u16 = 131;
const OWN_CHILD_CLIPS_WITH_ADULT: u16 = 132;

/// The type of a person (definition +0x12).
const PERSON_TYPE: i16 = 2;

/// Named tree run synchronously on the person when `0x592726` cannot start a
/// clip (`0x6d0568`, called through `0x452bed` at `0x58965f`, `0x589763`, and
/// `0x5898b6`).
const MISSING_ANIMATION_TREE: &str = "missing animation tree";

/// Posture/global clip table index (`0x5898bd`: `0x25`, passed to
/// `0x592625` -> `0x59db2f`) played forward as the foreground stand-in when
/// `0x592726` fails to start a foreground clip.
const STAND_IN_CLIP: usize = 0x25;

/// Resolved animation clip metadata for starting a [`Layer`].
struct ClipInfo {
    name: String,
    duration: sims_core::F32,
    frames: u32,
    bound: bool,
    tracks: usize,
}

/// Result of `0x5893b3` clip resolution: either a resolved clip or a native
/// null return (`Missing`) carrying a diagnostic message for the case where
/// stand-in clip `0x25` is also unavailable.
enum ClipLookup {
    Found(ClipInfo),
    Missing(String),
}

impl Machine<'_, '_> {
    pub(crate) fn animate_sim(&mut self, operands: &[u8; 8]) -> Result<Flow, Trap> {
        if self.me()?.person.is_none() {
            return Err(Trap::native(
                5,
                "Animate Sim on an object that is not a person: the general primitive table has \
                 no entry for it",
            ));
        }
        let mut animator = self
            .world
            .animators
            .get(&self.me)
            .cloned()
            .unwrap_or(LOADED);
        let flow = self.animate(&mut animator, operands)?;
        self.world.animators.set(self.me, animator);
        Ok(flow)
    }

    fn animate(&mut self, a: &mut Animator, operands: &[u8; 8]) -> Result<Flow, Trap> {
        let flags = operands[5];
        let reverse = flags & 0x02 != 0;
        let count = i32::from(operands[6] as i8);
        if !(0..=3).contains(&a.state) {
            return self.yield_here();
        }
        let mut id = word(operands, 0);
        if flags & 0x04 != 0 {
            let parameters = &self.frame()?.parameters;
            id = usize::try_from(id)
                .ok()
                .and_then(|i| parameters.get(i).copied())
                .ok_or_else(|| Trap::native(8, "invalid Animate Sim parameter"))?;
        }
        let slot = (flags & 0x01) | if flags & 0x10 != 0 { 2 } else { 0 };
        if slot == 1 {
            return self.animate_base(a, operands, id);
        }
        if slot == 2 {
            return self.animate_carry(a, operands, id);
        }
        if id == 0 {
            // 0x5897aa: the foreground slot is cleared as below (0x586b63),
            // the animator takes the state of the person's posture
            // (0x592904), and the pickup flag and person word 19 are
            // cleared. Whether a clip plays (+0xa0) stays as it is.
            a.clear_foreground();
            self.posture_state(a)?;
            a.pickup = 0;
            self.clear_pickup_word()?;
            return Ok(Flow::Branch(true));
        }
        if !a.playing {
            // 0x5893b3 first reads the person's appearance again if the
            // animator says so.
            read_appearance_if_stale(
                self.catalog,
                self.world,
                self.program,
                self.me,
                &mut a.profile_stale,
            )?;
            let lookup = self.clip(operands, id)?;
            a.events.clear();
            a.clear_foreground();
            a.slow = flags & 0x80 != 0;
            let (clip, play_reverse) = match lookup {
                ClipLookup::Found(clip) => (clip, reverse),
                ClipLookup::Missing(reason) => {
                    // 0x58989e..0x5898cf: run `"missing animation tree"` on the
                    // person (`0x452bed`), then start stand-in clip `0x25`
                    // (`0x592625(0x25)` -> `0x59db2f`) forward.
                    self.run_missing_animation_tree(a)?;
                    let Some(stand_in) = self.stand_in_clip(a)? else {
                        return Err(Trap::unsupported(format!(
                            "{reason}, and stand-in clip 0x25 (0x592625) is not available"
                        )));
                    };
                    (stand_in, false)
                }
            };
            let now = a.clock_at(self.world.ticks as i32);
            let mut layer = Layer::start(
                &clip.name,
                clip.duration,
                clip.frames,
                clip.bound,
                clip.tracks,
                play_reverse,
                now,
            );
            layer.interruptible = i32::from(flags & 0x08 != 0);
            start_foreground(a, layer);
            a.slow = flags & 0x80 != 0;
            a.follow_rate = flags & 0x40 != 0;
            if slot == 3 {
                // The carry slot is cleared (virtual function 0x104,
                // 0x592878): a layer there is removed at once, which marks
                // the skin's layers changed.
                if a.carry.take().is_some() {
                    a.skin_dirty = true;
                }
                a.carry_selection = -1;
                a.pickup = 1;
            }
            a.seen = 0;
            a.state = 0;
            a.selection = -1;
            a.playing = true;
        }
        if !a.events.is_empty() {
            let event = a.events.remove(0);
            if event < 100 {
                let mut expected = if reverse { count - a.seen - 1 } else { a.seen };
                if expected >= count || expected < 0 {
                    expected = -1;
                }
                if event != expected || event < 0 {
                    return self.yield_here();
                }
                a.seen += 1;
            }
            self.store_event(operands, event)?;
            return Ok(Flow::Branch(false));
        }
        let finished = a.foreground.as_ref().is_none_or(Layer::finished);
        if !finished {
            let interruptible = a.foreground.as_ref().is_some_and(|l| l.interruptible != 0);
            if !interruptible || !self.wants_interrupt()? {
                return self.yield_here();
            }
        }
        if a.seen < count {
            let expected = if reverse { count - a.seen - 1 } else { a.seen };
            self.store_event(operands, expected)?;
            a.seen += 1;
            return Ok(Flow::Branch(false));
        }
        // 0x589c25: the clip is done. Nothing plays; the foreground layer
        // stays in its slot.
        a.playing = false;
        self.posture_state(a)?;
        // Virtual function 0x58 (0x590430): the base layer.
        let interpreter = self.interpreter();
        let flags = interpreter.base_flags(self.world, self.me)?;
        interpreter.update_base(self.world, self.me, a, flags)?;
        a.pickup = 0;
        self.clear_pickup_word()?;
        Ok(Flow::Branch(true))
    }

    /// The state of the person's posture (0x592904): 3 standing, 1 or 2
    /// for postures 1 and 2; any other posture leaves the state.
    pub(super) fn posture_state(&self, a: &mut Animator) -> Result<(), Trap> {
        match self.person_word(POSTURE)? {
            0 => a.state = 3,
            1 => a.state = 1,
            2 => a.state = 2,
            _ => {}
        }
        Ok(())
    }

    /// Person word 19 cleared (person +0x5b2), as the end of a clip does.
    fn clear_pickup_word(&mut self) -> Result<(), Trap> {
        let me = self.me;
        let words = &mut self
            .world
            .objects
            .get_mut(&me)
            .and_then(|o| o.person.as_mut())
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?
            .data;
        *words
            .get_mut(PICKUP_WORD)
            .ok_or_else(|| Trap::invalid(format!("person data has no word {PICKUP_WORD}")))? = 0;
        self.world.forget_unknown_word(me, PICKUP_WORD);
        Ok(())
    }

    /// Returns 2: the thread yields. A tree that must finish without
    /// yielding fails as Sleep's does.
    fn yield_here(&self) -> Result<Flow, Trap> {
        if self.synchronous {
            return Err(Trap::native(
                0x44f,
                "a synchronous tree yielded in Animate Sim",
            ));
        }
        Ok(Flow::Yield)
    }

    /// Stores an event in the local operand byte 2 names (flag 0x20) or in
    /// parameter 0. Either one missing is native error 8.
    fn store_event(&mut self, operands: &[u8; 8], event: i32) -> Result<(), Trap> {
        let value = event as i16;
        if operands[5] & 0x20 != 0 {
            let local = usize::from(operands[2]);
            let frame = self.frame_mut()?;
            let slot = frame
                .locals
                .get_mut(local)
                .ok_or_else(|| Trap::native(8, "invalid Animate Sim local"))?;
            *slot = value;
            self.wrote_local(local);
        } else {
            let frame = self.frame_mut()?;
            let slot = frame
                .parameters
                .first_mut()
                .ok_or_else(|| Trap::native(8, "Animate Sim has no parameter to store in"))?;
            *slot = value;
        }
        Ok(())
    }

    /// The clip a number names (0x5893b3): its name, its duration, the
    /// frame count of its first motion, whether a motion binds to a bone,
    /// and how many motions have timed events.
    ///
    /// Byte 4 says where the name is listed. The number counts from 1 into
    /// a string table:
    ///
    /// - 3, the global animation tables (0x59dd16): table 156, or 157 for
    ///   a person of age 17 or less (word 58).
    /// - 0, an object's own tables (0x59dd6d). The object is the stack
    ///   object when the number comes from a parameter (flag 0x04), else
    ///   the object the person used last (the last entry of person
    ///   +0xb00, 0x5894e2), or the person itself when it uses none; none
    ///   at all is native error 0x17. The table is 129, or 130 for a
    ///   person of age 17 or less. For a clip in the foreground slot
    ///   without a pickup, when the object is the target of the person's
    ///   running action (person +0xa50) and that action's icon (+0xa54) is
    ///   a person (type 2), the icon person's age picks instead: 131 for
    ///   an adult with a child, 132 for a child with an adult.
    ///
    /// - 1, the global animations table (0x59defc, `Global.iff` STR# 128).
    /// - 2, the legacy global person animations table (0x59deb4, `Global.iff`
    ///   STR# 130).
    ///
    /// Whether the layer binds anything (its bindings, layer +8 to +0xc,
    /// counted at 0x597c66) is decided when it
    /// starts (1.91, 0x597b41..0x597bb4): a motion binds when its bone
    /// number (motion +0xc) is below the length of the skin's bone vector
    /// (skin +0x70 to +0x74) and the entry there is not null, that is,
    /// when the person's skeleton has a bone of the motion's name; the
    /// layer binds if any does ([`crate::people::clip_binds`]). A clip
    /// none of whose motions names a bone of the skeleton binds nothing,
    /// and its layer never advances.
    ///
    /// Sources outside `0..=3`, missing/empty string entries, or undefined
    /// animation clips resolve to `ClipLookup::Missing` and follow the native
    /// missing-animation fallback (`0x452bed` / `0x4f6e5b`, stand-in clip
    /// `0x25` for foreground, existing-layer preservation for carry/base).
    /// Animate Sim on the carry slot (flag 0x10 alone, 0x589683). It never
    /// yields and always takes the true branch; the script's events are
    /// not followed.
    ///
    /// Clip number 0 clears the carry slot (virtual function 0x104,
    /// 0x592878: a layer there is removed at once, which marks the skin's
    /// layers changed) and sets the carry mode (+0x1a8) to 0. Any other
    /// clip is looked up as for the foreground (0x5893b3), the animator's
    /// clock slowed or not by flag 0x80 (+0xa8), and the clip started in
    /// the carry slot (0x592726), backward with flag 0x02: the slot is
    /// cleared, the layer made at the animator's clock and put in the
    /// skin's list ([`sims_sim::animator::Animator::carry_first`]). Then
    /// the carry mode becomes 6, which keeps the animator's tick from
    /// choosing a carry clip of its own (0x5903a3), and the layer repeats
    /// at priority 10 (0x59867f, which marks the skin's layers changed).
    /// Either way the carry selection (+0x1ac) becomes -1.
    ///
    /// When the clip is not found (`0x592726` returns 0 without clearing any
    /// existing carry layer), `0x589763` invokes `"missing animation tree"`
    /// (`0x452bed`) and `0x589768..0x589793` updates the carry mode, layer
    /// repeat/priority, and selection only if a carry layer is still present.
    fn animate_carry(
        &mut self,
        a: &mut Animator,
        operands: &[u8; 8],
        id: i16,
    ) -> Result<Flow, Trap> {
        let flags = operands[5];
        if id == 0 {
            if a.carry.take().is_some() {
                a.skin_dirty = true;
            }
            a.carry_mode = 0;
            a.carry_selection = -1;
            return Ok(Flow::Branch(true));
        }
        read_appearance_if_stale(
            self.catalog,
            self.world,
            self.program,
            self.me,
            &mut a.profile_stale,
        )?;
        let lookup = self.clip(operands, id)?;
        a.slow = flags & 0x80 != 0;
        match lookup {
            ClipLookup::Found(clip) => {
                if a.carry.take().is_some() {
                    a.skin_dirty = true;
                }
                let now = a.clock_at(self.world.ticks as i32);
                let mut layer = Layer::start(
                    &clip.name,
                    clip.duration,
                    clip.frames,
                    clip.bound,
                    clip.tracks,
                    flags & 0x02 != 0,
                    now,
                );
                // Made at priority 1, the layer goes in before the first layer
                // whose priority is above that (0x599128).
                a.carry_first = a.foreground.as_ref().is_some_and(|l| l.priority > 1);
                layer.mode = 1;
                layer.priority = 10;
                a.skin_dirty = true;
                a.carry = Some(layer);
                a.carry_mode = 6;
                a.carry_selection = -1;
            }
            ClipLookup::Missing(_) => {
                // 0x5896e1..0x589793: `0x592726` returns 0 without clearing any
                // existing carry layer; `0x452bed` runs `"missing animation tree"`;
                // if a carry layer is still present, carry_mode/mode/priority/
                // carry_selection are still updated, otherwise branch true at once.
                self.run_missing_animation_tree(a)?;
                if let Some(layer) = a.carry.as_mut() {
                    a.carry_mode = 6;
                    layer.mode = 1;
                    layer.priority = 10;
                    a.skin_dirty = true;
                    a.carry_selection = -1;
                }
            }
        }
        Ok(Flow::Branch(true))
    }

    /// Animate Sim on the base slot (flag 0x01 alone, 0x58957e), the
    /// carry slot's twin. It never yields and always takes the true branch
    /// (0x589c4e); the script's events are not followed.
    ///
    /// Clip number 0 clears the base slot (virtual function 0x104,
    /// 0x592878: the base slot's layer is removed at once, even where
    /// other slots would fade, 0x592890; a removal marks the skin's layers
    /// changed). Nothing else changes: the posture the base layer was
    /// started for (+0x198) stays, so the animator's next base update
    /// (0x590430) starts the posture's clip again.
    ///
    /// Any other clip is looked up as for the foreground (virtual function
    /// 0x12c, 0x5893b3), the animator's clock slowed or not by flag 0x80
    /// (+0xa8), and the clip started in the base slot (virtual function
    /// 0x100, 0x592726), backward with flag 0x02: the slot is cleared and
    /// the layer made at the animator's clock and put in the skin's list.
    /// Then the layer repeats (+0x40 = 1) at priority -10 (0x59867f, which
    /// marks the skin's layers changed), as the posture's clip does. The
    /// carry mode and selection stay as they are, and so do the posture
    /// noted (+0x198) and whether a clip plays (+0xa0). How the animator's
    /// base update treats the layer afterwards is told at [`Base`].
    ///
    /// When the clip is not found (`0x592726` returns 0 without clearing any
    /// existing base layer), `0x58965f` invokes `"missing animation tree"`
    /// (`0x452bed`) and `0x589664..0x58967e` re-applies repeat mode and
    /// priority -10 if a base layer is still present. The layer is kept in
    /// [`sims_sim::World::base_layers`] and updated with the skin's others
    /// in the animator's tick, timed events included.
    fn animate_base(
        &mut self,
        a: &mut Animator,
        operands: &[u8; 8],
        id: i16,
    ) -> Result<Flow, Trap> {
        let flags = operands[5];
        if id == 0 {
            clear_base(self.world, self.me, a);
            return Ok(Flow::Branch(true));
        }
        read_appearance_if_stale(
            self.catalog,
            self.world,
            self.program,
            self.me,
            &mut a.profile_stale,
        )?;
        let lookup = self.clip(operands, id)?;
        a.slow = flags & 0x80 != 0;
        match lookup {
            ClipLookup::Found(clip) => {
                let reverse = flags & 0x02 != 0;
                let start = a.clock_at(self.world.ticks as i32);
                self.interpreter()
                    .start_base(self.world, self.me, a, &clip.name, reverse, start)?;
                a.base = Base::Script {
                    clip: clip.name,
                    reverse,
                    start,
                };
            }
            ClipLookup::Missing(_) => {
                // 0x5895db..0x58967e: `0x592726` returns 0 without clearing any
                // existing base layer; `0x452bed` runs `"missing animation tree"`;
                // if a base layer is still present, its repeat mode and -10
                // priority are re-applied and the skin marked dirty.
                self.run_missing_animation_tree(a)?;
                if let Some(layer) = self.world.base_layers.get_mut(&self.me) {
                    layer.mode = 1;
                    layer.priority = -10;
                    a.skin_dirty = true;
                } else if a.base.is_filled() {
                    a.skin_dirty = true;
                }
            }
        }
        Ok(Flow::Branch(true))
    }

    /// Runs the person's `"missing animation tree"` named tree synchronously
    /// with `stack_object = 0` and the person's temps as default arguments
    /// (`0x452bed` -> `0x4749b5` -> `0x47484a`, where a null argument pointer
    /// substitutes the thread's default argument buffer at `0x4748eb..0x4748f5`,
    /// initialized to the object's temps at `0x431ac7..0x431ad5`), syncing `a`
    /// with `world.animators` around the synchronous call.
    ///
    /// Declines when the named tree has no behavior, has no instructions
    /// (`0x474921`), or is an indexed (kind-4) tree with a negative entry in
    /// `temps[0]` (`0x474917`), matching `0x47484a` returning 0 so Animate
    /// Sim continues to its fallback; the declined run still leaves its
    /// mark and runs the pop hook ([`Machine::refuse_sync_run`]).
    fn run_missing_animation_tree(&mut self, a: &mut Animator) -> Result<(), Trap> {
        let me = self.me;
        let guid = self.me()?.guid;
        let owner = self.definition(guid)?.resource;
        let Some(tree) = self
            .program
            .named_tree(owner, MISSING_ANIMATION_TREE)
            .map_err(Trap::unsupported)?
        else {
            return Ok(());
        };
        let temps = self.me()?.temps.clone();
        let pushable = match self.program.tree(owner, tree) {
            crate::program::Tree::Behavior(_, behavior) => {
                crate::interpreter::can_push_behavior(behavior, &temps)
            }
            _ => false,
        };
        if !pushable {
            // 0x4749b5 wrote its mark before 0x47484a refused the tree; it
            // pops the mark and runs the pop hook (0x474ae5).
            self.refuse_sync_run()?;
            return Ok(());
        }
        self.world.animators.set(me, a.clone());
        // `0x452bed` calls `0x4749b5`, which clears `0x6c4d6c` at `0x474a37`
        // for every synchronous invocation (so `Add/Change Action String`
        // skips the active-action name write at `0x44cccb..0x44ccd1` and
        // branches true at `0x44cd1a` — represented by `checking = true`).
        self.interpreter()
            .call_as(
                self.world,
                me,
                me,
                tree,
                0,
                &temps,
                temps.len(),
                crate::TURN_BUDGET,
                true,
            )
            .map_err(|fault: crate::fault::Fault| {
                fault.unsupported_in(format!(
                    "Animate Sim: the {MISSING_ANIMATION_TREE:?} tree {tree:#06x} of person {me}"
                ))
            })?;
        *a = self.world.animators.get(&me).cloned().unwrap_or(LOADED);
        Ok(())
    }

    /// Looks up stand-in clip `0x25` (`0x592625(0x25)` -> `0x59db2f`) for the
    /// foreground missing-clip fallback (`0x5898bb..0x5898cf`).
    fn stand_in_clip(&mut self, a: &mut Animator) -> Result<Option<ClipInfo>, Trap> {
        read_appearance_if_stale(
            self.catalog,
            self.world,
            self.program,
            self.me,
            &mut a.profile_stale,
        )?;
        let Some(name) = self
            .interpreter()
            .posture_clip(self.world, self.me, STAND_IN_CLIP)?
        else {
            return Ok(None);
        };
        self.lookup_animation(&name)
    }

    /// Looks up `name` in `self.program.animations`: returns `Ok(Some(_))` on
    /// match, `Ok(None)` when no animation file defines `name` (`0x59dc32`
    /// returning null), and `Err(Trap::Unsupported)` on content-integrity
    /// errors (missing `.cfp` samples, conflicting clip definitions, or
    /// case-only ambiguity).
    fn lookup_animation(&self, name: &str) -> Result<Option<ClipInfo>, Trap> {
        match self.program.animations.clip(name) {
            Ok(clip) => Ok(Some(ClipInfo {
                name: name.to_owned(),
                duration: sims_core::F32::from_bits(clip.duration),
                frames: clip.frames,
                bound: crate::people::clip_binds(&self.program.people, self.world, self.me, clip)?,
                tracks: clip.tracks.len(),
            })),
            Err(sims_content::Error::Unsupported(message))
                if message.starts_with("no animation file defines the clip ")
                    && !message.contains("differ from it only in case") =>
            {
                Ok(None)
            }
            Err(e) => Err(Trap::unsupported(format!("Animate Sim: {e}"))),
        }
    }

    fn clip(&self, operands: &[u8; 8], id: i16) -> Result<ClipLookup, Trap> {
        let source = operands[4] as i8;
        let child = |object: u16| -> Result<bool, Trap> {
            let age = self
                .world
                .objects
                .get(&object)
                .and_then(|o| o.person.as_ref())
                .and_then(|p| p.data.get(AGE).copied())
                .unwrap_or(0);
            Ok(age <= 17)
        };
        let me_child = child(self.me)?;
        let (resource, table) = match source {
            1 => (self.program.global, GLOBAL_CLIPS),
            2 => (self.program.global, PERSON_CLIPS),
            3 => (
                self.program.global,
                if me_child { CHILD_CLIPS } else { ADULT_CLIPS },
            ),
            0 => {
                let object = self.own_clip_object(operands)?;
                let mut other_child = me_child;
                let foreground = operands[5] & 0x11 == 0;
                let active = self.me()?.person.as_ref().map(|p| &p.active);
                if foreground
                    && let Some(action) = active
                    && action.target != 0
                    && i32::from(action.target) == i32::from(object)
                    && action.icon != 0
                    && let Ok(icon) = u16::try_from(action.icon)
                    && self.interpreter().kind(self.world, icon)? == PERSON_TYPE
                    && self
                        .world
                        .objects
                        .get(&icon)
                        .is_some_and(|o| o.person.is_some())
                {
                    other_child = child(icon)?;
                }
                let table = match (me_child, other_child) {
                    (false, false) => OWN_CLIPS,
                    (true, true) => OWN_CHILD_CLIPS,
                    (false, true) => OWN_CLIPS_WITH_CHILD,
                    (true, false) => OWN_CHILD_CLIPS_WITH_ADULT,
                };
                let guid = self
                    .world
                    .objects
                    .get(&object)
                    .ok_or_else(|| {
                        Trap::native(0x17, "Animate Sim has no object to name its clip")
                    })?
                    .guid;
                (self.definition(guid)?.resource, table)
            }
            _ => {
                return Ok(ClipLookup::Missing(format!(
                    "Animate Sim naming its clip from source {source} (0x58944b)"
                )));
            }
        };
        let Some(name) = usize::try_from(id)
            .ok()
            .and_then(|i| {
                self.program
                    .libraries
                    .get(&resource)
                    .and_then(|g| g.strings.get(&table))
                    .and_then(|s| s.get(i))
            })
            .filter(|name| !name.is_empty())
        else {
            return Ok(ClipLookup::Missing(format!(
                "clip {id} is not listed in string table {table} of its source {source}"
            )));
        };
        match self.lookup_animation(name)? {
            Some(clip) => Ok(ClipLookup::Found(clip)),
            None => Ok(ClipLookup::Missing(format!(
                "no animation file defines the clip {name:?}"
            ))),
        }
    }

    /// The object whose own tables name a clip (0x5893e7 to 0x589448):
    /// the stack object when the number comes from a parameter (flag
    /// 0x04), else the target of the person's last object use (0x5894e2),
    /// or the person itself when it uses none.
    fn own_clip_object(&self, operands: &[u8; 8]) -> Result<u16, Trap> {
        if operands[5] & 0x04 != 0 {
            let object = self.frame()?.stack_object;
            return u16::try_from(object)
                .ok()
                .filter(|id| self.world.objects.contains_key(id))
                .ok_or_else(|| Trap::native(0x17, "Animate Sim has no object to name its clip"));
        }
        let person = self
            .me()?
            .person
            .as_ref()
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?;
        Ok(match person.object_uses.last() {
            Some(last) => u16::try_from(last.target)
                .map_err(|_| Trap::invalid(format!("an object use of object {}", last.target)))?,
            None => self.me,
        })
    }
}
