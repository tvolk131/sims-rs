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
    /// [`LotPrices::load`] of `install` and `surfaces`.
    pub(super) prices: LotPrices,
    pub(super) tuning: NeighborhoodTuning,
    pub(super) default_character_name: String,
    pub(super) stored: StoredNeighborhood,
}

/// The cache's base index with a neighborhood's `Characters` files added
/// ([`Index::add_character_files`]), and where they went. The index is
/// shared with the cache when there are none.
pub(super) fn with_characters(
    base: &Arc<Index>,
    character_files: &BTreeMap<String, Vec<u8>>,
) -> Result<(Arc<Index>, std::ops::Range<usize>), LifecycleError> {
    let mut index = Arc::clone(base);
    if character_files.is_empty() {
        return Ok((index, 0..0));
    }
    let spliced = Arc::make_mut(&mut index);
    // Where `add_character_files` puts them, as `Catalog::splice` expects.
    let char_mount = spliced.characters_mount();
    let insert_at = spliced
        .resources
        .iter()
        .position(|r| r.mount >= char_mount)
        .unwrap_or(spliced.resources.len());
    let before_len = spliced.resources.len();
    spliced
        .add_character_files(character_files)
        .map_err(|e| LifecycleError::Lot(e.to_string()))?;
    let delta = spliced.resources.len().saturating_sub(before_len);
    Ok((index, insert_at..insert_at + delta))
}

/// The catalog of `index`, the cache's base index with a neighborhood's
/// `Characters` files added at `inserted` ([`Index::add_character_files`]),
/// and whether it was spliced into the cache's base catalog
/// ([`Catalog::splice`]) rather than built from the whole index. Either
/// way it is the catalog [`Catalog::build_with_pool`] builds of `index`,
/// field for field. A spliced catalog differs from the base only in the
/// inserted files' objects, links and diagnostics, so the base program and
/// people can be reused around them.
pub(super) fn splice_characters(
    cache: &VmInstallCacheInner,
    index: &Index,
    inserted: std::ops::Range<usize>,
) -> Result<(Catalog, bool), LifecycleError> {
    if inserted.is_empty() {
        return Ok((cache.base_catalog.clone(), true));
    }
    cache
        .base_catalog
        .splice(&cache.splice_base, index, &cache.pool, inserted)
        .map_err(|e| LifecycleError::Lot(e.to_string()))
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
        let prices = LotPrices::load(&install, &surfaces);
        let tuning = NeighborhoodTuning::from_program(&program);
        let default_character_name = crate::boot::read_default_character_name(&install);
        Ok(Self {
            install,
            index: Arc::new(index),
            catalog,
            program,
            unresolved_people,
            surfaces,
            prices,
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
        let (index, inserted_range) = with_characters(&inner.base_index, character_files)?;

        let (catalog, can_reuse_base_program) =
            splice_characters(inner, &index, inserted_range.clone())?;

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
            let wins_inserted = |guid: u32| {
                catalog
                    .object(guid)
                    .filter(|winner| inserted_range.contains(&winner.resource))
            };
            for object in &catalog.objects {
                // Only touch GUIDs whose final winning definition lives in
                // `inserted_range`; if a later mount overrode it, keep base.
                if inserted_range.contains(&object.resource) && wins_inserted(object.guid).is_some()
                {
                    people.skeletons.remove(&object.guid);
                    people.skeleton_names.remove(&object.guid);
                    people.profiles.remove(&object.guid);
                    people.portrait_head.remove(&object.guid);
                    unresolved.remove(&object.guid);
                }
            }
            // The people those winners are, in the order the whole load asks
            // for them: by each GUID's first person definition, which can be
            // a base one an inserted file replaces. A failure then names the
            // file the whole load names.
            let mut seen = BTreeSet::new();
            let char_person_guids: Vec<u32> = catalog
                .objects
                .iter()
                .filter(|object| object.kind == 2)
                .map(|object| object.guid)
                .filter(|&guid| wins_inserted(guid).is_some_and(|winner| winner.kind == 2))
                .filter(|&guid| seen.insert(guid))
                .collect();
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
            prices: inner.prices(),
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
pub(crate) fn neighborhood_registry(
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
