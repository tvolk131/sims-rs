//! The travel tests and their shared fixtures.

use super::arrival::arrival_clears_lot;
use super::departure::arrival_time;
use super::eligibility::is_adult_human;
use super::frozen_home::{frame_owner_resource, frozen_tail_calls_routine_32, is_placed_on_lot};
use super::merge::{
    carry_visit_friend_counts, count_stored_family_friends, inventory_map, relationship_map,
};
use super::*;
use sims_formats::neighborhood::Family;
use sims_formats::saved_objects::{Interaction, Person};
use sims_sim::characters::Characters;
use sims_sim::neighbors::{Neighbor, PERSON_WORDS};

mod companions;
mod eligibility;
mod envelope;
mod families;
mod frozen_tail;
mod households;
mod joiner_returns;
mod joiners;
mod merge;
mod rows;
mod school;
mod tokens;

fn test_zoning() -> BTreeMap<i16, i32> {
    let mut z = BTreeMap::new();
    for lot in 1..=10 {
        z.insert(lot, 1);
    }
    for lot in 50..=79 {
        z.insert(
            lot,
            if matches!(lot, 58 | 61 | 70..=75) {
                2
            } else {
                1
            },
        );
    }
    for lot in 90..=92 {
        z.insert(lot, 1);
    }
    for lot in 93..=98 {
        z.insert(lot, 2);
    }
    z
}

fn make_person_obj(
    id: u16,
    guid: u32,
    neighbor: i16,
    age: i16,
    kind: i16,
    fame: i16,
) -> sims_sim::Object {
    let idle = Interaction {
        join: 0,
        uid: 0,
        caller: 0,
        target: 0,
        icon: 0,
        table_index: -1,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    };
    let mut data = vec![0i16; PERSON_WORDS];
    data[PERSON_NEIGHBOR] = neighbor;
    data[PERSON_AGE] = age;
    data[PERSON_KIND] = kind;
    data[PERSON_FAME_LEVEL] = fame;
    sims_sim::Object {
        id,
        guid,
        footprint: [0; 4],
        position: [0; 3],
        unknown_short: 0,
        attributes: Vec::new(),
        temps: [0; 8].into(),
        data: vec![0; 128],
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: 0,
        relationships: Vec::new(),
        slots: Vec::new(),
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: Some(Box::new(Person {
            animation_events: 0,
            engaged: 0,
            appearance: Default::default(),
            accessories: Vec::new(),
            animations: Default::default(),
            routing_state: 0,
            floats: [0.0; 9],
            previous_motives: [50.0; 16],
            motives: [50.0; 16],
            data,
            routing_frames: 0,
            active: idle.clone(),
            last: idle,
            queue: Vec::new(),
            object_uses: Vec::new(),
            motive_deltas: Vec::new(),
        })),
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    }
}

fn make_neighbor(id: i16, guid: u32, age: i16, kind: i16, fame: i16) -> Neighbor {
    let mut data = vec![0i16; PERSON_WORDS];
    data[PERSON_AGE] = age;
    data[PERSON_KIND] = kind;
    data[PERSON_FAME_LEVEL] = fame;
    Neighbor {
        id,
        guid,
        revision: 9,
        data,
        relationships: Vec::new(),
        friends: 0,
        stale: false,
    }
}

fn fixture_world_and_nh() -> (World, StoredNeighborhood) {
    let mut world = World::empty();
    world.globals = vec![0; 64];
    world.budget.funds = 2_000;
    // Adult 1 (0x1001), Child 2 (0x1002), Pet Dog 3 (0x1003), Townie Adult 4 (0x2001)
    world
        .objects
        .insert(1, make_person_obj(1, 0x1001, 1, 27, 0, 15));
    world
        .objects
        .insert(2, make_person_obj(2, 0x1002, 2, 9, 1, 0));
    world
        .objects
        .insert(3, make_person_obj(3, 0x1003, 3, 27, 2, 0));
    world.people = vec![1, 2, 3];
    world.neighbors.slots = vec![
        Some(make_neighbor(1, 0x1001, 27, 0, 15)),
        Some(make_neighbor(2, 0x1002, 9, 1, 0)),
        Some(make_neighbor(3, 0x1003, 27, 2, 0)),
        Some(make_neighbor(4, 0x2001, 27, 1, 0)),
    ];
    set_neighbor_token_count(&mut world, 1, MAGICOIN_TOKEN_KIND, MAGICOIN_TOKEN_GUID, 125);
    set_neighbor_token_count(&mut world, 2, MAGICOIN_TOKEN_KIND, MAGICOIN_TOKEN_GUID, 25);

    let mut families = BTreeMap::new();
    families.insert(
        5,
        Family {
            version: 9,
            house: 5,
            number: 5,
            budget: 2_000,
            architecture_value: 20_000,
            friends: 0,
            flags: 0,
            members: vec![0x1001, 0x1002, 0x1003],
            tail: vec![0; 16],
        },
    );
    let stored = StoredNeighborhood {
        name: "Test".into(),
        families,
        family_surnames: BTreeMap::new(),
        neighbors: Vec::new(),
        inventories: Vec::new(),
        data: [0; 16],
        options: None,
        type_attributes: None,
        zoning: test_zoning(),
        lot_rows: Vec::new(),
        made_characters: Characters::default(),
        deleted_characters: BTreeSet::new(),
        deletion_epoch: 0,
        deleted_at_epoch: BTreeMap::new(),
        instance_id: 1,
        revision: 0,
    };
    (world, stored)
}

