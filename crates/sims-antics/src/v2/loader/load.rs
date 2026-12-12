//! The recursive module loader: parsing, import resolution and scope building for each module.

use super::*;

impl<'a> ModuleLoader<'a> {
    /// Resolves a module parsed by [`parse_v2_for_loading`]: loads its imports first, so its
    /// cursor desugar sees which imported inline helpers may move the cursor (their modules'
    /// signatures), then resolves the desugared file.
    pub(super) fn resolve_module(
        &mut self,
        module_id: String,
        mut file: V2File,
        is_root: bool,
    ) -> Result<ResolvedModule> {
        self.loading_stack.push(module_id.clone());
        let mut keys = BTreeMap::new();
        for use_decl in &file.uses {
            let key = self.load_module_path(&use_decl.module_path, use_decl.span)?;
            keys.insert(use_decl.module_path.clone(), key);
        }
        self.loading_stack.pop();
        let imported = crate::v2::cursor::moving_imports(&file, |path| {
            keys.get(path)
                .and_then(|key| self.loaded.get(key))
                .map(|module| crate::v2::cursor::ModuleSignature {
                    moving: &module.moving_fns,
                    templates: &module.template_moving_fns,
                    names: module.pub_names(),
                    externs: &module.extern_slots,
                })
        });
        let extern_slots = crate::v2::cursor::exported_externs(&file);
        let moving = crate::v2::cursor::desugar_file(&mut file, &imported)?;
        self.resolve_parsed_module(module_id, &file, is_root, imported, moving, extern_slots)
    }

