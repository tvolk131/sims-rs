//! Headless integration tests for authentic Sims 1.91 hotkeys and zero
//! gray-patch HUD compositing on the Goth house (`SIMS_INSTALL`).

use sims_game::game::goth_house;
use sims_game::{Frames, Game, Options};
use sims_render::{Walls, png};
use sims_ui::command::{Mode, Speed};
use sims_ui::hud::{Kind, id};
use std::path::PathBuf;

fn install_root() -> Option<PathBuf> {
    std::env::var_os("SIMS_INSTALL").map(PathBuf::from)
}

fn open_goth(root: &std::path::Path) -> Game {
    Game::open(&Options {
        house: goth_house(root),
        install: root.to_path_buf(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("open Goth house")
}

#[test]
fn native_hotkeys_control_pause_speed_modes_sim_cycling_walls_and_floors() {
    let Some(root) = install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to test native hotkeys on the Goth house");
        return;
    };
    let mut game = open_goth(&root);

    // 1. Pause toggle (` / P) and Speed 1/2/3 unpausing.
    assert!(!game.paused());
    game.toggle_pause();
    assert!(game.paused(), "toggle_pause must pause live lot");
    game.set_speed(Speed::Fast);
    assert!(!game.paused(), "Speed 2 must unpause");
    assert_eq!(game.speed(), Speed::Fast);
    game.set_speed(Speed::Ultra);
    assert_eq!(game.speed(), Speed::Ultra);
    game.set_speed(Speed::Normal);
    assert_eq!(game.speed(), Speed::Normal);

    // 2. Space: cycle through all 3 Goths (Mortimer 21 -> Bella 18 -> Cassandra 16 -> 21).
    let _ = game.take_sounds();
    let first = game.local_selected_sim().expect("initial selected Sim");
    assert!(game.select_next_sim());
    // The Live tool's Space (0x48de94) selects through 0x445501 and
    // centres (0x434ced); unlike a click on a portrait (0x4cfa51) it
    // plays no UI_click.
    assert!(
        !game.take_sounds().iter().any(
            |s| matches!(s, sims_vm::SoundEvent::Play { name, .. } if name == sims_game::hud::CLICK)
        ),
        "Space's next Sim plays no UI_click"
    );
    let second = game.local_selected_sim().expect("second Sim");
    assert_ne!(second, first);
    assert!(game.select_next_sim());
    let third = game.local_selected_sim().expect("third Sim");
    assert_ne!(third, second);
    assert_ne!(third, first);
    assert!(game.select_next_sim());
    assert_eq!(
        game.local_selected_sim(),
        Some(first),
        "Space must wrap around the household roster"
    );

    // 3. Enter: centre camera on selected Sim.
    assert!(game.toggle_follow_selected());

    // 4. Home / End: step walls Up (Down -> Cutaway -> Up) and Down (Up -> Cutaway -> Down).
    let _ = game.apply(sims_game::view::Move::Walls(Walls::Down));
    assert_eq!(game.walls(), Walls::Down);
    let _ = game.take_sounds();
    assert!(
        !game.step_walls(false),
        "End at Walls::Down is a boundary no-op"
    );
    assert!(
        game.take_sounds().iter().any(
            |s| matches!(s, sims_vm::SoundEvent::Play { name, .. } if name == sims_game::hud::ERROR)
        ),
        "wall boundary no-op must flush UI_error immediately"
    );
    assert!(game.step_walls(true), "Home steps Down -> Cutaway");
    assert_eq!(game.walls(), Walls::Cutaway);
    assert!(game.step_walls(true), "Home steps Cutaway -> Up");
    assert_eq!(game.walls(), Walls::Up);
    assert!(
        !game.step_walls(true),
        "Home at Walls::Up is a boundary no-op"
    );
    assert!(game.step_walls(false), "End steps Up -> Cutaway");
    assert_eq!(game.walls(), Walls::Cutaway);
    assert!(game.step_walls(false), "End steps Cutaway -> Down");
    assert_eq!(game.walls(), Walls::Down);

    // 5. Tab: toggle floor 1 <-> 2.
    let initial_floor = game.level();
    assert!(game.toggle_floor());
    assert_ne!(game.level(), initial_floor);
    assert!(game.toggle_floor());
    assert_eq!(game.level(), initial_floor);

    // 6. F1 / F2 / F3 / F4 / F5 / F10 mode and panel transitions.
    assert_eq!(game.mode(), Mode::Live);
    let was_expanded = game.panel_expanded();
    game.hotkey_mode(Mode::Live); // F1 while already in Live toggles panel
    assert_eq!(game.panel_expanded(), !was_expanded);
    game.toggle_panel(); // F10 toggles back
    assert_eq!(game.panel_expanded(), was_expanded);

    game.hotkey_mode(Mode::Buy); // F2 -> Buy
    assert_eq!(game.mode(), Mode::Buy);
    assert!(game.panel_expanded());
    // Space (select_next_sim) must NOT switch Sims outside Live Mode.
    let sim_before_buy_space = game.local_selected_sim();
    assert!(!game.select_next_sim());
    assert_eq!(game.local_selected_sim(), sim_before_buy_space);

    let sort_before = game.buy_state().sort;
    game.hotkey_mode(Mode::Buy); // F2 again -> toggles ByFunction <-> ByRoom
    assert_ne!(game.buy_state().sort, sort_before);

    game.hotkey_mode(Mode::Build); // F3 -> Build
    assert_eq!(game.mode(), Mode::Build);
    assert!(!game.select_next_sim());

    game.toggle_camera_strip(); // F4 -> Camera strip
    assert!(game.camera_strip_open());
    game.hotkey_mode(Mode::Options); // F5 -> Options (closes Camera strip)
    assert!(!game.camera_strip_open());
    assert_eq!(game.mode(), Mode::Options);
    assert!(!game.select_next_sim());

    // Rejected Camera open on a sub-minimum canvas must not expand a collapsed HUD.
    game.hotkey_mode(Mode::Live); // F1 -> back to Live
    assert_eq!(game.mode(), Mode::Live);
    if game.panel_expanded() {
        assert!(game.toggle_panel());
    }
    assert!(!game.panel_expanded());
    game.resize([250, 200]);
    let _ = game.toggle_camera_strip();
    assert!(!game.camera_strip_open());
    assert!(
        !game.panel_expanded(),
        "rejected Camera open on narrow canvas must not leave HUD expanded"
    );
    game.resize([800, 600]);

    // P1 regression: an active Buy drag must defer F10/F4 panel toggles so
    // releasing the pointer at the bottom edge cannot trigger an unintended sale.
    game.hotkey_mode(Mode::Buy);
    assert_eq!(game.mode(), Mode::Buy);
    assert!(game.panel_expanded());
    let _ = game.render();
    // Pick up an existing object in the Goth house via Buy Mode Hand Tool drag.
    let mut picked_up = false;
    'scan: for y in (160..460).step_by(12) {
        for x in (200..640).step_by(12) {
            let _ = game.press([x, y]);
            if game.buy_cursor().is_some() {
                picked_up = true;
                break 'scan;
            }
            let _ = game.release([x, y]);
        }
    }
    assert!(
        picked_up,
        "expected to pick up an existing Goth house object in Buy Mode"
    );
    let before_toggle = game.panel_expanded();
    assert!(
        !game.toggle_panel(),
        "F10 toggle_panel must defer while a Buy drag is in progress"
    );
    assert_eq!(game.panel_expanded(), before_toggle);
    assert!(
        !game.toggle_camera_strip(),
        "F4 toggle_camera_strip must defer while a Buy drag is in progress"
    );
    assert!(game.cancel_buy());
}

#[test]
fn expanded_hud_renders_zero_gray_background_leak_next_to_camera_button() {
    let Some(root) = install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to render the Goth house HUD");
        return;
    };
    let mut game = open_goth(&root);
    let shot_dir = std::env::var_os("SIMS_HUD_SHOTS_DIR").map(PathBuf::from);
    if let Some(dir) = &shot_dir {
        let _ = std::fs::create_dir_all(dir);
    }
    let save_shot = |name: &str, canvas: &sims_render::Canvas| {
        if let Some(dir) = &shot_dir {
            let path = dir.join(format!("{name}.png"));
            let _ = std::fs::write(path, png::encode(canvas));
        }
    };

    let bg = sims_render::pack_rgb(sims_render::scene::BACKGROUND);
    for [w, h] in [[800, 600], [1024, 768], [1280, 720], [1600, 900]] {
        game.resize([w, h]);
        for (mode, label) in [
            (Mode::Live, "live_needs"),
            (Mode::Buy, "buy"),
            (Mode::Build, "build"),
            (Mode::Options, "options"),
        ] {
            game.set_mode(mode);
            if !game.panel_expanded() {
                game.toggle_panel();
            }
            let canvas = game.render();
            save_shot(&format!("{w}x{h}_{label}"), canvas);
            // The curved cluster silhouette next to Camera/Options (`x = 168..220`,
            // `y = h - 100..h`) must be 100% covered by `BackPatch.bmp` + `UniversalBack.TGA`
            // with zero lot void `BACKGROUND` (`115, 113, 115`) pixels leaking through.
            let mut leaked = 0usize;
            for y in (h as usize - 100)..(h as usize) {
                for x in 168..220usize {
                    if canvas.color[y * (w as usize) + x] == bg {
                        leaked += 1;
                    }
                }
            }
            assert_eq!(
                leaked, 0,
                "lot BACKGROUND gray leaked at {w}x{h} in {mode:?} ({leaked} px in 168..220)"
            );
        }

        // Also click through Live subpanel tabs (Relationships, Personality, Job, House)
        // at fixed gadget x = 413 to confirm zero teleporting and zero gray leak.
        game.set_mode(Mode::Live);
        if !game.panel_expanded() {
            game.toggle_panel();
        }
        let _ = game.render();
        // Native gadget button centers relative to gadget origin `(413, h - 100)`:
        // Relationships `(76, 15)`, Personality `(50, 48)`, Job `(76, 48)`, House `(76, 80)`.
        for (tab_name, [gx, gy]) in [
            ("live_relationships", [76, 15]),
            ("live_personality", [50, 48]),
            ("live_job", [76, 48]),
            ("live_house", [76, 80]),
        ] {
            let pt = [413 + gx, h - 100 + gy];
            let _ = game.press(pt);
            let _ = game.release(pt);
            let canvas = game.render();
            save_shot(&format!("{w}x{h}_{tab_name}"), canvas);
            let mut leaked = 0usize;
            for y in (h as usize - 100)..(h as usize) {
                for x in 168..220usize {
                    if canvas.color[y * (w as usize) + x] == bg {
                        leaked += 1;
                    }
                }
            }
            assert_eq!(
                leaked, 0,
                "lot BACKGROUND gray leaked at {w}x{h} in {tab_name} ({leaked} px)"
            );
        }
        // Reset back to Needs (`(18, 50)` inside gadget).
        let needs_pt = [413 + 18, h - 100 + 50];
        let _ = game.press(needs_pt);
        let _ = game.release(needs_pt);

        // Camera Mode opened even while strip is collapsed also covers the wedge via CameraPatch.
        game.set_mode(Mode::Live);
        if game.panel_expanded() {
            game.toggle_panel();
        }
        game.toggle_camera_strip();
        let canvas = game.render();
        save_shot(&format!("{w}x{h}_camera"), canvas);
        let mut leaked = 0usize;
        for y in (h as usize - 100)..(h as usize) {
            for x in 168..220usize {
                if canvas.color[y * (w as usize) + x] == bg {
                    leaked += 1;
                }
            }
        }
        assert_eq!(
            leaked, 0,
            "lot BACKGROUND gray leaked in Camera Mode at {w}x{h} ({leaked} px)"
        );
        game.close_camera_strip();
    }
}

