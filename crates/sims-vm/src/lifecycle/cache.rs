//! The install cache the VM keeps across lot transitions.

use super::*;

/// Reusable install-wide VM asset cache shared across lot entries.
///
/// Loading an install once into `VmInstallCache` keeps the immutable base
/// [`Install`], [`ArchivePool`], base [`Index`], base [`Catalog`], base
/// [`Program`] libraries (Global, semi-globals, and base objects),
/// [`Animations`], [`AvatarRegistry`], base [`People`], [`Surfaces`],
/// [`sims_content::Wardrobe`], sprite frame counts, and default character name
/// warm in memory. Each [`enter_lot_with_cache`] call only splices and links
/// the neighborhood's `Characters` files instead of re-reading the entire
/// install from disk.
///
/// The cache holds what it read when it was loaded (the install's detected
/// expansions, archives, index, catalog and linked base program), plus
/// what it reads once when first needed (the ordered wardrobe, and the lot
/// prices and built-in floor categories from `GameData/Build.iff` and
/// `GameData/floors.iff`). Cached calls use those, and the `*_with_cache` travel
/// transitions check expansions against them. Other files a call reads,
/// such as a destination's description, still come from disk at the time.
/// Load the cache again after the install changes.
#[derive(Clone)]
pub struct VmInstallCache {
    pub(super) inner: Arc<VmInstallCacheInner>,
}

pub(super) struct VmInstallCacheInner {
    pub(super) install: Install,
    pub(super) pool: ArchivePool,
    pub(super) base_index: Arc<Index>,
    pub(super) base_catalog: Catalog,
    /// What [`Catalog::splice`] needs to splice a neighborhood's
    /// `Characters` files into `base_catalog`, recorded as it was built.
    pub(super) splice_base: SpliceBase,
    pub(super) base_program: Option<Program>,
    pub(super) animations: Animations,
    pub(super) avatar_registry: AvatarRegistry,
    pub(super) base_people: Option<(People, BTreeMap<u32, String>)>,
    pub(super) icon_frames: Option<BTreeMap<u16, i32>>,
    pub(super) wardrobe: sims_content::Wardrobe,
    pub(super) surfaces: Surfaces,
    /// Each plug-in floor pattern's category, from the scan that built
    /// `surfaces`.
    floor_plug_ins: sims_content::FloorCategories,
    /// The lot prices of `install` and `surfaces`, read at the first lot
    /// entry ([`VmInstallCacheInner::prices`]).
    prices: std::sync::OnceLock<LotPrices>,
    pub(super) tuning: Option<NeighborhoodTuning>,
    pub(super) default_character_name: String,
    /// The appearance inputs a travel arrival refreshes outfits from
    /// (`ImportWardrobe::load_lenient`), read at the first transition that
    /// asks: a lot entry does not need them.
    ordered_wardrobe: std::sync::OnceLock<Result<sims_content::ImportWardrobe, String>>,
}

/// What a REDB lot transition boots from, built from a [`VmInstallCache`]
/// for [`crate::travel`]: the same values the travel module's uncached
/// load reads from disk.
pub(crate) struct CachedTransition {
    pub(crate) install: Install,
    pub(crate) index: Arc<Index>,
    pub(crate) catalog: Catalog,
    pub(crate) program: Program,
    pub(crate) surfaces: Surfaces,
    pub(crate) prices: LotPrices,
    pub(crate) stored: StoredNeighborhood,
}

impl fmt::Debug for VmInstallCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VmInstallCache")
            .field("install_root", &self.inner.install.root)
            .field("base_objects", &self.inner.base_catalog.objects.len())
            .field(
                "base_libraries",
                &self
                    .inner
                    .base_program
                    .as_ref()
                    .map_or(0, |p| p.libraries.len()),
            )
            .finish()
    }
}

impl VmInstallCacheInner {
    /// The install's lot prices ([`LotPrices::load`]), read at the first
    /// lot entry and kept.
    pub(super) fn prices(&self) -> LotPrices {
        self.prices
            .get_or_init(|| {
                let plug_ins = self.floor_plug_ins.clone();
                LotPrices::with_floor_plug_ins(&self.install, &self.surfaces, plug_ins)
            })
            .clone()
    }
}

#[cfg(test)]
impl VmInstallCacheInner {
    /// Where a neighborhood's `Characters` files go in the base index, as
    /// [`Catalog::build_with_splice_base`] recorded it.
    pub(super) fn splice_base_start(&self) -> usize {
        let characters = self.base_index.characters_mount();
        self.base_index
            .resources
            .iter()
            .position(|r| r.mount >= characters)
            .unwrap_or(self.base_index.resources.len())
    }
}

