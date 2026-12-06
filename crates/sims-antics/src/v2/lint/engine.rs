//! Engine names and constants: std engine names, data and field flags, engine fields, constants and flag methods.

use super::*;

/// The `pub fn`s `use <path>::*;` brings in when `path` is a built-in `std::<module>` (the
/// loader's embedded `std` sources: `std::math::min`, `std::motives::restore_motive_loop`,
/// `std::budget::try_charge`, ...); empty for any other path.
pub(super) fn std_glob_fns(path: &[String]) -> &'static [String] {
    static FNS: std::sync::OnceLock<BTreeMap<&'static str, Vec<String>>> =
        std::sync::OnceLock::new();
    let fns = FNS.get_or_init(|| {
        let mut out = BTreeMap::new();
        for module in crate::v2::loader::STD_MODULES {
            let Some(src) = crate::v2::loader::std_module_source(&[module.to_owned()]) else {
                continue;
            };
            let Ok(file) = crate::v2::parser::parse_v2_std_file(src) else {
                continue;
            };
            let names = file
                .items
                .into_iter()
                .filter_map(|item| match item {
                    V2Item::Fn(f) if f.is_pub => Some(f.name),
                    _ => None,
                })
                .collect();
            out.insert(module, names);
        }
        out
    });
    match path {
        [std, module] if std == "std" => fns.get(module.as_str()).map_or(&[], Vec::as_slice),
        _ => &[],
    }
}

/// The name `std::<module>::<ty>` gives `value` (a bit number for a bitflags type).
pub(super) fn std_engine_name(module: &'static str, ty: &str, value: i64) -> Option<&'static str> {
    std_engine_types()
        .get(&(module, ty.to_owned()))?
        .iter()
        .find(|(v, _)| *v == value)
        .map(|(_, n)| n.as_str())
}

/// The value `std::<module>::<ty>::<name>` stands for (a bit number for a bitflags type).
pub(crate) fn std_engine_value(module: &'static str, ty: &str, name: &str) -> Option<i64> {
    std_engine_types()
        .get(&(module, ty.to_owned()))?
        .iter()
        .find(|(_, n)| n == name)
        .map(|(v, _)| *v)
}

/// The `std::flags` type of an object's data word, by index.
pub(super) fn data_flags(index: i64) -> Option<&'static str> {
    Some(match index {
        4 => "Height",
        5 => "WallAdjacency",
        8 => "ObjectFlags",
        13 => "WallPlacement",
        40 => "ObjectFlags2",
        42 => "Placement",
        43 => "BuyFlags",
        _ => return None,
    })
}

/// The `std::flags` type of an object or Sim's named flag word.
fn field_flags(field: &str) -> Option<&'static str> {
    Some(match field {
        "allowed_heights" => "Height",
        "wall_adjacency" => "WallAdjacency",
        "flags" => "ObjectFlags",
        "wall_placement" => "WallPlacement",
        "flags2" => "ObjectFlags2",
        "placement" => "Placement",
        "buy_flags" => "BuyFlags",
        "route_side" => "RouteSide",
        _ => return None,
    })
}

