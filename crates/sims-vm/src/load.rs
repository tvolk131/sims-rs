//! The load steps that run scripts. `docs/roadmap.md` lists every step of
//! the original's lot load in order; the ones that only change state live
//! in `sims_sim::load` and `sims_sim::rooms`.

use crate::fault::{Fault, Trap};
use crate::interpreter::Interpreter;
use crate::program::{Callback, Tree};
use sims_formats::lot::{ObjectType, ObjectTypes};
use sims_sim::World;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

/// The two indicator objects the original keeps on every lot: the marker
/// over the selected Sim and the one over a date (0x445e4a).
pub const INDICATORS: [u32; 2] = [0x2f72_6fff, 0x0baa_71c5];

/// Definition word 42: nonzero for an object the lot has one of, wherever
/// its tiles are. With type 7 or 12 (word 9) that makes a lot-wide
/// controller.
const GLOBAL_WORD: usize = 42;

/// Global 27: the area of the lot's indoor rooms, in tiles.
const INDOOR_AREA: usize = 27;

/// Data word 29: the room an object stands in.
const ROOM: usize = 29;

/// What [`Interpreter::assign_rooms`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Roomed {
    /// The objects whose room word changed in the first pass, in
    /// registration order: the ID, the old room and the new one.
    pub moved: Vec<(u16, i16, i16)>,
    /// The objects whose function 7 tree ran in the second pass, in the
    /// order they ran.
    pub asked: Vec<u16>,
}

/// What [`Interpreter::reconcile_controllers`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reconciled {
    /// The IDs of the controllers created, in creation order.
    pub created: Vec<u16>,
    /// The IDs of the duplicates removed, in removal order.
    pub removed: Vec<u16>,
}

