//! Argument words: named (the last lift pass, which leaves no ambient `param[N]` outside
//! `raw { }`, the only place the compiler accepts one), and, in behavioral mode, the scratch
//! words a called tree's callers never pass demoted to locals.

use super::*;
use sims_antics::v2::lexer::{Token, TokenKind as K};

/// The assignment operators: a `param[k]` followed by one is written.
fn is_assign_op(k: &K) -> bool {
    matches!(
        k,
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
}

/// One function's argument words, read from tokens.
struct FnWords {
    /// The `fn` token, the signature's `)`, and the body's `{` and `}`.
    fn_tok: usize,
    body: usize,
    end: usize,
    /// The signature's `name: i16` parameters with no attribute, by position (word k is the
    /// k-th), each with its name's token.
    positional: Vec<(usize, String)>,
    /// Each word the body names as `param[k]` outside `raw { }`, by the byte ranges of its
    /// uses.
    uses: BTreeMap<i64, Vec<std::ops::Range<usize>>>,
    /// The `param` token of each word's first use.
    first_use: BTreeMap<i64, usize>,
    /// The words the body assigns or passes as `&mut`.
    written: BTreeSet<i64>,
    /// The `to_param(k)` of each `Route::to_param(k)` / `Snap::to_param(k)`.
    to_params: Vec<(i64, std::ops::Range<usize>)>,
    /// Every word of the body (`raw { }` code included).
    body_words: BTreeSet<String>,
    /// The body's `raw { }` code names an argument word (`param`).
    raw_names_param: bool,
}

/// The file's functions with a body and a signature of positional `i16` parameters (any
/// `&self`, `sim: Sim`, `me: Object` or `#[temp(N)]` parameter aside), whose body names each
/// argument word by a constant number. Other functions are left out: they keep their
/// numbers.
fn fn_words(tokens: &[Token], text: &str) -> Vec<FnWords> {
    let Some(close) = matching_braces(tokens) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(s)) if s == w);
    // The file's `const NAME: T = N;` values, for a word indexed by a constant (one value
    // per name; a name with two is not used).
    let mut consts: BTreeMap<&str, Option<i64>> = BTreeMap::new();
    for k in 0..tokens.len() {
        if ident(k, "const")
            && let (Some(K::Ident(name)), Some(K::Colon), Some(K::Ident(_)), Some(K::Assign)) =
                (kind(k + 1), kind(k + 2), kind(k + 3), kind(k + 4))
        {
            let value = match (kind(k + 5), kind(k + 6)) {
                (Some(K::Int(n)), Some(K::Semicolon)) => Some(*n),
                _ => None,
            };
            consts
                .entry(name)
                .and_modify(|v| {
                    if *v != value {
                        *v = None;
                    }
                })
                .or_insert(value);
        }
    }
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        if !(ident(i, "fn")
            && matches!(kind(i + 1), Some(K::Ident(_)))
            && kind(i + 2) == Some(&K::LParen))
        {
            continue;
        }
        // The signature's parameters up to its `)`, `(` and `)` nesting counted.
        let mut depth = 0usize;
        let mut rparen = None;
        for (k, t) in tokens.iter().enumerate().skip(i + 2) {
            match t.kind {
                K::LParen => depth += 1,
                K::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        rparen = Some(k);
                        break;
                    }
                }
                K::LBrace | K::Semicolon | K::Eof => break,
                _ => {}
            }
        }
        let Some(rparen) = rparen else {
            continue;
        };
        let Some(body) = (rparen + 1..tokens.len())
            .find(|&k| matches!(tokens[k].kind, K::LBrace | K::Semicolon | K::Eof))
            .filter(|&k| tokens[k].kind == K::LBrace)
        else {
            continue;
        };
        let end = close[&body];
        let mut positional: Vec<(usize, String)> = Vec::new();
        let mut plain = true;
        let mut k = i + 3;
        while k < rparen {
            let start = k;
            // To the parameter's `,` at depth 0.
            let mut d = 0usize;
            let mut stop = k;
            while stop < rparen {
                match tokens[stop].kind {
                    K::LParen | K::LBracket => d += 1,
                    K::RParen | K::RBracket => d = d.saturating_sub(1),
                    K::Comma if d == 0 => break,
                    _ => {}
                }
                stop += 1;
            }
            let part = &tokens[start..stop];
            k = stop + 1;
            match part.iter().map(|t| &t.kind).collect::<Vec<_>>().as_slice() {
                [K::Amp, K::Ident(s)] | [K::Amp, K::Ident(_), K::Ident(s)] if s == "self" => {}
                [K::Ident(_), K::Colon, K::Ident(t)] if t == "Sim" || t == "Object" => {}
                [K::Ident(name), K::Colon, K::Ident(t)] if t == "i16" => {
                    positional.push((start, name.clone()));
                }
                [K::Ident(m), K::Ident(name), K::Colon, K::Ident(t)]
                    if m == "mut" && t == "i16" =>
                {
                    positional.push((start + 1, name.clone()));
                }
                // `#[temp(N)] name: T` arrives in a temp, not an argument word.
                [K::HashBracket, K::Ident(a), ..] if a == "temp" => {}
                [] => {}
                _ => plain = false,
            }
        }
        if !plain {
            continue;
        }
        let mut f = FnWords {
            fn_tok: i,
            body,
            end,
            positional,
            uses: BTreeMap::new(),
            first_use: BTreeMap::new(),
            written: BTreeSet::new(),
            to_params: Vec::new(),
            body_words: BTreeSet::new(),
            raw_names_param: false,
        };
        let mut ok = true;
        for j in body + 1..end {
            match &tokens[j].kind {
                K::Ident(w) => {
                    f.body_words.insert(w.clone());
                }
                K::RawBlock(b) => {
                    f.body_words.extend(
                        b.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                            .map(str::to_owned),
                    );
                    f.raw_names_param |= b.contains("param");
                }
                _ => {}
            }
            if ident(j, "param") && !matches!(kind(j - 1), Some(K::Dot | K::ColonColon)) {
                let n = match (kind(j + 1), kind(j + 2), kind(j + 3)) {
                    (Some(K::LBracket), Some(K::Int(n)), Some(K::RBracket)) => Some(*n),
                    (Some(K::LBracket), Some(K::Ident(c)), Some(K::RBracket)) => {
                        consts.get(c.as_str()).copied().flatten()
                    }
                    _ => None,
                };
                let (Some(n), Some(a), Some(b)) = (
                    n,
                    offsets.of(&tokens[j]),
                    tokens.get(j + 3).and_then(|t| token_end(&offsets, t)),
                ) else {
                    ok = false;
                    continue;
                };
                if kind(j + 4).is_some_and(is_assign_op)
                    || (ident(j - 1, "mut") && kind(j - 2) == Some(&K::Amp))
                {
                    f.written.insert(n);
                }
                f.uses.entry(n).or_default().push(a..b);
                f.first_use.entry(n).or_insert(j);
            }
            if ident(j, "to_param")
                && kind(j - 1) == Some(&K::ColonColon)
                && (ident(j - 2, "Route") || ident(j - 2, "Snap"))
                && let (Some(K::LParen), Some(K::Int(n)), Some(K::RParen)) =
                    (kind(j + 1), kind(j + 2), kind(j + 3))
                && let (Some(a), Some(b)) = (
                    offsets.of(&tokens[j]),
                    tokens.get(j + 3).and_then(|t| token_end(&offsets, t)),
                )
            {
                f.to_params.push((*n, a..b));
            }
        }
        if ok {
            out.push(f);
        }
    }
    out
}

