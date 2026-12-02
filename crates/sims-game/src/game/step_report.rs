//! What a step reports: the errors play mode caught, and the speed after a tick.

use super::*;

/// The errors play mode caught.
#[derive(Debug, Default)]
pub(super) struct Errors {
    /// One line each for the first [`LOGGED`] different errors, then one
    /// saying more came. An error that differs from one listed only in
    /// its tick is counted, not listed again.
    pub(super) lines: Vec<String>,
    /// The different errors seen, without their ticks, the first
    /// [`SEEN`].
    pub(super) seen: BTreeSet<String>,
    /// How many were caught, listed or not.
    pub(super) count: u64,
    /// The last new error and the tick count after the step that caught
    /// it. Repeats are not shown again.
    last: Option<(u32, String)>,
}

impl Errors {
    pub(super) fn push(&mut self, at: u32, line: String) {
        self.count += 1;
        // A line starts with its tick: "tick 95647, object 5: ...".
        let what = line
            .strip_prefix("tick ")
            .and_then(|rest| rest.split_once(", "))
            .map_or(line.as_str(), |(_, what)| what);
        // Once SEEN different errors are remembered, a new one cannot be
        // told from its repeats, so it is only counted.
        if self.seen.contains(what) || self.seen.len() >= SEEN {
            return;
        }
        self.seen.insert(what.to_owned());
        if self.lines.len() < LOGGED {
            self.lines.push(line.clone());
        } else if self.lines.len() == LOGGED {
            self.lines
                .push("further errors are counted, not listed".into());
        }
        self.last = Some((at, line));
    }

    /// The line across the top at tick count `now`: the last error, for
    /// [`SHOWN_TICKS`] after it was caught.
    pub(super) fn recent(&self, now: u32) -> Option<String> {
        let (at, line) = self.last.as_ref()?;
        if now.saturating_sub(*at) >= SHOWN_TICKS {
            return None;
        }
        let count = match self.count {
            1 => String::new(),
            n => format!(" ({n} so far)"),
        };
        Some(format!("Error caught{count}: {line}"))
    }
}

/// The lines for the caught errors of the step that runs the lot's tick
/// `tick` ([`Lot::ticks`]), in the order they happened: the frame drawn
/// before the lot's first tick, the objects' errors in the tick, then the
/// frame drawn after it. A frame's line says which of the two it was,
/// and not the tick: an object's line starts with the clock's tick count,
/// which is another count, and the error log takes the same failure at
/// later ticks for a repeat ([`Errors::push`]).
pub(super) fn in_order(tick: u32, errors: &[ScriptError], frames: &[SkippedFrame]) -> Vec<String> {
    let frame = |frame: &SkippedFrame| match frame.after {
        0 => format!(
            "the frame before the first tick was skipped: {}",
            frame.error
        ),
        _ => format!("the frame after the tick was skipped: {}", frame.error),
    };
    let before = frames.iter().filter(|frame| frame.after < tick);
    let after = frames.iter().filter(|frame| frame.after >= tick);
    before
        .map(frame)
        .chain(errors.iter().map(describe))
        .chain(after.map(frame))
        .collect()
}

/// One line for an error play mode caught: when, what failed, and what
/// was done about it.
pub(super) fn describe(error: &ScriptError) -> String {
    let place = if error.in_thread {
        ""
    } else {
        " outside its thread"
    };
    let then = error
        .then
        .as_ref()
        .map(|then| format!("; then, outside its thread, {then}"))
        .unwrap_or_default();
    let recovery = match &error.recovery {
        Recovery::Reset => "it was reset".to_string(),
        Recovery::Restarted(fault) => {
            format!("its reset failed ({fault}), so its thread restarted at Main")
        }
        Recovery::Parked(None) => "it failed again after a reset, so it stops".to_string(),
        Recovery::Parked(Some(fault)) => {
            format!("restarting its thread failed ({fault}), so it stops")
        }
    };
    format!(
        "tick {}, object {}{place}: {}{then}; {recovery}",
        error.tick, error.object, error.fault
    )
}

/// Syncs the panel's speed and restarts the time owed when a tick changes
/// the simulation's speed or return speed (such as Special Effect resetting
/// to normal, `0x4f684c` → `0x46d697`, or `World::idle_speed` clearing
/// global 18 when someone wakes during manual stepping, `0x46d7db` →
/// `0x46d697`). Returns whether either changed.
pub(super) fn sync_speed_after_step(
    pace: &mut Pace,
    speed_before: (i16, i16),
    world: &sims_sim::World,
) -> bool {
    if (world.speed(), world.return_speed()) == speed_before {
        return false;
    }
    if let Some(speed) = pace::shown(world) {
        pace.speed = speed;
    }
    pace.restart();
    true
}
