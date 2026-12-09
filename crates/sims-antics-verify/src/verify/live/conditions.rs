//! Path-condition atoms, deciding conditions and feasibility.

use super::*;
use std::cell::RefCell;
use std::rc::Rc;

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
#[derive(Debug, Clone)]
pub(super) struct Facts {
    /// Union-find parents of the symbols in an equality class (absent: its own class).
    parent: BTreeMap<u32, u32>,
    /// Literal bounds of each class representative.
    ranges: BTreeMap<u32, Range>,
    /// Class representatives with one possible value.
    pins: BTreeMap<u32, i16>,
    /// Every other normalized atom of the condition, with its value.
    others: BTreeMap<Atom, bool>,
    /// Whether every pinned class is named by a leaf symbol (not an operator term), so a
    /// value that resolves to a literal under some of the pins resolves to the same one
    /// under all of them ([`Facts::extension`]).
    leaf_pins: bool,
}

/// How one more literal changes a condition's [`Facts`] ([`Facts::extension`]).
enum Extension {
    /// Not at all: an [`Atom::Outcome`], or an atom the facts already decide its way.
    Same,
    /// Narrows one class's range to this.
    Range(u32, Range),
    /// Adds an atom (with its value) to [`Facts::others`].
    Other(Atom, bool),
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
            leaf_pins: true,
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
        facts.leaf_pins = facts.pins.keys().all(|&rep| interner.key(rep).is_leaf());
        Some(facts)
    }

    /// What [`Facts::solve`] of this condition followed by `literal` finds, as a change to
    /// these facts, when that is certain without solving again; `None` otherwise (and then
    /// it also may be unsatisfiable).
    ///
    /// Let these facts be `solve(cond)`, reached through pin sets `P0 = {} ⊂ ... ⊂ Pm` with
    /// pins `Pm` no operator term names (`leaf_pins`), and let `literal` be `l < r` or
    /// `l == r` (not taken true between two symbols, which would join classes), each side a
    /// literal or a symbol whose class is named by a leaf that is not pinned. Then:
    ///
    /// - The literal reads the same atom `N` under every `Pk`: its sides resolve to their
    ///   class names whatever is pinned, and only a pin of its own class or an operator term
    ///   could change that.
    /// - Every other literal reads in round `k` of `solve(cond + literal)` as in round `k` of
    ///   `solve(cond)`, while both have pinned the same: a round reads each literal alone.
    /// - A literal of `cond` that bounds class `X` in round `k` bounds it alike in every later
    ///   round: `X` stays an unpinned leaf, and a literal it is compared with stays that
    ///   literal (a pin never changes once made, and with no operator term pinned, a term
    ///   that folds to a literal folds to the same one later). So `X`'s range only narrows
    ///   from round to round: `R0(X) ⊇ ... ⊇ Rm(X)`.
    /// - If `N` is decided, its value is the literal's own, or `solve` would fail; the rounds
    ///   are those of `solve(cond)`.
    /// - If `N` bounds class `X`, and `Rm(X)` narrowed by it still has two values or more,
    ///   then so has every `Rk(X)` narrowed by it: no round empties or pins `X`, so the
    ///   rounds pin what `solve(cond)` pinned and stop where it stopped.
    /// - Otherwise `N` joins [`Facts::others`] in every round. Another literal that reads as
    ///   `N` in round `k` reads as `N` in round `m` too (its sides resolve to the same
    ///   unpinned leaves), so a conflict in any round is a conflict in `self.others`.
    ///
    /// In each case `solve(cond + literal)` is these facts with the change. Every other case
    /// (an `Outcome`'s no-op aside) returns `None`: a flag test, a join of classes, an
    /// operator term or pinned class on either side, a conflict, a range left with one value
    /// or none.
    fn extension(
        &self,
        (atom, value): (Atom, bool),
        interner: &Interner,
        delta: &Delta,
    ) -> Option<Extension> {
        let (l, r) = match atom {
            Atom::Outcome(_) => return Some(Extension::Same),
            Atom::Eq(Val::Sym(_), Val::Sym(_)) if value => return None,
            Atom::Lt(l, r) | Atom::Eq(l, r) => (l, r),
            Atom::Flag(..) => return None,
        };
        let unpinned_leaf = |v: Val| match v {
            Val::Const(_) => true,
            Val::Sym(s) => {
                let rep = self.find(s);
                !self.pins.contains_key(&rep) && interner.key(rep).is_leaf()
            }
        };
        if !self.leaf_pins || !unpinned_leaf(l) || !unpinned_leaf(r) {
            return None;
        }
        let (atom, negated) = match self.normalize(atom, interner) {
            Norm::Known(v) => return (v == value).then_some(Extension::Same),
            Norm::Atom(atom, negated) => (atom, negated),
        };
        let value = value != negated;
        match atom_sym_vs_const(atom) {
            Some(sym) => {
                let mut range = delta.range(self, sym).cloned().unwrap_or_else(Range::full);
                range.apply(atom, value, sym);
                (range.count() >= 2).then_some(Extension::Range(sym, range))
            }
            None => match delta.other(self, atom) {
                Some(v) if v != value => None,
                Some(_) => Some(Extension::Same),
                None => Some(Extension::Other(atom, value)),
            },
        }
    }

    /// These facts with `delta`'s changes made.
    fn with(&self, delta: Delta) -> Self {
        let mut facts = self.clone();
        facts.ranges.extend(delta.ranges);
        facts.others.extend(delta.others);
        facts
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

    /// Whether the condition (with `delta`'s changes) decides `atom`.
    fn decide(&self, atom: Atom, interner: &Interner, delta: &Delta) -> Option<bool> {
        let (atom, negated) = match self.normalize(atom, interner) {
            Norm::Known(v) => return Some(v),
            Norm::Atom(atom, negated) => (atom, negated),
        };
        if let Some(v) = delta.other(self, atom) {
            return Some(v != negated);
        }
        let sym = atom_sym_vs_const(atom)?;
        let range = delta.range(self, sym).cloned().unwrap_or_else(Range::full);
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
pub(super) fn decide(cond: &PathCond, atom: Atom, interner: &Interner) -> Option<bool> {
    if let Some(v) = eval_atom(atom) {
        return Some(v);
    }
    if let Some(v) = cond.find(atom) {
        return Some(v);
    }
    // A condition that cannot hold leaves both branches to the paths' own pruning.
    cond.decide(atom, interner)
}

/// Changes to a [`Facts`] (from [`Facts::extension`]) not made to it yet: what a path
/// learned since the facts it shares with the paths it split from. A later entry for a
/// class or atom stands over an earlier one, and over the facts'.
#[derive(Debug, Clone, Default)]
struct Delta {
    ranges: Vec<(u32, Range)>,
    others: Vec<(Atom, bool)>,
}

impl Delta {
    /// Past this many changes the facts are copied with them made.
    const MAX: usize = 32;

    fn range<'a>(&'a self, facts: &'a Facts, sym: u32) -> Option<&'a Range> {
        match self.ranges.iter().rev().find(|(s, _)| *s == sym) {
            Some((_, range)) => Some(range),
            None => facts.ranges.get(&sym),
        }
    }

    fn other(&self, facts: &Facts, atom: Atom) -> Option<bool> {
        match self.others.iter().rev().find(|(a, _)| *a == atom) {
            Some(&(_, value)) => Some(value),
            None => facts.others.get(&atom).copied(),
        }
    }

    fn len(&self) -> usize {
        self.ranges.len() + self.others.len()
    }
}

/// [`Facts::solve`] of a path condition's first `n` literals, as facts shared with the
/// paths it split from and the changes since.
#[derive(Debug, Clone)]
struct Solved {
    n: usize,
    facts: Rc<Facts>,
    delta: Delta,
}

/// A path's condition: literals that are only ever appended, with what solving a prefix
/// of them found ([`Solved`]), which [`PathCond::decide`] brings up to date literal by
/// literal ([`Facts::extension`]) instead of solving the whole condition again at every
/// branch.
#[derive(Debug, Clone, Default)]
pub(super) struct PathCond {
    literals: Vec<(Atom, bool)>,
    solved: RefCell<Option<Solved>>,
    /// The value each atom first takes in `literals[..n]`, for this `n`
    /// ([`PathCond::find`]); shared with the paths this one split from.
    first: RefCell<(usize, Rc<BTreeMap<Atom, bool>>)>,
}

impl PathCond {
    pub(super) fn push(&mut self, literal: (Atom, bool)) {
        self.literals.push(literal);
    }

    /// A copy for one side of a split, with room for the next few literals; it shares
    /// the facts solved so far.
    pub(super) fn fork(&self) -> Self {
        let mut literals = Vec::with_capacity(self.literals.len() + 8);
        literals.extend_from_slice(&self.literals);
        Self {
            literals,
            solved: self.solved.clone(),
            first: self.first.clone(),
        }
    }

    pub(super) fn into_literals(self) -> Vec<(Atom, bool)> {
        self.literals
    }

    /// The value of the first literal on `atom`, as written.
    fn find(&self, atom: Atom) -> Option<bool> {
        let mut first = self.first.borrow_mut();
        let (n, index) = &mut *first;
        if let Some(&v) = index.get(&atom) {
            return Some(v);
        }
        let found = self.literals[*n..]
            .iter()
            .find(|(a, _)| *a == atom)
            .map(|&(_, v)| v);
        // Past this many literals not in the index, they are added to a copy of it.
        if self.literals.len() - *n > Delta::MAX {
            let index = Rc::make_mut(index);
            for &(a, v) in &self.literals[*n..] {
                index.entry(a).or_insert(v);
            }
            *n = self.literals.len();
        }
        found
    }

    /// Whether the condition decides `atom` ([`Facts::decide`] of [`Facts::solve`] of
    /// it), or `None` also when it cannot hold.
    fn decide(&self, atom: Atom, interner: &Interner) -> Option<bool> {
        let mut solved = self.solved.borrow_mut();
        let solved = self.bring_up_to_date(&mut solved, interner)?;
        solved.facts.decide(atom, interner, &solved.delta)
    }

    /// The facts of the prefix solved last, extended by each literal since where that is
    /// exact, else solved again; `None` when the condition cannot hold.
    fn bring_up_to_date<'a>(
        &self,
        solved: &'a mut Option<Solved>,
        interner: &Interner,
    ) -> Option<&'a Solved> {
        if let Some(s) = solved.as_mut() {
            while let Some(&literal) = self.literals.get(s.n) {
                match s.facts.extension(literal, interner, &s.delta) {
                    None => break,
                    Some(Extension::Same) => {}
                    Some(Extension::Range(sym, range)) => s.delta.ranges.push((sym, range)),
                    Some(Extension::Other(atom, value)) => s.delta.others.push((atom, value)),
                }
                s.n += 1;
            }
            if s.delta.len() > Delta::MAX {
                s.facts = Rc::new(s.facts.with(std::mem::take(&mut s.delta)));
            }
        }
        if solved.as_ref().is_none_or(|s| s.n < self.literals.len()) {
            *solved = Facts::solve(&self.literals, interner).map(|facts| Solved {
                n: self.literals.len(),
                facts: Rc::new(facts),
                delta: Delta::default(),
            });
        }
        solved.as_ref()
    }
}

