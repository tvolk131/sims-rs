//! Structured-lift failure reasons and the call arities a lift resolves from overrides and the install catalog.

use super::*;

pub(super) fn lift_reason(outcome: &StructuredLiftOutcome) -> Option<String> {
    match outcome {
        StructuredLiftOutcome::Lifted(_) => None,
        StructuredLiftOutcome::UnsupportedOpcode(op) => {
            Some(format!("unsupported opcode {op:#06x}"))
        }
        StructuredLiftOutcome::UnsupportedHeaderOrTarget => {
            Some("unsupported header or target".to_owned())
        }
        StructuredLiftOutcome::Unstructured => Some("unstructured CFG".to_owned()),
    }
}

/// The fallback reason for `outcome`, naming the node, callee, or target that made the
/// header/target check refuse the tree and, for an unknown-arity callee, which arity
/// source was missing.
pub(super) fn detailed_lift_reason(
    outcome: &StructuredLiftOutcome,
    bhav: &BhavChunk,
    resolved: &ResolvedArities,
) -> String {
    let base = lift_reason(outcome).unwrap_or_else(|| "unknown".to_owned());
    if !matches!(outcome, StructuredLiftOutcome::UnsupportedHeaderOrTarget) {
        return base;
    }
    let Err(reason) = structured_lift_header_check(bhav, Some(&resolved.arities)) else {
        return base;
    };
    let mut out = format!("{base}: {reason}");
    if let UnsupportedHeaderReason::UnknownArityCallee { callee, .. } = reason
        && let Some(part) = resolved.part_for(callee)
    {
        let scope = callee_scope_name(callee);
        let hint = match &part.source {
            AritySource::Missing(why) => {
                let flag = if GLOBAL_TREES.contains(&callee) {
                    "; pass --globals <Global.iff>"
                } else if SEMI_GLOBAL_TREES.contains(&callee) {
                    "; pass --semiglobal <semiglobal.iff>"
                } else {
                    "; pass --no-catalog to use this file's own private trees"
                };
                format!("; {scope} arities not loaded ({why}){flag}")
            }
            AritySource::ThisFile | AritySource::ThisFileBecause(_) => format!(
                "; no usable arity for tree {callee} in this file (absent, or duplicate chunks disagree)"
            ),
            AritySource::Catalog(location) | AritySource::Explicit(location) => format!(
                "; no usable arity for tree {callee} in {location} (absent, or duplicate chunks disagree)"
            ),
        };
        out.push_str(&sanitize_single_line(&hint));
    }
    out
}

/// A compact fallback reason for the `--list` status column.
pub(super) fn short_lift_reason(
    outcome: &StructuredLiftOutcome,
    bhav: &BhavChunk,
    resolved: &ResolvedArities,
) -> String {
    if matches!(outcome, StructuredLiftOutcome::UnsupportedHeaderOrTarget)
        && let Err(reason) = structured_lift_header_check(bhav, Some(&resolved.arities))
    {
        return match reason {
            UnsupportedHeaderReason::Format(format) => format!("format {format:#06x}"),
            UnsupportedHeaderReason::TooManyInstructions(n) => format!("{n} instructions"),
            UnsupportedHeaderReason::IndexedEntry => "kind 4 indexed entry".to_owned(),
            UnsupportedHeaderReason::TargetOutOfBounds { node, target } => {
                format!("node {node} target {target} out of bounds")
            }
            UnsupportedHeaderReason::ExtendedArityCallee { callee, arity, .. } => format!(
                "calls {} {callee} with {arity} args",
                callee_scope_name(callee)
            ),
            UnsupportedHeaderReason::UnknownArityCallee { callee, .. } => format!(
                "calls {} {callee}, arity unknown",
                callee_scope_name(callee)
            ),
        };
    }
    lift_reason(outcome).unwrap_or_else(|| "unknown".to_owned())
}

/// Merges callee arities for the lifted IFF. With `--no-catalog`: private trees from the
/// IFF itself. Otherwise from the enclosing install's catalog, but only when the file is
/// positively identified as one of its entries; with no inferred role every range is
/// unknown. Explicit `--globals` / `--semiglobal` overrides apply last.
pub(super) fn resolve_lift_arities(
    iff: &Iff,
    input_path: &Path,
    input_identity: Result<&FileIdentity, &str>,
    member: Option<(&str, u64)>,
    opts: &ArityOptions,
    #[cfg(feature = "install-catalog")] cached_catalog: &mut Option<
        sims_antics::arity_catalog::InstallArityCatalog,
    >,
) -> Result<FileArities, CliError> {
    let mut resolved = if opts.no_catalog {
        FileArities::private_only(iff, "--no-catalog")
    } else {
        #[cfg(feature = "install-catalog")]
        {
            catalog_arities(
                input_path,
                input_identity,
                member,
                opts.install.as_deref(),
                cached_catalog,
            )
        }
        #[cfg(not(feature = "install-catalog"))]
        {
            catalog_arities(input_path, input_identity, member, opts.install.as_deref())
        }
    };
    if let Some(spec) = &opts.globals {
        let (globals_iff, label) = read_override_iff(spec, Some("Global.iff"), "--globals")?;
        resolved.set_global(
            &bhav_arities_in_range(&globals_iff, GLOBAL_TREES),
            &AritySource::Explicit(label),
        );
    }
    if let Some(spec) = &opts.semi_global {
        let (semi_iff, label) = read_override_iff(spec, None, "--semiglobal")?;
        resolved.set_semi_global(
            &bhav_arities_in_range(&semi_iff, SEMI_GLOBAL_TREES),
            &AritySource::Explicit(label),
        );
    }
    Ok(resolved)
}

