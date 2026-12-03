//! Right drags, button chords, cursor exits and modal reconciliation on a host app.

use super::*;

fn find_two_host_objects(game: &mut Game) -> ((u16, [i32; 2]), (u16, [i32; 2])) {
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
                .lot()
                .world()
                .objects
                .get(&id)
                .is_none_or(|o| o.person.is_some())
            {
                continue;
            }
            game.hover(pt);
            if game.listed().map(|(_, o)| o) == Some(id) {
                game.render();
                if game.pointed_objects().contains(&id) {
                    found.push((id, pt));
                    if found.len() == 2 {
                        return (found[0], found[1]);
                    }
                }
            }
        }
    }
    panic!(
        "expected at least two interactive non-person objects on the lot, found {}",
        found.len()
    );
}

fn pt_pos(pt: [i32; 2]) -> PhysicalPosition<f64> {
    PhysicalPosition::new(f64::from(pt[0]), f64::from(pt[1]))
}

#[test]
fn host_standalone_right_drag_release_before_render_and_panel_release() {
    let (mut app, size) = open_pack_standalone_app();
    let ((obj_a, pt_a), (obj_b, pt_b)) =
        find_two_host_objects(app.session.game_mut().expect("lot"));

    // Move onto object A and render so object A is listed & highlighted.
    app.handle_cursor_moved(pt_pos(pt_a), Some(size));
    app.session.render();
    assert_eq!(
        app.session.game().unwrap().listed().map(|(_, o)| o),
        Some(obj_a)
    );
    assert!(
        app.session
            .game()
            .unwrap()
            .pointed_objects()
            .contains(&obj_a)
    );

    // Right-down starts drag, clears listing/highlight, and pans object B under release point.
    assert!(!app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size)));
    assert!(app.drag.is_some());
    assert!(app.session.game().unwrap().camera_dragging());
    assert_eq!(app.session.game().unwrap().listed(), None);

    // Pan by delta so object B slides under `pt_b + delta == pt_a`... Wait:
    // Moving the cursor from `pt_a` to `pt_release` scrolls by `(dx, dy) = pt_release - pt_a`.
    // Choose `pt_release = [pt_a[0] + (pt_a[0] - pt_b[0]), pt_a[1] + (pt_a[1] - pt_b[1])]`
    // when in bounds, or start from `pt_b` and drag to `pt_a` so object B moves right to `pt_a`!
    let _ = app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size));
    app.session.render();

    // Start drag at `pt_b` (on object B), drag to `pt_a` (dx = pt_a - pt_b), so object B
    // stays right under the moving cursor while the world slides under `pt_b`!
    app.handle_cursor_moved(pt_pos(pt_b), Some(size));
    app.session.render();
    assert_eq!(
        app.session.game().unwrap().listed().map(|(_, o)| o),
        Some(obj_b)
    );

    assert!(!app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size)));
    let origin_before = app.session.game().unwrap().camera_origin();
    app.handle_cursor_moved(pt_pos(pt_a), Some(size));
    assert_ne!(
        app.session.game().unwrap().camera_origin(),
        origin_before,
        "dragging inside the window must pan the camera"
    );
    // Release BEFORE rendering the panned frame: must NOT list stale object A!
    assert!(!app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size)));
    assert!(app.drag.is_none());
    assert!(!app.session.game().unwrap().camera_dragging());
    assert_eq!(
        app.session.game().unwrap().listed(),
        None,
        "right-release before redraw must not run check trees on stale hit buffers"
    );
    app.session.render();
    assert_eq!(
        app.session.game().unwrap().listed().map(|(_, o)| o),
        Some(obj_b),
        "after redrawing the panned frame, right-release picks the true object under the cursor"
    );
    assert!(
        app.session
            .game()
            .unwrap()
            .pointed_objects()
            .contains(&obj_b)
    );

    // Dragging and releasing over the HUD control panel must leave no lot object listed.
    app.handle_cursor_moved(pt_pos(pt_a), Some(size));
    app.session.render();
    assert!(!app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size)));
    let panel_pt = [400, 560];
    assert!(app.session.game().unwrap().over_panel(panel_pt));
    app.handle_cursor_moved(pt_pos(panel_pt), Some(size));
    assert!(!app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size)));
    app.session.render();
    assert_eq!(app.session.game().unwrap().listed(), None);
    assert!(app.session.game().unwrap().pointed_objects().is_empty());
}

