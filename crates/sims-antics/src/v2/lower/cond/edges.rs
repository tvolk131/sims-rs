//! Inline boolean and return edges, test edges and boolean returns.

use super::*;

impl<'a> TreeLowerer<'a> {
    /// Evaluates a helper return before emitting the matching cleanup and caller edge.
    /// A comparison keeps its own polarity, and logical operators short-circuit.
    ///
    /// `exits[v]` says that the edge for the value `v` goes
    /// to an arm that exits the tree with a result. A constant leaf whose value reaches such an
    /// arm leaves its value as the last result with a test node
    /// ([`Self::emit_const_result_node`]), as a non-constant leaf's test does, unless the test
    /// before it on that path already left that value.
    fn emit_inline_bool_edges(
        &mut self,
        expr: &V2Expr,
        terminal: bool,
        exits: [bool; 2],
        edge: &mut dyn FnMut(&mut Self, bool) -> Result<()>,
    ) -> Result<()> {
        let expr = expr.without_unsafe();
        let value = match self.try_eval_const_bool(expr) {
            Some(value) => Some(value),
            None => match self.try_fold_literal_cond(expr) {
                Some(value) => {
                    self.check_folded_cond(expr)?;
                    Some(value)
                }
                None => None,
            },
        };
        if let Some(value) = value {
            if exits[usize::from(value)] && self.edge_node_result != Some(value) {
                self.emit_const_result_node(value);
            }
            return edge(self, value);
        }
        match expr {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => {
                return self.emit_inline_bool_edges(
                    inner,
                    terminal,
                    [exits[1], exits[0]],
                    &mut |c, b| edge(c, !b),
                );
            }
            V2Expr::Binary {
                lhs,
                op: op @ (V2BinOp::And | V2BinOp::Or),
                rhs,
                ..
            } => {
                if self.try_fold_literal_cond(lhs) == Some(*op == V2BinOp::Or) {
                    self.check_folded_cond(rhs)?;
                }
                // The value that goes on to `rhs` reaches no arm yet.
                let go_on = usize::from(*op == V2BinOp::And);
                let mut lhs_exits = exits;
                lhs_exits[go_on] = false;
                return self.emit_inline_bool_edges(lhs, terminal, lhs_exits, &mut |c, b| {
                    if b == (*op == V2BinOp::And) {
                        c.emit_inline_bool_edges(rhs, terminal, exits, edge)
                    } else {
                        edge(c, b)
                    }
                });
            }
            _ => {}
        }

        // `Some(saved)` after a `run_functional` test: each edge first restores the stack object
        // (to `saved`, or to the entry object when `saved` is `None`).
        let (test, restore) =
            if let Some((_, receiver, args, span, change_icon)) = run_functional_test(expr) {
                let PreparedFunctional {
                    prim,
                    saved_stack_obj,
                    ..
                } = self.prepare_run_functional(receiver, args, span, change_icon)?;
                (prim, Some(saved_stack_obj))
            } else if let Some(test) = self.try_lower_simple_air_cond(expr)? {
                (test, None)
            } else {
                let local = self.fresh("cond");
                self.line(format!("let {local};"));
                self.emit_bool_into_local(expr, &local)?;
                (format!("{local} != 0"), None)
            };
        self.emit_test_edges(&test, restore.as_ref(), terminal, edge)
    }

