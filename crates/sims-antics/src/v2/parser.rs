//! Recursive-descent parser for the high-level `.antics` v2 authoring language.

use crate::art::FurnitureShape;
use crate::audio::SoundPreset;
use crate::error::{Error, Result, Span};
use crate::node_order::DeadNode;
use crate::parser::motive_by_name;
use crate::v2::ast::{
    AbiParam, AbiParamSlot, AdvertiseDecl, BconTableDecl, BitflagVariant, BitflagsDecl, CallArg,
    Capability, ConstDecl, ConstIntExpr, ContextParam, ContextSig, EnumDecl, EnumVariant,
    ErrorExit, ExternBconDecl, ExternBconEntry, ExternFnDecl, ExternFrame, ExternModDecl,
    FLAG_LIST_METHODS, FnDecl, FnParam, ForEachIter, FunctionalDecl, GuardBody, GuardDecl,
    GuardInit, GuidValue, ImplObjectDecl, InteractionDecl, LifecycleBlock, LifecycleKind, MatchArm,
    MatchExprArm, MatchPattern, MetaField, MetaFieldKind, MutexInner, ObjectDecl, ObjectMember,
    OnLocked, ParamAssignDecl, ParamDecl, ParamType, ParamValue, RangeEnd, ReturnAbi, SelfReceiver,
    SimAccess, SlotDecl, SoundDecl, SpriteDecl, StateDecl, StateInitValue, StateType, StringsDecl,
    TableAction, TableEntryDecl, TableGuard, TemplateDecl, TestDecl, TileDecl, TreeFrame,
    TreeMemberDecl, UseDecl, UseItem, V2AssignOp, V2BinOp, V2Expr, V2File, V2Item, V2Stmt, V2Type,
    V2UnaryOp, VariantDecl,
};
use crate::v2::attrs::{Attr, AttrArg, AttrValue, BconTableAttr, ItemAttrs, StringsAttr};
use crate::v2::lexer::{Token, TokenKind, tokenize};
use crate::v2::specialize::{self, BlockItem, ConstBinding};
use std::collections::{BTreeMap, BTreeSet};

mod branches;
mod decls;
mod exprs;
mod interactions;
mod items;
mod loops;
mod meta;
mod object;
mod state_slots;
mod stmts;
mod v3;

const MAX_NESTING_DEPTH: usize = 300;

/// Highest explicit `#[slot(N)] state name` attribute index accepted by the parser.
pub(crate) const MAX_STATE_SLOT: u16 = 255;

/// The engine globals `world.<name>` names (`world.hour` is `global[0]`), as the engine uses
/// them (sims-vm `tick.rs`, `daily.rs`, `selection.rs`, `coop.rs`, `buy.rs`; sims-sim
/// `load.rs`).
pub const WORLD_GLOBALS: &[(&str, u8)] = &[
    ("hour", 0),
    ("day", 1),
    // The selected Sim's object ID (0 = none).
    ("selected_sim", 3),
    // 0 day, 1 dusk, 2 night, 3 dawn (`std::engine::TimeOfDay`).
    ("time_of_day", 4),
    ("minute", 5),
    ("second", 6),
    ("month", 7),
    ("year", 8),
    // The selected family's number.
    ("selected_family", 9),
    // The lot (house number) being played.
    ("house", 10),
    // The household's funds, split as `funds % 10000` and `funds / 10000` (sims-sim
    // `load.rs` `set_funds`).
    ("funds_low", 13),
    ("funds_high", 14),
    ("paused", 17),
    // The interface mode: 0 live, 1 build, 2 buy, 3 options, 4 camera (`std::engine::InterfaceMode`;
    // sims-vm `buy.rs` `panel_mode`).
    ("interface_mode", 19),
    // The installed-expansions mask (`std::flags::Expansions`).
    ("expansions", 20),
    ("days_played", 28),
    ("free_will", 30),
    // 1: unlimited funds (sims-vm `buy.rs` `BUDGET_MODE`).
    ("budget_mode", 32),
    // The hardware performance class, 0 to 2 (sims-sim `load.rs` `performance_class`).
    ("performance_class", 33),
];

/// v3.4 Wave 10E-1: engine globals `world.<name>` names that the lift does not write yet. The
/// lift (`sims-antics-lift` `nouns.rs`) and the lint (`sims-antics-lint` `decls.rs`,
/// `raw_forms.rs`) read [`WORLD_GLOBALS`] to spell and propose names, so these are kept apart
/// until a lift wave writes them and the corpus is relifted, and then move into it. The
/// parser reads both alike (`world_global`).
pub const WORLD_GLOBALS_UNLIFTED: &[(&str, u8)] = &[
    // The tutorial flag, nonzero while the lot is the tutorial house: families may not move
    // in, buy mode does not repeat a definition whose word 96 asks it to, and the
    // neighborhood's save writes the house number to `neighborhood.tutorial_house` (sims-vm
    // `lifecycle/move_in.rs`, `buy/tool.rs` `with_word_96`, `coop.rs` `GLOBAL_TUTORIAL`;
    // sims-sim `neighborhood_store/record.rs`). Not the `tutorial(mode)` primitive.
    ("tutorial", 26),
];

