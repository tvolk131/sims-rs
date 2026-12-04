//! The Door and Window Tools in Build Mode (`0x4cea33`): with either chosen
//! the walls down or cut away hide no door or window, and choosing either
//! leaves the Roof view for walls up (`0x4cf0c9`).

use super::*;

fn open_pack() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game
}

fn flag(game: &mut Game) -> bool {
    game.render();
    game.view.camera.focus.door_or_window_tool
}

#[test]
fn the_flag_is_set_in_build_mode_with_the_door_or_window_tool_only() {
    let mut game = open_pack();
    assert!(!flag(&mut game), "Live Mode");
    game.set_mode(Mode::Build);
    for (tool, on) in [
        (BuildTool::Hand, false),
        (BuildTool::Doors, true),
        (BuildTool::Wall, false),
        (BuildTool::Windows, true),
        (BuildTool::Floor, false),
        (BuildTool::Wallpaper, false),
        (BuildTool::Doors, true),
    ] {
        game.select_build_tool(tool);
        assert_eq!(flag(&mut game), on, "{tool:?}");
    }
    // The other modes clear the flag, even with the Door Tool still noted
    // (`0x4cea33` reads the panel's mode first).
    for mode in [Mode::Live, Mode::Buy] {
        game.set_mode(mode);
        assert!(!flag(&mut game), "{mode:?}");
        game.hud.build_state.tool = Some(BuildTool::Doors);
        assert!(!flag(&mut game), "{mode:?} with the Door Tool noted");
    }
}

#[test]
fn choosing_the_door_or_window_tool_leaves_the_roof_view_for_walls_up() {
    let mut game = open_pack();
    game.set_mode(Mode::Build);
    // Other tools keep the Roof view.
    game.set_roof_view(true);
    for tool in [BuildTool::Hand, BuildTool::Wall, BuildTool::Roof] {
        game.select_build_tool(tool);
        assert!(game.roof_view(), "{tool:?}");
        game.render();
        assert!(
            game.hud.controls.camera.roof,
            "{tool:?}: the Roof radio stays lit"
        );
    }
    for tool in [BuildTool::Doors, BuildTool::Windows] {
        game.set_roof_view(true);
        game.render();
        assert!(
            game.hud.controls.camera.roof,
            "{tool:?}: the Roof radio is lit"
        );
        game.select_build_tool(tool);
        assert!(!game.roof_view(), "{tool:?}");
        assert_eq!(game.view.camera.walls, Walls::Up, "{tool:?}");
        // The panel's radio follows: Walls Up lit, Roof not.
        game.render();
        let radio = &game.hud.controls.camera;
        assert!(!radio.roof, "{tool:?}: the Roof radio goes out");
        assert_eq!(radio.walls, UiWalls::Up, "{tool:?}");
    }
    // Without the Roof view the walls are left as they are.
    assert!(game.apply(Move::Walls(Walls::Down)));
    game.select_build_tool(BuildTool::Doors);
    assert_eq!(game.view.camera.walls, Walls::Down);
}

/// The objects that hide with the walls and the frame drew.
fn walled_drawn(game: &mut Game, walled: &[u16]) -> Vec<u16> {
    game.render();
    walled
        .iter()
        .copied()
        .filter(|&id| game.canvas.drawn(id).is_some())
        .collect()
}

#[test]
fn installed_doors_and_windows_stay_drawn_under_the_door_and_window_tools() {
    let Some(install) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("SIMS_INSTALL is unset. Skipping the installed door and window tool test.");
        return;
    };
    let mut game = Game::open(&Options {
        house: goth_house(&install),
        install,
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("installed lot");
    game.resize([800, 600]);
    let walled: Vec<u16> = game
        .lot
        .world()
        .objects
        .iter()
        .filter(|(_, o)| sims_render::cutaway::hides_with_walls(&o.data))
        .map(|(&id, _)| id)
        .collect();
    assert!(!walled.is_empty(), "the house has doors and windows");

    assert!(game.apply(Move::Walls(Walls::Up)) || game.view.camera.walls == Walls::Up);
    let up = walled_drawn(&mut game, &walled);
    assert!(!up.is_empty(), "the walls up draw them");
    // Where each is drawn, for the cutaway's pointer below.
    let middles: Vec<[i32; 2]> = up
        .iter()
        .filter_map(|&id| game.canvas.drawn(id))
        .map(|[left, top, right, bottom]| [(left + right) / 2, (top + bottom) / 2])
        .collect();

    // Walls down: Live Mode hides them, Build Mode's Door and Window Tools
    // draw every one the walls up draw, and the other tools hide them.
    assert!(game.apply(Move::Walls(Walls::Down)));
    let down = walled_drawn(&mut game, &walled);
    assert!(down.len() < up.len(), "Live Mode, walls down");
    game.set_mode(Mode::Build);
    for (tool, on) in [
        (BuildTool::Doors, true),
        (BuildTool::Wall, false),
        (BuildTool::Windows, true),
        (BuildTool::Hand, false),
        (BuildTool::Doors, true),
    ] {
        game.select_build_tool(tool);
        let drawn = walled_drawn(&mut game, &walled);
        if on {
            assert_eq!(drawn, up, "{tool:?}, walls down");
        } else {
            assert_eq!(drawn, down, "{tool:?}, walls down");
        }
    }
    // Leaving Build Mode with the Door Tool chosen hides them again.
    for mode in [Mode::Buy, Mode::Live] {
        game.set_mode(mode);
        assert_eq!(walled_drawn(&mut game, &walled), down, "{mode:?}");
    }

    // The cutaway cuts around the pointer: point at each door or window in
    // turn until the cut hides some. The tools then draw them all.
    assert!(game.apply(Move::Walls(Walls::Cutaway)));
    game.set_mode(Mode::Build);
    game.select_build_tool(BuildTool::Hand);
    let pointed = middles.iter().copied().find(|&point| {
        game.hover(point);
        walled_drawn(&mut game, &walled).len() < up.len()
    });
    let point = pointed.expect("the cutaway hides a door or window under the pointer");
    for tool in [BuildTool::Doors, BuildTool::Windows] {
        game.select_build_tool(tool);
        game.hover(point);
        assert_eq!(walled_drawn(&mut game, &walled), up, "{tool:?}, cutaway");
    }
    game.select_build_tool(BuildTool::Hand);
    game.hover(point);
    assert!(
        walled_drawn(&mut game, &walled).len() < up.len(),
        "Hand, cutaway"
    );
}
