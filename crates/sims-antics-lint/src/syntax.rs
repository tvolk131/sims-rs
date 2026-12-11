//! Source-text helpers: groups, arguments, bcon path reads, guard jumps, logic leaves and `if` chain ends.

use super::*;

/// Where an expression's text starts (a call's, field's or index's span is its `(`, `.` or `[`).
pub(super) fn expr_start(e: &V2Expr) -> Span {
    match e {
        V2Expr::Field { base, .. } | V2Expr::Index { base, .. } => expr_start(base),
        V2Expr::Call { callee, .. } => expr_start(callee),
        V2Expr::MethodCall { receiver, .. } => expr_start(receiver),
        V2Expr::Try { inner, .. }
        | V2Expr::Unary {
            op: V2UnaryOp::AsI16,
            inner,
            ..
        } => expr_start(inner),
        V2Expr::Binary { lhs, .. } => expr_start(lhs),
        other => other.span(),
    }
}

/// One past the bracket closing the group that opens at `open`, or `None` when the group
/// holds a comment (a rewrite would drop it) or does not close.
pub(super) fn group_end(src: &str, open: usize) -> Option<usize> {
    let b = src.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += usize::from(b[i] == b'\\') + 1;
                }
            }
            b'/' if matches!(b.get(i + 1), Some(b'/' | b'*')) => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

