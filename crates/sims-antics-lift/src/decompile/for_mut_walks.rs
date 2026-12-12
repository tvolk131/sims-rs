//! v3.3 Wave 8C-2: a `SetToNext` step loop the lift still writes by hand, after a reset of
//! its handle, written as the resuming walk `for mut o in SetToNext::X(..)` (Wave 8C-1).
//!
//! | Before | After |
//! | --- | --- |
//! | `x = 0; ['l: ]while S.step(&mut x) { .. }` | `#[stack_obj] ['l: ]for mut x in S { .. }` |
//! | `x = 0; ['l: ]while S.step() { .. }` | `['l: ]for mut x in S { .. }` |
//! | `unsafe { stack_obj = 0; ['l: ]while S.step(&mut stack_obj) { .. } }` | `#[stack_obj] ['l: ]for mut o in S { .. }` |
//! | `unsafe { stack_obj = 0; } ['l: ]while S.step() { let o: Object = unsafe { stack_obj }; .. }` | `['l: ]for [mut ]o in S { .. }` |
//! | `let mut x[: Object] = 0; ['l: ]while S.step(&mut x) { .. }` | `#[stack_obj] ['l: ]for mut x in S { .. }` |
//!
//! `S` is a `SetToNext::X(..)` chain. A body that never writes `x` is tried as `for x in` first.
//! A declared handle (v3.4 Wave 10B-1) is the walk's own only where nothing past the loop in
//! its block names it. In behavioral mode, a reset one statement that cannot fail parts from
//! its loop is moved past it ([`commuted_walk_fixes`], kept where the tree's proof holds).
//! In the `unsafe` form, the body's `stack_obj` words name the walk's handle `o` (`obj`, or the
//! first `obj_N` its function does not spell). Where that body still needs `unsafe` (a register
//! read by number), it is tried again inside an `unsafe { }` block of its own. A reset that
//! shares its `unsafe` block with other statements is split off from the block's start or
//! end only (the block stays one).
//!
//! The compiler takes a `for mut` walk only where every path that goes round leaves the walk's
//! object in the cursor (Wave 8C-1's back-edge rule), and lowers it to the loop it replaces.
//! Each site is still kept only where the object builds the same bytes (both modes): a walk's
//! scoping may build other bytes (a cursor save the loop never had), and a read of the outer
//! handle after the loop now reads what it held before the reset. It must also leave no
//! register the `unsafe` form's block named outside `unsafe` (the lint's purity rules).

use super::let_branch_init::Source;
use super::*;
use sims_antics::v2::lexer::TokenKind as K;

/// The most builds [`Model::for_mut_walks`] spends on each try of each round.
const FOR_MUT_BUILDS: usize = 16;

/// The most rounds [`Model::for_mut_walks`] runs: a round tries the innermost walks left, so
/// one holding a walk kept (or refused) the round before is tried the next.
const FOR_MUT_ROUNDS: usize = 3;

/// The cursor's register.
const CURSOR: &str = "stack_obj";

/// One walk to write: the rewrites of its first try, and of its second where it has one.
#[derive(Clone)]
pub(super) struct Site {
    pub(super) first: Vec<Rewrite>,
    pub(super) second: Option<Vec<Rewrite>>,
    /// The site's text from its reset to its loop's `}`, whitespace left out: what names it
    /// across rounds ([`sites_except`]).
    pub(super) key: String,
}

/// The `{` .. `}` token ranges of each `fn` body of `src`.
fn fn_bodies(src: &Source) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for k in 0..src.tokens.len() {
        if !src.is_ident(k, "fn") {
            continue;
        }
        let mut depth = 0i32;
        let mut q = k + 1;
        while let Some(kind) = src.kind(q) {
            match kind {
                K::LParen | K::LBracket | K::HashBracket => depth += 1,
                K::RParen | K::RBracket => depth -= 1,
                K::LBrace if depth == 0 => {
                    if let Some(&close) = src.pairs.get(&q) {
                        out.push((q, close));
                    }
                    break;
                }
                K::Semicolon if depth == 0 => break,
                K::Eof => break,
                _ => {}
            }
            q += 1;
        }
    }
    out
}

