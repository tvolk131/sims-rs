//! Batch `lift --v2` specs, caches and runtime, manifest parsing and output targets.

use super::*;

/// Maximum bytes read when loading a `--batch` TSV manifest from stdin.
pub(super) const MAX_BATCH_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;

pub(super) struct PreloadedOverride {
    iff: Iff,
    label: String,
    arities: BTreeMap<u16, usize>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct LibInfoCacheKey {
    global_source: Option<(u8, String)>,
    semi_source: Option<(u8, String)>,
    behavioral: bool,
}

fn arity_source_key(src: &AritySource) -> (u8, String) {
    match src {
        AritySource::ThisFile => (0, String::new()),
        AritySource::ThisFileBecause(s) => (1, s.clone()),
        AritySource::Catalog(s) => (2, s.clone()),
        AritySource::Explicit(s) => (3, s.clone()),
        AritySource::Missing(s) => (4, s.clone()),
    }
}

impl<'a> BatchLiftRuntime<'a> {
    pub(super) fn new(
        arity_opts: &'a ArityOptions,
        behavioral: bool,
        out_root: Option<(PathBuf, FileIdentity)>,
    ) -> Result<Self, CliError> {
        let globals_override = if let Some(spec) = &arity_opts.globals {
            let (iff, label) = read_override_iff(spec, Some("Global.iff"), "--globals")?;
            let arities = bhav_arities_in_range(&iff, GLOBAL_TREES);
            Some(PreloadedOverride {
                iff,
                label,
                arities,
            })
        } else {
            None
        };
        let semi_override = if let Some(spec) = &arity_opts.semi_global {
            let (iff, label) = read_override_iff(spec, None, "--semiglobal")?;
            let arities = bhav_arities_in_range(&iff, SEMI_GLOBAL_TREES);
            Some(PreloadedOverride {
                iff,
                label,
                arities,
            })
        } else {
            None
        };
        #[cfg(feature = "install-catalog")]
        let explicit_catalog = if !arity_opts.no_catalog
            && let Some(root) = arity_opts.install.as_deref()
        {
            Some(
                sims_antics::arity_catalog::InstallArityCatalog::load(root)
                    .map(|cat| Arc::new(Mutex::new(cat))),
            )
        } else {
            None
        };
        Ok(Self {
            arity_opts,
            behavioral,
            overlay: false,
            out_root,
            globals_override,
            semi_override,
            #[cfg(feature = "install-catalog")]
            explicit_catalog,
            #[cfg(feature = "install-catalog")]
            auto_catalogs: Mutex::new(BTreeMap::new()),
            far_dirs: Mutex::new(BTreeMap::new()),
            lib_info_cache: Mutex::new(BTreeMap::new()),
        })
    }

    pub(super) fn far_directory(
        &self,
        path: &Path,
        file: &mut std::fs::File,
        file_len: u64,
        header: &[u8],
        identity: &Result<FileIdentity, String>,
    ) -> Result<Arc<CachedFarDir>, CliError> {
        let (manifest_off, dir_buf) = read_far_directory_raw(file, file_len, header, path)?;
        let header_16: [u8; 16] = header[..16]
            .try_into()
            .expect("read_far_directory_raw checked header.len() >= 16");
        if let Ok(id) = identity {
            let guard = self.far_dirs.lock().expect("far_dirs mutex poisoned");
            if let Some(cached) = guard.get(path)
                && cached.identity.as_ref().ok() == Some(id)
                && cached.file_len == file_len
                && cached.header == header_16
                && cached.manifest_off == manifest_off
                && cached.dir_bytes == dir_buf
            {
                return Ok(Arc::clone(cached));
            }
        }
        let safe_path = sanitize_path_display(path);
        let entries = far::directory(&dir_buf, file_len)
            .map_err(|e| format!("failed to parse FAR directory in {safe_path}: {e}"))?;
        let cached = Arc::new(CachedFarDir {
            identity: identity.clone(),
            file_len,
            header: header_16,
            manifest_off,
            dir_bytes: dir_buf,
            entries,
        });
        let mut guard = self.far_dirs.lock().expect("far_dirs mutex poisoned");
        guard.insert(path.to_path_buf(), Arc::clone(&cached));
        Ok(cached)
    }

