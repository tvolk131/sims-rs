//! A finished tree body ([`Finished`]) and the typed `.air` statements it builds to
//! ([`body_ast`]), straight from its instructions' typed forms ([`super::code`]).
//!
//! [`body_ast`] gives exactly what `.air`'s tree parser gives for the body's text (spans
//! included), or `None` where it would not, and the caller parses the text instead (so a
//! diagnostic is the text's own). It reads each line as the parser does in place:
//!
//! - an instruction is its own line's statements, and a condition the tokens between its
//!   header's keyword and the ` {` that ends the line; a line holds no unbalanced brace, and a
//!   condition no comment, so the lines tokenize alone as they do in the tree;
//! - a `const` token anywhere in the body (a raw block's constant, which later lines read)
//!   makes it read every line in text order, with the constants so far and the tree's locals
//!   ([`crate::parser::LineParser`]); otherwise each line's shared parse is the one in place;
//! - `while true {` (a condition that is the one token `true`) is a condition-free loop;
//! - the nesting limit is checked where the parser checks it: entering each block, an
//!   `else if` arm one level deeper than the arm before it.

use std::borrow::Cow;
use std::sync::Arc;

use super::*;
use crate::ast;
use crate::error::Span;

/// The deepest block nesting `.air` reads (`parser::MAX_NESTING_DEPTH`).
const MAX_NESTING_DEPTH: usize = 300;

/// A tree body a pass reads: MIR nodes (read from their instructions' typed forms) or `.air`
/// text (lexed whole).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Body<'a> {
    Nodes(&'a [Stmt]),
    Text(&'a str),
}

/// The body text of the MIR `nodes` ([`print_nodes`] at depth 1).
pub(crate) fn print_body(nodes: &[Stmt]) -> String {
    let mut out = String::new();
    print_nodes(nodes, 1, &mut out);
    out
}

/// Runs `f` over the tokens of `body`: one stream per instruction and condition of MIR nodes
/// ([`line_tokens`]), or the text's own. `None` when the body does not lex (a node whose line
/// does not lex alone is read from the printed text instead).
pub(crate) fn with_body_tokens<R>(
    body: Body<'_>,
    f: impl FnOnce(&[&[crate::lexer::Token]]) -> R,
) -> Option<R> {
    let text = match body {
        Body::Nodes(nodes) => match line_tokens(nodes) {
            Some(lines) => return Some(f(&lines)),
            None => Cow::Owned(print_body(nodes)),
        },
        Body::Text(text) => Cow::Borrowed(text),
    };
    let tokens = crate::lexer::tokenize_shared(&text).ok()?;
    Some(f(&[&tokens[..]]))
}

/// [`parse_body`] of `body`, shared per spelling across the process: the lowering reads the
/// same finished body several times (its frame facts, the passes, the built tree), and a
/// `check-corpus` or lift run builds the same trees again. Shared nodes share their lines'
/// typed forms too.
pub(crate) fn parse_body_shared(body: &str) -> Option<Arc<Vec<Stmt>>> {
    static MEMO: crate::text_memo::TextMemo<Option<Arc<Vec<Stmt>>>> =
        crate::text_memo::TextMemo::new(256 << 20);
    MEMO.get_or(
        body,
        || parse_body(body).map(Arc::new),
        // The nodes hold each line once more, with a node and a line handle apiece.
        |_| body.len() * 2 + 128,
    )
}

/// A tree body the backend passes finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Finished {
    /// MIR nodes, whose text is [`print_nodes`] at depth 1 (printed only on demand). A body the
    /// lowering wrote with a layout of its own (a raw block's lines, each at the depth of the
    /// block) is these nodes too: its text is printed canonically.
    Mir(Arc<Vec<Stmt>>),
    /// A body outside the MIR subset ([`parse_body`] rejects it): a raw node graph.
    Text(String),
}

impl Finished {
    /// The body `text` is: MIR nodes when [`parse_body`] reads it. A body holding whitespace
    /// the `.air` lexer refuses (anything but a space, a tab and line breaks) stays text for
    /// `.air` to refuse: [`parse_body`] trims any whitespace, and the nodes print without it.
    pub(crate) fn from_text(text: String) -> Self {
        let air_whitespace_only = !text
            .chars()
            .any(|c| c.is_whitespace() && !matches!(c, ' ' | '\t' | '\r' | '\n'));
        match air_whitespace_only
            .then(|| parse_body_shared(&text))
            .flatten()
        {
            Some(nodes) => Finished::Mir(nodes),
            None => Finished::Text(text),
        }
    }

