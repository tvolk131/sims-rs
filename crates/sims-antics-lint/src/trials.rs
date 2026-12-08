//! Fix trials: pending fixes, budgets, verification, same-bytes checks and unwrap proofs.

use super::*;

// ---------------------------------------------------------------------------------------
// Rewrites checked by building them
// ---------------------------------------------------------------------------------------

/// A finding that stands only if its rewrite builds the file to the same bytes.
#[derive(Debug, Clone)]
pub(super) struct Pending {
    pub(super) diag: LintDiagnostic,
    pub(super) fixes: Vec<TextEdit>,
    /// A `use` line the rewrite needs, inserted at the top of the file.
    pub(super) import: Option<String>,
    /// The statement it is in: two findings of one statement are built apart, so a rewrite
    /// that builds only with another (two cells compared, typed alike only together) does
    /// not stand.
    pub(super) stmt: Option<Span>,
    /// The body it is in (a count of linted bodies).
    pub(super) body: usize,
    /// Its statement binds names (`let`, `match`, `for`) whose types its rewrite may change:
    /// it is built apart from every other `untyped_engine_field` finding of its body.
    pub(super) flows: bool,
    /// It restates a typed spelling in a nicer form (a Sim's dot names, a flag method):
    /// builds go to the other findings first, so these never crowd one out of the budget.
    pub(super) secondary: bool,
}

/// The most builds one file's pending findings may take: its `untyped_engine_field`
/// findings, and its other findings, each get this many.
const TRIAL_BUDGET: usize = 48;

/// The most builds one file's `untyped_engine_field` findings may take to build together.
const JOINT_BUDGET: usize = 16;

/// What a `x.data[N]` root is, for the typed names its cells have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Root {
    /// `self` in a body where it is an object.
    Object,
    /// A name of the running Sim.
    Sim,
    /// `stack_obj`, or a local holding an object handle.
    Handle,
}

