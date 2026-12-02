//! A tick's errors, its update, and the frames it skipped.

use super::*;

/// Why a tick could not be run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TickError {
    /// A script or a service on an object failed.
    Fault(Fault),
    /// A dialog was shown and the player gave no answer, or one it does
    /// not offer.
    Unanswered { shown: Shown, given: Option<u8> },
    /// A special panel (`Dialog` kinds `5..=15`) was shown and the player
    /// gave no response, or a response variant that does not match the panel.
    UnansweredSpecialPanel {
        shown: ShownSpecialPanel,
        given: Option<SpecialPanelResponse>,
    },
    /// Something the lot update does that is not ported.
    Unsupported(String),
}

impl fmt::Display for TickError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fault(fault) => fault.fmt(f),
            Self::Unanswered { shown, given } => {
                write!(
                    f,
                    "object {} shows a dialog that waits for an answer ({}); ",
                    shown.object,
                    shown
                        .answers
                        .iter()
                        .map(|a| a.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                )?;
                match given {
                    None => f.write_str("none was given"),
                    Some(answer) => write!(f, "{answer} was given"),
                }
            }
            Self::UnansweredSpecialPanel { shown, given } => {
                write!(
                    f,
                    "special panel kind {} ({:?}) waits for a response; ",
                    shown.request.kind(),
                    shown.request
                )?;
                match given {
                    None => f.write_str("none was given"),
                    Some(resp) => write!(f, "{resp:?} was given"),
                }
            }
            Self::Unsupported(message) => write!(f, "unsupported: {message}"),
        }
    }
}

impl std::error::Error for TickError {}

impl From<Fault> for TickError {
    fn from(fault: Fault) -> Self {
        Self::Fault(fault)
    }
}

/// What one lot update did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Update {
    /// Whether the scheduler's pass was a full one, which advances the
    /// clock.
    pub full: bool,
    /// The objects whose countdown was counted down.
    pub counted: Vec<u16>,
    /// The objects ticked, in order.
    pub ticked: Vec<u16>,
    /// The dialogs shown and how each was answered.
    pub answered: Vec<(u16, u8)>,
    /// The special panels (`Dialog` kinds `5..=15`) shown and how each was
    /// answered during this update.
    pub special_panels_answered: Vec<(SpecialPanelRequest, SpecialPanelResponse)>,
    /// The text returned by the last kind 3 text-entry dialog answered during
    /// this update (`0x451a6b..0x451a85` -> global `[0x6e4ac0]`), if any.
    pub dialog_text: Option<String>,
    /// The objects the registry removed.
    pub removed: Vec<u16>,
    /// In play mode, the error caught in an object's tick, if any, and
    /// what was done about it ([`crate::play`]). Always empty in strict
    /// mode.
    pub errors: Vec<ScriptError>,
    /// In play mode, the frames of the house view drawn with this step
    /// that failed, and were skipped ([`crate::boot::Lot::step_play`]), in
    /// the order they were drawn. Always empty in strict mode.
    pub frame_errors: Vec<SkippedFrame>,
    /// The requests to the sound system made during the update, in order
    /// ([`crate::sounds`]). Empty when the interpreter carries its own
    /// sink ([`Interpreter::sounds`]), which then has them.
    pub sounds: Vec<SoundEvent>,
    /// The HUD highlight requests emitted by UI Effect (opcode 34, `0x44acff`)
    /// during the update, in order ([`UiEffectEvent`]). Empty when the
    /// interpreter carries its own sink ([`Interpreter::ui_effects`]), which
    /// then has them.
    pub ui_effects: Vec<UiEffectEvent>,
    /// The levels whose rooms' cutaway masks the original built again
    /// during the update, as bits (1 for level 1, 2 for level 2): those a
    /// room update counted, which builds them at its end at the zoom of
    /// the moment (0x466c3c, at 0x466ef6). A view that keeps the zoom its
    /// masks were built at reads it. Filled by [`crate::boot::Lot`]'s
    /// steps only ([`Interpreter::masks_rebuilt`]).
    pub masks_rebuilt: u8,
    /// In play mode with [`crate::boot::Lot::present_non_modal_dialogs`]
    /// on, or in co-op play mode, the callers whose dialog that does not stop the game was shown
    /// during the update (`0x436da0` with byte `0x69` clear), in order. A
    /// caller's next `Dialog` closes such a record and makes it again, so
    /// a choice is shown afresh every tick its caller runs, and the
    /// interface's 40 s timer (`0x436c89`) starts over each time.
    pub non_modal_shown: Vec<u16>,
}

/// A frame of the house view that failed in play mode and was skipped
/// ([`Update::frame_errors`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedFrame {
    /// The tick the frame was drawn after, counted as
    /// [`crate::boot::Lot::ticks`] counts them, from the load; 0 for the
    /// frame drawn before the first tick.
    pub after: u32,
    /// Why it failed.
    pub error: String,
}

impl std::fmt::Display for SkippedFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.after {
            0 => write!(f, "the frame before tick 1: {}", self.error),
            tick => write!(f, "the frame after tick {tick}: {}", self.error),
        }
    }
}
