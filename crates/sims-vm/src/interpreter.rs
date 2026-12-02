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

/// Cached decode state for the top stack frame within a [`Machine`].
#[derive(Clone, Copy)]
struct ActiveFrame<'a> {
    depth: usize,
    code_owner_type: i16,
    tree_id: u16,
    owner_res: usize,
    behavior: &'a Behavior,
}

/// Cached resolved owner library and semi-global library for a
/// `code_owner_type`, eliminating per-instruction `world.types` and
/// `Program::libraries` `BTreeMap` traversals.
#[derive(Clone, Copy)]
struct CachedOwner<'a> {
    code_owner_type: i16,
    owner_res: usize,
    owner_lib: Option<&'a Library>,
    semi_lib: Option<(usize, &'a Library)>,
}

/// Where an object's thread is, for telling whether a primitive
/// restarted it ([`Machine::step`]): its depth, its top frame's tree and
/// node, and how many times it has been restarted
/// ([`sims_sim::FrameStorage::restarts`]), so that a restart onto the same
/// tree and node is seen too. The stack object is not part of it: an
/// expression can set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ThreadPlace {
    depth: usize,
    top: Option<(u16, u16)>,
    restarts: u32,
}

/// Whether `PushTree` (`0x47484a`, `0x4748f8`–`0x474921`) accepts `behavior`
/// with `args`: the signed 16-bit instruction count (`word ptr [bhav + 2]`)
/// must be strictly positive (`0x47491d`–`0x474921`), and for kind 4
/// (`0x4748f8`–`0x474917`) the first argument must be non-negative.
pub(crate) fn can_push_behavior(behavior: &Behavior, args: &[i16]) -> bool {
    let Ok(count) = i16::try_from(behavior.instructions.len()) else {
        return false;
    };
    if count <= 0 {
        return false;
    }
    !(behavior.kind == 4 && args.first().copied().unwrap_or(0) < 0)
}

/// Runs a tree synchronously for [`Interpreter::call_as`].
#[allow(clippy::too_many_arguments)]
fn run(
    machine: &mut Machine<'_, '_>,
    object: u16,
    owner: u16,
    tree: u16,
    stack_object: i16,
    args: &[i16],
    most: usize,
    budget: usize,
) -> Result<bool, Fault> {
    machine
        .enter_as(owner, tree, stack_object, args, most, true)
        .map_err(|trap| Fault {
            object,
            at: Some(Location { tree, node: 0 }),
            trap,
        })?;
    for _ in 0..budget {
        match machine.step() {
            Ok(Status::Running) => {}
            Ok(Status::Returned(value)) => return Ok(value),
            Ok(Status::Yielded) => {
                if machine
                    .inline_special_panel
                    .is_some_and(|inline| inline.has_unanswered())
                {
                    return Ok(false);
                }
                let trap = Trap::native(0x44f, "a synchronous tree yielded");
                return Err(machine.fault(trap));
            }
            Err(trap) => return Err(machine.fault(trap)),
        }
    }
    Err(machine.fault(Trap::budget_exhausted(budget)))
}

/// The catalog's object a GUID is looked up as: for a person type made
/// while the game ran (Make New Character, [`sims_sim::characters`]), its
/// template's, as the made type's file is a copy of the template's.
pub(crate) fn object_definition<'a>(
    catalog: &'a Catalog,
    world: &World,
    guid: u32,
) -> Option<&'a sims_content::Object> {
    catalog.object(world.characters.definition(guid))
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

