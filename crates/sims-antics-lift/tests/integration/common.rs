//! The helpers of the `sims-antics-lint` integration tests, with the probe-object wrappers the
//! lift crate's compiler and lift tests share.
//!
//! A wrapper writes the one synthetic object most tests need (`struct Probe`, GUID
//! `0x7E00_0001` in the clean-room range) around the items or tree body a test is about, in the
//! layout the tests used to spell out by hand: the `impl Probe {` line ends where the items'
//! text begins, so a test's literal keeps its own line breaks and the lines and columns a
//! diagnostic reports match the literal's. A text with no line break is one line, which the
//! wrapper indents and puts on a line of its own. Each wrapper returns a `&'static str` (the test
//! process leaks the few kilobytes) so a wrapped source stands wherever a literal did: in a
//! `let`, in an array of cases, or as a call's argument.

#[path = "../../../sims-antics-lint/tests/integration/common.rs"]
mod lint;

pub use lint::*;

/// `text` as written when it has a line break, else one line indented by `indent` between line
/// breaks (`open`: one before it too).
fn block(text: &str, indent: &str, open: bool) -> String {
    if text.is_empty() || text.contains('\n') {
        return text.to_owned();
    }
    format!("{}{indent}{text}\n", if open { "\n" } else { "" })
}

/// The probe object after `prelude` (its `use` lines, free functions or other top-level items).
///
/// `fields` are the struct's fields, each `"name: type"` (the struct derives `Default`) or each
/// `"name: type = value"` (it implements `Default` with those values); none declares
/// `struct Probe {}`. `object_items` follow `NAME` and `GUID` in `impl Object for Probe`
/// (further consts, lifecycle hooks), each line ending with a line break. `items` fill
/// `impl Probe {`, starting on its line (so they open with a line break) and ending with a line
/// break before its closing `}`; empty items write no `impl Probe` block.
pub fn wrap_probe_with(
    prelude: &str,
    fields: &[&str],
    object_items: &str,
    items: &str,
) -> &'static str {
    let fields: Vec<(&str, Option<&str>)> = fields
        .iter()
        .map(|f| match f.split_once(" = ") {
            Some((decl, value)) => (decl, Some(value)),
            None => (*f, None),
        })
        .collect();
    let mut src = prelude.to_owned();
    if fields.is_empty() {
        src.push_str("#[derive(Default)]\nstruct Probe {}\n");
    } else {
        let valued = fields.iter().all(|(_, v)| v.is_some());
        assert!(
            valued || fields.iter().all(|(_, v)| v.is_none()),
            "every field or none takes a value: {fields:?}"
        );
        if !valued {
            src.push_str("#[derive(Default)]\n");
        }
        src.push_str("struct Probe {\n");
        for (decl, _) in &fields {
            src.push_str(&format!("    {decl},\n"));
        }
        src.push_str("}\n");
        if valued {
            src.push_str(
                "\nimpl Default for Probe {\n    fn default() -> Self {\n        Self {\n",
            );
            for (decl, value) in &fields {
                let name = decl.split_once(':').map_or(*decl, |(n, _)| n);
                src.push_str(&format!(
                    "            {name}: {},\n",
                    value.unwrap_or_default()
                ));
            }
            src.push_str("        }\n    }\n}\n");
        }
    }
    let object_items = block(object_items, "    ", false);
    src.push_str(&format!(
        "\nimpl Object for Probe {{\n    const NAME: &str = \"Probe\";\n    const GUID: u32 = 0x7E00_0001;\n{object_items}}}\n"
    ));
    if !items.is_empty() {
        src.push_str(&format!(
            "\nimpl Probe {{{}}}\n",
            block(items, "    ", true)
        ));
    }
    src.leak()
}

/// [`wrap_probe_with`] with no prelude.
pub fn wrap_probe(fields: &[&str], object_items: &str, items: &str) -> &'static str {
    wrap_probe_with("", fields, object_items, items)
}

/// The probe object (no fields, no hooks) with `items` in `impl Probe {`, after `prelude`, as
/// in [`wrap_probe_with`].
pub fn wrap_object_with(prelude: &str, items: &str) -> &'static str {
    wrap_probe_with(prelude, &[], "", items)
}

/// [`wrap_object_with`] with no prelude.
pub fn wrap_object(items: &str) -> &'static str {
    wrap_object_with("", items)
}

/// The probe object with one tree: `head` (`#[bhav(id = 4300)] fn run(&mut self)`, its one
/// attribute and its signature), then `body`, which opens and ends with a line break.
pub fn wrap_tree(head: &str, body: &str) -> &'static str {
    wrap_tree_with("", head, body)
}

/// [`wrap_tree`] after `prelude`, as in [`wrap_probe_with`].
pub fn wrap_tree_with(prelude: &str, head: &str, body: &str) -> &'static str {
    let Some(at) = head.rfind("] fn ") else {
        panic!("`#[attr] fn ..` tree head: {head}");
    };
    let (attr, sig) = (&head[..=at], &head[at + 2..]);
    let body = block(body, "        ", true);
    wrap_object_with(
        prelude,
        &format!("\n    {attr}\n    {sig} {{{body}    }}\n"),
    )
}

/// The probe object whose one tree is `#[bhav(id = 4096)] fn main(&mut self)` running `body`.
pub fn wrap_main(body: &str) -> &'static str {
    wrap_tree("#[bhav(id = 4096)] fn main(&mut self)", body)
}

/// [`wrap_main`] taking the Sim: `fn main(&mut self, sim: &mut Sim)`.
pub fn wrap_sim_main(body: &str) -> &'static str {
    wrap_tree("#[bhav(id = 4096)] fn main(&mut self, sim: &mut Sim)", body)
}

/// Asserts `text` contains each of `wants`, as written.
#[track_caller]
pub fn assert_contains_all(text: &str, wants: &[&str]) {
    for want in wants {
        assert!(text.contains(want), "missing {want:?} in:\n{text}");
    }
}

/// Asserts `a` and `b` compile to the same IFF bytes.
#[track_caller]
pub fn assert_same_bytes(a: &str, b: &str) {
    let (x, y) = (
        crate::v2_helpers::compile_bytes(a),
        crate::v2_helpers::compile_bytes(b),
    );
    assert!(x == y, "bytes differ\n--- a ---\n{a}\n--- b ---\n{b}");
}
