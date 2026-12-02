//! Item names, bcon names, GUID scopes, `.air` constants and raw const bindings.

use super::*;

/// The names v2 code refers to a BCON table labelled `label` by.
/// The name a top-level item declares in its module (an object's is a display name).
pub(super) fn item_name(item: &V2Item) -> Option<&str> {
    match item {
        V2Item::Const(c) => Some(&c.name),
        V2Item::Fn(f) => Some(&f.name),
        V2Item::Template(t) => Some(&t.name),
        V2Item::Enum(e) => Some(&e.name),
        V2Item::Bitflags(b) => Some(&b.name),
        V2Item::ExternMod(m) => Some(&m.name),
        V2Item::ExternBcon(b) => Some(&b.name),
        V2Item::Object(_) => None,
    }
}

pub(super) fn bcon_names(ident: &str) -> Vec<String> {
    let mut names = vec![
        ident.to_owned(),
        crate::v2::ast::object_type_ident(ident),
        crate::v2::parser::snake_case_ident(ident),
    ];
    names.sort();
    names.dedup();
    names
}

/// The constants a body of object `o` (or a module body, for `None`) sees by name, with their
/// values: the file's, then its template's, then its own, each hiding the ones before. The
/// constants of a template another file declares are unknown here; one may hide a file
/// constant with another value, and then the finding's build (always checked, see
/// [`FileLinter::guid_const`]) builds other bytes and drops it.
pub(super) fn guid_scope(file: &V2File, o: Option<&ObjectDecl>) -> BTreeMap<String, i64> {
    let consts = |members: &[ObjectMember], out: &mut BTreeMap<String, i64>| {
        for m in members {
            if let ObjectMember::Const(c) = m {
                out.insert(c.name.clone(), c.value);
            }
        }
    };
    let mut out = BTreeMap::new();
    for item in &file.items {
        if let V2Item::Const(c) = item {
            out.insert(c.name.clone(), c.value);
        }
    }
    let Some(o) = o else {
        return out;
    };
    if let Some((t, _)) = &o.from_template
        && let Some(template) = file.items.iter().find_map(|i| match i {
            V2Item::Template(d) if d.name == *t => Some(d),
            _ => None,
        })
    {
        consts(&template.members, &mut out);
    }
    consts(&o.members, &mut out);
    out
}

/// The constants a `raw` block in an item with `members` may name: the file's and the
/// members' `const`s, and the BCON entries (`TABLE.entry`) of the members' tables and of
/// the file's and members' `extern bcon`s.
pub(super) fn air_consts(file: &V2File, members: &[ObjectMember]) -> BTreeMap<String, String> {
    let value = |v: i64| {
        if i16::try_from(v).is_ok() {
            v.to_string()
        } else {
            format!("{v:#010x}")
        }
    };
    let extern_bcon = |b: &crate::v2::ast::ExternBconDecl, out: &mut BTreeMap<String, String>| {
        for e in &b.entries {
            out.insert(
                format!("{}.{}", b.name, e.name),
                format!("bcon[{}]", e.address),
            );
        }
    };
    let mut out = BTreeMap::new();
    for item in &file.items {
        match item {
            V2Item::Const(c) => {
                out.insert(c.name.clone(), value(c.value));
            }
            V2Item::ExternBcon(b) => extern_bcon(b, &mut out),
            _ => {}
        }
    }
    for m in members {
        match m {
            ObjectMember::Const(c) => {
                out.insert(c.name.clone(), value(c.value));
            }
            ObjectMember::Bcon(b) => {
                // Lowering names the table both ways and passes `bcon[(table << 7) | entry]`.
                let Some(table) = b.id.checked_sub(4096) else {
                    continue;
                };
                for (i, (_, entry, _)) in b.entries.iter().enumerate() {
                    let at = (u32::from(table) << 7) | i as u32;
                    for name in bcon_names(&b.name) {
                        out.insert(format!("{name}.{entry}"), format!("bcon[{at}]"));
                    }
                }
            }
            ObjectMember::ExternBcon(b) => extern_bcon(b, &mut out),
            _ => {}
        }
    }
    out
}

/// A `const` in the token stream that binds names.
pub(super) struct ConstBinding {
    /// The `const` keyword.
    pub(super) at: Span,
    /// Each bound name's token index, and the name.
    pub(super) names: Vec<(usize, String)>,
    /// A `const n: T` parameter, not a `const NAME = ..;` / `const (A, B) = ..;`
    /// declaration or binding.
    pub(super) param: bool,
    /// An arm of its selector returns, breaks or continues: the binding is control flow.
    pub(super) diverges: bool,
    /// Its selector calls something, which may have effects of its own.
    pub(super) calls: bool,
}

/// Whether the selector after the `=` at token `eq` (up to its `;`) holds a `return`,
/// `break` or `continue`.
fn selector_diverges(tokens: &[crate::v2::lexer::Token], eq: usize) -> bool {
    selector_words(tokens, eq, false, |w, _| {
        matches!(w, "return" | "break" | "continue")
    })
}

