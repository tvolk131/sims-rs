//! Resizing the shell, the Magic Town bar and the credits roll.

use super::*;

#[test]
fn neighborhood_shell_resizes_cleanly_across_non_native_viewports() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping neighborhood shell resize test");
        return;
    };
    let install = PathBuf::from(root);
    let (tmp_dir, saves_path) = temp_redb("resize");
    let dump_dir = std::env::var_os("SIMS_DUMP_NBHD_SHELL_DIR").map(PathBuf::from);
    if let Some(dir) = &dump_dir {
        std::fs::create_dir_all(dir).expect("create shell dump dir");
    }

    let mut shell =
        NeighborhoodShell::open(install, saves_path, 1, true, vec![3], Frames::default())
            .expect("NeighborhoodShell opens");

    let sizes = [
        [800i32, 600i32],
        [1024, 768],
        [800, 800],
        [960, 720],
        [1024, 860],
        [1440, 768],
    ];
    for size in sizes {
        let [w, h] = size;
        shell.resize(size);
        shell.leave();
        shell.render();

        let canvas = shell.canvas();
        assert_eq!((canvas.width, canvas.height), (w as usize, h as usize));

        if let Some(dir) = &dump_dir {
            let path = dir.join(format!("shell-nbhd-{w}x{h}.png"));
            std::fs::write(&path, sims_render::png::encode(canvas)).expect("write shell png");
        }

        // At every size > 800×600, outer margins outside the centered 800×600 map
        // and centered 800×52 top bar must have zero pure-black voids.
        if w > 800 || h > 600 {
            let [ox, oy] = shell.map().map_origin_for([w as u32, h as u32]);
            for y in 0..h {
                for x in 0..w {
                    let in_map = x >= ox && x < ox + 800 && y >= oy && y < oy + 600;
                    let in_bar = x >= ox && x < ox + 800 && y < sims_ui::neighborhood::BAR_HEIGHT;
                    if in_map || in_bar {
                        continue;
                    }
                    assert_ne!(
                        canvas.color[y as usize * w as usize + x as usize],
                        0,
                        "shell {w}x{h} has black void pixel at ({x}, {y})"
                    );
                }
            }
        }
    }

    // Hover Goth lot 5 near its interior at 1440×768, verify hover popup opens with
    // centered anchor, then test both resize outcomes for a stationary cursor:
    // 1. Small resize (1440×768 -> 1442×768) where the cursor stays on lot 5: preserves
    //    the open popup card and updates its anchor to the new centered origin.
    // 2. Large resize (1442×768 -> 1024×860) where lot 5 shifts away from the cursor:
    //    clears the stale lot 5 hover and stale popup card immediately.
    shell.resize([1440, 768]);
    let goth_lot = shell.map().lot(5).expect("Goth lot 5");
    let goth_anchor_1440 = {
        let [ox, oy] = shell.map().map_origin_for([1440, 768]);
        [ox + goth_lot.anchor[0], oy + goth_lot.anchor[1]]
    };
    let goth_rect_1440 = shell.map().lot_screen_rect(goth_lot, [1440, 768]);
    let mut goth_pt_1440 = None;
    'search: for y in (goth_rect_1440[1].max(sims_ui::neighborhood::BAR_HEIGHT)
        ..goth_rect_1440[3].min(768))
        .step_by(2)
    {
        for x in (goth_rect_1440[0].max(0)..goth_rect_1440[2].min(1440)).step_by(2) {
            if shell.map().hit_test([1440, 768], [x, y]) == Some(5)
                && shell.map().hit_test([1442, 768], [x, y]) == Some(5)
                && shell.map().hit_test([1024, 860], [x, y]) != Some(5)
            {
                goth_pt_1440 = Some([x, y]);
                break 'search;
            }
        }
    }
    let goth_pt_1440 = goth_pt_1440.expect("hit-testable Goth lot 5 pixel at 1440x768");
    assert!(shell.hover(goth_pt_1440));
    assert_eq!(shell.hovered_lot_id(), Some(5));
    assert!(shell.tick_shell(sims_game::neighborhood::HOVER_CARD_DELAY_US));
    assert_eq!(
        shell
            .neighborhood_state()
            .hovered_lot
            .as_ref()
            .expect("Goth popup visible at 1440x768")
            .anchor,
        goth_anchor_1440
    );

    // 1. Stationary cursor still hits Goth lot 5 after 1440×768 -> 1442×768 resize.
    shell.resize([1442, 768]);
    let goth_anchor_1442 = {
        let [ox, oy] = shell.map().map_origin_for([1442, 768]);
        let lot = shell.map().lot(5).expect("Goth lot 5");
        [ox + lot.anchor[0], oy + lot.anchor[1]]
    };
    assert_eq!(shell.hovered_lot_id(), Some(5));
    assert_eq!(
        shell
            .neighborhood_state()
            .hovered_lot
            .as_ref()
            .expect("Goth popup preserved when cursor stays on lot 5")
            .anchor,
        goth_anchor_1442,
        "open lot hover popup anchor must track centered map origin on resize"
    );

    // 2. Stationary cursor moves off Goth lot 5 after 1442×768 -> 1024×860 resize.
    shell.resize([1024, 860]);
    assert_ne!(
        shell.hovered_lot_id(),
        Some(5),
        "stale Goth lot 5 highlight must clear when resize moves lot away from cursor"
    );
    assert!(
        shell.neighborhood_state().hovered_lot.is_none(),
        "stale Goth lot 5 popup card must close when resize moves lot away from cursor"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

/// Magic Town's bar through the real shell: what the shell draws on the bar
/// is exactly `TravelChrome`'s native bar (no shell-added buttons or text),
/// Family Bin → choose household → map latches Move In down (`0x55478a`),
/// and the Sims logo switches to `music_magictown_credits` (`0x552f5d`) and
/// back to `music_magictown` on close (`0x552fc5`).
#[test]
fn magic_town_bar_is_native_through_the_shell_with_move_in_latch_and_credits_music() {
    use sims_ui::frame::{Frame, Rect};
    use sims_ui::travel::{
        TravelBarMode, TravelChrome, TravelCommand, TravelControl, TravelStrings,
    };
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping Magic Town bar shell test");
        return;
    };
    let install = PathBuf::from(root);
    let (tmp_dir, saves_path) = temp_redb("magic-bar");
    let mut shell = NeighborhoodShell::open(
        install.clone(),
        saves_path,
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("NeighborhoodShell opens");
    shell.resize([800, 600]);
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::MagicTown)
        .expect("switch to Magic Town");

    let content = sims_content::Install::detect(&install).expect("open install");
    let ui = sims_content::ui_graphics::UiGraphics::open(&content).expect("open UIGraphics");
    let art =
        sims_ui::travel::load_art(&ui, sims_content::ui_graphics::US_ENGLISH).expect("travel art");
    let strings = TravelStrings::load(&content, sims_content::ui_graphics::US_ENGLISH)
        .expect("travel strings");

    // The whole composited shell frame must be exactly the map (rendered
    // independently with the shell's options) under the native chrome:
    // a shell-drawn button, badge or chip anywhere (on the bar or below
    // it) is a mismatch.
    fn mismatches(actual: &Frame, expected: &Frame) -> (usize, Option<(i32, i32)>) {
        let (mut count, mut first) = (0, None);
        for y in 0..600 {
            for x in 0..800 {
                if actual.pixel(x, y) != expected.pixel(x, y) {
                    count += 1;
                    first.get_or_insert((x, y));
                }
            }
        }
        (count, first)
    }
    let assert_shell_frame_is_map_under_native_chrome =
        |shell: &mut NeighborhoodShell, label: &str| {
            // Off the bar, so no hover tooltip or hovered lot is drawn.
            shell.leave();
            shell.render();
            let state = shell.travel_state().clone();
            let shell_frame =
                Frame::from_packed(800, 600, shell.canvas().color.clone()).expect("shell frame");
            let mut canvas = sims_render::canvas::Canvas::new(800, 600, [0, 0, 0]);
            let options = sims_render::neighborhood::RenderOptions {
                viewport: [800, 600],
                hover_roofs_off: true,
                highlight_hovered: shell.should_highlight_hovered_lot(),
                water_frame: Some(shell.water_frame()),
                filter_frame: shell.water_frame(),
                show_occupancy_markers: state.mode == TravelBarMode::MoveIn,
                ..Default::default()
            };
            shell.map().render_into(&mut canvas, &options);
            let mut expected = Frame::from_packed(800, 600, canvas.color).expect("map frame");
            let layout = TravelChrome::new().draw(&mut expected, &state, &art, &strings);
            let (count, first) = mismatches(&shell_frame, &expected);
            assert_eq!(
                count, 0,
                "{label}: the shell frame differs from map + native chrome at {count} \
                 pixels, first at {first:?}"
            );
            // The guard is sensitive below the bar: a 20×10 chip at row 60
            // would fail it.
            let mut chipped = expected.clone();
            chipped.fill(
                Rect {
                    x: 100,
                    y: 60,
                    width: 20,
                    height: 10,
                },
                [200, 180, 40],
            );
            assert!(mismatches(&chipped, &expected).0 > 0);
            layout
        };

    let browse = assert_shell_frame_is_map_under_native_chrome(&mut shell, "browse");
    let mut controls: Vec<_> = browse.controls.iter().map(|c| c.control).collect();
    controls.sort_by_key(|c| format!("{c:?}"));
    assert_eq!(
        controls,
        vec![
            TravelControl::Bulldoze,
            TravelControl::Credits,
            TravelControl::ImportLot,
            TravelControl::MoveIn,
            TravelControl::ReturnHome,
            TravelControl::Web,
        ]
    );

    // Move In → Family Bin → choose a household → back on the map with
    // Move In held down.
    let move_in = browse
        .controls
        .iter()
        .find(|c| c.control == TravelControl::MoveIn)
        .expect("Move In");
    let pt = [
        move_in.rect.x + move_in.rect.width / 2,
        move_in.rect.y + move_in.rect.height / 2,
    ];
    // Magic Town's Move In acts on mouse-down (0x551e49, 0x5e4506): the bin
    // is open before the button is released.
    shell.press(pt);
    assert_eq!(
        shell.screen(),
        ScreenKind::FamilyBin,
        "Move In acts on press"
    );
    shell.release(pt);
    assert_eq!(shell.screen(), ScreenKind::FamilyBin);
    let chosen = shell.family_bin_entries()[0].id as u16;
    shell.start_move_in(chosen).expect("start Move-In");
    assert_eq!(shell.screen(), ScreenKind::Neighborhood);
    let placing = assert_shell_frame_is_map_under_native_chrome(&mut shell, "move-in");
    assert_eq!(shell.travel_state().mode, TravelBarMode::MoveIn);
    assert!(
        placing
            .controls
            .iter()
            .any(|c| c.control == TravelControl::MoveIn && c.active),
        "Move In must be latched while placing a family"
    );
    shell.escape();
    shell.render();
    assert_eq!(
        shell.travel_state().mode,
        TravelBarMode::Browse,
        "cancelling placement releases Move In"
    );

    // Credits music in and out.
    shell.render();
    shell.take_audio_inputs();
    shell.handle_travel_command(TravelCommand::OpenCredits);
    assert!(shell.credits_open());
    assert!(
        shell
            .take_audio_inputs()
            .contains(&Input::MusicMode(MusicMode::MagicTownCredits)),
        "Magic Town credits play music_magictown_credits"
    );
    shell.escape();
    assert!(!shell.credits_open());
    assert_eq!(
        shell.take_audio_inputs().last(),
        Some(&Input::MusicMode(MusicMode::MagicTown)),
        "closing credits restores music_magictown"
    );
    // The public close restores the station as well (0x552fc5).
    shell.handle_travel_command(TravelCommand::OpenCredits);
    shell.take_audio_inputs();
    shell.close_credits_modal();
    assert!(!shell.credits_open());
    assert_eq!(
        shell.take_audio_inputs(),
        vec![Input::MusicMode(MusicMode::MagicTown)],
        "close_credits_modal restores music_magictown"
    );
    // Closing when nothing is open changes no music.
    shell.close_credits_modal();
    assert!(shell.take_audio_inputs().is_empty());

    drop(shell);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

/// The Credits screen (vtable `0x66af1c`) through the shell, from the
/// install's own `GameData/Credits.iff`: the lines start 750 ms apart after
/// a 1 s lead, fade in at the bottom row, rise and fade out at the top row,
/// and the window closes itself after the last one (`0x50bbfd`). Escape,
/// Enter (`0x50bcbe`) and the OK button (`0x50bc93`) close it early. Every
/// close restores the map's music. No credit text is read by the test.
#[test]
fn credits_roll_rises_from_the_install_and_closes_by_key_button_and_end() {
    use sims_ui::credits::{self, Phase};
    use sims_ui::travel::TravelCommand;
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping credits roll shell test");
        return;
    };
    let (tmp_dir, saves_path) = temp_redb("credits-roll");
    let mut shell = NeighborhoodShell::open(
        PathBuf::from(root),
        saves_path,
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("NeighborhoodShell opens");
    shell.resize([800, 600]);
    shell.leave();
    shell.render();
    let map = shell.canvas().color.clone();
    let tick = |shell: &mut NeighborhoodShell, ms: u64| {
        for _ in 0..ms / credits::FRAME_MS {
            shell.tick_shell(credits::FRAME_MS * 1_000);
        }
    };
    let open = |shell: &mut NeighborhoodShell| {
        shell.take_audio_inputs();
        shell.handle_travel_command(TravelCommand::OpenCredits);
        assert!(shell.credits_open());
        assert_eq!(
            shell.take_audio_inputs().first(),
            Some(&Input::MusicMode(MusicMode::Credits)),
            "the credits play their own music"
        );
    };
    let closed_with_map_music = |shell: &mut NeighborhoodShell, how: &str| {
        assert!(!shell.credits_open(), "{how} closes the credits");
        assert_eq!(
            shell.take_audio_inputs().last(),
            Some(&Input::MusicMode(MusicMode::Neighborhood)),
            "{how} restores the map's music"
        );
    };

    // The lines, read now from the install.
    open(&mut shell);
    let roll = shell.credits().expect("credits");
    let layout = roll.layout();
    let lines = roll.lines().to_vec();
    assert!(lines.len() > 20, "Credits.iff gives many lines");
    let first = lines[0].start;
    for (i, line) in lines.iter().enumerate() {
        assert_eq!(line.phase, Phase::Waiting);
        assert_eq!(line.start, first + i as u64 * credits::LINE_MS);
        if line.text.is_empty() {
            assert_eq!(line.rect.width, 0);
        } else {
            assert!(line.rect.width > 0 && line.rect.height > 0);
            assert_eq!(line.rect.y, layout.bottom.y);
            assert_eq!(
                line.rect.x,
                layout.bottom.x + (layout.bottom.width - line.rect.width) / 2,
                "lines are centred in the bottom row"
            );
        }
    }
    assert!(lines.iter().any(|line| !line.text.is_empty()));

    // Nothing shows during the lead, but the window covers the map.
    tick(&mut shell, 600);
    assert!(
        shell
            .credits()
            .unwrap()
            .lines()
            .iter()
            .all(|line| line.phase == Phase::Waiting)
    );
    shell.render();
    let empty = shell.canvas().color.clone();
    let covered = map.iter().zip(&empty).filter(|(a, b)| a != b).count();
    assert!(covered > 400_000, "the window covers the map ({covered})");

    // The first line fades in, then rises.
    tick(&mut shell, credits::LEAD_MS - 600 + 60);
    assert_eq!(shell.credits().unwrap().lines()[0].phase, Phase::FadingIn);
    tick(&mut shell, credits::FADE_MS + 60);
    assert_eq!(shell.credits().unwrap().lines()[0].phase, Phase::Rising);
    tick(&mut shell, 2_000);
    let roll = shell.credits().unwrap();
    let line = roll
        .lines()
        .iter()
        .find(|line| !line.text.is_empty() && line.phase == Phase::Rising)
        .expect("a rising line");
    assert!(line.rect.y < layout.bottom.y && line.rect.y > layout.top.y);
    shell.render();
    let rising = shell.canvas().color.clone();
    assert_ne!(rising, empty, "rising lines are drawn");

    // A second open while it runs changes nothing (`0x552eff`).
    let before = shell.credits().unwrap().lines().to_vec();
    shell.take_audio_inputs();
    shell.handle_travel_command(TravelCommand::OpenCredits);
    assert_eq!(shell.credits().unwrap().lines(), before.as_slice());
    assert!(shell.take_audio_inputs().is_empty());

    // Following the window's size at once, before any tick.
    shell.resize([1024, 768]);
    let roll = shell.credits().unwrap();
    assert_eq!(roll.size(), [1024, 768]);
    assert_eq!(roll.layout().bottom.y, 768 - 200);
    shell.resize([800, 600]);
    assert_eq!(shell.credits().unwrap().layout(), layout);

    // Escape and Enter close it.
    shell.escape();
    closed_with_map_music(&mut shell, "Escape");
    open(&mut shell);
    shell.key_enter();
    closed_with_map_music(&mut shell, "Enter");

    // The OK button closes it on release over it; a press elsewhere or a
    // release off it does not.
    open(&mut shell);
    let button = shell.credits().unwrap().layout().button;
    let ok = [button.x + button.width / 2, button.y + button.height / 2];
    shell.press([20, 20]);
    shell.release([20, 20]);
    assert!(shell.credits_open(), "a click off the button is ignored");
    shell.press(ok);
    shell.release([20, 20]);
    assert!(shell.credits_open(), "a release off the button is ignored");
    shell.hover(ok);
    shell.press(ok);
    assert!(shell.credits_open(), "the button acts on release");
    shell.release(ok);
    closed_with_map_music(&mut shell, "OK");

    // Left alone, it closes itself once the last line has faded out at the
    // top row: 400 ms of fade in, the rise from row to row at 0.035 px/ms,
    // then 400 ms of fade out.
    open(&mut shell);
    let roll = shell.credits().unwrap();
    let start = roll.lines()[0].start - credits::LEAD_MS;
    let last = roll.lines().last().unwrap().start - start;
    let rise_ms = (f64::from(layout.bottom.y - layout.top.y) / 0.035) as u64;
    let expected = last + credits::FADE_MS + rise_ms + credits::FADE_MS;
    let mut elapsed = 0;
    while shell.credits_open() {
        assert!(elapsed < expected + 2_000, "the credits never end");
        shell.tick_shell(credits::FRAME_MS * 1_000);
        elapsed += credits::FRAME_MS;
    }
    assert!(
        elapsed.abs_diff(expected) <= 200,
        "the credits end {elapsed} ms after opening, expected about {expected}"
    );
    closed_with_map_music(&mut shell, "the end");

    // Leaving the map takes it down.
    open(&mut shell);
    shell.open_family_bin();
    assert!(
        !shell.credits_open(),
        "the Family Bin takes the credits down"
    );

    drop(shell);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}
