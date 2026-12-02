//! Pie menus closed by deletions, terrain undo, trips that only saved, catalog strings and previews.

use super::*;

#[test]
fn pointed_sim_follows_the_pointer_and_stays_lit_for_its_open_menu() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let person = game.lot.world().selected().expect("selected starter Sim");
    let target = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != person)
        .expect("other starter Sim");
    let point = [400, 200];
    let entries = vec![menu::Entry {
        menu: 0,
        label: "Talk".into(),
        action: None,
    }];
    game.pointer = Some(point);
    game.listed = Some((
        person,
        target,
        Ok(Listing {
            entries: entries.clone(),
            sounds: Vec::new(),
            unchecked: None,
            target: None,
        }),
    ));
    assert_eq!(game.pointed_person(), Some(target));

    game.hud.menu = Some(Menu::new(
        person,
        target,
        entries,
        point,
        &game.hud.art,
        game.view.size,
    ));
    game.leave();
    assert_eq!(game.pointed_person(), Some(target));
    assert!(game.close_menu());
    assert_eq!(game.pointed_person(), None);
}

/// Signal 0x87 at the interface (0x4f665a → 0x48e19f): the deletion of an
/// object or person that an entry of the picker's listing names, as its
/// caller or target (+4, +8), closes the pie menu, forgets the entry
/// reached and the listing, and makes the object under the pointer none
/// (0x48c834 with 0), so the next frame lists anew. A deletion that no
/// entry names, or a listing with no entries, leaves them.
#[test]
fn a_deletion_that_the_pie_menu_names_closes_it() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let person = game.lot.world().selected().expect("selected starter Sim");
    let target = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != person)
        .expect("other starter Sim");
    let unrelated = u16::MAX;
    let fallback = vec![menu::Entry {
        menu: 0,
        label: "Talk".into(),
        action: None,
    }];
    let removed = |object| vec![UiEffectEvent::Removed { object }];

    // The open menu: its fallback entry is its person's on its object.
    for gone in [target, person] {
        game.hud.menu = Some(Menu::new(
            person,
            target,
            fallback.clone(),
            [400, 200],
            &game.hud.art,
            game.view.size,
        ));
        game.highlighted = Some(0);
        game.reached = Some(target);
        game.keep_ui_effects(removed(unrelated));
        assert!(game.hud.menu.is_some());
        assert_eq!((game.highlighted, game.reached), (Some(0), Some(target)));
        game.keep_ui_effects(removed(gone));
        assert!(game.hud.menu.is_none(), "{gone}");
        assert_eq!((game.highlighted, game.reached), (None, None));
    }
    assert!(game.take_ui_effects().is_empty());

    // The listing, before a press opens it: an entry's action names its
    // caller and target, whatever the object listed.
    let third = 0x7ffe;
    let action = sims_formats::saved_objects::Interaction {
        join: 0,
        uid: 0,
        caller: person as i16,
        target: third as i16,
        icon: 0,
        table_index: 0,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    };
    let listing = |entries: Vec<menu::Entry>, fallback_target: Option<u16>| {
        Some((
            person,
            target,
            Ok(Listing {
                entries,
                sounds: Vec::new(),
                unchecked: None,
                target: fallback_target,
            }),
        ))
    };
    let named = vec![menu::Entry {
        menu: 0,
        label: "Talk".into(),
        action: Some(action),
    }];
    game.listed = listing(named.clone(), None);
    game.reached = Some(target);
    game.keep_ui_effects(removed(target));
    assert!(
        game.listed.is_some(),
        "no entry's action names the object listed"
    );
    game.keep_ui_effects(removed(third));
    assert!(game.listed.is_none());
    assert_eq!(game.reached, None);

    // The fallback's entries go to the object its orders are queued on
    // (`menu::target`), which need not be the one listed: the listing, and
    // the menu it opens, name that one.
    game.listed = listing(fallback.clone(), Some(third));
    game.reached = Some(target);
    game.keep_ui_effects(removed(target));
    assert!(game.listed.is_some());
    game.keep_ui_effects(removed(third));
    assert!(game.listed.is_none());
    let mut menu = Menu::new(
        person,
        target,
        fallback.clone(),
        [400, 200],
        &game.hud.art,
        game.view.size,
    );
    menu.target = third;
    game.hud.menu = Some(menu);
    game.keep_ui_effects(removed(target));
    assert!(game.hud.menu.is_some());
    game.keep_ui_effects(removed(third));
    assert!(game.hud.menu.is_none());

    // A listing with nothing to offer names nothing (0x48e1b8).
    game.listed = listing(Vec::new(), None);
    game.reached = Some(target);
    game.keep_ui_effects(removed(target));
    assert!(game.listed.is_some());
    assert_eq!(game.reached, Some(target));
}

