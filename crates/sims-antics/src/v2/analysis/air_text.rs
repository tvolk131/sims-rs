//! `.air` text helpers: literals, native operands, comments, strings, names and bcon reads.

use super::*;

/// An `.air` integer literal: decimal or `0x` hex, maybe negative, with `_` separators.
pub fn air_literal(v: &str) -> Option<i64> {
    let v = v.trim();
    let (neg, digits) = v.strip_prefix('-').map_or((false, v), |d| (true, d));
    if digits.is_empty() || digits.starts_with(['_', '-', '+']) {
        return None;
    }
    // As the `.air` lexer reads them: digits (and `_` separators) only, so no sign after
    // `0x` or a leading `+`, which Rust's parsers would accept.
    let body = |text: &str, radix: u32| {
        text.starts_with(|c: char| c.is_digit(radix))
            && text.chars().all(|c| c == '_' || c.is_digit(radix))
    };
    let n = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) if body(hex, 16) => i64::from_str_radix(&hex.replace('_', ""), 16).ok()?,
        Some(_) => return None,
        None if body(digits, 10) => digits.replace('_', "").parse().ok()?,
        None => return None,
    };
    if neg { n.checked_neg() } else { Some(n) }
}

/// Whether the operands of raw `.air` primitive `word` (`args` is the text after its name)
/// have a v2 spelling: `name()` for argless ones, otherwise only `key: <literal>` pairs, and
/// none of the flag bits that make the VM read an operand from a local slot.
pub fn native_operands(word: &str, args: &str) -> bool {
    let Some(inner) = args.strip_prefix('(').and_then(|a| a.strip_suffix(')')) else {
        return false;
    };
    let inner = inner.trim();
    if matches!(word, "notify_idle" | "breakpoint") {
        return inner.is_empty();
    }
    let literal = air_literal;
    !inner.is_empty()
        && inner.split(',').all(|arg| {
            let Some((key, value)) = arg.split_once(':') else {
                return false;
            };
            let Some(&(_, _, kind)) = PRIM_OPERANDS
                .iter()
                .find(|(w, k, _)| *w == word && *k == key.trim())
            else {
                return false;
            };
            let value = value.trim();
            match (kind, literal(value)) {
                (Operand::Range(lo, hi), Some(n)) => (lo..=hi).contains(&n),
                // `special_effect` flag 0x20 reads the duration from a local.
                (Operand::Flags(lo, hi), Some(n)) => (lo..=hi).contains(&n) && n & 0x20 == 0,
                (Operand::Bool, None) => matches!(value, "true" | "false"),
                _ => false,
            }
        })
}

/// `.air` text with its whitespace removed, or `None` when whitespace separates two word
/// characters (`1 2`, `scope(1 2, 0)`: two tokens, which removing the space would read as
/// one) or follows a `-` (`- 2`, which the `.air` lexer does not read as `-2`).
pub fn compact_air(text: &str) -> Option<String> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut gap = false;
    for c in text.chars() {
        if c.is_whitespace() {
            gap = true;
            continue;
        }
        // `- 2` is not `-2`: the `.air` lexer reads a sign only next to its digits.
        if gap
            && out
                .chars()
                .last()
                .is_some_and(|p| p == '-' || (word(c) && word(p)))
        {
            return None;
        }
        gap = false;
        out.push(c);
    }
    Some(out)
}

/// What a v2 builtin accepts for one named operand.
#[derive(Clone, Copy)]
enum Operand {
    Range(i64, i64),
    /// A flags operand of `special_effect` (bit `0x20` reads a local).
    Flags(i64, i64),
    Bool,
}

