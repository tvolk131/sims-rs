//! Redraw and tick pacing: the event loop's budgets, the redraw pacer, the wake clock and the
//! title throttle.

use super::*;

/// Splash animation and worker-completion poll interval while `StartupLoading`
/// is on screen (~60 FPS). Once startup completes, `about_to_wait` uses exact
/// next-event deadlines (`ControlFlow::Wait` / `ControlFlow::WaitUntil`).
pub(super) const STARTUP_POLL: Duration = Duration::from_millis(16);

/// Wall-clock simulation budget per event-loop wake. Keeps Ultra/Idle speeds
/// responsive on the UI thread instead of running a full catch-up burst before
/// yielding to draw a frame.
pub(super) const SIM_BUDGET: Duration = Duration::from_millis(8);

/// Minimum interval between window title bar updates while running steadily,
/// avoiding per-frame AppKit/WM `set_title` IPC churn at Fast/Ultra speed.
pub(super) const TITLE_INTERVAL: Duration = Duration::from_millis(250);

/// Target redraw interval for passive simulation-only updates (60 FPS).
pub(super) const PASSIVE_FPS_INTERVAL: Duration = Duration::from_nanos(16_666_667);

/// Fallback monitor refresh rate (60 Hz in millihertz) when winit reports none.
const FALLBACK_REFRESH_MILLIHERTZ: u32 = 60_000;

/// Minimum sane monitor refresh rate accepted from the OS (10 Hz).
const MIN_REFRESH_MILLIHERTZ: u32 = 10_000;

/// Maximum sane monitor refresh rate accepted from the OS (500 Hz).
const MAX_REFRESH_MILLIHERTZ: u32 = 500_000;

/// How long after the last discrete input event (pointer move, click, wheel,
/// key press) the redraw pacer stays at the physical display refresh rate
/// before settling back to 60 FPS passive cadence.
pub(super) const INTERACTIVE_HOLD: Duration = Duration::from_millis(250);

/// Converts a monitor refresh rate in millihertz (`window.current_monitor()
/// .and_then(|m| m.refresh_rate_millihertz())`) into a frame interval,
/// falling back to 60 Hz when absent or outside `[10 Hz, 500 Hz]`.
pub(super) fn refresh_interval_from_millihertz(millihertz: Option<u32>) -> Duration {
    let mhz = millihertz
        .filter(|&v| (MIN_REFRESH_MILLIHERTZ..=MAX_REFRESH_MILLIHERTZ).contains(&v))
        .unwrap_or(FALLBACK_REFRESH_MILLIHERTZ);
    let nanos = (1_000_000_000_000u64 / u64::from(mhz)).max(1);
    Duration::from_nanos(nanos)
}

/// Hybrid visual redraw cadence pacer:
/// - Matches the physical monitor refresh rate (e.g. 120 Hz on ProMotion,
///   60 Hz on 60 Hz displays) during active user input or ongoing interaction
///   (dragging, panning, edge-scrolling, dialogs, Buy/Build cursors).
/// - Caps passive simulation-only redraws to 60 FPS (`PASSIVE_FPS_INTERVAL`),
///   preventing 200+ FPS single-core busy-spin during Fast/Ultra speed while
///   allowing `tick()` to advance the simulation at full pace.
#[derive(Debug, Clone)]
pub(super) struct RedrawPacer {
    display_interval: Duration,
    last_present: Option<Instant>,
    retry_after: Option<Instant>,
    last_interaction: Option<Instant>,
    redraw_requested: bool,
}

impl RedrawPacer {
    pub(super) fn new(refresh_millihertz: Option<u32>) -> Self {
        Self {
            display_interval: refresh_interval_from_millihertz(refresh_millihertz),
            last_present: None,
            retry_after: None,
            last_interaction: None,
            redraw_requested: false,
        }
    }

    pub(super) fn set_refresh_millihertz(&mut self, refresh_millihertz: Option<u32>) {
        self.display_interval = refresh_interval_from_millihertz(refresh_millihertz);
    }

    #[cfg(test)]
    pub(super) fn display_interval(&self) -> Duration {
        self.display_interval
    }

    pub(super) fn note_interaction(&mut self, now: Instant) {
        self.last_interaction = Some(now);
    }

    /// Forces the next dirty redraw to be requested immediately (e.g. after
    /// resize, scale change, or screen transition).
    pub(super) fn request_immediate(&mut self) {
        self.last_present = None;
        self.retry_after = None;
    }

    fn is_interactive(&self, now: Instant, continuous_interaction: bool) -> bool {
        continuous_interaction
            || self
                .last_interaction
                .is_some_and(|t| now.saturating_duration_since(t) < INTERACTIVE_HOLD)
    }

    /// Active target frame interval at `now`.
    pub(super) fn target_interval(&self, now: Instant, continuous_interaction: bool) -> Duration {
        if self.is_interactive(now, continuous_interaction) {
            self.display_interval
        } else {
            PASSIVE_FPS_INTERVAL.max(self.display_interval)
        }
    }