/// The global index of `world.<name>`.
pub(crate) fn world_global(name: &str) -> Option<u8> {
    WORLD_GLOBALS
        .iter()
        .chain(WORLD_GLOBALS_UNLIFTED)
        .find(|(n, _)| *n == name)
        .map(|&(_, i)| i)
}

/// Parses one or more object members from a source slice starting at `(start_line, start_col)`,
/// preserving exact file-relative spans for diagnostics and lowering errors.
///
/// `Ok(None)` when a block `const` in the slice takes its type from a name the slice does
/// not declare: whether that is a `const` item of the file, and of which type, is known only
/// to a whole-file parse, so the parse (success or error) may not be the file's.
pub(crate) fn parse_v2_object_members_at(
    source: &str,
    start_line: usize,
    start_col: usize,
) -> Result<Option<Vec<ObjectMember>>> {
    crate::deep_stack::run(|| {
        let mut inner = crate::v2::lexer::tokenize_at(source, start_line, start_col)?;
        let eof = inner.pop().unwrap_or(Token {
            kind: TokenKind::Eof,
            span: Span::new(start_line, start_col),
        });
        let mut tokens = Vec::with_capacity(inner.len() + 3);
        tokens.push(Token {
            kind: TokenKind::LBrace,
            span: Span::new(start_line, start_col),
        });
        tokens.extend(inner);
        tokens.push(Token {
            kind: TokenKind::RBrace,
            span: eof.span,
        });
        tokens.push(eof);
        let mut parser = slice_parser(tokens);
        let members = (|| {
            let members = parser.parse_impl_members()?;
            if !matches!(parser.peek_at(0).kind, TokenKind::Eof) {
                return Err(Error::at(
                    parser.span(),
                    "unexpected token after object member",
                ));
            }
            // A leftover tail is refused as the whole-file parser refuses it.
            if let Some(&span) = parser.tails.first() {
                return Err(Error::at(span, MISSING_SEMICOLON));
            }
            Ok(members)
        })();
        if parser.item_const_read {
            return Ok(None);
        }
        members.map(Some)
    })
}

/// Parses one lifecycle hook of an `impl Object for` block (its attributes through its body)
/// from a source slice starting at `(start_line, start_col)`, as the whole-file parser parses
/// it there, with exact file-relative spans; `Ok(None)` as for
/// [`parse_v2_object_members_at`].
pub(crate) fn parse_v2_lifecycle_hook_at(
    source: &str,
    start_line: usize,
    start_col: usize,
) -> Result<Option<crate::v2::ast::LifecycleBlock>> {
    crate::deep_stack::run(|| {
        let tokens = crate::v2::lexer::tokenize_at(source, start_line, start_col)?;
        let mut parser = slice_parser(tokens);
        let hook = (|| {
            let attrs = parser.parse_item_attrs()?;
            let hook =
                parser.parse_lifecycle_hook(&attrs, &mut std::collections::BTreeSet::new())?;
            if !matches!(parser.peek_at(0).kind, TokenKind::Eof) {
                return Err(Error::at(
                    parser.span(),
                    "unexpected token after lifecycle hook",
                ));
            }
            if let Some(&span) = parser.tails.first() {
                return Err(Error::at(span, MISSING_SEMICOLON));
            }
            Ok(hook)
        })();
        if parser.item_const_read {
            return Ok(None);
        }
        hook.map(Some)
    })
}

/// A parser over the tokens of a source slice outside any item.
fn slice_parser(tokens: Vec<Token>) -> Parser {
    Parser {
        tokens,
        pos: 0,
        depth: 0,
        bound_vars: std::collections::BTreeSet::new(),
        block_consts: Vec::new(),
        item_consts: BTreeMap::new(),
        item_const_read: false,
        tails: Vec::new(),
        arm_tails: Vec::new(),
        nonfinal_tails: Vec::new(),
        block_closures: Vec::new(),
        std_module: false,
        erase_unsafe_exprs: true,
        unsafe_depth: 0,
        syntax: None,
        block_boundary: None,
        bare_unsafe_at: None,
        let_chain_depth: None,
        stack_obj_first: None,
        dead_nodes_depth: None,
        dead_nodes: None,
        method_attrs: Vec::new(),
        v3: v3::V3Items::default(),
        tests: Vec::new(),
        impl_owner: None,
    }
}

