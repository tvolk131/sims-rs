//! Generic Sims Call (opcode 1): one of several dozen built-in routines,
//! picked by operand word 0.
//!
//! Ported from the old prototype's `generic_person_call`
//! (legacy-final:crates/sims-vm/src/person.rs:627). Routines 0, 1, 5, 8, 9, 27,
//! 34 and 36 are not ported and fail loudly with their number
//! (`docs/decisions/20261201-vm-primitives-make-char-ui-generic-parity.md`).
//!
//! - 28: classify a lot. Temp 0 holds a lot number and receives 0 for a
//!   residential lot, 1 for a community lot and -1 for a lot the zoning
//!   table does not know. Lot 0 and the Magic Town lots 90 to 92 are
//!   residential and 93 to 98 community whatever the table says.
//! - 10 and 11: add the running object to the lot's list of burning
//!   fires, or take it off (0x44fd29, 0x44fd3a). Ported from the old
//!   prototype's `fires::State` (legacy-final:crates/sims-vm/src/fires.rs).
//! - 43: raise the magic controller's attributes to the selected family's
//!   magic history (0x410af6). Ported from the old prototype's `restore`
//!   (legacy-final:crates/sims-vm/src/magic_history.rs). It does nothing unless
//!   the game holds a family's history, that family is the one in global
//!   9, and the lot in global 10 is lot 0 or zoned residential (the raw
//!   zoning table, without routine 28's fixed lots). Then it asks for the
//!   instances of the controller's type, which makes that type's
//!   instance list if it has none (0x445857), and each of the first
//!   instance's first six attributes becomes the larger of itself and the
//!   family's word.
//! - 14 (0x44fe22): write `temp[0]` (`object +0x3a`) into global 31 (`0x1f`,
//!   via `0x46d9c4`, used by stereos/boom boxes to track the active station)
//!   and take the true branch.
//! - 15: the running object, which must be a person (else the original's
//!   cast throws, error 0x1c), copies temp 0 (object +0x3a) into person
//!   data word 72 and clears word 73 (0x44fe72 to 0x44fe7d). When temp 0
//!   is 0 its footprint is then worked out again where it stands
//!   (0x433d16, through 0x43519f), with word 73 already clear.
//! - 2 (0x44fb51): the stack object becomes the icon of the running
//!   person's action (person +0xa54), if the person has a running action
//!   (+0xa84 not 0). The stack object must be on the lot (native error
//!   0xa otherwise, checked first: the lot's object table at +0x18 of the
//!   person's lot, +0xdc), and the running object a person (error 0x1c).
//! - 12: how far the stack object's tile is from the back of the view
//!   (0x44fd4b). Temp 0 becomes minus the sum of the tile's two
//!   coordinates (object bytes +0xfc and +0xfd), each first turned by the
//!   house view's rotation (0x434f58) through the table 0x407704 builds:
//!   the coordinates (x, y) become (63 - y, x) at rotation 1, (63 - x,
//!   63 - y) at 2 and (y, 63 - x) at 3, and stay at 0. The sum is a
//!   16-bit word. A stack object that is not there throws native error
//!   0xa. Routine 12 takes the true branch.
//! - 4 (0x44fbdd): add the neighbor the stack object names to the active
//!   family (`game +0x10`, global 9), first leaving any current family
//!   (`0x42601e` then `0x425f66`). See [`Machine::join_family`].
//! - 6 (0x44fc53): take the neighbor the stack object names out of its
//!   family (0x42601e). See [`Machine::leave_family`].
//! - 18 (0x4506fb): write the object ID of the controlled family's first
//!   member (`0x4e97dc(0)` -> `0x4e9608`), or -1 if not on the lot, into
//!   temp 0. Leaves temp 0 untouched when `0x4e97dc(0)` returns -1. Always
//!   takes the true branch.
//! - 26 (0x450732): report the controlled family (game +0x10) in temps 0
//!   and 1. If `0x4e97dc(0)` returns -1 (no first member, or its GUID is not
//!   in the portrait table), temps are left untouched. Otherwise, when the
//!   controlled family's ID (`+0x10c`) is nonzero, temp 0 becomes that ID and
//!   temp 1 becomes 1; when its ID is 0, temp 0 becomes the first on-lot
//!   person ID matching member 0 (`0x4e9608`) and temp 1 becomes 0 (or fails
//!   with `Trap::Unsupported` if member 0 is off-lot, where `0x450764`
//!   dereferences null). Takes the true branch when it succeeds.
//! - 21 (0x45098a): restore the saved state of the person whose object ID
//!   is in the running object's temp 0 from that person's neighbor
//!   inventory. See [`Machine::restore_saved_state`]. Magic Town's middle
//!   ped marker (tree 0x100e, node 35) runs it after it places each member
//!   of an arriving family.
//! - 19 (0x450787): bring back the person who traveled with the person
//!   whose object ID is in the running object's temp 0: temp 0 becomes the
//!   companion's object ID, or -1. See [`Machine::bring_back`].
//!   Downtown's middle ped marker (EP3 `PedMarkers.iff` tree 0x100e,
//!   node 11) runs it for the arriving family's first member.
//! - 3 (0x44fb41): take down the interface's travel picture, if it shows
//!   one (0x4fc3ca on the interface, `[0x6f2a58]`). That picture is the
//!   full-screen window 0x4fc416 opens (`cWinPictureSplashDialog`, vtable
//!   `0x66d074`): a bitmap picked by kind and screen width (interface +0x78)
//!   in a window (+0x7c), with the game's `[0x6e48bc]+0x2c` word +0x60 set
//!   to 15. Routine 3 removes the window from the window manager (0x5da5ce),
//!   clears +0x7c and that word, and frees the bitmap (0x5e369b), then takes
//!   the true branch. Here routine 3 emits
//!   [`crate::UiEffectEvent::DismissTravelSplash`] into the presentation
//!   effect sink (without mutating `World` or simulation hashes) and takes
//!   the true branch. The middle ped marker runs it once an arriving family
//!   is placed (tree 0x100e, node 36). What else reads +0x7c (the pause's
//!   refusal, `sims_sim::World::pause`; Dialog's modal check, `dialog.rs`)
//!   is not modeled here.
//! - 17 (0x450660): ask for a trip. The running object must be a person
//!   (error 0x1c). 0x45a22d(temp 0 house, temp 1 hour, temp 2 minute,
//!   temp 3 mode) writes the travelers' saved state and the arrival clock
//!   into their neighbor inventories and records the house change, which
//!   is left in [`World::trip_request`] for the shell (the game's byte
//!   +0x1c +0xe1). See [`crate::travel::trip`]. The message the routine
//!   sends the interface window `[0x6f3b2c]` is presentation.
//! - 20 (0x45087d): routine 19 with kind 3, the token naming whom a
//!   traveler takes home. See [`Machine::bring_back`].
//! - 22 (0x45141f, routine 7's entry): native error 0x2a, as for 7 and
//!   any number past 43 or below 0 (the bound check at 0x44f7c6).
//! - 41: nothing; the table at 0x45143a sends it to the exit (0x44f7f0)
//!   and it takes the true branch.
//! - 13 (0x44fdd6): every person lets go of the stack object (0x444306).
//!   See [`Machine::release_stack_object`].
//! - 16 (0x44fea8): the running person wears the next body of its list,
//!   through the outfit editor. See [`outfit_editor`].
//! - 33 (0x450f8a): routine 4 for the family temp 0 names. See
//!   [`Machine::join_family_in_temp`].
//! - 37 (0x4511a2): the stack object must be a person (native error
//!   0x1c); nothing else happens and the routine takes the true branch.
//! - 38 (0x451204): read up to seven numbers from a string of the running
//!   code's file into temps 1 onwards. See [`Machine::read_number_string`].
//! - 23 (0x450b2b): read the arrival clock back. See
//!   [`Machine::read_arrival_clock`].
//! - 25 (0x450c02): the running object, which must be a person (error
//!   0x1c), is saved to its neighbor record (0x425a69,
//!   [`crate::people::save_to_record`]).
//!
//! - 24 (0x44ff6e): the running person's outfit of category temp 0
//!   becomes entry temp 1 of that category's wardrobe list, through the
//!   outfit editor, and temp 1 becomes the index it wore. See
//!   [`outfit_editor`].
//! - 42 (0x4513a0): select the person temp 0 names, through its
//!   portrait (0x4e9784, 0x4e989b). See [`Machine::select_portrait_of`].
//! - 29 (0x4501bd), 30 (0x450528) and 31 (0x4503f2): the outfit editor
//!   on the stack object, categories 0 to 4. 29 is routine 24 for it; 30
//!   puts the index the person wears in temp 1, and 31 the length of the
//!   category's list. See [`outfit_editor`].
//! - 32 (0x450cf2): create any member of the active family (`game +0x10`,
//!   global 9) not currently on the lot, restore its kind-2 saved-state
//!   tokens, and place it near the running object. See
//!   [`Machine::bring_missing_family_members`].
//! - 39 and 40 (0x4512ff): ask the neighborhood about the person temp 0
//!   names and wait for the answer. The first run queues a request of
//!   kind 0 (39) or 1 (40) on the simulator and yields; later runs yield
//!   until the idle loop has served it, then put its subject back in
//!   temp 0 and its answer, or 0 when it failed, in temp 1, and take the
//!   true branch. See [`Machine::neighborhood_request`] and
//!   [`crate::neighborhood_requests`].

