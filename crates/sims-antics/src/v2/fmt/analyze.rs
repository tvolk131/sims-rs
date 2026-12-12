//! Layout analysis: bracket frames, one-line blocks and member kinds.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Frame {
    /// `{ ... }` statement / member / entry block.
    Block,
    /// `use a::{B, C}` import list (inline).
    UseBrace,
    /// `( ... )` / `[ ... ]` laid out on one line.
    Group,
    /// `( ... )` / `[ ... ]` laid out vertically.
    BrokenGroup,
    /// `{ value }`: an arm of a one-line `if .. { a } else { b }` value.
    InlineBlock,
    /// An unsafe expression with inline braces.
    InlineUnsafe,
    /// A multiline `unsafe { expr }` whose closing brace can be followed by more expression.
    ExprBlock,
    /// An `unsafe { stmt; }` statement block or a match arm's `pat => { stmt; }` block
    /// printed on one line (see [`one_line_block`]). Every rule that reads an enclosing frame
    /// treats it as a [`Frame::Block`], and the printer turns it into one when its line would
    /// pass [`MAX_WIDTH`] or an `antics-lint:` directive covers it.
    LineBlock,
}

/// The widest line a one-line block (`unsafe { stmt; }`, `pat => { stmt; }`) may end, and
/// the widest a `#[temp(k)] let ..` line may start, in characters.
pub(super) const MAX_WIDTH: usize = 100;

impl Frame {
    pub(super) fn indents(self) -> bool {
        matches!(self, Self::Block | Self::ExprBlock | Self::BrokenGroup)
    }
}

/// Keywords after which `(`/`[` get a space and `-`/`*`/`&` are unary.
pub(super) fn is_space_keyword(s: &str) -> bool {
    matches!(
        s,
        "if" | "while" | "match" | "return" | "in" | "else" | "for" | "const"
    )
}

/// Declaration keywords that group top-level items and object members.
fn member_keyword(s: &str) -> Option<&'static str> {
    Some(match s {
        "use" => "use",
        "const" => "const",
        "fn" => "fn",
        "enum" => "enum",
        "extern" => "extern",
        "mod" => "mod",
        "impl" => "impl",
        _ => return None,
    })
}