/// Changes the lot's world as `edit` does, through a save and a restore.
fn patch_world(game: &mut Game, edit: impl FnOnce(&mut sims_sim::World)) {
    use sims_vm::boot::save::Saved;
    let lot = game.lot_mut();
    let saved = lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("the world comes first");
    let mut world = saved.world().clone();
    edit(&mut world);
    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    lot.restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");
}

/// A point inside the panel button showing art `id`.
fn button_at(game: &Game, id: i32) -> [i32; 2] {
    let rect = game
        .panel()
        .iter()
        .find_map(|item| match item.kind {
            Kind::Button { id: shown, .. } if shown == id => Some(item.rect),
            _ => None,
        })
        .expect("the button");
    [rect.x + rect.width / 2, rect.y + rect.height / 2]
}

/// Empties the upper level's tile grid, floors and walls (arrays 103, 101
/// and 102).
fn empty_upper_level(game: &mut Game) {
    patch_world(game, |world| {
        for id in [101, 102, 103] {
            if let Some(array) = world.arrays.get_mut(&id) {
                array.data.fill(0);
            }
        }
    });
}

#[test]
fn a_view_on_the_upper_floor_drops_to_the_ground_floor_once_floor_up_is_disabled() {
    let Some(root) = install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to test the floor-up drop on the test house");
        return;
    };
    let mut game = open_goth(&root);
    assert_eq!(game.level(), 1);
    assert!(game.toggle_floor(), "the test house has an upper level");
    assert_eq!(game.level(), 2);
    game.render();
    assert_eq!(game.level(), 2, "floor-up is enabled: the view stays up");

    // With nothing upstairs, Build mode keeps floor-up enabled while the
    // ground floor's walls could hold a floor above them (the lot's byte
    // +0x81, from the last room rebuild's upper-level flags).
    game.hotkey_mode(Mode::Build);
    empty_upper_level(&mut game);
    game.render();
    assert_eq!(game.level(), 2, "Build mode keeps floor-up enabled");

    // Back in Live mode the panel's update disables it, and the view drops.
    game.hotkey_mode(Mode::Live);
    game.render();
    assert_eq!(game.level(), 1, "the view drops to the ground floor");
    assert!(!game.toggle_floor(), "floor-up stays refused");
    assert_eq!(game.level(), 1);

    // Build mode lets the view up again over the supported tiles.
    game.hotkey_mode(Mode::Build);
    assert!(game.toggle_floor(), "the walls below support a floor");
    assert_eq!(game.level(), 2);

    // Tear the ground floor's walls down and rebuild the rooms, as a wall
    // commit does: nothing upstairs is supported any more, and Build mode
    // drops the view too.
    patch_world(&mut game, |world| {
        world
            .arrays
            .get_mut(&GROUND_WALLS)
            .expect("ground walls")
            .data
            .fill(0);
        world.rebuild_rooms().expect("the rooms rebuild");
        let flags = &world.arrays[&UPPER_FLAGS].data;
        assert!(flags.iter().all(|&b| b & 1 == 0), "no upper tile supported");
    });
    game.render();
    assert_eq!(game.level(), 1, "nothing upstairs could hold a floor");
    assert!(
        !game.toggle_floor(),
        "floor-up is refused in Build mode too"
    );
    assert_eq!(game.level(), 1);
}

