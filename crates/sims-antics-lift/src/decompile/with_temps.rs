//! v3.2 Wave 6G-2: the lift writes no `f(.., temps)` and no `f(.., temps(..))`.
//!
//! The decompiler and the zero-temp passes still pass the temps through as `temps` between
//! passes (the form every one of them reads). The typed passes ([`super::typed_temps`]) name
//! what they can. Each pass-through left is then written, as the last step before the final
//! build, with the explicit `call_with_temps!(<call>)` (v3.2 Wave 6G-1):
//!
//! - `f(c, temps)` is `unsafe { call_with_temps!(f(c)) }` (no `unsafe { }` inside one);
//! - an expression statement is one block, `unsafe { call_with_temps!(f(c))?; }`;
//! - `f(c, temps(v0, .., vn))` stores the words first, as `temps(..)` desugars: the statement
//!   holding the call is preceded by `unsafe { temp[0] = v0; .. }`, a word that is its own
//!   register (`temp[i]`, or the `#[temp(i)]` binding at place `i`) storing nothing. An
//!   `else if` statement takes the stores inside its `else { }`.
//!
//! Each call is one group, and the decompiler keeps a group only where the object builds
//! the same bytes (it builds the very nodes `f(temps)` and `temps(..)` build).
//!
//! A word staged into the temp of a `#[temp(k)]` binding in scope is stored by name
//! (`roll = v;`): a `mut` binding's register may not be named by number. A `#[temp(k)]`
//! parameter takes no store by name (one makes it a local copy, which builds other bytes).
//! A call no by-name spelling keeps is tried once more storing every word by number
//! (`temp[k] = v;`, which the compiler takes beside a binding that is not `mut`), so a
//! by-name store that builds other bytes does not strand the call.

use super::*;
use sims_antics::v2::lexer::{Token, TokenKind as K, tokenize};

/// Token structure: each delimiter's partner and each token's innermost open delimiter.
pub(super) struct Tree {
    pub(super) pair: BTreeMap<usize, usize>,
    /// The open `(`, `[`, `#[` or `{` directly enclosing each token (a closing delimiter is
    /// at its opener's level).
    pub(super) encl: Vec<Option<usize>>,
}

impl Tree {
    fn build(tokens: &[Token]) -> Option<Self> {
        let mut pair = BTreeMap::new();
        let mut encl = Vec::with_capacity(tokens.len());
        let mut stack: Vec<usize> = Vec::new();
        for (i, t) in tokens.iter().enumerate() {
            match t.kind {
                K::LBrace | K::LParen | K::LBracket | K::HashBracket => {
                    encl.push(stack.last().copied());
                    stack.push(i);
                }
                K::RBrace | K::RParen | K::RBracket => {
                    let open = stack.pop()?;
                    pair.insert(open, i);
                    pair.insert(i, open);
                    encl.push(stack.last().copied());
                }
                _ => encl.push(stack.last().copied()),
            }
        }
        stack.is_empty().then_some(Self { pair, encl })
    }
}

/// The source of one file, tokenized, for the rewrites.
pub(super) struct Src<'a> {
    pub(super) text: &'a str,
    pub(super) tokens: Vec<Token>,
    offsets: TokenOffsets<'a>,
    pub(super) tree: Tree,
}

impl<'a> Src<'a> {
    pub(super) fn new(text: &'a str) -> Option<Self> {
        let tokens = tokenize(text).ok()?;
        let tree = Tree::build(&tokens)?;
        Some(Self {
            text,
            tokens,
            offsets: TokenOffsets::new(text),
            tree,
        })
    }

    pub(super) fn kind(&self, k: usize) -> Option<&K> {
        self.tokens.get(k).map(|t| &t.kind)
    }

    pub(super) fn ident(&self, k: usize, w: &str) -> bool {
        matches!(self.kind(k), Some(K::Ident(s)) if s == w)
    }

    pub(super) fn start(&self, k: usize) -> Option<usize> {
        self.offsets.of(self.tokens.get(k)?)
    }

    /// The byte past token `k`: a delimiter, `;`, `?` or a word.
    pub(super) fn end(&self, k: usize) -> Option<usize> {
        let t = self.tokens.get(k)?;
        match &t.kind {
            K::Question | K::RBrace | K::Comma => Some(self.offsets.of(t)? + 1),
            K::Int(_) => {
                let at = self.offsets.of(t)?;
                let len = self.text[at..]
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count();
                Some(at + len)
            }
            _ => token_end(&self.offsets, t),
        }
    }

