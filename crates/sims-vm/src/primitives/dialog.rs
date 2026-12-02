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
//! code or change any simulation state: **unverified**.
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

/// Whether `text`, written for a career token, may hold one past its
/// first character, or end in the start of one: a pass searches again
/// from one past the place it wrote (0x44ca9f to 0x44cad3), so it would
/// find the token again and might never end. [`crate::Program::career_texts_end`]
/// is whether no text the career passes may write does.
pub(crate) fn may_hold_career_token(text: &str) -> bool {
    text.char_indices().skip(1).any(|(i, _)| {
        let rest = &text[i..];
        rest.starts_with('$')
            && CAREER
                .iter()
                .any(|token| rest.starts_with(token) || token.starts_with(rest))
    })
}

/// `text` with each `token` replaced by `name` as the formatter's passes
/// do it (0x4558a0, 0x455750): from the start, then from one past each
/// place replaced. Never called with a name for which [`never_ends`].
fn replace_each(text: &str, token: &str, name: &str) -> String {
    let mut text = text.to_owned();
    let mut from = 0;
    while let Some(at) = text
        .get(from..)
        .and_then(|t| t.find(token))
        .map(|i| i + from)
    {
        text.replace_range(at..at + token.len(), name);
        from = at + text[at..].chars().next().map_or(1, char::len_utf8);
    }
    text
}

/// Whether a name holds `token` past its first character. Replacing the
/// token with it ([`replace_each`]) never ends in the original: each
/// search goes on from one past the place replaced (0x4558a0, 0x455750),
/// and finds the token the name put back. A token made with the text
/// after the name uses some of that text up, so it ends.
fn never_ends(token: &str, name: &str) -> bool {
    name.char_indices()
        .skip(1)
        .any(|(i, _)| name[i..].starts_with(token))
}

/// Outcome of formatting one string with `0x44bf1a`.
pub(crate) struct Formatted {
    /// The formatted text left by the passes.
    pub(crate) text: String,
    /// The portrait type written to the formatter's output slot
    /// (`[ebp+0x14]`): `None` keeps what a previous string wrote;
    /// `Some(guid)` replaces it.
    pub(crate) portrait: Option<u32>,
}

/// Replaces each `token` in `text` with `name` (`$Me`'s, `$Object`'s,
/// `$Neighbor`'s, at `at`), from the start and then from one past each
/// place replaced ([`replace_each`]). Fails loudly when the name is not
/// known (`None`), and when it holds the token past its first character,
/// so the pass would never end ([`never_ends`]).
fn name_pass(
    text: String,
    token: &str,
    name: Option<&str>,
    what: &str,
    at: &str,
) -> Result<String, Trap> {
    if !text.contains(token) {
        return Ok(text);
    }
    let Some(name) = name else {
        return Err(Trap::unsupported(format!(
            "{what} `{token}` is replaced by a name that is not known (0x44bf1a, 0x4573d9, \
             {at}), and a name that holds `{token}` past its first character would never end \
             (0x4558a0, 0x455750): not ported"
        )));
    };
    if never_ends(token, name) {
        return Err(Trap::unsupported(format!(
            "{what} `{token}` is replaced by the name {name:?}, which holds it past its first \
             character, so the pass never ends (0x44bf1a, {at}, 0x4558a0, 0x455750)"
        )));
    }
    Ok(replace_each(&text, token, name))
}

/// The two numbers of a `$Local`, `$NeighborLocal`, `$TimeLocal`, or `$Job*`
/// token and where it ends, read as 0x44caf6 reads it from `end`, just after
/// the token's name: a `:` and digits, and an optional second `:` and digits.
/// Each number is its first 15 digits (0x44cb52 makes a string of 16 bytes
/// for them, and 0x46f925 adds no more than fit, 0x46f78d to 0x46f79d), by
/// the C runtime's 32-bit conversion (0x636029), which wraps; -1 when there
/// is none (0x44cb34, 0x44cb3e).
///
/// The digit test (0x636993) is handed each byte sign-extended (0x44cb70,
/// 0x44cbc3), so a byte above 0x7f is looked up below the C runtime's table,
/// and some pass as digits that the conversion reads as none: where the scan
/// meets one it fails loudly, naming `token`.
fn local_token(
    bytes: &[u8],
    mut end: usize,
    what: &str,
    token: &str,
) -> Result<(i32, i32, usize), Trap> {
    let mut numbers = [-1i32; 2];
    for slot in &mut numbers {
        if bytes.get(end) != Some(&b':') {
            break;
        }
        end += 1;
        let digits = bytes[end..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if bytes.get(end + digits).is_some_and(|b| !b.is_ascii()) {
            return Err(Trap::unsupported(format!(
                "{what} `{token}` is read with digits up to a byte above 0x7f, which the \
                 original's digit test (0x636993) reads sign-extended (0x44bf1a, 0x44cb70): not \
                 ported"
            )));
        }
        if digits > 0 {
            *slot = bytes[end..end + digits].iter().take(15).fold(0i32, |n, d| {
                n.wrapping_mul(10).wrapping_add(i32::from(d - b'0'))
            });
        }
        end += digits;
    }
    Ok((numbers[0], numbers[1], end))
}

/// The place of local `n` when it is one of `count` (from 0, below the
/// count the tree has, frame +6, compared signed).
fn in_locals(n: i32, count: usize) -> Option<usize> {
    usize::try_from(n).ok().filter(|&n| n < count)
}

/// `text` after one of the formatter's passes of a token read with its
/// numbers (0x44caf6, [`local_token`]): from the start, each token found
/// and its numbers are replaced by what `with` gives for them (0x4557c0,
/// 0x455750), or stay when it gives None; the search goes on from one
/// past the place found (`inc` before each 0x44caf6). A text that holds
/// the token past its first character would be found again and might
/// never end ([`never_ends`]): that fails loudly.
fn local_pass(
    mut text: String,
    token: &str,
    what: &str,
    at: &str,
    mut with: impl FnMut(i32, i32) -> Result<Option<String>, Trap>,
) -> Result<String, Trap> {
    let mut from = 0;
    while let Some(place) = text
        .get(from..)
        .and_then(|t| t.find(token))
        .map(|i| i + from)
    {
        let (first, second, end) = local_token(text.as_bytes(), place + token.len(), what, token)?;
        if let Some(name) = with(first, second)? {
            if never_ends(token, &name) {
                return Err(Trap::unsupported(format!(
                    "{what} `{token}` is replaced by {name:?}, which holds it past its first \
                     character, so the pass never ends (0x44bf1a, {at})"
                )));
            }
            text.replace_range(place..end, &name);
        }
        from = place + text[place..].chars().next().map_or(1, char::len_utf8);
    }
    Ok(text)
}

/// Formats an hour in `[0, 24)` as `0x4a6ab1` -> `0x5fe51e` does in US
/// English (language 1): `sprintf("%2u:%.2u %s", display_hour, 0, suffix)`
/// (`0x6d8498`, `0x6d84b8`, `0x6d84bc`, `0x5d4f07`).
fn format_hour(hour: i16) -> String {
    let suffix = if hour < 12 { "am" } else { "pm" };
    let display = if hour == 0 {
        12
    } else if hour > 12 {
        hour - 12
    } else {
        hour
    };
    format!("{display:2}:00 {suffix}")
}

/// Record status: made and not shown yet.
pub const NEW: u8 = 0;
/// Shown, not answered.
pub const SHOWN: u8 = 1;
/// Answered with the first, second or third button.
pub const FIRST: u8 = 2;
pub const SECOND: u8 = 3;
pub const THIRD: u8 = 4;
/// Done: the registry destroys it at the end of the lot update.
pub const DONE: u8 = 5;

/// Sentinel written to `reg+0xe8` (`SpecialPanels::call_neighbor`) when the
/// player cancels the Call Neighbor picker (`0x4414b4`: `0xd8f1` = `-9999`).
pub const CALL_NEIGHBOR_CANCELLED: i16 = -9999;
/// Low-word status returned by modal 3D preview pickers (kinds 6, 9, 14) when
/// accepted (`0x5098bd`, `0x522073`, `0x5373ee`: `0xfffe` = `-2`).
pub const SPECIAL_PANEL_ACCEPTED: i16 = -2;
/// Low-word status returned by modal 3D preview pickers (kinds 6, 9, 14) when
/// cancelled (`0x5098db`, `0x522091`, `0x53740b`: `0xffff` = `-1`).
pub const SPECIAL_PANEL_CANCELLED: i16 = -1;

/// Person data word 31 (`+0x5ca`): the person's neighbor ID (`0x4517e4`).
const PERSON_NEIGHBOR: usize = 31;

/// Registry special-panel fields (`cObjectRegistry` offsets `+0xe8..=+0x10c`,
/// initialized in `0x43f628..0x43f72d`).
///
/// Note: registry word `+0x100` (pet picker result / declined sentinel) lives
/// in [`sims_sim::Dialogs::declined`] so `Make New Character` (`0x44b064`)
/// shares it directly with `Dialog` kind 9 (`0x451899`, `0x441d95`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SpecialPanels {
    /// `+0xe8`: kind 10 (Phone / Call Neighbor). `0` idle; `< 0` (except
    /// `-9999`) pending (`-caller_neighbor`); `> 0` chosen neighbor ID;
    /// `-9999` (`0xd8f1`) cancelled.
    pub call_neighbor: i16,
    /// `+0xea`: kind 5 (Downtown lot picker). `0` idle; `-1` pending; `21..=30` picked lot.
    pub downtown_lot: i16,
    /// `+0xec`: kind 7 (Vacation Island lot picker). `0` idle; `-1` pending; `40..=48` picked lot.
    pub vacation_lot: i16,
    /// `+0xee`: kind 11 (Studio Town lot picker). `0` idle; `-1` pending; `81..=89` picked lot.
    pub studio_lot: i16,
    /// `+0xf0`: kind 13 (Magic Town lot picker). `0` idle; `-1` pending; `90..=98` picked lot.
    pub magic_lot: i16,
    /// `+0xf2`: kind 8 (Old Town / Community lot picker). `0` idle; `-1` pending; community lot ID.
    pub old_town_lot: i16,
    /// `+0xf4`: kind 6 input wardrobe mode / kind 6 & 14 modal status (`-2` accepted).
    pub wardrobe_status: i16,
    /// `+0xf6`: kind 14 input `temp 0` / kind 6 & 14 modal result index.
    pub wardrobe_index: i16,
    /// `+0xf8`: kind 6 pending person object ID.
    pub wardrobe_caller: Option<u16>,
    /// `+0xfc`: kind 14 pending person object ID.
    pub charm_caller: Option<u16>,
    /// `+0x104`: kind 9 pending pet person object ID (from `stack_object`).
    pub pet_target: Option<u16>,
    /// `+0x108`: kind 9 modal status (`-2` accepted).
    pub pet_status: i16,
    /// `+0x10c`: kind 11 Studio Town star-limo subject person ID (set by
    /// Generic Sims Call routine 35 at `0x451197`, cleared on valid pick at `0x442152`).
    pub studio_caller: Option<u16>,
    /// UI transition/panel busy flag `[0x6f2a58] + 0xf8` checked by Dialog kind 13
    /// (`0x451628..0x451634`). While `true`, kind 13 yields without arming
    /// `magic_lot = -1` when `magic_lot == 0`.
    pub magic_picker_blocked: bool,
    /// The interface's handling of a dialog that does not stop the game:
    /// left shown for the player to answer while the lot runs in play mode,
    /// as the original does, instead of answered at once
    /// ([`crate::boot::Lot::present_non_modal_dialogs`]). A setting of the
    /// lot's host, not registry state: no save holds it (a restore clears
    /// it), and strict mode and co-op ignore it.
    #[serde(skip)]
    pub present_non_modal: bool,
}

