//! Reading a destination from the store and refreshing lot values.

use super::*;

/// Reads `(lot_name, lot_description)` for `lot_id` from the install's
/// neighborhood `*Desc.iff` file (`STR# (2000 + lot_id)`).
pub(super) fn read_destination_lot_info(
    install: &Install,
    neighborhood_id: &str,
    lot_id: u32,
) -> (String, String) {
    let desc_file = TravelDestination::desc_file(lot_id);
    let rel = format!("{neighborhood_id}/Houses/{desc_file}");
    let path = install
        .file(&rel)
        .or_else(|_| install.file(&format!("UserData/Houses/{desc_file}")));
    let Ok(path) = path else {
        return (String::new(), String::new());
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return (String::new(), String::new());
    };
    let Ok(iff) = Iff::parse(bytes) else {
        return (String::new(), String::new());
    };
    let Ok(table_id) = u16::try_from(2000u32.saturating_add(lot_id)) else {
        return (String::new(), String::new());
    };
    let Some(chunk) = iff.get(b"STR#", table_id) else {
        return (String::new(), String::new());
    };
    let Ok(table) = StringTable::parse(iff.data(chunk)) else {
        return (String::new(), String::new());
    };
    let name = table.get(0, US_ENGLISH).unwrap_or_default().to_owned();
    let desc = table.get(1, US_ENGLISH).unwrap_or_default().to_owned();
    (name, desc)
}

/// Where a lot transition reads the install from: its folder on disk, or
/// a [`VmInstallCache`] loaded from it. Both give the same lot.
#[derive(Clone, Copy)]
pub(super) enum Base<'a> {
    Root(&'a Path),
    Cache(&'a VmInstallCache),
}

impl Base<'_> {
    /// The install a transition checks expansions against: detected afresh
    /// from the root, or the cache's own, so a cached transition validates
    /// against the install it boots from. A cache built before an expansion
    /// was installed doesn't know it; build the cache again after changing
    /// the install.
    pub(super) fn install(&self) -> Result<std::borrow::Cow<'_, Install>, TravelError> {
        match self {
            Self::Root(root) => Install::detect(root)
                .map(std::borrow::Cow::Owned)
                .map_err(|e| TravelError::Lot(e.to_string())),
            Self::Cache(cache) => Ok(std::borrow::Cow::Borrowed(cache.install())),
        }
    }
}

