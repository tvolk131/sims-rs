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
    check_bhav_equivalent_combined, context_mismatch, is_always_true_instruction,
    reads_no_call_operands, word_i16,
};
use crate::arity_catalog::vm_kept_bhavs;
use crate::error::{Error, Result};
use crate::ir::BhavChunk;
use crate::lift::lift_bhav;
use crate::lower::{TARGET_ERROR, TARGET_FALSE, TARGET_TRUE};
use sims_formats::behavior::{Behavior, InteractionTable};
use sims_formats::execution::{ObjectFunctions, constants};
use sims_formats::iff::{Chunk, DELETED, Iff};
use sims_formats::strings::StringTable;
use std::collections::{BTreeMap, BTreeSet};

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
    /// Private BHAV IDs (`4096..=8191`) called directly by any audited library tree.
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

/// Compares two IFF files that may differ only in `BHAV` bodies.
///
/// # Errors
/// Returns an error when either file is not a parseable IFF, or `opts.tree` names a
/// tree neither file has.
pub fn check_iff_equivalent(a: &[u8], b: &[u8], opts: &IffEquivOptions) -> Result<IffEquivReport> {
    let iff_a = Iff::parse(a.to_vec()).map_err(|e| Error::new(format!("file A: {e}")))?;
    let iff_b = Iff::parse(b.to_vec()).map_err(|e| Error::new(format!("file B: {e}")))?;
    if let Some(tree) = opts.tree {
        if let Some(why) = not_run_from_file(tree) {
            return Err(Error::new(why));
        }
        if !has_bhav(&iff_a, tree) && !has_bhav(&iff_b, tree) {
            return Err(Error::new(format!("neither file contains BHAV #{tree}")));
        }
    }
    let mut report = IffEquivReport::default();
    for (side, iff) in [("A", &iff_a), ("B", &iff_b)] {
        if let Some(problem) = single_file_problem(iff) {
            report.file_problems.push(format!("file {side}: {problem}"));
        }
    }
    report
        .file_problems
        .extend(structure_problem(&iff_a, &iff_b));
    if !report.file_problems.is_empty() {
        return Ok(report);
    }
    // The structure check leaves the same chunks, in the same order, on both sides.
    let (trees_a, trees_b) = (lift_all(&iff_a), lift_all(&iff_b));
    let (arities_a, arities_b) = (
        arities(&iff_a, &opts.extra_arities),
        arities(&iff_b, &opts.extra_arities),
    );
    let common_dead = common_dead_args(
        dead_args(&trees_a, &arities_a, opts.live.behavioral),
        &dead_args(&trees_b, &arities_b, opts.live.behavioral),
    );
    let lib_effects: BTreeMap<u16, (u8, u8)> = opts
        .extra_temp_effects
        .iter()
        .filter(|&(&id, _)| id >= 256 && !runs_from_own_file(id))
        .map(|(&id, &eff)| (id, eff))
        .collect();
    let common_temp_effects = opts.live.behavioral.then(|| {
        let mut eff = common_callee_temp_effects(
            &compute_callee_temp_effects(&trees_a, &arities_a, &lib_effects),
            &compute_callee_temp_effects(&trees_b, &arities_b, &lib_effects),
        );
        for (&id, &e) in &lib_effects {
            eff.insert(id, e);
        }
        eff
    });
    let live_out_by_tree: Option<BTreeMap<u16, u8>> = opts.live.behavioral.then(|| {
        let a_map = compute_live_out_temps(
            &iff_a,
            &trees_a,
            &arities_a,
            &lib_effects,
            &opts.library_private_callers,
            opts.my_attribute_count,
        );
        let b_map = compute_live_out_temps(
            &iff_b,
            &trees_b,
            &arities_b,
            &lib_effects,
            &opts.library_private_callers,
            opts.my_attribute_count,
        );
        let mut merged = BTreeMap::new();
        for &id in trees_a.keys().chain(trees_b.keys()) {
            let ma = a_map.get(&id).copied().unwrap_or(0xFF);
            let mb = b_map.get(&id).copied().unwrap_or(0xFF);
            merged.insert(id, (ma | mb) & opts.live.live_out_temps);
        }
        merged
    });
    let ctx = |iff: &Iff, trees: &BTreeMap<u16, BhavChunk>| LiveContext {
        dead_args: Some(common_dead.clone()),
        callee_arities: Some(arities(iff, &opts.extra_arities)),
        my_attribute_count: opts.my_attribute_count,
        local_bcons: Some(bcons(iff)),
        argless_callees: Some(argless(iff, &opts.extra_argless, &opts.extra_arities)),
        param_domains: opts.param_domains.clone(),
        text_locals: Some(TextLocals::from_iff(iff)),
        last_result_overwriters: Some(last_result_overwriters(trees)),
        callee_temp_effects: common_temp_effects.clone(),
    };
    let (ctx_a, ctx_b) = (ctx(&iff_a, &trees_a), ctx(&iff_b, &trees_b));
    let main_trees: Option<BTreeSet<u16>> = opts
        .live
        .behavioral
        .then(|| {
            let (Some(ma), Some(mb)) = (main_callback_trees(&iff_a), main_callback_trees(&iff_b))
            else {
                return None;
            };
            Some(ma.into_iter().chain(mb).collect())
        })
        .flatten();
    let tree_opts = |base: &IffEquivOptions, id: u16| -> IffEquivOptions {
        let mut o = base.clone();
        if o.live.behavioral {
            if let Some(mask) = live_out_by_tree.as_ref().and_then(|m| m.get(&id).copied()) {
                o.live.live_out_temps = mask;
            }
            if let Some(mains) = main_trees.as_ref()
                && !mains.contains(&id)
            {
                o.live.allow_locals_from_zero = true;
            }
        }
        o
    };
    // The trees a call can reach in the file: only private ones. A call to any other ID
    // runs a library tree, which [`tree_reach`] treats as opaque.
    let ids: BTreeSet<u16> = iff_a
        .chunks
        .iter()
        .filter(|c| &c.tag == b"BHAV" && runs_from_own_file(c.id))
        .map(|c| c.id)
        .collect();
    let needed: BTreeSet<u16> = match opts.tree {
        Some(tree) => tree_reach(tree, &ids, &trees_a, &trees_b).trees,
        None => ids.clone(),
    };
    let mut verdicts: BTreeMap<u16, (ResourceVerdict, Vec<String>)> = BTreeMap::new();
    let mut to_check = Vec::new();
    for (ca, cb) in iff_a.chunks.iter().zip(&iff_b.chunks) {
        if &ca.tag == b"BHAV" && !runs_from_own_file(ca.id) && opts.tree.is_none() {
            // The VM never runs it from this file, so it is compared as bytes only.
            let verdict = if iff_a.data(ca) == iff_b.data(cb) {
                ResourceVerdict::Identical
            } else {
                ResourceVerdict::Inconclusive {
                    why: not_run_from_file(ca.id).unwrap_or_default(),
                }
            };
            verdicts.insert(ca.id, (verdict, Vec::new()));
        } else if &ca.tag == b"BHAV" && needed.contains(&ca.id) {
            to_check.push((ca, cb));
        }
    }
    // Each tree is checked on its own, so the checks run in parallel; the results go
    // back in chunk order.
    let checked = par_map(&to_check, |&(ca, cb)| {
        let mut notes = Vec::new();
        let per_tree = tree_opts(opts, ca.id);
        let verdict = compare_bhav(
            ca.id, ca, cb, &iff_a, &iff_b, &ctx_a, &ctx_b, &per_tree, &mut notes,
        );
        (verdict, notes)
    });
    for ((ca, _), result) in to_check.iter().zip(checked) {
        verdicts.insert(ca.id, result);
    }
    // As a tree in another's reach, each tree must be proven under the stricter
    // policy (see [`dependency_options`]).
    let strict = IffEquivOptions {
        live: dependency_options(&opts.live),
        ..opts.clone()
    };
    let mut dependency_verdicts = verdicts.clone();
    let (assumptions, violations) =
        domain_calls(&opts.param_domains, &iff_a, &iff_b, &ctx_a, &ctx_b);
    report.assumptions = assumptions;
    if let Some(ref masks) = live_out_by_tree {
        for &(ca, cb) in &to_check {
            if iff_a.data(ca) == iff_b.data(cb) {
                continue;
            }
            if let Some(&mask) = masks.get(&ca.id)
                && mask != 0xFF
            {
                report.assumptions.push(format!(
                    "BHAV #{} dead live-out temp mask ({mask:#04x}): assumes no out-of-model \
                     stack-overflow or budget fault, external RunTreeByName, library caller, or \
                     other object's TTAB guard in an autonomy scan reads masked-out temp registers \
                     on return",
                    ca.id
                ));
            }
        }
    }
    if !opts.live.observe_fault_last_result {
        report.assumptions.push(
            "a path that faults is compared without the last branch result it leaves \
             (--ignore-fault-last-result): nothing reads it after the fault, although \
             play-mode recovery keeps it in the object's rebuilt frame and copies it into \
             a reset person's last-action flags"
                .to_owned(),
        );
    }
    if !opts.live.observe_fault_scratch_pointer {
        report.assumptions.push(
            "a path that faults is compared without the scratch-pointer state it leaves \
             (--ignore-fault-scratch-pointer): nothing reads it after the fault, although \
             the object keeps it and its next Expression or UI Effect reading Global 34 \
             observes it"
                .to_owned(),
        );
    }
    if strict.live != opts.live {
        let recheck: Vec<(&Chunk, &Chunk)> = iff_a
            .chunks
            .iter()
            .zip(&iff_b.chunks)
            .filter(|(ca, _)| {
                &ca.tag == b"BHAV"
                    && runs_from_own_file(ca.id)
                    && matches!(
                        verdicts.get(&ca.id),
                        Some((ResourceVerdict::Equivalent { .. }, _))
                    )
            })
            .collect();
        let rechecked = par_map(&recheck, |&(ca, cb)| {
            let per_tree = tree_opts(&strict, ca.id);
            compare_bhav(
                ca.id,
                ca,
                cb,
                &iff_a,
                &iff_b,
                &ctx_a,
                &ctx_b,
                &per_tree,
                &mut Vec::new(),
            )
        });
        for ((ca, _), verdict) in recheck.iter().zip(rechecked) {
            dependency_verdicts.insert(ca.id, (verdict, Vec::new()));
        }
    }
    // A tree proven equivalent only for its assumed domain is not shown the same where
    // the file itself calls it outside the domain.
    for (id, why) in &violations {
        for map in [&mut verdicts, &mut dependency_verdicts] {
            if let Some((verdict @ ResourceVerdict::Equivalent { .. }, _)) = map.get_mut(id) {
                *verdict = ResourceVerdict::Inconclusive { why: why.clone() };
            }
        }
    }
    type Verdicts = BTreeMap<u16, (ResourceVerdict, Vec<String>)>;
    // Assumes tree `id` behaves the same: its own verdict and its verdict as a tree
    // another may run become EQUIVALENT where they were INCONCLUSIVE. Returns why each
    // was not proven, or why the assumption does not apply. A tree shown to differ in
    // either check is never assumed, and nothing DIFFERENT is ever replaced. The
    // "EQUIVALENT modulo" dry run below goes through the same function, so what it
    // advertises is exactly what `--assume-equiv` would give.
    let assume_tree = |id: u16,
                       verdicts: &mut Verdicts,
                       dependency_verdicts: &mut Verdicts|
     -> std::result::Result<(Option<String>, Option<String>), String> {
        let defined = |trees: &BTreeMap<u16, BhavChunk>| trees.contains_key(&id);
        if !runs_from_own_file(id) {
            return Err(not_run_from_file(id).unwrap_or_default());
        }
        if !defined(&trees_a) || !defined(&trees_b) {
            return Err("not both files define it".to_owned());
        }
        if !verdicts.contains_key(&id) {
            return Err("no tree checked can run it".to_owned());
        }
        let differs = |map: &Verdicts| {
            matches!(
                map.get(&id).map(|(v, _)| v),
                Some(ResourceVerdict::Different { .. })
            )
        };
        if differs(verdicts) || differs(dependency_verdicts) {
            return Err("it was shown to differ".to_owned());
        }
        let assume = |verdict: &mut ResourceVerdict| match verdict {
            ResourceVerdict::Inconclusive { why } => {
                let unproven = why.clone();
                *verdict = ResourceVerdict::Equivalent {
                    how: format!("ASSUMED by --assume-equiv, not proven: {unproven}"),
                };
                Some(unproven)
            }
            _ => None,
        };
        let own = verdicts.get_mut(&id).and_then(|(v, _)| assume(v));
        let dependency = dependency_verdicts
            .get_mut(&id)
            .and_then(|(v, _)| assume(v));
        Ok((own, dependency))
    };
    let mut applied = BTreeSet::new();
    for &id in &opts.assume_equiv {
        let result = assume_tree(id, &mut verdicts, &mut dependency_verdicts);
        if result.is_ok() {
            applied.insert(id);
        }
        let line = match result {
            Err(why) => format!(
                "BHAV #{id} behaves the same in both files (--assume-equiv): NOT APPLIED ({why})"
            ),
            Ok((None, None)) => {
                format!(
                    "BHAV #{id} behaves the same in both files (--assume-equiv): already proven"
                )
            }
            Ok((Some(why), _)) => format!(
                "BHAV #{id} behaves the same in both files (--assume-equiv): NOT PROVEN ({why}); \
                 every verdict that depends on it holds only if it does"
            ),
            Ok((None, Some(why))) => format!(
                "BHAV #{id} behaves the same in both files when a primitive runs it as an \
                 object use (--assume-equiv): NOT PROVEN with its last result and frame \
                 observed ({why}); every verdict that depends on it holds only if it does"
            ),
        };
        report.assumptions.push(line);
    }
    let resources = |verdicts: &Verdicts, dependency_verdicts: &Verdicts| {
        let mut out = Vec::new();
        for ca in &iff_a.chunks {
            let is_bhav = &ca.tag == b"BHAV";
            if is_bhav && opts.tree.is_some_and(|tree| ca.id != tree) {
                continue;
            }
            let (verdict, notes) = if is_bhav && runs_from_own_file(ca.id) {
                let (verdict, notes) = verdicts[&ca.id].clone();
                (
                    needs_callees(
                        ca.id,
                        verdict,
                        &ids,
                        &trees_a,
                        &trees_b,
                        dependency_verdicts,
                    ),
                    notes,
                )
            } else if is_bhav {
                verdicts[&ca.id].clone()
            } else {
                (ResourceVerdict::Identical, Vec::new())
            };
            out.push(ResourceReport {
                tag: ca.tag,
                id: ca.id,
                verdict,
                notes,
            });
        }
        out
    };
    report.resources = resources(&verdicts, &dependency_verdicts);
    // Which trees' own checks the inconclusive verdicts come down to: assume every
    // private tree that is not proven (as itself, or as a tree another may run), the
    // way `--assume-equiv` would, and see whether every resource then is. The set also
    // names the trees this run already assumed, so it is a complete `--assume-equiv`
    // list on its own.
    if report.verdict() == IffVerdict::Inconclusive {
        let (mut assumed, mut assumed_deps) = (verdicts.clone(), dependency_verdicts.clone());
        let mut unproven = applied;
        for &id in &ids {
            let inconclusive = [&verdicts, &dependency_verdicts].iter().any(|map| {
                matches!(
                    map.get(&id).map(|(v, _)| v),
                    Some(ResourceVerdict::Inconclusive { .. })
                )
            });
            if inconclusive && assume_tree(id, &mut assumed, &mut assumed_deps).is_ok() {
                unproven.insert(id);
            }
        }
        let all_proven = resources(&assumed, &assumed_deps).iter().all(|r| {
            matches!(
                r.verdict,
                ResourceVerdict::Identical | ResourceVerdict::Equivalent { .. }
            )
        });
        if all_proven && !unproven.is_empty() {
            report.equivalent_modulo = Some(unproven);
        }
    }
    Ok(report)
}