/// The innermost `fn` body holding token `k`.
fn enclosing(bodies: &[(usize, usize)], k: usize) -> Option<(usize, usize)> {
    bodies
        .iter()
        .filter(|(o, c)| *o < k && k < *c)
        .min_by_key(|(o, c)| c - o)
        .copied()
}

/// The `}` of the innermost `{ }` block holding token `k`: a `let`'s scope.
fn block_close(src: &Source, k: usize) -> Option<usize> {
    src.pairs
        .iter()
        .filter(|&(&o, &c)| o < k && k < c && src.kind(o) == Some(&K::LBrace))
        .min_by_key(|&(&o, &c)| c - o)
        .map(|(_, &c)| c)
}

/// Whether the `let` handle `x` declared at token `k` is unnamed past its loop's `}` `close`
/// in the declaration's block (the walk's binding ends with the loop). A later `let x` there
/// counts as a name too.
fn unnamed_after(src: &Source, k: usize, close: usize, x: &str) -> bool {
    block_close(src, k).is_some_and(|bc| !(close + 1..bc).any(|q| src.is_ident(q, x)))
}

/// The `fn` keyword of the `fn` whose body opens at token `open`.
fn fn_start(src: &Source, open: usize) -> Option<usize> {
    (0..open).rev().find(|&q| src.is_ident(q, "fn"))
}

/// Whether the last declaration of `x` in tokens `from..k` (a parameter or a `let`) gives it
/// a type other than `Object`, or a `random(..)` value: a store to it moves no object (an
/// `Object` binding may be the cursor itself).
fn scalar_decl(src: &Source, from: usize, k: usize, x: &str) -> bool {
    let mut scalar = false;
    for q in from.max(1)..k {
        if !src.is_ident(q, x) {
            continue;
        }
        let after_let = src.is_ident(q - 1, "let")
            || (src.is_ident(q - 1, "mut") && q >= 2 && src.is_ident(q - 2, "let"));
        let declares = after_let
            || matches!(src.kind(q - 1), Some(K::LParen | K::Comma))
            || src.is_ident(q - 1, "mut");
        if !declares {
            continue;
        }
        scalar = match (src.kind(q + 1), src.kind(q + 2)) {
            (Some(K::Colon), Some(K::Ident(t))) => t != "Object",
            (Some(K::Assign), _) if after_let => {
                src.is_ident(q + 2, "random") && src.kind(q + 3) == Some(&K::LParen)
            }
            _ => false,
        };
    }
    scalar
}

/// A walk's head ([`walk_head`]).
struct Head {
    /// The label's token, if the loop has one.
    label: Option<usize>,
    /// The test's `SetToNext::X(..)..` chain, as tokens `cs .. ce` (up to its last `.step`).
    cs: usize,
    ce: usize,
    /// The handle the step writes (`.step(&mut dest)`), or `None` for `.step()`.
    dest: Option<String>,
    /// The body's `{`.
    open: usize,
}

/// The walk's head from token `w` (a `while` or its label), whose test is
/// `SetToNext::X(..)..` stepped by a last `.step()` / `.step(&mut dest)`.
fn walk_head(src: &Source, w: usize) -> Option<Head> {
    let (label, wh) = match src.kind(w)? {
        K::Label(_) if src.kind(w + 1) == Some(&K::Colon) => (Some(w), w + 2),
        _ => (None, w),
    };
    if !src.is_ident(wh, "while") || !src.is_ident(wh + 1, "SetToNext") {
        return None;
    }
    if src.kind(wh + 2) != Some(&K::ColonColon) {
        return None;
    }
    // The body's `{`: the first at bracket depth 0; the test holds no `&&`, `||` or `!` at
    // that depth, and steps once.
    let mut depth = 0i32;
    let mut q = wh + 1;
    let mut steps = 0;
    let open = loop {
        match src.kind(q)? {
            K::LParen | K::LBracket | K::HashBracket => depth += 1,
            K::RParen | K::RBracket => depth -= 1,
            K::LBrace if depth == 0 => break q,
            K::AndAnd | K::OrOr | K::Bang | K::Semicolon | K::Eof if depth == 0 => return None,
            K::Ident(n) if depth == 0 && (n == "step" || n == "take") => steps += 1,
            _ => {}
        }
        q += 1;
    };
    if steps != 1 || src.kind(open - 1) != Some(&K::RParen) {
        return None;
    }
    let (dot, dest) = if src.kind(open - 2) == Some(&K::LParen) {
        (open - 4, None)
    } else if src.kind(open - 5) == Some(&K::LParen)
        && src.kind(open - 4) == Some(&K::Amp)
        && src.is_ident(open - 3, "mut")
    {
        let Some(K::Ident(d)) = src.kind(open - 2) else {
            return None;
        };
        (open - 7, Some(d.clone()))
    } else {
        return None;
    };
    if src.kind(dot) != Some(&K::Dot) || !src.is_ident(dot + 1, "step") {
        return None;
    }
    Some(Head {
        label,
        cs: wh + 1,
        ce: dot,
        dest,
        open,
    })
}