impl<'a> Machine<'a, '_> {
    /// An interpreter over the same code, for services that run other
    /// objects' trees.
    pub(crate) fn interpreter(&self) -> Interpreter<'a> {
        Interpreter {
            program: self.program,
            catalog: self.catalog,
            stream: self.stream,
            asked: self.asked,
            deleted: self.deleted,
            sounds: self.sounds,
            ui_effects: self.ui_effects,
            masks_rebuilt: self.masks_rebuilt,
            creation_depth: self.creation_depth,
            menu: self.menu,
            running_at_once: self.running_at_once,
            letting_go: self.letting_go,
            deleting: self.deleting,
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            refreshing: self.refreshing,
            taken_off: self.taken_off,
            take_off_refresh: false,
            callbacks_must_be_pure: false,
            dialog_text: self.dialog_text,
            character_names: self.character_names,
            default_character_name: self.default_character_name,
            active_family: self.active_family,
            coop: self.coop,
            special_panels: self.special_panels,
            inline_special_panel: self.inline_special_panel,
            in_both_ways: self.in_both_ways,
            nonzero_low_pointer_checks: self.nonzero_low_pointer_checks,
            move_objects: false,
            live_pip: self.live_pip,
            architecture_prices: None,
            draining_removals: false,
            floor_categories: self.floor_categories,
            global_lib: self.global_lib,
            fast: self.fast,
            // Only the scheduler's own pass counts objects down.
            rollback: None,
        }
    }

    /// Returns whether `guid` appears more than once in `catalog.objects`
    /// (`O(1)` via [`ProgramFast::duplicate_guids`] when attached).
    #[inline]
    pub(crate) fn is_duplicate_guid(&self, guid: u32) -> bool {
        if let Some(fast) = self.fast {
            !fast.duplicate_guids.is_empty() && fast.duplicate_guids.contains(&guid)
        } else {
            self.catalog
                .objects
                .iter()
                .filter(|o| o.guid == guid)
                .count()
                > 1
        }
    }

    #[inline]
    fn resolve_owner(&mut self, code_owner_type: i16) -> Result<CachedOwner<'a>, Trap> {
        if let Some(cached) = self.cached_owner
            && cached.code_owner_type == code_owner_type
        {
            return Ok(cached);
        }
        let id = u16::try_from(code_owner_type)
            .map_err(|_| Trap::invalid(format!("negative code owner type {code_owner_type}")))?;
        let guid = *self.world.types.get(&id).ok_or_else(|| {
            Trap::invalid(format!(
                "code owner type {id} is not in the lot's type table"
            ))
        })?;
        let owner_res = self.definition(guid)?.resource;
        let owner_lib = self.program.libraries.get(&owner_res);
        let semi_res = match self.fast {
            Some(fast) => fast.semi_global(owner_res),
            None => self.program.semi_globals.get(&owner_res).copied().flatten(),
        };
        let semi_lib = semi_res.and_then(|res| self.program.libraries.get(&res).map(|l| (res, l)));
        let cached = CachedOwner {
            code_owner_type,
            owner_res,
            owner_lib,
            semi_lib,
        };
        self.cached_owner = Some(cached);
        Ok(cached)
    }

    #[inline]
    fn behavior_from_owner(&self, owner: CachedOwner<'a>, id: u16) -> Result<&'a Behavior, Trap> {
        let lib = match TreeScope::of(id) {
            None => {
                return Err(Trap::invalid(format!(
                    "tree ID {id} names a primitive, not a BHAV"
                )));
            }
            Some(TreeScope::Global) => self.global_lib,
            Some(TreeScope::Private) => owner.owner_lib,
            // 0x40215f..0x402180: GetFile returns null above 0x2328 (9000).
            Some(TreeScope::SemiGlobal) if id <= 9000 => owner.semi_lib.map(|(_, l)| l),
            Some(TreeScope::SemiGlobal) => return Err(Trap::missing_tree(id)),
        };
        lib.and_then(|l| l.behaviors.get(&id))
            .ok_or_else(|| Trap::missing_tree(id))
    }

    /// Reads a BCON constant for `frame` using cached library references when
    /// available (scope 26).
    #[inline]
    pub(crate) fn frame_constant(&self, frame: &Frame, address: u16) -> Result<Option<i16>, Trap> {
        if let Some(owner) = self.cached_owner
            && owner.code_owner_type == frame.code_owner_type
        {
            let table = address >> 7;
            let entry = usize::from(address & 127);
            let (lib, id) = match table {
                0..=63 => (owner.owner_lib, table + 4096),
                64..=127 => (owner.semi_lib.map(|(_, l)| l), table - 64 + 8192),
                128..=191 => (self.global_lib, table - 128 + 256),
                _ => return Ok(None),
            };
            return Ok(lib.and_then(|l| l.constants.get(&id)?.get(entry).copied()));
        }
        let owner = self.owner(frame)?;
        Ok(self.program.constant(owner, address))
    }

    #[inline]
    fn resolve_active_frame(&mut self) -> Result<(usize, &'a Behavior, u16), Trap> {
        let me = self.me()?;
        let depth = me.stack.len();
        let frame = me
            .stack
            .last()
            .ok_or_else(|| Trap::invalid("empty stack".into()))?;
        let code_owner_type = frame.code_owner_type;
        let tree_id = frame.tree_id();
        let node = frame.node;
        if let Some(cached) = self.active_frame
            && cached.depth == depth
            && cached.code_owner_type == code_owner_type
            && cached.tree_id == tree_id
        {
            return Ok((cached.owner_res, cached.behavior, node));
        }
        let owner = self.resolve_owner(code_owner_type)?;
        let behavior = self.behavior_from_owner(owner, tree_id)?;
        self.active_frame = Some(ActiveFrame {
            depth,
            code_owner_type,
            tree_id,
            owner_res: owner.owner_res,
            behavior,
        });
        Ok((owner.owner_res, behavior, node))
    }

    /// Resolves the top frame's current instruction using the active frame
    /// decode cache.
    #[inline]
    fn current_cached(&mut self) -> Result<(usize, &'a Behavior, &'a Instruction), Trap> {
        let (owner_res, behavior, node) = self.resolve_active_frame()?;
        if node > u16::from(LAST_NODE) {
            return Err(Trap::native(0x44c, "invalid instruction index"));
        }
        let instruction = behavior
            .instructions
            .get(usize::from(node))
            .ok_or_else(|| {
                Trap::invalid(format!(
                    "node {} is outside the tree's {} instructions",
                    node,
                    behavior.instructions.len()
                ))
            })?;
        Ok((owner_res, behavior, instruction))
    }

    /// Resolves the camera rotation (`0..=3`) for the currently executing
    /// script. Returns [`Self::view_rotation`] unchanged in single-player.
    pub(crate) fn effective_view_rotation(&self) -> u8 {
        match self.coop {
            Some(coop) => {
                let stack_object = self.frame().ok().map(|f| f.stack_object);
                coop.borrow()
                    .resolve_camera_rotation(self.world, self.me, stack_object)
            }
            None => self.view_rotation,
        }
    }

    /// Notes a request to the sound system ([`crate::sounds`]).
    pub(crate) fn sound(&self, event: SoundEvent) {
        if let Some(sounds) = self.sounds {
            sounds.borrow_mut().push(event);
        }
    }

    /// Notes a HUD highlight request from UI Effect (opcode 34, `0x44acff`).
    pub(crate) fn emit_ui_effect(&self, event: UiEffectEvent) {
        if let Some(ui_effects) = self.ui_effects {
            ui_effects.borrow_mut().push(event);
        }
    }

    pub fn fault(&self, trap: Trap) -> Fault {
        let at = self
            .world
            .objects
            .get(&self.me)
            .and_then(|o| o.stack.last())
            .map(|f| Location {
                tree: f.tree,
                node: f.node,
            });
        Fault {
            object: self.me,
            at,
            trap,
        }
    }

    pub fn me(&self) -> Result<&Object, Trap> {
        self.world
            .objects
            .get(&self.me)
            .ok_or_else(|| Trap::native(10, "missing object"))
    }

    pub(crate) fn me_mut(&mut self) -> Result<&mut Object, Trap> {
        self.world
            .objects
            .get_mut(&self.me)
            .ok_or_else(|| Trap::native(10, "missing object"))
    }

    /// The frame operands resolve against.
    pub fn frame(&self) -> Result<&Frame, Trap> {
        self.me()?
            .stack
            .last()
            .ok_or_else(|| Trap::invalid("empty stack".into()))
    }

    pub fn frame_mut(&mut self) -> Result<&mut Frame, Trap> {
        self.me_mut()?
            .stack
            .last_mut()
            .ok_or_else(|| Trap::invalid("empty stack".into()))
    }

    /// The resource whose private and semi-global trees a frame resolves:
    /// the file of the object its code owner type names.
    pub fn owner(&self, frame: &Frame) -> Result<usize, Trap> {
        let id = u16::try_from(frame.code_owner_type).map_err(|_| {
            Trap::invalid(format!(
                "negative code owner type {}",
                frame.code_owner_type
            ))
        })?;
        let guid = *self.world.types.get(&id).ok_or_else(|| {
            Trap::invalid(format!(
                "code owner type {id} is not in the lot's type table"
            ))
        })?;
        self.definition(guid).map(|d| d.resource)
    }

    pub fn definition(&self, guid: u32) -> Result<&'a sims_content::Object, Trap> {
        crate::interpreter::object_definition(self.catalog, self.world, guid)
            .ok_or_else(|| Trap::invalid(format!("no definition for GUID 0x{guid:08X}")))
    }

    /// Word `index` of the object definition a GUID resolves to, as a
    /// tree reads it. A made person type's words are its template's
    /// ([`object_definition`]) but for the GUID words: its own GUID, and
    /// its template's as the GUID it was copied from (0x4725d5).
    pub fn definition_word(&self, guid: u32, index: usize) -> Result<i16, Trap> {
        let mut words = *self.definition_words(guid)?;
        if let Some(made) = self.world.characters.made.get(&guid) {
            characters::put_guid(&mut words, characters::GUID_WORDS, guid);
            characters::put_guid(&mut words, characters::ORIGINAL_GUID_WORDS, made.template);
        }
        words
            .get(index)
            .copied()
            .ok_or_else(|| Trap::invalid(format!("definition word {index} out of range")))
    }

    /// The words of the object definition a GUID resolves to.
    pub fn definition_words(&self, guid: u32) -> Result<&'a [i16; DEFINITION_WORDS], Trap> {
        let definition = self.definition(guid)?;
        self.program
            .definition(definition.resource, definition.chunk)
            .ok_or_else(|| {
                Trap::invalid(format!(
                    "the program holds no definition for GUID 0x{guid:08X}"
                ))
            })
    }

    fn behavior(&self, owner: usize, id: u16) -> Result<&'a Behavior, Trap> {
        match self.program.tree(owner, id) {
            Tree::Behavior(_, behavior) => Ok(behavior),
            Tree::Missing => Err(Trap::missing_tree(id)),
            Tree::Primitive(_) => Err(Trap::invalid(format!(
                "tree ID {id} names a primitive, not a BHAV"
            ))),
        }
    }

    /// Pushes an entry frame for `tree`, running the object's own code.
    /// Mirrors the old prototype's `spawn` (legacy lib.rs:498). A tree that
    /// takes more than `most` arguments is refused: the original would copy
    /// words from beyond the caller's argument buffer.
    pub(crate) fn enter(
        &mut self,
        tree: u16,
        stack_object: i16,
        args: &[i16],
        most: usize,
        callback: bool,
    ) -> Result<(), Trap> {
        self.enter_as(self.me, tree, stack_object, args, most, callback)
    }

    /// [`Machine::enter`] with the code of `owner`'s type.
    pub(crate) fn enter_as(
        &mut self,
        owner: u16,
        tree: u16,
        stack_object: i16,
        args: &[i16],
        most: usize,
        callback: bool,
    ) -> Result<(), Trap> {
        let guid = self
            .world
            .objects
            .get(&owner)
            .ok_or_else(|| Trap::native(0x15, "missing object"))?
            .guid;
        let owner_type = self.world.type_id_for_guid(guid).ok_or_else(|| {
            Trap::invalid(format!("GUID 0x{guid:08X} is not in the lot's type table"))
        })?;
        let code_owner_type = i16::try_from(owner_type)
            .map_err(|_| Trap::invalid(format!("type ID {owner_type} does not fit a frame")))?;
        let owner = self.definition(guid)?.resource;
        let behavior = self.behavior(owner, tree)?;
        let (argc, locals) = dimensions(behavior)?;
        if args.len() > 255 {
            return Err(Trap::invalid(
                "entry arguments exceed the native limit of 255".into(),
            ));
        }
        if argc > most {
            return Err(Trap::unsupported(format!(
                "tree {tree:#06x} takes {argc} arguments; its caller supplies {most}"
            )));
        }
        let node = entry_node(behavior, args.first().copied().unwrap_or(0))?;
        let mut parameters = InlineWords::from(args);
        parameters.resize(argc, 0);
        if self.me()?.stack.len() >= MAX_STACK {
            return Err(Trap::stack_overflow());
        }
        self.push_frame(
            Frame {
                stack_object,
                tree,
                node,
                parameters,
                locals: InlineWords::from_elem(0, locals),
                primitive_state: 0,
                code_owner_type,
            },
            callback,
        )
    }

    /// Like [`Machine::enter_on`], returning `Ok(false)` on the three
    /// non-throwing push rejections of `0x47484a` (`0x4748b0` missing tree,
    /// `0x474917` negative indexed entry on kind-4 BHAV, `0x474921` empty
    /// BHAV with `node >= instruction count`). Used by `Idle For Input`
    /// (`0x45dcaf`) so declined pushes fall through to action cancellation.
    pub(crate) fn try_enter_on(
        &mut self,
        target: u16,
        tree: u16,
        args: &[i16],
    ) -> Result<bool, Trap> {
        self.try_enter_on_with_state(target, tree, args, None)
    }

    /// Like [`Self::try_enter_on`], optionally updating the caller frame's
    /// `primitive_state` right before [`Self::push_frame`] (only when the push
    /// is accepted and validated), so `push_frame`'s `sync_top_frame` flushes
    /// the new state into `frame_storage` immediately while a declined push
    /// leaves the caller frame untouched.
    pub(crate) fn try_enter_on_with_state(
        &mut self,
        target: u16,
        tree: u16,
        args: &[i16],
        caller_state: Option<i32>,
    ) -> Result<bool, Trap> {
        let guid = self
            .world
            .objects
            .get(&target)
            .ok_or_else(|| Trap::native(0x15, "missing object"))?
            .guid;
        let owner = self.definition(guid)?.resource;
        let behavior = match self.program.tree(owner, tree) {
            Tree::Behavior(_, behavior) => behavior,
            // 0x47484a -> 0x401ffb -> 0x402154: IDs below 0x100 return null
            // from GetFile, so PushTree returns false identically to a missing
            // BHAV.
            Tree::Missing | Tree::Primitive(_) => return Ok(false),
        };
        if !can_push_behavior(behavior, args) {
            return Ok(false);
        }
        self.enter_on_with_state(target, tree, args, caller_state)?;
        Ok(true)
    }

    /// Pushes a frame that runs a tree of another object's type, with
    /// that object as its stack object (Run Tree By Name, 0x44e9d2).
    pub(crate) fn enter_on(&mut self, target: u16, tree: u16, args: &[i16]) -> Result<(), Trap> {
        self.enter_on_with_state(target, tree, args, None)
    }

    fn enter_on_with_state(
        &mut self,
        target: u16,
        tree: u16,
        args: &[i16],
        caller_state: Option<i32>,
    ) -> Result<(), Trap> {
        let guid = self
            .world
            .objects
            .get(&target)
            .ok_or_else(|| Trap::native(0x15, "missing object"))?
            .guid;
        let owner_type = self.world.type_id_for_guid(guid).ok_or_else(|| {
            Trap::invalid(format!("GUID 0x{guid:08X} is not in the lot's type table"))
        })?;
        let owner = self.definition(guid)?.resource;
        let behavior = self.behavior(owner, tree)?;
        let (argc, locals) = dimensions(behavior)?;
        let parameters = InlineWords::from(args.get(..argc).ok_or_else(|| {
            Trap::unsupported(format!(
                "tree {tree:#06x} of object {target} takes {argc} arguments, more than the {} \
                 supplied (0x47484a reads past the caller's argument buffer)",
                args.len()
            ))
        })?);
        let node = entry_node(behavior, args.first().copied().unwrap_or(0))?;
        if self.me()?.stack.len() >= MAX_STACK {
            return Err(Trap::stack_overflow());
        }
        if let Some(state) = caller_state {
            self.frame_mut()?.primitive_state = state;
        }
        self.push_frame(
            Frame {
                stack_object: target as i16,
                tree,
                node,
                parameters,
                locals: InlineWords::from_elem(0, locals),
                primitive_state: 0,
                code_owner_type: owner_type as i16,
            },
            false,
        )
    }

    /// Brings the object's frame storage up to date with its live frames
    /// ([`sims_sim::FrameStorage`]). The storage of an object that has
    /// none yet is the live frames one after another, as the original
    /// lays out a saved thread when it reads it.
    ///
    /// **Unverified**: that the words of the block beyond the frames a
    /// save holds, and the block of a new object, start as zero. The old
    /// prototype assumed the same (legacy/crates/sims-vm/src/lib.rs,
    /// `save_frame_storage`).
    fn sync_frames(&mut self) -> Result<(), Trap> {
        let me = self.me;
        let object = self
            .world
            .objects
            .get(&me)
            .ok_or_else(|| Trap::native(10, "missing object"))?;
        let storage = self.world.frame_storage.entry(me).or_insert_with(|| {
            let mut storage = sims_sim::FrameStorage::default();
            let mut at = 0;
            for frame in &object.stack {
                storage.offsets.push(at as u32);
                at += frame_words(frame.parameters.len(), frame.locals.len());
            }
            storage
        });
        if storage.offsets.len() != object.stack.len() {
            return Err(Trap::invalid(format!(
                "object {me} has {} frames and storage for {}",
                object.stack.len(),
                storage.offsets.len()
            )));
        }
        for (depth, frame) in object.stack.iter().enumerate() {
            let offset = storage.offsets[depth];
            write_frame_to_storage(storage, depth, frame, offset);
        }
        Ok(())
    }

    /// Incrementally syncs only the top frame (plus any lower frames marked
    /// dirty by cross-frame mutations) into `frame_storage` when
    /// `frame_storage` already exists and matches stack depth; falls back to
    /// full [`Self::sync_frames`] on first sync.
    fn sync_top_frame(&mut self) -> Result<(), Trap> {
        let me = self.me;
        let Some(object) = self.world.objects.get(&me) else {
            return Err(Trap::native(10, "missing object"));
        };
        let stack_len = object.stack.len();
        let Some(existing) = self.world.frame_storage.get(&me) else {
            if self.world.dirty_frames.contains_key(&me) {
                self.world.dirty_frames.as_mut().remove(&me);
            }
            return self.sync_frames();
        };
        if existing.offsets.len() != stack_len {
            return Err(Trap::invalid(format!(
                "object {me} has {} frames and storage for {}",
                stack_len,
                existing.offsets.len()
            )));
        }
        let dirty_mask = if self.world.dirty_frames.contains_key(&me) {
            self.world.dirty_frames.as_mut().remove(&me).unwrap_or(0)
        } else {
            0
        };
        if stack_len == 0 {
            return Ok(());
        }
        if dirty_mask == u64::MAX {
            return self.sync_frames();
        }
        let top = stack_len - 1;
        let storage = self
            .world
            .frame_storage
            .get_mut(&me)
            .expect("checked present");
        if dirty_mask != 0 {
            let mut mask = dirty_mask;
            while mask != 0 {
                let depth = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                if depth < top {
                    let offset = storage.offsets[depth];
                    write_frame_to_storage(storage, depth, &object.stack[depth], offset);
                }
            }
        }
        let offset = storage.offsets[top];
        write_frame_to_storage(storage, top, &object.stack[top], offset);
        Ok(())
    }

    /// Where the next frame would start: after the top live frame.
    fn frames_end(&self) -> usize {
        let object = self.world.objects.get(&self.me);
        let storage = self.world.frame_storage.get(&self.me);
        match (
            object.and_then(|o| o.stack.last()),
            storage.and_then(|s| s.offsets.last()),
        ) {
            (Some(frame), Some(&offset)) => {
                offset as usize + frame_words(frame.parameters.len(), frame.locals.len())
            }
            _ => 0,
        }
    }

    /// Writes the mark the original puts above the top frame before it
    /// runs a tree synchronously (0x4749b5): eight words, -1, three
    /// zeros, 1 and three zeros. Returns where the tree's frame starts.
    /// The mark is written even when the tree turns out to be missing.
    pub(crate) fn write_mark(&mut self) -> Result<usize, Trap> {
        self.sync_top_frame()?;
        let start = self.frames_end();
        let storage = self
            .world
            .frame_storage
            .get_mut(&self.me)
            .ok_or_else(|| Trap::invalid("no frame storage".into()))?;
        if storage.words.len() < start + 8 {
            storage.words.resize(start + 8, Some(0));
        }
        for (word, value) in storage.words[start..start + 8]
            .iter_mut()
            .zip([-1, 0, 0, 0, 1, 0, 0, 0])
        {
            *word = Some(value);
        }
        Ok(start + 8)
    }

    /// Pushes a frame. Its locals start as the words the frame storage
    /// holds where they land, not as zero. `callback` says the frame is the
    /// first of a tree run synchronously, which goes above a mark.
    /// A new frame's header copy clears the tree flag (0x4751bd).
    fn push_frame(&mut self, mut frame: Frame, callback: bool) -> Result<(), Trap> {
        self.active_frame = None;
        frame.tree = frame.tree_id();
        let start = if callback {
            self.write_mark()?
        } else {
            self.sync_top_frame()?;
            self.frames_end()
        };
        let me = self.me;
        let depth = self.me()?.stack.len() as u32;
        let storage = self
            .world
            .frame_storage
            .get_mut(&me)
            .ok_or_else(|| Trap::invalid("no frame storage".into()))?;
        let (args, locals) = (frame.parameters.len(), frame.locals.len());
        let end = start + frame_words(args, locals);
        if storage.words.len() < end {
            storage.words.resize(end, Some(0));
        }
        for (i, local) in frame.locals.iter_mut().enumerate() {
            match storage.words[start + 8 + args + i] {
                Some(value) => *local = value,
                None => {
                    storage.unknown.insert((depth, i as u32));
                }
            }
        }
        storage.offsets.push(start as u32);
        self.me_mut()?.stack.push(frame);
        Ok(())
    }

    /// Pops the top frame (0x4752f6). What it held stays in the frame
    /// storage. Then, for a person, the objects it uses are looked at (the
    /// object's virtual function 8; [`Machine::release_use`]).
    pub(crate) fn pop_frame(&mut self) -> Result<(), Trap> {
        self.active_frame = None;
        self.sync_top_frame()?;
        let me = self.me;
        self.me_mut()?.stack.pop();
        let depth = self.me()?.stack.len();
        self.world.forget_trip_tail_below(me, depth);
        if let Some(storage) = self.world.frame_storage.get_mut(&me) {
            storage.offsets.pop();
            let depth = storage.offsets.len() as u32;
            if !storage.unknown.is_empty() {
                storage.unknown.retain(|&(frame, _)| frame != depth);
            }
        }
        let last_result = self.me()?.last_result;
        self.release_use(last_result)
    }

    /// Drops every frame. What they held stays in the frame storage. A
    /// person using an object fails: how the original ends those uses
    /// here is not known.
    pub(crate) fn clear_frames(&mut self) -> Result<(), Trap> {
        self.active_frame = None;
        if self
            .me()?
            .person
            .as_ref()
            .is_some_and(|p| !p.object_uses.is_empty())
        {
            return Err(Trap::unsupported(
                "dropping the frames of a person that is using an object".into(),
            ));
        }
        self.sync_frames()?;
        let me = self.me;
        if self.world.dirty_frames.contains_key(&me) {
            self.world.dirty_frames.as_mut().remove(&me);
        }
        self.me_mut()?.stack.clear();
        self.world.forget_trip_tail_below(me, 0);
        let storage = self.world.frame_storage.entry(me).or_default();
        storage.offsets.clear();
        storage.unknown.clear();
        storage.restarts = storage.restarts.wrapping_add(1);
        Ok(())
    }

    /// Returns whether a local of the top frame still holds half of a pointer.
    pub(crate) fn is_unknown_local(&self, local: usize) -> Result<bool, Trap> {
        let depth = self.me()?.stack.len().saturating_sub(1) as u32;
        Ok(self
            .world
            .frame_storage
            .get(&self.me)
            .is_some_and(|s| s.unknown.contains(&(depth, local as u32))))
    }

    /// Returns which half of a 32-bit `code_owner` pointer (`+6` low half or
    /// `+7` high half) `local` of the top frame overlaps, if it still holds
    /// an unwritten pointer half.
    ///
    /// Because every frame offset and `frame_words` size is a multiple of 4
    /// words (`0x475198`), header word `+6` (`lo16`) always sits at
    /// `word_index % 4 == 2` and header word `+7` (`hi16`) always sits at
    /// `word_index % 4 == 3`.
    pub(crate) fn unknown_local_pointer_half(
        &self,
        local: usize,
    ) -> Result<Option<PointerHalf>, Trap> {
        let me = self.me()?;
        let Some(frame) = me.stack.last() else {
            return Ok(None);
        };
        let depth = me.stack.len() - 1;
        let Some(storage) = self.world.frame_storage.get(&self.me) else {
            return Ok(None);
        };
        if !storage.unknown.contains(&(depth as u32, local as u32)) {
            return Ok(None);
        }
        let Some(&offset) = storage.offsets.get(depth) else {
            return Ok(None);
        };
        let word = offset as usize + 8 + frame.parameters.len() + local;
        Ok(match word % 4 {
            2 => Some(PointerHalf::Low),
            3 => Some(PointerHalf::High),
            _ => None,
        })
    }

    /// Fails if a local of the top frame still holds half of a pointer.
    pub(crate) fn check_local(&self, local: usize) -> Result<(), Trap> {
        if self.is_unknown_local(local)? {
            return Err(Trap::unsupported(format!(
                "reading local {local}, which starts as half of a pointer the original left \
                 in the frame storage"
            )));
        }
        Ok(())
    }

    /// Notes that a local of the top frame has been written.
    pub(crate) fn wrote_local(&mut self, local: usize) {
        let depth = self
            .world
            .objects
            .get(&self.me)
            .map_or(0, |o| o.stack.len().saturating_sub(1)) as u32;
        let key = (depth, local as u32);
        if self
            .world
            .frame_storage
            .get(&self.me)
            .is_some_and(|s| s.unknown.contains(&key))
            && let Some(storage) = self.world.frame_storage.get_mut(&self.me)
        {
            storage.unknown.remove(&key);
        }
    }

    /// Fails if primitive `opcode` may read an animator that is not
    /// settled: a person took itself off the lot and its animator's tick
    /// has not run yet ([`Interpreter::take_self_off`]), or the running
    /// person is queued for removal. The refresh at the take-off may or
    /// may not have been made, and what it writes is what such a
    /// primitive could read. Remove Object Instance checks for itself
    /// (`Machine::remove`) while the refresh is pending. While a step runs
    /// both ways (`crate::both_ways`) the refresh is taken out, so the
    /// step may read the animator.
    pub(crate) fn refuse_unsettled_animator(&self, opcode: u16) -> Result<(), Trap> {
        if let Some(refreshing) = self.refreshing
            && let Some(person) = refreshing
                .borrow()
                .pending
                .as_ref()
                .map(|_| refreshing.borrow().person)
            && opcode != 18
        {
            return Err(Trap::unsupported(format!(
                "{} (opcode {opcode}) after person {person} left the lot and before its \
                 animator's tick: the animator's refresh at the take-off (0x58da12), if the \
                 house view drew the person, may have written what it reads",
                crate::primitives::primitive_name(opcode),
            )));
        }
        // A person whose own thread queued it for removal in this tick,
        // with its refresh pending, has that removal's refresh in the
        // pending one: the removal joins it (`Interpreter::refresh_again`)
        // or sets it (`Interpreter::refresh_before_removal`), and a step
        // that reads its animator runs both ways (`crate::both_ways`).
        let both_ways = self
            .refreshing
            .is_some_and(|r| r.borrow().both_ways && r.borrow().person == self.me);
        if self.world.removals.contains(&self.me) && self.me()?.person.is_some() && !both_ways {
            return Err(Trap::unsupported(format!(
                "{} (opcode {opcode}) on the thread of person {}, which is queued for removal: its \
                 animator's refresh as it left the lot (0x58da12), if the house view drew it, \
                 may have written what it reads",
                crate::primitives::primitive_name(opcode),
                self.me
            )));
        }
        Ok(())
    }

    /// Executes one instruction. At 0x474b99 a flagged frame dispatches
    /// through vtable slot +0xc. The object's implementation (0x44aa96)
    /// calls 0x474b13, which clears the flag in place and redispatches
    /// the same frame before counting or executing an instruction.
    pub fn step(&mut self) -> Result<Status, Trap> {
        if self.frame()?.tree & Frame::TREE_FLAG != 0 {
            let frame = self.frame_mut()?;
            frame.tree = frame.tree_id();
        }
        let (_owner_res, behavior, instruction) = self.current_cached()?;
        if instruction_refused(instruction.opcode) {
            // The separate instruction-flag hook writes to the shared
            // BHAV resource (0x474bf4 -> 0x474b33).
            return Err(Trap::unsupported(format!(
                "flagged instruction {:#06x} (0x474bf4)",
                instruction.opcode
            )));
        }
        if instruction.opcode >= 256 {
            self.call(behavior, instruction)?;
            return Ok(Status::Running);
        }
        // With a person's animator refresh pending, a primitive that may
        // read an animator runs both ways (`crate::both_ways`). Remove
        // Object Instance checks for itself (`Machine::remove`).
        if let Some(refreshing) = self.refreshing
            && refreshing.borrow().pending.is_some()
            && instruction.opcode != 18
            && !crate::placement::reads_no_animator(instruction.opcode, &instruction.operands)
        {
            return self.step_both_ways(refreshing, instruction.opcode);
        }
        let state = self.frame()?.primitive_state;
        // Go To Routing Slot applies these checks itself on its first run,
        // once it has named its slot and found its stack object on the lot
        // (`Machine::go_to_slot`), where it would go on to read an animator.
        let checks_itself = instruction.opcode == 45 && state == 0;
        if !crate::placement::reads_no_animator(instruction.opcode, &instruction.operands)
            && !checks_itself
        {
            self.refuse_unsettled_animator(instruction.opcode)?;
        }
        if state == RAN_TREE && instruction.opcode == 28 {
            // Run Tree By Name ran its tree: it takes the branch of the
            // tree's result.
            let result = self.me()?.last_result;
            self.frame_mut()?.primitive_state = 0;
            return self.branch(if result {
                instruction.on_true
            } else {
                instruction.on_false
            });
        }
        // Go To Routing Slot and Go To Relative Position keep the step
        // their route is at in the frame's primitive state and go on from
        // there (0x45abce, 0x45c634); Look Towards keeps whether its turn
        // started (0x45ab79).
        // Idle For Input keeps whether it started an action (0x45dce4).
        // Special Effect keeps its step (0x44aaa6), and Reach its
        // (0x45c9ba).
        // Generic Sims Call routines 39 and 40 keep whether their
        // neighborhood request is queued (0x45130b).
        // Non-person objects dispatch all 11 person-only opcodes through
        // `cXObject::RunPrimitive` (`0x452248` -> `0x45246a` -> `0x452455`),
        // raising native error 5 before reading operands or primitive state.
        let non_person_native_5 = self.me()?.person.is_none()
            && matches!(
                instruction.opcode,
                3 | 6 | 17 | 22 | 27 | 29 | 30 | 37 | 44 | 45 | 47
            );
        let resumes = non_person_native_5
            || matches!(instruction.opcode, 17 | 22 | 27 | 35 | 45 | 47)
            || (instruction.opcode == 1 && matches!(word(&instruction.operands, 0), 39 | 40));
        if state != 0 && !resumes {
            return Err(Trap::unsupported(format!(
                "resuming primitive {} with saved state {state:#x}",
                instruction.opcode
            )));
        }
        let place = self.thread_place();
        let flow = match self.primitive(instruction) {
            Ok(flow) => flow,
            Err(trap) => {
                if self
                    .inline_special_panel
                    .is_some_and(|inline| inline.has_unanswered())
                {
                    return Ok(Status::Yielded);
                }
                return Err(trap);
            }
        };
        if !matches!(instruction.opcode, 2 | 8 | 21 | 22 | 24 | 26 | 31 | 38 | 39) {
            self.order_validated = false;
            self.order_unique = false;
            self.last_order_cursor = None;
        }
        if self
            .inline_special_panel
            .is_some_and(|inline| inline.has_unanswered())
        {
            return Ok(Status::Yielded);
        }
        let result = match flow {
            Flow::Branch(result) => result,
            Flow::Yield => return Ok(Status::Yielded),
            Flow::Pushed => return Ok(Status::Running),
        };
        if self.thread_place() != place {
            // The primitive restarted the thread running it, as a reset
            // it set off does (a person Burn moves, or one that uses this
            // object and lets go of it). Its branch would land on the new
            // thread; what the original does then was not seen. The work
            // the primitive did stays, as for any fault partway through.
            let (tree, node) = place.and_then(|place| place.top).unwrap_or_default();
            return Err(Trap::unsupported(format!(
                "{} (opcode {}) at tree {tree:#06x} node {node} restarted the thread of object \
                 {}, which runs it, so its branch would land on the new thread",
                crate::primitives::primitive_name(instruction.opcode),
                instruction.opcode,
                self.me
            )));
        }
        let target = if result {
            instruction.on_true
        } else {
            instruction.on_false
        };
        // Fast path for the common case: branching to another instruction node
        // in the same BHAV with a single `me_mut()` CoW lookup.
        if target <= LAST_NODE {
            let count = behavior.instructions.len();
            let me = self.me_mut()?;
            me.last_result = result;
            let frame = me
                .stack
                .last_mut()
                .ok_or_else(|| Trap::invalid("empty stack".into()))?;
            frame.primitive_state = 0;
            if usize::from(target) >= count {
                return Err(Trap::invalid_branch(target, count));
            }
            frame.node = u16::from(target);
            return Ok(Status::Running);
        }
        {
            let me = self.me_mut()?;
            me.last_result = result;
            me.stack
                .last_mut()
                .ok_or_else(|| Trap::invalid("empty stack".into()))?
                .primitive_state = 0;
        }
        self.branch(target)
    }

    /// Where the running object's thread is ([`ThreadPlace`]). None for
    /// an object no longer on the lot.
    fn thread_place(&self) -> Option<ThreadPlace> {
        let stack = &self.world.objects.get(&self.me)?.stack;
        Some(ThreadPlace {
            depth: stack.len(),
            top: stack.last().map(|f| (f.tree, f.node)),
            restarts: self
                .world
                .frame_storage
                .get(&self.me)
                .map_or(0, |storage| storage.restarts),
        })
    }

    /// Calls the tree an instruction names (legacy lib.rs:1578).
    fn call(&mut self, caller_tree: &'a Behavior, instruction: &Instruction) -> Result<(), Trap> {
        let (stack_len, parent_node, parent_stack_object, parent_code_owner_type, first_temp) = {
            let me = self.me()?;
            let parent = me
                .stack
                .last()
                .ok_or_else(|| Trap::invalid("empty stack".into()))?;
            (
                me.stack.len(),
                parent.node,
                parent.stack_object,
                parent.code_owner_type,
                me.temps.first().copied(),
            )
        };
        if stack_len >= MAX_STACK {
            return Err(Trap::stack_overflow());
        }
        let owner = self.resolve_owner(parent_code_owner_type)?;
        let callee = self.behavior_from_owner(owner, instruction.opcode)?;
        let (argc, locals) = dimensions(callee)?;
        let from_temps = instruction.operands == [255; 8];
        let args: InlineWords = if from_temps {
            // All-0xFF operands pass the caller's temps as arguments.
            InlineWords::from(self.me()?.temps.get(..argc).ok_or_else(|| {
                Trap::unsupported("native argument read beyond eight temporaries".into())
            })?)
        } else {
            // Native copies a contiguous argc-word span beginning at the
            // instruction's operands, running on into the instructions that
            // follow it in memory (12 bytes each: opcode, branches, operands).
            let need = argc * 2;
            if need <= 8 {
                let mut args = InlineWords::new();
                for &pair in instruction.operands[..need].as_chunks::<2>().0 {
                    args.push(i16::from_le_bytes(pair));
                }
                args
            } else if need <= 16 {
                let mut buf = [0u8; 20];
                buf[..8].copy_from_slice(&instruction.operands);
                let mut len = 8usize;
                for next in caller_tree
                    .instructions
                    .iter()
                    .skip(usize::from(parent_node) + 1)
                {
                    if len >= need {
                        break;
                    }
                    buf[len..len + 2].copy_from_slice(&next.opcode.to_le_bytes());
                    buf[len + 2] = next.on_true;
                    buf[len + 3] = next.on_false;
                    buf[len + 4..len + 12].copy_from_slice(&next.operands);
                    len += 12;
                }
                if len < need {
                    return Err(Trap::unsupported(
                        "native call argument read past the end of the BHAV resource".into(),
                    ));
                }
                let mut args = InlineWords::new();
                for &pair in buf[..need].as_chunks::<2>().0 {
                    args.push(i16::from_le_bytes(pair));
                }
                args
            } else {
                let mut bytes = Vec::with_capacity(need + 12);
                bytes.extend_from_slice(&instruction.operands);
                for next in caller_tree
                    .instructions
                    .iter()
                    .skip(usize::from(parent_node) + 1)
                {
                    if bytes.len() >= need {
                        break;
                    }
                    bytes.extend_from_slice(&next.opcode.to_le_bytes());
                    bytes.extend_from_slice(&[next.on_true, next.on_false]);
                    bytes.extend_from_slice(&next.operands);
                }
                bytes
                    .get(..need)
                    .ok_or_else(|| {
                        Trap::unsupported(
                            "native call argument read past the end of the BHAV resource".into(),
                        )
                    })?
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&b| i16::from_le_bytes(b))
                    .collect()
            }
        };
        let entry = if from_temps {
            first_temp.ok_or_else(|| Trap::invalid("object has no temps".into()))?
        } else {
            word(&instruction.operands, 0)
        };
        let node = entry_node(callee, entry)?;
        // The frame's locals start as whatever an earlier frame left in
        // the frame storage ([`Machine::push_frame`]).
        let frame = Frame {
            stack_object: parent_stack_object,
            tree: instruction.opcode,
            node,
            parameters: args,
            locals: InlineWords::from_elem(0, locals),
            primitive_state: 0,
            code_owner_type: parent_code_owner_type,
        };
        self.push_frame(frame, false)
    }

    /// Follows a branch target from the top frame (legacy lib.rs:1665).
    /// Returns pop the frame and branch the caller on the returned value,
    /// which may return again. The interpreter folds consecutive returns
    /// into this step, including clearing each returning frame's dispatch
    /// bit at 0x474b99/0x474b28 before its pop at 0x474d7e.
    fn branch(&mut self, mut target: u8) -> Result<Status, Trap> {
        let base = self.base;
        loop {
            match target {
                ERROR => return Err(Trap::error_branch()),
                RETURN_TRUE | RETURN_FALSE => {
                    let value = target == RETURN_TRUE;
                    // The original writes every branch target, a return
                    // too, into the frame's node word before it acts on it
                    // (0x474cea, 0x474d1b), so a popped frame leaves 0xfe or
                    // 0xff there in the frame storage. The capture of the
                    // Goth house's second tick shows it: a person's new
                    // frame finds 254 in a local that lands on such a word.
                    let frame = self.frame_mut()?;
                    frame.node = u16::from(target);
                    frame.tree = frame.tree_id();
                    self.pop_frame()?;
                    // A return counts as the thread's last result too
                    // (legacy lib.rs:1714), written once the frame is
                    // popped and a person's uses looked at (0x474da0).
                    let (stack_len, state) = {
                        let me = self.me_mut()?;
                        me.last_result = value;
                        (
                            me.stack.len(),
                            me.stack.last().map_or(0, |f| f.primitive_state),
                        )
                    };
                    if stack_len <= base {
                        return Ok(Status::Returned(value));
                    }
                    if state == RAN_TREE && self.current_cached()?.2.opcode == 28 {
                        // The frame's next step finishes the primitive.
                        return Ok(Status::Running);
                    }
                    if state != 0 && matches!(self.current_cached()?.2.opcode, 17 | 27 | 45) {
                        // A route that ran a door's tree goes on from the
                        // step its frame holds, and Idle For Input that
                        // started an action looks at the queue again
                        // (0x474daa: a frame with a primitive state runs
                        // its instruction again).
                        return Ok(Status::Running);
                    }
                    if state != 0 {
                        // A primitive that ran a tree and keeps a state
                        // (Idle For Input and others) resumes instead of
                        // branching (legacy lib.rs:1737). Run Functional
                        // Tree keeps none, so its call branches below.
                        return Err(Trap::unsupported(format!(
                            "return into a primitive with saved state {state:#x}"
                        )));
                    }
                    let call = self.current_cached()?.2;
                    target = if value { call.on_true } else { call.on_false };
                }
                _ if target > LAST_NODE => {
                    return Err(Trap::native(0x44c, "invalid branch target"));
                }
                _ => {
                    let (_, behavior, _) = self.resolve_active_frame()?;
                    let count = behavior.instructions.len();
                    if usize::from(target) >= count {
                        return Err(Trap::invalid_branch(target, count));
                    }
                    self.frame_mut()?.node = u16::from(target);
                    return Ok(Status::Running);
                }
            }
        }
    }
}