/// Parses a `.antics` v2 source file into a [`V2File`] AST.
pub fn parse_v2_file(source: &str) -> Result<V2File> {
    parse_v2_source(source, false, false)
}

/// Parses a built-in `std` module, which alone may declare the prelude types (`Height`,
/// `Placement`).
pub fn parse_v2_std_file(source: &str) -> Result<V2File> {
    parse_v2_source(source, true, false)
}

/// Compilation sees exactly the operand shape inside each unsafe expression. Erase the
/// wrapper before parser and lowering decisions such as tail conversion and call staging.
pub(super) fn parse_v2_for_lowering(source: &str, std_module: bool) -> Result<V2File> {
    let mut file = parse_v2_for_loading(source, std_module)?;
    // Cursor handles read as the cursor (`let o: Object`, `#[stack_obj]` parameters).
    crate::v2::cursor::desugar_file(&mut file, &crate::v2::cursor::Imports::default())?;
    Ok(file)
}

/// [`parse_v2_for_lowering`] before the cursor desugar, which the module loader runs once the
/// file's imports (and the inline helpers of theirs that move the cursor) are known.
pub(super) fn parse_v2_for_loading(source: &str, std_module: bool) -> Result<V2File> {
    parse_v2_source(source, std_module, true)
}

fn parse_v2_source(source: &str, std_module: bool, erase_unsafe_exprs: bool) -> Result<V2File> {
    crate::deep_stack::run(|| {
        file_parser(tokenize(source)?, std_module, erase_unsafe_exprs).parse_file()
    })
}

#[derive(Default)]
pub struct ExprSyntax {
    pub ranges: BTreeMap<(usize, usize), std::ops::Range<usize>>,
    pub unsafe_openers: std::collections::BTreeSet<usize>,
    pub unsafe_closers: std::collections::BTreeSet<usize>,
}

#[derive(Default)]
struct ExprSyntaxTokens {
    ranges: Vec<(Span, usize, usize)>,
    unsafe_braces: Vec<(usize, usize)>,
}

/// Parses the source AST together with expression ranges needed for source edits and layout.
pub fn parse_v2_with_expr_syntax(source: &str) -> Result<(V2File, ExprSyntax)> {
    crate::deep_stack::run(|| {
        let mut ranges = Vec::new();
        let tokens = crate::v2::lexer::tokenize_with_ranges(source, &mut ranges)?;
        let mut parser = file_parser(tokens, false, false);
        parser.syntax = Some(ExprSyntaxTokens::default());
        let file = parser.parse_file()?;
        let syntax = parser.syntax.expect("syntax collection enabled");
        Ok((
            file,
            ExprSyntax {
                ranges: syntax
                    .ranges
                    .into_iter()
                    .filter_map(|(span, start, last)| {
                        Some((
                            (span.line, span.column),
                            ranges.get(start)?.start..ranges.get(last)?.end,
                        ))
                    })
                    .collect(),
                unsafe_openers: syntax
                    .unsafe_braces
                    .iter()
                    .map(|&(i, _)| ranges[i].start)
                    .collect(),
                unsafe_closers: syntax
                    .unsafe_braces
                    .iter()
                    .map(|&(_, i)| ranges[i].start)
                    .collect(),
            },
        ))
    })
}