/// How each assumed parameter domain stands in the two files: whether it applies (to a
/// private tree both files define, not kind 4, below its argument count) and, for each
/// call to it from a tree of either file, whether the call is **discharged** (every
/// constrained argument is a literal inside the domain), **violates** the domain (a
/// literal outside it), or is **not discharged** (it passes temps, or its arguments run
/// past the tree's end). Returns the report lines and, per tree, why a violation makes
/// its proof not apply.
fn domain_calls(
    domains: &ParamDomains,
    iff_a: &Iff,
    iff_b: &Iff,
    ctx_a: &LiveContext,
    ctx_b: &LiveContext,
) -> (Vec<String>, BTreeMap<u16, String>) {
    const LISTED: usize = 8;
    let mut lines = Vec::new();
    let mut violations: BTreeMap<u16, String> = BTreeMap::new();
    let kept = |iff: &Iff| -> BTreeMap<u16, Behavior> {
        vm_kept_bhavs(iff)
            .chunks
            .into_iter()
            .filter_map(|c| Behavior::parse(iff.data(c)).ok().map(|b| (c.id, b)))
            .collect()
    };
    if domains.is_empty() {
        return (lines, violations);
    }
    let sides = [("A", kept(iff_a), ctx_a), ("B", kept(iff_b), ctx_b)];
    for (&tree, params) in domains {
        let shape = sides
            .iter()
            .map(|(_, trees, _)| trees.get(&tree).map(|t| (t.kind, bhav_param_limit(t))))
            .collect::<Vec<_>>();
        let not_applied = if !runs_from_own_file(tree) {
            Some(not_run_from_file(tree).unwrap_or_default())
        } else if shape.iter().any(Option::is_none) {
            Some("not both files define it".to_owned())
        } else if shape.iter().flatten().any(|&(kind, _)| kind == 4) {
            Some("it is kind 4, so its first parameter is the entry node".to_owned())
        } else {
            None
        };
        let args = shape.iter().flatten().map(|&(_, n)| n).min().unwrap_or(0);
        let mut applied: Vec<(u16, &ParamDomain)> = Vec::new();
        for (&index, domain) in params {
            let why = not_applied.clone().or_else(|| {
                (usize::from(index) >= args).then(|| format!("the tree takes {args} argument(s)"))
            });
            match why {
                Some(why) => lines.push(format!(
                    "BHAV #{tree} param[{index}] in {{{domain}}}: NOT APPLIED ({why})"
                )),
                None => applied.push((index, domain)),
            }
        }
        if applied.is_empty() {
            continue;
        }
        let (mut discharged, mut open, mut violated) = (0usize, Vec::new(), Vec::new());
        for (side, trees, ctx) in &sides {
            let arity = ctx
                .callee_arities
                .as_ref()
                .and_then(|m| m.get(&tree).copied());
            for (&caller, bhav) in trees.iter().filter(|(id, _)| runs_from_own_file(**id)) {
                let runs = runnable_nodes(bhav);
                for (node, ins) in bhav.instructions.iter().enumerate() {
                    // A row no entry reaches is never run as a node: it may be another
                    // call's spilled arguments, whatever its opcode field says.
                    if ins.opcode != tree || !runs[node] {
                        continue;
                    }
                    let at = format!("{side} #{caller} node {node}");
                    let words = match arity {
                        _ if ins.operands == [0xFF; 8] => None,
                        Some(n) => inline_call_words(&bhav.instructions, node, n),
                        None => None,
                    };
                    let Some(words) = words else {
                        open.push(at);
                        continue;
                    };
                    let bad: Vec<String> = applied
                        .iter()
                        .filter_map(|&(i, d)| {
                            let v = *words.get(usize::from(i))?;
                            (!d.contains(v)).then(|| format!("param[{i}] = {v}"))
                        })
                        .collect();
                    if bad.is_empty() {
                        discharged += 1;
                    } else {
                        violated.push(format!("{at} passes {}", bad.join(", ")));
                    }
                }
            }
        }
        let list = |items: &[String]| {
            let mut text = items
                .iter()
                .take(LISTED)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ");
            if items.len() > LISTED {
                text.push_str(&format!("; and {} more", items.len() - LISTED));
            }
            text
        };
        for (index, domain) in &applied {
            lines.push(format!(
                "BHAV #{tree} param[{index}] in {{{domain}}}: applied"
            ));
        }
        lines.push(format!(
            "BHAV #{tree} callers in the files: {discharged} discharged, {} not discharged{}, {} violating{}",
            open.len(),
            if open.is_empty() {
                String::new()
            } else {
                format!(" (assumed: {})", list(&open))
            },
            violated.len(),
            if violated.is_empty() {
                String::new()
            } else {
                format!(" ({})", list(&violated))
            }
        ));
        if !violated.is_empty() {
            violations.insert(
                tree,
                format!(
                    "equivalent only for the assumed parameter domain, which a call in the \
                     files violates: {}",
                    list(&violated)
                ),
            );
        }
    }
    (lines, violations)
}

/// Which nodes of `bhav` the VM can run: those reachable from an entry over the edges
/// the VM can take. A kind-4 tree is entered at any node (`interpreter.rs:964`); every
/// other tree at node 0. Node indices past 250 never run: a target there is invalid or
/// an exit (`interpreter.rs:1695`). An instruction that always succeeds (an assignment,
/// say) never takes its false edge, and Random never does (`random.rs`).
fn runnable_nodes(bhav: &Behavior) -> Vec<bool> {
    const LAST_NODE: usize = 250;
    let n = bhav.instructions.len();
    let runnable = n.min(LAST_NODE + 1);
    let mut runs = vec![false; n];
    let mut stack: Vec<usize> = if bhav.kind == 4 {
        (0..runnable).collect()
    } else {
        vec![0]
    };
    while let Some(node) = stack.pop() {
        if node >= runnable || runs[node] {
            continue;
        }
        runs[node] = true;
        let ins = &bhav.instructions[node];
        stack.push(usize::from(ins.on_true));
        let always_true = ins.opcode == 8 || is_always_true_instruction(ins);
        if !always_true {
            stack.push(usize::from(ins.on_false));
        }
    }
    runs
}

/// The `arity` argument words a call at `node` passes inline: its operand words, then
/// (past four) the bytes of the following nodes (`interpreter.rs:1539`). `None` when they
/// run past the tree's end.
fn inline_call_words(
    instructions: &[sims_formats::behavior::Instruction],
    node: usize,
    arity: usize,
) -> Option<Vec<i16>> {
    let mut bytes: Vec<u8> = instructions.get(node)?.operands.to_vec();
    for next in &instructions[node + 1..] {
        if bytes.len() >= 2 * arity {
            break;
        }
        bytes.extend_from_slice(&next.opcode.to_le_bytes());
        bytes.extend_from_slice(&[next.on_true, next.on_false]);
        bytes.extend_from_slice(&next.operands);
    }
    if bytes.len() < 2 * arity {
        return None;
    }
    Some(
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .take(arity)
            .map(|&w| i16::from_le_bytes(w))
            .collect(),
    )
}

/// `f` of every item, in order, computed on up to `available_parallelism` threads.
/// Items are handed out one at a time, so one slow item does not hold up a batch.
pub(crate) fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(items.len());
    if threads <= 1 {
        return items.iter().map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(i) else {
                            break out;
                        };
                        out.push((i, f(item)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| match w.join() {
                Ok(out) => out,
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    });
    done.sort_unstable_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, r)| r).collect()
}

/// OBJD byte offsets of the 30 callback slots when no `OBJf` table exists
/// (`sims-vm` `program.rs` `DEFINITION_CALLBACKS`).
const DEFINITION_CALLBACKS: [usize; 30] = [
    0x56, 0x0a, 0x5e, 0x68, 0x78, 0x2a, 0x7c, 0x64, 0x9c, 0x58, 0x94, 0x60, 0x5a, 0x6a, 0x6e, 0x22,
    0x0c, 0x18, 0x30, 0x32, 0x34, 0x36, 0x38, 0x3a, 0x3c, 0x3e, 0x40, 0x42, 0x76, 0xa0,
];

/// Reachable nodes of a lifted [`BhavChunk`], matching [`runnable_nodes`].
fn runnable_chunk_nodes(bhav: &BhavChunk) -> Vec<bool> {
    const LAST_NODE: usize = 250;
    let n = bhav.instructions.len();
    let runnable = n.min(LAST_NODE + 1);
    let mut runs = vec![false; n];
    let mut stack: Vec<usize> = if bhav.kind == 4 {
        (0..runnable).collect()
    } else if runnable > 0 {
        vec![0]
    } else {
        Vec::new()
    };
    while let Some(node) = stack.pop() {
        if node >= runnable || runs[node] {
            continue;
        }
        runs[node] = true;
        let ins = &bhav.instructions[node];
        stack.push(usize::from(ins.on_true));
        let always_true = ins.opcode == 8 || is_always_true_instruction(ins);
        if !always_true {
            stack.push(usize::from(ins.on_false));
        }
    }
    runs
}

