//! Statement flow helpers (leaves, jumps, raw labels and locals) and draw sites and temp reads.

use super::*;

/// Per scratch cell, the `(line, column, writes only)` of each place a body names it.
pub type DrawSites = BTreeMap<String, Vec<(usize, usize, bool)>>;

/// Whether control never goes on past `s` to the next statement of its block: a `return`,
/// `panic!()`, `break` or `continue`, or an `if` with an `else` / a `match` with a `_`
/// arm whose every branch leaves, a labelled block whose body leaves and that no jump
/// names, or a `with lock` whose body leaves. (A `match` without `_` falls through for a
/// value no arm names; a loop, `defer` or `animate` may go on.)
pub fn stmt_leaves(s: &V2Stmt) -> bool {
    let leaves = |list: &[V2Stmt]| list.iter().any(stmt_leaves);
    match s {
        V2Stmt::Return { .. }
        | V2Stmt::ReturnError { .. }
        | V2Stmt::Break { .. }
        | V2Stmt::Continue { .. } => true,
        V2Stmt::If {
            then_body,
            else_body,
            ..
        }
        | V2Stmt::IfLetSome {
            then_body,
            else_body,
            ..
        } => !else_body.is_empty() && leaves(then_body) && leaves(else_body),
        // `match Dialog::...show()` is checked exhaustive by lowering, as one with `_` is.
        V2Stmt::Match {
            scrutinee, arms, ..
        } => {
            (arms
                .iter()
                .any(|a| matches!(a.pattern, MatchPattern::Wildcard(_)))
                || crate::v2::lower::extract_builder_chain(scrutinee)
                    .is_some_and(|c| c.noun == "Dialog" && c.terminal == "show"))
                && arms.iter().all(|a| leaves(&a.body))
        }
        // `'b: { .. }` goes on past its `}` when its body does, or by a `break 'b;` in it
        // (a dead one too: searching only live jumps would call this again for each nested
        // block, exponential in the nesting).
        V2Stmt::Block { label, body, .. } => leaves(body) && !jumps_to(body, label),
        // `with lock` always runs its body (it sets the lock, and releases it on the way out).
        V2Stmt::WithLock { body, .. } => leaves(body),
        _ => false,
    }
}

/// The statement lists nested in `s`, each once: [`stmt_blocks`], and the diverging `{ .. }`
/// branches of `if` / `match` expressions anywhere in its expressions (a labelled `break` may
/// sit in one; a `let`'s top-level branches are in both).
pub fn nested_lists(s: &V2Stmt) -> Vec<&[V2Stmt]> {
    let mut lists = stmt_blocks(s);
    let mut branches: Vec<&[V2Stmt]> = Vec::new();
    for e in stmt_exprs(s) {
        walk_expr(e, &mut |x| {
            if let V2Expr::Block { body, .. } = x {
                branches.push(body);
            }
        });
    }
    for b in branches {
        if !lists.iter().any(|l| std::ptr::eq(*l, b)) {
            lists.push(b);
        }
    }
    lists
}

/// Whether a `break 'label;` or `continue 'label;` in `list`, the body of the statement
/// labelled `label`, names that statement. A label may not shadow one in scope, but a
/// `defer` body or an `animate` handler starts its own scope, and no jump leaves one (#532):
/// neither is searched. A statement in the body labelled the same (inside such a scope, or
/// in a `for` loop's `else` block) hides the label in its own body.
pub fn jumps_to(list: &[V2Stmt], label: &str) -> bool {
    list.iter().any(|s| match s {
        V2Stmt::Break { label: Some(l), .. } | V2Stmt::Continue { label: Some(l), .. } => {
            l == label
        }
        V2Stmt::Defer { .. } => false,
        V2Stmt::Expr { expr, .. } | V2Stmt::Let { init: expr, .. }
            if !crate::v2::specialize::closure_bodies(expr).is_empty() =>
        {
            false
        }
        V2Stmt::Block { label: l, .. } if l == label => false,
        V2Stmt::While { label: Some(l), .. } | V2Stmt::ForEach { label: Some(l), .. }
            if l == label =>
        {
            false
        }
        other => nested_lists(other).into_iter().any(|b| jumps_to(b, label)),
    })
}

