//! The relationships card balloon: zodiac signs, co-op and resizes.

use super::*;

#[test]
fn relationships_card_balloon_writes_zodiac_sign_and_refreshes_on_selection_change() {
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
        .expect("second on-lot Sim");
    let first_guid = game.lot.world().objects[&first].guid;
    let second_guid = game.lot.world().objects[&second].guid;

    // Synthetic neighbor GUIDs (never EA GUIDs).
    let off_lot_guid: u32 = 0x7F00_8001;
    let pet_guid: u32 = 0x7F00_8002;
    let preset_guid: u32 = 0x7F00_8003;
    let nameless_guid: u32 = 0x7F00_8004;

    let make_data = |person_type: i16, family: i16, kind: i16, sign: i16, traits: [i16; 5]| {
        let mut d = vec![0i16; 88];
        d[32] = person_type;
        d[61] = family;
        d[65] = kind;
        d[ZODIAC] = sign;
        // ZODIAC_TRAITS = [6, 2, 5, 7, 3]
        d[6] = traits[0];
        d[2] = traits[1];
        d[5] = traits[2];
        d[7] = traits[3];
        d[3] = traits[4];
        d
    };

    // Patch world:
    // - `first` knows `second` (on-lot, data[70] == 0), `off_lot` (off-lot, data[70] == 0),
    //   `pet` (off-lot pet kind 2, data[32] == 4, data[70] == 0), `preset` (data[70] == 9),
    //   and `nameless` (data[70] == 0, empty 0x4e9af8 name).
    // - `second` knows ONLY `off_lot` (1 card, slot 0) so switching from `first` to `second`
    //   with slot 0 open refreshes to `off_lot`, and with slot 2 open dismisses cleanly.
    let saved = game.lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("world first");
    let mut world = saved.world().clone();

    let second_traits = [800, 300, 300, 500, 600]; // Aries (1)
    let off_lot_traits = [500, 400, 800, 500, 300]; // Taurus (2)
    let pet_traits = [200, 500, 300, 900, 600]; // Virgo (6)
    if let Some(p) = world
        .objects
        .get_mut(&second)
        .and_then(|o| o.person.as_mut())
    {
        p.data[32] = 1;
        p.data[61] = 1;
        p.data[65] = 0;
        p.data[ZODIAC] = 0;
        p.data[6] = second_traits[0];
        p.data[2] = second_traits[1];
        p.data[5] = second_traits[2];
        p.data[7] = second_traits[3];
        p.data[3] = second_traits[4];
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
    let ensure_neighbor = |world: &mut sims_sim::World, guid: u32, next_id: &mut i16| -> i16 {
        if let Some(n) = world.neighbors.first_of(guid) {
            return n.id;
        }
        let id = *next_id;
        *next_id += 1;
        world.neighbors.slots.push(Some(Neighbor {
            id,
            guid,
            revision: 1,
            data: make_data(1, 1, 0, 0, [500; 5]),
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }));
        id
    };
    let first_nid = ensure_neighbor(&mut world, first_guid, &mut next_id);
    let second_nid = ensure_neighbor(&mut world, second_guid, &mut next_id);
    let mut push_neighbor = |guid: u32, data: Vec<i16>| -> i16 {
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
    let off_lot_nid = push_neighbor(off_lot_guid, make_data(1, 2, 0, 0, off_lot_traits));
    let pet_nid = push_neighbor(pet_guid, make_data(4, 2, 2, 0, pet_traits));
    let preset_nid = push_neighbor(preset_guid, make_data(1, 2, 0, 9, [500; 5]));
    let nameless_nid = push_neighbor(nameless_guid, make_data(0, 0, 0, 0, [500; 5]));

    // Ensure `nameless` is listed via word 32 == 6 (LISTED_ANYWAY) while still having
    // empty `Faces::name` and empty `surname` (`data[61] == 0`), so `0x4e9af8` is empty.
    if let Some(n) = world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|n| n.id == nameless_nid)
    {
        n.data[32] = 6;
    }

    let set_rel = |world: &mut sims_sim::World, from: i16, to: i16, vals: Vec<i32>| {
        let n = world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|n| n.id == from)
            .expect("from neighbor");
        n.relationships.retain(|r| r.target != i32::from(to));
        n.relationships.push(Row {
            target: i32::from(to),
            values: vals,
        });
    };
    // `first`'s cards in sorted order:
    // slot 0: `second` (family + on-lot, daily 90, lifetime 80, pink_heart=1)
    // slot 1: `off_lot` (off-lot, daily 70, lifetime 75)
    // slot 2: `pet` (off-lot, daily 50, lifetime 30)
    // slot 3: `preset` (off-lot, daily 30, lifetime -30)
    // slot 4: `nameless` (off-lot, daily 10, lifetime -80)
    set_rel(&mut world, first_nid, second_nid, vec![90, 1, 80, 0]);
    set_rel(&mut world, second_nid, first_nid, vec![90, 1, 80, 0]);
    set_rel(&mut world, first_nid, off_lot_nid, vec![70, 0, 75, 0]);
    set_rel(&mut world, off_lot_nid, first_nid, vec![70, 0, 75, 0]);
    set_rel(&mut world, first_nid, pet_nid, vec![50, 0, 30, 0]);
    set_rel(&mut world, first_nid, preset_nid, vec![30, 0, -30, 0]);
    set_rel(&mut world, first_nid, nameless_nid, vec![10, 0, -80, 0]);
    // `second` knows ONLY `off_lot` (daily 65, lifetime 65) + `first`? Keep ONLY `off_lot`!
    if let Some(n) = world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|n| n.id == second_nid)
    {
        n.relationships.clear();
    }
    set_rel(&mut world, second_nid, off_lot_nid, vec![65, 0, 65, 0]);
    set_rel(&mut world, off_lot_nid, second_nid, vec![65, 0, 65, 0]);

    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    game.lot
        .restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");

    // Populate synthetic acquaintance table, faces, families, and STR# 132 / 140 / 142.
    {
        let known = game.hud.known_mut();
        known.friendship = 50;
        for g in [
            first_guid,
            second_guid,
            off_lot_guid,
            pet_guid,
            preset_guid,
            nameless_guid,
        ] {
            known.characters.insert(g);
            if !known.portraits.contains(&g) {
                known.portraits.push(g);
            }
        }
    }
    {
        let faces = game.hud.faces_mut();
        faces.insert_name(second_guid, "Ada");
        faces.insert_bio(second_guid, "On-lot bio.");
        faces.insert_name(off_lot_guid, "Bram");
        faces.insert_bio(off_lot_guid, "Off-lot bio.");
        faces.insert_name(pet_guid, "Milo");
        faces.insert_bio(pet_guid, "Pet bio.");
        faces.insert_name(preset_guid, "Cora");
        faces.insert_bio(preset_guid, "Preset bio.");
        faces.insert_bio(nameless_guid, "Nameless bio.");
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
    rel_table.extend([
        "TFriends".into(),
        "BFriends".into(),
        "TCrush".into(),
        "BCrush".into(),
    ]);
    texts.set_relations(&rel_table);
    let int_titles: Vec<String> = (0..20).map(|i| format!("IT{i}")).collect();
    let int_bodies: Vec<String> = (0..20).map(|i| format!("IB{i}")).collect();
    texts.set_interests(&int_titles, &int_bodies);
    *game.hud.texts_mut() = texts;

    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Relationships);
    game.hud.controls.relations = Relations::Everyone;
    game.render();

    let card_rect = |game: &Game, slot: u16| {
        game.panel()
            .iter()
            .find(|i| i.command == Some(Command::Help(Help::Relation(slot))))
            .unwrap_or_else(|| panic!("missing relation card slot {slot}"))
            .rect
    };
    let balloon_info = |game: &Game| {
        game.panel().iter().find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some((b.title.clone(), b.lines.join(" "))),
            _ => None,
        })
    };
    let has_whoosh = |sounds: &[SoundEvent]| {
        sounds
            .iter()
            .any(|s| matches!(s, SoundEvent::Play { name, .. } if name == "UI_whoosh"))
    };

    // 1. Click slot 0 (on-lot human `second`, data[70] == 0):
    //    writes `data[70]` immediately on press, plays UI_whoosh, renders crush balloon.
    assert_eq!(
        game.lot.world().objects[&second]
            .person
            .as_ref()
            .unwrap()
            .data[ZODIAC],
        0
    );
    game.take_sounds();
    let r0 = card_rect(&game, 0);
    assert!(game.press([r0.x + 2, r0.y + 2]).redraw);
    assert!(has_whoosh(&game.take_sounds()));
    let expected_second_sign = i16::from(nearest_zodiac_sign(|n| {
        make_data(1, 1, 0, 0, second_traits)[n]
    }));
    assert_eq!(
        game.lot.world().objects[&second]
            .person
            .as_ref()
            .unwrap()
            .data[ZODIAC],
        expected_second_sign,
        "0x528c9c must write on-lot person data[70] synchronously on press"
    );
    game.render();
    let (title, body) = balloon_info(&game).expect("slot 0 balloon");
    assert_eq!(title, "TCrush");
    assert!(
        body.contains(&format!(
            "Ada Alpha (Sign{expected_second_sign}) -- On-lot bio."
        )),
        "unexpected body: {body}"
    );

    // 2. Click slot 1 (off-lot human `off_lot`, data[70] == 0):
    //    replaces in place (NO UI_whoosh), writes off-lot neighbor record `data[70]` (`0x4ea693`).
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(off_lot_guid)
            .unwrap()
            .data[ZODIAC],
        0
    );
    let r1 = card_rect(&game, 1);
    assert!(game.press([r1.x + 2, r1.y + 2]).redraw);
    assert!(
        !has_whoosh(&game.take_sounds()),
        "switching between cards replaces in place without UI_whoosh (`0x50fbdf`)"
    );
    let expected_off_lot_sign = i16::from(nearest_zodiac_sign(|n| {
        make_data(1, 2, 0, 0, off_lot_traits)[n]
    }));
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(off_lot_guid)
            .unwrap()
            .data[ZODIAC],
        expected_off_lot_sign,
        "0x528c9c must write off-lot neighbor record data[70] via 0x4ea662 -> 0x4ea192"
    );
    game.render();
    let (title, body) = balloon_info(&game).expect("slot 1 balloon");
    assert_eq!(title, "TFriends");
    assert!(
        body.contains(&format!(
            "Bram Beta (Sign{expected_off_lot_sign}) -- Off-lot bio."
        )),
        "unexpected body: {body}"
    );

    // 3. Click slot 2 (pet `pet`, data[65] == 2, data[32] == 4, data[70] == 0):
    //    `0x528c6d` has no `data[65] < 2` guard -> writes `data[70]` and omits surname.
    let r2 = card_rect(&game, 2);
    assert!(game.press([r2.x + 2, r2.y + 2]).redraw);
    let expected_pet_sign = i16::from(nearest_zodiac_sign(|n| {
        make_data(4, 2, 2, 0, pet_traits)[n]
    }));
    assert_eq!(
        game.lot.world().neighbors.first_of(pet_guid).unwrap().data[ZODIAC],
        expected_pet_sign,
        "0x528c9c writes data[70] even for pets"
    );
    game.render();
    let (title, body) = balloon_info(&game).expect("slot 2 pet balloon");
    assert_eq!(title, "T4");
    assert!(
        body.contains(&format!("Milo (Sign{expected_pet_sign}) -- Pet bio.")),
        "pet with data[32] == 4 must omit surname (`0x4e9af8`), got: {body}"
    );

    // 4. Click slot 3 (`preset`, data[70] == 9): preserves existing nonzero sign.
    let r3 = card_rect(&game, 3);
    assert!(game.press([r3.x + 2, r3.y + 2]).redraw);
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(preset_guid)
            .unwrap()
            .data[ZODIAC],
        9
    );
    game.render();
    let (title, body) = balloon_info(&game).expect("slot 3 preset balloon");
    assert_eq!(title, "T3");
    assert!(body.contains("Cora Beta (Sign9) -- Preset bio."), "{body}");

    // 5. Click slot 4 (`nameless`, empty `0x4e9af8` name, data[70] == 0):
    //    skips `0x528c9c` write and omits " (Sign) -- ".
    let r4 = card_rect(&game, 4);
    assert!(game.press([r4.x + 2, r4.y + 2]).redraw);
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(nameless_guid)
            .unwrap()
            .data[ZODIAC],
        0,
        "empty 0x4e9af8 name must skip 0x528c9c zodiac write"
    );
    game.render();
    let (title, body) = balloon_info(&game).expect("slot 4 nameless balloon");
    assert_eq!(title, "T0");
    assert!(body.ends_with("Nameless bio."), "{body}");
    assert!(
        !body.contains(" -- "),
        "empty name must omit separator: {body}"
    );

    // 6. Re-clicking slot 4 toggles closed with UI_whoosh.
    game.take_sounds();
    assert!(game.press([r4.x + 2, r4.y + 2]).redraw);
    assert_eq!(game.hud.controls.help, None);
    assert!(has_whoosh(&game.take_sounds()));

    // 7. Selection change refresh (`0x51cb1e` -> `0x50fbdf`):
    //    Re-open slot 0 on `first` (which is `second`), reset `off_lot` data[70] to 0,
    //    then switch selection via `select(second)` (`Space`): slot 0 on `second` is
    //    `off_lot`, so the balloon refreshes in place AND writes `off_lot` data[70]!
    let r0 = card_rect(&game, 0);
    assert!(game.press([r0.x + 2, r0.y + 2]).redraw);
    assert_eq!(game.hud.controls.help, Some(Help::Relation(0)));
    game.render();
    // Reset `off_lot` data[70] to 0 via save/patch/restore while slot 0 is open.
    {
        let saved = game.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|n| n.guid == off_lot_guid)
            .unwrap()
            .data[ZODIAC] = 0;
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        game.lot
            .restore(Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");
    }
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(off_lot_guid)
            .unwrap()
            .data[ZODIAC],
        0
    );
    game.take_sounds();

    game.select(second);
    game.render();
    assert_eq!(
        game.hud.controls.help,
        Some(Help::Relation(0)),
        "slot 0 still exists on second Sim and refreshes in place"
    );
    assert_eq!(
        game.lot
            .world()
            .neighbors
            .first_of(off_lot_guid)
            .unwrap()
            .data[ZODIAC],
        expected_off_lot_sign,
        "selection-change refresh (`0x51cb1e` -> `0x528bdd`) must write data[70] for the new neighbor in slot"
    );
    assert!(
        !has_whoosh(&game.take_sounds()),
        "in-place refresh on selection change does not play UI_whoosh"
    );
    let (_, refreshed_body) = balloon_info(&game).expect("refreshed slot 0 balloon");
    assert!(
        refreshed_body.contains("Bram Beta"),
        "slot 0 balloon must refresh to second Sim's neighbor: {refreshed_body}"
    );

    // 8. Selection change where open card slot disappears dismisses with UI_whoosh:
    //    Switch back to `first`, open slot 2 (`pet`), then switch to `second` (1 card).
    game.select(first);
    game.render();
    let r2 = card_rect(&game, 2);
    assert!(game.press([r2.x + 2, r2.y + 2]).redraw);
    assert_eq!(game.hud.controls.help, Some(Help::Relation(2)));
    game.render();
    game.take_sounds();

    game.select(second);
    game.render();
    assert_eq!(
        game.hud.controls.help, None,
        "vanished card slot on selection switch must dismiss balloon"
    );
    assert!(has_whoosh(&game.take_sounds()));

    // 9. Interests balloon opens, stays open across human selection change (`0x51cb76`),
    //    and stays open across page switch (`0x51c2b0..0x51c2f5`).
    game.hud.controls.panel = Some(UiPanel::Interests);
    game.render();
    let int_rect = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Interest(0))))
        .expect("interest 0")
        .rect;
    game.take_sounds();
    assert!(game.press([int_rect.x + 2, int_rect.y + 2]).redraw);
    assert_eq!(game.hud.controls.help, Some(Help::Interest(0)));
    assert!(has_whoosh(&game.take_sounds()));
    game.render();
    assert_eq!(balloon_info(&game), Some(("IT1".into(), "IB1".into())));
    game.select(first);
    game.render();
    assert_eq!(
        game.hud.controls.help,
        Some(Help::Interest(0)),
        "Interests balloon stays open across human selection change (`0x51cb76`)"
    );
}

