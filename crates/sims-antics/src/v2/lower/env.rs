//! Object environment: dialog string tables, enum/bitflags resolution, and `ObjectEnv` lookups
//! shared by every tree of one object.

use super::*;

impl DialogStringTable {
    pub(super) fn from_existing(existing: Option<&StringsDecl>) -> Self {
        let mut tbl = Self::default();
        if let Some(st) = existing {
            tbl.label = st.label.clone();
            for (span, name, text) in &st.entries {
                tbl.entries.push((*span, name.clone(), text.clone()));
                tbl.by_text
                    .entry(text.clone())
                    .or_insert_with(|| name.clone());
                tbl.used_names.insert(name.clone());
            }
        }
        tbl
    }

    pub(super) fn intern(&mut self, text: &str, span: Span) -> Result<String> {
        if let Some(existing) = self.by_text.get(text) {
            return Ok(existing.clone());
        }
        if self.entries.len() >= 255 {
            return Err(Error::at(
                span,
                "STR# 301 dialog string table exceeds maximum of 255 entries",
            ));
        }
        let name = loop {
            let candidate = format!("__dlg_str_{}", self.next_auto_idx);
            self.next_auto_idx += 1;
            if self.used_names.insert(candidate.clone()) {
                break candidate;
            }
        };
        self.entries.push((span, name.clone(), text.to_owned()));
        self.by_text.insert(text.to_owned(), name.clone());
        Ok(name)
    }

    /// Reconstructs the exact prefix of this table containing only its first `len` entries,
    /// matching the state before a standalone tree at that point in lowering order.
    pub(super) fn prefix(&self, len: usize) -> Self {
        let mut tbl = Self {
            label: self.label.clone(),
            ..Self::default()
        };
        for (span, name, text) in self.entries.iter().take(len) {
            tbl.entries.push((*span, name.clone(), text.clone()));
            tbl.by_text
                .entry(text.clone())
                .or_insert_with(|| name.clone());
            tbl.used_names.insert(name.clone());
        }
        tbl
    }
}

/// `Height` (object data word 4), a prelude type declared in `std::flags`.
pub(super) const HEIGHT_KEY: &str = "bitflags::std::flags::Height";
/// `Placement`, a prelude type declared in `std::flags`.
pub(super) const PLACEMENT_KEY: &str = "bitflags::std::flags::Placement";

/// The enums and bitflags of the built-in `std::flags` and `std::engine` modules, keyed as an
/// import of them keys them (`bitflags::std::flags::Height`). Every object resolves them, so
/// typed engine fields name the same type whether or not the source imports it.
pub(super) struct StdTypes {
    pub(super) enums: BTreeMap<String, ResolvedEnum>,
    pub(super) bitflags: BTreeMap<String, ResolvedBitflags>,
}

pub(super) fn std_types() -> Result<&'static StdTypes> {
    static TYPES: std::sync::OnceLock<std::result::Result<StdTypes, String>> =
        std::sync::OnceLock::new();
    TYPES
        .get_or_init(|| {
            let mut types = StdTypes {
                enums: BTreeMap::new(),
                bitflags: BTreeMap::new(),
            };
            for m in ["flags", "engine"] {
                let module = format!("std::{m}");
                let src = crate::v2::loader::std_module_source(&[m.to_owned()])
                    .ok_or_else(|| format!("missing built-in module '{module}'"))?;
                let file = crate::v2::parser::parse_v2_std_file(src)
                    .map_err(|e| format!("built-in module '{module}': {e}"))?;
                for item in &file.items {
                    match item {
                        V2Item::Enum(d) => {
                            let key = format!("enum::{module}::{}", d.name);
                            types.enums.insert(key.clone(), resolve_enum_decl(key, d));
                        }
                        V2Item::Bitflags(d) => {
                            let key = format!("bitflags::{module}::{}", d.name);
                            types
                                .bitflags
                                .insert(key.clone(), resolve_bitflags_decl(key, d));
                        }
                        _ => {}
                    }
                }
            }
            Ok(types)
        })
        .as_ref()
        .map_err(|e| Error::new(e.clone()))
}

