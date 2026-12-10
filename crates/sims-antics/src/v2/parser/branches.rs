//! `if`, `match`, value branches, `panic!`, bare exits and match patterns.

use super::*;
use crate::v2::ast::let_chain_label;

/// The `if` [`Parser::parse_if_stmt`] read: an `if let Some(g) = place.try_lock(..)` guard,
/// a [`V2Stmt::IfLetSome`], or a plain [`V2Stmt::If`]. Out of line so the guard's
/// temporaries do not grow the recursive parser's frame.
#[inline(never)]
fn if_stmt(
    span: Span,
    let_some: Option<stmts::SomeBinding>,
    cond: V2Expr,
    then_body: Vec<V2Stmt>,
    else_body: Vec<V2Stmt>,
) -> Result<V2Stmt> {
    let Some(binding) = let_some else {
        return Ok(V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        });
    };
    if let Some((place, holder)) = stmts::try_lock_call(&cond)? {
        let name = stmts::guard_binding(span, &binding)?;
        return Ok(V2Stmt::Guard {
            span,
            name,
            init: GuardInit::TryLock {
                place,
                holder,
                on_locked: OnLocked::IfLet(else_body),
            },
            body: then_body,
        });
    }
    let (name, tuple, ty) = binding.into_parts(&cond);
    Ok(V2Stmt::IfLetSome {
        span,
        name,
        tuple,
        ty,
        init: cond,
        then_body,
        else_body,
    })
}

/// One `&&` link of an `if` condition read as a Rust 2024 `let` chain
/// ([`Parser::parse_if_links`]).
enum IfLink {
    /// A boolean condition. `bare_or`: its top operator is a `||` written without
    /// parentheses, which Rust 2024 refuses next to a `let` link.
    Cond {
        span: Span,
        cond: V2Expr,
        bare_or: bool,
    },
    /// `let Some([mut] name [: T]) = init` (or a tuple pattern).
    LetSome {
        span: Span,
        binding: stmts::SomeBinding,
        init: V2Expr,
    },
}

pub(super) const LET_CHAIN_OR: &str = "'||' cannot join the links of a 'let' chain: Rust 2024 joins them with '&&' only (parenthesize a '||' test: 'if (a || b) && let Some(v) = f() { .. }')";

const LET_CHAIN_TRY_LOCK: &str = "a 'try_lock' guard cannot be a link of a 'let' chain: take it in its own 'if let Some(g) = place.try_lock() { .. }' and test the rest inside";