#[test]
fn host_standalone_button_chords_and_rejected_right_release() {
    let (mut app, size) = open_pack_standalone_app();
    let game = app.session.game_mut().unwrap();
    game.set_mode(sims_ui::command::Mode::Options);
    game.render();
    let saves_rect = game
        .options_saves_button_rect()
        .expect("Options Saves button rect");
    let saves_pt = [saves_rect.x + 4, saves_rect.y + 4];
    let lot_pt = [300, 200];

    // Chord A: Right-down -> Left-down (on Saves) -> Left-up -> Right-up.
    // Both Left-down and Left-up must be ignored while right-dragging.
    app.handle_cursor_moved(pt_pos(lot_pt), Some(size));
    app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(app.drag.is_some());
    app.handle_cursor_moved(pt_pos(saves_pt), Some(size));
    app.handle_mouse_input(MouseButton::Left, ElementState::Pressed, Some(size));
    assert!(
        !app.left_pressed,
        "left-down during right-drag must not be owned"
    );
    app.handle_mouse_input(MouseButton::Left, ElementState::Released, Some(size));
    assert!(
        !app.session.has_dialog(),
        "left-up during right-drag must not activate the Saves button"
    );
    app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size));
    assert!(app.drag.is_none());
    assert!(!app.session.has_dialog());

    // Chord B: Left-down (on Saves) -> Right-down -> Right-up -> Left-up.
    // Right-down must be rejected while left button is held, right-up must be a no-op,
    // and Left-up must still activate the Saves button.
    app.handle_cursor_moved(pt_pos(saves_pt), Some(size));
    app.handle_mouse_input(MouseButton::Left, ElementState::Pressed, Some(size));
    assert!(app.left_pressed);
    app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(
        app.drag.is_none(),
        "right-down must be rejected while left button holds a Saves press"
    );
    assert!(!app.session.game().unwrap().camera_dragging());
    let origin_before = app.session.game().unwrap().camera_origin();
    app.handle_cursor_moved(pt_pos(saves_pt), Some(size));
    assert_eq!(app.session.game().unwrap().camera_origin(), origin_before);
    app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size));
    assert!(app.left_pressed);
    assert!(!app.session.has_dialog());
    app.handle_mouse_input(MouseButton::Left, ElementState::Released, Some(size));
    assert!(!app.left_pressed);
    assert!(
        app.session.has_dialog(),
        "left-up after rejected right-click chord must still activate the held Saves button"
    );

    // Dismiss the notice and verify held Camera-strip button preserves capture across rejected right-click.
    let _ = app
        .session
        .game_mut()
        .unwrap()
        .dialog_confirm_key(sims_game::hud::DialogKey::Enter);
    let game = app.session.game_mut().unwrap();
    game.set_mode(sims_ui::command::Mode::Live);
    game.toggle_camera_strip();
    game.render();
    let cam_rect = game
        .camera_button_rect(sims_ui::camera::CameraButton::Large)
        .expect("Camera strip Large button rect");
    let cam_pt = [cam_rect.x + 2, cam_rect.y + 2];
    app.handle_cursor_moved(pt_pos(cam_pt), Some(size));
    app.handle_mouse_input(MouseButton::Left, ElementState::Pressed, Some(size));
    assert_eq!(
        app.session.game().unwrap().camera_panel().pressed(),
        Some(sims_ui::camera::CameraButton::Large)
    );
    app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(app.drag.is_none());
    assert_eq!(
        app.session.game().unwrap().camera_panel().pressed(),
        Some(sims_ui::camera::CameraButton::Large),
        "rejected right-press must preserve Camera-strip button capture"
    );
    app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size));
    app.handle_mouse_input(MouseButton::Left, ElementState::Released, Some(size));
    assert!(!app.left_pressed);
    assert_eq!(app.session.game().unwrap().camera_panel().pressed(), None);

    // Verify rejected right-click during a Buy-mode pickup drag on a fresh lot view.
    let (mut buy_app, size) = open_pack_standalone_app();
    let ((_, obj_pt), _) = find_two_host_objects(buy_app.session.game_mut().unwrap());
    buy_app
        .session
        .game_mut()
        .unwrap()
        .set_mode(sims_ui::command::Mode::Buy);
    buy_app.session.render();
    buy_app.handle_cursor_moved(pt_pos(obj_pt), Some(size));
    buy_app.handle_mouse_input(MouseButton::Left, ElementState::Pressed, Some(size));
    assert!(buy_app.left_pressed);
    buy_app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(buy_app.drag.is_none());
    assert!(!buy_app.session.game().unwrap().camera_dragging());
    buy_app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size));
    assert!(buy_app.left_pressed);
    buy_app.handle_mouse_input(MouseButton::Left, ElementState::Released, Some(size));
    assert!(!buy_app.left_pressed);

    // Hold a Sound volume slider, open the co-op lobby mid-hold, release inside the window,
    // then close the lobby: the slider capture must NOT be stranded and future pans must work.
    let (mut slider_app, size) = open_pack_standalone_app();
    {
        let game = slider_app.session.game_mut().unwrap();
        game.set_mode(sims_ui::command::Mode::Options);
        game.render();
        let sound_tab = game
            .panel()
            .iter()
            .find(|i| {
                i.command
                    == Some(sims_ui::command::Command::OpenOptionsTab(
                        sims_ui::command::OptionsTab::Sound,
                    ))
            })
            .expect("Options Sound tab button")
            .rect;
        let _ = game.press([sound_tab.x + 2, sound_tab.y + 2]);
        let _ = game.release([sound_tab.x + 2, sound_tab.y + 2]);
        game.render();
    }
    let fx_rect = sims_ui::hud::slider_rect(
        slider_app.session.game().unwrap().panel(),
        sims_ui::command::VolumeChannel::Fx,
    )
    .expect("Sound FX slider rect");
    let fx_pt = [
        fx_rect.x + fx_rect.width / 2,
        fx_rect.y + fx_rect.height / 2,
    ];
    slider_app.handle_cursor_moved(pt_pos(fx_pt), Some(size));
    slider_app.handle_mouse_input(MouseButton::Left, ElementState::Pressed, Some(size));
    assert!(slider_app.left_pressed);
    assert!(slider_app.session.game().unwrap().dragging_slider());
    assert!(!slider_app.session.game().unwrap().can_camera_drag());

    // Open co-op lobby (as F6 does) while holding the slider, release inside, then close lobby.
    assert!(slider_app.session.game_mut().unwrap().toggle_coop_lobby());
    assert!(
        !slider_app.session.game().unwrap().dragging_slider(),
        "opening co-op lobby must release background Sound slider capture"
    );
    slider_app.handle_mouse_input(MouseButton::Left, ElementState::Released, Some(size));
    assert!(!slider_app.left_pressed);
    assert!(slider_app.session.game_mut().unwrap().toggle_coop_lobby());
    assert!(!slider_app.session.coop_lobby_open());
    assert!(!slider_app.session.game().unwrap().dragging_slider());
    assert!(slider_app.session.game().unwrap().can_camera_drag());

    // Future right-drag pans normally without being blocked by stranded slider capture.
    slider_app.handle_cursor_moved(pt_pos([300, 200]), Some(size));
    slider_app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(slider_app.drag.is_some());
    assert!(slider_app.session.game().unwrap().camera_dragging());
    slider_app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size));
    assert!(slider_app.drag.is_none());
}

