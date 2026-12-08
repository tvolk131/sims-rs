//! Statement and expression walks, expression printing, and the non-yielding call and raw builtin tables.

use super::*;

// ---------------------------------------------------------------------------------------
// Walking
// ---------------------------------------------------------------------------------------

/// The expressions a statement holds directly (not those of nested statements).
pub fn stmt_exprs(s: &V2Stmt) -> Vec<&V2Expr> {
    match s {
        V2Stmt::Let { init, .. }
        | V2Stmt::LetSome { init, .. }
        | V2Stmt::IfLetSome { init, .. } => {
            vec![init]
        }
        V2Stmt::Assign { target, value, .. } => vec![target, value],
        V2Stmt::Guard { init, .. } => init.exprs(),
        V2Stmt::While { cond, .. } | V2Stmt::If { cond, .. } => vec![cond],
        V2Stmt::ForEach { iter, .. } => iter.exprs(),
        V2Stmt::Match { scrutinee, .. } => vec![scrutinee],
        V2Stmt::Return { value: Some(v), .. } => vec![v],
        V2Stmt::Expr { expr, .. } => vec![expr],
        _ => Vec::new(),
    }
}

/// The statement lists nested in a statement.
pub fn stmt_blocks(s: &V2Stmt) -> Vec<&[V2Stmt]> {
    match s {
        V2Stmt::IfLetSome {
            init,
            then_body,
            else_body,
            ..
        } => {
            let mut out = crate::v2::specialize::closure_bodies(init);
            out.extend([then_body.as_slice(), else_body.as_slice()]);
            out
        }
        V2Stmt::While { body, .. } | V2Stmt::Block { body, .. } => vec![body],
        V2Stmt::Guard { init, body, .. } => {
            let mut out = init.bodies();
            out.push(body);
            out
        }
        V2Stmt::ForEach {
            body, else_body, ..
        } => std::iter::once(body.as_slice())
            .chain(else_body.as_deref())
            .collect(),
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            let mut out = crate::v2::specialize::closure_bodies(cond);
            out.extend([then_body.as_slice(), else_body.as_slice()]);
            out
        }
        V2Stmt::Match { arms, .. } => arms.iter().map(|a| a.body.as_slice()).collect(),
        // The diverging `{ ..; return ..; }` branches of `let x = if .. / match ..`, plus any
        // closure bodies in a `let` initializer.
        V2Stmt::Let { init, .. } => {
            let mut out = crate::v2::specialize::init_blocks(init);
            out.extend(crate::v2::specialize::closure_bodies(init));
            out
        }
        V2Stmt::Expr { expr, .. } => crate::v2::specialize::closure_bodies(expr),
        // The closures of an `if` / `while` test, a result or a store: the search closures
        // `if objs.any(|p| ..)`, `return objs.any(|p| ..);`.
        V2Stmt::Assign { value: e, .. }
        | V2Stmt::Return { value: Some(e), .. }
        | V2Stmt::LetSome { init: e, .. } => {
            let mut out = crate::v2::specialize::closure_bodies(e);
            if let V2Stmt::LetSome { else_body, .. } = s {
                out.insert(0, else_body);
            }
            out
        }
        _ => Vec::new(),
    }
}

fn args_exprs(args: &[CallArg]) -> impl Iterator<Item = &V2Expr> {
    args.iter().map(|a| &a.value)
}

pub fn subexprs(e: &V2Expr) -> Vec<&V2Expr> {
    match e {
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => items.iter().collect(),
        V2Expr::Field { base, .. } => vec![base],
        V2Expr::Index { base, index, .. } => vec![base, index],
        V2Expr::Deref { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Unsafe { inner, .. }
        | V2Expr::Try { inner, .. } => vec![inner],
        V2Expr::Binary { lhs, rhs, .. } => vec![lhs, rhs],
        V2Expr::Call { callee, args, .. } => std::iter::once(callee.as_ref())
            .chain(args_exprs(args))
            .collect(),
        V2Expr::MethodCall { receiver, args, .. } => std::iter::once(receiver.as_ref())
            .chain(args_exprs(args))
            .collect(),
        V2Expr::Match {
            scrutinee, arms, ..
        } => std::iter::once(scrutinee.as_ref())
            .chain(arms.iter().map(|a| &a.value))
            .collect(),
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => vec![cond, then_value, else_value],
        _ => Vec::new(),
    }
}

pub fn walk_expr<'a>(e: &'a V2Expr, f: &mut dyn FnMut(&'a V2Expr)) {
    f(e);
    for c in subexprs(e) {
        walk_expr(c, f);
    }
}

pub fn walk_stmts<'a>(list: &'a [V2Stmt], f: &mut dyn FnMut(&'a V2Stmt)) {
    for s in list {
        f(s);
        for b in stmt_blocks(s) {
            walk_stmts(b, f);
        }
    }
}

/// Whether any expression in `list` (nested statements included) satisfies `pred`.
pub fn any_expr(list: &[V2Stmt], pred: &mut dyn FnMut(&V2Expr) -> bool) -> bool {
    let mut found = false;
    walk_stmts(list, &mut |s| {
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| found |= pred(x));
        }
    });
    found
}

