//! Import grouping, empty-`if` calls, text rewrites and raw builtin spellings.

use super::*;

/// `text` with the `use` lines of its leading block that import single names from one
/// module joined into one braced, sorted line (`use std::flags::{Expansions, ObjectFlags};`).
/// A glob or already-braced line stays as it is.
pub(super) fn group_imports(text: &str) -> String {
    let header: usize = text
        .split_inclusive('\n')
        .take_while(|l| l.starts_with("//"))
        .map(str::len)
        .sum();
    let rest = &text[header..];
    let block = header + rest.len() - rest.trim_start_matches('\n').len();
    let mut end = block;
    let mut lines: Vec<&str> = Vec::new();
    for line in text[block..].split_inclusive('\n') {
        let l = line.trim_end();
        if !(l.starts_with("use ") && l.ends_with(';')) {
            break;
        }
        lines.push(l);
        end += line.len();
    }
    let mut groups: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut kept: Vec<String> = Vec::new();
    for l in &lines {
        let path = &l["use ".len()..l.len() - 1];
        match path.rsplit_once("::") {
            Some((module, name))
                if !name.is_empty()
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
            {
                groups.entry(module).or_default().insert(name);
            }
            _ => kept.push((*l).to_owned()),
        }
    }
    if groups.values().all(|names| names.len() < 2) {
        return text.to_owned();
    }
    for (module, names) in groups {
        let names: Vec<&str> = names.into_iter().collect();
        kept.push(if names.len() == 1 {
            format!("use {module}::{};", names[0])
        } else {
            format!("use {module}::{{{}}};", names.join(", "))
        });
    }
    kept.sort();
    let mut out = text[..block].to_owned();
    for l in kept {
        out.push_str(&l);
        out.push('\n');
    }
    out.push_str(&text[end..]);
    out
}

/// One text rewrite of the final source: a byte range and its replacement (an `if f(..) {}`
/// statement written `let _ = f(..);`, a cell written by name, a flag method).
#[derive(Clone, Debug)]
pub(super) struct Rewrite {
    pub(super) range: std::ops::Range<usize>,
    pub(super) text: String,
}

/// Every statement `if f(..) {}` (or `if !f(..) {}`) whose test is a call alone (a path or
/// method chain ending in its arguments), with an empty block (no comment) and no `else`,
/// that is not the `if` of an `else if`, as `let _ = f(..);`. `raw { }` bodies are one
/// token, so `.air` is never touched.
pub(super) fn empty_if_calls(text: &str) -> Vec<Rewrite> {
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        if !matches!(kind(i), Some(K::Ident(w)) if w == "if") {
            continue;
        }
        // A statement of its own: after `{`, `}`, `;` or a `raw { }` block (one token), not
        // after `else` or inside an expression.
        if i == 0
            || !matches!(
                tokens[i - 1].kind,
                K::LBrace | K::RBrace | K::Semicolon | K::RawBlock(_)
            )
        {
            continue;
        }
        let Some((first, k)) = call_test(&tokens, i) else {
            continue;
        };
        if kind(k + 1) != Some(&K::RBrace) {
            continue;
        }
        if matches!(kind(k + 2), Some(K::Ident(w)) if w == "else") {
            continue;
        }
        let (Some(start), Some(test), Some(open), Some(close)) = (
            offsets.of(&tokens[i]),
            offsets.of(&tokens[first]),
            offsets.of(&tokens[k]),
            offsets.of(&tokens[k + 1]),
        ) else {
            continue;
        };
        // Nothing but blank space between the braces (a comment is no token).
        if !text[open + 1..close].trim().is_empty() {
            continue;
        }
        out.push(Rewrite {
            range: start..close + 1,
            text: format!("let _ = {};", text[test..open].trim()),
        });
    }
    out
}

