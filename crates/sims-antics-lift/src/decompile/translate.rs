//! The statement translator: raw fallbacks, blocks, statements and loops.

use super::*;

pub(super) struct Translator<'a> {
    pub(super) model: &'a Model,
    pub(super) plan: &'a Plan,
    pub(super) tree: &'a TreeModel,
    pub(super) sim: bool,
    /// `#[context(inherit)]`: the runner's cells are `me.*` and the stack object's
    /// `stack_obj.*`; `self` and `sim` are not written.
    pub(super) inherit: bool,
    /// Pre-order index of the next statement.
    pub(super) next_id: usize,
    /// Pending raw lines, merged into one `raw { ... }` block.
    pub(super) raw: Vec<String>,
    pub(super) raw_count: usize,
    /// A `while random(..)` loop was written `loop { random(..); .. }`: the tree takes
    /// `loop_draws = break`.
    pub(super) loop_draws: bool,
    pub(super) ranges: &'a mut Vec<StmtRange>,
    pub(super) loop_depth: usize,
    /// Inside an `animate(...) |event| { ... }` handler, where `param[0]` is `event`.
    pub(super) in_handler: bool,
    /// How many animation handlers enclose the statement being written.
    pub(super) handler_depth: usize,
    /// The labelled loops and blocks being written, innermost last, each with the
    /// [`handler_depth`](Self::handler_depth) it sits at (a jump may not leave a handler).
    pub(super) labels: Vec<(String, usize)>,
    /// The labels written raw code jumps to: the construct each names must go raw with it,
    /// since a label does not reach into a `raw { }` block.
    pub(super) raw_escapes: BTreeSet<String>,
    /// The local the tree's first statement saves `stack_obj` into, when that save exists
    /// only for `for` loops to restore from (v2 writes its own save for them), and how many
    /// loops restore from it.
    pub(super) hoisted_save: Option<(i16, usize)>,
    /// How many of those loops were written as `for` loops (each consumes its restore).
    pub(super) hoisted_used: usize,
    /// Whether a comparison of two literals was written (see [`Plan::keep_literal_compares`]).
    pub(super) literal_compare: std::cell::Cell<bool>,
    /// The binding of the innermost `for p in lot.sims()` (`None` outside one, or inside
    /// a `lot.objects()` loop nested in it).
    pub(super) sims_loop: Option<String>,
    /// The binding of the innermost `for` loop whose cursor is `stack_obj` itself: inside it,
    /// the stack object's cells are the binding's (`o.data[i]`, `p.person[i]`).
    pub(super) cursor: Option<String>,
    /// How many `for` loops enclose the statement being written.
    pub(super) for_depth: usize,
    /// Number of leading frame slots declared for builtins with named local operands.
    pub(super) named_locals: u16,
    /// The named locals declared `ObjectId`: the frame words a type test reads as its object
    /// ([`type_test_locals`]), unless the tree is in [`Plan::i16_locals`].
    pub(super) object_locals: BTreeSet<i16>,
    /// The tree names its locals although it is written without the extra idioms (see
    /// [`Plan::unname_locals`]).
    pub(super) plain_names: bool,
    /// Whether an extra idiom was written (see [`Translator::extra`]).
    pub(super) extras: std::cell::Cell<bool>,
    /// Whether `if` arms were merged (see [`Translator::merge_arms`]).
    pub(super) merged: bool,
    /// Whether a temps call to a tree with arguments was named (see [`Plan::keep_temps_raw`]).
    pub(super) temps_named: std::cell::Cell<bool>,
    /// Whether a wave 2 spelling was written (see [`Translator::wave2`]).
    pub(super) wave2_used: std::cell::Cell<bool>,
    /// Whether a wave 3 spelling was written (see [`Translator::wave3`]).
    pub(super) wave3_used: std::cell::Cell<bool>,
    /// Whether an unnamed local was read or written as `local[N]` (see
    /// [`Translator::local_word`]).
    pub(super) local_read: std::cell::Cell<bool>,
    /// Whether an unnamed local was written as `local[N]`.
    pub(super) local_write: std::cell::Cell<bool>,
    /// A Sim tree that assigns `stack_obj`: the stack object's cells are written
    /// `stack_obj.attr[i]` / `stack_obj.slot[i]` (the same operands), since `self` would
    /// name another object after the assignment (lint `stack_obj_clobber_after_self`).
    pub(super) stack_moves: bool,
    /// Whether a `for` loop was written with `stack_obj` as its cursor (the zero-local form,
    /// [`Translator::for_each_loop`]): see [`Generated::stack_for_clash`].
    pub(super) stack_for: bool,
    /// The statement being written (its pre-order index), or [`OUTSIDE_STMTS`]: whose
    /// switches the idiom gates read ([`Plan::stmt_drops`]).
    pub(super) cur: std::cell::Cell<usize>,
    /// The statements an idiom gate refused for the tree's own switches
    /// ([`Generated::refused`]).
    pub(super) refused: std::cell::RefCell<BTreeSet<usize>>,
    /// The statements that left out a primitive's `padN:` bytes ([`Self::pads`]).
    pub(super) pads_omitted: std::cell::RefCell<BTreeSet<usize>>,
}

