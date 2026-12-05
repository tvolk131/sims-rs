//! `sims-antics migrate`: rewrites the forms v3.0 retired into their v3.0 spelling, a pack (or
//! a single file) at a time, and keeps the rewrite only where it builds the same bytes
//! (`docs/decisions/20261205-antics-v3-stage3b-cutover-and-open-pack.md`).
//!
//! The v2 items (`object`, `template`, `bitflags`, `interaction`, `functional`) become their
//! v3.0 items (the Stage 3A `v3_items` migration); then [`cutover_text`] rewrites each file's
//! by-value Sims, inherit trees and `play_events` handlers. It adds no context and leaves
//! `#[param(N)]` bindings as they are.

use crate::error::{Error, Result};
use crate::v2::fmt::{RangeTok, scan_ranges};
use crate::v2::{
    LegacySyntaxGuard, compile_expanded_v2_object, compile_v2_pack_dir, expand_v2_source_to_objects,
};
use std::path::{Path, PathBuf};

/// What [`migrate_dir`] did to one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigratedFile {
    pub path: PathBuf,
    /// Whether its text changed.
    pub changed: bool,
}

/// The v3.0 spelling of a set of files that see each other's items (a pack's sources): the
/// v2 items' migration, then [`cutover_text`] on each file. The caller checks the bytes.
pub fn migrate_v3_cutover(sources: &[&str]) -> Result<Vec<String>> {
    // The sources are read in the forms v3.0 retired.
    let _legacy = LegacySyntaxGuard::set(true);
    let items = super::migrate::migrate_v3_sources(sources, sources.len() == 1)?;
    items.iter().map(|s| cutover_text(s)).collect()
}

/// Migrates the pack at `dir` (a directory with a `pack.toml`) in place: every `.antics` file
/// under it is rewritten in its v3.0 form, and the pack is built before and after; when any
/// object, the archive or the sound bank comes out different, every file is put back and the
/// migration fails. With `dry_run` no file is written (the check builds the rewrite from a
/// copy of the sources in memory only as far as each file can be built on its own).
pub fn migrate_dir(dir: &Path, dry_run: bool) -> Result<Vec<MigratedFile>> {
    let files = super::fmt::collect_antics_files(&[dir.to_path_buf()])?;
    let mut originals = Vec::with_capacity(files.len());
    for f in &files {
        let text = std::fs::read_to_string(f)
            .map_err(|e| Error::new(format!("failed to read {}: {e}", f.display())))?;
        originals.push(text);
    }
    let v2: Vec<usize> = (0..files.len())
        .filter(|&i| super::is_v2_source(&originals[i]))
        .collect();
    let sources: Vec<&str> = v2.iter().map(|&i| originals[i].as_str()).collect();
    let migrated = migrate_v3_cutover(&sources)?;
    let out: Vec<MigratedFile> = v2
        .iter()
        .zip(&migrated)
        .map(|(&i, after)| MigratedFile {
            path: files[i].clone(),
            changed: *after != originals[i],
        })
        .collect();
    if dry_run || out.iter().all(|m| !m.changed) {
        return Ok(out);
    }
    let before = {
        let _legacy = LegacySyntaxGuard::set(true);
        compile_v2_pack_dir(dir)?
    };
    let write_all = |texts: &mut dyn Iterator<Item = (&PathBuf, &str)>| -> Result<()> {
        for (path, text) in texts {
            std::fs::write(path, text)
                .map_err(|e| Error::new(format!("failed to write {}: {e}", path.display())))?;
        }
        Ok(())
    };
    write_all(
        &mut out
            .iter()
            .zip(&migrated)
            .filter(|(m, _)| m.changed)
            .map(|(m, t)| (&m.path, t.as_str())),
    )?;
    let restore = |why: String| -> Error {
        let back = write_all(
            &mut out
                .iter()
                .zip(&v2)
                .filter(|(m, _)| m.changed)
                .map(|(m, &i)| (&m.path, originals[i].as_str())),
        );
        match back {
            Ok(()) => Error::new(format!("{why}; every file was put back")),
            Err(e) => Error::new(format!("{why}; putting the files back failed: {e}")),
        }
    };
    let after = match compile_v2_pack_dir(dir) {
        Ok(p) => p,
        Err(e) => return Err(restore(format!("the migrated pack does not build: {e}"))),
    };
    if let Some(why) = pack_difference(&before, &after) {
        return Err(restore(why));
    }
    Ok(out)
}