impl Interpreter<'_> {
    /// Creates the two indicator objects through the factory and hides
    /// them (0x445e4a). The original does this at the end of every load,
    /// so a lot the game holds always has them. Their IDs go to
    /// [`World::indicators`] and are returned.
    ///
    /// The first of the two is put over a Sim when the Sim is selected
    /// (`selection.rs`).
    pub fn create_indicators(&self, world: &mut World) -> Result<[u16; 2], Fault> {
        let mut ids = [0; 2];
        for (id, guid) in ids.iter_mut().zip(INDICATORS) {
            *id = self.create(world, guid)?;
            if let Some(object) = world.objects.get_mut(id) {
                // Hidden: flag 0x4000 of data word 8.
                object.data[8] |= 0x4000;
            }
        }
        world.indicators = ids;
        Ok(ids)
    }

    /// Creates the two indicator objects unless the lot has them
    /// (0x445e4a): the original looks only at the first of the two
    /// references it keeps. Returns the IDs if it created them.
    ///
    /// The original calls this when a load has visited every object (load
    /// step 14), again when the loaded house is announced (step 16), and
    /// when an object comes onto the lot from outside. In a trace of the
    /// original loading the Goth house the indicators are made in the
    /// middle of step 13, and the calls of steps 14 and 16 change nothing.
    pub fn ensure_indicators(&self, world: &mut World) -> Result<Option<[u16; 2]>, Fault> {
        if world.indicators[0] != 0 {
            return Ok(None);
        }
        self.create_indicators(world).map(Some)
    }

    /// Resizes the lot the game is holding to the size the house asks for
    /// in global 23, where 0 means the full 64 tiles (0x415e20). Call it
    /// after the house's simulator state is read and the context applied,
    /// and before anything else of the house is read.
    ///
    /// A resize rebuilds the lot's rooms, and the object registry answers
    /// that by creating every lot-wide controller the lot lacks
    /// ([`Interpreter::reconcile_controllers`]). Returns what that did. A
    /// lot that already has the size, or a request below 4 tiles, changes
    /// nothing and creates nothing.
    ///
    /// Checked against the 1.91 code: 0x415e20 does nothing for a size
    /// below 4 or equal to the lot's (architecture `+0x10`). Otherwise it
    /// resizes the architecture (0x4778fc, [`World::resize_architecture`]:
    /// a shrink clears the smaller lot's two far edges on both levels, and
    /// any change generates the lawn again from seed 0), deletes the
    /// objects the smaller lot leaves at its far edge (0x442866,
    /// `resize_deletes`), rebuilds the rooms (0x479d9a with 0,
    /// [`World::rebuild_rooms`]), runs the room update for the levels
    /// that were waiting before (0x467094, which the rebuild leaves as it
    /// was; [`Interpreter::update_pending_rooms`], which writes global 27,
    /// the lot's indoor area, and does nothing when no level waits) and
    /// sends event 0x105 with the size (not modeled).
    ///
    /// A lot with arrays in [`World::arrays`] is resized and its rooms
    /// rebuilt from them, growing or shrinking. A bare lot, one with no
    /// arrays, stands for the lot the original holds before a house's
    /// arrays are read, which is not modeled: only its size is set, and as
    /// it has no indoor room, global 27 becomes 0. Its rooms are not
    /// built, because there are no arrays to work them out from:
    /// [`World::rooms`] stays as it was until the load works the rooms out
    /// from the house's walls. In a trace of the original the lot has two
    /// rooms after this step, one for each level. No script that runs
    /// before the load's own rebuild reads a room. The bare-lot case was
    /// ported from the old prototype's `prepare_cleared_inner`
    /// (legacy-final:crates/sims-content/src/house_startup.rs), which
    /// reproduced a capture of the original at the end of this step.
    ///
    /// Not ported, and failing with the lot unchanged: a lot with objects
    /// on it (a lot with an object 0x442866 would delete fails first,
    /// naming that object; that also catches an object whose first
    /// coordinate is negative but whose tile byte wraps past the new
    /// edge), a size past the arrays' 64 tiles (the architecture then
    /// makes every array again, 0x477c08), a lot with arrays that lacks
    /// one the resize writes, and a room rebuild or update that fails. A
    /// controller whose creation fails also puts the lot back as it was
    /// before the resize, with every cell the interpreter shares with its
    /// caller (what it asked, deleted, played and showed, the dialog's
    /// text, the names, the co-op context and the special panels).
    pub fn resize(&self, world: &mut World) -> Result<Reconciled, Fault> {
        let fail = |message: &str| Fault {
            object: 0,
            at: None,
            trap: Trap::unsupported(message.into()),
        };
        if world.globals.len() != 64 {
            return Err(fail("the load context has not been applied"));
        }
        let requested = match world.globals[23] {
            0 => sims_sim::FULL_SIZE,
            size => size,
        };
        if requested < 4 || requested == world.size {
            return Ok(Reconciled::default());
        }
        let tested = self.resize_walk(world).map_err(|(object, trap)| Fault {
            object,
            at: None,
            trap,
        })?;
        if let Some(id) = tested.into_iter().find(|id| {
            world
                .objects
                .get(id)
                .is_some_and(|o| resize_deletes(World::tile(o.position), requested))
        }) {
            return Err(fail(&format!(
                "deleting object {id}, which a resize to {requested} tiles leaves at the lot's \
                 far edge (0x442866), is not ported"
            )));
        }
        if world.objects.values().any(|o| o.position[0] >= 0) {
            return Err(fail("resizing a lot with objects on it is not ported"));
        }
        // A step that fails puts the lot back as it was, so the lot is
        // never left resized with its rooms or controllers half done.
        // So does every cell the interpreter shares with its caller, which
        // a controller's script may have written before it failed (a
        // picker's answer it took, a dialog's text, what it asked).
        let before = world.clone();
        let masks = self.masks_rebuilt.map(Cell::get);
        let cells = (
            checkpoint(self.asked),
            checkpoint(self.deleted),
            checkpoint(self.sounds),
            checkpoint(self.ui_effects),
            checkpoint(self.dialog_text),
            checkpoint(self.character_names),
            checkpoint(self.coop),
            checkpoint(self.special_panels),
        );
        let result = self.resize_steps(world, requested, before.rooms.pending);
        if result.is_err() {
            *world = before;
            if let (Some(cell), Some(masks)) = (self.masks_rebuilt, masks) {
                cell.set(masks);
            }
            let (asked, deleted, sounds, ui_effects, text, names, coop, panels) = cells;
            put_back(self.asked, asked);
            put_back(self.deleted, deleted);
            put_back(self.sounds, sounds);
            put_back(self.ui_effects, ui_effects);
            put_back(self.dialog_text, text);
            put_back(self.character_names, names);
            put_back(self.coop, coop);
            put_back(self.special_panels, panels);
        }
        result
    }

    /// [`Interpreter::resize`]'s steps once its checks pass: the resize,
    /// the rooms and the controllers. `pending` is the levels that waited
    /// for the room update before the resize.
    fn resize_steps(
        &self,
        world: &mut World,
        requested: i16,
        pending: u8,
    ) -> Result<Reconciled, Fault> {
        let fail = |message: &str| Fault {
            object: 0,
            at: None,
            trap: Trap::unsupported(message.into()),
        };
        if world.arrays.is_empty() {
            world
                .resize_architecture(requested)
                .map_err(|error| fail(&error.to_string()))?;
            // The room rebuild writes the lot's indoor area to global 27
            // (0x466c3c). A bare lot has no indoor room.
            world.globals[INDOOR_AREA] = 0;
        } else {
            world
                .resize_architecture(requested)
                .map_err(|error| fail(&error.to_string()))?;
            world.rebuild_rooms().map_err(|error| {
                fail(&format!(
                    "the rooms of the lot resized to {requested} tiles (0x479d9a): {error}"
                ))
            })?;
            // 0x479d9a does not write the room manager's waiting levels
            // (`+0x34`), which [`World::rebuild_rooms`] starts at none, so
            // the levels that waited before still wait. 0x467094 then runs
            // the room update for them, which writes the indoor area to
            // global 27; with none waiting it does nothing.
            world.rooms.pending = pending;
            self.update_pending_rooms(world)?;
        }
        self.reconcile_controllers(world)
    }

    /// The objects 0x442866 tests, in the order it tests them: the
    /// registration list, less the tiles its walk skips
    /// (`0x4428c4..0x442945`).
    ///
    /// After testing an object whose definition word 10 is set, the walk
    /// takes the next object to test from after the run of following
    /// objects whose word 10 is set and that are the tested object's lead
    /// (`+0x190`) or have the same lead. The leads are compared as
    /// pointers, so when the tested object has none (it is a lead), the
    /// run is of following tiles that have none either. Here the lead is
    /// [`Multipart::parent`](sims_formats::saved_objects::Multipart), 0
    /// for none (0x4227b3, `construct_tile`).
    fn resize_walk(&self, world: &World) -> Result<Vec<u16>, (u16, Trap)> {
        let lead = |id: u16| {
            world
                .objects
                .get(&id)
                .and_then(|o| o.multipart.as_ref())
                .and_then(|part| (part.parent != 0).then_some(part.parent as u16))
        };
        let grouped = |id: u16| {
            self.words(world, id)
                .map(|words| words[crate::factory::word::GROUP] != 0)
                .map_err(|trap| (id, trap))
        };
        let mut tested = Vec::new();
        let mut at = 0;
        while let Some(&id) = world.order.get(at) {
            tested.push(id);
            at += 1;
            if grouped(id)? {
                let own = lead(id);
                while let Some(&next) = world.order.get(at) {
                    if !grouped(next)? || (own != Some(next) && lead(next) != own) {
                        break;
                    }
                    at += 1;
                }
            }
        }
        Ok(tested)
    }

    /// Load step 10: gives every object its room and then tells every
    /// object that the rooms changed (0x442659). The original runs this
    /// whenever the rooms have been worked out again
    /// ([`World::rebuild_rooms`]), so call it after that.
    ///
    /// Two passes over the registration list. The first puts an object
    /// whose level is 0 on level 1 and writes the room it stands in
    /// ([`World::room_at`]) into its data word 29. The second runs each
    /// object's function 7 tree, as a callback: synchronously, on top of
    /// whatever the object's thread holds, with the object's temps as
    /// arguments and no stack object. An object whose definition names no
    /// such tree, or names one that is missing, runs nothing. A tree may
    /// create objects, which go to the head of the list and are not
    /// visited. If a tree removes the object being visited, the original
    /// would follow a freed link; here that fails.
    ///
    /// For the Goth house this was compared with a trace of the original:
    /// the original asks all 382 objects in registration order, the same
    /// 62 have a tree here as change their thread there, no data word
    /// changes in either pass, and the lot afterwards equals the trace's.
    /// See `docs/decisions/`.
    ///
    /// Not modeled: the first pass also tells the room a person stands in
    /// that it is occupied, which lights the room. The original's level
    /// argument, which limits both passes to one level, is not ported:
    /// this is the call for both levels.
    ///
    /// Ported from the old prototype's `update_loaded_rooms`
    /// (legacy-final:crates/sims-content/src/save_storage.rs).
    pub fn assign_rooms(&self, world: &mut World) -> Result<Roomed, Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        let mut done = Roomed::default();
        for id in world.order.clone() {
            let Some(object) = world.objects.get(&id) else {
                continue;
            };
            let mut position = object.position;
            if position[2] == 0 {
                position[2] = 1;
            }
            let room = world
                .room_at(position)
                .map_err(|error| fail(id, Trap::unsupported(error.to_string())))?;
            if let Some(object) = world.objects.get_mut(&id) {
                object.position = position;
                let word = object
                    .data
                    .get_mut(ROOM)
                    .ok_or_else(|| fail(id, Trap::invalid("object has no data word 29".into())))?;
                if *word != room {
                    done.moved.push((id, *word, room));
                    *word = room;
                }
            }
        }
        let mut current = world.order.first().copied();
        while let Some(id) = current {
            let object = world
                .objects
                .get(&id)
                .ok_or_else(|| fail(id, Trap::native(10, "missing object")))?;
            let definition =
                crate::interpreter::object_definition(self.catalog, world, object.guid)
                    .ok_or_else(|| fail(id, Trap::invalid("object has no definition".into())))?;
            let tree = self.program.callback(definition, Callback::RoomsChanged);
            let exists =
                tree != 0 && !matches!(self.program.tree(definition.resource, tree), Tree::Missing);
            self.callback(world, id, Callback::RoomsChanged as usize, 0)?;
            if exists {
                done.asked.push(id);
            }
            // The next object is read from the list after the tree ran.
            let place = world.order.iter().position(|&other| other == id);
            let place = place.ok_or_else(|| {
                fail(
                    id,
                    Trap::unsupported(
                        "an object removed itself while it was told the rooms changed".into(),
                    ),
                )
            })?;
            current = world.order.get(place + 1).copied();
        }
        Ok(done)
    }

    /// Whether a saved type's scripts changed since the house was saved
    /// (0x43a516), or None for a GUID the catalog has no definition for.
    ///
    /// The save holds a signature of the type's Init tree and one of its
    /// Main tree ([`crate::Program::signature`]). The type changed if the
    /// linked Init signature differs from the saved one, or else if the
    /// Main signatures differ. The original does not work out the Main
    /// signature when Init already differs.
    ///
    /// A type table older than version 1 holds no signatures, and there
    /// the original flags exactly the people (type 2). The reader takes
    /// only versions 2 and 3, so that rule is not ported.
    pub fn type_changed(&self, saved: &ObjectType) -> Option<bool> {
        let definition = self.catalog.object(saved.guid)?;
        let signature = |callback| {
            self.program.signature(
                definition.resource,
                self.program.callback(definition, callback),
            )
        };
        Some(
            signature(Callback::Init) != saved.init_signature
                || signature(Callback::Main) != saved.main_signature,
        )
    }

    /// Reads a house's type table onto the lot (0x43dd76) and marks the
    /// types whose scripts changed since the save (0x43a516). The original
    /// does both in one pass, after it has read the lot arrays and before
    /// it reads the objects.
    ///
    /// For each saved type with a definition, in the file's order, the
    /// definition takes the saved type ID and its changed flag is set or
    /// cleared in [`World::changed_types`] ([`Interpreter::type_changed`]).
    /// A type the table does not list keeps the flag it had. A saved type
    /// with no definition gets no flag and no entry.
    ///
    /// Then [`World::types`] is rebuilt from the definitions' saved IDs, in
    /// catalog order. When two saved types name one definition, the
    /// definition keeps the later ID and the earlier ID names nothing.
    ///
    /// The lot must hold no objects, because the frames of an object name
    /// their code by the table this replaces. Returns the GUIDs flagged as
    /// changed, in the file's order.
    ///
    /// Ported from the old prototype's `Execution::step`
    /// (legacy-final:crates/sims-sim/src/saved_types.rs), which was compared with
    /// the original's 0x43a516 run in isolation on authored records. Three
    /// results were also compared with a capture of the original loading
    /// the Goth house; see `docs/decisions/`. The rest is verified against
    /// the 1.91 disassembly, not a live run: 0x43dd76 clears every
    /// definition's +0xa4 (0x43dd97) and reads the table through vtable
    /// 0x66702c (0x43f1c2 -> 0x43a516), each entry translated (0x43a6fb,
    /// 0x415751) and looked up (0x43ac10), its ID written to +0xa4
    /// (0x43a784) and the changed flag (+0xb4 bit 1) set or cleared from the
    /// two signatures (0x43a78d..0x43a7c4); the ID table is then rebuilt
    /// in catalog order (0x43de14..0x43de89).
    ///
    /// The table's parser (`sims_formats::lot::ObjectTypes::parse_chunk`,
    /// given the resource's flags) reads it as 0x43a516 does: it stops at
    /// the first zero GUID (0x43a67e, 0x43a7f7), lays out versions 1 and 2
    /// as their entries are (0x43a68f, 0x43a6ba), and reads a big-endian
    /// resource with its header swapped (0x41d3a7, 0x464f49). Its kept
    /// boundaries, which no installed table reaches, are on
    /// `ObjectTypes`: an entry that repeats a GUID with another type ID,
    /// or a type ID with another GUID; a version of 0 or below; and a tag
    /// other than `tjbo` as 0x464ec1 sees it. An entry that repeats both
    /// is read, and its GUID's last entry decides the ID, as here.
    ///
    /// `saved` must already be translated through the house's GUID table
    /// (`sims_content::House::load` does this, as 0x43a6fb does).
    ///
    /// Not ported: type ID 0, which in the original
    /// ends up naming the last definition in the catalog that no saved type
    /// names.
    pub fn read_types(&self, world: &mut World, saved: &ObjectTypes) -> Result<Vec<u32>, Fault> {
        if let Some((&id, _)) = world.objects.first_key_value() {
            return Err(Fault {
                object: id,
                at: None,
                trap: Trap::unsupported(
                    "reading a type table onto a lot that holds objects".into(),
                ),
            });
        }
        // Each definition's saved type ID, by its place in the catalog.
        let mut saved_ids = BTreeMap::new();
        let mut changed = Vec::new();
        for entry in &saved.entries {
            let Some(&place) = self.catalog.by_guid.get(&entry.guid) else {
                continue;
            };
            saved_ids.insert(place, entry.id);
            if self.type_changed(entry) == Some(true) {
                world.changed_types.insert(entry.guid);
                changed.push(entry.guid);
            } else {
                world.changed_types.remove(&entry.guid);
            }
        }
        world.types = saved_ids
            .into_iter()
            .map(|(place, id)| (id, self.catalog.objects[place].guid))
            .collect();
        Ok(changed)
    }

    /// Makes the lot hold exactly one of every lot-wide controller
    /// (0x442b9f): every definition in the catalog of type 7 or 12 with a
    /// nonzero global word, in catalog order. The first instance in the
    /// registration list is kept. Each later one is removed at once
    /// ([`Interpreter::remove_now`], 0x44123f), which runs its Reset tree.
    /// A missing one is created through the factory, which runs its Init
    /// and its first turn. All of that is done for one definition before
    /// the next is looked at.
    ///
    /// This is load step 8, run among the saved objects, and it is what a
    /// resize runs (step 3).
    ///
    /// The original takes its list of existing instances once, at the
    /// start: the objects whose definition has a nonzero global word, in
    /// registration order. A controller created here never joins it. After
    /// it removes a duplicate it scans the list again from the start for
    /// the same definition. If a script run on the way has removed an
    /// object that list names, the original would use freed memory; here
    /// that fails.
    ///
    /// The original also notes the ID of the animation tester (GUID
    /// 0x3EEC206C) for the interface, which is not simulation state.
    ///
    /// For the Goth house the creation was compared with captures of the
    /// original, on a bare lot (step 3) and among the saved objects and
    /// people (step 8); see `docs/decisions/`. That house has no
    /// duplicate, so removing duplicates is verified against the 1.91
    /// disassembly only: the objects with a nonzero global word are listed
    /// from the registration chain (+0x30, +0xe0; 0x442bc5..0x442c0e); the
    /// catalog is walked (0x43ac3a) for types 7 and 12 (0x442c4b..0x442c63)
    /// with word +0x54 set (0x442c73); entries match on +0x11c, the first
    /// is kept (0x442cf8), a later one removed (0x442cda -> 0x44123f) and
    /// erased (0x442ce5), and the scan restarts with nothing kept
    /// (0x442c70, 0x442c7f); a missing controller is made by 0x440b2d
    /// (0x442d0f).
    ///
    /// Ported from the old prototype (`reconcile` in
    /// legacy-final:crates/sims-vm/src/global_load.rs,
    /// `reconcile_global_controllers` in
    /// legacy-final:crates/sims-content/src/save_storage.rs).
    pub fn reconcile_controllers(&self, world: &mut World) -> Result<Reconciled, Fault> {
        let fail = |trap| Fault {
            object: 0,
            at: None,
            trap,
        };
        let words = |definition: &sims_content::Object| {
            self.program
                .definition(definition.resource, definition.chunk)
                .ok_or_else(|| {
                    fail(Trap::invalid(format!(
                        "the program does not hold the definition of GUID 0x{:08X}; \
                         link the whole catalog",
                        definition.guid
                    )))
                })
        };
        // The instances of every definition with a global word, in
        // registration order, each with its definition's place in the
        // files.
        let mut existing = Vec::new();
        for &id in &world.order {
            let Some(object) = world.objects.get(&id) else {
                continue;
            };
            let definition =
                crate::interpreter::object_definition(self.catalog, world, object.guid)
                    .ok_or_else(|| {
                        fail(Trap::invalid(format!(
                            "object {id} has no definition for GUID 0x{:08X}",
                            object.guid
                        )))
                    })?;
            if words(definition)?[GLOBAL_WORD] != 0 {
                existing.push((id, object.guid, (definition.resource, definition.chunk)));
            }
        }
        let mut result = Reconciled::default();
        for definition in &self.catalog.objects {
            let words = words(definition)?;
            if !matches!(words[9], 7 | 12) || words[GLOBAL_WORD] == 0 {
                continue;
            }
            let identity = (definition.resource, definition.chunk);
            let mut kept = false;
            let mut at = 0;
            while at < existing.len() {
                let (id, guid, place) = existing[at];
                if place != identity {
                    at += 1;
                    continue;
                }
                if world.objects.get(&id).is_none_or(|o| o.guid != guid) {
                    return Err(fail(Trap::unsupported(format!(
                        "controller {id} was removed by a script while the controllers were \
                         reconciled"
                    ))));
                }
                if !kept {
                    kept = true;
                    at += 1;
                    continue;
                }
                self.remove_now(world, id)?;
                result.removed.push(id);
                existing.remove(at);
                // The original starts the scan over after each removal.
                kept = false;
                at = 0;
            }
            if kept {
                continue;
            }
            // Objects carry a GUID, not a definition. Two definitions with
            // one GUID cannot be told apart here.
            if self
                .catalog
                .object(definition.guid)
                .is_none_or(|d| (d.resource, d.chunk) != identity)
            {
                return Err(fail(Trap::unsupported(format!(
                    "controller GUID 0x{:08X} names more than one definition",
                    definition.guid
                ))));
            }
            result.created.push(self.create(world, definition.guid)?);
        }
        Ok(result)
    }
}

