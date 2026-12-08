//! GUID values, variant resolution and `self` use in helpers.

use super::*;

/// The value of an object or variant `guid:` (a literal, or a `const` visible from `owner_mod`:
/// object/template-local first, then module-level and imported consts).
pub(in crate::v2::lower) fn resolve_guid_value(
    resolved: &ResolvedModule,
    owner_mod: &str,
    local_consts: &BTreeMap<String, i64>,
    value: &GuidValue,
    span: Span,
) -> Result<u32> {
    let name = match value {
        GuidValue::Lit(v) => return Ok(*v),
        GuidValue::Const(name) => name,
    };
    let v = local_consts
        .get(name)
        .copied()
        .or_else(|| {
            resolved
                .module_scopes
                .get(owner_mod)
                .and_then(|s| s.consts.get(name))
                .map(|(_, decl)| decl.value)
        })
        .ok_or_else(|| {
            Error::at(
                span,
                format!("unknown const '{name}' in 'guid:' (expected a literal or a 'const')"),
            )
        })?;
    u32::try_from(v).map_err(|_| {
        Error::at(
            span,
            format!("guid const '{name}' = {v} is out of u32 range"),
        )
    })
}

/// Resolves `variant` declarations against the primary manifest and the standalone tree ids.
/// `guids` holds each declaration's resolved `guid:` (see [`resolve_guid_value`]).
pub(in crate::v2::lower) fn resolve_variants(
    decls: &[VariantDecl],
    guids: &[Option<(Span, u32)>],
    manifest: &ObjectManifest,
    trees: &BTreeMap<String, CallableSig>,
    multi_tile: bool,
) -> Result<Vec<VariantSpec>> {
    let mut out: Vec<VariantSpec> = Vec::with_capacity(decls.len());
    for (d, guid) in decls.iter().zip(guids) {
        if d.name == manifest.name {
            return Err(Error::at(
                d.span,
                format!(
                    "variant '{}' has the primary object's name; each catalog entry needs its own",
                    d.name
                ),
            ));
        }
        if multi_tile {
            return Err(Error::at(
                d.span,
                "'variant' is not supported on multi-tile objects (their tiles own the OBJD group)",
            ));
        }
        let (gspan, guid) =
            guid.ok_or_else(|| Error::at(d.span, format!("variant '{}' needs a 'guid:'", d.name)))?;
        if guid == manifest.guid || out.iter().any(|v| v.guid == guid) {
            return Err(Error::at(
                gspan,
                format!("variant '{}' reuses GUID {guid:#010x}", d.name),
            ));
        }
        let price = match d.price {
            Some((pspan, p)) => u16::try_from(p).map_err(|_| {
                Error::at(pspan, format!("variant price {p} out of range (0..=65535)"))
            })?,
            None => manifest.price,
        };
        let tree = |r: &Option<(Span, String)>, default: Option<&TreeRef>| -> Result<u16> {
            match r {
                Some((tspan, ident)) => {
                    let sig = trees.get(ident).ok_or_else(|| {
                        Error::at(
                            *tspan,
                            format!(
                                "variant tree '{ident}' is not a standalone '#[bhav] fn' of this object"
                            ),
                        )
                    })?;
                    // The VM runs a catalog entry's init/main as the object itself, with no
                    // arguments, like the primary's.
                    if sig.context != CallContext::ObjectSelf
                        || !sig.params.is_empty()
                        || sig.frame_args.unwrap_or(0) > 4
                    {
                        return Err(Error::at(
                            *tspan,
                            format!(
                                "variant tree '{ident}' must be an object-self tree with no parameters (it runs as the object's init/main)"
                            ),
                        ));
                    }
                    Ok(sig.id)
                }
                None => match default {
                    Some(TreeRef::Id(id)) => Ok(*id),
                    // An overlay build's primary without the tree (its base keeps the entry
                    // point): the variant names none either.
                    None => Ok(0),
                    _ => Err(Error::at(
                        d.span,
                        "variant needs the primary's init/main tree ids",
                    )),
                },
            }
        };
        out.push(VariantSpec {
            name: d.name.clone(),
            guid,
            price,
            description: d
                .description
                .clone()
                .unwrap_or_else(|| manifest.description.clone()),
            init_id: tree(&d.init, manifest.init.as_ref())?,
            main_id: tree(&d.main, manifest.main.as_ref())?,
        });
    }
    Ok(out)
}

