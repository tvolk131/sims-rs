//! Generated text, the output buffer, and lifecycle headers and raw blocks.

use super::*;

/// What the `.air` build says of a tree header with too few locals, between the count it
/// declares and the count it requires.
pub(super) const LOCALS_SHORT: &str = " locals but requires at least ";

pub(super) fn no_compile(message: &str) -> Error {
    Error::new(format!(
        "decompiled source does not compile even with every tree in 'raw': {}",
        message.lines().next().unwrap_or_default()
    ))
}

// ---------------------------------------------------------------------------------------
// Generation
// ---------------------------------------------------------------------------------------

pub(super) struct StmtRange {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) tree: u16,
    pub(super) stmt: usize,
}

impl Generated {
    /// The tree whose lines include 0-based line `line`.
    pub(super) fn tree_at_line(&self, line: usize) -> Option<u16> {
        self.tree_ranges
            .iter()
            .find(|(_, start, end)| *start <= line && line <= *end)
            .map(|&(id, _, _)| id)
    }
}

pub(super) struct Generated {
    pub(super) text: String,
    pub(super) stmt_ranges: Vec<StmtRange>,
    /// `(tree id, first line, last line)`, 0-based.
    pub(super) tree_ranges: Vec<(u16, usize, usize)>,
    pub(super) raw_counts: BTreeMap<u16, usize>,
    /// Trees that used an extra idiom (see [`Translator::extra`]).
    pub(super) extras: BTreeSet<u16>,
    /// Trees that named a local no builtin addresses (see [`Plan::name_builtin_locals_only`]).
    pub(super) named_other_locals: BTreeSet<u16>,
    /// Trees that read an unnamed local as `local[N]` (see [`read_locals_in_place`]).
    pub(super) local_reads: BTreeSet<u16>,
    /// Trees that wrote an unnamed local as `local[N]` (a subset of `local_reads`).
    pub(super) local_writes: BTreeSet<u16>,
    /// Trees with merged `if` arms (see [`Translator::merge_arms`]).
    pub(super) merged: BTreeSet<u16>,
    /// Trees that named a temps call to a tree with arguments (see [`Plan::keep_temps_raw`]).
    pub(super) temps_named: BTreeSet<u16>,
    /// Trees that wrote a wave 2 spelling (see [`Plan::drop_wave2`]).
    pub(super) wave2: BTreeSet<u16>,
    /// Trees that wrote a wave 3 spelling (see [`Plan::drop_wave3`]).
    pub(super) wave3: BTreeSet<u16>,
    /// Raw-level trees whose lines name BCON entries.
    pub(super) raw_bcons_named: BTreeSet<u16>,
    /// Tree ID -> the tree's text as written without a pin (see [`Plan::pins`]).
    pub(super) tree_texts: BTreeMap<u16, String>,
    /// Trees written with a pin.
    pub(super) pinned: BTreeSet<u16>,
    /// Trees written with `keep_layout` ([`Plan::layouts`]).
    pub(super) layout_kept: BTreeSet<u16>,
    /// Lifecycle blocks and trees without the extra idioms that named their locals.
    pub(super) named_plain: BTreeSet<u16>,
    /// Trees whose hoisted `stack_obj` save was left to v2 although a loop restoring from it
    /// was not written as a `for` loop (see [`Plan::keep_save`]).
    pub(super) saves_dropped: BTreeSet<u16>,
    /// Trees that wrote a `for` loop on `stack_obj` (the zero-local form) and also step
    /// `stack_obj` themselves outside `raw { }` ([`steps_stack_obj`]): v2 runs such a loop
    /// on a local, so [`Plan::no_stack_for`] writes it as the original's loop on the stack
    /// object instead.
    pub(super) stack_for_clash: BTreeSet<u16>,
    /// Trees that wrote a comparison of two literals (see [`Plan::keep_literal_compares`]).
    pub(super) literal_compares: BTreeSet<u16>,
    /// Tree ID -> the locals it declared `ObjectId` (see [`Plan::keep_i16_locals`]).
    pub(super) object_locals: BTreeMap<u16, BTreeSet<i16>>,
    /// 0-based lines holding the `variant` members.
    pub(super) variant_lines: std::ops::Range<usize>,
    /// 0-based lines holding the `strings` members.
    pub(super) strings_lines: std::ops::Range<usize>,
    /// Tree ID -> the statements that wanted an idiom the tree has turned off as a whole
    /// ([`Plan::tree_drops`]): what [`restore_idioms`] may give back.
    pub(super) refused: BTreeMap<u16, BTreeSet<usize>>,
    /// Behavioral mode: tree ID -> the statements that left out a primitive's `padN:` bytes
    /// ([`Translator::pads`]).
    pub(super) pads_omitted: BTreeMap<u16, BTreeSet<usize>>,
}