/// Whether the body binds `name` with a `let` of its own (which would shadow a parameter).
fn lets_name(tokens: &[Token], f: &FnWords, name: &str) -> bool {
    let ident =
        |k: usize, w: &str| matches!(tokens.get(k).map(|t| &t.kind), Some(K::Ident(s)) if s == w);
    (f.body + 1..f.end).any(|j| {
        ident(j, name) && (ident(j - 1, "let") || (ident(j - 1, "mut") && ident(j - 2, "let")))
    })
}

/// Each function's argument words by name, one group per function whose body names a word
/// as `param[k]` outside `raw { }` or reads one as a slot (`to_param(k)`):
/// - a word the signature declares (`fn f(arg_0: i16)`, a called tree's parameters) is
///   written by that name, its declaration `mut arg_0: i16` when the body assigns it or
///   passes it as `&mut`;
/// - any other word is bound at the top of the body, `#[param(k)] let [mut] param_k: i16;`
///   (no code: the name is the word);
/// - a `Route::to_param(k)` / `Snap::to_param(k)` of a named word is `to(name)` (the same
///   slot-parameter operand).
///
/// Every rewrite builds the same bytes by construction (a name bound to a word lowers as the
/// word); the caller still proves it ([`Model::name_param_words`]).
pub(super) fn param_word_groups(text: &str) -> Vec<Vec<Rewrite>> {
    let Ok(tokens) = sims_antics::v2::lexer::tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let mut out = Vec::new();
    'fns: for f in fn_words(&tokens, text) {
        if f.uses.is_empty() && f.to_params.is_empty() {
            continue;
        }
        let mut group = Vec::new();
        let mut names: BTreeMap<i64, String> = BTreeMap::new();
        let mut lets = String::new();
        let words: BTreeSet<i64> = f
            .uses
            .keys()
            .copied()
            .chain(f.to_params.iter().map(|(n, _)| *n))
            .collect();
        for n in words {
            let ranges = f.uses.get(&n).map_or(&[][..], Vec::as_slice);
            let declared = usize::try_from(n).ok().and_then(|n| f.positional.get(n));
            let name = match declared {
                Some((at, name)) => {
                    // A signature name some `let` in the body shadows keeps its number.
                    if lets_name(&tokens, &f, name) {
                        continue 'fns;
                    }
                    let is_mut = matches!(&tokens[*at - 1].kind, K::Ident(m) if m == "mut");
                    if f.written.contains(&n) && !is_mut {
                        let Some(a) = offsets.of(&tokens[*at]) else {
                            continue 'fns;
                        };
                        group.push(Rewrite {
                            range: a..a,
                            text: "mut ".to_owned(),
                        });
                    }
                    name.clone()
                }
                None => {
                    let Some(name) = [format!("param_{n}"), format!("param_word_{n}")]
                        .into_iter()
                        .find(|c| !f.body_words.contains(c))
                    else {
                        continue 'fns;
                    };
                    let m = if f.written.contains(&n) { "mut " } else { "" };
                    lets.push_str(&format!("\n#[param({n})] let {m}{name}: i16;"));
                    name
                }
            };
            group.extend(ranges.iter().map(|r| Rewrite {
                range: r.clone(),
                text: name.clone(),
            }));
            names.insert(n, name);
        }
        for (n, range) in &f.to_params {
            if let Some(name) = names.get(n) {
                group.push(Rewrite {
                    range: range.clone(),
                    text: format!("to({name})"),
                });
            }
        }
        if !lets.is_empty() {
            let Some(at) = offsets.of(&tokens[f.body]) else {
                continue;
            };
            group.push(Rewrite {
                range: at + 1..at + 1,
                text: lets,
            });
        }
        out.push(group);
    }
    out
}