#[test]
fn host_standalone_cursor_exit_resize_outside_and_focus_loss_cancel_drag() {
    let (mut app, size) = open_pack_standalone_app();
    let ((obj_a, pt_a), _) = find_two_host_objects(app.session.game_mut().expect("lot"));

    // 1. CursorLeft cancels drag so re-entry without Right-up never stays latched.
    app.handle_cursor_moved(pt_pos(pt_a), Some(size));
    app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(app.drag.is_some());
    app.handle_cursor_left();
    assert!(app.drag.is_none());
    assert!(!app.session.game().unwrap().camera_dragging());

    let origin_before = app.session.game().unwrap().camera_origin();
    app.handle_cursor_moved(pt_pos([pt_a[0] + 40, pt_a[1] + 24]), Some(size));
    assert_eq!(
        app.session.game().unwrap().camera_origin(),
        origin_before,
        "re-entering after CursorLeft without right-up must not continue panning"
    );
    // Normal hover & left-click work again immediately.
    app.handle_cursor_moved(pt_pos(pt_a), Some(size));
    app.session.render();
    assert_eq!(
        app.session.game().unwrap().listed().map(|(_, o)| o),
        Some(obj_a)
    );
    app.handle_mouse_input(MouseButton::Left, ElementState::Pressed, Some(size));
    assert!(app.left_pressed);
    app.handle_mouse_input(MouseButton::Left, ElementState::Released, Some(size));
    assert!(!app.left_pressed);
    let _ = app.session.game_mut().unwrap().close_menu();

    // 2. CursorMoved outside canvas cancels drag.
    app.handle_cursor_moved(pt_pos(pt_a), Some(size));
    app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(app.drag.is_some());
    app.handle_cursor_moved(PhysicalPosition::new(-10.0, 100.0), Some(size));
    assert!(app.drag.is_none());
    assert!(!app.session.game().unwrap().camera_dragging());

    // 3. Resize shrinking window past cached cursor cancels drag.
    app.handle_cursor_moved(PhysicalPosition::new(750.0, 200.0), Some(size));
    app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(app.drag.is_some());
    app.sync_size(PhysicalSize::new(640, 480));
    assert!(app.drag.is_none());
    assert!(!app.session.game().unwrap().camera_dragging());
    app.sync_size(size);

    // 4. Focus loss cancels active right-drag AND clears held left capture.
    app.handle_cursor_moved(pt_pos(pt_a), Some(size));
    app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(app.drag.is_some());
    app.handle_focus_change(false);
    assert!(app.drag.is_none());
    assert!(!app.session.game().unwrap().camera_dragging());
    // Late right-release after focus-loss cancellation must not hover/leave.
    app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size));
    assert_eq!(app.session.game().unwrap().listed(), None);

    app.handle_cursor_moved(pt_pos(pt_a), Some(size));
    app.handle_mouse_input(MouseButton::Left, ElementState::Pressed, Some(size));
    assert!(app.left_pressed);
    app.handle_focus_change(false);
    assert!(!app.left_pressed);
}