/// Typed special panel request surfaced by `Dialog` kinds `5..=15` (`0x451552`
/// and `0x4413e1..0x442320`) so `sims-game` can display the appropriate native
/// panel or trigger travel (`sims_vm::travel::depart_to_destination`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SpecialPanelRequest {
    /// Kind 5 (`reg+0xea`, `0x4414cd` -> `0x549dae`): Hot Date Downtown lot picker (`21..=30`).
    DowntownLotPicker,
    /// Kind 6 (`reg+0xf4`/`+0xf6`/`+0xf8`, `0x4417b3` -> `0x508f22`): Wardrobe /
    /// clothing shop picker. `mode` is the input `temp 0` (`0` everyday, `1` formal,
    /// `2` swimwear, `3` pajamas, `4` winter, `5` high-fashion at `0x5097c9`).
    WardrobeShop { person: u16, mode: i16 },
    /// Kind 7 (`reg+0xec`, `0x441df2` -> `0x5686e9`): Vacation Island lot picker (`40..=48`).
    /// `on_residential` mirrors `0x40745f` (`0x441f34`, loading transition 2 vs 1).
    VacationLotPicker { on_residential: bool },
    /// Kind 8 (`reg+0xf2`, `0x4415fd` -> `0x556721`/`0x4425a8`): Old Town / Community lot
    /// picker (any lot with `LotZoning == 2` per `0x42b9e3`).
    OldTownLotPicker { unleashed: bool },
    /// Kind 9 (`reg+0x100`/`+0x104`/`+0x108`, `0x441b8b` -> `0x521788`): Unleashed Pet
    /// Adoption / Buy Pet picker for stack-object person `pet`.
    PetPicker { pet: u16 },
    /// Kind 10 (`reg+0xe8`, `0x4413e1` -> `0x5221d0`): Phone / Call Neighbor picker.
    /// `caller_neighbor` is the calling Sim's `person.data[31]` (`PERSON_NEIGHBOR`).
    CallNeighbor { caller_neighbor: i16 },
    /// Kind 11 (`reg+0xee`/`+0x10c`, `0x441f72` -> `0x5644b5`): Superstar Studio Town lot
    /// picker (`81..=89`). `star_limo` reflects `reg+0x10c` (`person.data[80] > 0 &&
    /// person.data[56] == 0` at `0x441f94..0x441ffa`).
    StudioTownLotPicker { star_limo: bool },
    /// Kind 12 (`0x4518e2` -> `0x5107dc(person, 0)`): Makin' Magic Spellbook reference
    /// modal, opened synchronously inside `Dialog` and always taking the True branch.
    /// `caller` is `Some(me)` when `me` casts to `cXPerson` (`0x635abe`), or `None`
    /// (passing `NULL` to `0x5107dc`) for a non-person caller.
    SpellBook { caller: Option<u16> },
    /// Kind 13 (`reg+0xf0`, `0x44216e` -> `0x551285`): Makin' Magic Town lot picker
    /// (`90..=98`). `via_blimp` reflects `world.globals[34] != 0` (`0x4421e3..0x442219`,
    /// written to `[dialog + 0xec]` and read at `0x5545ee`: `false` for the Magic Hole
    /// `ClownPortal.iff` node 64, `true` for the Magic Blimp `phonepluginmagiclots.iff`
    /// node 98).
    MagicTownLotPicker { via_blimp: bool },
    /// Kind 14 (`reg+0xf4`/`+0xf6`/`+0xfc`, `0x4419a6` -> `0x536a6b`): Makin' Magic
    /// Charm Transform picker for `person`.
    CharmTransform { person: u16 },
    /// Kind 15 (`0x451946` -> `0x5107dc(person, 1)`): Makin' Magic Cookbook reference
    /// modal, opened synchronously inside `Dialog` and always taking the True branch.
    /// `caller` is `Some(me)` when `me` casts to `cXPerson` (`0x635abe`), or `None`
    /// (passing `NULL` to `0x5107dc`) for a non-person caller.
    CookBook { caller: Option<u16> },
}

impl SpecialPanelRequest {
    /// The `Dialog` operand 5 kind (`5..=15`) corresponding to this panel.
    #[must_use]
    pub const fn kind(&self) -> u8 {
        match self {
            Self::DowntownLotPicker => 5,
            Self::WardrobeShop { .. } => 6,
            Self::VacationLotPicker { .. } => 7,
            Self::OldTownLotPicker { .. } => 8,
            Self::PetPicker { .. } => 9,
            Self::CallNeighbor { .. } => 10,
            Self::StudioTownLotPicker { .. } => 11,
            Self::SpellBook { .. } => 12,
            Self::MagicTownLotPicker { .. } => 13,
            Self::CharmTransform { .. } => 14,
            Self::CookBook { .. } => 15,
        }
    }

    /// Subject/caller object ID associated with this panel request, if any.
    #[must_use]
    pub const fn caller_object(&self) -> Option<u16> {
        match *self {
            Self::WardrobeShop { person, .. } | Self::CharmTransform { person } => Some(person),
            Self::PetPicker { pet } => Some(pet),
            Self::SpellBook { caller } | Self::CookBook { caller } => caller,
            Self::DowntownLotPicker
            | Self::VacationLotPicker { .. }
            | Self::OldTownLotPicker { .. }
            | Self::CallNeighbor { .. }
            | Self::StudioTownLotPicker { .. }
            | Self::MagicTownLotPicker { .. } => None,
        }
    }

    /// Whether this panel is a dismiss-only reference modal (Spellbook / Cookbook).
    #[must_use]
    pub const fn is_dismiss_only(&self) -> bool {
        matches!(self, Self::SpellBook { .. } | Self::CookBook { .. })
    }

    /// Whether `response` is the matching response variant for this panel request.
    #[must_use]
    pub const fn accepts(&self, response: &SpecialPanelResponse) -> bool {
        match self {
            Self::DowntownLotPicker
            | Self::VacationLotPicker { .. }
            | Self::OldTownLotPicker { .. }
            | Self::StudioTownLotPicker { .. }
            | Self::MagicTownLotPicker { .. } => matches!(response, SpecialPanelResponse::Lot(_)),
            Self::CallNeighbor { .. } => matches!(response, SpecialPanelResponse::Neighbor(_)),
            Self::WardrobeShop { .. } | Self::PetPicker { .. } | Self::CharmTransform { .. } => {
                matches!(response, SpecialPanelResponse::Selection { .. })
            }
            Self::SpellBook { .. } | Self::CookBook { .. } => {
                matches!(response, SpecialPanelResponse::Dismissed)
            }
        }
    }
}

/// The player's response to a [`SpecialPanelRequest`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SpecialPanelResponse {
    /// Lot chosen in a neighborhood destination picker (kinds 5, 7, 8, 11, 13),
    /// or `None` if cancelled / closed without picking a valid lot.
    Lot(Option<i16>),
    /// Neighbor ID chosen in the Phone / Call Neighbor picker (kind 10), or
    /// `None` (or `<= 0`) if cancelled.
    Neighbor(Option<i16>),
    /// Outfit, charm costume, or pet body index chosen in a 3D preview picker
    /// (kinds 6, 9, 14). `accepted == true` packs `-2` (`0xfffe`, True branch);
    /// `accepted == false` packs `-1` (`0xffff`, False branch).
    Selection { accepted: bool, index: i16 },
    /// Reference book modal closed (kinds 12 Spellbook and 15 Cookbook).
    Dismissed,
}

/// Covariant sink interface allowing inline reference modals (kinds 12 & 15,
/// `0x4518e2`, `0x451946`) inside `Machine::dialog` to invoke
/// `Player::special_panel` synchronously at any call depth (top-level threads
/// and synchronous `Run Tree By Name` callbacks) while keeping `Interpreter<'a>`
/// covariant in `'a`.
pub(crate) trait InlinePanelSink: std::fmt::Debug {
    /// Invokes the player synchronously for an inline book request. Returns
    /// `true` when accepted (`Dismissed`) and `false` when unanswered/rejected
    /// (recording the [`crate::tick::TickError`] to unwind the tick).
    fn ask_inline(&self, request: SpecialPanelRequest) -> bool;

    /// Whether an inline book modal suspended this pass awaiting player input.
    fn has_unanswered(&self) -> bool;

    /// Takes any recorded unanswered inline modal error.
    fn take_unanswered(&self) -> Option<crate::tick::TickError>;
}

struct InlineSpecialPanelState<'p> {
    tick: u32,
    player: &'p mut dyn crate::tick::Player,
    answered: Vec<(SpecialPanelRequest, SpecialPanelResponse)>,
    unanswered: Option<crate::tick::TickError>,
}

/// Concrete per-pass [`InlinePanelSink`] wrapping a [`crate::tick::Player`].
pub(crate) struct InlineSpecialPanel<'p> {
    state: std::cell::RefCell<InlineSpecialPanelState<'p>>,
}

impl std::fmt::Debug for InlineSpecialPanel<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.state.borrow();
        f.debug_struct("InlineSpecialPanel")
            .field("tick", &state.tick)
            .field("answered", &state.answered.len())
            .field("has_unanswered", &state.unanswered.is_some())
            .finish()
    }
}

impl<'p> InlineSpecialPanel<'p> {
    pub(crate) fn new(tick: u32, player: &'p mut dyn crate::tick::Player) -> Self {
        Self {
            state: std::cell::RefCell::new(InlineSpecialPanelState {
                tick,
                player,
                answered: Vec::new(),
                unanswered: None,
            }),
        }
    }

    pub(crate) fn drain_answered(
        &self,
        out: &mut Vec<(SpecialPanelRequest, SpecialPanelResponse)>,
    ) {
        out.append(&mut self.state.borrow_mut().answered);
    }
}

impl InlinePanelSink for InlineSpecialPanel<'_> {
    fn ask_inline(&self, request: SpecialPanelRequest) -> bool {
        let mut state = self.state.borrow_mut();
        let shown = crate::tick::ShownSpecialPanel {
            tick: state.tick,
            request: request.clone(),
        };
        match state.player.special_panel(&shown) {
            Some(resp) if request.accepts(&resp) => {
                state.answered.push((request, resp));
                true
            }
            other => {
                state.unanswered = Some(crate::tick::TickError::UnansweredSpecialPanel {
                    shown,
                    given: other,
                });
                false
            }
        }
    }

    fn has_unanswered(&self) -> bool {
        self.state.borrow().unanswered.is_some()
    }

    fn take_unanswered(&self) -> Option<crate::tick::TickError> {
        self.state.borrow_mut().unanswered.take()
    }
}

/// The answers an ordinary dialog of this kind (operand 5) offers, as statuses,
/// or None for special panels (kinds 5..=15) and unknown kinds. From the
/// original's button setup (0x43601c, 0x436a52), as the old prototype read it
/// (legacy/crates/sims-vm/src/dialog/presentation.rs, `buttons`).
pub fn answers(kind: u8) -> Option<&'static [u8]> {
    match kind & 0x7f {
        // Kind 3 asks for text (`0x436a52`, `0x436c43..0x436c76`): one button
        // (FIRST / OK) plus a single-line text entry field; accepting copies
        // the text to global `[0x6e4ac0]` (`0x451a6b..0x451a85`) and takes
        // the true branch.
        0 | 3 | 4 => Some(&[FIRST]),
        1 => Some(&[FIRST, SECOND]),
        2 => Some(&[FIRST, SECOND, THIRD]),
        _ => None,
    }
}

/// Whether a record's dialog stops the game until it is answered (operand
/// 7 bit 7 clear; record byte 0x69).
pub fn modal(operands: &[u8; 8]) -> bool {
    operands[7] & 0x80 == 0
}

/// Whether a record only informs: it is answered once and is done (operand
/// 7 bit 0).
pub fn informs(operands: &[u8; 8]) -> bool {
    operands[7] & 1 != 0
}