pub(super) fn analyze(toks: &[Tok], unsafe_openers: &BTreeSet<usize>, compact: bool) -> Analysis {
    let n = toks.len();
    let text = |i: usize| toks[i].text.as_str();
    let is_punct = |i: usize, s: &str| toks[i].class == Class::Punct && toks[i].text == s;

    let mut partner = vec![None; n];
    let mut enclosing = vec![None; n];
    let mut stack: Vec<usize> = Vec::new();
    for i in 0..n {
        enclosing[i] = stack.last().copied();
        if toks[i].class != Class::Punct {
            continue;
        }
        match text(i) {
            "{" | "(" | "[" | "#[" => stack.push(i),
            "}" | ")" | "]" => {
                if let Some(o) = stack.pop() {
                    partner[o] = Some(i);
                    partner[i] = Some(o);
                    enclosing[i] = stack.last().copied();
                }
            }
            _ => {}
        }
    }

    // A one-line `if c { a } else { b }` value stays on one line (a `match` always breaks,
    // as in Rust): in a value position (after `=` or a compound assignment, `(`, `,` or `return`),
    // written on one line, no comment inside, and each arm one value (no `;`, no inner `{`).
    // Its arms are marked before the frames are chosen, so that they do not break the group
    // the value sits in (which would put the `if` on its own line, and split it on the next
    // pass).
    let mut inline = vec![false; n];
    // Each inline `if`: its token, whether it starts an element of a group (after `(` or `,`),
    // and its arms' `{`.
    let mut inline_ifs: Vec<(usize, bool, Vec<usize>)> = Vec::new();
    for i in 0..n {
        if !(toks[i].class == Class::Ident && text(i) == "if") || i == 0 {
            continue;
        }
        let p = i - 1;
        let value_position = (toks[p].class == Class::Punct
            && matches!(
                text(p),
                "=" | "+=" | "-=" | "*=" | "|=" | "&=" | "^=" | "(" | ","
            ))
            || (toks[p].class == Class::Ident && text(p) == "return");
        if !value_position {
            continue;
        }
        let eq = p;
        // The end of the value: the statement's `;`, or the `,` / closer that ends the
        // argument, outside every bracket the value opens.
        let mut depth = 0usize;
        let mut end = None;
        for (k, tok) in toks.iter().enumerate().take(n).skip(i) {
            if tok.class == Class::Punct {
                match text(k) {
                    "{" | "(" | "[" => depth += 1,
                    "}" | ")" | "]" => {
                        if depth == 0 {
                            end = Some(k);
                            break;
                        }
                        depth -= 1;
                    }
                    ";" | "," if depth == 0 => {
                        end = Some(k);
                        break;
                    }
                    _ => {}
                }
            }
        }
        let Some(end) = end else {
            continue;
        };
        let one_line = (i..=end)
            .all(|k| toks[k].newlines_before == 0 && toks[k].leading.is_empty())
            && toks[end].class == Class::Punct;
        let braces: Vec<usize> = (eq + 1..end)
            .filter(|&k| is_punct(k, "{") && toks[k].class == Class::Punct)
            .collect();
        let simple = !braces.is_empty()
            && (eq + 1..end).all(|k| toks[k].class != Class::Raw)
            && braces.iter().all(|&o| {
                partner[o].is_some_and(|c| {
                    c > o + 1
                        && (o + 1..c).all(|k| {
                            !(toks[k].class == Class::Punct && matches!(text(k), "{" | "}" | ";"))
                        })
                })
            });
        if one_line && simple {
            // Its own arms: not a brace of its test (`if unsafe { .. } {`, or a value nested
            // in the test's group), which keeps its own layout.
            let arms: Vec<usize> = braces
                .into_iter()
                .filter(|&o| {
                    enclosing[o] == enclosing[i] && !unsafe_openers.contains(&toks[o].start)
                })
                .collect();
            for &o in &arms {
                inline[o] = true;
                if let Some(c) = partner[o] {
                    inline[c] = true;
                }
            }
            inline_ifs.push((i, matches!(text(p), "(" | ","), arms));
        }
    }

    // Frame kinds.
    let mut frame = vec![None; n];
    // Process innermost-first so `BrokenGroup` can see nested non-empty blocks: iterate openers
    // in order of decreasing index (inner openers come later).
    let mut openers: Vec<usize> = (0..n)
        .filter(|&i| toks[i].class == Class::Punct && matches!(text(i), "{" | "(" | "[" | "#["))
        .filter(|&i| partner[i].is_some())
        .collect();
    openers.reverse();
    let non_empty = |o: usize, c: usize| c > o + 1 || !toks[c].leading.is_empty();
    for &o in &openers {
        let c = partner[o].expect("filtered");
        let kind = if text(o) == "{" {
            if o > 0 && is_punct(o - 1, "::") {
                Frame::UseBrace
            } else if inline[o] {
                Frame::InlineBlock
            } else if unsafe_openers.contains(&toks[o].start) {
                let single_line = (o + 1..=c).all(|k| {
                    toks[k].leading.is_empty()
                        && !matches!(
                            frame[k],
                            Some(
                                Frame::Block
                                    | Frame::ExprBlock
                                    | Frame::LineBlock
                                    | Frame::BrokenGroup
                            )
                        )
                }) && toks[o..=c].iter().map(|t| t.text.len() + 1).sum::<usize>()
                    <= 88;
                if single_line {
                    Frame::InlineUnsafe
                } else {
                    Frame::ExprBlock
                }
            } else if compact && one_line_block(toks, &partner, &frame, o, c) {
                Frame::LineBlock
            } else {
                Frame::Block
            }
        } else if !non_empty(o, c) {
            Frame::Group
        } else if text(o) == "("
            && c >= o + 5
            && is_punct(c - 1, "}")
            && partner[c - 1].is_some_and(|bo| {
                bo >= o + 4
                    && is_punct(bo - 1, "|")
                    && toks[bo - 2].class == Class::Ident
                    && is_punct(bo - 3, "|")
                    && (bo - 3 == o + 1 || is_punct(bo - 4, ","))
                    && (o + 1..=bo)
                        .all(|k| toks[k].newlines_before == 0 && toks[k].leading.is_empty())
            })
        {
            // A trailing closure call like `.any(|p| { ... })` keeps `(` inline with the closure
            // header.
            Frame::Group
        } else if text(o) == "("
            && c >= o + 4
            && is_punct(o + 1, "||")
            && is_punct(c - 1, "}")
            && partner[c - 1] == Some(o + 2)
            && (o + 1..=o + 2).all(|k| toks[k].newlines_before == 0 && toks[k].leading.is_empty())
        {
            // `on_drop(|| { ... })` keeps `(` inline with the closure header too.
            Frame::Group
        } else {
            let mut broken = false;
            for k in o + 1..=c {
                if toks[k].newlines_before > 0 || !toks[k].leading.is_empty() {
                    broken = true;
                    break;
                }
                if toks[k].class == Class::Raw && toks[k].text.contains('\n') {
                    broken = true;
                    break;
                }
                if k < c
                    && matches!(
                        frame[k],
                        Some(Frame::Block | Frame::ExprBlock | Frame::LineBlock)
                    )
                    && partner[k].is_some_and(|kc| non_empty(k, kc))
                {
                    broken = true;
                    break;
                }
                if k < c && frame[k] == Some(Frame::BrokenGroup) {
                    broken = true;
                    break;
                }
            }
            if broken {
                Frame::BrokenGroup
            } else {
                Frame::Group
            }
        };
        frame[o] = Some(kind);
        frame[c] = Some(kind);
    }
    // A one-line `if` value starting an element of a group that breaks for another reason
    // starts its own line, which the next pass would split: its arms split now. (After `=`
    // it stays on its line.)
    for (i, element, arms) in inline_ifs {
        if element && enclosing[i].is_some_and(|g| frame[g] == Some(Frame::BrokenGroup)) {
            for o in arms {
                frame[o] = Some(Frame::Block);
                if let Some(c) = partner[o] {
                    frame[c] = Some(Frame::Block);
                }
            }
        }
    }

    // Turbofish / `Result<...>` generics.
    let mut generic_open = vec![false; n];
    let mut generic_close = vec![false; n];
    for i in 1..n {
        if is_punct(i, "<")
            && (is_punct(i - 1, "::")
                || (toks[i - 1].class == Class::Ident
                    && matches!(text(i - 1), "Result" | "Option" | "Mutex" | "MutexGuard")))
        {
            let mut depth = 0usize;
            for j in i + 1..n {
                if is_punct(j, "<") {
                    depth += 1;
                } else if is_punct(j, ">") {
                    if depth == 0 {
                        generic_open[i] = true;
                        generic_close[j] = true;
                        break;
                    }
                    depth -= 1;
                } else if toks[j].class == Class::Punct && matches!(text(j), ";" | "{" | "}" | "=")
                {
                    break;
                }
            }
        }
    }

    // An iterator combinator's test `.any(|p| p.attr[3] == 1)` (after `(` or `,`, a `|`
    // starts no binary operand).
    let mut closure_open = vec![false; n];
    let mut closure_close = vec![false; n];
    for i in 1..n.saturating_sub(3) {
        if is_punct(i, "|")
            && (is_punct(i - 1, "(") || is_punct(i - 1, ","))
            && toks[i + 1].class == Class::Ident
            && is_punct(i + 2, "|")
        {
            closure_open[i] = true;
            closure_close[i + 2] = true;
        }
    }

    // `#[name]` / `#[name(...)]` attributes.
    let mut attr_at = vec![false; n];
    let mut attr_close = vec![false; n];
    for i in 0..n {
        if is_punct(i, "#[")
            && let Some(c) = partner[i]
        {
            attr_at[i] = true;
            attr_close[c] = true;
        }
    }

    // Advertisement deltas `advertises: [hunger +75]`.
    let mut sign_op = vec![false; n];
    for i in 1..n {
        if toks[i].class == Class::Punct
            && matches!(text(i), "+" | "-")
            && toks[i - 1].class == Class::Ident
            && let Some(g) = enclosing[i]
            && is_punct(g, "[")
            && g >= 2
            && (is_punct(g - 1, ":") || is_punct(g - 1, "="))
            && toks[g - 2].class == Class::Ident
            && text(g - 2) == "advertises"
        {
            sign_op[i] = true;
        }
    }

    // Unary operators.
    let mut unary = vec![false; n];
    for i in 0..n {
        if toks[i].class != Class::Punct || !matches!(text(i), "-" | "*" | "&" | "!") {
            continue;
        }
        if text(i) == "!" {
            unary[i] = true;
            continue;
        }
        let operand_end = i > 0 && {
            let p = &toks[i - 1];
            match p.class {
                Class::Ident => !is_space_keyword(&p.text),
                Class::Number | Class::Str | Class::Color => true,
                // `break 'l -x` cannot parse; a label ends no operand.
                Class::Raw | Class::Label => false,
                Class::Punct => matches!(p.text.as_str(), ")" | "]" | "?") || generic_close[i - 1],
            }
        };
        unary[i] = !operand_end;
    }

    let mut dead_entry = vec![false; n];
    let mut dead_footer = vec![false; n];
    // A `dead_nodes` word starting a statement: after a statement's `;` or `}`, a `raw { .. }`
    // block, a block's `{`, or a tail value's last token. In an operand
    // (`if dead_nodes { .. }`) it is a variable.
    let starts_statement = |w: usize| {
        w == 0 || {
            let p = &toks[w - 1];
            match p.class {
                Class::Ident => !is_space_keyword(&p.text),
                Class::Number | Class::Str | Class::Color | Class::Raw => true,
                Class::Label => false,
                Class::Punct => {
                    matches!(p.text.as_str(), ";" | "{" | "}" | ")" | "]" | "?")
                        || generic_close[w - 1]
                }
            }
        }
    };
    for o in 1..n {
        if is_punct(o, "{")
            && toks[o - 1].class == Class::Ident
            && text(o - 1) == "dead_nodes"
            && starts_statement(o - 1)
            && let Some(c) = partner[o]
        {
            for k in o + 1..c {
                dead_entry[k] = enclosing[k] == Some(o);
            }
            dead_footer[o - 1] = c + 1 < n && is_punct(c + 1, "}");
        }
    }
    let mut a = Analysis {
        dead_entry,
        dead_footer,
        partner,
        frame,
        generic_open,
        generic_close,
        closure_open,
        closure_close,
        attr_at,
        attr_close,
        sign_op,
        unary,
        enclosing,
        forced_blank: vec![false; n],
    };
    let mut forced = vec![false; n];
    scan_members(toks, &a, 0, n, &mut forced);
    a.forced_blank = forced;
    a
}

