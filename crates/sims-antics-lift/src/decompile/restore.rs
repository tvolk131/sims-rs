//! Restoring idioms a ladder round gave up, pads and locals read in place, and the lint-fix keep helpers.

use super::*;

/// The most builds each stage of [`read_locals_in_place`] takes.
const LOCAL_READ_BUILDS: usize = 4;

/// The builds [`restore_idioms`] may take, past the round the lift converged on, in strict
/// mode. More gives back little there (a strict tree must keep its node layout, which most
/// given-back idioms change): 64 builds gave back 88 more statements in the corpus and took
/// the slowest object from 51 s to 59 s.
const RESTORE_BUILDS: usize = 24;

/// [`RESTORE_BUILDS`] in behavioral mode, where most parts are kept: 64 builds gave back 360
/// more statements in the corpus than 24 (no object worse), for about 6% more lift time. At
/// 64, 9 objects still had parts to try when the builds ran out; the most any object takes is
/// 310, so 512 lets every one finish, which gave back 219 more raw statements (no object
/// worse) for about 2% more lift time.
const RESTORE_BUILDS_BEHAVIORAL: usize = 512;

/// A round the lift built and checked: its text, its build, and the trees' checks.
pub(super) struct Checked {
    pub(super) generated: Generated,
    pub(super) recompiled: RecompiledFile,
    pub(super) checks: BTreeMap<u16, TreeCheck>,
    pub(super) unproven: Vec<u16>,
}

impl Checked {
    /// How well tree `id` came out: proven identical (2), proven (1) or not (0), and its
    /// raw statements (fewer is better). With `behavioral` (no bytes compared) every proof
    /// ranks 2.
    fn standing(&self, id: u16, behavioral: bool) -> (u8, usize) {
        let rank = if self.unproven.contains(&id) {
            0
        } else if behavioral || matches!(self.checks.get(&id), Some(TreeCheck::Identical)) {
            2
        } else {
            1
        };
        (
            rank,
            self.generated.raw_counts.get(&id).copied().unwrap_or(0),
        )
    }
}

/// Whether standing `new` is no worse than `old` ([`Checked::standing`]).
fn no_worse(new: (u8, usize), old: (u8, usize)) -> bool {
    new.0 >= old.0 && new.1 <= old.1
}

/// One try of [`restore_idioms`]: statements of a tree written with `drops` in place of
/// the tree's own, and what they were written with before.
struct RestoreTry {
    tree: u16,
    stmts: Vec<usize>,
    drops: u8,
    before: Vec<(usize, Option<u8>)>,
    locals: Option<u16>,
}

/// After the lift converged: gives back, statement by statement, the idioms a tree turned
/// off as a whole ([`Plan::tree_drops`]: the wave 2 and 3 spellings, the extras, named
/// temps calls). The ladder turns a switch off for the whole tree when one statement's
/// spelling breaks the build or the proof, and it is never turned back on, although the
/// statement that broke may be one of many, or a later step may have fixed it.
///
/// - Each tree with refused statements ([`Generated::refused`]) that is proven and
///   idiomatic splits them into halves. A round writes one part of each such tree with no
///   drops; a part whose tree comes out no worse ([`Checked::standing`]) keeps it, and a
///   part that does not is split again. A single statement that still breaks tries the
///   smaller sets of drops (wave 3; wave 3 and temps; wave 2, 3 and temps) before it keeps
///   the tree's.
/// - A round that breaks the build undoes every part. The blamed tree's part splits (every
///   part, when no tree with one is blamed); the others run again as they were. A part
///   short of locals gets them instead (within the `frame_headroom` limit) and the round
///   runs again. A round in which a tree with no
///   part comes out worse drops every part.
/// - Within [`RESTORE_BUILDS`] builds ([`RESTORE_BUILDS_BEHAVIORAL`] in behavioral mode).
///   When the parts kept were not built together, one more build checks them; if any tree
///   there is worse than at `base`, `base` stands.
pub(super) fn restore_idioms(
    model: &Model,
    plan: &mut Plan,
    cache: &mut TreeCheckCache,
    base: Checked,
) -> Checked {
    restore_idioms_for(model, plan, cache, base, None)
}

