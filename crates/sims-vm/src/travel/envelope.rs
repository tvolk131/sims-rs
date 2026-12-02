//! The active-trip envelope (`TRVL`): what a trip persists in the home lot's row while the household is away, its versions, and its encoding.

use super::*;

/// Magic prefix and format version for persisted active-trip envelopes stored
/// in `NEIGHBORHOOD_LOTS[(neighborhood_id, home_house)]` while a household is
/// away from home. Because `Saved::decode` expects `Saved::FORMAT` (`9u32`) LE, this
/// envelope simultaneously persists the authoritative trip record atomically
/// with `secondary_house` AND prevents `lifecycle::enter_lot` from opening or
/// overwriting the frozen home lot while the trip is active.
const TRAVEL_ENVELOPE_MAGIC: &[u8; 4] = b"TRVL";
/// The version new envelopes are written with.
///
/// - Version 2: a date's departure left the companion's token in the
///   leader's inventory ([`write_companion_token`]), which an abort takes
///   back. Version 1 envelopes, from before, are still read; their
///   departure wrote no token, so an abort leaves the leader's tokens alone.
/// - Version 3: the baseline's made types are in the order made, with the
///   layout unchanged. A build that keeps them by GUID refuses it, rather
///   than reading it and writing it back in GUID order
///   (`docs/decisions/20261123-made-types-order-format-bumps.md`).
/// - Version 4: the payload is followed by the trip's [`ArrivalFamily`],
///   which decides the family the destination's game holds. A build that
///   does not know it refuses the trip. Versions 1 to 3 are still read, and
///   their arrival family is worked out ([`ArrivalFamily::derived`]).
/// - Version 5: the arrival family is followed by whether the departure
///   left saved-state tokens (kind 2) in the travelers' inventories
///   ([`PersistedTravelRecord::departure_tokens`], the neighbor ids whose
///   inventories got them). Versions 1 to 4 are
///   still read, and their departure left none.
/// - Version 6: the departure tokens are followed by the GUID of the
///   person whose frozen stack holds the rest of the tree that asked for
///   the trip ([`PersistedTravelRecord::departure_tail`]). Versions 1 to 5
///   are still read, and their trip home does that tail's work.
/// - Version 7: the departure tail is followed by what the departure's
///   arrival was built from in the running game
///   ([`PersistedTravelRecord::departure_inputs`]: the host clock, the C
///   runtime's stream and the skeleton files read), so a resumed trip
///   rebuilds the arrival the departure made. They are `None` once a
///   resume found the neighborhood changed since the leg. Versions 1 to 6
///   are still read, and their resume starts the game thread afresh, as
///   before.
/// - Version 8: the arrival inputs are followed by the avatar registry's
///   state the arrival was built with ([`AvatarCaches`]) and the game's
///   action serial, `None` when the inputs are. A version 7 trip's resume
///   keeps the arrival lot's own registry state and serial, as before.
/// - Version 9: the avatar state is followed by the types whose instance
///   lists the game had made on the lot the leg left
///   ([`PersistedTravelRecord::instance_types`]), in key order, each once.
///   Unlike the inputs, a resume after the neighborhood changed keeps
///   them. A version 8 trip's resume gives the arrival lot the lists its
///   own load makes, as before.
/// - Version 10: the instance list types are followed by each traveler
///   snapshot's live outfit attachment metadata (`PersonOutfitMeta`:
///   `initialized`, attachment `order`, and canonical winning `catalog`) and
///   `AvatarCaches::suit_catalogs`. A version 9 trip's resume keeps order 0
///   and empty catalog maps, as before.
/// - Version 11: the outfit metadata is followed by each family's `FAMI`
///   flags at departure (`PersistedTravelRecord::baseline_family_flags`), in
///   family-id order, each once. A version 2..=10 trip's resume upgrades the
///   envelope to version 11 with the current neighborhood's family flags.
/// - Version 12: the family flags are followed by whether this trip leg
///   departed from a residential lot (`PersistedTravelRecord::origin_is_residential`,
///   `true` on home departures and `false` on onward destination-to-destination
///   legs) so resuming an interrupted leg selects the exact native travel splash
///   variant (`0x441f49` vs `0x441f58`). Versions 1..=11 default to `true`.
pub(super) const TRAVEL_ENVELOPE_VERSION: u32 = 12;
/// The oldest envelope version still read; the payload is the same.
const OLDEST_TRAVEL_ENVELOPE_VERSION: u32 = 1;
/// The first version whose date departure wrote the companion's token.
pub(super) const COMPANION_TOKEN_ENVELOPE_VERSION: u32 = 2;
/// The first version whose baseline keeps made types in the order made. An
/// older one reads them back in GUID order, as its build wrote them.
const MADE_ORDER_ENVELOPE_VERSION: u32 = 3;
/// The first version that records the trip's [`ArrivalFamily`].
const ARRIVAL_FAMILY_ENVELOPE_VERSION: u32 = 4;
/// The first envelope version that records whether the departure left the
/// travelers' saved-state tokens (kind 2) in their inventories, as Generic
/// Sims Call 17 writes them (0x45a22d). The trip home and an aborted trip
/// take them back out only when it did.
const TRIP_TOKEN_ENVELOPE_VERSION: u32 = 5;
/// The first envelope version that records the person whose frozen stack
/// holds the asking tree's tail ([`PersistedTravelRecord::departure_tail`]).
const TRIP_TAIL_ENVELOPE_VERSION: u32 = 6;
/// The first envelope version that records the arrival's inputs from the
/// running game ([`PersistedTravelRecord::departure_inputs`]).
const ARRIVAL_INPUTS_ENVELOPE_VERSION: u32 = 7;
/// The first envelope version that records the avatar registry's state
/// with the arrival inputs ([`ArrivalInputs::avatar`]).
const AVATAR_CACHES_ENVELOPE_VERSION: u32 = 8;
/// The first envelope version that records the game's instance list types
/// ([`PersistedTravelRecord::instance_types`]).
const INSTANCE_LISTS_ENVELOPE_VERSION: u32 = 9;
/// The first envelope version that records traveler live outfit metadata
/// (`PersonOutfitMeta`) and runtime-loaded `.ndx` suit catalog locations
/// (`AvatarCaches::suit_catalogs`).
const OUTFIT_META_ENVELOPE_VERSION: u32 = 10;
/// The first envelope version that records each family's `FAMI` flags alongside
/// the leg's merge baseline ([`PersistedTravelRecord::baseline_family_flags`]).
const FAMILY_FLAGS_ENVELOPE_VERSION: u32 = 11;
/// The first envelope version that records whether this leg departed from a
/// residential lot ([`PersistedTravelRecord::origin_is_residential`]).
const ORIGIN_ENVELOPE_VERSION: u32 = 12;