/// `(.air primitive, operand key, what the v2 builtin accepts)`, mirroring the v2 lowering's
/// one-to-one builtins. A key not listed (such as `set_headline`'s `local`) is not judged.
const PRIM_OPERANDS: &[(&str, &str, Operand)] = &[
    ("run_tree_by_name", "table", Operand::Range(0, 65535)),
    ("run_tree_by_name", "index", Operand::Range(0, 255)),
    ("run_tree_by_name", "mode", Operand::Range(0, 255)),
    ("run_tree_by_name", "global", Operand::Bool),
    ("go_to_relative", "location", Operand::Range(-128, 127)),
    ("go_to_relative", "facing", Operand::Range(0, 255)),
    ("go_to_relative", "options", Operand::Range(0, 255)),
    ("manage_inventory", "op", Operand::Range(0, 255)),
    ("manage_inventory", "kind", Operand::Range(0, 255)),
    ("manage_inventory", "flags", Operand::Range(0, 65535)),
    ("manage_inventory", "guid", Operand::Range(0, 0xFFFF_FFFF)),
    // v2 names the target `self` / `stack_obj`, or `0` / `1`.
    ("refresh", "target", Operand::Range(0, 1)),
    ("refresh", "mode", Operand::Range(0, 65535)),
    ("action_string", "table", Operand::Range(0, 65535)),
    ("action_string", "index", Operand::Range(0, 255)),
    ("show_string", "table", Operand::Range(0, 65535)),
    ("show_string", "index", Operand::Range(0, 65535)),
    ("set_headline", "kind", Operand::Range(0, 255)),
    ("set_headline", "index", Operand::Range(0, 255)),
    ("set_headline", "duration", Operand::Range(-32768, 32767)),
    ("set_headline", "options", Operand::Range(0, 65535)),
    ("set_headline", "stack_obj", Operand::Bool),
    ("special_effect", "duration", Operand::Range(-32768, 32767)),
    ("special_effect", "kind", Operand::Range(0, 255)),
    ("special_effect", "size", Operand::Range(0, 255)),
    ("special_effect", "flags", Operand::Flags(0, 255)),
    ("special_effect", "str_index", Operand::Range(0, 255)),
];

/// `.air` text with its comments (`//`, `#`, nested `/* */`) replaced by a space; strings
/// are kept as they are.
/// `code` with its `.air` comments and string literals blanked to spaces.
pub fn air_code_only(code: &str) -> String {
    let mut outside = String::new();
    let (mut quoted, mut escaped) = (false, false);
    for c in blank_air_comments(code).chars() {
        if quoted {
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
            outside.push(if c == '\n' { c } else { ' ' });
        } else {
            quoted = c == '"';
            outside.push(if quoted { ' ' } else { c });
        }
    }
    outside
}

/// The identifier-like words of `.air` text.
/// The names `.air` code may read a v2 constant by: every word except a field (after
/// `.`) and the block's own constant declarations. `const K = ..;` declares the block's
/// own `K`, which every bare `K` in the block then means; `const K.e = ..` declares the
/// block's `K.e` (so `K.e` there is not the v2 `K`, but a bare `K` is); `const[K]` and
/// `x.const` declare nothing.
pub fn air_name_uses(code: &str) -> Vec<&str> {
    let bytes = code.as_bytes();
    let is_word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let prev = |at: usize| code[..at].trim_end().bytes().last();
    let mut words: Vec<(usize, &str)> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if is_word(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_word(bytes[i]) {
                i += 1;
            }
            words.push((start, &code[start..i]));
        } else {
            i += 1;
        }
    }
    // The member after `K.`, if any.
    let member = |at: usize, name: &str| {
        let rest = code[at + name.len()..]
            .trim_start()
            .strip_prefix('.')?
            .trim_start();
        let end = rest.bytes().position(|c| !is_word(c)).unwrap_or(rest.len());
        (end > 0).then(|| &rest[..end])
    };
    let mut own = BTreeSet::new();
    let mut own_members = BTreeSet::new();
    let mut declaring = BTreeSet::new();
    for pair in words.windows(2) {
        let [(keyword_at, keyword), (name_at, name)] = pair else {
            continue;
        };
        // `x.const` is a field, and `const[K]` reads `K`.
        if *keyword != "const" || prev(*keyword_at) == Some(b'.') || prev(*name_at) == Some(b'[') {
            continue;
        }
        declaring.insert(*name_at);
        if let Some(m) = member(*name_at, name) {
            own_members.insert((*name, m));
            continue;
        }
        let rest = code[name_at + name.len()..].trim_start();
        if rest.starts_with('=') && !rest.starts_with("==") {
            own.insert(*name);
        }
    }
    words
        .into_iter()
        .filter(|(at, w)| {
            prev(*at) != Some(b'.')
                && !declaring.contains(at)
                && !own.contains(w)
                && !member(*at, w).is_some_and(|m| own_members.contains(&(*w, m)))
        })
        .map(|(_, w)| w)
        .collect()
}

/// The words of `.air` code (comments and strings already blanked) that follow a `.` or a
/// `::`: fields, and the entries of `Table.entry` / `Table::entry` BCON paths.
pub fn air_members(code: &str) -> Vec<&str> {
    let is_word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !is_word(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && is_word(bytes[i]) {
            i += 1;
        }
        let before = code[..start].trim_end();
        let path = before.ends_with("::") || (before.ends_with('.') && !before.ends_with(".."));
        if path && !bytes[start].is_ascii_digit() {
            out.push(&code[start..i]);
        }
    }
    out
}

pub fn air_words(code: &str) -> impl Iterator<Item = &str> {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
}