/// Calls that read or write argument words by number, or format text that may name one
/// (`$Param:i`): a tree with one keeps its scratch words.
const PARAM_READERS: [&str; 6] = [
    "Dialog",
    "dialog",
    "action_string",
    "legacy",
    "to_param",
    "RunTreeByName",
];

/// In behavioral mode, each called tree's scratch argument words as locals: a tree the file
/// calls with `k` arguments (its signature's `i16` parameters) whose `#[bhav(.., args = N,
/// ..)]` frame is wider names words `k..N` its callers never pass. Each word it names as
/// `param[i]` (`i >= k`) is a local `scratch_i` (declared at the top of the body), or, where
/// every use is a whole `param[i] = v;` store, those stores go (a local nothing reads would be
/// an unused declaration). One fix per tree, which the lift keeps only where the tree's proof
/// holds (the word must be written before it is read, as a local is). The frame keeps its
/// `args`: a caller may still supply the word, and the proof takes only trees whose frames
/// have the same shape. A tree whose `raw { }` code names an argument word, or which runs a
/// primitive that reads one by number or formats text ([`PARAM_READERS`]), keeps its words.
pub(super) fn scratch_param_fixes(text: &str) -> Vec<sims_antics_lint::LintFix> {
    use sims_antics_lint::{Applicability, LintFix, TextEdit};
    let Ok(tokens) = sims_antics::v2::lexer::tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    // The functions the file calls.
    let called: BTreeSet<&str> = (1..tokens.len())
        .filter_map(|k| match (&tokens[k - 1].kind, &tokens[k].kind, kind(k + 1)) {
            (prev, K::Ident(w), Some(K::LParen)) if !matches!(prev, K::Ident(f) if f == "fn") => {
                Some(w.as_str())
            }
            _ => None,
        })
        .collect();
    let mut out = Vec::new();
    for f in fn_words(&tokens, text) {
        let Some(K::Ident(name)) = kind(f.fn_tok + 1) else {
            continue;
        };
        if !called.contains(name.as_str())
            || f.raw_names_param
            || PARAM_READERS.iter().any(|w| f.body_words.contains(*w))
            || f.fn_tok == 0
            || tokens[f.fn_tok - 1].kind != K::RBracket
        {
            continue;
        }
        // The `#[bhav(..)]` attribute right before `fn`, with its `args = N`.
        let Some(attr) = (0..f.fn_tok)
            .rev()
            .find(|&j| tokens[j].kind == K::HashBracket)
        else {
            continue;
        };
        if !matches!(kind(attr + 1), Some(K::Ident(b)) if b == "bhav") {
            continue;
        }
        let Some(args) = (attr..f.fn_tok).find_map(|j| match (kind(j), kind(j + 1), kind(j + 2)) {
            (Some(K::Ident(w)), Some(K::Assign), Some(K::Int(n))) if w == "args" => Some(*n),
            _ => None,
        }) else {
            continue;
        };
        let k = i64::try_from(f.positional.len()).unwrap_or(i64::MAX);
        let scratch: Vec<i64> = f
            .uses
            .keys()
            .copied()
            .filter(|&n| n >= k && n < args)
            .collect();
        if scratch.is_empty() {
            continue;
        }
        let mut edits = Vec::new();
        let mut decls = String::new();
        let mut ok = true;
        for &n in &scratch {
            // A word the body only stores into (`param[n] = v;` statements), which nothing
            // reads: each store goes (a local would be a declaration nothing reads).
            if let Some(dead) = dead_word_stores(&tokens, text, &offsets, &f, n) {
                edits.extend(dead);
                continue;
            }
            let Some(local) = [format!("scratch_{n}"), format!("scratch_word_{n}")]
                .into_iter()
                .find(|c| !f.body_words.contains(c))
            else {
                ok = false;
                break;
            };
            // Declared by its first use when that is a plain assignment of the body's own (it
            // runs before every later use), else uninitialized at the top of the body.
            let at = f.first_use[&n];
            let depth = (f.body + 1..at).fold(0i32, |d, j| match tokens[j].kind {
                K::LBrace => d + 1,
                K::RBrace => d - 1,
                _ => d,
            });
            let declares = depth == 0
                && matches!(tokens[at - 1].kind, K::LBrace | K::RBrace | K::Semicolon)
                && kind(at + 4) == Some(&K::Assign);
            if !declares {
                decls.push_str(&format!("\nlet {local}: i16;"));
            }
            edits.extend(f.uses[&n].iter().enumerate().map(|(u, r)| TextEdit {
                start: r.start,
                end: r.end,
                replacement: if declares && u == 0 {
                    format!("let {local}")
                } else {
                    local.clone()
                },
            }));
        }
        let Some(open) = offsets.of(&tokens[f.body]) else {
            continue;
        };
        if !ok {
            continue;
        }
        // The body's edits first: the fix is the tree's that its first edit is in.
        if !decls.is_empty() {
            edits.insert(
                0,
                TextEdit {
                    start: open + 1,
                    end: open + 1,
                    replacement: decls,
                },
            );
        }
        out.push(LintFix {
            edits,
            imports: Vec::new(),
            // A local in place of an argument word: a candidate only, kept where the lift's
            // proof holds.
            applicability: Applicability::MaybeIncorrect,
        });
    }
    out
}