static NEXT_TRIP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Live per-traveler snapshot carried across the home ↔ destination boundary
/// (and persisted in the REDB `TRVL` envelope for crash/restart recovery).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct LiveTravelerSnapshot {
    pub(super) guid: u32,
    pub(super) neighbor_id: i16,
    pub(super) is_household_member: bool,
    pub(super) home_object_id: Option<u16>,
    pub(super) motives: [f32; 16],
    pub(super) previous_motives: [f32; 16],
    pub(super) person_data: Vec<i16>,
    pub(super) accessories: Vec<Accessory>,
    pub(super) outfit: Option<PersonOutfit>,
    pub(super) made_outfits: Option<BTreeMap<usize, String>>,
    pub(super) had_hotel_key_before_trip: bool,
}

/// Departure neighborhood snapshot used as the 3-way merge base when
/// `return_from_destination` reconciles destination changes against a
/// `StoredNeighborhood` that advanced due to unrelated concurrent writes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct DepartureBaseline {
    pub(super) revision: u64,
    pub(super) neighbors: Vec<Option<sims_formats::neighborhood::Neighbor>>,
    pub(super) inventories: Vec<Option<sims_formats::neighborhood::Inventory>>,
    pub(super) type_attributes: Option<sims_formats::tatt::Tatt>,
    pub(super) made_characters: sims_sim::characters::Characters,
    pub(super) home_family_members: Vec<u32>,
    pub(super) home_family_budget: i32,
}