/// The test of the `if` at token `i` when it is a call alone (`f(..)`, `!f(..)`, a path or
/// method chain ending in its arguments): its first token (after any `!`) and the `{` that
/// follows it.
fn call_test(tokens: &[sims_antics::v2::lexer::Token], i: usize) -> Option<(usize, usize)> {
    use sims_antics::v2::lexer::TokenKind as K;
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let negated = kind(i + 1) == Some(&K::Bang);
    let first = i + 1 + usize::from(negated);
    // The test: `name(::name|.name)* ( .. )` and further `.name( .. )` links, then `{`.
    let mut k = first;
    let mut call = false;
    let mut ok = matches!(kind(k), Some(K::Ident(_)));
    while ok {
        match kind(k) {
            Some(K::Ident(_)) => {
                k += 1;
                call = false;
            }
            Some(K::ColonColon | K::Dot) if matches!(kind(k + 1), Some(K::Ident(_))) => {
                k += 1;
            }
            Some(K::LParen) if matches!(kind(k - 1), Some(K::Ident(_))) => {
                // Skip to the matching `)`.
                let mut depth = 0usize;
                let mut j = k;
                loop {
                    match kind(j) {
                        Some(K::LParen) => depth += 1,
                        Some(K::RParen) => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        Some(K::LBrace | K::RBrace | K::Semicolon | K::Eof) | None => {
                            ok = false;
                            break;
                        }
                        _ => {}
                    }
                    j += 1;
                }
                k = j + 1;
                call = true;
                if matches!(kind(k), Some(K::Dot)) {
                    k += 1;
                }
            }
            Some(K::LBrace) => break,
            _ => ok = false,
        }
    }
    (ok && call && kind(k) == Some(&K::LBrace)).then_some((first, k))
}

/// Every `if f(..) { A } else { A }` (or `if !f(..)`) whose test is a call alone
/// ([`call_test`]) and whose branches are the same tokens, with no comment in it, as `let _ =
/// f(..); A`: the call still runs, and both of its exits reach `A`. A statement of its own
/// only when `A` declares nothing at its top level (its names would reach the statements
/// after it); the `if` of an `else if` is `else { let _ = f(..); A }`. Outermost first: the
/// twins inside one are found once it is in `refused` (its text).
pub(super) fn if_twin_calls(text: &str, refused: &BTreeSet<String>) -> Vec<Rewrite> {
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let Some(close) = matching_braces(&tokens) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let mut out = Vec::new();
    let mut after = 0;
    for i in 0..tokens.len() {
        if i < after || !matches!(kind(i), Some(K::Ident(w)) if w == "if") || i == 0 {
            continue;
        }
        let else_tail = matches!(&tokens[i - 1].kind, K::Ident(w) if w == "else");
        if !else_tail
            && !matches!(
                tokens[i - 1].kind,
                K::LBrace | K::RBrace | K::Semicolon | K::RawBlock(_)
            )
        {
            continue;
        }
        let Some((first, open)) = call_test(&tokens, i) else {
            continue;
        };
        let then_close = close[&open];
        let else_open = then_close + 2;
        if !matches!(kind(then_close + 1), Some(K::Ident(w)) if w == "else")
            || kind(else_open) != Some(&K::LBrace)
        {
            continue;
        }
        let else_close = close[&else_open];
        let then_kinds = tokens[open + 1..then_close].iter().map(|t| &t.kind);
        if then_close == open + 1
            || !then_kinds.eq(tokens[else_open + 1..else_close].iter().map(|t| &t.kind))
        {
            continue;
        }
        // Names the branch declares at its top level.
        let mut depth = 0usize;
        let mut binds = false;
        for t in &tokens[open + 1..then_close] {
            match &t.kind {
                K::LBrace => depth += 1,
                K::RBrace => depth -= 1,
                K::Ident(w) if depth == 0 && w == "let" => binds = true,
                _ => {}
            }
        }
        if binds && !else_tail {
            continue;
        }
        let (Some(start), Some(test), Some(o), Some(c), Some(e)) = (
            offsets.of(&tokens[i]),
            offsets.of(&tokens[first]),
            offsets.of(&tokens[open]),
            offsets.of(&tokens[then_close]),
            offsets.of(&tokens[else_close]),
        ) else {
            continue;
        };
        let whole = &text[start..=e];
        if whole.contains("//") || whole.contains("/*") || refused.contains(whole) {
            continue;
        }
        let discard = format!(
            "let _ = {};\n{}",
            text[test..o].trim(),
            text[o + 1..c].trim()
        );
        out.push(Rewrite {
            range: start..e + 1,
            text: if else_tail {
                format!("{{\n{discard}\n}}")
            } else {
                discard
            },
        });
        // Twins inside this one are tried on a later pass (the ranges must not overlap).
        after = else_close + 1;
    }
    out
}

