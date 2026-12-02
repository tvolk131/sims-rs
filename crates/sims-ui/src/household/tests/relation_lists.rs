//! Zodiac signs and the relationship list.

use super::*;

#[test]
fn the_sign_is_the_nearest_profile_or_the_saved_one() {
    // Each sign's own traits give it.
    for (n, profile) in ZODIAC_PROFILES.iter().enumerate() {
        let traits = profile.map(|p| (p * 100.0) as i16);
        assert_eq!(nearest_sign(traits), n as u8 + 1);
    }
    // Equally near two signs, the first is kept: no traits at all are
    // 133 from both Cancer and Aquarius.
    assert_eq!(nearest_sign([0; 5]), 4);
    // In the game's 24-bit precision these traits are as near
    // Sagittarius as Aquarius, so Sagittarius, the first, is kept; in
    // 53-bit precision Aquarius would be nearer.
    assert_eq!(nearest_sign([274, 503, 864, 245, 614]), 9);
    // Through the person data: the traits by their words, a saved
    // sign held to 1..=12, and none for a kind above 1.
    let person = |words: &[(usize, i16)]| {
        let words = words.to_vec();
        move |n: usize| words.iter().find(|w| w.0 == n).map_or(0, |w| w.1)
    };
    let leo = [(6, 1000), (2, 300), (5, 400), (7, 400), (3, 400)];
    assert_eq!(zodiac(person(&leo)), Some(5));
    let mut saved = leo.to_vec();
    saved.push((ZODIAC, 2));
    assert_eq!(zodiac(person(&saved)), Some(2));
    assert_eq!(zodiac(person(&[(ZODIAC, 40)])), Some(12));
    assert_eq!(zodiac(person(&[(ZODIAC, -3)])), Some(1));
    assert_eq!(zodiac(person(&[(65, 2)])), None);
    assert_eq!(zodiac(person(&[(65, 1), (ZODIAC, 4)])), Some(4));
}

#[test]
fn a_record_stands_for_its_type_in_the_relationship_list() {
    let listed = |viewer_rows: &[(i32, i32)]| {
        let mut world = World::empty();
        world.neighbors.slots = vec![
            Some(record(1, 100, viewer_rows)),
            Some(record(2, 200, &[])),
            Some(record(3, 200, &[])),
            Some(record(4, 300, &[])),
        ];
        relations(&world, 100, &[], &known())
            .iter()
            .map(|r| (r.id, r.daily))
            .collect::<Vec<_>>()
    };
    // Records 2 and 3 are one type: both are listed with the row
    // toward 2, the type's first record, and a row toward 3 alone
    // lists neither, as the original's list does.
    assert_eq!(listed(&[(2, 40), (4, 10)]), [(2, 40), (3, 40), (4, 10)]);
    assert_eq!(listed(&[(3, 40), (4, 10)]), [(4, 10)]);
    // Nobody known, or a viewer without a record: an empty list.
    assert_eq!(listed(&[]), []);
    assert!(relations(&World::empty(), 100, &[], &known()).is_empty());
}

/// 0x4e9fad's last tie: two equally liked acquaintances come in the
/// order of their places in the interface's table of person types
/// (0x4ea035 compares the places 0x4e9753 gave), not by record. A
/// type missing from the table is not listed (0x4e9e8c); a type made
/// while the game runs comes after the startup ones (0x4e8a3a).
#[test]
fn equally_liked_acquaintances_tie_on_the_portrait_table_place() {
    let mut world = World::empty();
    world.neighbors.slots = vec![
        Some(record(1, 100, &[(2, 30), (3, 30), (4, 30), (5, 30)])),
        Some(record(2, 200, &[])),
        Some(record(3, 300, &[])),
        Some(record(4, 400, &[])),
        Some(record(5, 500, &[])),
    ];
    let mut known = known();
    // The registry put 300 before 200; 400 has no place; 500 was made.
    known.portraits = vec![100, 300, 200];
    world.characters.made.insert(
        500,
        sims_sim::characters::Character {
            template: 100,
            file: 0,
            strings: BTreeMap::new(),
        },
    );
    let ids: Vec<_> = relations(&world, 100, &[], &known)
        .iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(ids, [3, 2, 5]);
    assert_eq!(known.portrait_place(&world, 500), Some(3));
    assert_eq!(known.portrait_place(&world, 400), None);
    assert_eq!(first_relation(&world, 100, &[], &known), Some(300));
}

