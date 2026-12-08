//! The `sims-vm` side of [`crate::test_runner::inline`]: runs a test build's `#[test] fn`s,
//! each in a fresh lot.
//!
//! The lot is the `.test.toml` runner's ([`Lot`]): the test build's object file, an empty
//! `Global.iff`, and the synthetic test Sim's type. Every test gets a fresh world
//! ([`empty_world`]) with the object made by the VM's own factory (`Interpreter::create`,
//! which runs its Init and, for a multi-tile object, makes every tile). A test that takes
//! `sim` gets the test Sim as object 1 and runs on the Sim's thread with the object as its
//! stack object, over lot updates ([`real_turn`]); any other test runs as the object, as a
//! synchronous call (`Interpreter::run_tree`) under an instruction budget.

use super::*;
use crate::test_runner::inline::{DEFAULT_SIM_TURNS, InlineTestOptions, InlineTestOutcome};
use sims_antics::{CompiledTest, CompiledTestObject, TestExit};
use sims_formats::saved_objects::ObjectUse;
use sims_vm::TrapKind;

/// Person data word 33: the running action's priority.
const RUNNING_PRIORITY: usize = 33;
/// Object data word 62: the count of people using the object.
const USERS: usize = 62;

/// Builds the lot for `compiled` and runs each of its tests in a fresh world.
pub(in crate::test_runner) fn run_tests(
    slug: &str,
    compiled: &CompiledTestObject,
    options: &InlineTestOptions,
) -> Result<Vec<InlineTestOutcome>> {
    if compiled.tests.is_empty() {
        return Ok(Vec::new());
    }
    // The file the lot reads is the test build itself; `subject` names it for messages only.
    // `idle_main` lists the object's definitions (with its tiles) so a `sim` test can give a
    // Main that returned at once the idle loop ([`make_subject`]).
    let file = TestFile {
        subject: Source::Iff {
            path: std::path::PathBuf::from(format!("{slug}.iff")),
        },
        idle_main: true,
        also: Vec::new(),
        also_idle_main: BTreeSet::new(),
        stubs: Vec::new(),
        sim: None,
        room: false,
        subject_place: None,
        cases: Vec::new(),
    };
    let subject = ObjectFile {
        slug: slug.to_owned(),
        bytes: compiled.object.iff_bytes.clone(),
        guid: Some(compiled.object.guid),
        attr_names: BTreeMap::new(),
    };
    let lot = Lot::build_with_subject(&file, subject)?;
    Ok(compiled
        .tests
        .iter()
        .map(|test| {
            let ((run, mut assumptions), own_thread) = on_case_thread(|| {
                let mut assumptions = Vec::new();
                (run_one(&lot, test, options, &mut assumptions), assumptions)
            });
            if !own_thread {
                assumptions.push(format!(
                    "ran on the caller's stack: no thread with a {} GiB stack could be made",
                    CASE_STACK >> 30
                ));
            }
            let run = run.unwrap_or_else(|e| Run::stopped(format!("setup: {e}")));
            let passed = run.exit.is_some_and(|exit| test.passes(exit)) && run.stopped.is_none();
            let reason = (!passed).then(|| elide(failure_reason(test, &run)));
            InlineTestOutcome {
                name: test.name.clone(),
                bhav_id: test.bhav_id,
                should_panic: test.should_panic,
                returns_bool: test.returns_bool,
                needs_sim: test.needs_sim,
                passed,
                exit: run.exit,
                reason,
                steps: run.steps,
                turns: run.turns,
                assumptions,
            }
        })
        .collect())
}

/// How one test's run went.
struct Run {
    /// The exit its tree ended at, if it ended at one.
    exit: Option<TestExit>,
    /// The fault at the error exit (where it was taken), or why the VM stopped the run.
    fault: Option<String>,
    /// Why the run cannot be judged, whatever it ended at: setup failed, a dialog was left
    /// unanswered, the lot update stopped on something else, or it ran out of time.
    stopped: Option<String>,
    steps: usize,
    turns: u32,
}

impl Run {
    fn stopped(why: String) -> Self {
        Self {
            exit: None,
            fault: None,
            stopped: Some(why),
            steps: 0,
            turns: 0,
        }
    }
}