pub(super) struct Out {
    pub(super) lines: Vec<String>,
    pub(super) indent: usize,
}

impl Out {
    pub(super) fn line(&mut self, text: impl AsRef<str>) {
        let text = text.as_ref();
        if text.is_empty() {
            self.lines.push(String::new());
        } else {
            self.lines
                .push(format!("{}{text}", "    ".repeat(self.indent)));
        }
    }
}

pub(super) fn lifecycle_header(t: &TreeModel, plan: &Plan) -> String {
    let b = &t.original;
    let frame_kind = if b.kind == 0 {
        String::new()
    } else {
        format!(", kind = {}", b.kind)
    };
    format!(
        "#[bhav(id = {}, args = {}, locals = {}, format = {:#06x}, revision = {}{frame_kind})]",
        t.id,
        b.args,
        plan.locals(t),
        b.format,
        b.revision,
    )
}

/// `text` as the inside of a v2 string literal.
pub(super) fn v2_string_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

pub(super) fn hex_u32(v: u32) -> String {
    format!("0x{:04X}_{:04X}", v >> 16, v & 0xFFFF)
}

/// Removes the common leading indentation of `lines` (blank lines ignored).
pub(super) fn dedent(lines: &[&str]) -> Vec<String> {
    let indent_of = |l: &str| l.chars().take_while(|c| c.is_whitespace()).count();
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| indent_of(l))
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            l.chars()
                .skip(indent)
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

/// Byte spans of one written v2 line's tokens (identifiers and numbers, strings, single
/// punctuation), or `None` for a line with a comment.
pub(super) fn ladder_tokens(line: &str) -> Option<Vec<std::ops::Range<usize>>> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let from = i;
        if c == b'"' {
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(b.len());
        } else if c == b'/' && b.get(i + 1).is_some_and(|n| matches!(n, b'/' | b'*')) {
            return None;
        } else if c.is_ascii_alphanumeric() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
        } else {
            i += line[i..].chars().next().map_or(1, char::len_utf8);
        }
        out.push(from..i);
    }
    Some(out)
}

/// Allows `frame_headroom` on a tree whose original already has more nodes or locals than
/// the lint asks for: a faithful lift keeps the original's size. Written between the
/// tree's attribute and its header line, which the lint reports.
pub(super) fn write_frame_allow(out: &mut Out, original: &BhavChunk) {
    if original.instructions.len() > crate::v2::lint::FRAME_NODE_WARN
        || original.locals > crate::v2::lint::FRAME_LOCAL_WARN
    {
        out.line(SIZE_ALLOW);
    }
}

pub(super) fn write_raw_block(out: &mut Out, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    out.line("raw {");
    out.indent += 1;
    for l in lines {
        out.line(explicit_false_exit(l));
    }
    out.indent -= 1;
    out.line("}");
}

