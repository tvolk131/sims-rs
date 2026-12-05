//! The v3.0 spelling of v2 items, the fix of the `v3_items` lint (`lint --fix --v3`, and the
//! lift's last pass): each `object "Name" [from T] { .. }` becomes `struct` + `impl Default
//! for` (or `#[derive(Default)]`) + `impl Object for` + `impl [T for] Name`, each `template` a
//! `trait T: Object`, each `bitflags` a `#[bitflags] enum`, each `interaction` / `functional`
//! a method with `#[interaction(..)]` / `#[functional(..)]` (its guard a method `guard =
//! Self::..` names), and each const a SCREAMING_SNAKE name
//! (`docs/decisions/20261205-antics-v3-stage3a-struct-trait-impl-object.md`).
//!
//! The rewrite is textual (comments move with the member they lead) and is only offered
//! where the files build the same bytes; [`migrate_v3_sources`] refuses what it cannot write
//! (a template's `multi_tile` or `variant`, a state of a named type without an initial
//! value, a comment it would lose, ..).

use crate::error::{Error, Result};
use crate::v2::ast::{CATEGORIES, OBJECT_CONSTS, is_reserved_type_name, object_type_ident};
use crate::v2::fmt::{RangeTok, format_v2_source, scan_ranges};
use std::collections::{BTreeMap, BTreeSet};

/// A state of an object or template as written.
#[derive(Debug, Clone)]
struct StateText {
    lead: String,
    /// The comment after it on its line (`" // .."`), or `""`.
    trail: String,
    name: String,
    ty: String,
    slot: Option<u16>,
    init: Option<String>,
}

/// Every template by name: the index of the file declaring it, its states and its consts.
type Templates = BTreeMap<String, (usize, Vec<StateText>, BTreeSet<String>)>;

/// Whether an initial value is a literal (`true`, `false`, a number, a negative number).
fn is_literal(v: &str) -> bool {
    let v = v.trim();
    let digits = v.strip_prefix('-').unwrap_or(v).trim_start();
    matches!(v, "true" | "false")
        || digits.chars().next().is_some_and(|c| c.is_ascii_digit())
            && digits
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// One source being migrated.
struct File<'a> {
    src: &'a str,
    toks: Vec<RangeTok>,
}

impl File<'_> {
    /// The text of token `i` (empty past the end: a fragment may stop anywhere).
    fn text(&self, i: usize) -> &str {
        self.toks.get(i).map_or("", |t| t.text.as_str())
    }

    /// The source of tokens `first..=last` (empty when they are out of order or past the end).
    fn slice(&self, first: usize, last: usize) -> &str {
        match (self.toks.get(first), self.toks.get(last)) {
            (Some(a), Some(b)) if a.start <= b.end => &self.src[a.start..b.end],
            _ => "",
        }
    }

    /// The comments before token `i` (after token `i - 1`, or `from`).
    fn lead(&self, i: usize, from: usize) -> String {
        let start = if i == 0 {
            from
        } else {
            self.toks[i - 1].end.max(from)
        };
        let mut gap = &self.src[start..self.toks[i].start];
        // A comment on the line of the token before belongs to that token (see `trail`).
        if i > 0 && self.toks[i - 1].end > from {
            gap = gap.find('\n').map_or("", |n| &gap[n..]);
        }
        lead_comments(gap)
    }

    /// The comment on the line of token `last` after it (`" // .."`), or `""`.
    fn trail(&self, last: usize) -> String {
        let end = self.toks.get(last + 1).map_or(self.src.len(), |t| t.start);
        let gap = &self.src[self.toks[last].end..end];
        let line = gap.split('\n').next().unwrap_or("").trim();
        if line.starts_with("//") {
            format!(" {line}")
        } else {
            String::new()
        }
    }

    /// Whether a blank line comes between token `i` and the token before it.
    fn blank_before(&self, i: usize, from: usize) -> bool {
        let start = if i == 0 {
            from
        } else {
            self.toks[i - 1].end.max(from)
        };
        let gap = &self.src[start..self.toks[i].start];
        let mut lines = gap.split('\n');
        lines.next();
        let mut inner: Vec<&str> = lines.collect();
        inner.pop();
        inner.iter().any(|l| l.trim().is_empty())
    }

    /// The token closing the bracket token `open` opens.
    fn partner(&self, open: usize) -> Result<usize> {
        let mut depth = 0i32;
        for i in open..self.toks.len() {
            match self.text(i) {
                "{" | "(" | "[" | "#[" => depth += 1,
                "}" | ")" | "]" => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(i);
                    }
                }
                _ => {}
            }
        }
        Err(Error::new("unbalanced brackets"))
    }

    /// The members between tokens `lo..hi` as `(first, last)` token ranges: each ends at a
    /// `;` or at a `}` closing a block (with a `;` after it).
    fn members(&self, lo: usize, hi: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut i = lo;
        while i < hi {
            let first = i;
            let mut depth = 0i32;
            loop {
                match self.text(i) {
                    "{" | "(" | "[" | "#[" => depth += 1,
                    "}" | ")" | "]" => depth -= 1,
                    _ => {}
                }
                let t = self.text(i);
                if depth <= 0 && (t == ";" || t == "}") {
                    if t == "}" && i + 1 < hi && self.text(i + 1) == ";" {
                        i += 1;
                    }
                    break;
                }
                if i + 1 >= hi {
                    break;
                }
                i += 1;
            }
            out.push((first, i));
            i += 1;
        }
        out
    }

    /// The token after a member's attributes and `pub`.
    fn after_attrs(&self, first: usize, last: usize) -> Result<usize> {
        let mut k = first;
        while k <= last && self.text(k) == "#[" {
            k = self.partner(k)? + 1;
        }
        if k <= last && self.text(k) == "pub" {
            k += 1;
        }
        if k > last {
            return Err(Error::new("a member of attributes alone"));
        }
        Ok(k)
    }

    /// Splits tokens `lo..hi` at top-level commas.
    fn split_commas(&self, lo: usize, hi: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut depth = 0i32;
        let mut start = lo;
        for i in lo..hi {
            match self.text(i) {
                "{" | "(" | "[" | "#[" => depth += 1,
                "}" | ")" | "]" => depth -= 1,
                "," if depth == 0 => {
                    if start < i {
                        out.push((start, i - 1));
                    }
                    start = i + 1;
                }
                _ => {}
            }
        }
        if start < hi {
            out.push((start, hi - 1));
        }
        out
    }
}

