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
//! - a raw region is its lines' statements, read together: its tokens (lexed alone, as no
//!   comment or string of a raw block runs on past it) parse as a block's statements at the
//!   region's nesting level. An `else` the region starts with, or one after a region that ends
//!   in a `}`, might join an `if` across the region's edge, so the text says;
//! - `while true {` (a condition that is the one token `true`) is a condition-free loop;
//! - the nesting limit is checked where the parser checks it: entering each block, an
//!   `else if` arm one level deeper than the arm before it.

use std::sync::Arc;

use super::*;
use crate::ast;
use crate::error::Span;

/// The deepest block nesting `.air` reads (`parser::MAX_NESTING_DEPTH`).
const MAX_NESTING_DEPTH: usize = 300;

/// The body text of the MIR `nodes` ([`print_nodes`] at depth 1).
pub(crate) fn print_body(nodes: &[Stmt]) -> String {
    let mut out = String::new();
    print_nodes(nodes, 1, &mut out);
    out
}

/// Runs `f` over the tokens of `nodes`: one stream per instruction, condition and raw region
/// ([`line_tokens`]). `None` when the body does not lex (a node that does not lex alone is read
/// from the printed text instead).
pub(crate) fn with_body_tokens<R>(
    nodes: &[Stmt],
    f: impl FnOnce(&[&[crate::lexer::Token]]) -> R,
) -> Option<R> {
    if let Some(lines) = line_tokens(nodes) {
        return Some(f(&lines));
    }
    let tokens = crate::lexer::tokenize(&print_body(nodes)).ok()?;
    Some(f(&[&tokens[..]]))
}

/// A tree body the backend passes finished: its MIR nodes, whose text is [`print_nodes`] at
/// depth 1 (printed only on demand).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Finished {
    nodes: Arc<Vec<Stmt>>,
    /// Every node is in the modelled subset ([`nodes_modelled`]) and holds only `.air`
    /// whitespace ([`air_whitespace_only`]): the passes that need the control flow (the
    /// optimizer, the option aliasing, `pin_in_place`) run on it.
    modelled: bool,
}

impl Finished {
    /// The body lowering wrote as `events` ([`assemble`]). A log whose blocks do not nest, or
    /// whose pieces do not each read alone ([`nodes_stand_alone`]), is read whole as one raw
    /// region of its lines, as `.air` reads them.
    pub(crate) fn from_events(events: &[Event]) -> Self {
        match assemble(events).filter(|nodes| nodes_stand_alone(nodes)) {
            Some(nodes) => Self::from_nodes(nodes),
            None => {
                let lines: Vec<String> = events
                    .iter()
                    .flat_map(|e| e.line().lines().map(str::to_owned).collect::<Vec<_>>())
                    .collect();
                Self::from_nodes(vec![Stmt::Raw(RawRegion::new(
                    lines.iter().map(String::as_str),
                ))])
            }
        }
    }