/// `code` with its `.air` comments (`# ..`, `// ..`, `/* .. */`, nested) blanked to
/// spaces, newlines kept: the same length, so offsets into it are offsets into `code`.
pub fn blank_air_comments(code: &str) -> String {
    let b = code.as_bytes();
    let mut out = b.to_vec();
    let blank = |out: &mut Vec<u8>, from: usize, to: usize| {
        for c in &mut out[from..to] {
            if *c != b'\n' {
                *c = b' ';
            }
        }
    };
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            b'#' => {
                let end = code[i..].find('\n').map_or(b.len(), |e| i + e);
                blank(&mut out, i, end);
                i = end;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let end = code[i..].find('\n').map_or(b.len(), |e| i + e);
                blank(&mut out, i, end);
                i = end;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                // `.air` block comments do not nest: the first `*/` ends one.
                let start = i;
                let end = code[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
                blank(&mut out, start, end);
                i = end;
            }
            _ => i += 1,
        }
    }
    // Only ASCII bytes were replaced, by ASCII spaces, so whole characters went.
    String::from_utf8(out).unwrap_or_else(|_| code.to_owned())
}

pub fn strip_air_comments(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut chars = code.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push(c);
                let mut escaped = false;
                for s in chars.by_ref() {
                    out.push(s);
                    if escaped {
                        escaped = false;
                    } else if s == '\\' {
                        escaped = true;
                    } else if s == '"' {
                        break;
                    }
                }
            }
            '#' => {
                chars.by_ref().find(|&s| s == '\n');
                out.push('\n');
            }
            '/' if chars.peek() == Some(&'/') => {
                chars.by_ref().find(|&s| s == '\n');
                out.push('\n');
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut depth = 1usize;
                while depth > 0 {
                    match chars.next() {
                        Some('/') if chars.peek() == Some(&'*') => {
                            chars.next();
                            depth += 1;
                        }
                        Some('*') if chars.peek() == Some(&'/') => {
                            chars.next();
                            depth -= 1;
                        }
                        Some(_) => {}
                        None => break,
                    }
                }
                out.push(' ');
            }
            _ => out.push(c),
        }
    }
    out
}

/// `.air` text (comments already stripped) with each string literal's contents blanked, so
/// a label such as `"bcon[INDEX]"` reads no BCON.
fn blank_air_strings(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '"' {
            let mut escaped = false;
            for s in chars.by_ref() {
                if escaped {
                    escaped = false;
                } else if s == '\\' {
                    escaped = true;
                } else if s == '"' {
                    out.push(s);
                    break;
                }
                out.push(' ');
            }
        }
    }
    out
}

/// Whether `.air` text indexes `word` by number (`word[`, spaces allowed before the `[`).
/// The BCON addresses `.air` code reads by number: `bcon[N]` / `const[N]`, the table-and-entry
/// forms `bcon[T:E]` / `bcon[T,E]` (address `(T << 7) | E`), and `scope(26, N)`; and whether
/// it reads one at an index it does not write as a number (then any address may be read).
pub fn raw_bcon_reads(code: &str) -> (BTreeSet<i64>, bool) {
    let code = &blank_air_strings(&strip_air_comments(code));
    let mut numbers = BTreeSet::new();
    let mut dynamic = false;
    let word_at = |at: usize| {
        !code[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    };
    for word in ["bcon", "const"] {
        for (at, _) in code.match_indices(word) {
            if !word_at(at) {
                continue;
            }
            // `bcon.Name` is read by name; `const NAME = ..` declares a block constant.
            let Some(rest) = code[at + word.len()..].trim_start().strip_prefix('[') else {
                continue;
            };
            let index = rest.split(']').next().unwrap_or("");
            let parts: Vec<Option<i64>> = index.split([':', ',']).map(air_int).collect();
            match parts.as_slice() {
                [Some(n)] => {
                    numbers.insert(*n);
                }
                [Some(table), Some(entry)] => {
                    numbers.insert((table << 7) | entry);
                }
                _ => dynamic = true,
            }
        }
    }
    for (at, _) in code.match_indices("scope") {
        if !word_at(at) {
            continue;
        }
        let Some(rest) = code[at + "scope".len()..].trim_start().strip_prefix('(') else {
            continue;
        };
        let args: Vec<&str> = rest.split(')').next().unwrap_or("").split(',').collect();
        match args.as_slice() {
            [s, i] if air_int(s) == Some(26) => match air_int(i) {
                Some(n) => {
                    numbers.insert(n);
                }
                None => dynamic = true,
            },
            [s, _] if air_int(s).is_some() => {}
            _ => dynamic = true,
        }
    }
    (numbers, dynamic)
}

/// An `.air` integer literal: decimal or `0x` hex, with an optional `-`. A word that does
/// not start with a digit (`_16896`) is a name, not a literal.
fn air_int(text: &str) -> Option<i64> {
    let text = text.trim();
    let (neg, digits) = match text.strip_prefix('-') {
        Some(d) => (true, d.trim_start()),
        None => (false, text),
    };
    if !digits.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let n = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) => i64::from_str_radix(&hex.replace('_', ""), 16).ok()?,
        None => digits.replace('_', "").parse().ok()?,
    };
    Some(if neg { -n } else { n })
}

