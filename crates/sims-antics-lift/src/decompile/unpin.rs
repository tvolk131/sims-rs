//! Behavioral lifts: `#[slot(N)] let` pins the behavioral checker proves the tree does not need.
//!
//! [`Model::plain_headers`] drops a tree's pins only where the rebuilt bytes stay the same.
//! The behavioral relation does not observe frame storage, so a pinned `let` whose slot only
//! the tree's own reads see (a clean slot, `sims-antics`'s `analysis/rename.rs`) may take
//! whatever slot the allocator gives it. Each pin is a candidate; [`Model::behavioral_fixes_in`]
//! keeps it per tree only where the tree is proven as before: `Identical` stays `Identical`,
//! `Equivalent` stays proven against the original, and a tree the checker leaves
//! `Inconclusive` is proven against the build before the pins went
//! ([`Model::rebuild_equivalent`]). A dirty slot (one
//! a read may see before the tree writes it), a slot a primitive names that renaming cannot
//! follow, and a frame read by a string all keep their numbers, so their pins stay.
//!
//! A pinned local nothing reads (a store the strict lift keeps for the frame's layout) goes
//! with its writes when they run nothing ([`dead_local_fix`]), under the same proof.

use super::*;
use sims_antics_lint::{LintFix, TextEdit};

/// A `#[slot(N)]` attribute right before a `let`: the edit dropping it (and the blank after
/// it), the 1-based line it is on, and, when the line is nothing but a bare declaration
/// (`#[slot(N)] let name: T;`, a word the strict lift keeps only to hold the frame's
/// layout), the edit dropping the whole line.
struct Pin {
    edit: TextEdit,
    line: usize,
    whole: Option<TextEdit>,
}

/// The edit dropping the line holding `at` when that line is only `#[slot(N)] let name;` or
/// `#[slot(N)] let name: T;` (no initializer, no comment).
fn bare_declaration_line(text: &str, at: usize) -> Option<TextEdit> {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i + 1);
    let line = text[start..end].trim();
    let rest = line.strip_prefix("#[slot(")?;
    let rest = rest
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .strip_prefix(")]")?;
    let rest = rest.trim_start().strip_prefix("let ")?.trim_start();
    let rest = rest.strip_prefix("mut ").unwrap_or(rest).trim_start();
    let decl = rest.strip_suffix(';')?;
    let (name, ty) = decl.split_once(':').unwrap_or((decl, "i16"));
    let word = |w: &str| {
        let w = w.trim();
        !w.is_empty() && w.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    (word(name) && word(ty)).then_some(TextEdit {
        start,
        end,
        replacement: String::new(),
    })
}

/// Each `#[slot(N)]` attribute standing right before `let` in `text`.
fn let_pins(text: &str) -> Vec<Pin> {
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let word =
        |k: usize, w: &str| matches!(tokens.get(k).map(|t| &t.kind), Some(K::Ident(x)) if x == w);
    let mut out = Vec::new();
    for k in 0..tokens.len() {
        if !(matches!(tokens[k].kind, K::HashBracket)
            && word(k + 1, "slot")
            && matches!(tokens.get(k + 2).map(|t| &t.kind), Some(K::LParen))
            && matches!(tokens.get(k + 3).map(|t| &t.kind), Some(K::Int(_)))
            && matches!(tokens.get(k + 4).map(|t| &t.kind), Some(K::RParen))
            && matches!(tokens.get(k + 5).map(|t| &t.kind), Some(K::RBracket))
            && word(k + 6, "let"))
        {
            continue;
        }
        let (Some(start), Some(end)) = (offsets.of(&tokens[k]), offsets.of(&tokens[k + 6])) else {
            continue;
        };
        // Only blanks between the attribute and its `let` (no comment, no line break).
        let close = text[start..end].find(']').map_or(end, |i| start + i + 1);
        if !text[close..end].bytes().all(|b| b == b' ') {
            continue;
        }
        out.push(Pin {
            edit: TextEdit {
                start,
                end,
                replacement: String::new(),
            },
            line: tokens[k].span.line,
            whole: bare_declaration_line(text, start),
        });
    }
    out
}

/// Gated lint finding counts by tree (`None` outside one), and the lines `unused_decl` reports.
type GatedFindings = (BTreeMap<Option<u16>, usize>, BTreeSet<usize>);

