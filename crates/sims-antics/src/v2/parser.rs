//! Recursive-descent parser for the high-level `.antics` v2 authoring language.

use crate::art::FurnitureShape;
use crate::audio::SoundPreset;
use crate::error::{Error, Result, Span};
use crate::node_order::DeadNode;
use crate::parser::motive_by_name;
use crate::v2::ast::{
    AbiParam, AbiParamSlot, AdvertiseDecl, BconTableDecl, BitflagVariant, BitflagsDecl, CallArg,
    ConstDecl, ConstIntExpr, EnumDecl, EnumVariant, ExternBconDecl, ExternBconEntry, ExternFnDecl,
    ExternFrame, ExternModDecl, FLAG_LIST_METHODS, FnDecl, FnParam, ForEachIter, FunctionalDecl,
    GuardBody, GuardDecl, GuidValue, ImplObjectDecl, InteractionDecl, LifecycleBlock,
    LifecycleKind, MatchArm, MatchExprArm, MatchPattern, MetaField, MetaFieldKind, ObjectDecl,
    ObjectMember, ParamAssignDecl, ParamDecl, ParamType, ParamValue, ReturnAbi, SelfReceiver,
    SlotDecl, SoundDecl, SpriteDecl, StateDecl, StateInitValue, StateType, StringsDecl,
    TemplateDecl, TileDecl, TreeFrame, TreeMemberDecl, UseDecl, UseItem, V2AssignOp, V2BinOp,
    V2Expr, V2File, V2Item, V2Stmt, V2Type, V2UnaryOp, VariantDecl,
};
use crate::v2::attrs::{Attr, AttrArg, AttrValue, BconTableAttr, ItemAttrs, StringsAttr};
use crate::v2::lexer::{Token, TokenKind, tokenize};
use crate::v2::specialize::{self, Arm, BlockItem, ConstBinding, Selector};
use std::collections::BTreeSet;

const MAX_NESTING_DEPTH: usize = 300;

/// Highest explicit `#[slot(N)] state name` attribute index accepted by the parser.
pub(crate) const MAX_STATE_SLOT: u16 = 255;

/// The engine globals `world.<name>` names (`world.hour` is `global[0]`), as the engine uses
/// them (sims-vm `tick.rs`, `daily.rs`, `selection.rs`, `coop.rs`, `buy.rs`; sims-sim
/// `load.rs`).
pub(crate) const WORLD_GLOBALS: &[(&str, u8)] = &[
    ("hour", 0),
    ("day", 1),
    // The selected Sim's object ID (0 = none).
    ("selected_sim", 3),
    // 0 day, 1 dusk, 2 night, 3 dawn.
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
    // The interface mode: 0 live, 1 build, 2 buy, 3 options, 4 camera (sims-vm `buy.rs`
    // `panel_mode`).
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

/// The global index of `world.<name>`.
pub(crate) fn world_global(name: &str) -> Option<u8> {
    WORLD_GLOBALS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|&(_, i)| i)
}

/// Parses one or more object members from a source slice starting at `(start_line, start_col)`,
/// preserving exact file-relative spans for diagnostics and lowering errors.
pub(crate) fn parse_v2_object_members_at(
    source: &str,
    start_line: usize,
    start_col: usize,
) -> Result<Vec<ObjectMember>> {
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
        let mut parser = Parser {
            tokens,
            pos: 0,
            depth: 0,
            bound_vars: std::collections::BTreeSet::new(),
            tails: Vec::new(),
            arm_tails: Vec::new(),
            std_module: false,
            dead_nodes_depth: None,
            dead_nodes: None,
        };
        let members = parser.parse_object_members()?;
        if !matches!(parser.peek_at(0).kind, TokenKind::Eof) {
            return Err(Error::at(
                parser.span(),
                "unexpected token after object member",
            ));
        }
        Ok(members)
    })
}

/// Parses a `.antics` v2 source file into a [`V2File`] AST.
pub fn parse_v2_file(source: &str) -> Result<V2File> {
    parse_v2_source(source, false)
}

/// Parses a built-in `std` module, which alone may declare the prelude types (`Height`,
/// `Placement`).
pub(crate) fn parse_v2_std_file(source: &str) -> Result<V2File> {
    parse_v2_source(source, true)
}

fn parse_v2_source(source: &str, std_module: bool) -> Result<V2File> {
    crate::deep_stack::run(|| parse_v2_source_on_stack(source, std_module))
}