mod outfit_editor;

use crate::fault::Trap;
use crate::interpreter::{Flow, Machine, word};
use crate::neighborhood_requests;
use crate::placement::{Place, Rules, on_lot};
use crate::travel::trip::{self, SavedField};
use sims_core::F32;
use sims_sim::{NeighborhoodRequestKind, NeighborhoodRequestStatus, World};

impl Machine<'_, '_> {
    /// Runs Generic Sims Call, routines 39 and 40 included, whose waiting
    /// on the neighborhood yields ([`Machine::neighborhood_request`]).
    pub(crate) fn generic_call_flow(&mut self, operands: &[u8; 8]) -> Result<Flow, Trap> {
        match word(operands, 0) {
            39 => self.neighborhood_request(NeighborhoodRequestKind::Remake),
            40 => self.neighborhood_request(NeighborhoodRequestKind::Promote),
            _ => Ok(self.generic_call(operands)?.into()),
        }
    }

    /// Routines 39 and 40 (0x4512ff). The frame's primitive state
    /// (`[edi + 8]`) says whether the request is queued.
    ///
    /// 1. Not queued: the running object's ID (+0xf0) and temp 0 (+0x3a)
    ///    go on the simulator's request list with the routine's kind
    ///    (0x451310 to 0x451348), the state becomes 1 (0x45134d), and the
    ///    primitive yields (0x451370).
    /// 2. Queued: the first request of the running object
    ///    ([`neighborhood_requests::take_served`], 0x46db56). Until it has
    ///    been served the primitive yields again. Then temp 0 becomes its
    ///    subject (0x451386), temp 1 its answer when it is done (0x451397)
    ///    or 0 when it failed (0x450771), and the primitive takes the true
    ///    branch (0x44f7f0).
    pub(crate) fn neighborhood_request(
        &mut self,
        kind: NeighborhoodRequestKind,
    ) -> Result<Flow, Trap> {
        const QUEUED: i32 = 1;
        let object = self.me;
        if self.frame()?.primitive_state == 0 {
            let subject = *self
                .me()?
                .temps
                .first()
                .ok_or_else(|| Trap::invalid("object has no temps".into()))?;
            neighborhood_requests::enqueue(self.world, object, subject, kind);
            self.frame_mut()?.primitive_state = QUEUED;
            return Ok(Flow::Yield);
        }
        let Some(request) = neighborhood_requests::take_served(self.world, object) else {
            return Ok(Flow::Yield);
        };
        let temps = &mut self.me_mut()?.temps;
        if temps.len() < 2 {
            return Err(Trap::invalid("object has fewer than two temps".into()));
        }
        temps[0] = request.subject;
        temps[1] = match request.status {
            NeighborhoodRequestStatus::Done => request.answer,
            _ => 0,
        };
        Ok(Flow::Branch(true))
    }
}

impl Machine<'_, '_> {
    pub(crate) fn generic_call(&mut self, operands: &[u8; 8]) -> Result<bool, Trap> {
        match word(operands, 0) {
            28 => {
                let zoning = &self.program.zoning;
                let temps = &mut self.me_mut()?.temps;
                let lot = temps
                    .first_mut()
                    .ok_or_else(|| Trap::invalid("object has no temps".into()))?;
                *lot = match *lot {
                    0 | 90..=92 => 0,
                    93..=98 => 1,
                    number => match zoning.get(&number) {
                        Some(1) => 0,
                        Some(2) => 1,
                        // A lot missing from the table reads as zone 0.
                        _ => -1,
                    },
                };
                Ok(true)
            }
            10 => {
                self.world.fires.push(self.me);
                Ok(true)
            }
            11 => {
                let me = self.me;
                if let Some(place) = self.world.fires.iter().position(|&id| id == me) {
                    self.world.fires.remove(place);
                }
                Ok(true)
            }
            2 => {
                self.set_action_icon()?;
                Ok(true)
            }
            12 => {
                let depth = self.tile_depth()?;
                *self
                    .me_mut()?
                    .temps
                    .first_mut()
                    .ok_or_else(|| Trap::invalid("object has no temps".into()))? = depth;
                Ok(true)
            }
            14 => {
                // `0x44fe22..0x44fe37`: write `temp[0]` (`object +0x3a`) into
                // global 31 (`0x1f`) via `0x46d9c4`, then take the true branch.
                let value = *self
                    .me()?
                    .temps
                    .first()
                    .ok_or_else(|| Trap::invalid("object has no temps".into()))?;
                *self
                    .world
                    .globals
                    .get_mut(31)
                    .ok_or_else(|| Trap::invalid("world has no global 31".into()))? = value;
                Ok(true)
            }
            15 => {
                self.copy_temp_to_person()?;
                Ok(true)
            }
            43 => {
                self.restore_magic_history();
                Ok(true)
            }
            42 => {
                self.select_portrait_of()?;
                Ok(true)
            }
            4 => self.join_family(),
            6 => self.leave_family(),
            18 => {
                self.controlled_family_head_object()?;
                Ok(true)
            }
            26 => {
                self.controlled_family_info()?;
                Ok(true)
            }
            21 => {
                self.restore_saved_state()?;
                Ok(true)
            }
            19 => {
                self.bring_back(COMPANION)?;
                Ok(true)
            }
            20 => {
                self.bring_back(trip::HOMEBOUND_COMPANION_KIND)?;
                Ok(true)
            }
            17 => {
                self.request_trip_from_temps()?;
                Ok(true)
            }
            22 => Err(Trap::native(
                0x2a,
                "Generic Sims Call 22 (routine 7's entry)",
            )),
            // The table at 0x45143a sends routine 7 to 0x45141f too, and so
            // does the unsigned bound check (`cmp 0x2b; ja` at 0x44f7c6)
            // for any number past 43 or below 0.
            7 | 44.. | ..0 => Err(Trap::native(
                0x2a,
                "Generic Sims Call 7, past 43 or negative (0x45141f)",
            )),
            // 0x45143a sends routine 41 straight to the exit (0x44f7f0).
            41 => Ok(true),
            13 => {
                self.release_stack_object()?;
                Ok(true)
            }
            16 => {
                self.next_body()?;
                Ok(true)
            }
            33 => self.join_family_in_temp(),
            37 => {
                // 0x4511a2..0x4511ff: the stack object is cast to a person,
                // and that is all.
                self.stack_person()?;
                Ok(true)
            }
            38 => self.read_number_string(),
            23 => {
                self.read_arrival_clock()?;
                Ok(true)
            }
            24 => {
                self.change_outfit()?;
                Ok(true)
            }
            29 => {
                self.change_stack_outfit()?;
                Ok(true)
            }
            30 => {
                self.current_outfit()?;
                Ok(true)
            }
            31 => {
                self.outfit_count()?;
                Ok(true)
            }
            32 => {
                self.bring_missing_family_members()?;
                Ok(true)
            }
            25 => {
                if self.me()?.person.is_none() {
                    return Err(Trap::native(0x1c, "object is not a person"));
                }
                crate::people::save_to_record(self.world, self.me)?;
                Ok(true)
            }
            // Presentation only (`0x44fb41` → `0x4fc3ca`): signal the shell to
            // dismiss `cWinPictureSplashDialog` without mutating `World`.
            3 => {
                if let Some(effects) = self.ui_effects {
                    effects
                        .borrow_mut()
                        .push(crate::UiEffectEvent::DismissTravelSplash);
                }
                Ok(true)
            }
            35 => {
                // `0x451142..0x4511a1`: casts caller to cXPerson (native error
                // `0x1c` if not a person) and records it in registry `+0x10c`
                // for Studio Town lot picker (Dialog kind 11, `0x441f94`) star-limo
                // detection.
                if self.me()?.person.is_none() {
                    return Err(Trap::native(0x1c, "object is not a person"));
                }
                if let Some(panels) = self.special_panels {
                    panels.borrow_mut().studio_caller = Some(self.me);
                }
                Ok(true)
            }
            routine => Err(Trap::unsupported(format!(
                "Generic Sims Call routine {routine}"
            ))),
        }
    }
}

