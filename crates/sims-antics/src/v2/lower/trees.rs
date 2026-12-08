//! Tree emission: standalone trees, guard trees, `.air` headers and the framed tree writer (frame
//! layout, slot spans).

use super::*;
use crate::lexer::{Token, TokenKind};

/// Lowers and emits one standalone `#[bhav] fn` member as a real (non-inlined) BHAV.
pub(super) fn emit_standalone_tree(
    trees_air: &mut AirTrees,
    env: &ObjectEnv<'_>,
    t: &OwnedTree,
) -> Result<()> {
    let mut lowered = ContextProbe::default();
    let air = lower_standalone_tree(env, t, false, Some(&mut lowered))?;
    if t.decl.inherit_context {
        // A private call inherits the runner and the current stack object. Check that lowering
        // in either caller context selects the same physical cells, primitives, and callees.
        // Both passes share the names of interned strings. Only the emitted pass adds entries.
        let strings = env.dialog_strings.borrow().clone();
        let mut sim_lowered = ContextProbe::default();
        let sim_air = lower_standalone_tree(env, t, true, Some(&mut sim_lowered));
        *env.dialog_strings.borrow_mut() = strings;
        let context_error = || {
            format!(
                "fn '{}', which takes 'me', depends on the caller's context (use explicit 'me' cells or 'stack_obj')",
                t.decl.ident
            )
        };
        // The passes may name the same local differently (a cursor save is `__self_obj` in one
        // and `__saved_stack_obj` in the other), so the texts are compared with every declared
        // local renamed by declaration order, which keeps each local's frame word.
        let sim_air = sim_air.map_err(|e| e.with_context(context_error()))?;
        if !same_up_to_locals(&sim_air, &air) {
            let span = differing_statement(&lowered, &sim_lowered).unwrap_or(t.decl.span);
            return Err(Error::at(span, context_error()));
        }
    }
    trees_air.push(air);
    Ok(())
}

/// One lifecycle hook tree as `lower_object_with` emits it: `Init`, `Main`, or an OBJf hook
/// (`Load`, `Reset`, `Cleanup`).
#[derive(Clone)]
pub(super) struct HookTree {
    /// The hook's source name: `init`, `run`, `load`, `reset` or `cleanup`.
    pub(super) hook_name: &'static str,
    /// The tree's default label and diagnostic name: `Init`, `Main`, `Load`, `Reset`, `Cleanup`.
    pub(super) tree_label: &'static str,
    pub(super) id: u16,
    pub(super) frame: TreeFrame,
    /// The lines the tree starts with (`Init`'s functional scores and state initializers).
    pub(super) prefix: Vec<mir::Inst>,
    /// Whether the tree is written (an asset overlay lowers but leaves out a default `Init` or
    /// `Main`).
    pub(super) write: bool,
}