pub fn raw_indexes(code: &str, word: &str) -> bool {
    let code = &strip_air_comments(code);
    code.match_indices(word).any(|(at, _)| {
        let before = code[..at].chars().next_back();
        !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
            && code[at + word.len()..].trim_start().starts_with('[')
    })
}

/// Records `name`'s variants, or `None` once two declarations of it disagree.
pub fn merge_enum(
    map: &mut BTreeMap<String, Option<Vec<String>>>,
    name: &str,
    variants: Option<Vec<String>>,
) {
    map.entry(name.to_owned())
        .and_modify(|e| {
            if *e != variants {
                *e = None;
            }
        })
        .or_insert(variants);
}

/// The v2 `let` an `.air` local name lowers from (`__v_count_3` -> `count`).
pub fn let_source_name(air: &str) -> Option<&str> {
    let rest = air.strip_prefix("__v_")?;
    let (name, id) = rest.rsplit_once('_')?;
    (!name.is_empty() && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some(name)
}

/// Inspects a `raw { ... }` block using the `.air` parser and returns:
/// `(defined_labels, external_target_labels, has_unresolved_jump)`.
/// Handles `@label`, bare `label:` / `-> true: label`, `raw(N)`, and numeric node targets;
/// falls back conservatively to `has_unresolved_jump = true` if parsing fails on raw code that
/// contains `->` or `goto`.
pub(super) fn analyze_raw_air_jumps(code: &str) -> (Vec<String>, Vec<String>, bool) {
    use crate::ast::{Item as AirItem, Stmt as AirStmt, Target as AirTarget};

    let wrapped = format!("tree 4096 \"__raw_init_check\" {{\n{code}\n}}\n");
    let Ok(module) = crate::parser::parse_module(&wrapped) else {
        let clean = air_code_only(code);
        let conservative = clean.contains("->") || clean.contains("goto");
        return (Vec::new(), Vec::new(), conservative);
    };
    let Some(AirItem::Tree(tree)) = module.items.first() else {
        return (Vec::new(), Vec::new(), false);
    };
    let mut defined: BTreeSet<String> = BTreeSet::new();
    let mut refs: Vec<String> = Vec::new();
    let mut has_unresolved = false;

    fn visit_target(t: &AirTarget, refs: &mut Vec<String>, has_unresolved: &mut bool) {
        match t {
            AirTarget::Label(lbl) => refs.push(lbl.clone()),
            AirTarget::Node(_) | AirTarget::Raw(_) => *has_unresolved = true,
            AirTarget::ReturnTrue | AirTarget::ReturnFalse | AirTarget::Error => {}
        }
    }

    fn walk_air(
        stmts: &[AirStmt],
        defined: &mut BTreeSet<String>,
        refs: &mut Vec<String>,
        has_unresolved: &mut bool,
    ) {
        for s in stmts {
            match s {
                AirStmt::Label { name, .. } => {
                    defined.insert(name.clone());
                }
                AirStmt::RawOp { branches, .. } => {
                    visit_target(&branches.on_true, refs, has_unresolved);
                    visit_target(&branches.on_false, refs, has_unresolved);
                }
                AirStmt::Primitive {
                    branches: Some(branches),
                    ..
                }
                | AirStmt::Call {
                    branches: Some(branches),
                    ..
                } => {
                    visit_target(&branches.on_true, refs, has_unresolved);
                    visit_target(&branches.on_false, refs, has_unresolved);
                }
                AirStmt::Return { target, .. } => {
                    visit_target(target, refs, has_unresolved);
                }
                AirStmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    walk_air(then_body, defined, refs, has_unresolved);
                    walk_air(else_body, defined, refs, has_unresolved);
                }
                AirStmt::While { body, .. }
                | AirStmt::Loop { body, .. }
                | AirStmt::Block { body, .. } => {
                    walk_air(body, defined, refs, has_unresolved);
                }
                _ => {}
            }
        }
    }

    walk_air(&tree.body, &mut defined, &mut refs, &mut has_unresolved);
    let external: Vec<String> = refs.into_iter().filter(|l| !defined.contains(l)).collect();
    (defined.into_iter().collect(), external, has_unresolved)
}
