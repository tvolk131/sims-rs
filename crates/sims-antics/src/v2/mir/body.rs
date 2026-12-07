//! The MIR body: a structured control-flow tree of statements (`Stmt`): simple instructions, `if` /
//! `else if` / `else` chains, `while` loops, labelled blocks and raw regions, plus block walkers
//! and name-mention queries.

use super::*;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Stmt {
    /// One simple instruction: a single `;`-terminated `.air` statement, typed by
    /// [`classify`] as an [`InstKind`].
    Inst(Inst),
    If {
        /// `(condition, body)` for the `if` and each `else if`.
        arms: Vec<(Cond, Vec<Stmt>)>,
        else_body: Option<Vec<Stmt>>,
    },
    /// `while cond { }`, or `while true { }` (no condition node) when `cond` is `None`;
    /// `'label: while ..` when `label` is set, which a `break 'label;` / `continue 'label;`
    /// inside may name.
    While {
        label: Option<String>,
        cond: Option<Cond>,
        body: Vec<Stmt>,
    },
    /// `'label: { .. }`: a block (no node of its own) that `break 'label;` inside leaves.
    Block { label: String, body: Vec<Stmt> },
    /// A raw block's lines outside the modelled subset ([`RawRegion`]): a body holding one is
    /// not [`Finished::modelled`], so the passes that need the control flow leave it alone.
    Raw(RawRegion),
}

/// A loop or labelled block a `break` / `continue` inside may leave, as the flow analyses track
/// them: `brk` is the state a `break` carries to after it, `cont` a `continue`'s (unused for a
/// block, which `continue` cannot name).
pub(crate) struct Target<T> {
    pub(crate) label: Option<String>,
    pub(crate) is_loop: bool,
    pub(crate) brk: T,
    pub(crate) cont: T,
}

/// The index in `targets` (innermost last) of the loop or block a jump leaves: the innermost
/// one carrying `label`, or with no label the innermost loop (as `.air` resolves them: a
/// labelled block passes an unlabelled jump on). `None` when the jump names nothing in
/// `targets` (a label outside the analysed body, or `continue` to a block): callers then
/// assume the worst.
pub(crate) fn jump_target<T>(
    targets: &[Target<T>],
    label: Option<&str>,
    is_continue: bool,
) -> Option<usize> {
    let i = match label {
        Some(l) => targets
            .iter()
            .rposition(|t| t.label.as_deref() == Some(l))?,
        None => targets.iter().rposition(|t| t.is_loop)?,
    };
    (!is_continue || targets[i].is_loop).then_some(i)
}

/// Whether running `next` first cannot observe the previous node's result: assignments and
/// `let` initializers are expression nodes, `return` sets the result, and so do `if`/`while`
/// tests that are expression compares (no primitive call).
pub(crate) fn is_decl(n: &Stmt) -> bool {
    matches!(n, Stmt::Inst(l) if matches!(classify(l), InstKind::Let { init: None, .. }))
}

// ---------------------------------------------------------------------------
// Passes
// ---------------------------------------------------------------------------

pub(crate) fn for_each_block(nodes: &mut Vec<Stmt>, f: &mut impl FnMut(&mut Vec<Stmt>)) {
    for n in nodes.iter_mut() {
        match n {
            Stmt::Inst(_) | Stmt::Raw(_) => {}
            Stmt::If { arms, else_body } => {
                for (_, body) in arms.iter_mut() {
                    for_each_block(body, f);
                }
                if let Some(body) = else_body {
                    for_each_block(body, f);
                }
            }
            Stmt::While { body, .. } | Stmt::Block { body, .. } => for_each_block(body, f),
        }
    }
    f(nodes);
}

