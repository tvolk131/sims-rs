//! The `expand`, `fmt`, `test` and `lint` commands.

use super::*;

pub(super) fn cmd_expand(args: &[OsString]) -> Result<(), CliError> {
    let (file_path, pack_dir) = match parse_path_and_optional_pack(args, "expand") {
        Ok(pair) => pair,
        Err(CliError::BrokenPipe) => return Ok(()),
        Err(e) => return Err(e),
    };
    let air = expand_v2_to_air(&file_path, pack_dir.as_deref()).map_err(|e| e.to_string())?;
    let mut out = OutWriter::stdout();
    out.write_str(&air)?;
    if !air.ends_with('\n') {
        out.writeln_str("")?;
    }
    out.flush()?;
    Ok(())
}

/// `sims-antics migrate [--dry-run] <pack-dir|file.antics...>`: the forms v3.0 retired in
/// their v3.0 spelling, kept only where the build is byte-identical.
pub(super) fn cmd_migrate(args: &[OsString]) -> Result<(), CliError> {
    let mut dry_run = false;
    let mut text = false;
    let mut paths: Vec<PathBuf> = Vec::new();
    for arg in &args[1..] {
        match arg.to_str() {
            Some("--dry-run") => dry_run = true,
            Some("--text") => text = true,
            Some("-h" | "--help") => {
                print_usage();
                return Ok(());
            }
            Some(other) if other.starts_with('-') => {
                return Err(format!("unknown flag '{other}'").into());
            }
            _ => paths.push(PathBuf::from(arg)),
        }
    }
    if text {
        // The textual migration of stdin (a fixture or a fragment of a file), unchecked.
        let mut source = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut source)
            .map_err(|e| format!("failed to read stdin: {e}"))?;
        let out = sims_antics::v2::cutover::migrate_text(&source).map_err(|e| e.to_string())?;
        let mut w = OutWriter::stdout();
        w.write_str(&out)?;
        w.flush()?;
        return Ok(());
    }
    if paths.is_empty() {
        return Err("migrate requires at least one <pack-dir|file.antics>"
            .to_owned()
            .into());
    }
    let mut out = OutWriter::stdout();
    let mut changed = 0usize;
    for path in &paths {
        let shown = sanitize_path_display(path);
        if path.is_dir() {
            if !path.join("pack.toml").is_file() {
                return Err(format!(
                    "{shown}: a directory to migrate is a pack (it has no pack.toml)"
                )
                .into());
            }
            let files = match sims_antics::v2::cutover::migrate_dir(path, dry_run) {
                Ok(files) => files,
                Err(e) => return Err(cannot_migrate(&shown, &e.to_string())),
            };
            for f in &files {
                if f.changed {
                    changed += 1;
                    out.writeln_str(&sanitize_path_display(&f.path))?;
                } else if let Some(why) = &f.kept_back {
                    eprintln!(
                        "note: {} is left as it is: {why}",
                        sanitize_path_display(&f.path)
                    );
                }
            }
            continue;
        }
        // A symlink is not followed (as `fmt` does not).
        let meta = std::fs::symlink_metadata(path)
            .map_err(|e| format!("failed to inspect {shown}: {e}"))?;
        if !meta.file_type().is_file() {
            return Err(
                format!("{shown}: not a regular file (migrate does not follow a symlink)").into(),
            );
        }
        let source =
            std::fs::read_to_string(path).map_err(|e| format!("failed to read {shown}: {e}"))?;
        let name = path
            .file_name()
            .map_or_else(|| shown.clone(), |n| n.to_string_lossy().into_owned());
        let migrated = match sims_antics::v2::cutover::migrate_file(&name, &source) {
            Ok(m) => m,
            Err(e) => return Err(cannot_migrate(&shown, &e.to_string())),
        };
        if let Some(after) = migrated {
            changed += 1;
            out.writeln_str(&shown)?;
            if !dry_run {
                std::fs::write(path, after).map_err(|e| format!("failed to write {shown}: {e}"))?;
            }
        }
    }
    if dry_run && changed > 0 {
        return Err(CliError::Exit(1));
    }
    Ok(())
}

/// `migrate`'s refusal: a pack or file it cannot migrate exits 2 (a dry run's 1 is "it would
/// change files").
fn cannot_migrate(shown: &str, why: &str) -> CliError {
    eprintln!("error: {shown}: {why}");
    CliError::Exit(2)
}

