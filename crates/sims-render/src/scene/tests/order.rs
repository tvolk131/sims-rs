//! The order objects are drawn in, and what moves after a change.

use super::*;

#[test]
fn objects_go_by_key_each_followed_by_what_it_holds() {
    // A table (1) at tile (3, 3) holds a plate (2) in slot 1 and a cup
    // (3) in slot 0; a chair (4) is at tile (2, 2); a lamp (5) at
    // (3, 2).
    let objects = [
        object(1, 1, [3 * 16, 3 * 16, 1], &[]),
        object(
            2,
            2,
            [3 * 16, 3 * 16, 1],
            &[(CONTAINER, 1), (CONTAINER_SLOT, 1)],
        ),
        object(
            3,
            3,
            [3 * 16, 3 * 16, 1],
            &[(CONTAINER, 1), (CONTAINER_SLOT, 0)],
        ),
        object(4, 4, [2 * 16, 2 * 16, 1], &[]),
        object(5, 5, [3 * 16, 2 * 16, 1], &[]),
    ];
    // Keyed by the tile's x + y, then ID, as a stand-in for depth.
    let mut list: Vec<&Object> = objects.iter().collect();
    let all = objects.iter().map(|o| (o.id, o.clone())).collect();
    object_order(&mut list, &all, |o| {
        (o.id, *o, ((o.position[0] + o.position[1]) >> 4, o.id))
    });
    let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
    assert_eq!(ids, vec![4, 5, 1, 3, 2]);
}

#[test]
fn the_next_expiry_is_when_expire_would_stop_something() {
    let mut objects: CowMap<u16, Object> = CowMap::new();
    objects.insert(1, object(1, 1, [0, 0, 1], &[(LINK_SLOT, -1)]));
    let mut moving = TransientMoving::new();
    assert_eq!(moving.next_expiry_in(&objects, 0), None);
    moving.changed_in(&objects, 1, 5_000, 1);
    // Not drawn since its change: no time-out to wait for.
    assert_eq!(moving.next_expiry_in(&objects, 5_000), None);
    moving.drawn([1]);
    assert_eq!(moving.next_expiry_in(&objects, 5_000), Some(1001));
    assert_eq!(moving.next_expiry_in(&objects, 6_000), Some(1));
    assert_eq!(moving.next_expiry_in(&objects, 6_001), Some(0));
    // At every due time, expire stops it; one millisecond short, not.
    let mut early = moving.clone();
    early.expire_in(&objects, 6_000, 1);
    assert!(early.contains(1));
    // The signed age at its far end neither overflows nor reports due
    // what expire keeps: 2^31 ms on, the age is i32::MIN.
    let far = 5_000u32.wrapping_add(1 << 31);
    let wait = moving.next_expiry_in(&objects, far).unwrap();
    assert!(wait > 1001);
    let mut kept = moving.clone();
    kept.expire_in(&objects, far, 1);
    assert!(kept.contains(1));
    assert_eq!(
        moving.next_expiry_in(&objects, far.wrapping_add(wait)),
        Some(0)
    );
    moving.expire_in(&objects, 6_001, 1);
    assert_eq!(moving.ids(), BTreeSet::new());
    assert_eq!(moving.next_expiry_in(&objects, 6_001), None);
}

