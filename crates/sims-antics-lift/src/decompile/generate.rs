//! Writing the whole object from the model under a plan.

use super::*;

impl Model {
    /// The semi-global library the original links (its `GLOB` chunk), when `semi_global:`
    /// can name it: the rebuilt object then links the same file, and its semi-global calls
    /// name the same trees.
    fn semi_global_link(&self) -> Option<&str> {
        match &self.original_lookup.glob {
            Ok(Some(name)) if sims_antics::compile::check_semi_global_name(name).is_ok() => {
                Some(name.as_str())
            }
            _ => None,
        }
    }

    /// The `#[frame(args = ..)]` width semi-global tree `id`'s declaration in the linked
    /// library's block (`extern "Name" mod`) carries. The block is trusted to declare a
    /// tree's whole frame, so a declaration without one proves a call narrow (four argument
    /// words or fewer). A tree the lift does not know to be that narrow (no literal call of
    /// it, and no catalog arity of 4 or fewer) declares its catalog arity, or `unknown`,
    /// which proves nothing. An unlinked object's block is untagged and proves nothing either.
    fn semi_global_width(&self, id: u16) -> Option<String> {
        let narrow = self.literal_calls.contains_key(&id)
            || self.library_arities.get(&id).is_some_and(|&n| n <= 4);
        if narrow || self.semi_global_link().is_none() {
            return None;
        }
        // `args = N` takes a byte; a wider catalog arity (no install gives one) proves
        // nothing more than `unknown`.
        Some(
            self.library_arities
                .get(&id)
                .and_then(|&n| u8::try_from(n).ok())
                .map_or_else(|| "unknown".to_owned(), |n| n.to_string()),
        )
    }