/// Why two builds of one pack differ, or `None` when they are the same bytes.
fn pack_difference(
    a: &crate::compile::CompiledPack,
    b: &crate::compile::CompiledPack,
) -> Option<String> {
    if a.objects.len() != b.objects.len() {
        return Some(format!(
            "the migrated pack builds {} objects, not {}",
            b.objects.len(),
            a.objects.len()
        ));
    }
    for (x, y) in a.objects.iter().zip(&b.objects) {
        if x.slug != y.slug || x.object.iff_bytes != y.object.iff_bytes {
            return Some(format!("object '{}' builds other bytes", x.slug));
        }
    }
    if a.far_bytes != b.far_bytes {
        return Some("the archive builds other bytes".to_owned());
    }
    (a.sounds_wav != b.sounds_wav).then(|| "the sound bank builds other bytes".to_owned())
}

/// Migrates one file that is not in a pack: its v3.0 form, kept only when it builds the
/// same bytes. `None` when it is already written in v3.0.
pub fn migrate_file(name: &str, source: &str) -> Result<Option<String>> {
    let after = migrate_v3_cutover(&[source])?
        .pop()
        .ok_or_else(|| Error::new("no file"))?;
    if after == source {
        return Ok(None);
    }
    let before = {
        let _legacy = LegacySyntaxGuard::set(true);
        build_file(name, source)?
    };
    let now = build_file(name, &after)
        .map_err(|e| Error::new(format!("its v3.0 form does not build: {e}")))?;
    let same = before.len() == now.len()
        && before
            .iter()
            .zip(&now)
            .all(|(a, b)| a.iff_bytes == b.iff_bytes);
    if !same {
        return Err(Error::new("its v3.0 form builds other bytes"));
    }
    Ok(Some(after))
}

/// Every object `source` builds, on its own.
fn build_file(name: &str, source: &str) -> Result<Vec<crate::compile::CompiledObject>> {
    expand_v2_source_to_objects(name, source, &super::PackResolverConfig::default())?
        .into_iter()
        .map(compile_expanded_v2_object)
        .collect()
}

/// The v3.0 spelling of one file, as text only (no build): the v2 items' migration (its
/// `pub` items keep their spelling, as other files may use them), then [`cutover_text`].
/// `sims-antics migrate --text` (a fixture or a fragment of a file).
pub fn migrate_text(source: &str) -> Result<String> {
    let _legacy = LegacySyntaxGuard::set(true);
    let items = match super::migrate::migrate_v3_sources(&[source], true) {
        Ok(mut files) => files.pop().ok_or_else(|| Error::new("no file"))?,
        // A fragment with no v2 item of its own (members, statements) keeps its items.
        Err(_) if super::migrate::first_v2_item(source).is_none() => source.to_owned(),
        Err(e) => return Err(e),
    };
    cutover_text(&items)
}

/// A text edit: the byte range `start..end` replaced by `text`.
struct Edit {
    start: usize,
    end: usize,
    text: String,
}

/// `source` with `edits` (in any order) applied; an edit overlapping an earlier one is
/// dropped.
fn apply(source: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|e| (e.start, e.end));
    let mut out = String::with_capacity(source.len());
    let mut at = 0;
    for e in edits {
        if e.start < at {
            continue;
        }
        out.push_str(&source[at..e.start]);
        out.push_str(&e.text);
        at = e.end;
    }
    out.push_str(&source[at..]);
    out
}

/// The tokens of a source, with the index of each bracket's partner.
struct Toks<'s> {
    src: &'s str,
    toks: Vec<RangeTok>,
    partner: Vec<Option<usize>>,
}

impl<'s> Toks<'s> {
    fn new(src: &'s str) -> Result<Self> {
        let toks = scan_ranges(src)?;
        let mut partner = vec![None; toks.len()];
        let mut stack: Vec<usize> = Vec::new();
        for (i, t) in toks.iter().enumerate() {
            match t.text.as_str() {
                "(" | "[" | "{" | "#[" => stack.push(i),
                ")" | "]" | "}" => {
                    if let Some(o) = stack.pop() {
                        partner[o] = Some(i);
                        partner[i] = Some(o);
                    }
                }
                _ => {}
            }
        }
        Ok(Self { src, toks, partner })
    }

    fn text(&self, i: usize) -> &str {
        self.toks.get(i).map_or("", |t| t.text.as_str())
    }

    fn start(&self, i: usize) -> usize {
        self.toks.get(i).map_or(self.src.len(), |t| t.start)
    }

    fn end(&self, i: usize) -> usize {
        self.toks.get(i).map_or(self.src.len(), |t| t.end)
    }