/// Lowers lifecycle hook tree `h` over `blocks` (a template's blocks, then the object's; at
/// most one for `run`) and writes it into `trees_air` when `h.write`. With no `run` block,
/// `Main` idles.
pub(super) fn emit_hook_tree(
    trees_air: &mut AirTrees,
    env: &ObjectEnv<'_>,
    module_id: &str,
    h: &HookTree,
    blocks: &[OwnedStmtBlock],
) -> Result<()> {
    let hook_name = h.hook_name;
    let frame = &h.frame;
    let mut ctx = TreeLowerer::new(env, TreeContext::ObjectSelf, module_id, false);
    if hook_name == "run" {
        ctx.tree_display = Some("lifecycle hook 'run'".to_owned());
        ctx.set_lifecycle_frame(frame);
        let main_block = blocks.last();
        ctx.explicit_stack_obj = main_block.is_some_and(|b| {
            ExplicitStackOps::default().in_stmts(&b.stmts, env, &b.owner_module, true)
        });
        ctx.reassigns_stack_obj = main_block.is_some_and(|b| {
            ExplicitStackOps::for_tree().in_stmts(&b.stmts, env, &b.owner_module, true)
        });
        if let Some(blk) = main_block {
            if blk.returns_bool
                && !frame.empty
                && !frame.no_trailing_return
                && !stmts_always_return(&blk.stmts, env, &blk.owner_module, true)
            {
                return Err(Error::at(
                    blk.span,
                    "lifecycle hook 'run' declares '-> bool' and must return a boolean value on all control-flow paths",
                ));
            }
            ctx.return_mode = if blk.returns_bool {
                TreeReturnMode::Bool
            } else {
                TreeReturnMode::Void
            };
            ctx.set_self_receiver(blk.receiver, "lifecycle hook 'run'");
            env.check_definite_init(&blk.stmts, &blk.owner_module, true)?;
            ctx.with_owner_module(&blk.owner_module, |c| {
                c.push_scope(ScopeFrame::block());
                let r = c.lower_stmts(&blk.stmts);
                let p = if stmts_always_return(&blk.stmts, env, &blk.owner_module, true) {
                    c.pop_scope_discard_cleanups();
                    Ok(())
                } else {
                    c.pop_scope_and_run_cleanups()
                };
                r.and(p)
            })?;
            if !stmts_always_return(&blk.stmts, env, &blk.owner_module, true) {
                ctx.emit_all_cleanups()?;
                ctx.emit(mir::Inst::ret(mir::Ret::True));
            }
        } else {
            // An object with no `run` idles: `loop { sleep(1); }`. A Main that returns is
            // an error (0x3e9) in the original engine, so the default never returns.
            ctx.open_loop(None);
            ctx.emit(mir::Inst::prim("idle", vec![mir::Opnd::Int(1)]));
            ctx.close();
        }
    } else {
        ctx.tree_display = Some(format!("lifecycle hook '{hook_name}'"));
        ctx.set_lifecycle_frame(frame);
        let mut stack_ops = ExplicitStackOps::default();
        ctx.explicit_stack_obj = blocks
            .iter()
            .any(|b| stack_ops.in_stmts(&b.stmts, env, &b.owner_module, true));
        let mut stack_ops = ExplicitStackOps::for_tree();
        ctx.reassigns_stack_obj = blocks
            .iter()
            .any(|b| stack_ops.in_stmts(&b.stmts, env, &b.owner_module, true));
        for inst in &h.prefix {
            ctx.emit(inst.clone());
        }
        // Template + object hooks, each in its own lexical/cleanup scope.
        let hook_returns_bool = blocks.iter().any(|b| b.returns_bool);
        if hook_returns_bool
            && let Some(last) = blocks.last()
            && !last.returns_bool
        {
            return Err(Error::at(
                last.span,
                format!(
                    "lifecycle hook '{hook_name}' inherits '-> bool' from a template; declare '-> bool' on the derived hook and return a boolean value on all control-flow paths"
                ),
            ));
        }
        let hook_always_returns = blocks
            .iter()
            .any(|b| stmts_always_return(&b.stmts, env, &b.owner_module, true));
        for (idx, blk) in blocks.iter().enumerate() {
            let is_last = idx + 1 == blocks.len();
            if hook_returns_bool
                && is_last
                && !frame.empty
                && !frame.no_trailing_return
                && !hook_always_returns
            {
                return Err(Error::at(
                    blk.span,
                    format!(
                        "lifecycle hook '{hook_name}' declares '-> bool' and must return a boolean value on all control-flow paths"
                    ),
                ));
            }
            ctx.return_mode = if hook_returns_bool {
                TreeReturnMode::Bool
            } else {
                TreeReturnMode::Void
            };
            ctx.set_self_receiver(blk.receiver, format!("lifecycle hook '{hook_name}'"));
            env.check_definite_init(&blk.stmts, &blk.owner_module, true)?;
            ctx.with_owner_module(&blk.owner_module, |c| {
                c.push_scope(ScopeFrame::block());
                let r = c.lower_stmts(&blk.stmts);
                let p = if stmts_always_return(&blk.stmts, env, &blk.owner_module, true) {
                    c.pop_scope_discard_cleanups();
                    Ok(())
                } else {
                    c.pop_scope_and_run_cleanups()
                };
                r.and(p)
            })?;
        }
        if !blocks
            .last()
            .is_some_and(|b| stmts_always_return(&b.stmts, env, &b.owner_module, true))
        {
            ctx.emit_all_cleanups()?;
            ctx.emit(mir::Inst::ret(mir::Ret::True));
        }
    }
    if h.write {
        let label = frame
            .label
            .clone()
            .unwrap_or_else(|| h.tree_label.to_owned());
        write_framed_tree(trees_air, ctx, h.id, &label, frame, 0, h.tree_label)?;
    }
    Ok(())
}

/// One lowering pass of a standalone tree, before the backend passes: the events it wrote and
/// the event each of the tree's own statements starts at.
#[derive(Default)]
pub(super) struct ContextProbe {
    events: Vec<mir::Event>,
    marks: Vec<(usize, Span)>,
}

/// One line of a lowered body, for comparing two lowerings up to their locals' names: its kind
/// (an instruction, a header, an `else`, a closer, a region), its label, and its tokens
/// (`Err(spelling)` where it does not lex).
type LineKey<'a> = (
    u8,
    Option<&'a str>,
    std::result::Result<&'a [Token], &'a str>,
);

/// A line key with every name renamed ([`canonical_lines`]).
type CanonicalLine<'a> = (
    u8,
    Option<&'a str>,
    std::result::Result<Vec<TokenKind>, &'a str>,
);

/// The key of the line `event` prints.
fn event_key(event: &mir::Event) -> LineKey<'_> {
    fn inst(l: &mir::Inst) -> std::result::Result<&[Token], &str> {
        l.tokens().ok_or(l.text())
    }
    fn cond(c: &mir::Cond) -> std::result::Result<&[Token], &str> {
        c.tokens().ok_or(c.text())
    }
    match event {
        mir::Event::Inst(l) => (0, None, inst(l)),
        mir::Event::If(c) => (1, None, cond(c)),
        mir::Event::ElseIf(c) => (2, None, cond(c)),
        mir::Event::Else => (3, None, Ok(&[])),
        mir::Event::End => (4, None, Ok(&[])),
        mir::Event::While { label, cond: c } => {
            (5, label.as_deref(), c.as_ref().map_or(Ok(&[][..]), cond))
        }
        mir::Event::Block(label) => (6, Some(label), Ok(&[])),
        mir::Event::Raw(region) => (7, None, region.tokens().ok_or(region.text())),
    }
}