/// Whether the selector after the `=` at token `eq` (up to its `;`) calls a function or
/// method.
fn selector_calls(tokens: &[crate::v2::lexer::Token], eq: usize) -> bool {
    selector_words(tokens, eq, true, |_, next| next == Some(&TokenKind::LParen))
}

/// Whether a word of the selector after the `=` at token `eq` (a field, method or entry
/// after a `.` only with `members`) satisfies `pred(word, next token)`.
fn selector_words(
    tokens: &[crate::v2::lexer::Token],
    eq: usize,
    members: bool,
    pred: impl Fn(&str, Option<&TokenKind>) -> bool,
) -> bool {
    let mut depth = 0i32;
    for i in eq + 1..tokens.len() {
        match &tokens[i].kind {
            TokenKind::LBrace | TokenKind::LParen | TokenKind::LBracket => depth += 1,
            TokenKind::RBrace | TokenKind::RParen | TokenKind::RBracket => depth -= 1,
            TokenKind::Semicolon if depth <= 0 => return false,
            TokenKind::Ident(w)
                if (members || tokens[i - 1].kind != TokenKind::Dot)
                    && pred(w, tokens.get(i + 1).map(|t| &t.kind)) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// The names of the block `const` bindings (their value an `if` / `match` selector) and
/// `const` parameters in `tokens`; a file or object `const` takes a plain value.
pub(super) fn block_const_names(tokens: &[crate::v2::lexer::Token]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for b in const_bindings(tokens) {
        let Some(&(last, _)) = b.names.last() else {
            continue;
        };
        let selector = tokens[last..]
            .iter()
            .position(|t| matches!(t.kind, TokenKind::Assign))
            .and_then(|k| tokens.get(last + k + 1))
            .is_some_and(|t| matches!(&t.kind, TokenKind::Ident(w) if w == "if" || w == "match"));
        if b.param || selector {
            out.extend(b.names.into_iter().map(|(_, n)| n));
        }
    }
    out
}

/// Every `const` declaration, block binding and `const` parameter in `tokens`.
pub(super) fn const_bindings(tokens: &[crate::v2::lexer::Token]) -> Vec<ConstBinding> {
    let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        // Skip `mod Name { ... }` blocks (`#[bcon(...)] mod` and `[#[bcon]] extern mod`):
        // their `const` items are BCON table entries, not block constants or `const` parameters.
        if matches!(&tokens[i].kind, TokenKind::Ident(k) if k == "mod")
            && matches!(kind(i + 1), Some(TokenKind::Ident(_)))
            && matches!(kind(i + 2), Some(TokenKind::LBrace))
        {
            let mut depth = 1usize;
            i += 3;
            while i < tokens.len() && depth > 0 {
                match tokens[i].kind {
                    TokenKind::LBrace => depth += 1,
                    TokenKind::RBrace => depth -= 1,
                    _ => {}
                }
                i += 1;
            }
            continue;
        }
        let t = &tokens[i];
        if !matches!(&t.kind, TokenKind::Ident(k) if k == "const") {
            i += 1;
            continue;
        }
        match kind(i + 1) {
            Some(TokenKind::Ident(name)) => {
                let param = matches!(kind(i + 2), Some(TokenKind::Colon))
                    && i > 0
                    && matches!(kind(i - 1), Some(TokenKind::LParen | TokenKind::Comma));
                let is_strings_const = matches!(kind(i + 2), Some(TokenKind::Assign))
                    && matches!(kind(i + 3), Some(TokenKind::Amp));
                if param || (matches!(kind(i + 2), Some(TokenKind::Assign)) && !is_strings_const) {
                    out.push(ConstBinding {
                        at: t.span,
                        names: vec![(i + 1, name.clone())],
                        param,
                        diverges: !param && selector_diverges(tokens, i + 2),
                        calls: !param && selector_calls(tokens, i + 2),
                    });
                }
            }
            Some(TokenKind::LParen) => {
                let mut names = Vec::new();
                let mut j = i + 2;
                loop {
                    match kind(j) {
                        Some(TokenKind::Ident(n)) => names.push((j, n.clone())),
                        Some(TokenKind::Comma) => {}
                        _ => break,
                    }
                    j += 1;
                }
                if matches!(kind(j), Some(TokenKind::RParen))
                    && matches!(kind(j + 1), Some(TokenKind::Assign))
                {
                    out.push(ConstBinding {
                        at: t.span,
                        names,
                        param: false,
                        diverges: selector_diverges(tokens, j + 1),
                        calls: selector_calls(tokens, j + 1),
                    });
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// Whether two `extern` functions call the same tree the same way: one ID, the same
/// parameter types and slots, the same return ABI and the same frame width (names aside).
/// The width counts: a declaration whose `#[frame(args = N | unknown)]` is wider than four
/// (or unknown) vetoes the tree's narrow frame for the whole object, so a call to it keeps
/// the tree's layout, and dropping that declaration would change the bytes.
pub(super) fn same_abi(a: &ExternFnDecl, b: &ExternFnDecl) -> bool {
    a.id == b.id
        && a.frame_args() == b.frame_args()
        && a.ret == b.ret
        && a.params.len() == b.params.len()
        && a.params
            .iter()
            .zip(&b.params)
            .all(|(p, q)| p.ty == q.ty && p.slot == q.slot)
}