/// Whether any `break 'label;` / `continue 'label;` in `list` spells `label`, in any scope.
/// Lowering keeps a loop's label (and its `.air` label) when one does, even one naming a
/// same-spelled label in a nested `defer`.
pub fn spells_jump_to(list: &[V2Stmt], label: &str) -> bool {
    list.iter().any(|s| match s {
        V2Stmt::Break { label: Some(l), .. } | V2Stmt::Continue { label: Some(l), .. } => {
            l == label
        }
        other => nested_lists(other)
            .into_iter()
            .any(|b| spells_jump_to(b, label)),
    })
}

/// Whether nothing after `list[i]` runs: it always leaves, and the body has no raw `->` edge
/// (`raw_edges`; a numeric or named edge may land anywhere, so nothing is cut).
pub fn ends_list(list: &[V2Stmt], i: usize, raw_edges: bool) -> bool {
    !raw_edges && stmt_leaves(&list[i])
}

/// Whether a jump in the body of a loop labelled `own` leaves the loop: a `break;` outside
/// any nested loop, a `break 'l;` naming a label outside the body (the loop's own, or an
/// enclosing loop's or block's), or a `continue 'l;` naming an enclosing loop. (`continue
/// 'own;` stays in the loop, and a jump to a label the body declares stays in the body.)
/// Only jumps control can reach count: a list is not searched past a statement that always
/// leaves it, and no jump leaves a `defer` body or an `animate` handler (#532).
pub fn jumps_out_of_loop(body: &[V2Stmt], own: Option<&str>, raw_edges: bool) -> bool {
    fn walk(
        list: &[V2Stmt],
        own: Option<&str>,
        nested: bool,
        raw_edges: bool,
        inner: &mut Vec<String>,
    ) -> bool {
        for (i, s) in list.iter().enumerate() {
            let inside = |l: &String| inner.contains(l);
            let out = match s {
                V2Stmt::Break { label: None, .. } => !nested,
                V2Stmt::Break { label: Some(l), .. } => !inside(l),
                V2Stmt::Continue { label: Some(l), .. } => !inside(l) && own != Some(l.as_str()),
                V2Stmt::Continue { label: None, .. } | V2Stmt::Defer { .. } => false,
                V2Stmt::Expr { expr, .. } | V2Stmt::Let { init: expr, .. }
                    if !crate::v2::specialize::closure_bodies(expr).is_empty() =>
                {
                    false
                }
                V2Stmt::While { label, body, .. } => {
                    inner.extend(label.iter().cloned());
                    let out = walk(body, own, true, raw_edges, inner);
                    inner.truncate(inner.len() - usize::from(label.is_some()));
                    out
                }
                V2Stmt::ForEach {
                    label,
                    body,
                    else_body,
                    ..
                } => {
                    inner.extend(label.iter().cloned());
                    // The `else` block runs after the loop: an unlabelled `break` there is
                    // taken as leaving this one (no exit is missed).
                    let out = walk(body, own, true, raw_edges, inner)
                        || else_body
                            .as_deref()
                            .is_some_and(|b| walk(b, own, nested, raw_edges, inner));
                    inner.truncate(inner.len() - usize::from(label.is_some()));
                    out
                }
                V2Stmt::Block { label, body, .. } => {
                    inner.push(label.clone());
                    let out = walk(body, own, nested, raw_edges, inner);
                    inner.pop();
                    out
                }
                other => nested_lists(other)
                    .into_iter()
                    .any(|b| walk(b, own, nested, raw_edges, inner)),
            };
            if out {
                return true;
            }
            if ends_list(list, i, raw_edges) {
                return false;
            }
        }
        false
    }
    walk(body, own, false, raw_edges, &mut Vec::new())
}