    pub(super) fn generate(&self, plan: &Plan) -> Generated {
        let mut out = Out {
            lines: Vec::new(),
            indent: 0,
        };
        let mut stmt_ranges = Vec::new();
        let mut tree_ranges = Vec::new();
        let mut raw_counts = BTreeMap::new();
        let mut extras = BTreeSet::new();
        let mut named_other_locals = BTreeSet::new();
        let mut local_reads = BTreeSet::new();
        let mut local_writes = BTreeSet::new();
        let mut merged = BTreeSet::new();
        let mut temps_named = BTreeSet::new();
        let mut wave2_trees = BTreeSet::new();
        let mut wave3_trees = BTreeSet::new();
        let mut raw_bcons_named = BTreeSet::new();
        let mut tree_texts = BTreeMap::new();
        let mut pinned = BTreeSet::new();
        let mut layout_kept = BTreeSet::new();
        let mut named_plain = BTreeSet::new();
        let mut saves_dropped = BTreeSet::new();
        let mut stack_for = BTreeSet::new();
        let mut stack_for_clash = BTreeSet::new();
        let mut literal_compares = BTreeSet::new();
        let mut object_locals = BTreeMap::new();
        let mut refused = BTreeMap::new();
        let mut pads_omitted = BTreeMap::new();
        out.line("// Decompiled by `sims-antics lift --v2`.");
        if self.behavioral {
            for line in BEHAVIORAL_HEADER {
                out.line(line);
            }
        }
        if self.overlay_base.is_some() {
            for line in OVERLAY_HEADER {
                out.line(line);
            }
        }
        if let Some(why) = &self.overlay_refused {
            out.line(
                "// Not checked inside the original's asset envelope (`--overlay`): the original",
            );
            out.line(format!(
                "// cannot be an overlay base ({why}). The verdicts hold for a plain `build`."
            ));
        }
        if self.extra_objds > 0 {
            out.line(format!(
                "// The file has {} additional OBJD chunks that v2 cannot write as catalog variants.",
                self.extra_objds
            ));
        }
        out.line("");

        let mut lib_globals: Vec<u16> = Vec::new();
        let mut lib_semis: Vec<u16> = Vec::new();
        for &id in self.extern_calls.keys() {
            if id >= 8192 {
                lib_semis.push(id);
            } else if id >= 256 && !self.std_globals.contains(&id) {
                lib_globals.push(id);
            }
        }
        if !self.std_globals.is_empty() {
            out.line("use std::globals::*;");
            out.line("");
        }
        // The semi-global library the object links (`semi_global: "Name";`) is the one its
        // semi-global trees belong to.
        let link = self.semi_global_link();
        for (module, ids, lib) in [
            (self.globals_module(), &lib_globals, None),
            ("semi_globals", &lib_semis, link),
        ] {
            if ids.is_empty() {
                continue;
            }
            match lib {
                Some(lib) => out.line(format!("extern \"{lib}\" mod {module} {{")),
                None => out.line(format!("extern mod {module} {{")),
            }
            out.indent += 1;
            for id in ids {
                let (mut params, comment) =
                    match (self.literal_calls.get(id), self.library_arities.get(id)) {
                        (Some(&arity), _) => (
                            call_params(arity).collect::<Vec<_>>().join(", "),
                            String::new(),
                        ),
                        (None, Some(n)) => (
                            String::new(),
                            format!(" // {n} argument(s), passed in temps"),
                        ),
                        _ => (String::new(), String::new()),
                    };
                if let Some(ctx) = self.library_contexts.get(id) {
                    let mut contexts = ctx
                        .contexts
                        .iter()
                        .map(|cp| cp.declaration())
                        .collect::<Vec<_>>();
                    if !params.is_empty() {
                        contexts.push(params);
                    }
                    params = contexts.join(", ");
                }
                let ident = &self.extern_calls[id];
                let frame = match self.semi_global_width(*id).filter(|_| *id >= 8192) {
                    Some(width) => format!("#[frame(args = {width})] "),
                    None => String::new(),
                };
                out.line(format!(
                    "#[id({id})] {frame}fn {ident}({params}) -> bool;{comment}"
                ));
            }
            out.indent -= 1;
            out.line("}");
            out.line("");
        }
        if !self.extern_bcons.is_empty() {
            out.line("#[bcon]");
            out.line("extern mod library_consts {");
            out.indent += 1;
            for (addr, name) in &self.extern_bcons {
                out.line(format!("#[addr({addr})] const {name}: i16;"));
            }
            out.indent -= 1;
            out.line("}");
            out.line("");
        }

        let name = primary_object_name(&self.name);
        let ty = sims_antics::v2::ast::struct_name(&name);
        // The struct goes here once the trees are written: its fields are the states they use.
        let struct_at = out.lines.len();
        out.line(format!("impl Object for {ty} {{"));
        out.indent += 1;
        out.line(format!("const NAME: &str = \"{name}\";"));
        out.line(format!("const GUID: u32 = {};", hex_u32(self.guid)));
        out.line(format!("const PRICE: u16 = {};", self.price));
        if let Some(t) = self.object_type {
            out.line(format!("const OBJECT_TYPE: u16 = {t};"));
        }
        if let Some(n) = self.attributes {
            out.line(format!("const ATTRIBUTES: u16 = {n};"));
        }
        if let Some(lib) = link {
            out.line(format!("const SEMI_GLOBAL: &str = \"{lib}\";"));
        }
        // The catalog variants the object's other OBJDs are; one that cannot be written is
        // noted at the end of the object's `impl`.
        let variant_start = out.lines.len();
        let mut variants_skipped = Vec::new();
        let mut variant_lines_written = Vec::new();
        for v in &self.variants {
            match self.variant_fields(v, plan) {
                Ok(fields) => variant_lines_written.push(format!(
                    "Variant {{ name: \"{}\", {} }},",
                    v.name,
                    fields.join(", ")
                )),
                Err(why) => variants_skipped.push(format!(
                    "// variant \"{}\" ({}) is not written: {why}.",
                    v.name,
                    hex_u32(v.guid)
                )),
            }
        }
        if !variant_lines_written.is_empty() {
            out.line("const VARIANTS: &[Variant] = &[");
            out.indent += 1;
            for l in variant_lines_written {
                out.line(l);
            }
            out.indent -= 1;
            out.line("];");
        }
        let mut variant_lines = variant_start..out.lines.len();
        // Map `self.<name>(...)` callees (non-inherit private trees and `impl Object` hooks)
        // and `context = inherit` private trees to their tree IDs for fixed-point `&self` vs
        // `&mut self` propagation (including across `context = inherit` edges).
        let mut self_callees: BTreeMap<&str, u16> = BTreeMap::new();
        let mut inherit_callees: BTreeMap<&str, u16> = BTreeMap::new();
        let mut sim_callees: BTreeMap<&str, u16> = BTreeMap::new();
        for t in &self.trees {
            if t.omitted.is_some() {
                continue;
            }
            if let Some(kind) = t.lifecycle
                && !plan.standalone.contains(&t.id)
            {
                self_callees.insert(kind.keyword(), t.id);
            } else if plan.inherits(t) {
                inherit_callees.insert(t.ident.as_str(), t.id);
            } else {
                self_callees.insert(t.ident.as_str(), t.id);
                if plan.sim(t) {
                    sim_callees.insert(t.ident.as_str(), t.id);
                }
            }
        }

        struct TreeRecord {
            id: u16,
            start: usize,
            end: usize,
            header_line: usize,
            fn_sig_line: usize,
            body_start: usize,
            body_end: usize,
            sig_line: Option<usize>,
            as_lifecycle: Option<Lifecycle>,
            is_empty: bool,
            no_trailing_return: bool,
            raw_count: usize,
        }
        let mut emitted_trees: Vec<TreeRecord> = Vec::new();
        let mut used_states: BTreeSet<i16> = BTreeSet::new();
        let mut mut_trees: BTreeSet<u16> = BTreeSet::new();
        let mut bool_trees: BTreeSet<u16> = self.guard_tree_ids.clone();
        let mut inherit_mut_me: BTreeSet<u16> = BTreeSet::new();
        let mut inherit_mut_stack: BTreeSet<u16> = BTreeSet::new();
        let mut self_call_edges: Vec<(u16, u16)> = Vec::new();
        let mut inherit_to_inherit_edges: Vec<(u16, u16)> = Vec::new();
        let mut inherit_to_sim_edges: Vec<(u16, u16)> = Vec::new();
        let mut obj_to_inherit_edges: Vec<(u16, u16)> = Vec::new();
        let mut sim_to_inherit_edges: Vec<(u16, u16)> = Vec::new();

        let lifecycle_indices: Vec<usize> = self
            .trees
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.omitted.is_none() && t.lifecycle.is_some() && !plan.standalone.contains(&t.id)
            })
            .map(|(idx, _)| idx)
            .collect();
        let other_indices: Vec<usize> = self
            .trees
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                !(t.omitted.is_none() && t.lifecycle.is_some() && !plan.standalone.contains(&t.id))
            })
            .map(|(idx, _)| idx)
            .collect();

        let mut emit_one = |t: &TreeModel, out: &mut Out, as_lifecycle: Option<Lifecycle>| {
            let level = plan.level(t);
            let start = out.lines.len();
            let sim = plan.sim(t);
            let inherits = as_lifecycle.is_none() && plan.inherits(t);
            // The `#[id(..)]` or `#[bhav(..)]` line, which a pin goes in.
            let mut header_line = start;
            let fn_sig_line: usize;
            let sig_line: Option<usize>;
            let is_empty = t.original.instructions.is_empty();
            let mut no_trailing_return = false;
            match as_lifecycle {
                Some(kind) if !plan.framed.contains(&t.id) => {
                    // A hook keeps the original tree's label where it is not the default
                    // one, which Run Tree By Name may look for.
                    if t.label == kind.default_label() {
                        out.line(format!("#[id({})]", t.id));
                    } else {
                        out.line(format!(
                            "#[bhav(id = {}, label = \"{}\")]",
                            t.id,
                            v2_string_literal(&t.label)
                        ));
                    }
                    write_frame_allow(out, &t.original, t.frame_locals());
                    fn_sig_line = out.lines.len();
                    sig_line = Some(fn_sig_line);
                    out.line(format!("fn {}(&self) {{", kind.keyword()));
                }
                Some(kind) => {
                    // The hook keeps the tree's own header, as a plain tree does.
                    out.line(lifecycle_header(t, kind, plan));
                    write_frame_allow(out, &t.original, t.frame_locals());
                    fn_sig_line = out.lines.len();
                    sig_line = Some(fn_sig_line);
                    out.line(format!("fn {}(&self) {{", kind.keyword()));
                }
                None => {
                    if let Some(kind) = t.lifecycle {
                        out.line(format!(
                            "// The object's {0} tree, written as a plain tree: the build gives the object its own `{0}` tree at a new ID.",
                            kind.keyword()
                        ));
                    }
                    let b = &t.original;
                    header_line = out.lines.len();
                    let mut params = Vec::new();
                    if !inherits {
                        params.push("&self".to_owned());
                    }
                    if sim {
                        params.push("sim: Sim".to_owned());
                    }
                    if let Some(&arity) = self.literal_calls.get(&t.id) {
                        params.extend(call_params(arity));
                    }
                    let mut kind = if b.kind == 0 {
                        String::new()
                    } else {
                        format!(", kind = {}", b.kind)
                    };
                    // A 0-node tree (entering it faults) is `empty` with a `{}` body.
                    if b.instructions.is_empty() {
                        kind.push_str(", empty");
                    } else if b.kind == 4 && trailing_return_droppable(b) {
                        // An indexed tree enters at the node its first argument names, clamped
                        // to its last: the `return true;` v2 adds after a `raw` body would be
                        // one more node to clamp to.
                        kind.push_str(", no_trailing_return");
                        no_trailing_return = true;
                    }
                    let context = if inherits {
                        extras.insert(t.id);
                        ", context = inherit"
                    } else {
                        ""
                    };
                    let label = if t.label == t.ident {
                        String::new()
                    } else {
                        format!(", label = \"{}\"", v2_string_literal(&t.label))
                    };
                    out.line(format!(
                        "#[bhav(id = {}{label}, args = {}, locals = {}, format = {:#06x}, revision = {}{kind}{context})]",
                        t.id,
                        t.frame_args(),
                        plan.locals(t),
                        b.format,
                        b.revision,
                    ));
                    write_frame_allow(out, &t.original, t.frame_locals());
                    fn_sig_line = out.lines.len();
                    sig_line = (!inherits).then_some(fn_sig_line);
                    out.line(format!("fn {}({}) {{", t.ident, params.join(", ")));
                }
            }
            let body_start = out.lines.len();
            out.indent += 1;
            let mut raw_count = 0;
            match &t.body {
                Some(body) if level.idiomatic() => {
                    let mut named_locals = 0;
                    if as_lifecycle.is_none() && !plan.plain.contains(&t.id) {
                        let mut builtin_locals = 0;
                        let wave2 = !plan.pre_wave2.contains(&t.id);
                        let wave3 = wave2 && !plan.pre_wave3.contains(&t.id);
                        // Statement ids count in pre-order, as `walk_stmts` visits them.
                        let mut stmt = 0;
                        walk_stmts(body, &mut |s| {
                            // A statement given its idioms back declares the locals they
                            // name.
                            let drops = plan.stmt_drops(t.id, stmt);
                            stmt += 1;
                            let own2 = drops & (DROP_WAVE2 | DROP_EXTRAS) == 0;
                            let local = builtin_local(s, own2, own2 && drops & DROP_WAVE3 == 0);
                            // A local only a wave 2 (wave 3) spelling names is that
                            // spelling's, even when the spelling is not written:
                            // `drop_wave2` (`drop_wave3`) drops the pin.
                            if wave3 && local != builtin_local(s, wave2, false) {
                                wave3_trees.insert(t.id);
                            }
                            if wave2
                                && builtin_local(s, wave2, false) != builtin_local(s, false, false)
                            {
                                wave2_trees.insert(t.id);
                            }
                            if let Some(index) = local
                                && index < t.frame_locals()
                            {
                                builtin_locals = builtin_locals.max(index + 1);
                            }
                            // Every local the body reads or writes gets a pinned name.
                            for op in stmt_operands(s) {
                                if let OperandRef::Direct(o) = op
                                    && o.scope == 25
                                    && let Ok(index) = u16::try_from(o.index)
                                    && index < t.frame_locals()
                                {
                                    named_locals = named_locals.max(index + 1);
                                }
                            }
                        });
                        if plan.builtin_locals_only.contains(&t.id)
                            || named_locals <= builtin_locals
                        {
                            named_locals = builtin_locals;
                        } else {
                            named_other_locals.insert(t.id);
                        }
                    }
                    // A lifecycle block, or a tree written without the extra idioms, still
                    // names every local it reads or writes: a pinned `#[slot]` word is the
                    // frame word the number names (see [`Plan::unname_locals`]).
                    let plain_names = (as_lifecycle.is_some() || plan.plain.contains(&t.id))
                        && !plan.unnamed_locals.contains(&t.id);
                    if plain_names {
                        walk_stmts(body, &mut |s| {
                            for op in stmt_operands(s) {
                                if let OperandRef::Direct(o) = op
                                    && o.scope == 25
                                    && let Ok(index) = u16::try_from(o.index)
                                    && index < t.frame_locals()
                                {
                                    named_locals = named_locals.max(index + 1);
                                }
                            }
                        });
                        if named_locals > 0 {
                            named_plain.insert(t.id);
                        }
                    }
                    let mut tr = Translator {
                        model: self,
                        plan,
                        tree: t,
                        sim,
                        inherit: inherits,
                        next_id: 0,
                        raw: Vec::new(),
                        raw_count: 0,
                        loop_draws: false,
                        ranges: &mut stmt_ranges,
                        loop_depth: 0,
                        in_handler: false,
                        handler_depth: 0,
                        for_depth: 0,
                        labels: Vec::new(),
                        raw_escapes: BTreeSet::new(),
                        hoisted_save: hoisted_self_save(body, &t.lifted)
                            .filter(|_| !plan.saves_kept.contains(&t.id)),
                        hoisted_used: 0,
                        literal_compare: std::cell::Cell::new(false),
                        sims_loop: None,
                        cursor: None,
                        named_locals,
                        object_locals: if plan.i16_locals.contains(&t.id) {
                            BTreeSet::new()
                        } else {
                            type_test_locals(body, named_locals)
                        },
                        plain_names,
                        extras: std::cell::Cell::new(false),
                        merged: false,
                        temps_named: std::cell::Cell::new(false),
                        wave2_used: std::cell::Cell::new(false),
                        wave3_used: std::cell::Cell::new(false),
                        local_read: std::cell::Cell::new(false),
                        local_write: std::cell::Cell::new(false),
                        stack_moves: sim && sims_antics::prim_schema::stmts_write_stack_obj(body),
                        stack_for: false,
                        cur: std::cell::Cell::new(OUTSIDE_STMTS),
                        refused: std::cell::RefCell::new(BTreeSet::new()),
                        pads_omitted: std::cell::RefCell::new(BTreeSet::new()),
                    };
                    if named_locals > 0 && (plain_names || tr.extra()) {
                        // `#[slot]` pins each word the builtins address by number; the
                        // build keeps a pinned word in the frame even when nothing names it.
                        for i in 0..named_locals {
                            let ty = if tr.object_locals.contains(&(i as i16)) {
                                "ObjectId"
                            } else {
                                "i16"
                            };
                            out.line(format!("#[slot({i})] let slot_{i}: {ty};"));
                        }
                        if !tr.object_locals.is_empty() {
                            object_locals.insert(t.id, tr.object_locals.clone());
                        }
                    }
                    let body = match (tr.hoisted_save, body.split_first()) {
                        (Some(_), _) => {
                            tr.next_id += 1;
                            &body[1..]
                        }
                        // A kept save is its own statement: a `for` that took it as its
                        // save would leave the later loops' restores without one.
                        (None, Some((save, rest))) if plan.saves_kept.contains(&t.id) => {
                            tr.stmt(save, out);
                            rest
                        }
                        (None, _) => &body[..],
                    };
                    tr.block(body, out);
                    tr.flush_raw(out);
                    raw_count = tr.raw_count;
                    // Behavioral lifts leave the flag out: a dead branch's target is layout.
                    if tr.loop_draws && !self.behavioral {
                        // A hook's short `#[id(..)]` header takes its frame to hold the flag.
                        let line = &mut out.lines[header_line];
                        let indent = line.len() - line.trim_start().len();
                        let header = match as_lifecycle {
                            Some(kind) if !plan.framed.contains(&t.id) => {
                                lifecycle_header(t, kind, plan)
                            }
                            _ => line.trim_start().to_owned(),
                        };
                        if let Some(head) = header.strip_suffix(")]") {
                            *line = format!("{}{head}, loop_draws = break)]", &line[..indent]);
                        }
                    }
                    if tr
                        .hoisted_save
                        .is_some_and(|(_, loops)| tr.hoisted_used != loops)
                    {
                        saves_dropped.insert(t.id);
                    }
                    if tr.literal_compare.get() {
                        literal_compares.insert(t.id);
                    }
                    if tr.stack_for {
                        stack_for.insert(t.id);
                    }
                    if tr.extras.get() {
                        extras.insert(t.id);
                    }
                    if tr.merged {
                        merged.insert(t.id);
                    }
                    if tr.temps_named.get() {
                        temps_named.insert(t.id);
                    }
                    if tr.wave2_used.get() {
                        wave2_trees.insert(t.id);
                    }
                    if tr.wave3_used.get() {
                        wave3_trees.insert(t.id);
                    }
                    if tr.local_read.get() {
                        local_reads.insert(t.id);
                    }
                    if tr.local_write.get() {
                        local_writes.insert(t.id);
                    }
                    let tree_pads = tr.pads_omitted.take();
                    if !tree_pads.is_empty() {
                        pads_omitted.insert(t.id, tree_pads);
                    }
                    let tree_refused = tr.refused.take();
                    if !tree_refused.is_empty() {
                        refused.insert(t.id, tree_refused);
                    }
                }
                _ => {
                    let mut lines = if level == Level::Raw {
                        let (head, close) = t.body_lines;
                        let lines: Vec<&str> = t.lifted[head + 1..close.min(t.lifted.len())]
                            .iter()
                            .map(String::as_str)
                            .collect();
                        dedent(&lines)
                    } else {
                        t.labeled.clone()
                    };
                    // The names compile to the same addresses, so only a compile failure (or a
                    // tree with no lower style left) turns them off.
                    if !plan.raw_bcons_numbered.contains(&t.id)
                        && lines.iter().any(|l| l.contains("bcon["))
                    {
                        let named: Vec<String> = lines.iter().map(|l| self.name_bcons(l)).collect();
                        if named != lines {
                            raw_bcons_named.insert(t.id);
                            lines = named;
                        }
                    }
                    write_raw_block(out, &lines);
                }
            }
            let body_end = out.lines.len();
            out.indent -= 1;
            out.line("}");
            let end = out.lines.len() - 1;
            let effects = analyze_emitted_tree(
                &out.lines[body_start..body_end],
                sim,
                inherits,
                &self_callees,
                &inherit_callees,
                &sim_callees,
            );
            for s in effects.states {
                if self.states.contains(&s) {
                    used_states.insert(s);
                }
            }
            let has_raw = raw_count > 0 || !level.idiomatic();
            if inherits {
                if effects.mutates_me || has_raw {
                    inherit_mut_me.insert(t.id);
                }
                if effects.mutates_stack_obj || has_raw {
                    inherit_mut_stack.insert(t.id);
                }
                for callee_id in effects.inherit_calls {
                    inherit_to_inherit_edges.push((t.id, callee_id));
                }
                for callee_id in effects.inherit_sim_calls {
                    inherit_to_sim_edges.push((t.id, callee_id));
                }
            } else {
                if sig_line.is_some() && (effects.mutates_self || has_raw) {
                    mut_trees.insert(t.id);
                }
                for callee_id in effects.self_calls {
                    self_call_edges.push((t.id, callee_id));
                }
                for callee_id in effects.inherit_calls {
                    if sim {
                        sim_to_inherit_edges.push((t.id, callee_id));
                    } else {
                        obj_to_inherit_edges.push((t.id, callee_id));
                    }
                }
                for callee_id in effects.inherit_stack_calls {
                    sim_to_inherit_edges.push((t.id, callee_id));
                }
            }
            if effects.returns_non_true_bool {
                bool_trees.insert(t.id);
            }
            for callee_id in effects.tested_callees {
                bool_trees.insert(callee_id);
            }
            emitted_trees.push(TreeRecord {
                id: t.id,
                start,
                end,
                header_line,
                fn_sig_line,
                body_start,
                body_end,
                sig_line,
                as_lifecycle,
                is_empty,
                no_trailing_return,
                raw_count,
            });
        };

        // The lifecycle hooks, in `impl Object for`.
        for &idx in &lifecycle_indices {
            out.line("");
            let t = &self.trees[idx];
            emit_one(t, &mut out, t.lifecycle);
        }
        out.indent -= 1;
        out.line("}");
        out.line("");
        // The object's other members, in its inherent `impl`.
        out.line(format!("impl {ty} {{"));
        out.indent += 1;
        if !self.interactions.is_empty() {
            out.line("// Interactions (TTAB), kept by ID:");
            for i in &self.interactions {
                out.line(format!("// - {i}"));
            }
        }
        for (g, name) in &self.guid_consts {
            out.line(format!("const {name} = {};", hex_u32(*g)));
        }
        if !self.guid_consts.is_empty() {
            out.line("");
        }
        for b in &self.bcons {
            out.line(format!(
                "#[bcon(id = {}, label = \"{}\")]",
                b.id,
                v2_string_literal(&b.label)
            ));
            out.line(format!("mod {} {{", b.label));
            out.indent += 1;
            for (name, value) in &b.entries {
                out.line(format!("const {name}: i16 = {value};"));
            }
            out.indent -= 1;
            out.line("}");
            out.line("");
        }
        let strings_start = out.lines.len();
        if let Some(why) = &plan.strings_off {
            if !self.strings.is_empty() {
                out.line(format!("// strings are not written: {why}."));
                out.line("");
            }
        } else {
            for (id, why) in &self.strings_skipped {
                out.line(format!("// strings {id} is not written: {why}."));
            }
            if !self.strings_skipped.is_empty() {
                out.line("");
            }
            for st in &self.strings {
                if st.mac_resource {
                    out.line("#[mac_resource]");
                }
                out.line(format!(
                    "#[strings(id = {}, label = \"{}\")]",
                    st.id,
                    v2_string_literal(&st.label)
                ));
                if st.entries.is_empty() {
                    out.line(format!("const STR_{}: &[&str] = &[];", st.id));
                } else {
                    out.line(format!("const STR_{}: &[&str] = &[", st.id));
                    out.indent += 1;
                    for (_, text) in &st.entries {
                        out.line(format!("\"{}\",", v2_string_literal(text)));
                    }
                    out.indent -= 1;
                    out.line("];");
                }
                out.line("");
            }
        }
        let strings_lines = strings_start..out.lines.len();
        for (id, sound) in &self.sounds {
            out.line(format!(
                "const {}: Sound = Sound::fwav({id}, \"{}\");",
                sound.ident, sound.wav
            ));
        }
        if !self.sounds.is_empty() {
            out.line("");
        }

        for idx in other_indices {
            let t = &self.trees[idx];
            if let Some(why) = &t.omitted {
                out.line(format!(
                    "// tree {} \"{}\" is not written: {why}.",
                    t.id,
                    clean_label(&t.label)
                ));
                out.line("");
                continue;
            }
            emit_one(t, &mut out, None);
            out.line("");
        }

        // Fixed-point propagate `&mut self` across private `self.<method>(...)` and
        // `context = inherit` call edges (matching lowering's `check_inherit_calls`).
        let mut changed = true;
        while changed {
            changed = false;
            for &(caller, callee) in &self_call_edges {
                if mut_trees.contains(&callee) && mut_trees.insert(caller) {
                    changed = true;
                }
            }
            for &(caller, callee) in &inherit_to_inherit_edges {
                if inherit_mut_me.contains(&callee) && inherit_mut_me.insert(caller) {
                    changed = true;
                }
                if inherit_mut_stack.contains(&callee) && inherit_mut_stack.insert(caller) {
                    changed = true;
                }
            }
            for &(caller, sim_callee) in &inherit_to_sim_edges {
                if mut_trees.contains(&sim_callee) && inherit_mut_stack.insert(caller) {
                    changed = true;
                }
            }
            for &(caller, inherit_callee) in &obj_to_inherit_edges {
                if inherit_mut_me.contains(&inherit_callee) && mut_trees.insert(caller) {
                    changed = true;
                }
            }
            for &(caller, inherit_callee) in &sim_to_inherit_edges {
                if inherit_mut_stack.contains(&inherit_callee) && mut_trees.insert(caller) {
                    changed = true;
                }
            }
        }
        for rec in &emitted_trees {
            if let Some(sig_line) = rec.sig_line
                && mut_trees.contains(&rec.id)
            {
                out.lines[sig_line] = out.lines[sig_line].replacen("(&self", "(&mut self", 1);
            }
        }

        // Apply explicit `-> bool` signatures for guard/check trees, trees that return `false`
        // (or a boolean expression), and trees whose callers inspect their boolean outcome.
        // Void trees normalize standalone `return true;` (outside `raw { }`) to `return;`, and
        // bare statement calls to `-> bool` private callees become `let _ = ...;` so they do not
        // trigger `dropped_bool_call`.
        let bool_self_names: BTreeSet<&str> = self_callees
            .iter()
            .filter(|(_, id)| bool_trees.contains(id))
            .map(|(&name, _)| name)
            .collect();
        let bool_inherit_names: BTreeSet<&str> = inherit_callees
            .iter()
            .filter(|(_, id)| bool_trees.contains(id))
            .map(|(&name, _)| name)
            .collect();
        let bool_sim_names: BTreeSet<&str> = sim_callees
            .iter()
            .filter(|(_, id)| bool_trees.contains(id))
            .map(|(&name, _)| name)
            .collect();
        let mut ret_inserts: Vec<(usize, usize)> = Vec::new();
        let mut ret_shift = 0usize;
        for rec in &mut emitted_trees {
            rec.start += ret_shift;
            rec.end += ret_shift;
            rec.header_line += ret_shift;
            rec.fn_sig_line += ret_shift;
            rec.body_start += ret_shift;
            rec.body_end += ret_shift;
            if let Some(s) = &mut rec.sig_line {
                *s += ret_shift;
            }
            let is_bool = bool_trees.contains(&rec.id);
            if is_bool && let Some(head) = out.lines[rec.fn_sig_line].strip_suffix(" {") {
                out.lines[rec.fn_sig_line] = format!("{head} -> bool {{");
            }
            // Rewrite lines in body (outside `raw { ... }` blocks):
            // - void trees: standalone `return true;` -> `return;`
            // - all trees: bare statement calls to `-> bool` private callees -> `let _ = ...;`
            let mut raw_depth = 0usize;
            for line in &mut out.lines[rec.body_start..rec.body_end] {
                let trimmed = line.trim();
                if raw_depth > 0 {
                    for ch in trimmed.chars() {
                        match ch {
                            '{' => raw_depth += 1,
                            '}' => raw_depth = raw_depth.saturating_sub(1),
                            _ => {}
                        }
                    }
                    continue;
                }
                if trimmed == "raw {" || trimmed.starts_with("raw { ") {
                    let opens = trimmed.matches('{').count();
                    let closes = trimmed.matches('}').count();
                    raw_depth = opens.saturating_sub(closes);
                    continue;
                }
                let indent = line.len() - line.trim_start().len();
                if !is_bool && trimmed == "return true;" {
                    *line = format!("{}return;", &line[..indent]);
                    continue;
                }
                if trimmed.ends_with(");")
                    && !trimmed.starts_with("let ")
                    && !trimmed.starts_with("return ")
                    && !trimmed.starts_with("if ")
                    && !trimmed.starts_with("while ")
                {
                    let is_bool_stmt_call = if let Some(rest) = trimmed.strip_prefix("self.")
                        && let Some((name, _)) = rest.split_once('(')
                    {
                        bool_self_names.contains(name)
                    } else if let Some(rest) = trimmed.strip_prefix("stack_obj.")
                        && let Some((name, _)) = rest.split_once('(')
                    {
                        bool_sim_names.contains(name)
                    } else if let Some(rest) = trimmed.strip_prefix("Self::")
                        && let Some((name, _)) = rest.split_once('(')
                    {
                        bool_inherit_names.contains(name) || bool_sim_names.contains(name)
                    } else if let Some((name, _)) = trimmed.split_once('(') {
                        bool_inherit_names.contains(name)
                    } else {
                        false
                    };
                    if is_bool_stmt_call {
                        *line = format!("{}let _ = {trimmed}", &line[..indent]);
                    }
                }
            }
            if is_bool
                && !rec.is_empty
                && !rec.no_trailing_return
                && !emitted_body_always_returns(&out.lines[rec.body_start..rec.body_end])
            {
                let close = &out.lines[rec.end];
                let ci = close.len() - close.trim_start().len();
                let orig_end = rec.end - ret_shift;
                out.lines
                    .insert(rec.end, format!("{}    return true;", &close[..ci]));
                rec.body_end += 1;
                rec.end += 1;
                ret_inserts.push((orig_end, 1));
                ret_shift += 1;
            }
        }
        if !ret_inserts.is_empty() {
            for r in &mut stmt_ranges {
                let shift: usize = ret_inserts
                    .iter()
                    .filter(|&&(orig_end, _)| orig_end < r.start)
                    .map(|&(_, n)| n)
                    .sum();
                r.start += shift;
                r.end += shift;
            }
        }

        // Apply `plan.pins` and `plan.layouts`, recording final tree ranges and texts.
        let mut dead_inserts: Vec<(usize, usize)> = Vec::new();
        let mut line_shift = 0usize;
        for rec in &emitted_trees {
            let start = rec.start + line_shift;
            let end = rec.end + line_shift;
            let header_line = rec.header_line + line_shift;
            let text = out.lines[start..=end].join("\n");
            let mut added_here = 0usize;
            if let Some((written, _, Some(pin))) = plan.pins.get(&rec.id)
                && (*written == text
                    || plan
                        .local_reads
                        .as_ref()
                        .is_some_and(|p| p.contains(&rec.id)))
            {
                let t = self.tree(rec.id).expect("emitted tree exists");
                let line = &mut out.lines[header_line];
                let indent = line.len() - line.trim_start().len();
                let header = if let Some(kind) = rec.as_lifecycle
                    && !plan.framed.contains(&rec.id)
                    && !line.contains(", loop_draws = break)]")
                {
                    lifecycle_header(t, kind, plan)
                } else {
                    line.trim_start().to_owned()
                };
                let header = header.strip_suffix(")]").unwrap_or(&header);
                *line = format!(
                    "{}{header}{})]",
                    &line[..indent],
                    pin.pin.as_ref().map_or(String::new(), TreePin::bhav_fields)
                );
                if !pin.dead_nodes.is_empty() {
                    let close = &out.lines[end];
                    let ci = close.len() - close.trim_start().len();
                    let block = sims_antics::node_order::dead_nodes_block(
                        &pin.dead_nodes,
                        &format!("{}    ", &close[..ci]),
                    );
                    let dead_lines: Vec<String> = block.lines().map(str::to_owned).collect();
                    added_here = dead_lines.len();
                    out.lines.splice(end..end, dead_lines);
                    dead_inserts.push((rec.end, added_here));
                    line_shift += added_here;
                }
                pinned.insert(rec.id);
            }
            if let Some((written, true)) = plan.layouts.get(&rec.id)
                && (*written == text
                    || plan
                        .local_reads
                        .as_ref()
                        .is_some_and(|p| p.contains(&rec.id)))
            {
                let line = &mut out.lines[header_line];
                if line.trim_start().starts_with("#[bhav(")
                    && let Some(head) = line.strip_suffix(")]")
                {
                    *line = format!("{head}, keep_layout)]");
                    layout_kept.insert(rec.id);
                }
            }
            if stack_for.contains(&rec.id) && steps_stack_obj(&text) {
                stack_for_clash.insert(rec.id);
            }
            tree_texts.insert(rec.id, text);
            tree_ranges.push((rec.id, start, end + added_here));
            raw_counts.insert(rec.id, rec.raw_count);
        }
        if !dead_inserts.is_empty() {
            for r in &mut stmt_ranges {
                let shift: usize = dead_inserts
                    .iter()
                    .filter(|&&(orig_end, _)| orig_end < r.start)
                    .map(|&(_, n)| n)
                    .sum();
                r.start += shift;
                r.end += shift;
            }
        }
        for l in variants_skipped {
            out.line(l);
        }
        while out.lines.last().is_some_and(String::is_empty) {
            out.lines.pop();
        }
        out.indent = 0;
        if out
            .lines
            .last()
            .is_some_and(|l| *l == format!("impl {ty} {{"))
        {
            // An inherent impl with no member is left out.
            out.lines.pop();
            while out.lines.last().is_some_and(String::is_empty) {
                out.lines.pop();
            }
        } else {
            out.line("}");
        }
        // The struct, spliced in above `impl Object for`: a field for each state the trees
        // name as `self.attr_N`, at its slot (the slots between are padding), so the object
        // keeps the slots of the original's attributes. `#[derive(Default)]` stores no initial
        // value, so a lifted `init` hook is never changed by zero-init stores.
        let mut struct_lines = vec!["#[derive(Default)]".to_owned(), format!("struct {ty} {{")];
        let mut at = 0i16;
        for &s in &used_states {
            match s - at {
                0 => {}
                1 => struct_lines.push(format!("    _pad_{at}: i16,")),
                gap => struct_lines.push(format!("    _pad_{at}: [i16; {gap}],")),
            }
            struct_lines.push(format!("    attr_{s}: i16,"));
            at = s + 1;
        }
        struct_lines.push("}".to_owned());
        struct_lines.push(String::new());
        let delta = struct_lines.len();
        out.lines.splice(struct_at..struct_at, struct_lines);
        for r in &mut stmt_ranges {
            r.start += delta;
            r.end += delta;
        }
        for r in &mut tree_ranges {
            r.1 += delta;
            r.2 += delta;
        }
        variant_lines.start += delta;
        variant_lines.end += delta;
        // (Empty when the inherent impl, which would hold them, was left out.)
        let end = out.lines.len();
        let strings_lines =
            (strings_lines.start + delta).min(end)..(strings_lines.end + delta).min(end);
        // A GUID constant only `raw` text needed (its trees went `raw`) is left out; the
        // blank line keeps the line numbers the statement ranges use. One that a raw line
        // `polish` may spell natively would name ([`raw_local_line`]) stays until then.
        let spelled: Vec<String> = out
            .lines
            .iter()
            .filter_map(|l| raw_local_line(l.trim().strip_suffix(';')?, &self.guid_consts))
            .collect();
        let mut text = out.lines.join("\n");
        text.push('\n');
        let text = clear_unused_guid_consts(&text, &self.guid_consts, &spelled);
        Generated {
            text,
            stmt_ranges,
            tree_ranges,
            raw_counts,
            extras,
            named_other_locals,
            local_reads,
            local_writes,
            merged,
            temps_named,
            wave2: wave2_trees,
            wave3: wave3_trees,
            raw_bcons_named,
            tree_texts,
            pinned,
            layout_kept,
            named_plain,
            saves_dropped,
            stack_for_clash,
            literal_compares,
            object_locals,
            variant_lines,
            strings_lines,
            refused,
            pads_omitted,
        }
    }
}