    /// The body of `.air` text `body` (for tests): each line trimmed, blank ones skipped, a MIR
    /// event where it is a modelled MIR line ([`parse_body`]'s rule) and a one-line raw region
    /// otherwise.
    #[cfg(test)]
    pub(crate) fn from_text(body: &str) -> Self {
        let events: Vec<Event> = body
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| {
                line_modelled(l)
                    .then(|| raw_line_event(l))
                    .flatten()
                    .unwrap_or_else(|| Event::Raw(RawRegion::new([l])))
            })
            .collect();
        Self::from_events(&events)
    }

    /// The body of the MIR `nodes`, printed as [`print_nodes`] prints them.
    pub(crate) fn from_nodes(nodes: Vec<Stmt>) -> Self {
        let modelled = nodes_modelled_by(&nodes, &|f| f.modelled && f.air_whitespace, &|f| {
            f.modelled && f.air_whitespace
        });
        Self {
            nodes: Arc::new(nodes),
            modelled,
        }
    }

    /// The body's MIR nodes when they are all in the modelled subset (no raw region, every line
    /// one the flow analyses read).
    pub(crate) fn nodes(&self) -> Option<&[Stmt]> {
        self.modelled.then_some(self.nodes.as_slice())
    }

    /// The body's MIR nodes, raw regions included.
    pub(crate) fn stmts(&self) -> &[Stmt] {
        &self.nodes
    }

    /// Whether every node is in the modelled subset ([`Finished::nodes`]).
    #[cfg(test)]
    pub(crate) fn modelled(&self) -> bool {
        self.modelled
    }

    /// The body's `.air` text.
    #[cfg(test)]
    pub(crate) fn text(&self) -> String {
        print_body(&self.nodes)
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
                            Stmt::Raw(region) => region.text().len() * 2,
                        }
                })
                .sum()
        }
        len(&self.nodes, 1)
    }

    /// The body a MIR pass makes of this one's nodes: `None` when the body is outside the
    /// modelled subset or `pass` leaves its nodes as they are (`None`).
    pub(crate) fn map_nodes(
        &self,
        pass: impl FnOnce(&[Stmt]) -> Option<Vec<Stmt>>,
    ) -> Option<Finished> {
        pass(self.nodes()?).map(Finished::from_nodes)
    }

    /// Appends the body's `.air` text to `out`.
    pub(crate) fn write_text(&self, out: &mut String) {
        print_nodes(&self.nodes, 1, out);
    }

    /// Whether the body's last line is `line` (trimmed): its last node is that instruction, or
    /// a raw region whose last line it is.
    pub(crate) fn last_line_is(&self, line: &str) -> bool {
        match self.nodes.last() {
            Some(Stmt::Inst(l)) => l.trim() == line,
            Some(Stmt::Raw(region)) => region.lines().last() == Some(line),
            _ => false,
        }
    }

    /// Whether some instruction or raw region line of the body, trimmed of leading space,
    /// starts with `prefix` (which no `if` / `while` / `}` / label line starts with).
    pub(crate) fn has_line_starting(&self, prefix: &str) -> bool {
        any_inst(&self.nodes, &mut |l| l.trim_start().starts_with(prefix))
            || any_region(&self.nodes, &mut |r| {
                r.lines().any(|l| l.trim_start().starts_with(prefix))
            })
    }

    /// The statements the body parses to as a tree body whose first line is `first_line`, with
    /// the lines it takes; `None` where [`body_ast`] gives none.
    pub(crate) fn ast(&self, first_line: usize) -> Option<(Vec<ast::Stmt>, usize)> {
        body_ast(&self.nodes, first_line)
    }
}

/// Whether every node of `nodes` is in the modelled subset: no raw region, every instruction
/// and condition in it ([`StmtForm::modelled`], [`CondForm::modelled`]), every label an
/// identifier. These are exactly the nodes whose printed text [`parse_body`] reads back.
pub(crate) fn nodes_modelled(nodes: &[Stmt]) -> bool {
    nodes_modelled_by(nodes, &|f| f.modelled, &|f| f.modelled)
}

/// Whether `nodes` hold no raw region, every label is an identifier, and `inst` holds for every
/// instruction's form and `cond` for every condition's.
fn nodes_modelled_by(
    nodes: &[Stmt],
    inst: &impl Fn(&StmtForm) -> bool,
    cond: &impl Fn(&CondForm) -> bool,
) -> bool {
    let block = |b: &[Stmt]| nodes_modelled_by(b, inst, cond);
    nodes.iter().all(|n| match n {
        Stmt::Inst(l) => inst(l.form()),
        Stmt::If { arms, else_body } => {
            arms.iter().all(|(c, b)| cond(c.form()) && block(b))
                && else_body.as_deref().is_none_or(block)
        }
        Stmt::While {
            label,
            cond: c,
            body,
        } => {
            label.as_deref().is_none_or(is_ident)
                && c.as_ref().is_none_or(|c| cond(c.form()))
                && block(body)
        }
        Stmt::Block { label, body } => is_ident(label) && block(body),
        Stmt::Raw(_) => false,
    })
}

/// Whether each raw region of `nodes` reads alone ([`RawRegion::reads_alone`]). Raw blocks are
/// joined by line breaks only, so one may leave a comment, an operand or a label open into the
/// next (`raw { temp[0] := global }` then `raw { [34]; }`): `.air` reads such a body's tokens
/// across the blocks, and the passes, which read each piece's tokens apart
/// ([`with_body_tokens`]), would not see them. Such a body is read whole, as one raw region.
pub(crate) fn nodes_stand_alone(nodes: &[Stmt]) -> bool {
    !any_region(nodes, &mut |r| !r.reads_alone())
}

/// Whether `f` holds for some raw region in `nodes`.
pub(crate) fn any_region(nodes: &[Stmt], f: &mut impl FnMut(&RawRegion) -> bool) -> bool {
    nodes.iter().any(|n| match n {
        Stmt::Raw(r) => f(r),
        Stmt::Inst(_) => false,
        Stmt::If { arms, else_body } => {
            arms.iter().any(|(_, b)| any_region(b, f))
                || else_body.as_deref().is_some_and(|b| any_region(b, f))
        }
        Stmt::While { body, .. } | Stmt::Block { body, .. } => any_region(body, f),
    })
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
        Stmt::Raw(_) => false,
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
            Stmt::Raw(region) => Stmt::Raw(region.clone()),
        })
        .collect()
}