/// The person word `fame` names.
pub(super) const FAME: i16 = 81;

/// Clear Motive Changes' operands (opcode 29), as the lowering writes them.
pub(super) const CLEAR_MOTIVE_CHANGES: [u8; 8] = [0, 0, 0, 1, 0, 0, 0, 0];

/// PR I-4's `padN: 0xNN` options: one per operand byte that differs from what the call
/// writes without them, in byte order.
pub(super) fn pad_bytes(operands: &[u8; 8], base: &[u8; 8]) -> Vec<(usize, u8)> {
    (0..8)
        .filter(|&i| operands[i] != base[i])
        .map(|i| (i, operands[i]))
        .collect()
}

impl Translator<'_> {
    /// Whether a primitive writes the `padN:` bytes it has (asked only when it has some).
    /// The VM reads none of them (`apply_operand_pad` refuses any other), so behavioral
    /// mode leaves them out unless they make the tree identical ([`Plan::keep_pads`]), and,
    /// once the lift converges, only where they were left out then ([`Plan::settled_pads`]).
    /// Strict mode compares bytes and keeps them.
    pub(super) fn pads(&self) -> bool {
        let id = self.tree.id;
        let cur = self.cur.get();
        if !self.model.behavioral
            || self.plan.keep_pads.contains(&id)
            || self
                .plan
                .settled_pads
                .as_ref()
                .is_some_and(|settled| !settled.get(&id).is_some_and(|stmts| stmts.contains(&cur)))
        {
            return true;
        }
        self.pads_omitted.borrow_mut().insert(cur);
        false
    }

    /// Whether the extra idioms are on for this tree, noting that one is written. These are
    /// the PR E spellings (`match`, `inc_lt` / `dec_gt`, `param[n]`, `self.slot[i]`,
    /// `p.person[i]` / `p.kind`, `run_functional`, `set_dynamic_sprite`,
    /// `push_interaction(object: ..)`, the padded `notify_out_of_idle()`). Some lower
    /// differently from the original (`run_functional` and `p.person` restore `stack_obj`),
    /// and one the checker cannot prove would cost the whole tree its style, so a tree that
    /// is not proven with them is retried without them before it moves down a style.
    pub(super) fn extra(&self) -> bool {
        if self.dropped(DROP_EXTRAS) {
            return false;
        }
        self.extras.set(true);
        true
    }

    /// Whether the statement being written is written without `drop` ([`DROP_WAVE3`] ..).
    /// A statement the tree's own switches refuse is noted, for [`restore_idioms`].
    pub(super) fn dropped(&self, drop: u8) -> bool {
        let cur = self.cur.get();
        let restored = self
            .plan
            .restored
            .get(&self.tree.id)
            .and_then(|r| r.get(&cur));
        match restored {
            Some(drops) => drops & drop != 0,
            None if self.plan.tree_drops(self.tree.id) & drop != 0 => {
                if cur != OUTSIDE_STMTS {
                    self.refused.borrow_mut().insert(cur);
                }
                true
            }
            None => false,
        }
    }

    /// [`Self::extra`] for the wave 2 spellings (`?`, joined arms, `.remove()`,
    /// `set_to_next` into a cell, `find_best_object` and dialogs as conditions, the
    /// definition and job cells, `create_object`, icon locals, relationship values, motive
    /// changes, named temps calls), noting that one is written. A tree one of them breaks is
    /// written without all of them ([`Plan::drop_wave2`]) before it loses the older extras.
    pub(super) fn wave2(&self) -> bool {
        if self.dropped(DROP_WAVE2) || !self.extra() {
            return false;
        }
        self.wave2_used.set(true);
        true
    }

    /// Whether this tree may use the wave 3 spellings (the temp-indexed, neighbor and
    /// advertisement cells PR I-4 named), noting that one is written. They sit under the
    /// wave 2 switch: a tree one of them breaks is written without them
    /// ([`Plan::drop_wave3`]) before it loses the wave 2 spellings.
    pub(super) fn wave3(&self) -> bool {
        if self.dropped(DROP_WAVE3) || !self.wave2() {
            return false;
        }
        self.wave3_used.set(true);
        true
    }

    pub(super) fn flush_raw(&mut self, out: &mut Out) {
        let lines = std::mem::take(&mut self.raw);
        write_raw_block(out, &lines);
    }

    pub(super) fn forced_raw(&self, id: usize) -> bool {
        self.plan
            .raw_stmts
            .get(&self.tree.id)
            .is_some_and(|s| s.contains(&id))
    }

    /// The lifted `.air` lines of statement `s` (a compound statement up to its `}`).
    fn lifted_lines(&self, s: &Stmt) -> Vec<String> {
        let lifted = &self.tree.lifted;
        let first = stmt_span_line(s).saturating_sub(1);
        let Some(head) = lifted.get(first) else {
            return Vec::new();
        };
        let indent = head.len() - head.trim_start().len();
        let mut end = first;
        if head.trim_end().ends_with('{') {
            for (i, l) in lifted.iter().enumerate().skip(first + 1) {
                let li = l.len() - l.trim_start().len();
                let t = l.trim();
                if li == indent && t.starts_with('}') && !t.ends_with('{') {
                    end = i;
                    break;
                }
            }
        }
        let lines: Vec<&str> = lifted[first..=end].iter().map(String::as_str).collect();
        dedent(&lines)
    }

    /// Writes statement `s` (statement `id`) raw. Whatever its own translation left out of
    /// it is not written, so its statements' pad omissions are forgotten
    /// ([`Generated::pads_omitted`]).
    fn emit_raw(&mut self, id: usize, s: &Stmt) {
        let end = id + count_stmts(std::slice::from_ref(s));
        self.pads_omitted
            .borrow_mut()
            .retain(|stmt| !(id..end).contains(stmt));
        let mut lines = self.lifted_lines(s);
        if lines.iter().any(|l| l.contains("bcon[")) && self.extra() {
            lines = lines.iter().map(|l| self.model.name_bcons(l)).collect();
        }
        self.raw.extend(lines);
        self.raw_count += 1;
        self.raw_escapes.extend(escaped_labels(s));
    }

    /// Writes labelled construct `s` (statement `id`) with `write`, which writes its head,
    /// body and `}` inside the label's scope; writes `s` raw instead when raw code inside
    /// jumps to the label.
    fn labelled(
        &mut self,
        id: usize,
        s: &Stmt,
        label: &str,
        out: &mut Out,
        write: impl FnOnce(&mut Self, &mut Out),
    ) {
        self.flush_raw(out);
        let lines = out.lines.len();
        let indent = out.indent;
        let ranges = self.ranges.len();
        let raw_count = self.raw_count;
        let hoisted_used = self.hoisted_used;
        let escapes = self.raw_escapes.clone();
        self.labels.push((label.to_owned(), self.handler_depth));
        write(self, out);
        self.labels.pop();
        if self.raw_escapes.contains(label) {
            out.lines.truncate(lines);
            out.indent = indent;
            self.ranges.truncate(ranges);
            self.raw_count = raw_count;
            self.hoisted_used = hoisted_used;
            self.raw_escapes = escapes;
            self.raw.clear();
            self.next_id = id + count_stmts(std::slice::from_ref(s));
            self.emit_raw(id, s);
        }
    }

    /// Whether `panic!()` (and `f(..)?`) may stand for `return error;` here. In an
    /// animation's event handler, a closure, only with no cleanup around it: there the two
    /// expand byte for byte the same (#532), and the `for` loops' `stack_obj` restores are
    /// the cleanups a lift writes.
    pub(super) fn may_panic(&self) -> bool {
        !self.in_handler || (self.for_depth == 0 && self.wave3())
    }

    /// `break 'label;` / `continue 'label;` when v2 can jump there from here.
    pub(super) fn labelled_jump(&self, keyword: &str, label: &str) -> Option<String> {
        let &(_, depth) = self.labels.iter().rev().find(|(l, _)| l == label)?;
        (depth == self.handler_depth).then(|| format!("{keyword} '{label};"))
    }

    pub(super) fn block(&mut self, body: &[Stmt], out: &mut Out) {
        let outer = self.cur.get();
        let mut i = 0;
        while i < body.len() {
            // The idioms a statement writes (or a run of statements folded into one) are
            // switched by the first statement's own switches.
            self.cur.set(self.next_id);
            if let Some(used) = self.for_each_loop(&body[i..], out) {
                i += used;
                continue;
            }
            if let Some(used) = self.value_builtin(&body[i..], out) {
                i += used;
                continue;
            }
            if let Some(used) = self.pair(&body[i..], out) {
                i += used;
                continue;
            }
            self.stmt(&body[i], out);
            i += 1;
        }
        self.cur.set(outer);
    }

    /// Records the output lines `start..` as idiomatic statement `id`.
    pub(super) fn record(&mut self, id: usize, start: usize, out: &Out) {
        self.ranges.push(StmtRange {
            start,
            end: out.lines.len().saturating_sub(1),
            tree: self.tree.id,
            stmt: id,
        });
    }

    pub(super) fn stmt(&mut self, s: &Stmt, out: &mut Out) {
        let id = self.next_id;
        self.next_id += 1;
        let skip_children = |me: &mut Self| me.next_id = id + count_stmts(std::slice::from_ref(s));
        if self.forced_raw(id) {
            self.emit_raw(id, s);
            skip_children(self);
            return;
        }
        match s {
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                if self.try_dialog(id, cond, then_body, else_body, out) {
                    return;
                }
                if self.random_test(id, s, cond, then_body, else_body, out) {
                    return;
                }
                if self.match_chain(id, s, out) {
                    return;
                }
                if self.return_compare(id, cond, then_body, else_body, out) {
                    return;
                }
                // `if !f(..) { panic!(); }` is `f(..)?;`: v2 lowers both to the same test
                // with the same error exit. With the other arm a plain return,
                // `if f(..) { return X; } else { panic!(); }` is `f(..)?; return X;`.
                let is_error = |body: &[Stmt]| {
                    matches!(
                        body,
                        [Stmt::Return {
                            target: Target::Error,
                            ..
                        }]
                    )
                };
                let after = if else_body.is_empty() && is_error(then_body) {
                    Some((true, None))
                } else if is_error(then_body) {
                    single_return(else_body).map(|r| (true, Some(r)))
                } else if is_error(else_body) {
                    single_return(then_body).map(|r| (false, Some(r)))
                } else {
                    None
                };
                if let Some((negated, then)) = after
                    && self.may_panic()
                    && (id + 1..id + count_stmts(std::slice::from_ref(s)))
                        .all(|c| !self.forced_raw(c))
                    && let Some(c) = self.cond(cond)
                    && let Some(call) = (if negated {
                        c.strip_prefix('!')
                    } else {
                        Some(c.as_str())
                    })
                    .filter(|t| is_call_text(t))
                    && self.wave2()
                {
                    self.flush_raw(out);
                    let start = out.lines.len();
                    out.line(format!("{call}?;"));
                    if let Some(r) = then {
                        out.line(format!("return {r};"));
                    }
                    skip_children(self);
                    self.record(id, start, out);
                    return;
                }
                if self.assert_guard(id, cond, then_body, else_body, out) {
                    return;
                }
                let Some(c) = self.cond(cond) else {
                    self.emit_raw(id, s);
                    skip_children(self);
                    return;
                };
                self.flush_raw(out);
                let start = out.lines.len();
                out.line(format!("if {c} {{"));
                self.if_rest(id, start, then_body, else_body, out);
                self.merge_arms(id, start, out);
            }
            // `while random(..) { B }`: Random Number never branches false, so the loop is
            // `loop { random(..); B }` (and `while !random(..)` never runs its body).
            Stmt::While {
                cond, body, label, ..
            } if let Some((negated, call)) = self.random_head(cond) => {
                if negated {
                    self.flush_raw(out);
                    let start = out.lines.len();
                    out.line(format!("{call};"));
                    self.record(id, start, out);
                    skip_children(self);
                    return;
                }
                let head = format!("{call};");
                match label {
                    Some(l) => self.labelled(id, s, l, out, |me, out| {
                        me.write_loop(id, body, Some(l), Some(&head), out);
                    }),
                    None => self.write_loop(id, body, None, Some(&head), out),
                }
            }
            Stmt::While {
                cond, body, label, ..
            } => match label {
                Some(l) => self.labelled(id, s, l, out, |me, out| {
                    me.write_while(id, s, cond, body, Some(l), out);
                }),
                None => self.write_while(id, s, cond, body, None, out),
            },
            Stmt::Loop { body, label, .. } => match label {
                Some(l) => self.labelled(id, s, l, out, |me, out| {
                    me.write_loop(id, body, Some(l), None, out);
                }),
                None => self.write_loop(id, body, None, None, out),
            },
            Stmt::Block { body, label, .. } => self.labelled(id, s, label, out, |me, out| {
                let start = out.lines.len();
                out.line(format!("'{label}: {{"));
                out.indent += 1;
                me.block(body, out);
                me.flush_raw(out);
                out.indent -= 1;
                out.line("}");
                me.record(id, start, out);
            }),
            _ => match self.simple(s) {
                Some(text) => {
                    self.flush_raw(out);
                    let start = out.lines.len();
                    out.line(text);
                    self.record(id, start, out);
                }
                None => self.emit_raw(id, s),
            },
        }
    }

    /// `if c { B } else { panic!(); }`, statement `id`, as `assert!(c);` and then `B` (v3.2):
    /// v2 reads `assert!(c);` as `if c {} else { panic!(); }`, so the test is the same node
    /// with the same error exit, and `B` follows its true exit as before (see
    /// [`Self::assert_test`] for the shapes). Its statements keep their ids.
    fn assert_guard(
        &mut self,
        id: usize,
        cond: &Condition,
        then_body: &[Stmt],
        else_body: &[Stmt],
        out: &mut Out,
    ) -> bool {
        let Some((test, rest, rest_first)) = self.assert_test(id, cond, then_body, else_body)
        else {
            return false;
        };
        self.flush_raw(out);
        let start = out.lines.len();
        if is_call_text(&test) {
            out.line(format!("{test}?;"));
        } else {
            out.line(format!("assert!({test});"));
        }
        self.next_id = rest_first;
        self.block(rest, out);
        self.flush_raw(out);
        self.next_id = id + 1 + count_stmts(then_body) + count_stmts(else_body);
        self.record(id, start, out);
        true
    }

    /// The check `if c { B } else { panic!(); }` (statement `id`) makes, the arm that follows
    /// it and that arm's first statement id, when the `if` is written `assert!(test);` and
    /// then that arm ([`Self::assert_guard`]):
    /// - `if c { B } else { panic!(); }` tests `c`;
    /// - `if !c { panic!(); } else { B }` tests `c` too (`assert!(c)` is the `!`'s node with
    ///   its exits swapped back);
    /// - `if f(..) { panic!(); } else { B }` tests `!f(..)`: `!` swaps the call's exits.
    ///
    /// `B` may be empty, a return, or any block. A test that is a call is written `f(..)?;`,
    /// as the `?` above writes it (`assert!(f(..))` is `f(..)?;`). Not where `panic!()` may
    /// not stand for the error exit ([`Self::may_panic`]), nor with the error exit forced
    /// raw, nor without the wave 3 spellings ([`Self::wave3`]), nor where the negated test would need parentheses (`!(a == b)`,
    /// `!(!x.is_empty())`): the `if` reads better there.
    pub(super) fn assert_test<'s>(
        &self,
        id: usize,
        cond: &Condition,
        then_body: &'s [Stmt],
        else_body: &'s [Stmt],
    ) -> Option<(String, &'s [Stmt], usize)> {
        let is_error = |body: &[Stmt]| {
            matches!(
                body,
                [Stmt::Return {
                    target: Target::Error,
                    ..
                }]
            )
        };
        // Pre-order ids: the `then` arm's statements follow `id`, then the `else` arm's.
        let (negated, rest, rest_first, error_id) = match (is_error(then_body), is_error(else_body))
        {
            (false, true) => (false, then_body, id + 1, id + 1 + count_stmts(then_body)),
            (true, false) => (true, else_body, id + 2, id + 1),
            _ => return None,
        };
        if !self.may_panic() || self.forced_raw(error_id) {
            return None;
        }
        let test = match (negated, cond) {
            (false, c) => self.cond(c)?,
            (true, Condition::Not(inner)) => self.cond(inner)?,
            (true, c) => Some(self.cond(&Condition::Not(Box::new(c.clone())))?)
                .filter(|t| !t.starts_with("!("))?,
        };
        // Last, as it notes the spelling written: the chain fold asks too (`chains.rs`), so a
        // tree without the wave 3 spellings keeps its `else if`.
        self.wave3().then_some((test, rest, rest_first))
    }

    /// `if [!]random(..) { A } else { B }`, statement `id`: Random Number never takes its false
    /// branch (it draws or faults, `crates/sims-vm/src/primitives/random.rs`), so the test is
    /// the draw as a statement, `random(&mut place, n);`, and the branch it takes, `A` (`B`
    /// when negated). The other branch is dead code and goes: its error exit or return is what
    /// the original compiler wrote there (`?` on a draw is refused), and a strict lift, which
    /// compares those bytes, proves the tree with `dead_false = error` or keeps it raw.
    fn random_test(
        &mut self,
        id: usize,
        s: &Stmt,
        cond: &Condition,
        then_body: &[Stmt],
        else_body: &[Stmt],
        out: &mut Out,
    ) -> bool {
        let Some((negated, call)) = self.random_head(cond) else {
            return false;
        };
        self.flush_raw(out);
        let start = out.lines.len();
        out.line(format!("{call};"));
        self.record(id, start, out);
        let end = id + count_stmts(std::slice::from_ref(s));
        if negated {
            self.next_id = id + 1 + count_stmts(then_body);
            self.block(else_body, out);
        } else {
            self.next_id = id + 1;
            self.block(then_body, out);
        }
        self.next_id = end;
        true
    }

    /// `cond` as a draw `random(&mut place, n)` (`Random Number`), and whether it is negated.
    fn random_head(&self, cond: &Condition) -> Option<(bool, String)> {
        let (negated, prim) = match cond {
            Condition::Primitive { prim, .. } => (false, prim),
            Condition::Not(inner) => match inner.as_ref() {
                Condition::Primitive { prim, .. } => (true, prim),
                _ => return None,
            },
            _ => return None,
        };
        if !matches!(unpadded(prim), PrimitiveCall::Random { .. }) {
            return None;
        }
        Some((negated, self.builtin(prim)?))
    }

    /// `while` statement `id` (or an animation's handler loop), `'label:` when it has one.
    fn write_while(
        &mut self,
        id: usize,
        s: &Stmt,
        cond: &Condition,
        body: &[Stmt],
        label: Option<&str>,
        out: &mut Out,
    ) {
        let skip_children = |me: &mut Self| me.next_id = id + count_stmts(std::slice::from_ref(s));
        let animate = self.animate_loop(cond, body.is_empty());
        let handler = animate.is_some();
        let header = match animate {
            Some((chain, event_local)) if body.is_empty() => {
                self.flush_raw(out);
                let start = out.lines.len();
                let play = match event_local {
                    Some(loc) => format!("{chain}.play(&mut {loc});"),
                    None => format!("{chain}.play();"),
                };
                out.line(play);
                self.record(id, start, out);
                return;
            }
            Some(_) if label.is_some() => {
                self.emit_raw(id, s);
                skip_children(self);
                return;
            }
            // A handler names its events by the tree's first argument word (flag 0x20 clear:
            // `animate_loop` declines a handler whose events go to a local).
            Some((chain, _)) => format!("for event in {chain}.event_param() {{"),
            None => match self.cond(cond) {
                Some(c) => match label {
                    Some(l) => format!("'{l}: while {c} {{"),
                    None => format!("while {c} {{"),
                },
                None => {
                    self.emit_raw(id, s);
                    skip_children(self);
                    return;
                }
            },
        };
        self.flush_raw(out);
        let start = out.lines.len();
        out.line(header);
        out.indent += 1;
        self.loop_depth += 1;
        let outer_handler = self.in_handler;
        self.in_handler |= handler;
        self.handler_depth += usize::from(handler);
        self.block(body, out);
        self.handler_depth -= usize::from(handler);
        self.in_handler = outer_handler;
        self.loop_depth -= 1;
        self.flush_raw(out);
        out.indent -= 1;
        out.line("}");
        // A handler that never reads its event binds none.
        if handler
            && !out.lines[start + 1..]
                .iter()
                .any(|l| super::plan::names_word(l, "event"))
        {
            out.lines[start] = out.lines[start].replacen("for event in", "for _ in", 1);
        }
        self.record(id, start, out);
    }

    /// `loop` statement `id`, `'label:` when it has one; `head` is a first statement of its
    /// own the body runs after (a `while random(..)` loop's draw).
    fn write_loop(
        &mut self,
        id: usize,
        body: &[Stmt],
        label: Option<&str>,
        head: Option<&str>,
        out: &mut Out,
    ) {
        self.flush_raw(out);
        // A primitive whose true branch is itself: the original's own loop (a
        // breakpoint trap, for one), which runs until the VM errors the object out.
        // A comparison with both branches back to itself (`if dec_gt(..) {}`) loops
        // the same way; a comparison never yields.
        let self_compare = |c: &Condition| match c {
            Condition::Compare { .. } => true,
            Condition::Not(c) => matches!(c.as_ref(), Condition::Compare { .. }),
            _ => false,
        };
        let allow = match body {
            _ if head.is_some() => None,
            [
                Stmt::Primitive {
                    prim,
                    branches: None,
                    ..
                },
            ] => {
                out.line(if matches!(unpadded(prim), PrimitiveCall::Breakpoint { .. }) {
                        "// antics-lint: allow(unbounded_loop_without_yield): the original's breakpoint loops on itself"
                    } else {
                        "// antics-lint: allow(unbounded_loop_without_yield): the original's node loops on itself"
                    });
                Some(out.lines.len() - 1)
            }
            [
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                },
            ] if then_body.is_empty() && else_body.is_empty() && self_compare(cond) => {
                out.line(
                        "// antics-lint: allow(unbounded_loop_without_yield): the original's node loops on itself",
                    );
                Some(out.lines.len() - 1)
            }
            _ => None,
        };
        let start = out.lines.len();
        out.line(match label {
            Some(l) => format!("'{l}: loop {{"),
            None => "loop {".to_owned(),
        });
        out.indent += 1;
        if let Some(head) = head {
            // The draw's dead false branch left the original's loop: the tree's header says so.
            self.loop_draws = true;
            out.line(head);
        }
        self.loop_depth += 1;
        self.block(body, out);
        self.loop_depth -= 1;
        self.flush_raw(out);
        out.indent -= 1;
        out.line("}");
        // Lint does not look inside a raw body, so an allow over one suppresses
        // nothing (`stale_lint_allow`): it stays a plain comment, on the same line
        // (statement ranges count lines).
        if let Some(at) = allow
            && out.lines[at + 1..].iter().any(|l| l.trim() == "raw {")
        {
            out.lines[at] = out.lines[at].replacen(
                "antics-lint: allow(unbounded_loop_without_yield): the",
                "The",
                1,
            );
        }
        self.record(id, start, out);
    }
}
