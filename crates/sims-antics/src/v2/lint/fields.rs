//! Typed engine fields, statement spans and read facts.

use super::*;

/// An engine cell with a typed name (`untyped_engine_field`).
#[derive(Debug, Clone, Copy)]
pub(super) struct TypedField {
    /// The indexed cell group (`data`, `person`, `slot`; empty for `global`).
    pub(super) cell: &'static str,
    pub(super) index: i64,
    pub(super) name: &'static str,
    /// Whether the typed name may be assigned.
    pub(super) writable: bool,
    /// The typed name is an `ObjectId`, the cell an `i16`.
    pub(super) object_id: bool,
}

const fn typed(
    cell: &'static str,
    index: i64,
    name: &'static str,
    writable: bool,
    object_id: bool,
) -> TypedField {
    TypedField {
        cell,
        index,
        name,
        writable,
        object_id,
    }
}

/// `self.data[N]` cells with an `i16` or `ObjectId` name, as lowering maps them
/// (`lower/lvalue.rs`, `lower/expr.rs`, `lower/tree.rs` `OBJECT_DATA_FIELDS`). `flags`
/// (`data[8]`), `allowed_heights` (`data[4]`), `wall_placement` (`data[13]`) and
/// `placement` (`data[42]`) are typed bitflags, which an `i16` use of the cell does not
/// always type-check as: [`OBJECT_WORDS`] proposes them, byte-checked.
pub(super) const SELF_FIELDS: &[TypedField] = &[
    typed("data", 0, "graphic", true, false),
    typed("data", 7, "room_impact", true, false),
    typed("data", 11, "id", false, true),
    typed("data", 15, "broken", true, false),
    typed("data", 25, "in_use", true, false),
    typed("data", 29, "room", false, false),
    typed("data", 31, "prep_score", true, false),
    typed("data", 32, "cook_score", true, false),
];

/// A Sim handle's cells with a name (`lower/expr.rs`, `lower/lvalue.rs`,
/// `lower/tree.rs` `SIM_PERSON_FIELDS`).
pub(super) const SIM_FIELDS: &[TypedField] = &[
    typed("data", 2, "container", false, true),
    typed("data", 11, "id", false, true),
    typed("data", 29, "room", false, false),
    typed("slot", 0, "hand", false, false),
    typed("person", 0, "posture", true, false),
    typed("person", 32, "visitor_kind", true, false),
    typed("person", 33, "priority", true, false),
    typed("person", 34, "pets_outside", true, false),
    typed("person", 56, "job_type", true, false),
    typed("person", 57, "job_level", true, false),
    typed("person", 58, "age", true, false),
    typed("person", 61, "family", true, false),
];

