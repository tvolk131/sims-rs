//! The current `Saved`: the migration table, the wire form, the errors, and encoding and decoding.

use super::*;

fn validate_saved_current(record: &str, body: &[u8]) -> Result<(), MigrationError> {
    let _: Saved = decode_postcard_exact(record, FORMAT, body)?;
    Ok(())
}

static SAVED_STEPS: &[MigrationStep] = &[
    MigrationStep {
        from: 6,
        to: 7,
        description: "add Answers::choices_after (None) and deletion_epoch (0)",
        apply: migrate_v6_to_v7,
    },
    MigrationStep {
        from: 7,
        to: 8,
        description: "initialize unencoded format-8 auxiliary portrait/outfit/index/scratch tables",
        apply: migrate_v7_to_v8,
    },
    MigrationStep {
        from: 8,
        to: 9,
        description: "add Dialog kinds 5..=15 SpecialPanels state and queued responses",
        apply: migrate_v8_to_v9,
    },
    MigrationStep {
        from: 9,
        to: 10,
        description: "add format-10 auxiliary World::family_flags for scope 24 fields 7 & 8",
        apply: migrate_v9_to_v10,
    },
    MigrationStep {
        from: 10,
        to: 11,
        description: "add format-11 auxiliary World::indicator_queues (no refreshes; the star pools from where the stars are)",
        apply: migrate_v10_to_v11,
    },
    MigrationStep {
        from: 11,
        to: 12,
        description: "add format-12 World::trip_request and World::trip_request_tail (none)",
        apply: migrate_v11_to_v12,
    },
    MigrationStep {
        from: 12,
        to: 13,
        description: "add format-13 World::highest_freed (0: the table as long as the highest ID held)",
        apply: migrate_v12_to_v13,
    },
    MigrationStep {
        from: 13,
        to: 14,
        description: "add format-14 World::dialogs texts (a waiting kind-3 answer takes the last text)",
        apply: migrate_v13_to_v14,
    },
    MigrationStep {
        from: 14,
        to: 15,
        description: "add format-15 live outfit attachment order/catalog metadata and loaded_indexed_suit_catalogs",
        apply: migrate_v14_to_v15,
    },
    MigrationStep {
        from: 15,
        to: 16,
        description: "add format-16 stored animator placement offsets (+0x8c..+0x94)",
        apply: migrate_v15_to_v16,
    },
    MigrationStep {
        from: 16,
        to: 17,
        description: "add format-17 deferred home-lot joiner recovery state (None)",
        apply: migrate_v16_to_v17,
    },
    MigrationStep {
        from: 17,
        to: 18,
        description: "add format-18 deferred co-op teardown manual-pause/mode sync state (None)",
        apply: migrate_v17_to_v18,
    },
];

/// Registered forward schema migration chain for [`Saved`] (`v6 -> v7 -> v8 -> v9 ->
/// v10 -> v11 -> v12 -> v13 -> v14 -> v15 -> v16 -> v17 -> v18`).
///
/// Expects bytes framed with `[layout: u32 LE][postcard body]` (i.e. after
/// verifying the 4-byte `world_format == sims_sim::SNAPSHOT_FORMAT` header).
pub const SAVED_MIGRATIONS: MigrationRegistry = MigrationRegistry {
    min_version: MIN_FORMAT,
    current_version: FORMAT,
    steps: SAVED_STEPS,
    validate_current: validate_saved_current,
};

