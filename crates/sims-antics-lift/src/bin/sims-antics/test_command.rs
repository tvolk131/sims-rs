//! `sims-antics test`: runs `.antics` objects' inline `#[test] fn`s and `*.test.toml` unit
//! tests on a live `sims-vm` lot, reported as `cargo test` reports
//! (`docs/decisions/20261208-antics-v3-2-wave6e2b-cli-test.md`).
//!
//! A path is a `.antics` object file, a `*.test.toml` file, or a directory walked
//! recursively for both (sorted, symlinks skipped). In a directory, a `.antics` file that
//! declares no object (a pack's `common/` and `templates/` modules) has no tests of its own
//! and is skipped, as is a `.air` (Antics IR) file that shares the extension. Every file with
//! a test is built (and an object file built with its tests, as `check --tests` builds it),
//! even when `--filter` selects none of them: a file that fails to build fails the run.

use super::*;
use sims_antics::v2::ast::V2Item;
use sims_antics_verify::test_runner::inline::{
    InlineTestOptions, InlineTestOutcome, run_compiled_inline_tests,
};
use sims_antics_verify::test_runner::{CaseReport, TestFile, run_test_file};

/// The JSON report's schema version.
const JSON_VERSION: u32 = 1;

/// Where a test comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// An `.antics` object's `#[test] fn`.
    Inline,
    /// A case of a `*.test.toml` file.
    Toml,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Inline => "inline",
            Kind::Toml => "toml",
        }
    }
}

/// `sims-antics test` flags.
#[derive(Debug, Default)]
struct TestArgs {
    paths: Vec<PathBuf>,
    filter: Option<String>,
    json: bool,
    list: bool,
}

fn parse_test_args(args: &[OsString]) -> Result<Option<TestArgs>, CliError> {
    let mut parsed = TestArgs::default();
    let mut end_of_flags = false;
    let mut i = 1usize;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if !end_of_flags {
            if let Some(s) = arg.to_str() {
                match s {
                    "--" => {
                        end_of_flags = true;
                        continue;
                    }
                    "-h" | "--help" => {
                        print_usage();
                        return Ok(None);
                    }
                    "--json" => {
                        parsed.json = true;
                        continue;
                    }
                    "--list" => {
                        parsed.list = true;
                        continue;
                    }
                    "--filter" => {
                        let val = args
                            .get(i)
                            .ok_or_else(|| "missing substring after --filter".to_owned())?;
                        let val = os_arg_to_str(val, "--filter")?;
                        // `--filter --json` is a forgotten value, not a filter: a substring
                        // that starts with `-` is written `--filter=<substr>`.
                        if val.starts_with('-') {
                            return Err(format!(
                                "missing substring after --filter (got flag '{val}'; write --filter=<substr> for a substring starting with '-')"
                            )
                            .into());
                        }
                        set_filter(&mut parsed, val)?;
                        i += 1;
                        continue;
                    }
                    other if other.starts_with("--filter=") => {
                        set_filter(&mut parsed, &other["--filter=".len()..])?;
                        continue;
                    }
                    other if other.starts_with('-') => {
                        return Err(format!("unknown flag '{other}'").into());
                    }
                    _ => {}
                }
            } else if os_arg_starts_with_dash(arg) {
                return Err(
                    "unknown non-UTF-8 flag (use '--' before file paths starting with '-')"
                        .to_owned()
                        .into(),
                );
            }
        }
        parsed.paths.push(PathBuf::from(arg));
    }
    if parsed.paths.is_empty() {
        return Err(
            "test requires at least one <file.antics|file.test.toml|dir>"
                .to_owned()
                .into(),
        );
    }
    Ok(Some(parsed))
}

fn set_filter(parsed: &mut TestArgs, val: &str) -> Result<(), CliError> {
    if parsed.filter.is_some() {
        return Err("duplicate --filter flag".to_owned().into());
    }
    parsed.filter = Some(val.to_owned());
    Ok(())
}

