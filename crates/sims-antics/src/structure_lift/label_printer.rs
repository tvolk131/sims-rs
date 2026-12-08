//! Labelled statement printing and the labelled lift.

use super::*;

/// Writes labelled statements as `.air`, and as the statements the parser reads from it.
struct LabelPrinter<'a> {
    /// The tree's lifted instructions, which [`LStmt::Text`] and conditions name.
    lifted: &'a [Option<LiftedIns>],
    /// The loops and blocks being written, innermost last.
    stack: Vec<Construct>,
    /// The constructs a jump names.
    named: BTreeSet<Construct>,
    /// Each named construct's label.
    labels: BTreeMap<Construct, String>,
    loops: usize,
    blocks: usize,
    out: String,
    /// The lines `out` holds after the tree's header line: the next one written is line
    /// `line + 1`.
    line: usize,
    /// Whether every statement written has a typed form (see [`TypedLift::body`]).
    typed_ok: bool,
}

/// A statement's text and its typed form, or `None` when the instruction is not one.
type Spelled<'a> = (&'a str, &'a Typed);

impl<'a> LabelPrinter<'a> {
    /// Whether a jump to `c` is written bare: `c` is the innermost loop, with no block in
    /// between (v2 refuses a bare jump directly in a labelled block).
    fn bare(&self, c: Construct) -> bool {
        c.0 && self.stack.last() == Some(&c)
    }

    fn find_named(&mut self, body: &[LStmt]) {
        for s in body {
            match s {
                LStmt::If { then, els, .. } => {
                    self.find_named(then);
                    self.find_named(els);
                }
                LStmt::Loop(x, inner)
                | LStmt::While {
                    head: x,
                    body: inner,
                    ..
                } => {
                    self.stack.push((true, *x));
                    self.find_named(inner);
                    self.stack.pop();
                }
                LStmt::Block(y, inner) => {
                    self.stack.push((false, *y));
                    self.find_named(inner);
                    self.stack.pop();
                }
                LStmt::Break(c) if !self.bare(*c) => {
                    self.named.insert(*c);
                }
                LStmt::Continue(x) if !self.bare((true, *x)) => {
                    self.named.insert((true, *x));
                }
                _ => {}
            }
        }
    }

    fn line(&mut self, depth: usize, text: &str) {
        for _ in 0..depth {
            self.out.push_str("    ");
        }
        self.out.push_str(text);
        self.out.push('\n');
        self.line += 1;
    }

    /// The span of a token `offset` bytes into the next line, written at `depth`.
    fn span_at(&self, depth: usize, offset: usize) -> Span {
        Span::new(self.line + 1, depth * 4 + 1 + offset)
    }

