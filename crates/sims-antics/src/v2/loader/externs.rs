//! Merging `extern` blocks across modules: ABI comparison, module-typed signatures and library matching.

use super::*;

/// `#[id(N)] fn name(p: T, ..) -> R`, for merge diagnostics.
fn extern_fn_text(f: &ExternFnDecl) -> String {
    let params: Vec<String> = f
        .ctx
        .contexts
        .iter()
        .map(|cp| cp.declaration())
        .chain(f.params.iter().map(|p| match p.slot {
            AbiParamSlot::Positional => format!("{}: {}", p.name, p.ty.display_name()),
            AbiParamSlot::Temp(n) => format!("#[temp({n})] {}: {}", p.name, p.ty.display_name()),
            AbiParamSlot::StackObj => format!("#[stack_obj] {}: {}", p.name, p.ty.display_name()),
        }))
        .collect();
    let ret = match &f.ret {
        ReturnAbi::OptionTuple { fields } => {
            let types = fields
                .iter()
                .map(|(ty, _)| ty.display_name())
                .collect::<Vec<_>>()
                .join(", ");
            let temps = fields
                .iter()
                .map(|(_, temp)| temp.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            format!(" -> Option<({types})> (temps [{temps}])")
        }
        ReturnAbi::Void => String::new(),
        ReturnAbi::Bool => " -> bool".to_owned(),
        ReturnAbi::Result => " -> Result".to_owned(),
        ReturnAbi::Value {
            ty,
            temp,
            option: false,
        } => format!(" -> {} (temp {temp})", ty.display_name()),
        ReturnAbi::Value {
            ty,
            temp,
            option: true,
        } => format!(" -> Option<{}> (temp {temp})", ty.display_name()),
        ReturnAbi::ResultValue { ty, temp } => {
            format!(" -> Result<{}> (temp {temp})", ty.display_name())
        }
    };
    let frame = match f.frame {
        Some(crate::v2::ast::ExternFrame::Args(n)) => format!(" #[frame(args = {n})]"),
        Some(crate::v2::ast::ExternFrame::Unknown) => " #[frame(args = unknown)]".to_owned(),
        None => String::new(),
    };
    format!(
        "#[id({})]{frame} fn {}({}){ret}",
        f.id,
        f.name,
        params.join(", ")
    )
}

/// Whether two extern fns call their tree the same way: parameter types and slots, and the
/// return ABI (parameter names may differ). `-> bool` and `-> Option<T>` call it the same way
/// (the second also reads the temp the true exit fills), so a declaration written as `-> bool`
/// still merges with one that types the value. Two `Option` declarations must agree on the type
/// and the temp.
fn same_extern_abi(a: &ExternFnDecl, b: &ExternFnDecl) -> bool {
    let option = |r: &ReturnAbi| {
        matches!(
            r,
            ReturnAbi::Value { option: true, .. } | ReturnAbi::OptionTuple { .. }
        )
    };
    let bool_and_option = |x: &ReturnAbi, y: &ReturnAbi| *x == ReturnAbi::Bool && option(y);
    (a.ret == b.ret || bool_and_option(&a.ret, &b.ret) || bool_and_option(&b.ret, &a.ret))
        && a.params.len() == b.params.len()
        && a.params
            .iter()
            .zip(&b.params)
            .all(|(x, y)| x.ty == y.ty && x.slot == y.slot)
}

/// Whether `ty` names a type that resolves in the declaring scope: an enum, bitflags or object of
/// a module, or `Self` (built-in types such as `Height` are the same everywhere).
fn names_a_module_type(ty: &V2Type) -> bool {
    match ty {
        V2Type::Named(name) => name == "Self" || !crate::v2::ast::is_reserved_type_name(name),
        V2Type::MutRef(inner) => names_a_module_type(inner),
        _ => false,
    }
}

/// Whether `f` names a type of its module (an enum, an object), which resolves in the scope
/// that owns its declaration.
pub(crate) fn names_module_types(f: &ExternFnDecl) -> bool {
    f.params.iter().any(|p| names_a_module_type(&p.ty))
        || matches!(&f.ret, ReturnAbi::Value { ty, .. } | ReturnAbi::ResultValue { ty, .. } if names_a_module_type(ty))
        || matches!(&f.ret, ReturnAbi::OptionTuple { fields } if fields.iter().any(|(ty, _)| names_a_module_type(ty)))
}

/// Merges two `extern mod` blocks bound to the same name, e.g. a local `extern mod globals { .. }`
/// (owned by `a_owner`) and `use std::globals::*;` (owned by `b_owner`), into one block and the
/// module that owns it.
///
/// The merged block's types resolve in its owner, so only one side may name module types: that
/// side owns the merge (otherwise the first does), and the merge is refused when both sides of
/// two modules do. A fn both declare must be the same declaration (id, parameters, return), and
/// each fn must call its tree the way every fn of the other side for that tree does. The result
/// does not depend on which side comes first. Errors point at `at`.
pub(crate) fn merge_extern_mods(
    a_owner: &str,
    a: &ExternModDecl,
    b_owner: &str,
    b: &ExternModDecl,
    at: Span,
) -> Result<(String, ExternModDecl)> {
    let typed_a = a.fns.iter().find(|f| names_module_types(f));
    let typed_b = b.fns.iter().find(|f| names_module_types(f));
    let ((base_owner, base), (extra_owner, extra)) = match (typed_a, typed_b) {
        (Some(fa), Some(fb)) if a_owner != b_owner => {
            return Err(Error::at(
                at,
                format!(
                    "extern mod '{}' cannot merge {a_owner}'s and {b_owner}'s declarations: both name types of their own module (`{}` and `{}`)",
                    a.name,
                    extern_fn_text(fa),
                    extern_fn_text(fb)
                ),
            ));
        }
        (None, Some(_)) => ((b_owner, b), (a_owner, a)),
        _ => ((a_owner, a), (b_owner, b)),
    };
    if !same_library(&a.library, &b.library) {
        let lib = |l: &Option<String>| match l {
            Some(l) => format!("semi-global library \"{l}\""),
            None => "no library".to_owned(),
        };
        return Err(Error::at(
            at,
            format!(
                "extern mod '{}' is declared for {} in {a_owner} and for {} in {b_owner}",
                a.name,
                lib(&a.library),
                lib(&b.library)
            ),
        ));
    }
    let mut merged = base.clone();
    for f in &extra.fns {
        // Every fn of the other side for the same tree, an exact duplicate's aliases too.
        if let Some(b) = base
            .fns
            .iter()
            .find(|b| b.id == f.id && !same_extern_abi(b, f))
        {
            return Err(Error::at(
                at,
                format!(
                    "extern mod '{}' calls tree {} two ways: `{}` in {base_owner} and `{}` in {extra_owner}",
                    base.name,
                    f.id,
                    extern_fn_text(b),
                    extern_fn_text(f)
                ),
            ));
        }
        if let Some(b) = base.fns.iter().find(|b| b.name == f.name) {
            // One name keeps one meaning: its declarations must agree exactly, so the merge does
            // not depend on which side comes first. The frame width is compared as declared or
            // implied (`#[frame(args = 0)]` on an argless fn is the same width), and `unknown`
            // agrees only with `unknown`.
            let same = b.id == f.id
                && b.ret == f.ret
                && b.frame_args() == f.frame_args()
                && b.ctx.same_requirements(&f.ctx)
                && same_extern_abi(b, f)
                && b.params
                    .iter()
                    .zip(&f.params)
                    .all(|(x, y)| x.name == y.name);
            if same {
                continue;
            }
            return Err(Error::at(
                at,
                format!(
                    "extern mod '{}' declares fn '{}' twice, differently: `{}` in {base_owner} and `{}` in {extra_owner}",
                    base.name,
                    f.name,
                    extern_fn_text(b),
                    extern_fn_text(f)
                ),
            ));
        }
        merged.fns.push(f.clone());
    }
    Ok((base_owner.to_owned(), merged))
}
