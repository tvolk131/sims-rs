//! UI Effect (opcode 34, 0x44acff): highlight a control in the interface
//! (used by the Tutorial and Help System).
//!
//! Operands: the mode (byte 0, unsigned), the variable scope (byte 1,
//! unsigned) and index (word 2, signed) holding the control or neighbor
//! ID, and flags (byte 4, bit 0: enable highlight). Bytes 5 to 7 are
//! unread.
//!
//! - **Mode 0** (`0x44ad3f`): reads the variable (`0x453141`), highlights
//!   the matching `cTSWinBtn` (`0x476468` → `0x5de13f`, presentation
//!   only), and **falls through into mode 1** (`0x44ad61` — no `break`
//!   in the original `switch`), reading the variable a second time and
//!   running `0x47689c`.
//! - **Mode 1** (`0x44ad61`): reads the variable (`0x453141`) and runs
//!   `0x47689c`: looks up the 1-based neighbor record (`0x4256f4`), finds
//!   its raw GUID (`0x5ed65e`, record +4) in the interface portrait table
//!   (`0x4e9753`), calls `0x4e92a8` unconditionally (even when flag bit 0
//!   is clear), and highlights the matching portrait button (`0x47692b` →
//!   `0x5de13f`, presentation only).
//! - **Mode 2** (`0x44ad1f`): reads the variable (`0x453141`) and runs
//!   `0x476984`: looks up the neighbor (`0x4256f4`) and its index in the
//!   portrait table (`0x4e9753`, read-only — does **not** call
//!   `0x4e92a8`), and highlights `cWinRelationship` (`0x4769ca` →
//!   `0x5de13f`, presentation only).
//! - **Modes 3 and above** (`0x44ad1d`): skip the variable read and do
//!   nothing.
//!
//! **Global 34 (`0x45412b`).** Unlike primitives that bind a destination
//! pointer at `object + 0x128` before calling `0x453141`, `0x44acff`
//! leaves `object + 0x128` untouched (zeroed by the constructor at
//! `0x431a77`). For scope 6, index 34, `0x45412b` jumps directly to
//! `0x4541d5` even with read intent (`write == 0`), dereferencing
//! `[object + 0x128]` without a null check. Modes 0 to 2 therefore fail
//! loudly on scope 6, index 34.
//!
//! **Portrait table & `0x4e92a8`.** At startup `0x4e8b3d` walks every
//! registered object definition in the catalog and appends each person
//! definition (`object_type == 2`) to `0x6f2698` with its rebuild/dirty
//! flag clear (`0x4e88fa`). Runtime-made characters (`Make New Character`,
//! `0x4262d8`) broadcast `0xe0` (`0x43c5fc` → `0x4f6727` → `0x4e8a44` →
//! `0x4e8add`), appending their person GUID to `0x6f2698` as well.
//! `0x4e92a8` then follows:
//!
//! 1. If the slot's dirty flag (`[entry + 0x18]`, set by `0x4e895e` /
//!    `0x4eb0eb`) is set (`0x4e92e5`), call `0x4e8c5d(index, 1, 0)` first
//!    (`0x4e92f2`, save flag `0`: does not write `BMP_` 2002).
//! 2. If the slot now holds a bitmap (`World::portraits`, `0x4e931c`),
//!    done.
//! 3. Otherwise try loading neutral-language `BMP_` 2002 (`0x7d2`, high
//!    byte of flags `0`, `0x41bab1` / `0x41bad8`) from the winning
//!    definition's file (`0x4e9338` → `0x4e9260` → `0x4dece6`,
//!    [`crate::program::Library::has_portrait_2002`] or
//!    [`sims_sim::World::generated_portrait_2002`]). When present, cache
//!    it (`0x4e899e`, clearing the dirty flag) without creating a Sim.
//! 4. Otherwise call `0x4e8c5d(index, 1, 1)` (`0x4e938c`, save flag `1`:
//!    on success for a writable file, `0x4e8d2e` → `0x4e9000` → `0x4e8feb`
//!    writes and flushes `BMP_` 2002).
//!
//! Inside `0x4e8c5d`, an on-lot person of the GUID (`0x4e9608`) is drawn
//! directly without creating a Sim. Otherwise `0x4e8cc6` checks whether
//! the winning definition's resource file is writable (`0x4067b3` →
//! `0x4174dc`) and skips `0x4e9652` when read-only (e.g. a `.far` archive
//! member). For a writable file, `0x4e9652` resolves the catalog's
//! current definition (`0x43ac10`), calls the object factory (`0x440b2d`),
//! checks `dynamic_cast<cXPerson*>` (`0x4e96b7`), searches for a tile
//! (`0x4347f0`), and removes the temporary person on failure (`0x4e9706`)
//! or after drawing (`0x4e8fdb`). Refused factory creation (`0x4e969d`),
//! non-person dynamic_cast failure (`0x4e96c3`), and no-tile removal
//! (`0x4e9706`) leave the portrait uncached and keep all simulation side
//! effects while `0x44ad83` still takes the true branch.
//!
//! Every mode that completes takes the true branch (`0x44ad83`).

use crate::fault::Trap;
use crate::interpreter::{Machine, word};
use sims_sim::PortraitFile;
use std::cell::RefCell;

/// The icon shown inside an object's headline (`0x44b724` -> `0x4380f3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadlineIcon {
    /// A sprite ID in `GameData/Sprites.iff` (`[0x6f0c08]`, `0x46dfb5`).
    Sprite(u16),
    /// A catalog picture for an object or neighbor GUID (kind 7, `0x44b811`, `0x46dfe9`).
    Picture(u32),
}

