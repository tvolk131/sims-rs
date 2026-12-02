//! The screenshot ratchet: the frames this game draws of the Goth house,
//! and of the lots its family travels to, compared pixel for pixel with
//! frozen screenshots of the original.
//!
//! The scenes are in `ratchet.txt` beside this file. Each gives the tick
//! and camera, the recording it is reached by if it is not the Goth house
//! as it boots (below), whether the game is paused (plus optional `paused_ticks`,
//! partial scheduler passes run while paused before drawing the frame) and
//! whether the panel's strip is open, the original's screenshot and its
//! SHA-256, the SHA-256 of our frame, the regions left out (each with its
//! reason), and for each class of pixel the share that must match exactly
//! (its floor, in percent). The screenshots are private and are not in the
//! repository: set `SIMS_RATCHET` to the folder that holds them (binary
//! PPM, 800 by 600) and `SIMS_INSTALL` to the game.
//!
//! Without `SIMS_RATCHET` it prints `ratchet: skipped: no assets` and
//! passes; the workspace's other tests run with only `SIMS_INSTALL` set.
//! Every other setting that is partial or wrong fails, on the skip too,
//! and before `--help`, `--list` or a filter ends the run: `SIMS_INSTALL`
//! set but empty, or not a folder holding a regular file at some depth;
//! `SIMS_RATCHET` without `SIMS_INSTALL`, or not such a folder; any
//! `SIMS_RATCHET_` variable, whatever its value (its name matched as
//! bytes, so one that is not text counts), without `SIMS_RATCHET`; a
//! `SIMS_RATCHET_` variable other than `SIMS_RATCHET_UPDATE`,
//! `SIMS_RATCHET_NEW` and `SIMS_RATCHET_DIFF`; `SIMS_RATCHET_UPDATE`
//! other than 1 or 0; `SIMS_RATCHET_NEW` naming a baseline scene, a scene
//! with floors or no scene; and `SIMS_RATCHET_DIFF` that is not an
//! existing folder where difference images may go (below). All of these
//! are checked in one place, before the arguments are read.
//!
//! It fails when:
//!
//! - a screenshot's hash differs from the manifest's (the references are
//!   frozen: a new capture needs a new hash and a reason in its PR);
//! - our frame's hash differs from the pinned one (re-pin it, and give the
//!   new shares in the PR). The pin covers the whole frame, regions left
//!   out included: our drawing is deterministic, so it is the check that
//!   nothing we draw changed. The regions left out only shape the shares,
//!   where they hide the original's animations;
//! - a class falls below its floor (lower it on purpose, with the reason
//!   in the PR);
//! - a class with pixels has no floor, a class with a floor has no pixels,
//!   or a scene leaves every pixel out;
//! - the manifest does not parse: an unknown or repeated setting, a
//!   setting before the first scene, a missing baseline scene, a baseline
//!   scene written as new, `ours = none` without `floors = none` or the
//!   reverse, a screenshot that is not a plain file name, a floor without
//!   exactly two decimals or above 100.00, or a rectangle outside the
//!   frame;
//! - a screenshot, with links resolved, is not in `SIMS_RATCHET`.
//!
//! `SIMS_RATCHET_UPDATE=1` writes our new hashes into the manifest and
//! raises each floor to the share reached. It never adds, lowers or
//! removes a floor. A new scene is written with `ours = none` and
//! `floors = none`, and `SIMS_RATCHET_NEW=<name>[,<name>…]` sets its hash
//! and first floors; that is the only way a floor is added. Once set, its
//! name joins `BASELINE`, and `SIMS_RATCHET_NEW` refuses a baseline scene.
//! When any check fails nothing is written. The manifest is replaced
//! whole (a new file, then a rename), and only if it is unchanged since
//! the run read it. Run one updater at a time: the hash check catches
//! edits made between read and write, not two updaters racing.
//!
//! `SIMS_RATCHET_DIFF=<folder>` writes each scene's difference image
//! (pixels that differ in magenta, the rest ours in grey) and our frame
//! into a new folder the run makes inside it. The folder, with links
//! resolved, must lie under a folder named `cache` and outside this
//! checkout, and each image is a new file, never written over.
//!
//! `cargo test` passes its filter and flags to every test binary. The
//! test is named `ratchet` and reads its arguments as libtest does: a flag
//! that takes a value takes the next word whatever it is, every word after
//! `--` is a filter, and filters, `--exact`, `--skip`, `--ignored` and
//! `--include-ignored` select as libtest's do. What libtest refuses fails
//! here before any filter or list decides anything: an unknown flag, a
//! flag without its value, a value on a flag that takes none
//! (`--list=foo`), a bad value, and `--ignored` with `--include-ignored`.
//! Filtered out, it prints `ratchet: filtered out`. Before anything else
//! it checks its own floor and argument parsing, so a release run covers
//! them too.
//!
//! Classes come from the frame at run time, with no stored masks:
//!
//! - `panel`: the control panel ([`Game::over_panel`], read after the
//!   frame's own changes are undone: a scene's pie menu, which takes
//!   every press while open, is counted in the classes of what it covers,
//!   and the `frame` class and the hash cover it);
//! - `people`: pixels a person drew last ([`Canvas::id_at`] names a
//!   person);
//! - `objects`: pixels any other object drew last;
//! - `surface`: the rest, drawn by nobody: terrain, grass, floors, walls,
//!   wall trims and the road;
//! - `frame`: every pixel not left out.
//!
//! A class with no pixels in a frame shows as `-` and has no floor.
//!
//! A pixel matches when both colours are the same in 16-bit colour (5, 6
//! and 5 bits), which is what the original draws in.
//!
//! A scene with `recording = <name> <house>` replays one of the
//! [`RECORDINGS`]: a private capture of the original whose save archive
//! (in `SIMS_RATCHET`, its SHA-256 pinned here) holds the neighborhood as
//! the recorded departure left it. The archive is unpacked into a new
//! folder under the system's temporary folder (removed after the run)
//! and imported into a save store of its own, so the install is never
//! written. The replay departs from the recorded trip request, runs each
//! lot (a leg) in strict mode with the player's recorded input at the
//! update it came in and the player's answers to its dialogs, and goes
//! on to the next destination or home when the leg's script asks to, or
//! to a house the player opened from the neighborhood view. A
//! leg may give the updates after which the original drew a frame (the
//! capture's frame hook) and the update from which its global stream is
//! left unchecked (the port does not model the original interface's
//! draws from it; the decision records name each). The scene's `tick`
//! counts updates from its leg's load, paused ones included. The replay
//! must hold the recording's tick and streams at each leg's checks and at
//! every scene's `streams`. The scenes of one recording share its replay,
//! by leg and then tick, after every Goth house scene. Each puts the
//! view's rotation and centre, which the simulation reads, back after its
//! frame.
//!
//! The test has its own harness (`harness = false`), so the skip and the
//! table of shares are printed even when it passes.

