//! Running a tree or an interaction and following it to its end.

use super::*;

pub(super) fn run_tree(
    lot: &Lot,
    game: &mut Game<'_>,
    world: &mut World,
    case: &TestCase,
    ids: &Ids,
) -> Result<Observed> {
    let (tree, default_me) = match &case.target {
        Target::Tree(r) => (lot.tree(r)?, Actor::Object),
        Target::Guard(name) => {
            let (_, test, _) = lot.interaction(name)?;
            if test == 0 {
                return Err(Error::new(format!(
                    "interaction \"{name}\" has no check tree"
                )));
            }
            (test, Actor::Sim)
        }
        Target::Action(name) => (lot.interaction(name)?.2, Actor::Sim),
        Target::Interaction(_) => unreachable!("run_interaction"),
    };
    let me = match case.me {
        Some(a) => a,
        None if ids.sim.is_some() => default_me,
        None => Actor::Object,
    };
    let thread = match me {
        Actor::Object => ids.subject,
        Actor::Sim => ids
            .sim
            .ok_or_else(|| Error::new("me = \"sim\" needs a Sim"))?,
    };
    let stack_obj = ids.resolve(case.stack_obj.unwrap_or(ObjRef::Object))?;

    // The tree, as the subject's code finds it, whichever way it runs: a tree that is not
    // there is a mistake in the spec, not a fault of the code under test.
    let behavior = match lot.program.tree(lot.subject_resource, tree) {
        sims_vm::Tree::Behavior(_, b) => b,
        sims_vm::Tree::Primitive(id) => {
            return Err(Error::new(format!("tree {id} is a primitive, not a BHAV")));
        }
        sims_vm::Tree::Missing => {
            return Err(Error::new(format!("the subject's code has no tree {tree}")));
        }
    };

    // A synchronous call: the subject runs its own tree as the game runs a callback.
    if me == Actor::Object && case.turns.is_none() {
        if case.expect.stack_obj.is_some() {
            return Err(Error::new(
                "expect.stack_obj needs the tree to run as a thread (set `turns` or me = \"sim\")",
            ));
        }
        let result = game
            .lot
            .run_tree(world, thread, tree, stack_obj, &case.params, case.budget);
        let mut observed = match result {
            Ok(b) => Observed::new(if b { Outcome::True } else { Outcome::False }, 0),
            Err(f) => Observed::fault(f.to_string(), 0),
        };
        observed.motive_changes = motive_changes_pending(world, ids.sim);
        return Ok(settled(game, world, observed));
    }

    // A thread: its turns are lot updates, which run every object's turn under the game's
    // own limit.
    if case.budget != DEFAULT_BUDGET {
        return Err(Error::new(format!(
            "budget: a threaded run's turns are lot updates, whose limit is the game's \
             ({TICK_BUDGET} instructions a turn); budget is for synchronous calls"
        )));
    }
    // The tree is the only frame on `thread`'s stack, with the subject's code, sized as a
    // call to it is (`Behavior::frame_dimensions`).
    if behavior.kind == 4 {
        return Err(Error::new(format!(
            "tree {tree} is indexed (kind 4); run it as a synchronous call (me = \"object\", \
             no `turns`)"
        )));
    }
    let (args, locals) = behavior
        .frame_dimensions()
        .map_err(|e| Error::new(format!("tree {tree} cannot be called: {e:?}")))?;
    let owner_type = world
        .types
        .iter()
        .find(|(_, g)| **g == world.objects[&ids.subject].guid)
        .map(|(t, _)| *t)
        .ok_or_else(|| Error::new("the subject's type is not registered"))?;
    // The VM refuses this before it sizes the frame (`call_as`); so does a thread.
    if case.params.len() > MAX_ENTRY_ARGS {
        return Ok(Observed::fault(
            format!("entry arguments exceed the native limit of {MAX_ENTRY_ARGS}"),
            0,
        ));
    }
    let mut parameters = case.params.clone();
    parameters.resize(args, 0);
    world.frame_storage.remove(&thread);
    let o = world.objects.get_mut(&thread).expect("thread exists");
    o.stack = vec![Frame {
        stack_object: stack_obj,
        tree,
        node: 0,
        parameters: parameters.into(),
        locals: sims_formats::inline_words::InlineWords::from_elem(0, locals),
        primitive_state: 0,
        code_owner_type: owner_type as i16,
    }];
    // A countdown the replaced thread's Sleep left goes with that thread: kept, it would end
    // the tree's first Sleep at once (a countdown of 0 is a finished one). -1 is no countdown,
    // as the factory leaves a new object (`sims-vm`'s `reset`).
    o.set_countdown(-1);

    let max_turns = case.turns.unwrap_or(1);
    for t in 1..=max_turns {
        let observed = match real_turn(game, world, ids, thread, t).1 {
            Step::Went => continue,
            Step::Returned(b) => Observed {
                stack_obj: returned_stack_obj(world, thread, tree),
                ..Observed::new(if b { Outcome::True } else { Outcome::False }, t)
            },
            Step::Fault { message, .. } => Observed::fault(message, t),
            Step::Stopped(why) => return Ok(Observed::stopped(why, t)),
        };
        // The update stopped where the thread returned or faulted, before its end showed
        // the dialogs made in it.
        return Ok(settled(game, world, observed));
    }
    let note = match case.turns {
        None => "the tree yielded; a synchronous run must finish in one turn (set `turns` to \
                 let it run longer)"
            .to_owned(),
        Some(n) => format!("still running after {n} turns"),
    };
    Ok(Observed {
        note: Some(note),
        ..Observed::new(Outcome::Yield, max_turns)
    })
}

