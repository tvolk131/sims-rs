//! Command-line dispatch.

use super::*;

pub(super) fn run() -> Result<(), CliError> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.is_empty() {
        print_usage();
        return Ok(());
    }
    let subcmd = os_arg_to_str(&args[0], "subcommand")?;
    if matches!(subcmd, "-h" | "--help" | "help") {
        print_usage();
        return Ok(());
    }

    match subcmd {
        "expand" => cmd_expand(&args),
        "check" => cmd_check(&args),
        "verify" => {
            let (target, pack_dir) = match parse_path_and_optional_pack(&args, "verify") {
                Ok(pair) => pair,
                Err(CliError::BrokenPipe) => return Ok(()),
                Err(e) => return Err(e),
            };
            let meta = std::fs::symlink_metadata(&target)
                .map_err(|e| format!("failed to access {}: {e}", target.display()))?;
            if meta.file_type().is_symlink() {
                return Err(format!("refusing symlink target {}", target.display()).into());
            }
            if meta.file_type().is_file() {
                let obj = compile_v2_object_file(&target, pack_dir.as_deref())
                    .map_err(|e| e.to_string())?;
                let report = verify_object_safety(&obj).map_err(|e| e.to_string())?;
                if report.is_ok() {
                    return write_stdout_line(&format!(
                        "VERIFIED: {} ({} BHAVs, {} lock invariants proven, 0 violations)",
                        obj.name, report.trees_checked, report.locks_verified
                    ));
                }
                for v in &report.violations {
                    eprintln!(
                        "VIOLATION [{}] {} ({:?} node {:?}): {}",
                        v.object, v.tree_name, v.category, v.node, v.message
                    );
                }
                return Err(format!(
                    "safety verification failed with {} violation(s)",
                    report.violations.len()
                )
                .into());
            }
            if !meta.file_type().is_dir() {
                return Err(
                    format!("{} is not a regular file or directory", target.display()).into(),
                );
            }
            if pack_dir.is_some() {
                return Err("--pack is only valid when verifying a single .antics file"
                    .to_owned()
                    .into());
            }
            let compiled = compile_pack_dir(&target).map_err(|e| e.to_string())?;
            let report = verify_pack_safety(&compiled).map_err(|e| e.to_string())?;
            if report.is_ok() {
                write_stdout_line(&format!(
                    "VERIFIED: {} ({} objects, {} BHAVs, {} lock invariants proven, 0 violations)",
                    report.pack_name,
                    report.objects.len(),
                    report.total_trees_checked(),
                    report.total_locks_verified()
                ))
            } else {
                for obj in &report.objects {
                    for v in &obj.violations {
                        eprintln!(
                            "VIOLATION [{}] {} ({:?} node {:?}): {}",
                            v.object, v.tree_name, v.category, v.node, v.message
                        );
                    }
                }
                Err(format!(
                    "safety verification failed with {} violation(s)",
                    report.total_violations()
                )
                .into())
            }
        }
        "equiv" => {
            let mut antics_path: Option<PathBuf> = None;
            let mut iff_path: Option<PathBuf> = None;
            let mut tree_id: Option<u16> = None;
            let mut pack_dir: Option<PathBuf> = None;
            let mut live_opts = LiveOptions::default();
            let mut i = 1usize;
            while i < args.len() {
                let arg = args[i].as_os_str();
                if let Some(s) = arg.to_str() {
                    match s {
                        "--tree" | "-t" => {
                            let val = args
                                .get(i + 1)
                                .ok_or_else(|| "missing tree ID after --tree".to_owned())?;
                            tree_id = Some(parse_tree_id(os_arg_to_str(val, "--tree value")?)?);
                            i += 2;
                            continue;
                        }
                        "--pack" | "-p" => {
                            let val = args
                                .get(i + 1)
                                .ok_or_else(|| "missing directory path after --pack".to_owned())?;
                            pack_dir = Some(PathBuf::from(val));
                            i += 2;
                            continue;
                        }
                        "--ignore-last-result" => {
                            live_opts.observe_last_result = false;
                            i += 1;
                            continue;
                        }
                        "--ignore-frame-residue" => {
                            live_opts.observe_frame_residue = false;
                            i += 1;
                            continue;
                        }
                        other if other.starts_with('-') => {
                            return Err(format!("unknown flag '{other}'").into());
                        }
                        _ => {}
                    }
                } else if os_arg_starts_with_dash(arg) {
                    return Err("unknown non-UTF-8 flag".to_owned().into());
                }
                if antics_path.is_none() {
                    antics_path = Some(PathBuf::from(arg));
                } else if iff_path.is_none() {
                    iff_path = Some(PathBuf::from(arg));
                } else {
                    return Err(format!(
                        "unexpected extra argument '{}'",
                        Path::new(arg).display()
                    )
                    .into());
                }
                i += 1;
            }
            let antics_path = antics_path.ok_or_else(|| "equiv requires <a.antics>".to_owned())?;
            let iff_path = iff_path.ok_or_else(|| "equiv requires <b.iff>".to_owned())?;
            let tree_id = tree_id.ok_or_else(|| "equiv requires --tree <id>".to_owned())?;

            let antics_src = if let Some(ref pdir) = pack_dir {
                sims_antics::v2::loader::read_v2_checked_file(&antics_path, Some(pdir))
                    .map_err(|e| e.to_string())?
                    .0
            } else {
                read_regular_text_file(&antics_path)?
            };
            // Side A: the compiled source, with its IFF when it is a v2 object.
            let (behaviors, file_a) = if is_v2_source(&antics_src) {
                let object = compile_v2_object_file(&antics_path, pack_dir.as_deref())
                    .map_err(|e| e.to_string())?;
                (object.behaviors, Some(object.iff_bytes))
            } else {
                let module = compile_air(&antics_src).map_err(|e| e.to_string())?;
                (module.behaviors, None)
            };
            if !behaviors.contains_key(&tree_id) {
                return Err(
                    format!("{} does not define tree #{tree_id}", antics_path.display()).into(),
                );
            }
            let (mut iff_file, iff_len, iff_hdr) = read_regular_file_prefix(&iff_path)?;
            let iff_bytes = read_bounded_iff_file(&iff_path, &mut iff_file, iff_len, iff_hdr)?;
            // The tree compared must be the one every loader runs: one chunk per type
            // and ID, and a usable map that selects it.
            let parsed = Iff::parse(iff_bytes.clone()).map_err(|e| e.to_string())?;
            if let Some(problem) = single_file_problem(&parsed) {
                return Err(format!("INCONCLUSIVE on tree #{tree_id}: {problem}").into());
            }
            extract_bhav_from_iff(&iff_bytes, tree_id).map_err(|e| e.to_string())?;
            // Side B: every tree of the IFF (one chunk per ID, checked above).
            let trees_b: std::collections::BTreeMap<u16, _> = parsed
                .chunks
                .iter()
                .filter(|c| &c.tag == b"BHAV")
                .filter_map(|c| {
                    lift_bhav(c.id, &c.label, parsed.data(c))
                        .ok()
                        .map(|bhav| (c.id, bhav))
                })
                .collect();
            // Each side calls the trees of its own file: the compiled source's for A,
            // the IFF's for B. A callee only one side defines has an unknown argument
            // count on the other, which the checkers treat as a possible difference.
            // As the VM's loader keeps them (`program.rs:588`).
            let arities_b: std::collections::BTreeMap<u16, usize> =
                library_arities_from_iff(&iff_bytes)
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|(id, n)| Some((id, n?)))
                    .collect();
            let arities_a: std::collections::BTreeMap<u16, usize> = behaviors
                .iter()
                .map(|(&id, bhav)| {
                    let argc = match bhav.format {
                        0x8000 => 4,
                        0x8001 => usize::from(bhav.args).min(4),
                        _ => usize::from(bhav.args),
                    };
                    (id, argc)
                })
                .collect();
            // The tree, and every tree it may run, must behave the same; a run that may
            // read the file's other resources needs two IFFs that differ in BHAV bodies
            // alone.
            let (method, result) = check_tree_with_callees(
                tree_id,
                &behaviors,
                file_a.as_deref(),
                &trees_b,
                Some(&iff_bytes),
                (&arities_a, &arities_b),
                &EquivOptions::default(),
                &live_opts,
            );
            match result {
                EquivResult::Equivalent {
                    states_checked,
                    paths_verified,
                } => write_stdout_line(&format!(
                    "EQUIVALENT: tree #{tree_id} ({method}: {states_checked} states checked, {paths_verified} paths verified){BUDGET_ASSUMPTION}"
                )),
                EquivResult::Counterexample { path, divergence } => Err(format!(
                    "COUNTEREXAMPLE on tree #{tree_id} ({method}) after {} step(s): {divergence}",
                    path.len()
                )
                .into()),
                EquivResult::Inconclusive { reason } => {
                    Err(format!("INCONCLUSIVE on tree #{tree_id}: {reason}").into())
                }
            }
        }
        "lift" => cmd_lift(&args),
        "fmt" => cmd_fmt(&args),
        "lint" => cmd_lint(&args),
        "check-corpus" => cmd_check_corpus(&args),
        "test" => cmd_test(&args),
        "verify-equiv" => match cmd_verify_equiv(&args) {
            Err(CliError::Message(msg)) => {
                eprintln!("error: {msg}");
                Err(CliError::Exit(2))
            }
            other => other,
        },
        "build" => {
            let mut pack_dir: Option<PathBuf> = None;
            let mut out_dir: Option<PathBuf> = None;
            let mut overlay: Option<String> = None;
            let mut i = 1usize;
            while i < args.len() {
                let arg = args[i].as_os_str();
                if let Some(s) = arg.to_str() {
                    match s {
                        "--out" | "-o" => {
                            let val = args
                                .get(i + 1)
                                .ok_or_else(|| "missing directory path after --out".to_owned())?;
                            out_dir = Some(PathBuf::from(val));
                            i += 2;
                            continue;
                        }
                        "--overlay" => {
                            let val = args.get(i + 1).ok_or_else(|| {
                                "missing <file.iff|archive.far!member.iff> after --overlay"
                                    .to_owned()
                            })?;
                            overlay = Some(os_arg_to_str(val, "--overlay")?.to_owned());
                            i += 2;
                            continue;
                        }
                        other if other.starts_with('-') => {
                            return Err(format!("unknown flag '{other}'").into());
                        }
                        _ => {}
                    }
                } else if os_arg_starts_with_dash(arg) {
                    return Err("unknown non-UTF-8 flag".to_owned().into());
                }
                if pack_dir.is_some() {
                    return Err(format!(
                        "unexpected extra argument '{}'",
                        Path::new(arg).display()
                    )
                    .into());
                }
                pack_dir = Some(PathBuf::from(arg));
                i += 1;
            }
            let pack_dir = pack_dir.ok_or_else(|| "build requires <pack_dir>".to_owned())?;
            let out_dir = out_dir.ok_or_else(|| "build requires --out <dir>".to_owned())?;
            if let Some(spec) = overlay {
                return build_overlay(&pack_dir, &spec, &out_dir);
            }

            let surfaces_stat = std::fs::symlink_metadata(pack_dir.join("surfaces.toml"));
            let house_stat = std::fs::symlink_metadata(pack_dir.join("starter-house.toml"));
            let has_world = !matches!(
                (&surfaces_stat, &house_stat),
                (Err(e1), Err(e2))
                    if e1.kind() == std::io::ErrorKind::NotFound
                        && e2.kind() == std::io::ErrorKind::NotFound
            );

            if has_world {
                // Compile and validate world manifests BEFORE creating any output directories.
                let standalone =
                    compile_standalone_pack_dir(&pack_dir).map_err(|e| e.to_string())?;
                let out_canon = ensure_real_dir(&out_dir, None)?;
                let objects_canon = ensure_real_dir(&out_canon.join("objects"), Some(&out_canon))?;
                let sounds_canon = ensure_real_dir(&out_canon.join("sounds"), Some(&out_canon))?;
                let floors_canon = ensure_real_dir(&out_canon.join("floors"), Some(&out_canon))?;
                let walls_canon = ensure_real_dir(&out_canon.join("walls"), Some(&out_canon))?;
                let chars_canon = ensure_real_dir(&out_canon.join("characters"), Some(&out_canon))?;
                let houses_canon = ensure_real_dir(&out_canon.join("houses"), Some(&out_canon))?;
                let nbhd_canon =
                    ensure_real_dir(&out_canon.join("neighborhood"), Some(&out_canon))?;

                write_contained_file(
                    &out_canon,
                    &standalone.pack.archive_name,
                    &standalone.pack.far_bytes,
                )?;
                for entry in &standalone.pack.objects {
                    write_contained_file(&objects_canon, &entry.iff_name, &entry.object.iff_bytes)?;
                }
                for (name, wav) in &standalone.pack.sounds_wav {
                    write_contained_file(&sounds_canon, &format!("{name}.wav"), wav)?;
                }
                for (name, bytes) in &standalone.floors {
                    write_contained_file(&floors_canon, name, bytes)?;
                }
                for (name, bytes) in &standalone.walls {
                    write_contained_file(&walls_canon, name, bytes)?;
                }
                for (name, bytes) in &standalone.characters {
                    write_contained_file(&chars_canon, name, bytes)?;
                }
                write_contained_file(
                    &houses_canon,
                    &standalone.house_iff_name,
                    &standalone.house_iff,
                )?;
                write_contained_file(
                    &nbhd_canon,
                    "Neighborhood.iff",
                    &standalone.neighborhood_iff,
                )?;
                println!(
                    "Built standalone {} v{} -> {} ({} objects, {} floors, {} walls, {} chars, {}, {} sims, {} bytes FAR, {} WAVs)",
                    standalone.pack.name,
                    standalone.pack.version,
                    out_dir.display(),
                    standalone.pack.objects.len(),
                    standalone.floors.len(),
                    standalone.walls.len(),
                    standalone.characters.len(),
                    standalone.house_iff_name,
                    standalone.starter_sims.len(),
                    standalone.pack.far_bytes.len(),
                    standalone.pack.sounds_wav.len()
                );
                Ok(())
            } else {
                let compiled = compile_pack_dir(&pack_dir).map_err(|e| e.to_string())?;
                let out_canon = ensure_real_dir(&out_dir, None)?;
                let objects_canon = ensure_real_dir(&out_canon.join("objects"), Some(&out_canon))?;
                let sounds_canon = ensure_real_dir(&out_canon.join("sounds"), Some(&out_canon))?;
                write_contained_file(&out_canon, &compiled.archive_name, &compiled.far_bytes)?;

                for entry in &compiled.objects {
                    write_contained_file(&objects_canon, &entry.iff_name, &entry.object.iff_bytes)?;
                }
                for (name, wav) in &compiled.sounds_wav {
                    let wav_name = format!("{name}.wav");
                    write_contained_file(&sounds_canon, &wav_name, wav)?;
                }

                println!(
                    "Built {} v{} -> {} ({} objects, {} bytes FAR, {} WAVs)",
                    compiled.name,
                    compiled.version,
                    out_dir.display(),
                    compiled.objects.len(),
                    compiled.far_bytes.len(),
                    compiled.sounds_wav.len()
                );
                Ok(())
            }
        }
        other => {
            print_usage();
            Err(format!("unknown subcommand '{other}'").into())
        }
    }
}