/// Object-data words every object (Sims included) names (`lower/tree.rs`
/// `OBJECT_DATA_WORDS`), past [`SELF_FIELDS`]: `untyped_engine_field` proposes them and
/// keeps a proposal that builds the same bytes (the typed words are not all `i16`).
pub(super) const OBJECT_WORDS: &[TypedField] = &[
    typed("data", 1, "facing", true, false),
    typed("data", 2, "container", false, true),
    typed("data", 4, "allowed_heights", true, false),
    typed("data", 5, "wall_adjacency", true, false),
    typed("data", 7, "room_impact", true, false),
    typed("data", 8, "flags", true, false),
    // v2.23: the route planner's cost switch, the placement rule on outdoor tiles, and the
    // object a Snap that did not fit collided with.
    typed("data", 10, "route_cost", true, false),
    typed("data", 30, "outdoor_rule", true, false),
    typed("data", 54, "snap_blocker", true, false),
    typed("data", 13, "wall_placement", true, false),
    typed("data", 15, "broken", true, false),
    // How a light source lights the lot (#495): 1 casts floor pools and light on Sims.
    typed("data", 16, "light_mode", true, false),
    typed("data", 27, "weight", true, false),
    typed("data", 28, "support_strength", true, false),
    typed("data", 40, "flags2", true, false),
    typed("data", 41, "value", true, false),
    typed("data", 42, "placement", true, false),
    typed("data", 43, "buy_flags", true, false),
    // The light the object gives (#491).
    typed("data", 51, "light", true, false),
    typed("data", 59, "category", true, false),
    // #541's words: every object names them, `stack_obj` and handles too (`self` spells
    // `graphic`, `in_use`, `prep_score` and `cook_score` from [`SELF_FIELDS`] first).
    typed("data", 0, "graphic", true, false),
    typed("data", 17, "pace", true, false),
    typed("data", 25, "in_use", true, false),
    typed("data", 31, "prep_score", true, false),
    typed("data", 32, "cook_score", true, false),
    typed("data", 33, "surface_score", true, false),
    typed("data", 34, "hidden", true, false),
    typed("data", 36, "dispose_score", true, false),
    typed("data", 37, "wash_dish_score", true, false),
    typed("data", 38, "eating_surface_score", true, false),
    typed("data", 39, "clean_score", true, false),
    typed("data", 61, "serving_surface_score", true, false),
    typed("data", 62, "use_count", true, false),
    typed("data", 64, "gardening_score", true, false),
    typed("data", 65, "wash_hands_score", true, false),
    // v2.36's VM-verified words (`lower/tree.rs` `OBJECT_DATA_WORDS` cites each).
    typed("data", 3, "container_slot", true, false),
    typed("data", 9, "route_keeps_facing", true, false),
    typed("data", 21, "minute_made", true, false),
    typed("data", 23, "rotation_step", true, false),
    typed("data", 24, "hour_made", true, false),
    typed("data", 45, "year_made", true, false),
    typed("data", 46, "month_made", true, false),
    typed("data", 47, "day_made", true, false),
    typed("data", 48, "age_months", true, false),
    typed("data", 52, "snap_result", true, false),
    typed("data", 53, "closed_directions", true, false),
    typed("data", 63, "tile_exclusive", true, false),
    typed("data", 67, "last_slot", true, false),
];

/// v2.36: the read-only definition words an object handle names (`lower/tree.rs`
/// `definition_field`), `self` and `stack_obj` and handles alike: `h.definition[65]` is
/// `h.dynamic_sprite_count`.
pub(super) const DEFINITION_WORDS: &[TypedField] = &[
    typed("definition", 3, "base_graphic", false, false),
    typed("definition", 4, "graphic_count", false, false),
    typed("definition", 8, "interaction_group", false, false),
    typed("definition", 10, "group_id", false, false),
    typed("definition", 14, "guid_low", false, false),
    typed("definition", 15, "guid_high", false, false),
    typed("definition", 18, "catalog_price", false, false),
    typed("definition", 65, "dynamic_sprite_count", false, false),
    typed("definition", 69, "build_kind", false, false),
    typed("definition", 70, "original_guid_low", false, false),
];

/// The typed words whose type is a `std::engine` enum.
pub(super) const ENUM_WORDS: &[&str] = &["facing", "gender_kind"];

/// A Sim's person words past [`SIM_FIELDS`] (`lower/tree.rs` `SIM_PERSON_WORDS`).
pub(super) const SIM_WORDS: &[TypedField] = &[
    typed("person", 1, "show_request", true, false),
    typed("person", 8, "suit", true, false),
    typed("person", 21, "outfit_variant", true, false),
    typed("person", 22, "hand_left", true, false),
    typed("person", 23, "hand_right", true, false),
    typed("person", 27, "tick_count", true, false),
    typed("person", 29, "no_motive_decay", true, false),
    typed("person", 30, "censor", true, false),
    typed("person", 31, "neighbor_id", true, false),
    typed("person", 36, "autonomy_level", true, false),
    typed("person", 37, "route_side", true, false),
    typed("person", 41, "head_target", true, false),
    typed("person", 42, "head_mode", true, false),
    typed("person", 44, "head_at_limit", true, false),
    typed("person", 45, "head_countdown", true, false),
    typed("person", 60, "skin_tone", true, false),
    typed("person", 62, "route_result", true, false),
    typed("person", 65, "gender_kind", true, false),
    typed("person", 67, "home_house", true, false),
    typed("person", 68, "no_room", true, false),
    typed("person", 71, "no_idle_interrupt", true, false),
    typed("person", 73, "footprint_extension", true, false),
    typed("person", 77, "date_partner", true, false),
    typed("person", 81, "fame", true, false),
    typed("person", 84, "carried", true, false),
    // v2.36's VM-verified words (`lower/tree.rs` `SIM_PERSON_WORDS` cites each).
    typed("person", 25, "no_attach", true, false),
    typed("person", 40, "upper_level", true, false),
    typed("person", 63, "job_performance", true, false),
    typed("person", 64, "on_pool_tile", true, false),
    typed("person", 78, "seated_hold", true, false),
    typed("person", 80, "fame_score", true, false),
];

