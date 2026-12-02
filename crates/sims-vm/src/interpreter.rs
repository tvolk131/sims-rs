//! Running an object's script stack: stepping instructions, calling and
//! returning from trees, and branching.
//!
//! An object's thread is its stack of saved frames in [`World`]; the
//! interpreter keeps no state of its own. Ported from the old prototype's
//! `call`, `branch`, `current`, `dimensions` and `entry_pc`
//! (legacy/crates/sims-vm/src/lib.rs:1550-1800), without its observation,
//! native-suspension and retained-frame machinery.

use crate::fault::{Fault, Location, Trap};
use crate::primitives::ui_effect::UiEffectEvent;
use crate::program::{DEFINITION_WORDS, Library, Program, ProgramFast, Tree};
use crate::sounds::SoundEvent;
use sims_content::Catalog;
use sims_formats::behavior::{
    Behavior, FrameDimensionsError, Instruction, TreeScope, instruction_refused,
};
use sims_formats::inline_words::InlineWords;
use sims_formats::saved_objects::Frame;
use sims_sim::characters;
use sims_sim::{Object, World};
use std::cell::{Cell, RefCell};

mod frames;
mod machine;
mod step;
#[cfg(test)]
mod tests;

pub(crate) use frames::{PointerHalf, mark_frame_dirty, word};
use frames::{dimensions, entry_node};
pub(crate) use machine::object_definition;
use machine::{ActiveFrame, CachedOwner};
pub(crate) use step::can_push_behavior;
use step::run;

/// The deepest an object's stack may grow, counting saved frames.
pub const MAX_STACK: usize = 128;

/// Branch targets with special meaning. Targets above 250 other than these
/// are invalid (native error 0x44c).
const ERROR: u8 = 0xfd;
const RETURN_TRUE: u8 = 0xfe;
const RETURN_FALSE: u8 = 0xff;
const LAST_NODE: u8 = 0xfa;

/// The saved primitive state of a frame whose Run Tree By Name
/// instruction pushed a tree and waits for it to return.
pub(crate) const RAN_TREE: i32 = 1;

/// Where Random Number draws from.
///
/// The original keeps two streams and draws from whichever is installed at
/// 0x6e54ac. Outside the lot update that is the global stream; around the
/// lot update (0x46d553, called from 0x46d345) the lot stream is swapped in
/// and swapped back out afterwards (legacy/crates/sims-vm/src/rng.rs). The
/// interpreter does not track that swap, so the caller says which stream is
/// active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    /// [`World::lot_rng`], active while the lot updates.
    Lot,
    /// [`World::global_rng`], active everywhere else.
    Global,
}

/// The result of one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The thread has more to run.
    Running,
    /// The outermost frame returned this value and was popped.
    Returned(bool),
    /// The thread gave up the rest of its turn (Sleep, or an object removing
    /// itself). Its top frame stays on the instruction that yielded, which
    /// runs again on the object's next turn.
    Yielded,
}

/// What a primitive tells the interpreter to do next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    /// Take the true or the false branch.
    Branch(bool),
    /// Stop here and run this instruction again next turn.
    Yield,
    /// The primitive pushed a frame, which runs next.
    Pushed,
}

impl From<bool> for Flow {
    fn from(result: bool) -> Self {
        Self::Branch(result)
    }
}

/// Runs object scripts against a lot. It holds only what doesn't change
/// while scripts run: the linked code, the catalog, and the active random
/// stream.
/// An action running at once: the person whose queue it was put on, and
/// the action, which an action queued on that person while it runs is
/// copied over (0x45d5a5).
#[derive(Debug, Clone, Copy)]
pub(crate) struct AtOnce<'a> {
    pub person: u16,
    pub action: &'a RefCell<sims_formats::saved_objects::Interaction>,
}