/// A lot as it stood between two steps ([`Lot::save`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Saved {
    pub(crate) world: World,
    pub(crate) ticks: u32,
    pub(crate) start: u32,
    pub(crate) answers: Answers,
    pub(crate) fresh: BTreeSet<u16>,
    pub(crate) view_rotation: u8,
    pub(crate) answered: bool,
    pub(crate) house: u32,
    pub(crate) family: u16,
    pub(crate) loaded: [u8; 32],
    /// Format 3 on (view-rotated screen-centre tile pick from format 5).
    pub(crate) view_centre: Option<[i8; 2]>,
    /// Format 4 on: the saved house's opening camera rotation (`0..=3`)
    /// paired with its level-1 road-dash floor IDs (`0x4a87b1`–`0x4a87dc`).
    pub(crate) floor_rotation: u8,
    /// Format 5 on: frozen `(view_rotation, view_centre)` while a dialog tick
    /// awaits replay.
    pub(crate) replay_view: Option<(u8, Option<[i8; 2]>)>,
    /// Format 6 on: last kind 3 dialog text (`[0x6e4ac0]`), Make New Character
    /// catalog names (`0x44b0e8`), and Save Card lot name & description
    /// (`0x50e1f8..0x50e42c`).
    pub(crate) last_dialog_text: String,
    pub(crate) character_names: BTreeMap<u32, String>,
    pub(crate) lot_name: String,
    pub(crate) lot_description: String,
    /// Format 7 on: neighborhood `deletion_epoch` at the time this lot was
    /// saved (`0` for non-REDB saves).
    pub(crate) deletion_epoch: u64,
    /// Format 8 on: generated `BMP_` 2002 writebacks (`0x4e9000`),
    /// runtime-made character `"HEAD"` binding outcomes (`0x4e7824`),
    /// ambiguous `0x44b126` pet renders, runtime-loaded `.ndx` skeletons and
    /// suits (`0x5a0384`, `0x5a044d`), picked Make New Character outfits, live
    /// person attachment slots, and scratch destination pointer states, which
    /// [`World::encode`] omits to keep snapshot format 32's wire bytes
    /// unchanged.
    pub(super) generated_portrait_2002: BTreeSet<PortraitFile>,
    pub(super) made_portrait_head: BTreeMap<u32, Option<bool>>,
    pub(super) ambiguous_portraits: BTreeSet<u32>,
    pub(super) loaded_indexed_skeletons: sims_sim::CowBox<BTreeMap<String, Option<String>>>,
    pub(super) loaded_indexed_suits: sims_sim::CowBox<BTreeMap<String, Option<bool>>>,
    pub(super) loaded_indexed_suit_bones: sims_sim::CowBox<BTreeMap<String, Vec<Vec<String>>>>,
    pub(super) made_outfits: sims_sim::CowBox<BTreeMap<u32, BTreeMap<usize, String>>>,
    pub(super) person_outfits: sims_sim::CowMap<u16, PersonOutfit>,
    pub(super) scratch_ptr_set: BTreeSet<u16>,
    pub(super) scratch_ptr_set_to_next: BTreeSet<u16>,
    pub(super) scratch_ptr_expression: BTreeSet<u16>,
    pub(super) scratch_ptr_arg_slot: BTreeSet<u16>,
    pub(super) runtime_added_suits: Vec<String>,
    pub(super) suit_scan_cache: Option<sims_sim::CowBox<Vec<String>>>,
    /// Format 9 on: registry special-panel slots (`cObjectRegistry +0xe8..=+0x10c`)
    /// and queued special-panel responses for `Dialog` kinds `5..=15`.
    pub(crate) special_panels: SpecialPanels,
    pub(crate) special_panel_responses: VecDeque<SpecialPanelResponse>,
    /// Format 10 on: auxiliary `FAMI` flags (`+0x138`) read by scope 24 fields
    /// 7 and 8 (`None` when upgraded from pre-v10 saves so `Lot::restore` falls
    /// back to the destination lot's loaded family flags).
    pub(crate) family_flags: Option<BTreeMap<i32, u32>>,
    /// Format 11 on: the interface's indicator refresh queues
    /// (`World::indicator_queues`, 0x4448a6, 0x444962), omitted from
    /// [`World::encode`].
    pub(crate) indicator_queues: sims_sim::IndicatorQueues,
    /// Format 12 on: the trip Generic Sims Call 17 asked for that the shell
    /// has not carried out (`World::trip_request`), and the frame that
    /// asked (`World::trip_request_tail`), both omitted from
    /// [`World::encode`]. The original keeps the request in the game object
    /// and leaves the house the same frame, so it never saves one; the port
    /// can save between the two (the shell asks for the transport first).
    pub(crate) trip_request: Option<sims_sim::TripRequest>,
    pub(crate) trip_request_tail: Option<sims_sim::TripTail>,
    /// Format 13 on: the highest object ID freed since the load
    /// (`World::highest_freed`), omitted from [`World::encode`]: the
    /// registry's table of objects keeps a freed slot, and a scheduler
    /// pass runs to the table's length.
    pub(crate) highest_freed: u16,
    /// Format 14 on: the text of each text-entry dialog (kind 3) answered
    /// and not yet read by its caller (`sims_sim::Dialogs::texts`),
    /// omitted from [`World::encode`].
    pub(crate) dialog_texts: BTreeMap<u16, Vec<String>>,
    /// Format 15 on: winning `.bcf` catalog locations for runtime-loaded `.ndx`
    /// suits (`World::loaded_indexed_suit_catalogs`) and per-person live
    /// attachment order / catalog metadata (`PersonOutfitMeta`).
    pub(super) loaded_indexed_suit_catalogs: sims_sim::CowBox<BTreeMap<String, String>>,
    pub(super) person_outfit_meta: BTreeMap<u16, PersonOutfitMeta>,
    /// Format 16 on: non-zero stored animator placement offsets (`+0x8c..+0x94`,
    /// `Animator::offset`), omitted from [`World::encode`]. `None` marks a save
    /// upgraded from pre-v16 formats whose seated container-slot offsets must
    /// be reconstructed from the catalog and slot definitions on restore.
    pub(super) animator_offsets: Option<BTreeMap<u16, [sims_core::F32; 3]>>,
    /// Format 17 on: pending home-lot return joiner recovery record
    /// (`Lot::deferred_joiners`) when homebound reconciliation deferred curb
    /// placement to a running routine-32 departure tail.
    pub(crate) deferred_joiners: Option<crate::travel::DeferredJoiners>,
    /// Format 18 on: deferred co-op teardown manual-pause and panel-mode
    /// reconciliation (`Lot::deferred_offline_sync`) awaiting offline replay
    /// of an interrupted blocking dialog tick.
    pub(crate) deferred_offline_sync: Option<crate::boot::DeferredOfflineSync>,
}