pub(super) fn bit_to_mask(bit: u8) -> i16 {
    debug_assert!((1..=16).contains(&bit));
    (1u16 << (bit - 1)) as i16
}

pub(super) fn resolve_enum_decl(canonical_key: String, decl: &EnumDecl) -> ResolvedEnum {
    let mut variants = BTreeMap::new();
    for v in &decl.variants {
        variants.insert(v.name.clone(), v.value);
    }
    ResolvedEnum {
        canonical_key,
        display_name: decl.name.clone(),
        variants,
        rel_row: decl.rel_row,
    }
}

pub(super) fn resolve_bitflags_decl(
    canonical_key: String,
    decl: &BitflagsDecl,
) -> ResolvedBitflags {
    let mut flags = BTreeMap::new();
    for f in &decl.flags {
        flags.insert(f.name.clone(), f.bit);
    }
    ResolvedBitflags {
        canonical_key,
        display_name: decl.name.clone(),
        flags,
    }
}

impl<'a> ObjectEnv<'a> {
    pub(super) fn resolve_const_int(&self, expr: &ConstIntExpr, span: Span) -> Result<i16> {
        match expr {
            ConstIntExpr::Literal(v) => Ok(*v),
            ConstIntExpr::Param { name, negate } => {
                let Some(&val) = self.i16_params.get(name) else {
                    if self.bool_params.contains_key(name) {
                        return Err(Error::at(
                            span,
                            format!("bool param '{name}' cannot be used as an i16 constant"),
                        ));
                    }
                    return Err(Error::at(span, format!("unknown i16 parameter '{name}'")));
                };
                if *negate {
                    val.checked_neg().ok_or_else(|| {
                        Error::at(span, format!("negating param '{name}' overflows i16"))
                    })
                } else {
                    Ok(val)
                }
            }
        }
    }

    pub(super) fn lookup_fn(
        &self,
        owner_module: &str,
        name: &str,
        allow_local_fns: bool,
    ) -> Option<(String, FnDecl, bool)> {
        self.lookup_fn_ref(owner_module, name, allow_local_fns)
            .map(|(m, decl, local)| (m.to_owned(), decl.clone(), local))
    }

    /// Whether any helper (an object-local one, or one in any module) returns `Option`.
    pub(super) fn any_option_helper(&self) -> bool {
        let option = |decl: &FnDecl| matches!(decl.return_type, Some(V2Type::Option(_)));
        // Every module's: a helper inlined from another module checks its body against its
        // own module's helpers.
        self.local_fns.values().any(|(_, decl)| option(decl))
            || self
                .resolved
                .module_scopes
                .values()
                .any(|s| s.functions.values().any(|(_, decl)| option(decl)))
    }

    /// Whether `e` may test or call an `Option`: an adapter (`.is_some()`, `.unwrap_or(..)`),
    /// or a call by a name some helper returning `Option` has (in any module).
    pub(super) fn mentions_option_call(&self, e: &V2Expr) -> bool {
        let option_fn = |name: &str| {
            let option = |decl: &FnDecl| {
                decl.name == name && matches!(decl.return_type, Some(V2Type::Option(_)))
            };
            self.local_fns.values().any(|(_, decl)| option(decl))
                || self
                    .resolved
                    .module_scopes
                    .values()
                    .any(|s| s.functions.values().any(|(_, decl)| option(decl)))
        };
        let mut found = false;
        crate::v2::specialize::visit_expr(e, &mut |x| match x {
            V2Expr::MethodCall { method, .. } => {
                found |=
                    super::stmt::OPTION_ADAPTERS.contains(&method.as_str()) || option_fn(method);
            }
            V2Expr::Call { callee, .. } => {
                found |= matches!(callee.as_ref(), V2Expr::Ident(_, n) if option_fn(n));
            }
            _ => {}
        });
        found
    }

