use crate::animator::{Animator, HeldPose, Layer};
use crate::characters::Characters;
use crate::cow::{CowBox, CowMap};
use crate::neighbors::{Family, Neighbors};
use crate::rooms::Rooms;
use crate::route::Routing;
use crate::{Error, Result};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Serialize, Serializer};
use sha2::{Digest, Sha256};
use sims_content::{Catalog, House as HouseFile};
use sims_core::{CrtRng, GameRng};
use sims_formats::lot::{Array, House, Simulator};
use sims_formats::saved_objects::{Frame, Instance, Multipart, Person, Relationship, Slot};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

mod construction;
mod dialogs;
mod encoding;
mod person_state;
mod records;
mod requests;
mod scratch;
#[cfg(test)]
mod tests;
mod usage;

pub use dialogs::{Dialog, Dialogs};
pub use person_state::{
    BoundSlot, BoundSlotMeta, IndicatorQueues, PersonOutfit, PersonOutfitMeta, PortraitFile,
    WorkwearCache,
};
use records::ROOM;
pub use records::{
    Budget, FULL_SIZE, FrameStorage, Headline, MagicHistory, Object, PersonTick, TypeAttributes,
    Whereabouts,
};
pub use requests::{
    NeighborhoodRequest, NeighborhoodRequestKind, NeighborhoodRequestStatus, TripRequest, TripTail,
};
pub use scratch::{
    SCRATCH_PTR_ARG_SLOT, SCRATCH_PTR_EXPRESSION, SCRATCH_PTR_SET, SCRATCH_PTR_SET_TO_NEXT,
    ScratchPtrBitSerialize, ScratchPtrs,
};
pub use usage::{ADVERTISEMENTS, Advertisement, HouseUsage, Usage};

/// Opaque cached reverse index from GUID to lowest type ID in [`World::types`].
#[derive(Debug, Clone, Default)]
pub struct TypesByGuidCache(Option<Arc<TypesByGuid>>);

/// Cached reverse index from GUID to lowest type ID in [`World::types`].
#[derive(Debug, Clone)]
struct TypesByGuid {
    len: usize,
    first: Option<(u16, u32)>,
    last: Option<(u16, u32)>,
    map: BTreeMap<u32, u16>,
}

impl TypesByGuid {
    fn build(types: &BTreeMap<u16, u32>) -> Self {
        let mut map = BTreeMap::new();
        for (&id, &guid) in types {
            map.entry(guid).or_insert(id);
        }
        Self {
            len: types.len(),
            first: types.first_key_value().map(|(&k, &v)| (k, v)),
            last: types.last_key_value().map(|(&k, &v)| (k, v)),
            map,
        }
    }

    #[inline]
    fn matches(&self, types: &BTreeMap<u16, u32>) -> bool {
        self.len == types.len()
            && self.first == types.first_key_value().map(|(&k, &v)| (k, v))
            && self.last == types.last_key_value().map(|(&k, &v)| (k, v))
    }
}