/// The edits dropping each store of word `n` in `f`'s body, when every use of the word is
/// a whole statement `param[n] = v;` (none reads it): `None` otherwise.
fn dead_word_stores(
    tokens: &[Token],
    text: &str,
    offsets: &TokenOffsets<'_>,
    f: &FnWords,
    n: i64,
) -> Option<Vec<sims_antics_lint::TextEdit>> {
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let mut edits = Vec::new();
    for j in f.body + 1..f.end {
        if !matches!(kind(j), Some(K::Ident(w)) if w == "param")
            || matches!(kind(j - 1), Some(K::Dot | K::ColonColon))
        {
            continue;
        }
        if !matches!(
            (kind(j + 1), kind(j + 2), kind(j + 3)),
            (Some(K::LBracket), Some(K::Int(m)), Some(K::RBracket)) if *m == n
        ) {
            continue;
        }
        let start = offsets.of(&tokens[j])?;
        // A whole statement storing into the word, the value no `{ }` (no block or closure).
        if !matches!(kind(j - 1), Some(K::Semicolon | K::LBrace | K::RBrace))
            || kind(j + 4) != Some(&K::Assign)
            || text[offsets.of(&tokens[j + 4])?..].starts_with(":=")
        {
            return None;
        }
        let semi = (j + 5..f.end)
            .take_while(|&k| !matches!(tokens[k].kind, K::LBrace | K::RBrace))
            .find(|&k| tokens[k].kind == K::Semicolon)?;
        let end = offsets.of(&tokens[semi])? + 1;
        edits.push(sims_antics_lint::TextEdit {
            start,
            end,
            replacement: String::new(),
        });
    }
    // Every use: the word's uses are exactly these stores.
    (edits.len() == f.uses.get(&n).map_or(0, Vec::len)).then_some(edits)
}

