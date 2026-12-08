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
    /// `l & bit(r) != 0` (`expression.rs:185`).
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

/// The 16-bit bit flag test index `t` (`0..=16`) tests (`expression.rs:185`): flags count
/// from 1, and flag 0 tests bit 31 of the sign-extended word, which is bit 15's copy.
fn test_bit(t: i16) -> u32 {
    if t == 0 { 15 } else { (t - 1) as u32 }
}

/// The 16-bit bit Set Flag or Clear Flag with index `s` (`0..=16`) changes, if any: flag
/// 0 sets or clears bit 31 of the sign-extended word, which the 16-bit store drops.
fn set_bit(s: i16) -> Option<u32> {
    (s != 0).then(|| (s - 1) as u32)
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

/// How deep [`Facts::resolve`] looks into operator terms; terms share subterms, so this
/// also bounds the work on one value.
const RESOLVE_DEPTH: u32 = 8;

/// What a path condition implies about its symbols, beyond each literal on its own:
///
/// - **Equal symbols.** `a == b` taken true puts `a` and `b` in one class, named by its
///   smallest member, and every atom is read with each symbol replaced by its class.
/// - **Pinned symbols.** A class whose literal bounds leave one value is that value, in
///   every atom, and in operator terms over it, which fold as the VM computes them
///   ([`fold`], `expression.rs:181`).
/// - **Flag tests** of a Set Flag, Clear Flag, `&`, `|` or `^` result read the bit from
///   the operator: a set bit is set, a cleared one clear, another bit is the operand's
///   ([`Facts::normalize`]). A test of flag 0 or 16 is a sign test.
///
/// Every rewrite replaces an atom with one that has the same truth value in every state
/// that satisfies the condition, so a condition [`Facts::solve`] finds unsatisfiable has
/// no satisfying state, and an atom it decides has that value in every state that
/// satisfies it.
pub(super) struct Facts {
    /// Union-find parents of the symbols in an equality class (absent: its own class).
    parent: BTreeMap<u32, u32>,
    /// Literal bounds of each class representative.
    ranges: BTreeMap<u32, Range>,
    /// Class representatives with one possible value.
    pins: BTreeMap<u32, i16>,
    /// Every other normalized atom of the condition, with its value.
    others: BTreeMap<Atom, bool>,
}

/// A normalized atom: decided, or an atom and whether it is negated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Norm {
    Known(bool),
    Atom(Atom, bool),
}

impl Facts {
    /// Solves `literals`, or `None` when they cannot hold together.
    pub(super) fn solve(literals: &[(Atom, bool)], interner: &Interner) -> Option<Self> {
        let mut facts = Self {
            parent: BTreeMap::new(),
            ranges: BTreeMap::new(),
            pins: BTreeMap::new(),
            others: BTreeMap::new(),
        };
        for &(atom, value) in literals {
            if let (Atom::Eq(Val::Sym(a), Val::Sym(b)), true) = (atom, value) {
                facts.union(a, b);
            }
        }
        // Each round reads every literal with the pins so far; a round that pins nothing
        // new is the last (ranges only narrow, so the order does not matter).
        for _ in 0..=literals.len() {
            facts.ranges.clear();
            facts.others.clear();
            for &(atom, value) in literals {
                if matches!(atom, Atom::Outcome(_)) {
                    continue;
                }
                match facts.normalize(atom, interner) {
                    Norm::Known(v) => {
                        if v != value {
                            return None;
                        }
                    }
                    Norm::Atom(atom, negated) => {
                        let value = value != negated;
                        match atom_sym_vs_const(atom) {
                            Some(sym) => facts
                                .ranges
                                .entry(sym)
                                .or_insert_with(Range::full)
                                .apply(atom, value, sym),
                            None => {
                                if facts.others.insert(atom, value) == Some(!value) {
                                    return None;
                                }
                            }
                        }
                    }
                }
            }
            if facts.ranges.values().any(|r| r.count() <= 0) {
                return None;
            }
            let fresh: Vec<(u32, i16)> = facts
                .ranges
                .iter()
                .filter_map(|(&sym, r)| r.single().map(|v| (sym, v)))
                .filter(|(sym, _)| !facts.pins.contains_key(sym))
                .collect();
            if fresh.is_empty() {
                break;
            }
            facts.pins.extend(fresh);
        }
        Some(facts)
    }

    fn find(&self, mut s: u32) -> u32 {
        while let Some(&p) = self.parent.get(&s) {
            s = p;
        }
        s
    }

