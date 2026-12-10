//! Pass 1D: value-returning `#[ret(temp = 0)]` on private helpers and `extern` fns, with call-site
//! folding.

use super::*;

// ============================================================================
// Pass 1D: Value-returning `#[ret(temp = 0)] -> Option<i16>` / `-> i16`
//          on private helpers & `extern` fns + call-site folding
// ============================================================================

/// Checks whether a statement slice writes `temp[ret_k]` anywhere (assign, compound assign,
/// `random_into`, or `relationship` read).
fn body_writes_temp_k(stmts: &[V2Stmt], ret_k: u8) -> bool {
    stmts.iter().any(|s| match s {
        V2Stmt::Assign { target, .. } => bare_temp_index(target) == Some(ret_k),
        V2Stmt::Expr { expr, .. } => {
            let call = match expr {
                V2Expr::Try { inner, .. } => inner.as_ref(),
                other => other,
            };
            if let V2Expr::Call { callee, args, .. } = call
                && matches!(callee.as_ref(), V2Expr::Ident(_, n) if matches!(n.as_str(), "random" | "distance_to"))
                && args.len() == 2
                && let V2Expr::MutRef { inner, .. } = &args[0].value
                && bare_temp_index(inner) == Some(ret_k)
            {
                return true;
            }
            if let Some(chain) = sims_antics::v2::lower::extract_builder_chain(call)
                && matches!(
                    (chain.noun, chain.terminal),
                    ("Rel", "get" | "try_get") | ("Distance", "into")
                )
                && let [a] = chain.terminal_args
                && let V2Expr::MutRef { inner, .. } = &a.value
                && bare_temp_index(inner) == Some(ret_k)
            {
                return true;
            }
            sims_antics::v2::specialize::closure_bodies(expr)
                .into_iter()
                .any(|b| body_writes_temp_k(b, ret_k))
        }
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => body_writes_temp_k(then_body, ret_k) || body_writes_temp_k(else_body, ret_k),
        V2Stmt::While { body, .. }
        | V2Stmt::Block { body, .. }
        => body_writes_temp_k(body, ret_k),
        V2Stmt::LetSome { else_body, .. } => body_writes_temp_k(else_body, ret_k),
        V2Stmt::ForEach {
            body, else_body, ..
        } => {
            body_writes_temp_k(body, ret_k)
                || else_body
                    .as_ref()
                    .is_some_and(|eb| body_writes_temp_k(eb, ret_k))
        }
        V2Stmt::Match { arms, .. } => arms.iter().any(|a| body_writes_temp_k(&a.body, ret_k)),
        _ => false,
    })
}

/// Whether `body_rws` (a helper's exits, from [`analyze_private_ret_temp_k`]) return each value
/// a store right before the exit gave, never `temp[ret_k]` itself: such a helper names its
/// value with no caller reading the temp.
fn stored_value_exits(body_rws: &[TextRewrite], ret_k: u8) -> bool {
    let raw = [
        format!("return Some(temp[{ret_k}]);"),
        format!("return temp[{ret_k}];"),
    ];
    body_rws
        .iter()
        .any(|r| r.text.starts_with("return ") && r.text != "return None;")
        && body_rws.iter().all(|r| !raw.contains(&r.text))
}

