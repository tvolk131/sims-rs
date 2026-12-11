//! Wave 6C-2: the cursor written through a `mut` handle (both modes).
//!
//! Wave 6C made a handle writable: `let mut o: Object = E;` and `#[stack_obj] mut o: Object`
//! may be assigned whole (`o = E;`, which builds `stack_obj = E;`) and stepped
//! (`SetToNext::X(..).step(&mut o)`, the step of `&mut stack_obj`). A body that moves its
//! cursor by register, `unsafe { stack_obj = E; }`, reads as one handle the body writes:
//!
//! - the body's handle is its `#[stack_obj]` parameter, else the name its handles share
//!   (`let obj: Object = E;`), else the file's handle name;
//! - every `stack_obj` of the body (outside a walk's body, whose cursor is the walk's) is the
//!   handle, and each `let obj: Object = E;` assigns it (`obj = E;`; one that names the cursor
//!   it already holds goes);
//! - the handle is declared by its parameter (made `mut`), else by the body's first write
//!   where that is a statement of the body's own list that moves the cursor away from what it
//!   was entered with (`let mut obj: Object = E;`), else it names the object the body is
//!   entered with: a `#[stack_obj] mut obj: Object` parameter on a tree no other member names
//!   (no call passes it), else `let mut obj: Object = stack_obj;` as the body's first
//!   statement.
//!
//! Each body is one group, kept where the object builds the same bytes ([`keep_joint`]):
//! a handle's writes are definitions (no save, no restore) unless the cursor moves between two
//! uses, which the bytes then show. A body is left alone where its handle would not be both
//! read and written after the rewrite, or where the name is bound another way (a walk's or a
//! pattern's binding, a closure parameter, a local).

use super::*;
use sims_antics::v2::lexer::{Token, TokenKind as K, tokenize};

/// The most builds [`Model::mut_cursors`] spends: the bodies together, then halves.
const MUT_CURSOR_BUILDS: usize = 24;

/// The cursor's register.
const CURSOR: &str = "stack_obj";

