//! The active-trip envelope (`TRVL`): what a trip persists in the home lot's row while the household is away, its version, and its encoding.

use super::*;

/// Magic prefix and format version for persisted active-trip envelopes stored
/// in `NEIGHBORHOOD_LOTS[(neighborhood_id, home_house)]` while a household is
/// away from home. Because `Saved::decode` expects `Saved::FORMAT` (`9u32`) LE, this
/// envelope simultaneously persists the authoritative trip record atomically
/// with `secondary_house` AND prevents `lifecycle::enter_lot` from opening or
/// overwriting the frozen home lot while the trip is active.
const TRAVEL_ENVELOPE_MAGIC: &[u8; 4] = b"TRVL";
/// The one envelope version this build writes and reads; any other is
/// refused. After the header, the layout is the postcard payload
/// ([`PersistedTravelRecord`]'s serialized fields) followed by, in order:
///
/// 1. the trip's [`ArrivalFamily`];
/// 2. the neighbor ids whose inventories the departure left saved-state
///    tokens (kind 2) in ([`PersistedTravelRecord::departure_tokens`]);
/// 3. the GUID of the person whose frozen stack holds the rest of the tree
///    that asked for the trip ([`PersistedTravelRecord::departure_tail`]);
/// 4. what the leg's arrival was built from in the running game
///    ([`PersistedTravelRecord::departure_inputs`], `None` once a resume
///    found the neighborhood changed since the leg);
/// 5. the avatar registry's state and the game's action serial that go with
///    those inputs ([`ArrivalInputs::avatar`], present exactly when the
///    inputs are);
/// 6. the types whose instance lists the game had made on the lot the leg
///    left ([`PersistedTravelRecord::instance_types`]), in key order, each
///    once;
/// 7. each traveler snapshot's live outfit attachment metadata
///    (`PersonOutfitMeta`) and the avatar state's
///    `AvatarCaches::suit_catalogs`;
/// 8. each family's `FAMI` flags at the start of the leg
///    ([`PersistedTravelRecord::baseline_family_flags`]), in family-id
///    order, each once;
/// 9. whether the leg departed from a residential lot
///    ([`PersistedTravelRecord::origin_is_residential`]).
///
/// Items 5, 6 and 8 are written as postcard `Option`s; every trip this build
/// writes fills them (5 whenever the inputs are present), and an envelope
/// that leaves one out is refused as corrupt.
pub(super) const TRAVEL_ENVELOPE_VERSION: u32 = 12;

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
    /// The trip's arrival family, written after the payload.
    #[serde(skip, default = "arrival_placeholder")]
    pub(super) arrival: ArrivalFamily,
    /// The neighbor ids whose inventories the departure left saved-state
    /// tokens (kind 2) in (routine 17, 0x45a22d), written after the arrival
    /// family. A trip's return
    /// or abort takes kind-2 tokens out of these only, so a traveler routine
    /// 17 did not save (a trip that wrote none, or a companion that was not
    /// on the lot) keeps the ones it already held.
    #[serde(skip)]
    pub(super) departure_tokens: Vec<i16>,
    /// The GUID of the person whose frozen stack holds the rest of the tree
    /// that asked for the trip (Generic Sims Call 17 in a frame, see
    /// [`World::trip_request_tail`]), written after the departure tokens;
    /// `None` for a trip an API asked for. Its trip home leaves the
    /// saved-state tokens to that tail.
    #[serde(skip)]
    pub(super) departure_tail: Option<u32>,
    /// What the leg's arrival was built from in the running game (the lot
    /// it left), written after the departure tail; `None` for a trip
    /// resumed after the neighborhood changed. A resume builds the arrival from them only
    /// while the neighborhood is still at the revision the leg committed
    /// (`baseline.revision`): the destination is then as the leg read it,
    /// and so the arrival is the one the leg made. After any other commit
    /// (an edit to the destination, say) the resume starts the game thread
    /// afresh and records `None`, so a later resume
    /// rebuilds the same arrival.
    #[serde(skip)]
    pub(super) departure_inputs: Option<ArrivalInputs>,
    /// The types whose instance lists the game had made on the lot the leg
    /// left ([`instance_types`]), written after the avatar state. Unlike
    /// [`PersistedTravelRecord::departure_inputs`], a resume after the
    /// neighborhood changed keeps them: they are the game's, whatever the
    /// destination now holds.
    #[serde(skip)]
    pub(super) instance_types: BTreeSet<u32>,
    /// Each family's `FAMI` flags at the start of this leg (matching
    /// [`Self::baseline`]), written after the outfit metadata.
    #[serde(skip)]
    pub(super) baseline_family_flags: BTreeMap<i32, u32>,
    /// Whether this trip leg departed from a residential lot (`true`) or from
    /// another travel destination (`false`), written last.
    #[serde(skip)]
    pub(super) origin_is_residential: bool,
}