/// One file to test.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Suite {
    path: PathBuf,
    kind: Kind,
    /// Named on the command line (not found in a directory): a `.antics` file that declares
    /// no object is then an error rather than skipped.
    explicit: bool,
}

fn is_test_toml(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with(".test.toml"))
}

fn is_antics(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "antics")
}

/// The files under `paths`: a file as given (a `.antics` or `*.test.toml` file), a
/// directory walked recursively for both, sorted, skipping symlinks. A path named twice runs
/// once.
fn discover_suites(paths: &[PathBuf]) -> Result<Vec<Suite>, CliError> {
    // The listing is sorted before use, so its order never depends on the filesystem.
    #[allow(clippy::disallowed_methods)]
    fn walk(dir: &Path, out: &mut Vec<Suite>) -> Result<(), CliError> {
        let shown = sanitize_path_display(dir);
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(dir).map_err(|e| format!("failed to read {shown}: {e}"))? {
            let entry = entry.map_err(|e| format!("failed to read {shown}: {e}"))?;
            let ty = entry
                .file_type()
                .map_err(|e| format!("failed to read {shown}: {e}"))?;
            entries.push((entry.path(), ty));
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        for (path, ty) in entries {
            // `DirEntry::file_type` does not follow a symlink: one is neither, and skipped.
            if ty.is_dir() {
                walk(&path, out)?;
            } else if ty.is_file() {
                let kind = if is_test_toml(&path) {
                    Kind::Toml
                } else if is_antics(&path) {
                    Kind::Inline
                } else {
                    continue;
                };
                out.push(Suite {
                    path,
                    kind,
                    explicit: false,
                });
            }
        }
        Ok(())
    }
    let mut out: Vec<Suite> = Vec::new();
    for typed in paths {
        let shown = sanitize_path_display(typed);
        // `alias/` and `alias/.` name what `alias` links to: their components name `alias`.
        let path: PathBuf = typed.components().collect();
        let path = &path;
        if path.as_os_str().is_empty() {
            return Err(format!("failed to access {shown}: empty path").into());
        }
        refuse_typed_symlinks(path, &shown)?;
        let meta = std::fs::symlink_metadata(path)
            .map_err(|e| format!("failed to access {shown}: {e}"))?;
        if meta.file_type().is_symlink() {
            return Err(format!("refusing symlink {shown}").into());
        }
        if meta.is_dir() {
            let before = out.len();
            walk(path, &mut out)?;
            if out.len() == before {
                return Err(format!("no .antics or *.test.toml files under {shown}").into());
            }
        } else if meta.is_file() {
            let kind = if is_test_toml(path) {
                Kind::Toml
            } else if is_antics(path) {
                Kind::Inline
            } else {
                return Err(format!("{shown} is not a .antics or *.test.toml file").into());
            };
            out.push(Suite {
                path: path.clone(),
                kind,
                explicit: true,
            });
        } else {
            return Err(format!("{shown} is not a regular file or directory").into());
        }
    }
    // One run per file, however it is spelled; named on the command line if any input named
    // it there.
    let mut first: BTreeMap<PathBuf, usize> = BTreeMap::new();
    let mut kept: Vec<Suite> = Vec::new();
    for suite in out {
        let key = std::fs::canonicalize(&suite.path).unwrap_or_else(|_| suite.path.clone());
        if let Some(&at) = first.get(&key) {
            kept[at].explicit |= suite.explicit;
        } else {
            first.insert(key, kept.len());
            kept.push(suite);
        }
    }
    Ok(kept)
}

/// Refuses a symlink among the components of a relative `path` as typed (`alias/x.antics`
/// with `alias` a link), as discovery refuses a linked input and skips a linked entry. An
/// absolute path's components are not checked (a system prefix such as `/tmp` may be a link);
/// the `.antics` loader still refuses a linked component inside the pack.
fn refuse_typed_symlinks(path: &Path, shown: &str) -> Result<(), CliError> {
    if path.is_absolute() {
        return Ok(());
    }
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component);
        if let std::path::Component::Normal(_) = component
            && std::fs::symlink_metadata(&prefix).is_ok_and(|m| m.file_type().is_symlink())
        {
            return Err(format!(
                "refusing {shown}: its component {} is a symlink",
                sanitize_path_display(&prefix)
            )
            .into());
        }
    }
    Ok(())
}