/// `build <file.antics> --overlay <base> --out <file.iff>`: the object built from the source
/// inside the base IFF's asset envelope ([`sims_antics::overlay`]), the file `lift --v2
/// --overlay` checks.
fn build_overlay(source: &Path, spec: &str, out: &Path) -> Result<(), CliError> {
    let (base, label) = read_override_iff(spec, None, "--overlay")?;
    let overlaid = sims_antics::overlay::build_overlay(source, None, &base).map_err(|e| {
        format!(
            "{} (overlaid on {label}): {e}",
            sanitize_path_display(source)
        )
    })?;
    if !overlaid.replaced.is_empty() {
        eprintln!(
            "note: {} chunk(s) the source builds are kept from {label} instead ({})",
            overlaid.replaced.len(),
            overlaid.replaced.join(", ")
        );
    }
    std::fs::write(out, &overlaid.iff_bytes)
        .map_err(|e| format!("failed to write {}: {e}", sanitize_path_display(out)))?;
    Ok(())
}

/// `check`'s `--tests` flag, taken out of `args` (before any `--`, and never the value of
/// `--pack` / `-p`), so the rest parse as before.
pub(super) fn take_tests_flag(args: &[OsString]) -> (Vec<OsString>, bool) {
    let mut out = Vec::with_capacity(args.len());
    let mut tests = false;
    let mut end_of_flags = false;
    let mut pack_value = false;
    for (i, arg) in args.iter().enumerate() {
        if i > 0 && !end_of_flags && !std::mem::take(&mut pack_value) {
            match arg.to_str() {
                Some("--") => end_of_flags = true,
                Some("--pack" | "-p") => pack_value = true,
                Some("--tests") => {
                    tests = true;
                    continue;
                }
                _ => {}
            }
        }
        out.push(arg.clone());
    }
    (out, tests)
}