impl Machine<'_, '_> {
    pub(crate) fn dialog(&mut self, operands: &[u8; 8]) -> Result<Flow, Trap> {
        let kind = operands[5] & 0x7f;
        let me = self.me;
        // `0x451562..0x45158d` runs unconditionally before the `informs` check
        // (`0x451593`) and the `kind` dispatch (`0x4515ae..0x4515b1`).
        let records = &mut self.world.dialogs.records;
        let mut found = records.iter().position(|record| record.caller == me);
        if let Some(index) = found {
            match records[index].status {
                SHOWN => {
                    records[index].status = DONE;
                    found = None;
                }
                DONE => found = None,
                _ => {}
            }
        }
        // `0x451593..0x4515a9`: when `informs` (operand 7 bit 0) is set, call
        // `0x4443ab` and take the true branch immediately. `0x4443ab` has
        // dedicated neighborhood-picker constructors for kinds 5, 7, 8, 11, 13
        // (skipping `0x43601c` / portrait formatting) and routes ordinary kinds
        // `0..=4` through `0x435d8a` + `0x43601c`.
        if informs(operands) {
            let record = Dialog {
                caller: me,
                operands: *operands,
                status: NEW,
            };
            match kind {
                0..=4 => {
                    self.dialog_portrait(operands)?;
                    self.world.dialogs.records.push(record);
                    return Ok(Flow::Branch(true));
                }
                5 | 7 | 8 | 11 | 13 => {
                    self.world.dialogs.records.push(record);
                    return Ok(Flow::Branch(true));
                }
                _ => {
                    return Err(Trap::unsupported(format!(
                        "Dialog kind {kind} (operand 5) with informs flag (operand 7 bit 0) is \
                         not ported (0x4443ab)"
                    )));
                }
            }
        }
        if kind > 15 {
            return Err(Trap::unsupported(format!(
                "Dialog kind {kind} (operand 5) is unknown, which is not ported (0x451552)"
            )));
        }
        match kind {
            5 => return self.dialog_lot_picker(5, false, |sp| &mut sp.downtown_lot),
            7 => return self.dialog_lot_picker(7, false, |sp| &mut sp.vacation_lot),
            8 => return self.dialog_lot_picker(8, false, |sp| &mut sp.old_town_lot),
            11 => return self.dialog_lot_picker(11, false, |sp| &mut sp.studio_lot),
            13 => return self.dialog_lot_picker(13, true, |sp| &mut sp.magic_lot),
            6 => return self.dialog_wardrobe(),
            14 => return self.dialog_charm_transform(),
            10 => return self.dialog_call_neighbor(),
            9 => return self.dialog_pet_picker(),
            12 => {
                let caller = self.me()?.person.is_some().then_some(me);
                return self.dialog_reference_book(SpecialPanelRequest::SpellBook { caller });
            }
            15 => {
                let caller = self.me()?.person.is_some().then_some(me);
                return self.dialog_reference_book(SpecialPanelRequest::CookBook { caller });
            }
            _ => {}
        }
        let record = Dialog {
            caller: me,
            operands: *operands,
            status: NEW,
        };
        let Some(index) = found else {
            self.dialog_portrait(operands)?;
            self.world.dialogs.records.push(record);
            return Ok(Flow::Yield);
        };
        let status = self.world.dialogs.records[index].status;
        // The record's own text, before the acknowledgment closes it.
        let text = if status == FIRST {
            self.world.dialogs.take_text(me)
        } else {
            None
        };
        let records = &mut self.world.dialogs.records;
        if (FIRST..=THIRD).contains(&status) {
            records[index].status = DONE;
        }
        let temp = usize::from((operands[7] >> 4) & 7);
        Ok(match status {
            NEW | SHOWN => Flow::Yield,
            FIRST => {
                // 0x451a6b..0x451a85: a text-entry dialog's text goes from
                // its record to the global the game reads it from.
                if kind == 3
                    && let Some(slot) = self.dialog_text
                {
                    *slot.borrow_mut() = text.unwrap_or_default();
                }
                Flow::Branch(true)
            }
            SECOND => {
                if kind == 2 {
                    self.set_temp(temp, 0)?;
                }
                self.world.dialogs.declined = -1;
                Flow::Branch(false)
            }
            THIRD => {
                if kind == 2 {
                    self.set_temp(temp, 1)?;
                }
                Flow::Branch(false)
            }
            _ => Flow::Branch(true),
        })
    }

    /// Kinds 5 (`reg+0xea`), 7 (`reg+0xec`), 8 (`reg+0xf2`), 11 (`reg+0xee`),
    /// and 13 (`reg+0xf0`) at `0x4515b3..0x451656`: if the slot is 0, arm it
    /// to -1 and yield (except kind 13 when `magic_picker_blocked` / `[0x6f2a58]+0xf8`
    /// is set at `0x451628..0x451634`, which yields without arming `-1`);
    /// otherwise copy the picked lot into `temp 0`, clear the slot to 0, and
    /// take the true branch.
    fn dialog_lot_picker(
        &mut self,
        kind: u8,
        check_magic_blocked: bool,
        slot: impl FnOnce(&mut SpecialPanels) -> &mut i16,
    ) -> Result<Flow, Trap> {
        let Some(panels) = self.special_panels else {
            return Err(Trap::unsupported(format!(
                "Dialog kind {kind} (operand 5) requires Interpreter::special_panels (0x451552)"
            )));
        };
        let value = {
            let mut panels = panels.borrow_mut();
            let blocked = check_magic_blocked && panels.magic_picker_blocked;
            let field = slot(&mut panels);
            let value = *field;
            if value == 0 {
                if !blocked {
                    *field = -1;
                }
                return Ok(Flow::Yield);
            }
            *field = 0;
            value
        };
        self.set_temp(0, value)?;
        Ok(Flow::Branch(true))
    }

    /// Kind 6 (`0x451657..0x4516f8`): Wardrobe / Clothing Shop picker
    /// (`reg+0xf4`, `+0xf6`, `+0xf8`).
    fn dialog_wardrobe(&mut self) -> Result<Flow, Trap> {
        if self.me()?.person.is_none() {
            return Err(Trap::native(0x1c, "object is not a person"));
        }
        let Some(panels) = self.special_panels else {
            return Err(Trap::unsupported(
                "Dialog kind 6 (operand 5) requires Interpreter::special_panels (0x451657)".into(),
            ));
        };
        let me = self.me;
        let mode = *self
            .me()?
            .temps
            .first()
            .ok_or_else(|| Trap::native(2, "temp out of range"))?;
        let outcome = {
            let mut sp = panels.borrow_mut();
            match sp.wardrobe_caller {
                None => {
                    sp.wardrobe_status = mode;
                    sp.wardrobe_caller = Some(me);
                    None
                }
                Some(owner) if owner == me => {
                    let index = sp.wardrobe_index;
                    let accepted = sp.wardrobe_status == SPECIAL_PANEL_ACCEPTED;
                    sp.wardrobe_status = 0;
                    sp.wardrobe_caller = None;
                    Some((index, accepted))
                }
                Some(_) => {
                    sp.wardrobe_status = 0;
                    sp.wardrobe_caller = None;
                    Some((0, false))
                }
            }
        };
        match outcome {
            None => Ok(Flow::Yield),
            Some((index, accepted)) => {
                self.set_temp(0, index)?;
                Ok(Flow::Branch(accepted))
            }
        }
    }

    /// Kind 14 (`0x4516f9..0x451799`): Magic Charm Transform picker
    /// (`reg+0xf4`, `+0xf6`, `+0xfc`).
    fn dialog_charm_transform(&mut self) -> Result<Flow, Trap> {
        if self.me()?.person.is_none() {
            return Err(Trap::native(0x1c, "object is not a person"));
        }
        let Some(panels) = self.special_panels else {
            return Err(Trap::unsupported(
                "Dialog kind 14 (operand 5) requires Interpreter::special_panels (0x4516f9)".into(),
            ));
        };
        let me = self.me;
        let input = *self
            .me()?
            .temps
            .first()
            .ok_or_else(|| Trap::native(2, "temp out of range"))?;
        let outcome = {
            let mut sp = panels.borrow_mut();
            match sp.charm_caller {
                None => {
                    sp.wardrobe_index = input;
                    sp.charm_caller = Some(me);
                    None
                }
                Some(owner) if owner == me => {
                    let index = sp.wardrobe_index;
                    let accepted = sp.wardrobe_status == SPECIAL_PANEL_ACCEPTED;
                    sp.wardrobe_index = 0;
                    sp.charm_caller = None;
                    Some((index, accepted))
                }
                Some(_) => {
                    sp.wardrobe_index = 0;
                    sp.charm_caller = None;
                    Some((0, false))
                }
            }
        };
        match outcome {
            None => Ok(Flow::Yield),
            Some((index, accepted)) => {
                self.set_temp(0, index)?;
                Ok(Flow::Branch(accepted))
            }
        }
    }

    /// Kind 10 (`0x45179a..0x45181b`): Phone / Call Neighbor picker (`reg+0xe8`).
    fn dialog_call_neighbor(&mut self) -> Result<Flow, Trap> {
        let neighbor_id = self
            .me()?
            .person
            .as_ref()
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?
            .data
            .get(PERSON_NEIGHBOR)
            .copied()
            .unwrap_or(0);
        let Some(panels) = self.special_panels else {
            return Err(Trap::unsupported(
                "Dialog kind 10 (operand 5) requires Interpreter::special_panels (0x45179a)".into(),
            ));
        };
        let value = {
            let mut sp = panels.borrow_mut();
            let v = sp.call_neighbor;
            if v == 0 {
                sp.call_neighbor = neighbor_id.wrapping_neg();
                return Ok(Flow::Yield);
            }
            sp.call_neighbor = 0;
            v
        };
        if value > 0 {
            self.set_temp(0, value)?;
            Ok(Flow::Branch(true))
        } else {
            Ok(Flow::Branch(false))
        }
    }

    /// Kind 9 (`0x45181c..0x4518e1`): Unleashed Pet Adoption / Buy Pet picker
    /// (`reg+0x100` in [`sims_sim::Dialogs::declined`], `reg+0x104`, `reg+0x108`).
    fn dialog_pet_picker(&mut self) -> Result<Flow, Trap> {
        let stack_object = self.frame()?.stack_object;
        let pet_id = u16::try_from(stack_object)
            .ok()
            .filter(|&id| {
                id > 0
                    && self
                        .world
                        .objects
                        .get(&id)
                        .is_some_and(|o| o.person.is_some())
            })
            .ok_or_else(|| Trap::native(0x1c, "stack object is not a person"))?;
        let Some(panels) = self.special_panels else {
            return Err(Trap::unsupported(
                "Dialog kind 9 (operand 5) requires Interpreter::special_panels (0x45181c)".into(),
            ));
        };
        let outcome = {
            let mut sp = panels.borrow_mut();
            match sp.pet_target {
                None => {
                    sp.pet_target = Some(pet_id);
                    None
                }
                Some(owner) if owner == pet_id => {
                    let index = self.world.dialogs.declined;
                    let accepted = sp.pet_status == SPECIAL_PANEL_ACCEPTED;
                    sp.pet_target = None;
                    if !accepted {
                        self.world.dialogs.declined = -1;
                    }
                    Some((index, accepted))
                }
                Some(_) => {
                    sp.pet_target = None;
                    self.world.dialogs.declined = -1;
                    Some((0, false))
                }
            }
        };
        match outcome {
            None => Ok(Flow::Yield),
            Some((index, accepted)) => {
                self.set_temp(0, index)?;
                Ok(Flow::Branch(accepted))
            }
        }
    }

    /// Kinds 12 (Spellbook, `0x4518e2`) and 15 (Cookbook, `0x451946`): open
    /// modal `0x5107dc(person, mode)` synchronously inside `Dialog` and always
    /// take the true branch on the same tick.
    fn dialog_reference_book(&mut self, request: SpecialPanelRequest) -> Result<Flow, Trap> {
        if self.in_both_ways {
            return Err(Trap::unsupported(format!(
                "Dialog kind {} (inline reference book) while an animator refresh is pending \
                 cannot run speculatively in both-ways mode (0x4518e2, 0x451946)",
                request.kind()
            )));
        }
        if let Some(inline) = self.inline_special_panel {
            self.interpreter().refresh_family_panel(self.world);
            if inline.ask_inline(request) {
                return Ok(Flow::Branch(true));
            }
            return Ok(Flow::Yield);
        }
        Ok(Flow::Branch(true))
    }

