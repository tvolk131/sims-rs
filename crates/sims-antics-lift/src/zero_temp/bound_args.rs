//! v3.2 Wave 6B-Lift: a pass-through call whose temps are all `#[temp(k)]` bindings in scope
//! (`#[temp(0)] let roll = random(10); .. f(sim, temps)`) as a call naming them: `f(sim, roll)`
//! to a callee whose parameters are all `#[temp(k)]`, `f(sim, temps(roll))` to one with
//! positional parameters.
//!
//! A `#[temp(k)]` binding is temp `k`'s own cell, and a `#[temp(k)]` parameter or a
//! `temps(..)` entry given the binding of its own temp stores nothing (Waves 4A/4B), so the
//! call builds the pass-through's bytes. The decompiler keeps each call only where the object
//! still builds them.

use super::*;
use sims_antics::v2::analysis::ast_walk::{stmt_blocks, walk_expr};

/// One name in scope: the temp a `#[temp(k)]` binding holds, or `None` for any other
/// binding (which shadows an outer binding of its name).
type Scoped = (Option<u8>, String);

/// The binding of temp `k` visible at the end of `scope`: the latest `#[temp(k)]` name that
/// no later binding shadows.
fn binding_for(scope: &[Scoped], k: u8) -> Option<&str> {
    for (i, (temp, name)) in scope.iter().enumerate().rev() {
        if *temp == Some(k) && !scope[i + 1..].iter().any(|(_, n)| n == name) {
            return Some(name);
        }
    }
    None
}

/// The arguments of a pass-through call `f(c0, .., temps)`: every argument before the last a
/// bare capability name, and the last `temps`. The span of `temps`.
fn trailing_temps(args: &[CallArg]) -> Option<Span> {
    let (last, contexts) = args.split_last()?;
    let V2Expr::Ident(span, w) = &last.value else {
        return None;
    };
    (w == "temps"
        && contexts
            .iter()
            .all(|a| matches!(&a.value, V2Expr::Ident(_, n) if n != "temps")))
    .then_some(*span)
}

struct Walk<'a> {
    private_names: &'a BTreeSet<String>,
    declared: &'a BTreeMap<CallKey, Vec<AbiParamSlot>>,
    idx: &'a SourceIndex,
    out: Vec<TextRewrite>,
}

impl Walk<'_> {
    fn call(&mut self, e: &V2Expr, scope: &[Scoped]) {
        // A private tree runs through any handle (`obj.f(..)`, with the cursor on it).
        let Some((key, args)) = classify_call(e, self.private_names)
            .map(|(key, _, args, _)| (key, args))
            .or_else(|| match e {
                V2Expr::MethodCall {
                    receiver,
                    method,
                    type_args,
                    args,
                    ..
                } if type_args.is_empty()
                    && matches!(receiver.as_ref(), V2Expr::Ident(..))
                    && self.private_names.contains(method) =>
                {
                    Some((CallKey::Private(method.clone()), args.as_slice()))
                }
                _ => None,
            })
        else {
            return;
        };
        let Some(temps_span) = trailing_temps(args) else {
            return;
        };
        let Some(slots) = self.declared.get(&key) else {
            return;
        };
        // A `#[stack_obj]` parameter takes no word but an argument: left to the pass-through.
        if slots.contains(&AbiParamSlot::StackObj) {
            return;
        }
        let expected = param_temp_slots(slots);
        if expected.is_empty() {
            return;
        }
        let Some(names) = expected
            .iter()
            .map(|&k| binding_for(scope, k))
            .collect::<Option<Vec<_>>>()
        else {
            return;
        };
        // A `#[temp(k)]` parameter takes its binding by name. A positional one stages its
        // argument, binding or not, so the bindings go through `temps(..)`, which stages
        // nothing for a binding at its own temp: in order, temps `0..n`.
        let text = if slots.iter().all(|s| matches!(s, AbiParamSlot::Temp(_))) {
            names.join(", ")
        } else if expected
            .iter()
            .enumerate()
            .all(|(i, &k)| usize::from(k) == i)
        {
            format!("temps({})", names.join(", "))
        } else {
            return;
        };
        let Some(start) = self.idx.span_offset(temps_span) else {
            return;
        };
        if self.idx.text.get(start..start + "temps".len()) != Some("temps") {
            return;
        }
        self.out.push(TextRewrite {
            range: start..start + "temps".len(),
            text,
        });
    }

    fn stmts(&mut self, stmts: &[V2Stmt], scope: &mut Vec<Scoped>) {
        let depth = scope.len();
        for s in stmts {
            for e in stmt_direct_exprs(s) {
                walk_expr(e, &mut |sub| self.call(sub, scope));
            }
            // Names a statement binds for its own blocks (`if let`, `for`) shadow there too.
            let inner = scope.len();
            let own_temp = match s {
                V2Stmt::Let { temp, .. } | V2Stmt::LetUninit { temp, .. } => *temp,
                _ => None,
            };
            let binds: Vec<Scoped> = s.binding_names().map(|n| (own_temp, n.clone())).collect();
            if !matches!(s, V2Stmt::Let { .. } | V2Stmt::LetUninit { .. }) {
                scope.extend(binds.iter().map(|(_, n)| (None, n.clone())));
            }
            for b in stmt_blocks(s) {
                self.stmts(b, scope);
            }
            scope.truncate(inner);
            if let V2Stmt::Let { tuple: None, .. } | V2Stmt::LetUninit { .. } = s {
                scope.extend(binds);
            } else {
                scope.extend(binds.into_iter().map(|(_, n)| (None, n)));
            }
        }
        scope.truncate(depth);
    }
}

/// Each pass-through `f([contexts,] temps)` to a callee declaring only word parameters, whose
/// temps are all `#[temp(k)]` bindings in scope, as `f([contexts,] b0, ..)` (every parameter
/// `#[temp(k)]`) or `f([contexts,] temps(b0, .., bn-1))` (positional parameters).
pub fn bound_temp_call_rewrites_with_cache(
    text: &str,
    std_globals: &BTreeMap<&'static str, usize>,
    cache: &mut ZeroTempCache,
) -> Vec<TextRewrite> {
    if !text.contains("temps)") || !text.contains("#[temp(") {
        return Vec::new();
    }
    let Some((file, idx)) = cache.get(text) else {
        return Vec::new();
    };
    let private_names: BTreeSet<String> = collect_private_trees(file)
        .into_iter()
        .map(|t| t.ident.clone())
        .collect();
    let declared = collect_declared_params(file, std_globals);
    let mut walk = Walk {
        private_names: &private_names,
        declared: &declared,
        idx,
        out: Vec::new(),
    };
    for item in &file.items {
        let V2Item::Object(obj) = item else {
            continue;
        };
        for m in &obj.members {
            let bodies: Vec<&[V2Stmt]> = match m {
                ObjectMember::Tree(t) => vec![&t.body],
                ObjectMember::ImplObject(imp) => imp.hooks.iter().map(|h| &h.body[..]).collect(),
                ObjectMember::Fn(func) => vec![&func.body],
                ObjectMember::Interaction(it) => {
                    let mut v = vec![&it.run_body[..]];
                    if let Some(g) = &it.guard
                        && let GuardBody::Block(stmts) = &g.kind
                    {
                        v.push(stmts);
                    }
                    v
                }
                ObjectMember::Functional(fun) => vec![&fun.body],
                _ => Vec::new(),
            };
            for body in bodies {
                walk.stmts(body, &mut Vec::new());
            }
        }
    }
    non_overlapping(walk.out)
}
