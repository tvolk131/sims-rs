//! Lot updates and turns: the game loop a run steps, and object IDs.

use super::*;

impl Game<'_> {
    /// Shows the dialogs made and not shown yet, as the end of the next lot update would
    /// (`Interpreter::end_of_update`, as after a partial pass, so the queued removals stay
    /// queued): for a run that ends between updates, or where an update stopped.
    pub(super) fn settle(&mut self, world: &mut World) -> std::result::Result<(), String> {
        let pending = new_dialog_kinds(world);
        if pending.is_empty() {
            return Ok(());
        }
        self.kinds.extend(&pending);
        let mut update = Update::default();
        self.between
            .end_of_update(world, true, &mut self.player, &mut update)
            .map_err(|e| update_stopped(&e))
    }

    /// One lot update.
    fn update(&mut self, world: &mut World) -> (Update, std::result::Result<(), TickError>) {
        // A dialog that only informs is made, shown and done within one update, leaving no
        // record: the look-ahead runs the update's scheduler pass on a copy to see what the
        // end of the update will show.
        let ahead = self.track_kinds.then(|| {
            let mut copy = world.clone();
            let _ = self
                .ahead
                .scheduler_pass(&mut copy, &self.tuning, &mut Update::default());
            new_dialog_kinds(&copy)
        });
        let (update, mut result) =
            self.lot
                .lot_update_kept(world, &self.tuning, &mut self.player, None);
        if result.is_ok()
            && self.rooms
            && let Err(f) = self.lot.update_pending_rooms(world)
        {
            result = Err(TickError::Unsupported(format!(
                "the room update after the lot update faulted: {f}"
            )));
        }
        if result.is_ok()
            && let Some(kinds) = ahead
        {
            let shown = update.answered.len() + update.special_panels_answered.len();
            if shown != kinds.len() {
                let why = format!(
                    "the runner's look-ahead saw {} dialog(s) for the update to show, and it \
                     showed {shown}; their kinds are not known",
                    kinds.len()
                );
                return (update, Err(TickError::Unsupported(why)));
            }
            self.kinds.extend(kinds);
        }
        (update, result)
    }
}

/// One turn of `thread` as an object's tick runs it (`Interpreter::turn`, under the tick's
/// limit), an instruction at a time so `after_step` can look at the world after each one.
pub(super) fn turn(
    vm: &Interpreter<'_>,
    world: &mut World,
    thread: u16,
    mut after_step: impl FnMut(&World),
) {
    for _ in 0..TICK_BUDGET {
        let status = vm.step(world, thread);
        after_step(world);
        if !matches!(status, Ok(Status::Running)) {
            return;
        }
    }
}

/// How a turn's lot update went for the thread a run follows.
pub(super) enum Step {
    /// The update ran to its end, and the thread's object is still on the lot.
    Went,
    /// The thread returned from its outermost frame with this result. The update stops
    /// there: it is error 0x3e9 in the original, whose handling `sims-vm` does not port.
    Returned(bool),
    /// The thread faulted, or its object left the lot. `error_exit`: the fault is the
    /// thread's own explicit error branch (253, [`is_error_exit`]), which an inline
    /// `#[should_panic]` test expects. `timed_out`: the thread ran past the instruction limit
    /// of one turn.
    Fault {
        message: String,
        error_exit: bool,
        timed_out: bool,
    },
    /// The case fails, whatever it expects.
    Stopped(String),
}

/// Why a lot update (or the end of one) stopped, in the spec's terms where it is a dialog:
/// its kind (by the answers it offers) and its buttons (a status less 1).
fn update_stopped(e: &TickError) -> String {
    let TickError::Unanswered { shown, given } = e else {
        return format!("the lot update stopped: {e}");
    };
    let kind = match (shown.text_entry, shown.answers.len()) {
        (true, _) => "text",
        (false, 1) => "ok",
        (false, 2) => "yes_no",
        _ => "yes_no_cancel",
    };
    let buttons = shown
        .answers
        .iter()
        .map(|a| a.saturating_sub(1).to_string())
        .collect::<Vec<_>>()
        .join(", ");
    match given {
        None => format!(
            "dialogs: a {kind} dialog of object {} waits for an answer (button(s) {buttons}), \
             and `answers` has none left",
            shown.object
        ),
        Some(a) => format!(
            "dialogs: a {kind} dialog of object {} offers button(s) {buttons}; the game refuses \
             answer {}",
            shown.object,
            a.saturating_sub(1)
        ),
    }
}