    fn resolve_arities(
        &self,
        iff: &Iff,
        input_path: &Path,
        input_identity: Result<&FileIdentity, &str>,
        member: Option<(&str, u64)>,
    ) -> FileArities {
        let mut resolved = if self.arity_opts.no_catalog {
            FileArities::private_only(iff, "--no-catalog")
        } else {
            self.catalog_arities(input_path, input_identity, member)
        };
        if let Some(ov) = &self.globals_override {
            resolved.set_global(&ov.arities, &AritySource::Explicit(ov.label.clone()));
        }
        if let Some(ov) = &self.semi_override {
            resolved.set_semi_global(&ov.arities, &AritySource::Explicit(ov.label.clone()));
        }
        resolved
    }

    #[cfg(feature = "install-catalog")]
    fn catalog_arities(
        &self,
        input_path: &Path,
        input_identity: Result<&FileIdentity, &str>,
        member: Option<(&str, u64)>,
    ) -> FileArities {
        use sims_antics::arity_catalog::InstallArityCatalog;
        let resolve_with = |cat: &Result<Arc<Mutex<InstallArityCatalog>>, String>| match cat {
            Ok(arc) => match input_identity {
                Ok(identity) => {
                    let mut guard = arc.lock().expect("catalog mutex poisoned");
                    let resource = guard.resource_for(input_path, identity, member);
                    guard.resolve(resource)
                }
                Err(why) => FileArities::no_role(&format!(
                    "could not identify the opened file: {}",
                    sanitize_single_line(why)
                )),
            },
            Err(err) => FileArities::no_role(&format!(
                "install catalog failed to load: {}",
                sanitize_single_line(err)
            )),
        };
        if let Some(cat) = &self.explicit_catalog {
            return resolve_with(cat);
        }
        let Some(root) = InstallArityCatalog::find_install_root(input_path) else {
            return FileArities::no_role("no Sims install found above the input");
        };
        let cat = {
            let mut map = self
                .auto_catalogs
                .lock()
                .expect("auto_catalogs mutex poisoned");
            map.entry(root.clone())
                .or_insert_with(|| {
                    InstallArityCatalog::load(&root).map(|c| Arc::new(Mutex::new(c)))
                })
                .clone()
        };
        resolve_with(&cat)
    }

    /// The input's private trees that code elsewhere in the `--install` install runs
    /// (`None` without `--install`, or for a file that is not one of its object files).
    #[cfg(feature = "install-catalog")]
    fn external_trees(
        &self,
        input_path: &Path,
        input_identity: Result<&FileIdentity, &str>,
        member: Option<(&str, u64)>,
    ) -> Option<BTreeSet<u16>> {
        let Some(Ok(cat)) = &self.explicit_catalog else {
            return None;
        };
        let identity = input_identity.ok()?;
        let mut guard = cat.lock().expect("catalog mutex poisoned");
        let resource = guard.resource_for(input_path, identity, member);
        guard.external_trees(&resource)
    }

    #[cfg(not(feature = "install-catalog"))]
    fn external_trees(
        &self,
        _input_path: &Path,
        _input_identity: Result<&FileIdentity, &str>,
        _member: Option<(&str, u64)>,
    ) -> Option<BTreeSet<u16>> {
        None
    }

    #[cfg(not(feature = "install-catalog"))]
    fn catalog_arities(
        &self,
        _input_path: &Path,
        _input_identity: Result<&FileIdentity, &str>,
        _member: Option<(&str, u64)>,
    ) -> FileArities {
        FileArities::no_role("built without the install-catalog feature")
    }

