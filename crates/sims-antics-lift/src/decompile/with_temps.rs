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

use super::*;
use sims_antics::v2::lexer::{Token, TokenKind as K, tokenize};

/// Token structure: each delimiter's partner and each token's innermost open delimiter.
struct Tree {
    pair: BTreeMap<usize, usize>,
    /// The open `(`, `[`, `#[` or `{` directly enclosing each token (a closing delimiter is
    /// at its opener's level).
    encl: Vec<Option<usize>>,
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
struct Src<'a> {
    text: &'a str,
    tokens: Vec<Token>,
    offsets: TokenOffsets<'a>,
    tree: Tree,
}

impl<'a> Src<'a> {
    fn new(text: &'a str) -> Option<Self> {
        let tokens = tokenize(text).ok()?;
        let tree = Tree::build(&tokens)?;
        Some(Self {
            text,
            tokens,
            offsets: TokenOffsets::new(text),
            tree,
        })
    }

    fn kind(&self, k: usize) -> Option<&K> {
        self.tokens.get(k).map(|t| &t.kind)
    }

    fn ident(&self, k: usize, w: &str) -> bool {
        matches!(self.kind(k), Some(K::Ident(s)) if s == w)
    }

    fn start(&self, k: usize) -> Option<usize> {
        self.offsets.of(self.tokens.get(k)?)
    }

    /// The byte past token `k`: a delimiter, `;`, `?` or a word.
    fn end(&self, k: usize) -> Option<usize> {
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
    fn slice(&self, a: usize, b: usize) -> Option<&'a str> {
        self.text.get(self.start(a)?..self.end(b)?)
    }

    /// Whether `{` at `k` opens an `unsafe { }` block or expression.
    fn is_unsafe_brace(&self, k: usize) -> bool {
        self.kind(k) == Some(&K::LBrace) && k > 0 && self.ident(k - 1, "unsafe")
    }

    /// Whether `{` at `k` (an `unsafe {`) is an expression, not a statement block: the
    /// `unsafe` follows an operator, `(`, `=` or a keyword, not a statement's end.
    fn is_unsafe_expr(&self, k: usize) -> bool {
        self.is_unsafe_brace(k)
            && !matches!(
                k.checked_sub(2).and_then(|p| self.kind(p)),
                Some(K::Semicolon | K::LBrace | K::RBrace) | None
            )
    }