    /// The innermost `fn` whose signature or body holds token `k`: the index of its name.
    fn enclosing_fn(&self, k: usize) -> Option<usize> {
        let mut best = None;
        for i in 0..k {
            if self.text(i) != "fn" || self.text(i + 2) != "(" {
                continue;
            }
            let Some(close_paren) = self.partner[i + 2] else {
                continue;
            };
            let Some(open) =
                (close_paren..self.toks.len()).find(|&j| matches!(self.text(j), "{" | ";"))
            else {
                continue;
            };
            let end = if self.text(open) == "{" {
                self.partner[open].unwrap_or(open)
            } else {
                open
            };
            if k <= end {
                best = Some(i + 1);
            }
        }
        best
    }

    /// The name of the Sim parameter of the `fn` named by token `name`, if it has one.
    fn sim_param(&self, name: usize) -> Option<String> {
        let open = name + 1;
        let close = self.partner[open]?;
        (open + 1..close).find_map(|j| {
            let sim_after = match self.text(j + 2) {
                "Sim" => true,
                "&" => {
                    self.text(j + 3) == "Sim"
                        || (self.text(j + 3) == "mut" && self.text(j + 4) == "Sim")
                }
                _ => false,
            };
            (self.toks[j].ident && self.text(j + 1) == ":" && sim_after)
                .then(|| self.text(j).to_owned())
        })
    }
}

/// The contexts of `source` written out in full, each form v3.0 retired in its v3.0
/// spelling (text only; the caller checks the bytes):
///
/// - a by-value Sim (`sim: Sim`) becomes `sim: &Sim` in a guard (a method an `#[interaction]`
///   names by `guard = Self::..`) and `sim: &mut Sim` everywhere else;
/// - a `context = inherit` tree takes `me: &mut Actor` as its first parameter, and each call
///   of it passes the caller's runner (`me`, or a Sim tree's Sim) first;
/// - an animation's `X.play_events(|event| { .. })` becomes
///   `for event in X.event_param() { .. }`.
pub fn cutover_text(source: &str) -> Result<String> {
    let text = sims_by_reference(source)?;
    let text = inherit_trees(&text)?;
    let text = play_events_loops(&text)?;
    if text == source {
        return Ok(text);
    }
    Ok(super::format_v2_source(&text).unwrap_or(text))
}

/// Each `sim: Sim` parameter as `sim: &Sim` (a guard's) or `sim: &mut Sim`.
fn sims_by_reference(source: &str) -> Result<String> {
    let t = Toks::new(source)?;
    let mut guards = std::collections::BTreeSet::new();
    for i in 0..t.toks.len() {
        if t.text(i) == "guard"
            && t.text(i + 1) == "="
            && t.text(i + 2) == "Self"
            && t.text(i + 3) == "::"
        {
            guards.insert(t.text(i + 4).to_owned());
        }
    }
    let mut edits = Vec::new();
    for k in 3..t.toks.len() {
        if t.text(k) != "Sim"
            || t.text(k - 1) != ":"
            || !t.toks[k - 2].ident
            || !matches!(t.text(k - 3), "(" | ",")
            || !matches!(t.text(k + 1), "," | ")")
        {
            continue;
        }
        let guard = t
            .enclosing_fn(k)
            .is_some_and(|f| guards.contains(t.text(f)));
        edits.push(Edit {
            start: t.start(k),
            end: t.end(k),
            text: if guard { "&Sim" } else { "&mut Sim" }.to_owned(),
        });
    }
    Ok(apply(source, edits))
}

