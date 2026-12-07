//! The `check_iff_equivalent` entry point and the domain calls it checks.

use super::*;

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
    let live_out = opts.live.behavioral.then(|| {
        let a = live_out_analysis(
            &iff_a,
            &trees_a,
            &arities_a,
            &lib_effects,
            &opts.library_private_callers,
            opts.my_attribute_count,
        );
        let b = live_out_analysis(
            &iff_b,
            &trees_b,
            &arities_b,
            &lib_effects,
            &opts.library_private_callers,
            opts.my_attribute_count,
        );
        let mut merged = BTreeMap::new();
        for &id in trees_a.keys().chain(trees_b.keys()) {
            let ma = a.masks.get(&id).copied().unwrap_or(0xFF);
            let mb = b.masks.get(&id).copied().unwrap_or(0xFF);
            merged.insert(id, (ma | mb) & opts.live.live_out_temps);
        }
        // A private helper: a tree neither file lets any VM path enter but by a call
        // from another of its private trees ([`super::live_out::LiveOutAnalysis`]).
        let helpers: BTreeSet<u16> = match (&a.roots, &b.roots) {
            (Some(ra), Some(rb)) => trees_a
                .keys()
                .chain(trees_b.keys())
                .copied()
                .filter(|&id| runs_from_own_file(id) && !ra.contains(&id) && !rb.contains(&id))
                .collect(),
            _ => BTreeSet::new(),
        };
        (merged, helpers)
    });
    let live_out_by_tree: Option<BTreeMap<u16, u8>> =
        live_out.as_ref().map(|(masks, _)| masks.clone());
    let private_helpers: BTreeSet<u16> = live_out.map(|(_, helpers)| helpers).unwrap_or_default();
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
        never_false_callees: opts.live.behavioral.then(|| never_false_trees(trees)),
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
            if private_helpers.contains(&id) {
                o.live.exit_last_result_dead = true;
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
    for &(ca, cb) in &to_check {
        if private_helpers.contains(&ca.id) && iff_a.data(ca) != iff_b.data(cb) {
            report.assumptions.push(format!(
                "BHAV #{} is a private helper: its last branch result at a normal return is \
                 not compared; assumes no external RunTreeByName (another object's or a \
                 library's string table naming it while this object is the stack object) \
                 runs it as an object use, that a saved queued action names an action of \
                 this file's interaction table (Idle For Input pushes the saved tree, \
                 idle.rs:176), and that a person's object uses match its frames (a faulted \
                 init-visitor tree's frames are dropped without its uses, create.rs:548, \
                 until the scheduler resets the visitor)",
                ca.id
            ));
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
