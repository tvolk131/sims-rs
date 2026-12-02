//! Tests for the spec parser and, under `vm-replay`, the harness.

use super::*;

mod reports;
mod spec_file;
mod spec_inputs;

/// A scratch directory of this test process under the system temp folder, removed (with
/// everything in it) when the guard drops, so a test run leaves `$TMPDIR` as it found it.
struct ScratchDir(PathBuf);

impl ScratchDir {
    /// A fresh, empty `sims-antics-test-runner-<pid>-<name>` directory (a leftover from an
    /// earlier run of the same process id is cleared first).
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "sims-antics-test-runner-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl std::ops::Deref for ScratchDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const HEAD: &str = "[subject]\nantics = \"obj.antics\"\n";

fn parse(text: &str) -> Result<TestFile> {
    TestFile::parse(text, Path::new("/specs"))
}

fn parse_ok(text: &str) -> TestFile {
    parse(text).unwrap_or_else(|e| panic!("{e}\n---\n{text}"))
}

/// The error a spec gives, which must contain every fragment.
fn parse_err(text: &str, fragments: &[&str]) {
    let e = match parse(text) {
        Ok(f) => panic!("parsed:\n{text}\n{f:#?}"),
        Err(e) => e.to_string(),
    };
    for f in fragments {
        assert!(e.contains(f), "`{e}` lacks `{f}`\n---\n{text}");
    }
}

/// A one-case file around `case` (the `[[test]]` body).
fn one(case: &str) -> String {
    format!("{HEAD}[sim]\n\n[[test]]\nname = \"t\"\n{case}\n")
}

fn one_case(case: &str) -> TestCase {
    parse_ok(&one(case)).cases.remove(0)
}

// ---------------------------------------------------------------------------------------
// Collecting files
// ---------------------------------------------------------------------------------------

fn open_pack() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../open-pack")
}

// ---------------------------------------------------------------------------------------
// The harness
// ---------------------------------------------------------------------------------------

#[cfg(feature = "vm-replay")]
mod harness_tests;
