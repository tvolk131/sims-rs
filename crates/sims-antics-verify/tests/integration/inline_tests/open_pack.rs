//! The open-pack objects' inline `#[test]` suites: they pass on the VM, and they leave
//! the pack itself as it was. Taking every test out of a file changes no byte of the
//! object a production build makes from it, and the pack's lock proofs still hold.

use sims_antics::{
    PackResolverConfig, compile_v2_object_file, compile_v2_pack_dir, compile_v2_source,
    compile_v2_source_with_tests,
};
use sims_antics_verify::{InlineTestOptions, run_inline_tests_dir, verify_pack_safety};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The objects that carry an inline test suite, at the least.
const OBJECTS_WITH_TESTS: usize = 8;
/// The lock invariants `sims-antics verify open-pack` proves.
const LOCK_INVARIANTS: usize = 99;

fn open_pack() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the workspace root")
        .join("open-pack")
}

/// The pack's object files, by file stem (the pack build's slug), in name order.
#[allow(
    clippy::disallowed_methods,
    reason = "the listing goes into a BTreeMap, which sorts it"
)]
fn object_files(pack: &Path) -> BTreeMap<String, PathBuf> {
    let mut files = BTreeMap::new();
    for entry in std::fs::read_dir(pack.join("objects")).expect("open-pack/objects") {
        let path = entry.expect("a directory entry").path();
        if path.extension().is_some_and(|e| e == "antics") {
            let stem = path.file_stem().expect("a file stem").to_string_lossy();
            files.insert(stem.into_owned(), path);
        }
    }
    files
}

#[test]
fn open_pack_inline_tests_pass() {
    let pack = open_pack();
    let reports = run_inline_tests_dir(
        &pack.join("objects"),
        Some(&pack),
        &InlineTestOptions::default(),
    )
    .expect("open-pack objects build with their tests");
    let failures: Vec<String> = reports.iter().flat_map(|r| r.failures()).collect();
    assert!(failures.is_empty(), "{failures:#?}");
    let with_tests = reports.iter().filter(|r| !r.tests.is_empty()).count();
    assert!(
        with_tests >= OBJECTS_WITH_TESTS,
        "only {with_tests} open-pack objects have inline tests"
    );
    assert_eq!(reports.len(), object_files(&pack).len());
}

/// A production build leaves tests out: each object file, built as it stands, makes the
/// same bytes as the file with every test taken out of its source, and the pack build
/// makes the same objects again.
#[test]
fn inline_tests_leave_the_production_build_byte_identical() {
    let pack = open_pack();
    let config = PackResolverConfig::from_pack_dir(&pack).expect("the pack's resolver");
    let files = object_files(&pack);
    let mut built = BTreeMap::new();
    let mut stripped_files = 0;
    for (stem, path) in &files {
        let name = format!("{stem}.antics");
        let source = std::fs::read_to_string(path).expect("an object file");
        let stripped = strip_tests(&source);
        let without = compile_v2_source_with_tests(&name, &stripped, &config)
            .unwrap_or_else(|e| panic!("{name} without its tests: {e}"));
        assert!(
            without.tests.is_empty(),
            "{name}: tests left after stripping"
        );
        if stripped != source {
            stripped_files += 1;
            let with = compile_v2_source_with_tests(&name, &source, &config)
                .unwrap_or_else(|e| panic!("{name} with its tests: {e}"));
            assert!(!with.tests.is_empty(), "{name}: stripped but has no tests");
        }
        let production =
            compile_v2_object_file(path, Some(&pack)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let untested = compile_v2_source(&name, &stripped, &config)
            .unwrap_or_else(|e| panic!("{name} without its tests: {e}"));
        assert!(
            production.iff_bytes == untested.iff_bytes,
            "{name}: its tests change the production build"
        );
        built.insert(stem.clone(), production.iff_bytes);
    }
    assert!(stripped_files >= OBJECTS_WITH_TESTS, "{stripped_files}");

    let compiled = compile_v2_pack_dir(&pack).expect("open-pack builds");
    assert_eq!(compiled.objects.len(), files.len());
    for entry in &compiled.objects {
        let bytes = built
            .get(&entry.slug)
            .unwrap_or_else(|| panic!("no object file for pack object '{}'", entry.slug));
        assert!(
            *bytes == entry.object.iff_bytes,
            "{}: the pack build differs from the file's",
            entry.slug
        );
    }
}

#[test]
fn open_pack_lock_proofs_still_hold() {
    let compiled = compile_v2_pack_dir(&open_pack()).expect("open-pack builds");
    let report = verify_pack_safety(&compiled).expect("open-pack verifies");
    assert!(report.is_ok(), "{report:#?}");
    assert_eq!(report.total_violations(), 0);
    assert_eq!(report.total_locks_verified(), LOCK_INVARIANTS);
}

#[test]
fn strip_tests_takes_out_tests_and_nothing_else() {
    let source = r#"impl Thing {
    fn keep(&self) -> bool {
        true
    }

    /// Checks "}" in a string and } in a comment.
    #[test]
    #[should_panic]
    fn gone(&self) {
        let s = "a } b { c \" }";
        // } {
        if self.keep() {
            panic!();
        }
    }
}

impl Thing {
    #[test] // a comment after the attribute
    fn also_gone(&self) {
        /* a } in a block comment,
           over two lines { */
        assert!(self.keep() /* } */);
    }

    #[test] fn on_one_line(&self) { assert!(self.keep()); }
}
"#;
    let want = "impl Thing {
    fn keep(&self) -> bool {
        true
    }
}
";
    assert_eq!(strip_tests(source), want);
}

