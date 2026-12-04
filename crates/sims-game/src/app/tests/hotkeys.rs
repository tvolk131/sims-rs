//! Escape on a dirty lot, the native lot hotkey table, text-input guards and held modifiers.

use super::*;

#[test]
fn lot_escape_never_exits_dirty_lot_in_standalone_or_shell() {
    // 1. Standalone desktop mode: dirty the lot, then drive `App::handle_escape_key`
    //    directly through Build tool cancel and plain Live Escape.
    let (mut app, _) = open_pack_standalone_app();
    {
        let game = app.session.game_mut().expect("standalone game");
        assert_eq!(game.run(1), 1, "stepping the lot marks it dirty");
        assert!(game.dirty(), "lot must be dirty before Escape test");
        game.set_mode(Mode::Build);
        game.select_build_tool(sims_ui::command::BuildTool::Wall);
    }
    assert!(
        !app.handle_escape_key(),
        "first desktop Escape cancels Build tool and must not exit"
    );
    assert!(
        !app.handle_escape_key(),
        "second desktop Escape on a dirty Standalone lot must not exit"
    );
    {
        let game = app.session.game_mut().expect("standalone game");
        game.set_mode(Mode::Live);
    }
    assert!(
        !app.handle_escape_key(),
        "plain Live Escape on a dirty Standalone lot must not exit"
    );
    assert!(
        app.session.game().expect("standalone game").dirty(),
        "unsaved dirty state must remain intact after Lot Escape"
    );

    // 2. Shell desktop mode (when SIMS_INSTALL is present): verify Escape on a
    //    dirty Shell lot also goes through `App::handle_escape_key` without exiting.
    if let Some(install) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) {
        struct TempDirGuard(PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let unique = format!(
            "sims-game-shell-escape-test-{}-{}",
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
        let lot_id = shell
            .stored_neighborhood()
            .families
            .values()
            .find_map(|f| (f.house > 0).then_some(f.house as u32))
            .expect("at least one occupied house in neighborhood slot 1");
        shell.enter_lot(lot_id).expect("enter lot");
        shell.resize([800, 600]);
        let mut shell_app = test_app(Session::Shell(Box::new(shell)));
        {
            let game = shell_app.session.game_mut().expect("shell lot game");
            assert_eq!(game.run(1), 1, "stepping the shell lot marks it dirty");
            assert!(game.dirty(), "shell lot must be dirty before Escape test");
        }
        assert!(
            !shell_app.handle_escape_key(),
            "plain Live Escape on a dirty Shell lot must not exit"
        );
        assert!(
            shell_app.session.game().expect("shell lot game").dirty(),
            "unsaved dirty state must remain intact on Shell lot after Escape"
        );
    }
}

#[test]
fn native_lot_hotkey_table_matches_sims_1_91() {
    let unid = PhysicalKey::Code(KeyCode::KeyA);
    let ch = |s: &str| Key::Character(s.into());

    // Pause: backquote / tilde / physical Backquote / P (non-repeat only).
    assert_eq!(
        classify_lot_hotkey(&ch("`"), unid, false, false, false, false),
        Some(LotHotkey::TogglePause)
    );
    assert_eq!(
        classify_lot_hotkey(&ch("~"), unid, false, true, false, false),
        Some(LotHotkey::TogglePause)
    );
    assert_eq!(
        classify_lot_hotkey(
            &ch("§"),
            PhysicalKey::Code(KeyCode::Backquote),
            false,
            false,
            false,
            false
        ),
        Some(LotHotkey::TogglePause)
    );
    assert_eq!(
        classify_lot_hotkey(&ch("p"), unid, false, false, false, false),
        Some(LotHotkey::TogglePause)
    );
    assert_eq!(
        classify_lot_hotkey(&ch("P"), unid, false, true, false, false),
        Some(LotHotkey::TogglePause)
    );
    assert_eq!(
        classify_lot_hotkey(&ch("p"), unid, false, false, false, true),
        None
    );

    // Speed 1 / 2 / 3 (NOT walls!).
    assert_eq!(
        classify_lot_hotkey(&ch("1"), unid, false, false, false, false),
        Some(LotHotkey::SetSpeed(Speed::Normal))
    );
    assert_eq!(
        classify_lot_hotkey(&ch("2"), unid, false, false, false, false),
        Some(LotHotkey::SetSpeed(Speed::Fast))
    );
    assert_eq!(
        classify_lot_hotkey(&ch("3"), unid, false, false, false, false),
        Some(LotHotkey::SetSpeed(Speed::Ultra))
    );

    // Modes & panels: F1-F5 + F10, plus Ctrl+S save.
    assert_eq!(
        classify_lot_hotkey(&Key::Named(NamedKey::F1), unid, false, false, false, false),
        Some(LotHotkey::Mode(Mode::Live))
    );
    assert_eq!(
        classify_lot_hotkey(&Key::Named(NamedKey::F2), unid, false, false, false, false),
        Some(LotHotkey::Mode(Mode::Buy))
    );
    assert_eq!(
        classify_lot_hotkey(&Key::Named(NamedKey::F3), unid, false, false, false, false),
        Some(LotHotkey::Mode(Mode::Build))
    );
    assert_eq!(
        classify_lot_hotkey(&Key::Named(NamedKey::F4), unid, false, false, false, false),
        Some(LotHotkey::OpenCameraStrip)
    );
    assert_eq!(
        classify_lot_hotkey(&Key::Named(NamedKey::F5), unid, false, false, false, false),
        Some(LotHotkey::Mode(Mode::Options))
    );
    assert_eq!(
        classify_lot_hotkey(&Key::Named(NamedKey::F10), unid, false, false, false, false),
        Some(LotHotkey::TogglePanel)
    );
    assert_eq!(
        classify_lot_hotkey(&ch("s"), unid, true, false, false, false),
        Some(LotHotkey::QuickSave)
    );

    // Alt chords never fire lot hotkeys (protects Alt+F4 at 0x4d1725 & OS shortcuts).
    assert_eq!(
        classify_lot_hotkey(&Key::Named(NamedKey::F4), unid, false, false, true, false),
        None
    );
    assert_eq!(
        classify_lot_hotkey(&Key::Named(NamedKey::F1), unid, false, false, true, false),
        None
    );
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::ArrowLeft),
            unid,
            false,
            false,
            true,
            false
        ),
        None
    );
    assert_eq!(
        classify_lot_hotkey(&ch("p"), unid, false, false, true, false),
        None
    );

    // Arrows scroll without Shift; Shift+Left/Right rotate camera (0x4d1600..0x4d1634).
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::ArrowLeft),
            unid,
            false,
            false,
            false,
            false
        ),
        Some(LotHotkey::Move(Move::Scroll([64, 0])))
    );
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::ArrowRight),
            unid,
            false,
            false,
            false,
            false
        ),
        Some(LotHotkey::Move(Move::Scroll([-64, 0])))
    );
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::ArrowLeft),
            unid,
            false,
            true,
            false,
            false
        ),
        Some(LotHotkey::Move(Move::Rotate(false)))
    );
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::ArrowRight),
            unid,
            false,
            true,
            false,
            false
        ),
        Some(LotHotkey::Move(Move::Rotate(true)))
    );
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::ArrowUp),
            unid,
            false,
            true,
            false,
            false
        ),
        None
    );
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::ArrowDown),
            unid,
            false,
            true,
            false,
            false
        ),
        None
    );

    // Sim selection, camera, walls, floor, zoom, rotate, snapshot, catalog paging.
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::Space),
            unid,
            false,
            false,
            false,
            false
        ),
        Some(LotHotkey::NextSim)
    );
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::Enter),
            unid,
            false,
            false,
            false,
            false
        ),
        Some(LotHotkey::CentreSelectedSim)
    );
    assert_eq!(
        classify_lot_hotkey(&Key::Named(NamedKey::Tab), unid, false, false, false, false),
        Some(LotHotkey::ToggleFloor)
    );
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::Home),
            unid,
            false,
            false,
            false,
            false
        ),
        Some(LotHotkey::StepWalls(true))
    );
    assert_eq!(
        classify_lot_hotkey(&Key::Named(NamedKey::End), unid, false, false, false, false),
        Some(LotHotkey::StepWalls(false))
    );
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::PageUp),
            unid,
            false,
            false,
            false,
            false
        ),
        Some(LotHotkey::StepFloor(true))
    );
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::PageDown),
            unid,
            false,
            false,
            false,
            false
        ),
        Some(LotHotkey::StepFloor(false))
    );
    assert_eq!(
        classify_lot_hotkey(&ch("+"), unid, false, true, false, false),
        Some(LotHotkey::Move(Move::ZoomIn))
    );
    assert_eq!(
        classify_lot_hotkey(&ch("="), unid, false, false, false, false),
        Some(LotHotkey::Move(Move::ZoomIn))
    );
    assert_eq!(
        classify_lot_hotkey(
            &ch("+"),
            PhysicalKey::Code(KeyCode::NumpadAdd),
            false,
            false,
            false,
            false
        ),
        Some(LotHotkey::Move(Move::ZoomIn))
    );
    assert_eq!(
        classify_lot_hotkey(&ch("-"), unid, false, false, false, false),
        Some(LotHotkey::Move(Move::ZoomOut))
    );
    assert_eq!(
        classify_lot_hotkey(&ch("_"), unid, false, true, false, false),
        Some(LotHotkey::Move(Move::ZoomOut))
    );
    assert_eq!(
        classify_lot_hotkey(
            &ch("-"),
            PhysicalKey::Code(KeyCode::NumpadSubtract),
            false,
            false,
            false,
            false
        ),
        Some(LotHotkey::Move(Move::ZoomOut))
    );
    assert_eq!(
        classify_lot_hotkey(&ch(","), unid, false, false, false, false),
        Some(LotHotkey::RotateHeldOrCamera(false))
    );
    assert_eq!(
        classify_lot_hotkey(&ch("<"), unid, false, true, false, false),
        Some(LotHotkey::RotateHeldOrCamera(false))
    );
    assert_eq!(
        classify_lot_hotkey(&ch("."), unid, false, false, false, false),
        Some(LotHotkey::RotateHeldOrCamera(true))
    );
    assert_eq!(
        classify_lot_hotkey(&ch(">"), unid, false, true, false, false),
        Some(LotHotkey::RotateHeldOrCamera(true))
    );
    // The lot's character handler does not rotate on `[` or `]`
    // (0x4d0ef0: they fall through to 0x5dd809).
    assert_eq!(
        classify_lot_hotkey(&ch("["), unid, false, false, false, false),
        None
    );
    assert_eq!(
        classify_lot_hotkey(&ch("]"), unid, false, false, false, false),
        None
    );
    assert_eq!(
        classify_lot_hotkey(&ch("/"), unid, false, false, false, false),
        Some(LotHotkey::CycleHeldSlot)
    );
    assert_eq!(
        classify_lot_hotkey(&ch("?"), unid, false, true, false, false),
        Some(LotHotkey::CycleHeldSlot)
    );
    assert_eq!(
        classify_lot_hotkey(&ch("c"), unid, false, false, false, false),
        Some(LotHotkey::Photo)
    );
    assert_eq!(
        classify_lot_hotkey(&ch("z"), unid, false, false, false, false),
        Some(LotHotkey::CatalogPage(-1))
    );
    assert_eq!(
        classify_lot_hotkey(&ch("x"), unid, false, false, false, false),
        Some(LotHotkey::CatalogPage(1))
    );
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::Delete),
            unid,
            false,
            false,
            false,
            false
        ),
        Some(LotHotkey::SellHeld)
    );
    assert_eq!(
        classify_lot_hotkey(
            &Key::Named(NamedKey::Backspace),
            unid,
            false,
            false,
            false,
            false
        ),
        Some(LotHotkey::SellHeld)
    );
    assert_eq!(
        classify_lot_hotkey(&ch("z"), unid, true, false, false, false),
        Some(LotHotkey::Undo)
    );
    assert_eq!(
        classify_lot_hotkey(&ch("z"), unid, true, true, false, false),
        Some(LotHotkey::Redo)
    );
    assert_eq!(
        classify_lot_hotkey(&ch("y"), unid, true, false, false, false),
        Some(LotHotkey::Redo)
    );
    // Ctrl+P / Ctrl+1 / Ctrl+C never fire bare Lot hotkeys.
    assert_eq!(
        classify_lot_hotkey(&ch("p"), unid, true, false, false, false),
        None
    );
    assert_eq!(
        classify_lot_hotkey(&ch("1"), unid, true, false, false, false),
        None
    );
    assert_eq!(
        classify_lot_hotkey(&ch("c"), unid, true, false, false, false),
        None
    );
}

