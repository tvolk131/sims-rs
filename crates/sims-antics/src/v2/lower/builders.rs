//! Compile-time noun builders (`Anim`, `Route`, `Snap`, `GoToRelative`, `Rel`, `Dialog`,
//! `CreateObject`, `PlaySound`, `SetToNext`, `PushInteraction`, `RunTreeByName`, `Inventory`,
//! `Headline`, `SpecialEffect`, `ChangeSuit`, `FindLocation`, `Reach`, `Breakpoint`, `Distance`,
//! `UiEffect`).
//!
//! Each builder parses as ordinary Rust method-chain syntax (`Noun::ctor(...).opt(...).verb(...)`)
//! and lowers directly to its exact single `.air` primitive with zero runtime overhead and zero
//! named call arguments.

use super::*;

mod anim;
pub(super) use anim::ANIM_EVENT_SCRATCH;
pub(crate) use anim::anim_step_cond;
mod create_sound;
mod dialog;
mod dispatch;
mod effects;
mod interactions;
mod motion;
mod rel;
mod spatial;

/// Built-in compile-time noun builder type names.
pub(crate) const BUILDER_NOUNS: &[&str] = &[
    "Anim",
    "Route",
    "Snap",
    "GoToRelative",
    "Rel",
    "Dialog",
    "CreateObject",
    "PlaySound",
    "SetToNext",
    "PushInteraction",
    "RunTreeByName",
    "Inventory",
    "Headline",
    "SpecialEffect",
    "ChangeSuit",
    "FindLocation",
    "Reach",
    "Breakpoint",
    "Distance",
    "UiEffect",
];

#[must_use]
pub(crate) fn is_builder_noun(name: &str) -> bool {
    BUILDER_NOUNS.contains(&name)
}

/// Unwrapped representation of a compile-time noun builder chain:
/// `Noun::ctor::<T>(ctor_args).mod1(a1)...terminal(terminal_args)`.
#[derive(Debug)]
pub(crate) struct BuilderChain<'e> {
    pub noun: &'e str,
    pub ctor: &'e str,
    pub ctor_span: Span,
    pub ctor_type_args: &'e [V2Type],
    pub ctor_args: &'e [CallArg],
    /// Modifier steps in source order (excluding the terminal method).
    pub modifiers: Vec<(&'e str, &'e [CallArg], &'e [V2Type], Span)>,
    pub terminal: &'e str,
    pub terminal_args: &'e [CallArg],
    pub terminal_type_args: &'e [V2Type],
    pub terminal_span: Span,
}

/// Unwraps a method-call chain rooted at `Noun::ctor(...)` where `Noun` is in [`BUILDER_NOUNS`].
/// Returns `None` if `expr` is not a method call rooted at a builder constructor.
#[must_use]
pub(crate) fn extract_builder_chain(expr: &V2Expr) -> Option<BuilderChain<'_>> {
    let V2Expr::MethodCall {
        span: terminal_span,
        receiver,
        method: terminal,
        type_args: terminal_type_args,
        args: terminal_args,
    } = expr
    else {
        return None;
    };
    let mut modifiers = Vec::new();
    let mut cur = receiver.as_ref();
    loop {
        match cur {
            V2Expr::MethodCall {
                span,
                receiver: next,
                method,
                type_args,
                args,
            } => {
                modifiers.push((
                    method.as_str(),
                    args.as_slice(),
                    type_args.as_slice(),
                    *span,
                ));
                cur = next.as_ref();
            }
            V2Expr::Call {
                span: ctor_span,
                callee,
                type_args: ctor_type_args,
                args: ctor_args,
            } => {
                let V2Expr::Path(_, segs) = callee.as_ref() else {
                    return None;
                };
                let [noun, ctor] = segs.as_slice() else {
                    return None;
                };
                if !is_builder_noun(noun) {
                    return None;
                }
                modifiers.reverse();
                return Some(BuilderChain {
                    noun: noun.as_str(),
                    ctor: ctor.as_str(),
                    ctor_span: *ctor_span,
                    ctor_type_args: ctor_type_args.as_slice(),
                    ctor_args: ctor_args.as_slice(),
                    modifiers,
                    terminal: terminal.as_str(),
                    terminal_args: terminal_args.as_slice(),
                    terminal_type_args: terminal_type_args.as_slice(),
                    terminal_span: *terminal_span,
                });
            }
            _ => return None,
        }
    }
}

/// Requires `arg` to be an explicit `&mut expr` borrow, returning the inner place expression.
pub(super) fn require_mut_ref<'e>(arg: &'e CallArg, what: &str) -> Result<&'e V2Expr> {
    match &arg.value {
        V2Expr::MutRef { inner, .. } => Ok(inner.as_ref()),
        _ => Err(Error::at(
            arg.span,
            format!("{what} writes its output in place; pass it as '&mut var'"),
        )),
    }
}

/// Rejects type arguments on a builder constructor or method that takes none.
fn reject_type_args(type_args: &[V2Type], span: Span, what: &str) -> Result<()> {
    if !type_args.is_empty() {
        return Err(Error::at(
            span,
            format!("{what} does not accept type arguments"),
        ));
    }
    Ok(())
}

/// Rejects duplicate builder modifiers.
fn set_once<T>(slot: &mut Option<T>, val: T, span: Span, noun: &str, method: &str) -> Result<()> {
    if slot.is_some() {
        return Err(Error::at(
            span,
            format!("duplicate '{noun}::{method}()' modifier"),
        ));
    }
    *slot = Some(val);
    Ok(())
}

/// Requires exactly `n` positional arguments.
fn expect_arity<'e>(
    args: &'e [CallArg],
    n: usize,
    span: Span,
    what: &str,
) -> Result<&'e [CallArg]> {
    if args.len() != n {
        return Err(Error::at(
            span,
            format!("{what} expects {n} argument(s), found {}", args.len()),
        ));
    }
    Ok(args)
}

fn format_pad_suffix(pads: &mut [(u8, u8)]) -> String {
    if pads.is_empty() {
        return String::new();
    }
    pads.sort_unstable();
    let bytes: Vec<String> = pads.iter().map(|(i, v)| format!("{i}: {v:#04x}")).collect();
    format!(" pad({})", bytes.join(", "))
}
