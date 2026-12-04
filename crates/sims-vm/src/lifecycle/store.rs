//! The store runtime: the spliced character catalog and the neighborhood registry.

use super::*;

/// Shared install + neighborhood resources built when opening a lot from REDB.
pub(super) struct StoreRuntime {
    pub(super) install: Install,
    pub(super) index: Arc<Index>,
    pub(super) catalog: Catalog,
    pub(super) program: Program,
    pub(super) unresolved_people: BTreeMap<u32, String>,
    pub(super) surfaces: Surfaces,
    pub(super) tuning: NeighborhoodTuning,
    pub(super) default_character_name: String,
    pub(super) stored: StoredNeighborhood,
}

/// What `index.first_by_file_name().get(lower)` gives, without scanning and
/// sorting every resource of the install again: `index` is the base index
/// whose [`Index::first_by_file_name`] is `base_first_by_name`, with
/// `inserted` resources spliced in ([`Index::add_character_files`] adds them
/// at `inserted.start` and moves every later resource up by
/// `inserted.len()`), and `inserted_first` is [`inserted_first_by_file_name`]
/// of them. A name's first resource is the base's first when that comes
/// before the splice, else the first inserted resource of the name, else the
/// base's first moved up past the splice. `lower` is ASCII lowercase.
pub(super) fn spliced_first_by_file_name(
    base_first_by_name: &BTreeMap<String, usize>,
    inserted_first: &BTreeMap<String, usize>,
    inserted: &std::ops::Range<usize>,
    lower: &str,
) -> Option<usize> {
    let base = base_first_by_name.get(lower).copied();
    if let Some(found) = base
        && found < inserted.start
    {
        return Some(found);
    }
    inserted_first
        .get(lower)
        .copied()
        .or(base.map(|found| found + inserted.len()))
}

/// The first of the `inserted` resources of `index` with each file name,
/// by the name in ASCII lowercase.
pub(super) fn inserted_first_by_file_name(
    index: &Index,
    inserted: &std::ops::Range<usize>,
) -> BTreeMap<String, usize> {
    let mut first = BTreeMap::new();
    for at in inserted.clone() {
        first
            .entry(index.resources[at].file_name_cow().to_ascii_lowercase())
            .or_insert(at);
    }
    first
}

