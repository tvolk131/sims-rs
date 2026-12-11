//! Verified lint fixes, lint spellings, flag methods, raw builtin polish and the main polish pass.

use super::*;

/// Passes [`Model::late_lint_fixes`] runs.
const LATE_LINT_PASSES: usize = 4;

/// Builds each pass of [`Model::late_lint_fixes`] may spend.
const LATE_LINT_BUILDS: usize = 32;

impl Model {
    /// Unified verified `LintFix` application engine backed by `IncrementalV2Base`
    /// (`self.same_bytes`): finds machine-applicable structured fixes via `find`, selects a
    /// non-overlapping pass batch, bisects with [`keep_joint`] under `build_budget`, and
    /// applies verified edits via [`sims_antics_lint::apply_fix_plan_raw`] up to `max_passes`.
    fn apply_verified_lint_fixes(
        &self,
        mut text: String,
        recompiled: &RecompiledFile,
        find: impl Fn(&str) -> Vec<sims_antics_lint::LintDiagnostic>,
        max_passes: usize,
        build_budget: usize,
    ) -> String {
        for _ in 0..max_passes {
            let diags: Vec<sims_antics_lint::LintDiagnostic> = find(&text)
                .into_iter()
                .filter(|d| {
                    d.fix.as_ref().is_some_and(|f| {
                        f.applicability == sims_antics_lint::Applicability::MachineApplicable
                    })
                })
                .collect();
            if diags.is_empty() {
                break;
            }
            let fix_refs: Vec<&sims_antics_lint::LintFix> =
                diags.iter().filter_map(|d| d.fix.as_ref()).collect();
            let pass_fixes: Vec<sims_antics_lint::LintFix> =
                sims_antics_lint::select_non_overlapping_fixes(&fix_refs)
                    .into_iter()
                    .cloned()
                    .collect();
            if pass_fixes.is_empty() {
                break;
            }
            let base = text.clone();
            let same = |batch: &[sims_antics_lint::LintFix]| {
                let refs: Vec<&sims_antics_lint::LintFix> = batch.iter().collect();
                sims_antics_lint::apply_fix_plan_raw(&base, &refs)
                    .ok()
                    .is_some_and(|p| self.same_bytes(&p.source, &recompiled.iff_bytes))
            };
            let kept = keep_joint(&pass_fixes, &same, build_budget);
            if kept.is_empty() {
                break;
            }
            let refs: Vec<&sims_antics_lint::LintFix> = kept.iter().collect();
            let Ok(applied) = sims_antics_lint::apply_fix_plan_raw(&text, &refs) else {
                break;
            };
            if applied.source == text {
                break;
            }
            text = applied.source;
        }
        text
    }