fn file_parser(tokens: Vec<Token>, std_module: bool, erase_unsafe_exprs: bool) -> Parser {
    Parser {
        tokens,
        pos: 0,
        depth: 0,
        bound_vars: std::collections::BTreeSet::new(),
        block_consts: Vec::new(),
        item_consts: BTreeMap::new(),
        item_const_read: false,
        tails: Vec::new(),
        arm_tails: Vec::new(),
        nonfinal_tails: Vec::new(),
        block_closures: Vec::new(),
        std_module,
        erase_unsafe_exprs,
        unsafe_depth: 0,
        syntax: None,
        block_boundary: None,
        bare_unsafe_at: None,
        let_chain_depth: None,
        stack_obj_first: None,
        dead_nodes_depth: None,
        dead_nodes: None,
        method_attrs: Vec::new(),
        v3: v3::V3Items::default(),
        tests: Vec::new(),
        impl_owner: None,
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
    /// Every variable name bound so far in the function being parsed (parameters, `let`s,
    /// loop and event bindings; cleared where a function or tree starts). A block `const`
    /// may not read one of these: its value is substituted where it is used, by which time
    /// the variable may have changed.
    bound_vars: std::collections::BTreeSet<String>,
    /// The block `const`s in scope, innermost last, with their type where it is known
    /// (declared, or that of a literal or another block `const`).
    block_consts: Vec<(String, Option<&'static str>)>,
    /// The `const` items (file and object members) parsed so far, with their type.
    item_consts: BTreeMap<String, &'static str>,
    /// Whether a block `const` looked a name up in `item_consts`: a slice parser, which
    /// starts with none, then cannot tell what the whole-file parser decides there.
    item_const_read: bool,
    /// Expression statements written without `;` before a `}`: only a value-returning
    /// function body's last one is allowed (a tail expression, `return` of it).
    tails: Vec<Span>,
    /// Bare match-arm expressions (`0 => f(),`): statements in general, but the value of a
    /// value-returning function's final `match` (`match a { 0 => 1, _ => 2 }`).
    arm_tails: Vec<Span>,
    /// Tails and arm tails of a block whose last item, as written, is no statement (a block
    /// `const`, or in the lowering parse an `unsafe { }` block that declares nothing and is
    /// empty): none ends the block once those items are spelled away, so none is a value.
    nonfinal_tails: Vec<Span>,
    /// The closures whose body is a block (`|o| { .. }`), by span: a `SetToNext::..find(..)`
    /// test written so ends in its value, a tail ([`Parser::take_find_test_tail`]).
    block_closures: Vec<Span>,
    /// Parsing a built-in `std` module (`parse_v2_std_file`).
    std_module: bool,
    erase_unsafe_exprs: bool,
    /// The `unsafe { }` blocks and expressions being parsed (see [`UNSAFE_PARAM_COLUMN`]).
    ///
    /// [`UNSAFE_PARAM_COLUMN`]: crate::v2::ast::UNSAFE_PARAM_COLUMN
    unsafe_depth: usize,
    syntax: Option<ExprSyntaxTokens>,
    /// Depth of an expression followed by a block and the last ambiguous `unsafe` in it.
    block_boundary: Option<(usize, Option<usize>)>,
    bare_unsafe_at: Option<usize>,
    /// The nesting depth of the `if` condition being read as a Rust 2024 `let` chain
    /// ([`Parser::parse_if_stmt`]): a binary operator chain at this depth ends before
    /// `&& let Some(..)`, which starts the chain's next link.
    let_chain_depth: Option<usize>,
    /// Under `#[stack_obj]` on a statement other than a `SetToNext` walk
    /// ([`Parser::parse_stack_obj_walk`]): the number of `SetToNext::..first()`s read so far in
    /// the statement's own expressions, each spelled [`crate::v2::cursor::FIRST_STACK_OBJ`] (a
    /// block, and an `else if`, read with none).
    stack_obj_first: Option<usize>,
    /// The nesting depth of the tree body being parsed, where a trailing `dead_nodes { .. }`
    /// block may end it ([`Parser::parse_tree_body`]); `None` outside one.
    dead_nodes_depth: Option<usize>,
    /// The entries of the `dead_nodes` block that ended the tree body, and its span.
    dead_nodes: Option<(Span, Vec<DeadNode>)>,
    /// The `#[interaction(..)]` / `#[functional(..)]` attributes of the item being parsed, in
    /// source order (v3.0 Stage 3A).
    method_attrs: Vec<v3::MethodAttr>,
    /// The v3.0 objects and traits being assembled (`struct`, `impl .. for`, `trait`).
    v3: v3::V3Items,
    /// The `#[test] fn`s parsed so far ([`V2File::tests`]).
    tests: Vec<TestDecl>,
    /// The struct of the inherent `impl Name` block whose members are being parsed (the
    /// owner of a `#[test] fn` in it).
    impl_owner: Option<String>,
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

    fn eat_ident(&mut self, expected: &str) -> bool {
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == expected) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn is_ident(&self, expected: &str) -> bool {
        matches!(&self.peek().kind, TokenKind::Ident(s) if s == expected)
    }

    fn expect(&mut self, kind: &TokenKind, desc: &str) -> Result<Span> {
        let tok = self.peek().clone();
        if &tok.kind == kind {
            self.bump();
            Ok(tok.span)
        } else {
            Err(Error::at(
                tok.span,
                format!("expected {desc}, found {:?}", tok.kind),
            ))
        }
    }

    fn expect_ident(&mut self, desc: &str) -> Result<(String, Span)> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Ident(s) => Ok((s, tok.span)),
            other => Err(Error::at(
                tok.span,
                format!("expected {desc}, found {other:?}"),
            )),
        }
    }

    /// An identifier that introduces a binding. `stack_obj` is the running frame's stack object
    /// and cannot be rebound: lowering and its `stack_obj` analysis read the name as that cell.
    fn expect_binding_ident(&mut self, desc: &str) -> Result<(String, Span)> {
        let (name, span) = self.expect_ident(desc)?;
        if name == "stack_obj" {
            return Err(Error::at(
                span,
                format!("'stack_obj' is the frame's stack object and cannot be used as a {desc}"),
            ));
        }
        if name == "world" {
            return Err(Error::at(
                span,
                format!(
                    "'world' names the engine globals ('world.hour') and cannot be used as a {desc}"
                ),
            ));
        }
        // A binding named `self` would make `self.x` ambiguous: a field of the running object
        // (as everywhere else) or of the bound handle.
        if name == "self" {
            return Err(Error::at(
                span,
                format!(
                    "'self' always names the running object and cannot be used as a {desc}; \
                     choose another name (a Sim parameter is 'sim: Sim')"
                ),
            ));
        }
        self.bound_vars.insert(name.clone());
        Ok((name, span))
    }

    fn expect_string(&mut self, desc: &str) -> Result<(String, Span)> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Str(s) => Ok((s, tok.span)),
            other => Err(Error::at(
                tok.span,
                format!("expected {desc}, found {other:?}"),
            )),
        }
    }

    fn parse_signed_int(&mut self, desc: &str) -> Result<(i64, Span)> {
        let span = self.span();
        let neg = self.eat(&TokenKind::Minus);
        let _ = self.eat(&TokenKind::Plus);
        let tok = self.bump();
        match tok.kind {
            TokenKind::Int(v) => {
                let val = if neg {
                    v.checked_neg()
                        .ok_or_else(|| Error::at(span, format!("{desc} integer overflow")))?
                } else {
                    v
                };
                Ok((val, span))
            }
            other => Err(Error::at(
                tok.span,
                format!("expected {desc}, found {other:?}"),
            )),
        }
    }

    fn parse_signed_float(&mut self, desc: &str) -> Result<(f64, Span)> {
        let span = self.span();
        let neg = self.eat(&TokenKind::Minus);
        let _ = self.eat(&TokenKind::Plus);
        let tok = self.bump();
        match tok.kind {
            TokenKind::Float(v) => Ok((if neg { -v } else { v }, span)),
            TokenKind::Int(v) => Ok((if neg { -(v as f64) } else { v as f64 }, span)),
            other => Err(Error::at(
                tok.span,
                format!("expected {desc}, found {other:?}"),
            )),
        }
    }

    fn expect_u16(&mut self, desc: &str) -> Result<u16> {
        let (v, span) = self.parse_signed_int(desc)?;
        u16::try_from(v).map_err(|_| Error::at(span, format!("{desc} {v} out of u16 range")))
    }

    fn expect_i16(&mut self, desc: &str) -> Result<i16> {
        let (v, span) = self.parse_signed_int(desc)?;
        i16::try_from(v).map_err(|_| Error::at(span, format!("{desc} {v} out of i16 range")))
    }

    fn expect_u32(&mut self, desc: &str) -> Result<u32> {
        let (v, span) = self.parse_signed_int(desc)?;
        u32::try_from(v).map_err(|_| Error::at(span, format!("{desc} {v} out of u32 range")))
    }

    /// A `guid:` value: an integer literal or a `const` name (resolved during lowering).
    fn parse_guid_value(&mut self, desc: &str) -> Result<GuidValue> {
        if let TokenKind::Ident(name) = &self.peek().kind {
            let name = name.clone();
            self.bump();
            return Ok(GuidValue::Const(name));
        }
        Ok(GuidValue::Lit(self.expect_u32(desc)?))
    }

    fn expect_i32(&mut self, desc: &str) -> Result<i32> {
        let (v, span) = self.parse_signed_int(desc)?;
        i32::try_from(v).map_err(|_| Error::at(span, format!("{desc} {v} out of i32 range")))
    }

    fn expect_bool(&mut self, desc: &str) -> Result<bool> {
        let (ident, span) = self.expect_ident(desc)?;
        match ident.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            other => Err(Error::at(
                span,
                format!("expected boolean ('true' or 'false') for {desc}, found '{other}'"),
            )),
        }
    }

    fn enter_nesting(&mut self, span: Span) -> Result<()> {
        if self.depth >= MAX_NESTING_DEPTH {
            return Err(Error::at(
                span,
                format!("nesting depth exceeds maximum of {MAX_NESTING_DEPTH}"),
            ));
        }
        self.depth += 1;
        Ok(())
    }

    fn leave_nesting(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    /// Parses every outer attribute (`#[name]`, `#[name(args)]`) in front of an item.
    fn parse_attrs(&mut self) -> Result<Vec<Attr>> {
        let mut out = Vec::new();
        while self.peek().kind == TokenKind::HashBracket {
            let span = self.span();
            self.bump();
            let (name, _) = self.expect_ident("attribute name")?;
            if matches!(name.as_str(), "interaction" | "functional" | "callback") {
                let attr = self.parse_method_attr(span, &name)?;
                self.method_attrs.push(attr);
                self.expect(&TokenKind::RBracket, "']' closing the attribute")?;
                out.push(Attr {
                    span,
                    name,
                    args: None,
                });
                continue;
            }
            let args = if self.eat(&TokenKind::LParen) {
                let mut args = Vec::new();
                while !self.eat(&TokenKind::RParen) {
                    let aspan = self.span();
                    let first = self.parse_attr_value()?;
                    let arg = match first {
                        AttrValue::Ident(key) if self.eat(&TokenKind::Assign) => AttrArg {
                            span: aspan,
                            key: Some(key),
                            value: self.parse_attr_value()?,
                        },
                        value => AttrArg {
                            span: aspan,
                            key: None,
                            value,
                        },
                    };
                    args.push(arg);
                    if !self.eat(&TokenKind::Comma) {
                        self.expect(&TokenKind::RParen, "')'")?;
                        break;
                    }
                }
                Some(args)
            } else {
                None
            };
            self.expect(&TokenKind::RBracket, "']' closing the attribute")?;
            out.push(Attr { span, name, args });
        }
        Ok(out)
    }

    fn parse_attr_value(&mut self) -> Result<AttrValue> {
        match &self.peek().kind {
            TokenKind::Str(s) => {
                let s = s.clone();
                self.bump();
                Ok(AttrValue::Str(s))
            }
            TokenKind::Ident(s) => {
                let s = s.clone();
                self.bump();
                Ok(AttrValue::Ident(s))
            }
            TokenKind::LBracket => {
                self.bump();
                let mut items = Vec::new();
                while !self.eat(&TokenKind::RBracket) {
                    // An integer, or `-` and an integer (no `+`, no doubled signs).
                    let neg = self.eat(&TokenKind::Minus);
                    let tok = self.bump();
                    let TokenKind::Int(v) = tok.kind else {
                        return Err(Error::at(
                            tok.span,
                            format!("expected a list entry (integer), found {:?}", tok.kind),
                        ));
                    };
                    items.push(if neg { -v } else { v });
                    if !self.eat(&TokenKind::Comma) {
                        self.expect(&TokenKind::RBracket, "']'")?;
                        break;
                    }
                }
                Ok(AttrValue::List(items))
            }
            _ => {
                let (v, _) = self.parse_signed_int("attribute value (integer, string, or name)")?;
                Ok(AttrValue::Int(v))
            }
        }
    }

    /// Parses the attributes in front of an item into their facts.
    fn parse_item_attrs(&mut self) -> Result<ItemAttrs> {
        self.method_attrs.clear();
        let attrs = self.parse_attrs()?;
        ItemAttrs::collect(attrs)
    }
}