/// Incrementally splices `inserted_range` (neighborhood `Characters` files)
/// into `base_catalog` when no inserted filename collides with any base file
/// name, base qualified path, or unresolved base semi-global name; otherwise
/// falls back to [`Catalog::build_with_pool`]. Returns `(catalog, can_reuse_base_program)`.
#[allow(clippy::too_many_arguments)]
fn splice_character_catalog(
    base_catalog: &Catalog,
    base_first_by_name: &BTreeMap<String, usize>,
    base_qualified_names: &BTreeSet<String>,
    base_missing_unqualified_semi_globals: &BTreeSet<String>,
    base_missing_qualified_semi_globals: &BTreeSet<String>,
    index: &Index,
    pool: &ArchivePool,
    inserted_range: std::ops::Range<usize>,
) -> Result<(Catalog, bool), LifecycleError> {
    let start = inserted_range.start;
    let delta = inserted_range.len();
    let inserted = inserted_range.clone();
    let mut safe_to_splice = base_catalog.global < start;
    if safe_to_splice {
        for resource in &index.resources[inserted_range.clone()] {
            let lower_file = resource.file_name().to_ascii_lowercase();
            let lower_qualified = resource.name().replace('\\', "/").to_ascii_lowercase();
            if lower_file == "global.iff"
                || lower_file == "work.iff"
                || lower_file == "careers.txt"
                || base_first_by_name.contains_key(&lower_file)
                || base_missing_unqualified_semi_globals.contains(&lower_file)
                || base_qualified_names.contains(&lower_qualified)
                || base_missing_qualified_semi_globals.contains(&lower_qualified)
            {
                safe_to_splice = false;
                break;
            }
        }
    }
    if !safe_to_splice {
        let catalog = Catalog::build_with_pool(index, pool)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        return Ok((catalog, false));
    }

    const CATALOG_TAGS: [[u8; 4]; 2] = [*b"OBJD", *b"GLOB"];
    let mut inserted_objects: Vec<Object> = Vec::new();
    let mut inserted_globs: Vec<(usize, String, Option<String>)> = Vec::new();
    // Retain non-replacement base diagnostics and regenerate duplicate-GUID
    // replacement diagnostics from the final merged object order so an inserted
    // character resource between two base definitions does not leave an
    // obsolete `C replaces A` entry behind.
    let mut diagnostics: Vec<String> = base_catalog
        .diagnostics
        .iter()
        .filter(|d| !(d.starts_with("GUID 0x") && d.contains(" replaces ")))
        .cloned()
        .collect();

    for res_idx in inserted_range {
        let resource = &index.resources[res_idx];
        let name = resource.name();
        let bytes = name.as_bytes();
        if bytes.len() < 4 || !bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".iff") {
            continue;
        }
        let location = resource.location(&index.root);
        let raw = match resource.read_with(pool) {
            Ok(raw) => raw,
            Err(err) => {
                diagnostics.push(err.to_string());
                continue;
            }
        };
        let iff = match Iff::scan_types(&raw, &CATALOG_TAGS) {
            Ok(iff) => iff,
            Err(err) => {
                diagnostics.push(format!("{location}: {err}"));
                continue;
            }
        };
        let objd_chunks = match iff.resource_order(b"OBJD") {
            Ok(chunks) => chunks,
            Err(err) => {
                diagnostics.push(format!("{location}: {err}"));
                continue;
            }
        };
        // As `Catalog::build` registers them: a definition the catalog
        // passes over (0x43baba..0x43badb) is not registered, and a file
        // that registers nothing looks up no semi-global link
        // (0x43bb61..0x43bb71).
        let mut registered = false;
        for chunk in objd_chunks {
            if Catalog::passes_over(&chunk.data) {
                continue;
            }
            match ObjectDefinition::parse(&chunk.data) {
                Ok(definition) => {
                    registered = true;
                    inserted_objects.push(Object {
                        guid: definition.guid,
                        resource: res_idx,
                        chunk: chunk.id,
                        kind: definition.object_type,
                        master: definition.master_id,
                    });
                }
                Err(error) => {
                    diagnostics.push(format!("{location} OBJD #{}: {error}", chunk.id));
                }
            }
        }
        if let Some(link) = iff.all(b"GLOB").next().filter(|_| registered) {
            match global_link(&link.data) {
                Ok(target) => inserted_globs.push((res_idx, location, target)),
                Err(error) => {
                    diagnostics.push(format!("{location} GLOB #{}: {error}", link.id));
                }
            }
        }
    }

    let mut objects = Vec::with_capacity(base_catalog.objects.len() + inserted_objects.len());
    let split_pos = base_catalog
        .objects
        .iter()
        .position(|o| o.resource >= start)
        .unwrap_or(base_catalog.objects.len());
    objects.extend_from_slice(&base_catalog.objects[..split_pos]);
    objects.extend(inserted_objects);
    for object in &base_catalog.objects[split_pos..] {
        let mut shifted = object.clone();
        shifted.resource += delta;
        objects.push(shifted);
    }

    let mut by_guid = BTreeMap::new();
    for (idx, object) in objects.iter().enumerate() {
        if let Some(previous_idx) = by_guid.insert(object.guid, idx) {
            let prev = &objects[previous_idx];
            diagnostics.push(format!(
                "GUID 0x{:08X} in {} OBJD #{} replaces {} OBJD #{}",
                object.guid,
                index.resources[object.resource].location(&index.root),
                object.chunk,
                index.resources[prev.resource].location(&index.root),
                prev.chunk,
            ));
        }
    }

    let shift = |r: usize| if r >= start { r + delta } else { r };
    let mut semi_globals = BTreeMap::new();
    for (&res_idx, &target) in &base_catalog.semi_globals {
        semi_globals.insert(shift(res_idx), target.map(shift));
    }
    if !inserted_globs.is_empty() {
        let inserted_first = inserted_first_by_file_name(index, &inserted);
        for (res_idx, location, glob) in inserted_globs {
            match glob {
                None => {
                    semi_globals.insert(res_idx, None);
                }
                Some(name) => {
                    let file = format!("{name}.iff");
                    let found = if file.contains(['\\', '/']) {
                        index.named(&file).next().map(|(target, _)| target)
                    } else {
                        spliced_first_by_file_name(
                            base_first_by_name,
                            &inserted_first,
                            &inserted,
                            &file.to_ascii_lowercase(),
                        )
                    };
                    match found {
                        Some(target) => {
                            semi_globals.insert(res_idx, Some(target));
                        }
                        None => {
                            diagnostics.push(format!("{location}: semi-global {file} not found"));
                        }
                    }
                }
            }
        }
    }

    Ok((
        Catalog {
            global: base_catalog.global,
            objects,
            by_guid,
            semi_globals,
            diagnostics,
        },
        true,
    ))
}

