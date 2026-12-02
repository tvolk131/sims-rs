//! Pie menus, joining, visitors and every person listing every object.

use super::*;

#[test]
fn the_selected_goth_lists_pie_menus_and_picks_from_them() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let sim = lot.load_report().finished.unwrap().sim.unwrap();
    lot.step().unwrap();
    let queue = |lot: &Lot| {
        lot.world().objects[&sim]
            .person
            .as_ref()
            .unwrap()
            .queue
            .clone()
    };

    // Object 10 (phone) runs Call Cab's check tree (0x2074), which formats
    // `$$Local:1` action strings through 0x44bf1a into cab fares and
    // service entries.
    let phone = lot.pie_menu(sim, 10).unwrap_or_else(|e| panic!("{e}"));
    let phone_named: Vec<_> = phone
        .entries
        .iter()
        .filter_map(|e| e.name.as_deref())
        .collect();
    assert_eq!(
        phone_named,
        [
            "Call Cab.../Go to Magic Town - $50",
            "Call Cab.../Go to Studio Town - $50",
            "Call Cab.../Explore Old Town",
            "Call Cab.../Go On Vacation - $500",
            "Call Cab.../Go Downtown - $50",
            "Services.../Caterer",
        ]
    );
    // Objects 4 and 253 (the other phones on the lot) list Call Cab too.
    for target in [4u16, 253] {
        let menu = lot.pie_menu(sim, target).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            menu.entries
                .iter()
                .any(|e| e.name.as_deref() == Some("Call Cab.../Go to Magic Town - $50")),
            "object {target}: {menu:?}"
        );
    }
    // Object 18's check tree reads the advertisement record (scope 12)
    // before Find Best Interaction first copies into it: the game's start
    // left it zeroed.
    lot.pie_menu(sim, 18).unwrap_or_else(|e| panic!("{e}"));

    // Person 16: listing changes the lot (its check trees' work), and
    // the change is kept.
    let before = lot.world().hash();
    let menu = lot.pie_menu(sim, 16).unwrap_or_else(|e| panic!("{e}"));
    assert_ne!(lot.world().hash(), before);

    assert!(!menu.entries.is_empty());
    assert!(
        menu.entries
            .iter()
            .all(|e| e.action.caller == sim as i16 && e.action.uid == 0)
    );

    // The fridge's check tree names its entries, one for each meal.
    let menu = lot.pie_menu(sim, 118).unwrap_or_else(|e| panic!("{e}"));
    let named: Vec<_> = menu
        .entries
        .iter()
        .filter_map(|e| e.name.as_deref())
        .collect();
    assert_eq!(
        named,
        ["Have Quick Breakfast", "Have Breakfast", "Serve Breakfast"]
    );

    // Object 1's first entry is queued.
    let menu = lot.pie_menu(sim, 1).unwrap_or_else(|e| panic!("{e}"));
    let action = menu.entries[0].action.clone();
    let queued = lot.pick(sim, action).unwrap();
    assert!(queued.is_some());
    assert_eq!(queue(&lot).last().map(|a| a.uid), queued);
    lot.step().unwrap();

    // Person 16's entries run at once (0x45d240). The first one's tree
    // runs a tree by name on my thread (0x44ba26 mode 0), which queues
    // the social on me, through the object it made, and that action is
    // copied over the running one (0x45d5a5): the pick returns the queued
    // action's number.
    let menu = lot.pie_menu(sim, 16).unwrap_or_else(|e| panic!("{e}"));
    let first = menu.entries[0].action.clone();
    let queued = lot.pick(sim, first).unwrap_or_else(|e| panic!("{e}"));
    let last = queue(&lot).last().cloned().unwrap();
    assert_eq!(Some(last.uid), queued);
    assert_eq!((last.caller, last.icon), (sim as i16, 16));
    assert_ne!(last.target, 16);
    // The social clears person 16's base slot (Animate Sim clip 0,
    // 0x58957e), sets person 21's word 72 (Generic Sims Call routine 15,
    // 0x44fe3c) and reads the Goth family's friend count (scope 24 field
    // 9, 0x425b5d).
    for _ in 0..258 {
        lot.step().unwrap_or_else(|e| panic!("{e}"));
        assert!(lot.world().headlines.is_empty());
    }
    // Tick 261: tree 0x200e shows the icon "+ " (kind 6, index 16:
    // sprite 616, 9 frames) over me for 100 ticks, and my tick's tail
    // counts it down once.
    lot.step().unwrap_or_else(|e| panic!("{e}"));
    let shown = |duration| Headline {
        priority: 1,
        duration,
    };
    assert_eq!(lot.world().headlines, BTreeMap::from([(sim, shown(99))]));
    // Tick 262: person 16 shows one too.
    lot.step().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        lot.world().headlines,
        BTreeMap::from([(16, shown(99)), (sim, shown(98))])
    );
    // Tick 264: the social ends. Person word 73 was set, so it is cleared
    // and my footprint worked out again (0x45e756).
    lot.step().unwrap_or_else(|e| panic!("{e}"));
    assert_ne!(
        lot.world().objects[&sim].person.as_ref().unwrap().data[73],
        0
    );
    lot.step().unwrap_or_else(|e| panic!("{e}"));
    let person = lot.world().objects[&sim].person.as_ref().unwrap();
    assert_eq!((person.active.target, person.data[73]), (0, 0));
    // The headlines count down to 0 and stop showing.
    for _ in 0..96 {
        lot.step().unwrap_or_else(|e| panic!("{e}"));
    }
    assert_eq!(lot.world().headlines, BTreeMap::from([(16, shown(1))]));
    lot.step().unwrap_or_else(|e| panic!("{e}"));
    assert!(lot.world().headlines.is_empty());
    // The salesman (object 259) still has a door knock playing when he
    // is taken off the lot at tick 597; the reset that deletes him
    // removes the clip at once (0x586b63), and the lot runs on past it
    // (checked here to tick 625; it was run to 3625 without a stop).
    // His id is reused by another object before tick 625.
    while lot.ticks() < 596 {
        lot.step().unwrap_or_else(|e| panic!("{e}"));
    }
    let layer = lot.world().animators[&259].foreground.as_ref().unwrap();
    assert_eq!(layer.clip, "A2O-door-knock");
    lot.step().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(lot.ticks(), 597);
    assert!(!lot.world().objects.contains_key(&259));
    assert!(!lot.world().animators.contains_key(&259));
    while lot.ticks() < 625 {
        lot.step().unwrap_or_else(|e| panic!("{e}"));
    }
}