#[test]
fn a_change_moves_the_outermost_holder_and_all_it_holds_for_a_second() {
    use sims_formats::saved_objects::Slot;
    // A table (1) holds a tray (2) in slot 0, which holds a cup (3) in
    // slot 0; a lamp (4) stands alone.
    let mut objects: CowMap<u16, Object> = CowMap::new();
    for id in 1..=4 {
        objects.insert(id, object(id, id.into(), [0, 0, 1], &[(LINK_SLOT, -1)]));
    }
    let slot = |object| Slot { unknown: 0, object };
    for (id, at) in [(2u16, 1u16), (3, 2)] {
        let o = objects.get_mut(&id).unwrap();
        o.data[LINK_SLOT] = 1;
        o.data[BEFORE] = at as i16;
        objects.get_mut(&at).unwrap().slots = vec![slot(0), slot(id as i16)];
    }
    let mut moving = TransientMoving::new();
    // 0x434101 on the cup climbs to the table.
    moving.changed_in(&objects, 3, 5_000, 1);
    assert_eq!(moving.ids(), BTreeSet::from([1, 2, 3]));
    assert!(!moving.contains(4));
    // Not drawn since: it stays, however long (+0x154 = 0x7fffffff).
    moving.expire_in(&objects, 60_000, 1);
    assert_eq!(moving.ids(), BTreeSet::from([1, 2, 3]));
    // Only the holder's own draw counts: the presenter looks at the
    // objects in no slot.
    moving.drawn([2, 3, 4]);
    moving.expire_in(&objects, 60_000, 1);
    assert_eq!(moving.ids(), BTreeSet::from([1, 2, 3]));
    // Drawn: it ends, with all it holds, only once more than 1000 ms
    // have passed since its change (0x4aaedd: `jle` keeps it at
    // exactly 1000).
    moving.changed_in(&objects, 1, 59_500, 1);
    moving.drawn([1]);
    moving.expire_in(&objects, 60_500, 1);
    assert_eq!(moving.ids(), BTreeSet::from([1, 2, 3]));
    moving.expire_in(&objects, 60_501, 1);
    assert_eq!(moving.ids(), BTreeSet::new());
    // A change to what is gone does nothing.
    moving.changed_in(&objects, 40, 0, 1);
    assert_eq!(moving.ids(), BTreeSet::new());
    // A tree that holds a person never times out (0x4226b6).
    let mut person = person_object(5, [0, 0, 1]);
    person.data[LINK_SLOT] = 1;
    person.data[BEFORE] = 4;
    objects.insert(5, person);
    objects.get_mut(&4).unwrap().slots = vec![slot(0), slot(5)];
    moving.changed_in(&objects, 4, 0, 1);
    moving.drawn([4, 5]);
    moving.expire_in(&objects, 100_000, 1);
    assert_eq!(moving.ids(), BTreeSet::from([4, 5]));
    // What leaves the lot stops moving, so its ID starts still.
    moving.removed(5);
    assert!(!moving.contains(5));
    objects.remove(&4);
    moving.expire_in(&objects, 100_000, 1);
    assert_eq!(moving.ids(), BTreeSet::new());
    // Above the floor shown (0x434702), the state stays as it was: a
    // still object does not start, a moving one does not end but
    // starts its clock again, undrawn.
    objects.insert(6, object(6, 6, [0, 0, 2], &[(LINK_SLOT, -1)]));
    moving.changed_in(&objects, 6, 0, 1);
    assert!(!moving.contains(6));
    moving.changed_in(&objects, 6, 0, 2);
    moving.drawn([6]);
    moving.expire_in(&objects, 5_000, 1);
    assert!(moving.contains(6));
    moving.expire_in(&objects, 10_000, 2);
    assert!(moving.contains(6), "not drawn since its clock restarted");
    moving.drawn([6]);
    moving.expire_in(&objects, 10_000, 2);
    assert!(!moving.contains(6));
    // In a tree, each object checks its own floor: the table ends,
    // the tray above the floor shown stays.
    objects.get_mut(&2).unwrap().position[2] = 2;
    moving.changed_in(&objects, 3, 0, 2);
    moving.drawn([1]);
    moving.expire_in(&objects, 2_000, 1);
    assert_eq!(moving.ids(), BTreeSet::from([2]));
}

