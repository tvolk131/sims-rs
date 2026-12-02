//! The Wall Cursor and refreshing the architecture after a change.

use super::*;

impl Interpreter<'_> {
    /// Creates the Build Mode `"Wall Cursor"` (`0x00000439`, type 9, off-lot)
    /// with `data[0] = mode` (`0x48b68b` / `0x48a66a`), matching native
    /// `cXWallCursor` construction (post-constructor, reset, `install_main`,
    /// and `Init`, leaving `registry_word = 0xffff` without running `turn` or
    /// `finish`).
    pub fn build_cursor_open(&self, world: &mut World, mode: i16) -> Result<WallCursor, Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        let id = (1..=i16::MAX as u16)
            .find(|id| !world.objects.contains_key(id))
            .ok_or_else(|| fail(0, Trap::unsupported("no unused object ID".into())))?;
        let mut machine = self.machine(world, id, 0, false);
        let words = machine
            .construct_tile_cursor(WALL_CURSOR_GUID, None)
            .map_err(|trap| fail(id, trap))?;
        machine
            .reset(words)
            .and_then(|_| machine.install_main())
            .map_err(|trap| fail(id, trap))?;
        self.init(world, id)?;
        if let Some(obj) = world.objects.get_mut(&id) {
            if let Some(w) = obj.data.get_mut(0) {
                *w = mode;
            }
            if let Some(w) = obj.data.get_mut(1) {
                *w = 0;
            }
        }
        Ok(WallCursor {
            id,
            mode,
            facing: 0,
            position: [-16, -16, 1],
            token: 0,
        })
    }

    /// Moves/updates `"Wall Cursor"` on the lot (`0x48b797` / `0x48a7e9`).
    pub fn build_cursor_move(
        &self,
        world: &mut World,
        cursor: &mut WallCursor,
        fine: [i32; 3],
        facing: Option<i16>,
        mode: Option<i16>,
    ) -> Result<(), Fault> {
        let Some(obj) = world
            .objects
            .get_mut(&cursor.id)
            .filter(|o| o.guid == WALL_CURSOR_GUID)
        else {
            return Ok(());
        };
        if let Some(m) = mode {
            cursor.mode = m;
            if let Some(w) = obj.data.get_mut(0) {
                *w = m;
            }
        }
        if let Some(f) = facing {
            let norm = f.rem_euclid(8);
            cursor.facing = norm;
            if let Some(w) = obj.data.get_mut(1) {
                *w = norm;
            }
        }
        // Place `"Wall Cursor"` at `fine` (unlinking from any previous tile first).
        let _ = self.take_off(world, cursor.id, false);
        let place = Place {
            on_lot: true,
            position: [fine[0], fine[1]],
            container: None,
            slot: -1,
            level: fine[2],
        };
        let _ = self.put(world, cursor.id, place, true);
        if let Some(obj) = world.objects.get(&cursor.id) {
            cursor.position = obj.position;
        }
        Ok(())
    }

    /// Hides `"Wall Cursor"` off-lot without deleting it (`0x48b781`, `0x48a8ae`).
    pub fn build_cursor_hide(
        &self,
        world: &mut World,
        cursor: &mut WallCursor,
    ) -> Result<(), Fault> {
        if world
            .objects
            .get(&cursor.id)
            .is_some_and(|o| o.guid == WALL_CURSOR_GUID)
        {
            let _ = self.take_off(world, cursor.id, false);
            if let Some(obj) = world.objects.get(&cursor.id) {
                cursor.position = obj.position;
            }
        }
        Ok(())
    }

    /// Deletes `"Wall Cursor"` (`0x48a6e5`).
    pub fn build_cursor_close(&self, world: &mut World, cursor: &WallCursor) -> Result<(), Fault> {
        if world
            .objects
            .get(&cursor.id)
            .is_some_and(|o| o.guid == WALL_CURSOR_GUID)
        {
            self.delete(world, cursor.id)?;
        }
        Ok(())
    }

    /// The object module's part of signal 0x85, which the raise, lower
    /// and level tools send once their edit is applied (0x491f5e,
    /// 0x48503a), and the terrain undo record once it is undone or redone
    /// (0x492204): the module (0x443045 -> 0x443499) runs virtual function
    /// 0x74 of every object in its list.
    ///
    /// A person's is [`Interpreter::refresh_person`] (0x45e519): its
    /// animator's position is unset and person word 64 says again whether
    /// it stands on a pool tile. An object's (0x433bb3) unsets the
    /// position of its animator (+0x120, 0x5893a9), which the port does not
    /// keep: an object is drawn where it is. A person with no animator
    /// entry has the one its load leaves ([`sims_sim::animator::LOADED`]).
    ///
    /// The grass tool keeps no terrain undo record and sends no 0x85, so
    /// an edit that changes no height runs none of this.
    pub(crate) fn heights_changed(&self, world: &mut World) -> Result<(), Fault> {
        for id in world.order.clone() {
            if !world.objects.get(&id).is_some_and(|o| o.person.is_some()) {
                continue;
            }
            world
                .animators
                .entry(id)
                .or_insert(sims_sim::animator::LOADED);
            self.refresh_person(world, id).map_err(|trap| Fault {
                object: id,
                at: None,
                trap,
            })?;
        }
        Ok(())
    }

    /// Recomputes rooms, room assignments, and room lighting after walls change
    /// (`0x48b5a4` → signal `0x91`).
    pub fn rebuild_architecture_rooms(&self, world: &mut World) -> Result<(), Fault> {
        world.rebuild_rooms().map_err(|e| Fault {
            object: 0,
            at: None,
            trap: Trap::invalid(e.to_string()),
        })?;
        self.assign_rooms(world)?;
        self.update_rooms(world, 0)?;
        Ok(())
    }
}
