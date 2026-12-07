//! Recursive-descent parser for the `.air` (Antics IR) low-level textual IR layer.

use crate::ast::{
    AssignOp, BconDecl, Branches, CallTarget, CompareOp, Condition, Item, LocalRef, Module,
    Operand, OperandPad, OperandRef, PrimitiveCall, SlotSpec, Stmt, StrDecl, StrEntryDecl,
    StringRef, Target, TreeDecl, TreeHeader,
};
use crate::error::{Error, Result, Span};
use crate::lexer::{Token, TokenKind, tokenize};

mod items;
mod names;
mod operands;
mod params;
mod primitive;
mod stmts;

use names::const_operand;
pub use names::is_reserved_ident;
pub use names::{motive_by_name, person_field_by_name, skill_by_name};

/// One function of the OBJf table, the numbering that Run Functional Tree and Find Best Object
/// for Function share (sims-vm `run_functional_tree.rs` `callback`, `find_best_object.rs`
/// `wanted`). The callback is the OBJf entry; its order is the OBJD fallback's
/// (`program.rs` `DEFINITION_CALLBACKS`: entry 16 is OBJD word 6, the gardening tree).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FunctionKind {
    /// The name `.air` and v2 `functional` / `find_best_object` / `run_functional` use.
    pub name: &'static str,
    /// The function number in the primitive's operand.
    pub function: u16,
    /// The OBJf callback (entry) the function runs.
    pub callback: usize,
    /// How Find Best Object for Function scores it.
    pub search: FunctionSearch,
}

/// How Find Best Object for Function scores a function's objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FunctionSearch {
    /// Never searched: Find Best Object gives false for this function.
    None,
    /// Scored by this object data word.
    Score(usize),
    /// Searched with a fixed score of 50 (only by a person whose data word 65 is at most 1).
    Fixed,
}

/// The OBJf functions by number (sims-vm `run_functional_tree.rs` and `find_best_object.rs`).
pub const FUNCTION_KINDS: [FunctionKind; 15] = {
    use FunctionSearch::{Fixed, None as Never, Score};
    const fn k(
        name: &'static str,
        function: u16,
        callback: usize,
        search: FunctionSearch,
    ) -> FunctionKind {
        FunctionKind {
            name,
            function,
            callback,
            search,
        }
    }
    [
        k("prep", 0, 0x12, Score(31)),
        k("cook", 1, 0x13, Score(32)),
        k("surface", 2, 0x14, Score(33)),
        k("dispose", 3, 0x15, Score(36)),
        k("eat", 4, 0x16, Never),
        k("pickup_from_slot", 5, 0x17, Never),
        k("wash_dish", 6, 0x18, Score(37)),
        k("eating_surface", 7, 0x19, Score(38)),
        k("sit", 8, 0x1a, Fixed),
        k("stand", 9, 0x1b, Never),
        k("serving_surface", 10, 0x0e, Score(61)),
        k("clean", 11, 0x1c, Score(39)),
        k("gardening", 12, 0x10, Score(64)),
        k("wash_hands", 13, 0x11, Score(65)),
        k("repair", 14, 0x1d, Score(15)),
    ]
};

/// Find Best Object's category function (no callback; scored by data word 59).
const CATEGORY_FUNCTION: u16 = 15;

/// The OBJf function named `name`.
pub fn function_kind(name: &str) -> Option<&'static FunctionKind> {
    FUNCTION_KINDS.iter().find(|k| k.name == name)
}

/// The error for a name that is not an OBJf function, with the replacement for names that an
/// earlier, off-by-one table used.
pub(crate) fn unknown_function_kind(name: &str) -> String {
    let renamed = match name {
        "serve" => Some("gardening"),
        "rest" => Some("repair"),
        "pick_up" => Some("eating_surface"),
        _ => None,
    };
    let names: Vec<&str> = FUNCTION_KINDS.iter().map(|k| k.name).collect();
    match renamed {
        Some(new) => format!(
            "unknown functional kind '{name}': the function this name used to give is '{new}' (expected one of {})",
            names.join(", ")
        ),
        None => format!(
            "unknown functional kind '{name}' (expected one of {})",
            names.join(", ")
        ),
    }
}

/// Maximum structural nesting depth for blocks and control flow in `.antics`.
const MAX_NESTING_DEPTH: usize = 300;

