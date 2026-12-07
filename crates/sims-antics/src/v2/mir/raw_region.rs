//! Raw regions ([`RawRegion`]): the lines of a `raw { .. }` block the MIR does not model
//! statement by statement.
//!
//! A raw block whose lines are all MIR lines (one simple statement each, or an `if` / `while` /
//! labelled-block header or closer, balanced within the block) becomes MIR nodes like lowered
//! code. Any other block (a node graph with `@nN:` labels and `->` branch targets, several
//! statements or a whole `if .. { .. }` on one line, an `else {` on a line of its own) is one
//! region: its lines, trimmed, printed one per line at the depth of the block, and read as the
//! `.air` statements they parse to in place ([`super::typed`]). The passes read a region as a
//! whole: its token stream, and its text for the line-wise checks.

use std::fmt;
use std::sync::{Arc, OnceLock};

use crate::ast;
use crate::lexer::{Token, TokenKind};
use crate::text_memo::TextMemo;

/// One raw region: its lines and, once asked for, their tokens and shared parse.
pub(crate) struct RawRegion(Arc<RegionData>);

struct RegionData {
    /// The lines, trimmed and joined by `\n`.
    text: Box<str>,
    /// The region's tokens, read alone (`None` when they do not lex), without the end marker.
    /// Their spans count from line 1, column 1 of the unindented text.
    tokens: OnceLock<Option<Arc<[Token]>>>,
    /// The statements the region parses to in a tree with no named constants, at nesting depth
    /// 0, spans as the tokens' (`None` when it does not parse).
    shared: OnceLock<Option<Arc<Vec<ast::Stmt>>>>,
}

impl RawRegion {
    /// The region of `lines` (each trimmed, none blank). Regions spelled alike share their
    /// tokens and parse across the process: a raw block is lowered again by every build of its
    /// object.
    pub(crate) fn new<'a>(lines: impl IntoIterator<Item = &'a str>) -> Self {
        let mut text = String::new();
        for line in lines {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(line);
        }
        static MEMO: TextMemo<RawRegion> = TextMemo::new(64 << 20);
        MEMO.get_or(
            &text,
            || {
                RawRegion(Arc::new(RegionData {
                    text: text.as_str().into(),
                    tokens: OnceLock::new(),
                    shared: OnceLock::new(),
                }))
            },
            |_| text.len() * 24 + 128,
        )
    }

    /// The lines, joined by `\n` (no final line break).
    pub(crate) fn text(&self) -> &str {
        &self.0.text
    }

    pub(crate) fn lines(&self) -> std::str::Lines<'_> {
        self.0.text.lines()
    }

    /// The number of lines the region prints.
    pub(crate) fn line_count(&self) -> usize {
        self.lines().count()
    }

    /// The region's tokens (`None` when it does not lex alone).
    pub(crate) fn tokens(&self) -> Option<&[Token]> {
        self.0
            .tokens
            .get_or_init(|| {
                let mut tokens = crate::lexer::tokenize(&self.0.text).ok()?;
                if tokens.last().is_some_and(|t| t.kind == TokenKind::Eof) {
                    tokens.pop();
                }
                Some(tokens.into())
            })
            .as_deref()
    }

    /// The region has a `const` token: it may declare a named constant.
    pub(crate) fn names_const(&self) -> bool {
        self.tokens().is_none_or(|t| {
            t.iter()
                .any(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "const"))
        })
    }

    /// The statements of the region read alone with no named constants at nesting depth 0.
    pub(crate) fn shared_stmts(&self) -> Option<&[ast::Stmt]> {
        self.0
            .shared
            .get_or_init(|| {
                let tokens = self.tokens()?;
                crate::parser::LineParser::new(Default::default())
                    .stmts(tokens)
                    .ok()
                    .map(Arc::new)
            })
            .as_deref()
            .map(Vec::as_slice)
    }

    /// Whether the region reads alone ([`tokens_read_alone`]); `false` when it does not lex.
    pub(crate) fn reads_alone(&self) -> bool {
        self.tokens().is_some_and(tokens_read_alone)
    }

    /// The `{` tokens in the region: each nests the parser at most two levels (a block, and an
    /// `else if` arm's own level).
    pub(crate) fn braces(&self) -> Option<usize> {
        Some(
            self.tokens()?
                .iter()
                .filter(|t| t.kind == TokenKind::LBrace)
                .count(),
        )
    }

    /// The region's first token is `else`, which the parser reads as an `if` before it's.
    pub(crate) fn starts_with_else(&self) -> bool {
        self.tokens().is_none_or(|t| {
            t.first()
                .is_some_and(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "else"))
        })
    }

    /// The region's last token is `}`, which may end an `if` an `else` after it continues.
    pub(crate) fn ends_with_brace(&self) -> bool {
        self.tokens()
            .is_none_or(|t| t.last().is_some_and(|t| t.kind == TokenKind::RBrace))
    }
}

/// Whether a raw block's `tokens` (a final end marker aside) end where `.air` reads a statement
/// as ended, whatever comes next: its braces balance (never closing one it did not open) and it
/// holds no tokens or ends in `;` or `}`. A raw block that does not (an operand or a label left
/// open into the next block) is read with the whole body ([`super::nodes_stand_alone`]), as is
/// one that does not lex alone (a comment or a string running on past it).
pub(crate) fn tokens_read_alone(tokens: &[Token]) -> bool {
    let tokens = match tokens.split_last() {
        Some((last, rest)) if last.kind == TokenKind::Eof => rest,
        _ => tokens,
    };
    let mut depth = 0usize;
    for t in tokens {
        match t.kind {
            TokenKind::LBrace => depth += 1,
            TokenKind::RBrace => match depth.checked_sub(1) {
                Some(d) => depth = d,
                None => return false,
            },
            _ => {}
        }
    }
    depth == 0
        && tokens
            .last()
            .is_none_or(|t| matches!(t.kind, TokenKind::Semicolon | TokenKind::RBrace))
}

impl Clone for RawRegion {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl PartialEq for RawRegion {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.text() == other.text()
    }
}

impl Eq for RawRegion {}

impl PartialOrd for RawRegion {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RawRegion {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        if Arc::ptr_eq(&self.0, &other.0) {
            return std::cmp::Ordering::Equal;
        }
        self.text().cmp(other.text())
    }
}

impl std::hash::Hash for RawRegion {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.text().hash(state);
    }
}

impl fmt::Debug for RawRegion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("RawRegion").field(&self.text()).finish()
    }
}