/// A HUD highlight change requested by UI Effect (opcode 34, `0x44acff`),
/// or another request from the simulation to the interface
/// ([`UiEffectEvent::Overhead`], [`UiEffectEvent::Headline`]).
///
/// Like [`crate::SoundEvent`], highlight requests are recorded in a sink
/// ([`crate::Interpreter::ui_effects`], returned in [`crate::Update::ui_effects`])
/// without mutating [`sims_sim::World`] or changing its hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiEffectEvent {
    /// Mode 0 (`0x44ad3f` → `0x476468` → `0x476485`): toggle highlight on the
    /// `cTSWinBtn` whose control ID (`[ecx + 0x30]`) equals `i32::from(id)`.
    /// Mode 0 then falls through into mode 1 (`0x44ad61`).
    Button { id: i16, highlight: bool },
    /// Mode 1 (`0x44ad61` → `0x47689c` → `0x47690d`): toggle highlight on the
    /// portrait button matching `guid`, emitted only when `0x4e92a8` succeeds
    /// (`0x4768e8`).
    Portrait { guid: u32, highlight: bool },
    /// Mode 2 (`0x44ad1f` → `0x476984` → `0x4769c3`): toggle highlight on
    /// `cWinRelationship` for neighbor `guid`, emitted whenever the neighbor
    /// record exists (`0x476997`).
    Relationship { guid: u32, highlight: bool },
    /// Not from UI Effect: a person's tick found person word 1 nonzero
    /// (`0x45ce61`) and handed it to the interface (`0x4a69aa`) before
    /// clearing it. Below -20000 the interface shows -20000 less the
    /// value as a number; from -10000 up it shows the value as money
    /// (the sound kind between fails in the tick instead). The game draws
    /// it over the person ([`Overhead`](UiEffectEvent::Overhead)'s
    /// reader in `sims-game`).
    Overhead { person: u16, value: i16 },
    /// Not from UI Effect: Set Balloon/Headline (opcode 41, `0x44b724`) set
    /// an object's first headline (`object +0x148`). Drawn over the object or
    /// person (`0x4380f3`, `0x45a07b`) while `world.headlines` holds it.
    Headline {
        target: u16,
        /// Backdrop sprite ID in `GameData/Sprites.iff` (`0x416bc5`: 100..=102, or 0 for none).
        backdrop: u16,
        /// Icon sprite or catalog picture.
        icon: HeadlineIcon,
        /// Overlay sprite ID in `GameData/Sprites.iff` (`103` when option bit 9 is set, else 0).
        overlay: u16,
        /// Option bit 8 (`+0x38`): draw over a person even when unselected (`0x45a092`).
        always_visible: bool,
        /// Total animation frames (`+0x1c`, at least 1).
        frames: u16,
        /// Initial animation frame (`+0x20`).
        frame: u16,
        /// Frame step direction (`+0x24`: `+1` or `-1`).
        step: i8,
    },
    /// Not from UI Effect: an object's tick kept its first headline active and
    /// stepped its 12-tick animation counter (`0x46e004`).
    HeadlineStep { target: u16 },
    /// Not from UI Effect: Special Effect (opcode 35, `0x44aaa6`) showed
    /// its effect and handed it to the lot view (`0x44acd3` → `0x4a6950`
    /// → `0x4d3816`). See [`SpecialEffect`].
    SpecialEffect(SpecialEffect),
    /// Not from UI Effect: an object or person was deleted (0x440eeb),
    /// which signals 0x87 with its ID (0x441009) before anything else
    /// goes. The interface's handler (0x4f665a) hands it to the current
    /// tool, whose pie menu closes if it lists the object (0x48e19f), and
    /// to the house view, whose picture-in-picture window closes if it
    /// shows it (0x4d2db4 -> 0x525390). Noted for every object, the tiles
    /// of a group and the objects a deleted object holds included.
    Removed { object: u16 },
    /// Not from UI Effect: Generic Sims Call 3 (`0x44fb41` → `0x4fc3ca`)
    /// dismissed the interface's full-screen travel splash dialog
    /// (`cWinPictureSplashDialog`, `0x66d074`) once an arriving family was
    /// placed on the destination lot. Pure presentation; does not mutate
    /// `World` or simulation hashes.
    DismissTravelSplash,
}

/// What a shown Special Effect hands the lot view (`0x44ac86..0x44acd3`,
/// the ten arguments of `0x4a6950` → `0x4d3816`). The view centres on
/// the target, takes a snapshot, or shows or takes down its
/// picture-in-picture window, all presentation (`sims-game`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecialEffect {
    /// The stack object (`0x40743b`), which the primitive checked exists.
    pub target: u16,
    /// Operand flag 1 (`0x44acb4`): show the picture-in-picture window
    /// (`0x525132`) rather than take it down (`0x525390`).
    pub show: bool,
    /// Operand flag 8 (`0x44aca1..0x44aca6`): the effect wants the view
    /// centred on the target (`0x4d3848`); it also shows the effect
    /// whatever the options say (`0x44ab52`).
    pub centre: bool,
    /// Operand flag 4 clear (`0x44acaa..0x44acae`): the window shows only
    /// while the target is out of the view (`0x5251dd`).
    pub only_unseen: bool,
    /// Operand flag 0x10 (`0x44ac98..0x44ac9d`): the effect asks for a
    /// snapshot (`0x4d3823`).
    pub snapshot: bool,
    /// How long the window stays, in milliseconds: the duration read
    /// (`0x453141`) as a signed word times 1000 (`0x44acc1..0x44acc5`).
    pub duration_ms: i32,
    /// Operand byte 2 (`0x44acb7`): the window's size, 0, 1, or 2 and up
    /// (`0x525234`).
    pub size: u8,
    /// Operand byte 3 (`0x44acbc`), which the window keeps (`+0xe0`,
    /// `0x52519a`).
    pub style: u8,
    /// The caption: entry operand byte 5 (1-based, `0x4704fa`) of the
    /// tree's `STR#` 0x131 (`0x47028b`), formatted (`0x44bf1a`); None for
    /// byte 5 = 0 or an empty or missing entry.
    pub caption: Option<String>,
}

/// Scope 6: global words.
const GLOBAL_SCOPE: u8 = 6;

/// Global 34 (`0x22`), whose read path at `0x45412b` unconditionally writes
/// through `[object + 0x128]` at `0x4541d5`.
const GLOBAL_34: i16 = 34;