/// Whether the statement of tokens `x = 0 ;` starts at token `k` (a plain `=`, after a
/// statement's end or a block's start).
fn is_reset(src: &Source, k: usize, x: &str) -> bool {
    src.is_ident(k, x)
        && k > 0
        && matches!(src.kind(k - 1), Some(K::LBrace | K::RBrace | K::Semicolon))
        && src.kind(k + 1) == Some(&K::Assign)
        && src.text.get(src.tokens[k + 1].1.clone()) == Some("=")
        && src.kind(k + 2) == Some(&K::Int(0))
        && src.kind(k + 3) == Some(&K::Semicolon)
}

/// The handle and token count of the statement `let mut x = 0;` (or `let mut x: Object =
/// 0;`) starting at token `k`, after a statement's end or a block's start.
fn let_reset<'s>(src: &'s Source, k: usize) -> Option<(&'s str, usize)> {
    if !src.is_ident(k, "let")
        || k == 0
        || !matches!(src.kind(k - 1), Some(K::LBrace | K::RBrace | K::Semicolon))
        || !src.is_ident(k + 1, "mut")
    {
        return None;
    }
    let Some(K::Ident(x)) = src.kind(k + 2) else {
        return None;
    };
    let at = if src.kind(k + 3) == Some(&K::Colon) && src.is_ident(k + 4, "Object") {
        k + 5
    } else {
        k + 3
    };
    (x != CURSOR
        && src.kind(at) == Some(&K::Assign)
        && src.kind(at + 1) == Some(&K::Int(0))
        && src.kind(at + 2) == Some(&K::Semicolon))
    .then_some((x.as_str(), at + 3 - k))
}

/// Whether tokens `from..to` write `x` (`x = ..`, `x += ..`, `&mut x`).
fn writes(src: &Source, from: usize, to: usize, x: &str) -> bool {
    (from..to).any(|k| {
        src.is_ident(k, x)
            && src.kind(k.wrapping_sub(1)) != Some(&K::Dot)
            && (matches!(
                src.kind(k + 1),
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
            ) || (k >= 2 && src.is_ident(k - 1, "mut") && src.kind(k - 2) == Some(&K::Amp)))
    })
}

/// Each walk of `text` to try as `for mut`, with no site refused.
#[cfg(test)]
pub(super) fn sites(text: &str) -> Vec<Site> {
    sites_except(text, &BTreeSet::new())
}

