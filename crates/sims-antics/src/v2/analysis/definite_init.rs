//! Definite initialization: the first unassigned read of a local.

use super::*;

mod events;
mod stmt_events;
use events::{
    effective_cleanup_read, expr_events, invalidate_mutated_expr_flags, invalidate_mutated_flags,
    is_exhaustive_match, scan_expr_closures, stmt_leaves_any, stmt_may_exit_scope,
    summarize_events,
};
use stmt_events::stmt_events;

/// `std::rel`'s non-creating reads. Each is one `Rel::...try_get(&mut *value)` chain, so a
/// call that surely names the `std` helper (the definite-init check's `user` callback says it
/// is not a user function) writes its `&mut` argument only when it returns true, and never
/// reads it.
pub const REL_TRY_HELPERS: [&str; 4] = [
    "try_daily",
    "try_lifetime",
    "try_daily_to_me",
    "try_lifetime_to_me",
];

/// Whether a bare call to `name`, resolved to `decl` in `module` (`local`: a function an
/// object declares), is `std::rel`'s own [`REL_TRY_HELPERS`] one under its own name.
/// - **Name:** An alias (`use std::rel::try_lifetime as try_daily`) is not: the definite-init
///   check tells the helpers apart by the name at the call, so an aliased one is an ordinary
///   call there.
/// - **Body:** The module's name alone does not make it the built-in one (a pack's resolver
///   may supply a module of that name), so `decl` must be the built-in declaration itself,
///   whose body is the one `try_get` chain the out semantics rest on.
pub(crate) fn is_std_rel_try(module: &str, decl: &FnDecl, name: &str, local: bool) -> bool {
    !local
        && module == "std::rel"
        && decl.name == name
        && REL_TRY_HELPERS.contains(&name)
        && builtin_rel_try().iter().any(|builtin| builtin == decl)
}

/// The built-in `std::rel` declarations of the [`REL_TRY_HELPERS`], as the resolver parses them.
fn builtin_rel_try() -> &'static [FnDecl] {
    static FNS: std::sync::OnceLock<Vec<FnDecl>> = std::sync::OnceLock::new();
    FNS.get_or_init(|| {
        crate::v2::parser::parse_v2_std_file(include_str!("../std/rel.antics"))
            .map(|f| {
                f.items
                    .into_iter()
                    .filter_map(|i| match i {
                        V2Item::Fn(f) if REL_TRY_HELPERS.contains(&f.name.as_str()) => Some(f),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
}

#[derive(Clone, Copy)]
enum Event {
    Read(Span),
    /// Definite assignment on every normal-exit path (via an actual assignment / out-write).
    Write,
    /// Definite assignment on normal fallthrough ONLY because an alternative branch exited
    /// early (e.g. `if !try_get(&mut x) { break 'done; }`, or a `match` arm that `break`s).
    /// Counts as initialized for subsequent statements in the same block, but is dropped at a
    /// block/loop boundary when an unassigned `break` targets that boundary.
    GuardWrite,
    /// A new binding of the name: what follows reads that one.
    Shadow,
}
type FlagWrites = BTreeMap<String, (bool, bool)>;
/// Labels of `break` statements executed while `name` is still unassigned (`None` = unlabelled
/// `break` targeting the innermost enclosing loop).
type UnwrittenBreaks = BTreeSet<Option<String>>;
/// Active raw jumps executed while `name` was still uninitialized that may skip subsequent
/// assignments before landing at a later `@label:` or numeric node target.
#[derive(Default)]
struct RawBypass {
    pending_labels: BTreeSet<String>,
    numeric_jump: bool,
}
impl RawBypass {
    fn is_active(&self) -> bool {
        self.numeric_jump || !self.pending_labels.is_empty()
    }
}

#[derive(Clone, Copy)]
struct Cx<'a> {
    name: &'a str,
    user: &'a dyn Fn(&str) -> bool,
    raw_edges: bool,
    enums: &'a BTreeMap<String, Option<Vec<String>>>,
    /// Earliest uninitialized read inside an active enclosing cleanup (runs on early
    /// exits like `return`, `return error`, `?`, `break`, `continue`).
    cleanup_read: Option<Span>,
    /// Tree-wide pending raw jumps taken while `name` was still uninitialized.
    raw_bypass: &'a std::cell::RefCell<RawBypass>,
}

/// Outcome of a condition edge for definite-initialization analysis of `name`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CondWrite {
    /// This boolean outcome cannot be reached (e.g., `false` evaluating to `true`, or a
    /// diverging `if`/`match` arm). Acts as the identity element for path merges without
    /// pretending an unreachable edge actually wrote `name`.
    Unreachable,
    /// Every reachable path yielding this outcome definitely wrote `name`.
    Written,
    /// Some reachable path yielding this outcome may leave `name` unwritten.
    Unknown,
}

impl CondWrite {
    /// Sequential conjunction along one execution path (`a` then `b`).
    fn seq(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unreachable, _) | (_, Self::Unreachable) => Self::Unreachable,
            (Self::Written, _) | (_, Self::Written) => Self::Written,
            (Self::Unknown, Self::Unknown) => Self::Unknown,
        }
    }

    /// Merge across two alternative paths reaching the same boolean outcome.
    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unreachable, x) | (x, Self::Unreachable) => x,
            (Self::Written, Self::Written) => Self::Written,
            _ => Self::Unknown,
        }
    }
}

