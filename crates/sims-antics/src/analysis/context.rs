//! What the checker knows about a tree's calls and frame (`LiveContext`) and what it observes (`LiveOptions`).

use super::domains::ParamDomains;
use super::text::{TableLocals, TextLocals};
use super::*;

/// Attributes every object has, whatever its definition says (`sims-vm/src/factory.rs:314`,
/// `sims-vm/src/objects.rs:530`): reading `my.attr[0..8]` never traps.
pub const GUARANTEED_ATTRIBUTES: usize = 8;

/// What the checker may assume about where one side's tree runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveContext {
    /// `(tree_id -> argument count)` for subroutines the tree calls, used to compare
    /// calls whose inline arguments spill into the following instructions.
    pub callee_arities: Option<BTreeMap<u16, usize>>,
    /// How many attributes whatever runs as `me` is known to have. That need not be the
    /// object whose file holds the tree (`call_as` runs a tree as another object), so it
    /// is the smallest count of anything that may run it. Reads of `my.attr[i]` below
    /// this never trap. Defaults to [`GUARANTEED_ATTRIBUTES`].
    pub my_attribute_count: usize,
    /// The tree's own file's `BCON` tables (`chunk id -> values`). When set, and the tree
    /// is a private tree (`4096..=8191`), reads of the owner's tuning constants
    /// (scope 26, tables `0..64`, `sims-vm/src/interpreter.rs:713`) fold to literals.
    pub local_bcons: Option<BTreeMap<u16, Vec<i16>>>,
    /// Trees a call can name that take no arguments and are not indexed (kind 4). A
    /// call to one reads none of its operand bytes (`interpreter.rs:1539`: no argument
    /// words, and `entry_node` ignores the entry for other kinds), so the checker
    /// compares any spelling of them as `[0xFF; 8]`, when `callee_arities` agrees
    /// (`LiveContext::call_reads_no_operands`).
    pub argless_callees: Option<BTreeSet<u16>>,
    /// Values tree parameters are assumed to hold on entry (`tree -> param -> domain`;
    /// `verify-equiv --param-domain`). Empty by default, which assumes nothing. With
    /// one, `Equivalent` holds only for runs that enter each constrained tree inside its
    /// domain. Ignored for kind-4 trees, whose first parameter is their entry node.
    pub param_domains: ParamDomains,
    /// The locals the tree's own file's string tables may make `Dialog` and
    /// `Add/Change Action String` read ([`TextLocals`]). Used for private trees
    /// (`4096..=8191`), whose strings come from their own file (`dialog.rs`,
    /// `string_table`). Without it those primitives may read any local.
    pub text_locals: Option<TextLocals>,
    /// Private trees (`4096..=8191`) of the tree's own file that are not indexed (kind 4)
    /// and whose first node sets the last branch result before anything can read the
    /// value the caller left (`overwrites_last_result_first`). Used only under
    /// `LiveOptions::observe_fault_last_result == false`.
    pub last_result_overwriters: Option<BTreeSet<u16>>,
    /// For private trees (`4096..=8191`) of the tree's own file that are not indexed
    /// (kind 4): the parameters the tree overwrites before anything can see what its
    /// caller passed (`params_written_first`). A call from a private tree to one of
    /// them, with its arguments in its operands (at most 4), compares only the other
    /// arguments (`FrameVal::CallArgs`).
    pub dead_args: Option<BTreeMap<u16, BTreeSet<usize>>>,
    /// For private trees (`4096..=8191`) of the tree's own file that are not indexed
    /// (kind 4): `(may_read_temps, may_write_temps)` bitmasks over `me.temps[0..8]`.
    /// Used in behavioral mode so direct calls to private helpers only observe and havoc
    /// temp registers that the callee (or `[0xFF; 8]` temp-argument passing) may touch.
    pub callee_temp_effects: Option<BTreeMap<u16, (u8, u8)>>,
    /// Private trees (`4096..=8191`) of the tree's own file that are not indexed (kind 4)
    /// and never return `false` (`sims_antics_verify::verify::never_false_trees`): a call to one
    /// from a private tree succeeds or faults, as Random does. Used in behavioral mode.
    pub never_false_callees: Option<BTreeSet<u16>>,
}

