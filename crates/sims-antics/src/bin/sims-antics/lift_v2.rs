//! Single-entry `lift --v2` and the library information it shares with batches.

use super::*;

/// How a single-entry `lift --v2` checks its trees.
#[derive(Default)]
pub(super) struct LiftV2Mode {
    /// `--behavioral`.
    pub behavioral: bool,
    /// `--overlay`: check each tree inside the original's asset envelope.
    pub overlay: bool,
    /// The file's private trees other install files run (`--install`), written `pub fn`.
    pub external_trees: Option<BTreeSet<u16>>,
}

/// `sims-antics verify-equiv <a.iff> <b.iff>`: whole-file resource and BHAV equivalence.
/// `sims-antics fmt [--check] [--stdout] <path...>`: canonical `.antics` v2 layout.
/// `lift --v2`: prints the object as checked `.antics` v2 and a per-tree summary on
/// stderr. Exits 1 when a tree differs even written as `raw`.
pub(super) fn lift_v2(
    iff: &Iff,
    resolved: Option<&FileArities>,
    arity_opts: &ArityOptions,
    #[cfg(feature = "install-catalog")] cached_index: Option<&sims_content::Index>,
    mode: LiftV2Mode,
    source_label: &str,
    out: &mut OutWriter<impl Write>,
) -> Result<(), CliError> {
    let LiftV2Mode {
        behavioral,
        overlay,
        external_trees,
    } = mode;
    // Library arities are the same for every private caller; private ones come from the file.
    let library_arities: BTreeMap<u16, usize> = resolved
        .map(|r| {
            r.for_tree(4096)
                .arities
                .iter()
                .filter(|&(id, _)| !(4096..=8191).contains(id))
                .map(|(&id, &n)| (id, n))
                .collect()
        })
        .unwrap_or_default();
    let lib_info = lift_v2_library_info(
        arity_opts,
        resolved,
        &library_arities,
        #[cfg(feature = "install-catalog")]
        cached_index,
        None,
        None,
        behavioral,
    );
    let options = DecompileV2Options {
        library_arities,
        library_names: lib_info.names,
        library_temp_effects: lib_info.temp_effects,
        library_contexts: lib_info.contexts,
        library_argless: lib_info.argless,
        library_private_callers: lib_info.private_callers,
        behavioral,
        overlay,
        external_trees,
        ..DecompileV2Options::default()
    };
    let report = decompile_iff_to_v2_report(iff, &options)
        .map_err(|e| format!("failed to decompile {source_label}: {e}"))?;
    out.write_str(&report.source)?;
    out.flush()?;
    print_lift_v2_report_summary(&report, source_label, behavioral);
    if report.counterexamples() > 0 {
        return Err(CliError::Exit(1));
    }
    Ok(())
}

pub(super) fn summarize_v2_report(
    report: &sims_antics::v2::DecompileV2Report,
) -> ([usize; 5], usize, usize) {
    let mut counts: [usize; 5] = [0; 5];
    let (mut idiomatic, mut raw_statements) = (0usize, 0usize);
    for t in &report.trees {
        let slot = match &t.check {
            TreeCheck::Identical => 0,
            TreeCheck::Equivalent => 1,
            TreeCheck::Inconclusive(_) | TreeCheck::NotChecked => 2,
            TreeCheck::Omitted(_) => 3,
            TreeCheck::Different(_) => 4,
        };
        counts[slot] += 1;
        if t.style == sims_antics::v2::TreeStyle::Idiomatic {
            idiomatic += 1;
            raw_statements += t.raw_statements;
        }
    }
    (counts, idiomatic, raw_statements)
}