/// The keys of the lines MIR `nodes` print as, as [`event_key`] gives them.
fn node_keys<'a>(nodes: &'a [mir::Stmt], out: &mut Vec<LineKey<'a>>) {
    for n in nodes {
        match n {
            mir::Stmt::Inst(l) => out.push((0, None, l.tokens().ok_or(l.text()))),
            mir::Stmt::If { arms, else_body } => {
                for (i, (c, body)) in arms.iter().enumerate() {
                    out.push((if i == 0 { 1 } else { 2 }, None, c.tokens().ok_or(c.text())));
                    node_keys(body, out);
                }
                if let Some(body) = else_body {
                    out.push((3, None, Ok(&[])));
                    node_keys(body, out);
                }
                out.push((4, None, Ok(&[])));
            }
            mir::Stmt::While { label, cond, body } => {
                let tokens = cond
                    .as_ref()
                    .map_or(Ok(&[][..]), |c| c.tokens().ok_or(c.text()));
                out.push((5, label.as_deref(), tokens));
                node_keys(body, out);
                out.push((4, None, Ok(&[])));
            }
            mir::Stmt::Block { label, body } => {
                out.push((6, Some(label), Ok(&[])));
                node_keys(body, out);
                out.push((4, None, Ok(&[])));
            }
            mir::Stmt::Raw(region) => out.push((7, None, region.tokens().ok_or(region.text()))),
        }
    }
}

/// `lines` with every name `entry` maps renamed, then every local a `let` or `local` declares
/// renamed `__ctx_local_<N>` by declaration order. `.air` gives named locals their frame words
/// in that order, so two bodies that agree after this rename assemble to the same instructions.
/// Where a line does not lex, no local is renamed (its spelling is compared as it is). A field
/// after `.` (`bcon.a`, `my.attr`) names no local and keeps its name.
fn canonical_lines<'a>(
    lines: &[LineKey<'a>],
    entry: &BTreeMap<&'a str, &'a str>,
) -> Vec<CanonicalLine<'a>> {
    /// The name token `i` of `tokens` gives (the entry save's by `entry`), if it is no field.
    fn named<'n>(
        tokens: &'n [Token],
        i: usize,
        entry: &BTreeMap<&'n str, &'n str>,
    ) -> Option<&'n str> {
        match &tokens[i].kind {
            TokenKind::Ident(n) if i == 0 || tokens[i - 1].kind != TokenKind::Dot => {
                Some(entry.get(n.as_str()).copied().unwrap_or(n))
            }
            _ => None,
        }
    }
    let mut rename: BTreeMap<&str, String> = BTreeMap::new();
    if lines.iter().all(|(_, _, tokens)| tokens.is_ok()) {
        for (_, _, tokens) in lines {
            let tokens = tokens.as_deref().unwrap_or_default();
            for i in 1..tokens.len() {
                if let (Some("let" | "local"), Some(name)) =
                    (named(tokens, i - 1, entry), named(tokens, i, entry))
                    && !rename.contains_key(name)
                {
                    let canonical = format!("__ctx_local_{}", rename.len());
                    rename.insert(name, canonical);
                }
            }
        }
    }
    lines
        .iter()
        .map(|&(kind, label, tokens)| {
            let tokens = tokens.map(|tokens| {
                (0..tokens.len())
                    .map(|i| match named(tokens, i, entry) {
                        Some(n) => {
                            TokenKind::Ident(rename.get(n).map_or(n, String::as_str).to_owned())
                        }
                        None => tokens[i].kind.clone(),
                    })
                    .collect()
            });
            (kind, label, tokens)
        })
        .collect()
}

/// Whether the trees `a` and `b` agree once each has its locals renamed by declaration order
/// ([`canonical_lines`]).
fn same_up_to_locals(a: &AirTree, b: &AirTree) -> bool {
    let (mut ka, mut kb) = (Vec::new(), Vec::new());
    node_keys(a.body.stmts(), &mut ka);
    node_keys(b.body.stmts(), &mut kb);
    a.head == b.head
        && canonical_lines(&ka, &BTreeMap::new()) == canonical_lines(&kb, &BTreeMap::new())
}

