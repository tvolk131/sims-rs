//! Allocating the object's private BHAV ids and checking its helper and tree names.

use super::merge::{LifecycleHooks, ObjectUnits};
use super::*;

/// Hands out deterministic private BHAV IDs (`4096..=8191`) around the claimed ones.
pub(super) struct TreeIdAllocator {
    /// Every claimed ID (pinned or allocated).
    pub(super) used_tree_ids: BTreeSet<u16>,
    next_tree_id: u16,
}

impl TreeIdAllocator {
    /// The `pinned` ID, else `preferred` when it is free, else the lowest free ID.
    pub(super) fn alloc_tree_id(
        &mut self,
        pinned: Option<u16>,
        preferred: Option<u16>,
        span: Span,
    ) -> Result<u16> {
        if let Some(id) = pinned {
            return Ok(id);
        }
        if let Some(pref) = preferred
            && !self.used_tree_ids.contains(&pref)
        {
            self.used_tree_ids.insert(pref);
            return Ok(pref);
        }
        while self.used_tree_ids.contains(&self.next_tree_id) {
            self.next_tree_id = self
                .next_tree_id
                .checked_add(1)
                .filter(|&id| id <= 8191)
                .ok_or_else(|| Error::at(span, "exhausted private BHAV ID range 4096..=8191"))?;
        }
        let id = self.next_tree_id;
        self.used_tree_ids.insert(id);
        self.next_tree_id += 1;
        Ok(id)
    }
}

/// The lifecycle trees' IDs, and whether `Init` and `Main` are written.
#[derive(Clone, Copy)]
pub(super) struct LifecycleIds {
    pub(super) generate_init: bool,
    pub(super) generate_main: bool,
    pub(super) init_id: u16,
    pub(super) main_id: u16,
    pub(super) load_id: Option<u16>,
    pub(super) reset_id: Option<u16>,
    pub(super) cleanup_id: Option<u16>,
}

/// The object's allocated BHAV IDs and the allocator for the trees lowered later.
pub(super) struct TreeIds {
    pub(super) alloc: TreeIdAllocator,
    pub(super) lifecycle: LifecycleIds,
    /// The standalone `#[bhav] fn`s' IDs by ident.
    tree_ids: BTreeMap<String, u16>,
    pub(super) private_trees: BTreeSet<u16>,
}

