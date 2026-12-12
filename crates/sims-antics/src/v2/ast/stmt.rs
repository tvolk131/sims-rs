//! Statements: assignment and binary operators, let-chain labels, `V2Stmt` and its guard, match and loop forms.

use super::*;

/// Assignment operators in `.antics` v2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum V2AssignOp {
    Set,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    BitAnd,
    BitOr,
    BitXor,
    FlagSet,
    FlagClear,
}

/// Binary operators in `.antics` v2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum V2BinOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    FlagTest,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    BitAnd,
    BitOr,
    BitXor,
}

/// Bitflags methods that take a bracketed list of flags (`flags.set_all([A, B])`). The parser
/// turns the list into the method call's positional arguments, one per element.
pub const FLAG_LIST_METHODS: &[&str] = &["set_all", "clear_all", "contains_all", "contains_any"];

/// The start of the label of the block a Rust 2024 `let` chain with an `else` is spelled
/// with (`if l1 && let Some(v) = f() { .. } else { .. }`, see `parser::branches`): it starts
/// with a digit, so no label a source writes (`'name`) is one.
pub const LET_CHAIN_LABEL_PREFIX: &str = "0let_chain";

/// The label of the block spelling the `let` chain of the `if` at `span`.
#[must_use]
pub fn let_chain_label(span: Span) -> String {
    format!("{LET_CHAIN_LABEL_PREFIX}_{}_{}", span.line, span.column)
}

/// Whether `label` names the block of a `let` chain ([`let_chain_label`]).
#[must_use]
pub fn is_let_chain_label(label: &str) -> bool {
    label.starts_with(LET_CHAIN_LABEL_PREFIX)
}

/// Unary operators in `.antics` v2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum V2UnaryOp {
    Not,
    Neg,
    /// Postfix `expr as i16`: the operand's raw word, typed `i16` (no `.air` nodes).
    AsI16,
}