/// The token after `{` matching the `}` that closes it, from the `{` at `open`.
fn close_of(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, t) in tokens.iter().enumerate().skip(open) {
        match t.kind {
            K::LBrace => depth += 1,
            K::RBrace => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// The `)` matching the `(` at `open`.
fn paren_close(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, t) in tokens.iter().enumerate().skip(open) {
        match t.kind {
            K::LParen => depth += 1,
            K::RParen => {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => {}
        }
    }
    None
}

/// A body with a block: `fn NAME ( .. ) [-> T] { .. }`.
struct Body {
    /// The `fn` token.
    fn_tok: usize,
    name: String,
    /// The parameter list's `(` and `)`.
    params: (usize, usize),
    /// The body's `{` and `}`.
    open: usize,
    close: usize,
    /// Whether a `#[bhav(..)]` attribute names it a tree (a hook takes no parameter).
    tree: bool,
}

fn bodies(tokens: &[Token]) -> Vec<Body> {
    let ident =
        |k: usize, w: &str| matches!(tokens.get(k).map(|t| &t.kind), Some(K::Ident(x)) if x == w);
    let mut out = Vec::new();
    let mut k = 0;
    while k < tokens.len() {
        if ident(k, "fn")
            && let Some(K::Ident(name)) = tokens.get(k + 1).map(|t| &t.kind)
            && tokens.get(k + 2).map(|t| &t.kind) == Some(&K::LParen)
            && let Some(pc) = paren_close(tokens, k + 2)
        {
            // The body's `{`, or a `;` (a declaration).
            let Some(open) = (pc + 1..tokens.len())
                .find(|&j| matches!(tokens[j].kind, K::LBrace | K::Semicolon))
                .filter(|&j| tokens[j].kind == K::LBrace)
            else {
                k += 1;
                continue;
            };
            let Some(close) = close_of(tokens, open) else {
                break;
            };
            // The member's attributes, back to the token ending the member before it.
            let mut tree = false;
            let mut j = k;
            while j > 0 {
                j -= 1;
                match &tokens[j].kind {
                    K::LBrace | K::RBrace | K::Semicolon => break,
                    K::HashBracket if ident(j + 1, "bhav") => tree = true,
                    _ => {}
                }
            }
            out.push(Body {
                fn_tok: k,
                name: name.clone(),
                params: (k + 2, pc),
                open,
                close,
                tree,
            });
            k = close + 1;
            continue;
        }
        k += 1;
    }
    out
}

/// A `let N: Object = E;` statement: its `let`, the name's token, the `=` and the `;`.
#[derive(Clone, Copy)]
struct HandleLet {
    let_tok: usize,
    name_tok: usize,
    assign: usize,
    semi: usize,
}

/// The `;` ending the statement whose value starts at `from` (at its own brace and paren
/// depth), before `end`.
fn stmt_semi(tokens: &[Token], from: usize, end: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, t) in tokens.iter().enumerate().take(end).skip(from) {
        match t.kind {
            K::LBrace | K::LParen | K::LBracket | K::HashBracket => depth += 1,
            K::RBrace | K::RParen | K::RBracket => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            K::Semicolon if depth == 0 => return Some(k),
            _ => {}
        }
    }
    None
}

/// The rewrites of one body, or `None` where it is left alone (the module doc).
#[allow(clippy::too_many_lines)]
fn body_rewrites(
    text: &str,
    tokens: &[Token],
    offsets: &TokenOffsets,
    body: &Body,
    (file_name, fresh): (&str, Option<&str>),
    named_elsewhere: &dyn Fn(&str, usize) -> bool,
    reads_too: bool,
) -> Option<Vec<Rewrite>> {
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(x)) if x == w);
    let (open, close) = (body.open, body.close);
    // The walks' bodies (`for x in SetToNext::..{ .. }`, its header included): their cursor is
    // the walk's.
    let mut walks: Vec<std::ops::Range<usize>> = Vec::new();
    for k in open..close {
        if ident(k, "for")
            && ident(k + 2, "in")
            && ident(k + 3, "SetToNext")
            && let Some(o) = (k + 3..close).find(|&j| {
                tokens[j].kind == K::LBrace && {
                    // At the header's own paren depth.
                    let mut d = 0i32;
                    for t in &tokens[k + 3..j] {
                        match t.kind {
                            K::LParen | K::LBracket => d += 1,
                            K::RParen | K::RBracket => d -= 1,
                            _ => {}
                        }
                    }
                    d == 0
                }
            })
            && let Some(c) = close_of(tokens, o)
        {
            walks.push(k..c + 1);
        }
    }
    let in_walk = |k: usize| walks.iter().any(|w| w.contains(&k));
    // The `#[stack_obj] P: Object` parameter.
    let (po, pc) = body.params;
    let mut param: Option<usize> = None;
    for k in po..pc {
        if kind(k) == Some(&K::HashBracket)
            && ident(k + 1, CURSOR)
            && kind(k + 2) == Some(&K::RBracket)
        {
            if ident(k + 3, "mut") {
                return None;
            }
            if matches!(kind(k + 3), Some(K::Ident(_)))
                && kind(k + 4) == Some(&K::Colon)
                && ident(k + 5, "Object")
            {
                param = Some(k + 3);
            }
        }
    }
    // The handles the body binds, and its cursor tokens.
    let mut lets: Vec<HandleLet> = Vec::new();
    let mut cursors: Vec<usize> = Vec::new();
    for k in open + 1..close {
        if in_walk(k) {
            continue;
        }
        if ident(k, "let")
            && matches!(kind(k + 1), Some(K::Ident(_)))
            && kind(k + 2) == Some(&K::Colon)
            && ident(k + 3, "Object")
            && kind(k + 4) == Some(&K::Assign)
        {
            let semi = stmt_semi(tokens, k + 5, close)?;
            lets.push(HandleLet {
                let_tok: k,
                name_tok: k + 1,
                assign: k + 4,
                semi,
            });
        }
        // The cursor holding a word that is no object (`stack_obj = Kind::E4;`, a constant a
        // call after it reads from the register) stays the register's.
        let constant = kind(k + 1) == Some(&K::Assign)
            && matches!(kind(k + 2), Some(K::Ident(_)))
            && kind(k + 3) == Some(&K::ColonColon)
            && matches!(kind(k + 4), Some(K::Ident(_)))
            && kind(k + 5) == Some(&K::Semicolon);
        if ident(k, CURSOR) && kind(k.wrapping_sub(1)) != Some(&K::HashBracket) && !constant {
            cursors.push(k);
        }
    }
    let name_of = |k: usize| match kind(k) {
        Some(K::Ident(n)) => n.clone(),
        _ => String::new(),
    };
    let handle = match (param, lets.first()) {
        (Some(p), _) => name_of(p),
        (None, Some(l)) => name_of(l.name_tok),
        // A body binding the file's name otherwise (a `Some(obj: Object)` pattern, a local)
        // takes a name the file spells nowhere.
        (None, None) => match fresh {
            Some(f) if (open + 1..close).any(|k| !in_walk(k) && ident(k, file_name)) => {
                f.to_owned()
            }
            _ => file_name.to_owned(),
        },
    };
    if lets.iter().any(|l| name_of(l.name_tok) != handle) || handle.is_empty() {
        return None;
    }
    // Every other token spelling the name: a use of the handle, never a binding of its own.
    let let_names: BTreeSet<usize> = lets.iter().map(|l| l.name_tok).collect();
    let mut uses: Vec<usize> = Vec::new();
    for k in open + 1..close {
        if in_walk(k) || !ident(k, &handle) || let_names.contains(&k) {
            continue;
        }
        if lets.is_empty() && param.is_none() {
            // Nothing binds it: the name is the body's own for something else.
            return None;
        }
        let prev = kind(k - 1);
        if matches!(prev, Some(K::Pipe | K::OrOr))
            || ident(k - 1, "let")
            || ident(k - 1, "for")
            || ident(k - 1, "mut")
            || (prev == Some(&K::LParen) && ident(k - 2, "Some"))
        {
            return None;
        }
        uses.push(k);
    }
    // A raw block spelling either name, or the name in a closure parameter list.
    if tokens[open..close].iter().any(|t| {
        matches!(&t.kind, K::RawBlock(code)
            if code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .any(|w| w == handle || w == CURSOR))
    }) {
        return None;
    }
    if cursors.is_empty() {
        return None;
    }
    // A token's statement depth in the body (braces between the body's `{` and it), and
    // whether it starts a statement of the body's own list.
    let depth_at = |k: usize| -> i32 {
        let mut d = 0i32;
        for t in &tokens[open + 1..k] {
            match t.kind {
                K::LBrace | K::LParen | K::LBracket | K::HashBracket => d += 1,
                K::RBrace | K::RParen | K::RBracket => d -= 1,
                _ => {}
            }
        }
        d
    };
    let top_stmt = |k: usize| {
        depth_at(k) == 0 && matches!(kind(k - 1), Some(K::LBrace | K::Semicolon | K::RBrace))
    };
    let mentions = |a: usize, b: usize| {
        (a..b).any(|j| ident(j, CURSOR) || (ident(j, &handle) && !let_names.contains(&j)))
    };
    let at = |k: usize| offsets.of(&tokens[k]);
    let end_of = |k: usize| token_end(offsets, &tokens[k]);
    let mut rewrites: Vec<Rewrite> = Vec::new();
    // The declaration's own edits: which `let` or cursor token it is.
    let first = cursors
        .iter()
        .copied()
        .chain(lets.iter().map(|l| l.let_tok))
        .chain(uses.iter().copied())
        .min()?;
    let mut declared_by: Option<usize> = None;
    let mut entry = false;
    if param.is_none() {
        if let Some(l) = lets.iter().find(|l| l.let_tok == first) {
            if top_stmt(first) && !mentions(l.assign + 1, l.semi) {
                declared_by = Some(first);
            } else if top_stmt(first) && l.semi == l.assign + 2 && ident(l.assign + 1, CURSOR) {
                entry = true;
                declared_by = Some(first);
            } else {
                entry = true;
            }
        } else if ident(first, CURSOR)
            && top_stmt(first)
            && kind(first + 1) == Some(&K::Assign)
            && let Some(semi) = stmt_semi(tokens, first + 2, close)
            && !mentions(first + 2, semi)
        {
            declared_by = Some(first);
        } else {
            entry = true;
        }
    }
    // The writes the handle gets besides its declaration, and its reads.
    let mut writes = 0usize;
    let mut reads = 0usize;
    // `&mut o` passed whole (a step's destination), not `&mut o.attr[1]`.
    let stepped = |k: usize| {
        ident(k - 1, "mut")
            && kind(k - 2) == Some(&K::Amp)
            && matches!(kind(k + 1), Some(K::RParen | K::Comma))
    };
    let written = |k: usize| {
        let assigned = kind(k + 1) == Some(&K::Assign)
            && matches!(kind(k - 1), Some(K::LBrace | K::Semicolon | K::RBrace));
        assigned || stepped(k)
    };
    // The handle's reads once rewritten: its own uses and steps, and (with the reads) the
    // cursor's.
    let mut handle_reads = 0usize;
    for &k in cursors.iter().chain(&uses) {
        if Some(k) == declared_by {
            continue;
        }
        let stepped = stepped(k);
        if written(k) {
            writes += 1;
        } else {
            reads += 1;
        }
        if stepped || (!written(k) && (reads_too || uses.contains(&k))) {
            handle_reads += 1;
        }
    }
    for l in &lets {
        if Some(l.let_tok) == declared_by {
            continue;
        }
        let names_cursor =
            l.semi == l.assign + 2 && (ident(l.assign + 1, CURSOR) || ident(l.assign + 1, &handle));
        if !names_cursor {
            writes += 1;
        }
    }
    // Without its reads, a body whose handle is written and never read (its object is the
    // cursor a call or builtin after the write takes) still declares it.
    // Without the reads, a handle that is written and never read by name still names what
    // the calls and builtins after its writes take from the cursor; [`Model::mut_cursors`]
    // drops a body whose handle the lint then reports never read.
    if writes == 0 || (reads_too && (reads == 0 || handle_reads == 0)) {
        return None;
    }
    // Each cursor token is the handle (only its writes, without the reads); the declaring one
    // declares it.
    for &k in &cursors {
        if !reads_too && Some(k) != declared_by && !written(k) {
            continue;
        }
        let text = if Some(k) == declared_by {
            format!("let mut {handle}: Object")
        } else {
            handle.clone()
        };
        rewrites.push(Rewrite {
            range: at(k)?..end_of(k)?,
            text,
        });
    }
    // Each handle `let`: the declaration's gets `mut`; one naming the cursor it already holds
    // goes; the rest assign.
    for l in &lets {
        if Some(l.let_tok) == declared_by && !entry {
            rewrites.push(Rewrite {
                range: at(l.let_tok)?..end_of(l.let_tok)?,
                text: "let mut".to_owned(),
            });
            continue;
        }
        let names_cursor =
            l.semi == l.assign + 2 && (ident(l.assign + 1, CURSOR) || ident(l.assign + 1, &handle));
        if names_cursor && !(entry && Some(l.let_tok) == declared_by) {
            // Its lines go, where it fills them alone.
            let start = at(l.let_tok)?;
            let end = end_of(l.semi)?;
            let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
            let line_end = text[end..].find('\n').map_or(text.len(), |i| end + i + 1);
            if !text[line_start..start].trim().is_empty() || !text[end..line_end].trim().is_empty()
            {
                return None;
            }
            // The cursor token in it is renamed above: drop that rewrite.
            let cursor_at = at(l.assign + 1)?;
            rewrites.retain(|r| r.range.start != cursor_at);
            rewrites.push(Rewrite {
                range: line_start..line_end,
                text: String::new(),
            });
            continue;
        }
        if entry && Some(l.let_tok) == declared_by {
            // `let obj: Object = stack_obj;`, the object the body is entered with.
            continue;
        }
        rewrites.push(Rewrite {
            range: at(l.let_tok)?..end_of(l.name_tok + 2)?,
            text: handle.clone(),
        });
    }
    if let Some(p) = param {
        rewrites.push(Rewrite {
            range: at(p)?..at(p)?,
            text: "mut ".to_owned(),
        });
    } else if entry {
        // A `#[stack_obj] mut` parameter on a tree nothing else names, whose parameter list
        // is one line.
        let one_line = tokens[po].span.line == tokens[pc].span.line;
        let entry_let = declared_by.and_then(|d| lets.iter().find(|l| l.let_tok == d));
        if body.tree && one_line && !named_elsewhere(&body.name, body.fn_tok) {
            let comma = if pc > po + 1 { ", " } else { "" };
            rewrites.push(Rewrite {
                range: at(pc)?..at(pc)?,
                text: format!("{comma}#[stack_obj] mut {handle}: Object"),
            });
            if let Some(l) = entry_let {
                let start = at(l.let_tok)?;
                let end = end_of(l.semi)?;
                let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
                let line_end = text[end..].find('\n').map_or(text.len(), |i| end + i + 1);
                if !text[line_start..start].trim().is_empty()
                    || !text[end..line_end].trim().is_empty()
                {
                    return None;
                }
                let cursor_at = at(l.assign + 1)?;
                rewrites.retain(|r| r.range.start != cursor_at);
                rewrites.push(Rewrite {
                    range: line_start..line_end,
                    text: String::new(),
                });
            }
        } else if let Some(l) = entry_let {
            // `let mut obj: Object = stack_obj;`: its cursor stays the register.
            let cursor_at = at(l.assign + 1)?;
            rewrites.retain(|r| r.range.start != cursor_at);
            rewrites.push(Rewrite {
                range: at(l.let_tok)?..end_of(l.let_tok)?,
                text: "let mut".to_owned(),
            });
        } else {
            // The body's first statement names the object it is entered with.
            let s = open + 1;
            let start = at(s)?;
            let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
            let indent = &text[line_start..start];
            if !indent.trim().is_empty() || tokens[s].kind == K::RBrace {
                return None;
            }
            rewrites.push(Rewrite {
                range: line_start..line_start,
                text: format!("{indent}let mut {handle}: Object = {CURSOR};\n"),
            });
        }
    }
    rewrites.sort_by_key(|r| (r.range.start, r.range.end));
    if rewrites
        .windows(2)
        .any(|w| w[0].range.end > w[1].range.start || w[0].range == w[1].range)
    {
        return None;
    }
    Some(rewrites)
}