/// The tree statement whose lowering first differs between the two passes: the last statement
/// to start at or before the first line where their canonical bodies differ. `None` when the
/// bodies agree (the difference is elsewhere) or no statement precedes it.
fn differing_statement(a: &ContextProbe, b: &ContextProbe) -> Option<Span> {
    // Before `finish` neither pass declares its entry save, which each names its own way.
    let entry = BTreeMap::from([
        (mir::SELF_OBJ, "__ctx_entry_obj"),
        (mir::SAVED_STACK_OBJ, "__ctx_entry_obj"),
    ]);
    let ka: Vec<_> = a.events.iter().map(event_key).collect();
    let kb: Vec<_> = b.events.iter().map(event_key).collect();
    let (ca, cb) = (canonical_lines(&ka, &entry), canonical_lines(&kb, &entry));
    let at = ca
        .iter()
        .zip(&cb)
        .position(|(x, y)| x != y)
        .or_else(|| (ca.len() != cb.len()).then(|| ca.len().min(cb.len())))?;
    // The pass that still has that line locates it.
    let probe = if a.events.len() > at { a } else { b };
    probe
        .marks
        .iter()
        .filter(|(mark, _)| *mark <= at)
        .max_by_key(|(mark, _)| *mark)
        .map(|(_, span)| *span)
}

pub(super) fn lower_standalone_tree(
    env: &ObjectEnv<'_>,
    t: &OwnedTree,
    checking_inherited_sim: bool,
    probe: Option<&mut ContextProbe>,
) -> Result<AirTree> {
    let d = &t.decl;
    let sig = &env.trees[&d.ident];
    let frame = d.frame.clone().unwrap_or_default();
    if frame.empty && !d.body.is_empty() {
        return Err(Error::at(
            frame.span,
            format!(
                "'empty' fn '{}' has no nodes, so its body must be '{{}}'",
                d.ident
            ),
        ));
    }
    if frame.no_trailing_return {
        let why = if frame.kind != Some(4) {
            Some("only an indexed tree ('kind = 4') takes it")
        } else if frame.empty {
            Some("an 'empty' tree has no nodes to end")
        } else if d.body.is_empty() {
            Some("its body has no nodes: write 'empty' for a 0-node tree")
        } else {
            None
        };
        if let Some(why) = why {
            return Err(Error::at(
                frame.span,
                format!("'no_trailing_return' on fn '{}': {why}", d.ident),
            ));
        }
    }
    let must_return = matches!(d.ret, ReturnAbi::OptionTuple { .. })
        || (!frame.empty
            && !frame.no_trailing_return
            && matches!(
                d.ret,
                ReturnAbi::Bool | ReturnAbi::Value { .. } | ReturnAbi::ResultValue { .. }
            ));
    if must_return && !stmts_always_return(&d.body, env, &t.owner_module, true) {
        return Err(Error::at(
            d.span,
            format!(
                "tree '{}' declares a return value and must return on all control-flow paths",
                d.ident
            ),
        ));
    }
    if !checking_inherited_sim {
        env.check_definite_init(&d.body, &t.owner_module, true)?;
    }
    // The check has no source-visible Sim binding. Track any use of an implicit saved self
    // through the usual lowering, but omit the entry save itself. An inherited tree has no
    // implicit entry save and may use raw code with pinned locals or numeric branch targets.
    let sim_binding = if checking_inherited_sim {
        Some("")
    } else {
        d.sim_binding.as_deref()
    };
    let (tree_ctx, needs_self_save) = match sim_binding {
        Some(sim) => (
            TreeContext::SimOnObject {
                sim_name: sim.to_owned(),
            },
            stmts_may_clobber_stack_obj(&d.body, env, &t.owner_module, true, Some(sim), 0),
        ),
        None => (TreeContext::ObjectSelf, false),
    };
    let mut ctx = TreeLowerer::new(env, tree_ctx, &t.owner_module, needs_self_save);
    ctx.set_self_receiver(d.receiver, format!("'#[bhav] fn {}'", d.ident));
    ctx.inherit_tree = t.decl.inherit_context;
    if ctx.inherit_tree {
        ctx.stack_obj_may_be_self = true;
    }
    ctx.tree_display = Some(format!("tree '{}'", d.ident));
    ctx.return_mode = match &sig.ret {
        ResolvedReturnAbi::Void => TreeReturnMode::Void,
        ResolvedReturnAbi::Bool => TreeReturnMode::Bool,
        _ => TreeReturnMode::Flexible,
    };
    let explicit = ExplicitStackOps::default().in_stmts(&d.body, env, &t.owner_module, true);
    ctx.reassigns_stack_obj =
        ExplicitStackOps::for_tree().in_stmts(&d.body, env, &t.owner_module, true);
    if checking_inherited_sim {
        ctx.track_stack_obj(explicit);
        ctx.inherited_entry_save = true;
    } else {
        ctx.begin_body(explicit);
    }
    ctx.frame_locals = d.frame.as_ref().and_then(|f| f.locals);
    ctx.pinned_layout = d.frame.as_ref().is_some_and(|f| f.keep_layout);
    ctx.packed = d.frame.as_ref().is_some_and(|f| f.packed);
    ctx.frame_format = d.frame.as_ref().and_then(|f| f.format);
    ctx.fixed_entry = d.frame.as_ref().and_then(|f| f.kind).is_some();
    ctx.frame_args = d.frame.as_ref().and_then(|f| f.args).map_or_else(
        || {
            sig.params
                .iter()
                .filter(|p| matches!(p.slot, AbiParamSlot::Positional))
                .count()
        },
        usize::from,
    );
    match &sig.ret {
        ResolvedReturnAbi::OptionTuple { fields } => ctx.tuple_return = Some(fields.clone()),
        ResolvedReturnAbi::Value { ty, temp }
        | ResolvedReturnAbi::ResultValue { ty, temp }
        | ResolvedReturnAbi::OptionValue { ty, temp } => {
            ctx.value_return = Some(ValueReturnAbi {
                ty: ty.clone(),
                temp: *temp,
                // `Result<T>` / `Option<T>` with `#[ret(temp = N)]` trees take the false exit
                // with `return None;` (or `return false;` when T is not bool), so a caller's `?`
                // runs its own cleanups.
                allow_none: matches!(
                    sig.ret,
                    ResolvedReturnAbi::ResultValue { .. } | ResolvedReturnAbi::OptionValue { .. }
                ),
                option: matches!(sig.ret, ResolvedReturnAbi::OptionValue { .. }),
                in_place: true,
                what: "tree",
            });
        }
        _ => {}
    }
    // Temp-bound params are snapshotted into locals at entry (temps are shared with callees).
    let mut positional = 0usize;
    for p in &sig.params {
        match p.slot {
            AbiParamSlot::Positional => {
                ctx.positional_params
                    .insert(positional, (p.name.clone(), p.is_mut));
                ctx.bind_var(
                    p.name.clone(),
                    Binding::BhavParam {
                        index: positional,
                        ty: p.ty.clone(),
                        mutable: p.is_mut,
                    },
                );
                positional += 1;
            }
            AbiParamSlot::StackObj => {
                unreachable!("cursor::desugar_file removes '#[stack_obj]' parameters")
            }
            AbiParamSlot::Temp(n) => {
                if !stmts_mention_ident(&d.body, &p.name) {
                    // Unused `#[temp(n)]` pass-through parameter: emits zero snapshot instructions
                    // and allocates zero frame locals (keeps `locals = 0` and `last_result` exact).
                    continue;
                }
                let local = ctx.fresh(&format!("p_{}", p.name));
                ctx.emit_let(&local, mir::Opnd::temp(n));
                ctx.record_option_alias(&local);
                ctx.bind_var(
                    p.name.clone(),
                    Binding::Local {
                        air_name: local,
                        ty: p.ty.clone(),
                    },
                );
            }
        }
    }
    ctx.lower_stmts(&d.body)?;
    if ctx.inherit_tree
        && !checking_inherited_sim
        && let Some(display) = &ctx.tree_display
    {
        let mut facts = env.inherit_calls.borrow_mut();
        if ctx.inherit_mutates_me {
            facts.mutates_me.insert(display.clone());
        }
        if ctx.inherit_mutates_stack_obj {
            facts.mutates_stack_obj.insert(display.clone());
        }
    }
    // `no_trailing_return` goes to `.air` only on the `return true;` added here: a body that
    // always returns has no trailing node to leave out.
    let mut frame = frame;
    if !frame.empty && !stmts_always_return(&d.body, env, &t.owner_module, true) {
        ctx.emit_all_cleanups()?;
        ctx.emit(mir::Inst::ret(mir::Ret::True));
    } else {
        frame.no_trailing_return = false;
    }
    if let Some(probe) = probe {
        probe.events = ctx.em.events().to_vec();
        probe.marks = std::mem::take(&mut ctx.stmt_marks);
    }
    let mut air = AirTrees::default();
    write_framed_tree(
        &mut air, ctx, sig.id, &d.label, &frame, positional, &d.ident,
    )?;
    Ok(air
        .into_single()
        .expect("write_framed_tree writes one tree"))
}

