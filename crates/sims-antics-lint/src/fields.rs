//! Typed engine fields, statement spans and read facts.

use super::*;
use sims_antics::v2::lower::{
    DEFINITION_FIELDS, EngineWord, EngineWordTy, GLOBAL_ENUM_WORDS, OBJECT_DATA_WORDS,
    SIM_PERSON_WORDS, SIM_PERSON_WORDS_UNLIFTED, STRICT_WORD_ENUM_KEYS,
};
use std::sync::LazyLock;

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

/// A typed field from one of lowering's engine-word tables.
fn engine_typed(cell: &'static str, name: &'static str, w: EngineWord) -> TypedField {
    typed(
        cell,
        i64::from(w.index),
        name,
        w.writable,
        matches!(w.ty, EngineWordTy::ObjectId),
    )
}

/// Object-data words every object (Sims included) names, built from lowering's
/// `OBJECT_DATA_WORDS` (`lower/tree.rs` cites the engine for each): `untyped_engine_field`
/// proposes them and keeps a proposal that builds the same bytes (the typed words are not all
/// `i16`). `self` spells the [`SELF_FIELDS`] first. [`UNPROPOSED_OBJECT_WORDS`] are left out.
pub(super) static OBJECT_WORDS: LazyLock<Vec<TypedField>> = LazyLock::new(|| {
    OBJECT_DATA_WORDS
        .iter()
        .filter(|(name, _)| !UNPROPOSED_OBJECT_WORDS.contains(name))
        .map(|&(name, w)| engine_typed("data", name, w))
        .collect()
});

/// Object-data words the lint does not propose yet, held as [`UNPROPOSED_PERSON_WORDS`] holds
/// person words. `untyped_engine_field` leaves these numbers be. Empty since v3.3 Wave 7C-2:
/// the lift writes `object_version` (v3.3 Wave 7A-1), and the corpus is relifted with it.
pub(super) const UNPROPOSED_OBJECT_WORDS: &[&str] = &[];

/// The read-only definition words an object handle names (lowering's `DEFINITION_FIELDS`),
/// `self` and `stack_obj` and handles alike: `h.definition[65]` is `h.dynamic_sprite_count`.
pub(super) static DEFINITION_WORDS: LazyLock<Vec<TypedField>> = LazyLock::new(|| {
    DEFINITION_FIELDS
        .iter()
        .map(|&(name, i)| typed("definition", i64::from(i), name, false, false))
        .collect()
});

/// The typed engine words whose type is a `std::engine` enum, with the enum (`facing` is a
/// `Direction`, `posture` a `Posture`), from lowering's tables.
pub(super) static ENGINE_ENUM_WORDS: LazyLock<Vec<(&'static str, &'static str)>> =
    LazyLock::new(|| {
        OBJECT_DATA_WORDS
            .iter()
            .chain(SIM_PERSON_WORDS)
            .filter_map(|&(name, w)| match w.ty {
                EngineWordTy::Enum(key) => {
                    Some((name, key.strip_prefix("enum::std::engine::").unwrap_or(key)))
                }
                _ => None,
            })
            .collect()
    });

/// Whether a typed word's type is a strict `std::engine` enum (`facing`, `gender_kind`): one
/// of [`ENGINE_ENUM_WORDS`] whose enum lowering lists in `STRICT_WORD_ENUM_KEYS`, which an
/// `i16` operand does not always type-check as. The other enum words keep every `i16` use of
/// their cell.
pub(super) fn is_strict_enum_word(name: &str) -> bool {
    ENGINE_ENUM_WORDS.iter().any(|(n, ty)| {
        *n == name
            && STRICT_WORD_ENUM_KEYS
                .iter()
                .any(|k| k.strip_prefix("enum::std::engine::") == Some(ty))
    })
}

/// The `std::engine` enum of the world word `global[index]` (`world.time_of_day` is a
/// `TimeOfDay`), from lowering's `GLOBAL_ENUM_WORDS`.
pub(super) fn global_enum(index: i64) -> Option<&'static str> {
    GLOBAL_ENUM_WORDS
        .iter()
        .find(|&&(i, _)| i64::from(i) == index)
        .map(|&(_, key)| key.strip_prefix("enum::std::engine::").unwrap_or(key))
}

/// Person words the lint does not propose yet: a name lowering gains is held here until the
/// lift writes it and the corpus is relifted, so that a lint run's findings do not grow with
/// the name. `untyped_engine_field` leaves these numbers be. Empty since v3.2 Wave 6C-2: the
/// lift writes every Wave 6B-2 name (Wave 6B-Lift), so the lint proposes them all.
pub(super) const UNPROPOSED_PERSON_WORDS: &[&str] = &[];