#[cold]
#[inline(never)]
fn expr_nesting_err(span: Span) -> Error {
    Error::at(
        span,
        format!("expression nesting exceeds maximum depth of {MAX_NESTING_DEPTH}"),
    )
}

#[cold]
#[inline(never)]
fn unknown_world_global_err(span: Span, field: &str) -> Error {
    Error::at(
        span,
        format!(
            "unknown engine global 'world.{field}' (expected {}; or write 'global[N]')",
            WORLD_GLOBALS
                .iter()
                .chain(WORLD_GLOBALS_UNLIFTED)
                .map(|(n, _)| *n)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    )
}

/// Maps an addressable BCON chunk id to its SimAntics operand table index (`address >> 7`),
/// matching `sims-vm`'s `Program::constant`.
pub(crate) fn bcon_chunk_table(id: u16) -> Option<u16> {
    match id {
        4096..=4159 => Some(id - 4096),
        8192..=8255 => Some(id - 8192 + 64),
        256..=319 => Some(id - 256 + 128),
        _ => None,
    }
}

/// Derives a `snake_case` call identifier from a tree label (`"CT - Is Fridge"` -> `ct_is_fridge`).
pub fn snake_case_ident(label: &str) -> String {
    let mut out = String::new();
    let mut pending_sep = false;
    let mut prev_lower = false;
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() {
            if ch.is_ascii_uppercase() && prev_lower {
                pending_sep = true;
            }
            if pending_sep && !out.is_empty() {
                out.push('_');
            }
            pending_sep = false;
            prev_lower = ch.is_ascii_lowercase() || ch.is_ascii_digit();
            out.push(ch.to_ascii_lowercase());
        } else {
            pending_sep = true;
            prev_lower = false;
        }
    }
    if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert_str(0, "tree_");
    }
    out
}