/// Gated lint findings of `text`, by tree (`None` outside one), and the lines `unused_decl`
/// reports.
fn gated_findings(text: &str) -> Option<GatedFindings> {
    let mut by_tree: BTreeMap<Option<u16>, usize> = BTreeMap::new();
    let mut unused_lines = BTreeSet::new();
    for (tree, rule, line) in idioms::gated_findings_in(text)? {
        if rule == sims_antics_lint::UNUSED_DECL {
            unused_lines.insert(line);
        }
        *by_tree.entry(tree).or_insert(0) += 1;
    }
    Some((by_tree, unused_lines))
}

/// Rounds of dropping the pins whose `let` (or tree) a lint finding names.
const LINT_ROUNDS: usize = 4;

impl Model {
    /// In behavioral mode, the final `text` without the `#[slot(N)] let` pins its trees are
    /// proven not to need (the module doc), in three passes. First the pinned bare declarations
    /// nothing else names (`#[slot(N)] let name: T;`, a word the strict lift keeps only for
    /// the frame's layout) go whole, where their trees are proven as before without them.
    /// Then the pins: one stays where dropping it would add a gated lint finding (a local
    /// only its pin used, `unused_decl`, keeps its pin, and a tree with any other new finding
    /// keeps all of its pins). The declarations go first: a pin above a layout word is often
    /// redundant only while the word holds its slot (the allocator places unpinned locals
    /// after the last pin), and dropping that pin first would leave the word needed. Last,
    /// each pinned local nothing reads goes with its writes ([`Self::dead_locals_pass`]).
    /// Strict mode keeps every pin.
    pub(super) fn unpin_slots(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral {
            return (text, recompiled, checks);
        }
        let (text, recompiled, checks) = self.unpin_pass(text, (recompiled, checks), cache, true);
        if sims_antics::v2::trial_exhausted() {
            return (text, recompiled, checks);
        }
        let (text, recompiled, checks) = self.unpin_pass(text, (recompiled, checks), cache, false);
        if sims_antics::v2::trial_exhausted() {
            return (text, recompiled, checks);
        }
        self.dead_locals_pass(text, (recompiled, checks), cache)
    }

    /// The last pass of [`Self::unpin_slots`]: each pinned local nothing reads (the lint
    /// reports it `unused_decl` once its pin goes; the pin pass kept the pin for that) goes
    /// with its writes ([`dead_local_fix`]), where its tree is proven as before without them.
    /// A slot something else observes by number (a `raw { }` block naming `local[N]`, a
    /// `$Local` string token) is a read the lint sees, so that local stays.
    fn dead_locals_pass(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        let fixes = dead_local_fixes(&text);
        self.behavioral_fixes_in(text, (recompiled, checks), cache, fixes, true, true)
    }

