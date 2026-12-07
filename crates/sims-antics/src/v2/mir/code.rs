//! Typed MIR instructions ([`Inst`]) and conditions ([`Cond`]).
//!
//! Each carries the `.air` spelling the lowering wrote and the typed form that spelling reads
//! as: its tokens and the [`crate::ast`] statements (or condition) it parses to on its own line.
//! The typed form is computed once per distinct spelling across the process (most instructions
//! recur: `return true;`, a `stack_obj` restore, a copy into a temp) and on first use only, so an
//! instruction an optimizer pass replaces before the tree is built is never read.
//!
//! The backend builds a finished tree's [`crate::ast::TreeDecl`] from these forms
//! ([`super::typed`]), and the passes that ask what an instruction names read its tokens: none
//! lexes or parses a tree body. The spelling stays the instruction's identity (two instructions
//! are equal when they are spelled alike) and is what `.air` printing writes, on demand.

use std::fmt;
use std::sync::{Arc, OnceLock};

use crate::ast;
use crate::lexer::{Token, TokenKind};
use crate::text_memo::TextMemo;

/// A typed MIR line: its spelling and, once asked for, its typed form `F`.
pub(crate) struct Code<F: Form>(Arc<CodeData<F>>);

struct CodeData<F> {
    text: Box<str>,
    form: OnceLock<Arc<F>>,
}

/// One simple instruction: a single `;`-terminated statement (see [`super::InstKind`]).
pub(crate) type Inst = Code<StmtForm>;
/// An `if` / `else if` / `while` condition.
pub(crate) type Cond = Code<CondForm>;

/// How a kind of line reads its typed form, and where the forms are shared.
pub(crate) trait Form: Sized + Send + Sync + 'static {
    fn read(text: &str) -> Self;
    fn memo() -> &'static TextMemo<Arc<Self>>;
}

impl<F: Form> Code<F> {
    pub(crate) fn new(text: impl Into<Box<str>>) -> Self {
        Self(Arc::new(CodeData {
            text: text.into(),
            form: OnceLock::new(),
        }))
    }

    /// The `.air` spelling.
    pub(crate) fn text(&self) -> &str {
        &self.0.text
    }

    /// The typed form, read on first use (shared per spelling).
    pub(crate) fn form(&self) -> &F {
        self.0.form.get_or_init(|| {
            let text = self.text();
            F::memo().get_or(text, || Arc::new(F::read(text)), |_| text.len() * 16 + 128)
        })
    }
}

impl<F: Form> Clone for Code<F> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<F: Form> std::ops::Deref for Code<F> {
    type Target = str;
    fn deref(&self) -> &str {
        self.text()
    }
}

impl<F: Form> PartialEq for Code<F> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.text() == other.text()
    }
}

impl<F: Form> Eq for Code<F> {}

impl<F: Form> PartialOrd for Code<F> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Ordered by spelling, as they compare (a memo key).
impl<F: Form> Ord for Code<F> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        if Arc::ptr_eq(&self.0, &other.0) {
            return std::cmp::Ordering::Equal;
        }
        self.text().cmp(other.text())
    }
}

/// Hashed by spelling, as they compare.
impl<F: Form> std::hash::Hash for Code<F> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.text().hash(state);
    }
}

impl<F: Form> PartialEq<str> for Code<F> {
    fn eq(&self, other: &str) -> bool {
        self.text() == other
    }
}

impl<F: Form> PartialEq<&str> for Code<F> {
    fn eq(&self, other: &&str) -> bool {
        self.text() == *other
    }
}

impl<F: Form> fmt::Debug for Code<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.text(), f)
    }
}

impl<F: Form> fmt::Display for Code<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text())
    }
}

/// The tokens of one line, without the lexer's end marker (`None` when it does not lex).
fn line_tokens(text: &str) -> Option<Arc<[Token]>> {
    let mut tokens = crate::lexer::tokenize(text).ok()?;
    if tokens.last().is_some_and(|t| t.kind == TokenKind::Eof) {
        tokens.pop();
    }
    Some(tokens.into())
}

