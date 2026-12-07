//! Layout pins and the joint application of lift fixes.

use super::*;

/// The most `keep_layout` trials one file may take of each kind (each takes up to two
/// builds): trials with their own finding (a block naming `local[N]`), and the others.
pub const LAYOUT_BUDGET: usize = 8;

/// The most joint rounds [`layout_pins`] builds (one build each) for the findings of blocks
/// naming `local[N]`, before (and apart from) [`LAYOUT_BUDGET`].
const JOINT_LAYOUT_ROUNDS: usize = 8;

/// `manual_raw_has_builtin` with `keep_layout`.
///
/// First (v2.7), the trials with their own finding (a block naming `local[N]`) in an
/// object's body are built in joint rounds, within [`JOINT_LAYOUT_ROUNDS`]: round `r`
/// rewrites the `r`-th such block (in source order) of each object, so no two rewrites of a
/// round are in one object. One object's trees are not built apart: lowering takes facts of
/// the whole object (how calls stage their arguments, which text a tree may read), so a
/// rewrite in one tree can change another's bytes. Objects lower apart, so when a round
/// builds the same bytes, each of its blocks does alone, and their findings stand (with no
/// pin). A round that builds other bytes proves nothing of any one block of it (but a lone
/// one, which then built other bytes alone): its blocks go on to the single trials. A module
/// tree, which any object may build, has no round.
///
/// Then the other trials, in source order, are built alone, and when that does not build the
/// same bytes, with the pin: within [`LAYOUT_BUDGET`] for those with their own finding, and
/// [`LAYOUT_BUDGET`] again for the others (whose finding is reported regardless, and gains
/// the pin's advice), so new candidates never take the budget the advice had. When only the
/// pinned form builds the same bytes, the help says so. A trial's own finding is added when
/// either form builds the same bytes.
///
/// The trial findings left untried (past the budget, or when the file's pack config does
/// not read): an `allow` of them is not stale.
pub(super) fn layout_pins(
    input: &LintInput,
    original: &[sims_antics::compile::CompiledObject],
    trials: &[LayoutTrial],
    diags: &mut Vec<LintDiagnostic>,
    inc_base: Option<&sims_antics::v2::lower::IncrementalV2Base>,
) -> Vec<LintDiagnostic> {
    let findings = || trials.iter().filter_map(|t| t.finding.clone()).collect();
    if trials.is_empty() {
        return Vec::new();
    }
    let Some(builds_same) = same_bytes(input, original, inc_base) else {
        return findings();
    };
    let builds = |fixes: Vec<TextEdit>| {
        let p = Pending {
            diag: LintDiagnostic {
                rule: MANUAL_RAW_HAS_BUILTIN,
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
            fixes,
            import: None,
            stmt: None,
            body: 0,
            flows: false,
            secondary: false,
        };
        apply_fixes(&input.source, std::iter::once(&p)).is_some_and(|s| builds_same(&s))
    };
    let mut rounds: Vec<Vec<usize>> = Vec::new();
    let mut taken: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, t) in trials.iter().enumerate() {
        let (Some(_), Some(object)) = (&t.finding, &t.object) else {
            continue;
        };
        let r = taken.entry(object.as_str()).or_insert(0);
        if *r == rounds.len() {
            rounds.push(Vec::new());
        }
        rounds[*r].push(i);
        *r += 1;
    }
    // Whether the trial's block built the same bytes in a round, and whether it built other
    // bytes alone (a round of one block).
    let mut stands = vec![false; trials.len()];
    let mut alone_failed = vec![false; trials.len()];
    for round in rounds.iter().take(JOINT_LAYOUT_ROUNDS) {
        if builds(round.iter().map(|&i| trials[i].native.clone()).collect()) {
            for &i in round {
                stands[i] = true;
            }
        } else if let [i] = round[..] {
            alone_failed[i] = true;
        }
    }
    diags.extend(
        trials
            .iter()
            .zip(&stands)
            .filter(|(_, s)| **s)
            .filter_map(|(t, _)| {
                let mut d = t.finding.clone()?;
                d.fix = Some(LintFix {
                    edits: vec![t.native.clone()],
                    imports: Vec::new(),
                    applicability: Applicability::MachineApplicable,
                });
                Some(d)
            }),
    );
    // The single trials' budgets: of the trials with their own finding, and of the others.
    let mut budgets = [LAYOUT_BUDGET, LAYOUT_BUDGET];
    let mut left = Vec::new();
    for (i, t) in trials.iter().enumerate() {
        // A lone block that built other bytes, with no pin to try, is settled.
        if stands[i] || (alone_failed[i] && t.pin.is_none()) {
            continue;
        }
        let budget = &mut budgets[usize::from(t.finding.is_none())];
        if *budget == 0 {
            left.extend(t.finding.clone());
            continue;
        }
        *budget -= 1;
        let (pinned, proven_edits) = if !alone_failed[i] && builds(vec![t.native.clone()]) {
            (false, vec![t.native.clone()])
        } else if let Some(pin) = &t.pin
            && builds(vec![t.native.clone(), pin.clone()])
        {
            (true, vec![t.native.clone(), pin.clone()])
        } else {
            continue;
        };
        let proven_fix = LintFix {
            edits: proven_edits,
            imports: Vec::new(),
            applicability: Applicability::MachineApplicable,
        };
        let advice = format!(
            ", and {}: this block keeps the tree's layout, and the native form builds the same \
             bytes only with the pin",
            t.advice
        );
        if let Some(finding) = &t.finding {
            let mut d = finding.clone();
            if pinned && let Some(help) = &mut d.help {
                help.push_str(&advice);
            }
            d.fix = Some(proven_fix);
            diags.push(d);
            continue;
        }
        let Some(d) = diags.iter_mut().find(|d| {
            d.rule == MANUAL_RAW_HAS_BUILTIN && (d.line, d.column) == (t.at.line, t.at.column)
        }) else {
            continue;
        };
        d.fix = Some(proven_fix);
        if pinned && let Some(help) = &mut d.help {
            help.push_str(&advice);
        }
    }
    left
}