/// Each walk of `text` to try as `for mut` ([`for_mut_walks`](self)), but for the sites whose
/// [`Site::key`] is in `refused` (tried, and kept in no form). A walk whose body holds another one found here is left for a later round (their
/// rewrites would overlap); a refused walk holds back no walk around it.
pub(super) fn sites_except(text: &str, refused: &BTreeSet<String>) -> Vec<Site> {
    if !text.contains("SetToNext::") {
        return Vec::new();
    }
    let Some(src) = Source::new(text) else {
        return Vec::new();
    };
    let start = |k: usize| src.tokens[k].1.start;
    let end = |k: usize| src.tokens[k].1.end;
    let bodies = fn_bodies(&src);
    // (head token, body `{`, body `}`, site)
    let mut found: Vec<(usize, usize, usize, Site)> = Vec::new();
    for k in 0..src.tokens.len() {
        // `unsafe { stack_obj = 0; } ['l: ]while S.step() { let o: Object = unsafe { stack_obj };
        // .. }`: the walk an unflagged step loop is, bound to `o` as its body's first
        // statement does.
        if src.is_ident(k, "unsafe")
            && k > 0
            && matches!(src.kind(k - 1), Some(K::LBrace | K::RBrace | K::Semicolon))
            && src.kind(k + 1) == Some(&K::LBrace)
            && is_reset(&src, k + 2, CURSOR)
            && src.kind(k + 6) == Some(&K::RBrace)
            && let Some(Head {
                label,
                cs,
                ce,
                dest: None,
                open,
            }) = walk_head(&src, k + 7)
            && let Some(&close) = src.pairs.get(&open)
            && src.is_ident(open + 1, "let")
            && let Some(K::Ident(o)) = src.kind(open + 2)
            && o != "mut"
            && src.kind(open + 3) == Some(&K::Colon)
            && src.is_ident(open + 4, "Object")
            && src.kind(open + 5) == Some(&K::Assign)
            && src.is_ident(open + 6, "unsafe")
            && src.kind(open + 7) == Some(&K::LBrace)
            && src.is_ident(open + 8, CURSOR)
            && src.kind(open + 9) == Some(&K::RBrace)
            && src.kind(open + 10) == Some(&K::Semicolon)
            && !slice_has_comment(&text[start(k)..end(open + 10)])
        {
            let lab = label
                .map(|l| format!("{} ", &text[start(l)..end(l + 1)]))
                .unwrap_or_default();
            let chain = &text[start(cs)..start(ce)];
            if chain.contains('\n') {
                continue;
            }
            let head = |m: &str| Rewrite {
                range: start(k)..end(open + 10),
                text: format!("{lab}for {m}{o} in {chain} {{"),
            };
            let site = if writes(&src, open + 11, close, o) {
                Site {
                    first: vec![head("mut ")],
                    second: None,
                    key: String::new(),
                }
            } else {
                Site {
                    first: vec![head("")],
                    second: Some(vec![head("mut ")]),
                    key: String::new(),
                }
            };
            found.push((k, open, close, site));
            continue;
        }
        // `x = 0;` (or `let mut x[: Object] = 0;`) and the step loop right after it.
        let (x, len, declared) = match src.kind(k) {
            Some(K::Ident(x)) if is_reset(&src, k, x) => (x.as_str(), 4, false),
            _ => match let_reset(&src, k) {
                Some((x, len)) => (x, len, true),
                None => continue,
            },
        };
        let Some(Head {
            label,
            cs,
            ce,
            dest,
            open,
        }) = walk_head(&src, k + len)
        else {
            continue;
        };
        let Some(&close) = src.pairs.get(&open) else {
            continue;
        };
        // A declared handle is the walk's own: the step writes it, and nothing past the loop
        // in its block names it (the walk's binding ends with the loop).
        if declared && (dest.as_deref() != Some(x) || !unnamed_after(&src, k, close, x)) {
            continue;
        }
        let lab = label
            .map(|l| format!("{} ", &text[start(l)..end(l + 1)]))
            .unwrap_or_default();
        let chain = &text[start(cs)..start(ce)];
        if slice_has_comment(&text[start(k)..end(open)]) || chain.contains('\n') {
            continue;
        }
        if x != CURSOR {
            let attr = match dest.as_deref() {
                Some(d) if d == x => "#[stack_obj] ",
                None => "",
                Some(_) => continue,
            };
            let head = |m: &str| Rewrite {
                range: start(k)..end(open),
                text: format!("{attr}{lab}for {m}{x} in {chain} {{"),
            };
            let site = if writes(&src, open + 1, close, x) {
                Site {
                    first: vec![head("mut ")],
                    second: None,
                    key: String::new(),
                }
            } else {
                Site {
                    first: vec![head("")],
                    second: Some(vec![head("mut ")]),
                    key: String::new(),
                }
            };
            found.push((k, open, close, site));
            continue;
        }
        // `unsafe { stack_obj = 0; while S.step(&mut stack_obj) { .. } }`, the loop at the
        // block's start or end.
        if dest.as_deref() != Some(CURSOR) {
            continue;
        }
        let Some(block_open) = (|| {
            let mut q = k - 1;
            // The `{` of the `unsafe` block the reset is in: the reset opens it, or the
            // loop ends it.
            if src.kind(q) == Some(&K::LBrace) && src.is_ident(q.checked_sub(1)?, "unsafe") {
                return Some(q);
            }
            // Scan back to the block's `{` at depth 0.
            let mut depth = 0i32;
            loop {
                match src.kind(q)? {
                    K::RBrace => depth += 1,
                    K::LBrace if depth == 0 => {
                        return (src.is_ident(q.checked_sub(1)?, "unsafe")
                            && src.pairs.get(&q) == Some(&(close + 1)))
                        .then_some(q);
                    }
                    K::LBrace => depth -= 1,
                    _ => {}
                }
                q = q.checked_sub(1)?;
            }
        })() else {
            continue;
        };
        let Some(&block_close) = src.pairs.get(&block_open) else {
            continue;
        };
        let at_start = block_open + 1 == k;
        let at_end = block_close == close + 1;
        if !at_start && !at_end {
            continue;
        }
        // An `unsafe { .. }` expression (`let a = unsafe { .. };`) is not a statement block.
        if block_open < 2
            || !matches!(
                src.kind(block_open - 2),
                Some(K::LBrace | K::RBrace | K::Semicolon)
            )
        {
            continue;
        }
        let Some((fo, fc)) = enclosing(&bodies, k) else {
            continue;
        };
        let spelled = |n: &str| (fo..fc).any(|q| src.is_ident(q, n));
        let handle = std::iter::once("obj".to_owned())
            .chain((1..).map(|i| format!("obj_{i}")))
            .find(|n| !spelled(n))
            .unwrap_or_default();
        if slice_has_comment(&text[start(block_open)..end(k)])
            || slice_has_comment(&text[end(close)..end(block_close)])
        {
            continue;
        }
        let renames: Vec<Rewrite> = (open + 1..close)
            .filter(|&q| src.is_ident(q, CURSOR))
            .map(|q| Rewrite {
                range: start(q)..end(q),
                text: handle.clone(),
            })
            .collect();
        // A body reading an argument word by number (`param[N]`) keeps its `unsafe`: the trial
        // builds accept the word bare (the lift names argument words only at its end), the
        // final build does not.
        let params = (open + 1..close)
            .any(|q| src.is_ident(q, "param") && src.kind(q + 1) == Some(&K::LBracket));
        if params && !(at_start && at_end) {
            continue;
        }
        let head = format!("#[stack_obj] {lab}for mut {handle} in {chain} {{");
        // The block's statements before the reset stay in it; the loop takes the block's
        // place, or follows it.
        let mut first = Vec::new();
        let mut second = None;
        if at_start && at_end {
            first.push(Rewrite {
                range: start(block_open - 1)..end(open),
                text: head.clone(),
            });
            first.push(Rewrite {
                range: end(close)..end(block_close),
                text: String::new(),
            });
            let mut wrapped = vec![
                Rewrite {
                    range: start(block_open - 1)..end(open),
                    text: format!("{head} unsafe {{"),
                },
                Rewrite {
                    range: start(close)..end(block_close),
                    text: "} }".to_owned(),
                },
            ];
            wrapped.extend(renames.iter().cloned());
            if params {
                found.push((
                    k,
                    open,
                    close,
                    Site {
                        first: wrapped,
                        second: None,
                        key: String::new(),
                    },
                ));
                continue;
            }
            second = Some(wrapped);
        } else if at_start {
            // `unsafe { <reset+loop> rest }` → `<walk> unsafe { rest }`.
            first.push(Rewrite {
                range: start(block_open - 1)..end(open),
                text: head.clone(),
            });
            first.push(Rewrite {
                range: end(close)..end(close),
                text: " unsafe {".to_owned(),
            });
        } else {
            // `unsafe { rest <reset+loop> }` → `unsafe { rest } <walk>`.
            first.push(Rewrite {
                range: start(k)..end(open),
                text: format!("}} {head}"),
            });
            first.push(Rewrite {
                range: end(close)..end(block_close),
                text: String::new(),
            });
        }
        first.extend(renames);
        found.push((
            k,
            open,
            close,
            Site {
                first,
                second,
                key: String::new(),
            },
        ));
    }
    for (h, _, c, site) in &mut found {
        site.key = text[start(*h)..end(*c)]
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .collect();
    }
    found.retain(|(.., site)| !refused.contains(&site.key));
    // Innermost first: a site holding another is left for the next round.
    let spans: Vec<(usize, usize)> = found.iter().map(|(h, _, c, _)| (*h, *c)).collect();
    found
        .into_iter()
        .filter(|(h, _, c, _)| {
            !spans
                .iter()
                .any(|&(h2, c2)| (h2, c2) != (*h, *c) && *h < h2 && c2 <= *c)
        })
        .map(|(.., s)| s)
        .collect()
}

