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
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What [`migrate_dir`] did to one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigratedFile {
    pub path: PathBuf,
    /// Whether its text changed (or, in a dry run, would change).
    pub changed: bool,
    /// Why a file whose v3.0 spelling differs was left as it is: the pack's build does not
    /// read it, and on its own it builds no object or other bytes.
    pub kept_back: Option<String>,
}

/// The v3.0 spelling of a set of files that see each other's items (a pack's sources): the
/// v2 items' migration, then [`cutover_text`] on each file, with the inherit trees of every
/// file in view. The caller checks the bytes.
pub fn migrate_v3_cutover(sources: &[&str]) -> Result<Vec<String>> {
    // The sources are read in the forms v3.0 retired.
    let _legacy = LegacySyntaxGuard::set(true);
    let items = super::migrate::migrate_v3_sources(sources, sources.len() == 1)?;
    let refs: Vec<&str> = items.iter().map(String::as_str).collect();
    cutover_texts(&refs)
}

/// Migrates the pack at `dir` (a directory with a `pack.toml`): every `.antics` file under it
/// is rewritten in its v3.0 form. The rewrite is built from memory and compared with the
/// pack's build before any file is written: when any object, the archive or the sound bank
/// comes out different, or the rewrite does not build, the migration fails and no file is
/// written. A file the pack's build does not read is rewritten only when, built on its own
/// (under the pack's resolver), it builds objects and the same bytes; otherwise it is left as
/// it is ([`MigratedFile::kept_back`]). With `dry_run` the same checks run and no file is
/// written. When no file would change, nothing is built (`check` reports a pack that does not
/// build).
pub fn migrate_dir(dir: &Path, dry_run: bool) -> Result<Vec<MigratedFile>> {
    use super::loader::{SourceOverlay, SourceOverlayGuard};
    use std::sync::{Arc, Mutex, PoisonError};

    // `pack/` names what `pack` names: a symlink is refused either way.
    let dir: PathBuf = dir.components().collect();
    let dir = dir.as_path();
    let meta = std::fs::symlink_metadata(dir)
        .map_err(|e| Error::new(format!("failed to access {}: {e}", dir.display())))?;
    if !meta.file_type().is_dir() {
        return Err(Error::new(
            "not a pack directory (a symlink is not followed)",
        ));
    }
    if !dir.join("pack.toml").is_file() {
        return Err(Error::new(
            "a directory to migrate is a pack (it has no pack.toml)",
        ));
    }
    let files = super::fmt::collect_antics_files(&[dir.to_path_buf()])?;
    let mut canon = Vec::with_capacity(files.len());
    let mut originals = Vec::with_capacity(files.len());
    for f in &files {
        canon.push(
            std::fs::canonicalize(f)
                .map_err(|e| Error::new(format!("failed to resolve {}: {e}", f.display())))?,
        );
        originals.push(read_regular_text(f)?);
    }
    let v2: Vec<usize> = (0..files.len())
        .filter(|&i| super::is_v2_source(&originals[i]))
        .collect();
    let sources: Vec<&str> = v2.iter().map(|&i| originals[i].as_str()).collect();
    let migrated = migrate_v3_cutover(&sources)?;
    let mut out: Vec<MigratedFile> = v2
        .iter()
        .zip(&migrated)
        .map(|(&i, after)| MigratedFile {
            path: files[i].clone(),
            changed: *after != originals[i],
            kept_back: None,
        })
        .collect();
    if out.iter().all(|m| !m.changed) {
        return Ok(out);
    }
    let overlay = |texts: BTreeMap<PathBuf, String>| {
        Arc::new(Mutex::new(SourceOverlay {
            texts,
            read: Default::default(),
        }))
    };
    // The pack as it is (and the files its build reads).
    let as_is = overlay(BTreeMap::new());
    let before = {
        let _legacy = LegacySyntaxGuard::set(true);
        let _overlay = SourceOverlayGuard::set(Some(as_is.clone()));
        compile_v2_pack_dir(dir)
            .map_err(|e| Error::new(format!("the pack does not build as it is: {e}")))?
    };
    let read = std::mem::take(&mut as_is.lock().unwrap_or_else(PoisonError::into_inner).read);
    let mut texts: BTreeMap<PathBuf, String> = out
        .iter()
        .zip(v2.iter().zip(&migrated))
        .filter(|(m, _)| m.changed)
        .map(|(_, (&i, after))| (canon[i].clone(), after.clone()))
        .collect();
    // A file the build does not read: kept when it builds on its own to the same bytes,
    // against the rewrites that are kept; a file kept back can strand one checked against
    // it, so the check runs again until no file is kept back.
    let config = super::PackResolverConfig::from_pack_dir(dir)?;
    let unread: Vec<usize> = (0..out.len())
        .filter(|&n| out[n].changed && !read.contains(&canon[v2[n]]))
        .collect();
    let mut alone_before: BTreeMap<usize, Result<Vec<crate::compile::CompiledObject>>> =
        BTreeMap::new();
    loop {
        let mut kept_back_any = false;
        for &n in &unread {
            if !out[n].changed {
                continue;
            }
            let i = v2[n];
            let name = files[i].display().to_string();
            let before = alone_before.entry(n).or_insert_with(|| {
                let _legacy = LegacySyntaxGuard::set(true);
                let _overlay = SourceOverlayGuard::set(None);
                build_file_with(&name, &originals[i], &config)
            });
            let after = {
                let _legacy = LegacySyntaxGuard::set(false);
                let _overlay = SourceOverlayGuard::set(Some(overlay(texts.clone())));
                build_file_with(&name, &migrated[n], &config)
            };
            let why = match (&*before, after) {
                (Ok(a), Ok(b)) if a.is_empty() && b.is_empty() => {
                    Some("the pack's build does not read it, and it builds no object of its own")
                }
                (Ok(a), Ok(b)) if same_objects(a, &b) => None,
                (Ok(_), Ok(_)) => Some(
                    "the pack's build does not read it, and on its own its v3.0 form builds other bytes",
                ),
                (Err(_), _) => {
                    Some("the pack's build does not read it, and it does not build on its own")
                }
                (Ok(_), Err(_)) => Some(
                    "the pack's build does not read it, and on its own its v3.0 form does not build",
                ),
            };
            if let Some(why) = why {
                out[n].changed = false;
                out[n].kept_back = Some(why.to_owned());
                texts.remove(&canon[i]);
                kept_back_any = true;
            }
        }
        if !kept_back_any {
            break;
        }
    }
    // The rewrite, built from memory as a user build reads it.
    let after = {
        let _legacy = LegacySyntaxGuard::set(false);
        let _overlay = SourceOverlayGuard::set(Some(overlay(texts.clone())));
        compile_v2_pack_dir(dir).map_err(|e| {
            Error::new(format!(
                "the migrated pack does not build: {e}; no file was written"
            ))
        })?
    };
    if let Some(why) = pack_difference(&before, &after) {
        return Err(Error::new(format!("{why}; no file was written")));
    }
    if dry_run {
        return Ok(out);
    }
    // Every target is still the text read, and writable, before the first write.
    for (m, &i) in out.iter().zip(&v2).filter(|(m, _)| m.changed) {
        if read_regular_text(&m.path)? != originals[i] {
            return Err(Error::new(format!(
                "{} changed while it was migrated; no file was written",
                m.path.display()
            )));
        }
        std::fs::OpenOptions::new()
            .write(true)
            .open(&m.path)
            .map_err(|e| {
                Error::new(format!(
                    "cannot write {}: {e}; no file was written",
                    m.path.display()
                ))
            })?;
    }
    let mut written: Vec<usize> = Vec::new();
    for (m, &i) in out.iter().zip(&v2).filter(|(m, _)| m.changed) {
        if let Err(e) = replace_file(&m.path, &texts[&canon[i]]) {
            let mut why = format!("failed to write {}: {e}", m.path.display());
            for &w in &written {
                if let Err(e) = replace_file(&files[w], &originals[w]) {
                    why.push_str(&format!(
                        "; putting {} back failed: {e}",
                        files[w].display()
                    ));
                    return Err(Error::new(why));
                }
            }
            why.push_str("; every file written was put back");
            return Err(Error::new(why));
        }
        written.push(i);
    }
    Ok(out)
}