/// The rewrites of each body of `text` whose cursor reads as a `mut` handle (the module
/// doc), one group per body.
/// Bodies named in `skip` are left alone.
pub(super) fn mut_cursor_groups(text: &str, skip: &BTreeSet<String>) -> Vec<Vec<Rewrite>> {
    cursor_groups(text, true, skip)
}

/// [`mut_cursor_groups`] for the bodies that cannot read their cursor as the handle (a
/// builtin moves it to an object the reads then take, a handle would be restored): only the
/// writes go through the handle, and the reads stay the register's.
/// Bodies named in `skip` are left alone.
pub(super) fn mut_cursor_write_groups(text: &str, skip: &BTreeSet<String>) -> Vec<Vec<Rewrite>> {
    cursor_groups(text, false, skip)
}

fn cursor_groups(text: &str, reads_too: bool, skip: &BTreeSet<String>) -> Vec<Vec<Rewrite>> {
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    if !tokens
        .iter()
        .any(|t| matches!(&t.kind, K::Ident(n) if n == CURSOR))
    {
        return Vec::new();
    }
    let offsets = TokenOffsets::new(text);
    let bodies = bodies(&tokens);
    // The file's handle name: the one a handle, parameter or walk of it has, else `obj`.
    let ours = |n: &str| {
        n == "obj"
            || n.strip_prefix("obj_")
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
    };
    let mut file_name: Option<String> = None;
    for w in tokens.windows(4) {
        let named = match (&w[0].kind, &w[1].kind, &w[2].kind, &w[3].kind) {
            (K::Ident(l), K::Ident(n), K::Colon, K::Ident(o)) if l == "let" && o == "Object" => {
                Some(n)
            }
            (K::RBracket, K::Ident(n), K::Colon, K::Ident(o)) if o == "Object" => Some(n),
            (K::Ident(f), K::Ident(n), K::Ident(i), K::Ident(s))
                if f == "for" && i == "in" && s == "SetToNext" && n != "_" =>
            {
                Some(n)
            }
            _ => None,
        };
        if let Some(n) = named {
            file_name = Some(n.clone());
            break;
        }
    }
    let file_name = match file_name {
        Some(n) if ours(&n) => n,
        Some(_) => return Vec::new(),
        None => "obj".to_owned(),
    };
    // A handle name the file spells nowhere.
    let spelled = |name: &str| {
        tokens.iter().any(|t| match &t.kind {
            K::Ident(n) => n == name,
            K::RawBlock(code) => code
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .any(|w| w == name),
            _ => false,
        }) || text.contains(&format!("__v_{name}_"))
    };
    let fresh = (1..10).map(|n| format!("obj_{n}")).find(|n| !spelled(n));
    // Whether a token other than the `fn` at `def` names the member `name`.
    let named_elsewhere = |name: &str, def: usize| {
        tokens
            .iter()
            .enumerate()
            .any(|(k, t)| k != def + 1 && matches!(&t.kind, K::Ident(n) if n == name))
            || tokens.iter().any(|t| {
                matches!(&t.kind, K::RawBlock(code)
                    if code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|w| w == name))
            })
    };
    bodies
        .iter()
        .filter(|b| !skip.contains(&b.name))
        .filter_map(|b| {
            body_rewrites(
                text,
                &tokens,
                &offsets,
                b,
                (&file_name, fresh.as_deref()),
                &named_elsewhere,
                reads_too,
            )
        })
        .collect()
}

