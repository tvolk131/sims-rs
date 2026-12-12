//! v3.3 Wave 9B-2: forms the lift writes once the file's control flow is settled.
//!
//! | Before | After | Kept where |
//! | --- | --- | --- |
//! | `if C { return true; } E` (a tail, or `return E;`) | `C \|\| E` (`!(a == b)` as `a != b`, or as it is where only that builds the bytes) | same bytes; behavioral: proven |
//! | `if C { return false; } E` | `!C && E` (`!C` one simple negation) | same bytes; behavioral: proven |
//! | `while find_best_object(f) { .. let o: Object = unsafe { stack_obj }; .. }` | `while let Some(o: Object) = find_best_object(f) { .. }` | same bytes |
//! | `while find_best_object(f) { .. stack_obj .. }` | `while let Some(obj: Object) = find_best_object(f) { .. obj .. }` | same bytes |
//! | `if c { x op a; } else if d { x op b; } else { x op c; }` | `x op if c { a } else if d { b } else { c };` | same bytes |
//! | `unsafe { temp[0] = 0; } raw { if local[1] == 1 { scope(27, 0) := 1; } }` | `#[temp(0)] let mut index = 0; if unsafe { local[1] == 1 } { obj.sprite_flags[index] = 1; }` | same bytes |
//! | `unsafe { A } unsafe { B }` | `unsafe { A B }` | same bytes |
//! | `if a { P; if T { X } } else if T { X }` | `if a { P; } if T { X }` (`if a && b { .. }` where `P` is one `if b { .. }`) | same bytes; behavioral: proven |
//! | `let mut x = e; if x > b { x = b; }` (v3.3 Wave 9C-2) | `let x = e.min(b);` (`<`: `.max`; `mut` where a later write asks it) | same bytes |
//! | `if x > b { x = b; }`, `} else if x > b { x = b; }` (9C-2) | `x = x.min(b);`, `} else { x = x.min(b); }` | same bytes |
//! | `loop { if !o.on(p) { break; } .. }` (9C-2: a staged head) | `while o.on(p) { .. }` | same bytes |
//! | `if A { break; } if B { break; }` (v3.3 Wave 9D-2; `continue`, `return R`) | `if A \|\| B { break; }` | same bytes; behavioral: proven, the tree no larger |
//! | `if c { x = a; } else { x = b; }` (9D-2: one line, no parent join) | `x = if c { a } else { b };` | behavioral: proven |
//!
//! Each rewrite is also kept only where no rule that gates the lift's rewrites reports more
//! ([`idioms::lint_counts_kept`]) and no `fn` item's idiom floors get worse
//! ([`raw_animates::worse_trees`]).
//!
//! The lifted text is laid out by the formatter, so each form is found line by line: a form
//! whose parts do not each sit on lines of their own (a comment, a test over two lines) is
//! left as it is.

use super::*;

/// The most builds each form's byte trials take, per round.
const LATE_BUILDS: usize = 16;

/// The widest line a joined guard or a one-line `x = if` may take (the inline selectors' cap,
/// as `let_branch_init`'s): a longer one stays as it is.
const MAX_LINE: usize = 100;

/// The most rounds of the boolean tails: `if A { return true; } if B { return true; } E` is
/// `B || E` after one round and `A || B || E` after the next.
const BOOL_TAIL_ROUNDS: usize = 3;

/// The lines of `text`, each with its byte offset.
fn lines(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        out.push((at, l.strip_suffix('\n').unwrap_or(l)));
        at += l.len();
    }
    out
}

/// The spaces line `l` starts with.
fn indent(l: &str) -> usize {
    l.len() - l.trim_start_matches(' ').len()
}

/// Whether `s` has a comment, a string or a block in it (each left alone).
fn opaque(s: &str) -> bool {
    s.contains("//") || s.contains("/*") || s.contains('"') || s.contains('{') || s.contains('}')
}

/// Line `l`'s code: its text without a trailing `//` comment, trimmed.
fn code_of(l: &str) -> &str {
    l.find("//").map_or(l, |at| &l[..at]).trim()
}

/// Whether line `l` holds only attributes (past any comment), which go with the statement on
/// the next line: not a statement that starts with its own (`#[temp(0)] let x;`, the canonical
/// layout's line for a pinned `let`).
pub(super) fn attributes_only(l: &str) -> bool {
    let code = code_of(l);
    code.starts_with("#[") && code.ends_with(']')
}

/// Whether the statement starting on line `i` of `ls` is the body of an `else` (a line before
/// it ending in `else`, past any comment) or carries an attribute: no run starts there.
fn after_else_or_attribute(ls: &[(usize, &str)], i: usize) -> bool {
    let Some(prev) = ls[..i]
        .iter()
        .rev()
        .map(|l| code_of(l.1))
        .find(|c| !c.is_empty())
    else {
        return false;
    };
    prev.ends_with("else") || attributes_only(prev)
}

