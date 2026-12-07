//! Where a tree body names each local a draw may fill, for the `std::rng` lints (`prefer_std`).

use super::*;

/// Per scratch cell, the `(line, column, writes only)` of each place a body names it.
pub type DrawSites = BTreeMap<String, Vec<(usize, usize, bool)>>;

/// Where the body `body` names each local a draw may fill (see `FileLinter::draw_sites`):
/// by name, each at its `(line, column)` and whether it only writes it there (`c = <value not
/// naming c>` or a draw into it); each `let` of a name as `let <name>` (a `let c: i16;` at its
/// line, writing; any other binding twice, reading), and as `slot <name>` when pinned to a
/// frame word. Also whether the body has a `raw { }` block, which may name any local.
pub fn draw_sites(body: &[V2Stmt]) -> (DrawSites, bool) {
    fn names(e: &V2Expr, k: &str) -> bool {
        let mut found = false;
        walk_expr(e, &mut |x| found |= is_ident(x, k));
        found
    }
    let mut sites: DrawSites = BTreeMap::new();
    let mut opaque = false;
    walk_stmts(body, &mut |s| {
        let mut writes: BTreeSet<usize> = BTreeSet::new();
        match s {
            V2Stmt::RawAir { .. } => opaque = true,
            V2Stmt::LetUninit {
                span, name, slot, ..
            } => {
                let mut mark = |k: String| sites.entry(k).or_default().push((span.line, 0, true));
                mark(format!("let {name}"));
                if slot.is_some() {
                    mark(format!("slot {name}"));
                }
            }
            V2Stmt::Let { .. }
            | V2Stmt::LetSome { .. }
            | V2Stmt::IfLetSome { .. }
            | V2Stmt::ForEach { .. } => {
                for name in s.binding_names() {
                    let e = sites.entry(format!("let {name}")).or_default();
                    e.push((0, 0, false));
                    e.push((0, 0, false));
                }
            }
            V2Stmt::Assign {
                target: target @ V2Expr::Ident(_, n),
                op: V2AssignOp::Set,
                value,
                ..
            } if !names(value, n) => {
                writes.insert(addr(target));
            }
            _ => {}
        }
        for e in stmt_exprs(s) {
            walk_expr(e, &mut |x| {
                if let V2Expr::Call { callee, args, .. } = x
                    && is_ident(callee, "random")
                    && let [cell, range] = args.as_slice()
                    && let V2Expr::MutRef { inner, .. } = &cell.value
                    && let V2Expr::Ident(_, n) = inner.as_ref()
                    && !names(&range.value, n)
                {
                    writes.insert(addr(inner.as_ref()));
                }
                if let V2Expr::Ident(at, n) = x {
                    let write = writes.contains(&addr(x));
                    sites
                        .entry(n.clone())
                        .or_default()
                        .push((at.line, at.column, write));
                }
            });
        }
    });
    for v in sites.values_mut() {
        v.sort_unstable();
    }
    (sites, opaque)
}
