//! What people and objects hold, and the slots they hold it in.

use super::*;

/// What a Sim holds is drawn at the Sim's attach point for its slot
/// (0x459dc0 → 0x59185d), not at the Sim's feet: a plate in the carry
/// slot (slot 0) follows the given palm point, food on the plate
/// stacks the plate's slot offset on top, and with no attach point
/// (the person not drawn, or slot 1) the plate stays where it is.
#[test]
fn person_held_objects_follow_the_persons_attach_point() {
    const PLATE: u32 = 8;
    let slot = |guid: u32, i: usize| match (guid, i) {
        (PLATE, 0) => Some([0.0, 0.0, 0.25]),
        _ => None,
    };
    let palm = [131.25, 207.5, 9.75];
    let pelvis = [128.0, 200.0, 6.0];
    let hands = PersonAttach {
        palm: Some(palm),
        head_top: Some([128.0, 199.0, 12.0]),
        pelvis: Some(pelvis),
    };
    let attach = |person: u16, i: usize| (person == 1).then(|| hands.slot_point(i));
    let mut objects = CowMap::new();
    objects.insert(1, person_object(1, [128, 200, 1]));
    // The plate in the Sim's carry slot, its own position the Sim's.
    objects.insert(
        2,
        object(
            2,
            PLATE,
            [128, 200, 1],
            &[(CONTAINER, 1), (CONTAINER_SLOT, 0)],
        ),
    );
    // Food on the plate's slot 0.
    objects.insert(
        3,
        object(3, 9, [128, 200, 1], &[(CONTAINER, 2), (CONTAINER_SLOT, 0)]),
    );
    let base = [128.0, 200.0, 0.0];
    assert_eq!(held_drawn(&objects, slot, attach, 2, base), (true, palm));
    assert_eq!(
        held_drawn(&objects, slot, attach, 3, base),
        (true, [palm[0], palm[1], palm[2] + 0.25])
    );
    // The point moves with the hand from frame to frame.
    let moved = PersonAttach {
        palm: Some([140.0, 190.0, 8.0]),
        ..hands
    };
    let follow = |_: u16, i: usize| Some(moved.slot_point(i));
    assert_eq!(
        held_drawn(&objects, slot, follow, 2, base),
        (true, [140.0, 190.0, 8.0])
    );
    // Hidden, the Sim draws no slot, with points or without.
    for points in [BTreeMap::from([(1, hands)]), BTreeMap::new()] {
        let at = |hidden: i16| {
            let mut objects = objects.clone();
            objects.get_mut(&1).unwrap().data[HIDDEN] = hidden;
            let attach = |person: u16, i: usize| person_point(&objects, &points, person, i);
            [2, 3].map(|id| held(&objects, slot, attach, no_list, id, base))
        };
        assert_eq!(at(1), [None, None]);
        assert!(at(0).iter().all(Option::is_some));
    }
    // Slot 2 draws at the pelvis. Slot 1 (the "HEAD" record) and the
    // slots past 4 are not drawn by the person's draw, nor by the slot
    // walk, which skips people: the plate and the food on it are not
    // drawn.
    objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 2;
    assert_eq!(held_drawn(&objects, slot, attach, 2, base), (true, pelvis));
    for skipped in [1, 5, 9] {
        objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = skipped;
        assert_eq!(
            held(&objects, slot, attach, no_list, 2, base),
            None,
            "slot {skipped}"
        );
        assert_eq!(
            held(&objects, slot, attach, no_list, 3, base),
            None,
            "slot {skipped}"
        );
    }
    // The person's slot list, not the object's slot word, picks the
    // point: listed in entry 1 (slot 0) the plate is in the hand
    // whatever its word says, and listed in entry 2 (slot 1) it is not
    // drawn even with the carry slot's word.
    let list = |objects: &mut CowMap<u16, Object>, entry: usize| {
        use sims_formats::saved_objects::Slot;
        let slots = &mut objects.get_mut(&1).unwrap().slots;
        *slots = (0..6)
            .map(|i| Slot {
                unknown: 0,
                object: if i == entry { 2 } else { 0 },
            })
            .collect();
    };
    list(&mut objects, 1);
    objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 1;
    assert_eq!(held_drawn(&objects, slot, attach, 2, base), (true, palm));
    list(&mut objects, 2);
    objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 0;
    assert_eq!(held(&objects, slot, attach, no_list, 2, base), None);
    // A holder word that does not name the person: the list still
    // places the plate (and the food on it) as the person's draw does,
    // and still skips slot 1.
    let words = |objects: &mut CowMap<u16, Object>, holder: i16| {
        objects.get_mut(&2).unwrap().data[CONTAINER] = holder;
    };
    words(&mut objects, 0);
    let in_head = |id: u16| (id == 2).then_some((1, 1));
    assert_eq!(held(&objects, slot, attach, in_head, 2, base), None);
    assert_eq!(held(&objects, slot, attach, in_head, 3, base), None);
    assert_eq!(held(&objects, slot, no_attach, in_head, 2, base), None);
    let in_hand = |id: u16| (id == 2).then_some((1, 0));
    assert_eq!(
        held(&objects, slot, attach, in_hand, 2, base),
        Some((true, palm))
    );
    assert_eq!(
        held(&objects, slot, attach, in_hand, 3, base),
        Some((true, [palm[0], palm[1], palm[2] + 0.25]))
    );
    words(&mut objects, 1);
    objects.get_mut(&1).unwrap().slots.clear();
    // Slot 1 and the slots past 4 are skipped even when the person
    // has no points this frame.
    for skipped in [1, 5] {
        objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = skipped;
        assert_eq!(held(&objects, slot, no_attach, no_list, 2, base), None);
    }
    objects.get_mut(&1).unwrap().slots.clear();
    // Without the person's points, as before: no offset from the Sim.
    objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 0;
    assert_eq!(
        held_drawn(&objects, slot, no_attach, 2, base),
        (false, base)
    );
    // A non-finite point is no point: the object's own position, drawn
    // as unheld (not through the moved-object projection).
    let broken = |_: u16, _: usize| Some(SlotPoint::At([f32::NAN, 0.0, 0.0]));
    assert_eq!(held_drawn(&objects, slot, broken, 2, base), (false, base));
    // Nor is a finite point more than a lot's width away, which would
    // overflow the integer projection.
    let far = |_: u16, _: usize| Some(SlotPoint::At([1.0e9, 0.0, 0.0]));
    assert_eq!(held_drawn(&objects, slot, far, 2, base), (false, base));
    let off_lot = base[0] + (camera::ARRAY_SIZE * 16) as f32 + 1.0;
    let past = |_: u16, _: usize| Some(SlotPoint::At([off_lot, base[1], base[2]]));
    assert_eq!(held_drawn(&objects, slot, past, 2, base), (false, base));
    // A slot whose point is unbound (the Side Show Assistant's hand) is
    // skipped by the person's draw, with what it holds: the plate and
    // the food on it are not drawn.
    let handless = PersonAttach {
        palm: None,
        ..hands
    };
    let unbound = |_: u16, i: usize| Some(handless.slot_point(i));
    assert_eq!(held(&objects, slot, unbound, no_list, 2, base), None);
    assert_eq!(held(&objects, slot, unbound, no_list, 3, base), None);
    // The person's other points still draw.
    objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 2;
    assert_eq!(held_drawn(&objects, slot, unbound, 2, base), (true, pelvis));
}