    /// One pass of [`Self::unpin_slots`]: the pins (`whole == false`), or the pinned bare
    /// declarations only their pin names, each dropped whole (`whole == true`).
    fn unpin_pass(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
        whole: bool,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        let mut pins = let_pins(&text);
        if whole {
            pins.retain(|p| p.whole.is_some());
        }
        if pins.is_empty() {
            return (text, recompiled, checks);
        }
        let Some((base_by_tree, _)) = gated_findings(&text) else {
            return (text, recompiled, checks);
        };
        if whole {
            // Only a declaration nothing but its pin names: with every pin dropped, the lint
            // reports it unused. (Dropping a pin removes no line.)
            let fixes: Vec<LintFix> = pins.iter().map(|p| pin_fix(p, false)).collect();
            let refs: Vec<&LintFix> = fixes.iter().collect();
            let Ok(plan) = sims_antics_lint::apply_fix_plan_raw(&text, &refs) else {
                return (text, recompiled, checks);
            };
            let Some((_, unused_lines)) = gated_findings(&plan.source) else {
                return (text, recompiled, checks);
            };
            pins.retain(|p| unused_lines.contains(&p.line));
            if pins.is_empty() {
                return (text, recompiled, checks);
            }
        }
        let Ok(tokens) = sims_antics::v2::lexer::tokenize(&text) else {
            return (text, recompiled, checks);
        };
        let trees = frames::token_trees(&tokens);
        let offsets = TokenOffsets::new(&text);
        let tree_at: BTreeMap<usize, u16> = tokens
            .iter()
            .zip(&trees)
            .filter_map(|(t, tree)| Some((offsets.of(t)?, (*tree)?)))
            .collect();
        let tree_of = |at: usize| tree_at.range(..=at).next_back().map(|(_, &t)| t);
        let tree_at_line = |line: usize| {
            tokens
                .iter()
                .zip(&trees)
                .find(|(t, _)| t.span.line == line)
                .and_then(|(_, tree)| *tree)
        };
        if whole {
            // The lint also calls a local unused that its tree only writes; without its
            // declaration those writes do not build (the dead-locals pass takes them all).
            // Only a declaration its tree names nowhere else goes here.
            pins.retain(|p| {
                dead_local_fix(&text, &tokens, &trees, &offsets, p).is_some_and(|f| {
                    matches!((f.edits.as_slice(), &p.whole),
                        ([e], Some(w)) if (e.start, e.end) == (w.start, w.end))
                })
            });
            if pins.is_empty() {
                return (text, recompiled, checks);
            }
        }
        // Edits left out: a local only its pin used (the pin pass), and every edit of a tree
        // with another new finding. One finding can hide the next, so the lint runs until it
        // reports no more.
        let mut keep: BTreeSet<usize> = BTreeSet::new();
        let mut keep_trees: BTreeSet<u16> = BTreeSet::new();
        let kept = |i: &usize, p: &Pin, keep: &BTreeSet<usize>, keep_trees: &BTreeSet<u16>| {
            keep.contains(i) || tree_of(p.edit.start).is_some_and(|t| keep_trees.contains(&t))
        };
        for _ in 0..LINT_ROUNDS {
            let fixes: Vec<LintFix> = pins
                .iter()
                .enumerate()
                .filter(|(i, p)| !kept(i, p, &keep, &keep_trees))
                .map(|(_, p)| pin_fix(p, whole))
                .collect();
            if fixes.is_empty() {
                break;
            }
            let refs: Vec<&LintFix> = fixes.iter().collect();
            let Ok(plan) = sims_antics_lint::apply_fix_plan_raw(&text, &refs) else {
                return (text, recompiled, checks);
            };
            let source = stale_size_notes(plan.source);
            let Some((by_tree, unused_lines)) = gated_findings(&source) else {
                return (text, recompiled, checks);
            };
            let mut moved = false;
            // The pin pass drops no line, so a finding's line is the pinned `let`'s.
            if !whole {
                for (i, p) in pins.iter().enumerate() {
                    if unused_lines.contains(&p.line) && keep.insert(i) {
                        moved = true;
                    }
                }
            } else {
                // A declaration the dropped lines leave right over its first assignment
                // (`separate_let_init`) keeps the first of them after it, not its whole tree.
                let dropped: BTreeSet<usize> = pins
                    .iter()
                    .enumerate()
                    .filter(|(i, p)| !kept(i, p, &keep, &keep_trees))
                    .map(|(_, p)| p.line)
                    .collect();
                for line in new_separate_inits(&text, &source, &dropped) {
                    let next = pins.iter().enumerate().find(|(i, p)| {
                        p.line > line
                            && dropped.contains(&p.line)
                            && !keep.contains(i)
                            && tree_of(p.edit.start) == tree_at_line(line)
                    });
                    if let Some((i, _)) = next {
                        moved |= keep.insert(i);
                    }
                }
            }
            if !moved {
                for (tree, &n) in &by_tree {
                    if n > base_by_tree.get(tree).copied().unwrap_or(0)
                        && let Some(t) = tree
                        && keep_trees.insert(*t)
                    {
                        moved = true;
                    }
                }
            }
            if !moved {
                break;
            }
        }
        let fixes: Vec<LintFix> = pins
            .iter()
            .enumerate()
            .filter(|(i, p)| !kept(i, p, &keep, &keep_trees))
            .map(|(_, p)| pin_fix(p, whole))
            .collect();
        self.behavioral_fixes_in(text, (recompiled, checks), cache, fixes, true, true)
    }
}