    /// [`Self::lookup_fn`] without cloning the declaration.
    pub(super) fn lookup_fn_ref(
        &self,
        owner_module: &str,
        name: &str,
        allow_local_fns: bool,
    ) -> Option<(&str, &FnDecl, bool)> {
        if allow_local_fns && let Some((m, decl)) = self.local_fns.get(name) {
            return Some((m.as_str(), decl, true));
        }
        self.resolved
            .module_scopes
            .get(owner_module)
            .and_then(|s: &ModuleScope| s.functions.get(name))
            .map(|(m, decl)| (m.as_str(), decl, false))
    }

    /// Unified lexical type lookup used identically by declarations, paths, and constant folding:
    /// 1. Object-local scope (when `allow_local`)
    /// 2. Built-in types (`Height`, `Placement`, `Self`)
    /// 3. Module scope of `owner_module` (enums, bitflags, objects); a type only the prelude
    ///    binds gives way to a BCON table of its name
    pub(super) fn lookup_named_type(
        &self,
        owner_module: &str,
        name: &str,
        allow_local: bool,
    ) -> Option<ResolvedNamedType> {
        if allow_local {
            if let Some(key) = self.local_enums.get(name) {
                return Some(ResolvedNamedType::Enum(key.clone()));
            }
            if let Some(key) = self.local_bitflags.get(name) {
                return Some(ResolvedNamedType::Bitflags(key.clone()));
            }
        }
        match name {
            "Height" => return Some(ResolvedNamedType::Bitflags(HEIGHT_KEY.to_owned())),
            "Placement" => return Some(ResolvedNamedType::Bitflags(PLACEMENT_KEY.to_owned())),
            "Self" => return Some(ResolvedNamedType::Object(self.self_object_key.clone())),
            _ => {}
        }
        if let Some(scope) = self.resolved.module_scopes.get(owner_module) {
            // A BCON table wins over a type only the prelude binds (`Direction::north` on a
            // table named `Direction`).
            if scope.prelude_types.contains(name)
                && self.is_bcon_table_name(owner_module, name, allow_local)
            {
                return None;
            }
            if let Some((def_mod, decl)) = scope.enums.get(name) {
                return Some(ResolvedNamedType::Enum(format!(
                    "enum::{def_mod}::{}",
                    decl.name
                )));
            }
            if let Some((def_mod, decl)) = scope.bitflags.get(name) {
                return Some(ResolvedNamedType::Bitflags(format!(
                    "bitflags::{def_mod}::{}",
                    decl.name
                )));
            }
            if let Some((def_mod, decl)) = scope.objects.get(name) {
                return Some(ResolvedNamedType::Object(format!(
                    "object::{def_mod}::{}",
                    decl.type_ident()
                )));
            }
        }
        None
    }

    pub(super) fn lookup_enum(
        &self,
        owner_module: &str,
        name: &str,
        allow_local: bool,
    ) -> Option<&ResolvedEnum> {
        match self.lookup_named_type(owner_module, name, allow_local) {
            Some(ResolvedNamedType::Enum(key)) => self.all_enums.get(&key),
            _ => None,
        }
    }

    /// Runs the hard definite-initialization check over `stmts` using the enums and user callables
    /// visible in `(owner_module, allow_local)`.
    pub(super) fn check_definite_init(
        &self,
        stmts: &[V2Stmt],
        owner_module: &str,
        allow_local: bool,
    ) -> Result<()> {
        let enums = Rc::clone(
            self.enum_tables
                .borrow_mut()
                .entry((owner_module.to_owned(), allow_local))
                .or_insert_with(|| Rc::new(self.enum_table(owner_module, allow_local))),
        );
        crate::v2::analysis::check_stmts_definite_init(stmts, &enums, &|f| {
            // `std::rel`'s `try_daily(&mut x)` and its kin are told apart from user helpers:
            // they write `x` only when they return true, and never read it.
            self.lookup_fn(owner_module, f, allow_local)
                .is_some_and(|(m, d, local)| !crate::v2::analysis::is_std_rel_try(&m, &d, f, local))
                || (allow_local
                    && (self.trees.contains_key(f) || self.lifecycle_trees.contains_key(f)))
        })
    }