pub(super) fn restore_idioms_for(
    model: &Model,
    plan: &mut Plan,
    cache: &mut TreeCheckCache,
    base: Checked,
    only: Option<&BTreeSet<u16>>,
) -> Checked {
    let mut queues: BTreeMap<u16, std::collections::VecDeque<(Vec<usize>, u8)>> = BTreeMap::new();
    for (&id, stmts) in &base.generated.refused {
        if only.is_some_and(|allowed| !allowed.contains(&id)) {
            continue;
        }
        let Some(t) = model.tree(id) else {
            continue;
        };
        if t.omitted.is_some()
            || !plan.level(t).idiomatic()
            || base.unproven.contains(&id)
            || plan.tree_drops(id) == 0
        {
            continue;
        }
        let stmts: Vec<usize> = stmts.iter().copied().collect();
        let mut queue = std::collections::VecDeque::new();
        for half in halves(&stmts) {
            queue.push_back((half, 0));
        }
        queues.insert(id, queue);
    }
    if queues.is_empty() {
        return base;
    }
    let base_plan = plan.clone();
    let fingerprint = |plan: &Plan| (plan.restored.clone(), plan.locals.clone());
    let base_print = fingerprint(plan);
    let mut standing: BTreeMap<u16, (u8, usize)> = model
        .trees
        .iter()
        .filter(|t| t.omitted.is_none())
        .map(|t| (t.id, base.standing(t.id, model.behavioral)))
        .collect();
    // The last build every try of its round was kept from, and what the plan wrote then.
    let mut last: Option<(_, Checked)> = None;
    let mut tries: Vec<RestoreTry> = Vec::new();
    let builds = if model.behavioral {
        RESTORE_BUILDS_BEHAVIORAL
    } else {
        RESTORE_BUILDS
    };
    for _ in 0..builds {
        if tries.is_empty() {
            for (&id, queue) in &mut queues {
                let Some((stmts, drops)) = queue.pop_front() else {
                    continue;
                };
                let entry = plan.restored.entry(id).or_default();
                let before = stmts.iter().map(|&s| (s, entry.insert(s, drops))).collect();
                tries.push(RestoreTry {
                    tree: id,
                    stmts,
                    drops,
                    before,
                    locals: plan.locals.get(&id).copied(),
                });
            }
            if tries.is_empty() {
                break;
            }
        }
        let tried: Vec<u16> = tries.iter().map(|t| t.tree).collect();
        let generated = model.generate(plan);
        let (blamed, built): (Vec<u16>, bool) = match model.compile(&generated.text) {
            Err(Failure::Budget) => {
                *plan = base_plan;
                return base;
            }
            Err(Failure::Air {
                tree: Some(id),
                message,
            }) if message.contains(LOCALS_SHORT) && tried.contains(&id) => {
                // The idioms given back name locals the header lacks.
                let fixed = plan.fixed_locals.remove(&id);
                let grown = plan.grow_locals(model, id, &message);
                if fixed {
                    plan.fixed_locals.insert(id);
                }
                if grown {
                    continue;
                }
                (vec![id], false)
            }
            Err(Failure::Air { tree, .. }) => (tree.into_iter().collect(), false),
            Err(Failure::V2 { line, .. }) => (
                line.and_then(|l| generated.tree_at_line(l.saturating_sub(1)))
                    .into_iter()
                    .collect(),
                false,
            ),
            Ok(recompiled) => {
                let (checks, unproven) = model.check_all(&recompiled, cache);
                let round = Checked {
                    generated,
                    recompiled,
                    checks,
                    unproven,
                };
                let others_hold = standing.iter().all(|(id, &old)| {
                    tried.contains(id) || no_worse(round.standing(*id, model.behavioral), old)
                });
                let worse: Vec<u16> = if others_hold {
                    tried
                        .iter()
                        .copied()
                        .filter(|&id| {
                            !no_worse(round.standing(id, model.behavioral), standing[&id])
                        })
                        .collect()
                } else {
                    tried.clone()
                };
                for &id in tried.iter().filter(|id| !worse.contains(id)) {
                    standing.insert(id, round.standing(id, model.behavioral));
                }
                if worse.is_empty() {
                    tries.clear();
                    last = Some((fingerprint(plan), round));
                    continue;
                }
                (worse, true)
            }
        };
        // The blamed tree's try splits, or every try when the round blames no tree that has
        // one. A build that checked keeps the other tries, which it proved no worse; a
        // build that failed proved nothing, so it undoes them too and they run again as
        // they were.
        let split: Vec<u16> = if blamed.iter().any(|id| tried.contains(id)) {
            blamed
        } else {
            tried
        };
        for t in std::mem::take(&mut tries) {
            if built && !split.contains(&t.tree) {
                continue;
            }
            let (tree, stmts, drops) = (t.tree, t.stmts.clone(), t.drops);
            undo_try(plan, t);
            let queue = queues.entry(tree).or_default();
            if !split.contains(&tree) {
                queue.push_front((stmts, drops));
            } else if stmts.len() > 1 {
                for half in halves(&stmts).into_iter().rev() {
                    queue.push_front((half, 0));
                }
            } else if let Some(next) = fewer_drops(plan.tree_drops(tree), drops) {
                queue.push_front((stmts, next));
            }
        }
    }
    // Tries still out when the builds ran out are undone.
    for t in std::mem::take(&mut tries) {
        undo_try(plan, t);
    }
    let now = fingerprint(plan);
    if let Some((print, round)) = last
        && print == now
    {
        return round;
    }
    if now == base_print {
        return base;
    }
    let generated = model.generate(plan);
    if let Ok(recompiled) = model.compile(&generated.text) {
        let (checks, unproven) = model.check_all(&recompiled, cache);
        let round = Checked {
            generated,
            recompiled,
            checks,
            unproven,
        };
        if model.trees.iter().filter(|t| t.omitted.is_none()).all(|t| {
            no_worse(
                round.standing(t.id, model.behavioral),
                base.standing(t.id, model.behavioral),
            )
        }) {
            return round;
        }
    }
    *plan = base_plan;
    base
}

