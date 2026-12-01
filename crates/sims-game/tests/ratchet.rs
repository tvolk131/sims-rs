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

fn manifest_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ratchet.txt")
}

/// The checkout this test was built from, links resolved.
fn checkout_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .map_err(|e| format!("the checkout's folder: {e}"))
}

/// What libtest's arguments ask of this binary.
#[derive(Debug, Default)]
struct Args {
    list: bool,
    exact: bool,
    ignored_only: bool,
    include_ignored: bool,
    help: bool,
    filters: Vec<String>,
    skips: Vec<String>,
}

impl Args {
    /// Reads the arguments once, as libtest does: a flag that takes a value
    /// takes the next word whatever it is (`--skip --list` skips the name
    /// `--list`), and every word after `--` is a filter. What libtest
    /// refuses is an error here too, before any filter or list decides
    /// anything: an unknown flag, a flag without its value, a value given
    /// to a flag that takes none (`--list=foo`), a bad value, and
    /// `--ignored` with `--include-ignored`.
    fn parse(words: &[String]) -> Result<Args, String> {
        const PLAIN: [&str; 17] = [
            "--list",
            "--exact",
            "--ignored",
            "--include-ignored",
            "--force-run-in-process",
            "--exclude-should-panic",
            "--test",
            "--bench",
            "--nocapture",
            "--no-capture",
            "--quiet",
            "-q",
            "--show-output",
            "--report-time",
            "--ensure-time",
            "--shuffle",
            "--help",
        ];
        const WITH_VALUE: [&str; 7] = [
            "--test-threads",
            "--skip",
            "--logfile",
            "--format",
            "--color",
            "--shuffle-seed",
            "-Z",
        ];
        let mut args = Args::default();
        let mut words = words.iter();
        while let Some(word) = words.next() {
            if word == "--" {
                args.filters.extend(words.by_ref().cloned());
                break;
            }
            if !word.starts_with('-') || word == "-" {
                args.filters.push(word.clone());
                continue;
            }
            let (flag, inline) = match word.split_once('=') {
                Some((flag, value)) => (flag, Some(value.to_string())),
                None => (word.as_str(), None),
            };
            if PLAIN.contains(&flag) || flag == "-h" {
                if inline.is_some() {
                    return Err(format!("{flag} takes no value: {word:?}"));
                }
                match flag {
                    "--list" => args.list = true,
                    "--exact" => args.exact = true,
                    "--ignored" => args.ignored_only = true,
                    "--include-ignored" => args.include_ignored = true,
                    "--help" | "-h" => args.help = true,
                    _ => {}
                }
                continue;
            }
            if !WITH_VALUE.contains(&flag) {
                return Err(format!("unknown flag {word:?}"));
            }
            let value = inline
                .or_else(|| words.next().cloned())
                .ok_or(format!("{flag} needs a value"))?;
            let good = match flag {
                "--test-threads" => value.parse::<usize>().is_ok_and(|n| n > 0),
                "--format" => ["pretty", "terse", "json", "junit"].contains(&value.as_str()),
                "--color" => ["auto", "always", "never"].contains(&value.as_str()),
                "--shuffle-seed" => value.parse::<u64>().is_ok(),
                "-Z" => value == "unstable-options",
                _ => true,
            };
            if !good {
                return Err(format!("{flag} {value:?} is not a value it takes"));
            }
            if flag == "--skip" {
                args.skips.push(value);
            }
        }
        if args.ignored_only && args.include_ignored {
            return Err("--ignored and --include-ignored are mutually exclusive".into());
        }
        Ok(args)
    }

    /// Whether these arguments run the test `name` (which is not ignored).
    fn selects(&self, name: &str) -> bool {
        let matches = |pattern: &String| {
            if self.exact {
                pattern == name
            } else {
                name.contains(pattern.as_str())
            }
        };
        (!self.ignored_only || self.include_ignored)
            && (self.filters.is_empty() || self.filters.iter().any(matches))
            && !self.skips.iter().any(matches)
    }
}

/// The run's settings, from the environment, each already checked.
struct Config {
    install: PathBuf,
    /// `SIMS_RATCHET`, links resolved.
    references: PathBuf,
    update: bool,
    new: Vec<String>,
    /// `SIMS_RATCHET_DIFF`, links resolved and allowed.
    diff: Option<PathBuf>,
    manifest: Manifest,
}

/// The manifest as the run read it.
struct Manifest {
    path: PathBuf,
    /// Its SHA-256 when read, so a write can tell it is unchanged.
    read: String,
    text: String,
    scenes: Vec<Scene>,
}

impl Manifest {
    fn read() -> Result<Manifest, String> {
        let path = manifest_path();
        let bytes = std::fs::read(&path).map_err(|e| format!("{path:?}: {e}"))?;
        let read = sha256(&bytes);
        let text = String::from_utf8(bytes).map_err(|e| format!("{path:?}: {e}"))?;
        let scenes = parse(&text).map_err(|e| format!("{path:?}: {e}"))?;
        Ok(Manifest {
            path,
            read,
            text,
            scenes,
        })
    }
}

impl Config {
    /// Every check on the settings, in one place: `main` calls it first,
    /// before the arguments, a list or a filter can end the run, so a bad
    /// setting fails however the test exits. `None` when `SIMS_RATCHET`
    /// is not set (the skip); an error for any other partial, empty,
    /// unknown or wrong setting. `SIMS_INSTALL` is checked whenever it is
    /// set, on the skip too.
    fn from_env() -> Result<Option<Config>, String> {
        const SETTINGS: [&str; 3] = [
            "SIMS_RATCHET_UPDATE",
            "SIMS_RATCHET_NEW",
            "SIMS_RATCHET_DIFF",
        ];
        let var = |key: &str| -> Result<Option<String>, String> {
            match std::env::var_os(key) {
                None => Ok(None),
                Some(v) if v.is_empty() => Err(format!("{key} is set but empty")),
                Some(v) => v
                    .into_string()
                    .map(Some)
                    .map_err(|v| format!("{key} is not text: {v:?}")),
            }
        };
        // Every SIMS_RATCHET_ variable, whatever its value: a misspelt one
        // must not be ignored.
        // matched on the key's bytes, so a key that is not text is caught too.
        let mut set: Vec<String> = std::env::vars_os()
            .filter(|(k, _)| k.as_encoded_bytes().starts_with(b"SIMS_RATCHET_"))
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        set.sort();
        if let Some(unknown) = set.iter().find(|k| !SETTINGS.contains(&k.as_str())) {
            return Err(format!(
                "{unknown} is not a setting (the settings are {})",
                SETTINGS.join(", ")
            ));
        }
        let install = var("SIMS_INSTALL")?.map(PathBuf::from);
        if let Some(install) = &install {
            holds_a_file("SIMS_INSTALL", install)?;
        }
        let Some(references) = var("SIMS_RATCHET")?.map(PathBuf::from) else {
            if !set.is_empty() {
                return Err(format!(
                    "{} is set, but SIMS_RATCHET is not",
                    set.join(" and ")
                ));
            }
            return Ok(None);
        };
        let install = install.ok_or("SIMS_RATCHET is set, but SIMS_INSTALL is not")?;
        holds_a_file("SIMS_RATCHET", &references)?;
        let update = match var("SIMS_RATCHET_UPDATE")?.as_deref() {
            None | Some("0") => false,
            Some("1") => true,
            Some(other) => return Err(format!("SIMS_RATCHET_UPDATE is 1 or 0, not {other:?}")),
        };
        let references = references
            .canonicalize()
            .map_err(|e| format!("SIMS_RATCHET {references:?}: {e}"))?;
        let manifest = Manifest::read()?;
        let new: Vec<String> = var("SIMS_RATCHET_NEW")?
            .map(|v| v.split(',').map(str::to_string).collect())
            .unwrap_or_default();
        for name in &new {
            if BASELINE.contains(&name.as_str()) {
                return Err(format!(
                    "SIMS_RATCHET_NEW names {name:?}, a baseline scene: its floors are never \
                     set anew"
                ));
            }
            match manifest.scenes.iter().find(|s| &s.name == name) {
                Some(s) if s.new => {}
                Some(_) => {
                    return Err(format!(
                        "SIMS_RATCHET_NEW names {name:?}, which has floors: only a scene \
                         written with `floors = none` is new"
                    ));
                }
                None => return Err(format!("SIMS_RATCHET_NEW names no scene {name:?}")),
            }
        }
        let diff = match var("SIMS_RATCHET_DIFF")?.map(PathBuf::from) {
            Some(parent) => {
                let parent = parent
                    .canonicalize()
                    .map_err(|e| format!("SIMS_RATCHET_DIFF {parent:?}: {e}"))?;
                if !parent.is_dir() {
                    return Err(format!("SIMS_RATCHET_DIFF {parent:?} is not a folder"));
                }
                DiffOut::allowed(&parent, &checkout_root()?)?;
                Some(parent)
            }
            None => None,
        };
        Ok(Some(Config {
            install,
            references,
            update,
            new,
            diff,
            manifest,
        }))
    }
}

/// An error unless `dir` is a folder holding at least one regular file,
/// at any depth: a folder of empty folders is as good as none. A link to
/// a file counts; a link to a folder is not followed.
fn holds_a_file(key: &str, dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("{key} {dir:?} is not a folder"));
    }
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        // Only whether any file exists: the order does not matter.
        #[allow(clippy::disallowed_methods)]
        let entries = std::fs::read_dir(&folder).map_err(|e| format!("{key} {folder:?}: {e}"))?;
        for entry in entries {
            let path = entry.map_err(|e| format!("{key} {folder:?}: {e}"))?.path();
            if path.is_file() {
                return Ok(());
            }
            if path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                folders.push(path);
            }
        }
    }
    Err(format!("{key} {dir:?} holds no file"))
}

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

/// Checks the floor and argument parsing on every run, whatever the
/// build: a floor that parsed wrong would turn its class's check off.
fn self_check() -> Result<(), String> {
    untar_self_check()?;
    for (word, want) in [
        ("96.51", Some(9651)),
        ("0.00", Some(0)),
        ("100.00", Some(10_000)),
        ("007.50", Some(750)),
        ("100.01", None),
        ("101.00", None),
        ("1000.00", None),
        ("42949672.96", None),
        ("4294967296.00", None),
        ("96.5", None),
        ("96.511", None),
        (".51", None),
        ("-1.00", None),
        ("+1.00", None),
        ("NaN", None),
        ("1e2", None),
        ("", None),
    ] {
        if hundredths(word) != want {
            return Err(format!(
                "floor {word:?} reads as {:?}, not {want:?}",
                hundredths(word)
            ));
        }
    }
    for (line, list, runs) in [
        ("", false, true),
        ("--skip --list", false, true),
        ("-- --list", false, false),
        ("--test-threads 1", false, true),
        ("--test-threads=1 ratch", false, true),
        ("--skip ratchet", false, false),
        ("--skip=rat", false, false),
        ("rat --exact", false, false),
        ("ratchet --exact", false, true),
        ("unrelated --list", true, false),
        ("--list", true, true),
        ("--ignored", false, false),
        ("--include-ignored", false, true),
        ("--skip=", false, false),
        ("--color always -q --nocapture", false, true),
    ] {
        let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        let args = Args::parse(&words).map_err(|e| format!("arguments {line:?}: {e}"))?;
        if args.list != list || args.selects(NAME) != runs {
            return Err(format!(
                "arguments {line:?}: list {}, runs {}; want list {list}, runs {runs}",
                args.list,
                args.selects(NAME)
            ));
        }
    }
    for line in [
        "--skip",
        "ratchet --skip",
        "--list=foo",
        "--exact=yes",
        "--ignored --include-ignored",
        "--frobnicate",
        "-x",
        "--test-threads 0",
        "--test-threads many",
        "--color sometimes",
        "--format fancy",
        "-Z nightly",
    ] {
        let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        if Args::parse(&words).is_ok() {
            return Err(format!(
                "arguments {line:?} are accepted, but libtest refuses them"
            ));
        }
    }
    for (text, want) in [
        ("# only comments\n", "no `[near-r2-0712-bench]`"),
        ("tick = 1\n[a]\n", "before the first scene"),
    ] {
        match parse(text) {
            Err(e) if e.contains(want) => {}
            other => {
                return Err(format!(
                    "manifest {text:?} gives {:?}, not an error naming {want:?}",
                    other.map(|s| s.len())
                ));
            }
        }
    }
    // One scene's settings, with `original`, `ours` and `floors` varied.
    let hash = "0".repeat(64);
    for (original, ours, floors, want) in [
        ("a.ppm", hash.as_str(), "frame 1.00", None),
        ("a.ppm", "none", "none", None),
        (
            "a.ppm",
            "none",
            "frame 1.00",
            Some("both `ours = none` and `floors = none`"),
        ),
        (
            "a.ppm",
            hash.as_str(),
            "none",
            Some("both `ours = none` and `floors = none`"),
        ),
        (
            "/tmp/a.ppm",
            hash.as_str(),
            "frame 1.00",
            Some("plain file name"),
        ),
        (
            "../a.ppm",
            hash.as_str(),
            "frame 1.00",
            Some("plain file name"),
        ),
        (
            "sub/a.ppm",
            hash.as_str(),
            "frame 1.00",
            Some("plain file name"),
        ),
        (
            "sub\\a.ppm",
            hash.as_str(),
            "frame 1.00",
            Some("plain file name"),
        ),
        (".", hash.as_str(), "frame 1.00", Some("plain file name")),
    ] {
        let original = format!("{original} {hash}");
        let fields = [
            (0, "tick", "1"),
            (1, "zoom", "far"),
            (2, "rotation", "0"),
            (3, "level", "1"),
            (4, "origin", "0 0"),
            (5, "walls", "up"),
            (6, "paused", "yes"),
            (7, "strip", "no"),
            (8, "original", original.as_str()),
            (9, "ours", ours),
            (10, "floors", floors),
        ];
        match (scene("a", &fields), want) {
            (Ok(_), None) => {}
            (Err(e), Some(want)) if e.contains(want) => {}
            (got, _) => {
                return Err(format!(
                    "scene with original {original:?}, ours {ours:?}, floors {floors:?} gives \
                     {:?}, want {want:?}",
                    got.map(|s| s.name)
                ));
            }
        }
    }
    let original = format!("a.ppm {hash}");
    for (paused, extra, want_ok, want_err) in [
        ("yes", None, Some(0), None),
        ("yes", Some("0"), Some(0), None),
        ("yes", Some("16817"), Some(16817), None),
        ("no", None, Some(0), None),
        ("no", Some("0"), None, Some("requires `paused = yes`")),
        ("no", Some("1"), None, Some("requires `paused = yes`")),
        ("yes", Some("-1"), None, Some("`paused_ticks`")),
        ("yes", Some("4294967296"), None, Some("`paused_ticks`")),
        ("yes", Some("abc"), None, Some("`paused_ticks`")),
    ] {
        let mut fields = vec![
            (0, "tick", "1"),
            (1, "zoom", "far"),
            (2, "rotation", "0"),
            (3, "level", "1"),
            (4, "origin", "0 0"),
            (5, "walls", "up"),
            (6, "paused", paused),
            (7, "strip", "no"),
            (8, "original", original.as_str()),
            (9, "ours", hash.as_str()),
            (10, "floors", "frame 1.00"),
        ];
        if let Some(value) = extra {
            fields.push((11, "paused_ticks", value));
        }
        match (scene("a", &fields), want_ok, want_err) {
            (Ok(s), Some(n), None) if s.paused_ticks == n => {}
            (Err(e), None, Some(want)) if e.contains(want) => {}
            (got, _, _) => {
                return Err(format!(
                    "scene with paused={paused:?}, paused_ticks={extra:?} gives {:?}, want \
                     ok={want_ok:?} err={want_err:?}",
                    got.map(|s| s.paused_ticks)
                ));
            }
        }
    }
    let dup_fields = [
        (0, "tick", "1"),
        (1, "zoom", "far"),
        (2, "rotation", "0"),
        (3, "level", "1"),
        (4, "origin", "0 0"),
        (5, "walls", "up"),
        (6, "paused", "yes"),
        (7, "paused_ticks", "1"),
        (8, "paused_ticks", "2"),
        (9, "strip", "no"),
        (10, "original", original.as_str()),
        (11, "ours", hash.as_str()),
        (12, "floors", "frame 1.00"),
    ];
    match scene("a", &dup_fields) {
        Err(e) if e.contains("given twice") => {}
        other => {
            return Err(format!(
                "scene with duplicate paused_ticks gives {:?}, want `given twice`",
                other.map(|s| s.paused_ticks)
            ));
        }
    }
    let bad_rot_fields = [
        (0, "tick", "1"),
        (1, "zoom", "far"),
        (2, "rotation", "4"),
        (3, "level", "1"),
        (4, "origin", "0 0"),
        (5, "walls", "up"),
        (6, "paused", "yes"),
        (7, "strip", "no"),
        (8, "original", original.as_str()),
        (9, "ours", hash.as_str()),
        (10, "floors", "frame 1.00"),
    ];
    match scene("a", &bad_rot_fields) {
        Err(e) if e.contains("out of range") => {}
        other => {
            return Err(format!(
                "scene with rotation 4 gives {:?}, want `out of range`",
                other.map(|s| s.camera.rotation)
            ));
        }
    }
    let bad_pre_rot_fields = [
        (0, "tick", "1"),
        (1, "zoom", "far"),
        (2, "rotation", "2"),
        (3, "pre_rotation", "4"),
        (4, "level", "1"),
        (5, "origin", "0 0"),
        (6, "walls", "up"),
        (7, "paused", "yes"),
        (8, "strip", "no"),
        (9, "original", original.as_str()),
        (10, "ours", hash.as_str()),
        (11, "floors", "frame 1.00"),
    ];
    match scene("a", &bad_pre_rot_fields) {
        Err(e) if e.contains("out of range") => {}
        other => {
            return Err(format!(
                "scene with pre_rotation 4 gives {:?}, want `out of range`",
                other.map(|s| s.pre_rotation)
            ));
        }
    }
    let first_recording = format!("{} {}", RECORDINGS[0].name, RECORDINGS[0].legs[0].house);
    let replay_pre_rot_fields = [
        (0, "recording", first_recording.as_str()),
        (1, "streams", "1 2 3 4"),
        (2, "tick", "1"),
        (3, "zoom", "far"),
        (4, "rotation", "2"),
        (5, "pre_rotation", "2"),
        (6, "level", "1"),
        (7, "origin", "0 0"),
        (8, "walls", "up"),
        (9, "paused", "yes"),
        (10, "strip", "no"),
        (11, "original", original.as_str()),
        (12, "ours", hash.as_str()),
        (13, "floors", "frame 1.00"),
    ];
    match scene("a", &replay_pre_rot_fields) {
        Err(e) if e.contains("not used on a replay") => {}
        other => {
            return Err(format!(
                "replay scene with pre_rotation gives {:?}, want `not used on a replay`",
                other.map(|s| s.pre_rotation)
            ));
        }
    }
    let portal = Some((0, 0));
    let at = Some([1, 2, 3, 4]);
    for (recording, streams, paused_ticks, want, want_err) in [
        (None, None, None, (None, None), None),
        (
            Some("magic-town-portal 96"),
            Some("1 2 3 4"),
            None,
            (portal, at),
            None,
        ),
        (
            Some("magic-town-portal 96"),
            Some(" 1  2 3 4"),
            Some("0"),
            (portal, at),
            None,
        ),
        (
            Some("magic-town-portal 96"),
            Some("0 0 0 4294967295"),
            None,
            (portal, Some([0, 0, 0, u32::MAX])),
            None,
        ),
        (
            Some("magic-town-portal 96"),
            Some("0 0 0 4294967296"),
            None,
            (None, None),
            Some("not a 32-bit number"),
        ),
        (
            Some("magic-town-portal 96"),
            Some("1 2 3"),
            None,
            (None, None),
            Some("`streams` is a tick"),
        ),
        (
            Some("magic-town-portal 96"),
            Some("1 2 3 4 5"),
            None,
            (None, None),
            Some("`streams` is a tick"),
        ),
        (
            Some("magic-town-portal 5"),
            Some("1 2 3 4"),
            None,
            (Some((0, 1)), at),
            None,
        ),
        (
            Some("magic-town-portal"),
            Some("1 2 3 4"),
            None,
            (None, None),
            Some("a recording's name and a house"),
        ),
        (
            Some("magic-town-portal 96 5"),
            Some("1 2 3 4"),
            None,
            (None, None),
            Some("a recording's name and a house"),
        ),
        (
            Some("magic-town-portal 40"),
            Some("1 2 3 4"),
            None,
            (None, None),
            Some("runs no house"),
        ),
        (
            Some("magic-town-portal x"),
            Some("1 2 3 4"),
            None,
            (None, None),
            Some("runs no house"),
        ),
        (
            Some("downtown 96"),
            Some("1 2 3 4"),
            None,
            (None, None),
            Some("no recording"),
        ),
        (
            Some("magic-town-portal 96"),
            None,
            None,
            (None, None),
            Some("go together"),
        ),
        (
            Some("magic-town-portal 5"),
            None,
            None,
            (None, None),
            Some("go together"),
        ),
        (
            None,
            Some("1 2 3 4"),
            None,
            (None, None),
            Some("go together"),
        ),
        (
            Some("magic-town-portal 96"),
            Some("1 2 3 4"),
            Some("1"),
            (None, None),
            Some("not run on a replay"),
        ),
    ] {
        let mut fields = vec![
            (0, "tick", "1"),
            (1, "zoom", "far"),
            (2, "rotation", "0"),
            (3, "level", "1"),
            (4, "origin", "0 0"),
            (5, "walls", "up"),
            (6, "paused", "yes"),
            (7, "strip", "no"),
            (8, "original", original.as_str()),
            (9, "ours", hash.as_str()),
            (10, "floors", "frame 1.00"),
        ];
        if let Some(value) = recording {
            fields.push((11, "recording", value));
        }
        if let Some(value) = streams {
            fields.push((12, "streams", value));
        }
        if let Some(value) = paused_ticks {
            fields.push((13, "paused_ticks", value));
        }
        match (scene("a", &fields), want_err) {
            (Ok(s), None) if (s.recording, s.streams) == want => {}
            (Err(e), Some(err)) if e.contains(err) => {}
            (got, _) => {
                return Err(format!(
                    "scene with recording={recording:?}, streams={streams:?}, \
                     paused_ticks={paused_ticks:?} gives {:?}, want {want:?} err={want_err:?}",
                    got.map(|s| (s.recording, s.streams))
                ));
            }
        }
    }
    // Every leg but the last leaves, after its checks and answers: by the
    // trip it asked for, or with no request to the neighborhood view when
    // the next leg is loaded from it. The last stays. (`run` checks that
    // the last leg's come before its last scene.)
    for recording in &RECORDINGS {
        let Some((last, earlier)) = recording.legs.split_last() else {
            return Err(format!("recording {} has no legs", recording.name));
        };
        if last.leaves_after.is_some() || last.asks_trip_at.is_some() {
            return Err(format!("recording {}: its last leg leaves", recording.name));
        }
        // The first leg departs and no other does; frames are in order.
        for (i, leg) in recording.legs.iter().enumerate() {
            if (i == 0) != (leg.via == Via::Depart) {
                return Err(format!(
                    "recording {}: house {} is reached by {:?} as leg {i}",
                    recording.name, leg.house, leg.via
                ));
            }
            // Two panels can show in one update; the answers' order holds
            // them to theirs.
            if !leg.panels.is_sorted_by(|a, b| a.0 <= b.0) {
                return Err(format!(
                    "recording {}: house {}'s special panels are not in order",
                    recording.name, leg.house
                ));
            }
            // An update may be followed by more than one frame (while the
            // Help topics window stopped the updates, Scenario 4's seg4j).
            if leg.frames.is_some_and(|f| !f.is_sorted_by(|a, b| a <= b)) {
                return Err(format!(
                    "recording {}: house {}'s frames are not in order",
                    recording.name, leg.house
                ));
            }
        }
        // A trip on or home needs a trip under way; the neighborhood view
        // is reached only from home.
        let mut travelling = false;
        for leg in recording.legs {
            match leg.via {
                Via::Depart => travelling = true,
                Via::On { .. } if travelling => {}
                Via::Home if travelling => travelling = false,
                Via::Load { .. } if !travelling => {}
                _ => {
                    return Err(format!(
                        "recording {}: house {} is reached by {:?} {} a trip",
                        recording.name,
                        leg.house,
                        leg.via,
                        if travelling { "during" } else { "with no" }
                    ));
                }
            }
        }
        for (leg, next) in earlier.iter().zip(&recording.legs[1..]) {
            let leaves = leg.leaves_after.ok_or(format!(
                "recording {}: house {} is not the last leg and never leaves",
                recording.name, leg.house
            ))?;
            let loaded = matches!(next.via, Via::Load { .. });
            if loaded != leg.asks_trip_at.is_none()
                || leg.asks_trip_at.is_some_and(|at| at > leaves)
            {
                return Err(format!(
                    "recording {}: house {} leaves at {leaves}, not after its trip request, \
                     or asks for a trip before the neighborhood view",
                    recording.name, leg.house
                ));
            }
            if leg.checks.iter().any(|(at, _)| *at > leaves)
                || leg.answers.iter().any(|reply| reply.update > leaves)
                || leg.panels.iter().any(|(at, _, _)| *at > leaves)
                || leg.inputs.iter().any(|(at, _)| *at > leaves)
            {
                return Err(format!(
                    "recording {}: house {} has a check, answer or input after it leaves",
                    recording.name, leg.house
                ));
            }
        }
    }
    let twice = [
        (0, "recording", "magic-town-portal 96"),
        (1, "recording", "magic-town-portal 96"),
        (2, "streams", "1 2 3 4"),
        (3, "tick", "1"),
        (4, "zoom", "far"),
        (5, "rotation", "0"),
        (6, "level", "1"),
        (7, "origin", "0 0"),
        (8, "walls", "up"),
        (9, "paused", "yes"),
        (10, "strip", "no"),
        (11, "original", original.as_str()),
        (12, "ours", hash.as_str()),
        (13, "floors", "frame 1.00"),
    ];
    match scene("a", &twice) {
        Err(e) if e.contains("given twice") => {}
        other => {
            return Err(format!(
                "scene with two recordings gives {:?}, want `given twice`",
                other.map(|s| s.recording)
            ));
        }
    }
    Ok(())
}