fn default_routing_slot(span: Span, name: String) -> SlotDecl {
    SlotDecl {
        span,
        name,
        kind: 3,
        offset: [0.0, -0.75, 0.0],
        standing: 1,
        sitting: 0,
        ground: 1,
        flags: 1,
        snap_target: -1,
        proximity: [0, 0, 0],
        max_size: 100,
        gradient: 0.0,
        height: 5,
        facing: 0,
        resolution: 16,
    }
}

fn default_container_slot(span: Span, name: String) -> SlotDecl {
    SlotDecl {
        span,
        name,
        kind: 0,
        offset: [0.0, 0.0, 0.64],
        standing: 0,
        sitting: 0,
        ground: 0,
        flags: 1,
        snap_target: -1,
        proximity: [0, 0, 0],
        max_size: 100,
        gradient: 0.0,
        height: 5,
        facing: 0,
        resolution: 16,
    }
}

const EXTERN_LIBRARY_ON_BCON: &str = "only 'extern mod' takes a semi-global library ('extern \"Lib\" mod name { .. }'), not '#[bcon] extern mod'";
const REMOVED_BCON: &str = "the 'bcon' keyword was removed: use '#[bcon(id = N, label = \"Label\")] mod Name { const entry: i16 = value; }' instead";
const REMOVED_EXTERN_BCON: &str = "the 'extern bcon' syntax was removed: use '#[bcon] extern mod name { #[addr(N)] const entry: i16; }' instead";
const REMOVED_STRINGS: &str = "the 'strings' keyword was removed: use '#[strings(id = N, label = \"Label\")] const NAME: &[&str] = &[...];' instead";
const REMOVED_SOUND: &str = "the 'sound' keyword was removed: use 'const NAME: Sound = Sound::preset(\"...\");' or 'const NAME: Sound = Sound::fwav(N[, wav: \"...\"]);' instead";
const REMOVED_SLOT: &str = "the 'slot' keyword was removed: use 'const NAME: Slot = Slot::routing([x, y, z], ...);', 'const NAME: Slot = Slot::container([x, y, z], ...);', or 'const NAME: Slot = Slot { ... };' instead";
const REMOVED_PARAM: &str = "the 'param' keyword was removed: use 'const NAME: i16 [= value];' or 'const NAME: bool [= value];' (and override in inheriting objects with 'const NAME[: Type] = value;') instead";
/// A statement-position expression with no `;` that is not its function's value.
pub(super) const MISSING_SEMICOLON: &str = "expected ';' after this expression (one without ';' is a tail expression, allowed only as the last statement of a function that returns a value)";
const RETIRED_OBJECT: &str = "v3.0 retired 'object \"Name\" [from T] { .. }': declare the object as 'struct Name { fields }' with 'impl Default for Name', 'impl Object for Name { const NAME: &str = ..; const GUID: u32 = ..; .. }' and 'impl Name { methods }' (a template's 'impl T for Name')";
const RETIRED_TEMPLATE: &str = "v3.0 retired 'template T { .. }': declare 'trait T: Object { consts and methods }' (its states are fields of each object's 'struct')";
const RETIRED_BITFLAGS: &str =
    "v3.0 retired the 'bitflags' keyword: declare '#[bitflags] enum Name { Flag = bit, .. }'";
