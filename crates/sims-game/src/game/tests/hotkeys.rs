//! Hotkeys across modes: speed, follow, paging, escape, rotation, camera, buy and build.

use super::*;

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
    //    The sounds go by the pause this player expects, before the
    //    commands commit (the panel's `+0x40`, 0x4939c0), and only this
    //    player hears them.
    let speed_sounds = |game: &mut Game| -> Vec<String> {
        game.take_sounds()
            .into_iter()
            .filter_map(|sound| match sound {
                sims_vm::SoundEvent::Play { name, .. } if name.starts_with("UI_speed_") => {
                    Some(name)
                }
                _ => None,
            })
            .collect()
    };
    //    The session starts at speed 0, which the panel takes for the
    //    pause (`0x53b7f5`), so Normal is committed first.
    host.set_speed(Speed::Normal);
    for _ in 0..10 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
    assert_eq!(host.lot.world().speed(), pace::level(Speed::Normal));
    let _ = speed_sounds(&mut host);
    let _ = speed_sounds(&mut peer);
    host.toggle_pause();
    assert!(host.coop.expected_explicit_pause());
    assert_eq!(speed_sounds(&mut host), ["UI_speed_1toP"]);
    host.set_speed(Speed::Fast);
    assert!(!host.coop.expected_explicit_pause());
    assert_eq!(speed_sounds(&mut host), ["UI_speed_Pto2"]);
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
    assert_eq!(speed_sounds(&mut peer), Vec::<String>::new());
    let _ = speed_sounds(&mut host);
    host.set_speed(Speed::Fast);
    assert_eq!(speed_sounds(&mut host), Vec::<String>::new());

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
    let _ = game.commit_buy([0, 0], [0, 0]);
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
/// (`0x4cf4c4` and its twins return at once), so an armed item stays armed,
/// as does a disabled one (it errors, `0x5e4484`); another subcategory
/// still switches and disarms it.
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
    let widget = |game: &Game, want: &Command| {
        game.hud
            .buy_layout()
            .widgets
            .iter()
            .find(|w| w.command.as_ref() == Some(want))
            .map(|w| {
                let enabled = !matches!(
                    w.kind,
                    sims_ui::buy::BuyWidgetKind::Button { enabled: false, .. }
                );
                (
                    [w.rect.x + w.rect.width / 2, w.rect.y + w.rect.height / 2],
                    enabled,
                )
            })
    };
    let centre = |game: &Game, want: &Command| widget(game, want).map(|(point, _)| point);
    let category = centre(&game, &Command::BuyCategory(0)).expect("a category button");
    let _ = game.press(category);
    game.render();
    // The open pack's definitions set no function subsort, so the
    // availability matrices (`0x5050e4`, read by `0x506765`) leave the last
    // subcategory button, which reads none, the one enabled.
    let current = 7;
    if game.hud.buy_state.subcategory != current {
        let point = centre(&game, &Command::BuySubcategory(current)).expect("the last one");
        let _ = game.press(point);
        game.render();
    }
    assert_eq!(game.hud.buy_state.subcategory, current);
    let other = (0..current)
        .find(|&sub| widget(&game, &Command::BuySubcategory(sub)).is_some_and(|(_, on)| !on))
        .expect("a disabled subcategory button");
    let guid = 0x1234_5678;
    game.buy_selected = Some(guid);
    game.hud.buy_state.selected = Some(guid);
    let point = centre(&game, &Command::BuySubcategory(current)).expect("the current one");
    let _ = game.press(point);
    assert_eq!(game.buy_selected(), Some(guid));
    assert_eq!(game.hud.buy_state.selected, Some(guid));
    assert_eq!(game.hud.buy_state.subcategory, current);
    let point = centre(&game, &Command::BuySubcategory(other)).expect("its button");
    let _ = game.take_sounds();
    let _ = game.press(point);
    assert!(
        game.take_sounds()
            .iter()
            .any(|s| matches!(s, SoundEvent::Play { name, .. } if name == crate::hud::ERROR))
    );
    assert_eq!(game.buy_selected(), Some(guid));
    assert_eq!(game.hud.buy_state.selected, Some(guid));
    assert_eq!(game.hud.buy_state.subcategory, current);
    // Another subcategory, as an enabled button's press hands it on
    // (`Hud::press`), switches and disarms.
    assert!(game.hud.buy_state.apply(&Command::BuySubcategory(other)));
    let _ = game.command(Command::BuySubcategory(other), None);
    assert_eq!(game.hud.buy_state.subcategory, other);
    assert_eq!(game.buy_selected(), None);
    assert_eq!(game.hud.buy_state.selected, None);
}

#[test]
fn build_ground_tools_refuse_level_two_and_fire_blocks_press_build() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    let _ = game.render();
    game.set_mode(Mode::Build);

    // Move camera to level 2: Terrain, Pool, and Water tools must refuse drags
    // and overlays (`0x490a5c`, `0x48f00d`, `0x497786`). Terrain plays the
    // error cue; Pool and Water show message `0x1f` with no sound
    // (`0x48f017..0x48f28f`, `0x497790..0x497a08`).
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
        !played(&mut game, crate::hud::ERROR),
        "Water/Pool tool on level 2 is silent"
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