    /// The final `text` with each statement draw `random(&mut place, n);` written
    /// `place = random(n);` (`prefer_random_value`), then each `let x: i16;` (or run of
    /// `let`s declared together) just before assignments that include a draw folded into
    /// `let x: i16 = random(n);` (`separate_let_init`), kept where the object
    /// builds `recompiled`'s bytes. It runs last, after every pass that reads the statement
    /// form (the `std::rng` idioms and the temp passes).
    pub(super) fn random_values(&self, text: String, recompiled: &RecompiledFile) -> String {
        use sims_antics_lint::{PREFER_RANDOM_VALUE, SEPARATE_LET_INIT};
        if !text.contains("random(&mut ") {
            return text;
        }
        let text = self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_random_values(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == PREFER_RANDOM_VALUE)
                    .collect()
            },
            1,
            POLISH_RANDOM_BUILDS,
        );
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                let lines: Vec<&str> = t.lines().collect();
                sims_antics_lint::lint_v2_no_byte_trials(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| {
                        // The run of `let`s the finding starts (one, or several declared
                        // together), then as many assignments: one of them is a draw.
                        let start = d.line.saturating_sub(1);
                        let decls = lines
                            .iter()
                            .skip(start)
                            .take_while(|l| {
                                let l = l.trim_start();
                                (l.starts_with("let ") || l.starts_with("#[slot("))
                                    && l.ends_with(';')
                                    && !l.contains(" = ")
                            })
                            .count();
                        d.rule == SEPARATE_LET_INIT
                            && lines
                                .iter()
                                .skip(start + decls)
                                .take(decls)
                                .any(|l| l.contains(" = random("))
                    })
                    .collect()
            },
            1,
            POLISH_RANDOM_BUILDS,
        )
    }

    /// The final `text` with each `Rel` read through an out-parameter written as its value
    /// form (`prefer_rel_value`, v3.3 Wave 7C-2): `x = Rel::..().get();`, `let x =
    /// Rel::..().try_get()?;`, `let Some(x) = Rel::..().try_get() else { .. };` and `if let
    /// Some(x) = Rel::..().try_get() { .. }`, then each `let x: i16;` right before a `get()`
    /// value folded onto it (`separate_let_init`), kept where the object builds `recompiled`'s
    /// bytes.
    pub(super) fn rel_values(&self, text: String, recompiled: &RecompiledFile) -> String {
        use sims_antics_lint::{PREFER_REL_VALUE, SEPARATE_LET_INIT};
        if !text.contains("get(&mut ") {
            return text;
        }
        let text = self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_rel_values(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == PREFER_REL_VALUE)
                    .collect()
            },
            1,
            POLISH_REL_BUILDS,
        );
        if !text.contains(" = Rel::") {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                let lines: Vec<&str> = t.lines().collect();
                sims_antics_lint::lint_v2_no_byte_trials(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| {
                        // A single `let` right before its `get()` value.
                        let start = d.line.saturating_sub(1);
                        d.rule == SEPARATE_LET_INIT
                            && lines.get(start).is_some_and(|l| {
                                let l = l.trim_start();
                                l.starts_with("let ") && l.ends_with(';') && !l.contains(" = ")
                            })
                            && lines.get(start + 1).is_some_and(|l| {
                                let l = l.trim_start();
                                l.contains(" = Rel::") && l.ends_with(".get();")
                            })
                    })
                    // The lint offers this fold as `MaybeIncorrect` (it may move a slot); the
                    // trial build below keeps it only where the bytes are the same.
                    .map(|mut d| {
                        if let Some(f) = d.fix.as_mut() {
                            f.applicability = sims_antics_lint::Applicability::MachineApplicable;
                        }
                        d
                    })
                    .collect()
            },
            1,
            POLISH_REL_BUILDS,
        )
    }

    /// The final `text` with each counter that only counts hand-written bottom-tested loops
    /// `i = K; loop { ..; if !inc_lt(&mut i, N) { break; } }` (or their `dec_gt` form) counting
    /// range loops `for i in K..N { .. }` instead (`manual_range_loop`), kept where the object
    /// builds `recompiled`'s bytes. It runs after every pass that reads the hand-written loop's
    /// counter assignment and step, in two passes: a `temp[N]` loop followed by others on the
    /// same temp becomes a range loop only once theirs no longer read the temp by name.
    ///
    /// A counter's `let` goes with its loops, which may leave the `let` declared next to it
    /// right before its first assignment: those are then folded (`separate_let_init`), also
    /// kept where the bytes stay the same. `had_loops` says whether a pass before this one
    /// (the behavioral [`Model::range_loops_behavioral`]) already wrote range loops.
    pub(super) fn range_loops(
        &self,
        text: String,
        recompiled: &RecompiledFile,
        had_loops: bool,
    ) -> String {
        use sims_antics_lint::{MANUAL_RANGE_LOOP, SEPARATE_LET_INIT};
        let before = text.len();
        let text = if text.contains("inc_lt(&mut ") || text.contains("dec_gt(&mut ") {
            self.apply_verified_lint_fixes(
                text,
                recompiled,
                |t| {
                    sims_antics_lint::lint_v2_range_loops(t, "decompiled.antics")
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|d| d.rule == MANUAL_RANGE_LOOP)
                        .collect()
                },
                2,
                POLISH_RANGE_LOOP_BUILDS,
            )
        } else {
            text
        };
        if !had_loops && text.len() == before {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_no_byte_trials(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == SEPARATE_LET_INIT)
                    .collect()
            },
            1,
            POLISH_RANGE_LOOP_BUILDS,
        )
    }

    /// The final `text` with each `let` saying `mut` exactly when its binding is written after
    /// it may hold a value: the compiler's mutability rule first adds each `mut` it asks for
    /// ([`with_needed_mut`]), then `needless_mut` drops each one it does not. The compiler
    /// gives a `let` the same frame word either way, so every fix builds `recompiled`'s bytes,
    /// which the build here confirms. It runs after every pass that moves statements or writes
    /// a `let`.
    pub(super) fn mut_bindings(&self, text: String, recompiled: &RecompiledFile) -> String {
        use sims_antics_lint::NEEDLESS_MUT;
        let text = with_needed_mut(&text).unwrap_or(text);
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_ast_only(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == NEEDLESS_MUT)
                    .collect()
            },
            2,
            POLISH_ELSE_IF_BUILDS,
        )
    }

    /// The final `text` with each tree's top-level `#[param(N)] let` bindings declared as its
    /// positional parameters, and its argument-less calls written `f(temps)`
    /// (`prefer_positional_param`), kept where the object builds `recompiled`'s bytes. It runs
    /// after [`Self::mut_bindings`], which settles each binding's `mut`.
    pub(super) fn positional_params(&self, text: String, recompiled: &RecompiledFile) -> String {
        if !text.contains("#[param(") {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_positional_params(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::PREFER_POSITIONAL_PARAM)
                    .collect()
            },
            2,
            POLISH_FINAL_GATED_BUILDS,
        )
    }

    /// The final `text` with each tree and lifecycle hook declaring the capability contexts it
    /// reaches (`me: &mut Actor`, `sim: &Sim`, `lot: &Lot`, `world: &World`, ..) in place of
    /// `context = inherit`, `sim: Sim` and the ambient access, and each call of a tree passing
    /// the caller's (`explicit_contexts`), kept where the object builds `recompiled`'s bytes.
    /// It runs last, after [`Self::positional_params`] (whose calls it then extends).
    pub(super) fn explicit_contexts(&self, text: String, recompiled: &RecompiledFile) -> String {
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_explicit_contexts(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::EXPLICIT_CONTEXTS)
                    .collect()
            },
            1,
            POLISH_FINAL_GATED_BUILDS,
        )
    }

    /// Each `&mut self` receiver and `&mut` context a signature declares that its body no
    /// longer needs, written `&` (lint `narrow_contexts`, v3.3 Wave 7E-2), kept where the
    /// object builds `recompiled`'s bytes. [`Self::explicit_contexts`] declares the contexts
    /// before the passes that drop raw writes (cursor handles, temp bindings, engine names,
    /// `Option` returns), so this runs last, both modes. A narrowed callee lets its callers
    /// narrow on the next round.
    pub(super) fn narrow_contexts(&self, text: String, recompiled: &RecompiledFile) -> String {
        if !text.contains("&mut ") {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_narrow_contexts(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::NARROW_CONTEXTS)
                    .collect()
            },
            NARROW_CONTEXT_ROUNDS,
            POLISH_FINAL_GATED_BUILDS,
        )
    }

    /// In behavioral mode, writes the cursor's reads with cursor handles (`cursor_handle`:
    /// `let obj: Object = E;` for `stack_obj = E;`, a handle of the cursor after a move that
    /// names nothing, a tree's `#[stack_obj] obj: Object` parameter), kept where the object
    /// still builds `recompiled`'s bytes. Strict mode keeps the cursor spelling here (its
    /// spawns: [`Model::spawn_handles`]).
    pub(super) fn cursor_handles(&self, text: String, recompiled: &RecompiledFile) -> String {
        if !self.behavioral || !text.contains("stack_obj") {
            return text;
        }
        self.cursor_handle_fixes(text, recompiled, sims_antics_lint::lint_v2_cursor_handles)
    }

    /// In strict mode, the object a spawn makes: its guard folded into the `Some(o)` of
    /// `CreateObject::new(..)..spawn()` that names the block's (or the following
    /// statements') reads (`lint_v2_spawn_handles`, v3.3 Wave 8A-2), kept where the object
    /// still builds `recompiled`'s bytes. After the cursor passes, whose `mut` handles take
    /// the file's `obj` first (a spawn's handle then takes a name its body leaves free).
    pub(super) fn spawn_handles(&self, text: String, recompiled: &RecompiledFile) -> String {
        if self.behavioral || !text.contains("stack_obj") || !text.contains(".spawn_into_stack()") {
            return text;
        }
        self.cursor_handle_fixes(text, recompiled, sims_antics_lint::lint_v2_spawn_handles)
    }

    fn cursor_handle_fixes(
        &self,
        text: String,
        recompiled: &RecompiledFile,
        lint: fn(&str, &str) -> sims_antics::Result<Vec<sims_antics_lint::LintDiagnostic>>,
    ) -> String {
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                lint(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::CURSOR_HANDLE)
                    .collect()
            },
            // A `stack_obj` a tree's new `#[stack_obj]` parameter has its callers pass is
            // named in the next pass, once the stretch it is in has its handle.
            3,
            POLISH_FINAL_GATED_BUILDS,
        )
    }

    /// Writes each `SetToNext` step loop walking the cursor (`stack_obj = 0; while
    /// SetToNext::X(..).step() { .. }`) as the walk `for obj in SetToNext::X(..) { .. }`
    /// (`cursor_walk`), its body's cursor reads named by the binding, kept where the object
    /// still builds `recompiled`'s bytes (both modes; after the cursor handles, whose name
    /// the walks share).
    pub(super) fn cursor_walks(&self, text: String, recompiled: &RecompiledFile) -> String {
        if !text.contains("SetToNext::") {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_cursor_walks(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::CURSOR_WALK)
                    .collect()
            },
            // A walk nested in another's body is found once the outer one is written.
            2,
            POLISH_FINAL_GATED_BUILDS,
        )
    }

    /// Writes each move of the cursor right before a primitive acting on its object
    /// (`stack_obj = o;` and then `PushInteraction::new(..)..`) as the primitive's `.on(o)`
    /// (`cursor_target`), kept where the object still builds `recompiled`'s bytes (both
    /// modes; after the walks, whose `stack_obj = 0;` is not a target's).
    pub(super) fn cursor_targets(&self, text: String, recompiled: &RecompiledFile) -> String {
        if !text.contains("stack_obj =") {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_cursor_targets(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::CURSOR_TARGET)
                    .collect()
            },
            1,
            POLISH_FINAL_GATED_BUILDS,
        )
    }

    /// Writes each run of temp stores right before a call taking its arguments in the temps
    /// (`temp[0] = a; temp[1] = b;` and then `self.f(temps);`) as the call's `temps(a, b)`
    /// (`temp_args`), kept where the object still builds `recompiled`'s bytes (both modes;
    /// after the cursor targets, whose `.on(o)` may close the call's statement).
    pub(super) fn temp_args(&self, text: String, recompiled: &RecompiledFile) -> String {
        if !text.contains("temp[") {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_temp_args(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::TEMP_ARGS)
                    .collect()
            },
            1,
            POLISH_FINAL_GATED_BUILDS,
        )
    }

    /// Names each temp whose register the statements after its store read (`temp[0] =
    /// random(4); if temp[0] == 0 { .. }`), or whose branches store it before a read or a
    /// pass-through call (`f(temps)` becomes `f(temps(word_0, ..))`), with a `#[temp(k)] let`
    /// (`temp_binding`), kept where the object still builds `recompiled`'s bytes (both modes;
    /// after `temp_args`, whose stores it leaves to the call). Up to three passes, since
    /// proposals over overlapping statements are kept one at a time.
    pub(super) fn temp_bindings(&self, text: String, recompiled: &RecompiledFile) -> String {
        if !text.contains("temp[") {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_temp_bindings(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::TEMP_BINDING)
                    .collect()
            },
            3,
            POLISH_FINAL_GATED_BUILDS,
        )
    }

    /// Wraps raw register accesses in `unsafe { }` blocks or expressions where the object
    /// still builds `recompiled`'s bytes (both modes). Earlier passes see the unwrapped source.
    pub(super) fn quarantine_registers(&self, text: String, recompiled: &RecompiledFile) -> String {
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_quarantine(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::QUARANTINE_RAW_REGISTERS)
                    .collect()
            },
            1,
            POLISH_FINAL_GATED_BUILDS,
        )
    }

    /// The final `text` with each animation's step loop whose events go to a local of its own
    /// (`let v: i16; .. while !Anim::..step(&mut v) { .. }`) written as the loop over its
    /// events `for event in Anim::.. { .. }` (`manual_anim_loop`), kept where the object builds
    /// `recompiled`'s bytes. It runs after the passes that move a `let` (the loop's local is
    /// declared where the loop is), and before [`Self::mut_bindings`].
    pub(super) fn anim_loops(&self, text: String, recompiled: &RecompiledFile) -> String {
        let loops = text.matches("while !Anim::").count();
        if loops == 0 {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_anim_loops(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::MANUAL_ANIM_LOOP)
                    .collect()
            },
            loops.min(4),
            POLISH_FINAL_GATED_BUILDS,
        )
    }

    /// The final `text` with each search loop over objects that returns as soon as one passes
    /// (`for p in ITER { if test { return true; } } false`, or the `SetToNext` cursor loop it
    /// lowers to) written as the tree's result
    /// `ITER.any(|p| test)` (`manual_any`), kept where the object builds `recompiled`'s bytes.
    pub(super) fn iter_anys(&self, text: String, recompiled: &RecompiledFile) -> String {
        let loops = text.matches("for ").count() + text.matches("while SetToNext::").count();
        if loops == 0 || !(text.contains("return true;") || text.contains("return false;")) {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_iter_anys(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::MANUAL_ANY)
                    .collect()
            },
            loops.min(4),
            POLISH_FINAL_GATED_BUILDS,
        )
    }

    /// The final `text` with each private always-`true` tree that the file only calls as a
    /// statement written as a void `fn`, its `let _ =` calls as plain calls
    /// (`prefer_void_fn`), kept where the object builds `recompiled`'s bytes.
    pub(super) fn void_fns(&self, text: String, recompiled: &RecompiledFile) -> String {
        if !text.contains("-> bool") {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_void_fns(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::PREFER_VOID_FN)
                    .collect()
            },
            2,
            POLISH_FINAL_GATED_BUILDS,
        )
    }

    /// The final `text` with each `else { if .. }` that a pass after [`Model::polish`] left
    /// (or that its all-or-nothing try refused with another) written `else if ..`
    /// (`collapsible_else_if`), kept where the object builds `recompiled`'s bytes.
    pub(super) fn final_else_ifs(&self, text: String, recompiled: &RecompiledFile) -> String {
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_ast_only(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::COLLAPSIBLE_ELSE_IF)
                    .collect()
            },
            2,
            POLISH_ELSE_IF_BUILDS,
        )
    }

    /// `text` with each `while` the structurer wrote that never goes round again written as
    /// the `if` it is (`never_loop`), kept where the object builds `recompiled`'s bytes. It
    /// runs first: a guard's `!b` joins the `if`'s test, for the spellings and the
    /// negated-test flips after it.
    ///
    /// A loop nested in one rewritten is found by the next round, and a round that rewrites
    /// nothing is the last: there are at most as many rounds as loops.
    pub(super) fn never_loops(&self, text: String, recompiled: &RecompiledFile) -> String {
        let loops = text.matches("while ").count() + text.matches("loop {").count();
        if loops == 0 {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_never_loops(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::NEVER_LOOP)
                    .collect()
            },
            loops,
            POLISH_ELSE_IF_BUILDS,
        )
    }

    /// `text` with each machine-applicable fix `lint --fix` makes, kept where the object
    /// builds the same bytes (v3.2 Wave 6G-2): run after the pass-throughs are typed or
    /// written with `call_with_temps!(..)`, which no longer stage words before their
    /// statement, so a fix the staging blocked (a guard chain, a flipped comparison) builds.
    pub(super) fn late_lint_fixes(&self, text: String, recompiled: &RecompiledFile) -> String {
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            // An `else` after a block that leaves goes in the final common-tail rounds, after
            // the passes that read the chain it ends (the hoists, the `let` folds).
            |t| {
                lint_memo::lint_full(t)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule != sims_antics_lint::REDUNDANT_ELSE)
                    .collect()
            },
            LATE_LINT_PASSES,
            LATE_LINT_BUILDS,
        )
    }

    /// The final `text` with the gated findings the lift's own spellers leave to the passes
    /// after them written as the lint asks, kept where the object builds `recompiled`'s bytes:
    /// - `collapsible_guard_chain` and `prefer_if_let`, whose shapes a pass after
    ///   [`Model::polish`] may make (a range loop, a flipped negation), as the lint proves them
    ///   ([`sims_antics_lint::lint_v2_late_gated`]);
    /// - `separate_let_init`, whose fix the lint calls maybe-incorrect where it cannot tell the
    ///   value builds the same either way: the build here tells;
    /// - `collapsible_if_chain`, whose fix writes a chain as its `match`
    ///   ([`Self::match_chains`]), then `never_loop` for a loop such a `match` now ends.
    ///
    /// It runs after every pass that changes statements, so the lint finds none of them left
    /// that a build here proved within its budget.
    pub(super) fn final_gated_fixes(&self, text: String, recompiled: &RecompiledFile) -> String {
        use sims_antics_lint::{
            Applicability, COLLAPSIBLE_GUARD_CHAIN, PREFER_IF_LET, SEPARATE_LET_INIT, UNUSED_UNSAFE,
        };
        let mut text = self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_late_gated(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| {
                        // `unused_unsafe`: a name `prefer_if_let` writes for a register an
                        // `unsafe { }` read leaves that block naming no register.
                        [
                            COLLAPSIBLE_GUARD_CHAIN,
                            PREFER_IF_LET,
                            SEPARATE_LET_INIT,
                            UNUSED_UNSAFE,
                        ]
                        .contains(&d.rule)
                    })
                    .map(|mut d| {
                        // The build below decides what the lint could not.
                        if d.rule == SEPARATE_LET_INIT
                            && let Some(fix) = d.fix.as_mut()
                        {
                            fix.applicability = Applicability::MachineApplicable;
                        }
                        d
                    })
                    .collect()
            },
            2,
            POLISH_FINAL_GATED_BUILDS,
        );
        // The chains' `match` is written at a chain's indent, each body one deeper: the
        // canonical layout, which the passes before it (an `else { if .. }` written
        // `else if`) do not keep; the lift's output gets it anyway.
        if let Ok(formatted) = format_v2_source_expanded(&text) {
            text = formatted;
        }
        let chained = self.match_chains(text.clone(), recompiled, POLISH_FINAL_GATED_BUILDS);
        let chained = if chained == text {
            chained
        } else {
            // A loop whose body a `match` now ends may never go round again (`never_loop`
            // reads a final `match` whose arms all leave it).
            self.never_loops(chained, recompiled)
        };
        // The hoists alone: the joins of a chain that writes a branch twice wait for
        // [`Self::final_common_tails`], after the typed pass-through calls, which read an
        // `extern` fn's calls as written (a join may drop a call's copy, leaving the others
        // ununiform).
        let tailed = self.common_tails(chained.clone(), recompiled, false);
        if tailed == chained {
            tailed
        } else {
            // A tail written after a loop body's last chain may leave a loop that never goes
            // round again (`break;` / `return ..;` now ends its body).
            self.never_loops(tailed, recompiled)
        }
    }

    /// The final `text` with each chain's shared last statement written once after it and
    /// the nested `if`s a hoist leaves joined ([`Self::common_tails`], byte-checked, both
    /// modes), run after every pass that may make the shape (v3.3 Wave 7D-2). In behavioral
    /// mode, the candidates no byte trial kept ([`sims_antics_lint::lint_v2_common_tail_candidates`]:
    /// a hoist that merges the original's two copies of a statement into one builds other
    /// bytes) are then kept as [`Self::behavioral_fixes`] keeps a rewrite (its tree proven to
    /// behave as before, every reported verdict standing as it did, no gated lint rule
    /// reporting more), round after round, each round's proven build checking the byte-equal
    /// joins after it: a hoisted tail leaves `if a { if b { .. } }`, written `if a && b`.
    /// Then the `else`s after a block that leaves (lint `redundant_else`) that no byte trial
    /// kept are dropped the same way, with the hoists they expose, where no tree's idiom
    /// floors get worse ([`Self::floored_elses`], v3.3 Wave 8D).
    pub(super) fn final_common_tails(
        &self,
        text: String,
        (mut recompiled, mut checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if !text.contains("} else {") && !text.contains("_ => ") && !text.contains("if ") {
            return (text, recompiled, checks);
        }
        // Behavioral: the `else`s after a block that leaves go after the proven joins, which
        // read the chains they end (`if a { if b { .. } else { E } } else { E }` is
        // `if a && b { .. } else { E }` only while the inner `else` stands).
        let mut text = self.final_tails_bytes(text, &recompiled, !self.behavioral);
        if !self.behavioral {
            return (text, recompiled, checks);
        }
        (text, recompiled, checks) =
            self.proven_tails(text, (recompiled, checks), cache, &BTreeSet::new(), false);
        let (text, recompiled, checks) = self.floored_elses(text, (recompiled, checks), cache);
        let text = self.final_tails_bytes(text, &recompiled, true);
        (text, recompiled, checks)
    }

    /// Rounds of the behavioral candidates no byte trial kept, each kept where its tree is
    /// proven to behave as before (every reported verdict standing as it did, no gated lint
    /// rule reporting more), each round's proven build checking the byte-equal joins after
    /// it. With `elses`, a round first drops the `else`s after a block that leaves (lint
    /// `redundant_else`) outside the trees in `skip`, then takes the hoists and joins that
    /// exposes (a dropped `else` may leave a chain whose branches end alike); without, the
    /// hoists and joins alone.
    fn proven_tails(
        &self,
        mut text: String,
        (mut recompiled, mut checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
        skip: &BTreeSet<u16>,
        elses: bool,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        for _ in 0..BEHAVIORAL_TAIL_ROUNDS {
            if sims_antics::v2::trial_exhausted() {
                break;
            }
            let before = text.clone();
            if elses {
                let fixes: Vec<_> = redundant_else_candidates(&text)
                    .into_iter()
                    .filter(|f| {
                        skip.is_empty() || fix_tree(&text, f).is_some_and(|t| !skip.contains(&t))
                    })
                    .collect();
                if !fixes.is_empty() {
                    (text, recompiled, checks) = self.behavioral_fixes_gated(
                        text,
                        (recompiled, checks),
                        cache,
                        fixes,
                        (false, false),
                        &TAIL_UNGATED,
                    );
                    if text != before {
                        // The dropped braces leave the statements one level too deep.
                        text = format_v2_source_expanded(&text).unwrap_or(text);
                    }
                }
            }
            // A hoist may expose another (a statement the branches now end alike in), so the
            // rounds go on while either step keeps something, the last `else` dropped or not.
            let fixes = common_tail_candidates(&text);
            if !fixes.is_empty() {
                let hoisted = text.clone();
                (text, recompiled, checks) = self.behavioral_fixes_gated(
                    text,
                    (recompiled, checks),
                    cache,
                    fixes,
                    (false, false),
                    &TAIL_UNGATED,
                );
                if text != hoisted {
                    // The joins and hoists the proven build makes byte-equal.
                    text = self.final_tails_bytes(text, &recompiled, false);
                }
            }
            if text == before {
                break;
            }
        }
        (text, recompiled, checks)
    }

    /// [`Self::proven_tails`] with the `else`s after a block that leaves (v3.3 Wave 8D):
    /// dropping one moves the exit node, so the bytes may differ, and each is kept where its
    /// tree is proven to behave as before. A dropped `else` may let a hoist merge two copies of
    /// a statement, which counts as fewer of the forms the lift's idiom floors keep (an `.on(o)`
    /// written once): a tree whose item ends worse than in `text`
    /// ([`raw_animates::worse_trees`]) keeps its `else`s, and the other trees' are tried again
    /// from `text`. `text` stands where an item outside a tree, or a tree on the second try,
    /// would be worse.
    fn floored_elses(
        &self,
        text: String,
        (recompiled, checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        if redundant_else_candidates(&text).is_empty() {
            return (text, recompiled, checks);
        }
        let base = text.clone();
        let mut skip: BTreeSet<u16> = BTreeSet::new();
        let mut state = (text, recompiled, checks);
        for _ in 0..FLOORED_ELSE_TRIES {
            let (t, r, c) = self.proven_tails(state.0, (state.1, state.2), cache, &skip, true);
            let worse = raw_animates::worse_trees(&t, &base);
            if t == base || worse.as_ref().is_some_and(BTreeSet::is_empty) {
                return (t, r, c);
            }
            // Back to `base`, built again (the checks come from the cache). A build refused
            // here is the trial budget's, which ends the lift's ladder after these rounds.
            let Ok(rebuilt) = self.compile(&base) else {
                return (t, r, c);
            };
            let (checks, _) = self.check_all(&rebuilt, cache);
            state = (base.clone(), rebuilt, checks);
            match worse {
                Some(w) if !w.contains(&None) => skip.extend(w.into_iter().flatten()),
                _ => break,
            }
        }
        state
    }

    /// [`Self::common_tails`] on `text`, then (with `elses`) [`Self::redundant_elses`] on what
    /// the joins leave, then [`Self::never_loops`] where they changed it, round after round: a
    /// dropped `else` may leave a chain whose branches now end alike (a hoist) or a loop body
    /// that always leaves (v3.3 Wave 8B-1).
    fn final_tails_bytes(
        &self,
        mut text: String,
        recompiled: &RecompiledFile,
        elses: bool,
    ) -> String {
        for _ in 0..FINAL_TAIL_ROUNDS {
            let tailed = self.common_tails(text.clone(), recompiled, true);
            let flat = if elses {
                self.redundant_elses(tailed, recompiled)
            } else {
                tailed
            };
            if flat == text {
                break;
            }
            text = self.never_loops(flat, recompiled);
            if sims_antics::v2::trial_exhausted() {
                break;
            }
        }
        text
    }

    /// `text` with each `else` after a block that always leaves dropped, its statements written
    /// after the `if` (lint `redundant_else`'s fix, v3.3 Wave 8B-1), kept where the object
    /// builds `recompiled`'s bytes, then laid out again (the dropped braces leave the statements
    /// one level too deep). It runs after the joins, which read the `else` it drops (`if a { if
    /// b { .. } else { T } } else { T }`, written `if a && b`), with builds of its own: an
    /// object with many such `else`s, some in trees whose layout is pinned, bisects its way to
    /// every one that builds the same bytes, as `lint --fix` would.
    fn redundant_elses(&self, text: String, recompiled: &RecompiledFile) -> String {
        if !text.contains("} else {") {
            return text;
        }
        let flat = self.apply_verified_lint_fixes(
            text.clone(),
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_ast_only(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::REDUNDANT_ELSE)
                    .collect()
            },
            REDUNDANT_ELSE_PASSES,
            REDUNDANT_ELSE_BUILDS,
        );
        if flat == text {
            return flat;
        }
        format_v2_source_expanded(&flat).unwrap_or(flat)
    }

    /// `text` with each tail chain (an `if` chain ending in `else`, a `match` with a `_` arm)
    /// whose every branch ends in the same `return X;` written with that statement once after
    /// it, as lint `hoist_common_tail` asks (its byte-checked fix), kept where the object
    /// builds `recompiled`'s bytes: outermost first, a chain in a branch on the next round.
    /// The same rounds join what a hoist leaves: an `if` holding only an `if`
    /// (`collapsible_if`) or an `else` holding only one (`collapsible_else_if`); and a chain
    /// that writes a branch twice (v3.3 Wave 7E-2): an `if` holding only an `if`, both ending in
    /// the same `else` (`collapsible_duplicate_else`, `&&`), or adjacent arms with the same
    /// branch (`collapsible_same_arms`, `||`), where `joins` asks (the final rounds alone).
    pub(super) fn common_tails(
        &self,
        text: String,
        recompiled: &RecompiledFile,
        joins: bool,
    ) -> String {
        // A chain nested in a branch is hoisted the round after its parent, and the `if` a
        // hoist leaves joined the round after that: at most a round per chain and per join,
        // and a round that keeps nothing is the last.
        let rounds = 2 * (text.matches("} else {").count() + text.matches("_ => ").count()) + 1;
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                // The hoists alone build no trial for a join.
                if joins {
                    sims_antics_lint::lint_v2_common_tails(t, "decompiled.antics")
                } else {
                    sims_antics_lint::lint_v2_common_tail_hoists(t, "decompiled.antics")
                }
                .unwrap_or_default()
                .into_iter()
                .filter(|d| {
                    [
                        sims_antics_lint::HOIST_COMMON_TAIL,
                        sims_antics_lint::COLLAPSIBLE_IF,
                        sims_antics_lint::COLLAPSIBLE_ELSE_IF,
                    ]
                    .contains(&d.rule)
                        || joins
                            && [
                                sims_antics_lint::COLLAPSIBLE_DUPLICATE_ELSE,
                                sims_antics_lint::COLLAPSIBLE_SAME_ARMS,
                            ]
                            .contains(&d.rule)
                })
                .collect()
            },
            rounds,
            POLISH_FINAL_GATED_BUILDS,
        )
    }

    /// `text` with each `if x == a { } else if x == b { } else if x == c { }` chain on one
    /// place written as the `match` lint `collapsible_if_chain` asks for (its byte-checked
    /// fix), kept where the object builds `recompiled`'s bytes: outermost first, the chains
    /// in an arm (or in a chain whose `match` builds otherwise) on the next round.
    pub(super) fn match_chains(
        &self,
        text: String,
        recompiled: &RecompiledFile,
        build_budget: usize,
    ) -> String {
        if !text.contains("} else if ") {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_match_chains(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::COLLAPSIBLE_IF_CHAIN)
                    .collect()
            },
            MATCH_SPELLING_PASSES,
            build_budget,
        )
    }

    /// The final `text` with each BCON entry no tree of the file reads, among those the lift
    /// named itself (`eN` for entry `N`, which has no usable TRCN or STR# label:
    /// [`bcon_entries`]), named `_eN`: the slot is
    /// kept, and the name says nothing reads it by name. This is the rename `unused_decl`'s help
    /// asks for, so the lint reports none of them. It finds only what that rule finds, so an
    /// object whose semi-global library may read its private tables by number keeps its names.
    /// Names do not reach the built bytes, which a trial build confirms.
    pub(super) fn unread_bcon_entries(&self, text: String, recompiled: &RecompiledFile) -> String {
        use sims_antics_lint::{Applicability, LintFix, TextEdit, UNUSED_DECL};
        let line_starts = |t: &str| -> Vec<usize> {
            std::iter::once(0)
                .chain(t.match_indices('\n').map(|(i, _)| i + 1))
                .collect()
        };
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                let starts = line_starts(t);
                sims_antics_lint::lint_v2_ast_only(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == UNUSED_DECL)
                    .filter_map(|mut d| {
                        let name = d
                            .message
                            .strip_prefix("BCON entry `")?
                            .split('`')
                            .next()?
                            .to_owned();
                        let table: u16 = d
                            .message
                            .split("of table ")
                            .nth(1)?
                            .split(' ')
                            .next()?
                            .parse()
                            .ok()?;
                        // Only a name the lift gave: entry `i` of the table named `E{i}` (a
                        // label that reads `E7` sits at another index, or is refused).
                        let index: usize = name.strip_prefix('E')?.parse().ok()?;
                        let fallback = self.bcons.iter().any(|b| {
                            b.id == table && b.entries.get(index).is_some_and(|(n, _)| *n == name)
                        });
                        if !fallback || name != format!("E{index}") {
                            return None;
                        }
                        let at = starts.get(d.line.checked_sub(1)?)? + d.column.checked_sub(1)?;
                        if !t.get(at..)?.starts_with(&name) {
                            return None;
                        }
                        d.fix = Some(LintFix {
                            edits: vec![TextEdit {
                                start: at,
                                end: at,
                                replacement: "_".to_owned(),
                            }],
                            imports: Vec::new(),
                            applicability: Applicability::MachineApplicable,
                        });
                        Some(d)
                    })
                    .collect()
            },
            1,
            2,
        )
    }

    /// The final `text` with lint wave 3's spellings written: typed `std` constants
    /// (`untyped_engine_constant`), method forms (`prefer_method_syntax`) and `?`
    /// (`prefer_question_mark`), applied through the unified structured
    /// [`sims_antics_lint::LintFix`] engine and verified against `recompiled`'s exact bytes.
    pub(super) fn lint_spellings(&self, text: String, recompiled: &RecompiledFile) -> String {
        use sims_antics_lint::{LIFT_SPELLING_RULES, PREFER_STD_REL};
        let text = self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_spellings(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| LIFT_SPELLING_RULES.contains(&d.rule))
                    .collect()
            },
            LINT_SPELLING_PASSES,
            LINT_SPELLING_BUILDS,
        );
        // `prefer_std_rel` is a secondary proposal (its trials come after every other rule's),
        // so a file with many spellings may run out of passes before its turn: it gets passes
        // of its own once the others are written.
        if !text.contains(".try_get(") {
            return text;
        }
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_spellings(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == PREFER_STD_REL)
                    .collect()
            },
            LINT_SPELLING_PASSES,
            LINT_SPELLING_BUILDS,
        )
    }

    /// The final `text` in plainer Rust, where the object still builds to the bytes of
    /// `recompiled` (so every check stands):
    /// - a tree whose short name (its label in `snake_case`) is its own is called by it,
    ///   without the `_{id}` suffix (see [`Self::tree_renames`]);
    /// - `else { if f() {} }` is `else { let _ = f(); }`;
    /// - a named motive or skill cell is a field (`sim.motive.hunger`, `sim.skill.cooking`),
    ///   and a typed flag operation a method (`.set(..)`, `.clear(..)`, `.contains(..)`); see
    ///   [`cell_spellings`];
    /// - a `raw { }` block of builtins only is those builtins ([`raw_builtin_spellings`]);
    /// - in behavioral mode, a local without `#[slot(N)]` and an argument by name, per
    ///   function (see [`Self::keep_frame_groups`]);
    /// - `else { if .. }` holding the chain alone is `else if ..`;
    /// - `use` lines importing from one module are one braced line.
    ///
    /// Each kind is tried together, then in halves (the frame changes per tree first); the
    /// last two never change the bytes, but are checked the same way. Also returns, per tree,
    /// the raw statements the text no longer writes raw.
    /// `text` with its typed flag operations written as methods (`.set(..)`, `.clear(..)`,
    /// `.contains(..)`) where the object still builds `recompiled`'s bytes; one group per
    /// place: a place v2 types as `i16` (not `bitflags`, such as an `i16` local) refuses every
    /// method. `world.expansions` and `wall_placement` are lenient engine `bitflags` words,
    /// which take methods. A step of [`Self::polish`], and run again on a text the last lint
    /// pass changed (a constant it names may be the flag a method needs).
    pub(super) fn flag_methods(&self, text: String, recompiled: &RecompiledFile) -> String {
        let tables: BTreeSet<&str> = self.bcons.iter().map(|b| b.label.as_str()).collect();
        let mut places: BTreeMap<String, Vec<Rewrite>> = BTreeMap::new();
        for (place, r) in cell_spellings(&text, &tables) {
            if let Some(place) = place {
                places.entry(place).or_default().push(r);
            }
        }
        if places.is_empty() {
            return text;
        }
        let groups: Vec<Vec<Rewrite>> = places.into_values().collect();
        let ok =
            |g: &[Vec<Rewrite>]| self.same_bytes(&apply_groups(&text, g), &recompiled.iff_bytes);
        let kept = keep_joint(&groups, &ok, POLISH_CELL_BUILDS);
        apply_groups(&text, &kept)
    }

    /// Replaces `raw { }` blocks of builtins only with those builtins (pairing refused blocks
    /// with `keep_layout` when that keeps `recompiled`'s bytes) and returns `(text, raw_spelled)`.
    pub(super) fn polish_raw_builtins(
        &self,
        text: &str,
        recompiled: &RecompiledFile,
    ) -> (String, BTreeMap<u16, usize>) {
        let mut raw_spelled: BTreeMap<u16, usize> = BTreeMap::new();
        let mut text = self.raw_builtin_blocks(text, recompiled, &mut raw_spelled);
        for _ in 0..POLISH_RAW_LOCAL_PASSES {
            let blocks = raw_blocks_naming_local(&text);
            if blocks == 0 {
                break;
            }
            let before = text.clone();
            text = self.raw_local_blocks(text, recompiled, &mut raw_spelled);
            // A lint run tries at least `LAYOUT_BUDGET` blocks alone, so with no more blocks
            // than that it tried every one, and a further run would try those it refused.
            if text == before
                || blocks <= sims_antics_lint::LAYOUT_BUDGET
                || sims_antics::v2::trial_exhausted()
            {
                break;
            }
        }
        (text, raw_spelled)
    }

    /// The blocks [`raw_builtin_spellings`] spells, as [`Self::polish_raw_builtins`] writes
    /// them; adds the raw statements each tree loses to `raw_spelled`.
    fn raw_builtin_blocks(
        &self,
        text: &str,
        recompiled: &RecompiledFile,
        raw_spelled: &mut BTreeMap<u16, usize>,
    ) -> String {
        let same = |t: &str| self.same_bytes(t, &recompiled.iff_bytes);
        let raws = raw_builtin_spellings(text, &self.guid_consts);
        if raws.is_empty() {
            return text.to_owned();
        }
        let rewrites =
            |r: &[(Rewrite, usize)]| -> Vec<Rewrite> { r.iter().map(|(w, _)| w.clone()).collect() };
        let ok = |r: &[(Rewrite, usize)]| same(&apply_rewrites(text, &rewrites(r)));
        let mut kept = keep_joint(&raws, &ok, POLISH_RAW_BUILDS);
        // A block refused alone may be the last that keeps its tree's layout (a raw block
        // keeps the backend pass off the tree): it goes with `keep_layout` added to the
        // tree's `#[bhav(..)]`, which keeps the layout as the block did.
        let pinned: Vec<Vec<(Rewrite, usize)>> = raws
            .iter()
            .filter(|(w, _)| !kept.iter().any(|(k, _)| k.range == w.range))
            .filter_map(|(w, n)| {
                let pin = keep_layout_pin(text, w.range.start)?;
                Some(vec![(w.clone(), *n), (pin, 0)])
            })
            .collect();
        if !pinned.is_empty() {
            let with = |g: &[Vec<(Rewrite, usize)>]| {
                let mut all = kept.clone();
                all.extend(g.iter().flatten().cloned());
                ok(&unique_rewrites(all))
            };
            let more = keep_joint(&pinned, &with, POLISH_LAYOUT_BUILDS);
            kept = unique_rewrites(kept.into_iter().chain(more.into_iter().flatten()).collect());
        }
        for (w, n) in &kept {
            if let Some(id) = tree_id_before(text, w.range.start) {
                *raw_spelled.entry(id).or_default() += n;
            }
        }
        apply_rewrites(text, &rewrites(&kept))
    }

    /// The raw blocks naming a frame word `local[N]` that [`raw_builtin_spellings`] does not
    /// spell (a store to `stack_obj.attr[N]` or from `sim.attr[N]`, which the locals pass
    /// left raw in a tree it blamed as a whole), as lint `manual_raw_has_builtin` spells them
    /// ([`sims_antics_lint::lint_v2_raw_local_blocks`]), where the file builds `recompiled`'s
    /// bytes. Adds the raw statements each tree loses to `raw_spelled`.
    fn raw_local_blocks(
        &self,
        text: String,
        recompiled: &RecompiledFile,
        raw_spelled: &mut BTreeMap<u16, usize>,
    ) -> String {
        use sims_antics_lint::{Applicability, LintFix, MANUAL_RAW_HAS_BUILTIN};
        let found = sims_antics_lint::lint_v2_raw_local_blocks(&text, "decompiled.antics")
            .unwrap_or_default();
        let fixes: Vec<&LintFix> = found
            .iter()
            .filter(|d| d.rule == MANUAL_RAW_HAS_BUILTIN)
            .filter_map(|d| d.fix.as_ref())
            .filter(|f| f.applicability == Applicability::MachineApplicable)
            .collect();
        let fixes: Vec<LintFix> = sims_antics_lint::select_non_overlapping_fixes(&fixes)
            .into_iter()
            .cloned()
            .collect();
        if fixes.is_empty() {
            return text;
        }
        let apply = |batch: &[LintFix]| {
            let refs: Vec<&LintFix> = batch.iter().collect();
            sims_antics_lint::apply_fix_plan_raw(&text, &refs)
                .ok()
                .map(|p| p.source)
        };
        let ok = |batch: &[LintFix]| {
            apply(batch).is_some_and(|t| self.same_bytes(&t, &recompiled.iff_bytes))
        };
        let kept = keep_joint(&fixes, &ok, POLISH_RAW_BUILDS);
        let Some(spelled) = apply(&kept) else {
            return text;
        };
        // One native statement (ending in `;`) per raw statement; a `keep_layout` pin has none.
        for edit in kept.iter().flat_map(|f| &f.edits) {
            if let Some(id) = tree_id_before(&text, edit.start) {
                *raw_spelled.entry(id).or_default() += edit.replacement.matches(';').count();
            }
        }
        spelled
    }

    /// `text` with the engine cells lint `untyped_engine_field` names by their names, where
    /// the file builds `recompiled`'s bytes.
    fn engine_field_names(&self, text: String, recompiled: &RecompiledFile) -> String {
        self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_engine_fields(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::UNTYPED_ENGINE_FIELD)
                    .collect()
            },
            1,
            POLISH_CELL_BUILDS,
        )
    }

    pub(super) fn polish(
        &self,
        text: String,
        recompiled: &RecompiledFile,
    ) -> (String, BTreeMap<u16, usize>) {
        self.refresh_incremental_base(&text, &recompiled.iff_bytes);
        let same = |t: &str| self.same_bytes(t, &recompiled.iff_bytes);
        let mut text = text;
        // Engine cells lint `untyped_engine_field` names only once lint wave 3 typed what they
        // are used with (a flag test against an `ObjectFlags` constant), where the name keeps
        // the bytes.
        text = self.engine_field_names(text, recompiled);
        let renames = self.tree_renames(&text);
        if !renames.is_empty() {
            let base = text.clone();
            let ok = |r: &[(String, String)]| same(&apply_renames(&base, r));
            let kept = keep_joint(&renames, &ok, POLISH_NAME_BUILDS);
            if !kept.is_empty() {
                text = apply_renames(&text, &kept);
                // A label the new name spells is the one the compiler gives it.
                for t in &self.trees {
                    if kept
                        .iter()
                        .any(|(old, new)| *old == t.ident && *new == t.label)
                    {
                        let attr = format!("#[bhav(id = {}, label = \"{}\", ", t.id, t.label);
                        let plain = format!("#[bhav(id = {}, ", t.id);
                        let dropped = text.replacen(&attr, &plain, 1);
                        if dropped != text && same(&dropped) {
                            text = dropped;
                        }
                    }
                }
            }
        }
        // Before `else if`: `else { let _ = f(); }` is the plainer form of `else if f() {}`.
        let discards = empty_if_calls(&text);
        if !discards.is_empty() {
            let base = text.clone();
            let ok = |d: &[Rewrite]| same(&apply_rewrites(&base, d));
            let kept = keep_joint(&discards, &ok, POLISH_DISCARD_BUILDS);
            text = apply_rewrites(&text, &kept);
        }
        // `if f() { A } else { A }` as `let _ = f(); A` where it builds the same (both of the
        // call's exits reach one copy of `A`), outermost first, then the twins inside.
        let mut twins_refused = BTreeSet::new();
        for _ in 0..MATCH_SPELLING_PASSES {
            let twins = if_twin_calls(&text, &twins_refused);
            if twins.is_empty() {
                break;
            }
            let base = text.clone();
            let ok = |d: &[Rewrite]| same(&apply_rewrites(&base, d));
            let kept = keep_joint(&twins, &ok, POLISH_TWIN_BUILDS);
            for t in &twins {
                if !kept.iter().any(|k| k.range == t.range) {
                    twins_refused.insert(text[t.range.clone()].to_owned());
                }
            }
            text = apply_rewrites(&text, &kept);
        }
        // `loop { if c { break; } .. }` as `while !c { .. }`: one test node either way. The
        // replaced ranges never overlap, a nested loop's included.
        let heads = loop_head_whiles(&text);
        if !heads.is_empty() {
            let base = text.clone();
            let ok = |d: &[Rewrite]| same(&apply_rewrites(&base, d));
            let kept = keep_joint(&heads, &ok, POLISH_WHILE_BUILDS);
            text = apply_rewrites(&text, &kept);
        }
        // Motive and skill cells by name: tried together, then in halves (reading the same
        // cell by name in one place and by number in another may lower otherwise).
        let tables: BTreeSet<&str> = self.bcons.iter().map(|b| b.label.as_str()).collect();
        let cells: Vec<Rewrite> = cell_spellings(&text, &tables)
            .into_iter()
            .filter_map(|(place, r)| place.is_none().then_some(r))
            .collect();
        if !cells.is_empty() {
            let base = text.clone();
            let ok = |c: &[Rewrite]| same(&apply_rewrites(&base, c));
            let kept = keep_joint(&cells, &ok, POLISH_CELL_BUILDS);
            text = apply_rewrites(&text, &kept);
        }
        text = self.flag_methods(text, recompiled);
        // `raw { }` blocks of builtins only, as the builtins.
        let (next_text, raw_spelled) = self.polish_raw_builtins(&text, recompiled);
        // A block written as its statements may hold an engine cell by number
        // (`stack_obj.data[29]`), which takes its name as the others did.
        text = if raw_spelled.is_empty() {
            next_text
        } else {
            self.engine_field_names(next_text, recompiled)
        };
        // The GUID constants kept for a spelling the step refused.
        text = clear_unused_guid_consts(&text, &self.guid_consts, &[]);
        // `if let Some(v) = globals::f()` and `let Some(v) = globals::f() else { .. };`, one
        // statement at a time.
        let if_lets = if_let_spellings(&text);
        if !if_lets.is_empty() {
            let base = text.clone();
            let ok = |g: &[Vec<Rewrite>]| same(&apply_groups(&base, g));
            // A binding takes a frame word, which a tree whose header fixes its locals may
            // not have: one build of every statement at once, with the counts left out,
            // names each such tree (parts of them when one statement keeps that from
            // building). Its statements are tried after the others, so a file
            // with many refusals still reaches the ones that build. They get the builds the
            // others left (all of them when every statement is in such a tree, which is the
            // single search over every statement), and at least `POLISH_IF_LET_SHORT_BUILDS`.
            let short = self.short_of_locals(&base, &if_lets, POLISH_IF_LET_CENSUS_BUILDS);
            let (later, first): (Vec<_>, Vec<_>) = if_lets.into_iter().partition(|g| {
                g.first()
                    .and_then(|r| tree_id_at(&base, r.range.start))
                    .is_some_and(|id| short.contains(&id))
            });
            let mut budget = POLISH_IF_LET_BUILDS;
            let kept = keep_joint_onto(Vec::new(), &first, &ok, &mut budget);
            let mut budget = budget.max(POLISH_IF_LET_SHORT_BUILDS);
            let kept = keep_joint_onto(kept, &later, &ok, &mut budget);
            text = apply_groups(&text, &kept);
        }
        // Behavioral mode: locals without `#[slot]`, then arguments by name. Every function's
        // change is tried at once; a function's is kept when its own tree builds the same
        // bytes and the lint reports nothing new on its lines (an unpinned local is linted,
        // a pinned one never is). The file must then build the same bytes and lint nothing
        // new; else the kept ones are tried together, then in halves. A text linted once is
        // not linted again (the second pass starts from the first one's last text).
        if self.behavioral {
            let lints = std::cell::RefCell::new(Vec::new());
            let passes: [fn(&str) -> Vec<FrameGroup>; 2] = [unpinned_locals, named_params];
            for pass in passes {
                let groups = pass(&text);
                if groups.is_empty() {
                    continue;
                }
                let kept = self.keep_frame_groups(&text, groups, recompiled, &lints);
                let rewrites: Vec<Rewrite> = kept.into_iter().flat_map(|g| g.rewrites).collect();
                text = apply_rewrites(&text, &rewrites);
            }
        }
        text = self.apply_verified_lint_fixes(
            text,
            recompiled,
            |t| {
                sims_antics_lint::lint_v2_ast_only(t, "decompiled.antics")
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|d| d.rule == sims_antics_lint::COLLAPSIBLE_ELSE_IF)
                    .collect()
            },
            1,
            1,
        );
        // Consecutive sibling `if c1 { X } if c2 { X }` diverging guards -> `if c1 || c2 { X }`.
        // Return guards run before loop jumps so an ineligible `break`/`continue` chain cannot
        // exhaust `keep_joint`'s build budget and drop return guard collapses in the same file.
        for returns_only in [true, false] {
            let guards = guard_chain_spellings(&text, returns_only);
            if !guards.is_empty() {
                let base = text.clone();
                let ok = |g: &[Rewrite]| same(&apply_rewrites(&base, g));
                let kept = keep_joint(&guards, &ok, POLISH_RAW_BUILDS);
                text = apply_rewrites(&text, &kept);
            }
        }
        // Nested single-statement `if a { if b { X } }` (no `else`) -> `if a && b { X }`.
        let mut nested_refused = BTreeSet::new();
        for _ in 0..MATCH_SPELLING_PASSES {
            let nested = nested_if_spellings(&text, &nested_refused);
            if nested.is_empty() {
                break;
            }
            let base = text.clone();
            let ok = |n: &[Rewrite]| same(&apply_rewrites(&base, n));
            let kept = keep_joint(&nested, &ok, POLISH_RAW_BUILDS);
            for n in &nested {
                if !kept.iter().any(|k| k.range == n.range) {
                    nested_refused.insert(text[n.range.clone()].to_owned());
                }
            }
            text = apply_rewrites(&text, &kept);
        }
        // `if` chains on one operand as `match`, outermost first, then the ones inside (also
        // inside a chain whose `match` builds otherwise).
        text = self.match_chains(text, recompiled, POLISH_RAW_BUILDS);
        // A `match`'s `_` arm opening with `assert!(x == K)` on its scrutinee, as the arm `K`
        // and `_ => panic!()` (Wave 6F-2): before the inline selectors, so the promoted arm
        // takes part in their fold.
        // Each round takes the outermost `match`es; one nested in a promoted arm comes next.
        let mut promote_refused = BTreeSet::new();
        for _ in 0..PROMOTED_ASSERT_ROUNDS {
            let promoted = outermost_disjoint(&text, promoted_assert_arms(&text), &promote_refused);
            if promoted.is_empty() {
                break;
            }
            let base = text.clone();
            let ok = |p: &[Rewrite]| same(&apply_rewrites(&base, p));
            let kept = keep_joint(&promoted, &ok, POLISH_RAW_BUILDS);
            for p in &promoted {
                if !kept.iter().any(|k| k.range == p.range) {
                    promote_refused.insert(text[p.range.clone()].to_owned());
                }
            }
            text = apply_rewrites(&text, &kept);
        }
        // Structurally isomorphic `if`/`else if`/`else` and `match` arms differing only in one
        // compile-time operand of their first statement -> that statement with an inline
        // `if` / `match` operand + the shared body once, outermost first, byte-verified. Only confirmed standalone failing singletons (keyed by
        // enclosing scope + per-scope occurrence + snippet) are recorded in `const_refused`,
        // so budget-deferred candidates and combination failures can still compete on a later pass.
        let mut const_refused = BTreeSet::new();
        for _ in 0..INLINE_SELECTOR_PASSES {
            let folds = inline_selector_spellings(&text, &const_refused);
            if folds.is_empty() {
                break;
            }
            let base = text.clone();
            let ok = |f: &[InlineSelectorCandidate]| {
                let rws: Vec<Rewrite> = f.iter().map(|c| c.rewrite.clone()).collect();
                same(&apply_rewrites(&base, &rws))
            };
            let (kept, rejected) = keep_joint_tracked(&folds, &ok, POLISH_INLINE_SELECTOR_BUILDS);
            let mut added_refused = false;
            for r in &rejected {
                if const_refused.insert(r.key.clone()) {
                    added_refused = true;
                }
            }
            if kept.is_empty() && !added_refused {
                break;
            }
            let kept_rewrites: Vec<Rewrite> = kept.into_iter().map(|c| c.rewrite).collect();
            text = apply_rewrites(&text, &kept_rewrites);
        }
        // Phase 1 byte-identical zero-`temp` passes (active in both strict and behavioral modes):
        // runs after `guard_chain_spellings`, `match_spellings`, and `inline_selector_spellings` so
        // guard chains are already collapsed and unified inline operands / `match` arms fold too.
        text = self.polish_zero_temp(text, recompiled);
        let grouped = group_imports(&text);
        if grouped != text && same(&grouped) {
            text = grouped;
        }
        (text, raw_spelled)
    }

    /// The groups of `groups` that keep `text` building the bytes of `recompiled` and add no
    /// lint diagnostic (see [`Self::polish`]).
    fn keep_frame_groups(
        &self,
        text: &str,
        groups: Vec<FrameGroup>,
        recompiled: &RecompiledFile,
        lints: &std::cell::RefCell<Vec<(String, Option<LintCounts>)>>,
    ) -> Vec<FrameGroup> {
        let diagnostics = |t: &str| -> Option<LintCounts> {
            if let Some((_, counts)) = lints.borrow().iter().find(|(linted, _)| linted == t) {
                return counts.clone();
            }
            let counts = lint_memo::lint_full(t).ok().map(|found| {
                let mut out = LintCounts::new();
                for d in found {
                    if sims_antics_lint::gates_lift_rewrites(d.rule) {
                        *out.entry((d.rule, d.line, d.message)).or_insert(0) += 1;
                    }
                }
                out
            });
            lints.borrow_mut().push((t.to_owned(), counts.clone()));
            counts
        };
        let Some(before) = diagnostics(text) else {
            return Vec::new();
        };
        // The lines of the diagnostics `t` has that `text` does not (the rewrites keep every
        // line where it is); `None` when `t` does not lint.
        let new_lines = |t: &str| -> Option<BTreeSet<usize>> {
            Some(
                diagnostics(t)?
                    .into_iter()
                    .filter(|(k, n)| before.get(k).is_none_or(|b| n > b))
                    .map(|((_, line, _), _)| line)
                    .collect(),
            )
        };
        let apply = |g: &[FrameGroup]| {
            let all: Vec<Rewrite> = g.iter().flat_map(|g| g.rewrites.iter().cloned()).collect();
            apply_rewrites(text, &all)
        };
        let ok = |g: &[FrameGroup]| {
            let t = apply(g);
            self.same_bytes(&t, &recompiled.iff_bytes)
                && new_lines(&t).is_some_and(|l| l.is_empty())
        };
        let all = apply(&groups);
        let likely: Vec<FrameGroup> = match (self.compile(&all), new_lines(&all)) {
            (Ok(built), Some(lines))
                if built.iff_bytes == recompiled.iff_bytes && lines.is_empty() =>
            {
                return groups;
            }
            (Ok(built), Some(lines)) => groups
                .iter()
                .filter(|g| {
                    let same_tree = match (recompiled.trees.get(&g.tree), built.trees.get(&g.tree))
                    {
                        (Some(a), Some(b)) => same_tree_bytes(a, b),
                        _ => false,
                    };
                    same_tree && !lines.iter().any(|l| g.lines.contains(l))
                })
                .cloned()
                .collect(),
            _ => groups,
        };
        if likely.is_empty() {
            return likely;
        }
        if ok(&likely) {
            return likely;
        }
        keep_joint(&likely, &ok, POLISH_FRAME_BUILDS)
    }
}