/// A Sim's skills, personality traits and motives by number, with their dot names
/// (`parser.rs` `skill_by_name` and `motive_by_name`, `lower/prim_table.rs`
/// `personality_trait`). A Sim and an untyped handle name them; a typed handle's
/// object is no Sim, and lowering refuses the dot name there, so that proposal falls.
pub(super) const SIM_GROUP_WORDS: &[TypedField] = &[
    typed("person", 2, "personality.nice", true, false),
    typed("person", 3, "personality.active", true, false),
    typed("person", 5, "personality.playful", true, false),
    typed("person", 6, "personality.outgoing", true, false),
    typed("person", 7, "personality.neat", true, false),
    typed("person", 10, "skill.cooking", true, false),
    typed("person", 11, "skill.charisma", true, false),
    typed("person", 12, "skill.mechanical", true, false),
    typed("person", 15, "skill.creativity", true, false),
    typed("person", 17, "skill.body", true, false),
    typed("person", 18, "skill.logic", true, false),
    typed("motive", 3, "motive.mood", true, false),
    typed("motive", 5, "motive.energy", true, false),
    typed("motive", 6, "motive.comfort", true, false),
    typed("motive", 7, "motive.hunger", true, false),
    typed("motive", 8, "motive.hygiene", true, false),
    typed("motive", 9, "motive.bladder", true, false),
    typed("motive", 11, "motive.alertness", true, false),
    typed("motive", 13, "motive.room", true, false),
    typed("motive", 14, "motive.social", true, false),
    typed("motive", 15, "motive.fun", true, false),
];

/// The cells `stack_obj` and handles name (`lower/tree.rs` `handle_field_cell`), besides
/// [`OBJECT_WORDS`]; the person words only through an untyped handle.
pub(super) const HANDLE_WORDS: &[TypedField] = &[
    typed("slot", 0, "hand", false, true),
    typed("data", 29, "room", false, false),
    typed("person", 0, "posture", true, false),
    typed("person", 1, "show_request", true, false),
    typed("person", 8, "suit", true, false),
    typed("person", 21, "outfit_variant", true, false),
    typed("person", 22, "hand_left", true, false),
    typed("person", 23, "hand_right", true, false),
    typed("person", 27, "tick_count", true, false),
    typed("person", 29, "no_motive_decay", true, false),
    typed("person", 30, "censor", true, false),
    typed("person", 31, "neighbor_id", true, false),
    typed("person", 32, "visitor_kind", true, false),
    typed("person", 33, "priority", true, false),
    typed("person", 34, "pets_outside", true, false),
    typed("person", 36, "autonomy_level", true, false),
    typed("person", 37, "route_side", true, false),
    typed("person", 41, "head_target", true, false),
    typed("person", 42, "head_mode", true, false),
    typed("person", 44, "head_at_limit", true, false),
    typed("person", 45, "head_countdown", true, false),
    typed("person", 56, "job_type", true, false),
    typed("person", 57, "job_level", true, false),
    typed("person", 58, "age", true, false),
    typed("person", 60, "skin_tone", true, false),
    typed("person", 61, "family", true, false),
    typed("person", 62, "route_result", true, false),
    typed("person", 65, "kind", true, false),
    typed("person", 67, "home_house", true, false),
    typed("person", 68, "no_room", true, false),
    typed("person", 71, "no_idle_interrupt", true, false),
    typed("person", 73, "footprint_extension", true, false),
    typed("person", 77, "date_partner", true, false),
    typed("person", 81, "fame", true, false),
    typed("person", 84, "carried", true, false),
    // v2.36's VM-verified words (`lower/tree.rs` `SIM_PERSON_WORDS` cites each).
    typed("person", 25, "no_attach", true, false),
    typed("person", 40, "upper_level", true, false),
    typed("person", 63, "job_performance", true, false),
    typed("person", 64, "on_pool_tile", true, false),
    typed("person", 78, "seated_hold", true, false),
    typed("person", 80, "fame_score", true, false),
];