impl Machine<'_, '_> {
    /// Routine 4 (0x44fbdd): the neighbor the stack object names, by its
    /// record's place plus one (0x4256f4), joins the active family (`game
    /// +0x10`, here the family global 9 names, or family 0 when global 9 is 0
    /// and family 0 is held in `world.families`; missing family 0 context fails
    /// loudly). No such record throws native error 0x37.
    ///
    /// If the record's family word (person data word 61, +0xee) is nonzero,
    /// the neighbor first leaves its current family (0x42601e,
    /// [`Self::leave_family`]); failing to leave takes the false branch.
    ///
    /// Then 0x425f66 adds the neighbor to the active family:
    ///
    /// 1. If the record's GUID is already a member (0x4101f2), fails (-1,
    ///    false branch).
    /// 2. Appends the GUID to the family's members (0x410849).
    /// 3. Works out who is a visitor again (0x42a2b4,
    ///    [`crate::person_factory::visitor_pass`]).
    /// 4. Verifies membership (0x4101d0).
    /// 5. On the first live person in the person vector with that GUID
    ///    (0x44093d), writes family word 61 (+0x606) = family ID and clears
    ///    word 67 (+0x612) = 0.
    /// 6. On the neighbor record, writes word 61 (+0xee) = family ID and
    ///    clears word 67 (+0xfa) = 0.
    /// 7. Clears family flag bit 3 (`&= !8`, +0x138) and marks the family's
    ///    friend count stale (+0x124 = 1).
    /// 8. Broadcasts signal 0xe8 (control panel redraw, presentation only).
    fn join_family(&mut self) -> Result<bool, Trap> {
        let id = self.frame()?.stack_object;
        self.stack_record(id)?;
        let active_id = self.world.globals.get(9).copied().unwrap_or(0);
        if active_id == 0 {
            self.hold_family_zero(4)?;
        }
        self.join_family_with_id(id, active_id)
    }

    /// For a join into family 0 while global 9 is 0: the family the game
    /// holds (game +0x10) must be `world.families` family 0, whose roster
    /// the join then changes. Any held snapshot of it is dropped so that
    /// later calls and readers in this turn see the changed roster live.
    fn hold_family_zero(&mut self, routine: u8) -> Result<(), Trap> {
        let fam0 = self.world.families.iter().find(|f| f.id == 0);
        let holds_family_zero = fam0.is_some_and(|f| {
            self.active_family
                .is_none_or(|active| active == f.members.as_slice())
        });
        if !holds_family_zero {
            return Err(Trap::unsupported(format!(
                "Generic Sims Call {routine} with global 9 at 0: which family the game holds \
                 (game +0x10) is not kept"
            )));
        }
        self.active_family = None;
        Ok(())
    }

    /// Routine 33 (0x450f8a): routine 4 with the family temp 0 names
    /// (0x425d69: the first family in the neighborhood's order whose ID,
    /// +0x10c, is temp 0) in place of the active one. No such record
    /// throws native error 0x37 (0x450fbd), no such family takes the false
    /// branch (0x450fd3), and the rest is routine 4's from the leave on
    /// (0x450fd9, joining 0x450ffb).
    ///
    /// Temp 0 of 0 names family 0 of the neighborhood's list, which the
    /// loader always keeps in `world.families`. While global 9 is 0 that
    /// is also the family the game holds, as for routine 4; a held roster
    /// that differs from it fails loudly. The family is looked up first
    /// (0x450fc2 → 0x425d69, then 0x450fd3), so a world without family 0
    /// takes the false branch before the held family matters.
    fn join_family_in_temp(&mut self) -> Result<bool, Trap> {
        let id = self.frame()?.stack_object;
        self.stack_record(id)?;
        let family = *self
            .me()?
            .temps
            .first()
            .ok_or_else(|| Trap::invalid("object has no temps".into()))?;
        // 0x450fd3: no such family, false branch.
        if !self
            .world
            .families
            .iter()
            .any(|f| f.id == i32::from(family))
        {
            return Ok(false);
        }
        if family == 0 && self.world.globals.get(9).copied().unwrap_or(0) == 0 {
            self.hold_family_zero(33)?;
        }
        self.join_family_with_id(id, family)
    }

    /// The neighbor record the stack object names (0x4256f4), or native
    /// error 0x37.
    fn stack_record(&self, id: i16) -> Result<(), Trap> {
        match self.world.neighbors.get(id) {
            Some(_) => Ok(()),
            None => Err(Trap::native(0x37, "the stack object names no neighbor")),
        }
    }

    /// Routines 4 and 33 once the record is found: the neighbor of
    /// record `id` joins family `family_id`. See [`Self::join_family`].
    fn join_family_with_id(&mut self, id: i16, family_id: i16) -> Result<bool, Trap> {
        use sims_sim::neighbors::FAMILY;
        const UNSET_ON_JOIN: usize = 67;
        let active_id = family_id;
        let target_id = i32::from(family_id);
        if !self.world.families.iter().any(|f| f.id == target_id) {
            return Ok(false);
        }
        let (guid, current_family) = {
            let record = self
                .world
                .neighbors
                .get(id)
                .ok_or(Trap::native(0x37, "the stack object names no neighbor"))?;
            (record.guid, record.data[FAMILY])
        };
        if current_family != 0 && !self.leave_family()? {
            return Ok(false);
        }
        let Some(target_place) = self.world.families.iter().position(|f| f.id == target_id) else {
            return Ok(false);
        };
        if self.world.families[target_place].members.contains(&guid) {
            return Ok(false);
        }
        self.visitor_pass_can_run()?;
        self.world.families[target_place].members.push(guid);
        crate::person_factory::visitor_pass(self.program, self.world, self.active_family)?;
        if !self.world.families[target_place].members.contains(&guid) {
            return Ok(false);
        }
        let live = self.world.people.iter().copied().find(|person| {
            self.world
                .objects
                .get(person)
                .is_some_and(|o| o.person.is_some() && o.guid == guid)
        });
        if let Some(person) = live
            && let Some(data) = self
                .world
                .objects
                .get_mut(&person)
                .and_then(|o| o.person.as_mut())
        {
            if let Some(word) = data.data.get_mut(FAMILY) {
                *word = active_id;
            }
            if let Some(word) = data.data.get_mut(UNSET_ON_JOIN) {
                *word = 0;
            }
        }
        if let Some(record) = self.world.neighbors.get_mut(id) {
            record.data[FAMILY] = active_id;
            if let Some(word) = record.data.get_mut(UNSET_ON_JOIN) {
                *word = 0;
            }
        }
        if let Some(flags) = self.world.family_flags.get_mut(&target_id) {
            *flags &= !8;
        }
        self.world.families[target_place].stale = true;
        Ok(true)
    }