    /// The body of the MIR `nodes`, printed as [`print_nodes`] prints them.
    pub(crate) fn from_nodes(nodes: Vec<Stmt>) -> Self {
        Finished::Mir(Arc::new(nodes))
    }

    /// The body's MIR nodes, unless it is outside the MIR subset.
    pub(crate) fn nodes(&self) -> Option<&[Stmt]> {
        match self {
            Finished::Mir(nodes) => Some(nodes),
            Finished::Text(_) => None,
        }
    }

    /// The body's `.air` text (printed for MIR nodes).
    pub(crate) fn text(&self) -> Cow<'_, str> {
        match self {
            Finished::Mir(nodes) => {
                let mut out = String::new();
                print_nodes(nodes, 1, &mut out);
                Cow::Owned(out)
            }
            Finished::Text(text) => Cow::Borrowed(text),
        }
    }

    /// The body as the passes read it: its nodes (whose lines are the text's, so a token scan
    /// over them is one over the text), or its text outside the MIR subset.
    pub(crate) fn body(&self) -> Body<'_> {
        match self {
            Finished::Mir(nodes) => Body::Nodes(nodes),
            Finished::Text(text) => Body::Text(text),
        }
    }

    /// The length of the body's text, about (for a memo's bound).
    pub(crate) fn text_len(&self) -> usize {
        fn len(nodes: &[Stmt], depth: usize) -> usize {
            nodes
                .iter()
                .map(|n| {
                    4 * depth
                        + 1
                        + match n {
                            Stmt::Inst(l) => l.len(),
                            Stmt::If { arms, else_body } => {
                                arms.iter()
                                    .map(|(c, b)| c.len() + 12 + len(b, depth + 1))
                                    .sum::<usize>()
                                    + else_body.as_deref().map_or(0, |b| len(b, depth + 1))
                            }
                            Stmt::While { label, cond, body } => {
                                label.as_deref().map_or(0, str::len)
                                    + cond.as_deref().map_or(0, str::len)
                                    + 12
                                    + len(body, depth + 1)
                            }
                            Stmt::Block { label, body } => label.len() + 8 + len(body, depth + 1),
                        }
                })
                .sum()
        }
        match self {
            Finished::Mir(nodes) => len(nodes, 1),
            Finished::Text(text) => text.len(),
        }
    }

    /// The body a MIR pass makes of this one's nodes: `None` when the body is outside the MIR
    /// subset or `pass` leaves its nodes as they are (`None`). The text form of each such pass
    /// returns its body unchanged in just those cases, and otherwise prints the new nodes.
    pub(crate) fn map_nodes(
        &self,
        pass: impl FnOnce(&[Stmt]) -> Option<Vec<Stmt>>,
    ) -> Option<Finished> {
        pass(self.nodes()?).map(Finished::from_nodes)
    }

    /// Appends the body's `.air` text to `out`.
    pub(crate) fn write_text(&self, out: &mut String) {
        match self {
            Finished::Mir(nodes) => print_nodes(nodes, 1, out),
            Finished::Text(text) => out.push_str(text),
        }
    }

    /// Whether the body's last non-blank line is `line` (trimmed).
    pub(crate) fn last_line_is(&self, line: &str) -> bool {
        match self {
            Finished::Mir(nodes) => matches!(nodes.last(), Some(Stmt::Inst(l)) if l.trim() == line),
            Finished::Text(text) => text
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .is_some_and(|l| l.trim() == line),
        }
    }

    /// Whether some line of the body, trimmed of leading space, starts with `prefix` (which no
    /// `if` / `while` / `}` / label line starts with).
    pub(crate) fn has_line_starting(&self, prefix: &str) -> bool {
        match self {
            Finished::Mir(nodes) => any_inst(nodes, &mut |l| l.trim_start().starts_with(prefix)),
            Finished::Text(text) => text.lines().any(|l| l.trim_start().starts_with(prefix)),
        }
    }

    /// The statements the body parses to as a tree body whose first line is `first_line`, with
    /// the lines it takes; `None` where [`body_ast`] gives none.
    pub(crate) fn ast(&self, first_line: usize) -> Option<(Vec<ast::Stmt>, usize)> {
        match self {
            Finished::Mir(nodes) => body_ast(nodes, first_line),
            Finished::Text(_) => None,
        }
    }
}