pub(super) fn stmt_span(s: &V2Stmt) -> Span {
    {
        match s {
            V2Stmt::Let { span, .. }
            | V2Stmt::LetSome { span, .. }
            | V2Stmt::IfLetSome { span, .. }
            | V2Stmt::Assign { span, .. }
            | V2Stmt::WithLock { span, .. }
            | V2Stmt::Defer { span, .. }
            | V2Stmt::While { span, .. }
            | V2Stmt::ForEach { span, .. }
            | V2Stmt::If { span, .. }
            | V2Stmt::Match { span, .. }
            | V2Stmt::Block { span, .. }
            | V2Stmt::Break { span, .. }
            | V2Stmt::Continue { span, .. }
            | V2Stmt::Return { span, .. }
            | V2Stmt::ReturnError { span, .. }
            | V2Stmt::Expr { span, .. }
            | V2Stmt::RawAir { span, .. }
            | V2Stmt::LetUninit { span, .. } => *span,
        }
    }
}

pub(super) fn hex_guid(v: i64) -> String {
    format!("0x{:04X}_{:04X}", (v >> 16) & 0xFFFF, v & 0xFFFF)
}

/// Legacy bare-call local-writing check (all out-parameters now use `&mut var`).
pub(super) fn writes_arg(_callee: &str, _args: &[CallArg], _k: usize) -> bool {
    false
}

/// Whether `e` reads `name`: a mention that is not only a write-only `&mut name` out-parameter
/// (`random(&mut x, n)`, `distance_to(&mut x, t)`, `Distance::...into(&mut x)`,
/// `Rel::...get(&mut x)`, `try_daily(&mut x)`, `Anim::...play(&mut x)`) or a `CreateObject::...at(mode_ident)` name.
pub(super) fn reads_ident(e: &V2Expr, name: &str, user: &dyn Fn(&str) -> bool) -> bool {
    if let Some(chain) = crate::v2::lower::extract_builder_chain(e) {
        if chain.noun == "CreateObject" {
            let ctor_reads = chain
                .ctor_args
                .iter()
                .any(|a| reads_ident(&a.value, name, user));
            let mod_reads = chain.modifiers.iter().any(|&(m, margs, _, _)| {
                !(matches!(m, "at" | "mode")
                    && matches!(margs, [a] if matches!(a.value, V2Expr::Ident(..))))
                    && margs.iter().any(|a| reads_ident(&a.value, name, user))
            });
            let term_reads = chain
                .terminal_args
                .iter()
                .any(|a| reads_ident(&a.value, name, user));
            return ctor_reads || mod_reads || term_reads;
        }
        // Write-only `&mut name` terminals: `Anim::play(&mut x)` / `.step(&mut x)`,
        // `Rel::get(&mut x)` / `.try_get(&mut x)`, `Distance::into(&mut x)`.
        // (`SetToNext::step(&mut x)` reads `x` first, so it falls through!)
        if matches!(
            (chain.noun, chain.terminal),
            ("Anim", "play" | "step" | "play_events")
                | ("Rel", "get" | "try_get")
                | ("Distance", "into")
        ) {
            let ctor_reads = chain
                .ctor_args
                .iter()
                .any(|a| reads_ident(&a.value, name, user));
            let mod_reads = chain
                .modifiers
                .iter()
                .any(|&(_, margs, _, _)| margs.iter().any(|a| reads_ident(&a.value, name, user)));
            let term_reads = chain.terminal_args.iter().any(|a| {
                if let V2Expr::MutRef { inner, .. } = &a.value
                    && is_ident(inner, name)
                {
                    false
                } else {
                    reads_ident(&a.value, name, user)
                }
            });
            return ctor_reads || mod_reads || term_reads;
        }
    }
    if let V2Expr::Call { callee, args, .. } = e
        && let V2Expr::Ident(_, f) = callee.as_ref()
        && REL_TRY_HELPERS.contains(&f.as_str())
        && !user(f)
        && let [a] = args.as_slice()
        && let V2Expr::MutRef { inner, .. } = &a.value
        && is_ident(inner, name)
    {
        return false;
    }
    if let V2Expr::Call { callee, args, .. } = e
        && let V2Expr::Ident(_, f) = callee.as_ref()
        && (matches!(f.as_str(), "random" | "distance_to" | "direction_to") && args.len() == 2
            || f == "direction_from" && args.len() == 3)
        && !user(f)
    {
        return args.iter().enumerate().any(|(k, a)| {
            if k == 0
                && let V2Expr::MutRef { inner, .. } = &a.value
                && is_ident(inner, name)
            {
                false
            } else {
                reads_ident(&a.value, name, user)
            }
        });
    }
    if is_ident(e, name) {
        return true;
    }
    subexprs(e).into_iter().any(|c| reads_ident(c, name, user))
}