/// `std::flags` bits `untyped_engine_constant` does not propose yet, held as
/// [`UNPROPOSED_PERSON_WORDS`] holds person words. Empty since v3.2 Wave 6C-2.
pub(super) const UNPROPOSED_FLAGS: &[(&str, &str)] = &[];

/// The `std::<module>::<ty>` name the lint proposes for `value`: [`std_engine_name`], less
/// [`UNPROPOSED_FLAGS`].
pub(super) fn proposed_engine_name(
    module: &'static str,
    ty: &str,
    value: i64,
) -> Option<&'static str> {
    let name = std_engine_name(module, ty, value)?;
    let unproposed = module == "flags" && UNPROPOSED_FLAGS.contains(&(ty, name));
    (!unproposed).then_some(name)
}

/// Lowering's `SIM_PERSON_WORDS` the lint proposes: less [`UNPROPOSED_PERSON_WORDS`]. With
/// the words v3.4 Wave 10E-1 held back from the lift and the lint (`SIM_PERSON_WORDS_UNLIFTED`,
/// `effect_flags`), which the lift writes since v3.4 Wave 11B-1.
fn proposed_person_words() -> impl Iterator<Item = &'static (&'static str, EngineWord)> {
    SIM_PERSON_WORDS
        .iter()
        .chain(SIM_PERSON_WORDS_UNLIFTED)
        .filter(|(name, _)| !UNPROPOSED_PERSON_WORDS.contains(name))
}

/// A Sim's person words past [`SIM_FIELDS`], built from lowering's `SIM_PERSON_WORDS`.
pub(super) static SIM_WORDS: LazyLock<Vec<TypedField>> = LazyLock::new(|| {
    proposed_person_words()
        .map(|&(name, w)| engine_typed("person", name, w))
        .filter(|f| {
            !SIM_FIELDS
                .iter()
                .any(|s| s.cell == f.cell && s.index == f.index)
        })
        .collect()
});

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
/// [`OBJECT_WORDS`]; the person words only through an untyped handle. `priority` and `age`
/// are lowering's own spellings; the rest are `SIM_PERSON_WORDS`.
pub(super) static HANDLE_WORDS: LazyLock<Vec<TypedField>> = LazyLock::new(|| {
    [
        typed("slot", 0, "hand", false, true),
        typed("data", 29, "room", false, false),
        typed("person", 33, "priority", true, false),
        typed("person", 58, "age", true, false),
    ]
    .into_iter()
    .chain(proposed_person_words().map(|&(name, w)| engine_typed("person", name, w)))
    .collect()
});

pub(super) fn hex_guid(v: i64) -> String {
    format!("0x{:04X}_{:04X}", (v >> 16) & 0xFFFF, v & 0xFFFF)
}

/// Whether `e` reads `name`: a mention that is not only a write-only `&mut name` out-parameter
/// (`random(&mut x, n)`, `distance_to(&mut x, t)`, `Distance::...into(&mut x)`,
/// `Rel::...get(&mut x)`, `try_daily(&mut x)`, `Anim::...play(&mut x)`) or a `CreateObject::...at(mode_ident)` name.
pub(super) fn reads_ident(e: &V2Expr, name: &str, user: &dyn Fn(&str) -> bool) -> bool {
    if let Some(chain) = sims_antics::v2::lower::extract_builder_chain(e) {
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
            ("Anim", "play" | "step") | ("Rel", "get" | "try_get") | ("Distance", "into")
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
/// A `#[temp(N)]` binding is its register: a name `is_temp` places counts as `temp[N]`, and
/// its `let` with a value as the store.
pub(super) fn runs_a_quiet_node(
    s: &V2Stmt,
    sim: bool,
    is_state: &dyn Fn(&str) -> bool,
    is_const: &dyn Fn(&str) -> bool,
    is_enum: &dyn Fn(&str) -> bool,
    is_temp: &dyn Fn(Span) -> bool,
) -> bool {
    let places = Places {
        sim,
        is_state,
        is_temp,
    };
    if let V2Stmt::Let {
        tuple: None,
        temp: Some(t),
        init,
        ..
    } = s
    {
        return *t <= 7 && quiet_value(init, &places, is_const, is_enum);
    }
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
    quiet_place(target, &places)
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
        && quiet_value(v, &places, is_const, is_enum)
        && print_expr(target).is_none_or(|t| print_expr(v).is_none_or(|v| t != v))
}

/// What [`quiet_place`] asks of the body: whether a Sim runs it, which `self` fields are
/// declared states, and which names are `#[temp(N)]` bindings in their range.
struct Places<'a> {
    sim: bool,
    is_state: &'a dyn Fn(&str) -> bool,
    is_temp: &'a dyn Fn(Span) -> bool,
}

/// A place [`runs_a_quiet_node`] reads or writes without a fault: `temp[0]` to `temp[7]` (or a
/// `#[temp(N)]` binding's name, which is one), or a declared `state` of `self` outside a Sim's
/// body (an attribute of the object running the tree; another field may lower to a
/// primitive).
fn quiet_place(e: &V2Expr, places: &Places<'_>) -> bool {
    match e {
        V2Expr::Index { base, index, .. } => {
            matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "temp")
                && matches!(index.as_ref(), V2Expr::Int(_, n) if (0..=7).contains(n))
        }
        V2Expr::Ident(at, _) => (places.is_temp)(*at),
        V2Expr::Field { base, field, .. } => {
            !places.sim
                && matches!(base.as_ref(), V2Expr::Ident(_, b) if b == "self")
                && (places.is_state)(field)
        }
        _ => false,
    }
}