/// `sims-antics check [--tests] <pack_dir|file.antics> [--pack <pack_dir>]`.
pub(super) fn cmd_check(args: &[OsString]) -> Result<(), CliError> {
    let (args, tests) = take_tests_flag(args);
    let (target, pack_dir) = match parse_path_and_optional_pack(&args, "check") {
        Ok(pair) => pair,
        Err(CliError::BrokenPipe) => return Ok(()),
        Err(e) => return Err(e),
    };
    let meta = std::fs::symlink_metadata(&target)
        .map_err(|e| format!("failed to access {}: {e}", target.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("refusing symlink target {}", target.display()).into());
    }
    if meta.file_type().is_dir() {
        if pack_dir.is_some() {
            return Err("--pack is only valid when checking a single .antics file"
                .to_owned()
                .into());
        }
        let compiled = compile_pack_dir(&target).map_err(|e| e.to_string())?;
        let total_bhavs: usize = compiled
            .objects
            .iter()
            .map(|o| o.object.behaviors.len())
            .sum();
        let tests_note = if tests {
            let (n, objects) = check_pack_tests(&target)?;
            format!("; {n} test(s) built in {objects} object(s)")
        } else {
            String::new()
        };
        return write_stdout_line(&format!(
            "OK: {} v{} ({} objects, {} BHAVs, {} bytes {}, {} WAVs{tests_note})",
            compiled.name,
            compiled.version,
            compiled.objects.len(),
            total_bhavs,
            compiled.far_bytes.len(),
            compiled.archive_name,
            compiled.sounds_wav.len()
        ));
    }
    if !meta.file_type().is_file() {
        return Err(format!("{} is not a regular file or directory", target.display()).into());
    }
    // Validate `--pack` containment before reading source bytes, then dispatch by format.
    let src = if let Some(ref pdir) = pack_dir {
        sims_antics::v2::loader::read_v2_checked_file(&target, Some(pdir))
            .map_err(|e| e.to_string())?
            .0
    } else {
        read_regular_text_file(&target)?
    };
    if is_v2_source(&src) {
        let obj =
            compile_v2_object_file(&target, pack_dir.as_deref()).map_err(|e| e.to_string())?;
        let tests_note = if tests {
            let n = check_object_tests(&target, pack_dir.as_deref())?;
            format!("; {n} test(s) built")
        } else {
            String::new()
        };
        write_stdout_line(&format!(
            "OK: {} (GUID {:#010x}, {} BHAVs, {} bytes IFF, {} WAVs{tests_note})",
            obj.name,
            obj.guid,
            obj.behaviors.len(),
            obj.iff_bytes.len(),
            obj.sounds_wav.len()
        ))
    } else if tests {
        Err(format!(
            "--tests needs a .antics v2 object; {} is .air, which has no #[test] fns",
            sanitize_path_display(&target)
        )
        .into())
    } else {
        let module = compile_air(&src).map_err(|e| e.to_string())?;
        write_stdout_line(&format!(
            "OK: .air module {} ({} BHAVs, {} BCONs, {} STR#s)",
            sanitize_path_display(&target),
            module.behaviors.len(),
            module.constants.len(),
            module.strings.len()
        ))
    }
}