/// Whether resizing the lot to `size` tiles deletes an object standing on
/// `tile` ([`World::tile`]), as 0x442866 decides. The resize (0x415e20)
/// calls it after resizing the architecture, so `size` is the new size.
///
/// 0x442866 walks the object list (`+0x30`, linked by `+0xe0`). It reads
/// the tile bytes (`+0xfc`, `+0xfd`) as signed bytes and compares them with
/// signed compares. An object is off the smaller lot when a coordinate is
/// below 1 or at least `size - 1` (`0x442948..0x44297a`). It is deleted
/// (0x44123f with its ID, `+0xf0`) only when both coordinates are at least
/// `size - 1` and below 63, one less than the full 64 tiles
/// (`0x44298e..0x4429bc`). The first test follows from the second.
///
/// The level is ignored: the walk copies it (`0x4428ba..0x4428bd`) but
/// never compares it. An object on a negative tile, such as one off the
/// lot at -1, is never deleted. Neither is one past the new edge on one
/// axis only, nor one on tile 63. The tile bytes are the low bytes of the
/// position's coordinates divided by 16 (0x43422f..0x43424b,
/// [`World::tile`]), so a far-off coordinate can wrap onto a tile this
/// deletes.
///
/// The walk tests only the first tile it meets of a run of a multi-tile
/// group's tiles (`Interpreter::resize_walk`, `0x4428de..0x442938`). It
/// takes the next object before the deletion.
pub(crate) fn resize_deletes(tile: [i8; 3], size: i16) -> bool {
    let far = i32::from(sims_sim::FULL_SIZE) - 1;
    let deleted = |coordinate: i8| (i32::from(size) - 1..far).contains(&i32::from(coordinate));
    deleted(tile[0]) && deleted(tile[1])
}

