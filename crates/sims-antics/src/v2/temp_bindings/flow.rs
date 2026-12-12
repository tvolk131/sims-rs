//! The flow walk over a binding's range: loop heads, frames and the path-sensitive written checks.

use super::*;

impl Flow<'_> {
    fn refuse(&self, at: Span, message: String) -> Result<()> {
        if self.dry {
            Ok(())
        } else {
            Err(Error::at(at, message))
        }
    }

    /// A guard ([`V2Stmt::Guard`]): a `MutexGuard`'s glue writes only its mutex word; an
    /// `on_drop` guard is refused in the range up front. Out of line, to keep the guard's
    /// temporaries out of [`Self::stmt`]'s recursive frame.
    #[inline(never)]
    fn guard(&mut self, s: &V2Stmt, holds: bool) -> Result<bool> {
        let V2Stmt::Guard {
            init: init @ GuardInit::TryLock { on_locked, .. },
            body,
            ..
        } = s
        else {
            return Ok(false);
        };
        let fx = Effect::of(&init.exprs(), self.name);
        let at = self.head(&fx, holds)?;
        let scope = self.block(body, at)?;
        match on_locked {
            OnLocked::Else(alt) => {
                self.block(alt, at)?;
                Ok(scope)
            }
            OnLocked::Try => Ok(scope),
            OnLocked::IfLet(alt) => {
                let other = self.block(alt, at)?;
                Ok(scope && other)
            }
        }
    }

    pub(super) fn block(&mut self, list: &[V2Stmt], mut holds: bool) -> Result<bool> {
        for s in list {
            holds = self.stmt(s, holds)?;
        }
        Ok(holds)
    }

    /// Checks the reads of the expressions evaluated at the head of a statement, and returns
    /// whether the register holds the value after them.
    fn head(&mut self, fx: &Effect, holds: bool) -> Result<bool> {
        let (name, k) = (self.name, self.k);
        if let Some(at) = fx.read
            && !holds
        {
            self.refuse(
                at,
                format!(
                    "'{name}' is read where temp[{k}] may no longer hold it (a call, raw block or another store since its last store may have written the register): store it again first, or write 'temp[{k}]' without the binding"
                ),
            )?;
        }
        if let Some(at) = fx.late {
            self.refuse(
                at,
                format!(
                    "'{name}' is read after a call of the same statement, which may write temp[{k}] first: read it into a statement of its own first"
                ),
            )?;
        }
        if let Some(at) = fx.aliased {
            self.refuse(
                at,
                format!(
                    "'&mut {name}' hands the call temp[{k}] itself, which the call may write before it reads '{name}' through it: pass a variable of its own ('let mut v = {name};'), or write '&mut temp[{k}]' without the binding"
                ),
            )?;
        }
        if fx.leaves {
            // A diverging branch may leave any frame, through any path.
            for f in &mut self.frames {
                f.breaks = false;
                f.continues = false;
            }
        }
        Ok(fx.stored || holds && fx.clobber.is_none())
    }

    fn stmt(&mut self, s: &V2Stmt, holds: bool) -> Result<bool> {
        let name = self.name;
        // `temps(..)` and `.add_index(n)` write their words before the statement runs: a
        // word other than the name itself at its place overwrites the register.
        let holds = holds
            && !temp_args::staged_words(s).iter().any(|(i, v)| {
                *i == usize::from(self.k) && !matches!(v, V2Expr::Ident(_, n) if n == name)
            });
        match s {
            V2Stmt::Let { init, temp, .. } => {
                let fx = Effect::of(&[init], name);
                let after = self.head(&fx, holds)?;
                Ok(after && *temp != Some(self.k))
            }
            V2Stmt::LetUninit { .. } => Ok(holds),
            V2Stmt::Assign {
                target, op, value, ..
            } => {
                let sets_name =
                    *op == V2AssignOp::Set && matches!(target, V2Expr::Ident(_, n) if n == name);
                if sets_name {
                    // `name = value;`: the store comes after the value, calls and all.
                    self.head(&Effect::of(&[value], name), holds)?;
                    return Ok(true);
                }
                let mut fx = Effect::of(&[target, value], name);
                // Through a computed index, or a reference (an inline helper's `&mut`
                // parameter may be a caller's temp).
                if literal_temp(target) == Some(None) || matches!(target, V2Expr::Deref { .. }) {
                    fx.clobber = fx.clobber.or(Some(target.span()));
                }
                self.head(&fx, holds)
            }
            V2Stmt::Expr { expr, .. } => {
                let fx = Effect::of(&[expr], name);
                self.head(&fx, holds)
            }
            V2Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    let fx = Effect::of(&[v], name);
                    self.head(&fx, holds)?;
                }
                Ok(true)
            }
            V2Stmt::ReturnError { .. } => Ok(true),
            V2Stmt::Break { label, .. } => {
                if let Some(f) = self.frame(label.as_deref()) {
                    f.breaks &= holds;
                }
                Ok(true)
            }
            V2Stmt::Continue { label, .. } => {
                if let Some(f) = self.frame(label.as_deref()) {
                    f.continues &= holds;
                }
                Ok(true)
            }
            V2Stmt::RawAir { .. } => Ok(false),
            // A `MutexGuard`'s glue writes only its mutex word; an `on_drop` guard is refused
            // in the range up front. `drop(g)` may run an `on_drop` closure here, whose calls
            // may write the register.
            V2Stmt::Guard { .. } => self.guard(s, holds),
            // `defuse()` runs nothing, and a `MutexGuard`'s `drop` only stores to its word.
            V2Stmt::Release { defuse, mutex, .. } => Ok(holds && (*defuse || *mutex)),
            V2Stmt::Block { label, body, .. } => {
                let label = (!label.is_empty()).then(|| label.clone());
                self.frames.push(Frame {
                    label,
                    is_loop: false,
                    breaks: true,
                    continues: true,
                });
                let out = self.block(body, holds);
                let f = self.frames.pop().expect("pushed");
                Ok(out? && f.breaks)
            }
            V2Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                let fx = Effect::of(&[cond], name);
                let at = self.head(&fx, holds)?;
                let edge = written_edge(cond, name);
                // A failed fail-if-missing read keeps the register ([`test_edges`]).
                let (t, f) = test_edges(cond, name, holds);
                let a = self.block(then_body, at || edge == Some(true) || t)?;
                let b = self.block(else_body, at || edge == Some(false) || f)?;
                Ok(a && b)
            }
            V2Stmt::IfLetSome {
                init,
                then_body,
                else_body,
                ..
            } => {
                let fx = Effect::of(&[init], name);
                let at = self.head(&fx, holds)?;
                let a = self.block(then_body, at)?;
                let b = self.block(else_body, at)?;
                Ok(a && b)
            }
            V2Stmt::LetSome {
                init, else_body, ..
            } => {
                let fx = Effect::of(&[init], name);
                let at = self.head(&fx, holds)?;
                self.block(else_body, at)?;
                Ok(at)
            }
            V2Stmt::Match {
                scrutinee, arms, ..
            } => {
                let fx = Effect::of(&[scrutinee], name);
                let at = self.head(&fx, holds)?;
                let mut out = at;
                for arm in arms {
                    out &= self.block(&arm.body, at)?;
                }
                Ok(out)
            }
            V2Stmt::While {
                cond, body, label, ..
            } => {
                let edge = written_edge(cond, name);
                self.looped(
                    holds,
                    label,
                    LoopHead {
                        exprs: &[cond],
                        steps_write: false,
                        edge,
                    },
                    body,
                    None,
                )
            }
            V2Stmt::ForEach {
                iter,
                body,
                else_body,
                label,
                ..
            } => {
                let steps_write = match iter {
                    ForEachIter::Range { temp, .. } => *temp == Some(self.k),
                    _ => true,
                };
                let exprs = iter.exprs();
                let head = LoopHead {
                    exprs: &exprs,
                    steps_write,
                    edge: None,
                };
                self.looped(holds, label, head, body, else_body.as_deref())
            }
        }
    }

    /// The innermost loop (`continue`, or an unlabelled `break`) or the frame carrying
    /// `label`. `None` when the jump leaves the live range, which then imposes nothing.
    fn frame(&mut self, label: Option<&str>) -> Option<&mut Frame> {
        match label {
            Some(l) => self
                .frames
                .iter_mut()
                .rev()
                .find(|f| f.label.as_deref() == Some(l)),
            None => self.frames.iter_mut().rev().find(|f| f.is_loop),
        }
    }

    /// A loop: its [`LoopHead`], then its body, until the state at the head settles.
    fn looped(
        &mut self,
        entry: bool,
        label: &Option<String>,
        LoopHead {
            exprs,
            steps_write,
            edge,
        }: LoopHead<'_>,
        body: &[V2Stmt],
        else_body: Option<&[V2Stmt]>,
    ) -> Result<bool> {
        let fx = Effect::of(exprs, self.name);
        let pass = |this: &mut Self, top: bool, dry: bool| -> Result<(bool, bool, Frame)> {
            let dry = this.dry || dry;
            let was = std::mem::replace(&mut this.dry, dry);
            let res = (|| {
                let head = this.head(&fx, top)? && !steps_write;
                this.frames.push(Frame {
                    label: label.clone(),
                    is_loop: true,
                    breaks: true,
                    continues: true,
                });
                let out = this.block(body, head || edge == Some(true));
                let f = this.frames.pop().expect("pushed");
                Ok((head, out?, f))
            })();
            this.dry = was;
            res
        };
        let (_, out, f) = pass(self, entry, true)?;
        let top = entry && out && f.continues;
        let (head, _, f) = pass(self, top, false)?;
        let head = head || edge == Some(false);
        let exhausted = match else_body {
            Some(e) => self.block(e, head)?,
            None => head,
        };
        Ok(exhausted && f.breaks)
    }
}
