//! v3.3 Wave 8D: the `else`s after a block that leaves, which a behavioral lift drops where
//! the tree is proven to behave as before ([`Model::floored_elses`]): the candidates it tries
//! ([`redundant_else_candidates`], none overlapping another), the tree each is in
//! ([`fix_tree`]), and the idiom floors that keep a tree's `else`s where a hoist the drop
//! exposes would merge two copies of a statement ([`raw_animates::worse_trees`]).

use super::super::polish::{fix_tree, redundant_else_candidates};
use super::super::raw_animates::worse_trees;
use super::*;

/// An object whose trees 4300 and 4301 have `f` and `g` as bodies.
fn object(f: &str, g: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n    b: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_8D10;\n}}\n\nimpl A {{\n    #[bhav(id = 4300)]\n    fn f(&mut self) -> bool {{\n{f}    }}\n\n    #[bhav(id = 4301)]\n    fn g(&mut self) -> bool {{\n{g}    }}\n}}\n"
    )
}

const FLAT: &str = "        self.a = 1;\n        true\n";

/// An `else` after a `return`, holding another after a statement.
const NESTED: &str = "        if self.a == 1 {
            return false;
        } else {
            self.a = 2;
            if self.b == 2 {
                return true;
            } else {
                self.b = 3;
            }
        }
        true
";

#[test]
fn the_candidates_overlap_none_and_name_their_tree() {
    // Each drop deletes only braces (`} else {` and its `}`): a nested pair applies together.
    for (text, tree) in [(object(FLAT, NESTED), 4301), (object(NESTED, FLAT), 4300)] {
        let fixes = redundant_else_candidates(&text);
        assert_eq!(fixes.len(), 2, "{fixes:#?}");
        assert!(fixes.iter().all(|f| fix_tree(&text, f) == Some(tree)));
        let rewrites: Vec<Rewrite> = fixes
            .iter()
            .flat_map(|f| &f.edits)
            .map(|e| Rewrite {
                range: e.start..e.end,
                text: e.replacement.clone(),
            })
            .collect();
        let flat = apply_rewrites(&text, &rewrites);
        assert!(redundant_else_candidates(&flat).is_empty(), "{flat}");
        assert!(!flat.contains("else"), "{flat}");
    }
}

#[test]
fn a_candidate_on_a_line_the_offsets_cannot_place_names_no_tree() {
    // The `else` shares a line with a non-ASCII comment, the method's `{` another: no token
    // on the edit's line has an offset, so the fix names no tree (not the tree before it)
    // until the text is formatted.
    let g = "        if self.a == 1 { return false; /* \u{e9} */ } else {
            self.b = 2;
        }
        true
";
    let text = object(FLAT, g).replace(
        "fn g(&mut self) -> bool {\n",
        "fn g(&mut self) -> bool { // \u{e9}\n",
    );
    let fixes = redundant_else_candidates(&text);
    assert_eq!(fixes.len(), 1, "{fixes:#?}");
    assert_eq!(fix_tree(&text, &fixes[0]), None);
    let formatted = format_v2_source(&text).expect("formats");
    let fixes = redundant_else_candidates(&formatted);
    assert_eq!(fixes.len(), 1, "{fixes:#?}");
    assert_eq!(fix_tree(&formatted, &fixes[0]), Some(4301));
}

#[test]
fn no_else_after_a_block_that_goes_on_is_a_candidate() {
    let text = object(
        "        if self.a == 1 {\n            self.b = 1;\n        } else {\n            self.b = 2;\n        }\n        true\n",
        FLAT,
    );
    assert!(redundant_else_candidates(&text).is_empty());
}

#[test]
fn a_merged_copy_of_a_call_on_an_object_is_worse_for_its_tree_alone() {
    // A dropped `else` that lets a hoist write `.on(o)` once where the chain wrote it twice
    // costs the tree a form the floors keep: that tree keeps its `else`.
    let two = "        if self.a == 1 {
            return false;
        } else {
            Route::to_global(8).on(self.id).run();
            return false;
        }
        Route::to_global(8).on(self.id).run();
        false
