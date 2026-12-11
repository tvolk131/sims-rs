//! `.antics` v3.3 Wave 9B-1: `while let Some(p) = init { body }`.
//!
//! The loop is what Rust defines it as, `loop { let Some(p) = init else { break; }; body }`:
//! `init` runs at the top of each pass, and `p` is bound for that pass's body. Over
//! `find_best_object(..)` it names the object each pass finds (`Some(o: Object)`), the
//! `while find_best_object(f) { let o: Object = unsafe { stack_obj }; .. }` loop the lift
//! writes today, byte for byte. One `let` link only, with no `try_lock` guard and no
//! `cancel_on_abort`. All sources are synthetic.

use crate::v2_helpers::{air, compile_named, expect_err, position};

/// An object with a `Mutex<()>` field `occupied`, fields `n` and `m`, a module helper `over` returning `Option<i16>`, and a tree `t` (4400,
/// `fn t(&mut self, sim: &mut Sim, lot: &Lot) -> bool`) running `body`.
fn obj(body: &str) -> String {
    obj_with("", body)
}

/// [`obj`] with the module items `items` after the helper `over`.
fn obj_with(items: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Sweeper {{
    occupied: Mutex<()>,
    n: i16,
    m: i16,
}}

impl Object for Sweeper {{
    const NAME: &str = "Sweeper";
    const GUID: u32 = 0x7F40_09B1;
}}

fn over(x: i16, k: i16) -> Option<i16> {{
    if x > k {{ Some(x - k) }} else {{ None }}
}}
{items}
impl Sweeper {{
    #[bhav(id = 4400)]
    fn t(&mut self, sim: &mut Sim, lot: &Lot) -> bool {{
        {body}
    }}
}}
"#
    )
}

/// Asserts two tree bodies compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    let (a, b) = (obj(a), obj(b));
    assert!(
        compile_named("a.antics", &a).iff_bytes == compile_named("b.antics", &b).iff_bytes,
        "{case}: the two spellings differ\n--- a ---\n{a}\n{}\n--- b ---\n{b}\n{}",
        air(&a),
        air(&b)
    );
}

/// Asserts the tree body `body` fails with a message containing `needle`.
#[track_caller]
fn refused(body: &str, needle: &str) {
    expect_err(&obj(body), needle);
}

// ---- byte-exact spellings --------------------------------------------------------------------

#[test]
fn while_let_over_find_best_object_is_the_loop_the_lift_writes() {
    let lifted = "while find_best_object(prep) { let o: Object = unsafe { stack_obj }; o.attr[1] = 2; } false";
    same(
        "Some(o: Object)",
        "while let Some(o: Object) = find_best_object(prep) { o.attr[1] = 2; } false",
        lifted,
    );
    same(
        "Rust's own reading of it",
        "while let Some(o: Object) = find_best_object(prep) { o.attr[1] = 2; } false",
        "loop { let Some(o: Object) = find_best_object(prep) else { break; }; o.attr[1] = 2; } false",
    );
    same(
        "a body that tests and returns",
        "while let Some(o: Object) = find_best_object(prep) { if o.attr[1] > 0 { return true; } o.attr[1] = 3; } false",
        "while find_best_object(prep) { let o: Object = unsafe { stack_obj }; if o.attr[1] > 0 { return true; } o.attr[1] = 3; } false",
    );
}

#[test]
fn a_labelled_while_let_takes_break_and_continue() {
    same(
        "labelled, with continue and break",
        "'w: while let Some(o: Object) = find_best_object(prep) { if o.attr[1] == 0 { continue 'w; } if self.n > 2 { break 'w; } o.attr[1] = 0; } false",
        "'w: while find_best_object(prep) { let o: Object = unsafe { stack_obj }; if o.attr[1] == 0 { continue 'w; } if self.n > 2 { break 'w; } o.attr[1] = 0; } false",
    );
    same(
        "unlabelled, nested in another loop",
        "while self.m > 0 { while let Some(o: Object) = find_best_object(prep) { o.attr[1] = 0; break; } self.m -= 1; } false",
        "while self.m > 0 { while find_best_object(prep) { let o: Object = unsafe { stack_obj }; o.attr[1] = 0; break; } self.m -= 1; } false",
    );
}

#[test]
fn a_mutable_binding_reads_as_its_let_else() {
    same(
        "Some(mut o: Object)",
        "while let Some(mut o: Object) = find_best_object(prep) { o.attr[1] = 2; } false",
        "loop { let Some(mut o: Object) = find_best_object(prep) else { break; }; o.attr[1] = 2; } false",
    );
}

#[test]
fn an_option_tree_value_is_bound_each_pass() {
    // `init` runs at the top of every pass, as in Rust.
    same(
        "an Option helper",
        "while let Some(v) = over(self.n, 1) { self.n = v; if v < 2 { break; } } false",
        "loop { let Some(v) = over(self.n, 1) else { break; }; self.n = v; if v < 2 { break; } } false",
    );
}

#[test]
fn wildcard_and_pinned_patterns_read_as_their_let_else() {
    same(
        "Some(_)",
        "while let Some(_) = over(self.n, 1) { self.n -= 1; } false",
        "loop { let Some(_) = over(self.n, 1) else { break; }; self.n -= 1; } false",
    );
    same(
        "#[stack_obj] pins the pattern's handle",
        "#[stack_obj] while let Some(o) = SetToNext::all().first() { o.attr[1] = 2; break; } false",
        "loop { #[stack_obj] let Some(o) = SetToNext::all().first() else { break; }; o.attr[1] = 2; break; } false",
    );
}