/// Behavioral mode, once the idioms are given back: the trees that left out `padN:` bytes
/// ([`Translator::pads`]) and are proven only equivalent get them back when that makes them
/// identical ([`Plan::keep_pads`]). The bytes change nothing the VM reads, so the tree is
/// proven either way; with them it may compare byte for byte.
///
/// One build writes the bytes in every such tree. A tree that comes out identical keeps
/// them. When only some do, one more build checks those alone. If any tree is worse than
/// at `base` in either build, `base` stands.
pub(super) fn pads_for_identity(
    model: &Model,
    plan: &mut Plan,
    cache: &mut TreeCheckCache,
    base: Checked,
) -> Checked {
    let tried: BTreeSet<u16> = base
        .generated
        .pads_omitted
        .keys()
        .copied()
        .filter(|id| matches!(base.checks.get(id), Some(TreeCheck::Equivalent)))
        .collect();
    if tried.is_empty() {
        return base;
    }
    let base_pads = plan.keep_pads.clone();
    let build = |plan: &Plan, cache: &mut TreeCheckCache| {
        let generated = model.generate(plan);
        let recompiled = model.compile(&generated.text).ok()?;
        let (checks, unproven) = model.check_all(&recompiled, cache);
        Some(Checked {
            generated,
            recompiled,
            checks,
            unproven,
        })
    };
    let holds = |round: &Checked| {
        model
            .trees
            .iter()
            .filter(|t| t.omitted.is_none())
            .all(|t| no_worse(round.standing(t.id, false), base.standing(t.id, false)))
    };
    plan.keep_pads.extend(&tried);
    let Some(round) = build(plan, cache).filter(|r| holds(r)) else {
        plan.keep_pads = base_pads;
        return base;
    };
    let kept: BTreeSet<u16> = tried
        .iter()
        .copied()
        .filter(|&id| round.standing(id, false).0 == 2)
        .collect();
    if kept == tried {
        return round;
    }
    plan.keep_pads = base_pads.union(&kept).copied().collect();
    if kept.is_empty() {
        return base;
    }
    match build(plan, cache)
        .filter(|r| holds(r) && kept.iter().all(|&id| r.standing(id, false).0 == 2))
    {
        Some(round) => round,
        None => {
            plan.keep_pads = base_pads;
            base
        }
    }
}