";
    let one = "        if self.a == 1 {
            return false;
        }
        Route::to_global(8).on(self.id).run();
        false
";
    let worse = worse_trees(&object(one, FLAT), &object(two, FLAT)).expect("lexes");
    assert_eq!(worse, [Some(4300)].into_iter().collect());
    let same = worse_trees(&object(two, NESTED), &object(two, FLAT)).expect("lexes");
    assert!(same.is_empty(), "{same:?}");
}

/// An object whose trees 4300 and 4301 (both `keep_layout`: each copy of a statement a node
/// of its own, as the original objects build them) have `f` and `g` as bodies.
fn kept(f: &str, g: &str) -> String {
    object(f, g)
        .replace("#[bhav(id = 4300)]", "#[bhav(id = 4300, keep_layout)]")
        .replace("#[bhav(id = 4301)]", "#[bhav(id = 4301, keep_layout)]")
}

/// The nested `if`'s `else` and the outer `else` end alike once the inner one is dropped:
/// `self.b = 7; return false;` in both, each a node of its own.
const TWO_COPIES: &str = "        if self.a == 1 {
            if self.b == 2 {
                return true;
            } else {
                self.a = 5;
                self.b = 7;
                return false;
            }
        } else {
            self.a = 6;
            self.b = 7;
            return false;
        }
";

/// [`TWO_COPIES`] whose shared statement holds an `&&` test (an idiom the floors keep).
const TWO_TESTS: &str = "        if self.a == 1 {
            if self.b == 2 {
                return true;
            } else {
                self.a = 5;
                if self.a == 3 && self.b == 4 {
                    self.b = 7;
                }
                return false;
            }
        } else {
            self.a = 6;
            if self.a == 3 && self.b == 4 {
                self.b = 7;
            }
            return false;
        }
";

/// `text`'s two trees through [`Model::final_common_tails`] in behavioral mode, against the
/// object `text` builds: the text the rounds leave.
fn final_tails(text: &str) -> String {
    let options = DecompileV2Options {
        behavioral: true,
        ..DecompileV2Options::default()
    };
    let model = Model::build(&compile_source(text), &options).expect("model");
    let mut cache = TreeCheckCache::default();
    let recompiled = model.compile(text).ok().expect("builds");
    let (checks, unproven) = model.check_all(&recompiled, &mut cache);
    assert!(unproven.is_empty(), "{checks:?}");
    let (out, recompiled, checks) =
        model.final_common_tails(text.to_owned(), (recompiled, checks), &mut cache);
    // The rounds hand back the build and the checks of the text they return.
    assert_eq!(
        model.compile(&out).ok().expect("builds").iff_bytes,
        recompiled.iff_bytes
    );
    assert!(
        checks
            .values()
            .all(|c| matches!(c, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{checks:?}"
    );
    out
}

#[test]
fn a_dropped_else_takes_the_hoist_it_exposes_unless_its_floors_drop() {
    let out = final_tails(&kept(TWO_COPIES, TWO_TESTS));
    let f = &out[out.find("fn f(").expect("f")..out.find("fn g(").expect("g")];
    let g = &out[out.find("fn g(").expect("g")..];
    // Tree 4300: the inner `else` goes, and the tail both branches then end in is written
    // once (two nodes merged: proven, not byte-equal).
    assert!(!f.contains("else {\n                self.a = 5;"), "{out}");
    assert_eq!(f.matches("self.b = 7;").count(), 1, "{out}");
    // Tree 4301: the same merge would write its `&&` test once, which the floors keep: the
    // tree keeps both copies (its `else` may still go where it builds the same bytes).
    assert_eq!(g.matches("&&").count(), 2, "{out}");
}