/// The pending findings whose rewrite builds `input` to the bytes of `original`. A group of
/// findings is built with all their rewrites; a group that fails is split in halves until
/// each finding stands or falls alone, within [`TRIAL_BUDGET`] builds.
/// The findings of `pending` that stand, and those the budget left untried (they may
/// stand: an `allow` of them is not stale).
pub(super) fn verified(
    input: &LintInput,
    original: &[sims_antics::compile::CompiledObject],
    pending: Vec<Pending>,
    reported: &[LintDiagnostic],
    inc_base: Option<&sims_antics::v2::lower::IncrementalV2Base>,
) -> (Vec<LintDiagnostic>, Vec<LintDiagnostic>) {
    if pending.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let Some(builds_same) = same_bytes(input, original, inc_base) else {
        return (Vec::new(), Vec::new());
    };
    // `untyped_engine_field` findings (which the lift applies) have their own builds, so other
    // rules' refusals, halved one by one, cannot leave one untried.
    let mut budget = TRIAL_BUDGET;
    let mut field_budget = TRIAL_BUDGET;
    let mut joint_budget = JOINT_BUDGET;
    let mut stands = Vec::new();
    let mut accepted_groups: Vec<Vec<usize>> = Vec::new();
    // A group builds its findings together, so two that might build only together go in
    // separate groups:
    // - findings of one statement;
    // - findings whose fixes overlap (a `refresh` constant and the call's method form);
    // - two `untyped_engine_field` findings of one body when either is in a statement that
    //   binds names: the binding takes the typed word's type on to other statements;
    // - an `untyped_engine_field` finding and another rule's, which take separate budgets.
    // Rewrites of other statements, and of other bodies, do not meet: each group member
    // then stands or falls as it would alone.
    // Secondary findings go in groups of their own, built after every other group (and its
    // halves), so they never take a build another finding needs.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let field = |p: &Pending| p.diag.rule == UNTYPED_ENGINE_FIELD;
    let order = (0..pending.len())
        .filter(|&i| !pending[i].secondary)
        .chain((0..pending.len()).filter(|&i| pending[i].secondary));
    for i in order {
        let p = &pending[i];
        let clashes = |g: &Vec<usize>| {
            g.iter().any(|&j| {
                let q = &pending[j];
                (q.stmt.is_some() && q.stmt == p.stmt)
                    || field(p) != field(q)
                    || (field(p) && field(q) && p.body == q.body && (p.flows || q.flows))
                    || q.fixes
                        .iter()
                        .any(|a| p.fixes.iter().any(|b| a.start < b.end && b.start < a.end))
            })
        };
        match groups
            .iter_mut()
            .find(|g| !clashes(g) && pending[g[0]].secondary == p.secondary)
        {
            Some(g) => g.push(i),
            None => groups.push(vec![i]),
        }
    }
    groups.reverse();
    let mut untried: Vec<usize> = Vec::new();
    while let Some(group) = groups.pop() {
        let budget = if field(&pending[group[0]]) {
            &mut field_budget
        } else {
            &mut budget
        };
        if *budget == 0 {
            untried.extend(group);
            continue;
        }
        *budget -= 1;
        let rewritten = apply_fixes(&input.source, group.iter().map(|&i| &pending[i]));
        if rewritten.is_some_and(|s| builds_same(&s)) {
            stands.extend(&group);
            accepted_groups.push(group);
        } else if group.len() > 1 {
            let (a, b) = group.split_at(group.len() / 2);
            groups.push(b.to_vec());
            groups.push(a.to_vec());
        }
    }
    // The lift applies every `untyped_engine_field` suggestion at once, so those must also build
    // together: two typed words of one statement may not compare (`flags2 == buy_flags`).
    // The static table's suggestions (`self.id`, ...) are always applied, as the lift applies
    // them. Each half joins only if it builds with everything kept so far; what the budget does
    // not reach is dropped.
    let statics = lift_fixes(reported);
    stands.sort_unstable();
    let (fields, mut kept): (Vec<usize>, Vec<usize>) = stands
        .into_iter()
        .partition(|&i: &usize| pending[i].diag.rule == UNTYPED_ENGINE_FIELD);
    // The other findings join first; the secondary ones (a Sim's dot names) then join only
    // what those kept, so they never crowd one out.
    let (secondary, fields): (Vec<usize>, Vec<usize>) =
        fields.into_iter().partition(|&i| pending[i].secondary);
    let mut joint: Vec<usize> = Vec::new();
    let mut todo = vec![secondary, fields];
    let mut first = true;
    while let Some(part) = todo.pop() {
        if part.is_empty() {
            continue;
        }
        // One passing group already built them all together.
        let tested = first && statics.is_empty() && groups_built_whole(&part, &accepted_groups);
        first = false;
        if tested {
            joint.extend(part);
            continue;
        }
        if joint_budget == 0 {
            untried.extend(part);
            continue;
        }
        joint_budget -= 1;
        let all = joint
            .iter()
            .chain(&part)
            .map(|&i| &pending[i])
            .chain(&statics);
        if apply_fixes(&input.source, all).is_some_and(|s| builds_same(&s)) {
            joint.extend(part);
        } else if part.len() > 1 {
            let (a, b) = part.split_at(part.len() / 2);
            todo.push(b.to_vec());
            todo.push(a.to_vec());
        }
    }
    kept.extend(joint);
    kept.sort_unstable();
    // A verified outer `collapsible_if` covers every inner `if` in its contiguous chain (whose
    // header starts strictly inside the outer header fix). Filtering descendants after
    // `same_bytes` ensures a rejected outer proposal (e.g. `if true { ... }`) never hides valid
    // inner collapses.
    let kept_if_headers: Vec<(usize, usize)> = kept
        .iter()
        .filter_map(|&i| {
            let p = &pending[i];
            (p.diag.rule == COLLAPSIBLE_IF)
                .then(|| p.fixes.first().map(|f| (f.start, f.end)))
                .flatten()
        })
        .collect();
    if !kept_if_headers.is_empty() {
        kept.retain(|&i| {
            let p = &pending[i];
            if p.diag.rule != COLLAPSIBLE_IF {
                return true;
            }
            let Some(f) = p.fixes.first() else {
                return true;
            };
            !kept_if_headers
                .iter()
                .any(|&(start, end)| start < f.start && f.start < end)
        });
    }
    untried.sort_unstable();
    let diags = |list: Vec<usize>| list.into_iter().map(|i| pending[i].diag.clone()).collect();
    (diags(kept), diags(untried))
}