/// A test found in a file, before it runs.
#[derive(Debug, Clone)]
struct Listed {
    name: String,
    should_panic: bool,
}

/// A file read and parsed: its tests, in source order.
#[derive(Debug)]
struct Loaded {
    suite: Suite,
    /// The path as found, unsanitized: test IDs, `--filter` and `--json` use it, and text
    /// output sanitizes it.
    file: String,
    tests: Vec<Listed>,
    /// The parsed `*.test.toml` file, kept for the run.
    toml: Option<TestFile>,
}

/// What reading a file gave.
enum LoadOutcome {
    Loaded(Box<Loaded>),
    /// Not a test file: a module that declares no object, or not `.antics` v2. The note says
    /// why (printed to stderr outside `--json`).
    Skipped(String),
    Error(String),
}

fn load_suite(suite: &Suite) -> LoadOutcome {
    let shown = sanitize_path_display(&suite.path);
    match suite.kind {
        Kind::Toml => match TestFile::read(&suite.path) {
            Ok(file) => LoadOutcome::Loaded(Box::new(Loaded {
                tests: file
                    .cases
                    .iter()
                    .map(|c| Listed {
                        name: c.name.clone(),
                        should_panic: false,
                    })
                    .collect(),
                suite: suite.clone(),
                file: suite.path.display().to_string(),
                toml: Some(file),
            })),
            Err(e) => LoadOutcome::Error(e.to_string()),
        },
        Kind::Inline => {
            let source = match read_regular_text_file(&suite.path) {
                Ok(s) => s,
                Err(CliError::Message(m)) => return LoadOutcome::Error(m),
                Err(other) => return LoadOutcome::Error(format!("{other:?}")),
            };
            if !is_v2_source(&source) {
                // A `.air` (Antics IR) file shares the extension; it has no `#[test] fn`s. A
                // file that is neither (a v2 file the heuristic misses, cut short) is broken,
                // not skipped.
                if let Err(e) = compile_air(&source) {
                    return LoadOutcome::Error(format!(
                        "neither .antics v2 nor a valid .air module: {e}"
                    ));
                }
                return if suite.explicit {
                    LoadOutcome::Error(
                        "a .air module, not .antics v2 (no #[test] fns to run)".to_owned(),
                    )
                } else {
                    LoadOutcome::Skipped(format!("skipping {shown} (.air, not .antics v2)"))
                };
            }
            let parsed = match sims_antics::v2::parse_v2_file(&source) {
                Ok(p) => p,
                Err(e) => return LoadOutcome::Error(e.to_string()),
            };
            let declares_object = parsed.items.iter().any(|i| matches!(i, V2Item::Object(_)));
            if !declares_object {
                if !parsed.tests.is_empty() {
                    return LoadOutcome::Error(
                        "declares #[test] fns but no object to run them in".to_owned(),
                    );
                }
                return if suite.explicit {
                    LoadOutcome::Error(
                        "declares no object, so it has no tests of its own (a module's code is \
                         tested from the objects that use it)"
                            .to_owned(),
                    )
                } else {
                    LoadOutcome::Skipped(String::new())
                };
            }
            LoadOutcome::Loaded(Box::new(Loaded {
                tests: parsed
                    .tests
                    .iter()
                    .map(|t| Listed {
                        name: t.name().to_owned(),
                        should_panic: t.should_panic,
                    })
                    .collect(),
                suite: suite.clone(),
                file: suite.path.display().to_string(),
                toml: None,
            }))
        }
    }
}

/// `file::name`, the test's ID, which `--filter` matches (unsanitized: text output passes it
/// through [`sanitize_single_line`]).
fn test_id(file: &str, name: &str) -> String {
    format!("{file}::{name}")
}

fn selected(filter: Option<&str>, id: &str) -> bool {
    filter.is_none_or(|f| id.contains(f))
}