/// Statements inside v2 function / interaction / lifecycle bodies.
#[derive(Debug, Clone, PartialEq)]
pub enum V2Stmt {
    Let {
        span: Span,
        name: String,
        /// The names of a multi-return pattern, including `_` discards. When present,
        /// the single binding fields do not apply.
        tuple: Option<Vec<String>>,
        ty: Option<V2Type>,
        init: V2Expr,
        /// `#[slot(N)] let ..`: the frame word (`local[N]`) the variable lives in.
        slot: Option<u8>,
        /// `#[temp(N)] let ..`: the variable names `temp[N]` itself for the rest of its block
        /// (`temp_bindings` rewrites it to the register before lowering).
        temp: Option<u8>,
        /// `let mut ..`: the body may write the binding after it holds a value (assign it,
        /// compound-assign it, pass it as `&mut`, or call a flag method that writes it), as
        /// Rust asks (`analysis::mutability`). A cursor handle (`let mut o: Object = E;`) may
        /// then be assigned (`o = E;`) or stepped (`SetToNext::..step(&mut o)`)
        /// (`v2::cursor`). The compiler gives a binding the same frame word either way.
        is_mut: bool,
    },
    LetSome {
        span: Span,
        name: String,
        /// The names of a multi-return pattern, including `_` discards. When present,
        /// the single binding fields do not apply.
        tuple: Option<Vec<String>>,
        ty: Option<V2Type>,
        init: V2Expr,
        else_body: Vec<V2Stmt>,
    },
    /// `if let Some(name [: T]) = f(..) { then_body } [else { else_body }]`: `f` is a
    /// `#[ret(temp = N)] -> Option<T>` tree; `name` holds its value in `then_body` only. An
    /// `else if` chain is one nested `If` / `IfLetSome` in `else_body`, as for `If`.
    IfLetSome {
        span: Span,
        name: String,
        /// The names of a multi-return pattern, including `_` discards. When present,
        /// the single binding fields do not apply.
        tuple: Option<Vec<String>>,
        ty: Option<V2Type>,
        init: V2Expr,
        then_body: Vec<V2Stmt>,
        else_body: Vec<V2Stmt>,
    },
    Assign {
        span: Span,
        target: V2Expr,
        op: V2AssignOp,
        value: V2Expr,
        /// `#[pad4(0xNN)]`: the assignment's Expression node keeps operand byte 4 (`0xNN`),
        /// which no primitive reads. Lowered as `.air` `expr(a := b) pad 0xNN;`.
        pad4: Option<u8>,
    },
    /// A value with drop glue (a `MutexGuard` from `try_lock`, or a `ScopeGuard` from
    /// `on_drop`) and its lexical scope `body`. The glue runs on every exit from `body`, last
    /// guard first (`v2::lower::scope`). For a `let` form the parser nests the statements that
    /// follow it in its block into `body`; for `if let Some(g) = place.try_lock() { .. }`,
    /// `body` is the `if`'s block. A guard is no value: its name appears only in
    /// [`V2Stmt::Release`], so it never leaves its scope.
    Guard {
        span: Span,
        /// The guard's binding (`_g`, `g`): no other statement in `body` may bind it again.
        name: String,
        init: GuardInit,
        body: Vec<V2Stmt>,
    },
    /// `drop(g);` (or `g.defuse();` when `defuse`) on the guard `g` of an enclosing
    /// [`V2Stmt::Guard`]: `drop` runs the glue now, `defuse` forgets it (a `ScopeGuard`
    /// only). Either consumes the guard, so its scope's exits skip the glue.
    Release {
        span: Span,
        name: String,
        defuse: bool,
        /// Written in a block nested inside the guard's scope (an `if` arm, a loop, a block)
        /// rather than at its top level: the statements after it in its block must leave the
        /// tree, so no path where the guard is consumed joins one where it is not.
        nested: bool,
        /// The guard is a `MutexGuard`: its glue only stores 0 to the mutex word.
        mutex: bool,
    },
    While {
        span: Span,
        cond: V2Expr,
        cancel_on_abort: bool,
        body: Vec<V2Stmt>,
        /// `'label: while ..` / `'label: loop ..`.
        label: Option<String>,
    },
    ForEach {
        span: Span,
        binding: String,
        iter: ForEachIter,
        /// `for _ in 0..n cancel_on_abort { ... }` / `for i in a..b cancel_on_abort { ... }`.
        cancel_on_abort: bool,
        body: Vec<V2Stmt>,
        /// Runs on iterator exhaustion, outside the scope of the loop binding.
        else_body: Option<Vec<V2Stmt>>,
        /// `'label: for ..`.
        label: Option<String>,
    },
    /// `'label: { .. }`: a block that `break 'label;` inside leaves (it emits no node), or
    /// `unsafe { .. }` (`is_unsafe`, with an empty `label` no jump can name): the quarantine
    /// for raw register and frame access (`temp[N]`, `local[N]`, `param[N]`, `stack_obj`,
    /// `.person[N]`, `.data[N]`). It emits no node: its statements lower as they do unwrapped,
    /// and the shape checks that pick a lowering look through it. The lift keeps each
    /// quarantine only where the object builds the same bytes.
    Block {
        span: Span,
        label: String,
        body: Vec<V2Stmt>,
        is_unsafe: bool,
    },
    If {
        span: Span,
        cond: V2Expr,
        then_body: Vec<V2Stmt>,
        else_body: Vec<V2Stmt>,
    },
    Match {
        span: Span,
        scrutinee: V2Expr,
        arms: Vec<MatchArm>,
    },
    /// `break;`, or `break 'label;` to leave the loop or block carrying that label.
    Break {
        span: Span,
        label: Option<String>,
    },
    /// `continue;`, or `continue 'label;` to start the next pass of that loop.
    Continue {
        span: Span,
        label: Option<String>,
    },
    Return {
        span: Span,
        value: Option<V2Expr>,
        /// Written exactly `return error;` (or the bare `match` arm `=> return error`): the
        /// spelling that was the error exit before v2.2. It returns a binding named `error`,
        /// and is refused without one. `return (error);` and a tail `error` are ordinary
        /// returns, which also read a `const error`.
        bare_error: bool,
    },
    /// Exits the whole BHAV through the SimAntics error exit (253): a written `panic!()` or
    /// `assert!(false)`, or the false edge of `cond?;` / `assert!(cond);`. (`return error;`
    /// is an ordinary `return` of a value named `error`.)
    ReturnError {
        span: Span,
        /// What the source wrote: the exit is the same, the diagnostics name it.
        via: ErrorExit,
    },
    Expr {
        span: Span,
        expr: V2Expr,
    },
    RawAir {
        span: Span,
        code: RawCode,
    },
    /// `let name: Type;` — declares a local without initializing it.
    LetUninit {
        span: Span,
        name: String,
        ty: V2Type,
        /// `#[slot(N)] let ..`: the frame word (`local[N]`) the variable lives in.
        slot: Option<u8>,
        /// `#[param(N)] let [mut] name: i16;`: the name is the frame's argument word
        /// `param[N]` (holding what the caller passed); nothing is emitted.
        param: Option<u8>,
        /// `#[temp(N)] let [mut] name: i16;`: the name is `temp[N]` itself for the rest of its
        /// block, set by a later assignment; nothing is emitted.
        temp: Option<u8>,
        /// `let mut name: T;`: the binding may be written after it holds a value (a second
        /// assignment, a compound one, `&mut`); without it, one assignment on each path
        /// initializes it (`analysis::mutability`). A `#[param(N)]` binding holds the
        /// caller's argument, so any write needs `mut`.
        is_mut: bool,
    },
}