/// Zero-copy serialization view of [`Saved`] whose `animator_offsets` field is
/// derived live from `world.animators` (preserving a legacy `None` marker until
/// a lot restores or edits an animator offset).
#[derive(Serialize)]
struct SavedWire<'a> {
    world: &'a World,
    ticks: u32,
    start: u32,
    answers: &'a Answers,
    fresh: &'a BTreeSet<u16>,
    view_rotation: u8,
    answered: bool,
    house: u32,
    family: u16,
    loaded: &'a [u8; 32],
    view_centre: &'a Option<[i8; 2]>,
    floor_rotation: u8,
    replay_view: &'a Option<(u8, Option<[i8; 2]>)>,
    last_dialog_text: &'a str,
    character_names: &'a BTreeMap<u32, String>,
    lot_name: &'a str,
    lot_description: &'a str,
    deletion_epoch: u64,
    generated_portrait_2002: &'a BTreeSet<PortraitFile>,
    made_portrait_head: &'a BTreeMap<u32, Option<bool>>,
    ambiguous_portraits: &'a BTreeSet<u32>,
    loaded_indexed_skeletons: &'a sims_sim::CowBox<BTreeMap<String, Option<String>>>,
    loaded_indexed_suits: &'a sims_sim::CowBox<BTreeMap<String, Option<bool>>>,
    loaded_indexed_suit_bones: &'a sims_sim::CowBox<BTreeMap<String, Vec<Vec<String>>>>,
    made_outfits: &'a sims_sim::CowBox<BTreeMap<u32, BTreeMap<usize, String>>>,
    person_outfits: &'a sims_sim::CowMap<u16, PersonOutfit>,
    scratch_ptr_set: &'a BTreeSet<u16>,
    scratch_ptr_set_to_next: &'a BTreeSet<u16>,
    scratch_ptr_expression: &'a BTreeSet<u16>,
    scratch_ptr_arg_slot: &'a BTreeSet<u16>,
    runtime_added_suits: &'a Vec<String>,
    suit_scan_cache: &'a Option<sims_sim::CowBox<Vec<String>>>,
    special_panels: &'a SpecialPanels,
    special_panel_responses: &'a VecDeque<SpecialPanelResponse>,
    family_flags: &'a Option<BTreeMap<i32, u32>>,
    indicator_queues: &'a sims_sim::IndicatorQueues,
    trip_request: &'a Option<sims_sim::TripRequest>,
    trip_request_tail: &'a Option<sims_sim::TripTail>,
    highest_freed: u16,
    dialog_texts: &'a BTreeMap<u16, Vec<String>>,
    loaded_indexed_suit_catalogs: &'a sims_sim::CowBox<BTreeMap<String, String>>,
    person_outfit_meta: &'a BTreeMap<u16, PersonOutfitMeta>,
    animator_offsets: Option<BTreeMap<u16, [sims_core::F32; 3]>>,
    deferred_joiners: &'a Option<crate::travel::DeferredJoiners>,
    deferred_offline_sync: Option<crate::boot::DeferredOfflineSync>,
}

