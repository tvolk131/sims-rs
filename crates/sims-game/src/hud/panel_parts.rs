//! Small state the panel keeps: pressed buttons, the clock and performance blinks, the funds
//! flash, shown headlines and the sign hook.

use super::*;

/// The actions whose icons were pressed while they show: a second press
/// on an icon does nothing (0x4cb148, the icon's +0xf1).
#[derive(Debug, Default)]
pub(super) struct Pressed(BTreeSet<i32>);

impl Pressed {
    /// Notes a press on `uid`'s icon; false if it was pressed already.
    pub(super) fn press(&mut self, uid: i32) -> bool {
        self.0.insert(uid)
    }

    /// Forgets the press on `uid`'s icon.
    pub(super) fn release(&mut self, uid: i32) {
        self.0.remove(&uid);
    }

    /// Keeps the presses of the icons `queue` shows: an icon gone takes
    /// its press with it.
    pub(super) fn keep(&mut self, queue: &Queue) {
        self.0
            .retain(|uid| queue.icons.iter().any(|icon| icon.uid == *uid));
    }
}

/// Native clock-control blink state (`[control_panel + 0x1e4]`,
/// `0x53b4b0..0x53b7e7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ClockState {
    /// State 0: unpaused in Live mode, no 500 ms timer running.
    #[default]
    Live,
    /// State 1: unpaused outside Live mode (steady red Pause button).
    OtherMode,
    /// State 2: paused; toggles Pause row 0 <-> row 1 every 500 ms.
    Paused,
    /// State 3: unpaused in Live mode with `[control_panel + 0x1ec]` set;
    /// toggles Ultra selected every 500 ms whenever `speed != Some(Speed::Ultra)`
    /// (and re-arms without toggling while `speed == Some(Speed::Ultra)`).
    IdleUltra,
}

/// The job panel performance's 333 ms blink (`0x5306df`, `0x52c659`,
/// `0x53070d`): it starts unlit, turns lit one period after it starts and
/// flips each period after, and stops unlit as soon as it is no longer
/// wanted. While it stays wanted its phase is kept (`0x5306df` does
/// nothing when `[gadget + 0x1a5]` already says it runs).
#[derive(Debug, Default)]
pub(super) struct PerformanceBlink {
    pub(super) since: Option<u64>,
    pub(super) lit: bool,
}

impl PerformanceBlink {
    /// Advances the blink to `clock_us`, `active` while it is wanted;
    /// returns whether the color changed.
    pub(super) fn sync(&mut self, active: bool, clock_us: u64) -> bool {
        if !active {
            self.since = None;
            return std::mem::take(&mut self.lit);
        }
        let Some(since) = self.since else {
            self.since = Some(clock_us);
            return false;
        };
        if clock_us.saturating_sub(since) < hud::PERFORMANCE_BLINK_US {
            return false;
        }
        self.lit = !self.lit;
        self.since = Some(clock_us);
        true
    }

    pub(super) fn next_blink_us(&self, clock_us: u64) -> Option<u64> {
        let since = self.since?;
        Some(
            hud::PERFORMANCE_BLINK_US
                .saturating_sub(clock_us.saturating_sub(since))
                .max(1_000),
        )
    }
}

/// Object data 34: nonzero for an object not drawn (the people's draw
/// skips it, as `sims_render` does).
pub(super) const HIDDEN: usize = 34;

/// A box shown over a person: its text, and the simulator's clock when it
/// was made (`[entry + 0x14]`, `0x4d34b1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Shown {
    pub(super) text: Overhead,
    pub(super) made: u32,
    /// The person's GUID when the box was made.
    pub(super) guid: u32,
}

/// Presentation state of an object's active first headline (`object +0x148`,
/// `0x44b724` / `0x46e004`), paired with `world.headlines`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ShownHeadline {
    pub(super) guid: u32,
    pub(super) backdrop: u16,
    pub(super) icon: sims_vm::HeadlineIcon,
    pub(super) overlay: u16,
    pub(super) always_visible: bool,
    pub(super) frames: u16,
    pub(super) frame: u16,
    pub(super) step: i8,
    pub(super) ticks: u8,
}

impl ShownHeadline {
    /// Advances the 12-tick animation counter (`0x46e004`).
    pub(super) fn step(&mut self) {
        self.ticks = self.ticks.saturating_add(1);
        if self.ticks >= 12 {
            self.ticks = 0;
            let frames = i32::from(self.frames.max(1));
            let next = (i32::from(self.frame) + i32::from(self.step)).rem_euclid(frames);
            self.frame = next as u16;
        }
    }