/// The recording a scene replays and the leg its lot is:
/// `recording = <name> <house>`, as indexes in [`RECORDINGS`] and its legs.
fn recording(name: &str, value: &str) -> Result<(usize, usize), String> {
    let words: Vec<&str> = value.split_whitespace().collect();
    let [which, house] = words[..] else {
        return Err(format!(
            "{name}: `recording` is a recording's name and a house"
        ));
    };
    let index = RECORDINGS
        .iter()
        .position(|r| r.name == which)
        .ok_or(format!(
            "{name}: no recording {which:?}; known: {:?}",
            RECORDINGS.iter().map(|r| r.name).collect::<Vec<_>>()
        ))?;
    let legs = RECORDINGS[index].legs;
    let leg = house
        .parse::<u32>()
        .ok()
        .and_then(|house| legs.iter().position(|l| l.house == house))
        .ok_or(format!(
            "{name}: recording {which:?} runs no house {house:?}; it runs {:?}",
            legs.iter().map(|l| l.house).collect::<Vec<_>>()
        ))?;
    Ok((index, leg))
}

/// What the recording's update left, which the replay must reach:
/// `streams = <tick> <lot stream> <global stream> <C runtime stream>`.
fn streams(name: &str, value: &str) -> Result<[u32; 4], String> {
    let words: Vec<&str> = value.split_whitespace().collect();
    let [_, _, _, _] = words[..] else {
        return Err(format!(
            "{name}: `streams` is a tick and the lot, global and C runtime streams"
        ));
    };
    let mut out = [0; 4];
    for (slot, word) in out.iter_mut().zip(&words) {
        *slot = word
            .parse()
            .map_err(|_| format!("{name}: `streams` {word:?} is not a 32-bit number"))?;
    }
    Ok(out)
}

/// What a lot's update left: tick and the three streams, as `streams`.
fn streams_of(game: &Game) -> [u32; 4] {
    let world = game.lot().world();
    [
        world.ticks,
        world.lot_rng.state(),
        world.global_rng.state(),
        world.crt_rng.state(),
    ]
}

/// One scene of the manifest.
#[derive(Debug)]
struct Scene {
    name: String,
    /// The recording the scene replays and its leg (indexes in
    /// [`RECORDINGS`] and its legs);
    /// none for the Goth house.
    recording: Option<(usize, usize)>,
    /// The recording's tick and streams after the scene's update, which
    /// the replay must hold (given with `recording`, always).
    streams: Option<[u32; 4]>,
    tick: u32,
    paused_ticks: u32,
    /// Camera rotation already active before pausing an unrecorded scene
    /// (`0..=3`, default `0`). Any difference from `camera.rotation` is
    /// applied via `Move::Rotate(true)` after pausing so the native
    /// `0x4a7f9b -> 0x4b1bda` refresh runs in exact order.
    pre_rotation: u8,
    camera: Camera,
    paused: bool,
    strip: bool,
    /// The live-mode panel the strip shows: opened with its own button,
    /// or, in a replay, the one the recording opened.
    panel: Option<LivePanel>,
    /// Where the player pressed to open the selected Sim's pie menu on the
    /// object under that point, for the frame only.
    pie: Option<[i32; 2]>,
    /// Where the player pressed the selected person's family portrait, so
    /// that its tip balloon shows, for the frame only.
    tip: Option<[i32; 2]>,
    /// The points the pointer moves to, in order, before the frame, so the
    /// cutaway holds the rooms the original's pointer passed over. The
    /// scene's camera starts with none.
    pointer: Vec<[i32; 2]>,
    file: String,
    original_sha256: String,
    ours_sha256: String,
    /// Left out: [left, top, right, bottom) rectangles.
    leave_out: Vec<[i64; 4]>,
    /// Each class's floor, in hundredths of a percent.
    floors: BTreeMap<&'static str, u32>,
    /// Written with `floors = none`: only `SIMS_RATCHET_NEW` sets its
    /// floors.
    new: bool,
    /// The manifest's lines that hold `ours` and `floors`, which an update
    /// rewrites.
    ours_line: usize,
    floors_line: usize,
}

/// Reads the manifest: a `[name]` line opens a scene, then one
/// `key = value` line for each setting. `#` starts a comment line.
fn parse(text: &str) -> Result<Vec<Scene>, String> {
    let mut scenes = Vec::new();
    let mut fields: Vec<(usize, &str, &str)> = Vec::new();
    let mut name: Option<&str> = None;
    let mut finish = |name: Option<&str>, fields: &mut Vec<(usize, &str, &str)>| {
        if let Some(name) = name {
            scenes.push(scene(name, fields));
        }
        fields.clear();
    };
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            finish(name, &mut fields);
            let new = rest
                .strip_suffix(']')
                .ok_or(format!("line {}: {line}", n + 1))?;
            // The name names the difference images too.
            if new.is_empty()
                || !new
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            {
                return Err(format!(
                    "line {}: a scene's name is lowercase letters, digits and hyphens: {new:?}",
                    n + 1
                ));
            }
            name = Some(new);
            continue;
        }
        let (key, value) = line
            .split_once(" = ")
            .ok_or(format!("line {}: not `key = value`: {line}", n + 1))?;
        if name.is_none() {
            return Err(format!(
                "line {}: a setting before the first scene: {line}",
                n + 1
            ));
        }
        fields.push((n, key, value));
    }
    finish(name, &mut fields);
    let scenes: Vec<Scene> = scenes.into_iter().collect::<Result<_, _>>()?;
    let mut names = std::collections::BTreeSet::new();
    if let Some(twice) = scenes.iter().find(|s| !names.insert(s.name.as_str())) {
        return Err(format!("two scenes named {:?}", twice.name));
    }
    if let Some(missing) = BASELINE.iter().find(|b| !names.contains(*b)) {
        return Err(format!(
            "no `[{missing}]`: the baseline scenes stay in the manifest"
        ));
    }
    if let Some(reset) = scenes
        .iter()
        .find(|s| s.new && BASELINE.contains(&s.name.as_str()))
    {
        return Err(format!(
            "`[{}]` is a baseline scene: it keeps its hash and floors (`none` is only for a \
             new scene)",
            reset.name
        ));
    }
    Ok(scenes)
}

/// A floor in hundredths of a percent: `96.51` is 9651. A floor is
/// written with digits, a point and exactly two decimals, at most
/// `100.00`.
fn hundredths(word: &str) -> Option<u32> {
    let (whole, part) = word.split_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // At most three whole digits before any arithmetic, so nothing can
    // overflow.
    if !digits(whole) || whole.len() > 3 || part.len() != 2 || !digits(part) {
        return None;
    }
    let value = whole.parse::<u32>().ok()? * 100 + part.parse::<u32>().ok()?;
    (value <= 10_000).then_some(value)
}

fn scene(name: &str, fields: &[(usize, &str, &str)]) -> Result<Scene, String> {
    const KEYS: [&str; 21] = [
        "about",
        "recording",
        "streams",
        "tick",
        "paused_ticks",
        "pre_rotation",
        "zoom",
        "rotation",
        "level",
        "origin",
        "walls",
        "paused",
        "strip",
        "panel",
        "pie",
        "tip",
        "pointer",
        "original",
        "ours",
        "leave_out",
        "floors",
    ];
    for (n, key, _) in fields {
        if !KEYS.contains(key) {
            return Err(format!("{name}: line {}: no setting {key:?}", n + 1));
        }
        if *key != "leave_out" && fields.iter().filter(|f| f.1 == *key).count() > 1 {
            return Err(format!("{name}: `{key}` is given twice"));
        }
    }
    let get = |key: &str| -> Result<(usize, &str), String> {
        fields
            .iter()
            .find(|f| f.1 == key)
            .map(|f| (f.0, f.2))
            .ok_or(format!("{name}: no `{key}`"))
    };
    let number = |key: &str, word: &str| -> Result<i64, String> {
        word.parse()
            .map_err(|_| format!("{name}: `{key}`: {word:?}"))
    };
    let yes = |key: &str| -> Result<bool, String> {
        match get(key)?.1 {
            "yes" => Ok(true),
            "no" => Ok(false),
            other => Err(format!("{name}: `{key}` is yes or no, not {other:?}")),
        }
    };
    let origin: Vec<i64> = get("origin")?
        .1
        .split_whitespace()
        .map(|w| number("origin", w))
        .collect::<Result<_, _>>()?;
    let [x, y] = origin[..] else {
        return Err(format!("{name}: `origin` is two numbers"));
    };
    let camera = Camera {
        zoom: match get("zoom")?.1 {
            "far" => Zoom::Far,
            "medium" => Zoom::Medium,
            "near" => Zoom::Near,
            other => return Err(format!("{name}: zoom {other:?}")),
        },
        rotation: {
            let rot = u8::try_from(number("rotation", get("rotation")?.1)?)
                .map_err(|e| format!("{name}: {e}"))?;
            if rot > 3 {
                return Err(format!(
                    "{name}: rotation {rot} out of range (expected 0..=3)"
                ));
            }
            rot
        },
        level: i32::try_from(number("level", get("level")?.1)?)
            .map_err(|e| format!("{name}: {e}"))?,
        origin: [
            i32::try_from(x).map_err(|e| format!("{name}: {e}"))?,
            i32::try_from(y).map_err(|e| format!("{name}: {e}"))?,
        ],
        walls: match get("walls")?.1 {
            "up" => Walls::Up,
            "cutaway" => Walls::Cutaway,
            "down" => Walls::Down,
            other => return Err(format!("{name}: walls {other:?}")),
        },
        focus: Default::default(),
    };
    let (file, original_sha256) = get("original")?
        .1
        .split_once(' ')
        .ok_or(format!("{name}: `original` is a file and its SHA-256"))?;
    // A plain file name: the references are the files in SIMS_RATCHET.
    let plain = matches!(
        Path::new(file).components().collect::<Vec<_>>()[..],
        [std::path::Component::Normal(_)]
    );
    if !plain || file.contains(['/', '\\']) {
        return Err(format!(
            "{name}: `original` {file:?} is not a plain file name inside SIMS_RATCHET"
        ));
    }
    let (ours_line, ours) = get("ours")?;
    let mut leave_out = Vec::new();
    for (_, _, value) in fields.iter().filter(|f| f.1 == "leave_out") {
        let words: Vec<&str> = value.splitn(5, ' ').collect();
        if words.len() < 5 {
            return Err(format!("{name}: `leave_out` is a rectangle and a reason"));
        }
        let mut rect = [0; 4];
        for (r, w) in rect.iter_mut().zip(&words) {
            *r = number("leave_out", w)?;
        }
        let [left, top, right, bottom] = rect;
        // Inside the frame and not empty: a typo must not hide the rest
        // of a row.
        if !(0 <= left && left < right && right <= WIDTH as i64)
            || !(0 <= top && top < bottom && bottom <= HEIGHT as i64)
        {
            return Err(format!(
                "{name}: `leave_out` {rect:?} is not a rectangle inside {WIDTH} by {HEIGHT}"
            ));
        }
        leave_out.push(rect);
    }
    let (floors_line, floor_words) = get("floors")?;
    // `floors = none` with `ours = none` starts a new scene:
    // SIMS_RATCHET_NEW sets both. One without the other is an error.
    let new = floor_words == "none";
    if new != (ours == "none") {
        return Err(format!(
            "{name}: a new scene has both `ours = none` and `floors = none`, not one of them"
        ));
    }
    let words: Vec<&str> = if new {
        Vec::new()
    } else {
        floor_words.split_whitespace().collect()
    };
    let mut floors = BTreeMap::new();
    for pair in words.chunks(2) {
        let [class, value] = pair else {
            return Err(format!("{name}: `floors` is class and share pairs"));
        };
        let Some(&class) = CLASSES.iter().find(|c| *c == class) else {
            return Err(format!("{name}: no class {class:?}"));
        };
        let floor = hundredths(value).ok_or(format!(
            "{name}: floor {value:?} is not a share with two decimals, at most 100.00"
        ))?;
        if floors.insert(class, floor).is_some() {
            return Err(format!("{name}: two floors for {class}"));
        }
    }
    let paused = yes("paused")?;
    let paused_ticks = match fields.iter().find(|f| f.1 == "paused_ticks") {
        Some((_, _, value)) => {
            if !paused {
                return Err(format!("{name}: `paused_ticks` requires `paused = yes`"));
            }
            u32::try_from(number("paused_ticks", value)?)
                .map_err(|e| format!("{name}: `paused_ticks`: {e}"))?
        }
        None => 0,
    };
    let recording = match fields.iter().find(|f| f.1 == "recording") {
        Some((_, _, value)) => Some(recording(name, value)?),
        None => None,
    };
    let streams = match fields.iter().find(|f| f.1 == "streams") {
        Some((_, _, value)) => Some(streams(name, value)?),
        None => None,
    };
    let tick =
        u32::try_from(number("tick", get("tick")?.1)?).map_err(|e| format!("{name}: {e}"))?;
    if recording.is_some() != streams.is_some() {
        return Err(format!(
            "{name}: `recording` and `streams` go together: a replay is held to the \
             recording at every scene"
        ));
    }
    if recording.is_some() && paused_ticks != 0 {
        return Err(format!("{name}: `paused_ticks` is not run on a replay"));
    }
    let pre_rotation = match fields.iter().find(|f| f.1 == "pre_rotation") {
        Some((_, _, value)) => {
            if recording.is_some() {
                return Err(format!("{name}: `pre_rotation` is not used on a replay"));
            }
            let rot = u8::try_from(number("pre_rotation", value)?)
                .map_err(|e| format!("{name}: `pre_rotation`: {e}"))?;
            if rot > 3 {
                return Err(format!(
                    "{name}: pre_rotation {rot} out of range (expected 0..=3)"
                ));
            }
            rot
        }
        None => 0,
    };
    let strip = yes("strip")?;
    let panel = match fields.iter().find(|f| f.1 == "panel") {
        Some((_, _, value)) => {
            if !strip {
                return Err(format!("{name}: `panel` requires `strip = yes`"));
            }
            Some(match *value {
                "needs" => LivePanel::Needs,
                "interests" => LivePanel::Interests,
                "relationships" => LivePanel::Relationships,
                "personality" => LivePanel::Personality,
                "job" => LivePanel::Job,
                "gifts" => LivePanel::Gifts,
                "house" => LivePanel::House,
                other => return Err(format!("{name}: panel {other:?}")),
            })
        }
        None => None,
    };
    let pie = match fields.iter().find(|f| f.1 == "pie") {
        Some((_, _, value)) => {
            let words: Vec<i64> = value
                .split_whitespace()
                .map(|w| number("pie", w))
                .collect::<Result<_, _>>()?;
            let [x, y] = words[..] else {
                return Err(format!("{name}: `pie` is two numbers"));
            };
            if !(0..WIDTH as i64).contains(&x) || !(0..HEIGHT as i64).contains(&y) {
                return Err(format!("{name}: `pie` ({x}, {y}) is outside the frame"));
            }
            if recording.is_none() {
                return Err(format!(
                    "{name}: `pie` is only for a scene a recording reaches"
                ));
            }
            Some([x as i32, y as i32])
        }
        None => None,
    };
    let tip = match fields.iter().find(|f| f.1 == "tip") {
        Some((_, _, value)) => {
            let words: Vec<i64> = value
                .split_whitespace()
                .map(|w| number("tip", w))
                .collect::<Result<_, _>>()?;
            let [x, y] = words[..] else {
                return Err(format!("{name}: `tip` is two numbers"));
            };
            if !(0..WIDTH as i64).contains(&x) || !(0..HEIGHT as i64).contains(&y) {
                return Err(format!("{name}: `tip` ({x}, {y}) is outside the frame"));
            }
            if recording.is_none() {
                return Err(format!(
                    "{name}: `tip` is only for a scene a recording reaches"
                ));
            }
            Some([x as i32, y as i32])
        }
        None => None,
    };
    let pointer = match fields.iter().find(|f| f.1 == "pointer") {
        Some((_, _, value)) => {
            let words: Vec<i64> = value
                .split_whitespace()
                .map(|w| number("pointer", w))
                .collect::<Result<_, _>>()?;
            if words.is_empty() || !words.len().is_multiple_of(2) {
                return Err(format!("{name}: `pointer` is pairs of numbers"));
            }
            if recording.is_none() {
                return Err(format!(
                    "{name}: `pointer` is only for a scene a recording reaches"
                ));
            }
            words
                .chunks(2)
                .map(|pair| {
                    let [x, y] = [pair[0], pair[1]];
                    if !(0..WIDTH as i64).contains(&x) || !(0..HEIGHT as i64).contains(&y) {
                        return Err(format!("{name}: `pointer` ({x}, {y}) is outside the frame"));
                    }
                    Ok([x as i32, y as i32])
                })
                .collect::<Result<_, _>>()?
        }
        None => Vec::new(),
    };
    Ok(Scene {
        name: name.to_string(),
        recording,
        streams,
        tick,
        paused_ticks,
        pre_rotation,
        camera,
        paused,
        strip,
        panel,
        pie,
        tip,
        pointer,
        file: file.to_string(),
        original_sha256: original_sha256.to_string(),
        ours_sha256: ours.to_string(),
        leave_out,
        floors,
        new,
        ours_line,
        floors_line,
    })
}