/// One lot's simulation state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct World {
    /// Ticks the lot has run.
    pub ticks: u32,
    /// Simulator globals (32 words before SIMI 0x41, 64 from it).
    pub globals: Vec<i16>,
    /// The scheduler's position in a pass over the objects: the ID of the
    /// object it looks at next, or zero for a new pass (0x46d553).
    pub scheduler_cursor: i16,
    /// The lot's random stream.
    pub lot_rng: GameRng,
    /// The global random stream.
    pub global_rng: GameRng,
    /// The C runtime's random stream. It belongs to the running game, not
    /// to the lot: no save holds it.
    pub crt_rng: CrtRng,
    /// The side of the lot's active square, in tiles. The arrays stay 64 by
    /// 64 whatever this is (0x4778fc).
    pub size: i16,
    pub budget: Budget,
    /// Object IDs in registration order: the order of the original's
    /// list of objects, which the load's passes walk. The scheduler does
    /// not use it: it goes by ID (0x46d553).
    pub order: Vec<u16>,
    /// The original's person vector, which Set To Next walks for people
    /// (mode 1, 0x44efb4; mode 12, 0x44f0d4): the people a load reads,
    /// in registration order, then each person made since, at the end.
    /// A person removed leaves it.
    pub people: Vec<u16>,
    /// The lot's object type table (objt): type ID to GUID. Script frames
    /// name the object whose code they run by type ID.
    pub types: CowBox<BTreeMap<u16, u32>>,
    pub objects: CowMap<u16, Object>,
    /// Lot arrays (floors, walls, terrain and more) by Arry chunk ID.
    pub arrays: CowMap<u16, Array>,
    /// Objects waiting to be removed, in the order they asked (0x442d70).
    /// They stay registered until the removals are carried out.
    pub removals: Vec<u16>,
    /// Type attributes: words every object of a type shares, which the
    /// original keeps with its catalog and saves in the neighborhood file
    /// (TATT). One record per definition that asks for any, in catalog
    /// order. A type is looked up by GUID and the first record wins.
    pub type_attributes: CowBox<Vec<TypeAttributes>>,
    /// The instances of each type a script has asked for the instances of,
    /// by GUID. The original makes a type's list on first use, from the
    /// objects of that type in ID order, and from then on appends each new
    /// instance (0x445857).
    pub instances: CowBox<BTreeMap<u32, Vec<u16>>>,
    /// The object that owns interface events, or 0 for none (0x44d906).
    pub event_owner: u16,
    /// The magic history of the family the game has selected, or None
    /// while it has selected none (0x410af6). It belongs to the running
    /// game, not to the lot. [`World::select_family`] sets it.
    pub magic_history: Option<MagicHistory>,
    /// The two indicator objects the game keeps on the lot, or 0 for none:
    /// the marker over the selected Sim, then the one over a date
    /// (0x445e4a). Clearing the lot removes them first (0x445f84).
    pub indicators: [u16; 2],
    /// The GUIDs of the object types whose scripts changed since a house
    /// that listed them was saved (0x43a516). The original keeps this as a
    /// flag on each definition, so it belongs to the running game and
    /// outlives a load: reading a house's type table sets or clears the
    /// flag of each type the table lists and leaves the others alone.
    pub changed_types: BTreeSet<u32>,
    /// For each tile of a multi-tile object that has a following tile, the
    /// ID of that tile: the list the original keeps from a group's lead
    /// tile through its other tiles (0x4228a9). Reading saved objects
    /// appends each tile to its lead's list in the file's order.
    pub next_parts: CowBox<BTreeMap<u16, u16>>,
    /// The skeleton files the running game has read, by name. Reading one
    /// for the first time draws from the C runtime's random stream
    /// (0x598af7), so whether a file was read before is state. It belongs
    /// to the running game, not to the lot.
    pub skeleton_files: BTreeSet<String>,
    /// The lot's rooms, worked out from its walls ([`World::rebuild_rooms`],
    /// 0x479d9a). Empty on a lot whose rooms have not been worked out: the
    /// rooms of the lot the game holds before a load are not modeled.
    pub rooms: CowBox<Rooms>,
    /// The objects on the lot's list of burning fires, in the order they
    /// joined it (Generic Sims Call routines 10 and 11).
    pub fires: Vec<u16>,
    /// Each object's frame storage, for the objects whose thread has
    /// pushed or popped a frame since the object was made or read. See
    /// [`FrameStorage`].
    pub frame_storage: CowMap<u16, FrameStorage>,
    /// The dialogs objects have asked for and the registry still holds.
    /// See [`Dialogs`].
    pub dialogs: Dialogs,
    /// For each person whose tick has run, what the tick keeps that no
    /// save holds. A person with no entry has the values its constructor
    /// gives (0x459327); see [`PersonTick`].
    pub person_ticks: BTreeMap<u16, PersonTick>,
    /// The neighborhood's people. See [`Neighbors`].
    pub neighbors: CowBox<Neighbors>,
    /// For each person whose animator has run, what it keeps. A person
    /// with no entry has the animator the load leaves; see
    /// [`crate::animator::LOADED`].
    pub animators: CowMap<u16, Animator>,
    /// How often the household was counted on the lot. See [`HouseUsage`].
    pub usage: HouseUsage,
    /// The people's routes and what routing changed elsewhere. See
    /// [`Routing`].
    pub routing: CowBox<Routing>,
    /// The last unique number given to a person's running action
    /// (0x6e4904). A new action with a target and no number takes the
    /// next one (0x41f158). It belongs to the running game, not to the
    /// lot: no save holds it. It is 0 in the game's memory before the
    /// house is entered and at the start of the Goth house's tick 233,
    /// the first that gives one, as captures of the original show.
    pub action_serial: i32,
    /// The advertisements of the interaction entry the original keeps
    /// one copy of (the record at 0x6e5100, which 0x6c437c points to).
    /// Find Best Interaction copies each entry it may choose over it
    /// (0x4763c5, from the check 0x458319), the entry's check tree reads
    /// and writes it (scopes 12, 28 and 29), and the check then adjusts
    /// it for the room. Nothing else copies over it, so a check tree the
    /// pie menu runs finds what the last one left. The record always has
    /// sixteen. None until something first writes it, which stands for
    /// what the game's start leaves there: sixteen advertisements of 0
    /// (the record's constructor 0x475e23, run by the static initializer
    /// 0x458271 from the start-up table at 0x6c0154, zeroes each one). It
    /// belongs to the running game, not to the lot.
    pub advertisement_record: Option<[Advertisement; ADVERTISEMENTS]>,
    /// The neighborhood's families, in the order the neighborhood's
    /// reload sorts them. See [`Family`]. Like the neighborhood's
    /// people, they belong to the running game, not to the lot.
    pub families: CowBox<Vec<Family>>,
    /// The live family-0 record's funds (+0x118), read from the neighborhood.
    /// Like the FAMI record itself, these funds are saved with the neighborhood.
    #[serde(skip)]
    pub family_zero_funds: Option<i32>,
    /// The first headline of each object that shows one. See
    /// [`Headline`]. An object with no entry shows none: its first
    /// headline, if it has any, has a duration of 0.
    pub headlines: BTreeMap<u16, Headline>,
    /// The layer in the base slot (animator +0x14) of each person's
    /// animator that has one: the clip's playback, whose phase the
    /// skin's update advances (0x5992b3, 0x597c4c) and from which the
    /// head's measurement poses the bones (0x5904d2). What kind of clip
    /// it is stays in [`Animator::base`], and a person has an entry here
    /// exactly when that slot is filled. Kept apart from the animator so
    /// that the encodings of the states before it was kept stay a prefix
    /// of the new ones.
    pub base_layers: CowBox<BTreeMap<u16, Layer>>,
    /// The bones of each person's skin whose translation a layer has
    /// written since the skin was made, by name. The skin's update keeps
    /// a bone's translation when no layer it samples moves that bone
    /// (0x598226, 0x598450), so a bone in this set that no layer playing
    /// now moves holds a translation that is not kept; one not in it is
    /// still at rest. Every layer the skin's update could sample is
    /// counted, so this may hold more than the original moved. Kept apart
    /// from the animator so that the encodings of the states before it
    /// was kept stay a prefix of the new ones.
    pub translated_bones: CowBox<BTreeMap<u16, BTreeSet<String>>>,
    /// The neighborhood's sixteen data words (the neighborhood's +0x128),
    /// as the neighborhood file's NGBH chunk gives them. Scripts read
    /// words 1 to 15 through scope 34 (0x4531bf) and cannot write them;
    /// a Generic Sims Call (0x429c7d, from 0x44f7eb) writes words 1 and
    /// 2. Like the neighborhood's people, they belong to the running
    /// game, not to the lot.
    pub neighborhood_data: [i16; 16],
    /// The pose each person's skin holds from the load, for each person
    /// whose skin has sampled no layer since (see [`HeldPose`]). The load
    /// restores the saved layers, poses the skin with them and places it
    /// (0x5918ba), and the person's reset then takes the layers away
    /// (0x589220) but leaves the bones; the skin's next update that
    /// samples a layer ends it. Kept apart from the animator so that the
    /// encodings of the states before it was kept stay a prefix of the new
    /// ones.
    pub held_poses: BTreeMap<u16, HeldPose>,
    /// The people whose animator was asked to stop its route while the
    /// route was under way (animator +0x284 set by 0x589e2d), since the
    /// route started: a route's start clears it (0x589d38), and the walk
    /// stops the route at its next step when it is set (0x58eeeb). A new
    /// animator's constructor sets it too (0x5887b7), and the reset can
    /// (0x5892dd); neither is kept, as the walk reads it only on a route
    /// under way (+0x188 1), which only a route's start makes. Kept apart
    /// from the animator so that the encodings of the states before it
    /// was kept stay a prefix of the new ones.
    pub stops_asked: BTreeSet<u16>,
    /// The person types made while the game ran (Make New Character,
    /// 0x4260e1), and the neighborhood's counter for their files. Kept
    /// apart so that the encodings of the states before it was kept stay a
    /// prefix of the new ones.
    pub characters: Characters,
    /// The person types whose portrait the interface has built this
    /// session, by GUID: those whose entry in the interface's table of
    /// person types (0x6f2698, one 0x44-byte entry for each person
    /// definition the catalog holds, 0x4e8b3d) has its first image (entry
    /// +0x14, checked by 0x4e92a8). Building one when the type has no
    /// person on the lot makes a person and removes it at once
    /// (0x4e8c5d, 0x4e9652), which draws from the C runtime's stream, so
    /// what the interface has built is kept. Only the dialog's builds are
    /// counted (see `sims_vm`'s Dialog primitive). Kept apart so that the
    /// encodings of the states before it was kept stay a prefix of the new
    /// ones.
    pub portraits: BTreeSet<u32>,
    /// The person types whose portrait slot 1 (entry +0x14) has its dirty
    /// byte (+0x18) set (`0x4eb0eb` → `0x4e895e`), so `0x4e92a8` calls
    /// `0x4e8c5d(index, 1, 0)` at `0x4e92e5` before falling back to `BMP_`
    /// 2002 (`0x4e9338`). Always disjoint from [`World::portraits`]: every
    /// `0x4eb0eb` releases all seven slots before marking them dirty, and
    /// storing a non-null image (`0x4e899e`) clears the dirty byte. Kept
    /// apart so that the encodings of the states before it was kept stay a
    /// prefix of the new ones.
    pub dirty_portraits: BTreeSet<u32>,
    /// The person types whose `BMP_` 2002 portrait was written to a writable
    /// character file during this run (`0x4e938c` → `0x4e8d2e` → `0x4e9000`),
    /// so a later invalidation (`dirty_portraits`) and no-tile fallback
    /// (`0x4e9706` → `0x4e9338`) can load the saved bitmap even when the file
    /// had none at load. Kept apart so that the encodings of the states before
    /// it was kept stay a prefix of the new ones.
    pub saved_portraits: BTreeSet<u32>,
    /// Which IFF files had `BMP_` 2002 (`0x7d2`) generated and persisted by
    /// `0x4e938c` → `0x4e8c5d(index, 1, 1)` → `0x4e9000` during this session.
    /// Keyed by IFF file ([`PortraitFile`]) rather than GUID because `0x4e9000`
    /// writes resource `BMP_` 2002 into the definition's IFF file, so any other
    /// person definition in the same file sees it at `0x4e9338` → `0x4e9260`.
    /// Kept out of [`World::encode`] so snapshot format 32's wire bytes stay
    /// unchanged; `sims_vm::boot::save::Saved` preserves it across lot
    /// save/restore.
    #[serde(skip)]
    pub generated_portrait_2002: BTreeSet<PortraitFile>,
    /// Whether each runtime-made character (`Make New Character`, opcode 19)
    /// has an exact `"HEAD"` bone binding (`0x4e7824`): `Some(true)` when
    /// every candidate wardrobe pick binds `"HEAD"`, `Some(false)` when none
    /// does, or `None` when the wardrobe mixes both (depends on unmodeled
    /// wardrobe order). Kept out of [`World::encode`] so snapshot format 32's
    /// wire bytes stay unchanged; `sims_vm::boot::save::Saved` preserves it
    /// across lot save/restore.
    #[serde(skip)]
    pub made_portrait_head: BTreeMap<u32, Option<bool>>,
    /// Runtime-made pet GUIDs whose immediate `0x44b126` (`0x4e8c5d`) render
    /// placed the pet and reached `0x4e7824` while [`World::made_portrait_head`]
    /// was `None`, leaving whether `0x44b126` cached the portrait or wrote
    /// `BMP_` 2002 unknown until a later `UI Effect` or `Dialog` queries it.
    /// Kept out of [`World::encode`] so snapshot format 32's wire bytes stay
    /// unchanged; `sims_vm::boot::save::Saved` preserves it across save/restore.
    #[serde(skip)]
    pub ambiguous_portraits: BTreeSet<u32>,
    /// Lazy `.ndx`-indexed skeletons populated at runtime (`0x5a0384` →
    /// `0x59f18c`–`0x59f19f` / `0x5a389b`): maps skeleton name to
    /// `Some(catalog_location)` when loaded directly or filled as a sibling by
    /// another catalog's load, or `None` when a lazy lookup failed so later
    /// catalog loads cannot overwrite it. Kept out of [`World::encode`] to
    /// preserve snapshot format 32; `sims_vm::boot::save::Saved` preserves it.
    #[serde(skip)]
    pub loaded_indexed_skeletons: CowBox<BTreeMap<String, Option<String>>>,
    /// Lazy `.ndx`-indexed appearances populated at runtime (`0x5a044d` →
    /// `0x5a38da` → `0x59f35f`): maps lowercased appearance name to
    /// `Some(has_head)` when loaded directly or filled as a sibling by another
    /// catalog's load, or `None` when a lazy lookup failed so later catalog
    /// loads cannot overwrite it. Kept out of [`World::encode`] to preserve
    /// snapshot format 32; `sims_vm::boot::save::Saved` preserves it.
    #[serde(skip)]
    pub loaded_indexed_suits: CowBox<BTreeMap<String, Option<bool>>>,
    /// Per-suit required `"HEAD"` mesh bone lists from the first `.ndx` `.bcf`
    /// catalog that registered each runtime-loaded suit (`0x59f34c..0x59f35f`),
    /// so duplicate suit names across catalogs preserve the winning catalog's
    /// mesh requirements (`0x599f8a..0x59a01c`). Kept out of [`World::encode`]
    /// to preserve snapshot format 32; `sims_vm::boot::save::Saved` preserves it.
    #[serde(skip)]
    pub loaded_indexed_suit_bones: CowBox<BTreeMap<String, Vec<Vec<String>>>>,
    /// Winning `.bcf` catalog location (`Resource::location`) for each
    /// runtime-loaded `.ndx` suit in [`World::loaded_indexed_suits`]
    /// (`0x59f34c..0x59f35f`). Kept out of [`World::encode`] to preserve
    /// snapshot format 32; `sims_vm::boot::save::Saved` preserves it.
    #[serde(skip)]
    pub loaded_indexed_suit_catalogs: CowBox<BTreeMap<String, String>>,
    /// `STR# 200` outfit rows rewritten by `Make New Character` (`0x40d183`,
    /// `0x40d4e7`, `0x40a5e2` rows 2 and 30–34, `0x40a667` rows 30 and 34,
    /// `0x40ac57` rows 1, 2, and 15–18) for runtime-made characters, kept out
    /// of [`World::characters`] / [`World::encode`] to preserve snapshot format
    /// 32; `sims_vm::boot::save::Saved` preserves it.
    #[serde(skip)]
    pub made_outfits: CowBox<BTreeMap<u32, BTreeMap<usize, String>>>,
    /// Per-person live `cTSPerson` attachment slots (`[ebx + 0x258]` head,
    /// `[ebx + 0x25c]` body & body_alt, `[ebx + 0x268]` left & right extras,
    /// `[ebx + 0x274]` accessories), cached dressing guard (`[ebx + 0x1b0..0x1bc]`),
    /// and cached career workwear (`[esi + 0xb2c..0xbc8]`).
    /// Kept out of [`World::encode`] to preserve snapshot format 32;
    /// `sims_vm::boot::save::Saved` preserves it across save/restore.
    #[serde(skip)]
    pub person_outfits: CowMap<u16, PersonOutfit>,
    /// Compact bitmask consolidating the four `[object + 0x128]` scratch
    /// destination pointer states (`SCRATCH_PTR_SET`, `SCRATCH_PTR_SET_TO_NEXT`,
    /// `SCRATCH_PTR_EXPRESSION`, `SCRATCH_PTR_ARG_SLOT`). Kept out of
    /// [`World::encode`] to preserve snapshot format 32; `sims_vm::boot::save::Saved`
    /// preserves it across save/restore.
    #[serde(skip)]
    pub scratch_ptrs: ScratchPtrs,
    /// Appearance names newly inserted into `AvatarRegistry`'s hash table by
    /// runtime `.bcf` catalog loads (`0x59f320` → `0x5a1fb1`) that were not
    /// already present in startup eager or `.ndx` registrations, in exact
    /// insertion order. Kept out of [`World::encode`] to preserve snapshot
    /// format 32; `sims_vm::boot::save::Saved` preserves it across save/restore.
    #[serde(skip)]
    pub runtime_added_suits: Vec<String>,
    /// First-call snapshot of `AvatarRegistry`'s appearance hash-table walk
    /// (`0x409255` → `0x6e48a0`, skipping `"suit-*"`), cached for the rest of
    /// the session once any generated-outfit matcher runs. Kept out of
    /// [`World::encode`] to preserve snapshot format 32;
    /// `sims_vm::boot::save::Saved` preserves it across save/restore.
    #[serde(skip)]
    pub suit_scan_cache: Option<CowBox<Vec<String>>>,
    /// Lazily maintained reverse index from GUID to lowest type ID in
    /// [`World::types`], stored behind [`Arc`] so [`World::clone`] is `O(1)`.
    #[doc(hidden)]
    #[serde(skip)]
    pub types_by_guid: TypesByGuidCache,
    /// Per-object bitmask of lower stack frame depths modified outside
    /// top-frame execution (`idle`, `go_to_slot`, `notify`, `wake`, `create`)
    /// so `sync_top_frame` flushes them at the exact same point full
    /// `sync_frames` would have.
    #[doc(hidden)]
    #[serde(skip)]
    pub dirty_frames: CowBox<BTreeMap<u16, u64>>,
    /// Per-family `FAMI` flags (`+0x138`, keyed by family ID) read by scope 24
    /// fields 7 (`0x425c5e`, bit 0) and 8 (`0x425cb4`, bit 1). Kept out of
    /// [`World::encode`] to preserve snapshot format 32.
    #[serde(skip)]
    pub family_flags: BTreeMap<i32, u32>,
    /// The house change Generic Sims Call 17 asked for and the shell has
    /// not yet carried out ([`TripRequest`]). Kept out of [`World::encode`]
    /// to preserve snapshot format 32: the original keeps it in the game
    /// object, not in the house file.
    #[serde(skip)]
    pub trip_request: Option<TripRequest>,
    /// The frame that asked for [`World::trip_request`] (Generic Sims Call
    /// 17 in a tree its caller was running), when one did. While the
    /// caller's stack still holds it, the rest of that tree is the tail the
    /// trip home runs. The original needs no such record: the stack goes
    /// into the house file the departure saves, and the tail runs when the
    /// trip home reloads the house (the Go Downtown plugin's routines 23,
    /// 21, 20 and 21). The port also makes requests with no tree behind
    /// them (an API's routine 17), and a tree can finish before the
    /// departure; the return then does the tail's work itself. Not a field
    /// of [`TripRequest`], which other crates write as literals. Kept out
    /// of [`World::encode`] like the request.
    #[serde(skip)]
    pub trip_request_tail: Option<TripTail>,
    /// The interface's indicator refresh queues ([`IndicatorQueues`]).
    /// The house file does not hold them. Kept out of [`World::encode`] to
    /// preserve snapshot format 32; `sims_vm::boot::save::Saved` keeps
    /// them across lot save/restore.
    #[serde(skip)]
    pub indicator_queues: IndicatorQueues,
    /// The highest object ID freed since the lot was loaded. The
    /// registry's table of objects (registry +0x18, slot `id - 1`) grows
    /// to each ID it registers and a deletion only clears the slot
    /// (0x4438b4), so the table's length is the larger of this and the
    /// highest ID held ([`World::registry_len`]). The house file does
    /// not hold it. Kept out of [`World::encode`] to preserve snapshot
    /// format 32; `sims_vm::boot::save::Saved` keeps it across lot
    /// save/restore.
    #[serde(skip)]
    pub highest_freed: u16,
    /// The simulator's neighborhood requests ([`NeighborhoodRequest`],
    /// `cSimulator + 0x1a4`), in the order they were queued. Generic Sims
    /// Call routines 39 and 40 queue and collect them; the idle loop
    /// serves and ages them after each lot update. Neither the house file
    /// nor the simulator's own save holds the list (the `SIMI` reader and
    /// writer never touch +0x1a4), so it is kept out of [`World::encode`]
    /// and [`World::hash`], and a lot loaded or restored starts without it.
    #[serde(skip)]
    pub neighborhood_requests: Vec<NeighborhoodRequest>,
    /// The uniform scale each person's body node holds (node `+0x68`), for
    /// each person whose node holds one other than the identity. A person
    /// with no entry is at the identity, 1.0. The person's tick samples it
    /// from person data word 85 ([`World::sample_body_scale`],
    /// `0x45cca8..0x45cd0b`) and keeps it when a later sample is skipped.
    /// A new node starts at the identity (0x5a0646), whether the person is
    /// made or read by a load, and no save holds the scale. So it is kept
    /// out of [`World::encode`] and [`World::hash`], as runtime state: a
    /// clone of the world carries it (the tick's rollback, a captured
    /// lot, a `sims_vm::boot::save::Saved` handed over in memory), and so
    /// do [`World::encode_snapshot`] and the co-op snapshot, but a load,
    /// or a `Saved` read from its bytes, starts every person at 1.0.
    #[serde(skip)]
    pub body_scales: BTreeMap<u16, sims_core::F32>,
}