#[test]
fn text_input_guard_suppresses_hotkeys_in_all_five_text_surfaces() {
    let none = KeyboardFocus::default();
    assert!(!lot_hotkeys_blocked(none));
    assert!(coop_toggle_allowed(none));
    assert!(cheat_toggle_allowed(none));

    for focus in [
        KeyboardFocus {
            save_manager_open: true,
            ..none
        },
        KeyboardFocus {
            travel_dialog_open: true,
            ..none
        },
        KeyboardFocus {
            shop_open: true,
            ..none
        },
        KeyboardFocus {
            phonebook_open: true,
            ..none
        },
        KeyboardFocus {
            book_open: true,
            ..none
        },
        KeyboardFocus {
            destination_picker_open: true,
            ..none
        },
        KeyboardFocus {
            has_dialog: true,
            ..none
        },
        KeyboardFocus {
            has_non_modal_entry: true,
            ..none
        },
        KeyboardFocus {
            album_open: true,
            ..none
        },
        KeyboardFocus {
            create_family: true,
            ..none
        },
    ] {
        assert!(lot_hotkeys_blocked(focus));
        assert!(
            !coop_toggle_allowed(focus),
            "F6/Ctrl+M co-op toggle must stay blocked under {focus:?}"
        );
        assert!(
            !cheat_toggle_allowed(focus),
            "Ctrl+Shift+C cheat toggle must stay blocked under {focus:?}"
        );
    }

    // Open Cheat Console blocks bare lot hotkeys and F6/Ctrl+M co-op toggle,
    // while still allowing Ctrl+Shift+C to close the console itself.
    let console = KeyboardFocus {
        cheat_console_open: true,
        ..none
    };
    assert!(lot_hotkeys_blocked(console));
    assert!(!coop_toggle_allowed(console));
    assert!(cheat_toggle_allowed(console));

    // Co-op lobby blocks bare lot hotkeys and cheat toggle while still
    // allowing F6/Ctrl+M to close the lobby itself.
    let coop = KeyboardFocus {
        coop_lobby_open: true,
        ..none
    };
    assert!(lot_hotkeys_blocked(coop));
    assert!(coop_toggle_allowed(coop));
    assert!(!cheat_toggle_allowed(coop));
}