/// Whether `s`'s brackets balance, none closing before it opens.
fn balanced(s: &str) -> bool {
    let mut depth = 0i32;
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

/// The binary operators written at the top level of the formatted expression `s` (outside
/// brackets), each with its byte offset, longest first at a place (`<=` before `<`).
fn top_ops(s: &str) -> Vec<(usize, &'static str)> {
    const OPS: [&str; 18] = [
        "&&", "||", "==", "!=", "<=", ">=", "<", ">", "as", "+", "-", "*", "/", "%", "&", "|", "^",
        "..",
    ];
    let b = s.as_bytes();
    let mut depth = 0i32;
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b' ' if depth == 0 => {
                if let Some(op) = OPS.iter().find(|op| {
                    s[i + 1..].starts_with(*op) && s[i + 1 + op.len()..].starts_with(' ')
                }) {
                    out.push((i + 1, *op));
                    i += op.len() + 1;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// Whether `s` is one bracketed group, `( .. )`.
fn wrapped(s: &str) -> bool {
    if !(s.starts_with('(') && s.ends_with(')')) {
        return false;
    }
    let mut depth = 0i32;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && i + 1 != s.len() {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

/// The test `!c` written with one simple negation (v3.3 Wave 7H-2's rule: a comparison
/// flipped, a `!` added to a plain operand or taken off a negated one, never De Morgan and
/// never a `!( .. )` group). `None` where it has none.
pub(super) fn negated(c: &str) -> Option<String> {
    let ops = top_ops(c);
    if ops.is_empty() {
        if let Some(inner) = c.strip_prefix('!') {
            let inner = if wrapped(inner) {
                &inner[1..inner.len() - 1]
            } else {
                inner
            };
            let inner_ops = top_ops(inner);
            return (!inner.is_empty()
                && !inner_ops.iter().any(|(_, op)| matches!(*op, "&&" | "||")))
            .then(|| inner.to_owned());
        }
        // `!(..)` and `!-x` are no simple negation.
        if c.starts_with('(') || c.starts_with('-') || c.is_empty() {
            return None;
        }
        return Some(format!("!{c}"));
    }
    let [(at, op)] = ops.as_slice() else {
        return None;
    };
    let flipped = match *op {
        "==" => "!=",
        "!=" => "==",
        "<" => ">=",
        ">=" => "<",
        ">" => "<=",
        "<=" => ">",
        _ => return None,
    };
    Some(format!("{}{flipped}{}", &c[..*at], &c[at + op.len()..]))
}

/// The keywords that open a statement rather than an expression.
const STATEMENT_WORDS: [&str; 12] = [
    "if ", "match ", "loop ", "while ", "for ", "let ", "return", "break", "continue", "unsafe",
    "raw ", "#[",
];

/// The comparison `!(a == b)` stands for, written flipped (`a != b`): `None` for any other `c`.
fn plain(c: &str) -> Option<String> {
    let inner = c.strip_prefix('!').filter(|i| wrapped(i))?;
    let inner = &inner[1..inner.len() - 1];
    if top_ops(inner).len() != 1 {
        return None;
    }
    negated(inner).filter(|n| !n.starts_with('!'))
}

/// Each `if C { return true|false; }` right before a body's tail `E` (or a `return E;`), as
/// `C || E` / `!C && E` (one simple negation, [`negated`]); a `C` that is a negated comparison
/// (`!(a == b)`) is written flipped (`a != b || E`). `C` and `E` are each one line with no
/// `?`, block or comment, `C` binds nothing, and an `E` testing `||` takes brackets after
/// `&&`. Short-circuiting runs `E` only where the `if` did not return, so the value and every
/// effect are the same.
pub(super) fn bool_tails(text: &str) -> Vec<Vec<Rewrite>> {
    bool_tails_with(text, true)
}

/// [`bool_tails`]' sites with a negated comparison `C`, written `!(a == b) || E` as it is:
/// tried where the flipped comparison builds other bytes.
pub(super) fn bool_tails_verbatim(text: &str) -> Vec<Vec<Rewrite>> {
    bool_tails_with(text, false)
}

/// [`bool_tails`] (`flip`) or [`bool_tails_verbatim`].
fn bool_tails_with(text: &str, flip: bool) -> Vec<Vec<Rewrite>> {
    let ls = lines(text);
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 < ls.len() {
        let (start, l) = ls[i];
        let ind = indent(l);
        let pad = &l[..ind];
        let Some(c) = l[ind..]
            .strip_prefix("if ")
            .and_then(|r| r.strip_suffix(" {"))
        else {
            i += 1;
            continue;
        };
        let exit = ls[i + 1]
            .1
            .strip_prefix(pad)
            .and_then(|r| r.strip_prefix("    "));
        let value = match exit {
            Some("return true;") => true,
            Some("return false;") => false,
            _ => {
                i += 1;
                continue;
            }
        };
        let (end, after) = ls[i + 3];
        let e_line = after.strip_prefix(pad).filter(|e| !e.starts_with(' '));
        let site = (|| {
            if ls[i + 2].1 != format!("{pad}}}")
                || c.starts_with("let ")
                || c.contains(" let ")
                || c.contains('?')
                || opaque(c)
                || !balanced(c)
                || i > 0 && attributes_only(ls[i - 1].1)
            {
                return None;
            }
            let e_line = e_line?;
            let (e, ret) = match e_line.strip_prefix("return ") {
                Some(r) => (r.strip_suffix(';')?, true),
                None => {
                    // A tail: the line after closes the block it ends.
                    let close = ls.get(i + 4)?.1;
                    if ind < 4 || !close.starts_with(&pad[..ind - 4]) || indent(close) != ind - 4 {
                        return None;
                    }
                    if !close.trim_start().starts_with('}') {
                        return None;
                    }
                    (e_line, false)
                }
            };
            if e.is_empty()
                || e.ends_with(';')
                || e.contains('?')
                || opaque(e)
                || !balanced(e)
                || matches!(e, "true" | "false")
                || STATEMENT_WORDS.iter().any(|w| e.starts_with(w))
            {
                return None;
            }
            let joined = if value {
                match (plain(c), flip) {
                    (Some(p), true) => format!("{p} || {e}"),
                    (None, false) => return None,
                    _ => format!("{c} || {e}"),
                }
            } else if !flip {
                return None;
            } else {
                let n = negated(c)?;
                if n.starts_with("!(") {
                    return None;
                }
                let e = if top_ops(e).iter().any(|(_, op)| *op == "||") {
                    format!("({e})")
                } else {
                    e.to_owned()
                };
                format!("{n} && {e}")
            };
            let joined = if ret {
                format!("{pad}return {joined};")
            } else {
                format!("{pad}{joined}")
            };
            Some(vec![Rewrite {
                range: start..end + after.len(),
                text: joined,
            }])
        })();
        match site {
            Some(s) => {
                out.push(s);
                i += 4;
            }
            None => i += 1,
        }
    }
    out
}

/// Whether line `l` moves or names the cursor's object another way than a read of
/// `stack_obj` (a store, a step, a search, a spawn, a handle): a `while let` handle cannot
/// stand for the cursor past it.
fn produces(l: &str) -> bool {
    let words = |w: &str| {
        l.match_indices(w).any(|(at, _)| {
            !l[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    l.contains("&mut stack_obj")
        || l.match_indices("stack_obj").any(|(at, _)| {
            let rest = l[at + "stack_obj".len()..].trim_start();
            rest.starts_with('=') && !rest.starts_with("==")
        })
        || words("SetToNext")
        || l.contains("find_best_object(")
        || words("CreateObject")
        || l.contains("spawn")
        || l.contains("make_new_character")
        || l.contains(".on(")
        || l.contains(": Object =")
}

/// Whether `l` names `word` as a whole word.
fn names(l: &str, word: &str) -> bool {
    l.match_indices(word).any(|(at, _)| {
        let before = l[..at].chars().next_back();
        let after = l[at + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            && !after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// `l` with every whole word `from` written `to`.
fn rename(l: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(l.len());
    let mut done = 0;
    for (at, _) in l.match_indices(from) {
        let before = l[..at].chars().next_back();
        let after = l[at + from.len()..].chars().next();
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            || after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            continue;
        }
        out.push_str(&l[done..at]);
        out.push_str(to);
        done = at + from.len();
    }
    out.push_str(&l[done..]);
    out
}

/// Each `['l: ]while find_best_object(..) { .. }` loop as `while let Some(o: Object) =
/// find_best_object(..) { .. }` (v3.3 Wave 9B-1's form), where the loop's body names the
/// object the search leaves in the cursor before anything else moves it:
/// - a `let [mut ]o: Object = unsafe { stack_obj };` read goes into the pattern;
/// - otherwise, a body that reads `stack_obj` and names no `obj`, holding no `raw { }` block
///   (whose `.air` names the cursor as it is), reads it as `obj`.
pub(super) fn find_loops(text: &str) -> Vec<Vec<Rewrite>> {
    let ls = lines(text);
    let mut out = Vec::new();
    for (i, &(start, l)) in ls.iter().enumerate() {
        let ind = indent(l);
        let pad = &l[..ind];
        let head = &l[ind..];
        let (label, rest) = match head.split_once(": ") {
            Some((lab, rest)) if lab.starts_with('\'') && !lab.contains(' ') => {
                (&head[..lab.len() + 2], rest)
            }
            _ => ("", head),
        };
        let Some(search) = rest
            .strip_prefix("while ")
            .and_then(|r| r.strip_suffix(" {"))
            .filter(|s| s.starts_with("find_best_object(") && s.ends_with(')'))
            .filter(|s| balanced(s) && !opaque(s) && top_ops(s).is_empty())
        else {
            continue;
        };
        let close = format!("{pad}}}");
        let Some(end) = (i + 1..ls.len()).find(|&j| ls[j].1 == close) else {
            continue;
        };
        let body = &ls[i + 1..end];
        let header = |pattern: &str| Rewrite {
            range: start..start + l.len(),
            text: format!("{pad}{label}while let Some({pattern}: Object) = {search} {{"),
        };
        // The first `let o: Object = unsafe { stack_obj };` before anything moves the cursor.
        let mut read = None;
        for (k, &(_, b)) in body.iter().enumerate() {
            let t = b.trim_start();
            if let Some(name) = t
                .strip_prefix("let ")
                .and_then(|r| r.strip_suffix(": Object = unsafe { stack_obj };"))
            {
                let (mutable, name) = match name.strip_prefix("mut ") {
                    Some(n) => ("mut ", n),
                    None => ("", name),
                };
                if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    read = Some((k, format!("{mutable}{name}")));
                }
                break;
            }
            if produces(b) {
                break;
            }
        }
        if let Some((k, pattern)) = read {
            let (at, line) = body[k];
            out.push(vec![
                header(&pattern),
                Rewrite {
                    range: at..at + line.len() + 1,
                    text: String::new(),
                },
            ]);
            continue;
        }
        if body.iter().any(|&(_, b)| {
            produces(b)
                || names(b, "obj")
                || b.trim_start().starts_with("raw {")
                || b.contains("raw {")
        }) || !body.iter().any(|&(_, b)| names(b, "stack_obj"))
        {
            continue;
        }
        let mut site = vec![header("obj")];
        for &(at, b) in body {
            if names(b, "stack_obj") {
                site.push(Rewrite {
                    range: at..at + b.len(),
                    text: rename(b, "stack_obj", "obj"),
                });
            }
        }
        out.push(site);
    }
    out
}

/// The place, operator and value of the one-line assignment `s` (`x op v;`).
fn assignment(s: &str) -> Option<(&str, &str, &str)> {
    const OPS: [&str; 7] = [" = ", " += ", " -= ", " *= ", " &= ", " |= ", " ^= "];
    let s = s.strip_suffix(';')?;
    let (at, op) = OPS
        .iter()
        .filter_map(|op| s.find(op).map(|at| (at, *op)))
        .min_by_key(|(at, _)| *at)?;
    let (x, v) = (&s[..at], &s[at + op.len()..]);
    let place_ok = !x.is_empty()
        && x.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && x.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.[]()".contains(c))
        && balanced(x);
    (place_ok && !v.is_empty() && balanced(v) && !opaque(v) && !v.contains('?'))
        .then(|| (x, op.trim(), v))
}

/// Each `if c { x op a; } [else if d { x op b; }] else { x op z; }` chain whose every branch
/// is one assignment to the same place with the same operator, as `x op if c { a } [else if
/// d { b }] else { z };` (v3.3 Wave 9A-1's in-place form, which builds the statement's bytes
/// on the places its record lists).
pub(super) fn assign_ifs(text: &str) -> Vec<Vec<Rewrite>> {
    assign_ifs_with(text, false)
}

/// [`assign_ifs`]' sites a behavioral lift keeps where its tree's proof holds (v3.3 Wave 9D-2:
/// a place outside Wave 9A-1's in-place cells, or a test the build flips, gives other bytes):
/// only those written on one line of at most [`MAX_LINE`] columns, and none that is the whole
/// `then` of an `if` with an `else` (Wave 8D's guard: that pair is `collapsible_duplicate_else`'s
/// to join as `&&`).
pub(super) fn assign_ifs_proven(text: &str) -> Vec<Vec<Rewrite>> {
    assign_ifs_with(text, true)
}

/// [`assign_ifs`], or with `proven` [`assign_ifs_proven`].
fn assign_ifs_with(text: &str, proven: bool) -> Vec<Vec<Rewrite>> {
    let ls = lines(text);
    let mut out = Vec::new();
    let mut i = 0;
    while i < ls.len() {
        let (start, l) = ls[i];
        let ind = indent(l);
        let pad = &l[..ind];
        let site = (|| {
            let c = l[ind..].strip_prefix("if ")?.strip_suffix(" {")?;
            if c.starts_with("let ") || opaque(c) || c.contains('?') || !balanced(c) {
                return None;
            }
            if after_else_or_attribute(&ls, i) {
                return None;
            }
            let inner = format!("{pad}    ");
            let arm = |j: usize| -> Option<(&str, &str, &str)> {
                let a = ls.get(j)?.1.strip_prefix(inner.as_str())?;
                if a.starts_with(' ') {
                    return None;
                }
                assignment(a)
            };
            let mut conds = vec![c];
            let mut values = Vec::new();
            let (x, op, v) = arm(i + 1)?;
            values.push(v);
            let mut j = i + 2;
            loop {
                let line = ls.get(j)?.1.strip_prefix(pad)?;
                if line == "} else {" {
                    let (x2, op2, v) = arm(j + 1)?;
                    if (x2, op2) != (x, op) || ls.get(j + 2)?.1 != format!("{pad}}}") {
                        return None;
                    }
                    values.push(v);
                    j += 2;
                    break;
                }
                let d = line.strip_prefix("} else if ")?.strip_suffix(" {")?;
                if d.starts_with("let ") || opaque(d) || d.contains('?') || !balanced(d) {
                    return None;
                }
                let (x2, op2, v) = arm(j + 1)?;
                if (x2, op2) != (x, op) {
                    return None;
                }
                conds.push(d);
                values.push(v);
                j += 2;
            }
            // One value on every branch: the `if` is there for its test node alone.
            if values.iter().all(|v| *v == values[0]) {
                return None;
            }
            let mut e = String::new();
            for (k, c) in conds.iter().enumerate() {
                e.push_str(if k == 0 { "if " } else { " else if " });
                e.push_str(&format!("{c} {{ {} }}", values[k]));
            }
            e.push_str(&format!(" else {{ {} }}", values[values.len() - 1]));
            let (end, last) = ls[j];
            let written = format!("{pad}{x} {op} {e};");
            if proven && (written.len() > MAX_LINE || whole_then_of_else(&ls, i, j, ind)) {
                return None;
            }
            Some((
                j,
                vec![Rewrite {
                    range: start..end + last.len(),
                    text: written,
                }],
            ))
        })();
        match site {
            Some((j, s)) => {
                out.push(s);
                i = j + 1;
            }
            None => i += 1,
        }
    }
    out
}

/// Whether lines `i..=j` (an `if` chain at indent `ind`) are the whole `then` of an `if` one
/// indent out that has an `else`: `if a { <chain> } else { .. }`, the `else` on the `}`'s line
/// or (past a comment there) on the next.
fn whole_then_of_else(ls: &[(usize, &str)], i: usize, j: usize, ind: usize) -> bool {
    if ind < 4 || i == 0 {
        return false;
    }
    let outer = code_of(ls[i - 1].1);
    let next = ls.get(j + 1).map_or("", |l| l.1);
    let has_else = match code_of(next) {
        "}" => ls
            .get(j + 2)
            .is_some_and(|l| code_of(l.1).starts_with("else")),
        c => c.starts_with("} else"),
    };
    indent(ls[i - 1].1) == ind - 4
        && outer.ends_with(" {")
        && (outer.starts_with("if ") || outer.starts_with("} else if "))
        && indent(next) == ind - 4
        && has_else
}

/// The place, method and bound of the clamp `if x > b { x = b; }` whose `if` is line `i` of
/// `ls` (`.min`; `<` is `.max`), written as `head` (`"if "` or `"} else if "`) at `pad`: `x`
/// and `b` one line each with no top-level operator, block, string or comment, the body that
/// one assignment, and the `if` closed by a lone `}` (no `else`).
fn clamp_at<'a>(
    ls: &[(usize, &'a str)],
    i: usize,
    pad: &str,
    head: &str,
) -> Option<(&'a str, &'static str, &'a str)> {
    let c = ls
        .get(i)?
        .1
        .strip_prefix(pad)?
        .strip_prefix(head)?
        .strip_suffix(" {")?;
    let ops = top_ops(c);
    let [(at, op)] = ops.as_slice() else {
        return None;
    };
    let method = match *op {
        ">" => "min",
        "<" => "max",
        _ => return None,
    };
    let (x, b) = (&c[..*at - 1], &c[*at + 2..]);
    let body = ls.get(i + 1)?.1.strip_prefix(pad)?.strip_prefix("    ")?;
    let (x2, aop, v) = assignment(body)?;
    let plain = |e: &str| {
        !e.is_empty()
            && !opaque(e)
            && !e.contains('?')
            && balanced(e)
            && top_ops(e).is_empty()
            && !e.starts_with(['-', '!', '(', '*', '&'])
    };
    // A negative literal bound (`.max(-100)`).
    let bound = plain(b)
        || b.strip_prefix('-')
            .is_some_and(|d| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()));
    // The in-place cells: a binding, a register or frame word, and this object's own words.
    // A Sim's motive or skill and another object's word take the value form (other bytes).
    let own = !x.contains('.') || x.starts_with("self.") || x.starts_with("me.attr");
    (x2 == x
        && aop == "="
        && v == b
        && plain(x)
        && bound
        && own
        && ls.get(i + 2)?.1 == format!("{pad}}}"))
    .then_some((x, method, b))
}

/// Each clamp `if x > b { x = b; }` as `x = x.min(b);` (`<`: `.max`), and the clamp ending a
/// chain, `} else if x > b { x = b; }`, as `} else { x = x.min(b); }` (v3.3 Wave 9C-1's
/// in-place form, which builds the clamp's two nodes on the places its record lists).
pub(super) fn min_max(text: &str) -> Vec<Vec<Rewrite>> {
    let ls = lines(text);
    let mut out = Vec::new();
    let mut i = 0;
    while i < ls.len() {
        let (start, l) = ls[i];
        let pad = &l[..indent(l)];
        let site = (|| {
            if let Some((x, m, b)) = clamp_at(&ls, i, pad, "} else if ") {
                let (end, last) = ls[i + 1];
                return Some(Rewrite {
                    range: start..end + last.len(),
                    text: format!("{pad}}} else {{\n{pad}    {x} = {x}.{m}({b});"),
                });
            }
            let (x, m, b) = clamp_at(&ls, i, pad, "if ")?;
            if i > 0 {
                let prev = ls[i - 1].1.trim_start();
                if prev.ends_with("else") || attributes_only(prev) {
                    return None;
                }
            }
            let (end, last) = ls[i + 2];
            Some(Rewrite {
                range: start..end + last.len(),
                text: format!("{pad}{x} = {x}.{m}({b});"),
            })
        })();
        match site {
            Some(r) => {
                out.push(vec![r]);
                i += 3;
            }
            None => i += 1,
        }
    }
    out
}

/// Each `let [mut ]x[: i16] = e;` right before the clamp `if x > b { x = b; }` as `let x[:
/// i16] = e.min(b);` (`<`: `.max`; `e` in brackets where it has an operator), with `mut`
/// only where a later write of `x` still asks it (v3.3 Wave 9C-1's `let` form: `e` into the
/// new local, then the clamp).
pub(super) fn min_max_lets(text: &str) -> Vec<Vec<Rewrite>> {
    let ls = lines(text);
    let mut out = Vec::new();
    let mut i = 1;
    while i < ls.len() {
        let (start, l) = ls[i - 1];
        let ind = indent(l);
        let pad = &l[..ind];
        let site = (|| {
            let (x, m, b) = clamp_at(&ls, i, pad, "if ")?;
            let decl = l[ind..].strip_prefix("let ")?.strip_suffix(';')?;
            let decl = decl.strip_prefix("mut ").unwrap_or(decl);
            let (lhs, e) = decl.split_once(" = ")?;
            let (name, ty) = match lhs.split_once(": ") {
                Some((n, "i16")) => (n, ": i16"),
                None => (lhs, ""),
                Some(_) => return None,
            };
            if name != x
                || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                || e.is_empty()
                || opaque(e)
                || e.contains('?')
                || !balanced(e)
                || b == name
            {
                return None;
            }
            // A prefix operator binds looser than the method call: `(*p).min(b)`.
            let e = if top_ops(e).is_empty() && !e.starts_with(['-', '!', '*', '&']) {
                e.to_owned()
            } else {
                format!("({e})")
            };
            let (end, last) = ls[i + 2];
            let mut r = Rewrite {
                range: start + ind..end + last.len(),
                text: format!("let {name}{ty} = {e}.{m}({b});"),
            };
            let one = apply_rewrites(text, std::slice::from_ref(&r));
            if super::let_branch_init::lets_needing_mut(&one)?.contains(&r.range.start) {
                r.text = r.text.replacen("let ", "let mut ", 1);
            }
            Some(r)
        })();
        match site {
            Some(r) => {
                out.push(vec![r]);
                i += 4;
            }
            None => i += 1,
        }
    }
    out
}

/// Each `loop { if c { break; } .. }` the lint `manual_while` writes as `while !c { .. }`
/// ([`loop_head_whiles`]), one site each: v3.3 Wave 9C-1 takes a `.on(o)` or `first()` test
/// in a `while` head, which runs its staged statement before each test, so a loop the polish
/// pass left (or a later pass made) builds the same bytes as its `while`.
/// A negated `first()` test is written as its opposite (`while !f.first().is_some()` as
/// `while f.first().is_none()`), the spelling v3.3 Wave 9C-1 flips it to.
pub(super) fn while_heads(text: &str) -> Vec<Vec<Rewrite>> {
    loop_head_whiles(text)
        .into_iter()
        .map(|mut r| {
            let flipped = r
                .text
                .strip_prefix("while !")
                .filter(|t| !t.contains("&&") && !t.contains("||"))
                .and_then(|t| {
                    let (test, rest) = t.split_once(" {")?;
                    let test = if let Some(f) = test.strip_suffix(".first().is_some()") {
                        format!("{f}.first().is_none()")
                    } else {
                        format!(
                            "{}.first().is_some()",
                            test.strip_suffix(".first().is_none()")?
                        )
                    };
                    Some(format!("while {test} {{{rest}"))
                });
            if let Some(t) = flipped {
                r.text = t;
            }
            vec![r]
        })
        .collect()
}

/// Whether `s`, a guard's one statement, leaves the same way wherever it runs: `break;`,
/// `continue;` (each with a label or not) or `return ..;` (a value with no `?`, block, string
/// or comment).
fn guard_exit(s: &str) -> bool {
    let label = |l: &str| {
        l.strip_prefix('\'').is_some_and(|l| {
            !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    if let Some(r) = s.strip_suffix(';') {
        if matches!(r, "break" | "continue" | "return") {
            return true;
        }
        if let Some(l) = r
            .strip_prefix("break ")
            .or_else(|| r.strip_prefix("continue "))
        {
            return label(l);
        }
        if let Some(v) = r.strip_prefix("return ") {
            return !v.is_empty() && balanced(v) && !opaque(v) && !v.contains('?');
        }
    }
    false
}

/// The test and exit of the guard `if c { exit; }` whose `if` is line `i` of `ls` at `pad`
/// ([`guard_exit`]; `c` binds nothing and has no `?`, block, string or comment), closed by a
/// lone `}` (no `else`).
fn guard_at<'a>(ls: &[(usize, &'a str)], i: usize, pad: &str) -> Option<(&'a str, &'a str)> {
    let c = ls
        .get(i)?
        .1
        .strip_prefix(pad)?
        .strip_prefix("if ")?
        .strip_suffix(" {")?;
    let exit = ls.get(i + 1)?.1.strip_prefix(pad)?.strip_prefix("    ")?;
    (!c.is_empty()
        && !c.starts_with("let ")
        && !c.contains(" let ")
        && !c.contains('?')
        && !opaque(c)
        && balanced(c)
        && guard_exit(exit)
        && ls.get(i + 2)?.1 == format!("{pad}}}"))
    .then_some((c, exit))
}

/// Each run of guards right after one another, `if A { break; } if B { break; }`, that leave
/// the same way ([`guard_exit`]: `break`, `continue` or the same `return R`), as one guard `if
/// A || B { break; }` (v3.3 Wave 9D-2). `||` runs `B` only where `A` is false, as the second
/// guard did, so the tests and the exit are the same; an operand testing `&&` takes brackets.
/// A run joins as many guards as fit one line of at most [`MAX_LINE`] columns; a guard after an
/// `else` or an attribute is left alone.
pub(super) fn guard_joins(text: &str) -> Vec<Vec<Rewrite>> {
    guard_joins_with(text, false)
}

/// [`guard_joins`] for each run of three guards or more left after it (one whose join builds
/// other bytes, as a first test that compiles otherwise as an operand may), from its second
/// guard on (v3.4 Wave 11B-1).
pub(super) fn guard_joins_after_first(text: &str) -> Vec<Vec<Rewrite>> {
    guard_joins_with(text, true)
}

fn guard_joins_with(text: &str, after_first: bool) -> Vec<Vec<Rewrite>> {
    let ls = lines(text);
    let mut out = Vec::new();
    let mut i = 0;
    while i < ls.len() {
        let (_, l) = ls[i];
        let pad = &l[..indent(l)];
        let site = (|| {
            let (_, first_exit) = guard_at(&ls, i, pad)?;
            if after_else_or_attribute(&ls, i) {
                return None;
            }
            // The run from its second guard, which a third guard follows.
            let i = if after_first {
                let same = |k: usize| guard_at(&ls, k, pad).is_some_and(|(_, e)| e == first_exit);
                if !same(i + 3) || !same(i + 6) {
                    return None;
                }
                i + 3
            } else {
                i
            };
            let start = ls[i].0;
            let (c, exit) = guard_at(&ls, i, pad)?;
            let side = |c: &str| {
                if top_ops(c).iter().any(|(_, op)| *op == "&&") {
                    format!("({c})")
                } else {
                    c.to_owned()
                }
            };
            let mut joined = side(c);
            let mut j = i + 3;
            while let Some((d, e)) = guard_at(&ls, j, pad) {
                let next = format!("{joined} || {}", side(d));
                if e != exit || pad.len() + "if  {".len() + next.len() > MAX_LINE {
                    break;
                }
                joined = next;
                j += 3;
            }
            if j == i + 3 {
                return None;
            }
            let (end, last) = ls[j - 1];
            Some((
                j,
                Rewrite {
                    range: start..end + last.len(),
                    text: format!("{pad}if {joined} {{\n{pad}    {exit}\n{pad}}}"),
                },
            ))
        })();
        match site {
            Some((j, r)) => {
                out.push(vec![r]);
                i = j;
            }
            None => i += 1,
        }
    }
    out
}

/// The `unsafe { .. }` statement block line `i` opens, in either layout the formatter gives
/// it: on its line (`unsafe { stmt; }`, one statement) or over lines (`unsafe {`, its body
/// one indent in or blank, ending in a statement's `;` or `}`, and its `}` at the opener's
/// indent). A block ending in a value (a tail expression) is no statement block.
struct UnsafeBlock<'a> {
    /// The body's lines, without the indent they share.
    body: Vec<&'a str>,
    /// The offsets of the body's first byte and just past its last.
    span: (usize, usize),
    /// The line the block ends on.
    end: usize,
}

fn unsafe_block<'a>(ls: &[(usize, &'a str)], i: usize) -> Option<UnsafeBlock<'a>> {
    let (at, l) = *ls.get(i)?;
    let ind = indent(l);
    let t = &l[ind..];
    if let Some(stmt) = t
        .strip_prefix("unsafe { ")
        .and_then(|r| r.strip_suffix(" }"))
    {
        let start = at + ind + "unsafe { ".len();
        return stmt.ends_with(';').then(|| UnsafeBlock {
            body: vec![stmt],
            span: (start, start + stmt.len()),
            end: i,
        });
    }
    if t != "unsafe {" {
        return None;
    }
    let end = (i + 1..ls.len()).find(|&j| indent(ls[j].1) <= ind && !ls[j].1.is_empty())?;
    if ls[end].1 != format!("{}}}", &l[..ind]) || end == i + 1 {
        return None;
    }
    let inner = format!("{}    ", &l[..ind]);
    let body = ls[i + 1..end]
        .iter()
        .map(|&(_, b)| {
            if b.is_empty() {
                Some(b)
            } else {
                b.strip_prefix(inner.as_str())
            }
        })
        .collect::<Option<Vec<_>>>()?;
    if !code_of(ls[end - 1].1).ends_with([';', '}']) {
        return None;
    }
    let (first, last) = (ls[i + 1], ls[end - 1]);
    Some(UnsafeBlock {
        body,
        span: (first.0 + inner.len(), last.0 + last.1.len()),
        end,
    })
}

/// Each `unsafe { .. }` statement block right after another at the same indent, joined into
/// it: what lies between the first's last statement and the second's first (the first's `}`
/// and the second's `unsafe {`) goes, in either layout ([`unsafe_block`]).
pub(super) fn unsafe_pairs(text: &str) -> Vec<Vec<Rewrite>> {
    let ls = lines(text);
    let mut out = Vec::new();
    for i in 0..ls.len() {
        let Some(first) = unsafe_block(&ls, i) else {
            continue;
        };
        let Some(second) = unsafe_block(&ls, first.end + 1) else {
            continue;
        };
        let pad = &ls[i].1[..indent(ls[i].1)];
        if !ls[first.end + 1].1.starts_with(pad) || indent(ls[first.end + 1].1) != pad.len() {
            continue;
        }
        out.push(vec![Rewrite {
            range: first.span.1..second.span.0,
            text: format!("\n{pad}    "),
        }]);
    }
    out
}

/// `t`, one line of a `raw { }` block holding only sprite-flag stores, as the statement that
/// builds it with `temp[0]` bound to `name`: a store `scope(27, 0) := v;` (the flag `temp[0]`
/// indexes) as `obj.sprite_flags[name] = v;`, `temp[0] := v;` as `name = v;`, and a test of a
/// local or parameter against a constant read in an `unsafe` block. `None` for any other line.
fn sprite_line(t: &str, name: &str) -> Option<String> {
    let int = |v: &str| {
        let v = v.strip_prefix('-').unwrap_or(v);
        !v.is_empty() && v.chars().all(|c| c.is_ascii_digit())
    };
    if matches!(t, "}" | "} else {") {
        return Some(t.to_owned());
    }
    let value = |prefix: &str| {
        t.strip_prefix(prefix)
            .and_then(|r| r.strip_suffix(';'))
            .filter(|v| int(v))
    };
    if let Some(v) = value("scope(27, 0) := ") {
        return Some(format!("obj.sprite_flags[{name}] = {v};"));
    }
    if let Some(v) = value("temp[0] := ") {
        return Some(format!("{name} = {v};"));
    }
    let (kw, test) = match t.strip_prefix("if ") {
        Some(r) => ("if", r),
        None => ("} else if", t.strip_prefix("} else if ")?),
    };
    let test = test.strip_suffix(" {")?;
    let [place, op, v] = test.split(' ').collect::<Vec<_>>()[..] else {
        return None;
    };
    let register = ["local[", "param["].iter().any(|r| {
        place
            .strip_prefix(r)
            .and_then(|n| n.strip_suffix(']'))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    });
    (register && matches!(op, "==" | "!=" | "<" | ">" | "<=" | ">=") && int(v))
        .then(|| format!("{kw} unsafe {{ {test} }} {{"))
}

/// Each run of `unsafe { temp[0] = v; }` blocks, each followed by a `raw { }` block holding
/// only sprite-flag stores, copies into `temp[0]` and tests of locals ([`sprite_line`]), with
/// `temp[0]` bound to a name of its own (v3.3 Wave 9B-1's spelling of scope 27):
/// `#[temp(0)] let mut index = v;`, then `obj.sprite_flags[index] = ..;` and `index = ..;`.
/// The `obj` handle is the tree's own: a tree whose `obj` is not the cursor builds other bytes
/// and keeps its blocks. One binding per run: a register bound again while its first name is
/// still in scope is refused.
pub(super) fn sprite_runs(text: &str) -> Vec<Vec<Rewrite>> {
    let ls = lines(text);
    let mut out = Vec::new();
    let mut taken = 0;
    // The `raw { }` pair starting at line `i`: its `temp[0]` value, the written body and the
    // line after it.
    let pair = |i: usize, name: &str| -> Option<(String, Vec<String>, usize)> {
        let (_, l) = *ls.get(i)?;
        let ind = indent(l);
        let pad = &l[..ind];
        let block = unsafe_block(&ls, i)?;
        let [stmt] = block.body[..] else {
            return None;
        };
        let v = stmt.strip_prefix("temp[0] = ")?.strip_suffix(';')?;
        if v.is_empty()
            || !v
                .trim_start_matches('-')
                .chars()
                .all(|c| c.is_ascii_digit())
        {
            return None;
        }
        let close = format!("{pad}}}");
        let open = block.end + 1;
        if ls.get(open)?.1 != format!("{pad}raw {{") {
            return None;
        }
        let end = (open + 1..ls.len()).find(|&j| ls[j].1 == close)?;
        let body = &ls[open + 1..end];
        if !body.iter().any(|&(_, b)| b.contains("scope(27, 0) := ")) {
            return None;
        }
        let mut written = Vec::new();
        for &(_, b) in body {
            let at = indent(b);
            if at < ind + 4 {
                return None;
            }
            written.push(format!("{}{}", &b[..at - 4], sprite_line(&b[at..], name)?));
        }
        Some((v.to_owned(), written, end + 1))
    };
    let mut i = 0;
    while i < ls.len() {
        if pair(i, "index").is_none() {
            i += 1;
            continue;
        }
        // A name no line of the file names, and no other run takes.
        let name = loop {
            let name = match taken {
                0 => "index".to_owned(),
                n => format!("index_{n}"),
            };
            if !ls.iter().any(|&(_, l)| names(l, &name)) {
                break name;
            }
            taken += 1;
        };
        let Some((v, first, mut next)) = pair(i, &name) else {
            i += 1;
            continue;
        };
        let (start, l) = ls[i];
        let pad = &l[..indent(l)];
        let mut written = vec![
            format!("{pad}#[temp(0)]"),
            format!("{pad}let mut {name} = {v};"),
        ];
        written.extend(first);
        while let Some((v, more, after)) = pair(next, &name) {
            written.push(format!("{pad}{name} = {v};"));
            written.extend(more);
            next = after;
        }
        let (end_at, end_line) = ls[next - 1];
        out.push(vec![Rewrite {
            range: start..end_at + end_line.len(),
            text: written.join("\n"),
        }]);
        taken += 1;
        i = next;
    }
    out
}

/// Each `if a { P; if T { X } } else if T { X }` (no further `else`, `P` declaring nothing
/// at its top level, `T` binding nothing), as `if a { P; } if T { X }`: on every path that
/// reaches the end of `P`, and on every path that skips it, `T` is tested and `X` run next.
/// The `if` left in the `then` (`if a { if b { break; } }`) is the lint's to join.
pub(super) fn else_if_tails(text: &str) -> Vec<Vec<Rewrite>> {
    let ls = lines(text);
    let mut out = Vec::new();
    for i in 0..ls.len() {
        let (_, l) = ls[i];
        let ind = indent(l);
        let pad = &l[..ind];
        let site = (|| {
            let a = l[ind..].strip_prefix("if ")?.strip_suffix(" {")?;
            if a.starts_with("let ") || opaque(a) {
                return None;
            }
            if i > 0 && attributes_only(ls[i - 1].1) {
                return None;
            }
            let close = format!("{pad}}}");
            // The `} else if T {` closing the `then`.
            let j = (i + 1..ls.len())
                .find(|&j| ls[j].1.starts_with(&close) && indent(ls[j].1) == ind)?;
            let t = ls[j].1[ind..]
                .strip_prefix("} else if ")?
                .strip_suffix(" {")?;
            if t.starts_with("let ") || t.contains(" let ") || opaque(t) {
                return None;
            }
            let k = (j + 1..ls.len())
                .find(|&k| ls[k].1.starts_with(&close) && indent(ls[k].1) == ind)?;
            if ls[k].1 != close {
                return None;
            }
            let x: Vec<&str> = ls[j + 1..k].iter().map(|&(_, b)| b).collect();
            // The `then`'s last statement: `if T {` at one indent more, closed on the line
            // before `j` with no `else`.
            let inner = format!("{pad}    ");
            let inner_close = format!("{inner}}}");
            if ls[j - 1].1 != inner_close {
                return None;
            }
            let s = (i + 1..j - 1).rev().find(|&s| {
                ls[s].1.starts_with(&inner) && !ls[s].1[inner.len()..].starts_with(' ')
            })?;
            if ls[s].1 != format!("{inner}if {t} {{") || s == i + 1 {
                return None;
            }
            let shifted: Vec<String> = ls[s + 1..j - 1]
                .iter()
                .map(|&(_, b)| b.strip_prefix("    ").unwrap_or(b).to_owned())
                .collect();
            if shifted.len() != x.len() || shifted.iter().zip(&x).any(|(a, b)| a != b) {
                return None;
            }
            // `P` declares nothing `X` could read in the `then` but not after it.
            if ls[i + 1..s].iter().any(|&(_, b)| {
                b.strip_prefix(inner.as_str()).is_some_and(|r| {
                    !r.starts_with(' ') && (r.starts_with("let ") || r.starts_with("#["))
                })
            }) {
                return None;
            }
            // A `P` that is one `if b { .. }` with no `else` is joined as `if a && b { .. }`
            // here: as two nested `if`s it is the `collapsible_if` finding the gate counts.
            let lone = (|| {
                let b = ls[i + 1].1.strip_prefix(inner.as_str())?;
                let b = b.strip_prefix("if ")?.strip_suffix(" {")?;
                let last = s - 1;
                if last <= i + 1
                    || ls[last].1 != inner_close
                    || b.starts_with("let ")
                    || b.contains(" let ")
                    || opaque(b)
                    || ls[i + 2..last]
                        .iter()
                        .any(|&(_, x)| indent(x) <= inner.len())
                {
                    return None;
                }
                let side = |c: &str| {
                    if top_ops(c).iter().any(|(_, op)| *op == "||") {
                        format!("({c})")
                    } else {
                        c.to_owned()
                    }
                };
                let mut text = format!("{pad}if {} && {} {{", side(a), side(b));
                for &(_, x) in &ls[i + 2..last] {
                    text.push('\n');
                    text.push_str(x.strip_prefix("    ").unwrap_or(x));
                }
                Some(text)
            })();
            let site = match lone {
                Some(head) => vec![Rewrite {
                    range: ls[i].0..ls[j].0 + ls[j].1.len(),
                    text: format!("{head}\n{close}\n{pad}if {t} {{"),
                }],
                None => vec![
                    Rewrite {
                        range: ls[s].0..ls[j - 1].0 + ls[j - 1].1.len() + 1,
                        text: String::new(),
                    },
                    Rewrite {
                        range: ls[j].0..ls[j].0 + ls[j].1.len(),
                        text: format!("{close}\n{pad}if {t} {{"),
                    },
                ],
            };
            Some(site)
        })();
        out.extend(site);
    }
    out
}

/// The spans of `text` a line-by-line finder cannot see into: each comment (the gaps
/// between tokens that hold one) and each string over more than one line. `None` where the
/// text does not lex.
fn opaque_spans(text: &str) -> Option<Vec<std::ops::Range<usize>>> {
    let tokens = sims_antics::v2::lexer::tokenize_byte_ranges(text).ok()?;
    let mut out = Vec::new();
    let mut at = 0;
    for (token, range) in &tokens {
        let from = at.min(range.start);
        let gap = &text[from..range.start];
        // From the first comment's start to the last one's end (not the next line's indent).
        if let Some(first) = [gap.find("//"), gap.find("/*")].into_iter().flatten().min() {
            out.push(from + first..from + gap.trim_end().len());
        }
        if text[range.clone()].contains('\n') {
            if matches!(token.kind, sims_antics::v2::lexer::TokenKind::Str(_)) {
                out.push(range.clone());
            } else {
                // A token over several lines (a `raw { }` block) holds its comments inside.
                out.extend(comments_in(&text[range.clone()], range.start));
            }
        }
        at = at.max(range.end);
    }
    let rest = &text[at.min(text.len())..];
    if rest.contains("/*") || rest.contains("//") {
        out.push(at.min(text.len())..text.len());
    }
    Some(out)
}

/// The comments in `s` (a token's text starting at `base`), each from its `//` to the line's
/// end or from its `/*` to its `*/` (the end of `s` when unclosed), as ranges of the text.
fn comments_in(s: &str, base: usize) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = [s[at..].find("//"), s[at..].find("/*")]
        .into_iter()
        .flatten()
        .min()
    {
        let from = at + i;
        let end = if s[from..].starts_with("//") {
            s[from..].find('\n').map_or(s.len(), |e| from + e)
        } else {
            s[from + 2..]
                .find("*/")
                .map_or(s.len(), |e| from + 2 + e + 2)
        };
        out.push(base + from..base + end);
        at = end;
    }
    out
}

/// The sites of `found` that no other site's range overlaps, earlier sites first, and none
/// reaching into a comment or a string over several lines ([`opaque_spans`]): the finders
/// read lines, so a formatted statement in a `/* */` comment would look like code.
pub(super) fn disjoint(text: &str, found: Vec<Vec<Rewrite>>) -> Vec<Vec<Rewrite>> {
    let Some(mut taken) = opaque_spans(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for site in found {
        let lo = site.iter().map(|r| r.range.start).min().unwrap_or(0);
        let hi = site.iter().map(|r| r.range.end).max().unwrap_or(0);
        if taken.iter().any(|r| r.start < hi && lo < r.end) {
            continue;
        }
        taken.push(lo..hi);
        out.push(site);
    }
    out
}

/// A form [`Model::late_forms`] writes: its sites, whether they are byte-checked (both
/// modes), whether a behavioral lift keeps one its tree's proof holds for (other bytes) as
/// well, and whether such a tree must then take no more nodes or locals than before.
struct Form {
    find: fn(&str) -> Vec<Vec<Rewrite>>,
    bytes: bool,
    proven: bool,
    no_larger: bool,
    rounds: usize,
}

impl Form {
    /// A form kept where its object builds the same bytes (both modes).
    const fn bytes(find: fn(&str) -> Vec<Vec<Rewrite>>, rounds: usize) -> Self {
        Self {
            find,
            bytes: true,
            proven: false,
            no_larger: false,
            rounds,
        }
    }

    /// [`Self::bytes`], and (behavioral) where its tree's proof holds.
    const fn proven(find: fn(&str) -> Vec<Vec<Rewrite>>, rounds: usize) -> Self {
        Self {
            proven: true,
            ..Self::bytes(find, rounds)
        }
    }

    /// A behavioral form only: kept where its tree's proof holds, no byte trials (every site
    /// it finds builds other bytes).
    const fn proof_only(find: fn(&str) -> Vec<Vec<Rewrite>>, rounds: usize) -> Self {
        Self {
            bytes: false,
            ..Self::proven(find, rounds)
        }
    }
}

impl Model {
    /// `text` with each site of `form` kept where the object builds `recompiled`'s bytes, no
    /// gated lint rule reports more and no item's idiom floors get worse, then laid out again.
    fn late_bytes(&self, text: String, recompiled: &RecompiledFile, form: &Form) -> String {
        let mut text = text;
        for _ in 0..form.rounds {
            let found = disjoint(&text, (form.find)(&text));
            if found.is_empty() {
                break;
            }
            let ok = |batch: &[Vec<Rewrite>]| {
                let applied = apply_groups(&text, batch);
                raw_animates::worse_trees(&applied, &text).is_some_and(|w| w.is_empty())
                    && self.same_bytes(&applied, &recompiled.iff_bytes)
                    && idioms::lint_counts_kept(&text, &applied)
            };
            let mut budget = LATE_BUILDS;
            let kept = keep_joint_onto(Vec::new(), &found, &ok, &mut budget);
            if kept.is_empty() {
                break;
            }
            let applied = apply_groups(&text, &kept);
            text = sims_antics::v2::fmt::format_v2_source(&applied).unwrap_or(applied);
            if sims_antics::v2::trial_exhausted() {
                break;
            }
        }
        text
    }

    /// Behavioral: `text` with each site of `form` kept where its tree's proof holds, as
    /// [`Self::behavioral_fixes_gated`] keeps a rewrite, and no item's idiom floors get worse:
    /// a tree whose item would is tried again without its sites, once.
    fn late_proven(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
        form: &Form,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        let base = text.clone();
        let fixes = |t: &str, skip: &BTreeSet<u16>| -> Vec<sims_antics_lint::LintFix> {
            disjoint(t, (form.find)(t))
                .into_iter()
                .map(|site| sims_antics_lint::LintFix {
                    edits: site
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
                .filter(|f| {
                    skip.is_empty() || polish::fix_tree(t, f).is_some_and(|t| !skip.contains(&t))
                })
                .collect()
        };
        let mut skip = BTreeSet::new();
        drop(text);
        let mut state = Some((recompiled, checks));
        let mut last = None;
        for attempt in 0..2 {
            let found = fixes(&base, &skip);
            if found.is_empty() {
                break;
            }
            // Back to `base`, built again after a try that was refused (the checks come from
            // the cache). A build refused here is the trial budget's, which ends the lift's
            // ladder after these rounds.
            let (r0, c0) = match state.take() {
                Some(s) => s,
                None => {
                    let Ok(rebuilt) = self.compile(&base) else {
                        break;
                    };
                    let (c, _) = self.check_all(&rebuilt, cache);
                    (rebuilt, c)
                }
            };
            // The tree's nodes and locals before: a join the compiler stages through a local of
            // its own (a `||` it cannot test in place) builds a larger tree.
            let sizes: BTreeMap<u16, (usize, u16)> = r0
                .trees
                .iter()
                .map(|(&id, b)| (id, (b.instructions.len(), b.locals)))
                .collect();
            let no_larger = |id: u16, rebuilt: &RecompiledFile| {
                !form.no_larger
                    || matches!(
                        (sizes.get(&id), rebuilt.trees.get(&id)),
                        (Some(&(nodes, locals)), Some(after))
                            if after.instructions.len() <= nodes && after.locals <= locals
                    )
            };
            let (t, r, c) = self.behavioral_fixes_accepting(
                base.clone(),
                (r0, c0),
                cache,
                found,
                // A form with no byte form writes the value form, which may stage the value
                // through a local of its own: each tree tried drops its locals pin.
                ((!form.bytes, false), &[]),
                &no_larger,
            );
            if t == base {
                return (t, r, c);
            }
            let t = sims_antics::v2::fmt::format_v2_source(&t).unwrap_or(t);
            let worse = raw_animates::worse_trees(&t, &base);
            if worse.as_ref().is_some_and(BTreeSet::is_empty) {
                return (t, r, c);
            }
            last = Some((t, r, c));
            match worse {
                Some(w) if attempt == 0 && !w.contains(&None) => {
                    skip.extend(w.into_iter().flatten());
                }
                _ => break,
            }
        }
        if let Some((r, c)) = state {
            return (base, r, c);
        }
        match self.compile(&base) {
            Ok(rebuilt) => {
                let (c, _) = self.check_all(&rebuilt, cache);
                (base, rebuilt, c)
            }
            // Only the trial budget refuses `base`'s build: the lift's ladder ends after
            // these rounds, and the last try's build stands for them.
            Err(_) => last.expect("a refused try leaves its build"),
        }
    }

    /// The forms of [`late_forms`](self) on the final `text`, each byte-checked (both modes)
    /// and, where its form allows, then (behavioral) kept where its tree's proof holds.
    pub(super) fn late_forms(
        &self,
        text: String,
        (mut recompiled, mut checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        let forms = [
            Form::bytes(find_loops, 2),
            Form::bytes(assign_ifs, 2),
            Form::proof_only(assign_ifs_proven, 2),
            Form::proven(min_max_lets, 1),
            Form::bytes(min_max, 1),
            Form::bytes(while_heads, 2),
            Form::proven(bool_tails, BOOL_TAIL_ROUNDS),
            Form::bytes(bool_tails_verbatim, BOOL_TAIL_ROUNDS),
            Form {
                no_larger: true,
                ..Form::proven(guard_joins, 2)
            },
            Form {
                no_larger: true,
                ..Form::proven(guard_joins_after_first, 1)
            },
            Form::bytes(sprite_runs, 1),
            Form::bytes(unsafe_pairs, 3),
        ];
        let mut text = text;
        for form in &forms {
            if sims_antics::v2::trial_exhausted() {
                break;
            }
            if (form.find)(&text).is_empty() {
                continue;
            }
            if !form.bytes && !(self.behavioral && form.proven) {
                continue;
            }
            let before = text.clone();
            if form.bytes {
                text = self.late_bytes(text, &recompiled, form);
            }
            if text != before {
                // The byte-equal rewrites leave the build as it was: only the text moves.
                if let Ok(rebuilt) = self.compile(&text) {
                    let (c, _) = self.check_all(&rebuilt, cache);
                    (recompiled, checks) = (rebuilt, c);
                }
            }
            if self.behavioral && form.proven {
                for _ in 0..form.rounds {
                    let before = text.clone();
                    (text, recompiled, checks) =
                        self.late_proven(text, (recompiled, checks), cache, form);
                    if text == before || sims_antics::v2::trial_exhausted() {
                        break;
                    }
                }
            }
        }
        (text, recompiled, checks)
    }

    /// Behavioral: each `if a { P; if T { X } } else if T { X }` as `if a { P; } if T { X }`
    /// ([`else_if_tails`]), byte-checked, then each kept where its tree's proof holds; before
    /// the final joins, which write the `if` it leaves in the `then` joined.
    pub(super) fn else_if_tail_hoists(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        let form = Form::proven(else_if_tails, 2);
        if else_if_tails(&text).is_empty() {
            return (text, recompiled, checks);
        }
        let before = text.clone();
        let text = self.late_bytes(text, &recompiled, &form);
        let (recompiled, checks) = if text == before {
            (recompiled, checks)
        } else {
            match self.compile(&text) {
                Ok(rebuilt) => {
                    let (c, _) = self.check_all(&rebuilt, cache);
                    (rebuilt, c)
                }
                Err(_) => return (before, recompiled, checks),
            }
        };
        if !self.behavioral {
            return (text, recompiled, checks);
        }
        let mut state = (text, recompiled, checks);
        for _ in 0..form.rounds {
            let before = state.0.clone();
            state = self.late_proven(state.0, (state.1, state.2), cache, &form);
            if state.0 == before || sims_antics::v2::trial_exhausted() {
                break;
            }
        }
        state
    }
}
