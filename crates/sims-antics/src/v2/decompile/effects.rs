//! What an emitted tree does: trailing returns, exits and tested callees.

use super::*;

/// Whether indexed tree `b`, lifted as a `raw` body of its nodes with every edge written out,
/// builds with `no_trailing_return`: no branch byte names the node after its last (the
/// trailing `return true;`, which the build would refuse to leave out), and no node calls a
/// tree, whose inline arguments could run on into that node.
pub(super) fn trailing_return_droppable(b: &BhavChunk) -> bool {
    let n = b.instructions.len();
    b.instructions
        .iter()
        .all(|i| i.opcode < 0x100 && usize::from(i.on_true) != n && usize::from(i.on_false) != n)
}

/// The `#[bhav(..)]` header of lifecycle block `t` that keeps the tree's own header.
/// Summary of receiver-mutation effects, state uses, and private call edges in one emitted tree.
pub(super) struct EmittedTreeEffects {
    pub(super) mutates_self: bool,
    pub(super) mutates_me: bool,
    pub(super) mutates_stack_obj: bool,
    pub(super) returns_non_true_bool: bool,
    pub(super) states: BTreeSet<i16>,
    pub(super) self_calls: Vec<u16>,
    pub(super) inherit_calls: Vec<u16>,
    pub(super) inherit_stack_calls: Vec<u16>,
    pub(super) inherit_sim_calls: Vec<u16>,
    pub(super) tested_callees: Vec<u16>,
}

/// Checks whether a decompiled tree body already unconditionally returns on all control-flow
/// paths (matching lowering's `stmts_always_return` for `-> bool` trees).
pub(super) fn emitted_body_always_returns(body_lines: &[String]) -> bool {
    use crate::v2::ast::{MatchPattern, V2Expr, V2Item, V2Stmt};
    fn stmts_ret(stmts: &[V2Stmt]) -> bool {
        fn has_jump_to(stmts: &[V2Stmt], label: &str) -> bool {
            stmts.iter().any(|s| match s {
                V2Stmt::Break { label: Some(l), .. } | V2Stmt::Continue { label: Some(l), .. } => {
                    l == label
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
                } => has_jump_to(then_body, label) || has_jump_to(else_body, label),
                V2Stmt::Match { arms, .. } => arms.iter().any(|a| has_jump_to(&a.body, label)),
                V2Stmt::While { body, .. }
                | V2Stmt::Block { body, .. }
                | V2Stmt::CountedFor { lowered: body, .. }
                | V2Stmt::WithLock { body, .. }
                | V2Stmt::Defer { body, .. } => has_jump_to(body, label),
                V2Stmt::ForEach {
                    body, else_body, ..
                } => {
                    has_jump_to(body, label)
                        || else_body.as_deref().is_some_and(|b| has_jump_to(b, label))
                }
                V2Stmt::LetSome { else_body, .. } => has_jump_to(else_body, label),
                _ => false,
            })
        }
        fn has_any_break(stmts: &[V2Stmt], own_label: Option<&str>) -> bool {
            stmts.iter().any(|s| match s {
                V2Stmt::Break { label: None, .. } => true,
                V2Stmt::Break { label: Some(l), .. } => own_label.is_some_and(|o| o == l),
                V2Stmt::If {
                    then_body,
                    else_body,
                    ..
                }
                | V2Stmt::IfLetSome {
                    then_body,
                    else_body,
                    ..
                } => has_any_break(then_body, own_label) || has_any_break(else_body, own_label),
                V2Stmt::Match { arms, .. } => {
                    arms.iter().any(|a| has_any_break(&a.body, own_label))
                }
                V2Stmt::Block { body, .. }
                | V2Stmt::CountedFor { lowered: body, .. }
                | V2Stmt::WithLock { body, .. } => has_any_break(body, own_label),
                V2Stmt::While { body, .. } | V2Stmt::ForEach { body, .. } => {
                    own_label.is_some_and(|l| has_jump_to(body, l))
                }
                V2Stmt::LetSome { else_body, .. } => has_any_break(else_body, own_label),
                _ => false,
            })
        }
        for s in stmts {
            match s {
                V2Stmt::Return { .. } | V2Stmt::ReturnError { .. } => return true,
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
                    if !else_body.is_empty() && stmts_ret(then_body) && stmts_ret(else_body) {
                        return true;
                    }
                }
                V2Stmt::Match {
                    scrutinee, arms, ..
                } => {
                    let exhaustive = !arms.is_empty()
                        && (arms
                            .iter()
                            .any(|a| matches!(a.pattern, MatchPattern::Wildcard(_)))
                            || crate::v2::lower::extract_builder_chain(scrutinee)
                                .is_some_and(|c| c.noun == "Dialog" && c.terminal == "show"));
                    if exhaustive && arms.iter().all(|a| stmts_ret(&a.body)) {
                        return true;
                    }
                }
                V2Stmt::WithLock { body, .. } if stmts_ret(body) => return true,
                V2Stmt::Block { label, body, .. }
                    if !has_jump_to(body, label) && stmts_ret(body) =>
                {
                    return true;
                }
                V2Stmt::ForEach {
                    body,
                    else_body: Some(else_body),
                    label,
                    ..
                } if !has_any_break(body, label.as_deref()) && stmts_ret(else_body) => {
                    return true;
                }
                V2Stmt::While {
                    cond: V2Expr::Bool(_, true),
                    cancel_on_abort: false,
                    body,
                    label,
                    ..
                } if !has_any_break(body, label.as_deref()) => return true,
                _ => {}
            }
        }
        false
    }
    let wrapped = format!("fn __check() -> bool {{\n{}\n}}\n", body_lines.join("\n"));
    let Ok(file) = crate::v2::parser::parse_v2_file(&wrapped) else {
        return false;
    };
    let Some(V2Item::Fn(f)) = file.items.first() else {
        return false;
    };
    stmts_ret(&f.body)
}