/// Validates lexical `self` usage in a helper `fn` at declaration time so unused helpers cannot
/// bypass receiver checks:
/// - Free module functions (`!in_object_scope`) cannot mention `self`.
/// - Object/template helpers with `SelfReceiver::None` cannot mention `self`.
///
/// Local bindings that shadow `self` (e.g., `for self in ...`) are respected.
pub(in crate::v2::lower) fn validate_helper_self_usage(
    fn_decl: &FnDecl,
    in_object_scope: bool,
) -> Result<()> {
    if in_object_scope && fn_decl.receiver != SelfReceiver::None {
        return Ok(());
    }
    let self_err = |span: Span| -> Error {
        if !in_object_scope {
            Error::at(
                span,
                "'self' is not available in a free function (pass an explicit parameter or define a method on the object/template)",
            )
        } else {
            Error::at(
                span,
                format!(
                    "method '{}' accesses 'self' without a receiver: add '&self' or '&mut self' as the first parameter",
                    fn_decl.name
                ),
            )
        }
    };
    fn find_self_in_expr(expr: &V2Expr, shadowed: bool) -> Option<Span> {
        if shadowed {
            return None;
        }
        match expr {
            V2Expr::Ident(span, name) if name == "self" => Some(*span),
            V2Expr::Ident(..)
            | V2Expr::Int(..)
            | V2Expr::Bool(..)
            | V2Expr::Str(..)
            | V2Expr::Path(..) => None,
            V2Expr::Field { base, .. }
            | V2Expr::Try { inner: base, .. }
            | V2Expr::MutRef { inner: base, .. }
            | V2Expr::Deref { inner: base, .. }
            | V2Expr::Unary { inner: base, .. }
            | V2Expr::Unsafe { inner: base, .. } => find_self_in_expr(base, shadowed),
            V2Expr::Index { base, index, .. } => {
                find_self_in_expr(base, shadowed).or_else(|| find_self_in_expr(index, shadowed))
            }
            V2Expr::Binary { lhs, rhs, .. } => {
                find_self_in_expr(lhs, shadowed).or_else(|| find_self_in_expr(rhs, shadowed))
            }
            V2Expr::Call { callee, args, .. } => {
                find_self_in_expr(callee, shadowed).or_else(|| {
                    args.iter()
                        .find_map(|a| find_self_in_expr(&a.value, shadowed))
                })
            }
            V2Expr::MethodCall { receiver, args, .. } => find_self_in_expr(receiver, shadowed)
                .or_else(|| {
                    args.iter()
                        .find_map(|a| find_self_in_expr(&a.value, shadowed))
                }),
            V2Expr::If {
                cond,
                then_value,
                else_value,
                ..
            } => find_self_in_expr(cond, shadowed)
                .or_else(|| find_self_in_expr(then_value, shadowed))
                .or_else(|| find_self_in_expr(else_value, shadowed)),
            V2Expr::Match {
                scrutinee, arms, ..
            } => find_self_in_expr(scrutinee, shadowed).or_else(|| {
                arms.iter()
                    .find_map(|a| find_self_in_expr(&a.value, shadowed))
            }),
            V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
                items.iter().find_map(|e| find_self_in_expr(e, shadowed))
            }
            V2Expr::Block { body, .. } => find_self_in_stmts(body, shadowed),
            V2Expr::Closure { param, body, .. } => {
                find_self_in_stmts(body, shadowed || param == "self")
            }
        }
    }
    fn find_self_in_stmts(stmts: &[V2Stmt], mut shadowed: bool) -> Option<Span> {
        for stmt in stmts {
            match stmt {
                V2Stmt::Let { init, .. } => {
                    if let Some(s) = find_self_in_expr(init, shadowed) {
                        return Some(s);
                    }
                    if stmt.binds("self") {
                        shadowed = true;
                    }
                }
                V2Stmt::LetUninit { .. } => {
                    if stmt.binds("self") {
                        shadowed = true;
                    }
                }
                V2Stmt::LetSome {
                    init, else_body, ..
                } => {
                    if let Some(s) = find_self_in_expr(init, shadowed)
                        .or_else(|| find_self_in_stmts(else_body, shadowed))
                    {
                        return Some(s);
                    }
                    if stmt.binds("self") {
                        shadowed = true;
                    }
                }
                V2Stmt::IfLetSome {
                    init,
                    then_body,
                    else_body,
                    ..
                } => {
                    if let Some(s) = find_self_in_expr(init, shadowed)
                        .or_else(|| find_self_in_stmts(then_body, shadowed || stmt.binds("self")))
                        .or_else(|| find_self_in_stmts(else_body, shadowed))
                    {
                        return Some(s);
                    }
                }
                V2Stmt::Assign { target, value, .. } => {
                    if let Some(s) = find_self_in_expr(target, shadowed)
                        .or_else(|| find_self_in_expr(value, shadowed))
                    {
                        return Some(s);
                    }
                }
                V2Stmt::Expr { expr, .. } => {
                    if let Some(s) = find_self_in_expr(expr, shadowed) {
                        return Some(s);
                    }
                }
                V2Stmt::Return { value: Some(v), .. } => {
                    if let Some(s) = find_self_in_expr(v, shadowed) {
                        return Some(s);
                    }
                }
                V2Stmt::If {
                    cond,
                    then_body,
                    else_body,
                    ..
                } => {
                    if let Some(s) = find_self_in_expr(cond, shadowed)
                        .or_else(|| find_self_in_stmts(then_body, shadowed))
                        .or_else(|| find_self_in_stmts(else_body, shadowed))
                    {
                        return Some(s);
                    }
                }
                V2Stmt::While { cond, body, .. } => {
                    if let Some(s) = find_self_in_expr(cond, shadowed)
                        .or_else(|| find_self_in_stmts(body, shadowed))
                    {
                        return Some(s);
                    }
                }
                V2Stmt::ForEach {
                    binding,
                    iter,
                    body,
                    else_body,
                    ..
                } => {
                    let iter_hit = iter
                        .exprs()
                        .into_iter()
                        .find_map(|e| find_self_in_expr(e, shadowed));
                    if let Some(s) = iter_hit
                        .or_else(|| find_self_in_stmts(body, shadowed || binding == "self"))
                        .or_else(|| {
                            else_body
                                .as_ref()
                                .and_then(|b| find_self_in_stmts(b, shadowed))
                        })
                    {
                        return Some(s);
                    }
                }
                V2Stmt::Match {
                    scrutinee, arms, ..
                } => {
                    if let Some(s) = find_self_in_expr(scrutinee, shadowed).or_else(|| {
                        arms.iter()
                            .find_map(|a| find_self_in_stmts(&a.body, shadowed))
                    }) {
                        return Some(s);
                    }
                }
                V2Stmt::WithLock {
                    lock_expr, body, ..
                } => {
                    if let Some(s) = find_self_in_expr(lock_expr, shadowed)
                        .or_else(|| find_self_in_stmts(body, shadowed))
                    {
                        return Some(s);
                    }
                }
                V2Stmt::Defer { body, .. } | V2Stmt::Block { body, .. } => {
                    if let Some(s) = find_self_in_stmts(body, shadowed) {
                        return Some(s);
                    }
                }
                V2Stmt::Guard { init, body, .. } => {
                    let hit = init
                        .exprs()
                        .into_iter()
                        .find_map(|e| find_self_in_expr(e, shadowed))
                        .or_else(|| {
                            init.bodies()
                                .into_iter()
                                .chain(std::iter::once(body.as_slice()))
                                .find_map(|b| find_self_in_stmts(b, shadowed))
                        });
                    if let Some(s) = hit {
                        return Some(s);
                    }
                }
                V2Stmt::Return { value: None, .. }
                | V2Stmt::Release { .. }
                | V2Stmt::ReturnError { .. }
                | V2Stmt::Break { .. }
                | V2Stmt::Continue { .. }
                | V2Stmt::RawAir { .. } => {}
            }
        }
        None
    }

    let param_shadows_self = fn_decl.params.iter().any(|p| p.name == "self");
    for p in &fn_decl.params {
        if let Some(def) = &p.default
            && let Some(span) = find_self_in_expr(def, false)
        {
            return Err(self_err(span));
        }
    }
    if let Some(span) = find_self_in_stmts(&fn_decl.body, param_shadows_self) {
        return Err(self_err(span));
    }
    Ok(())
}
