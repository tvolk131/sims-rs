//! The lowered `.air` of one object as the `.air` backend reads it: a typed module, not one
//! text to lex and parse again.
//!
//! The lowering builds the object's `BCON` and `STR#` tables as [`crate::ast`] declarations
//! and each tree as a typed header and the MIR body the backend finishes ([`AirTree`]).
//! [`AirModule::to_ast`] hands the backend the [`crate::ast::Module`] those give: the tables as
//! built, and each tree's [`crate::ast::TreeDecl`] built from its header fields and its MIR
//! instructions' typed forms ([`AirTree::decl`]), on the lines it holds in [`AirModule::text`].
//! A tree outside that path (a raw node graph's body) is parsed from its own text, once per distinct text across the process ([`crate::text_memo`]). That
//! is the module the whole text parses to, spans included ([`AirModule::to_ast`] checks the one
//! assumption that rests on), so a build is byte for byte the build of the text.
//!
//! [`AirModule::text`] prints the module for `sims-antics expand` and the diagnostics that
//! show `.air`; the compile path never prints it, except to report an error exactly as the
//! whole text's parse words it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::ast::{BconDecl, Item, Module, Stmt, StrDecl, TreeDecl};
use crate::error::{Result, Span};

use super::air_text::escape_str;
use super::air_tree::{AirTree, HeaderField};

/// One tree's frame as `.air` allocates it ([`AirModule::tree_frames`]): named locals take
/// the slots after the highest one the body names by number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AirTreeFrame {
    pub id: u16,
    pub label: String,
    /// The header's `args: N`, if it has one.
    pub args: Option<u8>,
    /// The slots the body names by number (`local[N]`).
    pub explicit: BTreeSet<usize>,
    /// The body's `let` / `local` names, in declaration order.
    pub lets: Vec<String>,
}

/// The lowered `.air` of one object ([`super::ExpandedV2Object::air`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AirModule {
    /// The leading comment lines and the blank line after them: text only, no item.
    preamble: String,
    units: Vec<AirUnit>,
}

/// One item of an [`AirModule`], in text order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum AirUnit {
    /// A `BCON` table: every entry named (`bcon ID "Label" { name = value, .. }`) or none
    /// (`bcon ID "Label" = [..];`). Its spans are set by [`AirModule::to_ast`].
    Bcon(BconDecl),
    /// A `STR#` table, every entry named. Its spans are set by [`AirModule::to_ast`].
    Str(StrDecl),
    /// A tree the lowering built.
    Tree(AirTree),
}

impl AirModule {
    /// A module that starts with the comment lines `preamble` (each ending in a newline).
    pub(super) fn new(preamble: String) -> Self {
        Self {
            preamble,
            units: Vec::new(),
        }
    }

    /// Adds a `BCON` table whose entries are all named.
    pub(super) fn push_named_bcon(&mut self, id: u16, label: String, entries: Vec<(String, i16)>) {
        let (names, values) = entries.into_iter().map(|(n, v)| (Some(n), v)).unzip();
        self.units.push(AirUnit::Bcon(BconDecl {
            span: Span::default(),
            id,
            label,
            flags: 0,
            values,
            entry_names: names,
        }));
    }

    /// Adds a `BCON` table of unnamed entries (addressed by number).
    pub(super) fn push_list_bcon(&mut self, id: u16, label: String, values: Vec<i16>) {
        self.units.push(AirUnit::Bcon(BconDecl {
            span: Span::default(),
            id,
            label,
            flags: 0,
            entry_names: vec![None; values.len()],
            values,
        }));
    }

    /// Adds a `STR#` table of named entries (`(name, text)`).
    pub(super) fn push_str(
        &mut self,
        id: u16,
        label: String,
        mac_resource: bool,
        entries: impl IntoIterator<Item = (String, String)>,
    ) {
        self.units.push(AirUnit::Str(StrDecl {
            span: Span::default(),
            id,
            label,
            mac_resource,
            entries: entries
                .into_iter()
                .map(|(name, text)| crate::ast::StrEntryDecl {
                    span: Span::default(),
                    name: Some(name),
                    text,
                    comment: String::new(),
                })
                .collect(),
        }));
    }

    /// Adds the trees `trees` wrote, in order.
    pub(super) fn push_trees(&mut self, trees: AirTrees) {
        self.units.extend(trees.0);
    }