    /// The source text of tokens `a..=b`.
    pub(super) fn slice(&self, a: usize, b: usize) -> Option<&'a str> {
        self.text.get(self.start(a)?..self.end(b)?)
    }

    /// Whether `{` at `k` opens an `unsafe { }` block or expression.
    pub(super) fn is_unsafe_brace(&self, k: usize) -> bool {
        self.kind(k) == Some(&K::LBrace) && k > 0 && self.ident(k - 1, "unsafe")
    }

    /// Whether `{` at `k` (an `unsafe {`) is an expression, not a statement block: the
    /// `unsafe` follows an operator, `(`, `=` or a keyword, not a statement's end, or its
    /// `}` takes a `?` (`unsafe { f() }?;`, an expression statement).
    pub(super) fn is_unsafe_expr(&self, k: usize) -> bool {
        self.is_unsafe_brace(k)
            && (!matches!(
                k.checked_sub(2).and_then(|p| self.kind(p)),
                Some(K::Semicolon | K::LBrace | K::RBrace | K::RawBlock(_)) | None
            ) || self
                .tree
                .pair
                .get(&k)
                .is_some_and(|&c| self.kind(c + 1) == Some(&K::Question)))
    }

    /// Whether token `k` sits inside an `unsafe { }` block or expression.
    pub(super) fn in_unsafe(&self, k: usize) -> bool {
        let mut at = self.tree.encl.get(k).copied().flatten();
        while let Some(o) = at {
            if self.is_unsafe_brace(o) {
                return true;
            }
            at = self.tree.encl[o];
        }
        false
    }

    /// The statement block (`{`) holding the expression at token `k`: the innermost `{` up
    /// from it that is not an `unsafe { }` expression's.
    pub(super) fn block_of(&self, k: usize) -> Option<usize> {
        let mut at = self.tree.encl.get(k).copied().flatten();
        while let Some(o) = at {
            if self.kind(o) == Some(&K::LBrace) && !self.is_unsafe_expr(o) {
                return Some(o);
            }
            at = self.tree.encl[o];
        }
        None
    }

    /// The first token of the statement holding token `k`, in block `b`.
    pub(super) fn stmt_start(&self, b: usize, k: usize) -> usize {
        let mut s = k;
        while s > b + 1 {
            let p = s - 1;
            // An `unsafe { }` expression's braces are inside the statement.
            let expr_brace = |q: usize| {
                let open = if self.kind(q) == Some(&K::RBrace) {
                    self.tree.pair.get(&q).copied()
                } else {
                    Some(q)
                };
                open.is_some_and(|o| self.is_unsafe_expr(o))
            };
            if self.tree.encl[p] == Some(b)
                && matches!(
                    self.kind(p),
                    Some(K::Semicolon | K::RBrace | K::LBrace | K::RawBlock(_))
                )
                && !expr_brace(p)
            {
                break;
            }
            s = p;
        }
        s
    }

    /// The last token of the `if` chain opening at token `k` (its final block's `}`), in
    /// block `b`.
    pub(super) fn if_chain_end(&self, b: usize, k: usize) -> Option<usize> {
        let mut at = k;
        loop {
            // The `if`'s block: the first `{` at the statement's level that does not open an
            // `unsafe { }` expression.
            let open = (at + 1..self.tokens.len()).find(|&j| {
                self.tree.encl[j] == Some(b)
                    && self.kind(j) == Some(&K::LBrace)
                    && !self.is_unsafe_brace(j)
            })?;
            let close = *self.tree.pair.get(&open)?;
            if !self.ident(close + 1, "else") {
                return Some(close);
            }
            if self.ident(close + 2, "if") {
                at = close + 2;
                continue;
            }
            let open = close + 2;
            return (self.kind(open) == Some(&K::LBrace))
                .then(|| self.tree.pair.get(&open).copied())
                .flatten();
        }
    }

    /// The fn (`fn` token) the token `k` is in: the last `fn` before it.
    pub(super) fn fn_of(&self, k: usize) -> Option<usize> {
        (0..k).rev().find(|&j| self.ident(j, "fn"))
    }

    /// Whether token `k` lies inside the delimiter opened at `o`.
    fn within(&self, o: usize, k: usize) -> bool {
        let mut at = self.tree.encl.get(k).copied().flatten();
        while let Some(p) = at {
            if p == o {
                return true;
            }
            at = self.tree.encl[p];
        }
        false
    }

    /// The name a `#[temp(..)]` attribute at `j` binds (past `let` and `mut`), and the temp.
    pub(super) fn temp_attr(&self, j: usize) -> Option<(u8, usize)> {
        if self.kind(j) != Some(&K::HashBracket)
            || !self.ident(j + 1, "temp")
            || self.kind(j + 2) != Some(&K::LParen)
            || self.kind(j + 4) != Some(&K::RParen)
            || self.kind(j + 5) != Some(&K::RBracket)
        {
            return None;
        }
        let Some(K::Int(n)) = self.kind(j + 3) else {
            return None;
        };
        let mut at = j + 6;
        // A `for` binding's scope is its loop's body, which `in_scope` does not model.
        if self.ident(at, "for") {
            return None;
        }
        if self.ident(at, "let") {
            at += 1;
        }
        if self.ident(at, "mut") {
            at += 1;
        }
        matches!(self.kind(at), Some(K::Ident(_))).then_some((u8::try_from(*n).ok()?, at))
    }

    /// Whether the declaration at token `j` (a `let`'s attribute or name, or a parameter) is
    /// in scope at token `k`, in the fn at `f`: a parameter anywhere in its body, a `let`
    /// past its own statement's `;` (its initializer still sees the binding it shadows), in
    /// the blocks it opens on.
    fn in_scope(&self, f: usize, j: usize, k: usize) -> bool {
        match self.tree.encl[j] {
            Some(o)
                if self.kind(o) == Some(&K::LParen)
                    && (f..o).all(|p| self.kind(p) != Some(&K::LBrace)) =>
            {
                true
            }
            Some(o) => {
                self.within(o, k)
                    && (j + 1..k).any(|q| {
                        self.kind(q) == Some(&K::Semicolon) && self.tree.encl[q] == Some(o)
                    })
            }
            None => false,
        }
    }

    /// The `#[temp(n)]` binding in scope at token `k` (a `let` before it or a parameter of
    /// its fn), its name and its declaration's name token: the latest one no later `let`
    /// shadows.
    pub(super) fn binding_at(&self, k: usize, n: u8) -> Option<(&'a str, usize)> {
        let f = self.fn_of(k)?;
        let mut best: Option<(usize, usize)> = None;
        for j in f..k {
            if let Some((t, at)) = self.temp_attr(j)
                && t == n
                && self.in_scope(f, j, k)
            {
                best = Some((j, at));
            }
        }
        let (_, at) = best?;
        let K::Ident(name) = self.kind(at)? else {
            return None;
        };
        // A later binding of the name, or of the temp, in scope shadows it.
        let shadowed = (at + 1..k).any(|p| {
            let named = self.ident(p, name)
                && (self.ident(p.wrapping_sub(1), "let")
                    || (self.ident(p.wrapping_sub(1), "mut")
                        && self.ident(p.wrapping_sub(2), "let")));
            (named || self.temp_attr(p).is_some_and(|(t, _)| t == n)) && self.in_scope(f, p, k)
        });
        (!shadowed).then(|| (self.slice(at, at).unwrap_or(""), at))
    }

    /// The arguments of the call whose `(` is `o` and `)` is `c`: each one's first and last
    /// token.
    pub(super) fn args(&self, o: usize, c: usize) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut first = o + 1;
        let mut j = o + 1;
        while j < c {
            if self.kind(j) == Some(&K::Comma) {
                if j > first {
                    out.push((first, j - 1));
                }
                first = j + 1;
            } else if let Some(&close) = self.tree.pair.get(&j)
                && close > j
            {
                j = close;
            }
            j += 1;
        }
        if c > first {
            out.push((first, c - 1));
        }
        out
    }
}

