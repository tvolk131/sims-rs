//! `match` lowering support: arm bodies, pattern alternatives, single-range tests and
//! exhaustiveness.

use super::*;

impl MatchCase<'_> {
    pub(super) fn contains(&self, v: i16) -> bool {
        self.alts.iter().any(|&(lo, hi)| (lo..=hi).contains(&v))
    }
}

/// Whether an arm may `break` / `continue` the loop it sits in: through its statements, or
/// through a diverging block of a value arm (`else if c { break; }`, `0 => break`).
pub(super) fn arm_exits_loop(b: ArmBody<'_>) -> bool {
    match b {
        ArmBody::Stmts(s) => stmts_exit_loop(s),
        ArmBody::Value(e) => super::specialize::init_blocks(e)
            .into_iter()
            .any(stmts_exit_loop),
    }
}

/// A pattern's alternatives: itself, or an OR-pattern's members.
pub(super) fn pattern_alternatives(p: &MatchPattern) -> &[MatchPattern] {
    match p {
        MatchPattern::Or(_, alts) => alts,
        other => std::slice::from_ref(other),
    }
}

/// The test of an alternative `lo..=hi` on `scrut` after the arms `prior`, when one compare
/// suffices. In a `match` with an open-start arm (`end` is then given), a range pattern whose
/// start is open (`..hi`), or whose values below are every one an earlier arm's (`5..10`
/// after `..5`), tests its end as written (`< 10` / `<= 9`), which is the `if` ladder's test;
/// other alternatives, and every one of a v2 `match`, as [`single_range_test`] does. A BCON entry's
/// arm reads its word at run time, so it covers nothing here.
pub(super) fn range_test(
    scrut: &str,
    lo: i16,
    hi: i16,
    end: Option<RangeEnd>,
    prior: &[MatchCase<'_>],
) -> Option<mir::Cond> {
    if let Some(end) = end
        && (lo == i16::MIN || covers_below(prior, lo))
    {
        return Some(match end {
            // `..32768` cannot be written `< 32768` (out of `i16`): it is `<= 32767`.
            RangeEnd::Exclusive if hi < i16::MAX => mir::Cond::cmp(scrut, "<", hi + 1),
            RangeEnd::Exclusive | RangeEnd::Inclusive => mir::Cond::cmp(scrut, "<=", hi),
        });
    }
    single_range_test(scrut, lo, hi)
}

/// Whether the value alternatives of `prior` cover every `i16` below `lo`.
fn covers_below(prior: &[MatchCase<'_>], lo: i16) -> bool {
    let mut ranges: Vec<(i32, i32)> = prior
        .iter()
        .flat_map(|c| c.alts.iter().zip(&c.operands))
        .filter(|(_, operand)| operand.is_none())
        .map(|(&(a, b), _)| (i32::from(a), i32::from(b)))
        .collect();
    ranges.sort_unstable();
    let mut next = i32::from(i16::MIN);
    for (a, b) in ranges {
        if a > next {
            break;
        }
        next = next.max(b + 1);
    }
    next >= i32::from(lo)
}

/// `scrut` in `lo..=hi` as one compare, when one suffices.
pub(super) fn single_range_test(scrut: &str, lo: i16, hi: i16) -> Option<mir::Cond> {
    if lo == hi {
        Some(mir::Cond::cmp(scrut, "==", lo))
    } else if lo == i16::MIN {
        Some(mir::Cond::cmp(scrut, "<=", hi))
    } else if hi == i16::MAX {
        Some(mir::Cond::cmp(scrut, ">=", lo))
    } else {
        None
    }
}

pub(super) fn match_is_exhaustive(
    scrutinee: &V2Expr,
    arms: &[MatchArm],
    env: &ObjectEnv<'_>,
    owner_module: &str,
    allow_local: bool,
) -> bool {
    if arms
        .iter()
        .any(|a| matches!(a.pattern, MatchPattern::Wildcard(_)))
    {
        return true;
    }
    // `match dialog(...)` is always validated as exhaustive by `lower_match_dialog`.
    if matches!(
        scrutinee,
        V2Expr::Call { callee, .. } if matches!(callee.as_ref(), V2Expr::Ident(_, n) if n == "dialog")
    ) {
        return true;
    }
    // Type-aware enum exhaustiveness: if every arm matches `Enum::Variant` of the same enum
    // and every declared variant discriminant is covered, the match is exhaustive!
    let mut enum_key: Option<String> = None;
    let mut covered = BTreeSet::new();
    for pattern in arms.iter().flat_map(|a| pattern_alternatives(&a.pattern)) {
        let MatchPattern::Path(_, segs) = pattern else {
            return false;
        };
        if segs.len() != 2 {
            return false;
        }
        let Some(e) = env.lookup_enum(owner_module, &segs[0], allow_local) else {
            return false;
        };
        if let Some(ref k) = enum_key {
            if k != &e.canonical_key {
                return false;
            }
        } else {
            enum_key = Some(e.canonical_key.clone());
        }
        let Some(&val) = e.variants.get(&segs[1]) else {
            return false;
        };
        covered.insert(val);
    }
    if let Some(key) = enum_key
        && let Some(e) = env.all_enums.get(&key)
    {
        // An engine enum is open: only a `_` arm covers it.
        return !is_engine_enum_key(&key) && e.variants.values().all(|v| covered.contains(v));
    }
    false
}
