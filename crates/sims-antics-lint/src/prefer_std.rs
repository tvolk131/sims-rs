//! `prefer_std_*` predicates, `std::rel`, purity access and `std::rng` idioms.

use super::*;

impl FileLinter<'_> {
    /// How this file calls `std::<module>::<name>` by its bare name: `Some(None)` when it is
    /// in scope already, `Some(Some(line))` when `line` brings it in, and `None` when the bare
    /// name may mean something else here (a binding, a constant, an item, a user function or
    /// another import) or the code is a template's member, which other files build.
    fn std_fn_scope(&self, module: &str, name: &str) -> Option<Option<String>> {
        if self.in_template
            || self.bound.contains(name)
            || self.sim_bindings.contains(name)
            || self.const_names.contains(name)
            || self.item_names.contains(name)
            || self
                .own_callables
                .as_ref()
                .is_none_or(|own| own.contains(name))
        {
            return None;
        }
        let mut imported = false;
        for u in self.uses {
            let std_module =
                u.module_path.len() == 2 && u.module_path[0] == "std" && u.module_path[1] == module;
            for item in &u.items {
                let local = item.alias.as_deref().unwrap_or(&item.name);
                if std_module && (item.name == "*" || (item.name == name && local == name)) {
                    imported = true;
                } else if local == name
                    || (item.name == "*" && std_glob_fns(&u.module_path).iter().any(|f| f == name))
                {
                    return None;
                }
            }
        }
        if imported {
            return Some(None);
        }
        if self.user_fn(name) {
            return None;
        }
        Some(Some(format!("use std::{module}::{name};")))
    }

    /// `prefer_std_sim` / `prefer_std_time`: a comparison that a `std::sim` or `std::time`
    /// predicate names (`h.age < 18` is `is_child(h)`, `world.time_of_day == 2` is
    /// `is_night()`), negated or not. The predicates inline to the same compare node, so the
    /// rewrite is proposed like any spelling and kept only where it builds the same bytes.
    pub(super) fn prefer_std_predicate(&mut self, x: &V2Expr, parent: Option<&V2Expr>) {
        let V2Expr::Binary {
            span: op_at,
            lhs,
            op,
            rhs,
        } = x
        else {
            return;
        };
        // The value compared with: a literal, or (on `world.time_of_day`) the `TimeOfDay`
        // variant `untyped_engine_constant` writes for one, with its text.
        let (value, value_text) = match rhs.as_ref() {
            V2Expr::Int(_, v) => (*v, v.to_string()),
            V2Expr::Path(_, segs)
                if matches!(lhs.as_ref(), V2Expr::Index { base, index, .. }
                    if is_ident(base, "global") && matches!(index.as_ref(), V2Expr::Int(_, 4))) =>
            {
                let Some(found) = self.time_of_day_variant(segs) else {
                    return;
                };
                found
            }
            _ => return,
        };
        let value = &value;
        let (rule_name, module, name, handle, lhs_text) = match lhs.as_ref() {
            V2Expr::Field { base, field, .. } => {
                // `stack_obj.neighbor.age`: the stack object's neighbor record, which the
                // helpers reading only its words take by name.
                let (h, neighbor) = match base.as_ref() {
                    V2Expr::Ident(_, h) => (h, false),
                    V2Expr::Field {
                        base: record,
                        field: n,
                        ..
                    } if n == "neighbor"
                        && matches!(record.as_ref(), V2Expr::Ident(_, s) if s == "stack_obj") =>
                    {
                        let V2Expr::Ident(_, h) = record.as_ref() else {
                            return;
                        };
                        (h, true)
                    }
                    _ => return,
                };
                let name = match (field.as_str(), op, *value) {
                    ("age", V2BinOp::Lt, 18) => "is_child",
                    ("age", V2BinOp::Ge, 18) => "is_adult",
                    ("kind", V2BinOp::Gt, 1) => "is_pet",
                    ("object_type", V2BinOp::Eq, 2) => "is_person",
                    ("visitor_kind", V2BinOp::Gt, 0) => "is_visitor",
                    ("visitor_kind", V2BinOp::Eq, 0) => "is_resident",
                    _ => return,
                };
                // The running Sim or the stack object: a handle the helper binds by name. Any
                // other handle (a loop's, a `let`'s) the helper copies and reads through the
                // cursor, as a foreign field read is built; either way the rewrite is kept only
                // where it builds the same bytes.
                let sim = self.sims.iter().any(|s| s == h)
                    && (h != "me" || !(self.me_bcon || self.bound.contains("me")));
                let stack =
                    h == "stack_obj" && !self.bound.contains(h) && !self.sim_bindings.contains(h);
                let handle = h != "stack_obj"
                    && h != "me"
                    && (self.bound.contains(h) || self.sim_bindings.contains(h));
                if neighbor && !stack {
                    return;
                }
                if !(sim || stack || handle) {
                    return;
                }
                let arg = if neighbor {
                    format!("{h}.neighbor")
                } else {
                    h.clone()
                };
                let lhs_text = format!("{arg}.{field}");
                (PREFER_STD_SIM, "sim", name, arg, lhs_text)
            }
            V2Expr::Index { base, index, .. }
                if is_ident(base, "global") && matches!(index.as_ref(), V2Expr::Int(_, 4)) =>
            {
                let name = match (op, *value) {
                    (V2BinOp::Eq, 0) => "is_day",
                    (V2BinOp::Eq, 1) => "is_dusk",
                    (V2BinOp::Eq, 2) => "is_night",
                    (V2BinOp::Eq, 3) => "is_dawn",
                    _ => return,
                };
                if self.bound.contains("world") || self.sim_bindings.contains("world") {
                    return;
                }
                (
                    PREFER_STD_TIME,
                    "time",
                    name,
                    String::new(),
                    "world.time_of_day".to_owned(),
                )
            }
            _ => return,
        };
        let src = self.source;
        let Some(op_off) = self.offset(*op_at) else {
            return;
        };
        let op_text = match op {
            V2BinOp::Lt => "<",
            V2BinOp::Ge => ">=",
            V2BinOp::Gt => ">",
            _ => "==",
        };
        if !src[op_off..].starts_with(op_text) {
            return;
        }
        // The comparison's own text: `<lhs> <op> <digits>`, the handle not part of a longer
        // path (`a.stack_obj.age`).
        let before = src[..op_off].trim_end_matches([' ', '\t']);
        let Some(start) = before.strip_suffix(lhs_text.as_str()).map(str::len) else {
            return;
        };
        if src[..start]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == ':')
        {
            return;
        }
        let after_op = op_off + op_text.len();
        let digits_at = after_op
            + (src[after_op..].len() - src[after_op..].trim_start_matches([' ', '\t']).len());
        let digits = src[digits_at..]
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != ':')
            .unwrap_or(src.len() - digits_at);
        if src[digits_at..digits_at + digits] != value_text {
            return;
        }
        let mut end = digits_at + digits;
        let mut start = start;
        let call = format!("{name}({handle})");
        let mut replacement = call.clone();
        // `!(<comparison>)` reads `!is_child(h)`.
        if let Some(V2Expr::Unary {
            op: V2UnaryOp::Not,
            span: not_at,
            ..
        }) = parent
            && let Some(not_off) = self.offset(*not_at)
            && src[not_off..start]
                .chars()
                .all(|c| matches!(c, '!' | '(' | ' '))
            && src[not_off..start].replace(' ', "") == "!("
            && src[end..].trim_start_matches(' ').starts_with(')')
        {
            end += src[end..].len() - src[end..].trim_start_matches(' ').len() + 1;
            start = not_off;
            replacement = format!("!{call}");
        }
        if src[start..end].contains('\n') {
            return;
        }
        let Some(import) = self.std_fn_scope(module, name) else {
            return;
        };
        let raw = src[start..end].to_owned();
        let help = match &import {
            Some(line) => format!(
                "write `{replacement}` and add `{line}`; `std::{module}::{name}` builds the same compare"
            ),
            None => {
                format!("write `{replacement}`; `std::{module}::{name}` builds the same compare")
            }
        };
        self.propose(
            rule_name,
            *op_at,
            format!("`{raw}` is `{replacement}`"),
            help,
            replacement.clone(),
            vec![TextEdit {
                start,
                end,
                replacement,
            }],
            import,
        );
    }

    /// The value and text of `segs` when it names a `std::engine::TimeOfDay` variant as this
    /// file spells the type (`TimeOfDay::Night` is 2).
    fn time_of_day_variant(&self, segs: &[String]) -> Option<(i64, String)> {
        let [ty, variant] = segs else {
            return None;
        };
        let (spelled, import) = self.engine_type_scope("engine", "TimeOfDay")?;
        if import.is_some() || *ty != spelled {
            return None;
        }
        let value = (0..=3).find(|&v| {
            sims_antics::v2::analysis::engine::std_engine_name("engine", "TimeOfDay", v)
                == Some(variant.as_str())
        })?;
        Some((value, format!("{ty}::{variant}")))
    }

    /// `prefer_std_rel`: a non-creating relationship read `std::rel` names, on the plain
    /// daily or lifetime column of either direction: `Rel::from_me().try_get(&mut v)` is
    /// `try_daily(&mut v)`, `Rel::to_me().column(RelColumn::Lifetime).try_get(&mut v)` is
    /// `try_lifetime_to_me(&mut v)`. The helper is that one chain, so the rewrite is proposed
    /// like any spelling and kept only where it builds the same bytes. A chain with another
    /// modifier (`.legacy()`, `.neighborhood()`, `.of(..)`) is not one of them.
    pub(super) fn prefer_std_rel(&mut self, x: &V2Expr) {
        let Some(chain) = sims_antics::v2::lower::extract_builder_chain(x) else {
            return;
        };
        if chain.noun != "Rel"
            || chain.terminal != "try_get"
            || !chain.ctor_args.is_empty()
            || !chain.ctor_type_args.is_empty()
            || !chain.terminal_type_args.is_empty()
        {
            return;
        }
        let to_me = match chain.ctor {
            "from_me" => false,
            "to_me" => true,
            _ => return,
        };
        let lifetime = match chain.modifiers.as_slice() {
            [] => false,
            [("column", [a], [], _)] => match &a.value {
                V2Expr::Int(_, 0) => false,
                V2Expr::Int(_, 1) => true,
                V2Expr::Path(_, segs)
                    if segs.len() == 2 && segs[0] == "RelColumn" && self.std_rel_column =>
                {
                    match segs[1].as_str() {
                        "Daily" => false,
                        "Lifetime" => true,
                        _ => return,
                    }
                }
                _ => return,
            },
            _ => return,
        };
        let [arg] = chain.terminal_args else {
            return;
        };
        if !matches!(arg.value, V2Expr::MutRef { .. }) {
            return;
        }
        let name = match (lifetime, to_me) {
            (false, false) => "try_daily",
            (true, false) => "try_lifetime",
            (false, true) => "try_daily_to_me",
            (true, true) => "try_lifetime_to_me",
        };
        // The chain's own text: from `Rel::` to the `)` closing `try_get(..)`.
        let mut root = x;
        while let V2Expr::MethodCall { receiver, .. } = root {
            root = receiver.as_ref();
        }
        let V2Expr::Call { callee, .. } = root else {
            return;
        };
        let src = self.source;
        let (Some(start), Some(term_off), Some(arg_off)) = (
            self.offset(callee.span()),
            self.offset(chain.terminal_span),
            self.offset(arg.span),
        ) else {
            return;
        };
        if !src[start..].starts_with("Rel::")
            || src[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
            || term_off < start
            || arg_off < term_off
        {
            return;
        }
        let Some(open) = src[term_off..arg_off].rfind('(').map(|k| term_off + k) else {
            return;
        };
        if src[term_off..open].trim_start_matches('.').trim() != "try_get" {
            return;
        }
        let mut depth = 0usize;
        let mut end = None;
        for (k, c) in src[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(open + k + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            return;
        };
        let arg_text = src[open + 1..end - 1]
            .trim()
            .trim_end_matches(',')
            .trim_end();
        if !arg_text.starts_with("&mut") || arg_text.contains('\n') {
            return;
        }
        let Some(import) = self.std_fn_scope("rel", name) else {
            return;
        };
        let raw: String = src[start..end]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let replacement = format!("{name}({arg_text})");
        let help = match &import {
            Some(line) => format!(
                "write `{replacement}` and add `{line}`; `std::rel::{name}` builds the same read"
            ),
            None => format!("write `{replacement}`; `std::rel::{name}` builds the same read"),
        };
        // Secondary: a nicer spelling of a read that is already typed, so its builds never
        // crowd another rule's finding out of the file's trial budget.
        self.secondary = true;
        self.propose(
            PREFER_STD_REL,
            callee.span(),
            format!("`{raw}` is `{replacement}`"),
            help,
            replacement.clone(),
            vec![TextEdit {
                start,
                end,
                replacement,
            }],
            import,
        );
        self.secondary = false;
    }

    /// `direct_temp_access`, `raw_stack_obj` and `raw_register`: a `temp[N]` (or bare
    /// `temp`), the `stack_obj` cursor, or a `local[N]`, `param[N]`, `.person[N]` or
    /// `.data[N]` word named outside `unsafe { }` and `raw { }`. Reported at the place itself,
    /// a write (an assignment's target, a `&mut` argument) told from a read. A `raw { }` block
    /// is a statement the walk never enters, and a `std` helper's body is inlined by lowering,
    /// never linted where it is called, so neither reports. A binding named `temp` (a `let`, a
    /// parameter) hides the bare register name, but not `temp[N]`, which lowering always reads
    /// as the register; a binding named `local` or `param` hides the indexed form too.
    pub(super) fn purity_access(&mut self, x: &V2Expr, parent: Option<&V2Expr>) {
        if self.in_unsafe > 0 {
            return;
        }
        // The indexed forms are reported once, at the index expression.
        if let (V2Expr::Ident(..), Some(p @ V2Expr::Index { base, .. })) = (x, parent)
            && std::ptr::eq(base.as_ref(), x)
            && raw_register_place(p, &|n| {
                self.bound.contains(n) || self.sim_bindings.contains(n)
            })
            .is_some()
        {
            return;
        }
        let bound = |n: &str| self.bound.contains(n) || self.sim_bindings.contains(n);
        let Some((rule_name, place)) = raw_register_place(x, &bound) else {
            return;
        };
        // Where the place starts: an indexed word at its base (`temp` in `temp[0]`,
        // `stack_obj` in `stack_obj.data[2]`).
        let place_at = match x {
            V2Expr::Index { base, .. } => base.span(),
            _ => x.span(),
        };
        let place_addr = addr(x);
        let write = self.written.contains(&place_addr);
        let (message, help) = if rule_name == RAW_REGISTER {
            (
                format!(
                    "`{place}` {} directly",
                    if write { "written" } else { "read" }
                ),
                "name the value with a typed `let` local, parameter or field, or keep the access in an `unsafe { }` block where the tree must name the word".to_owned(),
            )
        } else if rule_name == DIRECT_TEMP_ACCESS {
            (
                format!(
                    "`{place}` {} directly",
                    if write { "written" } else { "read" }
                ),
                "hold the value in a typed `let` local, pass it through a `&mut` out-parameter, or keep the access in an `unsafe { }` block where the tree must name the temp".to_owned(),
            )
        } else {
            (
                format!(
                    "the `stack_obj` cursor {} directly",
                    if write { "written" } else { "read" }
                ),
                "name the object with a typed handle (`let h: Object = ..;`, `if let Some(h) = ..`, `for h in ..`) or a `std` helper, or keep the cursor move in an `unsafe { }` block".to_owned(),
            )
        };
        self.warn(rule_name, place_at, message, Some(help));
    }

    /// `prefer_std_rng`, offered to behavioral lifts only: a draw into a plain local whose
    /// value only the next statement's `if` test reads (`random(&mut r, 3); if r == 0 {`) is
    /// `if one_in(3) {` (`coin_flip()` for a range of 2, `chance_percent(p)` for `r < p` on a
    /// range of 100; `!(..)`, `r != 0` and `r >= p` as the negations). The helper draws into a
    /// local of its own, so the rewrite builds other bytes. The local is declared once (`let r: i16;`), and nothing
    /// else in the body reads it (every other place that names it writes it), so the drawn
    /// value is dead after the test on every path. A local named nowhere else loses its `let`
    /// too, but a `#[slot(N)]` one keeps its frame word and is rewritten only where the body
    /// names it elsewhere. A body with a `raw { }` block or a `local[N]` is skipped. A draw into
    /// a temp (`temp[0]` to `temp[7]`) is a candidate where the statements after the test in
    /// its own block write the temp before any reads it (or none names it); enclosing blocks,
    /// loop back edges, callers, callees and primitives are the checker's to prove. The lift
    /// keeps the rewrite only where its equivalence check proves the tree unchanged.
    pub(super) fn prefer_std_rng(&mut self, list: &[V2Stmt], i: usize) {
        if self.unbuilt
            || self.in_template
            || self.draw_opaque
            || self.user_fn("random")
            || self.bound.contains("random")
        {
            return;
        }
        let V2Stmt::Expr {
            span: draw_at,
            expr,
        } = &list[i]
        else {
            return;
        };
        let V2Expr::Call {
            callee,
            type_args,
            args,
            ..
        } = expr
        else {
            return;
        };
        if !is_ident(callee, "random") || !type_args.is_empty() || args.len() != 2 {
            return;
        }
        let V2Expr::MutRef { inner: cell, .. } = &args[0].value else {
            return;
        };
        let range = match &args[1].value {
            V2Expr::Int(_, n) if *n > 0 => n.to_string(),
            V2Expr::Path(_, segs) => segs.join("::"),
            _ => return,
        };
        let Some(V2Stmt::If {
            span: if_at,
            cond: if_cond,
            then_body,
            else_body,
        }) = list.get(i + 1)
        else {
            return;
        };
        if if_at.line != draw_at.line + 1 {
            return;
        }
        // A plain local, declared once (`let c: i16;`) and not pinned to a frame word, or a
        // temp (`temp[0]` to `temp[7]`).
        let (cell_text, local) = match cell.as_ref() {
            V2Expr::Ident(_, cell_text) => {
                let decl_line = match self
                    .draw_sites
                    .get(&format!("let {cell_text}"))
                    .map(Vec::as_slice)
                {
                    Some([(line, _, true)]) => *line,
                    _ => return,
                };
                if self.sims.contains(cell_text) || self.sim_bindings.contains(cell_text) {
                    return;
                }
                let pinned = self.draw_sites.contains_key(&format!("slot {cell_text}"));
                let Some(sites) = self.draw_sites.get(cell_text) else {
                    return;
                };
                // The test reads the cell once, and nothing else in the body reads it: every
                // other place that names it writes it (`c = ..`), so the drawn value is dead
                // after the test on every path, around any loop, and no `local[N]` names its
                // frame word.
                let on = |line: usize| sites.iter().filter(move |(l, _, _)| *l == line);
                if on(draw_at.line).count() != 1
                    || on(if_at.line).count() != 1
                    || self.draw_sites.contains_key("local")
                    || sites
                        .iter()
                        .any(|(l, _, write)| *l != draw_at.line && *l != if_at.line && !write)
                {
                    return;
                }
                // A local named nowhere else goes with its `let`; a `#[slot(N)]` one keeps its
                // frame word, so it is rewritten only where the body still names it elsewhere.
                let local = match (sites.len() == 2, pinned) {
                    (true, true) => return,
                    (true, false) => Some(decl_line),
                    (false, _) => None,
                };
                (cell_text.clone(), local)
            }
            // A temp is other state than a local: a caller, a callee or a primitive may read
            // it, so no reading of the body shows the drawn value dead. The behavioral checker
            // does, where it is: it compares only the temps each primitive may read and the
            // tree's callers read after it returns (`live_out_temps`), and every temp at a
            // fault. Here the shape only has to leave the value unread by the code in view: the
            // test is its one read on the line, and up to the next statement that overwrites
            // the temp whole, nothing after the draw names it but writes.
            V2Expr::Index { base, index, .. }
                if is_ident(base, "temp") && !self.bound.contains("temp") =>
            {
                let V2Expr::Int(_, k) = index.as_ref() else {
                    return;
                };
                if !(0..8).contains(k) {
                    return;
                }
                let k = *k as u8;
                if temp_mentions(if_cond, k) != 1
                    || then_body
                        .iter()
                        .chain(else_body)
                        .any(|s| stmt_names_temp(s, k))
                    || !temp_unread_until_written(&list[i + 2..], k)
                {
                    return;
                }
                (format!("temp[{k}]"), None)
            }
            _ => return,
        };
        let cell_text = &cell_text;
        let line_of = |n: usize| -> Option<(usize, &str)> {
            let start = *self.line_starts.get(n.checked_sub(1)?)?;
            let text = *self.lines.get(n - 1)?;
            text.is_ascii().then_some((start, text))
        };
        let (Some((draw_start, draw_line)), Some((if_start, if_line))) =
            (line_of(draw_at.line), line_of(if_at.line))
        else {
            return;
        };
        let draw_stmt = draw_line.trim();
        let call_text = format!("random(&mut {cell_text}, {range})");
        if draw_stmt != format!("{call_text};") {
            return;
        }
        let indent = if_line.len() - if_line.trim_start().len();
        let Some(cond) = if_line
            .trim()
            .strip_prefix("if ")
            .and_then(|c| c.strip_suffix(" {"))
        else {
            return;
        };
        let (mut negated, bare) = match cond.strip_prefix("!(").and_then(|c| c.strip_suffix(')')) {
            Some(inner) => (true, inner),
            None => (false, cond),
        };
        // `t != 0` and `t >= p` are the negations, as a behavioral lift may flip them.
        let flipped = [(" != ", " == "), (" >= ", " < ")]
            .iter()
            .find_map(|(from, to)| {
                bare.strip_prefix(cell_text.as_str())
                    .and_then(|r| r.strip_prefix(from))
                    .map(|r| format!("{cell_text}{to}{r}"))
            });
        let bare = match flipped {
            Some(b) => {
                negated = !negated;
                b
            }
            None => bare.to_owned(),
        };
        let (module, name, helper) = if bare == format!("{cell_text} == 0") {
            if range == "2" {
                ("rng", "coin_flip", "coin_flip()".to_owned())
            } else {
                ("rng", "one_in", format!("one_in({range})"))
            }
        } else if let Some(p) = bare.strip_prefix(&format!("{cell_text} < "))
            && range == "100"
            && !p.is_empty()
            && !p.contains(cell_text.as_str())
            // A literal, a plain name or a state (`40`, `odds`, `self.odds`): the helper reads
            // it before the draw, so it must be a read that cannot fault or draw.
            && {
                let name = |t: &str| {
                    t.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                        && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                };
                p.parse::<i16>().is_ok()
                    || name(p)
                    || p.strip_prefix("self.").is_some_and(name)
            }
        {
            ("math", "chance_percent", format!("chance_percent({p})"))
        } else {
            return;
        };
        if self.bound.contains(name) || self.sim_bindings.contains(name) {
            return;
        }
        let Some(import) = self.std_fn_scope(module, name) else {
            return;
        };
        let replacement = if negated {
            format!("!{helper}")
        } else {
            helper
        };
        let cond_start = if_start + indent + "if ".len();
        let mut edits = vec![
            TextEdit {
                start: draw_start,
                end: draw_start + draw_line.len() + 1,
                replacement: String::new(),
            },
            TextEdit {
                start: cond_start,
                end: cond_start + cond.len(),
                replacement: replacement.clone(),
            },
        ];
        if let Some(n) = local {
            let Some((decl_start, decl_line)) = line_of(n) else {
                return;
            };
            let decl = decl_line.trim();
            if decl != format!("let {cell_text}: i16;")
                && decl != format!("let mut {cell_text}: i16;")
            {
                return;
            }
            edits.insert(
                0,
                TextEdit {
                    start: decl_start,
                    end: decl_start + decl_line.len() + 1,
                    replacement: String::new(),
                },
            );
        }
        if edits.iter().any(|e| {
            self.source
                .get(e.start..e.end)
                .is_none_or(|t| has_comment(t) || (e.replacement.is_empty() && !t.ends_with('\n')))
        }) {
            return;
        }
        let what = format!("`{call_text}` then `if {cond}`");
        // Other bytes, and a candidate only: frame words read through a helper the
        // body calls, and the like, are left to the proof the lift runs on it.
        self.behavioral_candidate(
            PREFER_STD_RNG,
            *draw_at,
            format!("{what} is `if {replacement}`"),
            format!(
                "write `if {replacement}`; `std::{module}::{name}` draws into a local of its own"
            ),
            Some(replacement),
            edits,
            import.into_iter().collect(),
        );
    }

    pub(super) fn propose_method(
        &mut self,
        name: &str,
        at: Span,
        start: usize,
        end: usize,
        text: String,
    ) {
        self.propose(
            PREFER_METHOD_SYNTAX,
            at,
            format!("`{name}(..)` has a method form on its target"),
            format!("write `{text}`; it builds the same primitive"),
            text.clone(),
            vec![TextEdit {
                start,
                end,
                replacement: text,
            }],
            None,
        );
    }
}