/// The comment lines of the trivia `s`, trimmed, or "" when it holds none.
fn lead_comments(s: &str) -> String {
    let mut out = Vec::new();
    for line in s.lines() {
        let l = line.trim();
        if !l.is_empty() {
            out.push(l);
        }
    }
    if out.is_empty() {
        String::new()
    } else {
        format!("{}\n", out.join("\n"))
    }
}

/// Whether `name` is written SCREAMING_SNAKE already.
fn is_screaming(name: &str) -> bool {
    name.chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// SCREAMING_SNAKE spelling of a snake_case or camelCase name.
fn screaming(name: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if c.is_ascii_uppercase() && prev_lower {
            out.push('_');
        }
        prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        out.push(c.to_ascii_uppercase());
    }
    out
}

/// Words a generated method name avoids.
const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for",
    "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
    "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where",
    "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final", "macro",
    "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "raw", "defer", "with",
    "sim", "me",
];

/// The snake_case method name of an interaction label.
fn method_name(label: &str) -> String {
    let mut out = String::new();
    for c in label.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) || KEYWORDS.contains(&&*out)
    {
        out = format!("interaction_{out}");
        while out.ends_with('_') {
            out.pop();
        }
    }
    out
}

/// A string literal's value (the escapes `\"` and `\\`).
fn unquote(lit: &str) -> String {
    let inner = lit
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(lit);
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(n) = chars.next()
        {
            out.push(n);
        } else {
            out.push(c);
        }
    }
    out
}

/// The struct name of an object named `name`.
pub(crate) fn struct_name(name: &str) -> String {
    let ident = object_type_ident(name);
    if ident.starts_with(|c: char| c.is_ascii_digit()) || is_reserved_type_name(&ident) {
        format!("Object{ident}")
    } else {
        ident
    }
}

/// The v3.0 spelling of one file whose templates' objects are all in it, or `None` when it
/// has no v2 item (or its v2 items cannot be written).
pub(crate) fn migrate_v3_file(source: &str) -> Result<Option<String>> {
    let out = migrate_v3_sources(&[source], true)?
        .pop()
        .ok_or_else(|| Error::new("no file"))?;
    Ok((out != format_v2_source(source)?).then_some(out))
}

/// The line and column of the first v2 item (`object`, `template` or `bitflags`) of `source`.
pub(crate) fn first_v2_item(source: &str) -> Option<(usize, usize)> {
    let toks = scan_ranges(source).ok()?;
    let f = File { src: source, toks };
    for (first, last) in f.members(0, f.toks.len()) {
        let k = f.after_attrs(first, last).ok()?;
        if matches!(f.text(k), "object" | "template" | "bitflags") {
            let before = &source[..f.toks[k].start];
            let line = before.matches('\n').count() + 1;
            let column = before.len() - before.rfind('\n').map_or(0, |i| i + 1) + 1;
            return Some((line, column));
        }
    }
    None
}

/// The v3.0 spelling of a set of files that see each other's templates (a pack's sources),
/// each file in its turn; the caller checks that they build the same bytes.
pub fn migrate_v3_pack(sources: &[&str]) -> Result<Vec<String>> {
    migrate_v3_sources(sources, false)
}

/// The v3.0 spelling of `sources` (one set of files that see each other's templates), or why
/// it cannot be written. A file without v2 items comes back unchanged. With `single_file`,
/// the set is one file whose `pub` items other files may use: a `pub template` (other files'
/// objects keep its states) and the `pub` consts keep their spelling.
pub(crate) fn migrate_v3_sources(sources: &[&str], single_file: bool) -> Result<Vec<String>> {
    let files: Vec<File<'_>> = sources
        .iter()
        .map(|src| {
            Ok(File {
                src,
                toks: scan_ranges(src)?,
            })
        })
        .collect::<Result<_>>()?;
    // Every template's states, by name, and the templates some object derives from.
    let mut templates: Templates = BTreeMap::new();
    let mut derived: BTreeSet<String> = BTreeSet::new();
    for (at, f) in files.iter().enumerate() {
        for (first, last) in f.members(0, f.toks.len()) {
            let k = f.after_attrs(first, last)?;
            if f.text(k) == "object" && k + 3 <= last && f.text(k + 2) == "from" {
                derived.insert(f.text(k + 3).to_owned());
            }
            if f.text(k) == "template" {
                let name = f.text(k + 1).to_owned();
                let open = k + 2;
                let close = f.partner(open)?;
                let mut states = Vec::new();
                let mut consts = BTreeSet::new();
                for (mf, ml) in f.members(open + 1, close) {
                    let mk = f.after_attrs(mf, ml)?;
                    match f.text(mk) {
                        "state" => states.push(state_text(f, mf, ml, f.toks[open].end)?),
                        "const" if mk < ml => {
                            consts.insert(f.text(mk + 1).to_owned());
                        }
                        _ => {}
                    }
                }
                if templates
                    .insert(name.clone(), (at, states, consts))
                    .is_some()
                {
                    return Err(Error::new(format!("two templates named '{name}'")));
                }
            }
        }
    }
    // A trait has no fields: a template's states live in its objects' structs, so a
    // template no object derives from would lose them.
    if let Some((name, _)) = templates
        .iter()
        .find(|(name, (_, states, _))| !states.is_empty() && !derived.contains(*name))
    {
        return Err(Error::new(format!(
            "template '{name}' has states but no object derives from it: a trait has no fields to keep them"
        )));
    }
    let mut out = Vec::with_capacity(files.len());
    let mut renames: BTreeMap<String, String> = BTreeMap::new();
    let mut keep: BTreeSet<String> = BTreeSet::new();
    for (at, f) in files.iter().enumerate() {
        let (text, file_consts) = migrate_file(f, at, &templates, single_file)?;
        for (name, is_pub) in file_consts {
            if single_file && is_pub {
                keep.insert(name);
            } else if !is_screaming(&name) {
                renames.insert(name.clone(), screaming(&name));
            }
        }
        out.push(text);
    }
    for k in &keep {
        renames.remove(k);
    }
    let formatted: Vec<String> = out
        .iter()
        .map(|t| format_v2_source(t))
        .collect::<Result<_>>()?;
    let renamed = rename_consts(&formatted, &renames)?;
    // Every comment of a source survives, once.
    for (before, after) in sources.iter().zip(&renamed) {
        if comments(before)? != comments(after)? {
            return Err(Error::new(
                "a comment would be lost or moved out of its file",
            ));
        }
    }
    Ok(renamed)
}

