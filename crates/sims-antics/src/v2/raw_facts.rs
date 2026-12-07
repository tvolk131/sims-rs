//! What a `raw { }` block does, read from its `.air` parse rather than its text: the passes
//! that must treat raw code specially (const-binding regions, `for … else`, text liveness) ask
//! here, so comments, strings, spacing and line breaks cannot mislead them.

use crate::ast::{Branches, Condition, PrimitiveCall, Stmt, Target};
use crate::v2::ast::RawCode;
use crate::v2::raw_code::tree_body;

/// Opcodes of the primitives that format text, which reads frame locals by number
/// (`$Local:N`): Dialog (36) and Add/Change Action String (50).
const TEXT_OPCODES: [u16; 2] = [36, 50];

/// Facts about one raw block. Code that not even the shape-only parse reads gets every fact but
/// the loop exits, which its tokens decide (the `.air` compiler reports the error later).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct RawFacts {
    /// It defines a label (`@x:` or bare `x:`).
    pub defines_label: bool,
    /// It declares a local (`let x`, `local x`).
    pub declares_local: bool,
    /// A branch target names a node by number (`4`, `raw(4)`), which depends on the layout.
    pub positional_target: bool,
    /// A branch target names a label (`-> true: @x`), which may sit outside the block.
    pub label_target: bool,
    /// A `break` outside every loop of the block, which leaves the loop the block sits in.
    pub breaks_enclosing_loop: bool,
    /// A `continue` outside every loop of the block, which jumps to the head of the loop the
    /// block sits in.
    pub continues_enclosing_loop: bool,
    /// A `break 'l` / `continue 'l` whose label no loop or block of the block carries: it
    /// jumps to a loop or block around the raw code, past whatever that code's exits must run.
    pub jumps_to_outer_label: bool,
    /// It runs a primitive that formats text.
    pub formats_text: bool,
}

impl RawFacts {
    /// A `break` or `continue` that exits the loop the block sits in.
    pub fn exits_enclosing_loop(&self) -> bool {
        self.breaks_enclosing_loop || self.continues_enclosing_loop || self.jumps_to_outer_label
    }

    /// A jump that may leave the code around the block: a `break` of the enclosing loop, or
    /// a branch to a label or a node number.
    pub fn may_jump_out(&self) -> bool {
        self.breaks_enclosing_loop
            || self.jumps_to_outer_label
            || self.label_target
            || self.positional_target
    }

    fn all() -> Self {
        Self {
            defines_label: true,
            declares_local: true,
            positional_target: true,
            label_target: true,
            breaks_enclosing_loop: true,
            continues_enclosing_loop: true,
            jumps_to_outer_label: true,
            formats_text: true,
        }
    }
}