pub(super) fn collect_animator_offsets(world: &World) -> BTreeMap<u16, [sims_core::F32; 3]> {
    world
        .animators
        .iter()
        .filter(|(_, a)| a.offset != [sims_core::F32::ZERO; 3])
        .map(|(&id, a)| (id, a.offset))
        .collect()
}

/// Why a lot could not be saved or restored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// The load did not finish, so the lot cannot step.
    Incomplete,
    /// A step failed partway, so the world is not between two steps.
    Halted,
    /// The save is of another house or family than the lot was loaded
    /// with.
    OtherHouse {
        saved: (u32, u16),
        loaded: (u32, u16),
    },
    /// The save is of the same house number and family, but of a lot the
    /// load left otherwise: another neighborhood or house file, or a
    /// version of this program that loads the house differently. A change
    /// to the install's code or tuning alone is not seen.
    OtherLoad,
    /// The bytes are not a save this version reads.
    Format(String),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Incomplete => write!(f, "the lot's load did not finish"),
            Self::Halted => write!(f, "the lot stopped partway through a step"),
            Self::OtherHouse { saved, loaded } => write!(
                f,
                "the save is of house {} (family {}), the lot of house {} (family {})",
                saved.0, saved.1, loaded.0, loaded.1
            ),
            Self::OtherLoad => write!(
                f,
                "the save is of a lot loaded otherwise (another neighborhood or house \
                 file, or a version that loads the house differently)"
            ),
            Self::Format(reason) => write!(f, "not a readable save: {reason}"),
        }
    }
}

impl std::error::Error for SaveError {}

impl Saved {
    /// The saved world.
    pub fn world(&self) -> &World {
        &self.world
    }

    /// Whether this save was migrated from a pre-format-16 payload whose
    /// seated container-slot animator offsets (`+0x8c..+0x94`) must be
    /// reconstructed from the catalog and slot definitions once loaded.
    pub(crate) fn needs_legacy_animator_offsets(&self) -> bool {
        self.animator_offsets.is_none()
    }