/// Opens or closes the panel's strip (the live mode's needs and the
/// like) with the mode's own button, as the player does, to match the
/// screenshot.
fn set_strip(game: &mut Game, open: bool) -> Result<(), String> {
    for _ in 0..2 {
        game.render();
        let items = game.panel();
        if items.iter().any(|i| matches!(i.kind, Kind::Stretched(_))) == open {
            return Ok(());
        }
        let toggle = items
            .iter()
            .find(|i| i.command == Some(Command::TogglePanel))
            .ok_or("the panel has no button that opens or closes its strip")?
            .rect;
        game.press([toggle.x + toggle.width / 2, toggle.y + toggle.height / 2]);
    }
    Err(format!(
        "the strip does not {}",
        if open { "open" } else { "close" }
    ))
}

/// Opens the live-mode panel `panel` with its own button, as the player
/// does, if it is not the one shown.
fn set_panel(game: &mut Game, panel: Option<LivePanel>) -> Result<(), String> {
    let Some(panel) = panel else {
        return Ok(());
    };
    if game.live_panel() != Some(panel) {
        game.render();
        let button = game
            .panel()
            .iter()
            .find(|i| i.command == Some(Command::OpenPanel(panel)))
            .ok_or(format!("the panel has no button that opens {panel:?}"))?
            .rect;
        game.press([button.x + button.width / 2, button.y + button.height / 2]);
    }
    if game.live_panel() != Some(panel) {
        return Err(format!("the {panel:?} panel does not open"));
    }
    Ok(())
}

/// Moves the pointer along `points`, as the original's did before its
/// screenshot, so the cutaway holds the rooms it passed over. A point on
/// the lot must have no object under it: reaching one lists the selected
/// Sim's pie menu on it, which changes the lot. So no menu may be listed
/// at any step: checked after each move (which follows the pointer on the
/// last frame) and after each frame drawn with the cutaway the move left
/// (which follows it again, and may expose an object there).
fn move_pointer(game: &mut Game, points: &[[i32; 2]]) -> Result<(), String> {
    let listed = |game: &Game, step: &str| match game.listed() {
        Some(listed) => Err(format!("{step} lists a pie menu {listed:?}")),
        None => Ok(()),
    };
    if points.is_empty() {
        return Ok(());
    }
    game.render();
    listed(game, "the frame before the pointer's path")?;
    for &point in points {
        if !game.over_panel(point)
            && let Some(object) = game.under(point)
        {
            return Err(format!(
                "the pointer's point {point:?} is on object {object}, which would list a pie menu"
            ));
        }
        game.hover(point);
        listed(game, &format!("the move to {point:?}"))?;
        game.render();
        listed(game, &format!("the frame after the move to {point:?}"))?;
    }
    Ok(())
}

/// Presses the selected person's family portrait at `point`, as the
/// player did, so its tip balloon opens at the next frame (on a static
/// frame, at once). The press on the selected person's portrait centres
/// the camera on them; the scene's `camera` is put back, as the original
/// had it when the screenshot was taken.
fn press_portrait(game: &mut Game, point: [i32; 2], camera: Camera) -> Result<(), String> {
    game.render();
    let (person, _) = sims_ui::hud::portrait_at(game.panel(), point)
        .ok_or(format!("no family portrait is at {point:?}"))?;
    if game.local_selected_sim() != Some(person) {
        return Err(format!(
            "the portrait at {point:?} is person {person}'s, who is not selected: the press would select them"
        ));
    }
    game.hover(point);
    let _ = game.press(point);
    let _ = game.release(point);
    // A still frame runs no clock, so the tip's timer is taken as run out.
    game.portrait_tip_now();
    game.view.camera = camera;
    Ok(())
}

/// Opens the selected Sim's pie menu on the object under `point`, as the
/// player's press there does (it lists the menu on the lot).
fn open_pie(game: &mut Game, point: [i32; 2]) -> Result<(), String> {
    game.render();
    let object = game
        .under(point)
        .ok_or(format!("nothing is under the pie's press at {point:?}"))?;
    game.press(point);
    if game.menu().is_none() {
        return Err(format!(
            "object {object}'s pie menu does not open at {point:?}"
        ));
    }
    Ok(())
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A binary PPM (P6, 8 bits a channel) of 800 by 600.
fn read_ppm(bytes: &[u8]) -> Result<Vec<[u8; 3]>, String> {
    let mut fields = Vec::new();
    let mut at = 0;
    while fields.len() < 4 {
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if bytes.get(at) == Some(&b'#') {
            while at < bytes.len() && bytes[at] != b'\n' {
                at += 1;
            }
            continue;
        }
        if at >= bytes.len() {
            return Err("the header ends early".into());
        }
        let start = at;
        while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        fields.push(String::from_utf8_lossy(&bytes[start..at]).into_owned());
    }
    let size = format!("{WIDTH} {HEIGHT}");
    if fields[0] != "P6" || format!("{} {}", fields[1], fields[2]) != size || fields[3] != "255" {
        return Err(format!("not an 8-bit P6 of {size}: {fields:?}"));
    }
    let pixels = bytes.get(at + 1..).unwrap_or_default();
    if pixels.len() != WIDTH * HEIGHT * 3 {
        return Err(format!("{} bytes of pixels", pixels.len()));
    }
    Ok(pixels.chunks(3).map(|c| [c[0], c[1], c[2]]).collect())
}

/// The colour in 16-bit colour: 5 bits of red, 6 of green, 5 of blue.
fn key([r, g, b]: [u8; 3]) -> [u8; 3] {
    [r >> 3, g >> 2, b >> 3]
}

/// Matched and counted pixels for each class.
type Shares = BTreeMap<&'static str, (u64, u64)>;

/// The share matched, in hundredths of a percent, rounded down: a share
/// meets a floor exactly when this is at least the floor. `counted` is
/// not zero.
fn share_of((matched, counted): (u64, u64)) -> u32 {
    u32::try_from(matched * 10_000 / counted).expect("at most 10000")
}

fn shown(hundredths: u32) -> String {
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}

fn compare(
    game: &Game,
    canvas: &Canvas,
    original: &[[u8; 3]],
    leave_out: &[[i64; 4]],
    mut diff: Option<&mut Canvas>,
) -> Shares {
    let world = game.lot().world();
    let ours = canvas.rgb565();
    let mut shares: Shares = CLASSES.iter().map(|&c| (c, (0, 0))).collect();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (xi, yi) = (x as i64, y as i64);
            if leave_out
                .iter()
                .any(|r| (r[0]..r[2]).contains(&xi) && (r[1]..r[3]).contains(&yi))
            {
                continue;
            }
            let point = [x as i32, y as i32];
            let class = if game.over_panel(point) {
                "panel"
            } else {
                match canvas.id_at(point[0], point[1]) {
                    None => "surface",
                    Some(id) => match world.objects.get(&id) {
                        Some(o) if o.person.is_some() => "people",
                        _ => "objects",
                    },
                }
            };
            let i = y * WIDTH + x;
            let same = key(ours[i]) == key(original[i]);
            for c in ["frame", class] {
                let entry = shares.get_mut(c).expect("a class");
                entry.0 += u64::from(same);
                entry.1 += 1;
            }
            if let Some(d) = diff.as_deref_mut() {
                let [r, g, b] = ours[i];
                let grey = ((u32::from(r) + u32::from(g) + u32::from(b)) / 6) as u8;
                d.color[i] = sims_render::pack_rgb(if same {
                    [grey, grey, grey]
                } else {
                    [255, 0, 255]
                });
            }
        }
    }
    shares
}