/// `envelope` written again as `version` would have written it (no
/// arrival family before 4, no departure tokens before 5).
fn as_version(envelope: &[u8], version: u32) -> Vec<u8> {
    let mut record = decode_travel_envelope(envelope).unwrap();
    record.version = version;
    let bytes = encode_travel_envelope(&record).unwrap();
    assert_eq!(decode_travel_envelope(&bytes).unwrap().version, version);
    bytes
}

/// A store with the install's UserData neighborhood, removed when the
/// guard drops.
fn live_store(root: &Path, label: &str) -> (NeighborhoodStore, impl Drop) {
    struct Guard(PathBuf);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let db_path = std::env::temp_dir().join(format!(
        "sims-vm-travel-{label}-{}.redb",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&db_path);
    let guard = Guard(db_path.clone());
    let store = NeighborhoodStore::open(&db_path).unwrap();
    store
        .import_directory("UserData", &root.join("UserData"), 0xff)
        .unwrap();
    (store, guard)
}

fn person_with_guid(world: &World, guid: u32) -> Option<u16> {
    world
        .people
        .iter()
        .copied()
        .find(|id| world.objects.get(id).is_some_and(|o| o.guid == guid))
}

fn stored_tokens(stored: &StoredNeighborhood, neighbor: i16, kind: i32) -> Vec<(u32, u16)> {
    stored
        .inventories
        .iter()
        .flatten()
        .filter(|i| i.neighbor == neighbor)
        .flat_map(|i| &i.items)
        .filter(|t| t.kind == kind)
        .map(|t| (t.guid, t.count))
        .collect()
}

/// The saved-state tokens (kind 2) of neighbor `nid` in `world`.
fn saved_state_tokens(world: &World, nid: i16) -> Vec<(u32, u16)> {
    world
        .neighbors
        .inventories
        .iter()
        .filter(|i| i.neighbor == nid)
        .flat_map(|i| &i.items)
        .filter(|t| t.kind == trip::SAVED_STATE_KIND)
        .map(|t| (t.guid, t.count))
        .collect()
}

/// Routine 17 (`request_trip`) run by `person` on `lot`, recorded as
/// [`World::trip_request`] the way 0x4fc713 would.
fn ask_for_trip(lot: &mut Lot, person: u16, house: i16, hour: i16, minute: i16, mode: i16) {
    let asked = Interpreter::new(&lot.program, &lot.catalog, Stream::Lot)
        .machine(&mut lot.world, person, 0, true)
        .request_trip(house, hour, minute, mode)
        .unwrap()
        .expect("routine 17 asks for the trip");
    lot.world.trip_request = Some(asked);
}

/// The tokens of `kind` in neighbor `nid`'s inventory in `world`.
fn tokens_of(world: &World, nid: i16, kind: i32) -> Vec<(u32, u16)> {
    world
        .neighbors
        .inventories
        .iter()
        .filter(|i| i.neighbor == nid)
        .flat_map(|i| &i.items)
        .filter(|t| t.kind == kind)
        .map(|t| (t.guid, t.count))
        .collect()
}

/// The Goth family on Magic Town lot 93, every member placed by the
/// marker: the store, the lot, the session and the members' GUIDs.
fn goth_family_on_lot_93(
    root: &Path,
    label: &str,
) -> (NeighborhoodStore, impl Drop, Lot, TravelSession, Vec<u32>) {
    goth_family_on_lot_93_with(root, label, |_| {})
}

/// [`goth_family_on_lot_93`], with `prepare` changing the neighborhood
/// first.
fn goth_family_on_lot_93_with(
    root: &Path,
    label: &str,
    prepare: impl FnOnce(&mut StoredNeighborhood),
) -> (NeighborhoodStore, impl Drop, Lot, TravelSession, Vec<u32>) {
    let (store, guard) = live_store(root, label);
    let mut nh = store.load_neighborhood("UserData").unwrap().unwrap();
    prepare(&mut nh);
    store.save_neighborhood("UserData", &nh).unwrap();
    let members = nh.family_in(5).unwrap().1.members.clone();
    assert_eq!(members.len(), 3);
    let mut home =
        crate::lifecycle::enter_lot(root, &store, "UserData", 5, &[3], Frames::default()).unwrap();
    let request = TravelRequest::magic_town(
        93,
        TravelParty::WholeFamily {
            leader_guid: members[0],
        },
        TravelTransport::MagicHole,
    );
    let departed = depart_to_destination(root, &store, "UserData", &mut home, &request).unwrap();
    let mut lot = departed.destination_lot;
    let placed = |world: &World| {
        members.iter().all(|&guid| {
            let id = person_with_guid(world, guid).unwrap();
            world.objects[&id].position[0] >= 0
        })
    };
    for _ in 0..40 {
        if placed(&lot.world) {
            break;
        }
        lot.step_play().unwrap();
    }
    assert!(placed(&lot.world), "the marker placed the family");
    (store, guard, lot, departed.session, members)
}

/// Generic Sims Call 6's Leave Family (0x44fc53 → 0x42601e) on `lot`
/// for the member `guid`: its person's and record's family word 61
/// cleared, the member out of the family's roster, the family stale.
fn leave_family_on(lot: &mut Lot, guid: u32) {
    use sims_sim::neighbors::FAMILY;
    let id = person_with_guid(&lot.world, guid).unwrap();
    lot.world
        .objects
        .get_mut(&id)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[FAMILY] = 0;
    let nid = lot.world.neighbors.first_of(guid).unwrap().id;
    let record = lot
        .world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|record| record.id == nid)
        .unwrap();
    let family = i32::from(record.data[FAMILY]);
    record.data[FAMILY] = 0;
    let family = lot
        .world
        .families
        .iter_mut()
        .find(|f| f.id == family)
        .unwrap();
    family.members.retain(|&m| m != guid);
    family.stale = true;
}