    /// Returns a copy of this save whose [`World`] is replaced with `world`,
    /// preserving non-world save metadata and deriving `animator_offsets`
    /// directly from `world` (never inheriting offsets from `self`).
    pub fn with_world(&self, world: World) -> Self {
        let mut out = self.clone();
        out.animator_offsets = Some(collect_animator_offsets(&world));
        out.world = world;
        out.hydrate_world_aux();
        out
    }

    /// Marks this save as lacking persisted animator placement offsets (e.g.,
    /// a legacy [`sims_sim::World::decode_snapshot_parts`] payload written
    /// before offsets were appended) so restoring it into a lot reconstructs
    /// seated container-slot offsets from the catalog and slot definitions.
    pub fn mark_legacy_animator_offsets(&mut self) {
        self.animator_offsets = None;
        for animator in self.world.animators.values_mut() {
            animator.offset = [sims_core::F32::ZERO; 3];
        }
    }

    /// Replaces the pending indicator refreshes and the star pools
    /// (`World::indicator_queues`), for a save whose world came from
    /// elsewhere: the queues of the lot a [`World`] snapshot is spliced
    /// into may name people the world lacks, so it takes the snapshot's
    /// own (`World::decode_snapshot`).
    pub fn set_indicator_queues(&mut self, queues: sims_sim::IndicatorQueues) {
        self.world.indicator_queues = queues.clone();
        self.indicator_queues = queues;
    }

    /// Drops the pending trip request and the frame that asked for it
    /// (format 12's fields, and the world's), for a save the trip itself
    /// writes once it carries the request out: the frozen home lot a
    /// departure keeps, or the visited lot a trip home or on writes back.
    /// Nothing is left for the lot to ask again when it is next loaded.
    pub(crate) fn drop_trip_request(&mut self) {
        self.trip_request = None;
        self.trip_request_tail = None;
        self.world.trip_request = None;
        self.world.trip_request_tail = None;
    }

    /// Forgets every unread text-entry text (`sims_sim::Dialogs::texts`),
    /// for a save whose world was replaced by one that came without them:
    /// each record that holds one then reads an empty text.
    pub fn forget_dialog_texts(&mut self) {
        self.dialog_texts.clear();
        self.world.dialogs.texts.clear();
    }

    /// Forgets any pending home-lot return deferred-joiner recovery record
    /// (`Lot::deferred_joiners`), for a save whose world was replaced by a
    /// world-only payload (`WorldSnapshot`) that does not belong to the open
    /// lot's return tail.
    pub fn forget_deferred_joiners(&mut self) {
        self.deferred_joiners = None;
    }

    /// Whether this save carries a pending home-lot return deferred-joiner
    /// recovery record (`Lot::deferred_joiners`).
    pub fn has_deferred_joiners(&self) -> bool {
        self.deferred_joiners.is_some()
    }

    /// Forgets any pending co-op teardown manual-pause/mode reconciliation
    /// (`Lot::deferred_offline_sync`), for a save whose world was replaced by
    /// a world-only payload (`WorldSnapshot`).
    pub fn forget_deferred_offline_sync(&mut self) {
        self.deferred_offline_sync = None;
    }

    /// Save Card lot name (`0x50e1f8..0x50e42c`).
    pub fn lot_name(&self) -> &str {
        &self.lot_name
    }

    /// Save Card lot description (`0x50e1f8..0x50e42c`).
    pub fn lot_description(&self) -> &str {
        &self.lot_description
    }