/// The handle's name token and whether it is `mut`, where the first statement of body `b` is
/// `let [mut] H: Object = stack_obj;`.
fn entry_let(tokens: &[Token], b: &Body) -> Option<(usize, bool)> {
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(x)) if x == w);
    let s = b.open + 1;
    let mutable = ident(s + 1, "mut");
    let n = s + 1 + usize::from(mutable);
    (ident(s, "let")
        && matches!(kind(n), Some(K::Ident(_)))
        && kind(n + 1) == Some(&K::Colon)
        && ident(n + 2, "Object")
        && kind(n + 3) == Some(&K::Assign)
        && ident(n + 4, CURSOR)
        && kind(n + 5) == Some(&K::Semicolon))
    .then_some((n, mutable))
}

/// The rewrites taking each tree's entry handle (`let [mut] obj: Object = stack_obj;` as its
/// body's first statement) as a `#[stack_obj] [mut] obj: Object` parameter, one group per
/// tree: each call of it, in a body binding a handle of that name before the call, passes
/// that handle. A tree named anywhere but in such a call keeps its `let`.
pub(super) fn entry_param_groups(text: &str, skip: &BTreeSet<String>) -> Vec<Vec<Rewrite>> {
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let bodies = bodies(&tokens);
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    let ident = |k: usize, w: &str| matches!(kind(k), Some(K::Ident(x)) if x == w);
    let at = |k: usize| offsets.of(&tokens[k]);
    let raw_names: Vec<&str> = tokens
        .iter()
        .filter_map(|t| match &t.kind {
            K::RawBlock(code) => Some(code.as_str()),
            _ => None,
        })
        .collect();
    let mut out = Vec::new();
    'tree: for b in &bodies {
        if !b.tree
            || skip.contains(&b.name)
            || raw_names.iter().any(|c| {
                c.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
                    .any(|w| w == b.name)
            })
        {
            continue;
        }
        // `let [mut] H : Object = stack_obj ;` first in the body.
        let s = b.open + 1;
        let Some((n, mutable)) = entry_let(&tokens, b) else {
            continue;
        };
        let Some(K::Ident(handle)) = kind(n) else {
            continue;
        };
        let (po, pc) = b.params;
        if tokens[po..pc]
            .iter()
            .any(|t| matches!(&t.kind, K::Ident(x) if x == CURSOR))
        {
            continue;
        }
        let Some(start) = at(s) else { continue };
        let Some(end) = token_end(&offsets, &tokens[n + 5]) else {
            continue;
        };
        let line_start = text[..start].rfind('\n').map_or(0, |i| i + 1);
        let line_end = text[end..].find('\n').map_or(text.len(), |i| end + i + 1);
        if !text[line_start..start].trim().is_empty() || !text[end..line_end].trim().is_empty() {
            continue;
        }
        let Some(pc_at) = at(pc) else { continue };
        let comma = if pc > po + 1 { ", " } else { "" };
        let mut group = vec![
            Rewrite {
                range: line_start..line_end,
                text: String::new(),
            },
            Rewrite {
                range: pc_at..pc_at,
                text: format!(
                    "{comma}#[stack_obj] {}{handle}: Object",
                    if mutable { "mut " } else { "" }
                ),
            },
        ];
        // Every other token naming the tree: a call `NAME(..)` in a body binding the handle's
        // name as a handle before it.
        for (k, t) in tokens.iter().enumerate() {
            if k == b.fn_tok + 1 || !matches!(&t.kind, K::Ident(x) if *x == b.name) {
                continue;
            }
            // A path's `other::NAME(..)` is another item's.
            if kind(k + 1) != Some(&K::LParen) || kind(k.wrapping_sub(1)) == Some(&K::ColonColon) {
                continue 'tree;
            }
            let Some(caller) = bodies.iter().find(|c| c.open < k && k < c.close) else {
                continue 'tree;
            };
            if skip.contains(&caller.name) {
                continue 'tree;
            }
            let (cpo, cpc) = caller.params;
            // A `let` binding is in scope at the call when no block closes between them.
            let in_scope = |j: usize| {
                let mut depth = 0i32;
                tokens[j..k].iter().all(|t| {
                    match t.kind {
                        K::LBrace => depth += 1,
                        K::RBrace => depth -= 1,
                        _ => {}
                    }
                    depth >= 0
                })
            };
            let bound_before = (cpo..k).any(|j| {
                ident(j, handle)
                    && ((j < cpc && kind(j + 1) == Some(&K::Colon) && ident(j + 2, "Object"))
                        || (ident(j - 1, "let") || (ident(j - 1, "mut") && ident(j - 2, "let")))
                            && kind(j + 1) == Some(&K::Colon)
                            && ident(j + 2, "Object")
                            && in_scope(j))
            });
            if !bound_before {
                continue 'tree;
            }
            let Some(close) = paren_close(&tokens, k + 1) else {
                continue 'tree;
            };
            // The handle goes after the last argument, or before a closing `temps(..)` (the
            // staged temps come last); after a trailing `,` it needs none of its own.
            let mut depth = 0i32;
            let last_arg = (k + 2..close)
                .filter(|&j| {
                    let starts = depth == 0
                        && (j == k + 2 || kind(j - 1) == Some(&K::Comma))
                        && kind(j) != Some(&K::Comma);
                    match tokens[j].kind {
                        K::LParen | K::LBracket | K::LBrace => depth += 1,
                        K::RParen | K::RBracket | K::RBrace => depth -= 1,
                        _ => {}
                    }
                    starts
                })
                .last();
            let rewrite = match last_arg {
                Some(j) if ident(j, "temps") => {
                    let Some(j_at) = at(j) else { continue 'tree };
                    Rewrite {
                        range: j_at..j_at,
                        text: format!("{handle}, "),
                    }
                }
                _ => {
                    let Some(close_at) = at(close) else {
                        continue 'tree;
                    };
                    let comma = if close == k + 2 {
                        ""
                    } else if kind(close - 1) == Some(&K::Comma) {
                        " "
                    } else {
                        ", "
                    };
                    Rewrite {
                        range: close_at..close_at,
                        text: format!("{comma}{handle}"),
                    }
                }
            };
            group.push(rewrite);
        }
        group.sort_by_key(|r| (r.range.start, r.range.end));
        if group
            .windows(2)
            .any(|w| w[0].range.end > w[1].range.start || w[0].range == w[1].range)
        {
            continue;
        }
        out.push(group);
    }
    out
}

