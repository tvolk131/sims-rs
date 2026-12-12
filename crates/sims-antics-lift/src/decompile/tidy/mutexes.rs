//! Attribute words used as locks, written as `Mutex<()>` / `Mutex<ObjectId>` fields (v3.2
//! Wave 6D-Lift).
//!
//! A tree that tests a word, leaves when it is set, sets it and clears it on every way out
//! is what `let Some(_guard) = self.f.try_lock() else { .. };` builds (Wave 6D-1): the test,
//! the store of `1` (or of the holder's ID), and the store of `0` the guard's drop emits
//! before each exit. Init clears every mutex word, so does a `reset` hook. [`mutex_fields`]
//! proposes one rewrite per field whose every use in the file has one of those shapes, and
//! [`Model::mutex_locks`] keeps the ones that build the object's bytes, so the source means
//! what the original does. A field is never proposed when the file can reach its word any
//! other way: through another receiver, a numbered `attr[..]` cell (raw blocks included), or
//! a store or read the mutex has no method for.
//!
//! [`Model::mutex_locks`]: super::Model

use super::*;

/// The most builds [`Model::mutex_locks`] spends.
const MUTEX_BUILDS: usize = 8;

/// One field's rewrite: its struct line and every line of the file that uses it, each
/// replaced (`Some`) or deleted (`None`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::decompile) struct MutexField {
    /// The field's name.
    pub field: String,
    /// The field's type as written: `Mutex<()>` or `Mutex<ObjectId>`.
    pub ty: &'static str,
    /// Line edits, by line index.
    pub edits: Vec<(usize, Option<String>)>,
}

/// A struct field of `i16` words: its name, its line, and its first attribute slot (`None`
/// past a field whose size is not known).
struct Field {
    name: String,
    line: usize,
    slot: Option<usize>,
}

/// The fields of the file's first `struct`, in slot order (`name: i16` takes one word,
/// `name: [i16; k]` takes `k`).
fn struct_fields(lines: &[&str]) -> Vec<Field> {
    let Some(open) = lines
        .iter()
        .position(|l| l.starts_with("struct ") && l.ends_with(" {"))
    else {
        return Vec::new();
    };
    let mut fields = Vec::new();
    let mut slot = Some(0usize);
    for (k, line) in lines.iter().enumerate().skip(open + 1) {
        if *line == "}" {
            break;
        }
        let Some((name, ty)) = line
            .trim()
            .strip_suffix(',')
            .and_then(|f| f.split_once(": "))
        else {
            slot = None;
            continue;
        };
        let size = if ty == "i16" {
            Some(1)
        } else {
            ty.strip_prefix("[i16; ")
                .and_then(|n| n.strip_suffix(']'))
                .and_then(|n| n.parse::<usize>().ok())
        };
        if ty == "i16" && is_ident(name) {
            fields.push(Field {
                name: name.to_owned(),
                line: k,
                slot,
            });
        }
        slot = slot.zip(size).map(|(s, n)| s + n);
    }
    fields
}

/// Whether `s` is a plain identifier.
fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `c` may continue an identifier.
fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether the file reaches attribute slot `slot` other than by a field: an `attr[..]` cell
/// whose index is not a number other than `slot` (`None`: any `attr[..]` cell), or any raw
/// `scope(..)` operand, which may name an attribute through a cursor (`scope(22, 0)` is the
/// stack object's slot 0).
fn reaches_slot_by_index(text: &str, slot: Option<usize>) -> bool {
    let word = |at: usize| !text[..at].chars().next_back().is_some_and(ident_char);
    if text.match_indices("scope(").any(|(at, _)| word(at)) {
        return true;
    }
    // `type_attr[..]` is the type's own table, not an instance slot.
    text.match_indices("attr[")
        .filter(|&(at, _)| word(at))
        .any(|(at, _)| {
            let rest = &text[at + "attr[".len()..];
            let index = rest.split(']').next().unwrap_or_default().trim();
            match (index.parse::<usize>(), slot) {
                (Ok(n), Some(s)) => n == s,
                _ => true,
            }
        })
}

/// `line` with each zero test of `self.<name>` written as the mutex's `is_locked()`:
/// `None` when a mention of the field is left that is no such test.
fn locked_tests(line: &str, name: &str) -> Option<String> {
    let place = format!("self.{name}");
    let locked = format!("{place}.is_locked()");
    let forms = [
        (format!("!({place} == 0)"), locked.clone()),
        (format!("!({place} != 0)"), format!("!{locked}")),
        (format!("{place} != 0"), locked.clone()),
        (format!("{place} == 0"), format!("!{locked}")),
    ];
    let mut out = line.to_owned();
    for (from, to) in &forms {
        let mut at = 0;
        while let Some(k) = out[at..].find(from.as_str()).map(|k| at + k) {
            let end = k + from.len();
            // A number such as `0x10` or `05` is not the zero.
            let next_ok = !out[end..].starts_with(|c: char| ident_char(c));
            // An operator binding tighter than the comparison would take the field alone.
            let head = out[..k].trim_end();
            let prev_ok = head.is_empty()
                || ["if", "while", "(", "&&", "||", ",", "!", "return", "{"]
                    .iter()
                    .any(|p| head.ends_with(p))
                || (head.ends_with('=')
                    && !head.ends_with("==")
                    && !head.ends_with("!=")
                    && !head.ends_with("<=")
                    && !head.ends_with(">="));
            let tail = out[end..].trim_start();
            let tail_ok = tail.is_empty()
                || [")", "{", "&&", "||", ";", ","]
                    .iter()
                    .any(|p| tail.starts_with(p));
            if next_ok && prev_ok && tail_ok {
                out.replace_range(k..end, to);
                at = k + to.len();
            } else {
                at = end;
            }
        }
    }
    (!mentions(&out.replace(&locked, ""), name)).then_some(out)
}