impl LiveContext {
    /// Whether node `ins` sets the running object's last branch result before anything
    /// can read the value it had, unless it faults ([`overwrites_last_result_first`],
    /// [`LiveContext::last_result_overwriters`]).
    /// A call names this file's tree only from a private tree (`tree`).
    pub fn overwrites_last_result(&self, tree: u16, ins: &Instruction) -> bool {
        if ins.opcode >= 256 {
            (4096..=8191).contains(&tree)
                && (4096..=8191).contains(&ins.opcode)
                && self
                    .last_result_overwriters
                    .as_ref()
                    .is_some_and(|set| set.contains(&ins.opcode))
        } else {
            overwrites_last_result_first(ins.opcode, &ins.operands)
        }
    }

    /// The locals primitive `opcode` of private tree `tree` reads through its text, when
    /// it formats text from a table [`LiveContext::text_locals`] knows every string of.
    /// `None` when it may read any local, or formats no text.
    pub fn text_reads(&self, tree: u16, opcode: u16, ops: &[u8; 8]) -> Option<BTreeSet<i16>> {
        if !(4096..=8191).contains(&tree) {
            return None;
        }
        match self.text_locals.as_ref()?.primitive(opcode, ops)? {
            TableLocals::Known(slots) => Some(slots),
            TableLocals::Unknown => None,
        }
    }

    /// The arguments a call from private tree `tree` to `callee` passes that the callee
    /// overwrites unseen ([`LiveContext::dead_args`]), when the call's arguments are its
    /// operand words or temps (at most 4 of them, `interpreter.rs:1539`).
    pub fn dead_args(&self, tree: u16, callee: u16) -> Option<&BTreeSet<usize>> {
        if !(4096..=8191).contains(&tree) || !(4096..=8191).contains(&callee) {
            return None;
        }
        let dead = self.dead_args.as_ref()?.get(&callee)?;
        let arity = *self.callee_arities.as_ref()?.get(&callee)?;
        (arity <= 4 && dead.iter().all(|&i| i < arity)).then_some(dead)
    }

    /// Whether a call to tree `id` reads none of its operand bytes: `argless_callees`
    /// lists it and `callee_arities` agrees it takes no arguments. A context that lists
    /// a tree with no count, or with a count above 0, gets its operands compared.
    pub fn call_reads_no_operands(&self, id: u16) -> bool {
        id >= 256
            && self
                .argless_callees
                .as_ref()
                .is_some_and(|set| set.contains(&id))
            && self
                .callee_arities
                .as_ref()
                .and_then(|arities| arities.get(&id))
                == Some(&0)
    }

    /// Whether a call from tree `tree` to `callee` never takes its false branch: both are
    /// private and `callee` is one of [`LiveContext::never_false_callees`].
    pub fn never_false_call(&self, tree: u16, callee: u16) -> bool {
        (4096..=8191).contains(&tree)
            && (4096..=8191).contains(&callee)
            && self
                .never_false_callees
                .as_ref()
                .is_some_and(|set| set.contains(&callee))
    }

    /// `(may_read_temps, may_write_temps)` for a direct call from private tree `tree`
    /// to a private (`4096..=8191`) or trusted global/semi-global (`256..4096` / `8192..`)
    /// callee whose effects were supplied in `self.callee_temp_effects`.
    pub fn callee_temp_effects(&self, tree: u16, callee: u16) -> Option<(u8, u8)> {
        if !(4096..=8191).contains(&tree) || callee < 256 {
            return None;
        }
        self.callee_temp_effects.as_ref()?.get(&callee).copied()
    }
}