/// The first read of `name` that is not definitely preceded by an initialization on all
/// control-flow paths (`None` when every reachable read follows a definite assignment or pure-out
/// builtin write).
/// `raw_edges`: the body has a raw `->` edge, which may land past a statement that leaves.
pub fn first_unassigned_read(
    list: &[V2Stmt],
    name: &str,
    user: &dyn Fn(&str) -> bool,
    raw_edges: bool,
    enums: &BTreeMap<String, Option<Vec<String>>>,
) -> Option<Span> {
    let mut events = Vec::new();
    let mut flags = FlagWrites::new();
    let mut breaks = UnwrittenBreaks::new();
    let raw_bypass = std::cell::RefCell::new(RawBypass::default());
    let cx = Cx {
        name,
        user,
        raw_edges,
        enums,
        cleanup_read: None,
        raw_bypass: &raw_bypass,
    };
    stmt_events(list, None, false, &cx, &mut flags, &mut events, &mut breaks);
    match events.first()? {
        Event::Read(at) => Some(*at),
        Event::Write | Event::GuardWrite | Event::Shadow => None,
    }
}

/// Hard compiler definite-initialization check over a statement list (tree body, lifecycle hook,
/// guard body, or helper function body). Every unpinned `let [mut] x: T;` local must be
/// definitely initialized on all control-flow paths before any read; pinned `#[slot(N)] let x: T;`
/// frame words and bodies whose `raw { }` code addresses `local[N]` are exempt.
pub fn check_stmts_definite_init(
    stmts: &[V2Stmt],
    enums: &BTreeMap<String, Option<Vec<String>>>,
    user: &dyn Fn(&str) -> bool,
) -> Result<()> {
    let mut has_raw_local_slot = false;
    let mut raw_edges = false;
    walk_stmts(stmts, &mut |s| {
        if let V2Stmt::RawAir { code, .. } = s {
            let clean = air_code_only(code);
            has_raw_local_slot |= raw_indexes(&clean, "local");
            raw_edges |= clean.contains("->") || clean.contains("goto");
        }
    });
    if has_raw_local_slot {
        return Ok(());
    }
    fn check_list(
        list: &[V2Stmt],
        enums: &BTreeMap<String, Option<Vec<String>>>,
        user: &dyn Fn(&str) -> bool,
        raw_edges: bool,
    ) -> Result<()> {
        for (i, s) in list.iter().enumerate() {
            if let V2Stmt::LetUninit {
                name,
                ty,
                slot: None,
                param: None,
                ..
            } = s
                && let Some(at) =
                    first_unassigned_read(&list[i + 1..], name, user, raw_edges, enums)
            {
                let init_hint = match ty {
                    V2Type::Bool => format!("`let {name}: bool = false;`"),
                    V2Type::I16 => format!("`let {name}: i16 = 0;`"),
                    V2Type::ObjectId | V2Type::Guid => {
                        format!("`let {name}: {} = 0;`", ty.display_name())
                    }
                    _ => format!("`let {name}: {} = ...;`", ty.display_name()),
                };
                return Err(Error::at(
                    at,
                    format!(
                        "local '{name}' may be read before it is initialized; assign it on all paths before reading or initialize it where declared (e.g. {init_hint}; SimAntics frames reuse prior `frame_storage` words rather than zeroing locals on entry)"
                    ),
                ));
            }
            for b in nested_lists(s) {
                check_list(b, enums, user, raw_edges)?;
            }
            for e in stmt_exprs(s) {
                let mut err = None;
                walk_expr(e, &mut |x| {
                    if err.is_none()
                        && let V2Expr::Closure { body, .. } = x
                        && let Err(e) = check_list(body, enums, user, raw_edges)
                    {
                        err = Some(e);
                    }
                });
                if let Some(e) = err {
                    return Err(e);
                }
            }
        }
        Ok(())
    }
    check_list(stmts, enums, user, raw_edges)
}
