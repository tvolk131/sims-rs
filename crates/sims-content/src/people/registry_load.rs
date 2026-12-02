//! Loading the avatar registry: the skeleton, suit and mesh catalogs of
//! the install and its download folders.

use super::*;

impl AvatarRegistry {
    /// Builds the startup avatar registry for `install`.
    pub fn load(install: &Install) -> Result<Self> {
        Self::load_with_pool(install, &ArchivePool::new())
    }

    /// Builds the startup avatar registry using `pool` for archive reads and
    /// parallelizing `.cmx`/`.bcf` catalog decoding while applying every
    /// registration and diagnostic in exact startup precedence order.
    pub fn load_with_pool(install: &Install, pool: &ArchivePool) -> Result<Self> {
        let paths = mount_avatar_paths(install, false, pool)?;
        let mut skeletons: BTreeMap<String, (usize, SkeletonEntry)> = BTreeMap::new();
        let mut first_skeleton_error: Option<(usize, String)> = None;
        let mut suits = BTreeSet::new();
        let mut eager_suit_catalogs: BTreeMap<String, String> = BTreeMap::new();
        let mut suit_table = SuitTable::default();
        let mut head_bindings: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut suit_errors = BTreeMap::new();
        let mut diagnostics = paths.provider_diagnostics.clone();
        let mut step = 0usize;

        let register_eager_suit =
            |name: String,
             location: &str,
             meshes: Vec<String>,
             suits: &mut BTreeSet<String>,
             eager_suit_catalogs: &mut BTreeMap<String, String>,
             suit_table: &mut SuitTable,
             head_bindings: &mut BTreeMap<String, Vec<String>>| {
                if suits.insert(name.clone()) {
                    eager_suit_catalogs
                        .insert(name.clone(), crate::canonical_catalog_location(location));
                    let key = encode_name(&name).unwrap_or_else(|| name.as_bytes().to_vec());
                    if !suit_table.contains(&key) {
                        suit_table.insert_name(key);
                    }
                    if !meshes.is_empty() {
                        head_bindings.insert(name, meshes);
                    }
                }
            };

        // 0x59f844: all eager `.cmx` catalogs first, then all eager `.bcf`.
        let cmx_sources = resources_with_dir(&paths.files, &paths.appearance, b".cmx")?;
        enum CmxStatus {
            Ok,
            ReadError(String),
            DecodeError {
                blocks_skeletons: bool,
                error: String,
            },
        }
        type CmxResult = (String, Vec<(String, Vec<String>)>, CmxStatus);
        let parse_cmx = |source: &Resource| -> CmxResult {
            let location = source.location(&install.root);
            let bytes = match source.read_with(pool) {
                Ok(bytes) => bytes,
                Err(error) => {
                    return (
                        location,
                        Vec::new(),
                        CmxStatus::ReadError(error.to_string()),
                    );
                }
            };
            let (local_appearances, status) = parse_cmx_catalog(&bytes);
            let status = match status {
                Ok(()) => CmxStatus::Ok,
                Err((blocks_skeletons, error)) => CmxStatus::DecodeError {
                    blocks_skeletons,
                    error: error.to_string(),
                },
            };
            (location, local_appearances, status)
        };
        let cmx_workers = worker_count(cmx_sources.len());
        let cmx_decoded: Vec<CmxResult> = if cmx_workers <= 1 {
            cmx_sources.iter().map(|(_, _, s)| parse_cmx(s)).collect()
        } else {
            let chunk_size = cmx_sources.len().div_ceil(cmx_workers);
            std::thread::scope(|scope| {
                let handles: Vec<_> = cmx_sources
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || {
                            chunk
                                .iter()
                                .map(|(_, _, s)| parse_cmx(s))
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                let mut out = Vec::with_capacity(cmx_sources.len());
                for handle in handles {
                    out.extend(handle.join().expect("cmx worker panicked"));
                }
                out
            })
        };
        for (location, local_appearances, status) in cmx_decoded {
            for (name, meshes) in local_appearances {
                register_eager_suit(
                    name,
                    &location,
                    meshes,
                    &mut suits,
                    &mut eager_suit_catalogs,
                    &mut suit_table,
                    &mut head_bindings,
                );
            }
            match status {
                CmxStatus::Ok => {}
                CmxStatus::ReadError(error) => {
                    // Unreadable eager CMX (e.g. FIFO or oversized custom file)
                    // is skipped with diagnostics without blocking later valid
                    // BCF skeletons.
                    diagnostics.insert(location.clone(), error.clone());
                    suit_errors.insert(location, error);
                }
                CmxStatus::DecodeError {
                    blocks_skeletons,
                    error,
                } => {
                    suit_errors.insert(location.clone(), error.clone());
                    if blocks_skeletons && first_skeleton_error.is_none() {
                        step += 1;
                        first_skeleton_error = Some((
                            step,
                            format!("the skeletons of {location} do not decode ({error})"),
                        ));
                    }
                }
            }
        }

        let bcf_sources = resources_with_dir(&paths.files, &paths.appearance, b".bcf")?;
        type BcfResult = (
            String,
            DecodedSkeletons,
            Option<String>,
            Vec<(String, Vec<String>)>,
            Option<String>,
            Option<String>,
        );
        let parse_bcf = |source: &Resource| -> BcfResult {
            let location = source.location(&install.root);
            // Animation-only `.bcf` files start with 0 skeletons and 0
            // appearances (`[0; 8]`); neither `read_bcf_skeletons` nor
            // `read_bcf_appearances` reads past byte 8 in that case.
            let head = match source.read_head_with(pool, 8) {
                Ok(head) => head,
                Err(error) => {
                    return (
                        location,
                        Vec::new(),
                        None,
                        Vec::new(),
                        None,
                        Some(error.to_string()),
                    );
                }
            };
            if head.len() == 8 && head == [0; 8] {
                return (location, Vec::new(), None, Vec::new(), None, None);
            }
            let bytes = match source.read_with(pool) {
                Ok(bytes) => bytes,
                Err(error) => {
                    return (
                        location,
                        Vec::new(),
                        None,
                        Vec::new(),
                        None,
                        Some(error.to_string()),
                    );
                }
            };
            let mut binary = Binary::new(&bytes);
            let (decoded, skeleton_error) = read_bcf_skeletons(&mut binary);
            let (local_appearances, appearance_error) = if skeleton_error.is_none() {
                read_bcf_appearances_list(&mut binary)
            } else {
                (Vec::new(), None)
            };
            (
                location,
                decoded,
                skeleton_error.map(|e| e.to_string()),
                local_appearances,
                appearance_error.map(|e| e.to_string()),
                None,
            )
        };
        let bcf_workers = worker_count(bcf_sources.len());
        let bcf_decoded: Vec<BcfResult> = if bcf_workers <= 1 {
            bcf_sources.iter().map(|(_, _, s)| parse_bcf(s)).collect()
        } else {
            let chunk_size = bcf_sources.len().div_ceil(bcf_workers);
            std::thread::scope(|scope| {
                let handles: Vec<_> = bcf_sources
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || {
                            chunk
                                .iter()
                                .map(|(_, _, s)| parse_bcf(s))
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                let mut out = Vec::with_capacity(bcf_sources.len());
                for handle in handles {
                    out.extend(handle.join().expect("bcf worker panicked"));
                }
                out
            })
        };
        for (location, decoded, skeleton_error, local_appearances, appearance_error, read_error) in
            bcf_decoded
        {
            if let Some(error) = read_error {
                diagnostics.insert(location.clone(), error.clone());
                suit_errors.insert(location, error);
                continue;
            }
            let all_scales: Vec<Vec<i32>> = decoded
                .iter()
                .map(|(_, scales, _)| scales.clone())
                .collect();
            for (place, (name, _, bones)) in decoded.into_iter().enumerate() {
                step += 1;
                skeletons.entry(name).or_insert_with(|| {
                    (
                        step,
                        SkeletonEntry::Loaded {
                            file: location.clone(),
                            place,
                            scales: all_scales.clone(),
                            bones,
                        },
                    )
                });
            }
            if let Some(error) = skeleton_error {
                suit_errors.insert(location.clone(), error.clone());
                if first_skeleton_error.is_none() {
                    step += 1;
                    first_skeleton_error = Some((
                        step,
                        format!("the skeletons of {location} do not decode ({error})"),
                    ));
                }
                continue;
            }
            for (name, meshes) in local_appearances {
                register_eager_suit(
                    name,
                    &location,
                    meshes,
                    &mut suits,
                    &mut eager_suit_catalogs,
                    &mut suit_table,
                    &mut head_bindings,
                );
            }
            if let Some(error) = appearance_error {
                suit_errors.insert(location, error);
            }
        }

        // Snapshot eager `.cmx`/`.bcf` appearances before scanning `.ndx`
        // files (`0x59f844`): already-loaded eager appearances cannot be
        // overwritten by later `.ndx` catalog loads (`0x59f34c`).
        let eager_suits = suits.clone();

        // 0x584562 → 0x5a0212 → 0x59fc48: `.ndx` catalogs in indexed paths.
        // Keep the first appearance registration (0x59fe53) and export each
        // referenced `.bcf` catalog so runtime lookups (`0x5a044d` → `0x5a38da`
        // → `0x59f35f`) can fill unloaded sibling entries in call order.
        let mut indexed_suit_entries: BTreeMap<String, (String, MountedDir, Vec<u8>)> =
            BTreeMap::new();
        for (directory, _, source) in resources_with_dir(&paths.files, &paths.indexed, b".ndx")? {
            let location = source.location(&install.root);
            let bytes = match source.read_with(pool) {
                Ok(bytes) => bytes,
                Err(error) => {
                    let reason = error.to_string();
                    diagnostics.insert(location.clone(), reason.clone());
                    suit_errors.insert(location, reason);
                    continue;
                }
            };
            let mut reader = IndexReader::new(&bytes);
            while let Some(item) = reader.next() {
                match item {
                    Ok(entry) => match entry.kind {
                        Kind::Skeleton => {
                            let name = decode(&entry.name, 1);
                            let mut catalog_bcf = entry.catalog;
                            catalog_bcf.extend_from_slice(b".bcf");
                            step += 1;
                            skeletons.entry(name).or_insert_with(|| {
                                (
                                    step,
                                    SkeletonEntry::Indexed {
                                        ndx_location: location.clone(),
                                        directory: directory.clone(),
                                        catalog_bcf,
                                    },
                                )
                            });
                        }
                        Kind::Appearance => {
                            if !suit_table.contains(&entry.name) {
                                suit_table.insert_name(entry.name.clone());
                            }
                            let name = decode(&entry.name, 1);
                            if !eager_suits.contains(&name)
                                && !indexed_suit_entries.contains_key(&name)
                            {
                                let mut catalog_bcf = entry.catalog;
                                catalog_bcf.extend_from_slice(b".bcf");
                                indexed_suit_entries.insert(
                                    name,
                                    (location.clone(), directory.clone(), catalog_bcf),
                                );
                            }
                        }
                        Kind::Animation => {}
                    },
                    Err(error) => match reader.failed_kind() {
                        Some(Kind::Skeleton) => {
                            suit_errors.insert(location.clone(), error.to_string());
                            if first_skeleton_error.is_none() {
                                step += 1;
                                first_skeleton_error = Some((
                                    step,
                                    format!("the index {location} does not decode ({error})"),
                                ));
                            }
                        }
                        Some(Kind::Appearance) => {
                            suit_errors.insert(location.clone(), error.to_string());
                        }
                        Some(Kind::Animation) | None => {}
                    },
                }
            }
        }

        // Decode every `.bcf` catalog referenced by EITHER an `.ndx` appearance
        // OR an `.ndx` skeleton ONCE (keyed by resolved resource location) so
        // runtime lazy loads (`0x5a0384` / `0x5a044d` → `0x59e60e` → `0x59f087`)
        // populate BOTH skeletons and appearances from the same catalog.
        let mut mesh_cache: BTreeMap<String, Option<Vec<String>>> = BTreeMap::new();
        let mut head_mesh_bones: BTreeMap<String, Vec<Vec<String>>> = BTreeMap::new();
        let mut indexed_suits: BTreeMap<String, std::result::Result<String, String>> =
            BTreeMap::new();
        let mut indexed_catalogs: BTreeMap<String, IndexedCatalog> = BTreeMap::new();
        let mut indexed_suit_catalogs: BTreeMap<String, IndexedSuitCatalog> = BTreeMap::new();
        let mut indexed_suit_head_bones: BTreeMap<String, BTreeMap<String, Vec<Vec<String>>>> =
            BTreeMap::new();
        let mut by_catalog: BTreeMap<String, (Resource, Vec<String>, bool)> = BTreeMap::new();
        for (name, (ndx_location, directory, catalog_bcf)) in indexed_suit_entries {
            match paths.files.lookup_by_key(&directory.key, &catalog_bcf) {
                Some(resource) => {
                    let location = resource.catalog_key(&install.root);
                    indexed_suits.insert(name.clone(), Ok(location.clone()));
                    let entry = by_catalog
                        .entry(location)
                        .or_insert_with(|| (resource, Vec::new(), true));
                    entry.1.push(name);
                    entry.2 = true;
                }
                None => {
                    let catalog_name = decode(&catalog_bcf, 1);
                    indexed_suits.insert(
                        name.clone(),
                        Err(format!(
                            "0x5a38da: {ndx_location} points appearance {name:?} to \
                             {}/{catalog_name}, which is missing",
                            directory.label
                        )),
                    );
                }
            }
        }
        for (_, entry) in skeletons.values() {
            if let SkeletonEntry::Indexed {
                directory,
                catalog_bcf,
                ..
            } = entry
                && let Some(resource) = paths.files.lookup_by_key(&directory.key, catalog_bcf)
            {
                let location = resource.catalog_key(&install.root);
                by_catalog
                    .entry(location)
                    .or_insert_with(|| (resource, Vec::new(), false));
            }
        }
        struct DecodedIndexedCatalog {
            catalog_skels: Vec<Skeleton>,
            skeleton_error: Option<String>,
            catalog_suits: BTreeSet<String>,
            catalog_suit_order: Vec<String>,
            catalog_head_bindings: BTreeMap<String, Vec<String>>,
            app_error: Option<String>,
        }
        let catalog_entries: Vec<(String, Resource, Vec<String>, bool)> = by_catalog
            .into_iter()
            .map(|(location, (resource, names, has_suit_refs))| {
                (location, resource, names, has_suit_refs)
            })
            .collect();
        let decode_catalog = |(location, resource, _, _): &(
            String,
            Resource,
            Vec<String>,
            bool,
        )|
         -> std::result::Result<DecodedIndexedCatalog, String> {
            let bytes = resource.read_with(pool).map_err(|e| e.to_string())?;
            let mut binary = Binary::new(&bytes);
            let (decoded_skels, skeleton_error) = read_bcf_skeletons(&mut binary);
            let all_scales: Vec<Vec<i32>> =
                decoded_skels.iter().map(|(_, s, _)| s.clone()).collect();
            let catalog_skels = decoded_skels
                .into_iter()
                .enumerate()
                .map(|(place, (skel_name, _, bones))| Skeleton {
                    name: skel_name,
                    file: location.clone(),
                    place,
                    scales: all_scales.clone(),
                    bones,
                })
                .collect();
            let skeleton_error = skeleton_error.map(|e| e.to_string());
            if skeleton_error.is_some() {
                return Ok(DecodedIndexedCatalog {
                    catalog_skels,
                    skeleton_error,
                    catalog_suits: BTreeSet::new(),
                    catalog_suit_order: Vec::new(),
                    catalog_head_bindings: BTreeMap::new(),
                    app_error: None,
                });
            }
            let mut catalog_suits = BTreeSet::new();
            let mut catalog_suit_order = Vec::new();
            let mut catalog_head_bindings = BTreeMap::new();
            let app_error = read_bcf_appearances(
                &mut binary,
                &mut catalog_suits,
                None,
                Some(&mut catalog_suit_order),
                &mut catalog_head_bindings,
            )
            .err()
            .map(|e| e.to_string());
            Ok(DecodedIndexedCatalog {
                catalog_skels,
                skeleton_error: None,
                catalog_suits,
                catalog_suit_order,
                catalog_head_bindings,
                app_error,
            })
        };
        let cat_workers = worker_count(catalog_entries.len());
        let decoded_catalogs: Vec<std::result::Result<DecodedIndexedCatalog, String>> =
            if cat_workers <= 1 {
                catalog_entries.iter().map(decode_catalog).collect()
            } else {
                let chunk_size = catalog_entries.len().div_ceil(cat_workers);
                std::thread::scope(|scope| {
                    let handles: Vec<_> = catalog_entries
                        .chunks(chunk_size)
                        .map(|chunk| {
                            scope
                                .spawn(move || chunk.iter().map(decode_catalog).collect::<Vec<_>>())
                        })
                        .collect();
                    let mut out = Vec::with_capacity(catalog_entries.len());
                    for handle in handles {
                        out.extend(handle.join().expect("ndx catalog worker panicked"));
                    }
                    out
                })
            };

        // Pre-decode every unique referenced HEAD mesh in parallel through
        // `pool` so both indexed-catalog and eager head-bone checks reuse a
        // single pooled lookup per mesh without changing lookup semantics.
        let mut unique_meshes: BTreeSet<String> = BTreeSet::new();
        for meshes in head_bindings.values() {
            for mesh in meshes {
                if !mesh.is_empty() {
                    unique_meshes.insert(mesh.to_ascii_lowercase());
                }
            }
        }
        for cat in decoded_catalogs.iter().flatten() {
            for meshes in cat.catalog_head_bindings.values() {
                for mesh in meshes {
                    if !mesh.is_empty() {
                        unique_meshes.insert(mesh.to_ascii_lowercase());
                    }
                }
            }
        }
        let paths_ref = &paths;
        let mesh_keys: Vec<String> = unique_meshes.into_iter().collect();
        let mesh_workers = worker_count(mesh_keys.len());
        let decoded_meshes: Vec<(String, Option<Vec<String>>)> = if mesh_workers <= 1 {
            mesh_keys
                .iter()
                .map(|key| (key.clone(), valid_mesh_bones_uncached(paths_ref, key, pool)))
                .collect()
        } else {
            let chunk_size = mesh_keys.len().div_ceil(mesh_workers);
            std::thread::scope(|scope| {
                let handles: Vec<_> = mesh_keys
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || {
                            chunk
                                .iter()
                                .map(|key| {
                                    (key.clone(), valid_mesh_bones_uncached(paths_ref, key, pool))
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                let mut out = Vec::with_capacity(mesh_keys.len());
                for handle in handles {
                    out.extend(handle.join().expect("head mesh worker panicked"));
                }
                out
            })
        };
        for (key, bones) in decoded_meshes {
            mesh_cache.insert(key, bones);
        }

        for ((location, _, names, has_suit_refs), decoded) in
            catalog_entries.into_iter().zip(decoded_catalogs)
        {
            let mut decoded = match decoded {
                Ok(decoded) => decoded,
                Err(reason) => {
                    if has_suit_refs {
                        suit_errors.insert(location.clone(), reason.clone());
                    }
                    indexed_catalogs.insert(location.clone(), (Vec::new(), Some(reason.clone())));
                    indexed_suit_catalogs.insert(location, (Vec::new(), Some(reason)));
                    continue;
                }
            };
            indexed_catalogs.insert(
                location.clone(),
                (decoded.catalog_skels, decoded.skeleton_error.clone()),
            );
            if let Some(reason) = decoded.skeleton_error {
                if has_suit_refs {
                    suit_errors.insert(location.clone(), reason.clone());
                }
                indexed_suit_catalogs.insert(location, (Vec::new(), Some(reason)));
                continue;
            }
            if let Some(reason) = &decoded.app_error
                && has_suit_refs
            {
                suit_errors.insert(location.clone(), reason.clone());
            }
            let mut catalog_heads = Vec::with_capacity(decoded.catalog_suit_order.len());
            let mut catalog_head_bones: BTreeMap<String, Vec<Vec<String>>> = BTreeMap::new();
            for suit_name in &decoded.catalog_suit_order {
                let valid_meshes: Vec<Vec<String>> = decoded
                    .catalog_head_bindings
                    .get(suit_name)
                    .map(|meshes| {
                        meshes
                            .iter()
                            .filter_map(|mesh| {
                                valid_mesh_bones(&paths, mesh, &mut mesh_cache, pool)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let has_head = !valid_meshes.is_empty();
                if has_head {
                    catalog_head_bones.insert(suit_name.clone(), valid_meshes);
                }
                catalog_heads.push((suit_name.clone(), has_head));
            }
            if !catalog_head_bones.is_empty() {
                indexed_suit_head_bones.insert(location.clone(), catalog_head_bones);
            }
            indexed_suit_catalogs.insert(location, (catalog_heads, decoded.app_error));
            for name in names {
                if decoded.catalog_suits.contains(&name)
                    && suits.insert(name.clone())
                    && let Some(meshes) = decoded.catalog_head_bindings.remove(&name)
                {
                    head_bindings.insert(name, meshes);
                }
            }
        }

        // 0x40895a: collect all BMP then TGA texture stems in startup texture
        // search paths (`paths.texture_paths`), truncated to 63 bytes.
        let mut textures = Vec::new();
        for extension in [b".bmp", b".tga"] {
            for (_, mut name, _) in
                resources_with_dir(&paths.files, &paths.texture_paths, extension)?
            {
                name.truncate(63);
                textures.push(decode(&name, 1));
            }
        }

        // 0x595629 -> 0x59e1b6 -> 0x59e32a: a "HEAD" binding attaches only
        // when its mesh exists and decodes as `<mesh>.bmf` (0x59a932), or
        // `<mesh>.skn` (0x59a629) when no `.bmf` exists, and every bone named
        // by the mesh exists in the target skeleton (`0x599f8a..0x59a01c`).
        let mut head_suits = BTreeSet::new();
        for (suit_name, meshes) in head_bindings {
            let valid_meshes: Vec<Vec<String>> = meshes
                .iter()
                .filter_map(|mesh| valid_mesh_bones(&paths, mesh, &mut mesh_cache, pool))
                .collect();
            if !valid_meshes.is_empty() {
                head_suits.insert(suit_name.clone());
                head_mesh_bones.insert(suit_name, valid_meshes);
            }
        }

        Ok(Self {
            root: install.root.clone(),
            paths,
            skeletons,
            first_skeleton_error,
            used_indexed_skeleton: false,
            suits,
            eager_suits,
            eager_suit_catalogs,
            indexed_suits,
            indexed_catalogs,
            indexed_suit_catalogs,
            indexed_suit_head_bones,
            head_suits,
            head_mesh_bones,
            suit_errors,
            diagnostics,
            suit_table,
            textures,
        })
    }
}