/// `if l1 && l2 && .. { then_body } else { else_body }` with at least one `let` link, spelled
/// with the statements it means, so every analysis and the lowering read it as they read
/// nested `if`s:
/// - without `else`: `if l1 { if l2 { .. { then_body } } }`, each link a nested [`V2Stmt::If`]
///   or [`V2Stmt::IfLetSome`] (a boolean link's own `&&`s split into one `if` each);
/// - with `else`: the same nest inside a labelled block that the `then` arm leaves,
///   `'chain: { if l1 { if l2 { then_body; break 'chain; } } else_body }`, so every failing
///   link falls through to the one `else` body, as `if a && b { .. } else { .. }` does.
///
/// A `let` link's binding is in scope in the links after it and in `then_body`, not in
/// `else_body`, as in Rust. The labelled block's name ([`let_chain_label`]) is no label a
/// source can spell.
fn let_chain(
    span: Span,
    links: Vec<IfLink>,
    then_body: Vec<V2Stmt>,
    else_body: Vec<V2Stmt>,
) -> Result<V2Stmt> {
    for link in &links {
        match link {
            IfLink::Cond {
                span,
                bare_or: true,
                ..
            } => return Err(Error::at(*span, LET_CHAIN_OR)),
            IfLink::LetSome { span, init, .. } if stmts::try_lock_call(init)?.is_some() => {
                return Err(Error::at(*span, LET_CHAIN_TRY_LOCK));
            }
            _ => {}
        }
    }
    let label = (!else_body.is_empty()).then(|| let_chain_label(span));
    let mut body = then_body;
    let mut else_body = else_body;
    // The `then` arm leaves the block by the chain's `break`. When it leaves on its own, the
    // `break` ends the `else` arm instead (where it changes no byte), so the label stays used
    // whenever control reaches the block's end. A `break` after a statement that always
    // leaves would be dead code.
    if let Some(label) = &label {
        let brk = V2Stmt::Break {
            span,
            label: Some(label.clone()),
        };
        if !leaves(&body) {
            body.push(brk);
        } else if !leaves(&else_body) {
            else_body.push(brk);
        }
    }
    let mut nest: Vec<V2Stmt> = Vec::new();
    for link in links {
        match link {
            IfLink::Cond { span, cond, .. } => {
                let mut leaves = Vec::new();
                and_leaves(cond, &mut leaves);
                for (i, cond) in leaves.into_iter().enumerate() {
                    nest.push(V2Stmt::If {
                        span: if i == 0 { span } else { cond.span() },
                        cond,
                        then_body: Vec::new(),
                        else_body: Vec::new(),
                    });
                }
            }
            IfLink::LetSome {
                span,
                binding,
                init,
            } => {
                let (name, tuple, ty) = binding.into_parts(&init);
                nest.push(V2Stmt::IfLetSome {
                    span,
                    name,
                    tuple,
                    ty,
                    init,
                    then_body: Vec::new(),
                    else_body: Vec::new(),
                });
            }
        }
    }
    // Without `else`, the outermost `if` is the statement itself and keeps the `if`'s span.
    if label.is_none()
        && let Some(V2Stmt::If { span: first, .. } | V2Stmt::IfLetSome { span: first, .. }) =
            nest.first_mut()
    {
        *first = span;
    }
    for mut stmt in nest.into_iter().rev() {
        if let V2Stmt::If { then_body, .. } | V2Stmt::IfLetSome { then_body, .. } = &mut stmt {
            *then_body = body;
        }
        body = vec![stmt];
    }
    let Some(label) = label else {
        return Ok(body.pop().expect("a let chain has links"));
    };
    body.extend(else_body);
    Ok(V2Stmt::Block {
        span,
        label,
        body,
        is_unsafe: false,
    })
}

/// Whether control never goes on past `list`: one of its statements always leaves.
fn leaves(list: &[V2Stmt]) -> bool {
    list.iter().any(crate::v2::analysis::flow::stmt_leaves)
}

/// Pushes `stmt` to `out`, spelling a `let` chain's block whose label no jump names (both arms
/// leave on their own) as its statements when they declare nothing whose scope it ends: the
/// same nodes, with no label the lint would see unused.
pub(super) fn push_stmt(out: &mut Vec<V2Stmt>, stmt: V2Stmt) {
    match stmt {
        V2Stmt::Block {
            label,
            body,
            is_unsafe: false,
            ..
        } if crate::v2::ast::is_let_chain_label(&label)
            && !crate::v2::analysis::flow::jumps_to(&body, &label)
            && !super::stmts::declares(&body) =>
        {
            out.extend(body);
        }
        other => out.push(other),
    }
}

/// The operands of `cond`'s top-level `&&`s, left to right (`cond` itself without one).
fn and_leaves(cond: V2Expr, out: &mut Vec<V2Expr>) {
    match cond {
        V2Expr::Binary {
            lhs,
            op: V2BinOp::And,
            rhs,
            ..
        } => {
            and_leaves(*lhs, out);
            and_leaves(*rhs, out);
        }
        other => out.push(other),
    }
}

