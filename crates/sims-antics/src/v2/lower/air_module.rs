//! The lowered `.air` of one object as the `.air` backend reads it: a typed module, not one
//! text to lex and parse again.
//!
//! The lowering builds the object's `BCON` and `STR#` tables as [`crate::ast`] declarations
//! and each tree as the text the MIR backend finishes it with. [`AirModule::to_ast`] hands
//! the backend the [`crate::ast::Module`] those give: the tables as built, and each tree parsed
//! from its own text once per distinct text across the process ([`crate::text_memo`]; most
//! trees of a lift's or a `lint --fix`'s trial builds come out the same), with its spans moved
//! to the lines it holds in [`AirModule::text`]. That is the module the whole text parses to,
//! spans included ([`AirModule::to_ast`] checks the one assumption that rests on), so a build
//! is byte for byte the build of the text.
//!
//! [`AirModule::text`] prints the module for `sims-antics expand` and the diagnostics that
//! show `.air`; the compile path never prints it, except to report an error exactly as the
//! whole text's parse words it.

use std::fmt::Write as _;
use std::sync::Arc;

use crate::ast::{BconDecl, Item, Module, Stmt, StrDecl, TreeDecl};
use crate::error::{Result, Span};

use super::air_text::escape_str;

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
    /// One tree's whole text: `tree ID "Label" (..) {` (or `interaction`), its body, `}` and
    /// the blank line after it.
    Tree(String),
}

/// What a tree's text parses to on its own (spans from line 1), shared across the process.
type ParsedTree = std::result::Result<Arc<TreeDecl>, ()>;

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
        self.units.extend(trees.0.into_iter().map(AirUnit::Tree));
    }

    /// Each tree's text, in order, to rewrite in place (the lifter drops header fields).
    pub fn tree_texts_mut(&mut self) -> impl Iterator<Item = &mut String> {
        self.units.iter_mut().filter_map(|u| match u {
            AirUnit::Tree(text) => Some(text),
            _ => None,
        })
    }

    /// Each tree's text, in order.
    pub fn tree_texts(&self) -> impl Iterator<Item = &str> {
        self.units.iter().filter_map(|u| match u {
            AirUnit::Tree(text) => Some(text.as_str()),
            _ => None,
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
                AirUnit::Tree(text) => out.push_str(text),
            }
        }
        out
    }

    /// The [`Module`] [`Self::text`] parses to, built without parsing it: the tables as built,
    /// each tree parsed from its own text (shared, see the module docs). When a tree does not
    /// parse, or a table holds a name `.air` would not read back as one identifier, this
    /// parses the whole text instead, so the error (or result) is the text's own.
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
    /// ending in a newline, and each tree text (which [`Self::tree_texts_mut`] can change) must
    /// end in a newline. A comment or string a tree leaves open fails the tree's own parse.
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
                AirUnit::Tree(text) => {
                    if !ends_a_line(text) {
                        return None;
                    }
                    let tree = parse_tree_shared(text).ok()?;
                    let mut tree = TreeDecl::clone(&tree);
                    shift_tree(&mut tree, line - 1);
                    items.push(Item::Tree(tree));
                    line += newlines(text);
                }
            }
        }
        Some(Module { items })
    }
}

/// The trees an object's lowering writes, one text each (see [`AirUnit::Tree`]).
#[derive(Debug, Default)]
pub(super) struct AirTrees(Vec<String>);

impl AirTrees {
    /// Adds one tree's whole text.
    pub(super) fn push(&mut self, text: String) {
        if !text.is_empty() {
            self.0.push(text);
        }
    }

