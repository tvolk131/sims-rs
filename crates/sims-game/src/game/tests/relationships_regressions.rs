//! Relationships and interests review regressions.

use super::*;

#[test]
fn relationships_and_interests_round1_regressions_sync_selection_clamping_modal_and_formatting() {
    use sims_sim::neighbors::{Neighbor, Row};
    use sims_ui::balloon::{Help, Texts};
    use sims_ui::command::{Command, Panel as UiPanel, Relations};
    use sims_ui::dialog::FamilyInfo;
    use sims_ui::household::{ZODIAC, nearest_zodiac_sign};
    use sims_ui::hud::Kind;
    use sims_vm::SoundEvent;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);

    let first = game.lot.world().selected().expect("selected Sim");
    let second = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first)
        .expect("second household Sim");
    let first_guid = game.lot.world().objects[&first].guid;
    let second_guid = game.lot.world().objects[&second].guid;

    // Synthetic neighbors:
    // - 12 neighbors for `first` (3 pages at 800 px):
    //   slot 0: `surname_only` (empty first name, surname "Beta", data[70]==0)
    //   slot 1: `neg_sign` (data[70]==-3)
    //   slot 2: `high_sign` (data[70]==99)
    //   slots 3..12: `filler[0..9]`
    // - 1 neighbor for `second`: `sync_target` (data[70]==0)
    let surname_only_guid: u32 = 0x7F00_A001;
    let neg_sign_guid: u32 = 0x7F00_A002;
    let high_sign_guid: u32 = 0x7F00_A003;
    let sync_target_guid: u32 = 0x7F00_A004;
    let filler_guids: Vec<u32> = (0u32..9).map(|i| 0x7F00_A100 + i).collect();

    let make_data = |person_type: i16, family: i16, sign: i16, traits: [i16; 5]| {
        let mut d = vec![0i16; 88];
        d[32] = person_type;
        d[61] = family;
        d[ZODIAC] = sign;
        d[6] = traits[0];
        d[2] = traits[1];
        d[5] = traits[2];
        d[7] = traits[3];
        d[3] = traits[4];
        d
    };
    let sync_traits = [500, 400, 800, 500, 300];
    let surname_traits = [800, 300, 300, 500, 600];

    fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let saved = game.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        f(&mut world);
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        game.lot
            .restore(Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");
    }

    patch_world(&mut game, |world| {
        if let Some(p) = world
            .objects
            .get_mut(&first)
            .and_then(|o| o.person.as_mut())
        {
            p.data[58] = 27; // adult
            p.data[65] = 0;
        }
        if let Some(p) = world
            .objects
            .get_mut(&second)
            .and_then(|o| o.person.as_mut())
        {
            p.data[58] = 9; // school-age child for Interests adult -> child -> adult test
            p.data[65] = 0;
        }
        let mut next_id = world
            .neighbors
            .slots
            .iter()
            .flatten()
            .map(|n| n.id)
            .max()
            .unwrap_or(0)
            + 1;
        let mut ensure = |guid: u32, data: Vec<i16>| -> i16 {
            if let Some(n) = world.neighbors.first_of(guid) {
                return n.id;
            }
            let id = next_id;
            next_id += 1;
            world.neighbors.slots.push(Some(Neighbor {
                id,
                guid,
                revision: 1,
                data,
                relationships: Vec::new(),
                friends: 0,
                stale: false,
            }));
            id
        };
        let first_nid = ensure(first_guid, make_data(1, 1, 1, [500; 5]));
        let second_nid = ensure(second_guid, make_data(1, 1, 2, [500; 5]));
        let surname_nid = ensure(surname_only_guid, make_data(1, 2, 0, surname_traits));
        let neg_nid = ensure(neg_sign_guid, make_data(1, 2, -3, [500; 5]));
        let high_nid = ensure(high_sign_guid, make_data(1, 2, 99, [500; 5]));
        let sync_nid = ensure(sync_target_guid, make_data(1, 2, 0, sync_traits));
        let filler_nids: Vec<i16> = filler_guids
            .iter()
            .map(|&g| ensure(g, make_data(1, 2, 4, [500; 5])))
            .collect();

        if let Some(n) = world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|n| n.id == first_nid)
        {
            n.relationships.clear();
            n.relationships.push(Row {
                target: i32::from(surname_nid),
                values: vec![95, 0, 10, 0],
            });
            n.relationships.push(Row {
                target: i32::from(neg_nid),
                values: vec![90, 0, 10, 0],
            });
            n.relationships.push(Row {
                target: i32::from(high_nid),
                values: vec![85, 0, 10, 0],
            });
            for (i, &fid) in filler_nids.iter().enumerate() {
                let s = 80 - (i as i32 * 5);
                n.relationships.push(Row {
                    target: i32::from(fid),
                    values: vec![s, 0, s, 0],
                });
            }
        }
        if let Some(n) = world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|n| n.id == second_nid)
        {
            n.relationships.clear();
            n.relationships.push(Row {
                target: i32::from(sync_nid),
                values: vec![75, 0, 75, 0],
            });
        }
    });

    {
        let known = game.hud.known_mut();
        known.friendship = 50;
        for g in [
            first_guid,
            second_guid,
            surname_only_guid,
            neg_sign_guid,
            high_sign_guid,
            sync_target_guid,
        ]
        .into_iter()
        .chain(filler_guids.iter().copied())
        {
            known.characters.insert(g);
            if !known.portraits.contains(&g) {
                known.portraits.push(g);
            }
        }
        let faces = game.hud.faces_mut();
        // `surname_only_guid` intentionally has NO first name (`0x4e9b8b`).
        faces.insert_bio(surname_only_guid, "Surname bio.");
        faces.insert_name(neg_sign_guid, "Neg");
        faces.insert_bio(neg_sign_guid, "Neg bio.");
        faces.insert_name(high_sign_guid, "High");
        faces.insert_bio(high_sign_guid, "High bio.");
        faces.insert_name(sync_target_guid, "Sync");
        faces.insert_bio(sync_target_guid, "Sync bio.");
        for (i, &g) in filler_guids.iter().enumerate() {
            faces.insert_name(g, &format!("Filler{i}"));
            faces.insert_bio(g, "Filler bio.");
        }
    }
    let mut families = std::collections::BTreeMap::new();
    families.insert(
        1,
        FamilyInfo {
            name: "Alpha".into(),
            assets: 0,
        },
    );
    families.insert(
        2,
        FamilyInfo {
            name: "Beta".into(),
            assets: 0,
        },
    );
    game.hud.set_families(families);

    let sign_names: Vec<String> = (1..=12).map(|n| format!("Sign{n}")).collect();
    let mut texts = Texts::signs(&[], &sign_names, &[]);
    let mut rel_table = vec!["Relationships".to_owned()];
    for i in 0..5 {
        rel_table.push(format!("T{i}"));
        rel_table.push(format!("B{i}"));
    }
    texts.set_relations(&rel_table);
    let int_titles: Vec<String> = (0..20).map(|i| format!("IT{i}")).collect();
    let int_bodies: Vec<String> = (0..20).map(|i| format!("IB{i}")).collect();
    texts.set_interests(&int_titles, &int_bodies);
    *game.hud.texts_mut() = texts;

    let card_rect = |game: &Game, slot: u16| {
        game.panel()
            .iter()
            .find(|i| i.command == Some(Command::Help(Help::Relation(slot))))
            .unwrap_or_else(|| panic!("missing slot {slot}"))
            .rect
    };
    let balloon_body = |game: &Game| {
        game.panel().iter().find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b.lines.join(" ")),
            _ => None,
        })
    };
    let has_whoosh = |sounds: &[SoundEvent]| {
        sounds
            .iter()
            .any(|s| matches!(s, SoundEvent::Play { name, .. } if name == "UI_whoosh"))
    };

    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Relationships);
    game.hud.controls.relations = Relations::Everyone;
    game.render();

    // 1. Exact `0x4e9b8b` surname-only formatting (" Beta (Sign...) -- Surname bio.") + write.
    let expected_surname_sign = i16::from(nearest_zodiac_sign(|n| {
        make_data(1, 2, 0, surname_traits)[n]
    }));
    let r0 = card_rect(&game, 0);
    assert!(game.press([r0.x + 2, r0.y + 2]).redraw);
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(surname_only_guid)
            .unwrap()
            .data[ZODIAC],
        expected_surname_sign
    );
    game.render();
    let b0 = balloon_body(&game).expect("surname-only balloon");
    assert!(
        b0.contains(&format!(
            " Beta (Sign{expected_surname_sign}) -- Surname bio."
        )),
        "0x4e9b8b leading space before surname-only must be preserved: {b0:?}"
    );

    // 2. Negative saved sign (-3) preserved and omits " (Sign)"; out-of-range (99) preserved and clamps to Sign12.
    let r1 = card_rect(&game, 1);
    assert!(game.press([r1.x + 2, r1.y + 2]).redraw);
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(neg_sign_guid)
            .unwrap()
            .data[ZODIAC],
        -3
    );
    game.render();
    let b1 = balloon_body(&game).expect("negative-sign balloon");
    assert!(b1.contains("Neg Beta -- Neg bio."), "{b1}");
    assert!(!b1.contains("(Sign"), "negative sign omits parens: {b1}");

    let r2 = card_rect(&game, 2);
    assert!(game.press([r2.x + 2, r2.y + 2]).redraw);
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(high_sign_guid)
            .unwrap()
            .data[ZODIAC],
        99
    );
    game.render();
    let b2 = balloon_body(&game).expect("out-of-range-sign balloon");
    assert!(b2.contains("High Beta (Sign12) -- High bio."), "{b2}");

    // 3. Long -> short -> long Relationships page clamp + synchronous Space (`select_next_sim`) write BEFORE render.
    let expected_sync_sign = i16::from(nearest_zodiac_sign(|n| make_data(1, 2, 0, sync_traits)[n]));
    game.hud.controls.relations_page = 2; // 3rd page of `first`'s 12 relations
    game.hud.controls.help = None;
    game.render();
    let r0_p2 = card_rect(&game, 0);
    assert!(game.press([r0_p2.x + 2, r0_p2.y + 2]).redraw);
    assert_eq!(game.hud.controls.help, Some(Help::Relation(0)));
    assert_eq!(game.hud.controls.relations_page, 2);
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(sync_target_guid)
            .unwrap()
            .data[ZODIAC],
        0
    );

    // Space (`select_next_sim`) switches to `second` (1 relation):
    // commits `relations_page == 0` and writes `sync_target` `data[70]` BEFORE rendering!
    assert!(game.select_next_sim());
    assert_eq!(game.lot.world().selected(), Some(second));
    assert_eq!(
        game.hud.controls.relations_page, 0,
        "clamped page must commit on selection switch (`0x51db4b`)"
    );
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(sync_target_guid)
            .unwrap()
            .data[ZODIAC],
        expected_sync_sign,
        "select_next_sim() must write data[70] synchronously before rendering"
    );
    game.render();

    // Switching back to `first` (12 relations) keeps `relations_page == 0` (does not jump back to 2).
    assert!(game.select_next_sim());
    assert_eq!(game.lot.world().selected(), Some(first));
    assert_eq!(game.hud.controls.relations_page, 0);
    game.render();

    // 4. Real portrait press (`Command::Select`) without hover dismissal refreshes synchronously BEFORE render!
    patch_world(&mut game, |world| {
        world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|n| n.guid == sync_target_guid)
            .unwrap()
            .data[ZODIAC] = 0;
    });
    game.hud.controls.help = None;
    game.render();
    let r0 = card_rect(&game, 0);
    assert!(game.press([r0.x + 2, r0.y + 2]).redraw);
    assert_eq!(game.hud.controls.help, Some(Help::Relation(0)));
    game.render();
    let portrait2 = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Select { sim: second }))
        .expect("second Sim portrait")
        .rect;
    assert!(game.press([portrait2.x + 2, portrait2.y + 2]).redraw);
    assert_eq!(game.lot.world().selected(), Some(second));
    assert_eq!(
        game.hud.controls.help,
        Some(Help::Relation(0)),
        "direct portrait press without hover leave keeps card balloon open (`0x51bd8f`)"
    );
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(sync_target_guid)
            .unwrap()
            .data[ZODIAC],
        expected_sync_sign,
        "direct portrait press must write data[70] synchronously before rendering"
    );
    game.render();
    // Moving pointer onto a portrait STILL dismisses the balloon independently (`0x51d2ee`).
    let _ = game.hover([portrait2.x + 2, portrait2.y + 2]);
    assert_eq!(
        game.hud.controls.help, None,
        "hovering off subpanel onto portrait still dismisses balloon independently"
    );

    // 5. `DoModal` hold (`set_shell_modal(true)`): background world selection change
    //    keeps old balloon text, leaves `data[70] == 0`, and plays no dismissal whoosh until resume.
    assert!(game.select_next_sim()); // back to `first`
    patch_world(&mut game, |world| {
        world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|n| n.guid == sync_target_guid)
            .unwrap()
            .data[ZODIAC] = 0;
    });
    game.render();
    let r0 = card_rect(&game, 0);
    assert!(game.press([r0.x + 2, r0.y + 2]).redraw);
    game.render();
    let old_text = balloon_body(&game).expect("slot 0 before modal");
    assert!(old_text.contains("Surname bio."), "{old_text}");
    game.take_sounds();

    game.set_shell_modal(true);
    game.select(second);
    game.render();
    assert_eq!(
        balloon_body(&game).as_deref(),
        Some(old_text.as_str()),
        "DoModal must hold the old balloon text across a background selection change"
    );
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(sync_target_guid)
            .unwrap()
            .data[ZODIAC],
        0,
        "DoModal must hold 0x528c9c write until resume"
    );
    assert!(!has_whoosh(&game.take_sounds()));

    // Resume from modal: writes `sync_target` and refreshes balloon to `Sync Beta`.
    game.set_shell_modal(false);
    game.render();
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(sync_target_guid)
            .unwrap()
            .data[ZODIAC],
        expected_sync_sign
    );
    assert!(
        balloon_body(&game)
            .expect("refreshed after modal")
            .contains("Sync Beta")
    );

    // Also test vanished slot (slot 2) held during `DoModal`, dismissed with whoosh on resume.
    game.select(first);
    game.hud.controls.help = None;
    game.render();
    let r2 = card_rect(&game, 2);
    assert!(game.press([r2.x + 2, r2.y + 2]).redraw);
    game.render();
    let old_slot2 = balloon_body(&game).expect("slot 2 before modal");
    game.take_sounds();

    game.set_shell_modal(true);
    game.select(second);
    game.render();
    assert_eq!(game.hud.controls.help, Some(Help::Relation(2)));
    assert_eq!(balloon_body(&game).as_deref(), Some(old_slot2.as_str()));
    assert!(!has_whoosh(&game.take_sounds()));

    game.set_shell_modal(false);
    game.render();
    assert_eq!(game.hud.controls.help, None);
    assert!(has_whoosh(&game.take_sounds()));

    // 6. Interests panel: real page arrows -> page 2, adult -> child (clamps to page 1, keeps balloon),
    //    child -> adult (stays page 1), -> pet (leaves Interests & dismisses with whoosh).
    game.select(first);
    game.hud.controls.panel = Some(UiPanel::Interests);
    game.hud.controls.interests_page = 0;
    game.render();
    let int0 = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Interest(0))))
        .expect("interest 0")
        .rect;
    assert!(game.press([int0.x + 2, int0.y + 2]).redraw);
    assert_eq!(game.hud.controls.help, Some(Help::Interest(0)));
    game.render();

    // Page forward twice via real `Command::InterestsPage` arrows (0 -> 1 -> 2).
    for want_page in [1u32, 2u32] {
        let next_arrow = game
            .panel()
            .iter()
            .find(|i| i.command == Some(Command::InterestsPage(want_page)))
            .unwrap_or_else(|| panic!("missing InterestsPage({want_page}) arrow"))
            .rect;
        assert!(game.press([next_arrow.x + 2, next_arrow.y + 2]).redraw);
        assert_eq!(game.hud.controls.interests_page, want_page);
        assert_eq!(
            game.hud.controls.help,
            Some(Help::Interest(0)),
            "Interests arrow paging must keep open balloon"
        );
        game.render();
    }

    // Switch adult (`first`, 3 pages) -> child (`second`, 2 pages): commits page 1, keeps balloon.
    assert!(game.select_next_sim());
    assert_eq!(game.lot.world().selected(), Some(second));
    assert_eq!(game.hud.controls.interests_page, 1);
    assert_eq!(game.hud.controls.help, Some(Help::Interest(0)));
    game.render();

    // Switch child -> adult: page stays 1 (does not resurrect page 2).
    assert!(game.select_next_sim());
    assert_eq!(game.lot.world().selected(), Some(first));
    assert_eq!(game.hud.controls.interests_page, 1);
    assert_eq!(game.hud.controls.help, Some(Help::Interest(0)));
    game.render();

    // Switch adult -> pet (`second` becomes dog `data[65] = 2`): leaves Interests and dismisses with whoosh.
    patch_world(&mut game, |world| {
        if let Some(p) = world
            .objects
            .get_mut(&second)
            .and_then(|o| o.person.as_mut())
        {
            p.data[65] = 2;
        }
    });
    game.take_sounds();
    game.select(second);
    game.render();
    assert_ne!(game.hud.controls.panel, Some(UiPanel::Interests));
    assert_eq!(game.hud.controls.help, None);
    assert!(has_whoosh(&game.take_sounds()));
}

