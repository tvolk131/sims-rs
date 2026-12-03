//! Portraits in dialogs: a Sim's portrait, a catalog entry's rendered portrait, and saved portrait files.

use super::*;

impl Machine<'_, '_> {
    /// The portrait an ordinary dialog's record shows, built as the
    /// record is made (0x4443ab, 0x435d8a, then 0x43601c), before it joins
    /// the registry. The icon mode is operand 7's bits 1 to 3 (0x436279):
    ///
    /// - mode 0 (0x436308): the type the dialog's text found, or else the
    ///   type the definition of the object the stack object names stands
    ///   for, when it is on the lot (a tile's group master's, 0x45728d).
    ///   The record's strings are formatted (0x44bf1a, from 0x436219) with
    ///   a place for a type (`[ebp-0x24]`), which mode 0 reads first
    ///   ([`Machine::dialog_text_type`]);
    /// - mode 2 (0x4362f4): the type of the neighbor record the stack
    ///   object names (0x425afe: 0x4256f4, record +8);
    /// - modes 1 and 4 to 7 show no person (the type stays 0 from
    ///   0x436271), and mode 3 shows a picture of the type's
    ///   (0x4362ca, 0x436362).
    ///
    /// A type that is a person (definition +0x12 is 2, 0x4575d2) has its
    /// entry in the interface's table of person types looked up by GUID
    /// (0x4572af, 0x4e9753), and 0x4e92a8 builds its first image when the
    /// entry has none: 0x4e8c5d draws the first person of that type on
    /// the lot (0x4e9608 walks the lot's people, +0x84). With none, it
    /// makes one (0x4e9652: the factory 0x440b2d, [`crate::Interpreter::create_person`]),
    /// finds it a tile from the house view's centre (0x4347f0 from
    /// 0x4a677c) and puts it there (virtual function 0x88), draws it,
    /// and removes it at once (0x44123f, [`crate::Interpreter::remove_now`]).
    /// The table holds every person type the catalog had when the game
    /// started (0x4e8b3d) plus every person type made while the game ran
    /// (`0x4265fd` → `0x4e8a3a`).
    ///
    /// Which entries have their image is kept in [`sims_sim::World::portraits`],
    /// which entries have slot 1's dirty byte (`+0x18`) set is kept in
    /// [`sims_sim::World::dirty_portraits`], and which writable files have had
    /// `BMP_` 2002 saved during this run (`0x4e938c` → `0x4e8d2e` → `0x4e9000`)
    /// is kept in [`sims_sim::World::saved_portraits`]. Only the dialog's
    /// builds are counted. The household's panel draws the family's portraits
    /// too, so a family member's type with nobody on the lot fails loudly
    /// whenever the dialog would otherwise create a temporary person.
    ///
    /// The put is [`crate::Interpreter::portrait_put_plan`]: the search from the
    /// house view's centre pick (an input, [`crate::Interpreter::view_centre`],
    /// bounds-checked and un-rotated as in `0x434891` and `0x43491c`) followed
    /// by [`crate::Interpreter::put_person`] when the tile is uniquely known or
    /// all reachable candidate tiles produce identical post-removal state.
    /// When the winning definition's file holds an embedded or persisted
    /// `BMP_` 2002 (`0x4e9338`, [`crate::program::LibraryData::has_portrait_bitmap`]
    /// / [`sims_sim::World::generated_portrait_2002`] /
    /// [`sims_sim::World::saved_portraits`]) or the character was made during
    /// the session (`Make New Character`), `dialog_portrait` delegates directly
    /// to the full `0x4e92a8` path ([`Machine::ui_effect_portrait_for_guid`]).
    /// When no tile is found from the given view centre (or from every interior
    /// start when no view centre is given), the temporary person is removed
    /// unput (`0x4e9706`) with its Init/RNG side effects kept and the portrait
    /// left uncached; it fails loudly only when placement depends on an
    /// unmodeled detail or an unknown view centre where some starts find a tile
    /// and others do not.
    ///
    /// The rest of the put, as 1.91 does it (0x433340): the portal mark
    /// `0x4330d7` runs only for a portal (the flag at `0x4335d1`), which a
    /// person never is, so no tile's portal bit is set (verified). When the
    /// position changes, `0x440385` sets byte +0x44 of the structure the
    /// object names at +0xdc (`0x4335ad..0x4335b4`), which asks `0x440397`
    /// to rebuild a draw-order list: the objects on that structure's list
    /// (+0x30, next at +0xe0) that `0x433087` accepts by position, for the
    /// camera rotation it reads from `[0x6e5528]` +0x84. Any object that
    /// moves sets it, not only a person. The port keeps no such list. Kept
    /// as a scope boundary: what else the rebuild touches is not audited.
    pub(crate) fn dialog_portrait(&mut self, operands: &[u8; 8]) -> Result<(), Trap> {
        let stack_object = self.frame()?.stack_object;
        let mode = (operands[7] >> 1) & 7;
        // The record's strings are formatted in every mode, before the
        // mode is read (0x436219 to 0x436265; mode 4 one more, 0x4362c0).
        let text_type = self.dialog_text_type(operands, mode)?;
        let guid = match mode {
            0 => match text_type {
                Some(guid) => guid,
                None => return Ok(()),
            },
            2 => match self.world.neighbors.get(stack_object) {
                Some(record) => record.guid,
                None => return Ok(()),
            },
            _ => return Ok(()),
        };
        if self.world.portraits.contains(&guid) {
            return Ok(());
        }
        // 0x43639e -> 0x4575d2: Dialog verifies the winning definition is a
        // person before calling 0x4e9753 / 0x4e92a8. When this GUID was made
        // during the session via Make New Character (registered in 0x6f2698
        // via 0xe0 -> 0x4e8add) OR its definition's IFF already holds an
        // embedded or persisted BMP_ 2002 (0x4e9338), run the full 0x4e92a8
        // portrait path (avoiding factory/CRT RNG draws on a clean slot with
        // embedded BMP_ 2002, and handling dirty-rebuild fallback to 0x4e9338).
        let is_person = crate::interpreter::object_definition(self.catalog, self.world, guid)
            .is_some()
            && self.definition_words(guid)?[TYPE] == PERSON_TYPE;
        if is_person
            && self.in_portrait_table(guid)?
            && (self.world.made_portrait_head.contains_key(&guid) || self.has_portrait_2002(guid))
        {
            return self.ui_effect_portrait_for_guid(guid, "a dialog's portrait");
        }
        if !self.listed_person_type(guid)? {
            return Ok(());
        }
        // 0x4e92e5 -> 0x4e92f2: a dirty slot runs 0x4e8c5d(index, 1, 0)
        // (save flag 0) before falling through to 0x4e9338 / 0x4e938c.
        if self.world.dirty_portraits.contains(&guid) {
            self.dialog_render_catalog_portrait(guid, false)?;
        }
        if self.world.portraits.contains(&guid) {
            return Ok(());
        }
        if self.has_portrait_2002(guid) {
            self.world.portraits.insert(guid);
            self.world.dirty_portraits.remove(&guid);
            return Ok(());
        }
        self.dialog_render_catalog_portrait(guid, true)?;
        Ok(())
    }