impl From<Vec<(Atom, bool)>> for PathCond {
    fn from(literals: Vec<(Atom, bool)>) -> Self {
        Self {
            literals,
            solved: RefCell::new(None),
            first: RefCell::default(),
        }
    }
}

impl std::ops::Deref for PathCond {
    type Target = [(Atom, bool)];

    fn deref(&self) -> &Self::Target {
        &self.literals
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic generator (no `rand` dependency).
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self, n: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % n
        }
    }

    /// Leaves `p0..p7`, and operator terms over them and small literals (some of which
    /// fold once a leaf is pinned).
    fn symbols(interner: &mut Interner) -> Vec<Val> {
        let leaves: Vec<Val> = (0..8).map(|i| interner.sym(SymKey::InitParam(i))).collect();
        let mut vals = leaves.clone();
        for (op, l, r) in [
            (3, leaves[0], Val::Const(1)),
            (4, leaves[1], leaves[2]),
            (13, Val::Const(6), leaves[3]),
            (6, leaves[0], leaves[1]),
            (9, leaves[2], Val::Const(3)),
        ] {
            vals.push(interner.sym(SymKey::Op(op, l, r)));
        }
        vals
    }

    /// A random literal: over any of `vals` (`mode` 0), over the leaves (1), or mostly
    /// `leaf != c` for a wide-ranging literal `c` (2), which rarely pins anything.
    fn literal(rng: &mut Lcg, vals: &[Val], mode: u64) -> (Atom, bool) {
        if mode == 2 {
            let (x, c) = (
                vals[rng.next(8) as usize],
                Val::Const(rng.next(201) as i16 - 100),
            );
            return match rng.next(6) {
                0 => (Atom::Lt(x, c), rng.next(2) == 0),
                1 => (Atom::Lt(c, x), rng.next(2) == 0),
                _ => (eq_atom(x, c), false),
            };
        }
        let leaves_only = mode == 1;
        let pick = |rng: &mut Lcg| {
            if rng.next(3) == 0 {
                Val::Const(rng.next(9) as i16 - 3)
            } else {
                let n = if leaves_only { 8 } else { vals.len() as u64 };
                vals[rng.next(n) as usize]
            }
        };
        let (l, r) = (pick(rng), pick(rng));
        let atom = match rng.next(9) {
            0 => Atom::Flag(l, Val::Const(rng.next(4) as i16)),
            1 => Atom::Outcome(rng.next(3) as u32),
            2..=5 => Atom::Lt(l, r),
            _ => eq_atom(l, r),
        };
        (atom, rng.next(2) == 0)
    }

    /// Checks `cond`'s kept facts against solving it again, and its index of first values
    /// against a scan. Returns whether every literal since the facts last solved extended
    /// them, and whether that crossed [`Delta::MAX`] into a copy of the facts.
    fn check(cond: &PathCond, interner: &Interner, probe: Atom) -> (bool, bool) {
        let extends = cond.solved.borrow().as_ref().is_some_and(|s| {
            let mut delta = s.delta.clone();
            s.n < cond.len()
                && cond[s.n..]
                    .iter()
                    .all(|&l| match s.facts.extension(l, interner, &delta) {
                        None => false,
                        Some(Extension::Same) => true,
                        Some(Extension::Range(sym, r)) => {
                            delta.ranges.push((sym, r));
                            true
                        }
                        Some(Extension::Other(a, v)) => {
                            delta.others.push((a, v));
                            true
                        }
                    })
        });
        // The index of first values agrees with a scan, for atoms in the condition (some
        // taken both ways) and others.
        let probes: Vec<Atom> = cond.iter().rev().step_by(5).map(|&(a, _)| a).collect();
        for atom in probes.into_iter().chain([probe]) {
            let scan = cond.iter().find(|(a, _)| *a == atom).map(|&(_, v)| v);
            assert_eq!(cond.find(atom), scan);
        }
        let mut solved = cond.solved.borrow_mut();
        let delta_before = solved.as_ref().map_or(0, |s| s.delta.len());
        let got = cond
            .bring_up_to_date(&mut solved, interner)
            .map(|s| s.facts.with(s.delta.clone()));
        // Changes past `Delta::MAX` were made to a copy of the facts.
        let merged = extends
            && solved
                .as_ref()
                .is_some_and(|s| s.delta.len() < delta_before);
        drop(solved);
        let want = Facts::solve(cond, interner);
        assert_eq!(
            format!("{got:?}"),
            format!("{want:?}"),
            "condition {:?}",
            &**cond
        );
        (extends, merged)
    }

    /// The facts [`PathCond`] keeps, extended literal by literal, are what solving the
    /// whole condition again finds, on every prefix of many random conditions (forked
    /// and read at random points, mostly over leaves, so the extension applies). The
    /// branches of a split live on side by side and take different literals, so nothing
    /// one adds to the facts or the index it shares may reach the other.
    #[test]
    fn path_cond_extension_matches_full_solve() {
        let mut interner = Interner::new();
        let vals = symbols(&mut interner);
        let mut rng = Lcg(0x5eed);
        let (mut extended, mut checked, mut merged, mut siblings_checked) = (0, 0, 0, 0);
        for _ in 0..3000 {
            let mut cond = PathCond::default();
            // Other branches, with the literals each must still hold.
            let mut siblings: Vec<(PathCond, Vec<(Atom, bool)>)> = Vec::new();
            let mode = rng.next(3);
            let len = if mode == 2 {
                rng.next(120) + 40
            } else {
                rng.next(60) + 1
            };
            for _ in 0..len {
                // Like a path, mostly follow the branch the condition allows.
                let (atom, value) = literal(&mut rng, &vals, mode);
                let allowed = if rng.next(8) == 0 {
                    None
                } else {
                    cond.decide(atom, &interner)
                };
                cond.push((atom, allowed.unwrap_or(value)));
                if rng.next(3) == 0 {
                    continue;
                }
                if rng.next(4) == 0 {
                    // The other branch takes a literal of its own and waits.
                    let mut other = cond.fork();
                    other.push(literal(&mut rng, &vals, mode));
                    let literals = other.to_vec();
                    if siblings.len() == 4 {
                        siblings.remove(0);
                    }
                    siblings.push((other, literals));
                }
                if !siblings.is_empty() && rng.next(8) == 0 {
                    // Carry on down a waiting branch instead.
                    let i = rng.next(siblings.len() as u64) as usize;
                    let literals = cond.to_vec();
                    let (other, _) =
                        std::mem::replace(&mut siblings[i], (std::mem::take(&mut cond), literals));
                    cond = other;
                }
                let (extends, crossed) = check(&cond, &interner, literal(&mut rng, &vals, mode).0);
                merged += usize::from(crossed);
                checked += 1;
                extended += usize::from(extends);
            }
            for (other, literals) in &siblings {
                assert_eq!(&**other, &literals[..]);
                check(other, &interner, literal(&mut rng, &vals, mode).0);
                siblings_checked += 1;
            }
        }
        // The extension is exercised, not only the fallback.
        assert!(extended > checked / 10, "{extended} of {checked}");
        assert!(merged > 100, "{merged}");
        assert!(siblings_checked > 1000, "{siblings_checked}");
    }
}