/// The facts of raw `code`. `prelude` holds the `const` declarations of the names it uses; with
/// none, names where integers belong parse as 0 (the shape is right, the values are not).
pub(crate) fn raw_facts(code: &RawCode, prelude: Option<&str>) -> RawFacts {
    // A strict parse needs every name declared. When it fails (a local another raw block
    // declares, or code the `.air` compiler rejects later), the shape-only parse reads the
    // structure, with an undeclared name where an integer belongs read as 0. The one fact such
    // a value decides is a raw opcode, so an opcode spelled by a name counts as formatting text.
    let strict = prelude.and_then(|prelude| code.parse_after(prelude).ok());
    let exact = strict.is_some();
    let parsed = strict.or_else(|| code.lenient_after(prelude.unwrap_or("")).ok());
    match parsed.as_deref().and_then(tree_body) {
        Some(body) => {
            let mut facts = RawFacts::default();
            scan(body, 0, &mut Vec::new(), &mut facts);
            facts.formats_text |= !exact && opcode_by_name(prelude.unwrap_or(""), code);
            facts
        }
        None => {
            // The `.air` compiler reports the error. Until then only a loop exit is read from
            // the tokens: without a `break`, a `continue` or a branch (`->`, which may name a
            // node by number) the block cannot leave the loop it sits in. A shape-only parse
            // fails on a constant in a named position (`refresh(target: K)`), so this keeps such
            // a block usable in a `for ... else`.
            // Code that does not lex names no label: that fact is the only one left unset (the
            // refusal it drives would otherwise fire on every such block).
            let mut facts = RawFacts {
                jumps_to_outer_label: false,
                ..RawFacts::all()
            };
            if let Ok(tokens) = code.tokens() {
                use crate::lexer::TokenKind as T;
                let has = |pred: &dyn Fn(&T) -> bool| tokens.iter().any(|t| pred(&t.kind));
                facts.breaks_enclosing_loop =
                    has(&|k| matches!(k, T::Ident(w) if w == "break") || *k == T::Arrow);
                facts.continues_enclosing_loop =
                    has(&|k| matches!(k, T::Ident(w) if w == "continue") || *k == T::Arrow);
                // A label the code jumps to (`break 'l`) that it does not define (`'l:`).
                let defined: Vec<&str> = tokens
                    .windows(2)
                    .filter_map(|w| match (&w[0].kind, &w[1].kind) {
                        (T::LoopLabel(l), T::Colon) => Some(l.as_str()),
                        _ => None,
                    })
                    .collect();
                facts.jumps_to_outer_label = tokens.windows(2).any(|w| {
                    matches!(&w[0].kind, T::Ident(k) if k == "break" || k == "continue")
                        && matches!(&w[1].kind, T::LoopLabel(l) if !defined.contains(&l.as_str()))
                });
            }
            facts
        }
    }
}

/// A raw opcode spelled by a name that neither the prelude nor the block declares as a constant
/// (`op K (..)`, which the shape-only parse reads as 0), or code that does not lex.
fn opcode_by_name(prelude: &str, code: &RawCode) -> bool {
    use crate::lexer::TokenKind as T;
    let (Ok(declared), Ok(tokens)) = (crate::lexer::tokenize(prelude), code.tokens()) else {
        return true;
    };
    let declares = |tokens: &[crate::lexer::Token], name: &str| {
        tokens.windows(2).any(|w| {
            matches!(&w[0].kind, T::Ident(kw) if kw == "const")
                && matches!(&w[1].kind, T::Ident(n) if n == name)
        })
    };
    let is_const = |name: &str| declares(&declared, name) || declares(tokens, name);
    tokens.windows(2).any(|w| {
        matches!(&w[0].kind, T::Ident(op) if op == "op")
            && matches!(&w[1].kind, T::Ident(name) if !is_const(name))
    })
}

/// `labels`: the labels of the loops and blocks of the raw code around `stmts`.
fn scan<'a>(stmts: &'a [Stmt], loops: usize, labels: &mut Vec<&'a str>, facts: &mut RawFacts) {
    for s in stmts {
        match s {
            Stmt::Label { .. } => facts.defines_label = true,
            Stmt::Let { .. } => facts.declares_local = true,
            Stmt::RawOp {
                opcode, branches, ..
            } => {
                facts.formats_text |= TEXT_OPCODES.contains(opcode);
                note_branches(branches, facts);
            }
            Stmt::InlineRawOp { opcode, .. } => {
                facts.formats_text |= TEXT_OPCODES.contains(opcode);
            }
            Stmt::Primitive { prim, branches, .. } => {
                facts.formats_text |= prim_formats_text(prim);
                if let Some(b) = branches {
                    note_branches(b, facts);
                }
            }
            Stmt::Call { branches, .. } => {
                if let Some(b) = branches {
                    note_branches(b, facts);
                }
            }
            Stmt::Return { target, .. } => note_target(target, facts),
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                note_cond(cond, facts);
                scan(then_body, loops, labels, facts);
                scan(else_body, loops, labels, facts);
            }
            Stmt::While {
                cond, body, label, ..
            } => {
                note_cond(cond, facts);
                labels.extend(label.as_deref());
                scan(body, loops + 1, labels, facts);
                labels.truncate(labels.len() - usize::from(label.is_some()));
            }
            Stmt::Loop { body, label, .. } => {
                labels.extend(label.as_deref());
                scan(body, loops + 1, labels, facts);
                labels.truncate(labels.len() - usize::from(label.is_some()));
            }
            Stmt::Block { body, label, .. } => {
                labels.push(label);
                scan(body, loops, labels, facts);
                labels.pop();
            }
            Stmt::Break { label: None, .. } => facts.breaks_enclosing_loop |= loops == 0,
            Stmt::Continue { label: None, .. } => facts.continues_enclosing_loop |= loops == 0,
            Stmt::Break { label: Some(l), .. } | Stmt::Continue { label: Some(l), .. } => {
                facts.jumps_to_outer_label |= !labels.contains(&l.as_str());
            }
            Stmt::Assign { .. } | Stmt::Idle { .. } => {}
        }
    }
}