/// Whether node `opcode` with `ops` sets the running object's last branch result before
/// anything can read the value it had, unless it faults.
///
/// A node sets it only when its primitive returns a branch (`interpreter.rs:1479`,
/// `:1493`); a yield or a fault leaves it (`interpreter.rs:1426`, `:1452`). Then the old
/// value is read by a resumed primitive, by recovery (`tick.rs` `recover`,
/// `people.rs:1297`, `visits.rs:280`), by a person letting go of an object
/// (`forget.rs:142`), or by a tree some primitive runs on the running object's own
/// stack and pops (`interpreter.rs:1246`). So a node qualifies when it never yields,
/// runs no tree, and cannot make sims-vm run one on the running object:
///
/// - an `Expression` (`expression.rs`) that compares (operators 0, 1, 2, 8, 14, 15, 16),
///   or writes a temporary, parameter or local (scopes 8, 9, 25). Another destination
///   may be global 3, which in co-op mode selects a person (`memory.rs:846`), and
///   moving the selection indicator runs PLACED on either person (`selection.rs:346`,
///   `:413`, `placement.rs:1506`);
/// - a primitive that returns a bool (`primitives.rs`, the `.into()` arms) and touches
///   only data: Change Suit (6), Refresh (7), Own Events (10), Get Distance To (11),
///   Breakpoint (15), Show String (21), Play Sound Event (23), Old Relationship (24),
///   Alter Budget (25), Set Motive Change (29), Test Object Type (32), Find 5 Worst
///   Motives (33), Test Sim Interacting With (37), Set Balloon/Headline (41), Stop All
///   Sounds (48), Notify Out of Idle (49), Add/Change Action String (50), Manage
///   Inventory (51);
/// - Generic Sims Call (1) except routines 19 and 20, which make a person or object and
///   run its Init (`generic.rs:758`, `:762`, `factory.rs:189`);
/// - Random Number (8), Get Direction To (12), Relationship (26) and Set To Next (31),
///   when their destination is a temporary, parameter or local (or, for Set To Next,
///   the stack object), for the reason `Expression`'s must be.
///
/// Every other primitive may yield, run a tree, or run callbacks on the running object
/// (Grab, Drop, Burn, Push Interaction, Find Best Object For, Find Location For, Create
/// New Object Instance, Drop Onto, Snap To Slot), or build a temporary person (Make New
/// Character, UI Effect).
pub fn overwrites_last_result_first(opcode: u16, ops: &[u8; 8]) -> bool {
    let plain = |scope: u16| matches!(scope, 8 | 9 | 25);
    match opcode {
        2 => matches!(ops[5], 0 | 1 | 2 | 8 | 14 | 15 | 16) || plain(u16::from(ops[6])),
        1 => !matches!(u16::from_le_bytes([ops[0], ops[1]]), 19 | 20),
        6 | 7 | 10 | 11 | 15 | 21 | 23 | 24 | 25 | 29 | 32 | 33 | 37 | 41 | 48 | 49 | 50 | 51 => {
            true
        }
        8 | 12 => plain(u16::from_le_bytes([ops[2], ops[3]])),
        26 => plain(u16::from(ops[4])),
        31 => ops[4] & 0x80 == 0 || plain(u16::from(ops[5])),
        _ => false,
    }
}

impl Default for LiveContext {
    fn default() -> Self {
        Self {
            callee_arities: None,
            my_attribute_count: GUARANTEED_ATTRIBUTES,
            local_bcons: None,
            argless_callees: None,
            dead_args: None,
            param_domains: ParamDomains::new(),
            text_locals: None,
            last_result_overwriters: None,
            callee_temp_effects: None,
            never_false_callees: None,
        }
    }
}

