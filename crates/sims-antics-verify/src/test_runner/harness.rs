//! The `sims-vm` side of [`super`]: builds a lot for a test file and runs its cases.
//!
//! Every file gets one linked program: the subject's (and `[lot].also`'s) compiled files,
//! a `Global.iff` holding the global stubs, a semi-global file when there are semi-global
//! stubs, and a synthetic Sim type. The object files and the stub files are loaded through
//! `sims_content::Index` (as in-memory files), `sims_content::Catalog::build`, and
//! `sims_vm::load_library`: the same registration and loading the game's install goes
//! through. Every case then gets a fresh world, built like the `open-pack` behavioural
//! suite's (`tests/integration/open_pack_behavioral.rs`): a flat 64-by-64 lot with one indoor room,
//! the Sim (if any) as object 1, and the subject made by the VM's own factory
//! (`Interpreter::create`, which runs its Init). With `[lot] room = true` the room is counted
//! and the objects the case makes stand on its tiles, as that suite's placed-room tests set
//! them up ([`place_on_tile`]).

use super::{
    Actor, AttrKey, CaseReport, CreateRef, DEFAULT_BUDGET, Expect, FileReport, ObjRef, Outcome,
    ROOM_TILES, RoomExpect, SimState, Source, Stub, Target, TestCase, TestFile, TreeRef,
    dialog_kind_name,
};
use sims_antics::compile::compile_antics;
use sims_antics::encode::{encode_bcon, encode_bhav, encode_iff_with_rsmp};
use sims_antics::error::{Error, Result};
use sims_antics::ir::IFF_CONVERTED_FLAG;
use sims_content::{ArchivePool, Catalog, Index};
use sims_formats::behavior::Behavior;
use sims_formats::iff::{ChunkData, Iff};
use sims_formats::lot::Array as LotArray;
use sims_formats::saved_objects::{Frame, Interaction as SavedInteraction, Person, Slot};
use sims_formats::strings::StringTable;
use sims_sim::motives::{Rates, Tuning};
use sims_sim::rooms::Room;
use sims_sim::{Object, World};
use sims_vm::orders::MenuEntry;
use sims_vm::{
    Answers, DEFINITION_WORDS, Interpreter, Library, Program, SoundEvent, Status, Stream,
    TICK_BUDGET, TickError, Update,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

// The parent's file helpers, which `setup`'s moved code names as `super::`.
use super::{open_regular_file, stub_range};

mod case;
mod check;
mod game;
pub(super) mod inline_run;
mod lot;
mod setup;
mod tree;
mod world;

use case::run_case;
use check::check;
use game::{
    Step, is_error_exit, motive_changes_pending, real_turn, returned_stack_obj, settled, turn,
};
use setup::{
    CASE_STACK, compile_source, content_error, elide, library_behaviors, on_case_thread,
    stub_chunks,
};
use tree::{run_interaction, run_tree};
use world::{empty_world, new_dialog_kinds, set_funds, tuning};

/// The synthetic Sim type's GUID. Not an ID any `open-pack` object uses (they are
/// `0x7F00_xxxx`).
pub(super) const SIM_GUID: u32 = 0x7E57_0051;
/// The Sim's object ID: it is put on the lot first.
const SIM_ID: u16 = 1;
/// The Sim's type ID in the world's type table.
const SIM_TYPE: u16 = 1;
/// The Sim's main tree: an endless Idle For Input loop, as a person's main runs the
/// interactions queued on it.
const SIM_MAIN: u16 = 4097;
const SIM_MAIN_SOURCE: &str = r#"
tree 4097 "TestSimMain" (args: 1) {
    while 0 == 0 {
        param[0] := 1;
        idle_for_input(param[0], 1);
    }
}
"#;
/// The idle loop `idle_main` puts in place of a Main that returns: `loop { sleep(1); }`.
/// It is the only tree of a library of its own ([`IDLE_GUID`]'s), so no call in the lot's
/// code reaches it: a call resolves a private tree in the caller's own file, and nothing
/// names this file but the replaced frames.
const IDLE_MAIN: u16 = 4096;
const IDLE_MAIN_SOURCE: &str = r#"
tree 4096 "TestRunnerIdleMain" (args: 1) {
    while 0 == 0 {
        param[0] := 1;
        sleep(param[0]);
    }
}
"#;
/// The GUID of the idle loop's owner: a definition with no objects, which the frames that
/// run the loop name as their code's owner. Not an ID any `open-pack` object uses.
pub(super) const IDLE_GUID: u32 = 0x7E57_1D1E;
/// The idle loop owner's type ID in the world's type table. The factory gives a new type
/// the lowest unused ID, so it reaches this one only after 32,766 other types, far more
/// than a test lot has.
const IDLE_TYPE: u16 = i16::MAX as u16;
/// The assumption `idle_main` makes for one object definition whose Main a case replaced,
/// reported with that case.
pub(super) fn idle_main_assumption(owner: &str, chunk: u16, guid: u32) -> String {
    format!("{owner} Main (OBJD #{chunk}, GUID {guid:#010x}) replaced by an idle loop (idle_main)")
}
/// Turns an interaction may take when the case does not say: as many as run before the
/// Sim's first motive decay, which stops a run ([`real_turn`]).
const DEFAULT_INTERACTION_TURNS: u32 = 60;
/// The TTAB entry flag that runs an action at once, inside the pick (0x45d235).
const AT_ONCE: u32 = 4;
/// The TTAB entry flag of a debug entry, which the menu shows with "*" (0x41f167).
const DEBUG: u32 = 0x80;
/// The language the menu's TTAs strings are read in (`sims-game`'s menu).
const LANGUAGE: u8 = 1;
/// An action's `join` for the offer to join a running interaction (0x41efc1).
const JOINS: i32 = 1;
/// The most entry arguments a tree call takes (`sims-vm`'s `call_as`).
const MAX_ENTRY_ARGS: usize = 255;
/// The motives' names, for messages.
const MOTIVE_NAMES: [(u8, &str); 10] = [
    (3, "mood"),
    (5, "energy"),
    (6, "comfort"),
    (7, "hunger"),
    (8, "hygiene"),
    (9, "bladder"),
    (11, "alertness"),
    (13, "room"),
    (14, "social"),
    (15, "fun"),
];

/// One compiled or read object file.
struct ObjectFile {
    slug: String,
    bytes: Vec<u8>,
    /// The GUID `given.create` and the subject use: the compiled object's own, or an
    /// `.iff`'s first definition in resource order.
    guid: Option<u32>,
    /// `.antics` state names, from the compiled `.air` header.
    attr_names: BTreeMap<String, u16>,
}

/// What every case of a file shares.
struct Lot {
    program: Program,
    catalog: Catalog,
    subject_guid: u32,
    subject_resource: usize,
    subject_attr_names: BTreeMap<String, u16>,
    /// Every loaded object's state names, by slug, for `expect.objects`.
    attr_names: BTreeMap<String, BTreeMap<String, u16>>,
    /// Slug to GUID, for `given.create`.
    slugs: BTreeMap<String, u32>,
    /// Interaction names by object definition (resource and OBJD chunk) and menu number
    /// (TTAB entry string index). Each definition names its own table: two definitions of
    /// one file may give one menu number different names.
    menus: BTreeMap<(usize, u16), BTreeMap<u32, String>>,
    /// What the game's pie menu shows for each entry without a name of its own, by object
    /// definition and menu number ([`EntryLabel`]).
    labels: BTreeMap<(usize, u16), BTreeMap<u32, EntryLabel>>,
    /// The subject's definition and the tiles of its group: the definitions its pie menu
    /// can offer entries of.
    subject_group: Vec<(usize, u16)>,
    /// The definitions given `idle_main` (the subject's, `[lot].also`'s, each with the tiles
    /// of its group), by resource and OBJD chunk, with the object they belong to.
    idle_defs: BTreeMap<(usize, u16), IdleDef>,
    /// The idle loop's frame: its arguments and locals (`Behavior::frame_dimensions`).
    idle_frame: (usize, usize),
}

/// A definition given `idle_main`.
struct IdleDef {
    /// "subject", or the `[lot].also` object's name.
    owner: String,
    guid: u32,
}

/// A TTAB entry as the game's pie menu names it when its check gave it no name
/// (`sims-game`'s `menu::entry_label`, 0x41f167).
#[derive(Debug, Clone)]
struct EntryLabel {
    /// Its TTAs string, if the file has the table's TTAs and the string is not blank.
    label: Option<String>,
    /// Whether the table's TTAs loaded at all (the offer to join then carries its stored
    /// name, 0x475bf6).
    strings: bool,
    /// TTAB flag 0x80 (`debug`).
    debug: bool,
}

pub(super) fn run(file: &TestFile, path: &Path) -> Result<FileReport> {
    let lot = Lot::build(file).map_err(|e| e.with_context(path.display()))?;
    let cases = file
        .cases
        .iter()
        .map(|case| {
            let ((result, mut assumptions), own_thread) = on_case_thread(|| {
                let mut assumptions = Vec::new();
                (run_case(&lot, file, case, &mut assumptions), assumptions)
            });
            if !own_thread {
                assumptions.push(format!(
                    "ran on the caller's stack: no thread with a {} GiB stack could be made, \
                     so a Main that creates its own kind may overflow it",
                    CASE_STACK >> 30
                ));
            }
            let failures = match result {
                Ok(failures) => failures,
                Err(e) => vec![format!("setup: {e}")],
            };
            CaseReport {
                name: case.name.clone(),
                assumptions,
                failures: failures.into_iter().map(elide).collect(),
            }
        })
        .collect();
    Ok(FileReport {
        path: path.to_path_buf(),
        cases,
    })
}

/// The state names an `.antics` v2 expansion lists in its header
/// (`// Attributes: attr[0] = occupied, attr[1] = power`).
pub(super) fn attribute_names(air: &str) -> BTreeMap<String, u16> {
    let mut out = BTreeMap::new();
    for line in air.lines().take(8) {
        let Some(rest) = line.trim().strip_prefix("// Attributes:") else {
            continue;
        };
        for item in rest.split(',') {
            let Some((lhs, name)) = item.split_once('=') else {
                continue;
            };
            let Some(idx) = lhs
                .trim()
                .strip_prefix("attr[")
                .and_then(|s| s.strip_suffix(']'))
                .and_then(|s| s.parse::<u16>().ok())
            else {
                continue;
            };
            out.insert(name.trim().to_owned(), idx);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------
// Running
// ---------------------------------------------------------------------------------------

/// What a run left that the world does not hold.
struct Observed {
    outcome: Outcome,
    fault: Option<String>,
    turns: u32,
    /// The stack object the outermost frame returned with, or why there is none.
    stack_obj: std::result::Result<i16, String>,
    /// Why the run stopped short, when it did (it was still running).
    note: Option<String>,
    /// Why the game could not have gone on, or why the runner cannot say what it does next
    /// (a dialog without an answer it accepts, a lot update that stopped on something
    /// `sims-vm` does not port): the case fails with this, whatever it expects.
    stopped: Option<String>,
    /// The Sim had motive changes over time pending (`person.motive_deltas`) at the end of a
    /// run in which no lot update ran: the person tick that applies them every tick did not
    /// run after the code that set them.
    motive_changes: bool,
}

/// The game around a run: the lot update each turn is (`sims-vm`'s
/// `Interpreter::lot_update_kept`, in strict mode), and what runs between updates.
struct Game<'a> {
    /// Runs the lot updates, the factory, and synchronous calls.
    lot: Interpreter<'a>,
    /// Lists, checks and picks the pie menu's entries and shows the dialogs made between
    /// updates, on the game's stream, as `sims-vm`'s `boot::Lot` does.
    between: Interpreter<'a>,
    /// Runs the runner's look-ahead on copies of the world, with a sound sink of its own.
    ahead: Interpreter<'a>,
    tuning: Tuning,
    /// The case's `answers`, as `sims_vm::Answers::choices` gives them: a one-button dialog
    /// that does not ask for text answers itself.
    player: Answers,
    /// The kinds of the dialogs shown, in order, when `track_kinds`.
    kinds: Vec<u8>,
    /// Whether the case checks the dialogs' kinds, which takes a look-ahead each update.
    track_kinds: bool,
    /// `[lot] room = true`: the rooms marked are counted after each update, as the game
    /// counts them before it draws a frame (`Interpreter::draw_frame_in`).
    rooms: bool,
}

struct Ids {
    subject: u16,
    sim: Option<u16>,
}

/// Stands a just-made object on `tile` of room 1 on level 1, facing north, as the
/// behavioural suite's placed-room tests do (`PackVmFixture::place_on_tile`): its position
/// at the tile's centre, its footprint the tile, data word 1 (facing) 0, data word 29 (its
/// room) 1, and the tile's head in the level's object grid (array 3) the object. A
/// multi-tile object, whose tiles stand together, is refused.
fn place_on_tile(lot: &Lot, world: &mut World, id: u16, tile: [u8; 2]) -> Result<()> {
    let object = world
        .objects
        .get(&id)
        .ok_or_else(|| Error::new(format!("object {id} left the lot when it was made")))?;
    let group = lot
        .catalog
        .object(object.guid)
        .and_then(|def| lot.program.definition(def.resource, def.chunk))
        .map_or(0, |words| words[10]);
    if group != 0 {
        return Err(Error::new(format!(
            "it is a tile of a multi-tile object (group {group}); [lot] room = true places \
             one-tile objects only"
        )));
    }
    let cell = (usize::from(tile[0]) * 64 + usize::from(tile[1])) * 2;
    let grid = &world
        .arrays
        .get(&3)
        .expect("the test lot has an object grid")
        .data;
    // An Init that placed the object itself left its grid head elsewhere: moving it here
    // would leave that head behind, and the room would count the object twice.
    if let Some(other) = (0..64 * 64)
        .filter(|&c| c * 2 != cell)
        .find(|&c| i16::from_le_bytes([grid[c * 2], grid[c * 2 + 1]]) == id as i16)
    {
        return Err(Error::new(format!(
            "its Init already placed it on tile [{}, {}]; place it there (`place`) or make \
             it without placing itself",
            other / 64,
            other % 64
        )));
    }
    let head = i16::from_le_bytes([grid[cell], grid[cell + 1]]);
    if head != 0 && head != id as i16 {
        return Err(Error::new(format!(
            "tile [{}, {}] already holds object {head} (made by a script before it was \
             placed); place the object on another tile",
            tile[0], tile[1]
        )));
    }
    let [x, y] = tile.map(i32::from);
    let (px, py) = (x * 16 + 8, y * 16 + 8);
    let object = world.objects.get_mut(&id).expect("looked up above");
    object.position = [px, py, 1];
    object.footprint = [px - 8, py - 8, px + 8, py + 8];
    for (word, value) in [(1, 0), (29, 1)] {
        let len = object.data.len();
        *object
            .data
            .get_mut(word)
            .ok_or_else(|| Error::new(format!("object {id} has {len} data words")))? = value;
    }
    let grid = &mut world
        .arrays
        .get_mut(&3)
        .expect("the test lot has an object grid")
        .data;
    grid[cell..cell + 2].copy_from_slice(&(id as i16).to_le_bytes());
    Ok(())
}

/// How the Sim's picked action has gone, as seen after each instruction of its thread: it
/// started once it was the running action, and it finished once something else took that
/// place (or it became the last action). Looking after every instruction catches an action
/// that starts and finishes within one turn, and one whose successor (queued at the front)
/// also finishes in that turn, taking its place as the last action.
#[derive(Default, Clone)]
struct Progress {
    started: bool,
    finished: bool,
}