pub fn is_ident(e: &V2Expr, name: &str) -> bool {
    matches!(e, V2Expr::Ident(_, n) if n == name)
}

/// Whether `.air` code names the v2 binding `name`: by its own name, or by the frame word
/// it lowers to (`__v_<name>_<n>`, which a raw block may read).
pub fn raw_names(code: &str, name: &str) -> bool {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|w| w == name || let_source_name(w) == Some(name))
}

/// Whether `list` names `name` anywhere: in an expression or in raw code.
pub fn names_anywhere(list: &[V2Stmt], name: &str) -> bool {
    let mut raw = false;
    walk_stmts(list, &mut |s| {
        if let V2Stmt::RawAir { code, .. } = s {
            raw |= raw_names(code, name);
        }
    });
    raw || any_expr(list, &mut |x| is_ident(x, name))
}

pub fn mentions_ident(e: &V2Expr, name: &str) -> Option<Span> {
    let mut at = None;
    walk_expr(e, &mut |x| {
        if at.is_none() && is_ident(x, name) {
            at = Some(x.span());
        }
    });
    at
}

/// Renders an expression as source text (`None` for forms not worth spelling out).
/// `text` as a v2 string literal, or `None` when it holds a control character v2's
/// escapes (`\"`, `\\`, `\n`, `\r`, `\t`, `\0`) do not spell.
fn v2_string(text: &str) -> Option<String> {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => return None,
            c => out.push(c),
        }
    }
    out.push('"');
    Some(out)
}

pub fn print_expr(e: &V2Expr) -> Option<String> {
    let child = |c: &V2Expr| -> Option<String> {
        let s = print_expr(c)?;
        Some(if matches!(c, V2Expr::Binary { .. } | V2Expr::If { .. }) {
            format!("({s})")
        } else {
            s
        })
    };
    let args = |args: &[CallArg]| -> Option<String> {
        let mut out = Vec::new();
        for a in args {
            out.push(print_expr(&a.value)?);
        }
        Some(out.join(", "))
    };
    // `call_with_temps!(f(..))`: the call without its marker, in the macro.
    if crate::v2::temp_args::is_call_with_temps(e) {
        let mut call = e.clone();
        if let V2Expr::Call { args, .. } | V2Expr::MethodCall { args, .. } = &mut call {
            args.pop();
        }
        return Some(format!(
            "{}!({})",
            crate::v2::temp_args::CALL_WITH_TEMPS,
            print_expr(&call)?
        ));
    }
    Some(match e {
        V2Expr::Int(_, v) => v.to_string(),
        V2Expr::Bool(_, b) => b.to_string(),
        V2Expr::Str(_, s) => v2_string(s)?,
        V2Expr::Ident(_, n) => n.clone(),
        V2Expr::Path(_, segs) => segs.join("::"),
        V2Expr::Array(_, items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(print_expr(item)?);
            }
            format!("[{}]", out.join(", "))
        }
        V2Expr::Field { base, field, .. } => format!("{}.{field}", child(base)?),
        V2Expr::Index { base, index, .. } => format!("{}[{}]", child(base)?, print_expr(index)?),
        V2Expr::Unsafe { inner, .. } => format!("unsafe {{ {} }}", print_expr(inner)?),
        V2Expr::Deref { inner, .. } => format!("*{}", child(inner)?),
        V2Expr::MutRef { inner, .. } => format!("&mut {}", child(inner)?),
        V2Expr::Unary { op, inner, .. } => {
            let op = match op {
                V2UnaryOp::Not => "!",
                V2UnaryOp::Neg => "-",
                V2UnaryOp::AsI16 => return Some(format!("{} as i16", child(inner)?)),
            };
            format!("{op}{}", child(inner)?)
        }
        V2Expr::Binary {
            lhs,
            op: V2BinOp::FlagTest,
            rhs,
            ..
        } => {
            let receiver = match lhs.as_ref() {
                V2Expr::Unary { .. } | V2Expr::Deref { .. } | V2Expr::MutRef { .. } => {
                    format!("({})", print_expr(lhs)?)
                }
                V2Expr::Int(_, v) if *v < 0 => format!("({})", print_expr(lhs)?),
                _ => child(lhs)?,
            };
            format!("{receiver}.has_bit({})", print_expr(rhs)?)
        }
        V2Expr::Binary { lhs, op, rhs, .. } => {
            format!("{} {} {}", child(lhs)?, binop_str(*op)?, child(rhs)?)
        }
        V2Expr::Call {
            callee,
            args: a,
            type_args,
            ..
        } if type_args.is_empty() => {
            format!("{}({})", print_expr(callee)?, args(a)?)
        }
        V2Expr::MethodCall {
            receiver,
            method,
            args: a,
            type_args,
            ..
        } if type_args.is_empty() => format!("{}.{method}({})", child(receiver)?, args(a)?),
        V2Expr::Try { inner, .. } => format!("{}?", child(inner)?),
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            let tail = match else_value.as_ref() {
                V2Expr::If { .. } => print_expr(else_value)?,
                other => format!("{{ {} }}", print_expr(other)?),
            };
            format!(
                "if {} {{ {} }} else {tail}",
                print_expr(cond)?,
                print_expr(then_value)?
            )
        }
        _ => return None,
    })
}