#[derive(Debug, Clone, Copy)]
pub struct Interpreter<'a> {
    pub program: &'a Program,
    pub catalog: &'a Catalog,
    pub stream: Stream,
    /// Where to note each callback the lot asks of an object, or None to
    /// note nothing. See [`Asked`].
    pub asked: Option<&'a RefCell<Vec<Asked>>>,
    /// Where to note the ID of each object deleted, or None to note
    /// nothing. Play mode reads it to tell an object reset from a later
    /// one given the same ID ([`crate::play`]).
    pub deleted: Option<&'a RefCell<Vec<u16>>>,
    /// Where to note each request to the sound system, or None to note
    /// nothing. See [`crate::sounds`].
    pub sounds: Option<&'a RefCell<Vec<SoundEvent>>>,
    /// Where to note each UI highlight change requested by UI Effect
    /// (opcode 34, `0x44acff`), or None to note nothing. See [`UiEffectEvent`].
    pub ui_effects: Option<&'a RefCell<Vec<UiEffectEvent>>>,
    /// Where to note the levels whose rooms a room update counted, as
    /// bits (1 for level 1, 2 for level 2), or None to note nothing. The
    /// original builds the cutaway mask of every room on such a level at
    /// the end of the update (0x466c3c, at 0x466ef6), at the zoom of the
    /// moment, so the view reads it ([`crate::tick::Update::masks_rebuilt`]).
    pub masks_rebuilt: Option<&'a Cell<u8>>,
    /// How many creations this run is nested in: factories running a new
    /// object's Init or first turn, and the scripts a creation runs after
    /// its factory returns ([`crate::factory::MAX_CREATION_DEPTH`]). 0 for
    /// a run no creation started.
    pub creation_depth: u16,
    /// The pie menu's listing, while it checks an action (the original's
    /// three pointers at 0x6e5130, 0x6e50fc and 0x6e50f8 are set), through
    /// every tree the check runs, nested ones included: the action being
    /// checked, and the entries the check adds to the menu. None
    /// otherwise. Add/Change Action String reads and writes it.
    pub(crate) menu: Option<&'a RefCell<crate::orders::Checking>>,
    /// The person whose queued action runs at once, and that action, while
    /// its tree runs (the original's 0x6e5298 and 0x6e5294), through every
    /// tree it runs. None otherwise. See [`Machine::queue_action`].
    pub(crate) running_at_once: Option<AtOnce<'a>>,
    /// The people in the middle of letting go of an object (object flag
    /// 0x800, [`crate::forget`]), whom a broadcast it sets off skips. None
    /// outside one.
    pub(crate) letting_go: Option<&'a RefCell<std::collections::BTreeSet<u16>>>,
    /// The objects whose deletion has begun and that are not freed yet
    /// (object flag 0x40, set at 0x440fbc for a group's tiles and 0x441039
    /// for each object before people let go of it), which a reset reads
    /// ([`Interpreter::reset`], [`Interpreter::reset_person`]). None
    /// outside a deletion.
    pub(crate) deleting: Option<&'a RefCell<std::collections::BTreeSet<u16>>>,
    /// The house view's rotation, 0 to 3 (the scene at 0x6e5528, +0x84),
    /// which Generic Sims Call routine 12 reads. It is the player's
    /// choice, not the lot's, so it is an input here: [`Interpreter::new`]
    /// gives 0, and a booted lot passes its own
    /// ([`crate::boot::Lot::set_view_rotation`]).
    pub view_rotation: u8,
    /// The view-rotated tile at the centre of the house view (`0x4a7b58`
    /// cut to a tile by `0x433067`), which a dialog's portrait searches from
    /// for a tile to put a person on (`0x4e96dd`, `0x4347f0`). It is where
    /// the player's camera is, not the lot's, so it is an input like
    /// [`Interpreter::view_rotation`]: None (not known) from
    /// [`Interpreter::new`], and a booted lot passes its own
    /// ([`crate::boot::Lot::set_view_centre`]). The search checks the pick
    /// against the rotated lot's interior bounds with the midpoint fallback
    /// (`0x434891` to `0x4348fa`), undoes [`Interpreter::view_rotation`]
    /// (`0x43491c`), and clamps it (`0x4349e5`).
    pub view_centre: Option<[i8; 2]>,
    /// While a person's own tick runs its thread, the person and the
    /// animator refresh pending from its taking itself off the lot
    /// ([`crate::placement::Refreshing`]). None otherwise.
    pub(crate) refreshing: Option<&'a RefCell<crate::placement::Refreshing>>,
    /// While the scheduler's pass runs, the animator refreshes worked out
    /// for the people another's removal took off the lot in it, by ID
    /// (`Interpreter::refresh_before_removal`); each waits for the
    /// person's tick. None otherwise.
    pub(crate) taken_off:
        Option<&'a RefCell<std::collections::BTreeMap<u16, crate::placement::Pending>>>,
    /// Whether this is a person's animator refresh at its taking itself
    /// off the lot (`Interpreter::refresh_at_take_off`), where a timed
    /// event that would play a sound fails ([`crate::clip_events`]).
    pub(crate) take_off_refresh: bool,
    /// While a dialog's portrait searches for a tile from every start
    /// (`Interpreter::portrait_put`): a callback tree that runs must leave
    /// the lot and every cell as it found them, or it fails, since which
    /// callbacks the original runs depends on the start.
    pub(crate) callbacks_must_be_pure: bool,
    /// Shared last kind 3 text-prompt answer (`[0x6e4ac0]`, written by
    /// `0x451a6b..0x451a85`, read by Make New Character at `0x44b0a8`).
    pub dialog_text: Option<&'a RefCell<String>>,
    /// Catalog names assigned to characters created by Make New Character
    /// (`0x44b0e8`), consulted by [`Machine::catalog_name`] before template
    /// `CTSS` lookup.
    pub character_names: Option<&'a RefCell<std::collections::BTreeMap<u32, String>>>,
    /// Localized fallback name from `GameData/UIText.iff STR# 142[5]` used by
    /// Make New Character (`0x44b0bf..0x44b0d6`, `0x44b1a1..0x44b1b8`) when
    /// `dialog_text` is empty.
    pub default_character_name: Option<&'a str>,
    /// Active family's member GUIDs (`game + 0x10`, `0x42a2c1`, `0x445600`)
    /// when `world.globals[9]` is 0 (during boot after `clear_family()` and on
    /// unoccupied lots). `None` keeps the bare interpreter's fail-loudly guard
    /// when global 9 is 0.
    pub active_family: Option<&'a [u32]>,
    /// Optional co-op multiplayer VM context (`docs/vision.md`, "Multiplayer
    /// (v1)"). `None` in single-player, preserving 100% identical behavior.
    pub coop: Option<&'a RefCell<crate::coop::CoopVmContext>>,
    /// Registry special-panel slots (`cObjectRegistry +0xe8..=+0x10c`) used by
    /// `Dialog` kinds `5..=11, 13, 14` (`0x451552`, `0x4413e1..0x442320`) and
    /// `Generic Sims Call` routine 35 (`0x451142`).
    pub special_panels: Option<&'a RefCell<crate::primitives::dialog::SpecialPanels>>,
    /// Transient inline coordination sink for synchronous reference book modals
    /// (`Dialog` kinds 12 & 15, `0x4518e2`, `0x451946`) during `lot_update`.
    pub(crate) inline_special_panel:
        Option<&'a (dyn crate::primitives::dialog::InlinePanelSink + 'a)>,
    /// True inside speculative `both_ways` probes (`crate::both_ways::Cells::on`)
    /// where `inline_special_panel` is cleared so side-effectful inline books
    /// refuse loudly instead of silently skipping `Player::special_panel`.
    pub(crate) in_both_ways: bool,
    /// Direct reference to `Global.iff` cached from `program.libraries` to
    /// eliminate repeated `BTreeMap` lookups on global BHAV/BCON fetches.
    pub(crate) global_lib: Option<&'a Library>,
    /// Optional precomputed dense semi-global and duplicate-GUID index owned
    /// by [`crate::boot::Lot`].
    pub(crate) fast: Option<&'a ProgramFast>,
    /// Buy Mode `move_objects` cheat override (`false` by default). Only
    /// consulted by Buy Mode pickup/placement/delete operations (`crate::buy`);
    /// normal simulation ticks never set this.
    pub move_objects: bool,
    /// Whether the game's options show live picture-in-picture (options
    /// +4, `0x4cfe18`), which Special Effect reads (`0x44ab49`): it is the
    /// player's choice, not the lot's, so it is an input here.
    /// [`Interpreter::new`] gives true, as the running game holds it, and
    /// a booted lot passes its own outside co-op
    /// ([`crate::boot::Lot::set_live_pip`]).
    pub live_pip: bool,
    /// The prices the day's statistics work the architecture's value out
    /// with (0x47b006), from the lot's install
    /// ([`crate::lifecycle::LotPrices`]). None leaves the value as it was.
    pub(crate) architecture_prices: Option<&'a crate::lifecycle::LotPrices>,
    /// True while draining queued removals at the end of a full update
    /// (`0x442450`): another person still in [`World::removals`] will be
    /// deleted before any script or animator tick can observe it, so an
    /// off-lot reset (`0x45e977`) triggered during an earlier removal's
    /// `forget` broadcast cannot leave an observable pending refresh.
    pub(crate) draining_removals: bool,
    /// The floor patterns' categories by key, which a clip's footstep
    /// reads (0x4a1463; [`crate::footsteps`]), when given. None takes
    /// them from [`Interpreter::architecture_prices`], which a booted lot
    /// gives.
    pub floor_categories: Option<&'a std::collections::BTreeMap<u16, u8>>,
    /// The objects an interactive tick goes back to if a dialog stops it
    /// ([`crate::boot::Rollback`]): the scheduler's countdown changes the
    /// objects they share in place and notes the old registry word there.
    /// None outside an interactive [`crate::boot::Lot`] step.
    pub(crate) rollback: Option<&'a RefCell<crate::boot::Rollback>>,
    /// Specific `(object_id, tree_id, node)` comparisons where the caller has
    /// established from a recording that the overlapped `code_owner`
    /// (`cObjectModule*`) pointer's low 16-bit half is nonzero (unlike other
    /// objects on the same lot whose `HeapAlloc` block can land on a 64 KiB
    /// boundary, `0x63f91b`/`0x634f67`). When `None` (the default) or when
    /// `(self.me, tree_id, node)` is absent, `Expression` `== 0`/`!= 0` keeps
    /// a `PointerHalf::Low` uninitialized local unknown and traps;
    /// `PointerHalf::High` is always nonzero on 32-bit Windows regardless.
    pub nonzero_low_pointer_checks: Option<&'a std::collections::BTreeSet<(u16, u16, u16)>>,
}