/// Conservatively computes `(may_read_temps, may_write_temps)` bitmasks over
/// `me.temps[0..8]` for every non-indexed private tree (`4096..=8191`, `kind != 4`),
/// using `known_effects` for trusted global/semi-global library callees.
/// Used in behavioral mode so direct calls to private/library helpers only observe and
/// havoc temp registers that the callee may read or modify.
pub(crate) fn compute_callee_temp_effects(
    trees: &BTreeMap<u16, BhavChunk>,
    arities: &BTreeMap<u16, usize>,
    known_effects: &BTreeMap<u16, (u8, u8)>,
) -> BTreeMap<u16, (u8, u8)> {
    compute_temp_effects_in_range(trees, arities, known_effects, runs_from_own_file)
}

/// Conservatively computes `(may_read_temps, may_write_temps)` bitmasks for every
/// non-indexed BHAV in a trusted global (`is_global == true`: `256..=4095`) or semi-global
/// (`is_global == false`: `8192..=65535`) library IFF, using `known_effects` for already-
/// analyzed libraries (e.g., globals when analyzing a semi-global file).
///
/// Uses the exact same chunk-selection order as `sims-vm`'s library loader ([`vm_kept_bhavs`]);
/// any tree that fails to lift or has `kind == 4` is omitted (so callers conservatively treat
/// it as `(0xFF, 0xFF)`).
pub fn library_temp_effects_from_iff(
    iff_bytes: &[u8],
    arities: &BTreeMap<u16, usize>,
    known_effects: &BTreeMap<u16, (u8, u8)>,
    is_global: bool,
) -> Result<BTreeMap<u16, (u8, u8)>> {
    let iff = Iff::parse(iff_bytes.to_vec())?;
    let in_range = |id: u16| {
        if is_global {
            (256..=4095).contains(&id)
        } else {
            id >= 8192
        }
    };
    let kept = vm_kept_bhavs(&iff);
    let mut trees = BTreeMap::new();
    for c in kept.chunks {
        if in_range(c.id)
            && (c.flags & DELETED) == 0
            && !kept.duplicates.contains_key(&c.id)
            && let Ok(bhav) = lift(&iff, c)
            && (0x8000..=0x8002).contains(&bhav.format)
            && !bhav.instructions.is_empty()
        {
            trees.insert(c.id, bhav);
        }
    }
    Ok(compute_temp_effects_in_range(
        &trees,
        arities,
        known_effects,
        in_range,
    ))
}

/// Audits a trusted global (`is_global == true`: `256..=4095`) or semi-global
/// (`is_global == false`: `8192..=65535`) library IFF for any direct calls back into an
/// object's private trees (`4096..=8191`, `sims-vm/src/interpreter.rs:781`) and, for
/// `Global.iff`, for all tree names in `STR# 303`.
///
/// Scans every BHAV chunk in range — including chunks with the `DELETED` flag, kind-4
/// trees, and duplicate IDs — because `sims-vm`'s library loader loads every `BHAV` chunk
/// regardless of `DELETED` (`sims-vm/src/program.rs:661-664`). Likewise parses every
/// global `STR# 303` chunk regardless of `DELETED`, ignoring parse failure only on a
/// `DELETED` `STR#` (`program.rs:666-672`). If any BHAV in range fails to lift, or any
/// non-deleted global `STR# 303` fails to parse, sets `incomplete = true` so callers
/// conservatively pin all private trees to `0xFF`.
pub fn library_private_callers_from_iff(
    iff_bytes: &[u8],
    is_global: bool,
) -> Result<LibraryPrivateCallers> {
    let iff = Iff::parse(iff_bytes.to_vec())?;
    let in_range = |id: u16| {
        if is_global {
            (256..=4095).contains(&id)
        } else {
            id >= 8192
        }
    };
    let mut out = LibraryPrivateCallers {
        globals_audited: is_global,
        semiglobal_audited: !is_global,
        ..LibraryPrivateCallers::default()
    };
    for c in &iff.chunks {
        if &c.tag != b"BHAV" || !in_range(c.id) {
            continue;
        }
        let Ok(bhav) = lift(&iff, c) else {
            out.incomplete = true;
            continue;
        };
        for ins in &bhav.instructions {
            if runs_from_own_file(ins.opcode) {
                out.called_private_ids.insert(ins.opcode);
            } else if !is_global
                && ((256..=4095).contains(&ins.opcode)
                    || (ins.opcode == 28 && (ins.operands[2] & 1 != 0)))
            {
                out.calls_globals = true;
            }
        }
    }
    if is_global {
        for c in &iff.chunks {
            if &c.tag != b"STR#" || c.id != 303 {
                continue;
            }
            let Ok(table) = StringTable::parse_chunk(iff.data(c), c.flags) else {
                if (c.flags & DELETED) == 0 {
                    out.incomplete = true;
                }
                continue;
            };
            for entry in &table.entries {
                if !entry.text.is_empty() {
                    out.global_named_trees
                        .insert(entry.text.to_ascii_lowercase());
                }
            }
        }
    }
    Ok(out)
}

/// Frame local count as `sims-vm` allocates it (`sims-formats/src/behavior.rs:157`,
/// [`super::live::frame_dims`]).
fn bhav_local_count(bhav: &BhavChunk) -> usize {
    frame_dims(bhav).1
}

/// Frame parameter count as `sims-vm` allocates it (`sims-formats/src/behavior.rs:157`,
/// [`super::live::frame_dims`]).
fn bhav_arg_count(bhav: &BhavChunk) -> usize {
    frame_dims(bhav).0
}

/// Forward must-analysis: for each node `pc` in `bhav`, returns the bitmask of local
/// slots `0..min(locals, 32)` that are definitely written on every path reaching `pc`
/// before `pc` executes. Reading a local in this bitmask cannot fault in `check_local`
/// (`sims-vm/src/memory.rs:774`).
fn compute_def_locals(bhav: &BhavChunk, runs: &[bool]) -> Vec<u32> {
    let n = bhav.instructions.len();
    let locals = bhav_local_count(bhav).min(32);
    if n == 0 || locals == 0 {
        return vec![0u32; n];
    }
    let mut in_mask: Vec<Option<u32>> = vec![None; n];
    in_mask[0] = Some(0);
    loop {
        let mut changed = false;
        for pc in 0..n {
            if !runs[pc] {
                continue;
            }
            let Some(cur) = in_mask[pc] else {
                continue;
            };
            let ins = &bhav.instructions[pc];
            let ops = &ins.operands;
            let written_bit = match ins.opcode {
                2 if matches!(ops[5], 5 | 20) && ops[6] == 25 => {
                    let idx = word_i16(ops, 0);
                    if idx >= 0 && (idx as usize) < locals {
                        1u32 << (idx as u32)
                    } else {
                        0
                    }
                }
                8 => {
                    let dst_idx = word_i16(ops, 0);
                    let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                    if dst_scope == 25 && dst_idx >= 0 && (dst_idx as usize) < locals {
                        1u32 << (dst_idx as u32)
                    } else {
                        0
                    }
                }
                _ => 0,
            };
            let always_true = ins.opcode == 8 || is_always_true_instruction(ins);
            let mut prop = |target: u8, out: u32| {
                let t = usize::from(target);
                if t < n && runs[t] {
                    let next = match in_mask[t] {
                        None => out,
                        Some(prev) => prev & out,
                    };
                    if in_mask[t] != Some(next) {
                        in_mask[t] = Some(next);
                        changed = true;
                    }
                }
            };
            prop(ins.on_true, cur | written_bit);
            if !always_true {
                prop(ins.on_false, cur);
            }
        }
        if !changed {
            break;
        }
    }
    in_mask.into_iter().map(|m| m.unwrap_or(0)).collect()
}

/// Whether reading `(scope, idx)` inside `bhav` is guaranteed never to fault or trigger
/// a callback (`sims-vm/src/memory.rs`) under behavioral mode, assuming `me` has at least
/// `my_attribute_count` attributes and locals in `def_locals` have definitely been written.
fn safe_read_operand(
    bhav: &BhavChunk,
    scope: u8,
    idx: i16,
    my_attribute_count: usize,
    def_locals: u32,
) -> bool {
    let args = bhav_arg_count(bhav);
    let locals = bhav_local_count(bhav);
    match scope {
        0 => idx >= 0 && (idx as usize) < my_attribute_count,
        3 => (0..MY_DATA_WORDS).contains(&idx) && idx != MY_DATA_LOCKOUT,
        7 => true,
        8 => (0..8).contains(&idx),
        9 => idx >= 0 && (idx as usize) < args,
        10 => idx == 0,
        25 => {
            idx >= 0
                && (idx as usize) < locals
                && (idx as u32) < 32
                && (def_locals & (1u32 << (idx as u32))) != 0
        }
        _ => false,
    }
}

/// Whether writing `(scope, idx)` inside `bhav` is guaranteed never to fault or trigger
/// a callback (`sims-vm/src/memory.rs`), assuming `me` has at least `my_attribute_count`
/// attributes.
fn safe_write_operand(bhav: &BhavChunk, scope: u8, idx: i16, my_attribute_count: usize) -> bool {
    let args = bhav_arg_count(bhav);
    let locals = bhav_local_count(bhav);
    match scope {
        0 => idx >= 0 && (idx as usize) < my_attribute_count,
        8 => (0..8).contains(&idx),
        9 => idx >= 0 && (idx as usize) < args,
        25 => idx >= 0 && (idx as usize) < locals,
        _ => false,
    }
}

/// Whether an `Expression` (opcode 2) instruction is guaranteed never to fault
/// (`sims-vm/src/primitives/expression.rs:64-255`) assuming `my_attribute_count` and
/// definitely-written local mask `def_locals`.
fn expr_cannot_fault(
    bhav: &BhavChunk,
    ops: &[u8; 8],
    my_attribute_count: usize,
    def_locals: u32,
) -> bool {
    let (lhs_idx, rhs_idx) = (word_i16(ops, 0), word_i16(ops, 2));
    let (op, lhs_scope, rhs_scope) = (ops[5], ops[6], ops[7]);
    if !safe_read_operand(bhav, rhs_scope, rhs_idx, my_attribute_count, def_locals) {
        return false;
    }
    match op {
        0 | 1 | 2 | 14 | 15 | 16 => {
            safe_read_operand(bhav, lhs_scope, lhs_idx, my_attribute_count, def_locals)
        }
        8 => {
            rhs_scope == 7
                && (0..=16).contains(&rhs_idx)
                && safe_read_operand(bhav, lhs_scope, lhs_idx, my_attribute_count, def_locals)
        }
        // Pure assignment (`:=`, op 5) and sqrt (`:= sqrt(rhs)`, op 20) call `wrote_local`
        // before `value(destination)` (`expression.rs:69-76`), so `lhs` need not be in `def_locals`.
        5 => safe_write_operand(bhav, lhs_scope, lhs_idx, my_attribute_count),
        20 => {
            rhs_scope == 7
                && rhs_idx >= 0
                && safe_write_operand(bhav, lhs_scope, lhs_idx, my_attribute_count)
        }
        // All read-modify-write ops read `lhs` via `value(destination)` (`expression.rs:120`),
        // which calls `check_local` when `lhs` is an unwritten local.
        3 | 4 | 6 | 11 | 13 | 17 | 18 | 19 => {
            safe_write_operand(bhav, lhs_scope, lhs_idx, my_attribute_count)
                && safe_read_operand(bhav, lhs_scope, lhs_idx, my_attribute_count, def_locals)
        }
        7 | 12 => {
            rhs_scope == 7
                && rhs_idx != 0
                && safe_write_operand(bhav, lhs_scope, lhs_idx, my_attribute_count)
                && safe_read_operand(bhav, lhs_scope, lhs_idx, my_attribute_count, def_locals)
        }
        9 | 10 => {
            rhs_scope == 7
                && (0..=16).contains(&rhs_idx)
                && safe_write_operand(bhav, lhs_scope, lhs_idx, my_attribute_count)
                && safe_read_operand(bhav, lhs_scope, lhs_idx, my_attribute_count, def_locals)
        }
        _ => false,
    }
}

/// Whether a `RandomNumber` (opcode 8) instruction is guaranteed never to fault
/// (`sims-vm/src/primitives/random.rs:19-40`): safe writable destination and nonzero literal range.
fn random_cannot_fault(bhav: &BhavChunk, ops: &[u8; 8], my_attribute_count: usize) -> bool {
    let dst_idx = word_i16(ops, 0);
    let Ok(dst_scope) = u8::try_from(u16::from_le_bytes([ops[2], ops[3]])) else {
        return false;
    };
    let rng_idx = word_i16(ops, 4);
    let rng_scope = u16::from_le_bytes([ops[6], ops[7]]);
    rng_scope == 7
        && rng_idx != 0
        && safe_write_operand(bhav, dst_scope, dst_idx, my_attribute_count)
}