    /// Converts to [`sims_render::HeadlineDraw`] if visible for `person`.
    pub(super) fn for_draw(
        &self,
        person: u16,
        selected: Option<u16>,
    ) -> Option<sims_render::HeadlineDraw> {
        if !self.always_visible && selected != Some(person) {
            return None;
        }
        let icon = match self.icon {
            sims_vm::HeadlineIcon::Sprite(id) if id != 0 => {
                Some(sims_render::HeadlineIconDraw::Sprite {
                    id,
                    frame: usize::from(self.frame),
                })
            }
            sims_vm::HeadlineIcon::Picture(guid) => {
                Some(sims_render::HeadlineIconDraw::Picture(guid))
            }
            _ => None,
        };
        if self.backdrop == 0 && icon.is_none() && self.overlay == 0 {
            return None;
        }
        Some(sims_render::HeadlineDraw {
            backdrop: self.backdrop,
            icon,
            overlay: self.overlay,
        })
    }
}

/// What the live panel's selection hook (`0x51c5a6`) last saw: whether
/// the game was in live mode, and the person selected.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct SignHook {
    live: bool,
    selected: Option<u16>,
}

impl SignHook {
    /// Whether the hook runs on a frame in live mode or not (`live`), with
    /// `selected` the selected person: on the first live frame, and on the
    /// first live frame after the selection changes ([`Hud::sign_to_save`]).
    pub(super) fn runs(&mut self, live: bool, selected: Option<u16>) -> bool {
        let seen = SignHook { live, selected };
        let runs = live && seen != *self;
        *self = seen;
        runs
    }
}

/// The funds box's change flash (`0x53aeb4..0x53b03b`, state in
/// `[panel + 0x17c..0x194]`). A change of the funds lights the box and
/// keeps the old amount for [`hud::FUNDS_OLD_US`] (state 1), then shows
/// the new amount lit for [`hud::FUNDS_NEW_US`] (state 2), then puts the
/// box back to its own color (state 0). A change during state 1 only
/// replaces the amount kept for state 2, and one during state 2 shows at
/// once. Still frames (`clock_us == 0`) show the funds as they stand.
#[derive(Debug, Default)]
pub(super) struct FundsFlash {
    /// The amount in the box, `None` before the first frame.
    shown: Option<i32>,
    /// The funds the last frame saw. A frame whose funds differ is a
    /// funds update: the original sets its flag `0x4000`, under which
    /// it rewrites the text (`0x4ce88d` -> `0x4cecf5`) and runs the flash.
    /// The flash keeps the flag set while it runs (`0x53af4c`) and clears
    /// it at its end (`0x53af96`), so an update consumed there is not seen
    /// again until the funds change once more.
    seen: Option<i32>,
    /// The amount state 1 keeps for state 2 (`[panel + 0x194]`).
    pending: i32,
    phase: FundsPhase,
    pub(super) lit: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum FundsPhase {
    #[default]
    Idle,
    Old {
        until_us: u64,
    },
    New {
        until_us: u64,
    },
}

impl FundsFlash {
    /// Runs the flash for a frame at `clock_us` with the funds `funds`;
    /// returns what the box shows, or `None` when it shows `funds` unlit.
    pub(super) fn step(&mut self, funds: i32, clock_us: u64) -> Option<hud::FundsShown> {
        // The box compares and shows the text, written from the funds
        // capped (`0x4cecf5`).
        let funds = funds.min(hud::FUNDS_SHOWN_MAX);
        if clock_us == 0 {
            *self = Self {
                shown: Some(funds),
                seen: Some(funds),
                ..Self::default()
            };
            return None;
        }
        let Some(shown) = self.shown else {
            self.shown = Some(funds);
            self.seen = Some(funds);
            return None;
        };
        let update = self.seen != Some(funds);
        self.seen = Some(funds);
        let differs = funds != shown;
        match self.phase {
            FundsPhase::Idle => {
                if update && differs {
                    self.pending = funds;
                    self.phase = FundsPhase::Old {
                        until_us: clock_us + hud::FUNDS_OLD_US,
                    };
                    self.lit = true;
                }
            }
            FundsPhase::Old { until_us } if clock_us >= until_us => {
                self.shown = Some(self.pending);
                self.phase = FundsPhase::New {
                    until_us: clock_us + hud::FUNDS_NEW_US,
                };
            }
            FundsPhase::New { until_us } if clock_us >= until_us => {
                self.lit = false;
                self.phase = FundsPhase::Idle;
            }
            FundsPhase::Old { .. } => {
                if differs {
                    self.pending = funds;
                }
            }
            FundsPhase::New { .. } => {
                if differs {
                    self.shown = Some(funds);
                }
            }
        }
        let amount = self.shown.unwrap_or(funds);
        (self.lit || amount != funds).then_some(hud::FundsShown {
            amount,
            lit: self.lit,
        })
    }

    /// Whether the flash's next step is due at `clock_us`.
    pub(super) fn due(&self, clock_us: u64) -> bool {
        match self.phase {
            FundsPhase::Idle => false,
            FundsPhase::Old { until_us } | FundsPhase::New { until_us } => {
                clock_us > 0 && clock_us >= until_us
            }
        }
    }

