//! The `check-corpus` command: the four per-file gates (`check`, `fmt --check`, `lint` and
//! `lint --fix --dry-run`) over every `.antics` file under the given paths, in one process
//! (the `std` modules are loaded once) and in parallel.

use super::*;
use sims_antics::v2::lint::{
    LintInput, Severity, fix_v2_inputs, is_purity_rule, lint_v2_sources, pack_dir_of,
    render_diagnostic,
};

/// The stack each worker runs on: the checks recurse as deeply as the commands do on the
/// main thread.
const WORKER_STACK: usize = 64 << 20;

/// One file's results, each as running its command on the file alone would give it.
#[derive(Debug, Default)]
pub(super) struct CorpusFileReport {
    /// The file as diagnostics name it.
    pub(super) shown: String,
    /// `check <file>`: the error it exits 1 with.
    pub(super) check_error: Option<String>,
    /// `fmt --check <file>`: whether it lists the file, or the error it fails with.
    pub(super) fmt: CorpusOutcome,
    /// `lint <file>`: the errors (raw registers named outside `unsafe { }` are errors, as by
    /// default), rendered, and the warning count; or the error the command fails with.
    pub(super) lint_errors: Vec<String>,
    pub(super) lint_warnings: usize,
    pub(super) lint_failure: Option<String>,
    /// `lint --fix --dry-run <file>`: the fixes it would apply, or why it fails without any
    /// (an error, or lint errors left).
    pub(super) fix: CorpusOutcome,
    /// Whether the file is not `.antics` v2 (a `.air` file sharing the extension), which
    /// `lint` skips (and `fmt` where it cannot format it).
    pub(super) skipped_not_v2: bool,
}

/// One check's outcome on a file.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) enum CorpusOutcome {
    #[default]
    Pass,
    /// `fmt --check` lists the file; `lint --fix --dry-run` would apply this many fixes.
    Changes(usize),
    Error(String),
}

impl CorpusFileReport {
    /// Whether a check fails the file (with `deny_warnings`, any lint warning too).
    pub(super) fn failed(&self, deny_warnings: bool) -> bool {
        self.check_error.is_some()
            || self.fmt != CorpusOutcome::Pass
            || !self.lint_errors.is_empty()
            || self.lint_failure.is_some()
            || (deny_warnings && self.lint_warnings > 0)
            || self.fix != CorpusOutcome::Pass
    }
}

/// Runs the four gates on `file`.
pub(super) fn check_corpus_file(file: &Path) -> CorpusFileReport {
    let shown = sanitize_path_display(file);
    let mut report = CorpusFileReport {
        shown: shown.clone(),
        ..CorpusFileReport::default()
    };
    let source = match read_regular_text_file(file) {
        Ok(s) => s,
        Err(e) => {
            let msg = match e {
                CliError::Message(m) => m,
                other => format!("{other:?}"),
            };
            report.check_error = Some(msg.clone());
            report.fmt = CorpusOutcome::Error(msg.clone());
            report.lint_failure = Some(msg.clone());
            report.fix = CorpusOutcome::Error(msg);
            return report;
        }
    };
    let is_v2 = is_v2_source(&source);
    // `check <file>`.
    report.check_error = if is_v2 {
        compile_v2_object_file(file, None)
            .err()
            .map(|e| e.to_string())
    } else {
        compile_air(&source).err().map(|e| e.to_string())
    };
    // `fmt --check <file>`: it formats every file, and skips (with a note) one it cannot
    // format that is not v2.
    report.fmt = match sims_antics::v2::format_v2_source(&source) {
        Ok(f) if f == source => CorpusOutcome::Pass,
        Ok(_) => CorpusOutcome::Changes(1),
        Err(_) if !is_v2 => CorpusOutcome::Pass,
        Err(e) => CorpusOutcome::Error(format!("{shown}: {e}")),
    };
    if !is_v2 {
        // `lint` skips a file that is not v2 with a note.
        report.skipped_not_v2 = true;
        return report;
    }
    // `lint <file>`: the file alone, as the per-file command lints it.
    let input = LintInput {
        name: shown,
        source,
        pack_dir: pack_dir_of(file),
        path: Some(file.to_path_buf()),
    };
    match lint_v2_sources(std::slice::from_ref(&input)) {
        Ok(diagnostics) => {
            for mut d in diagnostics {
                if is_purity_rule(d.rule) {
                    d.severity = Severity::Error;
                }
                if d.severity == Severity::Error {
                    report
                        .lint_errors
                        .push(render_diagnostic(&d, Some(&input.source)));
                } else {
                    report.lint_warnings += 1;
                }
            }
        }
        Err(e) => report.lint_failure = Some(e.to_string()),
    }
    // `lint --fix --dry-run <file>`: it fails where it would change the file, and where the
    // file's diagnostics (those `lint` reports: the text on disk is unchanged) hold an error.
    report.fix = match fix_v2_inputs(std::slice::from_ref(&input)) {
        Ok((outcomes, _)) => match outcomes.first() {
            Some(o) if o.changed => CorpusOutcome::Changes(o.fixes_applied),
            _ if !report.lint_errors.is_empty() => CorpusOutcome::Error(format!(
                "no fixes, but {} lint error(s)",
                report.lint_errors.len()
            )),
            _ => CorpusOutcome::Pass,
        },
        Err(e) => CorpusOutcome::Error(e.to_string()),
    };
    report
}