#[test]
fn host_standalone_restore_and_modal_reconcile_drag_before_next_cursor_move() {
    let (mut app, size) = open_pack_standalone_app();
    let ((_, pt_a), _) = find_two_host_objects(app.session.game_mut().expect("lot"));
    let saved = app
        .session
        .game()
        .unwrap()
        .save()
        .expect("save open-pack lot");

    // 1. Snapshot/lot restore clears Game::camera_dragging and bumps restore_generation;
    //    reconciliation cancels App::drag so the next CursorMoved cannot pan with old anchor.
    app.handle_cursor_moved(pt_pos(pt_a), Some(size));
    app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(app.drag.is_some());

    app.session
        .game_mut()
        .unwrap()
        .restore(saved)
        .expect("restore open-pack lot");
    assert!(!app.session.game().unwrap().camera_dragging());
    app.tick_session(Instant::now(), 16_000, 16_000);
    assert!(
        app.drag.is_none(),
        "post-tick reconciliation must clear App::drag after a lot/co-op restore"
    );
    let origin_after_restore = app.session.game().unwrap().camera_origin();
    app.handle_cursor_moved(pt_pos([pt_a[0] + 60, pt_a[1] + 40]), Some(size));
    assert_eq!(
        app.session.game().unwrap().camera_origin(),
        origin_after_restore,
        "cursor movement after restore must not pan with the pre-restore drag anchor"
    );

    // 2. Modal opening mid-drag cancels drag during tick and ignores subsequent Right-up.
    app.handle_cursor_moved(pt_pos(pt_a), Some(size));
    app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(app.drag.is_some());
    app.session
        .game_mut()
        .unwrap()
        .show_notice("Notice", "Opened mid-drag");
    app.tick_session(Instant::now(), 32_000, 16_000);
    assert!(app.drag.is_none());
    assert!(!app.session.game().unwrap().camera_dragging());
    let origin_with_modal = app.session.game().unwrap().camera_origin();
    app.handle_cursor_moved(pt_pos([pt_a[0] + 50, pt_a[1] + 30]), Some(size));
    assert_eq!(
        app.session.game().unwrap().camera_origin(),
        origin_with_modal
    );
    app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size));
    assert_eq!(app.session.game().unwrap().listed(), None);
}