    /// Adds the tree `write` writes (nothing when it writes none).
    pub(super) fn tree(&mut self, write: impl FnOnce(&mut String) -> Result<()>) -> Result<()> {
        let mut text = String::new();
        write(&mut text)?;
        self.push(text);
        Ok(())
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

/// The tree a tree's text parses to on its own, from line 1 (`Err` when it is not exactly one
/// tree that parses). Such a text lexes to the same tokens inside the whole text: it starts a
/// line after a unit that lexed, and no comment or string of it runs on past its end.
fn parse_tree_shared(text: &str) -> ParsedTree {
    static MEMO: crate::text_memo::TextMemo<ParsedTree> =
        crate::text_memo::TextMemo::new(256 << 20);
    MEMO.get_or(
        text,
        || match crate::parser::parse_module(text) {
            Ok(Module { mut items }) if items.len() == 1 => match items.pop() {
                Some(Item::Tree(tree)) => Ok(Arc::new(tree)),
                _ => Err(()),
            },
            _ => Err(()),
        },
        |_| text.len() * 8,
    )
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
    use super::*;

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
        trees.push("tree 4096 \"Main\" (args: 1) {\n    let x = 1;\n    if x == 1 {\n        x := 2;\n    }\n    return true;\n}\n\n".to_owned());
        trees.push("interaction 4097 \"Go # // \\\"\" {\n    let y = 0;\n    while y != 3 {\n        y += 1;\n    }\n    if y != 0 {\n        y := 1;\n    } else {\n        y := 2;\n    }\n    return false;\n}\n\n".to_owned());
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
        trees.push("tree 4096 \"A\" {\n    return true;\n}\n\n".to_owned());
        trees.push("tree 4097 \"B\" {\n    nonsense here;\n}\n\n".to_owned());
        m.push_trees(trees);
        assert!(m.typed_ast().is_none());
        let err = m.to_ast().expect_err("B does not parse");
        assert_eq!(Err(err), crate::parser::parse_module(&m.text()));

        // A block comment left open runs on in the whole text; the tree alone does not lex.
        let mut m = AirModule::new(String::new());
        let mut trees = AirTrees::default();
        trees.push("tree 4096 \"A\" {\n    /* open\n    return true;\n}\n\n".to_owned());
        trees.push("tree 4097 \"B\" {\n    return true; */\n}\n\n".to_owned());
        m.push_trees(trees);
        assert!(m.typed_ast().is_none());
        assert_eq!(m.to_ast(), crate::parser::parse_module(&m.text()));
    }

    /// A unit that no longer ends a line (an edited tree, or a preamble that is not only
    /// comments) takes the whole text's parse: the next unit's tokens join its line.
    #[test]
    fn units_that_do_not_end_a_line_take_the_texts_parse() {
        let two_trees = || {
            let mut m = AirModule::new("// c\n\n".to_owned());
            let mut trees = AirTrees::default();
            trees.push("tree 4096 \"A\" {\n    return true;\n}\n\n".to_owned());
            trees.push("tree 4097 \"B\" {\n    let y = 0;\n    while y != 3 {\n        y += 1;\n    }\n    return false;\n}\n\n".to_owned());
            m.push_trees(trees);
            m
        };
        for tail in [" // trailing comment", ""] {
            let mut m = two_trees();
            let first = m.tree_texts_mut().next().expect("tree A");
            *first = format!("{}{tail}", first.trim_end());
            assert!(m.typed_ast().is_none(), "{tail:?}");
            assert_eq!(
                m.to_ast(),
                crate::parser::parse_module(&m.text()),
                "{tail:?}"
            );
        }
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

    /// A deeply nested tree builds on a small caller stack, as the whole text's parse does:
    /// the copy and span shift run on the deep stack.
    #[test]
    fn deeply_nested_trees_build_on_a_small_stack() {
        const DEPTH: usize = 290;
        let mut text = "tree 4096 \"Deep\" {\n    let x = 1;\n".to_owned();
        text.push_str(&"if x == 1 {\n".repeat(DEPTH));
        text.push_str("x := 2;\n");
        text.push_str(&"}\n".repeat(DEPTH));
        text.push_str("    return true;\n}\n\n");
        let mut m = AirModule::new(String::new());
        let mut trees = AirTrees::default();
        trees.push(text);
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