impl Parser {
    pub(super) fn parse_if_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'if'
        let outer = self.let_chain_depth.replace(self.depth);
        let links = self.parse_if_links();
        self.let_chain_depth = outer;
        let mut links = links?;
        let then_body = self.parse_block()?;
        let else_body = if self.eat_ident("else") {
            if self.is_ident("if") {
                let elif_span = self.span();
                self.enter_nesting(elif_span)?;
                // `#[stack_obj]` names the destination of the `first()`s of this `if`'s own
                // condition, not of an `else if`'s.
                let elif = self.unpinned(|p| p.parse_if_stmt(elif_span));
                self.leave_nesting();
                let mut body = Vec::new();
                push_stmt(&mut body, elif?);
                body
            } else {
                self.parse_block()?
            }
        } else {
            Vec::new()
        };
        if links.len() > 1 {
            return let_chain(span, links, then_body, else_body);
        }
        match links.pop().expect("an 'if' has a condition") {
            IfLink::Cond { cond, .. } => if_stmt(span, None, cond, then_body, else_body),
            IfLink::LetSome { binding, init, .. } => {
                if_stmt(span, Some(binding), init, then_body, else_body)
            }
        }
    }

    /// Whether the tokens from `offset` on open a `let Some(..)` pattern: `let` followed by a
    /// name or `(`. A variable named `let` (`if let { .. }`, `if let == 1 { .. }`) is still a
    /// condition.
    pub(super) fn at_let_pattern_from(&self, offset: usize) -> bool {
        matches!(&self.peek_at(offset).kind, TokenKind::Ident(k) if k == "let")
            && matches!(
                self.peek_at(offset + 1).kind,
                TokenKind::Ident(_) | TokenKind::LParen
            )
    }

    /// Whether the tokens from `offset` on are `let Some (`, the only pattern a `let` link
    /// takes. A boolean link ends before `&& let Some(`, which no expression spells; a variable
    /// or helper named `let` after `&&` (`a && let as i16 > 0`, `a && let()`) is still read as
    /// part of the expression.
    pub(super) fn at_let_some_from(&self, offset: usize) -> bool {
        matches!(&self.peek_at(offset).kind, TokenKind::Ident(k) if k == "let")
            && matches!(&self.peek_at(offset + 1).kind, TokenKind::Ident(k) if k == "Some")
            && self.peek_at(offset + 2).kind == TokenKind::LParen
    }

    /// An `if` condition: one boolean expression, one `let Some(name [: Type]) = expr`, or a
    /// Rust 2024 `let` chain of them joined by `&&` (left to right, short-circuit). A `let`
    /// link's scrutinee ends before `&&` and `||`, as in Rust, and a boolean link ends before
    /// `&& let`.
    fn parse_if_links(&mut self) -> Result<Vec<IfLink>> {
        let mut links = Vec::new();
        loop {
            let span = self.span();
            // The first link reads `let` + a name or `(` as a pattern, as `if let` always has
            // (so a wrong one is named); a later link, only `let Some(`.
            let at_let = if links.is_empty() {
                self.at_let_pattern_from(0)
            } else {
                self.at_let_some_from(0)
            };
            if at_let {
                self.bump(); // 'let'
                if !self.eat_ident("Some") {
                    return Err(Error::at(
                        self.span(),
                        "'if let' takes only the pattern 'Some(name)' ('if let Some(v) = f() { .. }')",
                    ));
                }
                self.expect(&TokenKind::LParen, "'('")?;
                let binding = self.parse_some_binding()?;
                self.expect(&TokenKind::RParen, "')'")?;
                self.expect(&TokenKind::Assign, "'='")?;
                let init = self.parse_expr_before_block_from(3)?;
                links.push(IfLink::LetSome {
                    span,
                    binding,
                    init,
                });
            } else {
                let start = self.pos;
                let cond = self.parse_expr_before_block()?;
                let bare_or = matches!(
                    cond,
                    V2Expr::Binary {
                        op: V2BinOp::Or,
                        ..
                    }
                ) && !self.parenthesized(start, self.pos);
                links.push(IfLink::Cond {
                    span,
                    cond,
                    bare_or,
                });
            }
            if self.peek().kind == TokenKind::OrOr {
                // Only a `let` scrutinee ends before `||`.
                return Err(Error::at(self.span(), LET_CHAIN_OR));
            }
            if !self.eat(&TokenKind::AndAnd) {
                return Ok(links);
            }
        }
    }

    /// Whether the tokens `start..end` are one parenthesized expression: a `(` at `start`
    /// whose matching `)` is the token before `end`.
    fn parenthesized(&self, start: usize, end: usize) -> bool {
        if end <= start + 1 || self.tokens.get(start).map(|t| &t.kind) != Some(&TokenKind::LParen) {
            return false;
        }
        let mut depth = 0usize;
        for (i, tok) in self.tokens[start..end].iter().enumerate() {
            match tok.kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return start + i + 1 == end;
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// A match arm's body without braces: a statement (`return x;`), or an expression or
    /// assignment ended by `,` or by the match's closing `}` (`0 => f(),`, `1 => x = 2,`).
    fn parse_arm_stmt(&mut self) -> Result<V2Stmt> {
        let syntax = self.syntax_checkpoint();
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
        self.restore_expr_syntax(syntax);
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

    pub(super) fn parse_match_stmt(&mut self, span: Span) -> Result<V2Stmt> {
        self.bump(); // 'match'
        let scrutinee = self.parse_expr_before_block()?;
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
                match self.unpinned(Self::parse_arm_stmt) {
                    Ok(s) => {
                        let mut body = Vec::new();
                        push_stmt(&mut body, s);
                        body
                    }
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
    pub(super) fn parse_match_expr(&mut self, span: Span) -> Result<V2Expr> {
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
            scrutinee = Some(self.parse_expr_before_block()?);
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
    pub(super) fn parse_if_expr(&mut self, span: Span) -> Result<V2Expr> {
        self.enter_nesting(span)?;
        if let Err(e) = self.enter_nesting(span) {
            self.leave_nesting();
            return Err(e);
        }
        let res = (|| {
            let cond = self.parse_expr_before_block()?;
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
        let syntax = self.syntax_checkpoint();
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
                    self.restore_expr_syntax(syntax);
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
        self.restore_expr_syntax(syntax);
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
    pub(super) fn parse_panic_macro(&mut self) -> Result<Option<V2Stmt>> {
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
        Ok(Some(V2Stmt::ReturnError {
            span,
            via: ErrorExit::Panic,
        }))
    }

    /// `assert!(cond)`: the SimAntics error exit (253) when the `bool` condition `cond` is
    /// false. It is spelled out here as the statement it means, so every later pass reads
    /// that statement: on a call, `cond?;` (one node whose false edge is the error exit);
    /// on any other condition, `if cond {} else { panic!() }` (one node for a comparison,
    /// the short-circuit branches of `&&` / `||`); `assert!(false)` is the error exit itself.
    /// A message (`assert!(c, "..")`) is refused: the error exit carries none.
    ///
    /// `assert_eq!(a, b)` and `assert_ne!(a, b)` are `assert!(a == b)` and `assert!(a != b)`:
    /// the comparison is built from the two operands as written, so each is read once, as
    /// in the `if a == b` it compiles to.
    pub(super) fn parse_assert_macro(&mut self) -> Result<Option<V2Stmt>> {
        if self.peek_at(1).kind != TokenKind::Bang {
            return Ok(None);
        }
        if self.is_ident("assert_eq") || self.is_ident("assert_ne") {
            return self.parse_assert_cmp_macro().map(Some);
        }
        if !self.is_ident("assert") {
            return Ok(None);
        }
        let span = self.span();
        self.bump(); // 'assert'
        self.bump(); // '!'
        self.expect(&TokenKind::LParen, "'(' after 'assert!'")?;
        if self.peek().kind == TokenKind::RParen {
            return Err(Error::at(
                self.span(),
                "'assert!' takes one 'bool' condition: 'assert!(cond);'",
            ));
        }
        let cond = self.parse_expr()?;
        if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
            return Err(Error::at(
                self.span(),
                "'assert!' takes no message: the SimAntics error exit (253) carries none",
            ));
        }
        self.expect(&TokenKind::RParen, "')'")?;
        Ok(Some(match cond {
            V2Expr::Bool(_, false) => V2Stmt::ReturnError {
                span,
                via: ErrorExit::Assert,
            },
            // `assert!(f().is_none())` tests the negation, as `assert!(!f())` does.
            V2Expr::MethodCall {
                ref method,
                ref receiver,
                ..
            } if method == "is_none"
                && matches!(
                    receiver.without_unsafe(),
                    V2Expr::Call { .. } | V2Expr::MethodCall { .. }
                ) =>
            {
                V2Stmt::If {
                    span,
                    cond,
                    then_body: Vec::new(),
                    else_body: vec![V2Stmt::ReturnError {
                        span,
                        via: ErrorExit::Assert,
                    }],
                }
            }
            V2Expr::Call { .. } | V2Expr::MethodCall { .. } => V2Stmt::Expr {
                span,
                expr: V2Expr::Try {
                    span,
                    inner: Box::new(cond),
                    assert: true,
                },
            },
            cond => V2Stmt::If {
                span,
                cond,
                then_body: Vec::new(),
                else_body: vec![V2Stmt::ReturnError {
                    span,
                    via: ErrorExit::Assert,
                }],
            },
        }))
    }

    /// `assert_eq!(lhs, rhs)` / `assert_ne!(lhs, rhs)` at the macro name (v3.2 Wave 6E-1):
    /// `if lhs == rhs {} else { panic!() }` (`!=` for `assert_ne!`), each operand read once.
    fn parse_assert_cmp_macro(&mut self) -> Result<V2Stmt> {
        let span = self.span();
        let eq = self.is_ident("assert_eq");
        let (name, op, via) = if eq {
            ("assert_eq!", V2BinOp::Eq, ErrorExit::AssertEq)
        } else {
            ("assert_ne!", V2BinOp::Ne, ErrorExit::AssertNe)
        };
        self.bump(); // name
        self.bump(); // '!'
        self.expect(&TokenKind::LParen, &format!("'(' after '{name}'"))?;
        let usage = format!("'{name}' takes two values to compare: '{name}(left, right);'");
        if self.peek().kind == TokenKind::RParen {
            return Err(Error::at(self.span(), usage));
        }
        let lhs = self.parse_expr()?;
        if !self.eat(&TokenKind::Comma) || self.peek().kind == TokenKind::RParen {
            return Err(Error::at(self.span(), usage));
        }
        let rhs = self.parse_expr()?;
        if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
            return Err(Error::at(
                self.span(),
                format!("'{name}' takes no message: the SimAntics error exit (253) carries none"),
            ));
        }
        self.expect(&TokenKind::RParen, "')'")?;
        Ok(V2Stmt::If {
            span,
            cond: V2Expr::Binary {
                span,
                lhs: Box::new(lhs),
                op,
                rhs: Box::new(rhs),
            },
            then_body: Vec::new(),
            else_body: vec![V2Stmt::ReturnError { span, via }],
        })
    }

    /// A bare `break`, `continue`, `return`, `panic!()` or `return value` as a `match` arm
    /// (`_ => return false,`), ending before the arm's `,` / `}`.
    pub(super) fn parse_bare_exit(&mut self) -> Result<Option<V2Stmt>> {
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
    pub(super) fn parse_match_pattern(&mut self) -> Result<MatchPattern> {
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
            // `..hi` / `..=hi`: every value below (or up to) `hi`.
            TokenKind::DotDot | TokenKind::DotDotEq => {
                let inclusive = self.bump().kind == TokenKind::DotDotEq;
                self.range_pattern_end(span, i16::MIN, inclusive, true)
            }
            TokenKind::Int(_) | TokenKind::Minus | TokenKind::Plus => {
                let val = self.expect_i16("match integer pattern")?;
                let inclusive = self.eat(&TokenKind::DotDotEq);
                if !inclusive && !self.eat(&TokenKind::DotDot) {
                    return Ok(MatchPattern::Int(span, val));
                }
                self.range_pattern_end(span, val, inclusive, false)
            }
            other => Err(Error::at(
                span,
                format!("expected match pattern, found {other:?}"),
            )),
        }
    }

    /// The end of a range pattern starting at `lo` (`i16::MIN` for `..hi`), after its `..` or
    /// `..=`: the pattern, stored inclusive.
    fn range_pattern_end(
        &mut self,
        span: Span,
        lo: i16,
        inclusive: bool,
        open_start: bool,
    ) -> Result<MatchPattern> {
        let (hi, hspan) = self.parse_signed_int("range pattern end")?;
        let (hi, end) = if inclusive {
            (hi, RangeEnd::Inclusive)
        } else {
            (hi - 1, RangeEnd::Exclusive)
        };
        let hi = i16::try_from(hi)
            .map_err(|_| Error::at(hspan, format!("range pattern end {hi} out of i16 range")))?;
        if hi < lo {
            return Err(Error::at(span, "empty range pattern"));
        }
        Ok(MatchPattern::Range(span, lo, hi, end, open_start))
    }
}