    /// The portrait an ordinary dialog's record shows, built as the
    /// record is made (0x4443ab, 0x435d8a, then 0x43601c), before it joins
    /// the registry. The icon mode is operand 7's bits 1 to 3 (0x436279):
    ///
    /// - mode 0 (0x436308): the type the dialog's text found, or else the
    ///   type the definition of the object the stack object names stands
    ///   for, when it is on the lot (a tile's group master's, 0x45728d).
    ///   The record's strings are formatted (0x44bf1a, from 0x436219) with
    ///   a place for a type (`[ebp-0x24]`), which mode 0 reads first
    ///   ([`Machine::dialog_text_type`]);
    /// - mode 2 (0x4362f4): the type of the neighbor record the stack
    ///   object names (0x425afe: 0x4256f4, record +8);
    /// - modes 1 and 4 to 7 show no person (the type stays 0 from
    ///   0x436271), and mode 3 shows a picture of the type's
    ///   (0x4362ca, 0x436362).
    ///
    /// A type that is a person (definition +0x12 is 2, 0x4575d2) has its
    /// entry in the interface's table of person types looked up by GUID
    /// (0x4572af, 0x4e9753), and 0x4e92a8 builds its first image when the
    /// entry has none: 0x4e8c5d draws the first person of that type on
    /// the lot (0x4e9608 walks the lot's people, +0x84). With none, it
    /// makes one (0x4e9652: the factory 0x440b2d, [`crate::Interpreter::create_person`]),
    /// finds it a tile from the house view's centre (0x4347f0 from
    /// 0x4a677c) and puts it there (virtual function 0x88), draws it,
    /// and removes it at once (0x44123f, [`crate::Interpreter::remove_now`]).
    /// The table holds every person type the catalog had when the game
    /// started (0x4e8b3d) plus every person type made while the game ran
    /// (`0x4265fd` → `0x4e8a3a`).
    ///
    /// Which entries have their image is kept in [`sims_sim::World::portraits`],
    /// which entries have slot 1's dirty byte (`+0x18`) set is kept in
    /// [`sims_sim::World::dirty_portraits`], and which writable files have had
    /// `BMP_` 2002 saved during this run (`0x4e938c` → `0x4e8d2e` → `0x4e9000`)
    /// is kept in [`sims_sim::World::saved_portraits`]. Only the dialog's
    /// builds are counted. The household's panel draws the family's portraits
    /// too, so a family member's type with nobody on the lot fails loudly
    /// whenever the dialog would otherwise create a temporary person.
    ///
    /// The put is [`crate::Interpreter::portrait_put_plan`]: the search from the
    /// house view's centre pick (an input, [`crate::Interpreter::view_centre`],
    /// bounds-checked and un-rotated as in `0x434891` and `0x43491c`) followed
    /// by [`crate::Interpreter::put_person`] when the tile is uniquely known or
    /// all reachable candidate tiles produce identical post-removal state.
    /// When the winning definition's file holds an embedded or persisted
    /// `BMP_` 2002 (`0x4e9338`, [`crate::program::LibraryData::has_portrait_bitmap`]
    /// / [`sims_sim::World::generated_portrait_2002`] /
    /// [`sims_sim::World::saved_portraits`]) or the character was made during
    /// the session (`Make New Character`), `dialog_portrait` delegates directly
    /// to the full `0x4e92a8` path ([`Machine::ui_effect_portrait_for_guid`]).
    /// When no tile is found from the given view centre (or from every interior
    /// start when no view centre is given), the temporary person is removed
    /// unput (`0x4e9706`) with its Init/RNG side effects kept and the portrait
    /// left uncached; it fails loudly only when placement depends on an
    /// unmodeled detail or an unknown view centre where some starts find a tile
    /// and others do not. The rest of the put (the rooms, `0x440385`, and the
    /// tiles, `0x4330d7`) is taken to be undone by the removal: **unverified**.
    pub(crate) fn dialog_portrait(&mut self, operands: &[u8; 8]) -> Result<(), Trap> {
        let stack_object = self.frame()?.stack_object;
        let mode = (operands[7] >> 1) & 7;
        // The record's strings are formatted in every mode, before the
        // mode is read (0x436219 to 0x436265; mode 4 one more, 0x4362c0).
        let text_type = self.dialog_text_type(operands, mode)?;
        let guid = match mode {
            0 => match text_type {
                Some(guid) => guid,
                None => return Ok(()),
            },
            2 => match self.world.neighbors.get(stack_object) {
                Some(record) => record.guid,
                None => return Ok(()),
            },
            _ => return Ok(()),
        };
        if self.world.portraits.contains(&guid) {
            return Ok(());
        }
        // 0x43639e -> 0x4575d2: Dialog verifies the winning definition is a
        // person before calling 0x4e9753 / 0x4e92a8. When this GUID was made
        // during the session via Make New Character (registered in 0x6f2698
        // via 0xe0 -> 0x4e8add) OR its definition's IFF already holds an
        // embedded or persisted BMP_ 2002 (0x4e9338), run the full 0x4e92a8
        // portrait path (avoiding factory/CRT RNG draws on a clean slot with
        // embedded BMP_ 2002, and handling dirty-rebuild fallback to 0x4e9338).
        let is_person = crate::interpreter::object_definition(self.catalog, self.world, guid)
            .is_some()
            && self.definition_words(guid)?[TYPE] == PERSON_TYPE;
        if is_person
            && self.in_portrait_table(guid)?
            && (self.world.made_portrait_head.contains_key(&guid) || self.has_portrait_2002(guid))
        {
            return self.ui_effect_portrait_for_guid(guid, "a dialog's portrait");
        }
        if !self.listed_person_type(guid)? {
            return Ok(());
        }
        // 0x4e92e5 -> 0x4e92f2: a dirty slot runs 0x4e8c5d(index, 1, 0)
        // (save flag 0) before falling through to 0x4e9338 / 0x4e938c.
        if self.world.dirty_portraits.contains(&guid) {
            self.dialog_render_catalog_portrait(guid, false)?;
        }
        if self.world.portraits.contains(&guid) {
            return Ok(());
        }
        if self.has_portrait_2002(guid) {
            self.world.portraits.insert(guid);
            self.world.dirty_portraits.remove(&guid);
            return Ok(());
        }
        self.dialog_render_catalog_portrait(guid, true)?;
        Ok(())
    }

    /// Runs `0x4e8c5d(index, 1, save_bitmap)` on the catalog-person Dialog
    /// fallback path (no embedded `BMP_` 2002 yet): honors `0x4e8cc6`
    /// writability, `0x4e8d02` → `0x4e725f` `"HEAD"` binding checks when
    /// appearance/bone metadata is supplied, and `0x4e8d2e` → `0x4e9000`
    /// `BMP_` 2002 persistence before `remove_now`, while preserving the
    /// household and no-tile safety checks for synthetic tests.
    fn dialog_render_catalog_portrait(&mut self, guid: u32, save_bitmap: bool) -> Result<(), Trap> {
        let on_lot_id = self.world.people.iter().copied().find(|id| {
            self.world
                .objects
                .get(id)
                .is_some_and(|object| object.guid == guid)
        });
        if let Some(person_id) = on_lot_id {
            if self.has_portrait_render_metadata(self.world, guid) {
                let can_render = crate::primitives::ui_effect::can_render_person_portrait(
                    self.catalog,
                    self.program,
                    self.world,
                    person_id,
                    guid,
                    false,
                    "a dialog's portrait",
                )?
                .unwrap_or(false);
                if !can_render {
                    return Ok(());
                }
            }
            self.world.portraits.insert(guid);
            self.world.dirty_portraits.remove(&guid);
            if save_bitmap
                && self.is_portrait_file_writable(guid)
                && let Some(file_key) = self.portrait_file(guid)
            {
                self.world.generated_portrait_2002.insert(file_key);
                self.world.saved_portraits.insert(guid);
            }
            return Ok(());
        }
        // 0x4e8cc6 -> 0x4067b3 -> 0x4174dc: off-lot rendering only calls
        // 0x4e9652 when the winning definition's file is writable.
        if !self.is_portrait_file_writable(guid) {
            return Ok(());
        }
        let interpreter = self.interpreter();
        let unsupported = |fault| {
            Trap::unsupported(format!(
                "making a person of type 0x{guid:08X} for a dialog's portrait (0x4e9652): \
                 {fault}"
            ))
        };
        // On a copy of the lot and of the machine's cells (the sounds
        // the person's Init plays, the objects deleted), kept only when
        // the whole build is done: a build that fails leaves nothing
        // behind (the original removes the person on every path,
        // 0x4e8fdb, 0x4e9706).
        let mut copy = self.world.clone();
        let cells = crate::both_ways::Cells::of(&interpreter);
        let built = cells.on(&interpreter);
        let words = self.definition_words(guid)?;
        if words[crate::factory::word::TYPE] != 2 || words[crate::factory::word::GROUP] != 0 {
            // 0x440b6f checks OBJD group (`+0x14`) BEFORE person type (`+0x12`)
            // and before the pet expansion check (`0x440d63`): a grouped or
            // non-person definition runs the group/object factory, fails the
            // cXPerson cast at 0x4e96b7, and stays registered at 0x4e96c3.
            let _ = built.try_create(&mut copy, guid).map_err(unsupported)?;
            if !cells.same_refresh(&crate::both_ways::Cells::of(&interpreter)) {
                return Err(Trap::unsupported(format!(
                    "making an object of type 0x{guid:08X} for a dialog's portrait (0x4e9652) \
                     changed the refresh pending, which is not ported"
                )));
            }
            cells.keep(&interpreter, self.world, copy);
            return Ok(());
        }
        // 0x440d63 -> 0x440dd5 -> 0x4e969d: a pet disallowed by the installed
        // expansions mask is refused before any construction.
        if self.interpreter().is_refused_pet(self.world, guid) {
            return Ok(());
        }
        let Some(id) = built
            .try_create_person(&mut copy, guid)
            .map_err(unsupported)?
        else {
            // 0x4e969d: factory returned 0 (e.g. refused pet). Keep any side
            // effects, leave portrait uncached, return.
            if !cells.same_refresh(&crate::both_ways::Cells::of(&interpreter)) {
                return Err(Trap::unsupported(format!(
                    "making a person of type 0x{guid:08X} for a dialog's portrait (0x4e9652) \
                     changed the refresh pending, which is not ported"
                )));
            }
            cells.keep(&interpreter, self.world, copy);
            return Ok(());
        };
        // The put, its callbacks and the removal run the new person's
        // scripts after the factory returned, one creation deeper, as
        // Create New Object Instance's tail does
        // ([`crate::MAX_CREATION_DEPTH`]).
        let tail = crate::Interpreter {
            creation_depth: interpreter.creation_depth.saturating_add(1),
            ..interpreter
        };
        let plan = cells
            .on(&tail)
            .portrait_put_plan(&mut copy, id, "a dialog's portrait")
            .map_err(|fault| fault.trap)?;
        let finish_at = |tile: Option<[i32; 2]>,
                         placed: bool,
                         mut lot: sims_sim::World,
                         run_cells: crate::both_ways::Cells|
         -> Result<(sims_sim::World, crate::both_ways::Cells), Trap> {
            let run = run_cells.on(&tail);
            if let Some(pos) = tile {
                run.put_person(&mut lot, id, pos, 1)?;
            }
            let can_render = if !placed {
                false
            } else if self.has_portrait_render_metadata(&lot, guid) {
                crate::primitives::ui_effect::can_render_person_portrait(
                    self.catalog,
                    self.program,
                    &mut lot,
                    id,
                    guid,
                    false,
                    "a dialog's portrait",
                )?
                .unwrap_or(false)
            } else {
                true
            };
            if placed && can_render {
                // 0x4e8d14 caches the portrait and clears dirty, and 0x4e8d2e ->
                // 0x4e9000 stages BMP_ 2002 BEFORE removing the temporary person.
                lot.portraits.insert(guid);
                lot.dirty_portraits.remove(&guid);
                if save_bitmap && let Some(file_key) = self.portrait_file(guid) {
                    lot.generated_portrait_2002.insert(file_key);
                    lot.saved_portraits.insert(guid);
                }
            }
            // Both normal completion (0x4e8fdb) and no-tile failure (0x4e9706)
            // remove the temporary person immediately and keep its Init/RNG side
            // effects.
            run.remove_now(&mut lot, id).map_err(unsupported)?;
            // The refresh pending is the caller's to keep, and a build
            // that changed it is not ported.
            if !run_cells.same_refresh(&crate::both_ways::Cells::of(&interpreter)) {
                return Err(Trap::unsupported(format!(
                    "making a person of type 0x{guid:08X} for a dialog's portrait (0x4e9652) \
                     changed the refresh pending, which is not ported"
                )));
            }
            Ok((lot, run_cells))
        };
        let (final_world, final_cells) = match plan {
            crate::placement::PortraitPutPlan::NoTile => finish_at(None, false, copy, cells)?,
            crate::placement::PortraitPutPlan::FastPlaced => finish_at(None, true, copy, cells)?,
            crate::placement::PortraitPutPlan::Exact(pos) => {
                finish_at(Some(pos), true, copy, cells)?
            }
            crate::placement::PortraitPutPlan::Candidates(positions) => {
                let first = finish_at(Some(positions[0]), true, copy.clone(), cells.copy())?;
                let first_lot = crate::both_ways::LotSnapshot::of(&first.0);
                for &pos in &positions[1..] {
                    let next = finish_at(Some(pos), true, copy.clone(), cells.copy())?;
                    if crate::both_ways::LotSnapshot::of(&next.0) != first_lot
                        || !first.1.same(&next.1)
                    {
                        return Err(Trap::unsupported(
                            "a dialog's portrait puts a person on a tile searched for from the \
                             house view's centre (0x4e96dd, 0x4347f0, 0x4a677c; \
                             `Lot::set_view_centre`), and with no view centre given the placement \
                             outcome depends on which tile the search picks"
                                .into(),
                        ));
                    }
                }
                first
            }
            crate::placement::PortraitPutPlan::Starts { starts, reason } => {
                let run_start = |from: [i32; 2]| -> Result<_, Trap> {
                    let mut lot = copy.clone();
                    let run_cells = cells.copy();
                    let tile = run_cells
                        .on(&tail)
                        .search(
                            &mut lot,
                            id,
                            from,
                            1,
                            crate::placement::PORTRAIT_SEARCH_RULES,
                        )
                        .map_err(|f| f.trap)?;
                    let (mut lot, run_cells) = finish_at(tile, tile.is_some(), lot, run_cells)?;
                    if !save_bitmap
                        && !lot.portraits.contains(&guid)
                        && self.has_portrait_2002_in(&lot, guid)
                    {
                        lot.portraits.insert(guid);
                        lot.dirty_portraits.remove(&guid);
                    }
                    Ok((lot, run_cells))
                };
                let first = run_start(starts[0])?;
                let first_lot = crate::both_ways::LotSnapshot::of(&first.0);
                for &from in &starts[1..] {
                    let Ok(next) = run_start(from) else {
                        return Err(Trap::unsupported(reason));
                    };
                    if crate::both_ways::LotSnapshot::of(&next.0) != first_lot
                        || !first.1.same(&next.1)
                    {
                        return Err(Trap::unsupported(reason));
                    }
                }
                first
            }
        };
        final_cells.keep(&interpreter, self.world, final_world);
        Ok(())
    }