    fn due_instant(&self, now: Instant, continuous_interaction: bool) -> Option<Instant> {
        let interval = self.target_interval(now, continuous_interaction);
        let present_due = self.last_present.map(|prev| prev + interval);
        match (present_due, self.retry_after) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    /// Returns `true` when `window.request_redraw()` should be emitted now.
    pub(super) fn should_request_redraw(
        &mut self,
        now: Instant,
        dirty: bool,
        continuous_interaction: bool,
    ) -> bool {
        if !dirty || self.redraw_requested {
            return false;
        }
        let due = self
            .due_instant(now, continuous_interaction)
            .is_none_or(|at| now >= at);
        if due {
            self.redraw_requested = true;
            true
        } else {
            false
        }
    }

    /// Earliest instant when a deferred dirty frame becomes due to present.
    pub(super) fn next_redraw_deadline(
        &self,
        now: Instant,
        dirty: bool,
        continuous_interaction: bool,
    ) -> Option<Instant> {
        if !dirty || self.redraw_requested {
            return None;
        }
        self.due_instant(now, continuous_interaction)
    }

    /// Clears the pending redraw request as soon as the window event is
    /// consumed, before any early returns (e.g. zero-sized window), so a
    /// skipped redraw can never wedge future presentation.
    pub(super) fn on_redraw_consumed(&mut self) {
        self.redraw_requested = false;
    }

    /// Paces retries after a surface resize, buffer acquisition, or present
    /// failure separately from `last_present`, preventing an unpaced busy loop
    /// while preserving retry behavior.
    pub(super) fn on_redraw_failed(&mut self, now: Instant) {
        self.redraw_requested = false;
        self.retry_after = Some(now + PASSIVE_FPS_INTERVAL.max(self.display_interval));
    }

    pub(super) fn on_present(&mut self, now: Instant) {
        self.last_present = Some(now);
        self.retry_after = None;
        self.redraw_requested = false;
    }
}

/// Whether the interactive wake loop should start another owed simulation tick
/// after `ran` ticks have already completed in `spent` wall-clock time.
///
/// Always permits the first owed tick (`ran == 0`) so a slow lot still makes
/// forward progress, then yields to render once `spent >= budget`.
pub(super) fn within_step_budget(ran: u32, spent: Duration, budget: Duration) -> bool {
    ran == 0 || spent < budget
}

/// Tracks wall-clock time for the interactive wake loop with separate anchors
/// for presentation (`clock_us`: plumb bob spin, pause-button blink) and
/// simulation pacing (`Pace::due`).
pub(super) struct WakeClock {
    last_clock: Instant,
    last_step: Instant,
}

impl WakeClock {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            last_clock: now,
            last_step: now,
        }
    }

    pub(super) fn reset(&mut self, now: Instant) {
        self.last_clock = now;
        self.last_step = now;
    }

    pub(super) fn elapsed_us(&self, now: Instant) -> (u64, u64) {
        let to_us = |d: Duration| u64::try_from(d.as_micros()).unwrap_or(u64::MAX);
        (
            to_us(now.saturating_duration_since(self.last_clock)),
            to_us(now.saturating_duration_since(self.last_step)),
        )
    }

    pub(super) fn finish(&mut self, wake_start: Instant, wake_end: Instant, capped: bool) {
        self.last_clock = wake_start;
        self.last_step = if capped { wake_end } else { wake_start };
    }
}

/// High-level run state reflected in the window title suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TitleState {
    Running,
    Paused,
    Stopped,
    Shell,
}

/// Rate-limits window title updates while running, while flushing immediately
/// on the first draw and whenever the paused/stopped/shell status changes.
#[derive(Default)]
pub(super) struct TitleThrottle {
    last_title: String,
    last_state: Option<TitleState>,
    last_update: Option<Instant>,
}

impl TitleThrottle {
    pub(super) fn update(
        &mut self,
        ticks: u32,
        state: TitleState,
        now: Instant,
        interval: Duration,
    ) -> Option<&str> {
        let state_changed = self.last_state != Some(state);
        let interval_elapsed = self
            .last_update
            .is_none_or(|prev| now.saturating_duration_since(prev) >= interval);
        if !state_changed && !interval_elapsed {
            return None;
        }
        let suffix = match state {
            TitleState::Running => "",
            TitleState::Paused => ", paused",
            TitleState::Stopped => ", stopped",
            TitleState::Shell => "",
        };
        let next = format!("sims-game: tick {ticks}{suffix}");
        self.last_state = Some(state);
        if next == self.last_title {
            return None;
        }
        self.last_title = next;
        self.last_update = Some(now);
        Some(&self.last_title)
    }

    pub(super) fn update_custom(&mut self, next: String, now: Instant) -> Option<&str> {
        self.last_state = Some(TitleState::Shell);
        if next == self.last_title {
            return None;
        }
        self.last_title = next;
        self.last_update = Some(now);
        Some(&self.last_title)
    }
}