/// Checks whether a private tree's body returns a value in `temp[ret_k]` on EVERY `return true;`
/// (and fallthrough if reachable). Returns `Some((has_return_false, body_rewrites))`.
fn analyze_private_ret_temp_k(
    idx: &SourceIndex,
    body: &[V2Stmt],
    ret_k: u8,
    as_option: bool,
) -> Option<(bool, Vec<TextRewrite>)> {
    if !body_writes_temp_k(body, ret_k) {
        return None;
    }
    struct RetWalk<'a> {
        idx: &'a SourceIndex,
        ret_k: u8,
        as_option: bool,
        has_false: bool,
        has_value_ret: bool,
        rewrites: Vec<TextRewrite>,
    }

    impl RetWalk<'_> {
        fn walk(&mut self, stmts: &[V2Stmt], is_tail: bool) -> bool {
            for (i, s) in stmts.iter().enumerate() {
                let last = i + 1 == stmts.len();
                match s {
                    V2Stmt::Return {
                        value: Some(V2Expr::Bool(_, true)),
                        ..
                    } => {
                        let Some(ret_range) = self.idx.stmt_range(s) else {
                            return false;
                        };
                        self.has_value_ret = true;
                        if i > 0
                            && let Some((k, rhs, set_range)) = self.idx.temp_set(&stmts[i - 1])
                            && k == self.ret_k
                            && !has_comment(&self.idx.text[set_range.start..ret_range.end])
                        {
                            let rep = if self.as_option {
                                format!("return Some({rhs});")
                            } else {
                                format!("return {rhs};")
                            };
                            self.rewrites.push(TextRewrite {
                                range: set_range.start..ret_range.end,
                                text: rep,
                            });
                            return true;
                        }
                        let rep = if self.as_option {
                            format!("return Some(temp[{}]);", self.ret_k)
                        } else {
                            format!("return temp[{}];", self.ret_k)
                        };
                        self.rewrites.push(TextRewrite {
                            range: ret_range,
                            text: rep,
                        });
                        return true;
                    }
                    V2Stmt::Return {
                        value: Some(V2Expr::Bool(_, false)),
                        ..
                    } => {
                        if !self.as_option {
                            return false;
                        }
                        let Some(ret_range) = self.idx.stmt_range(s) else {
                            return false;
                        };
                        self.has_false = true;
                        self.rewrites.push(TextRewrite {
                            range: ret_range,
                            text: "return None;".to_owned(),
                        });
                        return true;
                    }
                    V2Stmt::Return { .. } => return false,
                    V2Stmt::ReturnError { .. } => return true,
                    V2Stmt::RawAir { .. } => return false,
                    V2Stmt::If {
                        then_body,
                        else_body,
                        ..
                    }
                    | V2Stmt::IfLetSome {
                        then_body,
                        else_body,
                        ..
                    } => {
                        let tail_branch = is_tail && last;
                        if !self.walk(then_body, tail_branch && !else_body.is_empty()) {
                            return false;
                        }
                        if !else_body.is_empty() && !self.walk(else_body, tail_branch) {
                            return false;
                        }
                    }
                    V2Stmt::LetSome { else_body, .. } => {
                        if !self.walk(else_body, false) {
                            return false;
                        }
                    }
                    V2Stmt::While { body, .. } | V2Stmt::Block { body, .. } => {
                        if !self.walk(body, false) {
                            return false;
                        }
                    }
                    V2Stmt::Expr { expr, .. } => {
                        for b in sims_antics::v2::specialize::closure_bodies(expr) {
                            if !self.walk(b, false) {
                                return false;
                            }
                        }
                    }
                    V2Stmt::ForEach {
                        body, else_body, ..
                    } => {
                        if !self.walk(body, false) {
                            return false;
                        }
                        if let Some(eb) = else_body
                            && !self.walk(eb, false)
                        {
                            return false;
                        }
                    }
                    V2Stmt::Match { arms, .. } => {
                        for a in arms {
                            if !self.walk(&a.body, is_tail && last) {
                                return false;
                            }
                        }
                    }
                    _ => {}
                }
            }
            if is_tail {
                let Some(last_stmt) = stmts.last() else {
                    return false;
                };
                if stmt_always_exits(last_stmt) {
                    return true;
                }
                let Some((k, rhs, set_range)) = self.idx.temp_set(last_stmt) else {
                    return false;
                };
                if k != self.ret_k {
                    return false;
                }
                self.has_value_ret = true;
                let rep = if self.as_option {
                    format!("return Some({rhs});")
                } else {
                    format!("return {rhs};")
                };
                self.rewrites.push(TextRewrite {
                    range: set_range,
                    text: rep,
                });
            }
            true
        }
    }

    let mut w = RetWalk {
        idx,
        ret_k,
        as_option,
        has_false: false,
        has_value_ret: false,
        rewrites: Vec::new(),
    };
    if w.walk(body, true) && w.has_value_ret {
        Some((w.has_false, w.rewrites))
    } else {
        None
    }
}

fn stmt_always_exits(s: &V2Stmt) -> bool {
    match s {
        V2Stmt::Return { .. } | V2Stmt::ReturnError { .. } => true,
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => {
            !else_body.is_empty()
                && then_body.last().is_some_and(stmt_always_exits)
                && else_body.last().is_some_and(stmt_always_exits)
        }
        V2Stmt::Match { arms, .. } => {
            !arms.is_empty()
                && arms
                    .iter()
                    .all(|a| a.body.last().is_some_and(stmt_always_exits))
        }
        _ => false,
    }
}