    /// The enums visible in `(owner_module, allow_local)`, with their variants' names.
    fn enum_table(&self, owner_module: &str, allow_local: bool) -> EnumTable {
        let mut enums = EnumTable::new();
        if let Some(scope) = self.resolved.module_scopes.get(owner_module) {
            for (name, (def_mod, decl)) in &scope.enums {
                let key = format!("enum::{def_mod}::{}", decl.name);
                if let Some(resolved) = self.all_enums.get(&key) {
                    enums.insert(
                        name.clone(),
                        Some(resolved.variants.keys().cloned().collect()),
                    );
                }
            }
        }
        if allow_local {
            for (name, key) in &self.local_enums {
                if let Some(resolved) = self.all_enums.get(key) {
                    enums.insert(
                        name.clone(),
                        Some(resolved.variants.keys().cloned().collect()),
                    );
                }
            }
        }
        enums
    }

    pub(super) fn lookup_bitflags(
        &self,
        owner_module: &str,
        name: &str,
        allow_local: bool,
    ) -> Option<&ResolvedBitflags> {
        match self.lookup_named_type(owner_module, name, allow_local) {
            Some(ResolvedNamedType::Bitflags(key)) => self.all_bitflags.get(&key),
            _ => None,
        }
    }

    pub(super) fn lookup_object_schema(
        &self,
        owner_module: &str,
        name: &str,
        allow_local: bool,
    ) -> Option<&ResolvedObjectSchema> {
        match self.lookup_named_type(owner_module, name, allow_local) {
            Some(ResolvedNamedType::Object(key)) => self.object_schemas.get(&key),
            _ => None,
        }
    }

    pub(super) fn resolve_value_type(
        &self,
        ty: &V2Type,
        owner_module: &str,
        allow_local: bool,
        span: Span,
    ) -> Result<ValueType> {
        match ty {
            V2Type::I16 => Ok(ValueType::I16),
            V2Type::Bool => Ok(ValueType::Bool),
            V2Type::ObjectId => Ok(ValueType::ObjectId),
            V2Type::Named(name) => match self.lookup_named_type(owner_module, name, allow_local) {
                Some(ResolvedNamedType::Enum(k)) if self.all_enums.contains_key(&k) => {
                    Ok(ValueType::Enum(k))
                }
                Some(ResolvedNamedType::Bitflags(k)) if self.all_bitflags.contains_key(&k) => {
                    Ok(ValueType::Bitflags(k))
                }
                Some(ResolvedNamedType::Object(k)) if self.object_schemas.contains_key(&k) => {
                    Ok(ValueType::ObjectRef(k))
                }
                _ => Err(Error::at(span, format!("unknown type '{name}'"))),
            },
            other => Err(Error::at(
                span,
                format!("unsupported value type '{}'", other.display_name()),
            )),
        }
    }

    pub(super) fn lookup_extern_mod(
        &self,
        owner_module: &str,
        name: &str,
        allow_local: bool,
    ) -> Option<(String, bool, &ExternModDecl)> {
        if allow_local && let Some((m, decl)) = self.local_extern_mods.get(name) {
            return Some((m.clone(), true, decl));
        }
        self.resolved
            .module_scopes
            .get(owner_module)
            .and_then(|s| s.extern_mods.get(name))
            .map(|(m, decl)| (m.clone(), false, decl))
    }

    /// Extern blocks from every lexical scope used by this object.
    fn extern_mods(&self) -> impl Iterator<Item = (&str, bool, &ExternModDecl)> {
        let scoped = self
            .resolved
            .module_scopes
            .values()
            .flat_map(|s| s.extern_mods.values())
            .map(|(m, decl)| (m.as_str(), false, decl));
        let local = self
            .local_extern_mods
            .values()
            .map(|(m, decl)| (m.as_str(), true, decl));
        scoped.chain(local)
    }

    pub(super) fn has_typed_externs(&self) -> bool {
        self.extern_mods()
            .any(|(_, _, decl)| decl.fns.iter().any(|f| !f.ctx.contexts.is_empty()))
    }

