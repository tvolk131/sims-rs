//! Side effects of a binding's range: pure-method checks, calls naming the temp, and `Effect` folding.

use super::*;

/// Whether `e` is a builtin method that runs no call: a bitflags test (`flags.contains(F)`,
/// `.intersects(F)`, `.is_empty()`, `.contains_all([..])`, `.contains_any([..])`), lowered to
/// a `flag_test` or a compare on a local of its own, as `flags.has_bit(N)` is a `flag_test`,
/// or `a.min(b)` / `a.max(b)`, lowered to compares and stores into the destination or a local
/// of its own. It writes no temp; its receiver and arguments are walked as any operands are.
/// `contains`, `contains_all` and `contains_any` are reserved builtins on every receiver,
/// never a tree or helper call; the [`UNRESERVED_PURE_METHODS`] are builtins only in a file
/// with no callable of that name ([`UserFlagTestGuard`]).
fn is_pure_method(e: &V2Expr) -> bool {
    matches!(e, V2Expr::MethodCall { method, type_args, .. }
    if type_args.is_empty()
        && match method.as_str() {
            "contains" | "contains_all" | "contains_any" => true,
            m => {
                let bit = pure_method_bits(|n| n == m);
                bit != 0 && USER_FLAG_TEST.with(std::cell::Cell::get) & bit == 0
            }
        })
}

/// Whether evaluating `e` may run a call that writes the temps (any call but the draw and a
/// [`is_pure_method`], a closure, a diverging branch), or a dynamic-sprite read staging its index
/// in `temp[0]`.
pub(super) fn calls_in(e: &V2Expr, name: &str) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| {
        found |= match x {
            V2Expr::Call { callee, .. } => !is_draw(callee),
            V2Expr::MethodCall { .. } => !is_pure_method(x),
            V2Expr::Closure { .. } | V2Expr::Block { .. } => true,
            _ => stages_sprite_index(x, name),
        };
    });
    found
}

impl Effect {
    /// The effect of `exprs`, evaluated in no fixed order (a statement's own expressions).
    pub(super) fn of(exprs: &[&V2Expr], name: &str) -> Self {
        let mut fx = Self::default();
        fx.node(exprs, name, false);
        fx
    }

    /// `children`, evaluated in no fixed order and then read by their node: a read is late
    /// when another child calls (or `late`: a call ran before the node).
    fn node(&mut self, children: &[&V2Expr], name: &str, late: bool) {
        let calls: Vec<bool> = children.iter().map(|c| calls_in(c, name)).collect();
        let n = calls.iter().filter(|c| **c).count();
        for (c, own) in children.iter().zip(&calls) {
            let stored = std::mem::take(&mut self.stored);
            self.expr(c, name, late || n > usize::from(*own));
            // A sibling's call may run after the store.
            self.stored = stored || self.stored && n <= usize::from(*own);
        }
    }

    /// `e`, a part of the expression that may not run.
    fn maybe_expr(&mut self, e: &V2Expr, name: &str, late: bool) {
        self.maybe += 1;
        self.expr(e, name, late);
        self.maybe -= 1;
    }

    /// `e`, a part of the expression that may not run and that runs only right after a store
    /// of the name (the right of `try_daily(&mut name) && ..`): its reads read that store, not
    /// what the register held before the statement, so they are no [`Self::read`] and are not
    /// late for the calls run before the store. Its own calls still make its own later reads
    /// late, and a call before the statement's node (`late`) still makes them all late.
    fn stored_expr(&mut self, e: &V2Expr, name: &str, late: bool) {
        let mut fx = Self {
            maybe: self.maybe + 1,
            after_store: true,
            ..Self::default()
        };
        fx.expr(e, name, late);
        self.late = self.late.or(fx.late);
        self.clobber = self.clobber.or(fx.clobber);
        self.leaves |= fx.leaves;
        self.aliased = self.aliased.or(fx.aliased);
    }

