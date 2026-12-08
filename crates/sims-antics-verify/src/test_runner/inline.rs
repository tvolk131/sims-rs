//! Running an `.antics` object's inline `#[test] fn`s on `sims-vm` (v3.2 Wave 6E-2A).
//!
//! An object's tests are built with [`sims_antics::compile_v2_source_with_tests`] (or
//! [`sims_antics::compile_v2_object_file_with_tests`]): the production object plus one
//! private tree per test. Each test then runs in a fresh, isolated lot of its own, built as
//! the `.test.toml` runner builds one ([`super::run_test_file`]):
//!
//! - the object is made by the VM's factory, which runs its Init (and makes every tile of a
//!   multi-tile object), so a test starts from what `init` / `Default` leave;
//! - a test that takes `sim` (`fn t(&mut self, sim: &mut Sim)`, [`sims_antics::CompiledTest::needs_sim`])
//!   gets a test Sim as object 1 and runs on the Sim's thread with the object as its stack
//!   object, as an interaction runs: its running action is a player-picked one on the object
//!   (menu priority, so a `cancel_on_abort` loop does not read the bare thread as a cancel),
//!   which counts the Sim as a user of the object until the test's frame returns.
//!   Its turns are lot updates, at most [`InlineTestOptions::turns`] and never more than
//!   [`DEFAULT_SIM_TURNS`]. A lot update ticks the object too, so a Main of the
//!   object (or of one of its tiles) that returned at once on its first turn, as v2's
//!   default Main does, is replaced by an idle loop, which the outcome reports
//!   ([`InlineTestOutcome::assumptions`]);
//! - any other test runs as the object, a synchronous call (as the game runs a callback)
//!   under [`InlineTestOptions::budget`] instructions.
//!
//! A test passes or fails as Wave 6E-1 defines it ([`sims_antics::CompiledTest::passes`]): a test passes
//! at the true exit (the body returned, or `-> bool` returned `true`), and a
//! `#[should_panic]` test passes at the error exit only. The error exit is the test thread's
//! own explicit error branch (node 253), in the test's tree or any tree it calls, which is
//! where `assert!`, `assert_eq!`, `assert_ne!`, `panic!()` and a failed `?` go. Nothing else
//! counts as a panic: a setup failure (the build, the object's Init), another VM trap
//! (a missing tree, an unported primitive, a check tree or Init the test's code started
//! that failed), running out of time, a dialog no one answers, or the lot update stopping on
//! another object all fail the test, `#[should_panic]` or not.
//!
//! `sims-antics-verify` holds this, not `sims-antics`, because `sims-antics` must not depend on
//! `sims-vm`.

use super::harness::inline_run;
use sims_antics::error::{Error, Result};
use sims_antics::{
    CompiledTestObject, PackResolverConfig, TestExit, compile_v2_object_file_with_tests,
    compile_v2_source_with_tests,
};
use std::path::{Path, PathBuf};

/// The most lot updates a `sim` test runs for, and the default: the turns before the test
/// Sim's first motive decay, which stops a run (the test lot has no global tuning, so motives
/// past a decay are not the game's).
pub const DEFAULT_SIM_TURNS: u32 = 60;

/// Limits for one test's run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InlineTestOptions {
    /// The most instructions a test that runs as the object may run before it times out.
    pub budget: usize,
    /// The most lot updates a `sim` test may take before it times out. Each update runs at
    /// most the game's per-turn limit (`sims_vm::TICK_BUDGET`) on each thread; a Sim thread
    /// that runs past it times out. A value above [`DEFAULT_SIM_TURNS`] counts as that, since
    /// the test Sim's first motive decay ends the run.
    pub turns: u32,
}

impl Default for InlineTestOptions {
    fn default() -> Self {
        Self {
            budget: super::DEFAULT_BUDGET,
            turns: DEFAULT_SIM_TURNS,
        }
    }
}

/// One test's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineTestOutcome {
    /// The test's name (its `fn` name).
    pub name: String,
    /// Its tree's ID in the test build.
    pub bhav_id: u16,
    pub should_panic: bool,
    pub returns_bool: bool,
    /// It ran on the test Sim's thread ([`sims_antics::CompiledTest::needs_sim`]).
    pub needs_sim: bool,
    pub passed: bool,
    /// The exit its tree ended at; `None` when the run ended another way (a setup error,
    /// another VM trap, a timeout).
    pub exit: Option<TestExit>,
    /// Why it failed, one line; `None` when it passed.
    pub reason: Option<String>,
    /// The instructions a test that runs as the object ran (the budget, when it ran out);
    /// 0 for a `sim` test, whose instructions run inside lot updates.
    pub steps: usize,
    /// The lot updates a `sim` test took; 0 for a test that runs as the object.
    pub turns: u32,
    /// What the run assumed that the game would not do (an idle loop in place of a Main
    /// that returned), one line each. A pass holds only under them.
    pub assumptions: Vec<String>,
}