/// One call of the original's "run this object's function" (0x422d46):
/// the object and the function's place in its callback table. The call is
/// noted whether or not the object has a tree for the function. Tests
/// compare the list with the calls a trace of the original shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asked {
    pub object: u16,
    pub function: usize,
}

impl<'a> Interpreter<'a> {
    /// The floor patterns' categories a footstep reads
    /// ([`Interpreter::floor_categories`]).
    pub(crate) fn floor_categories(&self) -> Option<&'a std::collections::BTreeMap<u16, u8>> {
        self.floor_categories
            .or_else(|| self.architecture_prices.map(|p| p.floor_categories()))
    }

    pub fn new(program: &'a Program, catalog: &'a Catalog, stream: Stream) -> Self {
        Self {
            program,
            catalog,
            stream,
            asked: None,
            deleted: None,
            sounds: None,
            ui_effects: None,
            masks_rebuilt: None,
            creation_depth: 0,
            menu: None,
            running_at_once: None,
            letting_go: None,
            deleting: None,
            view_rotation: 0,
            view_centre: None,
            refreshing: None,
            taken_off: None,
            take_off_refresh: false,
            callbacks_must_be_pure: false,
            dialog_text: None,
            character_names: None,
            default_character_name: None,
            active_family: None,
            coop: None,
            special_panels: None,
            inline_special_panel: None,
            in_both_ways: false,
            global_lib: program.libraries.get(&program.global),
            fast: None,
            move_objects: false,
            live_pip: true,
            architecture_prices: None,
            draining_removals: false,
            floor_categories: None,
            rollback: None,
            nonzero_low_pointer_checks: None,
        }
    }

    /// Resolves the camera rotation (`0..=3`) for `object` (a Sim or lot
    /// object). In single-player (`self.coop.is_none()`), returns
    /// [`Self::view_rotation`] unchanged. In co-op mode, uses the rotation of
    /// the player who has `object` selected (or owns its activity), falling
    /// back to the host's rotation.
    pub(crate) fn view_rotation_for_object(&self, world: &World, object: u16) -> u8 {
        match self.coop {
            Some(coop) => coop.borrow().resolve_camera_rotation(world, object, None),
            None => self.view_rotation,
        }
    }

    /// Notes a request to the sound system ([`crate::sounds`]).
    pub(crate) fn sound(&self, event: SoundEvent) {
        if let Some(sounds) = self.sounds {
            sounds.borrow_mut().push(event);
        }
    }

    /// Notes a request to the interface ([`UiEffectEvent`]).
    pub(crate) fn emit_ui_effect(&self, event: UiEffectEvent) {
        if let Some(ui_effects) = self.ui_effects {
            ui_effects.borrow_mut().push(event);
        }
    }

    /// Executes the instruction at the top of `object`'s stack. Returning
    /// from the bottom frame empties the stack and gives
    /// [`Status::Returned`]. On a fault the stack is left as it was at the
    /// faulting instruction.
    pub fn step(&self, world: &mut World, object: u16) -> Result<Status, Fault> {
        let mut machine = self.machine(world, object, 0, false);
        machine.step().map_err(|trap| machine.fault(trap))
    }

    /// Runs `object`'s thread for one turn: until it yields or its
    /// outermost frame returns, executing at most `budget` instructions.
    /// The budget is a guard against scripts that never yield; the
    /// original's own limit is not modeled.
    pub fn turn(&self, world: &mut World, object: u16, budget: usize) -> Result<Status, Fault> {
        let mut machine = self.machine(world, object, 0, false);
        for _ in 0..budget {
            match machine.step() {
                Ok(Status::Running) => {}
                Ok(status) => return Ok(status),
                Err(trap) => return Err(machine.fault(trap)),
            }
        }
        Err(machine.fault(Trap::budget_exhausted(budget)))
    }

    /// Pushes a frame for `tree` on `object`'s stack and runs until that
    /// frame returns, executing at most `budget` instructions. The frame runs
    /// the object's own code, with `stack_object` as its stack object and
    /// `args` as its parameters (cut or zero-padded to the tree's count). For
    /// an indexed tree (kind 4) the first argument picks the entry node.
    ///
    /// The tree runs synchronously, as the original runs callbacks such as
    /// Init (0x4749b5): it cannot yield, so a Sleep that would wait is
    /// native error 0x44f.
    ///
    /// Frames already on the stack are left alone. On a fault, the stack is
    /// left as it was at the faulting instruction.
    pub fn run_tree(
        &self,
        world: &mut World,
        object: u16,
        tree: u16,
        stack_object: i16,
        args: &[i16],
        budget: usize,
    ) -> Result<bool, Fault> {
        self.call(world, object, tree, stack_object, args, usize::MAX, budget)
    }

    /// [`Interpreter::run_tree`] for a caller whose argument buffer holds
    /// `most` words: a tree that takes more is refused.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn call(
        &self,
        world: &mut World,
        object: u16,
        tree: u16,
        stack_object: i16,
        args: &[i16],
        most: usize,
        budget: usize,
    ) -> Result<bool, Fault> {
        self.call_as(
            world,
            object,
            object,
            tree,
            stack_object,
            args,
            most,
            budget,
            false,
        )
    }

    /// [`Interpreter::call`] for a tree of `owner`'s type run on
    /// `object`'s stack: the frame's code owner is `owner`'s type, as when
    /// a person runs an object's check tree (0x458505 calls 0x4749b5 with
    /// the object's file).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn call_as(
        &self,
        world: &mut World,
        object: u16,
        owner: u16,
        tree: u16,
        stack_object: i16,
        args: &[i16],
        most: usize,
        budget: usize,
        checking: bool,
    ) -> Result<bool, Fault> {
        let base = world.objects.get(&object).map_or(0, |o| o.stack.len());
        let mut machine = self.machine(world, object, base, true);
        machine.checking = checking;
        run(
            &mut machine,
            object,
            owner,
            tree,
            stack_object,
            args,
            most,
            budget,
        )
    }

    pub(crate) fn machine<'w>(
        &self,
        world: &'w mut World,
        me: u16,
        base: usize,
        synchronous: bool,
    ) -> Machine<'a, 'w> {
        Machine {
            program: self.program,
            catalog: self.catalog,
            world,
            me,
            stream: self.stream,
            asked: self.asked,
            deleted: self.deleted,
            sounds: self.sounds,
            ui_effects: self.ui_effects,
            live_pip: self.live_pip,
            masks_rebuilt: self.masks_rebuilt,
            base,
            synchronous,
            creation_depth: self.creation_depth,
            menu: self.menu,
            running_at_once: self.running_at_once,
            letting_go: self.letting_go,
            deleting: self.deleting,
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            refreshing: self.refreshing,
            taken_off: self.taken_off,
            checking: false,
            dialog_text: self.dialog_text,
            character_names: self.character_names,
            default_character_name: self.default_character_name,
            active_family: self.active_family,
            coop: self.coop,
            special_panels: self.special_panels,
            inline_special_panel: self.inline_special_panel,
            in_both_ways: self.in_both_ways,
            nonzero_low_pointer_checks: self
                .coop
                .is_none()
                .then_some(self.nonzero_low_pointer_checks)
                .flatten(),
            floor_categories: self.floor_categories(),
            global_lib: self.global_lib,
            fast: self.fast,
            active_frame: None,
            cached_owner: None,
            order_validated: false,
            order_unique: false,
            last_order_cursor: None,
        }
    }
}

