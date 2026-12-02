//! Returned compares, dialogs, merged arms, constant ladders and `match` chains.

use super::*;

impl Translator<'_> {
    /// `if a op b { return true; } else { return false; }` as `return a op b;`, and the
    /// other polarity as `return !(a op b);`: each lowers to the same compare node with
    /// the same exits (so the same last result). Also a primitive test or a tree call
    /// returned whole (`return can_afford(..);`, `return !f();`), one node either way.
    pub(super) fn return_compare(
        &mut self,
        id: usize,
        cond: &Condition,
        then_body: &[Stmt],
        else_body: &[Stmt],
        out: &mut Out,
    ) -> bool {
        let (cond, negated) = match cond {
            Condition::Not(inner) => (inner.as_ref(), true),
            c => (c, false),
        };
        let compare = matches!(
            cond,
            Condition::Compare {
                op: CompareOp::Gt
                    | CompareOp::Lt
                    | CompareOp::Eq
                    | CompareOp::Ge
                    | CompareOp::Le
                    | CompareOp::Ne
                    | CompareOp::FlagTest,
                ..
            }
        );
        // A call returns its result as one node (`if call N { return true; } return false;`),
        // but a `-> Result` one is no `bool` to return.
        let call = match cond {
            Condition::Call {
                target: CallTarget::Id(callee),
                ..
            } => {
                !std_global(*callee).is_some_and(|g| g.result)
                    || !self.model.std_globals.contains(callee)
            }
            _ => false,
        };
        if !compare && !call && !matches!(cond, Condition::Primitive { .. }) {
            return false;
        }
        let (Some(on_true), Some(on_false)) = (single_return(then_body), single_return(else_body))
        else {
            return false;
        };
        if on_true == on_false || self.forced_raw(id + 1) || self.forced_raw(id + 2) {
            return false;
        }
        let Some(c) = self.cond(cond) else {
            return false;
        };
        self.flush_raw(out);
        let start = out.lines.len();
        if on_true != negated {
            out.line(format!("return {c};"));
        } else if compare {
            out.line(format!("return !({c});"));
        } else {
            out.line(format!("return !{c};"));
        }
        self.record(id, start, out);
        self.next_id = id + 3;
        true
    }

    pub(super) fn try_dialog(
        &mut self,
        id: usize,
        cond: &Condition,
        then_body: &[Stmt],
        else_body: &[Stmt],
        out: &mut Out,
    ) -> bool {
        let (cond, success, failure, failure_id, failure_first) =
            if let Condition::Not(inner) = cond {
                (inner.as_ref(), else_body, then_body, id + 1, true)
            } else {
                (
                    cond,
                    then_body,
                    else_body,
                    id + 1 + count_stmts(then_body),
                    false,
                )
            };
        if self.forced_raw(failure_id)
            || !matches!(
                failure,
                [Stmt::Return {
                    target: Target::Error,
                    ..
                }]
            )
        {
            return false;
        }
        let Condition::Primitive { prim, .. } = cond else {
            return false;
        };
        let Some(dialog) = self.dialog(prim) else {
            return false;
        };
        self.flush_raw(out);
        let start = out.lines.len();
        out.line(format!("{dialog}?;"));
        self.record(id, start, out);
        if failure_first {
            self.next_id += 1;
            self.block(success, out);
        } else {
            self.block(success, out);
            self.next_id += 1;
        }
        true
    }

    /// A dialog, `Dialog::ok(title, message)...show()`: true for its first button.
    pub(super) fn dialog(&self, prim: &PrimitiveCall) -> Option<String> {
        let PrimitiveCall::Dialog {
            kind,
            message,
            title,
            button1,
            button2,
            button3,
            mode4_str,
            flags,
        } = prim
        else {
            return None;
        };
        let index = |s: &StringRef| match s {
            StringRef::Index(i) => Some(*i),
            _ => None,
        };
        let title = index(title)?;
        let message = index(message)?;
        let b1 = index(button1)?;
        let b2 = index(button2)?;
        let b3 = index(button3)?;
        let m4 = index(mode4_str)?;
        let mut chain = match kind {
            0 => format!("Dialog::ok({title}, {message})"),
            1 => format!("Dialog::yes_no({title}, {message})"),
            2 => format!("Dialog::yes_no_cancel({title}, {message})"),
            3 => format!("Dialog::text_entry({title}, {message})"),
            4 => format!("Dialog::icon({title}, {message})"),
            other => format!("Dialog::custom({other}, {title}, {message})"),
        };
        if b1 != 0 {
            chain.push_str(&format!(".button1({b1})"));
        }
        if b2 != 0 {
            chain.push_str(&format!(".button2({b2})"));
        }
        if b3 != 0 {
            chain.push_str(&format!(".button3({b3})"));
        }
        if m4 != 0 {
            chain.push_str(&format!(".mode4_str({m4})"));
        }
        if *flags != 0 {
            chain.push_str(&format!(".flags({flags})"));
        }
        self.extra().then(|| format!("{chain}.show()"))
    }

    /// The rest of an `if` after its header line: the body, an `else if` (when the `else`
    /// holds just a translatable `if`) or `else`, and the closing brace.
    pub(super) fn if_rest(
        &mut self,
        id: usize,
        start: usize,
        then_body: &[Stmt],
        else_body: &[Stmt],
        out: &mut Out,
    ) {
        out.indent += 1;
        self.block(then_body, out);
        self.flush_raw(out);
        out.indent -= 1;
        // The `else if` condition is the nested `if`'s, written with its own switches.
        let outer = self.cur.get();
        self.cur.set(self.next_id);
        if let [
            Stmt::If {
                cond,
                then_body: inner_then,
                else_body: inner_else,
                ..
            },
        ] = else_body
            // An `if` that only returns its condition is left to `else { return c; }`.
            && !(single_return(inner_then).is_some()
                && single_return(inner_else).is_some_and(|f| Some(!f) == single_return(inner_then)))
            && !self.forced_raw(self.next_id)
            && let Some(c) = self.cond(cond)
        {
            let inner_id = self.next_id;
            self.next_id += 1;
            let inner_start = out.lines.len();
            out.line(format!("}} else if {c} {{"));
            self.if_rest(inner_id, inner_start, inner_then, inner_else, out);
            self.cur.set(outer);
            self.record(id, start, out);
            return;
        }
        self.cur.set(outer);
        if !else_body.is_empty() {
            out.line("} else {");
            out.indent += 1;
            self.block(else_body, out);
            self.flush_raw(out);
            out.indent -= 1;
        }
        out.line("}");
        self.record(id, start, out);
    }

    /// Merges the arms of the `if` chain at lines `start..`, in place:
    /// - adjacent `if a { X } else if b { X }` arms with the same body become
    ///   `if a || b { X }` (`||` tests `b` only when `a` fails, as the chain does);
    /// - statements every arm ends with, when the chain has a final `else`, move after it:
    ///   each path runs them after its arm, as before.
    ///
    /// v2 lowers either to one copy where the lift wrote one per arm, so the tree is
    /// retried arm by arm ([`Plan::unmerge`]) when it is then not proven. Returns whether
    /// it rewrote the chain.
    pub(super) fn merge_arms(&mut self, id: usize, start: usize, out: &mut Out) -> bool {
        if self.plan.unmerged.contains(&self.tree.id) {
            return false;
        }
        let lines = &out.lines[start..];
        let Some(head) = lines.first() else {
            return false;
        };
        let indent = head.len() - head.trim_start().len();
        let Some(first) = head
            .trim_start()
            .strip_prefix("if ")
            .and_then(|h| h.strip_suffix(" {"))
        else {
            return false;
        };
        // (condition, body lines) per arm; `None` is the final `else`.
        let mut arms: Vec<(Option<String>, Vec<String>)> =
            vec![(Some(first.to_owned()), Vec::new())];
        let mut closed = false;
        for l in &lines[1..] {
            if closed {
                return false;
            }
            if l.len() - l.trim_start().len() > indent || l.trim().is_empty() {
                arms.last_mut().expect("an arm").1.push(l.clone());
                continue;
            }
            let t = l.trim_start();
            if t == "}" {
                closed = true;
            } else if t == "} else {" {
                arms.push((None, Vec::new()));
            } else if let Some(c) = t
                .strip_prefix("} else if ")
                .and_then(|h| h.strip_suffix(" {"))
            {
                arms.push((Some(c.to_owned()), Vec::new()));
            } else {
                return false;
            }
        }
        if !closed
            || arms.iter().any(|(c, body)| {
                body.is_empty() || c.as_deref().is_some_and(|c| c.starts_with("let "))
            })
        {
            return false;
        }
        let mut changed = false;
        // `if a { X } else if b { X }` -> `if a || b { X }`.
        let mut k = 0;
        while k + 1 < arms.len() {
            if arms[k].1 == arms[k + 1].1 && arms[k + 1].0.is_some() {
                let (next, _) = arms.remove(k + 1);
                let cond = arms[k].0.as_mut().expect("a tested arm");
                *cond = format!("{cond} || {}", next.expect("a tested arm"));
                changed = true;
            } else {
                k += 1;
            }
        }
        // The statements every arm ends with move after the chain.
        let arm_indent = indent + 4;
        // A statement starts at its first line, or at the comments just before it (a lint
        // `allow` belongs to the statement it precedes); a comment is not a statement.
        let starts = |body: &[String]| -> Vec<usize> {
            let mut out = Vec::new();
            let mut comments: Option<usize> = None;
            for (i, l) in body.iter().enumerate() {
                let t = l.trim_start();
                if l.len() - t.len() != arm_indent || t.starts_with('}') || t.is_empty() {
                    continue;
                }
                if t.starts_with("//") {
                    comments.get_or_insert(i);
                } else {
                    out.push(comments.take().unwrap_or(i));
                }
            }
            out
        };
        let mut tail: Vec<String> = Vec::new();
        if arms.len() > 1
            && arms.last().is_some_and(|a| a.0.is_none())
            // A `let` an arm declares may be what its tail reads.
            && !arms.iter().any(|(_, body)| {
                body.iter().any(|l| {
                    l.len() - l.trim_start().len() == arm_indent
                        && (l.trim_start().starts_with("let ")
                            || l.trim_start().starts_with("const "))
                })
            })
        {
            let all_starts: Vec<Vec<usize>> = arms.iter().map(|(_, b)| starts(b)).collect();
            // Common trailing statements, compared as text.
            let mut n = 0;
            'grow: loop {
                let next = n + 1;
                let mut text: Option<&[String]> = None;
                for ((_, body), st) in arms.iter().zip(&all_starts) {
                    // Every arm keeps at least one statement of its own.
                    if st.len() <= next {
                        break 'grow;
                    }
                    let from = st[st.len() - next];
                    let slice = &body[from..];
                    match text {
                        None => text = Some(slice),
                        Some(t) if t == slice => {}
                        Some(_) => break 'grow,
                    }
                }
                n = next;
            }
            if n > 0 {
                let (_, body) = &arms[0];
                let from = all_starts[0][all_starts[0].len() - n];
                tail = body[from..]
                    .iter()
                    .map(|l| l.strip_prefix("    ").unwrap_or(l).to_owned())
                    .collect();
                for ((_, body), st) in arms.iter_mut().zip(&all_starts) {
                    body.truncate(st[st.len() - n]);
                }
                changed = true;
            }
        }
        if !changed || !self.wave2() {
            return false;
        }
        let pad = " ".repeat(indent);
        let mut rewritten = Vec::new();
        for (k, (cond, body)) in arms.into_iter().enumerate() {
            rewritten.push(match (k, cond) {
                (0, Some(c)) => format!("{pad}if {c} {{"),
                (_, Some(c)) => format!("{pad}}} else if {c} {{"),
                (_, None) => format!("{pad}}} else {{"),
            });
            rewritten.extend(body);
        }
        rewritten.push(format!("{pad}}}"));
        rewritten.extend(tail);
        out.lines.truncate(start);
        out.lines.extend(rewritten);
        // The statements inside are one statement now: a failure there writes the `if` raw.
        self.ranges
            .retain(|r| r.tree != self.tree.id || r.start < start);
        self.record(id, start, out);
        self.merged = true;
        true
    }

    /// v2 PR H's branch specialization, `const K = if c { a } else { b };`, for an `if`
    /// whose arms are the same text but for integer literals in value positions: the arms
    /// become one copy reading `K`, which v2 copies per arm again. v2 copies the statements
    /// up to the last one naming `K` and joins after them, so the arm's last statement
    /// must name it; and the arm declares no `let`, which the copy would leave in scope
    /// after the join. Lines `start..` are the written `if`; rewritten in place when it
    /// applies.
    pub(super) fn constant_ladder(&mut self, id: usize, start: usize, out: &mut Out) {
        let lines = &out.lines[start..];
        let Some(head) = lines.first() else {
            return;
        };
        let indent = head.len() - head.trim_start().len();
        let Some(cond) = head
            .trim_start()
            .strip_prefix("if ")
            .and_then(|h| h.strip_suffix(" {"))
        else {
            return;
        };
        // The `if`'s own lines: the header, `} else {` and the closing `}`.
        let own: Vec<usize> = (1..lines.len())
            .filter(|&k| lines[k].len() - lines[k].trim_start().len() <= indent)
            .collect();
        let [mid, end] = own[..] else {
            return;
        };
        if lines[mid].trim() != "} else {" || lines[end].trim() != "}" || end + 1 != lines.len() {
            return;
        }
        let (then_arm, else_arm) = (&lines[1..mid], &lines[mid + 1..end]);
        if then_arm.is_empty()
            || then_arm.len() != else_arm.len()
            || then_arm.iter().any(|l| {
                let t = l.trim_start();
                l.contains("raw {") || t.starts_with("#[") || t.starts_with("let ") || t.is_empty()
            })
        {
            return;
        }
        // The first line of the arm's last statement.
        let arm_indent = indent + 4;
        let last_stmt = then_arm
            .iter()
            .rposition(|l| {
                l.len() - l.trim_start().len() == arm_indent && !l.trim_start().starts_with('}')
            })
            .unwrap_or(0);
        // (line, byte span, then value, else value) per differing literal.
        let mut holes: Vec<(usize, std::ops::Range<usize>, String, String)> = Vec::new();
        for (k, (a, b)) in then_arm.iter().zip(else_arm).enumerate() {
            let (Some(ta), Some(tb)) = (ladder_tokens(a), ladder_tokens(b)) else {
                return;
            };
            if ta.len() != tb.len() {
                return;
            }
            for (n, (ra, rb)) in ta.iter().zip(&tb).enumerate() {
                let (x, y) = (&a[ra.clone()], &b[rb.clone()]);
                if x == y {
                    continue;
                }
                let value = |t: &str| t.starts_with(|c: char| c.is_ascii_digit());
                let token = |p: Option<usize>| p.map(|p| &a[ta[p].clone()]);
                let mut before = token(n.checked_sub(1));
                let after = ta.get(n + 1).map(|r| &a[r.clone()]);
                // A sign (a `-` after no operand) belongs to the value, in both arms.
                let operand = |t: &str| {
                    t.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                        || matches!(t, ")" | "]" | "\"")
                };
                let signed = before == Some("-")
                    && token(n.checked_sub(2)).is_none_or(|t| !operand(t))
                    && token(n.checked_sub(2)) != Some("@");
                let (mut span, mut x, mut y) = (ra.clone(), x.to_owned(), y.to_owned());
                if signed {
                    span.start = ta[n - 1].start;
                    (x, y) = (format!("-{x}"), format!("-{y}"));
                    before = token(n.checked_sub(2));
                }
                // A value operand only: not an index, a field, a subtrahend, a pattern or
                // a named argument's key.
                if !value(&a[ra.clone()])
                    || !value(&b[rb.clone()])
                    || matches!(before, Some("[" | "." | "-" | "@"))
                    || matches!(after, Some("=" | ":" | "[" | "."))
                {
                    return;
                }
                holes.push((k, span, x, y));
            }
        }
        if holes.is_empty()
            || holes.len() > 4
            || !holes.iter().any(|h| h.0 >= last_stmt)
            || !self.extra()
        {
            return;
        }
        let names: Vec<String> = if holes.len() == 1 {
            vec![format!("ARM_{id}")]
        } else {
            (0..holes.len())
                .map(|n| format!("ARM_{id}_{}", (b'A' + n as u8) as char))
                .collect()
        };
        let tuple = |values: Vec<&str>| {
            if values.len() == 1 {
                values[0].to_owned()
            } else {
                format!("({})", values.join(", "))
            }
        };
        let binding = tuple(names.iter().map(String::as_str).collect());
        let then_values = tuple(holes.iter().map(|h| h.2.as_str()).collect());
        let else_values = tuple(holes.iter().map(|h| h.3.as_str()).collect());
        let pad = " ".repeat(indent);
        let mut region: Vec<String> = then_arm
            .iter()
            .map(|l| l.strip_prefix("    ").unwrap_or(l).to_owned())
            .collect();
        for ((k, span, _, _), name) in holes.iter().zip(&names).rev() {
            // The arm lines lost one indent level: four bytes.
            let span = span.start - 4..span.end - 4;
            region[*k].replace_range(span, name);
        }
        let mut rewritten = vec![format!(
            "{pad}const {binding} = if {cond} {{ {then_values} }} else {{ {else_values} }};"
        )];
        rewritten.extend(region);
        out.lines.truncate(start);
        out.lines.extend(rewritten);
        // The statements inside are one statement now: a failure there writes the `if` raw.
        self.ranges
            .retain(|r| r.tree != self.tree.id || r.start < start);
        self.record(id, start, out);
    }

    /// `if x == a { } else if x == b { } else if x == c { } [else { }]`, three or more
    /// distinct literals against one operand, as `match x { a => { } ... _ => { } }`. v2
    /// lowers a `match` to that same chain. Returns `false` (writing nothing) otherwise.
    pub(super) fn match_chain(&mut self, id: usize, s: &Stmt, out: &mut Out) -> bool {
        // (literal, arm body) per test, and the final `else` body.
        let mut arms: Vec<(i16, &[Stmt])> = Vec::new();
        let mut scrutinee: Option<&OperandRef> = None;
        let mut cur = s;
        let fallback: &[Stmt] = loop {
            let Stmt::If {
                cond:
                    Condition::Compare {
                        lhs,
                        op: CompareOp::Eq,
                        rhs: OperandRef::Direct(Operand { scope: 7, index }),
                        ..
                    },
                then_body,
                else_body,
                ..
            } = cur
            else {
                return false;
            };
            if scrutinee.is_some_and(|x| x != lhs) || arms.iter().any(|(v, _)| v == index) {
                return false;
            }
            scrutinee = Some(lhs);
            arms.push((*index, then_body));
            match else_body.as_slice() {
                [next @ Stmt::If { .. }] if arms.len() < 3 || self.chain_continues(next, lhs) => {
                    cur = next;
                }
                rest => break rest,
            }
        };
        if arms.len() < 3 {
            return false;
        }
        // Every `if` of the chain gets an arm; none may be forced raw.
        let mut ids = Vec::with_capacity(arms.len());
        let mut next = id + 1;
        for (_, body) in &arms {
            ids.push(next - 1);
            next += count_stmts(body) + 1;
        }
        if ids.iter().any(|&i| self.forced_raw(i)) {
            return false;
        }
        let Some(x) = scrutinee.and_then(|x| self.rvalue(x)) else {
            return false;
        };
        if !self.extra() {
            return false;
        }
        // A literal scrutinee compares two literals, which v2 folds as it does in `cond`.
        if matches!(
            scrutinee,
            Some(OperandRef::Direct(Operand { scope: 7, .. }))
        ) {
            if self.plan.literal_compares_raw.contains(&self.tree.id) {
                return false;
            }
            self.literal_compare.set(true);
        }
        self.flush_raw(out);
        let start = out.lines.len();
        out.line(format!("match {x} {{"));
        out.indent += 1;
        let mut arm_starts = Vec::with_capacity(arms.len());
        for (k, (value, body)) in arms.iter().enumerate() {
            if k > 0 {
                // The `if` this arm comes from.
                self.next_id += 1;
            }
            arm_starts.push(out.lines.len());
            out.line(format!("{value} => {{"));
            out.indent += 1;
            self.block(body, out);
            self.flush_raw(out);
            out.indent -= 1;
            out.line("}");
        }
        if !fallback.is_empty() {
            out.line("_ => {");
            out.indent += 1;
            self.block(fallback, out);
            self.flush_raw(out);
            out.indent -= 1;
            out.line("}");
        }
        out.indent -= 1;
        out.line("}");
        for (k, arm_start) in arm_starts.into_iter().enumerate().skip(1) {
            self.record(ids[k], arm_start, out);
        }
        self.record(id, start, out);
        true
    }

    /// Whether `s` is another `x == literal` test of the chain on `lhs`.
    fn chain_continues(&self, s: &Stmt, lhs: &OperandRef) -> bool {
        matches!(s, Stmt::If {
            cond: Condition::Compare {
                lhs: l,
                op: CompareOp::Eq,
                rhs: OperandRef::Direct(Operand { scope: 7, .. }),
                ..
            },
            ..
        } if l == lhs)
    }
}