    fn expr(&mut self, e: &V2Expr, name: &str, late: bool) {
        match e {
            V2Expr::Ident(at, n) if n == name => {
                self.read = self.read.or(Some(*at));
                if late {
                    self.late = self.late.or(Some(*at));
                }
            }
            V2Expr::Binary {
                lhs,
                op: op @ (V2BinOp::And | V2BinOp::Or),
                rhs,
                ..
            } => {
                self.expr(lhs, name, late);
                // The right runs only on the left's edge that goes on to it (true for `&&`,
                // false for `||`): where the left surely stored the name on that edge, with
                // nothing run after the store, the right reads that store.
                let goes_on = *op == V2BinOp::And;
                if written_edge(lhs, name) == Some(goes_on) {
                    self.stored_expr(rhs, name, late);
                } else {
                    // Where the left keeps the register on that edge ([`test_edges`]: a
                    // failed `try_get` writes nothing), the right reads what it held.
                    let (t, f) = test_edges(lhs, name, true);
                    let kept = if goes_on { t } else { f };
                    self.maybe_expr(rhs, name, late || calls_in(lhs, name) && !kept);
                }
                // The right runs after the left's store.
                self.stored &= !calls_in(rhs, name);
            }
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                self.expr(cond, name, late);
                let after = late || calls_in(cond, name);
                self.maybe_expr(then_value, name, after);
                self.maybe_expr(else_value, name, after);
                self.stored &= !calls_in(then_value, name) && !calls_in(else_value, name);
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                self.expr(scrutinee, name, late);
                let after = late || calls_in(scrutinee, name);
                for a in arms {
                    self.maybe_expr(&a.value, name, after);
                }
                self.stored &= !arms.iter().any(|a| calls_in(&a.value, name));
            }
            V2Expr::Call {
                span, callee, args, ..
            } => {
                if !is_draw(callee) {
                    self.clobber = self.clobber.or(Some(*span));
                }
                let dest = dest_kind(e);
                let callee: Vec<&V2Expr> = (!matches!(callee.as_ref(), V2Expr::Ident(..)))
                    .then_some(callee.as_ref())
                    .into_iter()
                    .collect();
                let step = is_step_test(e);
                self.args(&callee, args, name, late, dest, step);
            }
            V2Expr::MethodCall { .. } if is_pure_method(e) => self.node(&subexprs(e), name, late),
            V2Expr::MethodCall {
                span,
                receiver,
                method,
                args,
                type_args,
            } if method == "on"
                && type_args.is_empty()
                && args.len() == 1
                && crate::v2::cursor::targets_by_name(receiver) =>
            {
                // `P.on(o)` is `stack_obj = o;` before the statement holding `P`
                // (`v2::cursor`): `o` is read before any call of it runs.
                self.clobber = self.clobber.or(Some(*span));
                self.expr(&args[0].value, name, late);
                self.expr(receiver, name, late);
            }
            V2Expr::MethodCall {
                span,
                receiver,
                args,
                ..
            } => {
                self.clobber = self.clobber.or(Some(*span));
                // A `Rel` chain's constructor and modifiers run nothing: the node reads their
                // operands, as it reads the terminal's.
                let heads = rel_chain_operands(e).unwrap_or_else(|| vec![receiver.as_ref()]);
                self.args(&heads, args, name, late, dest_kind(e), false);
            }
            V2Expr::Index { span, .. } if stages_sprite_index(e, name) => {
                // The staged index is written before the node reads the flag.
                self.clobber = self.clobber.or(Some(*span));
                self.node(&subexprs(e), name, late);
            }
            V2Expr::MutRef { inner, span } => {
                if literal_temp(inner) == Some(None) {
                    self.clobber = self.clobber.or(Some(*span));
                }
                self.expr(inner, name, late);
            }
            V2Expr::Closure { span, .. } => {
                self.clobber = self.clobber.or(Some(*span));
            }
            V2Expr::Block { span, .. } => {
                self.clobber = self.clobber.or(Some(*span));
                self.leaves = true;
            }
            _ => self.node(&subexprs(e), name, late),
        }
    }

    /// A call's receiver or callee (`heads`: a `Rel` chain's operands in place of its
    /// receiver) and arguments: a `&mut name` destination the call always writes is a store
    /// ([`Dest`]: one it may read first is a read too, and one it writes on one edge alone is
    /// the test's, [`written_edge`]), and a list (`[a, b]`, staged in the temps before the
    /// call) reads late. A `&mut name` an in-out call other than a builtin step test (`step`)
    /// takes is [`Self::aliased`]: the callee takes the register cell itself, and may write
    /// the temps before it reads it.
    fn args(
        &mut self,
        heads: &[&V2Expr],
        args: &[CallArg],
        name: &str,
        late: bool,
        dest: Dest,
        step: bool,
    ) {
        let mut children: Vec<&V2Expr> = heads.to_vec();
        let mut stores = false;
        for a in args {
            if let V2Expr::MutRef { inner, .. } = a.value.without_unsafe()
                && matches!(inner.as_ref(), V2Expr::Ident(_, n) if n == name)
            {
                if dest == Dest::InOut && !step {
                    self.aliased = self.aliased.or(Some(inner.span()));
                }
                if dest == Dest::InOut {
                    if self.after_store {
                        self.expr(inner, name, true);
                    } else {
                        children.push(inner);
                    }
                }
                stores |= matches!(dest, Dest::Out | Dest::InOut) && self.maybe == 0;
            } else if matches!(a.value, V2Expr::Array(..) | V2Expr::Tuple(..)) {
                self.expr(&a.value, name, true);
            } else {
                children.push(&a.value);
            }
        }
        self.node(&children, name, late);
        // Written last, after its arguments' calls.
        self.stored |= stores;
    }
}
