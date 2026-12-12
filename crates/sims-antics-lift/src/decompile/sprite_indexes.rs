//! An index binding that only feeds the stack object's sprite flags, written as the literal
//! index (v3.3 Wave 7I-2).
//!
//! `obj.sprite_flags[N] = v;` lowers to `temp[0] := N;` and the scope-27 store, so a tree
//! whose register binding exists only to carry that index reads better without it:
//!
//! ```text
//! #[temp(0)]
//! let mut value = 1;            obj.sprite_flags[1] = 1;
//! obj.sprite_flags[value] = 1;  if c {
//! if c {                            obj.sprite_flags[0] = 0;
//!     value = 0;                }
//!     obj.sprite_flags[value] = 0;
//! }
//! ```
//!
//! A binding qualifies only where every use of its name in its block is one of these pairs:
//! the `let x = N;` (pinned `#[temp(0)]`, on its line or the one before, or not) or an `x = N;` right before a store
//! `h.sprite_flags[x] = v;` whose value reads neither `x` nor a temp. The `let`'s store may be
//! the first line of an `unsafe` block opening after it, or that block on one line (a store
//! through `stack_obj`). Each binding's rewrites go
//! together. A pinned binding builds the same bytes; each binding is kept only where the object
//! builds `recompiled`'s bytes, or (behavioral mode) where its tree's proof holds (an unpinned
//! binding's local goes).

use super::plan::names_word;
use super::*;

/// Builds one byte-trial round of [`Model::sprite_indexes`] may spend.
const SPRITE_INDEX_BUILDS: usize = 16;

/// The rewrites of one binding, applied together.
#[derive(Clone, Debug)]
pub(super) struct SpriteIndex {
    pub(super) edits: Vec<Rewrite>,
}

/// `h.sprite_flags[name] = v;` as `(h, v)`: `h` a plain name, `v` naming neither `name` nor a
/// temp (the literal index sets `temp[0]` before `v` is read).
fn sprite_store<'a>(line: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    let (handle, rest) = line.trim().split_once(".sprite_flags[")?;
    let is_ident = |s: &str| {
        !s.is_empty()
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !s.starts_with(|c: char| c.is_ascii_digit())
    };
    let value = rest
        .strip_prefix(name)?
        .strip_prefix("] = ")?
        .strip_suffix(';')?;
    (is_ident(handle)
        && !value.is_empty()
        && !value.contains([';', '"', '{', '}'])
        && !value.contains("//")
        && !names_word(value, name)
        && !names_word(value, "temp"))
    .then_some((handle, value))
}

