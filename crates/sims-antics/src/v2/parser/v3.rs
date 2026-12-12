//! v3.0 Stage 3A objects and traits: `struct`, `impl Default for`, `impl Object for`,
//! `impl Trait for`, inherent `impl`, `trait Name: Object`, and `#[interaction(..)]` /
//! `#[functional(..)]` methods.
//!
//! Each object is assembled into the v2 [`ObjectDecl`] it means and each trait into the
//! [`TemplateDecl`] it means, so lowering reads them unchanged
//! (`docs/decisions/20261205-antics-v3-stage3a-struct-trait-impl-object.md`):
//!
//! - the struct's fields are the states, in slot order from 0 (a field named `_..` of type
//!   `i16` or `[i16; K]` reserves its slots and names nothing), with the initial values
//!   `impl Default` gives (`#[derive(Default)]`: none, every field starts at zero);
//! - `impl Object for Name` holds the catalog metadata as associated consts (`NAME`, `GUID`,
//!   `PRICE`, .., `TILES`, `VARIANTS`) and the lifecycle hooks;
//! - `impl Trait for Name` is `from Trait`; its members, and an inherent `impl Name`'s, are
//!   the object's other members in source order;
//! - a method with `#[interaction("Label", ..)]` is an interaction whose `run` is the method
//!   and whose guard is the method `guard = Self::name` names (read as a guard, so it is no
//!   helper); several on one method share its action tree. On a `#[bhav] fn`, the attribute
//!   is an interaction-table entry whose action is that tree.

use super::*;
use crate::v2::ast::{CATEGORIES, CallbackEntryDecl, CallbackSlotRef, OBJECT_CONSTS};

mod attrs;
mod items;
mod members;

use attrs::{callback_entry, table_entry};

/// One `#[interaction(..)]` or `#[functional(..)]` attribute.
#[derive(Debug, Clone)]
pub(super) enum MethodAttr {
    Interaction(InteractionAttr),
    Functional(FunctionalAttr),
    Callback(CallbackAttr),
}

/// The arguments of `#[callback(N[, guard = ..])]` (on a `#[bhav] fn` only).
#[derive(Debug, Clone)]
pub(super) struct CallbackAttr {
    span: Span,
    slot: (Span, u16),
    guard: Option<GuardRef>,
}

/// `#[interaction(.., lock = self.field)]` is gone (v3.2 Wave 6D-2B): a `Mutex<()>` field
/// and its guard say the same.
const LOCK_ARG_REMOVED: &str = "'#[interaction(.., lock = ..)]' was removed: make the field a 'Mutex<()>', take it in the action ('let Some(_guard) = self.occupied.try_lock() else { return false; };') and test '!self.occupied.is_locked()' in the guard";

/// The arguments of `#[interaction("Label", key = value, ..)]`.
#[derive(Debug, Clone)]
pub(super) struct InteractionAttr {
    span: Span,
    label: String,
    autonomy: u32,
    attenuation_code: u32,
    attenuation: f32,
    flags: u32,
    flags2: u32,
    joining_index: i32,
    menu_id: Option<(Span, u16)>,
    advertises: Vec<AdvertiseDecl>,
    guard: Option<GuardRef>,
    id: Option<(Span, u16)>,
    guard_id: Option<(Span, u16)>,
    index: Option<(Span, u16)>,
    action: Option<TableAction>,
}

/// `guard = Self::name` or `guard = N`.
#[derive(Debug, Clone)]
enum GuardRef {
    Method(Span, String),
    Id(Span, u16),
}

/// The arguments of `#[functional(kind, key = value, ..)]`.
#[derive(Debug, Clone)]
pub(super) struct FunctionalAttr {
    span: Span,
    kind: String,
    kind_span: Span,
    score: Option<ConstIntExpr>,
    guard: Option<GuardRef>,
    id: Option<(Span, u16)>,
    guard_id: Option<(Span, u16)>,
}