    fn resolve_parsed_module(
        &mut self,
        module_id: String,
        file: &V2File,
        is_root: bool,
        imported: crate::v2::cursor::Imports,
        moving: BTreeSet<String>,
        extern_slots: crate::v2::cursor::ExportedExterns,
    ) -> Result<ResolvedModule> {
        self.loading_stack.push(module_id.clone());

        let mut functions: BTreeMap<String, (String, FnDecl)> = BTreeMap::new();
        let mut templates: BTreeMap<String, (String, TemplateDecl)> = BTreeMap::new();
        let mut enums: BTreeMap<String, (String, EnumDecl)> = BTreeMap::new();
        let mut bitflags: BTreeMap<String, (String, BitflagsDecl)> = BTreeMap::new();
        let mut imported_objects: BTreeMap<String, (String, ObjectDecl)> = BTreeMap::new();
        let mut objects = Vec::new();
        let mut pub_functions = BTreeMap::new();
        let mut pub_templates = BTreeMap::new();
        let mut pub_enums = BTreeMap::new();
        let mut pub_bitflags = BTreeMap::new();
        let mut pub_objects = BTreeMap::new();
        let mut extern_mods: BTreeMap<String, (String, ExternModDecl)> = BTreeMap::new();
        let mut extern_bcons: BTreeMap<String, (String, ExternBconDecl)> = BTreeMap::new();
        let mut pub_extern_mods = BTreeMap::new();
        let mut pub_extern_bcons = BTreeMap::new();
        let mut consts: BTreeMap<String, (String, ConstDecl)> = BTreeMap::new();
        let mut pub_consts = BTreeMap::new();
        let mut all_local_names = BTreeSet::new();

        // 1. Register local items first so duplicate local names are caught clearly.
        for item in &file.items {
            match item {
                V2Item::Const(c) => {
                    if !all_local_names.insert(c.name.clone()) {
                        return Err(Error::at(
                            c.span,
                            format!("duplicate top-level item '{}' in {module_id}", c.name),
                        ));
                    }
                    if c.is_pub {
                        pub_consts.insert(c.name.clone(), c.clone());
                    }
                    consts.insert(c.name.clone(), (module_id.clone(), c.clone()));
                }
                V2Item::Fn(f) => {
                    if !all_local_names.insert(f.name.clone()) {
                        return Err(Error::at(
                            f.span,
                            format!("duplicate top-level item '{}' in {module_id}", f.name),
                        ));
                    }
                    if f.is_pub {
                        pub_functions.insert(f.name.clone(), f.clone());
                    }
                    functions.insert(f.name.clone(), (module_id.clone(), f.clone()));
                }
                V2Item::Template(t) => {
                    if !all_local_names.insert(t.name.clone()) {
                        return Err(Error::at(
                            t.span,
                            format!("duplicate top-level item '{}' in {module_id}", t.name),
                        ));
                    }
                    if t.is_pub {
                        pub_templates.insert(t.name.clone(), t.clone());
                    }
                    templates.insert(t.name.clone(), (module_id.clone(), t.clone()));
                }
                V2Item::Enum(e) => {
                    if !all_local_names.insert(e.name.clone()) {
                        return Err(Error::at(
                            e.span,
                            format!("duplicate top-level item '{}' in {module_id}", e.name),
                        ));
                    }
                    if e.is_pub {
                        pub_enums.insert(e.name.clone(), e.clone());
                    }
                    enums.insert(e.name.clone(), (module_id.clone(), e.clone()));
                }
                V2Item::Bitflags(b) => {
                    if !all_local_names.insert(b.name.clone()) {
                        return Err(Error::at(
                            b.span,
                            format!("duplicate top-level item '{}' in {module_id}", b.name),
                        ));
                    }
                    if b.is_pub {
                        pub_bitflags.insert(b.name.clone(), b.clone());
                    }
                    bitflags.insert(b.name.clone(), (module_id.clone(), b.clone()));
                }
                V2Item::ExternMod(m) => {
                    if !all_local_names.insert(m.name.clone()) {
                        return Err(Error::at(
                            m.span,
                            format!("duplicate top-level item '{}' in {module_id}", m.name),
                        ));
                    }
                    if m.is_pub {
                        pub_extern_mods.insert(m.name.clone(), m.clone());
                    }
                    extern_mods.insert(m.name.clone(), (module_id.clone(), m.clone()));
                }
                V2Item::ExternBcon(b) => {
                    if !all_local_names.insert(b.name.clone()) {
                        return Err(Error::at(
                            b.span,
                            format!("duplicate top-level item '{}' in {module_id}", b.name),
                        ));
                    }
                    if b.is_pub {
                        pub_extern_bcons.insert(b.name.clone(), b.clone());
                    }
                    extern_bcons.insert(b.name.clone(), (module_id.clone(), b.clone()));
                }
                V2Item::Object(obj) => {
                    let type_name = obj.type_ident();
                    if crate::v2::ast::is_reserved_type_name(&type_name) {
                        return Err(Error::at(
                            obj.span,
                            format!(
                                "object '{}' derives reserved built-in type name '{type_name}'",
                                obj.name
                            ),
                        ));
                    }
                    if !all_local_names.insert(type_name.clone()) {
                        return Err(Error::at(
                            obj.span,
                            format!(
                                "duplicate top-level item/object type '{type_name}' in {module_id}"
                            ),
                        ));
                    }
                    // Only a module another one imports exports its objects.
                    if !is_root {
                        pub_objects.insert(type_name.clone(), obj.clone());
                    }
                    imported_objects.insert(type_name, (module_id.clone(), obj.clone()));
                    objects.push(obj.clone());
                }
            }
        }

        // 2. Resolve each `use` declaration.
        for use_decl in &file.uses {
            let target_key = self.load_module_path(&use_decl.module_path, use_decl.span)?;
            let target = self
                .loaded
                .get(&target_key)
                .expect("load_module_path inserts into self.loaded");
            let glob_items: Vec<crate::v2::ast::UseItem>;
            let use_items = match use_decl.items.as_slice() {
                [only] if only.name == "*" => {
                    glob_items = target
                        .pub_names()
                        .into_iter()
                        // `std::flags` declares the prelude types (`Height`, `Placement`),
                        // which every module already sees under their built-in names.
                        .filter(|n| !crate::v2::ast::is_reserved_type_name(n))
                        // A name already bound here (a local item or an earlier import)
                        // shadows the glob's.
                        .filter(|n| {
                            // Two `extern mod` blocks of one name merge instead.
                            (extern_mods.contains_key(n) && target.pub_extern_mods.contains_key(n))
                                || !(functions.contains_key(n)
                                    || templates.contains_key(n)
                                    || enums.contains_key(n)
                                    || bitflags.contains_key(n)
                                    || imported_objects.contains_key(n)
                                    || extern_mods.contains_key(n)
                                    || extern_bcons.contains_key(n)
                                    || consts.contains_key(n))
                        })
                        .map(|name| crate::v2::ast::UseItem {
                            span: only.span,
                            name,
                            alias: None,
                        })
                        .collect();
                    glob_items.as_slice()
                }
                items => items,
            };
            for item in use_items {
                let local_name = item.alias.as_ref().unwrap_or(&item.name);
                // `use std::flags::Height;` names the prelude type itself: nothing to bind.
                if target_key == STD_PRELUDE_MODULE
                    && item.alias.is_none()
                    && crate::v2::ast::is_std_prelude_type_name(local_name)
                {
                    continue;
                }
                if crate::v2::ast::is_reserved_type_name(local_name) {
                    return Err(Error::at(
                        item.span,
                        format!("cannot bind import to reserved built-in type name '{local_name}'"),
                    ));
                }
                if local_name == "world" {
                    return Err(Error::at(
                        item.span,
                        "'world' names the engine globals ('world.hour') and cannot name an import",
                    ));
                }
                let name_taken = functions.contains_key(local_name)
                    || templates.contains_key(local_name)
                    || enums.contains_key(local_name)
                    || bitflags.contains_key(local_name)
                    || imported_objects.contains_key(local_name)
                    || extern_mods.contains_key(local_name)
                    || extern_bcons.contains_key(local_name)
                    || consts.contains_key(local_name);
                if let Some(fn_decl) = target.pub_functions.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    functions.insert(local_name.clone(), (target_key.clone(), fn_decl.clone()));
                } else if let Some(tpl_decl) = target.pub_templates.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    templates.insert(local_name.clone(), (target_key.clone(), tpl_decl.clone()));
                } else if let Some(enum_decl) = target.pub_enums.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    enums.insert(local_name.clone(), (target_key.clone(), enum_decl.clone()));
                } else if let Some(bf_decl) = target.pub_bitflags.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    bitflags.insert(local_name.clone(), (target_key.clone(), bf_decl.clone()));
                } else if let Some(obj_decl) = target.pub_objects.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    imported_objects
                        .insert(local_name.clone(), (target_key.clone(), obj_decl.clone()));
                } else if let Some(m_decl) = target.pub_extern_mods.get(&item.name) {
                    if let Some((base_owner, base)) = extern_mods.get(local_name) {
                        let merged =
                            merge_extern_mods(base_owner, base, &target_key, m_decl, item.span)?;
                        extern_mods.insert(local_name.clone(), merged);
                        continue;
                    }
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    extern_mods.insert(local_name.clone(), (target_key.clone(), m_decl.clone()));
                } else if let Some(b_decl) = target.pub_extern_bcons.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    extern_bcons.insert(local_name.clone(), (target_key.clone(), b_decl.clone()));
                } else if let Some(c_decl) = target.pub_consts.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    consts.insert(local_name.clone(), (target_key.clone(), c_decl.clone()));
                } else if target.all_local_names.contains(&item.name) {
                    return Err(Error::at(
                        item.span,
                        format!(
                            "item '{}' in module '{}' is private (declare it 'pub' to import)",
                            item.name, target_key
                        ),
                    ));
                } else {
                    return Err(Error::at(
                        item.span,
                        format!("module '{}' has no item named '{}'", target_key, item.name),
                    ));
                }
            }
        }

        // 3. Auto-import `std::prelude` convenience verbs unless already bound here.
        let mut prelude_types = BTreeSet::new();
        if module_id != STD_PRELUDE_FNS_MODULE && !module_id.starts_with("std::") {
            let prelude_path = vec!["std".to_owned(), "prelude".to_owned()];
            let prelude_key = self.load_module_path(&prelude_path, Span::default())?;
            if let Some(prelude) = self.loaded.get(&prelude_key) {
                for (name, fn_decl) in &prelude.pub_functions {
                    let taken = functions.contains_key(name)
                        || templates.contains_key(name)
                        || enums.contains_key(name)
                        || bitflags.contains_key(name)
                        || imported_objects.contains_key(name)
                        || extern_mods.contains_key(name)
                        || extern_bcons.contains_key(name)
                        || consts.contains_key(name);
                    if !taken {
                        functions.insert(name.clone(), (prelude_key.clone(), fn_decl.clone()));
                    }
                }
            }
            // 4. Auto-import the `std::flags` and `std::engine` types (`AnimFlags`,
            //    `RelFacing`, ...) the same way: a local item or any import of the name wins.
            for module in STD_PRELUDE_TYPE_MODULES {
                let path = vec!["std".to_owned(), module.to_owned()];
                let key = self.load_module_path(&path, Span::default())?;
                let Some(std_module) = self.loaded.get(&key) else {
                    continue;
                };
                let taken =
                    |name: &String,
                     enums: &BTreeMap<String, (String, EnumDecl)>,
                     bitflags: &BTreeMap<String, (String, BitflagsDecl)>| {
                        all_local_names.contains(name)
                            || crate::v2::ast::is_reserved_type_name(name)
                            || functions.contains_key(name)
                            || templates.contains_key(name)
                            || enums.contains_key(name)
                            || bitflags.contains_key(name)
                            || imported_objects.contains_key(name)
                            || extern_mods.contains_key(name)
                            || extern_bcons.contains_key(name)
                            || consts.contains_key(name)
                    };
                for (name, decl) in &std_module.pub_enums {
                    if !taken(name, &enums, &bitflags) {
                        enums.insert(name.clone(), (key.clone(), decl.clone()));
                        prelude_types.insert(name.clone());
                    }
                }
                for (name, decl) in &std_module.pub_bitflags {
                    if !taken(name, &enums, &bitflags) {
                        bitflags.insert(name.clone(), (key.clone(), decl.clone()));
                        prelude_types.insert(name.clone());
                    }
                }
            }
        }

        self.loading_stack.pop();

        let scope = ModuleScope {
            functions: functions.clone(),
            templates: templates.clone(),
            enums: enums.clone(),
            bitflags: bitflags.clone(),
            objects: imported_objects,
            extern_mods,
            extern_bcons,
            consts,
            prelude_types,
        };

        if !is_root {
            let template_moving_fns = pub_templates
                .iter()
                .map(|(name, t): (&String, &TemplateDecl)| {
                    let fns = t
                        .members
                        .iter()
                        .filter_map(|m| match m {
                            crate::v2::ast::ObjectMember::Fn(f) if moving.contains(&f.name) => {
                                Some(f.name.clone())
                            }
                            _ => None,
                        })
                        .collect();
                    (name.clone(), fns)
                })
                .collect();
            let moving_fns = moving
                .into_iter()
                .filter(|name| pub_functions.contains_key(name))
                .collect();
            self.loaded.insert(
                module_id.clone(),
                LoadedModuleData {
                    pub_functions,
                    pub_templates,
                    pub_enums,
                    pub_bitflags,
                    pub_objects,
                    pub_extern_mods,
                    pub_extern_bcons,
                    pub_consts,
                    all_local_names,
                    moving_fns,
                    template_moving_fns,
                    extern_slots,
                    scope: scope.clone(),
                },
            );
        }

        let mut module_scopes: BTreeMap<String, ModuleScope> = self
            .loaded
            .iter()
            .map(|(k, v)| (k.clone(), v.scope.clone()))
            .collect();
        module_scopes.insert(module_id.clone(), scope);

        Ok(ResolvedModule {
            module_id,
            functions,
            templates,
            enums,
            bitflags,
            objects,
            module_scopes,
            imported_moving_fns: imported.moving,
            imported_extern_slots: imported.externs,
        })
    }

    fn load_module_path(&mut self, path: &[String], span: Span) -> Result<String> {
        for seg in path {
            validate_ident_segment(seg, span)?;
        }
        let pack_seg = &path[0];
        let mod_segs = &path[1..];
        let canonical_key = path.join("::");

        if self.loading_stack.len() >= MAX_IMPORT_DEPTH {
            return Err(Error::at(
                span,
                format!("module import depth exceeds maximum of {MAX_IMPORT_DEPTH}"),
            ));
        }

        if let Some(pos) = self.loading_stack.iter().position(|m| m == &canonical_key) {
            let mut cycle: Vec<&str> = self.loading_stack[pos..]
                .iter()
                .map(String::as_str)
                .collect();
            cycle.push(&canonical_key);
            return Err(Error::at(
                span,
                format!("cyclic module import detected: {}", cycle.join(" -> ")),
            ));
        }

        if self.loaded.contains_key(&canonical_key) {
            return Ok(canonical_key);
        }

        // 1. Check virtual in-memory modules first (for unit tests and virtual packs). `std` is
        // the bundled modules' alone: a virtual module never stands for one, so what the
        // compiler trusts a `std` path to name (the `std::rel` try helpers, a glob of `std`
        // binding no name a guard of `temp_bindings` watches) holds under any resolver.
        if pack_seg != "std"
            && let Some(virtual_src) = self.config.virtual_modules.get(&canonical_key)
        {
            let parsed = parse_v2_for_loading(virtual_src, false)
                .map_err(|e| e.with_context(&canonical_key))?;
            self.resolve_module(canonical_key.clone(), parsed, false)?;
            return Ok(canonical_key);
        }

        // 2. The built-in `std` modules.
        if pack_seg == "std" {
            let Some(src) = std_module_source(mod_segs) else {
                return Err(Error::at(
                    span,
                    format!(
                        "unknown built-in module '{canonical_key}' (expected one of {})",
                        STD_MODULES.map(|m| format!("'std::{m}'")).join(", ")
                    ),
                ));
            };
            // A `std` module reads only `std` (never a virtual module, step 1) and this
            // thread's modes, so its resolution is kept (`STD_MODULES_LOADED`).
            let key = (canonical_key.clone(), crate::v2::thread_modes());
            let kept = std_modules_loaded()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&key)
                .cloned();
            if let Some((uses, data)) = kept {
                // Its imports load as `resolve_module` loads them, under it on the stack.
                self.loading_stack.push(canonical_key.clone());
                for (path, span) in &uses {
                    self.load_module_path(path, *span)?;
                }
                self.loading_stack.pop();
                self.loaded.insert(canonical_key.clone(), data);
                return Ok(canonical_key);
            }
            let parsed =
                parse_v2_for_loading(src, true).map_err(|e| e.with_context(&canonical_key))?;
            let uses: Vec<(Vec<String>, Span)> = parsed
                .uses
                .iter()
                .map(|u| (u.module_path.clone(), u.span))
                .collect();
            self.resolve_module(canonical_key.clone(), parsed, false)?;
            if let Some(data) = self.loaded.get(&canonical_key) {
                std_modules_loaded()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(key, (uses, data.clone()));
            }
            return Ok(canonical_key);
        }

        // 3. Resolve pack root on disk.
        let root_canon = if self.config.pack_aliases.contains(pack_seg) {
            self.config.pack_root.as_ref().ok_or_else(|| {
                Error::at(
                    span,
                    format!(
                        "cannot resolve import '{canonical_key}' without a pack root directory"
                    ),
                )
            })?
        } else if let Some(dep_root) = self.config.dependencies.get(pack_seg) {
            dep_root
        } else {
            return Err(Error::at(
                span,
                format!(
                    "unknown pack '{pack_seg}' in 'use {canonical_key}' (not the active pack or a declared dependency)"
                ),
            ));
        };

        let file_path = resolve_module_file_in_root(root_canon, mod_segs, span)?;
        let src = read_regular_file_checked(&file_path, root_canon)?;
        let parsed =
            parse_v2_for_loading(&src, false).map_err(|e| e.with_context(file_path.display()))?;
        self.resolve_module(canonical_key.clone(), parsed, false)?;
        Ok(canonical_key)
    }
}