impl DepartureBaseline {
    pub(super) fn from_stored(
        stored: &StoredNeighborhood,
        committed_revision: u64,
        home_family: u16,
    ) -> Self {
        let (members, budget) = stored
            .families
            .get(&home_family)
            .map(|f| (f.members.clone(), f.budget))
            .unwrap_or_default();
        Self {
            revision: committed_revision,
            neighbors: stored.neighbors.clone(),
            inventories: stored.inventories.clone(),
            type_attributes: stored.type_attributes.clone(),
            made_characters: stored.made_characters.clone(),
            home_family_members: members,
            home_family_budget: budget,
        }
    }
}

/// Active-trip envelope persisted atomically in
/// `NEIGHBORHOOD_LOTS[(neighborhood_id, home_house)]` while away.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct PersistedTravelRecord {
    pub(super) trip_id: u128,
    pub(super) is_date: bool,
    pub(super) view_centre: Option<[i8; 2]>,
    pub(super) session: TravelSession,
    pub(super) baseline: DepartureBaseline,
    pub(super) departure_snapshots: Vec<LiveTravelerSnapshot>,
    pub(super) frozen_home_bytes: Vec<u8>,
    /// The envelope version the trip was written with (not in the
    /// payload; the header holds it). A trip written again keeps it.
    #[serde(skip)]
    pub(super) version: u32,
    /// The trip's arrival family, written after the payload from version 4
    /// on; `None` for an older trip.
    #[serde(skip)]
    pub(super) arrival: Option<ArrivalFamily>,
    /// The neighbor ids whose inventories the departure left saved-state
    /// tokens (kind 2) in (routine 17, 0x45a22d), written after the arrival
    /// family from version 5 on; empty for an older trip. A trip's return
    /// or abort takes kind-2 tokens out of these only, so a traveler routine
    /// 17 did not save (a trip that wrote none, or a companion that was not
    /// on the lot) keeps the ones it already held.
    #[serde(skip)]
    pub(super) departure_tokens: Vec<i16>,
    /// The GUID of the person whose frozen stack holds the rest of the tree
    /// that asked for the trip (Generic Sims Call 17 in a frame, see
    /// [`World::trip_request_tail`]), written after the departure tokens
    /// from version 6 on; `None` for a trip an API asked for, or an older
    /// trip. Its trip home leaves the saved-state tokens to that tail.
    #[serde(skip)]
    pub(super) departure_tail: Option<u32>,
    /// What the leg's arrival was built from in the running game (the lot
    /// it left), written after the departure tail from version 7 on;
    /// `None` for an older trip, or for one resumed after the
    /// neighborhood changed. A resume builds the arrival from them only
    /// while the neighborhood is still at the revision the leg committed
    /// (`baseline.revision`): the destination is then as the leg read it,
    /// and so the arrival is the one the leg made. After any other commit
    /// (an edit to the destination, say) the resume starts the game thread
    /// afresh, as for an older trip, and records `None`, so a later resume
    /// rebuilds the same arrival.
    #[serde(skip)]
    pub(super) departure_inputs: Option<ArrivalInputs>,
    /// The types whose instance lists the game had made on the lot the leg
    /// left ([`instance_types`]), written after the avatar state from
    /// version 9 on; `None` for an older trip. Unlike
    /// [`PersistedTravelRecord::departure_inputs`], a resume after the
    /// neighborhood changed keeps them: they are the game's, whatever the
    /// destination now holds.
    #[serde(skip)]
    pub(super) instance_types: Option<BTreeSet<u32>>,
    /// Each family's `FAMI` flags at the start of this leg (matching
    /// [`Self::baseline`]), written after the outfit metadata from
    /// version 11 on; `None` for an older envelope.
    #[serde(skip)]
    pub(super) baseline_family_flags: Option<BTreeMap<i32, u32>>,
    /// Whether this trip leg departed from a residential lot (`true`) or from
    /// another travel destination (`false`), written from version 12 on.
    #[serde(skip)]
    pub(super) origin_is_residential: bool,
}