/// Whether a statement is a store that lowers to one expression node which cannot
/// fault and calls nothing: a store to `temp[0]` to `temp[7]` (or to a `state` of
/// `self` outside a Sim's body, where `self` is the object running the tree and cannot
/// be missing) of literals, `const` names, enum variants (`is_enum` names the enum; another
/// path may be an extern BCON entry, whose read faults when it is missing) and such places,
/// with no division and no
/// flag operation (a bit out of range faults). The result of the node before it is
/// then overwritten without being observed: the tree does not end, call, or fault in
/// between. Conservative: a store to a `let` may be folded or dropped, and a test may
/// fold away (`if 1 < 2 {}`), so neither counts. A local in the value counts only as a
/// `const` name (`is_const`): an unwritten local may fault. A `#[temp(N)] for` over a
/// literal range that runs at least once counts: it starts with the store `temp[N] := K`.
pub(super) fn runs_a_quiet_node(
    s: &V2Stmt,
    sim: bool,
    is_state: &dyn Fn(&str) -> bool,
    is_const: &dyn Fn(&str) -> bool,
    is_enum: &dyn Fn(&str) -> bool,
) -> bool {
    let int = |e: &V2Expr| match e {
        V2Expr::Int(_, v) => i32::try_from(*v).ok(),
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => match inner.as_ref() {
            V2Expr::Int(_, v) => i32::try_from(*v).ok().map(|v| -v),
            _ => None,
        },
        _ => None,
    };
    let V2Stmt::Assign {
        target,
        op,
        value: v,
        ..
    } = s
    else {
        // `#[temp(N)] for i in K..N { .. }` over a literal range that runs at least once and
        // counts bottom-tested (its one-node form fitting `i16`) starts with the store
        // `temp[N] := first`. Under a `raw { }` that continues it, the head-tested form starts
        // with a store too (`temp[N] := first ∓ 1`).
        if let V2Stmt::ForEach {
            binding,
            iter:
                ForEachIter::Range {
                    start,
                    end,
                    inclusive,
                    rev,
                    temp: Some(t),
                },
            cancel_on_abort: false,
            ..
        } = s
            && binding != "_"
            && *t <= 7
            && let (Some(l), Some(h)) = (int(start), int(end))
        {
            let fits = |v: i32| i16::try_from(v).is_ok();
            let (l_ok, h_ok) = (fits(l), fits(h));
            return l_ok
                && h_ok
                && if *inclusive { l <= h } else { l < h }
                && match (*rev, *inclusive) {
                    (false, true) => fits(h + 1),
                    (false, false) => true,
                    (true, false) => fits(l - 1),
                    (true, true) => fits(l - 1) && fits(h + 1),
                };
        }
        return false;
    };
    quiet_place(target, sim, is_state)
        && matches!(
            op,
            V2AssignOp::Set
                | V2AssignOp::Add
                | V2AssignOp::Sub
                | V2AssignOp::Mul
                | V2AssignOp::BitAnd
                | V2AssignOp::BitOr
                | V2AssignOp::BitXor
        )
        && quiet_value(v, sim, is_state, is_const, is_enum)
        && print_expr(target).is_none_or(|t| print_expr(v).is_none_or(|v| t != v))
}