/// Bounds and observation policy for `check_bhav_live_equivalent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveOptions {
    /// Most paths explored per tree and entry point before giving up.
    pub max_paths: usize,
    /// Most instructions one path may execute before giving up (loops).
    pub max_steps: usize,
    /// Most pairs of paths with different summaries checked for joint feasibility. A
    /// pair whose conditions contain one branch with opposite outcomes is ruled out
    /// without a check and does not count.
    pub max_pair_checks: usize,
    /// Compare the scratch-pointer state at events and at exit. A caller that reads
    /// Global 34 right after the call observes it (`expression.rs:31`).
    pub observe_scratch_pointer: bool,
    /// Compare the frame's final parameters and locals (on by default). They stay in
    /// the frame storage after the tree returns and become the initial locals of a
    /// later frame at the same depth (`interpreter.rs:1216`), which can read them before
    /// writing them. A difference here is only ever a possible one: it shows only if
    /// such a reader runs.
    pub observe_frame_residue: bool,
    /// Compare the thread's last branch result where something reads it: at exit
    /// (popping the frame of the tree an action started records it in the person's
    /// last action, `object_uses.rs:246`) and before primitives, which may start a tree
    /// that reads it (`found_action.rs:102`, `idle.rs:187`). Two trees that return the
    /// same value from differently-worded final tests differ here.
    pub observe_last_result: bool,
    /// Compare under the behavioral relation (`verify-equiv --behavioral`,
    /// `docs/decisions/20261123-verifier-behavioral-mode.md`): node numbers and frame
    /// storage are not observed. Primitives, calls, reads and writes of untracked
    /// memory, exits, tracked cells, and whether and how a path faults still are. Implies
    /// that frame residue is not observed.
    pub behavioral: bool,
    /// Compare the last branch result on paths that fault (on by default, whatever
    /// `observe_last_result` says). A fault keeps it: play-mode recovery rebuilds an
    /// object's frame with the result its last primitive took (`visits.rs:280`), and
    /// resets a person after copying it into the person's last-action flags
    /// (`people.rs:1297`). Turning this off (`verify-equiv --ignore-fault-last-result`)
    /// is an assumption that nothing reads it after a fault, which the CLI prints.
    pub observe_fault_last_result: bool,
    /// Compare the scratch-pointer state on paths that fault (on by default, whatever
    /// `observe_scratch_pointer` says). A fault leaves it in the object's state
    /// (`World::scratch_ptrs`, cleared only when the object goes away), where the
    /// object's next `Expression` or `UI Effect` reading Global 34 observes it
    /// (`expression.rs:34`, `ui_effect.rs:371`). Turning this off
    /// (`verify-equiv --ignore-fault-scratch-pointer`) is an assumption that nothing
    /// reads it after a fault, which the CLI prints.
    pub observe_fault_scratch_pointer: bool,
    /// Bitmask of `me.temps[0..8]` (bit `k` = `temp[k]`) observed on normal exit
    /// (`Exit::True | Exit::False`) in behavioral mode (`behavioral == true`).
    ///
    /// Defaults to `0xFF` (observe all 8 temps). Strict mode (`behavioral == false`)
    /// ignores this mask and always observes all 8 temps; fault exits always observe
    /// all 8 temps in both modes.
    pub live_out_temps: u8,
    /// In behavioral mode (`behavioral == true`), allow an argument-less tree (`args == 0`)
    /// to transition between `locals == 0` and `locals > 0` when the caller has proven the
    /// tree is NOT `Callback::Main` (`OBJD`/`OBJf` slot 1). `Create New Object Instance`
    /// flags `0x02`/`0x10` only write the newly created object's bottom frame (`Main`,
    /// `sims-vm/src/factory.rs:532`, `create.rs:560`, `:588`), so non-`Main` trees cannot be
    /// entered as a bottom frame. Defaults to `false`; strict mode always ignores this flag.
    pub allow_locals_from_zero: bool,
}

impl LiveOptions {
    /// Whether final parameters and locals are compared.
    pub fn observes_residue(&self) -> bool {
        self.observe_frame_residue && !self.behavioral
    }
}

impl Default for LiveOptions {
    fn default() -> Self {
        Self {
            max_paths: 4096,
            max_steps: 2048,
            max_pair_checks: 250_000,
            observe_scratch_pointer: true,
            observe_frame_residue: true,
            observe_last_result: true,
            behavioral: false,
            observe_fault_last_result: true,
            observe_fault_scratch_pointer: true,
            live_out_temps: 0xFF,
            allow_locals_from_zero: false,
        }
    }
}
