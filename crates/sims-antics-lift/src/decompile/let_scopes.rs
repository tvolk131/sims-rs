//! Behavioral lifts: each uninitialized `let [mut] x: T;` declared where every use of `x` is
//! (Wave 6C-2; pinned declarations and any one-word type, Wave 7B-2).
//!
//! [`Model::sink_lets`] moves a declaration onto its first assignment only where the bytes
//! stay the same, so a declaration that would pass another keeps its place (the order numbers
//! the locals). The behavioral relation does not observe frame storage, so here a
//! declaration moves into the innermost block that holds every use of its local (the lowest
//! common ancestor of the uses' statements), right before the first statement there that
//! uses it, and fuses with that statement when it is a plain assignment (`let mut x: i16; ..
//! x = v;` is `let mut x = v;`). Each move is kept where its tree's proof holds
//! ([`Model::behavioral_fixes_in`]).
//!
//! A move into a loop's body would give the local a fresh value each time round: it is taken
//! only when the statement it lands before assigns the local first (it is not live across
//! the loop's back edge). A closure body, an `if` used as a value and any block that is not a
//! statement list are never landed in; a `match`'s arm block is. A `#[slot(N)]` pin on the
//! declaration's line, or a `#[temp(k)]` binding on the line before, moves with it (the local
//! keeps its storage). A fused `i16` declaration takes its value's type unless a call takes
//! the local bare, and any other keeps its own (`let o: ObjectId = v;`). A declaration with
//! any other attribute, a name declared twice in its function, or a name a `raw { }` block
//! spells stays.

use super::*;
use sims_antics::v2::lexer::{Token, TokenKind as K, tokenize};
use sims_antics_lint::{Applicability, LintFix, TextEdit};

/// What a `{` opens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// A function's body.
    Fn,
    /// A statement list run once each time it is entered (`if`, `else`, a labelled block,
    /// `unsafe`, a `match` arm's block).
    Block,
    /// A loop's body (`loop`, `while`, `for`).
    Loop,
    /// A `match`'s arms: no statement list.
    Arms,
    /// Anything else (a closure, an `if` used as a value, an item): never landed in.
    Opaque,
}

struct Block {
    kind: Kind,
    parent: Option<usize>,
    /// The token of its `{`.
    open: usize,
    /// The first token of each of its statements.
    starts: Vec<usize>,
}

/// The blocks of `tokens`, and the innermost block each token is in.
struct Blocks {
    blocks: Vec<Block>,
    of: Vec<Option<usize>>,
}

fn word(t: Option<&Token>, w: &str) -> bool {
    matches!(t.map(|t| &t.kind), Some(K::Ident(x)) if x == w)
}