/// Replaces the file at `path` with `text` whole or not at all: the text is written to a
/// file beside it, which is then renamed over it (the file keeps its permissions).
fn replace_file(path: &Path, text: &str) -> std::io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("no file name"))?
        .to_string_lossy();
    let temp = path.with_file_name(format!(".{name}.migrate-{}", std::process::id()));
    let permissions = std::fs::metadata(path)?.permissions();
    let written = std::fs::write(&temp, text)
        .and_then(|()| std::fs::set_permissions(&temp, permissions))
        .and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        // The temporary file, if any (the file at `path` is untouched).
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// The text of the regular file at `path` (not a symlink).
fn read_regular_text(path: &Path) -> Result<String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| Error::new(format!("failed to stat {}: {e}", path.display())))?;
    if !meta.file_type().is_file() {
        return Err(Error::new(format!(
            "{} is not a regular file (a symlink is not followed)",
            path.display()
        )));
    }
    std::fs::read_to_string(path)
        .map_err(|e| Error::new(format!("failed to read {}: {e}", path.display())))
}

/// Whether two builds of a file are the same objects, byte for byte.
fn same_objects(
    a: &[crate::compile::CompiledObject],
    b: &[crate::compile::CompiledObject],
) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.iff_bytes == y.iff_bytes)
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
    if !same_objects(&before, &now) {
        return Err(Error::new("its v3.0 form builds other bytes"));
    }
    Ok(Some(after))
}