/// Opens a fresh Goth house at the ratchet's frame size.
fn open_goth(install: &Path) -> Result<Game, String> {
    let mut game = Game::open(&Options {
        house: goth_house(install),
        install: install.to_path_buf(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .map_err(|e| format!("the Goth house does not open: {e}"))?;
    game.resize([WIDTH as i32, HEIGHT as i32]);
    Ok(game)
}

fn open_unrecorded_house(install: &Path, house: i16) -> Result<Game, String> {
    let mut game = Game::open(&Options {
        house: install.join(format!("UserData/Houses/House{house:02}.iff")),
        install: install.to_path_buf(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .map_err(|e| format!("house {house} does not open: {e}"))?;
    game.resize([WIDTH as i32, HEIGHT as i32]);
    Ok(game)
}

/// A folder removed when this is dropped, on an error or a panic too.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl TempDir {
    /// A new folder under the system's temporary folder.
    fn new() -> Result<TempDir, String> {
        let mut n = 0;
        loop {
            let dir =
                std::env::temp_dir().join(format!("ratchet-replay-{}-{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(TempDir(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
                Err(e) => return Err(format!("{dir:?}: {e}")),
            }
        }
    }
}

/// What the player did, before the update it is listed at.
#[derive(Debug, Clone, Copy)]
enum Input {
    /// That one update runs in the options panel (the shell's own partial
    /// pass), then the panel goes back to live mode.
    Options,
    Pause,
    Unpause,
    /// The first entry of `object`'s pie menu, for `person`.
    Choose {
        person: u16,
        object: u16,
    },
    /// The entry of `object`'s pie menu whose name holds `text`, for
    /// `person`.
    Named {
        person: u16,
        object: u16,
        text: &'static str,
    },
    /// The entry of `object`'s pie menu that runs `routine`, for `person`.
    Routine {
        person: u16,
        object: u16,
        routine: u16,
    },
    /// Cancels `person`'s action of that unique number.
    Cancel {
        person: u16,
        uid: i32,
    },
    /// A portrait click: `person` becomes the selected Sim.
    Select {
        person: u16,
    },
    /// The panel's rotate button: the view's rotation becomes this, which
    /// the simulation reads (Find Location For's mode 5, `0x43491c`).
    Rotate(u8),
    /// A live-mode panel's own button: that panel opens.
    Panel(LivePanel),
    /// The recording's pie menu opened (true) or closed (false). The
    /// replay opens no menu of its own (a scene opens one for its frame
    /// only); while the recording's is open, the frames' interface passes
    /// run with the live panel held ([`Game::interface_frame`]).
    Menu(bool),
    /// `person`'s pie menu on `object` listed as the pointer reached it
    /// (`0x48c834`), with no menu opened or entry picked.
    List {
        person: u16,
        object: u16,
    },
    /// An animator refresh of `person` (`0x58da12` with 0) that the
    /// original's interface made and no input of the recording explains
    /// (`Lot::refresh_animator`).
    Refresh {
        person: u16,
    },
    /// The pointer reached the entry of the last listing (`List`) that
    /// runs `routine` (`0x48df28`), which checks it again for `person`.
    Highlight {
        person: u16,
        routine: u16,
    },
    /// `person` chooses the entry of the last listing that runs
    /// `routine`: the choice checks it again first (`0x5eb433` ->
    /// `0x48df28`) and queues the action as that check left it.
    Pick {
        person: u16,
        routine: u16,
    },
}

/// The player's answer to a special panel the lot shows.
#[derive(Debug, Clone, Copy)]
enum Panel {
    /// The lot picker picks this house.
    Lot(i16),
    /// The selection panel (the outfit editor) takes entry `index`, or is
    /// cancelled.
    Selection { accepted: bool, index: i16 },
}

impl Panel {
    fn response(self) -> SpecialPanelResponse {
        match self {
            Panel::Lot(house) => SpecialPanelResponse::Lot(Some(house)),
            Panel::Selection { accepted, index } => {
                SpecialPanelResponse::Selection { accepted, index }
            }
        }
    }
}

/// A recording of the original that scenes replay: the private capture
/// their screenshots come from. It starts from the neighborhood as the
/// recorded departure saved it, departs from the trip request recorded
/// (the hole's Jump In, the cab's), and runs each lot with the player's
/// input at the update it came in, in strict mode, so that the lot stays
/// in step with the recording (the legs' checks and the scenes' `streams`
/// hold it to that).
///
/// What the recording does not hold is given here: the host clock the
/// destination's streams are seeded from, the C runtime's stream after
/// the map screen, and the trip request's fields (the game keeps the
/// request outside the house file).
struct Recording {
    name: &'static str,
    /// The neighborhood's `UserData` at the departure, a plain ustar
    /// archive in SIMS_RATCHET, and its SHA-256.
    archive: &'static str,
    archive_sha256: &'static str,
    home: u32,
    /// The home object that went, whose GUID leads the trip.
    traveler: u16,
    /// The neighbor whose inventory the trip's call saved the traveler's
    /// state in.
    saved: i16,
    /// Whether a tree asked for the trip, whose rest the trip home runs
    /// (`Lot::set_trip_request_from_tree`); otherwise the request has no
    /// tree behind it (`Lot::set_trip_request`).
    from_tree: bool,
    /// The action serial the home lot had given when it left (the
    /// game's, which no save holds), if the recording logs it.
    action_serial: Option<i32>,
    host_clock: u32,
    crt_at_departure: u32,
    /// The home objects whose types' instance lists the home lot is given
    /// as it loads, before the departure (`Lot::hold_instance_lists`): the
    /// game the archive was saved in had made them, and the game, not the
    /// lot, keeps them. Each trip carries them on to the next lot
    /// (docs/decisions/20261130-travel-carry-instance-lists.md).
    held_lists: &'static [u16],
    /// The lots the recording runs, in order: the destination first,
    /// then, after each trip home, the next lot. Scenes name a leg by its
    /// house.
    legs: &'static [Leg],
}

/// The player's answer to a dialog the lot shows, a notice's too.
struct Reply {
    /// The update the dialog is shown in.
    update: u32,
    /// The object that shows it.
    caller: u16,
    /// The status of the button chosen (2 the first, 3 the second).
    status: u8,
    /// Whether the player pressed the button while the dialog was open,
    /// so the wait check published its bitmap to global 12 (`0x4764fe`);
    /// a notice the recording answers with no press leaves it alone.
    pressed: bool,
}

/// How the replay reaches a leg's lot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Via {
    /// The departure from the home lot (the recording's first leg only).
    Depart,
    /// A trip on from the leg before, which asked for it, to another
    /// destination; `host_clock` is the reading its streams are seeded
    /// from.
    On { host_clock: u32 },
    /// The trip home from the leg before, which asked for it.
    Home,
    /// The player left the leg before for the neighborhood view and
    /// opened this house from it: the game loads it in the game the
    /// earlier legs ran (`sims_vm::travel::HeldGame`), from the house file
    /// no save has written. `crt` is the C runtime's state the
    /// neighborhood view left, and `tree_bits` the saved frames whose
    /// arena words had bit 15 set as the original read them (`0x4746e4`),
    /// object then frame index: neither is in the files.
    Load {
        crt: u32,
        tree_bits: &'static [(u16, usize)],
    },
}

/// One lot of a recording, from its load.
struct Leg {
    house: u32,
    via: Via,
    /// The updates after which the original drew a frame between updates
    /// (the capture's frame hook), counted from the lot's load; none for
    /// the default schedule. A frame's first draw snaps a walker's
    /// animation, so the lot's streams follow them.
    frames: Option<&'static [u32]>,
    /// The player's input, by update from the lot's load.
    inputs: &'static [(u32, Input)],
    /// The answer to every dialog the lot shows, notices included, in
    /// order. The lot asks for each (none is queued, whatever its save
    /// holds), and the replay gives the next answer only to the dialog
    /// it names; any other dialog, or an answer whose dialog ours does not
    /// show by its update, fails the replay.
    answers: &'static [Reply],
    /// The answer to every special panel the lot shows, in order, by the
    /// update that shows it and the request it shows. The lot asks for
    /// each (none is queued), and another panel or update, or an answer
    /// whose panel ours does not show by its update, fails the replay.
    panels: &'static [(u32, SpecialPanelRequest, Panel)],
    /// The update whose script asked for the trip to the next leg; none on
    /// the last.
    asks_trip_at: Option<u32>,
    /// The update after which the lot left for the next leg, at or after
    /// the update whose script asked for the trip (the original runs on
    /// until its shell leaves), or the last update before the player
    /// went to the neighborhood view, when the next leg is a
    /// [`Via::Load`]; none on the last.
    leaves_after: Option<u32>,
    /// Updates where the replay must hold the recording's tick and
    /// streams (as a scene's `streams`), checked as the replay passes
    /// them (update 0 at the load).
    checks: &'static [(u32, [u32; 4])],
    /// The update from which the global stream is the port's, not the
    /// original's: the original's interface draws from it there and the
    /// port does not model that (the decision records name each). From
    /// it on, the checks and scenes hold the tick, the lot stream and the
    /// C runtime stream alone.
    global_from: Option<u32>,
}

impl Leg {
    /// Whether the replay's words `got` hold the recording's `want` at
    /// update `at`.
    fn holds(&self, at: u32, got: [u32; 4], want: [u32; 4]) -> bool {
        let skip = self.global_from.is_some_and(|from| at >= from);
        (0..4).all(|i| (skip && i == 2) || got[i] == want[i])
    }

    /// The frame schedule the lot is loaded with.
    fn frames(&self) -> Frames {
        match self.frames {
            Some(after) => Frames {
                after: after.to_vec(),
                every: Vec::new(),
            },
            None => Frames::default(),
        }
    }
}

/// The frames the original drew on lot 21 of the Downtown recording,
/// between updates (the capture's frame hook; the 97 updates the capture
/// lost, 2891 to 2987, drew theirs every 30 ticks as around them).
const DOWNTOWN_21_FRAMES: [u32; 146] = [
    1, 12, 42, 72, 102, 132, 162, 192, 222, 252, 282, 312, 342, 372, 402, 432, 462, 476, 506, 536,
    553, 583, 595, 608, 620, 650, 680, 695, 725, 755, 785, 815, 845, 867, 897, 927, 957, 987, 1017,
    1047, 1077, 1107, 1137, 1167, 1197, 1227, 1257, 1287, 1317, 1320, 1350, 1380, 1410, 1440, 1470,
    1500, 1530, 1560, 1590, 1620, 1650, 1680, 1710, 1740, 1770, 1800, 1828, 1838, 1851, 1881, 1890,
    1903, 1933, 1963, 1993, 2023, 2053, 2083, 2113, 2143, 2173, 2203, 2217, 2247, 2277, 2307, 2337,
    2367, 2385, 2386, 2416, 2446, 2476, 2506, 2536, 2566, 2596, 2626, 2656, 2686, 2716, 2746, 2776,
    2806, 2836, 2866, 2896, 2926, 2956, 2986, 3016, 3046, 3076, 3106, 3136, 3152, 3182, 3212, 3242,
    3272, 3302, 3332, 3362, 3392, 3422, 3452, 3482, 3512, 3542, 3572, 3602, 3632, 3662, 3692, 3722,
    3752, 3782, 3812, 3842, 3872, 3902, 3932, 3962, 3992, 4022, 4069,
];

/// The frames the original drew on lot 26 of the Downtown recording.
const DOWNTOWN_26_FRAMES: [u32; 140] = [
    1, 12, 42, 51, 81, 111, 141, 171, 201, 231, 261, 283, 296, 306, 322, 325, 335, 365, 395, 425,
    455, 485, 515, 545, 575, 605, 635, 665, 695, 725, 755, 785, 815, 845, 871, 901, 931, 948, 961,
    974, 1002, 1010, 1024, 1054, 1084, 1114, 1144, 1174, 1204, 1236, 1266, 1296, 1320, 1350, 1380,
    1410, 1440, 1470, 1500, 1530, 1531, 1560, 1590, 1620, 1650, 1680, 1710, 1740, 1770, 1800, 1830,
    1843, 1854, 1878, 1890, 1901, 1931, 1961, 1991, 2010, 2040, 2070, 2100, 2130, 2160, 2190, 2220,
    2249, 2281, 2311, 2313, 2343, 2373, 2403, 2433, 2463, 2493, 2523, 2553, 2583, 2613, 2643, 2673,
    2703, 2733, 2763, 2793, 2823, 2831, 2832, 2862, 2892, 2922, 2952, 2982, 3012, 3042, 3072, 3102,
    3132, 3162, 3192, 3222, 3252, 3282, 3312, 3342, 3372, 3402, 3410, 3440, 3470, 3500, 3530, 3560,
    3590, 3620, 3650, 3680, 3710,
];

/// The frames the original drew on house 5 at the end of the second
/// recording: seg3u's, then Scenario 4's seg4a to seg4k, counted from the
/// load. 45 follow seg4j's update 861 (leg update 16955), while the Help
/// topics window stopped the updates.
const HOME_5_FRAMES: [u32; 693] = [
    1, 18, 19, 49, 79, 109, 121, 151, 181, 211, 241, 271, 301, 331, 361, 391, 421, 451, 481, 511,
    541, 571, 601, 631, 661, 691, 721, 751, 781, 811, 841, 871, 901, 931, 961, 991, 1021, 1051,
    1081, 1111, 1141, 1171, 1201, 1231, 1261, 1291, 1321, 1351, 1381, 1411, 1441, 1471, 1501, 1531,
    1561, 1591, 1621, 1651, 1681, 1711, 1741, 1771, 1801, 1831, 1861, 1891, 1921, 1951, 1981, 2011,
    2041, 2071, 2101, 2131, 2161, 2191, 2221, 2251, 2281, 2311, 2341, 2371, 2401, 2431, 2461, 2491,
    2521, 2534, 2535, 2565, 2566, 2577, 2594, 2624, 2654, 2684, 2714, 2744, 2774, 2804, 2834, 2847,
    2877, 2907, 2937, 2967, 2997, 3027, 3057, 3087, 3117, 3147, 3177, 3207, 3237, 3267, 3297, 3327,
    3357, 3387, 3417, 3447, 3477, 3507, 3537, 3567, 3597, 3627, 3657, 3687, 3717, 3747, 3777, 3807,
    3837, 3867, 3897, 3927, 3957, 3987, 4017, 4047, 4077, 4107, 4137, 4167, 4197, 4227, 4257, 4287,
    4317, 4347, 4377, 4407, 4437, 4467, 4497, 4527, 4557, 4587, 4617, 4647, 4677, 4707, 4737, 4767,
    4788, 4789, 4819, 4849, 4879, 4909, 4939, 4969, 4999, 5029, 5059, 5089, 5119, 5149, 5179, 5209,
    5239, 5269, 5299, 5329, 5359, 5389, 5419, 5449, 5479, 5509, 5539, 5569, 5599, 5629, 5659, 5689,
    5719, 5749, 5779, 5809, 5839, 5869, 5899, 5929, 5959, 5989, 6019, 6049, 6079, 6109, 6139, 6169,
    6199, 6229, 6259, 6289, 6319, 6349, 6379, 6409, 6439, 6469, 6499, 6529, 6559, 6589, 6619, 6649,
    6679, 6709, 6739, 6769, 6786, 6787, 6817, 6847, 6877, 6907, 6937, 6967, 6997, 7027, 7057, 7087,
    7117, 7147, 7177, 7207, 7237, 7267, 7297, 7327, 7357, 7387, 7417, 7447, 7477, 7507, 7537, 7567,
    7597, 7627, 7657, 7687, 7717, 7747, 7777, 7807, 7837, 7867, 7897, 7927, 7957, 7987, 8017, 8047,
    8077, 8107, 8137, 8167, 8197, 8227, 8257, 8287, 8317, 8347, 8377, 8407, 8437, 8467, 8497, 8527,
    8557, 8587, 8617, 8647, 8677, 8707, 8737, 8767, 8797, 8827, 8857, 8887, 8917, 8947, 8977, 9007,
    9037, 9067, 9097, 9127, 9157, 9187, 9217, 9247, 9277, 9307, 9337, 9367, 9397, 9427, 9457, 9487,
    9517, 9547, 9577, 9607, 9637, 9667, 9697, 9727, 9757, 9787, 9817, 9847, 9877, 9907, 9937, 9967,
    9997, 10027, 10057, 10087, 10117, 10147, 10177, 10207, 10237, 10267, 10297, 10327, 10357,
    10387, 10417, 10447, 10477, 10507, 10537, 10567, 10597, 10627, 10657, 10687, 10717, 10747,
    10777, 10807, 10824, 10825, 10855, 10885, 10915, 10945, 10975, 11005, 11035, 11065, 11095,
    11125, 11155, 11185, 11215, 11245, 11275, 11305, 11335, 11365, 11395, 11425, 11455, 11485,
    11515, 11545, 11575, 11605, 11635, 11665, 11695, 11725, 11755, 11785, 11815, 11845, 11875,
    11905, 11935, 11965, 11995, 12025, 12055, 12085, 12115, 12145, 12175, 12205, 12235, 12265,
    12295, 12325, 12355, 12385, 12415, 12445, 12475, 12505, 12535, 12565, 12595, 12625, 12655,
    12685, 12715, 12745, 12775, 12805, 12835, 12865, 12895, 12925, 12955, 12985, 13015, 13045,
    13075, 13105, 13135, 13165, 13195, 13225, 13255, 13285, 13315, 13319, 13320, 13350, 13380,
    13410, 13440, 13470, 13500, 13530, 13560, 13590, 13591, 13621, 13651, 13681, 13711, 13741,
    13771, 13801, 13831, 13861, 13891, 13921, 13951, 13981, 14011, 14041, 14071, 14101, 14102,
    14132, 14162, 14192, 14222, 14252, 14282, 14312, 14342, 14372, 14402, 14432, 14433, 14463,
    14493, 14523, 14553, 14583, 14613, 14643, 14673, 14703, 14733, 14763, 14793, 14823, 14853,
    14883, 14899, 14929, 14959, 14989, 15019, 15049, 15057, 15087, 15117, 15147, 15177, 15207,
    15237, 15267, 15297, 15327, 15357, 15387, 15417, 15447, 15477, 15507, 15537, 15567, 15597,
    15627, 15657, 15687, 15717, 15747, 15777, 15807, 15837, 15867, 15897, 15914, 15944, 15974,
    16004, 16034, 16064, 16094, 16124, 16154, 16184, 16214, 16244, 16274, 16304, 16334, 16364,
    16394, 16424, 16454, 16484, 16514, 16521, 16551, 16581, 16611, 16641, 16671, 16701, 16731,
    16761, 16775, 16805, 16835, 16865, 16895, 16925, 16955, 16955, 16955, 16955, 16955, 16955,
    16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955,
    16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955,
    16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955, 16955,
    16985, 17015, 17045, 17075, 17105, 17135, 17165, 17195, 17225, 17255, 17285, 17315, 17345,
    17375, 17405, 17435, 17465, 17495, 17525, 17555, 17585, 17615, 17645, 17675, 17705, 17735,
    17765, 17795, 17825, 17855, 17885, 17915, 17945, 17975, 17976, 18006, 18036, 18066, 18096,
    18126, 18156, 18186, 18216, 18246, 18276, 18306, 18336, 18366, 18396, 18426, 18427, 18457,
    18487, 18517, 18547, 18577, 18607, 18637, 18667, 18697, 18727, 18757, 18787, 18817, 18847,
];

/// The frames the original drew on house 69 of the Downtown recording
/// (Scenario 3's `house69-pet-20261127`, seg5d to seg6h), counted from the
/// lot's load: each segment's frame watch, its updates offset by the
/// segments before it.
const HOUSE_69_FRAMES: [u32; 556] = [
    3, 4, 24, 54, 84, 114, 144, 174, 175, 196, 226, 256, 286, 316, 346, 376, 406, 436, 466, 496,
    526, 556, 586, 616, 646, 676, 706, 736, 766, 767, 797, 827, 857, 887, 917, 947, 977, 978, 1008,
    1038, 1068, 1098, 1128, 1158, 1188, 1218, 1248, 1249, 1279, 1309, 1339, 1369, 1399, 1429, 1459,
    1489, 1519, 1549, 1579, 1609, 1639, 1643, 1673, 1703, 1733, 1759, 1785, 1815, 1845, 1856, 1886,
    1916, 1946, 1976, 2006, 2036, 2066, 2096, 2126, 2156, 2186, 2216, 2246, 2247, 2277, 2307, 2337,
    2367, 2397, 2427, 2457, 2487, 2517, 2518, 2548, 2578, 2608, 2638, 2668, 2698, 2728, 2758, 2759,
    2789, 2819, 2849, 2879, 2909, 2939, 2940, 2970, 3000, 3030, 3060, 3090, 3120, 3150, 3180, 3210,
    3240, 3270, 3300, 3330, 3360, 3390, 3420, 3450, 3480, 3510, 3540, 3570, 3600, 3630, 3660, 3690,
    3720, 3750, 3780, 3810, 3840, 3870, 3900, 3930, 3960, 3990, 4020, 4050, 4080, 4110, 4140, 4170,
    4200, 4230, 4260, 4290, 4320, 4350, 4380, 4381, 4411, 4441, 4471, 4501, 4531, 4561, 4591, 4621,
    4651, 4681, 4711, 4741, 4771, 4801, 4831, 4851, 4865, 4883, 4913, 4943, 4973, 4991, 5008, 5038,
    5068, 5098, 5128, 5158, 5188, 5218, 5248, 5278, 5308, 5338, 5368, 5398, 5428, 5429, 5459, 5489,
    5519, 5549, 5579, 5609, 5639, 5640, 5670, 5700, 5730, 5760, 5790, 5820, 5850, 5880, 5910, 5940,
    5970, 6000, 6030, 6060, 6090, 6120, 6150, 6180, 6210, 6240, 6270, 6300, 6326, 6346, 6376, 6406,
    6436, 6466, 6496, 6511, 6536, 6554, 6574, 6596, 6626, 6656, 6686, 6716, 6746, 6776, 6806, 6836,
    6866, 6867, 6897, 6927, 6957, 6987, 7017, 7047, 7077, 7107, 7137, 7138, 7168, 7198, 7228, 7258,
    7288, 7318, 7348, 7378, 7408, 7438, 7468, 7498, 7528, 7558, 7588, 7618, 7648, 7678, 7708, 7738,
    7768, 7798, 7813, 7826, 7840, 7870, 7900, 7930, 7960, 7990, 8020, 8050, 8080, 8110, 8140, 8170,
    8200, 8230, 8260, 8290, 8320, 8350, 8380, 8410, 8440, 8470, 8500, 8530, 8560, 8590, 8620, 8650,
    8680, 8710, 8740, 8770, 8800, 8830, 8860, 8890, 8920, 8950, 8980, 9010, 9040, 9041, 9071, 9101,
    9131, 9161, 9185, 9200, 9227, 9242, 9262, 9280, 9310, 9340, 9370, 9400, 9430, 9460, 9490, 9520,
    9521, 9551, 9581, 9611, 9641, 9671, 9701, 9731, 9761, 9791, 9821, 9822, 9852, 9882, 9912, 9942,
    9972, 10002, 10032, 10062, 10092, 10122, 10152, 10182, 10183, 10213, 10243, 10273, 10303,
    10333, 10363, 10393, 10423, 10453, 10454, 10484, 10514, 10544, 10574, 10604, 10634, 10664,
    10694, 10724, 10754, 10784, 10814, 10844, 10874, 10875, 10905, 10935, 10965, 10995, 11025,
    11055, 11085, 11115, 11116, 11146, 11176, 11206, 11236, 11266, 11296, 11326, 11356, 11386,
    11387, 11417, 11447, 11477, 11507, 11537, 11567, 11597, 11627, 11657, 11658, 11688, 11718,
    11748, 11778, 11808, 11838, 11868, 11898, 11928, 11958, 11988, 12018, 12048, 12078, 12108,
    12138, 12168, 12198, 12228, 12251, 12277, 12307, 12337, 12367, 12397, 12427, 12457, 12487,
    12517, 12547, 12577, 12607, 12637, 12667, 12697, 12727, 12757, 12787, 12817, 12847, 12877,
    12907, 12908, 12938, 12968, 12998, 13028, 13058, 13088, 13118, 13137, 13164, 13189, 13219,
    13249, 13279, 13309, 13339, 13369, 13399, 13429, 13459, 13489, 13490, 13520, 13550, 13580,
    13610, 13640, 13670, 13700, 13730, 13760, 13790, 13791, 13821, 13851, 13881, 13911, 13941,
    13971, 14001, 14031, 14061, 14091, 14121, 14122, 14152, 14182, 14212, 14242, 14272, 14302,
    14332, 14362, 14392, 14422, 14452, 14453, 14483, 14513, 14543, 14573, 14603, 14633, 14663,
    14693, 14723, 14753, 14754, 14784, 14814, 14844, 14874, 14904, 14934, 14964, 14994, 14995,
    15025, 15055, 15085, 15115, 15145, 15175, 15205, 15235, 15265, 15295, 15325, 15326, 15356,
    15386, 15416,
];

/// The saved frames of house 69 whose arena words had bit 15 set as the
/// original read them (`0x4746e4`): those the recording's entry dump shows
/// with it, object then frame index.
const HOUSE_69_TREE_BITS: [(u16, usize); 73] = [
    (7, 1),
    (11, 1),
    (13, 1),
    (16, 2),
    (59, 1),
    (59, 2),
    (71, 1),
    (74, 1),
    (83, 1),
    (89, 1),
    (90, 1),
    (102, 1),
    (114, 1),
    (115, 1),
    (116, 1),
    (117, 1),
    (118, 1),
    (122, 1),
    (132, 1),
    (133, 1),
    (134, 1),
    (135, 1),
    (142, 1),
    (142, 2),
    (145, 2),
    (148, 1),
    (155, 1),
    (158, 1),
    (181, 1),
    (182, 1),
    (201, 1),
    (208, 1),
    (209, 1),
    (210, 1),
    (211, 1),
    (213, 1),
    (214, 1),
    (215, 1),
    (217, 1),
    (218, 1),
    (221, 1),
    (224, 1),
    (229, 1),
    (230, 1),
    (232, 1),
    (233, 1),
    (234, 1),
    (235, 1),
    (236, 1),
    (237, 1),
    (239, 1),
    (240, 1),
    (243, 1),
    (244, 1),
    (245, 1),
    (246, 1),
    (247, 1),
    (250, 1),
    (251, 1),
    (255, 1),
    (256, 1),
    (257, 1),
    (259, 1),
    (261, 1),
    (262, 1),
    (263, 1),
    (265, 1),
    (266, 1),
    (269, 1),
    (295, 1),
    (298, 1),
    (301, 1),
    (355, 1),
];

/// The trips the recordings make: the Magic Town portal round trip
/// (`goth-magic-town-portal-20261127`), where Bella leaves the Goth house
/// by the hole for lot 96, buys at the food cart and goes home; and the
/// Downtown date (`goth-downtown-date-outfit-20261127`), where she takes
/// the cab to lot 21, kisses her date and cancels it, takes the cab on to
/// the clothing shop on lot 26, buys the Formalwear through the outfit
/// editor, cancels a second editor and takes the cab home. That game goes
/// on into the night on lot 5 (Scenario 4's recording), then, from the
/// neighborhood view, opens house 69 with its dog (Scenario 3's).
const RECORDINGS: [Recording; 2] = [
    Recording {
        name: "magic-town-portal",
        archive: "magic-town-portal-after-departure.tar",
        archive_sha256: "6f536c2ed148273666d38610d49a4b8bf2e79a685a6ec94eb6e10dcd295527c3",
        home: 5,
        traveler: 18,
        saved: 33,
        from_tree: false,
        action_serial: None,
        host_clock: 4_946_598,
        // After the map screen, before the home lot's departure save
        // (`0x43fb1b -> 0x43fba4`, which draws 64 for the recreated indicator
        // pair). The game's avatar registry keeps the adult skeleton across the
        // trip, so lot 96's load does not read its catalog again.
        crt_at_departure: 1_139_526_684,
        held_lists: &[],
        legs: &[
            Leg {
                house: 96,
                via: Via::Depart,
                frames: None,
                inputs: &[
                    (1, Input::Options),
                    (488, Input::Pause),
                    (578, Input::Unpause),
                    (
                        944,
                        Input::Choose {
                            person: 959,
                            object: 429,
                        },
                    ),
                    (1034, Input::Pause),
                    (1124, Input::Unpause),
                    (1575, Input::Pause),
                    (1665, Input::Unpause),
                    // Go Home through the hole.
                    (
                        2224,
                        Input::Choose {
                            person: 959,
                            object: 537,
                        },
                    ),
                ],
                answers: &[],
                panels: &[],
                asks_trip_at: Some(2492),
                leaves_after: Some(2492),
                // The update that asks to go home.
                checks: &[(2492, [259_138, 806_183_168, 3_362_678_232, 2_088_731_831])],
                global_from: None,
            },
            Leg {
                house: 5,
                via: Via::Home,
                frames: None,
                // The recording's unpause at update 463 comes after the
                // last scene (408): the replay does not reach it, so it is
                // left out.
                inputs: &[(373, Input::Pause)],
                answers: &[
                    // The Help System's question, No.
                    Reply {
                        update: 3,
                        caller: 15,
                        status: 3,
                        pressed: true,
                    },
                    // A notice, OK.
                    Reply {
                        update: 31,
                        caller: 362,
                        status: 2,
                        pressed: true,
                    },
                    // Four notices, closed with no press.
                    Reply {
                        update: 101,
                        caller: 360,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 101,
                        caller: 363,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 101,
                        caller: 364,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 101,
                        caller: 365,
                        status: 2,
                        pressed: false,
                    },
                ],
                panels: &[],
                asks_trip_at: None,
                leaves_after: None,
                checks: &[
                    (1, [94_440, 902_173_813, 3_202_590_978, 968_249_527]),
                    (2, [94_441, 104_925_104, 3_202_590_978, 968_249_527]),
                ],
                global_from: None,
            },
        ],
    },
    Recording {
        name: "downtown-date-outfit",
        archive: "downtown-date-outfit-after-departure.tar",
        archive_sha256: "75c3448a84d3aca566d1ca9d760ae826a587cf22d0aed6bf6630780cec750a76",
        home: 5,
        traveler: 18,
        saved: 33,
        // The phone's Go Downtown, from its tree.
        from_tree: true,
        action_serial: Some(122),
        host_clock: 7_787_115,
        // At seg2k-lot5's last update; the home lot's departure save draws 64
        // for the recreated indicator pair before lot 21's load starts.
        crt_at_departure: 3_441_510_286,
        // The portal's list (Set To Next mode 4), which the home leg's
        // night needs in the order the original's game kept it.
        held_lists: &[6],
        legs: &[
            Leg {
                house: 21,
                via: Via::Depart,
                frames: Some(&DOWNTOWN_21_FRAMES),
                inputs: &[
                    (1, Input::Options),
                    // The date's kiss (action 134), and its cancel.
                    (
                        621,
                        Input::Named {
                            person: 811,
                            object: 46,
                            text: "Kiss",
                        },
                    ),
                    (
                        1441,
                        Input::Cancel {
                            person: 811,
                            uid: 134,
                        },
                    ),
                    // The phone's cab, Go Somewhere Else, and the map's
                    // lot 26.
                    (
                        1904,
                        Input::Routine {
                            person: 811,
                            object: 239,
                            routine: 4100,
                        },
                    ),
                ],
                // The map's lot picker, house 26.
                panels: &[(4039, SpecialPanelRequest::DowntownLotPicker, Panel::Lot(26))],
                answers: &[
                    // The cab's "Do you need a ride?", Yes.
                    Reply {
                        update: 2385,
                        caller: 811,
                        status: 2,
                        pressed: true,
                    },
                ],
                asks_trip_at: Some(4040),
                leaves_after: Some(4069),
                checks: &[
                    (1, [247_781, 7_787_115, 4_086_003_230, 457_646_526]),
                    // The map's pick asks for the trip on.
                    (4040, [251_820, 944_647_505, 2_274_266_007, 1_753_417_928]),
                    (4069, [251_849, 3_050_477_612, 2_274_266_007, 1_753_417_928]),
                ],
                // From the zoom out after the kiss's cancel.
                global_from: Some(1501),
            },
            Leg {
                house: 26,
                via: Via::On {
                    host_clock: 8_846_399,
                },
                frames: Some(&DOWNTOWN_26_FRAMES),
                inputs: &[
                    (1, Input::Options),
                    // Buy... Formalwear twice: the first walk ends without
                    // the purchase, the second opens the outfit editor,
                    // whose second outfit the player takes.
                    (
                        336,
                        Input::Named {
                            person: 739,
                            object: 681,
                            text: "Formalwear",
                        },
                    ),
                    (
                        1025,
                        Input::Named {
                            person: 739,
                            object: 681,
                            text: "Formalwear",
                        },
                    ),
                    (1441, Input::Pause),
                    (1531, Input::Unpause),
                    // The phone's cab, Go Home, and the second outfit
                    // editor (the cab's wait), cancelled.
                    (
                        1902,
                        Input::Routine {
                            person: 739,
                            object: 281,
                            routine: 4219,
                        },
                    ),
                ],
                answers: &[
                    // The cab home's question, Yes.
                    Reply {
                        update: 2831,
                        caller: 739,
                        status: 2,
                        pressed: true,
                    },
                ],
                // The first outfit editor takes the second outfit; the
                // second (the cab's wait) is cancelled.
                panels: &[
                    (
                        1206,
                        SpecialPanelRequest::WardrobeShop {
                            person: 739,
                            mode: 1,
                        },
                        Panel::Selection {
                            accepted: true,
                            index: 1,
                        },
                    ),
                    (
                        2251,
                        SpecialPanelRequest::WardrobeShop {
                            person: 739,
                            mode: 1,
                        },
                        Panel::Selection {
                            accepted: false,
                            index: 0,
                        },
                    ),
                ],
                asks_trip_at: Some(3688),
                leaves_after: Some(3710),
                checks: &[
                    (1, [277_368, 8_846_399, 4_027_211_357, 3_086_362_168]),
                    // The cab home asks for the trip.
                    (3688, [280_965, 3_959_484_721, 4_142_860_001, 2_745_887_189]),
                    (3710, [280_987, 3_502_252_398, 4_142_860_001, 2_745_887_189]),
                ],
                // From the first outfit editor's preview.
                global_from: Some(1206),
            },
            // Home, then on into the night: Scenario 4's recording
            // (`goth-night-ui-chrome-20261127`, seg4a to seg4k) follows on
            // from this leg's 52 updates (seg3u), so its update u of a
            // segment is this leg's u plus the segment's offset: seg4a 52,
            // seg4b 13319, seg4c 13634, seg4d 13807, seg4e 13899, seg4f
            // 14081, seg4g 14714, seg4h 15190, seg4i 15837, seg4j 16094,
            // seg4k 17555 (docs/decisions/20261129-ratchet-scenario4-goth-night.md).
            Leg {
                house: 5,
                via: Via::Home,
                frames: Some(&HOME_5_FRAMES),
                inputs: &[
                    // seg4a 2693: 21's animator refresh, which no input explains.
                    (2745, Input::Refresh { person: 21 }),
                    // seg4b: the rotate button (1 to 0), the portrait click
                    // on 18, and key p twice.
                    (13343, Input::Rotate(0)),
                    (13441, Input::Select { person: 18 }),
                    (13501, Input::Pause),
                    (13591, Input::Unpause),
                    // seg4c, paused from 18 to seg4f's 20: the pointer
                    // reaches 21, which lists 18's pie menu on it.
                    (13652, Input::Pause),
                    (
                        13744,
                        Input::List {
                            person: 18,
                            object: 21,
                        },
                    ),
                    (14102, Input::Unpause),
                    // seg4f 142 to 351, paused.
                    (14223, Input::Pause),
                    (14433, Input::Unpause),
                    // seg4g: the portrait click on 16.
                    (14794, Input::Select { person: 16 }),
                    // seg4h: the press on an object opened 16's pie menu after
                    // frame 15417 (seg4h 197, still in the normal main loop
                    // 0x5d6018); pass 15418..=15447 (seg4h 227) is the first
                    // frame in the pie menu's modal loop (0x48d0a3 -> 0x5eba8d).
                    // seg4j's Escape closed it after frame 16154 (seg4j 30,
                    // still in 0x48d0a3 -> 0x5eba8d); pass 16155..=16184
                    // (seg4j 60) returns to 0x5d6018.
                    (15418, Input::Menu(true)),
                    (16155, Input::Menu(false)),
                    // seg4j and seg4k: the panel buttons the capture pressed
                    // (job at seg4j 261, house at seg4j 544, and needs after
                    // frame 18246 / seg4k 661, releasing at seg4k 667 so pass
                    // 18247..=18276 / seg4k 691 handles the Needs press).
                    (16365, Input::Panel(LivePanel::Job)),
                    (16665, Input::Panel(LivePanel::House)),
                    // seg4k 331 to 420 and 782 to 871, paused.
                    (17886, Input::Pause),
                    (17976, Input::Unpause),
                    (18247, Input::Panel(LivePanel::Needs)),
                    (18337, Input::Pause),
                    (18427, Input::Unpause),
                ],
                answers: &[
                    // The trip's tail asks; the answer came with no press.
                    Reply {
                        update: 18,
                        caller: 15,
                        status: 3,
                        pressed: false,
                    },
                    // seg4a's six dialogs, each closed by the game's own
                    // timer with no input.
                    Reply {
                        update: 2534,
                        caller: 21,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 2565,
                        caller: 21,
                        status: 3,
                        pressed: false,
                    },
                    Reply {
                        update: 4788,
                        caller: 21,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 6786,
                        caller: 21,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 10_824,
                        caller: 21,
                        status: 2,
                        pressed: false,
                    },
                    Reply {
                        update: 13_319,
                        caller: 8,
                        status: 2,
                        pressed: false,
                    },
                ],
                panels: &[],
                asks_trip_at: None,
                // seg4k's last update, where the replay hands off to house
                // 69. The recording ran the lot on through seg5a and left
                // it for the neighborhood view in seg5b, which the replay
                // skips (docs/decisions/20261130-ratchet-scenario3-house69-pet.md).
                leaves_after: Some(18_847),
                checks: &[
                    (1, [101_229, 263_395_280, 11_154_055, 1_353_842_904]),
                    (18, [101_246, 2_990_799_566, 11_154_055, 1_353_842_904]),
                    // seg4a 2692, the last update before the original's
                    // frames draw from the global stream.
                    (2744, [103_972, 4_087_676_714, 11_154_055, 3_307_541_592]),
                    // The segments' last updates, seg4a to seg4j.
                    (
                        13_319,
                        [114_547, 2_335_157_527, 1_850_247_632, 2_749_212_584],
                    ),
                    (
                        13_634,
                        [114_772, 3_245_699_017, 1_850_247_632, 2_749_212_584],
                    ),
                    (
                        13_807,
                        [114_789, 3_259_550_972, 1_850_247_632, 2_749_212_584],
                    ),
                    (
                        14_714,
                        [115_192, 1_292_930_479, 1_850_247_632, 2_749_212_584],
                    ),
                    (15_190, [115_668, 78_725_207, 1_850_247_632, 2_749_212_584]),
                    (
                        15_837,
                        [116_315, 3_644_139_759, 1_850_247_632, 2_749_212_584],
                    ),
                    (
                        16_094,
                        [116_572, 2_915_303_965, 1_850_247_632, 2_749_212_584],
                    ),
                    (
                        17_555,
                        [118_033, 3_606_319_073, 2_000_216_954, 3_338_744_855],
                    ),
                    (18_847, [119_145, 243_540_264, 3_705_930_772, 3_338_744_855]),
                ],
                // From seg4a 2693 the original's frames draw from the global
                // stream; nothing on the lot does (Scenario 4's residual 2).
                global_from: Some(2745),
            },
            // House 69 with its dog, opened from the neighborhood view:
            // Scenario 3's recording (`house69-pet-20261127`, seg5d to
            // seg6h). Its update u of a segment is this leg's u plus the
            // segment's offset, the updates of the segments before it
            // (docs/decisions/20261130-ratchet-scenario3-house69-pet.md).
            // The inputs mirror the sims-vm replay's
            // (tests/integration/scenario3.rs): the pauses (key p), the
            // animator refreshes no input explains, the portrait clicks,
            // the pie listings and the picks from them.
            Leg {
                house: 69,
                via: Via::Load {
                    crt: 220_836_183,
                    tree_bits: &HOUSE_69_TREE_BITS,
                },
                frames: Some(&HOUSE_69_FRAMES),
                inputs: &[
                    (85, Input::Pause),                    // seg5d 85
                    (175, Input::Unpause),                 // seg5d 175
                    (677, Input::Pause),                   // seg5e 467
                    (767, Input::Unpause),                 // seg5f 1
                    (828, Input::Select { person: 9 }),    // seg5f 62
                    (888, Input::Pause),                   // seg5f 122
                    (978, Input::Unpause),                 // seg5f 212
                    (1159, Input::Pause),                  // seg5f 393
                    (1249, Input::Unpause),                // seg5f 483
                    (1550, Input::Select { person: 274 }), // seg5h 64
                    (
                        1580,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5h 94
                    (
                        1580,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5h 94
                    (
                        1857,
                        Input::Pick {
                            person: 274,
                            routine: 8276,
                        },
                    ), // seg5h 371
                    (2157, Input::Pause),                  // seg5i 99
                    (2247, Input::Unpause),                // seg5i 189
                    (2428, Input::Pause),                  // seg5i 370
                    (2518, Input::Unpause),                // seg5i 460
                    (2669, Input::Pause),                  // seg5j 11
                    (2759, Input::Unpause),                // seg5j 101
                    (2850, Input::Pause),                  // seg5j 192
                    (2940, Input::Unpause),                // seg5j 282
                    (
                        3271,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5k 103
                    (
                        3271,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5k 103
                    (4291, Input::Pause),                  // seg5m 13
                    (4381, Input::Unpause),                // seg5n 13
                    (
                        4802,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5n 434
                    (
                        4832,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5n 464
                    (
                        4974,
                        Input::Highlight {
                            person: 274,
                            routine: 8290,
                        },
                    ), // seg5o 19
                    (
                        5009,
                        Input::Pick {
                            person: 274,
                            routine: 8290,
                        },
                    ), // seg5o 54
                    (5339, Input::Pause),                  // seg5o 384
                    (5429, Input::Unpause),                // seg5o 474
                    (5580, Input::Pause),                  // seg5o 625
                    (5640, Input::Unpause),                // seg5o 685
                    (
                        6001,
                        Input::List {
                            person: 274,
                            object: 384,
                        },
                    ), // seg5p 196
                    (
                        6031,
                        Input::List {
                            person: 274,
                            object: 161,
                        },
                    ), // seg5p 226
                    (
                        6211,
                        Input::List {
                            person: 274,
                            object: 384,
                        },
                    ), // seg5p 406
                    (
                        6241,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5p 436
                    (
                        6271,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5p 466
                    (
                        6437,
                        Input::List {
                            person: 274,
                            object: 384,
                        },
                    ), // seg5s 4
                    (
                        6467,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5s 34
                    (
                        6497,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5s 64
                    (
                        6575,
                        Input::Highlight {
                            person: 274,
                            routine: 8290,
                        },
                    ), // seg5s 142
                    (
                        6627,
                        Input::Pick {
                            person: 274,
                            routine: 8290,
                        },
                    ), // seg5s 194
                    (
                        6657,
                        Input::List {
                            person: 274,
                            object: 384,
                        },
                    ), // seg5s 224
                    (6777, Input::Pause),                  // seg5s 344
                    (6867, Input::Unpause),                // seg5s 434
                    (6867, Input::Refresh { person: 161 }), // seg5s 434
                    (7048, Input::Pause),                  // seg5s 615
                    (7048, Input::Refresh { person: 160 }), // seg5s 615
                    (7138, Input::Unpause),                // seg5s 705
                    (
                        7529,
                        Input::Cancel {
                            person: 274,
                            uid: 2377,
                        },
                    ), // seg5u 46
                    (
                        7589,
                        Input::Cancel {
                            person: 274,
                            uid: 2397,
                        },
                    ), // seg5u 106
                    (7679, Input::Select { person: 9 }),   // seg5u 196
                    (
                        7871,
                        Input::List {
                            person: 9,
                            object: 384,
                        },
                    ), // seg5u 388
                    (
                        7901,
                        Input::List {
                            person: 9,
                            object: 160,
                        },
                    ), // seg5u 418
                    (
                        8081,
                        Input::List {
                            person: 9,
                            object: 384,
                        },
                    ), // seg5u 598
                    (
                        8141,
                        Input::List {
                            person: 9,
                            object: 384,
                        },
                    ), // seg5u 658
                    (
                        8381,
                        Input::List {
                            person: 9,
                            object: 384,
                        },
                    ), // seg5u 898
                    (8651, Input::Select { person: 274 }), // seg5v 68
                    (8681, Input::Pause),                  // seg5v 98
                    (
                        8741,
                        Input::List {
                            person: 274,
                            object: 301,
                        },
                    ), // seg5v 158
                    (
                        8771,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5v 188
                    (9041, Input::Unpause),                // seg5w 28
                    (9041, Input::Refresh { person: 160 }), // seg5w 28
                    (
                        9132,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5x 21
                    (
                        9162,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5x 51
                    (
                        9243,
                        Input::Highlight {
                            person: 274,
                            routine: 8290,
                        },
                    ), // seg5x 132
                    (
                        9281,
                        Input::Pick {
                            person: 274,
                            routine: 8290,
                        },
                    ), // seg5x 170
                    (9461, Input::Pause),                  // seg5x 350
                    (9521, Input::Unpause),                // seg5x 410
                    (9732, Input::Pause),                  // seg5x 621
                    (9822, Input::Unpause),                // seg5x 711
                    (
                        10_003,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg5y 102
                    (10_093, Input::Pause),                // seg5y 192
                    (10_183, Input::Unpause),              // seg5y 282
                    (10_364, Input::Pause),                // seg5y 463
                    (10_454, Input::Unpause),              // seg5y 553
                    (10_635, Input::Pause),                // seg5z 4
                    (10_875, Input::Unpause),              // seg6a 14
                    (11_026, Input::Pause),                // seg6a 165
                    (11_116, Input::Unpause),              // seg6a 255
                    (11_297, Input::Pause),                // seg6a 436
                    (11_387, Input::Unpause),              // seg6a 526
                    (11_568, Input::Pause),                // seg6a 707
                    (11_658, Input::Unpause),              // seg6a 797
                    (
                        11_959,
                        Input::List {
                            person: 274,
                            object: 384,
                        },
                    ), // seg6c 28
                    (
                        12_019,
                        Input::List {
                            person: 274,
                            object: 58,
                        },
                    ), // seg6c 88
                    (
                        12_109,
                        Input::List {
                            person: 274,
                            object: 384,
                        },
                    ), // seg6c 178
                    (
                        12_169,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg6c 238
                    (
                        12_199,
                        Input::List {
                            person: 274,
                            object: 9,
                        },
                    ), // seg6c 268
                    (12_818, Input::Pause),                // seg6e 437
                    (12_908, Input::Unpause),              // seg6e 527
                    (
                        13_059,
                        Input::List {
                            person: 274,
                            object: 60,
                        },
                    ), // seg6f 28
                    (
                        13_089,
                        Input::List {
                            person: 274,
                            object: 60,
                        },
                    ), // seg6f 58
                    (
                        13_165,
                        Input::Highlight {
                            person: 274,
                            routine: 4098,
                        },
                    ), // seg6f 134
                    (
                        13_190,
                        Input::Pick {
                            person: 274,
                            routine: 4098,
                        },
                    ), // seg6f 159
                    (13_400, Input::Pause),                // seg6f 369
                    (13_490, Input::Unpause),              // seg6f 459
                    (13_731, Input::Pause),                // seg6f 700
                    (13_791, Input::Unpause),              // seg6f 760
                    (14_032, Input::Pause),                // seg6f 1001
                    (14_122, Input::Unpause),              // seg6f 1091
                    (14_363, Input::Pause),                // seg6f 1332
                    (14_453, Input::Unpause),              // seg6f 1422
                    (14_694, Input::Pause),                // seg6g 3
                    (14_754, Input::Unpause),              // seg6h 23
                    (14_905, Input::Pause),                // seg6h 174
                    (14_995, Input::Unpause),              // seg6h 264
                    // The recording's unpause after this pause (seg6h 595,
                    // update 15326) comes after the last scene: the replay
                    // does not reach it, so it is left out.
                    (15_236, Input::Pause), // seg6h 505
                ],
                answers: &[
                    // The load's dialog, answered with its second button
                    // with no press (as the sims-vm replay answers it).
                    Reply {
                        update: 3,
                        caller: 3,
                        status: 3,
                        pressed: false,
                    },
                ],
                panels: &[],
                asks_trip_at: None,
                leaves_after: None,
                checks: &[
                    (1, [227_245, 1_881_445_567, 60_335_670, 597_042_455]), // seg5d 1
                    (210, [227_364, 277_307_898, 60_335_670, 2_306_945_863]), // seg5d 210
                    (766, [227_830, 2_810_154_990, 60_335_670, 2_306_945_863]), // seg5e 556
                    (1296, [228_180, 8_253_778, 60_335_670, 2_306_945_863]), // seg5f 530
                    (1486, [228_370, 1_077_932_318, 60_335_670, 2_306_945_863]), // seg5g 190
                    (2058, [228_942, 3_759_988_587, 3_173_464_139, 2_306_945_863]), // seg5h 572
                    (2658, [229_362, 2_882_357_512, 3_173_464_139, 1_106_908_973]), // seg5i 600
                    (3168, [229_692, 520_448_035, 3_173_464_139, 1_106_908_973]), // seg5j 510
                    (3478, [230_002, 233_434_888, 3_350_043_423, 1_106_908_973]), // seg5k 310
                    (4278, [230_802, 3_352_003_082, 3_350_043_423, 1_106_908_973]), // seg5l 800
                    (4368, [230_814, 441_483_706, 3_350_043_423, 1_106_908_973]), // seg5m 90
                    (4955, [231_389, 2_189_090_674, 1_311_393_203, 3_437_684_888]), // seg5n 587
                    (5805, [232_089, 3_803_180_958, 308_697_833, 3_437_684_888]), // seg5o 850
                    (6275, [232_559, 2_418_033_696, 1_153_096_541, 3_437_684_888]), // seg5p 470
                    (6430, [232_714, 3_309_796_533, 1_153_096_541, 3_437_684_888]), // seg5q 155
                    (6433, [232_717, 3_552_386_747, 1_153_096_541, 3_437_684_888]), // seg5r 3
                    (7233, [233_337, 2_088_098_102, 734_307_575, 851_232_394]), // seg5s 800
                    (7483, [233_587, 1_709_077_529, 734_307_575, 851_232_394]), // seg5t 250
                    (8583, [234_687, 962_417_685, 734_307_575, 851_232_394]), // seg5u 1100
                    (9013, [234_784, 1_674_565_722, 2_176_287_177, 851_232_394]), // seg5v 430
                    (9111, [234_855, 354_849_369, 2_176_287_177, 851_232_394]), // seg5w 98
                    (9901, [235_495, 496_590_655, 3_488_025_987, 851_232_394]), // seg5x 790
                    (10_631, [236_045, 3_388_023_627, 352_765_429, 851_232_394]), // seg5y 730
                    (10_861, [236_048, 154_671_060, 352_765_429, 851_232_394]), // seg5z 230
                    (11_721, [236_625, 1_494_440_162, 352_765_429, 851_232_394]), // seg6a 860
                    (11_931, [236_835, 2_903_685_255, 352_765_429, 1_592_813_178]), // seg6b 210
                    (
                        12_211,
                        [237_115, 1_740_252_443, 2_363_857_065, 1_592_813_178],
                    ), // seg6c 280
                    (12_381, [237_285, 419_212_084, 2_363_857_065, 1_592_813_178]), // seg6d 170
                    (
                        13_031,
                        [237_845, 1_897_747_578, 2_363_857_065, 1_592_813_178],
                    ), // seg6e 650
                    (
                        14_691,
                        [239_175, 1_666_658_381, 2_363_857_065, 1_592_813_178],
                    ), // seg6f 1660
                    (14_731, [239_177, 12_245_584, 2_363_857_065, 1_592_813_178]), // seg6g 40
                ],
                global_from: None,
            },
        ],
    },
];

/// Checks [`untar`] on archives made here: a good one unpacks, and a
/// member outside the folder, one running past the end, and an end that
/// is not two zero blocks and zero padding are refused.
fn untar_self_check() -> Result<(), String> {
    fn member(name: &str, kind: u8, data: &[u8]) -> Vec<u8> {
        let mut block = [0u8; 512];
        block[..name.len()].copy_from_slice(name.as_bytes());
        let size = format!("{:011o}", data.len());
        block[124..135].copy_from_slice(size.as_bytes());
        block[156] = kind;
        let mut out = block.to_vec();
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(512) * 512, 0);
        out
    }
    let end = vec![0u8; 1024];
    let good = [
        member("d", b'5', b""),
        member("d/f", b'0', b"hello"),
        end.clone(),
    ]
    .concat();
    let dir = TempDir::new()?;
    untar(&good, &dir.0)?;
    let read = std::fs::read(dir.0.join("d/f")).map_err(|e| format!("untar self-check: {e}"))?;
    if read != b"hello" {
        return Err(format!("untar self-check: d/f holds {read:?}"));
    }
    let mut short = member("f", b'0', &[1; 600]);
    short.truncate(700);
    let mut trailing = [member("f", b'0', b"x"), end.clone()].concat();
    trailing.push(1);
    for (case, bytes, want) in [
        (
            "a parent",
            [member("../f", b'0', b"x"), end.clone()].concat(),
            "plain relative",
        ),
        (
            "an absolute path",
            [member("/f", b'0', b"x"), end.clone()].concat(),
            "plain relative",
        ),
        (
            "a link",
            [member("l", b'2', b""), end.clone()].concat(),
            "not handled",
        ),
        ("a short member", short, "past the end"),
        (
            "one zero block",
            [member("f", b'0', b"x"), vec![0; 512]].concat(),
            "zero blocks",
        ),
        ("data after the end", trailing, "zero blocks"),
        ("no end", member("f", b'0', b"x"), "no end"),
    ] {
        let dir = TempDir::new()?;
        match untar(&bytes, &dir.0) {
            Err(e) if e.contains(want) => {}
            other => {
                return Err(format!(
                    "untar self-check: {case} gives {other:?}, want {want:?}"
                ));
            }
        }
    }
    Ok(())
}

/// Unpacks a plain ustar archive (directories and regular files) under
/// `into`, refusing a member that would land outside it.
fn untar(bytes: &[u8], into: &Path) -> Result<(), String> {
    let field = |block: &[u8], at: usize, len: usize| -> Result<String, String> {
        let raw = &block[at..at + len];
        let end = raw.iter().position(|&b| b == 0).unwrap_or(len);
        String::from_utf8(raw[..end].to_vec()).map_err(|e| format!("archive: {e}"))
    };
    let mut at = 0;
    while at + 512 <= bytes.len() {
        let block = &bytes[at..at + 512];
        if block.iter().all(|&b| b == 0) {
            // The end: two zero blocks, and nothing but zeros after them.
            let rest = &bytes[at..];
            if rest.len() < 1024 || rest.iter().any(|&b| b != 0) {
                return Err("the archive's end is not two zero blocks and zero padding".into());
            }
            return Ok(());
        }
        let name = field(block, 0, 100)?;
        let prefix = field(block, 345, 155)?;
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let relative = Path::new(&path);
        if relative.is_absolute()
            || relative
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(format!(
                "archive member {path:?} is not a plain relative path"
            ));
        }
        let size = usize::from_str_radix(field(block, 124, 12)?.trim(), 8)
            .map_err(|e| format!("archive member {path:?}: size: {e}"))?;
        let body = at + 512;
        let past = || format!("archive member {path:?} runs past the end");
        let end = body.checked_add(size).ok_or_else(past)?;
        let padded = size
            .div_ceil(512)
            .checked_mul(512)
            .and_then(|padded| body.checked_add(padded))
            .filter(|&padded| padded <= bytes.len())
            .ok_or_else(past)?;
        let data = bytes.get(body..end).ok_or_else(past)?;
        let target = into.join(relative);
        let made = |r: std::io::Result<()>| r.map_err(|e| format!("{target:?}: {e}"));
        match block[156] {
            b'5' => made(std::fs::create_dir_all(&target))?,
            b'0' | 0 => {
                if let Some(parent) = target.parent() {
                    made(std::fs::create_dir_all(parent))?;
                }
                made(std::fs::write(&target, data))?;
            }
            other => {
                return Err(format!(
                    "archive member {path:?} of type {other} is not handled"
                ));
            }
        }
        at = padded;
    }
    Err("the archive has no end".into())
}

/// A recording, replayed in a neighborhood store of its own, in a folder
/// removed when this is dropped.
struct Replay {
    index: usize,
    /// The leg `game` runs (its index in the recording's legs).
    leg: usize,
    /// How many of the leg's answers have been given.
    answered: usize,
    /// How many of the leg's special panels have been answered.
    panelled: usize,
    /// Whether the leg's trip request has been seen (and its update
    /// checked).
    asked_trip: bool,
    /// The leg's last pie listing, and the action the last highlight of
    /// one of its entries left, which a `Pick` chooses from.
    pie: Pie,
    /// The system's millisecond count the interface's frames are run at
    /// ([`Game::interface_draw`]), the update after which the leg's last one
    /// ran, and whether the current pass's `0x604ae6` → `0x4ce390` update
    /// ([`Game::interface_update`]) has already run before its lot updates.
    interface_ms: u64,
    framed: Option<u32>,
    pass_updated: bool,
    /// Whether the recording's pie menu is open ([`Input::Menu`]).
    menu: bool,
    // Declared before the store and the folder, so the game drops first.
    game: Game,
    install: PathBuf,
    /// The trip under way: from the departure to the trip home. A house
    /// opened from the neighborhood view is reached by none.
    session: Option<sims_vm::travel::TravelSession>,
    store: NeighborhoodStore,
    dir: TempDir,
}

impl Replay {
    fn open(install: &Path, references: &Path, index: usize) -> Result<Replay, String> {
        let recording = &RECORDINGS[index];
        let destination = recording.legs[0].house;
        let file = references.join(recording.archive);
        let bytes = std::fs::read(&file).map_err(|e| format!("{file:?}: {e}"))?;
        let got = sha256(&bytes);
        if got != recording.archive_sha256 {
            return Err(format!(
                "{file:?} has SHA-256 {got}, not {}: the recording is frozen",
                recording.archive_sha256
            ));
        }
        let dir = TempDir::new()?;
        untar(&bytes, &dir.0)?;
        let store = NeighborhoodStore::open(&dir.0.join("store.redb"))
            .map_err(|e| format!("the replay's store does not open: {e}"))?;
        store
            .import_directory(NEIGHBORHOOD, &dir.0.join("UserData"), 0xff)
            .map_err(|e| format!("the recording's neighborhood does not import: {e}"))?;
        let mut home = sims_vm::lifecycle::enter_lot(
            install,
            &store,
            NEIGHBORHOOD,
            recording.home,
            &[3],
            Frames::default(),
        )
        .map_err(|e| format!("house {} does not open: {e}", recording.home))?;
        let guid = home
            .world()
            .objects
            .get(&recording.traveler)
            .filter(|o| o.person.is_some())
            .ok_or(format!(
                "house {} has no person {}",
                recording.home, recording.traveler
            ))?
            .guid;
        hold_lists(&mut home, recording)?;
        home.set_crt_rng(sims_core::CrtRng::from_state(recording.crt_at_departure));
        home.set_host_clock(Some(recording.host_clock));
        if let Some(serial) = recording.action_serial {
            home.set_action_serial(serial);
        }
        let request = sims_sim::TripRequest {
            house: i16::try_from(destination).map_err(|e| format!("house {destination}: {e}"))?,
            leader_guid: guid,
            family: 0,
            caller: recording.traveler,
            saved: vec![recording.saved],
        };
        if recording.from_tree {
            home.set_trip_request_from_tree(request);
        } else {
            home.set_trip_request(Some(request));
        }
        // No scripted answers on the destination: each leg queues its own
        // at its load.
        let departure = sims_vm::travel::TripDeparture {
            frames: recording.legs[0].frames(),
            ..Default::default()
        };
        let departed = sims_vm::travel::depart_from_request_with(
            install,
            &store,
            NEIGHBORHOOD,
            &mut home,
            &departure,
        )
        .map_err(|e| format!("the trip to house {destination} fails: {e}"))?;
        let family = departed.session.home_family;
        let destination_lot = departed.destination_lot;
        let game = wrap(
            install,
            &store,
            &dir.0.join(NEIGHBORHOOD),
            destination_lot,
            &recording.legs[0],
            |n| n.families.get(&family).map(|f| f.members.clone()),
        )?;
        Ok(Replay {
            index,
            leg: 0,
            answered: 0,
            panelled: 0,
            asked_trip: false,
            pie: Pie::default(),
            interface_ms: 0,
            framed: None,
            pass_updated: false,
            menu: false,
            game,
            install: install.to_path_buf(),
            session: Some(departed.session),
            store,
            dir,
        })
    }

    /// Runs the recording on to `update` of the leg `leg`, with the
    /// recorded input, travelling on or going home first if `leg` is
    /// later.
    fn run_to(&mut self, leg: usize, update: u32) -> Result<(), String> {
        while self.leg < leg {
            let legs = RECORDINGS[self.index].legs;
            let house = legs[self.leg].house;
            let leaves = legs[self.leg]
                .leaves_after
                .ok_or(format!("house {house} is the recording's last leg"))?;
            self.run_leg_to(leaves)?;
            let at = self.game.lot().ticks();
            if at != leaves {
                return Err(format!(
                    "house {house} is at update {at}, past the update {leaves} it leaves after"
                ));
            }
            let next = &legs[self.leg + 1];
            // A trip needs its request; the neighborhood view needs none.
            let loaded = matches!(next.via, Via::Load { .. });
            if self.asked_trip == loaded {
                return Err(if loaded {
                    format!(
                        "house {house} asked for a trip, and the recording opens house {} from the neighborhood",
                        next.house
                    )
                } else {
                    format!("house {house} asked for no trip by update {leaves}")
                });
            }
            let lot = self.game.lot_mut();
            let (arrived, family) = match next.via {
                Via::Load { crt, tree_bits } => (
                    if self.session.is_some() {
                        return Err(format!(
                            "house {house}: the recording opens house {} from the neighborhood \
                             view during a trip",
                            next.house
                        ));
                    } else {
                        load_in_game(
                            &self.install,
                            &self.store,
                            &self.dir.0,
                            lot,
                            next.house,
                            next.frames(),
                            crt,
                            tree_bits,
                        )?
                    },
                    None,
                ),
                Via::Home => {
                    let session = self.session.take().ok_or(format!(
                        "house {house}: the trip home to house {} with no trip under way",
                        next.house
                    ))?;
                    let returned = sims_vm::travel::return_from_request(
                        &self.install,
                        &self.store,
                        &session,
                        lot,
                        &[],
                        next.frames(),
                    )
                    .map_err(|e| format!("the trip home from house {house} fails: {e}"))?;
                    if returned.report.home_house != next.house {
                        return Err(format!(
                            "the trip from house {house} went home to house {}, not {}",
                            returned.report.home_house, next.house
                        ));
                    }
                    (returned.home_lot, None)
                }
                Via::On { host_clock } => {
                    lot.set_host_clock(Some(host_clock));
                    let session = self.session.as_ref().ok_or(format!(
                        "house {house}: the trip on to house {} with no trip under way",
                        next.house
                    ))?;
                    let on = sims_vm::travel::travel_on_from_request(
                        &self.install,
                        &self.store,
                        session,
                        lot,
                        &sims_vm::travel::TripDeparture {
                            frames: next.frames(),
                            ..Default::default()
                        },
                    )
                    .map_err(|e| format!("the trip on from house {house} fails: {e}"))?;
                    let family = on.session.home_family;
                    self.session = Some(on.session);
                    (on.destination_lot, Some(family))
                }
                Via::Depart => {
                    return Err(format!("house {}: only the first leg departs", next.house));
                }
            };
            let reached = arrived.load_report().house;
            if reached != next.house {
                return Err(format!(
                    "the trip from house {house} reached house {reached}, not {}",
                    next.house
                ));
            }
            self.game = wrap(
                &self.install,
                &self.store,
                &self.dir.0.join(NEIGHBORHOOD),
                arrived,
                next,
                |n| match family {
                    Some(family) => n.families.get(&family).map(|f| f.members.clone()),
                    None => n.family_in(next.house).map(|(_, f)| f.members.clone()),
                },
            )?;
            self.leg += 1;
            self.answered = 0;
            self.panelled = 0;
            self.asked_trip = false;
            self.pie = Pie::default();
            self.interface_ms = 0;
            self.framed = None;
            self.pass_updated = false;
            self.menu = false;
        }
        if self.leg > leg {
            return Err("the replay is past that leg".into());
        }
        self.run_leg_to(update)
    }

    /// Runs the current leg on to `update`, with the recorded input.
    fn run_leg_to(&mut self, update: u32) -> Result<(), String> {
        let leg = &RECORDINGS[self.index].legs[self.leg];
        let (inputs, answers, panels) = (leg.inputs, leg.answers, leg.panels);
        let checks = leg.checks;
        let frames = leg.frames();
        // A leg whose frames the capture did not record (the default
        // schedule) runs no interface passes: its frames' timing in the
        // original, and so its needs samples, are unknown.
        let framed_leg = leg.frames.is_some();
        let game = &mut self.game;
        let pie = &mut self.pie;
        let (interface_ms, framed, pass_updated) = (
            &mut self.interface_ms,
            &mut self.framed,
            &mut self.pass_updated,
        );
        let menu = &mut self.menu;
        // Second half of each main-loop pass (`0x5d5e51` clock tick +
        // `0x5d5eb5` bar draw), run after the pass's lot updates finish at
        // `at`. Repeated frames at the same `at` (zero-update passes) run
        // their own `interface_update` before drawing.
        let mut draw_pass = |game: &mut Game, menu_open: bool| -> bool {
            let at = game.lot().ticks();
            if !framed_leg || *framed == Some(at) {
                return false;
            }
            let count = frames_after(&frames, at);
            if count == 0 {
                return false;
            }
            let period = sims_sim::speed::period_ms(game.lot().world().speed());
            for drawn in 0..count {
                if drawn > 0 {
                    game.interface_update(menu_open);
                }
                // The first frame after the tick ran the updates since the
                // last (from 0 on the leg's first frame); any more ran none.
                let ran = if drawn == 0 {
                    Some(at.saturating_sub(framed.unwrap_or(0)))
                } else {
                    Some(0)
                };
                *interface_ms += u64::from(pass_ms(ran, period));
                game.interface_draw(*interface_ms);
                *framed = Some(at);
            }
            true
        };
        while game.lot().ticks() < update {
            let next = game.lot().ticks() + 1;
            let mut options = false;
            for &(_, input) in inputs.iter().filter(|(at, _)| *at == next) {
                match input {
                    Input::Options => {
                        game.set_mode(Mode::Options);
                        if game.mode() != Mode::Options {
                            return Err(format!("update {next}: the options panel was refused"));
                        }
                        options = true;
                    }
                    Input::Pause | Input::Unpause => {
                        if game.paused() == matches!(input, Input::Pause) {
                            return Err(format!("update {next}: {input:?}, already so"));
                        }
                        game.toggle_pause();
                    }
                    Input::Choose { person, object }
                    | Input::Named { person, object, .. }
                    | Input::Routine { person, object, .. } => {
                        // This pick lists and closes a menu of its own.
                        *pie = Pie::default();
                        let lot = game.lot_mut();
                        let menu = lot
                            .pie_menu(person, object)
                            .map_err(|e| format!("update {next}: the pie menu: {e:?}"))?;
                        let action = menu
                            .entries
                            .iter()
                            .find(|entry| match input {
                                Input::Named { text, .. } => {
                                    entry.name.as_deref().is_some_and(|n| n.contains(text))
                                }
                                Input::Routine { routine, .. } => entry.action.action == routine,
                                _ => true,
                            })
                            .ok_or(format!(
                                "update {next}: object {object}'s pie has no {input:?}"
                            ))?
                            .action
                            .clone();
                        lot.pick(person, action)
                            .map_err(|e| format!("update {next}: the pick: {e:?}"))?
                            .ok_or(format!("update {next}: the pick was refused"))?;
                    }
                    Input::Cancel { person, uid } => {
                        let cancel = game
                            .lot_mut()
                            .cancel(person, uid)
                            .map_err(|e| format!("update {next}: the cancel: {e:?}"))?;
                        if !cancel.counts {
                            return Err(format!("update {next}: {input:?} cancelled nothing"));
                        }
                    }
                    Input::Select { person } => {
                        game.select(person);
                        if game.lot().world().selected() != Some(person) {
                            return Err(format!("update {next}: {input:?} selected nobody"));
                        }
                    }
                    Input::Rotate(rotation) => game.lot_mut().set_view_rotation(rotation),
                    Input::List { person, object } => {
                        pie.menu = Some((
                            person,
                            game.lot_mut()
                                .pie_menu(person, object)
                                .map_err(|e| format!("update {next}: {input:?}: {e:?}"))?,
                        ));
                        pie.highlighted = None;
                    }
                    Input::Highlight { person, routine } => {
                        let action = pie
                            .action(person, routine)
                            .map_err(|e| format!("update {next}: {input:?}: {e}"))?;
                        pie.highlighted = Some(
                            game.lot_mut()
                                .highlight(person, action)
                                .map_err(|e| format!("update {next}: {input:?}: {e:?}"))?
                                .action,
                        );
                    }
                    Input::Pick { person, routine } => {
                        let action = pie
                            .action(person, routine)
                            .map_err(|e| format!("update {next}: {input:?}: {e}"))?;
                        let lot = game.lot_mut();
                        let action = lot
                            .highlight(person, action)
                            .map_err(|e| format!("update {next}: {input:?}: {e:?}"))?
                            .action;
                        // The menu closes with the pick.
                        *pie = Pie::default();
                        lot.pick(person, action)
                            .map_err(|e| format!("update {next}: the pick: {e:?}"))?
                            .ok_or(format!("update {next}: the pick was refused"))?;
                    }
                    Input::Refresh { person } => {
                        game.lot_mut()
                            .refresh_animator(person)
                            .map_err(|e| format!("update {next}: {input:?}: {e:?}"))?;
                    }
                    Input::Panel(panel) => {
                        set_panel(game, Some(panel))
                            .map_err(|e| format!("update {next}: {input:?}: {e}"))?;
                    }
                    Input::Menu(open) => *menu = open,
                }
            }
            // In `cSimsFramework::OnIdle` (`0x604a64..0x604af0`), Win32
            // messages (`0x604ac3`) run first, then `0x604ae6` -> `0x4ce390`
            // (`interface_update`, reading the previous pass's clock and
            // motives), then `0x5d5e51` clock tick, `0x46d9d6` lot updates,
            // and `0x5d5eb5` draw (`draw_pass`).
            if framed_leg && !*pass_updated {
                game.interface_update(*menu);
                *pass_updated = true;
            }
            // On to the update before the next input, to the next check, or
            // to `update`.
            let before_input = inputs
                .iter()
                .map(|(at, _)| *at)
                .filter(|at| *at > next)
                .map(|at| at - 1);
            let checked = checks.iter().map(|(at, _)| *at).filter(|at| *at >= next);
            let drawn = (next..update).find(|&at| frames.after(at));
            let last = before_input
                .chain(checked)
                .chain(drawn)
                .min()
                .map_or(update, |at| at.min(update));
            // The lot runs to `target`; answering a dialog runs its update
            // again, so the count is the lot's, not ours.
            let target = if options { next } else { last };
            while game.lot().ticks() < target {
                if game.trip_request().is_some() {
                    // The game stops at a trip request; the original runs
                    // the lot on until its shell leaves. No dialog or
                    // special panel is recorded there, so a step that
                    // shows one fails.
                    let at = game.lot().ticks() + 1;
                    game.lot_mut()
                        .step()
                        .map_err(|e| format!("update {at}, after the trip request: {e:?}"))?;
                    continue;
                }
                game.run(target - game.lot().ticks());
                if let Some(stop) = game.stopped() {
                    return Err(format!("update {next}: {stop}"));
                }
                note_trip(game, leg, &mut self.asked_trip)?;
                if game.lot().ticks() == target || game.trip_request().is_some() {
                    continue;
                }
                let shown = game.lot().ticks() + 1;
                if let Some(asking) = game.asking_special_panel() {
                    // A special panel: the recording's answer for it.
                    let request = &asking.shown.request;
                    let kind = request.kind();
                    let reply = match panels.get(self.panelled) {
                        Some(&(at, ref want, panel))
                            if at == shown
                                && want == request
                                && request.accepts(&panel.response()) =>
                        {
                            panel
                        }
                        _ => {
                            return Err(format!(
                                "house {}: update {shown}: the lot shows the special panel \
                                 {request:?} (kind {kind}), and the recording has no answer \
                                 for it",
                                leg.house
                            ));
                        }
                    };
                    // As the panel answers: the update runs again.
                    if !game.answer_special_panel(reply.response()) {
                        return Err(format!(
                            "update {shown}: the special panel of kind {kind} refuses {reply:?}"
                        ));
                    }
                    if let Some(stop) = game.stopped() {
                        return Err(format!("update {shown}: {stop}"));
                    }
                    self.panelled += 1;
                    note_trip(game, leg, &mut self.asked_trip)?;
                    continue;
                }
                // A dialog: the recording's answer for it.
                let asking = game
                    .asking()
                    .ok_or(format!("the replay stopped short in update {shown}"))?;
                let (object, offered) = (asking.shown.object, asking.shown.answers);
                let reply = match answers.get(self.answered) {
                    Some(reply) if reply.update == shown && reply.caller == object => reply,
                    _ => {
                        return Err(format!(
                            "house {}: update {shown}: object {object} shows a dialog with \
                             answers {offered:?}, and the recording has no answer for it",
                            leg.house
                        ));
                    }
                };
                let button = offered
                    .iter()
                    .position(|&a| a == reply.status)
                    .ok_or(format!(
                        "update {shown}: object {object} offers {offered:?}, not the \
                         recording's {}",
                        reply.status
                    ))?;
                if reply.pressed {
                    // As the window answers: the button's bitmap to global
                    // 12, and the update runs again.
                    game.answer(object, button as u8);
                } else {
                    // Global 12 left alone; the next run gives the update
                    // its answer (and the frame reads the dialogs afresh).
                    game.lot_mut()
                        .answer(reply.status)
                        .map_err(|e| format!("update {shown}: object {object}: {e:?}"))?;
                }
                // `Game::answer` runs the update again itself.
                if let Some(stop) = game.stopped() {
                    return Err(format!("update {shown}: {stop}"));
                }
                self.answered += 1;
                note_trip(game, leg, &mut self.asked_trip)?;
            }
            if game.lot().ticks() != target {
                return Err(format!(
                    "the replay ran to update {}, past {target}",
                    game.lot().ticks()
                ));
            }
            if let Some(reply) = answers
                .get(self.answered)
                .filter(|reply| reply.update <= game.lot().ticks())
            {
                return Err(format!(
                    "house {}: the recording answers object {}'s dialog at update {} that ours \
                     did not show",
                    leg.house, reply.caller, reply.update
                ));
            }
            if let Some((at, _, panel)) = panels
                .get(self.panelled)
                .filter(|(at, _, _)| *at <= game.lot().ticks())
            {
                return Err(format!(
                    "house {}: the recording answers a special panel with {panel:?} at update \
                     {at} that ours did not show",
                    leg.house
                ));
            }
            if options {
                game.set_mode(Mode::Live);
                if game.mode() != Mode::Live {
                    return Err(format!("update {next}: returning to live mode was refused"));
                }
            }
            check(game, leg)?;
            if draw_pass(game, *menu) {
                *pass_updated = false;
            }
        }
        Ok(())
    }
}

/// How many frames the original drew after update `at`: one for each
/// time the capture's frame watch lists it.
fn frames_after(frames: &Frames, at: u32) -> usize {
    let listed = frames.after.iter().filter(|&&after| after == at).count();
    let repeating = frames
        .every
        .iter()
        .any(|&(from, step)| at >= from && (at - from).is_multiple_of(step));
    listed + usize::from(repeating && listed == 0)
}

/// The most lot updates one pass of the original's main loop runs: the
/// cap of the lot's update pacer (`0x46ce67`, `push 0x1e`, at
/// `0x473325`). The pacer adds the interface's clock (`0x46da12`), so a
/// pass that ran all 30 moved that clock at least 30 periods.
const UPDATES_A_PASS: u32 = 30;

/// How far the system's millisecond count moves between two frames of
/// the original in its captures, for a pass that ran `ran` lot updates
/// (`None`: not known) at `period` ms an update.
///
/// The debugger stops the game at each update, and the guest's clock
/// stands still while it does, so a pass's time is the guest's own. A
/// pass that ran fewer than [`UPDATES_A_PASS`] took that many periods (to
/// within one): the frames one update apart that the captures show
/// (`seg4k` 420 and 421) come a few hundredths of a second apart for the
/// lot. A full pass took 30 periods or more; the replay takes it as
/// [`CAPTURE_FRAME_MS`], which moves the interface's clock its most, 2000
/// ms (`sims_ui::interface_clock`): of the steps tried (1000, 1500 and
/// 2000 ms) it is the one the arrows of the scenes' screenshots match.
fn pass_ms(ran: Option<u32>, period: u32) -> u32 {
    match ran {
        Some(ran) if ran < UPDATES_A_PASS => ran * period,
        _ => CAPTURE_FRAME_MS,
    }
}

/// The system's millisecond count a full pass of the capture moves:
/// anything over 2000 ms.
const CAPTURE_FRAME_MS: u32 = 30_000;

/// The last pie listing of a leg, and the action the last highlight of
/// one of its entries left.
#[derive(Default)]
struct Pie {
    /// The person the last listing was for, and the listing.
    menu: Option<(u16, sims_vm::boot::Menu)>,
    highlighted: Option<sims_formats::saved_objects::Interaction>,
}

impl Pie {
    /// The action of the last listing's entry that runs `routine`, as the
    /// last highlight left it if it reached that entry.
    fn action(
        &self,
        person: u16,
        routine: u16,
    ) -> Result<sims_formats::saved_objects::Interaction, String> {
        let (listed, menu) = self.menu.as_ref().ok_or("no pie listing before it")?;
        if *listed != person {
            return Err(format!("the last pie listing is for person {listed}"));
        }
        if let Some(action) = self.highlighted.as_ref().filter(|a| a.action == routine) {
            return Ok(action.clone());
        }
        menu.entries
            .iter()
            .find(|entry| entry.action.action == routine)
            .map(|entry| entry.action.clone())
            .ok_or(format!("the last pie listing has no routine {routine}"))
    }
}

/// House `house` loaded from the neighborhood view in the game `lot` ran
/// in ([`Via::Load`]): from the replay's store, which must hold no save of
/// the house, and the house file of the recording's archive (unpacked in
/// `dir`), whose people's files are the archive's too.
#[allow(clippy::too_many_arguments)]
fn load_in_game(
    install: &Path,
    store: &NeighborhoodStore,
    dir: &Path,
    lot: &sims_vm::boot::Lot,
    house: u32,
    frames: Frames,
    crt: u32,
    tree_bits: &[(u16, usize)],
) -> Result<sims_vm::boot::Lot, String> {
    let snapshot = store
        .load_lot_snapshot(NEIGHBORHOOD, house)
        .map_err(|e| format!("house {house}: {e}"))?
        .ok_or(format!("no neighborhood at house {house}"))?;
    if snapshot.saved_lot.is_some() {
        return Err(format!(
            "house {house} has a save, and the recording loads its house file"
        ));
    }
    let user_data = dir.join(NEIGHBORHOOD);
    let file = user_data.join(format!("Houses/House{house:02}.iff"));
    let bytes = std::fs::read(&file).map_err(|e| format!("{file:?}: {e}"))?;
    if snapshot.base_house.as_deref() != Some(bytes.as_slice()) {
        return Err(format!(
            "house {house}: the store's house file is not the archive's"
        ));
    }
    let mut neighborhood = snapshot.neighborhood.to_content_neighborhood();
    neighborhood.directory = user_data;
    sims_vm::boot::Lot::load_in_game(
        install,
        neighborhood,
        &file,
        &[],
        frames,
        sims_core::CrtRng::from_state(crt),
        &tree_bits.iter().copied().collect(),
        &sims_vm::boot::Handoff {
            game: Some(sims_vm::travel::HeldGame::of(lot)),
            indicators_made: true,
            ..Default::default()
        },
    )
    .map_err(|e| format!("house {house} does not load: {e}"))
}

/// Gives the recording's home lot, as loaded and before the departure,
/// the instance lists of its `held_lists` objects' types as the original's
/// game kept them.
fn hold_lists(lot: &mut sims_vm::boot::Lot, recording: &Recording) -> Result<(), String> {
    let types = recording
        .held_lists
        .iter()
        .map(|id| {
            lot.world()
                .objects
                .get(id)
                .map(|object| object.guid)
                .ok_or(format!(
                    "house {}: no object {id} to hold the list of",
                    recording.home
                ))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if !types.is_empty() {
        lot.hold_instance_lists(&types);
    }
    Ok(())
}

/// Checks a trip request the lot holds, the first time it is seen: the
/// update that asked for it must be the leg's `asks_trip_at`.
fn note_trip(game: &Game, leg: &Leg, seen: &mut bool) -> Result<(), String> {
    if *seen || game.trip_request().is_none() {
        return Ok(());
    }
    let at = game.lot().ticks();
    if leg.asks_trip_at != Some(at) {
        return Err(format!(
            "house {}: update {at} asks for a trip, where the recording's leg asks at {:?}",
            leg.house, leg.asks_trip_at
        ));
    }
    *seen = true;
    Ok(())
}

/// The game over a leg's freshly loaded `lot`, which asks for every
/// dialog's answer, with its family's members (`members` picks them from the
/// stored neighborhood) and the recording's preferences (`Options.iff` in
/// `user_data`, not the install's), checked against the leg's update-0
/// checks.
fn wrap(
    install: &Path,
    store: &NeighborhoodStore,
    user_data: &Path,
    mut lot: sims_vm::boot::Lot,
    leg: &Leg,
    members: impl FnOnce(&sims_sim::neighborhood_store::StoredNeighborhood) -> Option<Vec<u32>>,
) -> Result<Game, String> {
    let house = leg.house;
    // Every dialog asks, notices too, so the replay sees each one.
    lot.replay_dialogs(&[])
        .map_err(|e| format!("house {house}: the replay's answers: {e:?}"))?;
    let snapshot = store
        .load_lot_snapshot(NEIGHBORHOOD, house)
        .map_err(|e| format!("house {house}: {e}"))?
        .ok_or(format!("no neighborhood at house {house}"))?;
    let members = members(&snapshot.neighborhood).unwrap_or_default();
    let mut game = Game::from_loaded_lot(
        install,
        lot,
        members,
        &snapshot.character_files,
        snapshot.base_house.as_deref(),
        false,
    )
    .map_err(|e| format!("house {house} does not open: {e}"))?;
    if let Some(stop) = game.stopped() {
        return Err(stop.to_string());
    }
    // Free Will steers the simulation and Shadows the drawing: take the
    // recording's, whatever the install's preferences are.
    game.load_options(&user_data.join("Options.iff"))
        .map_err(|e| format!("the recording's preferences: {e}"))?;
    game.resize([WIDTH as i32, HEIGHT as i32]);
    check(&game, leg)?;
    Ok(game)
}

/// Checks the leg's tick and streams where it has a check at the game's
/// update.
fn check(game: &Game, leg: &Leg) -> Result<(), String> {
    let at = game.lot().ticks();
    for (_, want) in leg.checks.iter().filter(|(check, _)| *check == at) {
        let got = streams_of(game);
        if !leg.holds(at, got, *want) {
            return Err(format!(
                "house {}: the replay left tick and streams {got:?} at update {at}, \
                 not the recording's {want:?}",
                leg.house
            ));
        }
    }
    Ok(())
}

/// The neighborhood a recording's archive holds.
const NEIGHBORHOOD: &str = "UserData";

/// The system's milliseconds one update of the captures takes, where
/// the replay does not split them into passes: a full pass of
/// [`UPDATES_A_PASS`] updates takes [`CAPTURE_FRAME_MS`] ([`pass_ms`]).
const CAPTURE_UPDATE_MS: u64 = (CAPTURE_FRAME_MS / UPDATES_A_PASS) as u64;

/// Runs the lot on to `tick`, answering each dialog with its first
/// button. The system's clock moves [`CAPTURE_UPDATE_MS`] an update, so
/// what runs on it (the picture-in-picture window's timer) runs out as
/// it did in the capture.
fn run_to(game: &mut Game, tick: u32) -> Result<(), String> {
    while game.lot().ticks() < tick {
        let before = game.lot().ticks();
        let ran = game.run(1);
        let moved = u64::from(game.lot().ticks().saturating_sub(before));
        game.set_system_clock_ms(game.system_clock_ms() + moved * CAPTURE_UPDATE_MS);
        if ran < 1 {
            if let Some(stop) = game.stopped() {
                return Err(stop.to_string());
            }
            let caller = game
                .asking()
                .ok_or(format!("the lot stopped short of {tick}"))?
                .shown
                .object;
            game.answer(caller, 0);
            if let Some(stop) = game.stopped() {
                return Err(stop.to_string());
            }
        }
    }
    if let Some(stop) = game.stopped() {
        return Err(stop.to_string());
    }
    Ok(())
}

/// Runs `ticks` partial scheduler passes while the game is paused
/// (`0x46d553`), answering any dialog with its first button and verifying
/// that the lot stays paused with its clock standing still.
fn run_paused(game: &mut Game, ticks: u32) -> Result<(), String> {
    if ticks == 0 {
        return Ok(());
    }
    if !game.paused() {
        return Err("run_paused called while unpaused".into());
    }
    let world_ticks_before = game.lot().world().ticks;
    let target = game
        .lot()
        .ticks()
        .checked_add(ticks)
        .ok_or("paused tick count overflow")?;
    while game.lot().ticks() < target {
        let left = target - game.lot().ticks();
        if game.run(left) < left {
            if let Some(stop) = game.stopped() {
                return Err(stop.to_string());
            }
            let caller = game
                .asking()
                .ok_or(format!("the lot stopped short of {ticks} paused ticks"))?
                .shown
                .object;
            game.answer(caller, 0);
            if let Some(stop) = game.stopped() {
                return Err(stop.to_string());
            }
        }
        if !game.paused() {
            return Err("the lot unpaused during paused_ticks".into());
        }
        if game.lot().world().ticks != world_ticks_before {
            return Err(format!(
                "the lot clock moved during paused_ticks ({world_ticks_before} -> {})",
                game.lot().world().ticks
            ));
        }
    }
    if let Some(stop) = game.stopped() {
        return Err(stop.to_string());
    }
    Ok(())
}

/// Where the difference images go: a new folder this run makes inside
/// the folder `SIMS_RATCHET_DIFF` names, so no earlier file or link is
/// written through.
struct DiffOut {
    dir: PathBuf,
}

impl DiffOut {
    fn create(parent: &Path) -> Result<DiffOut, String> {
        let root = checkout_root()?;
        let parent = parent
            .canonicalize()
            .map_err(|e| format!("SIMS_RATCHET_DIFF {parent:?}: {e}"))?;
        Self::allowed(&parent, &root)?;
        // A name no earlier run used: the first free `ratchet-<pid>-<n>`.
        let mut n = 0;
        let dir = loop {
            let dir = parent.join(format!("ratchet-{}-{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => break dir,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
                Err(e) => return Err(format!("{dir:?}: {e}")),
            }
        };
        let dir = dir.canonicalize().map_err(|e| format!("{dir:?}: {e}"))?;
        Self::allowed(&dir, &root)?;
        Ok(DiffOut { dir })
    }

    /// Under a folder named `cache`, and outside the checkout (its own
    /// `cache/` included), links already resolved.
    fn allowed(dir: &Path, root: &Path) -> Result<(), String> {
        if dir.starts_with(root) {
            return Err(format!(
                "SIMS_RATCHET_DIFF {dir:?} is inside the checkout {root:?}"
            ));
        }
        if !dir.components().any(|c| c.as_os_str() == "cache") {
            return Err(format!(
                "SIMS_RATCHET_DIFF {dir:?} is not under a folder named `cache`"
            ));
        }
        Ok(())
    }

    /// Writes a new file; an existing file or link of that name fails.
    fn write(&self, file: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.dir.join(file);
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut f| f.write_all(bytes))
            .map_err(|e| format!("{path:?}: {e}"))
    }
}

/// Replaces the manifest whole, if it is unchanged since the run read it
/// (`read` is its SHA-256 then): a new file beside it, then a rename.
fn replace_manifest(path: &Path, read: &str, text: &str) -> Result<(), String> {
    let now = std::fs::read(path).map_err(|e| format!("{path:?}: {e}"))?;
    if sha256(&now) != read {
        return Err(format!(
            "{path:?} changed since the run read it: nothing written; run again"
        ));
    }
    let new = path.with_extension(format!("txt.new-{}", std::process::id()));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&new)
        .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&new, path));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&new);
        return Err(format!("{path:?}: {e}"));
    }
    Ok(())
}

fn run(config: &Config) -> Result<(), Vec<String>> {
    let fail = |e: String| vec![e];
    let Manifest {
        path,
        read,
        text,
        scenes,
    } = &config.manifest;
    let diff = config
        .diff
        .as_deref()
        .map(DiffOut::create)
        .transpose()
        .map_err(fail)?;
    if let Some(diff) = &diff {
        println!("ratchet: difference images in {:?}", diff.dir);
    }

    // Every reference first: a changed screenshot stops the run.
    let corpus = &config.references;
    let mut originals = Vec::new();
    for scene in scenes {
        let name = &scene.name;
        let file = config.references.join(&scene.file);
        // With links resolved, the file is still in the folder.
        let real = file
            .canonicalize()
            .map_err(|e| fail(format!("{name}: {file:?}: {e}")))?;
        if real.parent() != Some(corpus.as_path()) {
            return Err(fail(format!(
                "{name}: {file:?} resolves to {real:?}, outside SIMS_RATCHET {corpus:?}"
            )));
        }
        let bytes = std::fs::read(&file).map_err(|e| fail(format!("{name}: {file:?}: {e}")))?;
        let got = sha256(&bytes);
        if got != scene.original_sha256 {
            return Err(fail(format!(
                "{name}: {file:?} has SHA-256 {got}, not the manifest's {}: the references \
                 are frozen",
                scene.original_sha256
            )));
        }
        originals.push(read_ppm(&bytes).map_err(|e| fail(format!("{name}: {e}")))?);
    }

    let install = &config.install;
    let mut game = open_goth(install).map_err(fail)?;
    let initial_camera = game.view.camera;
    let initial_panel = game.live_panel();
    // Every unrecorded scene renders on an isolated branch restored from the
    // clean unpaused `game` at `scene.tick`, so neither pause/rotation
    // animator refreshes nor earlier scene camera/UI changes can leak into
    // later scenes. Distinct `(tick, paused_ticks, level)` snapshots cache
    // their paused-pass world to avoid re-running thousands of paused passes.
    let mut unrecorded_branch: Option<Game> = None;
    let mut paused_saved: Option<(u32, u32, i32, u8, sims_vm::boot::save::Saved)> = None;

    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut order: Vec<usize> = (0..scenes.len()).collect();
    // The Goth house's scenes first, then each recording's, in tick order.
    order.sort_by_key(|&i| (scenes[i].recording, scenes[i].tick, scenes[i].paused_ticks));
    // A replay runs to its last scene: it must be on the recording's last
    // leg, and each check, answer and special panel on that leg must come
    // by then, or it would be skipped. A scene on a leg that leaves must
    // come by the update that asks for the trip.
    for (index, recording) in RECORDINGS.iter().enumerate() {
        for scene in scenes {
            let Some((_, leg)) = scene.recording.filter(|r| r.0 == index) else {
                continue;
            };
            let leg = &recording.legs[leg];
            // Past the trip request the replay steps the lot itself, not
            // through the game, whose refresh of the people and the lot's
            // shape a frame draws from.
            if leg.asks_trip_at.is_some_and(|asks| scene.tick > asks) {
                return Err(fail(format!(
                    "{}: update {} of house {} comes after the lot asks for its trip",
                    scene.name, scene.tick, leg.house
                )));
            }
            // The next leg starts from the lot as it stood at that update.
            if leg.leaves_after.is_some_and(|leaves| scene.tick > leaves) {
                return Err(fail(format!(
                    "{}: update {} of house {} comes after the update it leaves after",
                    scene.name, scene.tick, leg.house
                )));
            }
        }
        let last = scenes
            .iter()
            .filter_map(|s| s.recording.filter(|r| r.0 == index).map(|r| (r.1, s.tick)))
            .max();
        {
            let Some((leg, tick)) = last else {
                return Err(fail(format!(
                    "recording {}: no scene replays it, so none of its legs would run",
                    recording.name
                )));
            };
            if leg + 1 != recording.legs.len() {
                return Err(fail(format!(
                    "recording {}: no scene is on its last leg, so the legs after house {} \
                     would not run",
                    recording.name, recording.legs[leg].house
                )));
            }
            let leg = &recording.legs[leg];
            if let Some((at, _, _)) = leg.panels.iter().find(|(at, _, _)| *at > tick) {
                return Err(fail(format!(
                    "recording {}: house {}'s special panel at update {at} comes after its \
                     last scene (update {tick}), so it would not be checked",
                    recording.name, leg.house
                )));
            }
            if let Some((at, _)) = leg.checks.iter().find(|(at, _)| *at > tick) {
                return Err(fail(format!(
                    "recording {}: house {}'s check at update {at} comes after its last scene \
                     (update {tick}), so it would not run",
                    recording.name, leg.house
                )));
            }
            if let Some((at, _)) = leg.inputs.iter().find(|(at, _)| *at > tick) {
                return Err(fail(format!(
                    "recording {}: house {}'s input at update {at} comes after its last scene \
                     (update {tick}), so it would not run",
                    recording.name, leg.house
                )));
            }
            if let Some(reply) = leg.answers.iter().find(|reply| reply.update > tick) {
                return Err(fail(format!(
                    "recording {}: house {}'s answer at update {} comes after its last scene \
                     (update {tick}), so it would not be checked",
                    recording.name, leg.house, reply.update
                )));
            }
        }
    }
    let mut replay: Option<Replay> = None;
    // The strip as the replay had it before the last scene moved it: it
    // goes back before the replay runs on, as the interface's passes read
    // it (the needs bars draw only while it is open).
    let mut strip_back: Option<bool> = None;
    let mut failures = Vec::new();
    println!(
        "ratchet: {:<24} {:>8} {:>8} {:>8} {:>8} {:>8}",
        "scene", "frame", "surface", "objects", "people", "panel"
    );
    for i in order {
        let scene = &scenes[i];
        let name = &scene.name;
        let starting = config.new.contains(name);
        let (active_game, canvas) = if let Some((index, leg)) = scene.recording {
            if replay.as_ref().is_none_or(|r| r.index != index) {
                // The last replay's folder goes before the next is made.
                drop(replay.take());
                strip_back = None;
                replay = Some(
                    Replay::open(install, corpus, index)
                        .map_err(|e| fail(format!("{name}: {e}")))?,
                );
            }
            let replay = replay.as_mut().expect("the replay");
            if let Some(open) = strip_back.take()
                && replay.game.panel_expanded() != open
            {
                // A still frame finds the strip's button; the view is put
                // back as the scene's own frame puts it back.
                let game = &mut replay.game;
                let (rotation, centre) = (game.lot().view_rotation(), game.lot().view_centre());
                set_strip(game, open).map_err(|e| fail(format!("{name}: {e}")))?;
                game.lot_mut().set_view_rotation(rotation);
                game.lot_mut().set_view_centre(centre);
            }
            replay
                .run_to(leg, scene.tick)
                .map_err(|e| fail(format!("{name}: {e}")))?;
            let held = &RECORDINGS[index].legs[leg];
            let game = &mut replay.game;
            let got = streams_of(game);
            if let Some(want) = scene
                .streams
                .filter(|&want| !held.holds(scene.tick, got, want))
            {
                return Err(fail(format!(
                    "{name}: the replay left tick and streams {got:?} at update {}, not the \
                     recording's {want:?}",
                    scene.tick
                )));
            }
            // The recording's input pauses the game; the scene says so too.
            if game.paused() != scene.paused {
                return Err(fail(format!(
                    "{name}: the recording is {}paused at update {}",
                    if game.paused() { "" } else { "not " },
                    scene.tick
                )));
            }
            // The camera and the strip move the view's rotation and centre,
            // which the simulation reads. Put them back after the frame, so
            // the replay goes on as recorded whatever this scene looked at.
            let (rotation, centre) = (game.lot().view_rotation(), game.lot().view_centre());
            game.view.camera = scene.camera;
            let strip = game.panel_expanded();
            set_strip(game, scene.strip).map_err(|e| fail(format!("{name}: {e}")))?;
            // The panel's buttons run the live panel's update (the Needs
            // button samples the needs), so a replay's scene shows the
            // panel the recording opened ([`Input::Panel`]), pressing
            // nothing.
            if let Some(want) = scene.panel
                && game.live_panel() != Some(want)
            {
                return Err(fail(format!(
                    "{name}: the scene shows the {want:?} panel, and the recording has the {:?} \
                     panel open at update {}: add the recording's press (`Input::Panel`)",
                    game.live_panel(),
                    scene.tick
                )));
            }
            move_pointer(game, &scene.pointer).map_err(|e| fail(format!("{name}: {e}")))?;
            if let Some(point) = scene.tip {
                press_portrait(game, point, scene.camera)
                    .map_err(|e| fail(format!("{name}: {e}")))?;
            }
            if let Some(point) = scene.pie {
                open_pie(game, point).map_err(|e| fail(format!("{name}: {e}")))?;
            }
            game.render();
            let canvas = game.canvas().clone();
            // The pie menu was opened for the frame only: the recording's
            // stayed open longer, and no entry was picked from it.
            if scene.pie.is_some() {
                game.close_menu();
            }
            // What the scene changed for its frame goes back, so a later
            // scene does not depend on which scenes came before it: the
            // pointer, which would list a pie menu at the next frame if it
            // rested on an object. The strip goes back before the replay
            // goes on (`strip_back`): its state is read with the frame's
            // classes below.
            game.leave();
            strip_back = Some(strip);
            game.leave();
            game.lot_mut().set_view_rotation(rotation);
            game.lot_mut().set_view_centre(centre);
            // Opening the pie menu runs its entries' checks on the lot;
            // none of what the scene did may move the tick or a stream,
            // which the later checks would then measure.
            let after = streams_of(game);
            if after != got {
                return Err(fail(format!(
                    "{name}: the scene's frame moved the tick and streams from {got:?} to {after:?}"
                )));
            }
            (&*game, canvas)
        } else {
            run_to(&mut game, scene.tick).map_err(|e| fail(format!("{name}: {e}")))?;
            let branch = match unrecorded_branch.as_mut() {
                Some(branch) => branch,
                None => unrecorded_branch
                    .insert(open_unrecorded_house(install, game.lot().lot_id()).map_err(fail)?),
            };
            if scene.paused_ticks == 0 {
                let saved = game.save().map_err(|e| fail(format!("{name}: {e}")))?;
                branch
                    .restore(saved)
                    .map_err(|e| fail(format!("{name}: {e}")))?;
                branch.view.camera = initial_camera;
                branch.view.camera.level = scene.camera.level;
                branch.view.camera.rotation = scene.pre_rotation;
                branch.lot_mut().set_view_rotation(scene.pre_rotation);
                if scene.paused {
                    branch.toggle_pause();
                }
            } else {
                let saved = match &paused_saved {
                    Some((tick, paused_ticks, level, pre_rotation, saved))
                        if *tick == scene.tick
                            && *paused_ticks == scene.paused_ticks
                            && *level == scene.camera.level
                            && *pre_rotation == scene.pre_rotation =>
                    {
                        saved.clone()
                    }
                    _ => {
                        let base = game.save().map_err(|e| fail(format!("{name}: {e}")))?;
                        branch
                            .restore(base)
                            .map_err(|e| fail(format!("{name}: {e}")))?;
                        branch.view.camera = initial_camera;
                        branch.view.camera.level = scene.camera.level;
                        branch.view.camera.rotation = scene.pre_rotation;
                        branch.lot_mut().set_view_rotation(scene.pre_rotation);
                        branch.toggle_pause();
                        run_paused(branch, scene.paused_ticks)
                            .map_err(|e| fail(format!("{name}: {e}")))?;
                        let after = branch.save().map_err(|e| fail(format!("{name}: {e}")))?;
                        paused_saved = Some((
                            scene.tick,
                            scene.paused_ticks,
                            scene.camera.level,
                            scene.pre_rotation,
                            after.clone(),
                        ));
                        after
                    }
                };
                branch
                    .restore(saved)
                    .map_err(|e| fail(format!("{name}: {e}")))?;
                branch.view.camera = initial_camera;
                branch.view.camera.level = scene.camera.level;
                branch.view.camera.rotation = scene.pre_rotation;
                branch.lot_mut().set_view_rotation(scene.pre_rotation);
            }
            for step in 0..4 {
                if branch.view.camera.rotation == scene.camera.rotation {
                    break;
                }
                let before = branch.view.camera.rotation;
                branch.apply(sims_game::view::Move::Rotate(true));
                if branch.view.camera.rotation == before {
                    return Err(fail(format!(
                        "{name}: Move::Rotate(true) did not advance camera rotation from \
                         {before} (target {}, step {step})",
                        scene.camera.rotation
                    )));
                }
            }
            if branch.view.camera.rotation != scene.camera.rotation {
                return Err(fail(format!(
                    "{name}: camera rotation {} did not reach target {}",
                    branch.view.camera.rotation, scene.camera.rotation
                )));
            }
            branch.view.camera = scene.camera;
            // Restore the baseline panel tab while `restore()`'s strip is
            // expanded so an earlier unrecorded scene's `panel` cannot leak
            // into a later scene whose manifest omits `panel`.
            set_panel(branch, initial_panel).map_err(|e| fail(format!("{name}: {e}")))?;
            set_strip(branch, scene.strip).map_err(|e| fail(format!("{name}: {e}")))?;
            set_panel(branch, scene.panel).map_err(|e| fail(format!("{name}: {e}")))?;
            branch.render();
            let canvas = branch.canvas().clone();
            (&*branch, canvas)
        };
        let mut image = diff.as_ref().map(|_| Canvas::new(WIDTH, HEIGHT, [0, 0, 0]));
        let shares = compare(
            active_game,
            &canvas,
            &originals[i],
            &scene.leave_out,
            image.as_mut(),
        );
        if let (Some(diff), Some(image)) = (&diff, &image) {
            for (file, picture) in [
                (format!("{name}.png"), image),
                (format!("{name}-ours.png"), &canvas),
            ] {
                if let Err(e) = diff.write(&file, &sims_render::png::encode(picture)) {
                    failures.push(format!("{name}: {e}"));
                }
            }
        }
        // A class with no pixels in the frame shows as `-` and keeps no
        // floor: there is nothing to match.
        let row: Vec<String> = CLASSES
            .iter()
            .map(|c| match shares[c] {
                (_, 0) => format!("{:>8}", "-"),
                share => format!("{:>7}%", shown(share_of(share))),
            })
            .collect();
        println!("ratchet: {name:<24} {}", row.join(" "));

        if shares["frame"].1 == 0 {
            failures.push(format!("{name}: every pixel is left out"));
            continue;
        }
        let ours = sha256(&canvas.color_rgb().concat());
        if ours != scene.ours_sha256 {
            if config.update || starting {
                lines[scene.ours_line] = format!("ours = {ours}");
            } else {
                failures.push(format!(
                    "{name}: our frame's SHA-256 is {ours}, not the pinned {}: re-pin it \
                     (SIMS_RATCHET_UPDATE=1) and give the new shares in the PR",
                    scene.ours_sha256
                ));
            }
        }
        if scene.new && !starting {
            failures.push(format!(
                "{name} has no floors yet: set them with SIMS_RATCHET_NEW={name}"
            ));
            continue;
        }
        let mut floors = Vec::new();
        for c in CLASSES {
            let floor = scene.floors.get(c).copied();
            if shares[c].1 == 0 {
                // The frame lost what the floor was kept for.
                if let Some(floor) = floor {
                    failures.push(format!(
                        "{name}: {c} has no pixels, but it has a floor of {}%: remove the \
                         floor by hand, with the reason in the PR",
                        shown(floor)
                    ));
                }
                continue;
            }
            let share = share_of(shares[c]);
            let kept = match floor {
                _ if starting => share,
                Some(floor) if share < floor => {
                    failures.push(format!(
                        "{name}: {c} matches {}%, below its floor {}%",
                        shown(share),
                        shown(floor)
                    ));
                    floor
                }
                Some(floor) if config.update => floor.max(share),
                Some(floor) => floor,
                None => {
                    failures.push(format!(
                        "{name}: {c} matches {}% and has no floor: an existing scene's floors \
                         are kept by hand; only SIMS_RATCHET_NEW sets a new scene's",
                        shown(share)
                    ));
                    continue;
                }
            };
            floors.push(format!("{c} {}", shown(kept)));
        }
        if config.update || starting {
            lines[scene.floors_line] = format!("floors = {}", floors.join(" "));
        }
    }
    let writes = config.update || !config.new.is_empty();
    // A run that failed writes nothing: it must not re-pin a frame that
    // fails, or keep a floor it could not meet.
    if writes && failures.is_empty() {
        let text = lines.join("\n") + "\n";
        replace_manifest(path, read, &text).map_err(fail)?;
        println!("ratchet: wrote {path:?}");
    } else if writes {
        println!("ratchet: wrote nothing: the run failed");
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures)
    }
}