/// What `cell` holds, if the caller gave one.
fn checkpoint<T: Clone>(cell: Option<&RefCell<T>>) -> Option<T> {
    cell.map(|cell| cell.borrow().clone())
}

/// Puts `saved`, taken by [`checkpoint`], back in `cell`.
fn put_back<T>(cell: Option<&RefCell<T>>, saved: Option<T>) {
    if let (Some(cell), Some(saved)) = (cell, saved) {
        *cell.borrow_mut() = saved;
    }
}

#[cfg(test)]
mod tests {
    use super::resize_deletes;

    #[test]
    fn a_resize_deletes_only_objects_past_the_new_edge_on_both_axes_and_below_tile_63() {
        // A resize to 40 tiles: 0x442866 deletes an object whose two tile
        // bytes are both from 39 to 62.
        for tile in [[39, 39, 1], [62, 62, 1], [39, 62, 2], [50, 45, 0]] {
            assert!(resize_deletes(tile, 40), "{tile:?}");
        }
        for tile in [
            // On the smaller lot, or past its edge on one axis only.
            [0, 0, 1],
            [38, 38, 1],
            [38, 50, 1],
            [50, 10, 1],
            // Tile 63 on either axis.
            [63, 50, 1],
            [50, 63, 1],
            // Negative tiles: off the lot, or past the edge with the other
            // coordinate negative.
            [-1, -1, 1],
            [-1, 50, 1],
            [50, -1, 1],
            [i8::MIN, i8::MIN, 1],
            [i8::MAX, i8::MAX, 1],
        ] {
            assert!(!resize_deletes(tile, 40), "{tile:?}");
        }
        // The smallest resize, to 4 tiles, deletes from tile 3.
        assert!(resize_deletes([3, 3, 1], 4));
        assert!(!resize_deletes([2, 3, 1], 4));
    }
}