#[test]
fn pointing_at_a_tile_points_the_whole_multi_tile_object() {
    use sims_formats::saved_objects::Multipart;
    let part = |id: u16, parent: i16| {
        let mut o = object(id, 1, [0, 0, 1], &[]);
        o.multipart = Some(Box::new(Multipart {
            offset: [0; 3],
            group: [0; 3],
            parent,
        }));
        o
    };
    // A two-tile sofa: lead 5 (parent 0), part 6 (parent 5); a chair
    // (7) alone; a part (8) whose lead (9) is gone.
    let objects: CowMap<u16, Object> = [
        part(5, 0),
        part(6, 5),
        object(7, 1, [0, 0, 1], &[]),
        part(8, 9),
    ]
    .into_iter()
    .map(|o| (o.id, o))
    .collect();
    assert_eq!(multi_tile_group_in(&objects, 6), BTreeSet::from([5, 6]));
    assert_eq!(multi_tile_group_in(&objects, 5), BTreeSet::from([5, 6]));
    assert_eq!(multi_tile_group_in(&objects, 7), BTreeSet::from([7]));
    assert_eq!(multi_tile_group_in(&objects, 8), BTreeSet::from([8]));
    assert_eq!(multi_tile_group_in(&objects, 1), BTreeSet::new());
    // A dynamic group (callback function 8, 0x42344e) points its tile
    // alone.
    let mut highlights = Highlights::default();
    highlights.point_in(&objects, 6, true);
    assert_eq!(highlights.pointed, BTreeSet::from([6]));
    highlights.point_in(&objects, 6, false);
    assert_eq!(highlights.pointed, BTreeSet::from([5, 6]));
    highlights.point_in(&objects, 1, true);
    assert_eq!(highlights.pointed, BTreeSet::from([5, 6]));
}

#[test]
fn what_moves_is_a_root_that_is_or_directly_holds_an_animated_object() {
    // GUID 7 is animated. A fountain (1) stands alone; a table (2)
    // lists one in a slot; a table (4) lists a tray (5) that lists one
    // (6); a plain lamp (8) stands alone; 9 was in the slot of 10,
    // which is gone, so stands on its own. The table 11 lists 12,
    // whose own slot word does not say so, and the table 13 does not
    // list 14, whose words do. 15's own entry, the list's first, is
    // not a slot.
    let listing = |mut o: Object, held: &[i16]| {
        o.slots = held
            .iter()
            .map(|&object| sims_formats::saved_objects::Slot { unknown: 0, object })
            .collect();
        o
    };
    let objects = [
        object(1, 7, [0, 0, 1], &[]),
        listing(object(2, 1, [0, 0, 1], &[]), &[0, 0, 3]),
        object(3, 7, [0, 0, 1], &[(CONTAINER, 2), (CONTAINER_SLOT, 1)]),
        listing(object(4, 1, [0, 0, 1], &[]), &[0, 5]),
        listing(
            object(5, 1, [0, 0, 1], &[(CONTAINER, 4), (CONTAINER_SLOT, 0)]),
            &[0, 6],
        ),
        object(6, 7, [0, 0, 1], &[(CONTAINER, 5), (CONTAINER_SLOT, 0)]),
        object(8, 1, [0, 0, 1], &[]),
        object(9, 7, [0, 0, 1], &[(CONTAINER, 10), (CONTAINER_SLOT, 0)]),
        listing(object(11, 1, [0, 0, 1], &[]), &[0, 12]),
        object(12, 7, [0, 0, 1], &[(CONTAINER, 11), (CONTAINER_SLOT, 3)]),
        listing(object(13, 1, [0, 0, 1], &[]), &[0, 0]),
        object(14, 7, [0, 0, 1], &[(CONTAINER, 13), (CONTAINER_SLOT, 0)]),
        listing(object(15, 1, [0, 0, 1], &[]), &[3, 0]),
    ];
    let all: CowMap<u16, Object> = objects.iter().map(|o| (o.id, o.clone())).collect();
    let moving = moving_roots(&all, |guid| guid == 7);
    assert_eq!(moving.into_iter().collect::<Vec<_>>(), vec![1, 2, 9, 11]);
}