    /// Resolves a qualified call through the extern module visible at the call site.
    pub(super) fn extern_callable_sig(
        &self,
        owner_module: &str,
        allow_local: bool,
        module: &str,
        name: &str,
        span: Span,
    ) -> Result<Option<CallableSig>> {
        let Some((decl_mod, is_local, decl)) =
            self.lookup_extern_mod(owner_module, module, allow_local)
        else {
            return Ok(None);
        };
        let f = decl.fns.iter().find(|f| f.name == name).ok_or_else(|| {
            Error::at(
                span,
                format!("extern mod '{}' has no fn '{name}'", decl.name),
            )
        })?;
        self.check_extern_library(decl, span)?;
        let sig = self.resolve_callable_sig(
            format!("{module}::{name}"),
            f.id,
            CallContext::Extern,
            &f.params,
            &f.ret,
            &decl_mod,
            is_local,
            f.span,
        )?;
        Ok(Some(CallableSig {
            frame_args: f.frame_args(),
            ctx: f.ctx.clone(),
            ..sig
        }))
    }

    /// Whether tree `id`'s frame holds at most four arguments, by every declaration of it the
    /// object can see from anywhere: a sibling tree's frame, an `extern` fn's
    /// `#[frame(args = N)]` or else its positional parameters, in any module or in the object
    /// (an `extern` is trusted to declare its whole frame; `#[frame(args = unknown)]` proves
    /// nothing), or, for a global tree, `std::globals` whether or not anything imports it (its
    /// frames are checked against the original's). The question ignores scope, since one tree
    /// has one frame: an inlined helper sees its module's declarations, but the object's own
    /// may disagree. `false` when none names it or two disagree.
    ///
    /// A semi-global ID (`8192..`) names a tree of the library the running object links
    /// (`semi_global: "Name";`), so only an `extern "Name" mod` declaration of that library
    /// proves it narrow; one made for another library describes another tree and is not
    /// consulted, while one with no library might describe this tree and must agree. `false`
    /// for an object with no link.
    pub(super) fn frame_is_narrow(&self, id: u16) -> bool {
        let (frames, settled) = self.declared_frames(id);
        settled && !frames.is_empty() && frames.iter().all(|n| n.is_some_and(|n| n <= 4))
    }

    /// The widest frame any declaration of tree `id` that may describe it gives it (`None` when
    /// none states a width). Unlike [`Self::frame_is_narrow`], a semi-global ID no library
    /// block settles still counts its untagged declarations: each may describe the tree.
    pub(super) fn widest_declared_frame(&self, id: u16) -> Option<usize> {
        self.declared_frames(id).0.into_iter().flatten().max()
    }

    /// The frame widths the declarations of tree `id` that may describe it give it (see
    /// [`Self::frame_is_narrow`]), and whether they settle it: `false` for a semi-global ID
    /// with no link, or whose library declares nothing for it.
    fn declared_frames(&self, id: u16) -> (Vec<Option<usize>>, bool) {
        let mut frames = self
            .trees
            .values()
            .filter(|sig| sig.id == id)
            .map(|sig| sig.frame_args)
            .collect::<Vec<_>>();
        let (externs, settled) = self.extern_declarations(id);
        frames.extend(externs.into_iter().map(|(_, _, _, f)| f.frame_args()));
        if (256..=4095).contains(&id) {
            frames.extend(
                std_global_fns()
                    .iter()
                    .filter(|f| f.id == id)
                    .map(crate::v2::ast::ExternFnDecl::frame_args),
            );
        }
        (frames, settled)
    }