/// Whether `f` holds for some instruction in `nodes`.
pub(crate) fn any_inst(nodes: &[Stmt], f: &mut impl FnMut(&Inst) -> bool) -> bool {
    nodes.iter().any(|n| match n {
        Stmt::Inst(l) => f(l),
        Stmt::If { arms, else_body } => {
            arms.iter().any(|(_, b)| any_inst(b, f))
                || else_body.as_deref().is_some_and(|b| any_inst(b, f))
        }
        Stmt::While { body, .. } | Stmt::Block { body, .. } => any_inst(body, f),
    })
}

/// `nodes` with every instruction mapped by `inst` and every condition by `cond`.
pub(crate) fn map_lines(
    nodes: &[Stmt],
    inst: &mut impl FnMut(&Inst) -> Inst,
    cond: &mut impl FnMut(&Cond) -> Cond,
) -> Vec<Stmt> {
    nodes
        .iter()
        .map(|n| match n {
            Stmt::Inst(l) => Stmt::Inst(inst(l)),
            Stmt::If { arms, else_body } => Stmt::If {
                arms: arms
                    .iter()
                    .map(|(c, b)| (cond(c), map_lines(b, inst, cond)))
                    .collect(),
                else_body: else_body.as_deref().map(|b| map_lines(b, inst, cond)),
            },
            Stmt::While {
                label,
                cond: c,
                body,
            } => Stmt::While {
                label: label.clone(),
                cond: c.as_ref().map(&mut *cond),
                body: map_lines(body, inst, cond),
            },
            Stmt::Block { label, body } => Stmt::Block {
                label: label.clone(),
                body: map_lines(body, inst, cond),
            },
        })
        .collect()
}

/// The token stream of each instruction and condition of `nodes`, in text order (`None` when
/// one does not lex). The keyword, brace and label tokens of the structural lines are left out:
/// every scan over these lines matches within one instruction or condition, and such a token
/// next to one is none a scan looks for.
pub(crate) fn line_tokens(nodes: &[Stmt]) -> Option<Vec<&[crate::lexer::Token]>> {
    fn walk<'a>(nodes: &'a [Stmt], out: &mut Vec<&'a [crate::lexer::Token]>) -> Option<()> {
        for n in nodes {
            match n {
                Stmt::Inst(l) => out.push(l.tokens()?),
                Stmt::If { arms, else_body } => {
                    for (c, b) in arms {
                        out.push(c.tokens()?);
                        walk(b, out)?;
                    }
                    if let Some(b) = else_body {
                        walk(b, out)?;
                    }
                }
                Stmt::While { cond, body, .. } => {
                    if let Some(c) = cond {
                        out.push(c.tokens()?);
                    }
                    walk(body, out)?;
                }
                Stmt::Block { body, .. } => walk(body, out)?,
            }
        }
        Some(())
    }
    let mut out = Vec::new();
    walk(nodes, &mut out)?;
    Some(out)
}

/// The statements `nodes` parse to as a tree body printed by [`print_nodes`] at depth 1 whose
/// first line is line `first_line` of the text, and the lines the body takes. See the module
/// docs.
pub(crate) fn body_ast(nodes: &[Stmt], first_line: usize) -> Option<(Vec<ast::Stmt>, usize)> {
    let reader = Reader::for_body(nodes)?;
    let mut builder = Builder {
        next: first_line,
        reader,
    };
    let body = builder.block(nodes, 1, 1)?;
    Some((body, builder.next - first_line))
}

/// How each line's statements are read: shared, or in text order with the tree's constants.
enum Reader {
    Shared,
    InOrder(crate::parser::LineParser),
}

