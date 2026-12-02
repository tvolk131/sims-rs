//! The game's window.
//!
//! ```text
//! sims-game [<install>] [<house file>] [--neighborhood] [--answers A,B,...] [--mute]
//!           [--play | --strict] [--debug] [--saves <file>] [--png <file> [--ticks N] [--size WxH]]
//! ```
//!
//! The install defaults to `SIMS_INSTALL`. Without a house file (or with
//! `--neighborhood`), the window opens on the Neighborhood map screen
//! (`NeighborhoodShell`), importing `UserData`..`UserData8` into the REDB
//! `--saves` file on demand without modifying `SIMS_INSTALL`. Giving an
//! explicit `<house file>` (or `--png`) boots directly into that house
//! (defaulting `--png` to the Goths' `UserData/Houses/House05.iff` with
//! `--answers 3`), keeping direct house launch and headless PNG rendering
//! backwards-compatible.
//!
//! The lot runs at the original's pace: a tick every 42 milliseconds at
//! normal speed, 14 at fast and 2 at ultra. Visual presentation uses a hybrid
//! redraw cadence: matching the physical monitor's refresh rate during active
//! user input/interaction and capping passive simulation-only redraws to 60 FPS
//! while keeping simulation ticks running at full speed inside `SIM_BUDGET`.

// A window shell: it reads the wall clock to pace the lot.
#![allow(clippy::disallowed_methods)]

mod app;

use app::run;

fn main() {
    if let Err(e) = run() {
        eprintln!("sims-game: {e}");
        std::process::exit(1);
    }
}
