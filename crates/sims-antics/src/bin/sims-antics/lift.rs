//! The `lift` command and its per-tree output.

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_lifted_bhavs<W: Write>(
    iff: &Iff,
    selected_chunks: &[&sims_formats::iff::Chunk],
    source_label: &str,
    tree_id: Option<u16>,
    raw: bool,
    resolved: Option<&FileArities>,
    duplicates: &std::collections::BTreeMap<u16, usize>,
    lift_opts: LiftOptions,
    verify_equiv: bool,
    out: &mut OutWriter<W>,
) -> Result<(), CliError> {
    if selected_chunks.is_empty() {
        out.writeln_str(&format!(
            "// no BHAV chunks found in {}",
            sanitize_single_line(source_label)
        ))?;
        out.flush()?;
        return Ok(());
    }

    let symbols = if lift_opts.annotate_comments {
        Some(extract_lift_symbols_from_iff(iff))
    } else {
        None
    };

    let mut summary = LiftSummary::default();
    let mut broken_pipe = false;

    let tree_ids: Vec<u16> = selected_chunks.iter().map(|c| c.id).collect();
    // `resolved` is `None` for `--raw`, which does not use callee arities. A broken pipe
    // here still lets the loop below count parse errors before it stops.
    if let Some(resolved) = resolved {
        match out.writeln_str(&format!(
            "// arity sources: {}; lifting and --verify-equiv assume these callee arities (an \
             override, or a lot whose loaded callee versions differ, may change them)",
            sanitize_single_line(&resolved.describe_for(&tree_ids))
        )) {
            Ok(()) => {}
            Err(CliError::BrokenPipe) => broken_pipe = true,
            Err(other) => return Err(other),
        }
    }
    let selected_duplicates: std::collections::BTreeMap<u16, usize> = duplicates
        .iter()
        .filter(|(id, _)| tree_ids.contains(id))
        .map(|(&id, &count)| (id, count))
        .collect();
    if !broken_pipe && let Some(note) = duplicates_note(&selected_duplicates) {
        match out.writeln_str(&note) {
            Ok(()) => {}
            Err(CliError::BrokenPipe) => broken_pipe = true,
            Err(other) => return Err(other),
        }
    }

    macro_rules! write_or_break {
        ($expr:expr) => {
            match $expr {
                Ok(()) => {}
                Err(CliError::BrokenPipe) => {
                    broken_pipe = true;
                    break;
                }
                Err(other) => return Err(other),
            }
        };
    }

    for (idx, chunk) in selected_chunks.iter().enumerate() {
        if idx > 0 {
            write_or_break!(out.writeln_str(""));
        }
        let bhav = match lift_bhav(chunk.id, &chunk.label, iff.data(chunk)) {
            Ok(b) => b,
            Err(err) => {
                if tree_id.is_some() {
                    return Err(format!(
                        "failed to parse BHAV #{} ({:#06x}) in {source_label}: {err}",
                        chunk.id, chunk.id
                    )
                    .into());
                }
                summary.parse_errors += 1;
                write_or_break!(out.writeln_str(&format!(
                    "// tree {} \"{}\": failed to parse BHAV ({})",
                    chunk.id,
                    sanitize_single_line(&chunk.label),
                    sanitize_single_line(&err.to_string())
                )));
                continue;
            }
        };

        if raw {
            write_or_break!(out.writeln_str(&format!(
                "// .air (Antics IR) raw tree {} \"{}\"",
                bhav.id,
                sanitize_single_line(&bhav.label)
            )));
            let src = format_bhav_raw_air(&bhav);
            write_or_break!(out.write_str(&src));
            if !src.ends_with('\n') {
                write_or_break!(out.writeln_str(""));
            }
            continue;
        }

        // Callee arities depend on the scope the calling tree runs in.
        let tree_arities = resolved.map(|r| r.for_tree(bhav.id));
        let arities = tree_arities.map(|r| &r.arities);
        let outcome =
            lift_bhav_structured_with_context(&bhav, lift_opts, arities, symbols.as_ref());
        let emitted_src = match outcome {
            StructuredLiftOutcome::Lifted(src) => {
                write_or_break!(out.writeln_str(&format!(
                    "// .air (Antics IR) tree {} \"{}\"",
                    bhav.id,
                    sanitize_single_line(&bhav.label)
                )));
                write_or_break!(out.write_str(&src));
                if !src.ends_with('\n') {
                    write_or_break!(out.writeln_str(""));
                }
                src
            }
            other => {
                let reason = match tree_arities {
                    Some(resolved) => detailed_lift_reason(&other, &bhav, resolved),
                    None => lift_reason(&other).unwrap_or_else(|| "unknown".to_owned()),
                };
                write_or_break!(out.writeln_str(&format!(
                    "// tree {} \"{}\": structured lift fallback ({reason}); showing decoded labeled-CFG .air (Antics IR)",
                    bhav.id,
                    sanitize_single_line(&bhav.label)
                )));
                let labeled_src = format_bhav_labeled_air_with_context(
                    &bhav,
                    lift_opts,
                    arities,
                    symbols.as_ref(),
                );
                write_or_break!(out.write_str(&labeled_src));
                if !labeled_src.ends_with('\n') {
                    write_or_break!(out.writeln_str(""));
                }
                labeled_src
            }
        };
        if verify_equiv {
            let status_line = match compile_air(&emitted_src) {
                Ok(compiled) => {
                    if let Some(recompiled) = compiled.behaviors.get(&bhav.id) {
                        match check_bhav_equivalent_with_arities(
                            &bhav,
                            recompiled,
                            &EquivOptions::default(),
                            arities,
                        ) {
                            EquivResult::Equivalent {
                                states_checked,
                                paths_verified,
                            } => format!(
                                "// verify-equiv: Equivalent ({states_checked} states checked, {paths_verified} paths verified){}",
                                if arities.is_some() {
                                    " under the callee arities above"
                                } else {
                                    ""
                                }
                            ),
                            EquivResult::Counterexample { path, divergence } => {
                                summary.counterexamples += 1;
                                format!(
                                    "// verify-equiv: Counterexample(after {} step(s): {})",
                                    path.len(),
                                    sanitize_single_line(&divergence)
                                )
                            }
                            EquivResult::Inconclusive { reason } => {
                                summary.inconclusive += 1;
                                format!(
                                    "// verify-equiv: Inconclusive({})",
                                    sanitize_single_line(&reason)
                                )
                            }
                        }
                    } else {
                        summary.compile_errors += 1;
                        format!(
                            "// verify-equiv: CompileError(recompiled output missing tree #{})",
                            bhav.id
                        )
                    }
                }
                Err(err) => {
                    summary.compile_errors += 1;
                    format!(
                        "// verify-equiv: CompileError({})",
                        sanitize_single_line(&err.to_string())
                    )
                }
            };
            write_or_break!(out.writeln_str(&status_line));
        }
    }

    if !broken_pipe {
        match out.flush() {
            Ok(()) => {}
            Err(CliError::BrokenPipe) => broken_pipe = true,
            Err(other) => return Err(other),
        }
    }

    summary.into_result(broken_pipe)
}

