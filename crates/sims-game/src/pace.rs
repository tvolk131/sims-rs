//! When the lot ticks: the game's speed, turned into a count of ticks
//! owed for the time that has passed.
//!
//! The host owns the clock and passes in the microseconds since the last
//! call, so this is tested without a wall clock. Nothing here reaches the
//! simulation: it decides only how often [`sims_vm::boot::Lot::step`] is
//! called. The speed itself is the simulation's (global 16): the game
//! sets it through [`sims_vm::boot::Lot::set_speed`] when the player
//! picks one, and the idle loop sets one of its own while everyone is
//! asleep or away (1000, [`sims_sim::World::idle_speed`]).
//!
//! The time between two ticks is the original's for the simulation's
//! speed, from its speed setter (`0x46d697`,
//! [`sims_sim::speed::period_ms`]): 42 milliseconds at normal speed, 14
//! at fast, 2 at ultra and 1 at the idle loop's 1000.
//!
//! Pausing does not stop the ticks. The original goes on updating a
//! paused lot at the speed's pace, each pass a partial one in which the
//! clock stands (global 17, [`sims_sim::speed`]), so ticks are owed while
//! paused too.

use sims_sim::speed;
use sims_ui::command::Speed;

/// The most ticks one call owes. Time beyond that is dropped, so a slow
/// tick, a stall or a long pause in the window never makes the lot race
/// to catch up; the lot then runs slower than the clock. *(code)* The
/// original's update clock (+0xc4 of its simulator) holds at most 30
/// periods (0x46ce67 → 0x473325): each add (0x4732de) cuts the time owed
/// to 30 periods of the current speed when it is more, fraction and all.
pub const CATCH_UP: u32 = 30;

/// The simulation's speed (global 16) the panel's button for `speed`
/// sets.
pub fn level(speed: Speed) -> i16 {
    match speed {
        Speed::Normal => speed::NORMAL,
        Speed::Fast => speed::FAST,
        Speed::Ultra => speed::ULTRA,
    }
}

/// The panel's button whose speed is `level`, if one sets it: not the
/// idle loop's own.
pub fn chosen(level: i16) -> Option<Speed> {
    [Speed::Normal, Speed::Fast, Speed::Ultra]
        .into_iter()
        .find(|&speed| self::level(speed) == level)
}

/// The panel's button for the speed of `world`: global 16's, or, while
/// the idle loop holds the game at its own speed, the speed it goes back
/// to (global 18), which the player chose.
pub fn shown(world: &sims_sim::World) -> Option<Speed> {
    chosen(world.speed()).or_else(|| chosen(world.return_speed()))
}

/// The speed buttons' sounds (`0x6cd3a8..0x6cd458`), by the state the
/// game goes from and to: Pause (0), then the normal, fast and ultra
/// buttons (1 to 3). Going to the state the game is in plays nothing.
const SPEED_SOUNDS: [[Option<&str>; 4]; 4] = [
    [
        None,
        Some("UI_speed_Pto1"),
        Some("UI_speed_Pto2"),
        Some("UI_speed_Pto3"),
    ],
    [
        Some("UI_speed_1toP"),
        None,
        Some("UI_speed_1to2"),
        Some("UI_speed_1to3"),
    ],
    [
        Some("UI_speed_2toP"),
        Some("UI_speed_2to1"),
        None,
        Some("UI_speed_2to3"),
    ],
    [
        Some("UI_speed_3toP"),
        Some("UI_speed_3to1"),
        Some("UI_speed_3to2"),
        None,
    ],
];

/// The sound the panel plays going from the speed `from` to the speed
/// `to` (`0x53b7ea`), where 0 is the pause; `None` when they are the same
/// state.
///
/// Each is turned into a state first, and the two are turned in
/// different ways (`0x53b7fb..0x53b830`, `0x53b833..0x53b862`): `from`'s
/// 0, [`speed::NORMAL`], [`speed::FAST`] and [`speed::ULTRA`] are states 0
/// to 3, and any other speed (the idle loop's [`speed::IDLE`]) is 1;
/// `to`'s 0, normal and fast are states 0 to 2, and any other speed is
/// 3. Both are then held to 0..=3, and the name is the one at
/// `from × 4 + to` in a table of 16 whose diagonal is empty.
pub fn speed_sound(from: i16, to: i16) -> Option<&'static str> {
    let from = match from {
        0 => 0,
        speed::NORMAL => 1,
        speed::FAST => 2,
        speed::ULTRA => 3,
        _ => 1,
    };
    let to = match to {
        0 => 0,
        speed::NORMAL => 1,
        speed::FAST => 2,
        _ => 3,
    };
    SPEED_SOUNDS[from][to]
}