#[test]
fn focus_loss_clears_held_modifiers() {
    let (mut app, _) = open_pack_standalone_app();
    app.shift_held = true;
    app.ctrl_or_cmd_held = true;
    app.alt_held = true;
    if let Some(game) = app.session.game_mut() {
        game.set_shift(true);
        game.set_ctrl(true);
    }

    app.handle_focus_change(false);

    assert!(!app.shift_held, "blur must clear Shift modifier");
    assert!(!app.ctrl_or_cmd_held, "blur must clear Ctrl/Cmd modifier");
    assert!(!app.alt_held, "blur must clear Alt modifier");
}

/// An open pie menu takes Tab and Space before the lot's hotkeys
/// (`cWinLive` key handler `0x51ba1c` while the menu runs modally): Tab
/// pages it instead of stepping the floor, Space cycles the Sim and opens
/// the pie again at the same press, and a held key's repeats do the same
/// again (the window manager makes a key down of each `WM_KEYDOWN`,
/// 0x5d678c, repeats too). With no pie open both are the lot's floor and
/// next-Sim keys again.
#[test]
fn an_open_pie_takes_tab_and_space_before_the_lot_hotkeys() {
    let (mut app, _) = open_pack_standalone_app();
    let unid = PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified);
    let error = |game: &mut Game| {
        game.take_sounds()
            .iter()
            .any(|s| matches!(s, sims_vm::SoundEvent::Play { name, .. } if name == "UI_error"))
    };
    let point = {
        let game = app.session.game_mut().expect("standalone game");
        assert_eq!(game.run(1), 1);
        game.render();
        let point = (40..440)
            .step_by(8)
            .flat_map(|y| (40..760).step_by(8).map(move |x| [x, y]))
            .find(|&pt| {
                game.under(pt)
                    .is_some_and(|id| game.lot().world().objects[&id].person.is_none())
            })
            .expect("an object on the open-pack lot");
        let _ = game.press(point);
        let _ = game.release(point);
        assert!(game.menu().is_some(), "the press opens the object's pie");
        let _ = game.take_sounds();
        point
    };
    let level = app.session.game_mut().unwrap().view.camera.level;

    // Tab, and its repeat, stay with the pie and page it twice, each run
    // of the menu showing it with its sound: no floor step, no UI_error
    // from the floor-up test.
    app.key(&Key::Named(NamedKey::Tab), unid, false);
    app.key(&Key::Named(NamedKey::Tab), unid, true);
    {
        let game = app.session.game_mut().unwrap();
        assert!(game.menu().is_some(), "Tab keeps the pie open");
        assert_eq!(game.view.camera.level, level);
        let sounds = game.take_sounds();
        let played = |want: &str| {
            sounds
                .iter()
                .filter(|s| matches!(s, sims_vm::SoundEvent::Play { name, .. } if name == want))
                .count()
        };
        assert_eq!(
            played(sims_ui::pie::SOUNDS[0]),
            2,
            "the press and its repeat"
        );
        assert_eq!(
            played("UI_error"),
            0,
            "Tab with a pie open reached the floor key"
        );
    }

    // Space: the next Sim, and the same press opens the pie for them; its
    // repeat does it again, for the Sim after.
    let first = app.session.game_mut().unwrap().lot().world().selected();
    app.key(&Key::Named(NamedKey::Space), unid, false);
    let second = {
        let game = app.session.game_mut().unwrap();
        let second = game.lot().world().selected();
        assert_ne!(second, first, "Space selects the next Sim");
        let menu = game.menu().expect("the press opens the pie again");
        assert_eq!((Some(menu.person), menu.opened_at()), (second, point));
        second
    };
    app.key(&Key::Named(NamedKey::Space), unid, true);
    let second = {
        let game = app.session.game_mut().unwrap();
        let third = game.lot().world().selected();
        assert_ne!(third, second, "a held Space's repeat selects the next Sim");
        let menu = game.menu().expect("the repeat opens the pie again");
        assert_eq!((Some(menu.person), menu.opened_at()), (third, point));
        assert!(game.close_menu());
        let _ = game.take_sounds();
        third
    };

    // No pie: Tab is the floor key again (Live Mode's floor-up test plays
    // UI_error on the open pack's one-storey lot), Space the next-Sim key.
    app.key(&Key::Named(NamedKey::Tab), unid, false);
    assert!(error(app.session.game_mut().unwrap()));
    // The Live tool's Space acts only as the first key down since a key
    // was let go (`[lot+0x170] == 1`): the lot counts it.
    app.key_downs.release();
    app.key(&Key::Named(NamedKey::Space), unid, false);
    let game = app.session.game_mut().unwrap();
    assert_ne!(
        game.lot().world().selected(),
        second,
        "Space cycles the Sim"
    );
    assert!(game.menu().is_none(), "Space with no pie opens none");
}