fn note_cond(cond: &Condition, facts: &mut RawFacts) {
    match cond {
        Condition::Primitive { prim, .. } => facts.formats_text |= prim_formats_text(prim),
        Condition::RawOp { opcode, .. } => facts.formats_text |= TEXT_OPCODES.contains(opcode),
        Condition::Not(inner) => note_cond(inner, facts),
        Condition::Compare { .. } | Condition::Call { .. } => {}
    }
}

fn note_branches(b: &Branches, facts: &mut RawFacts) {
    note_target(&b.on_true, facts);
    note_target(&b.on_false, facts);
}

fn note_target(t: &Target, facts: &mut RawFacts) {
    facts.positional_target |= matches!(t, Target::Node(_) | Target::Raw(_));
    facts.label_target |= matches!(t, Target::Label(_));
}

fn prim_formats_text(prim: &PrimitiveCall) -> bool {
    matches!(
        prim,
        PrimitiveCall::Dialog { .. } | PrimitiveCall::ActionString { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::raw_facts;
    use crate::v2::ast::RawCode;

    #[test]
    fn facts_follow_the_parse_not_the_text() {
        let f = raw_facts(
            &RawCode::from("// let x; break; dialog(\ntemp[0] := 1; /* @a: */"),
            None,
        );
        assert!(!f.declares_local && !f.exits_enclosing_loop() && !f.defines_label);
        assert!(!f.formats_text && !f.positional_target);
        let f = raw_facts(&RawCode::from("while true { temp[0] := 1; break; }"), None);
        assert!(!f.exits_enclosing_loop());
        let f = raw_facts(&RawCode::from("if temp[0] == 1 { continue; }"), None);
        assert!(f.exits_enclosing_loop());
        let f = raw_facts(&RawCode::from("action_string (301, 1);"), None);
        assert!(f.formats_text);
        let f = raw_facts(&RawCode::from("op 50 (0, 0, 0, 0, 0, 0, 0, 0);"), None);
        assert!(f.formats_text);
        let f = raw_facts(
            &RawCode::from("random(temp[0], 2) ->\n true: 3, false: done;\n done: local x;"),
            None,
        );
        assert!(f.positional_target && f.defines_label && f.declares_local);
        let f = raw_facts(
            &RawCode::from("temp[0] := K; animate(clip: K, table: 0, events: 0);"),
            None,
        );
        assert!(!f.positional_target, "a lenient parse reads constants as 0");
        assert!(
            raw_facts(&RawCode::from("temp[0] :="), None).defines_label,
            "unparsed code has every fact"
        );
        let f = raw_facts(
            &RawCode::from("op TextOp (45, 1, 0, 0, 1, 0, 0, 0);"),
            Some(""),
        );
        assert!(
            f.formats_text,
            "an opcode spelled by an undeclared name may format text"
        );
        let f = raw_facts(
            &RawCode::from("op TextOp (45, 1, 0, 0, 1, 0, 0, 0);"),
            Some("const TextOp = 45;\n"),
        );
        assert!(!f.formats_text, "a declared opcode is read");
        let f = raw_facts(
            &RawCode::from("op TextOp (45, 1, 0, 0, 1, 0, 0, 0); temp[0] := bcon[Missing:0];"),
            Some("const TextOp = 45;\n"),
        );
        assert!(
            !f.formats_text,
            "a declared opcode is read by the shape-only parse too"
        );
    }
}
