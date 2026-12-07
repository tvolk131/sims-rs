//! Branch line units and the symbols a constant-branch rewrite may use.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BranchConstKind {
    Int,
    Bool,
    Str,
    Path,
    CapField,
    Ident,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BranchUnitKind {
    Const(BranchConstKind),
    Other,
}

#[derive(Clone, Debug)]
pub(super) struct BranchUnit {
    pub(super) range: std::ops::Range<usize>,
    pub(super) kind: BranchUnitKind,
}

/// Tokenizes one v2 source line into byte spans grouped into atomic compile-time operands
/// (`-Int`, `A::B(::C)*`, `Upper.field`, literals, identifiers, multi-char punctuation).
/// Returns `None` if the line contains a comment (`//` or `/*`), an unterminated string, or
/// a `raw {` opener outside string literals.
pub(super) fn branch_line_units(line: &str) -> Option<Vec<BranchUnit>> {
    let b = line.as_bytes();
    let n = b.len();
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum RawKind {
        Int,
        Str,
        Ident,
        Label,
        Punct,
    }
    let mut raw: Vec<(std::ops::Range<usize>, RawKind)> = Vec::new();
    let mut i = 0;
    while i < n {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'/' && b.get(i + 1).is_some_and(|&x| x == b'/' || x == b'*') {
            return None;
        }
        let from = i;
        if c == b'"' {
            i += 1;
            while i < n && b[i] != b'"' {
                if b[i] == b'\\' {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if i >= n {
                return None;
            }
            i += 1;
            raw.push((from..i, RawKind::Str));
        } else if c == b'\''
            && b.get(i + 1)
                .is_some_and(|x| x.is_ascii_alphabetic() || *x == b'_')
        {
            i += 2;
            while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            raw.push((from..i, RawKind::Label));
        } else if c.is_ascii_digit() {
            if c == b'0' && b.get(i + 1).is_some_and(|&x| x == b'x' || x == b'X') {
                i += 2;
                while i < n && (b[i].is_ascii_hexdigit() || b[i] == b'_') {
                    i += 1;
                }
            } else {
                while i < n && (b[i].is_ascii_digit() || b[i] == b'_') {
                    i += 1;
                }
            }
            raw.push((from..i, RawKind::Int));
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            raw.push((from..i, RawKind::Ident));
        } else {
            let three = b.get(i..i + 3);
            let two = b.get(i..i + 2);
            let step = if matches!(three, Some(b"..=")) {
                3
            } else if matches!(
                two,
                Some(
                    b"::"
                        | b"->"
                        | b"=>"
                        | b"<="
                        | b">="
                        | b"=="
                        | b"!="
                        | b"&&"
                        | b"||"
                        | b"+="
                        | b"-="
                        | b"*="
                        | b"/="
                        | b"%="
                        | b"&="
                        | b"|="
                        | b"^="
                        | b"<<"
                        | b">>"
                        | b".."
                        | b"#["
                )
            ) {
                2
            } else {
                line[i..].chars().next().map_or(1, char::len_utf8)
            };
            i += step;
            raw.push((from..i, RawKind::Punct));
        }
    }
    if raw
        .windows(2)
        .any(|w| &line[w[0].0.clone()] == "raw" && &line[w[1].0.clone()] == "{")
    {
        return None;
    }

    let mut out: Vec<BranchUnit> = Vec::with_capacity(raw.len());
    let mut k = 0;
    while k < raw.len() {
        let (ref r, rk) = raw[k];
        let tok = &line[r.clone()];
        if rk == RawKind::Punct
            && tok == "-"
            && raw.get(k + 1).is_some_and(|(_, nk)| *nk == RawKind::Int)
        {
            let prev_is_operand = out.last().is_some_and(|u| {
                let pt = &line[u.range.clone()];
                matches!(u.kind, BranchUnitKind::Const(_)) || matches!(pt, ")" | "]" | "@")
            });
            if !prev_is_operand {
                out.push(BranchUnit {
                    range: r.start..raw[k + 1].0.end,
                    kind: BranchUnitKind::Const(BranchConstKind::Int),
                });
                k += 2;
                continue;
            }
        }
        if rk == RawKind::Ident
            && raw
                .get(k + 1)
                .is_some_and(|(nr, _)| &line[nr.clone()] == "::")
            && raw.get(k + 2).is_some_and(|(_, nk)| *nk == RawKind::Ident)
        {
            let mut end_idx = k + 2;
            while raw
                .get(end_idx + 1)
                .is_some_and(|(nr, _)| &line[nr.clone()] == "::")
                && raw
                    .get(end_idx + 2)
                    .is_some_and(|(_, nk)| *nk == RawKind::Ident)
            {
                end_idx += 2;
            }
            out.push(BranchUnit {
                range: r.start..raw[end_idx].0.end,
                kind: BranchUnitKind::Const(BranchConstKind::Path),
            });
            k = end_idx + 1;
            continue;
        }
        if rk == RawKind::Ident
            && tok.starts_with(|c: char| c.is_ascii_uppercase())
            && raw
                .get(k + 1)
                .is_some_and(|(nr, _)| &line[nr.clone()] == ".")
            && raw.get(k + 2).is_some_and(|(_, nk)| *nk == RawKind::Ident)
            && !raw
                .get(k + 3)
                .is_some_and(|(nr, _)| &line[nr.clone()] == "(")
        {
            out.push(BranchUnit {
                range: r.start..raw[k + 2].0.end,
                kind: BranchUnitKind::Const(BranchConstKind::CapField),
            });
            k += 3;
            continue;
        }
        let kind = match rk {
            RawKind::Int => BranchUnitKind::Const(BranchConstKind::Int),
            RawKind::Str => BranchUnitKind::Const(BranchConstKind::Str),
            RawKind::Ident if matches!(tok, "true" | "false") => {
                BranchUnitKind::Const(BranchConstKind::Bool)
            }
            RawKind::Ident
                if matches!(
                    tok,
                    "return"
                        | "if"
                        | "else"
                        | "while"
                        | "loop"
                        | "for"
                        | "match"
                        | "in"
                        | "as"
                        | "let"
                        | "const"
                        | "break"
                        | "continue"
                        | "defer"
                        | "repeat"
                        | "with"
                        | "fn"
                        | "pub"
                        | "use"
                        | "raw"
                        | "animate"
                ) =>
            {
                BranchUnitKind::Other
            }
            RawKind::Ident => BranchUnitKind::Const(BranchConstKind::Ident),
            RawKind::Label | RawKind::Punct => BranchUnitKind::Other,
        };
        out.push(BranchUnit {
            range: r.clone(),
            kind,
        });
        k += 1;
    }
    Some(out)
}

/// File-wide identifier and parsed-statement inventory for [`inline_selector_spellings`].
pub(super) struct BranchSymbols {
    declared_consts: BTreeSet<String>,
    declared_locals: BTreeSet<String>,
    /// `#[slot(N)] state name` slots whose field `name` is never referenced as `.name` in the
    /// file, so `lint` relies on literal `attr[N]` tokens to keep the state declaration used.
    pub(super) unreferenced_state_slots: BTreeSet<i64>,
    /// 1-based start lines of parsed `V2Stmt::If` statements (excludes comments, strings, raw).
    pub(super) if_lines: BTreeSet<usize>,
    /// 1-based start lines of parsed `V2Stmt::Match` statements (excludes comments, strings, raw).
    pub(super) match_lines: BTreeSet<usize>,
}

impl BranchSymbols {
    pub(super) fn collect(text: &str) -> Option<Self> {
        use sims_antics::v2::ast::{GuardBody, GuardDecl, ObjectMember, V2Item, V2Stmt};
        use sims_antics::v2::lexer::{TokenKind, tokenize};
        use sims_antics::v2::parser::parse_v2_file;

        let ast = parse_v2_file(text).ok()?;
        let tokens = tokenize(text).ok()?;
        let mut field_uses = BTreeSet::new();
        for (i, t) in tokens.iter().enumerate() {
            if let TokenKind::Ident(n) = &t.kind
                && i > 0
                && tokens[i - 1].kind == TokenKind::Dot
            {
                field_uses.insert(n.clone());
            }
        }

        let mut declared_consts = BTreeSet::new();
        let mut declared_locals = BTreeSet::new();
        let mut unreferenced_state_slots = BTreeSet::new();
        let mut if_lines = BTreeSet::new();
        let mut match_lines = BTreeSet::new();

        fn collect_stmts(
            stmts: &[V2Stmt],
            locals: &mut BTreeSet<String>,
            if_lines: &mut BTreeSet<usize>,
            match_lines: &mut BTreeSet<usize>,
        ) {
            for s in stmts {
                match s {
                    V2Stmt::Let { .. }
                    | V2Stmt::LetSome { .. }
                    | V2Stmt::LetUninit { .. }
                    | V2Stmt::IfLetSome { .. }
                    | V2Stmt::ForEach { .. } => {
                        locals.extend(s.binding_names().cloned());
                    }
                    V2Stmt::Expr { expr, .. } => {
                        fn collect_closure_params(
                            e: &sims_antics::v2::ast::V2Expr,
                            locals: &mut BTreeSet<String>,
                        ) {
                            match e {
                                sims_antics::v2::ast::V2Expr::Closure { param, .. } => {
                                    locals.insert(param.clone());
                                }
                                sims_antics::v2::ast::V2Expr::Call { callee, args, .. } => {
                                    collect_closure_params(callee, locals);
                                    for a in args {
                                        collect_closure_params(&a.value, locals);
                                    }
                                }
                                sims_antics::v2::ast::V2Expr::MethodCall {
                                    receiver, args, ..
                                } => {
                                    collect_closure_params(receiver, locals);
                                    for a in args {
                                        collect_closure_params(&a.value, locals);
                                    }
                                }
                                sims_antics::v2::ast::V2Expr::Unary { inner, .. }
                                | sims_antics::v2::ast::V2Expr::Unsafe { inner, .. }
                                | sims_antics::v2::ast::V2Expr::Try { inner, .. } => {
                                    collect_closure_params(inner, locals);
                                }
                                _ => {}
                            }
                        }
                        collect_closure_params(expr, locals);
                    }
                    V2Stmt::If { span, .. } => {
                        if_lines.insert(span.line);
                    }
                    V2Stmt::Match { span, .. } => {
                        match_lines.insert(span.line);
                    }
                    _ => {}
                }
                for body in sims_antics::v2::specialize::stmt_bodies(s) {
                    collect_stmts(body, locals, if_lines, match_lines);
                }
            }
        }

        fn add_members(
            members: &[ObjectMember],
            declared_consts: &mut BTreeSet<String>,
            declared_locals: &mut BTreeSet<String>,
            if_lines: &mut BTreeSet<usize>,
            match_lines: &mut BTreeSet<usize>,
        ) {
            for m in members {
                match m {
                    ObjectMember::Const(c) => {
                        declared_consts.insert(c.name.clone());
                    }
                    ObjectMember::Sound(s) => {
                        declared_consts.insert(s.name.clone());
                    }
                    ObjectMember::Slot(s) => {
                        declared_consts.insert(s.name.clone());
                    }
                    ObjectMember::Param(p) => {
                        declared_consts.insert(p.name.clone());
                    }
                    ObjectMember::ParamAssign(pa) => {
                        declared_consts.insert(pa.name.clone());
                    }
                    ObjectMember::Strings(s) => {
                        declared_consts.insert(s.name.clone());
                        if let Some(l) = &s.label {
                            declared_consts.insert(l.clone());
                        }
                    }
                    ObjectMember::Bcon(b) => {
                        declared_consts.insert(b.name.clone());
                    }
                    ObjectMember::ExternBcon(b) => {
                        declared_consts.insert(b.name.clone());
                    }
                    ObjectMember::Fn(f) => {
                        for p in &f.params {
                            declared_locals.insert(p.name.clone());
                        }
                        collect_stmts(&f.body, declared_locals, if_lines, match_lines);
                    }
                    ObjectMember::Tree(t) => {
                        for p in &t.params {
                            declared_locals.insert(p.name.clone());
                        }
                        collect_stmts(&t.body, declared_locals, if_lines, match_lines);
                    }
                    ObjectMember::ImplObject(imp) => {
                        for b in &imp.hooks {
                            collect_stmts(&b.body, declared_locals, if_lines, match_lines);
                        }
                    }
                    ObjectMember::Functional(f) => {
                        for p in &f.params {
                            declared_locals.insert(p.name.clone());
                        }
                        if let Some(GuardDecl {
                            kind: GuardBody::Block(body),
                            ..
                        }) = &f.guard
                        {
                            collect_stmts(body, declared_locals, if_lines, match_lines);
                        }
                        collect_stmts(&f.body, declared_locals, if_lines, match_lines);
                    }
                    ObjectMember::Interaction(i) => {
                        if let Some(GuardDecl {
                            kind: GuardBody::Block(body),
                            ..
                        }) = &i.guard
                        {
                            collect_stmts(body, declared_locals, if_lines, match_lines);
                        }
                        collect_stmts(&i.run_body, declared_locals, if_lines, match_lines);
                    }
                    _ => {}
                }
            }
        }

        for item in &ast.items {
            match item {
                V2Item::Const(c) => {
                    declared_consts.insert(c.name.clone());
                }
                V2Item::ExternBcon(b) => {
                    declared_consts.insert(b.name.clone());
                }
                V2Item::Fn(f) => {
                    for p in &f.params {
                        declared_locals.insert(p.name.clone());
                    }
                    collect_stmts(
                        &f.body,
                        &mut declared_locals,
                        &mut if_lines,
                        &mut match_lines,
                    );
                }
                V2Item::Object(o) => {
                    for m in &o.members {
                        if let ObjectMember::State(s) = m
                            && !s.name.starts_with('_')
                            && !field_uses.contains(&s.name)
                            && let Some((_, slot)) = s.slot
                        {
                            unreferenced_state_slots.insert(i64::from(slot));
                        }
                    }
                    add_members(
                        &o.members,
                        &mut declared_consts,
                        &mut declared_locals,
                        &mut if_lines,
                        &mut match_lines,
                    );
                }
                V2Item::Template(t) => {
                    add_members(
                        &t.members,
                        &mut declared_consts,
                        &mut declared_locals,
                        &mut if_lines,
                        &mut match_lines,
                    );
                }
                _ => {}
            }
        }

        Some(Self {
            declared_consts,
            declared_locals,
            unreferenced_state_slots,
            if_lines,
            match_lines,
        })
    }

    pub(super) fn is_const_ident(&self, name: &str) -> bool {
        const NON_CONST: &[&str] = &[
            "error",
            "me",
            "sim",
            "stack_obj",
            "temp",
            "local",
            "param",
            "global",
            "self",
            "world",
            "neighbor",
            "return",
            "break",
            "continue",
            "if",
            "else",
            "match",
            "while",
            "loop",
            "for",
            "let",
            "const",
            "raw",
            "defer",
            "panic",
            "None",
            "Some",
            "Ok",
            "Err",
            "in",
            "as",
            "fn",
            "pub",
            "use",
            "repeat",
            "with",
            "animate",
            "dead_nodes",
        ];
        if NON_CONST.contains(&name) || self.declared_locals.contains(name) {
            return false;
        }
        self.declared_consts.contains(name)
            || (name.len() >= 2
                && name
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                && name.chars().any(|c| c.is_ascii_uppercase()))
    }
}