/// Microseconds of one tick at the simulation's speed `level`.
pub fn period_us(level: i16) -> u64 {
    u64::from(speed::period_ms(level)) * 1000
}

/// The speed the player chose, which the panel shows, and the time owed
/// to the lot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    pub speed: Speed,
    /// Microseconds that passed and are not yet a tick.
    owed: u64,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            speed: Speed::Normal,
            owed: 0,
        }
    }
}

impl Pace {
    /// Sets the speed. The time owed starts again, as the original's
    /// setter restarts its clocks (`0x46d697`).
    pub fn set_speed(&mut self, speed: Speed) {
        self.speed = speed;
        self.owed = 0;
    }

    /// Starts the time owed again, as running a paused game does
    /// (`0x46d83a`), and as a dialog the player answers does: no time is
    /// owed from before the wait.
    pub fn restart(&mut self) {
        self.owed = 0;
    }

    /// The ticks owed after `elapsed_us` more microseconds at the
    /// simulation's speed `level` (global 16), at most [`CATCH_UP`]. The
    /// time owed is first cut to [`CATCH_UP`] periods (0x473302..0x47330c),
    /// and what is left after whole ticks carries to the next call.
    pub fn due(&mut self, elapsed_us: u64, level: i16) -> u32 {
        let period = period_us(level);
        self.owed = self
            .owed
            .saturating_add(elapsed_us)
            .min(period * u64::from(CATCH_UP));
        let ticks = self.owed / period;
        self.owed -= ticks * period;
        ticks as u32
    }

    /// Microseconds remaining until the next simulation tick is owed at
    /// simulation speed `level`. Returns `0` if a tick is already owed.
    pub fn remaining_us(&self, level: i16) -> u64 {
        period_us(level).saturating_sub(self.owed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims_sim::speed::{FAST, IDLE, NORMAL, ULTRA};

    #[test]
    fn normal_speed_is_a_tick_every_42_milliseconds() {
        let mut pace = Pace::default();
        assert_eq!(pace.due(41_999, NORMAL), 0);
        assert_eq!(pace.due(1, NORMAL), 1);
        assert_eq!(pace.due(105_000, NORMAL), 2);
        // The 21 ms left over carries on.
        assert_eq!(pace.due(21_000, NORMAL), 1);
    }

    #[test]
    fn faster_speeds_owe_more_ticks() {
        let mut pace = Pace::default();
        assert_eq!(level(Speed::Fast), FAST);
        assert_eq!(level(Speed::Ultra), ULTRA);
        assert_eq!(chosen(FAST), Some(Speed::Fast));
        assert_eq!(chosen(IDLE), None);
        assert_eq!(pace.due(100_000, FAST), 7);
        pace.restart();
        assert_eq!(pace.due(30_000, ULTRA), 15);
        assert_eq!(pace.due(100_000, ULTRA), CATCH_UP);
        // The idle loop's speed: a tick a millisecond.
        assert_eq!(pace.due(19_999, IDLE), 19);
    }

    #[test]
    fn a_stall_is_capped_and_a_new_speed_starts_the_time_again() {
        let mut pace = Pace::default();
        assert_eq!(pace.due(60_000_000, NORMAL), CATCH_UP);
        assert_eq!(pace.due(0, NORMAL), 0);
        assert_eq!(pace.due(41_000, NORMAL), 0);
        pace.set_speed(Speed::Normal);
        assert_eq!(pace.due(41_000, NORMAL), 0);
        pace.restart();
        assert_eq!(pace.due(41_000, NORMAL), 0);
        assert_eq!(pace.due(1_000, NORMAL), 1);
    }

    #[test]
    fn the_cap_drops_the_fraction_beyond_30_periods_as_0x4732de_does() {
        let mut pace = Pace::default();
        // 30.5 periods: 30 ticks and nothing carried.
        assert_eq!(pace.due(30 * 42_000 + 21_000, NORMAL), 30);
        assert_eq!(pace.due(41_999, NORMAL), 0);
        // 29.5 periods: 29 ticks, the half carried.
        pace.restart();
        assert_eq!(pace.due(29 * 42_000 + 21_000, NORMAL), 29);
        assert_eq!(pace.due(21_000, NORMAL), 1);
    }
}