/// Whether the `{` at `o` (closing at `c`) opens an `unsafe { stmt; }` statement block or a
/// match arm's block (`pat => { stmt; }`) that may print on one line: `unsafe` or `=>`
/// before it, one statement ending at its `}` (the only `;`
/// in it), no brace, raw block or attribute inside (so no nested `if`, `match`, loop or
/// closure body), no group that breaks over lines, and no comment from `{` through the
/// line's end after `}` and the `,`, `;` or `)` it takes (a comment there stays with the
/// statement's line). Each fact is kept by the output, so the choice is the same on every
/// pass; the line's width and any `antics-lint:` directive above it are checked when it
/// is printed.
fn one_line_block(
    toks: &[Tok],
    partner: &[Option<usize>],
    frame: &[Option<Frame>],
    o: usize,
    c: usize,
) -> bool {
    let punct = |k: usize, s: &str| toks[k].class == Class::Punct && toks[k].text == s;
    // The line's end: past the `,`, `;` or `)` that `}` takes on its line.
    let mut after = c + 1;
    while toks.get(after).is_some_and(|t| {
        t.leading.is_empty()
            && t.class == Class::Punct
            && matches!(t.text.as_str(), "," | ";" | ")")
    }) {
        after += 1;
    }
    o > 0
        && ((toks[o - 1].class == Class::Ident && toks[o - 1].text == "unsafe")
            || punct(o - 1, "=>"))
        && toks[o].leading.is_empty()
        && c >= o + 3
        && punct(c - 1, ";")
        && (o + 1..=c).all(|k| toks[k].leading.is_empty())
        && (o + 1..c - 1).all(|k| {
            toks[k].class != Class::Raw
                && !(toks[k].class == Class::Punct
                    && matches!(toks[k].text.as_str(), "{" | "}" | ";" | "#["))
                && !(partner[k].is_some() && frame[k] == Some(Frame::BrokenGroup))
        })
        && toks
            .get(after)
            .is_some_and(|t| t.leading.first().is_none_or(|cm| cm.newlines_before > 0))
}