/// The value stored by `self.<name> = V;` on `trimmed`.
fn stored<'a>(trimmed: &'a str, name: &str) -> Option<&'a str> {
    trimmed
        .strip_prefix("self.")?
        .strip_prefix(name)?
        .strip_prefix(" = ")?
        .strip_suffix(';')
}

/// Whether `v` names a live object's ID the way `try_lock(holder)` takes one.
fn is_holder(v: &str) -> bool {
    v.strip_suffix(".id").is_some_and(is_ident) && v != "stack_obj.id"
}

/// A tree body: its signature line, its closing line, and its name.
struct Body<'a> {
    open: usize,
    close: usize,
    name: &'a str,
}

/// The trees of the file: each `fn` at the indentation of an `impl` item.
fn bodies<'a>(lines: &[&'a str]) -> Vec<Body<'a>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let sig = fn_signature(line.trim_start());
        let sig = sig.strip_prefix("pub ").unwrap_or(sig);
        if line.starts_with("    ")
            && !line.starts_with("     ")
            && let Some(rest) = sig.strip_prefix("fn ")
            && sig.ends_with('{')
            && let Some(close) = (i + 1..lines.len()).find(|&k| lines[k] == "    }")
        {
            let name = rest.split(['(', '<']).next().unwrap_or_default();
            out.push(Body {
                open: i,
                close,
                name,
            });
            i = close + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// The acquire at `lines[i]`: `if self.f != 0 { EXIT } self.f = V;` (or `if !(self.f ==
/// 0)`), with `EXIT` one `return ..;` / `return;` / `panic!();` line. `(V, end)`: the stored value, and
/// the line past the end of the block the guard's scope fills.
fn acquire_at<'a>(
    lines: &[&'a str],
    i: usize,
    name: &str,
    close: usize,
) -> Option<(&'a str, usize)> {
    let ind = indent_of(lines[i]);
    let t = lines[i].trim_start();
    if t != format!("if self.{name} != 0 {{") && t != format!("if !(self.{name} == 0) {{") {
        return None;
    }
    let exit = lines.get(i + 1)?;
    let e = exit.trim_start();
    if indent_of(exit) != ind + 4
        || !(e.starts_with("return ") || e == "return;" || e == "panic!();")
    {
        return None;
    }
    if lines.get(i + 2)?.get(ind..)? != "}" || indent_of(lines[i + 2]) != ind {
        return None;
    }
    let set = lines.get(i + 3)?;
    if indent_of(set) != ind {
        return None;
    }
    let v = stored(set.trim_start(), name)?;
    let end = (i + 4..close)
        .find(|&k| !lines[k].trim().is_empty() && indent_of(lines[k]) < ind)
        .unwrap_or(close);
    Some((v, end))
}

/// The `Mutex` rewrite of each field of `text` used only as a lock ([`MutexField`]).
pub(in crate::decompile) fn mutex_fields(text: &str) -> Vec<MutexField> {
    let lines: Vec<&str> = text.split('\n').collect();
    if text.contains("impl Default for ") {
        return Vec::new();
    }
    let fields = struct_fields(&lines);
    let trees = bodies(&lines);
    fields
        .iter()
        .filter_map(|f| field_rewrite(&lines, text, f, &trees))
        .collect()
}

/// [`mutex_fields`] for one field.
fn field_rewrite(lines: &[&str], text: &str, f: &Field, trees: &[Body]) -> Option<MutexField> {
    let name = f.name.as_str();
    if reaches_slot_by_index(text, f.slot) {
        return None;
    }
    let mut edits: Vec<(usize, Option<String>)> = Vec::new();
    let mut ty: Option<&'static str> = None;
    let mut covered = vec![false; lines.len()];
    covered[f.line] = true;
    for tree in trees {
        let span = tree.open + 1..tree.close;
        if !span.clone().any(|k| mentions(lines[k], name)) {
            continue;
        }
        // At most one acquire per tree; its scope holds every clear the tree has.
        let mut scope: Option<(usize, usize)> = None;
        let mut k = tree.open + 1;
        while k < tree.close {
            if let Some((v, end)) = acquire_at(lines, k, name, tree.close) {
                if scope.is_some() || span.clone().any(|j| lines[j].contains("_guard")) {
                    return None;
                }
                let kind = if v == "1" {
                    "Mutex<()>"
                } else if is_holder(v) {
                    "Mutex<ObjectId>"
                } else {
                    return None;
                };
                if ty.is_some_and(|t| t != kind) {
                    return None;
                }
                ty = Some(kind);
                let pad = &lines[k][..indent_of(lines[k])];
                let call = if v == "1" {
                    String::new()
                } else {
                    v.to_owned()
                };
                edits.push((
                    k,
                    Some(format!(
                        "{pad}let Some(_guard) = self.{name}.try_lock({call}) else {{"
                    )),
                ));
                edits.push((k + 2, Some(format!("{pad}}};"))));
                edits.push((k + 3, None));
                covered[k..=k + 3].fill(true);
                scope = Some((k + 4, end));
                k += 4;
                continue;
            }
            k += 1;
        }
        for j in span {
            if covered[j] || !mentions(lines[j], name) {
                continue;
            }
            let t = lines[j].trim_start();
            // A clear alone in a block on its line (`p => { self.f = 0; }`, the canonical
            // layout of a block of one statement) leaves the block, empty.
            let (stmt, head) = match t.strip_suffix(" }").and_then(|r| r.split_once(" { ")) {
                Some((head, stmt)) if !head.contains(['{', '}']) => (stmt, Some(head)),
                _ => (t, None),
            };
            if stored(stmt, name) == Some("0") {
                let in_scope = scope.is_some_and(|(a, b)| (a..b).contains(&j));
                // Init and `reset` clear every mutex word themselves, an acquire there or not.
                let lifecycle = matches!(tree.name, "init" | "reset");
                if !(in_scope || lifecycle) {
                    return None;
                }
                let pad = &lines[j][..indent_of(lines[j])];
                edits.push((j, head.map(|head| format!("{pad}{head} {{}}"))));
            } else {
                let new = locked_tests(lines[j], name)?;
                if new != lines[j] {
                    edits.push((j, Some(new)));
                }
            }
            covered[j] = true;
        }
    }
    // Every line naming the field is a tree's or the struct's.
    if lines
        .iter()
        .enumerate()
        .any(|(k, l)| !covered[k] && mentions(l, name))
    {
        return None;
    }
    let ty = ty?;
    edits.push((f.line, Some(format!("    {name}: {ty},"))));
    edits.sort_by_key(|(k, _)| *k);
    Some(MutexField {
        field: name.to_owned(),
        ty,
        edits,
    })
}

/// Whether `line` mentions the word `name`.
fn mentions(line: &str, name: &str) -> bool {
    line.match_indices(name).any(|(at, _)| {
        !line[..at].chars().next_back().is_some_and(ident_char)
            && !line[at + name.len()..]
                .chars()
                .next()
                .is_some_and(ident_char)
    })
}

/// `text` with the rewrites of `found` written.
/// Where more than one field is written, each guard is named for its field
/// (`_occupied_guard`): two guards in one scope may not share a name. A line two fields
/// test (`if self.a != 0 && self.b != 0 {`) takes both fields' `is_locked()` rewrites.
pub(in crate::decompile) fn apply_mutex_fields(text: &str, found: &[MutexField]) -> String {
    let mut edits: BTreeMap<usize, Option<String>> = BTreeMap::new();
    for m in found {
        let named = format!("let Some(_{}_guard) = ", m.field);
        for (k, e) in &m.edits {
            let e = match (edits.get(k), e) {
                // Only zero tests share a line: an acquire, a clear and a struct line each
                // name one field.
                (Some(Some(earlier)), Some(_)) => {
                    Some(locked_tests(earlier, &m.field).unwrap_or_else(|| earlier.clone()))
                }
                _ => e.as_ref().map(|l| {
                    if found.len() > 1 {
                        l.replace("let Some(_guard) = ", &named)
                    } else {
                        l.clone()
                    }
                }),
            };
            edits.insert(*k, e);
        }
    }
    text.split('\n')
        .enumerate()
        .filter_map(|(k, l)| match edits.get(&k) {
            Some(new) => new.as_deref(),
            None => Some(l),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl Model {
    /// The final `text` with each field used only as a lock written as a `Mutex` field
    /// ([`mutex_fields`]), kept where the object builds `recompiled`'s bytes (both modes).
    pub(in crate::decompile) fn mutex_locks(
        &self,
        text: String,
        recompiled: &RecompiledFile,
    ) -> String {
        let found = mutex_fields(&text);
        if found.is_empty() {
            return text;
        }
        let ok = |batch: &[MutexField]| {
            self.same_bytes(&apply_mutex_fields(&text, batch), &recompiled.iff_bytes)
        };
        let kept = keep_joint(&found, &ok, MUTEX_BUILDS);
        if kept.is_empty() {
            text
        } else {
            apply_mutex_fields(&text, &kept)
        }
    }
}