/// Inspects the emitted v2 body lines of one tree to determine:
/// 1. whether the body directly mutates `self` / `me` / `stack_obj`,
/// 2. which `self.attr_<N>` state slots it actually spells, and
/// 3. which private trees / lifecycle hooks / `context = inherit` trees it calls (and tests).
pub(super) fn analyze_emitted_tree(
    body_lines: &[String],
    sim: bool,
    inherits: bool,
    self_callees: &BTreeMap<&str, u16>,
    inherit_callees: &BTreeMap<&str, u16>,
    sim_callees: &BTreeMap<&str, u16>,
) -> EmittedTreeEffects {
    use crate::v2::lexer::{TokenKind as K, tokenize};
    use crate::v2::lower::{PrimSelfEffect, prim_self_effect};

    let text = body_lines.join("\n");
    let Ok(tokens) = tokenize(&text) else {
        return EmittedTreeEffects {
            mutates_self: true,
            mutates_me: true,
            mutates_stack_obj: true,
            returns_non_true_bool: false,
            states: BTreeSet::new(),
            self_calls: Vec::new(),
            inherit_calls: Vec::new(),
            inherit_stack_calls: Vec::new(),
            inherit_sim_calls: Vec::new(),
            tested_callees: Vec::new(),
        };
    };
    let mut mutates_self = false;
    let mut mutates_me = false;
    let mut mutates_stack_obj = false;
    let mut returns_non_true_bool = false;
    let mut states = BTreeSet::new();
    let mut self_calls = Vec::new();
    let mut inherit_calls = Vec::new();
    let mut inherit_stack_calls = Vec::new();
    let mut inherit_sim_calls = Vec::new();
    let mut tested_callees = Vec::new();
    // Tracks whether `stack_obj` has been overwritten with a non-self value along the linear
    // body (conservatively true at entry in Sim/inherit trees, cleared only on direct
    // `stack_obj = <non-self>` at depth 0, restored if `stack_obj` is assigned from `self` or a
    // local/slot/temp previously holding `self`/`stack_obj`). `set_to_next` does not clear it
    // (the false branch leaves `stack_obj` unchanged and searches may land on `self`).
    let mut stack_obj_may_be_self = sim || inherits;
    let mut self_alias_vars: BTreeSet<String> = BTreeSet::new();
    let mut self_alias_raw_locals: BTreeSet<i64> = BTreeSet::new();
    let mut self_alias_raw_temps: BTreeSet<i64> = BTreeSet::new();
    let mut restored_stack_in_nested = false;
    let kind = |idx: usize| tokens.get(idx).map(|t| &t.kind);
    let is_ident = |idx: usize, s: &str| matches!(kind(idx), Some(K::Ident(n)) if n == s);
    let is_assign_op = |k: &K| {
        matches!(
            k,
            K::Assign
                | K::PlusEq
                | K::MinusEq
                | K::StarEq
                | K::SlashEq
                | K::PercentEq
                | K::AmpEq
                | K::PipeEq
                | K::CaretEq
        )
    };
    let find_matching_rparen = |lparen: usize| -> usize {
        let mut depth = 1usize;
        let mut j = lparen + 1;
        while j < tokens.len() && depth > 0 {
            match tokens[j].kind {
                K::LParen => depth += 1,
                K::RParen => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        j.saturating_sub(1)
    };
    let call_is_tested = |start_tok: usize, lparen: usize| -> bool {
        let rparen = find_matching_rparen(lparen);
        if !matches!(kind(rparen + 1), Some(K::Semicolon)) {
            return true;
        }
        let prev = start_tok.checked_sub(1).and_then(kind);
        let is_stmt_start =
            prev.is_none() || matches!(prev, Some(K::LBrace | K::RBrace | K::Semicolon));
        let is_let_discard = matches!(prev, Some(K::Assign))
            && start_tok >= 3
            && is_ident(start_tok - 2, "_")
            && is_ident(start_tok - 3, "let");
        !(is_stmt_start || is_let_discard)
    };

    for pass in 0..2 {
        if pass == 1 {
            if !restored_stack_in_nested {
                break;
            }
            stack_obj_may_be_self = sim || inherits;
        }
        let mut brace_depth = 0usize;
        for i in 0..tokens.len() {
            let is_self_root = |idx: usize,
                                stack_may_self: bool,
                                aliases: &BTreeSet<String>,
                                raw_locals: &BTreeSet<i64>,
                                raw_temps: &BTreeSet<i64>| {
                is_ident(idx, "self")
                    || (!sim && !inherits && is_ident(idx, "me"))
                    || (!inherits && stack_may_self && is_ident(idx, "stack_obj"))
                    || matches!(kind(idx), Some(K::Ident(n)) if aliases.contains(n.as_str()))
                    || (is_ident(idx, "local")
                        && matches!(kind(idx + 1), Some(K::LBracket))
                        && matches!(kind(idx + 2), Some(K::Int(n)) if raw_locals.contains(n))
                        && matches!(kind(idx + 3), Some(K::RBracket)))
                    || (is_ident(idx, "temp")
                        && matches!(kind(idx + 1), Some(K::LBracket))
                        && matches!(kind(idx + 2), Some(K::Int(n)) if raw_temps.contains(n))
                        && matches!(kind(idx + 3), Some(K::RBracket)))
            };
            let prev_is_dot = matches!(i.checked_sub(1).and_then(kind), Some(K::Dot));
            let prev_is_colon2 = matches!(i.checked_sub(1).and_then(kind), Some(K::ColonColon));
            match &tokens[i].kind {
                K::LBrace => {
                    brace_depth += 1;
                    if pass == 1 && restored_stack_in_nested {
                        stack_obj_may_be_self = true;
                    }
                }
                K::RBrace => brace_depth = brace_depth.saturating_sub(1),
                K::RawBlock(_) => {
                    mutates_self = true;
                    mutates_me = true;
                    mutates_stack_obj = true;
                }
                K::Amp if is_ident(i + 1, "mut") => {
                    // Bare `&mut stack_obj` (e.g. `SetToNext::...step(&mut stack_obj)`)
                    // rebinds the cursor register without mutating the object's state;
                    // `&mut stack_obj.attr[0]` or `&mut self.x` does mutate state.
                    let bare_stack_obj = is_ident(i + 2, "stack_obj")
                        && !matches!(kind(i + 3), Some(K::Dot | K::LBracket));
                    if !bare_stack_obj
                        && is_self_root(
                            i + 2,
                            stack_obj_may_be_self,
                            &self_alias_vars,
                            &self_alias_raw_locals,
                            &self_alias_raw_temps,
                        )
                    {
                        mutates_self = true;
                    }
                    if is_ident(i + 2, "me") {
                        mutates_me = true;
                    }
                    if !bare_stack_obj && stack_obj_may_be_self && is_ident(i + 2, "stack_obj") {
                        mutates_stack_obj = true;
                    }
                }
                K::Ident(w) => {
                    // Check `return <expr>;` (anything other than bare `return;`, `return true;`,
                    // or `return error;` requires `-> bool`).
                    if w == "return" && !prev_is_dot && !prev_is_colon2 {
                        let is_bare = matches!(kind(i + 1), Some(K::Semicolon));
                        let is_true_or_err = (is_ident(i + 1, "true") || is_ident(i + 1, "error"))
                            && matches!(kind(i + 2), Some(K::Semicolon));
                        if !is_bare && !is_true_or_err {
                            returns_non_true_bool = true;
                        }
                    }
                    // Track local/slot/temp bindings that capture `self`, `me`, or `stack_obj`.
                    if !prev_is_dot && !prev_is_colon2 {
                        if (w == "local" || w == "temp")
                            && matches!(kind(i + 1), Some(K::LBracket))
                            && let Some(K::Int(slot)) = kind(i + 2)
                            && matches!(kind(i + 3), Some(K::RBracket))
                            && matches!(kind(i + 4), Some(K::Assign))
                            && is_self_root(
                                i + 5,
                                stack_obj_may_be_self,
                                &self_alias_vars,
                                &self_alias_raw_locals,
                                &self_alias_raw_temps,
                            )
                        {
                            if w == "local" {
                                self_alias_raw_locals.insert(*slot);
                            } else {
                                self_alias_raw_temps.insert(*slot);
                            }
                        } else if w != "stack_obj" && w != "temp" && w != "param" && w != "local" {
                            let rhs_idx = if matches!(kind(i + 1), Some(K::Assign)) {
                                Some(i + 2)
                            } else if matches!(kind(i + 1), Some(K::Colon)) {
                                let mut k = i + 2;
                                while k < tokens.len()
                                    && !matches!(
                                        tokens[k].kind,
                                        K::Assign | K::Semicolon | K::LBrace
                                    )
                                {
                                    k += 1;
                                }
                                matches!(kind(k), Some(K::Assign)).then_some(k + 1)
                            } else {
                                None
                            };
                            if let Some(rhs) = rhs_idx
                                && is_self_root(
                                    rhs,
                                    stack_obj_may_be_self,
                                    &self_alias_vars,
                                    &self_alias_raw_locals,
                                    &self_alias_raw_temps,
                                )
                            {
                                self_alias_vars.insert(w.clone());
                            }
                        }
                    }
                    // Linear `stack_obj = <rhs>` tracking at top-level block depth.
                    if w == "stack_obj"
                        && !prev_is_dot
                        && !prev_is_colon2
                        && matches!(kind(i + 1), Some(K::Assign))
                    {
                        let rhs_is_self = is_self_root(
                            i + 2,
                            stack_obj_may_be_self,
                            &self_alias_vars,
                            &self_alias_raw_locals,
                            &self_alias_raw_temps,
                        ) || is_ident(i + 2, "stack_obj");
                        if rhs_is_self {
                            stack_obj_may_be_self = true;
                            if brace_depth > 0 {
                                restored_stack_in_nested = true;
                            }
                        } else if brace_depth == 0 {
                            stack_obj_may_be_self = false;
                        }
                    }
                    // Noun builder chains (`Snap::...`, `SetToNext::...`, `Headline::...`, etc.).
                    if !prev_is_dot && !prev_is_colon2 && matches!(kind(i + 1), Some(K::ColonColon))
                    {
                        match w.as_str() {
                            "SetToNext" => {
                                // Walk the chain to its `.step(...)` call.
                                let mut k = i + 2;
                                while k < tokens.len() {
                                    if matches!(kind(k), Some(K::Dot))
                                        && is_ident(k + 1, "step")
                                        && matches!(kind(k + 2), Some(K::LParen))
                                    {
                                        let rp = find_matching_rparen(k + 2);
                                        let writes_stack = rp == k + 3
                                            || (matches!(kind(k + 3), Some(K::Amp))
                                                && is_ident(k + 4, "mut")
                                                && is_ident(k + 5, "stack_obj"));
                                        if writes_stack {
                                            stack_obj_may_be_self = true;
                                            if brace_depth > 0 {
                                                restored_stack_in_nested = true;
                                            }
                                        }
                                        break;
                                    }
                                    if matches!(kind(k), Some(K::LParen)) {
                                        k = find_matching_rparen(k) + 1;
                                        continue;
                                    }
                                    if matches!(kind(k), Some(K::Semicolon | K::LBrace | K::RBrace))
                                    {
                                        break;
                                    }
                                    k += 1;
                                }
                            }
                            "Snap" | "RunTreeByName" => {
                                mutates_me = true;
                                if stack_obj_may_be_self {
                                    mutates_stack_obj = true;
                                }
                                if !sim || stack_obj_may_be_self {
                                    mutates_self = true;
                                }
                            }
                            "FindLocation" | "ChangeSuit" | "Inventory" => {
                                mutates_me = true;
                                if !sim {
                                    mutates_self = true;
                                }
                            }
                            "Headline" => {
                                let mut targets_stack = false;
                                let mut k = i + 2;
                                while k < tokens.len() {
                                    if matches!(kind(k), Some(K::Dot))
                                        && is_ident(k + 1, "on_stack_obj")
                                        && matches!(kind(k + 2), Some(K::LParen))
                                    {
                                        let rp = find_matching_rparen(k + 2);
                                        targets_stack = rp == k + 3 || is_ident(k + 3, "true");
                                        k = rp + 1;
                                        continue;
                                    }
                                    if matches!(kind(k), Some(K::LParen)) {
                                        k = find_matching_rparen(k) + 1;
                                        continue;
                                    }
                                    if matches!(kind(k), Some(K::Semicolon | K::LBrace | K::RBrace))
                                    {
                                        break;
                                    }
                                    k += 1;
                                }
                                if targets_stack {
                                    if stack_obj_may_be_self {
                                        mutates_stack_obj = true;
                                        if !inherits {
                                            mutates_self = true;
                                        }
                                    }
                                } else {
                                    mutates_me = true;
                                    if !sim {
                                        mutates_self = true;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    // Implicit-target primitive builtins (`snap`, `grab`, `drop`, `drop_onto`, `burn`, ...).
                    if !prev_is_dot && !prev_is_colon2 && matches!(kind(i + 1), Some(K::LParen)) {
                        if w == "find_best_object" {
                            stack_obj_may_be_self = true;
                            if brace_depth > 0 {
                                restored_stack_in_nested = true;
                            }
                        }
                        match prim_self_effect(w.as_str()) {
                            PrimSelfEffect::None => {}
                            PrimSelfEffect::MutatesMe => {
                                mutates_me = true;
                                if !sim {
                                    mutates_self = true;
                                }
                            }
                            PrimSelfEffect::MutatesStackObj => {
                                if stack_obj_may_be_self {
                                    mutates_stack_obj = true;
                                    if !inherits {
                                        mutates_self = true;
                                    }
                                }
                            }
                            PrimSelfEffect::MutatesBoth => {
                                mutates_me = true;
                                if stack_obj_may_be_self {
                                    mutates_stack_obj = true;
                                }
                                if !sim || stack_obj_may_be_self {
                                    mutates_self = true;
                                }
                            }
                        }
                        if w == "refresh" {
                            let rparen = find_matching_rparen(i + 1);
                            let target_tok = (i + 2 < rparen).then_some(i + 2);
                            match target_tok {
                                None => {
                                    mutates_me = true;
                                    if !sim {
                                        mutates_self = true;
                                    }
                                }
                                Some(t) => {
                                    if is_self_root(
                                        t,
                                        stack_obj_may_be_self,
                                        &self_alias_vars,
                                        &self_alias_raw_locals,
                                        &self_alias_raw_temps,
                                    ) || (!sim && matches!(kind(t), Some(K::Int(0))))
                                        || (!inherits
                                            && stack_obj_may_be_self
                                            && matches!(kind(t), Some(K::Int(1))))
                                    {
                                        mutates_self = true;
                                    }
                                    if is_ident(t, "me") || matches!(kind(t), Some(K::Int(0))) {
                                        mutates_me = true;
                                    }
                                    if stack_obj_may_be_self
                                        && (is_ident(t, "stack_obj")
                                            || matches!(kind(t), Some(K::Int(1))))
                                    {
                                        mutates_stack_obj = true;
                                    }
                                }
                            }
                        }
                        // Bare calls to `context = inherit` trees or (inside inherit) Sim trees.
                        if let Some(&callee_id) = inherit_callees.get(w.as_str()) {
                            if call_is_tested(i, i + 1) {
                                tested_callees.push(callee_id);
                            }
                            if !sim || stack_obj_may_be_self || inherits {
                                inherit_calls.push(callee_id);
                            }
                            if !sim && !inherits && stack_obj_may_be_self {
                                inherit_stack_calls.push(callee_id);
                            }
                        } else if inherits && let Some(&callee_id) = sim_callees.get(w.as_str()) {
                            if call_is_tested(i, i + 1) {
                                tested_callees.push(callee_id);
                            }
                            if stack_obj_may_be_self {
                                inherit_sim_calls.push(callee_id);
                            }
                        }
                    }
                    // `Self::callee(...)` calls to `context = inherit` or Sim trees.
                    if w == "Self"
                        && matches!(kind(i + 1), Some(K::ColonColon))
                        && let Some(K::Ident(callee_name)) = kind(i + 2)
                        && matches!(kind(i + 3), Some(K::LParen))
                    {
                        if let Some(&callee_id) = inherit_callees.get(callee_name.as_str()) {
                            if call_is_tested(i, i + 3) {
                                tested_callees.push(callee_id);
                            }
                            if !sim || stack_obj_may_be_self || inherits {
                                inherit_calls.push(callee_id);
                            }
                            if !sim && !inherits && stack_obj_may_be_self {
                                inherit_stack_calls.push(callee_id);
                            }
                        } else if inherits
                            && let Some(&callee_id) = sim_callees.get(callee_name.as_str())
                        {
                            if call_is_tested(i, i + 3) {
                                tested_callees.push(callee_id);
                            }
                            if stack_obj_may_be_self {
                                inherit_sim_calls.push(callee_id);
                            }
                        }
                    }
                    if matches!(
                        w.as_str(),
                        "destroy_self" | "set_graphic" | "set_dynamic_sprite"
                    ) && !prev_is_dot
                        && !prev_is_colon2
                        && matches!(kind(i + 1), Some(K::LParen))
                    {
                        mutates_self = true;
                        mutates_me = true;
                    }
                    if w == "remove_object"
                        && !prev_is_dot
                        && !prev_is_colon2
                        && matches!(kind(i + 1), Some(K::LParen))
                    {
                        if is_self_root(
                            i + 2,
                            stack_obj_may_be_self,
                            &self_alias_vars,
                            &self_alias_raw_locals,
                            &self_alias_raw_temps,
                        ) {
                            mutates_self = true;
                        }
                        if is_ident(i + 2, "me") {
                            mutates_me = true;
                        }
                        if stack_obj_may_be_self && is_ident(i + 2, "stack_obj") {
                            mutates_stack_obj = true;
                        }
                    }
                    if w == "lock"
                        && !prev_is_dot
                        && !prev_is_colon2
                        && matches!(kind(i + 1), Some(K::LParen))
                    {
                        if is_self_root(
                            i + 2,
                            stack_obj_may_be_self,
                            &self_alias_vars,
                            &self_alias_raw_locals,
                            &self_alias_raw_temps,
                        ) {
                            mutates_self = true;
                        }
                        if is_ident(i + 2, "me") {
                            mutates_me = true;
                        }
                        if stack_obj_may_be_self && is_ident(i + 2, "stack_obj") {
                            mutates_stack_obj = true;
                        }
                    }
                    if w == "self"
                        && !prev_is_dot
                        && matches!(kind(i + 1), Some(K::Dot))
                        && let Some(K::Ident(field)) = kind(i + 2)
                    {
                        if let Some(rest) = field.strip_prefix("attr_")
                            && let Ok(n) = rest.parse::<i16>()
                        {
                            states.insert(n);
                        }
                        if matches!(kind(i + 3), Some(K::LParen)) {
                            if let Some(&callee_id) = self_callees.get(field.as_str()) {
                                self_calls.push(callee_id);
                                if call_is_tested(i, i + 3) {
                                    tested_callees.push(callee_id);
                                }
                            }
                            if matches!(
                                field.as_str(),
                                "remove"
                                    | "refresh"
                                    | "run_functional"
                                    | "run_functional_with_icon"
                            ) {
                                mutates_self = true;
                            }
                        }
                    }
                    if w == "stack_obj"
                        && !prev_is_dot
                        && matches!(kind(i + 1), Some(K::Dot))
                        && let Some(K::Ident(field)) = kind(i + 2)
                        && matches!(kind(i + 3), Some(K::LParen))
                    {
                        if let Some(&callee_id) = sim_callees.get(field.as_str()) {
                            if call_is_tested(i, i + 3) {
                                tested_callees.push(callee_id);
                            }
                            if stack_obj_may_be_self {
                                if sim {
                                    self_calls.push(callee_id);
                                } else if inherits {
                                    inherit_sim_calls.push(callee_id);
                                }
                            }
                        }
                        if stack_obj_may_be_self
                            && matches!(
                                field.as_str(),
                                "remove"
                                    | "refresh"
                                    | "run_functional"
                                    | "run_functional_with_icon"
                            )
                        {
                            mutates_stack_obj = true;
                            if !inherits {
                                mutates_self = true;
                            }
                        }
                    }
                    if w == "me"
                        && !prev_is_dot
                        && matches!(kind(i + 1), Some(K::Dot))
                        && let Some(K::Ident(field)) = kind(i + 2)
                        && matches!(kind(i + 3), Some(K::LParen))
                        && matches!(
                            field.as_str(),
                            "remove" | "refresh" | "run_functional" | "run_functional_with_icon"
                        )
                    {
                        mutates_me = true;
                        if !sim && !inherits {
                            mutates_self = true;
                        }
                    }
                    // Detect assignments or mutating bit/flag methods on `self.*`, `me.*`,
                    // `stack_obj.*`, or tracked self-alias variables.
                    let tracks_place = is_ident(i, "self")
                        || is_ident(i, "me")
                        || (stack_obj_may_be_self && is_ident(i, "stack_obj"))
                        || self_alias_vars.contains(w.as_str());
                    if tracks_place && !prev_is_dot && !prev_is_colon2 {
                        let mut j = i + 1;
                        let mut mutated = false;
                        loop {
                            if matches!(kind(j), Some(K::Dot))
                                && let Some(K::Ident(seg)) = kind(j + 1)
                            {
                                if matches!(
                                    seg.as_str(),
                                    "set"
                                        | "clear"
                                        | "set_all"
                                        | "clear_all"
                                        | "set_bit"
                                        | "clear_bit"
                                ) && matches!(kind(j + 2), Some(K::LParen))
                                {
                                    mutated = true;
                                    break;
                                }
                                j += 2;
                            } else if matches!(kind(j), Some(K::LBracket)) {
                                let mut depth = 1usize;
                                j += 1;
                                while j < tokens.len() && depth > 0 {
                                    match tokens[j].kind {
                                        K::LBracket => depth += 1,
                                        K::RBracket => depth -= 1,
                                        _ => {}
                                    }
                                    j += 1;
                                }
                            } else {
                                break;
                            }
                        }
                        if j > i + 1 && kind(j).is_some_and(is_assign_op) {
                            mutated = true;
                        }
                        if mutated {
                            if is_self_root(
                                i,
                                stack_obj_may_be_self,
                                &self_alias_vars,
                                &self_alias_raw_locals,
                                &self_alias_raw_temps,
                            ) {
                                mutates_self = true;
                            }
                            if is_ident(i, "me") {
                                mutates_me = true;
                            }
                            if stack_obj_may_be_self && is_ident(i, "stack_obj") {
                                mutates_stack_obj = true;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    EmittedTreeEffects {
        mutates_self,
        mutates_me,
        mutates_stack_obj,
        returns_non_true_bool,
        states,
        self_calls,
        inherit_calls,
        inherit_stack_calls,
        inherit_sim_calls,
        tested_callees,
    }
}