impl FileLinter<'_> {
    /// The byte offset of `at` in the source.
    pub(super) fn offset(&self, at: Span) -> Option<usize> {
        let line = *self.line_starts.get(at.line.checked_sub(1)?)?;
        let wide: usize = self.wide.get(&at.line).map_or(0, |strings| {
            strings
                .iter()
                .filter(|(column, _)| *column < at.column)
                .map(|(_, extra)| extra)
                .sum()
        });
        let at = line + at.column.checked_sub(1)? + wide;
        self.source.is_char_boundary(at).then_some(at)
    }

    /// Whether the column of `at` is its byte offset in its line, as the lift reads it.
    pub(super) fn column_is_byte(&self, at: Span) -> bool {
        self.wide
            .get(&at.line)
            .is_none_or(|strings| strings.iter().all(|(column, _)| *column >= at.column))
    }

    /// Queues a finding that stands only if `fixes` (with `import`) build the file to the
    /// same bytes; its suggestion is `suggestion`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn propose(
        &mut self,
        rule_name: &'static str,
        at: Span,
        message: String,
        help: String,
        suggestion: String,
        fixes: Vec<TextEdit>,
        import: Option<String>,
    ) {
        // A rewrite drops what it replaces: a comment there is lost.
        if fixes
            .iter()
            .any(|f| self.source.get(f.start..f.end).is_none_or(has_comment))
        {
            return;
        }
        if self.unbuilt {
            return;
        }
        let severity = rule(rule_name).map_or(Severity::Warning, |r| r.severity);
        let fix = (!fixes.is_empty()).then(|| LintFix {
            edits: fixes.clone(),
            imports: import.iter().cloned().collect(),
            applicability: Applicability::MachineApplicable,
        });
        self.pending.push(Pending {
            diag: LintDiagnostic {
                rule: rule_name,
                severity,
                file: self.file.to_owned(),
                line: at.line,
                column: at.column,
                message,
                help: Some(help),
                suggestion: Some(suggestion),
                note: None,
                fix,
            },
            fixes,
            import,
            stmt: self.stmt,
            body: self.body,
            flows: self.stmt_flows,
            secondary: self.secondary,
        });
    }

    /// `untyped_engine_field` for a cell the static tables do not name (a `std` engine word,
    /// a Sim's new person words, `stack_obj` and handles), or one they name (`known`) on a
    /// root whose scope this file does not resolve: proposed, and kept when the typed spelling
    /// builds the same bytes.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn trial_engine_field(
        &mut self,
        x: &V2Expr,
        parent: Option<&V2Expr>,
        at: Span,
        root: &str,
        kind: Root,
        cell: &str,
        n: i64,
        known: Option<TypedField>,
    ) {
        let tables: &[&[TypedField]] = match kind {
            Root::Object => &[&OBJECT_WORDS, &DEFINITION_WORDS],
            Root::Sim => &[&SIM_WORDS, SIM_GROUP_WORDS, &OBJECT_WORDS],
            Root::Handle => &[
                &HANDLE_WORDS,
                SIM_GROUP_WORDS,
                &OBJECT_WORDS,
                &DEFINITION_WORDS,
            ],
        };
        // `known`: a static table's field, proposed where its scope is not resolved here.
        let Some(field) = known.or_else(|| {
            tables
                .iter()
                .flat_map(|t| t.iter())
                .find(|f| f.cell == cell && f.index == n)
                .copied()
        }) else {
            return;
        };
        // A state of the same name wins over the engine word: on `self`, and on a typed handle
        // (`h: Self`), which names its object's states. Any state of the file counts, a
        // template's too: a template no object of the set builds is not tried, and code the
        // build folds away (`if false`) builds the same bytes either way. `stack_obj` never
        // names a state, so it is left to the trial build.
        if kind != Root::Sim && root != "stack_obj" && self.states.contains_key(field.name) {
            return;
        }
        // An engine enum (`Direction`, `PersonKind`) is lenient (v3.1): it takes and gives raw
        // words as the `i16` cell does, so it stands in for the cell anywhere; the trial build
        // keeps it only where the bytes are the same.
        if self.written.contains(&addr(x)) && !field.writable {
            return;
        }
        if field.object_id {
            let compared = matches!(
                parent,
                Some(V2Expr::Binary {
                    op: V2BinOp::Eq | V2BinOp::Ne,
                    ..
                })
            );
            if !compared && self.assigned != Some(addr(x)) {
                return;
            }
        }
        let V2Expr::Index { span: open, .. } = x else {
            return;
        };
        let (Some(start), Some(open)) = (self.offset(at), self.offset(*open)) else {
            return;
        };
        let Some(end) = group_end(self.source, open) else {
            return;
        };
        // The lift replaces from the column (as a byte offset) to the first `]`: the cell
        // must be that text, on one line.
        let raw = self.source[start..end].to_owned();
        if !self.column_is_byte(at)
            || raw.contains('\n')
            || raw.find(']') != Some(raw.len() - 1)
            || !cell_text_is(&raw, root, cell)
        {
            return;
        }
        let typed = format!("{root}.{}", field.name);
        // A Sim's dot names (`skill.cooking`) are secondary to the typed words.
        self.secondary = field.name.contains('.');
        self.propose(
            UNTYPED_ENGINE_FIELD,
            at,
            format!("`{raw}` is `{typed}`"),
            format!("write `{typed}`; it names the same cell"),
            typed.clone(),
            vec![TextEdit {
                start,
                end,
                replacement: typed,
            }],
            None,
        );
        self.secondary = false;
    }

    /// How this file spells `std::<module>::<ty>`, and the `use` line it needs first:
    /// `None` when another item of the file or another import is named `ty`. The `std::flags`
    /// and `std::engine` types are prelude types every module sees, so they need no `use`
    /// unless a glob of another module may bind the name first.
    pub(super) fn engine_type_scope(
        &self,
        module: &str,
        ty: &str,
    ) -> Option<(String, Option<String>)> {
        // `Height` and `Placement` are reserved: nothing can rebind them.
        if matches!(ty, "Height" | "Placement") {
            return Some((ty.to_owned(), None));
        }
        if self.item_names.contains(ty) {
            return None;
        }
        let mut foreign_glob = false;
        for u in self.uses {
            let std_module =
                u.module_path.len() == 2 && u.module_path[0] == "std" && u.module_path[1] == module;
            for item in &u.items {
                let local = item.alias.as_deref().unwrap_or(&item.name);
                if item.name == "*" {
                    if u.module_path.first().is_none_or(|m| m != "std") {
                        foreign_glob = true;
                    }
                } else if std_module && item.name == ty {
                    return Some((local.to_owned(), None));
                } else if local == ty {
                    return None;
                }
            }
        }
        if foreign_glob {
            return Some((ty.to_owned(), Some(format!("use std::{module}::{ty};"))));
        }
        Some((ty.to_owned(), None))
    }

    /// `untyped_engine_constant`: the literal `lit` where a `std::<module>::<ty>` value
    /// goes, when the type names it.
    fn engine_constant(&mut self, lit: &V2Expr, module: &'static str, ty: &str) {
        self.engine_constant_as(lit, module, ty, "");
    }

    /// [`Self::engine_constant`] for an `i16` place: the value spelled with `cast` after it
    /// (` as i16`).
    fn engine_constant_as(&mut self, lit: &V2Expr, module: &'static str, ty: &str, cast: &str) {
        let V2Expr::Int(at, v) = lit else {
            return;
        };
        let Some(text) = self.offset(*at).and_then(|o| self.source.get(o..)) else {
            return;
        };
        // A literal, not a constant.
        if !text.starts_with(|c: char| c.is_ascii_digit()) {
            return;
        }
        let len = text
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(text.len());
        let raw = text[..len].to_owned();
        let Some(variant) = std_engine_name(module, ty, *v) else {
            return;
        };
        let Some((spelled, import)) = self.engine_type_scope(module, ty) else {
            return;
        };
        let Some(start) = self.offset(*at) else {
            return;
        };
        let typed = format!("{spelled}::{variant}{cast}");
        let what = if module == "flags" {
            format!("bit {v} of `{ty}`")
        } else {
            format!("`{ty}` value {v}")
        };
        let help = match &import {
            Some(line) => format!("write `{typed}` and add `{line}`; it builds the same nodes"),
            None => format!("write `{typed}`; it builds the same nodes"),
        };
        self.propose(
            UNTYPED_ENGINE_CONSTANT,
            *at,
            format!("`{raw}` is {what}, `{typed}`"),
            help,
            typed.clone(),
            vec![TextEdit {
                start,
                end: start + len,
                replacement: typed,
            }],
            import,
        );
    }

    /// `untyped_engine_constant` on `world.interface_mode == N` (or `global[19]`, either
    /// side, `!=` too): `N` as `InterfaceMode::<V> as i16`. The global is an `i16`, so the
    /// enum value is cast back; an ordering (`<`) or a `match` arm is left alone.
    pub(super) fn interface_mode_constant(&mut self, lhs: &V2Expr, rhs: &V2Expr) {
        let is_mode = |e: &V2Expr| {
            matches!(e, V2Expr::Index { base, index, .. }
                if matches!(base.as_ref(), V2Expr::Ident(_, g) if g == "global")
                    && matches!(index.as_ref(), V2Expr::Int(_, 19)))
        };
        if is_mode(lhs) {
            self.engine_constant_as(rhs, "engine", "InterfaceMode", " as i16");
        } else if is_mode(rhs) {
            self.engine_constant_as(lhs, "engine", "InterfaceMode", " as i16");
        }
    }

    /// `untyped_engine_constant` on a typed engine enum word compared with (`==`, `!=`) or
    /// assigned a literal (`self.facing = 4`, `sim.gender_kind == 0`): the literal as the
    /// enum's variant (`Direction::South`, `PersonKind::Male`), which builds the same nodes.
    pub(super) fn engine_enum_constant(&mut self, place: &V2Expr, lit: &V2Expr) {
        let V2Expr::Field { field, .. } = place else {
            return;
        };
        let Some(ty) = ENGINE_ENUM_WORDS
            .iter()
            .find(|(name, _)| name == field)
            .map(|(_, ty)| *ty)
        else {
            return;
        };
        self.engine_constant(lit, "engine", ty);
    }

    /// `untyped_engine_constant` on `sim.route_side == N` (or `person[37]`, either side, `!=`
    /// too): a single-bit mask `1, 2, 4, 8, 16, 32, 64, 128` as `RouteSide::<V>`.
    pub(super) fn route_side_constant(&mut self, lhs: &V2Expr, rhs: &V2Expr) {
        let is_route_side = |e: &V2Expr| self.flag_word_type(e) == Some("RouteSide");
        let lit = if is_route_side(lhs) {
            rhs
        } else if is_route_side(rhs) {
            lhs
        } else {
            return;
        };
        let V2Expr::Int(at, v) = lit else {
            return;
        };
        if *v <= 0 || *v > 128 || (*v & (*v - 1)) != 0 {
            return;
        }
        let Some(text) = self.offset(*at).and_then(|o| self.source.get(o..)) else {
            return;
        };
        if !text.starts_with(|c: char| c.is_ascii_digit()) {
            return;
        }
        let len = text
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(text.len());
        let raw = text[..len].to_owned();
        let bit = i64::from(v.trailing_zeros()) + 1;
        let Some(variant) = std_engine_name("flags", "RouteSide", bit) else {
            return;
        };
        let Some((spelled, import)) = self.engine_type_scope("flags", "RouteSide") else {
            return;
        };
        let Some(start) = self.offset(*at) else {
            return;
        };
        let typed = format!("{spelled}::{variant}");
        let help = match &import {
            Some(line) => format!("write `{typed}` and add `{line}`; it builds the same nodes"),
            None => format!("write `{typed}`; it builds the same nodes"),
        };
        self.propose(
            UNTYPED_ENGINE_CONSTANT,
            *at,
            format!("`{raw}` is `RouteSide` mask {v}, `{typed}`"),
            help,
            typed.clone(),
            vec![TextEdit {
                start,
                end: start + len,
                replacement: typed,
            }],
            import,
        );
    }

    /// The `std::flags` type of the engine word `place` (`global[20]`, an object's or Sim's flag
    /// words by name or number).
    fn flag_word_type(&self, place: &V2Expr) -> Option<&'static str> {
        match place {
            V2Expr::Index { base, index, .. } => {
                let V2Expr::Int(_, n) = index.as_ref() else {
                    return None;
                };
                match base.as_ref() {
                    V2Expr::Ident(_, g) if g == "global" => (*n == 20).then_some("Expansions"),
                    V2Expr::Field {
                        base: root, field, ..
                    } if field == "data" && matches!(root.as_ref(), V2Expr::Ident(..)) => {
                        data_flags(*n)
                    }
                    V2Expr::Field {
                        base: root, field, ..
                    } if field == "person" && matches!(root.as_ref(), V2Expr::Ident(..)) => {
                        (*n == 37).then_some("RouteSide")
                    }
                    _ => None,
                }
            }
            V2Expr::Field {
                base: root, field, ..
            } => {
                let V2Expr::Ident(_, root) = root.as_ref() else {
                    return None;
                };
                // A state of the same name wins over the engine word, and a typed handle's
                // object may have one this file does not show.
                if (root == "self" || root == "me") && self.states.contains_key(field) {
                    return None;
                }
                if !self.engine_flag_root(root) {
                    return None;
                }
                field_flags(field)
            }
            _ => None,
        }
    }

    /// `untyped_engine_constant` on a flag operation: `place.set_bit(N)` / `.clear_bit(N)` /
    /// `.has_bit(N)`.
    pub(super) fn flag_constant(&mut self, place: &V2Expr, bit: &V2Expr) {
        if let Some(ty) = self.flag_word_type(place) {
            self.engine_constant(bit, "flags", ty);
        }
    }

    /// Whether `name` names `std::flags::<ty>` in this file: an import of it (`ObjectFlags`,
    /// `Of`), or `ty` itself from the prelude. Not when a file item or another import takes
    /// the name, nor `ty` itself when a glob of another module may bind it.
    fn std_flag_spelling(&self, ty: &str, name: &str) -> bool {
        if self.item_names.contains(name) {
            return false;
        }
        let std_flags = |u: &crate::v2::ast::UseDecl| u.module_path == ["std", "flags"];
        let mut imported = false;
        // Every `std::flags` type is a prelude type.
        let mut foreign_glob = false;
        for u in self.uses {
            for item in &u.items {
                let local = item.alias.as_deref().unwrap_or(&item.name);
                if item.name == "*" {
                    if u.module_path.first().is_none_or(|m| m != "std") {
                        foreign_glob = true;
                    }
                } else if local == name {
                    if std_flags(u) && item.name == ty {
                        imported = true;
                    } else {
                        return false;
                    }
                }
            }
        }
        // An explicit import wins over a glob; another module's glob may bind `ty` where
        // only a glob or the prelude brings `std`'s.
        imported || (name == ty && !foreign_glob)
    }

    /// `prefer_method_syntax` on a flag operation: `place.set_bit(T::F)` is
    /// `place.set(T::F)`, `.clear_bit(..)` is `.clear(..)`, `.has_bit(..)` is `.contains(..)`.
    ///
    /// Only in an object's body, for a named object flag word (`self.flags`,
    /// `stack_obj.wall_placement`, `o.flags` on a `for o in lot.objects()` handle; not
    /// `self.data[8]`, which lowering types `i16`) or
    /// `world.expansions` (not `global[20]` written out), whose `std::flags` type `T` the
    /// operand names: a raw bit
    /// (`.set_bit(8)`) or another constant has no method form. `op` is the bit method's
    /// spelling, `method` the typed method's.
    pub(super) fn flag_method(&mut self, place: &V2Expr, bit: &V2Expr, op: &str, method: &str) {
        // In an object's body, whose members (and its template's) are known: a template's
        // objects, or a module helper's callers, may declare a state or type of the name.
        let Some(scope) = self.body_scope.as_ref() else {
            return;
        };
        let src = self.source;
        // The receiver as written, where it starts (as a span and as a byte offset), and its
        // `std::flags` type.
        let (at, start, receiver, ty) = match place {
            V2Expr::Field {
                base: root, field, ..
            } => {
                let V2Expr::Ident(at, root) = root.as_ref() else {
                    return;
                };
                // A state of the same name wins over the engine word (`me` is the Sim in a
                // Sim's body), and a typed handle's object may have one this file does not
                // show.
                if (root == "self" || (root == "me" && !self.sim_body))
                    && scope.states.contains(field)
                {
                    return;
                }
                if !self.engine_flag_root(root) {
                    return;
                }
                let Some(ty) = field_flags(field) else {
                    return;
                };
                let Some(start) = self.offset(*at) else {
                    return;
                };
                (*at, start, format!("{root}.{field}"), ty)
            }
            // `world.expansions`, which the parser reads as `global[20]` with the span of
            // its dot. A `global[20]` written out has no `world.` before its span.
            V2Expr::Index { span, base, index }
                if matches!(base.as_ref(), V2Expr::Ident(_, g) if g == "global")
                    && matches!(index.as_ref(), V2Expr::Int(_, 20)) =>
            {
                let receiver = "world.expansions";
                let Some(dot) = self.offset(*span) else {
                    return;
                };
                let Some(start) = dot.checked_sub("world".len()) else {
                    return;
                };
                if src.get(start..start + receiver.len()) != Some(receiver)
                    || src[..start]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    return;
                }
                // The finding points at `world`, as at any receiver's start.
                let at = Span {
                    line: span.line,
                    column: span.column.saturating_sub("world".len()),
                };
                (at, start, receiver.to_owned(), "Expansions")
            }
            _ => return,
        };
        // The lift places a fix by its column as a byte offset: after a string with
        // multi-byte characters on the line, the two differ.
        if !self.column_is_byte(at) {
            return;
        }
        let V2Expr::Path(bit_at, segs) = bit else {
            return;
        };
        let [ty_name, _] = segs.as_slice() else {
            return;
        };
        if !self.std_flag_spelling(ty, ty_name) || scope.types.contains(ty_name) {
            return;
        }
        let Some(bit_start) = self.offset(*bit_at) else {
            return;
        };
        let path = segs.join("::");
        let word_ends = |at: usize| {
            src[at..]
                .chars()
                .next()
                .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
        };
        // The receiver, `.op(`, the operand, and `)`, as written, with nothing else.
        let receiver_end = start + receiver.len();
        let path_end = bit_start + path.len();
        if bit_start < receiver_end
            || src.get(start..receiver_end) != Some(receiver.as_str())
            || src.get(bit_start..path_end) != Some(path.as_str())
            || !word_ends(receiver_end)
            || !word_ends(path_end)
        {
            return;
        }
        let Some(after_dot) = src[receiver_end..bit_start].trim_start().strip_prefix('.') else {
            return;
        };
        let Some(after_op) = after_dot.trim_start().strip_prefix(op) else {
            return;
        };
        let Some(after_lparen) = after_op.trim_start().strip_prefix('(') else {
            return;
        };
        if !after_lparen.trim().is_empty() {
            return;
        }
        let tail = &src[path_end..];
        let ws_len = tail.len() - tail.trim_start().len();
        if !tail[ws_len..].starts_with(')') {
            return;
        }
        let end = path_end + ws_len + 1;
        let text = format!("{receiver}.{method}({path})");
        // Drop redundant outer parens in `!(x.has_bit(F))` -> `!x.contains(F)`.
        let (edit_start, edit_end) = if method == "contains"
            && start >= 2
            && src.as_bytes()[start - 1] == b'('
            && src.as_bytes()[start - 2] == b'!'
            && src.as_bytes().get(end) == Some(&b')')
        {
            (start - 1, end + 1)
        } else {
            (start, end)
        };
        self.secondary = true;
        self.propose(
            PREFER_METHOD_SYNTAX,
            at,
            format!("`.{op}(...)` on a typed flag word has a method form"),
            format!("write `{text}`; it builds the same nodes"),
            text.clone(),
            vec![TextEdit {
                start: edit_start,
                end: edit_end,
                replacement: text,
            }],
            None,
        );
        self.secondary = false;
    }

    /// `untyped_engine_constant` on a builtin's arguments: the `category:` of the budget
    /// calls, and `refresh`'s target and mode.
    pub(super) fn call_constants(&mut self, x: &V2Expr) {
        let (name, args, method) = match x {
            V2Expr::Call { callee, args, .. } => match callee.as_ref() {
                V2Expr::Ident(_, name) if !self.user_fn(name) => (name.as_str(), args, false),
                _ => return,
            },
            V2Expr::MethodCall { method, args, .. } => (method.as_str(), args, true),
            _ => return,
        };
        match name {
            "can_afford" | "debit_funds" | "credit_funds" if !method || name != "can_afford" => {
                if let Some(a) = args.get(1) {
                    self.engine_constant(&a.value, "engine", "BudgetCategory");
                }
            }
            "generic_call" if !method => {
                if let Some(a) = args.first() {
                    self.engine_constant(&a.value, "engine", "GenericRoutine");
                }
            }
            "refresh" if method => {
                if let Some(a) = args.first() {
                    self.engine_constant(&a.value, "engine", "RefreshMode");
                }
            }
            "refresh" => {
                if let Some(a) = args.first() {
                    self.engine_constant(&a.value, "engine", "RefreshTarget");
                }
                if let Some(a) = args.get(1) {
                    self.engine_constant(&a.value, "engine", "RefreshMode");
                }
            }
            _ => {}
        }
    }
}