/// One selected test's result.
#[derive(Debug, Clone)]
struct TestResult {
    file: String,
    name: String,
    kind: Kind,
    should_panic: bool,
    passed: bool,
    /// Why it failed, one line (a `.test.toml` case's mismatches joined with `; `); `None`
    /// when it passed.
    reason: Option<String>,
    /// Why it failed, one line per mismatch (`field: expected X, got Y`, as the `.test.toml`
    /// runner reports them; an inline test has one); empty when it passed.
    failures: Vec<String>,
    /// Instructions an inline test that runs as the object ran; `None` for a toml case.
    steps: Option<usize>,
    /// Lot updates an inline `sim` test took; `None` for a toml case.
    turns: Option<u32>,
    assumptions: Vec<String>,
}

impl TestResult {
    fn id(&self) -> String {
        test_id(&self.file, &self.name)
    }

    fn from_inline(file: &str, o: &InlineTestOutcome) -> Self {
        Self {
            file: file.to_owned(),
            name: o.name.clone(),
            kind: Kind::Inline,
            should_panic: o.should_panic,
            passed: o.passed,
            reason: if o.passed {
                None
            } else {
                Some(o.reason.clone().unwrap_or_else(|| "failed".to_owned()))
            },
            failures: if o.passed {
                Vec::new()
            } else {
                vec![o.reason.clone().unwrap_or_else(|| "failed".to_owned())]
            },
            steps: Some(o.steps),
            turns: Some(o.turns),
            assumptions: o.assumptions.clone(),
        }
    }

    fn from_toml(file: &str, c: &CaseReport) -> Self {
        Self {
            file: file.to_owned(),
            name: c.name.clone(),
            kind: Kind::Toml,
            should_panic: false,
            passed: c.passed(),
            reason: if c.passed() {
                None
            } else {
                Some(c.failures.join("; "))
            },
            failures: c.failures.clone(),
            steps: None,
            turns: None,
            assumptions: c.assumptions.clone(),
        }
    }
}

/// A file that could not be read, built or run, or (`file` and `kind` `None`) an input the
/// run could not start from.
#[derive(Debug, Clone)]
struct FileError {
    file: Option<String>,
    kind: Option<Kind>,
    message: String,
}

impl FileError {
    fn line(&self) -> String {
        match &self.file {
            Some(f) => {
                // A runner error that already names the file is not prefixed twice.
                let message = self
                    .message
                    .strip_prefix(f.as_str())
                    .and_then(|m| m.strip_prefix(": "))
                    .unwrap_or(&self.message);
                format!(
                    "error: {}: {}",
                    sanitize_single_line(f),
                    sanitize_single_line(message)
                )
            }
            None => format!("error: {}", sanitize_single_line(&self.message)),
        }
    }
}

/// Builds `loaded`'s file with its tests and runs those `filter` selects. A file with no
/// test at all is not built.
fn run_suite(loaded: &Loaded, filter: Option<&str>) -> Result<Vec<TestResult>, String> {
    if loaded.tests.is_empty() {
        return Ok(Vec::new());
    }
    let keep = |name: &str| selected(filter, &test_id(&loaded.file, name));
    match loaded.suite.kind {
        Kind::Inline => {
            let mut compiled =
                sims_antics::compile_v2_object_file_with_tests(&loaded.suite.path, None)
                    .map_err(|e| format!("could not build its tests: {e}"))?;
            compiled.tests.retain(|t| keep(&t.name));
            if compiled.tests.is_empty() {
                return Ok(Vec::new());
            }
            let report = run_compiled_inline_tests(
                &loaded.suite.path.display().to_string(),
                &compiled,
                &InlineTestOptions::default(),
            )
            .map_err(|e| e.to_string())?;
            Ok(report
                .tests
                .iter()
                .map(|o| TestResult::from_inline(&loaded.file, o))
                .collect())
        }
        Kind::Toml => {
            let Some(file) = loaded.toml.as_ref() else {
                return Ok(Vec::new());
            };
            let mut file = file.clone();
            // Run even when the filter keeps no case: the lot (its subject and fixtures) is
            // built before any case runs, so a broken file still fails.
            file.cases.retain(|c| keep(&c.name));
            let report = run_test_file(&file, &loaded.suite.path).map_err(|e| e.to_string())?;
            Ok(report
                .cases
                .iter()
                .map(|c| TestResult::from_toml(&loaded.file, c))
                .collect())
        }
    }
}

