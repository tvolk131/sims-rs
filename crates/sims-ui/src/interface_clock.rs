//! The interface's millisecond clock (`[0x6e54e0]`).
//!
//! The game keeps one clock object at `0x6e54e0`, which the interface
//! reads for its timing: the needs panel's sampling pacer (`0x4ce390`) and
//! its arrows' fades (`0x50c492`, `0x50c56c`), among many others. The
//! object is set up by `0x4734ef`:
//!
//! - `[+0]` the clock;
//! - `[+4]` how far it moved at the last tick;
//! - `[+8]` the system's millisecond count at the last tick;
//! - `[+0xc]` how many ticks;
//! - `[+0x10]` the clock less the system's count;
//! - `[+0x14]` the most it moves in one tick, 2000 (`0x7d0`).
//!
//! The main loop ticks it once a pass (`0x5d5e49` → `0x473509`). A tick
//! reads the system's count (`timeGetTime`) and adds the offset. If that
//! is more than 2000 past the clock (an unsigned compare), the clock moves
//! 2000 only, and the offset takes up the rest. So however long a pass
//! took, the interface sees at most two seconds go by.
//!
//! In the captures of the original, each pass is many seconds of wall
//! time (the debugger stops the game at each lot update, and a pass runs
//! up to 30 of them), so the clock moves exactly 2000 ms a pass. That is
//! two samples of the needs a frame at normal speed, and no fade between
//! two frames is ever caught half done.

/// The most the clock moves in one tick (`0x473501`: `0x7d0`).
pub const MAX_STEP_MS: u32 = 2000;

/// The interface's clock (`0x6e54e0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InterfaceClock {
    /// `[+0]`: the clock.
    now: u32,
    /// `[+0x10]`: the clock less the system's count.
    offset: u32,
}

impl InterfaceClock {
    /// The clock.
    pub fn now(&self) -> u32 {
        self.now
    }

    /// One tick of the main loop at the system's count `system`
    /// (`0x473509`): the clock moves to `system` plus the offset, or 2000
    /// on if that is further. Returns the clock.
    pub fn tick(&mut self, system: u32) -> u32 {
        let wanted = system.wrapping_add(self.offset);
        if wanted.wrapping_sub(self.now) > MAX_STEP_MS {
            self.now = self.now.wrapping_add(MAX_STEP_MS);
            self.offset = self.now.wrapping_sub(system);
        } else {
            self.now = wanted;
        }
        self.now
    }

    /// What a tick at `system` would make the clock, without the tick.
    pub fn peek(&self, system: u32) -> u32 {
        let mut clock = *self;
        clock.tick(system)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_follows_the_system_and_moves_at_most_2000_a_tick() {
        let mut clock = InterfaceClock::default();
        // The first tick: the system's count is far past 0.
        assert_eq!(clock.tick(5_000_000), 2000);
        // Then it follows the system's count from there.
        assert_eq!(clock.tick(5_000_016), 2016);
        assert_eq!(clock.tick(5_002_016), 4016, "2000 exactly");
        // A pass of 30 seconds moves it 2000.
        assert_eq!(clock.tick(5_032_016), 6016);
        assert_eq!(clock.peek(5_032_100), 6100);
        assert_eq!(clock.now(), 6016, "a peek does not tick");
        assert_eq!(clock.tick(5_032_100), 6100);
        // A system count gone back is an unsigned move of nearly 2^32: it
        // too moves the clock 2000.
        assert_eq!(clock.tick(5_032_000), 8100);
        assert_eq!(clock.tick(5_032_010), 8110);
    }
}