    /// Whether a `BMP_` 2002 portrait was saved during play into the resource
    /// file holding `guid` (`0x4e904e..0x4e90ab`, `0x4e926a..0x4e9287`): each
    /// runtime-made character has its own dedicated `User%05d.iff`, while
    /// catalog definitions sharing a file share any `BMP_` 2002 written to it.
    pub(crate) fn file_has_saved_portrait(&self, guid: u32) -> bool {
        self.file_has_saved_portrait_in(self.world, guid)
    }

    pub(crate) fn file_has_saved_portrait_in(&self, world: &sims_sim::World, guid: u32) -> bool {
        if world.characters.made.contains_key(&guid) {
            return world.saved_portraits.contains(&guid);
        }
        self.catalog.object(guid).is_some_and(|entry| {
            world.saved_portraits.iter().any(|&saved| {
                !world.characters.made.contains_key(&saved)
                    && self
                        .catalog
                        .object(saved)
                        .is_some_and(|other| other.resource == entry.resource)
            })
        })
    }

    /// Whether type `guid` is in the interface's table of person types
    /// (0x4e9753, which gives its place, or -1): the table holds every
    /// person type the catalog had when the game started (0x4e8b3d, setting
    /// `[0x6f26a4] = 1` at `0x4e8a32`) plus every person type made while the
    /// game ran (`0x4265fd` calls `0x4e8a3a`, which appends new person types
    /// at `0x4e8add`).
    pub(crate) fn listed_person_type(&self, guid: u32) -> Result<bool, Trap> {
        Ok(
            crate::interpreter::object_definition(self.catalog, self.world, guid).is_some()
                && self.definition_words(guid)?[TYPE] == PERSON_TYPE,
        )
    }

    /// The strings a dialog's record loads, from STR# 301 of the running
    /// code's file (0x4360b8 then 0x416920, 0x47028b, then 0x4369de), in
    /// the order they are formatted (0x44bf1a, 0x436219 to 0x436265): the
    /// buttons' labels its kind (operand 5) loads (0x436175: kinds 0, 3
    /// and 4 operand 3, kind 1 operands 4 and 3, kind 2 operands 0, 4 and
    /// 3), formatted in the order operand 3, 4, 0; then the title
    /// (operand 6) and the message (operand 2). A string is named by its
    /// number from 1. In mode 4, operand 1's string comes last.
    ///
    /// A string that is number 0, that the file lacks or that is empty is
    /// left out: 0x4369de puts in its place the default the caller gives
    /// (0x436a21 to 0x436a35), a button's label from STR# 142 of
    /// `GameData/UIText.iff` (0x435fee, 0x43600a), or else "Missing
    /// string!!!" (0x6c29bc). The formatter reads them too, so they are
    /// left out only when the labels are known to hold no `$`
    /// ([`crate::Program::labels_hold_no_token`]); otherwise a dialog with
    /// one fails loudly.
    ///
    /// The table is read in the application's language: the table's
    /// language byte is the interface's +0x64 less one (0x4702b1 to
    /// 0x4702bb), and 0x4704fa reads that language's strings, with no
    /// other to fall back on. The port reads US English (language 1,
    /// [`crate::program::LibraryData::strings`]), the recorded install's (its
    /// registry has `SIMS_LANGUAGE` USEnglish, which 0x4f2ddc to 0x4f2df8
    /// read after `SIMS_OTHERLANGUAGE`; the interface's +0x64 for it is
    /// **unverified**). An install in another language is not supported:
    /// its strings may hold other tokens.
    ///
    /// The table is the one the original's loader finds
    /// ([`crate::program::LibraryData::loaded_strings`]): the resource of the
    /// ID, its entries in the loader's order. The loader's other ways are
    /// not ported, and fail loudly when the dialog names a string: a
    /// table it reads otherwise, such as one whose entries have a language
    /// and none is US English, which it reads again for English (0x47006b
    /// to 0x4700d0; [`crate::program::LibraryData::unported_strings`]), and a
    /// file with no STR# 301 but a legacy CST 301, which it reads instead
    /// (0x4702c7; [`crate::program::LibraryData::legacy_strings`]).
    /// Loads string table `table` of the running code's file as `0x47028b`
    /// with argument 3 zero loads it (`loaded_strings`, falling back to
    /// `strings`), failing loudly when the table uses an unported loader
    /// path (`unported_strings`) or falls back to a legacy CST resource
    /// (`legacy_strings`).
    pub(crate) fn string_table(&self, table: u16, what: &str) -> Result<Option<&[String]>, Trap> {
        let owner = self.owner(self.frame()?)?;
        let Some(library) = self.program.libraries.get(&owner) else {
            return Ok(None);
        };
        let strings = match library.loaded_strings.get(&table) {
            Some(loaded) => loaded.as_deref(),
            None => library.strings.get(&table).map(Vec::as_slice),
        };
        if let Some(why) = library.unported_strings.get(&table) {
            return Err(Trap::unsupported(format!(
                "{what} STR# {table} {why}: not ported"
            )));
        }
        if strings.is_none() && library.legacy_strings.contains(&table) {
            return Err(Trap::unsupported(format!(
                "{what} file has no STR# {table} but a legacy CST {table}, which the \
                 original's loader reads instead (0x4702c7, 0x47018e to 0x4701e6): not ported"
            )));
        }
        Ok(strings)
    }

    pub(crate) fn dialog_strings(&self, operands: &[u8; 8]) -> Result<Vec<String>, Trap> {
        const TABLE: u16 = 301;
        // Mode 4 formats operand 1's string too, after the others
        // (0x436297 to 0x4362c0, through 0x4369de as they are).
        let mode_4: &[usize] = if (operands[7] >> 1) & 7 == 4 {
            &[1]
        } else {
            &[]
        };
        let buttons: &[usize] = match operands[5] & 0x7f {
            0 | 3 | 4 => &[3],
            1 => &[3, 4],
            2 => &[3, 4, 0],
            _ => &[],
        };
        let named = buttons
            .iter()
            .chain(&[6, 2])
            .chain(mode_4)
            .any(|&operand| operands[operand] != 0);
        let strings = if named {
            self.string_table(TABLE, "a dialog's")?
        } else {
            None
        };
        let mut texts = Vec::new();
        for &operand in buttons.iter().chain(&[6, 2]).chain(mode_4) {
            let text = usize::from(operands[operand])
                .checked_sub(1)
                .and_then(|index| strings?.get(index))
                .filter(|text| !text.is_empty());
            match text {
                Some(text) => texts.push(text.clone()),
                None if !self.program.labels_hold_no_token => {
                    return Err(Trap::unsupported(
                        "a dialog's string is its default (0x4369de, 0x436a21 to 0x436a35), \
                         a button's label from STR# 142 of `GameData/UIText.iff` (0x435fee, \
                         0x43600a), and the labels are not known to hold no token: not ported"
                            .into(),
                    ));
                }
                None => {}
            }
        }
        Ok(texts)
    }

    /// Formats `text` through the original's string formatter (0x44bf1a),
    /// returning the formatted text and the portrait type (`[ebp+0x14]`)
    /// that `$Object` or `$Neighbor` wrote. The passes run in this order,
    /// each over the text the one before left:
    ///
    /// 1. `$FamilyAssets:N` (0x6e5080; 0x44bf66 to 0x44c031): local N
    ///    names a family (0x425d69), whose assets (0x410271) replace the
    ///    token; otherwise it stays ([`Machine::family_assets`]);
    /// 2. `$Family` (0x6e5070; 0x44c034 to 0x44c0f7): the family of the
    ///    neighbor record the stack object names (record word 61,
    ///    0x4256f4, 0x425d69) replaces it with its name (0x410241);
    ///    otherwise it stays ([`Machine::family_name`]);
    /// 3. `$Me` (0x6e5060; 0x44c0fc): the running object's name (the
    ///    formatter's `this` is the record's object, 0x436200);
    /// 4. `$Object` (0x6e5050, from 0x6c407c; 0x44c155 to 0x44c1af): the
    ///    name and type of the object the stack object names (frame +4),
    ///    when there is one; otherwise the token stays (0x44c183 to
    ///    0x44c1a6);
    /// 5. `$Local` ([`Machine::locals_written`]);
    /// 6. `$Attrib`, `$NameAttrib`, `$NameLocal` and `$TokenNameLocal`
    ///    ([`Machine::object_passes`], 0x44c280 to 0x44c590);
    /// 7. `$NeighborLocal` ([`Machine::neighbor_locals`]);
    /// 8. `$Neighbor` (0x6e5090, from 0x6c4054; 0x44c65f to 0x44c6e8): the
    ///    name and type of the neighbor record the stack object names
    ///    (0x425afe), when there is one; otherwise the token stays. It
    ///    comes after `$Object`'s, so it wins in a string that holds both;
    /// 9. `$CatalogLocal`, `$FameTitleLocal` and `$Grade`
    ///    ([`Machine::table_passes`], 0x44c6ea to 0x44c8c4);
    /// 10. `$TimeLocal` ([`Machine::time_locals`]);
    /// 11. the career's: `$JobOffer`, `$JobDesc` and `$Job` ([`CAREER`];
    ///     [`Machine::career_passes`], 0x44c966).
    ///
    /// Every pass but `$Family`'s, `$Me`'s, `$Object`'s and `$Neighbor`'s
    /// reads its token with numbers ([`local_token`]), and each searches
    /// again from one past the place it last found (`inc` before each
    /// 0x44caf6 or 0x4558a0). The passes write text and read the running
    /// object, the locals, the lot's objects, inventories, families and
    /// the career and fame tables, and are taken to change nothing else
    /// (**unverified**); the one that would, `$TokenNameLocal`'s adding an
    /// inventory, fails loudly.
    ///
    /// The names are the type's catalog name (0x4573d9, 0x4061e3,
    /// [`Machine::catalog_name`]), replaced as [`name_pass`] does it.
    ///
    /// When `exact_text` is true (as for an Add/Change Action String entry
    /// added to a pie menu, whose formatted label is kept), a career token
    /// whose text is not known fails loudly instead of being left for the
    /// interface to present.
    pub(crate) fn format_text(
        &self,
        mut text: String,
        what: &str,
        exact_text: bool,
    ) -> Result<Formatted, Trap> {
        let stack_object = self.frame()?.stack_object;
        let object = u16::try_from(stack_object)
            .ok()
            .and_then(|id| self.world.objects.get(&id))
            .map(|object| object.guid);
        let neighbor = self.world.neighbors.get(stack_object).map(|r| r.guid);
        text = self.family_assets(text, what)?;
        self.family_name(&text, what)?;
        if text.contains("$Me") {
            let name = self.catalog_name(self.me()?.guid)?;
            text = name_pass(text, "$Me", name.as_deref(), what, "0x44c13e")?;
        }
        let mut portrait = None;
        if let Some(guid) = object.filter(|_| text.contains("$Object")) {
            portrait = Some(guid);
            let name = self.catalog_name(guid)?;
            text = name_pass(text, "$Object", name.as_deref(), what, "0x44c1ca")?;
        }
        text = self.locals_written(text, what)?;
        text = self.object_passes(text, what)?;
        self.neighbor_locals(&text, what)?;
        if let Some(guid) = neighbor.filter(|_| text.contains("$Neighbor")) {
            portrait = Some(guid);
            let name = self.catalog_name(guid)?;
            text = name_pass(text, "$Neighbor", name.as_deref(), what, "0x44c6ba")?;
        }
        text = self.table_passes(text, what)?;
        text = self.time_locals(text, what)?;
        text = self.career_passes(text, what, exact_text)?;
        Ok(Formatted { text, portrait })
    }

