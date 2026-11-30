//! Dialogs that do not stop the game (Dialog operand 7 bit 7 set), shown
//! and answered while the lot runs.
//!
//! The original shows such a dialog at the end of the lot update
//! (`0x436da0`): the record's status becomes 1 (shown), the widget is kept
//! (byte `0x69` clear), and the game goes on. The player answers it
//! between updates, through its dismiss box or its 40 s timer (`0x4370be`
//! sets the record's status to the button's, or to done for a dialog that
//! only informs). Until then, the caller's next `Dialog` closes the shown
//! record (`0x437058`) and makes another: a choice is shown again every
//! tick its caller runs, and one that only informs stays until it is
//! answered or its caller shows another.
//!
//! [`Lot::present_non_modal_dialogs`] turns this on for play mode
//! ([`Lot::step_play`]). Off (the default), play mode answers such a
//! dialog at once as before, and strict mode ([`Lot::step`]) still stops
//! at one: answering one while the game runs is not something a recorded
//! run of the original can be compared against.
//!
//! Co-op in play mode always shows them, whatever the setting, since every
//! peer must do the same: a player answers one with
//! `sims_net::Command::AnswerNonModalDialog`, which every peer applies
//! between the same two ticks ([`Lot::answer_non_modal_in_coop`]).

use crate::boot::{Lot, OrderError};
use crate::primitives::dialog::{self, DONE, FIRST, SHOWN};
use sims_sim::{Dialog, Dialogs};

/// A dialog that does not stop the game, shown and waiting for the
/// player ([`Lot::non_modal_dialogs`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NonModalDialog {
    /// The object that asked.
    pub caller: u16,
    /// The Dialog instruction's operands.
    pub operands: [u8; 8],
    /// The statuses its buttons answer with, first button first
    /// (`sims_vm::Shown::answers`).
    pub answers: &'static [u8],
    /// Whether it only informs (operand 7 bit 0): its caller has gone
    /// on, and an answer only closes it.
    pub informs: bool,
}

/// Why [`Lot::answer_non_modal`] took no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NonModalAnswerError {
    /// The lot takes no answer now ([`Lot::queue_interaction`]'s reasons:
    /// halted, waiting on a modal dialog, not loaded).
    NotReady(OrderError),
    /// `caller` shows no dialog that does not stop the game.
    NotShown { caller: u16 },
    /// Co-op is attached: an answer changed on one peer alone would part
    /// the peers' worlds. A co-op answer goes through
    /// `sims_net::Command::AnswerNonModalDialog`.
    Coop,
    /// `caller` shows such a dialog, but with other operands than the
    /// answer was for: it showed another since.
    Replaced { caller: u16 },
    /// The dialog does not offer that answer.
    NotOffered { answer: u8, offered: &'static [u8] },
}

impl std::fmt::Display for NonModalAnswerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotReady(error) => write!(f, "{error}"),
            Self::NotShown { caller } => {
                write!(
                    f,
                    "object {caller} shows no dialog that lets the game go on"
                )
            }
            Self::NotOffered { answer, offered } => {
                write!(f, "the dialog offers {offered:?}, not {answer}")
            }
            Self::Coop => write!(
                f,
                "a dialog that lets the game go on is answered in co-op by a command"
            ),
            Self::Replaced { caller } => write!(
                f,
                "object {caller} shows another dialog than the one answered"
            ),
        }
    }
}

impl std::error::Error for NonModalAnswerError {}

impl Lot {
    /// Whether play mode leaves a dialog that does not stop the game shown
    /// for the player to answer while the lot runs, as the original does,
    /// instead of answering it at once (see the module's doc). Off by
    /// default. A setting of the lot's host
    /// ([`crate::SpecialPanels::present_non_modal`]): no save holds it, so
    /// a restore or a trip turns it off, and a host sets it again before
    /// it steps. Strict mode is unchanged by it, and co-op in play mode
    /// shows them either way.
    pub fn present_non_modal_dialogs(&mut self, on: bool) {
        self.special_panels.present_non_modal = on;
    }

    /// Whether [`Lot::present_non_modal_dialogs`] is on.
    pub fn presents_non_modal_dialogs(&self) -> bool {
        self.special_panels.present_non_modal
    }

