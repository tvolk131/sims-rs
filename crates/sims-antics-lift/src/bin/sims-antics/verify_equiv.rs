//! The `verify-equiv` command.

use super::*;

pub(super) fn cmd_verify_equiv(args: &[OsString]) -> Result<(), CliError> {
    let mut paths: Vec<PathBuf> = Vec::new();
    // Library files and whether each is a semi-global one.
    let mut with: Vec<(PathBuf, bool)> = Vec::new();
    let mut opts = IffEquivOptions::default();
    let mut show_all = false;
    // Parameter domains: `(tree, index, domain, where it came from)`.
    let mut assumed: Vec<(u16, u16, ParamDomain, String)> = Vec::new();
    let mut enum_sources: Vec<PathBuf> = Vec::new();
    let mut pack: Option<PathBuf> = None;
    let mut i = 1usize;
    while i < args.len() {
        let arg = args[i].as_os_str();
        if let Some(s) = arg.to_str() {
            let value = |name: &str| -> Result<&OsString, CliError> {
                args.get(i + 1)
                    .ok_or_else(|| CliError::Message(format!("missing value after {name}")))
            };
            match s {
                "--tree" | "-t" => {
                    opts.tree = Some(parse_tree_id(os_arg_to_str(value(s)?, "--tree value")?)?);
                    i += 2;
                    continue;
                }
                "--global" => {
                    with.push((PathBuf::from(value(s)?), false));
                    i += 2;
                    continue;
                }
                "--semi-global" => {
                    with.push((PathBuf::from(value(s)?), true));
                    i += 2;
                    continue;
                }
                "--my-attributes" => {
                    let v = os_arg_to_str(value(s)?, "--my-attributes value")?;
                    let n: usize = v
                        .parse()
                        .map_err(|_| format!("invalid --my-attributes count '{v}'"))?;
                    if n < sims_antics_verify::GUARANTEED_ATTRIBUTES {
                        return Err(format!(
                            "--my-attributes must be at least {} (whatever runs as me has that many)",
                            sims_antics_verify::GUARANTEED_ATTRIBUTES
                        )
                        .into());
                    }
                    opts.my_attribute_count = n;
                    i += 2;
                    continue;
                }
                "--ignore-scratch-pointer" => {
                    opts.live.observe_scratch_pointer = false;
                    i += 1;
                    continue;
                }
                "--ignore-frame-residue" => {
                    opts.live.observe_frame_residue = false;
                    i += 1;
                    continue;
                }
                "--ignore-last-result" => {
                    opts.live.observe_last_result = false;
                    i += 1;
                    continue;
                }
                "--behavioral" => {
                    opts.live.behavioral = true;
                    i += 1;
                    continue;
                }
                "--ignore-fault-last-result" => {
                    opts.live.observe_fault_last_result = false;
                    i += 1;
                    continue;
                }
                "--ignore-fault-scratch-pointer" => {
                    opts.live.observe_fault_scratch_pointer = false;
                    i += 1;
                    continue;
                }
                "--assume-equiv" => {
                    let v = os_arg_to_str(value(s)?, "--assume-equiv value")?;
                    for id in v.split(',') {
                        let id = parse_tree_id(id.trim())
                            .map_err(|_| format!("invalid --assume-equiv tree ID '{id}'"))?;
                        opts.assume_equiv.insert(id);
                    }
                    i += 2;
                    continue;
                }
                "--param-domain" => {
                    let v = os_arg_to_str(value(s)?, "--param-domain value")?;
                    let (tree, index, domain) =
                        parse_param_domain_arg(v).map_err(|e| e.to_string())?;
                    assumed.push((tree, index, domain, format!("--param-domain {v}")));
                    i += 2;
                    continue;
                }
                "--v2-enum-domains" => {
                    enum_sources.push(PathBuf::from(value(s)?));
                    i += 2;
                    continue;
                }
                "--pack" => {
                    if pack.is_some() {
                        return Err("duplicate --pack flag".to_owned().into());
                    }
                    pack = Some(PathBuf::from(value(s)?));
                    i += 2;
                    continue;
                }
                "--all" => {
                    show_all = true;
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
        if paths.len() == 2 {
            return Err(format!("unexpected extra argument '{}'", Path::new(arg).display()).into());
        }
        paths.push(PathBuf::from(arg));
        i += 1;
    }
    let [path_a, path_b] = <[PathBuf; 2]>::try_from(paths)
        .map_err(|_| "verify-equiv requires <a.iff> <b.iff>".to_owned())?;
    if pack.is_some() && enum_sources.is_empty() {
        return Err("--pack only applies to --v2-enum-domains".to_owned().into());
    }
    // The BHAV label each v2 domain's tree lowers to: both files must give the BHAV that
    // label, or the domain could constrain a different tree that took the ID.
    let mut labels: Vec<(u16, String, u32, String)> = Vec::new();
    for source in &enum_sources {
        let shown = sanitize_path_display(source);
        let found = v2_enum_param_domains(source, pack.as_deref())
            .map_err(|e| format!("--v2-enum-domains {shown}: {e}"))?;
        if found.is_empty() {
            eprintln!("note: --v2-enum-domains {shown}: no tree takes an enum-typed parameter");
        }
        for d in found {
            labels.push((d.tree, d.label.clone(), d.object_guid, shown.clone()));
            assumed.push((
                d.tree,
                d.param_index,
                d.domain,
                format!(
                    "{shown}: tree {} parameter {}: {}",
                    d.tree_name, d.param_name, d.enum_name
                ),
            ));
        }
    }
    let mut out = OutWriter::stdout();
    if !assumed.is_empty() {
        out.writeln_str(
            "ASSUMING parameter domains: an EQUIVALENT verdict holds only for runs that enter \
             each constrained tree with its parameters inside these sets",
        )?;
    }
    for (tree, index, domain, from) in assumed {
        let slot = opts.param_domains.entry(tree).or_default().entry(index);
        let line = match slot {
            std::collections::btree_map::Entry::Occupied(e) if *e.get() != domain => {
                return Err(format!(
                    "BHAV #{tree} param[{index}] is assumed both in {{{}}} and in {{{domain}}} ({from})",
                    e.get()
                )
                .into());
            }
            std::collections::btree_map::Entry::Occupied(_) => continue,
            std::collections::btree_map::Entry::Vacant(e) => {
                let line = format!("ASSUME: BHAV #{tree} param[{index}] in {{{domain}}} ({from})");
                e.insert(domain);
                line
            }
        };
        out.writeln_str(&sanitize_single_line(&line))?;
    }
    let read = |path: &Path| -> Result<Vec<u8>, CliError> {
        let (mut file, len, hdr) = read_regular_file_prefix(path)?;
        Ok(read_bounded_iff_file(path, &mut file, len, hdr)?)
    };
    // Each library supplies only its own range (`program.rs:1015`): the global file
    // trees 256 to 4095, a semi-global file 8192 and up, with the argument counts the
    // VM's loader keeps. The files are trusted to be the libraries the game loads; two
    // that disagree on a tree cannot both be, so that is an error.
    //
    // A tree is argument-free (its call reads no operand bytes) only if every file
    // that supplies it says so, and its count is 0.
    let mut library: std::collections::BTreeMap<u16, (Option<usize>, bool, PathBuf)> =
        std::collections::BTreeMap::new();
    let mut library_bytes: Vec<(Vec<u8>, bool)> = Vec::new();
    for (extra, semi) in &with {
        let bytes = read(extra)?;
        let arities =
            library_arities_from_iff(&bytes).map_err(|e| format!("{}: {e}", extra.display()))?;
        let argless = library_argless_from_iff(&bytes, *semi)
            .map_err(|e| format!("{}: {e}", extra.display()))?;
        let in_range = |id: u16| {
            if *semi {
                id >= 8192
            } else {
                (256..=4095).contains(&id)
            }
        };
        for (id, argc) in arities.into_iter().filter(|&(id, _)| in_range(id)) {
            let mut is_argless = argless.contains(&id);
            if let Some((seen, seen_argless, from)) = library.get(&id) {
                if *seen != argc {
                    let count = |n: &Option<usize>| {
                        n.map_or_else(
                            || "an unparseable tree".to_owned(),
                            |n| format!("{n} arguments"),
                        )
                    };
                    return Err(format!(
                        "library tree #{id} has {} in {} but {} in {}",
                        count(seen),
                        from.display(),
                        count(&argc),
                        extra.display()
                    )
                    .into());
                }
                is_argless &= *seen_argless;
            }
            library.insert(id, (argc, is_argless, extra.clone()));
        }
        if opts.live.behavioral {
            library_bytes.push((bytes, *semi));
        }
    }
    opts.extra_argless.extend(
        library
            .iter()
            .filter(|(_, (argc, argless, _))| *argless && *argc == Some(0))
            .map(|(&id, _)| id),
    );
    opts.extra_arities.extend(
        library
            .into_iter()
            .filter_map(|(id, (argc, _, _))| Some((id, argc?))),
    );
    if opts.live.behavioral && !library_bytes.is_empty() {
        // Compute global library temp effects first, then semi-globals using them.
        // If the same library ID appears in multiple supplied files, drop it so callers
        // treat its temp effects conservatively as `(0xFF, 0xFF)`.
        let mut seen_ids: std::collections::BTreeSet<u16> = std::collections::BTreeSet::new();
        let mut ambiguous_ids: std::collections::BTreeSet<u16> = std::collections::BTreeSet::new();
        for is_semi in [false, true] {
            for (bytes, semi) in &library_bytes {
                if *semi != is_semi {
                    continue;
                }
                if let Ok(iff) = Iff::parse(bytes.clone()) {
                    for c in &iff.chunks {
                        if &c.tag == b"BHAV"
                            && ((!is_semi && (256..=4095).contains(&c.id))
                                || (is_semi && c.id >= 8192))
                            && !seen_ids.insert(c.id)
                        {
                            ambiguous_ids.insert(c.id);
                        }
                    }
                }
                if let Ok(eff) = library_temp_effects_from_iff(
                    bytes,
                    &opts.extra_arities,
                    &opts.extra_temp_effects,
                    !is_semi,
                ) {
                    for (id, (r, w)) in eff {
                        if !ambiguous_ids.contains(&id) {
                            opts.extra_temp_effects.insert(id, (r, w));
                        }
                    }
                }
                match library_private_callers_from_iff(bytes, !is_semi) {
                    Ok(audit) => opts.library_private_callers.merge(&audit),
                    Err(_) => opts.library_private_callers.incomplete = true,
                }
            }
            for &id in &ambiguous_ids {
                opts.extra_temp_effects.remove(&id);
            }
        }
    }
    let (a, b) = (read(&path_a)?, read(&path_b)?);
    for (bytes, path) in [(&a, &path_a), (&b, &path_b)] {
        if labels.is_empty() {
            break;
        }
        let iff = Iff::parse(bytes.clone()).map_err(|e| format!("{}: {e}", path.display()))?;
        // The same ID and label can belong to another object's tree: the files must
        // define the source's object.
        let guids: Vec<u32> = iff
            .chunks
            .iter()
            .filter(|c| &c.tag == b"OBJD" && c.flags & sims_formats::iff::DELETED == 0)
            .filter_map(|c| {
                let d = iff.data(c);
                let word = |w: usize| {
                    d.get(2 * w..2 * w + 2)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]))
                };
                Some(u32::from(word(14)?) | (u32::from(word(15)?) << 16))
            })
            .collect();
        for (_, _, guid, from) in &labels {
            if !guids.contains(guid) {
                return Err(sanitize_single_line(&format!(
                    "--v2-enum-domains {from}: the source's object (GUID 0x{guid:08X}) is not in {}",
                    sanitize_path_display(path)
                ))
                .into());
            }
        }
        for (tree, label, _, from) in &labels {
            let found: Vec<&str> = iff
                .chunks
                .iter()
                .filter(|c| {
                    &c.tag == b"BHAV" && c.id == *tree && c.flags & sims_formats::iff::DELETED == 0
                })
                .map(|c| c.label.as_str())
                .collect();
            if found != [label.as_str()] {
                return Err(sanitize_single_line(&format!(
                    "--v2-enum-domains {from}: tree \"{label}\" lowers to BHAV #{tree}, but {} has {}",
                    sanitize_path_display(path),
                    match found.as_slice() {
                        [] => "no such BHAV".to_owned(),
                        [other] => format!("BHAV #{tree} labeled \"{other}\""),
                        _ => format!("{} BHAVs #{tree}", found.len()),
                    }
                ))
                .into());
            }
        }
    }
    let report = check_iff_equivalent(&a, &b, &opts).map_err(|e| e.to_string())?;

    let mut counts = [0usize; 4];
    for line in &report.assumptions {
        out.writeln_str(&sanitize_single_line(&format!("ASSUME: {line}")))?;
    }
    for problem in &report.file_problems {
        out.writeln_str(&format!("FILE: {problem}"))?;
    }
    for r in &report.resources {
        let (slot, line) = match &r.verdict {
            ResourceVerdict::Identical => (0, None),
            ResourceVerdict::Equivalent { how } => (1, Some(format!("equivalent ({how})"))),
            ResourceVerdict::Different { why } => (2, Some(format!("DIFFERENT: {why}"))),
            ResourceVerdict::Inconclusive { why } => (3, Some(format!("INCONCLUSIVE: {why}"))),
        };
        counts[slot] += 1;
        let line = match line {
            Some(line) => Some(line),
            None if show_all || !r.notes.is_empty() => Some("identical".to_owned()),
            None => None,
        };
        if let Some(line) = line {
            let notes = if r.notes.is_empty() {
                String::new()
            } else {
                format!(" [notes: {}]", r.notes.join("; "))
            };
            out.writeln_str(&sanitize_single_line(&format!(
                "{}: {line}{notes}",
                r.name()
            )))?;
        }
    }
    let verdict = report.verdict();
    let word = match verdict {
        IffVerdict::Equivalent => "EQUIVALENT",
        IffVerdict::Different => "DIFFERENT",
        IffVerdict::Inconclusive => "INCONCLUSIVE",
    };
    out.writeln_str(&format!(
        "{word}: {} resources ({} identical, {} equivalent, {} different, {} inconclusive){}",
        report.resources.len(),
        counts[0],
        counts[1],
        counts[2],
        counts[3],
        if verdict == IffVerdict::Equivalent {
            BUDGET_ASSUMPTION
        } else {
            ""
        }
    ))?;
    if let Some(trees) = &report.equivalent_modulo {
        let ids: Vec<String> = trees.iter().map(u16::to_string).collect();
        out.writeln_str(&format!(
            "EQUIVALENT modulo unproven {{{}}}: every other resource is proven if these trees \
             behave the same (assume it with --assume-equiv {})",
            ids.iter()
                .map(|id| format!("#{id}"))
                .collect::<Vec<_>>()
                .join(", "),
            ids.join(",")
        ))?;
    }
    out.flush()?;
    match verdict.exit_code() {
        0 => Ok(()),
        code => Err(CliError::Exit(code as u8)),
    }
}
