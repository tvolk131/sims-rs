//! What a recording is: its legs, the player's inputs, the replies to dialogs and how the family
//! travels.

use super::*;

/// What the player did, before the update it is listed at.
#[derive(Debug, Clone, Copy)]
pub(super) enum Input {
    /// That one update runs in the options panel (the shell's own partial
    /// pass), then the panel goes back to live mode.
    Options,
    Pause,
    Unpause,
    /// The first entry of `object`'s pie menu, for `person`.
    Choose {
        person: u16,
        object: u16,
    },
    /// The entry of `object`'s pie menu whose name holds `text`, for
    /// `person`.
    Named {
        person: u16,
        object: u16,
        text: &'static str,
    },
    /// The entry of `object`'s pie menu that runs `routine`, for `person`.
    Routine {
        person: u16,
        object: u16,
        routine: u16,
    },
    /// Cancels `person`'s action of that unique number.
    Cancel {
        person: u16,
        uid: i32,
    },
    /// A portrait click: `person` becomes the selected Sim.
    Select {
        person: u16,
    },
    /// The panel's rotate button: the view's rotation becomes this, which
    /// the simulation reads (Find Location For's mode 5, `0x43491c`).
    Rotate(u8),
    /// A live-mode panel's own button: that panel opens.
    Panel(LivePanel),
    /// The recording's pie menu opened (true) or closed (false). The
    /// replay opens no menu of its own (a scene opens one for its frame
    /// only); while the recording's is open, the frames' interface passes
    /// run with the live panel held ([`Game::interface_frame`]).
    Menu(bool),
    /// `person`'s pie menu on `object` listed as the pointer reached it
    /// (`0x48c834`), with no menu opened or entry picked.
    List {
        person: u16,
        object: u16,
    },
    /// An animator refresh of `person` (`0x58da12` with 0) that the
    /// original's interface made and no input of the recording explains
    /// (`Lot::refresh_animator`).
    Refresh {
        person: u16,
    },
    /// The pointer reached the entry of the last listing (`List`) that
    /// runs `routine` (`0x48df28`), which checks it again for `person`.
    Highlight {
        person: u16,
        routine: u16,
    },
    /// `person` chooses the entry of the last listing that runs
    /// `routine`: the choice checks it again first (`0x5eb433` ->
    /// `0x48df28`) and queues the action as that check left it.
    Pick {
        person: u16,
        routine: u16,
    },
}

/// The player's answer to a special panel the lot shows.
#[derive(Debug, Clone, Copy)]
pub(super) enum Panel {
    /// The lot picker picks this house.
    Lot(i16),
    /// The selection panel (the outfit editor) takes entry `index`, or is
    /// cancelled.
    Selection { accepted: bool, index: i16 },
}

impl Panel {
    pub(super) fn response(self) -> SpecialPanelResponse {
        match self {
            Panel::Lot(house) => SpecialPanelResponse::Lot(Some(house)),
            Panel::Selection { accepted, index } => {
                SpecialPanelResponse::Selection { accepted, index }
            }
        }
    }
}

/// A recording of the original that scenes replay: the private capture
/// their screenshots come from. It starts from the neighborhood as the
/// recorded departure saved it, departs from the trip request recorded
/// (the hole's Jump In, the cab's), and runs each lot with the player's
/// input at the update it came in, in strict mode, so that the lot stays
/// in step with the recording (the legs' checks and the scenes' `streams`
/// hold it to that).
///
/// What the recording does not hold is given here: the host clock the
/// destination's streams are seeded from, the C runtime's stream after
/// the map screen, and the trip request's fields (the game keeps the
/// request outside the house file).
pub(super) struct Recording {
    pub(super) name: &'static str,
    /// The neighborhood's `UserData` at the departure, a plain ustar
    /// archive in SIMS_RATCHET, and its SHA-256.
    pub(super) archive: &'static str,
    pub(super) archive_sha256: &'static str,
    pub(super) home: u32,
    /// The home object that went, whose GUID leads the trip.
    pub(super) traveler: u16,
    /// The neighbor whose inventory the trip's call saved the traveler's
    /// state in.
    pub(super) saved: i16,
    /// Whether a tree asked for the trip, whose rest the trip home runs
    /// (`Lot::set_trip_request_from_tree`); otherwise the request has no
    /// tree behind it (`Lot::set_trip_request`).
    pub(super) from_tree: bool,
    /// The action serial the home lot had given when it left (the
    /// game's, which no save holds), if the recording logs it.
    pub(super) action_serial: Option<i32>,
    pub(super) host_clock: u32,
    pub(super) crt_at_departure: u32,
    /// The home objects whose types' instance lists the home lot is given
    /// as it loads, before the departure (`Lot::hold_instance_lists`): the
    /// game the archive was saved in had made them, and the game, not the
    /// lot, keeps them. Each trip carries them on to the next lot
    /// (docs/decisions/20261130-travel-carry-instance-lists.md).
    pub(super) held_lists: &'static [u16],
    /// The lots the recording runs, in order: the destination first,
    /// then, after each trip home, the next lot. Scenes name a leg by its
    /// house.
    pub(super) legs: &'static [Leg],
}