/// Checks if a statement list uses a call's `temp[ret_k]` result immediately after a call site `call_idx`,
/// producing call-site rewrites:
/// - `f()?; dst = temp[ret_k];` -> `dst = f()?;`
/// - `f()?; if temp[ret_k] <op> rhs {` -> `if f()? <op> rhs {`
/// - `let _ = f(); dst = temp[ret_k];` (when `!is_option`) -> `dst = f();`
/// - `if f() { ... temp[ret_k] ... }` (when `is_option`) -> `if let Some(v) = f() { ... v ... }`
/// - `if !f() { <diverge> } ... temp[ret_k] ...` (when `is_option`) -> `let Some(v) = f() else { <diverge> }; ... v ...`
fn fold_value_call_site(
    idx: &SourceIndex,
    stmts: &[V2Stmt],
    call_idx: usize,
    ret_k: u8,
    is_option: bool,
    val_name: &str,
) -> Option<Vec<TextRewrite>> {
    let text = idx.text.as_str();
    let stmt = &stmts[call_idx];
    let stmt_range = idx.stmt_range(stmt)?;
    let ret_bit = 1u8 << ret_k;

    // Pattern 1: `call()?;` (or `let _ = call();` / bare `call();` when `!is_option`) followed by
    // `dst = temp[ret_k];` or `if temp[ret_k] <op> rhs {`
    let call_text_for_expr = match stmt {
        V2Stmt::Expr {
            expr: V2Expr::Try { .. },
            ..
        } if is_option => {
            let s = text[stmt_range.clone()].trim().strip_suffix(';')?.trim();
            Some(s.to_owned())
        }
        V2Stmt::Expr {
            expr: V2Expr::Call { .. } | V2Expr::MethodCall { .. },
            ..
        } if !is_option => {
            let s = text[stmt_range.clone()].trim().strip_suffix(';')?.trim();
            Some(s.to_owned())
        }
        V2Stmt::Let { name, .. } if name == "_" && !is_option => {
            let s = text[stmt_range.clone()]
                .trim()
                .strip_prefix("let _ =")?
                .trim()
                .strip_suffix(';')?
                .trim();
            Some(s.to_owned())
        }
        _ => None,
    };
    if let Some(call_txt) = call_text_for_expr
        && call_idx + 1 < stmts.len()
    {
        let next = &stmts[call_idx + 1];
        let next_range = idx.stmt_range(next)?;
        if !has_comment(&text[stmt_range.start..next_range.end]) {
            // 1a: `dst = temp[ret_k];` (or `dst += temp[ret_k];`, etc.)
            if let V2Stmt::Assign {
                target,
                value,
                pad4: None,
                ..
            } = next
                && bare_temp_index(value) == Some(ret_k)
                && bare_temp_index(target) != Some(ret_k)
                && expr_temp_read_mask(target) & ret_bit == 0
                && let Some(vr) = idx.index_expr_range(value)
            {
                let mut combined = text[next_range.start..vr.start].to_owned();
                combined.push_str(&call_txt);
                combined.push_str(&text[vr.end..next_range.end]);
                return Some(vec![TextRewrite {
                    range: stmt_range.start..next_range.end,
                    text: combined,
                }]);
            }
            // 1b: `if temp[ret_k] <op> rhs {` (or `!(...)` / `&&` / `||`)
            if let V2Stmt::If { cond, .. } = next
                && let Some(temp_node) = find_cond_temp_use(cond, ret_k)
                && let Some(tr) = idx.index_expr_range(temp_node)
                && let Some(lbrace) = idx.find_depth0_lbrace(idx.tok_at(stmt_span(next))?)
                && let Some(lb_end) = idx.tok_end(lbrace)
                && !has_comment(&text[stmt_range.start..lb_end])
            {
                let mut combined = text[next_range.start..tr.start].to_owned();
                combined.push_str(&call_txt);
                combined.push_str(&text[tr.end..lb_end]);
                return Some(vec![TextRewrite {
                    range: stmt_range.start..lb_end,
                    text: combined,
                }]);
            }
        }
    }

    // Pattern 2 (Option only): `if call(...) { ... temp[ret_k] ... }` -> `if let Some(val) = call(...) { ... val ... }`
    if is_option
        && let V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } = stmt
    {
        let if_tok = idx.tok_at(*span)?;
        let open_brace = idx.find_depth0_lbrace(if_tok)?;
        let close_brace = *idx.pairs.get(&open_brace)?;
        let open_start = idx.tok_start(open_brace)?;
        let if_start = idx.tok_start(if_tok)?;
        match cond {
            V2Expr::Call { .. } | V2Expr::MethodCall { .. } => {
                let reads = leading_temp_k_reads_in_tokens(idx, open_brace + 1, close_brace, ret_k);
                if !reads.is_empty() && !has_comment(&text[if_start..open_start]) {
                    let call_src = text[if_start + 2..open_start].trim();
                    let mut rws = vec![TextRewrite {
                        range: if_start..open_start,
                        text: format!("if let Some({val_name}) = {call_src} "),
                    }];
                    for r in reads {
                        rws.push(TextRewrite {
                            range: r,
                            text: val_name.to_owned(),
                        });
                    }
                    return Some(rws);
                }
            }
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } if matches!(
                inner.as_ref(),
                V2Expr::Call { .. } | V2Expr::MethodCall { .. }
            ) && else_body.is_empty()
                && then_body.last().is_some_and(|s| {
                    matches!(
                        s,
                        V2Stmt::Return { .. }
                            | V2Stmt::ReturnError { .. }
                            | V2Stmt::Break { .. }
                            | V2Stmt::Continue { .. }
                    )
                }) =>
            {
                let close_end = idx.tok_end(close_brace)?;
                // Find the enclosing block's closing `}` to scan trailing reads of `temp[ret_k]`.
                let mut block_end_tok = close_brace + 1;
                let mut depth = 0usize;
                while block_end_tok < idx.tokens.len() {
                    match idx.tokens[block_end_tok].kind {
                        K::LBrace => depth += 1,
                        K::RBrace if depth == 0 => break,
                        K::RBrace => depth -= 1,
                        K::Eof => break,
                        _ => {}
                    }
                    block_end_tok += 1;
                }
                let reads =
                    leading_temp_k_reads_in_tokens(idx, close_brace + 1, block_end_tok, ret_k);
                if !reads.is_empty() && !has_comment(&text[if_start..open_start]) {
                    let cond_src = text[if_start + 2..open_start].trim();
                    let call_src = cond_src.strip_prefix('!')?.trim();
                    let mut rws = vec![
                        TextRewrite {
                            range: if_start..open_start,
                            text: format!("let Some({val_name}) = {call_src} else "),
                        },
                        TextRewrite {
                            range: close_end..close_end,
                            text: ";".to_owned(),
                        },
                    ];
                    for r in reads {
                        rws.push(TextRewrite {
                            range: r,
                            text: val_name.to_owned(),
                        });
                    }
                    return Some(rws);
                }
            }
            _ => {}
        }
    }
    None
}

