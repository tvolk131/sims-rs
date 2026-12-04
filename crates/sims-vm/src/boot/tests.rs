//! The lot tests and their shared fixtures.

use super::{Answers, Finished, Frames, LoadReport, Lot, OrderError, StepError};
use crate::Program;
use crate::play::Play;
use sims_content::Catalog;
use sims_sim::World;
use sims_sim::motives::{Curve, Rates, Tuning};
use std::collections::BTreeMap;

// The tests under `tests/` were written in this module and name some lot
// items as `super::X`, and one fixture as `super::tests::lot`; these imports
// keep those paths resolving from there.
use super::tests;
use super::{EFFECT_SHOWN, Rollback, read_simulator, residential, save};

mod idle;
mod live;
mod rollback;
mod zoom;

thread_local! {
    /// Set while a test steps a lot with the snapshot an interactive
    /// tick kept before [`super::Rollback`] ([`super::full_clone_rollback`]).
    pub(super) static FULL_CLONE_ROLLBACK: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// A lot with no code, whose load finished (or not), drawing frames
/// as `frames` says.
fn lot(world: World, finished: bool, frames: Frames) -> Lot {
    let load = LoadReport {
        finished: finished.then_some(Finished {
            indicators_made: false,
            sim: None,
            counted: 0,
        }),
        ..LoadReport::default()
    };
    let start = world.ticks;
    let loaded = world.hash();
    let program = Program {
        global: 0,
        libraries: BTreeMap::new(),
        semi_globals: BTreeMap::new(),
        careers: None,
        career_texts_end: false,
        labels_hold_no_token: false,
        zoning: BTreeMap::new(),
        animations: Default::default(),
        people: Default::default(),
        icon_frames: None,
        wardrobe: None,
        ordered_wardrobe: None,
        character_files: Default::default(),
        expansions: 0,
        characters: Default::default(),
    };
    let catalog = std::sync::Arc::new(Catalog {
        global: 0,
        objects: Vec::new(),
        by_guid: BTreeMap::new(),
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    });
    let fast = crate::program::ProgramFast::build(&program, &catalog);
    Lot {
        program,
        removed: Vec::new(),
        auto_save_requested: false,
        fast,
        catalog,
        surfaces: sims_content::Surfaces::default(),
        architecture_prices: crate::lifecycle::LotPrices::default(),
        world,
        tuning: None,
        player: Answers::default(),
        frames,
        ticks: 0,
        start,
        load,
        halted: false,
        play: Play::default(),
        asks: false,
        answered: false,
        answered_emergency: false,
        asking: None,
        asking_special_panel: None,
        special_panels: crate::SpecialPanels::default(),
        special_panel_responses: std::collections::VecDeque::new(),

        view_rotation: 0,
        floor_rotation: 0,
        view_centre: None,
        replay_view: None,
        last_dialog_text: String::new(),
        character_names: BTreeMap::new(),
        default_character_name: String::new(),
        lot_name: String::new(),
        lot_description: String::new(),
        loaded,
        buy_undo: Vec::new(),
        buy_redo: Vec::new(),
        buy_orphans: Vec::new(),
        active_buy_cursor: None,
        declined_trip: None,
        build_undo: Vec::new(),
        build_redo: Vec::new(),
        undo_order: Vec::new(),
        redo_order: Vec::new(),
        active_wall_cursor: None,
        host_clock: None,
        neighborhood_origin: None,
        committed_outfits: std::collections::BTreeMap::new(),
        coop: None,
        deferred_offline_sync: None,
        move_objects: false,
        live_pip: true,
        nonzero_low_pointer_checks: std::collections::BTreeSet::new(),
        deferred_joiners: None,
    }
}

fn tuning() -> Tuning {
    let rates = || Rates::from_lookup(0, |_| None);
    let curve = |motive| Curve::parse(motive, "(-100;1)(100;1)", 8);
    Tuning {
        rates: [rates(), rates(), rates()],
        adult_mood: vec![curve(7)],
        child_mood: vec![curve(7)],
    }
}

/// Steps `lot` once, with the snapshot an interactive tick kept before
/// [`super::Rollback`] when `full_clone` is set.
fn step_with(lot: &mut Lot, full_clone: bool, play: bool) -> Result<super::Update, StepError> {
    FULL_CLONE_ROLLBACK.with(|flag| flag.set(full_clone));
    let result = if play { lot.step_play() } else { lot.step() };
    FULL_CLONE_ROLLBACK.with(|flag| flag.set(false));
    result
}

/// Everything a step leaves in a lot that the next step, a save, the
/// interface or a dialog reads, as text: the world field for field
/// (`deep`, `Debug`) or by hash, the tick count, play mode, the answers
/// and special-panel responses still queued, the frozen replay view,
/// the dialog or special panel waited on (with its partway world), the
/// co-op context, and the save.
fn lot_state(lot: &Lot, deep: bool) -> String {
    let world = |w: &World| {
        if deep { format!("{w:?}") } else { w.hash_hex() }
    };
    // FNV-1a, to keep a real lot's save short in the text.
    let digest = |bytes: &[u8]| {
        bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
    };
    let asking = lot
        .asking
        .as_ref()
        .map(|a| format!("{:?} {}", a.shown, world(&a.world)));
    let asking_special_panel = lot
        .asking_special_panel
        .as_ref()
        .map(|a| format!("{:?} {}", a.shown, world(&a.world)));
    let saved = lot.save().map(|saved| {
        let bytes = saved.encode();
        if deep {
            format!("{bytes:?}")
        } else {
            format!("{} bytes, {:016x}", bytes.len(), digest(&bytes))
        }
    });
    format!(
        "world={}\nticks={} halted={} answered={}\nplay={:?}\nplayer={:?}\n\
         special_panels={:?}\nresponses={:?}\nreplay_view={:?}\nlast_dialog_text={:?}\n\
         character_names={:?}\ncoop={:?}\nasking={asking:?}\n\
         asking_special_panel={asking_special_panel:?}\nsaved={saved:?}",
        world(&lot.world),
        lot.ticks,
        lot.halted,
        lot.answered,
        lot.play,
        lot.player,
        lot.special_panels,
        lot.special_panel_responses,
        lot.replay_view,
        lot.last_dialog_text,
        lot.character_names,
        lot.coop,
    )
}

/// Steps `full` with the full-clone snapshot and `kept` with
/// [`super::Rollback`] and checks the two steps and the two lots agree.
fn step_both(
    full: &mut Lot,
    kept: &mut Lot,
    play: bool,
    deep: bool,
) -> Result<super::Update, StepError> {
    let a = step_with(full, true, play);
    let b = step_with(kept, false, play);
    assert_eq!(a, b, "the steps differ");
    let (sa, sb) = (lot_state(full, deep), lot_state(kept, deep));
    if sa != sb {
        let line = sa
            .lines()
            .zip(sb.lines())
            .find(|(x, y)| x != y)
            .map(|(x, y)| format!("full:  {x:.400}\nkept:  {y:.400}"));
        panic!("the lots differ after tick {}:\n{line:?}", full.ticks);
    }
    b
}

/// An object with no code whose countdown runs: the scheduler only
/// counts it down, which [`super::Rollback`] does without copying it.
fn sleeper(id: u16, countdown: i16) -> sims_sim::Object {
    sims_sim::Object {
        id,
        guid: 0x7777,
        footprint: [0; 4],
        position: [i32::from(id) << 4, 3 << 4, 0],
        unknown_short: 0,
        attributes: Vec::new(),
        temps: [i16::try_from(id).unwrap(); 8].into(),
        data: vec![0; 72],
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: -1,
        relationships: Vec::new(),
        slots: Vec::new(),
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: None,
        registry_word: Some((1 << 16) | i32::from(countdown as u16)),
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    }
}

/// A lot whose object 5 changes itself (Generic Sims Call 12 writes its
/// temp 0 from the view rotation), shows `dialogs` two-button dialogs,
/// changes itself again and sleeps, around sleeping objects counted down
/// before it (1, 3, 4), after it (7, 8) and on a second page (70, 130),
/// next to a Sim (2).
fn rollback_fixture(dialogs: usize, panels: bool) -> Lot {
    use sims_formats::behavior::{Behavior, Instruction};
    use sims_formats::saved_objects::{Frame, Interaction, Person, Slot};
    use sims_sim::Object;

    const GUID: u32 = 0x1111;
    const SIM_GUID: u32 = 0x2222;
    let mut def = [0i16; crate::DEFINITION_WORDS];
    def[9] = 4;
    def[14] = GUID as u16 as i16;
    def[15] = (GUID >> 16) as u16 as i16;
    let sims_call = |next: u8| Instruction {
        opcode: 1,
        on_true: next,
        on_false: 253,
        operands: [12, 0, 0, 0, 0, 0, 0, 0],
    };
    let dialog = |kind: u8, next: u8| Instruction {
        opcode: 36,
        on_true: next,
        on_false: next,
        operands: [0, 0, 0, 0, 0, kind, 0, 0],
    };
    let mut instructions = vec![sims_call(1)];
    if panels {
        // An inline special panel of kind 12 first.
        instructions.push(dialog(12, 2));
    }
    for _ in 0..dialogs {
        let next = u8::try_from(instructions.len() + 1).unwrap();
        instructions.push(dialog(1, next));
    }
    let after = u8::try_from(instructions.len()).unwrap();
    instructions.push(sims_call(after + 1));
    instructions.push(Instruction {
        opcode: 0,
        on_true: after + 1,
        on_false: 253,
        operands: [0; 8],
    });
    let mut library = crate::LibraryData::default();
    library.definitions.insert(128, def);
    library.definition_order.push(128);
    library.behaviors.insert(
        4096,
        Behavior {
            format: 0x8002,
            kind: 0,
            args: 0,
            locals: 0,
            revision: 0,
            instructions,
        },
    );
    // Object 9: a lot picker (special panel kind 13), then
    // sleep.
    library.behaviors.insert(
        4097,
        Behavior {
            format: 0x8002,
            kind: 0,
            args: 0,
            locals: 0,
            revision: 0,
            instructions: vec![
                dialog(13, 1),
                Instruction {
                    opcode: 0,
                    on_true: 1,
                    on_false: 253,
                    operands: [0; 8],
                },
            ],
        },
    );
    let library = crate::Library::from(library);
    let interaction = Interaction {
        join: 0,
        uid: 0,
        caller: 0,
        target: 0,
        icon: 0,
        table_index: 0,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    };
    let mut world = World::empty();
    world.size = 64;
    world.globals[3] = 2;
    world.order = vec![1, 2, 3, 4, 5, 7, 8, 70, 130];
    world.people = vec![2];
    world.types.insert(1, GUID);
    world.types.insert(2, SIM_GUID);
    for (id, countdown) in [
        (1, 400),
        (3, 200),
        (4, 900),
        (7, 100),
        (8, 600),
        (70, 300),
        (130, 800),
    ] {
        world.objects.insert(id, sleeper(id, countdown));
    }
    if panels {
        let mut picker = sleeper(9, 0);
        picker.guid = GUID;
        picker.registry_word = Some((1 << 16) | 0xffff);
        picker.stack.push(Frame {
            stack_object: 9,
            tree: 4097,
            node: 0,
            parameters: [1000, 0, 0, 0].into(),
            locals: Default::default(),
            primitive_state: 0,
            code_owner_type: 1,
        });
        world.objects.insert(9, picker);
        world.order.push(9);
    }
    world.objects.insert(
        5,
        Object {
            id: 5,
            guid: GUID,
            footprint: [0; 4],
            position: [10 << 4, 20 << 4, 0],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: vec![0; 72],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: vec![Frame {
                stack_object: 5,
                tree: 4096,
                node: 0,
                // The closing Sleep's tick count: object 5 is counted
                // down from then on as well.
                parameters: [1000, 0, 0, 0].into(),
                locals: Default::default(),
                primitive_state: 0,
                code_owner_type: 1,
            }],
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: vec![Slot {
                unknown: 0,
                object: 0,
            }],
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: None,
            registry_word: Some((1 << 16) | 0xffff),
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        },
    );
    world.objects.insert(
        2,
        Object {
            id: 2,
            guid: SIM_GUID,
            footprint: [0; 4],
            position: [0; 3],
            unknown_short: 0,
            attributes: Vec::new(),
            temps: [0; 8].into(),
            data: vec![0; 72],
            obsolete_word: 0,
            stack_capacity_bytes: 0,
            stack: Vec::new(),
            relationship_flag: -1,
            relationships: Vec::new(),
            slots: vec![Slot {
                unknown: 0,
                object: 0,
            }],
            dynamic_sprites: Vec::new(),
            multipart: None,
            portal: None,
            person: Some(Box::new(Person {
                animation_events: 0,
                engaged: 0,
                appearance: Default::default(),
                accessories: Vec::new(),
                animations: Default::default(),
                routing_state: 0,
                floats: [0.0; 9],
                previous_motives: [0.0; 16],
                motives: [0.0; 16],
                data: vec![0; 256],
                routing_frames: 0,
                active: interaction.clone(),
                last: interaction,
                queue: Vec::new(),
                object_uses: Vec::new(),
                motive_deltas: Vec::new(),
            })),
            registry_word: None,
            last_result: false,
            removal_skips_resets: false,
            selected: true,
        },
    );
    let mut l = lot(world, true, Frames::parse("none").unwrap());
    l.tuning = Some(tuning());
    l.program.labels_hold_no_token = true;
    l.program.libraries.insert(0, crate::Library::default());
    l.program.libraries.insert(1, library);
    l.program.semi_globals.insert(1, None);
    let cat = std::sync::Arc::make_mut(&mut l.catalog);
    cat.objects.push(sims_content::Object {
        guid: GUID,
        resource: 1,
        chunk: 128,
        kind: 4,
        master: 0,
    });
    cat.by_guid.insert(GUID, 0);
    cat.semi_globals.insert(1, None);
    l.fast = crate::program::ProgramFast::build(&l.program, &l.catalog);
    l.wait_for_answers();
    l.set_view_rotation(1);
    l.set_view_centre(Some([10, 12]));
    l
}
