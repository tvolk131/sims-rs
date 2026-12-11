//! v3.3 Wave 8C-2: a `SetToNext` step loop the lift still writes by hand, after a reset of
//! its handle, written as the resuming walk `for mut o in SetToNext::X(..)` (Wave 8C-1).
//!
//! | Before | After |
//! | --- | --- |
//! | `x = 0; ['l: ]while S.step(&mut x) { .. }` | `#[stack_obj] ['l: ]for mut x in S { .. }` |
//! | `x = 0; ['l: ]while S.step() { .. }` | `['l: ]for mut x in S { .. }` |
//! | `unsafe { stack_obj = 0; ['l: ]while S.step(&mut stack_obj) { .. } }` | `#[stack_obj] ['l: ]for mut o in S { .. }` |
//! | `unsafe { stack_obj = 0; } ['l: ]while S.step() { let o: Object = unsafe { stack_obj }; .. }` | `['l: ]for [mut ]o in S { .. }` |
//!
//! `S` is a `SetToNext::X(..)` chain. A body that never writes `x` is tried as `for x in` first.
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
        // `x = 0;` and the step loop right after it.
        let Some(K::Ident(x)) = src.kind(k) else {
            continue;
        };
        if !is_reset(&src, k, x) {
            continue;
        }
        let Some(Head {
            label,
            cs,
            ce,
            dest,
            open,
        }) = walk_head(&src, k + 4)
        else {
            continue;
        };
        let Some(&close) = src.pairs.get(&open) else {
            continue;
        };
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
