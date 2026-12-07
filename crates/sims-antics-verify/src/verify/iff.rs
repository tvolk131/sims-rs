//! Whole-file equivalence: two IFF files that differ only in `BHAV` bodies.
//!
//! The comparison is strict about structure. Unless both files are the same bytes
//! apart from `BHAV` bodies (and the sizes and offsets those move; see
//! `structure_problem`), and neither file has two chunks of one type and ID, the result
//! is `Inconclusive`: the loaders (the original's and `sims-vm`'s) would otherwise
//! have to be modeled for every resource type, and each round of review found another
//! loader corner. Within that precondition only `BHAV` bodies differ, and each
//! differing pair goes through [`check_bhav_equivalent_combined`]. A tree counts as the
//! same only if every tree it may run does too ([`tree_reach`]). Reports name chunks
//! only, never their contents.

use super::domains::{ParamDomain, ParamDomains};
use super::live::{
    MY_DATA_LOCKOUT, MY_DATA_WORDS, arity_temp_mask, builtin_temp_reads_no_write, frame_dims,
    overwrites_last_result_first, params_written_first, scope_reads_temps,
};
use super::text::TextLocals;
use super::{
    EquivMethod, EquivOptions, EquivResult, LiveContext, LiveOptions, bhav_param_limit,
    check_bhav_equivalent_combined, context_mismatch, never_branches_false, reads_no_call_operands,
    word_i16,
};
use sims_antics::arity_catalog::vm_kept_bhavs;
use sims_antics::error::{Error, Result};
use sims_antics::ir::BhavChunk;
use sims_antics::lift::lift_bhav;
use sims_antics::lower::{TARGET_ERROR, TARGET_FALSE, TARGET_TRUE};
use sims_formats::behavior::{Behavior, InteractionTable};
use sims_formats::execution::{ObjectFunctions, constants};
use sims_formats::iff::{Chunk, DELETED, Iff};
use sims_formats::strings::StringTable;
use std::collections::{BTreeMap, BTreeSet};

// `callees` and `structure` call `super::live::frame_dims`, as they did before the split.
use super::live;

mod arity_tables;
mod callees;
mod check;
mod library;
mod live_out;
mod structure;
mod temp_effects;

use arity_tables::{argless, arities, bcons, has_bhav};
pub use arity_tables::{library_argless_from_iff, library_arities_from_iff};
pub use callees::never_false_trees;
pub use callees::{Reach, check_tree_with_callees, same_tree_bytes, tree_reach};
use callees::{
    common_dead_args, dead_args, dependency_options, last_result_overwriters, lift_all,
    needs_callees,
};
pub use check::check_iff_equivalent;
use library::{DEFINITION_CALLBACKS, inline_call_words, runnable_chunk_nodes, runnable_nodes};
pub use library::{compute_callee_temp_effects, par_map};
pub use library::{library_private_callers_from_iff, library_temp_effects_from_iff};
pub use live_out::compute_live_out_temps;
use live_out::live_out_analysis;
pub use structure::single_file_problem;
use structure::{compare_bhav, lift, structure_problem};
use temp_effects::{
    ENGINE_NAMED_TREES, callee_entry_safe, compute_def_locals, compute_temp_effects_in_range,
    expr_cannot_fault, random_cannot_fault,
};
pub use temp_effects::{common_callee_temp_effects, main_callback_trees};