pub(super) fn stored_family_flags(stored: &StoredNeighborhood) -> BTreeMap<i32, u32> {
    stored
        .families
        .iter()
        .map(|(&id, fam)| (i32::from(id), fam.flags))
        .collect()
}

impl PersistedTravelRecord {
    /// The trip's arrival family: [`ArrivalFamily::Group`] where 0x4f1ae9
    /// makes no arrival, whatever was recorded; else the recorded one, or
    /// for a trip from before version 4 the one [`ArrivalFamily::derived`]
    /// works out from the household's members (`household`). `zoning` is
    /// the neighborhood's lot zoning.
    pub(super) fn arrival_family(
        &self,
        household: &[u32],
        zoning: &BTreeMap<i16, i32>,
    ) -> ArrivalFamily {
        let (destination, house) = (self.session.destination, self.session.destination_house);
        if !has_native_arrival(destination, house, zoning) {
            return ArrivalFamily::Group;
        }
        self.arrival.unwrap_or_else(|| {
            let travelers: Vec<u32> = self.session.travelers.iter().map(|t| t.guid).collect();
            ArrivalFamily::derived(
                destination,
                house,
                zoning,
                self.is_date,
                &travelers,
                household,
            )
        })
    }
}

fn mix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

pub(super) fn alloc_trip_id(
    store_id: u128,
    instance_id: u128,
    revision: u64,
    home_house: u32,
    dest_house: u32,
    home_family: u16,
) -> u128 {
    let seq = NEXT_TRIP_SEQ.fetch_add(1, Ordering::Relaxed);
    let hi = mix64(
        (store_id as u64)
            ^ ((instance_id >> 64) as u64)
            ^ revision.rotate_left(17)
            ^ ((u64::from(home_house) << 32) | u64::from(dest_house)),
    );
    let lo = mix64(
        ((store_id >> 64) as u64)
            ^ (instance_id as u64)
            ^ seq.rotate_left(29)
            ^ u64::from(home_family),
    );
    let id = (u128::from(hi) << 64) | u128::from(lo);
    if id == 0 { 1 } else { id }
}

pub(super) fn trip_binding_tag(store_id: u128, trip_id: u128) -> [u8; 32] {
    let w0 = mix64((store_id as u64) ^ (trip_id as u64) ^ 0x5452_564c_0001);
    let w1 = mix64(((store_id >> 64) as u64) ^ ((trip_id >> 64) as u64) ^ 0x5452_564c_0002);
    let w2 = mix64(
        (store_id as u64).rotate_left(19) ^ (trip_id as u64).rotate_left(13) ^ 0x5452_564c_0003,
    );
    let w3 = mix64(
        ((store_id >> 64) as u64).rotate_left(7)
            ^ ((trip_id >> 64) as u64).rotate_left(23)
            ^ 0x5452_564c_0004,
    );
    let mut out = [0u8; 32];
    out[0..8].copy_from_slice(&w0.to_le_bytes());
    out[8..16].copy_from_slice(&w1.to_le_bytes());
    out[16..24].copy_from_slice(&w2.to_le_bytes());
    out[24..32].copy_from_slice(&w3.to_le_bytes());
    if out == [0u8; 32] {
        out[0] = 1;
    }
    out
}

pub(super) fn is_travel_envelope(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && &bytes[0..4] == TRAVEL_ENVELOPE_MAGIC
}

