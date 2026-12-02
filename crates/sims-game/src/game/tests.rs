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
use sims_vm::{Fault, Location, Trap};

fn fault(object: u16) -> Fault {
    Fault {
        object,
        at: Some(Location {
            tree: 0x1002,
            node: 7,
        }),
        trap: Trap::unimplemented(0x2a),
    }
}

#[test]
fn a_centred_person_is_raised_by_half_its_zooms_height() {
    // trunc(2 sqrt 6 * 2.0 * 2^(zoom + 1)) / 2 for far, medium, near.
    assert_eq!([1, 2, 3].map(super::person_rise), [19, 39, 78]);
}

#[test]
fn scroll_limits_match_0x4a9fa9_across_rotations_view_widths_and_terrain() {
    use sims_render::camera::{Walls, Zoom};
    let mut world = sims_sim::World::empty();
    world.size = 52;
    let full = sims_render::lot::FULL * sims_render::lot::FULL;
    for (id, stride) in [(0, 4), (1, 1), (2, 8), (101, 1), (102, 8)] {
        world.arrays.insert(
            id,
            sims_formats::lot::Array {
                width: sims_render::lot::FULL,
                height: sims_render::lot::FULL,
                stride,
                encoding: 0,
                data: vec![0; full * stride],
            },
        );
    }
    let flat = sims_render::Lot::from_world(&world).unwrap();
    let cam = |zoom: Zoom, rotation: u8| Camera {
        zoom,
        rotation,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: sims_render::Focus::default(),
    };

    // 52x52 flat lot at far zoom, 800x500 house view:
    // span_x = 50 * 32 = 1600, min_x = (-800 - 16) + 800 = -16,
    // max_x = 800 + 32 = 832;
    // max_y = 0 + 58 * 2 = 116;
    // min_y = (500 - 32) - 50 * 16 - 8 = -340.
    assert_eq!(
        scroll_limits(&flat, &cam(Zoom::Far, 0), [800, 500]),
        ([-16, 832], [-340, 116])
    );
    // Rotation 1 on a 52x52 lot shifts min_rx = 12, min_ry = 0:
    // shift_x = 12 * 16 = 192, shift_y = 12 * 8 = 96.
    assert_eq!(
        scroll_limits(&flat, &cam(Zoom::Far, 1), [800, 500]),
        ([-16 - 192, 832 - 192], [-340 - 96, 116 - 96])
    );
    // Rotation 2 shifts min_rx = 12, min_ry = 12:
    // shift_x = 0, shift_y = 24 * 8 = 192.
    assert_eq!(
        scroll_limits(&flat, &cam(Zoom::Far, 2), [800, 500]),
        ([-16, 832], [-340 - 192, 116 - 192])
    );
    // Viewport wider than span_x (1600) centres x at view_w / 2.
    let ([min_x, max_x], _) = scroll_limits(&flat, &cam(Zoom::Far, 0), [2000, 500]);
    assert_eq!((min_x, max_x), (1000, 1000));

    // Raising the top corner tile (1, 1) to height 10 raises max_y by
    // max(0, (10 << 2) - 8 * 1) = 32 -> 116 + 32 = 148.
    let cell = |x: usize, y: usize| (x * sims_render::lot::FULL + y) * 4;
    world.arrays.get_mut(&0).unwrap().data[cell(1, 1)..cell(1, 1) + 4]
        .copy_from_slice(&[10, 10, 10, 10]);
    let raised = sims_render::Lot::from_world(&world).unwrap();
    let (_, [min_y, max_y]) = scroll_limits(&raised, &cam(Zoom::Far, 0), [800, 500]);
    assert_eq!((min_y, max_y), (-340, 148));
}

#[test]
fn centre_position_averages_linked_multipart_tiles() {
    let mut world = sims_sim::World::empty();
    let make = |id: u16, position: [i32; 3], parent: Option<i16>| sims_sim::Object {
        id,
        guid: 0,
        footprint: [0; 4],
        position,
        unknown_short: 0,
        attributes: Vec::new(),
        temps: Default::default(),
        data: Vec::new(),
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: 0,
        relationships: Vec::new(),
        slots: Vec::new(),
        dynamic_sprites: Vec::new(),
        multipart: parent.map(|p| {
            Box::new(sims_formats::saved_objects::Multipart {
                offset: [0; 3],
                group: [0; 3],
                parent: p,
            })
        }),
        portal: None,
        person: None,
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    };
    world.objects.insert(1, make(1, [100, 200, 1], None));
    world.objects.insert(10, make(10, [384, 416, 1], Some(0)));
    world.objects.insert(11, make(11, [400, 416, 1], Some(10)));
    world.objects.insert(12, make(12, [416, 449, 2], Some(10)));
    world.next_parts.insert(10, 11);
    world.next_parts.insert(11, 12);
    assert_eq!(centre_position(&world, 1), Some([100, 200, 1]));
    // (384+400+416)/3 = 400, (416+416+449)/3 = 1281/3 = 427; level comes
    // from the queried object (0x434ced reads param_1 + 0x110).
    assert_eq!(centre_position(&world, 10), Some([400, 427, 1]));
    assert_eq!(centre_position(&world, 11), Some([400, 427, 1]));
    assert_eq!(centre_position(&world, 12), Some([400, 427, 2]));
}
#[test]
fn an_error_says_what_failed_and_what_was_done() {
    let mut error = ScriptError {
        tick: 900,
        object: 12,
        fault: fault(12),
        in_thread: true,
        then: None,
        recovery: Recovery::Reset,
    };
    let line = describe(&error);
    assert!(line.starts_with("tick 900, object 12: object 12, tree 0x1002 node 7"));
    assert!(line.ends_with("; it was reset"), "{line}");
    // A caught thread fault, then one in the rest of the tick.
    error.then = Some(fault(13));
    error.recovery = Recovery::Restarted(fault(12));
    let line = describe(&error);
    assert!(
        line.starts_with("tick 900, object 12: object 12,"),
        "{line}"
    );
    assert!(line.contains("; then, outside its thread, object 13"));
    assert!(line.ends_with("its thread restarted at Main"), "{line}");
    error.then = None;
    error.in_thread = false;
    error.recovery = Recovery::Parked(None);
    let line = describe(&error);
    assert!(line.starts_with("tick 900, object 12 outside its thread:"));
    assert!(line.ends_with("it failed again after a reset, so it stops"));
    error.recovery = Recovery::Parked(Some(fault(12)));
    let line = describe(&error);
    assert!(
        line.contains("restarting its thread failed (object 12,"),
        "{line}"
    );
    assert!(line.ends_with("so it stops"));
}

#[test]
fn an_updates_errors_are_logged_in_the_order_they_happened() {
    let error = ScriptError {
        tick: 1,
        object: 12,
        fault: fault(12),
        in_thread: true,
        then: None,
        recovery: Recovery::Reset,
    };
    let frames = |skipped: &[(u32, &str)]| -> Vec<SkippedFrame> {
        skipped
            .iter()
            .map(|&(after, error)| SkippedFrame {
                after,
                error: error.to_string(),
            })
            .collect()
    };
    let starts = |lines: Vec<String>| -> Vec<String> {
        lines.into_iter().map(|l| l[..13].to_string()).collect()
    };
    let errors = std::slice::from_ref(&error);
    // The first step: the frame before the tick, the tick, the frame
    // after it.
    let first = in_order(1, errors, &frames(&[(1, "a"), (0, "b")]));
    assert_eq!(
        starts(first.clone()),
        ["the frame bef", "tick 1, objec", "the frame aft"]
    );
    assert_eq!(first[0], "the frame before the first tick was skipped: b");
    assert_eq!(first[2], "the frame after the tick was skipped: a");
    // A single frame on the first step says which one it was.
    assert_eq!(
        starts(in_order(1, errors, &frames(&[(1, "a")]))),
        ["tick 1, objec", "the frame aft"]
    );
    assert_eq!(
        starts(in_order(1, errors, &frames(&[(0, "b")]))),
        ["the frame bef", "tick 1, objec"]
    );
    // A step that failed hands back the frame before its tick only.
    assert_eq!(
        in_order(1, &[], &frames(&[(0, "b")])),
        ["the frame before the first tick was skipped: b"]
    );
    // Later steps draw only after the tick.
    assert_eq!(
        in_order(34, &[], &frames(&[(34, "a")])),
        ["the frame after the tick was skipped: a"]
    );
    assert!(in_order(2, &[], &[]).is_empty());
}

#[test]
fn errors_show_for_a_while_and_the_log_is_bounded() {
    let mut errors = Errors::default();
    assert_eq!(errors.recent(0), None);
    errors.push(100, "first".into());
    assert_eq!(errors.recent(100).as_deref(), Some("Error caught: first"));
    errors.push(110, "second".into());
    assert_eq!(
        errors.recent(110 + SHOWN_TICKS - 1).as_deref(),
        Some("Error caught (2 so far): second")
    );
    assert_eq!(errors.recent(110 + SHOWN_TICKS), None);
    // The same error at another tick is counted, not listed or shown
    // again.
    errors.push(300, "tick 7, object 2: x".into());
    errors.push(310 + SHOWN_TICKS, "tick 8, object 2: x".into());
    assert_eq!(errors.lines.len(), 3);
    assert_eq!(errors.lines[2], "tick 7, object 2: x");
    assert_eq!(errors.count, 4);
    assert_eq!(errors.recent(310 + SHOWN_TICKS), None);
    for n in 0..LOGGED * 2 {
        errors.push(200, n.to_string());
    }
    assert_eq!(errors.lines.len(), LOGGED + 1);
    assert_eq!(errors.count, LOGGED as u64 * 2 + 4);
    assert_eq!(
        errors.lines.last().unwrap(),
        "further errors are counted, not listed"
    );
    // Once SEEN different errors are remembered, a new one is only
    // counted, so one recurring every tick does not hold the line open.
    for n in errors.seen.len()..SEEN {
        errors.push(400, format!("tick 9, filler {n}"));
    }
    let count = errors.count;
    errors.push(400 + SHOWN_TICKS, "tick 10, object 3: new".into());
    assert_eq!(errors.count, count + 1);
    assert_eq!(errors.recent(400 + SHOWN_TICKS), None);
    assert_eq!(errors.lines.len(), LOGGED + 1);
}

#[test]
fn the_sound_queue_keeps_the_newest_and_hands_them_over_once() {
    let play = |object: i16| SoundEvent::Play {
        object,
        name: format!("sound {object}"),
    };
    let mut queue = VecDeque::new();
    keep(&mut queue, (0..3).map(play).collect(), 4);
    keep(&mut queue, (3..6).map(play).collect(), 4);
    // The two oldest are dropped; the rest stay in order.
    assert_eq!(
        Vec::from(queue.clone()),
        (2..6).map(play).collect::<Vec<_>>()
    );
    keep(&mut queue, Vec::new(), 4);
    assert_eq!(queue.len(), 4);
    // Taking them empties the queue, as `Game::take_sounds` does.
    let taken: Vec<_> = queue.drain(..).collect();
    assert_eq!(taken.len(), 4);
    assert!(queue.is_empty());
}

#[test]
fn a_mid_tick_speed_reset_updates_the_panel_and_drops_owed_time() {
    use sims_sim::speed::{FAST, IDLE, NORMAL};

    let mut world = sims_sim::World::empty();
    world.globals[18] = -1;
    world.set_speed(i32::from(FAST));

    let mut pace = Pace::default();
    pace.set_speed(Speed::Fast);
    // Unchanged speed keeps both the panel selection and accrued credit.
    assert_eq!(pace.due(13_000, FAST), 0);
    assert!(!sync_speed_after_step(&mut pace, (FAST, -1), &world));
    assert_eq!(pace.speed, Speed::Fast);
    assert_eq!(pace.due(1_000, FAST), 1);

    // Accrue 13 ms at Fast, then drop speed to Normal inside a step:
    // the panel switches to Normal and the 13 ms credit is dropped so
    // the next Normal tick waits a full 42 ms.
    assert_eq!(pace.due(13_000, FAST), 0);
    world.set_speed(i32::from(NORMAL));
    assert!(sync_speed_after_step(&mut pace, (FAST, -1), &world));
    assert_eq!(pace.speed, Speed::Normal);
    assert_eq!(pace.due(29_000, NORMAL), 0);
    assert_eq!(pace.due(12_999, NORMAL), 0);
    assert_eq!(pace.due(1, NORMAL), 1);

    // Idle speed (1000, returning to Fast) dropping to Normal (760, 760)
    // also switches the panel to Normal and drops accrued credit.
    pace.set_speed(Speed::Fast);
    world.globals[16] = IDLE;
    world.globals[18] = FAST;
    assert_eq!(pace.due(500, IDLE), 0);
    world.set_speed(i32::from(NORMAL));
    assert_eq!((world.speed(), world.return_speed()), (NORMAL, NORMAL));
    assert!(sync_speed_after_step(&mut pace, (IDLE, FAST), &world));
    assert_eq!(pace.speed, Speed::Normal);
    assert_eq!(pace.due(41_999, NORMAL), 0);
    assert_eq!(pace.due(1, NORMAL), 1);

    // Wake-up clearing global 18 from (760, 760) to (760, -1) inside a
    // manual step still calls 0x46d697 and must drop accrued credit.
    assert_eq!(pace.due(41_000, NORMAL), 0);
    world.globals[18] = -1;
    assert!(sync_speed_after_step(&mut pace, (NORMAL, NORMAL), &world));
    assert_eq!(pace.speed, Speed::Normal);
    assert_eq!(pace.due(1_000, NORMAL), 0);
    assert_eq!(pace.due(40_999, NORMAL), 0);
    assert_eq!(pace.due(1, NORMAL), 1);
}

#[test]
fn house_viewport_size_follows_the_control_panel_strip() {
    use sims_ui::command::Mode;
    use sims_ui::hud::Controls;

    let mut controls = Controls::default();
    assert!(!controls.expanded);
    assert_eq!(viewport_for_controls([800, 600], &controls), (800, 600));

    controls.expanded = true;
    controls.mode = Mode::Live;
    assert_eq!(viewport_for_controls([800, 600], &controls), (800, 500));

    controls.mode = Mode::Build;
    assert_eq!(viewport_for_controls([800, 600], &controls), (800, 500));

    controls.mode = Mode::Options;
    assert_eq!(viewport_for_controls([800, 600], &controls), (800, 500));

    controls.mode = Mode::Buy;
    assert_eq!(viewport_for_controls([800, 600], &controls), (800, 500));

    // Short windows clamp to at least 1 pixel rather than wrapping.
    assert_eq!(viewport_for_controls([800, 80], &controls), (800, 1));
}

#[test]
fn screen_centre_pick_uses_active_viewport_and_native_origin_column() {
    use sims_render::camera::{Walls, Zoom};
    use sims_ui::hud::Controls;

    let mut world = sims_sim::World::empty();
    world.size = 64;
    let full = sims_render::lot::FULL * sims_render::lot::FULL;
    for (id, stride) in [(0, 4), (1, 1), (2, 8), (101, 1), (102, 8)] {
        world.arrays.insert(
            id,
            sims_formats::lot::Array {
                width: sims_render::lot::FULL,
                height: sims_render::lot::FULL,
                stride,
                encoding: 0,
                data: vec![0; full * stride],
            },
        );
    }
    let lot = sims_render::Lot::from_world(&world).unwrap();
    let pick_tile = |game_origin: [i32; 2], expanded: bool| {
        let controls = Controls {
            expanded,
            ..Controls::default()
        };
        let (w, h) = viewport_for_controls([800, 600], &controls);
        let camera = Camera {
            origin: [
                game_origin[0].saturating_add(pick::ORIGIN_COLUMN),
                game_origin[1],
            ],
            zoom: Zoom::Far,
            rotation: 0,
            level: 1,
            walls: Walls::Cutaway,
            focus: sims_render::Focus::default(),
        };
        sims_render::screen_centre_pick(&lot, &camera, [w as i32, h as i32])
            .map(|[x, y]| [(x >> 4) as i8, (y >> 4) as i8])
    };
    // Native origin [400, 0] (game origin [399, 0]): expanded 800x500 picks
    // [15, 15], collapsed 800x600 picks [18, 18].
    assert_eq!(pick_tile([399, 0], true), Some([15, 15]));
    assert_eq!(pick_tile([399, 0], false), Some([18, 18]));
    // Expanded 800x500: game origin [398, -6] (native [399, -6]) picks
    // [16, 15], while game origin [399, -6] (native [400, -6]) picks [16, 16].
    assert_eq!(pick_tile([398, -6], true), Some([16, 15]));
    assert_eq!(pick_tile([399, -6], true), Some([16, 16]));

    // Zooming from Far to Medium with the panel expanded (800x500 active
    // viewport) uses native 0x4a7b58 + 0x434cb7 + 0x4a7996 anchoring:
    // - from native [400, -6] (inside lot): stays on [16, 16];
    // - from native [400, 240] (tile [0, 0], outside interior): falls back
    //   to quarter-lot tile [16, 16] (0x4a7c56..0x4a7c96) instead of [32, 32].
    let controls = Controls {
        expanded: true,
        ..Controls::default()
    };
    let (w, h) = viewport_for_controls([800, 600], &controls);
    let viewport = [w as i32, h as i32];
    let pick_unrotated = |camera: Camera| {
        let mut native = camera;
        native.origin[0] = native.origin[0].saturating_add(pick::ORIGIN_COLUMN);
        let tile = sims_render::screen_centre_pick(&lot, &native, viewport)
            .map(|[x, y]| [i32::from((x >> 4) as i8), i32::from((y >> 4) as i8)])?;
        Some(native.unrotate_tile(tile))
    };

    for start_origin in [[399, -6], [399, 240]] {
        let mut cam = Camera {
            origin: start_origin,
            zoom: Zoom::Far,
            rotation: 0,
            level: 1,
            walls: Walls::Cutaway,
            focus: sims_render::Focus::default(),
        };
        assert!(native_zoom_or_rotate(
            &lot,
            &mut cam,
            viewport,
            Move::ZoomIn
        ));
        assert_eq!(
            pick_unrotated(cam),
            Some([16, 16]),
            "zoom from game origin {start_origin:?}"
        );
    }

    // On floor 2 at native origin [400, -6] (game [399, -6]), clockwise
    // rotation anchors on the displayed floor's pick ([19, 19]) and keeps
    // the unrotated search start at [19, 19].
    let mut floor2 = Camera {
        origin: [399, -6],
        zoom: Zoom::Far,
        rotation: 0,
        level: 2,
        walls: Walls::Cutaway,
        focus: sims_render::Focus::default(),
    };
    assert_eq!(pick_unrotated(floor2), Some([19, 19]));
    assert!(native_zoom_or_rotate(
        &lot,
        &mut floor2,
        viewport,
        Move::Rotate(true)
    ));
    assert_eq!(pick_unrotated(floor2), Some([19, 19]));

    // Off-lot wrapped pick: on a flat 64x64 lot at 800x600 (collapsed),
    // Far -> Medium from native origin [381, -3997] (game [380, -3997])
    // wraps tile [269, 268] to signed bytes [13, 12] at 0x4a7af0 and
    // recenters to native origin [392, -117] (game [391, -117]).
    let mut wrapped = Camera {
        origin: [380, -3997],
        zoom: Zoom::Far,
        rotation: 0,
        level: 1,
        walls: Walls::Cutaway,
        focus: sims_render::Focus::default(),
    };
    assert!(native_zoom_or_rotate(
        &lot,
        &mut wrapped,
        [800, 600],
        Move::ZoomIn
    ));
    assert_eq!(
        [wrapped.origin[0] + pick::ORIGIN_COLUMN, wrapped.origin[1]],
        [392, -117]
    );

    // 16-bit screen wrap during zoom recentring (0x4a79fd..0x4a7a47): from
    // game origin [380, 61539] (whose low 16 bits wrap to -3997), Far ->
    // Medium projects with the current origin and clamps to [391, 232].
    let mut wrapped_high = Camera {
        origin: [380, 61539],
        zoom: Zoom::Far,
        rotation: 0,
        level: 1,
        walls: Walls::Cutaway,
        focus: sims_render::Focus::default(),
    };
    assert!(native_zoom_or_rotate(
        &lot,
        &mut wrapped_high,
        [800, 600],
        Move::ZoomIn
    ));
    assert_eq!(wrapped_high.origin, [391, 232]);

    // Wrapped lot position projection in `lot_point`: [424, 392, 1] and
    // [4520, 392, 1] (differing by 256 tiles = 4096 fine units) project
    // identically after signed-byte tile narrowing (0x4a9c5c..0x4a9c71).
    let near = Camera {
        origin: [0, 0],
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        walls: Walls::Cutaway,
        focus: sims_render::Focus::default(),
    };
    assert_eq!(
        lot_point(&near, &lot, [424, 392, 1]),
        lot_point(&near, &lot, [4520, 392, 1])
    );
}

#[test]
fn the_tutorial_marker_finds_buttons_portraits_and_the_first_relationship_control() {
    let relation = |guid: u32, id: i16| sims_ui::household::Relation {
        guid,
        id,
        daily: 10,
        lifetime: 5,
        friends: false,
        pink_heart: false,
        red_heart: false,
        star: false,
        family: false,
        ..sims_ui::household::Relation::default()
    };
    let items = vec![
        sims_ui::hud::Item {
            rect: sims_ui::frame::Rect::new(2, 2, 10, 10),
            kind: sims_ui::hud::Kind::Button {
                id: sims_ui::hud::id::LIVE,
                cells: 4,
                selected: false,
            },
            command: None,
        },
        sims_ui::hud::Item {
            rect: sims_ui::frame::Rect::new(16, 2, 10, 10),
            kind: sims_ui::hud::Kind::Portrait {
                guid: 0x1111_2222,
                selected: false,
                badge: sims_ui::household::PortraitBadge::None,
            },
            command: None,
        },
        sims_ui::hud::Item {
            rect: sims_ui::frame::Rect::new(30, 2, 10, 10),
            kind: sims_ui::hud::Kind::Relation {
                relation: relation(0xAAAA_0001, 1),
                lit: false,
            },
            command: None,
        },
        sims_ui::hud::Item {
            rect: sims_ui::frame::Rect::new(44, 2, 10, 10),
            kind: sims_ui::hud::Kind::Relation {
                relation: relation(0xAAAA_0002, 2),
                lit: false,
            },
            command: None,
        },
    ];

    let rect = sims_ui::frame::Rect::new;
    assert_eq!(
        marker_target_rect(&items, MarkerTarget::Button(sims_ui::hud::id::LIVE as i16)),
        Some(rect(2, 2, 10, 10))
    );
    assert_eq!(
        marker_target_rect(&items, MarkerTarget::Portrait(0x1111_2222)),
        Some(rect(16, 2, 10, 10))
    );
    // `0x4769ca` takes the first relationship control, whoever it shows.
    assert_eq!(
        marker_target_rect(&items, MarkerTarget::Relationship),
        Some(rect(30, 2, 10, 10))
    );
    // A control not laid out shows no marker.
    assert_eq!(
        marker_target_rect(&items, MarkerTarget::Portrait(0x3333_4444)),
        None
    );
    assert_eq!(
        marker_target_rect(&items, MarkerTarget::Button(sims_ui::hud::id::PAUSE as i16)),
        None
    );
}

#[test]
fn phone_book_eligibility_is_family_kind_and_caller_only() {
    // `cWinPhoneBook` never asks where a neighbor is (`0x522f17`), so
    // there is no presence input at all.
    use sims_sim::neighbors::{FAMILY, Family, KIND, Neighbor, PERSON_WORDS, Row};
    let record = |id: i16, family: i16, kind: i16| {
        let mut data = vec![0i16; PERSON_WORDS];
        data[FAMILY] = family;
        data[KIND] = kind;
        Neighbor {
            id,
            guid: 0x1000 + id as u32,
            revision: 1,
            data,
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }
    };
    let family = |id: i32, house: i32, members: &[i16]| Family {
        id,
        house,
        members: members.iter().map(|&m| 0x1000 + m as u32).collect(),
        friends: 0,
        stale: false,
    };
    let families = [
        family(2, 1, &[1]),
        family(3, 4, &[5, 7]),
        family(4, 0, &[6]),
        family(2001, 0, &[8]),
        family(0, 0, &[9]),
    ];
    let met = Row {
        target: 0,
        values: vec![10, 20],
    };
    let eligible = |r: &Neighbor, row: &Row| phonebook_eligible(r, 1, 2, &families, row);
    assert!(eligible(&record(5, 3, 0), &met), "a neighbor");
    assert!(!eligible(&record(5, 2, 0), &met), "the caller's family");
    assert!(!eligible(&record(9, 0, 0), &met), "familyless");
    assert!(!eligible(&record(5, 3, 2), &met), "a pet");
    assert!(!eligible(&record(1, 3, 0), &met), "the caller");
    assert!(
        !eligible(&record(6, 4, 0), &met),
        "a family below 2000 without a house"
    );
    assert!(
        eligible(&record(8, 2001, 0), &met),
        "a family from 2000 needs no house"
    );
    assert!(
        !eligible(&record(10, 3, 0), &met),
        "not a member of the family it names"
    );
    assert!(
        !eligible(
            &record(7, 3, 0),
            &Row {
                target: 0,
                values: Vec::new()
            }
        ),
        "a relationship row without values"
    );
}

/// `0x5de13f`, `0x5dab61` and `0x4d14b2`: one marker, moved by each
/// highlight, hidden by any clear, by a modal dialog (shown again after,
/// from its first cell) and by Escape.
#[test]
fn the_tutorial_marker_follows_highlights_and_hides_for_clears_modals_and_escape() {
    use sims_ui::tutorial::{FRAME_US, cell_at};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.advance_while(1_000_000, 0, |_| true);
    let zoom_in = MarkerTarget::Button(sims_ui::hud::id::ZOOM_IN as i16);
    let button = |id: MarkerTarget, highlight: bool| match id {
        MarkerTarget::Button(id) => UiEffectEvent::Button { id, highlight },
        MarkerTarget::Portrait(guid) => UiEffectEvent::Portrait { guid, highlight },
        MarkerTarget::Relationship => UiEffectEvent::Relationship { guid: 1, highlight },
    };
    let shown_us = |game: &Game| game.tutorial_marker.map(|m| m.shown_us);

    // Without its bitmap nothing shows, so nothing waits on its animation
    // and Escape is not taken.
    game.keep_ui_effects(vec![button(zoom_in, true)]);
    game.render();
    assert_eq!(game.marker_cell_drawn, None);
    assert_eq!(game.marker_elapsed_us(), None);
    assert!(!game.hide_tutorial_marker());
    let mut cells = Vec::new();
    for cell in 0..3u8 {
        for _ in 0..50 * 50 {
            cells.extend_from_slice(&[cell, 1, 2, 255]);
        }
    }
    let mut rgba = Vec::new();
    for y in 0..50 {
        for cell in 0..3 {
            let row = (cell * 50 * 50 + y * 50) * 4;
            rgba.extend_from_slice(&cells[row..row + 50 * 4]);
        }
    }
    game.hud.art_mut().insert(
        sims_ui::tutorial::MARKER,
        sims_formats::bitmap::Image {
            width: 150,
            height: 50,
            rgba,
        },
    );

    game.keep_ui_effects(vec![button(zoom_in, true)]);
    assert_eq!(game.tutorial_marker(), Some(zoom_in));
    let start = game.clock_us;
    assert_eq!(shown_us(&game), Some(start));
    game.render();
    assert_eq!(game.marker_cell_drawn, Some(0));
    let zoom_rect = marker_target_rect(game.hud.items(), zoom_in).expect("Zoom In laid out");
    let [mx, my] = sims_ui::tutorial::origin(zoom_rect, [50, 50]);
    assert_eq!(
        game.canvas.pixel_rgb(mx as usize, my as usize),
        [0, 1, 2],
        "cell 0 over Zoom In"
    );
    // It wakes the window for its next cell, and that cell asks for a frame.
    assert!(
        game.next_wake_us(false, u64::MAX)
            .is_some_and(|us| us <= FRAME_US)
    );
    game.advance_while(FRAME_US, 0, |_| true);
    assert!(game.blink_due());
    game.render();
    assert_eq!(game.marker_cell_drawn, Some(cell_at(FRAME_US)));

    // The same highlight again goes on animating; another control moves it
    // and starts it over.
    game.keep_ui_effects(vec![button(zoom_in, true)]);
    assert_eq!(shown_us(&game), Some(start));
    let portrait = MarkerTarget::Portrait(0x1234_5678);
    game.keep_ui_effects(vec![button(portrait, true)]);
    assert_eq!(game.tutorial_marker(), Some(portrait));
    assert_eq!(shown_us(&game), Some(game.clock_us));
    // A clear hides it whatever it was over (`0x5de1d1`).
    game.keep_ui_effects(vec![button(zoom_in, false)]);
    assert_eq!(game.tutorial_marker(), None);

    // A modal dialog hides it while it is up; after, it starts over.
    game.keep_ui_effects(vec![button(zoom_in, true)]);
    game.show_notice("Notice", "Over the marker");
    game.render();
    assert_eq!(game.tutorial_marker(), None, "hidden by the modal dialog");
    assert_eq!(game.marker_cell_drawn, None);
    game.advance_while(2 * FRAME_US, 0, |_| true);
    game.dialog_confirm_key(crate::hud::DialogKey::Enter);
    game.render();
    assert_eq!(game.tutorial_marker(), Some(zoom_in));
    assert_eq!(shown_us(&game), Some(game.clock_us));
    assert_eq!(game.marker_cell_drawn, Some(0));

    // Escape hides it.
    assert!(game.hide_tutorial_marker());
    assert!(!game.hide_tutorial_marker());
    assert_eq!(game.tutorial_marker(), None);
    game.render();
    assert_eq!(game.marker_cell_drawn, None);

    // Moved to a control not drawn yet, the old one is still on screen until
    // the next frame, so Escape takes it rather than going on to quit.
    game.keep_ui_effects(vec![button(zoom_in, true)]);
    game.render();
    assert_eq!(game.marker_cell_drawn, Some(0));
    game.keep_ui_effects(vec![button(portrait, true)]);
    assert!(game.hide_tutorial_marker());
    game.render();
    assert_eq!(game.marker_cell_drawn, None);
}

/// The open pack's first family portrait: its person and a point on it.
fn first_portrait(game: &Game) -> (u16, [i32; 2]) {
    let item = game
        .hud
        .items()
        .iter()
        .find(|i| matches!(i.kind, sims_ui::hud::Kind::Portrait { .. }))
        .expect("a family portrait");
    let at = [item.rect.x + 10, item.rect.y + 10];
    let (person, _) = sims_ui::hud::portrait_at(game.hud.items(), at).expect("its person");
    (person, at)
}

fn portrait_help(game: &Game) -> Option<u16> {
    match game.hud.controls.help {
        Some(sims_ui::balloon::Help::Portrait { object, .. }) => Some(object),
        _ => None,
    }
}

#[test]
fn a_portraits_tip_opens_once_the_delay_after_a_press_is_over() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    let (person, at) = first_portrait(&game);
    // Hovering never arms it.
    game.hover(at);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert_eq!(portrait_help(&game), None);
    for (quick, delay_ms) in [(false, 333), (true, 250)] {
        game.hud.controls.options.play.quick_tips = quick;
        let _ = game.press(at);
        let _ = game.release(at);
        // The press asks for a wakeup to start its timer: the clock before
        // it can be an idle one's.
        assert_eq!(game.hud.portrait_tip_due_us(), Some(0));
        game.advance_while(1, 0, |_| true);
        let delay = delay_ms * 1_000;
        assert_eq!(game.hud.portrait_tip_due_us(), Some(delay + 1));
        assert!(
            game.next_wake_us(false, 1_000_000)
                .is_some_and(|us| us <= delay + 1),
            "the event loop wakes for the tip"
        );
        game.advance_while(delay, 0, |_| true);
        game.render();
        assert_eq!(portrait_help(&game), None, "open at {delay_ms} ms");
        assert!(!game.blink_due());
        game.advance_while(1, 0, |_| true);
        assert!(game.blink_due(), "the tip's frame is not drawn");
        game.render();
        assert_eq!(
            portrait_help(&game),
            Some(person),
            "shut after {delay_ms} ms"
        );
        assert!(
            game.hud
                .items()
                .iter()
                .any(|i| matches!(i.kind, sims_ui::hud::Kind::Balloon(_))),
            "no balloon drawn"
        );
        // The pointer leaving the portraits' block closes it.
        game.hover([400, 100]);
        assert_eq!(portrait_help(&game), None);
        game.hover(at);
    }
    // Leaving the portrait before the delay disarms the tip.
    let _ = game.press(at);
    let _ = game.release(at);
    game.hover([400, 100]);
    game.hover(at);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert_eq!(portrait_help(&game), None);
    // So does a dialog in front of the panel, before the timer runs out.
    let _ = game.press(at);
    let _ = game.release(at);
    game.advance_while(1, 0, |_| true);
    let _ = game.open_help();
    game.advance_while(1_000_000, 0, |_| true);
    assert_eq!(game.hud.portrait_tip_due_us(), None);
    let _ = game.close_help();
    game.render();
    assert_eq!(portrait_help(&game), None);
}

#[test]
fn a_portraits_tip_times_from_the_first_clock_after_the_press_with_or_without_a_hover() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.advance_while(1_000_000, 0, |_| true);
    game.hud.controls.options.play.quick_tips = false;
    game.render();
    let (person, at) = first_portrait(&game);
    // A press with no move before it (a touch, or a click as the window
    // gains focus) still opens its tip.
    assert_eq!(game.hud.controls.pointer, None);
    let _ = game.press(at);
    let _ = game.release(at);
    // A redraw at the press's clock starts nothing; the first clock that
    // moves on does, so a long first step is not time after the press.
    game.render();
    assert_eq!(game.hud.portrait_tip_due_us(), Some(0));
    game.advance_while(10_000_000, 0, |_| true);
    game.render();
    assert_eq!(portrait_help(&game), None);
    game.advance_while(333_001, 0, |_| true);
    game.render();
    assert_eq!(portrait_help(&game), Some(person));
}

#[test]
fn a_swap_queued_between_portraits_is_dropped_back_on_the_shown_one() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.render();
    let portraits: Vec<(u16, [i32; 2])> = game
        .hud
        .items()
        .iter()
        .filter(|i| matches!(i.kind, sims_ui::hud::Kind::Portrait { .. }))
        .map(|i| [i.rect.x + 10, i.rect.y + 10])
        .filter_map(|at| sims_ui::hud::portrait_at(game.hud.items(), at).map(|(p, _)| (p, at)))
        .collect();
    let [(first, a), (second, b), ..] = portraits[..] else {
        panic!("the open pack's family has fewer than two portraits");
    };
    game.hover(a);
    let _ = game.press(a);
    let _ = game.release(a);
    game.advance_while(1, 0, |_| true);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert_eq!(portrait_help(&game), Some(first));
    // A to B to A before a frame: B's swap is dropped.
    game.hover(b);
    game.hover(a);
    game.render();
    assert_eq!(portrait_help(&game), Some(first));
    // A to B: it swaps at once.
    game.hover(b);
    game.render();
    assert_eq!(portrait_help(&game), Some(second));
}

#[test]
fn enter_and_a_double_click_toggle_the_follow_and_scrolling_ends_it() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.render();
    let selected = game.local_selected_sim().expect("a selected Sim");
    assert_eq!(game.followed(), None);
    assert!(game.toggle_follow_selected());
    assert_eq!(game.followed(), Some(selected));
    game.render();
    let followed_badge = game.hud.items().iter().any(|i| {
        matches!(
            i.kind,
            sims_ui::hud::Kind::Portrait {
                badge: sims_ui::household::PortraitBadge::Followed,
                ..
            }
        ) && i.command == Some(sims_ui::command::Command::Select { sim: selected })
    });
    assert!(followed_badge, "no follow marker on the followed portrait");
    assert!(game.toggle_follow_selected());
    assert_eq!(game.followed(), None, "Enter again stops following");
    // Someone without a portrait is never followed.
    assert!(!game.toggle_follow(u16::MAX));
    assert_eq!(game.followed(), None);
    // A double-click on a portrait follows that person; a scroll ends it.
    // Its second press must have reached the portrait.
    let (person, at) = first_portrait(&game);
    assert!(!game.double_click(at), "no press reached the portrait");
    let _ = game.press(at);
    let _ = game.release(at);
    assert!(game.double_click(at));
    assert_eq!(game.followed(), Some(person));
    let _ = game.apply(Move::Scroll([8, 0]));
    assert_eq!(game.followed(), None);
    // So does edge scrolling: its start ends it (`0x4d4b06` ->
    // `0x4d53f7`), before the view has moved a whole pixel and whether or
    // not it can move that way.
    game.set_followed(Some(person));
    game.hud.controls.options.play.edge_scrolling = true;
    game.hover([400, 2]);
    assert_eq!(game.followed(), Some(person));
    assert!(game.edge_scroll(1));
    assert_eq!(game.followed(), None);
    // The scroll under way leaves a follow taken up again alone; it is
    // only the start that ends it.
    game.set_followed(Some(person));
    let _ = game.edge_scroll(16_000);
    let _ = game.edge_scroll(16_000);
    assert_eq!(game.followed(), Some(person));
    // Out of the band the scroll ends, and the next one starts again.
    game.hover([400, 300]);
    assert!(!game.edge_scroll(16_000));
    game.hover([400, 2]);
    assert!(game.edge_scroll(1));
    assert_eq!(game.followed(), None);
    // So does a pause in the ticks (a drag, a shell window in front).
    game.set_followed(Some(person));
    game.end_edge_scroll();
    assert!(game.edge_scroll(1));
    assert_eq!(game.followed(), None);
    // The co-op lobby holds the scroll, and with it the follow's end.
    game.set_followed(Some(person));
    game.end_edge_scroll();
    game.open_coop_lobby(None);
    assert!(!game.is_edge_scrolling(false));
    assert!(!game.edge_scroll(16_000));
    assert_eq!(game.followed(), Some(person));
    game.close_coop_lobby();
    assert!(game.is_edge_scrolling(false));
    assert!(game.edge_scroll(1));
    assert_eq!(game.followed(), None);
    game.hover([400, 300]);
    game.hud.controls.options.play.edge_scrolling = false;
    // A followed person who is gone is no longer followed.
    game.set_followed(Some(u16::MAX));
    game.follow_camera();
    assert_eq!(game.followed(), None);
    assert_eq!(game.hud.controls.followed, None);
    // A press something in front took names no portrait.
    let _ = game.press(at);
    let _ = game.release(at);
    let _ = game.open_help();
    let _ = game.press(at);
    let _ = game.release(at);
    let _ = game.close_help();
    assert!(!game.double_click(at));
    assert_eq!(game.followed(), None);
    // Nor does a press a shell window took, which the host marks by
    // forgetting the last one before it.
    let _ = game.press(at);
    let _ = game.release(at);
    game.forget_pressed_portrait();
    assert!(!game.double_click(at));
    assert_eq!(game.followed(), None);
    // Going back to a save ends the follow: its people are new objects.
    let saved = game.save().expect("a save");
    assert!(game.toggle_follow_selected());
    assert!(game.followed().is_some());
    game.restore(saved).expect("restored");
    assert_eq!(game.followed(), None);
    assert_eq!(game.hud.controls.followed, None);
}

/// `0x45ce61` -> `0x4a69aa` -> `0x4d322c`, drawn at `0x437e68`: the money a
/// person's tick hands the interface shows over the person for 100 ticks,
/// and a second amount within them leaves the first in the box.
#[test]
fn money_shows_over_the_person_for_100_ticks() {
    use sims_ui::overhead::{self, Overhead};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    let person = game.lot.world().selected().expect("selected starter Sim");
    let place = |game: &Game, text: &str| {
        let font = game.hud.art.font(overhead::FONT).expect("font 7");
        let shown = Overhead {
            text: text.into(),
            ..Overhead::of(1).unwrap()
        };
        let position = game.lot.world().objects[&person].position;
        let point = sims_render::object_screen(&game.view.camera, &game.lot_shape, position);
        shown.rect(font, point, game.view.camera.zoom.level())
    };
    let fill = |game: &Game, r: sims_ui::frame::Rect| {
        game.canvas.pixel_rgb(r.x as usize, r.y as usize) == overhead::MONEY_FILL
            && game
                .canvas
                .pixel_rgb((r.x + r.width - 1) as usize, (r.y + r.height - 1) as usize)
                == overhead::MONEY_FILL
    };
    // The open pack's Sims are saved with person word 1 set (500 and
    // 600), which their first tick shows; those boxes go 100 ticks on.
    game.render();
    let first = place(&game, "$500");
    assert!(fill(&game, first), "the saved word's box");
    assert_eq!(game.run(100), 100);
    game.render();
    let rect = place(&game, "$10");
    assert!(rect.x >= 0 && rect.y >= 0 && rect.x + rect.width <= 800);
    assert!(!fill(&game, first) && !fill(&game, rect), "nothing shown");

    game.keep_ui_effects(vec![UiEffectEvent::Overhead { person, value: 10 }]);
    game.render();
    assert!(fill(&game, rect), "the box over the person");
    // A box wider than "$10" would cover more: the text is kept.
    assert_eq!(game.run(50), 50);
    game.keep_ui_effects(vec![UiEffectEvent::Overhead {
        person,
        value: 12_345,
    }]);
    game.render();
    let rect = place(&game, "$10");
    assert!(fill(&game, rect), "still the first box");
    // Over a hidden person (object data 34) the box is kept but not drawn,
    // and what is drawn is within the view.
    let mut hidden = game.lot.world().clone();
    hidden.objects.get_mut(&person).unwrap().data[34] = 1;
    let (camera, viewport) = (game.view.camera, (800, 600));
    let drawn = game.hud.draw_overheads(
        &hidden,
        &game.lot_shape,
        &camera,
        viewport,
        &mut game.canvas,
    );
    assert!(drawn.is_empty(), "no box over a hidden person");
    let world = game.lot.world().clone();
    let drawn =
        game.hud
            .draw_overheads(&world, &game.lot_shape, &camera, viewport, &mut game.canvas);
    assert_eq!(
        drawn,
        vec![[rect.x, rect.y, rect.x + rect.width, rect.y + rect.height]]
    );
    let wide = place(&game, "$12,345");
    assert!(
        game.canvas.pixel_rgb(wide.x as usize, wide.y as usize) != overhead::MONEY_FILL,
        "not the second amount's box"
    );
    // A sound kind or zero shows nothing and changes nothing.
    game.keep_ui_effects(vec![UiEffectEvent::Overhead {
        person,
        value: -15_000,
    }]);
    assert_eq!(game.run(49), 49);
    game.render();
    let rect = place(&game, "$10");
    assert!(fill(&game, rect), "99 ticks on");
    assert_eq!(game.run(1), 1);
    game.render();
    assert!(!fill(&game, rect), "gone 100 ticks on");
    // Then a new amount shows.
    game.keep_ui_effects(vec![UiEffectEvent::Overhead { person, value: 7 }]);
    game.render();
    let rect = place(&game, "$7");
    assert!(fill(&game, rect), "a new box");
    // At 100 ticks old the box still keeps its text against a new amount
    // (0x4d334d), and the draw then drops it (0x437e9f).
    assert_eq!(game.run(100), 100);
    game.keep_ui_effects(vec![UiEffectEvent::Overhead { person, value: 8 }]);
    game.render();
    assert!(!fill(&game, rect), "the $7 box is gone");
    let eight = place(&game, "$8");
    assert!(!fill(&game, eight), "and $8 was not shown");
    assert_eq!(game.run(1), 1);
    game.keep_ui_effects(vec![UiEffectEvent::Overhead { person, value: 9 }]);
    game.render();
    assert!(
        fill(&game, place(&game, "$9")),
        "a box once the old one is gone"
    );
}

/// The live panel's selection hook (`0x51c5a6`) writes the selected Sim's
/// sign into person data 70 where it is 0 (`0x51cd44`): on the first live
/// frame, and at once on a press on another Sim's portrait.
#[test]
fn the_live_panel_writes_a_sign_where_there_is_none() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    let sign =
        |game: &Game, id: u16| game.lot.world().objects[&id].person.as_ref().unwrap().data[70];
    let nearest = |game: &Game, id: u16| {
        let data = &game.lot.world().objects[&id].person.as_ref().unwrap().data;
        sims_ui::household::zodiac(|n| data.get(n).copied().unwrap_or(0)).map(i16::from)
    };
    let first = game.lot.world().selected().expect("selected starter Sim");
    let other = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first)
        .expect("other Sim");
    assert_eq!(
        [sign(&game, first), sign(&game, other)],
        [0, 0],
        "the pack saves no signs"
    );
    let (want_first, want_other) = (nearest(&game, first), nearest(&game, other));
    assert!(want_first.is_some_and(|s| s >= 1) && want_other.is_some_and(|s| s >= 1));
    game.render();
    assert_eq!(
        Some(sign(&game, first)),
        want_first,
        "written on the first live frame"
    );
    assert_eq!(sign(&game, other), 0, "not the one not selected");
    let portrait = game
        .hud
        .items()
        .iter()
        .find(|i| i.command == Some(sims_ui::command::Command::Select { sim: other }))
        .expect("the other Sim's portrait")
        .rect;
    game.press([
        portrait.x + portrait.width / 2,
        portrait.y + portrait.height / 2,
    ]);
    assert_eq!(game.lot.world().selected(), Some(other));
    assert_eq!(
        Some(sign(&game, other)),
        want_other,
        "written at the press, before any frame"
    );
    assert_eq!(Some(sign(&game, first)), want_first, "kept");
}

#[test]
fn the_interface_runs_two_samples_a_full_pass_and_none_under_a_pie_menu() {
    use sims_ui::command::{Command, Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    assert_eq!(game.lot.world().speed(), sims_sim::speed::NORMAL);
    let press = |game: &mut Game, panel: UiPanel| {
        game.render();
        let button = game
            .panel()
            .iter()
            .find(|i| i.command == Some(Command::OpenPanel(panel)))
            .expect("the panel's button")
            .rect;
        game.press([button.x + button.width / 2, button.y + button.height / 2]);
        assert_eq!(game.live_panel(), Some(panel));
    };
    // Every member's histories take each sample.
    let samples = |game: &Game| {
        game.hud
            .needs_trend()
            .histories()
            .first()
            .map_or(0, |needs| needs[0].samples().len())
    };
    // A capture's pass runs for many seconds of the system's clock; the
    // interface's clock moves 2000 ms of it, two samples at normal speed.
    let mut system = 1_000_000;
    press(&mut game, UiPanel::Job);
    game.interface_frame(system, false);
    let first = samples(&game);
    assert!(first >= 1, "the first pass samples");
    system += 30_000;
    game.interface_frame(system, false);
    assert_eq!(samples(&game), first + 2, "two samples a full pass");
    // The Needs button samples at its press, before any frame.
    press(&mut game, UiPanel::Needs);
    assert_eq!(samples(&game), first + 3, "a sample at the press");
    // Under an open pie menu the live panel's update does not run.
    system += 30_000;
    game.interface_frame(system, true);
    game.interface_frame(system + 30_000, true);
    assert_eq!(samples(&game), first + 3, "no samples under the menu");
    // The menu closed, the pacer takes every period the clock moved since
    // its last add: three frames of 2000 ms.
    game.interface_frame(system + 60_000, false);
    assert_eq!(samples(&game), first + 9, "sampling again");
    // The lot runs on between full passes until the needs move.
    let mut passes = 0;
    while game.hud.controls.trends.iter().all(Option::is_none) {
        passes += 1;
        assert!(passes < 200, "no arrow lit");
        game.run(30);
        system += 30_000;
        game.interface_frame(system + 60_000, false);
    }
    // A still frame keeps the arrows the last frame drew.
    let trends = game.hud.controls.trends;
    game.render();
    assert_eq!(game.hud.controls.trends, trends, "a still frame keeps them");
    // A still frame with the strip closed hides them, and the next one
    // with it open shows them again.
    game.hud.controls.expanded = false;
    game.render();
    assert_eq!(game.hud.controls.trends, [None; 8], "hidden");
    game.hud.controls.expanded = true;
    game.render();
    assert_eq!(game.hud.controls.trends, trends, "shown again");
    // But not for another Sim: the bars are pointed at them only by an
    // update, which a menu holds.
    let first_sim = game.lot.world().selected().expect("a Sim selected");
    let other = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first_sim)
        .expect("another Sim");
    game.select(other);
    game.render();
    assert_eq!(game.hud.controls.trends, [None; 8], "not on another Sim");
    system += 30_000;
    game.interface_frame(system + 60_000, true);
    assert_eq!(game.hud.controls.trends, [None; 8], "nor under a menu");
    game.render();
    assert_eq!(
        game.hud.controls.trends, [None; 8],
        "nor the still frame after"
    );
}

#[test]
fn coop_snapshot_restore_clears_needs_trend_and_latched_meters() {
    use sims_ui::command::{Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);
    let mut system = 1_000_000u64;
    let mut passes = 0;
    while game.hud.controls.trends.iter().all(Option::is_none) || game.hud.controls.meters.is_none()
    {
        passes += 1;
        assert!(passes < 200, "needs trend never lit or latched");
        game.interface_update(false);
        game.run(30);
        system += 30_000;
        game.interface_draw(system);
    }
    assert!(!game.hud.needs_trend().histories().is_empty());
    assert!(game.hud.controls.meters.is_some());
    assert!(game.hud.controls.trends.iter().any(Option::is_some));

    let audio_paused_before = game.audio_paused();
    game.sync_after_coop_snapshot_restore(audio_paused_before);

    assert!(
        game.hud.needs_trend().histories().is_empty(),
        "co-op snapshot restore must clear motive trend histories"
    );
    assert_eq!(
        game.hud.needs_trend().meters(),
        None,
        "co-op snapshot restore must clear latched meters"
    );
    assert_eq!(game.hud.controls.trends, [None; 8]);
    assert_eq!(game.hud.controls.meters, None);
    // A subsequent still frame does not resurrect stale arrows or meters.
    game.render();
    assert_eq!(game.hud.controls.trends, [None; 8]);
    assert_eq!(game.hud.controls.meters, None);
}

#[test]
fn split_interface_update_and_draw_latch_pre_tick_meters_and_freeze_under_pie_menu() {
    use sims_ui::command::{Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);

    // Pass 1 points the bars at the selected Sim; pass 2 latches pre-tick meters.
    game.interface_update(false);
    game.run(30);
    game.interface_draw(1_000_000);
    let pre_pass2 = game
        .lot
        .world()
        .objects
        .get(&game.lot.world().selected().expect("selected Sim"))
        .and_then(|o| o.person.as_ref())
        .expect("person")
        .motives;
    let expected_pre_pass2: [i32; 8] =
        sims_ui::hud::NEEDS.map(|(_, m)| sims_ui::needs_history::meter_value(pre_pass2[m]));
    game.interface_update(false);
    game.run(30);
    game.interface_draw(1_030_000);
    assert_eq!(
        game.hud.controls.meters,
        Some(expected_pre_pass2),
        "interface_draw publishes meters latched before this pass's lot updates"
    );

    // Under an open pie menu, interface_update does not run, so latched meters
    // stay frozen across subsequent lot ticks and draws.
    game.interface_update(true);
    game.run(90);
    game.interface_draw(1_060_000);
    assert_eq!(
        game.hud.controls.meters,
        Some(expected_pre_pass2),
        "meters stay frozen while pie menu holds interface_update"
    );
    game.render();
    assert_eq!(
        game.hud.controls.meters,
        Some(expected_pre_pass2),
        "still frame preserves frozen latched meters"
    );
}

#[test]
fn interactive_advance_while_and_render_latch_pre_tick_meters_across_rounding_boundary() {
    use sims_ui::command::{Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);
    let selected = game.lot.world().selected().expect("selected Sim");
    let read_motives = |game: &Game| -> [i32; 8] {
        let m = game.lot.world().objects[&selected]
            .person
            .as_ref()
            .expect("person")
            .motives;
        sims_ui::hud::NEEDS.map(|(_, idx)| sims_ui::needs_history::meter_value(m[idx]))
    };

    // Prime the live panel with one timed render so bars are pointed and the
    // interface clock stands at 1_000 ms (next update is due immediately).
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert_eq!(game.hud.controls.meters, None, "first pass only pointed");

    // Advance in normal interactive batches until a batch crosses an integer
    // rounding boundary on at least one displayed need.
    let mut crossed = false;
    for _ in 0..200 {
        // Advance clock by 1_000 ms and run enough ticks for a motive to cross
        // a rounding boundary inside the same advance_while batch.
        let before = read_motives(&game);
        let (ran, _) = game.advance_while(1_000_000, 1_000_000, |_| true);
        let after = read_motives(&game);
        game.render();
        if ran > 0 && before != after {
            assert_eq!(
                game.hud.controls.meters,
                Some(before),
                "render must publish meters latched BEFORE the advance_while tick batch (not post-tick {after:?})"
            );
            crossed = true;
            break;
        }
    }
    assert!(
        crossed,
        "expected an interactive batch to cross at least one integer meter boundary"
    );
}

#[test]
fn split_hud_interface_methods_honor_coop_local_selection_override() {
    use sims_ui::command::{Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);

    let world_selected = game.lot.world().selected().expect("world selected Sim");
    let local_other = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != world_selected)
        .expect("second household Sim");
    let expected_other: [i32; 8] = {
        let m = game.lot.world().objects[&local_other]
            .person
            .as_ref()
            .expect("person")
            .motives;
        sims_ui::hud::NEEDS.map(|(_, idx)| sims_ui::needs_history::meter_value(m[idx]))
    };

    // Split pass targeting co-op local selection `Some(Some(local_other))`
    // while world selection remains `world_selected`.
    let world = game.lot.world();
    let residential = game.lot.residential();
    game.hud
        .interface_update(world, residential, Some(Some(local_other)), false);
    game.hud
        .interface_draw(world, residential, Some(Some(local_other)), 1_000_000);
    game.hud
        .interface_update(world, residential, Some(Some(local_other)), false);
    game.hud
        .interface_draw(world, residential, Some(Some(local_other)), 3_000_000);
    assert_eq!(
        game.hud.controls.meters,
        Some(expected_other),
        "split interface methods latch and publish local co-op selection's meters"
    );
    // Still render for the same local selection preserves the cached meters.
    game.hud
        .interface_frame_for(world, residential, Some(Some(local_other)), 0, false);
    assert_eq!(game.hud.controls.meters, Some(expected_other));
    // A local selection of `None` (`Some(None)`) hides trends and meters.
    game.hud
        .interface_update(world, residential, Some(None), false);
    game.hud
        .interface_draw(world, residential, Some(None), 5_000_000);
    assert_eq!(game.hud.controls.trends, [None; 8]);
    assert_eq!(game.hud.controls.meters, None);
}

#[test]
fn options_mode_pass_skips_sampling_and_following_live_pass_takes_forced_sample() {
    use sims_ui::command::Mode;
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);

    game.set_mode(Mode::Options);
    assert_eq!(game.mode(), Mode::Options);
    game.interface_update(false);
    assert!(
        game.hud.needs_trend().histories().is_empty(),
        "Options pass must not sample needs"
    );
    game.interface_draw(42);

    game.set_mode(Mode::Live);
    assert_eq!(game.mode(), Mode::Live);
    game.interface_update(false);
    assert!(
        !game.hud.needs_trend().histories().is_empty()
            && game.hud.needs_trend().histories()[0][0].samples().len() == 1,
        "following Live pass must take the forced sample"
    );
}

#[test]
fn render_internal_redraw_reuses_pre_tick_meters_without_resampling() {
    use sims_ui::command::{Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);
    let selected = game.lot.world().selected().expect("selected Sim");
    let other = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != selected)
        .expect("second household Sim");
    let read_motives = |game: &Game| -> [i32; 8] {
        let m = game.lot.world().objects[&selected]
            .person
            .as_ref()
            .expect("person")
            .motives;
        sims_ui::hud::NEEDS.map(|(_, idx)| sims_ui::needs_history::meter_value(m[idx]))
    };

    // Prime the live panel with one timed render (interface clock = 1_000 ms).
    game.advance_while(1_000_000, 0, |_| true);
    game.render();

    // Advance until a batch crosses an integer rounding boundary, then force
    // Game::render() to execute its internal second draw() by changing what is
    // pointed between the first draw and follow(). Because the clock advances
    // by 1_000 ms on the first draw, a naive second draw would re-sample the
    // post-tick motives and replace the pre-tick latch.
    let mut checked = false;
    for _ in 0..200 {
        let before = read_motives(&game);
        let (ran, _) = game.advance_while(1_000_000, 1_000_000, |_| true);
        let after = read_motives(&game);
        if ran > 0 && before != after {
            game.pointer = Some([4, 4]);
            game.reached = Some(other);
            game.listed = Some((
                selected,
                other,
                Ok(Listing {
                    entries: vec![menu::Entry {
                        menu: 0,
                        label: "Talk".into(),
                        action: None,
                    }],
                    sounds: Vec::new(),
                    unchecked: None,
                    target: None,
                }),
            ));
            assert_eq!(game.pointed(), Some(other));
            let samples_before = game.hud.needs_trend().histories()[0][0].samples().len();
            game.render();
            assert_eq!(
                game.pointed(),
                None,
                "follow() must have changed pointed() to trigger Game::render()'s internal redraw"
            );
            assert_eq!(
                game.hud.controls.meters,
                Some(before),
                "internal redraw inside render() must keep pre-tick meters (not post-tick {after:?})"
            );
            assert_eq!(
                game.hud.needs_trend().histories()[0][0].samples().len(),
                samples_before,
                "internal redraw inside render() must not take a second post-tick sample"
            );
            checked = true;
            break;
        }
        game.render();
    }
    assert!(
        checked,
        "expected a batch to cross at least one integer meter boundary"
    );
}

#[test]
fn prepared_pass_reupdates_when_input_changes_mode_or_selection_before_render() {
    use sims_ui::command::{Mode, Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);
    let first = game.lot.world().selected().expect("selected Sim");
    let second = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first)
        .expect("second household Sim");

    // Prime Live mode so histories have 1 sample.
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert_eq!(game.hud.needs_trend().histories()[0][0].samples().len(), 1);

    // 1. Tick prepares a Live pass, then interactive input switches to Options
    //    before render(). render() must still run update_needs_trend in Options
    //    mode so NeedsTrend::live becomes false, and returning to Live < 1000 ms
    //    later takes the forced sample.
    game.advance_while(100_000, 100_000, |_| true);
    game.set_mode(Mode::Options);
    game.render();
    let samples_in_options = game.hud.needs_trend().histories()[0][0].samples().len();
    game.set_mode(Mode::Live);
    game.advance_while(100_000, 0, |_| true);
    game.render();
    assert_eq!(
        game.hud.needs_trend().histories()[0][0].samples().len(),
        samples_in_options + 1,
        "returning to Live after a single Options frame must trigger the forced sample"
    );

    // 2. Tick prepares a Live pass for `first`, then interactive input selects
    //    `second` before render(). render() must re-point immediately for
    //    `second` rather than deferring to the next frame.
    let samples_before_select = game.hud.needs_trend().histories()[0][0].samples().len();
    game.advance_while(100_000, 100_000, |_| true);
    game.select(second);
    game.render();
    assert_eq!(
        game.hud.needs_trend().histories()[0][0].samples().len(),
        samples_before_select + 1,
        "selection change between prepare and render must run the selection-change update"
    );
    assert!(
        game.hud.controls.meters.is_some(),
        "selection change between prepare and render must publish meters for the new owner"
    );
}

#[test]
fn do_modal_holds_live_needs_update_and_sign_hook_while_non_modal_dialogs_do_not() {
    use sims_ui::command::{Panel as UiPanel, Speed};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_speed(Speed::Normal);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);

    let first = game.lot.world().selected().expect("selected Sim");
    let second = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first)
        .expect("second household Sim");
    // Clear `second`'s zodiac sign (`data[70] = 0`) so selecting `second` makes
    // `second` eligible for `sign_to_save` (`0x51cd3e` -> `0x51cd44`).
    {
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
            p.data[70] = 0;
        }
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        game.lot
            .restore(Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");
    }

    // Prime two passes on `first`: pass 1 points the bars (`0x513aa8`),
    // pass 2 latches the meter integers (`[esi + 0x194]`).
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    let samples_after_prime = game.hud.needs_trend().histories()[0][0].samples().len();
    assert_eq!(samples_after_prime, 2);
    let latched = game.hud.controls.meters.expect("latched meters");

    // Select `second` (whose `data[70] == 0`) right before opening Help Topics
    // without an intervening draw, so `sign_to_save` would fire on the next
    // non-modal Live frame.
    game.select(second);
    assert_eq!(
        game.lot.world().objects[&second]
            .person
            .as_ref()
            .unwrap()
            .data[70],
        0
    );

    // Open Help Topics (`0x4f6b95` -> `0x5dab4b` `DoModal`): `0x4ce390` is
    // skipped, so no new sample is taken even across 20 s of wall clock,
    // `needs_sample_due` / `needs_sample_ready` / `next_blink_us` suppress
    // needs-sample wakeups, and `second`'s unset sign stays 0 across the modal draw.
    assert!(game.open_help().redraw);
    assert!(!game.hud.needs_sample_due(game.clock_us + 20_000_000));
    assert_eq!(
        game.hud.next_blink_us(game.clock_us),
        None,
        "Help Topics DoModal must suppress future needs-sample wakeups"
    );
    game.advance_while(20_000_000, 0, |_| true);
    game.render();
    assert_eq!(
        game.hud.needs_trend().histories()[0][0].samples().len(),
        samples_after_prime,
        "Help Topics DoModal must hold live-panel needs sampling"
    );
    assert!(!game.hud.needs_sample_ready());
    assert_eq!(
        game.lot.world().objects[&second]
            .person
            .as_ref()
            .unwrap()
            .data[70],
        0,
        "sign hook must not write data[70] while DoModal holds 0x4ce390"
    );

    // Closing Help Topics releases the DoModal hold: the first resumed draw
    // both resumes needs sampling and writes `second`'s computed sign.
    assert!(game.close_help().redraw);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert_ne!(
        game.lot.world().objects[&second]
            .person
            .as_ref()
            .unwrap()
            .data[70],
        0,
        "first resumed draw after DoModal must write the eligible person's sign"
    );
    let samples_after_help = game.hud.needs_trend().histories()[0][0].samples().len();
    assert!(
        samples_after_help > samples_after_prime,
        "closing Help Topics must resume live-panel needs sampling"
    );
    // Keep `first` selected to also verify latched meters freeze on the same
    // owner under a UI modal dialog (`DoModal`).
    game.select(first);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    let samples_before_ui_modal = game.hud.needs_trend().histories()[0][0].samples().len();
    let latched_before_ui_modal = game.hud.controls.meters.expect("latched meters");
    assert_eq!(latched.len(), latched_before_ui_modal.len());

    // A UI confirmation modal (`DoModal`) also holds sampling and freezes meters.
    game.show_notice("Test", "Modal notice");
    assert!(game.has_ui_dialog());
    game.advance_while(20_000_000, 0, |_| true);
    game.render();
    assert_eq!(
        game.hud.needs_trend().histories()[0][0].samples().len(),
        samples_before_ui_modal,
        "UI modal dialog must hold live-panel needs sampling"
    );
    assert_eq!(
        game.hud.controls.meters,
        Some(latched_before_ui_modal),
        "latched meters must stay frozen under UI modal DoModal"
    );
    assert!(game.dialog_confirm_key(DialogKey::Escape).redraw);
    assert!(!game.has_ui_dialog());

    // A non-modal simulation dialog (`0x4f6c0e`) does NOT enter `DoModal`,
    // so needs sampling keeps running while it is shown. Reset the 10-slot
    // sample ring so growth is directly observable.
    game.hud.clear_needs_trend();
    let phone = *game
        .lot
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == 0x7F00_0030)
        .expect("open-pack phone object")
        .0;
    let saved = game.lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("world first");
    let mut world = saved.world().clone();
    if let Some(obj) = world.objects.get_mut(&phone) {
        obj.set_flags(1, false);
    }
    world.dialogs.records.push(sims_sim::Dialog {
        caller: phone,
        operands: [0, 0, 2, 0, 0, 1, 0, 0x80],
        status: 1,
    });
    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    game.lot
        .restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert!(
        game.hud.has_non_modal_dialog(),
        "non-modal dialog must be shown"
    );
    assert!(!game.hud.do_modal_held());
    let samples_non_modal_start = game.hud.needs_trend().histories()[0][0].samples().len();
    game.advance_while(2_000_000, 0, |_| true);
    game.render();
    assert!(
        game.hud.needs_trend().histories()[0][0].samples().len() > samples_non_modal_start,
        "non-modal simulation dialog must not hold live-panel needs sampling"
    );
}

#[test]
fn enter_during_edge_scroll_completes_smooth_pan_and_holds_follow() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.set_smooth_camera_pan(true);
    game.hud.controls.options.play.edge_scrolling = true;
    game.render();

    let person = game.lot.world().selected().expect("selected Sim");
    // Enter the top edge band and scroll away from the selected Sim.
    game.hover([400, 2]);
    let start_origin = game.view.camera.origin;
    for _ in 0..8 {
        game.advance_while(32_000, 0, |_| true);
        let _ = game.edge_scroll(32_000);
    }
    let scrolled_origin = game.view.camera.origin;
    assert_ne!(
        scrolled_origin, start_origin,
        "edge scroll must move the camera away before Enter"
    );
    assert_eq!(game.followed(), None);

    // Press Enter (`toggle_follow_selected`) while the pointer stays in the edge band.
    assert!(game.toggle_follow_selected());
    assert_eq!(game.followed(), Some(person));
    assert!(
        game.camera_panning(),
        "Enter must start the 250 ms smooth glide"
    );

    // Halfway through the 250 ms glide (125 ms), edge_scroll must neither
    // cancel camera_pan nor displace the interpolated glide position.
    game.advance_while(125_000, 0, |_| true);
    let mid_glide = game.view.camera.origin;
    assert!(
        game.camera_panning(),
        "glide must still be active at 125 ms"
    );
    assert!(!game.edge_scroll(16_000));
    assert!(
        game.camera_panning(),
        "edge_scroll must not cancel an active smooth glide (0x4d5160 -> 0x4a81cc)"
    );
    assert_eq!(
        game.view.camera.origin, mid_glide,
        "edge_scroll must not displace the active glide origin"
    );
    assert_eq!(game.followed(), Some(person));

    // Finish the 250 ms glide: camera lands on the followed Sim and holds there
    // across subsequent edge-scroll steps while the pointer stays in the band,
    // without keeping display-cadence edge-scroll wakeups running.
    game.advance_while(200_000, 0, |_| true);
    assert!(!game.camera_panning(), "glide completes by 325 ms");
    let followed_origin = game.view.camera.origin;
    assert_ne!(followed_origin, scrolled_origin);
    assert!(
        !game.is_edge_scrolling(false),
        "follow owning an already-entered edge band must suppress edge-scroll wakeups"
    );
    assert!(!game.edge_scroll(32_000));
    game.render();
    assert_eq!(game.followed(), Some(person));
    assert_eq!(
        game.view.camera.origin, followed_origin,
        "per-frame follow (0x4a8a18) must hold the camera on the person during edge scroll"
    );

    // Pressing Enter again toggles follow off; edge-scroll wakeups and movement
    // immediately resume without needing to leave the edge band.
    assert!(game.toggle_follow_selected());
    assert_eq!(game.followed(), None);
    assert!(game.is_edge_scrolling(false));
    assert!(game.edge_scroll(32_000));
    assert_ne!(game.view.camera.origin, followed_origin);

    // Leaving and re-entering the edge band while following must still wake on
    // the first edge entry so `0x4d53f7` ends follow.
    game.end_edge_scroll();
    assert!(game.toggle_follow_selected());
    assert_eq!(game.followed(), Some(person));
    assert!(
        game.is_edge_scrolling(false),
        "fresh edge entry while following must wake so 0x4d53f7 can end follow"
    );
}

#[test]
fn job_gadget_balloon_stays_open_across_selection_change_to_child() {
    use sims_ui::balloon::{Help, JobGadget};
    use sims_ui::command::{Command, Panel as UiPanel};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Job);

    let first = game.lot.world().selected().expect("selected Sim");
    let second = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first)
        .expect("second household Sim");
    // Make `first` an adult and `second` a school-age child (`data[58] = 9`),
    // so selecting `second` hides `cTSWinJobPanel` and shows Report Card.
    let saved = game.lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("world first");
    let mut world = saved.world().clone();
    if let Some(p) = world
        .objects
        .get_mut(&first)
        .and_then(|o| o.person.as_mut())
    {
        p.data[58] = 27;
    }
    if let Some(p) = world
        .objects
        .get_mut(&second)
        .and_then(|o| o.person.as_mut())
    {
        p.data[58] = 9;
    }
    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    game.lot
        .restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");
    game.render();

    // Click the Career gadget on the adult Job panel.
    let career_rect = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::Help(Help::JobGadget(JobGadget::Career))))
        .expect("career gadget on adult job panel")
        .rect;
    assert!(game.press([career_rect.x + 2, career_rect.y + 2]).redraw);
    assert_eq!(
        game.hud.controls.help,
        Some(Help::JobGadget(JobGadget::Career))
    );

    // Switch selection to the child (`0x51c5a6`, `0x51cb81..0x51ccfc`): the
    // adult job subpanel hides, but `cTSWinBalloon` stays open on Panel::Job.
    game.select(second);
    game.render();
    assert_eq!(
        game.hud.controls.help,
        Some(Help::JobGadget(JobGadget::Career)),
        "selection change to child must not dismiss an open job gadget balloon"
    );

    // Switching away from Panel::Job (`0x51d375` -> `0x50fb7f`) closes it.
    let needs_rect = game
        .panel()
        .iter()
        .find(|i| i.command == Some(Command::OpenPanel(UiPanel::Needs)))
        .expect("Needs tab button")
        .rect;
    assert!(game.press([needs_rect.x + 2, needs_rect.y + 2]).redraw);
    assert_eq!(game.hud.controls.help, None);
}

#[test]
fn direct_lot_answer_clears_modal_dialog_hold_before_next_render() {
    use sims_ui::dialog_timer::AUTO_ANSWER_US;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);

    let phone = *game
        .lot
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == 0x7F00_0030)
        .expect("open-pack phone object")
        .0;
    let inject_pair = |game: &mut Game, kind: u8| {
        let saved = game.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        if let Some(obj) = world.objects.get_mut(&phone) {
            obj.set_flags(1, false);
        }
        // Two identical blocking records (`operands[7] = 0`, `status = 0`) so
        // answering the first directly replays into an identical second prompt
        // in the same tick (`Err(StepError::Asking)`), and answering the second
        // finishes the tick (`Ok(update)`).
        for _ in 0..2 {
            world.dialogs.records.push(sims_sim::Dialog {
                caller: phone,
                operands: [0, 0, 2, 0, 0, kind, 0, 0],
                status: 0,
            });
        }
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        game.lot
            .restore(Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");
    };

    // Part 1: identical kind-1 (Yes/No) prompts — direct `Lot::answer` must
    // reset the 40 s auto-answer timer for prompt #2 and drop the hold on exit.
    inject_pair(&mut game, 1);
    assert_eq!(game.run(1), 0, "tick pauses on blocking prompt #1");
    assert!(game.asking().is_some());
    game.render();
    assert!(
        game.dialog().is_some(),
        "modal dialog layout must be cached"
    );
    assert!(game.has_dialog());
    assert!(game.hud.do_modal_held());

    // Advance 10 s while prompt #1 is open.
    game.advance_while(10_000_000, 10_000_000, |_| true);
    assert_eq!(
        game.hud.auto_answer_remaining_us(game.clock_us),
        Some(AUTO_ANSWER_US - 10_000_000)
    );

    // Direct answer #1 -> same-tick replay hits identical prompt #2 with a
    // fresh 40 s timer rather than reusing prompt #1's remaining 30 s.
    game.lot.answer(2).expect("direct lot answer #1");
    assert_eq!(game.run(1), 0, "replayed tick pauses on blocking prompt #2");
    assert!(game.asking().is_some());
    assert!(game.hud.do_modal_held());
    assert_eq!(
        game.hud.auto_answer_remaining_us(game.clock_us),
        Some(AUTO_ANSWER_US),
        "consecutive identical prompt after direct Lot::answer must get a fresh 40 s timer"
    );

    // Direct answer #2 -> tick finishes; stale modal layout and hold clear
    // before the next redraw.
    game.lot.answer(2).expect("direct lot answer #2");
    assert_eq!(game.run(1), 1);
    assert!(game.asking().is_none());
    assert!(
        !game.hud.has_dialog(),
        "stale modal layout must clear on Ok(update) before redraw"
    );
    assert!(
        !game.has_dialog(),
        "Game::has_dialog must clear before redraw after direct Lot::answer"
    );
    assert!(
        !game.hud.do_modal_held(),
        "DoModal hold must clear before redraw after direct Lot::answer"
    );

    // Part 2: identical kind-3 (text-entry) prompts — direct `Lot::answer` must
    // reset typed entry text back to the prompt's initial text before identical
    // prompt #2 opens.
    inject_pair(&mut game, 3);
    assert_eq!(game.run(1), 0, "tick pauses on text-entry prompt #1");
    game.render();
    let initial_entry = game
        .dialog_entry()
        .expect("kind-3 prompt has entry text")
        .to_owned();
    assert_ne!(initial_entry, "draft");
    assert!(game.dialog_paste(Some("draft")));
    assert_eq!(game.dialog_entry(), Some("draft"));

    game.lot.answer(2).expect("direct lot answer text #1");
    assert_eq!(
        game.run(1),
        0,
        "replayed tick pauses on text-entry prompt #2"
    );
    assert_eq!(
        game.dialog_entry(),
        Some(initial_entry.as_str()),
        "consecutive identical text-entry prompt after direct Lot::answer must reset entry text"
    );

    game.lot.answer(2).expect("direct lot answer text #2");
    assert_eq!(game.run(1), 1);
    assert!(!game.hud.has_dialog());
    assert!(!game.has_dialog());
    assert!(!game.hud.do_modal_held());
}

#[test]
fn shell_modal_updates_coop_do_modal_hold_without_intervening_redraw() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, SessionConfig, Transport};
    use sims_ui::command::{Panel as UiPanel, Speed};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
    host.resize([800, 600]);
    peer.resize([800, 600]);
    assert_eq!(host.run(1), 1);
    assert_eq!(peer.run(1), 1);
    host.set_speed(Speed::Normal);
    host.hud.controls.expanded = true;
    host.hud.controls.panel = Some(UiPanel::Needs);

    let mesh = MemoryMesh::new(11);
    let host_tx = mesh.add_node("mem://host-modal");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer-modal");
    let manifest = ManifestDigest([0x5A; 32]);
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

    // Prime live sampling on host with a rendered frame so the pacer is warm.
    host.advance(1_000_000);
    host.render();
    let advance_coop_batch = |host: &mut Game, peer: &mut Game| {
        let before_ticks = host.lot.ticks();
        for _ in 0..60 {
            let _ = mesh.step_n(4);
            let _ = host.advance_while(50_000, 50_000, |_| true);
            let _ = mesh.step_n(4);
            let _ = peer.advance_while(50_000, 50_000, |_| true);
            if host.lot.ticks() > before_ticks {
                break;
            }
        }
        assert!(host.lot.ticks() > before_ticks, "co-op batch must advance");
    };

    // Advance one batch, then advance the presentation clock by 2 s and render
    // once: `draw_needs_trend` ticks the interface clock past the next sample
    // deadline (`needs_sample_ready() == true`) without taking that sample yet.
    advance_coop_batch(&mut host, &mut peer);
    host.advance_while(2_000_000, 0, |_| true);
    host.render();
    assert!(
        host.hud.needs_sample_ready(),
        "next pass must be ready to sample before opening shell modal"
    );
    let samples_before_modal = host.hud.needs_trend().histories()[0][0].samples().len();
    // Open a shell modal with NO intervening render(): the next ready co-op
    // batch must NOT sample under the modal.
    host.set_shell_modal(true);
    assert!(!host.hud.needs_sample_ready());
    advance_coop_batch(&mut host, &mut peer);
    assert_eq!(
        host.hud.needs_trend().histories()[0][0].samples().len(),
        samples_before_modal,
        "set_shell_modal(true) must hold co-op prepare_needs_trend_pass without an intervening redraw"
    );

    // Close the shell modal with NO intervening render(): `needs_sample_ready`
    // immediately flips back to true and the next ready co-op batch samples.
    host.set_shell_modal(false);
    assert!(host.hud.needs_sample_ready());
    advance_coop_batch(&mut host, &mut peer);
    assert!(
        host.hud.needs_trend().histories()[0][0].samples().len() > samples_before_modal,
        "set_shell_modal(false) must resume co-op prepare_needs_trend_pass without an intervening redraw"
    );
}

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

fn find_two_pickable_objects(game: &mut Game) -> ((u16, [i32; 2]), (u16, [i32; 2])) {
    let mut found: Vec<(u16, [i32; 2])> = Vec::new();
    for y in (40..460).step_by(8) {
        for x in (40..760).step_by(8) {
            let pt = [x, y];
            if game.over_panel(pt) {
                continue;
            }
            let Some(id) = game.under(pt) else {
                continue;
            };
            if found.iter().any(|&(seen, _)| seen == id) {
                continue;
            }
            if game
                .lot
                .world()
                .objects
                .get(&id)
                .is_none_or(|o| o.person.is_some())
            {
                continue;
            }
            game.hover(pt);
            if game.pointed() == Some(id) {
                found.push((id, pt));
                if found.len() == 2 {
                    return (found[0], found[1]);
                }
            }
        }
    }
    panic!(
        "expected at least two interactive non-person objects on the open-pack lot, found {}",
        found.len()
    );
}

#[test]
fn right_drag_suppresses_live_hover_picking_and_restores_on_release() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.render();

    let ((obj_a, pt_a), (obj_b, pt_b)) = find_two_pickable_objects(&mut game);
    assert_ne!(obj_a, obj_b);

    // Hover object A and confirm it is listed and highlighted.
    game.hover(pt_a);
    game.render();
    assert_eq!(game.listed().map(|(_, o)| o), Some(obj_a));
    assert_eq!(game.pointed(), Some(obj_a));
    assert!(game.pointed_objects().contains(&obj_a));

    // Start right-click camera drag: clears stale pointer, listing, and highlight.
    assert!(game.can_camera_drag());
    assert!(game.set_camera_dragging(true));
    assert!(game.camera_dragging());
    assert_eq!(game.pointer, None);
    assert_eq!(game.listed(), None);
    assert_eq!(game.pointed(), None);
    assert!(
        !game.hover(pt_a),
        "hover must be ignored while camera dragging"
    );

    // Pan the camera so object B slides directly under the drag-start pixel `pt_a`.
    let delta = [pt_a[0] - pt_b[0], pt_a[1] - pt_b[1]];
    assert!(game.apply(Move::Scroll(delta)));
    game.render();
    assert_eq!(
        game.under(pt_a),
        Some(obj_b),
        "panning must bring object B underneath the drag-start pixel"
    );
    assert_eq!(
        game.listed(),
        None,
        "panning must not list objects sliding under the drag-start pixel"
    );
    assert_eq!(game.pointed(), None);
    assert!(game.pointed_objects().is_empty());
    assert_eq!(game.pointed_person(), None);

    // Release right-click at `pt_a` (now over object B): hover updates cleanly.
    let _ = game.set_camera_dragging(false);
    assert!(!game.camera_dragging());
    assert!(game.hover(pt_a));
    game.render();
    assert_eq!(game.listed().map(|(_, o)| o), Some(obj_b));
    assert_eq!(game.pointed(), Some(obj_b));
    assert!(game.pointed_objects().contains(&obj_b));

    // Ordinary Live-mode cutaway (with no Build cutaway tool active) must also clear
    // `focus.pointer` during right-drag so panning never shifts cutaway under the stale pixel.
    game.apply(Move::Walls(sims_render::Walls::Cutaway));
    game.hover(pt_a);
    game.render();
    assert_eq!(game.drawn_camera.focus.tool, None);
    assert_eq!(game.drawn_camera.focus.pointer, Some(pt_a));

    assert!(game.set_camera_dragging(true));
    assert_eq!(game.view.camera.focus.pointer, None);
    assert!(game.apply(Move::Scroll([-16, 8])));
    game.render();
    assert_eq!(
        game.drawn_camera.focus.pointer, None,
        "Live cutaway must not keep the drag-start pointer while panning"
    );
    let _ = game.set_camera_dragging(false);
    assert!(game.hover(pt_a));
    game.render();
    assert_eq!(game.drawn_camera.focus.pointer, Some(pt_a));
}

#[test]
fn right_drag_release_before_redraw_never_picks_stale_object_in_live_or_buy() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.render();

    let ((obj_a, pt_a), (obj_b, pt_b)) = find_two_pickable_objects(&mut game);
    assert_ne!(obj_a, obj_b);
    let delta = [pt_a[0] - pt_b[0], pt_a[1] - pt_b[1]];

    // Live mode: move -> release BEFORE render must not pick or list the stale object A,
    // and an immediate left click before redraw must not open object A's pie menu.
    game.hover(pt_a);
    game.render();
    assert_eq!(game.listed().map(|(_, o)| o), Some(obj_a));
    assert_eq!(game.pointed(), Some(obj_a));

    assert!(game.set_camera_dragging(true));
    assert!(game.apply(Move::Scroll(delta)));
    assert!(
        game.pick_buffers_stale(),
        "scrolling without drawing must mark hit buffers stale"
    );
    let _ = game.set_camera_dragging(false);
    assert!(
        game.hover(pt_a),
        "releasing onto the lot with stale buffers must request a redraw"
    );
    assert_eq!(
        game.listed(),
        None,
        "releasing before redraw must not run check trees against the stale hit buffer"
    );
    assert_eq!(game.pointed(), None);
    let pre_draw_click = game.press(pt_a);
    assert!(pre_draw_click.redraw);
    assert!(
        game.menu().is_none(),
        "left-clicking before redraw must not open a pie menu on the pre-pan object"
    );

    // Once rendered, the fresh hit buffers pick and highlight the true target (object B).
    game.render();
    assert!(!game.pick_buffers_stale());
    assert_eq!(game.listed().map(|(_, o)| o), Some(obj_b));
    assert_eq!(game.pointed(), Some(obj_b));
    assert!(game.pointed_objects().contains(&obj_b));

    // Empty-hand Buy mode: move -> release BEFORE render must not highlight or pick up stale object B.
    game.set_mode(Mode::Buy);
    game.render();
    game.hover(pt_a);
    game.render();
    assert_eq!(game.pointed(), Some(obj_b));

    assert!(game.set_camera_dragging(true));
    assert!(game.apply(Move::Scroll([-delta[0], -delta[1]])));
    assert!(game.pick_buffers_stale());
    let _ = game.set_camera_dragging(false);
    assert!(game.hover(pt_a));
    assert_eq!(
        game.pointed(),
        None,
        "empty-hand Buy must not highlight the stale object before the final pan draws"
    );
    let pre_draw_buy_press = game.press(pt_a);
    assert!(pre_draw_buy_press.redraw);
    assert!(
        game.buy_cursor().is_none(),
        "empty-hand Buy press before redraw must not pick up the pre-pan object"
    );

    game.render();
    assert_eq!(game.pointed(), Some(obj_a));
    assert!(game.pointed_objects().contains(&obj_a));

    // Build Hand mode: right-drag pan -> release before redraw must also block stale Hand pickup.
    game.set_mode(Mode::Build);
    game.select_build_tool(BuildTool::Hand);
    game.render();
    let _ = game.set_camera_dragging(true);
    assert!(game.apply(Move::Scroll(delta)));
    let _ = game.set_camera_dragging(false);
    assert!(game.pick_buffers_stale());
    let pre_draw_build_press = game.press(pt_a);
    assert!(pre_draw_build_press.redraw);
    assert!(
        game.buy_cursor().is_none(),
        "Build Hand press before redraw must not pick up the pre-pan object"
    );

    // Wall-mode change during a drag (same camera origin) and same-camera restore must both
    // mark hit buffers stale until the next draw.
    game.set_mode(Mode::Live);
    game.apply(Move::Walls(sims_render::Walls::Up));
    game.render();
    assert!(!game.pick_buffers_stale());
    let _ = game.set_camera_dragging(true);
    assert!(game.camera_dragging());
    assert!(game.apply(Move::Walls(sims_render::Walls::Down)));
    assert!(
        game.pick_buffers_stale(),
        "wall-mode change must mark hit buffers stale even when camera origin is unchanged"
    );
    let _ = game.set_camera_dragging(false);
    assert!(game.hover(pt_a));
    assert_eq!(game.listed(), None);
    game.render();
    assert!(!game.pick_buffers_stale());

    let saved = game.save().expect("save open-pack lot");
    game.restore(saved).expect("same-camera restore");
    assert!(
        game.pick_buffers_stale(),
        "same-camera restore must mark hit buffers stale until the restored lot draws"
    );
    assert!(game.hover(pt_a));
    assert_eq!(game.listed(), None);
    let _ = game.press(pt_a);
    assert!(game.menu().is_none());
    game.render();
    assert!(!game.pick_buffers_stale());
}

#[test]
fn right_drag_suppresses_buy_hover_and_cutaway_without_dropping_held_item() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.render();

    let ((obj_a, pt_a), (obj_b, pt_b)) = find_two_pickable_objects(&mut game);

    game.set_mode(Mode::Buy);
    game.apply(Move::Walls(sims_render::Walls::Cutaway));
    game.render();

    // Empty-hand Buy hover over object A highlights it.
    game.hover(pt_a);
    game.render();
    assert_eq!(game.pointed(), Some(obj_a));
    assert!(game.pointed_objects().contains(&obj_a));

    // Starting camera drag suppresses Buy hover.
    assert!(game.set_camera_dragging(true));
    assert_eq!(game.pointed(), None);

    // Pan so object B slides under `pt_a` and render: object B must stay unhighlighted.
    let delta = [pt_a[0] - pt_b[0], pt_a[1] - pt_b[1]];
    assert!(game.apply(Move::Scroll(delta)));
    game.render();
    assert_eq!(game.under(pt_a), Some(obj_b));
    assert_eq!(game.pointed(), None);
    assert!(game.pointed_objects().is_empty());

    // End drag and hover at `pt_a`: object B highlights cleanly.
    let _ = game.set_camera_dragging(false);
    assert!(game.hover(pt_a));
    game.render();
    assert_eq!(game.pointed(), Some(obj_b));
    assert!(game.pointed_objects().contains(&obj_b));

    // Arm an affordable catalog object through the normal Buy catalog command path.
    let funds = sims_vm::available_funds(game.lot.world());
    let buy_guid = {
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
    let _ = game.command(Command::BuyItem(buy_guid), None);
    assert_eq!(game.buy_selected(), Some(buy_guid));
    assert!(!game.buy_in_house);
    assert!(game.hover(pt_a));
    let held_id = game
        .buy_cursor()
        .expect("hovering the house with a catalog item selected starts buy_cursor")
        .held;
    assert!(game.buy_in_house);
    assert!(game.can_camera_drag());

    // Right-dragging while carrying a Buy item must keep `buy_cursor` intact (not hidden/recreated).
    assert!(game.set_camera_dragging(true));
    assert_eq!(game.buy_cursor().map(|c| c.held), Some(held_id));
    assert!(game.buy_in_house);
    assert!(game.apply(Move::Scroll([20, 12])));
    game.render();
    assert_eq!(game.buy_cursor().map(|c| c.held), Some(held_id));
    assert!(game.buy_in_house);

    let _ = game.set_camera_dragging(false);
    assert!(game.hover(pt_a));
    assert_eq!(
        game.buy_cursor().map(|c| c.held),
        Some(held_id),
        "releasing right-drag must preserve the same held Buy object without recreating it"
    );

    // Build mode with Terrain tool: right-drag clears hover overlay, ignores Shift/Ctrl
    // hover refreshes while dragging, and restores overlay on release.
    let _ = game.cancel_buy();
    game.set_mode(Mode::Build);
    game.select_build_tool(BuildTool::Terrain);
    game.hover(pt_a);
    game.render();
    assert!(
        game.terrain_hover_overlay.is_some(),
        "hovering the lot with Terrain tool must show the terrain hover overlay"
    );
    assert!(game.set_camera_dragging(true));
    assert!(
        game.terrain_hover_overlay.is_none(),
        "starting camera drag must clear transient Build hover overlays"
    );
    game.set_shift(true);
    game.set_ctrl(true);
    assert!(
        game.terrain_hover_overlay.is_none(),
        "Shift/Ctrl changes while dragging must not refresh Build hover overlays"
    );
    game.set_shift(false);
    game.set_ctrl(false);
    let _ = game.set_camera_dragging(false);
    assert!(game.hover(pt_a));
    assert!(game.terrain_hover_overlay.is_some());

    // Build mode with Wallpaper cutaway tool: right-drag suppresses `focus.pointer`.
    game.select_build_tool(BuildTool::Wallpaper);
    game.hover(pt_a);
    game.render();
    assert_eq!(
        game.drawn_camera.focus.tool,
        Some(sims_render::Tool::Wallpaper)
    );
    assert_eq!(game.drawn_camera.focus.pointer, Some(pt_a));

    assert!(game.set_camera_dragging(true));
    assert_eq!(game.view.camera.focus.pointer, None);
    assert!(game.apply(Move::Scroll([-16, 8])));
    game.render();
    assert_eq!(game.drawn_camera.focus.pointer, None);

    let _ = game.set_camera_dragging(false);
    assert!(game.hover(pt_a));
    game.render();
    assert_eq!(game.drawn_camera.focus.pointer, Some(pt_a));
}

#[test]
fn right_drag_preserves_open_pie_menu_and_help_balloon_while_clearing_hud_hover() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.hud.controls.panel = Some(sims_ui::command::Panel::Personality);
    game.render();

    // Open a Live help balloon and hover a button inside the live subpanel so hover keeps it open.
    let sign_rect = game
        .panel()
        .iter()
        .find(|i| {
            matches!(
                i.command,
                Some(Command::Help(sims_ui::balloon::Help::Sign(_)))
            )
        })
        .expect("zodiac sign button in Personality panel")
        .rect;
    let btn_pt = [sign_rect.x + 2, sign_rect.y + 2];
    game.hud.controls.help = Some(sims_ui::balloon::Help::Sign(1));
    game.hover(btn_pt);
    game.take_sounds();
    assert_eq!(game.hud.controls.pointer, Some(btn_pt));
    assert_eq!(
        game.hud.controls.help,
        Some(sims_ui::balloon::Help::Sign(1))
    );

    // Starting camera drag clears HUD hover without dismissing the open balloon or playing whoosh.
    assert!(game.set_camera_dragging(true));
    assert_eq!(game.hud.controls.pointer, None);
    assert_eq!(
        game.hud.controls.help,
        Some(sims_ui::balloon::Help::Sign(1)),
        "right-drag must not dismiss an open help balloon"
    );
    assert!(
        !game
            .take_sounds()
            .iter()
            .any(|s| matches!(s, SoundEvent::Play { name, .. } if name == crate::hud::WHOOSH)),
        "clearing HUD hover on right-drag must not play UI_whoosh"
    );
    let _ = game.set_camera_dragging(false);

    // Open pie menu safety: `can_camera_drag` is false, and even direct `set_camera_dragging(true)`
    // leaves the open pie menu and its pointed object intact.
    let person = game.lot.world().selected().expect("selected starter Sim");
    let target = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != person)
        .expect("other starter Sim");
    let entries = vec![menu::Entry {
        menu: 0,
        label: "Talk".into(),
        action: None,
    }];
    game.hud.menu = Some(Menu::new(
        person,
        target,
        entries,
        [400, 200],
        &game.hud.art,
        game.view.size,
    ));
    assert!(!game.can_camera_drag());
    let _ = game.set_camera_dragging(true);
    assert!(game.hud.menu.is_some());
    assert_eq!(game.pointed_person(), Some(target));
}

#[test]
fn camera_drag_cancellation_leaves_no_stale_pointer_and_blocks_active_edge_scroll() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.hud.controls.options.play.edge_scrolling = true;
    game.render();

    // Baseline: pointer inside the 32-pixel left edge-scroll band actively scrolls the camera.
    let edge_pt = [4, 200];
    game.hover(edge_pt);
    assert!(
        game.is_edge_scrolling(false),
        "baseline must prove edge scrolling is active before right-drag starts"
    );
    let origin_before = game.view.camera.origin;
    let _ = game.edge_scroll(100_000);
    assert!(
        game.edge_scroll(200_000),
        "baseline active edge scroll must move the camera"
    );
    assert_ne!(game.view.camera.origin, origin_before);

    // Starting right-click camera drag suppresses the active edge scroll immediately.
    let origin_at_drag_start = game.view.camera.origin;
    let _ = game.set_camera_dragging(true);
    assert!(game.camera_dragging());
    assert!(!game.is_edge_scrolling(false));
    assert!(!game.edge_scroll(300_000));
    assert_eq!(game.view.camera.origin, origin_at_drag_start);

    // Modal opening mid-drag blocks camera drag; cancelling drag without a follow-up hover
    // must leave `pointer == None` so the stale drag-start pixel is never resurrected.
    game.show_notice("Notice", "Modal opened mid-drag");
    assert!(!game.can_camera_drag());
    let _ = game.set_camera_dragging(false);
    assert!(!game.camera_dragging());
    assert_eq!(game.pointer, None);
    let _ = game.dialog_confirm_key(crate::hud::DialogKey::Enter);
    game.render();
    assert_eq!(game.pointer, None);
    assert_eq!(game.pointed(), None);
    assert_eq!(game.listed(), None);

    // Restoring a lot while dragging resets `camera_dragging`.
    let saved = game.save().expect("save open-pack lot");
    let _ = game.set_camera_dragging(true);
    assert!(game.camera_dragging());
    game.restore(saved).expect("restore open-pack lot");
    assert!(!game.camera_dragging());
}

#[test]
fn coop_overlay_and_hud_captures_block_lot_hover_and_camera_drag() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.render();

    let ((obj_a, pt_a), _) = find_two_pickable_objects(&mut game);
    game.hover(pt_a);
    game.render();
    assert_eq!(game.listed().map(|(_, o)| o), Some(obj_a));
    assert_eq!(game.pointed(), Some(obj_a));

    // Place a co-op overlay button directly over `pt_a` (above `obj_a`).
    let overlay_rect = sims_ui::frame::Rect::new(pt_a[0] - 10, pt_a[1] - 10, 24, 24);
    game.coop_overlay_buttons.lobby_rect = Some(overlay_rect);

    // Releasing a right-drag onto the co-op overlay button must not list or highlight `obj_a`
    // (hit buffers are already fresh from the prior render).
    assert!(game.set_camera_dragging(true));
    let _ = game.set_camera_dragging(false);
    let _ = game.hover(pt_a);
    assert_eq!(
        game.listed(),
        None,
        "hover/release over a co-op overlay button must not list the object behind it"
    );
    assert_eq!(game.pointed(), None);
    assert!(!game.follow());
    assert_eq!(game.listed(), None);

    // Empty-hand Buy and held-item Buy over the co-op overlay must also stay gated.
    game.set_mode(Mode::Buy);
    game.render();
    game.coop_overlay_buttons.lobby_rect = Some(overlay_rect);
    let _ = game.hover(pt_a);
    assert_eq!(game.pointed(), None);
    let funds = sims_vm::available_funds(game.lot.world());
    let buy_guid = {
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
    let _ = game.command(Command::BuyItem(buy_guid), None);
    let _ = game.hover(pt_a);
    assert!(
        !game.buy_in_house,
        "hover/release over a co-op overlay button must not place a Buy preview behind it"
    );
    let _ = game.cancel_buy();
    game.set_mode(Mode::Live);
    game.coop_overlay_buttons.lobby_rect = Some(overlay_rect);

    // Pressing the co-op overlay button captures the pointer and blocks camera drag.
    let _ = game.press(pt_a);
    assert!(!game.can_camera_drag());
    let _ = game.release_outside();
    game.coop_overlay_buttons.clear_rects();
    assert!(game.can_camera_drag());

    // Held Camera-strip press blocks camera drag, and `Hud::clear_hover()` preserves capture.
    game.toggle_camera_strip();
    game.render();
    let cam_strip = sims_ui::camera::CameraPanel::strip_rect([800, 600]);
    let cam_layout = sims_ui::camera::CameraLayout::compute(
        cam_strip,
        &sims_ui::camera::CameraState::default(),
        &sims_ui::camera::CameraStrings::default(),
        &game.hud.art,
    );
    let cam_rect = cam_layout
        .button(sims_ui::camera::CameraButton::Large)
        .expect("Camera strip Large button")
        .rect;
    let cam_btn_pt = [cam_rect.x + 2, cam_rect.y + 2];
    let _ = game.press(cam_btn_pt);
    assert!(
        game.hud.has_pointer_capture(),
        "pressing a Camera-strip button must capture the pointer"
    );
    assert!(!game.can_camera_drag());
    let _ = game.hud.clear_hover();
    assert!(
        game.hud.has_pointer_capture(),
        "Hud::clear_hover must preserve an active Camera-strip button press"
    );
    let _ = game.release_outside();
    game.close_camera_strip();
    assert!(game.can_camera_drag());
}

#[test]
fn modal_hover_returns_true_when_coop_overlay_button_hover_changes() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    game.open_coop_lobby(None);
    // Expose a co-op overlay button outside the centered lobby dialog.
    let overlay_rect = sims_ui::frame::Rect::new(10, 10, 80, 24);
    game.coop_overlay_buttons.lobby_rect = Some(overlay_rect);
    let empty_a = [5, 5];
    let empty_b = [6, 5];
    let on_overlay = [20, 20];

    // Prime lobby hover at empty space, then confirm moving within empty space
    // returns false (no redundant redraw).
    let _ = game.hover(empty_a);
    assert!(!game.hover(empty_b));
    // Moving onto the exposed co-op overlay button must return true even though
    // the lobby dialog hit stays `None`.
    assert!(
        game.hover(on_overlay),
        "entering an exposed co-op overlay button with lobby open must request redraw"
    );
    // Staying on the same overlay button returns false; leaving back to empty
    // space must return true again.
    assert!(!game.hover([22, 20]));
    assert!(
        game.hover(empty_a),
        "leaving an exposed co-op overlay button with lobby open must request redraw"
    );
}

#[test]
fn moving_sprites_render_after_3d_people_and_censor_pass() {
    use sims_vm::{HeadlineIcon, UiEffectEvent};

    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let install = sims_content::Install::detect(&root).expect("detect install");
    let user_dir = install.file("UserData").expect("user data");
    let neighborhood = sims_content::Neighborhood::open(&user_dir).expect("neighborhood");
    let houses = neighborhood.houses().expect("neighborhood houses");
    let house = houses
        .iter()
        .find(|&(&num, _)| neighborhood.family_in(num).is_some())
        .map(|(_, path)| path.clone())
        .expect("an occupied neighborhood house");

    fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        f(&mut world);
        game.lot.restore(saved.with_world(world)).expect("restore");
    }

    let mut game = Game::open(&Options {
        install: root,
        house,
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("open");
    assert!(!game.open_pack_mode, "must exercise the 3D people pipeline");
    game.resize([800, 600]);
    game.set_mode(Mode::Live);
    let _ = game.apply(Move::ZoomIn);
    let _ = game.apply(Move::ZoomIn);
    let _ = game.run(40);

    let person = game.lot.world().selected().expect("selected Sim");
    if let Some(pos) = game.lot.world().objects.get(&person).map(|o| o.position) {
        game.view.camera.origin = [0, 0];
        let screen = sims_render::object_screen(&game.view.camera, &game.lot_shape, pos);
        game.view.camera.origin = [400 - screen[0], 300 - screen[1]];
    }

    // 1. Baseline 3D render without censor or moving sprites.
    let baseline = game.render().clone();
    let person_bounds = game
        .people_ids
        .bounds_of(person)
        .expect("3D person must draw into people_ids");
    let base_person_id_pixels: usize = (person_bounds[1]..person_bounds[3])
        .flat_map(|y| (person_bounds[0]..person_bounds[2]).map(move |x| (x, y)))
        .filter(|&(x, y)| game.people_ids.id_at(x, y) == Some(person))
        .count();
    assert!(base_person_id_pixels > 0);

    // Pick a real non-person visible object not currently overlapping the person
    // so we can place it in the person's hand slot (`slots[1]`).
    let held_id = game
        .lot
        .world()
        .objects
        .iter()
        .find_map(|(&id, obj)| {
            if id == person || obj.person.is_some() {
                return None;
            }
            let rect = baseline.drawn(id)?;
            if rect[0] < person_bounds[2]
                && rect[2] > person_bounds[0]
                && rect[1] < person_bounds[3]
                && rect[3] > person_bounds[1]
            {
                return None;
            }
            Some(id)
        })
        .expect("non-person visible object to hold");

    // 2. Enable all censor boxes (`data[30] = 0x80` -> mask `0x7f`) without
    // moving sprites yet.
    patch_world(&mut game, |world| {
        let p = world
            .objects
            .get_mut(&person)
            .and_then(|o| o.person.as_mut())
            .expect("person");
        if p.data.len() <= 30 {
            p.data.resize(31, 0);
        }
        p.data[30] = 0x80;
    });
    game.restore_generation += 1;
    let censored_only = game.render().clone();
    assert_ne!(
        censored_only.color, baseline.color,
        "censor mosaic must render over the censored 3D person"
    );

    // 3. Independently verify headline output without moving any lot object.
    game.keep_ui_effects(vec![UiEffectEvent::Headline {
        target: person,
        backdrop: 100,
        icon: HeadlineIcon::Sprite(805),
        overlay: 0,
        always_visible: true,
        frames: 1,
        frame: 0,
        step: 1,
    }]);
    let censored_and_headline = game.render().clone();
    assert_ne!(
        censored_and_headline.color, censored_only.color,
        "person headline must composite in the post-censor moving 2D sprite pass"
    );
    game.hud.clear_overheads();

    // 4. Place `held_id` into the person's hand slot (`slots[1]`) so the
    // post-censor moving 2D sprite pass (`0x4b3532` -> `0x4aa1d7`) draws it
    // over both the 3D person and the censor mosaic.
    patch_world(&mut game, |world| {
        let p_obj = world.objects.get_mut(&person).expect("person obj");
        if p_obj.slots.len() <= 1 {
            p_obj.slots.resize(
                2,
                sims_formats::saved_objects::Slot {
                    unknown: 0,
                    object: 0,
                },
            );
        }
        p_obj.slots[1].object = held_id as i16;
        let held = world.objects.get_mut(&held_id).expect("held obj");
        if held.data.len() <= 3 {
            held.data.resize(4, 0);
        }
        held.data[2] = person as i16;
        held.data[3] = 1;
    });

    // 4a. Full-view redraw (`0x4a8de6`: `!last_restore_was_partial()`): the
    // moving 2D sprite pass (`0x4a94ab` -> `0x4aa1d7`) runs BEFORE the censor
    // mosaic (`0x4a8e42` -> `0x4a8e6c`), so censor depth-tests against
    // `lot_depth` updated with closer moving-sprite depth and averages any
    // moving-sprite pixels behind the censor plane into its 8x8 blocks.
    game.restore_generation += 1;
    let censored_and_held_full = game.render().clone();
    assert!(
        !game.lot_cache.last_restore_was_partial(),
        "first render after world patch must take the full-view redraw path (`0x4a8de6`)"
    );
    let held_rect = censored_and_held_full
        .drawn(held_id)
        .expect("held object must be drawn by the moving 2D sprite pass");
    assert!(
        game.people_ids.bounds_of(held_id).is_none(),
        "people_ids must be captured before moving 2D sprites draw so held sprites never pollute people_ids"
    );
    let post_person_id_pixels: usize = (person_bounds[1]..person_bounds[3])
        .flat_map(|y| (person_bounds[0]..person_bounds[2]).map(move |x| (x, y)))
        .filter(|&(x, y)| game.people_ids.id_at(x, y) == Some(person))
        .count();
    assert_eq!(
        post_person_id_pixels, base_person_id_pixels,
        "moving 2D sprites must not occlude or overwrite 3D person pixels before people_ids capture"
    );

    // 4b. Dirty-rect redraw (`0x4b3489`: `last_restore_was_partial()`): with no
    // static lot change, bumping `restore_generation` re-enters the partial
    // dirty-rect path where censor (`0x4b3510`) runs BEFORE moving 2D sprites
    // (`0x4b3532`), so drawing `held_id` onto the post-censor `censored_only`
    // canvas must match `censored_and_held_dirty` pixel for pixel on overlap.
    game.restore_generation += 1;
    let censored_and_held_dirty = game.render().clone();
    assert!(
        game.lot_cache.last_restore_was_partial(),
        "second render with unchanged static lot must take the dirty-rect redraw path (`0x4b3489`)"
    );
    let attach = game
        .held_attach()
        .get(&person)
        .copied()
        .expect("person attach points");
    let mut expected_post_censor = censored_only.clone();
    let render_options = game.render_options();
    let world = game.lot.world();
    let _ = sims_render::draw_held_by_highlighted(
        world,
        &game.lot_shape,
        &mut game.assets,
        &game.view.camera,
        render_options,
        person,
        attach,
        &std::collections::BTreeSet::new(),
        &sims_render::Highlights::default(),
        &mut expected_post_censor,
    );
    let width = censored_and_held_dirty.width;
    let mut overlap_pixels = 0usize;
    let mut full_vs_dirty_diffs = 0usize;
    for y in held_rect[1].max(0)..held_rect[3].min(censored_and_held_dirty.height as i32) {
        for x in held_rect[0].max(0)..held_rect[2].min(width as i32) {
            if censored_and_held_dirty.id_at(x, y) != Some(held_id) {
                continue;
            }
            let idx = y as usize * width + x as usize;
            if censored_only.color[idx] != baseline.color[idx] {
                overlap_pixels += 1;
                assert_eq!(
                    censored_and_held_dirty.color[idx], expected_post_censor.color[idx],
                    "dirty-rect held sprite pixel ({x}, {y}) overlapping the censor mosaic must render after censor (`0x4b3510` -> `0x4b3532`)"
                );
                if censored_and_held_full.color[idx] != censored_and_held_dirty.color[idx] {
                    full_vs_dirty_diffs += 1;
                }
            }
        }
    }
    assert!(
        overlap_pixels > 0,
        "held object in slots[1] must overlap at least one censored pixel to verify censor-vs-moving-sprite order"
    );
    // In full-view redraws (`0x4a8de6`), censor averages and writes over the
    // canvas after moving 2D sprites (`0x4a94ab` -> `0x4a8e6c`), producing
    // distinct mosaic pixels inside the held-sprite overlap region.
    assert!(
        full_vs_dirty_diffs > 0,
        "full-view (`0x4a8de6`) and dirty-rect (`0x4b3489`) censor orders must produce distinct pixels inside the held-sprite overlap region"
    );
}

#[test]
fn full_view_censor_depth_shadow_mosaics_visible_sim_pixels_and_preserves_foreground_sprites() {
    use sims_render::{Camera, Canvas, Censored, Walls, Zoom, pack_rgb, unpack_rgb};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    let lot = &game.lot_shape;
    let pos = [10 * 16 + 8, 10 * 16 + 8, 1];
    let base_cam = Camera {
        zoom: Zoom::Near,
        rotation: 0,
        level: 1,
        origin: [0, 0],
        walls: Walls::Up,
        focus: sims_render::Focus::default(),
    };
    let screen0 = sims_render::object_screen(&base_cam, lot, pos);
    let camera = Camera {
        origin: [32 - screen0[0], 32 - screen0[1]],
        ..base_cam
    };
    let w = 64usize;
    let h = 64usize;
    let n = w * h;

    // Static lot sits far behind the Sim (`EMPTY_DEPTH - 10`).
    let far_lot = sims_render::EMPTY_DEPTH - 10;
    let lot_depth = vec![far_lot; n];

    // At tile (10, 10) near zoom, the Sim's censor plane depth sits well inside
    // `(100, far_lot - 20)`, so `mesh_depth = 5 < fg_depth = 10 < behind_mesh_fg = 20`
    // are all in front of the censor plane (`<= plane_depth`), while
    // `bg_depth = far_lot - 5` is strictly behind (`> plane_depth`).
    let cy = 32usize;
    let mesh_depth = 5u16;
    let fg_depth = 10u16;
    let behind_mesh_fg = 20u16;
    let bg_depth = far_lot - 5;

    let idx_untouched = cy * w + 32; // untouched 3D person pixel
    let idx_fg_closer = cy * w + 33; // winning moving sprite in front of censor plane
    let idx_behind_mesh_fg = cy * w + 34; // mesh < sprite <= censor_plane < static_lot (Sim pixel stays visible!)
    let idx_color_only = cy * w + 35; // kind-7 color-only draw over 3D person
    let idx_bg_sprite = cy * w + 36; // moving sprite behind censor plane
    let idx_fg_equal = cy * w + 37; // winning equal-depth identical-color foreground sprite

    let person_px = pack_rgb([10, 20, 30]);
    let fg_closer_px = pack_rgb([240, 20, 20]);
    let color_only_px = pack_rgb([240, 240, 20]);
    let bg_sprite_px = pack_rgb([20, 20, 240]);

    let mut canvas = Canvas::new(w, h, [10, 20, 30]);
    canvas.depth.fill(far_lot);
    // Simulate 3D person mesh depth on untouched, behind-mesh-sprite, equal-depth, and color-only pixels.
    canvas.depth[idx_untouched] = mesh_depth;
    canvas.depth[idx_behind_mesh_fg] = mesh_depth;
    canvas.depth[idx_color_only] = mesh_depth;
    canvas.depth[idx_fg_equal] = fg_depth;
    canvas.color[idx_color_only] = color_only_px; // color-only draw: no censor depth write

    canvas.begin_censor_depth_tracking(&lot_depth);
    let dot = |rgb: [u8; 3]| sims_render::Image {
        width: 1,
        height: 1,
        rgba: vec![rgb[0], rgb[1], rgb[2], 255],
        depth: None,
    };
    canvas.draw(&dot([240, 20, 20]), [33, cy as i32], false, |_, _, _| {
        i32::from(fg_depth)
    });
    canvas.draw(&dot([20, 240, 20]), [34, cy as i32], false, |_, _, _| {
        i32::from(behind_mesh_fg)
    });
    canvas.draw(&dot([20, 20, 240]), [36, cy as i32], false, |_, _, _| {
        i32::from(bg_depth)
    });
    canvas.draw(&dot([10, 20, 30]), [37, cy as i32], false, |_, _, _| {
        i32::from(fg_depth)
    });

    let shadow_depth = canvas.take_censor_depth().expect("censor depth");
    assert_eq!(
        shadow_depth[idx_untouched], far_lot,
        "untouched 3D person pixel must stay at static lot depth so censor mosaics it"
    );
    assert_eq!(
        shadow_depth[idx_color_only], far_lot,
        "color-only draw over a 3D person must not promote 3D person depth into censor depth"
    );
    assert_eq!(
        shadow_depth[idx_fg_closer], fg_depth,
        "winning foreground moving sprite must update shadow censor depth"
    );
    assert_eq!(
        shadow_depth[idx_fg_equal], fg_depth,
        "winning equal-depth identical-color foreground sprite must update shadow censor depth"
    );
    assert_eq!(
        shadow_depth[idx_behind_mesh_fg], far_lot,
        "occluded sprite ordered mesh < sprite <= censor_plane must leave shadow censor depth at static lot so the visible Sim pixel is mosaicked"
    );
    assert_eq!(
        canvas.color[idx_behind_mesh_fg], person_px,
        "3D mesh color in front of behind-mesh sprite must stay intact on main canvas before censoring"
    );
    assert_eq!(
        shadow_depth[idx_bg_sprite], bg_depth,
        "background moving sprite must record its sprite depth"
    );

    let censored = [Censored {
        id: 10,
        bounds: Some([28.0, 28.0, 40.0, 40.0]),
        position: [pos[0] as f32, pos[1] as f32, 0.0],
        level: 1,
    }];
    let mut rects = Vec::new();
    sims_render::draw_censor(
        lot,
        &camera,
        (w as u32, h as u32),
        &censored,
        &shadow_depth,
        || 8, // zero noise (`(8 & 15) - 8 == 0`)
        &mut canvas,
        &mut rects,
    );

    assert_eq!(
        unpack_rgb(canvas.color[idx_fg_closer]),
        unpack_rgb(fg_closer_px),
        "strictly-closer foreground moving sprite must remain unmosaicked"
    );
    assert_eq!(
        unpack_rgb(canvas.color[idx_fg_equal]),
        unpack_rgb(person_px),
        "winning equal-depth identical-color foreground sprite must remain unmosaicked"
    );
    assert_ne!(
        unpack_rgb(canvas.color[idx_behind_mesh_fg]),
        unpack_rgb(person_px),
        "visible Sim pixel in front of an occluded sprite must be mosaicked, never left uncensored"
    );
    assert_ne!(
        unpack_rgb(canvas.color[idx_color_only]),
        unpack_rgb(color_only_px),
        "color-only draw over a 3D person must be averaged into the mosaic rather than excluded by 3D person depth"
    );
    assert_ne!(
        unpack_rgb(canvas.color[idx_bg_sprite]),
        unpack_rgb(bg_sprite_px),
        "moving sprite strictly behind the censor plane must be averaged into the mosaic"
    );
}

#[test]
fn expanding_collapsed_job_strip_during_modal_preserves_fame_data() {
    use sims_ui::command::Panel as UiPanel;
    use sims_ui::household::Fame;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    let mut world = game.lot.world().clone();
    let selected_id = world.selected().expect("selected person");
    let guid = world.objects[&selected_id].guid;
    let obj = world.objects.get_mut(&selected_id).expect("selected obj");
    let person = obj.person.as_mut().expect("person");
    if person.data.len() <= 81 {
        person.data.resize(82, 0);
    }
    // No regular career (`data[56] == 0`), positive Fame score (`data[80] > 0`),
    // and Fame rank 2 (`data[81] == 2`).
    person.data[56] = 0;
    person.data[80] = 50;
    person.data[81] = 2;
    if let Some(n) = world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|n| n.guid == guid)
    {
        if n.data.len() <= 81 {
            n.data.resize(82, 0);
        }
        n.data[56] = 0;
        n.data[80] = 50;
        n.data[81] = 2;
    }

    let mut panel_strings = vec!["Fame".to_owned()];
    panel_strings.extend((0..=10).map(|i| format!("Rank {i}")));
    panel_strings.push("Need %s stars".to_owned());
    let friend_needed: Vec<String> = (0..=10).map(|i| (i * 2).to_string()).collect();
    let score_needed: Vec<String> = (0..=10).map(|i| (i * 100).to_string()).collect();
    let skills_needed: Vec<String> = (0..=10).map(|_| "0,2,0,3,0,0".to_owned()).collect();
    game.hud.set_superstar_fame_for_test(Fame::from_tables(
        &panel_strings,
        &friend_needed,
        &score_needed,
        &skills_needed,
    ));
    game.hud.controls.mode = Mode::Live;
    game.hud.controls.panel = Some(UiPanel::Job);
    game.hud.controls.expanded = false;

    // 1. Draw with collapsed Job strip so `last_live_snapshot` is captured.
    let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    game.hud.draw_for_lot_at_with_selection(
        &world,
        true,
        None,
        sims_ui::options::LotVisibility::default(),
        &game.assets,
        &game.view,
        &game.pace,
        None,
        None,
        0,
        None,
        &mut canvas,
    );

    // 2. Hold modal (as an open pie menu does), expand the strip (F10), and redraw.
    game.hud.set_external_modal(true);
    game.hud.controls.expanded = true;
    game.hud.draw_for_lot_at_with_selection(
        &world,
        true,
        None,
        sims_ui::options::LotVisibility::default(),
        &game.assets,
        &game.view,
        &game.pace,
        None,
        None,
        0,
        None,
        &mut canvas,
    );

    let fame_item = game
        .hud
        .items()
        .iter()
        .find_map(|item| match &item.kind {
            sims_ui::hud::Kind::Fame {
                fame_title,
                needs,
                friends_text,
                ..
            } => Some((fame_title.as_str(), *needs, friends_text.as_str())),
            _ => None,
        })
        .expect("expanded Job strip under modal hold must render Kind::Fame");
    assert_eq!(fame_item.0, "Rank 2");
    assert_eq!(fame_item.1[1], 2);
    assert_eq!(fame_item.1[3], 3);
    assert!(!fame_item.2.is_empty());
}

#[test]
fn switching_from_needs_to_job_before_modal_preserves_fame_data_and_frozen_selection() {
    use sims_ui::command::Panel as UiPanel;
    use sims_ui::household::Fame;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    let mut world = game.lot.world().clone();
    let selected_id = world.selected().expect("selected person");
    let guid = world.objects[&selected_id].guid;
    let obj = world.objects.get_mut(&selected_id).expect("selected obj");
    let person = obj.person.as_mut().expect("person");
    if person.data.len() <= 81 {
        person.data.resize(82, 0);
    }
    person.data[56] = 0;
    person.data[80] = 50;
    person.data[81] = 3;
    if let Some(n) = world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|n| n.guid == guid)
    {
        if n.data.len() <= 81 {
            n.data.resize(82, 0);
        }
        n.data[56] = 0;
        n.data[80] = 50;
        n.data[81] = 3;
    }

    let mut panel_strings = vec!["Fame".to_owned()];
    panel_strings.extend((0..=10).map(|i| format!("Rank {i}")));
    panel_strings.push("Need %s stars".to_owned());
    let friend_needed: Vec<String> = (0..=10).map(|i| (i * 2).to_string()).collect();
    let score_needed: Vec<String> = (0..=10).map(|i| (i * 100).to_string()).collect();
    let skills_needed: Vec<String> = (0..=10).map(|_| "6,0,7,0,0,0".to_owned()).collect();
    game.hud.set_superstar_fame_for_test(Fame::from_tables(
        &panel_strings,
        &friend_needed,
        &score_needed,
        &skills_needed,
    ));
    game.hud.controls.mode = Mode::Live;
    game.hud.controls.panel = Some(UiPanel::Needs);
    game.hud.controls.expanded = true;

    // 1. Render on Needs tab so `last_live_snapshot` is captured without Fame data.
    let mut canvas = sims_render::Canvas::new(800, 600, [0, 0, 0]);
    game.hud.draw_for_lot_at_with_selection(
        &world,
        true,
        None,
        sims_ui::options::LotVisibility::default(),
        &game.assets,
        &game.view,
        &game.pace,
        None,
        None,
        0,
        None,
        &mut canvas,
    );

    // 2. Switch to Job tab AND open a modal WITHOUT an intervening redraw.
    game.hud.controls.panel = Some(UiPanel::Job);
    game.hud.set_external_modal(true);
    // Also exercise `relayout_panel` under modal hold before drawing.
    game.hud.relayout_panel(
        [800, 600],
        &world,
        true,
        None,
        sims_ui::options::LotVisibility::default(),
        &game.assets,
        None,
    );
    let check_fame = |hud: &crate::hud::Hud| {
        let fame_item = hud
            .items()
            .iter()
            .find_map(|item| match &item.kind {
                sims_ui::hud::Kind::Fame {
                    fame_title,
                    needs,
                    friends_text,
                    ..
                } => Some((fame_title.as_str(), *needs, friends_text.as_str())),
                _ => None,
            })
            .expect("Job tab under modal hold must render Kind::Fame");
        assert_eq!(fame_item.0, "Rank 3");
        assert_eq!(fame_item.1[0], 6);
        assert_eq!(fame_item.1[2], 7);
        assert!(!fame_item.2.is_empty());
    };
    check_fame(&game.hud);

    game.hud.draw_for_lot_at_with_selection(
        &world,
        true,
        None,
        sims_ui::options::LotVisibility::default(),
        &game.assets,
        &game.view,
        &game.pace,
        None,
        None,
        0,
        None,
        &mut canvas,
    );
    check_fame(&game.hud);
}

#[test]
fn leave_and_help_topics_hover_track_overlay_and_clear_modal_hover() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    game.open_coop_lobby(None);
    let snap = game.coop_snapshot();
    let layout = game.coop_lobby.layout([800, 600], &snap);
    let close_pt = [layout.close_btn.x + 4, layout.close_btn.y + 4];

    // Hover a lobby control, then leave the window: leave must return true,
    // clear the lobby highlight, invalidate cached hover coordinates, and
    // re-entering the exact same pixel must highlight and return true again.
    assert!(game.hover(close_pt));
    assert!(!game.hover(close_pt));
    assert!(
        game.leave(),
        "leaving the window while a lobby button is hovered must request redraw"
    );
    assert!(
        game.hover(close_pt),
        "re-entering the same lobby button after leave must re-highlight and request redraw"
    );
    game.close_coop_lobby();

    // Leaving the window while hovering a co-op overlay button must request redraw.
    let overlay_rect = sims_ui::frame::Rect::new(10, 10, 80, 24);
    game.coop_overlay_buttons.lobby_rect = Some(overlay_rect);
    let _ = game.hover([20, 20]);
    assert!(
        game.leave(),
        "leaving the window from an exposed co-op overlay button must request redraw"
    );

    // Moving onto an exposed co-op overlay button while Help Topics is open must
    // also report a redraw.
    let mut help = sims_ui::help::HelpDialog::new(Vec::new(), "OK".into(), &game.hud.art);
    help.open();
    game.help_dialog = Some(help);
    assert!(
        game.hover([20, 20]),
        "entering a co-op overlay button while Help Topics is open must request redraw"
    );
    assert!(
        game.leave(),
        "leaving a co-op overlay button while Help Topics is open must request redraw"
    );
}

#[test]
fn keep_ui_effects_filters_headline_steps_and_tier2_restores_overheads_cleanly() {
    use sims_vm::{HeadlineIcon, UiEffectEvent};

    fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        f(&mut world);
        game.lot.restore(saved.with_world(world)).expect("restore");
    }

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut partial = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    let mut reference = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    for g in [&mut partial, &mut reference] {
        g.resize([800, 600]);
        g.set_mode(Mode::Live);
    }
    let person = partial
        .lot
        .world()
        .selected()
        .or_else(|| partial.lot.world().people.first().copied())
        .expect("a person in open-pack");

    // Record a headline, then feed 12 HeadlineStep events alongside a real Overhead event:
    // HeadlineStep must advance the animation frame without crowding the bounded ui_effects queue.
    patch_world(&mut partial, |w| {
        w.headlines.insert(
            person,
            sims_sim::Headline {
                priority: 1,
                duration: -1,
            },
        );
    });
    let mut batch = vec![
        UiEffectEvent::Overhead { person, value: -10 },
        UiEffectEvent::Headline {
            target: person,
            backdrop: 0,
            icon: HeadlineIcon::Sprite(805),
            overlay: 0,
            always_visible: true,
            frames: 3,
            frame: 0,
            step: 1,
        },
    ];
    for _ in 0..12 {
        batch.push(UiEffectEvent::HeadlineStep { target: person });
    }
    partial.keep_ui_effects(batch);
    assert_eq!(
        partial.ui_effects.len(),
        2,
        "HeadlineStep must not be stored in the bounded external ui_effects queue"
    );
    assert_eq!(
        partial
            .hud
            .person_headline_for_draw(person, Some(person))
            .and_then(|h| h.icon),
        Some(sims_render::HeadlineIconDraw::Sprite { id: 805, frame: 1 }),
        "12 HeadlineStep events must advance the headline animation frame from 0 to 1"
    );

    // Same-tick overwrite via keep_ui_effects replaces the active headline presentation cleanly.
    partial.keep_ui_effects(vec![
        UiEffectEvent::Headline {
            target: person,
            backdrop: 100,
            icon: HeadlineIcon::Sprite(806),
            overlay: 0,
            always_visible: true,
            frames: 1,
            frame: 0,
            step: 1,
        },
        UiEffectEvent::Headline {
            target: person,
            backdrop: 101,
            icon: HeadlineIcon::Picture(0x1234),
            overlay: 103,
            always_visible: true,
            frames: 1,
            frame: 0,
            step: 1,
        },
    ]);
    assert_eq!(
        partial.hud.person_headline_for_draw(person, Some(person)),
        Some(sims_render::HeadlineDraw {
            backdrop: 101,
            icon: Some(sims_render::HeadlineIconDraw::Picture(0x1234)),
            overlay: 103,
        })
    );

    // Intentional co-op snapshot limitation: clear_overheads() drops indefinite (-1)
    // HUD headline state, subsequent HeadlineStep events are clean no-ops, and a fresh
    // Headline event recreates it without disturbing world.headlines.
    partial.hud.clear_overheads();
    assert_eq!(
        partial.hud.person_headline_for_draw(person, Some(person)),
        None
    );
    partial.keep_ui_effects(vec![UiEffectEvent::HeadlineStep { target: person }]);
    assert_eq!(
        partial.hud.person_headline_for_draw(person, Some(person)),
        None
    );
    partial.keep_ui_effects(vec![UiEffectEvent::Headline {
        target: person,
        backdrop: 0,
        icon: HeadlineIcon::Sprite(805),
        overlay: 0,
        always_visible: true,
        frames: 1,
        frame: 0,
        step: 1,
    }]);
    assert!(
        partial
            .hud
            .person_headline_for_draw(person, Some(person))
            .is_some()
    );

    // Tier-2 partial restore parity as an overhead expense box appears and disappears.
    partial.hud.clear_overheads();
    let baseline = partial.render().clone();
    reference.invalidate_lot_cache_surface();
    let ref_base = reference.render().clone();
    assert_eq!(baseline.color, ref_base.color);
    assert_eq!(baseline.depth, ref_base.depth);

    for g in [&mut partial, &mut reference] {
        g.keep_ui_effects(vec![UiEffectEvent::Overhead { person, value: -10 }]);
    }
    let p_shown = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "showing an overhead box on a steady lot must take the Tier-2 partial restore path"
    );
    reference.invalidate_lot_cache_surface();
    let r_shown = reference.render().clone();
    assert_eq!(p_shown.color, r_shown.color, "color with overhead shown");
    assert_eq!(p_shown.depth, r_shown.depth, "depth with overhead shown");
    assert_eq!(p_shown.ids(), r_shown.ids(), "ids with overhead shown");

    for g in [&mut partial, &mut reference] {
        g.hud.clear_overheads();
    }
    let p_cleared = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "clearing an overhead box on a steady lot must take the Tier-2 partial restore path"
    );
    reference.invalidate_lot_cache_surface();
    let r_cleared = reference.render().clone();
    assert_eq!(
        p_cleared.color, r_cleared.color,
        "Tier-2 restore must leave zero stale pixels after overhead disappears"
    );
    assert_eq!(p_cleared.depth, r_cleared.depth);
    assert_eq!(p_cleared.ids(), r_cleared.ids());
}

#[test]
fn tier2_partial_restore_parity_for_headlines_and_overhead_money_boxes() {
    use sims_vm::{HeadlineIcon, UiEffectEvent};

    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let install = sims_content::Install::detect(&root).expect("detect install");
    let user_dir = install.file("UserData").expect("user data");
    let neighborhood = sims_content::Neighborhood::open(&user_dir).expect("neighborhood");
    let houses = neighborhood.houses().expect("neighborhood houses");
    let house = houses
        .iter()
        .find(|&(&num, _)| neighborhood.family_in(num).is_some())
        .map(|(_, path)| path.clone())
        .expect("an occupied neighborhood house");

    fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        f(&mut world);
        game.lot.restore(saved.with_world(world)).expect("restore");
    }

    let opts = || Options {
        install: root.clone(),
        house: house.clone(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    };
    let mut partial = Game::open(&opts()).expect("open partial");
    let mut reference = Game::open(&opts()).expect("open reference");
    for g in [&mut partial, &mut reference] {
        g.resize([800, 600]);
        g.set_mode(Mode::Live);
        let _ = g.apply(Move::ZoomIn);
        let _ = g.apply(Move::ZoomIn);
        let _ = g.run(40);
        // Center directly on the selected Sim so both skill bar and overhead box are on screen.
        if let Some(id) = g.lot.world().selected()
            && let Some(pos) = g.lot.world().objects.get(&id).map(|o| o.position)
        {
            g.view.camera.origin = [0, 0];
            let screen = sims_render::object_screen(&g.view.camera, &g.lot_shape, pos);
            g.view.camera.origin = [400 - screen[0], 300 - screen[1]];
        }
    }
    let person = partial.lot.world().selected().expect("selected Sim");

    // 1. Warm Tier-2 cache baseline before showing either headline or overhead.
    let baseline = partial.render().clone();
    reference.invalidate_lot_cache_surface();
    let ref_baseline = reference.render().clone();
    assert_eq!(baseline.color, ref_baseline.color);
    assert_eq!(baseline.depth, ref_baseline.depth);
    assert_eq!(baseline.ids(), ref_baseline.ids());

    // 2. Show ONLY the floating skill-progress bar (SPR# 805) with short duration (10 ticks):
    // must draw visible color AND depth pixels on its own while taking Tier-2 partial restore.
    for g in [&mut partial, &mut reference] {
        patch_world(g, |w| {
            w.headlines.insert(
                person,
                sims_sim::Headline {
                    priority: 1,
                    duration: 10,
                },
            );
        });
        g.keep_ui_effects(vec![UiEffectEvent::Headline {
            target: person,
            backdrop: 0,
            icon: HeadlineIcon::Sprite(805),
            overlay: 0,
            always_visible: true,
            frames: 1,
            frame: 0,
            step: 1,
        }]);
    }
    let p_headline = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "showing a skill-progress bar on a steady lot must use Tier-2 partial restore"
    );
    reference.invalidate_lot_cache_surface();
    let r_headline = reference.render().clone();
    assert_ne!(
        p_headline.color, baseline.color,
        "skill-progress bar alone must draw visible color pixels"
    );
    assert_ne!(
        p_headline.depth, baseline.depth,
        "skill-progress bar alone must write visible depth pixels"
    );
    assert_eq!(
        p_headline.color, r_headline.color,
        "color parity (headline alone)"
    );
    assert_eq!(
        p_headline.depth, r_headline.depth,
        "depth parity (headline alone)"
    );
    assert_eq!(
        p_headline.ids(),
        r_headline.ids(),
        "ids parity (headline alone)"
    );

    // 2b. Verify steady-frame present_damage includes the old headline bounds when
    // the headline is cleared on a steady lot, and Tier-2 partial restore cleans every pixel.
    let mut hx0 = i32::MAX;
    let mut hy0 = i32::MAX;
    let mut hx1 = i32::MIN;
    let mut hy1 = i32::MIN;
    for y in 0..p_headline.height {
        for x in 0..p_headline.width {
            let idx = y * p_headline.width + x;
            if p_headline.color[idx] != baseline.color[idx] {
                hx0 = hx0.min(x as i32);
                hy0 = hy0.min(y as i32);
                hx1 = hx1.max(x as i32 + 1);
                hy1 = hy1.max(y as i32 + 1);
            }
        }
    }
    assert!(
        hx0 < hx1 && hy0 < hy1,
        "headline must produce a non-empty changed region"
    );
    // Render one steady frame with the headline visible so `prev_steady_key` matches,
    // then clear the headline and check `peek_present_damage()`.
    let _ = partial.render();
    partial.on_presented();
    partial.hud.clear_overheads();
    let p_steady_clear = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "steady headline removal must use Tier-2 partial restore"
    );
    let damage = partial
        .peek_present_damage()
        .expect("steady headline removal must emit bounded present_damage");
    for y in hy0..hy1 {
        for x in hx0..hx1 {
            let idx = y as usize * p_headline.width + x as usize;
            if p_headline.color[idx] != baseline.color[idx] {
                let covered = damage
                    .iter()
                    .any(|&[x0, y0, x1, y1]| x >= x0 && x < x1 && y >= y0 && y < y1);
                assert!(
                    covered,
                    "old headline pixel ({x}, {y}) missing from present_damage {damage:?}"
                );
            }
        }
    }
    assert_eq!(
        p_steady_clear.color, baseline.color,
        "steady Tier-2 restore after headline removal must restore baseline color"
    );
    assert_eq!(
        p_steady_clear.depth, baseline.depth,
        "steady Tier-2 restore after headline removal must restore baseline depth"
    );

    // 3. Re-install a short-lived (1-tick) skill bar alongside a floating expense box (-10):
    // overhead money box must draw additional visible pixels while taking Tier-2 partial restore.
    for g in [&mut partial, &mut reference] {
        patch_world(g, |w| {
            w.headlines.insert(
                person,
                sims_sim::Headline {
                    priority: 1,
                    duration: 1,
                },
            );
        });
        g.keep_ui_effects(vec![
            UiEffectEvent::Headline {
                target: person,
                backdrop: 0,
                icon: HeadlineIcon::Sprite(805),
                overlay: 0,
                always_visible: true,
                frames: 1,
                frame: 0,
                step: 1,
            },
            UiEffectEvent::Overhead { person, value: -10 },
        ]);
    }
    let p_both = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "adding an overhead money box over an active headline must use Tier-2 partial restore"
    );
    reference.invalidate_lot_cache_surface();
    let r_both = reference.render().clone();
    assert_ne!(
        p_both.color, p_headline.color,
        "overhead money box alone must draw visible color pixels"
    );
    assert_eq!(
        p_both.color, r_both.color,
        "color parity (headline + overhead)"
    );
    assert_eq!(
        p_both.depth, r_both.depth,
        "depth parity (headline + overhead)"
    );
    assert_eq!(
        p_both.ids(),
        r_both.ids(),
        "ids parity (headline + overhead)"
    );

    // 4. Advance exactly 1 tick via the VM (without advancing the presentation
    // clock through `advance`, which could run extra ticks) so the 1-tick
    // headline expires naturally through `count_headline` on this exact frame;
    // verify exact 1-tick delta, Tier-2 partial restore, AND pixel parity.
    let ticks_before = partial.lot.ticks();
    for g in [&mut partial, &mut reference] {
        let _ = g.run(1);
    }
    let p_expired = partial.render().clone();
    reference.invalidate_lot_cache_surface();
    let r_expired = reference.render().clone();
    assert_eq!(
        partial.lot.ticks(),
        ticks_before + 1,
        "expiry step must advance exactly one simulation tick"
    );
    assert!(
        !partial.lot.world().headlines.contains_key(&person),
        "1-tick headline must expire naturally through VM count_headline"
    );
    assert_eq!(
        partial.hud.person_headline_for_draw(person, Some(person)),
        None,
        "expired headline must be pruned from HUD on the expiry frame"
    );
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "the exact frame the headline expires must exercise Tier-2 partial restore (last_hit={:?})",
        partial.lot_cache.last_hit()
    );
    assert_eq!(
        p_expired.color, r_expired.color,
        "color parity on the exact headline expiry frame"
    );
    assert_eq!(
        p_expired.depth, r_expired.depth,
        "depth parity on the exact headline expiry frame"
    );
    assert_eq!(
        p_expired.ids(),
        r_expired.ids(),
        "ids parity on the exact headline expiry frame"
    );

    // 4b. Verify live 3D portrait regeneration produces both native speech sizes
    // (`SpeechMed2005` 16x16 and `SpeechLarge2006` 32x32) for a Sim on the lot.
    let person_guid = partial.lot.world().objects[&person].guid;
    let world_clone = partial.lot.world().clone();
    let regen_med = partial
        .people
        .render_speech_portrait(&world_clone, person_guid, sims_render::Zoom::Medium)
        .expect("regenerated 16x16 Medium speech portrait");
    assert_eq!((regen_med.width, regen_med.height), (16, 16));
    let regen_near = partial
        .people
        .render_speech_portrait(&world_clone, person_guid, sims_render::Zoom::Near)
        .expect("regenerated 32x32 Near speech portrait");
    assert_eq!((regen_near.width, regen_near.height), (32, 32));

    // 5. Clear the remaining overhead box on a steady frame: Tier-2 partial restore must
    // leave zero stale pixels relative to a full repaint.
    for g in [&mut partial, &mut reference] {
        g.hud.clear_overheads();
    }
    let p_cleared = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "clearing the overhead box on a steady lot must use Tier-2 partial restore"
    );
    reference.invalidate_lot_cache_surface();
    let r_cleared = reference.render().clone();
    assert_eq!(
        p_cleared.color, r_cleared.color,
        "color parity after natural headline expiry and overhead clear"
    );
    assert_eq!(
        p_cleared.depth, r_cleared.depth,
        "depth parity after natural headline expiry and overhead clear"
    );
    assert_eq!(
        p_cleared.ids(),
        r_cleared.ids(),
        "ids parity after natural headline expiry and overhead clear"
    );
}

#[test]
fn live_pause_and_rotation_refresh_visible_people_and_skip_non_live_modes() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.set_mode(Mode::Live);
    let _ = game.run(10);
    let person = game.lot.world().selected().expect("selected starter Sim");
    let ticks_before = game.lot.world().ticks as i32;
    let clk_before = game.lot.world().animators[&person].clock;
    assert_eq!(
        clk_before,
        (ticks_before - 1) * 50,
        "unpaused animator clock should lag world.ticks by one 50 ms tick"
    );

    // Pausing in Buy Mode (`mode != Mode::Live`) must NOT run `0x4b1bda`.
    game.set_mode(Mode::Buy);
    assert_eq!(game.mode(), Mode::Buy);
    assert_eq!(
        game.lot.world().animators[&person].clock,
        clk_before,
        "switching to Buy Mode must not run 0x4cee7f Live pause refresh"
    );
    if game.paused() {
        game.toggle_pause();
        assert!(!game.paused());
    }
    game.toggle_pause(); // pause in Buy Mode -> must NOT refresh
    assert!(game.paused());
    assert_eq!(
        game.lot.world().animators[&person].clock,
        clk_before,
        "toggling pause in Buy Mode must not run 0x4cee7f Live pause refresh"
    );

    // Return to Live Mode, unpause if paused, advance a tick, and pause in Live Mode.
    game.set_mode(Mode::Live);
    if game.paused() {
        game.toggle_pause();
    }
    let _ = game.run(5);
    let _ = game.render();
    game.on_presented();
    assert!(game.peek_present_damage().is_some());

    let ticks_live = game.lot.world().ticks as i32;
    let clk_live = game.lot.world().animators[&person].clock;
    assert_eq!(clk_live, (ticks_live - 1) * 50);

    // Pausing in Live Mode (`0x4cee7f -> 0x4b1bda -> 0x58da12(0)`) advances
    // visible people's animators by +50 ms to `world.ticks * 50` and invalidates
    // steady-frame present damage.
    game.toggle_pause();
    assert!(game.paused());
    assert_eq!(
        game.lot.world().animators[&person].clock,
        ticks_live * 50,
        "Live Mode pause must refresh visible people to world.ticks * 50"
    );
    assert!(
        game.peek_present_damage().is_none(),
        "Live Mode pause refresh must invalidate present damage"
    );

    // Rotating the camera while paused (`0x4a7f9b -> 0x4b1bda -> 0x58da12(0)`)
    // keeps `clock == ticks_live * 50` (zero-delta refresh) and invalidates damage.
    let _ = game.render();
    game.on_presented();
    assert!(game.apply(Move::Rotate(true)));
    assert_eq!(game.lot.world().animators[&person].clock, ticks_live * 50);
    assert!(
        game.peek_present_damage().is_none(),
        "camera rotation refresh must invalidate present damage"
    );
}

#[test]
fn tier2_partial_restore_parity_across_live_pause_and_rotation_refresh() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let install = sims_content::Install::detect(&root).expect("detect install");
    let user_dir = install.file("UserData").expect("user data");
    let neighborhood = sims_content::Neighborhood::open(&user_dir).expect("neighborhood");
    let houses = neighborhood.houses().expect("neighborhood houses");
    let house = houses
        .iter()
        .find(|&(&num, _)| neighborhood.family_in(num).is_some())
        .map(|(_, path)| path.clone())
        .expect("an occupied neighborhood house");

    let opts = || Options {
        install: root.clone(),
        house: house.clone(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    };
    let mut partial = Game::open(&opts()).expect("open partial");
    let mut reference = Game::open(&opts()).expect("open reference");
    for g in [&mut partial, &mut reference] {
        g.resize([800, 600]);
        g.set_mode(Mode::Live);
        let _ = g.apply(Move::ZoomIn);
        let _ = g.apply(Move::ZoomIn);
        let _ = g.run(40);
        if let Some(id) = g.lot.world().selected()
            && let Some(pos) = g.lot.world().objects.get(&id).map(|o| o.position)
        {
            g.view.camera.origin = [0, 0];
            let screen = sims_render::object_screen(&g.view.camera, &g.lot_shape, pos);
            g.view.camera.origin = [400 - screen[0], 300 - screen[1]];
        }
    }
    let person = partial.lot.world().selected().expect("selected Sim");
    let _ = partial.render();
    let _ = reference.render();

    let ticks = partial.lot.world().ticks as i32;
    assert_eq!(
        partial.lot.world().animators[&person].clock,
        (ticks - 1) * 50
    );

    // Pause both games in Live Mode (`0x4cee7f -> 0x4b1bda`): animators advance +50 ms
    // without incrementing `world.ticks`, and Tier-2 partial restore must match a full
    // repaint bit-for-bit.
    partial.toggle_pause();
    reference.toggle_pause();
    assert_eq!(partial.lot.world().animators[&person].clock, ticks * 50);

    let p_paused = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "pausing on a steady lot must still use Tier-2 partial restore"
    );
    reference.invalidate_lot_cache_surface();
    let r_paused = reference.render().clone();
    assert_eq!(
        p_paused.color, r_paused.color,
        "Tier-2 color parity on Live Mode pause animator refresh"
    );
    assert_eq!(
        p_paused.depth, r_paused.depth,
        "Tier-2 depth parity on Live Mode pause animator refresh"
    );
    assert_eq!(
        p_paused.ids(),
        r_paused.ids(),
        "Tier-2 ids parity on Live Mode pause animator refresh"
    );

    // Zero-delta pause refresh while already paused (`0x4f7655 -> 0x4cee4f -> 0x4b1bda`):
    // steady camera still uses Tier-2 partial restore and matches full repaint bit-for-bit.
    assert!(partial.set_paused(true));
    assert!(reference.set_paused(true));
    let p_refocus = partial.render().clone();
    assert!(
        partial.lot_cache.last_restore_was_partial(),
        "zero-delta Live pause refresh on a steady lot must still use Tier-2 partial restore"
    );
    reference.invalidate_lot_cache_surface();
    let r_refocus = reference.render().clone();
    assert_eq!(
        p_refocus.color, r_refocus.color,
        "Tier-2 color parity on zero-delta Live pause refresh"
    );
    assert_eq!(
        p_refocus.depth, r_refocus.depth,
        "Tier-2 depth parity on zero-delta Live pause refresh"
    );
    assert_eq!(
        p_refocus.ids(),
        r_refocus.ids(),
        "Tier-2 ids parity on zero-delta Live pause refresh"
    );

    // Rotate while paused (`0x4a7f9b -> 0x4b1bda`): zero-delta refresh sets
    // `previous == current` on active layers, re-enabling `Layer::interpolate()`,
    // and rendered color/depth/ids must match a freshly invalidated full repaint.
    assert!(partial.apply(Move::Rotate(true)));
    assert!(reference.apply(Move::Rotate(true)));
    let a = &partial.lot.world().animators[&person];
    if let Some(fg) = a.foreground.as_ref() {
        assert_eq!(fg.current, ticks * 50);
        assert_eq!(fg.previous, ticks * 50);
        assert!(fg.interpolate());
    }
    if let Some(base) = partial.lot.world().base_layers.get(&person) {
        assert_eq!(base.current, ticks * 50);
        assert_eq!(base.previous, ticks * 50);
        assert!(base.interpolate());
    }
    let p_rot = partial.render().clone();
    reference.invalidate_lot_cache_surface();
    let r_rot = reference.render().clone();
    assert_eq!(
        p_rot.color, r_rot.color,
        "color parity on paused camera-rotation animator refresh"
    );
    assert_eq!(
        p_rot.depth, r_rot.depth,
        "depth parity on paused camera-rotation animator refresh"
    );
    assert_eq!(
        p_rot.ids(),
        r_rot.ids(),
        "ids parity on paused camera-rotation animator refresh"
    );
}

#[test]
fn focus_cycle_while_live_paused_runs_zero_delta_refresh_and_requests_redraw() {
    use sims_core::F32;
    use sims_sim::animator::Layer;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.set_mode(Mode::Live);
    let _ = game.run(10);
    let person = game.lot.world().selected().expect("selected starter Sim");
    let ticks = game.lot.world().ticks as i32;

    // Install a fast `1.4x` foreground layer with zero event tracks (`2 * frame_ms ~= 47.6 ms < 50 ms`)
    // so a normal +50 ms Live pause leaves `Layer::interpolate() == false`.
    let mut fg = Layer::start(
        "fast_walk_focus",
        F32::from_f32(1000.0),
        30,
        true,
        0,
        false,
        6,
    );
    fg.mode = 1;
    // Zero weight skips clip-channel lookup in `open_pack` (which ships no `.bcf`
    // clips) while still running the full `Layer::update` clock & interpolation path.
    fg.weight = F32::ZERO;
    fg.set_speed(F32::from_f32(1.4));
    fg.update((ticks - 2) * 50).unwrap();
    fg.update((ticks - 1) * 50).unwrap();
    assert!(!fg.interpolate());
    let mut world = game.lot.world().clone();
    world
        .animators
        .get_mut(&person)
        .expect("person animator")
        .foreground = Some(fg);
    let saved = game.lot.save().expect("save lot").with_world(world);
    game.lot.restore(saved).expect("restore lot");

    // First Live Mode pause advances +50 ms (`!interpolate`).
    game.toggle_pause();
    assert!(game.paused());
    let phase_after_pause = {
        let fg = game.lot.world().animators[&person]
            .foreground
            .as_ref()
            .expect("fg layer");
        assert_eq!(fg.current, ticks * 50);
        assert_eq!(fg.previous, (ticks - 1) * 50);
        assert!(!fg.interpolate());
        fg.phase
    };

    let mut feed = crate::sound::Feed::default();
    feed.update(&mut game, |_| {});
    let _ = game.render();
    game.on_presented();
    assert!(game.peek_present_damage().is_some());

    // Focus loss while already paused (`0x4f7655 -> SetPaused(1) -> 0x4b1bda`):
    // runs zero-delta refresh, keeps phase unchanged, flips `interpolate` to `true`,
    // invalidates present damage, and returns `true` to request a redraw.
    assert!(feed.set_focused(false, &mut game, |_| {}));
    assert!(game.paused());
    assert!(game.peek_present_damage().is_none());
    {
        let fg = game.lot.world().animators[&person]
            .foreground
            .as_ref()
            .expect("fg layer");
        assert_eq!(fg.current, ticks * 50);
        assert_eq!(fg.previous, ticks * 50);
        assert_eq!(fg.phase, phase_after_pause);
        assert!(fg.interpolate());
    }

    // Reset `previous` so `!interpolate`, then regain focus (`0x4f7666 -> SetPaused(true)`):
    // must again run zero-delta refresh and request a redraw while staying paused.
    let reset_previous = |game: &mut Game| {
        let mut w = game.lot.world().clone();
        w.animators
            .get_mut(&person)
            .unwrap()
            .foreground
            .as_mut()
            .unwrap()
            .previous = (ticks - 1) * 50;
        let saved = game.lot.save().expect("save").with_world(w);
        game.lot.restore(saved).expect("restore");
    };
    reset_previous(&mut game);
    assert!(
        !game.lot.world().animators[&person]
            .foreground
            .as_ref()
            .unwrap()
            .interpolate()
    );
    assert!(feed.set_focused(true, &mut game, |_| {}));
    assert!(game.paused());
    assert!(
        game.lot.world().animators[&person]
            .foreground
            .as_ref()
            .unwrap()
            .interpolate()
    );

    // With `Sim In Background` enabled, focus loss must neither pause nor refresh.
    game.hud.controls.options.play.sim_in_background = true;
    reset_previous(&mut game);
    assert!(!feed.set_focused(false, &mut game, |_| {}));
    assert!(
        !game.lot.world().animators[&person]
            .foreground
            .as_ref()
            .unwrap()
            .interpolate()
    );
}

#[test]
fn pause_refresh_sound_events_precede_deferred_sound_pause() {
    // Gate 1 check (no install needed):
    // 1. Pre-transition callbacks (`0x4cee7f -> 0x4b1bda` or pre-pause ticks)
    //    must reach the mixer strictly BEFORE deferred `SoundEvent::Pause`.
    // 2. Post-pause callbacks (e.g. a paused partial pass after `Pause`) must
    //    arrive strictly AFTER `SoundEvent::Pause`.
    // 3. First-tick sounds emitted AFTER `Unpause` must arrive strictly AFTER
    //    `SoundEvent::Unpause`.
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.set_mode(Mode::Live);
    let _ = game.run(10);
    let person = game.lot.world().selected().expect("selected starter Sim");
    let mut feed = crate::sound::Feed::default();
    feed.update(&mut game, |_| {});
    assert!(!feed.has_pending_pause(&game));

    // Sound before/during pause precedes `Pause`; sound after pause follows `Pause`.
    game.keep_sounds(vec![sims_vm::SoundEvent::Play {
        object: person as i16,
        name: "synthetic_pre_pause_fx".into(),
    }]);
    game.toggle_pause();
    assert!(feed.has_pending_pause(&game));
    game.keep_sounds(vec![sims_vm::SoundEvent::Play {
        object: person as i16,
        name: "synthetic_post_pause_fx".into(),
    }]);
    let mut sent = Vec::new();
    feed.update(&mut game, |input| sent.push(input));
    assert!(!feed.has_pending_pause(&game));
    let events: Vec<sims_audio::SoundEvent> = sent
        .iter()
        .flat_map(|input| match input {
            crate::sound::Input::Events(ev) => ev.clone(),
            _ => Vec::new(),
        })
        .collect();
    let pre_pos = events
        .iter()
        .position(|e| {
            matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "synthetic_pre_pause_fx")
        })
        .expect("pre-pause sound event should be sent");
    let pause_pos = events
        .iter()
        .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
        .expect("feed update should emit SoundEvent::Pause");
    let post_pos = events
        .iter()
        .position(|e| {
            matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "synthetic_post_pause_fx")
        })
        .expect("post-pause partial-pass sound event should be sent");
    assert!(
        pre_pos < pause_pos && pause_pos < post_pos,
        "expected pre_pause ({pre_pos}) < Pause ({pause_pos}) < post_pause ({post_pos}): {events:?}"
    );

    // Unpause, then queue a first-tick sound: `Unpause` must arrive strictly BEFORE it.
    game.toggle_pause();
    assert!(feed.has_pending_pause(&game));
    game.keep_sounds(vec![sims_vm::SoundEvent::Play {
        object: person as i16,
        name: "synthetic_first_tick_fx".into(),
    }]);
    sent.clear();
    feed.update(&mut game, |input| sent.push(input));
    let unpause_events: Vec<sims_audio::SoundEvent> = sent
        .iter()
        .flat_map(|input| match input {
            crate::sound::Input::Events(ev) => ev.clone(),
            _ => Vec::new(),
        })
        .collect();
    let unpause_pos = unpause_events
        .iter()
        .position(|e| matches!(e, sims_audio::SoundEvent::Unpause))
        .expect("feed update should emit SoundEvent::Unpause");
    let first_tick_pos = unpause_events
        .iter()
        .position(|e| {
            matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "synthetic_first_tick_fx")
        })
        .expect("first-tick sound after Unpause should be sent");
    assert!(
        unpause_pos < first_tick_pos,
        "SoundEvent::Unpause ({unpause_pos}) must precede first-tick Play ({first_tick_pos}): {unpause_events:?}"
    );

    // Two Live pause toggles before `Feed::update()` leave the final pause bit
    // unchanged (`false`), yet native `0x4cee52` marks the request dirty on
    // each call so `Feed::update()` must still emit the final `Unpause`.
    game.toggle_pause();
    game.toggle_pause();
    assert!(
        feed.has_pending_pause(&game),
        "double Live pause toggle before feed update must remain pending"
    );
    sent.clear();
    feed.update(&mut game, |input| sent.push(input));
    assert!(!feed.has_pending_pause(&game));
    let double_toggle_events: Vec<sims_audio::SoundEvent> = sent
        .iter()
        .flat_map(|input| match input {
            crate::sound::Input::Events(ev) => ev.clone(),
            _ => Vec::new(),
        })
        .collect();
    assert!(
        double_toggle_events
            .iter()
            .any(|e| matches!(e, sims_audio::SoundEvent::Unpause)),
        "double Live pause toggle before feed update must still emit final Unpause: {double_toggle_events:?}"
    );

    // Gate 2 check (real install + real `sims_audio` Mixer): arm a real clip
    // whose timed `"sound"` event crosses during Live Mode `toggle_pause()`
    // (`0x4cee7f -> 0x4b1bda`) and verify both `Play < Pause` ordering and
    // that the real mixer holds the non-exempt track silent while paused.
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let install = sims_content::Install::detect(&root).expect("detect install");
    let user_dir = install.file("UserData").expect("user data");
    let neighborhood = sims_content::Neighborhood::open(&user_dir).expect("neighborhood");
    let houses = neighborhood.houses().expect("neighborhood houses");
    let house = houses
        .iter()
        .find(|&(&num, _)| neighborhood.family_in(num).is_some())
        .map(|(_, path)| path.clone())
        .expect("an occupied neighborhood house");
    let mut live_game = Game::open(&Options {
        install: root.clone(),
        house,
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("open house");
    live_game.resize([800, 600]);
    live_game.set_mode(Mode::Live);
    let _ = live_game.run(20);
    let sim_id = live_game.lot.world().selected().expect("selected Sim");
    let ticks = live_game.lot.world().ticks as i32;

    // Find a real clip in the install with a timed `"sound"` event at `time > 50`
    // whose duration fits a normal forward step.
    let (clip_name, clip_dur, clip_frames, clip_tracks, event_time_ms, sound_name) = live_game
        .lot
        .program()
        .animations
        .names()
        .find_map(|name| {
            let clip = live_game.lot.program().animations.clip(name).ok()?;
            let dur = f32::from_bits(clip.duration);
            if !(150.0..=10_000.0).contains(&dur) || clip.frames == 0 || clip.tracks.is_empty() {
                return None;
            }
            for track in &clip.tracks {
                for ev in &track.events {
                    if ev.time < 60 || (ev.time as f32) >= dur - 60.0 {
                        continue;
                    }
                    for (k, v) in &ev.properties {
                        if k == "sound" && !v.is_empty() {
                            return Some((
                                clip.name.clone(),
                                clip.duration,
                                clip.frames,
                                clip.tracks.len(),
                                ev.time,
                                v.clone(),
                            ));
                        }
                    }
                }
            }
            None
        })
        .expect("install has at least one clip with a timed sound event");

    let arm_real_sound_clip = |g: &mut Game, now_prev: i32| {
        let dur_f = sims_core::F32::from_bits(clip_dur);
        let mut fg = sims_sim::animator::Layer::start(
            &clip_name,
            dur_f,
            clip_frames,
            true,
            clip_tracks,
            false,
            now_prev - 100,
        );
        fg.mode = 1;
        fg.set_speed(sims_core::F32::from_f32(1.0));
        fg.update(now_prev - 50).unwrap();
        fg.update(now_prev).unwrap();
        let before_ms = (event_time_ms - 25).max(0);
        fg.phase = sims_core::F32::from_f32((before_ms as f32) / dur_f.to_f32());
        fg.event_time = before_ms;
        fg.previous_event_time = (before_ms - 50).max(0);
        let mut w = g.lot.world().clone();
        w.animators
            .get_mut(&sim_id)
            .expect("sim animator")
            .foreground = Some(fg);
        let saved = g.lot.save().expect("save").with_world(w);
        g.lot.restore(saved).expect("restore");
    };

    const RATE: u32 = 22_050;
    let mut mixer = crate::sound::Mixer::open(&root).expect("open mixer");
    let mut control_mixer = crate::sound::Mixer::open(&root).expect("open control mixer");
    let mut live_feed = crate::sound::Feed::default();
    live_feed.update(&mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    });
    let _ = mixer.render(RATE as usize);
    let _ = control_mixer.render(RATE as usize);

    arm_real_sound_clip(&mut live_game, (ticks - 1) * 50);
    live_game.toggle_pause();
    let mut live_sent = Vec::new();
    live_feed.update(&mut live_game, |input| {
        live_sent.push(input.clone());
        mixer.input(input.clone());
        let without_refresh_play = match input {
            crate::sound::Input::Events(ev) => crate::sound::Input::Events(
                ev.into_iter()
                    .filter(|e| {
                        !matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name)
                    })
                    .collect(),
            ),
            other => other,
        };
        control_mixer.input(without_refresh_play);
    });
    let live_events: Vec<sims_audio::SoundEvent> = live_sent
        .iter()
        .flat_map(|input| match input {
            crate::sound::Input::Events(ev) => ev.clone(),
            _ => Vec::new(),
        })
        .collect();
    let live_play_pos = live_events
        .iter()
        .position(|e| matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name))
        .expect("Live pause refresh crossing timed sound clip must emit SoundEvent::Play");
    let live_pause_pos = live_events
        .iter()
        .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
        .expect("Live pause feed update must emit SoundEvent::Pause");
    assert!(
        live_play_pos < live_pause_pos,
        "real timed pause-refresh Play ({sound_name:?}) must precede Pause: {live_events:?}"
    );
    // While paused, the mixer with `Play` before `Pause` must match a control
    // mixer that never received `Play` bit-for-bit (the track is held silent
    // rather than playing while paused, independent of day/night fadeout).
    let paused_pcm = mixer.render(2 * RATE as usize);
    let control_pcm = control_mixer.render(2 * RATE as usize);
    assert_eq!(
        paused_pcm, control_pcm,
        "pause-refresh sound track {sound_name:?} must be held silent while paused"
    );

    // Focus-loss pause crossing the same timed sound event must emit Play
    // strictly before `Input::Active(false)` and before deferred `Pause`.
    live_game.toggle_pause();
    live_feed.update(&mut live_game, |input| mixer.input(input));
    arm_real_sound_clip(&mut live_game, (ticks - 1) * 50);
    let mut blur_sent = Vec::new();
    assert!(live_feed.set_focused(false, &mut live_game, |input| {
        blur_sent.push(input.clone());
        mixer.input(input);
    }));
    let blur_play_pos = blur_sent
        .iter()
        .position(|i| {
            matches!(
                i,
                crate::sound::Input::Events(ev)
                    if ev.iter().any(|e| matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name))
            )
        })
        .expect("focus-loss pause refresh must emit Play before Active(false)");
    let active_false_pos = blur_sent
        .iter()
        .position(|i| matches!(i, crate::sound::Input::Active(false)))
        .expect("focus-loss must emit Active(false)");
    assert!(
        blur_play_pos < active_false_pos,
        "focus-loss pause-refresh Play must precede Active(false): {blur_sent:?}"
    );

    // Focus regain while saved_paused == true (`0x4f7666 -> SetPaused(true) -> 0x4b1bda`):
    // if refocus refreshes a newly visible Sim crossing a timed sound event, that
    // Play must flush BEFORE `Input::Active(true)` so the still-inactive mixer
    // drops it just as native 1.91 does.
    live_feed.update(&mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    });
    assert!(live_feed.set_focused(true, &mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    }));
    live_feed.update(&mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    });
    // Manually pause so `saved_paused = true`, blur, then arm the timed clip
    // before refocusing so refocus refresh crosses the sound event.
    live_game.toggle_pause();
    live_feed.update(&mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    });
    assert!(live_feed.set_focused(false, &mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    }));
    live_feed.update(&mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    });
    arm_real_sound_clip(&mut live_game, (ticks - 1) * 50);
    let mut regain_sent = Vec::new();
    assert!(live_feed.set_focused(true, &mut live_game, |input| {
        regain_sent.push(input.clone());
        mixer.input(input.clone());
        let without_refresh_play = match input {
            crate::sound::Input::Events(ev) => crate::sound::Input::Events(
                ev.into_iter()
                    .filter(|e| {
                        !matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name)
                    })
                    .collect(),
            ),
            other => other,
        };
        control_mixer.input(without_refresh_play);
    }));
    let regain_play_pos = regain_sent
        .iter()
        .position(|i| {
            matches!(
                i,
                crate::sound::Input::Events(ev)
                    if ev.iter().any(|e| matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name))
            )
        })
        .expect("focus-regain pause refresh must emit Play before Active(true)");
    let active_true_pos = regain_sent
        .iter()
        .position(|i| matches!(i, crate::sound::Input::Active(true)))
        .expect("focus-regain must emit Active(true)");
    assert!(
        regain_play_pos < active_true_pos,
        "focus-regain pause-refresh Play must precede Active(true): {regain_sent:?}"
    );
    live_feed.update(&mut live_game, |input| {
        mixer.input(input.clone());
        control_mixer.input(input);
    });
    assert_eq!(
        mixer.render(RATE as usize),
        control_mixer.render(RATE as usize),
        "regain-refresh sound emitted while inactive must be dropped before Active(true)"
    );

    // Paused Live -> rotate (fires timed sound callback) -> enter Buy before
    // the next `Feed::update()` (`0x4ce4d1` sends `Pause` on leaving Live even
    // when the lot was already paused): must emit `Play` strictly before `Pause`
    // and hold the track silent in the real mixer.
    assert!(live_game.paused());
    assert_eq!(live_game.mode(), Mode::Live);
    assert!(!live_feed.has_pending_pause(&live_game));
    arm_real_sound_clip(&mut live_game, (ticks - 1) * 50);
    assert!(live_game.move_camera(Move::Rotate(true)));
    live_game.set_mode(Mode::Buy);
    assert_eq!(live_game.mode(), Mode::Buy);
    assert!(
        live_feed.has_pending_pause(&live_game),
        "leaving Live while already paused must keep an audio Pause boundary pending"
    );
    let mut buy_sent = Vec::new();
    live_feed.update(&mut live_game, |input| {
        buy_sent.push(input.clone());
        mixer.input(input.clone());
        let without_refresh_play = match input {
            crate::sound::Input::Events(ev) => crate::sound::Input::Events(
                ev.into_iter()
                    .filter(|e| {
                        !matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name)
                    })
                    .collect(),
            ),
            other => other,
        };
        control_mixer.input(without_refresh_play);
    });
    assert!(!live_feed.has_pending_pause(&live_game));
    let buy_events: Vec<sims_audio::SoundEvent> = buy_sent
        .iter()
        .flat_map(|input| match input {
            crate::sound::Input::Events(ev) => ev.clone(),
            _ => Vec::new(),
        })
        .collect();
    let buy_play_pos = buy_events
        .iter()
        .position(|e| matches!(e, sims_audio::SoundEvent::Play { name, .. } if *name == sound_name))
        .expect("rotation refresh while paused before Buy must emit Play");
    let buy_pause_pos = buy_events
        .iter()
        .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
        .expect("leaving paused Live for Buy must still emit SoundEvent::Pause");
    assert!(
        buy_play_pos < buy_pause_pos,
        "pre-Buy rotation Play ({buy_play_pos}) must precede Pause ({buy_pause_pos}): {buy_events:?}"
    );
    assert_eq!(
        mixer.render(2 * RATE as usize),
        control_mixer.render(2 * RATE as usize),
        "rotation sound before paused Live->Buy transition must be held silent by Pause"
    );
}

#[test]
fn refresh_crossing_dress_event_rebuilds_rendered_body_on_first_frame() {
    use sims_core::F32;
    use sims_sim::animator::Layer;

    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let install = sims_content::Install::detect(&root).expect("detect install");
    let user_dir = install.file("UserData").expect("user data");
    let neighborhood = sims_content::Neighborhood::open(&user_dir).expect("neighborhood");
    let houses = neighborhood.houses().expect("neighborhood houses");
    let house = houses
        .iter()
        .find(|&(&num, _)| neighborhood.family_in(num).is_some())
        .map(|(_, path)| path.clone())
        .expect("an occupied neighborhood house");

    let opts = Options {
        install: root,
        house,
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    };
    let mut game = Game::open(&opts).expect("open house");
    let mut control = Game::open(&opts).expect("open control");
    for g in [&mut game, &mut control] {
        g.resize([800, 600]);
        g.set_mode(Mode::Live);
        let _ = g.apply(Move::ZoomIn);
        let _ = g.apply(Move::ZoomIn);
        let _ = g.run(40);
    }
    let person = game.lot.world().selected().expect("selected Sim");
    let ticks = game.lot.world().ticks as i32;

    let center_on = |g: &mut Game| {
        g.view.camera.walls = sims_render::Walls::Down;
        if let Some(pos) = g.lot.world().objects.get(&person).map(|o| o.position) {
            g.view.camera.origin = [0, 0];
            let screen = sims_render::object_screen(&g.view.camera, &g.lot_shape, pos);
            g.view.camera.origin = [400 - screen[0], 300 - screen[1]];
        }
    };
    let base_saved = game.save().expect("save baseline");

    // Discover real clips in the install that carry a timed `"dress"` event
    // for a known suit (no hardcoded asset names).
    let mut dress_clips = Vec::new();
    for name in game.lot.program().animations.names() {
        let Ok(clip) = game.lot.program().animations.clip(name) else {
            continue;
        };
        let dur = f32::from_bits(clip.duration);
        if !(50.0..=10_000.0).contains(&dur) || clip.frames == 0 || clip.tracks.is_empty() {
            continue;
        }
        'clip_search: for track in &clip.tracks {
            for ev in &track.events {
                if ev.time < 0 || (ev.time as f32) >= dur {
                    continue;
                }
                for (k, v) in &ev.properties {
                    if k == "dress"
                        && !v.is_empty()
                        && game.lot.program().people.suits.contains(v.as_str())
                    {
                        dress_clips.push((
                            clip.name.clone(),
                            clip.duration,
                            clip.frames,
                            clip.tracks.len(),
                            ev.time,
                            v.clone(),
                        ));
                        break 'clip_search;
                    }
                }
            }
        }
    }
    assert!(
        !dress_clips.is_empty(),
        "install should contain at least one clip with a resolvable dress event"
    );

    let arm_clip = |g: &mut Game,
                    clip_name: &str,
                    clip_dur: u32,
                    clip_frames: u32,
                    clip_tracks: usize,
                    event_time_ms: i32| {
        let dur_f = F32::from_bits(clip_dur);
        let mut fg = Layer::start(
            clip_name,
            dur_f,
            clip_frames,
            true,
            clip_tracks,
            false,
            (ticks - 3) * 50,
        );
        fg.mode = 1;
        fg.set_speed(F32::from_f32(1.0));
        fg.update((ticks - 2) * 50).unwrap();
        fg.update((ticks - 1) * 50).unwrap();
        let before_ms = (event_time_ms - 25).max(-1);
        fg.phase = F32::from_f32((before_ms.max(0) as f32) / dur_f.to_f32());
        fg.event_time = before_ms;
        fg.previous_event_time = before_ms - 50;
        let mut w = g.lot.world().clone();
        w.animators
            .get_mut(&person)
            .expect("person animator")
            .foreground = Some(fg);
        let saved = g.lot.save().expect("save").with_world(w);
        g.lot.restore(saved).expect("restore");
    };

    // Pick the first real dress clip whose accessory visibly alters the Sim
    // on Buy Mode rotation (comparing against the same clip posed without the
    // accessory in `World`).
    let mut chosen = None;
    for candidate in &dress_clips {
        let (clip_name, clip_dur, clip_frames, clip_tracks, event_time_ms, accessory) = candidate;
        control.restore(base_saved.clone()).expect("restore probe");
        control.set_mode(Mode::Buy);
        arm_clip(
            &mut control,
            clip_name,
            *clip_dur,
            *clip_frames,
            *clip_tracks,
            *event_time_ms,
        );
        let _ = control.apply(Move::Rotate(true));
        if !control.lot.world().objects[&person]
            .person
            .as_ref()
            .unwrap()
            .accessories
            .iter()
            .any(|a| a.name == *accessory)
        {
            continue;
        }
        center_on(&mut control);
        let dressed = control.render().clone();

        // Strip the accessory while keeping the exact same post-rotation pose.
        let mut stripped_world = control.lot.world().clone();
        stripped_world
            .objects
            .get_mut(&person)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .accessories
            .retain(|a| a.name != *accessory);
        if let Some(outfit) = stripped_world.person_outfits.get_mut(&person) {
            outfit.accessories.retain(|slot| slot.suit != *accessory);
        }
        // Use `base_saved.with_world(...)` so `hydrate_world_aux()` keeps the
        // pre-dress `person_outfits` (without the newly dressed accessory).
        let saved_stripped = base_saved.with_world(stripped_world);
        control
            .lot
            .restore(saved_stripped)
            .expect("restore stripped");
        control.people.refresh(control.lot.world());
        control.invalidate_lot_cache_surface();
        let plain = control.render().clone();
        if dressed.color != plain.color {
            chosen = Some((candidate.clone(), plain));
            break;
        }
    }
    let (
        (clip_name, clip_dur, clip_frames, clip_tracks, event_time_ms, accessory),
        without_accessory,
    ) = chosen.expect("found a real dress clip whose accessory visibly renders on the Sim");

    // Regression check: start from clean `game` in Buy Mode, arm the clip just
    // before the `"dress"` event, render once so `People` holds the pre-dress
    // body, rotate in Buy Mode (`0x4a7f9b -> 0x4b1bda`, no ticks run), and
    // verify the VERY FIRST rendered frame already reflects the dressed accessory.
    game.restore(base_saved).expect("restore game");
    game.set_mode(Mode::Buy);
    arm_clip(
        &mut game,
        &clip_name,
        clip_dur,
        clip_frames,
        clip_tracks,
        event_time_ms,
    );
    center_on(&mut game);
    let _ = game.render();

    assert!(game.apply(Move::Rotate(true)));
    assert!(
        game.lot.world().objects[&person]
            .person
            .as_ref()
            .unwrap()
            .accessories
            .iter()
            .any(|a| a.name == accessory),
        "Buy Mode rotation refresh must commit the timed dress accessory to World"
    );

    center_on(&mut game);
    let first_frame = game.render().clone();
    assert_ne!(
        first_frame.color, without_accessory.color,
        "first rendered frame after Buy Mode rotation refresh must display the dressed accessory"
    );

    // Explicit `people.refresh` + full repaint must match the first frame bit-for-bit.
    game.people.refresh(game.lot.world());
    game.invalidate_lot_cache_surface();
    let after_explicit_refresh = game.render().clone();
    assert_eq!(first_frame.color, after_explicit_refresh.color);
    assert_eq!(first_frame.depth, after_explicit_refresh.depth);
    assert_eq!(first_frame.ids(), after_explicit_refresh.ids());
}

#[test]
fn coop_focus_loss_while_remote_in_buy_mode_does_not_set_explicit_pause() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
    host.resize([800, 600]);
    peer.resize([800, 600]);
    assert_eq!(host.run(1), 1);
    assert_eq!(peer.run(1), 1);

    let mesh = MemoryMesh::new(19);
    let host_tx = mesh.add_node("mem://host-focus");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer-focus");
    let manifest = ManifestDigest([0x6B; 32]);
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

    let pump = |host: &mut Game, peer: &mut Game, steps: usize| {
        for _ in 0..steps {
            let _ = mesh.step_n(4);
            let _ = host.advance(10_000);
            let _ = mesh.step_n(4);
            let _ = peer.advance(10_000);
        }
    };
    pump(&mut host, &mut peer, 40);
    assert!(host.coop_active() && peer.coop_active());
    assert_eq!(host.mode(), Mode::Live);
    assert!(!host.paused());

    let mut feed = crate::sound::Feed::default();
    feed.update(&mut host, |_| {});

    // Remote peer enters Buy Mode: shared lot pauses while host stays in Live
    // Mode and `explicit_pause` remains false.
    peer.set_mode(Mode::Buy);
    pump(&mut host, &mut peer, 25);
    assert_eq!(host.mode(), Mode::Live);
    assert!(host.paused());
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );

    // Host loses focus while remote peer holds Buy Mode pause: must NOT submit
    // a shared `SetPaused(true)` or arm refocus to re-assert `true`.
    assert!(!feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause,
        "focus loss while a remote player holds Buy Mode pause must not set explicit_pause"
    );

    // Remote peer returns to Live Mode while host is still unfocused; lot resumes.
    peer.set_mode(Mode::Live);
    pump(&mut host, &mut peer, 25);
    assert!(!host.paused());

    // Host regains focus: lot must remain unpaused (not re-paused by stale blur state).
    assert!(!feed.set_focused(true, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(
        !host.paused(),
        "regaining focus after remote player exits Buy Mode must leave co-op lot unpaused"
    );

    // Normal unpaused co-op focus loss & regain still pauses and resumes cleanly.
    feed.update(&mut host, |_| {});
    assert!(!feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(host.paused());

    assert!(!feed.set_focused(true, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(!host.paused());

    // Rapid blur-then-refocus before the in-flight `SetPaused(true)` commits
    // must still forward `SetPaused(false)` and settle unpaused.
    feed.update(&mut host, |_| {});
    assert!(!feed.set_focused(false, &mut host, |_| {}));
    assert!(!feed.set_focused(true, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(!host.paused());
    feed.update(&mut host, |_| {});

    let collect_pause_events = |inputs: &[crate::sound::Input]| -> Vec<sims_audio::SoundEvent> {
        inputs
            .iter()
            .flat_map(|input| match input {
                crate::sound::Input::Events(ev) => ev
                    .iter()
                    .filter(|e| {
                        matches!(
                            e,
                            sims_audio::SoundEvent::Pause | sims_audio::SoundEvent::Unpause
                        )
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect()
    };

    // Host blurs and its explicit pause commits; peer then enters Buy before
    // host refocuses. Refocus clears `explicit_pause`, but the mixer must NOT
    // receive `Unpause` while the remote peer still holds the lot paused;
    // `Unpause` arrives only once the peer exits Buy and the lot resumes.
    assert!(!feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    let mut blur_commit_inputs = Vec::new();
    feed.update(&mut host, |input| blur_commit_inputs.push(input));
    assert_eq!(
        collect_pause_events(&blur_commit_inputs),
        vec![sims_audio::SoundEvent::Pause]
    );

    peer.set_mode(Mode::Buy);
    pump(&mut host, &mut peer, 25);
    assert!(host.paused());
    feed.update(&mut host, |_| {});

    let mut refocus_inputs = Vec::new();
    assert!(!feed.set_focused(true, &mut host, |input| refocus_inputs.push(input)));
    // Feed update before `SetPaused(false)` commits must not unpause mixer.
    feed.update(&mut host, |input| refocus_inputs.push(input));
    pump(&mut host, &mut peer, 25);
    // Feed update after `SetPaused(false)` commits must still not unpause mixer
    // while peer holds Buy Mode pause.
    feed.update(&mut host, |input| refocus_inputs.push(input));
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(host.paused());
    assert!(
        !collect_pause_events(&refocus_inputs)
            .iter()
            .any(|e| matches!(e, sims_audio::SoundEvent::Unpause)),
        "refocus clearing explicit_pause while remote peer is in Buy must not emit Unpause: {refocus_inputs:?}"
    );

    peer.set_mode(Mode::Live);
    pump(&mut host, &mut peer, 25);
    assert!(!host.paused());
    let mut resume_inputs = Vec::new();
    feed.update(&mut host, |input| resume_inputs.push(input));
    assert_eq!(
        collect_pause_events(&resume_inputs),
        vec![sims_audio::SoundEvent::Unpause]
    );

    // Reverse in-flight race: host blurs (commits explicit pause), refocuses
    // (submits `SetPaused(false)` in flight), then immediately blurs again
    // before `SetPaused(false)` commits. The second blur must re-submit
    // `SetPaused(true)` so the lot remains paused while unfocused, and a final
    // refocus must resume both the lot and mixer cleanly.
    assert!(!feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(host.paused());
    feed.update(&mut host, |_| {});

    assert!(!feed.set_focused(true, &mut host, |_| {}));
    assert!(!feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause,
        "immediate re-blur while refocus SetPaused(false) is in flight must keep explicit_pause set"
    );
    assert!(
        host.paused(),
        "immediate re-blur while refocus SetPaused(false) is in flight must keep the lot paused"
    );
    feed.update(&mut host, |_| {});

    assert!(!feed.set_focused(true, &mut host, |_| {}));
    pump(&mut host, &mut peer, 25);
    assert!(
        !host
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    assert!(!host.paused());
    let mut final_resume_inputs = Vec::new();
    feed.update(&mut host, |input| final_resume_inputs.push(input));
    assert_eq!(
        collect_pause_events(&final_resume_inputs),
        vec![sims_audio::SoundEvent::Unpause]
    );
}

#[test]
fn coop_focus_pause_edge_cases_quota_ownership_drop_and_mode_boundary() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{CameraRotation, Command, ManifestDigest, MemoryMesh, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let collect_pause_events = |inputs: &[crate::sound::Input]| -> Vec<sims_audio::SoundEvent> {
        inputs
            .iter()
            .flat_map(|input| match input {
                crate::sound::Input::Events(ev) => ev
                    .iter()
                    .filter(|e| {
                        matches!(
                            e,
                            sims_audio::SoundEvent::Pause | sims_audio::SoundEvent::Unpause
                        )
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect()
    };

    // 1. `max_commands_per_peer_per_tick = 1`: host blur commits, then refocus
    //    and immediate re-blur before the next batch must coalesce to zero
    //    commands so neither the simulation ticks nor the mixer unpauses across
    //    any intervening batch.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(23);
        let host_tx = mesh.add_node("mem://host-quota");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-quota");
        let manifest = ManifestDigest([0x71; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    max_commands_per_peer_per_tick: 1,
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

        let pump_one = |host: &mut Game, peer: &mut Game| {
            let _ = mesh.step_n(4);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        };
        for _ in 0..25 {
            pump_one(&mut host, &mut peer);
        }
        assert!(host.coop_active() && peer.coop_active());
        assert!(!host.paused());

        let mut feed = crate::sound::Feed::default();
        feed.update(&mut host, |_| {});

        assert!(!feed.set_focused(false, &mut host, |_| {}));
        for _ in 0..8 {
            pump_one(&mut host, &mut peer);
        }
        assert!(host.paused());
        assert!(
            host.coop
                .session()
                .expect("coop session")
                .time
                .explicit_pause
        );
        feed.update(&mut host, |_| {});

        let paused_ticks = host.lot.world().ticks;
        // Refocus then immediately re-blur before the next batch.
        assert!(!feed.set_focused(true, &mut host, |_| {}));
        assert!(!feed.set_focused(false, &mut host, |_| {}));

        for batch_idx in 0..10 {
            pump_one(&mut host, &mut peer);
            let mut batch_inputs = Vec::new();
            feed.update(&mut host, |input| batch_inputs.push(input));
            assert_eq!(
                host.lot.world().ticks,
                paused_ticks,
                "batch {batch_idx}: coalesced refocus+re-blur must not advance simulation ticks"
            );
            assert!(
                host.paused(),
                "batch {batch_idx}: unfocused lot must stay paused"
            );
            assert!(
                host.coop
                    .session()
                    .expect("coop session")
                    .time
                    .explicit_pause,
                "batch {batch_idx}: explicit_pause must stay set"
            );
            assert!(
                !collect_pause_events(&batch_inputs)
                    .iter()
                    .any(|e| matches!(e, sims_audio::SoundEvent::Unpause)),
                "batch {batch_idx}: coalesced refocus+re-blur must not emit mixer Unpause: {batch_inputs:?}"
            );
        }

        // Final refocus still releases the blur pause cleanly.
        assert!(!feed.set_focused(true, &mut host, |_| {}));
        for _ in 0..8 {
            pump_one(&mut host, &mut peer);
        }
        assert!(!host.paused());
        let mut resume_inputs = Vec::new();
        feed.update(&mut host, |input| resume_inputs.push(input));
        assert_eq!(
            collect_pause_events(&resume_inputs),
            vec![sims_audio::SoundEvent::Unpause]
        );
    }

    // 2, 3, 4 on a standard 2-peer `MemoryMesh` session (`max_commands_per_peer_per_tick = 16`).
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
    host.resize([800, 600]);
    peer.resize([800, 600]);
    assert_eq!(host.run(1), 1);
    assert_eq!(peer.run(1), 1);

    let mesh = MemoryMesh::new(29);
    let host_tx = mesh.add_node("mem://host-edge");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer-edge");
    let manifest = ManifestDigest([0x72; 32]);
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

    let pump_ticks = |host: &mut Game, peer: &mut Game, n: usize| {
        for _ in 0..n {
            let _ = mesh.step_n(4);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
    };
    pump_ticks(&mut host, &mut peer, 25);
    assert!(host.coop_active() && peer.coop_active());

    let mut host_feed = crate::sound::Feed::default();
    let mut peer_feed = crate::sound::Feed::default();
    host_feed.update(&mut host, |_| {});
    peer_feed.update(&mut peer, |_| {});

    // 2. Peer submits `SetPaused(false)` then `SetPaused(true)` in ONE batch
    //    while host's blur pause is committed: host must lose blur ownership
    //    and refocusing host must NOT clear the peer's manual pause.
    assert!(!host_feed.set_focused(false, &mut host, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(host.paused());
    host_feed.update(&mut host, |_| {});

    peer.coop
        .submit_command(Command::SetPaused { paused: false })
        .expect("peer unpause");
    peer.coop
        .submit_command(Command::SetPaused { paused: true })
        .expect("peer re-pause");
    // Deliver both peer commands before host schedules one batch containing both.
    let _ = mesh.step_n(8);
    pump_ticks(&mut host, &mut peer, 8);
    assert!(host.paused());
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause
    );
    host_feed.update(&mut host, |_| {});

    assert!(!host_feed.set_focused(true, &mut host, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause,
        "refocusing host must not clear a peer's manual pause established after SetPaused(false)+SetPaused(true) in one batch"
    );
    assert!(host.paused());

    // Clear the peer's manual pause before probe 3.
    peer.coop
        .submit_command(Command::SetPaused { paused: false })
        .expect("peer clear manual pause");
    pump_ticks(&mut host, &mut peer, 8);
    assert!(!host.paused());
    host_feed.update(&mut host, |_| {});
    peer_feed.update(&mut peer, |_| {});

    // 3. Fill the host's 64-command ingress queue for peer, then blur peer so
    //    its `AcquireFocusPause` is dropped at host ingress (`CommandDropped`).
    //    While peer stays blurred, `CommandDropped` preserves blur intent and
    //    retries once a batch drains an ingress slot, pausing both players;
    //    refocusing then resumes cleanly.
    for i in 0..64u8 {
        peer.coop
            .submit_command(Command::SetCameraRotation {
                rotation: CameraRotation::new(i % 4),
            })
            .expect("fill ingress queue");
    }
    // Deliver all 64 commands to host ingress WITHOUT scheduling host ticks yet.
    for _ in 0..16 {
        let _ = mesh.step_n(16);
        let _ = host.coop_poll();
    }
    // Blur peer and flush its staged focus pause onto the wire; host drops it
    // because peer's ingress queue is full (64/64) and sends `CommandDropped`.
    assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
    let _ = peer.coop_pump(false, true).expect("peer flush blur");
    for _ in 0..8 {
        let _ = mesh.step_n(8);
        let _ = host.coop_poll();
        let _ = mesh.step_n(8);
        let _ = peer.coop_poll();
    }
    // Drain all 64 queued commands plus the retried `AcquireFocusPause`.
    pump_ticks(&mut host, &mut peer, 16);
    assert!(
        !peer.coop.has_pending_local_pause(),
        "retried AcquireFocusPause after CommandDropped must commit cleanly"
    );
    assert!(
        host.paused() && peer.paused(),
        "still-blurred peer must retry dropped AcquireFocusPause once ingress drains"
    );
    assert!(
        peer.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause_is_focus
    );

    // Refocusing releases the retried blur pause cleanly, and a subsequent
    // blur/refocus cycle pauses and resumes both players.
    assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(!host.paused() && !peer.paused());
    assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause,
        "peer blur after recovering from ingress drop must pause the lot"
    );
    assert!(host.paused() && peer.paused());
    assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(!host.paused() && !peer.paused());
    host_feed.update(&mut host, |_| {});
    peer_feed.update(&mut peer, |_| {});

    // 4. Co-op mode boundary reconciliation: return from Buy to Live while the
    //    lot is explicitly paused, then commit both the mode change and a peer
    //    unpause BEFORE `Feed::update()`. The feed must reconcile its pending
    //    boundary with the latest committed effective state (`Unpause`, not a
    //    stale pre-commit `Pause`) and leave no stale pause pending.
    peer.coop
        .submit_command(Command::SetPaused { paused: true })
        .expect("peer explicit pause");
    host.set_mode(Mode::Buy);
    pump_ticks(&mut host, &mut peer, 8);
    assert_eq!(host.mode(), Mode::Buy);
    assert!(host.paused());
    host_feed.update(&mut host, |_| {});

    // Host returns to Live while explicitly paused; under authoritative co-op
    // mode syncing the HUD switches once `SetMode(Live)` commits and marks the
    // audio pause boundary (`pending_audio_pause`).
    host.set_mode(Mode::Live);
    assert_eq!(host.mode(), Mode::Buy);
    pump_ticks(&mut host, &mut peer, 8);
    assert_eq!(host.mode(), Mode::Live);
    assert!(host.paused());
    assert!(host_feed.has_pending_pause(&host));
    // Peer unpauses and commits before `host_feed.update()`.
    peer.coop
        .submit_command(Command::SetPaused { paused: false })
        .expect("peer unpause before host feed update");
    pump_ticks(&mut host, &mut peer, 8);
    assert!(!host.paused());

    let mut mode_reconcile_inputs = Vec::new();
    host_feed.update(&mut host, |input| mode_reconcile_inputs.push(input));
    assert_eq!(
        collect_pause_events(&mode_reconcile_inputs),
        vec![sims_audio::SoundEvent::Unpause],
        "pending Buy->Live boundary must reconcile to Unpause after peer unpause commits: {mode_reconcile_inputs:?}"
    );
    assert!(!host_feed.has_pending_pause(&host));
}

#[test]
fn coop_focus_pause_wakeup_same_batch_and_failover() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{Command, ManifestDigest, MemoryMesh, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let collect_pause_events = |inputs: &[crate::sound::Input]| -> Vec<sims_audio::SoundEvent> {
        inputs
            .iter()
            .flat_map(|input| match input {
                crate::sound::Input::Events(ev) => ev
                    .iter()
                    .filter(|e| {
                        matches!(
                            e,
                            sims_audio::SoundEvent::Pause | sims_audio::SoundEvent::Unpause
                        )
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect()
    };

    // 1. Host wakeup before the pacing deadline (`advance_while(0, 0, ...)`)
    //    with `max_commands_per_peer_per_tick = 1` must keep the staged focus
    //    release cancellable until a due batch can actually stamp it.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(31);
        let host_tx = mesh.add_node("mem://host-wakeup");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-wakeup");
        let manifest = ManifestDigest([0x73; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    max_commands_per_peer_per_tick: 1,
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

        let pump_one = |host: &mut Game, peer: &mut Game| {
            let _ = mesh.step_n(4);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        };
        for _ in 0..25 {
            pump_one(&mut host, &mut peer);
        }
        let mut feed = crate::sound::Feed::default();
        feed.update(&mut host, |_| {});

        assert!(!feed.set_focused(false, &mut host, |_| {}));
        for _ in 0..8 {
            pump_one(&mut host, &mut peer);
        }
        assert!(host.paused());
        feed.update(&mut host, |_| {});

        let paused_ticks = host.lot.world().ticks;
        // Refocus, run a zero-elapsed host wakeup before any batch is due, then
        // re-blur before the pacing deadline arrives.
        assert!(!feed.set_focused(true, &mut host, |_| {}));
        let _ = host.advance_while(0, 0, |_| true);
        assert!(!feed.set_focused(false, &mut host, |_| {}));

        for batch_idx in 0..10 {
            pump_one(&mut host, &mut peer);
            let mut batch_inputs = Vec::new();
            feed.update(&mut host, |input| batch_inputs.push(input));
            assert_eq!(
                host.lot.world().ticks,
                paused_ticks,
                "batch {batch_idx}: host wakeup before deadline must not defeat focus coalescing"
            );
            assert!(host.paused());
            assert!(
                !collect_pause_events(&batch_inputs)
                    .iter()
                    .any(|e| matches!(e, sims_audio::SoundEvent::Unpause)),
                "batch {batch_idx}: unexpected mixer Unpause after wakeup-coalesced re-blur"
            );
        }
    }

    // 2. Same-batch peer manual pause vs host refocus + 3. Host promotion
    //    preserving a peer's committed focus pause.
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
    host.resize([800, 600]);
    peer.resize([800, 600]);
    assert_eq!(host.run(1), 1);
    assert_eq!(peer.run(1), 1);

    let mesh = MemoryMesh::new(37);
    let host_tx = mesh.add_node("mem://host-same-batch");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer-same-batch");
    let manifest = ManifestDigest([0x74; 32]);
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

    let pump_ticks = |host: &mut Game, peer: &mut Game, n: usize| {
        for _ in 0..n {
            let _ = mesh.step_n(4);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
    };
    pump_ticks(&mut host, &mut peer, 25);
    assert!(host.coop_active() && peer.coop_active());
    let peer_id = peer.coop.local_player_id().expect("peer id");

    let mut host_feed = crate::sound::Feed::default();
    let mut peer_feed = crate::sound::Feed::default();
    host_feed.update(&mut host, |_| {});
    peer_feed.update(&mut peer, |_| {});

    // 2. Host commits blur pause; deliver peer's `SetPaused(false)` and
    //    `SetPaused(true)` into host ingress; refocus host; then schedule ONE
    //    batch containing all three commands. `ReleaseFocusPause` must be
    //    ignored so peer's manual pause survives.
    assert!(!host_feed.set_focused(false, &mut host, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(host.paused());

    peer.coop
        .submit_command(Command::SetPaused { paused: false })
        .expect("peer unpause");
    peer.coop
        .submit_command(Command::SetPaused { paused: true })
        .expect("peer re-pause");
    for _ in 0..4 {
        let _ = mesh.step_n(4);
        let _ = host.coop_poll();
    }
    assert!(!host_feed.set_focused(true, &mut host, |_| {}));
    pump_ticks(&mut host, &mut peer, 4);
    assert!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause,
        "same-batch host refocus ReleaseFocusPause must not clear peer's manual pause"
    );
    assert_eq!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause_by,
        Some(peer_id)
    );
    assert!(host.paused());

    // Clear peer's manual pause before failover probe.
    peer.coop
        .submit_command(Command::SetPaused { paused: false })
        .expect("peer resume");
    pump_ticks(&mut host, &mut peer, 8);
    assert!(!host.paused() && !peer.paused());
    peer_feed.update(&mut peer, |_| {});

    // 3. Peer blurs and its focus pause commits; original host leaves and peer
    //    is promoted to Host; refocusing the promoted peer must preserve its
    //    committed focus-pause identity and resume the lot cleanly.
    assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
    pump_ticks(&mut host, &mut peer, 8);
    assert!(peer.paused());
    assert_eq!(
        peer.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause_by,
        Some(peer_id)
    );
    peer_feed.update(&mut peer, |_| {});

    host.leave_coop();
    for _ in 0..20 {
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(true, true).expect("peer failover pump");
        if peer.coop.is_host() {
            break;
        }
    }
    assert!(peer.coop.is_host(), "peer must be promoted to host");
    assert!(
        peer.paused(),
        "promoted host must retain its committed blur pause while still unfocused"
    );
    peer_feed.update(&mut peer, |_| {});

    assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(true, true).expect("promoted host resume");
    }
    assert!(
        !peer
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause,
        "refocusing promoted host must clear its preserved committed blur pause"
    );
    assert!(!peer.paused());
    let mut promoted_resume_inputs = Vec::new();
    peer_feed.update(&mut peer, |input| promoted_resume_inputs.push(input));
    assert_eq!(
        collect_pause_events(&promoted_resume_inputs),
        vec![sims_audio::SoundEvent::Unpause]
    );
}

#[test]
fn coop_focus_pause_r6_promotion_snapshot_drop_same_batch_and_budget() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{
        Command, DialogAnswer, MAX_WIRE_FRAME_BYTES, ManifestDigest, MemoryMesh, SessionConfig,
        SimSpeed, Transport,
    };

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let collect_pause_events = |inputs: &[crate::sound::Input]| -> Vec<sims_audio::SoundEvent> {
        inputs
            .iter()
            .flat_map(|input| match input {
                crate::sound::Input::Events(ev) => ev
                    .iter()
                    .filter(|e| {
                        matches!(
                            e,
                            sims_audio::SoundEvent::Pause | sims_audio::SoundEvent::Unpause
                        )
                    })
                    .cloned()
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect()
    };

    // 1. Refocus intent preserved across host promotion: peer's blur pause
    //    commits, peer refocuses (release sent in flight), host leaves BEFORE
    //    the release commits -> promoted host must reissue the release and
    //    resume cleanly.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(41);
        let host_tx = mesh.add_node("mem://host-r6-promo");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-r6-promo");
        let manifest = ManifestDigest([0x75; 32]);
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(4);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(4);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 8);
        assert!(peer.paused());
        peer_feed.update(&mut peer, |_| {});

        // Refocus peer and transmit `ReleaseFocusPause`, then disconnect host
        // BEFORE the host stamps or commits that release.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        let _ = peer.coop_pump(false, true).expect("peer send release");
        host.leave_coop();
        for _ in 0..25 {
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(true, true).expect("promoted host pump");
            if peer.coop.is_host() && !peer.paused() {
                break;
            }
        }
        assert!(peer.coop.is_host());
        assert!(
            !peer.paused(),
            "refocus release in flight across host promotion must be reissued and resume the lot"
        );
        let mut resume_inputs = Vec::new();
        peer_feed.update(&mut peer, |input| resume_inputs.push(input));
        assert_eq!(
            collect_pause_events(&resume_inputs),
            vec![sims_audio::SoundEvent::Unpause]
        );
    }

    // 2. Delivered `CommandDropped` for `ReleaseFocusPause` at quota 1 (32
    //    speed commands filling peer ingress): peer must restage and retry the
    //    release once the queue begins draining, resuming the lot.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(43);
        let host_tx = mesh.add_node("mem://host-r6-drop-rel");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-r6-drop-rel");
        let manifest = ManifestDigest([0x76; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    max_commands_per_peer_per_tick: 1,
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(4);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(4);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 8);
        assert!(peer.paused() && host.paused());

        // Fill peer's 32-command ingress queue (quota 1 -> max_queued = 32)
        // without stepping host ticks.
        for _ in 0..32 {
            peer.coop
                .submit_command(Command::SetSpeed {
                    speed: SimSpeed::NORMAL,
                })
                .expect("fill speed queue");
        }
        for _ in 0..16 {
            let _ = mesh.step_n(8);
            let _ = host.coop_poll();
        }
        // Refocus peer: `ReleaseFocusPause` hits full host ingress, is dropped,
        // and host sends `CommandDropped`.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        let _ = peer.coop_pump(false, true).expect("peer send release");
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
        }
        // Pump to drain the 32 speed commands: peer must restage and retry
        // `ReleaseFocusPause`, resuming the lot once ingress has room.
        pump(&mut host, &mut peer, 45);
        assert!(
            !host.paused() && !peer.paused(),
            "dropped ReleaseFocusPause must restage and resume once ingress drains"
        );
    }

    // 3. Same-epoch snapshot before host stamps accepted peer blur pause:
    //    at quota 1, deliver a camera command + peer's `AcquireFocusPause` to
    //    host ingress, diverge peer, schedule Tick T (stamping only the camera
    //    command and triggering a drift snapshot at Tick T while
    //    `AcquireFocusPause` remains unstamped at host), then restore snapshot
    //    and apply Tick T+1. Refocusing peer afterwards must resume the lot.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(45);
        let host_tx = mesh.add_node("mem://host-r6-snap");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-r6-snap");
        let manifest = ManifestDigest([0x78; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    max_commands_per_peer_per_tick: 1,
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(4);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(4);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        let before_restores = peer.coop.snapshot_restore_count();
        // Queue camera command first, then peer blur (`AcquireFocusPause`), and
        // deliver BOTH to host ingress while peer is Ready.
        peer.coop
            .submit_command(Command::SetCameraRotation {
                rotation: sims_net::CameraRotation::new(1),
            })
            .expect("peer camera cmd");
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        let _ = peer.coop_pump(false, true).expect("peer send blur");
        for _ in 0..6 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
        }

        // Diverge peer's lot, then schedule Tick T (stamps only the camera
        // command at quota 1; `AcquireFocusPause` stays unstamped in host
        // ingress). Peer steps Tick T and reports the drifted fingerprint ->
        // host streams a same-epoch snapshot at Tick T before Tick T+1 stamps
        // `AcquireFocusPause`.
        let _ = peer.lot_mut().step();
        let _ = host.coop_pump(true, true).expect("host tick T");
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true).expect("peer tick T drift");
        for _ in 0..12 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
            if peer.coop.snapshot_restore_count() > before_restores {
                break;
            }
        }
        assert!(
            peer.coop.snapshot_restore_count() > before_restores,
            "drift must restore a same-epoch snapshot before AcquireFocusPause is stamped"
        );
        assert!(
            !peer.paused(),
            "snapshot at Tick T must precede Tick T+1 where AcquireFocusPause lands"
        );

        // Now schedule Tick T+1 and let peer apply the newer batch containing
        // `AcquireFocusPause`.
        pump(&mut host, &mut peer, 8);
        assert!(
            peer.paused() && host.paused(),
            "peer blur pause committed in newer batch after same-epoch snapshot must hold the lot paused"
        );
        assert!(
            peer.coop
                .session()
                .expect("coop session")
                .time
                .explicit_pause_is_focus
        );
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 8);
        assert!(
            !peer.paused() && !host.paused(),
            "refocus after same-epoch snapshot + focus pause commit must resume the lot"
        );
    }

    // 4, 5 on a standard 2-peer session:
    //   - Host blur after peer manual pause in the same batch
    //   - Encoded batch byte budget keeping staged host release cancellable
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
    host.resize([800, 600]);
    peer.resize([800, 600]);
    assert_eq!(host.run(1), 1);
    assert_eq!(peer.run(1), 1);

    let mesh = MemoryMesh::new(47);
    let host_tx = mesh.add_node("mem://host-r6-combo");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer-r6-combo");
    let manifest = ManifestDigest([0x77; 32]);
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

    let pump = |host: &mut Game, peer: &mut Game, n: usize| {
        for _ in 0..n {
            let _ = mesh.step_n(4);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
    };
    pump(&mut host, &mut peer, 25);
    let peer_id = peer.coop.local_player_id().expect("peer id");
    let mut host_feed = crate::sound::Feed::default();
    host_feed.update(&mut host, |_| {});

    // 4. Host blur in same batch after peer manual pause must NOT take
    //    ownership of the peer's manual pause.
    peer.coop
        .submit_command(Command::SetPaused { paused: true })
        .expect("peer manual pause");
    for _ in 0..4 {
        let _ = mesh.step_n(4);
        let _ = host.coop_poll();
    }
    assert!(!host_feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 4);
    let time_after = &host.coop.session().expect("coop session").time;
    assert!(time_after.explicit_pause);
    assert_eq!(time_after.explicit_pause_by, Some(peer_id));
    assert!(
        !time_after.explicit_pause_is_focus,
        "host blur in same batch after peer manual pause must not steal focus ownership"
    );
    // Refocusing host must leave peer's manual pause untouched.
    assert!(!host_feed.set_focused(true, &mut host, |_| {}));
    pump(&mut host, &mut peer, 6);
    assert!(host.paused());
    assert_eq!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause_by,
        Some(peer_id)
    );

    // Clear peer's manual pause before probe 5.
    peer.coop
        .submit_command(Command::SetPaused { paused: false })
        .expect("peer resume");
    pump(&mut host, &mut peer, 6);
    assert!(!host.paused());
    host_feed.update(&mut host, |_| {});

    // 5. Encoded batch byte budget: host owns committed blur pause; queue two
    //    large valid commands exceeding `max_batch_bytes` together; refocus
    //    before Batch 1, then re-blur before Batch 2 -> Batch 1 defers cmd 2
    //    without stamping or enqueuing `ReleaseFocusPause`, so re-blur cancels
    //    it cleanly and `explicit_pause_gen` never advances.
    assert!(!host_feed.set_focused(false, &mut host, |_| {}));
    pump(&mut host, &mut peer, 6);
    assert!(host.paused());
    host_feed.update(&mut host, |_| {});
    let gen_before = host
        .coop
        .session()
        .expect("coop session")
        .time
        .explicit_pause_gen;
    let ticks_before = host.lot.world().ticks;

    let big_text = "y".repeat(MAX_WIRE_FRAME_BYTES / 2);
    let make_big = |prompt| Command::AnswerNonModalPrompt {
        prompt,
        caller: 1,
        operands: [0; 8],
        answer: DialogAnswer {
            status: 1,
            bitmap_id: None,
            text: Some(big_text.clone()),
        },
    };
    host.coop.submit_command(make_big(10)).expect("big cmd 1");
    host.coop.submit_command(make_big(11)).expect("big cmd 2");
    assert!(!host_feed.set_focused(true, &mut host, |_| {}));
    // Schedule Batch 1: stamps big cmd 1, defers big cmd 2 due to byte budget,
    // and must keep `WantRelease` unstamped and cancellable.
    let _ = host.coop_pump(true, true).expect("host batch 1");
    let _ = mesh.step_n(4);
    let _ = peer.coop_pump(false, true).expect("peer batch 1");
    // Re-blur BEFORE Batch 2.
    assert!(!host_feed.set_focused(false, &mut host, |_| {}));
    let mut batch_inputs = Vec::new();
    for _ in 0..6 {
        let _ = mesh.step_n(4);
        let _ = host.coop_pump(true, true).expect("host follow-up");
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true).expect("peer follow-up");
        host_feed.update(&mut host, |input| batch_inputs.push(input));
    }
    assert_eq!(
        host.coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause_gen,
        gen_before,
        "byte-budget-deferred host release cancelled by re-blur must not advance explicit_pause_gen"
    );
    assert_eq!(host.lot.world().ticks, ticks_before);
    assert!(host.paused());
    assert!(
        !collect_pause_events(&batch_inputs)
            .iter()
            .any(|e| matches!(e, sims_audio::SoundEvent::Unpause)),
        "cancelled byte-budget-deferred release must not emit mixer Unpause"
    );
}

#[test]
fn coop_focus_pause_snapshot_cutoff_retains_newer_and_prunes_ignored_submissions() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{CameraRotation, Command, ManifestDigest, MemoryMesh, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. Peer owns focus pause `G`, refocuses (`ReleaseFocusPause(G)`), blurs
    //    again (second `AcquireFocusPause`), and restores a same-epoch snapshot
    //    that still holds `G` while BOTH commands remain queued at host for
    //    newer ticks. Snapshot cutoff must retain BOTH in FIFO order so a
    //    pre-commit refocus stages `WantRelease` and resumes both players once
    //    the queued release + second acquire commit.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(53);
        let host_tx = mesh.add_node("mem://host-r7-retain");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-r7-retain");
        let manifest = ManifestDigest([0x79; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    max_commands_per_peer_per_tick: 1,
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(4);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(4);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Commit peer's focus pause G.
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 8);
        assert!(peer.paused() && host.paused());
        assert!(
            peer.coop
                .session()
                .expect("coop session")
                .time
                .explicit_pause_is_focus
        );
        let gen_g = peer
            .coop
            .session()
            .expect("coop session")
            .time
            .explicit_pause_gen;

        let before_restores = peer.coop.snapshot_restore_count();
        // Queue: (1) camera cmd for Tick T, (2) ReleaseFocusPause(G) for T+1,
        // (3) second AcquireFocusPause for T+2. Deliver all 3 to host ingress.
        peer.coop
            .submit_command(Command::SetCameraRotation {
                rotation: CameraRotation::new(2),
            })
            .expect("camera cmd");
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        let _ = peer.coop_pump(false, true).expect("send release");
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        let _ = peer.coop_pump(false, true).expect("send second acquire");
        for _ in 0..6 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
        }

        // Diverge peer, schedule Tick T (stamps only camera cmd at quota 1;
        // ReleaseFocusPause(G) and second AcquireFocusPause stay queued), and
        // restore the same-epoch snapshot at Tick T (still holding G).
        let _ = peer.lot_mut().step();
        let _ = host.coop_pump(true, true).expect("host tick T");
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true).expect("peer drift report");
        for _ in 0..12 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
            if peer.coop.snapshot_restore_count() > before_restores {
                break;
            }
        }
        assert!(peer.coop.snapshot_restore_count() > before_restores);
        assert_eq!(
            peer.coop
                .session()
                .expect("coop session")
                .time
                .explicit_pause_gen,
            gen_g,
            "restored snapshot must still hold original focus pause G"
        );
        assert!(
            peer.coop.has_pending_local_pause(),
            "snapshot cutoff must retain queued Release(G) + second Acquire for ticks > at_tick"
        );

        // Refocus peer BEFORE the queued Release(G) and second Acquire commit:
        // must stage WantRelease and resume both players once newer batches apply.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 16);
        assert!(
            !host.paused() && !peer.paused(),
            "pre-commit refocus after snapshot retaining second Acquire must resume both players"
        );
    }

    // 2. Host manual pause causes peer's `AcquireFocusPause` to be ignored in
    //    Tick T; peer restores a same-epoch snapshot covering Tick T BEFORE
    //    applying Tick T's batch. Snapshot cutoff must prune the already-resolved
    //    ignored Acquire so after host unpauses, a fresh blur on peer sends a
    //    new AcquireFocusPause and pauses both players.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(59);
        let host_tx = mesh.add_node("mem://host-r7-prune");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://peer-r7-prune");
        let manifest = ManifestDigest([0x7A; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    max_commands_per_peer_per_tick: 1,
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(4);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(4);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});
        let before_restores = peer.coop.snapshot_restore_count();

        // Queue: host manual pause, peer camera cmd (Tick T-1 at quota 1), and
        // peer blur `AcquireFocusPause` (Tick T at quota 1). Deliver both peer
        // commands to host ingress while peer is Ready.
        host.coop
            .submit_command(Command::SetPaused { paused: true })
            .expect("host manual pause");
        peer.coop
            .submit_command(Command::SetCameraRotation {
                rotation: CameraRotation::new(3),
            })
            .expect("peer camera cmd");
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        let _ = peer.coop_pump(false, true).expect("peer send acquire");
        for _ in 0..6 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
        }
        assert!(peer.coop.has_pending_local_pause());

        // Diverge peer before Tick T-1. Host schedules and applies BOTH Tick T-1
        // (host manual pause + peer camera cmd) and Tick T (peer's IGNORED
        // `AcquireFocusPause`, advancing host's `host_applied_peer_seq` past it).
        let _ = peer.lot_mut().step();
        let _ = host.coop_pump(true, true).expect("host tick T-1");
        let _ = host.coop_pump(true, true).expect("host tick T");
        assert!(host.paused());
        assert!(
            !host
                .coop
                .session()
                .expect("coop session")
                .time
                .explicit_pause_is_focus
        );

        // Deliver Tick T-1 and Tick T batches to peer, then step ONLY Tick T-1
        // on peer so peer sends a drifted TickAck(T-1) WITHOUT applying Tick T!
        let _ = mesh.step_n(4);
        let _ = peer.coop_poll();
        let stepped = peer
            .coop
            .step_next_batch(&mut peer.lot, true)
            .expect("peer step tick T-1");
        assert!(stepped.is_some());
        assert!(
            peer.coop.has_pending_local_pause(),
            "peer has not applied Tick T yet, so AcquireFocusPause is still pending"
        );

        // Deliver peer's drifted TickAck(T-1) to host (currently at Tick T):
        // host streams a snapshot at `at_tick = T` covering the ignored Acquire,
        // and peer restores it (discarding buffered Tick T batch).
        for _ in 0..16 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
            if peer.coop.snapshot_restore_count() > before_restores {
                break;
            }
        }
        assert!(
            peer.coop.snapshot_restore_count() > before_restores,
            "peer must restore snapshot covering ignored AcquireFocusPause"
        );
        assert!(
            !peer.coop.has_pending_local_pause(),
            "snapshot cutoff must prune the already-resolved ignored AcquireFocusPause"
        );

        // Host unpauses; both players resume.
        host.coop
            .submit_command(Command::SetPaused { paused: false })
            .expect("host unpause");
        pump(&mut host, &mut peer, 8);
        assert!(!host.paused() && !peer.paused());

        // Fresh blur cycle on peer must NOT be blocked by a stale pending entry.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 8);
        assert!(
            host.paused() && peer.paused(),
            "fresh peer blur after snapshot pruned ignored Acquire must pause both players"
        );
        assert!(
            peer.coop
                .session()
                .expect("coop session")
                .time
                .explicit_pause_is_focus
        );
    }
}

#[test]
fn coop_focus_pause_r8_failover_refocus_and_sync_dropped_acquire() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, PlayerRole, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. Three-player host failover: guest (P3) blurs and refocuses before
    //    receiving its pause batch, while P2 (next host) has already applied
    //    that batch. When P1 leaves and P2 takes over, P3 enters Syncing and
    //    pumps before the takeover snapshot installs. `WantRelease` must NOT
    //    be cleared against P3's stale pre-snapshot state; once the takeover
    //    snapshot restores P3's focus pause, P3 releases it and both resume.
    {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }

        let mesh = MemoryMesh::new(81);
        let p1_tx = mesh.add_node("mem://r8-p1");
        let p1_addr = p1_tx.local_address().clone();
        let p2_tx = mesh.add_node("mem://r8-p2");
        let p3_tx = mesh.add_node("mem://r8-p3");
        let manifest = ManifestDigest([0x81; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(p1_tx),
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
        .expect("p1 host");
        p2.coop_start_join_with_transport(
            CoopTransport::memory(p2_tx),
            p1_addr.clone(),
            manifest,
            "PeerA",
        )
        .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(p3_tx), p1_addr, manifest, "PeerB")
            .expect("p3 join");

        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(!p1.paused() && !p2.paused() && !p3.paused());

        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs and sends `AcquireFocusPause` to P1, then immediately
        // refocuses (staging `WantRelease`) BEFORE receiving the pause batch.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        let _ = p3.coop_pump(false, true).expect("p3 send acquire");
        for _ in 0..4 {
            let _ = mesh.step_n(4);
            let _ = p1.coop_poll();
        }
        assert!(!p3_feed.set_focused(true, &mut p3, |_| {}));
        assert!(!p3.paused());

        // P1 schedules and applies the batch containing P3's AcquireFocusPause;
        // P2 receives and applies it, while P3 does NOT poll it before P1 dies!
        let _ = p1.coop_pump(true, true).expect("p1 schedule pause");
        let _ = mesh.step_n(4);
        let _ = p2.coop_pump(false, true).expect("p2 apply pause");
        assert!(p1.paused() && p2.paused() && !p3.paused());
        assert!(
            p2.coop
                .session()
                .expect("p2 session")
                .time
                .explicit_pause_is_focus
        );

        // P1 disconnects; P2 promotes to Host at `tick > p3.tick`.
        p1.leave_coop();
        let before_p3_restores = p3.coop.snapshot_restore_count();
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            if p2.coop.node().is_some_and(|n| n.role() == PlayerRole::Host) {
                break;
            }
        }
        assert_eq!(
            p2.coop.node().expect("p2 node").role(),
            PlayerRole::Host,
            "P2 must promote to host"
        );

        // Let P3 receive HostTakeover (entering Syncing) and pump BEFORE the
        // takeover snapshot finishes installing, exercising the pre-snapshot
        // `flush_staged_focus_pause` path.
        for _ in 0..4 {
            let _ = mesh.step_n(2);
            let _ = p3.coop_pump(false, true).expect("p3 pre-snapshot pump");
            let _ = p2.coop_poll();
            if p3.coop.node().is_some_and(|n| n.is_syncing()) {
                // Pump P3 again while syncing to verify WantRelease is kept.
                let _ = p3.coop_pump(false, true).expect("p3 syncing pump");
                break;
            }
        }

        // Complete takeover snapshot installation and pump P2 + P3.
        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 new host pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 post-takeover pump");
        }
        assert!(
            p3.coop.snapshot_restore_count() > before_p3_restores,
            "P3 must install P2's takeover snapshot"
        );
        assert!(
            !p2.paused() && !p3.paused(),
            "refocused guest P3 must release its focus pause after takeover snapshot restore"
        );
    }

    // 2. Two-player same-epoch resync: host starts snapshot transfer (marking
    //    peer Syncing) before peer receives SnapshotHeader; peer blurs and
    //    host drops `AcquireFocusPause` (`CommandDropped`). After snapshot
    //    installation, peer retries `AcquireFocusPause` and both players pause.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        host.resize([800, 600]);
        peer.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        assert_eq!(peer.run(1), 1);

        let mesh = MemoryMesh::new(82);
        let host_tx = mesh.add_node("mem://r8-sync-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r8-sync-peer");
        let manifest = ManifestDigest([0x82; 32]);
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

        for _ in 0..25 {
            let _ = mesh.step_n(4);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(4);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
        assert!(!host.paused() && !peer.paused());

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});
        let before_restores = peer.coop.snapshot_restore_count();

        // Diverge peer and deliver its drifted TickAck to host so host enters
        // Syncing for peer and begins streaming snapshot chunks BEFORE peer
        // polls SnapshotHeader.
        let _ = peer.lot_mut().step();
        let _ = host.coop_pump(true, true).expect("host tick");
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true).expect("peer drift report");
        let _ = mesh.step_n(4);
        let _ = host.coop_poll();

        // Peer has NOT polled SnapshotHeader yet (still thinks it is Ready):
        // blur peer and send `AcquireFocusPause` directly into host's Syncing
        // gate so host replies with `CommandDropped`.
        assert!(!peer.coop.node().expect("peer node").is_syncing());
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        peer.coop
            .flush_staged_focus_pause()
            .expect("peer submit acquire before receiving SnapshotHeader");
        assert!(peer.coop.has_pending_local_pause());

        // Deliver dropped Acquire to host (emits CommandDropped), install
        // snapshot on peer, and pump both until peer's retried Acquire commits.
        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
        assert!(
            peer.coop.snapshot_restore_count() > before_restores,
            "peer must complete same-epoch snapshot resync"
        );
        assert!(
            host.paused() && peer.paused(),
            "blur acquire dropped during same-epoch resync must retry and pause both players"
        );
        assert!(
            peer.coop
                .session()
                .expect("peer session")
                .time
                .explicit_pause_is_focus
        );
    }
}

#[test]
fn coop_focus_pause_r9_failover_rollback_applied_release_acquire_and_manual_override() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{Command, ManifestDigest, MemoryMesh, PlayerRole, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    let start_three = |seed: u64, tag: u8| {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(seed);
        let p1_tx = mesh.add_node(format!("mem://r9-{tag}-p1"));
        let p1_addr = p1_tx.local_address().clone();
        let p2_tx = mesh.add_node(format!("mem://r9-{tag}-p2"));
        let p3_tx = mesh.add_node(format!("mem://r9-{tag}-p3"));
        let manifest = ManifestDigest([tag; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(p1_tx),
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
        .expect("p1 host");
        p2.coop_start_join_with_transport(
            CoopTransport::memory(p2_tx),
            p1_addr.clone(),
            manifest,
            "PeerA",
        )
        .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(p3_tx), p1_addr, manifest, "PeerB")
            .expect("p3 join");

        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(!p1.paused() && !p2.paused() && !p3.paused());
        (mesh, p1, p2, p3)
    };

    // 1. Focused guest whose already-applied `ReleaseFocusPause` is rolled back
    //    by an earlier-tick takeover snapshot must re-release its restored
    //    focus pause so both surviving players resume.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(91, 0x91);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs and all three apply P3's focus pause.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(p1.paused() && p2.paused() && p3.paused());

        // P3 refocuses; P1 and P3 apply `ReleaseFocusPause`, while P2 does NOT
        // poll that batch before P1 leaves (P2 stays paused on P3's focus gen).
        assert!(!p3_feed.set_focused(true, &mut p3, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 release pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 release pump");
            if !p3.paused() && !p3.coop.has_pending_local_pause() {
                break;
            }
        }
        assert!(!p1.paused() && p2.paused() && !p3.paused());
        assert!(!p3.coop.has_pending_local_pause());

        // P1 leaves; P2 promotes at the earlier paused tick and sends a
        // takeover snapshot rolling P3's release back.
        let before_restores = p3.coop.snapshot_restore_count();
        p1.leave_coop();
        for _ in 0..40 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(
            p2.coop.node().expect("p2 node").role(),
            PlayerRole::Host,
            "P2 must promote to host"
        );
        assert!(
            p3.coop.snapshot_restore_count() > before_restores,
            "P3 must install P2's earlier-tick takeover snapshot"
        );
        assert!(
            !p2.paused() && !p3.paused(),
            "focused guest P3 must re-release its rolled-back focus pause after takeover"
        );
    }

    // 2. Unfocused guest whose already-applied `AcquireFocusPause` is rolled
    //    back by an earlier-tick takeover snapshot must re-acquire so both
    //    surviving players stay paused.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(92, 0x92);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs; P1 and P3 apply `AcquireFocusPause` (clearing P3's pending
        // queue), while P2 does NOT poll that batch before P1 leaves.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 acquire pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 acquire pump");
            if p3.paused() && !p3.coop.has_pending_local_pause() {
                break;
            }
        }
        assert!(p1.paused() && !p2.paused() && p3.paused());
        assert!(!p3.coop.has_pending_local_pause());

        // P1 leaves; P2 promotes at the earlier unpaused tick and sends a
        // takeover snapshot rolling P3's acquire back.
        let before_restores = p3.coop.snapshot_restore_count();
        p1.leave_coop();
        for _ in 0..40 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(
            p3.coop.snapshot_restore_count() > before_restores,
            "P3 must install P2's earlier-tick takeover snapshot"
        );
        assert!(
            p2.paused() && p3.paused(),
            "unfocused guest P3 must re-acquire its rolled-back focus pause after takeover"
        );
        assert!(
            p3.coop
                .session()
                .expect("p3 session")
                .time
                .explicit_pause_is_focus
        );
    }

    // 3. Manual override honored across failover: P3 blurs and all three apply
    //    its focus pause (gen G), then P2 manually unpauses (gen G+1) and P1+P2
    //    apply it while P3 lags at gen G. When P1 leaves and P2 sends a
    //    takeover snapshot at gen G+1 (unpaused), P3 sees `gen >= G` and must
    //    NOT re-acquire over the manual unpause!
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(93, 0x93);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs and all three apply its focus pause.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(p1.paused() && p2.paused() && p3.paused());

        // P2 manually unpauses; P1 and P2 apply it while P3 lags behind still
        // holding its committed focus pause gen G.
        p2.coop
            .submit_command(Command::SetPaused { paused: false })
            .expect("p2 manual unpause");
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 unpause pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 unpause pump");
            if !p2.paused() {
                break;
            }
        }
        assert!(!p1.paused() && !p2.paused() && p3.paused());

        // P1 leaves; P2 promotes at the manually unpaused tick (gen G+1) and
        // streams takeover snapshot to lagging P3.
        let before_restores = p3.coop.snapshot_restore_count();
        p1.leave_coop();
        for _ in 0..40 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(
            p3.coop.snapshot_restore_count() > before_restores,
            "lagging P3 must install P2's takeover snapshot"
        );
        assert!(
            !p2.paused() && !p3.paused(),
            "takeover snapshot at gen >= G must honor P2's manual unpause instead of re-acquiring"
        );
    }

    // 4. Lagging guest with PENDING `AcquireFocusPause` already applied and
    //    manually resumed on the winning host: P3 blurs and sends Acquire, P1
    //    and P2 apply Acquire (gen 1) AND P2's manual resume (gen 2) while P3
    //    still has Acquire pending. P2 preserves `applied_peer_seqs[P3]` across
    //    promotion so its takeover snapshot carries P3's seq cutoff; P3 sees
    //    its Acquire was already applied and keeps both survivors unpaused at
    //    gen 2.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(94, 0x94);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs and sends AcquireFocusPause onto the wire, then lags
        // without polling any subsequent batches from P1.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        p3.coop
            .flush_staged_focus_pause()
            .expect("p3 submit acquire");
        assert!(p3.coop.has_pending_local_pause());

        // P1 and P2 apply P3's Acquire (gen 1).
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 apply acquire");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 apply acquire");
            if p2.paused() {
                break;
            }
        }
        assert!(p1.paused() && p2.paused() && !p3.paused());

        // P2 manually resumes (gen 2); P1 and P2 apply it while P3 still lags
        // with its AcquireFocusPause pending.
        p2.coop
            .submit_command(Command::SetPaused { paused: false })
            .expect("p2 manual resume");
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 apply resume");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 apply resume");
            if !p2.paused() {
                break;
            }
        }
        assert!(!p1.paused() && !p2.paused() && !p3.paused());
        assert!(p3.coop.has_pending_local_pause());
        let manual_resume_gen = p2
            .coop
            .session()
            .expect("p2 session")
            .time
            .explicit_pause_gen;

        // P1 leaves; P2 promotes carrying P3's applied seq and streams a
        // takeover snapshot to lagging P3.
        let before_restores = p3.coop.snapshot_restore_count();
        p1.leave_coop();
        for _ in 0..40 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(
            p3.coop.snapshot_restore_count() > before_restores,
            "lagging P3 must install P2's takeover snapshot"
        );
        assert!(
            !p2.paused() && !p3.paused(),
            "lagging P3 must not re-acquire over P2's manual resume when snapshot already applied P3's seq"
        );
        assert_eq!(
            p2.coop
                .session()
                .expect("p2 session")
                .time
                .explicit_pause_gen,
            manual_resume_gen,
            "pause generation must stay at P2's manual resume instead of advancing to a duplicate acquire"
        );
    }

    // 5. Pending `AcquireFocusPause` NOT applied on winning host before
    //    failover: P3 blurs and sends Acquire, P1 leaves before P2 applies it
    //    (P2's takeover snapshot cutoff < P3's seq) -> P3 retries Acquire and
    //    pauses both survivors.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(95, 0x95);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // Advance P1 and P2 by 1 tick so P3 lags and will need a takeover
        // snapshot from P2, then have P3 blur without P1 stamping it.
        let _ = p1.coop_pump(true, true).expect("p1 ahead tick");
        let _ = mesh.step_n(6);
        let _ = p2.coop_pump(false, true).expect("p2 ahead tick");

        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        p3.coop
            .flush_staged_focus_pause()
            .expect("p3 submit acquire");
        assert!(p3.coop.has_pending_local_pause());

        let before_restores = p3.coop.snapshot_restore_count();
        p1.leave_coop();
        for _ in 0..40 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(p3.coop.snapshot_restore_count() > before_restores);
        assert!(
            p2.paused() && p3.paused(),
            "unapplied pending Acquire must retry after takeover snapshot when cutoff < seq"
        );
        assert!(
            p3.coop
                .session()
                .expect("p3 session")
                .time
                .explicit_pause_is_focus
        );
    }
}

#[test]
fn coop_focus_pause_r11_dropped_acquire_double_failover_depart_and_speed_lock() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{
        CameraRotation, Command, ManifestDigest, MemoryMesh, PlayerRole, SessionConfig, Transport,
    };

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    let start_three = |seed: u64, tag: u8| {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(seed);
        let p1_tx = mesh.add_node(format!("mem://r11-{tag}-p1"));
        let p1_addr = p1_tx.local_address().clone();
        let p2_tx = mesh.add_node(format!("mem://r11-{tag}-p2"));
        let p3_tx = mesh.add_node(format!("mem://r11-{tag}-p3"));
        let manifest = ManifestDigest([tag; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(p1_tx),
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
        .expect("p1 host");
        p2.coop_start_join_with_transport(
            CoopTransport::memory(p2_tx),
            p1_addr.clone(),
            manifest,
            "PeerA",
        )
        .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(p3_tx), p1_addr, manifest, "PeerB")
            .expect("p3 join");

        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(!p1.paused() && !p2.paused() && !p3.paused());
        (mesh, p1, p2, p3)
    };

    // 1. Dropped AcquireFocusPause(N) followed by accepted non-focus command
    //    (N+1) before old host departs: takeover snapshot carries
    //    `stamped_command_seqs[P3] = N+1` but `stamped_focus_acquire_seqs[P3] < N`,
    //    so blurred P3 recognizes N was never stamped and retries Acquire.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(111, 0xB1);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // Fill P1's 64-command ingress queue for P3.
        for i in 0..64u8 {
            p3.coop
                .submit_command(Command::SetCameraRotation {
                    rotation: CameraRotation::new(i % 4),
                })
                .expect("fill ingress");
        }
        for _ in 0..16 {
            let _ = mesh.step_n(16);
            let _ = p1.coop_poll();
        }
        // P3 blurs and submits AcquireFocusPause(N); P1 drops N at 64/64 ingress.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        p3.coop
            .flush_staged_focus_pause()
            .expect("p3 send acquire N");
        for _ in 0..4 {
            let _ = mesh.step_n(8);
            let _ = p1.coop_poll();
        }
        // P1 drains 1 batch (freeing ingress slots) and P2 applies it, while P3
        // does NOT poll `CommandDropped(N)` or that batch yet!
        let _ = p1.coop_pump(true, true).expect("p1 drain slot");
        let _ = mesh.step_n(6);
        let _ = p2.coop_pump(false, true).expect("p2 apply drained batch");

        // P3 submits non-focus command (N+1); P1 accepts and stamps N+1, and P2
        // applies it (advancing `applied_peer_seqs[P3]` to N+1 while
        // `applied_peer_focus_acquire_seqs[P3]` stays absent!).
        p3.coop
            .submit_command(Command::SetCameraRotation {
                rotation: CameraRotation::new(3),
            })
            .expect("p3 send N+1");
        for _ in 0..16 {
            let _ = mesh.step_n(8);
            let _ = p1.coop_pump(true, true).expect("p1 stamp N+1");
            let _ = mesh.step_n(8);
            let _ = p2.coop_pump(false, true).expect("p2 apply N+1");
        }
        assert!(!p1.paused() && !p2.paused() && !p3.paused());
        assert!(p3.coop.has_pending_local_pause());

        // P1 departs before P3 ever receives `CommandDropped(N)`. P2 promotes
        // and streams takeover snapshot to P3.
        let before_restores = p3.coop.snapshot_restore_count();
        p1.leave_coop();
        for _ in 0..40 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(p3.coop.snapshot_restore_count() > before_restores);
        assert!(
            p2.paused() && p3.paused(),
            "blurred P3 must retry dropped Acquire(N) even when N+1 non-focus command was stamped"
        );
    }

    // 2. Second failover promotes blurred guest P3 itself before P2's takeover
    //    snapshot installs: `HostPromoted` clears `is_syncing()` and must
    //    evaluate `focus_rollback_recovery` rather than erasing it.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(112, 0xB2);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // Advance P1 and P2 ahead of P3 so P2's takeover puts P3 into Syncing.
        let _ = p1.coop_pump(true, true).expect("p1 ahead");
        let _ = mesh.step_n(6);
        let _ = p2.coop_pump(false, true).expect("p2 ahead");

        // P3 blurs and sends AcquireFocusPause (never stamped by P1).
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        p3.coop.flush_staged_focus_pause().expect("p3 send acquire");
        assert!(p3.coop.has_pending_local_pause());

        // Failover 1: P1 leaves, P2 promotes and sends HostTakeover to P3 so P3
        // enters Syncing (moving pending Acquire into `focus_rollback_recovery`).
        p1.leave_coop();
        for _ in 0..10 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            let _ = mesh.step_n(4);
            let _ = p3.coop_poll();
            if p3.coop.node().is_some_and(|n| n.is_syncing()) {
                break;
            }
        }
        assert!(
            p3.coop.node().expect("p3 node").is_syncing(),
            "P3 must enter Syncing on P2 takeover"
        );
        assert!(
            !p3.coop.has_pending_local_pause(),
            "Failover 1 moved Acquire from pending_local_pauses into focus_rollback_recovery"
        );

        // Failover 2: P2 leaves BEFORE P3 installs P2's snapshot; P3 promotes
        // itself to Host and must pause itself cleanly!
        p2.leave_coop();
        for _ in 0..25 {
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(true, true).expect("p3 self-promote pump");
        }
        assert_eq!(
            p3.coop.node().expect("p3 node").role(),
            PlayerRole::Host,
            "P3 must promote itself to host on second failover"
        );
        assert!(
            p3.paused(),
            "blurred P3 promoted on second failover before snapshot must evaluate recovery and pause"
        );
        assert!(
            p3.coop
                .session()
                .expect("p3 session")
                .time
                .explicit_pause_is_focus
        );
    }

    // 3. Departing guest (and departing host) clears its owned focus pause so
    //    survivors resume automatically instead of staying stranded.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(113, 0xB3);
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs and acquires focus pause across all 3 players.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(p1.paused() && p2.paused() && p3.paused());

        // P3 leaves: `PlayerLeft` must clear P3's focus pause for P1 and P2.
        p3.leave_coop();
        for _ in 0..15 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump after leave");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump after leave");
        }
        assert!(
            !p1.paused() && !p2.paused(),
            "departing guest must clear its automatic focus pause for surviving players"
        );

        // Now host P1 blurs (acquiring focus pause) and leaves: `promote_host`
        // must clear P1's focus pause so promoted P2 resumes automatically.
        let mut p1_feed = crate::sound::Feed::default();
        p1_feed.update(&mut p1, |_| {});
        assert!(!p1_feed.set_focused(false, &mut p1, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 blur pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 blur pump");
        }
        assert!(p1.paused() && p2.paused());

        p1.leave_coop();
        for _ in 0..20 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 promoted pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(
            !p2.paused(),
            "departing host must clear its automatic focus pause on failover"
        );
    }

    // 4. Enabling `host_speed_lock` after a guest acquires a focus pause must
    //    NOT strand that focus pause when the guest refocuses.
    {
        let (mesh, mut p1, mut p2, mut p3) = start_three(114, 0xB4);
        let mut p2_feed = crate::sound::Feed::default();
        p2_feed.update(&mut p2, |_| {});

        let pump_all = |p1: &mut Game, p2: &mut Game, p3: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = p1.coop_pump(true, true).expect("p1 pump");
                let _ = mesh.step_n(6);
                let _ = p2.coop_pump(false, true).expect("p2 pump");
                let _ = p3.coop_pump(false, true).expect("p3 pump");
            }
        };

        // P2 blurs and acquires focus pause before speed lock is enabled.
        assert!(!p2_feed.set_focused(false, &mut p2, |_| {}));
        pump_all(&mut p1, &mut p2, &mut p3, 12);
        assert!(p1.paused() && p2.paused() && p3.paused());

        // Host enables `host_speed_lock`.
        p1.coop
            .submit_command(Command::SetHostSpeedLock { locked: true })
            .expect("host enable speed lock");
        pump_all(&mut p1, &mut p2, &mut p3, 10);
        assert!(p1.coop.session().expect("p1 session").time.host_speed_lock);
        assert!(p1.paused() && p2.paused() && p3.paused());

        // P2 refocuses: its `ReleaseFocusPause` for its own pause must succeed
        // even under `host_speed_lock`!
        assert!(!p2_feed.set_focused(true, &mut p2, |_| {}));
        pump_all(&mut p1, &mut p2, &mut p3, 12);
        assert!(
            !p1.paused() && !p2.paused() && !p3.paused(),
            "guest refocus must release its own existing focus pause even when host_speed_lock is on"
        );

        // While `host_speed_lock` remains on, a NEW guest blur must still be
        // rejected (not pause the host).
        assert!(!p2_feed.set_focused(false, &mut p2, |_| {}));
        pump_all(&mut p1, &mut p2, &mut p3, 10);
        assert!(
            !p1.paused() && !p2.paused() && !p3.paused(),
            "host_speed_lock must continue blocking new guest focus acquisitions"
        );
    }
}

#[test]
fn coop_focus_pause_r12_locked_manual_unpause_same_tick_takeover_and_teardown() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{Command, ManifestDigest, MemoryMesh, PlayerRole, SessionConfig, Transport};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. Speed-locked guest refocuses (staging `WantRelease`), then presses
    //    the pause hotkey (`toggle_pause` -> manual `SetPaused { paused: false }`)
    //    before the next co-op pump. Host rejects the manual unpause, yet the
    //    automatic `ReleaseFocusPause` must stay pending and resume everyone.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(121);
        let host_tx = mesh.add_node("mem://r12-lock-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r12-lock-peer");
        let manifest = ManifestDigest([0xC1; 32]);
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Guest blurs and acquires focus pause, then host enables speed lock.
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 10);
        assert!(host.paused() && peer.paused());
        host.coop
            .submit_command(Command::SetHostSpeedLock { locked: true })
            .expect("host enable speed lock");
        pump(&mut host, &mut peer, 10);
        assert!(
            peer.coop
                .session()
                .expect("peer session")
                .time
                .host_speed_lock
        );

        // Guest refocuses, then presses manual pause/unpause hotkey BEFORE the
        // next co-op pump sends `ReleaseFocusPause`.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        peer.coop
            .submit_command(Command::SetPaused { paused: false })
            .expect("peer manual unpause hotkey");
        pump(&mut host, &mut peer, 12);
        assert!(
            !host.paused() && !peer.paused(),
            "rejected manual unpause under host_speed_lock must not cancel refocus ReleaseFocusPause"
        );
    }

    // 2. Four-player chained failover where second takeover matches the guest's
    //    tick and state: guest entered Syncing during Failover 1 (P2 ahead of
    //    P3/P4); before P2's snapshot finishes, P2 leaves and P3 (at P4's exact
    //    tick) takes over. Same-tick takeover must clear P4's stale sync flag
    //    so P4 resumes batch stepping and evaluates its focus recovery cleanly.
    {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        let mut p4 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p4");
        for g in [&mut p1, &mut p2, &mut p3, &mut p4] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(122);
        let p1_tx = mesh.add_node("mem://r12-4p-p1");
        let p1_addr = p1_tx.local_address().clone();
        let p2_tx = mesh.add_node("mem://r12-4p-p2");
        let p3_tx = mesh.add_node("mem://r12-4p-p3");
        let p4_tx = mesh.add_node("mem://r12-4p-p4");
        let manifest = ManifestDigest([0xC2; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(p1_tx),
            manifest,
            CoopStartOptions {
                player_name: "P1".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
                ..CoopStartOptions::default()
            },
        )
        .expect("p1 host");
        p2.coop_start_join_with_transport(
            CoopTransport::memory(p2_tx),
            p1_addr.clone(),
            manifest,
            "P2",
        )
        .expect("p2 join");
        p3.coop_start_join_with_transport(
            CoopTransport::memory(p3_tx),
            p1_addr.clone(),
            manifest,
            "P3",
        )
        .expect("p3 join");
        p4.coop_start_join_with_transport(CoopTransport::memory(p4_tx), p1_addr, manifest, "P4")
            .expect("p4 join");

        for _ in 0..35 {
            let _ = mesh.step_n(8);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(8);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
            let _ = p4.coop_pump(false, true).expect("p4 pump");
        }
        assert!(!p1.paused() && !p2.paused() && !p3.paused() && !p4.paused());
        assert_eq!(
            p3.coop.session().expect("p3 session").current_tick,
            p4.coop.session().expect("p4 session").current_tick
        );

        let mut p4_feed = crate::sound::Feed::default();
        p4_feed.update(&mut p4, |_| {});

        // Advance P1 and P2 by 1 tick so P2 is ahead of P3 and P4 (while P3
        // and P4 remain at the exact same tick & state!).
        let _ = p1.coop_pump(true, true).expect("p1 ahead");
        let _ = mesh.step_n(8);
        let _ = p2.coop_pump(false, true).expect("p2 ahead");

        // P4 blurs and sends AcquireFocusPause (never stamped by P1).
        assert!(!p4_feed.set_focused(false, &mut p4, |_| {}));
        p4.coop.flush_staged_focus_pause().expect("p4 send acquire");
        assert!(p4.coop.has_pending_local_pause());

        // Failover 1: P1 leaves, P2 promotes ahead of P3/P4; P4 receives
        // HostTakeover from P2 and enters Syncing (moving pending Acquire into
        // `focus_rollback_recovery`).
        p1.leave_coop();
        for _ in 0..10 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_poll();
            let _ = mesh.step_n(6);
            let _ = p3.coop_poll();
            let _ = p4.coop_poll();
            if p4.coop.node().is_some_and(|n| n.is_syncing()) {
                break;
            }
        }
        assert!(
            p4.coop.node().expect("p4 node").is_syncing(),
            "P4 must enter Syncing on P2 takeover"
        );

        // Failover 2: P2 leaves BEFORE P4 installs P2's snapshot; P3 (at P4's
        // exact matching tick & state!) promotes and takes over.
        let p4_tick_before = p4.coop.session().expect("p4 session").current_tick;
        p2.leave_coop();
        for _ in 0..35 {
            let _ = mesh.step_n(8);
            let _ = p3.coop_pump(true, true).expect("p3 new host pump");
            let _ = mesh.step_n(8);
            let _ = p4.coop_pump(false, true).expect("p4 post-takeover pump");
        }
        assert_eq!(p3.coop.node().expect("p3 node").role(), PlayerRole::Host);
        assert!(
            !p4.coop.node().expect("p4 node").is_syncing(),
            "same-tick second takeover must clear P4's stale sync flag"
        );
        assert!(
            p4.coop.session().expect("p4 session").current_tick > p4_tick_before,
            "P4 must resume batch stepping after same-tick second takeover"
        );
        assert!(
            p3.paused() && p4.paused(),
            "blurred P4 must evaluate focus recovery and pause both survivors after same-tick second takeover"
        );
    }

    // 3. Ending co-op while blurred clears the automatic focus pause on the
    //    detached offline lot (so refocusing does not leave it stranded), while
    //    preserving a manual pause on teardown.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(123);
        let host_tx = mesh.add_node("mem://r12-close-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r12-close-peer");
        let manifest = ManifestDigest([0xC3; 32]);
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

        for _ in 0..25 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Peer blurs and acquires automatic focus pause, then disconnects
        // (tearing down co-op while blurred).
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        for _ in 0..10 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer pump");
        }
        assert!(peer.paused());

        peer.leave_coop();
        assert!(!peer.coop_active());
        // Refocusing offline must leave the lot unpaused (not stranded).
        let _ = peer_feed.set_focused(true, &mut peer, |_| {});
        assert!(
            !peer.paused(),
            "ending co-op while holding an automatic focus pause must not strand the offline lot paused"
        );

        // Contrast: a MANUAL pause is preserved when ending co-op.
        host.coop
            .submit_command(Command::SetPaused { paused: true })
            .expect("host manual pause");
        for _ in 0..8 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host manual pause pump");
        }
        assert!(host.paused());
        assert!(
            !host
                .coop
                .session()
                .expect("host session")
                .time
                .explicit_pause_is_focus
        );
        host.leave_coop();
        assert!(!host.coop_active());
        assert!(
            host.paused(),
            "ending co-op while manually paused must preserve the manual pause offline"
        );
    }

    // 4. Failover while a focused guest has a pending `ManualUnpause` queued
    //    behind its `FocusRelease(G)` (so `pending_local_pauses.back()` is
    //    `ManualUnpause`): the departed host discards both commands, yet the
    //    focused guest must still release `G` after promotion/takeover.
    {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(124);
        let p1_tx = mesh.add_node("mem://r12-failover-mu-p1");
        let p1_addr = p1_tx.local_address().clone();
        let p2_tx = mesh.add_node("mem://r12-failover-mu-p2");
        let p3_tx = mesh.add_node("mem://r12-failover-mu-p3");
        let manifest = ManifestDigest([0xC4; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(p1_tx),
            manifest,
            CoopStartOptions {
                player_name: "P1".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
                ..CoopStartOptions::default()
            },
        )
        .expect("p1 host");
        p2.coop_start_join_with_transport(
            CoopTransport::memory(p2_tx),
            p1_addr.clone(),
            manifest,
            "P2",
        )
        .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(p3_tx), p1_addr, manifest, "P3")
            .expect("p3 join");

        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }

        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P3 blurs and acquires focus pause G across all three players.
        assert!(!p3_feed.set_focused(false, &mut p3, |_| {}));
        for _ in 0..12 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1 pump");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2 pump");
            let _ = p3.coop_pump(false, true).expect("p3 pump");
        }
        assert!(p1.paused() && p2.paused() && p3.paused());

        // P3 refocuses, flushes `ReleaseFocusPause(G)` onto the wire, then ALSO
        // submits `ManualUnpause` so `pending_local_pauses.back()` is
        // `ManualUnpause` before P1 departs (neither command is stamped!).
        assert!(!p3_feed.set_focused(true, &mut p3, |_| {}));
        p3.coop.flush_staged_focus_pause().expect("p3 send release");
        p3.coop
            .submit_command(Command::SetPaused { paused: false })
            .expect("p3 send manual unpause");
        assert!(p3.coop.has_pending_local_pause());

        // P1 leaves; P2 promotes while still holding P3's focus pause G.
        p1.leave_coop();
        for _ in 0..35 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2 takeover pump");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3 takeover pump");
        }
        assert_eq!(p2.coop.node().expect("p2 node").role(), PlayerRole::Host);
        assert!(
            !p2.paused() && !p3.paused(),
            "pending ManualUnpause behind FocusRelease must not hide focus release across failover"
        );
    }

    // 5. Teardown while another player is in Buy mode:
    //    (a) local Live guest holding an automatic focus pause while host is
    //        in Buy mode detaches back to Live and unpaused;
    //    (b) local Live guest with no explicit pause while host is in Buy mode
    //        detaches back to Live and unpaused;
    //    (c) local Live guest while host is in Buy mode AND manually paused
    //        detaches back to Live while preserving the manual pause.
    for (seed, tag, auto_focus, manual_pause) in [
        (125u64, 0xC5u8, true, false),
        (126, 0xC6, false, false),
        (127, 0xC7, false, true),
    ] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(seed);
        let host_tx = mesh.add_node(format!("mem://r12-buy-{tag}-host"));
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node(format!("mem://r12-buy-{tag}-peer"));
        let manifest = ManifestDigest([tag; 32]);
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        if auto_focus {
            assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
            pump(&mut host, &mut peer, 10);
            assert!(peer.paused());
        }
        if manual_pause {
            host.coop
                .submit_command(Command::SetPaused { paused: true })
                .expect("host manual pause");
            pump(&mut host, &mut peer, 8);
            assert!(peer.paused());
        }

        // Host enters Buy mode while peer stays in Live mode; peer's VM lot
        // mirrors `effective_mode == Buy` (`PanelMode::Buy`) and is paused.
        host.set_mode(sims_ui::command::Mode::Buy);
        pump(&mut host, &mut peer, 10);
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Buy);
        assert!(peer.paused());

        // End co-op on peer: local Live peer must return to `PanelMode::Live`,
        // clearing automatic focus / remote-Buy pauses while preserving manual.
        peer.leave_coop();
        assert!(!peer.coop_active());
        assert_eq!(
            peer.lot.mode(),
            sims_vm::PanelMode::Live,
            "local Live peer must restore VM PanelMode::Live on teardown when remote was in Buy"
        );
        if auto_focus {
            let _ = peer_feed.set_focused(true, &mut peer, |_| {});
        }
        assert_eq!(
            peer.paused(),
            manual_pause,
            "teardown with remote Buy must clear auto/remote-Buy pause and preserve manual pause (auto={auto_focus}, manual={manual_pause})"
        );
    }
}

#[test]
fn coop_focus_pause_r13_speed_lock_unlock_snapshot_manual_unpause_takeover_and_buy_teardown() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{
        Command, ManifestDigest, MemoryMesh, PlayerRole, SessionConfig, Transport as _,
    };

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. P1 #1: Guest blurs while speed-locked, sends `AcquireFocusPause`, and
    //    refocuses while that acquire is in flight (guest still sees
    //    `host_speed_lock == true`). Host unlocks speed before executing the
    //    acquire, so it commits — focused guest must still release it and
    //    resume the shared lot.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(131);
        let host_tx = mesh.add_node("mem://r13-c1-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r13-c1-peer");
        let manifest = ManifestDigest([0xD1; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    host_speed_lock: true,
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);
        assert!(peer.coop.session().expect("s").time.host_speed_lock);

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Guest blurs -> transmits `AcquireFocusPause` while speed-locked.
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        peer.coop
            .flush_staged_focus_pause()
            .expect("peer flush acquire");
        assert!(peer.coop.has_pending_local_pause());

        // Guest refocuses BEFORE host unlocks (guest still sees speed lock).
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));

        // Host unlocks speed BEFORE polling/executing guest's `AcquireFocusPause`.
        host.coop
            .submit_command(Command::SetHostSpeedLock { locked: false })
            .expect("host unlock");
        let _ = host.coop_pump(true, true).expect("host unlock batch");
        pump(&mut host, &mut peer, 20);

        assert!(
            !host.paused() && !peer.paused(),
            "focused guest must release an in-flight AcquireFocusPause that succeeded after host unlocked speed"
        );
        host.leave_coop();
        peer.leave_coop();
    }

    // 2. P1 #2: Focused guest owns focus pause G, submits `ManualUnpause`
    //    while local view still has `host_speed_lock == false`, then host
    //    enables `host_speed_lock` and rejects `ManualUnpause`, and a
    //    same-epoch drift snapshot covers that rejection before the guest steps
    //    the batch. Snapshot reconciliation must still restore `WantRelease`
    //    and resume both players.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(132);
        let host_tx = mesh.add_node("mem://r13-c2-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r13-c2-peer");
        let manifest = ManifestDigest([0xD2; 32]);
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Guest blurs and commits focus pause G.
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 12);
        assert!(host.paused() && peer.paused());
        assert!(peer.coop.session().expect("s").time.explicit_pause_is_focus);

        // Guest refocuses (`WantRelease`), then immediately submits manual
        // unpause while local `host_speed_lock` is still false; flushing
        // clears `WantRelease` because `ManualUnpause` is in flight.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        peer.coop
            .submit_command(Command::SetPaused { paused: false })
            .expect("peer manual unpause");
        peer.coop
            .flush_staged_focus_pause()
            .expect("flush clears WantRelease");

        // Host enables `host_speed_lock` on Tick T; diverge peer so stepping
        // Tick T reports a drifted fingerprint while host advances Tick T+1
        // (stamping and rejecting peer's `ManualUnpause`) and then serves a
        // same-epoch drift snapshot at Tick T+1 BEFORE peer ever steps T+1!
        host.coop
            .submit_command(Command::SetHostSpeedLock { locked: true })
            .expect("host lock");
        let _ = host.coop_pump(true, true).expect("host lock tick T");
        // Diverge peer's lot before peer steps Tick T.
        let _ = peer.lot_mut().unpause();
        let _ = peer.lot_mut().step();
        // Deliver Tick T to peer and let peer step Tick T (reporting drift),
        // without letting peer step Tick T+1 yet.
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true).expect("peer step tick T drift");
        // Now host receives peer's ManualUnpause AND stamps+rejects it at T+1,
        // then sees peer's drifted TickAck(T) and captures the snapshot at T+1.
        let _ = mesh.step_n(4);
        let _ = host.coop_pump(true, true).expect("host reject tick T+1");
        assert!(
            host.coop.session().expect("s").time.explicit_pause_is_focus,
            "host must still hold guest's automatic focus pause after rejecting manual unpause under speed lock"
        );
        let restores_before = peer.coop.snapshot_restore_count();
        for _ in 0..20 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
            if peer.coop.snapshot_restore_count() > restores_before {
                break;
            }
        }
        assert!(
            peer.coop.snapshot_restore_count() > restores_before,
            "drift resync snapshot must have restored on guest before stepping T+1"
        );
        pump(&mut host, &mut peer, 20);
        assert!(
            !host.paused() && !peer.paused(),
            "focused guest must restore WantRelease after same-epoch snapshot prunes rejected ManualUnpause"
        );
        host.leave_coop();
        peer.leave_coop();
    }

    // 3. P1 #4: Leaving co-op while the LOCAL player is in Buy or Build mode
    //    must clear co-op's mirrored mode pause bit (global 17) when no manual
    //    pause was active, while still preserving a manual pause.
    for (seed, tag, mode, manual_pause) in [
        (133u64, 0xD3u8, sims_ui::command::Mode::Buy, false),
        (134, 0xD4, sims_ui::command::Mode::Build, false),
        (135, 0xD5, sims_ui::command::Mode::Buy, true),
    ] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(seed);
        let host_tx = mesh.add_node(format!("mem://r13-c4-{tag}-host"));
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node(format!("mem://r13-c4-{tag}-peer"));
        let manifest = ManifestDigest([tag; 32]);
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        if manual_pause {
            host.coop
                .submit_command(Command::SetPaused { paused: true })
                .expect("manual pause");
            pump(&mut host, &mut peer, 8);
            assert!(peer.paused());
        }

        // Local peer enters Buy or Build mode; co-op mirrors pause into global 17.
        peer.set_mode(mode);
        pump(&mut host, &mut peer, 10);
        assert!(peer.paused());
        assert_eq!(peer.coop.node().expect("node").role(), PlayerRole::Peer);

        // Peer disconnects while still in local Buy/Build, then returns to Live offline.
        peer.leave_coop();
        assert!(!peer.coop_active());
        assert_eq!(
            peer.paused(),
            manual_pause,
            "teardown from local {mode:?} must clear mirrored mode pause when manual={manual_pause}"
        );
        peer.set_mode(sims_ui::command::Mode::Live);
        assert_eq!(
            peer.paused(),
            manual_pause,
            "returning to Live offline after leaving from {mode:?} must have paused={manual_pause}"
        );
        host.leave_coop();
    }
}

#[test]
fn coop_focus_pause_r14_dropped_manual_pause_join_cancel_and_session_closed_teardown() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{
        CameraRotation, Command, ManifestDigest, MemoryMesh, SessionConfig, Transport as _,
    };

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. P1 #1: Peer blurs (`AcquireFocusPause`), refocuses (`WantRelease`),
    //    then submits `ManualPause` while `AcquireFocusPause` is still pending
    //    and host ingress is full (64 queued commands -> `ManualPause` is
    //    dropped via `CommandDropped`). Once `AcquireFocusPause` commits, the
    //    focused peer must still release it and resume both players.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(141);
        let host_tx = mesh.add_node("mem://r14-c1-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r14-c1-peer");
        let manifest = ManifestDigest([0xE1; 32]);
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Fill 63 of the host's 64 per-peer ingress slots with camera commands,
        // then blur so `AcquireFocusPause` occupies slot 64.
        for i in 0..63u8 {
            peer.coop
                .submit_command(Command::SetCameraRotation {
                    rotation: CameraRotation::new(i % 4),
                })
                .expect("fill ingress");
        }
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        peer.coop
            .flush_staged_focus_pause()
            .expect("flush acquire into slot 64");

        // Refocus stages `WantRelease`; submitting `ManualPause` clears
        // `WantRelease` and overflows slot 65 -> host drops `ManualPause` via
        // `CommandDropped` while `AcquireFocusPause` is still pending in slot 64.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        peer.coop
            .submit_command(Command::SetPaused { paused: true })
            .expect("submit overflowing manual pause");

        // Deliver all 65 commands to host WITHOUT scheduling a batch so host
        // queues slots 1..=64 and drops slot 65 (`ManualPause`), then let peer
        // receive `CommandDropped` BEFORE `AcquireFocusPause` commits!
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
        }
        assert!(
            !host.paused() && !peer.paused(),
            "AcquireFocusPause must still be uncommitted when ManualPause drop arrives"
        );

        // Drain all 64 queued commands and subsequent release batches.
        pump(&mut host, &mut peer, 50);
        assert!(
            !host.paused() && !peer.paused(),
            "focused peer must recover WantRelease when ManualPause is dropped while AcquireFocusPause is still pending"
        );
        host.leave_coop();
        peer.leave_coop();
    }

    // 2. P1 #2: Cancelling an unattached join (and also join rejection) must
    //    never clear the offline lot's manual pause.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        // Manually pause the offline lot before attempting to join.
        assert!(peer.set_paused(true));
        assert!(peer.paused());

        // (a) Voluntary cancel while still connecting (unattached).
        let mesh = MemoryMesh::new(142);
        let host_tx = mesh.add_node("mem://r14-c2a-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r14-c2a-peer");
        peer.coop_start_join_with_transport(
            CoopTransport::memory(peer_tx),
            host_addr.clone(),
            ManifestDigest([0xE2; 32]),
            "Peer",
        )
        .expect("start join");
        assert!(peer.lot.coop().is_none());
        peer.leave_coop();
        assert!(
            peer.paused(),
            "cancelling an unattached join must preserve offline manual pause"
        );

        // (b) Host rejects join (manifest mismatch) while unattached.
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            ManifestDigest([0xE3; 32]),
            CoopStartOptions {
                player_name: "Host".into(),
                ..CoopStartOptions::default()
            },
        )
        .expect("host start");
        let peer_tx2 = mesh.add_node("mem://r14-c2b-peer");
        peer.coop_start_join_with_transport(
            CoopTransport::memory(peer_tx2),
            host_addr,
            ManifestDigest([0xE4; 32]),
            "Peer",
        )
        .expect("start rejected join");
        for _ in 0..10 {
            let _ = mesh.step_n(4);
            let _ = host.coop_poll();
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
            if !peer.coop_active() {
                break;
            }
        }
        assert!(!peer.coop_active(), "mismatched join must fail");
        assert!(
            peer.paused(),
            "rejected unattached join must preserve offline manual pause"
        );
        host.leave_coop();
    }

    // 3. P2 #3: Terminal `SessionClosed` (which clears `local_player_id` on
    //    `LockstepNode`) must still restore a Live peer's VM panel mode when
    //    the host was in Build mode, and clear the mirrored mode pause.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(143);
        let host_tx = mesh.add_node("mem://r14-c3-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r14-c3-peer");
        let manifest = ManifestDigest([0xE5; 32]);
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        // Host enters Build mode while peer remains Live.
        host.set_mode(sims_ui::command::Mode::Build);
        pump(&mut host, &mut peer, 10);
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Build);
        assert!(peer.paused());

        // Host sends terminal `LeaveReason::SessionClosed`, which clears
        // `local_player_id` on `peer`'s `LockstepNode` before `shutdown_active`
        // runs; `shutdown_active` must still restore `PanelMode::Live` and
        // clear the mirrored Build-mode pause via `last_local_mode`.
        host.coop.send_session_closed_for_test();
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
            if !peer.coop_active() {
                break;
            }
        }
        assert!(
            !peer.coop_active(),
            "peer must disconnect on terminal SessionClosed"
        );
        assert_eq!(
            peer.lot.mode(),
            sims_vm::PanelMode::Live,
            "terminal SessionClosed must still restore local Live peer from remote Build mode"
        );
        assert!(
            !peer.paused(),
            "terminal SessionClosed must clear remote Build mode pause"
        );
        host.leave_coop();
    }
}

#[test]
fn coop_focus_pause_r15_outside_live_refocus_and_uncommitted_mode_disconnect() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, SessionConfig, Transport as _};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. P1 #1: Blur in Live -> focus pause commits -> switch to Options while
    //    unfocused -> refocus while in Options -> return to Live. Refocus must
    //    be forwarded outside Live so both players resume unpaused.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(151);
        let host_tx = mesh.add_node("mem://r15-c1-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r15-c1-peer");
        let manifest = ManifestDigest([0xF1; 32]);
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Blur in Live -> focus pause commits on both players.
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));
        pump(&mut host, &mut peer, 12);
        assert!(host.paused() && peer.paused());
        assert!(peer.coop.session().expect("s").time.explicit_pause_is_focus);

        // Switch local HUD to Options while unfocused, then refocus in Options,
        // then return to Live.
        peer.set_mode(sims_ui::command::Mode::Options);
        assert_eq!(peer.mode(), sims_ui::command::Mode::Options);
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        peer.set_mode(sims_ui::command::Mode::Live);
        pump(&mut host, &mut peer, 15);
        assert!(
            !host.paused() && !peer.paused(),
            "refocusing while in Options must release co-op focus pause so returning to Live resumes"
        );
        host.leave_coop();
        peer.leave_coop();
    }

    // 2. P2 #2: Peer clicks Buy (updating local HUD before `SetMode(Buy)`
    //    commits) and receives terminal `SessionClosed` before the mode command
    //    commits. Disconnect must realign `peer.mode()` back to `Mode::Live`
    //    matching the detached VM's committed `PanelMode::Live`.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(152);
        let host_tx = mesh.add_node("mem://r15-c2-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r15-c2-peer");
        let manifest = ManifestDigest([0xF2; 32]);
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

        let pump = |host: &mut Game, peer: &mut Game, n: usize| {
            for _ in 0..n {
                let _ = mesh.step_n(6);
                let _ = host.coop_pump(true, true).expect("host pump");
                let _ = mesh.step_n(6);
                let _ = peer.coop_pump(false, true).expect("peer pump");
            }
        };
        pump(&mut host, &mut peer, 25);
        assert_eq!(peer.mode(), sims_ui::command::Mode::Live);
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Live);

        // Peer clicks Buy -> under authoritative co-op mode syncing the local
        // HUD stays on `Mode::Live` until `SetMode(Buy)` commits.
        peer.set_mode(sims_ui::command::Mode::Buy);
        assert_eq!(peer.mode(), sims_ui::command::Mode::Live);
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Live);

        // Host closes session before `SetMode(Buy)` commits.
        host.coop.send_session_closed_for_test();
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = peer.coop_poll();
            if !peer.coop_active() {
                break;
            }
        }
        assert!(!peer.coop_active());
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Live);
        assert_eq!(
            peer.mode(),
            sims_ui::command::Mode::Live,
            "disconnect before uncommitted Buy switch must keep offline HUD aligned to Live"
        );
        assert!(!peer.paused());
        host.leave_coop();
    }
}

#[test]
fn the_budget_opens_only_on_a_residential_lot_outside_edit_budget_and_other_modals() {
    fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        f(&mut world);
        game.lot.restore(saved.with_world(world)).expect("restore");
    }

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    assert!(game.budget_enabled());

    // 0x53a764: global 32 == 1 (the edit budget) never opens it.
    patch_world(&mut game, |world| world.globals[32] = 1);
    assert!(!game.budget_enabled());
    assert_eq!(game.open_budget(), Outcome::default());
    assert!(!game.budget_open());
    patch_world(&mut game, |world| world.globals[32] = 0);

    // 0x53a771: a lot whose zoning is not residential (0x40745f) never
    // opens it.
    patch_world(&mut game, |world| world.globals[10] = 30);
    assert!(!game.lot.residential());
    assert_eq!(game.open_budget(), Outcome::default());
    assert!(!game.budget_open());
    patch_world(&mut game, |world| world.globals[10] = 0);
    assert!(game.budget_enabled());
    let hash = game.lot.world().hash();

    // A Buy or Build drag that still holds the pointer keeps it shut:
    // ending the drag would change the lot.
    game.buy_dragging = Some([10, 10]);
    assert_eq!(game.open_budget(), Outcome::default());
    assert_eq!(game.buy_dragging, Some([10, 10]));
    game.buy_dragging = None;

    // Another modal in front keeps it shut; once that closes, it opens,
    // and a second open while it is up does nothing.
    game.command(Command::OpenHelp, None);
    assert!(game.help_dialog().is_some());
    assert_eq!(game.open_budget(), Outcome::default());
    assert!(!game.budget_open());
    assert!(game.dialog_confirm_key(DialogKey::Escape).redraw);
    assert!(game.help_dialog().is_none());
    assert!(game.open_budget().redraw);
    assert!(game.budget_open());
    assert_eq!(game.open_budget(), Outcome::default());
    assert!(game.close_budget().redraw);
    assert_eq!(game.close_budget(), Outcome::default());
    assert_eq!(game.lot.world().hash(), hash);
}

#[test]
fn the_event_owners_icon_shows_with_an_owner_gives_way_to_its_dialog_and_takes_presses() {
    use sims_ui::command::Camera as UiCamera;
    use sims_ui::frame::Rect;

    fn patch_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        f(&mut world);
        game.lot.restore(saved.with_world(world)).expect("restore");
    }
    fn pixel(game: &Game, [x, y]: [i32; 2]) -> u32 {
        game.canvas.color[y as usize * game.canvas.width + x as usize]
    }

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    let phone = *game
        .lot
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == 0x7F00_0030)
        .expect("open-pack phone object")
        .0;
    let person = game.lot.world().people[0];
    // A save round trip first, so the frames compared are drawn alike.
    patch_world(&mut game, |_| {});
    game.render();
    assert_eq!(game.event_icon_rect(), None);
    let before = game.canvas.color.clone();

    // 0x4ffd1d: an owner shows it at its home, (754, 1) to (799, 46) at
    // 800 wide. The open pack's objects have no `BMP_` 300, so it is the
    // three frames over the lot, which shows through inside.
    patch_world(&mut game, |world| world.event_owner = person);
    game.render();
    let home = Rect::new(754, 1, 45, 45);
    assert_eq!(game.event_icon_rect(), Some(home));
    assert!(game.event_icon_picture().is_none());
    let row = home.y + 20;
    assert_eq!(pixel(&game, [home.x, row]), 0);
    assert_eq!(pixel(&game, [home.x + 1, row]), 0x00ff_ffff);
    assert_eq!(pixel(&game, [home.x + 2, row]), 0);
    assert_eq!(pixel(&game, [home.x + 44, row]), 0);
    assert_eq!(pixel(&game, [home.x + 43, row]), 0x00ff_ffff);
    let at = |x: i32, y: i32| y as usize * 800 + x as usize;
    for point in [
        [home.x + 3, row],
        [home.x + 20, home.y + 20],
        [home.x - 1, row],
    ] {
        assert_eq!(pixel(&game, point), before[at(point[0], point[1])]);
    }
    // Nothing outside the icon changed.
    let changed = (0..before.len())
        .filter(|&i| game.canvas.color[i] != before[i])
        .map(|i| [(i % 800) as i32, (i / 800) as i32])
        .find(|&[x, y]| !home.contains(x, y));
    assert_eq!(changed, None);

    // Both its mouse handlers return 1: a press on it never reaches the
    // lot. With the camera strip open, a press on the lot takes a photo
    // and closes the strip; on the icon it does neither.
    let camera = game
        .panel()
        .iter()
        .find(|item| item.command == Some(Command::Camera(UiCamera::Photo)))
        .expect("the Camera button")
        .rect;
    let camera = [camera.x + camera.width / 2, camera.y + camera.height / 2];
    game.press(camera);
    game.release(camera);
    game.render();
    assert!(game.camera_strip_open());
    let icon = [home.x + 22, home.y + 22];
    let pressed = game.press(icon);
    assert!(!pressed.photo);
    game.release(icon);
    assert!(game.camera_strip_open());
    assert!(game.press([400, 200]).photo);
    game.release([400, 200]);
    assert!(!game.camera_strip_open());

    // An anchored dialog, its caller the owner, hides the icon while it
    // is up (0x436d71); the lot under the icon is drawn again.
    patch_world(&mut game, |world| {
        world.event_owner = phone;
        world.dialogs.records.push(sims_sim::Dialog {
            caller: phone,
            operands: [0, 0, 2, 0, 0, 1, 0, 0x80],
            status: 1,
        });
    });
    // On the frame the dialog shows, not one later.
    game.render();
    assert!(game.hud.shows_anchored_dialog());
    assert_eq!(game.event_icon_rect(), None);
    assert_ne!(pixel(&game, [home.x + 1, row]), 0x00ff_ffff);
    assert!(!game.event_icon_takes(icon));

    // Its dialog gone and the owner the same, the icon is back, drawn and
    // taking presses on the same frame.
    patch_world(&mut game, |world| world.dialogs.records.clear());
    game.render();
    assert!(!game.hud.shows_anchored_dialog());
    assert_eq!(game.event_icon_rect(), Some(home));
    assert!(game.event_icon_takes(icon));
    assert_eq!(pixel(&game, [home.x + 1, row]), 0x00ff_ffff);

    // A pie menu runs modally (0x4f6b95): a press on the icon is the
    // menu's, and closes it, as any press outside its entries does.
    game.hud.menu = Some(Menu::new(
        person,
        person,
        vec![menu::Entry {
            menu: 0,
            label: "Made up".into(),
            action: None,
        }],
        [300, 300],
        &game.hud.art,
        game.view.size,
    ));
    assert!(!game.event_icon_takes(icon));
    game.press(icon);
    game.release(icon);
    assert!(game.hud.menu.is_none());
    game.render();
    assert!(game.event_icon_takes(icon));
    // So does a dialog that holds the lot.
    game.command(Command::OpenBudget, None);
    assert!(game.budget_open());
    assert!(!game.event_icon_takes(icon));
    assert!(game.close_budget().redraw);
    game.render();
    assert!(game.event_icon_takes(icon));

    // Presses go by what is on the screen: the owner gone but no frame
    // drawn since, the icon there still takes them; the next frame, it
    // does not.
    patch_world(&mut game, |world| world.event_owner = 0);
    assert_eq!(game.event_icon_rect(), None);
    assert!(game.event_icon_takes(icon));
    game.render();
    assert!(!game.event_icon_takes(icon));
    patch_world(&mut game, |world| world.event_owner = person);
    assert!(!game.event_icon_takes(icon));
    game.render();
    assert!(game.event_icon_takes(icon));

    // With no owner the icon is gone and the frame is as before.
    patch_world(&mut game, |world| {
        world.event_owner = 0;
        world.dialogs.records.clear();
    });
    game.render();
    assert!(!game.hud.shows_anchored_dialog());
    assert_eq!(game.event_icon_rect(), None);
    assert_eq!(game.canvas.color, before);
}

#[test]
fn coop_focus_disconnect_modal_replay_audio_order_and_async_startup_blur() {
    use sims_net::{
        Command as NetCommand, DialogAnswer as NetDialogAnswer, IrohConfig, ManifestDigest,
        MemoryMesh, SessionConfig, Transport as _,
    };
    use sims_vm::boot::save::Saved;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    let inject_dialogs = |game: &mut Game, count: usize| {
        let phone = *game
            .lot
            .world()
            .objects
            .iter()
            .find(|(_, o)| o.guid == 0x7F00_0030)
            .expect("open-pack phone object")
            .0;
        let saved = game.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        if let Some(obj) = world.objects.get_mut(&phone) {
            obj.set_flags(1, false);
        }
        for _ in 0..count {
            world.dialogs.records.push(sims_sim::Dialog {
                caller: phone,
                operands: [0, 0, 2, 0, 0, 1, 0, 0],
                status: 0,
            });
        }
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        game.lot
            .restore(Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");
    };

    // 1. P1: Disconnect in Options with Help Topics open and blocking dialogs:
    //    - 2-dialog case: Help Topics stays open without stepping under it;
    //      closing Help lets `advance_while` in Options replay prompt #1 and
    //      surface prompt #2 (never hidden under Help); prompt #2's 40 s
    //      auto-answer timer completes replay in Options, applies deferred
    //      manual pause, and switching Options -> Live succeeds.
    //    - 1-dialog case: closing Help and immediately calling
    //      `set_mode(Mode::Live)` (before `advance_while`) replays cleanly
    //      without `OrderError::Asking` and applies deferred manual pause.
    for dialog_count in [2usize, 1usize] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        host.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        inject_dialogs(&mut host, dialog_count);

        let mesh = MemoryMesh::new(171 + dialog_count as u64);
        let host_tx = mesh.add_node("mem://r17-c1-host");
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            ManifestDigest([0x71; 32]),
            CoopStartOptions {
                player_name: "Host".into(),
                prime_tick_on_start: false,
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
                ..CoopStartOptions::default()
            },
        )
        .expect("host start");

        // Tick 1 opens blocking prompt #1 in co-op.
        let _ = host.coop_pump(true, true).expect("open dialog 1");
        assert!(host.asking().is_some(), "prompt #1 must be active");
        let dlg_id = host
            .lot
            .coop()
            .and_then(|c| c.active_dialog)
            .expect("coop dialog id");

        // Manually pause and answer prompt #1 while paused so the answer stays
        // queued on the VM until replay.
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("manual pause");
        host.coop_submit_command(NetCommand::AnswerBlockingDialog {
            dialog_id: dlg_id,
            answer: NetDialogAnswer {
                status: 2,
                bitmap_id: None,
                text: None,
            },
        })
        .expect("answer dialog 1");
        let _ = host.coop_pump(true, true).expect("commit pause+answer");
        assert!(host.lot.has_answered_dialog());

        // Enter Options and open Help Topics, then disconnect from co-op.
        host.set_mode(sims_ui::command::Mode::Options);
        assert_eq!(host.mode(), sims_ui::command::Mode::Options);
        host.command(Command::OpenHelp, None);
        assert!(host.help_dialog().is_some());
        host.leave_coop();
        assert!(!host.coop_active());
        assert!(
            host.help_dialog().is_some(),
            "disconnect must keep Help Topics open"
        );
        assert!(
            host.lot.has_answered_dialog(),
            "disconnect must not step the lot underneath Help Topics"
        );

        // Close Help Topics while still in Options.
        assert!(host.dialog_confirm_key(DialogKey::Escape).redraw);
        assert!(host.help_dialog().is_none());
        assert_eq!(host.mode(), sims_ui::command::Mode::Options);

        if dialog_count == 2 {
            // `advance_while` in Options replays prompt #1 and surfaces prompt #2
            // cleanly with no modal reader covering it.
            let _ = host.advance_while(100_000, 100_000, |_| true);
            assert!(
                host.asking().is_some(),
                "replaying prompt #1 must open prompt #2"
            );
            assert!(host.help_dialog().is_none());
            assert_eq!(host.mode(), sims_ui::command::Mode::Options);

            // Letting prompt #2's 40 s auto-answer timer fire while still in
            // Options replays cleanly and applies the deferred manual pause.
            let _ = host.advance_while(45_000_000, 45_000_000, |_| true);
            assert!(host.asking().is_none());
            assert!(!host.lot.has_answered_dialog());
            assert!(
                host.paused(),
                "deferred manual pause from co-op must apply once prompt #2 replays"
            );
            host.set_mode(sims_ui::command::Mode::Live);
            assert_eq!(
                host.mode(),
                sims_ui::command::Mode::Live,
                "switching Options -> Live after prompt #2 auto-answers must succeed"
            );
        } else {
            // Immediate click on Live (before `advance_while`) must replay the
            // answered tick cleanly and switch to Live without `OrderError::Asking`.
            host.set_mode(sims_ui::command::Mode::Live);
            assert_eq!(
                host.mode(),
                sims_ui::command::Mode::Live,
                "switching Options -> Live after Help closes must not fail with OrderError::Asking"
            );
            assert!(!host.lot.has_answered_dialog());
            assert!(
                host.paused(),
                "deferred manual pause from co-op must apply once replay completes"
            );
        }
    }

    // 2. P2 #1: Cancelling or failing an unattached join must NOT consume a
    //    queued dialog answer or advance the offline lot.
    for reject_instead_of_cancel in [false, true] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        inject_dialogs(&mut peer, 1);
        assert_eq!(peer.run(1), 0, "offline lot stops on blocking dialog");
        assert!(peer.asking().is_some());
        peer.lot.answer(2).expect("answer offline dialog");
        assert!(peer.lot.has_answered_dialog());
        let ticks_before = peer.lot.ticks();

        let mesh = MemoryMesh::new(173 + u64::from(reject_instead_of_cancel));
        let host_tx = mesh.add_node("mem://r17-c2-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r17-c2-peer");
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            ManifestDigest([0xA1; 32]),
            CoopStartOptions::default(),
        )
        .expect("host start");
        peer.coop_start_join_with_transport(
            CoopTransport::memory(peer_tx),
            host_addr,
            ManifestDigest([0xB2; 32]),
            "Peer",
        )
        .expect("unattached peer join");
        assert!(peer.lot.coop().is_none(), "joiner lot is not attached yet");

        if reject_instead_of_cancel {
            for _ in 0..10 {
                let _ = mesh.step_n(4);
                let _ = host.coop_poll();
                let _ = mesh.step_n(4);
                let out = peer.coop_poll();
                if out.ended {
                    assert!(!out.detached_lot);
                    break;
                }
            }
            assert!(!peer.coop_active());
        } else {
            peer.leave_coop();
            assert!(!peer.coop_active());
        }
        assert!(
            peer.lot.has_answered_dialog(),
            "unattached join cancel/reject must leave offline answered dialog untouched"
        );
        assert_eq!(
            peer.lot.ticks(),
            ticks_before,
            "unattached join cancel/reject must not advance the offline lot"
        );
        host.leave_coop();
    }

    // 3. P2 #2: Sounds emitted during a dialog replay tick that applies a
    //    deferred manual pause must reach the mixer BEFORE `SoundEvent::Pause`
    //    so they are held instead of starting after `Pause`.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        host.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        inject_dialogs(&mut host, 1);

        let mut feed = crate::sound::Feed::default();
        feed.update(&mut host, |_| {});

        let mesh = MemoryMesh::new(175);
        let host_tx = mesh.add_node("mem://r17-c3-host");
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            ManifestDigest([0x73; 32]),
            CoopStartOptions {
                player_name: "Host".into(),
                prime_tick_on_start: false,
                ..CoopStartOptions::default()
            },
        )
        .expect("host start");

        let _ = host.coop_pump(true, true).expect("open dialog");
        let dlg_id = host
            .lot
            .coop()
            .and_then(|c| c.active_dialog)
            .expect("coop dialog id");
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("manual pause");
        host.coop_submit_command(NetCommand::AnswerBlockingDialog {
            dialog_id: dlg_id,
            answer: NetDialogAnswer {
                status: 2,
                bitmap_id: None,
                text: None,
            },
        })
        .expect("answer dialog");
        let _ = host.coop_pump(true, true).expect("commit pause+answer");
        // Clear any earlier sounds and verify `Feed` currently sees paused == true
        // in co-op, then leave while Help Topics defers replay so we can observe
        // the exact unpaused -> paused replay transition.
        feed.update(&mut host, |_| {});
        host.command(Command::OpenHelp, None);
        host.leave_coop();
        assert!(!host.paused(), "pre-replay world is unpaused");
        feed.update(&mut host, |_| {});
        // Close Help and seed a sound just before the replay tick so even if
        // the open-pack lot emits zero step sounds on this tick, both queued
        // and step sounds are verified ahead of `SoundEvent::Pause`.
        assert!(host.dialog_confirm_key(DialogKey::Escape).redraw);
        host.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "replay_marker_sfx".into(),
        }]);
        assert_eq!(host.run(1), 1);
        assert!(host.paused(), "deferred manual pause applied on replay");

        let mut events = Vec::new();
        feed.update(&mut host, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let sfx_pos = events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "replay_marker_sfx")
            })
            .expect("replay sound must be emitted");
        let pause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("deferred manual pause must emit SoundEvent::Pause");
        assert!(
            sfx_pos < pause_pos,
            "replay sounds must arrive BEFORE SoundEvent::Pause (got sfx={sfx_pos}, pause={pause_pos})"
        );
    }

    // 4. P2 #3: Focus loss during async `CoopPhase::Starting` (both host and
    //    join) must be preserved into `Active` and pause the session once
    //    connected/ready, while blur-then-refocus during `Starting` stays unpaused.
    {
        let manifest = ManifestDigest([0x74; 32]);

        // 4a. Host blurs during async startup -> pauses once active & ticked.
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        host.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        let mut host_feed = crate::sound::Feed::default();
        host_feed.update(&mut host, |_| {});
        host.coop_start_host_async(Some(CoopStartOptions {
            player_name: "AsyncHost".into(),
            iroh_config: IrohConfig::Loopback,
            manifest_override: Some(manifest),
            ..CoopStartOptions::default()
        }))
        .expect("start host async");
        assert!(host.coop.is_starting());
        assert!(!host_feed.set_focused(false, &mut host, |_| {}));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while host.coop.is_starting() && std::time::Instant::now() < deadline {
            let _ = host.coop_poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            host.coop.is_active(),
            "async host must enter Active within timeout"
        );
        let _ = host.coop_pump(true, true).expect("host pump after startup");
        assert!(
            host.paused(),
            "blur during async host startup must pause the session once active"
        );
        assert!(
            host.coop.session().expect("s").time.explicit_pause_is_focus,
            "pause from async-startup blur must be a focus pause"
        );

        // Refocus host so the session resumes, then test peer async join blur.
        assert!(!host_feed.set_focused(true, &mut host, |_| {}));
        let _ = host.coop_pump(true, true).expect("host resume pump");
        assert!(!host.paused());

        // 4b. Peer blurs during async join startup -> pauses both peers once synced.
        let ticket = host
            .coop_invite_ticket()
            .expect("host invite ticket")
            .to_owned();
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        peer.resize([800, 600]);
        assert_eq!(peer.run(1), 1);
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});
        peer.coop_start_join_async(
            ticket,
            Some(CoopStartOptions {
                player_name: "AsyncPeer".into(),
                iroh_config: IrohConfig::Loopback,
                manifest_override: Some(manifest),
                ..CoopStartOptions::default()
            }),
        )
        .expect("start join async");
        assert!(peer.coop.is_starting());
        assert!(!peer_feed.set_focused(false, &mut peer, |_| {}));

        let join_deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while std::time::Instant::now() < join_deadline {
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = peer.coop_pump(false, true).expect("peer pump");
            if peer.coop.is_active() && peer.lot.coop().is_some() && host.paused() && peer.paused()
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            host.paused() && peer.paused(),
            "blur during async join startup must pause both peers once connected & synced"
        );
        assert!(peer.coop.session().expect("s").time.explicit_pause_is_focus);

        // Refocus peer -> both resume cleanly.
        assert!(!peer_feed.set_focused(true, &mut peer, |_| {}));
        let resume_deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < resume_deadline {
            let _ = host.coop_pump(true, true).expect("host pump");
            let _ = peer.coop_pump(false, true).expect("peer pump");
            if !host.paused() && !peer.paused() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!host.paused() && !peer.paused());
        peer.leave_coop();
        host.leave_coop();

        // 4c. Blur then refocus during async host startup must stay unpaused.
        let mut host2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host2");
        host2.resize([800, 600]);
        assert_eq!(host2.run(1), 1);
        let mut feed2 = crate::sound::Feed::default();
        feed2.update(&mut host2, |_| {});
        host2
            .coop_start_host_async(Some(CoopStartOptions {
                player_name: "AsyncHost2".into(),
                iroh_config: IrohConfig::Loopback,
                manifest_override: Some(manifest),
                ..CoopStartOptions::default()
            }))
            .expect("start host2 async");
        assert!(host2.coop.is_starting());
        assert!(!feed2.set_focused(false, &mut host2, |_| {}));
        assert!(!feed2.set_focused(true, &mut host2, |_| {}));
        let deadline2 = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while host2.coop.is_starting() && std::time::Instant::now() < deadline2 {
            let _ = host2.coop_poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(host2.coop.is_active());
        let _ = host2.coop_pump(true, true).expect("host2 pump");
        assert!(
            !host2.paused(),
            "blur followed by refocus during async startup must stay unpaused"
        );
        host2.leave_coop();
    }

    // 5. Co-op batch catch-up audio ordering: when one catch-up pass queues
    //    sounds from an unpaused batch and a later batch in the same pass
    //    commits a focus pause, `Feed::update` must deliver those sounds
    //    BEFORE `SoundEvent::Pause` so they are held instead of playing while paused.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(185);
        let host_tx = mesh.add_node("mem://r18-c5-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r18-c5-peer");
        let manifest = ManifestDigest([0x85; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions::default(),
        )
        .expect("host start");
        peer.coop_start_join_with_transport(
            CoopTransport::memory(peer_tx),
            host_addr,
            manifest,
            "Peer",
        )
        .expect("peer join");
        for _ in 0..25 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer");
        }
        assert!(!host.paused() && !peer.paused());

        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Host schedules one unpaused tick, then blurs and schedules a second
        // tick carrying `AcquireFocusPause`, BEFORE `peer` pumps either batch.
        let _ = host.coop_pump(true, true).expect("host unpaused tick");
        host.request_coop_focus_pause(true);
        let _ = host.coop_pump(true, true).expect("host focus pause tick");
        assert!(host.paused());

        // Seed an unpaused sound on `peer` representing batch-1 sound output,
        // then let `peer` catch up across both batches in one pass.
        peer.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "coop_catchup_pre_pause_sfx".into(),
        }]);
        let _ = mesh.step_n(12);
        let stats = peer.coop_pump(false, true).expect("peer catch-up");
        assert!(stats.batches_applied >= 2);
        assert!(peer.paused());

        let mut events = Vec::new();
        peer_feed.update(&mut peer, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let sfx_pos = events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "coop_catchup_pre_pause_sfx")
            })
            .expect("pre-pause catch-up sound must be emitted");
        let pause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("catch-up focus pause must emit SoundEvent::Pause");
        assert!(
            sfx_pos < pause_pos,
            "co-op catch-up sounds must arrive BEFORE SoundEvent::Pause (got sfx={sfx_pos}, pause={pause_pos})"
        );
        peer.leave_coop();
        host.leave_coop();
    }

    // 6. Co-op blocking-dialog audio pause boundary (both ordinary batch and
    //    host prime tick): opening a blocking dialog pauses the session even
    //    though the frozen pre-tick world keeps global 17 unpaused, so prior
    //    unpaused sounds must reach the mixer BEFORE `SoundEvent::Pause`.
    for use_prime_tick in [false, true] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        host.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        inject_dialogs(&mut host, 1);

        let mut feed = crate::sound::Feed::default();
        feed.update(&mut host, |_| {});

        let mesh = MemoryMesh::new(196 + u64::from(use_prime_tick));
        let host_tx = mesh.add_node("mem://r19-c6-host");
        host.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "coop_dialog_pre_pause_sfx".into(),
        }]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            ManifestDigest([0x96; 32]),
            CoopStartOptions {
                player_name: "Host".into(),
                prime_tick_on_start: use_prime_tick,
                ..CoopStartOptions::default()
            },
        )
        .expect("host start");
        if !use_prime_tick {
            let _ = host.coop_pump(true, true).expect("open dialog batch");
        }
        assert!(host.asking().is_some(), "blocking dialog must be active");
        assert!(
            !host.paused(),
            "frozen pre-tick world keeps global 17 unpaused"
        );
        assert!(
            host.audio_paused(),
            "co-op blocking dialog must pause mixer audio"
        );

        let mut events = Vec::new();
        feed.update(&mut host, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let sfx_pos = events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "coop_dialog_pre_pause_sfx")
            })
            .expect("pre-dialog sound must be emitted");
        let pause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("blocking dialog must emit SoundEvent::Pause");
        assert!(
            sfx_pos < pause_pos,
            "sounds before co-op blocking dialog (prime={use_prime_tick}) must arrive BEFORE SoundEvent::Pause (sfx={sfx_pos}, pause={pause_pos})"
        );

        // Blurring and refocusing while the co-op blocking dialog remains open
        // must NOT resend `SoundEvent::Pause` on subsequent `Feed::update` calls.
        assert!(!feed.set_focused(false, &mut host, |_| {}));
        let mut after_blur = Vec::new();
        feed.update(&mut host, |input| {
            if let crate::sound::Input::Events(batch) = input {
                after_blur.extend(batch);
            }
        });
        assert!(
            !after_blur
                .iter()
                .any(|e| matches!(e, sims_audio::SoundEvent::Pause)),
            "blurring during an open co-op blocking dialog must not resend Pause: {after_blur:?}"
        );
        assert!(!feed.set_focused(true, &mut host, |_| {}));
        let mut after_refocus = Vec::new();
        feed.update(&mut host, |input| {
            if let crate::sound::Input::Events(batch) = input {
                after_refocus.extend(batch);
            }
        });
        assert!(
            !after_refocus
                .iter()
                .any(|e| matches!(e, sims_audio::SoundEvent::Pause)),
            "refocusing during an open co-op blocking dialog must not resend Pause: {after_refocus:?}"
        );
        host.leave_coop();
    }

    // 7. Saving while hosting a co-op session must NOT persist temporary co-op
    //    pauses (such as a guest's focus pause or remote Buy mode), while still
    //    persisting an explicit manual pause.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(207);
        let host_tx = mesh.add_node("mem://r20-c7-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r20-c7-peer");
        let manifest = ManifestDigest([0xA7; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions::default(),
        )
        .expect("host start");
        peer.coop_start_join_with_transport(
            CoopTransport::memory(peer_tx),
            host_addr,
            manifest,
            "Peer",
        )
        .expect("peer join");
        for _ in 0..25 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer");
        }
        assert!(!host.paused());

        // Guest acquires focus pause -> live host is paused, but offline save
        // taken while hosting must strip the temporary focus pause.
        peer.request_coop_focus_pause(true);
        for _ in 0..10 {
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer");
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
        }
        assert!(host.paused());
        assert!(host.coop.session().expect("s").time.explicit_pause_is_focus);
        let saved_focus = host.save().expect("save while guest focus-paused");
        assert!(
            !saved_focus.world().paused(),
            "offline save while hosting must not persist a temporary co-op focus pause"
        );
        assert!(
            host.paused(),
            "saving must leave the live co-op host world paused"
        );

        // Guest switches to Buy while host stays in Live -> offline save must
        // keep Live mode and unpaused state.
        peer.request_coop_focus_pause(false);
        peer.set_mode(sims_ui::command::Mode::Buy);
        for _ in 0..10 {
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer");
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
        }
        assert!(host.paused());
        assert_eq!(host.lot.mode(), sims_vm::PanelMode::Buy);
        let saved_remote_buy = host.save().expect("save while guest in Buy");
        assert!(
            !saved_remote_buy.world().paused(),
            "offline save while hosting must not persist remote Buy pause"
        );
        assert_eq!(
            sims_vm::panel_mode(saved_remote_buy.world()),
            sims_vm::PanelMode::Live,
            "offline save while hosting must restore host's Live mode"
        );
        assert_eq!(
            host.lot.mode(),
            sims_vm::PanelMode::Buy,
            "saving must leave the live co-op host world in Buy mode while guest is in Buy"
        );

        // Explicit manual pause IS preserved in the offline save.
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("manual pause");
        for _ in 0..6 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
        }
        let saved_manual = host.save().expect("save while manually paused");
        assert!(
            saved_manual.world().paused(),
            "offline save while hosting must preserve an explicit manual pause"
        );
        peer.leave_coop();
        host.leave_coop();
    }

    // 8. Focus rollback recovery across host failover must NOT override a new
    //    host's manual resume even when the new host's `explicit_pause_gen` is
    //    lower than the blurred peer's old-epoch focus pause generation.
    {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(228);
        let t1 = mesh.add_node("mem://r22-p1");
        let addr1 = t1.local_address().clone();
        let t2 = mesh.add_node("mem://r22-p2");
        let t3 = mesh.add_node("mem://r22-p3");
        let manifest = ManifestDigest([0xC8; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(t1),
            manifest,
            CoopStartOptions {
                player_name: "P1".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    tick_delay: 4,
                    ..SessionConfig::default()
                },
                ..CoopStartOptions::default()
            },
        )
        .expect("p1 host");
        p2.coop_start_join_with_transport(CoopTransport::memory(t2), addr1.clone(), manifest, "P2")
            .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(t3), addr1, manifest, "P3")
            .expect("p3 join");

        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2");
            let _ = p3.coop_pump(false, true).expect("p3");
        }
        assert!(p1.lot.coop().is_some() && p2.lot.coop().is_some() && p3.lot.coop().is_some());

        // Stop pumping P2 so P2 lags at `explicit_pause_gen == 0`, while P1
        // and P3 advance through two manual toggles + P3's focus acquire
        // (`explicit_pause_gen == 5` in epoch 1) without exceeding host lead.
        for paused in [true, false, true, false] {
            p1.coop_submit_command(NetCommand::SetPaused { paused })
                .expect("p1 toggle");
            for _ in 0..2 {
                let _ = mesh.step_n(4);
                let _ = p1.coop_pump(true, true).expect("p1");
                let _ = mesh.step_n(4);
                let _ = p3.coop_pump(false, true).expect("p3");
            }
            assert_eq!(p3.paused(), paused, "P3 must commit P1 toggle {paused}");
        }
        p3.request_coop_focus_pause(true);
        for _ in 0..4 {
            let _ = mesh.step_n(4);
            let _ = p3.coop_pump(false, true).expect("p3");
            let _ = mesh.step_n(4);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh.step_n(4);
            let _ = p3.coop_pump(false, true).expect("p3");
        }
        let p3_time = &p3.coop.session().expect("p3").time;
        assert!(
            p3_time.explicit_pause
                && p3_time.explicit_pause_is_focus
                && p3_time.explicit_pause_by == p3.coop.local_player_id(),
            "P3 must own the committed focus pause before failover: {p3_time:?}"
        );
        let p3_old_gen = p3_time.explicit_pause_gen;
        assert!(
            p3_old_gen >= 5,
            "expected p3_old_gen >= 5, got {p3_old_gen}"
        );
        assert_eq!(p2.coop.session().expect("p2").time.explicit_pause_gen, 0);

        // Drop P1's link to P2/P3 and leave so P2 promotes at its lagging tick
        // (`gen == 0`, `epoch == 2`).
        p1.leave_coop();
        for _ in 0..12 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            if p2.coop.is_host() {
                break;
            }
        }
        assert!(p2.coop.is_host(), "lagging P2 must promote to host");

        // Before sending P3's takeover snapshot, P2 manually pauses (gen=1)
        // and manually resumes (gen=2 < 5, epoch=2).
        for paused in [true, false] {
            p2.coop_submit_command(NetCommand::SetPaused { paused })
                .expect("p2 manual toggle");
            let _ = p2.coop_pump(true, true).expect("p2 pump");
        }
        assert!(!p2.paused());
        let p2_gen = p2.coop.session().expect("p2").time.explicit_pause_gen;
        assert!(
            p2_gen < p3_old_gen,
            "new host gen {p2_gen} must be strictly below P3 old gen {p3_old_gen}"
        );

        // Now pump P2 and P3 so P3 adopts failover, restores P2's takeover
        // snapshot, and runs several ticks: P3 must NOT override P2's epoch-2
        // manual resume.
        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(true, true).expect("p2");
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, true).expect("p3");
        }
        assert!(
            !p2.paused() && !p3.paused(),
            "blurred P3 must not override new host P2's manual resume despite lower explicit_pause_gen"
        );
        p3.leave_coop();
        p2.leave_coop();
    }

    // 9. Co-op catch-up `paused -> Unpause + running sounds -> Pause` must
    //    deliver `SoundEvent::Unpause`, then the running sounds, then `SoundEvent::Pause`
    //    so running-tick sounds are never fed to a still-paused mixer.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(229);
        let host_tx = mesh.add_node("mem://r22-c9-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r22-c9-peer");
        let manifest = ManifestDigest([0xC9; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions::default(),
        )
        .expect("host start");
        peer.coop_start_join_with_transport(
            CoopTransport::memory(peer_tx),
            host_addr,
            manifest,
            "Peer",
        )
        .expect("peer join");
        for _ in 0..25 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer");
        }

        // Start paused on both peers and sync `peer_feed` while paused.
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("initial pause");
        for _ in 0..8 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer");
        }
        assert!(peer.paused());
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Host unpauses (batch 1), then focus-pauses (batch 2), before `peer`
        // catches up across both transitions in one pass.
        host.coop_submit_command(NetCommand::SetPaused { paused: false })
            .expect("resume");
        let _ = host.coop_pump(true, true).expect("host resume tick");
        assert!(!host.paused());
        host.request_coop_focus_pause(true);
        let _ = host.coop_pump(true, true).expect("host re-pause tick");
        assert!(host.paused());

        // Deliver both batches to peer and pump one batch at a time BEFORE
        // `peer_feed.update` so we can inject a running-tick sound right after
        // the resume batch and before the re-pause batch.
        let _ = mesh.step_n(12);
        let _ = peer.coop_poll();
        let b1_paused_before = peer.audio_paused();
        let b1 = peer
            .coop
            .step_next_batch(&mut peer.lot, true)
            .expect("peer batch 1")
            .expect("resume batch ready");
        peer.apply_coop_batch_side_effects(&b1, b1_paused_before);
        assert!(!peer.audio_paused());
        peer.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "coop_running_between_pauses_sfx".into(),
        }]);
        let b2_paused_before = peer.audio_paused();
        let b2 = peer
            .coop
            .step_next_batch(&mut peer.lot, true)
            .expect("peer batch 2")
            .expect("re-pause batch ready");
        peer.apply_coop_batch_side_effects(&b2, b2_paused_before);
        assert!(peer.audio_paused());

        let mut events = Vec::new();
        peer_feed.update(&mut peer, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let unpause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Unpause))
            .expect("catch-up resume must emit SoundEvent::Unpause");
        let sfx_pos = events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "coop_running_between_pauses_sfx")
            })
            .expect("running-tick sound must be emitted");
        let pause_pos = events
            .iter()
            .rposition(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("catch-up re-pause must emit SoundEvent::Pause");
        assert!(
            unpause_pos < sfx_pos && sfx_pos < pause_pos,
            "expected Unpause < running sfx < Pause, got unpause={unpause_pos}, sfx={sfx_pos}, pause={pause_pos}, events={events:?}"
        );
        peer.leave_coop();
        host.leave_coop();
    }
}

/// A Special Effect's presentation on the open pack's lot: its first
/// person, the save round trip done so frames are drawn alike, and the
/// frame before any effect.
fn special_effect_lot() -> (Game, u16, Vec<u32>) {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    let person = game.lot.world().people[0];
    let saved = game.lot.save().expect("save");
    game.lot.restore(saved).expect("restore");
    game.render();
    let before = game.canvas.color.clone();
    (game, person, before)
}

fn special_effect(target: u16) -> sims_vm::SpecialEffect {
    sims_vm::SpecialEffect {
        target,
        show: true,
        centre: false,
        only_unseen: false,
        snapshot: false,
        duration_ms: 0,
        size: 1,
        style: 2,
        caption: Some("A made-up caption".into()),
    }
}

fn played(game: &mut Game, name: &str) -> bool {
    game.take_sounds()
        .iter()
        .any(|s| matches!(s, SoundEvent::Play { name: n, .. } if n == name))
}

#[test]
fn a_special_effect_opens_the_picture_in_picture_window_and_closing_it_restores_the_lot() {
    use sims_ui::frame::Rect;

    let (mut game, person, before) = special_effect_lot();
    let hash = game.lot.world().hash();
    game.special_effect(&special_effect(person));
    game.render();
    // 0x525234..0x52535a: 200 square for size 1, 5 in from the house
    // viewport's right and bottom (800 by 500 with the strip open).
    let (vw, vh) = game.house_viewport_size();
    assert_eq!((vw, vh), (800, 500));
    let window = Rect::new(595, 295, 200, 200);
    assert_eq!(game.pip_window(), Some((window, person)));
    assert_eq!(game.pip_caption(), Some("A made-up caption"));
    let at = |x: i32, y: i32| y as usize * 800 + x as usize;
    // The 2-pixel black frame.
    for [x, y] in [[595, 295], [596, 400], [794, 400], [700, 494]] {
        assert_eq!(game.canvas.color[at(x, y)], 0, "({x}, {y})");
    }
    // A live view inside it: more than one colour, and not the lot that
    // was there.
    let inside: Vec<u32> = (300..440)
        .flat_map(|y| (600..790).map(move |x| (x, y)))
        .map(|(x, y)| game.canvas.color[at(x, y)])
        .collect();
    assert!(inside.iter().any(|&p| p != inside[0]));
    assert!(
        (300..440)
            .flat_map(|y| (600..790).map(move |x| (x, y)))
            .any(|(x, y)| game.canvas.color[at(x, y)] != before[at(x, y)])
    );
    // Nothing outside the window changed.
    let changed = (0..before.len())
        .filter(|&i| game.canvas.color[i] != before[i])
        .map(|i| [(i % 800) as i32, (i / 800) as i32])
        .find(|&[x, y]| !window.contains(x, y));
    assert_eq!(changed, None);
    // The presentation leaves the world as it was.
    assert_eq!(game.lot.world().hash(), hash);

    // Every press on it is its own: no camera drag starts there.
    let middle = [695, 340];
    assert!(game.lot_window_takes(middle));
    assert!(!game.lot_window_takes([100, 100]));

    // Its close button (0x525103) takes it down, and the lot under it is
    // drawn again exactly as it was.
    let close = sims_ui::pip::close_rect(window, &game.hud.art);
    let origin = game.view.camera.origin;
    game.press([close.x + close.width / 2, close.y + close.height / 2]);
    assert_eq!(game.pip_window(), None);
    assert_eq!(game.view.camera.origin, origin);
    game.render();
    assert_eq!(game.canvas.color, before);
    assert!(!game.lot_window_takes(middle));

    // Shown again, the same effect without flag 1 takes it down
    // (0x525390); one for another target leaves it.
    game.special_effect(&special_effect(person));
    let hide = |target| sims_vm::SpecialEffect {
        show: false,
        ..special_effect(target)
    };
    game.special_effect(&hide(person.wrapping_add(1)));
    assert!(game.pip_window().is_some());
    game.special_effect(&hide(person));
    assert_eq!(game.pip_window(), None);
    game.render();
    assert_eq!(game.canvas.color, before);
}

#[test]
fn the_picture_in_picture_window_times_out_and_a_click_inside_slides_to_its_target() {
    let (mut game, person, _) = special_effect_lot();
    // A timed window (0x5254fd) closes when its duration has run out.
    game.special_effect(&sims_vm::SpecialEffect {
        duration_ms: 2000,
        ..special_effect(person)
    });
    game.render();
    assert!(game.pip_window().is_some());
    game.clock_us += 1_999_999;
    game.render();
    assert!(game.pip_window().is_some());
    // Another target is refused while it is timed (0x52513b..0x52515c).
    let other = game
        .lot
        .world()
        .objects
        .keys()
        .copied()
        .find(|&id| id != person)
        .expect("another object");
    game.special_effect(&special_effect(other));
    assert_eq!(game.pip_window().map(|(_, t)| t), Some(person));
    game.clock_us += 1;
    game.render();
    assert_eq!(game.pip_window(), None);

    // A click inside, off the close button, ends the follow and slides
    // the camera to the target before it closes (0x52547b).
    game.special_effect(&special_effect(person));
    game.render();
    let (window, _) = game.pip_window().expect("shown");
    game.view.camera.origin[0] += 400;
    let away = game.view.camera.origin;
    game.press([window.x + 20, window.y + window.height / 2]);
    assert_eq!(game.pip_window(), None);
    assert!(game.camera_panning() || game.view.camera.origin != away);
}

#[test]
fn the_picture_is_drawn_again_each_frame_only_with_live_pip_on() {
    let (mut game, person, _) = special_effect_lot();
    let window = sims_ui::frame::Rect::new(595, 295, 200, 200);
    let picture = |game: &Game| -> Vec<u32> {
        (window.y + 10..window.y + 150)
            .flat_map(|y| (window.x + 10..window.x + 190).map(move |x| (x, y)))
            .map(|(x, y)| game.canvas.color[y as usize * 800 + x as usize])
            .collect()
    };
    for live in [true, false] {
        game.hud.controls.options.play.live_pip = live;
        game.view.camera.rotation = 0;
        game.special_effect(&special_effect(person));
        game.render();
        let first = picture(&game);
        // The view turns: a live picture turns with it (0x5250be), a
        // frozen one stays as it was drawn.
        game.view.camera.rotation = 1;
        game.render();
        assert_eq!(picture(&game) != first, live, "live_pip {live}");
        game.close_pip(person);
    }
}

#[test]
fn coop_focus_pause_r23_buffered_resume_snapshot_unpause_and_cap() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{
        Command as NetCommand, ManifestDigest, MemoryMesh, SessionConfig, Transport as _,
    };

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. Recovered `WantAcquire { failover_epoch }` must still be cancelled if
    //    a buffered post-snapshot batch applies the new host's manual resume
    //    before the peer flushes its staged focus goal.
    {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(230);
        let t1 = mesh.add_node("mem://r23-c10-p1");
        let addr1 = t1.local_address().clone();
        let t2 = mesh.add_node("mem://r23-c10-p2");
        let t3 = mesh.add_node("mem://r23-c10-p3");
        let manifest = ManifestDigest([0xCA; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(t1),
            manifest,
            CoopStartOptions {
                player_name: "P1".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    tick_delay: 4,
                    ..SessionConfig::default()
                },
                ..CoopStartOptions::default()
            },
        )
        .expect("p1 host");
        p2.coop_start_join_with_transport(CoopTransport::memory(t2), addr1.clone(), manifest, "P2")
            .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(t3), addr1, manifest, "P3")
            .expect("p3 join");
        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2");
            let _ = p3.coop_pump(false, true).expect("p3");
        }

        // Advance P1 and P3 while P2 lags at gen=0, epoch=0, staying within
        // `max_ticks_ahead_of_slowest` so P3's focus pause actually commits.
        for paused in [true, false, true, false] {
            p1.coop_submit_command(NetCommand::SetPaused { paused })
                .expect("p1 toggle");
            for _ in 0..2 {
                let _ = mesh.step_n(4);
                let _ = p1.coop_pump(true, true).expect("p1");
                let _ = mesh.step_n(4);
                let _ = p3.coop_pump(false, true).expect("p3");
            }
            assert_eq!(p3.paused(), paused, "P3 must commit P1 toggle {paused}");
        }
        p3.request_coop_focus_pause(true);
        for _ in 0..4 {
            let _ = mesh.step_n(4);
            let _ = p3.coop_pump(false, true).expect("p3");
            let _ = mesh.step_n(4);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh.step_n(4);
            let _ = p3.coop_pump(false, true).expect("p3");
        }
        let p3_time = &p3.coop.session().expect("p3").time;
        assert!(
            p3_time.explicit_pause
                && p3_time.explicit_pause_is_focus
                && p3_time.explicit_pause_by == p3.coop.local_player_id()
                && p3_time.explicit_pause_gen >= 5,
            "P3 must own the committed focus pause before failover: {p3_time:?}"
        );
        assert_eq!(p2.coop.session().expect("p2").time.explicit_pause_gen, 0);

        // P1 leaves; lagging P2 promotes at epoch=2, gen=0, unpaused.
        p1.leave_coop();
        for _ in 0..12 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            if p2.coop.is_host() {
                break;
            }
        }
        assert!(p2.coop.is_host());

        // Let P3 adopt failover and restore P2's epoch-2 snapshot BEFORE P2
        // manually pauses+resumes, using `coop_poll` only so P3 stages
        // `WantAcquire { failover_epoch: Some(2) }` without flushing it yet.
        let mut p3_restored = false;
        for _ in 0..20 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            let _ = mesh.step_n(4);
            if p3.coop_poll().snapshot_restored {
                p3_restored = true;
                break;
            }
        }
        assert!(p3_restored, "P3 must restore P2's takeover snapshot");
        assert!(
            p3.coop.expected_explicit_pause(),
            "P3 must have staged failover-guarded WantAcquire after snapshot restore"
        );

        // Before P3 flushes its staged goal, new host P2 manually pauses and
        // resumes in epoch 2 (`explicit_pause_epoch == 2`, `explicit_pause == false`).
        for paused in [true, false] {
            p2.coop_submit_command(NetCommand::SetPaused { paused })
                .expect("p2 epoch-2 toggle");
            let _ = p2.coop_pump(true, true).expect("p2 pump");
        }
        assert!(!p2.paused());

        // Deliver both epoch-2 batches to P3 while staying BELOW P3's playback
        // buffer threshold (`tick_delay == 4`, `flush_peer == false` as in the
        // live peer loop): P3 flushes `AcquireFocusPause { max_explicit_pause_epoch: Some(2) }`
        // onto the wire before playing back P2's manual resume, and P2 must
        // stamp it and authoritatively return `IgnoredBySession(StaleFocusPause)`.
        let p3_id = p3.coop.local_player_id().expect("p3 id");
        let p2_epoch = p2.coop.session().expect("p2 session").epoch;
        let _ = mesh.step_n(6);
        let live_stats = p3.coop_pump(false, false).expect("p3 live peer pass");
        assert_eq!(
            live_stats.batches_applied, 0,
            "2 buffered batches must remain below tick_delay=4 playback threshold"
        );
        assert!(
            p3.coop.has_pending_local_pause(),
            "P3 must transmit guarded AcquireFocusPause onto the wire before buffered resume plays back"
        );
        let mut saw_stale_focus_ignore = false;
        for _ in 0..25 {
            let _ = mesh.step_n(6);
            let _ = p2.coop_poll();
            let _ = p2.coop.advance_host_tick().expect("p2 host tick");
            while let Some(report) = p2.coop.step_next_batch(&mut p2.lot, true).expect("p2 step") {
                for (stamped, status) in &report.command_results {
                    if stamped.issuer == p3_id
                        && matches!(
                            (&stamped.command, status),
                            (
                                NetCommand::AcquireFocusPause {
                                    max_explicit_pause_epoch: Some(epoch),
                                },
                                sims_vm::coop::CoopCommandStatus::IgnoredBySession(
                                    sims_net::CommandIgnoreReason::StaleFocusPause,
                                ),
                            ) if *epoch == p2_epoch
                        )
                    {
                        saw_stale_focus_ignore = true;
                    }
                }
                p2.apply_coop_batch_side_effects(&report, false);
            }
            let _ = mesh.step_n(6);
            let _ = p3.coop_pump(false, false).expect("p3");
        }
        let _ = p3.coop_pump(false, true).expect("p3 drain");
        assert!(
            saw_stale_focus_ignore,
            "new host P2 must stamp P3's guarded AcquireFocusPause and return IgnoredBySession(StaleFocusPause)"
        );
        assert!(
            !p2.paused() && !p3.paused(),
            "guarded AcquireFocusPause must be ignored at execution after new host's epoch-2 manual resume"
        );
        p3.leave_coop();
        p2.leave_coop();
    }

    // 2. A snapshot restore that transitions `paused -> unpaused` followed in
    //     the same catch-up pass by running-tick sounds and a pausing batch
    //     must emit `Unpause < running sfx < Pause`.
    {
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(231);
        let t1 = mesh.add_node("mem://r23-c11-p1");
        let addr1 = t1.local_address().clone();
        let t2 = mesh.add_node("mem://r23-c11-p2");
        let t3 = mesh.add_node("mem://r23-c11-p3");
        let manifest = ManifestDigest([0xCB; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(t1),
            manifest,
            CoopStartOptions {
                player_name: "P1".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    tick_delay: 4,
                    ..SessionConfig::default()
                },
                ..CoopStartOptions::default()
            },
        )
        .expect("p1 host");
        p2.coop_start_join_with_transport(CoopTransport::memory(t2), addr1.clone(), manifest, "P2")
            .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(t3), addr1, manifest, "P3")
            .expect("p3 join");
        for _ in 0..30 {
            let _ = mesh.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2");
            let _ = p3.coop_pump(false, true).expect("p3");
        }

        // Stop pumping P2 while unpaused; pause P1 and P3 and sync `p3_feed`
        // while paused.
        p1.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("p1 pause");
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh.step_n(4);
            let _ = p3.coop_pump(false, true).expect("p3");
        }
        assert!(p3.audio_paused());
        assert!(!p2.audio_paused());
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // P1 leaves; unpaused P2 promotes and sends P3 an unpaused takeover
        // snapshot. Once P3 restores that snapshot (`paused -> unpaused`),
        // inject a running-tick sound and apply P2's next pausing batch before
        // `p3_feed.update`.
        p1.leave_coop();
        for _ in 0..12 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            if p2.coop.is_host() {
                break;
            }
        }
        assert!(p2.coop.is_host() && !p2.audio_paused());

        let mut p3_restored = false;
        for _ in 0..20 {
            let _ = mesh.step_n(4);
            let _ = p2.coop_poll();
            let _ = mesh.step_n(4);
            if p3.coop_poll().snapshot_restored {
                p3_restored = true;
                break;
            }
        }
        assert!(p3_restored && !p3.audio_paused());
        p3.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "snapshot_resume_running_sfx".into(),
        }]);
        p2.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("p2 pause");
        let _ = p2.coop_pump(true, true).expect("p2 pause tick");
        for _ in 0..8 {
            let _ = mesh.step_n(4);
            let _ = p3.coop_pump(false, true).expect("p3");
            if p3.audio_paused() {
                break;
            }
        }
        assert!(p3.audio_paused());

        let mut events = Vec::new();
        p3_feed.update(&mut p3, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let unpause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Unpause))
            .expect("snapshot resume must emit SoundEvent::Unpause");
        let sfx_pos = events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "snapshot_resume_running_sfx")
            })
            .expect("post-snapshot running sound must be emitted");
        let pause_pos = events
            .iter()
            .rposition(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("subsequent pause must emit SoundEvent::Pause");
        assert!(
            unpause_pos < sfx_pos && sfx_pos < pause_pos,
            "expected Unpause < running sfx < Pause after snapshot resume, got unpause={unpause_pos}, sfx={sfx_pos}, pause={pause_pos}"
        );
        p3.leave_coop();
        p2.leave_coop();
    }

    // 3. Exceeding `SOUNDS_KEPT` (4096) in `pre_pause_audio` between an
    //     intermediate `Unpause` and final `Pause` must drop only the oldest
    //     sound events, never evicting the preceding `Unpause` transition.
    {
        let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("game");
        game.resize([800, 600]);
        assert_eq!(game.run(1), 1);
        game.set_paused(true);
        let mut feed = crate::sound::Feed::default();
        feed.update(&mut game, |_| {});

        game.record_coop_audio_pause_transition(false);
        let first_batch: Vec<_> = (0..4096)
            .map(|i| sims_vm::SoundEvent::Play {
                object: 1,
                name: format!("cap_sfx_{i}"),
            })
            .collect();
        game.keep_sounds(first_batch);
        game.mark_audio_pause_boundary();
        let overflow_batch: Vec<_> = (4096..4116)
            .map(|i| sims_vm::SoundEvent::Play {
                object: 1,
                name: format!("cap_sfx_{i}"),
            })
            .collect();
        game.keep_sounds(overflow_batch);
        game.mark_audio_pause_boundary();

        let mut events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        assert!(
            matches!(events.first(), Some(sims_audio::SoundEvent::Unpause)),
            "Unpause must stay ahead of all retained sounds even after overflow"
        );
        assert!(
            matches!(events.last(), Some(sims_audio::SoundEvent::Pause)),
            "final Pause must follow all retained sounds"
        );
        let plays: Vec<&str> = events
            .iter()
            .filter_map(|e| match e {
                sims_audio::SoundEvent::Play { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(plays.len(), 4096, "sound retention cap must stay 4096");
        assert_eq!(plays.first().copied(), Some("cap_sfx_20"));
        assert_eq!(plays.last().copied(), Some("cap_sfx_4115"));

        // Combined cap across `pre_pause_audio` + post-boundary `sounds`:
        // 4096 pre-boundary sounds + 100 post-boundary sounds must still stay
        // capped at 4096 total plays while preserving both `Unpause` and `Pause`.
        game.record_coop_audio_pause_transition(false);
        let pre_batch: Vec<_> = (0..4096)
            .map(|i| sims_vm::SoundEvent::Play {
                object: 1,
                name: format!("pre_cap_{i}"),
            })
            .collect();
        game.keep_sounds(pre_batch);
        game.mark_audio_pause_boundary();
        let post_batch: Vec<_> = (0..100)
            .map(|i| sims_vm::SoundEvent::Play {
                object: 1,
                name: format!("post_cap_{i}"),
            })
            .collect();
        game.keep_sounds(post_batch);

        let mut combined_events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                combined_events.extend(batch);
            }
        });
        assert!(matches!(
            combined_events.first(),
            Some(sims_audio::SoundEvent::Unpause)
        ));
        let combined_pause_pos = combined_events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("combined overflow must still emit Pause boundary");
        let combined_plays: Vec<&str> = combined_events
            .iter()
            .filter_map(|e| match e {
                sims_audio::SoundEvent::Play { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            combined_plays.len(),
            4096,
            "combined pre_pause_audio + sounds cap must stay 4096"
        );
        assert_eq!(combined_plays.first().copied(), Some("pre_cap_100"));
        assert_eq!(combined_plays[3995], "pre_cap_4095");
        assert_eq!(combined_plays[3996], "post_cap_0");
        assert_eq!(combined_plays.last().copied(), Some("post_cap_99"));
        let post0_pos = combined_events
            .iter()
            .position(
                |e| matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "post_cap_0"),
            )
            .expect("post_cap_0 must be emitted");
        assert!(combined_pause_pos < post0_pos);

        // Evicting a sound from `[Pause, sound, Unpause, Pause, Unpause]` must
        // drop only the sound and keep all four committed transitions intact.
        game.set_paused(false);
        let _ = game.take_pending_audio_pause();
        game.record_coop_audio_pause_transition(true);
        game.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "evicted_mid_sound".into(),
        }]);
        game.record_coop_audio_pause_transition(false);
        game.record_coop_audio_pause_transition(true);
        game.record_coop_audio_pause_transition(false);
        let fill_batch: Vec<_> = (0..4096)
            .map(|i| sims_vm::SoundEvent::Play {
                object: 1,
                name: format!("fill_sfx_{i}"),
            })
            .collect();
        game.keep_sounds(fill_batch);

        let mut four_edge_events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                four_edge_events.extend(batch);
            }
        });
        let four_pauses: Vec<bool> = four_edge_events
            .iter()
            .filter_map(|e| match e {
                sims_audio::SoundEvent::Pause => Some(true),
                sims_audio::SoundEvent::Unpause => Some(false),
                _ => None,
            })
            .collect();
        assert_eq!(
            four_pauses,
            vec![true, false, true, false],
            "sound overflow eviction must preserve all four committed Pause/Unpause edges"
        );
        assert!(
            !four_edge_events.iter().any(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "evicted_mid_sound")
            }),
            "oldest sound must be evicted when 4096 newer sounds fill the cap"
        );
    }

    // 4. `running -> paused -> running` within a single catch-up pass (both via
    //    lockstep batches and via a snapshot that enters pause followed by a
    //    resuming batch) must preserve BOTH `SoundEvent::Pause` and
    //    `SoundEvent::Unpause` in order even with zero intervening sounds.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh = MemoryMesh::new(232);
        let host_tx = mesh.add_node("mem://r24-c4-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r24-c4-peer");
        let manifest = ManifestDigest([0xCC; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions::default(),
        )
        .expect("host start");
        peer.coop_start_join_with_transport(
            CoopTransport::memory(peer_tx),
            host_addr,
            manifest,
            "Peer",
        )
        .expect("peer join");
        for _ in 0..25 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer");
        }
        assert!(!host.audio_paused() && !peer.audio_paused());
        let mut peer_feed = crate::sound::Feed::default();
        peer_feed.update(&mut peer, |_| {});

        // Host pauses (batch 1) and resumes (batch 2) before peer catches up.
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("host pause");
        let _ = host.coop_pump(true, true).expect("host pause batch");
        host.coop_submit_command(NetCommand::SetPaused { paused: false })
            .expect("host resume");
        let _ = host.coop_pump(true, true).expect("host resume batch");
        let _ = mesh.step_n(12);
        let _ = peer.coop_pump(false, true).expect("peer catch-up");
        assert!(!peer.audio_paused());

        let mut events = Vec::new();
        peer_feed.update(&mut peer, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let pause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("catch-up running -> paused -> running must preserve SoundEvent::Pause");
        let unpause_pos = events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Unpause))
            .expect("catch-up running -> paused -> running must preserve SoundEvent::Unpause");
        assert!(
            pause_pos < unpause_pos,
            "expected Pause before Unpause, got pause={pause_pos}, unpause={unpause_pos}, events={events:?}"
        );

        // Also cover snapshot-enter-pause (`running -> paused`) followed by
        // batch-resume (`paused -> running`) before the next mixer update.
        let mut p1 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p1");
        let mut p2 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p2");
        let mut p3 = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("p3");
        for g in [&mut p1, &mut p2, &mut p3] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let mesh2 = MemoryMesh::new(233);
        let t1 = mesh2.add_node("mem://r24-c4b-p1");
        let addr1 = t1.local_address().clone();
        let t2 = mesh2.add_node("mem://r24-c4b-p2");
        let t3 = mesh2.add_node("mem://r24-c4b-p3");
        let manifest2 = ManifestDigest([0xCD; 32]);
        p1.coop_start_host_with_transport(
            CoopTransport::memory(t1),
            manifest2,
            CoopStartOptions {
                player_name: "P1".into(),
                session_config: SessionConfig {
                    fingerprint_interval: 1,
                    ..SessionConfig::default()
                },
                ..CoopStartOptions::default()
            },
        )
        .expect("p1 host");
        p2.coop_start_join_with_transport(
            CoopTransport::memory(t2),
            addr1.clone(),
            manifest2,
            "P2",
        )
        .expect("p2 join");
        p3.coop_start_join_with_transport(CoopTransport::memory(t3), addr1, manifest2, "P3")
            .expect("p3 join");
        for _ in 0..30 {
            let _ = mesh2.step_n(6);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh2.step_n(6);
            let _ = p2.coop_pump(false, true).expect("p2");
            let _ = p3.coop_pump(false, true).expect("p3");
        }
        assert!(!p3.audio_paused());
        let mut p3_feed = crate::sound::Feed::default();
        p3_feed.update(&mut p3, |_| {});

        // Pause P1+P2 while P3 lags unpaused; P1 leaves and paused P2 promotes.
        p1.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("p1 pause");
        for _ in 0..4 {
            let _ = mesh2.step_n(4);
            let _ = p1.coop_pump(true, true).expect("p1");
            let _ = mesh2.step_n(4);
            let _ = p2.coop_pump(false, true).expect("p2");
        }
        assert!(p2.audio_paused() && !p3.audio_paused());
        p1.leave_coop();
        for _ in 0..12 {
            let _ = mesh2.step_n(4);
            let _ = p2.coop_poll();
            if p2.coop.is_host() {
                break;
            }
        }
        assert!(p2.coop.is_host() && p2.audio_paused());

        // P3 restores paused snapshot (`running -> paused`), then P2 resumes
        // and P3 steps that resuming batch (`paused -> running`) before feed update.
        let mut p3_restored = false;
        for _ in 0..20 {
            let _ = mesh2.step_n(4);
            let _ = p2.coop_poll();
            let _ = mesh2.step_n(4);
            if p3.coop_poll().snapshot_restored {
                p3_restored = true;
                break;
            }
        }
        assert!(p3_restored && p3.audio_paused());
        p2.coop_submit_command(NetCommand::SetPaused { paused: false })
            .expect("p2 resume");
        let _ = p2.coop_pump(true, true).expect("p2 resume tick");
        for _ in 0..8 {
            let _ = mesh2.step_n(4);
            let _ = p3.coop_pump(false, true).expect("p3");
            if !p3.audio_paused() {
                break;
            }
        }
        assert!(!p3.audio_paused());

        let mut snap_events = Vec::new();
        p3_feed.update(&mut p3, |input| {
            if let crate::sound::Input::Events(batch) = input {
                snap_events.extend(batch);
            }
        });
        let snap_pause = snap_events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("snapshot enter-pause + batch resume must preserve SoundEvent::Pause");
        let snap_unpause = snap_events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Unpause))
            .expect("snapshot enter-pause + batch resume must preserve SoundEvent::Unpause");
        assert!(
            snap_pause < snap_unpause,
            "expected Pause before Unpause after snapshot-enter-pause + resume, got pause={snap_pause}, unpause={snap_unpause}, events={snap_events:?}"
        );

        p3.leave_coop();
        p2.leave_coop();
        peer.leave_coop();
        host.leave_coop();
    }

    // 5. Soundless 3-edge `Pause -> Unpause -> Pause` preserves all three
    //    committed edges in order (never dropping the leading `Pause`), while
    //    a 4-edge zero-sound cycle collapses cleanly to `[Pause, Unpause]`.
    {
        let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("game");
        game.resize([800, 600]);
        assert_eq!(game.run(1), 1);
        let mut feed = crate::sound::Feed::default();
        feed.update(&mut game, |_| {});

        game.set_paused(true);
        let _ = game.take_pending_audio_pause();
        game.record_coop_audio_pause_transition(true);
        game.record_coop_audio_pause_transition(false);
        game.record_coop_audio_pause_transition(true);

        let mut events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                events.extend(batch);
            }
        });
        let pause_events: Vec<bool> = events
            .iter()
            .filter_map(|e| match e {
                sims_audio::SoundEvent::Pause => Some(true),
                sims_audio::SoundEvent::Unpause => Some(false),
                _ => None,
            })
            .collect();
        assert_eq!(
            pause_events,
            vec![true, false, true],
            "soundless Pause -> Unpause -> Pause must preserve all three edges"
        );

        // 4-edge zero-sound cycle collapses to [Pause, Unpause].
        game.set_paused(false);
        let _ = game.take_pending_audio_pause();
        game.record_coop_audio_pause_transition(true);
        game.record_coop_audio_pause_transition(false);
        game.record_coop_audio_pause_transition(true);
        game.record_coop_audio_pause_transition(false);
        let mut cycle_events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                cycle_events.extend(batch);
            }
        });
        let cycle_pauses: Vec<bool> = cycle_events
            .iter()
            .filter_map(|e| match e {
                sims_audio::SoundEvent::Pause => Some(true),
                sims_audio::SoundEvent::Unpause => Some(false),
                _ => None,
            })
            .collect();
        assert_eq!(
            cycle_pauses,
            vec![true, false],
            "4-edge zero-sound cycle must compact cleanly to [Pause, Unpause]"
        );
    }

    // 6. Blurring the window when a committed co-op `Pause` is queued ahead of
    //    a later deferred Options boundary must NOT discard the Options
    //    boundary: blur flushes the earlier `Pause` + intervening sound, and
    //    the next `Feed::update` still emits the Options `Pause` boundary.
    {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        host.resize([800, 600]);
        assert_eq!(host.run(1), 1);
        let mesh = MemoryMesh::new(234);
        let host_tx = mesh.add_node("mem://r25-c6-host");
        let manifest = ManifestDigest([0xCE; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions::default(),
        )
        .expect("host start");
        let _ = host.coop_pump(true, true).expect("host init");
        assert!(!host.audio_paused());
        let mut feed = crate::sound::Feed::default();
        feed.update(&mut host, |_| {});

        // Queue a committed co-op `Pause`, an intervening sound, and then enter
        // Options (recording a later deferred `pending_audio_pause` boundary).
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("host pause");
        let _ = host.coop_pump(true, true).expect("host pause batch");
        assert!(host.audio_paused());
        host.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "between_coop_pause_and_options_sfx".into(),
        }]);
        host.set_mode(Mode::Options);
        assert_eq!(host.mode(), Mode::Options);
        host.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "after_options_boundary_sfx".into(),
        }]);

        let mut blur_events = Vec::new();
        feed.set_focused(false, &mut host, |input| {
            if let crate::sound::Input::Events(batch) = input {
                blur_events.extend(batch);
            }
        });
        let blur_pause_pos = blur_events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("blur must flush earlier committed co-op Pause");
        let blur_sfx_pos = blur_events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "between_coop_pause_and_options_sfx")
            })
            .expect("blur must flush intervening sound after earlier co-op Pause");
        assert!(blur_pause_pos < blur_sfx_pos);
        assert!(
            !blur_events.iter().any(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "after_options_boundary_sfx")
            }),
            "blur must NOT flush post-Options sounds ahead of the deferred Options Pause: {blur_events:?}"
        );

        let mut post_blur_events = Vec::new();
        feed.update(&mut host, |input| {
            if let crate::sound::Input::Events(batch) = input {
                post_blur_events.extend(batch);
            }
        });
        let options_pause_pos = post_blur_events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("later Options deferred audio boundary must still fire on next Feed::update after blur");
        let post_options_sfx_pos = post_blur_events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "after_options_boundary_sfx")
            })
            .expect("post-Options sound must be emitted on Feed::update");
        assert!(
            options_pause_pos < post_options_sfx_pos,
            "Options Pause must precede post-Options sound on Feed::update: {post_blur_events:?}"
        );
        host.leave_coop();
    }

    // 7. Single-player Live blur after pausing + queuing a post-pause click
    //    (e.g. toggling the panel) must NOT flush that post-pause click during
    //    blur's `set_paused_for_focus(true)`: the click must wait until the
    //    next `Feed::update` dispatches the deferred `SoundEvent::Pause` first.
    {
        let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("game");
        game.resize([800, 600]);
        assert_eq!(game.run(1), 1);
        let mut feed = crate::sound::Feed::default();
        feed.update(&mut game, |_| {});

        assert!(game.set_paused(true));
        game.keep_sounds(vec![sims_vm::SoundEvent::Play {
            object: 1,
            name: "post_pause_panel_click_sfx".into(),
        }]);

        let mut blur_events = Vec::new();
        feed.set_focused(false, &mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                blur_events.extend(batch);
            }
        });
        assert!(
            !blur_events.iter().any(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "post_pause_panel_click_sfx")
            }),
            "single-player Live blur must NOT flush post-pause click ahead of deferred Pause: {blur_events:?}"
        );

        let mut update_events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                update_events.extend(batch);
            }
        });
        let pause_pos = update_events
            .iter()
            .position(|e| matches!(e, sims_audio::SoundEvent::Pause))
            .expect("Feed::update must dispatch deferred Pause");
        let click_pos = update_events
            .iter()
            .position(|e| {
                matches!(e, sims_audio::SoundEvent::Play { name, .. } if name == "post_pause_panel_click_sfx")
            })
            .expect("Feed::update must dispatch post-pause panel click");
        assert!(
            pause_pos < click_pos,
            "deferred Pause must precede post-pause click on Feed::update: {update_events:?}"
        );
    }

    // 8. Disconnecting from co-op with an answered blocking dialog while a
    //    shell modal (`set_shell_modal(true)`, e.g. Photo Album / Save Manager)
    //    is open must NOT replay the interrupted tick behind the shell modal
    //    (in either Live or Options mode); once the modal closes,
    //    `advance_while` respects the caller's `keep_going(0)` budget before
    //    replaying cleanly.
    for test_mode in [Mode::Live, Mode::Options] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        host.resize([800, 600]);
        assert_eq!(host.run(1), 1);

        let phone = *host
            .lot
            .world()
            .objects
            .iter()
            .find(|(_, o)| o.guid == 0x7F00_0030)
            .expect("open-pack phone")
            .0;
        let saved = host.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        if let Some(obj) = world.objects.get_mut(&phone) {
            obj.set_flags(1, false);
        }
        world.dialogs.records.push(sims_sim::Dialog {
            caller: phone,
            operands: [0, 0, 2, 0, 0, 1, 0, 0],
            status: 0,
        });
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        host.lot
            .restore(sims_vm::boot::save::Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");

        let mesh = MemoryMesh::new(235 + u64::from(test_mode == Mode::Options));
        let host_tx = mesh.add_node("mem://r28-c8-host");
        let manifest = ManifestDigest([0xCF; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions {
                player_name: "Host".into(),
                prime_tick_on_start: false,
                ..CoopStartOptions::default()
            },
        )
        .expect("host start");
        let _ = host.coop_pump(true, true).expect("open dialog");
        assert!(host.asking().is_some(), "blocking dialog must open");
        let dialog_id = host
            .lot
            .coop()
            .and_then(|c| c.active_dialog)
            .expect("coop dialog id");

        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("pause");
        host.coop_submit_command(NetCommand::AnswerBlockingDialog {
            dialog_id,
            answer: sims_net::DialogAnswer {
                status: 2,
                bitmap_id: None,
                text: None,
            },
        })
        .expect("answer");
        let _ = host.coop_pump(true, true).expect("commit pause+answer");
        assert!(host.lot.has_answered_dialog());

        if test_mode != Mode::Live {
            host.set_mode(test_mode);
        }
        host.set_shell_modal(true);
        host.leave_coop();
        assert!(
            host.lot.has_answered_dialog(),
            "disconnect under shell_modal(true) in {test_mode:?} must defer answered-dialog replay"
        );
        // Even with a large due step in Live mode, `advance_while` must not
        // fall through to `run_while` and replay behind the shell modal.
        let (ran_under_modal, capped_under_modal) = host.advance_while(100_000, 100_000, |_| true);
        assert_eq!((ran_under_modal, capped_under_modal), (0, false));
        assert!(host.lot.has_answered_dialog());

        host.set_shell_modal(false);
        // Caller declining the tick budget must keep the replay queued and
        // report `capped = true`.
        let (ran_declined, capped_declined) = host.advance_while(116_000, 16_000, |_| false);
        assert_eq!((ran_declined, capped_declined), (0, true));
        assert!(
            host.lot.has_answered_dialog(),
            "declining keep_going(0) must leave deferred replay queued"
        );

        let (ran_after_modal, capped_after_modal) = host.advance_while(132_000, 16_000, |_| true);
        assert_eq!((ran_after_modal, capped_after_modal), (1, false));
        assert!(
            !host.lot.has_answered_dialog(),
            "closing shell_modal must allow advance_while to replay the answered dialog in {test_mode:?}"
        );
    }

    // 9. A co-op disconnect delivered during `advance_while` must honor
    //    `keep_going(0)` when an answered blocking dialog is queued, and
    //    return `(1, false)` (not `(0, false)`) when replay runs.
    for decline_first in [true, false] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let phone = *host
            .lot
            .world()
            .objects
            .iter()
            .find(|(_, o)| o.guid == 0x7F00_0030)
            .expect("open-pack phone")
            .0;
        let saved = host.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        if let Some(obj) = world.objects.get_mut(&phone) {
            obj.set_flags(1, false);
        }
        world.dialogs.records.push(sims_sim::Dialog {
            caller: phone,
            operands: [0, 0, 2, 0, 0, 1, 0, 0],
            status: 0,
        });
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        host.lot
            .restore(sims_vm::boot::save::Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");

        let mesh = MemoryMesh::new(237 + u64::from(decline_first));
        let host_tx = mesh.add_node("mem://r30-c9-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r30-c9-peer");
        let manifest = ManifestDigest([0xD1; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions::default(),
        )
        .expect("host start");
        peer.coop_start_join_with_transport(
            CoopTransport::memory(peer_tx),
            host_addr,
            manifest,
            "Peer",
        )
        .expect("peer join");
        for _ in 0..25 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host tick");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer tick");
            if host.asking().is_some() && peer.asking().is_some() {
                break;
            }
        }
        assert!(
            host.asking().is_some() && peer.asking().is_some(),
            "blocking dialog must open on both host and peer"
        );
        let dialog_id = host
            .lot
            .coop()
            .and_then(|c| c.active_dialog)
            .expect("coop dialog id");
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("pause");
        host.coop_submit_command(NetCommand::AnswerBlockingDialog {
            dialog_id,
            answer: sims_net::DialogAnswer {
                status: 2,
                bitmap_id: None,
                text: None,
            },
        })
        .expect("answer");
        for _ in 0..8 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host commit");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer commit");
            if peer.lot.has_answered_dialog() {
                break;
            }
        }
        assert!(peer.lot.has_answered_dialog());

        // Host sends terminal `SessionClosed`; deliver it to peer and let
        // peer's `advance_while` detach the lot.
        host.coop.send_session_closed_for_test();
        let _ = mesh.step_n(12);
        if decline_first {
            let (ran, capped) = peer.advance_while(100_000, 16_000, |_| false);
            assert!(!peer.coop_active());
            assert_eq!(
                (ran, capped),
                (0, true),
                "disconnect during advance_while must honor keep_going(0)"
            );
            assert!(
                peer.lot.has_answered_dialog(),
                "declining keep_going(0) on disconnect must keep replay queued"
            );
            let (ran2, capped2) = peer.advance_while(116_000, 16_000, |_| true);
            assert_eq!((ran2, capped2), (1, false));
            assert!(!peer.lot.has_answered_dialog());
        } else {
            let (ran, capped) = peer.advance_while(100_000, 16_000, |_| true);
            assert!(!peer.coop_active());
            assert_eq!(
                (ran, capped),
                (1, false),
                "disconnect replay inside advance_while must report ran=1"
            );
            assert!(!peer.lot.has_answered_dialog());
        }
        host.leave_coop();
    }

    // 10. `Feed::reset_for_lot()` must explicitly re-sync mixer pause state on
    //     the first `Feed::update` of the replacement lot — emitting `Unpause`
    //     when transitioning from a paused lot to a running lot (since
    //     `StopAll` preserves the HIT player's pause bit) and `Pause` when
    //     transitioning to a paused lot (since `StopAll` clears streaming
    //     `paused_by_game`).
    {
        let mut paused_lot = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("g1");
        let mut running_lot =
            Game::open_open_pack(&pack, &[], true, Frames::default()).expect("g2");
        let mut paused_lot2 =
            Game::open_open_pack(&pack, &[], true, Frames::default()).expect("g3");
        for g in [&mut paused_lot, &mut running_lot, &mut paused_lot2] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        paused_lot.set_paused(true);
        paused_lot2.set_paused(true);

        let mut feed = crate::sound::Feed::default();
        feed.update(&mut paused_lot, |_| {});

        // Paused lot -> reset_for_lot -> running replacement lot must emit Unpause.
        feed.reset_for_lot();
        assert!(feed.has_pending_pause(&running_lot));
        let mut running_events = Vec::new();
        feed.update(&mut running_lot, |input| {
            if let crate::sound::Input::Events(batch) = input {
                running_events.extend(batch);
            }
        });
        assert!(
            running_events
                .iter()
                .any(|e| matches!(e, sims_audio::SoundEvent::Unpause)),
            "reset_for_lot into a running lot must emit SoundEvent::Unpause: {running_events:?}"
        );
        assert!(!feed.has_pending_pause(&running_lot));

        // Reset into a paused replacement lot must emit Pause.
        feed.reset_for_lot();
        assert!(feed.has_pending_pause(&paused_lot2));
        let mut paused_events = Vec::new();
        feed.update(&mut paused_lot2, |input| {
            if let crate::sound::Input::Events(batch) = input {
                paused_events.extend(batch);
            }
        });
        assert!(
            paused_events
                .iter()
                .any(|e| matches!(e, sims_audio::SoundEvent::Pause)),
            "reset_for_lot into a paused lot must emit SoundEvent::Pause: {paused_events:?}"
        );
        assert!(!feed.has_pending_pause(&paused_lot2));
    }
}

#[test]
fn the_options_live_pip_box_is_the_lots_input_before_every_step() {
    let (mut game, _, _) = special_effect_lot();
    assert!(game.lot.live_pip());
    game.hud.controls.options.play.live_pip = false;
    assert_eq!(game.run(1), 1);
    assert!(!game.lot.live_pip());
    game.hud.controls.options.play.live_pip = true;
    assert_eq!(game.run(1), 1);
    assert!(game.lot.live_pip());
}

#[test]
fn auto_center_jumps_to_the_target_and_off_plays_the_error_cue() {
    let (mut game, person, _) = special_effect_lot();
    let centre = sims_vm::SpecialEffect {
        centre: true,
        ..special_effect(person)
    };
    let hash = game.lot.world().hash();
    game.take_sounds();
    // Off (0x4d3859..0x4d3885): the camera stays and the error cue plays.
    game.hud.controls.options.play.auto_centering = false;
    game.view.camera.origin[0] += 400;
    let away = game.view.camera.origin;
    game.special_effect(&centre);
    assert_eq!(game.view.camera.origin, away);
    assert!(played(&mut game, crate::hud::ERROR));
    // On: the jump 0x434ced(0) makes, at once.
    game.hud.controls.options.play.auto_centering = true;
    game.special_effect(&centre);
    let jumped = game.view.camera.origin;
    assert_ne!(jumped, away);
    assert!(!played(&mut game, crate::hud::ERROR));
    game.view.camera.origin = away;
    game.centre_on_with_pan(person, false);
    assert_eq!(game.view.camera.origin, jumped);
    // Centring opens no window and leaves the world as it was.
    assert_eq!(game.pip_window(), None);
    assert_eq!(game.lot.world().hash(), hash);
}

#[test]
fn auto_snapshot_takes_the_effects_snapshot_only_when_it_is_on() {
    let (mut game, person, _) = special_effect_lot();
    let snap = |centre| sims_vm::SpecialEffect {
        centre,
        snapshot: true,
        ..special_effect(person)
    };
    game.take_sounds();
    // The centred snapshot (0x4d38be..0x4d3b1b → 0x4b15d6), taken on the
    // next draw, at least 200 by 150 (by 300 at the near zoom).
    for auto_snapshot in [false, true] {
        game.hud.controls.options.play.auto_snapshot = auto_snapshot;
        game.special_effect(&snap(true));
        assert_eq!(played(&mut game, SNAPSHOT_SOUND), auto_snapshot);
        game.render();
        let taken = game.take_auto_snapshots();
        if auto_snapshot {
            assert_eq!(taken.len(), 1);
            let tall = if game.view.camera.zoom == sims_render::Zoom::Near {
                300
            } else {
                150
            };
            assert_eq!([taken[0].image.width, taken[0].image.height], [200, tall]);
            assert_eq!(taken[0].caption, "A made-up caption");
            assert!(taken[0].image.color.iter().any(|&p| p != 0));
        } else {
            assert!(taken.is_empty());
        }
    }
    // Auto-Center off drops it (0x4d3859..0x4d3885).
    game.hud.controls.options.play.auto_centering = false;
    game.special_effect(&snap(true));
    assert!(!played(&mut game, SNAPSHOT_SOUND));
    game.render();
    assert!(game.take_auto_snapshots().is_empty());
    game.hud.controls.options.play.auto_centering = true;

    // The window's snapshot (0x5256b0..0x5256fb): its first picture, with
    // the caption, which the window then drops.
    for auto_snapshot in [false, true] {
        game.hud.controls.options.play.auto_snapshot = auto_snapshot;
        game.special_effect(&snap(false));
        game.render();
        let taken = game.take_auto_snapshots();
        if auto_snapshot {
            assert_eq!(taken.len(), 1);
            assert_eq!([taken[0].image.width, taken[0].image.height], [200, 200]);
            assert_eq!(taken[0].caption, "A made-up caption");
            assert_eq!(game.pip_caption(), None);
        } else {
            assert!(taken.is_empty());
            assert_eq!(game.pip_caption(), Some("A made-up caption"));
        }
        game.render();
        assert!(game.take_auto_snapshots().is_empty());
        game.close_pip(person);
    }
}

#[test]
fn coop_r31_buy_catalog_preserved_on_disconnect_replay_and_failed_startup_blur() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{Command as NetCommand, IrohConfig, ManifestDigest, MemoryMesh, Transport as _};
    use sims_ui::command::Mode;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");

    // 1. Committed Buy mode + catalog category/page must NOT be wiped when
    //    disconnecting during `advance_while` while an answered dialog holds
    //    the VM frozen in Live (both when `keep_going(0)` defers replay and
    //    when replay runs immediately).
    for decline_first in [true, false] {
        let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host");
        let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer");
        for g in [&mut host, &mut peer] {
            g.resize([800, 600]);
            assert_eq!(g.run(1), 1);
        }
        let caller = *host
            .lot
            .world()
            .objects
            .keys()
            .next()
            .expect("lot has objects");
        let saved = host.lot.save().expect("save");
        let body = saved.world().encode();
        let encoded = saved.encode();
        let tail = encoded[8..]
            .strip_prefix(body.as_slice())
            .expect("world first");
        let mut world = saved.world().clone();
        if let Some(obj) = world.objects.get_mut(&caller) {
            obj.set_flags(1, false);
        }
        world.dialogs.records.push(sims_sim::Dialog {
            caller,
            operands: [0, 0, 2, 0, 0, 1, 0, 0],
            status: 0,
        });
        let mut rebuilt = encoded[..8].to_vec();
        rebuilt.extend_from_slice(&world.encode());
        rebuilt.extend_from_slice(tail);
        host.lot
            .restore(sims_vm::boot::save::Saved::decode(&rebuilt).expect("decode"))
            .expect("restore");

        let mesh = MemoryMesh::new(if decline_first { 311 } else { 312 });
        let host_tx = mesh.add_node("mem://r31-c1-host");
        let host_addr = host_tx.local_address().clone();
        let peer_tx = mesh.add_node("mem://r31-c1-peer");
        let manifest = ManifestDigest([0x71; 32]);
        host.coop_start_host_with_transport(
            CoopTransport::memory(host_tx),
            manifest,
            CoopStartOptions::default(),
        )
        .expect("host start");
        peer.coop_start_join_with_transport(
            CoopTransport::memory(peer_tx),
            host_addr,
            manifest,
            "Peer",
        )
        .expect("peer join");

        for _ in 0..25 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host tick");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer tick");
            if host.asking().is_some() && peer.asking().is_some() {
                break;
            }
        }
        assert!(
            host.asking().is_some() && peer.asking().is_some(),
            "blocking dialog must open on both host and peer"
        );
        let dialog_id = host
            .lot
            .coop()
            .and_then(|c| c.active_dialog)
            .expect("coop dialog id");
        host.coop_submit_command(NetCommand::SetPaused { paused: true })
            .expect("pause");
        host.coop_submit_command(NetCommand::AnswerBlockingDialog {
            dialog_id,
            answer: sims_net::DialogAnswer {
                status: 2,
                bitmap_id: None,
                text: None,
            },
        })
        .expect("answer");
        // Commit the pause + dialog answer so `has_answered_dialog()` holds the
        // VM frozen in Live, then confirm `SetMode(Buy)` is ignored while a
        // dialog is pending/answered (keeping the authoritative HUD on Live).
        peer.set_mode(Mode::Buy);
        for _ in 0..20 {
            let _ = mesh.step_n(6);
            let _ = host.coop_pump(true, true).expect("host");
            let _ = mesh.step_n(6);
            let _ = peer.coop_pump(false, true).expect("peer");
            if peer.lot.has_answered_dialog() {
                break;
            }
        }
        assert!(peer.lot.has_answered_dialog());
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Live);
        assert_eq!(
            peer.mode(),
            Mode::Live,
            "Buy mode switch must remain ignored while an answered dialog is frozen"
        );
        // Simulate a peer already in authoritative Buy mode when the answered
        // dialog holds the VM frozen in Live (e.g. restored session state),
        // with an active catalog category/page, and verify disconnect + replay
        // preserves the catalog state via `effective_offline_mode()`.
        peer.coop
            .set_local_player_mode_for_test(sims_net::PlayerMode::Buy);
        assert!(peer.sync_coop_hud_mode());
        assert_eq!(peer.mode(), Mode::Buy);
        peer.hud.buy_state.category = Some(2);
        peer.hud.buy_state.page = 2;

        host.coop.send_session_closed_for_test();
        let _ = mesh.step_n(12);
        if decline_first {
            let (ran, capped) = peer.advance_while(100_000, 16_000, |_| false);
            assert!(!peer.coop_active());
            assert_eq!((ran, capped), (0, true));
            assert_eq!(peer.mode(), Mode::Buy);
            assert_eq!(
                peer.hud.buy_state.category,
                Some(2),
                "disconnect before deferred dialog replay must keep Buy catalog category"
            );
            assert_eq!(peer.hud.buy_state.page, 2);
            let (ran2, capped2) = peer.advance_while(116_000, 16_000, |_| true);
            assert_eq!((ran2, capped2), (1, false));
        } else {
            let (ran, capped) = peer.advance_while(100_000, 16_000, |_| true);
            assert!(!peer.coop_active());
            assert_eq!((ran, capped), (1, false));
        }
        assert!(!peer.lot.has_answered_dialog());
        assert_eq!(peer.mode(), Mode::Buy);
        assert_eq!(peer.lot.mode(), sims_vm::PanelMode::Buy);
        assert_eq!(
            peer.hud.buy_state.category,
            Some(2),
            "disconnect + dialog replay must preserve Buy catalog category"
        );
        assert_eq!(
            peer.hud.buy_state.page, 2,
            "disconnect + dialog replay must preserve Buy catalog page"
        );
        host.leave_coop();
    }

    // 2. Blurring during async co-op startup (`CoopPhase::Starting`) with Sim
    //    In Background off must pause the offline lot if startup fails, and
    //    refocusing afterwards must restore the lot's prior pause state
    //    (both unpaused and manually paused).
    for initially_paused in [false, true] {
        let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("game");
        game.resize([800, 600]);
        assert_eq!(game.run(1), 1);
        if initially_paused {
            game.set_paused(true);
            assert!(game.paused());
        } else {
            assert!(!game.paused());
        }
        let mut feed = crate::sound::Feed::default();
        feed.update(&mut game, |_| {});

        // Point async manifest hashing at a nonexistent path so the background
        // startup task fails asynchronously (`CoopPhase::Starting -> Failed`).
        game.coop
            .start_host_iroh_async(
                std::path::PathBuf::from("/nonexistent-sims-rs-coop-manifest-path"),
                CoopStartOptions {
                    player_name: "FailHost".into(),
                    iroh_config: IrohConfig::Loopback,
                    manifest_override: None,
                    ..CoopStartOptions::default()
                },
            )
            .expect("start async host");
        assert!(game.coop.is_starting());
        assert!(!feed.set_focused(false, &mut game, |_| {}));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while game.coop.is_starting() && std::time::Instant::now() < deadline {
            let _ = game.coop_poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            !game.coop_active(),
            "invalid session_config must fail async startup back to offline"
        );
        assert!(
            game.paused(),
            "failed async startup while unfocused must pause offline lot (initially_paused={initially_paused})"
        );
        // Feed update while unfocused adopts the blur pause and emits Pause.
        let mut blur_events = Vec::new();
        feed.update(&mut game, |input| {
            if let crate::sound::Input::Events(batch) = input {
                blur_events.extend(batch);
            }
        });
        assert!(
            blur_events
                .iter()
                .any(|e| matches!(e, sims_audio::SoundEvent::Pause)),
            "failed startup fallback pause must dispatch SoundEvent::Pause: {blur_events:?}"
        );
        // Refocus restores the lot's prior pause state.
        let _ = feed.set_focused(true, &mut game, |_| {});
        assert_eq!(
            game.paused(),
            initially_paused,
            "refocus after failed async startup must restore prior pause state"
        );
    }
}

#[test]
fn the_picture_in_picture_window_goes_by_what_is_on_the_screen() {
    let (mut game, person, before) = special_effect_lot();
    let other = game
        .lot
        .world()
        .objects
        .iter()
        .find(|&(&id, o)| {
            id != person
                && o.person.is_none()
                && (1..63).contains(&(o.position[0] >> 4))
                && (1..63).contains(&(o.position[1] >> 4))
        })
        .map(|(&id, _)| id)
        .expect("another object");

    // A caption too long for the smallest window is clipped to it: the
    // lot outside is untouched, and comes back whole when it closes.
    let long = "made up words ".repeat(40);
    game.special_effect(&sims_vm::SpecialEffect {
        size: 0,
        caption: Some(long),
        ..special_effect(person)
    });
    game.render();
    let (window, _) = game.pip_window().expect("shown");
    assert_eq!(window, sims_ui::frame::Rect::new(695, 395, 100, 100));
    let changed = (0..before.len())
        .filter(|&i| game.canvas.color[i] != before[i])
        .map(|i| [(i % 800) as i32, (i / 800) as i32])
        .find(|&[x, y]| !window.contains(x, y));
    assert_eq!(changed, None);
    // The lot under it is not under the pointer.
    assert_eq!(game.under([745, 445]), None);
    game.close_pip(person);
    game.render();
    assert_eq!(game.canvas.color, before);

    // The timer wakes the loop and asks for the frame that takes it down;
    // a show after it ran out is taken though no frame was drawn since.
    game.special_effect(&sims_vm::SpecialEffect {
        duration_ms: 1000,
        ..special_effect(person)
    });
    game.render();
    assert_eq!(game.pip_remaining_us(), Some(1_000_000));
    assert!(!game.pip_due());
    game.clock_us += 1_000_000;
    assert_eq!(game.pip_remaining_us(), Some(0));
    assert!(game.pip_due());
    game.special_effect(&special_effect(other));
    assert_eq!(game.pip_window().map(|(_, t)| t), Some(other));
    game.render();
    assert!(!game.pip_due());
    assert_eq!(game.pip_remaining_us(), None);

    // A press on a window replaced since the frame was drawn is
    // swallowed: it neither closes nor centres on the replacement.
    game.special_effect(&special_effect(person));
    assert_eq!(game.pip_window().map(|(_, t)| t), Some(person));
    let origin = game.view.camera.origin;
    game.press([700, 400]);
    assert_eq!(game.pip_window().map(|(_, t)| t), Some(person));
    assert_eq!(game.view.camera.origin, origin);
    assert!(!game.camera_panning());
    game.close_pip(person);
    game.render();

    // A negative duration sets the timer as unsigned milliseconds
    // (0x5daf06): all but never.
    game.special_effect(&sims_vm::SpecialEffect {
        duration_ms: -2000,
        ..special_effect(person)
    });
    game.render();
    assert_eq!(
        game.pip_remaining_us(),
        Some(u64::from((-2000i32) as u32) * 1000)
    );
    game.close_pip(person);

    // Closed and shown again on the same target before a frame is drawn,
    // the new window is not the one pressed: the press is swallowed.
    game.special_effect(&special_effect(person));
    game.render();
    game.close_pip(person);
    game.special_effect(&special_effect(person));
    game.press([700, 400]);
    assert!(game.pip_window().is_some());
    assert!(!game.camera_panning());
    game.close_pip(person);
    game.render();

    // A window whose first picture is a snapshot hands it over when the
    // album asks, drawn or not.
    game.hud.controls.options.play.auto_snapshot = true;
    game.special_effect(&sims_vm::SpecialEffect {
        snapshot: true,
        ..special_effect(person)
    });
    let taken = game.take_auto_snapshots();
    assert_eq!(taken.len(), 1);
    assert_eq!([taken[0].image.width, taken[0].image.height], [200, 200]);
    game.render();
    assert!(game.take_auto_snapshots().is_empty());
    game.close_pip(person);
    game.render();

    // Only for a target not seen whole: the person, whole in the view, is
    // refused.
    assert!(game.drawn_bounds(person).is_some());
    game.special_effect(&sims_vm::SpecialEffect {
        only_unseen: true,
        ..special_effect(person)
    });
    assert_eq!(game.pip_window(), None);

    // A centred snapshot not yet drawn is taken when the album asks, so a
    // lot replaced before the next frame keeps it.
    game.special_effect(&sims_vm::SpecialEffect {
        centre: true,
        snapshot: true,
        ..special_effect(person)
    });
    assert_eq!(game.take_auto_snapshots().len(), 1);
    assert!(game.take_auto_snapshots().is_empty());
}

#[test]
fn coop_ignored_set_mode_resyncs_hud_back_to_authoritative_live() {
    use sims_net::Transport;
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    // Starting co-op from single-player Build mode (even with
    // `prime_tick_on_start: false`) must sync the HUD to the authoritative
    // session mode (`Live`).
    game.set_mode(Mode::Build);
    assert_eq!(game.mode(), Mode::Build);
    let mesh = sims_net::MemoryMesh::new(4242);
    let host_tx = mesh.add_node("mem://hud-mode-resync-host");
    game.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(host_tx),
        sims_net::ManifestDigest([0x11; 32]),
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: false,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start co-op host");
    let local_id = game.coop.local_player_id().expect("local player id");
    assert_eq!(
        game.mode(),
        Mode::Live,
        "starting co-op must align HUD with authoritative Live mode"
    );

    // Co-op Live/Buy/Build switches are strictly authoritative: pressing F3
    // submits `NetCommand::SetMode(Build)` while keeping the HUD on `Live`
    // until a lockstep batch commits the mode change. An ignored result
    // therefore leaves HUD and session aligned in `Live`.
    game.hotkey_mode(Mode::Build);
    assert_eq!(
        game.mode(),
        Mode::Live,
        "HUD must wait for authoritative batch before leaving Live"
    );
    let report = sims_vm::coop::CoopBatchReport {
        tick: sims_net::Tick(1),
        stepped: false,
        update: None,
        command_results: vec![(
            sims_net::StampedCommand {
                tick: sims_net::Tick(1),
                sequence: 0,
                issuer: local_id,
                command: sims_net::Command::SetMode {
                    mode: sims_net::PlayerMode::Build,
                },
            },
            sims_vm::coop::CoopCommandStatus::IgnoredWhileDialogPending,
        )],
        opened_dialog: None,
        opened_special_panel: None,
        script_selection_changes: Vec::new(),
        command_sounds: Vec::new(),
        command_ui_effects: Vec::new(),
        command_masks_rebuilt: 0,
        command_non_modal_shown: Vec::new(),
        world_hash: game.lot.coop_world_hash(),
        state_fingerprint: game
            .lot
            .coop_state_fingerprint(game.coop.session().unwrap()),
    };
    let audio_paused_before = game.audio_paused();
    game.apply_coop_batch_side_effects(&report, audio_paused_before);
    assert_eq!(
        game.mode(),
        Mode::Live,
        "ignored SetMode(Build) must keep HUD aligned with authoritative Live mode"
    );

    fn patch_coop_world(game: &mut Game, f: impl FnOnce(&mut sims_sim::World)) {
        let session = game.coop.session().expect("active co-op session").clone();
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        f(&mut world);
        let bytes = saved.with_world(world).encode();
        game.lot
            .restore_coop_snapshot(&bytes, session)
            .expect("restore co-op world");
    }

    // If an emergency briefly appears while a queued `SetMode(Build)` is in
    // flight and then clears before the host batches it, the HUD stays in Live
    // during the fire and transitions to Build once the batch commits.
    patch_coop_world(&mut game, |w| w.fires.push(77));
    let empty_fire_report = sims_vm::coop::CoopBatchReport {
        tick: sims_net::Tick(2),
        stepped: true,
        update: None,
        command_results: Vec::new(),
        opened_dialog: None,
        opened_special_panel: None,
        script_selection_changes: Vec::new(),
        command_sounds: Vec::new(),
        command_ui_effects: Vec::new(),
        command_masks_rebuilt: 0,
        command_non_modal_shown: Vec::new(),
        world_hash: game.lot.coop_world_hash(),
        state_fingerprint: game
            .lot
            .coop_state_fingerprint(game.coop.session().unwrap()),
    };
    let audio_paused_before = game.audio_paused();
    game.apply_coop_batch_side_effects(&empty_fire_report, audio_paused_before);
    assert_eq!(game.mode(), Mode::Live);

    patch_coop_world(&mut game, |w| w.fires.clear());
    game.coop_pump(true, true)
        .expect("pump accepted Build batch");
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Build
    );
    assert_eq!(
        game.mode(),
        Mode::Build,
        "accepted SetMode(Build) must switch HUD to Build"
    );
    game.hotkey_mode(Mode::Live);
    assert_eq!(game.mode(), Mode::Build);
    game.coop_pump(true, true)
        .expect("pump return to Live batch");
    assert_eq!(game.mode(), Mode::Live);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Live
    );
    assert!(!game.coop.session().unwrap().is_paused());

    // Local-only Options strip in co-op: opening Options from a collapsed Live
    // panel saves `live_panel_expanded = false`; exiting Options via Live
    // restores the collapsed Live panel immediately, and exiting Options via
    // Buy closes Options back to authoritative Live until the Buy batch lands.
    game.toggle_panel();
    assert!(!game.hud.controls.expanded);
    game.hotkey_mode(Mode::Options);
    assert_eq!(game.mode(), Mode::Options);
    assert!(game.hud.controls.expanded);
    game.hotkey_mode(Mode::Live);
    assert_eq!(game.mode(), Mode::Live);
    assert!(
        !game.hud.controls.expanded,
        "leaving Options back to authoritative Live must restore collapsed Live panel"
    );
    // Refused Build while Live panel is collapsed never expands or clobbers
    // `live_panel_expanded`.
    game.hotkey_mode(Mode::Build);
    assert_eq!(game.mode(), Mode::Live);
    assert!(!game.hud.controls.expanded);
    patch_coop_world(&mut game, |w| w.fires.push(77));
    game.coop_pump(true, true)
        .expect("pump fire-refused Build batch");
    assert_eq!(game.mode(), Mode::Live);
    assert!(
        !game.hud.controls.expanded,
        "refused Build must keep Live panel collapsed"
    );
    patch_coop_world(&mut game, |w| w.fires.clear());
    // Entering Options from collapsed Live, then clicking Buy closes Options
    // immediately back to Live and commits Buy on the next batch.
    game.hotkey_mode(Mode::Options);
    assert_eq!(game.mode(), Mode::Options);
    game.set_mode(Mode::Buy);
    assert_eq!(
        game.mode(),
        Mode::Live,
        "leaving Options via Buy closes Options to authoritative Live until batch commits"
    );
    game.coop_pump(true, true).expect("pump Buy from Options");
    assert_eq!(game.mode(), Mode::Buy);
    assert!(game.hud.controls.expanded);
    // Entering Options from Buy, then clicking Buy returns to Buy immediately.
    game.hotkey_mode(Mode::Options);
    assert_eq!(game.mode(), Mode::Options);
    game.set_mode(Mode::Buy);
    assert_eq!(
        game.mode(),
        Mode::Buy,
        "leaving Options back to authoritative Buy restores Buy immediately"
    );
    // Returning to Live restores the saved collapsed Live panel state.
    game.hotkey_mode(Mode::Live);
    game.coop_pump(true, true)
        .expect("pump Live restoring collapsed panel");
    assert_eq!(game.mode(), Mode::Live);
    assert!(!game.hud.controls.expanded);

    // Round 16/17 repro: same-mode keyboard (`hotkey_mode`) and mouse click
    // (`press`/`release`) inputs ALWAYS submit `NetCommand::SetMode` for the
    // displayed mode in co-op alongside their local panel/sort action, so
    // rapid reversals before the next batch never lose the second input AND
    // dropped requests never suppress normal panel toggling.
    game.toggle_panel();
    assert!(game.hud.controls.expanded);
    let mode_btn_pt = |g: &mut Game, target_id: i32| -> [i32; 2] {
        g.render();
        let rect = g
            .hud_items()
            .iter()
            .find_map(|item| match item.kind {
                sims_ui::hud::Kind::Button { id, .. } if id == target_id => Some(item.rect),
                _ => None,
            })
            .expect("mode button laid out");
        [rect.x + rect.width / 2, rect.y + rect.height / 2]
    };

    // 1. Live -> F3 -> F1 (keyboard reversal before batch).
    game.hotkey_mode(Mode::Build);
    game.hotkey_mode(Mode::Live);
    game.coop_pump(true, true)
        .expect("pump keyboard Live->F3->F1 batch");
    assert_eq!(game.mode(), Mode::Live);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Live,
        "keyboard F3 -> F1 before batch must keep session in Live"
    );

    // 2. Live -> F3 -> click Live button (mouse reversal before batch).
    let live_pt = mode_btn_pt(&mut game, sims_ui::hud::id::LIVE);
    game.hotkey_mode(Mode::Build);
    let _ = game.press(live_pt);
    let _ = game.release(live_pt);
    game.coop_pump(true, true)
        .expect("pump mouse Live->F3->click Live batch");
    assert_eq!(game.mode(), Mode::Live);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Live,
        "mouse F3 -> click Live before batch must keep session in Live"
    );
    // Normal click on Live still toggles panel immediately.
    let exp_before = game.hud.controls.expanded;
    let _ = game.press(live_pt);
    let _ = game.release(live_pt);
    assert_ne!(game.hud.controls.expanded, exp_before);
    if !game.hud.controls.expanded {
        game.toggle_panel();
    }

    // 3. Buy -> F1 -> F2 (keyboard) and Buy -> F1 -> click Buy (mouse).
    game.hotkey_mode(Mode::Buy);
    game.coop_pump(true, true).expect("enter Buy");
    assert_eq!(game.mode(), Mode::Buy);
    game.hotkey_mode(Mode::Live);
    game.hotkey_mode(Mode::Buy);
    game.coop_pump(true, true)
        .expect("pump keyboard Buy->F1->F2 batch");
    assert_eq!(game.mode(), Mode::Buy);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Buy
    );
    let buy_pt = mode_btn_pt(&mut game, sims_ui::hud::id::BUY);
    game.hotkey_mode(Mode::Live);
    let _ = game.press(buy_pt);
    let _ = game.release(buy_pt);
    game.coop_pump(true, true)
        .expect("pump mouse Buy->F1->click Buy batch");
    assert_eq!(game.mode(), Mode::Buy);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Buy
    );

    // 4. Build -> F1 -> F3 (keyboard) and Build -> F1 -> click Build (mouse).
    game.hotkey_mode(Mode::Build);
    game.coop_pump(true, true).expect("enter Build");
    assert_eq!(game.mode(), Mode::Build);
    game.hotkey_mode(Mode::Live);
    game.hotkey_mode(Mode::Build);
    game.coop_pump(true, true)
        .expect("pump keyboard Build->F1->F3 batch");
    assert_eq!(game.mode(), Mode::Build);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Build
    );
    let build_pt = mode_btn_pt(&mut game, sims_ui::hud::id::BUILD);
    game.hotkey_mode(Mode::Live);
    let _ = game.press(build_pt);
    let _ = game.release(build_pt);
    game.coop_pump(true, true)
        .expect("pump mouse Build->F1->click Build batch");
    assert_eq!(game.mode(), Mode::Build);
    assert_eq!(
        game.coop.session().unwrap().players[&local_id].mode,
        sims_net::PlayerMode::Build
    );
    game.leave_coop();

    // Real host + peer session over MemoryMesh: verify dropped #65 F1 under
    // full host ingress, snapshot restore, repeating F2 once in Buy, and
    // split-batch pre-restore vs post-restore Buy requests never desync HUD
    // from authoritative session mode.
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open peer");
    let mesh2 = sims_net::MemoryMesh::new(4243);
    let h_tx = mesh2.add_node("mem://mode-race-host");
    let h_addr = h_tx.local_address().clone();
    let p_tx = mesh2.add_node("mem://mode-race-peer");
    let manifest = sims_net::ManifestDigest([0x22; 32]);
    host.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(h_tx),
        manifest,
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: true,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start host");
    peer.coop_start_join_with_transport(
        crate::coop::CoopTransport::memory(p_tx),
        h_addr,
        manifest,
        "Peer",
    )
    .expect("start peer");
    for _ in 0..40 {
        let _ = mesh2.step_n(4);
        let need_host_tick = peer.coop.session().is_none_or(|s| s.players.len() < 2);
        host.coop_pump(need_host_tick, true)
            .expect("host handshake");
        let _ = mesh2.step_n(4);
        peer.coop_pump(false, true).expect("peer handshake");
        if peer.coop.session().is_some_and(|s| s.players.len() == 2)
            && host.coop.session().is_some_and(|s| s.players.len() == 2)
        {
            break;
        }
    }
    let peer_id = peer.coop.local_player_id().expect("peer id");
    assert_eq!(peer.coop.session().unwrap().players.len(), 2);

    // Flood host ingress with 64 alternating Buy/Build commands ending in
    // Build, followed by #65 Live (silently dropped by host ingress cap).
    for i in 0..64 {
        let mode = if i % 2 == 0 {
            sims_net::PlayerMode::Buy
        } else {
            sims_net::PlayerMode::Build
        };
        peer.coop_submit_command(sims_net::Command::SetMode { mode })
            .expect("submit flood SetMode");
    }
    peer.coop_submit_command(sims_net::Command::SetMode {
        mode: sims_net::PlayerMode::Live,
    })
    .expect("submit #65 Live");
    for _ in 0..20 {
        let _ = mesh2.step_n(4);
        host.coop_pump(false, true).expect("host recv flood");
    }
    for _ in 0..8 {
        let _ = mesh2.step_n(4);
        host.coop_pump(true, true).expect("host drain flood");
        let _ = mesh2.step_n(4);
        peer.coop_pump(false, true).expect("peer drain flood");
    }
    assert_eq!(
        peer.coop.session().unwrap().players[&peer_id].mode,
        sims_net::PlayerMode::Build
    );
    assert_eq!(
        peer.mode(),
        Mode::Build,
        "dropped #65 Live must never strand HUD in Live while authoritative is Build"
    );
    // Snapshot restore keeps HUD aligned with authoritative Build, and clicking
    // Live submits SetMode(Live) cleanly.
    let audio_paused_before = peer.audio_paused();
    peer.sync_after_coop_snapshot_restore(audio_paused_before);
    assert_eq!(peer.mode(), Mode::Build);
    peer.set_mode(Mode::Live);
    for _ in 0..6 {
        let _ = mesh2.step_n(4);
        host.coop_pump(true, true).expect("host apply Live");
        let _ = mesh2.step_n(4);
        peer.coop_pump(false, true).expect("peer apply Live");
    }
    assert_eq!(peer.mode(), Mode::Live);
    assert_eq!(
        peer.coop.session().unwrap().players[&peer_id].mode,
        sims_net::PlayerMode::Live
    );
    assert!(!peer.coop.session().unwrap().is_paused());

    // Enter Buy authoritatively; repeating F2 toggles sort and preserves
    // armed Buy selection without resetting tools.
    peer.hotkey_mode(Mode::Buy);
    assert_eq!(peer.mode(), Mode::Live);
    for _ in 0..6 {
        let _ = mesh2.step_n(4);
        host.coop_pump(true, true).expect("host apply Buy");
        let _ = mesh2.step_n(4);
        peer.coop_pump(false, true).expect("peer apply Buy");
    }
    assert_eq!(peer.mode(), Mode::Buy);
    let sort_before = peer.hud.buy_state.sort;
    peer.buy_selected = Some(0);
    peer.set_mode(Mode::Buy);
    assert_eq!(peer.buy_selected, Some(0));
    peer.hotkey_mode(Mode::Buy);
    assert_ne!(peer.hud.buy_state.sort, sort_before);
    assert_eq!(peer.mode(), Mode::Buy);

    peer.leave_coop();
    host.leave_coop();

    // Split-batch pre-restore vs post-restore identical `Buy` requests with
    // `max_commands_per_peer_per_tick = 1`: HUD mirrors authoritative mode at
    // every batch and finishes in Buy when the post-restore Buy commits.
    let mut host_q = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host_q");
    let mut peer_q = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer_q");
    let mesh3 = sims_net::MemoryMesh::new(4244);
    let host3_tx = mesh3.add_node("mem://hud-mode-quota-host");
    let host3_addr = host3_tx.local_address().clone();
    let peer3_tx = mesh3.add_node("mem://hud-mode-quota-peer");
    let manifest3 = sims_net::ManifestDigest([0x33; 32]);
    host_q
        .coop_start_host_with_transport(
            crate::coop::CoopTransport::memory(host3_tx),
            manifest3,
            crate::coop::CoopStartOptions {
                player_name: "Host".into(),
                session_config: sims_net::SessionConfig {
                    tick_delay: 2,
                    max_commands_per_peer_per_tick: 1,
                    fingerprint_interval: 1,
                    ..sims_net::SessionConfig::default()
                },
                ..crate::coop::CoopStartOptions::default()
            },
        )
        .expect("host_q start");
    peer_q
        .coop_start_join_with_transport(
            crate::coop::CoopTransport::memory(peer3_tx),
            host3_addr.clone(),
            manifest3,
            "Peer",
        )
        .expect("peer_q join");
    for _ in 0..40 {
        let _ = mesh3.step_n(4);
        let need = host_q.coop.is_active() && peer_q.coop.local_player_id().is_none();
        host_q.coop_pump(need, true).expect("host_q handshake");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q handshake");
        if host_q.coop.is_active()
            && peer_q.coop.local_player_id().is_some()
            && peer_q.coop.session().is_some()
        {
            break;
        }
    }
    let peer_q_id = peer_q.coop.local_player_id().expect("peer_q id");
    // Queue 4 camera commands ahead of F2 (`SetMode(Buy)`): HUD stays in Live
    // while camera batches drain, then switches to Buy on batch 5.
    for rot in 0..4u8 {
        peer_q
            .coop
            .submit_command(sims_net::Command::SetCameraRotation {
                rotation: sims_net::CameraRotation::new(rot % 4),
            })
            .expect("submit camera command");
    }
    peer_q.hotkey_mode(Mode::Buy);
    assert_eq!(peer_q.mode(), Mode::Live);
    for _ in 0..10 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(false, true).expect("host_q recv 5 cmds");
    }
    for _ in 0..4 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q drain cam");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q apply cam");
        assert_eq!(peer_q.mode(), Mode::Live);
    }
    for _ in 0..3 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q deliver F2");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q apply F2");
    }
    assert_eq!(
        peer_q.coop.session().unwrap().players[&peer_q_id].mode,
        sims_net::PlayerMode::Buy
    );
    assert_eq!(peer_q.mode(), Mode::Buy);

    // Return to Live, then send pre-restore `[Buy, Live]`, restore snapshot,
    // and submit post-restore `Buy`. Each batch strictly mirrors authoritative
    // mode (`Buy`, `Live`, `Buy`) with zero confusion between identical Buy
    // commands.
    peer_q.hotkey_mode(Mode::Live);
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q back Live");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q back Live");
    }
    assert_eq!(peer_q.mode(), Mode::Live);
    peer_q
        .coop_submit_command(sims_net::Command::SetMode {
            mode: sims_net::PlayerMode::Buy,
        })
        .expect("pre-restore Buy");
    peer_q
        .coop_submit_command(sims_net::Command::SetMode {
            mode: sims_net::PlayerMode::Live,
        })
        .expect("pre-restore Live");
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q
            .coop_pump(false, true)
            .expect("host_q recv pre-restore Buy+Live");
    }
    let audio_paused_before = peer_q.audio_paused();
    peer_q.sync_after_coop_snapshot_restore(audio_paused_before);
    assert_eq!(peer_q.mode(), Mode::Live);
    peer_q.hotkey_mode(Mode::Buy);
    assert_eq!(peer_q.mode(), Mode::Live);
    // Batch 1: pre-restore Buy -> HUD matches authoritative Buy.
    host_q
        .coop_pump(true, true)
        .expect("host_q stamp pre-restore Buy");
    let _ = mesh3.step_n(4);
    peer_q
        .coop_pump(false, true)
        .expect("peer_q apply pre-restore Buy");
    assert_eq!(
        peer_q.coop.session().unwrap().players[&peer_q_id].mode,
        sims_net::PlayerMode::Buy
    );
    assert_eq!(peer_q.mode(), Mode::Buy);
    // Batch 2: pre-restore Live -> HUD matches authoritative Live.
    host_q
        .coop_pump(true, true)
        .expect("host_q stamp pre-restore Live");
    let _ = mesh3.step_n(4);
    peer_q
        .coop_pump(false, true)
        .expect("peer_q apply pre-restore Live");
    assert_eq!(
        peer_q.coop.session().unwrap().players[&peer_q_id].mode,
        sims_net::PlayerMode::Live
    );
    assert_eq!(peer_q.mode(), Mode::Live);
    // Batch 3+: post-restore Buy -> HUD matches authoritative Buy.
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q
            .coop_pump(true, true)
            .expect("host_q stamp post-restore Buy");
        let _ = mesh3.step_n(4);
        peer_q
            .coop_pump(false, true)
            .expect("peer_q apply post-restore Buy");
    }
    assert_eq!(
        peer_q.coop.session().unwrap().players[&peer_q_id].mode,
        sims_net::PlayerMode::Buy
    );
    assert_eq!(peer_q.mode(), Mode::Buy);

    // Round 17 repro 1 (batch cap = 1): from Live, queue F3 -> F1 -> F3, apply
    // the first two batches (Build, Live), then press F1 before the third
    // batch; draining the remaining batches must end in Live.
    peer_q.hotkey_mode(Mode::Live);
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q live r17a");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q live r17a");
    }
    assert_eq!(peer_q.mode(), Mode::Live);
    peer_q.hotkey_mode(Mode::Build);
    peer_q.hotkey_mode(Mode::Live);
    peer_q.hotkey_mode(Mode::Build);
    for _ in 0..8 {
        let _ = mesh3.step_n(4);
        host_q
            .coop_pump(false, true)
            .expect("host_q recv F3->F1->F3");
    }
    for _ in 0..2 {
        host_q.coop_pump(true, true).expect("host_q stamp 1 of 2");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q apply 1 of 2");
    }
    assert_eq!(peer_q.mode(), Mode::Live);
    peer_q.hotkey_mode(Mode::Live);
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q drain r17a");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q drain r17a");
    }
    assert_eq!(
        peer_q.coop.session().unwrap().players[&peer_q_id].mode,
        sims_net::PlayerMode::Live,
        "F1 before 3rd batch of F3->F1->F3 must still submit SetMode(Live)"
    );
    assert_eq!(peer_q.mode(), Mode::Live);

    // Round 17 repro 2: filler camera command + F3 queued, snapshot restore
    // happens before F3 lands, then peer clicks Live button -> draining must
    // end in Live.
    peer_q
        .coop
        .submit_command(sims_net::Command::SetCameraRotation {
            rotation: sims_net::CameraRotation::new(1),
        })
        .expect("submit filler camera");
    peer_q.hotkey_mode(Mode::Build);
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q
            .coop_pump(false, true)
            .expect("host_q recv filler+F3");
    }
    host_q.coop_pump(true, true).expect("host_q stamp filler");
    let _ = mesh3.step_n(4);
    peer_q.coop_pump(false, true).expect("peer_q apply filler");
    let audio_paused_before = peer_q.audio_paused();
    peer_q.sync_after_coop_snapshot_restore(audio_paused_before);
    let peer_live_pt = mode_btn_pt(&mut peer_q, sims_ui::hud::id::LIVE);
    let _ = peer_q.press(peer_live_pt);
    let _ = peer_q.release(peer_live_pt);
    for _ in 0..6 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q drain r17b");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q drain r17b");
    }
    assert_eq!(
        peer_q.coop.session().unwrap().players[&peer_q_id].mode,
        sims_net::PlayerMode::Live,
        "clicking Live after snapshot restore with queued Build must still submit SetMode(Live)"
    );
    assert_eq!(peer_q.mode(), Mode::Live);

    // Round 17 repro 3: fill peer's host ingress cap (32 non-mode commands)
    // followed by a dropped F3, drain -> next F1 / Live click immediately
    // toggles the Live panel without being suppressed.
    for step in 0..32u8 {
        peer_q
            .coop
            .submit_command(sims_net::Command::SetCameraRotation {
                rotation: sims_net::CameraRotation::new(step % 4),
            })
            .expect("fill ingress");
    }
    peer_q.hotkey_mode(Mode::Build); // #33 — dropped by host ingress cap
    for _ in 0..12 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(false, true).expect("host_q recv 33");
    }
    for _ in 0..36 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q drain 32");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q drain 32");
    }
    assert_eq!(peer_q.mode(), Mode::Live);
    let exp_after_drop = peer_q.hud.controls.expanded;
    peer_q.hotkey_mode(Mode::Live);
    assert_ne!(
        peer_q.hud.controls.expanded, exp_after_drop,
        "dropped F3 must never suppress the next normal Live-panel toggle"
    );

    // Round 18 repro 1 (host with `max_commands_per_peer_per_tick = 1`):
    // tapping F1 (or clicking Live) 31 times in Live before advancing a batch
    // must NOT fill the 32-command queue, so a subsequent F3 -> F1 (or
    // F3 -> click Live) reversal still submits SetMode(Live) and stays in Live
    // across all 36 drained batches.
    let host_q_id = host_q.coop.local_player_id().expect("host_q id");
    assert_eq!(host_q.mode(), Mode::Live);
    for _ in 0..31 {
        host_q.hotkey_mode(Mode::Live);
    }
    host_q.hotkey_mode(Mode::Build);
    host_q.hotkey_mode(Mode::Live);
    for _ in 0..36 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q drain r18a");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q drain r18a");
    }
    assert_eq!(
        host_q.coop.session().unwrap().players[&host_q_id].mode,
        sims_net::PlayerMode::Live,
        "31 F1 taps in Live must not fill queue and drop F3 -> F1 reversal"
    );
    assert_eq!(host_q.mode(), Mode::Live);

    // Same repro via mouse click on Live button, draining all 36 batches.
    let host_live_pt = mode_btn_pt(&mut host_q, sims_ui::hud::id::LIVE);
    for _ in 0..31 {
        let _ = host_q.press(host_live_pt);
        let _ = host_q.release(host_live_pt);
    }
    host_q.hotkey_mode(Mode::Build);
    let _ = host_q.press(host_live_pt);
    let _ = host_q.release(host_live_pt);
    for _ in 0..36 {
        let _ = mesh3.step_n(4);
        host_q
            .coop_pump(true, true)
            .expect("host_q drain r18a-mouse");
        let _ = mesh3.step_n(4);
        peer_q
            .coop_pump(false, true)
            .expect("peer_q drain r18a-mouse");
    }
    assert_eq!(
        host_q.coop.session().unwrap().players[&host_q_id].mode,
        sims_net::PlayerMode::Live,
        "31 Live clicks must not fill queue and drop F3 -> click Live reversal"
    );
    assert_eq!(host_q.mode(), Mode::Live);

    // Round 18 repro 2: even when the host command queue is completely full
    // (32 queued commands), opening Options (F5) and pressing F1 or F2 must
    // close Options locally back to authoritative Live — including when
    // `submit_command` returns a queue-full error.
    for _ in 0..32 {
        host_q.hotkey_mode(Mode::Live);
    }
    let mut cam_accepted = 0u32;
    for step in 0..32u8 {
        if host_q
            .coop
            .submit_command(sims_net::Command::SetCameraRotation {
                rotation: sims_net::CameraRotation::new(step % 4),
            })
            .is_ok()
        {
            cam_accepted += 1;
        }
    }
    assert!(
        cam_accepted >= 31,
        "32 same-tick F1 taps must use at most 1 queue slot, leaving >= 31 slots (got {cam_accepted})"
    );
    // Confirmed Live exit skips redundant submission and closes Options cleanly.
    host_q.hotkey_mode(Mode::Options);
    assert_eq!(host_q.mode(), Mode::Options);
    host_q.hotkey_mode(Mode::Live);
    assert_eq!(
        host_q.mode(),
        Mode::Live,
        "full command queue must never block exiting local Options back to authoritative Live"
    );
    // Non-cached Buy exit hits the real queue-full submit error path AND still
    // closes Options locally back to authoritative Live.
    host_q.note = None;
    host_q.hotkey_mode(Mode::Options);
    assert_eq!(host_q.mode(), Mode::Options);
    host_q.hotkey_mode(Mode::Buy);
    assert_eq!(
        host_q.mode(),
        Mode::Live,
        "queue-full submit error when leaving Options must still close Options back to Live"
    );
    assert!(
        host_q
            .note
            .as_deref()
            .is_some_and(|n| n.contains("The mode was not changed")),
        "queue-full submit error should surface in note"
    );
    for _ in 0..36 {
        let _ = mesh3.step_n(4);
        host_q.coop_pump(true, true).expect("host_q drain 32 cam");
        let _ = mesh3.step_n(4);
        peer_q.coop_pump(false, true).expect("peer_q drain 32 cam");
    }

    // Round 19 repro 1 (dropped peer reversal retry on next batch):
    // With per-tick cap = 1 and peer in Live, send 31 camera commands, then F3
    // (queued as #32) and F1 (dropped as #33). Advance 1 batch to free a slot,
    // then retry F1 (and separately F5 -> F1 Options exit) while HUD still
    // shows Live; draining all 36 batches must end in Live (unpaused).
    for use_options_exit in [false, true] {
        assert_eq!(peer_q.mode(), Mode::Live);
        for step in 0..31u8 {
            peer_q
                .coop
                .submit_command(sims_net::Command::SetCameraRotation {
                    rotation: sims_net::CameraRotation::new(step % 4),
                })
                .expect("submit 31 peer camera cmds");
        }
        peer_q.hotkey_mode(Mode::Build); // #32 — queued on host
        peer_q.hotkey_mode(Mode::Live); // #33 — dropped by host ingress cap
        for _ in 0..12 {
            let _ = mesh3.step_n(4);
            host_q
                .coop_pump(false, true)
                .expect("host_q recv 33 peer cmds");
        }
        // Advance 1 batch to free a host ingress slot and advance peer tick.
        host_q.coop_pump(true, true).expect("host_q free 1 slot");
        let _ = mesh3.step_n(4);
        peer_q
            .coop_pump(false, true)
            .expect("peer_q apply 1st batch");
        assert_eq!(peer_q.mode(), Mode::Live);
        if use_options_exit {
            peer_q.hotkey_mode(Mode::Options);
            assert_eq!(peer_q.mode(), Mode::Options);
            peer_q.hotkey_mode(Mode::Live);
            assert_eq!(peer_q.mode(), Mode::Live);
        } else {
            peer_q.hotkey_mode(Mode::Live);
        }
        for _ in 0..36 {
            let _ = mesh3.step_n(4);
            host_q.coop_pump(true, true).expect("host_q drain r19a");
            let _ = mesh3.step_n(4);
            peer_q.coop_pump(false, true).expect("peer_q drain r19a");
        }
        assert_eq!(
            peer_q.coop.session().unwrap().players[&peer_q_id].mode,
            sims_net::PlayerMode::Live,
            "next-tick retry (use_options_exit={use_options_exit}) must submit SetMode(Live) and prevent staying in Build"
        );
        assert_eq!(peer_q.mode(), Mode::Live);
        assert!(!peer_q.coop.session().unwrap().is_paused());
    }

    // Round 19 repro 2 (Options exit while peer is joining before appearing in
    // the session roster): F5 -> F1 must exit Options back to Live immediately
    // and stay Live once the join finishes.
    let mut peer_join =
        Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer_join");
    let peer_join_tx = mesh3.add_node("mem://hud-mode-join-options-peer");
    peer_join
        .coop_start_join_with_transport(
            crate::coop::CoopTransport::memory(peer_join_tx),
            host3_addr,
            manifest3,
            "PeerJoin",
        )
        .expect("peer_join start");
    assert!(peer_join.coop.is_active());
    assert!(peer_join.coop.local_player_id().is_none());
    peer_join.hotkey_mode(Mode::Options);
    assert_eq!(peer_join.mode(), Mode::Options);
    peer_join.hotkey_mode(Mode::Live);
    assert_eq!(
        peer_join.mode(),
        Mode::Live,
        "F1 from Options while peer join is still in progress must exit Options back to Live"
    );
    for _ in 0..40 {
        let _ = mesh3.step_n(4);
        let need = peer_join.coop.local_player_id().is_none();
        host_q.coop_pump(need, true).expect("host_q join peer_join");
        let _ = mesh3.step_n(4);
        peer_join
            .coop_pump(false, true)
            .expect("peer_join finish handshake");
        if peer_join.coop.local_player_id().is_some()
            && peer_join
                .coop
                .session()
                .is_some_and(|s| s.players.len() == 3)
        {
            break;
        }
    }
    assert!(peer_join.coop.local_player_id().is_some());
    assert_eq!(
        peer_join.mode(),
        Mode::Live,
        "completed join must stay in Live rather than remaining in Options"
    );
    peer_join.leave_coop();

    peer_q.leave_coop();
    host_q.leave_coop();
}

/// The cost of a live picture-in-picture per frame on the lot-5 house (or
/// the open pack without `SIMS_INSTALL`): the median render time without
/// a window, with a live window, and of the window's picture alone.
#[test]
#[allow(clippy::disallowed_methods)] // A benchmark times itself.
#[ignore = "benchmark; run with --ignored --nocapture"]
fn bench_live_pip_frame_time() {
    let mut game = match std::env::var_os("SIMS_INSTALL").map(PathBuf::from) {
        Some(root) => Game::open(&Options {
            house: root.join("UserData/Houses/House05.iff"),
            install: root,
            answers: vec![3],
            play: false,
            frames: Frames::default(),
        })
        .expect("open"),
        None => special_effect_lot().0,
    };
    game.resize([800, 600]);
    game.hud.controls.options.play.live_pip = true;
    let person = game.lot.world().people[0];
    const FRAMES: usize = 60;
    let median = |samples: &mut Vec<f64>| {
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    };
    let time = |game: &mut Game, pip: bool| {
        let mut samples = Vec::with_capacity(FRAMES);
        for i in 0..FRAMES + 5 {
            // Turn the view each frame so nothing is skipped as unchanged.
            game.view.camera.rotation = (i % 4) as u8;
            let start = std::time::Instant::now();
            if pip {
                game.draw_pip_picture(true);
            } else {
                game.render();
            }
            if i >= 5 {
                samples.push(start.elapsed().as_secs_f64() * 1000.0);
            }
        }
        median(&mut samples)
    };
    let without = time(&mut game, false);
    game.special_effect(&special_effect(person));
    game.render();
    assert!(game.pip_window().is_some());
    let with = time(&mut game, false);
    let picture = time(&mut game, true);
    eprintln!(
        "BENCH_PIP render median: without={without:.2} ms, with live PiP={with:.2} ms, \
         PiP picture alone={picture:.2} ms (window {:?})",
        game.pip_window().map(|(r, _)| (r.width, r.height))
    );
}

#[test]
fn travel_splash_renders_blocks_input_dismisses_on_call3_and_has_safe_fallbacks() {
    use sims_ui::loading::{TravelSplashKind, art_id};

    // Open two identical unrendered open-pack lots whose selected Sim has
    // unwritten sign word `data[70] == 0`. Verify first-frame `render()`
    // writes the exact same sign and `World::hash()` whether a travel splash
    // covers the frame or not (`0x51cd44`).
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let sign = |g: &Game, id: u16| -> i16 {
        g.lot
            .world()
            .objects
            .get(&id)
            .and_then(|o| o.person.as_ref())
            .and_then(|p| p.data.get(70).copied())
            .unwrap_or(0)
    };
    let mut baseline = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    baseline.resize([800, 600]);
    let selected = baseline.lot.world().selected().expect("selected Sim");
    assert_eq!(
        sign(&baseline, selected),
        0,
        "pack starts with unwritten sign"
    );
    let _ = baseline.render();
    let expected_sign = sign(&baseline, selected);
    assert!(
        expected_sign >= 1,
        "first live render must write a non-zero sign (got {expected_sign})"
    );
    let expected_hash_after_first_render = baseline.lot.world().hash();

    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    assert_eq!(
        sign(&game, selected),
        0,
        "fresh lot starts with unwritten sign"
    );

    // Create a synthetic splash bitmap for the 800x600 viewport (`0x1530`).
    let mut splash_art = Art::default();
    let mut solid = vec![0u8; 800 * 600 * 4];
    for px in solid.as_chunks_mut::<4>().0 {
        *px = [34, 155, 222, 255];
    }
    splash_art.insert(
        art_id::DOWNTOWN_800,
        sims_formats::bitmap::Image {
            width: 800,
            height: 600,
            rgba: solid,
        },
    );

    // 1. Showing the travel splash draws full-screen splash pixels, blocks
    //    lot/HUD/camera input (`cWinPictureSplashDialog`, `0x525bd2..0x525be3`),
    //    and preserves identical sign-save & `World::hash()` timing across `render()`.
    game.show_travel_splash_with_art(TravelSplashKind::TaxiDistrict, splash_art.clone());
    assert_eq!(game.travel_splash(), Some(TravelSplashKind::TaxiDistrict));
    let canvas = game.render();
    assert_eq!(canvas.pixel_rgb(400, 300), [34, 155, 222]);
    assert_eq!(canvas.pixel_rgb(10, 10), [34, 155, 222]);
    assert_eq!(
        sign(&game, selected),
        expected_sign,
        "travel splash first render must write the exact same selected sign"
    );
    assert_eq!(
        game.lot.world().hash(),
        expected_hash_after_first_render,
        "travel splash render must not alter simulation sign-save timing"
    );
    assert!(!game.hover([400, 300]));
    assert!(!game.press([400, 300]).redraw);
    assert!(
        !game.apply(Move::ZoomIn),
        "camera/wheel commands must be blocked under travel splash"
    );
    game.hotkey_mode(Mode::Buy);
    assert_eq!(
        game.mode(),
        Mode::Live,
        "hotkeys must be blocked under travel splash"
    );
    assert_eq!(game.lot.world().hash(), expected_hash_after_first_render);

    // 2. Generic Sims Call 3 (`UiEffectEvent::DismissTravelSplash`, `0x44fb41`)
    //    dismisses the splash immediately and restores normal lot rendering.
    game.keep_ui_effects(vec![sims_vm::UiEffectEvent::DismissTravelSplash]);
    assert_eq!(game.travel_splash(), None);
    let revealed = game.render();
    assert_ne!(revealed.pixel_rgb(400, 300), [34, 155, 222]);

    // 3. Safe fallback #1: presentation clock timeout (`TRAVEL_SPLASH_FALLBACK_US`)
    //    dismisses the splash even if the lot is paused and runs 0 ticks.
    game.show_travel_splash_with_art(TravelSplashKind::CommunityBus, splash_art.clone());
    assert_eq!(game.travel_splash(), Some(TravelSplashKind::CommunityBus));
    game.toggle_pause();
    assert!(game.paused());
    game.advance(TRAVEL_SPLASH_FALLBACK_US - 1);
    assert_eq!(game.travel_splash(), Some(TravelSplashKind::CommunityBus));
    game.advance(1);
    assert_eq!(
        game.travel_splash(),
        None,
        "paused lot must auto-dismiss travel splash after fallback clock budget"
    );

    // 4. Safe fallback #2: simulation tick budget (`TRAVEL_SPLASH_FALLBACK_TICKS`)
    //    dismisses the splash on lots lacking a Generic Sims Call 3 arrival script.
    game.toggle_pause();
    assert!(!game.paused());
    game.show_travel_splash_with_art(TravelSplashKind::FameShuttle, splash_art.clone());
    assert_eq!(game.travel_splash(), Some(TravelSplashKind::FameShuttle));
    let ran = game.run(TRAVEL_SPLASH_FALLBACK_TICKS);
    assert!(ran >= TRAVEL_SPLASH_FALLBACK_TICKS);
    assert_eq!(
        game.travel_splash(),
        None,
        "lot without Generic Sims Call 3 must auto-dismiss after fallback tick budget"
    );

    // 5. Safe fallback #3: UI-owned modal dialog (`hud.has_ui_dialog()`)
    //    auto-dismisses the splash so notices/prompts are never hidden behind it.
    game.show_travel_splash_with_art(TravelSplashKind::ResortInterLot, splash_art.clone());
    assert_eq!(game.travel_splash(), Some(TravelSplashKind::ResortInterLot));
    game.hud
        .open_notice_dialog("Notice", "Body", game.view.size);
    assert!(game.hud.has_ui_dialog());
    let _ = game.render();
    assert_eq!(
        game.travel_splash(),
        None,
        "UI-owned modal dialog must dismiss travel splash"
    );
    let _ = game.dialog_confirm_key(crate::hud::DialogKey::Enter);

    // 6. Safe fallback #4: restoring a snapshot clears any active splash.
    game.show_travel_splash_with_art(TravelSplashKind::ArcanePortal, splash_art);
    assert_eq!(game.travel_splash(), Some(TravelSplashKind::ArcanePortal));
    let saved = game.save().expect("save");
    game.restore(saved).expect("restore");
    assert_eq!(game.travel_splash(), None);
}

#[test]
fn dispose_popup_works_in_build_mode_and_respects_interface_effects() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.render();

    // Pick a real placed lot object visible on the open-pack lot and ensure it
    // is deletable (`move_objects` covers open-pack objects whose init script
    // leaves `data[43] & 0x08 == 0`).
    let ((target, _), _) = find_two_pickable_objects(&mut game);
    game.lot.set_move_objects(true);

    // Enter Build Mode with Interface Effects on and a non-zero presentation
    // clock so the slide-up animation begins from offset=100 (0 visible rows).
    game.hud.controls.options.graphics.interface_effects = true;
    game.clock_us = 1_000_000;
    game.hud.set_clock_us(game.clock_us);
    game.set_mode(Mode::Build);
    assert_eq!(game.mode(), Mode::Build);
    let cursor = game
        .lot
        .buy_pick_up(target)
        .expect("buy_pick_up")
        .expect("picked up object in Build Mode");
    game.buy_cursor = Some(cursor);
    game.layout_build();

    // Native `cWinDisposePopup` (`0x66b25c`) is laid out in Build Mode at x=220, y=500.
    let prompt = game
        .dispose_popup()
        .expect("dispose popup must be active in Build Mode while holding existing object")
        .clone();
    assert_eq!(
        prompt.rect,
        sims_ui::frame::Rect::new(sims_ui::buy::DISPOSE_POPUP_X, 500, 580, sims_ui::hud::STRIP)
    );
    let _ = game.render();
    assert!(
        game.hud.is_ui_animating(game.clock_us),
        "dispose popup slide should animate when Interface Effects is enabled"
    );
    // On the first animated frame (offset == 100, 0 visible rows), clicking the
    // visibly empty strip must NOT hit or sell the object.
    assert!(
        !game.hud.over_dispose_popup([800, 600], [225, 550]),
        "popup with 0 visible rows must not accept clicks"
    );
    // Halfway through the slide (~50 px visible at y=550..600), upper rows stay
    // non-interactive while visible lower rows accept clicks.
    game.clock_us = 1_000_000 + sims_ui::buy::DISPOSE_SLIDE_DURATION_US / 2;
    game.hud.set_clock_us(game.clock_us);
    let _ = game.render();
    assert!(!game.hud.over_dispose_popup([800, 600], [225, 510]));
    assert!(game.hud.over_dispose_popup([800, 600], [225, 580]));

    // Disabling Interface Effects (`0x50a7b2`) snaps immediately to offset=0.
    game.hud.controls.options.graphics.interface_effects = false;
    let _ = game.render();
    assert!(
        !game.hud.is_ui_animating(game.clock_us),
        "dispose popup slide must snap when Interface Effects is disabled"
    );
    assert!(game.hud.over_dispose_popup([800, 600], [225, 550]));
    assert!(!game.hud.over_dispose_popup([800, 600], [215, 550]));

    // Clicking inside `cWinDisposePopup` at (225, 550) in Build Mode sells/disposes
    // the held object (`0x50d047` -> `0x4cf97a` -> `0x487e18`) and hides the popup.
    let out = game.press([225, 550]);
    assert!(out.redraw);
    assert!(
        game.buy_cursor().is_none(),
        "clicking dispose popup in Build Mode must sell held object"
    );
    assert!(
        game.dispose_popup().is_none(),
        "dispose popup must clear after sale"
    );
}

#[test]
fn coop_build_mode_sell_succeeds_and_non_deletable_keeps_preview() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.render();
    let candidate_ids: Vec<u16> = game
        .lot
        .world()
        .objects
        .values()
        .filter(|o| {
            o.person.is_none()
                && o.multipart.is_none()
                && o.position[0] >= 0
                && o.slots.iter().skip(1).all(|s| s.object == 0)
        })
        .map(|o| o.id)
        .collect();
    game.lot.set_move_objects(true);
    let target = candidate_ids
        .into_iter()
        .find(|&id| game.lot.can_delete(id).unwrap_or(false))
        .expect("single-tile unreserved lot object in open-pack");
    game.lot.set_move_objects(false);
    let target_guid = game.lot.world().objects[&target].guid;
    let target_pos = game.lot.world().objects[&target].position;

    let mesh = sims_net::MemoryMesh::new(4299);
    let host_tx = mesh.add_node("mem://coop-build-sell-host");
    game.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(host_tx),
        sims_net::ManifestDigest([0x22; 32]),
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: false,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start co-op host");

    game.hotkey_mode(Mode::Build);
    game.coop_pump(true, true).expect("enter Build mode");
    assert_eq!(game.mode(), Mode::Build);

    // 1. Attempting to sell a non-deletable object in co-op must keep
    //    `coop_buy_preview` intact and NOT submit `SellObject` or play refund.
    {
        let session = game.coop.session().expect("active co-op session").clone();
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        if let Some(o) = world.objects.get_mut(&target) {
            if o.data.len() <= 43 {
                o.data.resize(44, 0);
            }
            o.data[43] &= !0x08;
        }
        let bytes = saved.with_world(world).encode();
        game.lot
            .restore_coop_snapshot(&bytes, session)
            .expect("restore co-op world");
    }
    assert!(!game.lot.can_delete(target).unwrap_or(true));
    game.coop_buy_preview = Some(CoopBuyPreview {
        guid: target_guid,
        existing_object_id: Some(target),
        position: target_pos,
        facing: 0,
    });
    game.layout_build();
    assert!(game.sell_held());
    assert!(
        game.coop_buy_preview.is_some(),
        "non-deletable object must remain held in co-op"
    );
    assert!(game.lot.world().objects.contains_key(&target));

    // 2. When the object is pickable & deletable (`data[43] & 0x0a == 0x0a`,
    //    not in use, and placement lock clear), selling from Build Mode in
    //    co-op submits `SellObject`, clears the local preview, and removes the
    //    object on the authoritative batch (`PlayerMode::Build` allowed for
    //    `SellObject`).
    {
        let session = game.coop.session().expect("active co-op session").clone();
        let saved = game.lot.save().expect("save");
        let mut world = saved.world().clone();
        if let Some(o) = world.objects.get_mut(&target) {
            if o.data.len() <= 62 {
                o.data.resize(63, 0);
            }
            o.data[8] &= !0x20;
            o.data[43] |= 0x0a;
            o.data[62] = 0;
        }
        let bytes = saved.with_world(world).encode();
        game.lot
            .restore_coop_snapshot(&bytes, session)
            .expect("restore co-op world");
    }
    assert!(game.lot.can_delete(target).unwrap_or(false));
    assert!(game.sell_held());
    assert!(game.coop_buy_preview.is_none());
    game.coop_pump(true, true)
        .expect("pump Build-mode SellObject batch");
    assert!(
        !game.lot.world().objects.contains_key(&target),
        "authoritative co-op Build Mode SellObject must delete the object"
    );
}

#[test]
fn event_icon_press_coop_submission_and_auto_save_fences() {
    use crate::coop::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, SessionConfig};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let open = || {
        let mut g = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open-pack");
        g.resize([800, 600]);
        g
    };

    let mut host = open();
    let mut peer = open();
    let person = host.lot.world().people[0];
    // Assign an event owner so `cTutorialIcon` draws on both host and peer.
    let saved = host.lot.save().expect("save");
    let mut world = saved.world().clone();
    world.event_owner = person;
    let patched = saved.with_world(world);
    host.lot.restore(patched.clone()).expect("restore host");
    peer.lot.restore(patched).expect("restore peer");
    // Advance host 1 tick so joining peer receives & restores a host snapshot
    // (setting `coop_remote_world = true` and clearing any stale auto-save flag).
    assert_eq!(host.run(1), 1);
    peer.lot.request_auto_save();
    assert!(peer.auto_save_requested());
    assert!(host.can_auto_save());

    let mesh = MemoryMesh::new(717);
    let host_tx = mesh.add_node("mem://event-icon-host");
    let host_addr = sims_net::PeerAddress("mem://event-icon-host".to_owned());
    let peer_tx = mesh.add_node("mem://event-icon-peer");
    let manifest = ManifestDigest([7u8; 32]);
    let cfg = SessionConfig {
        tick_delay: 0,
        min_tick_delay: 0,
        max_tick_delay: 2,
        ..SessionConfig::default()
    };
    host.coop_start_host_with_transport(
        CoopTransport::memory(host_tx),
        manifest,
        CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: true,
            session_config: cfg,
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
    .expect("peer start");

    for _ in 0..40 {
        let _ = mesh.step_n(4);
        let _ = host.advance(10_000);
        let _ = mesh.step_n(4);
        let _ = peer.advance(10_000);
        if host.coop.session().is_some_and(|s| s.players.len() == 2)
            && peer.coop.session().is_some_and(|s| s.players.len() == 2)
        {
            break;
        }
    }
    assert_eq!(host.coop.session().unwrap().players.len(), 2);
    assert_eq!(peer.coop.session().unwrap().players.len(), 2);
    assert!(
        !peer.auto_save_requested(),
        "co-op snapshot restore must clear stale auto-save request"
    );
    assert!(host.can_auto_save(), "co-op host may persist its own lot");
    assert!(
        !peer.can_auto_save(),
        "co-op guest must block local auto-save"
    );

    // Render so `cTutorialIcon` records its drawn home rect, then press on the
    // peer: submits `Command::TriggerEventOwnerIcon`, swallows the press, and
    // converges deterministically on host & peer.
    peer.render();
    let home = peer.event_icon_rect().expect("drawn event icon rect");
    let icon_pt = [home.x + 22, home.y + 22];
    assert!(peer.event_icon_takes(icon_pt));
    let outcome = peer.press(icon_pt);
    assert!(!outcome.photo);
    let _ = peer.release(icon_pt);

    let target_ticks = host.lot.ticks() + 2;
    for _ in 0..40 {
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true);
        let _ = mesh.step_n(4);
        let _ = host.coop_pump(host.lot.ticks() < target_ticks, true);
        let _ = mesh.step_n(4);
        let _ = peer.coop_pump(false, true);
        if host.lot.ticks() >= target_ticks && peer.lot.ticks() == host.lot.ticks() {
            break;
        }
    }
    assert_eq!(host.lot.ticks(), peer.lot.ticks());
    assert_eq!(host.lot.world().hash(), peer.lot.world().hash());

    // After disconnecting, the former guest still holds the host's world and
    // must remain fenced against local auto-saves (`coop_remote_world`).
    peer.lot.request_auto_save();
    assert!(peer.auto_save_requested());
    peer.leave_coop();
    assert!(
        !peer.can_auto_save(),
        "disconnected guest holding a remote host world must still block auto-save"
    );
    assert!(peer.take_auto_save_requested());
    assert!(!peer.auto_save_requested());

    // A stopped local lot also blocks auto-save, and open modals defer it
    // without clearing the pending request.
    host.leave_coop();
    assert!(host.can_auto_save());
    assert!(!host.auto_save_deferred());
    host.show_notice("Confirm", "Are you sure?");
    assert!(
        host.auto_save_deferred(),
        "UI confirmation dialog must defer auto-save"
    );
    let _ = host.dialog_submit();
    assert!(!host.auto_save_deferred());
    host.set_shell_modal(true);
    assert!(
        host.auto_save_deferred(),
        "shell modal (Save Manager / Album / Travel) must defer auto-save"
    );
    host.set_shell_modal(false);
    host.stopped = Some("test stop".into());
    assert!(!host.can_auto_save());
}

#[test]
fn needs_trend_samples_while_paused_on_timed_frames_and_stays_silent_on_still_frames() {
    use sims_ui::command::{Panel as UiPanel, Speed};

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    game.set_mode(Mode::Live);
    game.hud.controls.expanded = true;
    game.hud.controls.panel = Some(UiPanel::Needs);
    let sim = game.lot.world().selected().expect("selected person");

    // 1. Still frames (`clock_us == 0`, as used by the visual ratchet) never
    //    fabricate synthetic trend arrows even if motives move between captures.
    assert_eq!(game.clock_us, 0);
    let _ = game.render();
    assert_eq!(
        game.hud.controls.trends, [None; 8],
        "clock_us == 0 still frames must keep cWinDeltaMeter trend arrows silent"
    );

    // 2. Timed Live frames (`clock_us > 0`, `0x4ce390` -> `0x51ce79` ->
    //    `0x50c2fa`) sample motives every 1000 ms at Normal speed and every
    //    4095 ms while paused (`0x4cee89`, `period_ms(0) == 172`), so a live
    //    motive drop remains visible right after pausing and decays back to
    //    None once the paused pacer refills the 15-slot circular history.
    let set_hunger = |g: &mut Game, value: f32| {
        let saved = g.lot.save().expect("save");
        let mut world = saved.world().clone();
        if let Some(p) = world.objects.get_mut(&sim).and_then(|o| o.person.as_mut()) {
            p.motives[7] = value; // Hunger (`sims_ui::hud::NEEDS[0].1 == 7`)
        }
        g.lot.restore(saved.with_world(world)).expect("restore");
    };

    // Normal speed (`1000 ms` period): prime at t = 1s with Hunger = 50, then
    // drop Hunger sharply to 20 at t = 2s -> falling red trend arrow lights.
    game.set_speed(Speed::Normal);
    set_hunger(&mut game, 50.0);
    game.interface_draw(1_000_000);
    game.interface_update(false);
    game.interface_draw(1_000_000);
    assert_eq!(game.hud.controls.trends[0], None);

    set_hunger(&mut game, 20.0);
    game.interface_draw(2_000_000);
    game.interface_update(false);
    game.interface_draw(2_000_000);
    assert!(
        game.hud.controls.trends[0].is_some_and(|a| a.falling),
        "timed Live frame must show a falling need arrow after a motive drop"
    );

    // Pause (`0x4cee89` -> 4095 ms period): 1 s after pausing, the arrow stays
    // lit (matching paused 1.91 captures); across 16 paused periods (~66 s)
    // with Hunger unchanged at 20, the 15-slot ring refills and decays to None.
    game.set_paused(true);
    game.interface_draw(3_000_000);
    game.interface_update(false);
    game.interface_draw(3_000_000);
    assert!(
        game.hud.controls.trends[0].is_some_and(|a| a.falling),
        "paused Live frame must keep the active trend arrow before the 4095 ms paused cadence refills the ring"
    );

    let mut t = 3_000_000u64;
    for _ in 0..18 {
        t += 4_100_000;
        game.interface_draw(t);
        game.interface_update(false);
        game.interface_draw(t);
    }
    assert_eq!(
        game.hud.controls.trends[0], None,
        "cWinDeltaMeter arrows must naturally decay to None while paused once the 4095 ms pacer refills the ring"
    );
}

#[test]
fn restore_rebuilds_lot_shape_before_applying_saved_rotation_and_rotate_view_at_level() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    game.resize([800, 600]);
    game.set_mode(Mode::Live);

    // Verify `Lot::rotate_view_at_level` rotates cleanly across all 4 rotations
    // and returns `false` on a no-op rotation.
    let start_rot = game.lot.view_rotation();
    assert!(
        !game
            .lot
            .rotate_view_at_level(start_rot, 2)
            .expect("same rotation"),
        "rotating to the current direction must be a no-op"
    );
    let next_rot = (start_rot + 1) & 3;
    assert!(
        game.lot
            .rotate_view_at_level(next_rot, 2)
            .expect("rotate at level 2"),
        "rotating to a new direction must succeed and update view_rotation"
    );
    assert_eq!(game.lot.view_rotation(), next_rot);

    // Save at rotated view, distort the live `lot_shape` size to simulate
    // restoring a different-sized lot, and confirm `Game::restore` rebuilds
    // `lot_shape` BEFORE applying the saved rotation (matching the camera
    // origin of a fresh restore with the true lot shape).
    let expected_origin = {
        let mut reference = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("ref");
        reference.resize([800, 600]);
        reference.set_mode(Mode::Live);
        let saved_rot = (reference.lot.view_rotation() + 1) & 3;
        reference.lot.set_view_rotation(saved_rot);
        let saved = reference.lot.save().expect("save");
        let mut g_clean = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("clean");
        g_clean.resize([800, 600]);
        g_clean.restore(saved.clone()).expect("clean restore");

        let mut g_stale_shape =
            Game::open_open_pack(&pack, &[], true, Frames::default()).expect("stale");
        g_stale_shape.resize([800, 600]);
        // Mutate `lot_shape.size` to a different lot dimension before restore.
        g_stale_shape.lot_shape.size = g_stale_shape.lot_shape.size.saturating_sub(16).max(8);
        g_stale_shape
            .restore(saved)
            .expect("restore over stale shape");

        assert_eq!(g_stale_shape.lot_shape.size, g_clean.lot_shape.size);
        assert_eq!(
            g_stale_shape.view.camera.rotation,
            g_clean.view.camera.rotation
        );
        assert_eq!(
            g_stale_shape.view.camera.origin, g_clean.view.camera.origin,
            "Game::restore must rebuild lot_shape before rotating so camera origin uses the restored lot's geometry"
        );
        g_clean.view.camera.origin
    };
    let _ = expected_origin;
}

#[test]
fn interface_effects_controls_modal_dialog_fade_and_snaps_in_flight() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.clock_us = 100_000;
    game.hud.set_clock_us(game.clock_us);
    let _ = game.render();

    // Default (`interface_effects = true`): opening a modal notice fades in
    // over 250 ms (`0x439f5a`, `0x4f6a09`, `0x4f6b2a`).
    assert!(game.options().graphics.interface_effects);
    game.show_notice("Fade Test", "Fading in.");
    assert_eq!(game.dialog_fade().alpha(100), 0);
    assert!(game.dialog_fade().is_animating(100));
    assert!(game.ui_animating());

    // Toggling Interface Effects off mid-fade snaps the open modal opaque.
    game.hud.controls.options.graphics.interface_effects = false;
    game.hud.snap_interface_effects();
    assert_eq!(game.dialog_fade().alpha(100), 255);
    assert!(!game.dialog_fade().is_animating(100));
    assert!(!game.ui_animating());

    // Dismiss and open a fresh modal with Interface Effects off: starts opaque
    // immediately without running a 250 ms ramp.
    let _ = game.dialog_submit();
    game.clock_us = 500_000;
    game.hud.set_clock_us(game.clock_us);
    game.show_notice("Instant Test", "No fade.");
    assert_eq!(game.dialog_fade().alpha(500), 255);
    assert!(!game.dialog_fade().is_animating(500));
    assert!(!game.ui_animating());
}

#[test]
fn edit_bio_wheel_scrolls_long_biography_without_closing() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.render();
    let sim = game
        .lot
        .world()
        .objects
        .values()
        .find(|o| o.person.is_some())
        .expect("a person on the open-pack lot")
        .id;
    let _ = game.open_edit_bio(sim);
    assert!(game.edit_bio_dialog().is_some());
    let long_bio: String = (1..=45)
        .map(|i| format!("Row {i:02} life story\n"))
        .collect();
    assert!(game.dialog_paste(Some(&long_bio)));
    let before = {
        let (_, editor) = game.edit_bio_dialog().expect("edit bio open");
        let art = game.edit_bio_art.as_ref().expect("edit bio art");
        assert!(editor.has_scrollbar(game.view.size, art));
        editor.scroll_row(game.view.size, art)
    };
    assert!(before > 0);
    assert!(game.edit_bio_wheel(1.0), "wheel up should scroll up");
    let after_up = {
        let (_, editor) = game.edit_bio_dialog().expect("edit bio still open");
        let art = game.edit_bio_art.as_ref().expect("edit bio art");
        editor.scroll_row(game.view.size, art)
    };
    assert!(after_up < before);
    assert!(game.edit_bio_wheel(-1.0), "wheel down should scroll down");
    assert!(game.edit_bio_dialog().is_some());
}

#[test]
fn speed_hotkeys_outside_live_mode_preserve_pause_state() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.render();

    // Live Mode (`0x53a620`, `0x53a6a3`, `0x53a723`): pressing 1/2/3 unpauses and sets speed.
    game.set_paused(true);
    assert!(game.paused());
    game.set_speed(Speed::Fast);
    assert!(
        !game.paused(),
        "Live Mode speed hotkey must unpause the lot"
    );
    assert_eq!(game.lot.world().speed(), pace::level(Speed::Fast));

    // Outside Live Mode (Buy, Build, Options): 1/2/3 updates speed WITHOUT clearing pause.
    game.set_paused(true);
    assert!(game.paused());
    for (mode, speed) in [
        (Mode::Buy, Speed::Ultra),
        (Mode::Build, Speed::Normal),
        (Mode::Options, Speed::Fast),
    ] {
        game.set_mode(mode);
        assert_eq!(game.mode(), mode);
        game.set_speed(speed);
        assert!(
            game.paused(),
            "speed hotkey in {mode:?} must not unpause global[17]"
        );
        assert_eq!(game.lot.world().speed(), pace::level(speed));
    }
}

#[test]
fn enter_follow_only_works_in_live_mode() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.run(1);
    let _ = game.render();
    assert!(game.local_selected_sim().is_some());

    // `0x4d14d2..0x4d14e0`: VK_RETURN only toggles follow when mode == Live (2).
    for mode in [Mode::Buy, Mode::Build, Mode::Options] {
        game.set_mode(mode);
        assert_eq!(game.mode(), mode);
        assert!(
            !game.toggle_follow_selected(),
            "Enter follow must be ignored in {mode:?}"
        );
        assert_eq!(game.followed(), None);
    }

    game.set_mode(Mode::Live);
    assert!(game.toggle_follow_selected());
    assert!(game.followed().is_some());
    assert!(game.toggle_follow_selected());
    assert_eq!(game.followed(), None);
}

#[test]
fn page_up_down_play_ui_error_at_boundaries() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.render();
    let _ = game.take_sounds();

    let played_error = |game: &mut Game| {
        game.take_sounds()
            .iter()
            .any(|s| matches!(s, SoundEvent::Play { name, .. } if name == crate::hud::ERROR))
    };

    // Floor 1 -> PageDown plays UI_error (`0x4d1409 -> 0x4d148f`).
    assert_eq!(game.view.camera.level, 1);
    assert!(!game.step_floor(false));
    assert!(
        played_error(&mut game),
        "PageDown on floor 1 must play UI_error"
    );

    // Mark an interior upper-level tile supported (`UPPER_FLAGS = 108`, bit 1):
    // Live Mode still disables floor 2 (PageUp plays UI_error), while Build Mode
    // enables floor 2 (PageUp moves up silently, then a second PageUp at floor 2
    // plays UI_error, and PageDown steps back to floor 1).
    let saved = game.save().expect("save");
    let mut world = saved.world().clone();
    world.arrays.insert(
        108,
        sims_formats::lot::Array {
            width: 64,
            height: 64,
            stride: 1,
            encoding: 0,
            data: {
                let mut data = vec![0u8; 64 * 64];
                data[4 * 64 + 4] = 1;
                data
            },
        },
    );
    game.restore(saved.with_world(world)).expect("restore");
    let _ = game.take_sounds();

    assert!(!game.floor_up_enabled());
    assert!(!game.step_floor(true));
    assert!(
        played_error(&mut game),
        "PageUp with upper floor disabled must play UI_error"
    );

    game.set_mode(Mode::Build);
    let _ = game.take_sounds();
    assert!(game.floor_up_enabled());
    assert!(game.step_floor(true));
    assert_eq!(game.view.camera.level, 2);
    assert!(!played_error(&mut game));
    assert!(!game.step_floor(true));
    assert!(
        played_error(&mut game),
        "PageUp on floor 2 must play UI_error"
    );
    assert!(game.step_floor(false));
    assert_eq!(game.view.camera.level, 1);
}

#[test]
fn escape_cancels_build_drag_and_tool_help_balloon_and_delete_clears_build_selection() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.render();
    let ((target_id, _), _) = find_two_pickable_objects(&mut game);

    // Active Build drag with Wall tool: `escape_lot` must cancel BOTH the drag
    // and the underlying Wall tool (`wall_cursor`, selection, and tool reset to Hand).
    game.set_mode(Mode::Build);
    game.select_build_tool(BuildTool::Wall);
    game.build_drag = Some(BuildDrag::Wall {
        start_corner: [10, 10],
        end_corner: [12, 10],
        style: WallStyle::Standard,
        mode: WallDragMode::Build,
        plan: None,
    });
    assert_eq!(game.hud.build_state.tool, Some(BuildTool::Wall));
    assert!(game.escape_lot());
    assert!(game.build_drag.is_none());
    assert_eq!(game.hud.build_state.tool, Some(BuildTool::Hand));
    assert!(game.wall_cursor.is_none());
    assert!(!game.escape_lot());

    // Build Mode object preview: `sell_held` must clear `hud.build_state.selected` too.
    game.lot.set_move_objects(true);
    let build_item = BuildItemId::Object(game.lot.world().objects[&target_id].guid);
    game.hud.build_state.selected = Some(build_item);
    let cursor = game
        .lot
        .buy_pick_up(target_id)
        .expect("buy_pick_up")
        .expect("picked up Build object");
    game.buy_cursor = Some(cursor);
    assert!(game.sell_held());
    assert!(game.buy_cursor().is_none());
    assert_eq!(
        game.hud.build_state.selected, None,
        "Delete/Backspace on Build object must clear Build catalog selection"
    );

    // Dismissing an open help balloon via `escape_lot` consumes Escape and flushes UI_whoosh.
    game.set_mode(Mode::Live);
    game.hud.controls.help = Some(sims_ui::balloon::Help::Sign(1));
    let _ = game.take_sounds();
    assert!(game.escape_lot());
    assert!(game.hud.controls.help.is_none());
    assert!(!game.escape_lot());
}

#[test]
fn rotate_held_rotates_object_without_overwriting_uncommitted_buy_facing() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.render();

    // Native `0x486cb8` rotates the held object in place without overwriting
    // the Hand Tool's stored facing (`tool[0x10]`, updated only on commit at
    // `0x486af6`). Verify clockwise and counter-clockwise rotation steps update
    // `data[1]` and leave `buy_facing` unchanged until commit.
    let ((target_id, _), _) = find_two_pickable_objects(&mut game);
    let saved = game.save().expect("save");
    let mut world = saved.world().clone();
    let obj = world.objects.get_mut(&target_id).expect("target object");
    obj.data[23] = 2;
    let before_facing = obj.data[1];
    game.restore(saved.with_world(world)).expect("restore");
    game.lot.set_move_objects(true);

    game.set_mode(Mode::Buy);
    let stored_before = game.buy_facing;
    let cursor = game
        .lot
        .buy_pick_up(target_id)
        .expect("pick up")
        .expect("buy cursor");
    game.buy_cursor = Some(cursor);

    assert!(game.rotate_held(true));
    assert_eq!(
        game.lot.world().objects[&target_id].data[1],
        (before_facing + 2).rem_euclid(8)
    );
    assert_eq!(
        game.buy_facing, stored_before,
        "uncommitted keyboard rotation (`0x486cb8`) must not overwrite stored Buy facing"
    );

    assert!(game.rotate_held(false));
    assert_eq!(
        game.lot.world().objects[&target_id].data[1],
        before_facing,
        "counter-clockwise rotation must return to the original facing"
    );
    assert_eq!(game.buy_facing, stored_before);
}

#[test]
fn camera_mode_f4_stays_open_and_isolates_live_and_buy_build_hotkeys() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.run(1);
    let _ = game.render();
    let ((target_id, _), _) = find_two_pickable_objects(&mut game);

    // 1. Live Mode isolation: pause, open Camera Mode via F4 (`open_camera_strip`),
    //    verify a second F4 keeps it open (`0x4d174b`), and verify Live shortcuts
    //    (Enter follow, Space next Sim, 1-3 unpause) are isolated.
    game.set_paused(true);
    assert!(game.open_camera_strip());
    assert!(game.camera_strip_open());
    assert!(
        !game.open_camera_strip(),
        "second F4 press while already in Camera Mode must leave it open"
    );
    assert!(game.camera_strip_open());

    assert!(
        !game.toggle_follow_selected(),
        "Enter follow must be ignored in Camera Mode"
    );
    assert_eq!(game.followed(), None);
    assert!(
        !game.select_next_sim(),
        "Space next-Sim must be ignored in Camera Mode"
    );
    game.set_speed(Speed::Fast);
    assert!(
        game.paused(),
        "1/2/3 speed hotkey must not unpause while Camera Mode is open"
    );
    assert_eq!(game.lot.world().speed(), pace::level(Speed::Fast));
    assert!(game.escape_lot());
    assert!(!game.camera_strip_open());

    // 2. Buy Mode isolation: arm an expanded Buy category on page 1 AND hold a
    //    rotatable/deletable object (`buy_cursor.is_some()`), then open Camera Mode
    //    and prove paging (Z/X), object rotation (,/.), and Delete are ALL blocked
    //    while Camera Mode is open and immediately succeed once Escape closes it.
    let saved = game.save().expect("save");
    let mut world = saved.world().clone();
    let obj = world.objects.get_mut(&target_id).expect("target object");
    obj.data[23] = 2;
    let before_facing = obj.data[1];
    game.restore(saved.with_world(world)).expect("restore");
    game.lot.set_move_objects(true);

    game.set_mode(Mode::Buy);
    game.hud.buy_state.category = Some(0);
    game.hud.buy_state.page = 1;
    let cursor = game
        .lot
        .buy_pick_up(target_id)
        .expect("buy_pick_up")
        .expect("picked up Buy object");
    game.buy_cursor = Some(cursor);

    assert!(game.open_camera_strip());
    assert!(game.camera_strip_open());
    assert!(
        !game.page_catalog(-1),
        "Z/X catalog paging must be ignored in Camera Mode"
    );
    assert_eq!(game.hud.buy_state.page, 1);
    assert!(
        !game.rotate_held(true),
        "comma/period must fall through to camera rotation in Camera Mode"
    );
    assert_eq!(game.lot.world().objects[&target_id].data[1], before_facing);
    assert!(
        !game.sell_held(),
        "Delete/Backspace must not sell held object while Camera Mode is open"
    );
    assert!(game.buy_cursor().is_some());

    // Closing Camera Mode via Escape restores Buy Mode paging, rotation, and Delete.
    assert!(game.escape_lot());
    assert!(!game.camera_strip_open());
    assert!(game.page_catalog(-1));
    assert_eq!(game.hud.buy_state.page, 0);
    assert!(game.rotate_held(true));
    assert_eq!(
        game.lot.world().objects[&target_id].data[1],
        (before_facing + 2).rem_euclid(8)
    );
    assert!(game.sell_held());
    assert!(game.buy_cursor().is_none());
}

#[test]
fn edit_mode_blocks_camera_strip_and_fire_blocks_buy_build_hotkeys() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.render();

    // Active fire emergency blocks F2 (Buy) and F3 (Build) hotkeys while leaving F5 (Options) active.
    let saved = game.save().expect("save");
    let mut world = saved.world().clone();
    world.fires.push(1);
    game.restore(saved.with_world(world)).expect("restore");
    let _ = game.take_sounds();
    game.hotkey_mode(Mode::Buy);
    assert_eq!(game.mode(), Mode::Live);
    game.hotkey_mode(Mode::Build);
    assert_eq!(game.mode(), Mode::Live);
    assert!(
        game.take_sounds().is_empty(),
        "disabled Buy/Build hotkeys must play no sound"
    );
    game.hotkey_mode(Mode::Options);
    assert_eq!(game.mode(), Mode::Options);

    // Edit mode (`global[32] == 1`) disables both Live (F1) and Camera strip (F4, `0x4d1718`).
    let saved = game.save().expect("save");
    let mut world = saved.world().clone();
    world.fires.clear();
    if world.globals.len() > 32 {
        world.globals[32] = 1;
    }
    game.restore(saved.with_world(world)).expect("restore");
    game.set_mode(Mode::Buy);
    assert!(!game.open_camera_strip());
    assert!(!game.toggle_camera_strip());
    assert!(!game.camera_strip_open());
    game.hotkey_mode(Mode::Live);
    assert_eq!(game.mode(), Mode::Buy);
}

#[test]
fn coop_blocks_local_shop_and_preserves_pause_and_speed_queue_order() {
    use sims_net::Transport;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open peer");
    let mesh = sims_net::MemoryMesh::new(4299);
    let h_tx = mesh.add_node("mem://hotkey-coop-host");
    let h_addr = h_tx.local_address().clone();
    let p_tx = mesh.add_node("mem://hotkey-coop-peer");
    let manifest = sims_net::ManifestDigest([0x33; 32]);
    host.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(h_tx),
        manifest,
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: true,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start host");
    peer.coop_start_join_with_transport(
        crate::coop::CoopTransport::memory(p_tx),
        h_addr,
        manifest,
        "Peer",
    )
    .expect("start peer");
    for _ in 0..40 {
        let _ = mesh.step_n(4);
        let need_host_tick = peer.coop.session().is_none_or(|s| s.players.len() < 2);
        host.coop_pump(need_host_tick, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
        if host.coop.session().is_some_and(|s| s.players.len() == 2)
            && peer.coop.session().is_some_and(|s| s.players.len() == 2)
        {
            break;
        }
    }
    assert!(host.coop_active() && peer.coop_active());

    // Direct `Game::open_shop` API guard: refused in co-op so local world funds
    // can never be mutated directly (regardless of lot zoning).
    let funds_before = sims_vm::available_funds(host.lot.world());
    assert!(!host.open_shop(sims_ui::shop::ShopKind::VacationKiosk));
    assert!(!host.shop_open());
    assert_eq!(sims_vm::available_funds(host.lot.world()), funds_before);

    // 1. Same-tick pending local pause in Live Mode: calling `set_paused(true)`
    //    followed immediately by `set_speed(Speed::Fast)` before pumping must
    //    see `expected_explicit_pause()` and release the pause at the new speed.
    host.set_paused(true);
    assert!(host.coop.expected_explicit_pause());
    host.set_speed(Speed::Fast);
    assert!(!host.coop.expected_explicit_pause());
    for _ in 0..10 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert!(
        !host.coop.session().is_some_and(|s| s.time.explicit_pause),
        "Live Mode speed hotkey must clear a same-tick queued local pause"
    );
    assert_eq!(host.lot.world().speed(), pace::level(Speed::Fast));
    assert_eq!(peer.lot.world().speed(), pace::level(Speed::Fast));

    // 2. Host queue with only 1 slot left while paused in Live Mode: `SetSpeed`
    //    must take the last slot first so `set_speed` never unpauses at the old speed.
    host.set_paused(true);
    for _ in 0..10 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert!(host.coop.session().is_some_and(|s| s.time.explicit_pause));
    let max_queued = host
        .coop
        .session()
        .expect("session")
        .config
        .max_commands_per_peer_per_tick
        .saturating_mul(4)
        .max(32);
    for i in 0..max_queued - 1 {
        host.coop
            .submit_command(NetCommand::SetCameraRotation {
                rotation: CameraRotation::new((i as u8) % 4),
            })
            .expect("fill host queue up to 1 slot remaining");
    }
    host.set_speed(Speed::Ultra);
    for _ in 0..16 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert!(
        host.coop.session().is_some_and(|s| s.time.explicit_pause),
        "1-slot-left queue must keep the session paused rather than unpausing at old speed"
    );
    assert_eq!(host.lot.world().speed(), pace::level(Speed::Ultra));
    assert_eq!(peer.lot.world().speed(), pace::level(Speed::Ultra));

    // 3. Buy Mode speed hotkey preserves explicit pause while updating speed.
    host.set_mode(Mode::Buy);
    for _ in 0..10 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert_eq!(host.mode(), Mode::Buy);
    host.set_speed(Speed::Normal);
    for _ in 0..10 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert!(
        host.coop.session().is_some_and(|s| s.time.explicit_pause),
        "co-op speed hotkey in Buy Mode must not clear explicit pause"
    );
    assert_eq!(host.lot.world().speed(), pace::level(Speed::Normal));
    assert_eq!(peer.lot.world().speed(), pace::level(Speed::Normal));
}

/// Releasing a valid new Buy-catalog object plays `UI_object_place`
/// (`0x48652b`), and a commit that moved money `UI_buy_moneyback`
/// (`0x4867dc` → `0x492aa3`). An item the household cannot afford, armed on
/// entering the house view, makes no preview and no sound and stays armed
/// (`0x486fb6..0x486fc6`).
#[test]
fn buy_commit_sounds_and_unaffordable_entry_stays_armed() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.render();
    game.set_mode(Mode::Buy);
    let names = |sounds: &[SoundEvent]| -> Vec<String> {
        sounds
            .iter()
            .filter_map(|s| match s {
                SoundEvent::Play { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect()
    };
    let funds = sims_vm::available_funds(game.lot.world());
    let guids: Vec<u32> = {
        let catalog = game.hud.ensure_buy_catalog(&game.assets);
        let mut guids: Vec<u32> = game
            .lot
            .world()
            .objects
            .values()
            .filter(|o| {
                o.person.is_none()
                    && o.multipart.is_none()
                    && catalog
                        .get(o.guid)
                        .is_some_and(|item| item.price > 0 && item.price <= funds)
            })
            .map(|o| o.guid)
            .collect();
        guids.sort_unstable();
        guids.dedup();
        guids
    };
    // Under strict rules `buy_move` finds no spot for these items on the
    // open pack's lot, so the `move_objects` override places the preview;
    // the sounds do not depend on how the spot was found.
    game.lot.set_move_objects(true);
    let mut placed = None;
    'items: for &guid in &guids {
        let Some(mut cursor) = game.lot.buy_start(guid, 1, 0).expect("buy start") else {
            continue;
        };
        if game
            .lot
            .build_list(cursor.held)
            .expect("build list")
            .is_some()
        {
            game.lot.buy_cancel(&cursor).expect("cancel");
            continue;
        }
        let size = i32::from(game.lot.world().size);
        for tx in 2..size - 2 {
            for ty in 2..size - 2 {
                if game
                    .lot
                    .buy_move(&mut cursor, [tx * 16 + 8, ty * 16 + 8], 1)
                    .expect("buy move")
                    && cursor.valid
                {
                    placed = Some((guid, cursor));
                    break 'items;
                }
            }
        }
        game.lot.buy_cancel(&cursor).expect("cancel");
    }
    let (guid, cursor) = placed.expect("a paid Buy object that fits somewhere on the lot");
    let price = cursor.price;
    assert!(price > 0);
    game.buy_cursor = Some(cursor);
    game.buy_in_house = true;
    game.take_sounds();
    let before = game.lot.world().budget.funds;
    let _ = game.commit_buy([0, 0]);
    game.lot.set_move_objects(false);
    assert!(game.buy_cursor().is_none());
    assert_eq!(game.lot.world().budget.funds, before - price);
    let played = names(&game.take_sounds());
    let place = played.iter().position(|n| n == crate::hud::OBJECT_PLACE);
    let money = played.iter().position(|n| n == crate::hud::BUY_MONEYBACK);
    assert!(place.is_some() && money.is_some(), "{played:?}");
    assert!(place < money, "{played:?}");
    assert!(!played.iter().any(|n| n == crate::hud::ERROR), "{played:?}");

    // Broke: arming the same item and entering the house view is silent and
    // keeps it armed without a preview.
    let all = game.lot.world().budget.funds;
    game.lot.add_funds(-all).expect("empty the funds");
    game.buy_selected = Some(guid);
    game.hud.buy_state.selected = Some(guid);
    game.buy_in_house = false;
    game.take_sounds();
    let _ = game.hover_buy([400, 250]);
    assert!(game.buy_cursor().is_none());
    assert_eq!(game.buy_selected(), Some(guid));
    assert_eq!(game.hud.buy_state.selected, Some(guid));
    assert!(names(&game.take_sounds()).is_empty());
}

/// Pressing the subcategory that is already selected does nothing
/// (`0x4cf4c4` and its twins return at once), so an armed item stays armed;
/// another subcategory still switches and disarms it.
#[test]
fn reselecting_the_current_buy_subcategory_keeps_the_armed_item() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.render();
    game.set_mode(Mode::Buy);
    if !game.hud.controls.expanded {
        game.toggle_panel();
    }
    game.render();
    let centre = |game: &Game, want: &Command| {
        game.hud
            .buy_layout()
            .widgets
            .iter()
            .find(|w| w.command.as_ref() == Some(want))
            .map(|w| [w.rect.x + w.rect.width / 2, w.rect.y + w.rect.height / 2])
    };
    let category = centre(&game, &Command::BuyCategory(0)).expect("a category button");
    let _ = game.press(category);
    game.render();
    let subs: Vec<usize> = game
        .hud
        .buy_layout()
        .widgets
        .iter()
        .filter_map(|w| match w.command {
            Some(Command::BuySubcategory(sub)) => Some(sub),
            _ => None,
        })
        .collect();
    let current = game.hud.buy_state.subcategory;
    let other = *subs
        .iter()
        .find(|&&s| s != current)
        .expect("a second subcategory button");
    let guid = 0x1234_5678;
    game.buy_selected = Some(guid);
    game.hud.buy_state.selected = Some(guid);
    let point = centre(&game, &Command::BuySubcategory(current)).expect("the current one");
    let _ = game.press(point);
    assert_eq!(game.buy_selected(), Some(guid));
    assert_eq!(game.hud.buy_state.selected, Some(guid));
    assert_eq!(game.hud.buy_state.subcategory, current);
    let point = centre(&game, &Command::BuySubcategory(other)).expect("its button");
    let _ = game.press(point);
    assert_eq!(game.hud.buy_state.subcategory, other);
    assert_eq!(game.buy_selected(), None);
    assert_eq!(game.hud.buy_state.selected, None);
    // Pressed again, the new subcategory is the current one: still a no-op.
    game.render();
    game.buy_selected = Some(guid);
    game.hud.buy_state.selected = Some(guid);
    let point = centre(&game, &Command::BuySubcategory(other)).expect("its button");
    let _ = game.press(point);
    assert_eq!(game.buy_selected(), Some(guid));
    assert_eq!(game.hud.buy_state.selected, Some(guid));
}

#[test]
fn build_ground_tools_refuse_level_two_and_fire_blocks_press_build() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.render();
    game.set_mode(Mode::Build);

    // Move camera to level 2: Terrain, Pool, and Water tools must refuse drags
    // and overlays (`0x490a5c`, `0x48f00d`, `0x497786`) and play the error cue.
    game.view.camera.level = 2;
    game.select_build_tool(BuildTool::Terrain);
    let _ = game.take_sounds();
    assert!(!game.hover_build([400, 220]));
    assert!(game.terrain_hover_overlay.is_none());
    let _ = game.press_build([400, 220]);
    assert!(game.build_drag.is_none());
    assert!(
        played(&mut game, crate::hud::ERROR),
        "Terrain tool on level 2 must play ERROR"
    );

    game.select_build_tool(BuildTool::Water);
    let _ = game.take_sounds();
    assert!(!game.hover_build([400, 220]));
    assert!(game.water_hover_overlay.is_none());
    let _ = game.press_build([400, 220]);
    assert!(game.build_drag.is_none());
    assert!(
        played(&mut game, crate::hud::ERROR),
        "Water/Pool tool on level 2 must play ERROR"
    );

    // Back on level 1: Terrain hover and drag work normally until a fire starts.
    game.view.camera.level = 1;
    game.select_build_tool(BuildTool::Terrain);
    assert!(game.hover_build([400, 220]));
    assert!(game.terrain_hover_overlay.is_some());

    // Inject an active fire: press_build must refuse starting any Build drag.
    let saved = game.save().expect("save");
    let mut world = saved.world().clone();
    world.fires.push(99);
    game.restore(saved.with_world(world)).expect("restore");
    game.hud.controls.mode = Mode::Build;
    game.hud.build_state.tool = Some(BuildTool::Wall);
    let _ = game.take_sounds();
    let _ = game.press_build([400, 220]);
    assert!(
        game.build_drag.is_none(),
        "active fire emergency must prevent starting a Build drag"
    );
    assert!(played(&mut game, crate::hud::ERROR));
}

#[test]
fn coop_build_commit_enforces_horizontal_walls_split_floors_and_shift_wallpaper() {
    use sims_net::Transport;

    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open host");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open peer");
    // Pre-build a 2x2 indoor cardinal room at [4,7]->[6,9] (8 interior faces)
    // and a diagonal wall on [4,11]->[5,12] on the host before starting co-op
    // so both peers inherit them in the initial co-op snapshot!
    let init_prices = host.hud.build_prices(&host.assets);
    let init_room = sims_vm::plan_wall_drag_with_catalog(
        host.lot.world(),
        Some(host.lot.catalog()),
        [4, 7],
        [6, 9],
        1,
        WallStyle::Standard,
        WallDragMode::RoomBox,
        &init_prices,
    );
    assert!(init_room.valid);
    assert!(host.lot.build_commit_wall(&init_room).unwrap());
    let init_diag = sims_vm::plan_wall_drag_with_catalog(
        host.lot.world(),
        Some(host.lot.catalog()),
        [4, 11],
        [5, 12],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &init_prices,
    );
    assert!(init_diag.valid);
    assert!(host.lot.build_commit_wall(&init_diag).unwrap());
    let mesh = sims_net::MemoryMesh::new(4301);
    let h_tx = mesh.add_node("mem://build-coop-host");
    let h_addr = h_tx.local_address().clone();
    let p_tx = mesh.add_node("mem://build-coop-peer");
    let manifest = sims_net::ManifestDigest([0x44; 32]);
    host.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(h_tx),
        manifest,
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: true,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start host");
    peer.coop_start_join_with_transport(
        crate::coop::CoopTransport::memory(p_tx),
        h_addr,
        manifest,
        "Peer",
    )
    .expect("start peer");
    for _ in 0..40 {
        let _ = mesh.step_n(4);
        let need_host_tick = peer.coop.session().is_none_or(|s| s.players.len() < 2);
        host.coop_pump(need_host_tick, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
        if host.coop.session().is_some_and(|s| s.players.len() == 2)
            && peer.coop.session().is_some_and(|s| s.players.len() == 2)
        {
            break;
        }
    }
    host.set_mode(Mode::Build);
    for _ in 0..10 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert_eq!(host.mode(), Mode::Build);

    // 1. Diagonal wall drag (`start_corner[1] != end_corner[1]`) must be refused
    //    cleanly instead of being misrouted as horizontal `PlaceWall` commands!
    let dummy_wall_plan = sims_vm::WallPlan {
        level: 1,
        wall_changes: vec![(0, [0; 14], [1; 14])],
        floor_changes: Vec::new(),
        net_cost: 70,
        valid: true,
        affordable: true,
        removed_objects: Vec::new(),
    };
    host.note = None;
    let _ = host.take_sounds();
    let _ = host.commit_build_coop(BuildDrag::Wall {
        start_corner: [4, 4],
        end_corner: [6, 6],
        style: WallStyle::Standard,
        mode: WallDragMode::Build,
        plan: Some(dummy_wall_plan.clone()),
    });
    assert!(
        host.note
            .as_deref()
            .is_some_and(|n| n.contains("horizontal wall")),
        "diagonal co-op wall drag must report unsupported note"
    );
    assert!(played(&mut host, crate::hud::ERROR));

    // RoomBox drag must also be refused cleanly.
    host.note = None;
    let _ = host.take_sounds();
    let _ = host.commit_build_coop(BuildDrag::Wall {
        start_corner: [4, 4],
        end_corner: [6, 4],
        style: WallStyle::Standard,
        mode: WallDragMode::RoomBox,
        plan: Some(dummy_wall_plan),
    });
    assert!(
        host.note
            .as_deref()
            .is_some_and(|n| n.contains("horizontal wall")),
        "RoomBox co-op wall drag must report unsupported note"
    );

    // 2. Split-diagonal floor edit (non-empty `wall_changes`) must report an error
    //    note rather than silently submitting 0 edits.
    host.note = None;
    let _ = host.take_sounds();
    let _ = host.commit_build_coop(BuildDrag::Floor {
        start_tile: [5, 5],
        end_tile: [5, 5],
        floor_id: 1,
        mode: FloorDragMode::Lay,
        split_half: Some(0),
        plan: Some(sims_vm::FloorPlan {
            level: 1,
            floor_changes: Vec::new(),
            wall_changes: vec![(5 * 64 + 5, [0; 14], [1; 14])],
            net_cost: 5,
            valid: true,
            affordable: true,
        }),
    });
    assert!(
        host.note
            .as_deref()
            .is_some_and(|n| n.contains("split diagonal")),
        "split diagonal co-op floor edit must report unsupported note"
    );
    assert!(played(&mut host, crate::hud::ERROR));

    // 3. Mixed cardinal + diagonal Shift wallpaper edit must be refused
    //    completely BEFORE sending any commands (no partial edit or success SFX).
    host.note = None;
    let _ = host.take_sounds();
    let _ = host.commit_build_coop(BuildDrag::Wallpaper {
        faces: vec![WallFace {
            tile: [5, 5],
            bit: sims_vm::WALL_NORTH,
            side: 0,
        }],
        pattern_id: 1,
        mode: WallpaperDragMode::RoomFillApply,
        plan: Some(sims_vm::WallpaperPlan {
            level: 1,
            wall_changes: vec![(5 * 64 + 5, [0; 14], [1; 14])],
            changed_faces: vec![
                WallFace {
                    tile: [5, 5],
                    bit: sims_vm::WALL_NORTH,
                    side: 0,
                },
                WallFace {
                    tile: [6, 5],
                    bit: sims_vm::WALL_ASCENDING,
                    side: 0,
                },
            ],
            net_cost: 20,
            valid: true,
            affordable: true,
        }),
    });
    assert!(
        host.note
            .as_deref()
            .is_some_and(|n| n.contains("diagonal walls")),
        "mixed cardinal+diagonal co-op Shift wallpaper must be refused before sending"
    );
    assert!(played(&mut host, crate::hud::ERROR));

    // 4. End-to-end co-op Shift room-fill wallpaper on a real indoor room
    //    (skipping fences & already-matching faces) must converge host & peer
    //    state and budget, AND horizontal wall drag skipping an already-present
    //    segment sends only the newly added segment!
    let prices = host.hud.build_prices(&host.assets);

    // Build segment [4,4]->[5,4], then drag [4,4]->[6,4] covering the existing
    // segment plus one new segment: only the 1 changed segment is sent/charged.
    let seg1 = sims_vm::plan_wall_drag_with_catalog(
        host.lot.world(),
        Some(host.lot.catalog()),
        [4, 4],
        [5, 4],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(seg1.valid);
    host.note = None;
    let _ = host.commit_build_coop(BuildDrag::Wall {
        start_corner: [4, 4],
        end_corner: [5, 4],
        style: WallStyle::Standard,
        mode: WallDragMode::Build,
        plan: Some(seg1),
    });
    assert!(host.note.is_none());
    for _ in 0..15 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    let funds_after_first_wall = host.lot.world().budget.funds;
    assert_eq!(peer.lot.world().budget.funds, funds_after_first_wall);
    let seg_overlap = sims_vm::plan_wall_drag_with_catalog(
        host.lot.world(),
        Some(host.lot.catalog()),
        [4, 4],
        [6, 4],
        1,
        WallStyle::Standard,
        WallDragMode::Build,
        &prices,
    );
    assert!(seg_overlap.valid);
    let overlap_cost = seg_overlap.net_cost;
    host.note = None;
    let _ = host.commit_build_coop(BuildDrag::Wall {
        start_corner: [4, 4],
        end_corner: [6, 4],
        style: WallStyle::Standard,
        mode: WallDragMode::Build,
        plan: Some(seg_overlap),
    });
    assert!(host.note.is_none());
    for _ in 0..15 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert_eq!(
        host.lot.world().budget.funds,
        funds_after_first_wall - overlap_cost
    );
    assert_eq!(
        peer.lot.world().budget.funds,
        funds_after_first_wall - overlap_cost
    );

    // Direct authoritative `BuyBuildEdit::SetFloorTile` on diagonal tile (4, 11)
    // must also be rejected by the receiver (no split-floor bypass over the wire).
    let flr_id = prices
        .floors
        .keys()
        .copied()
        .find(|&id| id != 0)
        .expect("open pack must define at least one floor");
    let funds_before_bad_flr = host.lot.world().budget.funds;
    host.coop
        .submit_command(sims_net::Command::BuyBuild(
            sims_net::BuyBuildEdit::SetFloorTile {
                x: 4,
                y: 11,
                level: 1,
                pattern: flr_id,
            },
        ))
        .expect("submit SetFloorTile probe");
    for _ in 0..15 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert_eq!(
        host.lot.world().budget.funds,
        funds_before_bad_flr,
        "authoritative SetFloorTile must refuse split-diagonal tile (4, 11)"
    );
    assert_eq!(peer.lot.world().budget.funds, funds_before_bad_flr);
    let diag_flr_off = (4 * 64 + 11) * 2;
    assert_eq!(
        u16::from_le_bytes([
            host.lot.world().arrays[&sims_sim::load::FLOORS[0]].data[diag_flr_off],
            host.lot.world().arrays[&sims_sim::load::FLOORS[0]].data[diag_flr_off + 1],
        ]),
        0,
        "authoritative SetFloorTile must not mutate diagonal tile floor"
    );

    // Shift room-fill wallpaper on the 2x2 indoor room at [4,7]->[6,9] (8 bare
    // interior cardinal faces) and verify both host & peer walls and budget converge!
    let wp_id = prices
        .walls
        .keys()
        .copied()
        .find(|&id| id != 0)
        .expect("open pack must define at least one wallpaper");
    let wp_price = prices.wall_price(wp_id);
    let shift_face = WallFace {
        tile: [4, 7],
        bit: sims_vm::WALL_NORTH,
        side: 0,
    };
    let shift_plan = sims_vm::plan_wallpaper_edit(
        host.lot.world(),
        &[shift_face],
        1,
        wp_id,
        WallpaperDragMode::RoomFillApply,
        &prices,
    );
    assert!(shift_plan.valid && shift_plan.affordable);
    assert_eq!(
        shift_plan.changed_faces.len(),
        8,
        "2x2 indoor room must expand to exactly 8 interior faces"
    );
    let funds_before_wp = host.lot.world().budget.funds;
    assert_eq!(peer.lot.world().budget.funds, funds_before_wp);
    let expected_faces = shift_plan.changed_faces.len() as i32;
    let check_face = shift_plan.changed_faces[0];
    host.note = None;
    let _ = host.commit_build_coop(BuildDrag::Wallpaper {
        faces: vec![shift_face],
        pattern_id: wp_id,
        mode: WallpaperDragMode::RoomFillApply,
        plan: Some(shift_plan),
    });
    assert!(
        host.note.is_none(),
        "unexpected co-op note: {:?}",
        host.note
    );
    for _ in 0..35 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    let expected_funds = funds_before_wp - expected_faces * wp_price;
    assert_eq!(
        host.lot.world().budget.funds,
        expected_funds,
        "host budget must reflect Shift room-fill wallpaper cost"
    );
    assert_eq!(
        peer.lot.world().budget.funds,
        expected_funds,
        "peer budget must converge with host after Shift room-fill wallpaper"
    );
    let pidx = match check_face.bit {
        sims_vm::WALL_WEST => 0usize,
        sims_vm::WALL_NORTH => 1,
        sims_vm::WALL_EAST => 2,
        sims_vm::WALL_SOUTH => 3,
        _ => unreachable!(),
    };
    let host_wall_cell = sims_sim::load::ExpandedWall::get(
        &host.lot.world().arrays[&sims_sim::load::WALLS[0]].data,
        host.lot.world().size as usize,
        usize::from(check_face.tile[0]),
        usize::from(check_face.tile[1]),
    );
    let peer_wall_cell = sims_sim::load::ExpandedWall::get(
        &peer.lot.world().arrays[&sims_sim::load::WALLS[0]].data,
        peer.lot.world().size as usize,
        usize::from(check_face.tile[0]),
        usize::from(check_face.tile[1]),
    );
    assert_eq!(host_wall_cell.patterns[pidx], wp_id);
    assert_eq!(peer_wall_cell.patterns[pidx], wp_id);

    // 5. Co-op floor edit touching a diagonal tile via `floor_changes` (even if
    //    `wall_changes` were empty) is refused before sending ANY commands, and
    //    queue backpressure refuses a whole batch atomically without a partial prefix!
    host.note = None;
    let _ = host.take_sounds();
    let funds_before_diag_floor = host.lot.world().budget.funds;
    let _ = host.commit_build_coop(BuildDrag::Floor {
        start_tile: [4, 11],
        end_tile: [5, 11],
        floor_id: flr_id,
        mode: FloorDragMode::RoomFillLay,
        split_half: None,
        plan: Some(sims_vm::FloorPlan {
            level: 1,
            floor_changes: vec![(4 * 64 + 11, 0, flr_id), (5 * 64 + 11, 0, flr_id)],
            wall_changes: Vec::new(),
            net_cost: 20,
            valid: true,
            affordable: true,
        }),
    });
    assert!(
        host.note
            .as_deref()
            .is_some_and(|n| n.contains("split diagonal")),
        "co-op floor edit touching diagonal tile must be refused cleanly"
    );
    assert!(played(&mut host, crate::hud::ERROR));
    for _ in 0..10 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert_eq!(host.lot.world().budget.funds, funds_before_diag_floor);
    assert_eq!(peer.lot.world().budget.funds, funds_before_diag_floor);

    // Backpressure: fill local host command queue leaving only 3 slots, then
    // attempt an 8-face Shift wallpaper fill -> must refuse atomically (0 new commands)!
    let headroom = host.coop.local_command_queue_headroom();
    assert!(headroom >= 8);
    for _ in 0..(headroom - 3) {
        host.coop
            .submit_command(sims_net::Command::SetPaused { paused: true })
            .expect("fill queue");
    }
    assert_eq!(host.coop.local_command_queue_headroom(), 3);
    let strip_plan = sims_vm::plan_wallpaper_edit(
        host.lot.world(),
        &[shift_face],
        1,
        0,
        WallpaperDragMode::RoomFillStrip,
        &prices,
    );
    assert!(strip_plan.valid && strip_plan.changed_faces.len() == 8);
    host.note = None;
    let _ = host.take_sounds();
    let _ = host.commit_build_coop(BuildDrag::Wallpaper {
        faces: vec![shift_face],
        pattern_id: 0,
        mode: WallpaperDragMode::RoomFillStrip,
        plan: Some(strip_plan),
    });
    assert!(
        host.note
            .as_deref()
            .is_some_and(|n| n.contains("queue busy")),
        "backpressure must refuse multi-command fill atomically, got {:?}",
        host.note
    );
    assert!(played(&mut host, crate::hud::ERROR));
    assert_eq!(
        host.coop.local_command_queue_headroom(),
        3,
        "refused batch must leave queue headroom untouched (zero partial prefix)"
    );
}

#[test]
fn coop_object_removed_and_session_ended_clear_transient_ui_state() {
    use sims_net::Transport;

    let pack = crate::open_pack::discover_open_pack_dir().expect("workspace open-pack/");
    let mut host = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("host open");
    let mut peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("peer open");
    host.resize([800, 600]);
    peer.resize([800, 600]);
    assert_eq!(host.run(1), 1);
    assert_eq!(peer.run(1), 1);

    let (lamp_id, lamp_guid, lamp_pos) = host
        .lot
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == 0x7F00_0040)
        .map(|(&id, o)| (id, o.guid, o.position))
        .expect("open-pack lamp");
    {
        let saved = host.lot.save().expect("save");
        let mut world = saved.world().clone();
        if let Some(o) = world.objects.get_mut(&lamp_id) {
            if o.data.len() <= 62 {
                o.data.resize(63, 0);
            }
            o.data[8] &= !0x20;
            o.data[43] |= 0x0a;
            o.data[62] = 0;
        }
        host.lot
            .restore(saved.with_world(world))
            .expect("restore deletable lamp");
    }

    let mesh = sims_net::MemoryMesh::new(9210);
    let h_tx = mesh.add_node("h");
    let h_addr = h_tx.local_address().clone();
    let p_tx = mesh.add_node("p");
    let manifest = sims_net::ManifestDigest([0x61; 32]);

    host.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(h_tx),
        manifest,
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            session_config: sims_net::SessionConfig {
                tick_delay: 1,
                ..sims_net::SessionConfig::default()
            },
            prime_tick_on_start: true,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start host");
    peer.coop_start_join_with_transport(
        crate::coop::CoopTransport::memory(p_tx),
        h_addr.clone(),
        manifest,
        "Peer",
    )
    .expect("start peer");

    for _ in 0..24 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
        if host.coop.session().unwrap().players.len() == 2
            && peer.coop.snapshot_restore_count() >= 1
        {
            break;
        }
    }

    // Enter Buy mode on both and stage a Hand Tool preview of the lamp on peer.
    host.set_mode(Mode::Buy);
    peer.set_mode(Mode::Buy);
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    peer.coop_buy_preview = Some(CoopBuyPreview {
        guid: lamp_guid,
        existing_object_id: Some(lamp_id),
        position: lamp_pos,
        facing: 0,
    });
    peer.buy_dragging = Some([400, 300]);
    peer.buy_in_house = true;

    // Host sells the lamp -> peer's deliver_lot_removals/object_removed clears
    // peer's held coop_buy_preview immediately.
    host.coop_submit_buy_build(sims_net::BuyBuildEdit::SellObject { object_id: lamp_id })
        .expect("sell lamp");
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert!(
        peer.coop_buy_preview.is_none(),
        "remote deletion of held object must clear peer's coop_buy_preview"
    );
    assert!(peer.buy_dragging.is_none());
    assert!(!peer.buy_in_house);

    // Stage transient co-op UI state on peer and verify the REAL network
    // `SessionEnded` event path (host disconnects before peer's retry succeeds
    // or closes session via Goodbye(SessionClosed)) clears EVERY transient
    // co-op UI field and detaches `peer.lot.coop()`.
    peer.coop_buy_preview = Some(CoopBuyPreview {
        guid: lamp_guid,
        existing_object_id: None,
        position: lamp_pos,
        facing: 0,
    });
    peer.submitted_coop_special_panel = Some((sims_net::DialogId(7), 3));
    peer.coop_last_submitted_mode = Some((sims_net::PlayerMode::Buy, sims_net::Tick(5)));
    peer.coop_overlay_buttons.leave_rect = Some(sims_ui::frame::Rect::new(0, 0, 40, 20));

    // Trigger a genuine network `SessionEnded` on a newly joining peer whose
    // host disconnects before `PlayerJoined` commits (hits `out.ended == true`
    // inside `coop_poll_with_replay`).
    let mut mid_peer = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("mid peer");
    mid_peer.resize([800, 600]);
    assert_eq!(mid_peer.run(1), 1);
    let mp_tx = mesh.add_node("mp");
    mid_peer
        .coop_start_join_with_transport(
            crate::coop::CoopTransport::memory(mp_tx),
            h_addr,
            manifest,
            "MidPeer",
        )
        .expect("start mid_peer join");
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        host.coop_poll();
        mid_peer.coop_poll();
        if mid_peer.coop_local_player_id().is_some() {
            break;
        }
    }
    assert!(mid_peer.coop_local_player_id().is_some());
    mid_peer.coop_buy_preview = Some(CoopBuyPreview {
        guid: lamp_guid,
        existing_object_id: None,
        position: lamp_pos,
        facing: 0,
    });
    mid_peer.submitted_coop_special_panel = Some((sims_net::DialogId(8), 2));
    mid_peer.coop_last_submitted_mode = Some((sims_net::PlayerMode::Buy, sims_net::Tick(6)));
    mid_peer.coop_overlay_buttons.leave_rect = Some(sims_ui::frame::Rect::new(0, 0, 40, 20));
    host.leave_coop();
    let mut saw_ended = false;
    for _ in 0..8 {
        let _ = mesh.step_n(4);
        let out = mid_peer.coop_poll();
        if out.ended {
            saw_ended = true;
            break;
        }
    }
    assert!(saw_ended, "mid-join peer must observe network SessionEnded");
    assert!(mid_peer.coop_buy_preview.is_none());
    assert!(mid_peer.submitted_coop_special_panel.is_none());
    assert!(mid_peer.coop_last_submitted_mode.is_none());
    assert!(mid_peer.coop_overlay_buttons.leave_rect.is_none());

    // Also verify fatal restage detach on an already-attached original `Game`:
    // when a failed/inactive controller is reinstalled back onto an attached
    // lot (`install_coop_controller`), `lot.coop()` MUST be detached and all
    // transient co-op UI state cleared.
    assert!(peer.lot.coop().is_some());
    let mut detached_ctrl = peer.take_coop_controller();
    let mut dummy_lot = Game::open_open_pack(&pack, &[], true, Frames::default())
        .expect("dummy")
        .lot;
    detached_ctrl.fail_pending_restage(&mut dummy_lot, "simulated fatal candidate error".into());
    peer.install_coop_controller(detached_ctrl, false);
    assert!(
        peer.lot.coop().is_none(),
        "installing a failed controller back onto an attached lot must detach Lot::coop"
    );
    assert!(peer.coop_buy_preview.is_none());
    assert!(peer.submitted_coop_special_panel.is_none());
    assert!(peer.coop_last_submitted_mode.is_none());
    assert!(peer.coop_overlay_buttons.leave_rect.is_none());
}

#[test]
fn hud_read_dialog_with_character_names_formats_same_tick_creation_without_mutating_faces() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");

    // Pick an existing caller object and a code owner file containing STR# 301.
    let mut world = game.lot.world().clone();
    let (code_owner_guid, str_id, raw_template) = game
        .assets
        .catalog()
        .by_guid
        .iter()
        .find_map(|(&guid, &idx)| {
            let obj = &game.assets.catalog().objects[idx];
            let res = game.assets.index().resources.get(obj.resource)?;
            let iff = sims_formats::iff::Iff::parse(res.read().ok()?).ok()?;
            let chunk = iff.get(b"STR#", sims_ui::dialog::STRINGS)?;
            let table = sims_formats::strings::StringTable::parse_chunk(
                iff.data(chunk),
                iff.resource_flags(chunk),
            )
            .ok()?;
            table
                .entries
                .iter()
                .enumerate()
                .find(|(_, e)| e.language == 1 && !e.text.is_empty())
                .map(|(i, e)| (guid, (i + 1) as u8, e.text.clone()))
        })
        .expect("open-pack must have at least one STR# 301 entry");
    let template_guid = world
        .objects
        .values()
        .find(|o| o.person.is_some())
        .map(|o| o.guid)
        .expect("open-pack lot has a person");
    const MADE_GUID: u32 = 0x3300_7777;
    const CALLER_ID: u16 = 777;
    let type_slot: u16 = 9998;
    world.types.insert(type_slot, code_owner_guid);
    world.characters.made.insert(
        MADE_GUID,
        sims_sim::characters::Character {
            template: template_guid,
            file: 1,
            strings: Default::default(),
        },
    );
    let mut caller = world
        .objects
        .values()
        .find(|o| o.person.is_some())
        .unwrap()
        .clone();
    caller.id = CALLER_ID;
    caller.guid = MADE_GUID;
    caller.stack.push(sims_formats::saved_objects::Frame {
        stack_object: CALLER_ID as i16,
        tree: 4096,
        node: 0,
        parameters: Default::default(),
        locals: Vec::new().into(),
        primitive_state: 0,
        code_owner_type: type_slot as i16,
    });
    world.objects.insert(CALLER_ID, caller);
    world.dialogs.records.push(sims_sim::Dialog {
        caller: CALLER_ID,
        // operands[6] == 0 -> title falls back to caller's display name (`MADE_GUID`).
        operands: [0, 0, str_id, 0, 0, 0, 0, 1 << 1],
        status: 0,
    });

    let mut asking_names = std::collections::BTreeMap::new();
    asking_names.insert(MADE_GUID, "Birch".to_owned());

    assert!(
        game.hud.portrait_name(MADE_GUID).is_none(),
        "speculative character name must not be in HUD faces beforehand"
    );
    game.hud
        .read_dialog_with_character_names(&world, &game.assets, &asking_names);
    let shown = game
        .hud
        .active_message()
        .expect("Hud must display modal dialog");
    assert_eq!(
        shown.title, "Birch",
        "title fallback must use same-tick Asking.character_names"
    );
    assert!(
        !raw_template.is_empty() && !shown.text.is_empty(),
        "dialog body must render"
    );
    assert!(
        game.hud.portrait_name(MADE_GUID).is_none(),
        "reading an Asking dialog must not pollute committed HUD faces"
    );

    // Co-op modal open sequence on a kind-3 text prompt: `read_dialog` first
    // caches the message before `Asking.character_names` is passed on the next
    // draw, and the player may already have typed a reply into `Message::entry`.
    // The subsequent `read_dialog_with_character_names` must re-format the
    // same-key title in place while preserving the player's typed entry!
    let mut prompt_world = world.clone();
    prompt_world.dialogs.records[0].operands[5] = 3; // kind 3 text prompt
    game.hud.clear_vm_dialog();
    game.hud.read_dialog(&prompt_world, &game.assets);
    let pre_title = game
        .hud
        .active_message()
        .expect("pre-name modal dialog")
        .title
        .clone();
    assert_ne!(pre_title, "Birch");
    assert!(game.hud.type_dialog_char('Z'));
    assert_eq!(
        game.hud.active_message().and_then(|m| m.entry.as_deref()),
        Some("Z"),
        "typing into kind-3 prompt replaces initial selection"
    );
    game.hud
        .read_dialog_with_character_names(&prompt_world, &game.assets, &asking_names);
    let refreshed = game.hud.active_message().expect("refreshed modal");
    assert_eq!(
        refreshed.title, "Birch",
        "same-key modal must refresh when Asking.character_names arrives"
    );
    assert_eq!(
        refreshed.entry.as_deref(),
        Some("Z"),
        "same-key modal refresh must preserve the player's typed entry"
    );

    // Co-op non-modal capture before `sync_character_names`:
    // (a) When the caller is still in the exact same stack frame, syncing names refreshes it.
    game.hud.clear_vm_dialog();
    game.hud.forget_non_modal_text();
    let mut non_modal_world = world.clone();
    non_modal_world.dialogs.records = vec![sims_sim::Dialog {
        caller: CALLER_ID,
        operands: [0, 0, str_id, 0, 0, 0, 0, 0x80 | (1 << 1)],
        status: 1,
    }];
    game.hud
        .read_non_modal_shown(&non_modal_world, &game.assets, &[CALLER_ID]);
    assert_ne!(
        game.hud.active_message().expect("pre-sync non-modal").title,
        "Birch"
    );
    game.hud.sync_character_names(&asking_names);
    game.hud.read_shown_dialogs(&non_modal_world, &game.assets);
    assert_eq!(
        game.hud
            .active_message()
            .expect("post-sync non-modal")
            .title,
        "Birch",
        "non-modal dialog must refresh once committed character names sync in the same frame"
    );
    // (b) When the caller has already exited into a different frame (e.g. an
    //     informing dialog moved on), a later name sync must RETAIN the captured
    //     message instead of re-reading from the unrelated parent/later frame.
    let captured_title = game
        .hud
        .active_message()
        .expect("captured non-modal")
        .title
        .clone();
    let mut moved_frame_world = non_modal_world.clone();
    moved_frame_world
        .objects
        .get_mut(&CALLER_ID)
        .unwrap()
        .stack
        .last_mut()
        .unwrap()
        .node = 99;
    let mut renamed_map = std::collections::BTreeMap::new();
    renamed_map.insert(MADE_GUID, "Maple".to_owned());
    game.hud.sync_character_names(&renamed_map);
    game.hud
        .read_shown_dialogs(&moved_frame_world, &game.assets);
    assert_eq!(
        game.hud
            .active_message()
            .expect("retained non-modal after frame change")
            .title,
        captured_title,
        "non-modal refresh must not re-read from a different stack frame"
    );
    // World replacement (snapshot restore) with empty character_names drops stale names.
    game.hud
        .sync_character_names(&std::collections::BTreeMap::new());
    assert!(
        game.hud.portrait_name(MADE_GUID).is_none(),
        "syncing a smaller character_names map must drop removed runtime names"
    );
}

#[test]
fn cheat_console_partial_chains_repeat_args_sequential_order_paste_and_coop_fence() {
    use crate::game::{CoopStartOptions, CoopTransport};
    use sims_net::{ManifestDigest, MemoryMesh, SessionConfig};
    use sims_ui::cheat_console::{CheatCommand, CheatParseError, FeedbackKind};

    let pack = crate::open_pack::discover_open_pack_dir().expect("discover open-pack");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open game");
    game.resize([800, 600]);
    game.use_local_clipboard();

    assert!(game.toggle_cheat_console());
    assert!(game.cheat_console_open());

    // 1. Sequential ordering: `rosebud; map_edit on; rosebud` awards the first
    //    `rosebud` BEFORE entering edit-budget mode, and skips the second.
    let start_funds = game.lot().world().budget.funds;
    assert!(game.cheat_console_paste(Some("rosebud; map_edit on; rosebud")));
    let cmds = game.cheat_console_submit().expect("chain parses");
    assert_eq!(cmds.len(), 3);
    assert_eq!(
        game.lot().world().budget.funds,
        start_funds + 1_000,
        "first rosebud executes before map_edit on, second sees edit-budget mode"
    );
    assert!(game.cheat_map_edit());

    // 2. `! <args>` re-invokes the previous command's verb (`map_edit off`).
    assert!(game.cheat_console_paste(Some("map_edit on; ! off")));
    let cmds = game.cheat_console_submit().expect("! off parses");
    assert_eq!(
        cmds,
        vec![CheatCommand::MapEdit(true), CheatCommand::MapEdit(false)]
    );
    assert!(!game.cheat_map_edit());

    // 3. Partial chain execution (`0x5e65ba..0x5e695a`): `rosebud;!;invalid_tok`
    //    still awards §2,000 from the valid prefix, preserves input, and sets Error.
    let before_partial = game.lot().world().budget.funds;
    assert!(game.cheat_console_paste(Some("rosebud;!;invalid_tok")));
    let err = game
        .cheat_console_submit()
        .expect_err("trailing unknown token returns error");
    assert_eq!(err, CheatParseError::UnknownCommand("invalid_tok".into()));
    assert_eq!(
        game.lot().world().budget.funds,
        before_partial + 2_000,
        "valid prefix commands must execute before mid-chain error"
    );
    assert_eq!(game.cheat_console().input(), "rosebud;!;invalid_tok");
    assert_eq!(
        game.cheat_console().feedback().map(|f| f.kind),
        Some(FeedbackKind::Error)
    );

    // 3b. Whitespace-only middle segment (`0x5e66b3`) stops after the first command.
    while game.cheat_console_backspace() {}
    let before_ws = game.lot().world().budget.funds;
    assert!(game.cheat_console_paste(Some("rosebud; ;rosebud")));
    let ws_err = game
        .cheat_console_submit()
        .expect_err("whitespace-only segment must error");
    assert_eq!(ws_err, CheatParseError::Empty);
    assert_eq!(
        game.lot().world().budget.funds,
        before_ws + 1_000,
        "only the command before the whitespace-only segment executes"
    );

    // 3c. Per-command fund clamping (`0x5e67f4`): at the 327_679_999 balance cap,
    //     `AddFunds(1000)` followed by `AddFunds(-1000)` must clamp first and
    //     leave funds 1,000 below the cap (327_678_999), not coalesced to 0.
    let _ = game.mutate_world_via_saved(|w| {
        w.set_funds(327_679_999).expect("set max cheat funds");
    });
    game.execute_cheat_commands(&[
        CheatCommand::AddFunds(1_000),
        CheatCommand::AddFunds(-1_000),
    ]);
    assert_eq!(
        game.lot().world().budget.funds,
        327_678_999,
        "adjacent AddFunds commands must execute and clamp individually"
    );

    // 3d. Runtime execution failure stops repeat-state advancement, preserves
    //     input, and is NOT overwritten by a later parse error (`0x5e67f4..0x5e6805`).
    //     Trigger `OrderError::Asking` on `set_hour` by opening a blocking dialog.
    let caller_id = *game.lot().world().objects.keys().next().expect("an object");
    let _ = game.mutate_world_via_saved(|w| {
        w.dialogs.records.push(sims_sim::Dialog {
            caller: caller_id,
            operands: [0, 0, 2, 0, 0, 1, 0, 0],
            status: 0,
        });
    });
    let _ = game.run(1);
    assert!(
        game.lot().asking().is_some(),
        "blocking dialog must be asking"
    );
    while game.cheat_console_backspace() {}
    assert!(game.cheat_console_paste(Some("move_objects on; set_hour 12; bad_tail")));
    let succeeded = game
        .cheat_console_submit()
        .expect("runtime execution error returns executed prefix");
    assert_eq!(succeeded, vec![CheatCommand::MoveObjects(true)]);
    assert_eq!(
        game.cheat_console().input(),
        "move_objects on; set_hour 12; bad_tail",
        "runtime execution failure must preserve input"
    );
    let fb = game.cheat_console().feedback().expect("error feedback");
    assert_eq!(fb.kind, FeedbackKind::Error);
    assert!(
        fb.message.contains("Cheat failed:"),
        "execution error must not be overwritten by later parse error: {}",
        fb.message
    );
    // Repeat `!` must reuse `move_objects` (last succeeded), NOT `set_hour` (failed)!
    while game.cheat_console_backspace() {}
    assert!(game.cheat_console_paste(Some("! off")));
    let rep = game
        .cheat_console_submit()
        .expect("! off reuses last succeeded verb move_objects");
    assert_eq!(rep, vec![CheatCommand::MoveObjects(false)]);
    assert!(!game.cheat_move_objects());
    // `sim_speed` failure while a dialog is pending must also halt execution,
    // preserve input, and NOT overwrite repeat state (`0x5e67f4`).
    assert!(game.cheat_console_paste(Some("sim_speed 800")));
    let speed_succ = game
        .cheat_console_submit()
        .expect("failed sim_speed returns empty executed prefix");
    assert!(speed_succ.is_empty());
    assert_eq!(game.cheat_console().input(), "sim_speed 800");
    assert_eq!(
        game.cheat_console().feedback().map(|f| f.kind),
        Some(FeedbackKind::Error)
    );
    // Repeat state must still be `move_objects` (failed `sim_speed` did not replace it).
    while game.cheat_console_backspace() {}
    assert!(game.cheat_console_paste(Some("! on")));
    assert_eq!(
        game.cheat_console_submit(),
        Ok(vec![CheatCommand::MoveObjects(true)])
    );
    // Dismiss the injected blocking dialog before co-op start.
    game.answer(caller_id, 0);
    let _ = game.run(1);

    // 4. Co-op fencing: starting co-op closes an open cheat console, blocks
    //    re-opening, and blocks submission without mutating history/input.
    let mesh = MemoryMesh::new(901);
    let host_tx = mesh.add_node("mem://cheat-coop-host");
    game.coop_start_host_with_transport(
        CoopTransport::memory(host_tx),
        ManifestDigest([0x55; 32]),
        CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: false,
            session_config: SessionConfig::default(),
            ..CoopStartOptions::default()
        },
    )
    .expect("host start");
    let _ = game.coop_poll();
    assert!(
        !game.cheat_console_open(),
        "starting co-op must close an open cheat console"
    );
    assert!(
        !game.toggle_cheat_console(),
        "toggle_cheat_console must refuse to open during co-op"
    );
    assert!(!game.cheat_console_open());

    // Force-open internally to confirm `cheat_console_submit` rejects before
    // mutating history or input.
    game.hud.cheat_console.open();
    assert!(game.cheat_console_paste(Some("rosebud;!;invalid_tok")));
    let history_before = game.cheat_console().history().to_vec();
    let funds_before_coop = game.lot().world().budget.funds;
    let res = game
        .cheat_console_submit()
        .expect("coop submit returns empty ok");
    assert!(res.is_empty());
    assert_eq!(game.lot().world().budget.funds, funds_before_coop);
    assert_eq!(game.cheat_console().history(), history_before.as_slice());
    assert_eq!(game.cheat_console().input(), "rosebud;!;invalid_tok");
    game.leave_coop();
}

#[test]
fn phonebook_keyboard_wheel_mutual_friends_and_state_preserving_retry() {
    use sims_sim::neighbors::{FAMILY, KIND, Neighbor, Row};
    use sims_ui::phonebook::{PhoneBookCommand, PhoneBookEntry, PhoneBookSnapshot};

    let pack = crate::open_pack::discover_open_pack_dir().expect("discover open-pack");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open game");
    game.resize([800, 600]);

    // 1. Verify mutual friendship threshold parity in `build_phonebook_snapshot`:
    //    a one-way high score (caller likes target >= 50, target < 50) must NOT
    //    mark `is_friend`, whereas mutual scores >= threshold DO mark `is_friend`.
    let mut world = game.lot().world().clone();
    let person_guid = world
        .objects
        .values()
        .find(|o| o.person.is_some())
        .map(|o| o.guid)
        .expect("person guid");
    let make_neighbor = |id: i16, family: i16, rels: Vec<Row>| -> Neighbor {
        let mut data = vec![0i16; 88];
        data[FAMILY] = family;
        data[KIND] = 0;
        Neighbor {
            id,
            guid: person_guid,
            revision: 0,
            friends: 0,
            stale: false,
            data,
            relationships: rels,
        }
    };
    world.families = vec![
        sims_sim::neighbors::Family {
            id: 1,
            house: 1,
            members: vec![person_guid],
            friends: 0,
            stale: false,
        },
        sims_sim::neighbors::Family {
            id: 2,
            house: 2,
            members: vec![person_guid],
            friends: 0,
            stale: false,
        },
    ]
    .into();
    world.neighbors.slots = vec![
        Some(make_neighbor(
            1,
            1,
            vec![
                Row {
                    target: 2,
                    values: vec![80, 80],
                },
                Row {
                    target: 3,
                    values: vec![80, 80],
                },
            ],
        )),
        Some(make_neighbor(
            2,
            2,
            vec![Row {
                target: 1,
                values: vec![10, 10], // one-way: NOT mutual friend
            }],
        )),
        Some(make_neighbor(
            3,
            2,
            vec![Row {
                target: 1,
                values: vec![80, 80], // mutual friend!
            }],
        )),
    ];
    let snap = game.build_phonebook_snapshot(&world, 1);
    assert_eq!(snap.entries.len(), 2);
    assert_eq!(snap.entries[0].neighbor_id, 2);
    assert!(
        !snap.entries[0].is_friend,
        "one-way high relationship must not be marked as a friend"
    );
    assert_eq!(snap.entries[1].neighbor_id, 3);
    assert!(
        snap.entries[1].is_friend,
        "mutual high relationship must be marked as a friend"
    );

    // 2. Relative keyboard navigation (`0x522679` step 10, `0x5f5bf7`) on a
    //    12-entry phonebook (8 per page at 800x600).
    let entries: Vec<PhoneBookEntry> = (0..12)
        .map(|i| PhoneBookEntry {
            neighbor_id: 20 + i as i16,
            name: format!("Contact {i}"),
            daily: 10,
            lifetime: 10,
            portrait: None,
            is_friend: false,
        })
        .collect();
    game.phonebook_snapshot = Some(PhoneBookSnapshot {
        title: "Call".into(),
        caller_name: Some("Tester".into()),
        entries,
        cancel_label: "Cancel".into(),
        prev_label: "<".into(),
        next_label: ">".into(),
        empty_message: "None".into(),
    });
    game.phonebook_dialog.open();
    assert!(game.phonebook_open());
    assert_eq!(game.phonebook_dialog().selected_index(), Some(0));
    assert!(game.phonebook_select_next());
    assert_eq!(game.phonebook_dialog().selected_index(), Some(1));
    // PageDown from 1 moves by native step +10 -> 11 (page 1).
    assert!(game.phonebook_page_down());
    assert_eq!(game.phonebook_dialog().page(), 1);
    assert_eq!(game.phonebook_dialog().selected_index(), Some(11));
    // PageUp from 11 moves by native step -10 -> 1 (page 0).
    assert!(game.phonebook_page_up());
    assert_eq!(game.phonebook_dialog().page(), 0);
    assert_eq!(game.phonebook_dialog().selected_index(), Some(1));
    // PageUp from 1 clamps to 0.
    assert!(game.phonebook_page_up());
    assert_eq!(game.phonebook_dialog().selected_index(), Some(0));
    // End jumps to 11 (page 1), Home returns to 0 (page 0).
    assert!(game.phonebook_end());
    assert_eq!(game.phonebook_dialog().selected_index(), Some(11));
    assert_eq!(game.phonebook_dialog().page(), 1);
    assert!(game.phonebook_home());
    assert_eq!(game.phonebook_dialog().selected_index(), Some(0));
    assert_eq!(game.phonebook_dialog().page(), 0);

    // 3. Stale-request cleanup closes Phonebook cleanly when no VM panel waits,
    //    while `reopen_preserving_state` preserves page & selection across retries.
    game.phonebook_dialog.open();
    assert!(game.phonebook_end());
    assert_eq!(game.phonebook_dialog().page(), 1);
    assert_eq!(game.phonebook_dialog().selected_index(), Some(11));
    let _ = game.phonebook_dialog.escape();
    assert!(!game.phonebook_open());
    game.phonebook_dialog.reopen_preserving_state();
    assert!(game.phonebook_open());
    assert_eq!(game.phonebook_dialog().page(), 1);
    assert_eq!(game.phonebook_dialog().selected_index(), Some(11));
    game.active_special_panel = Some(ActiveSpecialPanel {
        tick: 1,
        request: SpecialPanelRequest::CallNeighbor { caller_neighbor: 1 },
        coop_dialog_id: None,
        responses: std::collections::BTreeMap::new(),
        preview_targets: std::collections::BTreeMap::new(),
        preview: false,
    });
    let _ = game.execute_phonebook_command(PhoneBookCommand::Cancel);
    assert!(!game.phonebook_open());
}

#[test]
fn help_dialog_guards_active_drag_and_book_syncs_modal_state() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("discover open-pack");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open game");
    game.resize([800, 600]);

    // Help dialog refuses to open while a Buy drag holds the pointer.
    game.buy_dragging = Some([10, 10]);
    let out = game.open_help();
    assert!(!out.redraw);
    assert!(game.help_dialog().is_none());
    game.buy_dragging = None;

    // Opening Help works normally once the drag ends, and closing restarts pacer.
    let out = game.open_help();
    assert!(out.redraw);
    assert!(game.help_dialog().is_some());
    assert!(game.external_modal_active());
    let out = game.close_help();
    assert!(out.redraw);
    assert!(game.help_dialog().is_none());
    assert!(!game.external_modal_active());

    // Reference book syncs `external_modal_active` and hides `book_snapshot` once closed.
    game.open_reference_book(None, false);
    assert!(game.book_open());
    assert!(game.book_snapshot().is_some());
    assert!(game.external_modal_active());
    let _ = game.book_close();
    assert!(!game.book_open());
    assert!(game.book_snapshot().is_none());
    assert!(!game.external_modal_active());
}