/// Finishes `ctx` and writes it as tree `id` with the `.air` header of its `#[frame(...)]`
/// (`frame` is the default when there is none), checked against its `positional` parameter
/// count. `name` is the tree's name in diagnostics.
pub(super) fn write_framed_tree(
    trees_air: &mut AirTrees,
    ctx: TreeLowerer<'_>,
    id: u16,
    label: &str,
    frame: &TreeFrame,
    positional: usize,
    name: &str,
) -> Result<()> {
    let mut header: Vec<HeaderField> = Vec::new();
    match frame.args {
        Some(args) if usize::from(args) < positional => {
            return Err(Error::at(
                frame.span,
                format!(
                    "'args = {args}' on fn '{name}' is below its {positional} positional parameter(s)"
                ),
            ));
        }
        Some(args) => header.push(HeaderField::Args(usize::from(args))),
        None if positional > 0 => header.push(HeaderField::Args(positional)),
        None => {}
    }
    if let Some(locals) = frame.locals {
        header.push(HeaderField::Locals(locals));
    } else {
        ctx.push_frame_floor(&mut header);
    }
    if let Some(format) = frame.format {
        if !(0x8000..=0x8002).contains(&format) {
            return Err(Error::at(
                frame.span,
                format!(
                    "'format = {format:#06x}' on fn '{name}' is not a supported BHAV format (0x8000, 0x8001, or 0x8002)"
                ),
            ));
        }
        // Formats 0x8000 and 0x8001 give a call frame at most four arguments.
        let args = frame.args.map_or(positional, usize::from);
        if format != 0x8002 && args > 4 {
            return Err(Error::at(
                frame.span,
                format!(
                    "'format = {format:#06x}' on fn '{name}' allows at most 4 arguments, not {args}"
                ),
            ));
        }
        header.push(HeaderField::Format(format));
    }
    if let Some(revision) = frame.revision {
        header.push(HeaderField::Revision(revision));
    }
    if let Some(kind) = frame.kind {
        header.push(HeaderField::Kind(kind));
    }
    if frame.share_tails {
        header.push(HeaderField::ShareTails);
    }
    if frame.dead_false_error {
        header.push(HeaderField::DeadFalse);
    }
    if frame.loop_draws_break {
        header.push(HeaderField::LoopDraws);
    }
    if frame.keep_layout {
        header.push(HeaderField::KeepLayout);
    }
    if frame.packed {
        header.push(HeaderField::Packed);
    }
    if let Some(order) = &frame.node_order {
        header.push(HeaderField::NodeOrder(order.clone()));
    }
    if !frame.dead_nodes.is_empty() {
        header.push(HeaderField::DeadNodes(frame.dead_nodes.clone()));
    }
    let rewrites = frame.share_tails
        || frame.node_order.is_some()
        || frame.dead_false_error
        || frame.loop_draws_break
        || !frame.dead_nodes.is_empty();
    // `no_trailing_return` is decided on the finished text, once the passes have run.
    let wide_call = ctx.wide_call.clone();
    let narrow_callees: Vec<u16> = ctx.narrow_callees.iter().copied().collect();
    if rewrites {
        if let Some((span, callee)) = &ctx.wide_call {
            let (option, effect) = if frame.share_tails {
                ("share_tails", "moves nodes")
            } else if frame.node_order.is_some() {
                ("node_order", "moves nodes")
            } else if !frame.dead_nodes.is_empty() {
                ("dead_nodes", "moves nodes")
            } else if frame.dead_false_error {
                ("dead_false", "rewrites false branches")
            } else {
                ("loop_draws", "rewrites false branches")
            };
            return Err(Error::at(
                *span,
                format!(
                    "fn '{name}' has '{option}', which {effect}, but this call passes its \
                     arguments inline {callee}: the callee reads those past the fourth from the \
                     nodes after the call"
                ),
            ));
        }
        if !narrow_callees.is_empty() {
            header.push(HeaderField::NarrowCallees(narrow_callees.clone()));
        }
    }
    let event_local = ctx.event_local;
    if let (Some((espan, _)), Some(sleep)) = (event_local, ctx.sleep_span) {
        return Err(Error::at(
            espan,
            format!(
                "animate(event_local:) is a raw animate op, and a tree cannot mix raw ops with sleep() (line {}): use 'local:' with a variable, or move the sleep to another tree",
                sleep.line
            ),
        ));
    }
    // A 0-node tree keeps no entry code either (temp-bound parameter snapshots).
    let body = if frame.empty {
        mir::Finished::from_nodes(Vec::new())
    } else {
        ctx.finish()?
    };
    if let (Some((espan, slot)), Some(locals)) = (event_local, frame.locals) {
        // `.air` grows the frame to fit the named locals (after an explicit `local[0]` pin).
        let used = mir::count_frame_locals(body.stmts());
        if used > usize::from(locals) || usize::from(slot) < used {
            return Err(Error::at(
                espan,
                format!(
                    "animate(event_local: {slot}) must lie outside the frame, but tree '{name}' needs {used} local(s) and declares 'locals = {locals}'"
                ),
            ));
        }
    }
    // The `.air` backend leaves out the final `return true;`: only when the passes kept it
    // (a body they found always returns has none to leave out), and only when no call reads
    // inline arguments from the node after it.
    if frame.no_trailing_return && body.last_line_is("return true;") {
        if !rewrites {
            if let Some((span, callee)) = &wide_call {
                return Err(Error::at(
                    *span,
                    format!(
                        "fn '{name}' has 'no_trailing_return', which leaves out its last node, \
                         but this call passes its arguments inline {callee}: the callee reads \
                         those past the fourth from the nodes after the call"
                    ),
                ));
            }
            if !narrow_callees.is_empty() {
                header.push(HeaderField::NarrowCallees(narrow_callees));
            }
        }
        header.push(HeaderField::NoTrailingReturn);
    }
    trees_air.push(AirTree {
        head: TreeHead::tree(id, label, header),
        body,
    });
    Ok(())
}