#[test]
fn relationships_card_balloon_skips_zodiac_write_in_coop_while_displaying_sign() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, SessionConfig, Transport};
    use sims_sim::neighbors::{Neighbor, Row};
    use sims_ui::balloon::{Help, Texts};
    use sims_ui::command::{Command, Panel as UiPanel, Relations};
    use sims_ui::household::{ZODIAC, nearest_zodiac_sign};
    use sims_ui::hud::Kind;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
    host.resize([800, 600]);
    peer.resize([800, 600]);
    assert_eq!(host.run(1), 1);
    assert_eq!(peer.run(1), 1);

    let first = host.lot.world().selected().expect("selected Sim");
    let second = host
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first)
        .expect("second Sim");
    let first_guid = host.lot.world().objects[&first].guid;
    let second_guid = host.lot.world().objects[&second].guid;
    let second_traits = [800, 300, 300, 500, 600];

    let patch_world = |game: &mut Game| {
        let saved = game.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        if let Some(p) = world
            .objects
            .get_mut(&second)
            .and_then(|o| o.person.as_mut())
        {
            p.data[32] = 1;
            p.data[61] = 1;
            p.data[65] = 0;
            p.data[ZODIAC] = 0;
            p.data[6] = second_traits[0];
            p.data[2] = second_traits[1];
            p.data[5] = second_traits[2];
            p.data[7] = second_traits[3];
            p.data[3] = second_traits[4];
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
        let mut ensure = |guid: u32| -> i16 {
            if let Some(n) = world.neighbors.first_of(guid) {
                return n.id;
            }
            let id = next_id;
            next_id += 1;
            world.neighbors.slots.push(Some(Neighbor {
                id,
                guid,
                revision: 1,
                data: vec![0i16; 88],
                relationships: Vec::new(),
                friends: 0,
                stale: false,
            }));
            id
        };
        let first_nid = ensure(first_guid);
        let second_nid = ensure(second_guid);
        if let Some(n) = world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|n| n.id == first_nid)
        {
            n.relationships
                .retain(|r| r.target != i32::from(second_nid));
            n.relationships.push(Row {
                target: i32::from(second_nid),
                values: vec![60, 0, 60, 0],
            });
        }
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        game.lot
            .restore(Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");
    };
    patch_world(&mut host);
    patch_world(&mut peer);

    // Prepare host UI tables.
    {
        let known = host.hud.known_mut();
        known.friendship = 50;
        for g in [first_guid, second_guid] {
            known.characters.insert(g);
            if !known.portraits.contains(&g) {
                known.portraits.push(g);
            }
        }
        let faces = host.hud.faces_mut();
        faces.insert_name(second_guid, "Ada");
        faces.insert_bio(second_guid, "Co-op bio.");
    }
    let sign_names: Vec<String> = (1..=12).map(|n| format!("Sign{n}")).collect();
    let mut texts = Texts::signs(&[], &sign_names, &[]);
    let mut rel_table = vec!["Relationships".to_owned()];
    for i in 0..5 {
        rel_table.push(format!("T{i}"));
        rel_table.push(format!("B{i}"));
    }
    texts.set_relations(&rel_table);
    *host.hud.texts_mut() = texts;

    let mesh = MemoryMesh::new(29);
    let host_tx = mesh.add_node("mem://host-rel");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer-rel");
    let manifest = ManifestDigest([0x3C; 32]);
    host.coop_start_host_with_transport(
        CoopTransport::memory(host_tx),
        manifest,
        CoopStartOptions {
            player_name: "Host".into(),
            session_config: SessionConfig {
                fingerprint_interval: 1,
                ..SessionConfig::default()
            },
            ..CoopStartOptions::default()
        },
    )
    .expect("host start");
    peer.coop_start_join_with_transport(
        CoopTransport::memory(peer_tx),
        host_addr,
        manifest,
        "Peer",
    )
    .expect("peer join");
    for _ in 0..40 {
        let _ = mesh.step_n(4);
        let _ = host.advance(10_000);
        let _ = mesh.step_n(4);
        let _ = peer.advance(10_000);
        if host.coop_active() && peer.coop_active() {
            break;
        }
    }
    assert!(host.coop_active() && peer.coop_active());

    host.hud.controls.expanded = true;
    host.hud.controls.panel = Some(UiPanel::Relationships);
    host.hud.controls.relations = Relations::Everyone;
    host.render();

    let r0 = host
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Relation(0))))
        .expect("slot 0 card")
        .rect;
    assert!(host.press([r0.x + 2, r0.y + 2]).redraw);
    host.render();

    assert_eq!(
        host.lot.world().objects[&second]
            .person
            .as_ref()
            .unwrap()
            .data[ZODIAC],
        0,
        "co-op must never mutate data[70] on Relationships card balloon open"
    );
    assert_eq!(
        peer.lot.world().objects[&second]
            .person
            .as_ref()
            .unwrap()
            .data[ZODIAC],
        0
    );
    let expected_sign = nearest_zodiac_sign(|n| match n {
        6 => second_traits[0],
        2 => second_traits[1],
        5 => second_traits[2],
        7 => second_traits[3],
        3 => second_traits[4],
        _ => 0,
    });
    let body = host
        .panel()
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b.lines.join(" ")),
            _ => None,
        })
        .expect("rendered balloon in co-op");
    assert!(
        body.contains(&format!("Ada (Sign{expected_sign}) -- Co-op bio.")),
        "balloon still displays the computed zodiac sign in co-op: {body}"
    );
}

