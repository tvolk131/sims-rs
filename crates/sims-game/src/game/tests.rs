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
        temps: Vec::new(),
        data: Vec::new(),
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: 0,
        relationships: Vec::new(),
        slots: Vec::new(),
        dynamic_sprites: Vec::new(),
        multipart: parent.map(|p| sims_formats::saved_objects::Multipart {
            offset: [0; 3],
            group: [0; 3],
            parent: p,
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

    game.sync_after_coop_snapshot_restore();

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
fn censor_precheck_detects_animator_backed_person_absent_from_world_people() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open");
    let _ = game.run(1);
    let mut world = game.lot.world().clone();
    let person_id = *world
        .animators
        .keys()
        .next()
        .expect("open-pack lot has an animated person");
    // Simulate a restored world where the animated person is in `world.animators`
    // and `world.objects` (with censor word `data[30] != 0`), but missing from
    // `world.people`.
    world.people.retain(|&id| id != person_id);
    let obj = world.objects.get_mut(&person_id).expect("person object");
    let person = obj.person.as_mut().expect("person component");
    if person.data.len() <= 30 {
        person.data.resize(31, 0);
    }
    person.data[30] = 1;
    assert!(
        super::drawing::any_censored_person(&world),
        "censor precheck must inspect world.animators even when world.people omits the person"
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
        world_hash: game.lot.coop_world_hash(),
        state_fingerprint: game
            .lot
            .coop_state_fingerprint(game.coop.session().unwrap()),
    };
    game.apply_coop_batch_side_effects(&report);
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
        world_hash: game.lot.coop_world_hash(),
        state_fingerprint: game
            .lot
            .coop_state_fingerprint(game.coop.session().unwrap()),
    };
    game.apply_coop_batch_side_effects(&empty_fire_report);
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
    peer.sync_after_coop_snapshot_restore();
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
    peer_q.sync_after_coop_snapshot_restore();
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
    peer_q.sync_after_coop_snapshot_restore();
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