pub(super) fn emit_guard_tree(
    air: &mut AirTrees,
    env: &ObjectEnv<'_>,
    owner_module: &str,
    tree_id: u16,
    label: &str,
    guard: &GuardDecl,
    // `Some(params)` for a functional's guard, which an object may run; `None` for an
    // interaction's.
    functional: Option<&[crate::v2::ast::FnParam]>,
) -> Result<()> {
    let object_reachable = functional.is_some();
    let func_params = functional.unwrap_or(&[]);
    let needs_self_save = match &guard.kind {
        GuardBody::Expr(e) => {
            expr_may_clobber_stack_obj(e, env, owner_module, true, Some(&guard.sim_binding), 0)
        }
        GuardBody::Block(stmts) => {
            stmts_may_clobber_stack_obj(stmts, env, owner_module, true, Some(&guard.sim_binding), 0)
        }
    };
    let mut ctx = TreeLowerer::new(
        env,
        TreeContext::SimOnObject {
            sim_name: guard.sim_binding.clone(),
        },
        owner_module,
        needs_self_save,
    );
    ctx.set_self_receiver(guard.receiver, format!("guard '{label}'"));
    ctx.object_reachable = object_reachable;
    let mut stack_ops = ExplicitStackOps::default();
    ctx.reassigns_stack_obj = match &guard.kind {
        GuardBody::Expr(e) => ExplicitStackOps::for_tree().in_expr(e, env, owner_module, true),
        GuardBody::Block(stmts) => {
            ExplicitStackOps::for_tree().in_stmts(stmts, env, owner_module, true)
        }
    };
    ctx.begin_body(match &guard.kind {
        GuardBody::Expr(e) => stack_ops.in_expr(e, env, owner_module, true),
        GuardBody::Block(stmts) => stack_ops.in_stmts(stmts, env, owner_module, true),
    });
    if let Some(ref auto_name) = guard.autonomous_binding {
        ctx.bind_var(auto_name.clone(), Binding::AutonomousFlag);
    }
    ctx.frame_args = if guard.autonomous_binding.is_some() {
        1
    } else {
        func_params.len()
    };
    for (pidx, fp) in func_params.iter().enumerate() {
        ctx.bind_func_param(&fp.name, pidx, &fp.ty, fp.span)?;
    }
    match &guard.kind {
        GuardBody::Expr(expr) => {
            ctx.reject_ambient_param_exprs(&[expr])?;
            ctx.emit_return_bool_expr(expr)?;
        }
        GuardBody::Block(stmts) => {
            env.check_definite_init(stmts, owner_module, true)?;
            ctx.lower_stmts(stmts)?;
            if !stmts_always_return(stmts, env, owner_module, true) {
                ctx.emit_all_cleanups()?;
                ctx.emit(mir::Inst::ret(mir::Ret::True));
            }
        }
    }
    let arg_count = if guard.autonomous_binding.is_some() {
        1
    } else {
        func_params.len()
    };
    let mut header = Vec::new();
    if arg_count > 0 {
        header.push(HeaderField::Args(arg_count));
    }
    ctx.push_frame_floor(&mut header);
    air.push(AirTree {
        head: TreeHead::tree(tree_id, label, header),
        body: ctx.finish()?,
    });
    Ok(())
}