/// Each `#[temp(k)]` attribute right before a `let` (on its line, or alone on the line
/// before), with `k`: the edit dropping it (its whole line when it stands alone).
fn temp_pins(text: &str) -> Vec<(TextEdit, u8)> {
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let mut out = Vec::new();
    for k in 0..tokens.len() {
        let kind = |d: usize| tokens.get(k + d).map(|t| &t.kind);
        let (Some(K::HashBracket), Some(K::Ident(temp)), Some(K::LParen), Some(K::Int(n))) =
            (kind(0), kind(1), kind(2), kind(3))
        else {
            continue;
        };
        if temp != "temp"
            || !matches!(kind(4), Some(K::RParen))
            || !matches!(kind(5), Some(K::RBracket))
            || !matches!(kind(6), Some(K::Ident(w)) if w == "let")
        {
            continue;
        }
        let Ok(n) = u8::try_from(*n) else { continue };
        if n > 7 {
            continue;
        }
        let (Some(start), Some(end)) = (offsets.of(&tokens[k]), offsets.of(&tokens[k + 6])) else {
            continue;
        };
        // The attribute alone (no comment in it), then only blanks (or one line break and
        // the `let`'s indent).
        let close = text[start..end].find(']').map_or(end, |i| start + i + 1);
        if text[start..close] != format!("#[temp({n})]") {
            continue;
        }
        let gap = &text[close..end];
        if !gap.bytes().all(|b| b == b' ' || b == b'\n') || gap.matches('\n').count() > 1 {
            continue;
        }
        let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
        let edit = if gap.contains('\n') && text[line_start..start].bytes().all(|b| b == b' ') {
            let after = close + gap.find('\n').map_or(0, |i| i + 1);
            TextEdit {
                start: line_start,
                end: after,
                replacement: String::new(),
            }
        } else {
            TextEdit {
                start,
                end,
                replacement: String::new(),
            }
        };
        out.push((edit, n));
    }
    out
}

/// The edit dropping each `#[temp(k)]` of `text` ([`temp_pins`]) whose tree's mask in
/// `live_out_temps` has bit `k` clear (a tree with no mask keeps its bindings).
fn dead_temp_fixes(text: &str, live_out_temps: &BTreeMap<u16, u8>) -> Vec<LintFix> {
    let pins = temp_pins(text);
    if pins.is_empty() {
        return Vec::new();
    }
    let Ok(tokens) = sims_antics::v2::lexer::tokenize(text) else {
        return Vec::new();
    };
    let trees = frames::token_trees(&tokens);
    let offsets = TokenOffsets::new(text);
    let tree_at: BTreeMap<usize, u16> = tokens
        .iter()
        .zip(&trees)
        .filter_map(|(t, tree)| Some((offsets.of(t)?, (*tree)?)))
        .collect();
    let tree_of = |at: usize| tree_at.range(..=at).next_back().map(|(_, &t)| t);
    pins.into_iter()
        .filter(|(edit, k)| {
            tree_of(edit.end)
                .and_then(|t| live_out_temps.get(&t))
                .is_some_and(|m| m & (1 << k) == 0)
        })
        .map(|(edit, _)| LintFix {
            edits: vec![edit],
            imports: Vec::new(),
            applicability: sims_antics_lint::Applicability::MachineApplicable,
        })
        .collect()
}

impl Model {
    /// Behavioral: each `#[temp(k)] let` binding whose tree leaves temp `k` dead on every
    /// exit (the original's `live_out_temps` mask, which loosened with the never-false call
    /// edges and pinned entry points of the live-out audit) as a plain `let`, where its tree
    /// is proven as before (v3.3 Wave 9C-2). A temp a callee or a later read sees is the
    /// checker's to refuse; a tree whose mask keeps temp `k` live is never tried. Strict
    /// mode keeps every binding.
    pub(super) fn dead_temp_pins(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || self.live_out_temps.values().all(|&m| m == 0xFF) {
            return (text, recompiled, checks);
        }
        let fixes = dead_temp_fixes(&text, &self.live_out_temps);
        if fixes.is_empty() {
            return (text, recompiled, checks);
        }
        self.behavioral_fixes_in(text, (recompiled, checks), cache, fixes, true, true)
    }
}