/// The statement starting at token `k`, as tokens `k ..= end` (its `;`), where it cannot fail
/// and moves no object: a declaration typed other than `Object`
/// (`[#[temp(N)]] let [mut] x: T[ = v];`) or a store (`x = v;`, `x += v;`, `x -= v;`) to a
/// binding the fn's tokens `from..k` declare so ([`scalar_decl`]), `v` an integer literal. A
/// constant's read can fail (an `extern` one's), and an `Object` binding may be the cursor.
fn pure_stmt_end(src: &Source, k: usize, from: usize) -> Option<usize> {
    let mut q = k;
    if src.kind(q) == Some(&K::HashBracket) {
        if !src.is_ident(q + 1, "temp") || src.kind(q + 5) != Some(&K::RBracket) {
            return None;
        }
        q += 6;
    }
    let declared = src.is_ident(q, "let");
    if declared {
        q += 1;
        if src.is_ident(q, "mut") {
            q += 1;
        }
    }
    let Some(K::Ident(x)) = src.kind(q) else {
        return None;
    };
    if !declared && !scalar_decl(src, from, k, x) {
        return None;
    }
    q += 1;
    if declared {
        match (src.kind(q), src.kind(q + 1)) {
            (Some(K::Colon), Some(K::Ident(t))) if t != "Object" => q += 2,
            _ => return None,
        }
    }
    match src.kind(q)? {
        K::Semicolon if declared => return Some(q),
        K::Assign => {}
        K::PlusEq | K::MinusEq if !declared => {}
        _ => return None,
    }
    q += 1;
    if src.kind(q) == Some(&K::Minus) {
        q += 1;
    }
    if !matches!(src.kind(q), Some(K::Int(_))) {
        return None;
    }
    (src.kind(q + 1) == Some(&K::Semicolon)).then_some(q + 1)
}