/// Each `context = inherit` tree with `me: &mut Actor` first, and each call of one passing
/// the caller's runner.
fn inherit_trees(source: &str) -> Result<String> {
    let t = Toks::new(source)?;
    let n = t.toks.len();
    let mut edits = Vec::new();
    let mut trees = std::collections::BTreeSet::new();
    for a in 0..n {
        if t.text(a) != "#[" {
            continue;
        }
        let Some(close) = t.partner[a] else {
            continue;
        };
        // `#[context(inherit)]`, the whole attribute; or `context = inherit` among
        // `#[bhav(..)]`'s arguments, with its comma.
        let whole = t.text(a + 1) == "context" && t.text(a + 3) == "inherit";
        let arg = (a + 1..close).find(|&j| {
            t.text(j) == "context" && t.text(j + 1) == "=" && t.text(j + 2) == "inherit"
        });
        if whole {
            edits.push(Edit {
                start: t.start(a),
                end: t.start(close + 1),
                text: String::new(),
            });
        } else if let Some(j) = arg {
            let (start, end) = if t.text(j - 1) == "(" && t.text(j + 3) == ")" {
                // The only argument: `#[bhav(context = inherit)]` becomes `#[bhav]`.
                (t.start(j - 1), t.end(j + 3))
            } else if t.text(j - 1) == "," {
                (t.end(j - 2), t.end(j + 2))
            } else if t.text(j + 3) == "," {
                (t.start(j), t.start(j + 4))
            } else {
                (t.start(j), t.end(j + 2))
            };
            edits.push(Edit {
                start,
                end,
                text: String::new(),
            });
        } else {
            continue;
        }
        // The tree: the next `fn` after the attribute (and any after it).
        let Some(f) = (close..n).find(|&j| t.text(j) == "fn") else {
            continue;
        };
        let open = f + 2;
        let Some(cp) = (t.text(open) == "(").then(|| t.partner[open]).flatten() else {
            continue;
        };
        // A tree that names its runner already (`me: &Actor` / `me: &mut Actor`) keeps its
        // parameters, and its callers pass it already.
        if t.text(open + 1) == "me" && t.text(open + 2) == ":" {
            continue;
        }
        trees.insert(t.text(f + 1).to_owned());
        // A receiver (`&self`, `&mut self`, `self`) stood in the runner's place.
        match (open + 1..cp).find(|&j| t.text(j) == "self") {
            Some(r) => edits.push(Edit {
                start: t.start(open + 1),
                end: t.end(r),
                text: "me: &mut Actor".to_owned(),
            }),
            None => edits.push(Edit {
                start: t.end(open),
                end: t.end(open),
                text: format!("me: &mut Actor{}", if cp == open + 1 { "" } else { ", " }),
            }),
        }
    }
    if trees.is_empty() {
        return Ok(apply(source, edits));
    }
    for k in 2..n {
        if !trees.contains(t.text(k)) || t.text(k + 1) != "(" || t.text(k - 1) == "fn" {
            continue;
        }
        // `self.t(..)` / `Self::t(..)`: the tree takes no receiver.
        let start = if (t.text(k - 1) == "." && t.text(k - 2) == "self")
            || (t.text(k - 1) == "::" && t.text(k - 2) == "Self")
        {
            t.start(k - 2)
        } else if matches!(t.text(k - 1), "." | "::") {
            continue;
        } else {
            t.start(k)
        };
        let Some(cp) = t.partner[k + 1] else {
            continue;
        };
        let runner = t
            .enclosing_fn(k)
            .and_then(|f| t.sim_param(f))
            .unwrap_or_else(|| "me".to_owned());
        edits.push(Edit {
            start,
            end: t.end(k + 1),
            text: format!(
                "{}({runner}{}",
                t.text(k),
                if cp == k + 2 { "" } else { ", " }
            ),
        });
    }
    Ok(apply(source, edits))
}

/// Each `X.play_events(|event| { .. });` as `for event in X.event_param() { .. }`.
fn play_events_loops(source: &str) -> Result<String> {
    let t = Toks::new(source)?;
    let mut edits = Vec::new();
    for k in 1..t.toks.len() {
        if t.text(k) != "play_events"
            || t.text(k - 1) != "."
            || t.text(k + 1) != "("
            || t.text(k + 2) != "|"
            || t.text(k + 4) != "|"
            || t.text(k + 5) != "{"
        {
            continue;
        }
        let Some(close) = t.partner[k + 5] else {
            continue;
        };
        if t.text(close + 1) != ")" {
            continue;
        }
        // The statement's first token: just after the `;`, `{` or `}` before it at its depth.
        let mut s = k - 1;
        while s > 0 {
            let p = t.text(s - 1);
            if matches!(p, ")" | "]") {
                s = t.partner[s - 1].unwrap_or(s - 1);
                continue;
            }
            if matches!(p, ";" | "{" | "}") {
                break;
            }
            s -= 1;
        }
        let chain = if t.text(s) == "let" && t.text(s + 1) == "_" && t.text(s + 2) == "=" {
            s + 3
        } else {
            s
        };
        let end = if t.text(close + 2) == ";" {
            t.end(close + 2)
        } else {
            t.end(close + 1)
        };
        let receiver = &t.src[t.start(chain)..t.start(k - 1)];
        let body = &t.src[t.start(k + 5)..t.end(close)];
        edits.push(Edit {
            start: t.start(s),
            end,
            text: format!("for {} in {receiver}.event_param() {body}", t.text(k + 3)),
        });
    }
    Ok(apply(source, edits))
}