    /// Whether an answer to a dialog that does not stop the game is taken
    /// now: the lot is loaded and running, and no modal dialog or special
    /// panel holds the tick, nor, in co-op, a tick a modal dialog froze
    /// that has not run again (paused once answered). A co-op answer sent
    /// while this is false is ignored on every peer.
    pub fn takes_non_modal_answer(&self) -> bool {
        self.ready().is_ok()
            && self
                .coop
                .as_ref()
                .is_none_or(|ctx| ctx.frozen_dialog.is_none())
    }

    /// The dialogs that do not stop the game shown now and waiting for
    /// the player, in the registry's order.
    pub fn non_modal_dialogs(&self) -> Vec<NonModalDialog> {
        shown(&self.world.dialogs.records)
    }

    /// Answers the dialog that does not stop the game `caller` shows with
    /// the status `answer` (one of [`NonModalDialog::answers`]), between
    /// steps, as a press of its button or its timer does (`0x4370be`): a
    /// dialog that only informs is done, and a choice takes the answer,
    /// which its caller reads on its next turn.
    ///
    /// For a text-entry dialog (kind 3), `text` is its field's text
    /// (empty when None). The record keeps it
    /// ([`sims_sim::Dialogs::texts`]), and the caller's next `Dialog`
    /// copies it to the global it reads (`0x451a6b..0x451a85`), so each
    /// dialog's caller gets its own. Other kinds ignore it, as does a
    /// dialog that only informs, whose caller has gone on.
    ///
    /// Refused while co-op is attached ([`NonModalAnswerError::Coop`]).
    pub fn answer_non_modal(
        &mut self,
        caller: u16,
        answer: u8,
        text: Option<String>,
    ) -> Result<(), NonModalAnswerError> {
        self.ready().map_err(NonModalAnswerError::NotReady)?;
        if self.coop.is_some() {
            return Err(NonModalAnswerError::Coop);
        }
        answer_record(&mut self.world.dialogs, caller, None, answer, text)?;
        Ok(())
    }

    /// [`Lot::answer_non_modal`] for co-op: answers `caller`'s shown
    /// record if it still has `operands` (the record the player saw), as
    /// `sims_net::Command::AnswerNonModalDialog` asks. The co-op executor
    /// calls it between ticks, in the batch's order, so every peer
    /// answers the same record or none.
    pub(crate) fn answer_non_modal_in_coop(
        &mut self,
        caller: u16,
        operands: [u8; 8],
        answer: u8,
        text: Option<String>,
    ) -> Result<(), NonModalAnswerError> {
        answer_record(
            &mut self.world.dialogs,
            caller,
            Some(operands),
            answer,
            text,
        )?;
        Ok(())
    }
}

/// The records of `records` that do not stop the game, shown and waiting.
fn shown(records: &[Dialog]) -> Vec<NonModalDialog> {
    records
        .iter()
        .filter(|record| record.status == SHOWN && !dialog::modal(&record.operands))
        .filter_map(|record| {
            Some(NonModalDialog {
                caller: record.caller,
                operands: record.operands,
                answers: dialog::answers(record.operands[5])?,
                informs: dialog::informs(&record.operands),
            })
        })
        .collect()
}