    /// A helper's `return <cond>;` routing the caller's branch
    /// ([`Self::emit_inline_bool_edges`]): when a constant condition's arm exits the tree with a
    /// result (`return true;` / `return false;`, as `return h();` gives), a test node still
    /// leaves the condition as the last result, as a non-constant condition's test does and as
    /// a called tree's return would, not the result of the node before it. Ending an active
    /// action records that result (`release_use`).
    ///
    /// The node is left out when the node before already left the value
    /// ([`Self::last_node_result`]), and for any other arm: its own nodes, or the caller's code
    /// after the call, decide the last result (as they do after a call node). A raw block's
    /// layout keeps the test in every case. The test is `if 1 == 1 { <arm> }` for `true` and
    /// `if 1 == 0 { } <arm>` for `false`, so only the taken arm is emitted.
    pub(in crate::v2::lower) fn emit_inline_return_edges(
        &mut self,
        expr: &V2Expr,
        terminal: bool,
        arms: (&str, &str),
        edge: &mut dyn FnMut(&mut Self, bool) -> Result<()>,
    ) -> Result<()> {
        let value = match self.try_eval_const_bool(expr) {
            Some(value) => Some(value),
            None => match self.try_fold_literal_cond(expr) {
                Some(value) => {
                    self.check_folded_cond(expr)?;
                    Some(value)
                }
                None => None,
            },
        };
        let exits_with_result = |arm: &str| {
            arm.lines()
                .next()
                .is_some_and(|l| matches!(l.trim(), "return true;" | "return false;"))
        };
        let Some(value) = value else {
            // A constant leaf inside the chain (`temp[0] == 1 && false`) follows the same rule.
            self.edge_node_result = None;
            let exits = [exits_with_result(arms.1), exits_with_result(arms.0)];
            return self.emit_inline_bool_edges(expr, terminal, exits, edge);
        };
        let taken = if value { arms.0 } else { arms.1 };
        if !exits_with_result(taken) || self.last_node_result() == Some(value) {
            return edge(self, value);
        }
        if value {
            self.line("if 1 == 1 {".to_owned());
            self.em.indent();
            edge(self, true)?;
            self.em.dedent();
            self.line("}".to_owned());
        } else {
            self.line("if 1 == 0 {".to_owned());
            self.line("}".to_owned());
            edge(self, false)?;
        }
        Ok(())
    }

    /// A test node that leaves `value` as the last result and goes on to the next line on
    /// either exit: `if 1 == 1 { }` / `if 1 == 0 { }`. For a constant leaf of a short circuit
    /// whose arm exits the tree with a result: the test that decided the path before it left
    /// the opposite value.
    fn emit_const_result_node(&mut self, value: bool) {
        self.line(format!("if 1 == {} {{", u8::from(value)));
        self.line("}".to_owned());
        self.edge_node_result = Some(value);
    }