/// An operand [`runs_a_quiet_node`] evaluates without a fault: literals, `const` names, enum
/// variants and [`quiet_place`]s, under negation and `+ - * & | ^` (no division, no flag
/// operation).
fn quiet_value(
    e: &V2Expr,
    places: &Places<'_>,
    is_const: &dyn Fn(&str) -> bool,
    is_enum: &dyn Fn(&str) -> bool,
) -> bool {
    match e {
        V2Expr::Int(..) => true,
        V2Expr::Path(_, segs) => segs.len() == 2 && is_enum(&segs[0]),
        V2Expr::Ident(at, n) => is_const(n) || (places.is_temp)(*at),
        V2Expr::Index { .. } | V2Expr::Field { .. } => quiet_place(e, places),
        V2Expr::Unary {
            op: V2UnaryOp::Neg,
            inner,
            ..
        } => quiet_value(inner, places, is_const, is_enum),
        V2Expr::Binary { lhs, op, rhs, .. } => {
            matches!(
                op,
                V2BinOp::Add
                    | V2BinOp::Sub
                    | V2BinOp::Mul
                    | V2BinOp::BitAnd
                    | V2BinOp::BitOr
                    | V2BinOp::BitXor
            ) && quiet_value(lhs, places, is_const, is_enum)
                && quiet_value(rhs, places, is_const, is_enum)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The lint's static tables name each cell as lowering does: a name lowering's engine-word
    /// tables hold has the same cell, word and writability; the rest are lowering's own
    /// spellings (`lower/tree.rs`, `lower/expr.rs`, `lower/lvalue.rs`).
    #[test]
    fn static_fields_agree_with_lowering() {
        const LOWERING_OWN: &[&str] = &["id", "room", "hand", "priority", "age"];
        for f in SELF_FIELDS.iter().chain(SIM_FIELDS) {
            let word = match f.cell {
                "data" => OBJECT_DATA_WORDS.iter().find(|(n, _)| *n == f.name),
                "person" => SIM_PERSON_WORDS.iter().find(|(n, _)| *n == f.name),
                _ => None,
            };
            match word {
                Some(&(_, w)) => {
                    assert_eq!(i64::from(w.index), f.index, "{}", f.name);
                    assert_eq!(w.writable, f.writable, "{}", f.name);
                    assert_eq!(
                        matches!(w.ty, EngineWordTy::ObjectId),
                        f.object_id,
                        "{}",
                        f.name
                    );
                }
                None => assert!(
                    LOWERING_OWN.contains(&f.name),
                    "{} is not lowering's",
                    f.name
                ),
            }
        }
    }

    /// Each derived table names a cell once, so a proposal is never ambiguous.
    #[test]
    fn derived_tables_name_a_cell_once() {
        for table in [
            &*OBJECT_WORDS,
            &*SIM_WORDS,
            &*HANDLE_WORDS,
            &*DEFINITION_WORDS,
        ] {
            let mut seen = std::collections::BTreeSet::new();
            for f in table {
                assert!(
                    seen.insert((f.cell, f.index)),
                    "{}[{}] twice",
                    f.cell,
                    f.index
                );
            }
        }
        assert_eq!(
            *ENGINE_ENUM_WORDS,
            [
                ("facing", "Direction"),
                ("pace", "Pace"),
                ("outdoor_rule", "OutdoorRule"),
                ("snap_result", "SnapResult"),
                ("posture", "Posture"),
                ("skin_tone", "SkinTone"),
                ("route_result", "RouteResult"),
                ("gender_kind", "PersonKind"),
            ]
        );
        assert!(is_strict_enum_word("facing") && is_strict_enum_word("gender_kind"));
        assert!(!is_strict_enum_word("posture") && !is_strict_enum_word("pace"));
        assert_eq!(global_enum(4), Some("TimeOfDay"));
        assert_eq!(global_enum(19), Some("InterfaceMode"));
        assert_eq!(global_enum(20), None);
    }
}