pub(super) fn cmd_fmt(args: &[OsString]) -> Result<(), CliError> {
    let mut check = false;
    let mut to_stdout = false;
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut end_of_flags = false;
    for arg in &args[1..] {
        if !end_of_flags && let Some(s) = arg.to_str() {
            match s {
                "--check" => {
                    check = true;
                    continue;
                }
                "--stdout" => {
                    to_stdout = true;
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
        return Err("fmt requires at least one <file.antics|dir>"
            .to_owned()
            .into());
    }
    if check && to_stdout {
        return Err("--check cannot be combined with --stdout".to_owned().into());
    }
    let files = sims_antics::v2::fmt::collect_antics_files(&paths).map_err(|e| e.to_string())?;
    if to_stdout && files.len() != 1 {
        return Err(format!("--stdout needs exactly one file ({} given)", files.len()).into());
    }
    let mut out = OutWriter::stdout();
    let mut unformatted = 0usize;
    for file in &files {
        let shown = sanitize_path_display(file);
        let source =
            std::fs::read_to_string(file).map_err(|e| format!("failed to read {shown}: {e}"))?;
        let formatted = match sims_antics::v2::format_v2_source(&source) {
            Ok(f) => f,
            // A `.air` (Antics IR) file shares the extension; it is not v2 and is left alone.
            Err(_) if !is_v2_source(&source) => {
                eprintln!("note: skipping {shown} (not .antics v2)");
                continue;
            }
            Err(e) => return Err(format!("{shown}: {e}").into()),
        };
        if to_stdout {
            out.write_str(&formatted)?;
            continue;
        }
        if formatted == source {
            continue;
        }
        unformatted += 1;
        if check {
            out.writeln_str(&shown)?;
        } else {
            std::fs::write(file, formatted).map_err(|e| format!("failed to write {shown}: {e}"))?;
        }
    }
    out.flush()?;
    if check && unformatted > 0 {
        eprintln!("{unformatted} file(s) need formatting");
        return Err(CliError::Exit(1));
    }
    Ok(())
}

/// `sims-antics test <path...>`: runs `*.test.toml` unit tests on a live `sims-vm` lot.
pub(super) fn cmd_test(args: &[OsString]) -> Result<(), CliError> {
    use sims_antics::test_runner::{TestFile, can_run, collect_test_files, run_test_file};
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut end_of_flags = false;
    for arg in &args[1..] {
        if !end_of_flags && let Some(s) = arg.to_str() {
            match s {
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
        return Err("test requires at least one <file.test.toml|dir>"
            .to_owned()
            .into());
    }
    if !can_run() {
        return Err(
            "`sims-antics test` needs sims-vm: build sims-antics with the `vm-replay` \
                    feature (on by default)"
                .to_owned()
                .into(),
        );
    }
    let mut files = Vec::new();
    for p in &paths {
        let found = collect_test_files(p).map_err(|e| e.to_string())?;
        if found.is_empty() {
            return Err(format!("no *.test.toml files under {}", sanitize_path_display(p)).into());
        }
        files.extend(found);
    }
    let mut out = OutWriter::stdout();
    let (mut passed, mut failed, mut broken) = (0usize, 0usize, 0usize);
    for file in &files {
        let shown = sanitize_path_display(file);
        let report = TestFile::read(file).and_then(|t| run_test_file(&t, file));
        let report = match report {
            Ok(r) => r,
            Err(e) => {
                broken += 1;
                out.writeln_str(&format!(
                    "ERROR {shown}: {}",
                    sanitize_single_line(&e.to_string())
                ))?;
                continue;
            }
        };
        for case in &report.cases {
            let name = sanitize_single_line(&case.name);
            for a in &case.assumptions {
                out.writeln_str(&format!("ASSUME {shown}: {}", sanitize_single_line(a)))?;
            }
            if case.passed() {
                passed += 1;
                out.writeln_str(&format!("PASS {shown}: {name}"))?;
            } else {
                failed += 1;
                out.writeln_str(&format!("FAIL {shown}: {name}"))?;
                for f in &case.failures {
                    out.writeln_str(&format!("    {}", sanitize_single_line(f)))?;
                }
            }
        }
    }
    let mut summary = format!("{passed} passed, {failed} failed");
    if broken > 0 {
        summary.push_str(&format!(", {broken} file(s) could not run"));
    }
    out.writeln_str(&summary)?;
    out.flush()?;
    if failed > 0 || broken > 0 {
        return Err(CliError::Exit(1));
    }
    Ok(())
}

/// `sims-antics lint [--fix [--dry-run] [--cursor-handles] [--v3]] [--deny-warnings] [--allow-raw-registers] [--json] <path...>`:
/// `.antics` lints. The purity findings (a raw register, frame word or index named outside
/// `unsafe { }` / `raw { }`) are errors, the quarantine check v3.0 makes the default;
/// `--allow-raw-registers` reports them as warnings (`--deny-raw-registers`, the default
/// since v3.0, is still accepted). `--cursor-handles` also writes the cursor's reads
/// with handles after the other fixes (`cursor_handle`, as the behavioral lift does), each
/// kept where the files build the same bytes. `--v3` then writes each file's v2 items in
/// their v3.0 form (`v3_items`: `struct` + `impl Object for`, `trait`, `#[bitflags] enum`,
/// `#[interaction]` methods, SCREAMING_SNAKE consts), kept where the file builds the same
/// bytes: it reads the items v3.0 retired, so the whole run parses them, as
/// `sims-antics migrate` does.
pub(super) fn cmd_lint(args: &[OsString]) -> Result<(), CliError> {
    use sims_antics::v2::lint::{
        LintInput, Severity, V3_ITEMS, diagnostics_to_json, fix_v2_cursor_handles, fix_v2_inputs,
        fix_v2_v3_items, lint_v2_sources, lint_v2_v3_items, pack_dir_of, render_diagnostic,
    };
    let mut deny_warnings = false;
    let mut cursor_handles = false;
    let mut v3 = false;
    let mut deny_raw_registers = true;
    let mut json = false;
    let mut fix = false;
    let mut dry_run = false;
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut end_of_flags = false;
    for arg in &args[1..] {
        if !end_of_flags && let Some(s) = arg.to_str() {
            match s {
                "--deny-warnings" => {
                    deny_warnings = true;
                    continue;
                }
                "--deny-raw-registers" => {
                    deny_raw_registers = true;
                    continue;
                }
                "--allow-raw-registers" => {
                    deny_raw_registers = false;
                    continue;
                }
                "--json" => {
                    json = true;
                    continue;
                }
                "--fix" => {
                    fix = true;
                    continue;
                }
                "--dry-run" => {
                    dry_run = true;
                    continue;
                }
                "--cursor-handles" => {
                    cursor_handles = true;
                    continue;
                }
                "--v3" => {
                    v3 = true;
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
    if dry_run && !fix {
        return Err("--dry-run requires --fix".to_owned().into());
    }
    if cursor_handles && !fix {
        return Err("--cursor-handles requires --fix".to_owned().into());
    }
    if v3 && !fix {
        return Err("--v3 requires --fix".to_owned().into());
    }
    if paths.is_empty() {
        return Err("lint requires at least one <file.antics|dir>"
            .to_owned()
            .into());
    }
    let files = sims_antics::v2::fmt::collect_antics_files(&paths).map_err(|e| e.to_string())?;
    let mut inputs = Vec::new();
    let mut snapshots: Vec<(FileIdentity, u64, Option<std::time::SystemTime>)> = Vec::new();
    let mut seen_canon_paths: BTreeSet<PathBuf> = BTreeSet::new();
    for file in files {
        let shown = sanitize_path_display(&file);
        let meta = std::fs::symlink_metadata(&file)
            .map_err(|e| format!("failed to inspect {shown}: {e}"))?;
        if fix {
            // Deduplicate identical directory entries (`a.antics` and `./a.antics`) by
            // canonical path, without collapsing distinct hard-linked paths onto one entry.
            if !meta.file_type().is_symlink() {
                let canon = std::fs::canonicalize(&file)
                    .map_err(|e| format!("failed to resolve {shown}: {e}"))?;
                if !seen_canon_paths.insert(canon) {
                    continue;
                }
            }
        }
        let snap_id = FileIdentity::from_metadata(&meta, &file)
            .map_err(|e| format!("failed to identify {shown}: {e}"))?;
        let snap_len = meta.len();
        let snap_mtime = meta.modified().ok();
        let source =
            std::fs::read_to_string(&file).map_err(|e| format!("failed to read {shown}: {e}"))?;
        // A `.air` (Antics IR) file shares the extension; it is not v2.
        if !is_v2_source(&source) {
            eprintln!("note: skipping {shown} (not .antics v2)");
            continue;
        }
        inputs.push(LintInput {
            name: shown,
            source,
            pack_dir: pack_dir_of(&file),
            path: Some(file),
        });
        snapshots.push((snap_id, snap_len, snap_mtime));
    }
    let mut dry_run_would_modify = 0usize;
    // `--v3` reads the v2 items v3.0 retired: a migration, as `sims-antics migrate` is.
    let _legacy = v3.then(sims_antics::v2::legacy_syntax_scope);
    let diagnostics = if fix {
        let (mut outcomes, mut post_diags) = fix_v2_inputs(&inputs).map_err(|e| e.to_string())?;
        type Extra = fn(
            &[LintInput],
        ) -> sims_antics::Result<(
            Vec<sims_antics::v2::lint::LintFixOutcome>,
            Vec<sims_antics::v2::lint::LintDiagnostic>,
        )>;
        let extras: Vec<Extra> = [
            cursor_handles.then_some(fix_v2_cursor_handles as Extra),
            v3.then_some(fix_v2_v3_items as Extra),
        ]
        .into_iter()
        .flatten()
        .collect();
        for extra in extras {
            let fixed: Vec<LintInput> = inputs
                .iter()
                .zip(&outcomes)
                .map(|(i, o)| LintInput {
                    source: o.fixed_source.clone(),
                    ..i.clone()
                })
                .collect();
            let (handled, diags) = extra(&fixed).map_err(|e| e.to_string())?;
            for (o, h) in outcomes.iter_mut().zip(handled) {
                o.changed |= h.changed;
                o.fixed_source = h.fixed_source;
                o.passes += h.passes;
                o.fixes_applied += h.fixes_applied;
                o.edits_applied += h.edits_applied;
                o.imports_added += h.imports_added;
                o.fixes_skipped += h.fixes_skipped;
                o.applied_rules.extend(h.applied_rules);
            }
            post_diags = diags;
        }
        let files_changed = outcomes.iter().filter(|o| o.changed).count();
        // `--v3`'s own word on each file it left in its v2 form (why it cannot be written, or
        // that its v3.0 form builds other bytes): the re-lint below is the ordinary one.
        let mut v3_word: Vec<_> = post_diags
            .iter()
            .filter(|d| d.rule == V3_ITEMS)
            .cloned()
            .collect();
        if dry_run {
            // The word was said on the fixed text: under `--dry-run` the file on disk is the
            // unfixed one, so point at its first v2 item there.
            for d in &mut v3_word {
                let Some((input, _)) = inputs
                    .iter()
                    .zip(&outcomes)
                    .find(|(i, o)| o.changed && i.name == d.file)
                else {
                    continue;
                };
                let on_disk =
                    lint_v2_v3_items(&input.source, &input.name).map_err(|e| e.to_string())?;
                if let Some(at) = on_disk.iter().find(|o| o.rule == V3_ITEMS) {
                    d.line = at.line;
                    d.column = at.column;
                }
            }
        }
        let mut wrote_any = false;
        if !dry_run {
            // Preflight every changed target before writing any file so symlink, hard-link,
            // containment, or concurrent-edit rejections fail before touching earlier files.
            let mut planned_writes: Vec<(PathBuf, FileIdentity, String, &[u8])> = Vec::new();
            for ((input, outcome), (snap_id, snap_len, snap_mtime)) in
                inputs.iter().zip(&outcomes).zip(&snapshots)
            {
                if !outcome.changed {
                    continue;
                }
                let Some(path) = input.path.as_deref() else {
                    continue;
                };
                let meta = std::fs::symlink_metadata(path).map_err(|e| {
                    format!("failed to inspect {}: {e}", sanitize_path_display(path))
                })?;
                if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                    return Err(format!(
                        "refusing to overwrite symlink or non-regular file {}",
                        sanitize_path_display(path)
                    )
                    .into());
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    if meta.nlink() > 1 {
                        return Err(format!(
                            "refusing to rewrite hard-linked file {} (nlink = {}); unlink extra links first",
                            sanitize_path_display(path),
                            meta.nlink()
                        )
                        .into());
                    }
                }
                let cur_id = FileIdentity::from_metadata(&meta, path).map_err(|e| {
                    format!("failed to identify {}: {e}", sanitize_path_display(path))
                })?;
                if &cur_id != snap_id
                    || meta.len() != *snap_len
                    || meta.modified().ok() != *snap_mtime
                {
                    return Err(format!(
                        "refusing to overwrite {}: file changed on disk since read",
                        sanitize_path_display(path)
                    )
                    .into());
                }
                let parent = path.parent().unwrap_or_else(|| Path::new("."));
                let parent_canon = ensure_real_dir(parent, None)?;
                let parent_id = FileIdentity::of_path(&parent_canon).map_err(|e| {
                    format!(
                        "failed to identify parent directory {}: {e}",
                        parent_canon.display()
                    )
                })?;
                let filename = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or_else(|| {
                        format!("invalid UTF-8 filename for {}", sanitize_path_display(path))
                    })?
                    .to_owned();
                planned_writes.push((
                    parent_canon,
                    parent_id,
                    filename,
                    outcome.fixed_source.as_bytes(),
                ));
            }
            for (parent_canon, parent_id, filename, bytes) in planned_writes {
                write_contained_file_verified(
                    &parent_canon,
                    None,
                    Some(&parent_id),
                    &filename,
                    bytes,
                )?;
                wrote_any = true;
            }
            for (input, outcome) in inputs.iter_mut().zip(&outcomes) {
                if outcome.changed {
                    input.source = outcome.fixed_source.clone();
                }
            }
            if wrote_any {
                // Re-lint against the newly written on-disk files so cross-file pack resolution
                // reflects any modified library modules.
                post_diags = lint_v2_sources(&inputs).map_err(|e| e.to_string())?;
            }
        } else {
            dry_run_would_modify = files_changed;
            // Under `--dry-run`, files on disk are unchanged: report diagnostics matching the
            // actual on-disk text (including their structured `fix` payloads under `--json`).
            if files_changed > 0 {
                post_diags = lint_v2_sources(&inputs).map_err(|e| e.to_string())?;
            }
        }
        if wrote_any || (dry_run && files_changed > 0) {
            post_diags.extend(v3_word);
        }
        if !json {
            let prefix = if dry_run { "would fix" } else { "fixed" };
            let mut total_fixes = 0usize;
            let mut total_skipped = 0usize;
            for outcome in &outcomes {
                if outcome.changed {
                    total_fixes += outcome.fixes_applied;
                    eprintln!(
                        "{prefix} {}: {} fix(es) in {} pass(es) ({} edit(s), {} import(s))",
                        outcome.name,
                        outcome.fixes_applied,
                        outcome.passes,
                        outcome.edits_applied,
                        outcome.imports_added,
                    );
                }
                if outcome.fixes_skipped > 0 {
                    total_skipped += outcome.fixes_skipped;
                    eprintln!(
                        "note: skipped {} unverified fix(es) in {}",
                        outcome.fixes_skipped, outcome.name
                    );
                }
            }
            if dry_run {
                eprintln!(
                    "dry-run: {files_changed} file(s) would be modified, {total_fixes} fix(es) would be applied"
                );
            } else if files_changed > 0 || total_skipped > 0 {
                eprintln!("applied {total_fixes} fix(es) across {files_changed} file(s)");
            }
        }
        post_diags
    } else {
        lint_v2_sources(&inputs).map_err(|e| e.to_string())?
    };
    let mut diagnostics = diagnostics;
    if deny_raw_registers {
        for d in &mut diagnostics {
            if sims_antics::v2::lint::is_purity_rule(d.rule) {
                d.severity = Severity::Error;
            }
        }
    }
    let mut out = OutWriter::stdout();
    if json {
        out.writeln_str(&diagnostics_to_json(&diagnostics))?;
    } else {
        for d in &diagnostics {
            let source = inputs
                .iter()
                .find(|i| i.name == d.file)
                .map(|i| i.source.as_str());
            out.writeln_str(&render_diagnostic(d, source))?;
        }
    }
    out.flush()?;
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = diagnostics.len() - errors;
    if !json && !diagnostics.is_empty() {
        eprintln!(
            "{} file(s) linted: {errors} error(s), {warnings} warning(s)",
            inputs.len()
        );
    }
    if errors > 0 || (deny_warnings && !diagnostics.is_empty()) || dry_run_would_modify > 0 {
        return Err(CliError::Exit(1));
    }
    Ok(())
}
