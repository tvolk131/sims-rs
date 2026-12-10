//! Frame passes: unpinned locals, named parameters, tree-local unpins and negated comparisons.

use super::*;

/// One function's rewrites for a frame pass ([`unpinned_locals`], [`named_params`]): the
/// tree it is and the lines it spans.
#[derive(Clone)]
pub(super) struct FrameGroup {
    pub(super) tree: u16,
    pub(super) lines: std::ops::RangeInclusive<usize>,
    pub(super) rewrites: Vec<Rewrite>,
}

/// Each function's `#[slot(N)] let ..` declarations with the attribute dropped, one group
/// per function. A function whose `raw { }` code addresses a frame word by number
/// (`local[`) keeps them: that code and the declaration share the word.
///
/// A `#[slot(N)] let x: T;` local that may be read before definite initialization stays
/// pinned so raw frame-slot reads remain legal under strict definite-initialization.
pub(super) fn unpinned_locals(text: &str) -> Vec<FrameGroup> {
    use sims_antics::v2::ast::{ObjectMember, V2Item, V2Stmt};
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let Some(close) = matching_braces(&tokens) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    // Collect spans (line, col) of `#[slot(N)] let x: T;` declarations that require ` = 0`
    // when unpinned because `x` may be read before definite initialization.
    let mut needs_zero_init: BTreeSet<(usize, usize)> = BTreeSet::new();
    if let Ok(ast) = sims_antics::v2::parser::parse_v2_file(text) {
        let mut enums: BTreeMap<String, Option<Vec<String>>> = BTreeMap::new();
        let mut user_fns: BTreeSet<String> = BTreeSet::new();
        for item in &ast.items {
            match item {
                V2Item::Enum(e) => {
                    enums.insert(
                        e.name.clone(),
                        Some(e.variants.iter().map(|v| v.name.clone()).collect()),
                    );
                }
                V2Item::Fn(f) => {
                    user_fns.insert(f.name.clone());
                }
                V2Item::Object(o) => {
                    for m in &o.members {
                        match m {
                            ObjectMember::Enum(e) => {
                                enums.insert(
                                    e.name.clone(),
                                    Some(e.variants.iter().map(|v| v.name.clone()).collect()),
                                );
                            }
                            ObjectMember::Fn(f) => {
                                user_fns.insert(f.name.clone());
                            }
                            ObjectMember::Tree(t) => {
                                user_fns.insert(t.ident.clone());
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        fn body_has_raw_edges(stmts: &[V2Stmt]) -> bool {
            stmts.iter().any(|s| match s {
                V2Stmt::RawAir { code, .. } => code.contains("->"),
                V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                }
                | V2Stmt::IfLetSome {
                    then_body,
                    else_body,
                    ..
                } => body_has_raw_edges(then_body) || body_has_raw_edges(else_body),
                V2Stmt::Match { arms, .. } => arms.iter().any(|a| body_has_raw_edges(&a.body)),
                V2Stmt::While { body, .. } | V2Stmt::Block { body, .. } => body_has_raw_edges(body),
                V2Stmt::ForEach {
                    body, else_body, ..
                } => {
                    body_has_raw_edges(body) || else_body.as_deref().is_some_and(body_has_raw_edges)
                }
                V2Stmt::LetSome { else_body, .. } => body_has_raw_edges(else_body),
                _ => false,
            })
        }
        fn scan_body(
            stmts: &[V2Stmt],
            enums: &BTreeMap<String, Option<Vec<String>>>,
            user_fns: &BTreeSet<String>,
            raw_edges: bool,
            out: &mut BTreeSet<(usize, usize)>,
        ) {
            for (i, s) in stmts.iter().enumerate() {
                if let V2Stmt::LetUninit {
                    span,
                    name,
                    slot: Some(_),
                    ..
                } = s
                    && sims_antics_lint::first_unassigned_read(
                        &stmts[i + 1..],
                        name,
                        &|f| user_fns.contains(f),
                        raw_edges,
                        enums,
                    )
                    .is_some()
                {
                    out.insert((span.line, span.column));
                }
                match s {
                    V2Stmt::If {
                        then_body,
                        else_body,
                        ..
                    }
                    | V2Stmt::IfLetSome {
                        then_body,
                        else_body,
                        ..
                    } => {
                        scan_body(then_body, enums, user_fns, raw_edges, out);
                        scan_body(else_body, enums, user_fns, raw_edges, out);
                    }
                    V2Stmt::Match { arms, .. } => {
                        for a in arms {
                            scan_body(&a.body, enums, user_fns, raw_edges, out);
                        }
                    }
                    V2Stmt::While { body, .. } | V2Stmt::Block { body, .. } => {
                        scan_body(body, enums, user_fns, raw_edges, out);
                    }
                    V2Stmt::ForEach {
                        body, else_body, ..
                    } => {
                        scan_body(body, enums, user_fns, raw_edges, out);
                        if let Some(eb) = else_body {
                            scan_body(eb, enums, user_fns, raw_edges, out);
                        }
                    }
                    V2Stmt::LetSome { else_body, .. } => {
                        scan_body(else_body, enums, user_fns, raw_edges, out);
                    }
                    _ => {}
                }
            }
        }
        for item in &ast.items {
            if let V2Item::Object(o) = item {
                for m in &o.members {
                    match m {
                        ObjectMember::Tree(t) => {
                            let re = body_has_raw_edges(&t.body);
                            scan_body(&t.body, &enums, &user_fns, re, &mut needs_zero_init);
                        }
                        ObjectMember::ImplObject(imp) => {
                            for h in &imp.hooks {
                                let re = body_has_raw_edges(&h.body);
                                scan_body(&h.body, &enums, &user_fns, re, &mut needs_zero_init);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(s)) if s == w);
    let mut open = Vec::new();
    let mut groups: BTreeMap<usize, Vec<Rewrite>> = BTreeMap::new();
    for i in 0..tokens.len() {
        match tokens[i].kind {
            K::LBrace => open.push(i),
            K::RBrace => {
                open.pop();
            }
            K::HashBracket
                if ident(i + 1, "slot")
                    && kind(i + 2) == Some(&K::LParen)
                    && matches!(kind(i + 3), Some(K::Int(_)))
                    && kind(i + 4) == Some(&K::RParen)
                    && kind(i + 5) == Some(&K::RBracket)
                    && ident(i + 6, "let") =>
            {
                if let Some(&block) = open.last()
                    && let (Some(start), Some(end)) =
                        (offsets.of(&tokens[i]), offsets.of(&tokens[i + 6]))
                {
                    let let_tok = &tokens[i + 6];
                    if needs_zero_init.contains(&(let_tok.span.line, let_tok.span.column))
                        || needs_zero_init.contains(&(tokens[i].span.line, tokens[i].span.column))
                    {
                        // This pinned slot is read before definite assignment in the original
                        // BHAV (reading prior `frame_storage` or `Create Object` word 0): keep
                        // `#[slot(N)]` so definite-init allows the raw frame-slot read.
                        continue;
                    }
                    let list = groups.entry(block).or_default();
                    list.push(Rewrite {
                        range: start..end,
                        text: String::new(),
                    });
                }
            }
            _ => {}
        }
    }
    let trees = token_trees(&tokens);
    groups
        .into_iter()
        .filter_map(|(block, rewrites)| {
            let end = close[&block];
            let raw_reads = tokens[block..end]
                .iter()
                .any(|t| matches!(&t.kind, K::RawBlock(b) if b.contains("local[")));
            (!raw_reads).then_some(FrameGroup {
                tree: trees[block]?,
                lines: tokens[block].span.line..=tokens[end].span.line,
                rewrites,
            })
        })
        .collect()
}

/// Each tree function (`#[bhav(.., args = N, ..)] fn f()` or `fn f(sim: Sim)`) whose body
/// only reads its arguments by number (`param[k]`), with them named in its signature: `fn
/// f(sim: Sim, p0: i16, _p1: i16, p2: i16)`, each read written `pK`, one group per
/// function. These keep the numbers:
/// - a function that writes an argument (`param[k] = ..`, `&mut param[k]`) or animates
///   (the events may land in argument 0);
/// - one that names an argument other than as `param[k]` (a `param:` operand) or indexes
///   one by a value;
/// - one whose `raw { }` code names an argument in any form, animates, or runs a primitive
///   by its bytes;
/// - one the file calls (each caller would have to pass the arguments);
/// - one where a name is taken.
///
/// `sleep`/`idle` (and the `std::motives` loops, inlined, that sleep) count down in argument
/// 0 too; the build saves and restores it around them only when the tree reads it, so a
/// sleeping tree that does not read argument 0 keeps the numbers.
/// The calls that sleep in the caller's tree: the builtins, and the `std::motives` loops
/// (inlined at the call site).
pub(super) const SLEEPING_CALLS: [&str; 5] = [
    "sleep",
    "idle",
    "restore_motive_tracked",
    "restore_two_motives_tracked",
    "repair_by_progress",
];

pub(super) fn named_params(text: &str) -> Vec<FrameGroup> {
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let Some(close) = matching_braces(&tokens) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(s)) if s == w);
    // Every word of the file's code, `raw { }` bodies included (they may name a binding).
    let mut words: BTreeSet<&str> = BTreeSet::new();
    for t in &tokens {
        match &t.kind {
            K::Ident(w) => {
                words.insert(w);
            }
            K::RawBlock(b) => {
                words.extend(b.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')));
            }
            _ => {}
        }
    }
    // The functions the file calls: each caller would have to pass the new arguments.
    let called: BTreeSet<&str> = (1..tokens.len())
        .filter_map(|k| match (&tokens[k - 1].kind, &tokens[k].kind, kind(k + 1)) {
            (prev, K::Ident(w), Some(K::LParen)) if !matches!(prev, K::Ident(f) if f == "fn") => {
                Some(w.as_str())
            }
            _ => None,
        })
        .collect();
    let trees = token_trees(&tokens);
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        if !(ident(i, "fn")
            && matches!(kind(i + 1), Some(K::Ident(f)) if !called.contains(f.as_str())))
            || kind(i + 2) != Some(&K::LParen)
        {
            continue;
        }
        // The signature: optional `&self` / `&mut self`, then optional `me: Object` and/or
        // `sim: Sim` (with no positional `i16` parameters yet).
        let mut p = i + 3;
        let mut has_prior = false;
        if kind(p) == Some(&K::Amp) && ident(p + 1, "self") {
            p += 2;
            has_prior = true;
            if kind(p) == Some(&K::Comma) {
                p += 1;
            }
        } else if kind(p) == Some(&K::Amp) && ident(p + 1, "mut") && ident(p + 2, "self") {
            p += 3;
            has_prior = true;
            if kind(p) == Some(&K::Comma) {
                p += 1;
            }
        }
        for _ in 0..2 {
            if matches!(kind(p), Some(K::Ident(_)))
                && kind(p + 1) == Some(&K::Colon)
                && (ident(p + 2, "Sim") || ident(p + 2, "Object"))
            {
                p += 3;
                has_prior = true;
                if kind(p) == Some(&K::Comma) {
                    p += 1;
                }
            } else {
                break;
            }
        }
        if kind(p) != Some(&K::RParen) {
            continue;
        }
        let rparen = p;
        // Right after its `#[bhav(..)]` attribute, which gives the argument count.
        if i == 0 || tokens[i - 1].kind != K::RBracket {
            continue;
        }
        let Some(attr) = (0..i).rev().find(|&j| tokens[j].kind == K::HashBracket) else {
            continue;
        };
        if !ident(attr + 1, "bhav") {
            continue;
        }
        let Some(args) = (attr..i).find_map(|j| match (kind(j), kind(j + 1), kind(j + 2)) {
            (Some(K::Ident(w)), Some(K::Assign), Some(K::Int(n))) if w == "args" => Some(*n),
            _ => None,
        }) else {
            continue;
        };
        // The body, after any `-> T`.
        let Some(body) = (rparen + 1..tokens.len())
            .find(|&k| matches!(tokens[k].kind, K::LBrace | K::Semicolon | K::Eof))
            .filter(|&k| tokens[k].kind == K::LBrace)
        else {
            continue;
        };
        let end = close[&body];
        let mut reads: BTreeMap<i64, Vec<std::ops::Range<usize>>> = BTreeMap::new();
        let mut ok = true;
        let mut sleeps = false;
        for j in body..end {
            match &tokens[j].kind {
                // Sleep counts down in argument 0 (`.air`'s `idle`); the build restores it
                // only for a tree that reads it.
                K::RawBlock(b) if b.contains("idle(") => sleeps = true,
                K::Ident(w) if SLEEPING_CALLS.contains(&w.as_str()) => sleeps = true,
                // Raw code that names an argument in any form (`param[k]`, a `param:`
                // operand such as Old Relationship's destination, the `scope(9, k)` cell),
                // animates, or runs a primitive by its bytes may write one.
                K::RawBlock(b)
                    if ["param", "animate", "scope(9,", "op 0x"]
                        .iter()
                        .any(|w| b.contains(w)) =>
                {
                    ok = false
                }
                // Animation events land in argument 0 unless a local is named for them.
                K::Ident(w) if w == "animate" || w == "Anim" => ok = false,
                K::Ident(w) if w == "param" && tokens[j - 1].kind != K::Dot => {
                    let written = matches!(
                        kind(j + 4),
                        Some(
                            K::Assign
                                | K::PlusEq
                                | K::MinusEq
                                | K::StarEq
                                | K::SlashEq
                                | K::PercentEq
                                | K::AmpEq
                                | K::PipeEq
                                | K::CaretEq
                        )
                    ) || matches!(&tokens[j - 1].kind, K::Amp)
                        || matches!(&tokens[j - 1].kind, K::Ident(m) if m == "mut");
                    match (kind(j + 1), kind(j + 2), kind(j + 3)) {
                        (Some(K::LBracket), Some(K::Int(n)), Some(K::RBracket))
                            if !written && (0..args).contains(n) =>
                        {
                            match (offsets.of(&tokens[j]), token_end(&offsets, &tokens[j + 3])) {
                                (Some(a), Some(b)) => reads.entry(*n).or_default().push(a..b),
                                _ => ok = false,
                            }
                        }
                        _ => ok = false,
                    }
                }
                _ => {}
            }
        }
        let Some(&last) = reads.keys().next_back() else {
            continue;
        };
        if !ok || (sleeps && !reads.contains_key(&0)) {
            continue;
        }
        let names: Vec<String> = (0..=last)
            .map(|n| {
                if reads.contains_key(&n) {
                    format!("p{n}")
                } else {
                    format!("_p{n}")
                }
            })
            .collect();
        if (0..=last).any(|n| {
            words.contains(format!("p{n}").as_str()) || words.contains(format!("_p{n}").as_str())
        }) {
            continue;
        }
        let Some(at) = offsets.of(&tokens[rparen]) else {
            continue;
        };
        let list = names
            .iter()
            .map(|n| format!("{n}: i16"))
            .collect::<Vec<_>>()
            .join(", ");
        let Some(tree) = trees[body] else {
            continue;
        };
        let mut group = vec![Rewrite {
            range: at..at,
            text: if !has_prior {
                list
            } else {
                format!(", {list}")
            },
        }];
        for (n, ranges) in reads {
            group.extend(ranges.into_iter().map(|range| Rewrite {
                range,
                text: format!("p{n}"),
            }));
        }
        out.push(FrameGroup {
            tree,
            lines: tokens[i].span.line..=tokens[end].span.line,
            rewrites: group,
        });
    }
    out
}

/// One `if !(a op b) {` / `while !(a op b) {` test written `a flipped b`: the byte range
/// from `!` through `)`, its replacement, and the tree it is in.
#[derive(Clone)]
pub(super) struct Flip {
    pub(super) range: std::ops::Range<usize>,
    pub(super) text: String,
    pub(super) tree: u16,
}

/// The tree each token is in, read from tokens (a quoted label never counts). A tree is
/// the `fn`, `init`, `main`, `load`, `reset` or `cleanup` member right after a
/// `#[bhav(.., id = N, ..)]` or `#[id(N)]` attribute; any other member (an unpinned `fn`,
/// an interaction with its guard, a declaration) is in no tree. Members are an object's:
/// they sit one brace deep.
pub(super) fn token_trees(tokens: &[sims_antics::v2::lexer::Token]) -> Vec<Option<u16>> {
    use sims_antics::v2::lexer::TokenKind as K;
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    // Braces and parentheses deep: object members sit at depth 1, and `impl Object { fn ... }`
    // lifecycle hooks sit at depth 2 inside `in_impl_object`.
    let (mut depth, mut parens) = (0usize, 0usize);
    let (mut entering_impl_object, mut in_impl_object) = (false, false);
    let (mut pending, mut tree) = (None, None);
    let mut trees = Vec::with_capacity(tokens.len());
    let mut k = 0;
    while k < tokens.len() {
        let member_level = parens == 0 && (depth == 1 || (depth == 2 && in_impl_object));
        match &tokens[k].kind {
            K::HashBracket => {
                // The attribute runs to its matching `]`.
                let mut end = k + 1;
                let mut nest = 0usize;
                while let Some(t) = kind(end) {
                    match t {
                        K::LBracket | K::HashBracket => nest += 1,
                        K::RBracket if nest == 0 => break,
                        K::RBracket => nest -= 1,
                        _ => {}
                    }
                    end += 1;
                }
                let attr = &tokens[k + 1..end.min(tokens.len())];
                let word = |j: usize, w: &str| matches!(attr.get(j).map(|t| &t.kind), Some(K::Ident(x)) if x == w);
                let int = |j: usize| match attr.get(j).map(|t| &t.kind) {
                    Some(K::Int(n)) => u16::try_from(*n).ok(),
                    _ => None,
                };
                // Only a member's own attribute counts (not a parameter's, nor one inside
                // an `extern mod`); one without an ID (`#[bhav]`) keeps the pending one.
                let id = if word(0, "bhav") {
                    (1..attr.len()).find_map(|j| {
                        (word(j, "id") && attr.get(j + 1).map(|t| &t.kind) == Some(&K::Assign))
                            .then(|| int(j + 2))
                            .flatten()
                    })
                } else if word(0, "id") {
                    int(2)
                } else {
                    None
                };
                if member_level && id.is_some() {
                    pending = id;
                }
                for _ in k..=end.min(tokens.len() - 1) {
                    trees.push(tree);
                }
                k = end + 1;
                continue;
            }
            K::LBrace => {
                depth += 1;
                if depth == 2 && entering_impl_object {
                    in_impl_object = true;
                    entering_impl_object = false;
                }
            }
            K::RBrace => {
                if depth == 2 && in_impl_object {
                    in_impl_object = false;
                    tree = None;
                    pending = None;
                }
                depth = depth.saturating_sub(1);
            }
            K::LParen => parens += 1,
            K::RParen => parens = parens.saturating_sub(1),
            K::Ident(w) if member_level => {
                // A member starts after `{`, `}`, `;`, an attribute's `]` or `pub`.
                let starts = k == 0
                    || matches!(
                        &tokens[k - 1].kind,
                        K::LBrace | K::RBrace | K::Semicolon | K::RBracket
                    )
                    || matches!(&tokens[k - 1].kind, K::Ident(p) if p == "pub");
                if starts {
                    if depth == 1 && w == "impl" {
                        entering_impl_object = true;
                        pending = None;
                        tree = None;
                    } else if w == "fn" {
                        tree = pending.take();
                    } else {
                        if w != "pub" {
                            pending = None;
                        }
                        tree = None;
                    }
                }
            }
            _ => {}
        }
        trees.push(tree);
        k += 1;
    }
    trees
}

/// Every test `!(a op b)` inside an `if` or `while` condition header (either the whole test
/// `if !(a op b) {` or a boolean operand of a compound `&&` / `||` header such as
/// `if !(a op b) && c {`), with one comparison inside the parentheses and nothing else at their
/// top level, as the flipped comparison. `raw { }` bodies are one token, so `.air` is never
/// touched.
/// The edit dropping the `locals = N` pin from tree `tree`'s attributes (its
/// `#[bhav(.., id = N, ..)]` or `#[id(N)]` run, a lone `#[frame(locals = N)]` whole), so a
/// rewrite that inlines a helper with a local of its own can take one more local slot.
/// `None` when the tree pins no count or its attributes are not found.
pub(super) fn unpin_tree_locals(
    text: &str,
    tokens: &[sims_antics::v2::lexer::Token],
    offsets: &TokenOffsets,
    tree: u16,
) -> Option<sims_antics_lint::TextEdit> {
    use sims_antics::v2::lexer::TokenKind as K;
    let close_of = |open: usize| -> Option<usize> {
        let mut nest = 0usize;
        for (k, t) in tokens.iter().enumerate().skip(open + 1) {
            match t.kind {
                K::LBracket | K::HashBracket => nest += 1,
                K::RBracket if nest == 0 => return Some(k),
                K::RBracket => nest -= 1,
                _ => {}
            }
        }
        None
    };
    let word =
        |k: usize, w: &str| matches!(tokens.get(k).map(|t| &t.kind), Some(K::Ident(x)) if x == w);
    let int = |k: usize| match tokens.get(k).map(|t| &t.kind) {
        Some(K::Int(n)) => Some(*n),
        _ => None,
    };
    let mut k = 0;
    while k < tokens.len() {
        if !matches!(tokens[k].kind, K::HashBracket) {
            k += 1;
            continue;
        }
        // A run of attributes, one after another.
        let mut run: Vec<(usize, usize)> = Vec::new();
        let mut at = k;
        while matches!(tokens.get(at).map(|t| &t.kind), Some(K::HashBracket)) {
            let close = close_of(at)?;
            run.push((at, close));
            at = close + 1;
        }
        k = at;
        let names_tree = run.iter().any(|&(open, close)| {
            (word(open + 1, "bhav")
                && (open + 2..close).any(|j| {
                    word(j, "id")
                        && matches!(tokens[j + 1].kind, K::Assign)
                        && int(j + 2) == Some(i64::from(tree))
                }))
                || (word(open + 1, "id") && int(open + 3) == Some(i64::from(tree)))
        });
        if !names_tree {
            continue;
        }
        for &(open, close) in &run {
            for j in open + 1..close.saturating_sub(2) {
                if !(word(j, "locals")
                    && matches!(tokens[j + 1].kind, K::Assign)
                    && int(j + 2).is_some())
                {
                    continue;
                }
                let prev_comma = matches!(tokens[j - 1].kind, K::Comma);
                let next_comma = j + 3 < close && matches!(tokens[j + 3].kind, K::Comma);
                let (from, to) = if !prev_comma && !next_comma && word(open + 1, "frame") {
                    (open, close)
                } else if prev_comma {
                    (j - 1, j + 2)
                } else if next_comma {
                    (j, j + 3)
                } else {
                    (j, j + 2)
                };
                let start = offsets.of(&tokens[from])?;
                // The last token's end: one character for `]` and `,`, the literal for the int.
                let last = offsets.of(&tokens[to])?;
                let end = match tokens[to].kind {
                    K::Int(_) => {
                        last + text[last..]
                            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                            .unwrap_or(text.len() - last)
                    }
                    _ => last + 1,
                };
                // A `, ` after a dropped `locals = N,` goes too.
                let end = if matches!(tokens[to].kind, K::Comma) && text[end..].starts_with(' ') {
                    end + 1
                } else {
                    end
                };
                return Some(sims_antics_lint::TextEdit {
                    start,
                    end,
                    replacement: String::new(),
                });
            }
        }
        return None;
    }
    None
}

/// The whole test of the `if` / `while` at token `kw`, `!(a || b ..)` / `!(a && b ..)` (its
/// `{` at `open`), written by De Morgan where that spells fewer `!`: `!(!a || !(b == c))` is
/// `a && b == c` (v3.3 Wave 7H-3). Like a flipped comparison, it tests the same operands in
/// the same order and takes the same branches; only the last branch result may differ.
fn negated_chain(
    text: &str,
    tokens: &[sims_antics::v2::lexer::Token],
    offsets: &TokenOffsets,
    kw: usize,
    open: usize,
    tree: u16,
) -> Option<Flip> {
    use sims_antics::v2::lexer::TokenKind as K;
    if !matches!(tokens.get(kw + 1)?.kind, K::Bang)
        || !matches!(tokens.get(kw + 2)?.kind, K::LParen)
        || !matches!(tokens.get(open - 1)?.kind, K::RParen)
    {
        return None;
    }
    // The `(` after the `!` closes right before the `{`.
    let mut depth = 0i32;
    for (k, t) in tokens.iter().enumerate().take(open).skip(kw + 2) {
        match t.kind {
            K::LParen | K::LBracket => depth += 1,
            K::RParen | K::RBracket => {
                depth -= 1;
                if depth == 0 && k != open - 1 {
                    return None;
                }
            }
            _ => {}
        }
    }
    let start = offsets.of_span(tokens[kw + 1].span)?;
    let end = offsets.of_span(tokens[open - 1].span)? + 1;
    let whole = text.get(start..end)?;
    let inner = whole.get(2..whole.len() - 1)?;
    // ASCII only (the splitter walks bytes) and no comment.
    if inner.contains('\n')
        || !inner.is_ascii()
        || inner.contains("//")
        || inner.contains("/*")
        || !(branch_polish::split_top(inner, "||")?.len() > 1
            || branch_polish::split_top(inner, "&&")?.len() > 1)
    {
        return None;
    }
    let neg = branch_polish::negated(inner)?;
    (branch_polish::bang_count(&neg)? < branch_polish::bang_count(whole)?).then_some(Flip {
        range: start..end,
        text: neg,
        tree,
    })
}

pub(super) fn negated_comparisons(text: &str) -> Vec<Flip> {
    use sims_antics::v2::lexer::{TokenKind as K, tokenize};
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let trees = token_trees(&tokens);
    let mut out = Vec::new();
    for i in 0..tokens.len().saturating_sub(3) {
        let K::Ident(w) = &tokens[i].kind else {
            continue;
        };
        if !(w == "if" || w == "while") {
            continue;
        }
        let Some(tree) = trees[i] else {
            continue;
        };
        if matches!(tokens.get(i + 1).map(|t| &t.kind), Some(K::Ident(l)) if l == "let") {
            continue;
        }
        // Find the `{` opening the body at paren/bracket depth 0.
        let mut hdepth = 0i32;
        let mut header_end = None;
        for (k, t) in tokens.iter().enumerate().skip(i + 1) {
            match t.kind {
                K::LParen | K::LBracket => hdepth += 1,
                K::RParen | K::RBracket => {
                    hdepth -= 1;
                    if hdepth < 0 {
                        break;
                    }
                }
                K::LBrace if hdepth == 0 => {
                    header_end = Some(k);
                    break;
                }
                K::RBrace | K::Semicolon | K::Eof => break,
                _ => {}
            }
        }
        let Some(header_end) = header_end else {
            continue;
        };
        if let Some(flip) = negated_chain(text, &tokens, &offsets, i, header_end, tree) {
            out.push(flip);
            continue;
        }
        let mut j = i + 1;
        while j + 2 < header_end {
            let prev_ok =
                j == i + 1 || matches!(tokens[j - 1].kind, K::AndAnd | K::OrOr | K::LParen);
            if !prev_ok {
                j += 1;
                continue;
            }
            let Some((edit, close)) = sims_antics_lint::find_negated_comparison_edit(
                text,
                &tokens,
                &|span| offsets.of_span(span),
                j,
                header_end,
            ) else {
                j += 1;
                continue;
            };
            let next_ok = matches!(
                tokens.get(close + 1).map(|t| &t.kind),
                Some(K::LBrace | K::AndAnd | K::OrOr | K::RParen)
            );
            if !next_ok {
                j += 1;
                continue;
            }
            out.push(Flip {
                range: edit.start..edit.end,
                text: edit.replacement,
                tree,
            });
            j = close + 1;
        }
    }
    out
}