/// `text` with each rewrite's range written as its replacement (ranges are disjoint; they
/// are applied in order of position).
pub(super) fn apply_rewrites(text: &str, rewrites: &[Rewrite]) -> String {
    let mut sorted: Vec<&Rewrite> = rewrites.iter().collect();
    sorted.sort_by_key(|r| (r.range.start, r.range.end));
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for d in sorted {
        out.push_str(&text[done..d.range.start]);
        out.push_str(&d.text);
        done = d.range.end;
    }
    out.push_str(&text[done..]);
    out
}

/// `text` with every rewrite of `groups` applied.
pub(super) fn apply_groups(text: &str, groups: &[Vec<Rewrite>]) -> String {
    let all: Vec<Rewrite> = groups.iter().flatten().cloned().collect();
    apply_rewrites(text, &all)
}

/// The skill each person word holds, as `sim.skill.<name>` names it (the lowering's own
/// table, `skill_by_name`).
pub(super) const SKILL_WORDS: [(i64, &str); 6] = [
    (10, "cooking"),
    (11, "charisma"),
    (12, "mechanical"),
    (15, "creativity"),
    (17, "body"),
    (18, "logic"),
];

/// The byte just past token `t`, for an identifier or a punctuation token (whose text is
/// its spelling); `None` on a line [`TokenOffsets`] cannot place.
pub(super) fn token_end(
    offsets: &TokenOffsets,
    t: &sims_antics::v2::lexer::Token,
) -> Option<usize> {
    use sims_antics::v2::lexer::TokenKind as K;
    let len = match &t.kind {
        K::Ident(s) => s.len(),
        K::ColonColon => 2,
        K::LBracket | K::RBracket | K::LParen | K::RParen | K::Semicolon | K::Dot | K::Bang => 1,
        _ => return None,
    };
    Some(offsets.of(t)? + len)
}

/// For each `{` token, the index of its matching `}` (`None` when the braces do not balance).
pub(super) fn matching_braces(
    tokens: &[sims_antics::v2::lexer::Token],
) -> Option<BTreeMap<usize, usize>> {
    use sims_antics::v2::lexer::TokenKind as K;
    let mut open = Vec::new();
    let mut out = BTreeMap::new();
    for (i, t) in tokens.iter().enumerate() {
        match t.kind {
            K::LBrace => open.push(i),
            K::RBrace => {
                out.insert(open.pop()?, i);
            }
            _ => {}
        }
    }
    open.is_empty().then_some(out)
}

/// The stack object's neighborhood record cell `scope(24 | 32, index)` read through
/// `handle`: a field (24) or its person's word (32), by the `i16` names PR I-4 gives (the
/// `ObjectId`, `bool` and enum ones would type their uses differently), else by number.
pub(super) fn neighbor_cell(handle: &str, scope: u8, index: i16) -> String {
    let name = match (scope, index) {
        (24, 2) => Some("age"),
        (24, 5) => Some("friend_count"),
        (24, 6) => Some("family_house"),
        (24, 9) => Some("family_friend_count"),
        (32, 0) => Some("posture"),
        (32, 21) => Some("outfit_variant"),
        (32, 22) => Some("hand_left"),
        (32, 23) => Some("hand_right"),
        (32, 34) => Some("pets_outside"),
        (32, 56) => Some("job_type"),
        (32, 57) => Some("job_level"),
        (32, 60) => Some("skin_tone"),
        (32, 61) => Some("family"),
        (32, 67) => Some("home_house"),
        (32, 77) => Some("date_partner"),
        (32, FAME) => Some("fame"),
        _ => None,
    };
    match name {
        Some(name) => format!("{handle}.neighbor.{name}"),
        None if scope == 24 => format!("{handle}.neighbor.field[{index}]"),
        None => format!("{handle}.neighbor.person[{index}]"),
    }
}