/// Pushes a frame onto `person`'s stack whose `code_owner_type` resolves
/// to a loaded catalog object with a `0x1004` BHAV that either calls
/// Generic Sims Call routine 32 (`calls_routine_32 = true`) or calls
/// routine 17 without routine 32 (`calls_routine_32 = false`).
fn push_departure_tail_frame(lot: &mut Lot, person: u16, calls_routine_32: bool) {
    let guid =
        lot.catalog
            .objects
            .iter()
            .find(|def| {
                let crate::program::Tree::Behavior(_, b) = lot.program.tree(def.resource, 0x1004)
                else {
                    return false;
                };
                let has_32 = b.instructions.iter().any(|i| {
                    i.opcode == 1 && u16::from_le_bytes([i.operands[0], i.operands[1]]) == 32
                });
                let has_17 = b.instructions.iter().any(|i| {
                    i.opcode == 1 && u16::from_le_bytes([i.operands[0], i.operands[1]]) == 17
                });
                has_17 && has_32 == calls_routine_32
            })
            .expect("loaded departure plugin tree 0x1004")
            .guid;
    let type_id = lot
        .world
        .types
        .iter()
        .find_map(|(&id, &g)| (g == guid).then_some(id))
        .unwrap_or_else(|| {
            let next = lot.world.types.keys().copied().max().unwrap_or(0) + 1;
            lot.world.types.insert(next, guid);
            next
        });
    lot.world
        .objects
        .get_mut(&person)
        .unwrap()
        .stack
        .push(sims_formats::saved_objects::Frame {
            tree: 0x1004,
            node: 3,
            stack_object: 0,
            parameters: Default::default(),
            locals: Default::default(),
            primitive_state: 0,
            code_owner_type: type_id as i16,
        });
    lot.world.frame_storage.remove(&person);
}