/// The comments of `src` (outside `raw` blocks, whose text is kept), trimmed and sorted.
fn comments(src: &str) -> Result<Vec<String>> {
    let toks = scan_ranges(src)?;
    let mut out = Vec::new();
    let mut at = 0;
    for t in toks
        .iter()
        .map(|t| (t.start, t.end))
        .chain([(src.len(), src.len())])
    {
        for line in src[at..t.0].lines() {
            let l = line.trim();
            if !l.is_empty() {
                out.push(l.to_owned());
            }
        }
        at = t.1;
    }
    out.sort();
    Ok(out)
}

/// One file's v3.0 text (unformatted) and the consts it declares (`pub` or not).
fn migrate_file(
    f: &File<'_>,
    file_idx: usize,
    templates: &Templates,
    single_file: bool,
) -> Result<(String, Vec<(String, bool)>)> {
    let mut consts = Vec::new();
    collect_consts(f, 0, f.toks.len(), false, &mut consts)?;
    // An object's `enum` / `bitflags` members become file items when the object is the
    // file's only item that could declare or see another type of that name.
    let mut items = 0usize;
    for (first, last) in f.members(0, f.toks.len()) {
        let k = f.after_attrs(first, last)?;
        items += usize::from(matches!(
            f.text(k),
            "object" | "template" | "enum" | "bitflags" | "struct" | "trait" | "impl" | "type"
        ));
    }
    let hoist = items == 1;
    let mut out = String::new();
    let mut at = 0usize;
    for (first, last) in f.members(0, f.toks.len()) {
        let k = f.after_attrs(first, last)?;
        let is_pub = k > first && f.text(k - 1) == "pub";
        let replacement = match f.text(k) {
            "bitflags" => {
                let head = f.toks[if is_pub { k - 1 } else { k }].start;
                Some(format!(
                    "{}#[bitflags]\n{}enum{}",
                    &f.src[f.toks[first].start..head],
                    if is_pub { "pub " } else { "" },
                    &f.src[f.toks[k].end..f.toks[last].end]
                ))
            }
            "template" => {
                if single_file && is_pub {
                    return Err(Error::new(
                        "a 'pub template' is migrated with the files of its objects",
                    ));
                }
                Some(migrate_template(f, first, k, last, is_pub)?)
            }
            "object" => Some(migrate_object(
                f, file_idx, first, k, last, templates, hoist,
            )?),
            _ => None,
        };
        if let Some(r) = replacement {
            out.push_str(&f.src[at..f.toks[first].start]);
            out.push_str(&r);
            at = f.toks[last].end;
        }
    }
    out.push_str(&f.src[at..]);
    Ok((out, consts))
}