/// One pass-through's rewrites, and the byte ranges they touch (for disjointness).
struct Site {
    rewrites: Vec<Rewrite>,
    span: std::ops::Range<usize>,
}

/// Each pass-through call left in `text` (`f(.., temps)`, `f(.., temps(..))`) written with
/// `call_with_temps!(<call>)`, one group per call (see the module docs). Calls nested in
/// another's arguments are left to the next round (their ranges overlap).
pub(super) fn with_temps_groups(text: &str, by_number: bool) -> Vec<Vec<Rewrite>> {
    let Some(src) = Src::new(text) else {
        return Vec::new();
    };
    let mut sites: Vec<Site> = pass_throughs(&src)
        .iter()
        .filter_map(|p| site(&src, p, by_number))
        .collect();
    // Disjoint sites only: an inner call's first.
    sites.sort_by_key(|s| (s.span.end - s.span.start, s.span.start));
    let mut taken: Vec<std::ops::Range<usize>> = Vec::new();
    let mut out = Vec::new();
    for s in sites {
        if taken
            .iter()
            .any(|r| r.start < s.span.end && s.span.start < r.end)
        {
            continue;
        }
        taken.push(s.span.clone());
        out.push(s.rewrites);
    }
    out
}

/// A pass-through call: `f(c.., temps)` or `f(c.., temps(v0, .., vn))`.
pub(super) struct PassThrough {
    /// The callee's first token (`f`, `self`, `globals`), its `(` and its `)`.
    pub(super) head: usize,
    pub(super) open: usize,
    pub(super) close: usize,
    /// The callee's words: `["self", "f"]`, `["globals", "f"]`, `["f"]`, and whether a `::`
    /// joins them.
    pub(super) path: Vec<String>,
    pub(super) module: bool,
    /// The arguments but `temps`, each one's first and last token.
    pub(super) kept: Vec<(usize, usize)>,
    /// The words `temps(..)` stages (none for a bare `temps`).
    pub(super) staged: Vec<(usize, usize)>,
    /// The token `temps`.
    pub(super) temps: usize,
}