/// [`V2Stmt::guard_view`]'s releases: each `drop(name)` / `name.defuse()` in `list` (not
/// under a nested guard of the same name, which the parser refuses) becomes `glue` in place
/// for a `drop` of an `on_drop` guard, and nothing otherwise.
/// Returns whether any of them was a `defuse`.
fn desugar_releases(list: &mut Vec<V2Stmt>, name: &str, glue: Option<&[V2Stmt]>) -> bool {
    let mut defused = false;
    let mut out = Vec::with_capacity(list.len());
    for mut s in std::mem::take(list) {
        match &s {
            V2Stmt::Release {
                span,
                name: n,
                defuse,
                ..
            } if n == name => {
                defused |= *defuse;
                if let (Some(glue), false) = (glue, *defuse) {
                    out.push(V2Stmt::Block {
                        span: *span,
                        label: String::new(),
                        body: glue.to_vec(),
                        is_unsafe: true,
                    });
                }
            }
            _ => {
                for b in s.bodies_mut() {
                    defused |= desugar_releases(b, name, glue);
                }
                out.push(s);
            }
        }
    }
    *list = out;
    defused
}

/// What a [`V2Stmt::Guard`] acquires.
#[derive(Debug, Clone, PartialEq)]
pub enum GuardInit {
    /// `place.try_lock()` (a `Mutex<()>` field) or `place.try_lock(holder)` (a
    /// `Mutex<ObjectId>` field): when the word is 0 it is set to 1 (or to `holder`) and the
    /// guard's glue sets it back to 0; otherwise `on_locked` says what runs instead.
    TryLock {
        /// Boxed (with `holder`), so a guard does not grow every statement's frame.
        place: Box<V2Expr>,
        holder: Option<Box<V2Expr>>,
        on_locked: OnLocked,
    },
    /// `on_drop(|| { body })`: `body` is the guard's glue.
    OnDrop { body: Vec<V2Stmt> },
}

/// What runs when a [`GuardInit::TryLock`] finds its mutex held.
#[derive(Debug, Clone, PartialEq)]
pub enum OnLocked {
    /// `let Some(g) = place.try_lock() else { body };`: `body` must leave the block.
    Else(Vec<V2Stmt>),
    /// `let g = place.try_lock()?;`: the error exit, as `?` on any other call.
    Try,
    /// `if let Some(g) = place.try_lock() { .. } else { body }`: `body` (possibly empty) runs
    /// instead of the guard's scope, and control continues after the `if`.
    IfLet(Vec<V2Stmt>),
}

impl OnLocked {
    /// The statements that run when the mutex is held, if any.
    #[must_use]
    pub fn body(&self) -> Option<&[V2Stmt]> {
        match self {
            Self::Else(b) | Self::IfLet(b) => Some(b),
            Self::Try => None,
        }
    }
}

impl GuardInit {
    /// The statement lists a guard's init holds: the `else` / `if let` alternative of a
    /// `try_lock`, or an `on_drop` closure's body.
    #[must_use]
    pub fn bodies(&self) -> Vec<&[V2Stmt]> {
        match self {
            Self::TryLock { on_locked, .. } => on_locked.body().into_iter().collect(),
            Self::OnDrop { body } => vec![body],
        }
    }