/// What a trip home leaves once every member of `first`'s household
/// left the family on the visited lot: the house load deleted the
/// family (0x428071 → 0x425efb), and the home lot is vacant.
fn assert_household_gone(
    root: &Path,
    store: &NeighborhoodStore,
    first: &TravelSession,
    members: &[u32],
    home: &Lot,
    report: &ReturnReport,
) {
    // The household record.
    let stored = store.load_neighborhood("UserData").unwrap().unwrap();
    assert!(!stored.families.contains_key(&first.home_family));
    assert!(!stored.family_surnames.contains_key(&first.home_family));
    assert!(stored.family_in(first.home_house).is_none());
    // The former members' records stay, with no family.
    for &guid in members {
        let record = stored
            .neighbors
            .iter()
            .flatten()
            .find(|record| record.guid == guid)
            .expect("the record stays");
        assert_eq!(record.person_data[PERSON_FAMILY], 0);
        assert!(!stored.deleted_characters.contains(&guid));
        assert!(stored.families.values().all(|f| !f.members.contains(&guid)));
    }
    // The lot: nobody lives there and nobody is selected.
    assert_eq!(home.load.family, 0);
    assert_eq!(home.world.globals[9], 0);
    assert_eq!(
        i64::from(home.world.globals[10]),
        i64::from(first.home_house)
    );
    assert_eq!(home.world.budget.funds, 0);
    assert_eq!((home.world.globals[0], home.world.globals[5]), (10, 0));
    assert_eq!(home.world.globals[GLOBAL_BUDGET_MODE], 1);
    assert!(!home.world.paused());
    assert_eq!(selected(&home.world), None);
    assert!(home.world.people.is_empty());
    assert!(home.world.residents().is_empty());
    for &guid in members {
        assert_eq!(person_with_guid(&home.world, guid), None);
    }
    assert!(
        home.world
            .families
            .iter()
            .all(|f| f.id != i32::from(first.home_family))
    );
    assert!(report.returning_travelers.is_empty());
    assert_eq!(report.magic_coins_at_return, 0);
    // The trip is over: the saved lot is a lot again, and opens vacant.
    let snapshot = store
        .load_lot_snapshot("UserData", first.home_house)
        .unwrap()
        .unwrap();
    assert!(!is_travel_envelope(snapshot.saved_lot.as_deref().unwrap()));
    let again = crate::lifecycle::enter_lot(
        root,
        store,
        "UserData",
        first.home_house,
        &[3],
        Frames::default(),
    )
    .unwrap();
    assert_eq!(again.load.family, 0);
    assert!(again.world.residents().is_empty());
}

/// Writes the trip's envelope again as `change` leaves it, as an older
/// build may have written it.
fn rewrite_envelope(
    store: &NeighborhoodStore,
    house: u32,
    change: impl FnOnce(&mut PersistedTravelRecord),
) {
    let snapshot = store.load_lot_snapshot("UserData", house).unwrap().unwrap();
    let mut envelope = decode_travel_envelope(snapshot.saved_lot.as_deref().unwrap()).unwrap();
    let followed = envelope.baseline.revision == snapshot.neighborhood.revision;
    change(&mut envelope);
    if followed {
        envelope.baseline.revision = snapshot.neighborhood.revision + 1;
    }
    store
        .save_lot_neighborhood_and_characters_checked(
            "UserData",
            house,
            Some((
                snapshot.neighborhood.instance_id,
                snapshot.neighborhood.revision,
            )),
            &encode_travel_envelope(&envelope).unwrap(),
            &snapshot.neighborhood,
            &[],
            &[],
        )
        .unwrap()
        .unwrap();
}

fn freeze_rows(envelope: &mut PersistedTravelRecord, guid: u32, rows: &[(usize, &str)]) {
    let mut frozen = Saved::decode(&envelope.frozen_home_bytes).unwrap();
    frozen.change_made_outfits(|made| {
        made.insert(
            guid,
            rows.iter()
                .map(|&(idx, row)| (idx, row.to_owned()))
                .collect(),
        );
    });
    envelope.frozen_home_bytes = frozen.encode();
}

/// Takes every member of the family in `house` out of it on the
/// visited lot; returns the family.
fn empty_family_in(store: &NeighborhoodStore, lot: &mut Lot, house: u32) -> u16 {
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let (other, family) = nh.family_in(house).unwrap();
    for &guid in &family.members {
        if person_with_guid(&lot.world, guid).is_some() {
            leave_family_on(lot, guid);
            continue;
        }
        let record = lot
            .world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|record| record.guid == guid)
            .unwrap();
        record.data[PERSON_FAMILY] = 0;
        lot.world
            .families
            .iter_mut()
            .find(|f| f.id == i32::from(other))
            .unwrap()
            .members
            .retain(|&member| member != guid);
    }
    other
}

/// The Goth house, Mortimer, and a non-Goth adult who is not on the lot.
fn goth_and_outsider(root: &Path, store: &NeighborhoodStore) -> (Lot, u32, u32) {
    let nh = store.load_neighborhood("UserData").unwrap().unwrap();
    let goth_members = nh.family_in(5).unwrap().1.members.clone();
    let outsider = nh
        .neighbors
        .iter()
        .flatten()
        .find(|n| {
            !goth_members.contains(&n.guid)
                && n.person_data.len() > PERSON_KIND
                && n.person_data[61] != 0
                && is_adult_human(n.person_data[PERSON_AGE], n.person_data[PERSON_KIND])
        })
        .expect("a non-Goth adult")
        .guid;
    let goth =
        crate::lifecycle::enter_lot(root, store, "UserData", 5, &[3], Frames::default()).unwrap();
    assert_eq!(person_with_guid(&goth.world, outsider), None);
    (goth, goth_members[0], outsider)
}

fn test_travel_request(destination_house: u32, party: TravelParty) -> TravelRequest {
    TravelRequest {
        destination_house,
        party,
        transport: None,
        accommodation: VacationAccommodation::None,
        fare_override: None,
        answers: vec![3],
        frames: Frames::default(),
        view_centre: None,
    }
}
