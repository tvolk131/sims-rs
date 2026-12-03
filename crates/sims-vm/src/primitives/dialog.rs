//! Dialog (opcode 36): ask the player something and read back the answer.
//!
//! Read from the original's 0x451552. The instruction runs again every
//! tick until it has an answer:
//!
//! 1. It looks up the first dialog record the object owns (0x44435c). A
//!    record that was shown and not answered (status 1) is closed
//!    (0x437058 sets status 5), and a closed one counts as none.
//! 2. With operand 7 bit 0 set the dialog only informs: a record is made
//!    (0x4443ab) and the true branch taken at once.
//! 3. Otherwise, with no record, a record is made and the instruction
//!    yields. The registry shows the record at the end of the lot update
//!    (`tick.rs`), and the player's answer goes into its status.
//! 4. With a record, the record is acknowledged (0x43718f: status 2 to 4
//!    becomes 5) and the status read: not answered yet (0 or 1) yields
//!    again; the first button (2) takes the true branch; the second (3)
//!    takes the false branch, clears the temp operand 7 names in a
//!    three-button dialog, and sets registry word 0x100 to -1; the third
//!    (4) takes the false branch and sets that temp to 1.
//!
//! Operand 5 (bits 0 to 6) is the kind of dialog:
//! - Kinds 0, 3, and 4 have one button (kind 3 also asks for text and copies
//!   it to `[0x6e4ac0]` at `0x451a6b..0x451a85`), kind 1 two, and kind 2 three.
//! - Kinds 5 to 15 are the game's special panels (`0x4515ae..0x4519ad` in
//!   `Dialog`, paired with `0x4413e1..0x442320` in `end_of_update`):
//!   - 5 (`reg+0xea`, `0x4515b3`, `0x4414cd`): Downtown lot picker (`21..=30`);
//!   - 6 (`reg+0xf4`/`+0xf6`/`+0xf8`, `0x451657`, `0x4417b3`): Wardrobe / shop;
//!   - 7 (`reg+0xec`, `0x4515f0`, `0x441df2`): Vacation Island lot picker (`40..=48`);
//!   - 8 (`reg+0xf2`, `0x4515df`, `0x4415fd`): Old Town / Community lot picker (`zoning == 2`);
//!   - 9 (`reg+0x100`/`+0x104`/`+0x108`, `0x45181c`, `0x441b8b`): Pet Adoption picker;
//!   - 10 (`reg+0xe8`, `0x45179a`, `0x4413e1`): Phone / Call Neighbor picker;
//!   - 11 (`reg+0xee`/`+0x10c`, `0x451601`, `0x441f72`): Studio Town lot picker (`81..=89`);
//!   - 12 (`0x4518e2` -> `0x5107dc(person, 0)`): Magic Spellbook (inline modal);
//!   - 13 (`reg+0xf0`, `0x451612`, `0x44216e`): Magic Town lot picker (`90..=98`);
//!   - 14 (`reg+0xf4`/`+0xf6`/`+0xfc`, `0x4516f9`, `0x4419a6`): Magic Charm Transform picker;
//!   - 15 (`0x451946` -> `0x5107dc(person, 1)`): Cookbook (inline modal).
//!
//! What an ordinary dialog says and shows (its text, pictures and buttons' labels) is
//! presentation and is not modeled, except where showing a person's
//! portrait builds it ([`Machine::dialog_portrait`]): building one for a
//! person type with nobody on the lot makes a person and removes it at
//! once. Making a record is otherwise assumed not to run any object's
//! code or change any simulation state.
//!
//! Kept as a scope boundary, not verified transitively. In 1.91 an
//! ordinary record is made by 0x4443ab: the constructor 0x435d8a, the
//! record's set-up 0x43601c, and the append to the registry's list
//! 0x448514. Of 0x43601c's callees the port models the text formatter
//! (0x44bf1a, see `text.rs`), the portrait build (0x4e9753, 0x4e92a8; see
//! `portrait.rs`) and the string and neighbor reads (0x4369de, 0x47028b,
//! 0x425afe, 0x4573d9). The rest are taken to be the interface's: among
//! them 0x5dfc2d, 0x5df7bc, 0x4cbb8d, 0x4ccaa0, 0x527c7a and 0x530a7b,
//! and the relationship list and pictures (0x4e986d, 0x4e9deb, 0x4e94a4,
//! 0x43ac10), which `sims-ui` reads for the dialog's icons. None of them
//! has been audited for simulation writes.
//!
//! In the original, step 3 makes no record while the interface has a
//! modal dialog open (interface word 0x7c, 0x451a8e). Here modal dialogs
//! are shown and answered inside the end of the lot update, so none is
//! open while scripts run.
//!
//! The evidence (`docs/decisions/`): on the Goth house five controllers
//! reach a one-button dialog in the first tick and yield; the run of the
//! original answered each, and in the next tick each took the true
//! branch. Object 15 then made a two-button dialog, answered with the
//! second button, and took the false branch the tick after. The rest of
//! the protocol follows the original's code and the old prototype's
//! `Protocol::step`.

use crate::fault::Trap;
use crate::interpreter::{Flow, Machine};
use crate::program::LoadedStrings;
use sims_sim::Dialog;

mod career;
mod passes;
mod pickers;
mod portrait;
mod special_panel;
#[cfg(test)]
mod tests;
mod text;
mod tokens;

use special_panel::PERSON_NEIGHBOR;
pub use special_panel::{
    CALL_NEIGHBOR_CANCELLED, DONE, FIRST, NEW, SECOND, SHOWN, SPECIAL_PANEL_ACCEPTED,
    SPECIAL_PANEL_CANCELLED, SpecialPanelRequest, SpecialPanelResponse, SpecialPanels, THIRD,
    answers, informs, modal,
};
pub(crate) use special_panel::{InlinePanelSink, InlineSpecialPanel};
pub(crate) use tokens::{Formatted, may_hold_career_token};
use tokens::{format_hour, in_locals, local_pass, local_token, name_pass, never_ends};

/// A definition's type word (+0x12), and its value for a person.
const TYPE: usize = 9;
const PERSON_TYPE: i16 = 2;
/// Definition word 41 (+0x52): the catalog string table (0x457d5f).
const CATALOG_STRINGS: usize = 41;
/// Person data words the formatter reads: the family (61, +0x606, and
/// +0xee of a neighbor record), the career and its level (56 and 57,
/// +0x5fc and +0x5fe) and the gender (65, +0x60e, bit 0 for female).
const PERSON_FAMILY: usize = 61;
const JOB: usize = 56;
const JOB_LEVEL: usize = 57;
const GENDER: usize = 65;

/// The career tokens, in the order their loop (0x44c966) runs them:
/// `$JobOffer` (0x6e5010), `$JobDesc` (0x6e4ff0), `$Job` (0x6e5040).
const CAREER: [&str; 3] = ["$JobOffer", "$JobDesc", "$Job"];