#[test]
fn person_attach_slots_follow_the_persons_draw() {
    let p = PersonAttach {
        palm: Some([1.0; 3]),
        head_top: Some([2.0; 3]),
        pelvis: Some([3.0; 3]),
    };
    assert_eq!(p.for_slot(0), Some([1.0; 3]));
    assert_eq!(p.for_slot(1), None);
    assert_eq!(p.for_slot(2), Some([3.0; 3]));
    assert_eq!(p.for_slot(3), Some([2.0; 3]));
    assert_eq!(p.for_slot(4), Some([1.0; 3]));
    assert_eq!(p.for_slot(5), None);
    let handless = PersonAttach { palm: None, ..p };
    assert_eq!(handless.slot_point(0), SlotPoint::Unbound);
    assert_eq!(handless.slot_point(4), SlotPoint::Unbound);
    assert_eq!(
        p.slot_point(1),
        SlotPoint::Skipped,
        "slot 1 is not drawn here"
    );
    assert_eq!(p.slot_point(5), SlotPoint::Skipped);
    assert_eq!(handless.slot_point(3), SlotPoint::At([2.0; 3]));
}
#[test]
fn held_objects_stand_on_their_holders_slot() {
    const TABLE: u32 = 7;
    const TRAY: u32 = 8;
    let slot = |guid: u32, i: usize| match (guid, i) {
        (TABLE, 1) => Some([4.0, 0.0, 4.0]),
        (TABLE, 2) => Some([0.1, 0.0, 0.0]),
        (TRAY, 0) => Some([-9.6, 0.0, 0.0]),
        _ => None,
    };
    let mut objects = CowMap::new();
    // A table facing 2 (one quarter turn) holds a lamp in its slot 1.
    objects.insert(1, object(1, TABLE, [100, 200, 1], &[(1, 2)]));
    objects.insert(
        2,
        object(2, 9, [100, 200, 1], &[(CONTAINER, 1), (CONTAINER_SLOT, 1)]),
    );
    let base = [100.0, 200.0, 0.0];
    // The slot's x turns with the table into y; its height lifts.
    assert_eq!(
        held_drawn(&objects, slot, no_attach, 2, base),
        (true, [100.0, 204.0, 4.0])
    );
    assert_eq!(
        held_drawn(&objects, slot, no_attach, 1, base),
        (false, base)
    );
    // An odd holder facing clears both horizontal offsets (0x438044 -> 0x439109).
    objects.get_mut(&1).unwrap().data[FACING] = 3;
    assert_eq!(
        held_drawn(&objects, slot, no_attach, 2, base),
        (true, [100.0, 200.0, 4.0])
    );
    objects.get_mut(&1).unwrap().data[FACING] = 2;
    // A holder without that slot puts it at its own place.
    objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 5;
    assert_eq!(held_drawn(&objects, slot, no_attach, 2, base), (true, base));
    objects.get_mut(&2).unwrap().data[CONTAINER_SLOT] = 1;
    // A hidden holder still traverses its slots (0x4378fa -> 0x437c56).
    objects.get_mut(&1).unwrap().data[HIDDEN] = 1;
    assert_eq!(
        held_drawn(&objects, slot, no_attach, 2, base),
        (true, [100.0, 204.0, 4.0])
    );
    objects.get_mut(&1).unwrap().data[HIDDEN] = 0;
    // Multi-level slots accumulate sequentially in root-to-child f32 order
    // (0x438049–0x438090): ((32.0 + 0.1) + -9.6) + 0.5 truncates to 22,
    // whereas summing offsets first gives 32.0 + -9.5 + 0.5 = 23.
    objects.insert(4, object(4, TABLE, [32, 0, 1], &[(FACING, 0)]));
    objects.insert(
        5,
        object(
            5,
            TRAY,
            [32, 0, 1],
            &[(FACING, 0), (CONTAINER, 4), (CONTAINER_SLOT, 2)],
        ),
    );
    objects.insert(
        6,
        object(6, 9, [32, 0, 1], &[(CONTAINER, 5), (CONTAINER_SLOT, 0)]),
    );
    let (is_held, pose) = held_drawn(&objects, slot, no_attach, 6, [32.0, 0.0, 0.0]);
    assert!(is_held);
    assert_eq!((pose[0] + 0.5).trunc() as i32, 22);
    // Holders that hold each other, or an object that holds itself,
    // give no offset, however many other objects there are.
    objects.get_mut(&1).unwrap().data[CONTAINER] = 2;
    assert_eq!(
        held_drawn(&objects, slot, no_attach, 2, base),
        (false, base)
    );
    objects.insert(
        3,
        object(3, TABLE, [0, 0, 1], &[(CONTAINER, 3), (CONTAINER_SLOT, 1)]),
    );
    assert_eq!(
        held_drawn(&objects, slot, no_attach, 3, [0.0; 3]),
        (false, [0.0; 3])
    );
}