impl Reader {
    fn for_body(nodes: &[Stmt]) -> Option<Self> {
        if !any_inst(nodes, &mut |l| l.form().names_const) {
            return Some(Reader::Shared);
        }
        // The tree's locals, as the parser scans them: `let` / `local` and the name after it.
        let mut locals = BTreeSet::new();
        for tokens in line_tokens(nodes)? {
            for pair in tokens.windows(2) {
                if let (crate::lexer::TokenKind::Ident(kw), crate::lexer::TokenKind::Ident(name)) =
                    (&pair[0].kind, &pair[1].kind)
                    && (kw == "let" || kw == "local")
                {
                    locals.insert(name.clone());
                }
            }
        }
        Some(Reader::InOrder(crate::parser::LineParser::new(locals)))
    }

    fn stmts(&mut self, inst: &Inst) -> Option<Vec<ast::Stmt>> {
        match self {
            Reader::Shared => inst.form().stmts.clone(),
            Reader::InOrder(p) => p.stmts(inst.tokens()?).ok(),
        }
    }

    fn cond(&mut self, cond: &Cond) -> Option<ast::Condition> {
        if !cond_stands_alone(cond) {
            return None;
        }
        match self {
            Reader::Shared => cond.form().cond.clone(),
            Reader::InOrder(p) => p.cond(cond.tokens()?).ok(),
        }
    }
}

/// Whether a condition's tokens end where its text does in a header line: no comment (which
/// would run on over the ` {`), brace or line break.
fn cond_stands_alone(cond: &Cond) -> bool {
    let stripped = strip_strings(cond);
    !(stripped.contains("//") || stripped.contains("/*") || stripped.contains(['{', '}', '\n']))
}

struct Builder {
    /// The number of the next line [`print_nodes`] writes.
    next: usize,
    reader: Reader,
}

impl Builder {
    /// The number and indentation (in bytes) of the next line, printed at `depth`.
    fn next_line(&mut self, depth: usize) -> (usize, usize) {
        let at = self.next;
        self.next += 1;
        (at, 4 * depth)
    }