/// The Live tool (0x48de56) takes `n` and `N` (0x48de7f) as it takes
/// Space (0x48de94), without centring, and only as the first key down
/// since a key was let go (`[lot+0x170] == 1`: 0x4d12e1 counts every key
/// down, repeats too, and 0x4d18b8 sets it to 0 on any key up).
#[test]
fn n_selects_the_next_sim_and_only_a_first_key_down_does() {
    let unid = PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified);
    for c in ["n", "N"] {
        assert_eq!(
            classify_lot_hotkey(
                &Key::Character(c.into()),
                unid,
                false,
                c == "N",
                false,
                false
            ),
            Some(LotHotkey::NextSimInPlace),
            "{c}"
        );
    }
    let mut downs = KeyDowns::default();
    assert!(!downs.first());
    downs.press();
    assert!(downs.first(), "a lone key");
    downs.press();
    assert!(!downs.first(), "a repeat, or Shift then `N`");
    downs.release();
    downs.press();
    assert!(downs.first(), "a key up starts the count again");

    // Through the app: Shift held, then `N`, does nothing; `n` alone
    // selects the next Sim; held down, its repeats do nothing more.
    let (mut app, _) = open_pack_standalone_app();
    let selected = |app: &App| app.session.game().and_then(|g| g.local_selected_sim());
    let first = selected(&app);
    app.key_downs = KeyDowns::default();
    app.key(&Key::Named(NamedKey::Shift), unid, false);
    app.key(&Key::Character("N".into()), unid, false);
    assert_eq!(selected(&app), first, "Shift+N: the count is 2");
    app.key_downs.release();
    app.key(&Key::Character("n".into()), unid, false);
    let second = selected(&app);
    assert_ne!(second, first, "a lone `n` selects the next Sim");
    app.key(&Key::Character("n".into()), unid, true);
    assert_eq!(selected(&app), second, "a repeat does nothing");

    // An open pie has the keyboard (0x51ba1c): `n` neither closes it nor
    // changes the Sim, and is not counted, so the first key after it acts.
    app.key_downs.release();
    {
        let game = app.session.game_mut().unwrap();
        game.render();
        let point = (40..440)
            .step_by(8)
            .flat_map(|y| (40..760).step_by(8).map(move |x| [x, y]))
            .find(|&pt| {
                game.under(pt)
                    .is_some_and(|id| game.lot().world().objects[&id].person.is_none())
            })
            .expect("an object on the open-pack lot");
        let _ = game.press(point);
        let _ = game.release(point);
        assert!(game.menu().is_some(), "the press opens the object's pie");
    }
    app.key(&Key::Character("n".into()), unid, false);
    {
        let game = app.session.game().unwrap();
        assert!(game.menu().is_some(), "`n` leaves the pie open");
        assert_eq!(game.local_selected_sim(), second);
    }
    assert_eq!(
        app.key_downs,
        KeyDowns::default(),
        "the pie's key is not counted"
    );
}