    /// The `extern` fns, in any module or in the object, that may describe tree `id` (see
    /// [`Self::frame_is_narrow`]), each with its module, whether that is the object and its
    /// block's name, and whether they settle it: `false` for a semi-global ID with no link, or
    /// whose library declares nothing for it.
    pub(super) fn extern_declarations(
        &self,
        id: u16,
    ) -> (Vec<(&str, bool, &str, &crate::v2::ast::ExternFnDecl)>, bool) {
        let (link, linked) = if id >= 8192 {
            (self.semi_global.clone(), self.semi_global.is_some())
        } else {
            (None, true)
        };
        let mut out = Vec::new();
        let mut library_declares = false;
        for (module, is_local, decl) in self.extern_mods() {
            match (&decl.library, &link) {
                (Some(_), None) => continue,
                (Some(lib), Some(link)) if !lib.eq_ignore_ascii_case(link) => continue,
                (Some(_), Some(_)) => library_declares |= decl.fns.iter().any(|f| f.id == id),
                (None, _) => {}
            }
            out.extend(
                decl.fns
                    .iter()
                    .filter(|f| f.id == id)
                    .map(|f| (module, is_local, decl.name.as_str(), f)),
            );
        }
        (out, linked && (link.is_none() || library_declares))
    }

    /// A parameter of a declaration of tree `id` other than `sig` (one that may describe it, as
    /// [`Self::extern_declarations`] picks them, or the object's own tree) that does not take
    /// every word, as `(declaration, parameter, type)`: `call_with_temps!` through any declaration
    /// passes whatever the temps hold to the one tree. `std::globals` declares only `i16`s.
    pub(super) fn other_declaration_refusing_any_word(
        &self,
        sig: &CallableSig,
    ) -> Option<(String, String, String)> {
        let own = self
            .trees
            .values()
            .filter(|t| t.id == sig.id && t.display != sig.display)
            .flat_map(|t| {
                t.params.iter().filter(|p| !takes_any_word(&p.ty)).map(|p| {
                    (
                        t.display.clone(),
                        p.name.clone(),
                        self.display_value_type(&p.ty),
                    )
                })
            });
        let (externs, _) = self.extern_declarations(sig.id);
        let externs = externs
            .into_iter()
            .flat_map(|(module, is_local, block, f)| {
                f.params.iter().filter_map(move |p| {
                    let refuses = self
                        .resolve_value_type(&p.ty, module, is_local, p.span)
                        .map_or(true, |ty| !takes_any_word(&ty));
                    refuses.then(|| {
                        (
                            format!("{block}::{}", f.name),
                            p.name.clone(),
                            p.ty.display_name(),
                        )
                    })
                })
            });
        own.chain(externs).next()
    }

    /// Whether a block of the object's library (`extern "Lib" mod`, `Lib` its link) declares
    /// semi-global `id`.
    pub(super) fn library_declares(&self, id: u16) -> bool {
        let Some(link) = &self.semi_global else {
            return false;
        };
        self.resolved
            .module_scopes
            .values()
            .flat_map(|s| s.extern_mods.values())
            .chain(self.local_extern_mods.values())
            .any(|(_, decl)| {
                decl.library
                    .as_ref()
                    .is_some_and(|lib| lib.eq_ignore_ascii_case(link))
                    && decl.fns.iter().any(|f| f.id == id)
            })
    }

    /// Refuses a call through `extern "Lib" mod` from an object that does not link `Lib`: its
    /// semi-global IDs would name another library's trees.
    pub(super) fn check_extern_library(&self, decl: &ExternModDecl, span: Span) -> Result<()> {
        let Some(lib) = &decl.library else {
            return Ok(());
        };
        match &self.semi_global {
            Some(link) if link.eq_ignore_ascii_case(lib) => Ok(()),
            link => Err(Error::at(
                span,
                format!(
                    "extern mod '{}' declares trees of semi-global library \"{lib}\", but this object {}: its semi-global IDs name {}",
                    decl.name,
                    match link {
                        Some(l) => format!("links \"{l}\" ('semi_global: \"{l}\";')"),
                        None => "links no library (add 'semi_global: \"Name\";')".to_owned(),
                    },
                    match link {
                        Some(_) => "that library's trees",
                        None => "no tree",
                    }
                ),
            )),
        }
    }