/// Whether entering `callee` from a call node with operands `ops` cannot fault at frame entry
/// (`sims-vm/src/interpreter.rs:1768-1786`, `factory.rs:494`).
fn callee_entry_safe(callee: &BhavChunk, ops: &[u8; 8]) -> bool {
    let args = bhav_arg_count(callee);
    (0x8000..=0x8002).contains(&callee.format)
        && !callee.instructions.is_empty()
        && callee.kind != 4
        && (args <= 4 || (*ops == [0xFF; 8] && args <= 8))
}

fn compute_temp_effects_in_range(
    trees: &BTreeMap<u16, BhavChunk>,
    arities: &BTreeMap<u16, usize>,
    known_effects: &BTreeMap<u16, (u8, u8)>,
    in_range: impl Fn(u16) -> bool,
) -> BTreeMap<u16, (u8, u8)> {
    let mut effects: BTreeMap<u16, (u8, u8)> = trees
        .iter()
        .filter(|&(&id, b)| in_range(id) && b.kind != 4)
        .map(|(&id, _)| (id, (0u8, 0u8)))
        .collect();
    let temp_bit_or_all = |idx: i16| -> u8 {
        if (0..8).contains(&idx) {
            1u8 << (idx as u8)
        } else {
            0xFF
        }
    };
    let runnable: BTreeMap<u16, Vec<bool>> = trees
        .iter()
        .filter(|&(&id, b)| in_range(id) && b.kind != 4)
        .map(|(&id, b)| (id, runnable_chunk_nodes(b)))
        .collect();
    let def_locals_map: BTreeMap<u16, Vec<u32>> = trees
        .iter()
        .filter(|&(&id, b)| in_range(id) && b.kind != 4)
        .map(|(&id, b)| (id, compute_def_locals(b, &runnable[&id])))
        .collect();
    loop {
        let mut changed = false;
        for (&id, bhav) in trees {
            if !in_range(id) || bhav.kind == 4 {
                continue;
            }
            let runs = &runnable[&id];
            let def_locals = &def_locals_map[&id];
            let n = bhav.instructions.len();
            if n == 0 || !(0x8000..=0x8002).contains(&bhav.format) {
                if effects[&id] != (0xFF, 0xFF) {
                    effects.insert(id, (0xFF, 0xFF));
                    changed = true;
                }
                continue;
            }
            // 1. Flow-insensitive `may_write` over all reachable nodes.
            let mut w = effects[&id].1;
            for (pc, ins) in bhav.instructions.iter().enumerate() {
                if !runs[pc] {
                    continue;
                }
                let ops = &ins.operands;
                match ins.opcode {
                    2 => {
                        let (lhs_idx, op, lhs_scope) = (word_i16(ops, 0), ops[5], ops[6]);
                        if !matches!(op, 0 | 1 | 2 | 8 | 14 | 15 | 16) {
                            match lhs_scope {
                                8 | 13 => w |= temp_bit_or_all(lhs_idx),
                                11 | 6 => w |= 0xFF,
                                _ => {}
                            }
                        }
                    }
                    8 => {
                        let dst_idx = word_i16(ops, 0);
                        let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                        let rng_idx = word_i16(ops, 4);
                        let rng_scope = u16::from_le_bytes([ops[6], ops[7]]);
                        if (rng_scope == 6 && rng_idx == 34) || dst_scope == 22 {
                            w |= 0xFF;
                        } else {
                            match dst_scope {
                                8 => w |= temp_bit_or_all(dst_idx),
                                0 | 9 | 25 => {}
                                _ => w |= 0xFF,
                            }
                        }
                    }
                    11 => w |= temp_bit_or_all(word_i16(ops, 0)),
                    26 => {
                        let writing = (ops[2] & 4) != 0;
                        if !writing {
                            match ops[4] {
                                8 => w |= temp_bit_or_all(word_i16(ops, 6)),
                                0 | 9 | 25 => {}
                                _ => w |= 0xFF,
                            }
                        }
                    }
                    op if op < 256 => {
                        if builtin_temp_reads_no_write(op, ops).is_none() {
                            w |= 0xFF;
                        }
                    }
                    callee => {
                        let found = if in_range(callee) {
                            effects.get(&callee).copied()
                        } else if !runs_from_own_file(callee) {
                            known_effects.get(&callee).copied()
                        } else {
                            None
                        };
                        if let Some((_, cw)) = found {
                            w |= cw;
                        } else {
                            w |= 0xFF;
                        }
                    }
                }
            }

            // 2. Flow-sensitive, fault-safe `may_read` (entry `live_in` with normal exit = 0
            //    and any potentially-faulting instruction forcing `0xFF`, because faults
            //    observe all 8 temps). Uses `my_attribute_count = 0` so library summaries hold
            //    for any caller's `my_attribute_count`.
            let mut node_in = vec![0u8; n];
            let target_live = |t: u8, node_in: &[u8]| -> u8 {
                match t {
                    TARGET_TRUE | TARGET_FALSE => 0u8,
                    TARGET_ERROR | 251..=252 => 0xFF,
                    idx => {
                        let i = usize::from(idx);
                        if i < node_in.len() { node_in[i] } else { 0xFF }
                    }
                }
            };
            loop {
                let mut inner_changed = false;
                for pc in (0..n).rev() {
                    if !runs[pc] {
                        continue;
                    }
                    let ins = &bhav.instructions[pc];
                    let ops = &ins.operands;
                    let out_true = target_live(ins.on_true, &node_in);
                    let always_true = ins.opcode == 8 || is_always_true_instruction(ins);
                    let out_false = if always_true {
                        0u8
                    } else {
                        target_live(ins.on_false, &node_in)
                    };
                    let out_all = out_true | out_false;

                    let new_in = match ins.opcode {
                        2 => {
                            if !expr_cannot_fault(bhav, ops, 0, def_locals[pc]) {
                                0xFF
                            } else {
                                let (lhs_idx, rhs_idx) = (word_i16(ops, 0), word_i16(ops, 2));
                                let (op, lhs_scope, rhs_scope) = (ops[5], ops[6], ops[7]);
                                let rhs_read = scope_reads_temps(rhs_scope, rhs_idx);
                                if matches!(op, 0 | 1 | 2 | 8 | 14 | 15 | 16) {
                                    out_all | rhs_read | scope_reads_temps(lhs_scope, lhs_idx)
                                } else if matches!(op, 5 | 20)
                                    && lhs_scope == 8
                                    && (0..8).contains(&lhs_idx)
                                {
                                    (out_true & !(1u8 << (lhs_idx as u8))) | rhs_read
                                } else {
                                    let lhs_read = match lhs_scope {
                                        8 => temp_bit_or_all(lhs_idx),
                                        _ => scope_reads_temps(lhs_scope, lhs_idx),
                                    };
                                    out_all | rhs_read | lhs_read
                                }
                            }
                        }
                        8 => {
                            if !random_cannot_fault(bhav, ops, 0) {
                                0xFF
                            } else {
                                let dst_idx = word_i16(ops, 0);
                                let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                                if dst_scope == 8 && (0..8).contains(&dst_idx) {
                                    out_true & !(1u8 << (dst_idx as u8))
                                } else {
                                    out_true
                                }
                            }
                        }
                        // All other primitives (11, 26, etc.) may fault on invalid target/state,
                        // observing all 8 temps at the fault exit.
                        op if op < 256 => 0xFF,
                        callee => {
                            let found = if in_range(callee) {
                                trees
                                    .get(&callee)
                                    .filter(|c| callee_entry_safe(c, ops))
                                    .and_then(|_| effects.get(&callee).copied())
                            } else if !runs_from_own_file(callee)
                                && arities
                                    .get(&callee)
                                    .is_some_and(|&a| a <= 4 || (*ops == [0xFF; 8] && a <= 8))
                            {
                                known_effects.get(&callee).copied()
                            } else {
                                None
                            };
                            if let Some((cr, _)) = found {
                                let arg_temps = if *ops == [0xFF; 8] {
                                    arity_temp_mask(arities.get(&callee).copied())
                                } else {
                                    0
                                };
                                out_all | cr | arg_temps
                            } else {
                                0xFF
                            }
                        }
                    };
                    if new_in != node_in[pc] {
                        node_in[pc] = new_in;
                        inner_changed = true;
                    }
                }
                if !inner_changed {
                    break;
                }
            }

            let r = effects[&id].0 | node_in[0];
            if (r, w) != effects[&id] {
                effects.insert(id, (r, w));
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    effects
}

/// Conservative union of both sides' [`compute_callee_temp_effects`] so both sides agree on
/// which temp registers each private callee may touch.
pub(crate) fn common_callee_temp_effects(
    a: &BTreeMap<u16, (u8, u8)>,
    b: &BTreeMap<u16, (u8, u8)>,
) -> BTreeMap<u16, (u8, u8)> {
    let mut out = BTreeMap::new();
    for (&id, &(ra, wa)) in a {
        if let Some(&(rb, wb)) = b.get(&id) {
            out.insert(id, (ra | rb, wa | wb));
        }
    }
    out
}

/// Returns the set of private BHAV IDs (`4096..=8191`) registered as `Callback::Main`
/// (slot 1) in any `OBJD` or `OBJf` chunk of `iff`. Returns `None` if any `OBJf` chunk
/// fails to parse (callers must then conservatively assume any tree could be `Main`).
pub(crate) fn main_callback_trees(iff: &Iff) -> Option<BTreeSet<u16>> {
    let mut mains = BTreeSet::new();
    for objd in iff.chunks.iter().filter(|c| &c.tag == b"OBJD") {
        if let Some(objf_chunk) = iff.get(b"OBJf", objd.id) {
            let objf = ObjectFunctions::parse(iff.data(objf_chunk)).ok()?;
            if let Some(entry) = objf.entries.get(1)
                && runs_from_own_file(entry.action)
            {
                mains.insert(entry.action);
            }
        } else if let Some(bytes) = iff
            .data(objd)
            .get(DEFINITION_CALLBACKS[1]..DEFINITION_CALLBACKS[1] + 2)
        {
            let tid = u16::from_le_bytes([bytes[0], bytes[1]]);
            if runs_from_own_file(tid) {
                mains.insert(tid);
            }
        }
    }
    for objf_chunk in iff.chunks.iter().filter(|c| &c.tag == b"OBJf") {
        let objf = ObjectFunctions::parse(iff.data(objf_chunk)).ok()?;
        if let Some(entry) = objf.entries.get(1)
            && runs_from_own_file(entry.action)
        {
            mains.insert(entry.action);
        }
    }
    Some(mains)
}

/// Hard-coded engine tree names that `sims-vm` looks up via `Program::named_tree`
/// (`create.rs:125`, `lifecycle.rs:888`, `:4210`, `go_to_slot.rs:220-224`, `reach.rs:76-77`).
/// Any private tree whose lowercased (untrimmed) label matches one of these is pinned to `0xFF`.
const ENGINE_NAMED_TREES: &[&str] = &[
    "init visitor",
    "reset lot",
    "evict lot",
    "route failure feedback",
    "route ask to move animation",
    "route waiting animation",
    "ct - grab",
    "ct - put",
];

/// Computes conservative per-tree `live_out_temps` bitmasks (`0..8`, bit `k` = `temp[k]`)
/// for private BHAVs (`4096..=8191`) of `iff` via inter-procedural backward liveness over
/// the object's call graph and VM-verified entry points:
///
/// - Kind-4 indexed trees (and every private callee referenced by any instruction of a
///   kind-4 tree), `OBJD`/`OBJf` callbacks (other than slot 1 `Main`), `TTAB` action trees,
///   trees whose label matches `STR# 303`, `Global.iff`'s `STR# 303`, `ENGINE_NAMED_TREES`,
///   or `CT*` cross-tree conventions, private IDs called directly by audited libraries, and
///   private trees with no non-kind-4 local callers (other than `Main` and `TTAB` guards)
///   stay pinned to `0xFF`.
/// - If the object references globals (`256..=4095`) or semi-globals (`8192..` / `GLOB`)
///   whose library scope was not audited in `library_callers` (or if `library_callers.incomplete`),
///   conservatively returns `0xFF` for all private trees.
/// - `Main` (slot 1 when not also pinned) seeds `live_out[Main] |= live_in[Main]`.
/// - `TTAB` guards (`record.test`, when not also pinned) seed `live_out` with both the
///   union of `live_in` across all `TTAB` guards in the file (because `sims-vm` saves/restores
///   `me.temps` around guard scans in `autonomy.rs:566`, `:1381` and `idle.rs:161`) and the
///   `live_in` of each paired `TTAB` action (because `in_way.rs:697-715` runs the guard and
///   run-at-once action before restoring `me.temps`).
/// - Internal private helpers accumulate `live_after_call` from every reachable intra-IFF
///   call site (across branches, loops, and recursive cycles) until fixed point.
/// - Any `RunTreeByName` using the global string table (`ops[2] & 1 != 0`) or a non-303
///   table propagates its post-call `live_after` into every non-empty-label private tree.
pub(crate) fn compute_live_out_temps(
    iff: &Iff,
    trees: &BTreeMap<u16, BhavChunk>,
    arities: &BTreeMap<u16, usize>,
    known_effects: &BTreeMap<u16, (u8, u8)>,
    library_callers: &LibraryPrivateCallers,
    my_attribute_count: usize,
) -> BTreeMap<u16, u8> {
    let all_ff = || -> BTreeMap<u16, u8> {
        trees
            .keys()
            .filter(|&&id| runs_from_own_file(id))
            .map(|&id| (id, 0xFFu8))
            .collect()
    };
    if library_callers.incomplete {
        return all_ff();
    }
    // If any private BHAV chunk in the file failed to lift, fall back to 0xFF everywhere.
    for c in vm_kept_bhavs(iff).chunks {
        if runs_from_own_file(c.id) && !trees.contains_key(&c.id) {
            return all_ff();
        }
    }

    let mut pinned_ff: BTreeSet<u16> = library_callers.called_private_ids.clone();
    let mut main_trees: BTreeSet<u16> = BTreeSet::new();
    let mut guard_trees: BTreeSet<u16> = BTreeSet::new();
    let mut guard_actions: BTreeMap<u16, BTreeSet<u16>> = BTreeMap::new();
    let mut foreign_guard = false;
    let mut uses_globals = false;
    let mut uses_semiglobal = iff.chunks.iter().any(|c| &c.tag == b"GLOB");
    let mut note_ref = |tid: u16| {
        if (256..=4095).contains(&tid) {
            uses_globals = true;
        } else if tid >= 8192 {
            uses_semiglobal = true;
        }
    };

    // 1. OBJD + OBJf callbacks: slot 1 (Main) goes to `main_trees`; every other slot pins 0xFF.
    for objd in iff.chunks.iter().filter(|c| &c.tag == b"OBJD") {
        if let Some(objf_chunk) = iff.get(b"OBJf", objd.id) {
            let Ok(objf) = ObjectFunctions::parse(iff.data(objf_chunk)) else {
                return all_ff();
            };
            for (slot, entry) in objf.entries.iter().enumerate() {
                note_ref(entry.action);
                note_ref(entry.condition);
                if slot == 1 {
                    if runs_from_own_file(entry.action) {
                        main_trees.insert(entry.action);
                    }
                    if runs_from_own_file(entry.condition) {
                        pinned_ff.insert(entry.condition);
                    }
                } else {
                    if runs_from_own_file(entry.action) {
                        pinned_ff.insert(entry.action);
                    }
                    if runs_from_own_file(entry.condition) {
                        pinned_ff.insert(entry.condition);
                    }
                }
            }
        } else {
            let data = iff.data(objd);
            for (slot, &off) in DEFINITION_CALLBACKS.iter().enumerate() {
                let Some(bytes) = data.get(off..off + 2) else {
                    continue;
                };
                let tid = u16::from_le_bytes([bytes[0], bytes[1]]);
                note_ref(tid);
                if !runs_from_own_file(tid) {
                    continue;
                }
                if slot == 1 {
                    main_trees.insert(tid);
                } else {
                    pinned_ff.insert(tid);
                }
            }
        }
    }
    // Also inspect any standalone OBJf chunk whose ID didn't match an OBJD.
    for objf_chunk in iff.chunks.iter().filter(|c| &c.tag == b"OBJf") {
        let Ok(objf) = ObjectFunctions::parse(iff.data(objf_chunk)) else {
            return all_ff();
        };
        for (slot, entry) in objf.entries.iter().enumerate() {
            note_ref(entry.action);
            note_ref(entry.condition);
            if slot == 1 {
                if runs_from_own_file(entry.action) {
                    main_trees.insert(entry.action);
                }
                if runs_from_own_file(entry.condition) {
                    pinned_ff.insert(entry.condition);
                }
            } else {
                if runs_from_own_file(entry.action) {
                    pinned_ff.insert(entry.action);
                }
                if runs_from_own_file(entry.condition) {
                    pinned_ff.insert(entry.condition);
                }
            }
        }
    }

    // 2. TTAB interactions: actions pin 0xFF; guards go to `guard_trees` and track their
    //    paired actions (run-at-once runs the action before restoring temps, `in_way.rs:697`).
    for ttab_chunk in iff.chunks.iter().filter(|c| &c.tag == b"TTAB") {
        let Ok(table) = InteractionTable::parse(iff.data(ttab_chunk)) else {
            return all_ff();
        };
        for entry in &table.interactions {
            note_ref(entry.action);
            note_ref(entry.test);
            if runs_from_own_file(entry.action) {
                pinned_ff.insert(entry.action);
            }
            if entry.test != 0 {
                if runs_from_own_file(entry.test) && trees.contains_key(&entry.test) {
                    guard_trees.insert(entry.test);
                    if entry.action != 0 {
                        guard_actions
                            .entry(entry.test)
                            .or_default()
                            .insert(entry.action);
                    }
                } else {
                    foreign_guard = true;
                }
            }
        }
    }

    // 3. STR# 303 tree names (exact untrimmed case-insensitive match per `program.rs:1279`),
    //    global STR# 303 names, hard-coded engine names, CT* labels, and kind-4 trees.
    let mut str303_names: BTreeSet<String> = BTreeSet::new();
    for str_chunk in iff
        .chunks
        .iter()
        .filter(|c| &c.tag == b"STR#" && c.id == 303)
    {
        let Ok(table) = StringTable::parse_chunk(iff.data(str_chunk), str_chunk.flags) else {
            return all_ff();
        };
        for entry in &table.entries {
            if !entry.text.is_empty() {
                str303_names.insert(entry.text.to_ascii_lowercase());
            }
        }
    }

    let mut non_empty_label_trees: Vec<u16> = Vec::new();
    let mut has_local_caller: BTreeSet<u16> = BTreeSet::new();
    let mut runnable: BTreeMap<u16, Vec<bool>> = BTreeMap::new();
    for (&id, bhav) in trees {
        if !runs_from_own_file(id) {
            continue;
        }
        for ins in &bhav.instructions {
            note_ref(ins.opcode);
            if ins.opcode == 28 && (ins.operands[2] & 1 != 0) {
                note_ref(256);
            }
        }
        let runs = runnable_chunk_nodes(bhav);
        if bhav.kind == 4 {
            // Kind-4 trees can enter at any node and are skipped by the fixed-point loop;
            // pin both the kind-4 tree and every private callee referenced anywhere inside it.
            pinned_ff.insert(id);
            for ins in &bhav.instructions {
                if runs_from_own_file(ins.opcode) {
                    pinned_ff.insert(ins.opcode);
                }
            }
        } else {
            if bhav.instructions.is_empty() || !(0x8000..=0x8002).contains(&bhav.format) {
                pinned_ff.insert(id);
            }
            for (pc, ins) in bhav.instructions.iter().enumerate() {
                if runs[pc] && runs_from_own_file(ins.opcode) {
                    has_local_caller.insert(ins.opcode);
                }
            }
        }
        runnable.insert(id, runs);
        if !bhav.label.is_empty() {
            non_empty_label_trees.push(id);
            let lbl = bhav.label.to_ascii_lowercase();
            let trimmed = lbl.trim_start();
            let is_ct = |s: &str| {
                s == "ct" || s.starts_with("ct ") || s.starts_with("ct-") || s.starts_with("ct_")
            };
            if str303_names.contains(&lbl)
                || library_callers.global_named_trees.contains(&lbl)
                || ENGINE_NAMED_TREES.contains(&lbl.as_str())
                || is_ct(&lbl)
                || is_ct(trimmed)
            {
                pinned_ff.insert(id);
            }
        }
    }

    // If this object can execute global or semi-global trees whose library scope was not
    // audited for calls back into private trees (`interpreter.rs:781`), stay conservative.
    if uses_semiglobal && !library_callers.semiglobal_audited {
        return all_ff();
    }
    if (uses_globals || (uses_semiglobal && library_callers.calls_globals))
        && !library_callers.globals_audited
    {
        return all_ff();
    }

    for &id in trees.keys() {
        if runs_from_own_file(id)
            && !has_local_caller.contains(&id)
            && !main_trees.contains(&id)
            && !guard_trees.contains(&id)
        {
            pinned_ff.insert(id);
        }
    }

    // 4. Inter-procedural backward liveness fixed point.
    let mut live_out: BTreeMap<u16, u8> = BTreeMap::new();
    let mut live_in: BTreeMap<u16, u8> = BTreeMap::new();
    for (&id, bhav) in trees {
        if !runs_from_own_file(id) {
            continue;
        }
        live_out.insert(id, if pinned_ff.contains(&id) { 0xFF } else { 0x00 });
        let init_in = if bhav.kind == 4
            || bhav.instructions.is_empty()
            || !(0x8000..=0x8002).contains(&bhav.format)
        {
            0xFF
        } else {
            0x00
        };
        live_in.insert(id, init_in);
    }

    let temp_bit_or_all = |idx: i16| -> u8 {
        if (0..8).contains(&idx) {
            1u8 << (idx as u8)
        } else {
            0xFF
        }
    };

    let def_locals_map: BTreeMap<u16, Vec<u32>> = trees
        .iter()
        .filter(|&(&id, b)| runs_from_own_file(id) && b.kind != 4)
        .map(|(&id, b)| (id, compute_def_locals(b, &runnable[&id])))
        .collect();

    loop {
        let mut changed = false;
        let mut callee_out_updates: BTreeMap<u16, u8> = BTreeMap::new();
        let mut global_named_tree_out: u8 = 0;

        for (&id, bhav) in trees {
            if !runs_from_own_file(id) || bhav.kind == 4 {
                continue;
            }
            let n = bhav.instructions.len();
            if n == 0 {
                continue;
            }
            let runs = &runnable[&id];
            let def_locals = &def_locals_map[&id];
            let tree_exit = live_out[&id];
            let mut node_in = vec![0u8; n];
            let target_live = |t: u8, node_in: &[u8]| -> u8 {
                match t {
                    TARGET_TRUE | TARGET_FALSE => tree_exit,
                    TARGET_ERROR => 0xFF,
                    251..=252 => 0xFF,
                    idx => {
                        let i = usize::from(idx);
                        if i < node_in.len() { node_in[i] } else { 0xFF }
                    }
                }
            };

            // Intra-tree backward liveness to local fixed point.
            loop {
                let mut inner_changed = false;
                for pc in (0..n).rev() {
                    if !runs[pc] {
                        continue;
                    }
                    let ins = &bhav.instructions[pc];
                    let ops = &ins.operands;
                    let out_true = target_live(ins.on_true, &node_in);
                    let always_true = ins.opcode == 8 || is_always_true_instruction(ins);
                    let out_false = if always_true {
                        0u8
                    } else {
                        target_live(ins.on_false, &node_in)
                    };
                    let out_all = out_true | out_false;

                    let new_in = match ins.opcode {
                        2 => {
                            if !expr_cannot_fault(bhav, ops, my_attribute_count, def_locals[pc]) {
                                // Any Expression that may fault observes all 8 temps (`0xFF`)
                                // at the fault exit before its write occurs.
                                0xFF
                            } else {
                                let (lhs_idx, rhs_idx) = (word_i16(ops, 0), word_i16(ops, 2));
                                let (op, lhs_scope, rhs_scope) = (ops[5], ops[6], ops[7]);
                                let rhs_read = scope_reads_temps(rhs_scope, rhs_idx);
                                if matches!(op, 0 | 1 | 2 | 8 | 14 | 15 | 16) {
                                    out_all | rhs_read | scope_reads_temps(lhs_scope, lhs_idx)
                                } else if matches!(op, 5 | 20)
                                    && lhs_scope == 8
                                    && (0..8).contains(&lhs_idx)
                                {
                                    (out_true & !(1u8 << (lhs_idx as u8))) | rhs_read
                                } else {
                                    let lhs_read = match lhs_scope {
                                        8 => temp_bit_or_all(lhs_idx),
                                        _ => scope_reads_temps(lhs_scope, lhs_idx),
                                    };
                                    out_all | rhs_read | lhs_read
                                }
                            }
                        }
                        8 => {
                            if !random_cannot_fault(bhav, ops, my_attribute_count) {
                                0xFF
                            } else {
                                let dst_idx = word_i16(ops, 0);
                                let dst_scope = u16::from_le_bytes([ops[2], ops[3]]);
                                if dst_scope == 8 && (0..8).contains(&dst_idx) {
                                    out_true & !(1u8 << (dst_idx as u8))
                                } else {
                                    out_true
                                }
                            }
                        }
                        28 => {
                            // RunTreeByName: if global table or non-303, propagate post-call
                            // liveness into all non-empty-label private trees.
                            let table = u16::from_le_bytes([ops[0], ops[1]]);
                            if (ops[2] & 1 != 0) || table != 303 {
                                global_named_tree_out |= out_all;
                            }
                            0xFF
                        }
                        // All other primitives (11, 26, etc.) may fault on invalid target/state,
                        // observing all 8 temps (`0xFF`) at the fault exit.
                        op if op < 256 => 0xFF,
                        callee if runs_from_own_file(callee) => {
                            if let Some(callee_bhav) = trees.get(&callee)
                                && let Some(&cin) = live_in.get(&callee)
                            {
                                *callee_out_updates.entry(callee).or_insert(0) |= out_all;
                                if callee_entry_safe(callee_bhav, ops) {
                                    let arg_temps = if *ops == [0xFF; 8] {
                                        arity_temp_mask(arities.get(&callee).copied())
                                    } else {
                                        0
                                    };
                                    out_all | cin | arg_temps
                                } else {
                                    0xFF
                                }
                            } else {
                                0xFF
                            }
                        }
                        callee => {
                            if let Some(&(cr, _)) = known_effects.get(&callee)
                                && let Some(&arity) = arities.get(&callee)
                                && (arity <= 4 || (*ops == [0xFF; 8] && arity <= 8))
                            {
                                let arg_temps = if *ops == [0xFF; 8] {
                                    arity_temp_mask(Some(arity))
                                } else {
                                    0
                                };
                                out_all | cr | arg_temps
                            } else {
                                0xFF
                            }
                        }
                    };

                    if new_in != node_in[pc] {
                        node_in[pc] = new_in;
                        inner_changed = true;
                    }
                }
                if !inner_changed {
                    break;
                }
            }

            let entry_in = node_in[0];
            let prev_in = live_in[&id];
            if (prev_in | entry_in) != prev_in {
                live_in.insert(id, prev_in | entry_in);
                changed = true;
            }
        }

        // Propagate caller post-call liveness into callees.
        for (callee, mask) in callee_out_updates {
            if let Some(slot) = live_out.get_mut(&callee) {
                let next = *slot | mask;
                if next != *slot {
                    *slot = next;
                    changed = true;
                }
            }
        }
        // Propagate global RunTreeByName post-call liveness into all non-empty-label trees.
        if global_named_tree_out != 0 {
            for &id in &non_empty_label_trees {
                if let Some(slot) = live_out.get_mut(&id) {
                    let next = *slot | global_named_tree_out;
                    if next != *slot {
                        *slot = next;
                        changed = true;
                    }
                }
            }
        }
        // Seed Main trees with their own `live_in`. In `sims-vm/src/tick.rs:891` an
        // outermost return from `Main` raises fault 0x3e9 and recovery resets the object
        // (clearing temps), so seeding with `live_in` is extra-conservative (covering any
        // caller that loops or re-enters `Main` without resetting temps).
        for &id in &main_trees {
            if !pinned_ff.contains(&id)
                && let (Some(&lin), Some(slot)) = (live_in.get(&id), live_out.get_mut(&id))
            {
                let next = *slot | lin;
                if next != *slot {
                    *slot = next;
                    changed = true;
                }
            }
        }
        // Seed TTAB guards with the union of `live_in` across all TTAB guards (autonomy
        // and pie-menu scans run consecutive guards before restoring `me.temps`) PLUS the
        // `live_in` of each paired TTAB action (`in_way.rs:697-715` runs the guard and then
        // runs a run-at-once action before restoring `me.temps`).
        let all_guard_in: u8 = if foreign_guard {
            0xFF
        } else {
            guard_trees.iter().fold(0u8, |acc, id| {
                acc | live_in.get(id).copied().unwrap_or(0xFF)
            })
        };
        for &id in &guard_trees {
            if !pinned_ff.contains(&id)
                && let Some(slot) = live_out.get_mut(&id)
            {
                let mut need = all_guard_in;
                if let Some(actions) = guard_actions.get(&id) {
                    for &action_id in actions {
                        let action_in = if runs_from_own_file(action_id) {
                            live_in.get(&action_id).copied().unwrap_or(0xFF)
                        } else if let Some(&(cr, _)) = known_effects.get(&action_id)
                            && arities.get(&action_id).is_some_and(|&a| a <= 4)
                        {
                            cr
                        } else {
                            0xFF
                        };
                        need |= action_in;
                    }
                }
                let next = *slot | need;
                if next != *slot {
                    *slot = next;
                    changed = true;
                }
            }
        }

        if !changed {
            break;
        }
    }

    live_out
}

/// The private trees of `trees` a call runs from their first node, and whose first node
/// sets the last branch result before anything reads it
/// ([`LiveContext::last_result_overwriters`]).
fn last_result_overwriters(trees: &BTreeMap<u16, BhavChunk>) -> BTreeSet<u16> {
    trees
        .iter()
        .filter(|&(&id, tree)| {
            runs_from_own_file(id)
                && tree.kind != 4
                && tree
                    .instructions
                    .first()
                    .is_some_and(|ins| overwrites_last_result_first(ins.opcode, &ins.operands))
        })
        .map(|(&id, _)| id)
        .collect()
}

/// The private trees of a file whose callers' arguments they partly overwrite unseen
/// ([`LiveContext::dead_args`]): only trees whose argument count is the one the VM's
/// loader keeps for the ID (`arities`).
fn dead_args(
    trees: &BTreeMap<u16, BhavChunk>,
    arities: &BTreeMap<u16, usize>,
    behavioral: bool,
) -> BTreeMap<u16, BTreeSet<usize>> {
    trees
        .iter()
        .filter(|&(&id, tree)| {
            runs_from_own_file(id)
                && tree.kind != 4
                && arities.get(&id) == Some(&usize::from(tree.args))
        })
        .map(|(&id, tree)| (id, params_written_first(tree, behavioral)))
        .filter(|(_, dead)| !dead.is_empty())
        .collect()
}

/// The arguments both files' callees overwrite unseen: each side's set is sound for that
/// side, and so is any part of it, while the call events the two sides record must agree
/// on which arguments they leave out ([`super::live::FrameVal`]'s `CallArgs`).
fn common_dead_args(
    a: BTreeMap<u16, BTreeSet<usize>>,
    b: &BTreeMap<u16, BTreeSet<usize>>,
) -> BTreeMap<u16, BTreeSet<usize>> {
    a.into_iter()
        .filter_map(|(id, dead)| {
            let both: BTreeSet<usize> = dead.intersection(b.get(&id)?).copied().collect();
            (!both.is_empty()).then_some((id, both))
        })
        .collect()
}

fn lift_all(iff: &Iff) -> BTreeMap<u16, BhavChunk> {
    iff.chunks
        .iter()
        .filter(|c| &c.tag == b"BHAV")
        .filter_map(|c| lift(iff, c).ok().map(|b| (c.id, b)))
        .collect()
}

/// The observation policy a tree in another tree's reach is proven under: the
/// caller's, except that the last result and the frame residue are always observed.
///
/// `--ignore-last-result` and `--ignore-frame-residue` describe how the checked tree is
/// run: by `run_tree`, whose frame records no object use, so its return releases none
/// and cannot fault once its frame is written (`interpreter.rs:1230`,
/// `object_uses.rs:128`). A tree in its reach may instead be run by a primitive as an
/// object use (Run Tree By Name in mode 2, `count_use`). Its return then releases the
/// use, may end the running action with the returning node's result
/// (`Machine::end_action`), and can fault after its frame is written to the frame
/// storage, so both are observable there.
fn dependency_options(live: &LiveOptions) -> LiveOptions {
    LiveOptions {
        observe_last_result: true,
        observe_frame_residue: true,
        ..*live
    }
}

/// `verdict` for tree `id`, unless a tree it may run was not shown to behave the same.
///
/// Both checkers treat a call (and a primitive that runs a tree) as an event: equal
/// events from equal states do the same thing only if the trees they run do. So a tree
/// is the same only if every tree in its reach ([`tree_reach`]) is the same bytes or was
/// itself proven equivalent. Cycles are fine: by induction on the length of a run
/// within the instruction budget, every tree of a reach whose trees were each proven
/// equivalent under that assumption behaves the same.
fn needs_callees(
    id: u16,
    verdict: ResourceVerdict,
    ids: &BTreeSet<u16>,
    trees_a: &BTreeMap<u16, BhavChunk>,
    trees_b: &BTreeMap<u16, BhavChunk>,
    verdicts: &BTreeMap<u16, (ResourceVerdict, Vec<String>)>,
) -> ResourceVerdict {
    if !matches!(
        verdict,
        ResourceVerdict::Identical | ResourceVerdict::Equivalent { .. }
    ) {
        return verdict;
    }
    let reach = tree_reach(id, ids, trees_a, trees_b);
    // With a primitive in reach, the tree itself may be run as an object use too.
    let unproven: Vec<u16> = reach
        .trees
        .iter()
        .copied()
        .filter(|&t| t != id || reach.opaque)
        .filter(|dep| {
            !matches!(
                verdicts.get(dep).map(|(v, _)| v),
                Some(ResourceVerdict::Identical | ResourceVerdict::Equivalent { .. })
            )
        })
        .collect();
    let others: Vec<u16> = unproven.iter().copied().filter(|&t| t != id).collect();
    if let Some((&dep, rest)) = others.split_first() {
        // Every tree it waits on, so one run shows what to prove (or `--assume-equiv`).
        let rest = if rest.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = rest.iter().map(|t| format!("#{t}")).collect();
            format!(" (and {})", list.join(", "))
        };
        let itself = if unproven.contains(&id) {
            ", and may itself be run as an object use"
        } else {
            ""
        };
        return ResourceVerdict::Inconclusive {
            why: format!(
                "tree #{id} may run tree #{dep}{rest}{}{itself}, which {} not shown to behave \
                 the same",
                if reach.opaque {
                    " (a primitive or a call outside the file may run any tree of the object)"
                } else {
                    ""
                },
                if rest.is_empty() { "was" } else { "were" },
            ),
        };
    }
    if unproven.contains(&id) {
        return ResourceVerdict::Inconclusive {
            why: format!(
                "a primitive in the reach of tree #{id} may run it as an object use, whose \
                 return records its last result and frame, and it was not shown to behave the \
                 same with those observed"
            ),
        };
    }
    verdict
}

/// The trees a run of a tree may enter, over both sides' trees.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reach {
    /// The tree itself and every tree it may run.
    pub trees: BTreeSet<u16>,
    /// Whether one of them has a primitive or calls a tree neither side defines: those
    /// may run any tree of the object (Run Tree By Name, functional trees, found
    /// actions, Idle For Input, routing callbacks, Create, ...), and read any resource
    /// of its file.
    pub opaque: bool,
    /// Whether one of them reads a tuning constant (scope 26), a `BCON` of a file.
    pub reads_constants: bool,
}

impl Reach {
    /// Whether a run may read resources of the trees' files other than the trees.
    #[must_use]
    pub fn reads_file(&self) -> bool {
        self.opaque || self.reads_constants
    }
}

/// `root` and every tree a run of it may enter. `ids` is every tree either side
/// defines; `a` and `b` are the ones that lift. Every instruction counts, reachable or
/// not (inline call arguments included): a call enters its callee, and a primitive, a
/// call to a tree outside `ids` or a store to the selected Sim ([`writes_selected_sim`])
/// may enter every tree in `ids`.
#[must_use]
pub fn tree_reach(
    root: u16,
    ids: &BTreeSet<u16>,
    a: &BTreeMap<u16, BhavChunk>,
    b: &BTreeMap<u16, BhavChunk>,
) -> Reach {
    let mut reach = Reach::default();
    let mut work = vec![root];
    while let Some(id) = work.pop() {
        if !reach.trees.insert(id) {
            continue;
        }
        for bhav in [a.get(&id), b.get(&id)].into_iter().flatten() {
            for ins in &bhav.instructions {
                match ins.opcode {
                    2 if !writes_selected_sim(&ins.operands) => {
                        reach.reads_constants |= ins.operands[6] == 26 || ins.operands[7] == 26;
                    }
                    callee if callee >= 256 && ids.contains(&callee) => work.push(callee),
                    _ => {
                        if !reach.opaque {
                            reach.opaque = true;
                            work.extend(ids.iter().copied());
                        }
                    }
                }
            }
        }
    }
    reach
}

/// Whether an `Expression` with these operands stores to global 3, the selected Sim.
/// In co-op that store selects the Sim, which can run object callbacks (the selection
/// indicator's placement, `memory.rs:846`), so it runs trees like a primitive does.
/// Comparisons and the flag test only read (`expression.rs`).
fn writes_selected_sim(ops: &[u8; 8]) -> bool {
    let (op, lhs_scope, lhs) = (ops[5], ops[6], i16::from_le_bytes([ops[0], ops[1]]));
    lhs_scope == 6 && lhs == 3 && !matches!(op, 0 | 1 | 2 | 8 | 14 | 15 | 16)
}

/// Whether two trees are the same bytes where the VM reads them: header words and
/// every instruction.
#[must_use]
pub fn same_tree_bytes(a: &BhavChunk, b: &BhavChunk) -> bool {
    let words = |x: &BhavChunk| {
        (
            x.format,
            x.kind,
            x.args,
            x.locals,
            x.instructions
                .iter()
                .map(|i| (i.opcode, i.on_true, i.on_false, i.operands))
                .collect::<Vec<_>>(),
        )
    };
    words(a) == words(b)
}

/// Checks tree `root` of two sides that are not whole files compared chunk for chunk
/// (`sims-antics equiv`: a compiled source against an IFF). The tree must be
/// equivalent, and so must every tree it may run ([`tree_reach`]): each the same bytes
/// on both sides, or proven equivalent by [`check_bhav_equivalent_combined`]. A tree in
/// reach that only one side defines makes the result `Inconclusive`. When a run may
/// read other resources of its file (a primitive, a call into the game, a tuning
/// constant), both sides must be IFF files that differ in `BHAV` bodies alone.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn check_tree_with_callees(
    root: u16,
    a: &BTreeMap<u16, BhavChunk>,
    file_a: Option<&[u8]>,
    b: &BTreeMap<u16, BhavChunk>,
    file_b: Option<&[u8]>,
    arities: (&BTreeMap<u16, usize>, &BTreeMap<u16, usize>),
    lockstep: &EquivOptions,
    live: &LiveOptions,
) -> (EquivMethod, EquivResult) {
    let inconclusive = |reason: String| {
        (
            EquivMethod::LiveOutput,
            EquivResult::Inconclusive { reason },
        )
    };
    let parsed = |file: Option<&[u8]>| file.and_then(|f| Iff::parse(f.to_vec()).ok());
    let (iff_a, iff_b) = (parsed(file_a), parsed(file_b));
    // The trees and arities a side's file is given with drive its summaries, dead
    // arguments and last-result overwriters, so they must be what the VM loads from it.
    for (side, file, iff, trees, arity) in [
        ("A", file_a, &iff_a, a, arities.0),
        ("B", file_b, &iff_b, b, arities.1),
    ] {
        let problem = match (file, iff) {
            (None, _) => None,
            (Some(_), None) => Some("its file does not parse".to_owned()),
            (Some(_), Some(iff)) => given_differs_from_file(trees, arity, iff),
        };
        if let Some(problem) = problem {
            return inconclusive(format!("side {side}: {problem}"));
        }
    }
    // Constant tables only when both sides have a file; a run that may read them then
    // needs the two files to match outside BHAV bodies (below).
    let both = iff_a.is_some() && iff_b.is_some();
    if let Some(why) = not_run_from_file(root) {
        return inconclusive(why);
    }
    // Only private arities come from the sides' trees (see [`arities`]).
    let private = |m: &BTreeMap<u16, usize>| -> BTreeMap<u16, usize> {
        m.iter()
            .filter(|&(&id, _)| runs_from_own_file(id))
            .map(|(&id, &n)| (id, n))
            .collect()
    };
    let (arities_a, arities_b) = (private(arities.0), private(arities.1));
    let common_dead = common_dead_args(
        dead_args(a, &arities_a, live.behavioral),
        &dead_args(b, &arities_b, live.behavioral),
    );
    let empty_effects = BTreeMap::new();
    let common_temp_effects = live.behavioral.then(|| {
        common_callee_temp_effects(
            &compute_callee_temp_effects(a, &arities_a, &empty_effects),
            &compute_callee_temp_effects(b, &arities_b, &empty_effects),
        )
    });
    // A private callee reads no operand bytes when this side's argument count for it
    // is 0 and this side's tree is not indexed. Library trees are not known here.
    let ctx = |arities: &BTreeMap<u16, usize>,
               trees: &BTreeMap<u16, BhavChunk>,
               iff: &Option<Iff>| LiveContext {
        callee_arities: Some(arities.clone()),
        local_bcons: iff.as_ref().filter(|_| both).map(bcons),
        text_locals: iff.as_ref().map(TextLocals::from_iff),
        last_result_overwriters: Some(last_result_overwriters(trees)),
        dead_args: Some(common_dead.clone()),
        callee_temp_effects: common_temp_effects.clone(),
        argless_callees: Some(
            arities
                .iter()
                .filter(|&(id, &n)| {
                    n == 0 && runs_from_own_file(*id) && trees.get(id).is_some_and(|t| t.kind != 4)
                })
                .map(|(&id, _)| id)
                .collect(),
        ),
        ..LiveContext::default()
    };
    let (ctx_a, ctx_b) = (ctx(&arities_a, a, &iff_a), ctx(&arities_b, b, &iff_b));
    let (Some(ra), Some(rb)) = (a.get(&root), b.get(&root)) else {
        return inconclusive(format!("tree #{root} is not defined on both sides"));
    };
    let first = check_bhav_equivalent_combined(ra, &ctx_a, rb, &ctx_b, lockstep, live);
    if !matches!(first.1, EquivResult::Equivalent { .. }) {
        return first;
    }
    let ids: BTreeSet<u16> = a
        .keys()
        .chain(b.keys())
        .copied()
        .filter(|&id| runs_from_own_file(id))
        .collect();
    let reach = tree_reach(root, &ids, a, b);
    if reach.reads_file() {
        let problem = match (&iff_a, &iff_b) {
            (Some(x), Some(y)) => structure_problem(x, y),
            _ => Some("one side is not an IFF file".to_owned()),
        };
        if let Some(problem) = problem {
            return inconclusive(format!(
                "a run of tree #{root} may read other resources of its file ({}), and {problem}",
                if reach.opaque {
                    "a primitive or a call outside the file"
                } else {
                    "a tuning constant"
                }
            ));
        }
    }
    let strict = dependency_options(live);
    if reach.opaque
        && strict != *live
        && !matches!(
            check_bhav_equivalent_combined(ra, &ctx_a, rb, &ctx_b, lockstep, &strict).1,
            EquivResult::Equivalent { .. }
        )
    {
        return inconclusive(format!(
            "a primitive in the reach of tree #{root} may run it as an object use, whose \
             return records its last result and frame, and it was not shown to behave the \
             same with those observed"
        ));
    }
    for dep in reach.trees.iter().filter(|&&t| t != root) {
        let (Some(da), Some(db)) = (a.get(dep), b.get(dep)) else {
            return inconclusive(format!(
                "tree #{root} may run tree #{dep}, which only {} defines",
                if a.contains_key(dep) { "A" } else { "B" }
            ));
        };
        if same_tree_bytes(da, db) {
            continue;
        }
        let proven = super::live::frame_dims(da).0 == super::live::frame_dims(db).0
            && matches!(
                check_bhav_equivalent_combined(da, &ctx_a, db, &ctx_b, lockstep, &strict).1,
                EquivResult::Equivalent { .. }
            );
        if !proven {
            return inconclusive(format!(
                "tree #{root} may run tree #{dep}, which differs between the sides and was \
                 not proven equivalent"
            ));
        }
    }
    first
}