/// The help's advice for a pin in a tree's `#[bhav(..)]`.
const BHAV_PIN_ADVICE: &str = "add `keep_layout` to the tree's `#[bhav(..)]`";
/// The help's advice for a pin in a lifecycle tree's `#[frame(..)]`.
const FRAME_PIN_ADVICE: &str = "add `keep_layout` to the tree's `#[frame(..)]`";
/// The help's advice for a lifecycle tree with no header attribute.
const NEW_FRAME_PIN_ADVICE: &str = "add `#[frame(keep_layout)]` to the tree";

/// The names of an object's lifecycle hooks inside `impl Object`, which take a header as
/// `#[frame(..)]` or `#[bhav(..)]`.
const LIFECYCLE_KEYWORDS: [&str; 5] = ["init", "run", "load", "reset", "cleanup"];

/// Where `keep_layout` goes in one tree's header ([`pin_sites`]).
#[derive(Debug, Clone, Copy)]
pub(super) struct PinSite {
    /// The token the pin is inserted at.
    pub(super) at: Span,
    /// The bytes past that token's start.
    pub(super) past: usize,
    /// The inserted text.
    pub(super) text: &'static str,
    /// What the help tells the user to add.
    pub(super) advice: &'static str,
}

/// Per tree keyword (keyed by its position), where `keep_layout` goes in the tree's header:
/// - a `#[bhav] fn` (its `fn` keyword): in its `#[bhav(..)]`;
/// - a lifecycle tree (`init`, `main`, `load`, `reset`, `cleanup`): in its `#[bhav(..)]`,
///   else its `#[frame(..)]`, else a new `#[frame(keep_layout)]` before the keyword.
///
/// `#[bhav]` / `#[frame]` take `(keep_layout)` after their name; `#[bhav(..)]` /
/// `#[frame(..)]` take `, keep_layout` before their `)` (`keep_layout` after a `(` or a
/// trailing comma). Other attributes (and `pub`, before `fn`) may stand between the attribute
/// and the keyword. The lint looks a tree up by its keyword's position, so an entry for a
/// token that is not a tree's keyword is never used.
/// The token index of each `}` by the index of the `{` it closes.
pub(super) fn brace_pairs(tokens: &[sims_antics::v2::lexer::Token]) -> BTreeMap<usize, usize> {
    let mut pairs = BTreeMap::new();
    let mut open = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        match t.kind {
            TokenKind::LBrace => open.push(i),
            TokenKind::RBrace => {
                if let Some(o) = open.pop() {
                    pairs.insert(o, i);
                }
            }
            _ => {}
        }
    }
    pairs
}