/// Made types take their places in the order made (0x4265fd →
/// 0x4e8a3a), not by GUID: two made in one tick share the GUID's high
/// word (the tick) and can descend in the low (0x4260e1's draw).
#[test]
fn made_types_tie_in_the_order_they_were_made() {
    // Made in one tick: first 0x0005_7000, then 0x0005_1000.
    let (first, second) = (0x0005_7000_u32, 0x0005_1000_u32);
    let mut world = World::empty();
    world.neighbors.slots = vec![
        Some(record(1, 100, &[(6, 30), (7, 30)])),
        Some(record(6, first, &[])),
        Some(record(7, second, &[])),
    ];
    let made = |template| sims_sim::characters::Character {
        template,
        file: 0,
        strings: BTreeMap::new(),
    };
    world.characters.made.insert(first, made(100));
    world.characters.made.insert(second, made(100));
    let mut known = known();
    known.characters.extend([first, second]);
    known.portraits = vec![100];
    assert_eq!(known.portrait_place(&world, first), Some(1));
    assert_eq!(known.portrait_place(&world, second), Some(2));
    let ids: Vec<_> = relations(&world, 100, &[], &known)
        .iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(
        ids,
        [6, 7],
        "the first made first, though its GUID is higher"
    );
    assert_eq!(first_relation(&world, 100, &[], &known), Some(first));

    // The order survives the world's encoding, and a save (`Saved`
    // keeps the world's encoding), as the map is written in it.
    let back = World::decode(&world.encode()).unwrap();
    assert_eq!(
        back.characters.made.keys().copied().collect::<Vec<_>>(),
        [first, second]
    );
    assert_eq!(known.portrait_place(&back, second), Some(2));
}

#[test]
fn the_relationship_list_leaves_out_who_the_original_leaves_out() {
    let rows: Vec<(i32, i32)> = (2..=6).map(|id| (id, 10 * id)).collect();
    let mut world = World::empty();
    world.neighbors.slots = vec![Some(record(1, 100, &rows))];
    // 2 is a character of a family; 3 has no family; 4's type is not
    // a character; 5 is neither, but its word 32 is 6; 6 has fame.
    let mut people: Vec<_> = (2..=6).map(|id| record(id, 100 * id as u32, &[])).collect();
    people[1].data[sims_sim::neighbors::FAMILY] = 0;
    people[3].data[sims_sim::neighbors::FAMILY] = 0;
    people[3].data[VISITOR] = LISTED_ANYWAY;
    people[4].data[FAME] = 3;
    world.neighbors.slots.extend(people.into_iter().map(Some));
    let mut known = known();
    known.characters.remove(&400);
    known.characters.remove(&500);
    let listed = relations(&world, 100, &[], &known);
    let ids: Vec<_> = listed.iter().map(|r| (r.id, r.star)).collect();
    assert_eq!(ids, [(6, true), (5, false), (2, false)]);

    // A person on the lot is judged by their own data, not the
    // record's: give person 300 a family on the lot.
    use sims_formats::saved_objects::{Interaction, Person};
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
    let mut data = vec![0; sims_sim::neighbors::PERSON_WORDS];
    data[sims_sim::neighbors::FAMILY] = 7;
    data[FAME] = 1;
    let person = Person {
        animation_events: 0,
        engaged: 0,
        appearance: Default::default(),
        accessories: Vec::new(),
        animations: Default::default(),
        routing_state: 0,
        floats: [0.0; 9],
        previous_motives: [0.0; 16],
        motives: [0.0; 16],
        data,
        routing_frames: 0,
        active: idle.clone(),
        last: idle,
        queue: Vec::new(),
        object_uses: Vec::new(),
        motive_deltas: Vec::new(),
    };
    let object = sims_sim::Object {
        id: 30,
        guid: 300,
        footprint: [0; 4],
        position: [0; 3],
        unknown_short: 0,
        attributes: Vec::new(),
        temps: Default::default(),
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
        person: Some(Box::new(person)),
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    };
    world.objects.insert(30, object);
    world.people.push(30);
    let listed = relations(&world, 100, &[], &known);
    let ids: Vec<_> = listed.iter().map(|r| (r.id, r.star)).collect();
    assert_eq!(ids, [(3, true), (6, true), (5, false), (2, false)]);
}