/// Which 16-bit half of a 32-bit `code_owner` pointer (`cObjectModule*`,
/// frame header words `+6` and `+7`) an uninitialized local overlaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PointerHalf {
    /// Header word `+6` (`word_index % 4 == 2`): low 16 bits of `code_owner`.
    Low,
    /// Header word `+7` (`word_index % 4 == 3`): high 16 bits of `code_owner`.
    High,
}

/// Writes one frame's header, parameters, and locals into `storage` at
/// `offset`.
fn write_frame_to_storage(
    storage: &mut sims_sim::FrameStorage,
    depth: usize,
    frame: &Frame,
    offset: u32,
) {
    let start = offset as usize;
    let (args, locals) = (frame.parameters.len(), frame.locals.len());
    let end = start + frame_words(args, locals);
    if storage.words.len() < end {
        storage.words.resize(end, Some(0));
    }
    let state = frame.primitive_state;
    let header = [
        Some(frame.tree as i16),
        Some(frame.node as i16),
        Some(frame.stack_object),
        Some((locals | (args << 8)) as i16),
        Some(state as i16),
        Some((state >> 16) as i16),
        None,
        None,
    ];
    storage.words[start..start + 8].copy_from_slice(&header);
    for (i, &value) in frame.parameters.iter().enumerate() {
        storage.words[start + 8 + i] = Some(value);
    }
    if storage.unknown.is_empty() {
        for (i, &value) in frame.locals.iter().enumerate() {
            storage.words[start + 8 + args + i] = Some(value);
        }
    } else {
        for (i, &value) in frame.locals.iter().enumerate() {
            let unknown = storage.unknown.contains(&(depth as u32, i as u32));
            storage.words[start + 8 + args + i] = (!unknown).then_some(value);
        }
    }
}