pub(super) fn pin_sites(
    tokens: &[sims_antics::v2::lexer::Token],
) -> BTreeMap<(usize, usize), PinSite> {
    let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
    let is_ident = |i: usize, name: &str| matches!(kind(i), Some(TokenKind::Ident(n)) if n == name);
    // One past the `]` closing the attribute that opens at `i` (`#[`), or `None`.
    let attr_end = |i: usize| {
        let mut depth = 0usize;
        for j in i..tokens.len() {
            match kind(j)? {
                TokenKind::HashBracket | TokenKind::LBracket => depth += 1,
                TokenKind::RBracket => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j + 1);
                    }
                }
                _ => {}
            }
        }
        None
    };
    // The pin inside the attribute `#[name]` / `#[name(..)]` opening at `i` and ending
    // before `end`, or `None` for another shape.
    let inside = |i: usize, end: usize, name: &str| match kind(i + 2) {
        Some(TokenKind::RBracket) => Some((tokens[i + 1].span, name.len(), "(keep_layout)")),
        // `#[name(..)]`: the `)` just before the closing `]`.
        Some(TokenKind::LParen) if matches!(kind(end - 2), Some(TokenKind::RParen)) => {
            let text = if matches!(kind(end - 3), Some(TokenKind::LParen | TokenKind::Comma)) {
                "keep_layout"
            } else {
                ", keep_layout"
            };
            Some((tokens[end - 2].span, 0, text))
        }
        _ => None,
    };
    let site = |(at, past, text): (Span, usize, &'static str), advice: &'static str| PinSite {
        at,
        past,
        text,
        advice,
    };
    let mut out = BTreeMap::new();
    let mut i = 0;
    while i < tokens.len() {
        // A run of attributes (none when `i` is not a `#[`), then the item's keyword.
        let (mut bhav, mut frame) = (None, None);
        let mut next = i;
        while matches!(kind(next), Some(TokenKind::HashBracket)) {
            let Some(end) = attr_end(next) else {
                return out;
            };
            if is_ident(next + 1, "bhav") {
                bhav = Some(inside(next, end, "bhav"));
            } else if is_ident(next + 1, "frame") {
                frame = Some(inside(next, end, "frame"));
            }
            next = end;
        }
        let at = |n: usize| (tokens[n].span.line, tokens[n].span.column);
        if is_ident(next, "pub") && is_ident(next + 1, "fn") {
            next += 1;
        }
        if is_ident(next, "fn") {
            if let Some(Some(pin)) = bhav {
                out.insert(at(next), site(pin, BHAV_PIN_ADVICE));
            } else if LIFECYCLE_KEYWORDS.iter().any(|k| is_ident(next + 1, k)) {
                let pin = match frame {
                    Some(pin) => pin.map(|p| site(p, FRAME_PIN_ADVICE)),
                    None => Some(site(
                        (tokens[next].span, 0, "#[frame(keep_layout)] "),
                        NEW_FRAME_PIN_ADVICE,
                    )),
                };
                if let Some(pin) = pin {
                    out.insert(at(next), pin);
                }
            }
        }
        i = next + 1;
    }
    out
}

/// Per line, each string literal's column and how many more bytes than characters it
/// holds (the lexer counts a string's characters, all else by bytes).
pub(super) fn wide_strings(
    tokens: &[sims_antics::v2::lexer::Token],
) -> BTreeMap<usize, Vec<(usize, usize)>> {
    let mut out: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for t in tokens {
        if let TokenKind::Str(s) = &t.kind {
            let extra = s.len() - s.chars().count();
            if extra > 0 {
                out.entry(t.span.line)
                    .or_default()
                    .push((t.span.column, extra));
            }
        }
    }
    out
}

/// The `untyped_engine_field` suggestions of `reported` as structured edits.
pub(super) fn lift_fixes(reported: &[LintDiagnostic]) -> Vec<Pending> {
    reported
        .iter()
        .filter(|d| d.rule == UNTYPED_ENGINE_FIELD)
        .filter_map(|d| {
            let fix = d.fix.as_ref()?;
            Some(Pending {
                diag: d.clone(),
                fixes: fix.edits.clone(),
                import: fix.imports.first().cloned(),
                stmt: None,
                body: 0,
                flows: false,
                secondary: false,
            })
        })
        .collect()
}

/// Whether `part` lies inside one group that built whole.
pub(super) fn groups_built_whole(part: &[usize], accepted: &[Vec<usize>]) -> bool {
    accepted.iter().any(|g| part.iter().all(|i| g.contains(i)))
}

/// `source` with the fixes and imports of `pending` applied, or `None` when two fixes overlap.
pub(super) fn apply_fixes<'p>(
    source: &str,
    pending: impl Iterator<Item = &'p Pending>,
) -> Option<String> {
    let mut fixes: Vec<&TextEdit> = Vec::new();
    let mut imports = BTreeSet::new();
    for p in pending {
        fixes.extend(&p.fixes);
        imports.extend(p.import.as_deref());
    }
    fixes.sort_by(|a, b| (a.start, a.end, &a.replacement).cmp(&(b.start, b.end, &b.replacement)));
    fixes.dedup();
    if fixes
        .windows(2)
        .any(|w| w[1].start < w[0].end || (w[0].start == w[1].start && w[0].end == w[1].end))
    {
        return None;
    }
    let mut out = source.to_owned();
    for f in fixes.iter().rev() {
        source.get(f.start..f.end)?;
        out.replace_range(f.start..f.end, &f.replacement);
    }
    // The imports go in as the exported fix puts them (`apply_fix_plan_raw`), so the trial
    // builds the text a fix writes.
    Some(insert_imports_dedup(&out, &imports).0)
}