/// Audit of trusted global (`256..=4095`) and semi-global (`8192..`) libraries for calls
/// back into an object's private trees (`4096..=8191`, `sims-vm/src/interpreter.rs:781`).
///
/// Used only in behavioral mode (`LiveOptions::behavioral`) to prove no external library
/// tree calls a private tree whose dead live-out temps are masked. When an object
/// references globals or semi-globals whose scope was not audited here, dead live-out temp
/// masking conservatively falls back to `0xFF` across the file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryPrivateCallers {
    /// `Global.iff` (`256..=4095`) was audited.
    pub globals_audited: bool,
    /// The object's semi-global library (`8192..`) was audited.
    pub semiglobal_audited: bool,
    /// Private BHAV IDs (`4096..=8191`) called directly by any audited library tree, or
    /// named as an action or guard by a semi-global interaction table an object may use.
    pub called_private_ids: BTreeSet<u16>,
    /// Lowercased (untrimmed) tree names from `Global.iff`'s `STR# 303` table, which any
    /// `RunTreeByName` using the global string table may invoke.
    pub global_named_trees: BTreeSet<String>,
    /// Whether any audited semi-global tree calls a global tree (`256..=4095`) or uses the
    /// global `STR# 303` table, requiring `globals_audited` to rule out transitive calls.
    pub calls_globals: bool,
    /// Whether any audited library had an unparseable BHAV or `STR# 303` chunk
    /// (conservatively pins all private trees to `0xFF`).
    pub incomplete: bool,
}

impl LibraryPrivateCallers {
    /// Unions `other` into `self` (preserving conservative audit flags and callee sets).
    pub fn merge(&mut self, other: &Self) {
        self.globals_audited |= other.globals_audited;
        self.semiglobal_audited |= other.semiglobal_audited;
        self.called_private_ids.extend(&other.called_private_ids);
        self.global_named_trees
            .extend(other.global_named_trees.iter().cloned());
        self.calls_globals |= other.calls_globals;
        self.incomplete |= other.incomplete;
    }
}

/// Options for [`check_iff_equivalent`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IffEquivOptions {
    /// Bounds for the lockstep checker.
    pub lockstep: EquivOptions,
    /// Bounds and observation policy for the live-output checker.
    pub live: LiveOptions,
    /// Attributes whatever runs these trees as `me` is known to have (see
    /// [`LiveContext::my_attribute_count`]).
    pub my_attribute_count: usize,
    /// Compare only this `BHAV`.
    pub tree: Option<u16>,
    /// Arities of the global (256 to 4095) and semi-global (8192 and up) libraries the
    /// game loads, by tree ID, so calls into them with more than four inline arguments
    /// compare exactly. Entries for private IDs are ignored: those come from the file.
    pub extra_arities: BTreeMap<u16, usize>,
    /// Trees of those libraries that take no arguments and are not indexed
    /// ([`library_argless_from_iff`], [`LiveContext::argless_callees`]). An ID counts
    /// only when `extra_arities` also gives it 0 arguments. Private IDs are ignored
    /// here too.
    pub extra_argless: BTreeSet<u16>,
    /// Values tree parameters are assumed to hold on entry (see
    /// [`LiveContext::param_domains`]). Empty by default, which assumes nothing. The
    /// files' own calls to a constrained tree are checked against it
    /// ([`IffEquivReport::assumptions`]).
    pub param_domains: ParamDomains,
    /// Private trees assumed to behave the same in both files (`verify-equiv
    /// --assume-equiv`), whatever their own check says, unless it showed them to differ.
    /// Empty by default. Each one applied is an [`IffEquivReport::assumptions`] line, and
    /// every verdict that depends on it holds only if it does.
    pub assume_equiv: BTreeSet<u16>,
    /// Conservative `(may_read_temps, may_write_temps)` bitmasks over `me.temps[0..8]`
    /// for trusted global (`256..4096`) and semi-global (`8192..`) library trees
    /// ([`library_temp_effects_from_iff`]). Used only in behavioral mode (`live.behavioral`).
    /// Entries for private IDs (`4096..=8191`) are ignored: those come from the file.
    pub extra_temp_effects: BTreeMap<u16, (u8, u8)>,
    /// Audit of external global/semi-global libraries for calls back into private trees
    /// ([`library_private_callers_from_iff`]). Used only in behavioral mode.
    pub library_private_callers: LibraryPrivateCallers,
}

impl Default for IffEquivOptions {
    fn default() -> Self {
        Self {
            lockstep: EquivOptions::default(),
            live: LiveOptions::default(),
            my_attribute_count: super::GUARANTEED_ATTRIBUTES,
            tree: None,
            extra_arities: BTreeMap::new(),
            extra_argless: BTreeSet::new(),
            param_domains: ParamDomains::new(),
            assume_equiv: BTreeSet::new(),
            extra_temp_effects: BTreeMap::new(),
            library_private_callers: LibraryPrivateCallers::default(),
        }
    }
}