impl Blocks {
    fn new(tokens: &[Token]) -> Self {
        let mut blocks: Vec<Block> = Vec::new();
        let mut of = vec![None; tokens.len()];
        // The open blocks; per open block, its paren depth and the keyword its next `{` opens.
        let mut stack: Vec<usize> = Vec::new();
        let mut parens: Vec<i32> = vec![0];
        let mut pending: Vec<Option<&'static str>> = vec![None];
        // Whether the token after a `}` that closed a statement-ending child may start one.
        let mut after_close = false;
        // Whether the block the last `}` closed was a value's (an `else` after it is too).
        let mut closed_opaque = false;
        for (i, t) in tokens.iter().enumerate() {
            let top = stack.last().copied();
            of[i] = top;
            let level = parens.len() - 1;
            let prev = i.checked_sub(1).map(|p| &tokens[p].kind);
            // A statement starts here?
            if let Some(b) = top
                && parens[level] == 0
                && matches!(blocks[b].kind, Kind::Fn | Kind::Block | Kind::Loop)
            {
                let starts_stmt = matches!(
                    &t.kind,
                    K::Ident(_) | K::Label(_) | K::HashBracket | K::RawBlock(_) | K::LBrace
                ) && !word(Some(t), "else")
                    && (i == blocks[b].open + 1
                        || matches!(prev, Some(K::Semicolon | K::RawBlock(_)))
                        || (matches!(prev, Some(K::RBrace)) && after_close));
                if starts_stmt {
                    blocks[b].starts.push(i);
                }
            }
            after_close = false;
            match &t.kind {
                // `#[` opens a bracket its `]` closes.
                K::LParen | K::LBracket | K::HashBracket => parens[level] += 1,
                K::RParen | K::RBracket => parens[level] -= 1,
                K::Ident(w) if parens[level] == 0 => {
                    let w = w.as_str();
                    if ["if", "while", "for", "loop", "match", "fn", "unsafe"].contains(&w) {
                        // An `if` that is not a statement's own (`x = if c { .. }`) opens
                        // value blocks.
                        let stmt_if = w != "if"
                            || top.is_some_and(|b| blocks[b].starts.last() == Some(&i))
                            || (matches!(prev, Some(K::Ident(p)) if p == "else")
                                && pending[level] == Some("else"));
                        pending[level] = Some(match w {
                            "if" if stmt_if => "if",
                            "if" => "value",
                            "while" | "for" | "loop" => "loop",
                            other => {
                                if other == "match" {
                                    "match"
                                } else if other == "fn" {
                                    "fn"
                                } else {
                                    "unsafe"
                                }
                            }
                        });
                    } else if w == "else" {
                        // The `else` of an `if` used as a value opens a value block too.
                        pending[level] = Some(if closed_opaque { "value" } else { "else" });
                    }
                }
                K::LBrace => {
                    let kind = if parens[level] != 0 {
                        Kind::Opaque
                    } else {
                        match prev {
                            Some(K::FatArrow) => Kind::Block,
                            Some(K::Colon)
                                if matches!(
                                    i.checked_sub(2).map(|p| &tokens[p].kind),
                                    Some(K::Label(_))
                                ) =>
                            {
                                Kind::Block
                            }
                            Some(K::Pipe) | Some(K::OrOr) => Kind::Opaque,
                            _ => match pending[level] {
                                Some("if" | "else" | "unsafe") => Kind::Block,
                                Some("loop") => Kind::Loop,
                                Some("match") => Kind::Arms,
                                Some("fn") => Kind::Fn,
                                // A bare block statement.
                                None if top
                                    .is_some_and(|b| blocks[b].starts.last() == Some(&i)) =>
                                {
                                    Kind::Block
                                }
                                _ => Kind::Opaque,
                            },
                        }
                    };
                    pending[level] = None;
                    blocks.push(Block {
                        kind,
                        parent: top,
                        open: i,
                        starts: Vec::new(),
                    });
                    stack.push(blocks.len() - 1);
                    parens.push(0);
                    pending.push(None);
                }
                K::RBrace => {
                    closed_opaque = false;
                    if let Some(b) = stack.pop() {
                        closed_opaque = blocks[b].kind == Kind::Opaque;
                        parens.pop();
                        pending.pop();
                    }
                    // A statement ends with its last block unless `else` or an operator
                    // follows (`x = match y { .. };` ends at its `;`).
                    after_close = true;
                }
                K::Semicolon if parens[level] == 0 => pending[level] = None,
                _ => {}
            }
        }
        Self { blocks, of }
    }

    /// The index of the statement of block `b` that token `tok` is in.
    fn stmt(&self, b: usize, tok: usize) -> Option<usize> {
        self.blocks[b]
            .starts
            .partition_point(|&s| s <= tok)
            .checked_sub(1)
    }

    /// The statement lists token `tok` is in, outermost first: each block (from its function's
    /// body down) and the index of its statement holding `tok`. A token in an opaque block
    /// counts as its opener's; a `match`'s arms are part of the statement holding the
    /// `match`. `None` outside a function.
    fn chain(&self, tok: usize) -> Option<Vec<(usize, usize)>> {
        let mut out = Vec::new();
        let mut at = tok;
        let mut b = self.of[tok]?;
        loop {
            let block = &self.blocks[b];
            match block.kind {
                Kind::Opaque => out.clear(),
                Kind::Arms => {}
                Kind::Fn | Kind::Block | Kind::Loop => out.push((b, self.stmt(b, at)?)),
            }
            if block.kind == Kind::Fn {
                break;
            }
            at = block.open;
            b = block.parent?;
        }
        out.reverse();
        Some(out)
    }

    /// The function body block holding token `tok`.
    fn function(&self, tok: usize) -> Option<usize> {
        let mut b = self.of[tok]?;
        while self.blocks[b].kind != Kind::Fn {
            b = self.blocks[b].parent?;
        }
        Some(b)
    }
}