/// What an instruction line reads as on its own.
pub(crate) struct StmtForm {
    /// Its tokens (`None` when it does not lex).
    pub(crate) tokens: Option<Arc<[Token]>>,
    /// The statements it parses to in a tree with no named constants, spans from line 1
    /// (`None` when it does not parse).
    pub(crate) stmts: Option<Vec<ast::Stmt>>,
    /// It has a `const` token: it may declare a named constant, which changes how the lines
    /// after it parse, so a tree holding one reads its lines in order ([`super::typed`]).
    pub(crate) names_const: bool,
    /// It is a modelled line ([`super::line_modelled`], and one simple statement: exactly one
    /// `;`, at the end, and no braces).
    pub(crate) modelled: bool,
    /// It holds only `.air`'s whitespace ([`super::air_whitespace_only`]).
    pub(crate) air_whitespace: bool,
}

impl Form for StmtForm {
    fn read(text: &str) -> Self {
        let tokens = line_tokens(text);
        let stmts = tokens.as_deref().and_then(|t| {
            crate::parser::LineParser::new(Default::default())
                .stmts(t)
                .ok()
        });
        let names_const = tokens.as_deref().is_some_and(|t| {
            t.iter()
                .any(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "const"))
        });
        let stripped = super::strip_strings(text);
        let modelled = super::line_modelled(text)
            && stripped.ends_with(';')
            && stripped.matches(';').count() == 1
            && !stripped.contains(['{', '}']);
        Self {
            tokens,
            stmts,
            names_const,
            modelled,
            air_whitespace: super::air_whitespace_only(text),
        }
    }

    fn memo() -> &'static TextMemo<Arc<Self>> {
        static MEMO: TextMemo<Arc<StmtForm>> = TextMemo::new(128 << 20);
        &MEMO
    }
}

/// What a condition reads as on its own.
pub(crate) struct CondForm {
    /// Its tokens (`None` when it does not lex).
    pub(crate) tokens: Option<Arc<[Token]>>,
    /// The condition it parses to in a tree with no named constants, spans from line 1.
    pub(crate) cond: Option<ast::Condition>,
    /// It is a modelled condition ([`super::line_modelled`], and no `;`, `{` or `}`).
    pub(crate) modelled: bool,
    /// It holds only `.air`'s whitespace ([`super::air_whitespace_only`]).
    pub(crate) air_whitespace: bool,
}

impl CondForm {
    /// Whether the condition is the one token `true`: `while true {` is `.air`'s condition-free
    /// loop, however the MIR holds it.
    pub(crate) fn is_true(&self) -> bool {
        matches!(self.tokens.as_deref(), Some([t]) if matches!(&t.kind, TokenKind::Ident(w) if w == "true"))
    }
}

impl Form for CondForm {
    fn read(text: &str) -> Self {
        let tokens = line_tokens(text);
        let cond = tokens.as_deref().and_then(|t| {
            crate::parser::LineParser::new(Default::default())
                .cond(t)
                .ok()
        });
        let modelled =
            super::line_modelled(text) && !super::strip_strings(text).contains([';', '{', '}']);
        Self {
            tokens,
            cond,
            modelled,
            air_whitespace: super::air_whitespace_only(text),
        }
    }

    fn memo() -> &'static TextMemo<Arc<Self>> {
        static MEMO: TextMemo<Arc<CondForm>> = TextMemo::new(64 << 20);
        &MEMO
    }
}

impl Inst {
    /// The instruction's tokens (`None` when it does not lex).
    pub(crate) fn tokens(&self) -> Option<&[Token]> {
        self.form().tokens.as_deref()
    }
}

impl Cond {
    /// The condition's tokens (`None` when it does not lex).
    pub(crate) fn tokens(&self) -> Option<&[Token]> {
        self.form().tokens.as_deref()
    }
}

/// A line a MIR pass reads: a typed instruction or condition (whose tokens are read once per
/// spelling), or a plain `.air` line (lexed where it is read).
pub(crate) trait Line {
    /// The `.air` spelling.
    fn spelling(&self) -> &str;
    /// The line's tokens, without the end marker: `None` for a plain line, or one that does not
    /// lex (the reader then reads the spelling, as for a plain line).
    fn typed_tokens(&self) -> Option<&[Token]>;
}

impl Line for Inst {
    fn spelling(&self) -> &str {
        self.text()
    }
    fn typed_tokens(&self) -> Option<&[Token]> {
        self.tokens()
    }
}

impl Line for Cond {
    fn spelling(&self) -> &str {
        self.text()
    }
    fn typed_tokens(&self) -> Option<&[Token]> {
        self.tokens()
    }
}

impl Line for str {
    fn spelling(&self) -> &str {
        self
    }
    fn typed_tokens(&self) -> Option<&[Token]> {
        None
    }
}