/// `text` without each `allow(negated_comparison)` line of the lift's own
/// ([`Model::allow_kept_negations`]) the lint reports stale: a compare that names the cursor's
/// handle where it named the register is not one the lint reports.
fn drop_stale_negation_allows(text: String) -> String {
    use sims_antics_lint::{NEGATED_COMPARISON, STALE_LINT_ALLOW, lint_v2_no_byte_trials};
    let allow = format!(
        "// antics-lint: allow({NEGATED_COMPARISON}): the original's compare node, kept as it is"
    );
    if !text.contains(&allow) {
        return text;
    }
    let Ok(diags) = lint_v2_no_byte_trials(&text, "decompiled.antics") else {
        return text;
    };
    let stale: BTreeSet<usize> = diags
        .iter()
        .filter(|d| d.rule == STALE_LINT_ALLOW && d.message.contains(NEGATED_COMPARISON))
        .map(|d| d.line)
        .collect();
    if stale.is_empty() {
        return text;
    }
    text.split_inclusive('\n')
        .enumerate()
        .filter(|(n, line)| !(stale.contains(&(n + 1)) && line.trim() == allow))
        .map(|(_, line)| line)
        .collect()
}

/// One body's findings of a rule a handle's rewrite may add, each `(rule, message)` (the
/// message names the binding) with how often it is reported.
pub(super) type BodyFindings = BTreeMap<(String, String), usize>;

