//! `cursor_handle`, the behavioral lift's own rule: the object the cursor (`stack_obj`) holds,
//! read under a name. A handle is the cursor under a name (`sims_antics::v2::cursor`), so each
//! rewrite builds the same nodes wherever the handle's reads all come before the cursor next
//! moves (no save and restore): the proposal is kept where the object builds the same bytes.
//!
//! A body is cut into stretches that nothing in moves the cursor; each stretch's reads (with
//! those of the value of the move that ends it, read before it moves) are written with the
//! name of what put the object there:
//! - `stack_obj = E;` becomes `let obj: Object = E;`;
//! - a handle the source binds (`let o: Object = ..;`, a `#[stack_obj]` parameter) names
//!   the reads its stretch still spells `stack_obj`;
//! - a move that names nothing (a `SetToNext` step, a spawn, the start of a moving loop's
//!   body) is named by a handle of the cursor, `let obj: Object = stack_obj;`, where that
//!   takes at least two reads;
//! - a guard on a builtin that leaves what it finds or makes in the cursor
//!   (`find_best_object(..)`, `CreateObject::..spawn_into_stack()`) is folded into the
//!   `Some(obj: Object)` pattern its reads then name: `if !P { return ..; }` before them
//!   becomes `let Some(obj: Object) = P else { return ..; };`, and `if P { .. }` around them
//!   `if let Some(obj: Object) = P { .. }`, from one read on. A spawn is written `.spawn()`,
//!   whose `Some(obj)` is the handle unannotated (v3.3 Wave 8A-2).
//!
//! A tree entered with an object it reads before moving the cursor takes it as a
//! `#[stack_obj] obj: Object` parameter, where its in-file callers pass a handle (or each
//! `stack_obj` they then pass is in a stretch a later pass names): a call of a tree never moves
//! the caller's cursor, and the callee's frame starts with it.

use super::*;
use sims_antics::v2::ast::AbiParamSlot;
use sims_antics::v2::cursor::{self, CURSOR};
use sims_antics::v2::lexer::TokenKind as K;

/// What put the object the cursor holds at the start of a stretch.
#[derive(Debug, Clone)]
enum Holder {
    /// A move that names nothing, or the start of a body: a handle of the cursor may name it.
    Unnamed,
    /// `stack_obj = E;` at `span` (its `stack_obj` at byte `at`): written `let obj: Object = E;`.
    Assigned { span: Span, at: usize },
    /// A handle the source binds.
    Named(String),
    /// A guard on a cursor builtin at `span` that the stretch's reads may fold into a
    /// `Some(obj: Object)` pattern: the stretch after `if !P { .. }` (`let_else`), or the
    /// start of `if P { .. }`'s block.
    Guarded { span: Span, let_else: bool },
}

/// A call of a tree in a body: the callee, the call's span, and where a `#[stack_obj]`
/// argument would go (its byte offset, and whether a `, ` goes before it).
type NotedCall = (String, Span, Option<(usize, bool)>);

/// A call of one of the file's trees: where a `#[stack_obj]` argument would go.
struct CallSite {
    callee: String,
    /// The span of the call's callee (or receiver), which tells one call from another.
    key: Span,
    /// The byte offset of the call's `)`, and whether it already has arguments; `None` where
    /// the call's text is not the plain one-line form.
    at: Option<(usize, bool)>,
    /// The handle the stretch binds, which the argument is then; else `stack_obj`.
    pass: Option<String>,
    /// Whether the stretch is or will be named, so that a `stack_obj` argument is renamed in a
    /// later pass.
    covered: bool,
}

/// The reads of a body's first stretch (the object it is entered with), and where a handle
/// of the cursor naming them goes.
#[derive(Default)]
struct Entry {
    reads: Vec<Span>,
    insert: Option<(usize, String)>,
}

/// One walk of a body.
struct Walk<'a> {
    name: &'a str,
    moving_fns: &'a cursor::MovingFns,
    trees: &'a BTreeSet<String>,
    proposals: Vec<(Span, Vec<TextEdit>)>,
    calls: Vec<CallSite>,
    entry: Entry,
}