/// The upper level's tile flags: bit 1 marks a tile that could hold a
/// floor.
const UPPER_FLAGS: u16 = 108;
/// The ground floor's walls.
const GROUND_WALLS: u16 = 2;

/// Global 10, the lot's number in the neighborhood.
const LOT: usize = 10;

/// Global 32, budget mode: 1 on a lot opened for editing.
const BUDGET_MODE: usize = 32;

#[test]
fn mode_keys_follow_the_panels_disabled_buttons() {
    let Some(root) = install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to test the mode keys' gates on the test house");
        return;
    };
    let mut game = open_goth(&root);
    assert!(game.lot().residential());
    assert!(game.mode_enabled(Mode::Buy) && game.mode_enabled(Mode::Build));

    let home = game.lot().world().globals[LOT];
    // A community visit: the test house's world on a lot zoned otherwise.
    let community = (21..100)
        .find(|&lot| {
            patch_world(&mut game, |world| world.globals[LOT] = lot);
            !game.lot().residential()
        })
        .expect("a community lot");
    assert_eq!(game.lot().world().globals[LOT], community);
    let _ = game.take_sounds();
    for mode in [Mode::Buy, Mode::Build] {
        assert!(!game.mode_enabled(mode));
        game.hotkey_mode(mode);
        assert_eq!(game.mode(), Mode::Live, "{mode:?}'s key does nothing");
        game.set_mode(mode);
        assert_eq!(game.mode(), Mode::Live, "{mode:?} is not entered");
    }
    assert!(game.take_sounds().is_empty(), "no refusal sound");
    // The water tool cheat obeys the same gate.
    if !game.cheat_console_open() {
        assert!(game.toggle_cheat_console());
    }
    for ch in "water_tool".chars() {
        assert!(game.cheat_console_char(ch));
    }
    let _ = game.cheat_console_submit().expect("water_tool parses");
    assert_eq!(game.mode(), Mode::Live, "the cheat does not enter Build");
    game.close_cheat_console();
    // A button laid out before the visit began acts as the disabled button
    // it now is.
    patch_world(&mut game, |world| world.globals[LOT] = home);
    game.render();
    let buy = button_at(&game, id::BUY);
    patch_world(&mut game, |world| world.globals[LOT] = community);
    let _ = game.take_sounds();
    game.press(buy);
    game.release(buy);
    assert_eq!(game.mode(), Mode::Live, "the stale Buy button does nothing");
    // But as a disabled button it errors at the press (`0x5e4486`).
    assert_eq!(played(&mut game), [sims_game::hud::ERROR]);
    // F1 in Live mode still toggles the panel.
    let expanded = game.panel_expanded();
    game.hotkey_mode(Mode::Live);
    assert_eq!(game.panel_expanded(), !expanded);

    // The same lot opened for editing keeps Buy and Build, and locks Live,
    // also for a Live button laid out before.
    game.render();
    let live = button_at(&game, id::LIVE);
    patch_world(&mut game, |world| world.globals[BUDGET_MODE] = 1);
    let expanded = game.panel_expanded();
    game.press(live);
    game.release(live);
    assert_eq!(
        game.panel_expanded(),
        expanded,
        "the stale Live button does nothing"
    );
    assert!(game.mode_enabled(Mode::Buy) && game.mode_enabled(Mode::Build));
    game.hotkey_mode(Mode::Build);
    assert_eq!(game.mode(), Mode::Build);
    assert!(!game.mode_enabled(Mode::Live));
    let expanded = game.panel_expanded();
    game.hotkey_mode(Mode::Live);
    assert_eq!(game.mode(), Mode::Build, "F1 does nothing");
    assert_eq!(game.panel_expanded(), expanded);
    game.set_mode(Mode::Live);
    assert_eq!(game.mode(), Mode::Build);
}