/// The line a failed test reports.
fn failure_reason(test: &CompiledTest, run: &Run) -> String {
    if let Some(why) = &run.stopped {
        return why.clone();
    }
    let at = run
        .fault
        .as_deref()
        .map(|f| format!(" ({f})"))
        .unwrap_or_default();
    match (run.exit, test.should_panic) {
        (Some(TestExit::True), true) => {
            "did not panic: the test returned normally (#[should_panic])".to_owned()
        }
        (Some(TestExit::False), true) => {
            "did not panic: the test returned false (#[should_panic])".to_owned()
        }
        (Some(TestExit::False), false) if test.returns_bool => "returned false".to_owned(),
        (Some(TestExit::False), false) => "ended at the false exit".to_owned(),
        (Some(TestExit::Error), false) => {
            format!("panicked: an assert!, assert_eq!, assert_ne!, panic!() or ? failed{at}")
        }
        // A passing exit; `stopped` is handled above.
        (Some(_), _) => "passed".to_owned(),
        (None, _) => format!("the VM stopped the test{at}"),
    }
}

fn run_one(
    lot: &Lot,
    test: &CompiledTest,
    options: &InlineTestOptions,
    assumptions: &mut Vec<String>,
) -> Result<Run> {
    let sim_state = test.needs_sim.then(SimState::default);
    let mut world = empty_world(sim_state.as_ref(), false)?;
    let sounds = RefCell::new(Vec::new());
    let ahead_sounds = RefCell::new(Vec::new());
    let interpreter = |stream, sink| {
        let mut vm = Interpreter::new(&lot.program, &lot.catalog, stream);
        vm.sounds = Some(sink);
        vm
    };
    let mut game = Game {
        lot: interpreter(Stream::Lot, &sounds),
        between: interpreter(Stream::Global, &sounds),
        ahead: interpreter(Stream::Lot, &ahead_sounds),
        tuning: tuning(),
        player: Answers::choices(&[]),
        kinds: Vec::new(),
        track_kinds: false,
        rooms: false,
    };
    let subject = make_subject(lot, &game.lot, &mut world, test.needs_sim, assumptions)
        .map_err(|e| e.with_context("creating the object"))?;
    game.settle(&mut world)
        .map_err(|why| Error::new(format!("making the object: {why}")))?;

    // The test's tree, as the object's code finds it: one the build reported and the lot
    // lacks is the runner's mistake, not the test's.
    let behavior = match lot.program.tree(lot.subject_resource, test.bhav_id) {
        sims_vm::Tree::Behavior(_, b) => b,
        _ => {
            return Err(Error::new(format!(
                "the test build has no tree {} for test '{}'",
                test.bhav_id, test.name
            )));
        }
    };

    if !test.needs_sim {
        return Ok(run_as_object(
            lot, &mut game, &mut world, subject, test, options,
        ));
    }

    // A `sim` test: the Sim's thread runs the test's tree alone, with the object as its stack
    // object, as an interaction's action runs on it; its turns are lot updates.
    let sim = SIM_ID;
    let (args, locals) = behavior
        .frame_dimensions()
        .map_err(|e| Error::new(format!("tree {} cannot be called: {e:?}", test.bhav_id)))?;
    // The type of the object made: for a multi-tile object the factory returns its lead
    // tile, whose GUID is the tile's own, not the master definition's.
    let made_guid = world.objects[&subject].guid;
    let owner_type = world
        .types
        .iter()
        .find(|(_, g)| **g == made_guid)
        .map(|(t, _)| *t)
        .ok_or_else(|| Error::new("the object's type is not registered"))?;
    world.frame_storage.remove(&sim);
    world.action_serial = world.action_serial.wrapping_add(1);
    let uid = world.action_serial;
    // Starting the action counts the Sim as a user of the object, at the depth of the
    // action's frame, as the VM does when a queued action starts (`count_use`): the count
    // goes back down, and the action ends, when that frame returns.
    let users = world
        .objects
        .get_mut(&subject)
        .and_then(|o| o.data.get_mut(USERS))
        .ok_or_else(|| Error::new("the object has no data word 62 (its users)"))?;
    *users = users.wrapping_add(1);
    let o = world
        .objects
        .get_mut(&sim)
        .expect("the test Sim is object 1");
    // The Sim runs the test as a player-picked action on the object (its running action, and
    // that action's priority in person word 33, as starting one sets them): a
    // `cancel_on_abort` loop leaves when that priority is zero, so a bare thread would read
    // every such loop as cancelled.
    let person = o.person.as_mut().expect("the test Sim is a person");
    person.active = SavedInteraction {
        join: 0,
        uid,
        caller: sim as i16,
        target: subject as i16,
        icon: subject as i16,
        table_index: 0,
        args: [0; 4],
        priority: sims_vm::orders::MENU_PRIORITY,
        action: test.bhav_id,
        attenuation: 0.0,
        flags: 0,
    };
    person.data[RUNNING_PRIORITY] = sims_vm::orders::MENU_PRIORITY as i16;
    person.object_uses = vec![ObjectUse {
        target: subject as i16,
        stack_depth: 1,
        unknown: 0,
    }];
    o.stack = vec![Frame {
        stack_object: subject as i16,
        tree: test.bhav_id,
        node: 0,
        parameters: vec![0; args].into(),
        locals: sims_formats::inline_words::InlineWords::from_elem(0, locals),
        primitive_state: 0,
        code_owner_type: owner_type as i16,
    }];
    o.set_countdown(-1);
    let ids = Ids {
        subject,
        sim: Some(sim),
    };
    // The Sim's first motive decay stops the run (`real_turn`), but the update that reaches
    // it runs the Sim's thread first, so a test may end on it: no turn past the decay runs.
    let turns = options.turns.min(DEFAULT_SIM_TURNS);
    for t in 1..=turns {
        let mut run = match real_turn(&mut game, &mut world, &ids, sim, t).1 {
            Step::Went => continue,
            Step::Returned(b) => Run {
                exit: Some(if b { TestExit::True } else { TestExit::False }),
                fault: None,
                stopped: None,
                steps: 0,
                turns: t,
            },
            Step::Fault {
                timed_out: true,
                message,
                ..
            } => Run {
                turns: t,
                ..Run::stopped(format!(
                    "timed out: the Sim's thread ran past the instruction limit of one turn \
                     ({message})"
                ))
            },
            Step::Fault {
                message,
                error_exit,
                ..
            } => Run {
                exit: error_exit.then_some(TestExit::Error),
                fault: Some(message),
                stopped: None,
                steps: 0,
                turns: t,
            },
            Step::Stopped(why) => Run {
                turns: t,
                ..Run::stopped(why)
            },
        };
        if run.stopped.is_none()
            && let Err(why) = game.settle(&mut world)
        {
            run.stopped = Some(why);
        }
        return Ok(run);
    }
    Ok(Run {
        turns,
        ..Run::stopped(if turns < options.turns {
            format!(
                "timed out: still running after {turns} turns (lot updates), the most a `sim` \
                 test runs before the Sim's first motive decay"
            )
        } else {
            format!("timed out: still running after {turns} turns (lot updates)")
        })
    })
}

