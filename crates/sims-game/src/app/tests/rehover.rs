//! A switch under a still pointer (a map switch, the Family Bin closing,
//! a modal closing) hovers the shell again on the window's next tick, as
//! [`App::sync_size`] does after a resize. Needs an install.

use super::*;
use sims_render::neighborhood::NeighborhoodKind;

/// The first point of an 800 x 600 window, on an 8-pixel grid, over a
/// lot of the shell's current map other than `not`.
fn over_a_lot(shell: &mut NeighborhoodShell, not: Option<u16>) -> ([i32; 2], u16) {
    let found = (4..600)
        .step_by(8)
        .flat_map(|y| (4..800).step_by(8).map(move |x| [x, y]))
        .find_map(|point| {
            let _ = shell.hover(point);
            shell
                .hovered_lot_id()
                .filter(|&lot| Some(lot) != not)
                .map(|lot| (point, lot))
        })
        .expect("a lot under the grid");
    let _ = shell.leave();
    found
}

fn at(point: [i32; 2]) -> PhysicalPosition<f64> {
    PhysicalPosition::new(f64::from(point[0]), f64::from(point[1]))
}

fn hovered(app: &App) -> Option<u16> {
    match &app.session {
        Session::Shell(shell) => shell.hovered_lot_id(),
        _ => None,
    }
}

fn shell_of(app: &mut App) -> &mut NeighborhoodShell {
    match &mut app.session {
        Session::Shell(shell) => shell,
        _ => panic!("the shell"),
    }
}

#[test]
fn a_switch_under_a_still_pointer_hovers_again_on_the_next_tick() {
    let Some(install) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        return;
    };
    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir = TempDirGuard(std::env::temp_dir().join(format!(
        "sims-game-rehover-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    )));
    std::fs::create_dir_all(&dir.0).expect("create temp dir");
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
    let home = shell.neighborhood_kind();
    let (first, first_lot) = over_a_lot(&mut shell, None);
    let (second, second_lot) = over_a_lot(&mut shell, Some(first_lot));
    shell
        .switch_kind(NeighborhoodKind::Downtown)
        .expect("Downtown");
    let (downtown, downtown_lot) = over_a_lot(&mut shell, None);
    shell.switch_kind(home).expect("home");

    let size = PhysicalSize::new(800, 600);
    let mut app = test_app(Session::Shell(Box::new(shell)));
    let mut tick = {
        let mut clock = 0;
        move |app: &mut App| {
            clock += 16_000;
            app.tick_session(Instant::now(), clock, 16_000);
        }
    };
    app.handle_cursor_moved(at(downtown), Some(size));
    tick(&mut app);

    // A map switch: the Downtown lot under the pointer hovers at the tick.
    shell_of(&mut app)
        .switch_kind(NeighborhoodKind::Downtown)
        .expect("Downtown");
    assert_ne!(hovered(&app), Some(downtown_lot), "not before the tick");
    tick(&mut app);
    assert_eq!(hovered(&app), Some(downtown_lot), "a map switch");

    // A modal closing over the map.
    assert!(shell_of(&mut app).open_save_manager(None));
    tick(&mut app);
    shell_of(&mut app).close_save_manager();
    assert_eq!(hovered(&app), None, "not before the tick");
    tick(&mut app);
    assert_eq!(hovered(&app), Some(downtown_lot), "a modal closing");

    // The Family Bin closing, with the pointer moved inside it.
    shell_of(&mut app).switch_kind(home).expect("home");
    app.handle_cursor_moved(at(first), Some(size));
    tick(&mut app);
    assert_eq!(hovered(&app), Some(first_lot));
    shell_of(&mut app).open_family_bin();
    tick(&mut app);
    app.handle_cursor_moved(at(second), Some(size));
    shell_of(&mut app).close_family_bin();
    assert_eq!(hovered(&app), Some(first_lot), "not before the tick");
    tick(&mut app);
    assert_eq!(hovered(&app), Some(second_lot), "the Family Bin closing");

    // Not while a camera drag holds the pointer, as after a resize.
    // (The map has no camera drag, and a screen change drops one: a
    // modal's close on the same screen, with the tick dropping the drag
    // after asking.)
    assert!(shell_of(&mut app).open_save_manager(None));
    tick(&mut app);
    app.handle_cursor_moved(at(first), Some(size));
    shell_of(&mut app).close_save_manager();
    app.drag = Some(at(first));
    tick(&mut app);
    assert_eq!(hovered(&app), None, "a drag holds it");
    assert!(app.drag.is_none());
    // The switch stays pending, and the tick after the drag hovers.
    tick(&mut app);
    assert_eq!(hovered(&app), Some(first_lot), "after the drag");

    // Nor after the pointer left the window.
    app.handle_cursor_moved(PhysicalPosition::new(-10.0, 100.0), Some(size));
    shell_of(&mut app)
        .switch_kind(NeighborhoodKind::Downtown)
        .expect("Downtown");
    tick(&mut app);
    assert_eq!(hovered(&app), None, "no pointer");
    app.shutdown_session();
}