/// While the picker runs a pie modally (0x5dab4b) the pie has the
/// keyboard: its `OnKeyDown` (0x5eb332) sends the key to the Live panel
/// (0x51ba1c), which swallows all but Tab, Escape and Space, and nothing
/// reaches the lot window's `OnKeyDown` (0x4d12b1), `OnChar` (0x4d0ef0)
/// or `OnKeyUp` (0x4d18aa), nor the root window's (0x5d7ac3). So modes,
/// F-keys, speed, pause, camera and the other lot hotkeys do nothing,
/// nothing is counted toward `[lot+0x170]`, a key up does not reset the
/// count, and `Ctrl+Shift+C` opens no cheat console.
#[test]
fn an_open_pie_keeps_every_other_key_from_the_lot() {
    let (mut app, _) = open_pack_standalone_app();
    let unid = PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified);
    let backquote = PhysicalKey::Code(KeyCode::Backquote);
    {
        let game = app.session.game_mut().expect("standalone game");
        assert_eq!(game.run(1), 1);
        game.render();
        let point = (40..440)
            .step_by(8)
            .flat_map(|y| (40..760).step_by(8).map(move |x| [x, y]))
            .find(|&pt| {
                game.under(pt)
                    .is_some_and(|id| game.lot().world().objects[&id].person.is_none())
            })
            .expect("an object on the open-pack lot");
        let _ = game.press(point);
        let _ = game.release(point);
        assert!(game.menu().is_some(), "the press opens the object's pie");
    }
    let state = |app: &mut App| {
        let game = app.session.game_mut().unwrap();
        (
            game.mode(),
            game.speed(),
            game.paused(),
            game.view.camera,
            game.lot().world().selected(),
            game.camera_strip_open(),
        )
    };
    let before = state(&mut app);

    // A key held from before the pie opened: its key up during the pie
    // does not reach the lot, so the count stays.
    app.key_downs = KeyDowns::default();
    app.key_downs.press();
    app.release_lot_key();
    assert!(
        app.key_downs.first(),
        "a key up the pie takes resets nothing"
    );

    for (key, physical) in [
        (Key::Named(NamedKey::F2), unid),
        (Key::Named(NamedKey::F3), unid),
        (Key::Named(NamedKey::F4), unid),
        (Key::Named(NamedKey::F5), unid),
        (Key::Named(NamedKey::F10), unid),
        (Key::Named(NamedKey::ArrowLeft), unid),
        (Key::Named(NamedKey::PageUp), unid),
        (Key::Named(NamedKey::Enter), unid),
        (Key::Character("3".into()), unid),
        (Key::Character("p".into()), unid),
        (Key::Character("`".into()), backquote),
        (Key::Character("+".into()), unid),
        (Key::Character(",".into()), unid),
        (Key::Character("n".into()), unid),
        // `Z` in any case, and F11, go to 0x51ba42's signal 0xd8, which no
        // listener takes: nothing happens (#727).
        (Key::Character("z".into()), unid),
        (Key::Character("Z".into()), unid),
        (Key::Named(NamedKey::F11), unid),
        // The lot's `q`, `s` and `v` (0x4d0ef0) are its window's.
        (Key::Character("q".into()), unid),
        (Key::Character("s".into()), unid),
        (Key::Character("v".into()), unid),
    ] {
        // A held key's repeats are key downs the pie swallows as well.
        for repeat in [false, true] {
            app.key(&key, physical, repeat);
            let game = app.session.game_mut().unwrap();
            assert!(game.menu().is_some(), "{key:?} leaves the pie open");
            assert!(!game.has_dialog(), "{key:?} opened a dialog");
            assert!(app.key_downs.first(), "{key:?} is not counted");
            assert_eq!(state(&mut app), before, "{key:?} reached the lot");
        }
    }
    // Ctrl+Z (Undo on the lot) is `Z` to the pie too.
    app.ctrl_or_cmd_held = true;
    app.key(&Key::Character("z".into()), unid, false);
    app.ctrl_or_cmd_held = false;
    assert!(app.session.game().unwrap().menu().is_some());
    assert_eq!(state(&mut app), before, "Ctrl+Z reached the lot");
    let shadows = |app: &App| app.session.game().unwrap().options().graphics.shadows;
    assert!(shadows(&app), "`s` with a pie open left the shadows alone");

    assert!(!cheat_toggle_allowed(KeyboardFocus {
        pie_open: true,
        ..KeyboardFocus::default()
    }));
    // An open console takes the keys before the pie, so it still closes.
    assert!(cheat_toggle_allowed(KeyboardFocus {
        pie_open: true,
        cheat_console_open: true,
        ..KeyboardFocus::default()
    }));
    assert!(pie_has_the_keyboard(app.session.game().unwrap()));

    // With the pie closed the same keys reach the lot again, and a key
    // up resets the count.
    assert!(app.session.game_mut().unwrap().close_menu());
    app.release_lot_key();
    assert!(!app.key_downs.first());
    app.key(&Key::Named(NamedKey::F2), unid, false);
    assert_eq!(app.session.game_mut().unwrap().mode(), Mode::Buy);
}