fn parse_v2_source_on_stack(source: &str, std_module: bool) -> Result<V2File> {
    let tokens = tokenize(source)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
        bound_vars: std::collections::BTreeSet::new(),
        tails: Vec::new(),
        arm_tails: Vec::new(),
        std_module,
        dead_nodes_depth: None,
        dead_nodes: None,
    };
    parser.parse_file()
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
    /// Every variable name bound so far in the file (parameters, `let`s, loop and event
    /// bindings). A const binding may not yield one of these: a variable can change, or be
    /// written through a frame-word alias, between the test and a use in the region.
    bound_vars: std::collections::BTreeSet<String>,
    /// Expression statements written without `;` before a `}`: only a value-returning
    /// function body's last one is allowed (a tail expression, `return` of it).
    tails: Vec<Span>,
    /// Bare match-arm expressions (`0 => f(),`): statements in general, but the value of a
    /// value-returning function's final `match` (`match a { 0 => 1, _ => 2 }`).
    arm_tails: Vec<Span>,
    /// Parsing a built-in `std` module (`parse_v2_std_file`).
    std_module: bool,
    /// The nesting depth of the tree body being parsed, where a trailing `dead_nodes { .. }`
    /// block may end it ([`Parser::parse_tree_body`]); `None` outside one.
    dead_nodes_depth: Option<usize>,
    /// The entries of the `dead_nodes` block that ended the tree body, and its span.
    dead_nodes: Option<(Span, Vec<DeadNode>)>,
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
        let attrs = self.parse_attrs()?;
        ItemAttrs::collect(attrs)
    }

    fn parse_file(&mut self) -> Result<V2File> {
        let mut uses = Vec::new();
        let mut items = Vec::new();
        while self.peek().kind != TokenKind::Eof {
            let span = self.span();
            let attrs = self.parse_item_attrs()?;
            if self.eat_ident("use") {
                attrs.only(&[], "a 'use' declaration")?;
                uses.push(self.parse_use(span)?);
                continue;
            }
            let is_pub = self.eat_ident("pub");
            if self.is_ident("fn") {
                attrs.only(&["inline"], "a top-level 'fn' (an inline helper)")?;
            } else if self.is_ident("extern") {
                attrs.only(&["bcon"], "a top-level 'extern mod'")?;
                if let Some(bt) = &attrs.bcon_table {
                    return Err(Error::at(
                        bt.span,
                        "use bare '#[bcon]' (without arguments) on 'extern mod'",
                    ));
                }
                if let Some((aspan, _)) = attrs.address {
                    return Err(Error::at(
                        aspan,
                        "use bare '#[bcon]' (without arguments) on 'extern mod'",
                    ));
                }
            } else if self.is_ident("mod") {
                return Err(Error::at(
                    self.span(),
                    "'#[bcon(..)] mod' is only allowed inside an 'object' or 'template' (use '#[bcon] extern mod' at top level)",
                ));
            } else if attrs.strings.is_some() {
                return Err(Error::at(
                    attrs.strings.as_ref().unwrap().span,
                    "'#[strings(..)] const' is only allowed inside an 'object' or 'template'",
                ));
            } else {
                attrs.only(&[], "a top-level item")?;
            }
            let (kw, kw_span) = self.expect_ident(
                "top-level item ('use', 'const', 'fn', 'template', 'object', 'enum', 'bitflags', 'extern')",
            )?;
            match kw.as_str() {
                "extern" => {
                    let library = self.parse_extern_library()?;
                    let (what, wspan) = self.expect_ident("'mod' after 'extern'")?;
                    match what.as_str() {
                        "mod" if attrs.bcon_bare.is_some() => {
                            if library.is_some() {
                                return Err(Error::at(wspan, EXTERN_LIBRARY_ON_BCON));
                            }
                            items
                                .push(V2Item::ExternBcon(self.parse_extern_bcon(kw_span, is_pub)?));
                        }
                        "mod" => items.push(V2Item::ExternMod(
                            self.parse_extern_mod(kw_span, is_pub, library)?,
                        )),
                        "bcon" => {
                            return Err(Error::at(wspan, REMOVED_EXTERN_BCON));
                        }
                        other => {
                            return Err(Error::at(
                                wspan,
                                format!("expected 'mod' after 'extern', found '{other}'"),
                            ));
                        }
                    }
                }
                "bcon" => return Err(Error::at(kw_span, REMOVED_BCON)),
                "strings" => return Err(Error::at(kw_span, REMOVED_STRINGS)),
                "sound" => return Err(Error::at(kw_span, REMOVED_SOUND)),
                "slot" => return Err(Error::at(kw_span, REMOVED_SLOT)),
                "param" => return Err(Error::at(kw_span, REMOVED_PARAM)),
                "const" => items.push(V2Item::Const(self.parse_const(kw_span, is_pub)?)),
                "fn" => items.push(V2Item::Fn(self.parse_fn(kw_span, is_pub, false)?)),
                "template" => items.push(V2Item::Template(self.parse_template(kw_span, is_pub)?)),
                "enum" => items.push(V2Item::Enum(self.parse_enum(kw_span, is_pub)?)),
                "bitflags" => items.push(V2Item::Bitflags(self.parse_bitflags(kw_span, is_pub)?)),
                "object" => {
                    if is_pub {
                        return Err(Error::at(
                            span,
                            "'object' declarations cannot be marked 'pub' (objects are automatically importable by type name)",
                        ));
                    }
                    items.push(V2Item::Object(self.parse_object(kw_span)?));
                }
                "impl" => {
                    return Err(Error::at(
                        kw_span,
                        "'impl Object { ... }' belongs inside an 'object' or 'template' body, not at file top level",
                    ));
                }
                other => {
                    return Err(Error::at(
                        kw_span,
                        format!(
                            "unexpected top-level keyword '{other}' in .antics v2 file \
                             (expected 'use', 'pub', 'const', 'fn', 'template', 'enum', 'bitflags', 'extern', or 'object')"
                        ),
                    ));
                }
            }
        }
        if let Some(&span) = self.tails.first() {
            return Err(Error::at(
                span,
                "expected ';' after this expression (one without ';' is a tail expression, allowed only as the last statement of a function that returns a value)",
            ));
        }
        Ok(V2File { uses, items })
    }

    /// A function body; with `value`, a last expression without `;` is its `return`.
    fn parse_fn_body(&mut self, value: bool) -> Result<Vec<V2Stmt>> {
        let mut body = self.parse_block()?;
        if value {
            // Spans are dropped from the tail lists only after the whole body is converted:
            // `const` specialization copies the code after a `const X = if ..` into each
            // branch, so one tail can end several copies.
            let mut used = Vec::new();
            self.tails_to_returns(&mut body, &mut used);
            self.tails.retain(|t| !used.contains(t));
            self.arm_tails.retain(|t| !used.contains(t));
        }
        Ok(body)
    }

    /// Turns the tail expression ending `body` into `return <expr>;`, looking through a final
    /// `if` / `match` statement into each of its branches (`if a > b { a } else { b }`,
    /// `match a { 0 => 1, _ => 2 }`). Each converted span is pushed to `used`.
    fn tails_to_returns(&self, body: &mut [V2Stmt], used: &mut Vec<Span>) {
        match body.last_mut() {
            Some(last @ V2Stmt::Expr { .. }) => {
                if let V2Stmt::Expr { span, .. } = last
                    && self.tails.contains(span)
                {
                    used.push(*span);
                    tail_to_return(last);
                }
            }
            Some(
                V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                }
                | V2Stmt::IfLetSome {
                    then_body,
                    else_body,
                    ..
                },
            ) => {
                self.tails_to_returns(then_body, used);
                self.tails_to_returns(else_body, used);
            }
            Some(V2Stmt::Match { arms, .. }) => {
                for arm in arms {
                    // A bare arm (`0 => 1,`) is the arm's value.
                    if let [last @ V2Stmt::Expr { .. }] = arm.body.as_mut_slice()
                        && let V2Stmt::Expr { span, .. } = last
                        && self.arm_tails.contains(span)
                    {
                        used.push(*span);
                        tail_to_return(last);
                    } else {
                        self.tails_to_returns(&mut arm.body, used);
                    }
                }
            }
            _ => {}
        }
    }

    /// The `as alias` after an imported item, if any. The name it binds may not be `self`,
    /// which always names the running object.
    fn parse_use_alias(&mut self, item: &str, item_span: Span) -> Result<Option<String>> {
        let (alias, span) = if self.eat_ident("as") {
            let (alias, span) = self.expect_ident("import alias")?;
            (Some(alias), span)
        } else {
            (None, item_span)
        };
        if alias.as_deref().unwrap_or(item) == "self" {
            return Err(Error::at(
                span,
                "'self' always names the running object and cannot be imported as a name; \
                 choose another alias",
            ));
        }
        Ok(alias)
    }

    fn parse_use(&mut self, span: Span) -> Result<UseDecl> {
        let mut segs = Vec::new();
        let (first, _) = self.expect_ident("module path segment")?;
        segs.push(first);
        let mut items = Vec::new();

        while self.eat(&TokenKind::ColonColon) {
            if self.peek().kind == TokenKind::Star {
                // `use pack::module::*;`: every `pub` item (local items shadow them).
                let star = self.bump().span;
                items.push(UseItem {
                    span: star,
                    name: "*".to_owned(),
                    alias: None,
                });
                break;
            }
            if self.eat(&TokenKind::LBrace) {
                while !self.eat(&TokenKind::RBrace) {
                    let (name, ispan) = self.expect_ident("imported item name")?;
                    let alias = self.parse_use_alias(&name, ispan)?;
                    items.push(UseItem {
                        span: ispan,
                        name,
                        alias,
                    });
                    if !self.eat(&TokenKind::Comma) {
                        self.expect(&TokenKind::RBrace, "'}'")?;
                        break;
                    }
                }
                break;
            }
            let (seg, seg_span) = self.expect_ident("module or item name")?;
            if self.peek().kind == TokenKind::ColonColon {
                segs.push(seg);
            } else {
                let alias = self.parse_use_alias(&seg, seg_span)?;
                items.push(UseItem {
                    span: seg_span,
                    name: seg,
                    alias,
                });
                break;
            }
        }

        self.expect(&TokenKind::Semicolon, "';'")?;
        if segs.len() < 2 || items.is_empty() {
            return Err(Error::at(
                span,
                "use import must specify at least '<pack>::<module>::<Item>'",
            ));
        }
        Ok(UseDecl {
            span,
            module_path: segs,
            items,
        })
    }

    fn parse_enum(&mut self, span: Span, is_pub: bool) -> Result<EnumDecl> {
        let (name, nspan) = self.expect_ident("enum name")?;
        if crate::v2::ast::is_reserved_type_name(&name)
            && !(self.std_module && crate::v2::ast::is_std_prelude_type_name(&name))
        {
            return Err(Error::at(
                nspan,
                format!("'{name}' is a reserved built-in type name"),
            ));
        }
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut variants = Vec::new();
        let mut seen = BTreeSet::new();
        let mut seen_vals = BTreeSet::new();
        let mut next_val: i32 = 0;
        while !self.eat(&TokenKind::RBrace) {
            let (vname, vspan) = self.expect_ident("enum variant name")?;
            if !seen.insert(vname.clone()) {
                return Err(Error::at(
                    vspan,
                    format!("duplicate variant '{vname}' in enum '{name}'"),
                ));
            }
            let value = if self.eat(&TokenKind::Assign) {
                let v = self.expect_i16("enum discriminant")?;
                next_val = i32::from(v) + 1;
                v
            } else {
                let v = i16::try_from(next_val).map_err(|_| {
                    Error::at(
                        vspan,
                        format!("enum '{name}' variant '{vname}' discriminant overflows i16"),
                    )
                })?;
                next_val += 1;
                v
            };
            if !seen_vals.insert(value) {
                return Err(Error::at(
                    vspan,
                    format!("duplicate discriminant value {value} in enum '{name}'"),
                ));
            }
            variants.push(EnumVariant {
                span: vspan,
                name: vname,
                value,
            });
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        self.eat(&TokenKind::Semicolon);
        if variants.is_empty() {
            return Err(Error::at(
                span,
                format!("enum '{name}' must declare at least one variant"),
            ));
        }
        Ok(EnumDecl {
            span,
            is_pub,
            name,
            variants,
        })
    }

    fn parse_bitflags(&mut self, span: Span, is_pub: bool) -> Result<BitflagsDecl> {
        let (name, nspan) = self.expect_ident("bitflags name")?;
        if crate::v2::ast::is_reserved_type_name(&name)
            && !(self.std_module && crate::v2::ast::is_std_prelude_type_name(&name))
        {
            return Err(Error::at(
                nspan,
                format!("'{name}' is a reserved built-in type name"),
            ));
        }
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut flags = Vec::new();
        let mut seen = BTreeSet::new();
        let mut seen_bits = BTreeSet::new();
        let mut next_bit: u16 = 1;
        while !self.eat(&TokenKind::RBrace) {
            let (fname, fspan) = self.expect_ident("bitflag name")?;
            if fname == "None" {
                return Err(Error::at(
                    fspan,
                    format!("'None' is reserved for the empty bitmask (0) on bitflags '{name}'"),
                ));
            }
            if !seen.insert(fname.clone()) {
                return Err(Error::at(
                    fspan,
                    format!("duplicate flag '{fname}' in bitflags '{name}'"),
                ));
            }
            let bit_u16 = if self.eat(&TokenKind::Assign) {
                let b = self.expect_u16("1-based bitflag index (1..=16)")?;
                next_bit = b.saturating_add(1);
                b
            } else {
                let b = next_bit;
                next_bit = next_bit.saturating_add(1);
                b
            };
            if !(1..=16).contains(&bit_u16) {
                return Err(Error::at(
                    fspan,
                    format!(
                        "bitflags '{name}::{fname}' bit index {bit_u16} must be in 1..=16 \
                         (SimAntics 1-based bit positions)"
                    ),
                ));
            }
            if !seen_bits.insert(bit_u16) {
                return Err(Error::at(
                    fspan,
                    format!("duplicate bit index {bit_u16} in bitflags '{name}'"),
                ));
            }
            flags.push(BitflagVariant {
                span: fspan,
                name: fname,
                bit: bit_u16 as u8,
            });
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        self.eat(&TokenKind::Semicolon);
        if flags.is_empty() {
            return Err(Error::at(
                span,
                format!("bitflags '{name}' must declare at least one flag"),
            ));
        }
        Ok(BitflagsDecl {
            span,
            is_pub,
            name,
            flags,
        })
    }

    fn parse_type(&mut self) -> Result<V2Type> {
        let span = self.span();
        if self.eat(&TokenKind::Amp) {
            if !self.eat_ident("mut") {
                return Err(Error::at(
                    span,
                    "only mutable references '&mut <type>' are supported",
                ));
            }
            self.enter_nesting(span)?;
            let inner = self.parse_type();
            self.leave_nesting();
            let inner = inner?;
            match inner {
                V2Type::Bool | V2Type::I16 | V2Type::ObjectId | V2Type::Named(_) => {
                    return Ok(V2Type::MutRef(Box::new(inner)));
                }
                other => {
                    return Err(Error::at(
                        span,
                        format!(
                            "cannot take '&mut' of type '{}' (supported: bool, i16, ObjectId, enum, bitflags)",
                            other.display_name()
                        ),
                    ));
                }
            }
        }
        let (name, _nspan) = self.expect_ident("type name")?;
        match name.as_str() {
            "i16" => Ok(V2Type::I16),
            "bool" => Ok(V2Type::Bool),
            "Sim" => Ok(V2Type::Sim),
            "Object" => Ok(V2Type::Object),
            "ObjectId" => Ok(V2Type::ObjectId),
            "Motive" => Ok(V2Type::Motive),
            "Skill" => Ok(V2Type::Skill),
            "Sound" => Ok(V2Type::Sound),
            "Slot" => Ok(V2Type::Slot),
            "Guid" => Ok(V2Type::Guid),
            other => Ok(V2Type::Named(other.to_owned())),
        }
    }

    /// Parses an explicit `&self` or `&mut self` receiver at the start of a parameter list.
    /// Rejects by-value `self` / `mut self` with a crisp diagnostic.
    fn parse_self_receiver(&mut self) -> Result<Option<(SelfReceiver, Span)>> {
        if self.peek().kind == TokenKind::Amp {
            let amp_span = self.span();
            let is_mut_self = matches!(&self.peek_at(1).kind, TokenKind::Ident(s) if s == "mut")
                && matches!(&self.peek_at(2).kind, TokenKind::Ident(s) if s == "self");
            let is_ref_self = matches!(&self.peek_at(1).kind, TokenKind::Ident(s) if s == "self");
            if is_mut_self {
                self.bump(); // '&'
                self.bump(); // 'mut'
                self.bump(); // 'self'
                return Ok(Some((SelfReceiver::MutRef, amp_span)));
            }
            if is_ref_self {
                self.bump(); // '&'
                self.bump(); // 'self'
                return Ok(Some((SelfReceiver::Ref, amp_span)));
            }
        }
        if self.is_ident("self")
            && matches!(self.peek_at(1).kind, TokenKind::Comma | TokenKind::RParen)
        {
            return Err(Error::at(
                self.span(),
                "by-value 'self' receiver is not supported: write '&self' or '&mut self'",
            ));
        }
        if self.is_ident("mut")
            && matches!(&self.peek_at(1).kind, TokenKind::Ident(s) if s == "self")
            && matches!(self.peek_at(2).kind, TokenKind::Comma | TokenKind::RParen)
        {
            return Err(Error::at(
                self.span(),
                "by-value 'mut self' receiver is not supported: write '&mut self'",
            ));
        }
        Ok(None)
    }

    fn parse_fn_params(
        &mut self,
        allow_defaults: bool,
        allow_receiver: bool,
    ) -> Result<(SelfReceiver, Vec<FnParam>)> {
        self.expect(&TokenKind::LParen, "'('")?;
        let mut receiver = SelfReceiver::None;
        let mut params = Vec::new();
        let mut seen_names = BTreeSet::new();
        let mut seen_default = false;
        let mut first = true;
        while !self.eat(&TokenKind::RParen) {
            if let Some((recv, rspan)) = self.parse_self_receiver()? {
                if !first {
                    return Err(Error::at(
                        rspan,
                        format!("'{}' must be the first parameter", recv.as_str()),
                    ));
                }
                if !allow_receiver {
                    return Err(Error::at(
                        rspan,
                        format!(
                            "'{}' receiver is only allowed on methods inside an 'object' or 'template'",
                            recv.as_str()
                        ),
                    ));
                }
                receiver = recv;
                first = false;
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RParen, "')'")?;
                    break;
                }
                continue;
            }
            first = false;
            let const_span = self.span();
            let is_const = self.eat_ident("const");
            if is_const && !allow_defaults {
                return Err(Error::at(
                    const_span,
                    "functional parameters cannot be 'const' (only inline 'fn' helpers specialize on constant arguments)",
                ));
            }
            if self.is_ident("mut") {
                return Err(Error::at(
                    self.span(),
                    if allow_defaults {
                        "an inline 'fn' helper's parameter cannot be 'mut': it names the caller's operand, so copy it into a 'let' (or take '&mut' to write the caller's place)"
                    } else {
                        "a functional's parameter cannot be 'mut': it has no word of its own to assign"
                    },
                ));
            }
            let (name, span) = self.expect_binding_ident("parameter name")?;
            if !seen_names.insert(name.clone()) {
                return Err(Error::at(
                    span,
                    format!("duplicate parameter name '{name}'"),
                ));
            }
            self.expect(&TokenKind::Colon, "':'")?;
            let ty = self.parse_type()?;
            if is_const && !matches!(ty, V2Type::I16 | V2Type::Bool | V2Type::Named(_)) {
                return Err(Error::at(
                    span,
                    format!(
                        "const parameter '{name}' must be i16, bool, or an enum or bitflags type"
                    ),
                ));
            }
            let default = if self.eat(&TokenKind::Assign) {
                if !allow_defaults {
                    return Err(Error::at(
                        span,
                        format!("functional parameter '{name}' cannot have a default value"),
                    ));
                }
                if matches!(ty, V2Type::MutRef(_)) {
                    return Err(Error::at(
                        span,
                        format!("'&mut' parameter '{name}' cannot have a default value"),
                    ));
                }
                seen_default = true;
                Some(self.parse_expr()?)
            } else {
                if seen_default {
                    return Err(Error::at(
                        span,
                        format!(
                            "required parameter '{name}' cannot follow a parameter with a default value"
                        ),
                    ));
                }
                None
            };
            params.push(FnParam {
                span,
                is_const,
                name,
                ty,
                default,
            });
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RParen, "')'")?;
                break;
            }
        }
        Ok((receiver, params))
    }

    fn parse_fn(&mut self, span: Span, is_pub: bool, allow_receiver: bool) -> Result<FnDecl> {
        let (name, _) = self.expect_ident("function name")?;
        let (receiver, params) = self.parse_fn_params(true, allow_receiver)?;
        let return_type = if self.eat(&TokenKind::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };
        let body = self.parse_fn_body(return_type.is_some())?;
        Ok(FnDecl {
            span,
            is_pub,
            name,
            receiver,
            params,
            return_type,
            body,
        })
    }

    /// Parses a BHAV-call ABI parameter list `([&self | &mut self,] [sim: Sim,] a: i16, #[temp(1)] b: i16, ...)`.
    /// When `allow_sim` is set, a leading `name: Sim` (after any `&self` / `&mut self` receiver)
    /// binds the Sim-on-object context.
    fn parse_abi_params(
        &mut self,
        what: &str,
        allow_sim: bool,
        allow_receiver: bool,
    ) -> Result<(SelfReceiver, Option<String>, Vec<AbiParam>)> {
        // Only a tree with a body (`allow_sim`) has parameter words of its own to assign.
        let allow_mut = allow_sim;
        self.expect(&TokenKind::LParen, "'('")?;
        let mut receiver = SelfReceiver::None;
        let mut sim_binding = None;
        let mut params: Vec<AbiParam> = Vec::new();
        let mut seen_names = BTreeSet::new();
        let mut seen_temps: BTreeSet<u8> = BTreeSet::new();
        let mut at_start = true;
        let mut first_non_recv = true;
        while !self.eat(&TokenKind::RParen) {
            if let Some((recv, rspan)) = self.parse_self_receiver()? {
                if !at_start {
                    return Err(Error::at(
                        rspan,
                        format!("'{}' must be the first parameter of {what}", recv.as_str()),
                    ));
                }
                if !allow_receiver {
                    return Err(Error::at(
                        rspan,
                        format!("{what} cannot take '{}'", recv.as_str()),
                    ));
                }
                receiver = recv;
                at_start = false;
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RParen, "')'")?;
                    break;
                }
                continue;
            }
            at_start = false;
            let attrs = self.parse_item_attrs()?;
            let mut_span = self.span();
            let is_mut = self.eat_ident("mut");
            let (name, span) = self.expect_binding_ident("parameter name")?;
            attrs.only(&["temp"], &format!("parameter '{name}'"))?;
            if is_mut && !allow_mut {
                return Err(Error::at(
                    mut_span,
                    format!(
                        "{what} has no body, so its parameter '{name}' cannot be 'mut' (a 'mut' parameter is the callee's own copy of the argument)"
                    ),
                ));
            }
            if !seen_names.insert(name.clone()) {
                return Err(Error::at(
                    span,
                    format!("duplicate parameter name '{name}'"),
                ));
            }
            self.expect(&TokenKind::Colon, "':'")?;
            let ty = self.parse_type()?;
            if is_mut && matches!(ty, V2Type::Sim | V2Type::MutRef(_)) {
                return Err(Error::at(
                    mut_span,
                    format!(
                        "parameter '{name}: {}' cannot be 'mut': only a value parameter has a word of its own to assign",
                        ty.display_name()
                    ),
                ));
            }
            if ty == V2Type::Sim {
                if let Some((tspan, _)) = attrs.temp {
                    return Err(Error::at(
                        tspan,
                        format!(
                            "'{name}: Sim' selects the frame context and takes no '#[temp(N)]'"
                        ),
                    ));
                }
                if !(allow_sim && first_non_recv) {
                    return Err(Error::at(
                        span,
                        format!(
                            "'{name}: Sim' is only allowed as the first parameter (after '&self' / '&mut self') of a '#[bhav] fn' (it selects the Sim-on-object context)"
                        ),
                    ));
                }
                sim_binding = Some(name);
            } else {
                let slot = if let Some((_, t)) = attrs.temp {
                    if !seen_temps.insert(t) {
                        return Err(Error::at(
                            span,
                            format!(
                                "duplicate '#[temp({t})]' binding for parameter '{name}' in {what}"
                            ),
                        ));
                    }
                    AbiParamSlot::Temp(t)
                } else {
                    AbiParamSlot::Positional
                };
                if self.peek().kind == TokenKind::Assign {
                    return Err(Error::at(
                        span,
                        format!("{what} parameter '{name}' cannot have a default value"),
                    ));
                }
                params.push(AbiParam {
                    span,
                    name,
                    ty,
                    slot,
                    is_mut,
                });
            }
            first_non_recv = false;
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RParen, "')'")?;
                break;
            }
        }
        Ok((receiver, sim_binding, params))
    }

    /// Parses an optional `-> bool | -> Result | -> T | -> Result<T> | -> Option<T>` ABI. A value
    /// result (`-> T`, `-> Result<T>`, `-> Option<T>`) names the temporary the callee leaves it in with `ret_temp`
    /// (`#[ret(temp = N)]` or `#[bhav(ret_temp = N)]`).
    fn parse_return_abi(&mut self, what: &str, ret_temp: Option<(Span, u8)>) -> Result<ReturnAbi> {
        let no_value = |ret: ReturnAbi| match ret_temp {
            Some((span, _)) => Err(Error::at(
                span,
                format!("{what} returns no value, so it takes no '#[ret(temp = N)]'"),
            )),
            None => Ok(ret),
        };
        if !self.eat(&TokenKind::Arrow) {
            return no_value(ReturnAbi::Void);
        }
        let rspan = self.span();
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "Result") {
            self.bump();
            if !self.eat(&TokenKind::Lt) {
                return no_value(ReturnAbi::Result);
            }
            let ty = self.parse_type()?;
            self.expect(&TokenKind::Gt, "'>'")?;
            let Some((_, temp)) = ret_temp else {
                return Err(Error::at(
                    rspan,
                    format!(
                        "{what} 'Result<{}>' return requires the temporary that carries it: add '#[ret(temp = N)]'",
                        ty.display_name()
                    ),
                ));
            };
            return Ok(ReturnAbi::ResultValue { ty, temp });
        }
        // `-> Option<T>`: a true/false answer that carries a value in `temp[N]` when true.
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "Option")
            && self.peek_at(1).kind == TokenKind::Lt
        {
            self.bump();
            self.bump();
            let ty = self.parse_type()?;
            self.expect(&TokenKind::Gt, "'>'")?;
            let Some((_, temp)) = ret_temp else {
                return Err(Error::at(
                    rspan,
                    format!(
                        "{what} 'Option<{}>' return requires the temporary that carries it: add '#[ret(temp = N)]'",
                        ty.display_name()
                    ),
                ));
            };
            return Ok(ReturnAbi::Value {
                ty,
                temp,
                option: true,
            });
        }
        let ty = self.parse_type()?;
        if let Some((_, temp)) = ret_temp {
            return Ok(ReturnAbi::Value {
                ty,
                temp,
                option: false,
            });
        }
        if ty == V2Type::Bool {
            return Ok(ReturnAbi::Bool);
        }
        Err(Error::at(
            rspan,
            format!(
                "{what} '-> {}' return requires the temporary that carries it: add '#[ret(temp = N)]'",
                ty.display_name()
            ),
        ))
    }

    /// The semi-global library of `extern "Lib" mod`, after `extern`.
    fn parse_extern_library(&mut self) -> Result<Option<(String, Span)>> {
        if !matches!(self.peek().kind, TokenKind::Str(_)) {
            return Ok(None);
        }
        let (name, span) = self.expect_string("semi-global library name")?;
        crate::compile::check_semi_global_name(&name).map_err(|e| Error::at(span, e))?;
        Ok(Some((name, span)))
    }

    /// Parses `extern ["Lib"] mod name { #[id(N)] fn f(...) [-> Abi]; ... }` (after `extern
    /// ["Lib"] mod`).
    fn parse_extern_mod(
        &mut self,
        span: Span,
        is_pub: bool,
        library: Option<(String, Span)>,
    ) -> Result<ExternModDecl> {
        let (name, _) = self.expect_ident("extern mod name")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut fns: Vec<ExternFnDecl> = Vec::new();
        while !self.eat(&TokenKind::RBrace) {
            let fspan = self.span();
            let (frame_attrs, attrs): (Vec<Attr>, Vec<Attr>) = self
                .parse_attrs()?
                .into_iter()
                .partition(|a| a.name == "frame");
            let attrs = ItemAttrs::collect(attrs)?;
            attrs.only(&["id", "ret", "frame"], "an extern fn")?;
            let frame = extern_frame(frame_attrs)?;
            if let Some((ispan, v)) = attrs.id
                && !(256..=4095).contains(&v)
                && v < 8192
            {
                return Err(Error::at(
                    ispan,
                    format!(
                        "extern BHAV #[id({v})] must be a global (256..=4095) or semi-global (8192..) tree"
                    ),
                ));
            }
            if let (Some((lib, _)), Some((ispan, v))) = (&library, attrs.id)
                && v < 8192
            {
                return Err(Error::at(
                    ispan,
                    format!(
                        "'extern \"{lib}\" mod' declares semi-global trees (8192..), but #[id({v})] is a global tree, the same for every object: declare it in an 'extern mod' without a library"
                    ),
                ));
            }
            let (kw, kspan) = self.expect_ident("'fn' inside extern mod")?;
            if kw != "fn" {
                return Err(Error::at(
                    kspan,
                    format!("expected 'fn' inside 'extern mod {name}', found '{kw}'"),
                ));
            }
            let (fname, nspan) = self.expect_ident("extern fn name")?;
            let Some((_, id)) = attrs.id else {
                return Err(Error::at(
                    nspan,
                    format!("extern fn '{name}::{fname}' requires an '#[id(N)]' BHAV attribute"),
                ));
            };
            if fns.iter().any(|f| f.name == fname) {
                return Err(Error::at(
                    nspan,
                    format!("duplicate extern fn '{fname}' in 'extern mod {name}'"),
                ));
            }
            let what = format!("extern fn '{name}::{fname}'");
            let (_, _, params) = self.parse_abi_params(&what, false, false)?;
            let ret = self.parse_return_abi(&what, attrs.ret_temp)?;
            self.expect(&TokenKind::Semicolon, "';' after extern fn signature")?;
            if let Some((fspan, ExternFrame::Args(n))) = frame {
                let positional = params
                    .iter()
                    .filter(|p| p.slot == AbiParamSlot::Positional)
                    .count();
                if positional > usize::from(n) {
                    return Err(Error::at(
                        fspan,
                        format!(
                            "{what} declares {positional} positional parameters, more than its '#[frame(args = {n})]'"
                        ),
                    ));
                }
            }
            fns.push(ExternFnDecl {
                span: fspan,
                id,
                name: fname,
                params,
                ret,
                frame: frame.map(|(_, f)| f),
            });
        }
        Ok(ExternModDecl {
            span,
            is_pub,
            name,
            library: library.map(|(lib, _)| lib),
            fns,
        })
    }

    /// Parses `#[bcon] [pub] extern mod name { #[addr(<address>)] const entry[: i16]; ... }`.
    fn parse_extern_bcon(&mut self, span: Span, is_pub: bool) -> Result<ExternBconDecl> {
        let (name, name_span) = self.expect_ident("extern BCON mod name")?;
        if name == "world" {
            return Err(Error::at(
                name_span,
                "'world' names the engine globals ('world.hour') and cannot name a BCON mod",
            ));
        }
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut entries: Vec<ExternBconEntry> = Vec::new();
        while !self.eat(&TokenKind::RBrace) {
            let attrs = self.parse_item_attrs()?;
            attrs.only(&["addr", "bcon"], "a '#[bcon] extern mod' entry")?;
            if let Some(bspan) = attrs.bcon_bare {
                return Err(Error::at(
                    bspan,
                    "expected '#[bcon(<chunk id>, <entry>)]' or '#[addr(<address>)]' on a '#[bcon] extern mod' entry",
                ));
            }
            if let Some(bt) = &attrs.bcon_table {
                return Err(Error::at(
                    bt.span,
                    "expected '#[bcon(<chunk id>, <entry>)]' or '#[addr(<address>)]' on a '#[bcon] extern mod' entry",
                ));
            }
            let kw_span = self.span();
            if !self.eat_ident("const") {
                return Err(Error::at(
                    kw_span,
                    "only 'const <name>: i16;' entries are allowed inside '#[bcon] extern mod'",
                ));
            }
            let (ename, espan) = self.expect_ident("extern BCON const name")?;
            if entries.iter().any(|e| e.name == ename) {
                return Err(Error::at(
                    espan,
                    format!("duplicate entry '{ename}' in '#[bcon] extern mod {name}'"),
                ));
            }
            if self.eat(&TokenKind::Colon) {
                let tspan = self.span();
                let ty = self.parse_type()?;
                if ty != V2Type::I16 {
                    return Err(Error::at(
                        tspan,
                        "'#[bcon] extern mod' constants must have type 'i16'",
                    ));
                }
            }
            if self.peek().kind == TokenKind::Assign {
                return Err(Error::at(
                    self.span(),
                    "'#[bcon] extern mod' constants cannot have an initializer value (use '#[bcon(id = N)] mod' for a local table)",
                ));
            }
            let Some((_, address)) = attrs.address else {
                return Err(Error::at(
                    espan,
                    format!(
                        "extern BCON const '{ename}' needs its constant address: '#[bcon(<chunk id>, <entry>)] const {ename}: i16;' or '#[addr(<address>)] const {ename}: i16;'"
                    ),
                ));
            };
            self.expect(&TokenKind::Semicolon, "';'")?;
            entries.push(ExternBconEntry {
                span: espan,
                name: ename,
                address,
            });
        }
        Ok(ExternBconDecl {
            span,
            is_pub,
            name,
            entries,
        })
    }

    /// Parses a private `#[bcon(id = <id>[, label = "<Label>"])] mod Name { const entry[: i16] = value; ... }` table member.
    fn parse_bcon_table(&mut self, span: Span, attr: &BconTableAttr) -> Result<BconTableDecl> {
        let (name, name_span) = self.expect_ident("BCON mod name")?;
        if name == "world" || snake_case_ident(&name) == "world" {
            return Err(Error::at(
                name_span,
                "'world' names the engine globals ('world.hour') and cannot name a BCON mod",
            ));
        }
        let label = attr.label.clone().unwrap_or_else(|| name.clone());
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut entries: Vec<(Span, String, i16)> = Vec::new();
        while !self.eat(&TokenKind::RBrace) {
            let item_span = self.span();
            if self.peek().kind == TokenKind::HashBracket {
                return Err(Error::at(
                    item_span,
                    "entries inside '#[bcon(..)] mod' take no attributes (only 'const <name>: i16 = <value>;' is allowed)",
                ));
            }
            if !self.eat_ident("const") {
                return Err(Error::at(
                    item_span,
                    "only 'const <name>: i16 = <value>;' items are allowed inside '#[bcon(..)] mod'",
                ));
            }
            let (ename, espan) = self.expect_ident("BCON const name")?;
            if self.eat(&TokenKind::Colon) {
                let tspan = self.span();
                let ty = self.parse_type()?;
                if ty != V2Type::I16 {
                    return Err(Error::at(
                        tspan,
                        "'#[bcon(..)] mod' constants must have type 'i16'",
                    ));
                }
            }
            self.expect(&TokenKind::Assign, "'='")?;
            let val = self.expect_i16("BCON constant value")?;
            self.expect(&TokenKind::Semicolon, "';'")?;
            entries.push((espan, ename, val));
        }
        Ok(BconTableDecl {
            span,
            id: attr.id,
            name,
            label,
            entries,
        })
    }

    /// Parses `name(&mut self, ...) [-> Abi] { ... }` after the `fn` of a `#[bhav] fn`.
    fn parse_bhav_fn(&mut self, span: Span, attrs: &ItemAttrs) -> Result<TreeMemberDecl> {
        let (ident, _) = self.expect_ident("BHAV function name")?;
        let label = attrs
            .label
            .as_ref()
            .map_or_else(|| ident.clone(), |(_, l)| l.clone());
        let what = format!("'#[bhav] fn {ident}'");
        if self.peek().kind != TokenKind::LParen {
            return Err(Error::at(
                self.span(),
                format!("expected '(' after {what} (write '(&mut self)' or '(&self)')"),
            ));
        }
        let is_inherit = attrs.inherit.is_some();
        let params_span = self.span();
        let (receiver, sim_binding, params) = self.parse_abi_params(&what, true, !is_inherit)?;
        if !is_inherit && receiver == SelfReceiver::None {
            return Err(Error::at(
                params_span,
                format!(
                    "{what} requires an explicit '&self' or '&mut self' receiver (write 'fn {ident}(&mut self, ...)' or 'fn {ident}(&self, ...)', or add 'context = inherit' for a context-independent tree)"
                ),
            ));
        }
        let ret = self.parse_return_abi(&what, attrs.ret_temp)?;
        let (body, frame) = self.parse_tree_body(attrs.frame.clone(), |p| {
            p.parse_fn_body(ret != ReturnAbi::Void)
        })?;
        Ok(TreeMemberDecl {
            span,
            pinned_id: attrs.id.map(|(_, id)| id),
            ident,
            label,
            receiver,
            sim_binding,
            inherit_context: false,
            params,
            ret,
            body,
            frame,
        })
    }

    /// Parses `NAME = <integer>;` after `const`.
    fn parse_const(&mut self, span: Span, is_pub: bool) -> Result<ConstDecl> {
        let (name, nspan) = self.expect_ident("constant name")?;
        if name == "self" {
            return Err(Error::at(
                nspan,
                "'self' always names the running object and cannot name a constant",
            ));
        }
        self.expect(&TokenKind::Assign, "'='")?;
        let (value, vspan) = self.parse_signed_int("constant value")?;
        if !(i64::from(i16::MIN)..=i64::from(u32::MAX)).contains(&value) {
            return Err(Error::at(
                vspan,
                format!("constant {value} must be an i16 or a 32-bit GUID"),
            ));
        }
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(ConstDecl {
            span,
            is_pub,
            name,
            value,
        })
    }

    fn parse_template(&mut self, span: Span, is_pub: bool) -> Result<TemplateDecl> {
        let (name, _) = self.expect_ident("template name")?;
        let members = self.parse_object_members()?;
        Ok(TemplateDecl {
            span,
            is_pub,
            name,
            members,
        })
    }

    fn parse_object(&mut self, span: Span) -> Result<ObjectDecl> {
        let (name, _) = self.expect_string("object display name")?;
        let from_template = if self.eat_ident("from") {
            let (tpl, tspan) = self.expect_ident("template name")?;
            Some((tpl, tspan))
        } else {
            None
        };
        let members = self.parse_object_members()?;
        Ok(ObjectDecl {
            span,
            name,
            from_template,
            members,
        })
    }

    fn parse_object_members(&mut self) -> Result<Vec<ObjectMember>> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut members = Vec::new();
        let mut seen_impl_object = false;
        while !self.eat(&TokenKind::RBrace) {
            let attrs = self.parse_item_attrs()?;
            let span = self.span();
            let pub_span = self.span();
            let is_pub = self.eat_ident("pub");
            let (kw, kw_span) = self.expect_ident("object or template member")?;
            let pinned_id = attrs.id.map(|(_, id)| id);
            let pinned_guard_id = attrs.guard_id.map(|(_, id)| id);
            match kw.as_str() {
                "init" | "main" | "load" | "reset" | "cleanup" => {
                    let target_fn = if kw == "main" { "run" } else { kw.as_str() };
                    return Err(Error::at(
                        kw_span,
                        format!(
                            "standalone '{kw} {{ ... }}' was removed: move it into 'impl Object {{ fn {target_fn}(&mut self) {{ ... }} }}'"
                        ),
                    ));
                }
                "impl" => {
                    if let Some((_, aspan)) = attrs.present.first() {
                        return Err(Error::at(
                            *aspan,
                            "attributes go on each 'fn' inside 'impl Object { ... }', not on 'impl Object' itself",
                        ));
                    }
                }
                "functional" | "interaction" => {
                    attrs.only(&["id", "guard_id"], &format!("'{kw}'"))?;
                }
                "fn" => {
                    if attrs.bhav.is_some() {
                        attrs.only(&["bhav", "id", "frame", "context", "ret"], "a '#[bhav] fn'")?;
                    } else {
                        if let Some((name, aspan)) = attrs
                            .present
                            .iter()
                            .find(|(n, _)| matches!(n.as_str(), "id" | "frame" | "context" | "ret"))
                        {
                            return Err(Error::at(
                                *aspan,
                                format!(
                                    "'#[{name}]' describes a BHAV chunk: mark the fn '#[bhav]' (a plain 'fn' is an inline helper)"
                                ),
                            ));
                        }
                        attrs.only(&["inline"], "an inline 'fn'")?;
                    }
                }
                "state" => attrs.only(&["slot"], "a 'state' field")?,
                "const" => {
                    if attrs.strings.is_some() {
                        attrs.only(&["strings", "mac_resource"], "a '#[strings]' const")?;
                    } else if let Some(mspan) = attrs.mac_resource {
                        return Err(Error::at(
                            mspan,
                            "'#[mac_resource]' is only allowed on a '#[strings(..)] const' declaration",
                        ));
                    } else {
                        attrs.only(&[], "'const'")?;
                    }
                }
                "mod" => {
                    attrs.only(&["bcon"], "a local BCON 'mod'")?;
                    if attrs.bcon_table.is_none() {
                        return Err(Error::at(
                            attrs
                                .bcon_bare
                                .or(attrs.address.map(|(s, _)| s))
                                .unwrap_or(kw_span),
                            "a local BCON 'mod' requires '#[bcon(id = N[, label = \"...\"])]'",
                        ));
                    }
                }
                "extern" => {
                    attrs.only(&["bcon"], "an 'extern mod'")?;
                    if let Some(bt) = &attrs.bcon_table {
                        return Err(Error::at(
                            bt.span,
                            "use bare '#[bcon]' (without arguments) on 'extern mod'",
                        ));
                    }
                    if let Some((aspan, _)) = attrs.address {
                        return Err(Error::at(
                            aspan,
                            "use bare '#[bcon]' (without arguments) on 'extern mod'",
                        ));
                    }
                }
                "bcon" => return Err(Error::at(kw_span, REMOVED_BCON)),
                "strings" => return Err(Error::at(kw_span, REMOVED_STRINGS)),
                "sound" => return Err(Error::at(kw_span, REMOVED_SOUND)),
                "slot" => return Err(Error::at(kw_span, REMOVED_SLOT)),
                "param" => return Err(Error::at(kw_span, REMOVED_PARAM)),
                "tree" => {
                    return Err(Error::at(
                        kw_span,
                        "the 'tree' keyword was removed: a standalone BHAV is '#[bhav] fn name(..) { .. }' \
                         (label, id and header go in the attribute: '#[bhav(id = N, label = \"Name\")]')",
                    ));
                }
                _ => attrs.only(&[], &format!("'{kw}'"))?,
            }

            if is_pub {
                let allowed_pub = matches!(kw.as_str(), "fn" if attrs.bhav.is_none())
                    || (kw == "mod" && attrs.bcon_table.is_some())
                    || (kw == "extern" && attrs.bcon_bare.is_some())
                    || (kw == "const" && attrs.strings.is_some());
                if !allowed_pub {
                    return Err(Error::at(
                        pub_span,
                        "only 'fn', '#[bcon(..)] mod', '#[bcon] extern mod', or '#[strings(..)] const' inside objects/templates can follow 'pub'",
                    ));
                }
            }

            match kw.as_str() {
                "const" if let Some(sattr) = &attrs.strings => {
                    members.push(ObjectMember::Strings(self.parse_strings_decl(
                        kw_span,
                        sattr,
                        attrs.mac_resource,
                    )?));
                }
                "const" => {
                    members.push(self.parse_object_const_member(kw_span)?);
                }
                "state" => {
                    if self.peek().kind == TokenKind::LBrace {
                        return Err(Error::at(
                            kw_span,
                            "nested 'state { ... }' blocks are not allowed in .antics v2; \
                             declare flat top-level 'state name: bool = false;' items instead",
                        ));
                    }
                    members.push(ObjectMember::State(
                        self.parse_state_decl(kw_span, attrs.slot)?,
                    ));
                }
                "enum" => {
                    members.push(ObjectMember::Enum(self.parse_enum(kw_span, false)?));
                }
                "bitflags" => {
                    members.push(ObjectMember::Bitflags(self.parse_bitflags(kw_span, false)?));
                }
                "impl" => {
                    if seen_impl_object {
                        return Err(Error::at(
                            kw_span,
                            "duplicate 'impl Object' block: place all lifecycle hooks ('init', 'run', 'load', 'reset', 'cleanup') inside a single 'impl Object { ... }' block",
                        ));
                    }
                    seen_impl_object = true;
                    members.push(ObjectMember::ImplObject(
                        self.parse_impl_object_block(kw_span)?,
                    ));
                }
                "functional" => {
                    members.push(ObjectMember::Functional(self.parse_functional_decl(
                        kw_span,
                        pinned_id,
                        pinned_guard_id,
                    )?));
                }
                "interaction" => {
                    members.push(ObjectMember::Interaction(self.parse_interaction_decl(
                        kw_span,
                        pinned_id,
                        pinned_guard_id,
                    )?));
                }
                "fn" if attrs.bhav.is_some() => {
                    let mut tree = self.parse_bhav_fn(kw_span, &attrs)?;
                    if let Some(span) = attrs.inherit {
                        if tree.sim_binding.is_some() {
                            return Err(Error::at(
                                span,
                                "'context = inherit' cannot declare a Sim parameter",
                            ));
                        }
                        tree.inherit_context = true;
                    }
                    members.push(ObjectMember::Tree(tree));
                }
                "fn" => {
                    members.push(ObjectMember::Fn(self.parse_fn(kw_span, is_pub, true)?));
                }
                "mod" => {
                    let battr = attrs.bcon_table.as_ref().expect("checked above");
                    members.push(ObjectMember::Bcon(self.parse_bcon_table(kw_span, battr)?));
                }
                "extern" => {
                    let library = self.parse_extern_library()?;
                    let (what, wspan) = self.expect_ident("'mod' after 'extern'")?;
                    match what.as_str() {
                        "mod" if attrs.bcon_bare.is_some() => {
                            if library.is_some() {
                                return Err(Error::at(wspan, EXTERN_LIBRARY_ON_BCON));
                            }
                            members.push(ObjectMember::ExternBcon(
                                self.parse_extern_bcon(kw_span, is_pub)?,
                            ));
                        }
                        "mod" => members.push(ObjectMember::ExternMod(
                            self.parse_extern_mod(kw_span, false, library)?,
                        )),
                        "bcon" => return Err(Error::at(wspan, REMOVED_EXTERN_BCON)),
                        other => {
                            return Err(Error::at(
                                wspan,
                                format!("expected 'mod' after 'extern', found '{other}'"),
                            ));
                        }
                    }
                }
                "multi_tile" => {
                    self.parse_multi_tile_block(kw_span, &mut members)?;
                }
                "variant" if matches!(self.peek().kind, TokenKind::Str(_)) => {
                    members.push(ObjectMember::Variant(self.parse_variant_decl(kw_span)?));
                }
                meta_key if is_meta_field_name(meta_key) => {
                    members.push(ObjectMember::Meta(
                        self.parse_meta_field(meta_key, kw_span)?,
                    ));
                }
                other => {
                    if matches!(self.peek().kind, TokenKind::Colon | TokenKind::Assign) {
                        return Err(Error::at(
                            kw_span,
                            format!(
                                "bare template parameter binding '{other}: ...' was removed: override template constants with 'const {other} = ...;' (or 'const {other}: i16 = ...;' / 'const {other}: bool = ...;')"
                            ),
                        ));
                    }
                    return Err(Error::at(
                        span,
                        format!("unexpected member '{other}' in object or template body"),
                    ));
                }
            }
        }
        Ok(members)
    }

    /// Parses the built-in `impl Object { fn init(&mut self) { ... } fn run(&mut self) { ... } ... }` block.
    fn parse_impl_object_block(&mut self, impl_span: Span) -> Result<ImplObjectDecl> {
        let (target, tspan) = self.expect_ident("'Object' after 'impl'")?;
        if target != "Object" {
            return Err(Error::at(
                tspan,
                format!(
                    "only the built-in 'impl Object {{ ... }}' lifecycle block is supported in .antics v2, found 'impl {target}'"
                ),
            ));
        }
        self.expect(&TokenKind::LBrace, "'{' after 'impl Object'")?;
        let mut hooks = Vec::new();
        let mut seen_kinds = BTreeSet::new();
        while !self.eat(&TokenKind::RBrace) {
            let attrs = self.parse_item_attrs()?;
            if self.is_ident("pub") {
                return Err(Error::at(
                    self.span(),
                    "lifecycle hooks inside 'impl Object' cannot be 'pub'",
                ));
            }
            let (kw, kw_span) = self.expect_ident("'fn' inside 'impl Object'")?;
            if kw != "fn" {
                return Err(Error::at(
                    kw_span,
                    format!(
                        "expected 'fn' lifecycle hook inside 'impl Object {{ ... }}', found '{kw}'"
                    ),
                ));
            }
            let (name, nspan) = self
                .expect_ident("lifecycle hook name ('init', 'run', 'load', 'reset', 'cleanup')")?;
            if name == "main" {
                return Err(Error::at(
                    nspan,
                    "'fn main' inside 'impl Object' was renamed to 'fn run': write 'fn run(&mut self) { ... }'",
                ));
            }
            let kind = match name.as_str() {
                "init" => LifecycleKind::Init,
                "run" => LifecycleKind::Run,
                "load" => LifecycleKind::Load,
                "reset" => LifecycleKind::Reset,
                "cleanup" => LifecycleKind::Cleanup,
                other => {
                    return Err(Error::at(
                        nspan,
                        format!(
                            "unknown lifecycle hook '{other}' in 'impl Object' (expected 'init', 'run', 'load', 'reset', or 'cleanup'; define helper methods directly inside the object or template body)"
                        ),
                    ));
                }
            };
            if !seen_kinds.insert(kind) {
                return Err(Error::at(
                    nspan,
                    format!("duplicate lifecycle hook '{name}' in 'impl Object'"),
                ));
            }
            let what = format!("'fn {name}' in 'impl Object'");
            attrs.only(&["id", "frame", "bhav"], &what)?;
            if let Some(span) = attrs
                .label
                .as_ref()
                .map(|(s, _)| *s)
                .or(attrs.inherit)
                .or(attrs.ret_temp.map(|(s, _)| s))
            {
                return Err(Error::at(
                    span,
                    format!(
                        "{what} takes only the BHAV id and header fields ('#[bhav(id = N, locals = L, ..)]')"
                    ),
                ));
            }
            let params_span = self.span();
            self.expect(&TokenKind::LParen, "'('")?;
            let receiver = match self.parse_self_receiver()? {
                Some((recv, _)) => recv,
                None => {
                    return Err(Error::at(
                        params_span,
                        format!(
                            "lifecycle hook '{name}' inside 'impl Object' requires an explicit receiver: write 'fn {name}(&mut self) {{ ... }}' or 'fn {name}(&self) {{ ... }}'"
                        ),
                    ));
                }
            };
            let _ = self.eat(&TokenKind::Comma);
            if !self.eat(&TokenKind::RParen) {
                return Err(Error::at(
                    self.span(),
                    format!("lifecycle hook '{name}' takes only '&self' or '&mut self'"),
                ));
            }
            let returns_bool = if self.eat(&TokenKind::Arrow) {
                let ret_span = self.span();
                let ty = self.parse_type()?;
                if ty != V2Type::Bool {
                    return Err(Error::at(
                        ret_span,
                        format!(
                            "lifecycle hook '{name}' can only return 'bool' (found '{}')",
                            ty.display_name()
                        ),
                    ));
                }
                true
            } else {
                false
            };
            let pinned_id = attrs.id.map(|(_, id)| id);
            let (body, frame) =
                self.parse_tree_body(attrs.frame.clone(), |p| p.parse_fn_body(returns_bool))?;
            hooks.push(LifecycleBlock {
                span: kw_span,
                kind,
                receiver,
                returns_bool,
                pinned_id,
                frame,
                body,
            });
        }
        Ok(ImplObjectDecl {
            span: impl_span,
            hooks,
        })
    }

    /// `variant "Name" { guid: ..., price: ..., init: name, main: name, description: "..." }`
    fn parse_variant_decl(&mut self, span: Span) -> Result<VariantDecl> {
        let (name, _) = self.expect_string("variant catalog name")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut decl = VariantDecl {
            span,
            name,
            guid: None,
            price: None,
            description: None,
            init: None,
            main: None,
        };
        while !self.eat(&TokenKind::RBrace) {
            let (key, kspan) = self.expect_ident("variant field")?;
            self.expect(&TokenKind::Colon, "':'")?;
            let dup = match key.as_str() {
                "guid" => decl
                    .guid
                    .replace((kspan, self.parse_guid_value("variant guid")?))
                    .is_some(),
                "price" => {
                    let (v, vspan) = self.parse_signed_int("variant price")?;
                    decl.price.replace((vspan, v)).is_some()
                }
                "description" => decl
                    .description
                    .replace(self.expect_string("variant description")?.0)
                    .is_some(),
                "init" | "main" => {
                    let (ident, ispan) = self.expect_ident("standalone #[bhav] fn name")?;
                    let slot = if key == "init" {
                        &mut decl.init
                    } else {
                        &mut decl.main
                    };
                    slot.replace((ispan, ident)).is_some()
                }
                other => {
                    return Err(Error::at(
                        kspan,
                        format!(
                            "unknown variant field '{other}' (expected guid, price, description, init, or main)"
                        ),
                    ));
                }
            };
            if dup {
                return Err(Error::at(kspan, format!("duplicate variant field '{key}'")));
            }
            if !self.eat(&TokenKind::Comma) && !self.eat(&TokenKind::Semicolon) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        self.eat_member_terminator();
        Ok(decl)
    }

    fn eat_member_terminator(&mut self) {
        let _ = self.eat(&TokenKind::Semicolon) || self.eat(&TokenKind::Comma);
    }

    /// Parses an object/template `const` member (excluding `#[strings(...)] const`, which is
    /// dispatched separately):
    /// - `const NAME: Sound = Sound::preset(...) | Sound::fwav(...);`
    /// - `const NAME: Slot = Slot::routing(...) | Slot::container(...) | Slot { ... };`
    /// - `const NAME: i16 [= val];` / `const NAME: bool [= val];`
    /// - `const NAME = true | false;` (untyped bool template constant override)
    /// - `const NAME = <int>;` (compile-time integer constant or untyped i16 template override)
    fn parse_object_const_member(&mut self, span: Span) -> Result<ObjectMember> {
        let (name, name_span) = self.expect_ident("constant name")?;
        if name == "self" {
            return Err(Error::at(
                name_span,
                "'self' always names the running object and cannot name a constant",
            ));
        }
        if self.eat(&TokenKind::Colon) {
            let (ty_name, ty_span) =
                self.expect_ident("constant type ('i16', 'bool', 'Sound', or 'Slot')")?;
            match ty_name.as_str() {
                "Sound" => {
                    if !self.eat(&TokenKind::Assign) {
                        return Err(Error::at(
                            self.span(),
                            format!(
                                "sound constant '{name}' requires an initializer ('= Sound::preset(...)' or '= Sound::fwav(...)')"
                            ),
                        ));
                    }
                    let decl = self.parse_sound_rhs(span, name)?;
                    self.expect(&TokenKind::Semicolon, "';'")?;
                    return Ok(ObjectMember::Sound(decl));
                }
                "Slot" => {
                    if !self.eat(&TokenKind::Assign) {
                        return Err(Error::at(
                            self.span(),
                            format!(
                                "slot constant '{name}' requires an initializer ('= Slot::routing(...)', '= Slot::container(...)', or '= Slot {{ ... }}')"
                            ),
                        ));
                    }
                    let decl = self.parse_slot_rhs(span, name)?;
                    self.expect(&TokenKind::Semicolon, "';'")?;
                    return Ok(ObjectMember::Slot(decl));
                }
                "i16" | "bool" => {
                    if name == "stack_obj" {
                        return Err(Error::at(
                            name_span,
                            "'stack_obj' is the frame's stack object and cannot name a constant",
                        ));
                    }
                    let ty = if ty_name == "i16" {
                        ParamType::I16
                    } else {
                        ParamType::Bool
                    };
                    let default = if self.eat(&TokenKind::Assign) {
                        let val = self.parse_param_value()?;
                        match (ty, val) {
                            (ParamType::I16, ParamValue::I16(_))
                            | (ParamType::Bool, ParamValue::Bool(_)) => {}
                            (ParamType::I16, ParamValue::Bool(_)) => {
                                return Err(Error::at(
                                    span,
                                    format!(
                                        "const '{name}' declared as i16 cannot have a bool value"
                                    ),
                                ));
                            }
                            (ParamType::Bool, ParamValue::I16(_)) => {
                                return Err(Error::at(
                                    span,
                                    format!(
                                        "const '{name}' declared as bool cannot have an integer value"
                                    ),
                                ));
                            }
                        }
                        Some(val)
                    } else {
                        None
                    };
                    self.expect(&TokenKind::Semicolon, "';'")?;
                    return Ok(ObjectMember::Param(ParamDecl {
                        span,
                        name,
                        ty,
                        default,
                    }));
                }
                other => {
                    return Err(Error::at(
                        ty_span,
                        format!(
                            "const '{name}' has unsupported type '{other}' (expected 'i16', 'bool', 'Sound', or 'Slot')"
                        ),
                    ));
                }
            }
        }
        self.expect(&TokenKind::Assign, "'=' or ':'")?;
        if self.is_ident("Sound") {
            return Err(Error::at(
                self.span(),
                format!(
                    "sound constant '{name}' requires type annotation ': Sound' ('const {name}: Sound = Sound::...;')"
                ),
            ));
        }
        if self.is_ident("Slot") {
            return Err(Error::at(
                self.span(),
                format!(
                    "slot constant '{name}' requires type annotation ': Slot' ('const {name}: Slot = Slot::...;')"
                ),
            ));
        }
        if self.is_ident("true") || self.is_ident("false") {
            if name == "stack_obj" {
                return Err(Error::at(
                    name_span,
                    "'stack_obj' is the frame's stack object and cannot name a constant",
                ));
            }
            let b = self.is_ident("true");
            self.bump();
            self.expect(&TokenKind::Semicolon, "';'")?;
            return Ok(ObjectMember::ParamAssign(ParamAssignDecl {
                span,
                name,
                value: ParamValue::Bool(b),
            }));
        }
        let (value, vspan) = self.parse_signed_int("constant value")?;
        if !(i64::from(i16::MIN)..=i64::from(u32::MAX)).contains(&value) {
            return Err(Error::at(
                vspan,
                format!("constant {value} must be an i16 or a 32-bit GUID"),
            ));
        }
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(ObjectMember::Const(ConstDecl {
            span,
            is_pub: false,
            name,
            value,
        }))
    }

    fn parse_param_value(&mut self) -> Result<ParamValue> {
        let span = self.span();
        match &self.peek().kind {
            TokenKind::Ident(s) if s == "true" => {
                self.bump();
                Ok(ParamValue::Bool(true))
            }
            TokenKind::Ident(s) if s == "false" => {
                self.bump();
                Ok(ParamValue::Bool(false))
            }
            TokenKind::Int(_) | TokenKind::Minus | TokenKind::Plus => {
                let v = self.expect_i16("i16 parameter value")?;
                Ok(ParamValue::I16(v))
            }
            other => Err(Error::at(
                span,
                format!("expected i16 or bool parameter value, found {other:?}"),
            )),
        }
    }

    fn parse_state_decl(&mut self, span: Span, slot: Option<(Span, i64)>) -> Result<StateDecl> {
        let (name, _) = self.expect_ident("state field name")?;
        let slot = if let Some((sspan, v)) = slot {
            let slot = u16::try_from(v)
                .ok()
                .filter(|&s| s <= MAX_STATE_SLOT)
                .ok_or_else(|| {
                    Error::at(
                        sspan,
                        format!(
                            "state '{name}' attribute slot {v} is out of range 0..={MAX_STATE_SLOT}"
                        ),
                    )
                })?;
            Some((sspan, slot))
        } else {
            None
        };
        self.expect(&TokenKind::Colon, "':'")?;
        let (ty_name, _ty_span) =
            self.expect_ident("state type ('bool', 'i16', 'ObjectId', enum, or bitflags)")?;
        let ty = match ty_name.as_str() {
            "bool" => StateType::Bool,
            "i16" => StateType::I16,
            "ObjectId" => StateType::ObjectId,
            other => StateType::Named(other.to_owned()),
        };
        let init = if self.eat(&TokenKind::Assign) {
            let ispan = self.span();
            let val = self.parse_state_init_value()?;
            match (&ty, &val) {
                (StateType::Bool, StateInitValue::Int(_)) => {
                    return Err(Error::at(
                        ispan,
                        format!("bool state '{name}' cannot initialize from an integer literal"),
                    ));
                }
                (StateType::I16 | StateType::ObjectId, StateInitValue::Bool(_)) => {
                    return Err(Error::at(
                        ispan,
                        format!(
                            "integer/ObjectId state '{name}' cannot initialize from a bool literal"
                        ),
                    ));
                }
                _ => {}
            }
            Some(val)
        } else {
            None
        };
        self.eat_member_terminator();
        Ok(StateDecl {
            span,
            name,
            slot,
            ty,
            init,
        })
    }

    fn parse_state_init_value(&mut self) -> Result<StateInitValue> {
        let mut lhs = self.parse_state_init_primary()?;
        while self.peek().kind == TokenKind::Pipe {
            let pspan = self.bump().span;
            let rhs = self.parse_state_init_primary()?;
            lhs = StateInitValue::BitOr(pspan, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_state_init_primary(&mut self) -> Result<StateInitValue> {
        let ispan = self.span();
        match &self.peek().kind {
            TokenKind::Ident(s) if s == "true" => {
                self.bump();
                Ok(StateInitValue::Bool(true))
            }
            TokenKind::Ident(s) if s == "false" => {
                self.bump();
                Ok(StateInitValue::Bool(false))
            }
            TokenKind::Ident(s) => {
                let first = s.clone();
                self.bump();
                if self.peek().kind == TokenKind::ColonColon {
                    let mut segs = vec![first];
                    while self.eat(&TokenKind::ColonColon) {
                        let (seg, _) = self.expect_ident("enum/bitflags variant name")?;
                        segs.push(seg);
                    }
                    Ok(StateInitValue::Path(ispan, segs))
                } else {
                    Ok(StateInitValue::Param(first))
                }
            }
            TokenKind::Int(_) | TokenKind::Minus | TokenKind::Plus => {
                Ok(StateInitValue::Int(self.expect_i16("state initial value")?))
            }
            other => Err(Error::at(
                ispan,
                format!("expected state initial value, found {other:?}"),
            )),
        }
    }

    fn parse_sound_rhs(&mut self, span: Span, name: String) -> Result<SoundDecl> {
        let mut preset = SoundPreset::UiClick;
        let mut wav_name = None;
        let mut explicit_id = None;
        let rhs_span = self.span();
        if !self.eat_ident("Sound") || !self.eat(&TokenKind::ColonColon) {
            return Err(Error::at(
                rhs_span,
                format!(
                    "expected 'Sound::preset(...)' or 'Sound::fwav(...)' for sound constant '{name}'"
                ),
            ));
        }
        let (ctor, cspan) = self.expect_ident("'preset' or 'fwav'")?;
        match ctor.as_str() {
            "fwav" => {
                // `Sound::fwav(N)` or `Sound::fwav(N, "name")`: the FWAV with ID N.
                self.expect(&TokenKind::LParen, "'('")?;
                explicit_id = Some(self.expect_u16("FWAV sound id")?);
                if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
                    wav_name = Some(self.expect_string("sound WAV name")?.0);
                    self.eat(&TokenKind::Comma);
                }
                self.expect(&TokenKind::RParen, "')'")?;
            }
            "preset" => {
                // `Sound::preset("preset" [, "wav" [, id]])` plus optional `.wav("...")` / `.id(N)`.
                self.expect(&TokenKind::LParen, "'('")?;
                let (pname, pspan) = self.expect_string("sound preset name")?;
                preset = parse_sound_preset(&pname, pspan)?;
                if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
                    wav_name = Some(self.expect_string("sound WAV name")?.0);
                    if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
                        explicit_id = Some(self.expect_u16("FWAV sound id")?);
                        self.eat(&TokenKind::Comma);
                    }
                }
                self.expect(&TokenKind::RParen, "')'")?;
                while self.eat(&TokenKind::Dot) {
                    let (opt, ospan) = self.expect_ident("sound builder method ('wav' or 'id')")?;
                    self.expect(&TokenKind::LParen, "'('")?;
                    match opt.as_str() {
                        "wav" | "name" => {
                            wav_name = Some(self.expect_string("sound WAV name")?.0);
                        }
                        "id" => {
                            explicit_id = Some(self.expect_u16("FWAV sound id")?);
                        }
                        other => {
                            return Err(Error::at(
                                ospan,
                                format!(
                                    "unknown Sound builder method '.{other}()' (expected '.wav(...)' or '.id(...)')"
                                ),
                            ));
                        }
                    }
                    self.eat(&TokenKind::Comma);
                    self.expect(&TokenKind::RParen, "')'")?;
                }
            }
            other => {
                return Err(Error::at(
                    cspan,
                    format!(
                        "unknown Sound constructor 'Sound::{other}' (expected 'Sound::preset' or 'Sound::fwav')"
                    ),
                ));
            }
        }
        Ok(SoundDecl {
            span,
            name,
            preset,
            wav_name,
            explicit_id,
        })
    }

    fn parse_slot_rhs(&mut self, span: Span, name: String) -> Result<SlotDecl> {
        let rhs_span = self.span();
        if !self.eat_ident("Slot") {
            return Err(Error::at(
                rhs_span,
                format!(
                    "expected 'Slot::routing(...)', 'Slot::container(...)', or 'Slot {{ ... }}' for slot constant '{name}'"
                ),
            ));
        }
        if self.eat(&TokenKind::ColonColon) {
            let (ctor, cspan) = self.expect_ident("slot constructor ('routing' or 'container')")?;
            let mut slot = match ctor.as_str() {
                "routing" => default_routing_slot(span, name),
                "container" => default_container_slot(span, name),
                other => {
                    return Err(Error::at(
                        cspan,
                        format!(
                            "unknown Slot constructor 'Slot::{other}' (expected 'Slot::routing' or 'Slot::container')"
                        ),
                    ));
                }
            };
            self.expect(&TokenKind::LParen, "'('")?;
            slot.offset = self.parse_f32_3()?;
            self.eat(&TokenKind::Comma);
            self.expect(&TokenKind::RParen, "')'")?;
            while self.eat(&TokenKind::Dot) {
                let (key, kspan) = self.expect_ident("slot builder method")?;
                self.expect(&TokenKind::LParen, "'('")?;
                if matches!(key.as_str(), "sitting" | "standing" | "ground")
                    && self.eat(&TokenKind::RParen)
                {
                    match key.as_str() {
                        "sitting" => slot.sitting = 1,
                        "standing" => slot.standing = 1,
                        "ground" => slot.ground = 1,
                        _ => unreachable!(),
                    }
                    continue;
                }
                self.parse_slot_field(&mut slot, &key, kspan, false)?;
                self.eat(&TokenKind::Comma);
                self.expect(&TokenKind::RParen, "')'")?;
            }
            return Ok(slot);
        }
        if !self.eat(&TokenKind::LBrace) {
            return Err(Error::at(
                self.span(),
                format!(
                    "expected '::routing(...)', '::container(...)', or '{{ ... }}' after 'Slot' for slot constant '{name}'"
                ),
            ));
        }
        let mut slot = default_routing_slot(span, name);
        while !self.eat(&TokenKind::RBrace) {
            let (key, kspan) = self.expect_ident("slot field name")?;
            self.expect(&TokenKind::Colon, "':'")?;
            self.parse_slot_field(&mut slot, &key, kspan, true)?;
            if !self.eat(&TokenKind::Comma) && !self.eat(&TokenKind::Semicolon) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        Ok(slot)
    }

    fn parse_slot_field(
        &mut self,
        slot: &mut SlotDecl,
        key: &str,
        kspan: Span,
        allow_kind_offset: bool,
    ) -> Result<()> {
        match key {
            "kind" if allow_kind_offset => {
                slot.kind = match &self.peek().kind {
                    TokenKind::Int(_) | TokenKind::Minus | TokenKind::Plus => {
                        self.expect_u16("slot kind")?
                    }
                    TokenKind::Ident(_) => {
                        let (kname, s) = self.expect_ident("slot kind")?;
                        match kname.as_str() {
                            "container" => 0,
                            "routing" => 3,
                            other => {
                                return Err(Error::at(
                                    s,
                                    format!(
                                        "unknown slot kind '{other}' (expected 'routing', 'container', or u16)"
                                    ),
                                ));
                            }
                        }
                    }
                    other => {
                        return Err(Error::at(
                            kspan,
                            format!("expected slot kind, found {other:?}"),
                        ));
                    }
                };
            }
            "offset" if allow_kind_offset => {
                slot.offset = self.parse_f32_3()?;
            }
            "standing" => {
                slot.standing = self.parse_bool_or_i32("slot standing")?;
            }
            "sitting" => {
                slot.sitting = self.parse_bool_or_i32("slot sitting")?;
            }
            "ground" => {
                slot.ground = self.parse_bool_or_i32("slot ground")?;
            }
            "flags" => {
                slot.flags = self.expect_u32("slot flags")?;
            }
            "snap_target" => {
                slot.snap_target = self.expect_i32("slot snap_target")?;
            }
            "proximity" => {
                slot.proximity = self.parse_i32_3()?;
            }
            "min_dist" => {
                slot.proximity[0] = self.expect_i32("slot min_dist")?;
            }
            "max_dist" => {
                slot.proximity[1] = self.expect_i32("slot max_dist")?;
            }
            "optimal_dist" => {
                slot.proximity[2] = self.expect_i32("slot optimal_dist")?;
            }
            "max_size" => {
                slot.max_size = self.expect_i32("slot max_size")?;
            }
            "gradient" => {
                slot.gradient = self.parse_signed_float("slot gradient")?.0 as f32;
            }
            "height" => {
                slot.height = self.expect_i32("slot height")?;
            }
            "facing" => {
                slot.facing = self.parse_facing()?;
            }
            "resolution" => {
                slot.resolution = self.expect_i32("slot resolution")?;
            }
            other => {
                return Err(Error::at(kspan, format!("unknown slot field '{other}'")));
            }
        }
        Ok(())
    }

    fn parse_bool_or_i32(&mut self, desc: &str) -> Result<i32> {
        match &self.peek().kind {
            TokenKind::Ident(s) if s == "true" => {
                self.bump();
                Ok(1)
            }
            TokenKind::Ident(s) if s == "false" => {
                self.bump();
                Ok(0)
            }
            _ => self.expect_i32(desc),
        }
    }

    fn parse_facing(&mut self) -> Result<i32> {
        match &self.peek().kind {
            TokenKind::Ident(_) => {
                let (mut dir, mut span) = self.expect_ident("slot facing direction")?;
                if dir == "Direction" && self.eat(&TokenKind::ColonColon) {
                    (dir, span) = self.expect_ident("Direction variant")?;
                }
                match dir.to_ascii_lowercase().as_str() {
                    "north" | "n" => Ok(0),
                    "ne" | "northeast" => Ok(1),
                    "east" | "e" => Ok(2),
                    "se" | "southeast" => Ok(3),
                    "south" | "s" => Ok(4),
                    "sw" | "southwest" => Ok(5),
                    "west" | "w" => Ok(6),
                    "nw" | "northwest" => Ok(7),
                    "any" => Ok(-1),
                    other => Err(Error::at(
                        span,
                        format!(
                            "unknown slot facing '{other}' (expected north/ne/east/se/south/sw/west/nw/any, Direction::*, or integer)"
                        ),
                    )),
                }
            }
            _ => self.expect_i32("slot facing"),
        }
    }

    fn parse_f32_3(&mut self) -> Result<[f32; 3]> {
        self.expect(&TokenKind::LBracket, "'['")?;
        let x = self.parse_signed_float("offset x")?.0 as f32;
        self.expect(&TokenKind::Comma, "','")?;
        let y = self.parse_signed_float("offset y")?.0 as f32;
        self.expect(&TokenKind::Comma, "','")?;
        let z = self.parse_signed_float("offset z")?.0 as f32;
        self.eat(&TokenKind::Comma);
        self.expect(&TokenKind::RBracket, "']'")?;
        Ok([x, y, z])
    }

    fn parse_i32_3(&mut self) -> Result<[i32; 3]> {
        self.expect(&TokenKind::LBracket, "'['")?;
        let a = self.expect_i32("proximity[0]")?;
        self.expect(&TokenKind::Comma, "','")?;
        let b = self.expect_i32("proximity[1]")?;
        self.expect(&TokenKind::Comma, "','")?;
        let c = self.expect_i32("proximity[2]")?;
        self.eat(&TokenKind::Comma);
        self.expect(&TokenKind::RBracket, "']'")?;
        Ok([a, b, c])
    }

    fn parse_strings_decl(
        &mut self,
        span: Span,
        attr: &StringsAttr,
        mac_resource: Option<Span>,
    ) -> Result<StringsDecl> {
        let (name, nspan) = self.expect_ident("strings const name")?;
        if name == "self" {
            return Err(Error::at(
                nspan,
                "'self' always names the running object and cannot name a constant",
            ));
        }
        if self.eat(&TokenKind::Colon) {
            let tspan = self.span();
            let ok = self.eat(&TokenKind::Amp)
                && self.eat(&TokenKind::LBracket)
                && self.eat(&TokenKind::Amp)
                && self.eat_ident("str")
                && self.eat(&TokenKind::RBracket);
            if !ok {
                return Err(Error::at(
                    tspan,
                    "'#[strings(..)] const' must have type '&[&str]'",
                ));
            }
        }
        self.expect(&TokenKind::Assign, "'='")?;
        let vspan = self.span();
        if !(self.eat(&TokenKind::Amp) && self.eat(&TokenKind::LBracket)) {
            return Err(Error::at(
                vspan,
                "expected '&[...]' string slice for '#[strings(..)] const'",
            ));
        }
        let mut entries = Vec::new();
        while !self.eat(&TokenKind::RBracket) {
            let (text, espan) =
                self.expect_string("string literal in '#[strings(..)] const' slice")?;
            let air_name = format!("s{}_{}", attr.id, entries.len());
            entries.push((espan, air_name, text));
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBracket, "']'")?;
                break;
            }
        }
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(StringsDecl {
            span,
            name,
            id: attr.id,
            label: attr.label.clone(),
            mac_resource,
            entries,
        })
    }

    fn parse_meta_field(&mut self, key: &str, span: Span) -> Result<MetaField> {
        if !self.eat(&TokenKind::Colon) && !self.eat(&TokenKind::Assign) {
            return Err(Error::at(
                self.span(),
                format!("expected ':' or '=' after '{key}'"),
            ));
        }
        let kind = match key {
            "guid" => MetaFieldKind::Guid(self.parse_guid_value("guid")?),
            "price" => MetaFieldKind::Price(self.expect_u16("price")?),
            "description" => MetaFieldKind::Description(self.expect_string("description")?.0),
            "category" => MetaFieldKind::Category(self.parse_category()?),
            "object_type" | "type" => MetaFieldKind::ObjectType(self.expect_u16("object_type")?),
            "objd_id" => MetaFieldKind::ObjdId(self.expect_u16("objd_id")?),
            "ttab_id" => MetaFieldKind::TtabId(self.expect_u16("ttab_id")?),
            "slot_id" => MetaFieldKind::SlotId(self.expect_u16("slot_id")?),
            "ctss_id" => MetaFieldKind::CtssId(self.expect_u16("ctss_id")?),
            "dgrp_id" => MetaFieldKind::DgrpId(self.expect_u16("dgrp_id")?),
            "spr2_id" => MetaFieldKind::Spr2Id(self.expect_u16("spr2_id")?),
            "palt_id" => MetaFieldKind::PaltId(self.expect_u16("palt_id")?),
            "master_id" => MetaFieldKind::MasterId(self.expect_u16("master_id")?),
            "interaction_group" => {
                MetaFieldKind::InteractionGroup(self.expect_i16("interaction_group")?)
            }
            "data_58" => MetaFieldKind::Data58(self.expect_i16("data_58")?),
            "attributes" => MetaFieldKind::Attributes(self.expect_u16("attributes")?),
            "sprite" => MetaFieldKind::Sprite(self.parse_sprite_decl()?),
            "graphics" => {
                self.expect(&TokenKind::LBracket, "'['")?;
                let mut list = Vec::new();
                while !self.eat(&TokenKind::RBracket) {
                    list.push(self.parse_sprite_decl()?);
                    if !self.eat(&TokenKind::Comma) {
                        self.expect(&TokenKind::RBracket, "']'")?;
                        break;
                    }
                }
                MetaFieldKind::Graphics(list)
            }
            "tiles" => MetaFieldKind::Tiles(self.parse_tiles_array()?),
            "semi_global" => {
                let (name, nspan) = self.expect_string("semi_global library name")?;
                crate::compile::check_semi_global_name(&name).map_err(|e| Error::at(nspan, e))?;
                MetaFieldKind::SemiGlobal(name)
            }
            _ => unreachable!("guarded by is_meta_field_name"),
        };
        self.eat_member_terminator();
        Ok(MetaField { span, kind })
    }

    fn parse_multi_tile_block(
        &mut self,
        span: Span,
        members: &mut Vec<ObjectMember>,
    ) -> Result<()> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        while !self.eat(&TokenKind::RBrace) {
            let (key, kspan) = self.expect_ident("multi_tile field ('master_id' or 'tiles')")?;
            if !self.eat(&TokenKind::Colon) && !self.eat(&TokenKind::Assign) {
                return Err(Error::at(
                    self.span(),
                    format!("expected ':' or '=' after '{key}'"),
                ));
            }
            match key.as_str() {
                "master_id" => {
                    let id = self.expect_u16("master_id")?;
                    members.push(ObjectMember::Meta(MetaField {
                        span: kspan,
                        kind: MetaFieldKind::MasterId(id),
                    }));
                }
                "tiles" => {
                    let tiles = self.parse_tiles_array()?;
                    members.push(ObjectMember::Meta(MetaField {
                        span: kspan,
                        kind: MetaFieldKind::Tiles(tiles),
                    }));
                }
                other => {
                    return Err(Error::at(
                        kspan,
                        format!("unknown multi_tile field '{other}'"),
                    ));
                }
            }
            if !self.eat(&TokenKind::Comma) && !self.eat(&TokenKind::Semicolon) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        let _ = span;
        self.eat(&TokenKind::Semicolon);
        Ok(())
    }

    fn parse_tiles_array(&mut self) -> Result<Vec<TileDecl>> {
        self.expect(&TokenKind::LBracket, "'['")?;
        let mut tiles = Vec::new();
        while !self.eat(&TokenKind::RBracket) {
            let tspan = self.span();
            let _ = self.eat_ident("tile");
            self.expect(&TokenKind::LBrace, "'{'")?;
            let mut guid: Option<u32> = None;
            let mut name: Option<String> = None;
            let mut objd_id: Option<u16> = None;
            let mut sub_index: i16 = 0;
            let mut level: i16 = 0;
            let mut lead = false;
            let mut interaction_group: Option<i16> = None;
            let mut dgrp_id: Option<u16> = None;
            let mut shape: Option<FurnitureShape> = None;
            let mut slot_id: Option<u16> = None;
            let mut ttab_id: Option<u16> = None;
            let mut attributes: Option<u16> = None;
            while !self.eat(&TokenKind::RBrace) {
                let (key, kspan) = self.expect_ident("tile field")?;
                self.expect(&TokenKind::Colon, "':'")?;
                match key.as_str() {
                    "guid" => guid = Some(self.expect_u32("tile guid")?),
                    "name" => name = Some(self.expect_string("tile name")?.0),
                    "objd_id" => objd_id = Some(self.expect_u16("tile objd_id")?),
                    "offset" | "sub_index" => {
                        sub_index = self.parse_tile_sub_index(kspan)?;
                    }
                    "level" => level = self.expect_i16("tile level")?,
                    "lead" => lead = self.expect_bool("tile lead")?,
                    "interaction_group" => {
                        interaction_group = Some(self.expect_i16("tile interaction_group")?);
                    }
                    "dgrp_id" => dgrp_id = Some(self.expect_u16("tile dgrp_id")?),
                    "shape" => {
                        let (sname, sspan) = self.expect_string("tile shape")?;
                        shape = Some(parse_furniture_shape(&sname, sspan)?);
                    }
                    "slot_id" => slot_id = Some(self.expect_u16("tile slot_id")?),
                    "ttab_id" => ttab_id = Some(self.expect_u16("tile ttab_id")?),
                    "attributes" => attributes = Some(self.expect_u16("tile attributes")?),
                    other => {
                        return Err(Error::at(kspan, format!("unknown tile field '{other}'")));
                    }
                }
                if !self.eat(&TokenKind::Comma) && !self.eat(&TokenKind::Semicolon) {
                    self.expect(&TokenKind::RBrace, "'}'")?;
                    break;
                }
            }
            let guid = guid.ok_or_else(|| Error::at(tspan, "tile requires 'guid'"))?;
            tiles.push(TileDecl {
                span: tspan,
                guid,
                name,
                objd_id,
                sub_index,
                level,
                lead,
                interaction_group,
                dgrp_id,
                shape,
                slot_id,
                ttab_id,
                attributes,
            });
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBracket, "']'")?;
                break;
            }
        }
        Ok(tiles)
    }

    fn parse_tile_sub_index(&mut self, span: Span) -> Result<i16> {
        if self.eat(&TokenKind::LBracket) {
            let dx_i64 = self.parse_signed_int("tile offset dx")?.0;
            self.expect(&TokenKind::Comma, "','")?;
            let dy_i64 = self.parse_signed_int("tile offset dy")?.0;
            self.eat(&TokenKind::Comma);
            self.expect(&TokenKind::RBracket, "']'")?;
            let dx = i8::try_from(dx_i64)
                .map_err(|_| Error::at(span, format!("tile offset dx {dx_i64} out of i8 range")))?;
            let dy = u8::try_from(dy_i64)
                .map_err(|_| Error::at(span, format!("tile offset dy {dy_i64} out of u8 range")))?;
            let encoded = (i16::from(dx) << 8) | i16::from(dy);
            if encoded == -1 {
                return Err(Error::at(
                    span,
                    "tile offset [-1, 255] collides with master sentinel -1",
                ));
            }
            Ok(encoded)
        } else {
            let val = self.expect_i16("tile sub_index")?;
            if val == -1 {
                return Err(Error::at(
                    span,
                    "tile sub_index cannot be -1 (reserved for master OBJD)",
                ));
            }
            Ok(val)
        }
    }

    fn parse_category(&mut self) -> Result<u16> {
        match &self.peek().kind {
            TokenKind::Int(_) | TokenKind::Minus | TokenKind::Plus => self.expect_u16("category"),
            TokenKind::Ident(_) => {
                let (cat, span) = self.expect_ident("category name")?;
                match cat.as_str() {
                    "seating" => Ok(1),
                    "surfaces" => Ok(2),
                    "appliances" => Ok(4),
                    "electronics" => Ok(8),
                    "plumbing" => Ok(16),
                    "decorative" => Ok(32),
                    "misc" | "general" => Ok(64),
                    "lighting" => Ok(128),
                    other => Err(Error::at(
                        span,
                        format!(
                            "unknown category '{other}' (expected seating/surfaces/appliances/electronics/plumbing/decorative/misc/lighting or u16)"
                        ),
                    )),
                }
            }
            other => Err(Error::at(
                self.span(),
                format!("expected category name or u16, found {other:?}"),
            )),
        }
    }

    fn parse_sprite_decl(&mut self) -> Result<SpriteDecl> {
        let span = self.span();
        let (head, hspan) = self.expect_ident("'Sprite'")?;
        if head != "Sprite" {
            return Err(Error::at(
                hspan,
                format!("expected 'Sprite::procedural(...)', found '{head}'"),
            ));
        }
        self.expect(&TokenKind::ColonColon, "'::'")?;
        let (ctor, cspan) = self.expect_ident("'procedural'")?;
        if ctor != "procedural" {
            return Err(Error::at(
                cspan,
                format!("unknown Sprite constructor '{ctor}' (expected 'procedural')"),
            ));
        }
        self.expect(&TokenKind::LParen, "'('")?;
        let (shape_str, sspan) = self.expect_string("sprite shape name")?;
        let shape = parse_furniture_shape(&shape_str, sspan)?;
        let mut primary_rgb = [152u8, 112, 76];
        let mut accent_rgb = [204u8, 172, 132];
        let mut trim_rgb = [84u8, 58, 38];
        if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
            primary_rgb = self.parse_color_value()?;
            if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
                accent_rgb = self.parse_color_value()?;
                if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
                    trim_rgb = self.parse_color_value()?;
                    self.eat(&TokenKind::Comma);
                }
            }
        }
        self.expect(&TokenKind::RParen, "')'")?;
        while self.eat(&TokenKind::Dot) {
            let (field, fspan) =
                self.expect_ident("sprite color method ('primary', 'accent', 'trim')")?;
            self.expect(&TokenKind::LParen, "'('")?;
            let rgb = self.parse_color_value()?;
            self.eat(&TokenKind::Comma);
            self.expect(&TokenKind::RParen, "')'")?;
            match field.as_str() {
                "primary" | "primary_rgb" => primary_rgb = rgb,
                "accent" | "accent_rgb" => accent_rgb = rgb,
                "trim" | "trim_rgb" => trim_rgb = rgb,
                other => {
                    return Err(Error::at(
                        fspan,
                        format!("unknown Sprite::procedural method '.{other}()'"),
                    ));
                }
            }
        }
        Ok(SpriteDecl {
            span,
            shape,
            primary_rgb,
            accent_rgb,
            trim_rgb,
        })
    }

    fn parse_color_value(&mut self) -> Result<[u8; 3]> {
        let span = self.span();
        match self.peek().kind {
            TokenKind::Color(rgb) => {
                self.bump();
                Ok(rgb)
            }
            TokenKind::LBracket => {
                self.bump();
                let r = self.parse_u8_channel("red channel")?;
                self.expect(&TokenKind::Comma, "','")?;
                let g = self.parse_u8_channel("green channel")?;
                self.expect(&TokenKind::Comma, "','")?;
                let b = self.parse_u8_channel("blue channel")?;
                self.eat(&TokenKind::Comma);
                self.expect(&TokenKind::RBracket, "']'")?;
                Ok([r, g, b])
            }
            ref other => Err(Error::at(
                span,
                format!("expected #RRGGBB color or [r, g, b] array, found {other:?}"),
            )),
        }
    }

    fn parse_u8_channel(&mut self, desc: &str) -> Result<u8> {
        let (v, span) = self.parse_signed_int(desc)?;
        u8::try_from(v).map_err(|_| Error::at(span, format!("{desc} {v} out of 0..=255 range")))
    }

    fn parse_const_int_expr(&mut self) -> Result<ConstIntExpr> {
        let span = self.span();
        let negate = self.eat(&TokenKind::Minus);
        let _ = self.eat(&TokenKind::Plus);
        match &self.peek().kind {
            TokenKind::Int(v) => {
                let v = *v;
                self.bump();
                let signed = if negate { -v } else { v };
                let val = i16::try_from(signed)
                    .map_err(|_| Error::at(span, format!("constant {signed} out of i16 range")))?;
                Ok(ConstIntExpr::Literal(val))
            }
            TokenKind::Ident(name) => {
                let name = name.clone();
                self.bump();
                Ok(ConstIntExpr::Param { name, negate })
            }
            other => Err(Error::at(
                span,
                format!("expected integer literal or parameter name, found {other:?}"),
            )),
        }
    }

    fn parse_guard(&mut self, span: Span, allow_autonomous: bool) -> Result<GuardDecl> {
        let mut sim_binding = "sim".to_owned();
        let mut autonomous_binding: Option<String> = None;
        if !self.eat(&TokenKind::LParen) {
            return Err(Error::at(
                self.span(),
                "'guard' requires an explicit '&self' or '&mut self' receiver: write 'guard(&self, sim) => ...' (or 'guard(&self) => ...')",
            ));
        }
        let recv_span = self.span();
        let receiver = match self.parse_self_receiver()? {
            Some((recv, _)) => recv,
            None => {
                return Err(Error::at(
                    recv_span,
                    "'guard' requires an explicit '&self' or '&mut self' receiver: write 'guard(&self, sim) => ...' (or 'guard(&mut self, sim) ...')",
                ));
            }
        };
        if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
            sim_binding = self.expect_binding_ident("guard sim parameter")?.0;
            if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
                let (auto_name, aspan) =
                    self.expect_binding_ident("guard is_autonomous parameter")?;
                if !allow_autonomous {
                    return Err(Error::at(
                        aspan,
                        "functional guards do not support a second 'is_autonomous' parameter (only interaction guards do)",
                    ));
                }
                if auto_name == sim_binding {
                    return Err(Error::at(
                        aspan,
                        format!("duplicate guard parameter name '{auto_name}'"),
                    ));
                }
                autonomous_binding = Some(auto_name);
                let _ = self.eat(&TokenKind::Comma);
            }
        }
        self.expect(&TokenKind::RParen, "')'")?;
        let kind = if self.eat(&TokenKind::FatArrow) {
            GuardBody::Expr(self.parse_expr()?)
        } else {
            GuardBody::Block(self.parse_fn_body(true)?)
        };
        Ok(GuardDecl {
            span,
            receiver,
            sim_binding,
            autonomous_binding,
            kind,
        })
    }

    /// Parses `(&mut self[, sim])` or `(&self[, sim])` on an `interaction` / `functional` `run` handler.
    fn parse_run_handler_params(&mut self) -> Result<(SelfReceiver, String)> {
        if !self.eat(&TokenKind::LParen) {
            return Err(Error::at(
                self.span(),
                "'run' requires an explicit receiver: write 'run(&mut self, sim) { ... }' or 'run(&self, sim) { ... }'",
            ));
        }
        let recv_span = self.span();
        let receiver = match self.parse_self_receiver()? {
            Some((recv, _)) => recv,
            None => {
                return Err(Error::at(
                    recv_span,
                    "'run' requires an explicit receiver: write 'run(&mut self, sim) { ... }' or 'run(&self, sim) { ... }'",
                ));
            }
        };
        let mut sim_binding = "sim".to_owned();
        if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
            sim_binding = self.expect_binding_ident("sim parameter name")?.0;
            let _ = self.eat(&TokenKind::Comma);
        }
        self.expect(&TokenKind::RParen, "')'")?;
        Ok((receiver, sim_binding))
    }

    fn parse_functional_decl(
        &mut self,
        span: Span,
        pinned_id: Option<u16>,
        pinned_guard_id: Option<u16>,
    ) -> Result<FunctionalDecl> {
        let (kind, kind_span) = self.expect_ident("functional kind (e.g. 'prep', 'cook')")?;
        let (shorthand_recv, params) = if self.peek().kind == TokenKind::LParen {
            self.parse_fn_params(false, true)?
        } else {
            (SelfReceiver::None, Vec::new())
        };
        let return_type = if self.eat(&TokenKind::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };
        self.expect(&TokenKind::LBrace, "'{'")?;

        // Check if this uses structured fields (`score:` / `guard` / `run`) or shorthand body.
        let is_structured = self.is_ident("score")
            || self.is_ident("guard")
            || self.is_ident("run")
            || (self.peek().kind == TokenKind::RBrace && shorthand_recv == SelfReceiver::None);

        if !is_structured {
            if shorthand_recv == SelfReceiver::None {
                return Err(Error::at(
                    span,
                    format!(
                        "functional '{kind}' requires an explicit '&self' / '&mut self' receiver (write 'functional {kind}(&mut self, ...) {{ ... }}' or use 'run(&mut self, sim) {{ ... }}')"
                    ),
                ));
            }
            let mut body = Vec::new();
            while !self.eat(&TokenKind::RBrace) {
                body.push(self.parse_stmt()?);
            }
            return Ok(FunctionalDecl {
                span,
                kind,
                kind_span,
                params,
                return_type,
                score: None,
                pinned_id,
                pinned_guard_id,
                guard: None,
                run_receiver: shorthand_recv,
                sim_binding: "sim".to_owned(),
                body,
            });
        }
        if shorthand_recv != SelfReceiver::None {
            return Err(Error::at(
                span,
                format!(
                    "put '{}' on 'guard(...)' / 'run(...)' inside functional '{kind}', not on the 'functional' header",
                    shorthand_recv.as_str()
                ),
            ));
        }

        let mut score = None;
        let mut guard = None;
        let mut run_receiver = SelfReceiver::MutRef;
        let mut sim_binding = "sim".to_owned();
        let mut body: Option<Vec<V2Stmt>> = None;

        while !self.eat(&TokenKind::RBrace) {
            let (field, fspan) = self.expect_ident("functional field ('score', 'guard', 'run')")?;
            match field.as_str() {
                "score" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    score = Some(self.parse_const_int_expr()?);
                    self.eat_member_terminator();
                }
                "guard" => {
                    if guard.is_some() {
                        return Err(Error::at(fspan, "duplicate 'guard' in functional block"));
                    }
                    guard = Some(self.parse_guard(fspan, false)?);
                    self.eat_member_terminator();
                }
                "run" => {
                    if body.is_some() {
                        return Err(Error::at(fspan, "duplicate 'run' in functional block"));
                    }
                    let (recv, sim_name) = self.parse_run_handler_params()?;
                    run_receiver = recv;
                    sim_binding = sim_name;
                    body = Some(self.parse_block()?);
                    self.eat_member_terminator();
                }
                other => {
                    return Err(Error::at(
                        fspan,
                        format!(
                            "unknown functional field '{other}' (expected 'score', 'guard', or 'run')"
                        ),
                    ));
                }
            }
        }
        let body = body.ok_or_else(|| {
            Error::at(
                span,
                format!("functional '{kind}' requires a 'run(&mut self, sim) {{ ... }}' block"),
            )
        })?;
        Ok(FunctionalDecl {
            span,
            kind,
            kind_span,
            params,
            return_type,
            score,
            pinned_id,
            pinned_guard_id,
            guard,
            run_receiver,
            sim_binding,
            body,
        })
    }

    fn parse_interaction_decl(
        &mut self,
        span: Span,
        pinned_id: Option<u16>,
        pinned_guard_id: Option<u16>,
    ) -> Result<InteractionDecl> {
        let (label, _) = self.expect_string("interaction label")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut autonomy = 50u32;
        let mut attenuation_code = 0u32;
        let mut attenuation = 0.02f32;
        let mut flags = 0u32;
        let mut flags2 = 0u32;
        let mut joining_index = -1i32;
        let mut advertises = Vec::new();
        let mut lock: Option<(Span, String)> = None;
        let mut guard = None;
        let mut run_receiver = SelfReceiver::MutRef;
        let mut sim_binding = "sim".to_owned();
        let mut run_body: Option<Vec<V2Stmt>> = None;

        while !self.eat(&TokenKind::RBrace) {
            let (field, fspan) = self.expect_ident("interaction field")?;
            match field.as_str() {
                "autonomy" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    autonomy = self.expect_u32("autonomy")?;
                    self.eat_member_terminator();
                }
                "attenuation_code" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    attenuation_code = self.expect_u32("attenuation_code")?;
                    self.eat_member_terminator();
                }
                "attenuation" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    attenuation = self.parse_signed_float("attenuation")?.0 as f32;
                    self.eat_member_terminator();
                }
                "flags" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    flags = self.expect_u32("interaction flags")?;
                    self.eat_member_terminator();
                }
                "flags2" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    flags2 = self.expect_u32("interaction flags2")?;
                    self.eat_member_terminator();
                }
                "joining_index" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    joining_index = self.expect_i32("joining_index")?;
                    self.eat_member_terminator();
                }
                "advertises" => {
                    self.expect(&TokenKind::Colon, "':'")?;
                    self.expect(&TokenKind::LBracket, "'['")?;
                    while !self.eat(&TokenKind::RBracket) {
                        advertises.push(self.parse_advertise_entry()?);
                        if !self.eat(&TokenKind::Comma) {
                            self.expect(&TokenKind::RBracket, "']'")?;
                            break;
                        }
                    }
                    self.eat_member_terminator();
                }
                "lock" => {
                    if lock.is_some() {
                        return Err(Error::at(
                            fspan,
                            format!("duplicate 'lock' in interaction '{label}'"),
                        ));
                    }
                    self.expect(&TokenKind::Colon, "':'")?;
                    let lspan = self.span();
                    let (base, bspan) = self.expect_ident("'self'")?;
                    if base != "self" {
                        return Err(Error::at(
                            bspan,
                            format!(
                                "interaction 'lock:' must target a bool state on 'self' (e.g. 'lock: self.occupied'), found '{base}'"
                            ),
                        ));
                    }
                    self.expect(&TokenKind::Dot, "'.'")?;
                    let (field_name, _) = self.expect_ident("state field name")?;
                    lock = Some((lspan, field_name));
                    self.eat_member_terminator();
                }
                "guard" => {
                    if guard.is_some() {
                        return Err(Error::at(
                            fspan,
                            format!("duplicate 'guard' in interaction '{label}'"),
                        ));
                    }
                    guard = Some(self.parse_guard(fspan, true)?);
                    self.eat_member_terminator();
                }
                "run" => {
                    if run_body.is_some() {
                        return Err(Error::at(
                            fspan,
                            format!("duplicate 'run' in interaction '{label}'"),
                        ));
                    }
                    let (recv, sim_name) = self.parse_run_handler_params()?;
                    run_receiver = recv;
                    sim_binding = sim_name;
                    run_body = Some(self.parse_block()?);
                    self.eat_member_terminator();
                }
                other => {
                    return Err(Error::at(
                        fspan,
                        format!("unknown interaction field '{other}'"),
                    ));
                }
            }
        }
        let run_body = run_body.ok_or_else(|| {
            Error::at(
                span,
                format!("interaction '{label}' requires a 'run(&mut self, sim) {{ ... }}' block"),
            )
        })?;
        Ok(InteractionDecl {
            span,
            label,
            pinned_id,
            pinned_guard_id,
            autonomy,
            attenuation_code,
            attenuation,
            flags,
            flags2,
            joining_index,
            advertises,
            lock,
            guard,
            run_receiver,
            sim_binding,
            run_body,
        })
    }

    fn parse_advertise_entry(&mut self) -> Result<AdvertiseDecl> {
        let (mname, span) = self.expect_ident("motive name")?;
        let motive_index = usize::from(
            motive_by_name(&mname)
                .ok_or_else(|| Error::at(span, format!("unknown motive '{mname}'")))?,
        );
        let delta = self.parse_const_int_expr()?;
        let mut minimum = ConstIntExpr::Literal(-100);
        let mut personality = 0u16;
        if self.eat(&TokenKind::LParen) {
            while !self.eat(&TokenKind::RParen) {
                let (k, kspan) = self.expect_ident("advertise option ('min' or 'personality')")?;
                self.expect(&TokenKind::Colon, "':'")?;
                match k.as_str() {
                    "min" => minimum = self.parse_const_int_expr()?,
                    "personality" => personality = self.expect_u16("personality")?,
                    other => {
                        return Err(Error::at(
                            kspan,
                            format!("unknown advertise option '{other}'"),
                        ));
                    }
                }
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RParen, "')'")?;
                    break;
                }
            }
        }
        Ok(AdvertiseDecl {
            span,
            motive_index,
            delta,
            minimum,
            personality,
        })
    }

    /// A tree's body (a `#[bhav] fn`'s or a lifecycle block's), parsed by `parse`, which may end
    /// in a `dead_nodes { .. }` block: its nodes go into the tree's `frame` (made if the tree
    /// has none).
    fn parse_tree_body(
        &mut self,
        mut frame: Option<TreeFrame>,
        parse: impl FnOnce(&mut Self) -> Result<Vec<V2Stmt>>,
    ) -> Result<(Vec<V2Stmt>, Option<TreeFrame>)> {
        let saved = self.dead_nodes_depth.replace(self.depth + 1);
        let body = parse(self);
        self.dead_nodes_depth = saved;
        let body = body?;
        if let Some((span, dead)) = self.dead_nodes.take() {
            frame
                .get_or_insert(TreeFrame {
                    span,
                    footer_only: true,
                    ..TreeFrame::default()
                })
                .dead_nodes = dead;
        }
        Ok((body, frame))
    }

    /// `dead_nodes { N: op 0xXXXX(8 bytes) -> true: T, false: F; .. }`, at the end of a tree
    /// body, its closing `}` included: the original's nodes no branch reaches, kept as bytes
    /// ([`DeadNode`]). A branch is `true`, `false`, `error` or any byte.
    fn parse_dead_nodes(&mut self) -> Result<(Span, Vec<DeadNode>)> {
        let span = self.bump().span; // 'dead_nodes'
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut dead = Vec::new();
        while !self.eat(&TokenKind::RBrace) {
            let at = self.expect_byte("dead node number")?;
            self.expect(&TokenKind::Colon, "':'")?;
            let (op, ospan) = self.expect_ident("'op'")?;
            if op != "op" {
                return Err(Error::at(ospan, "expected 'op' after a dead node's number"));
            }
            let opcode = self.expect_u16("opcode")?;
            self.expect(&TokenKind::LParen, "'('")?;
            let mut operands = [0u8; 8];
            for (i, slot) in operands.iter_mut().enumerate() {
                *slot = self.expect_byte("operand byte")?;
                if i < 7 {
                    self.eat(&TokenKind::Comma);
                }
            }
            self.eat(&TokenKind::Comma);
            self.expect(&TokenKind::RParen, "')' after 8 operand bytes")?;
            self.expect(&TokenKind::Arrow, "'->'")?;
            let on_true = self.dead_node_branch("true")?;
            self.expect(&TokenKind::Comma, "','")?;
            let on_false = self.dead_node_branch("false")?;
            self.expect(&TokenKind::Semicolon, "';' after a dead node")?;
            dead.push(DeadNode {
                at,
                opcode,
                operands,
                on_true,
                on_false,
            });
        }
        if dead.is_empty() {
            return Err(Error::at(
                span,
                "empty 'dead_nodes { }' block: list a node, or drop the block",
            ));
        }
        Ok((span, dead))
    }

    /// At a `dead_nodes { .. }` footer at the top level of the tree body being parsed.
    fn at_dead_nodes_footer(&self) -> bool {
        self.dead_nodes_depth == Some(self.depth)
            && self.is_ident("dead_nodes")
            && self.peek_at(1).kind == TokenKind::LBrace
    }

    /// `true: T` / `false: F` of a dead node: `true`, `false`, `error` or any byte.
    fn dead_node_branch(&mut self, word: &str) -> Result<u8> {
        let (kw, span) = self.expect_ident(&format!("'{word}'"))?;
        if kw != word {
            return Err(Error::at(span, format!("expected '{word}:' branch")));
        }
        self.expect(&TokenKind::Colon, "':'")?;
        match &self.peek().kind {
            TokenKind::Ident(s) if s == "error" => {
                self.bump();
                Ok(crate::lower::TARGET_ERROR)
            }
            TokenKind::Ident(s) if s == "true" => {
                self.bump();
                Ok(crate::lower::TARGET_TRUE)
            }
            TokenKind::Ident(s) if s == "false" => {
                self.bump();
                Ok(crate::lower::TARGET_FALSE)
            }
            _ => self.expect_byte("dead node branch (a byte, 'true', 'false' or 'error')"),
        }
    }

    /// An integer 0..=255.
    fn expect_byte(&mut self, desc: &str) -> Result<u8> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Int(v) => u8::try_from(v)
                .map_err(|_| Error::at(tok.span, format!("{desc} {v} is not a byte (0..=255)"))),
            other => Err(Error::at(
                tok.span,
                format!("expected {desc}, found {other:?}"),
            )),
        }
    }

    fn parse_block(&mut self) -> Result<Vec<V2Stmt>> {
        let span = self.expect(&TokenKind::LBrace, "'{'")?;
        self.enter_nesting(span)?;
        let mut items = Vec::new();
        let mut binds = false;
        let res = loop {
            if self.eat(&TokenKind::RBrace) {
                break Ok(());
            }
            if self.peek().kind == TokenKind::Eof {
                break Err(Error::at(span, "unterminated '{ ... }' block"));
            }
            if self.is_ident("dead_nodes") && self.peek_at(1).kind == TokenKind::LBrace {
                let dspan = self.span();
                if self.dead_nodes_depth != Some(self.depth) {
                    break Err(Error::at(
                        dspan,
                        "a 'dead_nodes { .. }' block goes only at the end of a tree's body (a \
                         '#[bhav] fn' or a lifecycle block), not in a nested block or a helper fn",
                    ));
                }
                match self.parse_dead_nodes() {
                    Ok(dead) => self.dead_nodes = Some(dead),
                    Err(e) => break Err(e),
                }
                if !self.eat(&TokenKind::RBrace) {
                    break Err(Error::at(
                        self.span(),
                        "a 'dead_nodes { .. }' block must end its tree's body: nothing may \
                         follow it",
                    ));
                }
                break Ok(());
            }
            if self.at_const_binding() {
                binds = true;
                match self.parse_const_binding() {
                    Ok(b) => items.push(BlockItem::Bind(b)),
                    Err(e) => break Err(e),
                }
                continue;
            }
            match self.parse_stmt() {
                Ok(s) => items.push(BlockItem::Stmt(s)),
                Err(e) => break Err(e),
            }
        };
        self.leave_nesting();
        res?;
        if !binds {
            return Ok(items
                .into_iter()
                .map(|i| match i {
                    BlockItem::Stmt(s) => s,
                    BlockItem::Bind(_) => unreachable!("no bindings"),
                })
                .collect());
        }
        specialize::expand_block(items)
    }

    /// `const NAME = ..` or `const (A, B) = ..` inside a block.
    fn at_const_binding(&self) -> bool {
        self.is_ident("const")
            && matches!(
                (&self.peek_at(1).kind, &self.peek_at(2).kind),
                (TokenKind::Ident(_), TokenKind::Assign) | (TokenKind::LParen, _)
            )
    }

    /// `const NAME = <selector>;` / `const (A, B) = <selector>;`, where the selector is a
    /// `match` or an `if` chain whose arms yield compile-time operands or leave the block (see
    /// [`specialize`]).
    fn parse_const_binding(&mut self) -> Result<ConstBinding> {
        let span = self.bump().span; // 'const'
        let (names, tuple) = if self.eat(&TokenKind::LParen) {
            let mut names = Vec::new();
            loop {
                let (n, s) = self.expect_ident("bound name")?;
                reject_world_binding(&n, s)?;
                names.push((s, n));
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
                if self.peek().kind == TokenKind::RParen {
                    break;
                }
            }
            self.expect(&TokenKind::RParen, "')'")?;
            if names.len() < 2 {
                return Err(Error::at(
                    span,
                    "a tuple const binding names at least two values",
                ));
            }
            (names, true)
        } else {
            let (n, s) = self.expect_ident("bound name")?;
            reject_world_binding(&n, s)?;
            (vec![(s, n)], false)
        };
        self.expect(&TokenKind::Assign, "'='")?;
        let sel_span = self.span();
        let selector = if self.eat_ident("match") {
            self.parse_binding_match(sel_span)?
        } else if self.eat_ident("if") {
            self.parse_binding_if(sel_span)?
        } else {
            return Err(Error::at(
                sel_span,
                "a const binding inside a block chooses its value with 'match' or 'if' (a plain constant belongs at object or file scope)",
            ));
        };
        self.expect(&TokenKind::Semicolon, "';'")?;
        let binding = ConstBinding {
            span,
            names,
            tuple,
            selector,
        };
        // Names are substituted where they are used, so a yielded name must mean the same
        // value there as at the test: a variable could have changed in between.
        if let Some((yspan, n)) = specialize::yielded_idents_at(&binding)
            .into_iter()
            .find(|(_, n)| self.bound_vars.contains(n))
        {
            return Err(Error::at(
                yspan,
                format!(
                    "a const binding yields compile-time operands, and '{n}' is a variable; \
                     use a 'let' with 'match' or 'if' for a run-time value"
                ),
            ));
        }
        Ok(binding)
    }

    fn parse_binding_match(&mut self, span: Span) -> Result<Selector> {
        self.enter_nesting(span)?;
        let res = (|| {
            let scrutinee = self.parse_expr()?;
            let open_span = self.expect(&TokenKind::LBrace, "'{'")?;
            let mut arms = Vec::new();
            loop {
                if self.eat(&TokenKind::RBrace) {
                    break;
                }
                if self.peek().kind == TokenKind::Eof {
                    return Err(Error::at(open_span, "unterminated 'match { ... }' block"));
                }
                let arm_span = self.span();
                let pattern = self.parse_match_pattern()?;
                self.expect(&TokenKind::FatArrow, "'=>'")?;
                let arm = self.parse_binding_arm(true)?;
                arms.push((arm_span, pattern, arm));
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RBrace, "',' or '}'")?;
                    break;
                }
            }
            if arms.is_empty() {
                return Err(Error::at(span, "'match' must have at least one arm"));
            }
            Ok(Selector::Match {
                span,
                scrutinee,
                arms,
            })
        })();
        self.leave_nesting();
        res
    }

    fn parse_binding_if(&mut self, span: Span) -> Result<Selector> {
        self.enter_nesting(span)?;
        let res = (|| {
            let mut arms = Vec::new();
            let mut arm_span = span;
            loop {
                let cond = self.parse_expr()?;
                let arm = self.parse_binding_arm(false)?;
                arms.push((arm_span, cond, arm));
                if !self.eat_ident("else") {
                    return Err(Error::at(
                        span,
                        "a const binding 'if' needs an 'else' (every path binds the names or leaves the block)",
                    ));
                }
                if self.is_ident("if") {
                    arm_span = self.bump().span;
                    continue;
                }
                let else_arm = self.parse_binding_arm(false)?;
                return Ok(Selector::If {
                    arms,
                    else_arm: Box::new(else_arm),
                });
            }
        })();
        self.leave_nesting();
        res
    }

    /// One arm of a binding: a value or tuple (`v`, `(a, b)`; braced as `{ v }` in an `if`),
    /// `break` / `continue` / `return ..` (in a `match`), or a block that leaves (`{ ..; return
    /// false; }`).
    fn parse_binding_arm(&mut self, in_match: bool) -> Result<Arm> {
        let span = self.span();
        if self.peek().kind == TokenKind::LBrace {
            // `{ value }` or a block of statements.
            let (saved_pos, saved_depth, saved_tails, saved_arm_tails) =
                (self.pos, self.depth, self.tails.len(), self.arm_tails.len());
            self.bump();
            let starts_stmt = matches!(
                &self.peek().kind,
                TokenKind::Ident(k) if matches!(k.as_str(), "break" | "continue" | "return" | "let" | "if" | "match" | "while" | "loop" | "for" | "repeat" | "with" | "defer" | "animate")
            ) || matches!(
                self.peek().kind,
                TokenKind::RawBlock(_) | TokenKind::Label(_)
            );
            if !starts_stmt
                && let Ok(value) = self.parse_expr()
                && self.eat(&TokenKind::RBrace)
            {
                return Ok(values_arm(span, value));
            }
            self.pos = saved_pos;
            self.depth = saved_depth;
            self.tails.truncate(saved_tails);
            self.arm_tails.truncate(saved_arm_tails);
            return Ok(Arm::Diverge(self.parse_block()?));
        }
        if !in_match {
            return Err(Error::at(span, "expected '{' after the condition"));
        }
        if let Some(stmt) = self.parse_bare_exit()? {
            return Ok(Arm::Diverge(vec![stmt]));
        }
        Ok(values_arm(span, self.parse_expr()?))
    }

    fn parse_stmt(&mut self) -> Result<V2Stmt> {
        let span = self.span();
        if let TokenKind::RawBlock(code) = &self.peek().kind {
            let code = code.clone();
            self.bump();
            return Ok(V2Stmt::RawAir { span, code });
        }
        if self.at_const_binding() {
            return Err(Error::at(
                span,
                "a const binding must be a statement of a '{ ... }' block (its region is the statements after it)",
            ));
        }
        if self.peek().kind == TokenKind::HashBracket {
            return self.parse_attr_stmt(span);
        }
        if matches!(self.peek().kind, TokenKind::Label(_)) {
            return self.parse_labelled_stmt(span);
        }
        if let Some(stmt) = self.parse_panic_macro()? {
            // `panic!();`, or `{ .. panic!() }` as a block's last statement (Rust's tail form),
            // which a tree's `dead_nodes { .. }` footer may follow.
            if self.peek().kind != TokenKind::RBrace && !self.at_dead_nodes_footer() {
                self.expect(&TokenKind::Semicolon, "';'")?;
            }
            return Ok(stmt);
        }
        if let TokenKind::Ident(kw) = &self.peek().kind {
            match kw.as_str() {
                "let" => return self.parse_let_stmt(span),
                "with" => return self.parse_with_lock_stmt(span),
                "defer" => {
                    self.bump();
                    let body = self.parse_block()?;
                    return Ok(V2Stmt::Defer { span, body });
                }
                "repeat" if self.at_removed_repeat_stmt() => {
                    return Err(Error::at(span, REMOVED_REPEAT));
                }
                "while" => return self.parse_while_stmt(span),
                "loop" if self.peek_at(1).kind == TokenKind::LBrace => {
                    return self.parse_loop_stmt(span);
                }
                "for" => return self.parse_for_stmt(span),
                "if" => return self.parse_if_stmt(span),
                "match" => return self.parse_match_stmt(span),
                "break" => {
                    self.bump();
                    let label = self.parse_jump_label();
                    self.expect(&TokenKind::Semicolon, "';'")?;
                    return Ok(V2Stmt::Break { span, label });
                }
                "continue" => {
                    self.bump();
                    let label = self.parse_jump_label();
                    self.expect(&TokenKind::Semicolon, "';'")?;
                    return Ok(V2Stmt::Continue { span, label });
                }
                "return" => {
                    self.bump();
                    if self.eat(&TokenKind::Semicolon) {
                        return Ok(V2Stmt::Return {
                            span,
                            value: None,
                            bare_error: false,
                        });
                    }
                    let bare_error =
                        self.is_ident("error") && self.peek_at(1).kind == TokenKind::Semicolon;
                    let expr = self.parse_expr()?;
                    self.expect(&TokenKind::Semicolon, "';'")?;
                    return Ok(V2Stmt::Return {
                        span,
                        value: Some(expr),
                        bare_error,
                    });
                }
                _ => {}
            }
        }

        // Parse expression or assignment statement.
        let lhs = self.parse_expr()?;
        if let TokenKind::Ident(op) = &self.peek().kind
            && matches!(op.as_str(), "flag_set" | "flag_clear")
        {
            let replacement = if op == "flag_set" {
                "lhs.set_bit(rhs);"
            } else {
                "lhs.clear_bit(rhs);"
            };
            return Err(Error::at(
                self.span(),
                format!("the infix '{op}' operator was removed: use '{replacement}' instead"),
            ));
        }
        if let Some(op) = self.try_eat_assign_op() {
            let value = self.parse_expr()?;
            self.expect(&TokenKind::Semicolon, "';'")?;
            return Ok(V2Stmt::Assign {
                span,
                target: lhs,
                op,
                value,
                pad4: None,
            });
        }
        if let Some(stmt) = Self::try_bit_assign_stmt(span, &lhs)? {
            self.expect(&TokenKind::Semicolon, "';'")?;
            return Ok(stmt);
        }
        if self.peek().kind == TokenKind::RBrace || self.at_dead_nodes_footer() {
            // A tail expression if it ends a value-returning function body (else an error at
            // the end of the file). A tree body's `dead_nodes { .. }` footer is no statement,
            // so a tail may stand before it.
            self.tails.push(span);
        } else {
            self.expect(&TokenKind::Semicolon, "';'")?;
        }
        Ok(V2Stmt::Expr { span, expr: lhs })
    }

    /// Converts `target.set_bit(bit)` / `target.clear_bit(bit)` in statement position into
    /// `V2Stmt::Assign { op: FlagSet | FlagClear }`.
    fn try_bit_assign_stmt(span: Span, expr: &V2Expr) -> Result<Option<V2Stmt>> {
        let V2Expr::MethodCall {
            span: mspan,
            receiver,
            method,
            type_args,
            args,
        } = expr
        else {
            return Ok(None);
        };
        if !matches!(method.as_str(), "set_bit" | "clear_bit") {
            return Ok(None);
        }
        if !type_args.is_empty() {
            return Err(Error::at(
                *mspan,
                format!("'.{method}(bit)' does not take type arguments"),
            ));
        }
        let [arg] = args.as_slice() else {
            return Err(Error::at(
                *mspan,
                format!("'.{method}(bit)' takes exactly 1 positional argument"),
            ));
        };
        let op = if method == "set_bit" {
            V2AssignOp::FlagSet
        } else {
            V2AssignOp::FlagClear
        };
        Ok(Some(V2Stmt::Assign {
            span,
            target: (**receiver).clone(),
            op,
            value: arg.value.clone(),
            pad4: None,
        }))
    }

    fn try_eat_assign_op(&mut self) -> Option<V2AssignOp> {
        let op = match &self.peek().kind {
            TokenKind::Assign => V2AssignOp::Set,
            TokenKind::PlusEq => V2AssignOp::Add,
            TokenKind::MinusEq => V2AssignOp::Sub,
            TokenKind::StarEq => V2AssignOp::Mul,
            TokenKind::SlashEq => V2AssignOp::Div,
            TokenKind::PercentEq => V2AssignOp::Mod,
            TokenKind::AmpEq => V2AssignOp::BitAnd,
            TokenKind::PipeEq => V2AssignOp::BitOr,
            TokenKind::CaretEq => V2AssignOp::BitXor,
            _ => return None,
        };
        self.bump();
        Some(op)
    }

    fn parse_let_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'let'
        // `let Some(name [: Type]) = expr else { ... };`
        if self.eat_ident("Some") {
            self.expect(&TokenKind::LParen, "'('")?;
            let (name, _) = self.expect_binding_ident("binding name")?;
            let ty = if self.eat(&TokenKind::Colon) {
                Some(self.parse_type()?)
            } else {
                None
            };
            self.expect(&TokenKind::RParen, "')'")?;
            self.expect(&TokenKind::Assign, "'='")?;
            let init = self.parse_expr()?;
            if !self.eat_ident("else") {
                return Err(Error::at(
                    self.span(),
                    "expected 'else { ... }' after 'let Some(...) = ...'",
                ));
            }
            let else_body = self.parse_block()?;
            self.eat(&TokenKind::Semicolon);
            return Ok(V2Stmt::LetSome {
                span,
                name,
                ty,
                init,
                else_body,
            });
        }

        let is_mut = self.eat_ident("mut");
        if self.is_ident("_") {
            // `let _ = expr;`: evaluate and discard; `_` binds nothing.
            let wild = self.span();
            self.bump();
            if is_mut {
                return Err(Error::at(
                    wild,
                    "'let mut _' has nothing to mutate: '_' binds no variable (write 'let _ = expr;')",
                ));
            }
            if self.peek().kind == TokenKind::Colon {
                return Err(Error::at(
                    self.span(),
                    "'let _' takes no type: '_' binds no variable (write 'let _ = expr;')",
                ));
            }
            if self.peek().kind != TokenKind::Assign {
                return Err(Error::at(
                    self.span(),
                    "'let _' needs a value to discard ('let _ = expr;')",
                ));
            }
            self.bump();
            let init = self.parse_expr()?;
            self.expect(&TokenKind::Semicolon, "';'")?;
            return Ok(V2Stmt::Let {
                span,
                name: "_".to_owned(),
                ty: None,
                init,
                slot: None,
            });
        }
        let (name, _) = self.expect_binding_ident("variable name")?;
        let ty = if self.eat(&TokenKind::Colon) {
            Some(self.parse_type()?)
        } else {
            None
        };
        if self.peek().kind == TokenKind::Semicolon {
            let Some(ty) = ty else {
                return Err(Error::at(
                    span,
                    format!("uninitialized 'let {name};' needs a type ('let {name}: i16;')"),
                ));
            };
            self.bump();
            return Ok(V2Stmt::LetUninit {
                span,
                name,
                ty,
                slot: None,
                param: None,
            });
        }
        self.expect(&TokenKind::Assign, "'='")?;
        let init = self.parse_expr()?;
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(V2Stmt::Let {
            span,
            name,
            ty,
            init,
            slot: None,
        })
    }

    /// `#[slot(N)] let x ..;`: a `let` whose variable lives in frame word `local[N]`;
    /// `#[temp(N)] for i in a..b { .. }`: a range loop counting in `temp[N]`;
    /// `#[pad4(0xNN)] a = b;`: an assignment whose Expression node keeps operand byte 4.
    fn parse_attr_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        let attrs = self.parse_item_attrs()?;
        attrs.only(&["slot", "param", "temp", "pad4"], "a statement")?;
        if let Some((param_span, n)) = attrs.param {
            if attrs.slot.is_some() || attrs.temp.is_some() || attrs.pad4.is_some() {
                return Err(Error::at(
                    param_span,
                    "'#[param(N)]' goes alone on a 'let': it cannot be combined with '#[slot]', '#[temp]' or '#[pad4]'",
                ));
            }
            return self.parse_param_let(span, param_span, n);
        }
        if let Some((pad_span, byte)) = attrs.pad4 {
            if attrs.slot.is_some() || attrs.temp.is_some() {
                return Err(Error::at(
                    pad_span,
                    "'#[pad4]' goes alone on an assignment: it cannot be combined with '#[slot]' or '#[temp]'",
                ));
            }
            let stmt_span = self.span();
            return match self.parse_stmt()? {
                V2Stmt::Assign {
                    span: _,
                    target,
                    op,
                    value,
                    pad4: None,
                } => Ok(V2Stmt::Assign {
                    span,
                    target,
                    op,
                    value,
                    pad4: Some(byte),
                }),
                _ => Err(Error::at(
                    stmt_span,
                    "'#[pad4(0xNN)]' must be followed by an assignment ('a = b;', 'a += b;', ..)",
                )),
            };
        }
        if let Some((temp_span, t)) = attrs.temp {
            if attrs.slot.is_some() {
                return Err(Error::at(
                    span,
                    "'#[slot]' and '#[temp]' cannot be combined",
                ));
            }
            // `#[temp(N)] 'label: for ..` names the loop too.
            let labelled = matches!(self.peek().kind, TokenKind::Label(_));
            let for_at = if labelled { 2 } else { 0 };
            if !matches!(&self.peek_at(for_at).kind, TokenKind::Ident(kw) if kw == "for") {
                return Err(Error::at(
                    self.span(),
                    "'#[temp(N)]' must be followed by a range loop ('for i in a..b { .. }')",
                ));
            }
            let for_span = self.span();
            let mut stmt = if labelled {
                self.parse_labelled_stmt(for_span)?
            } else {
                self.parse_for_stmt(for_span)?
            };
            let V2Stmt::ForEach {
                iter: ForEachIter::Range { temp, .. },
                ..
            } = &mut stmt
            else {
                return Err(Error::at(
                    temp_span,
                    "'#[temp(N)]' applies to range loops ('for i in a..b'), not object iterators",
                ));
            };
            *temp = Some(t);
            return Ok(stmt);
        }
        let Some((slot_span, n)) = attrs.slot else {
            return Err(Error::at(span, "expected '#[slot(N)] let ..'"));
        };
        let n = u8::try_from(n)
            .map_err(|_| Error::at(slot_span, format!("local slot {n} is out of range 0..=255")))?;
        if !matches!(&self.peek().kind, TokenKind::Ident(kw) if kw == "let") {
            return Err(Error::at(
                self.span(),
                "'#[slot(N)]' must be followed by a 'let' statement",
            ));
        }
        let let_span = self.span();
        match self.parse_let_stmt(let_span)? {
            V2Stmt::Let { name, .. } if name == "_" => Err(Error::at(
                slot_span,
                "'let _' binds no variable, so it has no slot to place",
            )),
            V2Stmt::Let {
                span: _,
                name,
                ty,
                init,
                slot: _,
            } => Ok(V2Stmt::Let {
                span,
                name,
                ty,
                init,
                slot: Some(n),
            }),
            V2Stmt::LetUninit {
                span: _, name, ty, ..
            } => Ok(V2Stmt::LetUninit {
                span,
                name,
                ty,
                slot: Some(n),
                param: None,
            }),
            _ => Err(Error::at(
                let_span,
                "'#[slot(N)]' applies to 'let x = ..;' and 'let x: T;', not 'let Some(..)'",
            )),
        }
    }

    /// `#[param(N)] let [mut] name: T;`: names the frame's argument word `param[N]`. It takes
    /// no value: the word holds what the caller passed (or whatever the body last wrote).
    fn parse_param_let(&mut self, span: Span, param_span: Span, n: i64) -> Result<V2Stmt> {
        let n = u8::try_from(n).map_err(|_| {
            Error::at(
                param_span,
                format!("parameter word {n} is out of range 0..=255"),
            )
        })?;
        if !self.is_ident("let") {
            return Err(Error::at(
                self.span(),
                "'#[param(N)]' must be followed by 'let [mut] name: T;'",
            ));
        }
        self.bump(); // 'let'
        self.eat_ident("mut");
        let (name, name_span) = self.expect_binding_ident("parameter binding name")?;
        if name == "_" {
            return Err(Error::at(
                name_span,
                "'let _' binds no variable, so '#[param(N)]' has nothing to name",
            ));
        }
        if !self.eat(&TokenKind::Colon) {
            return Err(Error::at(
                self.span(),
                format!("'#[param({n})] let {name}' needs a type ('let {name}: i16;')"),
            ));
        }
        let ty = self.parse_type()?;
        if self.peek().kind == TokenKind::Assign {
            return Err(Error::at(
                self.span(),
                format!(
                    "'#[param({n})] let {name}' names the caller's argument, so it takes no value: assign it in a statement of its own ('{name} = ..;')"
                ),
            ));
        }
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(V2Stmt::LetUninit {
            span,
            name,
            ty,
            slot: None,
            param: Some(n),
        })
    }

    fn parse_with_lock_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'with'
        if !self.eat_ident("lock") {
            return Err(Error::at(self.span(), "expected 'lock(...)' after 'with'"));
        }
        self.expect(&TokenKind::LParen, "'('")?;
        let lock_expr = self.parse_expr()?;
        self.expect(&TokenKind::RParen, "')'")?;
        let body = self.parse_block()?;
        Ok(V2Stmt::WithLock {
            span,
            lock_expr,
            body,
        })
    }

    /// `loop { .. }`: `while true` without a condition node.
    fn parse_loop_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'loop'
        let body = self.parse_block()?;
        Ok(V2Stmt::While {
            span,
            cond: V2Expr::Bool(span, true),
            cancel_on_abort: false,
            body,
            label: None,
        })
    }

    /// The optional `'label` after `break` / `continue`.
    fn parse_jump_label(&mut self) -> Option<String> {
        let TokenKind::Label(name) = &self.peek().kind else {
            return None;
        };
        let name = name.clone();
        self.bump();
        Some(name)
    }

    /// `'label: loop / while / for ..` (the loop keeps its keyword's span) or
    /// `'label: { .. }` (a block `break 'label;` leaves).
    fn parse_labelled_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        let TokenKind::Label(name) = self.peek().kind.clone() else {
            return Err(Error::at(span, "expected a label ('name:')"));
        };
        self.bump();
        self.expect(&TokenKind::Colon, "':' after the label")?;
        if self.peek().kind == TokenKind::LBrace {
            let body = self.parse_block()?;
            return Ok(V2Stmt::Block {
                span,
                label: name,
                body,
            });
        }
        let kw_span = self.span();
        let mut stmt = match &self.peek().kind {
            TokenKind::Ident(k) if k == "loop" && self.peek_at(1).kind == TokenKind::LBrace => {
                self.parse_loop_stmt(kw_span)?
            }
            TokenKind::Ident(k) if k == "while" => self.parse_while_stmt(kw_span)?,
            TokenKind::Ident(k) if k == "for" => self.parse_for_stmt(kw_span)?,
            TokenKind::Ident(k) if k == "repeat" => {
                return Err(Error::at(kw_span, REMOVED_REPEAT));
            }
            _ => {
                return Err(Error::at(
                    kw_span,
                    format!(
                        "the label '{name} goes on a loop ('loop', 'while', 'for') or a \
                         block ('{{ .. }}')"
                    ),
                ));
            }
        };
        match &mut stmt {
            V2Stmt::While { label, .. } | V2Stmt::ForEach { label, .. } => *label = Some(name),
            _ => return Err(Error::at(kw_span, "expected a loop after the label")),
        }
        Ok(stmt)
    }

    /// Distinguishes a removed `repeat <count> [cancel_on_abort] { ... }` loop statement from an
    /// ordinary assignment/call/expression statement starting with a variable or function named
    /// `repeat` (e.g. `repeat += 1;`, `repeat = 2;`, `repeat(3);`, `repeat + 1`).
    fn at_removed_repeat_stmt(&self) -> bool {
        match &self.peek_at(1).kind {
            TokenKind::LBrace => true,
            TokenKind::LParen => {
                // `repeat (n + 1) { ... }` is the removed loop; `repeat(n);` or `repeat(n) + 1` is a call.
                let mut depth = 0usize;
                let mut off = 1usize;
                loop {
                    match &self.peek_at(off).kind {
                        TokenKind::LParen => depth += 1,
                        TokenKind::RParen => {
                            depth -= 1;
                            if depth == 0 {
                                let next = &self.peek_at(off + 1).kind;
                                return matches!(next, TokenKind::LBrace)
                                    || matches!(next, TokenKind::Ident(s) if s == "cancel_on_abort");
                            }
                        }
                        TokenKind::Eof => return false,
                        _ => {}
                    }
                    off += 1;
                }
            }
            // Tokens that can only continue an expression/statement starting with the identifier
            // `repeat` (never begin a legacy `repeat <count> { ... }` count expression).
            TokenKind::Assign
            | TokenKind::PlusEq
            | TokenKind::MinusEq
            | TokenKind::StarEq
            | TokenKind::SlashEq
            | TokenKind::PercentEq
            | TokenKind::AmpEq
            | TokenKind::PipeEq
            | TokenKind::CaretEq
            | TokenKind::Plus
            | TokenKind::Star
            | TokenKind::Slash
            | TokenKind::Percent
            | TokenKind::Amp
            | TokenKind::Pipe
            | TokenKind::Caret
            | TokenKind::AndAnd
            | TokenKind::OrOr
            | TokenKind::EqEq
            | TokenKind::BangEq
            | TokenKind::Lt
            | TokenKind::LtEq
            | TokenKind::Gt
            | TokenKind::GtEq
            | TokenKind::Dot
            | TokenKind::DotDot
            | TokenKind::DotDotEq
            | TokenKind::Colon
            | TokenKind::ColonColon
            | TokenKind::Comma
            | TokenKind::Semicolon
            | TokenKind::RBrace
            | TokenKind::RParen
            | TokenKind::RBracket
            | TokenKind::LBracket
            | TokenKind::Question
            | TokenKind::Arrow
            | TokenKind::FatArrow
            | TokenKind::Eof => false,
            TokenKind::Ident(s) if s == "as" => false,
            // Otherwise (e.g. `repeat 3 { ... }`, `repeat n { ... }`, `repeat -1 { ... }`),
            // require a `{` at depth 0 before any statement boundary (`;`, `}`) or nested
            // control-flow header (`if`, `match`, `while`, `for`, `loop`), so `repeat - 1` or
            // `repeat - if c { 1 } else { 2 }` still parses as an ordinary expression.
            _ => {
                let mut depth = 0usize;
                let mut off = 1usize;
                loop {
                    match &self.peek_at(off).kind {
                        TokenKind::LParen | TokenKind::LBracket => depth += 1,
                        TokenKind::RParen | TokenKind::RBracket => {
                            if depth == 0 {
                                return false;
                            }
                            depth -= 1;
                        }
                        TokenKind::LBrace if depth == 0 => return true,
                        TokenKind::Semicolon | TokenKind::RBrace | TokenKind::Eof if depth == 0 => {
                            return false;
                        }
                        TokenKind::Ident(s)
                            if depth == 0
                                && matches!(
                                    s.as_str(),
                                    "if" | "match" | "while" | "for" | "loop"
                                ) =>
                        {
                            return false;
                        }
                        TokenKind::Eof => return false,
                        _ => {}
                    }
                    off += 1;
                }
            }
        }
    }

    fn parse_while_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'while'
        let cond = self.parse_expr()?;
        let cancel_on_abort = self.eat_ident("cancel_on_abort");
        let body = self.parse_block()?;
        Ok(V2Stmt::While {
            span,
            cond,
            cancel_on_abort,
            body,
            label: None,
        })
    }

    fn parse_for_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'for'
        if self.peek().kind == TokenKind::LParen {
            return Err(Error::at(
                self.span(),
                "destructuring patterns like 'for (i, x) in ...' are not supported in .antics: bind a single identifier ('for i in a..b { ... }')",
            ));
        }
        let (binding, _) = self.expect_binding_ident("loop variable name")?;
        if !self.eat_ident("in") {
            return Err(Error::at(self.span(), "expected 'in' in 'for' loop"));
        }
        let ispan = self.span();
        if let Some(iter) = self.try_parse_range_iter()? {
            let cancel_on_abort = self.eat_ident("cancel_on_abort");
            let body = self.parse_block()?;
            if self.eat_ident("else") {
                return Err(Error::at(
                    self.span(),
                    "'for ... else' requires an object iterator",
                ));
            }
            return Ok(V2Stmt::ForEach {
                span,
                binding,
                iter,
                cancel_on_abort,
                body,
                else_body: None,
                label: None,
            });
        }
        let (src, _) = self
            .expect_ident("iterator ('a..b', 'objects_by_guid', 'objects_of', 'lot', or 'self')")?;
        let iter = match src.as_str() {
            "objects_by_guid" => {
                self.expect(&TokenKind::LParen, "'('")?;
                let guid = self.parse_expr()?;
                self.expect(&TokenKind::RParen, "')'")?;
                ForEachIter::ObjectsByGuid(guid)
            }
            "lot" => {
                self.expect(&TokenKind::Dot, "'.'")?;
                let (m, mspan) = self.expect_ident("'sims' or 'objects'")?;
                self.expect(&TokenKind::LParen, "'('")?;
                self.expect(&TokenKind::RParen, "')'")?;
                match m.as_str() {
                    "sims" => ForEachIter::LotSims,
                    "objects" => ForEachIter::LotObjects,
                    other => {
                        return Err(Error::at(
                            mspan,
                            format!(
                                "unknown lot iterator 'lot.{other}()' (expected 'lot.sims()' or 'lot.objects()')"
                            ),
                        ));
                    }
                }
            }
            "objects_of" => {
                self.expect(&TokenKind::ColonColon, "'::'")?;
                self.expect(&TokenKind::Lt, "'<'")?;
                let (object_type, ospan) = self.expect_ident("object type name")?;
                self.expect(&TokenKind::Gt, "'>'")?;
                self.expect(&TokenKind::LParen, "'('")?;
                self.expect(&TokenKind::RParen, "')'")?;
                ForEachIter::ObjectsOf {
                    span: ospan,
                    object_type,
                }
            }
            "self" => {
                self.expect(&TokenKind::Dot, "'.'")?;
                let (m, mspan) = self.expect_ident("'parts'")?;
                if m != "parts" {
                    return Err(Error::at(
                        mspan,
                        format!("unknown self iterator 'self.{m}()' (expected 'self.parts()')"),
                    ));
                }
                self.expect(&TokenKind::LParen, "'('")?;
                self.expect(&TokenKind::RParen, "')'")?;
                ForEachIter::SelfParts
            }
            other => {
                return Err(Error::at(
                    ispan,
                    format!(
                        "unsupported 'for' iterator '{other}' (expected 'a..b', 'objects_of::<Type>()', 'objects_by_guid(0x...)', 'lot.sims()', 'lot.objects()', or 'self.parts()')"
                    ),
                ));
            }
        };
        if self.peek().kind == TokenKind::Dot {
            let dspan = self.span();
            self.bump();
            if let TokenKind::Ident(m) = &self.peek().kind {
                return Err(Error::at(
                    self.span(),
                    format!(
                        "iterator adapter '.{m}(...)' is not supported on object iterators in .antics"
                    ),
                ));
            }
            return Err(Error::at(
                dspan,
                "iterator adapters are not supported on object iterators in .antics",
            ));
        }
        if self.is_ident("cancel_on_abort") {
            return Err(Error::at(
                self.span(),
                "'cancel_on_abort' is only supported on 'while' and range 'for' loops, not object iterators",
            ));
        }
        let body = self.parse_block()?;
        let else_body = if self.eat_ident("else") {
            Some(self.parse_block()?)
        } else {
            None
        };
        Ok(V2Stmt::ForEach {
            span,
            binding,
            iter,
            cancel_on_abort: false,
            body,
            else_body,
            label: None,
        })
    }

    /// Formats a clear diagnostic for an unsupported range iterator adapter.
    fn unsupported_range_adapter_error(m: &str, mspan: Span) -> Error {
        match m {
            "step_by" => Error::at(
                mspan,
                "range adapter '.step_by(...)' is not supported in .antics: only '.rev()' is supported on ranges; use a 'while' loop with an explicit step instead",
            ),
            "enumerate" => Error::at(
                mspan,
                "iterator adapter '.enumerate()' is not supported in .antics: only '.rev()' is supported on ranges; track an explicit counter with 'let i = 0;' instead",
            ),
            _ => Error::at(
                mspan,
                format!(
                    "iterator adapter '.{m}(...)' is not supported in .antics: only '.rev()' is supported on ranges ('for i in (a..b).rev() {{ ... }}')"
                ),
            ),
        }
    }

    /// Parses `a..b`, `a..=b`, or `(a..b).rev()` when the iterator is a range (anything other
    /// than the built-in object iterators).
    fn try_parse_range_iter(&mut self) -> Result<Option<ForEachIter>> {
        if matches!(self.peek().kind, TokenKind::DotDot | TokenKind::DotDotEq) {
            return Err(Error::at(
                self.span(),
                "open-start ranges ('..n' / '..=n') are not supported in 'for' loops: specify an explicit start bound ('for i in 0..n { ... }')",
            ));
        }
        if self.peek().kind == TokenKind::LBracket
            || (self.peek().kind == TokenKind::Amp && self.peek_at(1).kind == TokenKind::LBracket)
        {
            return Err(Error::at(
                self.span(),
                "iterating over array/slice literals ('[...]' / '&[...]') is not supported in .antics: use an integer range ('for i in 0..n { ... }') or a built-in object iterator ('objects_of::<T>()', 'objects_by_guid(...)', 'lot.sims()', 'lot.objects()', 'self.parts()')",
            ));
        }
        if self.peek().kind == TokenKind::Amp {
            return Err(Error::at(
                self.span(),
                "iterating over references ('&...') is not supported in .antics: use an integer range ('for i in 0..n { ... }') or a built-in object iterator ('objects_of::<T>()', 'objects_by_guid(...)', 'lot.sims()', 'lot.objects()', 'self.parts()')",
            ));
        }
        if self.peek().kind == TokenKind::LParen {
            // `(a..b).rev()`, or a range whose start is parenthesized (`(n + 1)..m`).
            // Once the start is followed by `..`/`..=` inside the parentheses, this is the
            // reversed form and its errors are reported as such.
            let (saved_pos, saved_depth) = (self.pos, self.depth);
            self.bump();
            if matches!(self.peek().kind, TokenKind::DotDot | TokenKind::DotDotEq) {
                return Err(Error::at(
                    self.span(),
                    "open-start ranges ('..n' / '..=n') are not supported in 'for' loops: specify an explicit start bound ('for i in (0..n).rev() { ... }')",
                ));
            }
            let rev = match self.parse_expr() {
                Ok(start)
                    if matches!(self.peek().kind, TokenKind::DotDot | TokenKind::DotDotEq) =>
                {
                    let dot_span = self.span();
                    let inclusive = self.eat(&TokenKind::DotDotEq);
                    if !inclusive {
                        self.bump();
                    }
                    if self.peek().kind == TokenKind::RParen {
                        return Err(Error::at(
                            dot_span,
                            "open-ended range 'a..' is not supported in 'for' loops: specify an explicit end bound ('for i in (a..b).rev() { ... }')",
                        ));
                    }
                    let end = self.parse_expr()?;
                    Some((start, end, inclusive))
                }
                _ => None,
            };
            if let Some((start, end, inclusive)) = rev {
                self.expect(&TokenKind::RParen, "')'")?;
                if !self.eat(&TokenKind::Dot) {
                    return Err(Error::at(
                        self.span(),
                        "parenthesized range '(a..b)' is only used with '.rev()': write 'for i in a..b { ... }' or 'for i in (a..b).rev() { ... }'",
                    ));
                }
                let (m, mspan) = self.expect_ident("'rev'")?;
                if m != "rev" {
                    return Err(Self::unsupported_range_adapter_error(&m, mspan));
                }
                self.expect(&TokenKind::LParen, "'('")?;
                self.expect(&TokenKind::RParen, "')'")?;
                if self.peek().kind == TokenKind::Dot {
                    let dspan = self.span();
                    self.bump();
                    if let TokenKind::Ident(chain) = &self.peek().kind {
                        return Err(Error::at(
                            self.span(),
                            format!(
                                "chained range adapter '.{chain}(...)' after '.rev()' is not supported in .antics: only '(a..b).rev()' and '(a..=b).rev()' are supported"
                            ),
                        ));
                    }
                    return Err(Error::at(
                        dspan,
                        "chained range adapters after '.rev()' are not supported in .antics",
                    ));
                }
                return Ok(Some(ForEachIter::Range {
                    start,
                    end,
                    inclusive,
                    rev: true,
                    temp: None,
                }));
            }
            self.pos = saved_pos;
            self.depth = saved_depth;
        }
        // The builtin iterators, by their call syntax: `objects_by_guid(...)`, `objects_of::<T>()`,
        // and the method forms `lot.sims()`, `lot.objects()`, `self.parts()` (another `lot.x()`
        // or `self.x()` gets the iterator diagnostic). Anything else, such as `self.count..3` or
        // a local named `objects_by_guid`, is a range start.
        let is_method_call = |p: &Self| {
            p.peek_at(1).kind == TokenKind::Dot
                && matches!(p.peek_at(2).kind, TokenKind::Ident(_))
                && p.peek_at(3).kind == TokenKind::LParen
        };
        let builtin = match &self.peek().kind {
            TokenKind::Ident(s) => match s.as_str() {
                "objects_by_guid" => self.peek_at(1).kind == TokenKind::LParen,
                "objects_of" => self.peek_at(1).kind == TokenKind::ColonColon,
                "lot" | "self" => is_method_call(self),
                _ => false,
            },
            _ => false,
        };
        if builtin {
            return Ok(None);
        }
        let (start, end, inclusive) = self.parse_range_bounds()?;
        Ok(Some(ForEachIter::Range {
            start,
            end,
            inclusive,
            rev: false,
            temp: None,
        }))
    }

    fn is_unsupported_for_iter_method(name: &str) -> bool {
        matches!(
            name,
            "iter"
                | "into_iter"
                | "iter_mut"
                | "enumerate"
                | "step_by"
                | "take"
                | "skip"
                | "filter"
                | "map"
                | "flat_map"
                | "filter_map"
                | "rev"
                | "zip"
                | "chain"
                | "fold"
                | "cloned"
                | "copied"
                | "cycle"
                | "peekable"
        )
    }

    /// Scans tokens starting at `from` up to the next `{`, `;`, or `Eof` for an unsupported Rust
    /// iterator method/adapter call `.method(`. Used when `parse_expr()` fails on closure syntax
    /// such as `values.iter().map(|x| x)` or `values.filter(|x| x > 0)`.
    fn find_unsupported_iter_method_ahead(&self, from: usize) -> Option<(String, Span)> {
        let mut i = from;
        while i < self.tokens.len() {
            match &self.tokens[i].kind {
                TokenKind::LBrace | TokenKind::Semicolon | TokenKind::Eof => break,
                TokenKind::Dot => {
                    if let (Some(mid), Some(lp)) = (self.tokens.get(i + 1), self.tokens.get(i + 2))
                        && let TokenKind::Ident(m) = &mid.kind
                        && lp.kind == TokenKind::LParen
                        && Self::is_unsupported_for_iter_method(m)
                    {
                        return Some((m.clone(), mid.span));
                    }
                }
                _ => {}
            }
            i += 1;
        }
        None
    }

    fn parse_range_bounds(&mut self) -> Result<(V2Expr, V2Expr, bool)> {
        let start_pos = self.pos;
        let start = match self.parse_expr() {
            Ok(e) => e,
            Err(e) => {
                if let Some((method, span)) = self.find_unsupported_iter_method_ahead(start_pos) {
                    return Err(Error::at(
                        span,
                        format!(
                            "iterator method '.{method}(...)' is not supported in 'for' loops: use an integer range ('a..b', 'a..=b', '(a..b).rev()') or a built-in object iterator ('objects_of::<T>()', 'objects_by_guid(...)', 'lot.sims()', 'lot.objects()', 'self.parts()')"
                        ),
                    ));
                }
                return Err(e);
            }
        };
        let inclusive = if self.eat(&TokenKind::DotDotEq) {
            true
        } else if self.eat(&TokenKind::DotDot) {
            false
        } else {
            return Err(match &start {
                V2Expr::MethodCall { span, method, .. }
                    if Self::is_unsupported_for_iter_method(method) =>
                {
                    Error::at(
                        *span,
                        format!(
                            "iterator method '.{method}(...)' is not supported in 'for' loops: use an integer range ('a..b', 'a..=b', '(a..b).rev()') or a built-in object iterator ('objects_of::<T>()', 'objects_by_guid(...)', 'lot.sims()', 'lot.objects()', 'self.parts()')"
                        ),
                    )
                }
                V2Expr::Ident(id_span, name) => Error::at(
                    *id_span,
                    format!(
                        "unsupported 'for' iterator '{name}': .antics 'for' loops only iterate integer ranges ('a..b', 'a..=b', '(a..b).rev()') or built-in object iterators ('objects_of::<T>()', 'objects_by_guid(...)', 'lot.sims()', 'lot.objects()', 'self.parts()')"
                    ),
                ),
                _ => Error::at(
                    self.span(),
                    "expected '..' or '..=' in 'for' range loop (supported iterators: 'a..b', 'a..=b', '(a..b).rev()', 'objects_of::<T>()', 'objects_by_guid(...)', 'lot.sims()', 'lot.objects()', 'self.parts()')",
                ),
            });
        };
        if self.peek().kind == TokenKind::LBrace {
            return Err(Error::at(
                self.span(),
                "open-ended range 'a..' is not supported in 'for' loops: specify an explicit end bound ('for i in a..b { ... }') or use 'loop { ... }' / 'while ... { ... }'",
            ));
        }
        let end_pos = self.pos;
        let end = match self.parse_expr() {
            Ok(e) => e,
            Err(e) => {
                if let Some((method, span)) = self.find_unsupported_iter_method_ahead(end_pos) {
                    return Err(Self::unsupported_range_adapter_error(&method, span));
                }
                return Err(e);
            }
        };
        if let V2Expr::MethodCall { span, method, .. } = &end {
            if method == "rev" {
                return Err(Error::at(
                    *span,
                    "range adapter '.rev()' requires parentheses around the range: write 'for i in (a..b).rev() { ... }'",
                ));
            }
            if Self::is_unsupported_for_iter_method(method) {
                return Err(Self::unsupported_range_adapter_error(method, *span));
            }
        }
        Ok((start, end, inclusive))
    }

    fn parse_if_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'if'
        // `if let Some(name [: Type]) = expr { .. } [else ..]`. A pattern follows `let`; a
        // variable named `let` (`if let { .. }`, `if let == 1 { .. }`) is still a condition.
        let let_some = if self.is_ident("let")
            && matches!(
                self.peek_at(1).kind,
                TokenKind::Ident(_) | TokenKind::LParen
            ) {
            self.bump(); // 'let'

            if !self.eat_ident("Some") {
                return Err(Error::at(
                    self.span(),
                    "'if let' takes only the pattern 'Some(name)' ('if let Some(v) = f() { .. }')",
                ));
            }
            self.expect(&TokenKind::LParen, "'('")?;
            let (name, _) = self.expect_binding_ident("binding name")?;
            let ty = if self.eat(&TokenKind::Colon) {
                Some(self.parse_type()?)
            } else {
                None
            };
            self.expect(&TokenKind::RParen, "')'")?;
            self.expect(&TokenKind::Assign, "'='")?;
            Some((name, ty))
        } else {
            None
        };
        let cond = self.parse_expr()?;
        let then_body = self.parse_block()?;
        let else_body = if self.eat_ident("else") {
            if self.is_ident("if") {
                let elif_span = self.span();
                self.enter_nesting(elif_span)?;
                let elif = self.parse_if_stmt(elif_span);
                self.leave_nesting();
                vec![elif?]
            } else {
                self.parse_block()?
            }
        } else {
            Vec::new()
        };
        if let Some((name, ty)) = let_some {
            return Ok(V2Stmt::IfLetSome {
                span,
                name,
                ty,
                init: cond,
                then_body,
                else_body,
            });
        }
        Ok(V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        })
    }

    /// A match arm's body without braces: a statement (`return x;`), or an expression or
    /// assignment ended by `,` or by the match's closing `}` (`0 => f(),`, `1 => x = 2,`).
    fn parse_arm_stmt(&mut self) -> Result<V2Stmt> {
        let (saved_pos, saved_depth, saved_tails, saved_arm_tails) =
            (self.pos, self.depth, self.tails.len(), self.arm_tails.len());
        let stmt_err = match self.parse_stmt() {
            Ok(s) => {
                // `_ => f() }`: the last arm's expression ends at the match's `}`.
                // Only one without ';' is the arm's value (`_ => f() }`).
                if let V2Stmt::Expr { span, .. } = &s
                    && self.tails.contains(span)
                {
                    self.tails.retain(|t| t != span);
                    self.arm_tails.push(*span);
                }
                let _ = self.eat(&TokenKind::Comma);
                return Ok(s);
            }
            Err(e) => e,
        };
        self.pos = saved_pos;
        self.depth = saved_depth;
        self.tails.truncate(saved_tails);
        self.arm_tails.truncate(saved_arm_tails);
        let short = self.parse_short_arm();
        // Neither form fits: the statement's diagnostic is the one to report.
        short.map_err(|_| stmt_err)
    }

    /// A match arm's short form, ended by `,` or the match's `}`: a bare exit (`1 => break,`,
    /// `_ => return false,`), an assignment (`1 => x = 2,`, also to a binding named `break` or
    /// `return`), or an expression (the arm's value). The expression is parsed once.
    fn parse_short_arm(&mut self) -> Result<V2Stmt> {
        let span = self.span();
        let at = (self.pos, self.depth, self.tails.len(), self.arm_tails.len());
        let restore = |p: &mut Self| {
            p.pos = at.0;
            p.depth = at.1;
            p.tails.truncate(at.2);
            p.arm_tails.truncate(at.3);
        };
        let ends_arm =
            |p: &mut Self| p.eat(&TokenKind::Comma) || p.peek().kind == TokenKind::RBrace;
        // A bare exit must end the arm; otherwise the keyword is a binding's name.
        if self.is_ident("break")
            || self.is_ident("continue")
            || self.is_ident("return")
            || self.is_ident("panic")
        {
            if let Ok(Some(exit)) = self.parse_bare_exit()
                && ends_arm(self)
            {
                return Ok(exit);
            }
            restore(self);
        }
        let lhs = self.parse_expr()?;
        if let TokenKind::Ident(op) = &self.peek().kind
            && matches!(op.as_str(), "flag_set" | "flag_clear")
        {
            let replacement = if op == "flag_set" {
                "lhs.set_bit(rhs);"
            } else {
                "lhs.clear_bit(rhs);"
            };
            return Err(Error::at(
                self.span(),
                format!("the infix '{op}' operator was removed: use '{replacement}' instead"),
            ));
        }
        let stmt = if let Some(op) = self.try_eat_assign_op() {
            let value = self.parse_expr()?;
            V2Stmt::Assign {
                span,
                target: lhs,
                op,
                value,
                pad4: None,
            }
        } else if let Some(bit_stmt) = Self::try_bit_assign_stmt(span, &lhs)? {
            bit_stmt
        } else {
            self.arm_tails.push(span);
            V2Stmt::Expr { span, expr: lhs }
        };
        if ends_arm(self) {
            Ok(stmt)
        } else {
            Err(Error::at(
                self.span(),
                "expected ',' or '}' after a match arm",
            ))
        }
    }

    fn parse_match_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'match'
        let scrutinee = self.parse_expr()?;
        let open_span = self.expect(&TokenKind::LBrace, "'{'")?;
        self.enter_nesting(open_span)?;
        let mut arms = Vec::new();
        let res = loop {
            if self.eat(&TokenKind::RBrace) {
                break Ok(arms);
            }
            if self.peek().kind == TokenKind::Eof {
                break Err(Error::at(open_span, "unterminated 'match { ... }' block"));
            }
            let arm_span = self.span();
            let pattern = match self.parse_match_pattern() {
                Ok(p) => p,
                Err(e) => break Err(e),
            };
            if let Err(e) = self.expect(&TokenKind::FatArrow, "'=>'") {
                break Err(e);
            }
            let body = if self.peek().kind == TokenKind::LBrace {
                match self.parse_block() {
                    Ok(b) => {
                        let _ = self.eat(&TokenKind::Comma);
                        b
                    }
                    Err(e) => break Err(e),
                }
            } else {
                match self.parse_arm_stmt() {
                    Ok(s) => vec![s],
                    Err(e) => break Err(e),
                }
            };
            arms.push(MatchArm {
                span: arm_span,
                pattern,
                body,
            });
        };
        self.leave_nesting();
        let arms = res?;
        if arms.is_empty() {
            return Err(Error::at(span, "'match' must have at least one arm"));
        }
        Ok(V2Stmt::Match {
            span,
            scrutinee,
            arms,
        })
    }

    /// Expression `match s { P => value, ... }` (the `match` keyword is already consumed).
    fn parse_match_expr(&mut self, span: Span) -> Result<V2Expr> {
        // Entered before the scrutinee, so `match match match ... x {..} {..}` is bounded too. A
        // match level costs about two expression levels of stack (scrutinee and arm parses), so
        // it counts twice: the depth budget is sized for the default 2 MiB test-thread stack.
        self.enter_nesting(span)?;
        if let Err(e) = self.enter_nesting(span) {
            self.leave_nesting();
            return Err(e);
        }
        let mut arms = Vec::new();
        let mut scrutinee = None;
        let res = (|| {
            scrutinee = Some(self.parse_expr()?);
            let open_span = self.expect(&TokenKind::LBrace, "'{'")?;
            loop {
                if self.eat(&TokenKind::RBrace) {
                    return Ok(());
                }
                if self.peek().kind == TokenKind::Eof {
                    return Err(Error::at(
                        open_span,
                        "unterminated 'match { ... }' expression",
                    ));
                }
                let arm_span = self.span();
                let pattern = self.parse_match_pattern()?;
                self.expect(&TokenKind::FatArrow, "'=>'")?;
                let braced = self.peek().kind == TokenKind::LBrace;
                let value = if braced {
                    self.parse_value_branch()?
                } else if let Some(stmt) = self.parse_bare_exit()? {
                    V2Expr::Block {
                        span: arm_span,
                        body: vec![stmt],
                    }
                } else {
                    self.parse_expr()?
                };
                arms.push(MatchExprArm {
                    span: arm_span,
                    pattern,
                    value,
                });
                // A `{ .. }` arm needs no `,` before the next arm (as in Rust).
                if !self.eat(&TokenKind::Comma) && !braced {
                    self.expect(&TokenKind::RBrace, "',' or '}'")?;
                    return Ok(());
                }
            }
        })();
        self.leave_nesting();
        self.leave_nesting();
        res?;
        let scrutinee = scrutinee.expect("set before the arms parse");
        if arms.is_empty() {
            return Err(Error::at(span, "'match' must have at least one arm"));
        }
        Ok(V2Expr::Match {
            span,
            scrutinee: Box::new(scrutinee),
            arms,
        })
    }

    /// Expression `if c { a } else { b }` (the `if` keyword is already consumed). Like a
    /// `match` level, it counts twice against the nesting budget.
    fn parse_if_expr(&mut self, span: Span) -> Result<V2Expr> {
        self.enter_nesting(span)?;
        if let Err(e) = self.enter_nesting(span) {
            self.leave_nesting();
            return Err(e);
        }
        let res = (|| {
            let cond = self.parse_expr()?;
            let then_value = self.parse_if_expr_branch()?;
            if !self.eat_ident("else") {
                return Err(Error::at(
                    span,
                    "an 'if' expression needs an 'else' branch (every path yields a value)",
                ));
            }
            let else_value = if self.is_ident("if") {
                let elif_span = self.bump().span;
                self.parse_if_expr(elif_span)?
            } else {
                self.parse_if_expr_branch()?
            };
            Ok(V2Expr::If {
                span,
                cond: Box::new(cond),
                then_value: Box::new(then_value),
                else_value: Box::new(else_value),
            })
        })();
        self.leave_nesting();
        self.leave_nesting();
        res
    }

    /// One branch of an `if` expression.
    fn parse_if_expr_branch(&mut self) -> Result<V2Expr> {
        if self.peek().kind != TokenKind::LBrace {
            return Err(Error::at(self.span(), "expected '{'"));
        }
        self.parse_value_branch()
    }

    /// `{ value }`, or a diverging block `{ ..; return x; }` (a `V2Expr::Block`, which lowering
    /// accepts only in a `let` initializer and checks leaves on every path). A block that starts
    /// with a statement keyword is a block; otherwise a lone expression before `}` is a value.
    /// Keywords that can name a binding (`loop`, `animate`, ..) are a value when they alone fill
    /// the braces (`{ loop }`); a statement falls back to a block below.
    fn parse_value_branch(&mut self) -> Result<V2Expr> {
        let span = self.span();
        let (saved_pos, saved_depth, saved_tails, saved_arm_tails) =
            (self.pos, self.depth, self.tails.len(), self.arm_tails.len());
        self.expect(&TokenKind::LBrace, "'{'")?;
        let alone = self.peek_at(1).kind == TokenKind::RBrace;
        let starts_stmt = matches!(
            &self.peek().kind,
            TokenKind::Ident(k) if matches!(k.as_str(), "break" | "continue" | "return")
                || (!alone && matches!(k.as_str(), "let" | "while" | "loop" | "for"))
        ) || matches!(
            self.peek().kind,
            TokenKind::RawBlock(_) | TokenKind::HashBracket | TokenKind::Label(_)
        );
        if !starts_stmt {
            match self.parse_expr() {
                Ok(value) if self.eat(&TokenKind::RBrace) => return Ok(value),
                Ok(_) => {}
                // Not a lone value: a block of statements (`if a { return 1; } return 2;`)
                // may still parse; if it does not, the value's error is the one to show.
                Err(e) => {
                    self.pos = saved_pos;
                    self.depth = saved_depth;
                    self.tails.truncate(saved_tails);
                    self.arm_tails.truncate(saved_arm_tails);
                    return match self.parse_block() {
                        Ok(body) => self.diverging_block(span, body),
                        Err(_) => Err(e),
                    };
                }
            }
        }
        self.pos = saved_pos;
        self.depth = saved_depth;
        self.tails.truncate(saved_tails);
        self.arm_tails.truncate(saved_arm_tails);
        let body = self.parse_block()?;
        self.diverging_block(span, body)
    }

    /// A branch block, which yields no value: one ending in an expression without `;` is
    /// rejected (blocks that compute a value are not supported).
    fn diverging_block(&mut self, span: Span, body: Vec<V2Stmt>) -> Result<V2Expr> {
        if let Some(V2Stmt::Expr { span: tail, .. }) = body.last()
            && self.tails.contains(tail)
        {
            return Err(Error::at(
                *tail,
                "a branch value is one expression ('{ expr }'), not a block of statements ending in a value (a block branch must leave: '{ ..; return x; }')",
            ));
        }
        Ok(V2Expr::Block { span, body })
    }

    /// `panic!()`: the SimAntics error exit (253). The exit carries no message, so arguments
    /// are refused.
    fn parse_panic_macro(&mut self) -> Result<Option<V2Stmt>> {
        if !(self.is_ident("panic") && self.peek_at(1).kind == TokenKind::Bang) {
            return Ok(None);
        }
        let span = self.span();
        self.bump(); // 'panic'
        self.bump(); // '!'
        self.expect(&TokenKind::LParen, "'(' after 'panic!'")?;
        if self.peek().kind != TokenKind::RParen {
            return Err(Error::at(
                self.span(),
                "'panic!()' takes no arguments: the SimAntics error exit (253) carries no message",
            ));
        }
        self.bump(); // ')'
        Ok(Some(V2Stmt::ReturnError { span, panic: true }))
    }

    /// A bare `break`, `continue`, `return`, `panic!()` or `return value` as a `match` arm
    /// (`_ => return false,`), ending before the arm's `,` / `}`.
    fn parse_bare_exit(&mut self) -> Result<Option<V2Stmt>> {
        let span = self.span();
        if let Some(stmt) = self.parse_panic_macro()? {
            return Ok(Some(stmt));
        }
        Ok(Some(if self.eat_ident("break") {
            V2Stmt::Break {
                span,
                label: self.parse_jump_label(),
            }
        } else if self.eat_ident("continue") {
            V2Stmt::Continue {
                span,
                label: self.parse_jump_label(),
            }
        } else if self.eat_ident("return") {
            if matches!(self.peek().kind, TokenKind::Comma | TokenKind::RBrace) {
                V2Stmt::Return {
                    span,
                    value: None,
                    bare_error: false,
                }
            } else {
                let bare_error = self.is_ident("error")
                    && matches!(self.peek_at(1).kind, TokenKind::Comma | TokenKind::RBrace);
                V2Stmt::Return {
                    span,
                    value: Some(self.parse_expr()?),
                    bare_error,
                }
            }
        } else {
            return Ok(None);
        }))
    }

    /// A match pattern, with `A | B | ..` alternatives.
    fn parse_match_pattern(&mut self) -> Result<MatchPattern> {
        let span = self.span();
        let first = self.parse_single_match_pattern()?;
        if self.peek().kind != TokenKind::Pipe {
            return Ok(first);
        }
        let mut alts = vec![first];
        while self.eat(&TokenKind::Pipe) {
            alts.push(self.parse_single_match_pattern()?);
        }
        // Identifiers stay: `match dialog(..)` names its buttons (`Yes | Cancel`).
        if let Some(MatchPattern::Wildcard(s)) =
            alts.iter().find(|a| matches!(a, MatchPattern::Wildcard(_)))
        {
            return Err(Error::at(
                *s,
                "'_' cannot be an alternative of an OR-pattern (it would match everything)",
            ));
        }
        Ok(MatchPattern::Or(span, alts))
    }

    fn parse_single_match_pattern(&mut self) -> Result<MatchPattern> {
        let span = self.span();
        match &self.peek().kind {
            TokenKind::Ident(s) if s == "_" => {
                self.bump();
                Ok(MatchPattern::Wildcard(span))
            }
            TokenKind::Ident(s) => {
                let first = s.clone();
                self.bump();
                if self.peek().kind == TokenKind::ColonColon {
                    let mut segs = vec![first];
                    while self.eat(&TokenKind::ColonColon) {
                        let (seg, _) = self.expect_ident("pattern path segment")?;
                        segs.push(seg);
                    }
                    Ok(MatchPattern::Path(span, segs))
                } else {
                    Ok(MatchPattern::Ident(span, first))
                }
            }
            TokenKind::Int(_) | TokenKind::Minus | TokenKind::Plus => {
                let val = self.expect_i16("match integer pattern")?;
                let inclusive = self.eat(&TokenKind::DotDotEq);
                if !inclusive && !self.eat(&TokenKind::DotDot) {
                    return Ok(MatchPattern::Int(span, val));
                }
                let (hi, hspan) = self.parse_signed_int("range pattern end")?;
                let hi = if inclusive { hi } else { hi - 1 };
                let hi = i16::try_from(hi).map_err(|_| {
                    Error::at(hspan, format!("range pattern end {hi} out of i16 range"))
                })?;
                if hi < val {
                    return Err(Error::at(span, "empty range pattern"));
                }
                Ok(MatchPattern::Range(span, val, hi))
            }
            other => Err(Error::at(
                span,
                format!("expected match pattern, found {other:?}"),
            )),
        }
    }

    fn parse_expr(&mut self) -> Result<V2Expr> {
        self.parse_bin_expr(1)
    }

    /// Parses binary expressions using precedence climbing so deeply parenthesized expressions
    /// do not stack 8 recursive-descent frames per `(` in unoptimized debug builds.
    fn parse_bin_expr(&mut self, min_prec: u8) -> Result<V2Expr> {
        let mut lhs = self.parse_unary_expr()?;
        let mut chain = 0usize;
        let mut max_prec = u8::MAX;
        while let Some((op, prec)) = Self::peek_bin_op(&self.peek().kind) {
            if prec < min_prec || prec > max_prec {
                break;
            }
            let span = self.bump().span;
            if prec != 3 {
                chain += 1;
                if self.depth + chain > MAX_NESTING_DEPTH {
                    return Err(expr_nesting_err(span));
                }
            }
            let rhs = self.parse_bin_expr(prec + 1)?;
            lhs = V2Expr::Binary {
                span,
                lhs: Box::new(lhs),
                op,
                rhs: Box::new(rhs),
            };
            // Comparison operators (precedence 3) are non-associative.
            max_prec = if prec == 3 { 2 } else { prec };
        }
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "flag_test") {
            return Err(Error::at(
                self.span(),
                "the infix 'flag_test' operator was removed: use 'lhs.has_bit(rhs)' instead",
            ));
        }
        Ok(lhs)
    }

    fn peek_bin_op(kind: &TokenKind) -> Option<(V2BinOp, u8)> {
        match kind {
            TokenKind::OrOr => Some((V2BinOp::Or, 1)),
            TokenKind::AndAnd => Some((V2BinOp::And, 2)),
            TokenKind::EqEq => Some((V2BinOp::Eq, 3)),
            TokenKind::BangEq => Some((V2BinOp::Ne, 3)),
            TokenKind::Lt => Some((V2BinOp::Lt, 3)),
            TokenKind::LtEq => Some((V2BinOp::Le, 3)),
            TokenKind::Gt => Some((V2BinOp::Gt, 3)),
            TokenKind::GtEq => Some((V2BinOp::Ge, 3)),
            TokenKind::Pipe => Some((V2BinOp::BitOr, 4)),
            TokenKind::Caret => Some((V2BinOp::BitXor, 5)),
            TokenKind::Amp => Some((V2BinOp::BitAnd, 6)),
            TokenKind::Plus => Some((V2BinOp::Add, 7)),
            TokenKind::Minus => Some((V2BinOp::Sub, 7)),
            TokenKind::Star => Some((V2BinOp::Mul, 8)),
            TokenKind::Slash => Some((V2BinOp::Div, 8)),
            TokenKind::Percent => Some((V2BinOp::Mod, 8)),
            _ => None,
        }
    }

    /// A prefix-unary expression followed by any number of `as i16` casts. As in Rust, `as`
    /// binds looser than the prefix operators (`-x as i16` is `(-x) as i16`) and tighter than
    /// every binary operator.
    fn parse_unary_expr(&mut self) -> Result<V2Expr> {
        let mut expr = self.parse_prefix_expr()?;
        // Each cast nests the expression one level deeper, so it counts toward the limit.
        let mut casts = 0;
        while matches!(&self.peek().kind, TokenKind::Ident(s) if s == "as") {
            let span = self.span();
            self.bump();
            self.enter_nesting(span)?;
            casts += 1;
            if !self.eat_ident("i16") {
                return Err(Error::at(
                    self.span(),
                    "expected 'i16' after 'as' (only 'as i16' casts are supported; use 'T::from_raw(..)' to build an enum or bitflags value)",
                ));
            }
            // `x as i16 as i16` is `x as i16`: a chain adds one node, however long.
            if !matches!(
                expr,
                V2Expr::Unary {
                    op: V2UnaryOp::AsI16,
                    ..
                }
            ) {
                expr = V2Expr::Unary {
                    span,
                    op: V2UnaryOp::AsI16,
                    inner: Box::new(expr),
                };
            }
        }
        for _ in 0..casts {
            self.leave_nesting();
        }
        Ok(expr)
    }

    fn parse_prefix_expr(&mut self) -> Result<V2Expr> {
        let span = self.span();
        match self.peek().kind {
            TokenKind::Bang => {
                self.bump();
                self.enter_nesting(span)?;
                let inner = self.parse_prefix_expr();
                self.leave_nesting();
                Ok(V2Expr::Unary {
                    span,
                    op: V2UnaryOp::Not,
                    inner: Box::new(inner?),
                })
            }
            TokenKind::Minus => {
                self.bump();
                self.enter_nesting(span)?;
                let inner = self.parse_prefix_expr();
                self.leave_nesting();
                Ok(V2Expr::Unary {
                    span,
                    op: V2UnaryOp::Neg,
                    inner: Box::new(inner?),
                })
            }
            TokenKind::Star => {
                self.bump();
                self.enter_nesting(span)?;
                let inner = self.parse_prefix_expr();
                self.leave_nesting();
                Ok(V2Expr::Deref {
                    span,
                    inner: Box::new(inner?),
                })
            }
            TokenKind::Amp => {
                self.bump();
                if !self.eat_ident("mut") {
                    return Err(Error::at(
                        span,
                        "expected '&mut <place>' for mutable reference argument",
                    ));
                }
                self.enter_nesting(span)?;
                let inner = self.parse_prefix_expr();
                self.leave_nesting();
                Ok(V2Expr::MutRef {
                    span,
                    inner: Box::new(inner?),
                })
            }
            _ => self.parse_postfix_expr(),
        }
    }

    fn parse_turbofish_type_args(&mut self) -> Result<Vec<V2Type>> {
        self.expect(&TokenKind::ColonColon, "'::'")?;
        self.expect(&TokenKind::Lt, "'<'")?;
        let mut types = Vec::new();
        while !self.eat(&TokenKind::Gt) {
            types.push(self.parse_type()?);
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::Gt, "'>'")?;
                break;
            }
        }
        if types.is_empty() {
            return Err(Error::at(
                self.span(),
                "turbofish '::<...>' requires at least one type argument",
            ));
        }
        Ok(types)
    }

    fn parse_postfix_expr(&mut self) -> Result<V2Expr> {
        let mut expr = self.parse_primary_expr()?;
        let mut chain = 0usize;
        loop {
            match self.peek().kind {
                TokenKind::Dot => {
                    let span = self.bump().span;
                    chain += 1;
                    if self.depth + chain > MAX_NESTING_DEPTH {
                        return Err(Error::at(
                            span,
                            format!(
                                "expression nesting depth exceeds limit of {MAX_NESTING_DEPTH}"
                            ),
                        ));
                    }
                    let (field, _) = self.expect_ident("field or method name")?;
                    if self.peek().kind == TokenKind::ColonColon
                        && self.peek_at(1).kind == TokenKind::Lt
                    {
                        if field == "has_bit" {
                            return Err(Error::at(
                                span,
                                "'.has_bit(bit)' does not take type arguments",
                            ));
                        }
                        let type_args = self.parse_turbofish_type_args()?;
                        let args = if FLAG_LIST_METHODS.contains(&field.as_str()) {
                            self.parse_flag_list_args(&field)?
                        } else {
                            self.parse_call_args()?
                        };
                        expr = V2Expr::MethodCall {
                            span,
                            receiver: Box::new(expr),
                            method: field,
                            type_args,
                            args,
                        };
                    } else if self.peek().kind == TokenKind::LParen {
                        let args = if FLAG_LIST_METHODS.contains(&field.as_str()) {
                            self.parse_flag_list_args(&field)?
                        } else {
                            self.parse_call_args()?
                        };
                        if field == "has_bit" {
                            let [arg] = args.as_slice() else {
                                return Err(Error::at(
                                    span,
                                    "'.has_bit(bit)' takes exactly 1 positional argument",
                                ));
                            };
                            expr = V2Expr::Binary {
                                span,
                                lhs: Box::new(expr),
                                op: V2BinOp::FlagTest,
                                rhs: Box::new(arg.value.clone()),
                            };
                        } else {
                            expr = V2Expr::MethodCall {
                                span,
                                receiver: Box::new(expr),
                                method: field,
                                type_args: Vec::new(),
                                args,
                            };
                        }
                    } else if matches!(&expr, V2Expr::Ident(_, w) if w == "world") {
                        // `world.hour` is the engine global it names: `global[0]`.
                        let Some(index) = world_global(&field) else {
                            return Err(unknown_world_global_err(span, &field));
                        };
                        expr = V2Expr::Index {
                            span,
                            base: Box::new(V2Expr::Ident(span, "global".to_owned())),
                            index: Box::new(V2Expr::Int(span, i64::from(index))),
                        };
                    } else {
                        expr = V2Expr::Field {
                            span,
                            base: Box::new(expr),
                            field,
                        };
                    }
                }
                TokenKind::ColonColon if self.peek_at(1).kind == TokenKind::Lt => {
                    let span = self.span();
                    chain += 1;
                    if self.depth + chain > MAX_NESTING_DEPTH {
                        return Err(Error::at(
                            span,
                            format!(
                                "expression nesting depth exceeds limit of {MAX_NESTING_DEPTH}"
                            ),
                        ));
                    }
                    let type_args = self.parse_turbofish_type_args()?;
                    let args = self.parse_call_args()?;
                    expr = V2Expr::Call {
                        span,
                        callee: Box::new(expr),
                        type_args,
                        args,
                    };
                }
                TokenKind::LBracket => {
                    let span = self.bump().span;
                    chain += 1;
                    if self.depth + chain > MAX_NESTING_DEPTH {
                        return Err(Error::at(
                            span,
                            format!(
                                "expression nesting depth exceeds limit of {MAX_NESTING_DEPTH}"
                            ),
                        ));
                    }
                    self.enter_nesting(span)?;
                    let index = self.parse_expr();
                    self.leave_nesting();
                    let index = index?;
                    self.expect(&TokenKind::RBracket, "']'")?;
                    expr = V2Expr::Index {
                        span,
                        base: Box::new(expr),
                        index: Box::new(index),
                    };
                }
                TokenKind::Question => {
                    let span = self.bump().span;
                    chain += 1;
                    if self.depth + chain > MAX_NESTING_DEPTH {
                        return Err(Error::at(
                            span,
                            format!(
                                "expression nesting depth exceeds limit of {MAX_NESTING_DEPTH}"
                            ),
                        ));
                    }
                    expr = V2Expr::Try {
                        span,
                        inner: Box::new(expr),
                    };
                }
                TokenKind::LParen => {
                    let span = self.span();
                    chain += 1;
                    if self.depth + chain > MAX_NESTING_DEPTH {
                        return Err(Error::at(
                            span,
                            format!(
                                "expression nesting depth exceeds limit of {MAX_NESTING_DEPTH}"
                            ),
                        ));
                    }
                    let args = self.parse_call_args()?;
                    expr = V2Expr::Call {
                        span,
                        callee: Box::new(expr),
                        type_args: Vec::new(),
                        args,
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    /// Parses the `([A, B, ..])` argument of a bitflags list method (`set_all`, `clear_all`,
    /// `contains_all`, `contains_any`). The list is a parse-level form: each element becomes a
    /// positional argument of the method call, and `[..]` is accepted nowhere else.
    fn parse_flag_list_args(&mut self, method: &str) -> Result<Vec<CallArg>> {
        let open_span = self.expect(&TokenKind::LParen, "'('")?;
        if self.peek().kind != TokenKind::LBracket {
            return Err(Error::at(
                self.span(),
                format!("'.{method}(...)' takes a bracketed list of flags: '.{method}([A, B])'"),
            ));
        }
        self.bump(); // '['
        self.enter_nesting(open_span)?;
        let mut args = Vec::new();
        let res = loop {
            if self.eat(&TokenKind::RBracket) {
                break Ok(());
            }
            let aspan = self.span();
            // The list folds into a union nested one level per flag, so it shares the
            // nesting limit a written-out union has.
            if args.len() == MAX_NESTING_DEPTH {
                break Err(Error::at(
                    aspan,
                    format!("'.{method}([..])' lists more than {MAX_NESTING_DEPTH} flags"),
                ));
            }
            match self.parse_expr() {
                Ok(value) => args.push(CallArg { span: aspan, value }),
                Err(e) => break Err(e),
            }
            if !self.eat(&TokenKind::Comma) {
                break self.expect(&TokenKind::RBracket, "']'").map(|_| ());
            }
        };
        self.leave_nesting();
        res?;
        if self.peek().kind != TokenKind::RParen {
            return Err(Error::at(
                self.span(),
                format!("'.{method}(...)' takes exactly one argument: the list of flags"),
            ));
        }
        self.bump(); // ')'
        Ok(args)
    }

    fn parse_call_args(&mut self) -> Result<Vec<CallArg>> {
        let open_span = self.expect(&TokenKind::LParen, "'('")?;
        self.enter_nesting(open_span)?;
        let mut args = Vec::new();
        let res = loop {
            if self.eat(&TokenKind::RParen) {
                break Ok(args);
            }
            let aspan = self.span();
            let parsed = if matches!(&self.peek().kind, TokenKind::Ident(_))
                && self.peek_at(1).kind == TokenKind::Colon
            {
                let name = match &self.peek().kind {
                    TokenKind::Ident(n) => n.clone(),
                    _ => unreachable!(),
                };
                Err(Error::at(
                    aspan,
                    format!(
                        "named call argument '{name}: ...' is not supported in .antics v2; use positional arguments or a builder method"
                    ),
                ))
            } else if self.peek().kind == TokenKind::LBracket {
                let bspan = self.bump().span;
                self.enter_nesting(bspan)?;
                let arr = self.parse_array_expr(bspan);
                self.leave_nesting();
                arr
            } else if self.eat(&TokenKind::Pipe) {
                (|| -> Result<V2Expr> {
                    let (param, _) = self.expect_binding_ident("closure parameter name")?;
                    self.expect(&TokenKind::Pipe, "'|'")?;
                    let body = self.parse_block()?;
                    Ok(V2Expr::Closure {
                        span: aspan,
                        param,
                        body,
                    })
                })()
            } else {
                self.parse_expr()
            };
            match parsed {
                Ok(value) => args.push(CallArg { span: aspan, value }),
                Err(e) => break Err(e),
            }
            if !self.eat(&TokenKind::Comma) {
                if let Err(e) = self.expect(&TokenKind::RParen, "')'") {
                    break Err(e);
                }
                break Ok(args);
            }
        };
        self.leave_nesting();
        res
    }

    fn parse_primary_expr(&mut self) -> Result<V2Expr> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Int(v) => {
                self.bump();
                Ok(V2Expr::Int(tok.span, v))
            }
            TokenKind::Str(s) => {
                self.bump();
                Ok(V2Expr::Str(tok.span, s))
            }
            TokenKind::Ident(s) => {
                self.bump();
                match s.as_str() {
                    "true" => Ok(V2Expr::Bool(tok.span, true)),
                    "false" => Ok(V2Expr::Bool(tok.span, false)),
                    "_" => Err(Error::at(
                        tok.span,
                        "'_' is not a value: it only discards one ('let _ = expr;')",
                    )),
                    "panic" if self.peek().kind == TokenKind::Bang => Err(Error::at(
                        tok.span,
                        "'panic!()' is not a value: it is a statement ('panic!();') or a diverging branch ('else { panic!() }', '_ => panic!(),')",
                    )),
                    "match" => self.parse_match_expr(tok.span),
                    "if" => self.parse_if_expr(tok.span),
                    _ => {
                        if self.peek().kind == TokenKind::ColonColon
                            && self.peek_at(1).kind != TokenKind::Lt
                        {
                            let mut segs = vec![s];
                            while self.peek().kind == TokenKind::ColonColon
                                && self.peek_at(1).kind != TokenKind::Lt
                            {
                                self.bump();
                                let (seg, _) = self.expect_ident("path segment")?;
                                segs.push(seg);
                            }
                            Ok(V2Expr::Path(tok.span, segs))
                        } else {
                            Ok(V2Expr::Ident(tok.span, s))
                        }
                    }
                }
            }
            TokenKind::LParen => {
                self.bump();
                self.enter_nesting(tok.span)?;
                let res = self.parse_paren_or_tuple_expr(tok.span);
                self.leave_nesting();
                res
            }
            other => Err(Error::at(
                tok.span,
                format!("expected expression, found {other:?}"),
            )),
        }
    }

    fn parse_paren_or_tuple_expr(&mut self, span: Span) -> Result<V2Expr> {
        let first = self.parse_expr()?;
        if self.eat(&TokenKind::Comma) {
            let mut elems = vec![first];
            while !self.eat(&TokenKind::RParen) {
                elems.push(self.parse_expr()?);
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RParen, "')'")?;
                    break;
                }
            }
            Ok(V2Expr::Tuple(span, elems))
        } else {
            self.expect(&TokenKind::RParen, "')'")?;
            Ok(first)
        }
    }

    fn parse_array_expr(&mut self, span: Span) -> Result<V2Expr> {
        let mut elems = Vec::new();
        while !self.eat(&TokenKind::RBracket) {
            elems.push(self.parse_expr()?);
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBracket, "']'")?;
                break;
            }
        }
        Ok(V2Expr::Array(span, elems))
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
pub(crate) fn snake_case_ident(label: &str) -> String {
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
const REMOVED_REPEAT: &str = "the 'repeat' keyword was removed: use 'for _ in 0..N { ... }' (or 'for _ in 0..N cancel_on_abort { ... }') instead";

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
    match name {
        "bench" => Ok(FurnitureShape::Bench),
        "cot" | "bed" => Ok(FurnitureShape::Cot),
        "basin" => Ok(FurnitureShape::Basin),
        "toilet" => Ok(FurnitureShape::Toilet),
        "sofa" | "couch" => Ok(FurnitureShape::Sofa),
        "television" | "tv" => Ok(FurnitureShape::Television),
        "bookshelf" | "bookcase" => Ok(FurnitureShape::Bookshelf),
        "table" => Ok(FurnitureShape::Table),
        "chair" => Ok(FurnitureShape::Chair),
        "floor_lamp" | "lamp" => Ok(FurnitureShape::FloorLamp),
        "trash_can" | "trash" => Ok(FurnitureShape::TrashCan),
        "front_door" | "door" => Ok(FurnitureShape::FrontDoor),
        "mailbox" => Ok(FurnitureShape::Mailbox),
        "double_bed" => Ok(FurnitureShape::DoubleBed),
        "double_bed_left" => Ok(FurnitureShape::DoubleBedLeft),
        "double_bed_right" => Ok(FurnitureShape::DoubleBedRight),
        "fridge" => Ok(FurnitureShape::Fridge),
        "counter" => Ok(FurnitureShape::Counter),
        "stove" => Ok(FurnitureShape::Stove),
        "meal_plate" | "plate" => Ok(FurnitureShape::MealPlate),
        "wall_phone" | "phone" => Ok(FurnitureShape::WallPhone),
        "shower" => Ok(FurnitureShape::Shower),
        "box" => Ok(FurnitureShape::Box),
        other => Err(Error::at(span, format!("unknown sprite shape '{other}'"))),
    }
}

pub(crate) fn parse_sound_preset(name: &str, span: Span) -> Result<SoundPreset> {
    match name {
        "ui_click" => Ok(SoundPreset::UiClick),
        "chime" => Ok(SoundPreset::Chime),
        "wood_creak" => Ok(SoundPreset::WoodCreak),
        "water_flush" => Ok(SoundPreset::WaterFlush),
        "soft_thud" => Ok(SoundPreset::SoftThud),
        "phone_ring" => Ok(SoundPreset::PhoneRing),
        "phone_dial" => Ok(SoundPreset::PhoneDial),
        "sizzle" => Ok(SoundPreset::Sizzle),
        "shower_spray" => Ok(SoundPreset::ShowerSpray),
        "wrench_clank" => Ok(SoundPreset::WrenchClank),
        other => Err(Error::at(span, format!("unknown sound preset '{other}'"))),
    }
}

/// A binding arm's value: a tuple yields one operand per name.
fn values_arm(span: Span, value: V2Expr) -> Arm {
    match value {
        V2Expr::Tuple(_, items) => Arm::Values(span, items),
        v => Arm::Values(span, vec![v]),
    }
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