/// Object definition word 9: the object type (2 for a person).
const TYPE: usize = 9;
const PERSON_TYPE: i16 = 2;

/// Extracts the lowercased suit name from a `STR# 200` outfit row
/// (`"suit,..."`), returning `None` only for empty suit names (`0x583569`).
fn extract_suit_name(raw: &str) -> Option<String> {
    let (suit, _) = crate::outfits::parse_row_descriptor(raw, false);
    (!suit.is_empty()).then_some(suit)
}

/// Fallback GUID-level `"HEAD"` binding status for synthetic fixtures that
/// populate `People::portrait_head` or `World::made_portrait_head` without
/// `Profile::{body, head}`.
fn portrait_head_status_in(
    program: &crate::Program,
    world: &sims_sim::World,
    guid: u32,
) -> Option<bool> {
    if let Some(made) = world.characters.made.get(&guid) {
        let skel = crate::people::skeleton(&program.people, world, guid).ok();
        let mut has_suit_override = false;
        for row in [1usize, 2] {
            if let Some(raw) = made.strings.get(&row) {
                has_suit_override = true;
                if extract_suit_name(raw).is_some_and(|suit| {
                    crate::people::suit_head_matches_skeleton(
                        &program.people,
                        world,
                        &suit,
                        program.people.head_suits.contains(&suit),
                        skel,
                    )
                }) {
                    return Some(true);
                }
            }
        }
        if has_suit_override {
            return Some(false);
        }
        if let Some(&status) = world.made_portrait_head.get(&guid) {
            return status;
        }
        if let Some(&has_head) = program.people.portrait_head.get(&guid) {
            return Some(has_head);
        }
        return Some(
            program
                .people
                .portrait_head
                .get(&made.template)
                .copied()
                .unwrap_or(false),
        );
    }
    Some(
        program
            .people
            .portrait_head
            .get(&guid)
            .copied()
            .unwrap_or(false),
    )
}

/// Combines two optional `"HEAD"` binding statuses without short-circuiting.
fn combine_head_status(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), Some(false)) => Some(false),
        _ => None,
    }
}