impl Progress {
    fn note(&mut self, world: &World, sim: u16, uid: i32) {
        let Some(p) = world.objects.get(&sim).and_then(|o| o.person.as_ref()) else {
            return;
        };
        if p.active.uid == uid {
            self.started = true;
        } else if self.started || p.last.uid == uid {
            self.started = true;
            self.finished = true;
        }
    }
}

pub(super) fn run_interaction(
    lot: &Lot,
    game: &mut Game<'_>,
    world: &mut World,
    case: &TestCase,
    ids: &Ids,
    name: &str,
) -> Result<(Observed, Option<i32>)> {
    let sim = ids
        .sim
        .ok_or_else(|| Error::new("an interaction needs a Sim"))?;
    // An outcome decided before the first turn: no person tick runs after it.
    let before_turns = |world: &World, observed: Observed| Observed {
        motive_changes: motive_changes_pending(world, Some(sim)),
        ..observed
    };
    let unavailable = |why: String| Observed {
        note: Some(why),
        ..Observed::new(Outcome::Unavailable, 0)
    };
    // Listing runs the entries' check trees, which may make dialogs: every outcome is
    // reported once they are shown, so a refusing check cannot hide one.
    let entries = match game.between.pie_menu(world, sim, ids.subject) {
        Ok(e) => e,
        Err(f) => {
            // A name the subject's menu cannot have is a mistake in the spec, whatever the
            // listing did.
            if !lot.menu_names_interaction(name) {
                lot.interaction(name)
                    .map_err(|e| Error::new(format!("{e}; listing the pie menu faulted: {f}")))?;
            }
            let o = before_turns(world, Observed::fault(f.to_string(), 0));
            return Ok((settled(game, world, o), None));
        }
    };
    // An entry is selected by the name the menu shows (`Lot::displayed_name`). Its target is
    // the entry's own: a multi-tile object's menu may offer another tile's entry.
    let shown: Vec<Option<String>> = entries
        .iter()
        .map(|e| lot.displayed_name(world, e))
        .collect();
    let statics: Vec<Option<String>> = entries
        .iter()
        .map(|e| lot.menu_name(world, e.action.target, e.action.table_index))
        .collect();
    let mut offered: Vec<_> = entries
        .into_iter()
        .zip(&shown)
        .filter(|(_, n)| n.as_deref() == Some(name))
        .map(|(e, _)| e)
        .collect();
    let entry = match offered.len() {
        0 => {
            if !lot.menu_names_interaction(name) {
                let listed: Vec<String> =
                    shown.iter().flatten().map(|n| format!("\"{n}\"")).collect();
                // Its error lists the names the subject's table has.
                lot.interaction(name).map_err(|e| {
                    Error::new(format!("{e}; its pie menu shows: {}", listed.join(", ")))
                })?;
            }
            // An entry whose table names it `name` but that the menu shows by another name
            // (one its check gave it, or a debug entry's "*").
            let renamed = shown.iter().zip(&statics).find_map(|(shown, table)| {
                (table.as_deref() == Some(name))
                    .then_some(shown.as_deref())
                    .flatten()
                    .filter(|n| *n != name)
            });
            let why = match renamed {
                Some(n) => format!(
                    "the pie menu does not offer \"{name}\"; it shows that entry as \"{n}\""
                ),
                None => format!("the pie menu does not offer \"{name}\""),
            };
            let o = before_turns(world, unavailable(why));
            return Ok((settled(game, world, o), None));
        }
        1 => offered.remove(0),
        n => {
            let targets: Vec<String> = offered.iter().map(|e| ids.name(e.action.target)).collect();
            return Err(Error::new(format!(
                "the pie menu offers \"{name}\" {n} times (on {}); the runner cannot tell \
                 which to pick",
                targets.join(", ")
            )));
        }
    };
    // Whether the entry runs at once is the target table's flag, as `pick` reads it. An
    // at-once action that queues a successor hands `pick` the successor's number (the
    // successor is copied over the running action, 0x45d5a5), so the number alone cannot
    // tell the selection from what it queued.
    let at_once = lot
        .runs_at_once(world, entry.action.target, entry.action.table_index)
        .ok_or_else(|| {
            Error::new(format!(
                "\"{name}\": the target's table has no entry with menu number {}",
                entry.action.table_index
            ))
        })?;
    // Choosing an entry checks it again first (`sims-game`: 0x5eb433 -> 0x48df28), and the
    // action is picked as that check left it.
    let action = match game.between.highlight(world, sim, entry.action) {
        Ok(a) => a,
        // The game checks the selection on a copy of the lot, drops the copy when the check
        // fails, and still picks the entry as the menu listed it (`sims-vm`'s
        // `Lot::highlight`, `sims-game`'s `check_entry`); the original's handling of the
        // error is not known. The runner follows neither.
        Err(f) => {
            let why = format!(
                "\"{name}\": the check run when the entry is selected (0x48df28) faulted ({f}); \
                 the game drops what that check did and picks the entry as listed, which the \
                 runner does not follow"
            );
            return Ok((Observed::stopped(why, 0), None));
        }
    };
    let uid = match game.between.pick(world, sim, action) {
        Ok(Some(uid)) => uid,
        Ok(None) => {
            let o = before_turns(
                world,
                unavailable(format!("the Sim's queue did not take \"{name}\"")),
            );
            return Ok((settled(game, world, o), None));
        }
        Err(f) => {
            let o = before_turns(world, Observed::fault(f.to_string(), 0));
            return Ok((settled(game, world, o), None));
        }
    };
    // An at-once entry ran inside the pick and is done: what it queued stays queued (and
    // is listed by `queue`), and no turn runs it.
    if at_once {
        let o = before_turns(world, Observed::new(Outcome::Ok, 0));
        return Ok((settled(game, world, o), None));
    }
    let mut progress = Progress::default();
    progress.note(world, sim, uid);
    let queued = |world: &World| {
        world.objects[&sim]
            .person
            .as_ref()
            .is_some_and(|p| p.queue.iter().any(|a| a.uid == uid))
    };
    if !queued(world) && !progress.started {
        return Ok((
            Observed::stopped(
                format!(
                    "\"{name}\": sims-vm's pick returned action {uid} for an entry that does \
                     not run at once, and the Sim's queue does not hold it"
                ),
                0,
            ),
            Some(uid),
        ));
    }

    let max_turns = case.turns.unwrap_or(DEFAULT_INTERACTION_TURNS);
    for t in 1..=max_turns {
        // The Sim has the lowest ID, so the update's pass ticks it first: the look-ahead runs
        // its turn on a copy an instruction at a time, to see an action that starts and
        // finishes within the turn.
        let mut ahead = progress.clone();
        let mut copy = world.clone();
        turn(&game.ahead, &mut copy, sim, |w| ahead.note(w, sim, uid));
        let (update, step) = real_turn(game, world, ids, sim, t);
        if update.ticked.first() == Some(&sim) {
            progress = ahead;
        } else if update.ticked.contains(&sim) {
            let why = format!(
                "turn {t}: the lot update ticked another object before the Sim; the runner \
                 cannot follow its action within the turn"
            );
            return Ok((Observed::stopped(why, t), Some(uid)));
        }
        match step {
            Step::Went => {}
            Step::Returned(_) => {
                let o = Observed::fault("the test Sim's main loop returned".to_owned(), t);
                return Ok((settled(game, world, o), Some(uid)));
            }
            Step::Fault { message, .. } => {
                return Ok((settled(game, world, Observed::fault(message, t)), Some(uid)));
            }
            Step::Stopped(why) => return Ok((Observed::stopped(why, t), Some(uid))),
        }
        progress.note(world, sim, uid);
        if progress.finished {
            return Ok((Observed::new(Outcome::Ok, t), Some(uid)));
        }
        if !progress.started && !queued(world) {
            return Ok((
                Observed {
                    note: Some(format!(
                        "the Sim dropped \"{name}\" from its queue without starting it"
                    )),
                    ..Observed::new(Outcome::Unavailable, t)
                },
                Some(uid),
            ));
        }
    }
    // An action the Sim never started is not running: `yield` is only for one that started.
    let (outcome, note) = if progress.started {
        (
            Outcome::Yield,
            format!("\"{name}\" was still running after {max_turns} turns"),
        )
    } else {
        (
            Outcome::Unavailable,
            format!(
                "the Sim never started \"{name}\" in {max_turns} turns (it is still queued; a \
                 Sim whose person.priority is not 0 is busy)"
            ),
        )
    };
    Ok((
        Observed {
            note: Some(note),
            ..Observed::new(outcome, max_turns)
        },
        Some(uid),
    ))
}