#[test]
fn a_place_on_a_tile_counts_the_objects_linked_before_but_not_people() {
    // On one tile: a rug (9), a person (3), a chair (2), a table (5)
    // holding a cup (6). 7 and 8 are linked in a loop; 4 follows an
    // object that is gone; 10, after 4, was held by one that is gone.
    let objects = [
        object(9, 1, [0, 0, 1], &[]),
        object(2, 1, [0, 0, 1], &[(LINKED_AFTER, 3)]),
        object(5, 1, [0, 0, 1], &[(LINKED_AFTER, 2)]),
        object(6, 1, [0, 0, 1], &[(CONTAINER, 5), (LINKED_AFTER, 5)]),
        object(7, 1, [0, 0, 1], &[(LINKED_AFTER, 8)]),
        object(8, 1, [0, 0, 1], &[(LINKED_AFTER, 7)]),
        object(4, 1, [0, 0, 1], &[(LINKED_AFTER, 40)]),
        object(10, 1, [0, 0, 1], &[(CONTAINER, 41), (LINKED_AFTER, 4)]),
    ];
    let mut person = person_object(3, [0, 0, 1]);
    person.data[LINKED_AFTER] = 9;
    let all: CowMap<u16, Object> = objects
        .iter()
        .cloned()
        .chain([person])
        .map(|o| (o.id, o))
        .collect();
    let places = TilePlaces::new(&all);
    assert_eq!(
        [9, 2, 5, 6, 4, 10].map(|id| places.of(id)),
        [0, 1, 2, 0, 0, 1]
    );
    // The loop is cut where the walk from 7 comes back to it.
    assert_eq!([7, 8].map(|id| places.of(id)), [1, 0]);
    assert_eq!(places.of(40), 0);
}

#[test]
fn a_long_tile_is_walked_once() {
    // Each object is linked after the next higher ID, so a walk from
    // every object on its own would take half a billion steps.
    let last = 32_000u16;
    let all: CowMap<u16, Object> = (1..=last)
        .map(|id| {
            let before = if id == last { 0 } else { id as i16 + 1 };
            (id, object(id, 1, [0, 0, 1], &[(LINKED_AFTER, before)]))
        })
        .collect();
    let places = TilePlaces::new(&all);
    assert_eq!(
        [1, 2, last].map(|id| places.of(id)),
        [last - 1, last - 2, 0]
    );
}

#[test]
fn what_stands_still_is_drawn_first_then_by_tile_and_place() {
    let in_order = [
        // Still: rows from the far corner, each from the left.
        draw_key(false, [0, 2], 0, 5, 9),
        draw_key(false, [1, 1], 0, 5, 8),
        // One tile: the place, whatever the depth.
        draw_key(false, [2, 1], 0, 1, 7),
        draw_key(false, [2, 1], 1, 9, 6),
        // One place: the farther, then the lower ID.
        draw_key(false, [2, 1], 1, 4, 2),
        draw_key(false, [2, 1], 1, 4, 5),
        // What moves, however far.
        draw_key(true, [0, 0], 0, 9, 1),
        draw_key(true, [3, 3], 0, 1, 3),
    ];
    assert!(in_order.is_sorted_by(|a, b| a < b));
}

#[test]
fn what_a_holder_outside_the_list_holds_stays_in_slot_order() {
    // A person (9, not in the list) holds a drink (20) in slot 0 and a
    // book (10) in slot 4; a lamp (5) shares their tile.
    let objects = [
        object(5, 5, [3 * 16, 3 * 16, 1], &[]),
        object(
            10,
            10,
            [3 * 16, 3 * 16, 1],
            &[(CONTAINER, 9), (CONTAINER_SLOT, 4)],
        ),
        object(
            20,
            20,
            [3 * 16, 3 * 16, 1],
            &[(CONTAINER, 9), (CONTAINER_SLOT, 0)],
        ),
    ];
    let mut list: Vec<&Object> = objects.iter().collect();
    object_order(&mut list, &CowMap::new(), |o| (o.id, *o, o.id));
    let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
    let at = |id| ids.iter().position(|&i| i == id).unwrap();
    assert_eq!(ids.len(), 3);
    assert_eq!(at(10), at(20) + 1);
}