/// The message of a by-value Sim parameter (`sim: Sim`, or a handler's bare `sim`), a form
/// v3.0 retired.
fn retired_sim_value(name: &str) -> String {
    format!(
        "v3.0 retired the by-value Sim '{name}: Sim': write '{name}: &mut Sim', or '{name}: &Sim' where it never changes its Sim"
    )
}
/// Where `#[cancel_on_abort]` may go.
const CANCEL_ON_ABORT_TARGET: &str = "'#[cancel_on_abort]' goes on a 'while', 'loop' or range 'for' loop ('#[cancel_on_abort] while cond { .. }'), alone or with '#[temp(N)]'";

fn is_meta_field_name(name: &str) -> bool {
    matches!(
        name,
        "guid"
            | "price"
            | "description"
            | "category"
            | "object_type"
            | "type"
            | "objd_id"
            | "ttab_id"
            | "slot_id"
            | "ctss_id"
            | "dgrp_id"
            | "spr2_id"
            | "palt_id"
            | "master_id"
            | "interaction_group"
            | "data_58"
            | "attributes"
            | "sprite"
            | "graphics"
            | "tiles"
            | "semi_global"
    )
}

pub(crate) fn parse_furniture_shape(name: &str, span: Span) -> Result<FurnitureShape> {
    FurnitureShape::from_name(name).ok_or_else(|| {
        Error::at(
            span,
            format!(
                "unknown sprite shape '{name}' (expected one of: {})",
                FurnitureShape::valid_names()
            ),
        )
    })
}