    /// The statements of block `nodes`, printed at `depth` and parsed with the parser at nesting
    /// depth `level` inside the block.
    fn block(&mut self, nodes: &[Stmt], depth: usize, level: usize) -> Option<Vec<ast::Stmt>> {
        let mut out = Vec::with_capacity(nodes.len());
        for (i, n) in nodes.iter().enumerate() {
            // The parser reads an `else` after an `if`'s closing brace as the `if`'s own, even
            // on the next line: an instruction spelled from `else` (a raw block's `else:`
            // label) after an `if` with no `else` reads otherwise in place, so the text says.
            if let (
                Stmt::If {
                    else_body: None, ..
                },
                Some(Stmt::Inst(next)),
            ) = (n, nodes.get(i + 1))
                && next.tokens()?.first().is_some_and(
                    |t| matches!(&t.kind, crate::lexer::TokenKind::Ident(w) if w == "else"),
                )
            {
                return None;
            }
            match n {
                Stmt::Inst(l) => {
                    let (line, indent) = self.next_line(depth);
                    if l.contains('\n') {
                        return None;
                    }
                    // A block inside the line would nest from this level in place but from 0
                    // in the line's own parse. `parse_body` admits no brace outside a string,
                    // so none does today; should one, each `{` adds at most a level, and a
                    // line that might reach the limit takes the text's parse.
                    let braces = l
                        .tokens()?
                        .iter()
                        .filter(|t| t.kind == crate::lexer::TokenKind::LBrace)
                        .count();
                    if braces > 0 && level + braces >= MAX_NESTING_DEPTH {
                        return None;
                    }
                    let mut stmts = self.reader.stmts(l)?;
                    relocate_stmts(&mut stmts, line, indent);
                    out.extend(stmts);
                }
                Stmt::If { arms, else_body } => {
                    let mut built = Vec::with_capacity(arms.len());
                    for (k, (cond, body)) in arms.iter().enumerate() {
                        let (line, indent) = self.next_line(depth);
                        // `if COND {` / `} else if COND {`: the keyword's column, past the `}`.
                        let at = if k == 0 { 0 } else { 7 };
                        let mut c = self.reader.cond(cond)?;
                        relocate_cond(&mut c, line, indent + at + 3);
                        if level + k >= MAX_NESTING_DEPTH {
                            return None;
                        }
                        let then_body = self.block(body, depth + 1, level + k + 1)?;
                        built.push((Span::new(line, indent + at + 1), c, then_body));
                    }
                    let mut tail = match else_body {
                        Some(body) => {
                            // `} else {`.
                            self.next_line(depth);
                            let k = arms.len() - 1;
                            if level + k >= MAX_NESTING_DEPTH {
                                return None;
                            }
                            self.block(body, depth + 1, level + k + 1)?
                        }
                        None => Vec::new(),
                    };
                    // `}`.
                    self.next_line(depth);
                    for (span, cond, then_body) in built.into_iter().rev() {
                        tail = vec![ast::Stmt::If {
                            span,
                            cond,
                            then_body,
                            else_body: tail,
                        }];
                    }
                    out.extend(tail);
                }
                Stmt::While { label, cond, body } => {
                    let (line, indent) = self.next_line(depth);
                    // `'label: while COND {`: the keyword's column, past the label.
                    let keyword_at = match label {
                        Some(label) if !is_ident(label) => return None,
                        label => label.as_ref().map_or(0, |l| l.len() + 3),
                    };
                    let span = Span::new(line, indent + keyword_at + 1);
                    let cond = match cond {
                        Some(c) if !c.form().is_true() => {
                            let mut c = self.reader.cond(c)?;
                            relocate_cond(&mut c, line, indent + keyword_at + 6);
                            Some(c)
                        }
                        _ => None,
                    };
                    if level >= MAX_NESTING_DEPTH {
                        return None;
                    }
                    let body = self.block(body, depth + 1, level + 1)?;
                    // `}`.
                    self.next_line(depth);
                    let label = label.clone();
                    out.push(match cond {
                        Some(cond) => ast::Stmt::While {
                            span,
                            cond,
                            body,
                            label,
                        },
                        None => ast::Stmt::Loop { span, body, label },
                    });
                }
                Stmt::Block { label, body } => {
                    let (line, indent) = self.next_line(depth);
                    if !is_ident(label) || level >= MAX_NESTING_DEPTH {
                        return None;
                    }
                    let body = self.block(body, depth + 1, level + 1)?;
                    // `}`.
                    self.next_line(depth);
                    out.push(ast::Stmt::Block {
                        span: Span::new(line, indent + 1),
                        label: label.clone(),
                        body,
                    });
                }
            }
        }
        Some(out)
    }
}

/// Moves the spans of `stmts` (parsed alone, on line 1) to line `line`, `by` columns right.
fn relocate_stmts(stmts: &mut [ast::Stmt], line: usize, by: usize) {
    use ast::Stmt as S;
    for stmt in stmts {
        match stmt {
            S::Label { span, .. }
            | S::Let { span, .. }
            | S::RawOp { span, .. }
            | S::InlineRawOp { span, .. }
            | S::Primitive { span, .. }
            | S::Call { span, .. }
            | S::Assign { span, .. }
            | S::Idle { span, .. }
            | S::Break { span, .. }
            | S::Continue { span, .. }
            | S::Return { span, .. } => relocate(span, line, by),
            S::If {
                span,
                cond,
                then_body,
                else_body,
            } => {
                relocate(span, line, by);
                relocate_cond(cond, line, by);
                relocate_stmts(then_body, line, by);
                relocate_stmts(else_body, line, by);
            }
            S::While {
                span, cond, body, ..
            } => {
                relocate(span, line, by);
                relocate_cond(cond, line, by);
                relocate_stmts(body, line, by);
            }
            S::Loop { span, body, .. } | S::Block { span, body, .. } => {
                relocate(span, line, by);
                relocate_stmts(body, line, by);
            }
        }
    }
}

fn relocate_cond(cond: &mut ast::Condition, line: usize, by: usize) {
    use ast::Condition as C;
    let mut cond = cond;
    loop {
        match cond {
            C::Compare { span, .. }
            | C::Call { span, .. }
            | C::Primitive { span, .. }
            | C::RawOp { span, .. } => return relocate(span, line, by),
            C::Not(inner) => cond = inner,
        }
    }
}

fn relocate(span: &mut Span, line: usize, by: usize) {
    span.line = line;
    span.column += by;
}