/// `source` with every `#[test]` fn taken out (a line starting `#[test]`, whatever follows
/// it on the line): the attributes, doc comments and comments just above it, the fn to its closing brace, the blank line before it, and any `impl`
/// block that holds nothing else.
fn strip_tests(source: &str) -> String {
    let mut lines: Vec<&str> = source.lines().collect();
    while let Some(at) = lines
        .iter()
        .position(|l| l.trim_start().starts_with("#[test]"))
    {
        let mut start = at;
        while start > 0 {
            let above = lines[start - 1].trim();
            if above.starts_with("#[") || above.starts_with("//") {
                start -= 1;
            } else {
                break;
            }
        }
        let end = closing_line(&lines, at);
        if start > 0 && lines[start - 1].trim().is_empty() {
            start -= 1;
        }
        lines.drain(start..=end);
        // An `impl` block left empty goes too, with the blank line before it.
        if start > 0
            && lines.get(start).is_some_and(|l| l.trim() == "}")
            && lines[start - 1].trim_start().starts_with("impl ")
        {
            let mut from = start - 1;
            if from > 0 && lines[from - 1].trim().is_empty() {
                from -= 1;
            }
            lines.drain(from..=start);
        }
    }
    let mut out = lines.join("\n");
    if source.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// The line holding the brace that closes the first `{` at or after line `from`, skipping
/// braces in string literals, `//` comments and `/* */` comments (which may span lines).
fn closing_line(lines: &[&str], from: usize) -> usize {
    let mut depth = 0usize;
    let mut opened = false;
    let mut in_block = false;
    for (i, line) in lines.iter().enumerate().skip(from) {
        let mut chars = line.chars().peekable();
        let mut in_string = false;
        while let Some(c) = chars.next() {
            if in_block {
                if c == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    in_block = false;
                }
                continue;
            }
            match c {
                '\\' if in_string => {
                    chars.next();
                }
                '"' => in_string = !in_string,
                '/' if !in_string && chars.peek() == Some(&'/') => break,
                '/' if !in_string && chars.peek() == Some(&'*') => {
                    chars.next();
                    in_block = true;
                }
                '{' if !in_string => {
                    depth += 1;
                    opened = true;
                }
                '}' if !in_string => {
                    depth -= 1;
                    if opened && depth == 0 {
                        return i;
                    }
                }
                _ => {}
            }
        }
    }
    panic!("no closing brace for the test at line {}", from + 1);
}