    pub(super) fn lookup_extern_bcon(
        &self,
        owner_module: &str,
        name: &str,
        allow_local: bool,
    ) -> Option<&ExternBconDecl> {
        if allow_local && let Some((_, decl)) = self.local_extern_bcons.get(name) {
            return Some(decl);
        }
        self.resolved
            .module_scopes
            .get(owner_module)
            .and_then(|s| s.extern_bcons.get(name))
            .map(|(_, decl)| decl)
    }

    /// Value of a `const` item visible from `owner_module` (object/template-local first).
    pub(super) fn lookup_const(
        &self,
        owner_module: &str,
        name: &str,
        allow_local: bool,
    ) -> Option<i64> {
        if allow_local && let Some(&v) = self.local_consts.get(name) {
            return Some(v);
        }
        self.resolved
            .module_scopes
            .get(owner_module)
            .and_then(|s| s.consts.get(name))
            .map(|(_, decl)| decl.value)
    }

    /// `true` if `name` refers to a private BCON table or `extern bcon` block in this scope.
    pub(super) fn is_bcon_table_name(
        &self,
        owner_module: &str,
        name: &str,
        allow_local: bool,
    ) -> bool {
        (allow_local && self.bcon_tables.contains_key(name))
            || self
                .lookup_extern_bcon(owner_module, name, allow_local)
                .is_some()
    }

    /// Resolves `table.entry` to its `.air` constant operand and (for private tables) its
    /// compile-time value. Returns `None` if `table` is not a BCON table name in scope.
    pub(super) fn lookup_bcon_entry(
        &self,
        owner_module: &str,
        table: &str,
        entry: &str,
        allow_local: bool,
        span: Span,
    ) -> Option<Result<(String, Option<i16>)>> {
        if allow_local && let Some(t) = self.bcon_tables.get(table) {
            return Some(match t.entries.get(entry) {
                Some(&(addr, val)) => Ok((format!("bcon[{addr}]"), Some(val))),
                None => Err(Error::at(
                    span,
                    format!(
                        "BCON table '{}' (BCON {}) has no entry '{entry}'",
                        t.label, t.id
                    ),
                )),
            });
        }
        let decl = self.lookup_extern_bcon(owner_module, table, allow_local)?;
        Some(match decl.entries.iter().find(|e| e.name == entry) {
            Some(e) => Ok((format!("bcon[{}]", e.address), None)),
            None => Err(Error::at(
                span,
                format!("'#[bcon] extern mod {table}' has no entry '{entry}'"),
            )),
        })
    }