    /// The expressions a guard's init evaluates: the mutex place and the holder.
    #[must_use]
    pub fn exprs(&self) -> Vec<&V2Expr> {
        match self {
            Self::TryLock { place, holder, .. } => {
                std::iter::once(&**place).chain(holder.as_deref()).collect()
            }
            Self::OnDrop { .. } => Vec::new(),
        }
    }

    /// [`Self::bodies`], mutably.
    pub fn bodies_mut(&mut self) -> Vec<&mut Vec<V2Stmt>> {
        match self {
            Self::TryLock {
                on_locked: OnLocked::Else(b) | OnLocked::IfLet(b),
                ..
            }
            | Self::OnDrop { body: b } => vec![b],
            Self::TryLock { .. } => Vec::new(),
        }
    }

    /// [`Self::exprs`], mutably.
    pub fn exprs_mut(&mut self) -> Vec<&mut V2Expr> {
        match self {
            Self::TryLock { place, holder, .. } => std::iter::once(&mut **place)
                .chain(holder.as_deref_mut())
                .collect(),
            Self::OnDrop { .. } => Vec::new(),
        }
    }
}

/// The value type `T` of a `Mutex<T>` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MutexInner {
    /// `Mutex<()>`: the word is 0 (free) or 1 (held).
    Unit,
    /// `Mutex<ObjectId>`: the word is 0 (free) or the holder's object ID.
    ObjectId,
}

impl MutexInner {
    /// The type as written (`Mutex<()>`, `Mutex<ObjectId>`).
    #[must_use]
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Unit => "Mutex<()>",
            Self::ObjectId => "Mutex<ObjectId>",
        }
    }
}

/// One arm of a `match` statement (`Pattern => { ... }`).
#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pub span: Span,
    pub pattern: MatchPattern,
    pub body: Vec<V2Stmt>,
}

/// One arm of a `match` expression (`Pattern => value`).
#[derive(Debug, Clone, PartialEq)]
pub struct MatchExprArm {
    pub span: Span,
    pub pattern: MatchPattern,
    pub value: V2Expr,
}

/// Pattern inside a `match` arm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchPattern {
    Wildcard(Span),
    Ident(Span, String),
    Int(Span, i16),
    Path(Span, Vec<String>),
    /// `lo..hi` / `lo..=hi` / `..hi` / `..=hi` on an `i16` scrutinee, stored inclusive
    /// (`lo..=hi`; an open start is `i16::MIN`), with the end as written and whether the
    /// start is open (`..hi`, v3). In a `match` with an open-start arm, a range whose lower
    /// values the arms before it cover tests only its end (`< hi` / `<= hi`), as the `if`
    /// ladder it stands for does; a v2 `match` (no open start) keeps its tests.
    Range(Span, i16, i16, RangeEnd, bool),
    /// `A | B | ..`: matches when any alternative does. Flat (no nested `Or`), at least two
    /// alternatives, none of them `_`.
    Or(Span, Vec<MatchPattern>),
}

/// How a range pattern's end was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeEnd {
    /// `..=hi`: its test is `<= hi`.
    Inclusive,
    /// `..hi`: its test is `< hi`.
    Exclusive,
}