/// What the payload's read leaves in [`PersistedTravelRecord::arrival`]
/// until the tail after it is read.
fn arrival_placeholder() -> ArrivalFamily {
    ArrivalFamily::Group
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
    /// makes no arrival, whatever was recorded; else the recorded one.
    /// `zoning` is the neighborhood's lot zoning.
    pub(super) fn arrival_family(&self, zoning: &BTreeMap<i16, i32>) -> ArrivalFamily {
        let (destination, house) = (self.session.destination, self.session.destination_house);
        if has_native_arrival(destination, house, zoning) {
            self.arrival
        } else {
            ArrivalFamily::Group
        }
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
    fn put<T: Serialize + ?Sized>(out: &mut Vec<u8>, value: &T) -> Result<(), TravelError> {
        let bytes = postcard::to_allocvec(value)
            .map_err(|e| TravelError::Lot(format!("encoding active travel envelope: {e}")))?;
        out.extend_from_slice(&bytes);
        Ok(())
    }
    let mut out = Vec::new();
    out.extend_from_slice(TRAVEL_ENVELOPE_MAGIC);
    out.extend_from_slice(&TRAVEL_ENVELOPE_VERSION.to_le_bytes());
    put(&mut out, record)?;
    put(&mut out, &record.arrival)?;
    put(&mut out, &record.departure_tokens)?;
    put(&mut out, &record.departure_tail)?;
    put(&mut out, &record.departure_inputs)?;
    let avatar = record
        .departure_inputs
        .as_ref()
        .map(|inputs| (&inputs.avatar, Some(inputs.action_serial)));
    put(&mut out, &avatar)?;
    let types: Vec<u32> = record.instance_types.iter().copied().collect();
    put(&mut out, &Some(types))?;
    let outfit_metas: Vec<Option<sims_sim::PersonOutfitMeta>> = record
        .departure_snapshots
        .iter()
        .map(|snap| snap.outfit.as_ref().map(PersonOutfit::meta))
        .collect();
    let suit_catalogs = record
        .departure_inputs
        .as_ref()
        .map(|inputs| &inputs.avatar.suit_catalogs);
    put(&mut out, &(outfit_metas, suit_catalogs))?;
    let flags: Vec<(i32, u32)> = record
        .baseline_family_flags
        .iter()
        .map(|(&id, &f)| (id, f))
        .collect();
    put(&mut out, &Some(flags))?;
    put(&mut out, &record.origin_is_residential)?;
    Ok(out)
}

fn corrupt(what: impl std::fmt::Display) -> TravelError {
    TravelError::SessionMismatch(format!("corrupt travel envelope: {what}"))
}

/// Takes the next postcard value from `rest`, advancing it.
fn take<'a, T: Deserialize<'a>>(rest: &mut &'a [u8]) -> Result<T, TravelError> {
    let (value, after) = postcard::take_from_bytes::<T>(rest).map_err(corrupt)?;
    *rest = after;
    Ok(value)
}

pub(super) fn decode_travel_envelope(bytes: &[u8]) -> Result<PersistedTravelRecord, TravelError> {
    if !is_travel_envelope(bytes) {
        return Err(TravelError::SessionMismatch(
            "home lot does not hold an active away-from-home travel envelope".into(),
        ));
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != TRAVEL_ENVELOPE_VERSION {
        return Err(TravelError::SessionMismatch(format!(
            "unsupported travel envelope version {version} (expected {TRAVEL_ENVELOPE_VERSION})"
        )));
    }
    let mut rest = &bytes[8..];
    let mut record: PersistedTravelRecord = take(&mut rest)?;
    record.arrival = take(&mut rest)?;
    record.departure_tokens = take(&mut rest)?;
    record.departure_tail = take(&mut rest)?;
    let mut inputs: Option<ArrivalInputs> = take(&mut rest)?;
    let avatar: Option<(AvatarCaches, Option<i32>)> = take(&mut rest)?;
    match (&mut inputs, avatar) {
        (Some(inputs), Some((avatar, Some(serial)))) => {
            inputs.avatar = avatar;
            inputs.action_serial = serial;
        }
        (None, None) => {}
        _ => return Err(corrupt("avatar state does not match the arrival inputs")),
    }
    record.departure_inputs = inputs;
    let types: Option<Vec<u32>> = take(&mut rest)?;
    let types = types.ok_or_else(|| corrupt("missing instance list types"))?;
    // Written in key order, each type once: anything else was not written
    // by this build, and is refused rather than read as a set.
    if !types.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(corrupt("instance list types out of order"));
    }
    record.instance_types = BTreeSet::from_iter(types);
    let (outfit_metas, suit_catalogs): (
        Vec<Option<sims_sim::PersonOutfitMeta>>,
        Option<BTreeMap<String, String>>,
    ) = take(&mut rest)?;
    if outfit_metas.len() != record.departure_snapshots.len() {
        return Err(corrupt("outfit metadata count mismatch"));
    }
    for (snap, meta) in record.departure_snapshots.iter_mut().zip(outfit_metas) {
        match (&mut snap.outfit, meta) {
            (Some(outfit), Some(meta)) => outfit.apply_meta(&meta),
            (None, None) => {}
            _ => return Err(corrupt("outfit metadata presence mismatch")),
        }
    }
    match (record.departure_inputs.as_mut(), suit_catalogs) {
        (Some(inputs), Some(catalogs)) => inputs.avatar.suit_catalogs = catalogs.into(),
        (None, None) => {}
        _ => return Err(corrupt("avatar suit catalog metadata mismatch")),
    }
    let flags: Option<Vec<(i32, u32)>> = take(&mut rest)?;
    let flags = flags.ok_or_else(|| corrupt("missing baseline family flags"))?;
    if !flags.windows(2).all(|pair| pair[0].0 < pair[1].0) {
        return Err(corrupt("family flags out of order"));
    }
    record.baseline_family_flags = BTreeMap::from_iter(flags);
    record.origin_is_residential = take(&mut rest)?;
    if !rest.is_empty() {
        return Err(corrupt(format_args!("{} trailing byte(s)", rest.len())));
    }
    if record.trip_id == 0 || record.trip_id != record.session.trip_id {
        return Err(corrupt("inconsistent trip_id"));
    }
    Ok(record)
}
