//! Typed MIR atoms: operands ([`Opnd`]), instructions ([`Inst`]) and conditions ([`Cond`]).
//!
//! Lowering builds each atom from its parts: a store is its target, operator and value, a jump
//! its label. The `.air` statements an atom stands for ([`Inst::stmts`], [`Cond::cond`]) are
//! built from those parts directly, and its spelling ([`Inst::text`]) and tokens
//! ([`Inst::tokens`]) are written from them on demand, never lexed or parsed.
//!
//! A form the atoms do not model (a primitive call, a raw block's line of node-graph code) is a
//! [`Text`] atom: its spelling, with its tokens and statements read once per distinct spelling
//! across the process.
//!
//! An atom's identity is its spelling: two atoms are equal, and order, as they are spelled.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, OnceLock};

use crate::ast::{self, AssignOp, CompareOp};
use crate::lexer::{Token, TokenKind};
use crate::text_memo::TextMemo;

mod call;
mod cond;
mod inst;
mod opnd;

use call::renames_keyword;
pub(crate) use call::{AOp, Call, InstForm, Pad, Ret};
use cond::lex;
pub(crate) use cond::{CondForm, air_trim};
use opnd::is_word;

/// A name: a local, a label, a constant.
pub(crate) type Name = Arc<str>;

// ---------------------------------------------------------------------------
// Operands
// ---------------------------------------------------------------------------