/// Whether a rewritten `source` builds the bytes of `original`, as `input` is built: a pack
/// file against its pack, under its file name, as `expand_for_lint` does. `None` when the
/// pack does not load.
pub(super) fn same_bytes<'a>(
    input: &'a LintInput,
    original: &'a [sims_antics::compile::CompiledObject],
    inc_base: Option<&'a sims_antics::v2::lower::IncrementalV2Base>,
) -> Option<impl Fn(&str) -> bool + 'a> {
    let pack = match pack_config(input) {
        Some(config) => Some(config.ok()?),
        None => None,
    };
    // A file with `#[test] fn`s (v3.2 Wave 6E-1): the production build leaves them out, so a
    // rewrite of a test body would always build the same bytes. Its test build must too.
    let tests = TestState::of(input, pack.as_ref(), &input.source)?;
    Some(move |source: &str| {
        if !sims_antics::v2::take_trial_build() {
            return false;
        }
        if !tests.admits(input, pack.as_ref(), source, true) {
            return false;
        }
        if pack.is_none()
            && let Some(base) = inc_base
            && original.len() == 1
            && base.base_iff_bytes() == original[0].iff_bytes.as_slice()
        {
            match base.try_compile(source, true) {
                sims_antics::v2::lower::IncrementalOutcome::SameAsBase => return true,
                sims_antics::v2::lower::IncrementalOutcome::DifferentBytes
                | sims_antics::v2::lower::IncrementalOutcome::V2Err { .. }
                | sims_antics::v2::lower::IncrementalOutcome::AirErr { .. } => return false,
                sims_antics::v2::lower::IncrementalOutcome::Recompiled { .. } => unreachable!(),
                sims_antics::v2::lower::IncrementalOutcome::Fallback => {}
            }
        }
        let lowered = match &pack {
            Some((label, config)) => sims_antics::v2::resolve_v2_source(label, source, config)
                .and_then(|r| sims_antics::v2::lower_resolved_module(&r)),
            None => sims_antics::v2::expand_v2_source_to_objects(
                &input.name,
                source,
                &sims_antics::v2::PackResolverConfig::default(),
            ),
        };
        let Ok(objects) = lowered else {
            return false;
        };
        objects.len() == original.len()
            && objects
                .into_iter()
                .zip(original)
                .enumerate()
                .all(|(i, (e, o))| {
                    if i > 0 && !sims_antics::v2::take_trial_build() {
                        return false;
                    }
                    sims_antics::v2::compile_expanded_v2_object_for_check(e)
                        .is_ok_and(|c| c.iff_bytes == o.iff_bytes)
                })
    })
}

/// What a rewrite must keep of a file's `#[test] fn`s (v3.2 Wave 6E-1), which its production
/// build leaves out.
pub(super) struct TestState {
    /// Each test's owner, name, `#[should_panic]`, `-> bool` and `sim`, in source order: a
    /// rewrite keeps every test and how the runner reads it.
    signature: Vec<(Option<String>, String, bool, bool, bool)>,
    build: TestBuild,
}

enum TestBuild {
    /// The file has no test.
    None,
    /// The test build's bytes.
    Built(Vec<u8>),
    /// The test build fails, so a rewrite cannot be checked against it: it must leave every
    /// test's tokens as they are (spans aside).
    Fails(Vec<Vec<TokenKind>>),
}

impl TestState {
    /// The tests of `source`, built as `input` is; `None` when `source` does not parse.
    pub(super) fn of(
        input: &LintInput,
        pack: Option<&(String, sims_antics::v2::PackResolverConfig)>,
        source: &str,
    ) -> Option<Self> {
        let file = parse_v2_file(source).ok()?;
        let signature = test_signature(&file);
        let build = if file.tests.is_empty() {
            TestBuild::None
        } else {
            match test_build(input, pack, source) {
                Some(bytes) => TestBuild::Built(bytes),
                None => TestBuild::Fails(test_tokens(&file, source)?),
            }
        };
        Some(Self { signature, build })
    }