    /// Instruction `ins`'s statement spelling.
    fn stmt_of(&self, ins: usize) -> Option<Spelled<'a>> {
        match self.lifted.get(ins)?.as_ref()? {
            LiftedIns::Stmt { text, typed, .. } => Some((text, typed)),
            LiftedIns::Cond {
                stmt_form, typed, ..
            } => Some((stmt_form.as_deref()?, typed)),
        }
    }

    /// Instruction `ins`'s condition spelling.
    fn cond_of(&self, ins: usize) -> Option<Spelled<'a>> {
        match self.lifted.get(ins)?.as_ref()? {
            LiftedIns::Cond { text, typed, .. } => Some((text, typed)),
            LiftedIns::Stmt { .. } => None,
        }
    }

    /// The typed condition of instruction `ins`, its first token at `span`, and its text.
    fn cond(&mut self, ins: usize, span: Span, negated: bool) -> (&'a str, Option<Condition>) {
        let Some((text, typed)) = self.cond_of(ins) else {
            self.typed_ok = false;
            return ("", None);
        };
        let cond = typed.cond(span).map(|c| {
            if negated {
                Condition::Not(Box::new(c))
            } else {
                c
            }
        });
        if cond.is_none() {
            self.typed_ok = false;
        }
        (text, cond)
    }

    /// `c`'s label and `: `, when a jump names it.
    fn label(&mut self, c: Construct) -> String {
        if !self.named.contains(&c) {
            return String::new();
        }
        let label = if c.0 {
            self.loops += 1;
            format!("'l{}", self.loops)
        } else {
            self.blocks += 1;
            format!("'b{}", self.blocks)
        };
        self.labels.insert(c, label.clone());
        format!("{label}: ")
    }

    fn jump(&mut self, depth: usize, keyword: &str, c: Construct, body: &mut Vec<Stmt>) {
        let span = self.span_at(depth, 0);
        let label = if self.bare(c) {
            self.line(depth, &format!("{keyword};"));
            None
        } else {
            let label = self.labels.get(&c).cloned().unwrap_or_default();
            self.line(depth, &format!("{keyword} {label};"));
            label.strip_prefix('\'').map(str::to_owned)
        };
        body.push(if keyword == "break" {
            Stmt::Break { span, label }
        } else {
            Stmt::Continue { span, label }
        });
    }

    fn print(&mut self, stmts: &[LStmt], depth: usize, body: &mut Vec<Stmt>) {
        for s in stmts {
            match s {
                LStmt::Text(ins) => {
                    let span = self.span_at(depth, 0);
                    match self.stmt_of(*ins) {
                        Some((text, typed)) => {
                            match typed.stmt(span) {
                                Some(stmt) => body.push(stmt),
                                None => self.typed_ok = false,
                            }
                            self.line(depth, text);
                        }
                        None => {
                            self.typed_ok = false;
                            self.line(depth, "");
                        }
                    }
                }
                LStmt::If {
                    cond,
                    negated,
                    then,
                    els,
                } => {
                    // An arm emptied by a dropped jump goes second.
                    let (negated, then, els) = if then.is_empty() && !els.is_empty() {
                        (!*negated, els, then)
                    } else {
                        (*negated, then, els)
                    };
                    let not = if negated { "!" } else { "" };
                    let span = self.span_at(depth, 0);
                    let (text, cond) =
                        self.cond(*cond, self.span_at(depth, 3 + not.len()), negated);
                    self.line(depth, &format!("if {not}{text} {{"));
                    let mut then_body = Vec::new();
                    self.print(then, depth + 1, &mut then_body);
                    let mut else_body = Vec::new();
                    if !els.is_empty() {
                        self.line(depth, "} else {");
                        self.print(els, depth + 1, &mut else_body);
                    }
                    self.line(depth, "}");
                    if let Some(cond) = cond {
                        body.push(Stmt::If {
                            span,
                            cond,
                            then_body,
                            else_body,
                        });
                    }
                }
                LStmt::Loop(x, inner) => {
                    let label = self.label((true, *x));
                    let span = self.span_at(depth, label.len());
                    self.line(depth, &format!("{label}while true {{"));
                    self.stack.push((true, *x));
                    let mut loop_body = Vec::new();
                    self.print(inner, depth + 1, &mut loop_body);
                    self.stack.pop();
                    self.line(depth, "}");
                    body.push(Stmt::Loop {
                        span,
                        body: loop_body,
                        label: loop_label(&label),
                    });
                }
                LStmt::While {
                    head,
                    cond,
                    negated,
                    body: inner,
                } => {
                    let label = self.label((true, *head));
                    let not = if *negated { "!" } else { "" };
                    let span = self.span_at(depth, label.len());
                    let (text, cond) = self.cond(
                        *cond,
                        self.span_at(depth, label.len() + 6 + not.len()),
                        *negated,
                    );
                    self.line(depth, &format!("{label}while {not}{text} {{"));
                    self.stack.push((true, *head));
                    let mut loop_body = Vec::new();
                    self.print(inner, depth + 1, &mut loop_body);
                    self.stack.pop();
                    self.line(depth, "}");
                    if let Some(cond) = cond {
                        body.push(Stmt::While {
                            span,
                            cond,
                            body: loop_body,
                            label: loop_label(&label),
                        });
                    }
                }
                LStmt::Block(y, inner) => {
                    let label = self.label((false, *y));
                    let span = self.span_at(depth, 0);
                    self.line(depth, &format!("{label}{{"));
                    self.stack.push((false, *y));
                    let mut block_body = Vec::new();
                    self.print(inner, depth + 1, &mut block_body);
                    self.stack.pop();
                    self.line(depth, "}");
                    // A block takes a label: the parser refuses a bare `{`.
                    match loop_label(&label) {
                        Some(label) => body.push(Stmt::Block {
                            span,
                            label,
                            body: block_body,
                        }),
                        None => self.typed_ok = false,
                    }
                }
                LStmt::Break(c) => self.jump(depth, "break", *c, body),
                LStmt::Continue(x) => self.jump(depth, "continue", (true, *x), body),
                LStmt::Return(target) => {
                    let span = self.span_at(depth, 0);
                    let (text, target) = match *target {
                        TARGET_TRUE => ("return true;", Target::ReturnTrue),
                        TARGET_FALSE => ("return false;", Target::ReturnFalse),
                        _ => ("return error;", Target::Error),
                    };
                    self.line(depth, text);
                    body.push(Stmt::Return { span, target });
                }
            }
        }
    }
}