/// Walks the members of one container (`start..end`, exclusive) and marks forced blank lines.
fn scan_members(toks: &[Tok], a: &Analysis, start: usize, end: usize, forced: &mut [bool]) {
    let is_punct = |i: usize, s: &str| toks[i].class == Class::Punct && toks[i].text == s;
    let mut prev: Option<(&'static str, bool)> = None;
    let mut i = start;
    while i < end {
        let member_start = i;
        let kind = member_kind(toks, a, i);
        let mut ends_block = false;
        let mut j = i;
        let mut seen_container_body = false;
        let member_end = loop {
            if j >= end {
                break end - 1;
            }
            let t = &toks[j];
            if t.class == Class::Raw {
                j += 1;
                continue;
            }
            if t.class == Class::Punct && matches!(t.text.as_str(), "{" | "(" | "[" | "#[") {
                let Some(c) = a.partner[j] else {
                    j += 1;
                    continue;
                };
                let non_empty_block = (matches!(a.frame[j], Some(Frame::Block | Frame::LineBlock))
                    || (kind == "strings" && a.frame[j] == Some(Frame::BrokenGroup)))
                    && (c > j + 1 || !toks[c].leading.is_empty());
                if a.frame[j] == Some(Frame::Block) && kind == "impl" && !seen_container_body {
                    seen_container_body = true;
                    scan_members(toks, a, j + 1, c, forced);
                }
                j = c;
                ends_block = non_empty_block
                    && (is_punct(j, "}") || (kind == "strings" && is_punct(j, "]")));
                if is_punct(j, "}") {
                    match toks.get(j + 1) {
                        Some(next)
                            if next.class == Class::Punct
                                && matches!(next.text.as_str(), ";" | ",")
                                && j + 1 < end =>
                        {
                            break j + 1;
                        }
                        Some(next) if next.class == Class::Ident && next.text == "else" => {
                            j += 1;
                            continue;
                        }
                        _ => break j,
                    }
                }
                j += 1;
                continue;
            }
            if t.class == Class::Punct && matches!(t.text.as_str(), ";" | ",") {
                break j;
            }
            ends_block = false;
            j += 1;
        };
        if let Some((pkind, pblock)) = prev {
            // Plain fields group however the author chose.
            let kind_change = pkind != kind && pkind != "field" && kind != "field";
            forced[member_start] = pblock || ends_block || kind_change;
        }
        prev = Some((kind, ends_block));
        i = member_end + 1;
    }
}

fn member_kind(toks: &[Tok], a: &Analysis, mut i: usize) -> &'static str {
    let mut is_strings = false;
    loop {
        let Some(t) = toks.get(i) else {
            return "field";
        };
        if t.class == Class::Punct && t.text == "#[" && a.attr_at[i] {
            if toks
                .get(i + 1)
                .is_some_and(|n| n.class == Class::Ident && n.text == "strings")
            {
                is_strings = true;
            }
            // Skip `#[...]`.
            match a.partner.get(i).copied().flatten() {
                Some(c) => {
                    i = c + 1;
                    continue;
                }
                None => return "field",
            }
        }
        if t.class == Class::Ident && t.text == "pub" {
            i += 1;
            continue;
        }
        if t.class == Class::Ident {
            if t.text == "const" {
                if is_strings {
                    return "strings";
                }
                if toks.get(i + 1).is_some_and(|n| n.class == Class::Ident)
                    && toks
                        .get(i + 2)
                        .is_some_and(|n| n.class == Class::Punct && n.text == ":")
                    && let Some(ty) = toks.get(i + 3)
                    && ty.class == Class::Ident
                {
                    match ty.text.as_str() {
                        "Sound" => return "sound",
                        "Slot" => return "slot",
                        _ => {}
                    }
                }
                return "const";
            }
            return member_keyword(&t.text).unwrap_or("field");
        }
        return "field";
    }
}