#[test]
fn relationships_resize_before_redraw_writes_exact_hit_card_and_never_stale_slot() {
    use sims_sim::neighbors::{Neighbor, Row};
    use sims_ui::balloon::{Help, Texts};
    use sims_ui::command::{Command, Panel as UiPanel, Relations};
    use sims_ui::household::{ZODIAC, nearest_zodiac_sign};
    use sims_ui::hud::Kind;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);

    let first = game.lot.world().selected().expect("selected Sim");
    let first_guid = game.lot.world().objects[&first].guid;

    let saved = game.lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("world first");
    let mut world = saved.world().clone();

    let mut next_id = world
        .neighbors
        .slots
        .iter()
        .flatten()
        .map(|n| n.id)
        .max()
        .unwrap_or(0)
        + 1;
    let first_nid = if let Some(n) = world.neighbors.first_of(first_guid) {
        n.id
    } else {
        let id = next_id;
        next_id += 1;
        world.neighbors.slots.push(Some(Neighbor {
            id,
            guid: first_guid,
            revision: 1,
            data: vec![0i16; 88],
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }));
        id
    };

    // 20 synthetic off-lot neighbors with strictly descending daily scores and
    // zero zodiac signs (`data[70] == 0`):
    // - index 5 (`0x7F00_9005`): 6th neighbor = page 1 slot 0 at 800 px (5/page)
    // - index 10 (`0x7F00_900A`): 11th neighbor = page 1 slot 0 at 1024 px (10/page)
    // - index 11 (`0x7F00_900B`): 12th neighbor = page 1 slot 1 at 1024 px
    let guids: Vec<u32> = (0u32..20).map(|i| 0x7F00_9000 + i).collect();
    let mut nids = Vec::new();
    for (i, &guid) in guids.iter().enumerate() {
        let id = next_id;
        next_id += 1;
        let mut data = vec![0i16; 88];
        data[32] = 1;
        data[61] = 2;
        data[ZODIAC] = 0;
        data[6] = 800 - (i as i16 * 20);
        data[2] = 300;
        data[5] = 400;
        data[7] = 500;
        data[3] = 600;
        world.neighbors.slots.push(Some(Neighbor {
            id,
            guid,
            revision: 1,
            data,
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }));
        nids.push(id);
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
            let score = 100 - (i as i32 * 4);
            n.relationships.push(Row {
                target: i32::from(nid),
                values: vec![score, 0, score, 0],
            });
        }
    }

    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    game.lot
        .restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");

    {
        let known = game.hud.known_mut();
        known.friendship = 50;
        known.characters.insert(first_guid);
        if !known.portraits.contains(&first_guid) {
            known.portraits.push(first_guid);
        }
        for &g in &guids {
            known.characters.insert(g);
            if !known.portraits.contains(&g) {
                known.portraits.push(g);
            }
        }
        let faces = game.hud.faces_mut();
        for (i, &g) in guids.iter().enumerate() {
            faces.insert_name(g, &format!("Neighbor{i}"));
            faces.insert_bio(g, &format!("Bio {i}."));
        }
    }
    let sign_names: Vec<String> = (1..=12).map(|n| format!("Sign{n}")).collect();
    let mut texts = Texts::signs(&[], &sign_names, &[]);
    let mut rel_table = vec!["Relationships".to_owned()];
    for i in 0..5 {
        rel_table.push(format!("T{i}"));
        rel_table.push(format!("B{i}"));
    }
    texts.set_relations(&rel_table);
    *game.hud.texts_mut() = texts;

    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Relationships);
    game.hud.controls.relations = Relations::Everyone;
    game.hud.controls.relations_page = 1;
    game.render();

    // At 800x600 page 1 (5/page), slot 0 is Neighbor5 (`guids[5]`).
    let slot0_800 = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Relation(0))))
        .expect("slot 0 at 800px");
    assert!(matches!(
        &slot0_800.kind,
        Kind::Relation { relation, .. } if relation.guid == guids[5]
    ));
    let slot0_rect = slot0_800.rect;
    assert_eq!(
        game.lot.world().neighbors.first_of(guids[5]).unwrap().data[ZODIAC],
        0
    );
    assert_eq!(
        game.lot.world().neighbors.first_of(guids[10]).unwrap().data[ZODIAC],
        0
    );

    // Resize to 1024x600 WITHOUT calling `render()`: Live resize rebuilds the
    // hit layout to 10/page so slot 0 is now Neighbor10 (`guids[10]`).
    assert!(game.resize([1024, 600]));
    let slot0_1024 = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Relation(0))))
        .expect("rebuilt slot 0 at 1024px");
    assert!(matches!(
        &slot0_1024.kind,
        Kind::Relation { relation, .. } if relation.guid == guids[10]
    ));

    // Pressing between resize and redraw hits the rebuilt 1024 px card (Neighbor10):
    // ONLY Neighbor10's `data[70]` changes; Neighbor5 stays 0; next render matches.
    assert!(game.press([slot0_rect.x + 2, slot0_rect.y + 2]).redraw);
    let expected_10 = {
        let d = &game.lot.world().neighbors.first_of(guids[10]).unwrap().data;
        i16::from(nearest_zodiac_sign(|n| d[n]))
    };
    assert_eq!(
        game.lot.world().neighbors.first_of(guids[10]).unwrap().data[ZODIAC],
        expected_10,
        "press after resize must write the exact rebuilt card's neighbor"
    );
    assert_eq!(
        game.lot.world().neighbors.first_of(guids[5]).unwrap().data[ZODIAC],
        0,
        "stale 800 px slot-0 neighbor must stay untouched"
    );
    game.render();
    let body = game
        .panel()
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Balloon(b) => Some(b.lines.join(" ")),
            _ => None,
        })
        .expect("rendered balloon");
    assert!(
        body.contains("Neighbor10 ("),
        "rendered balloon must match written neighbor: {body}"
    );

    // A height-changing resize (1024x600 -> 1024x768) without redraw moves the
    // strip down; pressing the old 1024x600 slot-1 rect misses and writes nobody.
    let slot1_600 = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::Relation(1))))
        .expect("slot 1 at 1024x600")
        .rect;
    assert_eq!(
        game.lot.world().neighbors.first_of(guids[11]).unwrap().data[ZODIAC],
        0
    );
    assert!(game.resize([1024, 768]));
    let _ = game.press([slot1_600.x + 2, slot1_600.y + 2]);
    assert_eq!(
        game.lot.world().neighbors.first_of(guids[11]).unwrap().data[ZODIAC],
        0,
        "pressing stale pre-resize strip coordinates must not write Neighbor11"
    );
}