/// Parses a `.antics` source string into a [`Module`] AST.
pub fn parse_module(source: &str) -> Result<Module> {
    parse_module_with(source, false)
}

/// Parses `.air` code whose named constants are declared elsewhere: a name where an integer
/// belongs parses as 0. The values are wrong, so this is only for reading the code's shape
/// (statements, labels, branch targets, opcodes).
pub fn parse_module_lenient(source: &str) -> Result<Module> {
    parse_module_with(source, true)
}

/// [`parse_module`], shared: one parse per distinct text across the process
/// ([`crate::text_memo`]). For the `.air` the v2 lowering reads many times over (a
/// `raw { .. }` block's code, wrapped in a tree).
pub(crate) fn parse_module_shared(source: &str) -> crate::text_memo::Shared<Module> {
    static MEMO: crate::text_memo::TextMemo<crate::text_memo::Shared<Module>> =
        crate::text_memo::TextMemo::new(256 << 20);
    MEMO.get_or(
        source,
        || parse_module(source).map(std::sync::Arc::new),
        |_| source.len() * 8,
    )
}

/// [`parse_module_lenient`], shared like [`parse_module_shared`].
pub(crate) fn parse_module_lenient_shared(source: &str) -> crate::text_memo::Shared<Module> {
    static MEMO: crate::text_memo::TextMemo<crate::text_memo::Shared<Module>> =
        crate::text_memo::TextMemo::new(256 << 20);
    MEMO.get_or(
        source,
        || parse_module_lenient(source).map(std::sync::Arc::new),
        |_| source.len() * 8,
    )
}

fn parse_module_with(source: &str, lenient: bool) -> Result<Module> {
    crate::deep_stack::run(|| parse_module_on_stack(source, lenient))
}

fn parse_module_on_stack(source: &str, lenient: bool) -> Result<Module> {
    let tokens = tokenize(source)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
        consts: std::collections::BTreeMap::new(),
        tree_locals: std::collections::BTreeSet::new(),
        lenient,
    };
    parser.parse_module()
}

/// Statements and conditions read one MIR line at a time, exactly as the tree parser reads them
/// in place: a line holds whole statements (or one condition) and no braces, so only a tree's
/// named constants (declared by earlier lines, in text order) and the names it declares as locals
/// (which a constant name never resolves to) carry over from the lines around it.
///
/// A tree with no `const` token anywhere has no constants, and then a line parses the same alone
/// as in place: the v2 MIR shares those parses across trees (`v2::mir::Inst`).
pub(crate) struct LineParser {
    consts: std::collections::BTreeMap<String, ConstValue>,
    tree_locals: std::collections::BTreeSet<String>,
}

impl LineParser {
    /// A parser for the lines of one tree whose locals (`let x` / `local x` anywhere in its body)
    /// are `tree_locals`.
    pub(crate) fn new(tree_locals: std::collections::BTreeSet<String>) -> Self {
        Self {
            consts: std::collections::BTreeMap::new(),
            tree_locals,
        }
    }

    fn with<T>(&mut self, tokens: &[Token], f: impl FnOnce(&mut Parser) -> Result<T>) -> Result<T> {
        let mut tokens = tokens.to_vec();
        if !tokens.last().is_some_and(|t| t.kind == TokenKind::Eof) {
            let span = tokens.last().map_or(Span::new(1, 1), |t| t.span);
            tokens.push(Token {
                kind: TokenKind::Eof,
                span,
            });
        }
        let mut parser = Parser {
            tokens,
            pos: 0,
            depth: 0,
            consts: std::mem::take(&mut self.consts),
            tree_locals: std::mem::take(&mut self.tree_locals),
            lenient: false,
        };
        let out = f(&mut parser);
        self.consts = parser.consts;
        self.tree_locals = parser.tree_locals;
        out
    }

    /// The statements of one line's tokens, as the statements of a block read them: a
    /// `const NAME = value;` declares a constant for the lines after it and gives no statement.
    pub(crate) fn stmts(&mut self, tokens: &[Token]) -> Result<Vec<Stmt>> {
        self.with(tokens, |p| {
            let mut stmts = Vec::new();
            while p.peek().kind != TokenKind::Eof {
                if matches!(&p.peek().kind, TokenKind::Ident(kw) if kw == "const")
                    && matches!(p.peek_at(1).kind, TokenKind::Ident(_))
                {
                    p.parse_const_decl()?;
                    continue;
                }
                stmts.push(p.parse_stmt()?);
            }
            Ok(stmts)
        })
    }