/// The pie's entry the pointer reaches is checked again (0x48df28) as
/// autonomy checks: its check tree runs on the lot with the argument 1,
/// the advertisement record takes the entry's, and the person's temps
/// are put back.
#[test]
fn reaching_a_pie_entry_checks_its_action_again() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let sim = lot.load_report().finished.unwrap().sim.unwrap();
    for _ in 0..50 {
        lot.step().unwrap();
    }
    let menu = lot.pie_menu(sim, 118).unwrap_or_else(|e| panic!("{e}"));
    let snack = menu
        .entries
        .iter()
        .find(|e| e.name.is_none() && e.action.table_index == 1)
        .expect("Have A Snack")
        .action
        .clone();
    // The listing's last check (the fridge's last entry) failed.
    assert!(!lot.world().objects[&sim].last_result);
    let temps = lot.world().objects[&sim].temps.clone();
    let before = lot.world().hash();
    let checked = lot
        .highlight(sim, snack.clone())
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(checked.action.flags, 12, "{:?}", checked.action);
    // Only its flags are the check's.
    assert_eq!(
        format!(
            "{:?}",
            sims_formats::saved_objects::Interaction {
                flags: snack.flags,
                ..checked.action.clone()
            }
        ),
        format!("{snack:?}")
    );
    let me = &lot.world().objects[&sim];
    assert!(me.last_result, "the entry's check tree passed");
    assert_eq!(me.temps, temps);
    assert_ne!(lot.world().hash(), before);
    assert!(lot.world().advertisement_record.is_some());
    // A target that is not there is refused, and the lot is unchanged.
    let before = lot.world().hash();
    let gone = sims_formats::saved_objects::Interaction {
        target: 30000,
        ..snack
    };
    assert!(lot.highlight(sim, gone).is_err());
    assert_eq!(lot.world().hash(), before);
}