/// Behavioral (v3.4 Wave 10B-1): each `x = 0; S; while W.step(&mut x) {` (or `let mut x = 0;`)
/// whose one statement `S` between the reset and the loop cannot fail ([`pure_stmt_end`]: a
/// statement that can leaves the handle reset on its failing path, which no proof can match)
/// and never names `x` or the cursor,
/// as `S; #[stack_obj] for mut x in W {` (`for x` where the body never writes `x`), and the
/// unflagged form `unsafe { stack_obj = 0; } S; while W.step() { let o: Object = unsafe {
/// stack_obj }; .. }` as `S; for [mut] o in W { .. }`. The
/// reset moves past `S`: it builds other bytes, so each is kept where its tree's proof holds.
/// `mutable`: only the walks whose body never writes the handle, as `for mut` (the compiler
/// refuses `for` where the body moves the cursor some other way: the retry).
pub(super) fn commuted_walk_fixes(text: &str, mutable: bool) -> Vec<sims_antics_lint::LintFix> {
    if !text.contains("SetToNext::") {
        return Vec::new();
    }
    let Some(src) = Source::new(text) else {
        return Vec::new();
    };
    let start = |k: usize| src.tokens[k].1.start;
    let end = |k: usize| src.tokens[k].1.end;
    let bodies = fn_bodies(&src);
    let fix = |range: std::ops::Range<usize>, replacement: String| sims_antics_lint::LintFix {
        edits: vec![sims_antics_lint::TextEdit {
            start: range.start,
            end: range.end,
            replacement,
        }],
        imports: Vec::new(),
        applicability: sims_antics_lint::Applicability::MachineApplicable,
    };
    let mut out = Vec::new();
    for k in 0..src.tokens.len() {
        let Some(from) = enclosing(&bodies, k).and_then(|(o, _)| fn_start(&src, o)) else {
            continue;
        };
        // `unsafe { stack_obj = 0; } S; ['l: ]while W.step() { let o: Object = unsafe {
        // stack_obj }; .. }`: the unflagged walk, as `S; ['l: ]for o in W { .. }`.
        if src.is_ident(k, "unsafe")
            && k > 0
            && matches!(src.kind(k - 1), Some(K::LBrace | K::RBrace | K::Semicolon))
            && src.kind(k + 1) == Some(&K::LBrace)
            && is_reset(&src, k + 2, CURSOR)
            && src.kind(k + 6) == Some(&K::RBrace)
            && let Some(se) = pure_stmt_end(&src, k + 7, from)
            && let Some(Head {
                label,
                cs,
                ce,
                dest: None,
                open,
            }) = walk_head(&src, se + 1)
            && let Some(&close) = src.pairs.get(&open)
            && src.is_ident(open + 1, "let")
            && let Some(K::Ident(o)) = src.kind(open + 2)
            && o != "mut"
            && src.kind(open + 3) == Some(&K::Colon)
            && src.is_ident(open + 4, "Object")
            && src.kind(open + 5) == Some(&K::Assign)
            && src.is_ident(open + 6, "unsafe")
            && src.kind(open + 7) == Some(&K::LBrace)
            && src.is_ident(open + 8, CURSOR)
            && src.kind(open + 9) == Some(&K::RBrace)
            && src.kind(open + 10) == Some(&K::Semicolon)
            && !(k + 7..=se).any(|q| src.is_ident(q, o) || src.is_ident(q, CURSOR))
            && !slice_has_comment(&text[start(k)..end(open + 10)])
        {
            let chain = &text[start(cs)..start(ce)];
            let indent = super::arith_lets::line_prefix(text, start(k));
            if chain.contains('\n') || !indent.chars().all(|c| c == ' ') {
                continue;
            }
            let lab = label
                .map(|l| format!("{} ", &text[start(l)..end(l + 1)]))
                .unwrap_or_default();
            let written = writes(&src, open + 11, close, o);
            if mutable && written {
                continue;
            }
            let m = if written || mutable { "mut " } else { "" };
            out.push(fix(
                start(k)..end(open + 10),
                format!(
                    "{}\n{indent}{lab}for {m}{o} in {chain} {{",
                    &text[start(k + 7)..end(se)]
                ),
            ));
            continue;
        }
        let (x, len, declared) = match src.kind(k) {
            Some(K::Ident(x)) if x != CURSOR && is_reset(&src, k, x) => (x.as_str(), 4, false),
            _ => match let_reset(&src, k) {
                Some((x, len)) => (x, len, true),
                None => continue,
            },
        };
        let s = k + len;
        let Some(se) = pure_stmt_end(&src, s, from) else {
            continue;
        };
        if (s..=se).any(|q| src.is_ident(q, x) || src.is_ident(q, CURSOR)) {
            continue;
        }
        let Some(Head {
            label,
            cs,
            ce,
            dest,
            open,
        }) = walk_head(&src, se + 1)
        else {
            continue;
        };
        let Some(&close) = src.pairs.get(&open) else {
            continue;
        };
        if dest.as_deref() != Some(x) {
            continue;
        }
        if declared && !unnamed_after(&src, k, close, x) {
            continue;
        }
        let chain = &text[start(cs)..start(ce)];
        if slice_has_comment(&text[start(k)..end(open)]) || chain.contains('\n') {
            continue;
        }
        let lab = label
            .map(|l| format!("{} ", &text[start(l)..end(l + 1)]))
            .unwrap_or_default();
        let indent = super::arith_lets::line_prefix(text, start(k));
        if !indent.chars().all(|c| c == ' ') {
            continue;
        }
        let written = writes(&src, open + 1, close, x);
        if mutable && written {
            continue;
        }
        let m = if written || mutable { "mut " } else { "" };
        out.push(fix(
            start(k)..end(open),
            format!(
                "{}\n{indent}#[stack_obj] {lab}for {m}{x} in {chain} {{",
                &text[start(s)..end(se)]
            ),
        ));
    }
    out
}