/// A deletion outside a lot update (an edit's: here a Buy Mode preview
/// let go) is a 0x87 too: the lot keeps it (`Lot::take_removed`) and the
/// next frame hands it to the interface, which closes a pie menu that
/// names the object. A co-op batch's command deletions go the same way
/// (`integration::coop` in sims-vm).
#[test]
fn a_deletion_by_an_edit_closes_the_pie_menu_that_names_it() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let person = game.lot.world().selected().expect("selected starter Sim");
    game.set_mode(Mode::Buy);
    let funds = sims_vm::available_funds(game.lot.world());
    let guid = {
        let catalog = game.hud.ensure_buy_catalog(&game.assets);
        game.lot
            .world()
            .objects
            .values()
            .find(|o| {
                o.person.is_none()
                    && o.multipart.is_none()
                    && catalog
                        .get(o.guid)
                        .is_some_and(|item| item.price <= 0 || item.price <= funds)
            })
            .map(|o| o.guid)
            .expect("an affordable single-tile catalog object on the open-pack lot")
    };
    let cursor = game
        .lot
        .buy_start(guid, 1, 0)
        .expect("buy start")
        .expect("a preview");
    assert!(game.lot.take_removed().is_empty());
    game.hud.menu = Some(Menu::new(
        person,
        cursor.held,
        vec![menu::Entry {
            menu: 0,
            label: "Talk".into(),
            action: None,
        }],
        [400, 200],
        &game.hud.art,
        game.view.size,
    ));
    game.render();
    assert!(game.hud.menu.is_some());
    game.lot.buy_cancel(&cursor).expect("buy cancel");
    assert!(!game.lot.world().objects.contains_key(&cursor.held));
    game.render();
    assert!(game.hud.menu.is_none());
    assert!(game.lot.take_removed().is_empty(), "the frame took them");
}

#[test]
fn terrain_commit_undo_and_redo_rebuild_cutaway_masks_at_the_current_zoom() {
    use sims_render::Zoom;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.set_mode(Mode::Build);
    game.select_build_tool(BuildTool::Terrain);
    let world = game.lot.world();
    let prices = sims_vm::ToolPrices::default();
    let tiles = 3..i32::from(world.size) - 3;
    let tile = tiles
        .clone()
        .flat_map(|x| tiles.clone().map(move |y| [x, y]))
        .find(|&tile| {
            let plan = sims_vm::plan_terrain_edit(world, tile, tile, TerrainMode::Raise, &prices);
            plan.valid && plan.affordable
        })
        .expect("an editable terrain vertex");
    let fine = tile.map(|n| n * 16 + 1);
    let at = lot_point(&game.view.camera, &game.lot_shape, [fine[0], fine[1], 1]);
    game.view.camera.origin[0] += 400 - at[0] - pick::ORIGIN_COLUMN;
    game.view.camera.origin[1] += 200 - at[1];
    let point = [400, 200];
    game.press_build(point);
    game.view.camera.focus.masks_built_at = Some(Zoom::Far);
    game.release_build(point);
    assert_eq!(game.view.camera.focus.masks_built_at, None);

    game.view.camera.focus.masks_built_at = Some(Zoom::Far);
    assert!(game.undo_buy());
    assert_eq!(game.view.camera.focus.masks_built_at, None);

    game.view.camera.focus.masks_built_at = Some(Zoom::Far);
    assert!(game.redo_buy());
    assert_eq!(game.view.camera.focus.masks_built_at, None);
}

#[test]
fn a_trip_that_only_saved_more_is_the_same_trip() {
    let trip = sims_sim::TripRequest {
        house: 21,
        leader_guid: 0x1234,
        family: 0,
        caller: 7,
        saved: vec![1],
    };
    let mut merged = trip.clone();
    merged.saved.push(2);
    assert!(same_trip(&trip, &merged));
    for other in [
        sims_sim::TripRequest {
            house: 22,
            ..trip.clone()
        },
        sims_sim::TripRequest {
            leader_guid: 0x4321,
            ..trip.clone()
        },
        sims_sim::TripRequest {
            family: 3,
            ..trip.clone()
        },
        sims_sim::TripRequest {
            caller: 8,
            ..trip.clone()
        },
    ] {
        assert!(!same_trip(&trip, &other), "{other:?}");
    }
}

fn ctss(entries: &[(u8, &str)]) -> sims_formats::strings::StringTable {
    sims_formats::strings::StringTable {
        format: sims_formats::strings::Format::Commented,
        entries: entries
            .iter()
            .map(|&(language, text)| sims_formats::strings::TextEntry {
                language,
                text: text.to_owned(),
                comment: String::new(),
                raw_text: text.as_bytes().to_vec(),
                raw_comment: Vec::new(),
            })
            .collect(),
    }
}