/// The `raw { }` blocks of `text` that name a frame word `local[N]`.
pub(super) fn raw_blocks_naming_local(text: &str) -> usize {
    use sims_antics::v2::lexer::{TokenKind, tokenize};
    tokenize(text).map_or(0, |tokens| {
        tokens
            .iter()
            .filter(|t| matches!(&t.kind, TokenKind::RawBlock(body) if body.contains("local[")))
            .count()
    })
}

/// The note the lift writes after an `extern` fn whose library tree takes arguments in temps
/// (`// N argument(s), passed in temps`).
const TEMP_ARGS_NOTE: &str = " argument(s), passed in temps";

/// `text` with each `extern` declaration's temps note dropped where the declaration already
/// says what it notes (v3.3 Wave 8B-1): a tree that takes no argument, or one whose every
/// argument the declaration spells as a `#[temp(k)]` parameter. The note stays where temps the
/// declaration does not spell remain. A comment builds no byte.
pub(super) fn settled_temp_arg_notes(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| {
            let body = line.trim_end_matches(['\n', '\r']);
            let Some((decl, count)) = body
                .strip_suffix(TEMP_ARGS_NOTE)
                .and_then(|head| head.rfind("; // ").map(|at| (&head[..at], &head[at + 5..])))
            else {
                return line.to_owned();
            };
            let settled = count
                .parse::<usize>()
                .is_ok_and(|count| decl.matches("#[temp(").count() >= count);
            if !settled || !decl.trim_start().starts_with("#[") || !decl.contains("fn ") {
                return line.to_owned();
            }
            format!("{decl};{}", &line[body.len()..])
        })
        .collect()
}