/// Why the private trees and arities given for a side differ from the ones the VM
/// loads from its file `iff` ([`vm_kept_bhavs`], [`arities`]), or `None` when each
/// given one is the file's. A tree or an arity left out is unknown, which every
/// checker already treats as a possible difference.
fn given_differs_from_file(
    trees: &BTreeMap<u16, BhavChunk>,
    arities_given: &BTreeMap<u16, usize>,
    iff: &Iff,
) -> Option<String> {
    let kept: BTreeMap<u16, &Chunk> = vm_kept_bhavs(iff)
        .chunks
        .into_iter()
        .map(|c| (c.id, c))
        .collect();
    for (&id, given) in trees.iter().filter(|&(&id, _)| runs_from_own_file(id)) {
        let Some(chunk) = kept.get(&id) else {
            return Some(format!("tree #{id} is given but not in its file"));
        };
        match lift(iff, chunk) {
            Ok(file_tree) if same_tree_bytes(given, &file_tree) => {}
            Ok(_) => return Some(format!("tree #{id} is not the one its file holds")),
            Err(e) => return Some(format!("tree #{id} of its file does not lift: {e}")),
        }
    }
    let loaded = arities(iff, &BTreeMap::new());
    arities_given
        .iter()
        .filter(|&(&id, _)| runs_from_own_file(id))
        .find(|&(id, n)| loaded.get(id) != Some(n))
        .map(|(id, n)| {
            format!(
                "tree #{id} is given {n} argument(s), and its file's has {:?}",
                loaded.get(id)
            )
        })
}