/// The findings of `text` a handle's rewrite may add (a local never read, a needless `mut`,
/// an `unsafe` block left needing none), by the body holding them. A `mut` the rewrite leaves
/// missing the compiler refuses.
pub(super) fn handle_findings(text: &str) -> Option<BTreeMap<String, BodyFindings>> {
    use sims_antics_lint::{NEEDLESS_MUT, UNUSED_DECL, UNUSED_UNSAFE};
    let diags = sims_antics_lint::lint_v2_no_byte_trials(text, "decompiled.antics").ok()?;
    let tokens = tokenize(text).ok()?;
    let bodies = bodies(&tokens);
    let mut out: BTreeMap<String, BodyFindings> = BTreeMap::new();
    for d in diags {
        if !((d.rule == UNUSED_DECL && d.message.ends_with("is never read"))
            || d.rule == NEEDLESS_MUT
            || d.rule == UNUSED_UNSAFE)
        {
            continue;
        }
        // The body whose lines hold the warning's (the rewrites touch no other).
        if let Some(body) = bodies
            .iter()
            .find(|b| tokens[b.fn_tok].span.line <= d.line && d.line <= tokens[b.close].span.line)
        {
            *out.entry(body.name.clone())
                .or_default()
                .entry((d.rule.to_owned(), d.message.clone()))
                .or_default() += 1;
        }
    }
    Some(out)
}

/// The bodies of `after` reporting a finding more often than in `before`: a rewrite that
/// clears one finding and adds another in the same body is still a new finding.
pub(super) fn new_findings(
    before: &BTreeMap<String, BodyFindings>,
    after: &BTreeMap<String, BodyFindings>,
) -> Vec<String> {
    after
        .iter()
        .filter(|(name, found)| {
            found.iter().any(|(key, n)| {
                before
                    .get(*name)
                    .and_then(|b| b.get(key))
                    .is_none_or(|b| n > b)
            })
        })
        .map(|(name, _)| name.clone())
        .collect()
}

impl Model {
    /// The final `text` with each body's cursor written through a `mut` handle
    /// ([`mut_cursor_groups`], else its writes alone: [`mut_cursor_write_groups`]), then each
    /// tree's entry handle as a parameter its callers pass ([`entry_param_groups`]), where the
    /// object still builds `recompiled`'s bytes (both modes): tried together, then in halves.
    /// A body the rewrites leave a new lint finding in ([`handle_findings`]) keeps its cursor.
    pub(super) fn mut_cursors(&self, text: String, recompiled: &RecompiledFile) -> String {
        if !text.contains(CURSOR) {
            return text;
        }
        let out = self.mut_cursor_rounds(text.clone(), recompiled);
        if out == text {
            out
        } else {
            drop_stale_negation_allows(out)
        }
    }