#[test]
fn a_persons_holders_and_all_they_hold_draw_after_the_people() {
    use sims_formats::saved_objects::Slot;
    let mut objects = CowMap::new();
    // Sets entry `index` of `at`'s saved slot list to `id`. Entry 0
    // links to the next object on the tile; slot `n` (from 0) is entry
    // `n + 1`.
    let entry = |objects: &mut CowMap<u16, Object>, at: u16, index: usize, id: u16| {
        let slots = &mut objects.get_mut(&at).unwrap().slots;
        if slots.len() <= index {
            let empty = Slot {
                unknown: 0,
                object: 0,
            };
            slots.resize(index + 1, empty);
        }
        slots[index].object = id as i16;
    };
    // `at` holds `id` in its slot `slot` (from 0), by the link words
    // and in the holder's slot list.
    let put = |objects: &mut CowMap<u16, Object>, id: u16, at: u16, slot: usize| {
        let o = objects.get_mut(&id).unwrap();
        o.data[LINK_SLOT] = slot as i16 + 1;
        o.data[BEFORE] = at as i16;
        entry(objects, at, slot + 1, id);
    };
    // `id` follows `before` on its tile.
    let follow = |objects: &mut CowMap<u16, Object>, id: u16, before: u16| {
        let o = objects.get_mut(&id).unwrap();
        o.data[LINK_SLOT] = 0;
        o.data[BEFORE] = before as i16;
        entry(objects, before, 0, id);
    };
    for id in 1..=10 {
        objects.insert(id, object(id, id.into(), [0, 0, 1], &[(LINK_SLOT, -1)]));
    }
    // A bench (1) holds a person (2) and a book (3); the person holds
    // a plumb bob (4); a table (5) holds a lamp (6); a person (7)
    // stands alone; a person (8) holds a drink (9).
    put(&mut objects, 2, 1, 1);
    put(&mut objects, 3, 1, 0);
    put(&mut objects, 4, 2, 0);
    put(&mut objects, 6, 5, 0);
    put(&mut objects, 9, 8, 0);
    // Object 10 follows the bench on its tile: a neighbour, not held.
    follow(&mut objects, 10, 1);
    let people = BTreeSet::from([2, 7, 8]);
    assert_eq!(held_trees(&objects, &people), BTreeSet::from([1, 3, 4, 9]));
    // What each person's own draw draws: not the bench they sit on,
    // nor its book.
    let is_person = |id| people.contains(&id);
    assert_eq!(held_by_in(&objects, 2, is_person), BTreeSet::from([4]));
    assert_eq!(held_by_in(&objects, 8, is_person), BTreeSet::from([9]));
    assert_eq!(held_by_in(&objects, 7, is_person), BTreeSet::new());
    // The bench's tree, as a person's, stops at the person it holds.
    assert_eq!(held_by_in(&objects, 1, is_person), BTreeSet::from([3]));
    // A drink in two people's slots goes to the one its holder word
    // names, or, naming neither, to both (the frame draws it once).
    entry(&mut objects, 2, 2, 9);
    objects.get_mut(&9).unwrap().data[CONTAINER] = 8;
    assert_eq!(held_by_in(&objects, 2, is_person), BTreeSet::from([4]));
    assert_eq!(held_by_in(&objects, 8, is_person), BTreeSet::from([9]));
    objects.get_mut(&9).unwrap().data[CONTAINER] = 2;
    assert_eq!(held_by_in(&objects, 2, is_person), BTreeSet::from([4, 9]));
    assert_eq!(held_by_in(&objects, 8, is_person), BTreeSet::new());
    objects.get_mut(&9).unwrap().data[CONTAINER] = 0;
    assert_eq!(held_by_in(&objects, 2, is_person), BTreeSet::from([4, 9]));
    entry(&mut objects, 2, 2, 0);
    // Nor is an object that follows a person on their tile.
    entry(&mut objects, 1, 0, 0);
    follow(&mut objects, 10, 8);
    assert_eq!(held_trees(&objects, &people), BTreeSet::from([1, 3, 4, 9]));
    entry(&mut objects, 8, 0, 0);
    objects.get_mut(&10).unwrap().data[LINK_SLOT] = -1;
    objects.get_mut(&10).unwrap().data[BEFORE] = 0;
    // Data word 2 is not the link: a stale one changes nothing.
    objects.get_mut(&2).unwrap().data[CONTAINER] = 5;
    assert_eq!(held_trees(&objects, &people), BTreeSet::from([1, 3, 4, 9]));
    // A person who follows another object on its tile is held by what
    // that first object is in: here object 10, in the table's slot 2,
    // with the bench in its slot 1. The tree is what the table's slots
    // reach, and what the person's own slots hold (their bob), which
    // their own draw draws.
    put(&mut objects, 1, 5, 1);
    entry(&mut objects, 1, 2, 0);
    put(&mut objects, 10, 5, 2);
    follow(&mut objects, 2, 10);
    assert_eq!(
        held_trees(&objects, &people),
        BTreeSet::from([1, 3, 4, 5, 6, 9, 10])
    );
    // Holders that hold each other are one tree, whichever of them
    // the climb starts from.
    put(&mut objects, 5, 3, 1);
    assert_eq!(
        held_trees(&objects, &people),
        BTreeSet::from([1, 3, 4, 5, 6, 9, 10])
    );
    // Whatever the tree, a person's own draw draws nothing the lot
    // pass also draws.
    let tree = held_trees(&objects, &people);
    for &person in &people {
        assert!(held_by_in(&objects, person, is_person).is_subset(&tree));
    }
}