/// Conservative check for whether identifier `name` appears anywhere inside `stmts`
/// (used to elide zero-read `#[temp(n)]` pass-through parameter snapshots).
fn stmts_mention_ident(stmts: &[V2Stmt], name: &str) -> bool {
    stmts.iter().any(|s| match s {
        V2Stmt::Let { init, .. } => expr_mentions_ident(init, name),
        V2Stmt::LetSome {
            init, else_body, ..
        } => expr_mentions_ident(init, name) || stmts_mention_ident(else_body, name),
        V2Stmt::IfLetSome {
            init,
            then_body,
            else_body,
            ..
        } => {
            expr_mentions_ident(init, name)
                || stmts_mention_ident(then_body, name)
                || stmts_mention_ident(else_body, name)
        }
        V2Stmt::Assign { target, value, .. } => {
            expr_mentions_ident(target, name) || expr_mentions_ident(value, name)
        }
        V2Stmt::WithLock {
            lock_expr, body, ..
        } => expr_mentions_ident(lock_expr, name) || stmts_mention_ident(body, name),
        V2Stmt::Guard { init, body, .. } => {
            init.exprs()
                .into_iter()
                .any(|e| expr_mentions_ident(e, name))
                || init
                    .bodies()
                    .into_iter()
                    .any(|b| stmts_mention_ident(b, name))
                || stmts_mention_ident(body, name)
        }
        V2Stmt::Release { name: g, .. } => g == name,
        V2Stmt::Defer { body, .. } | V2Stmt::Block { body, .. } => stmts_mention_ident(body, name),
        V2Stmt::While { cond, body, .. } => {
            expr_mentions_ident(cond, name) || stmts_mention_ident(body, name)
        }
        V2Stmt::ForEach {
            iter,
            body,
            else_body,
            ..
        } => {
            let iter_hit = iter
                .exprs()
                .into_iter()
                .any(|e| expr_mentions_ident(e, name));
            iter_hit
                || stmts_mention_ident(body, name)
                || else_body
                    .as_deref()
                    .is_some_and(|eb| stmts_mention_ident(eb, name))
        }
        V2Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            expr_mentions_ident(cond, name)
                || stmts_mention_ident(then_body, name)
                || stmts_mention_ident(else_body, name)
        }
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            expr_mentions_ident(scrutinee, name)
                || arms.iter().any(|a| stmts_mention_ident(&a.body, name))
        }
        V2Stmt::Return { value, .. } => {
            value.as_ref().is_some_and(|v| expr_mentions_ident(v, name))
        }
        V2Stmt::Expr { expr, .. } => expr_mentions_ident(expr, name),
        V2Stmt::RawAir { code, .. } => code.contains(name),
        V2Stmt::Break { .. }
        | V2Stmt::Continue { .. }
        | V2Stmt::ReturnError { .. }
        | V2Stmt::LetUninit { .. } => false,
    })
}