fn has_bhav(iff: &Iff, id: u16) -> bool {
    iff.chunks.iter().any(|c| &c.tag == b"BHAV" && c.id == id)
}

/// Callee argument counts as the VM resolves them for code of an object whose file is
/// `iff`: its private `BHAV`s (`sims-vm` loads deleted chunks too, `program.rs:601`),
/// and `extra` for the global and semi-global libraries. A tree the file holds in a
/// library's range is never the one a call runs, so it supplies no arity.
fn arities(iff: &Iff, extra: &BTreeMap<u16, usize>) -> BTreeMap<u16, usize> {
    let mut map: BTreeMap<u16, usize> = extra
        .iter()
        .filter(|&(&id, _)| !runs_from_own_file(id))
        .map(|(&id, &n)| (id, n))
        .collect();
    map.extend(
        loaded_arities(iff)
            .into_iter()
            .filter(|&(id, _)| runs_from_own_file(id))
            .filter_map(|(id, n)| Some((id, n?))),
    );
    map
}

/// The argument count of each tree of a file as the VM's loader keeps the trees
/// (`load_library_with_pool`, `program.rs:588`, selected by [`vm_kept_bhavs`]): every
/// `BHAV` chunk in physical order, deleted ones included, the last copy of an ID
/// replacing the earlier ones. `None` when that last copy does not parse (the loader
/// then refuses the file, so the count is unknown).
fn loaded_arities(iff: &Iff) -> BTreeMap<u16, Option<usize>> {
    vm_kept_bhavs(iff)
        .chunks
        .into_iter()
        .map(|c| {
            (
                c.id,
                Behavior::parse(iff.data(c))
                    .ok()
                    .map(|bhav| bhav_param_limit(&bhav)),
            )
        })
        .collect()
}