#[test]
fn relationships_round2_regressions_stale_page_press_modal_resize_missing_slot_and_sign_dismiss() {
    use sims_sim::neighbors::{Neighbor, Row};
    use sims_ui::balloon::{Help, Texts};
    use sims_ui::command::{Command, Panel as UiPanel, Relations};
    use sims_ui::household::{ZODIAC, nearest_zodiac_sign};
    use sims_ui::hud::Kind;
    use sims_vm::SoundEvent;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);

    let first = game.lot.world().selected().expect("selected Sim");
    let second = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first)
        .expect("second Sim");
    let first_guid = game.lot.world().objects[&first].guid;
    let second_guid = game.lot.world().objects[&second].guid;

    let guids: Vec<u32> = (0u32..20).map(|i| 0x7F00_B000 + i).collect();

    fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let saved = game.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        f(&mut world);
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        game.lot
            .restore(Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");
    }

    patch_world(&mut game, |world| {
        if let Some(p) = world
            .objects
            .get_mut(&first)
            .and_then(|o| o.person.as_mut())
        {
            p.data[65] = 0;
            p.data[ZODIAC] = 1; // Aries
        }
        if let Some(p) = world
            .objects
            .get_mut(&second)
            .and_then(|o| o.person.as_mut())
        {
            p.data[65] = 0;
            p.data[ZODIAC] = 2; // Taurus (different sign from `first`)
        }
        let mut next_id = world
            .neighbors
            .slots
            .iter()
            .flatten()
            .map(|n| n.id)
            .max()
            .unwrap_or(0)
            + 1;
        let mut ensure = |guid: u32, data: Vec<i16>| -> i16 {
            if let Some(n) = world.neighbors.first_of(guid) {
                return n.id;
            }
            let id = next_id;
            next_id += 1;
            world.neighbors.slots.push(Some(Neighbor {
                id,
                guid,
                revision: 1,
                data,
                relationships: Vec::new(),
                friends: 0,
                stale: false,
            }));
            id
        };
        let first_nid = ensure(first_guid, vec![0i16; 88]);
        let second_nid = ensure(second_guid, vec![0i16; 88]);
        let mut nids = Vec::new();
        for (i, &g) in guids.iter().enumerate() {
            let mut d = vec![0i16; 88];
            d[32] = 1;
            d[61] = 2;
            d[ZODIAC] = 0;
            d[6] = 800 - (i as i16 * 15);
            d[2] = 300;
            d[5] = 400;
            d[7] = 500;
            d[3] = 600;
            nids.push(ensure(g, d));
        }
        if let Some(n) = world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|n| n.id == first_nid)
        {
            n.relationships.clear();
            for (i, &nid) in nids.iter().enumerate() {
                let s = 100 - (i as i32 * 4);
                n.relationships.push(Row {
                    target: i32::from(nid),
                    values: vec![s, 0, s, 0],
                });
            }
        }
        // `second` knows only `nids[0]` (1 card).
        if let Some(n) = world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|n| n.id == second_nid)
        {
            n.relationships.clear();
            n.relationships.push(Row {
                target: i32::from(nids[0]),
                values: vec![50, 0, 50, 0],
            });
        }
    });

    {
        let known = game.hud.known_mut();
        known.friendship = 50;
        for g in [first_guid, second_guid]
            .into_iter()
            .chain(guids.iter().copied())
        {
            known.characters.insert(g);
            if !known.portraits.contains(&g) {
                known.portraits.push(g);
            }
        }
        let faces = game.hud.faces_mut();
        for (i, &g) in guids.iter().enumerate() {
            faces.insert_name(g, &format!("N{i}"));
            faces.insert_bio(g, &format!("Bio {i}."));
        }
    }
    let sign_names: Vec<String> = (1..=12).map(|n| format!("Sign{n}")).collect();
    let mut texts = Texts::signs(&sign_names, &sign_names, &sign_names);
    let mut rel_table = vec!["Relationships".to_owned()];
    for i in 0..5 {
        rel_table.push(format!("T{i}"));
        rel_table.push(format!("B{i}"));
    }
    texts.set_relations(&rel_table);
    *game.hud.texts_mut() = texts;

    let balloon_body = |game: &Game| {
        game.panel().iter().find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b.lines.join(" ")),
            _ => None,
        })
    };
    let has_whoosh = |sounds: &[SoundEvent]| {
        sounds
            .iter()
            .any(|s| matches!(s, SoundEvent::Play { name, .. } if name == "UI_whoosh"))
    };

    // 1. P1: Press Next Page arrow, then click still-displayed slot 0 BEFORE redraw:
    //    must reject the stale hit and write NEITHER page 0 slot 0 (`guids[0]`) NOR
    //    page 1 slot 0 (`guids[5]`).
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Relationships);
    game.hud.controls.relations = Relations::Everyone;
    game.hud.controls.relations_page = 0;
    game.render();
    let next_arrow = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::RelationsPage(1)))
        .expect("Next Page arrow")
        .rect;
    let stale_slot0 = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Relation(0))))
        .expect("page 0 slot 0")
        .rect;
    assert!(game.press([next_arrow.x + 2, next_arrow.y + 2]).redraw);
    assert_eq!(game.hud.controls.relations_page, 1);
    // Press the still-displayed page-0 slot-0 card without redrawing first.
    let _ = game.press([stale_slot0.x + 2, stale_slot0.y + 2]);
    assert_eq!(
        game.hud.controls.help, None,
        "stale slot-0 press after page arrow before redraw must be rejected"
    );
    assert_eq!(
        game.lot.world().neighbors.first_of(guids[0]).unwrap().data[ZODIAC],
        0,
        "page 0 slot 0 must stay untouched"
    );
    assert_eq!(
        game.lot.world().neighbors.first_of(guids[5]).unwrap().data[ZODIAC],
        0,
        "page 1 slot 0 must not be written by a stale page-0 hit rect"
    );

    // 2. P2 #2: Resizing during `DoModal` (800 -> 1024 on page 1 slot 0, and 1024 -> 800 on slot 7)
    //    must keep the held balloon pinned to its original neighbor and leave `guids[10]` at 0.
    game.render(); // renders page 1 at 800 px -> slot 0 is `guids[5]` (N5)
    let r0_p1 = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Relation(0))))
        .expect("page 1 slot 0")
        .rect;
    assert!(game.press([r0_p1.x + 2, r0_p1.y + 2]).redraw);
    game.render();
    let held_n5 = balloon_body(&game).expect("N5 balloon before modal resize");
    assert!(held_n5.contains("N5 ("), "{held_n5}");
    assert_eq!(
        game.lot.world().neighbors.first_of(guids[10]).unwrap().data[ZODIAC],
        0
    );

    game.set_shell_modal(true);
    assert!(game.resize([1024, 600]));
    game.render();
    assert_eq!(
        balloon_body(&game).as_deref(),
        Some(held_n5.as_str()),
        "resizing 800->1024 during DoModal must not rebind held balloon from N5 to N10"
    );
    assert_eq!(
        game.lot.world().neighbors.first_of(guids[10]).unwrap().data[ZODIAC],
        0,
        "N10 data[70] must stay 0 while DoModal holds live updates"
    );
    game.set_shell_modal(false);
    game.render();
    // After resuming at 1024 px, slot 0 is N10 and gets its zodiac write.
    let expected_10 = {
        let d = &game.lot.world().neighbors.first_of(guids[10]).unwrap().data;
        i16::from(nearest_zodiac_sign(|n| d[n]))
    };
    assert_eq!(
        game.lot.world().neighbors.first_of(guids[10]).unwrap().data[ZODIAC],
        expected_10
    );

    // Narrow resize during `DoModal`: open slot 7 at 1024 px (N17), enter DoModal,
    // resize to 800 px (5/page) -> held balloon stays visible showing N17!
    let r7 = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Relation(7))))
        .expect("slot 7 at 1024px")
        .rect;
    assert!(game.press([r7.x + 2, r7.y + 2]).redraw);
    game.render();
    let held_n17 = balloon_body(&game).expect("N17 balloon before narrow modal resize");
    assert!(held_n17.contains("N17 ("), "{held_n17}");
    game.set_shell_modal(true);
    assert!(game.resize([800, 600]));
    game.render();
    assert_eq!(
        balloon_body(&game).as_deref(),
        Some(held_n17.as_str()),
        "narrow resize during DoModal must not hide the held slot-7 balloon"
    );
    game.set_shell_modal(false);
    game.render();
    assert_eq!(game.hud.controls.help, None);

    // 3. P2 #3: Missing Relationships slot clears immediately on synchronous selection switch
    //    so cycling A (20 cards, slot 2 open) -> B (1 card) -> A BEFORE render does NOT resurrect slot 2.
    game.hud.controls.relations_page = 0;
    game.render();
    let r2 = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Relation(2))))
        .expect("slot 2 on first")
        .rect;
    assert!(game.press([r2.x + 2, r2.y + 2]).redraw);
    assert_eq!(game.hud.controls.help, Some(Help::Relation(2)));
    game.render();
    game.take_sounds();

    assert!(game.select_next_sim()); // -> `second` (1 card, no slot 2)
    assert_eq!(
        game.hud.controls.help, None,
        "missing slot must clear synchronously during select_next_sim before render"
    );
    assert!(has_whoosh(&game.take_sounds()));
    assert!(game.select_next_sim()); // -> back to `first` BEFORE any render
    assert_eq!(
        game.hud.controls.help, None,
        "cycling back to first before render must not resurrect the dismissed balloon"
    );

    // 4. P2 #4: Direct portrait press on Personality panel with `Help::Sign(1)` open
    //    must not leave the previous Sim's zodiac balloon open on a Sim with sign 2.
    game.hud.controls.panel = Some(UiPanel::Personality);
    game.render();
    let sign_rect = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Sign(1))))
        .expect("Aries sign button on first")
        .rect;
    assert!(game.press([sign_rect.x + 2, sign_rect.y + 2]).redraw);
    assert_eq!(game.hud.controls.help, Some(Help::Sign(1)));
    game.render();
    let portrait2 = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Select { sim: second }))
        .expect("second Sim portrait")
        .rect;
    assert!(game.press([portrait2.x + 2, portrait2.y + 2]).redraw);
    assert_eq!(game.lot.world().selected(), Some(second));
    assert_eq!(
        game.hud.controls.help, None,
        "direct portrait press must clear previous Sim's Help::Sign(1)"
    );
    game.render();
    assert!(
        !game
            .panel()
            .iter()
            .any(|i| matches!(i.kind, Kind::Balloon(_)))
    );

    // 5. P2 #1: `Game::families_from_stored` preserves stored surnames and net assets.
    let mut stored = sims_sim::neighborhood_store::StoredNeighborhood {
        name: "TestNeighborhood".into(),
        families: std::collections::BTreeMap::new(),
        family_surnames: std::collections::BTreeMap::new(),
        neighbors: Vec::new(),
        inventories: Vec::new(),
        data: [0; 16],
        options: None,
        type_attributes: None,
        zoning: std::collections::BTreeMap::new(),
        lot_rows: Vec::new(),
        made_characters: Default::default(),
        deleted_characters: std::collections::BTreeSet::new(),
        deletion_epoch: 0,
        deleted_at_epoch: std::collections::BTreeMap::new(),
        instance_id: 0,
        revision: 0,
    };
    stored.families.insert(
        7,
        sims_formats::neighborhood::Family {
            version: 9,
            house: 5,
            number: 7,
            budget: 1500,
            architecture_value: 2500,
            friends: 0,
            flags: 1,
            members: Vec::new(),
            tail: Vec::new(),
        },
    );
    stored.family_surnames.insert(7, "StoredFamily".into());
    stored.family_surnames.insert(99, "Orphan".into());
    let fams = Game::families_from_stored(&stored);
    assert_eq!(fams.len(), 1);
    assert_eq!(fams[&7].name, "StoredFamily");
    assert_eq!(fams[&7].assets, 4000);
}