/// Strict mode, once the idioms are given back: each `Equivalent` tree whose only byte
/// difference [`Plan::pin_dead_false`] finds to be the error branch of nodes that never
/// branch false (a Random Number draw, which takes no `?`) takes `dead_false = error`, when
/// that makes it `Identical`. Run here rather than in the ladder: a tree pinned while a step
/// has it lowered would keep the lowered text, since giving its idioms back would cost the
/// pin's identity.
///
/// One build pins every such tree. A tree that comes out identical keeps its pin. When only
/// some do (or another tree is worse than at `base`), one more build checks those alone. If
/// any tree is worse than at `base` in that build, `base` stands.
pub(super) fn dead_false_for_identity(
    model: &Model,
    plan: &mut Plan,
    cache: &mut TreeCheckCache,
    base: Checked,
) -> Checked {
    if model.behavioral {
        return base;
    }
    let base_pins = plan.pins.clone();
    let tried: BTreeSet<u16> = base
        .checks
        .iter()
        .filter(|(_, c)| matches!(c, TreeCheck::Equivalent))
        .map(|(&id, _)| id)
        .filter(|&id| plan.pin_dead_false(model, id, &base.generated, &base.recompiled))
        .collect();
    if tried.is_empty() {
        return base;
    }
    let build = |plan: &Plan, cache: &mut TreeCheckCache| {
        let generated = model.generate(plan);
        let recompiled = model.compile(&generated.text).ok()?;
        let (checks, unproven) = model.check_all(&recompiled, cache);
        Some(Checked {
            generated,
            recompiled,
            checks,
            unproven,
        })
    };
    let holds = |round: &Checked| {
        model
            .trees
            .iter()
            .filter(|t| t.omitted.is_none())
            .all(|t| no_worse(round.standing(t.id, false), base.standing(t.id, false)))
    };
    let Some(round) = build(plan, cache) else {
        plan.pins = base_pins;
        return base;
    };
    let kept: BTreeSet<u16> = tried
        .iter()
        .copied()
        .filter(|&id| round.standing(id, false).0 == 2)
        .collect();
    if kept == tried && holds(&round) {
        return round;
    }
    // A pin that did not make its tree identical goes back to what `base` had, and the
    // rest are built again.
    for id in tried.difference(&kept) {
        match base_pins.get(id) {
            Some(v) => {
                plan.pins.insert(*id, v.clone());
            }
            None => {
                plan.pins.remove(id);
            }
        }
    }
    if kept.is_empty() {
        return base;
    }
    match build(plan, cache)
        .filter(|r| holds(r) && kept.iter().all(|&id| r.standing(id, false).0 == 2))
    {
        Some(round) => round,
        None => {
            plan.pins = base_pins;
            base
        }
    }
}

/// Behavioral mode, once the lift converges: from now on a statement leaves its `padN:`
/// bytes out only if it did in `round` ([`Plan::settled_pads`]). The text stays the same.
/// A statement spelled later ([`restore_idioms`], or [`read_locals_in_place`] naming the
/// locals a `push_interaction` reads) keeps its bytes. Without them, the build is not the
/// bytes [`read_locals_in_place`] requires. A tree proven by its bytes
/// ([`without_unused_operands`] does not ignore pads) may also be proven no longer, and the
/// stage would give the spelling up. The trees that did leave bytes out are
/// [`pads_for_identity`]'s.
pub(super) fn settle_pads(model: &Model, plan: &mut Plan, round: &Checked) {
    if model.behavioral {
        plan.settled_pads = Some(round.generated.pads_omitted.clone());
    }
}