#[test]
fn the_speed_and_pause_keys_play_the_panels_speed_sounds() {
    // `1`/`2`/`3` (0x4d0f54..0x4d0f5b) and `` ` ``/`p`/`~` (0x4d1280)
    // press the panel's buttons (0x53b92b → `+0x12c`), so they play the
    // same sounds (0x53b7ea).
    let unid = PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified);
    let (mut app, _) = open_pack_standalone_app();
    let speed_sounds = |app: &mut App| -> Vec<String> {
        app.session
            .game_mut()
            .unwrap()
            .take_sounds()
            .into_iter()
            .filter_map(|sound| match sound {
                sims_vm::SoundEvent::Play { name, .. } if name.starts_with("UI_speed_") => {
                    Some(name)
                }
                _ => None,
            })
            .collect()
    };
    let character = |c: &str| Key::Character(c.into());
    app.key(&character("1"), unid, false);
    let _ = speed_sounds(&mut app);
    for (key, physical, played) in [
        (character("2"), unid, vec!["UI_speed_1to2"]),
        (character("2"), unid, vec![]),
        (character("3"), unid, vec!["UI_speed_2to3", "UI_speed_2to3"]),
        (character("p"), unid, vec!["UI_speed_3toP"]),
        (character("P"), unid, vec!["UI_speed_Pto3"]),
        (character("`"), unid, vec!["UI_speed_3toP"]),
        (character("1"), unid, vec!["UI_speed_Pto1"]),
        (character("3"), unid, vec!["UI_speed_1to3", "UI_speed_1to3"]),
        (character("1"), unid, vec!["UI_speed_3to1"]),
        (character("~"), unid, vec!["UI_speed_1toP"]),
        (character("2"), unid, vec!["UI_speed_Pto2"]),
        (character("1"), unid, vec!["UI_speed_2to1"]),
        (
            Key::Unidentified(winit::keyboard::NativeKey::Unidentified),
            PhysicalKey::Code(KeyCode::Backquote),
            vec!["UI_speed_1toP"],
        ),
        (character("3"), unid, vec!["UI_speed_Pto3", "UI_speed_1to3"]),
        (character("2"), unid, vec!["UI_speed_3to2"]),
        (character("p"), unid, vec!["UI_speed_2toP"]),
        (character("3"), unid, vec!["UI_speed_Pto3", "UI_speed_2to3"]),
    ] {
        app.key_downs.release();
        app.key(&key, physical, false);
        assert_eq!(speed_sounds(&mut app), played, "{key:?}");
    }
    // A held pause key repeats nothing (`!repeat`).
    app.key(&character("p"), unid, false);
    let _ = speed_sounds(&mut app);
    app.key(&character("p"), unid, true);
    assert_eq!(speed_sounds(&mut app), Vec::<String>::new());
}