    /// The checks the visitor pass ([`crate::person_factory::visitor_pass`])
    /// makes before it changes anything, made just before a leave or join
    /// changes anything, so that one the pass would fail leaves no
    /// half-done leave or roster change behind. Neither changes global 9
    /// or drops a family, so a pass that got through the leave gets
    /// through the join.
    fn visitor_pass_can_run(&self) -> Result<(), Trap> {
        if !self
            .world
            .people
            .iter()
            .any(|id| self.world.objects.contains_key(id))
        {
            return Ok(());
        }
        let family = i32::from(self.world.globals.get(9).copied().unwrap_or(0));
        if family == 0 {
            if crate::person_factory::family_zero_members(self.active_family, self.world).is_none()
            {
                return Err(Trap::unsupported(
                    "0x42a2b4: the visitor pass with global 9 at 0: which family the game holds \
                     (game +0x10) is not kept"
                        .into(),
                ));
            }
        } else if !self.world.families.iter().any(|f| f.id == family) {
            return Err(Trap::invalid(format!(
                "global 9 names family {family}, which is gone"
            )));
        }
        Ok(())
    }

    /// Routine 6 (0x44fc53): the neighbor the stack object names, by its
    /// record's place plus one (0x4256f4), leaves its family (0x42601e).
    /// No such record throws native error 0x37.
    ///
    /// Before that the routine sends the interface's top window (+0x2c of
    /// the object `[[0x6e48bc]+0x48]` returns from its method 0x18,
    /// 0x4b4491) the Escape key ({3, 0x10, 0x1b, 0} to its method 0) if the
    /// window manager still holds it (0x5da49f). Verified in the 1.91 code
    /// at 0x44fc8b..0x44fcd5: the window is skipped when null (0x44fca3)
    /// or not in the manager's list (0x5da49f compares it with +0x1c0, then
    /// walks +0x34..+0x38 under the lock at +0x200), and the message is
    /// those four words to the window's virtual method 0. Kept as a scope
    /// boundary: the port does not model which window +0x2c names. Here no
    /// modal dialog is open while scripts run (see `dialog.rs`), so the key
    /// is taken to close nothing the simulation keeps; what a window's
    /// Escape handler does is the interface's and is not audited here.
    ///
    /// Then 0x42601e, which fails (-1, the false branch) when the record's
    /// family word (person data word 61, +0xee) is 0, when no family has
    /// that ID (the first in the neighborhood's order, +0x154, whose +0x10c
    /// matches), or when the record's GUID (+4, 0x5ed65e) is not one of the
    /// family's members (0x4101d0). Otherwise, in order:
    ///
    /// 1. The first person in the person vector (lot +0x84) whose type has
    ///    that GUID (0x44093d) gets family word 61 (+0x606) set to 0.
    /// 2. The record's word 61 becomes 0.
    /// 3. The first member with that GUID is taken out (0x410884).
    /// 4. Who is a visitor is worked out again (0x42a2b4,
    ///    [`crate::person_factory::visitor_pass`]).
    /// 5. The family's flag 8 (+0x138) is cleared (`0x4260bd`).
    /// 6. The family's friend count is out of date (+0x124 = 1).
    /// 7. Signal 0xe8 goes to the game's eight subscribers (0x40760d). Of
    ///    their handlers (0x41637f, 0x43c0e4, 0x44302e, 0x46d2c2, 0x47b22a,
    ///    0x4a82db, 0x4c3ea5, 0x4f65bf) only the interface's has a case for
    ///    it: it marks every part of the control panel for redrawing
    ///    (0x4f6820, 0x4ceceb), which is presentation.
    ///
    /// Then the true branch (0x451000).
    fn leave_family(&mut self) -> Result<bool, Trap> {
        use sims_sim::neighbors::FAMILY;
        let id = self.frame()?.stack_object;
        let record = self
            .world
            .neighbors
            .get(id)
            .ok_or_else(|| Trap::native(0x37, "the stack object names no neighbor"))?;
        let guid = record.guid;
        let family = i32::from(record.data[FAMILY]);
        if family == 0 {
            return Ok(false);
        }
        let Some(place) = self.world.families.iter().position(|f| f.id == family) else {
            return Ok(false);
        };
        let Some(member) = self.world.families[place]
            .members
            .iter()
            .position(|&m| m == guid)
        else {
            return Ok(false);
        };
        self.visitor_pass_can_run()?;
        let live = self.world.people.iter().copied().find(|person| {
            self.world
                .objects
                .get(person)
                .is_some_and(|o| o.person.is_some() && o.guid == guid)
        });
        if let Some(person) = live
            && let Some(data) = self
                .world
                .objects
                .get_mut(&person)
                .and_then(|o| o.person.as_mut())
            && let Some(word) = data.data.get_mut(FAMILY)
        {
            *word = 0;
        }
        if let Some(record) = self.world.neighbors.get_mut(id) {
            record.data[FAMILY] = 0;
        }
        let family_id = family;
        let family = &mut self.world.families[place];
        family.members.remove(member);
        crate::person_factory::visitor_pass(self.program, self.world, self.active_family)?;
        if let Some(flags) = self.world.family_flags.get_mut(&family_id) {
            *flags &= !8;
        }
        self.world.families[place].stale = true;
        Ok(true)
    }

    /// Resolves `(family_id, first_member_guid)` for the active/controlled
    /// family (`game +0x10`), returning `Ok((family_id, None))` when
    /// `0x4e97dc(0)` returns -1 (empty member list or member 0 not in the
    /// portrait table `0x4e9753`).
    fn controlled_family_first_member(&self, routine: u16) -> Result<(i16, Option<u32>), Trap> {
        let family_id = self.world.globals.get(9).copied().unwrap_or(0);
        let first_guid = if family_id == 0 {
            let Some(members) =
                crate::person_factory::family_zero_members(self.active_family, self.world)
            else {
                return Err(Trap::unsupported(format!(
                    "Generic Sims Call {routine} with global 9 at 0: which family the game holds \
                     (game +0x10) is not kept"
                )));
            };
            members.first().copied()
        } else {
            let family = self
                .world
                .families
                .iter()
                .find(|f| f.id == i32::from(family_id))
                .ok_or_else(|| {
                    Trap::invalid(format!("global 9 names family {family_id}, which is gone"))
                })?;
            family.members.first().copied()
        };
        let Some(guid) = first_guid else {
            return Ok((family_id, None));
        };
        if !self.in_portrait_table(guid)? {
            return Ok((family_id, None));
        }
        Ok((family_id, Some(guid)))
    }

    /// Routine 42 (0x4513a0): select the person temp 0 names, as a press
    /// on its portrait does. Temp 0 of 0, an ID that names no object, or
    /// an object that is not a person (the cast at 0x4513e0) does
    /// nothing. Otherwise the person's type (0x4572af) is looked up in
    /// the portrait table (0x4e9784), and 0x4e989b selects that type's
    /// first Sim on the lot; a type missing from the table gives index
    /// -1, which names no type (0x4e8c35), and deselects whoever is
    /// selected. The routine always takes the true branch.
    fn select_portrait_of(&mut self) -> Result<(), Trap> {
        let id = *self
            .me()?
            .temps
            .first()
            .ok_or_else(|| Trap::invalid("object has no temps".into()))?;
        let Some(guid) = u16::try_from(id)
            .ok()
            .filter(|&id| id != 0)
            .and_then(|id| self.world.objects.get(&id))
            .filter(|object| object.person.is_some())
            .map(|object| object.guid)
        else {
            return Ok(());
        };
        let interpreter = self.interpreter();
        let applied = if self.in_portrait_table(guid)? {
            interpreter
                .select_first_of_type_applied(self.world, guid)
                .map_err(|fault| fault.trap)?
        } else {
            interpreter
                .select(self.world, None)
                .map_err(|fault| fault.trap)?;
            Some(None)
        };
        if let (Some(chosen), Some(coop)) = (applied, self.coop) {
            let stack_object = self.frame().map_or(0, |f| f.stack_object);
            coop.borrow_mut().write_global_3(
                self.world,
                self.me,
                stack_object,
                chosen.map_or(0, |id| id as i16),
            );
        }
        Ok(())
    }