#[test]
fn a_continue_runs_init_again() {
    same(
        "continue to the outer while let from a nested loop",
        "'outer: while let Some(x) = over(self.n, 1) { loop { self.n = x; if self.m > 0 { continue 'outer; } break 'outer; } } false",
        "'outer: loop { let Some(x) = over(self.n, 1) else { break; }; loop { self.n = x; if self.m > 0 { continue 'outer; } break 'outer; } } false",
    );
}

/// Sol review: the pattern's name is bound for the loop's passes only, so after the loop a
/// module constant of that name is the constant again, as after the `loop` it means.
#[test]
fn the_binding_goes_out_of_scope_after_the_loop() {
    let items = "const N: i16 = 7;\n";
    let a = obj_with(
        items,
        "while let Some(N) = over(self.n, 1) { self.n = N; break; } const C = N; self.n = C; false",
    );
    let b = obj_with(
        items,
        "loop { let Some(N) = over(self.n, 1) else { break; }; self.n = N; break; } const C = N; self.n = C; false",
    );
    assert!(
        compile_named("a.antics", &a).iff_bytes == compile_named("b.antics", &b).iff_bytes,
        "{}\n{}",
        air(&a),
        air(&b)
    );
}

/// Sol review: only `let`, a pattern and `=` open a `while let`; a condition reading a
/// variable or helper named `let` is still a condition, as it was before the form.
#[test]
fn a_condition_named_let_is_still_a_condition() {
    let call = obj_with(
        "fn let() -> bool { false }\n",
        "while let() { self.n += 1; } false",
    );
    compile_named("call.antics", &call);
    for body in [
        "let let = self.n; while let as i16 > 0 { break; } false",
        "let let = self.n > 0; while let cancel_on_abort { break; } false",
        "let let = self.n > 0; #[cancel_on_abort] 'outer: while let { break 'outer; } false",
    ] {
        compile_named("var.antics", &obj(body));
    }
}

// ---- refusals --------------------------------------------------------------------------------

#[test]
fn cancel_on_abort_is_refused_on_a_while_let() {
    let needle = "'cancel_on_abort' is not supported on a 'while let'";
    refused(
        "#[cancel_on_abort] while let Some(o: Object) = find_best_object(prep) { o.attr[1] = 2; } false",
        needle,
    );
    refused(
        "#[cancel_on_abort] 'w: while let Some(o: Object) = find_best_object(prep) { o.attr[1] = 2; } false",
        needle,
    );
    refused(
        "while let Some(o: Object) = find_best_object(prep) cancel_on_abort { o.attr[1] = 2; } false",
        needle,
    );
}

#[test]
fn a_while_let_takes_one_some_link() {
    refused(
        "while let Some(o: Object) = find_best_object(prep) && self.n > 0 { o.attr[1] = 2; } false",
        "a 'while let' takes one 'let Some(..)' link",
    );
    refused(
        "while let Some(x) = unsafe { over(local[0], 1) } && self.n > 0 { self.n = x; } false",
        "a 'while let' takes one 'let Some(..)' link",
    );
    refused(
        "while let Some(x) = unsafe { over(local[0], 1) } || self.n > 0 { self.n = x; } false",
        "a 'while let' takes one 'let Some(..)' link",
    );
    refused(
        "while self.n > 0 && let Some(o: Object) = find_best_object(prep) { o.attr[1] = 2; } false",
        "expected '{'",
    );
    refused(
        "while let None = find_best_object(prep) { self.n = 2; } false",
        "'while let' takes only the pattern 'Some(name)'",
    );
    refused(
        "while let (a, b) = over(self.n, 1) { self.n = 2; } false",
        "'while let' takes only the pattern 'Some(name)'",
    );
}

#[test]
fn a_try_lock_guard_is_not_a_while_let_pattern() {
    let needle = "a 'try_lock' guard cannot be a 'while let' pattern";
    refused(
        "while let Some(g) = self.occupied.try_lock() { self.n = 1; } false",
        needle,
    );
    // Sol review: through an `unsafe { }` wrapper too.
    refused(
        "while let Some(g) = unsafe { self.occupied.try_lock() } { self.n = 1; } false",
        needle,
    );
}

#[test]
fn a_set_to_next_step_is_not_a_while_let_producer() {
    // `.step()` moves the cursor of a walk, not a value to bind: `for o in SetToNext::..`
    // is that loop's form.
    refused(
        "unsafe { stack_obj = 0; } while let Some(o: Object) = SetToNext::all().step() { o.attr[1] = 2; } false",
        "'Some(o: Object)' names the object the cursor holds",
    );
}

// ---- the parse ------------------------------------------------------------------------------

#[test]
fn the_loop_is_spanned_at_its_let() {
    // A rule reading the source at a loop's span (the lint's `while_true`) reads `let`, so it
    // takes the desugared `while true` for neither `while true` nor a `while` with a test.
    let src = obj("while let Some(o: Object) = find_best_object(prep) { o.attr[1] = 2; } false");
    let file = sims_antics::v2::parse_v2_file(&src).expect("parses");
    let (line, column) = position(&src, "let Some(o");
    let tree = format!("{file:?}");
    let want = format!(
        "While {{ span: Span {{ line: {line}, column: {column} }}, cond: Bool(Span {{ line: {line}, column: {column} }}, true)"
    );
    assert!(tree.contains(&want), "want {want}\nin {tree}");
    let head = &tree[tree.find(&want).expect("found")..];
    let body = &head[head.find("body: [").expect("a body")..];
    assert!(body.starts_with("body: [LetSome {"), "{body}");
}