/// The trees of a file, as the VM's loader keeps them ([`loaded_arities`]), that a
/// call runs the same with any operand bytes: no arguments, not indexed
/// ([`LiveContext::argless_callees`]).
fn loaded_argless(iff: &Iff) -> BTreeSet<u16> {
    // The last copy of an ID is the one the loader keeps, as in [`loaded_arities`].
    let kept: BTreeMap<u16, bool> = vm_kept_bhavs(iff)
        .chunks
        .into_iter()
        .map(|c| {
            let reads_none = Behavior::parse(iff.data(c)).is_ok_and(|b| reads_no_call_operands(&b));
            (c.id, reads_none)
        })
        .collect();
    kept.into_iter()
        .filter_map(|(id, reads_none)| reads_none.then_some(id))
        .collect()
}

/// The callees of a file's trees that read no call operand bytes: its own private
/// trees, and the library trees in `extra` that `extra_arities` also gives no
/// arguments (a library tree the two disagree on, or one with no stated count, is
/// treated as reading its operands).
fn argless(
    iff: &Iff,
    extra: &BTreeSet<u16>,
    extra_arities: &BTreeMap<u16, usize>,
) -> BTreeSet<u16> {
    let mut set: BTreeSet<u16> = extra
        .iter()
        .copied()
        .filter(|&id| !runs_from_own_file(id) && extra_arities.get(&id) == Some(&0))
        .collect();
    set.extend(
        loaded_argless(iff)
            .into_iter()
            .filter(|&id| runs_from_own_file(id)),
    );
    set
}

/// [`loaded_argless`] of a library file, for [`IffEquivOptions::extra_argless`],
/// limited to the IDs the VM takes from that library (`program.rs:1015`): 256 to 4095
/// from the global file, 8192 and up from a semi-global one. The same ID in the other
/// library's range names a different tree.
///
/// # Errors
///
/// When the file is not an IFF.
pub fn library_argless_from_iff(iff_bytes: &[u8], semi_global: bool) -> Result<BTreeSet<u16>> {
    let in_range = |id: u16| {
        if semi_global {
            id >= 8192
        } else {
            (256..=4095).contains(&id)
        }
    };
    Ok(loaded_argless(&Iff::parse(iff_bytes.to_vec())?)
        .into_iter()
        .filter(|&id| in_range(id))
        .collect())
}