/// The byte range of the line holding byte `at`, its newline included.
fn line_of(text: &str, at: usize) -> std::ops::Range<usize> {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i + 1);
    start..end
}

/// One declaration's move: the edits of its own (the declaration's line left out, a fusion)
/// and the line it lands on (`None` for a fusion).
struct Sink {
    edits: Vec<TextEdit>,
    insert: Option<(usize, String)>,
}

/// The fixes moving each uninitialized `[#[slot(N)]] let [mut] x: T;` of `text` into the innermost block
/// holding every use of `x` (the module doc). Declarations landing before the same statement
/// are one fix, in their order.
pub(super) fn let_scope_sinks(text: &str) -> Vec<LintFix> {
    let Ok(tokens) = tokenize(text) else {
        return Vec::new();
    };
    let offsets = TokenOffsets::new(text);
    let blocks = Blocks::new(&tokens);
    let ident = |k: usize| match tokens.get(k).map(|t| &t.kind) {
        Some(K::Ident(x)) => Some(x.as_str()),
        _ => None,
    };
    // Each function's tokens, by its body block.
    let mut fn_end: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, t) in tokens.iter().enumerate() {
        if t.kind == K::RBrace
            && let Some(b) = blocks.of[i]
            && blocks.blocks[b].kind == Kind::Fn
        {
            fn_end.insert(b, i);
        }
    }
    let mut sinks: Vec<Sink> = Vec::new();
    for d in 0..tokens.len() {
        // `let [mut] x : i16 ;` as a statement of its own.
        if ident(d) != Some("let") {
            continue;
        }
        let Some(b) = blocks.of[d] else { continue };
        // A `#[slot(N)]` pin or `#[temp(k)]` binding right before it moves with it: the
        // local keeps its storage.
        let pinned = d >= 6
            && tokens[d - 6].kind == K::HashBracket
            && matches!(ident(d - 5), Some("slot" | "temp"))
            && tokens[d - 4].kind == K::LParen
            && matches!(tokens[d - 3].kind, K::Int(_))
            && tokens[d - 2].kind == K::RParen
            && tokens[d - 1].kind == K::RBracket;
        let stmt = if pinned { d - 6 } else { d };
        if !blocks.blocks[b].starts.contains(&stmt) {
            continue;
        }
        let mutable = ident(d + 1) == Some("mut");
        let n = d + 1 + usize::from(mutable);
        let Some(name) = ident(n) else { continue };
        let Some(ty) = ident(n + 2) else { continue };
        if !(tokens.get(n + 1).map(|t| &t.kind) == Some(&K::Colon)
            && tokens.get(n + 3).map(|t| &t.kind) == Some(&K::Semicolon))
        {
            continue;
        }
        let decl = Decl {
            stmt,
            d,
            n,
            name,
            ty,
            mutable,
        };
        let Some(sink) = sink_of(text, &tokens, &offsets, &blocks, &fn_end, &decl) else {
            continue;
        };
        sinks.push(sink);
    }
    // One fix per landing line.
    let mut fixes: Vec<LintFix> = Vec::new();
    let mut by_line: BTreeMap<usize, usize> = BTreeMap::new();
    for s in sinks {
        match s.insert {
            Some((at, line)) => match by_line.get(&at) {
                Some(&k) => {
                    let fix = &mut fixes[k];
                    fix.edits.extend(s.edits);
                    if let Some(e) = fix.edits.iter_mut().find(|e| e.start == at && e.end == at) {
                        e.replacement.push_str(&line);
                    }
                }
                None => {
                    let mut edits = s.edits;
                    edits.push(TextEdit {
                        start: at,
                        end: at,
                        replacement: line,
                    });
                    by_line.insert(at, fixes.len());
                    fixes.push(LintFix {
                        edits,
                        imports: Vec::new(),
                        applicability: Applicability::MachineApplicable,
                    });
                }
            },
            None => fixes.push(LintFix {
                edits: s.edits,
                imports: Vec::new(),
                applicability: Applicability::MachineApplicable,
            }),
        }
    }
    fixes
}