    /// Whether the rewritten `source` keeps the tests: the same tests, a test build that still
    /// builds (to the same bytes when `same_bytes`), or, where the test build failed, the
    /// tests' tokens untouched.
    pub(super) fn admits(
        &self,
        input: &LintInput,
        pack: Option<&(String, sims_antics::v2::PackResolverConfig)>,
        source: &str,
        same_bytes: bool,
    ) -> bool {
        if matches!(self.build, TestBuild::None) && !may_hold_test(source) {
            return true;
        }
        let Ok(file) = parse_v2_file(source) else {
            return false;
        };
        if test_signature(&file) != self.signature {
            return false;
        }
        match &self.build {
            TestBuild::None => true,
            TestBuild::Built(expected) => test_build(input, pack, source)
                .is_some_and(|bytes| !same_bytes || &bytes == expected),
            TestBuild::Fails(tokens) => test_tokens(&file, source).as_ref() == Some(tokens),
        }
    }
}

/// Whether `source` may declare a test: it spells `test` (a cheap screen before parsing).
fn may_hold_test(source: &str) -> bool {
    source.contains("test")
}

fn test_signature(file: &V2File) -> Vec<(Option<String>, String, bool, bool, bool)> {
    file.tests
        .iter()
        .map(|t| {
            (
                t.owner.clone(),
                t.name().to_owned(),
                t.should_panic,
                t.returns_bool(),
                t.needs_sim(),
            )
        })
        .collect()
}

/// Each test's tokens, from its first attribute's `#` to its body's `}`, without spans.
fn test_tokens(file: &V2File, source: &str) -> Option<Vec<Vec<TokenKind>>> {
    let toks = tokenize(source).ok()?;
    file.tests
        .iter()
        .map(|t| {
            let at = |span: Span| toks.iter().position(|k| k.span == span);
            // Back from the `#[test]` attribute over every attribute before it.
            let mut start = at(t.span)?;
            while start > 0
                && toks[start - 1].kind != TokenKind::RBrace
                && toks[start - 1].kind != TokenKind::Semicolon
                && toks[start - 1].kind != TokenKind::LBrace
            {
                start -= 1;
            }
            let fn_at = at(t.tree.span)?;
            let open = fn_at
                + toks[fn_at..]
                    .iter()
                    .position(|k| k.kind == TokenKind::LBrace)?;
            let close =
                super::syntax::group_close(&toks, open, &TokenKind::LBrace, &TokenKind::RBrace)?;
            Some(toks[start..=close].iter().map(|k| k.kind.clone()).collect())
        })
        .collect()
}

/// The bytes of `source`'s test build ([`sims_antics::v2::compile_v2_source_with_tests`]),
/// built as `input` is, or `None` when it fails.
fn test_build(
    input: &LintInput,
    pack: Option<&(String, sims_antics::v2::PackResolverConfig)>,
    source: &str,
) -> Option<Vec<u8>> {
    let built = match pack {
        Some((label, config)) => {
            sims_antics::v2::compile_v2_source_with_tests(label, source, config)
        }
        None => sims_antics::v2::compile_v2_source_with_tests(
            &input.name,
            source,
            &sims_antics::v2::PackResolverConfig::default(),
        ),
    };
    built.ok().map(|t| t.object.iff_bytes)
}

/// For a pack file, the label it is built under (its file name) and its pack's resolver
/// config, as `check` reads them, with the same path checks (`check_v2_file`); `None` for a
/// file built on its own. The file is never read here: the lint builds `input.source`, the
/// text it read once, so a file that changes (or stops decoding) on disk mid-lint keeps its
/// byte-checked findings.
pub(super) fn pack_config(
    input: &LintInput,
) -> Option<Result<(String, sims_antics::v2::PackResolverConfig)>> {
    let (Some(path), Some(pack)) = (&input.path, &input.pack_dir) else {
        return None;
    };
    Some(
        sims_antics::v2::loader::check_v2_file(path, Some(pack)).map(|checked| {
            let config = checked.config;
            let label = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("<input.antics>")
                .to_owned();
            (label, config)
        }),
    )
}

/// An unused label's block to unwrap: `fixes` drop `'label: {` and its `}`.
#[derive(Debug, Clone)]
pub(super) struct UnwrapTrial {
    /// The label's position (the finding's).
    pub(super) at: Span,
    pub(super) label: String,
    /// The block declares names (`let`, `const`) whose scope it ends.
    pub(super) declares: bool,
    pub(super) fixes: Vec<TextEdit>,
}

/// How many [`UnwrapTrial`]s a file builds.
const UNWRAP_BUDGET: usize = 8;