pub(super) fn print_lift_v2_report_summary(
    report: &sims_antics::v2::DecompileV2Report,
    source_label: &str,
    behavioral: bool,
) {
    let (counts, idiomatic, raw_statements) = summarize_v2_report(report);
    eprintln!(
        "decompiled {} tree(s) from {source_label}{}: {} identical, {} equivalent, {} inconclusive, {} omitted, {} different; {idiomatic} idiomatic ({raw_statements} raw statement(s)), {} raw; {} init/main tree(s) written as plain trees",
        report.trees.len(),
        if behavioral {
            " (behavioral, node numbers and frame storage not compared)"
        } else {
            ""
        },
        counts[0],
        counts[1],
        counts[2],
        counts[3],
        counts[4],
        report.trees.len() - idiomatic - counts[3],
        report
            .trees
            .iter()
            .filter(|t| t.standalone_lifecycle)
            .count(),
    );
    for t in &report.trees {
        let why = match &t.check {
            TreeCheck::Inconclusive(why) => format!("inconclusive: {why}"),
            TreeCheck::Omitted(why) => format!("omitted: {why}"),
            TreeCheck::Different(why) => format!("different: {why}"),
            _ => continue,
        };
        eprintln!("  tree {}: {}", t.id, sanitize_single_line(&why));
    }
    if !report.resources_not_reproduced.is_empty() {
        eprintln!(
            "note: {} resource chunk(s) are not reproduced byte for byte ({}); trees that read them are checked as code only",
            report.resources_not_reproduced.len(),
            report.resources_not_reproduced.join(", ")
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lift_v2_library_info(
    opts: &ArityOptions,
    resolved: Option<&FileArities>,
    library_arities: &BTreeMap<u16, usize>,
    #[cfg(feature = "install-catalog")] cached_index: Option<&sims_content::Index>,
    preloaded_global: Option<&Iff>,
    preloaded_semi: Option<&Iff>,
    behavioral: bool,
) -> LiftV2LibraryInfo {
    let mut names = BTreeMap::new();
    let mut owned_global: Option<Iff> = None;
    let mut owned_semi: Option<Iff> = None;
    let mut add_names = |iff: &Iff, range: std::ops::RangeInclusive<u16>| {
        names.extend(
            vm_kept_bhavs(iff)
                .chunks
                .into_iter()
                .filter(|c| range.contains(&c.id))
                .map(|c| (c.id, c.label.clone())),
        );
    };
    if let Some(iff) = preloaded_global {
        add_names(iff, GLOBAL_TREES);
    } else if let Some(spec) = &opts.globals
        && let Ok((iff, _)) = read_override_iff(spec, Some("Global.iff"), "--globals")
    {
        add_names(&iff, GLOBAL_TREES);
        owned_global = Some(iff);
    }
    if let Some(iff) = preloaded_semi {
        add_names(iff, SEMI_GLOBAL_TREES);
    } else if let Some(spec) = &opts.semi_global
        && let Ok((iff, _)) = read_override_iff(spec, None, "--semiglobal")
    {
        add_names(&iff, SEMI_GLOBAL_TREES);
        owned_semi = Some(iff);
    }

    #[cfg(feature = "install-catalog")]
    {
        let need_global = preloaded_global.is_none() && owned_global.is_none();
        let need_semi = preloaded_semi.is_none() && owned_semi.is_none();
        if !opts.no_catalog
            && (need_global || need_semi)
            && let Some(root) = opts.install.as_deref()
        {
            let fallback_index = if cached_index.is_none() {
                sims_content::Install::detect(root)
                    .ok()
                    .and_then(|install| sims_content::Index::build(&install).ok())
            } else {
                None
            };
            if let Some(index) = cached_index.or(fallback_index.as_ref()) {
                let global = need_global
                    .then(|| {
                        index
                            .named("Global.iff")
                            .find(|(_, r)| {
                                r.mount == 0 && r.name().eq_ignore_ascii_case("Global.iff")
                            })
                            .map(|(_, r)| r)
                    })
                    .flatten();
                let semi_global = need_semi
                    .then(|| {
                        resolved
                            .map(|r| &r.for_tree(4096).semi_global.source)
                            .and_then(|source| match source {
                                AritySource::Catalog(location) => index
                                    .resources
                                    .iter()
                                    .find(|r| r.location(&index.root) == *location),
                                _ => None,
                            })
                    })
                    .flatten();
                if let Some(resource) = global
                    && std::fs::metadata(&resource.path).is_ok_and(|m| m.is_file())
                    && let Ok(bytes) = resource.read()
                    && let Ok(iff) = Iff::parse(bytes)
                {
                    add_names(&iff, GLOBAL_TREES);
                    owned_global = Some(iff);
                }
                if let Some(resource) = semi_global
                    && std::fs::metadata(&resource.path).is_ok_and(|m| m.is_file())
                    && let Ok(bytes) = resource.read()
                    && let Ok(iff) = Iff::parse(bytes)
                {
                    add_names(&iff, SEMI_GLOBAL_TREES);
                    owned_semi = Some(iff);
                }
            }
        }
    }
    #[cfg(not(feature = "install-catalog"))]
    let _ = resolved;

    let global_ref = preloaded_global.or(owned_global.as_ref());
    let semi_ref = preloaded_semi.or(owned_semi.as_ref());

    let mut argless = BTreeSet::new();
    for (lib, semi) in [(global_ref, false), (semi_ref, true)] {
        if let Some(lib) = lib
            && let Ok(ids) = library_argless_from_iff(&lib.bytes, semi)
        {
            argless.extend(ids);
        }
    }
    let mut effects = BTreeMap::new();
    let mut private_callers = LibraryPrivateCallers::default();
    if behavioral {
        if let Some(g) = global_ref {
            if let Ok(ge) = library_temp_effects_from_iff(&g.bytes, library_arities, &effects, true)
            {
                effects.extend(ge);
            }
            match library_private_callers_from_iff(&g.bytes, true) {
                Ok(audit) => private_callers.merge(&audit),
                Err(_) => private_callers.incomplete = true,
            }
        }
        if let Some(s) = semi_ref {
            if let Ok(se) =
                library_temp_effects_from_iff(&s.bytes, library_arities, &effects, false)
            {
                effects.extend(se);
            }
            match library_private_callers_from_iff(&s.bytes, false) {
                Ok(audit) => private_callers.merge(&audit),
                Err(_) => private_callers.incomplete = true,
            }
        }
    }
    LiftV2LibraryInfo {
        names,
        temp_effects: effects,
        contexts: if behavioral {
            infer_library_contexts(global_ref, semi_ref)
        } else {
            BTreeMap::new()
        },
        argless,
        private_callers,
    }
}