    /// The type a dialog of icon mode 0 shows (None for the other modes):
    /// the type the formatter ([`Machine::format_text`]) finds in the
    /// record's strings ([`Machine::dialog_strings`]), each formatted in
    /// turn with the same place for it (`[ebp-0x24]`, cleared at
    /// 0x43620d), so the last one found is kept; or, with none found, the
    /// type the stack object's definition stands for
    /// ([`Machine::master_type`], 0x436308 to 0x43634d). The strings are
    /// formatted in every mode, before the mode is read, so a pass that
    /// fails, fails in every mode.
    pub(crate) fn dialog_text_type(
        &self,
        operands: &[u8; 8],
        mode: u8,
    ) -> Result<Option<u32>, Trap> {
        let stack_object = self.frame()?.stack_object;
        let object = u16::try_from(stack_object)
            .ok()
            .and_then(|id| self.world.objects.get(&id))
            .map(|object| object.guid);
        // Mode 4's last string is formatted with no place for a type
        // (0x4362ba pushes 0), but only mode 0 reads the place.
        let mut found = None;
        for text in self.dialog_strings(operands)? {
            let formatted = self.format_text(text, "a dialog's", false)?;
            if formatted.portrait.is_some() {
                found = formatted.portrait;
            }
        }
        if mode != 0 {
            return Ok(None);
        }
        if found.is_some() {
            return Ok(found);
        }
        // Mode 0 shows, when nothing was found, the type the stack object's
        // definition stands for (0x436308 to 0x43634d).
        match object {
            Some(guid) => self.master_type(guid),
            None => Ok(None),
        }
    }

    /// The type of the definition type `guid`'s definition stands for
    /// ([`crate::Program::master_definition`], 0x45728d through 0x43ae0a):
    /// its own for a definition alone, its group's master's for a tile.
    /// None for a tile whose group has no master: mode 0 then has no type
    /// and shows no portrait (0x436345 to 0x43634d leave the place null).
    fn master_type(&self, guid: u32) -> Result<Option<u32>, Trap> {
        // A runtime-made character is a standalone person definition whose own
        // OBJD carries `guid` (not its template's GUID).
        if self.world.characters.made.contains_key(&guid) {
            return Ok(Some(guid));
        }
        let definition = self.definition(guid)?;
        let master = self
            .program
            .master_definition(definition.resource, definition.chunk)
            .map_err(Trap::invalid)?;
        Ok(master.map(|words| {
            u32::from(words[crate::factory::word::GUID] as u16)
                | u32::from(words[crate::factory::word::GUID + 1] as u16) << 16
        }))
    }

    /// The catalog name the formatter writes for type `guid` (0x4573d9,
    /// 0x457d3b, 0x4061e3), or `None` when it is not known.
    ///
    /// `0x4061e3` checks for a legacy `CATS` resource of definition word 41's
    /// ID first, then loads the `CTSS` table in the app's language (US English,
    /// language 1, via `0x470ca7(0, 0)` and `0x471343`, matching
    /// [`crate::program::loaded_order`]) and reads slot 1 (`0x471411(1, -1)`)
    /// as the name (slot 2 is the description). When slot 1 is empty or absent,
    /// `0x4061e3` tries every language for a person (`0x470ca7(1, 0)`,
    /// `0x47145f(1, 0)`) and `0x457d3b` falls back to the definition's own
    /// name (`0x457db4`): none of those fallbacks nor `CATS` are ported, so
    /// they return `None` and fail loudly when a token needs the name.
    fn catalog_name(&self, guid: u32) -> Result<Option<String>, Trap> {
        // `0x44b0a8..0x44b0fc`: characters created by Make New Character take
        // their name from global `[0x6e4ac0]` (the last kind 3 text dialog).
        if let Some(names) = self.character_names
            && let Some(name) = names.borrow().get(&guid)
            && !name.is_empty()
        {
            return Ok(Some(name.clone()));
        }
        Ok(self
            .catalog_entries(guid)?
            .and_then(|loaded| loaded.into_iter().next())
            .filter(|name| !name.is_empty()))
    }

    /// The catalog description `$CatalogLocal` writes for type `guid`
    /// (0x4573de: 0x457d3b's string at +0xc, slot 2 of the table
    /// 0x4061e3 loads, `0x471411(2, -1)`), or why it is not known: a
    /// character Make New Character made, whose strings are not ported; a
    /// table whose name ([`Machine::catalog_name`]) is not known, as the
    /// fallbacks that would load it again are not ported; or a table with
    /// no second entry. An empty description is written as it is.
    fn catalog_description(&self, guid: u32) -> Result<Result<String, String>, Trap> {
        if self.world.characters.made.contains_key(&guid)
            || self
                .character_names
                .is_some_and(|names| names.borrow().contains_key(&guid))
        {
            return Ok(Err(format!(
                "type 0x{guid:08X} is a character Make New Character made, whose catalog \
                 strings are not ported"
            )));
        }
        let Some(loaded) = self.catalog_entries(guid)? else {
            return Ok(Err(format!(
                "type 0x{guid:08X} has no catalog strings read as ported (a legacy CATS \
                 table, or none, 0x4061e3)"
            )));
        };
        if loaded.first().is_none_or(String::is_empty) {
            return Ok(Err(format!(
                "type 0x{guid:08X} has no catalog name, so the strings are loaded again in a \
                 way not ported (0x4061e3, 0x470ca7)"
            )));
        }
        Ok(loaded.into_iter().nth(1).ok_or_else(|| {
            format!("type 0x{guid:08X}'s catalog strings have no description (0x471411)")
        }))
    }

    /// The US English entries of type `guid`'s catalog string table, in
    /// the loader's order (see [`Machine::catalog_name`]), or None for a
    /// legacy `CATS` table or none.
    fn catalog_entries(&self, guid: u32) -> Result<Option<Vec<String>>, Trap> {
        let table = self.definition_words(guid)?[CATALOG_STRINGS] as u16;
        let definition = self.definition(guid)?;
        let Some(library) = self.program.libraries.get(&definition.resource) else {
            return Ok(None);
        };
        if library.legacy_catalog_strings.contains(&table) {
            return Ok(None);
        }
        if let Some(why) = library.unported_catalog_strings.get(&table) {
            return Err(Trap::unsupported(format!(
                "catalog string table {table} {why} (0x4061e3, 0x470ca7): not ported"
            )));
        }
        let Some(entries) = library.catalog_strings.get(&table) else {
            return Ok(None);
        };
        let mut loaded: Vec<String> = Vec::new();
        let mut run = None;
        let mut place = 0;
        for (language, text) in entries {
            let lang = (*language).max(1);
            if run != Some(lang) {
                run = Some(lang);
                place = 0;
            }
            if lang == 1 {
                loaded.insert(place.min(loaded.len()), text.clone());
                place += 1;
            }
        }
        Ok(Some(loaded))
    }

    /// Local `n` of the running tree, read by the formatter at `at` for
    /// `token`: fails loudly when it was never written
    /// ([`Machine::check_local`]).
    fn formatter_local(&self, n: usize, what: &str, token: &str, at: &str) -> Result<i16, Trap> {
        self.check_local(n).map_err(|trap| {
            Trap::unsupported(format!("{what} `{token}:{n}` (0x44bf1a, {at}): {trap}"))
        })?;
        Ok(self.frame()?.locals[n])
    }

    /// The catalog name of the lot object `id` names, as the formatter
    /// finds it (0x44c3a8 to 0x44c3cb, 0x44c43f to 0x44c468): an ID above
    /// 0 of an object there; None otherwise, and the token stays. A name
    /// that is not known fails loudly.
    fn object_name(
        &self,
        id: i16,
        what: &str,
        token: &str,
        at: &str,
    ) -> Result<Option<String>, Trap> {
        let Some(object) = u16::try_from(id)
            .ok()
            .filter(|&id| id > 0)
            .and_then(|id| self.world.objects.get(&id))
        else {
            return Ok(None);
        };
        match self.catalog_name(object.guid)? {
            Some(name) => Ok(Some(name)),
            None => Err(Trap::unsupported(format!(
                "{what} `{token}` is replaced by the name of type 0x{:08X}, which is not known \
                 (0x44bf1a, {at}, 0x4573d9): not ported",
                object.guid
            ))),
        }
    }

    /// `text` after the formatter's `$Local` pass (0x44c1f2 to 0x44c27d).
    /// Each token (0x6e5030), searched for from one past the last
    /// (0x44c25f), is read with its `:` and number, and an optional second
    /// `:` and number ([`local_token`], 0x44caf6). When the number is one
    /// of the running tree's locals (from 0, below the count the tree has,
    /// frame +6, compared signed), the token and what was read with it are
    /// replaced (0x4557c0) by the local's value in decimal (0x46f941,
    /// `%d` of the word sign-extended). Otherwise the token stays.
    fn locals_written(&self, text: String, what: &str) -> Result<String, Trap> {
        let count = self.frame()?.locals.len();
        local_pass(text, "$Local", what, "0x44c1f2", |n, _| {
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let value = self.formatter_local(n, what, "$Local", "0x44c240")?;
            Ok(Some(value.to_string()))
        })
    }

    /// `text` after the formatter's `$FamilyAssets` pass (0x44bf66 to
    /// 0x44c031). For each token (0x6e5080) whose number is one of the
    /// locals, the family the local names (0x425d69, by +0x10c) has its
    /// assets written in decimal (0x410271, 0x46f941, 0x4557c0): the funds
    /// and the lot's value for the family of the lot being played, its
    /// saved budget and architecture value for another (0x4272c5). Neither
    /// is ported (the port's families keep no budget, and the lot does not
    /// know its house number, neighborhood +0x164), so a token that names
    /// a family fails loudly. One that names none stays.
    fn family_assets(&self, text: String, what: &str) -> Result<String, Trap> {
        const TOKEN: &str = "$FamilyAssets";
        let count = self.frame()?.locals.len();
        local_pass(text, TOKEN, what, "0x44bf66", |n, _| {
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let id = self.formatter_local(n, what, TOKEN, "0x44bfb2")?;
            if self.world.families.iter().any(|f| f.id == i32::from(id)) {
                return Err(Trap::unsupported(format!(
                    "{what} `{TOKEN}:{n}` names family {id}, whose assets (0x44bf1a, 0x410271, \
                     0x4272c5) are not ported"
                )));
            }
            Ok(None)
        })
    }

    /// The formatter's `$Family` pass (0x44c034 to 0x44c0f7) on `text`.
    /// Each token (0x6e5070, found with no numbers, 0x4558a0) is replaced
    /// by the name (0x410241, 0x4557c0) of the family of the neighbor
    /// record the stack object names (0x4256f4; its word 61, +0xee,
    /// 0x425d69), which is also written to the formatter's out place +2
    /// (0x44c0e3). The port's families keep no name, so a text that holds
    /// the token fails loudly when there is such a family. Otherwise the
    /// token stays. It also finds what is left of `$FamilyAssets`.
    fn family_name(&self, text: &str, what: &str) -> Result<(), Trap> {
        if !text.contains("$Family") {
            return Ok(());
        }
        let stack_object = self.frame()?.stack_object;
        let Some(record) = self.world.neighbors.get(stack_object) else {
            return Ok(());
        };
        // A word the file did not save is 0 ([`sims_sim::neighbors::Neighbor::data`]).
        let id = record.data.get(PERSON_FAMILY).copied().unwrap_or(0);
        if self.world.families.iter().any(|f| f.id == i32::from(id)) {
            return Err(Trap::unsupported(format!(
                "{what} `$Family` is replaced by the name of family {id} (0x44bf1a, 0x410241, \
                 0x44c0cf), which the port does not keep: not ported"
            )));
        }
        Ok(())
    }