    fn mut_cursor_rounds(&self, text: String, recompiled: &RecompiledFile) -> String {
        let round = |text: String, groups: Vec<Vec<Rewrite>>| -> String {
            if groups.is_empty() {
                return text;
            }
            let ok = |g: &[Vec<Rewrite>]| {
                self.same_bytes(&apply_groups(&text, g), &recompiled.iff_bytes)
            };
            let kept = keep_joint(&groups, &ok, MUT_CURSOR_BUILDS);
            if kept.is_empty() {
                text
            } else {
                apply_groups(&text, &kept)
            }
        };
        let rounds = |skip: &BTreeSet<String>| {
            let full = round(text.clone(), mut_cursor_groups(&text, skip));
            let writes = round(full.clone(), mut_cursor_write_groups(&full, skip));
            round(writes.clone(), entry_param_groups(&writes, skip))
        };
        // A body the lint then reports a local of never read, or a `mut` of needless or
        // missing (a handle's writes miscounted), keeps its cursor the register's; once more
        // for a body a skipped one changed.
        let Some(before) = handle_findings(&text) else {
            return text;
        };
        let mut skip = BTreeSet::new();
        for _ in 0..3 {
            let out = rounds(&skip);
            let Some(after) = handle_findings(&out) else {
                return text;
            };
            let new = new_findings(&before, &after);
            if new.is_empty() {
                return out;
            }
            skip.extend(new);
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rewritten(text: &str) -> String {
        apply_groups(text, &mut_cursor_groups(text, &BTreeSet::new()))
    }

    #[test]
    fn a_body_moving_its_cursor_writes_a_mut_handle() {
        let text = "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        stack_obj = self.a;\n        stack_obj.attr[1] = 2;\n        stack_obj = stack_obj.hand;\n        if !SetToNext::part().step(&mut stack_obj) {\n            return;\n        }\n        let obj: Object = 3;\n        obj.attr[2] = 1;\n    }\n}\n";
        assert_eq!(
            rewritten(text),
            "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        let mut obj: Object = self.a;\n        obj.attr[1] = 2;\n        obj = obj.hand;\n        if !SetToNext::part().step(&mut obj) {\n            return;\n        }\n        obj = 3;\n        obj.attr[2] = 1;\n    }\n}\n"
        );
    }

    #[test]
    fn a_body_entered_with_its_object_takes_a_mut_parameter() {
        let text = "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self, p0: i16) {\n        let obj: Object = stack_obj;\n        obj.attr[1] = p0;\n        stack_obj = 4;\n        obj.attr[2] = 1;\n    }\n    #[bhav(id = 4097)]\n    fn g(&mut self) {\n        let obj: Object = stack_obj;\n        obj.attr[1] = 1;\n        stack_obj = 4;\n        obj.attr[2] = 1;\n    }\n    #[bhav(id = 4098)]\n    fn h(&mut self) {\n        self.g();\n    }\n}\n";
        assert_eq!(
            rewritten(text),
            "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self, p0: i16, #[stack_obj] mut obj: Object) {\n        obj.attr[1] = p0;\n        obj = 4;\n        obj.attr[2] = 1;\n    }\n    #[bhav(id = 4097)]\n    fn g(&mut self) {\n        let mut obj: Object = stack_obj;\n        obj.attr[1] = 1;\n        obj = 4;\n        obj.attr[2] = 1;\n    }\n    #[bhav(id = 4098)]\n    fn h(&mut self) {\n        self.g();\n    }\n}\n"
        );
    }

    #[test]
    fn a_stack_obj_parameter_becomes_mut() {
        let text = "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self, #[stack_obj] obj: Object) {\n        obj.attr[1] = 1;\n        stack_obj = obj.hand;\n        let obj: Object = stack_obj;\n        obj.attr[1] = 2;\n    }\n}\n";
        assert_eq!(
            rewritten(text),
            "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self, #[stack_obj] mut obj: Object) {\n        obj.attr[1] = 1;\n        obj = obj.hand;\n        obj.attr[1] = 2;\n    }\n}\n"
        );
    }

    #[test]
    fn bodies_binding_the_name_otherwise_stay() {
        for text in [
            // Written only.
            "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        stack_obj = 3;\n        self.g();\n    }\n}\n",
            // A local of the name.
            "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        let obj = 3;\n        stack_obj = obj;\n        stack_obj.attr[1] = 1;\n    }\n}\n",
            // A pattern binding the name its handles have.
            "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        let obj: Object = 1;\n        obj.attr[1] = 1;\n        if let Some(obj: Object) = find_best_object(2) {\n            obj.attr[1] = 2;\n        }\n        stack_obj = 4;\n    }\n}\n",
            // A raw block spelling the cursor.
            "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        stack_obj = 3;\n        stack_obj.attr[1] = 1;\n        raw {\n            stack_obj\n        }\n    }\n}\n",
        ] {
            assert_eq!(rewritten(text), text, "{text}");
        }
    }

    #[test]
    fn an_entry_handle_its_callers_pass_is_a_parameter() {
        let text = "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self, p0: i16) {\n        let mut obj: Object = stack_obj;\n        obj.attr[1] = p0;\n        obj = 4;\n    }\n    #[bhav(id = 4097)]\n    fn g(&mut self, #[stack_obj] obj: Object) {\n        self.f(1);\n    }\n    #[bhav(id = 4098)]\n    fn h(&mut self) {\n        let obj: Object = stack_obj;\n        self.g();\n    }\n}\n";
        let groups = entry_param_groups(text, &BTreeSet::new());
        // A tree skipped, or whose caller is, keeps its `let`.
        assert_eq!(groups.len(), 2);
        assert_eq!(entry_param_groups(text, &["h".to_owned()].into()).len(), 1);
        assert_eq!(
            entry_param_groups(text, &["g".to_owned(), "h".to_owned()].into()).len(),
            0
        );
        assert_eq!(
            apply_groups(text, &groups),
            "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self, p0: i16, #[stack_obj] mut obj: Object) {\n        obj.attr[1] = p0;\n        obj = 4;\n    }\n    #[bhav(id = 4097)]\n    fn g(&mut self, #[stack_obj] obj: Object) {\n        self.f(1, obj);\n    }\n    #[bhav(id = 4098)]\n    fn h(&mut self, #[stack_obj] obj: Object) {\n        self.g();\n    }\n}\n"
        );
    }

    #[test]
    fn an_entry_handle_goes_where_its_call_takes_it() {
        let callee = "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self, p0: i16) {\n        let mut obj: Object = stack_obj;\n        obj.attr[1] = p0;\n        obj = 4;\n    }\n    #[bhav(id = 4097)]\n    fn g(&mut self, #[stack_obj] obj: Object) {\n";
        let promoted = |call: &str| {
            let text = format!("{callee}        {call}\n    }}\n}}\n");
            let groups = entry_param_groups(&text, &BTreeSet::new());
            let out = apply_groups(&text, &groups);
            out.lines()
                .find(|l| l.contains("self.f("))
                .map(|l| l.trim().to_owned())
                .filter(|_| !groups.is_empty())
        };
        assert_eq!(promoted("self.f(1);").as_deref(), Some("self.f(1, obj);"));
        // After a trailing `,`; before the staged `temps(..)`, which come last.
        assert_eq!(promoted("self.f(1,);").as_deref(), Some("self.f(1, obj);"));
        assert_eq!(
            promoted("self.f(temps(42));").as_deref(),
            Some("self.f(obj, temps(42));")
        );
        // Another item's `f`, and a handle bound in a block closed before the call.
        let path = format!("{callee}        other::f(1);\n    }}\n}}\n");
        assert!(entry_param_groups(&path, &BTreeSet::new()).is_empty());
        let scoped = "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self, p0: i16) {\n        let mut obj: Object = stack_obj;\n        obj.attr[1] = p0;\n        obj = 4;\n    }\n    #[bhav(id = 4097)]\n    fn g(&mut self) {\n        if self.c == 1 {\n            let obj: Object = stack_obj;\n            obj.attr[1] = 1;\n        }\n        self.f(1);\n    }\n}\n";
        assert!(entry_param_groups(scoped, &BTreeSet::new()).is_empty());
    }

    #[test]
    fn a_body_whose_reads_a_builtin_moves_writes_through_the_handle_alone() {
        let text = "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        stack_obj = 0;\n        while find_best_object(2) {\n            if stack_obj.attr[1] == 1 {\n                stack_obj = self.a;\n                if !SetToNext::part().step(&mut stack_obj) {\n                    return;\n                }\n            }\n        }\n    }\n}\n";
        assert_eq!(
            apply_groups(text, &mut_cursor_write_groups(text, &BTreeSet::new())),
            "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        let mut obj: Object = 0;\n        while find_best_object(2) {\n            if stack_obj.attr[1] == 1 {\n                obj = self.a;\n                if !SetToNext::part().step(&mut obj) {\n                    return;\n                }\n            }\n        }\n    }\n}\n"
        );
        // Written and never read by name: the full rewrite leaves it, the writes' takes it
        // (where the lint does not then report it never read, [`Model::mut_cursors`]).
        let unread = "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        stack_obj = 3;\n        self.g();\n        stack_obj = 4;\n        self.g();\n    }\n}\n";
        assert!(!mut_cursor_write_groups(unread, &BTreeSet::new()).is_empty());
        assert!(mut_cursor_groups(unread, &BTreeSet::new()).is_empty());
        // A constant that is no object stays the register's.
        let constant = "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        stack_obj = Kind::E9;\n        self.g();\n        stack_obj = self.a;\n        stack_obj.attr[1] = 2;\n        stack_obj = stack_obj.hand;\n        stack_obj.attr[1] = 3;\n    }\n}\n";
        assert_eq!(
            apply_groups(constant, &mut_cursor_groups(constant, &BTreeSet::new())),
            "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        stack_obj = Kind::E9;\n        self.g();\n        let mut obj: Object = self.a;\n        obj.attr[1] = 2;\n        obj = obj.hand;\n        obj.attr[1] = 3;\n    }\n}\n"
        );
        // `&mut stack_obj.attr[7]` writes no handle.
        let field = "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        stack_obj = self.a;\n        if !inc_lt(&mut stack_obj.attr[7], 6) {\n            stack_obj.attr[7] = 1;\n        }\n    }\n}\n";
        assert!(mut_cursor_groups(field, &BTreeSet::new()).is_empty());
        assert!(mut_cursor_write_groups(field, &BTreeSet::new()).is_empty());
        // Written once and never read: nothing to make `mut`.
        let once = "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        stack_obj = 3;\n        self.g();\n    }\n}\n";
        assert!(mut_cursor_write_groups(once, &BTreeSet::new()).is_empty());
    }

    #[test]
    fn handle_findings_name_their_bodies() {
        let text = "#[derive(Default)]\nstruct A {\n    a: i16,\n}\n\nimpl Object for A {\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x0000_0001;\n}\n\nimpl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        let mut obj: Object = 3;\n        self.g();\n        obj = 4;\n        self.g();\n    }\n\n    #[bhav(id = 4097)]\n    fn g(&mut self) {\n        let x = 1;\n        self.a = 2;\n    }\n}\n";
        let found = handle_findings(text).expect("lint");
        assert_eq!(found.keys().collect::<Vec<_>>(), ["f", "g"]);
        assert!(
            found.values().all(|f| f.values().sum::<usize>() == 1),
            "{found:?}"
        );
    }

    #[test]
    fn a_finding_cleared_does_not_pay_for_another() {
        // The rewrite clears an `unused_decl` and adds a `needless_mut` in the same body: as
        // many findings as before, but a new one (Wave 6C-2 review).
        let one = |rule: &str, message: &str| -> BTreeMap<String, BodyFindings> {
            [(
                "f".to_owned(),
                [((rule.to_owned(), message.to_owned()), 1)].into(),
            )]
            .into()
        };
        let before = one("unused_decl", "local `obj` is never read");
        let after = one(
            "needless_mut",
            "`obj` is never written after its declaration",
        );
        assert_eq!(new_findings(&before, &after), ["f"]);
        assert!(new_findings(&before, &before).is_empty());
        // An `unsafe` block the rewrite leaves needing none is a finding too.
        let text = "#[derive(Default)]\nstruct A {\n    a: i16,\n}\n\nimpl Object for A {\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x0000_0001;\n}\n\nimpl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        stack_obj = self.a;\n        unsafe {\n            stack_obj = 7;\n            stack_obj.attr[2] = 3;\n        }\n    }\n}\n";
        let rewritten = rewritten(text);
        assert!(rewritten.contains("            obj = 7;\n"), "{rewritten}");
        let before = handle_findings(text).expect("lint");
        let after = handle_findings(&rewritten).expect("lint");
        assert_eq!(new_findings(&before, &after), ["f"], "{after:?}");
    }

    #[test]
    fn a_body_binding_the_name_by_pattern_takes_another() {
        let text = "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        if let Some(obj: Object) = find_best_object(2) {\n            obj.attr[1] = 2;\n        }\n        stack_obj = self.a;\n        stack_obj.attr[1] = 1;\n        stack_obj = 4;\n        stack_obj.attr[1] = 1;\n    }\n}\n";
        assert_eq!(
            rewritten(text),
            "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        if let Some(obj: Object) = find_best_object(2) {\n            obj.attr[1] = 2;\n        }\n        let mut obj_1: Object = self.a;\n        obj_1.attr[1] = 1;\n        obj_1 = 4;\n        obj_1.attr[1] = 1;\n    }\n}\n"
        );
    }

    #[test]
    fn a_stale_negation_allow_goes() {
        let text = "#[derive(Default)]\nstruct A {\n    a: i16,\n}\n\nimpl Object for A {\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x0000_0001;\n}\n\nimpl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) -> bool {\n        // antics-lint: allow(negated_comparison): the original's compare node, kept as it is\n        if self.a == 1 {\n            return false;\n        }\n        true\n    }\n}\n";
        assert_eq!(
            drop_stale_negation_allows(text.to_owned()),
            text.replace("        // antics-lint: allow(negated_comparison): the original's compare node, kept as it is\n", "")
        );
    }

    #[test]
    fn walk_bodies_keep_their_cursor() {
        let text = "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        stack_obj = self.a;\n        stack_obj.attr[1] = 2;\n        for obj in SetToNext::part() {\n            obj.attr[1] = 3;\n        }\n        stack_obj = 2;\n    }\n}\n";
        assert_eq!(
            rewritten(text),
            "impl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) {\n        let mut obj: Object = self.a;\n        obj.attr[1] = 2;\n        for obj in SetToNext::part() {\n            obj.attr[1] = 3;\n        }\n        obj = 2;\n    }\n}\n"
        );
    }
}