pub(super) fn expr_mentions_ident(expr: &V2Expr, name: &str) -> bool {
    match expr {
        V2Expr::Ident(_, n) => n == name,
        V2Expr::Path(_, segs) => segs.iter().any(|s| s == name),
        V2Expr::Field { base, .. } => expr_mentions_ident(base, name),
        V2Expr::Index { base, index, .. } => {
            expr_mentions_ident(base, name) || expr_mentions_ident(index, name)
        }
        V2Expr::Deref { inner, .. }
        | V2Expr::MutRef { inner, .. }
        | V2Expr::Unary { inner, .. }
        | V2Expr::Unsafe { inner, .. }
        | V2Expr::Try { inner, .. } => expr_mentions_ident(inner, name),
        V2Expr::Binary { lhs, rhs, .. } => {
            expr_mentions_ident(lhs, name) || expr_mentions_ident(rhs, name)
        }
        V2Expr::Tuple(_, items) | V2Expr::Array(_, items) => {
            items.iter().any(|it| expr_mentions_ident(it, name))
        }
        V2Expr::Call { callee, args, .. } => {
            expr_mentions_ident(callee, name)
                || args.iter().any(|a| expr_mentions_ident(&a.value, name))
        }
        V2Expr::MethodCall { receiver, args, .. } => {
            expr_mentions_ident(receiver, name)
                || args.iter().any(|a| expr_mentions_ident(&a.value, name))
        }
        V2Expr::If {
            cond,
            then_value,
            else_value,
            ..
        } => {
            expr_mentions_ident(cond, name)
                || expr_mentions_ident(then_value, name)
                || expr_mentions_ident(else_value, name)
        }
        V2Expr::Match {
            scrutinee, arms, ..
        } => {
            expr_mentions_ident(scrutinee, name)
                || arms.iter().any(|a| expr_mentions_ident(&a.value, name))
        }
        V2Expr::Block { body, .. } => stmts_mention_ident(body, name),
        V2Expr::Closure { param, body, .. } => param == name || stmts_mention_ident(body, name),
        V2Expr::Int(..) | V2Expr::Bool(..) | V2Expr::Str(..) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(lines: &[&str]) -> ContextProbe {
        ContextProbe {
            events: lines
                .iter()
                .map(|l| match l.strip_prefix("if ") {
                    Some(cond) => mir::Event::If(mir::Cond::new(cond)),
                    None if *l == "}" => mir::Event::End,
                    None => mir::Event::Inst(mir::Inst::new(l)),
                })
                .collect(),
            marks: (0..lines.len()).map(|i| (i, Span::new(i + 1, 1))).collect(),
        }
    }

    /// Two passes compare by their typed lines up to the locals' names and the entry save's.
    #[test]
    fn differing_statement_compares_typed_lines_up_to_locals() {
        let a = probe(&[
            "let a = 1;",
            "if a == 0",
            "a := __self_obj;",
            "}",
            "x := a;",
        ]);
        let same = probe(&[
            "let b = 1;",
            "if b == 0",
            "b := __saved_stack_obj;",
            "}",
            "x := b;",
        ]);
        assert_eq!(differing_statement(&a, &same), None);
        let differs = probe(&[
            "let b = 1;",
            "if b == 0",
            "b := __self_obj;",
            "}",
            "x := 3;",
        ]);
        assert_eq!(differing_statement(&a, &differs), Some(Span::new(5, 1)));
        let shorter = probe(&["let b = 1;", "if b == 0"]);
        assert_eq!(differing_statement(&a, &shorter), Some(Span::new(3, 1)));
        // A changed comparison is the statement that differs, whatever the local is named.
        let negated = probe(&[
            "let c = 1;",
            "if c != 0",
            "c := __self_obj;",
            "}",
            "x := c;",
        ]);
        assert_eq!(differing_statement(&a, &negated), Some(Span::new(2, 1)));
        // A field after `.` is no local: `bcon.a` and `bcon.b` differ though `a`, `b` rename.
        let fa = probe(&["let a;", "temp[0] := bcon.a;"]);
        let fb = probe(&["let b;", "temp[0] := bcon.b;"]);
        assert_eq!(differing_statement(&fa, &fb), Some(Span::new(2, 1)));
        let fc = probe(&["let c;", "temp[0] := bcon.a;"]);
        assert_eq!(differing_statement(&fa, &fc), None);
    }
}