pub fn binop_str(op: V2BinOp) -> Option<&'static str> {
    Some(match op {
        V2BinOp::Or => "||",
        V2BinOp::And => "&&",
        V2BinOp::Eq => "==",
        V2BinOp::Ne => "!=",
        V2BinOp::Lt => "<",
        V2BinOp::Le => "<=",
        V2BinOp::Gt => ">",
        V2BinOp::Ge => ">=",
        V2BinOp::FlagTest => return None,
        V2BinOp::Add => "+",
        V2BinOp::Sub => "-",
        V2BinOp::Mul => "*",
        V2BinOp::Div => "/",
        V2BinOp::Mod => "%",
        V2BinOp::BitAnd => "&",
        V2BinOp::BitOr => "|",
        V2BinOp::BitXor => "^",
    })
}

/// The comparison that `!(a op b)` equals.
pub fn flipped(op: V2BinOp) -> Option<V2BinOp> {
    Some(match op {
        V2BinOp::Eq => V2BinOp::Ne,
        V2BinOp::Ne => V2BinOp::Eq,
        V2BinOp::Lt => V2BinOp::Ge,
        V2BinOp::Le => V2BinOp::Gt,
        V2BinOp::Gt => V2BinOp::Le,
        V2BinOp::Ge => V2BinOp::Lt,
        _ => return None,
    })
}

/// A side-effect-free place (`x`, `self.a`, `temp[2]`, `Table.e`) as text.
pub fn place_key(e: &V2Expr) -> Option<String> {
    match e {
        V2Expr::Ident(_, n) => Some(n.clone()),
        V2Expr::Path(_, segs) => Some(segs.join("::")),
        V2Expr::Field { base, field, .. } => Some(format!("{}.{field}", place_key(base)?)),
        V2Expr::Index { base, index, .. } => {
            let idx = match index.as_ref() {
                V2Expr::Int(_, v) => v.to_string(),
                other => place_key(other)?,
            };
            Some(format!("{}[{idx}]", place_key(base)?))
        }
        _ => None,
    }
}

/// A value a `match` arm can name: a literal, a const, or an enum path.
pub fn pattern_text(e: &V2Expr) -> Option<String> {
    match e {
        V2Expr::Int(_, v) => Some(v.to_string()),
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => match inner.as_ref() {
            V2Expr::Int(_, v) => Some(format!("-{v}")),
            _ => None,
        },
        V2Expr::Path(_, segs) if segs.len() == 2 => Some(segs.join("::")),
        // A `match` arm takes no other identifier, not even a `const`.
        _ => None,
    }
}

/// Calls inside a `loop` that never yield (and are not shadowed by a user definition).
pub const NON_YIELDING_CALLS: &[&str] = &[
    "random",
    "can_afford",
    "debit_funds",
    "credit_funds",
    "play_sound",
    "stop_all_sounds",
    "refresh",
    "set_graphic",
    "set_motive_change",
    "clear_motive_changes",
    "action_label",
    "set_dynamic_sprite",
    "inc_lt",
    "dec_gt",
    "breakpoint",
    "show_string",
    "Some",
    // `expr(a > b, 0xNN)`: one comparison node.
    "expr",
];

/// Methods that never yield: among them every bitflags method, the list forms
/// (`set_all([A, B])`, [`crate::v2::ast::FLAG_LIST_METHODS`]) too.
pub const NON_YIELDING_METHODS: &[&str] = &[
    "is_type",
    "set",
    "clear",
    "contains",
    "intersects",
    "is_empty",
    "set_all",
    "clear_all",
    "contains_all",
    "contains_any",
    "play_sound",
    "stop_all_sounds",
    "refresh",
    "debit_funds",
    "credit_funds",
];

/// `.air` primitives a v2 builtin spells with the same operands, with that spelling.
///
/// Primitives whose v2 spelling takes different operands are left out, since a raw block
/// holding them is often the only way to say it: an unpadded `play_sound` (v2 names a
/// declared `sound`), `stop_all_sounds` and `push_interaction`
/// (v2 picks the target from the tree's context), `test_object_type` as a statement,
/// `set_to_next` outside a loop, and `stack_obj :=` (not every source has a v2 spelling).
/// `play_sound` with `pad(..)` bytes, `clear_motive_changes` and `reach` are judged operand by
/// operand in `FileLinter::raw_native_form`.
pub const RAW_BUILTINS: &[(&str, &str)] = &[
    ("action_string", "action_label(table, index)"),
    ("refresh", "refresh(target, mode)"),
    ("go_to_relative", "GoToRelative::at(...).run()"),
    ("run_tree_by_name", "RunTreeByName::new(...).run()"),
    ("manage_inventory", "Inventory::...run()"),
    ("show_string", "show_string(table, index)"),
    ("set_headline", "Headline::...show()"),
    ("special_effect", "SpecialEffect::...play()"),
    ("breakpoint", "breakpoint(...)"),
    ("notify_idle", "notify_out_of_idle()"),
];