/// Runs [`check_corpus_file`] on every file on `jobs` threads; the reports in file order.
pub(super) fn check_corpus_files(files: &[PathBuf], jobs: usize) -> Vec<CorpusFileReport> {
    let workers = jobs.clamp(1, files.len().max(1));
    let next = AtomicUsize::new(0);
    let reports: Mutex<Vec<Option<CorpusFileReport>>> =
        Mutex::new((0..files.len()).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..workers {
            let (next, reports) = (&next, &reports);
            std::thread::Builder::new()
                .stack_size(WORKER_STACK)
                .spawn_scoped(s, move || {
                    loop {
                        let idx = next.fetch_add(1, Ordering::Relaxed);
                        let Some(file) = files.get(idx) else {
                            break;
                        };
                        let report = check_corpus_file(file);
                        reports.lock().expect("reports mutex poisoned")[idx] = Some(report);
                    }
                })
                .expect("spawn a check-corpus worker");
        }
    });
    reports
        .into_inner()
        .expect("reports mutex poisoned")
        .into_iter()
        .zip(files)
        .map(|(r, file)| {
            r.unwrap_or_else(|| CorpusFileReport {
                shown: sanitize_path_display(file),
                check_error: Some("the check did not finish".to_owned()),
                ..CorpusFileReport::default()
            })
        })
        .collect()
}

/// The report lines of `reports`, ending with the summary, and whether any file failed.
pub(super) fn render_corpus_reports(
    reports: &[CorpusFileReport],
    deny_warnings: bool,
    jobs: usize,
) -> (Vec<String>, bool) {
    let mut lines = Vec::new();
    let (mut check_failed, mut unformatted, mut fmt_errors) = (0usize, 0usize, 0usize);
    let (mut lint_files, mut lint_errors, mut warn_files, mut warnings) = (0, 0, 0, 0);
    let (mut fix_files, mut fix_errors, mut skipped) = (0usize, 0usize, 0usize);
    for r in reports {
        let shown = &r.shown;
        if let Some(e) = &r.check_error {
            check_failed += 1;
            lines.push(format!("CHECK {shown}: {}", sanitize_single_line(e)));
        }
        match &r.fmt {
            CorpusOutcome::Pass => {}
            CorpusOutcome::Changes(_) => {
                unformatted += 1;
                lines.push(format!("FMT {shown}: needs formatting"));
            }
            CorpusOutcome::Error(e) => {
                fmt_errors += 1;
                lines.push(format!("FMT {shown}: {}", sanitize_single_line(e)));
            }
        }
        if let Some(e) = &r.lint_failure {
            lint_files += 1;
            lines.push(format!("LINT {shown}: {}", sanitize_single_line(e)));
        } else if !r.lint_errors.is_empty() {
            lint_files += 1;
            lint_errors += r.lint_errors.len();
            lines.push(format!("LINT {shown}: {} error(s)", r.lint_errors.len()));
            lines.extend(r.lint_errors.iter().cloned());
        }
        if r.lint_warnings > 0 {
            warn_files += 1;
            warnings += r.lint_warnings;
            lines.push(format!("WARN {shown}: {} warning(s)", r.lint_warnings));
        }
        match &r.fix {
            CorpusOutcome::Pass => {}
            CorpusOutcome::Changes(n) => {
                fix_files += 1;
                lines.push(format!("FIX {shown}: {n} fix(es) would be applied"));
            }
            CorpusOutcome::Error(e) => {
                fix_errors += 1;
                lines.push(format!("FIX {shown}: {}", sanitize_single_line(e)));
            }
        }
        skipped += usize::from(r.skipped_not_v2);
    }
    let failed = reports.iter().filter(|r| r.failed(deny_warnings)).count();
    let mut summary = format!(
        "check-corpus: {} file(s) ({jobs} job(s)): {check_failed} check failure(s), \
         {unformatted} unformatted, {fmt_errors} fmt error(s), {lint_files} file(s) with lint \
         errors ({lint_errors} error(s)), {warnings} warning(s) in {warn_files} file(s), \
         {fix_files} file(s) lint --fix would change, {fix_errors} fix error(s)",
        reports.len(),
    );
    if skipped > 0 {
        summary.push_str(&format!(", {skipped} non-v2 file(s) not linted"));
    }
    summary.push_str(&format!("; {failed} file(s) failed"));
    if deny_warnings {
        summary.push_str(" (warnings denied)");
    }
    lines.push(summary);
    (lines, failed > 0)
}