/// Each function's `#[param(k)] let [mut] name: i16;` bindings undone, one group per function:
/// the binding's line goes and the function's uses of `name` read the word by number again
/// (`param[k]`, a slot `to(name)` as `to_param(k)`), for [`Model::unbind_param_words`].
pub(super) fn param_binding_groups(text: &str) -> Vec<Vec<Rewrite>> {
    let Ok(tokens) = sims_antics::v2::lexer::tokenize(text) else {
        return Vec::new();
    };
    let Some(close) = matching_braces(&tokens) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(s)) if s == w);
    let mut out = Vec::new();
    for i in 0..tokens.len() {
        if !(ident(i, "fn") && matches!(kind(i + 1), Some(K::Ident(_)))) {
            continue;
        }
        let Some(body) = (i + 2..tokens.len())
            .find(|&k| matches!(tokens[k].kind, K::LBrace | K::Semicolon | K::Eof))
            .filter(|&k| tokens[k].kind == K::LBrace)
        else {
            continue;
        };
        let end = close[&body];
        // `#` `[` is one token: `#[param(k)] let [mut] name: i16;`.
        let mut names: BTreeMap<String, i64> = BTreeMap::new();
        let mut group = Vec::new();
        let mut ok = true;
        for j in body + 1..end {
            if kind(j) != Some(&K::HashBracket) || !ident(j + 1, "param") {
                continue;
            }
            let (Some(K::LParen), Some(K::Int(n)), Some(K::RParen), Some(K::RBracket)) =
                (kind(j + 2), kind(j + 3), kind(j + 4), kind(j + 5))
            else {
                ok = false;
                break;
            };
            let at = if ident(j + 7, "mut") { j + 8 } else { j + 7 };
            let (true, Some(K::Ident(name)), Some(K::Colon), Some(K::Ident(_)), Some(K::Semicolon)) = (
                ident(j + 6, "let"),
                kind(at),
                kind(at + 1),
                kind(at + 2),
                kind(at + 3),
            ) else {
                ok = false;
                break;
            };
            let (Some(a), Some(b)) = (
                offsets.of(&tokens[j]),
                tokens.get(at + 3).and_then(|t| token_end(&offsets, t)),
            ) else {
                ok = false;
                break;
            };
            // The binding's whole line, where it is alone on it.
            let line_start = text[..a].rfind('\n').map_or(0, |k| k + 1);
            let line_end = text[b..].find('\n').map_or(text.len(), |k| b + k + 1);
            if !text[line_start..a].trim().is_empty() || !text[b..line_end].trim().is_empty() {
                ok = false;
                break;
            }
            if names.insert(name.clone(), *n).is_some() {
                ok = false;
                break;
            }
            group.push(Rewrite {
                range: line_start..line_end,
                text: String::new(),
            });
        }
        if !ok || names.is_empty() {
            continue;
        }
        for j in body + 1..end {
            let Some(K::Ident(w)) = kind(j) else {
                continue;
            };
            let Some(&n) = names.get(w) else {
                continue;
            };
            if matches!(kind(j - 1), Some(K::Dot | K::ColonColon)) {
                continue;
            }
            // The binding itself, removed with its line.
            if ident(j - 1, "let") || (ident(j - 1, "mut") && ident(j - 2, "let")) {
                if kind(j - 2) == Some(&K::RBracket) || kind(j - 3) == Some(&K::RBracket) {
                    continue;
                }
                // Another `let` of the name shadows the binding: leave the function alone.
                ok = false;
                break;
            }
            let (Some(a), Some(b)) = (offsets.of(&tokens[j]), token_end(&offsets, &tokens[j]))
            else {
                ok = false;
                break;
            };
            // A slot `to(name)` reads the word as `to_param(k)`.
            if ident(j - 2, "to")
                && kind(j - 1) == Some(&K::LParen)
                && kind(j + 1) == Some(&K::RParen)
                && let (Some(ta), Some(tb)) = (
                    offsets.of(&tokens[j - 2]),
                    token_end(&offsets, &tokens[j + 1]),
                )
            {
                group.push(Rewrite {
                    range: ta..tb,
                    text: format!("to_param({n})"),
                });
                continue;
            }
            group.push(Rewrite {
                range: a..b,
                text: format!("param[{n}]"),
            });
        }
        if ok {
            out.push(group);
        }
    }
    out
}