impl VmInstallCache {
    /// Scans and links all immutable install-wide VM assets under `install_root`
    /// once so subsequent [`enter_lot_with_cache`] calls avoid re-reading base
    /// archives from disk.
    pub fn load(install_root: &Path) -> Result<Self, LifecycleError> {
        let install =
            Install::detect(install_root).map_err(|e| LifecycleError::Lot(e.to_string()))?;
        let pool = ArchivePool::new();
        let base_index = Index::build(&install).map_err(|e| LifecycleError::Lot(e.to_string()))?;
        let (base_catalog, splice_base) = Catalog::build_with_splice_base(&base_index, &pool)
            .map_err(|e| LifecycleError::Lot(e.to_string()))?;

        let (
            program_res,
            animations_res,
            registry_res,
            surfaces_res,
            icon_frames_res,
            wardrobe,
            default_character_name,
        ) = std::thread::scope(|scope| {
            let program_handle = scope.spawn(|| {
                Program::link_with_pool(
                    &base_index,
                    &base_catalog,
                    base_catalog.objects.iter().map(|o| o.guid),
                    &pool,
                )
            });
            let animations_handle =
                scope.spawn(|| Animations::load_with_pool(&install, &base_index, &pool));
            let registry_handle = scope.spawn(|| AvatarRegistry::load_with_pool(&install, &pool));
            let surfaces_handle =
                scope.spawn(|| Surfaces::build_with_floor_categories_and_pool(&install, &pool));
            let icon_frames_handle = scope.spawn(|| crate::program::icon_frames(&install));
            let wardrobe_handle = scope.spawn(|| match sims_content::Assets::scan(&install.root) {
                Ok(assets) => sims_content::Wardrobe::load_with_pool(&assets, &pool),
                Err(error) => sims_content::Wardrobe::unread(error),
            });
            let default_name_handle =
                scope.spawn(|| crate::boot::read_default_character_name(&install));

            (
                program_handle
                    .join()
                    .expect("vm cache program worker panicked"),
                animations_handle
                    .join()
                    .expect("vm cache animations worker panicked"),
                registry_handle
                    .join()
                    .expect("vm cache avatar registry worker panicked"),
                surfaces_handle
                    .join()
                    .expect("vm cache surfaces worker panicked"),
                icon_frames_handle
                    .join()
                    .expect("vm cache icon_frames worker panicked"),
                wardrobe_handle
                    .join()
                    .expect("vm cache wardrobe worker panicked"),
                default_name_handle
                    .join()
                    .expect("vm cache default_character_name worker panicked"),
            )
        });

        // Defer base `Program` or `People` load failures to per-neighborhood
        // full linking so a malformed base BHAV or base person that is shadowed
        // by a valid neighborhood `Characters` definition still opens cleanly,
        // matching uncached `enter_lot`.
        let base_program = program_res.ok();
        let animations = animations_res.map_err(|e| LifecycleError::Lot(e.to_string()))?;
        let avatar_registry = registry_res.map_err(|e| LifecycleError::Lot(e.to_string()))?;
        let (surfaces, floor_plug_ins) =
            surfaces_res.map_err(|e| LifecycleError::Lot(e.to_string()))?;
        let icon_frames = icon_frames_res.map_err(|e| LifecycleError::Lot(e.to_string()))?;

        let base_person_types = base_catalog
            .objects
            .iter()
            .filter(|o| o.kind == 2)
            .map(|o| o.guid);
        let base_people = People::load_each_with_registry(
            &base_index,
            &base_catalog,
            base_person_types,
            &avatar_registry,
            &pool,
        )
        .ok();

        let tuning = base_program.as_ref().map(NeighborhoodTuning::from_program);

        Ok(Self {
            inner: Arc::new(VmInstallCacheInner {
                install,
                pool,
                base_index: Arc::new(base_index),
                base_catalog,
                splice_base,
                base_program,
                animations,
                avatar_registry,
                base_people,
                icon_frames,
                wardrobe,
                surfaces,
                floor_plug_ins,
                prices: std::sync::OnceLock::new(),
                tuning,
                default_character_name,
                ordered_wardrobe: std::sync::OnceLock::new(),
            }),
        })
    }

    /// The neighborhood's install, index, catalog, linked program and
    /// surfaces for a REDB lot transition, spliced from the cache as
    /// [`enter_lot_with_cache`] does. The program carries no travel-only
    /// fields; [`crate::travel`] sets those.
    pub(crate) fn transition(
        &self,
        stored: StoredNeighborhood,
        character_files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<CachedTransition, LifecycleError> {
        let runtime = StoreRuntime::from_snapshot_with_cache(self, stored, character_files)?;
        Ok(CachedTransition {
            install: runtime.install,
            index: runtime.index,
            catalog: runtime.catalog,
            program: runtime.program,
            surfaces: runtime.surfaces,
            prices: runtime.prices,
            stored: runtime.stored,
        })
    }

    /// The install's ordered appearance inputs, read once.
    pub(crate) fn ordered_wardrobe(&self) -> Result<sims_content::ImportWardrobe, String> {
        self.inner
            .ordered_wardrobe
            .get_or_init(|| crate::travel::ordered_wardrobe(&self.inner.install))
            .clone()
    }

    /// Root directory of the cached installation.
    pub fn install_root(&self) -> &Path {
        &self.inner.install.root
    }

    /// Cached install metadata.
    pub fn install(&self) -> &Install {
        &self.inner.install
    }

    /// Cached base object catalog (without neighborhood `Characters`).
    pub fn base_catalog(&self) -> &Catalog {
        &self.inner.base_catalog
    }

    /// Cached base index (without neighborhood `Characters`), the one
    /// [`Self::base_catalog`] was built from.
    pub fn base_index(&self) -> &Arc<Index> {
        &self.inner.base_index
    }

    /// The cached base index with `character_files` added
    /// ([`Index::add_character_files`]), and its catalog: the one
    /// [`Catalog::build_with_pool`] builds of that index, field for field.
    /// It is spliced into the cached base catalog ([`Catalog::splice`])
    /// where the inserted files allow, and built from the whole index where
    /// they do not. Without character files it is the base index (shared)
    /// and a copy of the base catalog.
    pub fn catalog_with_character_files(
        &self,
        character_files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<(Arc<Index>, Catalog), LifecycleError> {
        let (index, inserted) =
            super::store::with_characters(&self.inner.base_index, character_files)?;
        let (catalog, _) = super::store::splice_characters(&self.inner, &index, inserted)?;
        Ok((index, catalog))
    }

    /// Cached install-wide animations.
    pub fn animations(&self) -> &Animations {
        &self.inner.animations
    }
}
