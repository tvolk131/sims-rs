//! A handle of this object read once, as `self.id` in that read (v3.3 Wave 8B-1).
//!
//! `let obj: Object = self.id; if !f(me, lot, obj) { .. }` becomes `if !f(me, lot, self.id) {
//! .. }`. The handle moves the cursor to this object for the call that reads it; a
//! `#[stack_obj]` parameter takes `self.id` at the call (v3.3 Wave 7C-1), which moves it the
//! same way. Each one is kept where the object builds the same bytes (both modes).

use super::arith_lets::block_close;
use super::let_branch_init::Source;
use super::*;
use sims_antics::v2::ast::V2Stmt;
use sims_antics::v2::lexer::TokenKind as K;

/// Builds [`Model::self_id_args`] may spend.
const SELF_ID_BUILDS: usize = 24;

/// The rewrite of statement `head`, `let x: Object = self.id;`, and the statement `next` right
/// after it: `next` with its one read of `x`, an argument of a call (`f(.., x)`) in its head
/// (before its block or `;`), written `self.id`, where nothing else up to the end of the
/// block names `x`.
fn inline_at(src: &Source, head: &V2Stmt, next: &V2Stmt) -> Option<Rewrite> {
    let V2Stmt::Let {
        span,
        name,
        tuple: None,
        slot: None,
        temp: None,
        ..
    } = head
    else {
        return None;
    };
    let at = src.at(*span)?;
    // Exactly `let x: Object = self.id;`, with no attribute before it.
    let shape = [
        src.is_ident(at, "let"),
        src.is_ident(at + 1, name),
        src.kind(at + 2) == Some(&K::Colon),
        src.is_ident(at + 3, "Object"),
        src.kind(at + 4) == Some(&K::Assign),
        src.is_ident(at + 5, "self"),
        src.kind(at + 6) == Some(&K::Dot),
        src.is_ident(at + 7, "id"),
        src.kind(at + 8) == Some(&K::Semicolon),
    ];
    if !shape.iter().all(|&b| b) || (at > 0 && src.kind(at - 1) == Some(&K::RBracket)) {
        return None;
    }
    let semi = at + 8;
    let next_at = src.at(sims_antics::v2::specialize::stmt_span(next))?;
    if next_at != semi + 1 || src.gap_has_comment(semi, next_at) {
        return None;
    }
    let close = block_close(src, next_at)?;
    // The reads of `x` up to the block's end: exactly one, a call's argument, and no raw block
    // that may name it (or any frame word by number).
    let mut read = None;
    for k in next_at..close {
        match src.kind(k)? {
            K::RawBlock(code)
                if code.contains("local[")
                    || sims_antics::v2::analysis::ast_walk::raw_names(code, name) =>
            {
                return None;
            }
            // A second read.
            K::Ident(n)
                if n == name
                    && !matches!(src.kind(k - 1), Some(K::Dot | K::ColonColon))
                    && src.kind(k + 1) != Some(&K::ColonColon)
                    && read.replace(k).is_some() =>
            {
                return None;
            }
            _ => {}
        }
    }
    let read = read?;
    // The read is in the head of the statement right after the `let` (before its block or its
    // `;`): the handle holds nothing a statement between them could change.
    let mut depth = 0i32;
    let mut head_end = next_at;
    while let Some(kind) = src.kind(head_end) {
        match kind {
            K::LParen | K::LBracket => depth += 1,
            K::RParen | K::RBracket => depth -= 1,
            K::LBrace | K::Semicolon if depth == 0 => break,
            K::Eof => return None,
            _ => {}
        }
        head_end += 1;
    }
    if read > head_end
        || !matches!(src.kind(read - 1), Some(K::LParen | K::Comma))
        || !matches!(src.kind(read + 1), Some(K::RParen | K::Comma))
    {
        return None;
    }
    let start = src.tokens[at].1.start;
    let next_start = src.tokens[next_at].1.start;
    let (read_start, read_end) = (src.tokens[read].1.start, src.tokens[read].1.end);
    Some(Rewrite {
        range: start..read_end,
        text: format!("{}self.id", &src.text[next_start..read_start]),
    })
}

/// Each `let x: Object = self.id;` whose one read is an argument of a call in the statement
/// right after it ([`inline_at`]), as `self.id` in that call.
pub(super) fn self_id_args(text: &str) -> Vec<Rewrite> {
    if !text.contains(": Object = self.id;") {
        return Vec::new();
    }
    let Ok(ast) = sims_antics::v2::parser::parse_v2_file(text) else {
        return Vec::new();
    };
    let Some(src) = Source::new(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    guards::for_each_ast_stmt_list(&ast, |stmts| {
        for pair in stmts.windows(2) {
            if let Some(r) = inline_at(&src, &pair[0], &pair[1]) {
                out.push(r);
            }
        }
    });
    out
}

impl Model {
    /// The final `text` with each handle of this object read once as a call's argument right
    /// after it written `self.id` there ([`self_id_args()`]), kept where the object still builds
    /// `recompiled`'s bytes and no lint rule that gates the lift's rewrites reports more.
    pub(super) fn self_id_args(&self, text: String, recompiled: &RecompiledFile) -> String {
        let todo = self_id_args(&text);
        if todo.is_empty() {
            return text;
        }
        let base = text;
        let ok = |rws: &[Rewrite]| {
            let t = apply_rewrites(&base, rws);
            self.same_bytes(&t, &recompiled.iff_bytes) && idioms::lint_counts_kept(&base, &t)
        };
        let kept = keep_joint(&todo, &ok, SELF_ID_BUILDS);
        apply_rewrites(&base, &kept)
    }
}