impl StoreRuntime {
    pub(super) fn from_snapshot(
        install_root: &Path,
        stored: StoredNeighborhood,
        character_files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, LifecycleError> {
        let install =
            Install::detect(install_root).map_err(|e| LifecycleError::Lot(e.to_string()))?;
        let mut index = Index::build(&install).map_err(|e| LifecycleError::Lot(e.to_string()))?;
        if !character_files.is_empty() {
            index
                .add_character_files(character_files)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        }
        let catalog = Catalog::build(&index).map_err(|e| LifecycleError::Lot(e.to_string()))?;
        let context = Context::COMPLETE_COLLECTION;
        let mut program = Program::link(&index, &catalog, catalog.objects.iter().map(|o| o.guid))
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        program.zoning = stored.zoning.clone();
        program.expansions = context.expansions;
        program.characters = catalog
            .objects
            .iter()
            .map(|o| o.guid)
            .filter(|&guid| {
                catalog.object(guid).is_some_and(|o| {
                    index.mounts[index.resources[o.resource].mount].path == Index::CHARACTERS
                })
            })
            .collect();
        program.animations =
            Animations::load(&install, &index).map_err(|e| LifecycleError::Lot(e.to_string()))?;
        let person_types = catalog
            .objects
            .iter()
            .filter(|o| o.kind == 2)
            .map(|o| o.guid);
        let (people, unresolved_people) =
            People::load_each(&install, &index, &catalog, person_types)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        program.people = people;
        program.icon_frames = crate::program::icon_frames(&install)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;
        program.wardrobe = Some(match sims_content::Assets::scan(&install.root) {
            Ok(assets) => sims_content::Wardrobe::load(&assets),
            Err(error) => sims_content::Wardrobe::unread(error),
        });
        if !character_files.is_empty() {
            program.character_files =
                crate::program::character_files(&index, Path::new(Index::CHARACTERS));
        }
        program
            .characters
            .extend(stored.made_characters.made.keys().copied());
        program
            .characters
            .retain(|guid| !stored.deleted_characters.contains(guid));
        program
            .character_files
            .extend(stored.made_characters.made.values().map(|c| c.file));
        let surfaces = Surfaces::build(&install).map_err(|e| LifecycleError::Lot(e.to_string()))?;
        let tuning = NeighborhoodTuning::from_program(&program);
        let default_character_name = crate::boot::read_default_character_name(&install);
        Ok(Self {
            install,
            index: Arc::new(index),
            catalog,
            program,
            unresolved_people,
            surfaces,
            tuning,
            default_character_name,
            stored,
        })
    }

    pub(super) fn from_snapshot_with_cache(
        cache: &VmInstallCache,
        stored: StoredNeighborhood,
        character_files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, LifecycleError> {
        let inner = &cache.inner;
        // Shared with the cache unless this neighborhood adds character
        // files, which go into a copy.
        let mut index = Arc::clone(&inner.base_index);
        let inserted_range = if character_files.is_empty() {
            0..0
        } else {
            let index = Arc::make_mut(&mut index);
            let char_mount = index
                .mounts
                .iter()
                .position(|m| m.path == "GameData/UserObjects")
                .map_or(index.mounts.len(), |n| n + 1);
            let insert_at = index
                .resources
                .iter()
                .position(|r| r.mount >= char_mount)
                .unwrap_or(index.resources.len());
            let before_len = index.resources.len();
            index
                .add_character_files(character_files)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
            let delta = index.resources.len().saturating_sub(before_len);
            insert_at..insert_at + delta
        };

        let (catalog, can_reuse_base_program) = if inserted_range.is_empty() {
            (inner.base_catalog.clone(), true)
        } else {
            splice_character_catalog(
                &inner.base_catalog,
                &inner.base_first_by_name,
                &inner.base_qualified_names,
                &inner.base_missing_unqualified_semi_globals,
                &inner.base_missing_qualified_semi_globals,
                &index,
                &inner.pool,
                inserted_range.clone(),
            )?
        };

        let context = Context::COMPLETE_COLLECTION;
        let reused_base_program = can_reuse_base_program && inner.base_program.is_some();
        let mut program = if inserted_range.is_empty()
            && let Some(base_program) = &inner.base_program
        {
            base_program.clone()
        } else if can_reuse_base_program && let Some(base_program) = &inner.base_program {
            Program::link_with_base_cache(
                &index,
                &catalog,
                catalog.objects.iter().map(|o| o.guid),
                &inner.pool,
                base_program,
                inserted_range.clone(),
            )
            .map_err(|e| LifecycleError::Lot(e.to_string()))?
        } else {
            Program::link_with_pool(
                &index,
                &catalog,
                catalog.objects.iter().map(|o| o.guid),
                &inner.pool,
            )
            .map_err(|e| LifecycleError::Lot(e.to_string()))?
        };
        program.zoning = stored.zoning.clone();
        program.expansions = context.expansions;
        program.characters = catalog
            .objects
            .iter()
            .map(|o| o.guid)
            .filter(|&guid| {
                catalog.object(guid).is_some_and(|o| {
                    index.mounts[index.resources[o.resource].mount].path == Index::CHARACTERS
                })
            })
            .collect();

        let has_inserted_animation = index.resources[inserted_range.clone()].iter().any(|r| {
            let name = r.name();
            let b = name.as_bytes();
            b.len() >= 4
                && (b[b.len() - 4..].eq_ignore_ascii_case(b".cfp")
                    || b[b.len() - 4..].eq_ignore_ascii_case(b".bcf"))
        });
        program.animations = if has_inserted_animation {
            Animations::load_with_pool(&inner.install, &index, &inner.pool)
                .map_err(|e| LifecycleError::Lot(e.to_string()))?
        } else {
            inner.animations.clone()
        };

        let (people, unresolved_people) = if inserted_range.is_empty()
            && let Some((base_people, base_unresolved)) = &inner.base_people
        {
            (base_people.clone(), base_unresolved.clone())
        } else if can_reuse_base_program
            && let Some((base_people, base_unresolved)) = &inner.base_people
        {
            let mut people = base_people.clone();
            let mut unresolved = base_unresolved.clone();
            let mut char_person_guids = Vec::new();
            for object in &catalog.objects {
                if inserted_range.contains(&object.resource) {
                    // Only touch GUIDs whose final winning definition lives in
                    // `inserted_range`; if a later mount overrode it, keep base.
                    if let Some(winner) = catalog.object(object.guid)
                        && inserted_range.contains(&winner.resource)
                    {
                        people.skeletons.remove(&object.guid);
                        people.skeleton_names.remove(&object.guid);
                        people.profiles.remove(&object.guid);
                        people.portrait_head.remove(&object.guid);
                        unresolved.remove(&object.guid);
                        if winner.kind == 2 {
                            char_person_guids.push(object.guid);
                        }
                    }
                }
            }
            if !char_person_guids.is_empty() {
                let (char_people, char_unresolved) = People::load_each_with_registry(
                    &index,
                    &catalog,
                    char_person_guids,
                    &inner.avatar_registry,
                    &inner.pool,
                )
                .map_err(|e| LifecycleError::Lot(e.to_string()))?;
                people.skeletons.extend(char_people.skeletons);
                people.skeleton_names.extend(char_people.skeleton_names);
                people.profiles.extend(char_people.profiles);
                people.portrait_head.extend(char_people.portrait_head);
                unresolved.extend(char_unresolved);
            }
            (people, unresolved)
        } else {
            let person_types = catalog
                .objects
                .iter()
                .filter(|o| o.kind == 2)
                .map(|o| o.guid);
            People::load_each_with_registry(
                &index,
                &catalog,
                person_types,
                &inner.avatar_registry,
                &inner.pool,
            )
            .map_err(|e| LifecycleError::Lot(e.to_string()))?
        };
        program.people = people;
        program.icon_frames = inner.icon_frames.clone();
        program.wardrobe = Some(inner.wardrobe.clone());
        if !character_files.is_empty() {
            program.character_files =
                crate::program::character_files(&index, Path::new(Index::CHARACTERS));
        }
        program
            .characters
            .extend(stored.made_characters.made.keys().copied());
        program
            .characters
            .retain(|guid| !stored.deleted_characters.contains(guid));
        program
            .character_files
            .extend(stored.made_characters.made.values().map(|c| c.file));
        let tuning = if reused_base_program && let Some(cached_tuning) = inner.tuning {
            cached_tuning
        } else {
            NeighborhoodTuning::from_program(&program)
        };
        Ok(Self {
            install: inner.install.clone(),
            index,
            catalog,
            program,
            unresolved_people,
            surfaces: inner.surfaces.clone(),
            tuning,
            default_character_name: inner.default_character_name.clone(),
            stored,
        })
    }
}

/// Builds the definition registry for `World::read_neighbors`, excluding any
/// character definitions permanently deleted via Bulldoze (`0x426fcd`) and
/// including runtime-created character definitions persisted in
/// `made_characters` (`Make New Character`, primitive 19 / `0x43c3b2`).
pub(super) fn neighborhood_registry(
    index: &Index,
    catalog: &Catalog,
    made: &sims_sim::characters::Characters,
    deleted: &BTreeSet<u32>,
) -> Vec<sims_sim::neighbors::Registered> {
    let mut reg = registry(index, catalog);
    reg.retain(|entry| !deleted.contains(&entry.guid));
    let existing: BTreeSet<u32> = reg.iter().map(|entry| entry.guid).collect();
    for (&guid, character) in &made.made {
        if existing.contains(&guid) || deleted.contains(&guid) {
            continue;
        }
        let kind = catalog
            .object(character.template)
            .map_or(2, |object| object.kind);
        reg.push(sims_sim::neighbors::Registered {
            guid,
            kind,
            resolves: true,
        });
    }
    reg
}