/// A member of a struct's or trait's blocks, before its plain methods are read.
enum Pending {
    Member(Box<ObjectMember>),
    /// A plain `fn` at token `pos` (its name), read once every guard reference is known:
    /// as a guard if one names it, else as a helper.
    Fn {
        pos: usize,
        span: Span,
        name: String,
        is_pub: bool,
    },
    Interaction(Box<InteractionDecl>, Option<(Span, String)>),
    /// A functional method, with its name (and `fn` span) and its guard reference.
    Functional(Box<FunctionalDecl>, (String, Span), Option<(Span, String)>),
}

/// `struct Name { field: Type, .. }`.
struct StructDecl {
    span: Span,
    name: String,
    derive_default: Option<Span>,
    fields: Vec<Field>,
    /// Where the object goes among the file's items.
    at: usize,
}

struct Field {
    span: Span,
    name: String,
    ty: FieldTy,
}

enum FieldTy {
    State(StateType),
    /// A padding field reserving this many slots.
    Pad(u16),
}

/// `impl Default for Name { fn default() -> Self { Self { field: value, .. } } }`.
struct DefaultImpl {
    span: Span,
    target: String,
    target_span: Span,
    values: Vec<(Span, String, StateInitValue)>,
}

/// An `impl [Trait for] Name { .. }` block of a struct.
struct ImplBlock {
    span: Span,
    target: String,
    target_span: Span,
    kind: ImplKind,
    members: Vec<Pending>,
    /// The `#[interaction(.., action = ..)]` attributes on the block.
    entries: Vec<TableEntryDecl>,
}

enum ImplKind {
    Inherent,
    /// `impl Object for Name`, with its `NAME`.
    Object(Option<String>),
    Trait(String, Span),
}

/// The v3.0 objects of the file being parsed.
#[derive(Default)]
pub(super) struct V3Items {
    structs: Vec<StructDecl>,
    defaults: Vec<DefaultImpl>,
    impls: Vec<ImplBlock>,
}

/// Where a `#[test] fn` may not go.
const TEST_PLACE: &str = "a '#[test] fn' goes in its object's inherent 'impl Name' block or at the top level of the object's file (not in a trait, a trait impl or 'impl Object for')";

/// The lifecycle hook names (`impl Object for` and trait bodies).
fn is_hook_name(name: &str) -> bool {
    matches!(name, "init" | "run" | "load" | "reset" | "cleanup")
}

/// Which v3 block a member list belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    /// `impl Name`.
    Impl,
    /// `impl Trait for Name`.
    TraitImpl,
    /// `trait Name: Object`: also takes lifecycle hooks.
    Trait,
}