/// Allocates deterministic private BHAV IDs (`4096..=8191`), respecting `#[id]` / `#[guard_id]`.
pub(super) fn allocate_tree_ids(
    obj: &ObjectDecl,
    hooks: &LifecycleHooks,
    units: &ObjectUnits,
    env: &ObjectEnv<'_>,
) -> Result<TreeIds> {
    let &LifecycleHooks {
        ref init_blocks,
        init_pinned_id,
        ref main_block,
        main_pinned_id,
        ref load_blocks,
        load_pinned_id,
        ref reset_blocks,
        reset_pinned_id,
        ref cleanup_blocks,
        cleanup_pinned_id,
        ref lifecycle_frames,
    } = hooks;
    let ObjectUnits {
        functionals,
        interactions,
        tree_members,
        ..
    } = units;
    let mut pinned_ids = BTreeSet::new();
    let mut register_pinned = |id: u16, span: Span| -> Result<()> {
        if !(4096..=8191).contains(&id) {
            return Err(Error::at(
                span,
                format!("#[id({id})] must be in private BHAV range 4096..=8191"),
            ));
        }
        if !pinned_ids.insert(id) {
            return Err(Error::at(
                span,
                format!("duplicate pinned BHAV #[id({id})]"),
            ));
        }
        Ok(())
    };
    if let Some(id) = init_pinned_id {
        register_pinned(id, obj.span)?;
    }
    if let Some(id) = main_pinned_id {
        register_pinned(id, obj.span)?;
    }
    if let Some(id) = load_pinned_id {
        register_pinned(id, obj.span)?;
    }
    if let Some(id) = reset_pinned_id {
        register_pinned(id, obj.span)?;
    }
    if let Some(id) = cleanup_pinned_id {
        register_pinned(id, obj.span)?;
    }
    for f in functionals {
        if let Some(id) = f.decl.pinned_guard_id {
            register_pinned(id, f.decl.span)?;
        }
        if let Some(id) = f.decl.pinned_id {
            register_pinned(id, f.decl.span)?;
        }
    }
    // The interactions of one method share its action tree and those naming one guard method
    // its guard tree: the same pin repeated on them reserves the tree once.
    // Keyed as lowering shares them: the method's span for its action; the guard method's
    // span (or, for a lock-only guard, the method's) with the `lock` composed in.
    let mut shared_pins: Vec<(&str, Span, u16)> = Vec::new();
    for inter in interactions {
        let mut register_once = |key: Option<Span>, id: u16| -> Result<()> {
            if let Some(span) = key {
                let entry = (inter.owner_module.as_str(), span, id);
                if shared_pins.contains(&entry) {
                    return Ok(());
                }
                shared_pins.push(entry);
            }
            register_pinned(id, inter.decl.span)
        };
        let method = inter.decl.method.as_ref().map(|(_, span)| *span);
        if let Some(id) = inter.decl.pinned_guard_id {
            let guard = inter
                .decl
                .guard
                .as_ref()
                .and_then(|g| method.map(|_| g.span));
            register_once(guard, id)?;
        }
        if let Some(id) = inter.decl.pinned_id {
            register_once(method, id)?;
        }
    }
    for t in tree_members {
        if let Some(id) = t.decl.pinned_id {
            register_pinned(id, t.decl.span)?;
        }
    }

    let mut alloc = TreeIdAllocator {
        used_tree_ids: pinned_ids,
        next_tree_id: 4096u16,
    };

    // An asset overlay keeps the base definitions' entry points
    // (`crate::v2::OverlayLoweringGuard`): it gets no generated `Init` tree that would write
    // nothing but zero defaults (a new object's attributes start at zero), and no idle `Main`.
    let overlay = crate::v2::overlay_lowering();
    let generate_init = !overlay
        || !init_blocks.is_empty()
        || lifecycle_frames.contains_key("Init")
        || functionals.iter().any(|f| f.decl.score.is_some())
        || env
            .states
            .values()
            .any(|s| !s.skip_zero_init && s.init.is_some());
    let generate_main = !overlay || main_block.is_some() || lifecycle_frames.contains_key("Main");
    let init_id = if generate_init {
        alloc.alloc_tree_id(init_pinned_id, Some(4096), obj.span)?
    } else {
        0
    };
    let main_id = if generate_main {
        alloc.alloc_tree_id(main_pinned_id, Some(4097), obj.span)?
    } else {
        0
    };
    // Standalone `#[bhav] fn` IDs are allocated up front so bodies (and siblings) can `call` them.
    let mut tree_ids: BTreeMap<String, u16> = BTreeMap::new();
    // The trees no other object may run by name: plain `#[bhav] fn`s that are not `pub`
    // (an interaction's or a callback's tree is the engine's to run, so it needs no `pub`).
    let mut private_trees: BTreeSet<u16> = BTreeSet::new();
    for t in tree_members {
        let id = alloc.alloc_tree_id(t.decl.pinned_id, None, t.decl.span)?;
        tree_ids.insert(t.decl.ident.clone(), id);
        if !t.decl.is_pub && t.decl.interactions.is_empty() && t.decl.callbacks.is_empty() {
            private_trees.insert(id);
        }
    }
    let load_id = if load_blocks.is_empty() {
        None
    } else {
        Some(alloc.alloc_tree_id(load_pinned_id, None, obj.span)?)
    };
    let reset_id = if reset_blocks.is_empty() {
        None
    } else {
        Some(alloc.alloc_tree_id(reset_pinned_id, None, obj.span)?)
    };
    let cleanup_id = if cleanup_blocks.is_empty() {
        None
    } else {
        Some(alloc.alloc_tree_id(cleanup_pinned_id, None, obj.span)?)
    };

    Ok(TreeIds {
        alloc,
        lifecycle: LifecycleIds {
            generate_init,
            generate_main,
            init_id,
            main_id,
            load_id,
            reset_id,
            cleanup_id,
        },
        tree_ids,
        private_trees,
    })
}

/// Validates unused helper functions and rejects method-name collisions with built-in `self.*`
/// methods or declared `impl Object` lifecycle hooks.
pub(super) fn check_helper_names(
    hooks: &LifecycleHooks,
    tree_members: &[OwnedTree],
    env: &ObjectEnv<'_>,
) -> Result<()> {
    let LifecycleHooks {
        init_blocks,
        main_block,
        load_blocks,
        reset_blocks,
        cleanup_blocks,
        ..
    } = hooks;
    let declared_hooks: BTreeSet<&str> = [
        (!init_blocks.is_empty()).then_some("init"),
        main_block.is_some().then_some("run"),
        (!load_blocks.is_empty()).then_some("load"),
        (!reset_blocks.is_empty()).then_some("reset"),
        (!cleanup_blocks.is_empty()).then_some("cleanup"),
    ]
    .into_iter()
    .flatten()
    .collect();
    for (_, fn_decl) in env.local_fns.values() {
        validate_helper_self_usage(fn_decl, true)?;
        if fn_decl.receiver != SelfReceiver::None && is_self_builtin_method(&fn_decl.name) {
            return Err(Error::at(
                fn_decl.span,
                format!(
                    "method '{}' collides with built-in 'self.{}()' method: choose a different name",
                    fn_decl.name, fn_decl.name
                ),
            ));
        }
        if fn_decl.receiver != SelfReceiver::None && declared_hooks.contains(fn_decl.name.as_str())
        {
            return Err(Error::at(
                fn_decl.span,
                format!(
                    "method '{}' collides with lifecycle hook 'impl Object {{ fn {}(...) }}' on this object",
                    fn_decl.name, fn_decl.name
                ),
            ));
        }
    }
    for t in tree_members {
        if t.decl.receiver != SelfReceiver::None && is_self_builtin_method(&t.decl.ident) {
            return Err(Error::at(
                t.decl.span,
                format!(
                    "'#[bhav] fn {}' collides with built-in 'self.{}()' method: choose a different name",
                    t.decl.ident, t.decl.ident
                ),
            ));
        }
        if t.decl.receiver != SelfReceiver::None && declared_hooks.contains(t.decl.ident.as_str()) {
            return Err(Error::at(
                t.decl.span,
                format!(
                    "'#[bhav] fn {}' collides with lifecycle hook 'impl Object {{ fn {}(...) }}' on this object",
                    t.decl.ident, t.decl.ident
                ),
            ));
        }
    }
    Ok(())
}