    /// The bytes a save store keeps: [`FORMAT`] and the world's snapshot
    /// format (each a little-endian u32), then the canonical encoding
    /// (postcard, as [`World::encode`]).
    ///
    /// Derives `animator_offsets` live from `self.world.animators` so edits or
    /// removals cannot leave stale entries, while preserving the legacy `None`
    /// marker on untouched pre-v16 migrations until restored into a lot.
    pub fn encode(&self) -> Vec<u8> {
        let derived_offsets = collect_animator_offsets(&self.world);
        let animator_offsets = if self.animator_offsets.is_none() && derived_offsets.is_empty() {
            None
        } else {
            Some(derived_offsets)
        };
        let wire = SavedWire {
            world: &self.world,
            ticks: self.ticks,
            start: self.start,
            answers: &self.answers,
            fresh: &self.fresh,
            view_rotation: self.view_rotation,
            answered: self.answered,
            house: self.house,
            family: self.family,
            loaded: &self.loaded,
            view_centre: &self.view_centre,
            floor_rotation: self.floor_rotation,
            replay_view: &self.replay_view,
            last_dialog_text: &self.last_dialog_text,
            character_names: &self.character_names,
            lot_name: &self.lot_name,
            lot_description: &self.lot_description,
            deletion_epoch: self.deletion_epoch,
            generated_portrait_2002: &self.generated_portrait_2002,
            made_portrait_head: &self.made_portrait_head,
            ambiguous_portraits: &self.ambiguous_portraits,
            loaded_indexed_skeletons: &self.loaded_indexed_skeletons,
            loaded_indexed_suits: &self.loaded_indexed_suits,
            loaded_indexed_suit_bones: &self.loaded_indexed_suit_bones,
            made_outfits: &self.made_outfits,
            person_outfits: &self.person_outfits,
            scratch_ptr_set: &self.scratch_ptr_set,
            scratch_ptr_set_to_next: &self.scratch_ptr_set_to_next,
            scratch_ptr_expression: &self.scratch_ptr_expression,
            scratch_ptr_arg_slot: &self.scratch_ptr_arg_slot,
            runtime_added_suits: &self.runtime_added_suits,
            suit_scan_cache: &self.suit_scan_cache,
            special_panels: &self.special_panels,
            special_panel_responses: &self.special_panel_responses,
            family_flags: &self.family_flags,
            indicator_queues: &self.indicator_queues,
            trip_request: &self.trip_request,
            trip_request_tail: &self.trip_request_tail,
            highest_freed: self.highest_freed,
            dialog_texts: &self.dialog_texts,
            loaded_indexed_suit_catalogs: &self.loaded_indexed_suit_catalogs,
            person_outfit_meta: &self.person_outfit_meta,
            animator_offsets,
            deferred_joiners: &self.deferred_joiners,
            deferred_offline_sync: self.deferred_offline_sync,
        };
        let mut out = Vec::with_capacity(8 + 64 * 1024);
        out.extend_from_slice(&FORMAT.to_le_bytes());
        out.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
        postcard::serialize_with_flavor(&wire, postcard::ser_flavors::ExtendFlavor::new(out))
            .expect("encoding to memory cannot fail")
    }

    /// The outfit rows the save carries (person GUID → row → text).
    pub(crate) fn made_outfits(&self) -> &BTreeMap<u32, BTreeMap<usize, String>> {
        &self.made_outfits
    }

    /// Keeps only the outfit rows `keep` is true for (person GUID and its
    /// rows), in the save and in its world.
    pub(crate) fn retain_made_outfits(
        &mut self,
        mut keep: impl FnMut(u32, &BTreeMap<usize, String>) -> bool,
    ) {
        self.made_outfits.retain(|&guid, rows| keep(guid, rows));
        self.world
            .made_outfits
            .retain(|&guid, rows| keep(guid, rows));
    }

    /// Keeps only the people's outfits (object ID → outfit) `keep` is
    /// true for, in the save and in its world.
    pub(crate) fn retain_person_outfits(&mut self, keep: impl Fn(u16) -> bool) {
        self.person_outfits.retain(|&id, _| keep(id));
        self.person_outfit_meta.retain(|&id, _| keep(id));
        self.world.person_outfits.retain(|&id, _| keep(id));
    }