/// The `unused_label` help for a block that drops no guard, until its unwrapping is built.
pub(super) fn unwrap_unproven_help(label: &str, declares: bool) -> String {
    let why = if declares {
        "the block ends the scope of what it declares (`let`, `const`), and unwrapping it"
    } else {
        "unwrapping the block"
    };
    format!(
        "{why} (dropping `'{label}: {{` and its `}}`; v2 has no unlabelled block) did not build the same bytes, or was not tried: keep it and allow this lint"
    )
}

/// Each [`UnwrapTrial`] (up to [`UNWRAP_BUDGET`]; the caller leaves out those an `allow`
/// hides) whose unwrapped file builds the bytes of `original`: its `unused_label` finding's
/// help proposes unwrapping the block.
pub(super) fn unwrap_proofs(
    input: &LintInput,
    original: &[sims_antics::compile::CompiledObject],
    trials: &[UnwrapTrial],
    diags: &mut [LintDiagnostic],
    inc_base: Option<&sims_antics::v2::lower::IncrementalV2Base>,
) {
    if trials.is_empty() {
        return;
    }
    let Some(builds_same) = same_bytes(input, original, inc_base) else {
        return;
    };
    for t in trials.iter().take(UNWRAP_BUDGET) {
        let p = Pending {
            diag: LintDiagnostic {
                rule: UNUSED_LABEL,
                severity: Severity::Warning,
                file: String::new(),
                line: 0,
                column: 0,
                message: String::new(),
                help: None,
                suggestion: None,
                note: None,
                fix: None,
            },
            fixes: t.fixes.clone(),
            import: None,
            stmt: None,
            body: 0,
            flows: false,
            secondary: false,
        };
        if !apply_fixes(&input.source, std::iter::once(&p)).is_some_and(|s| builds_same(&s)) {
            continue;
        }
        let label = &t.label;
        for d in diags
            .iter_mut()
            .filter(|d| d.rule == UNUSED_LABEL && (d.line, d.column) == (t.at.line, t.at.column))
        {
            let names = if t.declares {
                ", and what it declares stays in scope after it"
            } else {
                ""
            };
            d.help = Some(format!(
                "unwrap the block: drop `'{label}: {{` and its closing `}}` (v2 has no unlabelled block); the file builds the same bytes without them{names}"
            ));
            d.fix = Some(LintFix {
                edits: t.fixes.clone(),
                imports: Vec::new(),
                applicability: Applicability::MachineApplicable,
            });
        }
    }
}

/// A `manual_raw_has_builtin` finding whose raw block every line of which has an exact v2
/// statement, in a `#[bhav] fn` or lifecycle tree without `keep_layout`. A raw block that
/// keeps the tree's layout (`raw_block_is_layout_free` is false for it) keeps the backend pass
/// off the whole tree, and its native form does not: that form may then build other bytes
/// (or not build, when the tree's `node_order` counts the kept nodes). `keep_layout` in the
/// tree's header keeps the pass off as such a block does when it ends the body (#503).
#[derive(Debug, Clone)]
pub(super) struct LayoutTrial {
    /// The finding's position.
    pub(super) at: Span,
    /// The raw block, rewritten to its exact statements.
    pub(super) native: TextEdit,
    /// `keep_layout` added to the tree's header, when the tree takes one and has none yet.
    pub(super) pin: Option<TextEdit>,
    /// Where the help says the pin goes ([`PinSite::advice`]).
    pub(super) advice: String,
    /// For a block naming `local[N]`, the finding: it is reported only when the trial builds
    /// the same bytes ([`FileLinter::raw_local_form`]).
    pub(super) finding: Option<LintDiagnostic>,
    /// The object whose body the block is in (`None` for a module tree, which every object
    /// may build): see [`layout_pins`]'s joint rounds.
    pub(super) object: Option<String>,
}

/// Words a constant may be named but v2 reads as something else in an argument:
/// [`FileLinter::guid_const`] skips them.
pub(super) const GUID_NAME_RESERVED: &[&str] = &[
    "true",
    "false",
    "self",
    "me",
    "my",
    "sim",
    "world",
    "global",
    "local",
    "temp",
    "param",
    "stack",
    "stack_obj",
    "guid",
    "none",
    "some",
    "None",
    "Some",
    "if",
    "else",
    "match",
    "let",
    "const",
    "return",
    "loop",
    "while",
    "for",
    "in",
    "break",
    "continue",
    "raw",
    "fn",
    "tree",
];
