//! Pass 1C: `BodySlotUsage`, the scan of a tree body's `temp` and `param` reads and writes.

use super::*;

// ============================================================================
// Pass 1C: Private standalone `#[bhav]` parameter inference (`args=1..=8` & read-only `#[temp(k)]`)
// ============================================================================

impl BodySlotUsage {
    pub(super) fn scan(body: &[V2Stmt]) -> Self {
        let mut u = Self {
            temp_reads: std::array::from_fn(|_| Vec::new()),
            leading_temp_reads: std::array::from_fn(|_| Vec::new()),
            leading_stopped: 0,
            temp_written: 0,
            temp_in_raw: false,
            param_reads: std::array::from_fn(|_| Vec::new()),
            param_written: 0,
            param_in_raw: false,
            has_sleep_or_animate: false,
            has_temp_passthrough: false,
        };
        u.walk_stmts(body, true);
        u
    }

    fn walk_stmts(&mut self, stmts: &[V2Stmt], top_level: bool) {
        for s in stmts {
            match s {
                V2Stmt::Let { init, .. } => self.walk_expr(init, top_level),
                V2Stmt::LetUninit { .. } => {}
                V2Stmt::LetSome {
                    init, else_body, ..
                } => {
                    self.walk_expr(init, top_level);
                    self.leading_stopped = 0xFF;
                    self.walk_stmts(else_body, false);
                }
                V2Stmt::IfLetSome {
                    init,
                    then_body,
                    else_body,
                    ..
                } => {
                    self.walk_expr(init, top_level);
                    self.leading_stopped = 0xFF;
                    self.walk_stmts(then_body, false);
                    self.walk_stmts(else_body, false);
                }
                V2Stmt::Assign {
                    target, op, value, ..
                } => {
                    // Evaluate RHS before target write so `temp[0] = temp[0] + 1` or `slot = temp[0]`
                    // records the read before marking `temp[k]` written.
                    self.walk_expr(value, top_level);
                    if let Some(k) = bare_temp_index(target) {
                        if *op != V2AssignOp::Set
                            && let V2Expr::Index { base, .. } = target
                        {
                            self.temp_reads[usize::from(k)].push(base.span());
                        }
                        self.temp_written |= 1u8 << k;
                        self.leading_stopped |= 1u8 << k;
                    } else if let Some(k) = bare_param_index(target) {
                        self.param_written |= 1u8 << k;
                    } else {
                        self.walk_expr(target, top_level);
                    }
                }
                V2Stmt::WithLock {
                    lock_expr, body, ..
                } => {
                    self.walk_expr(lock_expr, top_level);
                    self.leading_stopped = 0xFF;
                    self.walk_stmts(body, false);
                }
                V2Stmt::Defer { body, .. }
                | V2Stmt::Block { body, .. }
                | V2Stmt::CountedFor { lowered: body, .. } => {
                    self.leading_stopped = 0xFF;
                    self.walk_stmts(body, false);
                }
                V2Stmt::While { cond, body, .. } => {
                    self.leading_stopped = 0xFF;
                    self.walk_expr(cond, false);
                    self.walk_stmts(body, false);
                }
                V2Stmt::ForEach {
                    body, else_body, ..
                } => {
                    self.leading_stopped = 0xFF;
                    self.walk_stmts(body, false);
                    if let Some(eb) = else_body {
                        self.walk_stmts(eb, false);
                    }
                }
                V2Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    self.walk_expr(cond, top_level);
                    self.leading_stopped = 0xFF;
                    self.walk_stmts(then_body, false);
                    self.walk_stmts(else_body, false);
                }
                V2Stmt::Match {
                    scrutinee, arms, ..
                } => {
                    self.walk_expr(scrutinee, top_level);
                    self.leading_stopped = 0xFF;
                    for a in arms {
                        self.walk_stmts(&a.body, false);
                    }
                }
                V2Stmt::Return { value: Some(v), .. } => {
                    self.walk_expr(v, top_level);
                    self.leading_stopped = 0xFF;
                }
                V2Stmt::Return { value: None, .. } | V2Stmt::ReturnError { .. } => {
                    self.leading_stopped = 0xFF;
                }
                V2Stmt::Expr { expr, .. } => {
                    self.walk_expr(expr, top_level);
                    self.leading_stopped = 0xFF;
                }
                V2Stmt::RawAir { code, .. } => {
                    self.leading_stopped = 0xFF;
                    if code.contains("temp") {
                        self.temp_in_raw = true;
                    }
                    if code.contains("param") {
                        self.param_in_raw = true;
                    }
                    if code.contains("animate") || code.contains("sleep") || code.contains("idle") {
                        self.has_sleep_or_animate = true;
                    }
                }
                _ => {
                    self.leading_stopped = 0xFF;
                }
            }
        }
    }

    fn mark_write_target(&mut self, e: &V2Expr) {
        if let Some(k) = bare_temp_index(e) {
            self.temp_written |= 1u8 << k;
            self.leading_stopped |= 1u8 << k;
        } else if let Some(k) = bare_param_index(e) {
            self.param_written |= 1u8 << k;
        } else {
            self.walk_expr(e, false);
        }
    }

    fn walk_expr(&mut self, e: &V2Expr, top_level: bool) {
        if let Some(k) = bare_temp_index(e)
            && let V2Expr::Index { base, .. } = e
        {
            self.temp_reads[usize::from(k)].push(base.span());
            if top_level && (self.leading_stopped & (1u8 << k)) == 0 {
                self.leading_temp_reads[usize::from(k)].push(base.span());
            }
            return;
        }
        if let Some(k) = bare_param_index(e)
            && let V2Expr::Index { base, .. } = e
        {
            self.param_reads[usize::from(k)].push(base.span());
            return;
        }
        match e {
            V2Expr::Index { base, index, .. } => {
                if matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "temp") {
                    self.temp_written = 0xFF;
                    self.leading_stopped = 0xFF;
                } else if matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "param") {
                    self.param_written = 0xFF;
                } else {
                    self.walk_expr(base, top_level);
                }
                self.walk_expr(index, top_level);
            }
            V2Expr::MutRef { inner, .. } => self.mark_write_target(inner),
            V2Expr::Field { base, .. } => self.walk_expr(base, top_level),
            V2Expr::Deref { inner, .. }
            | V2Expr::Unary { inner, .. }
            | V2Expr::Try { inner, .. } => self.walk_expr(inner, top_level),
            V2Expr::Binary { lhs, rhs, .. } => {
                self.walk_expr(lhs, top_level);
                self.walk_expr(rhs, top_level);
            }
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                for it in items {
                    self.walk_expr(it, top_level);
                }
            }
            V2Expr::Call { callee, args, .. } => {
                if let V2Expr::Ident(_, fname) = callee.as_ref() {
                    if fname == "generic_call" && args.len() < 2 {
                        self.has_temp_passthrough = true;
                    }
                    if matches!(
                        fname.as_str(),
                        "sleep"
                            | "idle"
                            | "animate"
                            | "restore_motive_tracked"
                            | "restore_two_motives_tracked"
                            | "repair_by_progress"
                    ) {
                        self.has_sleep_or_animate = true;
                    }
                }
                self.walk_expr(callee, false);
                for a in args {
                    if matches!(&a.value, V2Expr::Ident(_, w) if w == "temps") {
                        self.has_temp_passthrough = true;
                    }
                    self.walk_expr(&a.value, false);
                }
                self.leading_stopped = 0xFF;
            }
            V2Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } => {
                if let Some(chain) = crate::v2::lower::extract_builder_chain(e) {
                    if chain.noun == "Anim" {
                        self.has_sleep_or_animate = true;
                    }
                    if chain.noun == "RunTreeByName"
                        && !chain.modifiers.iter().any(|&(m, _, _, _)| m == "args")
                    {
                        self.has_temp_passthrough = true;
                    }
                    if chain.modifiers.iter().any(|&(m, _, _, _)| m == "param") {
                        self.param_written = 0xFF;
                    }
                }
                if matches!(
                    method.as_str(),
                    "set_bit" | "clear_bit" | "set" | "clear" | "set_all" | "clear_all"
                ) {
                    self.mark_write_target(receiver);
                } else {
                    self.walk_expr(receiver, top_level);
                }
                for a in args {
                    if matches!(&a.value, V2Expr::Ident(_, w) if w == "temps") {
                        self.has_temp_passthrough = true;
                    }
                    self.walk_expr(&a.value, top_level);
                }
                if !matches!(
                    method.as_str(),
                    "has_bit" | "contains" | "intersects" | "is_empty"
                ) {
                    self.leading_stopped = 0xFF;
                }
            }
            V2Expr::Closure { body, .. } => {
                self.leading_stopped = 0xFF;
                self.has_sleep_or_animate = true;
                self.walk_stmts(body, false);
            }
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => {
                self.walk_expr(cond, top_level);
                self.walk_expr(then_value, false);
                self.walk_expr(else_value, false);
            }
            V2Expr::Match {
                scrutinee, arms, ..
            } => {
                self.walk_expr(scrutinee, top_level);
                for a in arms {
                    self.walk_expr(&a.value, false);
                }
            }
            _ => {}
        }
    }
}