impl PassThrough {
    /// The pass-through whose `temps` is token `i`.
    pub(super) fn at(src: &Src, i: usize) -> Option<Self> {
        let open = src.tree.encl[i]?;
        if src.kind(open) != Some(&K::LParen) {
            return None;
        }
        let close = *src.tree.pair.get(&open)?;
        // The callee: `f`, `self.f`, `obj.f`, `globals::f`.
        let mut head = open.checked_sub(1)?;
        if !matches!(src.kind(head), Some(K::Ident(_))) {
            return None;
        }
        let mut module = false;
        while head >= 2
            && matches!(src.kind(head - 1), Some(K::Dot | K::ColonColon))
            && matches!(src.kind(head - 2), Some(K::Ident(_)))
        {
            module |= src.kind(head - 1) == Some(&K::ColonColon);
            head -= 2;
        }
        if head >= 1 && matches!(src.kind(head - 1), Some(K::Dot | K::ColonColon)) {
            return None;
        }
        let path = (head..open)
            .step_by(2)
            .map(|k| match src.kind(k) {
                Some(K::Ident(w)) => Some(w.clone()),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let args = src.args(open, close);
        let at = args.iter().position(|&(a, _)| a == i)?;
        let staged = if src.kind(i + 1) == Some(&K::LParen) {
            let c = *src.tree.pair.get(&(i + 1))?;
            if args[at].1 != c {
                return None;
            }
            src.args(i + 1, c)
        } else if args[at].1 == i {
            Vec::new()
        } else {
            return None;
        };
        let kept = args
            .iter()
            .enumerate()
            .filter(|&(n, _)| n != at)
            .map(|(_, &r)| r)
            .collect();
        Some(Self {
            head,
            open,
            close,
            path,
            module,
            kept,
            staged,
            temps: i,
        })
    }

    /// The call's text with `args` for its arguments.
    pub(super) fn call_with(&self, src: &Src, args: &[&str]) -> Option<String> {
        Some(format!(
            "{}({})",
            src.text.get(src.start(self.head)?..src.start(self.open)?)?,
            args.join(", ")
        ))
    }

    /// The arguments it keeps (its Sim, contexts and cursor), as written.
    pub(super) fn kept_text<'s>(&self, src: &Src<'s>) -> Option<Vec<&'s str>> {
        self.kept.iter().map(|&(a, b)| src.slice(a, b)).collect()
    }
}