/// How many purity diagnostics (`direct_temp_access`, `raw_stack_obj`, `raw_register`: a
/// register named outside `unsafe`) the lint's AST walk reports in `text`; `usize::MAX` when
/// it does not lint.
fn purity_diagnostics(text: &str) -> usize {
    sims_antics_lint::lint_v2_ast_only(text, "decompiled.antics").map_or(usize::MAX, |d| {
        d.iter()
            .filter(|d| sims_antics_lint::is_purity_rule(d.rule))
            .count()
    })
}

/// The `unused_decl` findings of `text` (a local never read), by the body holding them
/// ([`mut_cursors::handle_findings`]).
pub(super) fn unread_locals(text: &str) -> Option<BTreeMap<String, mut_cursors::BodyFindings>> {
    let mut found = mut_cursors::handle_findings(text)?;
    for body in found.values_mut() {
        body.retain(|(rule, _), _| rule == sims_antics_lint::UNUSED_DECL);
    }
    Some(found)
}

impl Model {
    /// Behavioral: each walk [`commuted_walk_fixes`] finds, kept where its tree's proof holds.
    /// After [`Self::for_mut_walks`], which takes the walks the bytes keep.
    pub(super) fn commuted_walks(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral {
            return (text, recompiled, checks);
        }
        // Then, as `for mut`, the `for` walks the compiler refused.
        let (mut text, mut recompiled, mut checks) = (text, recompiled, checks);
        for mutable in [false, true] {
            let fixes = commuted_walk_fixes(&text, mutable);
            (text, recompiled, checks) =
                self.behavioral_fixes(text, (recompiled, checks), cache, fixes, false);
        }
        let text = sims_antics::v2::fmt::format_v2_source_expanded(&text).unwrap_or(text);
        (text, recompiled, checks)
    }