/// Arities from the enclosing install's catalog, for a positively identified file only.
#[cfg(feature = "install-catalog")]
fn catalog_arities(
    input_path: &Path,
    input_identity: Result<&FileIdentity, &str>,
    member: Option<(&str, u64)>,
    install: Option<&Path>,
    cached_catalog: &mut Option<sims_antics::arity_catalog::InstallArityCatalog>,
) -> FileArities {
    use sims_antics::arity_catalog::InstallArityCatalog;
    let root = match install {
        Some(dir) => Some(dir.to_path_buf()),
        None => InstallArityCatalog::find_install_root(input_path),
    };
    match root {
        Some(root) => match InstallArityCatalog::load(&root) {
            Ok(mut catalog) => {
                let resolved = match input_identity {
                    Ok(identity) => {
                        let resource = catalog.resource_for(input_path, identity, member);
                        catalog.resolve(resource)
                    }
                    Err(why) => FileArities::no_role(&format!(
                        "could not identify the opened file: {}",
                        sanitize_single_line(why)
                    )),
                };
                *cached_catalog = Some(catalog);
                resolved
            }
            Err(err) => FileArities::no_role(&format!(
                "install catalog failed to load: {}",
                sanitize_single_line(&err)
            )),
        },
        None => FileArities::no_role("no Sims install found above the input"),
    }
}

/// Without the `install-catalog` feature there is no install catalog: no inferred role.
#[cfg(not(feature = "install-catalog"))]
fn catalog_arities(
    _input_path: &Path,
    _input_identity: Result<&FileIdentity, &str>,
    _member: Option<(&str, u64)>,
    _install: Option<&Path>,
) -> FileArities {
    FileArities::no_role("built without the install-catalog feature")
}

/// Reads an IFF named by an arity override: a `.iff` file, or a FAR archive member given
/// as `<archive.far>!<member.iff>` (`default_member` when the archive has no `!member`).
pub(super) fn read_override_iff(
    spec: &str,
    default_member: Option<&str>,
    flag: &str,
) -> Result<(Iff, String), CliError> {
    let with_flag = |e: CliError| match e {
        CliError::Message(msg) => CliError::Message(format!("{flag}: {msg}")),
        other => other,
    };
    // An existing file named by the whole spec wins. Otherwise `<archive>.far!<member>`
    // splits at the first `.far!` (ASCII case-insensitive) whose prefix is an existing
    // file, so both directory names and member names may contain `!`.
    let (path, member) = if Path::new(spec).is_file() {
        (Path::new(spec), None)
    } else {
        let lower = spec.to_ascii_lowercase();
        lower
            .match_indices(".far!")
            .map(|(at, _)| at)
            .find(|&at| Path::new(&spec[..at + 4]).is_file())
            .map_or((Path::new(spec), None), |at| {
                (Path::new(&spec[..at + 4]), Some(&spec[at + 5..]))
            })
    };
    if member == Some("") {
        return Err(format!(
            "{flag}: empty member name after '!' in '{}'",
            sanitize_single_line(spec)
        )
        .into());
    }
    let safe_path = sanitize_path_display(path);
    let (mut file, file_len, header) =
        read_regular_file_prefix(path).map_err(|e| format!("{flag}: {e}"))?;
    let is_far = header.len() >= 8 && &header[..8] == b"FAR!byAZ";
    let (bytes, label) = if is_far {
        let query = member.or(default_member).ok_or_else(|| {
            format!(
                "{flag}: {safe_path} is a FAR archive; name a member as <archive.far>!<member.iff>"
            )
        })?;
        let (manifest_off, entries) =
            read_far_directory(&mut file, file_len, &header, path).map_err(with_flag)?;
        let entry =
            resolve_far_entry_exact(&entries, query, path).map_err(|e| format!("{flag}: {e}"))?;
        let bytes = read_far_member(&mut file, entry, manifest_off, path).map_err(with_flag)?;
        let label = format!("{safe_path}!{}", sanitize_single_line(&entry.name));
        (bytes, label)
    } else {
        if member.is_some() {
            return Err(format!("{flag}: {safe_path} is not a FAR archive").into());
        }
        (
            read_bounded_iff_file(path, &mut file, file_len, header)
                .map_err(|e| format!("{flag}: {e}"))?,
            safe_path,
        )
    };
    let iff = Iff::parse(bytes).map_err(|e| format!("{flag}: failed to parse IFF {label}: {e}"))?;
    Ok((iff, label))
}