/// How a cell operand is spelled. The spelling is part of the operand: the passes read some
/// spellings apart (`scope(25, n)` names a frame word by number, `local[n]` is a pinned word).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) enum Spell {
    /// `BASE[i]`: `temp`, `param`, `global`, `local` or `bcon`.
    Index(&'static str),
    /// `scope(s, i)`.
    Scope,
    /// `stack_obj`.
    StackObj,
    /// `my.FIELD[i]` / `stack.FIELD[i]`.
    Member { stack: bool, field: &'static str },
    /// `my.FIELD` / `stack.FIELD`: a field at a fixed index (`id`, `room`, ...).
    Word { stack: bool, field: &'static str },
    /// `my.GROUP.NAME` / `stack.GROUP.NAME` (`motive.fun`, `skill.logic`, `person.priority`).
    Named {
        stack: bool,
        group: &'static str,
        name: &'static str,
    },
}

/// A MIR operand.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) enum Opnd {
    /// A named local: `x`.
    Local(Name),
    /// An integer literal.
    Int(i16),
    /// A cell: its scope and index, and its spelling.
    Cell { scope: u8, index: i16, spell: Spell },
    /// A named constant entry: `bcon.Name`.
    Bcon(Name),
    /// An operand in a spelling the forms above do not model (`bcon[t:e]`, `stack.temp[i]`, a
    /// hex literal), kept as written: an atom holding one reads its spelling.
    Raw(Name),
}

/// One simple instruction: a single `;`-terminated `.air` statement.
#[derive(Clone)]
pub(crate) struct Inst(Arc<InstData>);

struct InstData {
    form: InstForm,
    /// The spelling, printed on first use (a [`InstForm::Text`] atom's is its own).
    spelling: OnceLock<Text>,
}

/// An `if` / `else if` / `while` condition.
#[derive(Clone)]
pub(crate) struct Cond(Arc<CondData>);

struct CondData {
    form: CondForm,
    /// The spelling, printed on first use (a [`CondForm::Text`] atom's is its own).
    spelling: OnceLock<Text>,
}

/// An instruction or condition the atoms do not model, by its spelling: each of its reads is
/// made on first use, once per distinct spelling across the process.
#[derive(Clone)]
pub(crate) struct Text(Arc<TextData>);

struct TextData {
    text: Box<str>,
    facts: OnceLock<Arc<TextFacts>>,
}

/// What a spelling reads as on its own, each read made on first use.
#[derive(Default)]
struct TextFacts {
    /// Its tokens (`None` when it does not lex).
    tokens: OnceLock<Option<Box<[Token]>>>,
    /// The statements it parses to as an instruction in a tree with no named constants, spans
    /// from line 1 (`None` when it does not parse).
    stmts: OnceLock<Option<Vec<ast::Stmt>>>,
    /// The condition it parses to as a condition (`None` when it does not parse).
    cond: OnceLock<Option<ast::Condition>>,
    /// The primitive call it spells ([`Call::read_loose`]), after a `!` (the `bool`) for a
    /// condition and before a `;` for an instruction.
    call: OnceLock<Option<(bool, Call)>>,
    /// [`Text::modelled_inst`] and [`Text::modelled_cond`].
    modelled_inst: OnceLock<bool>,
    modelled_cond: OnceLock<bool>,
}

impl Text {
    fn new(text: &str) -> Self {
        Text(Arc::new(TextData {
            text: text.into(),
            facts: OnceLock::new(),
        }))
    }

    /// The spelling.
    pub(crate) fn text(&self) -> &str {
        &self.0.text
    }

    /// The spelling's reads, shared per spelling.
    fn facts(&self) -> &TextFacts {
        self.0.facts.get_or_init(|| {
            static MEMO: TextMemo<Arc<TextFacts>> = TextMemo::new(128 << 20);
            let text = self.text();
            MEMO.get_or(text, Arc::default, |_| text.len() * 16 + 128)
        })
    }

    /// Its tokens, without the end marker (`None` when it does not lex).
    fn tokens(&self) -> Option<&[Token]> {
        self.facts()
            .tokens
            .get_or_init(|| lex(self.text()))
            .as_deref()
    }

    /// The statements it parses to as an instruction alone.
    fn stmts(&self) -> Option<&Vec<ast::Stmt>> {
        self.facts()
            .stmts
            .get_or_init(|| self.tokens().and_then(|_| super::stmts_alone(self.text())))
            .as_ref()
    }

    /// The condition it parses to as a condition alone.
    fn cond(&self) -> Option<&ast::Condition> {
        self.facts()
            .cond
            .get_or_init(|| self.tokens().and_then(|_| super::cond_alone(self.text())))
            .as_ref()
    }

    /// It has a `const` token: it may declare a named constant.
    fn names_const(&self) -> bool {
        self.tokens().is_some_and(|t| {
            t.iter()
                .any(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "const"))
        })
    }

    /// It is a modelled instruction ([`super::line_modelled`], and one simple statement: exactly
    /// one `;`, at the end, and no braces).
    fn modelled_inst(&self) -> bool {
        *self.facts().modelled_inst.get_or_init(|| {
            let stripped = super::strip_strings(self.text());
            stripped.ends_with(';')
                && stripped.matches(';').count() == 1
                && !stripped.contains(['{', '}'])
                && super::line_modelled(self.text())
        })
    }

    /// It is a modelled condition ([`super::line_modelled`], and no `;`, `{` or `}`).
    fn modelled_cond(&self) -> bool {
        *self.facts().modelled_cond.get_or_init(|| {
            !super::strip_strings(self.text()).contains([';', '{', '}'])
                && super::line_modelled(self.text())
        })
    }

    /// It holds only `.air`'s whitespace ([`super::air_whitespace_only`]).
    fn air_whitespace(&self) -> bool {
        super::air_whitespace_only(self.text())
    }

    /// The primitive call it spells.
    fn call(&self) -> Option<&(bool, Call)> {
        self.facts()
            .call
            .get_or_init(|| {
                let call = air_trim(self.text());
                let call = air_trim(call.strip_suffix(';').unwrap_or(call));
                match call.strip_prefix('!') {
                    Some(rest) => Call::read_loose(rest).map(|c| (true, c)),
                    None => Call::read_loose(call).map(|c| (false, c)),
                }
            })
            .as_ref()
    }
}