    /// `text` after the formatter's passes of the stack object's
    /// attributes and the running tree's locals (0x44c280 to 0x44c590),
    /// in their order. Each reads its token with a number ([`local_token`])
    /// and searches again from one past the place it found:
    ///
    /// 1. `$Attrib:N` (0x6e4fb0; 0x44c280): for N of 0 and up, the stack
    ///    object's attribute N (`+0x2c`, below the count `+0x30`, compared
    ///    signed) in decimal (0x46f941, 0x4557c0). The object is the one
    ///    the stack object names (above 0 and in the lot's list,
    ///    0x44c2a8 to 0x44c2ca), and with none the count is read through a
    ///    null (0x44c2dd): that faults;
    /// 2. `$NameAttrib:N` (0x6e4fd0; 0x44c330): the same attribute, which
    ///    faults the same way (0x44c381), names an object (0x44c3a8 to
    ///    0x44c3c3) whose type's name replaces the token (0x4573d9,
    ///    0x455750);
    /// 3. `$NameLocal:N` (0x6e4fe0; 0x44c3ff): local N names the object
    ///    (0x44c42d to 0x44c460) whose name replaces it;
    /// 4. `$TokenNameLocal:N` (0x6e4f80; 0x44c490): for local N, the
    ///    running object, cast to a person (0x44c4f6), or thrown error
    ///    0x1c when it is not one (0x44c57b to 0x44c58b), has the inventory
    ///    of its neighbor ID (data word 31, +0x5ca) looked up, and added
    ///    empty when there is none (0x42a8a1): that is not ported and
    ///    fails loudly. The token at the local's place (0x41f6fb: a word
    ///    from 0 below the count) names a type by its GUID (the token's
    ///    second dword, 0x43ac10), whose name replaces the token.
    ///
    /// Otherwise each token stays.
    fn object_passes(&self, text: String, what: &str) -> Result<String, Trap> {
        let frame = self.frame()?;
        let count = frame.locals.len();
        let stack = u16::try_from(frame.stack_object)
            .ok()
            .filter(|&id| id > 0)
            .and_then(|id| self.world.objects.get(&id));
        let attribute = |n: i32, token: &str, at: &str| -> Result<Option<i16>, Trap> {
            let Ok(n) = usize::try_from(n) else {
                return Ok(None);
            };
            let Some(object) = stack else {
                return Err(Trap::invalid(format!(
                    "{what} `{token}:{n}` reads the attribute count of the stack object, and \
                     there is none, so the original reads through a null (0x44bf1a, {at})"
                )));
            };
            Ok(object.attributes.get(n).copied())
        };
        let text = local_pass(text, "$Attrib", what, "0x44c280", |n, _| {
            Ok(attribute(n, "$Attrib", "0x44c2dd")?.map(|value| value.to_string()))
        })?;
        let text = local_pass(
            text,
            "$NameAttrib",
            what,
            "0x44c330",
            |n, _| match attribute(n, "$NameAttrib", "0x44c381")? {
                Some(id) => self.object_name(id, what, "$NameAttrib", "0x44c3cb"),
                None => Ok(None),
            },
        )?;
        let text = local_pass(text, "$NameLocal", what, "0x44c3ff", |n, _| {
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let id = self.formatter_local(n, what, "$NameLocal", "0x44c438")?;
            self.object_name(id, what, "$NameLocal", "0x44c468")
        })?;
        local_pass(text, "$TokenNameLocal", what, "0x44c490", |n, _| {
            const TOKEN: &str = "$TokenNameLocal";
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let Some(person) = self.me()?.person.as_ref() else {
                return Err(Trap::native(0x1c, "object is not a person"));
            };
            let neighbor = person.data.get(PERSON_NEIGHBOR).copied().unwrap_or(0);
            let Some(inventory) = self
                .world
                .neighbors
                .inventories
                .iter()
                .find(|inventory| inventory.neighbor == neighbor)
            else {
                return Err(Trap::unsupported(format!(
                    "{what} `{TOKEN}:{n}` looks up the inventory of neighbor {neighbor}, and \
                     there is none, so the original adds one (0x44bf1a, 0x42a8a1): not ported"
                )));
            };
            let index = self.formatter_local(n, what, TOKEN, "0x44c529")?;
            let guid = usize::try_from(index)
                .ok()
                .and_then(|index| inventory.items.get(index))
                .map_or(0, |item| item.guid);
            if crate::interpreter::object_definition(self.catalog, self.world, guid).is_none() {
                return Ok(None);
            }
            match self.catalog_name(guid)? {
                Some(name) => Ok(Some(name)),
                None => Err(Trap::unsupported(format!(
                    "{what} `{TOKEN}:{n}` is replaced by the name of type 0x{guid:08X}, which \
                     is not known (0x44bf1a, 0x44c552, 0x4573d9): not ported"
                ))),
            }
        })
    }

    /// `text` after the formatter's passes of the catalog, fame and grade
    /// tables (0x44c6ea to 0x44c8c4), in their order. Each reads its token
    /// with a number N that must be one of the running tree's locals, and
    /// searches again from one past the place it found:
    ///
    /// 1. `$CatalogLocal:N` (0x6e4fa0; 0x44c6ea): local N names an object
    ///    (0x44c72a to 0x44c75c) whose type's catalog description replaces
    ///    the token (0x4573de, 0x455750;
    ///    [`Machine::catalog_description`]);
    /// 2. `$FameTitleLocal:N` (0x6e4f90; 0x44c797): the fame object
    ///    (\[0x6de854\], which startup always makes, 0x40535e) gives the
    ///    title of local N's value (0x405241): from 0 to 10, entry N + 1
    ///    of the fame table ([`crate::Careers::fame`]); otherwise empty;
    /// 3. `$Grade:N` (0x6e5000; 0x44c861): N itself, not the local's
    ///    value, picks the grade name (0x4034ce): entry N of the grade
    ///    table ([`crate::Careers::grades`]) when it has one, else empty.
    ///
    /// Otherwise each token stays. A table that is not known fails loudly
    /// when a token needs it.
    fn table_passes(&self, text: String, what: &str) -> Result<String, Trap> {
        let count = self.frame()?.locals.len();
        let text = local_pass(text, "$CatalogLocal", what, "0x44c6ea", |n, _| {
            const TOKEN: &str = "$CatalogLocal";
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let id = self.formatter_local(n, what, TOKEN, "0x44c734")?;
            let Some(object) = u16::try_from(id)
                .ok()
                .filter(|&id| id > 0)
                .and_then(|id| self.world.objects.get(&id))
            else {
                return Ok(None);
            };
            match self.catalog_description(object.guid)? {
                Ok(description) => Ok(Some(description)),
                Err(why) => Err(Trap::unsupported(format!(
                    "{what} `{TOKEN}:{n}`: {why} (0x44bf1a, 0x4573de): not ported"
                ))),
            }
        })?;
        let text = local_pass(text, "$FameTitleLocal", what, "0x44c797", |n, _| {
            const TOKEN: &str = "$FameTitleLocal";
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let value = self.formatter_local(n, what, TOKEN, "0x44c7e6")?;
            let Ok(place) = usize::try_from(value) else {
                return Ok(Some(String::new()));
            };
            if place > 10 {
                return Ok(Some(String::new()));
            }
            let fame = self.program.careers.as_ref().map(|careers| &careers.fame);
            match fame {
                Some(LoadedStrings::Loaded(titles)) if titles.len() > 11 => {
                    Ok(Some(titles[place + 1].clone()))
                }
                _ => Err(Trap::unsupported(format!(
                    "{what} `{TOKEN}:{n}` writes fame title {value}, and the fame table \
                     (0x404e74, STR# 1 of the fame file, entries 1 to 11) is not known to hold \
                     it (0x44bf1a, 0x405241): not ported"
                ))),
            }
        })?;
        local_pass(text, "$Grade", what, "0x44c861", |n, _| {
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            match self.program.careers.as_ref().map(|careers| &careers.grades) {
                Some(LoadedStrings::Loaded(grades)) => {
                    Ok(Some(grades.get(n).cloned().unwrap_or_default()))
                }
                Some(LoadedStrings::Missing) => Ok(Some(String::new())),
                _ => Err(Trap::unsupported(format!(
                    "{what} `$Grade:{n}` writes a grade name, and the grade table (0x403f43, \
                     STR# 4097 of the Work set) is not known (0x44bf1a, 0x4034ce): not ported"
                ))),
            }
        })
    }

    /// The formatter's `$NeighborLocal` pass (0x44c590 to 0x44c65a) on
    /// `text`. Each token (0x6e4fc0), searched for from one past the last
    /// (0x44c643), is read with its `:` and number, and an optional second
    /// `:` and number ([`local_token`]). When the number is one of the
    /// running tree's locals (from 0, below the count the tree has, frame
    /// +6, compared signed), the local names a neighbor record (0x44c5f4,
    /// 0x4256f4) and the record's type is in the interface's table of
    /// person types (0x4572af, 0x4e9753), the token is replaced by the
    /// type's name from the interface's table (0x4e9c46, 0x4e893e, 0x455750),
    /// which is not ported, and fails loudly; a record whose type is not
    /// in the table ends the pass (0x44c616 to 0x44c653). Otherwise the
    /// token stays, and the `$Neighbor` pass finds it.
    pub(crate) fn neighbor_locals(&self, text: &str, what: &str) -> Result<(), Trap> {
        const TOKEN: &str = "$NeighborLocal";
        let locals = &self.frame()?.locals;
        let mut from = 0;
        while let Some(at) = text
            .get(from..)
            .and_then(|t| t.find(TOKEN))
            .map(|i| i + from)
        {
            let (number, _, _) = local_token(text.as_bytes(), at + TOKEN.len(), what, TOKEN)?;
            if let Ok(n) = usize::try_from(number)
                && n < locals.len()
            {
                self.check_local(n).map_err(|trap| {
                    Trap::unsupported(format!(
                        "{what} `$NeighborLocal:{n}` (0x44bf1a, 0x44c5f4): {trap}"
                    ))
                })?;
                if let Some(record) = self.world.neighbors.get(locals[n]) {
                    if !self.listed_person_type(record.guid)? {
                        break;
                    }
                    return Err(Trap::unsupported(format!(
                        "{what} `$NeighborLocal:{n}` is replaced by the name of type \
                         0x{:08X} from the interface's table (0x44bf1a, 0x4e9c46, 0x4e893e): \
                         not ported",
                        record.guid
                    )));
                }
            }
            from = at + 1;
        }
        Ok(())
    }

    /// `text` after the formatter's `$TimeLocal` pass (`0x44c8c4` to
    /// `0x44c965`). Each in-range local is read (`0x44c90b`); when its hour
    /// is in `[0, 24)` (`0x44c918`), the matched token (including any
    /// optional second `:digits`, `0x44caf6`) is replaced (`0x44c93e`) by
    /// the US English time string (`0x4a6ab1`, `0x5fe51e`) before the
    /// career pass runs, so `$Job*` sees the substituted text. Out-of-range
    /// indices and hours stay literal.
    fn time_locals(&self, text: String, what: &str) -> Result<String, Trap> {
        let count = self.frame()?.locals.len();
        local_pass(text, "$TimeLocal", what, "0x44c8c4", |n, _| {
            let Some(n) = in_locals(n, count) else {
                return Ok(None);
            };
            let hour = self.formatter_local(n, what, "$TimeLocal", "0x44c90b")?;
            Ok((0..24).contains(&hour).then(|| format_hour(hour)))
        })
    }

