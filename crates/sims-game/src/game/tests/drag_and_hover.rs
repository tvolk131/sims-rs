//! Right-drag camera moves, hover suppression, and panels kept across modal dialogs.

use super::*;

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

/// The pick reads the working buffer's depth (`0x4a97c3`), which the moving
/// 2D sprite pass (`0x4aa1d7`) writes. An object drawn in that pass (here
/// each object the selected Sim has something to do with, in turn, marked
/// moving by being pointed at, as a ringing phone is by its changing
/// graphic) is picked on every pixel as
/// it is when still, though the lot's depth alone shows the deeper object
/// behind it there. Nothing moving keeps no depth of its own.
#[test]
fn an_object_drawn_in_the_moving_pass_is_picked_as_when_it_is_still() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.clock_us = 1_000_000;
    game.render();
    assert_eq!(game.moving_depth.stored_pixels(), 0, "nothing moving");
    let (w, h) = (game.canvas.width as i32, game.canvas.height as i32);
    let drawn = |game: &Game, id: u16| -> Vec<[i32; 2]> {
        (0..h)
            .flat_map(|y| (0..w).map(move |x| [x, y]))
            .filter(|&[x, y]| game.canvas.id_at(x, y) == Some(id))
            .collect()
    };
    let objects: Vec<u16> = game
        .lot
        .world()
        .objects
        .iter()
        .filter(|(_, o)| o.person.is_none())
        .map(|(&id, _)| id)
        .collect();
    // Per redraw path (whole-view false, dirty-rectangle true): the
    // pixels checked, and those the lot's depth alone picks wrongly.
    let mut redraws = std::collections::BTreeMap::<bool, (usize, usize)>::new();
    for id in objects {
        let pixels = drawn(&game, id);
        let still: Vec<Option<u16>> = pixels.iter().map(|&p| game.under(p)).collect();
        let Some(&on_it) = pixels
            .iter()
            .zip(&still)
            .find(|(_, s)| **s == Some(id))
            .map(|(p, _)| p)
        else {
            continue;
        };
        game.hover(on_it);
        // The frame that starts it moving, then one more while it moves:
        // whole-view and dirty-rectangle redraws (`0x4a8de6`, `0x4b3489`).
        for _ in 0..2 {
            game.clock_us += 20_000;
            game.render();
            if game.pointed() != Some(id) {
                break;
            }
            let counts = redraws
                .entry(game.lot_cache.last_restore_was_partial())
                .or_default();
            assert!(game.moving_for_now(id), "object {id} is drawn as moving");
            assert!(game.moving_depth.stored_pixels() > 0);
            assert_eq!(
                drawn(&game, id),
                pixels,
                "object {id} is drawn where it was"
            );
            let world = game.lot.world();
            for (&point, &was) in pixels.iter().zip(&still) {
                assert_eq!(game.under(point), was, "object {id} at {point:?}");
                let lot_alone = crate::pick::at(
                    &game.lot,
                    &game.lot_shape,
                    &game.drawn_camera,
                    &game.canvas,
                    game.lot_depth_slice(),
                    &game.people_ids,
                    point,
                    |i| game.people.is_bob(world, i),
                );
                counts.1 += usize::from(lot_alone != was);
                counts.0 += 1;
            }
        }
        let world = game.lot.world();
        // A person's pixel is still the person's (`0x590ebd`).
        for y in 0..h {
            for x in 0..w {
                if let Some(person) =
                    crate::pick::noted(world, &game.drawn_camera, &game.people_ids, [x, y], |i| {
                        game.people.is_bob(world, i)
                    })
                {
                    assert_eq!(game.under([x, y]), Some(person));
                }
            }
        }
        game.hover([0, 0]);
        game.clock_us += 50_000;
        game.render();
    }
    assert_eq!(
        redraws.keys().copied().collect::<Vec<_>>(),
        [false, true],
        "both whole-view and dirty-rectangle redraws"
    );
    for (partial, (checked, lot_alone_wrong)) in redraws {
        assert!(
            checked > 500,
            "{checked} pixels checked (partial {partial})"
        );
        assert!(
            lot_alone_wrong > 50,
            "the lot's depth alone picks another object on {lot_alone_wrong} of \
             them (partial {partial})"
        );
    }
    // The kept depth is the moving sprites' over the lot's, never a
    // person's: the 3D people write the canvas's depth but not 1.91's
    // working buffer. Zoomed out at rotation 1, people stand over some
    // objects' rects; where they do, the kept depth is not theirs.
    game.view.camera.zoom = sims_render::Zoom::Far;
    game.view.camera.rotation = 1;
    game.clock_us += 1_000_000;
    game.render();
    let objects: Vec<u16> = game
        .lot
        .world()
        .objects
        .iter()
        .filter(|(_, o)| o.person.is_none())
        .map(|(&id, _)| id)
        .collect();
    let mut people_kept_out = 0;
    for id in objects {
        let Some(on_it) = drawn(&game, id)
            .into_iter()
            .find(|&p| game.under(p) == Some(id))
        else {
            continue;
        };
        game.hover(on_it);
        game.clock_us += 20_000;
        game.render();
        if game.pointed() != Some(id) {
            continue;
        }
        let world = game.lot.world();
        for y in 0..h {
            for x in 0..w {
                let (ux, uy) = (x as usize, y as usize);
                if let Some(kept) = game.moving_depth.get(game.canvas.width, ux, uy)
                    && crate::pick::noted(
                        world,
                        &game.drawn_camera,
                        &game.people_ids,
                        [x, y],
                        |i| game.people.is_bob(world, i),
                    )
                    .is_some()
                {
                    let drawn = game.canvas.depth[uy * game.canvas.width + ux];
                    people_kept_out += usize::from(kept != drawn);
                }
            }
        }
        game.hover([0, 0]);
        game.clock_us += 50_000;
        game.render();
    }
    assert!(
        people_kept_out > 0,
        "a person drew over a kept rect, and the kept depth is not theirs"
    );
}