/// The original's error for a thread that returns from its outermost frame.
const RETURNED: u16 = 0x3e9;
/// The original's error for a thread that runs past the instruction limit of one turn.
const TURN_LIMIT: u16 = 0x44d;
/// One turn: one lot update, and what it did to `thread`.
pub(super) fn real_turn(
    game: &mut Game<'_>,
    world: &mut World,
    ids: &Ids,
    thread: u16,
    t: u32,
) -> (Update, Step) {
    // The tick at which the Sim's person tick last reached its motive decay.
    let last_decay = |world: &World| {
        let sim = ids.sim?;
        Some(world.person_ticks.get(&sim).map_or(0, |p| p.last_decay))
    };
    let before = last_decay(world);
    // The objects with no thread to run before the update: one whose Main returns during the
    // update is not among them.
    let idle_before: BTreeSet<u16> = world
        .objects
        .iter()
        .filter(|(_, o)| o.stack.is_empty())
        .map(|(id, _)| *id)
        .collect();
    let (update, result) = game.update(world);
    // Any decay point stops the run, whatever person word 29 and data word 34 (which keep
    // the motives from decaying) were before the update: the person tick reads them after
    // the Sim's own turn in the same tick (`sims-vm`'s `tick_person`), so a script can open
    // them just before the decay.
    if before != last_decay(world) {
        let why = format!(
            "turn {t}: the Sim's person tick reached its motive decay (every 60 ticks); the \
             runner's lot has no global tuning (motive rates and mood curves), so its motives \
             are not the game's from here, whether or not they decayed (give the case at most \
             60 turns)"
        );
        return (update, Step::Stopped(why));
    }
    let step = match result {
        Ok(()) if world.objects.contains_key(&thread) => Step::Went,
        Ok(()) => Step::Fault {
            message: format!(
                "{} left the lot at the end of turn {t} (the lot update removes the objects \
                 queued for removal), before its tree returned",
                ids.who(thread)
            ),
            error_exit: false,
            timed_out: false,
        },
        Err(TickError::Fault(f)) if f.object == thread => match world.objects.get(&thread) {
            Some(o) if o.stack.is_empty() && f.trap.code() == Some(RETURNED) => {
                Step::Returned(o.last_result)
            }
            _ => Step::Fault {
                message: f.to_string(),
                error_exit: is_error_exit(&f, thread),
                timed_out: f.trap.code() == Some(TURN_LIMIT)
                    || matches!(f.trap.kind(), sims_vm::TrapKind::BudgetExhausted { .. }),
            },
        },
        // Another object's Main returned during this update.
        Err(TickError::Fault(f))
            if f.trap.code() == Some(RETURNED)
                && !idle_before.contains(&f.object)
                && world
                    .objects
                    .get(&f.object)
                    .is_some_and(|o| o.stack.is_empty()) =>
        {
            Step::Stopped(format!(
                "turn {t}: the lot update stopped on {}, whose Main returned on this turn ({f}); \
                 live play resets the object and parks it after a second error, which the \
                 runner does not model; give it a Main that does not return",
                ids.who(f.object)
            ))
        }
        // An object with no thread to run: its Main returned on its first turn, when it was
        // created.
        Err(TickError::Fault(f))
            if world
                .objects
                .get(&f.object)
                .is_some_and(|o| o.stack.is_empty()) =>
        {
            Step::Stopped(format!(
                "turn {t}: the lot update stopped on {}, which has no thread to run: its Main \
                 returned on its first turn, when it was created, so its tick faults ({f}); \
                 live play resets the object and parks it after a second error, which the \
                 runner does not model; give it a Main that does not return{}",
                ids.who(f.object),
                if f.object == ids.subject {
                    " (or set `idle_main = true` under [subject] to run the case with an idle \
                     loop in its place, an assumption the run reports)"
                } else {
                    ""
                }
            ))
        }
        Err(TickError::Fault(f)) => Step::Stopped(format!(
            "turn {t}: the lot update stopped on a fault of {}, which the run does not \
             follow: {f}",
            ids.who(f.object)
        )),
        Err(e) => Step::Stopped(format!("turn {t}: {}", update_stopped(&e))),
    };
    (update, step)
}

