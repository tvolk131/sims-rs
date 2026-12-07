//! A `raw { .. }` block's `.air` code ([`RawCode`]): its text, and its `.air` tokens and
//! statements, each read once the first time a pass asks for them, and shared by every block of
//! the same text across the process (a file's blocks are parsed again by each build of it:
//! `check`, `lint` and a lift's trial builds).
//!
//! The statements are the body `.air`'s tree parser reads from the block's text inside a tree
//! of its own, its first line on line 2 (after the `prelude` of constant declarations, for
//! [`RawCode::parse_after`]), so spans and errors are those of the `.air` text the block is in
//! when the tree has no other constants. A parse after a prelude is shared by its whole text
//! (prelude included, which the memo weighs), not kept with the block.

use std::sync::{Arc, OnceLock};

use crate::ast::{Item, Module, Stmt};
use crate::lexer::Token;
use crate::text_memo::{Shared, TextMemo};

/// The code of a `raw { .. }` block (`V2Stmt::RawAir`): its text, as written between the
/// braces, with its `.air` reads. Two blocks are equal when their texts are.
#[derive(Clone)]
pub struct RawCode {
    text: Arc<str>,
    reads: Arc<Reads>,
}

/// The reads of one block's text, each made once.
#[derive(Default)]
struct Reads {
    tokens: OnceLock<Shared<[Token]>>,
    strict: OnceLock<Shared<Module>>,
    lenient: OnceLock<Shared<Module>>,
}

impl RawCode {
    /// The block with the text `text`.
    pub fn new(text: impl Into<Arc<str>>) -> Self {
        static READS: TextMemo<Arc<Reads>> = TextMemo::new(256 << 20);
        let text = text.into();
        // The reads fill in later: weigh the tokens and parses they will hold.
        let reads = READS.get_or(&text, Arc::default, |_| text.len() * 32 + 512);
        Self { text, reads }
    }

    /// The block's text.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The block's `.air` tokens, ending in `Eof`, or the lexer's error.
    pub fn tokens(&self) -> Result<&[Token], &crate::error::Error> {
        self.reads
            .tokens
            .get_or_init(|| crate::lexer::tokenize(&self.text).map(Arc::from))
            .as_deref()
    }

    /// The block's statements as `.air` reads them in a tree with no constants, or `None`
    /// where it does not parse.
    pub(crate) fn stmts(&self) -> Option<&[Stmt]> {
        self.strict().as_deref().ok().and_then(tree_body)
    }

    /// The block's statements as `.air`'s shape-only parse reads them (a name where an integer
    /// belongs reads as 0), or `None` where not even that parses.
    pub(crate) fn lenient_stmts(&self) -> Option<&[Stmt]> {
        self.lenient().as_deref().ok().and_then(tree_body)
    }

    /// The block's tree as `.air` reads it after `prelude` (the `const` declarations of the
    /// names it uses, each line ending in a newline): the tree `tree 4096 ".." { prelude code }`,
    /// or the parser's error.
    pub fn parse_after(&self, prelude: &str) -> Shared<Module> {
        if prelude.is_empty() {
            return self.strict().clone();
        }
        self.read_after(prelude, false)
    }

    /// [`Self::parse_after`] with `.air`'s shape-only parse.
    pub(crate) fn lenient_after(&self, prelude: &str) -> Shared<Module> {
        if prelude.is_empty() {
            return self.lenient().clone();
        }
        self.read_after(prelude, true)
    }

    fn strict(&self) -> &Shared<Module> {
        self.reads
            .strict
            .get_or_init(|| parse(&wrap("", &self.text), false))
    }

    fn lenient(&self) -> &Shared<Module> {
        self.reads
            .lenient
            .get_or_init(|| parse(&wrap("", &self.text), true))
    }

    /// The parse after `prelude`, shared by the wrapped text: the memo weighs the whole text,
    /// prelude included, and keeps none past its budget.
    fn read_after(&self, prelude: &str, lenient: bool) -> Shared<Module> {
        static STRICT: TextMemo<Shared<Module>> = TextMemo::new(256 << 20);
        static LENIENT: TextMemo<Shared<Module>> = TextMemo::new(256 << 20);
        let text = wrap(prelude, &self.text);
        let memo = if lenient { &LENIENT } else { &STRICT };
        memo.get_or(&text, || parse(&text, lenient), |_| text.len() * 8)
    }
}

/// The text `.air` reads `code` from: a tree of its own, `prelude` then `code` from line 2.
fn wrap(prelude: &str, code: &str) -> String {
    format!("tree 4096 \"__raw\" {{\n{prelude}{code}\n}}\n")
}

fn parse(text: &str, lenient: bool) -> Shared<Module> {
    let parsed = if lenient {
        crate::parser::parse_module_lenient(text)
    } else {
        crate::parser::parse_module(text)
    };
    parsed.map(Arc::new)
}

/// The body of a parsed wrapper's tree.
pub(crate) fn tree_body(module: &Module) -> Option<&[Stmt]> {
    match module.items.first() {
        Some(Item::Tree(tree)) => Some(&tree.body),
        _ => None,
    }
}

impl std::ops::Deref for RawCode {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl AsRef<str> for RawCode {
    fn as_ref(&self) -> &str {
        &self.text
    }
}

impl From<String> for RawCode {
    fn from(text: String) -> Self {
        Self::new(text)
    }
}

impl From<&str> for RawCode {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

impl PartialEq for RawCode {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for RawCode {}

impl PartialEq<str> for RawCode {
    fn eq(&self, other: &str) -> bool {
        &*self.text == other
    }
}

impl std::fmt::Debug for RawCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&*self.text, f)
    }
}

impl std::fmt::Display for RawCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Blocks of one text share their reads, and a parse after any prelude, strict or
    /// lenient, in any order, is the fresh parse of the wrapped text.
    #[test]
    fn parses_after_preludes_are_the_wrapped_texts() {
        let code = RawCode::from("temp[0] := K; temp[1] := J;");
        assert!(Arc::ptr_eq(
            &code.reads,
            &RawCode::from(code.as_str()).reads
        ));
        let preludes: Vec<String> = (0..10)
            .map(|k| format!("const K = {k};\n{}", "const J = 1;\n".repeat(k % 3)))
            .collect();
        for _ in 0..2 {
            for prelude in &preludes {
                for lenient in [false, true] {
                    let fresh = parse(&wrap(prelude, &code), lenient);
                    let read = if lenient {
                        code.lenient_after(prelude)
                    } else {
                        code.parse_after(prelude)
                    };
                    assert_eq!(read, fresh, "{prelude:?} lenient: {lenient}");
                }
            }
        }
        assert_eq!(code.parse_after(""), parse(&wrap("", &code), false));
        assert_eq!(code.stmts().map(<[Stmt]>::len), Some(2));
        assert_eq!(code.lenient_stmts().map(<[Stmt]>::len), Some(2));
    }
}