/// Built-in loop iteration sources for `for obj in ...`.
#[derive(Debug, Clone, PartialEq)]
pub enum ForEachIter {
    /// `objects_by_guid(GUID)` (a literal or a `const`).
    ObjectsByGuid(V2Expr),
    ObjectsOf {
        span: Span,
        object_type: String,
    },
    SelfParts,
    /// `a..b` / `a..=b`, optionally `(a..b).rev()`.
    Range {
        start: V2Expr,
        end: V2Expr,
        inclusive: bool,
        rev: bool,
        /// `#[temp(N)] for i in a..b`: the counter lives in `temp[N]` (shared with the trees the
        /// body calls, as hand-written trees count) instead of a frame local.
        temp: Option<u8>,
    },
    /// `lot.sims()`: every person on the lot (`set_to_next` person mode).
    LotSims,
    /// `lot.objects()`: every object on the lot (`set_to_next` object mode).
    LotObjects,
    /// `Anim::new(clip)[.table(t)][.flags(f)][.events(n)]`: each event the animation signals,
    /// stored in a local of the loop's own, which is the loop's binding. The loop is the
    /// animation's step loop `while !Anim::...step(&mut event) { .. }`; `for _ in` stores no
    /// event (`while !Anim::...step() { .. }`).
    Anim(V2Expr),
    /// `ITER.take(n)` over an object iterator `ITER`: at most `n` of its objects. Lowered as
    /// `ITER`'s loop with a counter of its own, tested before each pass's body.
    Take {
        inner: Box<ForEachIter>,
        count: V2Expr,
    },
    /// `SetToNext::X(..)`: each object the `SetToNext` step finds, walked in the cursor from
    /// the first (`stack_obj = 0; while SetToNext::X(..).step() { let o: Object = stack_obj;
    /// .. }`, the binding a cursor handle). `#[stack_obj] for` names the step's destination
    /// (`.step(&mut stack_obj)`, the same walk in other bytes). `cursor::desugar_file`
    /// rewrites the loop to that form before lowering; the body cannot move the cursor, and
    /// the loop leaves it where the walk ended (where the step left it when it found no more
    /// objects: 0 for some modes, the last object for others).
    SetToNext {
        /// The `SetToNext::X(..)[.modifier(..)]` chain, without its `.step()` terminal.
        chain: V2Expr,
        /// `#[stack_obj] for`: the step names its destination.
        dest: bool,
        /// `for mut o in SetToNext::X(..)`: the binding is a mutable cursor handle
        /// (`let mut o: Object = stack_obj;`), which the body may reassign as long as every
        /// path that goes round puts the walk's object back in it and in the cursor (v3.3
        /// Wave 8C-1, `cursor::mut_walk`): the walk then goes on from that object, as a
        /// Rust `for mut` binding's reassignment leaves its iterator where it was.
        is_mut: bool,
    },
}

impl ForEachIter {
    /// The expressions the iterator evaluates, in source order.
    #[must_use]
    pub fn exprs(&self) -> Vec<&V2Expr> {
        match self {
            Self::ObjectsByGuid(e) | Self::Anim(e) | Self::SetToNext { chain: e, .. } => vec![e],
            Self::Range { start, end, .. } => vec![start, end],
            Self::ObjectsOf { .. } | Self::SelfParts | Self::LotSims | Self::LotObjects => vec![],
            Self::Take { inner, count } => {
                let mut out = inner.exprs();
                out.push(count);
                out
            }
        }
    }

    /// [`Self::exprs`], mutably.
    pub fn exprs_mut(&mut self) -> Vec<&mut V2Expr> {
        match self {
            Self::ObjectsByGuid(e) | Self::Anim(e) | Self::SetToNext { chain: e, .. } => vec![e],
            Self::Range { start, end, .. } => vec![start, end],
            Self::ObjectsOf { .. } | Self::SelfParts | Self::LotSims | Self::LotObjects => vec![],
            Self::Take { inner, count } => {
                let mut out = inner.exprs_mut();
                out.push(count);
                out
            }
        }
    }

    /// The iterator a `.take(n)` bounds (the iterator itself otherwise).
    #[must_use]
    pub fn base(&self) -> &Self {
        match self {
            Self::Take { inner, .. } => inner.base(),
            other => other,
        }
    }
}

/// Positional call argument (named call arguments are not supported in `.antics` v2).
#[derive(Debug, Clone, PartialEq)]
pub struct CallArg {
    pub span: Span,
    pub value: V2Expr,
}

impl V2Stmt {
    /// Names introduced by a declaration, including `if let`'s then-only bindings.
    pub fn binding_names(&self) -> impl Iterator<Item = &String> {
        let names = match self {
            Self::Let { name, tuple, .. }
            | Self::LetSome { name, tuple, .. }
            | Self::IfLetSome { name, tuple, .. } => tuple
                .as_deref()
                .unwrap_or_else(|| std::slice::from_ref(name)),
            Self::LetUninit { name, .. } | Self::ForEach { binding: name, .. } => {
                std::slice::from_ref(name)
            }
            _ => &[],
        };
        names.iter().filter(|name| name.as_str() != "_")
    }

    pub fn binds(&self, name: &str) -> bool {
        self.binding_names().any(|bound| bound == name)
    }