/// The install's ordered appearance inputs, which an arrival refreshes the
/// travelers' outfits from; the first file that fails to read is the error.
pub(crate) fn ordered_wardrobe(install: &Install) -> Result<sims_content::ImportWardrobe, String> {
    match sims_content::ImportWardrobe::load_lenient(install) {
        Ok((ordered, errors)) if errors.is_empty() => Ok(ordered),
        Ok((_, errors)) => {
            let (file, error) = errors.into_iter().next().unwrap();
            Err(format!("{file} ({error})"))
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Shared install + neighborhood resources loaded for a REDB lot transition.
pub(super) struct StoreRuntime {
    pub(super) install: Install,
    pub(super) index: std::sync::Arc<Index>,
    pub(super) catalog: Catalog,
    pub(super) program: Program,
    pub(super) surfaces: Surfaces,
    pub(super) stored: StoredNeighborhood,
}

impl StoreRuntime {
    pub(super) fn load(
        base: Base<'_>,
        stored: StoredNeighborhood,
        character_files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, TravelError> {
        match base {
            Base::Root(root) => Self::from_snapshot(root, stored, character_files),
            Base::Cache(cache) => Self::from_cache(cache, stored, character_files),
        }
    }

    /// [`StoreRuntime::from_snapshot`] from the cache's base, spliced with
    /// the neighborhood's characters as a cached lot entry does, then given
    /// the fields only a transition sets: the install's own expansions and
    /// the ordered wardrobe.
    fn from_cache(
        cache: &VmInstallCache,
        stored: StoredNeighborhood,
        character_files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, TravelError> {
        let crate::lifecycle::CachedTransition {
            install,
            index,
            catalog,
            mut program,
            surfaces,
            stored,
        } = cache
            .transition(stored, character_files)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        program.expansions = u16::from(install.expansions.0);
        program.ordered_wardrobe = Some(cache.ordered_wardrobe());
        Ok(Self {
            install,
            index,
            catalog,
            program,
            surfaces,
            stored,
        })
    }

    fn from_snapshot(
        install_root: &Path,
        stored: StoredNeighborhood,
        character_files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, TravelError> {
        let install = Install::detect(install_root).map_err(|e| TravelError::Lot(e.to_string()))?;
        let mut index = Index::build(&install).map_err(|e| TravelError::Lot(e.to_string()))?;
        if !character_files.is_empty() {
            index
                .add_character_files(character_files)
                .map_err(|e| TravelError::Lot(e.to_string()))?;
        }
        let catalog = Catalog::build(&index).map_err(|e| TravelError::Lot(e.to_string()))?;
        let mut program = Program::link(&index, &catalog, catalog.objects.iter().map(|o| o.guid))
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        program.zoning = stored.zoning.clone();
        program.expansions = u16::from(install.expansions.0);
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
            Animations::load(&install, &index).map_err(|e| TravelError::Lot(e.to_string()))?;
        let person_types = catalog
            .objects
            .iter()
            .filter(|o| o.kind == 2)
            .map(|o| o.guid);
        program.people = People::load_each(&install, &index, &catalog, person_types)
            .map_err(|e| TravelError::Lot(e.to_string()))?
            .0;
        program.icon_frames =
            crate::program::icon_frames(&install).map_err(|e| TravelError::Lot(e.to_string()))?;
        program.wardrobe = Some(match sims_content::Assets::scan(&install.root) {
            Ok(assets) => sims_content::Wardrobe::load(&assets),
            Err(error) => sims_content::Wardrobe::unread(error),
        });
        program.ordered_wardrobe = Some(ordered_wardrobe(&install));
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
        let surfaces = Surfaces::build(&install).map_err(|e| TravelError::Lot(e.to_string()))?;
        Ok(Self {
            install,
            index: std::sync::Arc::new(index),
            catalog,
            program,
            surfaces,
            stored,
        })
    }
}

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

/// Neighborhood tuning constants (`Global.far` `FCNS #4` & `FCNS #2`).
#[derive(Debug, Clone, Copy)]
pub(super) struct NeighborhoodTuning {
    pub(super) arch_value_multiplier: f32,
    pub(super) friendship_threshold: i32,
}

impl Default for NeighborhoodTuning {
    fn default() -> Self {
        Self {
            arch_value_multiplier: DEFAULT_ARCH_VALUE_MULTIPLIER,
            friendship_threshold: DEFAULT_FRIENDSHIP_THRESHOLD,
        }
    }
}

impl NeighborhoodTuning {
    pub(super) fn from_program(program: &Program) -> Self {
        let mut tuning = Self::default();
        if let Some(global) = program.libraries.get(&program.global) {
            if let Some(fcns) = global.tuning.get(&NEIGHBORHOOD_TUNING)
                && let Some(v) = fcns
                    .entries
                    .iter()
                    .find(|e| e.name.eq_ignore_ascii_case("architecture value multiplier"))
                    .map(|e| e.value)
            {
                tuning.arch_value_multiplier = v;
            }
            if let Some(fcns) = global.tuning.get(&AUTONOMY_TUNING)
                && let Some(v) = fcns
                    .entries
                    .iter()
                    .find(|e| e.name.eq_ignore_ascii_case("friendship threshold"))
                    .map(|e| e.value)
            {
                tuning.friendship_threshold = v as i32;
            }
        }
        tuning
    }
}

pub(super) fn update_lot_values(
    world: &mut World,
    interpreter: &Interpreter<'_>,
    prices: &LotPrices,
) -> Result<(bool, bool), TravelError> {
    let mut objects_value = 0i32;
    let mut arch_objects_value = 0i32;
    let mut has_cat1 = false;
    let mut has_cat9 = false;
    let mut built_from_objects = false;

    for id in world.order.clone() {
        let Some(object) = world.objects.get(&id) else {
            continue;
        };
        let category = object.data.get(DATA_CATEGORY).copied().unwrap_or(0);
        let lead = object
            .multipart
            .as_ref()
            .is_none_or(|part| part.parent == 0 || part.parent as u16 == id);
        let Ok(words) = interpreter.words(world, id).copied() else {
            continue;
        };
        if category == 1 {
            if crate::placement::stands_on_lot(world, id).unwrap_or(false) {
                has_cat1 = true;
            }
        } else if category == 9 {
            has_cat9 = true;
        }
        if (words[word::GROUP] != 0 && !lead) || words[word::TYPE] == DEF_TYPE_SKIPPED {
            continue;
        }
        let on_lot = crate::placement::stands_on_lot(world, id).unwrap_or(false);
        if on_lot && DEF_BUILT.iter().any(|&w| words[w] != 0) {
            let [a, b, level] = World::tile(world.objects[&id].position);
            if crate::placement::tile_flags(world, a, b, i32::from(level)).unwrap_or(TILE_LOCKED)
                & TILE_LOCKED
                == 0
            {
                built_from_objects = true;
            }
        }
        let valued = interpreter.valued(world, id).unwrap_or(false);
        let val = i32::from(object_value(world, &words, id).unwrap_or(0));
        if on_lot && valued {
            objects_value = objects_value.wrapping_add(val);
        } else if let Some(def) = crate::interpreter::object_definition(
            interpreter.catalog,
            world,
            world.objects[&id].guid,
        ) && let Ok(Some(master)) = interpreter
            .program
            .master_definition(def.resource, def.chunk)
            && !matches!(master[DEF_BUILD_KIND], 0 | 4)
        {
            arch_objects_value = arch_objects_value.wrapping_add(val);
        }
    }

    let (arch_surfaces, built_from_arch) = architecture_value_and_built(world, prices);
    world.budget.objects_value = objects_value;
    world.budget.architecture_value = arch_surfaces.wrapping_add(arch_objects_value);
    world
        .update_statistics()
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    if let Some(slot) = world.globals.get_mut(GLOBAL_BUILT) {
        *slot = i16::from(built_from_objects || built_from_arch);
    }
    Ok((has_cat1, has_cat9))
}