/// `sims-antics check-corpus [--jobs N] [--deny-warnings|--allow-warnings] <path...>`.
pub(super) fn cmd_check_corpus(args: &[OsString]) -> Result<(), CliError> {
    let mut jobs: Option<usize> = None;
    let mut deny_warnings: Option<bool> = None;
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut end_of_flags = false;
    let mut i = 1;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if !end_of_flags && let Some(s) = arg.to_str() {
            match s {
                "--jobs" | "-j" => {
                    if jobs.is_some() {
                        return Err("duplicate --jobs flag".to_owned().into());
                    }
                    let val = args
                        .get(i)
                        .ok_or_else(|| "missing thread count after --jobs".to_owned())?;
                    i += 1;
                    let s = os_arg_to_str(val, "--jobs value")?;
                    let n: usize = s
                        .parse()
                        .map_err(|_| format!("invalid --jobs value '{s}' (expected >= 1)"))?;
                    if n == 0 {
                        return Err("--jobs must be at least 1".to_owned().into());
                    }
                    jobs = Some(n);
                    continue;
                }
                "--deny-warnings" | "--allow-warnings" => {
                    let deny = s == "--deny-warnings";
                    if deny_warnings.is_some_and(|d| d != deny) {
                        return Err("--deny-warnings and --allow-warnings conflict"
                            .to_owned()
                            .into());
                    }
                    deny_warnings = Some(deny);
                    continue;
                }
                "--" => {
                    end_of_flags = true;
                    continue;
                }
                "-h" | "--help" => {
                    print_usage();
                    return Ok(());
                }
                other if other.starts_with('-') => {
                    return Err(format!("unknown flag '{other}'").into());
                }
                _ => {}
            }
        }
        paths.push(PathBuf::from(arg));
    }
    if paths.is_empty() {
        return Err("check-corpus requires at least one <dir|file.antics>"
            .to_owned()
            .into());
    }
    let deny_warnings = deny_warnings.unwrap_or(false);
    let files = sims_antics::v2::fmt::collect_antics_files(&paths).map_err(|e| e.to_string())?;
    if files.is_empty() {
        return Err("no .antics files found".to_owned().into());
    }
    let jobs = jobs.unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .unwrap_or(1)
    });
    let reports = check_corpus_files(&files, jobs);
    let (lines, failed) = render_corpus_reports(&reports, deny_warnings, jobs.min(files.len()));
    let mut out = OutWriter::stdout();
    for line in &lines {
        out.writeln_str(line)?;
    }
    out.flush()?;
    if failed {
        return Err(CliError::Exit(1));
    }
    Ok(())
}