/// An uninitialized declaration `[#[slot(N)]] let [mut] name: ty;`, by its tokens.
struct Decl<'a> {
    /// Its first token (the pin's `#[`, or `let`).
    stmt: usize,
    /// Its `let`.
    d: usize,
    /// Its name.
    n: usize,
    name: &'a str,
    ty: &'a str,
    mutable: bool,
}

/// The primitives whose target is the cursor's object, as a chain's first word: what the
/// later `.on(o)` rewrite (`cursor_targets`) folds a move of the cursor into.
const CURSOR_PRIMITIVES: [&str; 6] = [
    "PushInteraction",
    "GoToRelative",
    "Route",
    "Rel",
    "look_towards",
    "notify_out_of_idle",
];

/// Whether statement `k` of a list (`starts`, each statement's first token) and the cursor
/// move right before it (bare or in `unsafe { }`) are one to the rewrites that follow: a
/// walk's reset `x = 0;` before its `while SetToNext::..` loop, or `stack_obj = ..;` before
/// a statement that can take the move as `.on(o)` (an expression, an `if`, a `return` or a
/// `let _ =`, whose chain starts with one of [`CURSOR_PRIMITIVES`]).
fn after_cursor_move(tokens: &[Token], starts: &[usize], k: usize) -> bool {
    let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
    let past_unsafe = |i: usize| {
        if word(tokens.get(i), "unsafe") && kind(i + 1) == Some(&K::LBrace) {
            i + 2
        } else {
            i
        }
    };
    let (Some(&prev), Some(&at)) = (starts.get(k.wrapping_sub(1)), starts.get(k)) else {
        return false;
    };
    let r = past_unsafe(prev);
    if !(matches!(kind(r), Some(K::Ident(_))) && kind(r + 1) == Some(&K::Assign)) {
        return false;
    }
    let w = past_unsafe(at);
    if matches!(kind(r + 2), Some(K::Int(0)))
        && kind(r + 3) == Some(&K::Semicolon)
        && word(tokens.get(w), "while")
        && word(tokens.get(w + 1), "SetToNext")
    {
        return true;
    }
    if word(tokens.get(r), "stack_obj") {
        let mut i = at;
        if word(tokens.get(i), "if") || word(tokens.get(i), "return") {
            i += 1;
        } else if word(tokens.get(i), "let") {
            if !(word(tokens.get(i + 1), "_") && kind(i + 2) == Some(&K::Assign)) {
                return false;
            }
            i += 3;
        }
        while matches!(kind(i), Some(K::Bang | K::LParen)) {
            i += 1;
        }
        return CURSOR_PRIMITIVES.iter().any(|p| word(tokens.get(i), p));
    }
    false
}