    /// Whether token `k` sits inside an `unsafe { }` block or expression.
    fn in_unsafe(&self, k: usize) -> bool {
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
    fn block_of(&self, k: usize) -> Option<usize> {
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
    fn stmt_start(&self, b: usize, k: usize) -> usize {
        let mut s = k;
        while s > b + 1 {
            let p = s - 1;
            if self.tree.encl[p] == Some(b)
                && matches!(self.kind(p), Some(K::Semicolon | K::RBrace | K::LBrace))
            {
                break;
            }
            s = p;
        }
        s
    }

    /// The last token of the `if` chain opening at token `k` (its final block's `}`), in
    /// block `b`.
    fn if_chain_end(&self, b: usize, k: usize) -> Option<usize> {
        let mut at = k;
        loop {
            // The `if`'s block: the first `{` at the statement's level that does not open an
            // `unsafe { }` expression.
            let open = (at + 1..self.tokens.len())
                .find(|&j| self.tree.encl[j] == Some(b) && self.kind(j) == Some(&K::LBrace) && !self.is_unsafe_brace(j))?;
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
    fn fn_of(&self, k: usize) -> Option<usize> {
        (0..k).rev().find(|&j| self.ident(j, "fn"))
    }

    /// Whether the word `name` at place `i` is a `#[temp(i)]` binding the function holding
    /// token `k` declares before it (a `let` or a parameter).
    fn is_temp_binding(&self, k: usize, name: &str, i: usize) -> bool {
        let Some(f) = self.fn_of(k) else {
            return false;
        };
        (f..k).any(|j| {
            self.kind(j) == Some(&K::HashBracket)
                && self.ident(j + 1, "temp")
                && self.kind(j + 2) == Some(&K::LParen)
                && matches!(self.kind(j + 3), Some(K::Int(n)) if usize::try_from(*n) == Ok(i))
                && self.kind(j + 4) == Some(&K::RParen)
                && self.kind(j + 5) == Some(&K::RBracket)
                && {
                    let mut n = j + 6;
                    if self.ident(n, "let") {
                        n += 1;
                    }
                    if self.ident(n, "mut") {
                        n += 1;
                    }
                    self.ident(n, name)
                }
        })
    }

    /// The arguments of the call whose `(` is `o` and `)` is `c`: each one's first and last
    /// token.
    fn args(&self, o: usize, c: usize) -> Vec<(usize, usize)> {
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
pub(super) fn with_temps_groups(text: &str) -> Vec<Vec<Rewrite>> {
    let Some(src) = Src::new(text) else {
        return Vec::new();
    };
    let mut sites: Vec<Site> = Vec::new();
    for i in 0..src.tokens.len() {
        if !src.ident(i, "temps")
            || !matches!(src.kind(i.wrapping_sub(1)), Some(K::LParen | K::Comma))
            || !matches!(src.kind(i + 1), Some(K::RParen | K::Comma | K::LParen))
        {
            continue;
        }
        if let Some(site) = site(&src, i) {
            sites.push(site);
        }
    }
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

/// The rewrites for the pass-through `temps` at token `i`.
fn site(src: &Src, i: usize) -> Option<Site> {
    let o = src.tree.encl[i]?;
    if src.kind(o) != Some(&K::LParen) {
        return None;
    }
    let c = *src.tree.pair.get(&o)?;
    // The callee: `f`, `self.f`, `obj.f`, `globals::f`.
    let mut head = o.checked_sub(1)?;
    if !matches!(src.kind(head), Some(K::Ident(_))) {
        return None;
    }
    while head >= 2
        && matches!(src.kind(head - 1), Some(K::Dot | K::ColonColon))
        && matches!(src.kind(head - 2), Some(K::Ident(_)))
    {
        head -= 2;
    }
    if head >= 1 && matches!(src.kind(head - 1), Some(K::Dot | K::ColonColon)) {
        return None;
    }
    let args = src.args(o, c);
    let at = args.iter().position(|&(a, _)| a == i)?;
    let (_, temps_last) = args[at];
    let staged: Option<Vec<(usize, usize)>> = (src.kind(i + 1) == Some(&K::LParen)).then(|| {
        let close = src.tree.pair.get(&(i + 1)).copied().unwrap_or(i + 1);
        src.args(i + 1, close)
    });
    if staged.is_none() && temps_last != i {
        return None;
    }
    let kept: Vec<&str> = args
        .iter()
        .enumerate()
        .filter(|&(n, _)| n != at)
        .map(|(_, &(a, b))| src.slice(a, b))
        .collect::<Option<_>>()?;
    let call = format!(
        "{}({})",
        src.text.get(src.start(head)?..src.start(o)?)?,
        kept.join(", ")
    );
    let wrapped = format!("call_with_temps!({call})");
    let call_range = src.start(head)?..src.end(c)?;

    // The words `temps(..)` stores, in order: none for a word that is its own register.
    let mut stores = String::new();
    for (n, &(a, b)) in staged.iter().flatten().enumerate() {
        let value = src.slice(a, b)?;
        let own = value.replace(' ', "") == format!("temp[{n}]")
            || (a == b && src.is_temp_binding(i, value, n));
        if !own {
            stores.push_str(&format!("temp[{n}] = {value}; "));
        }
    }

    let block = src.block_of(i)?;
    let first = src.stmt_start(block, head);
    let stmt_unsafe = src.in_unsafe(first);
    let call_unsafe = src.in_unsafe(i);
    // An expression statement: the call (under `?`) and its `;`.
    let after = if src.kind(c + 1) == Some(&K::Question) {
        c + 2
    } else {
        c + 1
    };
    if first == head && src.kind(after) == Some(&K::Semicolon) {
        let tail = src.text.get(src.end(c)?..src.end(after)?)?;
        let body = format!("{stores}{wrapped}{tail}");
        let text = if stmt_unsafe {
            body
        } else {
            format!("unsafe {{ {body} }}")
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
    if !stores.is_empty() {
        let stores = if stmt_unsafe {
            stores
        } else {
            format!("unsafe {{ {stores}}} ")
        };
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

/// The most builds [`Model::with_temps_calls`] spends in a round.
const WITH_TEMPS_BUILDS: usize = 32;

/// The most rounds [`Model::with_temps_calls`] runs (a call nested in another's arguments
/// takes a round of its own).
const WITH_TEMPS_ROUNDS: usize = 4;

impl Model {
    /// The final `text` with each pass-through left written with `call_with_temps!(<call>)`
    /// ([`with_temps_groups`]), kept where the object builds `iff_bytes` (both modes): the
    /// last spelling before the final build, so no pass reads the macro.
    pub(super) fn with_temps_calls(&self, mut text: String, iff_bytes: &[u8]) -> String {
        for _ in 0..WITH_TEMPS_ROUNDS {
            if !text.contains("temps") {
                break;
            }
            let groups = with_temps_groups(&text);
            if groups.is_empty() {
                break;
            }
            self.refresh_incremental_base(&text, iff_bytes);
            let base = text.clone();
            let ok = |g: &[Vec<Rewrite>]| self.same_bytes(&apply_groups(&base, g), iff_bytes);
            let kept = keep_joint(&groups, &ok, WITH_TEMPS_BUILDS);
            if kept.is_empty() {
                break;
            }
            text = apply_groups(&base, &kept);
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
            let groups = with_temps_groups(&text);
            if groups.is_empty() {
                break;
            }
            text = apply_groups(&text, &groups);
        }
        text
    }

    #[test]
    fn statements_conditions_and_staged_words() {
        let body = |b: &str| format!("impl A {{\n    fn f(&mut self, sim: &mut Sim) -> bool {{\n{b}\n    }}\n}}\n");
        assert_eq!(
            spell(&body("        self.g(sim, temps);")),
            body("        unsafe { call_with_temps!(self.g(sim)); }")
        );
        assert_eq!(
            spell(&body("        globals::h(temps(3, x))?;")),
            body("        unsafe { temp[0] = 3; temp[1] = x; call_with_temps!(globals::h())?; }")
        );
        assert_eq!(
            spell(&body("        if !self.g(sim, temps, obj) {\n            return false;\n        }")),
            body("        if !unsafe { call_with_temps!(self.g(sim, obj)) } {\n            return false;\n        }")
        );
        assert_eq!(
            spell(&body("        let y = g(me, temps(temp[0], 4));")),
            body("        unsafe { temp[1] = 4; } let y = unsafe { call_with_temps!(g(me)) };")
        );
        assert_eq!(
            spell(&body("        unsafe {\n            temp[1] = 2;\n            g(me, temps);\n        }")),
            body("        unsafe {\n            temp[1] = 2;\n            call_with_temps!(g(me));\n        }")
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
}