    /// Drops the `locals: N` field from every `tree` header (not an `interaction`'s), so a
    /// build gives each tree the frame its body needs, and returns the count each declared.
    ///
    /// `None` (leaving the module as it was) where a `tree` header has `min_locals: N` too:
    /// the lifter's trial build then reports nothing for the object, as it always has.
    pub fn take_tree_locals(&mut self) -> Option<BTreeMap<u16, u16>> {
        let trees = || {
            self.units.iter().filter_map(|u| match u {
                AirUnit::Tree(tree) if !tree.head.interaction => Some(tree),
                _ => None,
            })
        };
        if trees().any(|tree| {
            tree.head
                .fields
                .iter()
                .any(|f| matches!(f, HeaderField::MinLocals(_)))
        }) {
            return None;
        }
        let mut declared = BTreeMap::new();
        for unit in &mut self.units {
            let AirUnit::Tree(tree) = unit else { continue };
            if tree.head.interaction {
                continue;
            }
            if let Some(at) = tree
                .head
                .fields
                .iter()
                .position(|f| matches!(f, HeaderField::Locals(_)))
                && let HeaderField::Locals(n) = tree.head.fields.remove(at)
            {
                declared.insert(tree.head.id, n);
            }
        }
        Some(declared)
    }

    /// Each tree's frame as `.air` allocates it: the slots its body names by number and its
    /// named locals in declaration order ([`Self::to_ast`]'s trees).
    ///
    /// Runs on the deep stack, like [`Self::to_ast`]: the usage scan, and dropping the module,
    /// recurse as deep as a tree nests.
    pub fn tree_frames(&self) -> Result<Vec<AirTreeFrame>> {
        crate::deep_stack::run(|| {
            let module = self.to_ast()?;
            Ok(module
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Tree(tree) => Some(tree),
                    _ => None,
                })
                .map(|tree| {
                    let usage = crate::lower::air_local_usage(&tree.body);
                    AirTreeFrame {
                        id: tree.id,
                        label: tree.label.clone(),
                        args: tree.header.args,
                        explicit: usage.explicit,
                        lets: usage.lets,
                    }
                })
                .collect())
        })
    }

    /// The module as `.air` text, as `sims-antics expand` prints it.
    pub fn text(&self) -> String {
        let mut out = self.preamble.clone();
        for unit in &self.units {
            match unit {
                AirUnit::Bcon(b)
                    if b.entry_names.iter().all(Option::is_some) && !b.values.is_empty() =>
                {
                    let _ = writeln!(out, "bcon {} \"{}\" {{", b.id, escape_str(&b.label));
                    for (name, value) in b.entry_names.iter().zip(&b.values) {
                        let name = name.as_deref().unwrap_or_default();
                        let _ = writeln!(out, "    {name} = {value},");
                    }
                    out.push_str("}\n\n");
                }
                AirUnit::Bcon(b) => {
                    let values: Vec<String> = b.values.iter().map(i16::to_string).collect();
                    let _ = writeln!(
                        out,
                        "bcon {} \"{}\" = [{}];\n",
                        b.id,
                        escape_str(&b.label),
                        values.join(", ")
                    );
                }
                AirUnit::Str(s) => {
                    let form = if s.mac_resource { " mac_resource" } else { "" };
                    let _ = writeln!(out, "str {} \"{}\"{form} {{", s.id, escape_str(&s.label));
                    for e in &s.entries {
                        let name = e.name.as_deref().unwrap_or_default();
                        let _ = writeln!(out, "    {name} = \"{}\",", escape_str(&e.text));
                    }
                    out.push_str("}\n\n");
                }
                AirUnit::Tree(tree) => tree.write_text(&mut out),
            }
        }
        out
    }

    /// The [`Module`] [`Self::text`] parses to, built without parsing it: the tables as built,
    /// each tree from its header and MIR body, or parsed from its own text (shared, see the
    /// module docs). When a tree does not parse, or a table holds a name `.air` would not read
    /// back as one identifier, this parses the whole text instead, so the error (or result) is
    /// the text's own.
    ///
    /// Runs on the deep stack, like the parser: copying a tree's statements and shifting their
    /// spans recurse as deep as the tree nests.
    pub fn to_ast(&self) -> Result<Module> {
        crate::deep_stack::run(|| {
            self.typed_ast()
                .map_or_else(|| crate::parser::parse_module(&self.text()), Ok)
        })
    }

    /// [`Self::to_ast`] without the fallback: `None` where it would parse the whole text.
    ///
    /// A unit's text lexes alone as it does inside the whole text only when the text before it
    /// ends a line with nothing left open, so the preamble must be comments and blank lines
    /// ending in a newline. A tree's text ends in its blank line; a comment or string its body
    /// leaves open fails the tree's own parse, and a MIR body's lines lex alone
    /// ([`crate::v2::mir::body_ast`]).
    fn typed_ast(&self) -> Option<Module> {
        if !ends_a_line(&self.preamble)
            || !crate::lexer::tokenize_shared(&self.preamble).is_ok_and(|t| t.len() == 1)
        {
            return None;
        }
        let mut line = 1 + newlines(&self.preamble);
        let mut items = Vec::with_capacity(self.units.len());
        for unit in &self.units {
            match unit {
                AirUnit::Bcon(b) => {
                    let named = b.entry_names.iter().all(Option::is_some) && !b.values.is_empty();
                    if named && !b.entry_names.iter().flatten().all(|n| is_air_ident(n)) {
                        return None;
                    }
                    items.push(Item::Bcon(BconDecl {
                        span: Span::new(line, 1),
                        ..b.clone()
                    }));
                    line += if named { b.values.len() + 3 } else { 2 };
                }
                AirUnit::Str(s) => {
                    if !s
                        .entries
                        .iter()
                        .all(|e| e.name.as_deref().is_some_and(is_air_ident))
                    {
                        return None;
                    }
                    let mut decl = StrDecl {
                        span: Span::new(line, 1),
                        ..s.clone()
                    };
                    for (i, e) in decl.entries.iter_mut().enumerate() {
                        e.span = Span::new(line + 1 + i, 5);
                    }
                    items.push(Item::Str(decl));
                    line += s.entries.len() + 3;
                }
                AirUnit::Tree(tree) => match tree.decl(line) {
                    Some((decl, lines)) => {
                        items.push(Item::Tree(decl));
                        line += lines;
                    }
                    None => {
                        let text = tree.text();
                        items.push(Item::Tree(parse_tree_text(&text, line)?));
                        line += newlines(&text);
                    }
                },
            }
        }
        Some(Module { items })
    }
}