/// Each pass-through token `temps` in `src`.
pub(super) fn pass_throughs(src: &Src) -> Vec<PassThrough> {
    (0..src.tokens.len())
        .filter(|&i| {
            src.ident(i, "temps")
                && matches!(src.kind(i.wrapping_sub(1)), Some(K::LParen | K::Comma))
                && matches!(src.kind(i + 1), Some(K::RParen | K::Comma | K::LParen))
        })
        .filter_map(|i| PassThrough::at(src, i))
        .collect()
}

/// The rewrites for the pass-through `p`. `by_number` stores each word as `temp[k] = v`,
/// even one a `#[temp(k)]` binding in scope holds (the compiler takes that while the binding
/// is not `mut`; the build decides).
fn site(src: &Src, p: &PassThrough, by_number: bool) -> Option<Site> {
    let (head, c, i) = (p.head, p.close, p.temps);
    let wrapped = format!(
        "call_with_temps!({})",
        p.call_with(src, &p.kept_text(src)?)?
    );
    let call_range = src.start(head)?..src.end(c)?;

    // The words `temps(..)` stores, in order: none for a word that is its own register, by
    // name for a temp a `#[temp(k)]` binding in scope holds.
    let mut stores: Vec<(bool, String)> = Vec::new();
    for (n, &(a, b)) in p.staged.iter().enumerate() {
        let value = src.slice(a, b)?;
        let k = u8::try_from(n).ok()?;
        match src.binding_at(i, k) {
            Some((name, _)) if a == b && value == name => {}
            _ if by_number && value.replace(' ', "") == format!("temp[{n}]") => {}
            _ if by_number => stores.push((true, format!("temp[{n}] = {value}; "))),
            // A store into a `#[temp(k)]` parameter makes the parameter a local copy (other
            // bytes), and its temp may not be named by number: no spelling.
            Some((_, decl))
                if src.tree.encl[decl].is_some_and(|o| src.kind(o) == Some(&K::LParen)) =>
            {
                return None;
            }
            // A word read by number keeps the store in `unsafe { }`.
            Some((name, _)) => stores.push((
                ["temp[", "param[", "local["]
                    .iter()
                    .any(|w| value.contains(w)),
                format!("{name} = {value}; "),
            )),
            None if value.replace(' ', "") == format!("temp[{n}]") => {}
            None => stores.push((true, format!("temp[{n}] = {value}; "))),
        }
    }
    let block = src.block_of(i)?;
    let first = src.stmt_start(block, head);
    let stmt_unsafe = src.in_unsafe(first);
    let call_unsafe = src.in_unsafe(i);
    // The stores as statements: each run of raw ones in an `unsafe { }` outside one.
    let render = |stores: &[(bool, String)]| {
        let mut out = String::new();
        for run in stores.chunk_by(|a, b| a.0 == b.0) {
            let body: String = run.iter().map(|(_, s)| s.as_str()).collect();
            if run[0].0 && !stmt_unsafe {
                out.push_str(&format!("unsafe {{ {body}}} "));
            } else {
                out.push_str(&body);
            }
        }
        out
    };
    // An expression statement: the call (under `?`) and its `;`.
    let after = if src.kind(c + 1) == Some(&K::Question) {
        c + 2
    } else {
        c + 1
    };
    if first == head && src.kind(after) == Some(&K::Semicolon) {
        let tail = src.text.get(src.end(c)?..src.end(after)?)?;
        let text = if stmt_unsafe {
            format!("{}{wrapped}{tail}", render(&stores))
        } else {
            // The raw stores after the last named one share the call's block.
            let split = stores
                .iter()
                .rposition(|(raw, _)| !raw)
                .map_or(0, |n| n + 1);
            let inner: String = stores[split..].iter().map(|(_, s)| s.as_str()).collect();
            format!(
                "{}unsafe {{ {inner}{wrapped}{tail} }}",
                render(&stores[..split])
            )
        };
        let range = src.start(first)?..src.end(after)?;
        return Some(Site {
            span: range.clone(),
            rewrites: vec![Rewrite { range, text }],
        });
    }
    let mut rewrites = vec![Rewrite {
        range: call_range.clone(),
        text: if call_unsafe {
            wrapped
        } else {
            format!("unsafe {{ {wrapped} }}")
        },
    }];
    let mut span = call_range;
    let stores = render(&stores);
    if !stores.is_empty() {
        let at = src.start(first)?;
        if src.ident(first, "else") && src.ident(first + 1, "if") {
            // `else if`: the stores go inside an `else { }` holding the rest of the chain.
            let end = src.end(src.if_chain_end(block, first + 1)?)?;
            let iff = src.start(first + 1)?;
            rewrites.push(Rewrite {
                range: iff..iff,
                text: format!("{{ {stores}"),
            });
            rewrites.push(Rewrite {
                range: end..end,
                text: " }".to_owned(),
            });
            span = iff..end;
        } else {
            rewrites.push(Rewrite {
                range: at..at,
                text: stores,
            });
            span = at..span.end;
        }
    }
    Some(Site { rewrites, span })
}