    fn library_info(
        &self,
        resolved: Option<&FileArities>,
        library_arities: &BTreeMap<u16, usize>,
    ) -> Arc<LiftV2LibraryInfo> {
        let key = LibInfoCacheKey {
            global_source: resolved.map(|r| arity_source_key(&r.for_tree(4096).global.source)),
            semi_source: resolved.map(|r| arity_source_key(&r.for_tree(4096).semi_global.source)),
            behavioral: self.behavioral,
        };
        {
            let guard = self
                .lib_info_cache
                .lock()
                .expect("lib_info_cache mutex poisoned");
            if let Some(hit) = guard.get(&key) {
                return Arc::clone(hit);
            }
        }
        let info = {
            #[cfg(feature = "install-catalog")]
            {
                if let Some(Ok(cat_arc)) = &self.explicit_catalog {
                    let cat_guard = cat_arc.lock().expect("catalog mutex poisoned");
                    lift_v2_library_info(
                        self.arity_opts,
                        resolved,
                        library_arities,
                        Some(&cat_guard.index),
                        self.globals_override.as_ref().map(|o| &o.iff),
                        self.semi_override.as_ref().map(|o| &o.iff),
                        self.behavioral,
                    )
                } else {
                    lift_v2_library_info(
                        self.arity_opts,
                        resolved,
                        library_arities,
                        None,
                        self.globals_override.as_ref().map(|o| &o.iff),
                        self.semi_override.as_ref().map(|o| &o.iff),
                        self.behavioral,
                    )
                }
            }
            #[cfg(not(feature = "install-catalog"))]
            {
                lift_v2_library_info(
                    self.arity_opts,
                    resolved,
                    library_arities,
                    self.globals_override.as_ref().map(|o| &o.iff),
                    self.semi_override.as_ref().map(|o| &o.iff),
                    self.behavioral,
                )
            }
        };
        let arc = Arc::new(info);
        let mut guard = self
            .lib_info_cache
            .lock()
            .expect("lib_info_cache mutex poisoned");
        Arc::clone(guard.entry(key).or_insert_with(|| Arc::clone(&arc)))
    }

    pub(super) fn lift_one(&self, item: &PreparedBatchItem) -> BatchItemOutcome {
        let safe_input_path = sanitize_path_display(&item.src);
        let (mut file, file_len, header) = match read_regular_file_prefix(&item.src) {
            Ok(v) => v,
            Err(e) => return BatchItemOutcome::Error(safe_input_path, e),
        };
        let input_identity = FileIdentity::of_open(&file, &item.src).map_err(|e| e.to_string());
        let has_far_ext = item
            .src
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("far"));
        let has_far_magic = header.len() >= 8 && &header[..8] == b"FAR!byAZ";
        let is_far = has_far_ext || has_far_magic;

        let (iff_bytes, source_label, far_member) = if is_far {
            let Some(query) = item.entry.as_deref() else {
                return BatchItemOutcome::Error(
                    safe_input_path.clone(),
                    format!("{safe_input_path} is a FAR archive; provide an entry column"),
                );
            };
            let dir = match self.far_directory(
                &item.src,
                &mut file,
                file_len,
                &header,
                &input_identity,
            ) {
                Ok(d) => d,
                Err(CliError::Message(e)) => return BatchItemOutcome::Error(safe_input_path, e),
                Err(_) => {
                    return BatchItemOutcome::Error(
                        safe_input_path,
                        "failed reading FAR directory".to_owned(),
                    );
                }
            };
            let entry = match resolve_far_entry(&dir.entries, query, &item.src) {
                Ok(e) => e,
                Err(e) => return BatchItemOutcome::Error(safe_input_path, e),
            };
            let member_bytes = match read_far_member(&mut file, entry, dir.manifest_off, &item.src)
            {
                Ok(b) => b,
                Err(CliError::Message(e)) => {
                    return BatchItemOutcome::Error(safe_input_path, e);
                }
                Err(_) => {
                    return BatchItemOutcome::Error(
                        safe_input_path,
                        "failed reading FAR member".to_owned(),
                    );
                }
            };
            let label = format!("{safe_input_path}!{}", sanitize_single_line(&entry.name));
            let member = (entry.name.clone(), u64::from(entry.offset));
            (member_bytes, label, Some(member))
        } else {
            if item.entry.is_some() {
                return BatchItemOutcome::Error(
                    safe_input_path.clone(),
                    format!("entry name specified for non-FAR file {safe_input_path}"),
                );
            }
            let bytes = match read_bounded_iff_file(&item.src, &mut file, file_len, header) {
                Ok(b) => b,
                Err(e) => return BatchItemOutcome::Error(safe_input_path, e),
            };
            (bytes, safe_input_path, None)
        };