    /// First on-lot person in `world.people` whose GUID matches `guid` (`0x4e9608`).
    fn first_on_lot_person(&self, guid: u32) -> Option<u16> {
        self.world
            .people
            .iter()
            .copied()
            .find(|id| self.world.objects.get(id).is_some_and(|o| o.guid == guid))
    }

    /// Routine 18 (0x4506fb): writes the controlled family's first member's
    /// on-lot object ID (`0x4e97dc(0)` -> `0x4e9608`), or -1 if absent, into
    /// temp 0. Leaves temp 0 untouched when `0x4e97dc(0)` returns -1.
    fn controlled_family_head_object(&mut self) -> Result<(), Trap> {
        let (_, Some(guid)) = self.controlled_family_first_member(18)? else {
            return Ok(());
        };
        let result = self.first_on_lot_person(guid).map_or(-1, |id| id as i16);
        *self
            .me_mut()?
            .temps
            .first_mut()
            .ok_or_else(|| Trap::invalid("object has no temps".into()))? = result;
        Ok(())
    }

    /// Routine 26 (0x450732): writes the active/controlled family (`game +0x10`)
    /// into temps 0 and 1 when `0x4e97dc(0) != -1` (the family has a first
    /// member whose GUID is in the portrait table `0x4e9753`).
    fn controlled_family_info(&mut self) -> Result<(), Trap> {
        let (family_id, Some(guid)) = self.controlled_family_first_member(26)? else {
            return Ok(());
        };
        let (temp0, temp1) = if family_id == 0 {
            let person_id = self.first_on_lot_person(guid).ok_or_else(|| {
                Trap::unsupported(format!(
                    "Generic Sims Call 26 (0x450764): active family 0's first member \
                     0x{guid:08X} is not on the lot, where the original dereferences null"
                ))
            })?;
            (person_id as i16, 0)
        } else {
            (family_id, 1)
        };
        let temps = &mut self.me_mut()?.temps;
        if temps.len() < 2 {
            return Err(Trap::invalid(format!(
                "object has {} temps, need at least 2",
                temps.len()
            )));
        }
        temps[0] = temp0;
        temps[1] = temp1;
        Ok(())
    }

    /// Routine 2 (0x44fb51 to 0x44fbd8).
    fn set_action_icon(&mut self) -> Result<(), Trap> {
        let stack_object = self.frame()?.stack_object;
        if stack_object <= 0 || !self.world.objects.contains_key(&(stack_object as u16)) {
            return Err(Trap::native(0xa, "the stack object is not on the lot"));
        }
        let action = &mut self
            .me_mut()?
            .person
            .as_mut()
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?
            .active;
        if action.uid != 0 {
            action.icon = stack_object;
        }
        Ok(())
    }

    /// Routine 12's value (0x44fd4b): minus the sum of the stack object's
    /// tile coordinates as the view's rotation turns them.
    fn tile_depth(&self) -> Result<i16, Trap> {
        let target = self.frame()?.stack_object;
        let object = u16::try_from(target)
            .ok()
            .filter(|&id| id > 0)
            .and_then(|id| self.world.objects.get(&id))
            .ok_or_else(|| Trap::native(0xa, "Generic Sims Call 12 has no stack object"))?;
        let [x, y, _] = World::tile(object.position);
        let [x, y] = turn_tile([x, y], self.effective_view_rotation())?;
        Ok((i16::from(x) + i16::from(y)).wrapping_neg())
    }
}

/// Whether two actions are the same, the attenuation by its bits, so that a
/// NaN attenuation a broadcast did not touch still counts as unchanged.
fn same_action(
    a: &sims_formats::saved_objects::Interaction,
    b: &sims_formats::saved_objects::Interaction,
) -> bool {
    let sims_formats::saved_objects::Interaction {
        join,
        uid,
        caller,
        target,
        icon,
        table_index,
        args,
        priority,
        action,
        attenuation,
        flags,
    } = a;
    *join == b.join
        && *uid == b.uid
        && *caller == b.caller
        && *target == b.target
        && *icon == b.icon
        && *table_index == b.table_index
        && *args == b.args
        && *priority == b.priority
        && *action == b.action
        && attenuation.to_bits() == b.attenuation.to_bits()
        && *flags == b.flags
}

impl Machine<'_, '_> {
    /// Routine 13 (0x44fdd6..0x44fe1d): the stack object, which must be in
    /// the lot's object table (native error 0xa otherwise, 0x44fe0b), is
    /// let go of by every person on the lot but itself (0x444306,
    /// [`crate::Interpreter::drop_references`]), and the routine takes the
    /// true branch.
    ///
    /// When the running object is a person that would end or reset its
    /// own running action (it uses the object, or its running action
    /// names it as target or icon: 0x45e814, 0x45ec3d), the port fails
    /// loudly: the original goes on in the thread that reset, which the
    /// port's frames do not model. A cancel that deletes the running
    /// object fails loudly too. A running person an outer broadcast is
    /// already letting go of (its re-entry guard, [`Machine::letting_go`])
    /// is skipped by this broadcast, so that check does not apply to it.
    fn release_stack_object(&mut self) -> Result<(), Trap> {
        let stack = self.frame()?.stack_object;
        let target = u16::try_from(stack)
            .ok()
            .filter(|&id| id > 0 && self.world.objects.contains_key(&id))
            .ok_or_else(|| Trap::native(0xa, "the stack object is not on the lot"))?;
        let t = target as i16;
        let me = self.me;
        let skipped = self
            .letting_go
            .is_some_and(|busy| busy.borrow().contains(&me));
        if me != target
            && !skipped
            && let Some(person) = self.me()?.person.as_ref()
            && (person.object_uses.iter().any(|u| u.target == t)
                || person.active.target == t
                || person.active.icon == t)
        {
            return Err(Trap::unsupported(format!(
                "Generic Sims Call 13: running person {me} lets go of object {target}, which \
                 ends or resets its own running action mid-tree (0x45e814, 0x45ec3d)"
            )));
        }
        // The running person's action before the broadcast: a cancel the
        // broadcast runs (a nested tree, or another person's) may still end
        // or replace it, which this frame cannot carry on from.
        let active = self.me()?.person.as_ref().map(|p| p.active.clone());
        self.interpreter()
            .drop_references(self.world, target)
            .map_err(|fault| fault.unsupported_in("Generic Sims Call 13 (0x444306)"))?;
        let Some(after) = self.world.objects.get(&me) else {
            return Err(Trap::unsupported(format!(
                "Generic Sims Call 13: a cancel deleted the running object {me}"
            )));
        };
        let unchanged = match (after.person.as_ref().map(|p| &p.active), active.as_ref()) {
            (Some(after), Some(before)) => same_action(after, before),
            (None, None) => true,
            _ => false,
        };
        if !unchanged {
            return Err(Trap::unsupported(format!(
                "Generic Sims Call 13: letting go of object {target} ended or replaced running \
                 person {me}'s action mid-tree (0x45e814, 0x45ec3d)"
            )));
        }
        Ok(())
    }