/// Whether `.air` code defines a label (`@name:`) outside its comments and strings.
pub fn raw_defines_label(code: &str) -> bool {
    let code = air_code_only(code);
    code.match_indices('@').any(|(at, _)| {
        let rest = &code[at + 1..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        end > 0 && rest[end..].trim_start().starts_with(':')
    })
}

/// A statement's span (that of its first token).
/// The address of an expression node, to recognise it again in a walk.
pub fn addr(e: &V2Expr) -> usize {
    std::ptr::from_ref(e) as usize
}

/// The `.air` locals (`let NAME` / `local NAME`) a `raw` block declares.
pub fn raw_locals(code: &str) -> Vec<String> {
    use crate::lexer::TokenKind as K;
    let Ok(tokens) = crate::lexer::tokenize(code) else {
        return Vec::new();
    };
    tokens
        .windows(2)
        .filter_map(|w| match (&w[0].kind, &w[1].kind) {
            (K::Ident(kw), K::Ident(name)) if kw == "let" || kw == "local" => Some(name.clone()),
            _ => None,
        })
        .collect()
}

/// Parses a `raw` block's `code` after `prelude` the way lowering validates it. On failure,
/// the error and the wrapped text's line holding the code's first line.
pub fn raw_parse(
    prelude: &str,
    code: &str,
) -> std::result::Result<(), (crate::error::Error, usize)> {
    let wrapped = format!("tree 4096 \"__raw_check\" {{\n{prelude}{code}\n}}\n");
    match crate::parser::parse_module(&wrapped) {
        Ok(_) => Ok(()),
        Err(e) => Err((e, 2 + prelude.lines().count())),
    }
}

/// The constants a `raw` block declares itself, by full name (`K`, `T.e`).
pub fn raw_own_consts(code: &str) -> BTreeSet<String> {
    use crate::lexer::TokenKind as K;
    let Ok(tokens) = crate::lexer::tokenize(code) else {
        return BTreeSet::new();
    };
    let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
    tokens
        .iter()
        .enumerate()
        .filter(|(_, t)| matches!(&t.kind, K::Ident(k) if k == "const"))
        .filter_map(|(i, _)| match (kind(i + 1), kind(i + 2), kind(i + 3)) {
            (Some(K::Ident(n)), Some(K::Dot), Some(K::Ident(e))) => Some(format!("{n}.{e}")),
            (Some(K::Ident(n)), _, _) => Some(n.clone()),
            _ => None,
        })
        .collect()
}

/// `const NAME = GUESS;` for each name a `raw` block's code uses that another module may
/// declare: a word (`NAME`) or table entry (`T.e`) that is no keyword, call, label, field
/// or declaration, is not in `known`, and the block does not declare itself.
pub fn raw_guesses(code: &str, known: &BTreeSet<String>) -> String {
    use crate::lexer::TokenKind as K;
    let Ok(tokens) = crate::lexer::tokenize(code) else {
        return String::new();
    };
    let own = raw_own_consts(code);
    let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
    let mut out = BTreeSet::new();
    for (i, t) in tokens.iter().enumerate() {
        let K::Ident(word) = &t.kind else {
            continue;
        };
        let declares = i > 0
            && matches!(&tokens[i - 1].kind, K::Ident(k) if matches!(k.as_str(), "let" | "local" | "const"));
        if (i > 0 && tokens[i - 1].kind == K::Dot)
            || declares
            || crate::parser::is_reserved_ident(word)
            || matches!(kind(i + 1), Some(K::LParen | K::Colon))
        {
            continue;
        }
        let name = match (kind(i + 1), kind(i + 2)) {
            (Some(K::Dot), Some(K::Ident(entry))) => format!("{word}.{entry}"),
            _ => word.clone(),
        };
        if !known.contains(&name) && !own.contains(&name) {
            out.insert(name);
        }
    }
    out.iter()
        .map(|n| format!("const {n} = GUESS;\n"))
        .collect()
}

/// Whether a `raw` block's brackets balance (an unbalanced block may continue another).
pub fn raw_balanced(code: &str) -> bool {
    use crate::lexer::TokenKind as K;
    let Ok(tokens) = crate::lexer::tokenize(code) else {
        return false;
    };
    let mut depth = 0i64;
    for t in &tokens {
        match t.kind {
            K::LBrace | K::LParen | K::LBracket => depth += 1,
            K::RBrace | K::RParen | K::RBracket => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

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

/// How many times `e` names `temp[k]`.
pub fn temp_mentions(e: &V2Expr, k: u8) -> usize {
    let mut n = 0;
    walk_expr(e, &mut |x| n += usize::from(is_temp_index(x, k)));
    n
}

fn is_temp_index(e: &V2Expr, k: u8) -> bool {
    matches!(e, V2Expr::Index { base, index, .. }
        if is_ident(base, "temp") && matches!(index.as_ref(), V2Expr::Int(_, n) if *n == i64::from(k)))
}

/// Whether `s` (with its nested bodies) names `temp[k]`, or holds a `raw { }` block.
pub fn stmt_names_temp(s: &V2Stmt, k: u8) -> bool {
    let mut found = false;
    walk_stmts(std::slice::from_ref(s), &mut |t| {
        found |= matches!(t, V2Stmt::RawAir { .. })
            || stmt_exprs(t).into_iter().any(|e| temp_mentions(e, k) > 0);
    });
    found
}

/// Whether `list` reads `temp[k]` nowhere before a statement of its own that overwrites it
/// whole (`temp[k] = <value not naming it>;`, or a draw into it). Statements before that one
/// may not name it at all.
pub fn temp_unread_until_written(list: &[V2Stmt], k: u8) -> bool {
    for s in list {
        let whole_write = match s {
            V2Stmt::Assign {
                target,
                op: V2AssignOp::Set,
                value,
                ..
            } => is_temp_index(target, k) && temp_mentions(value, k) == 0,
            V2Stmt::Expr { expr, .. } => {
                matches!(expr, V2Expr::Call { callee, args, .. }
                    if is_ident(callee, "random")
                        && matches!(args.as_slice(), [cell, range]
                            if matches!(&cell.value, V2Expr::MutRef { inner, .. } if is_temp_index(inner, k))
                                && temp_mentions(&range.value, k) == 0))
            }
            _ => false,
        };
        if whole_write {
            return true;
        }
        if stmt_names_temp(s, k) {
            return false;
        }
    }
    true
}

/// Whether a `break` or `continue` in `list` leaves it: an unlabelled one outside every loop
/// nested in `list`, or one naming a label `list` does not declare. Jumps in a `defer` or
/// `animate` body stay in it (#532). Syntactic: a dead jump counts.
pub fn jumps_out(list: &[V2Stmt]) -> bool {
    fn walk(list: &[V2Stmt], loops: usize, labels: &mut Vec<String>) -> bool {
        list.iter().any(|s| match s {
            V2Stmt::Break { label, .. } | V2Stmt::Continue { label, .. } => match label {
                None => loops == 0,
                Some(l) => !labels.contains(l),
            },
            V2Stmt::Defer { .. } => false,
            V2Stmt::Expr { expr, .. } | V2Stmt::Let { init: expr, .. }
                if !crate::v2::specialize::closure_bodies(expr).is_empty() =>
            {
                false
            }
            _ => {
                let (is_loop, label) = match s {
                    V2Stmt::While { label, .. } | V2Stmt::ForEach { label, .. } => {
                        (true, label.as_deref())
                    }
                    V2Stmt::Block { label, .. } => (false, Some(label.as_str())),
                    _ => (false, None),
                };
                if let Some(l) = label {
                    labels.push(l.to_owned());
                }
                // A loop's own jumps stay in it; a `for` loop's `else` block is in its
                // list too, and #532 refuses any jump there.
                let inner = loops + usize::from(is_loop);
                let out = nested_lists(s).into_iter().any(|b| walk(b, inner, labels));
                if label.is_some() {
                    labels.pop();
                }
                out
            }
        })
    }
    walk(list, 0, &mut Vec::new())
}