    /// The last result the node just emitted leaves on the straight-line path to the next
    /// line, when the text shows it: `true` after a cell assignment (Expression's assignments
    /// return true); the branch's polarity first thing in an `if <test> {` arm (a node branches on
    /// its result). `None` when unknown.
    fn last_node_result(&self) -> Option<bool> {
        let line = self
            .em
            .text()
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())?
            .trim();
        if is_cell_assignment(line) {
            return Some(true);
        }
        let test = line.strip_prefix("if ")?.strip_suffix(" {")?;
        if test.contains("&&") || test.contains("||") {
            return None;
        }
        Some(!test.starts_with('!'))
    }

    /// `if <test> { <true edge> } <false edge>` (or an `else` arm when not `terminal`); each
    /// edge first restores the stack object to `restore` when given.
    fn emit_test_edges(
        &mut self,
        test: &str,
        restore: Option<&StackRestore>,
        terminal: bool,
        edge: &mut dyn FnMut(&mut Self, bool) -> Result<()>,
    ) -> Result<()> {
        self.line(format!("if {test} {{"));
        self.em.indent();
        // The node's own result on each edge: its polarity, as `!` swaps the exits.
        let simple = restore.is_none() && !test.contains("&&") && !test.contains("||");
        let node_result = |edge: bool| simple.then_some(edge != test.starts_with('!'));
        if let Some(saved) = restore {
            self.emit_stack_restore(saved);
        }
        self.edge_node_result = node_result(true);
        edge(self, true)?;
        self.em.dedent();
        if terminal {
            self.line("}".to_owned());
        } else {
            let else_at = self.em.mark();
            self.line("} else {".to_owned());
            self.em.indent();
            let arm_at = self.em.mark();
            if let Some(saved) = restore {
                self.emit_stack_restore(saved);
            }
            self.edge_node_result = node_result(false);
            edge(self, false)?;
            self.em.dedent();
            if self.em.mark() == arm_at {
                self.em.truncate(else_at);
            }
            self.line("}".to_owned());
            return Ok(());
        }
        if let Some(saved) = restore {
            self.emit_stack_restore(saved);
        }
        self.edge_node_result = node_result(false);
        edge(self, false)?;
        Ok(())
    }

    pub(in crate::v2::lower) fn emit_return_bool_expr(&mut self, expr: &V2Expr) -> Result<()> {
        self.emit_return_bool_expr_after(expr, None)
    }

    /// [`Self::emit_return_bool_expr`] for `expr`, reached after the test before it left
    /// `last` (`Some(None)`: unknown) as the result; `None` for a whole `return` value. A
    /// constant right side of `&&` / `||` (`return temp[0] == 1 && false;`) leaves its own value
    /// as the tree's last result ([`Self::emit_const_result_node`]), as a non-constant one's
    /// test does, rather than the opposite result of the test before it.
    fn emit_return_bool_expr_after(
        &mut self,
        expr: &V2Expr,
        last: Option<Option<bool>>,
    ) -> Result<()> {
        if let Some(b) = self.try_eval_const_bool(expr) {
            if let Some(last) = last
                && last != Some(b)
            {
                self.emit_const_result_node(b);
            }
            self.line(if b {
                "return true;".to_owned()
            } else {
                "return false;".to_owned()
            });
            return Ok(());
        }
        match expr {
            V2Expr::Binary {
                lhs,
                op: V2BinOp::And,
                rhs,
                ..
            } => {
                // `!` swaps the test's exits, so the false exit still ends on `lhs`'s own result.
                if let Some(pos_lhs) = self.try_lower_simple_air_cond(lhs)? {
                    self.line(format!("if {} {{", swap_exits(&pos_lhs)));
                    self.em.indent();
                    self.line("return false;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.emit_return_bool_expr_after(rhs, Some(test_result(&pos_lhs, true)))
                } else {
                    let tmp = self.fresh("and");
                    self.line(format!("let {tmp} = 0;"));
                    self.emit_bool_into_local(lhs, &tmp)?;
                    self.line(format!("if {tmp} == 0 {{"));
                    self.em.indent();
                    self.line("return false;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.emit_return_bool_expr_after(rhs, Some(Some(false)))
                }
            }
            V2Expr::Binary {
                lhs,
                op: V2BinOp::Or,
                rhs,
                ..
            } => {
                if let Some(pos_lhs) = self.try_lower_simple_air_cond(lhs)? {
                    self.line(format!("if {pos_lhs} {{"));
                    self.em.indent();
                    self.line("return true;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.emit_return_bool_expr_after(rhs, Some(test_result(&pos_lhs, false)))
                } else {
                    let tmp = self.fresh("or");
                    self.line(format!("let {tmp} = 0;"));
                    self.emit_bool_into_local(lhs, &tmp)?;
                    self.line(format!("if {tmp} != 0 {{"));
                    self.em.indent();
                    self.line("return true;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.emit_return_bool_expr_after(rhs, Some(Some(false)))
                }
            }
            _ => {
                if let Some((negated, receiver, args, rspan, change_icon)) =
                    run_functional_test(expr)
                {
                    let PreparedFunctional {
                        prim,
                        saved_stack_obj,
                        ..
                    } = self.prepare_run_functional(receiver, args, rspan, change_icon)?;
                    let bang = if negated { "!" } else { "" };
                    self.line(format!("if {bang}{prim} {{"));
                    self.em.indent();
                    self.emit_stack_restore(&saved_stack_obj);
                    self.line("return true;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.emit_stack_restore(&saved_stack_obj);
                    self.line("return false;".to_owned());
                    return Ok(());
                }
                // `return a == b;` tests `a == b` itself and returns on its exits, so the last
                // result at each return is the test's own (a flipped `a != b` would invert it).
                if let Some(pos) = self.try_lower_simple_air_cond(expr)? {
                    self.line(format!("if {pos} {{"));
                    self.em.indent();
                    self.line("return true;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    self.line("return false;".to_owned());
                    Ok(())
                } else {
                    let tmp = self.fresh("ret");
                    self.line(format!("let {tmp} = 0;"));
                    self.emit_bool_into_local(expr, &tmp)?;
                    self.line(format!("if {tmp} != 0 {{"));
                    self.em.indent();
                    self.line("return true;".to_owned());
                    self.em.dedent();
                    self.line("} else {".to_owned());
                    self.em.indent();
                    self.line("return false;".to_owned());
                    self.em.dedent();
                    self.line("}".to_owned());
                    Ok(())
                }
            }
        }
    }
}