/// `sims-antics test [--filter <substr>] [--list] [--json] <file.antics|file.test.toml|dir...>`.
pub(super) fn cmd_test(args: &[OsString]) -> Result<(), CliError> {
    let mut out = OutWriter::stdout();
    let result = run_test_command(args, &mut out, &mut std::io::stderr());
    out.flush()?;
    result
}

/// [`cmd_test`] writing its report to `out` and its notes to `err`.
pub(super) fn run_test_command<W: Write, E: Write>(
    args: &[OsString],
    out: &mut OutWriter<W>,
    err: &mut E,
) -> Result<(), CliError> {
    let Some(parsed) = parse_test_args(args)? else {
        return Ok(());
    };
    let filter = parsed.filter.as_deref();
    let suites = match discover_suites(&parsed.paths) {
        Ok(s) => s,
        // `--json` keeps its promise of one document on stdout.
        Err(CliError::Message(message)) if parsed.json => {
            let errors = [FileError {
                file: None,
                kind: None,
                message,
            }];
            let doc = if parsed.list {
                list_json(&[], &errors, 0)
            } else {
                run_json(&[], &errors, 0, false)
            };
            out.writeln_str(&doc)?;
            return Err(CliError::Exit(1));
        }
        Err(e) => return Err(e),
    };
    let mut loaded = Vec::new();
    let mut errors: Vec<FileError> = Vec::new();
    for suite in &suites {
        match load_suite(suite) {
            LoadOutcome::Loaded(l) => loaded.push(*l),
            LoadOutcome::Skipped(note) => {
                if !note.is_empty() && !parsed.json {
                    let _ = writeln!(err, "note: {note}");
                }
            }
            LoadOutcome::Error(message) => errors.push(FileError {
                file: Some(suite.path.display().to_string()),
                kind: Some(suite.kind),
                message,
            }),
        }
    }
    let total: usize = loaded.iter().map(|l| l.tests.len()).sum();
    let selected_count: usize = loaded
        .iter()
        .flat_map(|l| l.tests.iter().map(|t| test_id(&l.file, &t.name)))
        .filter(|id| selected(filter, id))
        .count();
    let filtered_out = total - selected_count;
    if let Some(f) = filter
        && selected_count == 0
    {
        let _ = writeln!(
            err,
            "warning: no test matched --filter '{}'",
            sanitize_single_line(f)
        );
    }

    if parsed.list {
        return finish_list(out, &loaded, &errors, filter, filtered_out, parsed.json);
    }

    if !parsed.json {
        for e in &errors {
            out.writeln_str(&e.line())?;
        }
        out.writeln_str(&format!(
            "running {selected_count} test{}",
            plural(selected_count)
        ))?;
    }
    let mut results: Vec<TestResult> = Vec::new();
    for l in &loaded {
        match run_suite(l, filter) {
            Ok(rs) => {
                if !parsed.json {
                    for r in &rs {
                        let status = if r.passed { "ok" } else { "FAILED" };
                        out.writeln_str(&format!(
                            "test {} ... {status}",
                            sanitize_single_line(&r.id())
                        ))?;
                        for a in &r.assumptions {
                            out.writeln_str(&format!("    ASSUME: {}", sanitize_single_line(a)))?;
                        }
                    }
                }
                results.extend(rs);
            }
            Err(message) => {
                let e = FileError {
                    file: Some(l.file.clone()),
                    kind: Some(l.suite.kind),
                    message,
                };
                if !parsed.json {
                    out.writeln_str(&e.line())?;
                }
                errors.push(e);
            }
        }
    }
    let passed = results.iter().filter(|r| r.passed).count();
    let failed = results.len() - passed;
    let ok = failed == 0 && errors.is_empty();
    if parsed.json {
        out.writeln_str(&run_json(&results, &errors, filtered_out, ok))?;
    } else {
        let failures: Vec<&TestResult> = results.iter().filter(|r| !r.passed).collect();
        if !failures.is_empty() {
            // As `cargo test`: each failure's block, then the names.
            out.writeln_str("")?;
            out.writeln_str("failures:")?;
            for r in &failures {
                out.writeln_str("")?;
                out.writeln_str(&format!("---- {} ----", sanitize_single_line(&r.id())))?;
                for line in &r.failures {
                    out.writeln_str(&format!("    {}", sanitize_single_line(line)))?;
                }
            }
            out.writeln_str("")?;
            out.writeln_str("failures:")?;
            for r in &failures {
                out.writeln_str(&format!("    {}", sanitize_single_line(&r.id())))?;
            }
        }
        let mut summary = format!(
            "test result: {}. {passed} passed; {failed} failed; {filtered_out} filtered out",
            if ok { "ok" } else { "FAILED" }
        );
        if !errors.is_empty() {
            summary.push_str(&format!(
                "; {} file{} could not run",
                errors.len(),
                plural(errors.len())
            ));
        }
        out.writeln_str("")?;
        out.writeln_str(&summary)?;
    }
    if ok { Ok(()) } else { Err(CliError::Exit(1)) }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// `--list`: the selected tests, one `file::name: test` line each (as `cargo test -- --list`
/// prints them), without building or running them. A file that could not be read or parsed
/// fails the listing.
fn finish_list<W: Write>(
    out: &mut OutWriter<W>,
    loaded: &[Loaded],
    errors: &[FileError],
    filter: Option<&str>,
    filtered_out: usize,
    json: bool,
) -> Result<(), CliError> {
    let listed: Vec<(&Loaded, &Listed)> = loaded
        .iter()
        .flat_map(|l| l.tests.iter().map(move |t| (l, t)))
        .filter(|(l, t)| selected(filter, &test_id(&l.file, &t.name)))
        .collect();
    if json {
        out.writeln_str(&list_json(&listed, errors, filtered_out))?;
    } else {
        for e in errors {
            out.writeln_str(&e.line())?;
        }
        for (l, t) in &listed {
            out.writeln_str(&format!(
                "{}: test",
                sanitize_single_line(&test_id(&l.file, &t.name))
            ))?;
        }
        out.writeln_str("")?;
        out.writeln_str(&format!("{} test{}", listed.len(), plural(listed.len())))?;
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CliError::Exit(1))
    }
}

