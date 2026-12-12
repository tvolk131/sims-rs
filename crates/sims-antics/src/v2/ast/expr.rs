//! Expressions (`V2Expr`) and the name helpers: struct and object-type names, object constants, reserved names and plain random ranges.

use super::*;

/// Expressions in `.antics` v2.
#[derive(Debug, Clone, PartialEq)]
pub enum V2Expr {
    Int(Span, i64),
    Bool(Span, bool),
    Str(Span, String),
    Ident(Span, String),
    /// Qualified path like `module::helper` or `Motive::Energy`.
    Path(Span, Vec<String>),
    /// Parenthesized tuple like `("Order Groceries", "Chat", "Info")`.
    Tuple(Span, Vec<V2Expr>),
    /// Bracketed list like `[a, b, c]` (used in `args: [...]` on temp-taking builtins).
    Array(Span, Vec<V2Expr>),
    Field {
        span: Span,
        base: Box<V2Expr>,
        field: String,
    },
    Index {
        span: Span,
        base: Box<V2Expr>,
        index: Box<V2Expr>,
    },
    Deref {
        span: Span,
        inner: Box<V2Expr>,
    },
    MutRef {
        span: Span,
        inner: Box<V2Expr>,
    },
    Unary {
        span: Span,
        op: V2UnaryOp,
        inner: Box<V2Expr>,
    },
    Binary {
        span: Span,
        lhs: Box<V2Expr>,
        op: V2BinOp,
        rhs: Box<V2Expr>,
    },
    Call {
        span: Span,
        callee: Box<V2Expr>,
        type_args: Vec<V2Type>,
        args: Vec<CallArg>,
    },
    MethodCall {
        span: Span,
        receiver: Box<V2Expr>,
        method: String,
        type_args: Vec<V2Type>,
        args: Vec<CallArg>,
    },
    /// Expression whose raw register accesses are explicitly acknowledged.
    Unsafe {
        span: Span,
        inner: Box<V2Expr>,
    },
    /// Postfix `expr?`: exits through `return error;` when `expr` is false / fails.
    Try {
        span: Span,
        inner: Box<V2Expr>,
        /// Written as the statement `assert!(inner);` on a call, which is `inner?;`: only
        /// diagnostics read it. (`assert!` on any other condition parses as `if cond {} else
        /// { panic!() }`, and `assert!(false);` as [`V2Stmt::ReturnError`].)
        assert: bool,
    },
    /// Expression `match`: every arm yields a value, and the arms are exhaustive.
    Match {
        span: Span,
        scrutinee: Box<V2Expr>,
        arms: Vec<MatchExprArm>,
    },
    /// Expression `if c { a } else { b }` (`else if` nests another `If` as `else_value`).
    If {
        span: Span,
        cond: Box<V2Expr>,
        then_value: Box<V2Expr>,
        else_value: Box<V2Expr>,
    },
    /// A diverging branch of an `if` / `match` expression: `{ ..; return false; }`, or a
    /// bare `return` / `break` / `continue` arm. It yields no value: every path through it
    /// leaves (checked when it is lowered). The parser makes one only as such a branch.
    Block {
        span: Span,
        body: Vec<V2Stmt>,
    },
    /// A closure `|param| { ... }`: an iterator combinator's test.
    Closure {
        span: Span,
        param: String,
        body: Vec<V2Stmt>,
    },
}

/// The column the compile parse gives the `param` of a `param[N]` inside `unsafe { }` (no
/// token starts at column 0): the parse erases an unsafe expression's wrapper, and lowering
/// still tells an argument word named by number inside `unsafe { }`, which it accepts, from
/// one outside.
pub(crate) const UNSAFE_PARAM_COLUMN: usize = 0;

impl V2Expr {
    pub(crate) fn without_unsafe(&self) -> &Self {
        let mut expr = self;
        while let Self::Unsafe { inner, .. } = expr {
            expr = inner;
        }
        expr
    }

    #[must_use]
    pub fn span(&self) -> Span {
        match self {
            Self::Int(s, _)
            | Self::Bool(s, _)
            | Self::Str(s, _)
            | Self::Ident(s, _)
            | Self::Path(s, _)
            | Self::Tuple(s, _)
            | Self::Array(s, _)
            | Self::Field { span: s, .. }
            | Self::Index { span: s, .. }
            | Self::Deref { span: s, .. }
            | Self::MutRef { span: s, .. }
            | Self::Unary { span: s, .. }
            | Self::Binary { span: s, .. }
            | Self::Call { span: s, .. }
            | Self::MethodCall { span: s, .. }
            | Self::Unsafe { span: s, .. }
            | Self::Try { span: s, .. }
            | Self::Match { span: s, .. }
            | Self::If { span: s, .. }
            | Self::Block { span: s, .. }
            | Self::Closure { span: s, .. } => *s,
        }
    }
}

/// Converts a display name (e.g. `"Open Frost Fridge"`) into its PascalCase type identifier
/// (`"OpenFrostFridge"`).
#[must_use]
/// The v3.0 struct name of an object named `name` (its [`object_type_ident`], or `Object..`
/// where that starts with a digit or is a reserved type name).
pub fn struct_name(name: &str) -> String {
    let ident = object_type_ident(name);
    if ident.starts_with(|c: char| c.is_ascii_digit()) || is_reserved_type_name(&ident) {
        format!("Object{ident}")
    } else {
        ident
    }
}