/// Every object `source` builds, on its own.
fn build_file(name: &str, source: &str) -> Result<Vec<crate::compile::CompiledObject>> {
    build_file_with(name, source, &super::PackResolverConfig::default())
}

/// Every object `source` builds, on its own, under `config`.
fn build_file_with(
    name: &str,
    source: &str,
    config: &super::PackResolverConfig,
) -> Result<Vec<crate::compile::CompiledObject>> {
    expand_v2_source_to_objects(name, source, config)?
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
    let out = cutover_text(&items)?;
    // A whole file comes out a whole file (a fragment parses as neither).
    if super::format_v2_source(source).is_ok()
        && let Err(e) = super::format_v2_source(&out)
    {
        return Err(Error::new(format!(
            "its v3.0 spelling does not parse ({e}); the form at fault has no v3.0 spelling the migration writes"
        )));
    }
    Ok(out)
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

    /// Whether token `j` (a name) starts a read of one of its fields: `name.a.b` or
    /// `name.a[i]`, not borrowed `&mut`, not called, not assigned.
    fn field_read(&self, j: usize) -> bool {
        if self.text(j.wrapping_sub(1)) == "mut" {
            return false;
        }
        let mut k = j;
        while self.text(k + 1) == "." && self.toks.get(k + 2).is_some_and(|x| x.ident) {
            k += 2;
            while self.text(k + 1) == "[" {
                let Some(close) = self.partner[k + 1] else {
                    return false;
                };
                k = close;
            }
        }
        k > j
            && !matches!(
                self.text(k + 1),
                "(" | "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "|=" | "&=" | "^=" | "<<=" | ">>="
            )
    }

    /// The body of the `fn` named by token `name`: its `{` and `}`.
    fn fn_body(&self, name: usize) -> Option<(usize, usize)> {
        let close_paren = self.partner[name + 1]?;
        let open = (close_paren..self.toks.len()).find(|&j| matches!(self.text(j), "{" | ";"))?;
        (self.text(open) == "{").then(|| self.partner[open].map(|c| (open, c)))?
    }

    /// The names a `use .. as Alias;` gives: alias -> the name it stands for.
    fn use_aliases(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for u in 0..self.toks.len() {
            if self.text(u) != "use" {
                continue;
            }
            let end = (u..self.toks.len())
                .find(|&j| self.text(j) == ";")
                .unwrap_or(self.toks.len());
            for j in u + 2..end {
                if self.text(j) == "as" && self.toks[j - 1].ident && self.toks[j + 1].ident {
                    out.insert(self.text(j + 1).to_owned(), self.text(j - 1).to_owned());
                }
            }
        }
        out
    }

    /// The `impl` and `trait` blocks: their braces and what `self` is in them.
    fn blocks(&self) -> Vec<Block> {
        let mut out = Vec::new();
        for i in 0..self.toks.len() {
            let kw = self.text(i);
            if !matches!(kw, "impl" | "trait")
                || !matches!(self.text(i.wrapping_sub(1)), "" | "}" | ";" | "]" | "pub")
            {
                continue;
            }
            let Some(open) = (i + 1..self.toks.len()).find(|&j| matches!(self.text(j), "{" | ";"))
            else {
                continue;
            };
            let Some(close) = (self.text(open) == "{")
                .then(|| self.partner[open])
                .flatten()
            else {
                continue;
            };
            let idents: Vec<&str> = (i + 1..open)
                .filter(|&j| self.toks[j].ident)
                .map(|j| self.text(j))
                .collect();
            let owner = if kw == "trait" {
                idents.first().map(|t| Owner::Trait((*t).to_owned()))
            } else if let Some(at) = idents.iter().position(|w| *w == "for") {
                idents.get(at + 1).map(|x| Owner::Type((*x).to_owned()))
            } else {
                idents.first().map(|x| Owner::Type((*x).to_owned()))
            };
            let implements = (kw == "impl")
                .then(|| idents.iter().position(|w| *w == "for"))
                .flatten()
                .and_then(|at| {
                    Some((idents.get(at + 1)?.to_string(), idents.first()?.to_string()))
                });
            if let Some(owner) = owner {
                out.push(Block {
                    open,
                    close,
                    owner,
                    implements,
                });
            }
        }
        out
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

/// The type or trait an `impl` or `trait` block is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Owner {
    /// `impl X { .. }` / `impl T for X { .. }`: `X`.
    Type(String),
    /// `trait T { .. }`.
    Trait(String),
}

/// An `impl` or `trait` block.
struct Block {
    open: usize,
    close: usize,
    owner: Owner,
    /// `impl T for X`: `(X, T)`.
    implements: Option<(String, String)>,
}

/// The block of `blocks` that holds token `k`.
fn block_of(blocks: &[Block], k: usize) -> Option<&Owner> {
    blocks
        .iter()
        .find(|b| b.open < k && k < b.close)
        .map(|b| &b.owner)
}

/// The `context = inherit` trees of a set of files, and which types implement which traits.
#[derive(Default)]
struct InheritTrees {
    /// Tree name -> the blocks that declare one by that name (`None`: no block, a fragment).
    trees: BTreeMap<String, Vec<Option<Owner>>>,
    /// Type -> the traits it implements.
    implements: BTreeMap<String, std::collections::BTreeSet<String>>,
}

impl InheritTrees {
    /// Whether a call of `name` made in `site` calls one of the trees.
    fn calls(&self, name: &str, site: Option<&Owner>) -> bool {
        let Some(owners) = self.trees.get(name) else {
            return false;
        };
        owners.iter().any(|owner| match (owner, site) {
            (None, _) | (_, None) => true,
            (Some(o), Some(s)) if o == s => true,
            (Some(Owner::Trait(t)), Some(Owner::Type(x))) => {
                self.implements.get(x).is_some_and(|ts| ts.contains(t))
            }
            _ => false,
        })
    }
}

/// The contexts of `source` written out in full, each form v3.0 retired in its v3.0
/// spelling (text only; the caller checks the bytes). [`cutover_texts`] for one file.
pub fn cutover_text(source: &str) -> Result<String> {
    cutover_texts(&[source])?
        .pop()
        .ok_or_else(|| Error::new("no file"))
}

/// The contexts of a set of files that see each other's items written out in full, each
/// form v3.0 retired in its v3.0 spelling (text only; the caller checks the bytes):
///
/// - a by-value Sim (`sim: Sim`) becomes `sim: &Sim` in a guard (a method an `#[interaction]`
///   names by `guard = Self::..`) that only reads the Sim's fields, and `sim: &mut Sim`
///   everywhere else;
/// - a `context = inherit` tree takes `me: &mut Actor` as its first parameter, and each call
///   of it (in any of the files, from the type or trait that declares it or a type that
///   implements that trait) passes the caller's runner (`me`, or a Sim tree's Sim) first;
/// - an animation's `X.play_events(|event| { .. });` statement becomes
///   `for event in X.event_param() { .. }`.
pub fn cutover_texts(sources: &[&str]) -> Result<Vec<String>> {
    let by_ref: Vec<String> = sources
        .iter()
        .map(|s| sims_by_reference(s))
        .collect::<Result<_>>()?;
    let mut trees = InheritTrees::default();
    let mut decls = Vec::with_capacity(by_ref.len());
    for text in &by_ref {
        let t = Toks::new(text)?;
        let blocks = t.blocks();
        // `impl Alias for X`, with `use ..::T as Alias;`, implements `T`.
        let aliases = t.use_aliases();
        for b in &blocks {
            if let Some((x, tr)) = &b.implements {
                trees
                    .implements
                    .entry(x.clone())
                    .or_default()
                    .insert(aliases.get(tr).unwrap_or(tr).clone());
            }
        }
        let (edits, names) = inherit_decls(&t);
        for (name, at) in names {
            trees
                .trees
                .entry(name)
                .or_default()
                .push(block_of(&blocks, at).cloned());
        }
        decls.push(edits);
    }
    by_ref
        .iter()
        .zip(decls)
        .zip(sources)
        .map(|((text, edits), source)| {
            let text = inherit_calls(text, edits, &trees)?;
            // A handler inside a handler is rewritten on the next pass.
            let mut text = text;
            for _ in 0..64 {
                let next = play_events_loops(&text)?;
                if next == text {
                    break;
                }
                text = next;
            }
            if text == *source {
                return Ok(text);
            }
            Ok(super::format_v2_source(&text).unwrap_or(text))
        })
        .collect()
}

/// Each `sim: Sim` parameter as `sim: &Sim` (a guard's that only reads its fields) or
/// `sim: &mut Sim`.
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
        let name = t.text(k - 2);
        // A guard that makes any call (which may run on its Sim: `can_afford(..)`, or a
        // method it passes the Sim to) or names its Sim other than to read a field may change
        // it; `&mut Sim` builds the same bytes.
        let reads_only = t
            .enclosing_fn(k)
            .filter(|&f| guards.contains(t.text(f)))
            .and_then(|f| t.fn_body(f))
            .is_some_and(|(open, close)| {
                (open..close).all(|j| {
                    let call = t.toks[j].ident && t.text(j + 1) == "(";
                    !call && (t.text(j) != name || t.field_read(j))
                })
            });
        edits.push(Edit {
            start: t.start(k),
            end: t.end(k),
            text: if reads_only { "&Sim" } else { "&mut Sim" }.to_owned(),
        });
    }
    Ok(apply(source, edits))
}

