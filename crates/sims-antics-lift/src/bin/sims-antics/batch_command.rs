//! The batch `lift --v2` command.

use super::*;

pub(super) fn cmd_lift_v2_batch(
    manifest_path: &Path,
    out_dir: Option<&Path>,
    jobs: Option<usize>,
    arity_opts: &ArityOptions,
    behavioral: bool,
    overlay: bool,
) -> Result<(), CliError> {
    let manifest_text = if manifest_path == Path::new("-") {
        let mut buf = Vec::new();
        std::io::stdin()
            .take(MAX_BATCH_MANIFEST_BYTES + 1)
            .read_to_end(&mut buf)
            .map_err(|e| format!("failed reading --batch manifest from stdin: {e}"))?;
        if buf.len() as u64 > MAX_BATCH_MANIFEST_BYTES {
            return Err(format!(
                "--batch manifest from stdin exceeds maximum size ({MAX_BATCH_MANIFEST_BYTES} bytes)"
            )
            .into());
        }
        String::from_utf8(buf)
            .map_err(|e| format!("--batch manifest from stdin is not valid UTF-8: {e}"))?
    } else {
        read_regular_text_file(manifest_path)?
    };
    let specs = parse_batch_manifest(&manifest_text)?;
    // Validate overrides and load shared install catalog before creating any output directories.
    let mut runtime = BatchLiftRuntime::new(arity_opts, behavioral, None)?;
    runtime.overlay = overlay;
    let out_root = match out_dir {
        Some(dir) => {
            let canon = ensure_real_dir(dir, None)?;
            let id = FileIdentity::of_path(&canon)
                .map_err(|e| format!("failed to identify output root {}: {e}", canon.display()))?;
            Some((canon, id))
        }
        None => None,
    };
    let out_root_canon = out_root.as_ref().map(|(c, _)| c.as_path());
    runtime.out_root = out_root.clone();

    // Collect all input paths (manifest rows, override files, and manifest file itself) so no
    // batch row can overwrite another row's input before it is read.
    let mut input_keys: BTreeSet<(FileIdentity, String)> = BTreeSet::new();
    let mut input_identities: BTreeSet<FileIdentity> = BTreeSet::new();
    if manifest_path != Path::new("-") {
        record_protected_input(manifest_path, &mut input_keys, &mut input_identities);
    }
    if let Some(spec) = &arity_opts.globals {
        record_protected_input(
            override_spec_path(spec),
            &mut input_keys,
            &mut input_identities,
        );
    }
    if let Some(spec) = &arity_opts.semi_global {
        record_protected_input(
            override_spec_path(spec),
            &mut input_keys,
            &mut input_identities,
        );
    }
    for spec in &specs {
        record_protected_input(&spec.src, &mut input_keys, &mut input_identities);
    }

    // Prepare output directories and reject duplicate targets (including case aliases and
    // destination-filesystem normalization aliases such as NFC vs NFD) and output-over-input
    // collisions before spawning workers.
    struct PreflightPlaceholders(Vec<PathBuf>);
    impl Drop for PreflightPlaceholders {
        fn drop(&mut self) {
            for path in self.0.drain(..) {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    let mut dir_cache: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    let mut seen_targets: BTreeSet<(FileIdentity, String)> = BTreeSet::new();
    let mut seen_file_ids: BTreeSet<FileIdentity> = BTreeSet::new();
    let mut placeholders = PreflightPlaceholders(Vec::new());
    let mut items = Vec::with_capacity(specs.len());
    for spec in specs {
        let (parent_canon, file_name) =
            resolve_batch_output_target(&spec.out_raw, out_root_canon, &mut dir_cache)?;
        let parent_id = FileIdentity::of_path(&parent_canon).map_err(|e| {
            format!(
                "failed to identify output directory {}: {e}",
                parent_canon.display()
            )
        })?;
        let target_key = (parent_id.clone(), file_name.to_lowercase());
        let dest = parent_canon.join(&file_name);
        if !seen_targets.insert(target_key.clone()) {
            return Err(format!(
                "duplicate batch output path '{}' (including case-insensitive aliases)",
                sanitize_path_display(&dest)
            )
            .into());
        }
        if let Ok(meta) = std::fs::symlink_metadata(&dest)
            && (meta.file_type().is_symlink() || !meta.file_type().is_file())
        {
            return Err(format!(
                "refusing to overwrite symlink or non-regular file {}",
                sanitize_path_display(&dest)
            )
            .into());
        }
        // Probe the destination directory with `O_CREAT | O_EXCL` so the destination filesystem
        // itself detects any filename alias under its exact case-folding and Unicode normalization
        // rules (e.g., APFS NFC vs NFD). Newly created placeholders are removed when `placeholders`
        // drops at the end of preflight; pre-existing files are never deleted.
        let dest_id = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest)
        {
            Ok(file) => {
                placeholders.0.push(dest.clone());
                FileIdentity::of_open(&file, &dest).map_err(|e| {
                    format!(
                        "failed to identify batch output target {}: {e}",
                        sanitize_path_display(&dest)
                    )
                })?
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let meta = std::fs::symlink_metadata(&dest).map_err(|err| {
                    format!(
                        "failed to inspect batch output target {}: {err}",
                        sanitize_path_display(&dest)
                    )
                })?;
                if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                    return Err(format!(
                        "refusing to overwrite symlink or non-regular file {}",
                        sanitize_path_display(&dest)
                    )
                    .into());
                }
                FileIdentity::of_path(&dest).map_err(|err| {
                    format!(
                        "failed to identify batch output target {}: {err}",
                        sanitize_path_display(&dest)
                    )
                })?
            }
            Err(e) => {
                return Err(format!(
                    "failed to prepare batch output target {}: {e}",
                    sanitize_path_display(&dest)
                )
                .into());
            }
        };
        if input_keys.contains(&target_key) || input_identities.contains(&dest_id) {
            return Err(format!(
                "batch output path '{}' collides with a batch input file",
                sanitize_path_display(&dest)
            )
            .into());
        }
        if !seen_file_ids.insert(dest_id) {
            return Err(format!(
                "duplicate batch output path '{}' (filesystem alias)",
                sanitize_path_display(&dest)
            )
            .into());
        }
        items.push(PreparedBatchItem {
            src: spec.src,
            entry: spec.entry,
            parent_canon,
            parent_id,
            file_name,
            est_bytes: 0,
        });
    }
    // Remove all temporary preflight placeholders before workers run so failed rows never leave
    // empty output files behind.
    drop(placeholders);

    // Warm FAR directory cache once per unique archive and estimate payload sizes for LPT
    // (largest-first) scheduling.
    let mut warmed_fars: BTreeMap<PathBuf, Option<Arc<CachedFarDir>>> = BTreeMap::new();
    for item in &mut items {
        if let Some(query) = item.entry.as_deref() {
            let dir_opt = warmed_fars
                .entry(item.src.clone())
                .or_insert_with(|| {
                    let (mut file, file_len, header) = read_regular_file_prefix(&item.src).ok()?;
                    let id = FileIdentity::of_open(&file, &item.src).map_err(|e| e.to_string());
                    runtime
                        .far_directory(&item.src, &mut file, file_len, &header, &id)
                        .ok()
                })
                .clone();
            if let Some(dir) = dir_opt
                && let Ok(entry) = resolve_far_entry(&dir.entries, query, &item.src)
            {
                item.est_bytes = u64::from(entry.stored_size);
            }
        } else if let Ok(meta) = std::fs::metadata(&item.src) {
            item.est_bytes = meta.len();
        }
    }

    let mut schedule: Vec<usize> = (0..items.len()).collect();
    schedule.sort_by(|&a, &b| {
        items[b]
            .est_bytes
            .cmp(&items[a].est_bytes)
            .then_with(|| a.cmp(&b))
    });

    let default_jobs = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1);
    let workers = jobs.unwrap_or(default_jobs).min(items.len().max(1));
    let outcomes: Mutex<Vec<Option<BatchItemOutcome>>> =
        Mutex::new((0..items.len()).map(|_| None).collect());

    if workers <= 1 || items.len() <= 1 {
        for &idx in &schedule {
            let outcome = runtime.lift_one(&items[idx]);
            outcomes.lock().expect("outcomes mutex poisoned")[idx] = Some(outcome);
        }
    } else {
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..workers {
                let next_ref = &next;
                let schedule_ref = &schedule;
                let items_ref = &items;
                let runtime_ref = &runtime;
                let outcomes_ref = &outcomes;
                s.spawn(move || {
                    loop {
                        let slot = next_ref.fetch_add(1, Ordering::Relaxed);
                        let Some(&idx) = schedule_ref.get(slot) else {
                            break;
                        };
                        let outcome = runtime_ref.lift_one(&items_ref[idx]);
                        outcomes_ref.lock().expect("outcomes mutex poisoned")[idx] = Some(outcome);
                    }
                });
            }
        });
    }

    let finished = outcomes.into_inner().expect("outcomes mutex poisoned");
    let mut ok_files = 0usize;
    let mut failed_files = 0usize;
    let mut counterexample_files = 0usize;
    let mut total_counts = [0usize; 5];

    for (idx, maybe_outcome) in finished.into_iter().enumerate() {
        let Some(outcome) = maybe_outcome else {
            failed_files += 1;
            eprintln!("error: batch item #{} did not produce a result", idx + 1);
            continue;
        };
        match outcome {
            BatchItemOutcome::Ok {
                source_label,
                report,
            } => {
                let (counts, _, _) = summarize_v2_report(&report);
                for (dst, &n) in total_counts.iter_mut().zip(&counts) {
                    *dst += n;
                }
                if report.counterexamples() > 0 {
                    counterexample_files += 1;
                } else {
                    ok_files += 1;
                }
                print_lift_v2_report_summary(&report, &source_label, behavioral);
            }
            BatchItemOutcome::Error(source_label, err) => {
                failed_files += 1;
                eprintln!(
                    "error: {}: {}",
                    sanitize_single_line(&source_label),
                    sanitize_single_line(&err)
                );
            }
        }
    }

    eprintln!(
        "batch lifted {}/{} object(s){} ({failed_files} failed, {counterexample_files} with counterexamples): {} identical, {} equivalent, {} inconclusive, {} omitted, {} different",
        ok_files,
        items.len(),
        if behavioral { " (behavioral)" } else { "" },
        total_counts[0],
        total_counts[1],
        total_counts[2],
        total_counts[3],
        total_counts[4],
    );

    if failed_files > 0 || counterexample_files > 0 {
        return Err(CliError::Exit(1));
    }
    Ok(())
}