    /// `text` after the formatter's career passes (`$JobOffer`, `$JobDesc`
    /// and `$Job`, in that order, 0x44c966 to 0x44cae0). Each token found
    /// casts the running object to a person (0x44c9bc) and picks a career
    /// and a level:
    ///
    /// - with both numbers read ([`local_token`]; -1 is none, 0x44c9c4,
    ///   0x44c9cc) and both locals (0x44c9d9 to 0x44c9ef), the two locals'
    ///   values (0x44c9fc, 0x44ca0b);
    /// - with both read but not both locals, career 0 and the level last
    ///   stored (0x44ca23) in the formatter's portrait argument
    ///   (`[ebp+0x14]`): before any, the low word of the caller's pointer,
    ///   which is not known, and fails loudly unless there is no career 0;
    /// - with one missing, the person's career and level (data words 56
    ///   and 57, +0x5fc and +0x5fe).
    ///
    /// It then reads the person's gender (word 65, +0x60e, bit 0, 0x44ca27)
    /// whatever the numbers were, which faults for an object that is not
    /// a person. A career (0x404cb3, by ID) with the level (from 0, below
    /// its count, 0x44ca42 to 0x44ca65) writes its text
    /// ([`Machine::career_text`]): the offer (0x4035d0, 0x4557c0), the
    /// level's description (+0x3b4, 0x455750) or the level's title
    /// (0x4033d2, 0x4557c0). Otherwise the token stays.
    ///
    /// A text that is not known, or that holds its token past its first
    /// character (so the pass would never end, [`never_ends`]), fails
    /// loudly when `exact_text`; otherwise the token is left for the
    /// interface to present, which needs the texts to end their passes
    /// ([`crate::Program::career_texts_end`]).
    fn career_passes(
        &self,
        mut text: String,
        what: &str,
        exact_text: bool,
    ) -> Result<String, Trap> {
        let count = self.frame()?.locals.len();
        let data = self.me()?.person.as_ref().map(|person| &person.data);
        let word = |data: &Vec<i16>, word: usize| {
            data.get(word)
                .copied()
                .ok_or_else(|| Trap::invalid(format!("a person has no data word {word}")))
        };
        let mut stored_level: Option<i16> = None;
        let mut left = false;
        for (kind, token) in CAREER.into_iter().enumerate() {
            let left_before = left;
            text = local_pass(text, token, what, "0x44c966", |first, second| {
                let mut career = 0;
                let mut level = stored_level;
                if first != -1 && second != -1 {
                    if let (Some(n1), Some(n2)) =
                        (in_locals(first, count), in_locals(second, count))
                    {
                        career = self.formatter_local(n1, what, token, "0x44c9fc")?;
                        level = Some(self.formatter_local(n2, what, token, "0x44ca0b")?);
                    }
                } else if let Some(data) = data {
                    career = word(data, JOB)?;
                    level = Some(word(data, JOB_LEVEL)?);
                }
                let Some(data) = data else {
                    return Err(Trap::invalid(format!(
                        "{what} text holds a career token (`$JobOffer`, `$JobDesc`, `$Job`), \
                         whose pass casts the object running the tree to a person (0x44bf1a, \
                         0x44c9bc) and reads it (0x44ca27): it is not one, so the original \
                         faults ({token})"
                    )));
                };
                if level.is_some() {
                    stored_level = level;
                }
                let female = word(data, GENDER)? & 1 != 0;
                let written = match level {
                    Some(level) => self.career_text(kind, career, level, female),
                    None => match self.program.careers.as_ref() {
                        Some(careers)
                            if !careers.list_unknown
                                && !careers.iter().any(|c| c.id == i32::from(career)) =>
                        {
                            Ok(None)
                        }
                        _ => Err(format!(
                            "its level is the low word of the formatter's portrait argument \
                             (0x44ca23), a pointer the caller passed, for career {career}"
                        )),
                    },
                };
                // A `$JobOffer` or `$JobDesc` left for the interface holds
                // `$Job`, which a later pass finds: when that pass writes
                // text, the token left would not be presented as it is.
                if left_before && matches!(written, Ok(Some(_))) {
                    return Err(Trap::unsupported(format!(
                        "{what} text holds `{token}`, which writes text, and an earlier career \
                         token whose text is not known was left for the interface, which this \
                         pass may find (0x44bf1a, 0x44ca9f to 0x44cad3): not ported"
                    )));
                }
                let why = match written {
                    Ok(Some(name)) if !never_ends(token, &name) => return Ok(Some(name)),
                    Ok(None) => return Ok(None),
                    Ok(Some(name)) => format!(
                        "it is replaced by {name:?}, which holds it past its first character, \
                         so the pass never ends (0x44ca9f to 0x44cad3)"
                    ),
                    Err(why) => why,
                };
                if exact_text {
                    return Err(Trap::unsupported(format!(
                        "{what} text holds `{token}`, and {why} (0x44bf1a, 0x44c966): not ported"
                    )));
                }
                left = true;
                Ok(None)
            })?;
        }
        if left && !self.program.career_texts_end {
            return Err(Trap::unsupported(format!(
                "{what} text holds a career token, and the career texts are not known to hold \
                 none past their first character, which would never end its pass (0x44bf1a, \
                 0x44ca9f to 0x44cad3): not ported ({text:?})"
            )));
        }
        Ok(text)
    }

    /// The text career token `kind` ([`CAREER`]'s order) writes for career
    /// `id` at `level` (0x44ca32 to 0x44cab9), None when there is no such
    /// career or level (the token stays), or why it is not known.
    ///
    /// The career loader (0x403d64) fills the texts of the first 11
    /// careers of the list, 16 when the expansions word (+0x66, a signed
    /// word) is above 0, and 5 more when it is at least 0x20 (0x403f53 to
    /// 0x403f75), but not the one at place 10 (0x403f8f), from the string
    /// table of the career's ID (0x403fe5; [`crate::Career::strings`]). A
    /// career whose table loads takes, 0-based: entry 1 and 2 as the male
    /// and female offers (+0x5c, +0x68, 0x4040b0 to 0x4040fb); and for
    /// each of the first ten levels k (0x404347), entry 4 + 2k as the
    /// description (+0x3b4, 0x404315), and as the male and female titles
    /// (+0x54, +0xe0, through 128-byte copies, 0x40413b) entries 3 + 2k and
    /// 23 + k of the table of the ID plus 1000 ([`crate::Career::titles`];
    /// 0x40427a to 0x40430f), or entries 1003 + 2k and 1023 + k of the
    /// career's own when that one does not load (0x4041c8 to 0x404269). A
    /// level past the tenth, or of a career not loaded, keeps the CARR's
    /// male title (+0x54, [`sims_formats::career::Level::strings`] 0, read
    /// at 0x4035e7) and an empty female title, description and offers.
    ///
    /// `$JobOffer` writes the female offer for a woman when it is not
    /// empty, else the male one (0x4035d0), from its start pointer: an
    /// empty one is not known to have one (0x4557c0 would read a null).
    /// `$JobDesc` writes the description. `$Job` writes the female title
    /// for a woman when it is not empty, else the male one (0x4033d2).
    /// Not known: a table that is not read as ported, an entry the table
    /// does not have (the loader copies the null 0x4704fa gives), a loaded
    /// career with fewer than ten levels (the loader writes past them),
    /// and a title of 127 bytes or more, which the copies may cut.
    fn career_text(
        &self,
        kind: usize,
        id: i16,
        level: i16,
        female: bool,
    ) -> Result<Option<String>, String> {
        let careers = self.program.careers.as_ref().ok_or_else(|| {
            "there is no career table: the install has no work.iff, or has a Careers.txt, \
             whose loader (0x4036e8) is not ported"
                .to_owned()
        })?;
        if careers.list_unknown {
            return Err(
                "the career list is not known to be the original's: the Work resource set is \
                 not work.iff alone (0x404cb3)"
                    .to_owned(),
            );
        }
        let Some((place, career)) = careers
            .iter()
            .enumerate()
            .find(|(_, career)| career.id == i32::from(id))
        else {
            return Ok(None);
        };
        let expansions = self.program.expansions as i16;
        let mut filled = if expansions > 0 { 16 } else { 11 };
        if expansions >= 0x20 {
            filled += 5;
        }
        let table = if place < filled && place != 10 {
            match &career.strings {
                LoadedStrings::Loaded(table) => Some(table),
                LoadedStrings::Missing => None,
                LoadedStrings::Unknown => {
                    return Err(format!(
                        "career {id}'s string table is not read as ported (0x403fe5)"
                    ));
                }
            }
        } else {
            None
        };
        let entry = |table: &[String], at: usize| {
            table.get(at).cloned().ok_or_else(|| {
                format!(
                    "career {id}'s string table has no entry {at}, and the loader copies the \
                     null it gets (0x4704fa)"
                )
            })
        };
        // A copy into a fixed buffer of `size` bytes (0x46f748), which may
        // cut a text that does not fit with room to spare.
        let fits = |text: &str, size: usize| {
            if text.chars().count() >= size - 1 {
                return Err(format!(
                    "career {id}'s text {text:?} is {} bytes or more, which the loader's \
                     {size}-byte copy may cut (0x46f748)",
                    size - 1
                ));
            }
            Ok(())
        };
        if let Some(table) = table {
            // The loader fills the whole career before any token reads it
            // (0x403fe5 to 0x404347), so an entry any level lacks is not
            // known for every token, whatever level the token names. It
            // reads the name (entry 0, a 64-byte copy), the offers (1 and
            // 2), and for each of ten levels the table's own titles (3 + 2k
            // and 23 + k, 128-byte copies), the description (4 + 2k) and
            // the titles below.
            if career.levels.len() < 10 {
                return Err(format!(
                    "career {id} has {} levels, and the loader writes the texts of ten \
                     (0x404347)",
                    career.levels.len()
                ));
            }
            fits(&entry(table, 0)?, 0x40)?;
            for at in [1, 2].into_iter().chain((0..10).map(|k| 4 + 2 * k)) {
                entry(table, at)?;
            }
            for k in 0..10 {
                fits(&entry(table, 3 + 2 * k)?, 0x80)?;
                fits(&entry(table, 23 + k)?, 0x80)?;
            }
            let (titles, base) = match &career.titles {
                LoadedStrings::Loaded(titles) => (titles, 0),
                LoadedStrings::Missing => (table, 1000),
                LoadedStrings::Unknown => {
                    return Err(format!(
                        "career {id}'s title table (its ID plus 1000) is not read as ported \
                         (0x40404a)"
                    ));
                }
            };
            for k in 0..10 {
                fits(&entry(titles, base + 3 + 2 * k)?, 0x80)?;
                fits(&entry(titles, base + 23 + k)?, 0x80)?;
            }
        }
        let Some((k, record)) = usize::try_from(level)
            .ok()
            .and_then(|k| Some((k, career.levels.get(k)?)))
        else {
            return Ok(None);
        };
        match kind {
            0 => {
                let (male, woman) = match table {
                    Some(table) => (entry(table, 1)?, entry(table, 2)?),
                    None => (String::new(), String::new()),
                };
                let offer = if female && !woman.is_empty() {
                    woman
                } else {
                    male
                };
                if offer.is_empty() {
                    return Err(format!(
                        "career {id}'s offer is empty, and 0x4557c0 reads it from a start \
                         pointer that is not known to be one (0x4035d0, 0x44cab0)"
                    ));
                }
                Ok(Some(offer))
            }
            1 => match table {
                Some(table) if k < 10 => entry(table, 4 + 2 * k).map(Some),
                _ => Ok(Some(String::new())),
            },
            _ => {
                let (male, woman) = match (table, &career.titles) {
                    (Some(_), LoadedStrings::Loaded(titles)) if k < 10 => {
                        (entry(titles, 3 + 2 * k)?, entry(titles, 23 + k)?)
                    }
                    (Some(table), _) if k < 10 => {
                        (entry(table, 1003 + 2 * k)?, entry(table, 1023 + k)?)
                    }
                    _ => (record.strings[0].clone(), String::new()),
                };
                for title in [&male, &woman] {
                    fits(title, 0x80)?;
                }
                Ok(Some(if female && !woman.is_empty() {
                    woman
                } else {
                    male
                }))
            }
        }
    }

    fn set_temp(&mut self, temp: usize, value: i16) -> Result<(), Trap> {
        let object = self.me_mut()?;
        let slot = object
            .temps
            .get_mut(temp)
            .ok_or_else(|| Trap::native(2, "temp out of range"))?;
        *slot = value;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::may_hold_career_token;

    #[test]
    fn a_career_token_past_the_first_character_or_the_start_of_one_at_the_end() {
        for text in ["a $Job", "x$JobDesc:0", "Clerk $Jo", "B$", "$$Job"] {
            assert!(may_hold_career_token(text), "{text}");
        }
        for text in [
            "$Job",
            "B004MA$b_01",
            "business$g$c_01",
            "Clerk",
            "",
            "$JobOffer",
        ] {
            assert!(!may_hold_career_token(text), "{text}");
        }
    }
}