pub(super) fn encode_travel_envelope(
    record: &PersistedTravelRecord,
) -> Result<Vec<u8>, TravelError> {
    let payload = postcard::to_allocvec(record)
        .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
    let mut out = Vec::with_capacity(9 + payload.len());
    out.extend_from_slice(TRAVEL_ENVELOPE_MAGIC);
    out.extend_from_slice(&record.version.to_le_bytes());
    out.extend_from_slice(&payload);
    if record.version >= ARRIVAL_FAMILY_ENVELOPE_VERSION {
        let arrival = record.arrival.ok_or_else(|| {
            TravelError::Lot(format!(
                "a version {} travel envelope needs the trip's arrival family",
                record.version
            ))
        })?;
        let tail = postcard::to_allocvec(&arrival)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= TRIP_TOKEN_ENVELOPE_VERSION {
        let tail = postcard::to_allocvec(&record.departure_tokens)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= TRIP_TAIL_ENVELOPE_VERSION {
        let tail = postcard::to_allocvec(&record.departure_tail)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= ARRIVAL_INPUTS_ENVELOPE_VERSION {
        let tail = postcard::to_allocvec(&record.departure_inputs)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= AVATAR_CACHES_ENVELOPE_VERSION {
        let avatar = record.departure_inputs.as_ref().and_then(|inputs| {
            inputs
                .avatar
                .as_ref()
                .map(|avatar| (avatar, inputs.action_serial))
        });
        let tail = postcard::to_allocvec(&avatar)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= INSTANCE_LISTS_ENVELOPE_VERSION {
        let types: Option<Vec<u32>> = record
            .instance_types
            .as_ref()
            .map(|types| types.iter().copied().collect());
        let tail = postcard::to_allocvec(&types)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= OUTFIT_META_ENVELOPE_VERSION {
        let outfit_metas: Vec<Option<sims_sim::PersonOutfitMeta>> = record
            .departure_snapshots
            .iter()
            .map(|snap| snap.outfit.as_ref().map(PersonOutfit::meta))
            .collect();
        let suit_catalogs = record
            .departure_inputs
            .as_ref()
            .and_then(|inputs| inputs.avatar.as_ref().map(|avatar| &avatar.suit_catalogs));
        let tail = postcard::to_allocvec(&(outfit_metas, suit_catalogs))
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= FAMILY_FLAGS_ENVELOPE_VERSION {
        let flags: Option<Vec<(i32, u32)>> = record
            .baseline_family_flags
            .as_ref()
            .map(|flags| flags.iter().map(|(&id, &f)| (id, f)).collect());
        let tail = postcard::to_allocvec(&flags)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    if record.version >= ORIGIN_ENVELOPE_VERSION {
        let tail = postcard::to_allocvec(&record.origin_is_residential)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&tail);
    }
    Ok(out)
}

pub(super) fn decode_travel_envelope(bytes: &[u8]) -> Result<PersistedTravelRecord, TravelError> {
    if !is_travel_envelope(bytes) {
        return Err(TravelError::SessionMismatch(
            "home lot does not hold an active away-from-home travel envelope".into(),
        ));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if !(OLDEST_TRAVEL_ENVELOPE_VERSION..=TRAVEL_ENVELOPE_VERSION).contains(&version) {
        return Err(TravelError::SessionMismatch(format!(
            "unsupported travel envelope version {version} (expected \
             {OLDEST_TRAVEL_ENVELOPE_VERSION} to {TRAVEL_ENVELOPE_VERSION})"
        )));
    }
    let (mut record, mut rest) = postcard::take_from_bytes::<PersistedTravelRecord>(&bytes[8..])
        .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
    if version >= ARRIVAL_FAMILY_ENVELOPE_VERSION {
        let (arrival, after) = postcard::take_from_bytes::<ArrivalFamily>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        record.arrival = Some(arrival);
        rest = after;
    }
    if version >= TRIP_TOKEN_ENVELOPE_VERSION {
        let (departure_tokens, after) = postcard::take_from_bytes::<Vec<i16>>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        record.departure_tokens = departure_tokens;
        rest = after;
    }
    if version >= TRIP_TAIL_ENVELOPE_VERSION {
        let (departure_tail, after) = postcard::take_from_bytes::<Option<u32>>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        record.departure_tail = departure_tail;
        rest = after;
    }
    if version >= ARRIVAL_INPUTS_ENVELOPE_VERSION {
        let (inputs, after) = postcard::take_from_bytes::<Option<ArrivalInputs>>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        record.departure_inputs = inputs;
        rest = after;
    }
    if version >= AVATAR_CACHES_ENVELOPE_VERSION {
        let (avatar, after) = postcard::take_from_bytes::<Option<(AvatarCaches, Option<i32>)>>(
            rest,
        )
        .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        match (&mut record.departure_inputs, avatar) {
            (Some(inputs), avatar) => {
                (inputs.avatar, inputs.action_serial) =
                    avatar.map_or((None, None), |(a, s)| (Some(a), s));
            }
            (None, None) => {}
            (None, Some(_)) => {
                return Err(TravelError::SessionMismatch(
                    "corrupt travel envelope: avatar state without arrival inputs".into(),
                ));
            }
        }
        rest = after;
    }
    if version >= INSTANCE_LISTS_ENVELOPE_VERSION {
        let (types, after) = postcard::take_from_bytes::<Option<Vec<u32>>>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        // Written in key order, each type once: anything else was not
        // written by this build, and is refused rather than read as a set.
        if let Some(types) = &types
            && !types.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err(TravelError::SessionMismatch(
                "corrupt travel envelope: instance list types out of order".into(),
            ));
        }
        record.instance_types = types.map(BTreeSet::from_iter);
        rest = after;
    }
    if version >= OUTFIT_META_ENVELOPE_VERSION {
        let ((outfit_metas, suit_catalogs), after) = postcard::take_from_bytes::<(
            Vec<Option<sims_sim::PersonOutfitMeta>>,
            Option<BTreeMap<String, String>>,
        )>(rest)
        .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        if outfit_metas.len() != record.departure_snapshots.len() {
            return Err(TravelError::SessionMismatch(
                "corrupt travel envelope: outfit metadata count mismatch".into(),
            ));
        }
        for (snap, meta) in record.departure_snapshots.iter_mut().zip(outfit_metas) {
            match (&mut snap.outfit, meta) {
                (Some(outfit), Some(meta)) => outfit.apply_meta(&meta),
                (None, None) => {}
                _ => {
                    return Err(TravelError::SessionMismatch(
                        "corrupt travel envelope: outfit metadata presence mismatch".into(),
                    ));
                }
            }
        }
        match (
            record
                .departure_inputs
                .as_mut()
                .and_then(|inputs| inputs.avatar.as_mut()),
            suit_catalogs,
        ) {
            (Some(avatar), Some(catalogs)) => avatar.suit_catalogs = catalogs.into(),
            (None, None) => {}
            _ => {
                return Err(TravelError::SessionMismatch(
                    "corrupt travel envelope: avatar suit catalog metadata mismatch".into(),
                ));
            }
        }
        rest = after;
    } else {
        for snap in &mut record.departure_snapshots {
            if let Some(outfit) = &mut snap.outfit {
                outfit.next_attachment_order = outfit.next_attachment_order.max(1);
            }
        }
    }
    if version >= FAMILY_FLAGS_ENVELOPE_VERSION {
        let (flags, after) = postcard::take_from_bytes::<Option<Vec<(i32, u32)>>>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        if let Some(flags) = &flags
            && !flags.windows(2).all(|pair| pair[0].0 < pair[1].0)
        {
            return Err(TravelError::SessionMismatch(
                "corrupt travel envelope: family flags out of order".into(),
            ));
        }
        record.baseline_family_flags = flags.map(BTreeMap::from_iter);
        rest = after;
    }
    if version >= ORIGIN_ENVELOPE_VERSION {
        let (origin_is_residential, after) = postcard::take_from_bytes::<bool>(rest)
            .map_err(|e| TravelError::SessionMismatch(format!("corrupt travel envelope: {e}")))?;
        record.origin_is_residential = origin_is_residential;
        rest = after;
    } else {
        record.origin_is_residential = true;
    }
    if !rest.is_empty() {
        return Err(TravelError::SessionMismatch(format!(
            "corrupt travel envelope: {} trailing byte(s)",
            rest.len()
        )));
    }
    if record.trip_id == 0 || record.trip_id != record.session.trip_id {
        return Err(TravelError::SessionMismatch(
            "corrupt travel envelope: inconsistent trip_id".into(),
        ));
    }
    if version < MADE_ORDER_ENVELOPE_VERSION {
        record.baseline.made_characters.made.sort_by_guid();
    }
    record.version = version;
    Ok(record)
}