        let iff = match Iff::parse(iff_bytes) {
            Ok(i) => i,
            Err(e) => {
                return BatchItemOutcome::Error(
                    source_label.clone(),
                    format!("failed to parse IFF {source_label}: {e}"),
                );
            }
        };
        let KeptBhavs {
            chunks: bhav_chunks,
            ..
        } = vm_kept_bhavs(&iff);
        let has_overrides = self.globals_override.is_some() || self.semi_override.is_some();
        let resolved = if bhav_chunks.is_empty() && !has_overrides {
            None
        } else {
            Some(
                self.resolve_arities(
                    &iff,
                    &item.src,
                    input_identity.as_ref().map_err(String::as_str),
                    far_member
                        .as_ref()
                        .map(|(name, offset)| (name.as_str(), *offset)),
                ),
            )
        };
        let external_trees = self.external_trees(
            &item.src,
            input_identity.as_ref().map_err(String::as_str),
            far_member
                .as_ref()
                .map(|(name, offset)| (name.as_str(), *offset)),
        );
        // Drop the file handle before decompiling (inode identity check is already complete).
        drop(file);

        let library_arities: BTreeMap<u16, usize> = resolved
            .as_ref()
            .map(|r| {
                r.for_tree(4096)
                    .arities
                    .iter()
                    .filter(|&(id, _)| !(4096..=8191).contains(id))
                    .map(|(&id, &n)| (id, n))
                    .collect()
            })
            .unwrap_or_default();
        let lib_info = self.library_info(resolved.as_ref(), &library_arities);
        let options = DecompileV2Options {
            library_arities,
            library_names: lib_info.names.clone(),
            library_temp_effects: lib_info.temp_effects.clone(),
            library_contexts: lib_info.contexts.clone(),
            library_argless: lib_info.argless.clone(),
            library_private_callers: lib_info.private_callers.clone(),
            behavioral: self.behavioral,
            overlay: self.overlay,
            external_trees,
            ..DecompileV2Options::default()
        };
        let mut report = match decompile_iff_to_v2_report(&iff, &options) {
            Ok(r) => r,
            Err(e) => {
                return BatchItemOutcome::Error(
                    source_label.clone(),
                    format!("failed to decompile {source_label}: {e}"),
                );
            }
        };
        let expected_root = self
            .out_root
            .as_ref()
            .map(|(canon, id)| (canon.as_path(), id));
        if let Err(e) = write_contained_file_verified(
            &item.parent_canon,
            expected_root,
            Some(&item.parent_id),
            &item.file_name,
            report.source.as_bytes(),
        ) {
            return BatchItemOutcome::Error(source_label, e);
        }
        // Release the written `.antics` text immediately so batch RSS stays bounded.
        report.source = String::new();
        BatchItemOutcome::Ok {
            source_label,
            report,
        }
    }
}

pub(super) enum BatchItemOutcome {
    Ok {
        source_label: String,
        report: sims_antics::v2::DecompileV2Report,
    },
    Error(String, String),
}

pub(super) fn parse_batch_manifest(text: &str) -> Result<Vec<BatchSpec>, CliError> {
    let mut specs = Vec::new();
    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        let (src, entry, out_raw) = match cols.as_slice() {
            [src, out] => (*src, None, *out),
            [src, entry, out] => {
                let entry = if entry.is_empty() {
                    None
                } else {
                    Some((*entry).to_owned())
                };
                (*src, entry, *out)
            }
            _ => {
                return Err(format!(
                    "batch manifest line {line_no}: expected 2 or 3 tab-separated columns (<src>\\t<out> or <src>\\t<entry>\\t<out>), found {}",
                    cols.len()
                )
                .into());
            }
        };
        if src.is_empty() {
            return Err(format!("batch manifest line {line_no}: empty source path").into());
        }
        if out_raw.is_empty() {
            return Err(format!("batch manifest line {line_no}: empty output path").into());
        }
        specs.push(BatchSpec {
            src: PathBuf::from(src),
            entry,
            out_raw: PathBuf::from(out_raw),
        });
    }
    Ok(specs)
}