    /// The statement lists nested in a statement, mutably (as `specialize::stmt_bodies`,
    /// less the closure bodies in expressions).
    pub(crate) fn bodies_mut(&mut self) -> Vec<&mut Vec<V2Stmt>> {
        match self {
            Self::LetSome { else_body, .. } => vec![else_body],
            Self::ForEach {
                body, else_body, ..
            } => std::iter::once(body).chain(else_body.as_mut()).collect(),
            Self::Block { body, .. } | Self::While { body, .. } => vec![body],
            Self::If {
                then_body,
                else_body,
                ..
            }
            | Self::IfLetSome {
                then_body,
                else_body,
                ..
            } => vec![then_body, else_body],
            Self::Match { arms, .. } => arms.iter_mut().map(|a| &mut a.body).collect(),
            Self::Guard { init, body, .. } => {
                let mut out = init.bodies_mut();
                out.push(body);
                out
            }
            _ => Vec::new(),
        }
    }

    /// A [`Self::Guard`] spelled with the statements it means, for the analyses that walk
    /// control flow without knowing guards (definite initialization):
    /// - `try_lock` with `else { alt }` / `?` / `if let .. else { alt }` is
    ///   `if place.try_lock(holder) { alt / error exit } else { body }` (the test reads the
    ///   place and the holder; only one arm runs);
    /// - `on_drop(|| glue)` is `unsafe { body }` with `glue` as the block's scope-exit cleanup
    ///   ([`GuardView::glue`]), a `drop(g)` of it in `body` being `unsafe { glue }` in place
    ///   (the glue runs there too, so the cleanup copy only adds reads); with a `g.defuse()`
    ///   anywhere the cleanup runs under an opaque test.
    ///
    /// A `MutexGuard`'s glue writes only its mutex word, which no analysis tracks, so its
    /// releases vanish. `None` for any other statement.
    #[must_use]
    pub fn guard_view(&self) -> Option<GuardView> {
        let Self::Guard {
            span,
            name,
            init,
            body,
        } = self
        else {
            return None;
        };
        let glue = match init {
            GuardInit::OnDrop { body } => Some(body.as_slice()),
            GuardInit::TryLock { .. } => None,
        };
        let mut body = body.clone();
        let defused = desugar_releases(&mut body, name, glue);
        Some(match init {
            GuardInit::TryLock {
                place,
                holder,
                on_locked,
            } => {
                let cond = V2Expr::MethodCall {
                    span: *span,
                    receiver: place.clone(),
                    method: "try_lock".to_owned(),
                    type_args: Vec::new(),
                    args: holder
                        .iter()
                        .map(|h| CallArg {
                            span: h.span(),
                            value: (**h).clone(),
                        })
                        .collect(),
                };
                let (then_body, else_body) = match on_locked {
                    OnLocked::Else(alt) | OnLocked::IfLet(alt) => (alt.clone(), body),
                    OnLocked::Try => (
                        vec![Self::ReturnError {
                            span: *span,
                            via: ErrorExit::Try,
                        }],
                        body,
                    ),
                };
                GuardView {
                    stmt: Self::If {
                        span: *span,
                        cond,
                        then_body,
                        else_body,
                    },
                    glue: None,
                }
            }
            GuardInit::OnDrop { body: glue } => GuardView {
                stmt: Self::Block {
                    span: *span,
                    label: String::new(),
                    body,
                    is_unsafe: true,
                },
                // A `defuse` on some path skips the glue there: its writes are not definite
                // (an `if` on an opaque test), its reads still count.
                glue: Some(if defused {
                    vec![Self::If {
                        span: *span,
                        cond: V2Expr::Ident(*span, String::new()),
                        then_body: glue.clone(),
                        else_body: Vec::new(),
                    }]
                } else {
                    glue.clone()
                }),
            },
        })
    }
}

/// A [`V2Stmt::Guard`] as the statements it means ([`V2Stmt::guard_view`]).
#[derive(Debug, Clone, PartialEq)]
pub struct GuardView {
    /// The statement in the guard's place: a `try_lock` guard's `if`, or an `on_drop` guard's
    /// `unsafe { .. }` block holding its body.
    pub stmt: V2Stmt,
    /// An `on_drop` guard's glue: it runs as the block in [`Self::stmt`] ends, after the
    /// statements of the block, on every path leaving it (`return`, `break`, `?` included).
    /// `None` for a `try_lock` guard.
    pub glue: Option<Vec<V2Stmt>>,
}