/// The token stream of each instruction, condition and raw region of `nodes`, in text order
/// (`None` when one does not lex). The keyword, brace and label tokens of the structural lines
/// are left out: every scan over these lines matches within one instruction, condition or
/// region, and such a token next to one is none a scan looks for.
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
                Stmt::Raw(region) => out.push(region.tokens()?),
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
        if !any_inst(nodes, &mut |l| l.form().names_const)
            && !any_region(nodes, &mut RawRegion::names_const)
        {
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

    /// A raw region's statements read inside `level` nested blocks.
    fn region(&mut self, region: &RawRegion, level: usize) -> Option<Vec<ast::Stmt>> {
        match self {
            Reader::Shared => region.shared_stmts().map(<[_]>::to_vec),
            Reader::InOrder(p) => p.stmts_at(region.tokens()?, level).ok(),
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
            // on the next line: a line spelled from `else` (a raw block's `else:` label) after
            // an `if` with no `else` (or a raw region that may end in one) reads otherwise in
            // place, so the text says.
            let may_end_open_if = match n {
                Stmt::If {
                    else_body: None, ..
                } => true,
                Stmt::Raw(region) => region.ends_with_brace(),
                _ => false,
            };
            // A region of comments alone reads as nothing: the parser looks past it.
            let next = nodes[i + 1..]
                .iter()
                .find(|n| !matches!(n, Stmt::Raw(r) if r.tokens().is_some_and(<[_]>::is_empty)));
            let next_starts_else = match next {
                Some(Stmt::Inst(next)) => next.tokens()?.first().is_some_and(
                    |t| matches!(&t.kind, crate::lexer::TokenKind::Ident(w) if w == "else"),
                ),
                Some(Stmt::Raw(next)) => next.starts_with_else(),
                _ => false,
            };
            if may_end_open_if && next_starts_else {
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
                    relocate_stmts(&mut stmts, &|span| {
                        span.line = line;
                        span.column += indent;
                    });
                    out.extend(stmts);
                }
                Stmt::Raw(region) => {
                    // The region's lines, each at this depth: its tokens (read alone, from line
                    // 1 and unindented) move down to its first line and right by the indent.
                    let (first, indent) = self.next_line(depth);
                    self.next += region.line_count() - 1;
                    // Each `{` nests the parser at most two levels (a block, an `else if` arm):
                    // a region that might reach the limit takes the text's parse.
                    if level + 2 * region.braces()? >= MAX_NESTING_DEPTH {
                        return None;
                    }
                    let mut stmts = self.reader.region(region, level)?;
                    relocate_stmts(&mut stmts, &|span| {
                        span.line += first - 1;
                        span.column += indent;
                    });
                    out.extend(stmts);
                }
                Stmt::If { arms, else_body } => {
                    let mut built = Vec::with_capacity(arms.len());
                    for (k, (cond, body)) in arms.iter().enumerate() {
                        let (line, indent) = self.next_line(depth);
                        // `if COND {` / `} else if COND {`: the keyword's column, past the `}`.
                        let at = if k == 0 { 0 } else { 7 };
                        let mut c = self.reader.cond(cond)?;
                        relocate_cond(&mut c, &|span| {
                            span.line = line;
                            span.column += indent + at + 3;
                        });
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
                            relocate_cond(&mut c, &|span| {
                                span.line = line;
                                span.column += indent + keyword_at + 6;
                            });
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

/// Moves the spans of `stmts` (parsed alone) to where they are in place, by `to`.
fn relocate_stmts(stmts: &mut [ast::Stmt], to: &dyn Fn(&mut Span)) {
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
            | S::Return { span, .. } => to(span),
            S::If {
                span,
                cond,
                then_body,
                else_body,
            } => {
                to(span);
                relocate_cond(cond, to);
                relocate_stmts(then_body, to);
                relocate_stmts(else_body, to);
            }
            S::While {
                span, cond, body, ..
            } => {
                to(span);
                relocate_cond(cond, to);
                relocate_stmts(body, to);
            }
            S::Loop { span, body, .. } | S::Block { span, body, .. } => {
                to(span);
                relocate_stmts(body, to);
            }
        }
    }
}

fn relocate_cond(cond: &mut ast::Condition, to: &dyn Fn(&mut Span)) {
    use ast::Condition as C;
    let mut cond = cond;
    loop {
        match cond {
            C::Compare { span, .. }
            | C::Call { span, .. }
            | C::Primitive { span, .. }
            | C::RawOp { span, .. } => return to(span),
            C::Not(inner) => cond = inner,
        }
    }
}