/// The `--list --json` document.
fn list_json(listed: &[(&Loaded, &Listed)], errors: &[FileError], filtered_out: usize) -> String {
    let tests: Vec<String> = listed
        .iter()
        .map(|(l, t)| {
            format!(
                "{{\"file\":{},\"name\":{},\"id\":{},\"kind\":{},\"should_panic\":{}}}",
                json_str(&l.file),
                json_str(&t.name),
                json_str(&test_id(&l.file, &t.name)),
                json_str(l.suite.kind.as_str()),
                t.should_panic
            )
        })
        .collect();
    format!(
        "{{\"version\":{JSON_VERSION},\"mode\":\"list\",\"tests\":[{}],\"errors\":{},\"summary\":{{\"listed\":{},\"filtered_out\":{filtered_out},\"errors\":{},\"ok\":{}}}}}",
        tests.join(","),
        errors_json(errors),
        listed.len(),
        errors.len(),
        errors.is_empty()
    )
}

fn errors_json(errors: &[FileError]) -> String {
    let items: Vec<String> = errors
        .iter()
        .map(|e| {
            format!(
                "{{\"file\":{},\"kind\":{},\"message\":{}}}",
                e.file
                    .as_deref()
                    .map_or_else(|| "null".to_owned(), json_str),
                e.kind
                    .map_or_else(|| "null".to_owned(), |k| json_str(k.as_str())),
                json_str(&e.message)
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

fn run_json(results: &[TestResult], errors: &[FileError], filtered_out: usize, ok: bool) -> String {
    let opt_num = |n: Option<u64>| n.map_or_else(|| "null".to_owned(), |n| n.to_string());
    let tests: Vec<String> = results
        .iter()
        .map(|r| {
            let assumptions: Vec<String> = r.assumptions.iter().map(|a| json_str(a)).collect();
            format!(
                "{{\"file\":{},\"name\":{},\"id\":{},\"kind\":{},\"should_panic\":{},\"passed\":{},\"reason\":{},\"failures\":[{}],\"steps\":{},\"turns\":{},\"assumptions\":[{}]}}",
                json_str(&r.file),
                json_str(&r.name),
                json_str(&r.id()),
                json_str(r.kind.as_str()),
                r.should_panic,
                r.passed,
                r.reason.as_deref().map_or_else(|| "null".to_owned(), json_str),
                r.failures.iter().map(|f| json_str(f)).collect::<Vec<_>>().join(","),
                opt_num(r.steps.map(|s| s as u64)),
                opt_num(r.turns.map(u64::from)),
                assumptions.join(",")
            )
        })
        .collect();
    let passed = results.iter().filter(|r| r.passed).count();
    format!(
        "{{\"version\":{JSON_VERSION},\"mode\":\"run\",\"tests\":[{}],\"errors\":{},\"summary\":{{\"total\":{},\"passed\":{passed},\"failed\":{},\"filtered_out\":{filtered_out},\"errors\":{},\"ok\":{ok}}}}}",
        tests.join(","),
        errors_json(errors),
        results.len(),
        results.len() - passed,
        errors.len()
    )
}

/// A JSON string literal: `"`, `\` and every control character (`char::is_control`: C0,
/// DEL and C1) escaped.
pub(super) fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                out.push_str(&format!("\\u{:04x}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `check --tests` on one object file: builds it with its `#[test] fn`s, which a production
/// build only parses, and returns how many it built.
pub(super) fn check_object_tests(path: &Path, pack: Option<&Path>) -> Result<usize, CliError> {
    let compiled = sims_antics::compile_v2_object_file_with_tests(path, pack).map_err(|e| {
        format!(
            "{}: could not build its tests: {e}",
            sanitize_path_display(path)
        )
    })?;
    Ok(compiled.tests.len())
}

/// `check --tests <pack_dir>`: builds every v2 object of the pack (as `pack.toml` lists them)
/// with its tests. Returns the tests built and the objects that had any.
pub(super) fn check_pack_tests(pack_dir: &Path) -> Result<(usize, usize), CliError> {
    let shown = sanitize_path_display(pack_dir);
    let toml_path = pack_dir.join("pack.toml");
    let manifest_src = read_regular_text_file(&toml_path)?;
    let manifest = sims_antics::manifest::PackManifest::parse(&manifest_src)
        .map_err(|e| format!("{shown}/pack.toml: {e}"))?;
    let (mut tests, mut objects) = (0usize, 0usize);
    let mut failures = Vec::new();
    for slug in &manifest.objects {
        // The pack build gives a legacy `objects/<slug>/object.toml` precedence (any entry
        // there, as `compile_pack_dir` tests it), and a v1 object has no `#[test] fn`s.
        let legacy = pack_dir.join("objects").join(slug).join("object.toml");
        if std::fs::symlink_metadata(&legacy).is_ok() {
            continue;
        }
        let flat = pack_dir.join("objects").join(format!("{slug}.antics"));
        let nested = pack_dir.join("objects").join(slug).join("object.antics");
        let path = [flat, nested]
            .into_iter()
            .find(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file()));
        let Some(path) = path else { continue };
        match check_object_tests(&path, Some(pack_dir)) {
            Ok(0) => {}
            Ok(n) => {
                tests += n;
                objects += 1;
            }
            Err(CliError::Message(m)) => failures.push(m),
            Err(other) => return Err(other),
        }
    }
    if !failures.is_empty() {
        return Err(failures.join("\n").into());
    }
    Ok((tests, objects))
}
