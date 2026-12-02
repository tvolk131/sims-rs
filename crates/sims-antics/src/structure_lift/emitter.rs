//! Structured region emission.

use super::*;

impl StructEmitter<'_> {
    fn indent(&mut self, depth: usize) {
        for _ in 0..depth {
            self.out.push_str("    ");
        }
    }

    fn push_comment(&mut self, comment: Option<&str>) {
        if let Some(c) = comment {
            self.out.push_str(" // ");
            self.out.push_str(c);
        }
        self.out.push('\n');
    }

    fn emit_terminal(&mut self, target: u8, depth: usize) -> std::result::Result<(), ()> {
        let kw = match target {
            TARGET_TRUE => "return true;",
            TARGET_FALSE => "return false;",
            TARGET_ERROR => "return error;",
            _ => return Err(()),
        };
        self.indent(depth);
        self.out.push_str(kw);
        self.out.push('\n');
        Ok(())
    }

    fn immediate_terminator(target: u8, loop_ctx: Option<LoopCtx>) -> Option<&'static str> {
        if let Some(ctx) = loop_ctx {
            if target == ctx.header {
                return Some("continue;");
            }
            if ctx.exit == Some(target) {
                return Some("break;");
            }
        }
        match target {
            TARGET_TRUE => Some("return true;"),
            TARGET_FALSE => Some("return false;"),
            TARGET_ERROR => Some("return error;"),
            _ => None,
        }
    }

    /// Selects a canonical `break` exit target for a `while true` natural loop:
    /// - If the loop has no non-terminal exits, returns `None` (all exits are `return` or infinite).
    /// - If the loop has a unique non-terminal exit `E`, returns `Some(E)`.
    /// - If multiple non-terminal exits exist, prefers the header's immediate post-dominator
    ///   (when outside the loop body), otherwise the most-targeted exit from `body_set`.
    fn pick_loop_exit(&self, header: usize, body_set: &BTreeSet<usize>) -> Option<u8> {
        let mut exit_counts: BTreeMap<usize, usize> = BTreeMap::new();
        for &u in body_set {
            for &v in &self.succs[u] {
                if !body_set.contains(&v) {
                    *exit_counts.entry(v).or_insert(0) += 1;
                }
            }
        }
        if exit_counts.is_empty() {
            return None;
        }
        if exit_counts.len() == 1 {
            return exit_counts.keys().next().map(|&v| v as u8);
        }
        if let Some(ipd) = self.ipdom.get(header).and_then(|&m| m)
            && !body_set.contains(&ipd)
        {
            return Some(ipd as u8);
        }
        exit_counts
            .into_iter()
            .max_by(|(v1, c1), (v2, c2)| c1.cmp(c2).then_with(|| v2.cmp(v1)))
            .map(|(v, _)| v as u8)
    }

    /// The node to join the two branches of `cur` at, and the nodes before it, when both
    /// branches reach it and every other way out of them is a `return`.
    ///
    /// Of the nodes both branches reach, the one with the most nodes after it (outside the
    /// branches) wins, the lowest on a tie. A branch that reaches `stop_at`, an active node,
    /// `cur` again or the enclosing loop's header or exit other than through the join has no
    /// join: inside the `while true { }`, `break` and `continue` would name the wrong loop.
    fn shared_join(
        &self,
        cur: u8,
        on_true: u8,
        on_false: u8,
        stop_at: Option<u8>,
        loop_ctx: Option<LoopCtx>,
        active: &BTreeSet<u8>,
    ) -> Option<(u8, BTreeSet<usize>)> {
        let barrier = |v: usize| {
            let v = v as u8;
            v == cur
                || Some(v) == stop_at
                || active.contains(&v)
                || loop_ctx.is_some_and(|c| c.header == v || c.exit == Some(v))
        };
        // The nodes reached from `start`, not past `avoid`, and whether a barrier was met.
        let reach = |start: u8, avoid: Option<usize>| {
            let mut seen = BTreeSet::new();
            let mut hit = false;
            let mut work = Vec::new();
            if !matches!(start, TARGET_ERROR..=TARGET_FALSE) {
                work.push(usize::from(start));
            }
            while let Some(v) = work.pop() {
                if Some(v) == avoid {
                    continue;
                }
                if barrier(v) {
                    hit = true;
                    continue;
                }
                if seen.insert(v) {
                    work.extend(self.succs[v].iter().copied());
                }
            }
            (seen, hit)
        };
        let (a, _) = reach(on_true, None);
        let (b, _) = reach(on_false, None);
        let mut best: Option<(usize, usize, BTreeSet<usize>)> = None;
        for &join in a.intersection(&b) {
            let (ra, hit_a) = reach(on_true, Some(join));
            let (rb, hit_b) = reach(on_false, Some(join));
            if hit_a || hit_b {
                continue;
            }
            let mut region: BTreeSet<usize> = ra.union(&rb).copied().collect();
            region.insert(usize::from(cur));
            let tail = reach(join as u8, None).0.difference(&region).count();
            if best.as_ref().is_none_or(|(t, _, _)| tail > *t) {
                best = Some((tail, join, region));
            }
        }
        best.map(|(_, join, region)| (join as u8, region))
    }

    pub(super) fn emit_region(
        &mut self,
        mut cur: u8,
        stop_at: Option<u8>,
        loop_ctx: Option<LoopCtx>,
        active: &mut BTreeSet<u8>,
        depth: usize,
        mut entering_loop_header: bool,
    ) -> std::result::Result<(), ()> {
        // Keep well below parser's `MAX_NESTING_DEPTH = 64` (each `if`/`while` + block adds 2).
        if depth > 28 {
            return Err(());
        }
        let mut local_seen = BTreeSet::new();
        loop {
            if !entering_loop_header {
                if Some(cur) == stop_at {
                    return Ok(());
                }
                if let Some(ctx) = loop_ctx {
                    if cur == ctx.header {
                        self.indent(depth);
                        self.out.push_str("continue;\n");
                        return Ok(());
                    }
                    if ctx.exit == Some(cur) {
                        self.indent(depth);
                        self.out.push_str("break;\n");
                        return Ok(());
                    }
                }
                if matches!(cur, TARGET_ERROR..=TARGET_FALSE) {
                    return self.emit_terminal(cur, depth);
                }
                if active.contains(&cur) || !local_seen.insert(cur) {
                    // Back-edge to an active non-loop-header node -> irreducible CFG.
                    return Err(());
                }
            }
            let is_entering = entering_loop_header;
            entering_loop_header = false;

            let idx = usize::from(cur);
            let Some(li) = self.lifted.get(idx).and_then(Option::as_ref) else {
                return Err(());
            };

            // Check if `cur` is a natural loop header (when entering fresh, not re-entering its own body).
            if !is_entering && let Some(body_set) = self.loop_bodies.get(&idx) {
                // Case 1: Clean `while cond { ... }` header where exactly one branch enters the loop.
                if let LiftedIns::Cond {
                    text,
                    comment,
                    on_true,
                    on_false,
                    ..
                } = li
                {
                    let true_in = !matches!(*on_true, TARGET_ERROR..=TARGET_FALSE)
                        && body_set.contains(&usize::from(*on_true));
                    let false_in = !matches!(*on_false, TARGET_ERROR..=TARGET_FALSE)
                        && body_set.contains(&usize::from(*on_false));

                    if true_in ^ false_in {
                        let (cond_str, body_entry, exit_target) = if true_in {
                            (text.clone(), *on_true, *on_false)
                        } else {
                            (format!("!{text}"), *on_false, *on_true)
                        };
                        // When the header's own exit is a terminal `return` while the loop body
                        // has a real non-terminal exit node `E`, prefer `while true` so `break;`
                        // targets `E` (avoiding duplicating `E` across multiple exits!).
                        let defer_to_loop = matches!(exit_target, TARGET_ERROR..=TARGET_FALSE)
                            && self.pick_loop_exit(idx, body_set).is_some();
                        if !defer_to_loop {
                            self.emitted_nodes += 1;
                            if self.emitted_nodes > self.max_emitted_nodes {
                                return Err(());
                            }
                            self.indent(depth);
                            let _ = write!(self.out, "while {cond_str} {{");
                            self.push_comment(comment.as_deref());
                            active.insert(cur);
                            let res = self.emit_region(
                                body_entry,
                                Some(cur),
                                Some(LoopCtx {
                                    header: cur,
                                    exit: Some(exit_target),
                                    join: false,
                                    dag: Some(cur),
                                }),
                                active,
                                depth + 1,
                                false,
                            );
                            active.remove(&cur);
                            res?;
                            self.indent(depth);
                            self.out.push_str("}\n");
                            cur = exit_target;
                            continue;
                        }
                    }
                }

                // Case 2: Unconditional / statement-headed / both-branches-in-loop natural loop:
                // emit zero-overhead `while true { ... }` with `break;` / `continue;` support!
                let loop_exit = self.pick_loop_exit(idx, body_set);
                self.indent(depth);
                self.out.push_str("while true {\n");
                active.insert(cur);
                let res = self.emit_region(
                    cur,
                    Some(cur),
                    Some(LoopCtx {
                        header: cur,
                        exit: loop_exit,
                        join: false,
                        dag: Some(cur),
                    }),
                    active,
                    depth + 1,
                    true,
                );
                active.remove(&cur);
                res?;
                self.indent(depth);
                self.out.push_str("}\n");
                if let Some(exit_node) = loop_exit {
                    cur = exit_node;
                    continue;
                }
                return Ok(());
            }

            self.emitted_nodes += 1;
            if self.emitted_nodes > self.max_emitted_nodes {
                return Err(());
            }

            match li {
                LiftedIns::Stmt {
                    text,
                    comment,
                    next,
                } => {
                    self.indent(depth);
                    self.out.push_str(text);
                    self.push_comment(comment.as_deref());
                    cur = *next;
                }
                LiftedIns::Cond {
                    text,
                    stmt_form,
                    comment,
                    is_call,
                    on_true,
                    on_false,
                } => {
                    // Case A: Identical targets and has a standalone non-call statement form.
                    if *on_true == *on_false
                        && !*is_call
                        && let Some(stmt) = stmt_form
                    {
                        self.indent(depth);
                        self.out.push_str(stmt);
                        self.push_comment(comment.as_deref());
                        cur = *on_true;
                        continue;
                    }

                    // Case B: Subroutine call whose false branch is `TARGET_FALSE` (matches `call ...;`).
                    if *is_call
                        && *on_false == TARGET_FALSE
                        && let Some(stmt) = stmt_form
                    {
                        self.indent(depth);
                        self.out.push_str(stmt);
                        self.push_comment(comment.as_deref());
                        cur = *on_true;
                        continue;
                    }

                    // Case C: General `if` / `else`, merging at loop-DAG ipdom or global ipdom.
                    let loop_merge = loop_ctx.and_then(|ctx| {
                        self.loop_ipdoms
                            .get(&usize::from(ctx.dag?))
                            .and_then(|m| m.get(&idx))
                            .copied()
                    });
                    let merge = loop_merge
                        .or_else(|| self.ipdom.get(idx).and_then(|&m| m))
                        .map(|m| m as u8)
                        .filter(|&m| {
                            Some(m) != stop_at
                                && !active.contains(&m)
                                && loop_ctx.is_none_or(|c| {
                                    m != c.header && (c.join || c.exit != Some(m))
                                })
                                // Inside a join, a merge past the join is reached by `break`;
                                // a merge at the join itself is followed by one.
                                && self.join_regions.last().is_none_or(|r| {
                                    r.contains(&usize::from(m))
                                        || loop_ctx.is_some_and(|c| c.join && c.exit == Some(m))
                                })
                        });
                    let branch_stop = merge.or(stop_at);

                    let true_is_skip = Some(*on_true) == branch_stop;
                    let false_is_skip = Some(*on_false) == branch_stop;

                    // Immediate-terminator flattening: when one branch immediately exits
                    // (`return ...;` / `break;` / `continue;`) and the other continues, emit
                    // a flat `if cond { <term> }` guard and continue linearly at the same depth!
                    if merge.is_none() && !true_is_skip && !false_is_skip {
                        let term_t = Self::immediate_terminator(*on_true, loop_ctx);
                        let term_f = Self::immediate_terminator(*on_false, loop_ctx);
                        if let (Some(tt), None) = (term_t, term_f) {
                            self.indent(depth);
                            let _ = write!(self.out, "if {text} {{");
                            self.push_comment(comment.as_deref());
                            self.indent(depth + 1);
                            self.out.push_str(tt);
                            self.out.push('\n');
                            self.indent(depth);
                            self.out.push_str("}\n");
                            cur = *on_false;
                            continue;
                        }
                        if let (None, Some(tf)) = (term_t, term_f) {
                            self.indent(depth);
                            let _ = write!(self.out, "if !{text} {{");
                            self.push_comment(comment.as_deref());
                            self.indent(depth + 1);
                            self.out.push_str(tf);
                            self.out.push('\n');
                            self.indent(depth);
                            self.out.push_str("}\n");
                            cur = *on_true;
                            continue;
                        }
                        // Both exit and one leaves a join: `if cond { <term> } <term>`.
                        if let (Some(tt), Some(tf)) = (term_t, term_f)
                            && (tt == "break;" || tf == "break;")
                            && self.join_regions.last().is_some()
                        {
                            let (cond, first, second) = if self.node_order && *on_false < *on_true {
                                (format!("!{text}"), tf, tt)
                            } else {
                                (text.clone(), tt, tf)
                            };
                            self.indent(depth);
                            let _ = write!(self.out, "if {cond} {{");
                            self.push_comment(comment.as_deref());
                            self.indent(depth + 1);
                            self.out.push_str(first);
                            self.out.push('\n');
                            self.indent(depth);
                            self.out.push_str("}\n");
                            self.indent(depth);
                            self.out.push_str(second);
                            self.out.push('\n');
                            return Ok(());
                        }
                    }

                    // Both branches reach a node again before they return: write that node and
                    // what follows it once, after a `while true { }` they `break` out of.
                    if self.joins
                        && merge.is_none()
                        && !true_is_skip
                        && !false_is_skip
                        && !(is_entering && loop_ctx.is_some_and(|c| c.header == cur))
                        && let Some((join, region)) =
                            self.shared_join(cur, *on_true, *on_false, stop_at, loop_ctx, active)
                    {
                        // The pass inside counts `cur` again.
                        self.emitted_nodes -= 1;
                        self.indent(depth);
                        self.out.push_str("while true {\n");
                        self.join_regions.push(region);
                        active.insert(cur);
                        let res = self.emit_region(
                            cur,
                            None,
                            Some(LoopCtx {
                                header: cur,
                                exit: Some(join),
                                join: true,
                                dag: loop_ctx.and_then(|c| c.dag),
                            }),
                            active,
                            depth + 1,
                            true,
                        );
                        active.remove(&cur);
                        self.join_regions.pop();
                        res?;
                        self.indent(depth);
                        self.out.push_str("}\n");
                        cur = join;
                        continue;
                    }

                    active.insert(cur);
                    let res = if true_is_skip && false_is_skip {
                        self.indent(depth);
                        let _ = write!(self.out, "if {text} {{");
                        self.push_comment(comment.as_deref());
                        self.indent(depth);
                        self.out.push_str("}\n");
                        Ok(())
                    } else if false_is_skip {
                        self.indent(depth);
                        let _ = write!(self.out, "if {text} {{");
                        self.push_comment(comment.as_deref());
                        let r = self.emit_region(
                            *on_true,
                            branch_stop,
                            loop_ctx,
                            active,
                            depth + 1,
                            false,
                        );
                        self.indent(depth);
                        self.out.push_str("}\n");
                        r
                    } else if true_is_skip {
                        self.indent(depth);
                        let _ = write!(self.out, "if !{text} {{");
                        self.push_comment(comment.as_deref());
                        let r = self.emit_region(
                            *on_false,
                            branch_stop,
                            loop_ctx,
                            active,
                            depth + 1,
                            false,
                        );
                        self.indent(depth);
                        self.out.push_str("}\n");
                        r
                    } else {
                        // A terminal target (253..=255) sorts after every node.
                        let (first, second, cond) = if self.node_order && *on_false < *on_true {
                            (*on_false, *on_true, format!("!{text}"))
                        } else {
                            (*on_true, *on_false, text.clone())
                        };
                        self.indent(depth);
                        let _ = write!(self.out, "if {cond} {{");
                        self.push_comment(comment.as_deref());
                        let r1 = self.emit_region(
                            first,
                            branch_stop,
                            loop_ctx,
                            active,
                            depth + 1,
                            false,
                        );
                        self.indent(depth);
                        self.out.push_str("} else {\n");
                        let r2 = r1.and_then(|()| {
                            self.emit_region(
                                second,
                                branch_stop,
                                loop_ctx,
                                active,
                                depth + 1,
                                false,
                            )
                        });
                        self.indent(depth);
                        self.out.push_str("}\n");
                        r2
                    };
                    active.remove(&cur);
                    res?;

                    if let Some(m) = merge {
                        cur = m;
                        continue;
                    }
                    return Ok(());
                }
            }
        }
    }
}