/// Marks a frame `depth` of `object_id` as dirty when `frame_storage` already
/// tracks `object_id`, so its next `sync_top_frame` flushes that frame into
/// `frame_storage` at the exact same point full `sync_frames` would have.
pub(crate) fn mark_frame_dirty(world: &mut World, object_id: u16, depth: usize) {
    if !world.frame_storage.contains_key(&object_id) {
        return;
    }
    let bit = if depth < 64 { 1u64 << depth } else { u64::MAX };
    let entry = world.dirty_frames.as_mut().entry(object_id).or_insert(0);
    *entry |= bit;
}

/// A tree's argument and local counts, as its format limits them
/// (legacy lib.rs:1550). Format 0x8000 always has four arguments and no
/// locals, and 0x8001 caps both at four. The local count is a byte.
/// Shared with callers that predict a call's argument count
/// ([`Behavior::frame_dimensions`]).
fn dimensions(behavior: &Behavior) -> Result<(usize, usize), Trap> {
    behavior.frame_dimensions().map_err(|e| match e {
        FrameDimensionsError::Empty => Trap::invalid("BHAV has no instructions".into()),
        FrameDimensionsError::Format(format) => {
            Trap::unsupported(format!("BHAV format {format:#06x}"))
        }
    })
}

/// The words a frame takes in the frame storage: eight for its header,
/// then its parameters and locals, padded to a multiple of four.
fn frame_words(parameters: usize, locals: usize) -> usize {
    8 + ((parameters + locals + 3) & !3)
}