/// Gives the standalone trees' signatures their IDs and registers the lifecycle hooks the
/// object's code may call (`self.init()`, ...).
pub(super) fn register_tree_ids(
    env: &mut ObjectEnv<'_>,
    hooks: &LifecycleHooks,
    functionals: &[OwnedFunctional],
    ids: &TreeIds,
) {
    let LifecycleHooks {
        init_blocks,
        main_block,
        load_blocks,
        reset_blocks,
        cleanup_blocks,
        lifecycle_frames,
        ..
    } = hooks;
    let tree_ids = &ids.tree_ids;
    let LifecycleIds {
        init_id,
        main_id,
        load_id,
        reset_id,
        cleanup_id,
        ..
    } = ids.lifecycle;
    for (ident, sig) in &mut env.trees {
        sig.id = tree_ids[ident];
    }
    // `self.init()` / `self.run()` / `self.load()` / `self.reset()` / `self.cleanup()` call
    // the object's own lifecycle hook, an object tree with no parameters (`call ID(temps)`).
    // A hook the call cannot enter at its start, or whose frame reads more argument words
    // than the 8 temps, is refused at the call.
    let init_mutates_self = init_blocks
        .iter()
        .any(|b| b.receiver == SelfReceiver::MutRef)
        || functionals.iter().any(|f| f.decl.score.is_some())
        || env.states.values().any(|s| !s.skip_zero_init);
    let init_recv = if init_mutates_self {
        SelfReceiver::MutRef
    } else {
        SelfReceiver::Ref
    };
    let run_recv = main_block
        .as_ref()
        .map_or(SelfReceiver::MutRef, |b| b.receiver);
    let blocks_recv = |blocks: &[OwnedStmtBlock]| {
        if blocks.iter().any(|b| b.receiver == SelfReceiver::MutRef) {
            SelfReceiver::MutRef
        } else {
            SelfReceiver::Ref
        }
    };
    let blocks_returns_bool = |blocks: &[OwnedStmtBlock]| blocks.iter().any(|b| b.returns_bool);
    for (name, label, id, recv, returns_bool) in [
        (
            "init",
            "Init",
            (!init_blocks.is_empty()).then_some(init_id),
            init_recv,
            blocks_returns_bool(init_blocks),
        ),
        (
            "run",
            "Main",
            main_block.is_some().then_some(main_id),
            run_recv,
            main_block.as_ref().is_some_and(|b| b.returns_bool),
        ),
        (
            "load",
            "Load",
            load_id,
            blocks_recv(load_blocks),
            blocks_returns_bool(load_blocks),
        ),
        (
            "reset",
            "Reset",
            reset_id,
            blocks_recv(reset_blocks),
            blocks_returns_bool(reset_blocks),
        ),
        (
            "cleanup",
            "Cleanup",
            cleanup_id,
            blocks_recv(cleanup_blocks),
            blocks_returns_bool(cleanup_blocks),
        ),
    ] {
        let Some(id) = id else {
            continue;
        };
        let frame = lifecycle_frames.get(label);
        let args = frame.and_then(|f| f.args).map_or(0, usize::from);
        let entry = if frame.and_then(|f| f.kind) == Some(4) {
            Err(format!(
                "'self.{name}()' cannot call the object's '{name}' hook: its frame is kind 4, so a call enters it at the node 'temp[0]' names, not at its start"
            ))
        } else if args > 8 {
            Err(format!(
                "'self.{name}()' passes the 8 temps, and the object's '{name}' hook reads {args} argument words ('#[frame(args = {args})]')"
            ))
        } else {
            Ok(CallableSig {
                display: format!("the object's '{name}' hook"),
                id,
                context: CallContext::ObjectSelf,
                receiver: recv,
                params: Vec::new(),
                ret: if returns_bool {
                    ResolvedReturnAbi::Bool
                } else {
                    ResolvedReturnAbi::Void
                },
                frame_args: Some(args),
                ctx: ContextSig::default(),
                cursor_param: false,
            })
        };
        env.lifecycle_trees.insert(name, entry);
    }
}