use sha2::{Digest, Sha256};
use sims_game::game::goth_house;
use sims_game::{Game, Options};
use sims_render::{Camera, Canvas, Walls, Zoom};
use sims_sim::neighborhood_store::NeighborhoodStore;
use sims_ui::command::{Command, Mode, Panel as LivePanel};
use sims_ui::hud::Kind;
use sims_vm::boot::Frames;
use sims_vm::{SpecialPanelRequest, SpecialPanelResponse};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[path = "ratchet/config.rs"]
mod config;
#[path = "ratchet/legs.rs"]
mod legs;
#[path = "ratchet/pixels.rs"]
mod pixels;
#[path = "ratchet/recordings.rs"]
mod recordings;
#[path = "ratchet/replay.rs"]
mod replay;
#[path = "ratchet/runner.rs"]
mod runner;
#[path = "ratchet/scenes.rs"]
mod scenes;
#[path = "ratchet/self_checks.rs"]
mod self_checks;

use config::{Args, Config, DiffOut, Manifest, replace_manifest};
use legs::{Input, Leg, Panel, Recording, Reply, Via};
use pixels::{compare, read_ppm, sha256, share_of, shown};
use recordings::RECORDINGS;
use replay::{CAPTURE_UPDATE_MS, Replay, TempDir, untar};
use runner::{run, set_panel};
use scenes::{Scene, hundredths, parse, scene, streams_of};
use self_checks::self_check;

const NAME: &str = "ratchet";
const WIDTH: usize = 800;
const HEIGHT: usize = 600;
const CLASSES: [&str; 5] = ["frame", "surface", "objects", "people", "panel"];
/// The scenes the manifest must keep: removing one is not a way to pass.
/// A PR that adds a scene adds its name here.
const BASELINE: [&str; 28] = [
    "near-r2-0712-bench",
    "near-r2-0805",
    "far-r0-cut-0816",
    "far-r1-cut-0816",
    "medium-r1-cut-0816",
    "near-r3-down-0816",
    "near-r0-up-0816",
    "night-far-r0-cut-2153",
    "lot96-fair-1016",
    "lot96-vendor-1031",
    "lot96-vendor-1046",
    "home-1002-after-portal",
    "downtown-bella-mortimer-near",
    "downtown-bella-mortimer-near-2",
    "downtown-post-outfit-sim",
    "downtown-home-after-return",
    "night-interior-1",
    "pie-open-a",
    "panel-job",
    "panel-house",
    "panel-needs-exact",
    "pet-overview",
    "pet-dog-near-1",
    "pet-dog-near-3",
    "pet-kneel",
    "pet-kitchen",
    "pet-groceries",
    "pet-plate",
];

fn main() -> ExitCode {
    if let Err(e) = self_check() {
        println!("ratchet: FAILED: self-check: {e}");
        return ExitCode::FAILURE;
    }
    // Every setting is checked first, before any exit that passes: a bad
    // setting fails `--help`, `--list` and a filtered-out run too.
    let config = match Config::from_env() {
        Ok(config) => config,
        Err(e) => {
            println!("ratchet: FAILED: {e}");
            return ExitCode::FAILURE;
        }
    };
    let args = match Args::parse(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(args) => args,
        Err(e) => {
            println!("ratchet: FAILED: arguments: {e}");
            return ExitCode::FAILURE;
        }
    };
    if args.help {
        println!("ratchet: the screenshot ratchet; see crates/sims-game/tests/ratchet.rs");
        return ExitCode::SUCCESS;
    }
    if !args.selects(NAME) {
        println!("ratchet: filtered out");
        return ExitCode::SUCCESS;
    }
    if args.list {
        println!("{NAME}: test");
        return ExitCode::SUCCESS;
    }
    let Some(config) = config else {
        println!("ratchet: skipped: no assets (SIMS_RATCHET is not set)");
        return ExitCode::SUCCESS;
    };
    match run(&config) {
        Ok(()) => {
            println!("ratchet: ok");
            ExitCode::SUCCESS
        }
        Err(failures) => {
            for line in failures {
                println!("ratchet: FAILED: {line}");
            }
            ExitCode::FAILURE
        }
    }
}