#[test]
fn a_long_chain_of_huge_slots_stays_within_a_lot() {
    let huge = |_: u32, _: usize| Some([f32::MAX, -1e30, f32::INFINITY]);
    let mut objects = CowMap::new();
    objects.insert(1, object(1, 1, [0, 0, 1], &[]));
    for id in 2..200u16 {
        let below = (id - 1) as i16;
        objects.insert(
            id,
            object(id, 1, [0, 0, 1], &[(CONTAINER, below), (CONTAINER_SLOT, 0)]),
        );
    }
    let limit = camera::ARRAY_SIZE * 16;
    let (is_held, [x, y, lift]) = held_drawn(&objects, huge, no_attach, 199, [0.0; 3]);
    assert!(is_held);
    assert!(x.abs() <= limit as f32 && y.abs() <= limit as f32);
    assert!(lift.abs() <= limit as f32);
}

#[test]
fn slot_heights_follow_the_category() {
    use crate::assets::slot_height;
    assert_eq!(slot_height(1, 3.0), 0.0);
    assert_eq!(slot_height(2, 0.0), 2.5);
    assert_eq!(slot_height(3, 0.0), 4.0);
    assert_eq!(slot_height(8, 5.0), 4.0);
    assert_eq!(slot_height(4, 0.0).to_bits(), 0x4081_999a);
    assert_eq!(slot_height(0, 5.0), 5.0);
    assert_eq!(slot_height(5, 4.0), 4.0);
}