/// Puts back what try `t` changed in `plan`.
fn undo_try(plan: &mut Plan, t: RestoreTry) {
    let entry = plan.restored.entry(t.tree).or_default();
    for (s, before) in t.before {
        match before {
            Some(d) => entry.insert(s, d),
            None => entry.remove(&s),
        };
    }
    // An empty map would make the plan's fingerprint differ from one that never had it.
    if entry.is_empty() {
        plan.restored.remove(&t.tree);
    }
    match t.locals {
        Some(n) => plan.locals.insert(t.tree, n),
        None => plan.locals.remove(&t.tree),
    };
}

/// `stmts` in two halves (one part when it holds a single statement).
pub(super) fn halves(stmts: &[usize]) -> Vec<Vec<usize>> {
    if stmts.len() < 2 {
        return vec![stmts.to_vec()];
    }
    let (a, b) = stmts.split_at(stmts.len() / 2);
    vec![a.to_vec(), b.to_vec()]
}

/// The next set of drops a single statement tries after `tried` broke its tree, toward the
/// tree's own `all`: wave 3, then wave 3 and temps, then wave 2, 3 and temps (each within
/// `all`, and short of it). `None` once it keeps the tree's.
pub(super) fn fewer_drops(all: u8, tried: u8) -> Option<u8> {
    let mut steps: Vec<u8> = Vec::new();
    for step in [
        DROP_WAVE3,
        DROP_WAVE3 | DROP_TEMPS,
        DROP_WAVE3 | DROP_WAVE2 | DROP_TEMPS,
    ] {
        let d = step & all;
        if d != 0 && d != all && !steps.contains(&d) {
            steps.push(d);
        }
    }
    match steps.iter().position(|&d| d == tried) {
        Some(i) => steps.get(i + 1).copied(),
        None if tried == 0 => steps.first().copied(),
        None => None,
    }
}

/// The converged lift `generated` (which built `recompiled`) with the statements that read
/// or write a local the tree leaves by number written as v2 code (`local[N]`) instead of
/// raw lines. It changes no node: `generated` is kept unless the whole object builds the
/// same bytes, so no verdict changes. The pins carry over to the trees' new text.
///
/// Two stages, each with its own [`LOCAL_READ_BUILDS`] builds:
///
/// 1. Reads only. A tree whose nodes come out different keeps its reads raw
///    ([`Plan::raw_local_reads`]).
/// 2. Writes too ([`Plan::local_writes`]), on top of the first stage's result. A blamed
///    tree that wrote a local keeps its writes raw ([`Plan::raw_local_writes`]); its reads
///    get another try. When this stage does not build the same bytes within its builds,
///    the first stage's result stands, so writes never cost a tree its reads.
pub(super) fn read_locals_in_place(
    model: &Model,
    plan: &mut Plan,
    generated: Generated,
    recompiled: &RecompiledFile,
) -> Generated {
    plan.local_reads = Some(&generated.pinned | &generated.layout_kept);
    plan.local_writes = false;
    // Stage 2 starts from stage 1's blame: a tree whose reads stayed raw keeps them raw.
    let base = locals_in_place_stage(model, plan, recompiled).unwrap_or(generated);
    plan.local_writes = true;
    let writes = locals_in_place_stage(model, plan, recompiled);
    plan.local_writes = false;
    plan.local_reads = None;
    // Every tree stage 1 wrote in place must still be: stage 2 only adds writes.
    match writes {
        Some(trial) if trial.local_reads.is_superset(&base.local_reads) => trial,
        _ => base,
    }
}