impl Model {
    /// The final `text` with each function's remaining `#[param(k)] let` bindings undone
    /// ([`param_binding_groups`]): a tree whose argument words the positional parameters do
    /// not name ([`Self::positional_params`]) reads them by number, which the quarantine then
    /// puts inside `unsafe { }`. Each function's kept where the file builds the same bytes.
    pub(super) fn unbind_param_words(&self, text: String, iff_bytes: &[u8]) -> String {
        if !text.contains("#[param(") {
            return text;
        }
        let groups = param_binding_groups(&text);
        if groups.is_empty() {
            return text;
        }
        let base = text;
        let ok = |g: &[Vec<Rewrite>]| self.same_bytes(&apply_groups(&base, g), iff_bytes);
        let kept = keep_joint(&groups, &ok, PARAM_NAME_BUILDS);
        apply_groups(&base, &kept)
    }

    /// Whether `text` builds `iff_bytes` where an argument word named by number must sit
    /// inside `unsafe { }` (a full build: the incremental base accepts ambient words).
    pub(super) fn builds_without_ambient_params(&self, text: &str, iff_bytes: &[u8]) -> bool {
        if !sims_antics::v2::take_trial_build() {
            return false;
        }
        let _strict = sims_antics::v2::AmbientParamsGuard::set(false);
        self.compile_full_unchecked(text)
            .is_ok_and(|r| r.iff_bytes == iff_bytes)
    }