#[test]
fn what_a_hidden_holder_holds_keeps_its_holders_slot_order() {
    // A table (1) holds a tray (2, hidden: not in the list) in slot 0
    // and a plate (3) in slot 1; the tray holds a cup (4). A lamp (5)
    // is keyed after them all.
    let objects = [
        object(1, 1, [0, 0, 1], &[]),
        object(2, 2, [0, 0, 1], &[(CONTAINER, 1), (CONTAINER_SLOT, 0)]),
        object(3, 3, [0, 0, 1], &[(CONTAINER, 1), (CONTAINER_SLOT, 1)]),
        object(4, 4, [0, 0, 1], &[(CONTAINER, 2), (CONTAINER_SLOT, 0)]),
        object(5, 5, [0, 0, 1], &[]),
    ];
    let all = objects.iter().map(|o| (o.id, o.clone())).collect();
    let mut list: Vec<&Object> = objects.iter().filter(|o| o.id != 2).collect();
    let key = |o: &Object| [0, 0, 3, 0, 1, 2][usize::from(o.id)];
    object_order(&mut list, &all, |o| (o.id, *o, key(o)));
    let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
    assert_eq!(ids, vec![1, 4, 3, 5]);
    // With the tray's holder unknown too, the cup stands alone at its
    // own key, after the table and its plate.
    let mut list: Vec<&Object> = objects.iter().filter(|o| o.id != 2).collect();
    object_order(&mut list, &CowMap::new(), |o| (o.id, *o, key(o)));
    let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
    assert_eq!(ids, vec![1, 3, 4, 5]);
}

#[test]
fn a_loop_is_cut_at_its_holder_not_at_what_it_holds() {
    // 1 and 2 hold each other; 1 also holds a cup (3), keyed lowest; a
    // lamp (4) is keyed between the cup and the loop.
    let objects = [
        object(1, 1, [0, 0, 1], &[(CONTAINER, 2), (CONTAINER_SLOT, 0)]),
        object(2, 2, [0, 0, 1], &[(CONTAINER, 1), (CONTAINER_SLOT, 0)]),
        object(3, 3, [0, 0, 1], &[(CONTAINER, 1), (CONTAINER_SLOT, 1)]),
        object(4, 4, [0, 0, 1], &[]),
    ];
    let all = objects.iter().map(|o| (o.id, o.clone())).collect();
    let mut list: Vec<&Object> = objects.iter().collect();
    let key = |o: &Object| [0, 5, 6, 0, 3][usize::from(o.id)];
    object_order(&mut list, &all, |o| (o.id, *o, key(o)));
    let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
    assert_eq!(ids, vec![4, 1, 2, 3]);
}

#[test]
fn a_persons_own_holder_is_not_followed() {
    // A person (9, not in the list) holds a cup (3); the person's
    // holder word names a table (1). A lamp (2) is keyed between.
    let mut person = person_object(9, [0, 0, 1]);
    person.data[CONTAINER] = 1;
    let objects = [
        object(1, 1, [0, 0, 1], &[]),
        object(2, 2, [0, 0, 1], &[]),
        object(3, 3, [0, 0, 1], &[(CONTAINER, 9), (CONTAINER_SLOT, 0)]),
    ];
    let all: CowMap<u16, Object> = objects
        .iter()
        .cloned()
        .chain([person])
        .map(|o| (o.id, o))
        .collect();
    let mut list: Vec<&Object> = objects.iter().collect();
    object_order(&mut list, &all, |o| (o.id, *o, o.id));
    let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
    assert_eq!(ids, vec![1, 2, 3]);
}

#[test]
fn holders_that_hold_each_other_join_the_roots_at_the_lowest_key() {
    // 1 and 2 hold each other; 3 is in neither; 2 has the lowest key
    // of the loop, between 3's and 4's.
    let objects = [
        object(1, 1, [0, 0, 1], &[(CONTAINER, 2), (CONTAINER_SLOT, 0)]),
        object(2, 2, [0, 0, 1], &[(CONTAINER, 1), (CONTAINER_SLOT, 0)]),
        object(3, 3, [0, 0, 1], &[]),
        object(4, 4, [0, 0, 1], &[]),
        // Its own holder: no holder.
        object(5, 5, [0, 0, 1], &[(CONTAINER, 5), (CONTAINER_SLOT, 0)]),
    ];
    let all = objects.iter().map(|o| (o.id, o.clone())).collect();
    let mut list: Vec<&Object> = objects.iter().collect();
    let key = |o: &Object| [0, 9, 2, 1, 3, 0][usize::from(o.id)];
    object_order(&mut list, &all, |o| (o.id, *o, key(o)));
    let ids: Vec<u16> = list.iter().map(|o| o.id).collect();
    assert_eq!(ids, vec![5, 3, 2, 1, 4]);
}