/// Scans tokens `start..end` (within one block) for read-only `temp[ret_k]` occurrences up to
/// the first call, raw block, or write to any temp (matching `if_let_spellings`).
fn leading_temp_k_reads_in_tokens(
    idx: &SourceIndex,
    mut k: usize,
    end: usize,
    ret_k: u8,
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    while k < end {
        match &idx.tokens[k].kind {
            K::LBrace => depth += 1,
            K::RBrace if depth == 0 => break,
            K::RBrace => depth -= 1,
            K::RawBlock(_) => break,
            K::Ident(_) if matches!(idx.tokens.get(k + 1).map(|t| &t.kind), Some(K::LParen)) => {
                break;
            }
            _ => {}
        }
        let is_temp = matches!(&idx.tokens[k].kind, K::Ident(w) if w == "temp")
            && matches!(idx.tokens.get(k + 1).map(|t| &t.kind), Some(K::LBracket))
            && matches!(idx.tokens.get(k + 2).map(|t| &t.kind), Some(K::Int(_)))
            && matches!(idx.tokens.get(k + 3).map(|t| &t.kind), Some(K::RBracket));
        if !is_temp {
            k += 1;
            continue;
        }
        let written = matches!(
            idx.tokens.get(k + 4).map(|t| &t.kind),
            Some(
                K::Assign
                    | K::PlusEq
                    | K::MinusEq
                    | K::StarEq
                    | K::SlashEq
                    | K::PercentEq
                    | K::AmpEq
                    | K::PipeEq
                    | K::CaretEq
                    | K::Dot
            )
        ) || (k > 0
            && matches!(
                idx.tokens[k - 1].kind,
                K::Amp | K::Ident(_) if matches!(&idx.tokens[k - 1].kind, K::Amp)
                    || matches!(&idx.tokens[k - 1].kind, K::Ident(w) if w == "mut")
            ));
        if written {
            break;
        }
        if matches!(idx.tokens[k + 2].kind, K::Int(v) if v == i64::from(ret_k))
            && let (Some(a), Some(b)) = (idx.tok_start(k), idx.tok_end(k + 3))
        {
            out.push(a..b);
        }
        k += 4;
    }
    out
}