/// `text` with `mut` on each `let` the compiler's mutability rule asks it of
/// (`sims_antics::v2::analysis::file_mutability_violations`): `None` when it asks for none, or
/// when the text does not parse. Adding `mut` changes no built byte, so a candidate the lift
/// writes builds where it would without the rule.
pub(super) fn with_needed_mut(text: &str) -> Option<String> {
    let file = sims_antics::v2::parser::parse_v2_file(text).ok()?;
    let found = sims_antics::v2::analysis::file_mutability_violations(&file);
    if found.is_empty() {
        return None;
    }
    // Each token with its byte range (a span's column is no byte offset).
    let (tokens, ranges): (Vec<_>, Vec<_>) = sims_antics::v2::lexer::tokenize_byte_ranges(text)
        .ok()?
        .into_iter()
        .unzip();
    let mut inserts = std::collections::BTreeSet::new();
    for v in found {
        let Some(first) = tokens.iter().position(|t| t.span == v.let_span) else {
            continue;
        };
        // A pinned `let` starts at its attributes: `#[slot(0)] let x: i16;`.
        let Some(kw) = tokens[first..].iter().position(
            |t| matches!(&t.kind, sims_antics::v2::lexer::TokenKind::Ident(w) if w == "let"),
        ) else {
            continue;
        };
        let Some(name) = tokens.get(first + kw + 1) else {
            continue;
        };
        if !matches!(&name.kind, sims_antics::v2::lexer::TokenKind::Ident(w) if *w == v.name) {
            continue;
        }
        let at = ranges[first + kw + 1].start;
        if text[at..].starts_with(&v.name) {
            inserts.insert(at);
        }
    }
    if inserts.is_empty() {
        return None;
    }
    let mut out = text.to_owned();
    for at in inserts.into_iter().rev() {
        out.insert_str(at, "mut ");
    }
    Some(out)
}