/// Each `context = inherit` tree with `me: &mut Actor` first: the edits, and each tree's
/// name with the index of its name token.
fn inherit_decls(t: &Toks<'_>) -> (Vec<Edit>, Vec<(String, usize)>) {
    let n = t.toks.len();
    let mut edits = Vec::new();
    let mut trees = Vec::new();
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
        trees.push((t.text(f + 1).to_owned(), f + 1));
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
    (edits, trees)
}

/// `source` with `edits` (its trees' declarations) and each call of one of `trees` made where
/// it calls that tree passing the caller's runner.
fn inherit_calls(source: &str, mut edits: Vec<Edit>, trees: &InheritTrees) -> Result<String> {
    if trees.trees.is_empty() {
        return Ok(apply(source, edits));
    }
    let t = Toks::new(source)?;
    let blocks = t.blocks();
    let n = t.toks.len();
    for k in 2..n {
        if !trees.trees.contains_key(t.text(k)) || t.text(k + 1) != "(" || t.text(k - 1) == "fn" {
            continue;
        }
        if !trees.calls(t.text(k), block_of(&blocks, k)) {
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
        let Some(brace) = t.partner[k + 5] else {
            continue;
        };
        // `|e| { .. })`, or with a trailing comma `|e| { .. },)`: `close` is then the `,`.
        let close = if t.text(brace + 1) == "," && t.text(brace + 2) == ")" {
            brace + 1
        } else {
            brace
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
        let mut chain = if t.text(s) == "let" && t.text(s + 1) == "_" && t.text(s + 2) == "=" {
            s + 3
        } else {
            s
        };
        // The call's last token, past any parentheses around the whole call.
        let mut last = close + 1;
        while t.text(chain) == "(" && t.partner[chain] == Some(last + 1) {
            chain += 1;
            last += 1;
        }
        // Only a statement that is the call (`X.play_events(..);`, `let _ = ..;`, or a
        // block's last expression): a call inside another expression has no loop spelling.
        let mut j = chain;
        let mut plain = j < k - 1;
        while plain && j < k - 1 {
            let w = t.text(j);
            if matches!(w, "(" | "[") {
                j = t.partner[j].map_or(k, |c| c + 1);
                continue;
            }
            plain = (t.toks[j].ident
                && !matches!(
                    w,
                    "let"
                        | "return"
                        | "if"
                        | "else"
                        | "match"
                        | "while"
                        | "for"
                        | "loop"
                        | "break"
                        | "in"
                ))
                || matches!(w, "::" | "." | "<" | ">");
            j += 1;
        }
        if !plain || !matches!(t.text(last + 1), ";" | "}" | "") {
            continue;
        }
        let end = if t.text(last + 1) == ";" {
            t.end(last + 1)
        } else {
            t.end(last)
        };
        let receiver = &t.src[t.start(chain)..t.start(k - 1)];
        let body = &t.src[t.start(k + 5)..t.end(brace)];
        edits.push(Edit {
            start: t.start(s),
            end,
            text: format!("for {} in {receiver}.event_param() {body}", t.text(k + 3)),
        });
    }
    Ok(apply(source, edits))
}
