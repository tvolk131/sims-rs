//! Declaration rules: unused externs and consts, untyped engine fields, `me` fields, raw syntax, const scopes, shadowing and duplicate std globals.

use super::*;

impl FileLinter<'_> {
    /// `unused_decl` on an `extern bcon` entry nothing reads. An entry is read by name (a
    /// path or member read in the file set, through any table name, since a `use` may
    /// rename the table; or a word of `raw` code) or by number (a `raw` `bcon[N]` or
    /// `const[N]` at its address, which lifted files declare a name for; or at an index
    /// that is not a literal). Each entry stands alone: unlike a private table's, it is the
    /// library's, so another tree reading the library's constant by index does not read
    /// this name.
    pub(super) fn unused_extern_bcon(&mut self, b: &sims_antics::v2::ast::ExternBconDecl) {
        if self.symbols.raw_bcon_dynamic {
            return;
        }
        for e in &b.entries {
            let read = e.name.starts_with('_')
                || self.symbols.field_names.contains(&e.name)
                || self.symbols.raw_words.contains(&e.name)
                || self
                    .symbols
                    .bcon_paths
                    .iter()
                    .any(|(_, _, entry)| *entry == e.name)
                || self
                    .symbols
                    .raw_bcon_numbers
                    .contains(&i64::from(e.address));
            if !read {
                self.emit(
                    UNUSED_DECL,
                    e.span,
                    format!(
                        "`#[bcon] extern mod` entry `{}` of `{}` is never read",
                        e.name, b.name
                    ),
                    Some("remove it".to_owned()),
                    None,
                    None,
                );
            }
        }
    }

    /// `dead_code`: a private `#[bhav] fn` of an object that nothing in the file set runs:
    /// no call or other mention of its name besides its declaration (`self.name()`, a
    /// `guard = name`, a variant's `init: name`, a `raw` call), no string literal naming its
    /// label (a by-name run, `RunTreeByName`, finds it exactly or ignoring ASCII case), no
    /// `raw` word naming its ID, and no `#[interaction]`, `#[functional]` or `#[callback]`
    /// entry. A `pub fn` is run from outside the file, so it is never dead. Only an object
    /// that declares a `pub fn` is checked: in one that declares none (written before
    /// visibility), any tree may be an entry point. No fix: removing a tree changes the built
    /// file.
    pub(super) fn dead_tree(&mut self, t: &sims_antics::v2::ast::TreeMemberDecl) {
        if t.is_pub || !t.interactions.is_empty() || !t.callbacks.is_empty() {
            return;
        }
        let name = t.ident.as_str();
        // A string literal (as the lexer reads it: not in a comment) naming the label,
        // ignoring ASCII case, other than a `label = "..."` attribute value (the tree's own,
        // or a resource's: neither runs it). A file that does not lex counts as naming it.
        let quoted_label = |label: &str| {
            use sims_antics::v2::lexer::TokenKind;
            let Ok(tokens) = sims_antics::v2::lexer::tokenize(self.source) else {
                return true;
            };
            tokens.iter().enumerate().any(|(at, tok)| {
                let TokenKind::Str(s) = &tok.kind else {
                    return false;
                };
                let attribute = at >= 2
                    && matches!(tokens[at - 1].kind, TokenKind::Assign)
                    && matches!(&tokens[at - 2].kind, TokenKind::Ident(k) if k == "label");
                s.eq_ignore_ascii_case(label) && !attribute
            })
        };
        // A `raw` word naming the tree's ID, in any integer spelling (`4200`, `0x1068`).
        let raw_id = |id: u16| {
            self.symbols.raw_words.iter().any(|w| {
                let w = w.replace('_', "");
                let n = match w.strip_prefix("0x").or_else(|| w.strip_prefix("0X")) {
                    Some(hex) => i64::from_str_radix(hex, 16).ok(),
                    None => w.parse::<i64>().ok(),
                };
                n == Some(i64::from(id))
            })
        };
        let used = name.starts_with('_')
            || self.symbols.field_names.contains(name)
            || self.symbols.raw_words.contains(name)
            || self.symbols.const_uses.get(name).is_some_and(|&n| n > 1)
            || self.symbols.indexed_const_uses.contains_key(name)
            || t.pinned_id.is_some_and(raw_id)
            || quoted_label(&t.label);
        if !used {
            self.emit(
                DEAD_CODE,
                t.span,
                format!(
                    "`#[bhav] fn {name}` is never run: nothing in the file calls it, and it is not `pub`"
                ),
                Some(
                    "declare it `pub fn` if another object runs it by name, or remove it"
                        .to_owned(),
                ),
                None,
                None,
            );
        }
    }

    pub(super) fn unused_const(&mut self, c: &sims_antics::v2::ast::ConstDecl) {
        if self.const_used(&c.name, false) {
            return;
        }
        let fix = self.const_line_removal(c.span);
        self.emit_with_fix(
            UNUSED_DECL,
            c.span,
            format!("constant `{}` is never used", c.name),
            Some("remove it".to_owned()),
            None,
            None,
            fix,
        );
    }

    /// The fix deleting the plain `const NAME = value;` declared at `at`: a line of its own,
    /// with no attribute, doc or comment (a trailing one too) on the line above it. A constant
    /// like that is a number only (no BCON entry, no resource), so nothing in the built file
    /// changes. A blank line it leaves doubled, or right inside a `{`, goes too.
    fn const_line_removal(&self, at: Span) -> Option<LintFix> {
        let start = self.offset(at)?;
        let line_start = self.source[..start].rfind('\n').map_or(0, |n| n + 1);
        let line_end = self.source[start..]
            .find('\n')
            .map_or(self.source.len(), |n| start + n);
        let decl = self.source[start..line_end].trim_end();
        if !self.source[line_start..start].trim().is_empty()
            || !decl.starts_with("const ")
            || !decl.ends_with(';')
            || decl.matches(';').count() != 1
            || decl.contains("//")
            || decl.contains("/*")
            || decl.contains('"')
        {
            return None;
        }
        // The line right above, and the last one above with text (an attribute applies
        // across blank lines).
        let before = self.source[..line_start]
            .strip_suffix('\n')
            .unwrap_or("")
            .trim_end_matches('\r');
        let prev_line = before.rsplit('\n').next().unwrap_or("").trim();
        let prev_text = before.trim_end().rsplit('\n').next().unwrap_or("").trim();
        // A comment anywhere on the line above (a trailing `// ..` too) may be about this one.
        if prev_text.starts_with("#[") || prev_line.contains("//") || prev_line.contains("*/") {
            return None;
        }
        let mut end = (line_end + 1).min(self.source.len());
        let next_line = self.source[end..].split('\n').next().unwrap_or("x");
        let prev_open = line_start == 0 || prev_line.is_empty() || prev_line.ends_with('{');
        let mut start = line_start;
        if prev_open && next_line.trim().is_empty() && end < self.source.len() {
            end = (end + next_line.len() + 1).min(self.source.len());
        } else if prev_line.is_empty() && line_start > 0 && next_line.trim_start().starts_with('}')
        {
            // A blank line right above the block's `}` goes too.
            start = before.rfind('\n').map_or(0, |n| n + 1);
            if !self.source[start..line_start].trim().is_empty() {
                start = line_start;
            }
        }
        Some(LintFix {
            edits: vec![TextEdit {
                start,
                end,
                replacement: String::new(),
            }],
            imports: Vec::new(),
            applicability: Applicability::MachineApplicable,
        })
    }

    /// Whether the constant `name` may be used: a `_` name, a name written anywhere in the
    /// file set other than as a `const` name (a `guid:`, an index, a BCON value, an
    /// attribute), or one a `raw` block names (lowering declares it for the block as an
    /// `.air` constant). A `raw` block that writes the value as a number does not use it.
    /// `allow_indexed` is true for block `const`s (which may bind `local`/`temp`/etc. and appear
    /// as `bank[0]`), and false for scalar file/object `const`s (which cannot be indexed, so
    /// `DIALOG[0]` on a `#[strings]` table does not mark an outer `const DIALOG = 5;` as used).
    fn const_used(&self, name: &str, allow_indexed: bool) -> bool {
        name.starts_with('_')
            || self.symbols.const_uses.get(name).is_some_and(|&n| n > 0)
            || (allow_indexed
                && self
                    .symbols
                    .indexed_const_uses
                    .get(name)
                    .is_some_and(|&n| n > 0))
            || self.symbols.raw_words.contains(name)
    }

    /// `untyped_engine_field`: `x` is an engine cell by number that has a typed name.
    pub(super) fn untyped_engine_field(&mut self, x: &V2Expr, parent: Option<&V2Expr>) {
        let V2Expr::Index {
            base,
            index,
            span: open,
        } = x
        else {
            return;
        };
        let V2Expr::Int(n_at, n) = index.as_ref() else {
            return;
        };
        // A literal, not a constant (a `const` parameter may stand for several cells).
        if !self
            .text_at(*n_at)
            .starts_with(|c: char| c.is_ascii_digit())
        {
            return;
        }
        let n = *n;
        // The finding, its typed name, and the root and cell of a `root.cell[N]` (`None` for
        // `global[N]`).
        let (at, typed, field, cell) = match base.as_ref() {
            // `world.hour` parses to `global[0]` too: only the spelled-out form counts.
            V2Expr::Ident(at, name)
                if name == "global" && self.text_at(*at).starts_with("global") =>
            {
                let Some((name, _)) = sims_antics::v2::parser::WORLD_GLOBALS
                    .iter()
                    .find(|(_, i)| i64::from(*i) == n)
                else {
                    return;
                };
                let field = TypedField {
                    cell: "",
                    index: n,
                    name,
                    writable: true,
                    object_id: false,
                };
                (*at, format!("world.{name}"), field, None)
            }
            V2Expr::Field {
                base: root, field, ..
            } => {
                let V2Expr::Ident(at, root) = root.as_ref() else {
                    return;
                };
                let kind = if self.bound.contains(root) || root == "stack_obj" {
                    Root::Handle
                } else if root == "self" {
                    // `self` is never a binding (v2.4): it is always the running object.
                    Root::Object
                } else if self.sims.iter().any(|s| s == root) {
                    Root::Sim
                } else {
                    return;
                };
                let table = match kind {
                    Root::Object => SELF_FIELDS,
                    Root::Sim => SIM_FIELDS,
                    Root::Handle => &[],
                };
                let Some(&typed) = table
                    .iter()
                    .find(|f| f.cell == field.as_str() && f.index == n)
                else {
                    self.trial_engine_field(x, parent, *at, root, kind, field, n, None);
                    return;
                };
                // A state of the same name wins over the engine word (`self.graphic` with a
                // `state graphic` is the state): the object's own and its template's. When
                // the template is in another file its states are unknown here, and so is a
                // BCON table `me` it may declare (whose entry `me.<name>` would read): the
                // name is only proposed, and kept when it builds the same bytes.
                let unresolved = match kind {
                    Root::Object => match self.body_scope.as_ref() {
                        Some(scope) if scope.states.contains(typed.name) => return,
                        Some(_) => false,
                        None => true,
                    },
                    Root::Sim => root == "me" && self.foreign_template,
                    Root::Handle => false,
                };
                if unresolved {
                    self.trial_engine_field(x, parent, *at, root, kind, field, n, Some(typed));
                    return;
                }
                (
                    *at,
                    format!("{root}.{}", typed.name),
                    typed,
                    Some((root, field)),
                )
            }
            _ => return,
        };
        if self.written.contains(&addr(x)) && !field.writable {
            return;
        }
        // An `ObjectId` field stands in for the `i16` cell only where the two types behave
        // alike: compared for (in)equality, or assigned as a whole.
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
        // The suggestion replaces the text from the finding's column to the first `]`: that
        // must be the whole cell as written (`global[20]`, `self.data [13]`), on one line, not
        // `(global)[20]` or a cell with a `]` in a comment.
        let (Some(start), Some(open)) = (self.offset(at), self.offset(*open)) else {
            return;
        };
        let Some(end) = group_end(self.source, open) else {
            return;
        };
        let raw = self.source[start..end].to_owned();
        let shaped = match cell {
            Some((root, cell)) => cell_text_is(&raw, root, cell),
            None => raw
                .strip_prefix("global")
                .is_some_and(|rest| rest.trim_start_matches([' ', '\t', '\r']).starts_with('[')),
        };
        // Between the brackets only the number itself, maybe in parentheses: no comment,
        // no other `]`.
        let literal = raw
            .rfind('[')
            .and_then(|i| raw[i + 1..].strip_suffix(']'))
            .is_some_and(|n| {
                let mut n = n.trim_matches([' ', '\t', '\r']);
                while let Some(inner) = n.strip_prefix('(').and_then(|n| n.strip_suffix(')')) {
                    n = inner.trim_matches([' ', '\t', '\r']);
                }
                !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            });
        // `global[20]flag_set ..` would read `world.expansionsflag_set ..`.
        let glued = self.source[end..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
        if !self.column_is_byte(at)
            || raw.contains('\n')
            || raw.find(']') != Some(raw.len() - 1)
            || !shaped
            || !literal
            || glued
        {
            return;
        }
        let fix = LintFix {
            edits: vec![TextEdit {
                start,
                end,
                replacement: typed.clone(),
            }],
            imports: Vec::new(),
            applicability: Applicability::MachineApplicable,
        };
        self.emit_with_fix(
            UNTYPED_ENGINE_FIELD,
            at,
            format!("`{raw}` is `{typed}`"),
            Some(format!("write `{typed}`; it names the same cell")),
            Some(typed),
            None,
            Some(fix),
        );
    }

    /// `object_tree_me_field`: `me.<field>` where `me` is the object running its own tree.
    pub(super) fn object_tree_me_field(&mut self, x: &V2Expr, parent: Option<&V2Expr>) {
        if !self.object_me {
            return;
        }
        let V2Expr::Field { base, field, .. } = x else {
            return;
        };
        let V2Expr::Ident(at, name) = base.as_ref() else {
            return;
        };
        if name != "me" || self.bound.contains("me") {
            return;
        }
        // `me.attr[N]`, `me.data[N]` and the like index the object's own cells.
        if matches!(
            field.as_str(),
            "attr" | "data" | "person" | "motive" | "slot" | "sprite_flags"
        ) && matches!(parent, Some(V2Expr::Index { base, .. }) if addr(base.as_ref()) == addr(x))
        {
            return;
        }
        let help = if SIM_FIELDS.iter().any(|f| f.name == field.as_str())
            || matches!(field.as_str(), "motive" | "skill")
        {
            format!(
                "`me` is the object in its own tree, not a Sim: give the tree a Sim parameter (`fn t(sim: Sim)`) and write `sim.{field}`, or mark it `context = inherit` if a Sim calls it"
            )
        } else {
            format!(
                "`me` is the object in its own tree and has no fields: write `self.{field}`, or index a cell (`me.data[N]`)"
            )
        };
        self.emit(
            OBJECT_TREE_ME_FIELD,
            *at,
            format!("`me.{field}` in an object's own tree"),
            Some(help),
            None,
            None,
        );
    }

    /// `raw_syntax` for the body's `raw` blocks (in order), which share one `.air` tree.
    ///
    /// A block is parsed the way lowering validates it, after the constants lowering would
    /// declare for it. The rule must not report code `check` accepts, so a block that fails
    /// is parsed again before anything is reported:
    /// - with no tree-wide `.air` locals (one may sit in discarded code), and every other
    ///   name it uses declared as a constant (a `use` may bring it in from another module),
    ///   once as a number and once as a `bcon[..]` operand;
    /// - when other raw blocks share the tree, with all of them, in order: one block may
    ///   finish another's statement.
    ///
    /// Only an error that stays in the block in every reading is reported, and only for a
    /// block whose brackets balance.
    pub(super) fn raw_syntax_body(&mut self) {
        let blocks = std::mem::take(&mut self.raw_blocks);
        let mut lenient: Vec<String> = Vec::with_capacity(blocks.len());
        let mut failed: Vec<(usize, sims_antics::error::Error, usize)> = Vec::new();
        for (k, (_, code)) in blocks.iter().enumerate() {
            let (prelude, _) = self.raw_prelude(code, true);
            let strict = raw_parse(&prelude, code);
            let (known, names) = self.raw_prelude(code, false);
            let guesses = raw_guesses(code, &names);
            let as_int = format!("{known}{}", guesses.replace("= GUESS;", "= 1;"));
            let as_bcon = format!("{known}{}", guesses.replace("= GUESS;", "= bcon[0];"));
            let fails = strict.is_err()
                && raw_parse(&as_int, code).is_err()
                && raw_parse(&as_bcon, code).is_err();
            lenient.push(as_int);
            if let (true, Err((e, first))) = (fails, strict)
                && raw_balanced(code)
            {
                failed.push((k, e, first));
            }
        }
        if failed.is_empty() {
            return;
        }
        // All blocks in order, under the union of their lenient preludes (a name one block
        // declares itself is left to it).
        let together = (blocks.len() > 1).then(|| {
            let own: BTreeSet<String> = blocks
                .iter()
                .flat_map(|(_, code)| raw_own_consts(code))
                .collect();
            let mut seen = BTreeSet::new();
            let mut prelude = String::new();
            for line in lenient.iter().flat_map(|p| p.lines()) {
                let name = line
                    .strip_prefix("const ")
                    .and_then(|l| l.split(" = ").next())
                    .unwrap_or("");
                if !own.contains(name) && seen.insert(name.to_owned()) {
                    prelude.push_str(line);
                    prelude.push('\n');
                }
            }
            let mut code = String::new();
            let mut starts = Vec::with_capacity(blocks.len());
            for (_, c) in &blocks {
                starts.push(code.lines().count());
                code.push_str(c);
                code.push('\n');
            }
            let code = sims_antics::v2::ast::RawCode::from(code);
            (raw_parse(&prelude, &code), starts)
        });
        for (k, e, first) in failed {
            match &together {
                None => {}
                Some((Ok(()), _)) => continue,
                Some((Err((te, tfirst)), starts)) => {
                    // The shared reading fails too: report only an error inside this block.
                    let Some(line) = te.span.and_then(|s| s.line.checked_sub(*tfirst)) else {
                        continue;
                    };
                    let end = starts.get(k + 1).copied().unwrap_or(usize::MAX);
                    if line < starts[k] || line >= end || te.message.contains("duplicate") {
                        continue;
                    }
                }
            }
            let (span, code) = &blocks[k];
            let pos = e.span.and_then(|s| {
                let line = s.line.checked_sub(first)?;
                let starts: Vec<usize> = std::iter::once(0)
                    .chain(code.match_indices('\n').map(|(i, _)| i + 1))
                    .collect();
                let start = *starts.get(line)?;
                Some((start + s.column.saturating_sub(1)).min(code.len()))
            });
            let at = pos.map_or(*span, |pos| self.raw_span(*span, pos));
            self.emit(
                RAW_SYNTAX,
                at,
                format!("invalid `.air` in `raw {{ }}`: {}", e.message),
                Some("`check` rejects the file until the `.air` parses".to_owned()),
                None,
                None,
            );
        }
    }

    /// The `const` lines lowering puts before a `raw` block's code, and their names: each
    /// constant of the object or file (`NAME`, `TABLE.entry`) the code names and does not
    /// declare itself, less (with `locals`) the `.air` locals the tree's raw blocks declare.
    fn raw_prelude(
        &self,
        code: &sims_antics::v2::ast::RawCode,
        locals: bool,
    ) -> (String, BTreeSet<String>) {
        let mut prelude = String::new();
        let mut declared = BTreeSet::new();
        let Ok(tokens) = code.tokens() else {
            return (prelude, declared);
        };
        use sims_antics::lexer::TokenKind as K;
        let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
        let own = raw_own_consts(code);
        for (i, t) in tokens.iter().enumerate() {
            let K::Ident(word) = &t.kind else {
                continue;
            };
            if (i > 0 && tokens[i - 1].kind == K::Dot)
                || sims_antics::parser::is_reserved_ident(word)
                || (locals && self.raw_declared.contains(word))
            {
                continue;
            }
            let dotted = match (kind(i + 1), kind(i + 2)) {
                (Some(K::Dot), Some(K::Ident(entry))) => Some(format!("{word}.{entry}")),
                _ => None,
            };
            let found = match dotted {
                Some(d) if own.contains(&d) => continue,
                Some(d) if self.air_consts.contains_key(&d) => self.air_consts.get_key_value(&d),
                _ if own.contains(word) => continue,
                _ => self.air_consts.get_key_value(word),
            };
            let Some((name, value)) = found else {
                continue;
            };
            if declared.insert(name.clone()) {
                prelude.push_str(&format!("const {name} = {value};\n"));
            }
        }
        (prelude, declared)
    }

    /// `shadowed_const`, and `unused_decl` for block `const` bindings (which parsing
    /// substitutes away, so they are found in the tokens).
    pub(super) fn const_scopes(&mut self, file: &V2File, tokens: &[sims_antics::v2::lexer::Token]) {
        let member_consts = |members: &[ObjectMember]| -> Vec<(String, Span)> {
            members
                .iter()
                .filter_map(|m| match m {
                    ObjectMember::Const(c) => Some((c.name.clone(), c.span)),
                    ObjectMember::Strings(s) => Some((s.name.clone(), s.span)),
                    ObjectMember::Param(p) => Some((p.name.clone(), p.span)),
                    ObjectMember::ParamAssign(pa) => Some((pa.name.clone(), pa.span)),
                    ObjectMember::Sound(s) => Some((s.name.clone(), s.span)),
                    ObjectMember::Slot(s) => Some((s.name.clone(), s.span)),
                    _ => None,
                })
                .collect()
        };
        let mut top: BTreeMap<String, Span> = BTreeMap::new();
        let mut template_consts: BTreeMap<String, Vec<(String, Span)>> = BTreeMap::new();
        for item in &file.items {
            if let V2Item::Template(t) = item {
                template_consts.insert(t.name.clone(), member_consts(&t.members));
            }
        }
        enum OuterConst {
            Local(Span),
            Template(String),
        }
        struct ConstScope {
            at: Span,
            own: Vec<(String, Span)>,
            visible: Vec<(String, OuterConst)>,
        }
        // Each object, template and helper by where it starts, with its own and visible
        // (including same-file and unambiguous cross-file inherited template) member constants.
        let mut scopes: Vec<ConstScope> = Vec::new();
        // The `const` keywords of v3 catalog consts (`impl Object for X { const GUID: u32 =
        // ..; }`, a trait's `const CATEGORY: Category = ..;`): object metadata, not block
        // constants.
        let mut catalog: BTreeSet<(usize, usize)> = BTreeSet::new();
        for item in &file.items {
            let members = match item {
                V2Item::Object(o) => &o.members,
                V2Item::Template(t) => &t.members,
                _ => continue,
            };
            for m in members {
                if let ObjectMember::Meta(meta) = m {
                    catalog.insert((meta.span.line, meta.span.column));
                }
            }
        }
        for item in &file.items {
            match item {
                V2Item::Const(c) => {
                    top.insert(c.name.clone(), c.span);
                }
                V2Item::Object(o) => {
                    let own = member_consts(&o.members);
                    let mut visible: Vec<(String, OuterConst)> = own
                        .iter()
                        .map(|(n, at)| (n.clone(), OuterConst::Local(*at)))
                        .collect();
                    if let Some((tpl_name, _)) = &o.from_template {
                        if let Some(tconsts) = template_consts.get(tpl_name) {
                            for (name, at) in tconsts {
                                if !visible.iter().any(|(n, _)| n == name) {
                                    visible.push((name.clone(), OuterConst::Local(*at)));
                                }
                            }
                        } else {
                            let resolved = resolve_imported_template_name(&file.uses, tpl_name);
                            if self.symbols.template_counts.get(resolved) == Some(&1)
                                && let Some(tconsts) = self.symbols.template_consts.get(resolved)
                            {
                                for name in tconsts {
                                    if !visible.iter().any(|(n, _)| n == name) {
                                        visible.push((
                                            name.clone(),
                                            OuterConst::Template(resolved.to_owned()),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    scopes.push(ConstScope {
                        at: o.span,
                        own,
                        visible,
                    });
                }
                V2Item::Template(t) => {
                    let own = member_consts(&t.members);
                    let visible = own
                        .iter()
                        .map(|(n, at)| (n.clone(), OuterConst::Local(*at)))
                        .collect();
                    scopes.push(ConstScope {
                        at: t.span,
                        own,
                        visible,
                    });
                }
                V2Item::Fn(f) => scopes.push(ConstScope {
                    at: f.span,
                    own: Vec::new(),
                    visible: Vec::new(),
                }),
                _ => {}
            }
        }
        scopes.sort_by_key(|s| (s.at.line, s.at.column));
        let declared: BTreeSet<(usize, usize)> = top
            .values()
            .chain(scopes.iter().flat_map(|s| s.own.iter().map(|(_, at)| at)))
            .map(|at| (at.line, at.column))
            .chain(catalog)
            .collect();
        for scope in &scopes {
            for (name, at) in &scope.own {
                if let Some(outer) = top.get(name) {
                    self.shadowed(*at, name, "object constant", *outer);
                }
            }
        }
        for b in const_bindings(tokens) {
            if declared.contains(&(b.at.line, b.at.column)) {
                continue;
            }
            let scope = scopes
                .iter()
                .rev()
                .find(|s| (s.at.line, s.at.column) <= (b.at.line, b.at.column));
            for (i, name) in &b.names {
                if name == "_" {
                    continue;
                }
                let at = tokens[*i].span;
                let outer =
                    scope.and_then(|s| s.visible.iter().find(|(n, _)| n == name).map(|(_, o)| o));
                let what = if b.param {
                    "`const` parameter"
                } else {
                    "block constant"
                };
                match outer {
                    Some(OuterConst::Local(span)) => self.shadowed(at, name, what, *span),
                    Some(OuterConst::Template(tpl)) => {
                        self.shadowed_template_const(at, name, what, tpl);
                    }
                    None => {
                        if let Some(span) = top.get(name).copied() {
                            self.shadowed(at, name, what, span);
                        }
                    }
                }
                if !b.param && !self.const_used(name, true) {
                    self.emit(
                        UNUSED_DECL,
                        at,
                        format!("block constant `{name}` is never used"),
                        Some("remove it".to_owned()),
                        None,
                        None,
                    );
                }
            }
        }
    }

    fn shadowed(&mut self, at: Span, name: &str, what: &str, outer: Span) {
        self.emit(
            SHADOWED_CONST,
            at,
            format!(
                "{what} `{name}` shadows the constant `{name}` declared at line {}",
                outer.line
            ),
            Some(format!(
                "rename one of them: here `{name}` means the inner binding, not the outer constant"
            )),
            None,
            None,
        );
    }

    fn shadowed_template_const(&mut self, at: Span, name: &str, what: &str, template: &str) {
        self.emit(
            SHADOWED_CONST,
            at,
            format!(
                "{what} `{name}` shadows the constant `{name}` inherited from template `{template}`"
            ),
            Some(format!(
                "rename one of them: here `{name}` means the inner binding, not the outer constant"
            )),
            None,
            None,
        );
    }

    /// `duplicate_std_global`: an `extern mod` function `std::globals` already declares.
    pub(super) fn duplicate_std_globals(&mut self, file: &V2File) {
        let mut mods = Vec::new();
        for item in &file.items {
            match item {
                V2Item::ExternMod(m) => mods.push(m),
                V2Item::Object(o) => mods.extend(o.members.iter().filter_map(|m| match m {
                    ObjectMember::ExternMod(m) => Some(m),
                    _ => None,
                })),
                V2Item::Template(t) => mods.extend(t.members.iter().filter_map(|m| match m {
                    ObjectMember::ExternMod(m) => Some(m),
                    _ => None,
                })),
                _ => {}
            }
        }
        for m in mods {
            for f in &m.fns {
                let Some(std) = std_globals().iter().find(|g| same_abi(g, f)) else {
                    continue;
                };
                self.emit(
                    DUPLICATE_STD_GLOBAL,
                    f.span,
                    format!(
                        "`{}::{}` is global {} as `std::globals` declares it (`globals::{}`)",
                        m.name, f.name, f.id, std.name
                    ),
                    Some(format!(
                        "drop it and call `globals::{}` after `use std::globals::*;` (if `globals` names something else here, `use std::globals::{{globals as std_globals}};` and `std_globals::{}`){}. A local `extern mod globals` hides all of `std::globals`: keep other globals in a module of another name",
                        std.name,
                        std.name,
                        if std.params.iter().zip(&f.params).any(|(a, b)| a.name != b.name) {
                            format!(
                                " (its parameters are named {}: rename named arguments)",
                                std.params
                                    .iter()
                                    .map(|p| format!("`{}`", p.name))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        } else {
                            String::new()
                        }
                    )),
                    None,
                    None,
                );
            }
        }
    }
}
