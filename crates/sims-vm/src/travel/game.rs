//! What a running game holds across lot loads: the game thread, the avatar registry, instance lists and type attributes.

use super::*;

/// What a trip carries from the lot it leaves into the next lot's load:
/// the game thread's state, not the lot's. The C runtime's random stream
/// goes on, the skeleton and appearance files read stay read
/// (`World::skeleton_files`), and so do the avatar registry's lazy
/// catalog state ([`AvatarCaches`]) and the action serial (0x6e4904),
/// when known.
#[derive(Clone)]
pub(crate) struct GameThread<'a> {
    pub(crate) crt: CrtRng,
    pub(crate) skeleton_files: &'a BTreeSet<String>,
    /// `None` for a trip resumed from an envelope older than version 8,
    /// whose arrival kept the lot's own registry state.
    pub(crate) avatar: Option<Cow<'a, AvatarCaches>>,
    /// The game's action serial; `None` (an envelope older than version
    /// 8) keeps the one the lot's own read raised. The numbers a lot
    /// gives its actions go on from the lot before's: the Downtown leg
    /// numbers the date's kiss 134, not 12 (`goth-downtown-date-outfit-
    /// 20261127`, seg2t).
    pub(crate) action_serial: Option<i32>,
}

/// The types whose instance lists `world`'s game has made (Set To Next
/// mode 4 and the like). The original keeps the lists in its registry by
/// definition (`+0x70`, made on first use by 0x445857), not the lot: a
/// lot's clear (0x44279a) deletes the objects without dropping them, so
/// the next lot's read appends its objects to them in registration order.
/// A trip carries them apart from the [`GameThread`], so that a resume
/// that starts the game thread afresh keeps them
/// ([`PersistedTravelRecord::instance_types`]).
pub(super) fn instance_types(world: &World) -> BTreeSet<u32> {
    world.instances.keys().copied().collect()
}

/// Gives `world`, the next lot as loaded, exactly the game's instance lists
/// (`types`): each holds `world`'s objects as the read appends them, in
/// registration order, but for those in `stripped`, which the load strips
/// before its read ([`World::reread_instance_lists`]). A world not read
/// yet gets them empty, for its read to fill
/// (`read_objects_with_frame_tree_bits`). Lists `world` held of its own (a
/// saved snapshot's, from the game it was saved in) are not the running
/// game's and are dropped.
pub(super) fn carry_instance_lists(world: &mut World, types: &BTreeSet<u32>, stripped: &[u16]) {
    world.instances.clear();
    world.reread_instance_lists(types.iter().copied(), stripped);
}

impl<'a> GameThread<'a> {
    pub(crate) fn of(world: &'a World) -> Self {
        Self {
            crt: world.crt_rng,
            skeleton_files: &world.skeleton_files,
            avatar: Some(Cow::Owned(AvatarCaches::of(world))),
            action_serial: Some(world.action_serial),
        }
    }

    /// Gives `world` the game's files read, avatar registry state and
    /// action serial, which the actions `world` holds then raise as a
    /// load's read does ([`crate::objects::raise_action_serial`]), all but
    /// those of the people in `stripped`, which the load strips before it
    /// reads.
    pub(super) fn carry_into(&self, world: &mut World, stripped: &[u16]) {
        world
            .skeleton_files
            .extend(self.skeleton_files.iter().cloned());
        if let Some(avatar) = &self.avatar {
            avatar.carry_into(world);
        }
        if let Some(serial) = self.action_serial {
            world.action_serial = serial;
            crate::objects::raise_action_serial(world, stripped);
        }
    }
}

/// What a running game holds that outlives its lots, taken from a lot
/// it leaves by the neighborhood view rather than by a trip, for the next
/// lot's load ([`crate::boot::Handoff::game`]): the skeleton and
/// appearance files read and the avatar registry's state, the action
/// serial, the types with instance lists ([`GameThread`],
/// [`instance_types`]), and the type attributes, which the original
/// keeps game-wide, beside its object catalog (scope 36), so that a
/// lot's objects find the values the lots before left: the help system's
/// greeting counter (word 15) among them.
#[derive(Debug, Clone)]
pub struct HeldGame {
    skeleton_files: BTreeSet<String>,
    avatar: AvatarCaches,
    action_serial: i32,
    instance_types: BTreeSet<u32>,
    type_attributes: sims_sim::CowBox<Vec<sims_sim::TypeAttributes>>,
    /// Global 25, which a load keeps from before it (0x46cfb3).
    global25: i16,
    /// Global 30: free will, the game's option, which a load sets again.
    free_will: u8,
}

impl HeldGame {
    /// What `lot`'s game holds as it leaves the lot.
    pub fn of(lot: &Lot) -> Self {
        let world = &lot.world;
        Self {
            skeleton_files: world.skeleton_files.clone(),
            avatar: AvatarCaches::of(world),
            action_serial: world.action_serial,
            instance_types: instance_types(world),
            type_attributes: world.type_attributes.clone(),
            global25: world.globals[25],
            free_will: world.globals[30] as u8,
        }
    }

    /// What the game gives the load (0x46cfb3): global 25 and free will
    /// as the game holds them, not as a fresh game has them.
    pub(crate) fn context(&self) -> Context {
        Context {
            global25: self.global25,
            free_will: self.free_will,
            ..Context::COMPLETE_COLLECTION
        }
    }