pub(crate) fn parse_sound_preset(name: &str, span: Span) -> Result<SoundPreset> {
    SoundPreset::from_name(name).ok_or_else(|| {
        Error::at(
            span,
            format!(
                "unknown sound preset '{name}' (expected one of: {})",
                SoundPreset::valid_names()
            ),
        )
    })
}

/// A typed variant `SpriteShape::Variant` / `SoundPreset::Variant`: the `UpperCamelCase` of a
/// name in `names` that is its value's own name (`canonical`, the first name of each value;
/// an alias such as `"tv"` has no variant). `ty` names the enum in a diagnostic.
fn typed_name_variant<T: Copy>(
    ty: &str,
    variant: &str,
    span: Span,
    names: &[(&str, T)],
    canonical: impl Fn(T) -> &'static str,
) -> Result<T> {
    let own = || {
        names
            .iter()
            .filter(|&&(name, value)| canonical(value) == name)
    };
    if let Some(&(_, value)) = own().find(|&&(name, _)| upper_camel(name) == variant) {
        return Ok(value);
    }
    let valid: Vec<String> = own()
        .map(|&(name, _)| format!("{ty}::{}", upper_camel(name)))
        .collect();
    Err(Error::at(
        span,
        format!(
            "unknown variant '{ty}::{variant}' (expected one of: {})",
            valid.join(", ")
        ),
    ))
}

/// `snake_case` as `UpperCamelCase` (`"front_door"` → `"FrontDoor"`).
fn upper_camel(name: &str) -> String {
    name.split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + chars.as_str()
            })
        })
        .collect()
}

/// `SpriteShape::Variant`: a [`FurnitureShape`] by its own name's variant.
pub(crate) fn sprite_shape_variant(variant: &str, span: Span) -> Result<FurnitureShape> {
    typed_name_variant(
        "SpriteShape",
        variant,
        span,
        FurnitureShape::NAMES,
        FurnitureShape::name,
    )
}

/// `SoundPreset::Variant`: a [`SoundPreset`] by its name's variant.
pub(crate) fn sound_preset_variant(variant: &str, span: Span) -> Result<SoundPreset> {
    typed_name_variant(
        "SoundPreset",
        variant,
        span,
        SoundPreset::NAMES,
        SoundPreset::name,
    )
}

/// An expression statement `expr` as `return expr;`.
fn tail_to_return(stmt: &mut V2Stmt) {
    let V2Stmt::Expr { span, .. } = *stmt else {
        return;
    };
    if let V2Stmt::Expr { expr, .. } = std::mem::replace(stmt, V2Stmt::Break { span, label: None })
    {
        *stmt = V2Stmt::Return {
            span,
            value: Some(expr),
            bare_error: false,
        };
    }
}

/// `world` names the engine globals (`world.hour`), so no binding may take it.
fn reject_world_binding(name: &str, span: Span) -> Result<()> {
    if name == "world" {
        return Err(Error::at(
            span,
            "'world' names the engine globals ('world.hour') and cannot be used as a const binding",
        ));
    }
    if name == "self" {
        return Err(Error::at(
            span,
            "'self' always names the running object and cannot be used as a const binding; \
             choose another name",
        ));
    }
    Ok(())
}

/// An extern fn's `#[frame(args = N)]` or `#[frame(args = unknown)]`: its callee's frame width
/// when the parameters do not give it, as for a tree called through the temps. Other header
/// fields describe a tree's own body, which an extern fn does not have.
fn extern_frame(attrs: Vec<Attr>) -> Result<Option<(Span, ExternFrame)>> {
    const SPELLING: &str = "an extern fn takes '#[frame(args = N)]' or '#[frame(args = unknown)]'";
    let mut out = None;
    for attr in attrs {
        let frame = match attr.args.as_deref() {
            Some(
                [
                    AttrArg {
                        key: Some(key),
                        value,
                        ..
                    },
                ],
            ) if key == "args" => match value {
                AttrValue::Ident(v) if v == "unknown" => ExternFrame::Unknown,
                AttrValue::Int(n) => ExternFrame::Args(
                    u8::try_from(*n)
                        .map_err(|_| Error::at(attr.span, "'args' must fit in a byte (0..=255)"))?,
                ),
                _ => return Err(Error::at(attr.span, SPELLING)),
            },
            _ => return Err(Error::at(attr.span, SPELLING)),
        };
        if out.replace((attr.span, frame)).is_some() {
            return Err(Error::at(attr.span, "duplicate #[frame]"));
        }
    }
    Ok(out)
}
