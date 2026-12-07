//! Compile and assertion helpers shared by the `v2_*` integration test modules.
//!
//! Each helper compiles an in-memory source with the default pack resolver, under
//! [`SOURCE_NAME`] unless it takes a `name`, and panics with the source on failure
//! ([`try_compile`] returns the error's text instead). Every helper that asserts or panics on
//! behalf of a test is `#[track_caller]` and panics in its own body (not in a closure), so a
//! failure points at the test's line. The `sims-antics-lint` and `sims-antics-lift` test
//! binaries include this file and add their lint and lift helpers.

use sims_antics::CompiledObject;
use sims_antics::v2::{
    PackResolverConfig, compile_expanded_v2_object, compile_v2_source, expand_v2_source_to_objects,
};
use sims_formats::iff::Iff;

/// The file name every unnamed helper compiles and lints its source under.
pub const SOURCE_NAME: &str = "probe.antics";

// ---- compile -------------------------------------------------------------------------------

/// Compiles `src`, or returns the error's text.
pub fn try_compile(src: &str) -> Result<Vec<u8>, String> {
    compile_v2_source(SOURCE_NAME, src, &PackResolverConfig::default())
        .map(|c| c.iff_bytes)
        .map_err(|e| e.to_string())
}

/// The IFF bytes `src` compiles to.
#[track_caller]
pub fn compile_bytes(src: &str) -> Vec<u8> {
    compile_object(src).iff_bytes
}

/// The object `src` compiles to.
#[track_caller]
pub fn compile_object(src: &str) -> CompiledObject {
    match compile_v2_source(SOURCE_NAME, src, &PackResolverConfig::default()) {
        Ok(object) => object,
        Err(e) => panic!("expected compile ok, got: {e}\n--- source ---\n{src}"),
    }
}

/// The parsed IFF `src` compiles to.
#[track_caller]
pub fn compile_iff(src: &str) -> Iff {
    Iff::parse(compile_bytes(src)).expect("parse IFF")
}

/// The object `src` compiles to under the file name `name`.
#[track_caller]
pub fn compile_named(name: &str, src: &str) -> CompiledObject {
    match compile_v2_source(name, src, &PackResolverConfig::default()) {
        Ok(object) => object,
        Err(e) => panic!("{name} must compile: {e}\n{src}"),
    }
}

/// The bytes of every object `src` declares, in order.
#[track_caller]
pub fn compile_each(src: &str) -> Vec<Vec<u8>> {
    let compiled = expand_v2_source_to_objects(SOURCE_NAME, src, &PackResolverConfig::default())
        .and_then(|objects| {
            objects
                .into_iter()
                .map(|o| compile_expanded_v2_object(o).map(|c| c.iff_bytes))
                .collect()
        });
    match compiled {
        Ok(bytes) => bytes,
        Err(e) => panic!("must compile: {e}\n{src}"),
    }
}

/// The text of the error `src` fails to compile with.
#[track_caller]
pub fn compile_err(src: &str) -> String {
    match compile_v2_source(SOURCE_NAME, src, &PackResolverConfig::default()) {
        Ok(_) => panic!("expected a compile error\n--- source ---\n{src}"),
        Err(e) => e.to_string(),
    }
}

/// Asserts `src` fails to compile with a message containing `needle`.
#[track_caller]
pub fn expect_err(src: &str, needle: &str) {
    expect_err_named(SOURCE_NAME, src, needle);
}

/// Asserts `src`, compiled under the file name `name`, fails with a message containing `needle`.
#[track_caller]
pub fn expect_err_named(name: &str, src: &str, needle: &str) {
    let err = compile_v2_source(name, src, &PackResolverConfig::default())
        .expect_err(&format!("{name} must fail:\n{src}"));
    assert!(
        err.message.contains(needle),
        "{name}: expected '{needle}' in: {err}"
    );
}

// ---- lower ---------------------------------------------------------------------------------

/// The `.air` of the first object `src` declares.
#[track_caller]
pub fn air(src: &str) -> String {
    air_named(SOURCE_NAME, src)
}

/// The `.air` of the first object `src`, under the file name `name`, declares.
#[track_caller]
pub fn air_named(name: &str, src: &str) -> String {
    let objects = match expand_v2_source_to_objects(name, src, &PackResolverConfig::default()) {
        Ok(objects) => objects,
        Err(e) => panic!("{name} must expand: {e}\n{src}"),
    };
    objects.into_iter().next().expect("one object").air_source()
}

/// The `.air` of the one object `src`, under the file name `name`, declares, once `src` is
/// known to compile.
#[track_caller]
pub fn expand(name: &str, src: &str) -> String {
    compile_named(name, src);
    air_named(name, src)
}

/// The trimmed lines of the tree labelled `name` in `air`, from its header up to its closing
/// `}`.
#[track_caller]
pub fn tree_lines(air: &str, name: &str) -> Vec<String> {
    let Some(at) = air.find(&format!("\"{name}\"")) else {
        panic!("tree {name} in .air:\n{air}");
    };
    let start = air[..at].rfind('\n').map_or(0, |i| i + 1);
    air[start..]
        .lines()
        .take_while(|l| *l != "}")
        .map(|l| l.trim().to_owned())
        .collect()
}

// ---- text ----------------------------------------------------------------------------------

/// The 1-based number of the first line of `src` containing `needle`.
#[track_caller]
pub fn line_of(src: &str, needle: &str) -> usize {
    let Some(index) = src.lines().position(|l| l.contains(needle)) else {
        panic!("{needle:?} not in source");
    };
    index + 1
}

/// The 1-based line and column of the first `needle` in `src`.
#[track_caller]
pub fn position(src: &str, needle: &str) -> (usize, usize) {
    let found = src
        .lines()
        .enumerate()
        .find_map(|(i, l)| l.find(needle).map(|c| (i + 1, c + 1)));
    let Some(at) = found else {
        panic!("{needle:?} not in source");
    };
    at
}

// ---- spellings ----------------------------------------------------------------------------------

/// Asserts `lifted` contains every one of `spellings`.
#[track_caller]
pub fn has(lifted: &str, spellings: &[&str]) {
    for s in spellings {
        assert!(
            crate::common::spells(lifted, s),
            "missing {s:?} in:\n{lifted}"
        );
    }
}

/// Asserts `lifted` contains none of `spellings`.
#[track_caller]
pub fn lacks(lifted: &str, spellings: &[&str]) {
    for s in spellings {
        assert!(!lifted.contains(s), "unexpected {s:?} in:\n{lifted}");
    }
}