    /// The final `text` with each walk [`sites_except`] finds written as `for mut` (or `for`),
    /// where the object builds `recompiled`'s bytes, names no more registers outside `unsafe`
    /// and leaves no body a local it does not read: the first tries together, then in halves,
    /// and then the second tries of the sites left.
    /// Up to [`FOR_MUT_ROUNDS`] rounds, for a walk nested in another's body.
    pub(super) fn for_mut_walks(&self, text: String, recompiled: &RecompiledFile) -> String {
        let mut text = text;
        let mut refused = BTreeSet::new();
        for _ in 0..FOR_MUT_ROUNDS {
            let found = sites_except(&text, &refused);
            if found.is_empty() {
                break;
            }
            // A try is `(site, second)`: the site's first rewrites, or its second.
            let rewrites = |&(i, second): &(usize, bool)| -> Vec<Rewrite> {
                if second {
                    found[i].second.clone().unwrap_or_default()
                } else {
                    found[i].first.clone()
                }
            };
            // A try may not leave a register the walk's `unsafe` block named outside one (the
            // purity rules): the build takes it there, the lint does not.
            let pure = purity_diagnostics(&text);
            // Nor leave a body a local it no longer reads (the handle a walk now binds itself,
            // reset and stepped only by the loop before): `unused_decl` has no fix to take.
            let unread = unread_locals(&text);
            let ok = |batch: &[(usize, bool)]| {
                let groups: Vec<Vec<Rewrite>> = batch.iter().map(rewrites).collect();
                let applied = apply_groups(&text, &groups);
                purity_diagnostics(&applied) <= pure
                    && unread.as_ref().is_some_and(|before| {
                        unread_locals(&applied).is_some_and(|after| {
                            mut_cursors::new_findings(before, &after).is_empty()
                        })
                    })
                    && self.same_bytes(&applied, &recompiled.iff_bytes)
            };
            let firsts: Vec<(usize, bool)> = (0..found.len()).map(|i| (i, false)).collect();
            let mut budget = FOR_MUT_BUILDS;
            let kept = keep_joint_onto(Vec::new(), &firsts, &ok, &mut budget);
            let seconds: Vec<(usize, bool)> = (0..found.len())
                .filter(|&i| found[i].second.is_some() && !kept.contains(&(i, false)))
                .map(|i| (i, true))
                .collect();
            let mut budget = FOR_MUT_BUILDS;
            let kept = keep_joint_onto(kept, &seconds, &ok, &mut budget);
            // A site kept in neither form holds back no walk around it next round.
            refused.extend(
                (0..found.len())
                    .filter(|&i| !kept.contains(&(i, false)) && !kept.contains(&(i, true)))
                    .map(|i| found[i].key.clone()),
            );
            if kept.is_empty() {
                continue;
            }
            let kept: Vec<Vec<Rewrite>> = kept.iter().map(rewrites).collect();
            let applied = apply_groups(&text, &kept);
            text = sims_antics::v2::fmt::format_v2_source_expanded(&applied).unwrap_or(applied);
        }
        text
    }
}