/// The node a call enters at (legacy lib.rs:1783). Only indexed trees
/// (kind 4) use the entry argument, clamped to the last node.
fn entry_node(behavior: &Behavior, entry: i16) -> Result<u16, Trap> {
    if behavior.kind != 4 {
        return Ok(0);
    }
    let entry = u16::try_from(entry)
        .map_err(|_| Trap::unsupported("negative indexed BHAV entry".into()))?;
    let last = behavior.instructions.len().saturating_sub(1);
    Ok(entry.min(u16::try_from(last).unwrap_or(u16::MAX)))
}

/// The little-endian word at `offset` in an instruction's operands.
pub(crate) fn word(operands: &[u8; 8], offset: usize) -> i16 {
    i16::from_le_bytes([operands[offset], operands[offset + 1]])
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::{Library, Program};
    use sims_content::Catalog;
    use sims_formats::saved_objects::Frame;
    use std::collections::BTreeMap;

    fn frame(tree: u16, node: u16, stack_object: i16, params: Vec<i16>, locals: Vec<i16>) -> Frame {
        Frame {
            stack_object,
            tree,
            node,
            parameters: params.into(),
            locals: locals.into(),
            primitive_state: 0,
            code_owner_type: 1,
        }
    }

    #[test]
    fn incremental_sync_top_frame_with_dirty_marks_matches_full_sync_frames() {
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
        let mut world = World::empty();
        world.objects.insert(
            1,
            sims_sim::Object {
                id: 1,
                guid: 1,
                footprint: [0; 4],
                position: [0; 3],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: [0; 8].into(),
                data: vec![0; 64],
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: vec![frame(4096, 1, 7, vec![10, 20], vec![1, 2])],
                relationship_flag: 0,
                relationships: Vec::new(),
                slots: Vec::new(),
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: None,
                registry_word: None,
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            },
        );
        let interpreter = Interpreter::new(&program, &catalog, Stream::Lot);

        let assert_matches_full = |world: &World| {
            let mut full = world.clone();
            let mut m = interpreter.machine(&mut full, 1, 0, false);
            m.sync_frames().unwrap();
            assert_eq!(world.frame_storage.get(&1), full.frame_storage.get(&1));
        };

        // Push depth 1, mutate top frame + lower frame via mark_frame_dirty,
        // push depth 2, then pop twice.
        {
            let mut m = interpreter.machine(&mut world, 1, 0, false);
            m.push_frame(frame(4097, 2, 8, vec![30], vec![0, 0]), false)
                .unwrap();
        }
        // Mutate lower frame 0 (simulating notify/wake/idle) and top frame 1.
        world.objects.get_mut(&1).unwrap().stack[0].parameters[0] = 99;
        world.objects.get_mut(&1).unwrap().stack[0].primitive_state = 5;
        mark_frame_dirty(&mut world, 1, 0);
        world.objects.get_mut(&1).unwrap().stack[1].locals[0] = 42;
        world.objects.get_mut(&1).unwrap().stack[1].node = 9;
        {
            let mut m = interpreter.machine(&mut world, 1, 0, false);
            m.push_frame(frame(4098, 0, 9, vec![], vec![0]), false)
                .unwrap();
        }
        assert!(world.dirty_frames.is_empty());
        // Before frame 2 writes anything, frames 0 and 1 must match full sync.
        {
            let mut m = interpreter.machine(&mut world, 1, 0, false);
            m.sync_top_frame().unwrap();
        }
        assert_matches_full(&world);

        // Mutate depth 2 and pop back to depth 1, then depth 0.
        world.objects.get_mut(&1).unwrap().stack[2].locals[0] = -77;
        {
            let mut m = interpreter.machine(&mut world, 1, 0, false);
            m.pop_frame().unwrap();
        }
        assert_matches_full(&world);
        {
            let mut m = interpreter.machine(&mut world, 1, 0, false);
            m.pop_frame().unwrap();
        }
        assert_matches_full(&world);
    }

    /// The frame that asked for a trip has no identity of its own, so the
    /// tail is forgotten the moment the caller's stack loses it: a tree
    /// that returns and runs again at the same depth is not the asker.
    #[test]
    fn a_trip_tail_is_forgotten_when_its_frame_leaves_the_stack() {
        let (program, catalog) = bare_program_and_catalog();
        let mut world = World::empty();
        world.objects.insert(
            1,
            sims_sim::Object {
                id: 1,
                guid: 1,
                footprint: [0; 4],
                position: [0; 3],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: [0; 8].into(),
                data: vec![0; 64],
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: vec![frame(0x1000, 0, 0, vec![], vec![])],
                relationship_flag: 0,
                relationships: Vec::new(),
                slots: Vec::new(),
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: None,
                registry_word: None,
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            },
        );
        let interpreter = Interpreter::new(&program, &catalog, Stream::Lot);
        let push = |world: &mut World, tree: u16| {
            interpreter
                .machine(world, 1, 0, false)
                .push_frame(frame(tree, 0, 0, vec![], vec![]), false)
                .unwrap();
        };
        let pop = |world: &mut World| interpreter.machine(world, 1, 0, false).pop_frame().unwrap();

        push(&mut world, 0x1001);
        let asking = sims_sim::TripTail::running(&world.objects[&1]).unwrap();
        assert_eq!(
            asking,
            sims_sim::TripTail {
                depth: 2,
                tree: 0x1001
            }
        );
        world.trip_request = Some(sims_sim::TripRequest {
            house: 21,
            leader_guid: 1,
            family: 0,
            caller: 1,
            saved: Vec::new(),
        });
        world.trip_request_tail = Some(asking);

        // A call it makes and returns from leaves it on the stack.
        push(&mut world, 0x1002);
        pop(&mut world);
        assert_eq!(world.trip_request_tail, Some(asking));
        // Another object's stack is not the caller's.
        world.forget_trip_tail_below(2, 0);
        assert_eq!(world.trip_request_tail, Some(asking));

        // It returns: the tail goes, and the same tree run again at the same
        // depth is not taken for it, though `held_by` would match.
        pop(&mut world);
        assert_eq!(world.trip_request_tail, None);
        push(&mut world, 0x1001);
        assert!(asking.held_by(&world.objects[&1]));
        assert_eq!(world.trip_request_tail, None);
        assert!(world.trip_request.is_some(), "the request itself stands");

        // Dropping every frame forgets it too.
        world.trip_request_tail = sims_sim::TripTail::running(&world.objects[&1]);
        interpreter
            .machine(&mut world, 1, 0, false)
            .clear_frames()
            .unwrap();
        assert_eq!(world.trip_request_tail, None);
    }

    #[test]
    fn dirty_lower_frame_survives_world_encode_decode_roundtrip() {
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
        let mut live = World::empty();
        live.objects.insert(
            1,
            sims_sim::Object {
                id: 1,
                guid: 1,
                footprint: [0; 4],
                position: [0; 3],
                unknown_short: 0,
                attributes: Vec::new(),
                temps: [0; 8].into(),
                data: vec![0; 64],
                obsolete_word: 0,
                stack_capacity_bytes: 0,
                stack: vec![frame(4096, 1, 7, vec![10], vec![1])],
                relationship_flag: 0,
                relationships: Vec::new(),
                slots: Vec::new(),
                dynamic_sprites: Vec::new(),
                multipart: None,
                portal: None,
                person: None,
                registry_word: None,
                last_result: false,
                removal_skips_resets: false,
                selected: false,
            },
        );
        let interpreter = Interpreter::new(&program, &catalog, Stream::Lot);
        {
            let mut m = interpreter.machine(&mut live, 1, 0, false);
            m.push_frame(frame(4097, 2, 8, vec![30], vec![0]), false)
                .unwrap();
        }
        // Mutate lower frame 0 (as Idle For Input does) and mark dirty.
        live.objects.get_mut(&1).unwrap().stack[0].parameters[0] = 0;
        live.objects.get_mut(&1).unwrap().stack[0].primitive_state = 1;
        mark_frame_dirty(&mut live, 1, 0);

        // Save/restore drops #[serde(skip)] dirty_frames; World::decode must
        // re-mark frame_storage entries so the next push matches uninterrupted.
        let encoded = live.encode();
        let mut restored = World::decode(&encoded).unwrap();
        assert_eq!(live.hash(), restored.hash());

        for w in [&mut live, &mut restored] {
            let mut m = interpreter.machine(w, 1, 0, false);
            m.push_frame(frame(4098, 0, 9, vec![], vec![0]), false)
                .unwrap();
        }
        assert_eq!(live.frame_storage.get(&1), restored.frame_storage.get(&1));
        assert_eq!(live.hash(), restored.hash());
    }
}