#[test]
fn host_shell_right_drag_and_shell_modal_reconciliation() {
    let Some(install) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let unique = format!(
        "sims-game-shell-drag-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    let dir = TempDirGuard(std::env::temp_dir().join(unique));
    std::fs::create_dir_all(&dir.0).expect("create temp dir");
    let saves = dir.0.join("saves.redb");

    let mut shell = NeighborhoodShell::open(
        install,
        saves,
        1,
        false,
        Vec::new(),
        sims_game::Frames::default(),
    )
    .expect("open neighborhood shell");
    let house = shell
        .stored_neighborhood()
        .families
        .values()
        .find_map(|f| (f.house > 0).then_some(f.house as u32))
        .expect("at least one occupied house in neighborhood slot 1");
    shell.enter_lot(house).expect("enter occupied lot");
    shell.resize([800, 600]);
    shell.render();

    let size = PhysicalSize::new(800, 600);
    let mut app = test_app(Session::Shell(Box::new(shell)));
    let ((_, pt_a), (obj_b, pt_b)) =
        find_two_host_objects(app.session.game_mut().expect("shell lot"));

    // Drag from object B to `pt_a` and release BEFORE render: no stale listing.
    app.handle_cursor_moved(pt_pos(pt_b), Some(size));
    app.session.render();
    app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(app.drag.is_some());
    app.handle_cursor_moved(pt_pos(pt_a), Some(size));
    app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size));
    assert!(app.drag.is_none());
    assert_eq!(app.session.game().unwrap().listed(), None);
    app.session.render();
    assert_eq!(
        app.session.game().unwrap().listed().map(|(_, o)| o),
        Some(obj_b)
    );

    // Shell Save Manager modal opening mid-drag cancels drag via tick_session.
    app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(app.drag.is_some());
    if let Session::Shell(shell) = &mut app.session {
        assert!(shell.open_save_manager(None));
    }
    app.tick_session(Instant::now(), 16_000, 16_000);
    assert!(app.drag.is_none());
    assert!(!app.session.game().unwrap().camera_dragging());
    let origin_under_modal = app.session.game().unwrap().camera_origin();
    app.handle_cursor_moved(pt_pos([pt_a[0] + 40, pt_a[1] + 20]), Some(size));
    assert_eq!(
        app.session.game().unwrap().camera_origin(),
        origin_under_modal,
        "moving cursor while Save Manager is open must not pan the lot behind it"
    );
    app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size));
    assert_eq!(app.session.game().unwrap().listed(), None);

    // While Save Manager is open over an active co-op lot, `tick_session`
    // must still flush `sound_feed` so a committed pause is not delayed
    // until the modal closes.
    {
        let mesh = sims_net::MemoryMesh::new(236);
        let tx = mesh.add_node("mem://r28-shell-modal-audio");
        let game = app.session.game_mut().expect("lot game");
        game.coop_start_host_with_transport(
            sims_game::coop::CoopTransport::memory(tx),
            sims_net::ManifestDigest([0xD0; 32]),
            sims_game::coop::CoopStartOptions::default(),
        )
        .expect("host start");
        let _ = game.coop_pump(true, true).expect("prime");
        game.coop_submit_command(sims_net::Command::SetPaused { paused: true })
            .expect("pause");
    }
    app.tick_session(Instant::now(), 60_000, 50_000);
    app.tick_session(Instant::now(), 110_000, 50_000);
    assert!(
        app.session.game().unwrap().paused(),
        "co-op pause must commit while Save Manager is open"
    );
    assert!(
        !app.sound_feed
            .has_pending_pause(app.session.game().unwrap()),
        "sound_feed must stay synced with committed co-op pause while Save Manager is open"
    );
    app.session.game_mut().unwrap().leave_coop();

    // Close Save Manager via Escape-style leave_lot transition while dragging:
    // screen change from Lot -> Neighborhood must cancel drag on reconciliation.
    if let Session::Shell(shell) = &mut app.session {
        shell.close_save_manager();
    }
    app.tick_session(Instant::now(), 32_000, 16_000);
    app.handle_cursor_moved(pt_pos(pt_a), Some(size));
    app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size));
    assert!(app.drag.is_some());
    if let Session::Shell(shell) = &mut app.session {
        shell
            .leave_lot(false)
            .expect("leave lot back to neighborhood");
    }
    app.tick_session(Instant::now(), 48_000, 16_000);
    assert!(
        app.drag.is_none(),
        "leaving the lot back to Neighborhood mid-drag must cancel App::drag"
    );
    app.shutdown_session();
}