impl Parser {
    /// Assembles each struct's object from its fields and blocks, in the file's items where
    /// the struct is.
    pub(super) fn finish_v3(&mut self, items: &mut Vec<V2Item>) -> Result<()> {
        let v3 = std::mem::take(&mut self.v3);
        for d in &v3.defaults {
            if !v3.structs.iter().any(|s| s.name == d.target) {
                return Err(Error::at(
                    d.target_span,
                    format!(
                        "'impl Default for {}' names no struct of this file (an object's struct and its impls are written in one file)",
                        d.target
                    ),
                ));
            }
        }
        let mut impls: Vec<Option<ImplBlock>> = v3.impls.into_iter().map(Some).collect();
        for b in impls.iter().flatten() {
            if !v3.structs.iter().any(|s| s.name == b.target) {
                return Err(Error::at(
                    b.target_span,
                    format!(
                        "'impl' for '{}', which is no struct of this file (an object's struct and its impls are written in one file)",
                        b.target
                    ),
                ));
            }
        }
        let mut objects: Vec<(usize, ObjectDecl)> = Vec::new();
        for s in v3.structs {
            let defaults: Vec<&DefaultImpl> =
                v3.defaults.iter().filter(|d| d.target == s.name).collect();
            if defaults.len() > 1 {
                return Err(Error::at(
                    defaults[1].span,
                    format!("duplicate 'impl Default for {}'", s.name),
                ));
            }
            let default = defaults.first().copied();
            match (s.derive_default, default) {
                (Some(dspan), Some(_)) => {
                    return Err(Error::at(
                        dspan,
                        format!(
                            "'{}' has both '#[derive(Default)]' and 'impl Default' (keep one)",
                            s.name
                        ),
                    ));
                }
                (None, None) => {
                    return Err(Error::at(
                        s.span,
                        format!(
                            "'struct {}' needs its initial values: '#[derive(Default)]' (every field starts at zero) or 'impl Default for {}'",
                            s.name, s.name
                        ),
                    ));
                }
                _ => {}
            }
            let mut members = Vec::new();
            let mut slot: u32 = 0;
            for f in &s.fields {
                match &f.ty {
                    FieldTy::Pad(n) => slot += u32::from(*n),
                    FieldTy::State(ty) => {
                        let at = u16::try_from(slot)
                            .ok()
                            .filter(|&v| v <= crate::v2::parser::MAX_STATE_SLOT)
                            .ok_or_else(|| {
                                Error::at(
                                    f.span,
                                    format!(
                                        "field '{}' is at slot {slot}, past {}",
                                        f.name,
                                        crate::v2::parser::MAX_STATE_SLOT
                                    ),
                                )
                            })?;
                        let init = default.and_then(|d| {
                            d.values
                                .iter()
                                .find(|(_, n, _)| *n == f.name)
                                .map(|(_, _, v)| v.clone())
                        });
                        members.push(ObjectMember::State(StateDecl {
                            span: f.span,
                            name: f.name.clone(),
                            slot: Some((f.span, at)),
                            ty: ty.clone(),
                            init,
                        }));
                        slot += 1;
                    }
                }
            }
            if let Some(d) = default {
                for (vspan, name, _) in &d.values {
                    if !s
                        .fields
                        .iter()
                        .any(|f| f.name == *name && matches!(f.ty, FieldTy::State(_)))
                    {
                        return Err(Error::at(
                            *vspan,
                            format!("'{name}' is no field of '{}'", s.name),
                        ));
                    }
                }
            }
            let mut name: Option<String> = None;
            let mut from_template: Option<(String, Span)> = None;
            let mut blocks = Vec::new();
            let mut object_span: Option<Span> = None;
            let mut table_entries = Vec::new();
            for slot in impls.iter_mut() {
                let Some(b) = slot.take_if(|b| b.target == s.name) else {
                    continue;
                };
                table_entries.extend(b.entries);
                match b.kind {
                    ImplKind::Object(n) => {
                        if object_span.replace(b.span).is_some() {
                            return Err(Error::at(
                                b.span,
                                format!("duplicate 'impl Object for {}'", s.name),
                            ));
                        }
                        name = n;
                    }
                    ImplKind::Trait(t, tspan) => {
                        if let Some((prev, _)) = from_template.replace((t.clone(), tspan)) {
                            return Err(Error::at(
                                tspan,
                                format!(
                                    "'{}' already implements '{prev}': an object implements at most one trait besides 'Object'",
                                    s.name
                                ),
                            ));
                        }
                    }
                    ImplKind::Inherent => {}
                }
                blocks.push(b.members);
            }
            let Some(ospan) = object_span else {
                return Err(Error::at(
                    s.span,
                    format!(
                        "'struct {}' is an object only with 'impl Object for {}' (its 'NAME', 'GUID', ..)",
                        s.name, s.name
                    ),
                ));
            };
            let Some(name) = name else {
                return Err(Error::at(
                    ospan,
                    format!(
                        "'impl Object for {}' needs the catalog name: 'const NAME: &str = \"..\";'",
                        s.name
                    ),
                ));
            };
            members.extend(self.resolve_pending(blocks, &s.name)?);
            objects.push((
                s.at,
                ObjectDecl {
                    span: s.span,
                    name,
                    from_template,
                    members,
                    type_name: Some(s.name),
                    table_entries,
                },
            ));
        }
        for (at, decl) in objects.into_iter().rev() {
            items.insert(at, V2Item::Object(decl));
        }
        Ok(())
    }
}

/// An initial value with each `Self::NAME` read as the const `NAME`.
fn self_consts(value: StateInitValue) -> StateInitValue {
    match value {
        StateInitValue::Path(_, segs) if segs.len() == 2 && segs[0] == "Self" => {
            StateInitValue::Param(segs[1].clone())
        }
        StateInitValue::BitOr(span, a, b) => {
            StateInitValue::BitOr(span, Box::new(self_consts(*a)), Box::new(self_consts(*b)))
        }
        other => other,
    }
}