/// One stage of [`read_locals_in_place`]: the lift with the locals `plan` allows written in
/// place, when the whole object builds `recompiled`'s bytes within [`LOCAL_READ_BUILDS`]
/// builds; `None` otherwise (or when no statement is written in place).
fn locals_in_place_stage(
    model: &Model,
    plan: &mut Plan,
    recompiled: &RecompiledFile,
) -> Option<Generated> {
    let same_nodes = |a: Option<&BhavChunk>, b: Option<&BhavChunk>| match (a, b) {
        (Some(a), Some(b)) => {
            (a.args, a.locals, a.format, a.kind) == (b.args, b.locals, b.format, b.kind)
                && a.instructions.len() == b.instructions.len()
                && a.instructions.iter().zip(&b.instructions).all(|(a, b)| {
                    (a.opcode, a.on_true, a.on_false, a.operands)
                        == (b.opcode, b.on_true, b.on_false, b.operands)
                })
        }
        _ => false,
    };
    for _ in 0..LOCAL_READ_BUILDS {
        let trial = model.generate(plan);
        // In stage 2, a text with no write in place is stage 1's.
        if trial.local_reads.is_empty() || (plan.local_writes && trial.local_writes.is_empty()) {
            return None;
        }
        let blamed: BTreeSet<u16> = match model.compile(&trial.text) {
            Ok(built) if built.iff_bytes == recompiled.iff_bytes => return Some(trial),
            Ok(built) => trial
                .local_reads
                .iter()
                .copied()
                .filter(|id| !same_nodes(built.trees.get(id), recompiled.trees.get(id)))
                .collect(),
            Err(Failure::V2 {
                line: Some(line), ..
            }) => trial
                .tree_at_line(line.saturating_sub(1))
                .into_iter()
                .collect(),
            Err(Failure::Air { tree: Some(id), .. }) => BTreeSet::from([id]),
            Err(_) => BTreeSet::new(),
        };
        // Only a tree that read or wrote a local in place is blamed; anything else keeps
        // the converged text. A blamed tree that wrote one keeps its writes raw from the
        // next build on (its reads get another try); one that only read keeps its reads raw.
        if blamed.is_empty() || !blamed.iter().all(|id| trial.local_reads.contains(id)) {
            return None;
        }
        let before = plan.raw_local_reads.len() + plan.raw_local_writes.len();
        for id in blamed {
            if !(trial.local_writes.contains(&id) && plan.raw_local_writes.insert(id)) {
                plan.raw_local_reads.insert(id);
            }
        }
        if plan.raw_local_reads.len() + plan.raw_local_writes.len() == before {
            return None;
        }
    }
    None
}

/// Applies the structured [`sims_antics_lint::LintFix`]es attached to `diags` without
/// reformatting. Returns `None` when no non-overlapping fix applies or an edit is invalid.
pub(super) fn apply_lint_fixes(
    text: &str,
    diags: &[sims_antics_lint::LintDiagnostic],
) -> Option<String> {
    let fixes: Vec<&sims_antics_lint::LintFix> =
        diags.iter().filter_map(|d| d.fix.as_ref()).collect();
    if fixes.is_empty() {
        return None;
    }
    let selected = sims_antics_lint::select_non_overlapping_fixes(&fixes);
    if selected.is_empty() {
        return None;
    }
    sims_antics_lint::apply_fix_plan_raw(text, &selected)
        .ok()
        .map(|p| p.source)
}

/// `text` with an `allow(untyped_engine_field)` line above each line holding a cell of
/// `left` (whose typed name builds other nodes that are not proven the same).
pub(super) fn allow_engine_fields(text: &str, left: &[sims_antics_lint::LintDiagnostic]) -> String {
    let mut by_line: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
    for d in left {
        let Some(typed) = d.suggestion.as_deref() else {
            continue;
        };
        let names = by_line.entry(d.line).or_default();
        if !names.contains(&typed) {
            names.push(typed);
        }
    }
    let mut out = String::with_capacity(text.len());
    for (n, l) in text.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        if let Some(names) = by_line.get(&(n + 1)) {
            let indent = &l[..l.len() - l.trim_start().len()];
            let names: Vec<String> = names.iter().map(|t| format!("`{t}`")).collect();
            out.push_str(&format!(
                "{indent}// antics-lint: allow(untyped_engine_field): {} builds other nodes, not proven the same here\n",
                names.join(", ")
            ));
        }
        out.push_str(l);
    }
    out
}

