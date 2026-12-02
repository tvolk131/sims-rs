//! Clock and money text, budget mode, pets, portrait badges and emergencies.

use super::*;

#[test]
fn clock_and_money_text() {
    assert_eq!(snapshot(6, 30, 0).clock(), "AM  6:30");
    assert_eq!(snapshot(0, 5, 0).clock(), "AM 12:05");
    assert_eq!(snapshot(12, 0, 0).clock(), "PM 12:00");
    assert_eq!(snapshot(23, 59, 0).clock(), "PM 11:59");
    assert_eq!(snapshot(-1, 99, 0).clock(), "PM 11:59");
    assert_eq!(snapshot(0, 0, 2542).money(), "$2,542");
    assert_eq!(snapshot(0, 0, 0).money(), "$0");
    assert_eq!(snapshot(0, 0, 1_234_567).money(), "$1,234,567");
    assert_eq!(snapshot(0, 0, i32::MIN).money(), "-$2,147,483,648");
}
#[test]
fn budget_mode_pet_flag_and_non_residential_family_friends() {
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
    let make_sim = |id: u16, guid: u32, family: i16, kind: i16, selected: bool| {
        let mut data = vec![0; sims_sim::neighbors::PERSON_WORDS];
        data[sims_sim::neighbors::FAMILY] = family;
        data[sims_sim::neighbors::KIND] = kind;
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
            last: idle.clone(),
            queue: Vec::new(),
            object_uses: Vec::new(),
            motive_deltas: Vec::new(),
        };
        sims_sim::Object {
            id,
            guid,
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
            selected,
        }
    };

    let mut world = World::empty();
    world.globals.resize(33, 0);
    world.globals[9] = 1; // lot family = 1
    world.families.push(sims_sim::neighbors::Family {
        id: 1,
        house: 5,
        members: vec![100],
        friends: 4,
        stale: false,
    });
    world.families.push(sims_sim::neighbors::Family {
        id: 2,
        house: 7,
        members: vec![200],
        friends: 9,
        stale: false,
    });
    // Sim 10 (human, family 2, selected) and Sim 11 (pet, family 1).
    world.objects.insert(10, make_sim(10, 200, 2, 1, true));
    world.objects.insert(11, make_sim(11, 100, 1, 2, false));
    world.people = vec![10, 11];

    let members = [200, 100];
    // Global 32 == 0 -> show_money true; pet flag reads data[KIND] > 1.
    let s = Snapshot::read(&world, &members);
    assert!(s.show_money);
    assert!(!s.residents[0].pet);
    assert!(s.residents[1].pet);
    assert_eq!(s.family_friends, 4);

    // Global 32 == 1 -> show_money false (0x4f24fa -> 0x4cfe0a -> 0x53b2a4).
    // Global 32 == 2 -> show_money true (exact equality with 1).
    world.globals[32] = 1;
    assert!(!Snapshot::read(&world, &members).show_money);
    world.globals[32] = 2;
    assert!(Snapshot::read(&world, &members).show_money);
    world.globals[32] = 0;

    // Residential lot reads global 9's family (4) for both cluster and job;
    // non-residential reads selected Sim's person.data[FAMILY] (family 2 -> 9)
    // for cluster_friends (0x4cfcdb), while family_friends stays global 9 (4)
    // for the Job panel (0x4ea8ed, 0x531095).
    let res = Snapshot::read(&world, &members).with_zoning(&world, true, 50);
    assert_eq!((res.family_friends, res.cluster_friends), (4, 4));
    let non_res = Snapshot::read(&world, &members).with_zoning(&world, false, 50);
    assert_eq!((non_res.family_friends, non_res.cluster_friends), (4, 9));

    // Stale non-residential family recomputes cluster_friends via
    // count_family_friends (0x427219), keeping family_friends on global 9.
    world.neighbors.slots = vec![
        Some(record(1, 200, &[(2, 60)])),
        Some(record(2, 300, &[(1, 60)])),
    ];
    world.neighbors.slots[0].as_mut().unwrap().data[sims_sim::neighbors::FAMILY] = 2;
    world.neighbors.slots[1].as_mut().unwrap().data[sims_sim::neighbors::FAMILY] = 3;
    world.families[1].friends = 0;
    world.families[1].stale = true;
    let stale_non_res = Snapshot::read(&world, &members).with_zoning(&world, false, 50);
    assert_eq!(
        (stale_non_res.family_friends, stale_non_res.cluster_friends),
        (4, 1)
    );
    // with_relations also respects residential=false for stale recomputation.
    let mut stale_rel = Snapshot::read(&world, &members);
    stale_rel.residential = false;
    let stale_rel = stale_rel.with_relations(&world, &members, &known());
    assert_eq!(
        (stale_rel.family_friends, stale_rel.cluster_friends),
        (4, 1)
    );

    // Non-residential with nobody selected -> cluster_friends 0, family_friends 4.
    world.objects.get_mut(&10).unwrap().selected = false;
    let nobody = Snapshot::read(&world, &members).with_zoning(&world, false, 50);
    assert_eq!((nobody.family_friends, nobody.cluster_friends), (4, 0));

    // Duplicate GUID with a LOWER object ID appended later in `world.people`
    // (`0x4e9608`): registry scan order wins over ascending object ID.
    let mut lower_dup = make_sim(1, 200, 2, 1, true);
    lower_dup.person.as_mut().unwrap().data[10] = 900;
    world
        .objects
        .get_mut(&10)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[10] = 200;
    world.objects.insert(1, lower_dup);
    world.people.push(1);
    let dup_snap = Snapshot::read(&world, &members);
    assert_eq!(dup_snap.residents[0].object, 10);
    assert_eq!(dup_snap.residents[0].skills[0], 200);
    assert_eq!(dup_snap.selected, Some(1));
    assert_eq!(dup_snap.selected_guid, Some(200));
    assert_eq!(dup_snap.selected_resident().map(|r| r.object), Some(10));

    // When `world.people` is populated, an unregistered person in
    // `world.objects` is NOT surfaced (`0x4e9625..0x4e964c` returns null).
    world.objects.insert(99, make_sim(99, 300, 1, 1, false));
    assert!(first_person_for_guid(&world, 300).is_none());
}
#[test]
fn the_portrait_badge_follows_person_data_86_and_87() {
    let resident = |words: [i16; 2], career: i16, has_career: bool, child: bool| Resident {
        object: 1,
        guid: 1,
        motives: [0.0; 16],
        personality: [0; 5],
        zodiac: None,
        skills: [0; 6],
        job: [career, 1],
        has_career,
        needs: [0; 6],
        child,
        school_age: child,
        female: false,
        pet: false,
        pet_kind: None,
        performance: 0,
        school_grade: String::new(),
        fame_score: 0,
        fame_level: 0,
        fame_title: String::new(),
        fame_needs: [0; 6],
        fame_friends_text: String::new(),
        work: Work::default(),
        interests: [0; 19],
        portrait_words: words,
        sign_word: 0,
    };
    use PortraitBadge::{Career, None as Nothing, Transformed};
    for (words, career, has_career, child, badge) in [
        ([0, 0], 9, true, false, Nothing),
        // Word 87 shows the career's row, in the icons' 22 rows.
        ([0, 1], 9, true, false, Career(9)),
        ([5, 3], 21, true, false, Career(21)),
        ([0, 1], 22, true, false, Nothing),
        // A career `work.iff` lacks, or none: no row.
        ([0, 1], 9, false, false, Nothing),
        // A child's is row 11, whatever the career.
        ([0, 1], -1, false, true, Career(11)),
        // Word 86 only when word 87 is not above 0.
        ([1, 0], 9, true, false, Transformed),
        ([1, -1], 9, true, false, Transformed),
        ([-1, 0], 9, true, false, Nothing),
    ] {
        assert_eq!(
            resident(words, career, has_career, child).portrait_badge(),
            badge,
            "{words:?} {career} {has_career} {child}"
        );
    }
}

#[test]
fn snapshot_tracks_active_emergencies_from_world_fires() {
    let mut world = World::empty();
    assert!(!Snapshot::read(&world, &[]).emergency_active);
    world.fires.push(42);
    assert!(Snapshot::read(&world, &[]).emergency_active);
    world.fires.clear();
    assert!(!Snapshot::read(&world, &[]).emergency_active);
}