/// One object file's tests, in source order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineTestReport {
    /// The source file (or the in-memory source's name).
    pub path: PathBuf,
    pub tests: Vec<InlineTestOutcome>,
}

impl InlineTestReport {
    #[must_use]
    pub fn passed(&self) -> usize {
        self.tests.iter().filter(|t| t.passed).count()
    }

    #[must_use]
    pub fn failed(&self) -> usize {
        self.tests.len() - self.passed()
    }

    /// The failed tests, one line each: `path: name: reason`.
    #[must_use]
    pub fn failures(&self) -> Vec<String> {
        self.tests
            .iter()
            .filter(|t| !t.passed)
            .map(|t| {
                format!(
                    "{}: {}: {}",
                    self.path.display(),
                    t.name,
                    t.reason.as_deref().unwrap_or("failed")
                )
            })
            .collect()
    }
}

/// Runs the tests of an object already built with its tests. `name` names the object file
/// for messages; its stem names the lot's file.
pub fn run_compiled_inline_tests(
    name: &str,
    compiled: &CompiledTestObject,
    options: &InlineTestOptions,
) -> Result<InlineTestReport> {
    let slug = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("inline-tests");
    Ok(InlineTestReport {
        path: PathBuf::from(name),
        tests: inline_run::run_tests(slug, compiled, options).map_err(|e| e.with_context(name))?,
    })
}

/// Builds an in-memory `.antics` v2 object with its tests
/// ([`compile_v2_source_with_tests`]) and runs every test. An error is a problem with the
/// source (a compile error, a test body that names something undefined) or with the lot,
/// not a failing test.
pub fn run_inline_tests_source(
    name: &str,
    source: &str,
    config: &PackResolverConfig,
    options: &InlineTestOptions,
) -> Result<InlineTestReport> {
    let compiled =
        compile_v2_source_with_tests(name, source, config).map_err(|e| e.with_context(name))?;
    run_compiled_inline_tests(name, &compiled, options)
}

/// Builds an `.antics` v2 object file with its tests
/// ([`compile_v2_object_file_with_tests`], `pack` for its `use crate::...` imports) and runs
/// every test.
pub fn run_inline_tests_file(
    path: &Path,
    pack: Option<&Path>,
    options: &InlineTestOptions,
) -> Result<InlineTestReport> {
    let compiled = compile_v2_object_file_with_tests(path, pack)
        .map_err(|e| e.with_context(path.display()))?;
    let mut report = run_compiled_inline_tests(&path.display().to_string(), &compiled, options)?;
    report.path = path.to_path_buf();
    Ok(report)
}

/// Runs the tests of every `*.antics` object file in `dir` (not its subdirectories), sorted
/// by path. A file with no tests gives a report with none.
pub fn run_inline_tests_dir(
    dir: &Path,
    pack: Option<&Path>,
    options: &InlineTestOptions,
) -> Result<Vec<InlineTestReport>> {
    antics_files(dir)?
        .iter()
        .map(|path| run_inline_tests_file(path, pack, options))
        .collect()
}

/// The `*.antics` files directly in `dir`, sorted.
// The listing is sorted before use, so its order never depends on the filesystem.
#[allow(clippy::disallowed_methods)]
fn antics_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let meta = std::fs::symlink_metadata(dir)
        .map_err(|e| Error::new(format!("cannot access {}: {e}", dir.display())))?;
    if !meta.is_dir() {
        return Err(Error::new(format!(
            "{} is not a directory (a symlink is refused)",
            dir.display()
        )));
    }
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)
        .map_err(|e| Error::new(format!("cannot read {}: {e}", dir.display())))?
    {
        let entry = entry.map_err(|e| Error::new(format!("cannot read {}: {e}", dir.display())))?;
        let ty = entry
            .file_type()
            .map_err(|e| Error::new(format!("cannot read {}: {e}", dir.display())))?;
        let p = entry.path();
        if ty.is_file() && p.extension().is_some_and(|e| e == "antics") {
            out.push(p);
        }
    }
    out.sort();
    Ok(out)
}