#[test]
fn emergency_lock_disables_buy_and_build_until_fires_clear() {
    let pack = sims_game::open_pack::discover_open_pack_dir().expect("bundled open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], false, Frames::default()).expect("open pack");
    assert!(game.lot().residential());
    assert!(game.mode_enabled(Mode::Buy) && game.mode_enabled(Mode::Build));

    // Lay out enabled Buy/Build buttons before registering an emergency so we
    // also cover stale pre-emergency button hits.
    game.render();
    let buy = button_at(&game, id::BUY);
    let build = button_at(&game, id::BUILD);

    patch_world(&mut game, |world| world.fires.push(77));
    let _ = game.take_sounds();

    // Stale pre-emergency clicks do nothing but, as the disabled buttons
    // they now are, error at the press (`0x5e4486`).
    for pt in [buy, build] {
        game.press(pt);
        game.release(pt);
        assert_eq!(game.mode(), Mode::Live);
        assert_eq!(played(&mut game), [sims_game::hud::ERROR]);
    }

    // Re-layout with emergency active: Buy/Build buttons have `command: None`
    // (disabled cell 3), while Live and Options remain enabled.
    game.render();
    for button_id in [id::BUY, id::BUILD] {
        let item = game
            .hud_items()
            .iter()
            .find(|i| matches!(i.kind, Kind::Button { id, .. } if id == button_id))
            .expect("edit mode button present");
        assert_eq!(item.command, None, "button {button_id} must be disabled");
    }
    for mode in [Mode::Buy, Mode::Build] {
        assert!(!game.mode_enabled(mode));
        game.hotkey_mode(mode);
        assert_eq!(game.mode(), Mode::Live, "{mode:?} hotkey must be ignored");
        game.set_mode(mode);
        assert_eq!(game.mode(), Mode::Live, "{mode:?} must not be entered");
    }
    assert!(game.take_sounds().is_empty(), "no refusal sound");

    // Water-tool and map_edit cheats obey the same emergency lock (and
    // `map_edit on` must never clear `world.fires` to unlock Buy/Build).
    if !game.cheat_console_open() {
        assert!(game.toggle_cheat_console());
    }
    for ch in "water_tool".chars() {
        assert!(game.cheat_console_char(ch));
    }
    let _ = game.cheat_console_submit().expect("water_tool parses");
    assert_eq!(game.mode(), Mode::Live);
    if !game.cheat_console_open() {
        assert!(game.toggle_cheat_console());
    }
    for ch in "map_edit on".chars() {
        assert!(game.cheat_console_char(ch));
    }
    let _ = game.cheat_console_submit().expect("map_edit on parses");
    assert!(
        !game.lot().world().fires.is_empty(),
        "map_edit on must not clear active emergencies"
    );
    assert!(!game.mode_enabled(Mode::Buy) && !game.mode_enabled(Mode::Build));
    game.hotkey_mode(Mode::Build);
    assert_eq!(game.mode(), Mode::Live);
    if !game.cheat_console_open() {
        assert!(game.toggle_cheat_console());
    }
    for ch in "map_edit off".chars() {
        assert!(game.cheat_console_char(ch));
    }
    let _ = game.cheat_console_submit().expect("map_edit off parses");
    game.close_cheat_console();

    // Options mode and Save / Neighborhood / Quit remain enabled (`+0x64` does
    // not gate them in 1.91).
    assert!(game.mode_enabled(Mode::Live));
    assert!(game.mode_enabled(Mode::Options));
    game.set_mode(Mode::Options);
    assert_eq!(game.mode(), Mode::Options);
    game.render();
    for expected in [
        sims_ui::command::Command::OptionsAction(sims_ui::command::OptionsAction::Save),
        sims_ui::command::Command::OptionsAction(sims_ui::command::OptionsAction::Neighborhood),
        sims_ui::command::Command::OptionsAction(sims_ui::command::OptionsAction::Quit),
    ] {
        assert!(
            game.hud_items()
                .iter()
                .any(|i| i.command.as_ref() == Some(&expected)),
            "Options action {expected:?} must stay enabled during an emergency"
        );
    }

    // Clearing `world.fires` immediately re-enables Buy and Build.
    game.set_mode(Mode::Live);
    patch_world(&mut game, |world| world.fires.clear());
    assert!(game.mode_enabled(Mode::Buy) && game.mode_enabled(Mode::Build));
    game.render();
    for button_id in [id::BUY, id::BUILD] {
        let item = game
            .hud_items()
            .iter()
            .find(|i| matches!(i.kind, Kind::Button { id, .. } if id == button_id))
            .expect("edit mode button present");
        assert!(
            item.command.is_some(),
            "button {button_id} must re-enable after fires clear"
        );
    }
    game.hotkey_mode(Mode::Buy);
    assert_eq!(game.mode(), Mode::Buy);
    game.hotkey_mode(Mode::Build);
    assert_eq!(game.mode(), Mode::Build);

    // Restoring a saved snapshot with an active emergency while currently in
    // Build mode drops back to Live mode and re-locks Buy/Build (`0x4f2510`).
    patch_world(&mut game, |world| world.fires.push(99));
    let saved_with_fire = game.lot().save().expect("save lot with active emergency");
    patch_world(&mut game, |world| world.fires.clear());
    game.set_mode(Mode::Build);
    assert_eq!(game.mode(), Mode::Build);
    game.restore(saved_with_fire)
        .expect("restore snapshot with active emergency");
    assert_eq!(game.mode(), Mode::Live);
    assert!(!game.mode_enabled(Mode::Buy) && !game.mode_enabled(Mode::Build));
}

/// The names of the sounds played since the last call.
fn played(game: &mut Game) -> Vec<String> {
    game.take_sounds()
        .into_iter()
        .filter_map(|s| match s {
            sims_vm::SoundEvent::Play { name, .. } => Some(name),
            _ => None,
        })
        .collect()
}