/// Every `raw { }` block whose statements v2 all spells as builtins (what lint
/// `manual_raw_has_builtin` asks for), as those statements, one rewrite per block:
/// - `scope(27, N) := v` and `temp[K] := scope(27, N)`, for `N` and `K` in `0..=7` and `v`
///   a number or `temp[K]`: the stack object's sprite flag `temp[N]`, as
///   `stack_obj.sprite_flags[temp[N]]`;
/// - `remove_object(T)` / `remove_object(T, flags: F)` with `T` the frame's object (`0`,
///   `me`, `self`) or the stack object (`1`, `stack_obj`), as `me.remove(..)` or
///   `stack_obj.remove(..)`, with `no_yield: true` / `skip_resets: true` for flags 1 and 2
///   (`flags: F` for any other bit);
/// - `clear_motive_changes()` with an optional `pad(I: 0xNN, ..)`, as
///   `clear_motive_changes(padI: 0xNN, ..)`;
/// - `temp[K] := scope(24, N)` (`N` in `0..=9`) and `temp[K] := scope(32, N)`, the stack
///   object's neighborhood record ([`neighbor_cell`]);
/// - `play_sound(S [, stack_obj | true | false]) pad(I: 0xNN, ..)` with a literal sound and
///   no pad of bytes 0, 1 or 4, as `play_sound(S, stack_obj | false, padI: 0xNN, ..)`;
/// - a store to or from a frame word `local[N]` ([`raw_local_line`]), which the locals pass
///   left raw in a tree it blamed as a whole.
///
/// The lifter writes these itself only in trees that keep the wave 2 and 3 idioms; the
/// caller keeps a rewrite only if the file builds the same bytes. Each rewrite comes with
/// the raw statements it takes away.
pub(super) fn raw_builtin_spellings(
    text: &str,
    guids: &BTreeMap<u32, String>,
) -> Vec<(Rewrite, usize)> {
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let mut out = Vec::new();
    for t in &tokens {
        let K::RawBlock(body) = &t.kind else {
            continue;
        };
        let Some(start) = offsets.of(t) else {
            continue;
        };
        let Some(brace) = text[start..].find('{').map(|b| start + b) else {
            continue;
        };
        let end = brace + 1 + body.len() + 1;
        if text.get(brace + 1..end - 1) != Some(body.as_str())
            || text.get(end - 1..end) != Some("}")
            || !text[start..brace].trim_end().ends_with("raw")
        {
            continue;
        }
        let Some(stmts) = raw_builtin_body(body, guids) else {
            continue;
        };
        let line_start = text[..start].rfind('\n').map_or(0, |n| n + 1);
        let indent = &text[line_start..start];
        if !indent.chars().all(|c| c == ' ') {
            continue;
        }
        let rewrite = Rewrite {
            range: start..end,
            text: stmts.join(&format!("\n{indent}")),
        };
        out.push((rewrite, stmts.len()));
    }
    out
}

/// `rewrites` without the second and later copies of an edit (the `keep_layout` pin two
/// blocks of one tree both bring).
pub(super) fn unique_rewrites(rewrites: Vec<(Rewrite, usize)>) -> Vec<(Rewrite, usize)> {
    let mut out: Vec<(Rewrite, usize)> = Vec::new();
    for (w, n) in rewrites {
        if !out
            .iter()
            .any(|(o, _)| o.range == w.range && o.text == w.text)
        {
            out.push((w, n));
        }
    }
    out
}

/// The edit adding `keep_layout` to the `#[bhav(..)]` header of the tree that byte `pos` of
/// `text` is in (the last header line before it), or `None` when that tree has no such
/// one-line header or keeps its layout already.
pub(super) fn keep_layout_pin(text: &str, pos: usize) -> Option<Rewrite> {
    let mut end = pos;
    loop {
        let start = text[..end].rfind('\n').map_or(0, |n| n + 1);
        let line = &text[start..end];
        let trimmed = line.trim_start();
        if trimmed.starts_with("#[id(") {
            return None;
        }
        if trimmed.starts_with("#[bhav(") {
            let body = line.trim_end();
            if unquoted(body).contains("keep_layout") || !body.ends_with(")]") {
                return None;
            }
            let at = start + body.len() - 2;
            return Some(Rewrite {
                range: at..at,
                text: ", keep_layout".to_owned(),
            });
        }
        if start == 0 {
            return None;
        }
        end = start - 1;
    }
}