pub(super) fn cmd_lift(args: &[OsString]) -> Result<(), CliError> {
    let mut input_path: Option<PathBuf> = None;
    let mut entry_name: Option<String> = None;
    let mut tree_id: Option<u16> = None;
    let mut list = false;
    let mut filter: Option<String> = None;
    let mut raw = false;
    let mut relax_padding = false;
    let mut no_comments = false;
    let mut verify_equiv = false;
    let mut v2 = false;
    let mut behavioral = false;
    let mut overlay = false;
    let mut batch_manifest: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut jobs: Option<usize> = None;
    let mut arity_opts = ArityOptions::default();
    let mut end_of_flags = false;

    let mut i = 1usize;
    while i < args.len() {
        let arg = args[i].as_os_str();
        if !end_of_flags {
            if let Some(s) = arg.to_str() {
                match s {
                    "-h" | "--help" => {
                        print_usage();
                        return Ok(());
                    }
                    "--" => {
                        end_of_flags = true;
                        i += 1;
                        continue;
                    }
                    "--entry" | "-e" => {
                        if entry_name.is_some() {
                            return Err("duplicate --entry flag".to_owned().into());
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing entry name after --entry".to_owned())?;
                        entry_name = Some(os_arg_to_str(val, "--entry value")?.to_owned());
                        i += 2;
                        continue;
                    }
                    "--tree" | "-t" => {
                        if tree_id.is_some() {
                            return Err("duplicate --tree flag".to_owned().into());
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing tree ID after --tree".to_owned())?;
                        tree_id = Some(parse_tree_id(os_arg_to_str(val, "--tree value")?)?);
                        i += 2;
                        continue;
                    }
                    "--list" | "-l" => {
                        list = true;
                        i += 1;
                        continue;
                    }
                    "--filter" | "-f" => {
                        if filter.is_some() {
                            return Err("duplicate --filter flag".to_owned().into());
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing substring after --filter".to_owned())?;
                        filter = Some(os_arg_to_str(val, "--filter value")?.to_owned());
                        i += 2;
                        continue;
                    }
                    "--raw" => {
                        raw = true;
                        i += 1;
                        continue;
                    }
                    "--relax-padding" => {
                        relax_padding = true;
                        i += 1;
                        continue;
                    }
                    "--no-comments" => {
                        no_comments = true;
                        i += 1;
                        continue;
                    }
                    "--verify-equiv" => {
                        verify_equiv = true;
                        i += 1;
                        continue;
                    }
                    "--no-catalog" => {
                        arity_opts.no_catalog = true;
                        i += 1;
                        continue;
                    }
                    "--v2" => {
                        v2 = true;
                        i += 1;
                        continue;
                    }
                    "--behavioral" => {
                        behavioral = true;
                        i += 1;
                        continue;
                    }
                    "--overlay" => {
                        overlay = true;
                        i += 1;
                        continue;
                    }
                    "--batch" => {
                        if batch_manifest.is_some() {
                            return Err("duplicate --batch flag".to_owned().into());
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing manifest path after --batch".to_owned())?;
                        batch_manifest = Some(PathBuf::from(val));
                        i += 2;
                        continue;
                    }
                    "--out-dir" | "-o" => {
                        if out_dir.is_some() {
                            return Err("duplicate --out-dir flag".to_owned().into());
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing directory after --out-dir".to_owned())?;
                        out_dir = Some(PathBuf::from(val));
                        i += 2;
                        continue;
                    }
                    "--jobs" | "-j" => {
                        if jobs.is_some() {
                            return Err("duplicate --jobs flag".to_owned().into());
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing thread count after --jobs".to_owned())?;
                        let s = os_arg_to_str(val, "--jobs value")?;
                        let n: usize = s
                            .parse()
                            .map_err(|_| format!("invalid --jobs value '{s}' (expected >= 1)"))?;
                        if n == 0 {
                            return Err("--jobs must be at least 1".to_owned().into());
                        }
                        jobs = Some(n);
                        i += 2;
                        continue;
                    }
                    "--install" => {
                        if arity_opts.install.is_some() {
                            return Err("duplicate --install flag".to_owned().into());
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| "missing directory after --install".to_owned())?;
                        arity_opts.install = Some(PathBuf::from(val));
                        i += 2;
                        continue;
                    }
                    "--globals" | "--semiglobal" => {
                        let slot = if s == "--globals" {
                            &mut arity_opts.globals
                        } else {
                            &mut arity_opts.semi_global
                        };
                        if slot.is_some() {
                            return Err(format!("duplicate {s} flag").into());
                        }
                        let val = args
                            .get(i + 1)
                            .ok_or_else(|| format!("missing file after {s}"))?;
                        *slot = Some(os_arg_to_str(val, &format!("{s} value"))?.to_owned());
                        i += 2;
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
        if input_path.is_some() {
            return Err(format!("unexpected extra argument '{}'", Path::new(arg).display()).into());
        }
        input_path = Some(PathBuf::from(arg));
        i += 1;
    }

    if batch_manifest.is_none() && (out_dir.is_some() || jobs.is_some()) {
        return Err("--out-dir and --jobs require --batch".to_owned().into());
    }
    if batch_manifest.is_some() && !v2 {
        return Err("--batch requires --v2".to_owned().into());
    }
    if batch_manifest.is_some() && (input_path.is_some() || entry_name.is_some()) {
        return Err(
            "--batch cannot be combined with a positional input path or --entry"
                .to_owned()
                .into(),
        );
    }

    if v2
        && (list
            || tree_id.is_some()
            || filter.is_some()
            || raw
            || relax_padding
            || no_comments
            || verify_equiv)
    {
        return Err(
            "--v2 cannot be combined with --list, --tree, --filter, --raw, --relax-padding, --no-comments, or --verify-equiv (it checks every tree itself)"
                .to_owned()
                .into(),
        );
    }
    if behavioral && !v2 {
        return Err(
            "--behavioral requires --v2 (use verify-equiv --behavioral to check .air lifts)"
                .to_owned()
                .into(),
        );
    }
    if overlay && !v2 {
        return Err("--overlay requires --v2".to_owned().into());
    }
    if arity_opts.install.is_some() && (raw || arity_opts.no_catalog) {
        return Err("--install cannot be combined with --raw or --no-catalog"
            .to_owned()
            .into());
    }
    if let Some(manifest_path) = batch_manifest {
        return cmd_lift_v2_batch(
            &manifest_path,
            out_dir.as_deref(),
            jobs,
            &arity_opts,
            behavioral,
            overlay,
        );
    }

    let input_path = input_path.ok_or_else(|| {
        print_usage();
        "lift requires <file.iff|archive.far>".to_owned()
    })?;
    if list && (tree_id.is_some() || raw || verify_equiv) {
        return Err(
            "--list cannot be combined with --tree, --raw, or --verify-equiv"
                .to_owned()
                .into(),
        );
    }
    if raw && verify_equiv {
        return Err("--verify-equiv cannot be combined with --raw"
            .to_owned()
            .into());
    }
    if raw && relax_padding {
        return Err("--relax-padding cannot be combined with --raw"
            .to_owned()
            .into());
    }
    if tree_id.is_some() && filter.is_some() {
        return Err("--filter cannot be combined with --tree".to_owned().into());
    }
    if raw
        && (arity_opts.no_catalog
            || arity_opts.globals.is_some()
            || arity_opts.semi_global.is_some())
    {
        return Err(
            "--globals, --semiglobal, and --no-catalog cannot be combined with --raw (raw output does not use callee arities)"
                .to_owned()
                .into(),
        );
    }
    let lift_opts = LiftOptions {
        strict_padding: !relax_padding,
        annotate_comments: !no_comments,
    };

    let safe_input_path = sanitize_path_display(&input_path);
    // `file` stays open until the catalog lookup is done: while it is open its inode
    // cannot be freed and reused by another file.
    let (mut file, file_len, header) = read_regular_file_prefix(&input_path)?;
    // The identity of the file the bytes are read from (fstat on this handle), so the
    // catalog lookup can never match a different file now at this path.
    let input_identity = FileIdentity::of_open(&file, &input_path).map_err(|e| e.to_string());
    let has_far_ext = input_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("far"));
    let has_far_magic = header.len() >= 8 && &header[..8] == b"FAR!byAZ";
    let is_far = has_far_ext || has_far_magic;

    let mut out = OutWriter::stdout();

    let (iff_bytes, source_label, far_member) = if is_far {
        let (manifest_off, entries) =
            read_far_directory(&mut file, file_len, &header, &input_path)?;
        match entry_name {
            None => {
                if arity_opts.no_catalog
                    || arity_opts.globals.is_some()
                    || arity_opts.semi_global.is_some()
                {
                    return Err("--globals, --semiglobal, and --no-catalog need --entry <name.iff> (listing an archive's entries does not lift trees)"
                        .to_owned()
                        .into());
                }
                if !list {
                    return Err(format!(
                        "{safe_input_path} is a FAR archive; pass --list to list .iff entries or --entry <name.iff> to inspect one"
                    )
                    .into());
                }
                let filter_lower = filter.as_deref().map(str::to_lowercase);
                let mut iff_entries: Vec<&far::Entry> = entries
                    .iter()
                    .filter(|e| is_iff_entry_name(&e.name))
                    .filter(|e| match &filter_lower {
                        Some(needle) => e.name.to_lowercase().contains(needle),
                        None => true,
                    })
                    .collect();
                iff_entries
                    .sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.offset.cmp(&b.offset)));
                for entry in iff_entries {
                    out.writeln_str(&sanitize_single_line(&entry.name))?;
                }
                out.flush()?;
                return Ok(());
            }
            Some(ref query) => {
                let entry = resolve_far_entry(&entries, query, &input_path)?;
                let member_bytes = read_far_member(&mut file, entry, manifest_off, &input_path)?;
                let label = format!("{safe_input_path}!{}", sanitize_single_line(&entry.name));
                let member = (entry.name.clone(), u64::from(entry.offset));
                (member_bytes, label, Some(member))
            }
        }
    } else {
        if entry_name.is_some() {
            return Err(format!(
                "--entry is only valid for .far archives ({safe_input_path} is not a FAR archive)"
            )
            .into());
        }
        let bytes = read_bounded_iff_file(&input_path, &mut file, file_len, header)?;
        (bytes, safe_input_path, None)
    };

    let iff =
        Iff::parse(iff_bytes).map_err(|e| format!("failed to parse IFF {source_label}: {e}"))?;

    let KeptBhavs {
        chunks: bhav_chunks,
        duplicates,
    } = vm_kept_bhavs(&iff);

    // Resolved after tree selection (so a bad override never masks a not-found tree), and
    // skipped for `--raw`, which does not use arities, or when there is nothing to lift and
    // no explicit override to validate.
    let has_overrides = arity_opts.globals.is_some() || arity_opts.semi_global.is_some();
    let nothing_to_lift = bhav_chunks.is_empty();
    #[cfg(feature = "install-catalog")]
    let mut cached_catalog: Option<sims_antics::arity_catalog::InstallArityCatalog> = None;
    #[allow(unused_mut)]
    let mut resolve_arities = || -> Result<Option<FileArities>, CliError> {
        if raw || (nothing_to_lift && !has_overrides) {
            return Ok(None);
        }
        resolve_lift_arities(
            &iff,
            &input_path,
            input_identity.as_ref().map_err(String::as_str),
            far_member
                .as_ref()
                .map(|(name, offset)| (name.as_str(), *offset)),
            &arity_opts,
            #[cfg(feature = "install-catalog")]
            &mut cached_catalog,
        )
        .map(Some)
    };

    if v2 {
        let resolved = resolve_arities()?;
        // With `--install`, the private trees code elsewhere in the install runs.
        #[cfg(feature = "install-catalog")]
        let external_trees = match (&mut cached_catalog, &input_identity) {
            (Some(catalog), Ok(identity)) if arity_opts.install.is_some() => {
                let member = far_member
                    .as_ref()
                    .map(|(name, offset)| (name.as_str(), *offset));
                let resource = catalog.resource_for(&input_path, identity, member);
                catalog.external_trees(&resource)
            }
            _ => None,
        };
        #[cfg(not(feature = "install-catalog"))]
        let external_trees = None;
        return lift_v2(
            &iff,
            resolved.as_ref(),
            &arity_opts,
            #[cfg(feature = "install-catalog")]
            cached_catalog.as_ref().map(|c| &c.index),
            LiftV2Mode {
                behavioral,
                overlay,
                external_trees,
            },
            &source_label,
            &mut out,
        );
    }

    if list {
        let resolved = resolve_arities()?;
        let filter_lower = filter.as_deref().map(str::to_lowercase);
        if let Some(resolved) = &resolved {
            let listed: Vec<u16> = bhav_chunks
                .iter()
                .filter(|c| {
                    filter_lower
                        .as_ref()
                        .is_none_or(|needle| bhav_matches_filter(c.id, &c.label, needle))
                })
                .map(|c| c.id)
                .collect();
            out.writeln_str(&format!(
                "// arity sources: {}",
                sanitize_single_line(&resolved.describe_for(&listed))
            ))?;
        }
        if let Some(note) = duplicates_note(&duplicates) {
            out.writeln_str(&note)?;
        }
        out.writeln_str(&format!(
            "{:<7} {:<8} {:<5} {:<5} {:<7} {:<36} {}",
            "ID", "HEX", "INS", "ARGS", "LOCALS", "STATUS", "NAME"
        ))?;
        for chunk in bhav_chunks {
            if let Some(ref needle) = filter_lower
                && !bhav_matches_filter(chunk.id, &chunk.label, needle)
            {
                continue;
            }
            let safe_name = sanitize_single_line(&chunk.label);
            match lift_bhav(chunk.id, &chunk.label, iff.data(chunk)) {
                Ok(bhav) => {
                    let list_opts = LiftOptions {
                        strict_padding: lift_opts.strict_padding,
                        annotate_comments: false,
                    };
                    let tree_arities = resolved.as_ref().map(|r| r.for_tree(bhav.id));
                    let status = match lift_bhav_structured_with_arities(
                        &bhav,
                        list_opts,
                        tree_arities.map(|r| &r.arities),
                    ) {
                        StructuredLiftOutcome::Lifted(src) => {
                            let raw_count = src.matches("op 0x").count();
                            if raw_count == 0 {
                                "structured".to_owned()
                            } else {
                                format!("structured ({raw_count} inline raw op)")
                            }
                        }
                        other => format!(
                            "labeled-cfg ({})",
                            match tree_arities {
                                Some(resolved) => short_lift_reason(&other, &bhav, resolved),
                                None => lift_reason(&other).unwrap_or_else(|| "unknown".to_owned()),
                            }
                        ),
                    };
                    out.writeln_str(&format!(
                        "{:<7} {:#06x}   {:<5} {:<5} {:<7} {:<36} {}",
                        bhav.id,
                        bhav.id,
                        bhav.instructions.len(),
                        bhav.args,
                        bhav.locals,
                        status,
                        safe_name
                    ))?;
                }
                Err(err) => {
                    let status =
                        format!("unparseable ({})", sanitize_single_line(&err.to_string()));
                    out.writeln_str(&format!(
                        "{:<7} {:#06x}   {:<5} {:<5} {:<7} {:<36} {}",
                        chunk.id, chunk.id, "-", "-", "-", status, safe_name
                    ))?;
                }
            }
        }
        out.flush()?;
        return Ok(());
    }

    let selected_chunks: Vec<&sims_formats::iff::Chunk> = if let Some(target_id) = tree_id {
        let chunk = bhav_chunks
            .iter()
            .copied()
            .find(|c| c.id == target_id)
            .ok_or_else(|| {
                format!("BHAV #{target_id} ({target_id:#06x}) not found in {source_label}")
            })?;
        vec![chunk]
    } else if let Some(ref needle_raw) = filter {
        let needle = needle_raw.to_lowercase();
        let matched: Vec<_> = bhav_chunks
            .into_iter()
            .filter(|c| bhav_matches_filter(c.id, &c.label, &needle))
            .collect();
        if matched.is_empty() {
            return Err(format!(
                "no BHAV chunks matched filter '{}' in {source_label}",
                sanitize_single_line(needle_raw)
            )
            .into());
        }
        matched
    } else {
        bhav_chunks
    };

    let resolved = resolve_arities()?;
    emit_lifted_bhavs(
        &iff,
        &selected_chunks,
        &source_label,
        tree_id,
        raw,
        resolved.as_ref(),
        &duplicates,
        lift_opts,
        verify_equiv,
        &mut out,
    )
}