/// The trimmed top-level comma-separated parts of `src[from..to]` (a call's arguments).
pub(super) fn split_args(src: &str, from: usize, to: usize) -> Option<Vec<&str>> {
    let b = src.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = from;
    let mut i = from;
    while i < to {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.checked_sub(1)?,
            b'"' => {
                i += 1;
                while i < to && b[i] != b'"' {
                    i += usize::from(b[i] == b'\\') + 1;
                }
            }
            b',' if depth == 0 => {
                parts.push(src.get(start..i)?.trim());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let last = src.get(start..to)?.trim();
    if !last.is_empty() {
        parts.push(last);
    }
    Some(parts)
}

/// `at` past any whitespace in `src`.
pub(super) fn skip_ws(src: &str, at: usize) -> usize {
    src.get(at..)
        .map_or(at, |rest| at + rest.len() - rest.trim_start().len())
}

/// Whether some `else` in `toks` names something (`let else = 0;`) instead of being the
/// keyword, which is always followed by `{` or `if`. `collapsible_else_if` is off in such a
/// file: the collapse moves the inner chain's end next to whatever follows the block, and a
/// statement `else = 3;` there would be read as the chain's `else`.
pub(super) fn else_named(toks: &[sims_antics::v2::lexer::Token]) -> bool {
    toks.windows(2).any(|w| {
        is_kw(Some(&w[0]), "else") && w[1].kind != TokenKind::LBrace && !is_kw(Some(&w[1]), "if")
    })
}

/// The enum and bitflags types `members` declare.
pub(super) fn member_type_names(members: &[ObjectMember]) -> BTreeSet<String> {
    members
        .iter()
        .filter_map(|m| match m {
            ObjectMember::Bitflags(b) => Some(b.name.clone()),
            ObjectMember::Enum(e) => Some(e.name.clone()),
            _ => None,
        })
        .collect()
}

/// An object or template body: its token ranges (a v3.0 object's `struct` and each `impl`
/// of its type; a trait's block), its key, and the types in scope in it.
type BodyRanges = (Vec<(usize, usize)>, String, BTreeSet<String>);

/// The two-segment paths `A::b` in a file that may read BCON entry `b` of a table named
/// `A`, as `(body, A, b)`. `body` is `object:<file>:Name` or `template:Name` (a BCON table
/// is in scope only in its object, and its template's body), or `module` for a path outside
/// any body: a module-level helper is inlined into whatever object calls it.
/// Lowering gives the path to an enum or bitflags type `A` in scope first. Not counted:
/// - a segment of a longer path (`m::A::b`);
/// - a called path (`globals::f()`, `((globals::f))()`);
/// - a path whose `A` names such a type: one the file's module sees (its own items,
///   imports, globs and aliases, from the resolver; not a type only the prelude binds, which
///   gives way to a BCON table), `Height` or `Placement`, or one the body
///   declares or (for an object) its `from` template declares. An object's own types also
///   win in its template's body; the BCON check applies that, since templates are shared.
///   When the module does not resolve, every name the file imports is taken for a type.
///
/// Raw blocks are one token: `.air` reads are counted from their text instead.
pub(super) fn bcon_path_reads(
    input: &LintInput,
    file: &V2File,
    tokens: &[sims_antics::v2::lexer::Token],
) -> BTreeSet<(String, String, String)> {
    let kind = |k: usize| tokens.get(k).map(|t| &t.kind);
    // Candidate paths first: most files have none, and they need no resolving.
    let mut candidates = Vec::new();
    for i in 2..tokens.len() {
        let (TokenKind::Ident(table), Some(TokenKind::ColonColon), Some(TokenKind::Ident(entry))) =
            (&tokens[i - 2].kind, kind(i - 1), kind(i))
        else {
            continue;
        };
        let longer = (i >= 3 && kind(i - 3) == Some(&TokenKind::ColonColon))
            || kind(i + 1) == Some(&TokenKind::ColonColon);
        // `(( A::b ))(..)` calls it too.
        let mut groups = 0;
        while i >= 3 + groups
            && kind(i - 3 - groups) == Some(&TokenKind::LParen)
            && kind(i + 1 + groups) == Some(&TokenKind::RParen)
        {
            groups += 1;
        }
        let called = kind(i + 1 + groups) == Some(&TokenKind::LParen);
        if !longer && !called {
            candidates.push((i, table, entry));
        }
    }
    if candidates.is_empty() {
        return BTreeSet::new();
    }
    let resolved = match (&input.path, &input.pack_dir) {
        (Some(path), Some(pack)) => sims_antics::v2::resolve_v2_file(path, Some(pack)),
        _ => sims_antics::v2::resolve_v2_source(
            &input.name,
            &input.source,
            &sims_antics::v2::PackResolverConfig::default(),
        ),
    }
    .ok();
    let mut types = BTreeSet::new();
    for item in &file.items {
        match item {
            V2Item::Bitflags(b) => {
                types.insert(b.name.clone());
            }
            V2Item::Enum(e) => {
                types.insert(e.name.clone());
            }
            _ => {}
        }
    }
    match &resolved {
        Some(m) => {
            // A type only the prelude binds gives way to a BCON table of its name.
            let prelude = m.module_scopes.get(&m.module_id).map(|s| &s.prelude_types);
            let bound = |n: &&String| prelude.is_none_or(|p| !p.contains(*n));
            types.extend(m.enums.keys().filter(bound).cloned());
            types.extend(m.bitflags.keys().filter(bound).cloned());
        }
        None => {
            for u in &file.uses {
                for item in &u.items {
                    if item.name != "*" {
                        types.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
                    }
                }
            }
        }
    }
    let template_members = |name: &str| -> Option<&[ObjectMember]> {
        file.items
            .iter()
            .find_map(|i| match i {
                V2Item::Template(t) if t.name == name => Some(t.members.as_slice()),
                _ => None,
            })
            .or_else(|| {
                resolved
                    .as_ref()
                    .and_then(|m| m.templates.get(name))
                    .map(|(_, t)| t.members.as_slice())
            })
    };
    // Each object or template body's token ranges (a v3.0 object's `struct` and each `impl`
    // of its type; a trait's block), its key, and the types in scope in it.
    let mut bodies: Vec<BodyRanges> = Vec::new();
    for item in &file.items {
        let (span, key, members, from, ty) = match item {
            V2Item::Object(o) => (
                o.span,
                format!("object:{}:{}", input.name, o.name),
                &o.members,
                o.from_template.as_ref().map(|(t, _)| t),
                o.type_name.clone(),
            ),
            V2Item::Template(t) => (
                t.span,
                format!("template:{}", t.name),
                &t.members,
                None,
                None,
            ),
            _ => continue,
        };
        let ranges = match ty {
            Some(ty) => type_blocks(tokens, &ty),
            None => {
                let at = (span.line, span.column);
                tokens
                    .iter()
                    .position(|t| (t.span.line, t.span.column) >= at)
                    .and_then(|k| {
                        tokens[k..]
                            .iter()
                            .position(|t| t.kind == TokenKind::LBrace)
                            .map(|o| k + o)
                    })
                    .map(|open| vec![(open, block_end(tokens, open))])
                    .unwrap_or_default()
            }
        };
        if ranges.is_empty() {
            continue;
        }
        let mut own = member_type_names(members);
        if let Some(members) = from.and_then(|t| template_members(t)) {
            own.extend(member_type_names(members));
        }
        bodies.push((ranges, key, own));
    }
    let mut out = BTreeSet::new();
    for (i, table, entry) in candidates {
        // Outside any body (a module-level helper, inlined into whatever object calls it):
        // it counts for every object.
        let (key, own) = match bodies
            .iter()
            .find(|(ranges, ..)| ranges.iter().any(|(s, e)| (*s..*e).contains(&i)))
        {
            Some((_, key, own)) => (key.clone(), Some(own)),
            None => ("module".to_owned(), None),
        };
        let typed = types.contains(table)
            || sims_antics::v2::ast::is_std_prelude_type_name(table)
            || own.is_some_and(|own| own.contains(table));
        if !typed {
            out.insert((key, table.clone(), entry.clone()));
        }
    }
    out
}

/// The index of the brace closing the one at `open` (the end of the tokens when unbalanced).
fn block_end(tokens: &[sims_antics::v2::lexer::Token], open: usize) -> usize {
    let mut depth = 0usize;
    for (k, t) in tokens.iter().enumerate().skip(open) {
        match t.kind {
            TokenKind::LBrace => depth += 1,
            TokenKind::RBrace => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

/// The `(open, close)` brace ranges of the top-level blocks of the type `ty`: its
/// `struct ty { .. }` and each `impl ty { .. }` / `impl Trait for ty { .. }`.
fn type_blocks(tokens: &[sims_antics::v2::lexer::Token], ty: &str) -> Vec<(usize, usize)> {
    let named = |t: Option<&sims_antics::v2::lexer::Token>| matches!(t.map(|t| &t.kind), Some(TokenKind::Ident(n)) if n == ty);
    let mut out = Vec::new();
    let mut depth = 0usize;
    for k in 0..tokens.len() {
        match tokens[k].kind {
            TokenKind::LBrace => depth += 1,
            TokenKind::RBrace => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth != 0 || !(is_kw(tokens.get(k), "struct") || is_kw(tokens.get(k), "impl")) {
            continue;
        }
        // The header up to its `{` (a `;` ends an item with no body).
        let Some(open) = tokens[k..]
            .iter()
            .position(|t| matches!(t.kind, TokenKind::LBrace | TokenKind::Semicolon))
            .map(|o| k + o)
            .filter(|&o| tokens[o].kind == TokenKind::LBrace)
        else {
            continue;
        };
        let target = if is_kw(tokens.get(k), "struct") {
            named(tokens.get(k + 1))
        } else {
            // `impl ty` or `impl Trait for ty`.
            let header = &tokens[k + 1..open];
            let after_for = header
                .iter()
                .position(|t| matches!(&t.kind, TokenKind::Ident(f) if f == "for"))
                .map_or(0, |f| f + 1);
            named(header.get(after_for))
        };
        if target {
            out.push((open, block_end(tokens, open)));
        }
    }
    out
}

/// Whether `t` is the keyword (identifier token) `kw`.
pub(super) fn is_kw(t: Option<&sims_antics::v2::lexer::Token>, kw: &str) -> bool {
    matches!(t.map(|t| &t.kind), Some(TokenKind::Ident(k)) if k == kw)
}

/// Byte offsets `(if_start, cond_start, body_open, body_close)` of a plain `if` statement.
pub(super) type IfBounds = (usize, usize, usize, usize);

#[derive(Clone, PartialEq, Eq)]
pub(super) enum GuardJump<'a> {
    ReturnBool(bool),
    ReturnVoid,
    Break(Option<&'a str>),
    Continue(Option<&'a str>),
}

impl GuardJump<'_> {
    pub(super) fn display(&self) -> String {
        match self {
            Self::ReturnBool(true) => "return true;".to_owned(),
            Self::ReturnBool(false) => "return false;".to_owned(),
            Self::ReturnVoid => "return;".to_owned(),
            Self::Break(None) => "break;".to_owned(),
            Self::Break(Some(l)) => format!("break '{l};"),
            Self::Continue(None) => "continue;".to_owned(),
            Self::Continue(Some(l)) => format!("continue '{l};"),
        }
    }
}

pub(super) fn guard_jump(s: &V2Stmt) -> Option<GuardJump<'_>> {
    match s {
        V2Stmt::Return {
            value: Some(V2Expr::Bool(_, b)),
            ..
        } => Some(GuardJump::ReturnBool(*b)),
        V2Stmt::Return { value: None, .. } => Some(GuardJump::ReturnVoid),
        V2Stmt::Break { label, .. } => Some(GuardJump::Break(label.as_deref())),
        V2Stmt::Continue { label, .. } => Some(GuardJump::Continue(label.as_deref())),
        _ => None,
    }
}

/// Whether `e` flattens cleanly into a homogeneous `op` (`&&` or `||`) chain of simple leaves
/// (no mixed `&&`/`||`, no negated compound logic, no block/if/match expressions).
pub(super) fn is_flat_logic_cond(e: &V2Expr, op: V2BinOp) -> bool {
    match e {
        V2Expr::Binary {
            lhs, op: b, rhs, ..
        } if *b == op => is_flat_logic_cond(lhs, op) && is_flat_logic_cond(rhs, op),
        _ => is_simple_logic_leaf(e),
    }
}

pub(super) fn is_simple_logic_leaf(e: &V2Expr) -> bool {
    match e {
        V2Expr::Binary {
            op: V2BinOp::And | V2BinOp::Or,
            ..
        } => false,
        V2Expr::If { .. }
        | V2Expr::Match { .. }
        | V2Expr::Block { .. }
        | V2Expr::Closure { .. } => false,
        V2Expr::MethodCall { method, .. }
            if matches!(
                method.as_str(),
                "run_functional" | "run_functional_with_icon"
            ) =>
        {
            false
        }
        V2Expr::Unary { inner, .. } | V2Expr::Unsafe { inner, .. } => is_simple_logic_leaf(inner),
        V2Expr::Binary { lhs, rhs, .. } => is_simple_logic_leaf(lhs) && is_simple_logic_leaf(rhs),
        _ => true,
    }
}

/// The index of the `closer` matching the `opener` at `toks[open]`, or `None` when the
/// tokens end (or reach `Eof`) first.
pub(super) fn group_close(
    toks: &[sims_antics::v2::lexer::Token],
    open: usize,
    opener: &TokenKind,
    closer: &TokenKind,
) -> Option<usize> {
    let mut depth = 0i32;
    for (k, t) in toks.iter().enumerate().skip(open) {
        if t.kind == *opener {
            depth += 1;
        } else if t.kind == *closer {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        } else if t.kind == TokenKind::Eof {
            return None;
        }
    }
    None
}

/// The token index of the `{` opening the block of the statement whose first token is
/// `at`: the first `{` outside parentheses and brackets, or `None` at a `;` / `}` first.
pub(super) fn head_brace(toks: &[sims_antics::v2::lexer::Token], at: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, t) in toks.iter().enumerate().skip(at + 1) {
        match t.kind {
            TokenKind::LParen | TokenKind::LBracket => depth += 1,
            TokenKind::RParen | TokenKind::RBracket => depth -= 1,
            TokenKind::LBrace if depth == 0 => return Some(k),
            TokenKind::Eof => return None,
            TokenKind::Semicolon | TokenKind::RBrace if depth <= 0 => return None,
            _ => {}
        }
    }
    None
}

/// The index of the `}` that ends the `if` at `toks[at]` with its `else if` / `else`
/// chain, or `None` when the tokens are not plainly such a chain: a condition holding
/// braces or an `if` / `match` (whose braces would be misread), or an unclosed group.
pub(super) fn if_chain_end(toks: &[sims_antics::v2::lexer::Token], mut at: usize) -> Option<usize> {
    let group = |open: usize| group_close(toks, open, &TokenKind::LBrace, &TokenKind::RBrace);
    loop {
        // The condition: up to the first `{` outside brackets.
        let mut depth = 0usize;
        let mut open = at + 1;
        loop {
            match &toks.get(open)?.kind {
                TokenKind::LParen | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBracket => depth = depth.checked_sub(1)?,
                TokenKind::LBrace if depth == 0 => break,
                TokenKind::LBrace | TokenKind::RBrace | TokenKind::Eof => return None,
                TokenKind::Ident(k) if k == "if" || k == "match" => return None,
                _ => {}
            }
            open += 1;
        }
        let end = group(open)?;
        if !is_kw(toks.get(end + 1), "else") {
            return Some(end);
        }
        match toks.get(end + 2)?.kind {
            TokenKind::LBrace => return group(end + 2),
            TokenKind::Ident(ref k) if k == "if" => at = end + 2,
            _ => return None,
        }
    }
}

/// The `//` and `/* */` comments of `text` outside its strings, in order, each without the
/// spaces that end its line (a block comment runs to the `*/` closing it, nested ones
/// included, as the lexer reads it).
pub(super) fn comments(text: &str) -> Vec<&str> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += usize::from(b[i] == b'\\') + 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let end = text[i..].find('\n').map_or(b.len(), |n| i + n);
                out.push(text[i..end].trim_end());
                i = end;
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                // Block comments nest, as the lexer reads them.
                let (start, mut depth) = (i, 0usize);
                while i < b.len() {
                    if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                        depth += 1;
                        i += 2;
                    } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
                out.push(&text[start..i.min(b.len())]);
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// Whether `text` holds a `//` or `/*` comment outside its strings.
pub(super) fn has_comment(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += usize::from(b[i] == b'\\') + 1;
                }
            }
            b'/' if matches!(b.get(i + 1), Some(b'/' | b'*')) => return true,
            _ => {}
        }
        i += 1;
    }
    false
}