/// The most rounds [`Model::narrow_contexts`] narrows in: a callee, then its callers, up the
/// call graph.
const NARROW_CONTEXT_ROUNDS: usize = 4;

/// The most rounds [`Model::final_common_tails`] proves behavioral candidates in: a hoist,
/// the join it exposes, and the hoist the join exposes in turn.
const BEHAVIORAL_TAIL_ROUNDS: usize = 4;

/// The rules [`Model::final_common_tails`]' proven rounds let report more: a hoist may leave a
/// join (`collapsible_if`, `collapsible_else_if`) its tree reports anew, and a join may leave
/// another (two `else`s or arms now alike), which the next rounds settle.
const TAIL_UNGATED: [&str; 4] = [
    sims_antics_lint::COLLAPSIBLE_IF,
    sims_antics_lint::COLLAPSIBLE_ELSE_IF,
    sims_antics_lint::COLLAPSIBLE_DUPLICATE_ELSE,
    sims_antics_lint::COLLAPSIBLE_SAME_ARMS,
];

/// The tries [`Model::floored_elses`] takes: all its trees, then those no worse.
const FLOORED_ELSE_TRIES: usize = 2;

/// The tree `fix`'s first edit starts in: that of the last token of `text` at or before it,
/// a token on an earlier line by its line alone. `None` where a token on the edit's line has
/// no byte offset (a line with a non-ASCII character), as it may be that tree's.
pub(super) fn fix_tree(text: &str, fix: &sims_antics_lint::LintFix) -> Option<u16> {
    let at = fix.edits.first()?.start;
    let line = text.get(..at)?.matches('\n').count() + 1;
    let tokens = sims_antics::v2::lexer::tokenize(text).ok()?;
    let offsets = TokenOffsets::new(text);
    let trees = token_trees(&tokens);
    let mut last = None;
    for (t, tree) in tokens.iter().zip(&trees) {
        if t.span.line > line {
            break;
        }
        if t.span.line == line {
            match offsets.of(t) {
                Some(o) if o > at => break,
                Some(_) => {}
                None => return None,
            }
        }
        last = Some(*tree);
    }
    last.flatten()
}

