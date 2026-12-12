//! Engine names and constants: std engine names, data and field flags, engine fields, constants and flag methods.

pub use super::*;

/// The `pub fn`s `use <path>::*;` brings in when `path` is a built-in `std::<module>` (the
/// loader's embedded `std` sources: `std::math::min`, `std::motives::restore_motive_loop`,
/// `std::budget::try_charge`, ...); empty for any other path.
pub(super) fn std_glob_fns(path: &[String]) -> &'static [String] {
    static FNS: std::sync::OnceLock<BTreeMap<&'static str, Vec<String>>> =
        std::sync::OnceLock::new();
    let fns = FNS.get_or_init(|| {
        let mut out = BTreeMap::new();
        for module in sims_antics::v2::loader::STD_MODULES {
            let Some(src) = sims_antics::v2::loader::std_module_source(&[module.to_owned()]) else {
                continue;
            };
            let Ok(file) = sims_antics::v2::parser::parse_v2_std_file(src) else {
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

/// Object data word 53, `closed_directions` (`std::flags::ClosedDirections`).
pub(super) const CLOSED_DIRECTIONS_WORD: i64 = 53;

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
        CLOSED_DIRECTIONS_WORD => "ClosedDirections",
        _ => return None,
    })
}

/// The `std::flags` types whose words hold one direction's bit at a time, relative to an
/// object's facing (`sim.route_side`, `self.closed_directions`): a one-bit mask compared
/// with, assigned to or matched against one is a flag ([`FileLinter::direction_mask_constant`]).
const DIRECTION_FLAGS: &[&str] = &["RouteSide", "ClosedDirections"];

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
        "effect_flags" => "PersonEffects",
        "closed_directions" => "ClosedDirections",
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
        self.queue(rule_name, at, message, help, suggestion, fixes, import);
    }

    /// [`Self::propose`] for a rewrite that writes again every comment it replaces, in order
    /// (an `if` chain's bodies as a `match`'s arms, v3.3 Wave 8D): refused only where one
    /// would be lost.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn propose_keeping_comments(
        &mut self,
        rule_name: &'static str,
        at: Span,
        message: String,
        help: String,
        suggestion: String,
        fixes: Vec<TextEdit>,
        import: Option<String>,
    ) {
        if fixes.iter().any(|f| {
            self.source
                .get(f.start..f.end)
                .is_none_or(|old| comments(old) != comments(&f.replacement))
        }) {
            return;
        }
        self.queue(rule_name, at, message, help, suggestion, fixes, import);
    }

    /// Queues the finding [`Self::propose`] checked.
    #[allow(clippy::too_many_arguments)]
    fn queue(
        &mut self,
        rule_name: &'static str,
        at: Span,
        message: String,
        help: String,
        suggestion: String,
        fixes: Vec<TextEdit>,
        import: Option<String>,
    ) {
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
            // The new import outranks the glob for the whole file, so a name the file
            // already spells may be the glob's and would change meaning.
            if mentions_word(self.source, ty) {
                return None;
            }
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
        let Some(variant) = proposed_engine_name(module, ty, *v) else {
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

    /// `untyped_engine_constant` on a typed engine enum world word compared with a literal
    /// (`world.interface_mode == 2`, `global[19]`, `world.time_of_day != 2`; either side):
    /// the literal as its enum's variant (`InterfaceMode::Buy`, `TimeOfDay::Night`), which
    /// builds the same nodes. An ordering (`world.time_of_day > 1`) is left alone.
    pub(super) fn world_enum_constant(&mut self, lhs: &V2Expr, rhs: &V2Expr) {
        let world_enum = |e: &V2Expr| match e {
            V2Expr::Index { base, index, .. } if matches!(base.as_ref(), V2Expr::Ident(_, g) if g == "global") =>
            {
                let V2Expr::Int(_, n) = index.as_ref() else {
                    return None;
                };
                global_enum(*n)
            }
            _ => None,
        };
        if let Some(ty) = world_enum(lhs) {
            self.engine_constant(rhs, "engine", ty);
        } else if let Some(ty) = world_enum(rhs) {
            self.engine_constant(lhs, "engine", ty);
        }
    }

    /// `untyped_engine_constant` on a typed engine enum word compared with (`==`, `!=`) or
    /// assigned a literal (`self.facing = 4`, `sim.gender_kind == 0`): the literal as the
    /// enum's variant (`Direction::South`, `PersonKind::Male`), which builds the same nodes.
    pub(super) fn engine_enum_constant(&mut self, place: &V2Expr, lit: &V2Expr) {
        let Some(ty) = self.enum_word_type(place) else {
            return;
        };
        self.engine_constant(lit, "engine", ty);
    }

    /// The `std::engine` enum of the typed engine word `place` names (`sim.posture`,
    /// `self.pace`), as [`Self::flag_word_type`] reads a flag word: not on a state of the
    /// same name, nor on a handle the body binds itself (`x: Board` may have a `pace` of
    /// its own).
    fn enum_word_type(&self, place: &V2Expr) -> Option<&'static str> {
        let V2Expr::Field {
            base: root, field, ..
        } = place
        else {
            return None;
        };
        let V2Expr::Ident(_, root) = root.as_ref() else {
            return None;
        };
        if (root == "self" || root == "me") && self.states.contains_key(field) {
            return None;
        }
        if !self.engine_flag_root(root) {
            return None;
        }
        ENGINE_ENUM_WORDS
            .iter()
            .find(|(name, _)| name == field)
            .map(|(_, ty)| *ty)
    }

    /// `untyped_engine_constant` on a direction flags word ([`DIRECTION_FLAGS`]:
    /// `sim.route_side`, `self.closed_directions`, by name or number) compared with (`==`,
    /// `!=`, either side) or assigned a literal: a one-bit mask `1, 2, 4, .., 128` as the flag
    /// it holds (`16` is `RouteSide::Back`, bit 5), which builds the same nodes.
    pub(super) fn direction_mask_constant(&mut self, lhs: &V2Expr, rhs: &V2Expr) {
        let direction = |e: &V2Expr| {
            self.flag_word_type(e)
                .filter(|ty| DIRECTION_FLAGS.contains(ty))
        };
        if let Some(ty) = direction(lhs) {
            self.mask_constant(rhs, ty);
        } else if let Some(ty) = direction(rhs) {
            self.mask_constant(lhs, ty);
        }
    }

    /// `untyped_engine_constant` on the integer patterns of a `match` on a typed engine
    /// word: on an enum word (`match sim.posture`, `match world.time_of_day`) each value as
    /// its variant (`1 =>` is `Posture::Sitting =>`); on a direction flags word
    /// ([`DIRECTION_FLAGS`], `match sim.route_side`) each one-bit mask as its flag (`16 =>` is
    /// `RouteSide::Back =>`). A pattern lowering matches by the same value builds the same
    /// nodes.
    pub(super) fn engine_match_constants(&mut self, scrutinee: &V2Expr, pats: &[&MatchPattern]) {
        let enum_ty = match scrutinee {
            V2Expr::Field { .. } => self.enum_word_type(scrutinee),
            V2Expr::Index { base, index, .. } if matches!(base.as_ref(), V2Expr::Ident(_, g) if g == "global") => {
                match index.as_ref() {
                    V2Expr::Int(_, n) => global_enum(*n),
                    _ => None,
                }
            }
            _ => None,
        };
        let flags_ty = self
            .flag_word_type(scrutinee)
            .filter(|ty| DIRECTION_FLAGS.contains(ty));
        if enum_ty.is_none() && flags_ty.is_none() {
            return;
        }
        fn ints(p: &MatchPattern, out: &mut Vec<(Span, i16)>) {
            match p {
                MatchPattern::Int(at, v) => out.push((*at, *v)),
                MatchPattern::Or(_, alts) => alts.iter().for_each(|a| ints(a, out)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for p in pats {
            ints(p, &mut found);
        }
        for (at, v) in found {
            let lit = V2Expr::Int(at, i64::from(v));
            if let Some(ty) = enum_ty {
                self.engine_constant(&lit, "engine", ty);
            } else if let Some(ty) = flags_ty {
                self.mask_constant(&lit, ty);
            }
        }
    }

    /// `untyped_engine_constant` on the literal `lit` where a value of the direction flags
    /// type `ty` goes: a one-bit mask as its flag.
    fn mask_constant(&mut self, lit: &V2Expr, ty: &str) {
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
        let Some(variant) = proposed_engine_name("flags", ty, bit) else {
            return;
        };
        let Some((spelled, import)) = self.engine_type_scope("flags", ty) else {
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
            format!("`{raw}` is `{ty}` mask {v}, `{typed}`"),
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
                    } if field == "person" && matches!(root.as_ref(), V2Expr::Ident(..)) => match n
                    {
                        37 => Some("RouteSide"),
                        74 => Some("PersonEffects"),
                        _ => None,
                    },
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
        let std_flags = |u: &sims_antics::v2::ast::UseDecl| u.module_path == ["std", "flags"];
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

/// Whether `source` spells `word` as a whole identifier anywhere.
fn mentions_word(source: &str, word: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    source.match_indices(word).any(|(at, _)| {
        !source[..at].ends_with(ident) && !source[at + word.len()..].starts_with(ident)
    })
}