/// Collect terminal runs of temp stores in execution order. Every true exit must
/// produce the same tuple; the byte verifier checks the rewritten order and operands.
fn tuple_return_body(idx: &SourceIndex, body: &[V2Stmt]) -> Option<(Vec<u8>, Vec<TextRewrite>)> {
    fn stores(
        idx: &SourceIndex,
        prefix: &[V2Stmt],
        end: usize,
        temps: &mut Vec<u8>,
    ) -> Option<TextRewrite> {
        let mut fields = Vec::new();
        let mut start = end;
        for s in prefix.iter().rev() {
            let Some((temp, rhs, range)) = idx.temp_set(s) else {
                break;
            };
            if temp >= 8 || fields.iter().any(|(k, _)| *k == temp) {
                break;
            }
            fields.push((temp, rhs));
            start = range.start;
        }
        if fields.len() < 2 || has_comment(&idx.text[start..end]) {
            return None;
        }
        fields.reverse();
        let keys = fields.iter().map(|(temp, _)| *temp).collect::<Vec<_>>();
        if temps.is_empty() {
            *temps = keys;
        } else if *temps != keys {
            return None;
        }
        let values = fields
            .into_iter()
            .map(|(_, rhs)| rhs)
            .collect::<Vec<_>>()
            .join(", ");
        Some(TextRewrite {
            range: start..end,
            text: format!("return Some(({values}));"),
        })
    }

    fn walk(
        idx: &SourceIndex,
        body: &[V2Stmt],
        temps: &mut Vec<u8>,
        edits: &mut Vec<TextRewrite>,
    ) -> Option<()> {
        for (i, stmt) in body.iter().enumerate() {
            match stmt {
                V2Stmt::Return {
                    value: Some(V2Expr::Bool(_, true)),
                    ..
                } => {
                    edits.push(stores(idx, &body[..i], idx.stmt_range(stmt)?.end, temps)?);
                }
                V2Stmt::Return {
                    value: Some(V2Expr::Bool(_, false)),
                    ..
                } => {
                    let range = idx.stmt_range(stmt)?;
                    if has_comment(&idx.text[range.clone()]) {
                        return None;
                    }
                    edits.push(TextRewrite {
                        range,
                        text: "return None;".to_owned(),
                    });
                }
                V2Stmt::Return { .. } | V2Stmt::RawAir { .. } => {
                    return None;
                }
                _ => {
                    for nested in sims_antics::v2::specialize::stmt_bodies(stmt) {
                        walk(idx, nested, temps, edits)?;
                    }
                }
            }
        }
        Some(())
    }

    let mut temps = Vec::new();
    let mut edits = Vec::new();
    walk(idx, body, &mut temps, &mut edits)?;
    let last = body.last()?;
    if !stmt_always_exits(last) {
        edits.push(stores(idx, body, idx.stmt_range(last)?.end, &mut temps)?);
    }
    (!temps.is_empty()).then_some((temps, edits))
}

/// Checks that the false arm has no explicit or implicit reads of the return temps.
fn reads_tuple_on_failure(stmts: &[V2Stmt], mask: u8) -> bool {
    sims_antics::v2::specialize::stmts_any(stmts, &|s| {
        matches!(s, V2Stmt::RawAir { .. })
            || sims_antics::v2::specialize::stmt_exprs(s)
                .into_iter()
                .any(|e| expr_temp_read_mask(e) & mask != 0)
    })
}