impl FileLinter<'_> {
    /// `cursor_handle` (proposed only in its mode): the rewrites of each tree and hook body,
    /// then each tree's `#[stack_obj]` parameter (or a handle of the cursor naming the object
    /// it is entered with), each kept where the object builds the same bytes.
    pub(super) fn cursor_handles(&mut self, members: &[ObjectMember]) {
        let Some(params) = cursor::params_in_unresolved_source(self.source) else {
            return;
        };
        let Some(name) = self.file_handle_name(members) else {
            return;
        };
        let trees: BTreeSet<String> = members
            .iter()
            .filter_map(|m| match m {
                ObjectMember::Tree(t) => Some(t.ident.clone()),
                _ => None,
            })
            .collect();
        let mut proposals: Vec<(Span, Vec<TextEdit>)> = Vec::new();
        let mut calls: Vec<CallSite> = Vec::new();
        // Each tree without a `#[stack_obj]` parameter: its index, entry and parameter list.
        let mut entries: Vec<(usize, Entry)> = Vec::new();
        for (idx, m) in members.iter().enumerate() {
            let (body, start, entry) = match m {
                ObjectMember::Tree(t) => {
                    match t.params.iter().find(|p| p.slot == AbiParamSlot::StackObj) {
                        Some(p) => (&t.body, Holder::Named(p.name.clone()), false),
                        None => (&t.body, Holder::Unnamed, true),
                    }
                }
                ObjectMember::ImplObject(i) => {
                    for h in &i.hooks {
                        if self.binds_other(&h.body, &name) {
                            continue;
                        }
                        let mut w = Walk {
                            name: &name,
                            moving_fns: params.moving_fns(),
                            trees: &trees,
                            proposals: Vec::new(),
                            calls: Vec::new(),
                            entry: Entry::default(),
                        };
                        self.walk_list(&mut w, &h.body, Some(Holder::Unnamed), true);
                        self.entry_handle(&mut w);
                        proposals.append(&mut w.proposals);
                        self.body_calls(&h.body, &trees, w.calls, &mut calls);
                    }
                    continue;
                }
                ObjectMember::Interaction(i) => {
                    self.calls_outside(&i.run_body, &trees, &mut calls);
                    if let Some(g) = &i.guard
                        && let sims_antics::v2::ast::GuardBody::Block(b) = &g.kind
                    {
                        self.calls_outside(b, &trees, &mut calls);
                    }
                    continue;
                }
                ObjectMember::Functional(f) => {
                    self.calls_outside(&f.body, &trees, &mut calls);
                    if let Some(g) = &f.guard
                        && let sims_antics::v2::ast::GuardBody::Block(b) = &g.kind
                    {
                        self.calls_outside(b, &trees, &mut calls);
                    }
                    continue;
                }
                ObjectMember::Fn(f) => {
                    self.calls_outside(&f.body, &trees, &mut calls);
                    continue;
                }
                _ => continue,
            };
            let ObjectMember::Tree(t) = m else {
                continue;
            };
            if self.binds_other(body, &name)
                || t.params
                    .iter()
                    .any(|p| p.name == name && p.slot != AbiParamSlot::StackObj)
            {
                // Its calls still count against a callee's parameter.
                self.calls_outside(body, &trees, &mut calls);
                continue;
            }
            let mut w = Walk {
                name: &name,
                moving_fns: params.moving_fns(),
                trees: &trees,
                proposals: Vec::new(),
                calls: Vec::new(),
                entry: Entry::default(),
            };
            self.walk_list(&mut w, body, Some(start), entry);
            proposals.append(&mut w.proposals);
            self.body_calls(body, &trees, w.calls, &mut calls);
            if entry && !w.entry.reads.is_empty() {
                entries.push((idx, w.entry));
            }
        }
        // The strict lift names a spawn's object alone: no entry handle or parameter.
        if self.spawn_handles_only {
            entries.clear();
        }
        for (idx, entry) in entries {
            let ObjectMember::Tree(t) = &members[idx] else {
                continue;
            };
            let sites: Vec<&CallSite> = calls.iter().filter(|c| c.callee == t.ident).collect();
            let uncovered = sites.iter().filter(|c| !c.covered).count();
            let plain = sites.iter().all(|c| c.at.is_some());
            let reads = entry.reads.len();
            let param = self.param_insert(t);
            if plain && param.is_some() && (uncovered == 0 || (uncovered == 1 && reads >= 2)) {
                let (at, comma) = param.unwrap_or_default();
                let mut edits = vec![TextEdit {
                    start: at,
                    end: at,
                    replacement: format!(
                        "{}#[stack_obj] {name}: Object",
                        if comma { ", " } else { "" }
                    ),
                }];
                let renames = self.renames(&entry.reads, &name);
                if renames.len() != reads {
                    continue;
                }
                edits.extend(renames);
                for c in sites {
                    let Some((at, comma)) = c.at else { continue };
                    edits.push(TextEdit {
                        start: at,
                        end: at,
                        replacement: format!(
                            "{}{}",
                            if comma { ", " } else { "" },
                            c.pass.as_deref().unwrap_or(CURSOR)
                        ),
                    });
                }
                proposals.push((t.span, edits));
            } else if reads >= 2
                && let Some((at, indent)) = entry.insert
            {
                let mut edits = vec![TextEdit {
                    start: at,
                    end: at,
                    replacement: format!("{indent}let {name}: Object = {CURSOR};\n"),
                }];
                let renames = self.renames(&entry.reads, &name);
                if renames.len() == reads {
                    edits.extend(renames);
                    proposals.push((t.span, edits));
                }
            }
        }
        for (at, edits) in proposals {
            let saved = self.stmt.take();
            self.propose(
                CURSOR_HANDLE,
                at,
                "the cursor read as `stack_obj` where a handle names the object".to_owned(),
                format!("name the object the cursor holds: `let {name}: Object = ..;`"),
                String::new(),
                edits,
                None,
            );
            self.stmt = saved;
        }
    }

    /// The name of the file's handles: the one its handles already have (`obj`, or `obj_N`),
    /// else the first no identifier or raw block of the file spells. Every handle may share
    /// it, each shadowing the one before.
    pub(super) fn file_handle_name(&self, members: &[ObjectMember]) -> Option<String> {
        let ours = |n: &str| {
            n == "obj"
                || n.strip_prefix("obj_")
                    .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        };
        let mut bound: Option<String> = None;
        for m in members {
            if let ObjectMember::Tree(t) = m {
                if let Some(p) = t.params.iter().find(|p| p.slot == AbiParamSlot::StackObj) {
                    bound.get_or_insert_with(|| p.name.clone());
                }
                walk_stmts(&t.body, &mut |s| {
                    if let Some(n) = handle_let_name(s) {
                        bound.get_or_insert_with(|| n.to_owned());
                    }
                });
            }
        }
        if let Some(n) = bound {
            return ours(&n).then_some(n);
        }
        let taken = |name: &str| {
            self.tokens
                .iter()
                .any(|t| matches!(&t.kind, K::Ident(n) if n == name))
                || self.source.contains(&format!("__v_{name}_"))
                || members.iter().any(|m| {
                    let ObjectMember::Tree(t) = m else {
                        return false;
                    };
                    let mut raw = false;
                    walk_stmts(&t.body, &mut |s| {
                        if let V2Stmt::RawAir { code, .. } = s {
                            raw |= code
                                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                                .any(|w| w == name);
                        }
                    });
                    raw
                })
        };
        std::iter::once("obj".to_owned())
            .chain((1..10).map(|n| format!("obj_{n}")))
            .find(|n| !taken(n))
    }

    /// Whether `body` binds `name` other than as a handle.
    fn binds_other(&self, body: &[V2Stmt], name: &str) -> bool {
        let mut found = false;
        walk_stmts(body, &mut |s| {
            found |=
                handle_let_name(s).is_none() && option_handle_name(s).is_none() && s.binds(name);
        });
        found
    }

    /// Walks `list`, whose start the cursor holds what `start` put there (`None`: the stretch
    /// of the statement holding it takes the list's reads), noting the rewrites of its
    /// stretches and the calls of the file's trees in it. `entry`: `list` is a tree's body.
    fn walk_list(&self, w: &mut Walk, list: &[V2Stmt], start: Option<Holder>, entry: bool) {
        let mut holder = start;
        let mut from = 0;
        let mut entry = entry;
        // The open group of chained `stack_obj = E;` runs, and the index its last one ends at.
        let mut open: Option<(Span, Vec<TextEdit>, usize)> = None;
        for i in 0..=list.len() {
            let s = list.get(i);
            if let Some(s) = s {
                let moves = self.moves(s, w.moving_fns);
                match s {
                    // The block runs with the object the builtin found or made.
                    V2Stmt::If {
                        span,
                        cond,
                        then_body,
                        else_body,
                    } if cursor_producer(cond) => {
                        let guarded = Holder::Guarded {
                            span: *span,
                            let_else: false,
                        };
                        self.walk_list(w, then_body, Some(guarded), false);
                        self.walk_list(w, else_body, Some(Holder::Unnamed), false);
                    }
                    V2Stmt::IfLetSome {
                        name,
                        then_body,
                        else_body,
                        ..
                    } if option_handle_name(s).is_some() => {
                        self.walk_list(w, then_body, Some(Holder::Named(name.clone())), false);
                        self.walk_list(w, else_body, Some(Holder::Unnamed), false);
                    }
                    _ => {
                        for b in cursor::stmt_lists(s) {
                            self.walk_list(w, b, moves.then_some(Holder::Unnamed), false);
                        }
                    }
                }
                if !moves {
                    if let Some(n) = cursor_handle_let(s) {
                        self.stretch(w, list, (from, i), holder.take(), None, entry, &mut open);
                        entry = false;
                        holder = Some(Holder::Named(n.to_owned()));
                        from = i + 1;
                    }
                    continue;
                }
            }
            self.stretch(w, list, (from, i), holder.take(), s, entry, &mut open);
            entry = false;
            if let Some(s) = s {
                holder = Some(self.holder_after(s));
                from = i + 1;
            }
        }
        if let Some((at, edits, _)) = open
            && !edits.is_empty()
        {
            w.proposals.push((at, edits));
        }
    }

    /// Whether `s` may move the cursor, a handle it binds to another object included.
    fn moves(&self, s: &V2Stmt, moving_fns: &cursor::MovingFns) -> bool {
        if cursor::moves_cursor(s, moving_fns) {
            return true;
        }
        let mut found = false;
        walk_stmts(std::slice::from_ref(s), &mut |st| {
            found |= handle_let_name(st).is_some() && cursor_handle_let(st).is_none();
        });
        found
    }

    /// What the move `s` puts in the cursor.
    fn holder_after(&self, s: &V2Stmt) -> Holder {
        if let Some(n) = handle_let_name(s) {
            return Holder::Named(n.to_owned());
        }
        if let V2Stmt::If { span, .. } = s
            && let_else_guard(s)
        {
            return Holder::Guarded {
                span: *span,
                let_else: true,
            };
        }
        let V2Stmt::Assign {
            span,
            target,
            op: V2AssignOp::Set,
            pad4: None,
            ..
        } = s
        else {
            return Holder::Unnamed;
        };
        if !matches!(target, V2Expr::Ident(_, n) if n == CURSOR) {
            return Holder::Unnamed;
        }
        let Some(at) = self.offset(*span) else {
            return Holder::Unnamed;
        };
        if !self.source[at..].starts_with(CURSOR) {
            return Holder::Unnamed;
        }
        // The token just before it, a `=>`, makes this an arm's bare statement.
        if self
            .token_at(*span)
            .and_then(|t| t.checked_sub(1))
            .is_some_and(|t| self.tokens[t].kind == K::FatArrow)
        {
            return Holder::Unnamed;
        }
        Holder::Assigned { span: *span, at }
    }

    /// The rewrites of the stretch `list[from..to]` (ended by the move `end`, if any), whose
    /// object `holder` put there (`None`: an outer stretch takes its reads).
    #[allow(clippy::too_many_arguments)]
    fn stretch(
        &self,
        w: &mut Walk,
        list: &[V2Stmt],
        (from, to): (usize, usize),
        holder: Option<Holder>,
        end: Option<&V2Stmt>,
        entry: bool,
        open: &mut Option<(Span, Vec<TextEdit>, usize)>,
    ) {
        let chained = matches!(holder, Some(Holder::Assigned { .. }))
            && open
                .as_ref()
                .is_some_and(|(_, _, until)| *until + 1 == from);
        if !chained
            && let Some((at, edits, _)) = open.take()
            && !edits.is_empty()
        {
            w.proposals.push((at, edits));
        }
        let Some(holder) = holder else {
            return;
        };
        let stretch = &list[from..to];
        // The value the move that ends it reads before it moves.
        let end_value = end
            .and_then(|s| match s {
                V2Stmt::Assign {
                    target: V2Expr::Ident(_, n),
                    op: V2AssignOp::Set,
                    value,
                    ..
                } if n == CURSOR => Some(value),
                V2Stmt::Let { init, .. } if handle_let_name(s).is_some() => Some(init),
                _ => None,
            })
            .filter(|v| !cursor::moves_cursor_expr(v, w.moving_fns));
        let mut reads: Vec<Span> = Vec::new();
        let mut first = None;
        for (k, s) in stretch.iter().enumerate() {
            let before = reads.len();
            walk_stmts(std::slice::from_ref(s), &mut |st| {
                for e in stmt_exprs(st) {
                    cursor_reads(e, &mut reads);
                }
            });
            if first.is_none() && reads.len() > before {
                first = Some(from + k);
            }
        }
        if let Some(v) = end_value {
            if first.is_none() && !reads.is_empty() {
                first = Some(to);
            }
            let before = reads.len();
            cursor_reads(v, &mut reads);
            if first.is_none() && reads.len() > before {
                first = Some(to);
            }
        }
        reads.sort_by_key(|r| (r.line, r.column));
        reads.dedup();
        // A handle of the cursor nested in it would read the name it is given.
        let mut nested_handle = false;
        walk_stmts(stretch, &mut |s| {
            nested_handle |= handle_let_name(s).is_some() || option_handle_name(s).is_some()
        });
        if nested_handle {
            return;
        }
        let covered = match &holder {
            Holder::Unnamed | Holder::Guarded { .. } => !reads.is_empty(),
            Holder::Assigned { .. } | Holder::Named(_) => true,
        };
        let pass = match &holder {
            Holder::Named(n) => Some(n.clone()),
            _ => None,
        };
        let mut sites = Vec::new();
        walk_stmts(stretch, &mut |s| {
            for e in stmt_exprs(s) {
                self.tree_calls(e, w.trees, &mut sites);
            }
        });
        if let Some(v) = end_value {
            self.tree_calls(v, w.trees, &mut sites);
        }
        w.calls
            .extend(sites.into_iter().map(|(callee, key, at)| CallSite {
                callee,
                key,
                at,
                pass: pass.clone(),
                covered,
            }));
        // The strict lift names a spawn's object alone (`SpawnHandles`).
        if self.spawn_handles_only && !matches!(holder, Holder::Guarded { .. }) {
            return;
        }
        match holder {
            Holder::Assigned { span, at } => {
                let renames = self.renames(&reads, w.name);
                if renames.len() != reads.len() {
                    return;
                }
                if renames.is_empty() {
                    if chained && let Some(group) = open {
                        group.2 = to;
                    }
                    return;
                }
                let mut run = vec![TextEdit {
                    start: at,
                    end: at + CURSOR.len(),
                    replacement: format!("let {}: Object", w.name),
                }];
                run.extend(renames);
                match open {
                    Some((_, edits, until)) if chained => {
                        edits.extend(run);
                        *until = to;
                    }
                    _ => *open = Some((span, run, to)),
                }
            }
            Holder::Named(n) => {
                let renames = self.renames(&reads, &n);
                if !renames.is_empty() && renames.len() == reads.len() {
                    let at = reads[0];
                    w.proposals.push((at, renames));
                }
            }
            Holder::Guarded { span, let_else } => {
                if reads.is_empty() {
                    return;
                }
                let renames = self.renames(&reads, w.name);
                if renames.len() != reads.len() {
                    return;
                }
                if self.spawn_handles_only && self.strict_keeps_guard(span, let_else, &reads) {
                    return;
                }
                if let Some((mut edits, spawn)) = self.guard_fold(span, let_else, w.name)
                    && (spawn || !self.spawn_handles_only)
                {
                    edits.extend(renames);
                    w.proposals.push((reads[0], edits));
                    return;
                }
                // A guard the fold cannot rewrite names its stretch as an unnamed one does.
                if self.spawn_handles_only || reads.len() < 2 {
                    return;
                }
                let Some((at, indent)) = first.and_then(|j| self.line_insert(&list[j])) else {
                    return;
                };
                let mut edits = vec![TextEdit {
                    start: at,
                    end: at,
                    replacement: format!("{indent}let {}: Object = {CURSOR};\n", w.name),
                }];
                edits.extend(renames);
                w.proposals.push((reads[0], edits));
            }
            Holder::Unnamed => {
                let insert = first.and_then(|j| self.line_insert(&list[j]));
                if entry {
                    w.entry = Entry { reads, insert };
                    return;
                }
                if reads.len() < 2 {
                    return;
                }
                let Some((at, indent)) = insert else {
                    return;
                };
                let renames = self.renames(&reads, w.name);
                if renames.len() != reads.len() {
                    return;
                }
                let mut edits = vec![TextEdit {
                    start: at,
                    end: at,
                    replacement: format!("{indent}let {}: Object = {CURSOR};\n", w.name),
                }];
                edits.extend(renames);
                w.proposals.push((reads[0], edits));
            }
        }
    }

    /// A body's entry stretch named by a handle of the cursor (a hook, which takes no
    /// parameters), where that takes at least two reads.
    fn entry_handle(&self, w: &mut Walk) {
        let entry = std::mem::take(&mut w.entry);
        if entry.reads.len() < 2 {
            return;
        }
        let Some((at, indent)) = entry.insert else {
            return;
        };
        let renames = self.renames(&entry.reads, w.name);
        if renames.len() != entry.reads.len() {
            return;
        }
        let mut edits = vec![TextEdit {
            start: at,
            end: at,
            replacement: format!("{indent}let {}: Object = {CURSOR};\n", w.name),
        }];
        edits.extend(renames);
        w.proposals.push((entry.reads[0], edits));
    }

    /// Whether the strict lift (`SpawnHandles`) leaves the spawn guard at `span`, whose
    /// stretch reads `reads`, to the passes after it: a `let_else` guard leaving a labelled
    /// block (`if !S { break 'b; }`, which the block passes write as `if S { .. }`: folded,
    /// the block stays), or a read under a `#[padN]` attribute (still the register's
    /// statement inside `unsafe { }`, which a named read between would split).
    fn strict_keeps_guard(&self, span: Span, let_else: bool, reads: &[Span]) -> bool {
        let toks = self.tokens;
        let labelled_exit = let_else
            && self.token_at(span).is_some_and(|at_if| {
                toks.iter()
                .skip(at_if)
                .position(|t| t.kind == K::LBrace)
                .map(|k| at_if + k)
                .is_some_and(|open| {
                    matches!(toks.get(open + 1).map(|t| &t.kind), Some(K::Ident(b)) if b == "break")
                        && matches!(toks.get(open + 2).map(|t| &t.kind), Some(K::Label(_)))
                })
            });
        let padded = reads.iter().any(|r| {
            self.token_at(*r).is_some_and(|at| {
                let line = toks[at].span.line;
                let start = toks[..at]
                    .iter()
                    .rposition(|t| t.span.line != line)
                    .map_or(0, |k| k + 1);
                toks[start..at].windows(2).any(|w| {
                    w[0].kind == K::HashBracket
                        && matches!(&w[1].kind, K::Ident(n) if n.starts_with("pad"))
                })
            })
        });
        labelled_exit || padded
    }

    /// The edits folding the guard `if` at `span` into a `Some(name: Object)` pattern:
    /// `if !P {` .. `}` to `let Some(name: Object) = P else {` .. `};` (`let_else`, a statement
    /// of its own), or `if P {` to `if let Some(name: Object) = P {`; a spawn's
    /// `.spawn_into_stack()` written `.spawn()`, its pattern `Some(name)` (the handle
    /// unannotated on `CreateObject::new(..)`). `None` where the text is not that plain form.
    fn guard_fold(&self, span: Span, let_else: bool, name: &str) -> Option<(Vec<TextEdit>, bool)> {
        let toks = self.tokens;
        let at_if = self.token_at(span)?;
        if !matches!(&toks[at_if].kind, K::Ident(n) if n == "if") {
            return None;
        }
        let cond = at_if + if let_else { 2 } else { 1 };
        if let_else
            && (toks.get(at_if + 1)?.kind != K::Bang
                || !matches!(
                    toks.get(at_if.checked_sub(1)?)?.kind,
                    K::Semicolon | K::LBrace | K::RBrace
                ))
        {
            return None;
        }
        // The `{` opening the block: the first at depth 0 after the condition's start.
        let mut depth = 0usize;
        let mut open = None;
        let mut spawn = None;
        let mut nested_spawn = false;
        for (i, t) in toks.iter().enumerate().skip(cond) {
            match &t.kind {
                K::LParen | K::LBracket => depth += 1,
                K::RParen | K::RBracket => depth = depth.checked_sub(1)?,
                K::LBrace if depth == 0 => {
                    open = Some(i);
                    break;
                }
                K::Ident(n) if n == "spawn_into_stack" => {
                    if depth == 0 {
                        spawn = Some(i);
                    } else {
                        nested_spawn = true;
                    }
                }
                _ => {}
            }
        }
        // A parenthesized chain (`!(CreateObject::..spawn_into_stack())`) is not rewritten.
        if nested_spawn {
            return None;
        }
        let open = open?;
        // A spawn's `Some(o)` is the cursor handle unannotated (Wave 8A-1); a find's keeps
        // `: Object`.
        let untyped_spawn = spawn.is_some()
            && matches!(&toks[cond].kind, K::Ident(n) if n == "CreateObject")
            && matches!(toks.get(cond + 2).map(|t| &t.kind), Some(K::Ident(n)) if n == "new");
        let pattern = if untyped_spawn {
            format!("let Some({name}) = ")
        } else {
            format!("let Some({name}: Object) = ")
        };
        let mut edits = Vec::new();
        if let_else {
            edits.push(TextEdit {
                start: self.offset(toks[at_if].span)?,
                end: self.offset(toks[cond].span)?,
                replacement: pattern,
            });
        } else {
            let at = self.offset(toks[cond].span)?;
            edits.push(TextEdit {
                start: at,
                end: at,
                replacement: pattern,
            });
        }
        if let Some(i) = spawn {
            let at = self.offset(toks[i].span)?;
            edits.push(TextEdit {
                start: at,
                end: at + "spawn_into_stack".len(),
                replacement: "spawn".to_owned(),
            });
        }
        if let_else {
            let at = self.offset(toks[open].span)?;
            edits.push(TextEdit {
                start: at,
                end: at,
                replacement: "else ".to_owned(),
            });
            let close = super::syntax::group_close(toks, open, &K::LBrace, &K::RBrace)?;
            let at = self.offset(toks[close].span)? + 1;
            edits.push(TextEdit {
                start: at,
                end: at,
                replacement: ";".to_owned(),
            });
        }
        Some((edits, untyped_spawn))
    }

    /// Each read of `reads` spelled `name` (fewer where one's text is not `stack_obj`).
    fn renames(&self, reads: &[Span], name: &str) -> Vec<TextEdit> {
        let mut out = Vec::with_capacity(reads.len());
        for r in reads {
            match self.offset(*r) {
                Some(from) if self.source[from..].starts_with(CURSOR) => out.push(TextEdit {
                    start: from,
                    end: from + CURSOR.len(),
                    replacement: name.to_owned(),
                }),
                _ => return Vec::new(),
            }
        }
        out
    }

    /// Where a statement line goes just before `s` (the start of its line), with the line's
    /// indent: only where `s` follows a statement or a `{`. Where `s` shares its line with
    /// that `{` or `;` (a one-line `unsafe { s; }`), the statement goes right before `s`,
    /// with no indent, and the fix's formatting lays it out.
    fn line_insert(&self, s: &V2Stmt) -> Option<(usize, String)> {
        let span = stmt_span(s);
        let at = self.offset(span)?;
        let t = self.token_at(span)?;
        if !matches!(
            self.tokens.get(t.checked_sub(1)?)?.kind,
            K::Semicolon | K::LBrace | K::RBrace
        ) {
            return None;
        }
        let line = self.source[..at].rfind('\n').map_or(0, |i| i + 1);
        let indent = &self.source[line..at];
        if indent.bytes().all(|b| b == b' ') {
            return Some((line, indent.to_owned()));
        }
        indent
            .trim_end()
            .ends_with(['{', ';'])
            .then(|| (at, String::new()))
    }

    /// Where a `#[stack_obj]` parameter goes in tree `t`'s parameter list (before its `)`),
    /// and whether the list already holds one.
    fn param_insert(&self, t: &sims_antics::v2::ast::TreeMemberDecl) -> Option<(usize, bool)> {
        let start = self.token_at(t.span).unwrap_or_else(|| {
            self.tokens
                .partition_point(|k| (k.span.line, k.span.column) < (t.span.line, t.span.column))
        });
        let toks = self.tokens;
        let f = (start..toks.len().min(start + 400)).find(|&i| {
            matches!(&toks[i].kind, K::Ident(n) if n == "fn")
                && matches!(toks.get(i + 1).map(|k| &k.kind), Some(K::Ident(n)) if *n == t.ident)
                && toks.get(i + 2).map(|k| &k.kind) == Some(&K::LParen)
        })?;
        self.call_parens(f + 2)
    }

    /// The offset of the `)` matching the `(` at token `open`, and whether anything is
    /// between them; `None` for a list that ends in `,` or spans lines.
    fn call_parens(&self, open: usize) -> Option<(usize, bool)> {
        let toks = self.tokens;
        let mut depth = 0usize;
        for i in open..toks.len() {
            match toks[i].kind {
                K::LParen => depth += 1,
                K::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        if toks[i].span.line != toks[open].span.line || toks[i - 1].kind == K::Comma
                        {
                            return None;
                        }
                        return Some((self.offset(toks[i].span)?, i > open + 1));
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// The calls of `trees` in `e` (closure bodies included), each with where a
    /// `#[stack_obj]` argument would go.
    fn tree_calls(&self, e: &V2Expr, trees: &BTreeSet<String>, out: &mut Vec<NotedCall>) {
        walk_expr(e, &mut |x| match x {
            V2Expr::Call { callee, .. } => {
                if let V2Expr::Ident(at, n) = callee.as_ref()
                    && trees.contains(n)
                {
                    let paren = self
                        .token_at(*at)
                        .filter(|&t| self.tokens.get(t + 1).map(|k| &k.kind) == Some(&K::LParen))
                        .and_then(|t| self.call_parens(t + 1));
                    out.push((n.clone(), *at, paren));
                }
            }
            V2Expr::MethodCall {
                receiver, method, ..
            } if matches!(receiver.as_ref(), V2Expr::Ident(_, r) if r == "self")
                && trees.contains(method) =>
            {
                let paren = self
                    .token_at(receiver.span())
                    .filter(|&t| {
                        self.tokens.get(t + 1).map(|k| &k.kind) == Some(&K::Dot)
                            && matches!(self.tokens.get(t + 2).map(|k| &k.kind), Some(K::Ident(n)) if n == method)
                            && self.tokens.get(t + 3).map(|k| &k.kind) == Some(&K::LParen)
                    })
                    .and_then(|t| self.call_parens(t + 3));
                out.push((method.clone(), receiver.span(), paren));
            }
            V2Expr::Closure { body, .. } | V2Expr::Block { body, .. } => {
                walk_stmts(body, &mut |s| {
                    for e in stmt_exprs(s) {
                        self.tree_calls(e, trees, out);
                    }
                });
            }
            _ => {}
        });
    }

    /// The calls of `trees` in `body`: those a walk of it noted in a stretch (`noted`) as it
    /// noted them, the others (in a move's own expressions, or in a body this rule does not
    /// write) uncovered.
    fn body_calls(
        &self,
        body: &[V2Stmt],
        trees: &BTreeSet<String>,
        noted: Vec<CallSite>,
        calls: &mut Vec<CallSite>,
    ) {
        let mut sites = Vec::new();
        walk_stmts(body, &mut |s| {
            for e in stmt_exprs(s) {
                self.tree_calls(e, trees, &mut sites);
            }
        });
        sites.sort_by_key(|(_, key, _)| (key.line, key.column));
        sites.dedup_by_key(|(_, key, _)| *key);
        let mut noted: BTreeMap<(usize, usize), CallSite> = noted
            .into_iter()
            .map(|c| ((c.key.line, c.key.column), c))
            .collect();
        for (callee, key, at) in sites {
            calls.push(noted.remove(&(key.line, key.column)).unwrap_or(CallSite {
                callee,
                key,
                at,
                pass: None,
                covered: false,
            }));
        }
    }

    /// The calls of `trees` in a body this rule does not write, none of them covered.
    fn calls_outside(&self, body: &[V2Stmt], trees: &BTreeSet<String>, calls: &mut Vec<CallSite>) {
        self.body_calls(body, trees, Vec::new(), calls);
    }
}

/// `let name: Object = ..;` (no `#[slot]`): a handle's name.
fn handle_let_name(s: &V2Stmt) -> Option<&str> {
    match s {
        V2Stmt::Let {
            name,
            tuple: None,
            ty: Some(V2Type::Object),
            slot: None,
            ..
        }
        | V2Stmt::LetSome {
            name,
            tuple: None,
            ty: Some(V2Type::Object),
            ..
        } => Some(name),
        V2Stmt::LetSome {
            name,
            tuple: None,
            ty: None,
            init,
            ..
        } if spawn_option(init) => Some(name),
        _ => None,
    }
}

/// `let name: Object = stack_obj;`: a handle of the cursor, which moves nothing.
fn cursor_handle_let(s: &V2Stmt) -> Option<&str> {
    match s {
        V2Stmt::Let {
            init: V2Expr::Ident(_, n),
            ..
        } if n == CURSOR => handle_let_name(s),
        _ => None,
    }
}

/// The spans of each `stack_obj` that `e` reads (a closure's body included).
fn cursor_reads(e: &V2Expr, out: &mut Vec<Span>) {
    walk_expr(e, &mut |x| match x {
        V2Expr::Ident(span, n) if n == CURSOR => out.push(*span),
        V2Expr::Closure { body, .. } | V2Expr::Block { body, .. } => {
            walk_stmts(body, &mut |s| {
                for e in stmt_exprs(s) {
                    cursor_reads(e, out);
                }
            });
        }
        _ => {}
    });
}

/// `let Some(name: Object) = ..` or `if let Some(name: Object) = ..`: a handle a pattern binds;
/// also `Some(name)` on `CreateObject::new(..)..spawn()`, an `Option<Object>` handle unannotated
/// ([`spawn_option`]).
fn option_handle_name(s: &V2Stmt) -> Option<&str> {
    match s {
        V2Stmt::LetSome {
            name,
            tuple: None,
            ty: Some(V2Type::Object),
            ..
        }
        | V2Stmt::IfLetSome {
            name,
            tuple: None,
            ty: Some(V2Type::Object),
            ..
        } => Some(name),
        V2Stmt::LetSome {
            name,
            tuple: None,
            ty: None,
            init,
            ..
        }
        | V2Stmt::IfLetSome {
            name,
            tuple: None,
            ty: None,
            init,
            ..
        } if spawn_option(init) => Some(name),
        _ => None,
    }
}

/// Whether `e` is `CreateObject::new(..)..spawn()`, whose `Some(o)` is a cursor handle
/// unannotated (`sims_antics::v2::cursor`'s spawn: the object it makes, left in the cursor).
pub(super) fn spawn_option(e: &V2Expr) -> bool {
    matches!(e, V2Expr::MethodCall { method, args, type_args, .. }
        if method == "spawn" && args.is_empty() && type_args.is_empty())
        && sims_antics::v2::lower::extract_builder_chain(e)
            .is_some_and(|c| c.noun == "CreateObject" && c.ctor == "new")
}

/// Whether `e` is a builtin a `Some(o: Object)` pattern takes, which leaves what it finds or
/// makes in the cursor: `find_best_object(..)` (untyped), `CreateObject::..spawn_into_stack()`.
fn cursor_producer(e: &V2Expr) -> bool {
    if let Some(chain) = sims_antics::v2::lower::extract_builder_chain(e) {
        return chain.noun == "CreateObject"
            && chain.terminal == "spawn_into_stack"
            && chain.terminal_args.is_empty()
            && chain.terminal_type_args.is_empty();
    }
    matches!(e, V2Expr::Call { callee, type_args, .. }
        if type_args.is_empty()
            && matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "find_best_object"))
}

/// `if !P { .. }` (no `else`), `P` a cursor builtin, whose block ends in a jump out: a guard
/// a `let Some(o: Object) = P else { .. };` stands for.
fn let_else_guard(s: &V2Stmt) -> bool {
    matches!(s, V2Stmt::If {
        cond: V2Expr::Unary { op: V2UnaryOp::Not, inner, .. },
        then_body,
        else_body,
        ..
    } if else_body.is_empty()
        && cursor_producer(inner)
        && matches!(
            then_body.last(),
            Some(
                V2Stmt::Return { .. }
                    | V2Stmt::ReturnError { .. }
                    | V2Stmt::Break { .. }
                    | V2Stmt::Continue { .. }
            )
        ))
}