/// A line a MIR pass reads: a typed instruction or condition (whose tokens it writes), or a
/// plain `.air` line (lexed where it is read).
pub(crate) trait Line {
    /// The `.air` spelling.
    fn spelling(&self) -> &str;
    /// The line's tokens, without the end marker: `None` for a plain line, or one that does not
    /// lex (the reader then reads the spelling, as for a plain line).
    fn typed_tokens(&self) -> Option<&[Token]>;
}

/// An atom compares, orders, hashes and debug-prints by its spelling (the passes' tables and
/// the finish memo's digest are keyed by it).
macro_rules! spelled {
    ($($atom:ident),*) => {$(
        impl PartialEq for $atom {
            fn eq(&self, other: &Self) -> bool {
                Arc::ptr_eq(&self.0, &other.0) || self.text() == other.text()
            }
        }

        impl Eq for $atom {}

        impl PartialOrd for $atom {
            fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
                Some(self.cmp(other))
            }
        }

        impl Ord for $atom {
            fn cmp(&self, other: &Self) -> std::cmp::Ordering {
                if Arc::ptr_eq(&self.0, &other.0) {
                    return std::cmp::Ordering::Equal;
                }
                self.text().cmp(other.text())
            }
        }

        impl std::hash::Hash for $atom {
            fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
                self.text().hash(state);
            }
        }

        impl fmt::Debug for $atom {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Debug::fmt(self.text(), f)
            }
        }
    )*};
}

spelled!(Inst, Cond, Text);

/// An instruction or condition reads as its `.air` line: its spelling, and its typed tokens.
macro_rules! line {
    ($($atom:ident),*) => {$(
        impl fmt::Display for $atom {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.text())
            }
        }

        impl std::ops::Deref for $atom {
            type Target = str;
            fn deref(&self) -> &str {
                self.text()
            }
        }

        impl PartialEq<str> for $atom {
            fn eq(&self, other: &str) -> bool {
                self.text() == other
            }
        }

        impl PartialEq<&str> for $atom {
            fn eq(&self, other: &&str) -> bool {
                self.text() == *other
            }
        }

        impl Line for $atom {
            fn spelling(&self) -> &str {
                self.text()
            }
            fn typed_tokens(&self) -> Option<&[Token]> {
                self.tokens()
            }
        }
    )*};
}

line!(Inst, Cond);

impl Line for str {
    fn spelling(&self) -> &str {
        self
    }
    fn typed_tokens(&self) -> Option<&[Token]> {
        None
    }
}

/// A comparison operator (`==`, `!=`, `<`, `<=`, `>`, `>=`, `flag_test`, `inc_lt`, `dec_gt`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct COp(pub(crate) CompareOp);

impl COp {
    /// The operator spelled `text`.
    pub(crate) fn read(text: &str) -> Option<Self> {
        Some(COp(match text {
            "==" => CompareOp::Eq,
            "!=" => CompareOp::Ne,
            "<" => CompareOp::Lt,
            "<=" => CompareOp::Le,
            ">" => CompareOp::Gt,
            ">=" => CompareOp::Ge,
            "flag_test" => CompareOp::FlagTest,
            "inc_lt" => CompareOp::IncLt,
            "dec_gt" => CompareOp::DecGt,
            _ => return None,
        }))
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self.0 {
            CompareOp::Eq => "==",
            CompareOp::Ne => "!=",
            CompareOp::Lt => "<",
            CompareOp::Le => "<=",
            CompareOp::Gt => ">",
            CompareOp::Ge => ">=",
            CompareOp::FlagTest => "flag_test",
            CompareOp::IncLt => "inc_lt",
            CompareOp::DecGt => "dec_gt",
        }
    }
}

impl PartialOrd for COp {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for COp {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.code().cmp(&other.0.code())
    }
}

impl std::hash::Hash for COp {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.code().hash(state);
    }
}