pub fn object_type_ident(name: &str) -> String {
    let mut out = String::new();
    let mut cap = true;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if cap {
                out.push(ch.to_ascii_uppercase());
                cap = false;
            } else {
                out.push(ch);
            }
        } else {
            cap = true;
        }
    }
    if out.is_empty() {
        "Object".to_owned()
    } else {
        out
    }
}

/// v3.0 `impl Object for` consts.
/// The catalog metadata an `impl Object for` block holds, by associated const, with the
/// type it is written with and the v2 meta field it is.
pub(crate) const OBJECT_CONSTS: &[(&str, &str, &str)] = &[
    ("NAME", "&str", ""),
    ("GUID", "u32", "guid"),
    ("PRICE", "u16", "price"),
    ("DESCRIPTION", "&str", "description"),
    ("CATEGORY", "Category", "category"),
    ("OBJECT_TYPE", "u16", "object_type"),
    ("OBJD_ID", "u16", "objd_id"),
    ("TTAB_ID", "u16", "ttab_id"),
    ("SLOT_ID", "u16", "slot_id"),
    ("CTSS_ID", "u16", "ctss_id"),
    ("DGRP_ID", "u16", "dgrp_id"),
    ("SPR2_ID", "u16", "spr2_id"),
    ("PALT_ID", "u16", "palt_id"),
    ("MASTER_ID", "u16", "master_id"),
    ("INTERACTION_GROUP", "i16", "interaction_group"),
    ("DATA_58", "i16", "data_58"),
    ("ATTRIBUTES", "u16", "attributes"),
    ("SPRITE", "Sprite", "sprite"),
    ("GRAPHICS", "&[Sprite]", "graphics"),
    ("TILES", "&[Tile]", "tiles"),
    ("SEMI_GLOBAL", "&str", "semi_global"),
    ("VARIANTS", "&[Variant]", ""),
    ("SOUNDS", "&[Sound]", ""),
];

/// The catalog categories by `Category::` variant.
pub(crate) const CATEGORIES: &[(&str, u16)] = &[
    ("Seating", 1),
    ("Surfaces", 2),
    ("Appliances", 4),
    ("Electronics", 8),
    ("Plumbing", 16),
    ("Decorative", 32),
    ("Misc", 64),
    ("Lighting", 128),
];

/// The reserved type names `std::flags` declares (the prelude types every module sees).
#[must_use]
pub fn is_std_prelude_type_name(name: &str) -> bool {
    matches!(name, "Height" | "Placement")
}

/// Returns `true` if `name` is a built-in/reserved type name that user `enum`, `bitflags`,
/// `object` type identifiers, and `use ... as <Alias>` bindings may not shadow.
#[must_use]
pub fn is_reserved_type_name(name: &str) -> bool {
    matches!(
        name,
        "i16"
            | "bool"
            | "Object"
            | "ObjectId"
            | "Sim"
            | "Motive"
            | "Skill"
            | "Sound"
            | "Slot"
            | "Guid"
            | "Height"
            | "Placement"
            | "Self"
    )
}

/// Whether `range` is a range `place = random(n);` draws straight into `place` with: a literal (or its negation), a constant or
/// enum path, a local, a parameter, `temp[N]` / `param[N]` / `bcon[N]`, a word of `self` /
/// `me` / `stack_obj`, or an attribute `me.attr[N]` / `stack_obj.attr[N]`, optionally
/// `as i16`. `shadowed(name)` says a local binding hides `self`, `me` or `stack_obj`. Such a
/// range is one operand word: no scratch, no cursor setup, never a global (a global 34 range
/// would turn the draw onto itself), so `place = random(n);` is exactly the statement
/// `random(&mut place, n);`.
pub fn is_plain_random_range(range: &V2Expr, shadowed: &dyn Fn(&str) -> bool) -> bool {
    let object = |e: &V2Expr| {
        matches!(e, V2Expr::Ident(_, b)
            if matches!(b.as_str(), "self" | "me" | "stack_obj") && !shadowed(b))
    };
    match range.without_unsafe() {
        V2Expr::Int(..) | V2Expr::Ident(..) | V2Expr::Path(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => matches!(inner.as_ref(), V2Expr::Int(..)),
        V2Expr::Unary {
            op: V2UnaryOp::AsI16,
            inner,
            ..
        } => is_plain_random_range(inner, shadowed),
        V2Expr::Field { base, .. } => object(base),
        V2Expr::Index { base, index, .. } => {
            matches!(index.as_ref(), V2Expr::Int(..))
                && match base.as_ref() {
                    V2Expr::Ident(_, b) => {
                        matches!(b.as_str(), "temp" | "param" | "bcon") && !shadowed(b)
                    }
                    V2Expr::Field { base, field, .. } => field == "attr" && object(base),
                    _ => false,
                }
        }
        _ => false,
    }
}

/// Whether the plain range `range` ([`is_plain_random_range`]) reads the binding `name`, as
/// itself or as the base of a field or index (`me.attr[0]` reads `me`).
pub(crate) fn plain_random_range_reads(range: &V2Expr, name: &str) -> bool {
    match range {
        V2Expr::Ident(_, n) => n == name,
        V2Expr::Unary { inner, .. } | V2Expr::Unsafe { inner, .. } => {
            plain_random_range_reads(inner, name)
        }
        // `me.attr[0]`, `temp[1]`: the base names a binding too.
        V2Expr::Field { base, .. } => plain_random_range_reads(base, name),
        V2Expr::Index { base, index, .. } => {
            plain_random_range_reads(base, name) || plain_random_range_reads(index, name)
        }
        _ => false,
    }
}