#[test]
fn host_right_press_on_a_relationships_card_centres_and_starts_no_drag() {
    use sims_ui::command::{Command, Panel, Relations};
    use sims_ui::hud::Kind;

    let (mut app, size) = open_pack_standalone_app();
    let game = app.session.game_mut().expect("lot");
    // The selected Sim gets a relationship toward the other Sim on the lot
    // (both are the open pack's own characters).
    let first = game.lot().world().selected().expect("selected Sim");
    let second = game
        .lot()
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != first)
        .expect("second on-lot Sim");
    let first_guid = game.lot().world().objects[&first].guid;
    let second_guid = game.lot().world().objects[&second].guid;
    let saved = game.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("world first");
    let mut world = saved.world().clone();
    let target = world.neighbors.first_of(second_guid).expect("record").id;
    let viewer = world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|n| n.guid == first_guid)
        .expect("viewer record");
    viewer
        .relationships
        .retain(|r| r.target != i32::from(target));
    viewer.relationships.push(sims_sim::neighbors::Row {
        target: i32::from(target),
        values: vec![90, 0, 80, 0],
    });
    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    game.restore(sims_vm::boot::save::Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");
    game.render();

    // Open the Relationships panel, showing everyone, through its buttons.
    let press_button = |game: &mut Game, command: Command| {
        let rect = game
            .panel()
            .iter()
            .find(|i| i.command.as_ref() == Some(&command))
            .unwrap_or_else(|| panic!("no button for {command:?}"))
            .rect;
        let point = [rect.x + rect.width / 2, rect.y + rect.height / 2];
        game.press(point);
        game.release(point);
        game.render();
    };
    if !game.panel_expanded() {
        press_button(game, Command::TogglePanel);
    }
    press_button(game, Command::OpenPanel(Panel::Relationships));
    press_button(game, Command::ShowRelations(Relations::Everyone));
    let card = game
        .panel()
        .iter()
        .find_map(|i| match &i.kind {
            Kind::Relation { relation, .. } if relation.guid == second_guid => Some(i.rect),
            _ => None,
        })
        .expect("the other Sim's card");
    let card = [card.x + card.width / 2, card.y + card.height / 2];
    game.centre_on(first);
    let start = game.camera_origin();

    // A right press on the card centres the view on that Sim; no drag.
    app.handle_cursor_moved(pt_pos(card), Some(size));
    assert!(!app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size)));
    assert!(app.drag.is_none());
    let game = app.session.game().expect("lot");
    assert!(!game.camera_dragging());
    assert!(
        game.camera_origin() != start || game.camera_panning(),
        "the view moves toward the other Sim"
    );
    app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size));
    assert!(app.drag.is_none());

    // A right press on the lot still starts the camera drag.
    app.handle_cursor_moved(pt_pos([400, 100]), Some(size));
    assert!(!app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size)));
    assert!(app.drag.is_some());
    assert!(app.session.game().expect("lot").camera_dragging());
    app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size));
}