    /// Runs `change` on the outfit rows in the save and on those in its
    /// world.
    pub(crate) fn change_made_outfits(
        &mut self,
        change: impl Fn(&mut BTreeMap<u32, BTreeMap<usize, String>>),
    ) {
        change(&mut self.made_outfits);
        change(&mut self.world.made_outfits);
    }

    fn hydrate_world_aux(&mut self) {
        self.world.generated_portrait_2002 = self.generated_portrait_2002.clone();
        self.world.made_portrait_head = self.made_portrait_head.clone();
        self.world.ambiguous_portraits = self.ambiguous_portraits.clone();
        self.world.loaded_indexed_skeletons = self.loaded_indexed_skeletons.clone();
        self.world.loaded_indexed_suits = self.loaded_indexed_suits.clone();
        self.world.loaded_indexed_suit_bones = self.loaded_indexed_suit_bones.clone();
        self.world.loaded_indexed_suit_catalogs = self.loaded_indexed_suit_catalogs.clone();
        self.world.made_outfits = self.made_outfits.clone();
        for (&id, outfit) in &mut self.person_outfits {
            if let Some(meta) = self.person_outfit_meta.get(&id) {
                outfit.apply_meta(meta);
            } else {
                outfit.next_attachment_order = outfit.next_attachment_order.max(1);
            }
        }
        self.world.person_outfits = self.person_outfits.clone();
        self.world.scratch_ptrs = sims_sim::ScratchPtrs::from_btreesets(
            &self.scratch_ptr_set,
            &self.scratch_ptr_set_to_next,
            &self.scratch_ptr_expression,
            &self.scratch_ptr_arg_slot,
        );
        self.world.runtime_added_suits = self.runtime_added_suits.clone();
        self.world.suit_scan_cache = self.suit_scan_cache.clone();
        if let Some(flags) = &self.family_flags {
            self.world.family_flags = flags.clone();
        }
        self.world.indicator_queues = self.indicator_queues.clone();
        self.world.trip_request = self.trip_request.clone();
        self.world.trip_request_tail = self.trip_request_tail;
        self.world.highest_freed = self.highest_freed;
        self.world.dialogs.texts = self.dialog_texts.clone();
        // One text per record that holds one, whatever the bytes held.
        self.world.dialogs.prune_texts();
        self.dialog_texts = self.world.dialogs.texts.clone();
        for animator in self.world.animators.values_mut() {
            animator.offset = [sims_core::F32::ZERO; 3];
        }
        if let Some(offsets) = &mut self.animator_offsets {
            offsets.retain(|id, &mut offset| {
                if offset != [sims_core::F32::ZERO; 3]
                    && let Some(animator) = self.world.animators.get_mut(id)
                {
                    animator.offset = offset;
                    true
                } else {
                    false
                }
            });
        }
        self.world.mark_all_frame_storage_dirty();
    }

    /// Reads [`Saved::encode`]'s bytes, deterministically migrating supported
    /// older layouts ([`MIN_FORMAT`]..=[`FORMAT`], i.e. `6 -> 7 -> 8 -> 9 -> 10 -> 11 -> 12 -> 13 -> 14 -> 15 -> 16 -> 17 -> 18`) forward
    /// through [`SAVED_MIGRATIONS`]. Truncated payloads, trailing bytes,
    /// unsupported layout versions, and mismatched world formats are refused.
    pub fn decode(bytes: &[u8]) -> Result<Self, SaveError> {
        Self::decode_with_report(bytes).map(|(saved, _)| saved)
    }