    /// Routine 38 (0x451204..0x4512fa): read numbers from a string. Temp 0
    /// names a string table of the running code's file and temp 1 the
    /// place, from 0, of the string read. Temp 0 becomes 0 first; if it was 0
    /// already the routine takes the true branch there (0x45121f).
    ///
    /// Otherwise the table is loaded (0x47028b) and string temp 1 + 1, a
    /// 16-bit sum, is read (0x4704fa: 1 to the table's length, or null;
    /// an empty or missing table has length 0, 0x46fae6). With no string
    /// temp 0 becomes -1 and the routine takes the false branch
    /// (0x451261..0x451276).
    ///
    /// Otherwise each run of ASCII digits, up to seven, is read as a
    /// decimal number (a 32-bit sum that wraps) into temps 1 onwards,
    /// kept to its low 16 bits, and the character after a run, or a
    /// character that starts none, is skipped (0x4512a8..0x4512e2). Temp 0
    /// becomes the count of numbers (0x4512f2) and the routine takes the
    /// true branch.
    fn read_number_string(&mut self) -> Result<bool, Trap> {
        const MOST: usize = 7;
        let (table, before) = match self.me()?.temps[..] {
            [table, before, ..] => (table, before),
            _ => return Err(Trap::invalid("object has fewer than two temps".into())),
        };
        if self.me()?.temps.len() < MOST + 1 {
            return Err(Trap::invalid(format!(
                "object has fewer than {} temps",
                MOST + 1
            )));
        }
        self.me_mut()?.temps[0] = 0;
        if table == 0 {
            return Ok(true);
        }
        let index = i32::from(before.wrapping_add(1));
        let string = self
            .string_table(table as u16, "Generic Sims Call 38's")?
            .and_then(|strings| {
                usize::try_from(index - 1)
                    .ok()
                    .and_then(|place| strings.get(place))
            })
            .cloned();
        let Some(string) = string else {
            self.me_mut()?.temps[0] = -1;
            return Ok(false);
        };
        let numbers = numbers_in(&crate::outfits::encode_cp1252(&string), MOST);
        let temps = &mut self.me_mut()?.temps;
        for (slot, number) in numbers.iter().enumerate() {
            temps[slot + 1] = *number;
        }
        temps[0] = numbers.len() as i16;
        Ok(true)
    }
}

/// Routine 38's scan (0x4512a8..0x4512e2): up to `most` runs of ASCII
/// digits, each a wrapping 32-bit decimal sum kept to its low 16 bits.
fn numbers_in(bytes: &[u8], most: usize) -> Vec<i16> {
    let mut numbers = Vec::new();
    let mut at = 0;
    while at < bytes.len() && bytes[at] != 0 && numbers.len() < most {
        if bytes[at].is_ascii_digit() {
            let mut sum: i32 = 0;
            while at < bytes.len() && bytes[at].is_ascii_digit() {
                sum = sum
                    .wrapping_mul(10)
                    .wrapping_add(i32::from(bytes[at] - b'0'));
                at += 1;
            }
            numbers.push(sum as i16);
        }
        if at < bytes.len() && bytes[at] != 0 {
            at += 1;
        }
    }
    numbers
}

/// A tile's coordinates as the house view at `rotation` sees them
/// (0x434f58): the table at 0x6de86c that 0x407704 builds, 64 by 64 for
/// each of rotations 1 to 3 (12,288 entries, every one written by
/// 0x40770e..0x4077a4); rotation 0 leaves them.
///
/// The original indexes the table with `((rotation - 1) * 64 + x) * 64 +
/// y` from the signed bytes, unchecked. A coordinate outside 0 to 63
/// whose index still falls in the table reads another rotation's or
/// tile's entry, which is that tile turned by that rotation; an index
/// outside the table reads other memory, which fails loudly.
pub(crate) fn turn_tile([x, y]: [i8; 2], rotation: u8) -> Result<[i8; 2], Trap> {
    if rotation == 0 {
        return Ok([x, y]);
    }
    if !(1..=3).contains(&rotation) {
        return Err(Trap::invalid(format!("the view's rotation {rotation}")));
    }
    let index = ((i32::from(rotation) - 1) * 64 + i32::from(x)) * 64 + i32::from(y);
    if !(0..3 * 64 * 64).contains(&index) {
        return Err(Trap::unsupported(format!(
            "turning tile ({x}, {y}) by the view's rotation {rotation} (0x434f58) reads outside \
             its table, which is not ported"
        )));
    }
    // In range, the entry is that of tile (index / 64 % 64, index % 64)
    // at rotation index / 4096 + 1.
    let (x, y) = ((index / 64 % 64) as i8, (index % 64) as i8);
    match index / 4096 + 1 {
        1 => Ok([63 - y, x]),
        2 => Ok([63 - x, 63 - y]),
        _ => Ok([y, 63 - x]),
    }
}

/// Person data words routine 15 sets (person +0x61c, +0x61e).
const COPIED: usize = 72;
const CLEARED: usize = 73;

impl Machine<'_, '_> {
    /// Routine 15 (0x44fe3c). The footprint is worked out before anything
    /// changes, from the person's data words as they will be, so that a
    /// footprint that is not ported leaves the person as it was.
    fn copy_temp_to_person(&mut self) -> Result<(), Trap> {
        let me = self.me;
        let object = self.me()?;
        let temp = *object
            .temps
            .first()
            .ok_or_else(|| Trap::invalid("object has no temps".into()))?;
        let mut data = object
            .person
            .as_ref()
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?
            .data
            .clone();
        for (word, value) in [(COPIED, temp), (CLEARED, 0)] {
            *data
                .get_mut(word)
                .ok_or_else(|| Trap::invalid(format!("a person has no data word {word}")))? = value;
        }
        let footprint = if temp == 0 {
            Some(
                self.interpreter()
                    .standing_footprint(self.world, me, Some(&data))?,
            )
        } else {
            None
        };
        let object = self.me_mut()?;
        if let Some(footprint) = footprint {
            object.footprint = footprint;
        }
        if let Some(person) = object.person.as_mut() {
            person.data = data;
        }
        Ok(())
    }
}

/// The type of the object that keeps a lot's magic state.
const MAGIC_CONTROLLER: u32 = 0xb6c9_0029;

impl Machine<'_, '_> {
    fn restore_magic_history(&mut self) {
        let world = &mut *self.world;
        let Some(history) = &world.magic_history else {
            return;
        };
        let (family, lot) = (world.globals[9], world.globals[10]);
        if family == 0 || history.family == 0 || i32::from(family) != history.family {
            return;
        }
        if lot != 0 && self.program.zoning.get(&lot) != Some(&1) {
            return;
        }
        let values = history.values;
        let objects = &world.objects;
        let instances = world.instances.entry(MAGIC_CONTROLLER).or_insert_with(|| {
            objects
                .iter()
                .filter(|(_, object)| object.guid == MAGIC_CONTROLLER)
                .map(|(&id, _)| id)
                .collect()
        });
        let Some(controller) = instances.first().and_then(|id| world.objects.get_mut(id)) else {
            return;
        };
        for (attribute, value) in controller.attributes.iter_mut().zip(values) {
            *attribute = (*attribute).max(value);
        }
    }
}

/// The inventory token kind routine 21 restores from.
const SAVED_STATE: i32 = trip::SAVED_STATE_KIND;

/// The inventory token kind routine 19 reads: the GUID of a person who
/// travels with the token's owner.
const COMPANION: i32 = trip::OUTBOUND_COMPANION_KIND;

/// Definition word 9, the object's type, and the type a person has.
const TYPE: usize = 9;
const PERSON_TYPE: i16 = 2;