/// The fixes `ok` accepts, found by halving: a set `ok` refuses is split until each part is
/// accepted or is one fix (which is dropped).
pub(super) fn keep_fixes<T: Clone>(fixes: &[T], ok: &dyn Fn(&[T]) -> bool) -> Vec<T> {
    if fixes.is_empty() || ok(fixes) {
        return fixes.to_vec();
    }
    if fixes.len() == 1 {
        return Vec::new();
    }
    let (a, b) = fixes.split_at(fixes.len() / 2);
    let mut kept = keep_fixes(a, ok);
    kept.extend(keep_fixes(b, ok));
    kept
}

/// The largest run of `fixes` found to pass `ok` together: each part joins what is kept only
/// if `ok` holds for both, and a part that does not is split in halves. At most `budget`
/// calls of `ok`.
pub(super) fn keep_joint<T: Clone>(
    fixes: &[T],
    ok: &dyn Fn(&[T]) -> bool,
    budget: usize,
) -> Vec<T> {
    let mut budget = budget;
    keep_joint_onto(Vec::new(), fixes, ok, &mut budget)
}

/// [`keep_joint`] after the fixes `kept` (each trial builds them too), spending from
/// `budget` and leaving what it does not use.
pub(super) fn keep_joint_onto<T: Clone>(
    mut kept: Vec<T>,
    fixes: &[T],
    ok: &dyn Fn(&[T]) -> bool,
    budget: &mut usize,
) -> Vec<T> {
    fn go<T: Clone>(kept: &mut Vec<T>, part: &[T], ok: &dyn Fn(&[T]) -> bool, budget: &mut usize) {
        if part.is_empty() || *budget == 0 {
            return;
        }
        *budget -= 1;
        let mut trial = kept.clone();
        trial.extend_from_slice(part);
        if ok(&trial) {
            *kept = trial;
            return;
        }
        if part.len() > 1 {
            let (a, b) = part.split_at(part.len() / 2);
            go(kept, a, ok, budget);
            go(kept, b, ok, budget);
        }
    }
    go(&mut kept, fixes, ok, budget);
    kept
}

/// Like [`keep_joint`], returning `(kept, rejected_singletons)`: only candidates that failed
/// an individual 1-element trial on their own (with no prior kept edits in the combination)
/// are recorded in `rejected_singletons`, leaving budget-deferred candidates and combination
/// failures unrejected so a later pass can retry them against the updated baseline.
pub(super) fn keep_joint_tracked<T: Clone>(
    fixes: &[T],
    ok: &dyn Fn(&[T]) -> bool,
    budget: usize,
) -> (Vec<T>, Vec<T>) {
    fn go<T: Clone>(
        kept: &mut Vec<T>,
        rejected: &mut Vec<T>,
        part: &[T],
        ok: &dyn Fn(&[T]) -> bool,
        budget: &mut usize,
    ) {
        if part.is_empty() || *budget == 0 {
            return;
        }
        *budget -= 1;
        let mut trial = kept.clone();
        trial.extend_from_slice(part);
        if ok(&trial) {
            *kept = trial;
            return;
        }
        if part.len() == 1 {
            if kept.is_empty() {
                rejected.push(part[0].clone());
            }
        } else {
            let (a, b) = part.split_at(part.len() / 2);
            go(kept, rejected, a, ok, budget);
            go(kept, rejected, b, ok, budget);
        }
    }
    let mut kept = Vec::new();
    let mut rejected = Vec::new();
    let mut budget = budget;
    go(&mut kept, &mut rejected, fixes, ok, &mut budget);
    (kept, rejected)
}