/// The consts declared in tokens `lo..hi` (and nested `mod`, `template` and `object`
/// bodies), with whether each is exported: `pub` itself, or in a `pub` module (`in_pub`)
/// whose entries other files name.
fn collect_consts(
    f: &File<'_>,
    lo: usize,
    hi: usize,
    in_pub: bool,
    out: &mut Vec<(String, bool)>,
) -> Result<()> {
    for (first, last) in f.members(lo, hi) {
        let k = f.after_attrs(first, last)?;
        let is_pub = in_pub || (k > first && f.text(k - 1) == "pub");
        match f.text(k) {
            "const" if k < last && f.toks[k + 1].ident => {
                // A sound named by default after its const keeps the name.
                let body = f.slice(k, last);
                let implicit_wav = (body.contains("Sound::preset(") && !body.contains(','))
                    || (body.contains("Sound::fwav(") && !body.contains('"'));
                if !implicit_wav {
                    out.push((f.text(k + 1).to_owned(), is_pub));
                }
            }
            "mod" | "template" | "object" | "extern" => {
                if let Some(open) = (k..=last).find(|&i| f.text(i) == "{") {
                    let close = f.partner(open)?;
                    let exported = is_pub && matches!(f.text(k), "mod" | "extern");
                    collect_consts(f, open + 1, close, exported, out)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// A `state` member as written.
fn state_text(f: &File<'_>, first: usize, last: usize, from: usize) -> Result<StateText> {
    let mut slot = None;
    let mut k = first;
    while f.text(k) == "#[" {
        let close = f.partner(k)?;
        if f.text(k + 1) == "slot" && close == k + 5 && f.text(k + 2) == "(" {
            slot = Some(
                f.text(k + 3)
                    .replace('_', "")
                    .parse::<u16>()
                    .map_err(|_| Error::new("a state slot that is no number"))?,
            );
        } else {
            return Err(Error::new("a state attribute other than '#[slot(N)]'"));
        }
        k = close + 1;
    }
    if f.text(k) != "state" || f.text(k + 2) != ":" {
        return Err(Error::new("an unexpected state shape"));
    }
    let name = f.text(k + 1).to_owned();
    let ty = f.text(k + 3).to_owned();
    let init = match f.text(k + 4) {
        "=" => Some(f.slice(k + 5, last - 1).to_owned()),
        ";" => None,
        _ => return Err(Error::new("a state type of several tokens")),
    };
    Ok(StateText {
        lead: f.lead(first, from),
        trail: f.trail(last),
        name,
        ty,
        slot,
        init,
    })
}

/// The `{` opening an item's body after token `k`.
fn body_open(f: &File<'_>, k: usize, last: usize) -> Result<usize> {
    (k..=last)
        .find(|&i| f.text(i) == "{")
        .ok_or_else(|| Error::new("an item without a body"))
}

/// The names `fn` declares in tokens `lo..hi`.
fn fn_names(f: &File<'_>, lo: usize, hi: usize) -> BTreeSet<String> {
    (lo..hi.saturating_sub(1))
        .filter(|&i| f.text(i) == "fn" && f.toks[i + 1].ident)
        .map(|i| f.text(i + 1).to_owned())
        .collect()
}

/// A name for a generated method: `base`, or `base_2`, .. when taken.
fn fresh(base: &str, taken: &mut BTreeSet<String>) -> String {
    let mut name = base.to_owned();
    let mut n = 2;
    while taken.contains(&name) {
        name = format!("{base}_{n}");
        n += 1;
    }
    taken.insert(name.clone());
    name
}

/// The members of an `object` / `template` body sorted by where they go.
#[derive(Default)]
struct Members {
    states: Vec<StateText>,
    /// `impl Object for` consts.
    meta: Vec<String>,
    /// The catalog variants, as `Variant { name: "..", .. }` entries of `VARIANTS`.
    variants: Vec<String>,
    /// The hooks of `impl Object { .. }`, as written inside it.
    hooks: String,
    /// The `enum` / `bitflags` members, as `#[bitflags] enum` / `enum` items.
    types: Vec<String>,
    /// The other members, in order, each after the separator its source had (`"\n\n"` after
    /// a blank line, else `"\n"`).
    rest: Vec<String>,
}

impl Members {
    /// `rest` as a block body: the members with their source's blank lines between them.
    fn rest_text(&self) -> String {
        let mut out = String::new();
        for (i, r) in self.rest.iter().enumerate() {
            out.push_str(if i == 0 {
                r.trim_start_matches('\n')
            } else {
                r
            });
        }
        out
    }
}

fn sort_members(f: &File<'_>, open: usize, close: usize) -> Result<Members> {
    let mut m = Members::default();
    let mut taken = fn_names(f, open + 1, close);
    for (first, last) in f.members(open + 1, close) {
        let from = f.toks[open].end;
        let lead = f.lead(first, from);
        let trail = f.trail(last);
        let k = f.after_attrs(first, last)?;
        let kw = f.text(k);
        let is_meta = k < last
            && f.text(k + 1) == ":"
            && OBJECT_CONSTS
                .iter()
                .any(|(_, _, field)| *field == kw || kw == "type");
        let rest_before = m.rest.len();
        if kw == "state" {
            m.states.push(state_text(f, first, last, from)?);
        } else if is_meta {
            m.meta
                .push(format!("{lead}{}{trail}", meta_const(f, k, last)?));
        } else if kw == "impl" {
            let iopen = body_open(f, k, last)?;
            let iclose = f.partner(iopen)?;
            if iopen + 1 < iclose {
                let inner_lead = f.lead(iopen + 1, f.toks[iopen].end);
                m.hooks.push_str(&lead);
                m.hooks.push_str(&inner_lead);
                m.hooks
                    .push_str(&f.src[f.toks[iopen + 1].start..f.toks[iclose].start]);
            }
        } else if kw == "interaction" {
            m.rest.push(format!(
                "{lead}{}",
                interaction_method(f, first, k, last, &mut taken, &trail)?
            ));
        } else if kw == "functional" {
            m.rest.push(format!(
                "{lead}{}",
                functional_method(f, first, k, last, &mut taken, &trail)?
            ));
        } else if kw == "variant" && k + 2 <= last && f.text(k + 2) == "{" {
            let fields = block_fields(f, k + 2)?;
            m.variants.push(format!(
                "{lead}Variant {{ name: {}, {} }}",
                f.text(k + 1),
                fields.join(", ")
            ));
            continue;
        } else if kw == "multi_tile" && k < last && f.text(k + 1) == "{" {
            let at = m.meta.len();
            for field in block_fields_ranges(f, k + 1)? {
                let (fk, fl) = field;
                let key = f.text(fk);
                if fk + 2 > fl || !matches!(f.text(fk + 1), ":" | "=") {
                    return Err(Error::new("a 'multi_tile' field without a value"));
                }
                let value = f.slice(fk + 2, fl);
                match key {
                    "master_id" => m.meta.push(format!("const MASTER_ID: u16 = {value};")),
                    "tiles" => m.meta.push(format!("const TILES: &[Tile] = &{value};")),
                    other => {
                        return Err(Error::new(format!("unknown multi_tile field '{other}'")));
                    }
                }
            }
            if let Some(first_meta) = m.meta.get_mut(at) {
                first_meta.insert_str(0, &lead);
            }
            continue;
        } else if matches!(kw, "multi_tile" | "variant") {
            return Err(Error::new(format!("'{kw}' is not migrated")));
        } else if kw == "bitflags" {
            m.types.push(format!(
                "{lead}{}#[bitflags]\nenum{}{trail}",
                &f.src[f.toks[first].start..f.toks[k].start],
                &f.src[f.toks[k].end..f.toks[last].end]
            ));
            continue;
        } else if kw == "enum" {
            m.types
                .push(format!("{lead}{}{trail}", f.slice(first, last)));
            continue;
        } else {
            m.rest
                .push(format!("{lead}{}{trail}", f.slice(first, last)));
        }
        let sep = if f.blank_before(first, from) {
            "\n\n"
        } else {
            "\n"
        };
        if m.rest.len() > rest_before
            && let Some(r) = m.rest.last_mut()
        {
            r.insert_str(0, sep);
        }
    }
    // The comments after the last member stay at the end of the body.
    let from = f.toks[open].end;
    let tail = f.lead(close, from);
    if !tail.is_empty() {
        let sep = if f.blank_before(close, from) {
            "\n\n"
        } else {
            "\n"
        };
        m.rest.push(format!("{sep}{}", tail.trim_end_matches('\n')));
    }
    Ok(m)
}

/// The fields of the `{ .. }` block opening at token `open` (split at top-level `,` / `;`), as
/// token ranges.
fn block_fields_ranges(f: &File<'_>, open: usize) -> Result<Vec<(usize, usize)>> {
    let close = f.partner(open)?;
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = open + 1;
    for i in open + 1..close {
        match f.text(i) {
            "{" | "(" | "[" | "#[" => depth += 1,
            "}" | ")" | "]" => depth -= 1,
            "," | ";" if depth == 0 => {
                if start < i {
                    out.push((start, i - 1));
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < close {
        out.push((start, close - 1));
    }
    Ok(out)
}

/// [`block_fields_ranges`] as source text.
fn block_fields(f: &File<'_>, open: usize) -> Result<Vec<String>> {
    Ok(block_fields_ranges(f, open)?
        .into_iter()
        .map(|(a, b)| f.slice(a, b).to_owned())
        .collect())
}

/// `key: value;` as its `impl Object for` const.
fn meta_const(f: &File<'_>, k: usize, last: usize) -> Result<String> {
    let key = if f.text(k) == "type" {
        "object_type"
    } else {
        f.text(k)
    };
    let &(name, ty, _) = OBJECT_CONSTS
        .iter()
        .find(|(_, _, field)| *field == key)
        .ok_or_else(|| Error::new(format!("no const for '{key}'")))?;
    let end = if f.text(last) == ";" { last - 1 } else { last };
    let mut value = f.slice(k + 2, end).to_owned();
    match key {
        "category" if f.toks[k + 2].ident => {
            let v = f.text(k + 2);
            let v = if v == "general" { "misc" } else { v };
            let (cat, _) = CATEGORIES
                .iter()
                .find(|(c, _)| c.eq_ignore_ascii_case(v))
                .ok_or_else(|| Error::new(format!("unknown category '{v}'")))?;
            value = format!("Category::{cat}");
        }
        "graphics" => value = format!("&{value}"),
        "tiles" => {
            let mut parts = String::from("&");
            let mut at = f.toks[k + 2].start;
            for i in k + 2..=end {
                if f.text(i) == "tile" && f.text(i + 1) == "{" {
                    parts.push_str(&f.src[at..f.toks[i].start]);
                    parts.push_str("Tile");
                    at = f.toks[i].end;
                }
            }
            parts.push_str(&f.src[at..f.toks[end].end]);
            value = parts;
        }
        _ => {}
    }
    Ok(format!("const {name}: {ty} = {value};"))
}

/// The parameters of a `guard(..)` / `run(..)` head with each untyped binding typed: the
/// first a `Sim`, a guard's second its `bool` autonomy flag.
fn typed_params(f: &File<'_>, open: usize, close: usize) -> String {
    let mut out = Vec::new();
    let mut bare = 0;
    for (a, b) in f.split_commas(open + 1, close) {
        let text = f.slice(a, b);
        if a == b && f.toks[a].ident && text != "self" {
            out.push(format!(
                "{text}: {}",
                if bare == 0 { "Sim" } else { "bool" }
            ));
            bare += 1;
        } else {
            if f.text(a) != "&" && f.text(a) != "self" {
                bare += 1;
            }
            out.push(text.to_owned());
        }
    }
    out.join(", ")
}

/// A `guard(..) => e` / `guard(..) { .. }` field at token `k` as a guard method named `name`,
/// and the token after it.
fn guard_method(f: &File<'_>, k: usize, close: usize, name: &str) -> Result<(String, usize)> {
    let popen = k + 1;
    let pclose = f.partner(popen)?;
    let params = typed_params(f, popen, pclose);
    if f.text(pclose + 1) == "=>" {
        let end = f
            .split_commas(pclose + 2, close)
            .first()
            .map(|&(_, b)| b)
            .ok_or_else(|| Error::new("an empty guard"))?;
        Ok((
            format!(
                "fn {name}({params}) -> bool {{\n{}\n}}",
                f.slice(pclose + 2, end)
            ),
            end + 1,
        ))
    } else {
        let bopen = pclose + 1;
        let bclose = f.partner(bopen)?;
        Ok((
            format!("fn {name}({params}) -> bool {}", f.slice(bopen, bclose)),
            bclose + 1,
        ))
    }
}

/// `#[id(N)]` / `#[guard_id(N)]` before an interaction or functional.
fn pinned_ids(f: &File<'_>, first: usize, k: usize) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut i = first;
    while i < k && f.text(i) == "#[" {
        let close = f.partner(i)?;
        let key = f.text(i + 1);
        if !matches!(key, "id" | "guard_id") || close != i + 5 {
            return Err(Error::new("an unexpected interaction attribute"));
        }
        out.push(format!("{key} = {}", f.text(i + 3)));
        i = close + 1;
    }
    Ok(out)
}

/// An `interaction "Label" { .. }` as its `#[interaction]` method (and guard method).
/// `trail` is the member's trailing comment, kept on the method's last line.
fn interaction_method(
    f: &File<'_>,
    first: usize,
    k: usize,
    last: usize,
    taken: &mut BTreeSet<String>,
    trail: &str,
) -> Result<String> {
    let label_tok = f.text(k + 1);
    let label = unquote(label_tok);
    let open = k + 2;
    let close = f.partner(open)?;
    let base = method_name(&label);
    let mut args = vec![label_tok.to_owned()];
    let mut guard = None;
    let mut run = None;
    let mut i = open + 1;
    while i < close {
        if f.text(i) == "," {
            i += 1;
            continue;
        }
        match f.text(i) {
            "guard" => {
                let gname = fresh(&format!("can_{base}"), taken);
                let (text, next) = guard_method(f, i, close, &gname)?;
                guard = Some((gname, text));
                i = next;
            }
            "run" => {
                let popen = i + 1;
                let pclose = f.partner(popen)?;
                let bopen = pclose + 1;
                let bclose = f.partner(bopen)?;
                run = Some((
                    typed_params(f, popen, pclose),
                    f.slice(bopen, bclose).to_owned(),
                ));
                i = bclose + 1;
            }
            key => {
                if f.text(i + 1) != ":" {
                    return Err(Error::new(format!("an interaction field '{key}'")));
                }
                let (_, b) = *f
                    .split_commas(i + 2, close)
                    .first()
                    .ok_or_else(|| Error::new("an empty interaction field"))?;
                args.push(format!("{key} = {}", f.slice(i + 2, b)));
                i = b + 1;
            }
        }
    }
    args.extend(pinned_ids(f, first, k)?);
    let (params, body) = run.ok_or_else(|| Error::new("an interaction without 'run'"))?;
    let mut out = String::new();
    if let Some((gname, _)) = &guard {
        args.push(format!("guard = Self::{gname}"));
    }
    let name = fresh(&base, taken);
    out.push_str(&format!(
        "#[interaction({})]\nfn {name}({params}) {body}{trail}\n",
        args.join(", ")
    ));
    if let Some((_, text)) = guard {
        out.push('\n');
        out.push_str(&text);
        out.push('\n');
    }
    let _ = last;
    Ok(out)
}

/// A `functional kind[(..)] [-> T] { .. }` as its `#[functional]` method (and guard method).
fn functional_method(
    f: &File<'_>,
    first: usize,
    k: usize,
    last: usize,
    taken: &mut BTreeSet<String>,
    trail: &str,
) -> Result<String> {
    let kind = f.text(k + 1).to_owned();
    let mut i = k + 2;
    let mut header_params: Vec<String> = Vec::new();
    let mut shorthand_self = false;
    if f.text(i) == "(" {
        let pclose = f.partner(i)?;
        for (a, b) in f.split_commas(i + 1, pclose) {
            let t = f.slice(a, b);
            if t.ends_with("self") {
                shorthand_self = true;
            }
            header_params.push(t.to_owned());
        }
        i = pclose + 1;
    }
    let ret = if f.text(i) == "->" {
        let open = body_open(f, i, last)?;
        let r = f.slice(i, open - 1).to_owned();
        i = open;
        format!(" {r}")
    } else {
        String::new()
    };
    let open = i;
    let close = f.partner(open)?;
    let mut args = vec![kind.clone()];
    let mut out = String::new();
    let structured = matches!(f.text(open + 1), "score" | "guard" | "run") || open + 1 == close;
    if !structured {
        if !shorthand_self {
            return Err(Error::new("a functional without a receiver"));
        }
        args.extend(pinned_ids(f, first, k)?);
        let name = fresh(&kind, taken);
        out.push_str(&format!(
            "#[functional({})]\nfn {name}({}){ret} {}{trail}\n",
            args.join(", "),
            header_params.join(", "),
            f.slice(open, close)
        ));
        return Ok(out);
    }
    let mut guard = None;
    let mut run = None;
    let mut j = open + 1;
    while j < close {
        match f.text(j) {
            "," => j += 1,
            "score" => {
                let (_, b) = *f
                    .split_commas(j + 2, close)
                    .first()
                    .ok_or_else(|| Error::new("an empty score"))?;
                args.push(format!("score = {}", f.slice(j + 2, b)));
                j = b + 1;
            }
            "guard" => {
                let gname = fresh(&format!("can_{kind}"), taken);
                let (text, next) = guard_method(f, j, close, &gname)?;
                guard = Some((gname, text));
                j = next;
            }
            "run" => {
                let popen = j + 1;
                let pclose = f.partner(popen)?;
                let bopen = pclose + 1;
                let bclose = f.partner(bopen)?;
                run = Some((
                    typed_params(f, popen, pclose),
                    f.slice(bopen, bclose).to_owned(),
                ));
                j = bclose + 1;
            }
            other => return Err(Error::new(format!("a functional field '{other}'"))),
        }
    }
    let (mut params, body) = run.ok_or_else(|| Error::new("a functional without 'run'"))?;
    if !header_params.is_empty() {
        params = format!("{params}, {}", header_params.join(", "));
    }
    if let Some((gname, _)) = &guard {
        args.push(format!("guard = Self::{gname}"));
    }
    args.extend(pinned_ids(f, first, k)?);
    let name = fresh(&kind, taken);
    out.push_str(&format!(
        "#[functional({})]\nfn {name}({params}){ret} {body}{trail}\n",
        args.join(", ")
    ));
    if let Some((_, text)) = guard {
        out.push('\n');
        out.push_str(&text);
        out.push('\n');
    }
    Ok(out)
}

/// A `template` item as its `trait`.
fn migrate_template(
    f: &File<'_>,
    first: usize,
    k: usize,
    last: usize,
    is_pub: bool,
) -> Result<String> {
    let name = f.text(k + 1);
    let open = body_open(f, k, last)?;
    let close = f.partner(open)?;
    // A trait's private `fn init` / `run` / .. is its hook, not a helper.
    for (mfirst, mlast) in f.members(open + 1, close) {
        let mk = f.after_attrs(mfirst, mlast)?;
        if f.text(mk) == "fn"
            && mk < mlast
            && matches!(
                f.text(mk + 1),
                "init" | "run" | "load" | "reset" | "cleanup"
            )
        {
            return Err(Error::new(format!(
                "template '{name}' has a helper 'fn {}': in a trait the name is a lifecycle hook",
                f.text(mk + 1)
            )));
        }
    }
    let m = sort_members(f, open, close)?;
    if !m.variants.is_empty() {
        return Err(Error::new("a template's 'variant' is not migrated"));
    }
    let head = f.toks[if is_pub { k - 1 } else { k }].start;
    let mut out = format!(
        "{}{}trait {name}: Object {{\n",
        &f.src[f.toks[first].start..head],
        if is_pub { "pub " } else { "" }
    );
    for c in &m.meta {
        out.push_str(c);
        out.push('\n');
    }
    for t in &m.types {
        out.push_str(t);
        out.push_str("\n\n");
    }
    out.push_str(&m.hooks);
    out.push('\n');
    out.push_str(&m.rest_text());
    out.push_str("\n}\n");
    Ok(out)
}

/// An `object` item as its struct and impls.
fn migrate_object(
    f: &File<'_>,
    file_idx: usize,
    first: usize,
    k: usize,
    last: usize,
    templates: &Templates,
    hoist: bool,
) -> Result<String> {
    let name_tok = f.text(k + 1);
    let ty = struct_name(&unquote(name_tok));
    let trait_name = if f.text(k + 2) == "from" {
        Some(f.text(k + 3).to_owned())
    } else {
        None
    };
    let open = body_open(f, k, last)?;
    let close = f.partner(open)?;
    let mut m = sort_members(f, open, close)?;
    let mut states = match &trait_name {
        Some(t) => {
            let (home, states, consts) = templates
                .get(t)
                .ok_or_else(|| Error::new(format!("template '{t}' is not among the files")))?;
            // The struct spells a template's states in this file: a type or value named in
            // the template's own file could name something else here (a const of the
            // template is `Self::` the trait's, or this object's override).
            if *home != file_idx
                && let Some(s) = states.iter().find(|s| {
                    !matches!(s.ty.as_str(), "bool" | "i16" | "ObjectId")
                        || s.init
                            .as_deref()
                            .is_some_and(|v| !is_literal(v) && !consts.contains(v.trim()))
                })
            {
                return Err(Error::new(format!(
                    "state '{}' of template '{t}' (another file) has a type or initial value named in that file",
                    s.name
                )));
            }
            states.clone()
        }
        None => Vec::new(),
    };
    states.extend(std::mem::take(&mut m.states));
    if let Some(s) = states.iter().find(|s| s.name.starts_with('_')) {
        return Err(Error::new(format!(
            "state '{}': a struct field named with a leading '_' is padding",
            s.name
        )));
    }
    // The slots `allocate_state_slots` gives: explicit first, then the lowest free in order.
    let mut used: BTreeSet<u16> = states.iter().filter_map(|s| s.slot).collect();
    let mut next = 0u16;
    let mut placed: Vec<(u16, StateText)> = Vec::new();
    for s in states {
        let slot = match s.slot {
            Some(n) => n,
            None => {
                while used.contains(&next) {
                    next += 1;
                }
                used.insert(next);
                next
            }
        };
        placed.push((slot, s));
    }
    // Inits run in declaration order; the struct's order is its slots'.
    let written: Vec<u16> = placed
        .iter()
        .filter(|(_, s)| s.slot.is_none() || s.init.is_some())
        .map(|(n, _)| *n)
        .collect();
    if written.windows(2).any(|w| w[0] > w[1]) {
        return Err(Error::new(
            "states initialized out of slot order (the struct writes them in slot order)",
        ));
    }
    placed.sort_by_key(|(n, _)| *n);
    let mut fields = String::new();
    let mut defaults = Vec::new();
    let mut at = 0u16;
    for (slot, s) in &placed {
        if *slot > at {
            let gap = slot - at;
            if gap == 1 {
                fields.push_str(&format!("_pad_{at}: i16,\n"));
            } else {
                fields.push_str(&format!("_pad_{at}: [i16; {gap}],\n"));
            }
        }
        fields.push_str(&format!("{}{}: {},{}\n", s.lead, s.name, s.ty, s.trail));
        at = slot + 1;
        match (&s.init, s.slot) {
            (Some(init), _) => {
                let init = if f_is_const_ref(init) {
                    format!("Self::{init}")
                } else {
                    init.clone()
                };
                defaults.push(format!("{}: {init}", s.name));
            }
            (None, None) => {
                let zero = match s.ty.as_str() {
                    "bool" => "false".to_owned(),
                    "i16" | "ObjectId" => "0".to_owned(),
                    other => zero_variant(f.src, other).ok_or_else(|| {
                        Error::new(format!(
                            "state '{}' of type '{other}' has no initial value",
                            s.name
                        ))
                    })?,
                };
                defaults.push(format!("{}: {zero}", s.name));
            }
            (None, Some(_)) => {}
        }
    }
    let lead = &f.src[f.toks[first].start..f.toks[k].start];
    let mut out = String::new();
    if hoist {
        for t in &m.types {
            out.push_str(t);
            out.push_str("\n\n");
        }
    }
    out.push_str(lead);
    if defaults.is_empty() {
        out.push_str("#[derive(Default)]\n");
    }
    out.push_str(&format!("struct {ty} {{\n{fields}}}\n\n"));
    if !defaults.is_empty() {
        out.push_str(&format!(
            "impl Default for {ty} {{\nfn default() -> Self {{\nSelf {{ {}, }}\n}}\n}}\n\n",
            defaults.join(", ")
        ));
    }
    out.push_str(&format!(
        "impl Object for {ty} {{\nconst NAME: &str = {name_tok};\n"
    ));
    for meta in &m.meta {
        out.push_str(meta);
        out.push('\n');
    }
    if !m.variants.is_empty() {
        out.push_str("const VARIANTS: &[Variant] = &[\n");
        for v in &m.variants {
            out.push_str(v);
            out.push_str(",\n");
        }
        out.push_str("];\n");
    }
    if !m.hooks.trim().is_empty() {
        out.push('\n');
        out.push_str(&m.hooks);
        out.push('\n');
    }
    out.push_str("}\n");
    if trait_name.is_some() || !m.rest.is_empty() || (!hoist && !m.types.is_empty()) {
        out.push('\n');
        match &trait_name {
            Some(t) => out.push_str(&format!("impl {t} for {ty} {{\n")),
            None => out.push_str(&format!("impl {ty} {{\n")),
        }
        if !hoist {
            for t in &m.types {
                out.push_str(t);
                out.push_str("\n\n");
            }
        }
        out.push_str(&m.rest_text());
        out.push_str("\n}\n");
    }
    Ok(out)
}

/// How a word of a `raw { .. }` block reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RawWord {
    /// A bare name, or one after a table's `Table.` (an uppercase name and a dot).
    Name,
    /// A field (`x.name`) or call (`name(`): never a const the migration renames.
    Other,
}

/// The words of a `raw { .. }` block (byte ranges), outside its comments and strings; not a
/// label (`'name`) or number.
fn raw_words(raw: &str) -> Vec<(usize, usize, RawWord)> {
    let b = raw.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i..].starts_with(b"//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b[i..].starts_with(b"/*") {
            i += 2;
            while i < b.len() && !b[i..].starts_with(b"*/") {
                i += 1;
            }
            i = (i + 2).min(b.len());
            continue;
        }
        if b[i] == b'"' {
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(b.len());
            continue;
        }
        if !(b[i].is_ascii_alphabetic() || b[i] == b'_')
            || (i > 0 && (word(b[i - 1]) || b[i - 1] == b'\''))
        {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && word(b[i]) {
            i += 1;
        }
        let dotted = start > 0 && b[start - 1] == b'.';
        let table = dotted && {
            let mut j = start - 1;
            while j > 0 && word(b[j - 1]) {
                j -= 1;
            }
            j < start - 1 && b[j].is_ascii_uppercase() && (j == 0 || !word(b[j - 1]))
        };
        let kind = if (dotted && !table) || b.get(i) == Some(&b'(') {
            RawWord::Other
        } else {
            RawWord::Name
        };
        out.push((start, i, kind));
    }
    out
}

/// A `raw { .. }` block with its const names renamed (each [`RawWord::Name`] of `active`).
fn rename_in_raw(raw: &str, active: &BTreeMap<&str, &str>) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut at = 0;
    for (start, end, kind) in raw_words(raw) {
        if kind != RawWord::Name {
            continue;
        }
        let Some(new) = active.get(&raw[start..end]) else {
            continue;
        };
        out.push_str(&raw[at..start]);
        out.push_str(new);
        at = end;
    }
    out.push_str(&raw[at..]);
    out
}

/// Whether a state's initial value is one const's name.
/// `Ty::Variant`, the variant of the enum `ty` declared in `src` whose value is 0: the value
/// of a state of that type with no initial value.
fn zero_variant(src: &str, ty: &str) -> Option<String> {
    let mut from = 0;
    while let Some(at) = src[from..].find("enum ") {
        let start = from + at;
        from = start + 5;
        if start > 0 && src[..start].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let rest = src[from..].trim_start();
        let Some(after) = rest.strip_prefix(ty) else {
            continue;
        };
        let Some(body) = after.trim_start().strip_prefix('{') else {
            continue;
        };
        let body = &body[..body.find('}')?];
        let mut next = 0i64;
        for variant in body.split(',') {
            let text: String = variant
                .lines()
                .map(|l| l.split("//").next().unwrap_or(""))
                .collect::<Vec<_>>()
                .join(" ");
            let mut text = text.trim();
            while let Some(rest) = text.strip_prefix("#[") {
                text = rest.split_once(']').map_or("", |(_, r)| r).trim();
            }
            if text.is_empty() {
                continue;
            }
            let (name, value) = match text.split_once('=') {
                Some((n, v)) => (n.trim(), parse_int(v.trim())?),
                None => (text, next),
            };
            if value == 0 {
                return Some(format!("{ty}::{name}"));
            }
            next = value + 1;
        }
        return None;
    }
    None
}

/// An integer literal (decimal or `0x` hex, `_` separators, an optional `-`).
fn parse_int(v: &str) -> Option<i64> {
    let v = v.replace('_', "");
    let (neg, v) = v
        .strip_prefix('-')
        .map_or((false, v.as_str()), |r| (true, r));
    let n = match v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => v.parse().ok()?,
    };
    Some(if neg { -n } else { n })
}

fn f_is_const_ref(init: &str) -> bool {
    let t = init.trim();
    !matches!(t, "true" | "false")
        && t.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `sources` with each const of `renames` spelled its new name, where the name is surely the
/// const: a const also spelled as a field, method, binding, key or attribute argument (or
/// whose new name is taken) keeps its name.
fn rename_consts(sources: &[String], renames: &BTreeMap<String, String>) -> Result<Vec<String>> {
    let scanned: Vec<Vec<RangeTok>> = sources
        .iter()
        .map(|s| scan_ranges(s))
        .collect::<Result<_>>()?;
    let mut blocked: BTreeSet<&str> = BTreeSet::new();
    let mut all_idents: BTreeSet<&str> = BTreeSet::new();
    for toks in &scanned {
        let mut attr_depth = 0usize;
        let mut depth_stack: Vec<bool> = Vec::new();
        for (i, t) in toks.iter().enumerate() {
            match t.text.as_str() {
                "#[" => {
                    depth_stack.push(true);
                    attr_depth += 1;
                }
                "(" | "[" | "{" => depth_stack.push(false),
                ")" | "]" | "}" if depth_stack.pop() == Some(true) => attr_depth -= 1,
                _ => {}
            }
            if !t.ident {
                if t.text.starts_with("raw") {
                    // A raw block's names: a const's new name spelled there would bind to
                    // it, and a const spelled there as a field (a lowercase table's entry)
                    // or call keeps its name.
                    for (start, end, kind) in raw_words(&t.text) {
                        let w = &t.text[start..end];
                        all_idents.insert(w);
                        if kind == RawWord::Other && renames.contains_key(w) {
                            blocked.insert(w);
                        }
                    }
                }
                continue;
            }
            all_idents.insert(&t.text);
            if !renames.contains_key(&t.text) {
                continue;
            }
            let prev = i.checked_sub(1).map(|p| toks[p].text.as_str());
            let next = toks.get(i + 1).map(|n| n.text.as_str());
            let is_decl = prev == Some("const");
            let bad = if attr_depth > 0 {
                // An attribute's name or key; its values may name consts.
                matches!(next, Some("=" | "(")) || prev == Some("#[")
            } else {
                matches!(prev, Some("." | "let" | "mut" | "fn" | "for" | "|"))
                    || next == Some("(")
                    || (next == Some(":") && !is_decl)
                    || (next == Some("=") && !is_decl && prev != Some("::"))
            };
            if bad {
                blocked.insert(&t.text);
            }
        }
    }
    // Two consts whose new names coincide keep their names.
    let mut targets: BTreeMap<&str, usize> = BTreeMap::new();
    for new in renames.values() {
        *targets.entry(new.as_str()).or_default() += 1;
    }
    let active: BTreeMap<&str, &str> = renames
        .iter()
        .filter(|(old, new)| {
            !blocked.contains(old.as_str())
                && !all_idents.contains(new.as_str())
                && targets[new.as_str()] == 1
        })
        .map(|(o, n)| (o.as_str(), n.as_str()))
        .collect();
    let mut out = Vec::with_capacity(sources.len());
    for (src, toks) in sources.iter().zip(&scanned) {
        let mut text = String::with_capacity(src.len());
        let mut at = 0;
        for t in toks {
            if t.ident
                && let Some(new) = active.get(t.text.as_str())
            {
                text.push_str(&src[at..t.start]);
                text.push_str(new);
                at = t.end;
            } else if !t.ident && t.text.starts_with("raw") {
                let renamed = rename_in_raw(&t.text, &active);
                if renamed != t.text {
                    text.push_str(&src[at..t.start]);
                    text.push_str(&renamed);
                    at = t.end;
                }
            }
        }
        text.push_str(&src[at..]);
        out.push(if text == *src {
            text
        } else {
            format_v2_source(&text)?
        });
    }
    Ok(out)
}