/// `0x457d3b` / `0x4061e3`: the catalog name the Phonebook checks
/// (`0x523064`) is never empty, and its language retry stops at the
/// first language that has the slot.
#[test]
fn catalog_names_fall_back_as_native_does() {
    // `CATS`: the name is the second string.
    assert_eq!(
        definition_catalog_name(Some(b"desc\0Bella\0"), None, true, "Label"),
        "Bella"
    );
    // US English first.
    let table = ctss(&[(1, "Mortimer"), (2, "Morty")]);
    assert_eq!(
        definition_catalog_name(None, Some(&table), true, "Label"),
        "Mortimer"
    );
    // No text and no label: `*` alone (`0x457db4`), so not skipped.
    assert_eq!(definition_catalog_name(None, None, true, ""), "*");
    assert_eq!(
        definition_catalog_name(None, None, false, "Chair"),
        "*Chair"
    );
    // A person whose US English slot is empty retries; the first
    // language with the slot wins even when its text is empty
    // (`0x47145f`), so language 3's name is never reached.
    let table = ctss(&[(1, ""), (3, "Kaylynn")]);
    assert_eq!(
        definition_catalog_name(None, Some(&table), true, "Label"),
        "*Label",
        "US English has the slot, empty, so the probe stops there"
    );
    let table = ctss(&[(2, ""), (3, "Kaylynn")]);
    assert_eq!(
        definition_catalog_name(None, Some(&table), true, "Label"),
        "*Label",
        "language 2 has the slot, empty, so the probe stops there"
    );
    let table = ctss(&[(5, "Erin"), (3, "Kaylynn")]);
    assert_eq!(
        definition_catalog_name(None, Some(&table), true, "Label"),
        "Kaylynn",
        "the probe goes by language number, not file order"
    );
    // Only a person retries.
    assert_eq!(
        definition_catalog_name(None, Some(&table), false, "Label"),
        "*Label"
    );
    // A language's slot 1 is the first entry of its last run.
    let table = ctss(&[(1, "Old"), (2, "x"), (1, "New")]);
    assert_eq!(
        definition_catalog_name(None, Some(&table), false, "Label"),
        "New"
    );
    // The probe reaches code 20 (Korean, index 19).
    let table = ctss(&[(20, "Korean")]);
    assert_eq!(
        definition_catalog_name(None, Some(&table), true, "Label"),
        "Korean"
    );
}

#[test]
fn catalog_strings_read_a_ctss_in_its_flags_byte_order() {
    use sims_formats::iff::{ChunkData, Iff, write};
    // A version -1 table of two strings, written big-endian (flag 0x10
    // clear) and little-endian (flag 0x10 set).
    let file = |flags: u16, data: Vec<u8>| {
        Iff::parse(
            write(&[ChunkData {
                tag: *b"CTSS",
                id: 2000,
                flags,
                label: String::new(),
                data,
            }])
            .unwrap(),
        )
        .unwrap()
    };
    let mut big = vec![0xff, 0xff, 0x00, 0x02];
    big.extend(b"Bella\0Goth\0");
    let mut little = vec![0xff, 0xff, 0x02, 0x00];
    little.extend(b"Bella\0Goth\0");
    for (flags, data) in [(0, big), (0x10, little)] {
        let iff = file(flags, data);
        let (cats, ctss) = catalog_strings(&iff, 2000);
        assert!(cats.is_none());
        assert_eq!(
            definition_catalog_name(cats, ctss.as_ref(), true, "Label"),
            "Bella",
            "flags {flags:#x}"
        );
    }
    // A table of length-prefixed strings (a count, not a version)
    // reads 0xa1 as `o` and 0xd5 as `'` (`0x470f45`).
    let iff = file(0x10, b"\x02\x00\x04R\xa1sa\x03O\xd5s".to_vec());
    let (_, ctss) = catalog_strings(&iff, 2000);
    let ctss = ctss.expect("length-prefixed CTSS");
    assert_eq!(ctss.entries[0].text, "Rosa");
    assert_eq!(ctss.entries[1].text, "O's");
    assert_eq!(
        definition_catalog_name(None, Some(&ctss), true, "Label"),
        "Rosa"
    );
    // Only that layout: a NUL-terminated table keeps the byte.
    let iff = file(0x10, b"\xff\xff\x01\x00R\xa1sa\x00".to_vec());
    let (_, ctss) = catalog_strings(&iff, 2000);
    assert_eq!(ctss.expect("terminated CTSS").entries[0].text, "R¡sa");
}

#[test]
fn a_preview_never_stands_in_for_the_vm_request() {
    let request = SpecialPanelRequest::CallNeighbor { caller_neighbor: 7 };
    let shown = ShownSpecialPanel {
        tick: 0,
        request: request.clone(),
    };
    let mut panel = ActiveSpecialPanel {
        tick: 0,
        request,
        coop_dialog_id: None,
        responses: BTreeMap::new(),
        preview_targets: BTreeMap::new(),
        preview: true,
    };
    assert!(
        !panel.shows(&shown, None),
        "a tick-0 preview of the same request is replaced by the real one"
    );
    panel.preview = false;
    assert!(panel.shows(&shown, None), "the real panel stays as it is");
}
