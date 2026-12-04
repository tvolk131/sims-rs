//! The 400 ms limits 1.91's build and buy tools put on five of their
//! sounds.
//!
//! The tool manager (`0x4847cf`) holds 12 tools, made once
//! (`0x484486..0x484717`) and kept. Each tool keeps its own last-play
//! time for each limited sound (`0x49290f` clears `+4..+0x20`), and its
//! limiter plays only when the interface clock (`[0x6e54e0]`) is past
//! that time by more than 400 ms (`0x190`):
//!
//! | Limiter | Field | Sound |
//! | --- | --- | --- |
//! | `0x492a72` | `+4` | `UI_error` |
//! | `0x492aa3` | `+8` | `UI_buy_moneyback` |
//! | `0x492ad4` | `+0xc` | `UI_moneyback` |
//! | `0x492b05` | `+0x10` | `UI_archtool_delete` |
//! | `0x492b36` | `+0x1c` | `UI_object_rotate` |
//!
//! So a refusal from the Wall tool does not hold back one from the Floor
//! tool, and a sale's `UI_moneyback` does not hold back the purchase's
//! `UI_buy_moneyback`.

use crate::hud;

/// One of the tools a limited sound is kept for, by the 1.91 tool it
/// stands for (index into `0x4847cf`'s array).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    /// Raise (0, `+0x50 = 1`, `0x484539`).
    Raise,
    /// Lower (1, `+0x50 = -1`, `0x484570`).
    Lower,
    /// Wall (2, `0x48addd`).
    Wall,
    /// Wallpaper (3, `0x489e37`).
    Wallpaper,
    /// Floor (4, `0x488588`).
    Floor,
    /// Level (5, `0x484c14`, its commit at `0x484f2d`).
    Level,
    /// The Live Mode pick (6, `0x48c5f6`).
    Live,
    /// The Buy and Build object tool (7, `0x485780`), which also takes
    /// the catalogs' refusals (`0x5066b7..0x5066c3`).
    Move,
    /// The grass tool: one of the two tools (8, `0x4922ef`; 11,
    /// `0x4847ee`) whose only sound is a limited `UI_error`.
    Grass,
    /// Pool (9, `0x48e8ea`).
    Pool,
    /// Water (10, `0x497116`).
    Water,
}

impl Tool {
    const COUNT: usize = 11;

    const fn index(self) -> usize {
        self as usize
    }
}

/// A sound a tool plays through its limiter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Limited {
    /// `UI_error` (`0x492a72`).
    Error,
    /// `UI_buy_moneyback` (`0x492aa3`).
    BuyMoneyback,
    /// `UI_moneyback` (`0x492ad4`).
    Moneyback,
    /// `UI_archtool_delete` (`0x492b05`).
    Delete,
    /// `UI_object_rotate` (`0x492b36`).
    Rotate,
}

impl Limited {
    const COUNT: usize = 5;

    const fn index(self) -> usize {
        self as usize
    }

    /// The sound's name.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Error => hud::ERROR,
            Self::BuyMoneyback => hud::BUY_MONEYBACK,
            Self::Moneyback => hud::MONEYBACK,
            Self::Delete => hud::ARCHTOOL_DELETE,
            Self::Rotate => hud::OBJECT_ROTATE,
        }
    }
}

/// Every tool's last-play time for each limited sound, in interface-clock
/// milliseconds. The tool's constructor leaves each at 0, against a clock
/// long past 400 ms by the time a tool is used; the port's clock starts
/// at the lot's opening, so a sound never played is `None` and plays.
#[derive(Debug, Clone, Default)]
pub(crate) struct ToolSounds {
    last_ms: [[Option<u64>; Limited::COUNT]; Tool::COUNT],
}

impl ToolSounds {
    /// Whether `tool` plays `sound` at `now_ms`: only more than
    /// [`hud::LIMIT_MS`] after it last did. A play that passes becomes
    /// the new last play.
    pub(crate) fn admit(&mut self, tool: Tool, sound: Limited, now_ms: u64) -> bool {
        let last = &mut self.last_ms[tool.index()][sound.index()];
        if last.is_none_or(|last| now_ms > last + hud::LIMIT_MS) {
            *last = Some(now_ms);
            true
        } else {
            false
        }
    }
}

impl super::Game {
    /// Plays `sound` as `tool`'s limiter does (`0x492a72`..`0x492b36`):
    /// not within [`hud::LIMIT_MS`] of that tool's last play of it.
    pub(super) fn play_limited(&mut self, tool: Tool, sound: Limited) {
        if self.tool_sounds.admit(tool, sound, self.clock_us / 1_000) {
            self.hud.play(sound.name());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tool_and_sound_keeps_its_own_time() {
        let mut sounds = ToolSounds::default();
        assert!(sounds.admit(Tool::Wall, Limited::Error, 0), "never played");
        assert!(!sounds.admit(Tool::Wall, Limited::Error, 400), "400 ms on");
        assert!(
            sounds.admit(Tool::Floor, Limited::Error, 400),
            "another tool"
        );
        assert!(
            sounds.admit(Tool::Wall, Limited::Delete, 400),
            "another sound"
        );
        assert!(sounds.admit(Tool::Wall, Limited::Error, 401), "401 ms on");
        assert!(
            !sounds.admit(Tool::Wall, Limited::Error, 801),
            "from the last play"
        );
    }
}