    /// One condition (an `if` or `while` test) filling `tokens`.
    pub(crate) fn cond(&mut self, tokens: &[Token]) -> Result<Condition> {
        self.with(tokens, |p| {
            let cond = p.parse_condition()?;
            match &p.peek().kind {
                TokenKind::Eof => Ok(cond),
                other => Err(Error::at(
                    p.span(),
                    format!("expected '{{', found {other:?}"),
                )),
            }
        })
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
    /// The current tree's named constants (`const NAME = value;`), in scope from their
    /// declaration to the end of the tree.
    consts: std::collections::BTreeMap<String, ConstValue>,
    /// Every name the current tree declares as a local (`let x`, `local x`). `.air` locals are
    /// tree-wide, so such a name is a local everywhere in the tree, never a constant.
    tree_locals: std::collections::BTreeSet<String>,
    /// See [`parse_module_lenient`].
    lenient: bool,
}

/// The value of a tree-level named constant.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ConstValue {
    /// An integer: usable wherever `.air` takes an integer literal, and as a literal operand.
    Int(i64),
    /// An operand (`bcon[t:e]`, ..): usable as an operand only.
    Operand(Operand),
}

impl Parser {
    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().expect("lexer emits Eof"))
    }

    fn peek_at(&self, offset: usize) -> &Token {
        self.tokens
            .get(self.pos + offset)
            .unwrap_or_else(|| self.tokens.last().expect("lexer emits Eof"))
    }

    fn bump(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn span(&self) -> Span {
        self.peek().span
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        if &self.peek().kind == kind {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, kind: &TokenKind, description: &str) -> Result<Span> {
        let tok = self.peek().clone();
        if &tok.kind == kind {
            self.bump();
            Ok(tok.span)
        } else {
            Err(Error::at(
                tok.span,
                format!("expected {description}, found {:?}", tok.kind),
            ))
        }
    }

    fn expect_ident(&mut self, description: &str) -> Result<(String, Span)> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Ident(s) => Ok((s, tok.span)),
            other => Err(Error::at(
                tok.span,
                format!("expected {description}, found {other:?}"),
            )),
        }
    }

    fn expect_string(&mut self, description: &str) -> Result<(String, Span)> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Str(s) => Ok((s, tok.span)),
            other => Err(Error::at(
                tok.span,
                format!("expected {description}, found {other:?}"),
            )),
        }
    }

    fn expect_int(&mut self, description: &str) -> Result<(i64, Span)> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Int(v) => Ok((v, tok.span)),
            TokenKind::Ident(ref name) if !self.tree_locals.contains(name) => {
                match self.consts.get(name) {
                    Some(&ConstValue::Int(v)) => Ok((v, tok.span)),
                    None if self.lenient => Ok((0, tok.span)),
                    _ => Err(Error::at(
                        tok.span,
                        format!("expected {description}, found {:?}", tok.kind),
                    )),
                }
            }
            other => Err(Error::at(
                tok.span,
                format!("expected {description}, found {other:?}"),
            )),
        }
    }

    fn expect_u8(&mut self, description: &str) -> Result<u8> {
        let (v, span) = self.expect_int(description)?;
        u8::try_from(v).map_err(|_| Error::at(span, format!("{description} {v} out of u8 range")))
    }

    fn expect_i8(&mut self, description: &str) -> Result<i8> {
        let (v, span) = self.expect_int(description)?;
        i8::try_from(v).map_err(|_| Error::at(span, format!("{description} {v} out of i8 range")))
    }

    fn expect_u16(&mut self, description: &str) -> Result<u16> {
        let (v, span) = self.expect_int(description)?;
        u16::try_from(v).map_err(|_| Error::at(span, format!("{description} {v} out of u16 range")))
    }

    fn expect_i16(&mut self, description: &str) -> Result<i16> {
        let (v, span) = self.expect_int(description)?;
        i16::try_from(v).map_err(|_| Error::at(span, format!("{description} {v} out of i16 range")))
    }

    fn expect_u32(&mut self, description: &str) -> Result<u32> {
        let (v, span) = self.expect_int(description)?;
        u32::try_from(v).map_err(|_| Error::at(span, format!("{description} {v} out of u32 range")))
    }
}
