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
    lock: Option<(Span, String)>,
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
    /// The arguments of `#[interaction(..)]` / `#[functional(..)]`, after its name.
    pub(super) fn parse_method_attr(&mut self, span: Span, name: &str) -> Result<MethodAttr> {
        self.expect(&TokenKind::LParen, "'('")?;
        let mut seen = BTreeSet::new();
        let mut key_of = |p: &mut Self| -> Result<Option<(String, Span)>> {
            if !p.eat(&TokenKind::Comma) || p.peek().kind == TokenKind::RParen {
                p.expect(&TokenKind::RParen, "')'")?;
                return Ok(None);
            }
            let (key, kspan) = p.expect_ident("attribute argument name")?;
            if !seen.insert(key.clone()) {
                return Err(Error::at(kspan, format!("duplicate '{key}'")));
            }
            p.expect(&TokenKind::Assign, "'='")?;
            Ok(Some((key, kspan)))
        };
        // `guard = Self::name` or `guard = N`.
        let guard_ref = |p: &mut Self| -> Result<GuardRef> {
            Ok(if let TokenKind::Int(_) = p.peek().kind {
                let gspan = p.span();
                GuardRef::Id(gspan, p.expect_u16("guard tree id")?)
            } else {
                let (gspan, m) = p.parse_self_method_ref()?;
                GuardRef::Method(gspan, m)
            })
        };
        if name == "callback" {
            let sspan = self.span();
            let slot = (sspan, self.expect_u16("callback-table entry number")?);
            let mut attr = CallbackAttr {
                span,
                slot,
                guard: None,
            };
            while let Some((key, kspan)) = key_of(self)? {
                match key.as_str() {
                    "guard" => attr.guard = Some(guard_ref(self)?),
                    other => {
                        return Err(Error::at(
                            kspan,
                            format!("unknown '#[callback]' argument '{other}' (expected 'guard')"),
                        ));
                    }
                }
            }
            return Ok(MethodAttr::Callback(attr));
        }
        if name == "functional" {
            let (kind, kind_span) = self.expect_ident("functional kind (e.g. 'prep', 'cook')")?;
            let mut attr = FunctionalAttr {
                span,
                kind,
                kind_span,
                score: None,
                guard: None,
                id: None,
                guard_id: None,
            };
            while let Some((key, kspan)) = key_of(self)? {
                match key.as_str() {
                    "score" => attr.score = Some(self.parse_const_int_expr()?),
                    "guard" => attr.guard = Some(guard_ref(self)?),
                    "id" => attr.id = Some((kspan, self.expect_u16("BHAV id")?)),
                    "guard_id" => attr.guard_id = Some((kspan, self.expect_u16("guard BHAV id")?)),
                    other => {
                        return Err(Error::at(
                            kspan,
                            format!(
                                "unknown '#[functional]' argument '{other}' (expected 'score', 'guard', 'id' or 'guard_id')"
                            ),
                        ));
                    }
                }
            }
            return Ok(MethodAttr::Functional(attr));
        }
        let (label, _) = self.expect_string("interaction label")?;
        let mut attr = InteractionAttr {
            span,
            label,
            autonomy: 50,
            attenuation_code: 0,
            attenuation: 0.02,
            flags: 0,
            flags2: 0,
            joining_index: -1,
            menu_id: None,
            advertises: Vec::new(),
            lock: None,
            guard: None,
            id: None,
            guard_id: None,
            index: None,
            action: None,
        };
        while let Some((key, kspan)) = key_of(self)? {
            match key.as_str() {
                "autonomy" => attr.autonomy = self.expect_u32("autonomy")?,
                "attenuation_code" => {
                    attr.attenuation_code = self.expect_u32("attenuation_code")?
                }
                "attenuation" => {
                    attr.attenuation = self.parse_signed_float("attenuation")?.0 as f32;
                }
                "flags" => attr.flags = self.expect_u32("interaction flags")?,
                "flags2" => attr.flags2 = self.expect_u32("interaction flags2")?,
                "joining_index" => attr.joining_index = self.expect_i32("joining_index")?,
                "menu_id" => {
                    let mspan = self.span();
                    attr.menu_id = Some((mspan, self.expect_u16("menu_id")?));
                }
                "advertises" => {
                    self.expect(&TokenKind::LBracket, "'['")?;
                    while !self.eat(&TokenKind::RBracket) {
                        attr.advertises.push(self.parse_advertise_entry()?);
                        if !self.eat(&TokenKind::Comma) {
                            self.expect(&TokenKind::RBracket, "']'")?;
                            break;
                        }
                    }
                }
                "lock" => {
                    let lspan = self.span();
                    let (base, bspan) = self.expect_ident("'self'")?;
                    if base != "self" {
                        return Err(Error::at(
                            bspan,
                            format!(
                                "'lock' must name a bool field of 'self' (e.g. 'lock = self.occupied'), found '{base}'"
                            ),
                        ));
                    }
                    self.expect(&TokenKind::Dot, "'.'")?;
                    let (field, _) = self.expect_ident("field name")?;
                    attr.lock = Some((lspan, field));
                }
                "guard" => attr.guard = Some(guard_ref(self)?),
                "id" => attr.id = Some((kspan, self.expect_u16("BHAV id")?)),
                "guard_id" => attr.guard_id = Some((kspan, self.expect_u16("guard BHAV id")?)),
                "index" => attr.index = Some((kspan, self.expect_u16("table index")?)),
                "action" => {
                    let aspan = self.span();
                    attr.action = Some(if let TokenKind::Int(_) = self.peek().kind {
                        TableAction::Id(aspan, self.expect_u16("action tree id")?)
                    } else {
                        let (module, _) = self.expect_ident("'module::name' or a tree id")?;
                        self.expect(&TokenKind::ColonColon, "'::'")?;
                        let (name, _) = self.expect_ident("library tree name")?;
                        TableAction::Path(aspan, module, name)
                    });
                }
                other => {
                    return Err(Error::at(
                        kspan,
                        format!("unknown '#[interaction]' argument '{other}'"),
                    ));
                }
            }
        }
        Ok(MethodAttr::Interaction(attr))
    }

    /// `Self::name`.
    fn parse_self_method_ref(&mut self) -> Result<(Span, String)> {
        let span = self.span();
        if !(self.eat_ident("Self") && self.eat(&TokenKind::ColonColon)) {
            return Err(Error::at(
                span,
                "expected a method of the object: 'Self::name'",
            ));
        }
        let (name, _) = self.expect_ident("method name")?;
        Ok((span, name))
    }

    /// `struct Name { field: Type, .. }` after `struct`.
    pub(super) fn parse_struct(&mut self, span: Span, attrs: &ItemAttrs, at: usize) -> Result<()> {
        let (name, nspan) = self.expect_ident("struct name")?;
        if crate::v2::ast::is_reserved_type_name(&name) {
            return Err(Error::at(
                nspan,
                format!("'{name}' is a reserved built-in type name"),
            ));
        }
        if self.v3.structs.iter().any(|s| s.name == name) {
            return Err(Error::at(nspan, format!("duplicate struct '{name}'")));
        }
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut fields: Vec<Field> = Vec::new();
        while !self.eat(&TokenKind::RBrace) {
            let fattrs = self.parse_item_attrs()?;
            fattrs.only(&[], "a struct field")?;
            let (fname, fspan) = self.expect_ident("field name")?;
            if fields.iter().any(|f| f.name == fname) {
                return Err(Error::at(fspan, format!("duplicate field '{fname}'")));
            }
            self.expect(&TokenKind::Colon, "':'")?;
            let ty = if self.eat(&TokenKind::LBracket) {
                let tspan = self.span();
                let ok = self.eat_ident("i16") && self.eat(&TokenKind::Semicolon);
                if !ok || !fname.starts_with('_') {
                    return Err(Error::at(
                        tspan,
                        "only a padding field ('_name: [i16; K]') has an array type",
                    ));
                }
                let n = self.expect_u16("padding length")?;
                self.expect(&TokenKind::RBracket, "']'")?;
                if n == 0 {
                    return Err(Error::at(fspan, "a padding field reserves at least 1 slot"));
                }
                FieldTy::Pad(n)
            } else {
                let (tname, tspan) =
                    self.expect_ident("field type ('bool', 'i16', 'ObjectId', enum, or bitflags)")?;
                if fname.starts_with('_') {
                    if tname != "i16" {
                        return Err(Error::at(
                            tspan,
                            "a padding field ('_name') is 'i16' or '[i16; K]'",
                        ));
                    }
                    FieldTy::Pad(1)
                } else if tname == "Mutex" {
                    FieldTy::State(StateType::Mutex(self.parse_mutex_inner(tspan)?))
                } else {
                    FieldTy::State(match tname.as_str() {
                        "bool" => StateType::Bool,
                        "i16" => StateType::I16,
                        "ObjectId" => StateType::ObjectId,
                        other => StateType::Named(other.to_owned()),
                    })
                }
            };
            fields.push(Field {
                span: fspan,
                name: fname,
                ty,
            });
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        if let Some(f) = fields.last()
            && matches!(f.ty, FieldTy::Pad(_))
        {
            return Err(Error::at(
                f.span,
                "a padding field reserves slots between fields: it is never the last field",
            ));
        }
        self.v3.structs.push(StructDecl {
            span,
            name,
            derive_default: attrs.derive_default,
            fields,
            at,
        });
        Ok(())
    }

    /// The `<()>` / `<ObjectId>` after a field type `Mutex`.
    fn parse_mutex_inner(&mut self, tspan: Span) -> Result<MutexInner> {
        const WHAT: &str = "a 'Mutex' field is 'Mutex<()>' (held or free) or 'Mutex<ObjectId>' (free, or the holder's ID)";
        if !self.eat(&TokenKind::Lt) {
            return Err(Error::at(tspan, WHAT));
        }
        let inner = if self.eat(&TokenKind::LParen) {
            self.expect(&TokenKind::RParen, "')'")?;
            MutexInner::Unit
        } else if self.eat_ident("ObjectId") {
            MutexInner::ObjectId
        } else {
            return Err(Error::at(self.span(), WHAT));
        };
        if !self.eat(&TokenKind::Gt) {
            return Err(Error::at(self.span(), WHAT));
        }
        Ok(inner)
    }

    /// `impl Name { .. }`, `impl Default for Name { .. }`, `impl Object for Name { .. }` or
    /// `impl Trait for Name { .. }`, after `impl`.
    pub(super) fn parse_impl_block(&mut self, span: Span) -> Result<()> {
        // `#[interaction(.., action = ..)]` on the block: entries with a library action.
        let attrs = std::mem::take(&mut self.method_attrs);
        let (first, fspan) = self.expect_ident("type or trait name after 'impl'")?;
        let (kind, target, target_span) = if self.eat_ident("for") {
            let (target, tspan) = self.expect_ident("struct name after 'for'")?;
            let kind = match first.as_str() {
                "Default" => {
                    let values = self.parse_default_body()?;
                    self.v3.defaults.push(DefaultImpl {
                        span,
                        target,
                        target_span: tspan,
                        values,
                    });
                    return Ok(());
                }
                "Object" => ImplKind::Object(None),
                _ => ImplKind::Trait(first, fspan),
            };
            (kind, target, tspan)
        } else {
            if first == "Object" {
                return Err(Error::at(
                    fspan,
                    "a bare 'impl Object { .. }' is not an item: an object's lifecycle hooks go in 'impl Object for Name { .. }'",
                ));
            }
            (ImplKind::Inherent, first, fspan)
        };
        let mut entries = Vec::new();
        for a in attrs {
            let MethodAttr::Interaction(a) = a else {
                return Err(Error::at(
                    span,
                    "an 'impl' block takes only '#[interaction(.., action = ..)]' (a callback entry goes on its tree's '#[bhav] fn')",
                ));
            };
            if !matches!(kind, ImplKind::Inherent) {
                return Err(Error::at(
                    a.span,
                    "an interaction with a library action goes on the object's inherent 'impl Name' block",
                ));
            }
            if a.action.is_none() {
                return Err(Error::at(
                    a.span,
                    "an '#[interaction]' on an 'impl' block names its action ('action = globals::name' or 'action = N'); an entry whose action is a tree of the object goes on that '#[bhav] fn'",
                ));
            }
            entries.push(table_entry(a)?);
        }
        let mut block = ImplBlock {
            span,
            target,
            target_span,
            kind,
            members: Vec::new(),
            entries,
        };
        self.expect(&TokenKind::LBrace, "'{'")?;
        if let ImplKind::Object(name) = &mut block.kind {
            let mut hooks = Vec::new();
            let mut seen_kinds = BTreeSet::new();
            let mut seen = BTreeSet::new();
            while !self.eat(&TokenKind::RBrace) {
                let attrs = self.parse_item_attrs()?;
                if self.is_ident("const") {
                    attrs.only(&[], "an 'impl Object for' const")?;
                    let kspan = self.bump().span;
                    let (key, key_span) = self.expect_ident("associated const name")?;
                    if !seen.insert(key.clone()) {
                        return Err(Error::at(key_span, format!("duplicate const '{key}'")));
                    }
                    self.parse_object_const(kspan, &key, key_span, name, &mut block.members)?;
                    self.expect(&TokenKind::Semicolon, "';'")?;
                } else if let Some(tspan) = attrs.test {
                    return Err(Error::at(tspan, TEST_PLACE));
                } else if self.is_ident("fn") || self.is_ident("pub") {
                    // The hook parser refuses `pub`: the trait's methods are not.
                    hooks.push(self.parse_lifecycle_hook(&attrs, &mut seen_kinds)?);
                } else {
                    return Err(Error::at(
                        self.span(),
                        "'impl Object for' holds the catalog consts ('const GUID: u32 = ..;') and the lifecycle hooks ('fn init(&mut self) { .. }')",
                    ));
                }
            }
            if !hooks.is_empty() {
                block
                    .members
                    .push(Pending::Member(Box::new(ObjectMember::ImplObject(
                        ImplObjectDecl { span, hooks },
                    ))));
            }
        } else {
            let kind = if matches!(block.kind, ImplKind::Trait(..)) {
                BlockKind::TraitImpl
            } else {
                BlockKind::Impl
            };
            let owner = matches!(block.kind, ImplKind::Inherent).then(|| block.target.clone());
            let outer = std::mem::replace(&mut self.impl_owner, owner);
            let members = self.parse_v3_members(kind);
            self.impl_owner = outer;
            block.members = members?;
        }
        self.v3.impls.push(block);
        Ok(())
    }

    /// An `impl Object` catalog const after its name: `: Type = value;` (the `;` is left).
    /// `NAME` sets `name`; the others push their v2 member to `members`.
    fn parse_object_const(
        &mut self,
        kspan: Span,
        key: &str,
        key_span: Span,
        name: &mut Option<String>,
        members: &mut Vec<Pending>,
    ) -> Result<()> {
        let Some(&(_, ty, field)) = OBJECT_CONSTS.iter().find(|(k, _, _)| *k == key) else {
            return Err(Error::at(
                key_span,
                format!(
                    "'{key}' is no 'impl Object' const (expected {})",
                    OBJECT_CONSTS
                        .iter()
                        .map(|(k, _, _)| *k)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        };
        self.expect(&TokenKind::Colon, "':'")?;
        self.expect_type_text(ty, key)?;
        self.expect(&TokenKind::Assign, "'='")?;
        match key {
            "NAME" => *name = Some(self.expect_string("object display name")?.0),
            "VARIANTS" => {
                self.expect(&TokenKind::Amp, "'&'")?;
                self.expect(&TokenKind::LBracket, "'['")?;
                while !self.eat(&TokenKind::RBracket) {
                    let vspan = self.span();
                    if !self.eat_ident("Variant") {
                        return Err(Error::at(vspan, "expected 'Variant { .. }'"));
                    }
                    self.expect(&TokenKind::LBrace, "'{'")?;
                    let mut decl = VariantDecl {
                        span: vspan,
                        name: String::new(),
                        guid: None,
                        price: None,
                        description: None,
                        init: None,
                        main: None,
                    };
                    self.parse_variant_fields(&mut decl, true)?;
                    members.push(Pending::Member(Box::new(ObjectMember::Variant(decl))));
                    if !self.eat(&TokenKind::Comma) {
                        self.expect(&TokenKind::RBracket, "']'")?;
                        break;
                    }
                }
            }
            "SOUNDS" => {
                // The FWAV chunks the object carries that no code names (an animation's
                // events play them by name): each a `Sound` with its WAV name, and no
                // constant of its own.
                self.expect(&TokenKind::Amp, "'&'")?;
                self.expect(&TokenKind::LBracket, "'['")?;
                let mut index = 0usize;
                while !self.eat(&TokenKind::RBracket) {
                    let sspan = self.span();
                    let decl = self.parse_sound_rhs(sspan, format!("SOUNDS[{index}]"))?;
                    if decl.wav_name.is_none() {
                        return Err(Error::at(
                            sspan,
                            "a 'SOUNDS' entry names its WAV ('Sound::fwav(N, \"name\")')",
                        ));
                    }
                    index += 1;
                    members.push(Pending::Member(Box::new(ObjectMember::Sound(decl))));
                    if !self.eat(&TokenKind::Comma) {
                        self.expect(&TokenKind::RBracket, "']'")?;
                        break;
                    }
                }
            }
            "CATEGORY" if self.is_ident("Category") => {
                self.bump();
                self.expect(&TokenKind::ColonColon, "'::'")?;
                let (v, vspan) = self.expect_ident("category")?;
                let Some(&(_, n)) = CATEGORIES.iter().find(|(c, _)| *c == v) else {
                    return Err(Error::at(
                        vspan,
                        format!(
                            "unknown category 'Category::{v}' (expected {})",
                            CATEGORIES
                                .iter()
                                .map(|(c, _)| *c)
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    ));
                };
                members.push(Pending::Member(Box::new(ObjectMember::Meta(MetaField {
                    span: kspan,
                    kind: MetaFieldKind::Category(n),
                }))));
            }
            _ => {
                if matches!(key, "GRAPHICS" | "TILES") {
                    self.expect(&TokenKind::Amp, "'&'")?;
                }
                let kind = self.parse_meta_value(field)?;
                members.push(Pending::Member(Box::new(ObjectMember::Meta(MetaField {
                    span: kspan,
                    kind,
                }))));
            }
        }
        Ok(())
    }

    /// The tokens of a type written exactly as `expected` (`&str`, `&[Sprite]`, `u16`).
    fn expect_type_text(&mut self, expected: &str, key: &str) -> Result<()> {
        let span = self.span();
        let mut text = String::new();
        while text.len() < expected.len() {
            match &self.peek().kind {
                TokenKind::Amp => text.push('&'),
                TokenKind::LBracket => text.push('['),
                TokenKind::RBracket => text.push(']'),
                TokenKind::Ident(s) => text.push_str(s),
                _ => break,
            }
            self.bump();
        }
        if text != expected {
            return Err(Error::at(span, format!("'{key}' has type '{expected}'")));
        }
        Ok(())
    }

    /// `{ fn default() -> Self { Self { field: value, .. } } }`.
    fn parse_default_body(&mut self) -> Result<Vec<(Span, String, StateInitValue)>> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        let span = self.span();
        let ok = self.eat_ident("fn")
            && self.eat_ident("default")
            && self.eat(&TokenKind::LParen)
            && self.eat(&TokenKind::RParen)
            && self.eat(&TokenKind::Arrow)
            && self.eat_ident("Self")
            && self.eat(&TokenKind::LBrace)
            && self.eat_ident("Self")
            && self.eat(&TokenKind::LBrace);
        if !ok {
            return Err(Error::at(
                span,
                "'impl Default' holds 'fn default() -> Self { Self { field: value, .. } }'",
            ));
        }
        let mut values: Vec<(Span, String, StateInitValue)> = Vec::new();
        while !self.eat(&TokenKind::RBrace) {
            let (field, fspan) = self.expect_ident("field name")?;
            if values.iter().any(|(_, f, _)| *f == field) {
                return Err(Error::at(fspan, format!("duplicate field '{field}'")));
            }
            self.expect(&TokenKind::Colon, "':'")?;
            let value = self_consts(self.parse_state_init_value()?);
            values.push((fspan, field, value));
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        self.expect(&TokenKind::RBrace, "'}' closing 'fn default'")?;
        self.expect(&TokenKind::RBrace, "'}' closing 'impl Default'")?;
        Ok(values)
    }

    /// `[pub] trait Name: Object { .. }` after `trait`.
    pub(super) fn parse_trait(&mut self, span: Span, is_pub: bool) -> Result<TemplateDecl> {
        let (name, nspan) = self.expect_ident("trait name")?;
        if crate::v2::ast::is_reserved_type_name(&name) {
            return Err(Error::at(
                nspan,
                format!("'{name}' is a reserved built-in type name"),
            ));
        }
        let sspan = self.span();
        if !(self.eat(&TokenKind::Colon) && self.eat_ident("Object")) {
            return Err(Error::at(
                sspan,
                format!("an object trait extends 'Object': 'trait {name}: Object {{ .. }}'"),
            ));
        }
        self.expect(&TokenKind::LBrace, "'{'")?;
        let pending = self.parse_v3_members(BlockKind::Trait)?;
        let members = self.resolve_pending(vec![pending], &name)?;
        Ok(TemplateDecl {
            span,
            is_pub,
            name,
            members,
        })
    }

    /// The members of an inherent `impl` block after its `{` (an incremental trial's slice
    /// of one): the trees, inline helpers and other members, in source order.
    pub(super) fn parse_impl_members(&mut self) -> Result<Vec<ObjectMember>> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        let pending = self.parse_v3_members(BlockKind::Impl)?;
        self.resolve_pending(vec![pending], "Self")
    }

    /// The members of an `impl` or `trait` block up to its `}`.
    fn parse_v3_members(&mut self, block: BlockKind) -> Result<Vec<Pending>> {
        let mut out = Vec::new();
        let mut hooks: Vec<LifecycleBlock> = Vec::new();
        let mut hooks_at: Option<(usize, Span)> = None;
        let mut seen_kinds = BTreeSet::new();

        let mut seen_meta = BTreeSet::new();
        while !self.eat(&TokenKind::RBrace) {
            let attrs = self.parse_item_attrs()?;
            let method_attrs = std::mem::take(&mut self.method_attrs);
            let at_fn = self.is_ident("fn")
                || (self.is_ident("pub")
                    && matches!(&self.peek_at(1).kind, TokenKind::Ident(s) if s == "fn"));
            if !at_fn
                && block == BlockKind::Trait
                && self.is_ident("const")
                && matches!(&self.peek_at(1).kind, TokenKind::Ident(k)
                    if !matches!(k.as_str(), "NAME" | "VARIANTS")
                        && OBJECT_CONSTS.iter().any(|(c, _, _)| c == k))
            {
                attrs.only(&[], "a trait's catalog const")?;
                let kspan = self.bump().span;
                let (key, key_span) = self.expect_ident("associated const name")?;
                if !seen_meta.insert(key.clone()) {
                    return Err(Error::at(key_span, format!("duplicate const '{key}'")));
                }
                let mut name = None;
                self.parse_object_const(kspan, &key, key_span, &mut name, &mut out)?;
                self.expect(&TokenKind::Semicolon, "';'")?;
                continue;
            }
            if at_fn && attrs.test.is_some() {
                if block != BlockKind::Impl {
                    return Err(Error::at(
                        attrs.test.unwrap_or_else(|| self.span()),
                        TEST_PLACE,
                    ));
                }
                let span = self.span();
                let is_pub = self.eat_ident("pub");
                let owner = self.impl_owner.clone();
                let test = self.parse_test_fn(span, is_pub, &attrs, owner)?;
                self.tests.push(test);
                continue;
            }
            if !at_fn {
                if !method_attrs.is_empty() {
                    return Err(Error::at(
                        attrs
                            .interactions
                            .first()
                            .copied()
                            .or(attrs.functional.first().copied())
                            .or(attrs.callbacks.first().copied())
                            .unwrap_or_else(|| self.span()),
                        "'#[interaction]' and '#[functional]' go on a method",
                    ));
                }
                let mut members = Vec::new();
                self.parse_object_member(&attrs, &mut members)?;
                out.extend(members.into_iter().map(|m| Pending::Member(Box::new(m))));
                continue;
            }
            let span = self.span();
            let is_pub = self.eat_ident("pub");
            let kw_span = self.bump().span;
            let name = match &self.peek().kind {
                TokenKind::Ident(n) => n.clone(),
                _ => return Err(Error::at(self.span(), "expected a function name")),
            };
            let interactions: Vec<InteractionAttr> = method_attrs
                .iter()
                .filter_map(|a| match a {
                    MethodAttr::Interaction(i) => Some(i.clone()),
                    _ => None,
                })
                .collect();
            // On a `#[bhav] fn`, its callback-table entries; on a plain method, its one
            // functional.
            let registrations: Vec<MethodAttr> = method_attrs
                .iter()
                .filter(|a| !matches!(a, MethodAttr::Interaction(_)))
                .cloned()
                .collect();
            let functional = registrations.iter().find_map(|a| match a {
                MethodAttr::Functional(f) => Some(f.clone()),
                _ => None,
            });
            if (!interactions.is_empty() || !registrations.is_empty()) && is_pub {
                return Err(Error::at(
                    span,
                    "an interaction or functional method is not 'pub'",
                ));
            }
            if block == BlockKind::Trait
                && is_hook_name(&name)
                && !is_pub
                && interactions.is_empty()
                && registrations.is_empty()
            {
                // Back to the `fn`: the hook parser reads it.
                self.pos -= 1;
                hooks.push(self.parse_lifecycle_hook(&attrs, &mut seen_kinds)?);
                hooks_at.get_or_insert((out.len(), span));
                continue;
            }
            if attrs.bhav.is_some() {
                attrs.only(
                    &[
                        "bhav",
                        "id",
                        "frame",
                        "context",
                        "ret",
                        "interaction",
                        "functional",
                        "callback",
                    ],
                    "a '#[bhav] fn'",
                )?;
                // `pub` marks a tree another object may run by name (`RunTreeByName`): a
                // method of the struct's own `impl Name`, never a trait's.
                if is_pub && block != BlockKind::Impl {
                    return Err(Error::at(
                        span,
                        "only a method of an inherent 'impl Name' block is 'pub' (a trait's methods are not)",
                    ));
                }
                let mut tree = self.parse_bhav_fn(kw_span, &attrs)?;
                tree.is_pub = is_pub;
                if let Some(ispan) = attrs.inherit {
                    if tree.sim_binding.is_some() {
                        return Err(Error::at(
                            ispan,
                            "'context = inherit' cannot declare a Sim parameter",
                        ));
                    }
                    tree.inherit_context = true;
                }
                for a in interactions {
                    if let Some(TableAction::Path(aspan, ..) | TableAction::Id(aspan, _)) =
                        &a.action
                    {
                        return Err(Error::at(
                            *aspan,
                            "on a '#[bhav] fn' the tree is the entry's action: an entry whose action is a library tree goes on the 'impl Name' block",
                        ));
                    }
                    tree.interactions.push(table_entry(a)?);
                }
                for a in registrations {
                    tree.callbacks.push(callback_entry(a)?);
                }
                out.push(Pending::Member(Box::new(ObjectMember::Tree(tree))));
                continue;
            }
            if let Some(MethodAttr::Callback(c)) = registrations
                .iter()
                .find(|a| matches!(a, MethodAttr::Callback(_)))
            {
                return Err(Error::at(
                    c.span,
                    "'#[callback(N)]' registers a '#[bhav] fn' (a functional method is '#[functional(kind)]')",
                ));
            }
            if functional.is_some() && !interactions.is_empty() {
                return Err(Error::at(
                    span,
                    "a method is an interaction or a functional, not both",
                ));
            }
            if registrations.len() > 1 {
                return Err(Error::at(
                    span,
                    "a functional method runs one function (a '#[bhav] fn' may register several)",
                ));
            }
            if let Some(f) = functional {
                attrs.only(&["functional"], "a functional method")?;
                let (decl, guard) = self.parse_functional_method(f)?;
                out.push(Pending::Functional(
                    Box::new(decl),
                    (name.clone(), kw_span),
                    guard,
                ));
                continue;
            }
            if !interactions.is_empty() {
                attrs.only(&["interaction"], "an interaction method")?;
                self.bump();
                let (run_receiver, sim_binding, run_ctx) = self.parse_run_handler_params()?;
                let returns_bool = if self.eat(&TokenKind::Arrow) {
                    let ret_span = self.span();
                    let ty = self.parse_type()?;
                    if ty != V2Type::Bool {
                        return Err(Error::at(
                            ret_span,
                            format!(
                                "an interaction method returns 'bool' (whether the action succeeded) or nothing, not '{}'",
                                ty.display_name()
                            ),
                        ));
                    }
                    true
                } else {
                    false
                };
                self.bound_vars.clear();
                let run_body = self.parse_fn_body(returns_bool)?;
                for a in interactions {
                    if let Some((ispan, _)) = a.index {
                        return Err(Error::at(
                            ispan,
                            "'index' is for the entries on a '#[bhav] fn' (a method's interactions keep their order)",
                        ));
                    }
                    if let Some(TableAction::Path(aspan, ..) | TableAction::Id(aspan, _)) =
                        &a.action
                    {
                        return Err(Error::at(
                            *aspan,
                            "an interaction method is the entry's action: an entry whose action is a library tree goes on the 'impl Name' block",
                        ));
                    }
                    let guard = match a.guard {
                        None => None,
                        Some(GuardRef::Method(gspan, m)) => Some((gspan, m)),
                        Some(GuardRef::Id(gspan, _)) => {
                            return Err(Error::at(
                                gspan,
                                "a method's interaction names its guard method ('guard = Self::name'); a tree by number guards only an entry on a '#[bhav] fn'",
                            ));
                        }
                    };
                    let decl = InteractionDecl {
                        span: a.span,
                        label: a.label,
                        pinned_id: a.id.map(|(_, v)| v),
                        pinned_guard_id: a.guard_id.map(|(_, v)| v),
                        autonomy: a.autonomy,
                        attenuation_code: a.attenuation_code,
                        attenuation: a.attenuation,
                        flags: a.flags,
                        flags2: a.flags2,
                        joining_index: a.joining_index,
                        menu_id: a.menu_id,
                        advertises: a.advertises,
                        lock: a.lock,
                        guard: None,
                        run_receiver,
                        sim_binding: sim_binding.clone(),
                        run_ctx: run_ctx.clone(),
                        run_body: run_body.clone(),
                        returns_bool,
                        method: Some((name.clone(), kw_span)),
                    };
                    out.push(Pending::Interaction(Box::new(decl), guard));
                }
                continue;
            }
            if let Some((name, aspan)) = attrs
                .present
                .iter()
                .find(|(n, _)| matches!(n.as_str(), "id" | "frame" | "context" | "ret"))
            {
                return Err(Error::at(
                    *aspan,
                    format!(
                        "'#[{name}]' describes a BHAV chunk: mark the fn '#[bhav]' (a plain 'fn' is an inline helper)"
                    ),
                ));
            }
            attrs.only(&["inline"], "an inline 'fn'")?;
            let pos = self.pos;
            self.skip_fn()?;
            out.push(Pending::Fn {
                pos,
                span: kw_span,
                name,
                is_pub,
            });
        }
        if let Some((at, span)) = hooks_at {
            out.insert(
                at,
                Pending::Member(Box::new(ObjectMember::ImplObject(ImplObjectDecl {
                    span,
                    hooks,
                }))),
            );
        }
        Ok(out)
    }

    /// Skips a `fn` from its name to the `}` closing its body.
    fn skip_fn(&mut self) -> Result<()> {
        let start = self.span();
        let mut depth = 0usize;
        loop {
            let tok = self.bump();
            match tok.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth = depth.saturating_sub(1),
                TokenKind::LBrace if depth == 0 => break,
                TokenKind::Eof => return Err(Error::at(start, "unterminated 'fn'")),
                _ => {}
            }
        }
        let mut braces = 1usize;
        while braces > 0 {
            match self.bump().kind {
                TokenKind::LBrace => braces += 1,
                TokenKind::RBrace => braces -= 1,
                TokenKind::Eof => return Err(Error::at(start, "unterminated 'fn' body")),
                _ => {}
            }
        }
        Ok(())
    }

    /// A `#[functional(kind, ..)]` method at its name: `fn name(&mut self[, sim][,
    /// contexts][, params]) [-> T] { .. }`.
    fn parse_functional_method(
        &mut self,
        f: FunctionalAttr,
    ) -> Result<(FunctionalDecl, Option<(Span, String)>)> {
        self.bump();
        let recv_span = self.span();
        self.expect(&TokenKind::LParen, "'('")?;
        let Some((run_receiver, _)) = self.parse_self_receiver()? else {
            return Err(Error::at(
                recv_span,
                "a functional method takes '&self' or '&mut self' first",
            ));
        };
        let mut sim_binding = "sim".to_owned();
        let mut run_ctx = ContextSig::default();
        let mut params = Vec::new();
        if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
            let sim_next = matches!(&self.peek().kind, TokenKind::Ident(_))
                && !self.at_context_param()
                && (matches!(self.peek_at(1).kind, TokenKind::Comma | TokenKind::RParen)
                    || (self.peek_at(1).kind == TokenKind::Colon
                        && (matches!(&self.peek_at(2).kind, TokenKind::Ident(s) if s == "Sim")
                            || (self.peek_at(2).kind == TokenKind::Amp
                                && (matches!(&self.peek_at(3).kind, TokenKind::Ident(s) if s == "Sim")
                                    || matches!(&self.peek_at(4).kind, TokenKind::Ident(s) if s == "Sim"))))));
            if sim_next {
                sim_binding = self.expect_binding_ident("sim parameter name")?.0;
                run_ctx.sim_access = self.parse_sim_annotation(&sim_binding)?;
                let _ = self.eat(&TokenKind::Comma);
            }
            self.parse_handler_contexts(&mut run_ctx, "a functional")?;
            while self.peek().kind != TokenKind::RParen {
                let (pname, pspan) = self.expect_binding_ident("parameter name")?;
                self.expect(&TokenKind::Colon, "':'")?;
                let ty = self.parse_type()?;
                if self.peek().kind == TokenKind::Assign {
                    return Err(Error::at(
                        self.span(),
                        format!("functional parameter '{pname}' cannot have a default value"),
                    ));
                }
                params.push(FnParam {
                    span: pspan,
                    is_const: false,
                    name: pname,
                    ty,
                    default: None,
                });
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
        }
        self.expect(&TokenKind::RParen, "')'")?;
        let return_type = if self.eat(&TokenKind::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };
        self.bound_vars.clear();
        let body = self.parse_fn_body(return_type.is_some())?;
        Ok((
            FunctionalDecl {
                span: f.span,
                kind: f.kind,
                kind_span: f.kind_span,
                params,
                return_type,
                score: f.score,
                pinned_id: f.id.map(|(_, v)| v),
                pinned_guard_id: f.guard_id.map(|(_, v)| v),
                guard: None,
                run_receiver,
                sim_binding,
                run_ctx,
                body,
            },
            match f.guard {
                None => None,
                Some(GuardRef::Method(s, m)) => Some((s, m)),
                Some(GuardRef::Id(gspan, _)) => {
                    return Err(Error::at(
                        gspan,
                        "a functional method names its guard method ('guard = Self::name'); a tree by number guards only a '#[bhav] fn''s entry",
                    ));
                }
            },
        ))
    }

    /// Reads the plain methods of a struct's blocks (or a trait's) and fills each
    /// interaction's and functional's guard from the method it names.
    fn resolve_pending(
        &mut self,
        blocks: Vec<Vec<Pending>>,
        owner: &str,
    ) -> Result<Vec<ObjectMember>> {
        let mut guard_names = BTreeSet::new();
        for p in blocks.iter().flatten() {
            if let Pending::Interaction(_, Some((_, g))) | Pending::Functional(_, _, Some((_, g))) =
                p
            {
                guard_names.insert(g.clone());
            }
        }
        // One name, one method across the blocks (a method's several `#[interaction]`s are
        // one declaration).
        let mut declared: BTreeMap<&str, Span> = BTreeMap::new();
        for p in blocks.iter().flatten() {
            let (name, span) = match p {
                Pending::Interaction(decl, _) => match &decl.method {
                    Some((name, span)) => (name.as_str(), *span),
                    None => continue,
                },
                Pending::Fn { name, span, .. } => (name.as_str(), *span),
                Pending::Member(m) => match m.as_ref() {
                    ObjectMember::Tree(t) => (t.ident.as_str(), t.span),
                    _ => continue,
                },
                Pending::Functional(_, (name, span), _) => (name.as_str(), *span),
            };
            if declared.insert(name, span).is_some_and(|prev| prev != span) {
                return Err(Error::at(span, format!("duplicate method '{name}'")));
            }
        }
        let resume = self.pos;
        let mut guards: BTreeMap<String, GuardDecl> = BTreeMap::new();
        let mut members: Vec<Option<ObjectMember>> = Vec::new();
        let mut later: Vec<(usize, Pending)> = Vec::new();
        for p in blocks.into_iter().flatten() {
            match p {
                Pending::Member(m) => members.push(Some(*m)),
                Pending::Fn {
                    pos,
                    span,
                    name,
                    is_pub,
                } => {
                    self.pos = pos;
                    if guard_names.contains(&name) {
                        if is_pub {
                            return Err(Error::at(
                                span,
                                format!("guard method '{name}' is not 'pub'"),
                            ));
                        }
                        let guard = self.parse_guard_method(span)?;
                        if guards.insert(name.clone(), guard).is_some() {
                            return Err(Error::at(span, format!("duplicate method '{name}'")));
                        }
                    } else {
                        members.push(Some(ObjectMember::Fn(self.parse_fn(span, is_pub, true)?)));
                    }
                }
                other => {
                    later.push((members.len(), other));
                    members.push(None);
                }
            }
        }
        self.pos = resume;
        let guard_of = |g: Option<(Span, String)>| -> Result<Option<GuardDecl>> {
            match g {
                None => Ok(None),
                Some((gspan, name)) => guards.get(&name).cloned().map(Some).ok_or_else(|| {
                    Error::at(
                        gspan,
                        format!("'guard = Self::{name}' names no method of '{owner}'"),
                    )
                }),
            }
        };
        for (at, p) in later {
            members[at] = Some(match p {
                Pending::Interaction(mut decl, g) => {
                    decl.guard = guard_of(g)?;
                    ObjectMember::Interaction(*decl)
                }
                Pending::Functional(mut decl, _, g) => {
                    decl.guard = guard_of(g)?;
                    if let Some(guard) = decl
                        .guard
                        .as_ref()
                        .filter(|g| g.autonomous_binding.is_some())
                    {
                        return Err(Error::at(
                            guard.span,
                            "functional guards do not support a second 'is_autonomous' parameter (only interaction guards do)",
                        ));
                    }
                    ObjectMember::Functional(*decl)
                }
                Pending::Member(_) | Pending::Fn { .. } => unreachable!("placed above"),
            });
        }
        Ok(members.into_iter().flatten().collect())
    }

    /// A guard method at its name: `fn name(&self[, sim[, is_autonomous: bool]][,
    /// contexts]) -> bool { .. }`. A body that is one value is the guard's expression.
    fn parse_guard_method(&mut self, span: Span) -> Result<GuardDecl> {
        self.bound_vars.clear();
        let _ = self.expect_ident("guard method name")?;
        let (receiver, sim_binding, autonomous_binding, ctx) = self.parse_guard_head(true)?;
        let rspan = self.span();
        if !(self.eat(&TokenKind::Arrow) && self.eat_ident("bool")) {
            return Err(Error::at(rspan, "a guard method returns 'bool': '-> bool'"));
        }
        let mut body = self.parse_fn_body(true)?;
        let kind = match body.as_slice() {
            [
                V2Stmt::Return {
                    value: Some(_),
                    bare_error: false,
                    ..
                },
            ] => {
                let Some(V2Stmt::Return { value: Some(e), .. }) = body.pop() else {
                    unreachable!("matched above")
                };
                GuardBody::Expr(e)
            }
            _ => GuardBody::Block(body),
        };
        Ok(GuardDecl {
            span,
            receiver,
            sim_binding,
            autonomous_binding,
            ctx,
            kind,
        })
    }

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

/// An `#[interaction(..)]` on a `#[bhav] fn` as the table entry it is.
/// A `#[functional(kind, ..)]` or `#[callback(N, ..)]` on a `#[bhav] fn`: the callback-table
/// entry it registers (the tree is the action; a functional method's `score`, `id` and
/// `guard_id` describe code this one does not write).
fn callback_entry(a: MethodAttr) -> Result<CallbackEntryDecl> {
    let (span, slot, guard) = match a {
        MethodAttr::Interaction(i) => {
            return Err(Error::at(i.span, "an interaction is not a callback entry"));
        }
        MethodAttr::Callback(c) => (c.span, CallbackSlotRef::Index(c.slot.0, c.slot.1), c.guard),
        MethodAttr::Functional(f) => {
            for (what, span) in [
                ("score", f.score.as_ref().map(|_| f.span)),
                ("id", f.id.map(|i| i.0)),
                ("guard_id", f.guard_id.map(|i| i.0)),
            ] {
                if let Some(span) = span {
                    return Err(Error::at(
                        span,
                        format!(
                            "'{what}' is for a functional method; on a '#[bhav] fn' the tree is the function's and its id is the tree's"
                        ),
                    ));
                }
            }
            (f.span, CallbackSlotRef::Kind(f.kind_span, f.kind), f.guard)
        }
    };
    if let Some(GuardRef::Id(gspan, id)) = &guard
        && (4096..8192).contains(id)
    {
        return Err(Error::at(
            *gspan,
            format!(
                "'guard = {id}' is in the object's private range: a tree of the object is named by its method ('guard = Self::name')"
            ),
        ));
    }
    Ok(CallbackEntryDecl {
        span,
        slot,
        guard: guard.map(|g| match g {
            GuardRef::Method(s, m) => TableGuard::Tree(s, m),
            GuardRef::Id(s, id) => TableGuard::Id(s, id),
        }),
    })
}

fn table_entry(a: InteractionAttr) -> Result<TableEntryDecl> {
    for (what, span) in [
        ("lock", a.lock.as_ref().map(|l| l.0)),
        ("id", a.id.map(|i| i.0)),
        ("guard_id", a.guard_id.map(|i| i.0)),
    ] {
        if let Some(span) = span {
            return Err(Error::at(
                span,
                format!(
                    "'{what}' is for an interaction method; on a '#[bhav] fn' the tree is the action and its id is the tree's"
                ),
            ));
        }
    }
    if let Some(GuardRef::Id(gspan, id)) = &a.guard
        && (4096..8192).contains(id)
    {
        return Err(Error::at(
            *gspan,
            format!(
                "'guard = {id}' is in the object's private range: a tree of the object is named by its method ('guard = Self::name')"
            ),
        ));
    }
    if let Some(TableAction::Id(aspan, id)) = &a.action
        && !(256..4096).contains(id)
        && *id < 8192
    {
        return Err(Error::at(
            *aspan,
            format!(
                "'action = {id}' is not a library tree (global 256..=4095, semi-global 8192..): an entry whose action is a tree of the object goes on that '#[bhav] fn'"
            ),
        ));
    }
    Ok(TableEntryDecl {
        span: a.span,
        label: a.label,
        guard: a.guard.map(|g| match g {
            GuardRef::Method(s, m) => TableGuard::Tree(s, m),
            GuardRef::Id(s, id) => TableGuard::Id(s, id),
        }),
        autonomy: a.autonomy,
        attenuation_code: a.attenuation_code,
        attenuation: a.attenuation,
        flags: a.flags,
        flags2: a.flags2,
        joining_index: a.joining_index,
        menu_id: a.menu_id,
        advertises: a.advertises,
        index: a.index,
        action: a.action,
    })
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
