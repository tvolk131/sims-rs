//! Dialog records' statuses and answers, and special panels: the requests and responses, and the panel shown inline.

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
pub(super) const PERSON_NEIGHBOR: usize = 31;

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
/// (legacy-final:crates/sims-vm/src/dialog/presentation.rs, `buttons`).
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