/// Combines per-pass results across the three portrait mood passes
/// (`0x4e733b..0x4e7411`): `[ebp - 0xd]` starts `true` and becomes `false` if
/// any pass fails (`0x4e73a1..0x4e73a5`).
fn combine_pass_status(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

/// Whether the renderer (`0x4e725f` → 3 passes at `0x4e733b..0x4e7411` of
/// `0x4e77c6` → `0x4e7801` → `0x58a178(1)` → `0x4e7817` → `0x4e810d` →
/// `0x4e81a4` → `0x431726` → `0x4e7824`) finds a case-sensitive `"HEAD"`
/// binding on the specific Sim `person_id` in `world` across all three passes.
///
/// Executes [`crate::outfits::dress_person`] with `force = true` (`0x4e7801`)
/// three times (even if pass 0 lacks `"HEAD"`, matching `0x4e733b..0x4e7411` so
/// sibling suits loaded on pass 0 attach on pass 1), checks the skeleton's
/// `"HEAD"` bone (`0x595674`) and mesh required bones (`0x599f8a..0x59a01c`),
/// and inspects the Sim's actually attached slots (`World::person_outfits`) and
/// accessories.
pub(crate) fn can_render_person_portrait(
    catalog: &sims_content::Catalog,
    program: &crate::Program,
    world: &mut sims_sim::World,
    person_id: u16,
    guid: u32,
    defer_unknown_head: bool,
    caller: &str,
) -> Result<Option<bool>, Trap> {
    let had_outfit_before = world.person_outfits.contains_key(&person_id);
    let mut overall = Some(true);
    for _ in 0..3 {
        // 0x4e7801 -> 0x58a178(1): run full forced dressing BEFORE 0x4e7824 checks
        // for a usable "HEAD" bone.
        crate::outfits::dress_person(catalog, program, world, person_id, true)?;

        // 0x595674..0x595699 (checked at 0x4e7824 AFTER 0x4e7801 -> 0x58a178): a
        // "HEAD" binding attaches only when the Sim's skeleton defines a bone named
        // "HEAD" AND every bone required by the binding's mesh (`0x599f8a..0x59a01c`).
        // A decoded zero-bone skeleton (`scales[place].is_empty()`) has no "HEAD"
        // bone and returns false; synthetic fixtures with non-empty scales and
        // omitted `bones` skip this check.
        let skel = crate::people::skeleton(&program.people, world, guid).ok();
        let pass_status = if let Some(skel) = skel
            && (!skel.bones.is_empty() || skel.scales.get(skel.place).is_some_and(Vec::is_empty))
            && !skel.bones.iter().any(|b| b.name == "HEAD")
        {
            Some(false)
        } else {
            // Inspect actually attached slots (`[ebx + 0x258]`, `[ebx + 0x25c]`,
            // `[ebx + 0x268]`, and `[ebx + 0x274]` accessories).
            let mut any_slot_bound = false;
            let mut status = Some(false);
            let mut has_bound_accessories = false;
            if let Some(outfit) = world.person_outfits.get(&person_id) {
                for bound in [
                    &outfit.head,
                    &outfit.body,
                    &outfit.body_alt,
                    &outfit.extra_left,
                    &outfit.extra_right,
                ]
                .into_iter()
                .flatten()
                .chain(&outfit.accessories)
                {
                    any_slot_bound = true;
                    let bound_head = bound.has_head.map(|h| {
                        crate::people::suit_head_matches_skeleton(
                            &program.people,
                            world,
                            &bound.suit.to_ascii_lowercase(),
                            h,
                            skel,
                        )
                    });
                    status = combine_head_status(status, bound_head);
                }
                has_bound_accessories = !outfit.accessories.is_empty();
            }
            // Fallback only for synthetic fixtures that directly populate
            // `person.accessories` on a Sim with no pre-existing `PersonOutfit` entry.
            if !had_outfit_before
                && !has_bound_accessories
                && let Some(accessories) = world
                    .objects
                    .get(&person_id)
                    .and_then(|o| o.person.as_ref())
                    .map(|p| &p.accessories)
            {
                for acc in accessories {
                    if acc.name.is_empty() {
                        continue;
                    }
                    let lower = acc.name.to_ascii_lowercase();
                    let acc_status =
                        match crate::people::peek_suit_head(&program.people, world, &lower) {
                            crate::people::ResolvedSuit::Found(h, _) => {
                                Some(crate::people::suit_head_matches_skeleton(
                                    &program.people,
                                    world,
                                    &lower,
                                    h,
                                    skel,
                                ))
                            }
                            crate::people::ResolvedSuit::Missing => Some(false),
                            crate::people::ResolvedSuit::Unknown => None,
                        };
                    status = combine_head_status(status, acc_status);
                }
            }

            let has_profile_rows = {
                let template = world.characters.definition(guid);
                let prof = program.people.profiles.get(&template);
                let made = world.characters.made.get(&guid);
                let made_outfit = world.made_outfits.get(&guid);
                prof.is_some_and(|p| {
                    p.body.is_some() || p.head.is_some() || !p.suit_rows.is_empty()
                }) || made.is_some_and(|m| m.strings.contains_key(&1) || m.strings.contains_key(&2))
                    || made_outfit.is_some_and(|o| !o.is_empty())
            };
            if !has_profile_rows && !any_slot_bound && status == Some(false) {
                status = portrait_head_status_in(program, world, guid);
            }
            status
        };
        overall = combine_pass_status(overall, pass_status);
    }

    if overall.is_none() && !defer_unknown_head {
        return Err(Trap::unsupported(format!(
            "{caller} of type 0x{guid:08X} (0x4e7824): whether its suit binds HEAD is unknown"
        )));
    }
    Ok(overall)
}

impl Machine<'_, '_> {
    pub(crate) fn ui_effect(&mut self, operands: &[u8; 8]) -> Result<bool, Trap> {
        let mode = operands[0];
        let scope = operands[1];
        let index = word(operands, 2);
        let highlight = operands[4] & 1 != 0;
        match mode {
            0 => {
                // 0x44ad3f: highlight cTSWinBtn (0x476468 -> 0x476485), then
                // fall through into mode 1 (0x44ad61), reading the variable a
                // second time.
                let control_id = self.read_ui_effect_var(scope, index)?;
                self.emit_ui_effect(UiEffectEvent::Button {
                    id: control_id,
                    highlight,
                });
                let value = self.read_ui_effect_var(scope, index)?;
                self.ui_effect_portrait(value, highlight)?;
            }
            1 => {
                // 0x44ad61: highlight the neighbor's portrait button (0x47689c ->
                // 0x47690d), running 0x4e92a8 unconditionally and emitting the
                // highlight when 0x4e92a8 returns true (`0x4768e8`).
                let value = self.read_ui_effect_var(scope, index)?;
                self.ui_effect_portrait(value, highlight)?;
            }
            2 => {
                // 0x44ad1f: read the variable and highlight cWinRelationship
                // (0x476984 -> 0x4769c3; does not call 0x4e92a8).
                let value = self.read_ui_effect_var(scope, index)?;
                if let Some(guid) = self.world.neighbors.get(value).map(|r| r.guid) {
                    self.emit_ui_effect(UiEffectEvent::Relationship { guid, highlight });
                }
            }
            _ => {}
        }
        Ok(true)
    }

    /// Reads the operand variable (`0x453141` with `write == 0`). On global 34,
    /// `0x45412b` → `0x4541d5` writes `&globals[34]` through `[object + 0x128]`
    /// without a null check: `Expression` (`0x452c85`, targets saved `ebp`
    /// restored at `0x452273`), `Random Number` (`0x451e8d`, `ebp + 0xc`),
    /// `Get Direction To` (`0x45202b`, `ebp + 0xc`), and `Relationship`
    /// (opcode 26, `0x44d513`, `ebp - 0xc`) leave `[object + 0x128]` safe
    /// (`World::scratch_ptr_set`), whereas an initial null pointer
    /// (`0x431a77`, unchanged by `Old Relationship` opcode 24 at `0x44d593`) or
    /// `Set To Next` (`0x44eb9d`, `ebp - 0x18` → overwrites `0x44ad70`'s return
    /// address and faults at `&globals[34]`) traps loudly.
    fn read_ui_effect_var(&mut self, scope: u8, index: i16) -> Result<i16, Trap> {
        if scope == GLOBAL_SCOPE
            && index == GLOBAL_34
            && !self
                .world
                .scratch_ptrs
                .has(self.me, sims_sim::SCRATCH_PTR_SET)
        {
            return Err(Trap::unsupported(
                "UI Effect reading global 34 (0x45412b -> 0x4541d5 writes through null or \
                 stack-corrupting object +0x128)"
                    .into(),
            ));
        }
        self.read(scope, index)
    }

    /// The simulation-observable part of `0x47689c`: look up the 1-based
    /// neighbor record (`0x4256f4`), resolve its raw GUID (`0x5ed65e`,
    /// record +4) in the portrait table (`0x4e9753`), run `0x4e92a8`, and
    /// emit [`UiEffectEvent::Portrait`] when `0x4e92a8` returns true (`0x4768e8`).
    fn ui_effect_portrait(&mut self, neighbor: i16, highlight: bool) -> Result<(), Trap> {
        let Some(guid) = self.world.neighbors.get(neighbor).map(|r| r.guid) else {
            return Ok(());
        };
        self.ui_effect_portrait_for_guid(guid, "UI Effect's portrait")?;
        if self.in_portrait_table(guid)? && self.world.portraits.contains(&guid) {
            self.emit_ui_effect(UiEffectEvent::Portrait { guid, highlight });
        }
        Ok(())
    }

    /// Runs `0x4e92a8` for a known `guid` (`0x47689c`, `0x4363d1`).
    pub(crate) fn ui_effect_portrait_for_guid(
        &mut self,
        guid: u32,
        caller: &str,
    ) -> Result<(), Trap> {
        if !self.in_portrait_table(guid)? {
            return Ok(());
        }
        // 0x4e92e5: when the slot's dirty flag ([entry + 0x18], set by
        // 0x4e895e) is set, call 0x4e8c5d(index, 1, 0) first (save flag 0).
        if self.world.dirty_portraits.contains(&guid) {
            self.try_render_ui_effect_portrait(guid, false, caller)?;
        }
        // 0x4e931c: if the slot now holds a cached bitmap, done.
        if self.world.portraits.contains(&guid) {
            return Ok(());
        }
        // 0x4e9338 -> 0x4e9260 -> 0x4dece6 -> 0x41cb2f -> 0x41bab1: try
        // neutral-language BMP_ 2002 (0x7d2) from the winning definition's
        // file (0x4e893e -> 0x43ac10), or one persisted earlier by 0x4e9000.
        if self.has_portrait_2002(guid) {
            self.world.portraits.insert(guid);
            self.world.dirty_portraits.remove(&guid);
            return Ok(());
        }
        // If an earlier Make New Character pet render (0x44b126) placed the
        // pet and reached 0x4e7824 with an unknown HEAD binding, whether it
        // already cached the portrait or wrote BMP_ 2002 depends on unmodeled
        // wardrobe order; fail loudly before running a second 0x4e8c5d.
        if self.world.ambiguous_portraits.contains(&guid) {
            let _ = self.can_render_portrait(guid, caller)?;
        }
        // 0x4e938c: BMP_ 2002 absent or invalid -> call 0x4e8c5d(index, 1, 1)
        // (save flag 1: persists BMP_ 2002 via 0x4e9000 on success when writable).
        self.try_render_ui_effect_portrait(guid, true, caller)?;
        Ok(())
    }

    /// Whether `guid` has an entry in `0x6f2698` (`0x4e9753`):
    /// - startup `0x4e8b3d` walks every registered catalog definition and
    ///   appends every person definition (`object_type == 2`), even if a
    ///   later non-person definition overwrites `by_guid`;
    /// - runtime-made characters (`0x4262d8` → `0x43c5fc` `0xe0` → `0x4f6727`
    ///   → `0x4e8a44` → `0x4e8add`) append their person GUID while the
    ///   portrait manager is active (`[0x6f26a4] != 0`).
    pub(crate) fn in_portrait_table(&self, guid: u32) -> Result<bool, Trap> {
        if self.catalog.objects.iter().any(|object| {
            object.guid == guid
                && self
                    .program
                    .definition(object.resource, object.chunk)
                    .map_or(object.kind == PERSON_TYPE as u16, |words| {
                        words[TYPE] == PERSON_TYPE
                    })
        }) {
            return Ok(true);
        }
        if self.world.characters.made.contains_key(&guid) {
            return Ok(self.definition_words(guid)?[TYPE] == PERSON_TYPE);
        }
        Ok(false)
    }

    /// Which IFF file holds the winning definition for `guid` (`0x4e893e` →
    /// `0x43ac10`), as `0x4e9000` writes `BMP_` 2002 into that file.
    pub(crate) fn portrait_file(&self, guid: u32) -> Option<PortraitFile> {
        self.portrait_file_in(self.world, guid)
    }

    pub(crate) fn portrait_file_in(
        &self,
        world: &sims_sim::World,
        guid: u32,
    ) -> Option<PortraitFile> {
        if let Some(made) = world.characters.made.get(&guid) {
            return Some(PortraitFile::Made(made.file));
        }
        crate::interpreter::object_definition(self.catalog, world, guid)
            .map(|def| PortraitFile::Resource(def.resource))
    }

    /// Whether the winning definition's file for `guid` (`0x4e893e` →
    /// `0x43ac10`) holds a neutral-language `BMP_` 2002 portrait (either
    /// loaded from disk or generated earlier by `0x4e938c` → `0x4e9000`).
    pub(crate) fn has_portrait_2002(&self, guid: u32) -> bool {
        self.has_portrait_2002_in(self.world, guid)
    }

    pub(crate) fn has_portrait_2002_in(&self, world: &sims_sim::World, guid: u32) -> bool {
        if self
            .portrait_file_in(world, guid)
            .is_some_and(|file| world.generated_portrait_2002.contains(&file))
            || self.file_has_saved_portrait_in(world, guid)
        {
            return true;
        }
        let Some(def) = crate::interpreter::object_definition(self.catalog, world, guid) else {
            return false;
        };
        self.program
            .libraries
            .get(&def.resource)
            .is_some_and(|library| library.has_portrait_bitmap)
    }

    /// Whether the program/world supplies appearance, suit, or bone metadata
    /// for `guid` (distinguishing real installs and portrait-appearance tests
    /// from bare-bones synthetic fixtures that omit all suit/bone metadata).
    pub(crate) fn has_portrait_render_metadata(&self, world: &sims_sim::World, guid: u32) -> bool {
        let template = world.characters.definition(guid);
        let profile = self.program.people.profiles.get(&template);
        if profile.is_some_and(|p| p.body.is_some() || p.head.is_some()) {
            return true;
        }
        if world
            .characters
            .made
            .get(&guid)
            .is_some_and(|m| m.strings.contains_key(&1) || m.strings.contains_key(&2))
        {
            return true;
        }
        if world.made_outfits.contains_key(&guid)
            || world.made_portrait_head.contains_key(&guid)
            || self.program.people.portrait_head.contains_key(&guid)
            || self.program.people.portrait_head.contains_key(&template)
            || !self.program.people.head_suits.is_empty()
            || !self.program.people.suits.is_empty()
            || !self.program.people.indexed_suits.is_empty()
            || !self.program.people.suit_errors.is_empty()
        {
            return true;
        }
        crate::people::skeleton(&self.program.people, world, guid)
            .is_ok_and(|skel| !skel.bones.is_empty())
    }

    /// Fallback GUID-level `"HEAD"` binding status on `self.world`.
    pub(crate) fn portrait_head_status(&self, guid: u32) -> Option<bool> {
        portrait_head_status_in(self.program, self.world, guid)
    }

    /// Resolves [`Machine::portrait_head_status`] for portrait rendering,
    /// failing loudly if a `Make New Character` pick has an unknown `"HEAD"`
    /// binding.
    pub(crate) fn can_render_portrait(&self, guid: u32, caller: &str) -> Result<bool, Trap> {
        self.portrait_head_status(guid).ok_or_else(|| {
            Trap::unsupported(format!(
                "{caller} of runtime-made type 0x{guid:08X} (0x4e7824): whether the wardrobe \
                 pick binds HEAD is unknown"
            ))
        })
    }

    /// Whether the winning definition's file for `guid` is writable
    /// (`0x4e8cc6` → `0x4067b3` → `0x4174dc`). Runtime-made characters
    /// (`0x4260e1`) live in newly created loose `Characters/User%05d.iff`
    /// files and are writable even if their template was inside a `.far`
    /// archive.
    pub(crate) fn is_portrait_file_writable(&self, guid: u32) -> bool {
        if self.world.characters.made.contains_key(&guid) {
            return true;
        }
        let Some(def) = crate::interpreter::object_definition(self.catalog, self.world, guid)
        else {
            return false;
        };
        self.program
            .libraries
            .get(&def.resource)
            .is_some_and(|library| library.writable)
    }

    /// Runs `0x4e8c5d(index, 1, save_bitmap)` for a `guid` already verified
    /// to be in `0x6f2698`.
    pub(crate) fn try_render_ui_effect_portrait(
        &mut self,
        guid: u32,
        save_bitmap: bool,
        caller: &str,
    ) -> Result<(), Trap> {
        self.render_portrait(guid, save_bitmap, false, 0, caller)
    }

    /// Runs `0x4e8c5d(index, 0x1f, 1)` for `Make New Character` pet creation
    /// (`0x44b126`): bit `0x01` renders/caches/writes `BMP_` 2002, then bits
    /// `0x08` (`0x4e7448`), `0x02` (`0x4e7671`), `0x04` (`0x4e81f6` × 2), and
    /// `0x10` (`0x4e8400`) run 5 additional forced dresses (`0x4e77c6` →
    /// `0x4e7801` → `0x58a178(1)`), which can clear the portrait cache via
    /// `0x58d4e1` → `0x4eb0cc` → `0x4e897e` when the pet's head slot is empty.
    pub(crate) fn try_render_pet_portrait(&mut self, guid: u32) -> Result<(), Trap> {
        self.render_portrait(
            guid,
            true,
            true,
            5,
            "Make New Character's pet portrait (0x44b126)",
        )
    }

    fn render_portrait(
        &mut self,
        guid: u32,
        save_bitmap: bool,
        defer_unknown_head: bool,
        extra_passes: usize,
        caller: &str,
    ) -> Result<(), Trap> {
        // 0x4e8c92 -> 0x4e893e -> 0x43ac10: resolve the winning definition.
        let Some(file_key) = self.portrait_file(guid) else {
            return Ok(());
        };
        // 0x4e9608: reuse the first on-lot person matching `guid` (skips the
        // 0x4e8cc6 writability check; 0x4e8d02 still checks 0x4e725f ->
        // 0x4e7801 -> 0x58a178 -> 0x4e810d on THAT person's live appearance
        // before caching at 0x4e8d14 and persisting BMP_ 2002 at 0x4e8d2e).
        let on_lot_id = self.world.people.iter().copied().find(|id| {
            self.world
                .objects
                .get(id)
                .is_some_and(|object| object.guid == guid)
        });
        if let Some(person_id) = on_lot_id {
            let can_render = match can_render_person_portrait(
                self.catalog,
                self.program,
                self.world,
                person_id,
                guid,
                defer_unknown_head,
                caller,
            )? {
                Some(ok) => ok,
                None => {
                    self.world.ambiguous_portraits.insert(guid);
                    false
                }
            };
            if can_render {
                self.world.portraits.insert(guid);
                self.world.dirty_portraits.remove(&guid);
                if save_bitmap && self.is_portrait_file_writable(guid) {
                    self.world.generated_portrait_2002.insert(file_key);
                    self.world.saved_portraits.insert(guid);
                }
            }
            // 0x4e8dab..0x4e8fbb: additional flags in `0x4e8c5d` run forced
            // dresses (`0x4e77c6` -> `0x4e7801` -> `0x58a178(1)`).
            for _ in 0..extra_passes {
                crate::outfits::dress_person(
                    self.catalog,
                    self.program,
                    self.world,
                    person_id,
                    true,
                )?;
            }
            return Ok(());
        }
        // 0x4e8cc6 -> 0x4067b3 -> 0x4174dc: off-lot rendering only calls
        // 0x4e9652 when the winning definition's file is writable.
        if !self.is_portrait_file_writable(guid) {
            return Ok(());
        }
        // 0x4e9652: no on-lot person -> create a temporary instance via
        // 0x440b2d (no household-membership guard in native code).
        let interpreter = self.interpreter();
        // No try block covers 0x4e9652 (0x44acff, 0x4e9652 and 0x440b2d
        // have plain frames), so a fault in the temporary person's scripts
        // unwinds past its removal: unsupported, keeping a check tree's
        // fault whole.
        let unsupported = |fault: crate::fault::Fault| {
            fault.unsupported_in(format!(
                "making a person of type 0x{guid:08X} for {caller} (0x4e9652)"
            ))
        };
        // A callback's fault in the search or a trial is passed on whole,
        // with where it happened, and keeps its own kind: a script's
        // error stays a script's error.
        let within = |fault: crate::fault::Fault| {
            Trap::within(
                format!("making a person of type 0x{guid:08X} for {caller} (0x4e9652)"),
                fault,
            )
        };
        let mut copy = self.world.clone();
        let cells = crate::both_ways::Cells::of(&interpreter);
        let built = cells.on(&interpreter);
        let words = self.definition_words(guid)?;
        if words[TYPE] != PERSON_TYPE || words[crate::factory::word::GROUP] != 0 {
            // 0x440b6f checks OBJD group (`+0x14`) BEFORE person type (`+0x12`),
            // and 0x4e8b3d may have registered an earlier person definition under
            // `guid` while 0x43ac10 now resolves `guid` to a non-person or
            // grouped definition. 0x4e9692 constructs the object/group via
            // 0x440b2d (running Init), dynamic_cast to cXPerson fails at
            // 0x4e96b7, and 0x4e96c3 returns null without removing it.
            let _ = built.try_create(&mut copy, guid).map_err(unsupported)?;
            if !cells.same_refresh(&crate::both_ways::Cells::of(&interpreter)) {
                return Err(Trap::unsupported(format!(
                    "making an object of type 0x{guid:08X} for {caller} (0x4e9652) changed the \
                     refresh pending, which is not ported"
                )));
            }
            cells.keep(&interpreter, self.world, copy);
            return Ok(());
        }
        let Some(id) = built
            .try_create_person(&mut copy, guid)
            .map_err(unsupported)?
        else {
            // 0x4e969d: factory returned 0 (e.g. refused pet). Keep any
            // side effects, leave portrait uncached, return.
            if !cells.same_refresh(&crate::both_ways::Cells::of(&interpreter)) {
                return Err(Trap::unsupported(format!(
                    "making a person of type 0x{guid:08X} for {caller} (0x4e9652) changed the \
                     refresh pending, which is not ported"
                )));
            }
            cells.keep(&interpreter, self.world, copy);
            return Ok(());
        };
        // The put, its callbacks and the removal run the new person's
        // scripts after the factory returned, one creation deeper, as
        // Create New Object Instance's tail does
        // ([`crate::MAX_CREATION_DEPTH`]).
        let tail = crate::Interpreter {
            creation_depth: interpreter.creation_depth.saturating_add(1),
            ..interpreter
        };
        let plan = cells
            .on(&tail)
            .portrait_put_plan(&mut copy, id, caller)
            .map_err(within)?;
        // Each run keeps its own copy of the character names a callback's
        // Make New Character writes (`Interpreter::character_names`), so a
        // run that is tried and dropped leaves no name behind; the kept
        // run's names are put back with its cells.
        let names = || {
            interpreter
                .character_names
                .map(|live| RefCell::new(live.borrow().clone()))
        };
        let finish_at = |tile: Option<[i32; 2]>,
                         placed: bool,
                         mut lot: sims_sim::World,
                         run_cells: crate::both_ways::Cells,
                         run_names: Names|
         -> Result<Trial, TileFault> {
            let run = crate::Interpreter {
                character_names: run_names.as_ref(),
                ..run_cells.on(&tail)
            };
            if let Some(pos) = tile {
                // `put_person`, keeping where a callback faulted so that
                // tiles faulting at different places are told apart.
                let place = crate::placement::Place {
                    on_lot: crate::placement::on_lot(pos),
                    position: pos,
                    container: None,
                    slot: -1,
                    level: 1,
                };
                run.put(&mut lot, id, place, true)?;
                run.note_room(&mut lot, id)?;
            }
            let can_render = if !placed {
                false
            } else {
                match can_render_person_portrait(
                    self.catalog,
                    self.program,
                    &mut lot,
                    id,
                    guid,
                    defer_unknown_head,
                    caller,
                )? {
                    Some(ok) => ok,
                    None => {
                        lot.ambiguous_portraits.insert(guid);
                        false
                    }
                }
            };
            if placed && can_render {
                // 0x4e8d14 -> 0x4e899e caches the portrait and clears dirty, and
                // 0x4e8d2e -> 0x4e9000 stages BMP_ 2002 BEFORE removing the
                // temporary person at 0x4e8fdb (so a Reset callback during removal
                // can still invalidate the portrait via 0x44e712 -> 0x4e895e,
                // while 0x4e8feb flushes the staged BMP_ 2002 afterwards).
                // Like Make New Character (`User%05d.iff`), sims-rs keeps the
                // install directory read-only on disk and records the persisted
                // BMP_ 2002 in `World::generated_portrait_2002` (saved in `Saved`).
                lot.portraits.insert(guid);
                lot.dirty_portraits.remove(&guid);
                if save_bitmap {
                    lot.generated_portrait_2002.insert(file_key);
                    lot.saved_portraits.insert(guid);
                }
            }
            // 0x4e8dab..0x4e8fbb: additional flags in `0x4e8c5d(index, 0x1f, 1)`
            // run forced dresses (`0x4e77c6` -> `0x4e7801` -> `0x58a178(1)`) on the
            // temporary person before removal.
            if placed {
                for _ in 0..extra_passes {
                    crate::outfits::dress_person(self.catalog, self.program, &mut lot, id, true)?;
                }
            }
            // Both normal completion (0x4e8fdb) and no-tile failure (0x4e9706)
            // remove the temporary person immediately and keep its Init/RNG
            // side effects.
            run.remove_now(&mut lot, id).map_err(unsupported)?;
            if !run_cells.same_refresh(&crate::both_ways::Cells::of(&interpreter)) {
                return Err(Trap::unsupported(format!(
                    "making a person of type 0x{guid:08X} for {caller} (0x4e9652) changed the \
                     refresh pending, which is not ported"
                ))
                .into());
            }
            Ok((lot, run_cells, run_names))
        };
        // A fault in the put's scripts unwinds past the removal, passed on
        // whole with where it happened and its own kind.
        let pass_on = |fault: TileFault| fault.pass_on(within);
        let (final_world, final_cells, final_names) = match plan {
            crate::placement::PortraitPutPlan::NoTile => {
                finish_at(None, false, copy, cells, names()).map_err(pass_on)?
            }
            crate::placement::PortraitPutPlan::FastPlaced => {
                finish_at(None, true, copy, cells, names()).map_err(pass_on)?
            }
            crate::placement::PortraitPutPlan::Exact(pos) => {
                finish_at(Some(pos), true, copy, cells, names()).map_err(pass_on)?
            }
            crate::placement::PortraitPutPlan::Candidates(positions) => {
                // Which tile the search picks depends on the camera: every
                // candidate must give the same outcome, a fault included.
                let first = finish_at(
                    Some(positions[0]),
                    true,
                    copy.clone(),
                    cells.copy(),
                    names(),
                );
                for &pos in &positions[1..] {
                    let next = finish_at(Some(pos), true, copy.clone(), cells.copy(), names());
                    if !same_outcome(&first, &next) {
                        return Err(Trap::unsupported(format!(
                            "{caller} puts a person on a tile searched for from the house view's \
                             centre (0x4e96dd, 0x4347f0, 0x4a677c; `Lot::set_view_centre`), and \
                             with no view centre given the placement outcome depends on which tile \
                             the search picks"
                        )));
                    }
                }
                first.map_err(pass_on)?
            }
            crate::placement::PortraitPutPlan::Starts { starts, reason } => {
                let run_start = |from: [i32; 2]| -> Result<Trial, TileFault> {
                    let mut lot = copy.clone();
                    let run_cells = cells.copy();
                    let run_names = names();
                    let tile = crate::Interpreter {
                        character_names: run_names.as_ref(),
                        ..run_cells.on(&tail)
                    }
                    .search(
                        &mut lot,
                        id,
                        from,
                        1,
                        crate::placement::PORTRAIT_SEARCH_RULES,
                    )?;
                    let (mut lot, run_cells, run_names) =
                        finish_at(tile, tile.is_some(), lot, run_cells, run_names)?;
                    // After a dirty rebuild (`0x4e92f2`, `save_bitmap == false`),
                    // `0x4e931c -> 0x4e9338` immediately reloads `BMP_` 2002 into
                    // slot 1 when empty, so placed and unput starts converge.
                    if !save_bitmap
                        && !lot.portraits.contains(&guid)
                        && self.has_portrait_2002_in(&lot, guid)
                    {
                        lot.portraits.insert(guid);
                        lot.dirty_portraits.remove(&guid);
                    }
                    Ok((lot, run_cells, run_names))
                };
                // As above: every start must give the same outcome, a fault
                // included.
                let first = run_start(starts[0]);
                for &from in &starts[1..] {
                    if !same_outcome(&first, &run_start(from)) {
                        return Err(Trap::unsupported(reason));
                    }
                }
                first.map_err(pass_on)?
            }
        };
        if let (Some(live), Some(kept)) = (interpreter.character_names, final_names) {
            *live.borrow_mut() = kept.into_inner();
        }
        final_cells.keep(&interpreter, self.world, final_world);
        Ok(())
    }
}

/// The character names one run of the temporary person's put writes to
/// (`Interpreter::character_names`), when the caller keeps any.
type Names = Option<RefCell<std::collections::BTreeMap<u32, String>>>;

/// What one run of the temporary person's put ends with: the lot, the
/// cells and the character names.
type Trial = (sims_sim::World, crate::both_ways::Cells, Names);

/// A fault in one tile's run of the temporary person's put, with the
/// object, tree and node it happened at when it came from a script, so
/// that two tiles faulting the same way at different places differ.
#[derive(Debug, PartialEq)]
struct TileFault {
    trap: Trap,
    at: Option<(u16, Option<crate::fault::Location>)>,
}

impl From<Trap> for TileFault {
    fn from(trap: Trap) -> Self {
        Self { trap, at: None }
    }
}

impl TileFault {
    /// The trap to report: a script's fault through `within`, which keeps
    /// the object, tree and node it happened at and the fault's kind, and
    /// any other trap as it is.
    fn pass_on(self, within: impl FnOnce(crate::fault::Fault) -> Trap) -> Trap {
        match self.at {
            Some((object, at)) => within(crate::fault::Fault {
                object,
                at,
                trap: self.trap,
            }),
            None => self.trap,
        }
    }
}

impl From<crate::fault::Fault> for TileFault {
    fn from(fault: crate::fault::Fault) -> Self {
        Self {
            trap: fault.trap,
            at: Some((fault.object, fault.at)),
        }
    }
}

/// Whether two runs of the temporary person's put, from different tiles,
/// end the same way: the same lot, cells and character names, or the
/// same fault at the same place.
fn same_outcome(a: &Result<Trial, TileFault>, b: &Result<Trial, TileFault>) -> bool {
    alike_or_same_fault(a, b, |a, b| {
        crate::both_ways::LotSnapshot::of(&a.0) == crate::both_ways::LotSnapshot::of(&b.0)
            && a.1.same(&b.1)
            && a.2.as_ref().map(RefCell::borrow).as_deref()
                == b.2.as_ref().map(RefCell::borrow).as_deref()
    })
}

/// Whether two results are both `Ok` and `alike`, or both the same fault.
fn alike_or_same_fault<T, E: PartialEq>(
    a: &Result<T, E>,
    b: &Result<T, E>,
    alike: impl Fn(&T, &T) -> bool,
) -> bool {
    match (a, b) {
        (Ok(a), Ok(b)) => alike(a, b),
        (Err(a), Err(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_from_different_tiles_agree_only_when_they_end_alike() {
        let same =
            |a: &Result<i32, Trap>, b: &Result<i32, Trap>| alike_or_same_fault(a, b, |x, y| x == y);
        let fault = || Err(Trap::native(8, "out of range"));
        assert!(same(&Ok(1), &Ok(1)));
        assert!(!same(&Ok(1), &Ok(2)));
        assert!(same(&fault(), &fault()));
        // A fault on one tile and none on another depends on the camera.
        assert!(!same(&Ok(1), &fault()));
        assert!(!same(&fault(), &Ok(1)));
        assert!(!same(&fault(), &Err(Trap::native(9, "out of range"))));
    }
}