/// The trees an object's lowering writes, in order.
#[derive(Debug, Default)]
pub(crate) struct AirTrees(Vec<AirUnit>);

impl AirTrees {
    /// Adds a tree the lowering built.
    pub(super) fn push(&mut self, tree: AirTree) {
        self.0.push(AirUnit::Tree(tree));
    }

    /// The one tree written, if exactly one was.
    pub(super) fn into_single(self) -> Option<AirTree> {
        let mut units = self.0;
        match (units.pop(), units.is_empty()) {
            (Some(AirUnit::Tree(tree)), true) => Some(tree),
            _ => None,
        }
    }
}

/// Whether `text` is empty or ends in a newline: the next unit starts a line.
fn ends_a_line(text: &str) -> bool {
    text.is_empty() || text.ends_with('\n')
}

fn newlines(text: &str) -> usize {
    text.bytes().filter(|&b| b == b'\n').count()
}

/// Whether `name` lexes as the one `.air` identifier `name`.
fn is_air_ident(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The tree `text` (one tree's whole text) parses to with its first line at `line`, or `None`
/// when it is not exactly one tree that parses. Such a text lexes to the same tokens inside the
/// whole text: it starts a line after a unit that lexed, and no comment or string of it runs on
/// past its end. Parsed once per distinct text across the process
/// ([`crate::parser::parse_module_shared`]).
fn parse_tree_text(text: &str, line: usize) -> Option<TreeDecl> {
    let module = crate::parser::parse_module_shared(text).ok()?;
    let [Item::Tree(tree)] = module.items.as_slice() else {
        return None;
    };
    let mut tree = tree.clone();
    shift_tree(&mut tree, line - 1);
    Some(tree)
}

/// Moves every span of `tree` down `by` lines.
fn shift_tree(tree: &mut TreeDecl, by: usize) {
    tree.span.line += by;
    shift_stmts(&mut tree.body, by);
}

fn shift_stmts(stmts: &mut [Stmt], by: usize) {
    for stmt in stmts {
        match stmt {
            Stmt::Label { span, .. }
            | Stmt::Let { span, .. }
            | Stmt::RawOp { span, .. }
            | Stmt::InlineRawOp { span, .. }
            | Stmt::Primitive { span, .. }
            | Stmt::Call { span, .. }
            | Stmt::Assign { span, .. }
            | Stmt::Idle { span, .. }
            | Stmt::Break { span, .. }
            | Stmt::Continue { span, .. }
            | Stmt::Return { span, .. } => span.line += by,
            Stmt::If {
                span,
                cond,
                then_body,
                else_body,
            } => {
                span.line += by;
                shift_cond(cond, by);
                shift_stmts(then_body, by);
                shift_stmts(else_body, by);
            }
            Stmt::While {
                span, cond, body, ..
            } => {
                span.line += by;
                shift_cond(cond, by);
                shift_stmts(body, by);
            }
            Stmt::Loop { span, body, .. } | Stmt::Block { span, body, .. } => {
                span.line += by;
                shift_stmts(body, by);
            }
        }
    }
}

fn shift_cond(cond: &mut crate::ast::Condition, by: usize) {
    use crate::ast::Condition as C;
    match cond {
        C::Compare { span, .. }
        | C::Call { span, .. }
        | C::Primitive { span, .. }
        | C::RawOp { span, .. } => span.line += by,
        C::Not(inner) => shift_cond(inner, by),
    }
}

#[cfg(test)]
mod tests {
    use super::super::air_tree::{HeaderField, TreeHead};
    use super::*;
    use crate::node_order::DeadNode;
    use crate::v2::mir::Finished;

    /// A built tree: `head` over the finished body `body` (MIR nodes where the MIR reads it).
    fn built(head: TreeHead, body: &str) -> AirTree {
        AirTree {
            head,
            body: Finished::from_text(body.to_owned()),
        }
    }

    /// Checks that `tree` builds its declaration from its header and nodes (when `typed`) and
    /// that the module holding it is the one its text parses to.
    fn check_tree(tree: AirTree, typed: bool) {
        let text = tree.text();
        let decl = tree.decl(4);
        assert_eq!(decl.is_some(), typed, "{text}");
        if let Some((decl, lines)) = decl {
            assert_eq!(Some(decl), parse_tree_text(&text, 4), "{text}");
            assert_eq!(lines, newlines(&text), "{text}");
        }
        let mut m = AirModule::new("// c\n\n".to_owned());
        m.push_named_bcon(4096, "T".to_owned(), vec![("k".to_owned(), 7)]);
        let mut trees = AirTrees::default();
        trees.push(tree);
        trees.push(built(
            TreeHead::tree(4097, "After", Vec::new()),
            "    return true;\n",
        ));
        m.push_trees(trees);
        assert_eq!(m.to_ast(), crate::parser::parse_module(&m.text()), "{text}");
    }

    /// Built trees of every MIR shape, header field and layout give the declaration their text
    /// parses to, spans included.
    #[test]
    fn built_trees_are_the_parse_of_their_text() {
        let mir = "    let x = 1;\n    if x == 1 {\n        x := 2;\n    } else if x != 3 {\n        \
                   x := 4;\n    } else {\n        x := 5;\n    }\n    while x != 9 {\n        \
                   x += 1;\n    }\n    'outer: while true {\n        'inner: {\n            \
                   break 'inner;\n        }\n        break 'outer;\n    }\n    return true;\n";
        assert!(matches!(
            Finished::from_text(mir.to_owned()),
            Finished::Mir(_)
        ));
        let all_fields = vec![
            HeaderField::Args(2),
            HeaderField::Locals(3),
            HeaderField::MinLocals(1),
            HeaderField::Format(0x8001),
            HeaderField::Revision(70_000),
            HeaderField::Kind(4),
            HeaderField::ShareTails,
            HeaderField::DeadFalse,
            HeaderField::LoopDraws,
            HeaderField::KeepLayout,
            HeaderField::Packed,
            HeaderField::NodeOrder(vec![1, 0]),
            HeaderField::DeadNodes(vec![DeadNode {
                at: 3,
                opcode: 2,
                operands: [1, 2, 3, 4, 5, 6, 7, 8],
                on_true: 0xfd,
                on_false: 4,
            }]),
            HeaderField::NarrowCallees(vec![4100, 4101]),
            HeaderField::NoTrailingReturn,
        ];
        check_tree(built(TreeHead::tree(4096, "Main", Vec::new()), mir), true);
        check_tree(built(TreeHead::tree(4096, "Main", all_fields), mir), true);
        check_tree(
            built(
                TreeHead {
                    interaction: true,
                    ..TreeHead::tree(4096, "Go # //", vec![HeaderField::MinLocals(2)])
                },
                mir,
            ),
            true,
        );
        // A node label on an instruction, no body (an `empty` tree), and constants that later
        // lines read.
        check_tree(
            built(
                TreeHead::tree(4096, "Node", Vec::new()),
                "    @n0: return true;\n",
            ),
            true,
        );
        check_tree(built(TreeHead::tree(4096, "Empty", Vec::new()), ""), true);
        check_tree(
            built(
                TreeHead::tree(4096, "Consts", Vec::new()),
                "    const K = 3;\n    let x = K;\n    if x == K {\n        x := 1;\n    }\n    \
                 return true;\n",
            ),
            true,
        );
        // MIR nodes written in a layout of their own (blank lines, indentation and tabs) are
        // MIR nodes, printed as such.
        let laid = "\n    let x = 1;\n\t if x == 1 {\n  x := 2;\n\n      }\n  return true;\n";
        let canonical =
            "    let x = 1;\n    if x == 1 {\n        x := 2;\n    }\n    return true;\n";
        let body = Finished::from_text(laid.to_owned());
        assert!(matches!(body, Finished::Mir(_)));
        assert_eq!(body.text(), canonical);
        check_tree(built(TreeHead::tree(4096, "Laid", Vec::new()), laid), true);
        // Whitespace `.air` refuses is not trimmed away: the body stays text, and `.air`'s
        // error is the tree's.
        for odd in ["\u{a0}", "\u{c}", "\u{2003}"] {
            let body =
                format!("    'outer:{odd}{{\n        break 'outer;\n    }}\n    return true;\n");
            assert!(
                matches!(Finished::from_text(body.clone()), Finished::Text(_)),
                "{odd:?}"
            );
            check_tree(built(TreeHead::tree(4096, "Odd", Vec::new()), &body), false);
        }
        // Every label is spelled escaped, so `.air` reads it back as it is.
        for label in ["say \"hi\"", "back\\slash", "q\"", "tab\there\n", "\u{1}"] {
            check_tree(built(TreeHead::tree(4096, label, Vec::new()), mir), true);
            let decl = built(TreeHead::tree(4096, label, Vec::new()), mir).decl(1);
            assert_eq!(decl.map(|(d, _)| d.label).as_deref(), Some(label));
        }
    }

    /// A tree whose header or body `.air` might read otherwise takes its text's parse, error
    /// included.
    #[test]
    fn irregular_built_trees_take_their_texts_parse() {
        let body = "    return true;\n";
        // Values out of their fields' range.
        for field in [HeaderField::Args(256), HeaderField::MinLocals(70_000)] {
            check_tree(built(TreeHead::tree(4096, "T", vec![field]), body), false);
        }
        for twice in [HeaderField::DeadFalse, HeaderField::LoopDraws] {
            let head = TreeHead::tree(4096, "T", vec![twice.clone(), twice]);
            check_tree(built(head, body), false);
        }
        // A body outside the MIR (one with a comment), an instruction that does not parse, a
        // condition that runs into its brace, and one with a comment inside.
        for body in [
            "    // note\n    return true;\n",
            // An `else` after an `if` with none is the `if`'s, on whatever line: not a label.
            "    if temp[0] == 0 {\n    }\n    else: return true;\n",
            "\n\tif temp[0] == 0 {\n\t}\n\telse: return true;\n",
            "    nonsense here;\n",
            "    let x = 1;\n    if x == \"open {\n        x := 2;\n    }\n",
            "    let x = 1;\n    while x != 3 /* c */ {\n        x += 1;\n    }\n",
        ] {
            check_tree(built(TreeHead::tree(4096, "T", Vec::new()), body), false);
        }
    }

    /// A `raw` block that starts with an `else:` label after a structured `if` reads as the
    /// `if`'s `else` in the tree's text, so the module gives the text's error, laid out or not.
    #[test]
    fn a_raw_else_after_an_if_takes_the_texts_parse() {
        for attr in ["", ", keep_layout"] {
            let input = format!(
                r#"
#[derive(Default)]
struct TestLamp {{ level: i16 }}
impl Object for TestLamp {{
    const NAME: &str = "TestLamp";
    const GUID: u32 = 0x00100001;
}}
impl TestLamp {{
    #[bhav(id = 4096{attr})]
    fn action(&mut self) {{
        if self.level == 1 {{
            self.level = 2;
        }}
        raw {{
            else: temp[1] := 2;
        }}
    }}
}}
"#
            );
            let mut objects =
                crate::v2::expand_v2_source_to_objects("test.antics", &input, &Default::default())
                    .expect("expands");
            let object = objects.pop().expect("one object");
            let text = object.air.text();
            assert!(text.contains("}\n    else: temp[1] := 2;"), "{text}");
            let parsed = crate::parser::parse_module(&text);
            assert_eq!(
                parsed.as_ref().map_err(|e| e.message.as_str()).err(),
                Some("expected '{', found Colon")
            );
            assert_eq!(object.air.to_ast(), parsed);
        }
    }

    /// The nesting limit falls where the whole text's parse puts it: a body nested to just
    /// under it builds directly, and past it gives the text's error.
    #[test]
    fn built_trees_nest_as_their_text_parses() {
        let nested = |depth: usize, inner: &str| {
            let mut body = "    let x = 1;\n".to_owned();
            for d in 0..depth {
                body.push_str(&"    ".repeat(d + 1));
                body.push_str("if x == 1 {\n");
            }
            body.push_str(&"    ".repeat(depth + 1));
            body.push_str(inner);
            body.push('\n');
            for d in (0..depth).rev() {
                body.push_str(&"    ".repeat(d + 1));
                body.push_str("}\n");
            }
            body
        };
        let run = |depth: usize, inner: &'static str, typed: bool| {
            let tree = built(
                TreeHead::tree(4096, "Deep", Vec::new()),
                &nested(depth, inner),
            );
            std::thread::Builder::new()
                .stack_size(512 << 10)
                .spawn(move || crate::deep_stack::run(move || check_tree(tree, typed)))
                .expect("spawn")
                .join()
                .expect("no overflow");
        };
        run(290, "x := 2;", true);
        run(298, "x := 2;", true);
        run(299, "x := 2;", true);
        run(300, "x := 2;", false);
        // Blocks on one line are outside the MIR, so the text parses them.
        run(1, "'o: { x := 2; break 'o; }", false);
    }

    /// Every corner the typed module must agree with the text's parse on: spans of each kind
    /// of unit, both `BCON` forms, a `mac_resource` table, escapes, and a tree that names a
    /// `#` and `//` inside strings.
    #[test]
    fn typed_module_is_the_parse_of_its_text() {
        let mut m = AirModule::new("// Generated\n// Attributes: attr[0] = on\n\n".to_owned());
        m.push_named_bcon(
            4096,
            "XTuning".to_owned(),
            vec![("a".to_owned(), -3), ("b_2".to_owned(), 32767)],
        );
        m.push_list_bcon(4097, "T \"q\"".to_owned(), vec![1, -32768, 0]);
        m.push_list_bcon(4098, "Empty".to_owned(), Vec::new());
        m.push_str(
            301,
            "Dialogs".to_owned(),
            false,
            [("d1".to_owned(), "say \"hi\"\n\t\u{1}\u{85}é".to_owned())],
        );
        m.push_str(
            302,
            "Mac".to_owned(),
            true,
            [("m".to_owned(), String::new())],
        );
        let mut trees = AirTrees::default();
        trees.push(built(
            TreeHead::tree(4096, "Main", vec![HeaderField::Args(1)]),
            "    let x = 1;\n    if x == 1 {\n        x := 2;\n    }\n    return true;\n",
        ));
        trees.push(built(
            TreeHead {
                interaction: true,
                ..TreeHead::tree(4097, "Go # // \"", Vec::new())
            },
            "    let y = 0;\n    while y != 3 {\n        y += 1;\n    }\n    if y != 0 {\n        y := 1;\n    } else {\n        y := 2;\n    }\n    return false;\n",
        ));
        m.push_trees(trees);
        let parsed = crate::parser::parse_module(&m.text());
        assert!(parsed.is_ok(), "{parsed:?}\n{}", m.text());
        let typed = m.typed_ast().expect("typed");
        assert_eq!(
            typed,
            crate::parser::parse_module(&m.text()).expect("parses")
        );
    }

    /// A name `.air` reads as something else, or a tree that does not parse, takes the whole
    /// text's parse, error included.
    #[test]
    fn irregular_modules_take_the_texts_parse() {
        let mut m = AirModule::new(String::new());
        m.push_named_bcon(4096, "T".to_owned(), vec![("9x".to_owned(), 1)]);
        assert!(m.typed_ast().is_none());
        assert_eq!(m.to_ast(), crate::parser::parse_module(&m.text()));

        let mut m = AirModule::new("// c\n\n".to_owned());
        let mut trees = AirTrees::default();
        trees.push(built(
            TreeHead::tree(4096, "A", Vec::new()),
            "    return true;\n",
        ));
        trees.push(built(
            TreeHead::tree(4097, "B", Vec::new()),
            "    nonsense here;\n",
        ));
        m.push_trees(trees);
        assert!(m.typed_ast().is_none());
        let err = m.to_ast().expect_err("B does not parse");
        assert_eq!(Err(err), crate::parser::parse_module(&m.text()));

        // A block comment left open runs on in the whole text; the tree alone does not lex.
        let mut m = AirModule::new(String::new());
        let mut trees = AirTrees::default();
        trees.push(built(
            TreeHead::tree(4096, "A", Vec::new()),
            "    /* open\n    return true;\n",
        ));
        trees.push(built(
            TreeHead::tree(4097, "B", Vec::new()),
            "    return true; */\n",
        ));
        m.push_trees(trees);
        assert!(m.typed_ast().is_none());
        assert_eq!(m.to_ast(), crate::parser::parse_module(&m.text()));
    }

    /// A preamble that is not only comments ending in a newline takes the whole text's parse:
    /// the next unit's tokens join its line.
    #[test]
    fn preambles_that_do_not_end_a_line_take_the_texts_parse() {
        let two_trees = || {
            let mut m = AirModule::new("// c\n\n".to_owned());
            let mut trees = AirTrees::default();
            trees.push(built(
                TreeHead::tree(4096, "A", Vec::new()),
                "    return true;\n",
            ));
            trees.push(built(
                TreeHead::tree(4097, "B", Vec::new()),
                "    let y = 0;\n    while y != 3 {\n        y += 1;\n    }\n    return false;\n",
            ));
            m.push_trees(trees);
            m
        };
        assert!(two_trees().to_ast().is_ok());

        for preamble in ["// state occupied\n!\n", "// no newline"] {
            let mut m = two_trees();
            m.preamble = preamble.to_owned();
            assert!(m.typed_ast().is_none(), "{preamble:?}");
            assert_eq!(
                m.to_ast(),
                crate::parser::parse_module(&m.text()),
                "{preamble:?}"
            );
        }
    }

    /// The lifter's trial build drops every `tree` header's `locals: N` (not an
    /// `interaction`'s) and learns the count each declared; a `tree` with `min_locals: N`
    /// leaves the module as it was and reports nothing.
    #[test]
    fn take_tree_locals_drops_tree_frames_only() {
        let body = "    return true;\n";
        let module = |fields: Vec<HeaderField>| {
            let mut m = AirModule::new(String::new());
            let mut trees = AirTrees::default();
            trees.push(built(
                TreeHead::tree(
                    4096,
                    "A",
                    vec![HeaderField::Args(1), HeaderField::Locals(3)],
                ),
                body,
            ));
            trees.push(built(
                TreeHead {
                    interaction: true,
                    ..TreeHead::tree(4097, "B", vec![HeaderField::Locals(2)])
                },
                body,
            ));
            trees.push(built(TreeHead::tree(4098, "C", fields), body));
            m.push_trees(trees);
            m
        };
        let mut m = module(vec![HeaderField::Locals(5), HeaderField::Kind(1)]);
        assert_eq!(
            m.take_tree_locals(),
            Some(BTreeMap::from([(4096, 3), (4098, 5)]))
        );
        let text = m.text();
        assert!(text.contains("tree 4096 \"A\" (args: 1) {"), "{text}");
        assert!(
            text.contains("interaction 4097 \"B\" (locals: 2) {"),
            "{text}"
        );
        assert!(text.contains("tree 4098 \"C\" (kind: 1) {"), "{text}");

        let mut m = module(vec![HeaderField::MinLocals(2)]);
        let before = m.clone();
        assert_eq!(m.take_tree_locals(), None);
        assert_eq!(m, before);
    }

    /// A tree's frame is `.air`'s own allocation: the slots named by number (by `local[N]` or a
    /// primitive's `local:` field) and the named locals in declaration order, nested ones
    /// included; tables are not trees.
    #[test]
    fn tree_frames_are_the_allocations_slots() {
        let mut m = AirModule::new(String::new());
        m.push_named_bcon(4096, "T".to_owned(), vec![("a".to_owned(), 1)]);
        let mut trees = AirTrees::default();
        trees.push(built(
            TreeHead::tree(4096, "A", vec![HeaderField::Args(2)]),
            "    let x = 1;\n    if x == 1 {\n        local y = local[2];\n    }\n    return true;\n",
        ));
        trees.push(built(
            TreeHead::tree(4097, "B", Vec::new()),
            "    animate(clip: 2, table: 0, flags: 32, events: 0, local: 1);\n    return true;\n",
        ));
        m.push_trees(trees);
        let frames = m.tree_frames().expect("builds");
        assert_eq!(
            frames,
            vec![
                AirTreeFrame {
                    id: 4096,
                    label: "A".to_owned(),
                    args: Some(2),
                    explicit: BTreeSet::from([2]),
                    lets: vec!["x".to_owned(), "y".to_owned()],
                },
                AirTreeFrame {
                    id: 4097,
                    label: "B".to_owned(),
                    args: None,
                    explicit: BTreeSet::from([1]),
                    lets: Vec::new(),
                },
            ]
        );
    }

    /// A deeply nested tree builds on a small caller stack, as the whole text's parse does:
    /// the copy and span shift of a body parsed from its text (one with a comment, outside the
    /// MIR) run on the deep stack.
    #[test]
    fn deeply_nested_trees_build_on_a_small_stack() {
        const DEPTH: usize = 290;
        let mut body = "    // deep\n    let x = 1;\n".to_owned();
        body.push_str(&"if x == 1 {\n".repeat(DEPTH));
        body.push_str("x := 2;\n");
        body.push_str(&"}\n".repeat(DEPTH));
        body.push_str("    return true;\n");
        let tree = built(TreeHead::tree(4096, "Deep", Vec::new()), &body);
        assert!(matches!(tree.body, Finished::Text(_)));
        let mut m = AirModule::new(String::new());
        let mut trees = AirTrees::default();
        trees.push(tree);
        m.push_trees(trees);
        std::thread::Builder::new()
            .stack_size(512 << 10)
            .spawn(move || {
                let typed = m.to_ast();
                let parsed = crate::parser::parse_module(&m.text());
                crate::deep_stack::run(move || {
                    assert!(typed.is_ok(), "{typed:?}");
                    assert_eq!(typed, parsed);
                });
            })
            .expect("spawn")
            .join()
            .expect("no overflow");
    }

    /// A deeply nested tree's frame scans on a small caller stack too: the usage scan and the
    /// module's drop run on the deep stack.
    #[test]
    fn deeply_nested_tree_frames_scan_on_a_small_stack() {
        const DEPTH: usize = 299;
        let mut body = "    let x = 1;\n".to_owned();
        body.push_str(&"if x == 1 {\n".repeat(DEPTH));
        body.push_str("local[3] := 2;\n");
        body.push_str(&"}\n".repeat(DEPTH));
        body.push_str("    return true;\n");
        let mut m = AirModule::new(String::new());
        let mut trees = AirTrees::default();
        trees.push(built(TreeHead::tree(4096, "Deep", Vec::new()), &body));
        m.push_trees(trees);
        let frames = std::thread::Builder::new()
            .stack_size(64 << 10)
            .spawn(move || m.tree_frames().expect("frames"))
            .expect("spawn")
            .join()
            .expect("no overflow");
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].explicit, BTreeSet::from([3]));
        assert_eq!(frames[0].lets, ["x"]);
    }

    /// Every open-pack object builds its module directly (no fallback to the text's parse),
    /// and that module is the one its text parses to.
    #[test]
    fn open_pack_objects_build_their_modules_directly() {
        let pack = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../open-pack");
        let files = crate::v2::fmt::collect_antics_files(&[pack.join("objects")])
            .expect("open-pack/objects");
        assert!(!files.is_empty());
        let mut objects = 0;
        for file in &files {
            let resolved = crate::v2::loader::resolve_v2_file(file, Some(&pack)).expect("resolves");
            for object in super::super::lower_resolved_module(&resolved).expect("lowers") {
                let text = object.air.text();
                for unit in &object.air.units {
                    if let AirUnit::Tree(tree) = unit {
                        assert!(
                            tree.decl(1).is_some(),
                            "{}: a tree takes its text's parse\n{}",
                            file.display(),
                            tree.text()
                        );
                    }
                }
                let typed = object.air.typed_ast();
                assert!(
                    typed.is_some(),
                    "{} falls back to the text's parse",
                    file.display()
                );
                assert_eq!(
                    typed.map(Ok),
                    Some(crate::parser::parse_module(&text)),
                    "{}",
                    file.display()
                );
                objects += 1;
            }
        }
        assert!(objects >= files.len());
    }
}