    /// Gives `world`, a lot being loaded and not read yet, what the game
    /// holds but its type attributes ([`HeldGame::give_type_attributes`]).
    pub(crate) fn carry_into(&self, world: &mut World) {
        GameThread {
            crt: world.crt_rng,
            skeleton_files: &self.skeleton_files,
            avatar: Some(Cow::Borrowed(&self.avatar)),
            action_serial: Some(self.action_serial),
        }
        .carry_into(world, &[]);
        carry_instance_lists(world, &self.instance_types, &[]);
    }

    /// Gives `records`, the type attributes a load built from its
    /// catalog, the values the game holds, type by type. The game keeps
    /// one table, not a saved file's rows, so nothing stops the copy
    /// early. Of two records with one GUID only the first is read (the
    /// type attribute scope), so only the first is carried; a type held
    /// at another size is an error.
    pub(crate) fn give_type_attributes(
        &self,
        records: &mut [sims_sim::TypeAttributes],
    ) -> Result<(), String> {
        let mut carried = BTreeSet::new();
        for held in &self.type_attributes {
            if !carried.insert(held.guid) {
                continue;
            }
            let Some(record) = records.iter_mut().find(|r| r.guid == held.guid) else {
                continue;
            };
            if record.values.len() != held.values.len() {
                return Err(format!(
                    "type {:#x}: the game holds {} attribute words, the load {}",
                    held.guid,
                    held.values.len(),
                    record.values.len()
                ));
            }
            record.values.clone_from(&held.values);
        }
        Ok(())
    }
}

/// The avatar registry's state a running game builds as lots load people:
/// the `.ndx`-indexed skeleton and appearance catalogs loaded so far
/// (`0x5a0384`, `0x5a044d`), the appearances they added, and the
/// appearance walk's first snapshot (`0x409255`). The registry belongs to
/// the game, not the lot, so a lot reached by a trip finds the catalogs
/// the lots before it loaded already loaded: a Downtown arrival after the
/// home lot loaded the traveler's catalog builds her copy (1,392 draws)
/// and not the catalog's skeletons again (`goth-downtown-date-outfit-
/// 20261127`, seg2k to seg2l).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct AvatarCaches {
    pub(super) skeletons: sims_sim::CowBox<BTreeMap<String, Option<String>>>,
    pub(super) suits: sims_sim::CowBox<BTreeMap<String, Option<bool>>>,
    pub(super) suit_bones: sims_sim::CowBox<BTreeMap<String, Vec<Vec<String>>>>,
    #[serde(skip)]
    pub(super) suit_catalogs: sims_sim::CowBox<BTreeMap<String, String>>,
    pub(super) added_suits: Vec<String>,
    pub(super) suit_scan: Option<sims_sim::CowBox<Vec<String>>>,
}

impl AvatarCaches {
    fn of(world: &World) -> Self {
        Self {
            skeletons: world.loaded_indexed_skeletons.clone(),
            suits: world.loaded_indexed_suits.clone(),
            suit_bones: world.loaded_indexed_suit_bones.clone(),
            suit_catalogs: world.loaded_indexed_suit_catalogs.clone(),
            added_suits: world.runtime_added_suits.clone(),
            suit_scan: world.suit_scan_cache.clone(),
        }
    }

    /// Replaces `world`'s registry state with the game's.
    fn carry_into(&self, world: &mut World) {
        world.loaded_indexed_skeletons = self.skeletons.clone();
        world.loaded_indexed_suits = self.suits.clone();
        world.loaded_indexed_suit_bones = self.suit_bones.clone();
        world.loaded_indexed_suit_catalogs = self.suit_catalogs.clone();
        world.runtime_added_suits = self.added_suits.clone();
        world.suit_scan_cache = self.suit_scan.clone();
    }
}

/// A leg's arrival inputs from the running game, kept in the trip's
/// envelope ([`PersistedTravelRecord::departure_inputs`]): the host clock
/// reading and the [`GameThread`] of the lot it left, as they were when
/// the leg built its arrival.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ArrivalInputs {
    pub(super) host_clock: Option<u32>,
    pub(super) crt: CrtRng,
    pub(super) skeleton_files: BTreeSet<String>,
    /// Written after the inputs from envelope version 8 on; `None` for an
    /// older trip.
    #[serde(skip)]
    pub(super) avatar: Option<AvatarCaches>,
    /// Written with [`ArrivalInputs::avatar`]; `None` for an older trip.
    #[serde(skip)]
    pub(super) action_serial: Option<i32>,
}

impl ArrivalInputs {
    /// The inputs `lot` gives the next lot's load.
    pub(super) fn of(lot: &Lot) -> Self {
        Self {
            host_clock: lot.host_clock,
            crt: lot.world.crt_rng,
            skeleton_files: lot.world.skeleton_files.clone(),
            avatar: Some(AvatarCaches::of(&lot.world)),
            action_serial: Some(lot.world.action_serial),
        }
    }

    pub(super) fn game(&self) -> GameThread<'_> {
        GameThread {
            crt: self.crt,
            skeleton_files: &self.skeleton_files,
            avatar: self.avatar.as_ref().map(Cow::Borrowed),
            action_serial: self.action_serial,
        }
    }
}
