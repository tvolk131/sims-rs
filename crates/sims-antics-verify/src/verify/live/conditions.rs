//! Path-condition atoms, deciding conditions and feasibility.

use super::*;

// ============================================================================
// Path conditions
// ============================================================================

/// A canonical branch predicate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Atom {
    /// `l < r`.
    Lt(Val, Val),
    /// `l == r` (operands ordered).
    Eq(Val, Val),
    /// `l & bit(r) != 0` (`expression.rs:147`).
    Flag(Val, Val),
    /// Whether the event at this prefix took its `true` branch.
    Outcome(u32),
}

pub(super) fn eq_atom(a: Val, b: Val) -> Atom {
    if b < a {
        Atom::Eq(b, a)
    } else {
        Atom::Eq(a, b)
    }
}

pub(super) fn flag_bit(r: i32) -> i32 {
    // Flags count from 1; x86 masks the shift count, so flag 0 tests the sign bit.
    1i32.wrapping_shl((r - 1) as u32)
}

/// Evaluates an atom whose operands make it constant.
fn eval_atom(atom: Atom) -> Option<bool> {
    match atom {
        Atom::Lt(Val::Const(l), Val::Const(r)) => Some(l < r),
        Atom::Lt(l, r) if l == r => Some(false),
        Atom::Eq(Val::Const(l), Val::Const(r)) => Some(l == r),
        Atom::Eq(l, r) if l == r => Some(true),
        Atom::Flag(Val::Const(l), Val::Const(r)) if (0..=16).contains(&r) => {
            Some(i32::from(l) & flag_bit(i32::from(r)) != 0)
        }
        _ => None,
    }
}

/// The symbol an atom constrains against a literal, if it has that shape.
fn atom_sym_vs_const(atom: Atom) -> Option<u32> {
    match atom {
        Atom::Lt(Val::Sym(s), Val::Const(_))
        | Atom::Lt(Val::Const(_), Val::Sym(s))
        | Atom::Eq(Val::Const(_), Val::Sym(s))
        | Atom::Eq(Val::Sym(s), Val::Const(_)) => Some(s),
        _ => None,
    }
}

pub(super) fn range_of(cond: &[(Atom, bool)], sym: u32) -> Range {
    let mut range = Range::full();
    for &(atom, value) in cond {
        if atom_sym_vs_const(atom) == Some(sym) {
            range.apply(atom, value, sym);
        }
    }
    range
}

/// Whether `cond` already decides `atom`.
pub(super) fn decide(cond: &[(Atom, bool)], atom: Atom) -> Option<bool> {
    if let Some(v) = eval_atom(atom) {
        return Some(v);
    }
    if let Some(&(_, v)) = cond.iter().find(|(a, _)| *a == atom) {
        return Some(v);
    }
    let sym = atom_sym_vs_const(atom)?;
    let range = range_of(cond, sym);
    let mut if_true = range.clone();
    if_true.apply(atom, true, sym);
    let mut if_false = range;
    if_false.apply(atom, false, sym);
    match (if_true.count() > 0, if_false.count() > 0) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

/// Joint satisfiability of path conditions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Feasibility {
    Unsat,
    /// Satisfiable in the checker's model; `exact` when every constraint is a literal
    /// bound on an independent input (so the satisfying assignment really exists).
    Sat {
        exact: bool,
    },
}

pub(super) fn feasibility(conds: &[&[(Atom, bool)]], interner: &Interner) -> Feasibility {
    // Sorted, an atom taken both ways is two neighbours with the same atom.
    let mut literals: Vec<(Atom, bool)> = conds.iter().flat_map(|c| c.iter().copied()).collect();
    literals.sort_unstable();
    literals.dedup();
    if literals.windows(2).any(|w| w[0].0 == w[1].0) {
        return Feasibility::Unsat;
    }
    let mut ranges: BTreeMap<u32, Range> = BTreeMap::new();
    let mut exact = true;
    // Ranges only narrow, so the order literals are applied in does not matter.
    for &(atom, value) in &literals {
        if let Some(v) = eval_atom(atom)
            && v != value
        {
            return Feasibility::Unsat;
        }
        match atom {
            Atom::Outcome(_) => {}
            _ => match atom_sym_vs_const(atom) {
                Some(sym) => {
                    ranges
                        .entry(sym)
                        .or_insert_with(Range::full)
                        .apply(atom, value, sym);
                    if !interner.is_input(sym) {
                        exact = false;
                    }
                }
                None => exact = false,
            },
        }
    }
    if ranges.values().any(|r| r.count() <= 0) {
        return Feasibility::Unsat;
    }
    Feasibility::Sat { exact }
}