    /// Microseconds until the flash's next step is due, while it runs.
    pub(super) fn next_us(&self, clock_us: u64) -> Option<u64> {
        match self.phase {
            FundsPhase::Idle => None,
            FundsPhase::Old { until_us } | FundsPhase::New { until_us } => {
                Some(until_us.saturating_sub(clock_us).max(1_000))
            }
        }
    }
}

/// Shared 500 ms clock blink timer (`0x53b4b0..0x53b7e7`, `0x53b0d3..0x53b16b`).
#[derive(Debug, Default)]
pub(super) struct ClockBlink {
    state: ClockState,
    since: Option<u64>,
    lit: bool,
    was_idle_speed: bool,
    last_speed_pair: Option<(i16, i16)>,
    ultra_lit: bool,
}

impl ClockBlink {
    pub(super) fn pause_lit(&self) -> bool {
        self.state == ClockState::Paused && self.lit
    }

    pub(super) fn ultra_lit(&self) -> bool {
        self.ultra_lit
    }

    pub(super) fn next_blink_us(&self, clock_us: u64) -> Option<u64> {
        if !matches!(self.state, ClockState::Paused | ClockState::IdleUltra) {
            return None;
        }
        match self.since {
            None => Some(hud::PAUSE_BLINK_US),
            Some(since) => {
                let rem = hud::PAUSE_BLINK_US.saturating_sub(clock_us.saturating_sub(since));
                Some(rem.max(1_000))
            }
        }
    }

    pub(super) fn reset(&mut self) {
        self.state = ClockState::Live;
        self.since = None;
        self.lit = false;
        self.was_idle_speed = false;
        self.last_speed_pair = None;
        self.ultra_lit = false;
    }

    pub(super) fn sync(
        &mut self,
        paused: bool,
        mode: sims_ui::command::Mode,
        idle_speed: bool,
        speed: Option<sims_ui::command::Speed>,
        speed_pair: (i16, i16),
        clock_us: u64,
    ) -> bool {
        let before = (self.pause_lit(), self.ultra_lit);
        let entered_idle = !self.was_idle_speed && idle_speed;
        self.was_idle_speed = idle_speed;
        let speed_changed = self.last_speed_pair.is_some_and(|prev| prev != speed_pair);
        self.last_speed_pair = Some(speed_pair);

        let next = if paused {
            ClockState::Paused
        } else if mode != sims_ui::command::Mode::Live {
            ClockState::OtherMode
        } else if !idle_speed {
            ClockState::Live
        } else {
            match self.state {
                // 0x53b6a6..0x53b6ac: stay in state 3 while `[+0x1ec] != 0`.
                ClockState::IdleUltra => ClockState::IdleUltra,
                // 0x53b56f..0x53b57b: `0x109(1)` from state 0 enters state 3
                // unconditionally (even if return speed is already Ultra);
                // a speed-only refresh in state 0 (`0x53b547`) stays in state 0.
                ClockState::Live => {
                    if entered_idle {
                        ClockState::IdleUltra
                    } else {
                        ClockState::Live
                    }
                }
                // 0x53b5ce -> 0x53b627..0x53b645: returning from Pause or
                // non-Live enters state 3 only when return speed != Ultra.
                ClockState::Paused | ClockState::OtherMode => {
                    if speed != Some(sims_ui::command::Speed::Ultra) {
                        ClockState::IdleUltra
                    } else {
                        ClockState::Live
                    }
                }
            }
        };

        if self.state != next {
            self.state = next;
            self.lit = false;
            self.since =
                matches!(next, ClockState::Paused | ClockState::IdleUltra).then_some(clock_us);
            self.ultra_lit = false;
            return (self.pause_lit(), self.ultra_lit) != before;
        }

        // 0x53b0d3 -> 0x53b121..0x53b128: a speed refresh (such as Special
        // Effect `0x10c`) preserves state 3 and its running 500 ms timer,
        // while clearing Ultra's selected bit before the next callback.
        if self.state == ClockState::IdleUltra && speed_changed {
            self.lit = false;
        }

        if matches!(self.state, ClockState::Paused | ClockState::IdleUltra) {
            match self.since {
                None => {
                    self.since = Some(clock_us);
                    self.lit = false;
                }
                Some(since) if clock_us.saturating_sub(since) >= hud::PAUSE_BLINK_US => {
                    // 0x53b4c9..0x53b52e -> 0x5daf1c..0x5daf31: a single timer
                    // callback toggles once (skipping toggle while state 3 has
                    // Ultra selected, 0x53b4e4 -> 0x53b521) and re-arms 500 ms
                    // from the current clock, even after a long stall.
                    if self.state == ClockState::Paused
                        || speed != Some(sims_ui::command::Speed::Ultra)
                    {
                        self.lit = !self.lit;
                    } else {
                        self.lit = false;
                    }
                    self.since = Some(clock_us);
                }
                Some(_) => {}
            }
        }
        self.ultra_lit = self.state == ClockState::IdleUltra
            && speed != Some(sims_ui::command::Speed::Ultra)
            && self.lit;
        (self.pause_lit(), self.ultra_lit) != before
    }
}