/// The label name in a `'name: ` prefix ([`LabelPrinter::label`]), if any.
fn loop_label(prefix: &str) -> Option<String> {
    prefix
        .strip_prefix('\'')
        .and_then(|p| p.strip_suffix(": "))
        .map(str::to_owned)
}

/// The labelled lift's body (see [`lift_bhav_structured_labelled`]) and its typed
/// statements, or `None`.
pub(super) fn lift_labelled(lifted: &[Option<LiftedIns>]) -> Option<(String, Option<Vec<Stmt>>)> {
    let edge = |t: u8| {
        if matches!(t, TARGET_ERROR..=TARGET_FALSE) {
            LEdge::Exit(t)
        } else {
            LEdge::Node(usize::from(t))
        }
    };
    let mut g = SplitGraph {
        orig: (0..lifted.len()).collect(),
        succ: lifted
            .iter()
            .map(|l| match l {
                Some(LiftedIns::Stmt { next, .. }) => vec![edge(*next)],
                Some(LiftedIns::Cond {
                    on_true, on_false, ..
                }) => vec![edge(*on_true), edge(*on_false)],
                None => Vec::new(),
            })
            .collect(),
    };
    if lifted.first()?.is_none() {
        return None;
    }
    g.make_reducible(LABELLED_MAX_NODES)?;
    let rpo = g.rpo();
    let dom = g.dominators(&rpo);
    let m = g.orig.len();
    let mut pos = vec![usize::MAX; m];
    for (i, &u) in rpo.iter().enumerate() {
        pos[u] = i;
    }
    // Each node's immediate dominator is its strict dominator with the most dominators.
    let mut kids = vec![Vec::new(); m];
    for &u in rpo.iter().skip(1) {
        let idom = dom[u]
            .iter()
            .copied()
            .filter(|&x| x != u)
            .max_by_key(|&x| dom[x].len())?;
        kids[idom].push(u);
    }
    let mut preds = vec![Vec::new(); m];
    let mut forward = vec![0usize; m];
    let mut back: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &u in &rpo {
        for v in g.nodes_after(u) {
            preds[v].push(u);
        }
        for e in &g.succ[u] {
            if let LEdge::Node(v) = *e {
                if pos[v] <= pos[u] {
                    back.entry(v).or_default().push(u);
                } else {
                    forward[v] += 1;
                }
            }
        }
    }
    // A primitive written as a statement (both branches the same) is one way in.
    for &u in &rpo {
        if let [LEdge::Node(v), LEdge::Node(w)] = g.succ[u][..]
            && v == w
            && pos[v] > pos[u]
            && matches!(
                lifted[g.orig[u]],
                Some(LiftedIns::Cond {
                    is_call: false,
                    stmt_form: Some(_),
                    ..
                })
            )
        {
            forward[v] -= 1;
        }
    }
    let mut target: Vec<bool> = forward.iter().map(|&c| c > 1).collect();
    // Each loop's natural loop: back from the sources of its back edges to the header.
    let mut loops = BTreeMap::new();
    for (&x, sources) in &back {
        let mut body = BTreeSet::from([x]);
        let mut stack = sources.clone();
        while let Some(u) = stack.pop() {
            if body.insert(u) {
                stack.extend(preds[u].iter().copied());
            }
        }
        for &k in &kids[x] {
            if !body.contains(&k) {
                target[k] = true;
            }
        }
        loops.insert(x, body);
    }
    let mut labeller = Labeller {
        g: &g,
        lifted,
        pos,
        kids,
        target,
        loops,
        ctx: Vec::new(),
        depth: 0,
    };
    let mut body = Vec::new();
    labeller.tree(0, &mut body)?;
    drop_tail_jumps(&mut body);
    let mut uses = BTreeMap::new();
    count_breaks(&body, &mut uses);
    let body = loop_forms(unwrap_blocks(body, &uses));
    let mut printer = LabelPrinter {
        lifted,
        stack: Vec::new(),
        named: BTreeSet::new(),
        labels: BTreeMap::new(),
        loops: 0,
        blocks: 0,
        out: String::new(),
        line: 1,
        typed_ok: true,
    };
    printer.find_named(&body);
    let mut stmts = Vec::new();
    printer.print(&body, 1, &mut stmts);
    let typed = printer.typed_ok.then_some(stmts);
    Some((printer.out, typed))
}