/// The value a body that is just `return true;` or `return false;` returns.
/// Whether `text` is one call, `path(args)` (`globals::f(1)`, `sim.debit_funds(5)`), so
/// that `text?` applies `?` to the call. A bitflags test (`x.is_empty()`) reads oddly with
/// `?` and is left alone.
/// `.air` text with the `locals:` count left out of every tree header
/// (`tree ID "label" (.., locals: N, ..) {`), and the count each header declared.
pub(super) fn without_locals(air: &str) -> (String, BTreeMap<u16, u16>) {
    let mut out = String::with_capacity(air.len());
    let mut declared = BTreeMap::new();
    for line in air.split_inclusive('\n') {
        let header = line
            .trim_start()
            .strip_prefix("tree ")
            .and_then(|rest| rest.split_once(' '))
            .and_then(|(id, _)| id.parse::<u16>().ok())
            .and_then(|id| Some((id, line.rfind(" (")?)))
            .and_then(|(id, open)| {
                let head = &line[open..];
                let start = head.find("locals: ")?;
                let digits = head[start + 8..]
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(head.len() - start - 8);
                let end = start + 8 + digits;
                declared.insert(id, head[start + 8..end].parse::<u16>().ok()?);
                // The field with its separator: `, locals: N` or `locals: N, `.
                let (cut_start, cut_end) = if head[..start].ends_with(", ") {
                    (start - 2, end)
                } else if head[end..].starts_with(", ") {
                    (start, end + 2)
                } else {
                    (start, end)
                };
                Some(format!(
                    "{}{}{}",
                    &line[..open],
                    &head[..cut_start],
                    &head[cut_end..]
                ))
            });
        out.push_str(header.as_deref().unwrap_or(line));
    }
    (out, declared)
}

/// Whether a tree's text steps `stack_obj` itself outside its `raw { }` blocks, as the
/// compiler's `explicit_stack_obj` counts (`ExplicitStackOps` with its default settings,
/// `src/v2/lower/ast_facts.rs`): a Set To Next builder stepping the cursor, a Create Object
/// spawning into it, a Find Best Object outside `let Some(..)`, or a Make New Character.
/// Such a tree runs a `for` loop over the lot on a local of its own, not on `stack_obj`.
/// Attributes, comments and string literals are skipped (a label may hold any text).
pub(super) fn steps_stack_obj(text: &str) -> bool {
    let mut raw_depth = 0usize;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("#[") || trimmed.starts_with("//") {
            continue;
        }
        let code = &without_strings(trimmed);
        if raw_depth > 0 || code.starts_with("raw {") || code.ends_with(" raw {") {
            raw_depth += code.matches('{').count();
            raw_depth = raw_depth.saturating_sub(code.matches('}').count());
            continue;
        }
        if (code.contains("SetToNext::")
            && (code.contains(".step()") || code.contains(".step(&mut stack_obj)")))
            || code.contains(".spawn_into_stack()")
            || (code.contains("find_best_object(") && !code.contains("let Some("))
            || code.contains("make_new_character(")
        {
            return true;
        }
    }
    false
}

/// `line` with each string literal's contents removed (the quotes stay), and any `//`
/// comment after the code.
fn without_strings(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            match c {
                '\\' => {
                    chars.next();
                }
                '"' => {
                    in_string = false;
                    out.push(c);
                }
                _ => {}
            }
        } else if c == '"' {
            in_string = true;
            out.push(c);
        } else if c == '/' && chars.clone().next() == Some('/') {
            break;
        } else {
            out.push(c);
        }
    }
    out
}

pub(super) fn is_call_text(text: &str) -> bool {
    let Some(open) = text.find('(') else {
        return false;
    };
    let path = &text[..open];
    if path.is_empty()
        || !path.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        || !path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '.'))
        || path.ends_with("is_empty")
        || !text.ends_with(')')
    {
        return false;
    }
    // The `(` after the path closes at the very end.
    let mut depth = 0usize;
    for (i, c) in text[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return open + i + 1 == text.len();
                }
            }
            '"' => return false,
            _ => {}
        }
    }
    false
}

pub(super) fn single_return(body: &[Stmt]) -> Option<bool> {
    match body {
        [Stmt::Return { target, .. }] => match target {
            Target::ReturnTrue => Some(true),
            Target::ReturnFalse => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// A bare `call N(..);` line in AIR exits the tree false when the call returns false; it
/// is written `if !call N(..) { return false; }`, the same node with the exit spelled out
/// (lint `raw_bare_call_false_exit` asks for it before v2 code).
pub(super) fn explicit_false_exit(line: &str) -> Cow<'_, str> {
    let body = line.trim_start();
    let indent = &line[..line.len() - body.len()];
    match body.strip_suffix(';') {
        Some(call) if call.starts_with("call ") && call.ends_with(')') && !call.contains("->") => {
            Cow::Owned(format!("{indent}if !{call} {{ return false; }}"))
        }
        _ => Cow::Borrowed(line),
    }
}