fn fold_tuple_call_site(
    idx: &SourceIndex,
    list: &[V2Stmt],
    i: usize,
    temps: &[u8],
) -> Option<(u8, Vec<TextRewrite>)> {
    let stmt = &list[i];
    let (range, template, start, end, suffix) = match stmt {
        V2Stmt::If {
            span,
            cond,
            then_body,
            else_body,
        } => {
            let if_tok = idx.tok_at(*span)?;
            let open = idx.find_depth0_lbrace(if_tok)?;
            let close = *idx.pairs.get(&open)?;
            let cond_range = idx.tok_start(if_tok)?..idx.tok_start(open)?;
            let mask = temps.iter().fold(0, |mask, temp| mask | (1 << temp));
            match cond {
                V2Expr::Call { .. } | V2Expr::MethodCall { .. }
                    if !reads_tuple_on_failure(else_body, mask) =>
                {
                    let call = idx.text[cond_range.start + 2..cond_range.end].trim();
                    (
                        cond_range,
                        format!("if let Some((PATTERN)) = {call} "),
                        open + 1,
                        close,
                        None,
                    )
                }
                V2Expr::Unary {
                    op: V2UnaryOp::Not,
                    inner,
                    ..
                } if matches!(
                    inner.as_ref(),
                    V2Expr::Call { .. } | V2Expr::MethodCall { .. }
                ) && else_body.is_empty()
                    && then_body.last().is_some_and(stmt_always_exits)
                    && !reads_tuple_on_failure(then_body, mask) =>
                {
                    let call = idx.text[cond_range.start + 2..cond_range.end]
                        .trim()
                        .strip_prefix('!')?
                        .trim();
                    let close_end = idx.tok_end(close)?;
                    (
                        cond_range,
                        format!("let Some((PATTERN)) = {call} else "),
                        close + 1,
                        idx.tokens.len(),
                        Some(close_end),
                    )
                }
                _ => return None,
            }
        }
        V2Stmt::Expr {
            expr: V2Expr::Try { inner, .. },
            ..
        } if matches!(
            inner.as_ref(),
            V2Expr::Call { .. } | V2Expr::MethodCall { .. }
        ) =>
        {
            let range = idx.stmt_range(stmt)?;
            let call = idx.text[range.clone()].trim();
            let from = idx.tok_at(stmt_span(list.get(i + 1)?))?;
            (
                range,
                format!("let (PATTERN) = {call}"),
                from,
                idx.tokens.len(),
                None,
            )
        }
        _ => return None,
    };
    if has_comment(&idx.text[range.clone()]) {
        return None;
    }

    let mut bindings = Vec::new();
    let mut edits = Vec::new();
    let mut read = 0;
    for &temp in temps {
        let uses = leading_temp_k_reads_in_tokens(idx, start, end, temp);
        if uses.is_empty() {
            bindings.push("_".to_owned());
        } else {
            read |= 1 << temp;
            let name = idx.fresh_name(&format!("val_{temp}"), &BTreeSet::new());
            edits.extend(uses.into_iter().map(|range| TextRewrite {
                range,
                text: name.clone(),
            }));
            bindings.push(name);
        }
    }
    if read == 0 {
        return None;
    }
    edits.push(TextRewrite {
        range,
        text: template.replacen("PATTERN", &bindings.join(", "), 1),
    });
    if let Some(at) = suffix {
        edits.push(TextRewrite {
            range: at..at,
            text: ";".to_owned(),
        });
    }
    Some((read, edits))
}

/// Behavioral lift candidates only. Keep the declaration, exits and all sites in one
/// byte-verified rewrite group, separate from the single-temp inference fallback.
pub fn tuple_return_groups_with_cache(
    text: &str,
    cache: &mut ZeroTempCache,
) -> Vec<Vec<TextRewrite>> {
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let trees = collect_private_trees(file);
    let private_names = trees.iter().map(|t| t.ident.clone()).collect();
    let mut groups = Vec::new();
    for t in trees {
        if !matches!(t.ret, ReturnAbi::Void | ReturnAbi::Bool)
            || t.frame
                .as_ref()
                .is_some_and(|frame| frame.empty || frame.kind.is_some_and(|k| k != 0))
        {
            continue;
        }
        let Some((temps, mut group)) = tuple_return_body(idx, &t.body) else {
            continue;
        };
        let key = CallKey::Private(t.ident.clone());
        let mut read = 0u8;
        let mut unsupported = false;
        for_each_stmt_list(file, |list| {
            for (i, s) in list.iter().enumerate() {
                if let Some(call) = head_call_expr(s)
                    && let Some((ck, ..)) = classify_call(call, &private_names)
                    && ck == key
                {
                    if let Some((mask, edits)) = fold_tuple_call_site(idx, list, i, &temps) {
                        read |= mask;
                        group.extend(edits);
                    } else {
                        unsupported = true;
                    }
                }
            }
        });
        if unsupported || read.count_ones() as usize != temps.len() {
            continue;
        }
        if let Some((fn_tok, _, rparen)) = idx.fn_header_tokens(t.span, &t.ident)
            && let Some(fn_start) = idx.tok_start(fn_tok)
            && let Some(rp_end) = idx.tok_end(rparen)
            && let Some(body_open) = idx.find_depth0_lbrace(rparen + 1)
            && let Some(body_open_start) = idx.tok_start(body_open)
            && !has_comment(&text[rp_end..body_open_start])
        {
            let types = vec!["i16"; temps.len()].join(", ");
            let slot_list = temps
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            group.push(TextRewrite {
                range: fn_start..fn_start,
                text: format!("#[ret(temp = [{slot_list}])] "),
            });
            group.push(TextRewrite {
                range: rp_end..body_open_start,
                text: format!(" -> Option<({types})> "),
            });
            groups.push(non_overlapping(group));
        }
    }
    groups
}