    /// The final `text` with its argument words named ([`param_word_groups`]), each
    /// function's rewrite kept when the file builds the same bytes (all at once, then in
    /// halves). A function whose rewrite does not build the same is left numbered, which the
    /// final build then refuses.
    pub(super) fn name_param_words(&self, text: String, iff_bytes: &[u8]) -> String {
        let groups = param_word_groups(&text);
        if groups.is_empty() {
            return text;
        }
        let base = text;
        let ok = |g: &[Vec<Rewrite>]| self.same_bytes(&apply_groups(&base, g), iff_bytes);
        let kept = keep_joint(&groups, &ok, PARAM_NAME_BUILDS);
        apply_groups(&base, &kept)
    }

    /// In behavioral mode, the final `text` with called trees' scratch argument words as
    /// locals, or their dead stores gone ([`scratch_param_fixes`]), each tree's kept as
    /// [`Self::std_rng_idioms`] keeps a rewrite (per-tree proof, `Identical` trees untouched,
    /// every reported verdict unchanged, no lint rule reporting more). The local takes a frame
    /// word, so a tree tried drops its `locals = N` pin. The deletions go first, then the
    /// locals together, then (where that batch keeps none, as when one local is read before
    /// any store and does not build) up to [`SCRATCH_ALONE`] of them one at a time.
    pub(super) fn demote_scratch_params(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("param[") {
            return (text, recompiled, checks);
        }
        // The fixes that only delete stores first: a fix that declares a local may not build
        // (a word read before any store), and a batch that does not build keeps none. So
        // the locals, where their batch keeps nothing, go one at a time (a few).
        let only_deletes =
            |f: &sims_antics_lint::LintFix| f.edits.iter().all(|e| e.replacement.is_empty());
        let dead: Vec<_> = scratch_param_fixes(&text)
            .into_iter()
            .filter(only_deletes)
            .collect();
        let (text, recompiled, checks) =
            self.behavioral_fixes(text, (recompiled, checks), cache, dead, true);
        // The locals from the text the deletions left (their offsets moved).
        let locals: Vec<_> = scratch_param_fixes(&text)
            .into_iter()
            .filter(|f| !only_deletes(f))
            .collect();
        let one_by_one = locals.len() > 1 && locals.len() <= SCRATCH_ALONE;
        let before = text.clone();
        let mut out =
            self.behavioral_fixes(text, (recompiled, checks), cache, locals.clone(), true);
        if one_by_one && out.0 == before {
            // One fix a tree, and trees do not overlap: from the last back, a kept fix moves
            // no earlier fix's text.
            let mut locals = locals;
            locals.sort_by_key(|f| std::cmp::Reverse(f.edits.iter().map(|e| e.start).min()));
            for fix in locals {
                let (text, recompiled, checks) = out;
                out = self.behavioral_fixes(text, (recompiled, checks), cache, vec![fix], true);
            }
        }
        out
    }
}

/// The most scratch-local fixes [`Model::demote_scratch_params`] tries one at a time, where
/// their joint batch keeps none.
const SCRATCH_ALONE: usize = 16;

/// Builds [`Model::name_param_words`] may spend halving a file whose rewrites do not all
/// build the same.
const PARAM_NAME_BUILDS: usize = 64;