/// Each `#[temp(k)] let` binding no code reads by name any more (a pass-through reads its
/// temp, unnamed) named `_name`: one group a binding. Its writes stay; the name alone changes.
pub(super) fn unread_binding_groups(text: &str) -> Vec<Vec<Rewrite>> {
    let Some(src) = Src::new(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for j in 0..src.tokens.len() {
        let Some((_, at)) = src.temp_attr(j) else {
            continue;
        };
        let Some(K::Ident(name)) = src.kind(at) else {
            continue;
        };
        if name.starts_with('_') || !src.ident(at - 1, "let") && !src.ident(at - 2, "let") {
            continue;
        }
        // The fn's body: its first `{` at the fn's own level.
        let Some(f) = src.fn_of(j) else {
            continue;
        };
        let Some(body) = (f..j)
            .find(|&k| src.kind(k) == Some(&K::LBrace) && src.tree.encl[k] == src.tree.encl[f])
        else {
            continue;
        };
        let Some(&end) = src.tree.pair.get(&body) else {
            continue;
        };
        let uses: Vec<usize> = (f..end)
            .filter(|&k| {
                src.ident(k, name)
                    && !matches!(src.kind(k.wrapping_sub(1)), Some(K::Dot | K::ColonColon))
            })
            .collect();
        let declared = |k: usize| {
            src.ident(k.wrapping_sub(1), "let")
                || (src.ident(k.wrapping_sub(1), "mut") && src.ident(k.wrapping_sub(2), "let"))
                || src.kind(k + 1) == Some(&K::Colon) && k < body
        };
        let written = |k: usize| {
            src.kind(k + 1) == Some(&K::Assign)
                && src
                    .start(k + 1)
                    .is_some_and(|at| !src.text[at..].starts_with(":="))
        };
        // Each use's declaration: the latest one of the name in scope there (the same
        // name may be declared again, in another branch or shadowing this one).
        let decls: Vec<usize> = uses.iter().copied().filter(|&k| declared(k)).collect();
        let mine: Vec<usize> = uses
            .iter()
            .copied()
            .filter(|&k| {
                k == at
                    || !declared(k)
                        && decls
                            .iter()
                            .copied()
                            .filter(|&d| d < k && src.in_scope(f, d, k))
                            .max()
                            == Some(at)
            })
            .collect();
        if !decls.contains(&at) || mine.iter().any(|&k| k != at && !written(k)) {
            continue;
        }
        let group: Option<Vec<Rewrite>> = mine
            .iter()
            .map(|&k| {
                let at = src.start(k)?;
                Some(Rewrite {
                    range: at..at,
                    text: "_".to_owned(),
                })
            })
            .collect();
        out.extend(group);
    }
    out
}

/// The most builds [`Model::with_temps_calls`] spends in a round.
const WITH_TEMPS_BUILDS: usize = 32;

/// The most rounds [`Model::with_temps_calls`] runs (a call nested in another's arguments
/// takes a round of its own).
const WITH_TEMPS_ROUNDS: usize = 4;

impl Model {
    /// The final `text` with each pass-through left written with `call_with_temps!(<call>)`
    /// ([`with_temps_groups`]), kept where the object builds `iff_bytes` (both modes): the
    /// last spelling before the final build, so no pass reads the macro. A store into a
    /// binding takes the `mut` it needs; a binding no code reads by name after is `_name`
    /// ([`unread_binding_groups`]).
    pub(super) fn with_temps_calls(&self, mut text: String, iff_bytes: &[u8]) -> String {
        let mutable = |t: String| polish::with_needed_mut(&t).unwrap_or(t);
        for _ in 0..WITH_TEMPS_ROUNDS {
            let mut changed = false;
            // By name first; what that leaves, by number.
            for by_number in [false, true] {
                if !text.contains("temps") {
                    break;
                }
                let groups = with_temps_groups(&text, by_number);
                if groups.is_empty() {
                    continue;
                }
                self.refresh_incremental_base(&text, iff_bytes);
                let base = text.clone();
                let ok = |g: &[Vec<Rewrite>]| {
                    self.same_bytes(&mutable(apply_groups(&base, g)), iff_bytes)
                };
                let kept = keep_joint(&groups, &ok, WITH_TEMPS_BUILDS);
                if !kept.is_empty() {
                    text = mutable(apply_groups(&base, &kept));
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let groups = unread_binding_groups(&text);
        if !groups.is_empty() {
            self.refresh_incremental_base(&text, iff_bytes);
            let ok = |g: &[Vec<Rewrite>]| self.same_bytes(&apply_groups(&text, g), iff_bytes);
            let kept = keep_joint(&groups, &ok, WITH_TEMPS_BUILDS);
            if !kept.is_empty() {
                text = apply_groups(&text, &kept);
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spell(text: &str) -> String {
        let mut text = text.to_owned();
        for _ in 0..WITH_TEMPS_ROUNDS {
            let groups = with_temps_groups(&text, false);
            if groups.is_empty() {
                break;
            }
            text = apply_groups(&text, &groups);
        }
        text
    }

    #[test]
    fn statements_conditions_and_staged_words() {
        let body = |b: &str| {
            format!("impl A {{\n    fn f(&mut self, sim: &mut Sim) -> bool {{\n{b}\n    }}\n}}\n")
        };
        assert_eq!(
            spell(&body("        self.g(sim, temps);")),
            body("        unsafe { call_with_temps!(self.g(sim)); }")
        );
        assert_eq!(
            spell(&body("        globals::h(temps(3, x))?;")),
            body("        unsafe { temp[0] = 3; temp[1] = x; call_with_temps!(globals::h())?; }")
        );
        assert_eq!(
            spell(&body(
                "        if !self.g(sim, temps, obj) {\n            return false;\n        }"
            )),
            body(
                "        if !unsafe { call_with_temps!(self.g(sim, obj)) } {\n            return false;\n        }"
            )
        );
        assert_eq!(
            spell(&body("        let y = g(me, temps(temp[0], 4));")),
            body("        unsafe { temp[1] = 4; } let y = unsafe { call_with_temps!(g(me)) };")
        );
        assert_eq!(
            spell(&body(
                "        unsafe {\n            temp[1] = 2;\n            g(me, temps);\n        }"
            )),
            body(
                "        unsafe {\n            temp[1] = 2;\n            call_with_temps!(g(me));\n        }"
            )
        );
    }

    #[test]
    fn own_binding_stores_nothing_and_else_if_takes_a_block() {
        let text = "impl A {\n    fn f(&mut self) -> bool {\n        #[temp(0)] let w = 1;\n        if a() {\n            true\n        } else if g(temps(w, 2)) {\n            true\n        } else {\n            false\n        }\n    }\n}\n";
        assert_eq!(
            spell(text),
            "impl A {\n    fn f(&mut self) -> bool {\n        #[temp(0)] let w = 1;\n        if a() {\n            true\n        } else { unsafe { temp[1] = 2; } if unsafe { call_with_temps!(g()) } {\n            true\n        } else {\n            false\n        } }\n    }\n}\n"
        );
    }

    #[test]
    fn raw_code_is_left() {
        let text = "impl A {\n    fn f(&mut self) {\n        raw {\n            call 4096(temps);\n        }\n    }\n}\n";
        assert_eq!(spell(text), text);
    }

    #[test]
    fn a_bound_temp_is_stored_by_name_and_an_unread_binding_is_underscored() {
        let text = "impl A {\n    fn f(&mut self) {\n        #[temp(0)] let mut roll = 1;\n        #[temp(1)] let w = 2;\n        if roll > 0 {\n            g(temps(s, w));\n        }\n    }\n}\n";
        let spelled = spell(text);
        assert_eq!(
            spelled,
            "impl A {\n    fn f(&mut self) {\n        #[temp(0)] let mut roll = 1;\n        #[temp(1)] let w = 2;\n        if roll > 0 {\n            roll = s; unsafe { call_with_temps!(g()); }\n        }\n    }\n}\n"
        );
        assert_eq!(
            apply_groups(&spelled, &unread_binding_groups(&spelled)),
            spelled.replace("let w", "let _w")
        );
        // A name declared in each branch: each binding by its own uses (one read keeps
        // its binding's name, the other's write does not).
        let text = "impl A {\n    fn f(&mut self) {\n        if c() {\n            #[temp(0)] let mut w = 1;\n            w = 3;\n            unsafe { call_with_temps!(g()); }\n        } else {\n            #[temp(0)] let w = 2;\n            h(w);\n        }\n    }\n}\n";
        assert_eq!(
            apply_groups(text, &unread_binding_groups(text)),
            text.replacen("let mut w", "let mut _w", 1)
                .replacen("w = 3", "_w = 3", 1)
        );
        // A binding out of scope at the call is no store target.
        let text = "impl A {\n    fn f(&mut self) {\n        if c() {\n            #[temp(0)] let roll = 1;\n        }\n        g(temps(s));\n    }\n}\n";
        assert!(spell(text).contains("unsafe { temp[0] = s; call_with_temps!(g()); }"));
    }

    #[test]
    fn by_number_stores_every_word_raw() {
        let text = "impl A {\n    fn f(&self, #[temp(0)] w: i16) {\n        #[temp(1)] let roll = 1;\n        g(temps(3, temp[1]));\n        g(temps(w, random(2)));\n    }\n}\n";
        let groups = with_temps_groups(text, true);
        assert_eq!(
            apply_groups(text, &groups),
            "impl A {\n    fn f(&self, #[temp(0)] w: i16) {\n        #[temp(1)] let roll = 1;\n        unsafe { temp[0] = 3; call_with_temps!(g()); }\n        unsafe { temp[1] = random(2); call_with_temps!(g()); }\n    }\n}\n"
        );
    }

    #[test]
    fn stores_follow_a_raw_block_and_precede_an_unsafe_condition() {
        let text = "impl A {\n    fn f(&mut self) -> bool {\n        raw {\n            idle(1);\n        }\n        g(temps(1))?;\n        if unsafe { h(temps(2)) } {\n            true\n        } else {\n            false\n        }\n    }\n}\n";
        assert_eq!(
            spell(text),
            "impl A {\n    fn f(&mut self) -> bool {\n        raw {\n            idle(1);\n        }\n        unsafe { temp[0] = 1; call_with_temps!(g())?; }\n        unsafe { temp[0] = 2; } if unsafe { call_with_temps!(h()) } {\n            true\n        } else {\n            false\n        }\n    }\n}\n"
        );
    }

    #[test]
    fn an_unsafe_expression_under_try_takes_its_stores_before_it() {
        let text = "impl A {\n    fn f(&mut self) -> bool {\n        unsafe { self.helper(temps(3)) }?;\n        true\n    }\n}\n";
        assert_eq!(
            spell(text),
            "impl A {\n    fn f(&mut self) -> bool {\n        unsafe { temp[0] = 3; } unsafe { call_with_temps!(self.helper()) }?;\n        true\n    }\n}\n"
        );
    }

    #[test]
    fn a_let_initializer_sees_the_binding_its_name_shadows() {
        // The initializer reads the old `word` (temp 0's own binding: no store); a binding
        // is not in scope in its own initializer either.
        let text = "impl A {\n    fn f(&mut self) {\n        #[temp(0)] let word = 3;\n        let word = self.helper(temps(word));\n        #[temp(1)] let next = self.helper(temps(word, 4));\n    }\n}\n";
        assert_eq!(
            spell(text),
            "impl A {\n    fn f(&mut self) {\n        #[temp(0)] let word = 3;\n        let word = unsafe { call_with_temps!(self.helper()) };\n        unsafe { temp[0] = word; temp[1] = 4; } #[temp(1)] let next = unsafe { call_with_temps!(self.helper()) };\n    }\n}\n"
        );
    }

    #[test]
    fn a_store_into_a_temp_parameter_has_no_spelling() {
        let text = "impl A {\n    fn f(&self, #[temp(0)] w: i16) {\n        g(temps(3));\n        g(temps(w));\n    }\n}\n";
        assert_eq!(
            spell(text),
            "impl A {\n    fn f(&self, #[temp(0)] w: i16) {\n        g(temps(3));\n        unsafe { call_with_temps!(g()); }\n    }\n}\n"
        );
    }
}