/// The lot's second character switch (0x4d0ef0), reached once the cursor
/// tool declines the character: `q` (0x4d1014), `s` (0x4d1194) and `v`
/// (0x4d104b), lowercase only. `t` (0x4d117a, a frames-per-second label)
/// is left out. Ctrl+S stays the quick save.
#[test]
fn q_s_and_v_are_the_lots_quit_shadows_and_version_keys() {
    let unid = PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified);
    let class = |c: &str, ctrl: bool, repeat: bool| {
        let shift = c.chars().any(char::is_uppercase);
        classify_lot_hotkey(&Key::Character(c.into()), unid, ctrl, shift, false, repeat)
    };
    assert_eq!(class("q", false, false), Some(LotHotkey::QuitPrompt));
    assert_eq!(class("s", false, false), Some(LotHotkey::ToggleShadows));
    assert_eq!(class("v", false, false), Some(LotHotkey::BuildVersion));
    for c in ["Q", "S", "V", "t", "T"] {
        assert_eq!(class(c, false, false), None, "{c}");
    }
    for c in ["q", "s", "v"] {
        assert_eq!(class(c, false, true), None, "a held {c}'s repeat");
    }
    assert_eq!(class("s", true, false), Some(LotHotkey::QuickSave));

    let (mut app, _) = open_pack_standalone_app();
    let shadows = |app: &App| app.session.game().unwrap().options().graphics.shadows;
    let before = shadows(&app);
    app.key(&Key::Character("s".into()), unid, false);
    assert_eq!(shadows(&app), !before, "`s` flips the shadows");
    app.key(&Key::Character("s".into()), unid, false);
    assert_eq!(shadows(&app), before, "and back");

    app.key(&Key::Character("v".into()), unid, false);
    assert!(
        app.session.game().unwrap().has_ui_dialog(),
        "`v` opens the notice"
    );
    let game = app.session.game_mut().unwrap();
    let _ = game.dialog_confirm_key(DialogKey::Enter);
    assert!(!game.has_ui_dialog(), "OK closes it");

    app.key(&Key::Character("q".into()), unid, false);
    assert!(
        app.session.game().unwrap().has_ui_dialog(),
        "`q` opens the prompt"
    );
}

/// A held Escape's repeats act only while a pie has the keyboard, which
/// takes them as presses (0x5d678c).
#[test]
fn a_held_escapes_repeats_act_only_on_an_open_pie() {
    assert!(escape_acts(false, false));
    assert!(escape_acts(false, true));
    assert!(escape_acts(true, true));
    assert!(!escape_acts(true, false));
}