/// Whether the VM runs tree `id` from the file of the object that runs it: only the
/// private trees, 4096 to 8191. A call to 256..=4095 runs the global library's tree and
/// one to 8192 and up the semi-global library's, whatever the object's own file holds
/// under that ID (`program.rs:1015`, `interpreter.rs:695`).
#[must_use]
pub fn runs_from_own_file(id: u16) -> bool {
    (4096..=8191).contains(&id)
}

/// Why `sims-antics` will not compare tree `id` of an object's file, if it will not.
#[must_use]
pub fn not_run_from_file(id: u16) -> Option<String> {
    (!runs_from_own_file(id)).then(|| {
        format!(
            "the VM never runs BHAV #{id} from an object's file: it takes {} from the {} \
             library",
            if id < 256 {
                "IDs below 256 as primitives, not trees, and 256 to 4095"
            } else if id < 4096 {
                "256 to 4095"
            } else {
                "8192 and up"
            },
            if id < 4096 { "global" } else { "semi-global" }
        )
    })
}

/// How one resource compares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceVerdict {
    /// Byte-identical.
    Identical,
    /// Different bytes, same behavior or value; `how` says what proved it.
    Equivalent { how: String },
    /// Shown to differ by running both trees in `sims-vm`.
    Different { why: String },
    /// Could not be decided.
    Inconclusive { why: String },
}

/// One resource's comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceReport {
    pub tag: [u8; 4],
    pub id: u16,
    pub verdict: ResourceVerdict,
    /// Differences that do not change behavior (a tree's format or revision word).
    pub notes: Vec<String>,
}

impl ResourceReport {
    /// `"BHAV #4143"`.
    #[must_use]
    pub fn name(&self) -> String {
        format!("{} #{}", String::from_utf8_lossy(&self.tag), self.id)
    }
}

/// Overall result of [`check_iff_equivalent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IffVerdict {
    Equivalent,
    Different,
    Inconclusive,
}

impl IffVerdict {
    /// Process exit code for the CLI: 0, 1, 2.
    #[must_use]
    pub fn exit_code(self) -> i32 {
        match self {
            Self::Equivalent => 0,
            Self::Different => 1,
            Self::Inconclusive => 2,
        }
    }
}

/// Every resource's comparison, plus file-level problems.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IffEquivReport {
    pub resources: Vec<ResourceReport>,
    /// Why the files fall outside the structural precondition (see the module docs).
    pub file_problems: Vec<String>,
    /// Every parameter domain assumed ([`IffEquivOptions::param_domains`]): applied or
    /// not and why, and how the files' own calls to the tree stand against it. Also every
    /// tree assumed equivalent ([`IffEquivOptions::assume_equiv`]) and every other
    /// assumption the options make.
    pub assumptions: Vec<String>,
    /// When the verdict is `Inconclusive` only because of some private trees whose
    /// checks could not decide them: those trees. Assuming them equivalent
    /// (`--assume-equiv`) would make every other resource proven, so the files are
    /// equivalent modulo this set. `None` otherwise.
    pub equivalent_modulo: Option<BTreeSet<u16>>,
}

impl IffEquivReport {
    /// `Inconclusive` if the files fall outside the structural precondition, else
    /// `Different` if a tree pair was shown to differ, else `Inconclusive` if any could
    /// not be decided, else `Equivalent`.
    #[must_use]
    pub fn verdict(&self) -> IffVerdict {
        if !self.file_problems.is_empty() {
            IffVerdict::Inconclusive
        } else if self
            .resources
            .iter()
            .any(|r| matches!(r.verdict, ResourceVerdict::Different { .. }))
        {
            IffVerdict::Different
        } else if self
            .resources
            .iter()
            .any(|r| matches!(r.verdict, ResourceVerdict::Inconclusive { .. }))
        {
            IffVerdict::Inconclusive
        } else {
            IffVerdict::Equivalent
        }
    }
}