pub(crate) fn collect_lets(nodes: &[Stmt], out: &mut Vec<String>) {
    for n in nodes {
        match n {
            Stmt::Inst(l) => {
                if let InstKind::Let { name, .. } = classify(l) {
                    out.push(name.to_owned());
                }
            }
            Stmt::If { arms, else_body } => {
                for (_, body) in arms {
                    collect_lets(body, out);
                }
                if let Some(body) = else_body {
                    collect_lets(body, out);
                }
            }
            Stmt::While { body, .. } | Stmt::Block { body, .. } => collect_lets(body, out),
            Stmt::Raw(region) => {
                for line in region.lines() {
                    if let InstKind::Let { name, .. } = classify(line) {
                        out.push(name.to_owned());
                    }
                }
            }
        }
    }
}

/// Whether any line or condition in `nodes` names `name`.
pub(crate) fn mentions(nodes: &[Stmt], name: &str) -> bool {
    let named = |text: &str| text.contains(name) && idents(text).contains(&name);
    nodes.iter().any(|n| match n {
        Stmt::Inst(l) => named(l),
        Stmt::If { arms, else_body } => {
            arms.iter().any(|(c, b)| named(c) || mentions(b, name))
                || else_body.as_deref().is_some_and(|b| mentions(b, name))
        }
        Stmt::While { cond, body, .. } => {
            cond.as_deref().is_some_and(named) || mentions(body, name)
        }
        Stmt::Block { body, .. } => mentions(body, name),
        Stmt::Raw(region) => named(region.text()),
    })
}

/// Every mention of each identifier: `(reads, writes-only lines)`.
pub(crate) fn mention_counts<'a>(
    nodes: &'a [Stmt],
    counts: &mut BTreeMap<&'a str, (usize, usize)>,
) {
    let add_text = |text: &'a str, counts: &mut BTreeMap<&'a str, (usize, usize)>| {
        for id in idents(text) {
            counts.entry(id).or_default().0 += 1;
        }
    };
    for n in nodes {
        match n {
            Stmt::Inst(l) => match classify(l) {
                InstKind::Let { name, init } => {
                    counts.entry(name).or_default().1 += 1;
                    if let Some(init) = init {
                        add_text(init, counts);
                    }
                }
                InstKind::Assign { lhs, op: ":=", rhs } if is_ident(lhs) => {
                    counts.entry(lhs).or_default().1 += 1;
                    add_text(rhs, counts);
                }
                _ => add_text(l, counts),
            },
            Stmt::If { arms, else_body } => {
                for (cond, body) in arms {
                    add_text(cond, counts);
                    mention_counts(body, counts);
                }
                if let Some(body) = else_body {
                    mention_counts(body, counts);
                }
            }
            Stmt::While { cond, body, .. } => {
                if let Some(c) = cond {
                    add_text(c, counts);
                }
                mention_counts(body, counts);
            }
            Stmt::Block { body, .. } => mention_counts(body, counts),
            Stmt::Raw(region) => add_text(region.text(), counts),
        }
    }
}

/// Whether a block can leave an enclosing unlabelled loop other than by falling off its end: an
/// unlabelled `break` or `continue` at this loop level (nested loops own theirs; a labelled
/// block passes them through). A labelled jump names some other loop or block, so it leaves
/// the same way with or without this loop around it.
pub(crate) fn has_loop_exit(nodes: &[Stmt]) -> bool {
    fn walk(nodes: &[Stmt], nested: bool) -> bool {
        nodes.iter().any(|n| match n {
            Stmt::Inst(l) => match classify(l) {
                InstKind::Break(label) | InstKind::Continue(label) => label.is_none() && !nested,
                _ => false,
            },
            Stmt::If { arms, else_body } => {
                arms.iter().any(|(_, b)| walk(b, nested))
                    || else_body.as_deref().is_some_and(|b| walk(b, nested))
            }
            Stmt::Block { body, .. } => walk(body, nested),
            Stmt::While { body, .. } => walk(body, true),
            // A region's jumps are not modelled: it may leave any loop.
            Stmt::Raw(_) => true,
        })
    }
    walk(nodes, false)
}
