//! The window shell's tests and the fixtures they share.

use super::cli::parse_launch_args;
use super::pacing::{INTERACTIVE_HOLD, PASSIVE_FPS_INTERVAL, refresh_interval_from_millihertz};
use super::redraw::blit_canvas_rect;
use super::window::{INITIAL_WINDOW_SIZE, MIN_WINDOW_SIZE};
use super::*;
use std::ffi::OsString;
use winit::dpi::PhysicalSize;

mod cursor;
mod hotkeys;
mod pacing_and_cli;
mod pointer_drag;
mod rehover;
mod window_and_blit;

/// A fresh folder under the system's temporary folder, named for `prefix`,
/// the process and the time, removed with all it holds when dropped.
struct TempDirGuard(PathBuf);

impl TempDirGuard {
    #[track_caller]
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn test_app(session: Session) -> App {
    let last_screen = session.screen_kind();
    let last_lot_generation = match &session {
        Session::Starting(_) => (0, 0),
        Session::Standalone { game, .. } => (0, game.restore_generation()),
        Session::Shell(shell) => (
            shell.lot_generation(),
            shell.game().map_or(0, Game::restore_generation),
        ),
    };
    App {
        session,
        last_screen,
        last_lot_generation,
        last_pointer_layer: None,
        shown_cursor: ShellCursor::Default,
        window: None,
        surface: Rc::new(RefCell::new(None)),
        surface_size: Rc::new(Cell::new(None)),
        last_present_sig: Rc::new(Cell::new(None)),
        title_throttle: TitleThrottle::default(),
        redraw_pacer: RedrawPacer::new(None),
        scale: Rc::new(Cell::new(1)),
        cursor: None,
        last_cursor: None,
        drag: None,
        left_pressed: false,
        last_left_press: None,
        wake_clock: WakeClock::new(Instant::now()),
        dirty: true,
        photos: 0,
        reported: false,
        printed: 0,
        sound: Rc::new(RefCell::new(Sound::empty())),
        sound_feed: sound::Feed::default(),
        focus_filter: FocusFilter::default(),
        saves: PathBuf::new(),
        ctrl_or_cmd_held: false,
        shift_held: false,
        alt_held: false,
        key_downs: KeyDowns::default(),
        startup_error: None,
        pending_coop: CoopCliConfig::default(),
    }
}

fn open_pack_standalone_app() -> (App, PhysicalSize<u32>) {
    let pack = sims_game::open_pack::discover_open_pack_dir()
        .expect("the workspace's clean-room open-pack/");
    let mut game =
        Game::open_open_pack(&pack, &[], true, sims_game::Frames::default()).expect("open pack");
    game.resize([800, 600]);
    game.render();
    let saved_optn = game.options().to_optn();
    let app = test_app(Session::Standalone {
        game: Box::new(game),
        slot: "test-open-pack".to_owned(),
        options_file: PathBuf::new(),
        saved_optn,
    });
    (app, PhysicalSize::new(800, 600))
}

/// A game opens with the skins posing from rest each frame, as the ratchet
/// replays it; the window's first frame turns holding on (`0x597c4c`).
#[test]
fn the_window_holds_the_skins_bones() {
    let (mut app, _) = open_pack_standalone_app();
    assert!(!app.session.game().expect("lot").hold_bones());
    app.session.render();
    assert!(app.session.game().expect("lot").hold_bones());
}

#[test]
fn an_f9_restore_sends_no_stop_of_every_sound() {
    // 0x44279a: the lot clear stops each object's sounds (kind 23), so
    // the window sends no StopAll for a restore; a lot change otherwise
    // still does.
    let (mut app, _) = open_pack_standalone_app();
    let game = app.session.game_mut().expect("game");
    let saved = game.save().expect("save");
    game.restore(saved).expect("restore");
    let objects = game.lot().world().objects.len();
    let stops = game.take_sounds();
    assert!(
        stops.len() >= objects,
        "{} stops for {objects} objects",
        stops.len()
    );
    let generation = app.current_lot_generation();
    assert_ne!(generation, app.last_lot_generation);
    assert!(app.restored_in_place(ScreenKind::Lot, generation));
    app.last_screen = ScreenKind::Neighborhood;
    assert!(!app.restored_in_place(ScreenKind::Lot, generation));
}