    /// Runs `0x4e8c5d(index, 1, save_bitmap)` on the catalog-person Dialog
    /// fallback path (no embedded `BMP_` 2002 yet): honors `0x4e8cc6`
    /// writability, `0x4e8d02` → `0x4e725f` `"HEAD"` binding checks when
    /// appearance/bone metadata is supplied, and `0x4e8d2e` → `0x4e9000`
    /// `BMP_` 2002 persistence before `remove_now`, while preserving the
    /// household and no-tile safety checks for synthetic tests.
    fn dialog_render_catalog_portrait(&mut self, guid: u32, save_bitmap: bool) -> Result<(), Trap> {
        let on_lot_id = self.world.people.iter().copied().find(|id| {
            self.world
                .objects
                .get(id)
                .is_some_and(|object| object.guid == guid)
        });
        if let Some(person_id) = on_lot_id {
            if self.has_portrait_render_metadata(self.world, guid) {
                let can_render = crate::primitives::ui_effect::can_render_person_portrait(
                    self.catalog,
                    self.program,
                    self.world,
                    person_id,
                    guid,
                    false,
                    "a dialog's portrait",
                )?
                .unwrap_or(false);
                if !can_render {
                    return Ok(());
                }
            }
            self.world.portraits.insert(guid);
            self.world.dirty_portraits.remove(&guid);
            if save_bitmap
                && self.is_portrait_file_writable(guid)
                && let Some(file_key) = self.portrait_file(guid)
            {
                self.world.generated_portrait_2002.insert(file_key);
                self.world.saved_portraits.insert(guid);
            }
            return Ok(());
        }
        // 0x4e8cc6 -> 0x4067b3 -> 0x4174dc: off-lot rendering only calls
        // 0x4e9652 when the winning definition's file is writable.
        if !self.is_portrait_file_writable(guid) {
            return Ok(());
        }
        let interpreter = self.interpreter();
        let unsupported = |fault| {
            Trap::unsupported(format!(
                "making a person of type 0x{guid:08X} for a dialog's portrait (0x4e9652): \
                 {fault}"
            ))
        };
        // On a copy of the lot and of the machine's cells (the sounds
        // the person's Init plays, the objects deleted), kept only when
        // the whole build is done: a build that fails leaves nothing
        // behind (the original removes the person on every path,
        // 0x4e8fdb, 0x4e9706).
        let mut copy = self.world.clone();
        let cells = crate::both_ways::Cells::of(&interpreter);
        let built = cells.on(&interpreter);
        let words = self.definition_words(guid)?;
        if words[crate::factory::word::TYPE] != 2 || words[crate::factory::word::GROUP] != 0 {
            // 0x440b6f checks OBJD group (`+0x14`) BEFORE person type (`+0x12`)
            // and before the pet expansion check (`0x440d63`): a grouped or
            // non-person definition runs the group/object factory, fails the
            // cXPerson cast at 0x4e96b7, and stays registered at 0x4e96c3.
            let _ = built.try_create(&mut copy, guid).map_err(unsupported)?;
            if !cells.same_refresh(&crate::both_ways::Cells::of(&interpreter)) {
                return Err(Trap::unsupported(format!(
                    "making an object of type 0x{guid:08X} for a dialog's portrait (0x4e9652) \
                     changed the refresh pending, which is not ported"
                )));
            }
            cells.keep(&interpreter, self.world, copy);
            return Ok(());
        }
        // 0x440d63 -> 0x440dd5 -> 0x4e969d: a pet disallowed by the installed
        // expansions mask is refused before any construction.
        if self.interpreter().is_refused_pet(self.world, guid) {
            return Ok(());
        }
        let Some(id) = built
            .try_create_person(&mut copy, guid)
            .map_err(unsupported)?
        else {
            // 0x4e969d: factory returned 0 (e.g. refused pet). Keep any side
            // effects, leave portrait uncached, return.
            if !cells.same_refresh(&crate::both_ways::Cells::of(&interpreter)) {
                return Err(Trap::unsupported(format!(
                    "making a person of type 0x{guid:08X} for a dialog's portrait (0x4e9652) \
                     changed the refresh pending, which is not ported"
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
            .portrait_put_plan(&mut copy, id, "a dialog's portrait")
            .map_err(|fault| fault.trap)?;
        let finish_at = |tile: Option<[i32; 2]>,
                         placed: bool,
                         mut lot: sims_sim::World,
                         run_cells: crate::both_ways::Cells|
         -> Result<(sims_sim::World, crate::both_ways::Cells), Trap> {
            let run = run_cells.on(&tail);
            if let Some(pos) = tile {
                run.put_person(&mut lot, id, pos, 1)?;
            }
            let can_render = if !placed {
                false
            } else if self.has_portrait_render_metadata(&lot, guid) {
                crate::primitives::ui_effect::can_render_person_portrait(
                    self.catalog,
                    self.program,
                    &mut lot,
                    id,
                    guid,
                    false,
                    "a dialog's portrait",
                )?
                .unwrap_or(false)
            } else {
                true
            };
            if placed && can_render {
                // 0x4e8d14 caches the portrait and clears dirty, and 0x4e8d2e ->
                // 0x4e9000 stages BMP_ 2002 BEFORE removing the temporary person.
                lot.portraits.insert(guid);
                lot.dirty_portraits.remove(&guid);
                if save_bitmap && let Some(file_key) = self.portrait_file(guid) {
                    lot.generated_portrait_2002.insert(file_key);
                    lot.saved_portraits.insert(guid);
                }
            }
            // Both normal completion (0x4e8fdb) and no-tile failure (0x4e9706)
            // remove the temporary person immediately and keep its Init/RNG side
            // effects.
            run.remove_now(&mut lot, id).map_err(unsupported)?;
            // The refresh pending is the caller's to keep, and a build
            // that changed it is not ported.
            if !run_cells.same_refresh(&crate::both_ways::Cells::of(&interpreter)) {
                return Err(Trap::unsupported(format!(
                    "making a person of type 0x{guid:08X} for a dialog's portrait (0x4e9652) \
                     changed the refresh pending, which is not ported"
                )));
            }
            Ok((lot, run_cells))
        };
        let (final_world, final_cells) = match plan {
            crate::placement::PortraitPutPlan::NoTile => finish_at(None, false, copy, cells)?,
            crate::placement::PortraitPutPlan::FastPlaced => finish_at(None, true, copy, cells)?,
            crate::placement::PortraitPutPlan::Exact(pos) => {
                finish_at(Some(pos), true, copy, cells)?
            }
            crate::placement::PortraitPutPlan::Candidates(positions) => {
                let first = finish_at(Some(positions[0]), true, copy.clone(), cells.copy())?;
                let first_lot = crate::both_ways::LotSnapshot::of(&first.0);
                for &pos in &positions[1..] {
                    let next = finish_at(Some(pos), true, copy.clone(), cells.copy())?;
                    if crate::both_ways::LotSnapshot::of(&next.0) != first_lot
                        || !first.1.same(&next.1)
                    {
                        return Err(Trap::unsupported(
                            "a dialog's portrait puts a person on a tile searched for from the \
                             house view's centre (0x4e96dd, 0x4347f0, 0x4a677c; \
                             `Lot::set_view_centre`), and with no view centre given the placement \
                             outcome depends on which tile the search picks"
                                .into(),
                        ));
                    }
                }
                first
            }
            crate::placement::PortraitPutPlan::Starts { starts, reason } => {
                let run_start = |from: [i32; 2]| -> Result<_, Trap> {
                    let mut lot = copy.clone();
                    let run_cells = cells.copy();
                    let tile = run_cells
                        .on(&tail)
                        .search(
                            &mut lot,
                            id,
                            from,
                            1,
                            crate::placement::PORTRAIT_SEARCH_RULES,
                        )
                        .map_err(|f| f.trap)?;
                    let (mut lot, run_cells) = finish_at(tile, tile.is_some(), lot, run_cells)?;
                    if !save_bitmap
                        && !lot.portraits.contains(&guid)
                        && self.has_portrait_2002_in(&lot, guid)
                    {
                        lot.portraits.insert(guid);
                        lot.dirty_portraits.remove(&guid);
                    }
                    Ok((lot, run_cells))
                };
                let first = run_start(starts[0])?;
                let first_lot = crate::both_ways::LotSnapshot::of(&first.0);
                for &from in &starts[1..] {
                    let Ok(next) = run_start(from) else {
                        return Err(Trap::unsupported(reason));
                    };
                    if crate::both_ways::LotSnapshot::of(&next.0) != first_lot
                        || !first.1.same(&next.1)
                    {
                        return Err(Trap::unsupported(reason));
                    }
                }
                first
            }
        };
        final_cells.keep(&interpreter, self.world, final_world);
        Ok(())
    }

    /// Whether a `BMP_` 2002 portrait was saved during play into the resource
    /// file holding `guid` (`0x4e904e..0x4e90ab`, `0x4e926a..0x4e9287`): each
    /// runtime-made character has its own dedicated `User%05d.iff`, while
    /// catalog definitions sharing a file share any `BMP_` 2002 written to it.
    pub(crate) fn file_has_saved_portrait(&self, guid: u32) -> bool {
        self.file_has_saved_portrait_in(self.world, guid)
    }

    pub(crate) fn file_has_saved_portrait_in(&self, world: &sims_sim::World, guid: u32) -> bool {
        if world.characters.made.contains_key(&guid) {
            return world.saved_portraits.contains(&guid);
        }
        self.catalog.object(guid).is_some_and(|entry| {
            world.saved_portraits.iter().any(|&saved| {
                !world.characters.made.contains_key(&saved)
                    && self
                        .catalog
                        .object(saved)
                        .is_some_and(|other| other.resource == entry.resource)
            })
        })
    }

    /// Whether type `guid` is in the interface's table of person types
    /// (0x4e9753, which gives its place, or -1): the table holds every
    /// person type the catalog had when the game started (0x4e8b3d, setting
    /// `[0x6f26a4] = 1` at `0x4e8a32`) plus every person type made while the
    /// game ran (`0x4265fd` calls `0x4e8a3a`, which appends new person types
    /// at `0x4e8add`).
    pub(crate) fn listed_person_type(&self, guid: u32) -> Result<bool, Trap> {
        Ok(
            crate::interpreter::object_definition(self.catalog, self.world, guid).is_some()
                && self.definition_words(guid)?[TYPE] == PERSON_TYPE,
        )
    }
}