/// Runs a test that does not take `sim` as a synchronous call on the object, as the game
/// runs a callback, and counts the instructions it ran.
fn run_as_object(
    lot: &Lot,
    game: &mut Game<'_>,
    world: &mut World,
    subject: u16,
    test: &CompiledTest,
    options: &InlineTestOptions,
) -> Run {
    let before = world.clone();
    let stack_obj = subject as i16;
    let result = game
        .lot
        .run_tree(world, subject, test.bhav_id, stack_obj, &[], options.budget);
    let exhausted = |r: &std::result::Result<bool, sims_vm::Fault>, budget: usize| {
        matches!(r, Err(f) if f.object == subject
            && matches!(f.trap.kind(), TrapKind::BudgetExhausted { budget: b } if *b == budget))
    };
    let mut run = if exhausted(&result, options.budget) {
        Run {
            steps: options.budget,
            ..Run::stopped(format!(
                "timed out: the instruction budget of {} ran out",
                options.budget
            ))
        }
    } else {
        // The instructions the call ran: the smallest budget it finishes within, found by
        // running it again on copies of the world from before the run (the VM is
        // deterministic, and a run cut short ran exactly the first instructions of the
        // whole run).
        let probe_sounds = RefCell::new(Vec::new());
        let mut probe = Interpreter::new(&lot.program, &lot.catalog, Stream::Lot);
        probe.sounds = Some(&probe_sounds);
        let cut = |budget: usize| {
            let r = probe.run_tree(
                &mut before.clone(),
                subject,
                test.bhav_id,
                stack_obj,
                &[],
                budget,
            );
            exhausted(&r, budget)
        };
        let steps = fewest_steps(options.budget, cut);
        match result {
            Ok(b) => Run {
                exit: Some(if b { TestExit::True } else { TestExit::False }),
                fault: None,
                stopped: None,
                steps,
                turns: 0,
            },
            Err(f) => Run {
                exit: is_error_exit(&f, subject).then_some(TestExit::Error),
                fault: Some(f.to_string()),
                stopped: None,
                steps,
                turns: 0,
            },
        }
    };
    if run.stopped.is_none()
        && let Err(why) = game.settle(world)
    {
        run.stopped = Some(why);
    }
    run
}