/// Lifts value-returning `#[ret(temp = k)] -> Option<i16>` / `-> i16` (`k in 0..8`) on private
/// standalone `#[bhav]` helpers and `extern` functions, folding call sites in the same group.
pub fn value_return_groups_with_cache(
    text: &str,
    cache: &mut ZeroTempCache,
) -> Vec<Vec<TextRewrite>> {
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let trees = collect_private_trees(file);
    let private_names: BTreeSet<String> = trees.iter().map(|t| t.ident.clone()).collect();
    let val_name = idx.fresh_name("val", &BTreeSet::new());

    // Track how each callable is used across the file (is it used in bool/try/return-bool position?).
    let mut used_as_bool_or_try: BTreeSet<CallKey> = BTreeSet::new();
    let mut used_in_return: BTreeSet<CallKey> = BTreeSet::new();
    for_each_stmt_list(file, |stmts| {
        for s in stmts {
            match s {
                V2Stmt::If { cond, .. } | V2Stmt::While { cond, .. } => {
                    if let Some(ce) = head_call_expr(&V2Stmt::If {
                        span: stmt_span(s),
                        cond: cond.clone(),
                        then_body: Vec::new(),
                        else_body: Vec::new(),
                    }) && let Some((key, _, _, _)) = classify_call(ce, &private_names)
                    {
                        used_as_bool_or_try.insert(key);
                    }
                }
                V2Stmt::Expr {
                    expr: V2Expr::Try { inner, .. },
                    ..
                } => {
                    if let Some((key, _, _, _)) = classify_call(inner, &private_names) {
                        used_as_bool_or_try.insert(key);
                    }
                }
                V2Stmt::Return {
                    value: Some(val), ..
                } => {
                    let inner = match val {
                        V2Expr::Unary {
                            op: V2UnaryOp::Not,
                            inner,
                            ..
                        } => inner.as_ref(),
                        other => other,
                    };
                    if let Some((key, _, _, _)) = classify_call(inner, &private_names) {
                        used_as_bool_or_try.insert(key.clone());
                        used_in_return.insert(key);
                    }
                }
                _ => {}
            }
        }
    });

    let mut groups = Vec::new();

    // Part 1: Private standalone `#[bhav]` helpers (check `ret_k = 0..8`, preferring `0`).
    for t in &trees {
        if !matches!(t.ret, ReturnAbi::Void | ReturnAbi::Bool) {
            continue;
        }
        if let Some(frame) = &t.frame
            && (frame.empty || frame.kind.is_some_and(|k| k != 0))
        {
            continue;
        }
        if t.body.is_empty() || t.body.iter().all(|s| matches!(s, V2Stmt::RawAir { .. })) {
            continue;
        }
        let key = CallKey::Private(t.ident.clone());
        if used_in_return.contains(&key) {
            continue;
        }
        let Some((fn_tok, _, rparen)) = idx.fn_header_tokens(t.span, &t.ident) else {
            continue;
        };
        let Some(fn_start) = idx.tok_start(fn_tok) else {
            continue;
        };
        let Some(rp_end) = idx.tok_end(rparen) else {
            continue;
        };
        let Some(body_open) = idx.find_depth0_lbrace(rparen + 1) else {
            continue;
        };
        let Some(body_open_start) = idx.tok_start(body_open) else {
            continue;
        };
        // A slot a call site reads wins over every slot taken only for its stored-value exits
        // (the first pass), so a helper also storing another temp keeps the value its callers
        // read (v3.3 Wave 7C-2).
        'slots: for stored_only in [false, true] {
            for ret_k in 0u8..8 {
                // Try `-> i16` first if never used as bool/`?`, else `-> Option<i16>`.
                let try_option = used_as_bool_or_try.contains(&key)
                    || analyze_private_ret_temp_k(idx, &t.body, ret_k, false).is_none();
                let Some((_, body_rws)) =
                    analyze_private_ret_temp_k(idx, &t.body, ret_k, try_option)
                else {
                    continue;
                };
                // A call site in the file reading its `temp[k]` return value takes the value; with
                // none (the second pass, once no slot has a reader), the helper is lifted only where
                // some call in the file tests it (`if f() {..}` or `f()?`, written `.is_some()`
                // later) and every value exit stores its value right before it (`temp[k] = v;
                // return true;` is `return Some(v);`, v3.3 Wave 7C-2). A helper nothing in the file
                // tests keeps its stores: another object may run it and read the temp.
                let mut site_rws = Vec::new();
                for_each_stmt_list(file, |stmts| {
                    for call_idx in 0..stmts.len() {
                        let Some(ce) = head_call_expr(&stmts[call_idx]) else {
                            continue;
                        };
                        if let Some((ck, _, _, _)) = classify_call(ce, &private_names)
                            && ck == key
                            && let Some(rws) = fold_value_call_site(
                                idx, stmts, call_idx, ret_k, try_option, &val_name,
                            )
                        {
                            site_rws.extend(rws);
                        }
                    }
                });
                if site_rws.is_empty()
                    && !(stored_only
                        && used_as_bool_or_try.contains(&key)
                        && stored_value_exits(&body_rws, ret_k))
                {
                    continue;
                }
                let ret_ty = if try_option { "Option<i16>" } else { "i16" };
                let mut group = vec![
                    TextRewrite {
                        range: fn_start..fn_start,
                        text: format!("#[ret(temp = {ret_k})] "),
                    },
                    TextRewrite {
                        range: rp_end..body_open_start,
                        text: format!(" -> {ret_ty} "),
                    },
                ];
                group.extend(body_rws);
                group.extend(site_rws);
                groups.push(non_overlapping(group));
                break 'slots;
            }
        }
    }

    // Part 2: `extern` functions declared `-> bool;` whose call sites read `temp[k]`.
    for em in collect_extern_mods(file) {
        for f in &em.fns {
            if f.ret != ReturnAbi::Bool {
                continue;
            }
            let key = CallKey::Extern {
                module: em.name.clone(),
                name: f.name.clone(),
            };
            if used_in_return.contains(&key) {
                continue;
            }
            let Some((fn_tok, _, rparen)) = idx.fn_header_tokens(f.span, &f.name) else {
                continue;
            };
            let Some(fn_start) = idx.tok_start(fn_tok) else {
                continue;
            };
            let Some(rp_end) = idx.tok_end(rparen) else {
                continue;
            };
            let Some(semi) = idx.find_stmt_semi(rparen + 1) else {
                continue;
            };
            let Some(semi_start) = idx.tok_start(semi) else {
                continue;
            };
            for ret_k in 0u8..8 {
                let mut site_rws = Vec::new();
                for_each_stmt_list(file, |stmts| {
                    for call_idx in 0..stmts.len() {
                        let Some(ce) = head_call_expr(&stmts[call_idx]) else {
                            continue;
                        };
                        if let Some((ck, _, _, _)) = classify_call(ce, &private_names)
                            && ck == key
                            && let Some(rws) =
                                fold_value_call_site(idx, stmts, call_idx, ret_k, true, &val_name)
                        {
                            site_rws.extend(rws);
                        }
                    }
                });
                if site_rws.is_empty() {
                    continue;
                }
                let mut group = vec![
                    TextRewrite {
                        range: fn_start..fn_start,
                        text: format!("#[ret(temp = {ret_k})] "),
                    },
                    TextRewrite {
                        range: rp_end..semi_start,
                        text: " -> Option<i16>".to_owned(),
                    },
                ];
                group.extend(site_rws);
                groups.push(non_overlapping(group));
                break;
            }
        }
    }

    groups
}