/// The `redundant_else` rewrites of `text` as the lint proposes them, untried (v3.3 Wave 8D),
/// none overlapping another (each deletes only an `else`'s braces, so a nested pair applies
/// together).
pub(super) fn redundant_else_candidates(text: &str) -> Vec<sims_antics_lint::LintFix> {
    let diags = sims_antics_lint::lint_v2_ast_only(text, "decompiled.antics").unwrap_or_default();
    let fixes: Vec<&sims_antics_lint::LintFix> = diags
        .iter()
        .filter(|d| d.rule == sims_antics_lint::REDUNDANT_ELSE)
        .filter_map(|d| d.fix.as_ref())
        .collect();
    sims_antics_lint::select_non_overlapping_fixes(&fixes)
        .into_iter()
        .cloned()
        .collect()
}

/// The `hoist_common_tail`, `collapsible_if`, `collapsible_else_if`,
/// `collapsible_duplicate_else` and `collapsible_same_arms` rewrites of `text` as the lint
/// proposes them, untried ([`sims_antics_lint::lint_v2_common_tail_candidates`]),
/// none overlapping another.
pub(super) fn common_tail_candidates(text: &str) -> Vec<sims_antics_lint::LintFix> {
    let diags = sims_antics_lint::lint_v2_common_tail_candidates(text, "decompiled.antics")
        .unwrap_or_default();
    let fixes: Vec<&sims_antics_lint::LintFix> =
        diags.iter().filter_map(|d| d.fix.as_ref()).collect();
    sims_antics_lint::select_non_overlapping_fixes(&fixes)
        .into_iter()
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::with_needed_mut;

    #[test]
    fn needed_mut_lands_on_the_name_after_a_multibyte_comment() {
        // The comment's bytes count in a span's column: `mut` goes by byte range.
        let text = "#[derive(Default)]\nstruct A { a: i16 }\nimpl Object for A {\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_6F30;\n}\nimpl A {\n    #[bhav(id = 4096)]\n    fn f(&mut self) -> bool {\n        /* \u{161}\u{161} */ let x = 1; x = 2; self.a = x;\n        true\n    }\n}\n";
        let out = with_needed_mut(text).expect("x needs mut");
        assert!(
            out.contains("/* \u{161}\u{161} */ let mut x = 1; x = 2;"),
            "{out}"
        );
    }
}