/// The smallest budget in `0..=most` that `cut` says a run finishes within, given that it
/// finishes within `most`: `cut(b)` is whether a run with budget `b` ran out of it, which
/// holds for every budget below the run's length and for none from it. A run that ran no
/// instruction (it could not push its first frame, say) finishes within 0.
pub(super) fn fewest_steps(most: usize, mut cut: impl FnMut(usize) -> bool) -> usize {
    if !cut(0) {
        return 0;
    }
    // Doubling to a budget it finishes within, then halving the gap.
    let mut short = 0; // a budget it runs out of (0: none tried)
    let mut enough = 1;
    while enough < most && cut(enough) {
        short = enough;
        enough = (enough * 2).min(most);
    }
    while enough - short > 1 {
        let mid = short + (enough - short) / 2;
        if cut(mid) {
            short = mid;
        } else {
            enough = mid;
        }
    }
    enough
}

/// Makes the object under test with the VM's factory. For a `sim` test, whose lot updates
/// tick the object too, a definition of it (or of its tiles) whose Main returned on its
/// first turn gets the idle loop as its thread, as `[subject] idle_main` does, noted in
/// `assumptions`: the lot update would otherwise stop on an object with no thread to run.
fn make_subject(
    lot: &Lot,
    vm: &Interpreter<'_>,
    world: &mut World,
    ticked: bool,
    assumptions: &mut Vec<String>,
) -> Result<u16> {
    let before: BTreeSet<u16> = world.objects.keys().copied().collect();
    let id = vm
        .create(world, lot.subject_guid)
        .map_err(|f| Error::new(format!("faulted: {f}")))?;
    if ticked {
        let returned: Vec<(u16, (usize, u16))> = world
            .objects
            .iter()
            .filter(|(id, o)| !before.contains(id) && o.stack.is_empty())
            .filter_map(|(&id, o)| {
                let def = lot.catalog.object(o.guid)?;
                let key = (def.resource, def.chunk);
                lot.idle_defs.contains_key(&key).then_some((id, key))
            })
            .collect();
        if !returned.is_empty() {
            case::replace_returned_mains(lot, world, &returned, assumptions)?;
        }
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::fewest_steps;

    #[test]
    fn fewest_steps_finds_the_run_length() {
        for most in [1, 2, 3, 7, 100, 100_000] {
            for len in 0..=most.min(300) {
                let mut probes = 0;
                let got = fewest_steps(most, |b| {
                    probes += 1;
                    b < len
                });
                assert_eq!(got, len, "most {most}, len {len}");
                assert!(probes <= 2 * (usize::BITS as usize), "{probes} probes");
            }
        }
        assert_eq!(fewest_steps(100_000, |b| b < 99_999), 99_999);
        assert_eq!(fewest_steps(100_000, |b| b < 100_000), 100_000);
    }
}