/// The lines of `text` (1-based) holding a `let` lint reports `separate_let_init` on in
/// `after`, `text` without the whole lines `dropped`, and not in `text` itself.
fn new_separate_inits(text: &str, after: &str, dropped: &BTreeSet<usize>) -> Vec<usize> {
    let lines = |t: &str| -> BTreeSet<usize> {
        idioms::gated_findings_in(t)
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, rule, _)| *rule == sims_antics_lint::SEPARATE_LET_INIT)
            .map(|(_, _, line)| line)
            .collect()
    };
    let (before, now) = (lines(text), lines(after));
    if now.is_empty() {
        return Vec::new();
    }
    // `after`'s line n is the n-th line of `text` not dropped.
    let kept: Vec<usize> = (1..=text.split('\n').count())
        .filter(|l| !dropped.contains(l))
        .collect();
    now.iter()
        .filter_map(|&n| kept.get(n.checked_sub(1)?).copied())
        .filter(|l| !before.contains(l))
        .collect()
}

fn pin_fix(p: &Pin, whole: bool) -> LintFix {
    let edit = match (&p.whole, whole) {
        (Some(line), true) => line.clone(),
        _ => p.edit.clone(),
    };
    LintFix {
        edits: vec![edit],
        imports: Vec::new(),
        applicability: sims_antics_lint::Applicability::MachineApplicable,
    }
}

/// The [`dead_local_fix`] of each pinned local in `text` nothing reads: the lint reports it
/// `unused_decl` once every pin goes. A local a `raw { }` block may name by its slot
/// (`local[N]`), or a `$Local:N` string token may format, is read as far as the lint knows,
/// so it is never one. (Without its pins a local may move off the slot a token names; a
/// deletion that changes what a token formats is the prover's to refuse, as the compiler
/// keeps every word a file's tokens may read live and the checker compares them.)
fn dead_local_fixes(text: &str) -> Vec<LintFix> {
    let pins = let_pins(text);
    if pins.is_empty() {
        return Vec::new();
    }
    let unpinned: Vec<LintFix> = pins.iter().map(|p| pin_fix(p, false)).collect();
    let refs: Vec<&LintFix> = unpinned.iter().collect();
    let Some((_, unused_lines)) = sims_antics_lint::apply_fix_plan_raw(text, &refs)
        .ok()
        .and_then(|plan| gated_findings(&plan.source))
    else {
        return Vec::new();
    };
    let Ok(tokens) = sims_antics::v2::lexer::tokenize(text) else {
        return Vec::new();
    };
    let trees = frames::token_trees(&tokens);
    let offsets = TokenOffsets::new(text);
    pins.iter()
        .filter(|p| unused_lines.contains(&p.line))
        .filter_map(|p| dead_local_fix(text, &tokens, &trees, &offsets, p))
        .collect()
}

/// The fix deleting the local `p` pins, which nothing reads (`unused_decl` reports it once its
/// pin goes): its declaration, and each write to it. Every line it is named on must be the
/// whole statement, `#[slot(N)] let [mut] name[: T][ = v];` or `name = v;` with a pure `v`
/// ([`pure_value`]), so dropping them runs no call and draws no number; a write that leaves
/// its `unsafe { }` empty takes the block with it. `None` where any line is anything else.
/// The behavioral checker decides whether the tree still behaves as before.
fn dead_local_fix(
    text: &str,
    tokens: &[sims_antics::v2::lexer::Token],
    trees: &[Option<u16>],
    offsets: &TokenOffsets,
    p: &Pin,
) -> Option<LintFix> {
    use sims_antics::v2::lexer::TokenKind as K;
    let line_of = |at: usize| {
        let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let end = text[at..].find('\n').map_or(text.len(), |i| at + i + 1);
        (start, end)
    };
    let (decl_start, decl_end) = line_of(p.edit.start);
    let decl = text[decl_start..decl_end].trim();
    let rest = decl.strip_prefix("#[slot(")?;
    let rest = rest
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .strip_prefix(")]")?
        .trim_start()
        .strip_prefix("let ")?
        .trim_start();
    let rest = rest.strip_prefix("mut ").unwrap_or(rest);
    let name_len = rest
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    let (name, rest) = rest.split_at(name_len);
    let rest = rest.strip_suffix(';')?;
    let (ty, init) = match rest.split_once('=') {
        Some((ty, init)) => (ty, Some(init.trim())),
        None => (rest, None),
    };
    let ty = ty.trim();
    if name.is_empty()
        || !(ty.is_empty()
            || ty.strip_prefix(':').is_some_and(|t| {
                let t = t.trim();
                !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            }))
        || init.is_some_and(|v| !pure_value(v))
    {
        return None;
    }
    let tree = {
        let k = tokens
            .iter()
            .position(|t| offsets.of(t).is_some_and(|o| o >= p.edit.start))?;
        trees.get(k).copied().flatten()?
    };
    let mut lines: BTreeSet<(usize, usize)> = BTreeSet::from([(decl_start, decl_end)]);
    for (t, at) in tokens.iter().zip(trees) {
        if *at != Some(tree) || !matches!(&t.kind, K::Ident(w) if w == name) {
            continue;
        }
        let o = offsets.of(t)?;
        let (start, end) = line_of(o);
        if start == decl_start {
            continue;
        }
        // A write alone in an `unsafe { }` block on its line (the canonical layout of a block
        // of one statement) goes with its block, as a run that empties the block does.
        let stmt = text[start..end].trim();
        let (stmt, lead) = match stmt
            .strip_prefix("unsafe { ")
            .and_then(|r| r.strip_suffix(" }"))
        {
            Some(inner) => (inner, "unsafe {"),
            None => (stmt, ""),
        };
        let value = stmt
            .strip_prefix(name)?
            .trim_start()
            .strip_prefix('=')?
            .strip_suffix(';')?;
        if value.starts_with('=') || !pure_value(value.trim()) || text[start..o].trim() != lead {
            return None;
        }
        lines.insert((start, end));
    }
    Some(LintFix {
        edits: with_emptied_unsafe_blocks(text, lines)
            .into_iter()
            .map(|(start, end)| TextEdit {
                start,
                end,
                replacement: String::new(),
            })
            .collect(),
        imports: Vec::new(),
        applicability: sims_antics_lint::Applicability::MachineApplicable,
    })
}

