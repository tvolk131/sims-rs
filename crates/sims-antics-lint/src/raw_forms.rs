//! `manual_raw_has_builtin`: raw local forms, GUID constants, lifecycle pins and layout trials.

use super::*;

impl FileLinter<'_> {
    pub(super) fn raw_builtin(&mut self, span: Span, code: &str) {
        let code: Vec<&str> = code
            .lines()
            .map(|l| {
                let l = l.split("//").next().unwrap_or("");
                l.split('#').next().unwrap_or("")
            })
            .collect();
        // One `.air` statement per entry: only `;` ends one, never a line break.
        let code = code.join("\n");
        let mut lines: Vec<&str> = code.split(';').map(str::trim).collect();
        // The block must end its last statement and hold no empty one: `.air` reads adjacent
        // raw blocks as one stream, so `raw { f() } raw { pad(3: 0x05); }` is one padded
        // primitive, and the leading `;` of `raw { f() } raw { ; g(); }` ends `f()`.
        if lines.pop() != Some("") || lines.is_empty() || lines.iter().any(|l| l.is_empty()) {
            return;
        }
        let mut spellings = Vec::new();
        // The exact statements, while every line has one.
        let mut exact: Option<Vec<String>> = Some(Vec::new());
        // Whether a line names a frame word `local[N]` ([`Self::raw_local_form`]).
        let mut local = false;
        // Whether a line has only the spelling [`Self::raw_local_form`] gives, which stands
        // only on a build: the block must then name `local[N]`, whose finding has one.
        let mut built = false;
        for l in &lines {
            let word: String = l
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            // Only the two primitives v2 gives `padN:` bytes may carry a `pad`.
            let padded = matches!(word.as_str(), "play_sound" | "clear_motive_changes");
            if (!padded
                && l.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .any(|w| w == "pad"))
                || l.contains("->")
                || l.contains('{')
                || l.contains('}')
            {
                return;
            }
            let (v2, stmt) = match RAW_BUILTINS.iter().find(|(air, _)| *air == word) {
                Some((_, v2))
                    if native_operands(&word, l[word.len()..].trim())
                        && self.call_free(v2.split('(').next().unwrap_or(v2)) =>
                {
                    ((*v2).to_owned(), None)
                }
                Some(_) => return,
                None => match self.raw_native_form(&word, l) {
                    Some(form) => form,
                    None => match self.raw_local_form(l) {
                        Some(form) => {
                            built = true;
                            form
                        }
                        None => return,
                    },
                },
            };
            local |= raw_indexes(l, "local");
            match (&mut exact, stmt) {
                (Some(list), Some(stmt)) => list.push(stmt),
                _ => exact = None,
            }
            if !spellings.contains(&v2) {
                spellings.push(v2);
            }
        }
        if built && !local {
            return;
        }
        let message = "this `raw` block only holds primitives v2 spells natively".to_owned();
        let help = format!("use {}", spellings.join(", "));
        if local {
            // A block naming `local[N]` stands only on a build: every line needs its exact
            // statement, and the native form must build the same bytes (alone, or with the
            // tree's `keep_layout`, since such a block keeps the tree's layout).
            if let Some(stmts) = exact {
                let severity =
                    rule(MANUAL_RAW_HAS_BUILTIN).map_or(Severity::Warning, |r| r.severity);
                let finding = LintDiagnostic {
                    rule: MANUAL_RAW_HAS_BUILTIN,
                    severity,
                    file: self.file.to_owned(),
                    line: span.line,
                    column: span.column,
                    message,
                    // Every statement, in order: the block is rewritten whole.
                    help: Some(format!(
                        "write the block as `{}`; v2 reads and writes `local[N]` natively",
                        stmts.join(" ")
                    )),
                    suggestion: None,
                    note: None,
                    fix: None,
                };
                self.layout_trial(span, &stmts, Some(finding));
            }
            return;
        }
        self.warn(MANUAL_RAW_HAS_BUILTIN, span, message, Some(help));
        if let Some(stmts) = exact {
            self.layout_trial(span, &stmts, None);
        }
    }

    /// The v2 statement of one raw `.air` line `l` of a block naming a frame word `local[N]`
    /// (N 0..=255), or `None`: `DST OP SRC` (single spaces apart, as the `.air` printer writes
    /// it), where
    /// - DST is `local[N]`, `temp[0..7]`, a `param[N]` below the tree's compiled argument
    ///   count, `stack_obj`, or (v2.7) one of the cells below; SRC is one of those or a
    ///   literal (−32768..=32767);
    /// - OP is `:=` (v2 `=`), a compound assignment (`+=`, `-=`, `*=`, `/=`, `%=`, `&=`,
    ///   `|=`, `^=`) or `flag_set` / `flag_clear`, each spelled alike in v2.
    ///
    /// The cells v2.7 adds, each in the spelling v2 lowers back to it:
    /// - `global[N]` (N 0..=255) as `world.<name>` where the parser names it (a binding of
    ///   `global` does not change it), else as itself;
    /// - `my.attr[N]` / `my.data[N]` (N 0..=255) as `self.` in an object's own tree, or as the
    ///   running Sim's (`sim.`, `me.`) where it is a Sim: by their typed name where
    ///   `untyped_engine_field` would ask for one (an `i16` name of [`SELF_FIELDS`] /
    ///   [`SIM_FIELDS`] or [`OBJECT_WORDS`], writable when written, and on `self.` no state
    ///   of the object's of that name), else by number;
    /// - `stack.<field>[N]` as `stack_obj.<field>[N]`: `attr`, `data` and `person` (N
    ///   0..=255), `motive` (N 0..=15) and, only read, `slot` (N 0..=255; v2's slots are
    ///   read-only).
    ///
    /// (`.air` has no `dec_gt` / `inc_lt` statement: they are comparisons, and an `if` /
    /// `while` test or an edge keeps its block raw.) Each spelling is only a candidate: the
    /// block's finding stands when its native form builds the same bytes ([`LayoutTrial`]),
    /// so a line of none of `local[N]` stands only in a block that names it elsewhere. Nothing
    /// is spelled when the body rebinds a name the line uses (`temp`, `param`, `stack_obj`,
    /// `global`, `world`).
    fn raw_local_form(&self, l: &str) -> Option<(String, Option<String>)> {
        let free = |name: &str| {
            !self.bound.contains(name)
                && !self.sim_bindings.contains(name)
                && !self.const_names.contains(name)
        };
        let index = |cell: &str, base: &str| -> Option<i64> {
            let inner = cell
                .strip_prefix(base)?
                .strip_prefix('[')?
                .strip_suffix(']')?;
            air_literal(inner)
        };
        let word = |cell: &str, base: &str| index(cell, base).filter(|n| (0..=255).contains(n));
        let args_count = self
            .tree
            .as_ref()
            .and_then(|t| t.frame.as_ref())
            .and_then(|f| f.args);
        // The v2 spelling of cell `c`, which the line writes when `write`.
        let cell = |c: &str, write: bool| -> Option<String> {
            let plain = word(c, "local").is_some()
                || (free("temp") && index(c, "temp").is_some_and(|n| (0..=7).contains(&n)))
                || (free("param")
                    && index(c, "param").is_some_and(|n| {
                        args_count.is_some_and(|args| usize::try_from(n).is_ok_and(|n| n < args))
                    }))
                || (c == "stack_obj" && free("stack_obj"));
            if plain {
                return Some(c.to_owned());
            }
            if let Some(n) = word(c, "global") {
                // The parser reads `world.<name>` as `global[N]` whatever `world` is bound
                // to (`parser::world_global`), so no binding blocks it.
                let named = sims_antics::v2::parser::WORLD_GLOBALS
                    .iter()
                    .chain(sims_antics::v2::parser::WORLD_GLOBALS_UNLIFTED)
                    .find(|(_, i)| i64::from(*i) == n);
                return match named {
                    Some((name, _)) => Some(format!("world.{name}")),
                    None => free("global").then(|| format!("global[{n}]")),
                };
            }
            for field in ["attr", "data"] {
                let Some(n) = word(c, &format!("my.{field}")) else {
                    continue;
                };
                // `self` is never a binding (v2.4); a Sim name a `let` rebinds is not the Sim.
                let (root, table) = if self.object_tree {
                    ("self", SELF_FIELDS)
                } else {
                    let sim = self.sims.iter().find(|s| !self.bound.contains(*s))?;
                    (sim.as_str(), SIM_FIELDS)
                };
                // On `self.`, a state of the name reads the state: only where the object's
                // members (and its template's) are known to declare none. On `me.`, a BCON
                // table `me` of a template in another file would take the name.
                let unshadowed = |name: &str| match root {
                    "self" => self
                        .body_scope
                        .as_ref()
                        .is_some_and(|scope| !scope.states.contains(name)),
                    "me" => !self.foreign_template,
                    _ => true,
                };
                // Past the static table, the object words (`self.surface_score`) that
                // `untyped_engine_field` proposes and an `i16` operand always type-checks as:
                // no strict enum (`facing`) and no flags word the lint types, but the
                // Wave 6C-Types-1 words, which keep every `i16` use (`self.pace`,
                // `self.closed_directions`).
                let words = OBJECT_WORDS.iter().filter(|f| {
                    (data_flags(f.index).is_none() || f.index == CLOSED_DIRECTIONS_WORD)
                        && !is_strict_enum_word(f.name)
                });
                let typed = table.iter().chain(words).find(|f| {
                    f.cell == field
                        && f.index == n
                        && !f.object_id
                        && (f.writable || !write)
                        && unshadowed(f.name)
                });
                return Some(match typed {
                    Some(f) => format!("{root}.{}", f.name),
                    None => format!("{root}.{field}[{n}]"),
                });
            }
            for field in ["attr", "data", "person", "slot", "motive"] {
                if let Some(n) = word(c, &format!("stack.{field}")) {
                    let ok = match field {
                        "slot" => !write,
                        "motive" => n <= 15,
                        _ => true,
                    };
                    return (ok && free("stack_obj")).then(|| format!("stack_obj.{field}[{n}]"));
                }
            }
            None
        };
        let mut parts = l.split(' ');
        let (Some(dst), Some(op), Some(src), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return None;
        };
        let written = cell(dst, true)?;
        let read = match cell(src, false) {
            Some(read) => read,
            None if air_literal(src).is_some_and(|n| (-32768..=32767).contains(&n)) => {
                src.to_owned()
            }
            None => return None,
        };
        let stmt = match op {
            ":=" => format!("{written} = {read};"),
            "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" => {
                format!("{written} {op} {read};")
            }
            "flag_set" => format!("{written}.set_bit({read});"),
            "flag_clear" => format!("{written}.clear_bit({read});"),
            _ => return None,
        };
        Some((format!("`{}`", &stmt[..stmt.len() - 1]), Some(stmt)))
    }

    /// The name of a `const` in scope whose value is the GUID literal `v` (above `0xFFFF`,
    /// where `magic_guid_literal` would flag the literal), for the v2 statement of a raw
    /// `set_to_next(.., guid: v, dest: local[N])`: a constant the body sees ([`guid_scope`]:
    /// the file's, its template's, its own) that it has not rebound, that no block `const`
    /// or `const` parameter of the file names (it may shadow the constant here), and that is
    /// no word v2 reads otherwise ([`GUID_NAME_RESERVED`]: `true` is the boolean).
    /// `GUID_XXXXXXXX` (its hex digits) is preferred, then the first such name in order. The
    /// statement stands only on a build ([`layout_pins`]), so a name that resolves otherwise
    /// costs the finding, never its bytes.
    pub(super) fn guid_const(&self, v: &str) -> Option<String> {
        let n = air_literal(v).filter(|n| (0x1_0000..=0xFFFF_FFFF).contains(n))?;
        // A block `const` or `const` parameter of the name may shadow it: skip the name.
        let free = |name: &str| {
            !self.bound.contains(name)
                && !self.sim_bindings.contains(name)
                && !self.block_const_names.contains(name)
                && !GUID_NAME_RESERVED.contains(&name)
        };
        let names: Vec<&String> = self
            .guid_scope
            .iter()
            .filter(|(name, value)| **value == n && free(name))
            .map(|(name, _)| name)
            .collect();
        let preferred = format!("GUID_{n:08X}");
        names
            .iter()
            .find(|name| **name == &preferred)
            .or_else(|| names.first())
            .map(|name| (*name).clone())
    }

    /// The `keep_layout` edit for a lifecycle hook inside `impl Object`.
    /// For appended hooks (`init`, `load`, `reset`, `cleanup`) composed with a same-file
    /// template, the hook that carries the `#[frame]` / `#[bhav]` header (or the template's
    /// hook when neither has one) is the pin site.
    pub(super) fn lifecycle_pin(
        &self,
        head: &sims_antics::v2::ast::LifecycleBlock,
    ) -> Option<(TextEdit, String)> {
        let (target_span, target_frame) = if head.kind != sims_antics::v2::ast::LifecycleKind::Run
            && let Some((tpl_span, tpl_frame)) = self.template_lifecycle_hooks.get(&head.kind)
        {
            if head.frame.as_ref().is_some_and(|f| f.keep_layout)
                || tpl_frame.as_ref().is_some_and(|f| f.keep_layout)
            {
                return None;
            }
            if head.frame.is_some() {
                (head.span, head.frame.as_ref())
            } else {
                (*tpl_span, tpl_frame.as_ref())
            }
        } else {
            (head.span, head.frame.as_ref())
        };
        let (fix, advice) = self.keep_layout_fix(target_span, target_frame)?;
        let line = self.line_starts.partition_point(|&s| s <= fix.start);
        Some((fix, format!("{advice} on line {line}")))
    }

    /// The edit adding `keep_layout` to the header of the tree whose keyword (`fn`, or a
    /// lifecycle keyword) is at `span`, when the tree (header `frame`) has no pin yet, and the
    /// help's advice for it ([`pin_sites`]).
    pub(super) fn keep_layout_fix(
        &self,
        span: Span,
        frame: Option<&sims_antics::v2::ast::TreeFrame>,
    ) -> Option<(TextEdit, String)> {
        if frame.is_some_and(|f| f.keep_layout) {
            return None;
        }
        let site = self.pin_sites.get(&(span.line, span.column))?;
        let start = self.offset(site.at)? + site.past;
        Some((
            TextEdit {
                start,
                end: start,
                replacement: site.text.to_owned(),
            },
            site.advice.to_owned(),
        ))
    }

    /// Queues the `keep_layout` trial of the `manual_raw_has_builtin` finding at `span`
    /// ([`LayoutTrial`]): the raw block becomes `stmts`, and the pin goes in the header of the
    /// `#[bhav] fn` or lifecycle tree being linted. Not for a tree that already has the pin
    /// (the block keeps nothing more), a block holding a comment (the rewrite would drop it),
    /// a template no object of the file builds, or the body of a functional, an interaction or
    /// an inline fn (their trees take no header).
    ///
    /// With `finding` (a block naming `local[N]`), the trial is the finding's own byte check:
    /// it stands when the native form builds the same bytes, alone or with the pin (then
    /// saying so); it is tried in any body, with no pin where the tree takes none.
    fn layout_trial(&mut self, span: Span, stmts: &[String], finding: Option<LintDiagnostic>) {
        let (pin, advice) = match self.layout_pin.clone() {
            Some((pin, advice)) => (Some(pin), advice),
            None if finding.is_some() => (None, String::new()),
            None => return,
        };
        if self.unbuilt {
            return;
        }
        let (Some(start), Some(&end)) = (
            self.offset(span),
            self.raw_ends.get(&(span.line, span.column)),
        ) else {
            return;
        };
        let Some(block) = self.source.get(start..end) else {
            return;
        };
        if has_comment(block) || block.contains('#') || block.contains("/*") {
            return;
        }
        // A body lowering walks more than once (an inlined helper's copies) meets the block
        // once per copy; its one source edit is one trial (the first copy's: the build checks
        // the edit against every copy).
        if self.layout_trials.iter().any(|t| t.at == span) {
            return;
        }
        let line = self.lines.get(span.line - 1).copied().unwrap_or_default();
        let indent = &line[..line.len() - line.trim_start().len()];
        self.layout_trials.push(LayoutTrial {
            at: span,
            object: self.object.clone(),
            native: TextEdit {
                start,
                end,
                replacement: stmts.join(&format!("\n{indent}")),
            },
            pin,
            advice,
            finding,
        });
    }
}