    /// Reads [`Saved::encode`]'s bytes from any supported layout version
    /// ([`MIN_FORMAT`]..=[`FORMAT`]) and returns both the decoded [`Saved`]
    /// and its [`MigrationReport`].
    pub fn decode_with_report(bytes: &[u8]) -> Result<(Self, MigrationReport), SaveError> {
        let format = SaveError::Format;
        let (header, body) = bytes
            .split_first_chunk::<8>()
            .ok_or_else(|| format("shorter than its header".into()))?;
        let layout = u32::from_le_bytes(header[..4].try_into().unwrap());
        let world = u32::from_le_bytes(header[4..].try_into().unwrap());
        if world != sims_sim::SNAPSHOT_FORMAT {
            return Err(format(format!(
                "save format {layout} with world format {world}, expected {MIN_FORMAT}..={FORMAT} with {}",
                sims_sim::SNAPSHOT_FORMAT
            )));
        }

        let (mut saved, report) = if layout == FORMAT {
            let decoded: Self = decode_postcard_exact("saved-lot", FORMAT, body)
                .map_err(|e| format(e.to_string()))?;
            (
                decoded,
                MigrationReport {
                    original_version: FORMAT,
                    final_version: FORMAT,
                    steps_applied: 0,
                },
            )
        } else {
            let mut versioned = Vec::with_capacity(4 + body.len());
            versioned.extend_from_slice(&layout.to_le_bytes());
            versioned.extend_from_slice(body);
            let migrated = SAVED_MIGRATIONS
                .migrate_bytes("saved-lot", &versioned)
                .map_err(|error| match error {
                    MigrationError::UnsupportedVersion {
                        found,
                        min_supported,
                        max_supported,
                        ..
                    } => format(format!(
                        "save format {found} with world format {world}, supported \
                         {min_supported}..={max_supported} with {}",
                        sims_sim::SNAPSHOT_FORMAT
                    )),
                    other => format(other.to_string()),
                })?;
            let (_, migrated_body) = migrated
                .encoded
                .split_first_chunk::<4>()
                .expect("migrated bytes always carry 4-byte header");
            let decoded: Self =
                decode_postcard_exact("saved-lot", migrated.final_version, migrated_body)
                    .map_err(|e| format(e.to_string()))?;
            (
                decoded,
                MigrationReport {
                    original_version: migrated.original_version,
                    final_version: migrated.final_version,
                    steps_applied: migrated.steps_applied,
                },
            )
        };
        validate_world_object_ids(&saved.world)?;
        saved.hydrate_world_aux();
        Ok((saved, report))
    }

    /// Reads [`Saved::encode`]'s bytes strictly at [`FORMAT`] without running
    /// older-version forward migrations, still rejecting truncated payloads and
    /// trailing bytes.
    pub fn decode_strict(bytes: &[u8]) -> Result<Self, SaveError> {
        let format = SaveError::Format;
        let (header, body) = bytes
            .split_first_chunk::<8>()
            .ok_or_else(|| format("shorter than its header".into()))?;
        let layout = u32::from_le_bytes(header[..4].try_into().unwrap());
        let world = u32::from_le_bytes(header[4..].try_into().unwrap());
        if layout != FORMAT || world != sims_sim::SNAPSHOT_FORMAT {
            return Err(format(format!(
                "save format {layout} with world format {world}, expected {FORMAT} with {}",
                sims_sim::SNAPSHOT_FORMAT
            )));
        }
        let mut saved: Self =
            decode_postcard_exact("saved-lot", FORMAT, body).map_err(|e| format(e.to_string()))?;
        validate_world_object_ids(&saved.world)?;
        saved.hydrate_world_aux();
        Ok(saved)
    }
}

/// Rejects saves whose world contains the reserved sentinel object ID
/// (`u16::MAX` / `65535`), which native signed-`i16` object registries never
/// emit and `sims_render::Canvas` reserves as `ID_NONE`.
pub(super) fn validate_world_object_ids(world: &World) -> Result<(), SaveError> {
    if world.objects.contains_key(&u16::MAX)
        || world.objects.values().any(|o| o.id == u16::MAX)
        || world.people.contains(&u16::MAX)
        || world.selected() == Some(u16::MAX)
    {
        return Err(SaveError::Format(
            "saved world contains reserved object ID 65535".into(),
        ));
    }
    Ok(())
}