/// Answers `caller`'s shown record in `dialogs` with `answer`
/// ([`Lot::answer_non_modal`]), if it has `operands` when they are given.
/// A text-entry dialog (kind 3) answered with its button keeps `text`
/// (empty when None) for its caller to read ([`sims_sim::Dialogs::texts`]).
fn answer_record(
    dialogs: &mut Dialogs,
    caller: u16,
    operands: Option<[u8; 8]>,
    answer: u8,
    text: Option<String>,
) -> Result<(), NonModalAnswerError> {
    let found = shown(&dialogs.records)
        .into_iter()
        .find(|d| d.caller == caller)
        .ok_or(NonModalAnswerError::NotShown { caller })?;
    if operands.is_some_and(|operands| operands != found.operands) {
        return Err(NonModalAnswerError::Replaced { caller });
    }
    if !found.answers.contains(&answer) {
        return Err(NonModalAnswerError::NotOffered {
            answer,
            offered: found.answers,
        });
    }
    let index = dialogs
        .records
        .iter()
        .position(|record| {
            record.caller == caller && record.status == SHOWN && !dialog::modal(&record.operands)
        })
        .ok_or(NonModalAnswerError::NotShown { caller })?;
    let status = if found.informs { DONE } else { answer };
    dialogs.records[index].status = status;
    if found.operands[5] & 0x7f == 3 && status == FIRST {
        dialogs.keep_text(index, text.unwrap_or_default());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn record(caller: u16, kind: u8, flags: u8, status: u8) -> Dialog {
        Dialog {
            caller,
            operands: [0, 0, 0, 0, 0, kind, 0, flags],
            status,
        }
    }

    #[test]
    fn only_shown_non_modal_records_are_listed() {
        let records = [
            record(10, 1, 0x80, SHOWN),
            record(11, 1, 0x00, SHOWN),
            record(12, 0, 0x81, SHOWN),
            record(13, 2, 0x80, 0),
            record(14, 6, 0x80, SHOWN),
        ];
        let listed = shown(&records);
        assert_eq!(
            listed.iter().map(|d| d.caller).collect::<Vec<_>>(),
            [10, 12],
            "modal, new and special-panel records are not listed"
        );
        assert_eq!(listed[0].answers, [2, 3]);
        assert!(!listed[0].informs);
        assert!(listed[1].informs);
    }

    fn dialogs(records: Vec<Dialog>) -> Dialogs {
        Dialogs {
            records,
            ..Dialogs::default()
        }
    }

    #[test]
    fn an_answer_sets_the_button_or_closes_an_informing_dialog() {
        let mut d = dialogs(vec![
            record(10, 2, 0x80, SHOWN),
            record(11, 0, 0x81, SHOWN),
            record(12, 3, 0x80, SHOWN),
            record(13, 1, 0x00, SHOWN),
        ]);
        assert_eq!(answer_record(&mut d, 10, None, 4, None), Ok(()));
        assert_eq!(d.records[0].status, 4);
        // Answered, it is no longer shown.
        assert_eq!(
            answer_record(&mut d, 10, None, 2, None),
            Err(NonModalAnswerError::NotShown { caller: 10 })
        );
        assert_eq!(answer_record(&mut d, 11, None, 2, None), Ok(()));
        assert_eq!(d.records[1].status, DONE);
        assert_eq!(
            answer_record(&mut d, 12, None, 3, None),
            Err(NonModalAnswerError::NotOffered {
                answer: 3,
                offered: &[2]
            })
        );
        assert_eq!(d.records[2].status, SHOWN);
        assert_eq!(answer_record(&mut d, 12, None, 2, None), Ok(()));
        // A modal record is the modal path's (`Lot::answer`).
        assert_eq!(
            answer_record(&mut d, 13, None, 2, None),
            Err(NonModalAnswerError::NotShown { caller: 13 })
        );
        assert_eq!(d.records[3].status, SHOWN);
        // Only the text-entry dialog keeps a text, empty when none came.
        assert_eq!(d.texts, BTreeMap::from([(12, vec![String::new()])]));
    }

    #[test]
    fn each_text_entry_answer_keeps_its_own_text() {
        // Two text-entry dialogs, and one that only informs (its caller
        // has gone on, so nothing reads its text).
        let mut d = dialogs(vec![
            record(10, 3, 0x80, SHOWN),
            record(11, 3, 0x80, SHOWN),
            record(12, 3, 0x81, SHOWN),
        ]);
        let text = |s: &str| Some(s.to_owned());
        assert_eq!(answer_record(&mut d, 11, None, 2, text("second")), Ok(()));
        assert_eq!(answer_record(&mut d, 10, None, 2, text("first")), Ok(()));
        assert_eq!(answer_record(&mut d, 12, None, 2, text("gone")), Ok(()));
        assert_eq!(
            d.texts,
            BTreeMap::from([
                (10, vec!["first".to_owned()]),
                (11, vec!["second".to_owned()])
            ])
        );
        d.prune_texts();
        assert_eq!(d.texts.len(), 2, "both still wait for their callers");
    }

    #[test]
    fn a_co_op_answer_takes_only_the_record_it_was_for() {
        let mut d = dialogs(vec![record(10, 1, 0x80, SHOWN)]);
        let other = [0, 0, 0, 0, 9, 1, 0, 0x80];
        assert_eq!(
            answer_record(&mut d, 10, Some(other), 2, None),
            Err(NonModalAnswerError::Replaced { caller: 10 })
        );
        assert_eq!(d.records[0].status, SHOWN);
        let same = d.records[0].operands;
        assert_eq!(answer_record(&mut d, 10, Some(same), 3, None), Ok(()));
        assert_eq!(d.records[0].status, 3);
    }
}