#[test]
fn host_right_press_on_the_panel_starts_no_drag_and_on_a_portrait_follows() {
    use sims_ui::hud::Kind;

    let (mut app, size) = open_pack_standalone_app();
    let game = app.session.game_mut().expect("lot");
    game.render();
    let items = game.panel().to_vec();
    let portrait = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Portrait { .. }))
        .map(|i| [i.rect.x + 10, i.rect.y + 10])
        .expect("a family portrait");
    let (person, _) = sims_ui::hud::portrait_at(&items, portrait).expect("its person");
    let background = (450..600)
        .step_by(3)
        .flat_map(|y| (0..800).step_by(3).map(move |x| [x, y]))
        .find(|&at| {
            sims_ui::hud::press_covers(&items, at)
                && sims_ui::hud::press(&items, at).is_none()
                && sims_ui::hud::portrait_at(&items, at).is_none()
        })
        .expect("the panel's background");
    let right_press = |app: &mut App, at: [i32; 2]| {
        app.handle_cursor_moved(pt_pos(at), Some(size));
        assert!(!app.handle_mouse_input(MouseButton::Right, ElementState::Pressed, Some(size)));
        let dragging = app.drag.is_some();
        assert_eq!(
            dragging,
            app.session.game().expect("lot").camera_dragging(),
            "{at:?}"
        );
        app.handle_mouse_input(MouseButton::Right, ElementState::Released, Some(size));
        dragging
    };

    // The panel swallows a right press on its background (`0x525be1`).
    assert!(!right_press(&mut app, background));
    assert_eq!(app.session.game().expect("lot").followed(), None);
    // A portrait's right press toggles the follow (`0x51c4c3`).
    assert!(!right_press(&mut app, portrait));
    assert_eq!(app.session.game().expect("lot").followed(), Some(person));
    assert!(!right_press(&mut app, portrait));
    assert_eq!(app.session.game().expect("lot").followed(), None);
    // The lot still starts the camera drag.
    assert!(right_press(&mut app, [400, 100]));
    // So does a right press where a help balloon lies over the lot: the
    // pointer's move onto it shuts it (`0x51d2ee`), and the press goes on
    // to the lot (`0x5dd89e` would hand it there anyway). Open the
    // portrait's tip with a press and its delay.
    app.handle_cursor_moved(pt_pos(portrait), Some(size));
    let game = app.session.game_mut().expect("lot");
    game.press(portrait);
    game.release(portrait);
    game.advance_while(1, 0, |_| true);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    let items = game.panel().to_vec();
    let balloon = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Balloon(_)))
        .expect("the portrait's tip")
        .rect;
    let on_balloon = (balloon.y..balloon.y + balloon.height)
        .step_by(4)
        .flat_map(|y| {
            (balloon.x..balloon.x + balloon.width)
                .step_by(4)
                .map(move |x| [x, y])
        })
        .find(|&at| !sims_ui::hud::press_covers(&items, at))
        .expect("part of the balloon is over the lot");
    assert!(right_press(&mut app, on_balloon));
}