/// [`loaded_arities`] of a library file (`--global`, `--semi-global`, or the file a
/// source is compared against).
///
/// # Errors
///
/// When the file is not an IFF.
pub fn library_arities_from_iff(iff_bytes: &[u8]) -> Result<BTreeMap<u16, Option<usize>>> {
    Ok(loaded_arities(&Iff::parse(iff_bytes.to_vec())?))
}

fn bcons(iff: &Iff) -> BTreeMap<u16, Vec<i16>> {
    iff.chunks
        .iter()
        .filter(|c| &c.tag == b"BCON")
        .filter_map(|c| constants(iff.data(c)).ok().map(|v| (c.id, v)))
        .collect()
}

/// Why one file's resources may depend on which loader reads them: an unusable
/// resource map, two chunks of one type and ID (the original keeps the one its map or
/// first live copy names, `sims-vm` parses every copy and keeps the last,
/// `program.rs:601`), or a map that selects a different chunk than the physical order
/// does. `None` when every resource has exactly one chunk both loaders agree on.
///
/// `sims-antics equiv` checks this on its IFF before extracting the tree.
#[must_use]
pub fn single_file_problem(iff: &Iff) -> Option<String> {
    if let Some(e) = iff.map_error() {
        return Some(format!("the resource map is unusable ({e})"));
    }
    let mut seen: BTreeMap<([u8; 4], u16), usize> = BTreeMap::new();
    for chunk in &iff.chunks {
        *seen.entry((chunk.tag, chunk.id)).or_default() += 1;
    }
    let dups: Vec<String> = seen
        .iter()
        .filter(|&(_, &n)| n > 1)
        .map(|((tag, id), _)| format!("{} #{id}", String::from_utf8_lossy(tag)))
        .collect();
    if !dups.is_empty() {
        return Some(format!(
            "more than one chunk of the same type and ID ({}), which the loaders resolve \
             differently",
            shown(&dups)
        ));
    }
    let disagree: Vec<String> = iff
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .filter(|c| !iff.get(&c.tag, c.id).is_some_and(|r| std::ptr::eq(r, *c)))
        .map(|c| format!("{} #{}", String::from_utf8_lossy(&c.tag), c.id))
        .collect();
    (!disagree.is_empty()).then(|| {
        format!(
            "the resource map does not select the only chunk of {} (deleted or unmapped \
             chunks), so the result depends on the loader",
            shown(&disagree)
        )
    })
}

fn shown(items: &[String]) -> String {
    let first: Vec<&str> = items.iter().take(4).map(String::as_str).collect();
    format!(
        "{}{}",
        first.join(", "),
        if items.len() > 4 { ", ..." } else { "" }
    )
}

/// Why the two files are not the same apart from `BHAV` bodies, if they are not.
///
/// Every byte of both files is accounted for: an IFF is its 64-byte header followed by
/// its chunks, back to back (`Iff::parse` rejects anything else). The header must be
/// the same bytes, except that its resource-map offset (bytes 60..64) may differ when
/// both name the same chunk. Each chunk's 76-byte header must be the same bytes (label
/// field included, past its terminator), except a `BHAV`'s size. Each chunk that is not
/// a `BHAV` must have the same payload, except that the offsets in a resource map may
/// differ when they name the same chunks; anything else in the map, its padding and
/// label bytes included, must be the same bytes.
fn structure_problem(a: &Iff, b: &Iff) -> Option<String> {
    if a.chunks.len() != b.chunks.len() {
        return Some(format!(
            "the files have different chunk layouts ({} vs {} chunks); only files that \
             differ in BHAV bodies alone are compared",
            a.chunks.len(),
            b.chunks.len()
        ));
    }
    let name = |c: &Chunk| format!("{} #{}", String::from_utf8_lossy(&c.tag), c.id);
    let mut differ: Vec<String> = Vec::new();
    if a.bytes.get(..MAP_OFFSET) != b.bytes.get(..MAP_OFFSET)
        || file_map_target(a) != file_map_target(b)
    {
        differ.push("the file header".to_owned());
    }
    for (i, (ca, cb)) in a.chunks.iter().zip(&b.chunks).enumerate() {
        let is_bhav = &ca.tag == b"BHAV";
        let (ha, hb) = (chunk_header(a, ca), chunk_header(b, cb));
        let what = if (ca.tag, ca.id) != (cb.tag, cb.id) {
            Some(format!(
                "chunk {i} is {} in A but {} in B",
                name(ca),
                name(cb)
            ))
        } else if ha[12..] != hb[12..] {
            // The whole 64-byte label field, bytes after its terminator included.
            Some(format!("{} has different labels", name(ca)))
        } else if ha[10..12] != hb[10..12] {
            Some(format!("{} has different header flags", name(ca)))
        } else if a.resource_flags(ca) != b.resource_flags(cb) {
            Some(format!("{} has different resource-map flags", name(ca)))
        } else if &ca.tag == b"rsmp" {
            (ha != hb || map_bytes(a, ca) != map_bytes(b, cb))
                .then(|| format!("{} (the resource map) differs", name(ca)))
        } else if !is_bhav && (ha != hb || a.data(ca) != b.data(cb)) {
            Some(format!("{} has different contents", name(ca)))
        } else {
            // Tag, ID, flags and label are compared above; a BHAV's size may differ.
            None
        };
        differ.extend(what);
    }
    (!differ.is_empty()).then(|| {
        format!(
            "the files differ in more than BHAV bodies: {}; only files that differ in BHAV \
             bodies alone are compared",
            shown(&differ)
        )
    })
}

/// Where the file header's resource-map offset starts (an IFF 2.5 header keeps it in
/// bytes 60..64, big-endian; `sims-formats` `iff.rs`).
const MAP_OFFSET: usize = 60;

/// A file offset, as the chunk it names (by physical index) or, when it names none,
/// the raw value.
type Target = std::result::Result<usize, u32>;

fn target(iff: &Iff, offset: u32) -> Target {
    iff.chunks
        .iter()
        .position(|c| c.offset as u64 == u64::from(offset))
        .ok_or(offset)
}

/// The file header's resource-map offset, as the chunk it names.
fn file_map_target(iff: &Iff) -> Option<Target> {
    let raw: [u8; 4] = iff.bytes.get(MAP_OFFSET..MAP_OFFSET + 4)?.try_into().ok()?;
    Some(target(iff, u32::from_be_bytes(raw)))
}

/// A chunk's raw 76-byte header: tag, size, ID, flags and the whole label field.
fn chunk_header<'a>(iff: &'a Iff, chunk: &Chunk) -> &'a [u8] {
    &iff.bytes[chunk.offset..chunk.payload.start]
}

/// A resource map's bytes with each entry's offset replaced by the chunk it names. The
/// walk follows the `sims-formats` map parser (`parse_rsmp_raw`) field for field and
/// copies every other byte as it is; a map it cannot walk compares by its raw bytes.
fn map_bytes(iff: &Iff, chunk: &Chunk) -> std::result::Result<Vec<u8>, Vec<u8>> {
    let data = iff.data(chunk);
    walk_map(iff, data).ok_or_else(|| data.to_vec())
}

fn walk_map(iff: &Iff, data: &[u8]) -> Option<Vec<u8>> {
    let mut pos = 0usize;
    let mut out = Vec::with_capacity(data.len() + 16);
    let take = |pos: &mut usize, n: usize| -> Option<&[u8]> {
        let bytes = data.get(*pos..pos.checked_add(n)?)?;
        *pos += n;
        Some(bytes)
    };
    let le32 = |bytes: &[u8]| u32::from_le_bytes(bytes.try_into().expect("four bytes"));
    // Eight zero bytes, "pmsr", an unused word, and the type count.
    let head = take(&mut pos, 20)?;
    if head[..8] != [0; 8] || &head[8..12] != b"pmsr" {
        return None;
    }
    out.extend_from_slice(head);
    let types = le32(&head[16..20]);
    for _ in 0..types {
        // The type's tag and entry count.
        let ty = take(&mut pos, 8)?;
        out.extend_from_slice(ty);
        for _ in 0..le32(&ty[4..8]) {
            let offset = le32(take(&mut pos, 4)?);
            match target(iff, offset) {
                Ok(index) => {
                    out.push(0);
                    out.extend_from_slice(&(index as u32).to_le_bytes());
                }
                Err(raw) => {
                    out.push(1);
                    out.extend_from_slice(&raw.to_le_bytes());
                }
            }
            // ID, flags, the NUL-terminated label, and a pad byte to an even offset.
            out.extend_from_slice(take(&mut pos, 4)?);
            let len = data.get(pos..)?.iter().position(|&b| b == 0)? + 1;
            out.extend_from_slice(take(&mut pos, len)?);
            if pos & 1 != 0 {
                out.extend_from_slice(take(&mut pos, 1)?);
            }
        }
    }
    (pos == data.len()).then_some(out)
}

fn lift(iff: &Iff, chunk: &Chunk) -> std::result::Result<BhavChunk, String> {
    lift_bhav(chunk.id, &chunk.label, iff.data(chunk)).map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
fn compare_bhav(
    id: u16,
    ca: &Chunk,
    cb: &Chunk,
    iff_a: &Iff,
    iff_b: &Iff,
    ctx_a: &LiveContext,
    ctx_b: &LiveContext,
    opts: &IffEquivOptions,
    notes: &mut Vec<String>,
) -> ResourceVerdict {
    let (a, b) = match (lift(iff_a, ca), lift(iff_b, cb)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            return ResourceVerdict::Inconclusive {
                why: format!("tree #{id} does not parse: {e}"),
            };
        }
    };
    // The argument count is the caller-facing signature (`interpreter.rs:1182`).
    let (args_a, args_b) = (super::live::frame_dims(&a).0, super::live::frame_dims(&b).0);
    if args_a != args_b {
        return ResourceVerdict::Inconclusive {
            why: format!(
                "argument count differs ({args_a} vs {args_b}); callers see different trees"
            ),
        };
    }
    if a.locals != b.locals {
        notes.push(format!(
            "local count differs ({} vs {})",
            a.locals, b.locals
        ));
    }
    if a.format != b.format {
        notes.push(format!(
            "format differs ({:#06x} vs {:#06x})",
            a.format, b.format
        ));
    }
    if a.revision != b.revision {
        notes.push("revision differs".to_owned());
    }
    if a.trailing != b.trailing {
        notes.push("trailing bytes differ".to_owned());
    }
    if iff_a.data(ca) == iff_b.data(cb) {
        if let Some(reason) = context_mismatch(&a, ctx_a, &b, ctx_b) {
            return ResourceVerdict::Inconclusive {
                why: format!("same tree bytes, but {reason}"),
            };
        }
        let callee_arity_differs = a.instructions.iter().any(|ins| {
            ins.opcode >= 256
                && ctx_a
                    .callee_arities
                    .as_ref()
                    .and_then(|m| m.get(&ins.opcode))
                    != ctx_b
                        .callee_arities
                        .as_ref()
                        .and_then(|m| m.get(&ins.opcode))
        });
        if !callee_arity_differs {
            return ResourceVerdict::Identical;
        }
    }
    let (method, result) =
        check_bhav_equivalent_combined(&a, ctx_a, &b, ctx_b, &opts.lockstep, &opts.live);
    match result {
        EquivResult::Equivalent {
            states_checked,
            paths_verified,
        } => {
            let how = match method {
                EquivMethod::Lockstep => {
                    format!("lockstep: {states_checked} states")
                }
                EquivMethod::LiveOutput => {
                    let assumed = ctx_a
                        .param_domains
                        .get(&id)
                        .filter(|_| a.kind != 4)
                        .map(|d| {
                            d.iter()
                                .filter(|&(&i, _)| usize::from(i) < args_a)
                                .map(|(i, d)| format!("param[{i}] in {{{d}}}"))
                                .collect::<Vec<_>>()
                        })
                        .filter(|d| !d.is_empty())
                        .map(|d| format!(", assuming {}", d.join(", ")))
                        .unwrap_or_default();
                    format!("live-output: {paths_verified} paths, {states_checked} steps{assumed}")
                }
            };
            ResourceVerdict::Equivalent { how }
        }
        // The live-output checker reports a counterexample only after replaying it.
        EquivResult::Counterexample { divergence, .. } => ResourceVerdict::Different {
            why: format!("{method}: {divergence}"),
        },
        EquivResult::Inconclusive { reason } => ResourceVerdict::Inconclusive { why: reason },
    }
}