/// At tick 1500 of the Goth house, person 18 runs menu 1 of object 217,
/// which may be joined. Its pie menu on another person ends with the offer
/// to join it (0x45866d, 0x41ee99), whose caller is that person; picking
/// it queues the offer on that person, who takes it up and keeps its join
/// word while it runs.
#[test]
fn the_pie_menu_on_another_goth_offers_to_join_what_i_run() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3, 3], Frames::default()).unwrap();
    while lot.ticks() < 1500 {
        lot.step().unwrap_or_else(|e| panic!("{e}"));
    }
    let (me, other) = (18, 16);
    let running = |lot: &Lot, id: u16| {
        lot.world().objects[&id]
            .person
            .as_ref()
            .unwrap()
            .active
            .clone()
    };
    let mine = running(&lot, me);
    assert_eq!((mine.target, mine.table_index), (217, 1));
    let menu = lot.pie_menu(me, other).unwrap_or_else(|e| panic!("{e}"));
    let (offer, entries) = menu.entries.split_last().unwrap();
    assert!(
        entries
            .iter()
            .all(|e| e.action.join == 0 && e.action.caller == me as i16)
    );
    let offer = offer.action.clone();
    assert_eq!(
        (
            offer.join,
            offer.caller,
            offer.target,
            offer.table_index,
            offer.args,
            offer.priority,
            offer.flags & 0x1c,
        ),
        (1, other as i16, 217, 2, [0, 0, me as i16, 0], 50, 0xc)
    );
    // Picking it queues it on the other person, not on me.
    let mine_queued = lot.world().objects[&me]
        .person
        .as_ref()
        .unwrap()
        .queue
        .len();
    let uid = lot
        .pick(me, offer.clone())
        .unwrap_or_else(|e| panic!("{e}"))
        .expect("queued");
    assert_eq!(
        lot.world().objects[&me]
            .person
            .as_ref()
            .unwrap()
            .queue
            .len(),
        mine_queued
    );
    let queue = &lot.world().objects[&other].person.as_ref().unwrap().queue;
    assert!(queue.iter().any(|a| a.uid == uid && a.join == 1));
    // The other person starts it: Idle For Input's check passes the join's
    // arguments, and the running action keeps its join word.
    for _ in 0..100 {
        lot.step().unwrap_or_else(|e| panic!("{e}"));
    }
    let joined = running(&lot, other);
    assert_eq!(
        (joined.uid, joined.join, joined.target, joined.table_index),
        (uid, 1, 217, 2)
    );
}

/// At tick 6000 of the Goth house, visitors (persons 24 and 26) are on the
/// lot. Listing their pie menus on category 4 and 7 objects (objects 112,
/// 113, 124–129 and 211–213) checks for `Token - Hotel Key` (type 0xd,
/// 0x3ac022d6) in their neighbor-ID inventory (0x42a8a1, 0x43e21a,
/// 0x41f660) instead of failing loudly. (In `UserData/Neighborhood.iff`
/// both visitors already carry empty inventories, so missing-inventory
/// creation is covered by the synthetic fixture tests.)
#[test]
fn a_goth_visitor_lists_category_4_and_7_objects_via_the_hotel_key_check() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3, 3], Frames::default()).unwrap();
    while lot.ticks() < 6000 {
        lot.step().unwrap_or_else(|e| panic!("{e}"));
    }
    let visitors: Vec<u16> = lot
        .world()
        .objects
        .values()
        .filter(|o| o.person.as_ref().is_some_and(|p| p.data[32] != 0))
        .map(|o| o.id)
        .collect();
    assert!(
        visitors.contains(&24) && visitors.contains(&26),
        "visitors at 6000: {visitors:?}"
    );
    let targets = [112u16, 113, 124, 125, 126, 127, 128, 129, 211, 212, 213];
    for &target in &targets {
        assert!(
            matches!(lot.world().objects[&target].data[59], 4 | 7),
            "object {target} category {}",
            lot.world().objects[&target].data[59]
        );
    }

    let inventories_before = lot.world().neighbors.inventories.len();
    for &visitor in &[24u16, 26] {
        let neighbor = lot.world().objects[&visitor].person.as_ref().unwrap().data[31];
        assert!(
            lot.world()
                .neighbors
                .inventories
                .iter()
                .any(|inv| inv.neighbor == neighbor),
            "visitor {visitor} (neighbor {neighbor}) already has a saved inventory"
        );
        for &target in &targets {
            lot.pie_menu(visitor, target)
                .unwrap_or_else(|e| panic!("visitor {visitor} on {target}: {e}"));
        }
    }
    assert_eq!(lot.world().neighbors.inventories.len(), inventories_before);
}

/// Every person's pie menu on every object of the Goth house lists cleanly
/// at ticks 0, 1500, and 6000 (the three probe points from
/// `docs/decisions/20261120-check-tree-faults-and-failed-play-steps.md`,
/// closing Call Cab's `$$Local:1` formatter as the last of the three
/// Goth pie-listing failures).
#[test]
fn every_person_lists_every_object_on_the_goth_house_at_0_1500_and_6000() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3, 3], Frames::default()).unwrap();
    for target_tick in [0u32, 1500, 6000] {
        while lot.ticks() < target_tick {
            lot.step()
                .unwrap_or_else(|e| panic!("tick {}: {e}", lot.ticks()));
        }
        let saved = lot.save().unwrap();
        let people: Vec<u16> = lot.world().people.clone();
        let objects: Vec<u16> = lot.world().objects.keys().copied().collect();
        assert!(!people.is_empty(), "tick {target_tick}");
        for &person in &people {
            for &object in &objects {
                lot.restore(saved.clone()).unwrap();
                lot.pie_menu(person, object).unwrap_or_else(|e| {
                    panic!("tick {target_tick}: person {person} on object {object} failed: {e}")
                });
            }
        }
        lot.restore(saved).unwrap();
    }
}