    fn union(&mut self, a: u32, b: u32) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            let (lo, hi) = (ra.min(rb), ra.max(rb));
            self.parent.insert(hi, lo);
        }
    }

    /// `v` with each symbol replaced by its class and each pinned class (or operator
    /// term over pinned classes) by its value.
    pub(super) fn resolve(&self, v: Val, interner: &Interner) -> Val {
        self.resolve_depth(v, interner, 0)
    }

    fn resolve_depth(&self, v: Val, interner: &Interner, depth: u32) -> Val {
        let Val::Sym(s) = v else { return v };
        let rep = self.find(s);
        if let Some(&c) = self.pins.get(&rep) {
            return Val::Const(c);
        }
        if depth < RESOLVE_DEPTH
            && let SymKey::Op(op, l, r) = *interner.key(rep)
            && let (Val::Const(l), Val::Const(r)) = (
                self.resolve_depth(l, interner, depth + 1),
                self.resolve_depth(r, interner, depth + 1),
            )
            && let Some(c) = fold(op, l, r)
        {
            return Val::Const(c);
        }
        Val::Sym(rep)
    }

    fn normalize(&self, atom: Atom, interner: &Interner) -> Norm {
        let atom = match atom {
            Atom::Lt(l, r) => Atom::Lt(self.resolve(l, interner), self.resolve(r, interner)),
            Atom::Eq(l, r) => eq_atom(self.resolve(l, interner), self.resolve(r, interner)),
            Atom::Flag(l, r) => {
                let r = self.resolve(r, interner);
                if let Val::Const(t) = r
                    && (0..=16).contains(&t)
                {
                    return self.flag(l, t, interner, 0);
                }
                Atom::Flag(self.resolve(l, interner), r)
            }
            Atom::Outcome(_) => atom,
        };
        match eval_atom(atom) {
            Some(v) => Norm::Known(v),
            None => Norm::Atom(atom, false),
        }
    }

    /// `v & bit(t) != 0`, for a flag index `t` in `0..=16`.
    fn flag(&self, v: Val, t: i16, interner: &Interner, depth: u32) -> Norm {
        let v = self.resolve(v, interner);
        let bit = test_bit(t);
        let has = |c: i16| (c as u16) >> bit & 1 != 0;
        if let Val::Const(c) = v {
            return Norm::Known(has(c));
        }
        let Val::Sym(s) = v else { unreachable!() };
        if depth < RESOLVE_DEPTH
            && let SymKey::Op(op, l, r) = *interner.key(s)
        {
            let (l, r) = (self.resolve(l, interner), self.resolve(r, interner));
            // The constant operand and the other one (`&`, `|`, `^` keep the constant
            // first, [`mk_op`]; Set and Clear Flag take the index on the right).
            let split = match (l, r) {
                (Val::Const(c), x) | (x, Val::Const(c)) => Some((c, x)),
                _ => None,
            };
            match (op, split, r) {
                (9 | 10, _, Val::Const(s)) if (0..=16).contains(&s) => {
                    return if set_bit(s) == Some(bit) {
                        Norm::Known(op == 9)
                    } else {
                        self.flag(l, t, interner, depth + 1)
                    };
                }
                (13, Some((c, x)), _) => {
                    return if has(c) {
                        self.flag(x, t, interner, depth + 1)
                    } else {
                        Norm::Known(false)
                    };
                }
                (18, Some((c, x)), _) => {
                    return if has(c) {
                        Norm::Known(true)
                    } else {
                        self.flag(x, t, interner, depth + 1)
                    };
                }
                (19, Some((c, x)), _) => {
                    return match self.flag(x, t, interner, depth + 1) {
                        Norm::Known(b) => Norm::Known(b != has(c)),
                        Norm::Atom(a, negated) => Norm::Atom(a, negated != has(c)),
                    };
                }
                _ => {}
            }
        }
        // Flag 0 and flag 16 both test the sign bit.
        if bit == 15 {
            return Norm::Atom(Atom::Lt(v, Val::Const(0)), false);
        }
        Norm::Atom(Atom::Flag(v, Val::Const(t)), false)
    }

    /// Whether the condition decides `atom`.
    fn decide(&self, atom: Atom, interner: &Interner) -> Option<bool> {
        let (atom, negated) = match self.normalize(atom, interner) {
            Norm::Known(v) => return Some(v),
            Norm::Atom(atom, negated) => (atom, negated),
        };
        if let Some(&v) = self.others.get(&atom) {
            return Some(v != negated);
        }
        let sym = atom_sym_vs_const(atom)?;
        let range = self.ranges.get(&sym).cloned().unwrap_or_else(Range::full);
        let mut if_true = range.clone();
        if_true.apply(atom, true, sym);
        let mut if_false = range;
        if_false.apply(atom, false, sym);
        match (if_true.count() > 0, if_false.count() > 0) {
            (true, false) => Some(!negated),
            (false, true) => Some(negated),
            _ => None,
        }
    }
}

/// `l op r` for an `Expression` assignment operator on two literals, as the VM computes
/// and stores it (`expression.rs:181`), or `None` for one that traps (or is not an
/// assignment). Operator 5 (`=`) is the right operand.
pub(super) fn fold(op: u8, l: i16, r: i16) -> Option<i16> {
    let (l32, r32) = (i32::from(l), i32::from(r));
    let v = match op {
        3 => l32 + r32,
        4 => l32 - r32,
        5 => r32,
        6 => l32.wrapping_mul(r32),
        7 if r32 != 0 => l32 / r32,
        9 if (0..=16).contains(&r32) => l32 | flag_bit(r32),
        10 if (0..=16).contains(&r32) => l32 & !flag_bit(r32),
        12 if r32 != 0 => i32::from(l.wrapping_abs()) % i32::from(r.wrapping_abs()),
        13 => l32 & r32,
        18 => l32 | r32,
        19 => l32 ^ r32,
        // A negative square root stores 0 (`expression.rs:240`).
        20 if r32 >= 0 => (r32 as u32).isqrt() as i32,
        20 => 0,
        _ => return None,
    };
    Some(v as i16)
}

/// Whether `cond` already decides `atom`.
pub(super) fn decide(cond: &[(Atom, bool)], atom: Atom, interner: &Interner) -> Option<bool> {
    if let Some(v) = eval_atom(atom) {
        return Some(v);
    }
    if let Some(&(_, v)) = cond.iter().find(|(a, _)| *a == atom) {
        return Some(v);
    }
    // A condition that cannot hold leaves both branches to the paths' own pruning.
    Facts::solve(cond, interner)?.decide(atom, interner)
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
    if Facts::solve(&literals, interner).is_none() {
        return Feasibility::Unsat;
    }
    // Exact when every literal is a literal bound on an input, as written.
    let exact = literals.iter().all(|&(atom, _)| match atom {
        Atom::Outcome(_) => true,
        _ => atom_sym_vs_const(atom).is_some_and(|sym| interner.is_input(sym)),
    });
    Feasibility::Sat { exact }
}