/// The [`Sink`] of the declaration `decl`, or `None` where it stays.
fn sink_of(
    text: &str,
    tokens: &[Token],
    offsets: &TokenOffsets,
    blocks: &Blocks,
    fn_end: &BTreeMap<usize, usize>,
    decl: &Decl<'_>,
) -> Option<Sink> {
    let &Decl {
        stmt,
        d,
        n,
        name,
        ty,
        mutable,
    } = decl;
    let f = blocks.function(d)?;
    let (open, close) = (blocks.blocks[f].open, *fn_end.get(&f)?);
    let is_name = |k: usize| matches!(&tokens[k].kind, K::Ident(x) if x == name);
    let spelled_raw = |k: usize| {
        matches!(&tokens[k].kind, K::RawBlock(code)
            if code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|w| w == name))
    };
    let mut uses = Vec::new();
    for k in open + 1..close {
        if spelled_raw(k) {
            return None;
        }
        if k == n || !is_name(k) {
            continue;
        }
        // A use before the declaration, or a second binding of the name.
        // `let x`, `let mut x`, `for x`, or a closure's parameter (`|x|`, `|a, x|`).
        let word_at = |j: usize, w: &str| matches!(&tokens[j].kind, K::Ident(x) if x == w);
        let binds = k > 0
            && (word_at(k - 1, "let")
                || word_at(k - 1, "for")
                || (word_at(k - 1, "mut") && k > 1 && word_at(k - 2, "let"))
                || (matches!(tokens[k - 1].kind, K::Pipe | K::Comma)
                    && tokens[open..k]
                        .iter()
                        .rev()
                        .take_while(|t| !matches!(t.kind, K::LBrace | K::Semicolon))
                        .any(|t| t.kind == K::Pipe)));
        if k < d || binds {
            return None;
        }
        uses.push(k);
    }
    let decl_chain = blocks.chain(d)?;
    let (decl_block, decl_stmt) = *decl_chain.last()?;
    let chains: Vec<Vec<(usize, usize)>> = uses
        .iter()
        .map(|&u| blocks.chain(u))
        .collect::<Option<_>>()?;
    let first = chains.first()?;
    // Every use is in a statement after the declaration's, in its block.
    let depth = decl_chain.len() - 1;
    for c in &chains {
        if c.len() <= depth || c[..depth] != decl_chain[..depth] || c[depth].0 != decl_block {
            return None;
        }
        if c[depth].1 <= decl_stmt {
            return None;
        }
    }
    // The innermost block every use's chain goes through, and the first statement there
    // holding one.
    let mut lca = depth;
    while chains.iter().all(|c| {
        c.len() > lca + 1
            && c[lca + 1].0 == first[lca + 1].0
            && chains.iter().all(|o| o[lca].1 == c[lca].1)
    }) {
        lca += 1;
    }
    let (land_block, _) = first[lca];
    let mut land_stmt = chains.iter().map(|c| c[lca].1).min()?;
    // A cursor move and the statement after it are one to the rewrites that follow: a walk
    // (`stack_obj = 0;` then `while SetToNext::X(..).step(..)` is `for obj in
    // SetToNext::X(..)`) or a target (`stack_obj = o;` then a primitive is its `.on(o)`).
    // Landing between them would part them, so the declaration lands before the move.
    if land_stmt > 0 && after_cursor_move(tokens, &blocks.blocks[land_block].starts, land_stmt) {
        land_stmt -= 1;
        if lca == depth && land_stmt <= decl_stmt {
            return None;
        }
    }
    let stmt_tok = blocks.blocks[land_block].starts[land_stmt];
    // The statement: `x = RHS;` with `x` nowhere in `RHS`, at the landing block's level?
    let stmt_end = blocks.blocks[land_block]
        .starts
        .get(land_stmt + 1)
        .copied()
        .unwrap_or_else(|| {
            // The block's `}`.
            let mut depth = 0i32;
            (blocks.blocks[land_block].open..tokens.len())
                .find(|&k| match tokens[k].kind {
                    K::LBrace => {
                        depth += 1;
                        false
                    }
                    K::RBrace => {
                        depth -= 1;
                        depth == 0
                    }
                    _ => false,
                })
                .unwrap_or(tokens.len())
        });
    let assigns_first = is_name(stmt_tok)
        && tokens.get(stmt_tok + 1).map(|t| &t.kind) == Some(&K::Assign)
        && tokens[stmt_end - 1].kind == K::Semicolon
        && !(stmt_tok + 1..stmt_end).any(&is_name);
    // Through a loop's body only onto a first assignment.
    let through_loop = first[depth + 1..=lca]
        .iter()
        .any(|&(b, _)| blocks.blocks[b].kind == Kind::Loop);
    if through_loop && !assigns_first {
        return None;
    }
    if lca == depth && land_stmt == decl_stmt + 1 && !assigns_first {
        return None;
    }
    // The declaration's line holds it alone, its attribute on it or on the line before.
    let let_at = offsets.of(&tokens[d])?;
    let let_line = line_of(text, let_at);
    let semi = offsets.of(&tokens[n + 3])?;
    // A declaration spread over lines (`let mut\n x: i16;`) stays.
    if semi >= let_line.end || !text[semi + 1..let_line.end].trim().is_empty() {
        return None;
    }
    let (decl_start, attr) = if stmt == d {
        (let_line.start, None)
    } else {
        let attr_at = offsets.of(&tokens[stmt])?;
        let attr_end = offsets.of(&tokens[d - 1])? + 1;
        let attr = &text[attr_at..attr_end];
        if attr_at >= let_line.start {
            // Only blanks between the attribute and its `let`: a comment there would be lost.
            if !text[attr_end..let_at].bytes().all(|b| b == b' ') {
                return None;
            }
            (let_line.start, Some((attr, true)))
        } else {
            let attr_line = line_of(text, attr_at);
            if attr_line.end != let_line.start || text[attr_line.clone()].trim() != attr {
                return None;
            }
            (attr_line.start, Some((attr, false)))
        }
    };
    if !text[decl_start..offsets.of(&tokens[stmt])?]
        .trim()
        .is_empty()
        || (attr.is_some_and(|(_, same_line)| !same_line)
            && !text[let_line.start..let_at].trim().is_empty())
    {
        return None;
    }
    let mut edits = vec![TextEdit {
        start: decl_start,
        end: let_line.end,
        replacement: String::new(),
    }];
    let kw = if mutable { "let mut" } else { "let" };
    // A fused `i16` declaration takes its value's type, unless the local is passed bare as an
    // argument (a primitive may need an `i16` local there, `FindLocation::local(x)`); any
    // other keeps its own.
    let passed = uses.iter().any(|&k| {
        matches!(tokens[k - 1].kind, K::LParen | K::Comma)
            && matches!(
                tokens.get(k + 1).map(|t| &t.kind),
                Some(K::RParen | K::Comma)
            )
    });
    let fused_ty = if ty == "i16" && !passed {
        String::new()
    } else {
        format!(": {ty}")
    };
    let at = offsets.of(&tokens[stmt_tok])?;
    let line = line_of(text, at);
    // A statement alone in an `unsafe { }` block on its line (the canonical layout of a block
    // of one statement) takes a declaration before that line, at the block's indent.
    let lead = &text[line.start..at];
    let wrapped = !assigns_first && lead.trim() == "unsafe {";
    let indent = if wrapped {
        &lead[..lead.len() - lead.trim_start().len()]
    } else {
        lead
    };
    // The attribute it carries, on its line (`#[slot(N)] `) or the line before.
    let pin = match attr {
        Some((attr, true)) => format!("{attr} "),
        Some((attr, false)) => format!("{attr}\n{indent}"),
        None => String::new(),
    };
    if attr.is_some_and(|(_, same_line)| !same_line) && !indent.trim().is_empty() {
        return None;
    }
    if assigns_first {
        edits.push(TextEdit {
            start: at,
            end: at + name.len(),
            replacement: format!("{pin}{kw} {name}{fused_ty}"),
        });
        return Some(Sink {
            edits,
            insert: None,
        });
    }
    if !indent.trim().is_empty() {
        return None;
    }
    Some(Sink {
        edits,
        insert: Some((line.start, format!("{indent}{pin}{kw} {name}: {ty};\n"))),
    })
}