/// `line` without its string literals (a `label = ".."` may hold any text), each replaced
/// by `""`.
fn unquoted(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '"' {
            while let Some(q) = chars.next() {
                match q {
                    '\\' => {
                        chars.next();
                    }
                    '"' => {
                        out.push('"');
                        break;
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// The id of the tree whose header (`#[bhav(id = N, ..)]` or `#[id(N)]`) is the last one
/// before byte `pos` of `text`.
pub(super) fn tree_id_before(text: &str, pos: usize) -> Option<u16> {
    text[..pos].lines().rev().find_map(|l| {
        let rest = l.trim_start();
        let rest = rest
            .strip_prefix("#[bhav(id = ")
            .or_else(|| rest.strip_prefix("#[id("))?;
        let digits = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        rest[..digits].parse().ok()
    })
}

/// The v2 statement of one raw `.air` line naming a frame word `local[N]`, as lint
/// `manual_raw_has_builtin` spells it (#515): `DST OP SRC`, single spaces apart, where DST is
/// `local[N]` (N `0..=255`), `temp[0..=7]`, `param[N]` or `stack_obj`, SRC is one of those or
/// a literal, and OP is `:=` (v2 `=`), a compound assignment, `flag_set` or `flag_clear`; or
/// `set_to_next(..)` into `local[N]` ([`set_to_next_local`]). A line naming no `local[N]` is
/// left to the other spellings. Only a candidate: the caller
/// keeps it when the object builds the same bytes.
pub(super) fn raw_local_line(stmt: &str, guids: &BTreeMap<u32, String>) -> Option<String> {
    let index = |cell: &str, base: &str| -> Option<u16> {
        cell.strip_prefix(base)?
            .strip_prefix('[')?
            .strip_suffix(']')?
            .parse()
            .ok()
    };
    let local = |c: &str| index(c, "local").is_some_and(|n| n <= 255);
    let cell = |c: &str| {
        local(c)
            || index(c, "temp").is_some_and(|n| n <= 7)
            || index(c, "param").is_some()
            || c == "stack_obj"
    };
    // A decimal or `0x` literal in `-32768..=32767`.
    let literal = |c: &str| {
        let (neg, digits) = c.strip_prefix('-').map_or((false, c), |d| (true, d));
        let n = match digits.strip_prefix("0x") {
            Some(hex) if hex.chars().all(|ch| ch.is_ascii_hexdigit()) => {
                i64::from_str_radix(hex, 16).ok()
            }
            Some(_) => None,
            None if digits.chars().all(|ch| ch.is_ascii_digit()) => digits.parse::<i64>().ok(),
            None => None,
        };
        n.is_some_and(|n| (-32768..=32767).contains(&if neg { -n } else { n }))
    };
    if let Some(call) = stmt.strip_prefix("set_to_next") {
        return set_to_next_local(call, local, guids);
    }
    let mut parts = stmt.split(' ');
    let (Some(dst), Some(op), Some(src), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    if !(local(dst) || local(src)) || !cell(dst) || !(cell(src) || literal(src)) {
        return None;
    }
    match op {
        ":=" => Some(format!("{dst} = {src};")),
        "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" => Some(format!("{dst} {op} {src};")),
        "flag_set" => Some(format!("{dst}.set_bit({src});")),
        "flag_clear" => Some(format!("{dst}.clear_bit({src});")),
        _ => None,
    }
}

/// `set_to_next(MODE, ..)` (the text after the name) into a frame word, as lint
/// `manual_raw_has_builtin` spells it: MODE a mode name or a literal in `0..=12` but 9 (which
/// takes `local:`), then a `guid:` (or positional) literal GUID and one `dest:` / `into:`
/// that `local` accepts; `.air`'s `into:` is v2's `dest:`. As the lifter writes the step
/// itself: a mode literal by its name, and a GUID by its `guids` constant (`None` when a
/// GUID-sized one has none, which lint `magic_guid_literal` would ask for). `None` for
/// anything else.
fn set_to_next_local(
    call: &str,
    local: impl Fn(&str) -> bool,
    guids: &BTreeMap<u32, String>,
) -> Option<String> {
    const MODES: &[(&str, u8)] = &[
        ("all", 0),
        ("person", 1),
        ("non_person", 2),
        ("part", 3),
        ("tile", 3),
        ("guid", 4),
        ("neighbor", 5),
        ("category", 6),
        ("neighbor_guid", 7),
        ("on_tile", 8),
        ("career", 10),
        ("family", 12),
    ];
    let guid = |v: &str| -> Option<String> {
        let g = match v.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => v.parse::<u32>().ok()?,
        };
        match guids.get(&g) {
            Some(name) => Some(name.clone()),
            None if g > 0xFFFF => None,
            None => Some(v.to_owned()),
        }
    };
    let inner = call.trim().strip_prefix('(')?.strip_suffix(')')?;
    let args: Vec<&str> = inner.split(',').map(str::trim).collect();
    let (mode, opts) = args.split_first()?;
    let mode_num = MODES
        .iter()
        .find(|(w, _)| w == mode)
        .map(|(_, n)| *n)
        .or_else(|| mode.parse::<u8>().ok().filter(|n| *n <= 12 && *n != 9))?;
    let mut guid_val: Option<String> = None;
    let mut dest_var: Option<String> = None;
    for o in opts {
        match o.split_once(':').map(|(k, v)| (k.trim(), v.trim())) {
            Some(("guid", v)) if guid_val.is_none() => guid_val = Some(guid(v)?),
            Some(("dest" | "into", v)) if dest_var.is_none() && local(v) => {
                dest_var = Some(v.to_owned());
            }
            None if guid_val.is_none() => guid_val = Some(guid(o)?),
            _ => return None,
        }
    }
    let dest = dest_var?;
    let mut chain = match mode_num {
        0 => "SetToNext::all()".to_owned(),
        1 => "SetToNext::person()".to_owned(),
        2 => "SetToNext::non_person()".to_owned(),
        3 => "SetToNext::part()".to_owned(),
        4 => format!(
            "SetToNext::guid({})",
            guid_val.take().unwrap_or_else(|| "0".to_owned())
        ),
        5 => "SetToNext::neighbor()".to_owned(),
        6 => "SetToNext::category()".to_owned(),
        7 => format!(
            "SetToNext::neighbor_guid({})",
            guid_val.take().unwrap_or_else(|| "0".to_owned())
        ),
        8 => "SetToNext::on_tile()".to_owned(),
        10 => "SetToNext::career()".to_owned(),
        11 => "SetToNext::mode(11)".to_owned(),
        12 => "SetToNext::family()".to_owned(),
        _ => return None,
    };
    if let Some(g) = guid_val {
        chain.push_str(&format!(".guid({g})"));
    }
    Some(format!("{chain}.step(&mut {dest});"))
}

/// `text` with the declaration of each `guids` constant that no other line (nor any of
/// `pending`, text a later step may write) names cleared to a blank line, which keeps the
/// line numbers.
pub(super) fn clear_unused_guid_consts(
    text: &str,
    guids: &BTreeMap<u32, String>,
    pending: &[String],
) -> String {
    let mut lines: Vec<&str> = text.split('\n').collect();
    for name in guids.values() {
        let decl = format!("const {name} = ");
        let is_decl = |l: &str| l.trim_start().starts_with(&decl);
        let used = lines
            .iter()
            .any(|l| !is_decl(l) && l.contains(name.as_str()))
            || pending.iter().any(|p| p.contains(name.as_str()));
        if !used && let Some(l) = lines.iter_mut().find(|l| is_decl(l)) {
            *l = "";
        }
    }
    lines.join("\n")
}

/// The v2 statements of a `raw { }` body that holds only what [`raw_builtin_spellings`]
/// spells, or `None`.
pub(super) fn raw_builtin_body(body: &str, guids: &BTreeMap<u32, String>) -> Option<Vec<String>> {
    if body.contains(['#', '"', '{', '}', '@']) || body.contains("//") || body.contains("->") {
        return None;
    }
    let number = |v: &str| {
        let v = v.trim();
        let digits = v.strip_prefix('-').unwrap_or(v);
        let ok = match digits.strip_prefix("0x") {
            Some(hex) => !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()),
            None => !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()),
        };
        ok.then(|| v.to_owned())
    };
    let small = |v: &str| v.trim().parse::<u8>().ok().filter(|n| *n <= 7);
    let temp = |v: &str| {
        let i = v
            .trim()
            .strip_prefix("temp")?
            .trim_start()
            .strip_prefix('[')?;
        small(i.strip_suffix(']')?)
    };
    let scope = |v: &str| -> Option<(u8, i16)> {
        let inner = v
            .trim()
            .strip_prefix("scope")?
            .trim_start()
            .strip_prefix('(')?;
        let (scope, n) = inner.strip_suffix(')')?.split_once(',')?;
        Some((scope.trim().parse().ok()?, n.trim().parse().ok()?))
    };
    let sprite = |v: &str| match scope(v)? {
        (27, n) => small(&n.to_string()),
        _ => None,
    };
    // The read-only neighborhood record cells.
    let neighbor = |v: &str| match scope(v)? {
        (24, n @ 0..=9) => Some(neighbor_cell("stack_obj", 24, n)),
        (32, n @ 0..=255) => Some(neighbor_cell("stack_obj", 32, n)),
        _ => None,
    };
    let mut out = Vec::new();
    for stmt in body.split(';') {
        let stmt = stmt.trim();
        if stmt.is_empty() {
            continue;
        }
        let spelled = if let Some(local) = raw_local_line(stmt, guids) {
            local
        } else if let Some((dst, src)) = stmt.split_once(":=") {
            if let Some(n) = sprite(dst) {
                let value = match temp(src) {
                    Some(k) => format!("temp[{k}]"),
                    None => number(src)?,
                };
                format!("stack_obj.sprite_flags[temp[{n}]] = {value};")
            } else {
                let k = temp(dst)?;
                let cell = match sprite(src) {
                    Some(n) => format!("stack_obj.sprite_flags[temp[{n}]]"),
                    None => neighbor(src)?,
                };
                format!("temp[{k}] = {cell};")
            }
        } else if let Some(rest) = stmt.strip_prefix("play_sound") {
            // `play_sound(N [, stack_obj | true | false]) pad(I: 0xNN, ..)`: the bytes past
            // the sound and the flags (0, 1 and 4) as `.pad(I, 0xNN)`. Unpadded, v2 would
            // rather name a declared sound, which the lifter does in place.
            let (args, pad) = rest.trim().strip_prefix('(')?.split_once(')')?;
            let mut args = args.split(',').map(str::trim);
            let sound = args.next()?.parse::<u16>().ok()?;
            let target = match args.next() {
                None | Some("false") => "false",
                Some("true" | "stack_obj") => "stack_obj",
                Some(_) => return None,
            };
            if args.next().is_some() {
                return None;
            }
            let bytes = pad
                .trim()
                .strip_prefix("pad")?
                .trim_start()
                .strip_prefix('(')?
                .strip_suffix(')')?;
            let mut pads = String::new();
            for b in bytes.split(',') {
                let (i, v) = b.split_once(':')?;
                let i = i
                    .trim()
                    .parse::<u8>()
                    .ok()
                    .filter(|i| !matches!(i, 0 | 1 | 4))?;
                pads.push_str(&format!(".pad({i}, {})", number(v)?));
            }
            format!("PlaySound::new({sound}).on({target}){pads}.play();")
        } else if let Some(rest) = stmt.strip_prefix("remove_object") {
            let inner = rest.trim().strip_prefix('(')?.strip_suffix(')')?;
            let mut args = inner.split(',').map(str::trim);
            let target = match args.next()? {
                "0" | "me" | "self" => "me",
                "1" | "stack_obj" => "stack_obj",
                _ => return None,
            };
            let mut flags = 0u8;
            for a in args {
                let (k, v) = a.split_once(':')?;
                match (k.trim(), v.trim()) {
                    ("flags", v) => flags |= v.parse::<u8>().ok()?,
                    ("no_yield", "true") => flags |= 1,
                    ("skip_resets", "true") => flags |= 2,
                    ("no_yield" | "skip_resets", "false") => {}
                    _ => return None,
                }
            }
            if flags == 0 {
                format!("{target}.remove();")
            } else {
                format!("{target}.remove({flags});")
            }
        } else {
            let rest = stmt.strip_prefix("clear_motive_changes")?;
            let rest = rest.trim().strip_prefix("()")?.trim();
            if rest.is_empty() {
                "clear_motive_changes();".to_owned()
            } else {
                let bytes = rest
                    .strip_prefix("pad")?
                    .trim_start()
                    .strip_prefix('(')?
                    .strip_suffix(')')?;
                let mut arr = CLEAR_MOTIVE_CHANGES;
                for b in bytes.split(',') {
                    let (i, v) = b.split_once(':')?;
                    let i = usize::from(i.trim().parse::<u8>().ok().filter(|i| *i < 8)?);
                    let num = number(v)?;
                    let val = match num.strip_prefix("0x") {
                        Some(hex) => u8::from_str_radix(hex, 16).ok()?,
                        None => num.parse::<u8>().ok()?,
                    };
                    arr[i] = val;
                }
                if arr != CLEAR_MOTIVE_CHANGES {
                    let items: Vec<String> = arr
                        .iter()
                        .map(|&b| {
                            if b == 0 {
                                "0".to_owned()
                            } else {
                                format!("{b:#04x}")
                            }
                        })
                        .collect();
                    format!("clear_motive_changes([{}]);", items.join(", "))
                } else {
                    "clear_motive_changes();".to_owned()
                }
            }
        };
        out.push(spelled);
    }
    (!out.is_empty()).then_some(out)
}