impl Machine<'_, '_> {
    /// The person whose object ID is in the running object's temp 0
    /// (+0x3a), and that person's neighbor ID (person data word 31,
    /// +0x5ca), as routines 19 and 21 read them. An ID that names no
    /// object, or an object that is not a person, is native error 0x1c
    /// (the casts at 0x4507bb and 0x4509be).
    fn temp_0_person(&self) -> Result<(u16, i16), Trap> {
        let temp = *self
            .me()?
            .temps
            .first()
            .ok_or_else(|| Trap::invalid("object has no temps".into()))?;
        let not_person = || Trap::native(0x1c, "object is not a person");
        let person = u16::try_from(temp)
            .ok()
            .filter(|&id| id > 0)
            .filter(|id| {
                self.world
                    .objects
                    .get(id)
                    .is_some_and(|object| object.person.is_some())
            })
            .ok_or_else(not_person)?;
        let neighbor = self.world.objects[&person]
            .person
            .as_ref()
            .ok_or_else(not_person)?
            .data
            .get(31)
            .copied()
            .ok_or_else(|| Trap::invalid("a person has no data word 31".into()))?;
        Ok((person, neighbor))
    }

    /// Writes `value` into the running object's temp 0.
    fn set_temp_0(&mut self, value: i16) -> Result<(), Trap> {
        *self
            .me_mut()?
            .temps
            .first_mut()
            .ok_or_else(|| Trap::invalid("object has no temps".into()))? = value;
        Ok(())
    }

    /// Routines 19 (0x450787 to 0x450985) and 20 (0x45087d to 0x450985),
    /// which differ only in the token kind they read: 1, whom a traveler
    /// took along on the way out, or 3, whom it takes home.
    ///
    /// 1. The running object's temp 0 names a person ([`Self::temp_0_person`]),
    ///    and that person's neighbor inventory is found, or added empty
    ///    (0x42a8a1).
    /// 2. The first token of `kind`, any GUID, is found from the start
    ///    (0x41f69c). Its place is kept as a word; a negative one (none
    ///    found, or an index past 0x7fff that wraps negative) sets temp 0
    ///    to -1 and ends the routine there, with nothing erased and no
    ///    save (0x450cde). A place that wraps back to 0 or more names the
    ///    token there, whatever its kind.
    /// 3. The token's GUID names a person type ([`Self::person_of_type`]):
    ///    temp 0 becomes the object ID of the lot's first person of that
    ///    type, made if there is none, or -1 (0x45081c to 0x45086f).
    /// 4. One is taken from the token's count, and the token erased when
    ///    none is left (0x41f56b with 1).
    /// 5. The neighborhood is saved (0x4252cc). Here the neighborhood's
    ///    inventories are kept in the world and written when the lot is
    ///    saved, so the save is not modeled.
    ///
    /// The routine always ends with the true branch (0x44f7f0). Kind-1
    /// tokens are what Manage Inventory's operation 5 writes: the GUID of
    /// the neighbor a traveler takes along.
    fn bring_back(&mut self, kind: i32) -> Result<(), Trap> {
        let (_, neighbor) = self.temp_0_person()?;
        let inventory = self.inventory_slot(neighbor);
        let items = &self.world.neighbors.inventories[inventory].items;
        let place = trip::token_place(items, kind, 0);
        // A place of 0 or more is at or before the token's index, so it
        // is in the inventory (0x41f6fb reads it).
        if place < 0 {
            return self.set_temp_0(-1);
        }
        let guid = trip::read_token(items, place).guid;
        let companion = self.person_of_type(guid)?;
        self.set_temp_0(companion.map_or(-1, |id| id as i16))?;
        // 0x41f56b(place, 1), on the inventory as it is now: making the
        // companion ran its scripts.
        let inventory = self.inventory_slot(neighbor);
        trip::take_token(
            &mut self.world.neighbors.inventories[inventory].items,
            place,
            1,
        );
        Ok(())
    }

    /// Routine 17 (0x450660): the running object must be a person (the
    /// cast at 0x635abe throws error 0x1c). 0x45a22d runs with temps 0 to
    /// 3 ([`Self::request_trip`]); the request it records is left in
    /// [`World::trip_request`], which stands for the game's byte +0x1c
    /// +0xe1 and 0x4fc713's fields. When it records none (no neighbor
    /// record, or a mode other than 0 and 1) the request stays as it was.
    /// 0x4fc713 also ignores a request while one is pending (its byte
    /// +0x130), so the first request stands until the shell carries it out;
    /// a later call still writes its tokens.
    fn request_trip_from_temps(&mut self) -> Result<(), Trap> {
        let me = self.me()?;
        if me.person.is_none() {
            return Err(Trap::native(0x1c, "object is not a person"));
        }
        let temp = |index: usize| me.temps.get(index).copied().unwrap_or(0);
        let (house, hour, minute, mode) = (temp(0), temp(1), temp(2), temp(3));
        let asking = sims_sim::TripTail::running(me);
        if let Some(request) = self.request_trip(house, hour, minute, mode)? {
            match &mut self.world.trip_request {
                // The pending request stands; the inventories this call
                // wrote are the trip's to take back too.
                Some(pending) => {
                    for neighbor in request.saved {
                        if !pending.saved.contains(&neighbor) {
                            pending.saved.push(neighbor);
                        }
                    }
                }
                none => {
                    *none = Some(request);
                    // Asked from the tree this machine runs: its rest is
                    // the tail the trip home runs, if it is still there
                    // at the departure.
                    self.world.trip_request_tail = asking;
                }
            }
        }
        Ok(())
    }

    /// Routine 23 (0x450b2b to 0x450bfd): the running object must be a
    /// person (error 0x1c); its neighbor inventory is found, or added
    /// empty (0x42a8a1). The first kind-2 token of GUID 7 (0x41f69c) gives
    /// its count to temp 0 and is erased (0x41f56b with -1); then the
    /// first of GUID 8 gives its count to temp 1 and is erased. When
    /// either is missing the routine stops there. It always takes the true
    /// branch (0x44f7f0).
    ///
    /// A place past 0x7fff that wraps to another negative word reads the
    /// routine's own token (count 1, 0x450b87) and erases nothing.
    fn read_arrival_clock(&mut self) -> Result<(), Trap> {
        let me = self.me;
        let neighbor = trip::person_neighbor(self.world, me)
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?;
        let inventory = self.inventory_slot(neighbor);
        for (guid, temp) in [(trip::ARRIVAL_HOUR_GUID, 0), (trip::ARRIVAL_MINUTE_GUID, 1)] {
            let items = &self.world.neighbors.inventories[inventory].items;
            let place = trip::token_place(items, SAVED_STATE, guid);
            if place == -1 {
                return Ok(());
            }
            let count = trip::read_token(items, place).count as i16;
            *self
                .me_mut()?
                .temps
                .get_mut(temp)
                .ok_or_else(|| Trap::invalid(format!("object has no temp {temp}")))? = count;
            trip::take_token(
                &mut self.world.neighbors.inventories[inventory].items,
                place,
                -1,
            );
        }
        Ok(())
    }

    /// The lot's first person of the type `guid` names, made if there is
    /// none (routine 19, 0x450825 to 0x450866).
    ///
    /// - A type missing from the interface's table of person types
    ///   (0x4e9753 gives -1, [`Self::in_portrait_table`]) gives none, and
    ///   nothing is made.
    /// - Otherwise the lot's people are walked for the first of that type
    ///   (0x4e9608, [`Self::first_on_lot_person`]).
    /// - With none, the type's winning definition (0x43ac10) goes to the
    ///   object factory (0x440b2d, from 0x4e9719): a person, or for a
    ///   grouped or non-person definition the object it makes. The walk
    ///   then runs again, so a factory that made no person gives none.
    fn person_of_type(&mut self, guid: u32) -> Result<Option<u16>, Trap> {
        if !self.in_portrait_table(guid)? {
            return Ok(None);
        }
        if let Some(id) = self.first_on_lot_person(guid) {
            return Ok(Some(id));
        }
        if crate::interpreter::object_definition(self.catalog, self.world, guid).is_some() {
            let words = self.definition_words(guid)?;
            let interpreter = self.interpreter();
            let unsupported = |fault: crate::fault::Fault| {
                fault.unsupported_in(format!(
                    "making a person of type 0x{guid:08X} for Generic Sims Call 19 (0x4e9719)"
                ))
            };
            if words[TYPE] == PERSON_TYPE && words[crate::factory::word::GROUP] == 0 {
                interpreter
                    .try_create_person(self.world, guid)
                    .map_err(unsupported)?;
            } else {
                interpreter
                    .try_create(self.world, guid)
                    .map_err(unsupported)?;
            }
        }
        Ok(self.first_on_lot_person(guid))
    }