/// One object's view of the world while its thread runs. "Me" is the object
/// whose stack runs; the frame at the top of that stack is the context for
/// operand resolution.
pub(crate) struct Machine<'a, 'w> {
    pub program: &'a Program,
    pub catalog: &'a Catalog,
    pub world: &'w mut World,
    pub me: u16,
    pub stream: Stream,
    pub asked: Option<&'a RefCell<Vec<Asked>>>,
    /// See [`Interpreter::deleted`].
    pub deleted: Option<&'a RefCell<Vec<u16>>>,
    pub sounds: Option<&'a RefCell<Vec<SoundEvent>>>,
    /// Where to note each UI highlight change requested by UI Effect
    /// (opcode 34, `0x44acff`), or None to note nothing. See [`UiEffectEvent`].
    pub ui_effects: Option<&'a RefCell<Vec<UiEffectEvent>>>,
    /// See [`Interpreter::masks_rebuilt`].
    pub masks_rebuilt: Option<&'a Cell<u8>>,
    /// The stack depth below the frames this run owns. When a return pops
    /// the stack down to it, the run is over and the frame below is not
    /// branched.
    pub base: usize,
    /// Whether the run must finish without yielding, as a callback does.
    pub synchronous: bool,
    /// Whether the run is one the original makes through its synchronous
    /// run (0x4749b5), which clears 0x6c4d6c (0x474a37), so Add/Change
    /// Action String outside a listing names nothing and takes the true
    /// branch: an entry's check tree (one Find Best Interaction runs, or
    /// 0x458319 for a queued or picked action), an action's tree run at
    /// once (0x45d2d3, 0x474afb), and any tree these run by name.
    pub checking: bool,
    /// See [`Interpreter::creation_depth`].
    pub creation_depth: u16,
    /// See [`Interpreter::menu`].
    pub menu: Option<&'a RefCell<crate::orders::Checking>>,
    /// See [`Interpreter::running_at_once`].
    pub running_at_once: Option<AtOnce<'a>>,
    /// See [`Interpreter::letting_go`].
    pub letting_go: Option<&'a RefCell<std::collections::BTreeSet<u16>>>,
    /// See [`Interpreter::deleting`].
    pub(crate) deleting: Option<&'a RefCell<std::collections::BTreeSet<u16>>>,
    /// See [`Interpreter::view_rotation`].
    pub view_rotation: u8,
    /// See [`Interpreter::live_pip`].
    pub live_pip: bool,
    /// See [`Interpreter::view_centre`].
    pub view_centre: Option<[i8; 2]>,
    /// See [`Interpreter::refreshing`].
    pub(crate) refreshing: Option<&'a RefCell<crate::placement::Refreshing>>,
    /// See [`Interpreter::taken_off`].
    pub(crate) taken_off:
        Option<&'a RefCell<std::collections::BTreeMap<u16, crate::placement::Pending>>>,
    /// See [`Interpreter::dialog_text`].
    pub(crate) dialog_text: Option<&'a RefCell<String>>,
    /// See [`Interpreter::character_names`].
    pub(crate) character_names: Option<&'a RefCell<std::collections::BTreeMap<u32, String>>>,
    /// See [`Interpreter::default_character_name`].
    pub(crate) default_character_name: Option<&'a str>,
    /// See [`Interpreter::active_family`].
    pub(crate) active_family: Option<&'a [u32]>,
    /// See [`Interpreter::coop`].
    pub(crate) coop: Option<&'a RefCell<crate::coop::CoopVmContext>>,
    /// See [`Interpreter::special_panels`].
    pub(crate) special_panels: Option<&'a RefCell<crate::primitives::dialog::SpecialPanels>>,
    /// See [`Interpreter::inline_special_panel`].
    pub(crate) inline_special_panel:
        Option<&'a (dyn crate::primitives::dialog::InlinePanelSink + 'a)>,
    /// See [`Interpreter::in_both_ways`].
    pub(crate) in_both_ways: bool,
    /// See [`Interpreter::nonzero_low_pointer_checks`].
    pub(crate) nonzero_low_pointer_checks: Option<&'a std::collections::BTreeSet<(u16, u16, u16)>>,
    /// See [`Interpreter::floor_categories`]: the table the machine's
    /// interpreter had, so a service's nested interpreter hears the same
    /// floors.
    pub(crate) floor_categories: Option<&'a std::collections::BTreeMap<u16, u8>>,
    /// See [`Interpreter::global_lib`].
    pub(crate) global_lib: Option<&'a Library>,
    /// See [`Interpreter::fast`].
    pub(crate) fast: Option<&'a ProgramFast>,
    active_frame: Option<ActiveFrame<'a>>,
    cached_owner: Option<CachedOwner<'a>>,
    /// True once `Set To Next` has validated `world.order` within this turn
    /// and no subsequent primitive could have mutated object registration.
    pub(crate) order_validated: bool,
    /// True when the validated `world.order` contains no duplicate IDs,
    /// allowing `O(1)` cursor continuation via `last_order_cursor`.
    pub(crate) order_unique: bool,
    /// Last `(object_id, index_in_order)` returned by `Set To Next` in this
    /// turn so sequential scans advance in `O(1)` per step.
    pub(crate) last_order_cursor: Option<(u16, usize)>,
}

/// A program with one empty library and a catalog with no objects, for
/// tests that run no code of their own.
#[cfg(test)]
pub(crate) fn bare_program_and_catalog() -> (Program, Catalog) {
    use std::collections::BTreeMap;
    let program = Program {
        global: 0,
        libraries: BTreeMap::from([(0, Library::default())]),
        semi_globals: BTreeMap::new(),
        careers: None,
        career_texts_end: false,
        labels_hold_no_token: false,
        zoning: BTreeMap::new(),
        animations: Default::default(),
        people: Default::default(),
        icon_frames: None,
        wardrobe: None,
        ordered_wardrobe: None,
        character_files: Default::default(),
        expansions: 0,
        characters: Default::default(),
    };
    let catalog = Catalog {
        global: 0,
        objects: Vec::new(),
        by_guid: BTreeMap::new(),
        semi_globals: BTreeMap::new(),
        diagnostics: Vec::new(),
    };
    (program, catalog)
}
