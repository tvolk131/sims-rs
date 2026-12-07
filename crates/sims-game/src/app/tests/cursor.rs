//! The window's cursor follows the shell's ([`NeighborhoodShell::cursor`]):
//! the hand over a Family Bin member's button (`0x542cbc`), set only when
//! it changes.

use super::super::shell::cursor_icon;
use super::*;
use sims_ui::family_bin::{FamilyBinLayout, FamilyBinMode};

#[test]
fn the_shell_cursor_maps_to_the_system_icons() {
    assert_eq!(cursor_icon(ShellCursor::Default), CursorIcon::Default);
    assert_eq!(cursor_icon(ShellCursor::Hand), CursorIcon::Pointer);
}

/// A lot opened alone has no Family Bin, so its window keeps the arrow and
/// sets nothing, wherever the pointer goes.
#[test]
fn a_standalone_lot_never_sets_the_cursor() {
    let (mut app, size) = open_pack_standalone_app();
    assert_eq!(app.sync_cursor_icon(), None);
    app.handle_cursor_moved(PhysicalPosition::new(400.0, 300.0), Some(size));
    assert_eq!(app.wanted_cursor(), ShellCursor::Default);
    assert_eq!(app.sync_cursor_icon(), None);
    app.handle_cursor_left();
    assert_eq!(app.sync_cursor_icon(), None);
}

fn shell_of(app: &mut App) -> &mut NeighborhoodShell {
    match &mut app.session {
        Session::Shell(shell) => shell,
        _ => panic!("the shell"),
    }
}

/// Hovering a member sets the hand once; moving on the same button sets
/// nothing; moving off it, the pointer leaving the window and the bin
/// closing each set the arrow back. Needs an install.
#[test]
fn a_family_bin_member_sets_the_hand_cursor_once() {
    let Some(install) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    let dir = TempDirGuard::new("sims-game-cursor-test");
    let mut shell = NeighborhoodShell::open(
        install,
        dir.0.join("saves.redb"),
        1,
        false,
        Vec::new(),
        sims_game::Frames::default(),
    )
    .expect("open neighborhood shell");
    shell.resize([800, 600]);
    shell.open_family_bin();
    let layout = FamilyBinLayout::compute(
        800,
        600,
        shell.family_bin_entries().len(),
        shell.family_bin().scroll_offset(),
        FamilyBinMode::Standard,
    );
    let row = layout.row_rects[0];
    // Two points on the same member's button, and one on the row's name.
    let member = (row.y..row.y + row.height)
        .flat_map(|y| (row.x..row.x + row.width).map(move |x| [x, y]))
        .find(|&[x, y]| {
            let _ = shell.hover([x, y]);
            let here = shell.family_bin().hovered_member();
            let _ = shell.hover([x + 1, y]);
            here.is_some() && shell.family_bin().hovered_member() == here
        })
        .expect("a member button in the first row");
    let _ = shell.leave();
    let at = |[x, y]: [i32; 2]| PhysicalPosition::new(f64::from(x), f64::from(y));
    let size = PhysicalSize::new(800, 600);
    let mut app = test_app(Session::Shell(Box::new(shell)));
    assert_eq!(app.sync_cursor_icon(), None, "a new window has the arrow");

    app.handle_cursor_moved(at(member), Some(size));
    assert_eq!(app.sync_cursor_icon(), Some(CursorIcon::Pointer));
    app.handle_cursor_moved(at([member[0] + 1, member[1]]), Some(size));
    assert_eq!(app.sync_cursor_icon(), None, "the same button sets nothing");

    app.handle_cursor_moved(at([row.x + 4, row.y + 4]), Some(size));
    assert_eq!(app.sync_cursor_icon(), Some(CursorIcon::Default), "off");
    assert_eq!(app.sync_cursor_icon(), None);

    app.handle_cursor_moved(at(member), Some(size));
    assert_eq!(app.sync_cursor_icon(), Some(CursorIcon::Pointer));
    app.handle_cursor_left();
    assert_eq!(app.sync_cursor_icon(), Some(CursorIcon::Default), "left");

    // A modal opening and closing under the still pointer: the tick's
    // rehover gives the hand back with no pointer move.
    app.handle_cursor_moved(at(member), Some(size));
    assert_eq!(app.sync_cursor_icon(), Some(CursorIcon::Pointer));
    shell_of(&mut app).open_credits_modal();
    assert_eq!(app.sync_cursor_icon(), Some(CursorIcon::Default), "modal");
    app.tick_session(Instant::now(), 16_000, 16_000);
    assert_eq!(app.sync_cursor_icon(), None);
    shell_of(&mut app).close_credits_modal();
    app.tick_session(Instant::now(), 32_000, 16_000);
    assert_eq!(
        app.sync_cursor_icon(),
        Some(CursorIcon::Pointer),
        "the modal closed under a still pointer"
    );

    shell_of(&mut app).close_family_bin();
    assert_eq!(app.sync_cursor_icon(), Some(CursorIcon::Default), "closed");
    app.shutdown_session();
}