/// Whether `fault` is `thread`'s own explicit error branch (node 253): a bare
/// [`sims_vm::TrapKind::ErrorBranch`] raised on `thread`, in any frame of its stack, as an
/// `assert!`, `assert_eq!`, `assert_ne!`, `panic!()` or a failed `?` takes it. A fault that only
/// holds an error branch (another object's check tree or Init that the thread's code started,
/// [`sims_vm::TrapKind::CheckTree`] / [`sims_vm::TrapKind::Within`]) is not: that work failed,
/// not the thread's own code.
pub(super) fn is_error_exit(fault: &sims_vm::Fault, thread: u16) -> bool {
    fault.object == thread && matches!(fault.trap.kind(), sims_vm::TrapKind::ErrorBranch)
}

/// The stack object `thread`'s outermost frame, running `tree`, returned with. A popped
/// frame's block stays in the frame storage (`sims_sim::FrameStorage`), written from the
/// frame as it was when it returned, after its last instruction (`sims-vm`'s `pop_frame`);
/// its header holds the tree (word 0) and the stack object (word 2). A threaded run starts
/// with no frame storage, so the outermost frame's block is at word 0.
pub(super) fn returned_stack_obj(
    world: &World,
    thread: u16,
    tree: u16,
) -> std::result::Result<i16, String> {
    let words = world
        .frame_storage
        .get(&thread)
        .map_or(&[][..], |s| &s.words[..]);
    match (words.first(), words.get(2)) {
        (Some(Some(t)), Some(Some(stack_obj))) if (*t as u16) & !Frame::TREE_FLAG == tree => {
            Ok(*stack_obj)
        }
        _ => Err("the returned frame could not be read from the frame storage".to_owned()),
    }
}

/// Whether the Sim has motive changes over time pending, which its person tick applies.
pub(super) fn motive_changes_pending(world: &World, sim: Option<u16>) -> bool {
    sim.and_then(|s| world.objects.get(&s))
        .and_then(|o| o.person.as_ref())
        .is_some_and(|p| !p.motive_deltas.is_empty())
}

/// `observed` once the dialogs made and not shown yet are shown ([`Game::settle`]), for a
/// run that ends between updates or where an update stopped.
pub(super) fn settled(game: &mut Game<'_>, world: &mut World, observed: Observed) -> Observed {
    match game.settle(world) {
        Ok(()) => observed,
        Err(why) => Observed::stopped(why, observed.turns),
    }
}

impl Ids {
    pub(super) fn resolve(&self, r: ObjRef) -> Result<i16> {
        Ok(match r {
            ObjRef::Object => self.subject as i16,
            ObjRef::Sim => {
                self.sim
                    .ok_or_else(|| Error::new("there is no Sim on the lot"))? as i16
            }
            ObjRef::None => 0,
            ObjRef::Id(id) => id,
        })
    }

    pub(super) fn name(&self, id: i16) -> String {
        if id == self.subject as i16 {
            "object".to_owned()
        } else if self.sim.is_some_and(|s| s as i16 == id) {
            "sim".to_owned()
        } else if id == 0 {
            "none".to_owned()
        } else {
            id.to_string()
        }
    }

    /// An object, for messages.
    pub(super) fn who(&self, id: u16) -> String {
        if id == self.subject {
            format!("the subject (object {id})")
        } else if self.sim == Some(id) {
            format!("the Sim (object {id})")
        } else {
            format!("object {id}")
        }
    }
}