/// The whole lines `lines` (`(start, end)` byte ranges, each ending past its `\n`), merged
/// into runs of adjacent lines, each run widened by the `unsafe {` line before it and the
/// `}` line after it when the run is all that block holds, so deleting them leaves no
/// empty `unsafe { }`. The lines are whole one-line statements, so the `}` after such a run
/// closes the `unsafe {` before it.
fn with_emptied_unsafe_blocks(
    text: &str,
    lines: BTreeSet<(usize, usize)>,
) -> BTreeSet<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (start, end) in lines {
        match runs.last_mut() {
            Some(last) if last.1 == start => last.1 = end,
            _ => runs.push((start, end)),
        }
    }
    runs.into_iter()
        .map(|(start, end)| {
            let prev_start = text[..start]
                .strip_suffix('\n')
                .and_then(|before| before.rfind('\n'))
                .map_or(0, |i| i + 1);
            let next_end = text[end..].find('\n').map_or(text.len(), |i| end + i + 1);
            if start > 0
                && text[prev_start..start].trim() == "unsafe {"
                && text[end..next_end].trim() == "}"
            {
                (prev_start, next_end)
            } else {
                (start, end)
            }
        })
        .collect()
}

/// Whether the value `v` reads without running anything: a literal, a name or path, a field
/// or indexed read of one (`obj.attr[3]`, `Tuning::E2`, `temp[0]`), negated or not, or the
/// scratch pointer read `unsafe { stack_obj }`. No call (which may draw a random number or
/// run a tree) and no operator.
fn pure_value(v: &str) -> bool {
    if v == "unsafe { stack_obj }" {
        return true;
    }
    let v = v.strip_prefix('-').unwrap_or(v);
    !v.is_empty()
        && v.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_')
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'[' | b']'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic object: `items`, then a tree with `body`.
    fn object(items: &str, body: &str) -> String {
        format!(
            "#[derive(Default)]\nstruct Probe {{\n    n: i16,\n}}\n\nimpl Object for Probe {{\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E00_0001;\n}}\n\nimpl Probe {{\n{items}    #[bhav(id = 4300, locals = 2)]\n    fn work(&mut self) {{\n{body}        self.n = 1;\n    }}\n}}\n"
        )
    }

    /// `object(items, body)` with its [`dead_local_fixes`] applied, or `None` with none.
    fn without_dead_locals(items: &str, body: &str) -> Option<String> {
        let text = object(items, body);
        let fixes = dead_local_fixes(&text);
        let refs: Vec<&LintFix> = fixes.iter().collect();
        (!refs.is_empty()).then(|| {
            sims_antics_lint::apply_fix_plan_raw(&text, &refs)
                .expect("fix plan")
                .source
        })
    }

    #[test]
    fn a_pinned_local_nothing_reads_goes_with_its_pure_writes() {
        let body = "        #[slot(0)] let mut a: i16 = 2;
        #[slot(1)] let b: i16 = self.n;
        a = -4;
        unsafe {
            a = stack_obj;
        }
        a = Tuning::E2;
        self.n = b;
";
        let after = without_dead_locals("", body).expect("a fix");
        assert!(
            !after.contains("a = ") && !after.contains("let mut a"),
            "{after}"
        );
        // The `unsafe { }` it leaves empty goes too; the local something reads stays.
        assert!(!after.contains("unsafe"), "{after}");
        assert!(after.contains("#[slot(1)] let b: i16 = self.n;"), "{after}");
    }

    #[test]
    fn a_local_a_raw_block_may_name_by_slot_stays() {
        let body = "        #[slot(0)] let a: i16 = 4;
        raw {
            my.attr[0] := local[0];
        }
";
        assert_eq!(without_dead_locals("", body), None);
        // A raw block that names no slot reads no local.
        let other = body.replace("local[0]", "1");
        assert!(without_dead_locals("", &other).is_some());
    }

    #[test]
    fn a_local_a_string_token_may_format_stays() {
        let items = "    #[strings(id = 301)]
    const DIALOG: &[&str] = &[\"Count is $Local:0\"];

";
        let body = "        #[slot(0)] let a: i16 = 4;
        Dialog::new().message(DIALOG[0]).show();
";
        assert_eq!(without_dead_locals(items, body), None);
        // A string with no token formats no local.
        let plain = items.replace("$Local:0", "five");
        assert!(without_dead_locals(&plain, body).is_some());
    }

    #[test]
    fn a_local_on_the_slot_a_string_token_names_stays_past_a_gap() {
        // Unpinned for the scan, `a` could move down to slot 0, off the slot the token
        // names: the frame the lint reads still finds it read.
        let items = "    #[strings(id = 301)]
    const DIALOG: &[&str] = &[\"Count is $Local:1\"];

";
        let body = "        #[slot(1)] let a: i16 = 4;
        Dialog::new().message(DIALOG[0]).show();
";
        assert_eq!(without_dead_locals(items, body), None);
        // The loader reads `¡` as `o`: a `$L¡cal:1` names the slot too.
        let latin = items.replace("$Local:1", "$L\u{a1}cal:1");
        assert_eq!(without_dead_locals(&latin, body), None);
        // With no token, it is free to go.
        let plain = items.replace("$Local:1", "five");
        assert!(without_dead_locals(&plain, body).is_some());
    }

    #[test]
    fn writes_that_fill_an_unsafe_block_take_it_with_them() {
        let body = "        #[slot(0)] let mut a: i16 = 0;
        unsafe {
            a = temp[0];
            a = temp[1];
        }
        unsafe {
            a = temp[2];
            self.n = temp[3];
        }
";
        let after = without_dead_locals("", body).expect("a fix");
        assert!(!after.contains("a = "), "{after}");
        // The block the writes filled goes; the one with another statement stays.
        assert_eq!(after.matches("unsafe {").count(), 1, "{after}");
        assert!(after.contains("self.n = temp[3];"), "{after}");
    }

    #[test]
    fn a_write_alone_in_a_one_line_unsafe_block_takes_the_block() {
        // The canonical layout's `unsafe { stmt; }` (v3.4 Wave 11B-1).
        let body = "        #[slot(0)] let mut a: i16 = 0;\n        unsafe { a = temp[0]; }\n        unsafe { self.n = temp[3]; }\n";
        let after = without_dead_locals("", body).expect("a fix");
        assert!(!after.contains("a = "), "{after}");
        assert_eq!(after.matches("unsafe {").count(), 1, "{after}");
        assert!(
            after.contains("        unsafe { self.n = temp[3]; }\n"),
            "{after}"
        );
    }

    #[test]
    fn a_write_that_runs_something_or_shares_its_line_keeps_the_local() {
        for body in [
            "        #[slot(0)] let mut a: i16 = 0;\n        a = random(3);\n",
            "        #[slot(0)] let a: i16 = self.helper();\n",
            "        #[slot(0)] let mut a: i16 = 0;\n        if self.n == 1 { a = 2; }\n",
            "        #[slot(0)] let mut a: i16 = 0;\n        a += 2;\n",
        ] {
            assert_eq!(without_dead_locals("", body), None, "{body}");
        }
    }

    #[test]
    fn pure_values_read_without_running_anything() {
        for v in [
            "3",
            "-4",
            "obj",
            "self.id",
            "obj.attr[7]",
            "temp[0]",
            "Tuning::E2",
            "me.personality.nice",
            "unsafe { stack_obj }",
        ] {
            assert!(pure_value(v), "{v}");
        }
        for v in [
            "random(3)",
            "f()?",
            "a + 1",
            "",
            "-",
            "unsafe { temp[0] }",
            "!x",
        ] {
            assert!(!pure_value(v), "{v}");
        }
    }

    #[test]
    fn a_declaration_the_dropped_lines_leave_over_its_assignment_is_named() {
        let body = "        #[slot(0)] let a: i16;\n        #[slot(1)] let b: i16;\n        a = self.n;\n        self.n = a;\n";
        let text = object("", body);
        let line_of =
            |needle: &str| text.lines().position(|l| l.contains(needle)).expect("line") + 1;
        let (a, b) = (line_of("let a: i16"), line_of("let b: i16"));
        let after = text.replace("        #[slot(1)] let b: i16;\n", "");
        assert_eq!(
            new_separate_inits(&text, &after, &BTreeSet::from([b])),
            vec![a]
        );
        // Nothing dropped, nothing new.
        assert!(new_separate_inits(&text, &text, &BTreeSet::new()).is_empty());
    }

    #[test]
    fn a_size_allow_that_suppresses_nothing_becomes_its_note() {
        let text = object("", "").replace("    fn work", &format!("    {SIZE_ALLOW}\n    fn work"));
        let noted = stale_size_notes(text.clone());
        assert_eq!(
            noted,
            text.replace(SIZE_ALLOW, "// The original tree is this size")
        );
        let plain = object("", "");
        assert_eq!(stale_size_notes(plain.clone()), plain);
    }

    #[test]
    fn a_temp_pin_goes_only_in_a_tree_leaving_its_temp_dead() {
        // Trees 4300 and 4301 both bind temp 1; only 4300's mask has bit 1 clear.
        let text = "impl Probe {\n    #[bhav(id = 4300)]\n    fn a(&mut self) {\n        #[temp(1)]\n        let v = self.n + 1;\n        self.n = v;\n    }\n\n    #[bhav(id = 4301)]\n    fn b(&mut self) {\n        #[temp(1)] let w = self.n + 2;\n        self.n = w;\n    }\n}\n";
        let fix = |masks: &[(u16, u8)]| {
            let fixes = dead_temp_fixes(text, &masks.iter().copied().collect());
            let refs: Vec<&LintFix> = fixes.iter().collect();
            sims_antics_lint::apply_fix_plan_raw(text, &refs)
                .expect("apply")
                .source
        };
        let one = fix(&[(4300, 0xFD), (4301, 0xFF)]);
        assert!(
            one.contains("    fn a(&mut self) {\n        let v = self.n + 1;"),
            "{one}"
        );
        assert!(one.contains("#[temp(1)] let w"), "{one}");
        let other = fix(&[(4300, 0xFF), (4301, 0xFD)]);
        assert!(
            other.contains("        #[temp(1)]\n        let v"),
            "{other}"
        );
        assert!(other.contains("        let w = self.n + 2;"), "{other}");
        // No mask, or bit 1 live: every binding stays.
        assert_eq!(fix(&[]), text);
        assert_eq!(fix(&[(4300, 0x02), (4301, 0xFB)]), text);
    }

    #[test]
    fn a_temp_pin_holding_a_comment_stays() {
        let text = "        #[temp(/* the caller's slot */ 1)]\n        let v = 2;\n";
        assert!(temp_pins(text).is_empty());
        let pins = temp_pins("        #[temp(3)]\n        let v = 2;\n");
        assert!(
            matches!(pins.as_slice(), [(e, 3)] if (e.start, e.end) == (0, 19)),
            "{:?}",
            pins.len()
        );
    }
}