    /// Routine 21 (0x45098a to 0x450b26).
    ///
    /// 1. The running object's temp 0 (+0x3a) names a person. An ID that
    ///    names no object, or an object that is not a person, is native
    ///    error 0x1c (the cast at 0x4509be).
    /// 2. The person's neighbor inventory is the one with its neighbor ID
    ///    (person data word 31, +0x5ca); one is added, empty, when there
    ///    is none (0x42a8a1).
    /// 3. The tokens of kind 2 are counted (0x41f7a7), and the count cut
    ///    to a signed word. That many times: the first token of kind 2,
    ///    any GUID, is found from the start (0x41f69c, from place -1 each
    ///    time). Its GUID says where its count goes ([`trip::saved_field`]): a
    ///    motive takes the signed count as a float, a data word the count.
    ///    The token is then erased (0x41f56b with -1). A token whose GUID
    ///    names nothing is left where it is, so later passes find it
    ///    again and the tokens after it are not reached.
    ///
    /// The routine always ends with the true branch (0x44f7f0).
    ///
    /// The place found is kept as a word (0x41f6e1), and adding stops at
    /// 0x7fff tokens, but a loaded inventory can hold more. A token found
    /// past 0x7fff is read and erased through its place cut to a signed
    /// word:
    /// - -1 (index 65535 and every 65536 after) reads as nothing found,
    ///   and the pass ends;
    /// - any other negative place is past the end for the read (0x41f746
    ///   compares it unsigned), so the token keeps the values the routine
    ///   gave it before the search (kind 0, GUID 0, count 1, 0x450a1d to
    ///   0x450a23): motive 9 becomes 1, and nothing is erased (0x41f56b
    ///   also compares unsigned);
    /// - a place that wraps back to 0 or more reads, and erases, the
    ///   token there, whatever its kind.
    fn restore_saved_state(&mut self) -> Result<(), Trap> {
        let (person, neighbor) = self.temp_0_person()?;
        self.restore_saved_state_for(person, neighbor)
    }

    /// Restores and consumes kind-2 saved-state inventory tokens for `person`
    /// (neighbor ID `neighbor`), shared by routines 21 (`0x45098a`) and 32
    /// (`0x450d65..0x450ea2`).
    fn restore_saved_state_for(&mut self, person: u16, neighbor: i16) -> Result<(), Trap> {
        let inventory = self.inventory_slot(neighbor);
        let items = &self.world.neighbors.inventories[inventory].items;
        let passes = items.iter().filter(|item| item.kind == SAVED_STATE).count() as i16;
        for _ in 0..passes.max(0) {
            let items = &self.world.neighbors.inventories[inventory].items;
            let Some(index) = items.iter().position(|item| item.kind == SAVED_STATE) else {
                continue;
            };
            let place = (index as u16) as i16;
            if place == -1 {
                continue;
            }
            let token = usize::try_from(place).ok().and_then(|at| items.get(at));
            // A negative place reads nothing and leaves the routine's own
            // values: GUID 0, count 1 (0x450a1d to 0x450a23).
            let (guid, count) = token.map_or((0, 1), |token| (token.guid, token.count as i16));
            let Some(target) = trip::saved_field(guid) else {
                continue;
            };
            match target {
                SavedField::Motive(motive) => {
                    self.set_motive(person, motive, F32::from_f32(f32::from(count)))?;
                }
                SavedField::Word(word) => {
                    *self
                        .world
                        .objects
                        .get_mut(&person)
                        .and_then(|object| object.person.as_mut())
                        .and_then(|data| data.data.get_mut(word))
                        .ok_or_else(|| {
                            Trap::invalid(format!("a person has no data word {word}"))
                        })? = count;
                }
            }
            if let Ok(at) = usize::try_from(place) {
                self.world.neighbors.inventories[inventory].items.remove(at);
            }
        }
        Ok(())
    }

    /// Routine 32 (`0x450cf2`..`0x450f85`): ensures every member of the active
    /// family (`game +0x10`, global 9) is on the lot.
    ///
    /// For each member GUID in family order:
    /// 1. If a live person of that GUID is already in `world.people`
    ///    (`0x4e97dc` -> `0x4e9608`), skip it.
    /// 2. Otherwise create the person out of world (`0x4e9753` -> `0x4e9719` ->
    ///    `0x440b2d`), restore and consume its kind-2 saved-state tokens from
    ///    its neighbor inventory (`0x450d65`..`0x450ea2`), and spiral-search
    ///    (`0x4347f0`) near the running object's position `[x, y]` and level
    ///    with `empty = true`, `unmarked = true`, `same_room = true` first and
    ///    `same_room = false` on retry (`0x450f02`..`0x450f41`).
    /// 3. If a tile is found and `fits` (`vtable+0x54`, `0x450f50`) passes,
    ///    place the person (`vtable+0x88`, `0x45e4e9`: `put` + `note_room`)
    ///    and refresh its animator/word 64 (`vtable+0x74`, `0x45e519`).
    ///
    /// Always takes the true branch (`0x44f7f0`).
    fn bring_missing_family_members(&mut self) -> Result<(), Trap> {
        let active_id = self.world.globals.get(9).copied().unwrap_or(0);
        let members = if active_id == 0 {
            let Some(members) =
                crate::person_factory::family_zero_members(self.active_family, self.world)
            else {
                return Err(Trap::unsupported(
                    "Generic Sims Call 32 with global 9 at 0: which family the game holds \
                     (game +0x10) is not kept"
                        .into(),
                ));
            };
            members
        } else {
            let target_id = i32::from(active_id);
            self.world
                .families
                .iter()
                .find(|f| f.id == target_id)
                .map(|f| f.members.clone())
                .unwrap_or_default()
        };
        for guid in members {
            if self.first_on_lot_person(guid).is_some() {
                continue;
            }
            let Some(person) = self.person_of_type(guid)? else {
                return Err(Trap::unsupported(format!(
                    "Generic Sims Call 32 (0x450d56): member 0x{guid:08X} could not be created \
                     (native dereferences null at 0x450d65)"
                )));
            };
            let neighbor = self
                .world
                .objects
                .get(&person)
                .and_then(|o| o.person.as_ref())
                .and_then(|p| p.data.get(31).copied())
                .ok_or_else(|| Trap::invalid(format!("person {person} has no data word 31")))?;
            self.restore_saved_state_for(person, neighbor)?;

            let me_pos = self.me()?.position;
            let from = [me_pos[0], me_pos[1]];
            let level = me_pos[2];
            let interpreter = self.interpreter();
            let unsupported = |fault: crate::fault::Fault| {
                fault.unsupported_in("placing a returning family member in Generic Sims Call 32")
            };
            let same_room = Rules {
                same_room: true,
                empty: true,
                unmarked: true,
            };
            let mut found = interpreter
                .search(self.world, person, from, level, same_room)
                .map_err(unsupported)?;
            if found.is_none() {
                let any_room = Rules {
                    same_room: false,
                    ..same_room
                };
                found = interpreter
                    .search(self.world, person, from, level, any_room)
                    .map_err(unsupported)?;
            }
            if let Some(position) = found
                && interpreter
                    .fits(self.world, person, position, level)
                    .map_err(unsupported)?
            {
                interpreter
                    .put(
                        self.world,
                        person,
                        Place {
                            on_lot: on_lot(position),
                            position,
                            container: None,
                            slot: -1,
                            level,
                        },
                        true,
                    )
                    .map_err(unsupported)?;
                interpreter.note_room(self.world, person)?;
                interpreter.refresh_person(self.world, person)?;
            }
        }
        Ok(())
    }
}