pub(super) fn resolve_batch_output_target(
    out_raw: &Path,
    out_root_canon: Option<&Path>,
    dir_cache: &mut BTreeMap<PathBuf, PathBuf>,
) -> Result<(PathBuf, String), CliError> {
    if let Some(root) = out_root_canon {
        if out_raw.is_absolute() {
            return Err(format!(
                "batch output path '{}' must be relative when --out-dir is set",
                sanitize_path_display(out_raw)
            )
            .into());
        }
        let mut parts: Vec<OsString> = Vec::new();
        for comp in out_raw.components() {
            match comp {
                Component::Normal(p) => parts.push(p.to_os_string()),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(format!(
                        "batch output path '{}' cannot escape --out-dir",
                        sanitize_path_display(out_raw)
                    )
                    .into());
                }
            }
        }
        let Some(file_os) = parts.pop() else {
            return Err(format!(
                "batch output path '{}' must name a file",
                sanitize_path_display(out_raw)
            )
            .into());
        };
        let file_name = os_arg_to_str(&file_os, "batch output filename")?.to_owned();
        let mut parent_path = root.to_path_buf();
        for p in parts {
            parent_path.push(p);
        }
        let parent_canon = if let Some(cached) = dir_cache.get(&parent_path) {
            cached.clone()
        } else {
            let canon = ensure_real_dir(&parent_path, Some(root))?;
            dir_cache.insert(parent_path, canon.clone());
            canon
        };
        Ok((parent_canon, file_name))
    } else {
        let mut comps: Vec<Component<'_>> = out_raw.components().collect();
        let Some(Component::Normal(file_os)) = comps.pop() else {
            return Err(format!(
                "batch output path '{}' must name a file",
                sanitize_path_display(out_raw)
            )
            .into());
        };
        let file_name = os_arg_to_str(file_os, "batch output filename")?.to_owned();
        let parent_path = match out_raw.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let parent_canon = if let Some(cached) = dir_cache.get(&parent_path) {
            cached.clone()
        } else {
            let canon = ensure_real_dir(&parent_path, None)?;
            dir_cache.insert(parent_path, canon.clone());
            canon
        };
        Ok((parent_canon, file_name))
    }
}

pub(super) fn override_spec_path(spec: &str) -> &Path {
    if Path::new(spec).is_file() {
        Path::new(spec)
    } else {
        let lower = spec.to_ascii_lowercase();
        lower
            .match_indices(".far!")
            .map(|(at, _)| at)
            .find(|&at| Path::new(&spec[..at + 4]).is_file())
            .map_or(Path::new(spec), |at| Path::new(&spec[..at + 4]))
    }
}

/// Records an input file path's `(parent_dir_id, lowercase_filename)` key and its existing
/// [`FileIdentity`] so preflight can refuse any batch output that would overwrite an input.
pub(super) fn record_protected_input(
    path: &Path,
    keys: &mut BTreeSet<(FileIdentity, String)>,
    identities: &mut BTreeSet<FileIdentity>,
) {
    if let Ok(id) = FileIdentity::of_path(path) {
        identities.insert(id);
    }
    let resolved = std::fs::canonicalize(path).ok().or_else(|| {
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().ok()?.join(path)
        };
        let parent = abs.parent()?;
        let name = abs.file_name()?;
        Some(std::fs::canonicalize(parent).ok()?.join(name))
    });
    if let Some(full) = resolved
        && let (Some(parent), Some(name)) = (full.parent(), full.file_name())
        && let Ok(parent_id) = FileIdentity::of_path(parent)
    {
        keys.insert((parent_id, name.to_string_lossy().to_lowercase()));
    }
}