/// The player's answer to a dialog the lot shows, a notice's too.
pub(super) struct Reply {
    /// The update the dialog is shown in.
    pub(super) update: u32,
    /// The object that shows it.
    pub(super) caller: u16,
    /// The status of the button chosen (2 the first, 3 the second).
    pub(super) status: u8,
    /// Whether the player pressed the button while the dialog was open,
    /// so the wait check published its bitmap to global 12 (`0x4764fe`);
    /// a notice the recording answers with no press leaves it alone.
    pub(super) pressed: bool,
}

/// How the replay reaches a leg's lot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Via {
    /// The departure from the home lot (the recording's first leg only).
    Depart,
    /// A trip on from the leg before, which asked for it, to another
    /// destination; `host_clock` is the reading its streams are seeded
    /// from.
    On { host_clock: u32 },
    /// The trip home from the leg before, which asked for it.
    Home,
    /// The player left the leg before for the neighborhood view and
    /// opened this house from it: the game loads it in the game the
    /// earlier legs ran (`sims_vm::travel::HeldGame`), from the house file
    /// no save has written. `crt` is the C runtime's state the
    /// neighborhood view left, and `tree_bits` the saved frames whose
    /// arena words had bit 15 set as the original read them (`0x4746e4`),
    /// object then frame index: neither is in the files.
    Load {
        crt: u32,
        tree_bits: &'static [(u16, usize)],
    },
}

/// One lot of a recording, from its load.
pub(super) struct Leg {
    pub(super) house: u32,
    pub(super) via: Via,
    /// The updates after which the original drew a frame between updates
    /// (the capture's frame hook), counted from the lot's load; none for
    /// the default schedule. A frame's first draw snaps a walker's
    /// animation, so the lot's streams follow them.
    pub(super) frames: Option<&'static [u32]>,
    /// The player's input, by update from the lot's load.
    pub(super) inputs: &'static [(u32, Input)],
    /// The answer to every dialog the lot shows, notices included, in
    /// order. The lot asks for each (none is queued, whatever its save
    /// holds), and the replay gives the next answer only to the dialog
    /// it names; any other dialog, or an answer whose dialog ours does not
    /// show by its update, fails the replay.
    pub(super) answers: &'static [Reply],
    /// The answer to every special panel the lot shows, in order, by the
    /// update that shows it and the request it shows. The lot asks for
    /// each (none is queued), and another panel or update, or an answer
    /// whose panel ours does not show by its update, fails the replay.
    pub(super) panels: &'static [(u32, SpecialPanelRequest, Panel)],
    /// The update whose script asked for the trip to the next leg; none on
    /// the last.
    pub(super) asks_trip_at: Option<u32>,
    /// The update after which the lot left for the next leg, at or after
    /// the update whose script asked for the trip (the original runs on
    /// until its shell leaves), or the last update before the player
    /// went to the neighborhood view, when the next leg is a
    /// [`Via::Load`]; none on the last.
    pub(super) leaves_after: Option<u32>,
    /// Updates where the replay must hold the recording's tick and
    /// streams (as a scene's `streams`), checked as the replay passes
    /// them (update 0 at the load).
    pub(super) checks: &'static [(u32, [u32; 4])],
    /// The update from which the global stream is the port's, not the
    /// original's: the original's interface draws from it there and the
    /// port does not model that (the decision records name each). From
    /// it on, the checks and scenes hold the tick, the lot stream and the
    /// C runtime stream alone.
    pub(super) global_from: Option<u32>,
}

impl Leg {
    /// Whether the replay's words `got` hold the recording's `want` at
    /// update `at`.
    pub(super) fn holds(&self, at: u32, got: [u32; 4], want: [u32; 4]) -> bool {
        let skip = self.global_from.is_some_and(|from| at >= from);
        (0..4).all(|i| (skip && i == 2) || got[i] == want[i])
    }

    /// The frame schedule the lot is loaded with.
    pub(super) fn frames(&self) -> Frames {
        match self.frames {
            Some(after) => Frames {
                after: after.to_vec(),
                every: Vec::new(),
            },
            None => Frames::default(),
        }
    }
}