/// `let x = N;` / `let mut x = N;` (`decl`, pinned `#[temp(0)]` on its line or not) or
/// `x = N;` as `(x, N)`.
fn index_value(line: &str, decl: bool) -> Option<(&str, i16)> {
    let t = line.trim();
    let t = if decl {
        let t = t.strip_prefix("#[temp(0)] ").unwrap_or(t);
        let t = t.strip_prefix("let ")?;
        t.strip_prefix("mut ").unwrap_or(t)
    } else {
        t
    };
    let (name, value) = t.strip_suffix(';')?.split_once(" = ")?;
    let ident = !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.starts_with(|c: char| c.is_ascii_digit());
    if !ident || name == "temp" {
        return None;
    }
    Some((name, value.parse().ok()?))
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The code of `line` before any `//` comment.
fn code_of(line: &str) -> &str {
    line.split("//").next().unwrap_or(line)
}

/// Each binding in `text` that [`SpriteIndex`] rewrites.
pub(super) fn sprite_index_rewrites(text: &str) -> Vec<SpriteIndex> {
    // Scopes are read from indentation, so a block comment (which may hide a pair, or end a
    // scope early) leaves the text alone.
    if !text.contains(".sprite_flags[") || text.contains("/*") {
        return Vec::new();
    }
    let mut starts = vec![0usize];
    starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    let lines: Vec<&str> = text.split('\n').collect();
    let span = |first: usize, last: usize| starts[first]..starts[last] + lines[last].len();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some((name, index)) = index_value(line, true) else {
            continue;
        };
        // Pinned to `temp[0]` (the register the store reads, on the `let`'s line or the one
        // before) or not pinned at all.
        let first = match i.checked_sub(1).map(|p| lines[p].trim()) {
            _ if line.trim_start().starts_with("#[") => i,
            Some("#[temp(0)]") => i - 1,
            Some(p) if super::late_forms::attributes_only(p) => continue,
            _ => i,
        };
        let indent = indent_of(line);
        let end = lines[i + 1..]
            .iter()
            .position(|l| {
                let t = l.trim();
                !t.is_empty() && !t.starts_with("//") && indent_of(l) < indent
            })
            .map_or(lines.len(), |p| i + 1 + p);
        // The store is the next statement: the next line, the statement of a one-line
        // `unsafe { }` block there, or the first of an `unsafe` block opening there (a store
        // through `stack_obj`).
        let next = lines.get(i + 1).map_or("", |l| l.trim());
        let one_line = next
            .strip_prefix("unsafe { ")
            .and_then(|r| r.strip_suffix(" }"));
        let at = if next == "unsafe {" { i + 2 } else { i + 1 };
        let store_line = one_line.unwrap_or(lines.get(at).copied().unwrap_or(""));
        let Some((handle, value)) = sprite_store(store_line, name) else {
            continue;
        };
        let store_indent = if at == i + 1 { indent } else { indent + 4 };
        if indent_of(lines[at]) != store_indent {
            continue;
        }
        let pad = " ".repeat(store_indent);
        let store = format!("{handle}.sprite_flags[{index}] = {value};");
        let mut edits = if at == i + 1 {
            vec![Rewrite {
                range: span(first, at),
                text: match one_line {
                    Some(_) => format!("{pad}unsafe {{ {store} }}"),
                    None => format!("{pad}{store}"),
                },
            }]
        } else {
            vec![
                Rewrite {
                    range: starts[first]..starts[i + 1],
                    text: String::new(),
                },
                Rewrite {
                    range: span(at, at),
                    text: format!("{pad}{store}"),
                },
            ]
        };
        let mut k = at + 1;
        let mut ok = true;
        while k < end {
            if !names_word(code_of(lines[k]), name) {
                k += 1;
                continue;
            }
            let pair = index_value(lines[k], false)
                .filter(|(n, _)| *n == name)
                .zip(lines.get(k + 1).and_then(|l| sprite_store(l, name)))
                .filter(|_| k + 1 < end && indent_of(lines[k + 1]) == indent_of(lines[k]));
            let Some(((_, index), (handle, value))) = pair else {
                ok = false;
                break;
            };
            let pad = " ".repeat(indent_of(lines[k]));
            edits.push(Rewrite {
                range: span(k, k + 1),
                text: format!("{pad}{handle}.sprite_flags[{index}] = {value};"),
            });
            k += 2;
        }
        if ok {
            out.push(SpriteIndex { edits });
        }
    }
    out
}

impl Model {
    /// Each [`SpriteIndex`] binding written as its literal indexes, kept where the object
    /// builds `recompiled`'s bytes, then (behavioral) where its tree's proof holds.
    pub(super) fn sprite_indexes(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        let todo = sprite_index_rewrites(&text);
        if todo.is_empty() || sims_antics::v2::trial_exhausted() {
            return (text, recompiled, checks);
        }
        let base = text;
        let edits = |g: &[SpriteIndex]| -> Vec<Rewrite> {
            g.iter().flat_map(|s| s.edits.iter().cloned()).collect()
        };
        let ok = |g: &[SpriteIndex]| {
            let t = apply_rewrites(&base, &edits(g));
            self.same_bytes(&t, &recompiled.iff_bytes) && idioms::lint_counts_kept(&base, &t)
        };
        let kept = keep_joint(&todo, &ok, SPRITE_INDEX_BUILDS);
        let text = apply_rewrites(&base, &edits(&kept));
        if !self.behavioral || sims_antics::v2::trial_exhausted() {
            return (text, recompiled, checks);
        }
        // Behavioral: the bindings no byte trial kept (an unpinned one's local goes), each
        // proven in its tree.
        let fixes: Vec<sims_antics_lint::LintFix> = sprite_index_rewrites(&text)
            .into_iter()
            .map(|s| sims_antics_lint::LintFix {
                edits: s
                    .edits
                    .into_iter()
                    .map(|r| sims_antics_lint::TextEdit {
                        start: r.range.start,
                        end: r.range.end,
                        replacement: r.text,
                    })
                    .collect(),
                imports: Vec::new(),
                applicability: sims_antics_lint::Applicability::MachineApplicable,
            })
            .collect();
        self.behavioral_fixes(text, (recompiled, checks), cache, fixes, false)
    }
}
