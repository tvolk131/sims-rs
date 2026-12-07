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
    use sims_antics::v2::lexer::tokenize;
    use sims_antics_lint::{UNUSED_DECL, gates_lift_rewrites, lint_v2_source};
    let diags = lint_v2_source(text, "decompiled.antics").ok()?;
    let tokens = tokenize(text).ok()?;
    let trees = frames::token_trees(&tokens);
    // The tree of the last token at or before each finding.
    let at: Vec<((usize, usize), Option<u16>)> = tokens
        .iter()
        .zip(&trees)
        .map(|(t, tree)| ((t.span.line, t.span.column), *tree))
        .collect();
    let mut by_tree: BTreeMap<Option<u16>, usize> = BTreeMap::new();
    let mut unused_lines = BTreeSet::new();
    for d in diags.iter().filter(|d| gates_lift_rewrites(d.rule)) {
        if d.rule == UNUSED_DECL {
            unused_lines.insert(d.line);
        }
        let i = at.partition_point(|(pos, _)| *pos <= (d.line, d.column));
        let tree = i.checked_sub(1).and_then(|i| at[i].1);
        *by_tree.entry(tree).or_insert(0) += 1;
    }
    Some((by_tree, unused_lines))
}

/// Rounds of dropping the pins whose `let` (or tree) a lint finding names.
const LINT_ROUNDS: usize = 4;

impl Model {
    /// In behavioral mode, the final `text` without the `#[slot(N)] let` pins its trees are
    /// proven not to need (the module doc), in two passes. First the pinned bare declarations
    /// nothing else names (`#[slot(N)] let name: T;`, a word the strict lift keeps only for
    /// the frame's layout) go whole, where their trees are proven as before without them.
    /// Then the pins: one stays where dropping it would add a gated lint finding (a local
    /// only its pin used, `unused_decl`, keeps its pin, and a tree with any other new finding
    /// keeps all of its pins). The declarations go first: a pin above a layout word is often
    /// redundant only while the word holds its slot (the allocator places unpinned locals
    /// after the last pin), and dropping that pin first would leave the word needed. Strict
    /// mode keeps every pin.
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
        self.unpin_pass(text, (recompiled, checks), cache, false)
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
            let Some((by_tree, unused_lines)) = gated_findings(&plan.source) else {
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