    /// Resolves an `extern mod` fn or standalone tree signature's declared types.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_callable_sig(
        &self,
        display: String,
        id: u16,
        context: CallContext,
        params: &[AbiParam],
        ret: &ReturnAbi,
        decl_module: &str,
        allow_local: bool,
        span: Span,
    ) -> Result<CallableSig> {
        let resolve = |ty: &V2Type, pspan: Span, what: &str| -> Result<ValueType> {
            self.resolve_value_type(ty, decl_module, allow_local, pspan)
                .map_err(|_| {
                    Error::at(
                        pspan,
                        format!(
                            "{what} has unsupported type '{}' in {display} (expected i16, bool, ObjectId, enum, bitflags, or object type)",
                            ty.display_name()
                        ),
                    )
                })
        };
        let mut out_params = Vec::with_capacity(params.len());
        let mut positional = 0usize;
        for p in params {
            let ty = resolve(&p.ty, p.span, &format!("parameter '{}'", p.name))?;
            if p.slot == AbiParamSlot::Positional {
                positional += 1;
            }
            out_params.push(ResolvedAbiParam {
                name: p.name.clone(),
                ty,
                slot: p.slot,
                is_mut: p.is_mut,
            });
        }
        if positional > 8 {
            return Err(Error::at(
                span,
                format!(
                    "{display} declares {positional} positional parameters (SimAntics passes at most 8 via temps)"
                ),
            ));
        }
        // Positional args passed through `call(temps)` land in `temp[0..positional]`; an explicit
        // `#[temp(N)]` binding inside that window would be overwritten.
        for p in params {
            if let AbiParamSlot::Temp(t) = p.slot
                && usize::from(t) < positional
            {
                return Err(Error::at(
                    p.span,
                    format!(
                        "parameter '{}' '#[temp({t})]' collides with positional parameter #{t} of {display}, which is passed in temp[{t}] by 'call(temps)' (bind explicit temps at or above temp[{positional}])",
                        p.name
                    ),
                ));
            }
        }
        let ret = match ret {
            ReturnAbi::OptionTuple { fields } => ResolvedReturnAbi::OptionTuple {
                fields: fields
                    .iter()
                    .map(|(ty, temp)| Ok((resolve(ty, span, "return value")?, *temp)))
                    .collect::<Result<_>>()?,
            },
            ReturnAbi::Void => ResolvedReturnAbi::Void,
            ReturnAbi::Bool => ResolvedReturnAbi::Bool,
            ReturnAbi::Result => ResolvedReturnAbi::Result,
            ReturnAbi::Value {
                ty,
                temp,
                option: false,
            } => ResolvedReturnAbi::Value {
                ty: resolve(ty, span, "return value")?,
                temp: *temp,
            },
            ReturnAbi::Value {
                ty,
                temp,
                option: true,
            } => ResolvedReturnAbi::OptionValue {
                ty: resolve(ty, span, "return value")?,
                temp: *temp,
            },
            ReturnAbi::ResultValue { ty, temp } => ResolvedReturnAbi::ResultValue {
                ty: resolve(ty, span, "return value")?,
                temp: *temp,
            },
        };
        Ok(CallableSig {
            display,
            id,
            context,
            receiver: SelfReceiver::None,
            params: out_params,
            ret,
            // An `extern` declares its callee's whole frame; standalone trees refine this from
            // `#[frame(args = )]`.
            frame_args: Some(positional),
            ctx: ContextSig::default(),
            cursor_param: false,
        })
    }

    pub(super) fn display_value_type(&self, ty: &ValueType) -> String {
        match ty {
            ValueType::I16 => "i16".to_owned(),
            ValueType::Bool => "bool".to_owned(),
            ValueType::ObjectId => "ObjectId".to_owned(),
            ValueType::Enum(k) => self
                .all_enums
                .get(k)
                .map_or_else(|| k.clone(), |e| e.display_name.clone()),
            ValueType::Bitflags(k) => self
                .all_bitflags
                .get(k)
                .map_or_else(|| k.clone(), |b| b.display_name.clone()),
            ValueType::ObjectRef(k) => self
                .object_schemas
                .get(k)
                .map_or_else(|| k.clone(), |o| o.display_name.clone()),
            ValueType::Mutex(inner) => inner.display_name().to_owned(),
        }
    }
}

/// Whether a parameter of type `ty` takes every word, as `call_with_temps!` passes them: `i16`,
/// untyped handles, `bitflags` types and the open `std::engine` enums do. A closed enum would
/// reach a `match` arm it does not list, a typed handle would name an object of another type,
/// and a `bool` compares as 0 or 1 (`b == true`).
pub(super) fn takes_any_word(ty: &ValueType) -> bool {
    match ty {
        ValueType::I16 | ValueType::ObjectId | ValueType::Bitflags(_) => true,
        ValueType::Enum(key) => is_engine_enum_key(key),
        ValueType::Bool | ValueType::ObjectRef(_) | ValueType::Mutex(_) => false,
    }
}

/// The `extern fn`s `std::globals` declares, parsed once.
fn std_global_fns() -> &'static [crate::v2::ast::ExternFnDecl] {
    static FNS: std::sync::OnceLock<Vec<crate::v2::ast::ExternFnDecl>> = std::sync::OnceLock::new();
    FNS.get_or_init(|| {
        let source = crate::v2::loader::std_module_source(&["globals".to_owned()])
            .expect("std::globals is built in");
        let file = crate::v2::parser::parse_v2_file(source).expect("std::globals parses");
        file.items
            .into_iter()
            .filter_map(|item| match item {
                crate::v2::ast::V2Item::ExternMod(m) => Some(m.fns),
                _ => None,
            })
            .flatten()
            .collect()
    })
}