impl Model {
    /// In behavioral mode, the final `text` with each uninitialized `let [mut] x: T;`
    /// declared where its uses are ([`let_scope_sinks`]), each kept as
    /// [`Self::behavioral_fixes_in`] keeps a relative rewrite (a tree's proof holds, no
    /// verdict gets worse, no lint rule that gates the lift reports more).
    pub(super) fn scope_lets(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !self.behavioral || !text.contains("let ") {
            return (text, recompiled, checks);
        }
        let fixes = let_scope_sinks(&text);
        self.behavioral_fixes_in(text, (recompiled, checks), cache, fixes, false, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sunk(body: &str) -> String {
        // An attribute before the function: its `#[ .. ]` is one bracket pair.
        let text = format!(
            "impl A {{\n    #[bhav(id = 1)]\n    fn f(&mut self) -> bool {{\n{body}    }}\n}}\n"
        );
        let fixes = let_scope_sinks(&text);
        let refs: Vec<&LintFix> = fixes.iter().collect();
        let out = sims_antics_lint::apply_fix_plan_raw(&text, &refs)
            .expect("apply")
            .source;
        out.strip_prefix("impl A {\n    #[bhav(id = 1)]\n    fn f(&mut self) -> bool {\n")
            .and_then(|s| s.strip_suffix("    }\n}\n"))
            .expect("frame")
            .to_owned()
    }

    #[test]
    fn a_declaration_moves_into_the_loop_that_assigns_it_first() {
        let body = "        let mut a: i16;\n        let mut b: i16;\n        let mut c = 0;\n        'l1: loop {\n            a = 0;\n            b = match self.x {\n                1 => 0,\n                _ => 2\n            };\n            loop {\n                if a == b {\n                    c = 1;\n                    continue 'l1;\n                }\n                b += 2;\n            }\n        }\n        true\n";
        assert_eq!(
            sunk(body),
            "        let mut c = 0;\n        'l1: loop {\n            let mut a = 0;\n            let mut b = match self.x {\n                1 => 0,\n                _ => 2\n            };\n            loop {\n                if a == b {\n                    c = 1;\n                    continue 'l1;\n                }\n                b += 2;\n            }\n        }\n        true\n"
        );
    }

    #[test]
    fn a_declaration_moves_before_its_first_use_in_the_common_block() {
        let body = "        let x: i16;\n        self.a = 1;\n        if self.b == 2 {\n            self.c = 3;\n            if self.d == 1 {\n                x = 4;\n            } else {\n                x = 5;\n            }\n            self.e = x;\n        }\n        true\n";
        assert_eq!(
            sunk(body),
            "        self.a = 1;\n        if self.b == 2 {\n            self.c = 3;\n            let x: i16;\n            if self.d == 1 {\n                x = 4;\n            } else {\n                x = 5;\n            }\n            self.e = x;\n        }\n        true\n"
        );
    }

    #[test]
    fn a_declaration_moves_before_a_one_line_unsafe_block_reading_it() {
        // The canonical layout's `unsafe { stmt; }` (v3.4 Wave 11B-1): the declaration goes
        // before the block's line.
        let body = "        let x: i16;\n        self.a = 1;\n        if self.b == 2 {\n            self.c = 3;\n            unsafe { self.e = x; }\n        }\n        true\n";
        assert_eq!(
            sunk(body),
            "        self.a = 1;\n        if self.b == 2 {\n            self.c = 3;\n            let x: i16;\n            unsafe { self.e = x; }\n        }\n        true\n"
        );
    }

    #[test]
    fn unprovable_moves_stay() {
        for body in [
            // Read before it is assigned each time round.
            "        let mut x: i16;\n        loop {\n            self.a = x;\n            x = 1;\n        }\n",
            // Assigned first only on some paths.
            "        let mut x: i16;\n        loop {\n            if self.a == 1 {\n                x = 1;\n            }\n            self.b = x;\n        }\n",
            // Its assignment reads it.
            "        let mut x: i16;\n        while self.a < 3 {\n            x = x + 1;\n        }\n",
            // Used in a closure only: the closure's statement is the landing place.
            "        let mut x: i16;\n        animate(0) |event| {\n            x = event;\n        };\n",
            // A raw block spells it.
            "        let mut x: i16;\n        self.a = 1;\n        raw {\n            x\n        }\n        x = 2;\n",
            // Spread over lines (once a panic slicing the declaration's line).
            "        let mut\n            x: i16;\n        loop {\n            x = 1;\n            self.heat = x;\n            break;\n        }\n",
            // The `else` of an `if` used as a value is no statement list.
            "        let x: i16;\n        let y = if self.c == 1 {\n            0\n        } else {\n            x = 1;\n            self.heat = x;\n            2\n        };\n",
        ] {
            assert_eq!(sunk(body), body, "{body}");
        }
    }

    #[test]
    fn a_pinned_declaration_moves_with_its_pin() {
        let body = "        #[slot(2)] let mut x: i16;\n        #[slot(3)] let y: i16;\n        self.a = 1;\n        if self.b == 2 {\n            x = 4;\n            self.c = x;\n        }\n        y = 5;\n        self.d = y;\n        true\n";
        assert_eq!(
            sunk(body),
            "        self.a = 1;\n        if self.b == 2 {\n            #[slot(2)] let mut x = 4;\n            self.c = x;\n        }\n        #[slot(3)] let y = 5;\n        self.d = y;\n        true\n"
        );
    }

    #[test]
    fn a_declaration_of_another_type_keeps_it_when_fused() {
        let body = "        let o: ObjectId;\n        self.a = 1;\n        o = self.b;\n        self.c = o;\n        true\n";
        assert_eq!(
            sunk(body),
            "        self.a = 1;\n        let o: ObjectId = self.b;\n        self.c = o;\n        true\n"
        );
        // Passed bare to a call, an `i16` keeps its type too.
        let passed = "        let x: i16;\n        self.a = 1;\n        x = self.b;\n        f(x);\n        true\n";
        assert_eq!(
            sunk(passed),
            "        self.a = 1;\n        let x: i16 = self.b;\n        f(x);\n        true\n"
        );
        // A `#[temp(k)]` binding on the line before moves with it.
        let temp = "        #[temp(0)]\n        let v: i16;\n        self.a = 1;\n        if self.b == 1 {\n            v = 2;\n            self.c = v;\n        }\n        true\n";
        assert_eq!(
            sunk(temp),
            "        self.a = 1;\n        if self.b == 1 {\n            #[temp(0)]\n            let v = 2;\n            self.c = v;\n        }\n        true\n"
        );
        // Another attribute stays.
        let other = "        #[cold(0)]\n        let v: i16;\n        self.a = 1;\n        v = 2;\n        self.c = v;\n        true\n";
        assert_eq!(sunk(other), other);
        // So does a pin with a comment after it.
        let noted = "        #[slot(2)] /* kept */ let v: i16;\n        self.a = 1;\n        v = 2;\n        self.c = v;\n        true\n";
        assert_eq!(sunk(noted), noted);
    }

    #[test]
    fn a_declaration_lands_before_a_cursor_walk_s_reset() {
        // Its first use is in the walk, its last after it: it lands before `stack_obj = 0;`, not between the
        // reset and the loop the walk rewrite takes together.
        for (reset, walk, close) in [
            (
                "        stack_obj = 0;\n",
                "        while SetToNext::neighbor().step(&mut stack_obj) {\n",
                "        }\n",
            ),
            (
                "        unsafe {\n            stack_obj = 0;\n        }\n",
                "        unsafe {\n            while SetToNext::neighbor().step(&mut stack_obj) {\n",
                "            }\n        }\n",
            ),
        ] {
            let body = format!(
                "        #[slot(1)] let mut x: i16;\n        self.a = 1;\n{reset}{walk}            if self.b == 1 {{\n                x = 2;\n            }}\n{close}        self.c = x;\n        true\n"
            );
            assert_eq!(
                sunk(&body),
                format!(
                    "        self.a = 1;\n        #[slot(1)] let mut x: i16;\n{reset}{walk}            if self.b == 1 {{\n                x = 2;\n            }}\n{close}        self.c = x;\n        true\n"
                ),
                "{body}"
            );
            // Declared right before the reset, it stays.
            let kept = format!(
                "        #[slot(1)] let mut x: i16;\n{reset}{walk}            if self.b == 1 {{\n                x = 2;\n            }}\n{close}        self.c = x;\n        true\n"
            );
            assert_eq!(sunk(&kept), kept);
        }
    }

    #[test]
    fn a_declaration_lands_before_a_cursor_move() {
        // `stack_obj = o;` then a primitive is the primitive's `.on(o)` to a later rewrite.
        let body = "        #[slot(0)] let x: i16;\n        self.a = 1;\n        unsafe {\n            stack_obj = self.b;\n        }\n        if PushInteraction::new(2, x).run() {\n            self.c = 1;\n        }\n        true\n";
        assert_eq!(
            sunk(body),
            "        self.a = 1;\n        #[slot(0)] let x: i16;\n        unsafe {\n            stack_obj = self.b;\n        }\n        if PushInteraction::new(2, x).run() {\n            self.c = 1;\n        }\n        true\n"
        );
        // A statement no primitive's `.on(o)` takes still has the declaration fused onto it.
        let body = "        let x: i16;\n        self.a = 1;\n        unsafe {\n            stack_obj = self.b;\n        }\n        x = self.d;\n        self.c = x;\n        true\n";
        assert_eq!(
            sunk(body),
            "        self.a = 1;\n        unsafe {\n            stack_obj = self.b;\n        }\n        let x = self.d;\n        self.c = x;\n        true\n"
        );
    }

    #[test]
    fn a_statement_after_a_raw_block_takes_the_declaration() {
        let body = "        let x: i16;\n        raw {\n            temp[0] := 0;\n        }\n        x = 1;\n        self.heat = x;\n        true\n";
        assert_eq!(
            sunk(body),
            "        raw {\n            temp[0] := 0;\n        }\n        let x = 1;\n        self.heat = x;\n        true\n"
        );
    }
}