/// A place [`runs_a_quiet_node`] reads or writes without a fault: `temp[0]` to `temp[7]`,
/// or a declared `state` of `self` outside a Sim's body (an attribute of the object running
/// the tree; another field may lower to a primitive).
fn quiet_place(e: &V2Expr, sim: bool, is_state: &dyn Fn(&str) -> bool) -> bool {
    match e {
        V2Expr::Index { base, index, .. } => {
            matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "temp")
                && matches!(index.as_ref(), V2Expr::Int(_, n) if (0..=7).contains(n))
        }
        V2Expr::Field { base, field, .. } => {
            !sim && matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "self") && is_state(field)
        }
        _ => false,
    }
}

/// An operand [`runs_a_quiet_node`] evaluates without a fault: literals, `const` names, enum
/// variants and [`quiet_place`]s, under negation and `+ - * & | ^` (no division, no flag
/// operation).
fn quiet_value(
    e: &V2Expr,
    sim: bool,
    is_state: &dyn Fn(&str) -> bool,
    is_const: &dyn Fn(&str) -> bool,
    is_enum: &dyn Fn(&str) -> bool,
) -> bool {
    match e {
        V2Expr::Int(..) => true,
        V2Expr::Path(_, segs) => segs.len() == 2 && is_enum(&segs[0]),
        V2Expr::Ident(_, n) => is_const(n),
        V2Expr::Index { .. } | V2Expr::Field { .. } => quiet_place(e, sim, is_state),
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => quiet_value(inner, sim, is_state, is_const, is_enum),
        V2Expr::Binary { lhs, op, rhs, .. } => {
            matches!(
                op,
                V2BinOp::Add
                    | V2BinOp::Sub
                    | V2BinOp::Mul
                    | V2BinOp::BitAnd
                    | V2BinOp::BitOr
                    | V2BinOp::BitXor
            ) && quiet_value(lhs, sim, is_state, is_const, is_enum)
                && quiet_value(rhs, sim, is_state, is_const, is_enum)
        }
        _ => false,
    }
}

/// Whether `e` reads a place (`self.x`, `temp[0]`, a local) or calls: a value that is
/// not a constant. A bare name may be a `const`, so it does not count.
/// Whether `e` is one test, or `a && b` of two tests (each maybe negated).
pub(super) fn one_or_two_tests(e: &V2Expr) -> bool {
    fn test(e: &V2Expr) -> bool {
        match e {
            V2Expr::Unary {
                op: V2UnaryOp::Not,
                inner,
                ..
            } => test(inner),
            V2Expr::Binary { op, .. } => flipped(*op).is_some() || *op == V2BinOp::FlagTest,
            V2Expr::Ident(..)
            | V2Expr::Field { .. }
            | V2Expr::Index { .. }
            | V2Expr::Call { .. }
            | V2Expr::MethodCall { .. } => true,
            _ => false,
        }
    }
    match e {
        V2Expr::Binary {
            lhs,
            op: V2BinOp::And,
            rhs,
            ..
        } => test(lhs) && test(rhs),
        other => test(other),
    }
}

/// Whether a condition's tests may fold to a constant: a `bool` literal, or a comparison
/// or flag test reading no place, in its `!` / `&&` / `||` structure. (A literal inside a
/// call's arguments does not make the call's test fold.)
pub(super) fn may_fold(e: &V2Expr) -> bool {
    match e {
        V2Expr::Bool(..) => true,
        V2Expr::Unary {
            op: V2UnaryOp::Not,
            inner,
            ..
        } => may_fold(inner),
        V2Expr::Binary {
            lhs,
            op: V2BinOp::And | V2BinOp::Or,
            rhs,
            ..
        } => may_fold(lhs) || may_fold(rhs),
        V2Expr::Binary { lhs, op, rhs, .. }
            if flipped(*op).is_some() || *op == V2BinOp::FlagTest =>
        {
            !(reads_a_place(lhs) || reads_a_place(rhs))
        }
        _ => false,
    }
}

fn reads_a_place(e: &V2Expr) -> bool {
    let mut found = false;
    walk_expr(e, &mut |x| {
        found |= matches!(
            x,
            V2Expr::Field { .. }
                | V2Expr::Index { .. }
                | V2Expr::Call { .. }
                | V2Expr::MethodCall { .. }
        );
    });
    found
}
