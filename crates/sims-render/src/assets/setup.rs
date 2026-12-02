//! Creating the assets, their accessors, and the hooks tests use to fill
//! them.

use super::*;

impl Assets {
    pub fn new(install: &Install, index: Index, catalog: Catalog) -> Result<Self> {
        Self::new_shared(
            install,
            Arc::new(index),
            Arc::new(catalog),
            Arc::new(ArchivePool::new()),
        )
    }

    /// Creates [`Assets`] sharing an existing `Arc<Index>`, `Arc<Catalog>`,
    /// and `Arc<ArchivePool>` without duplicating index/catalog storage.
    pub fn new_shared(
        install: &Install,
        index: Arc<Index>,
        catalog: Arc<Catalog>,
        pool: Arc<ArchivePool>,
    ) -> Result<Self> {
        let (base_res, (floor_plugins, wall_plugins)) = std::thread::scope(|scope| {
            let plugins_handle = scope.spawn(|| Surfaces::plugins_with_pool(install, &pool));
            let base_res = BaseAssets::load(install);
            (
                base_res,
                plugins_handle
                    .join()
                    .expect("surface plugins worker panicked"),
            )
        });
        Ok(Self::from_base(
            base_res?,
            floor_plugins,
            wall_plugins,
            index,
            catalog,
            pool,
        ))
    }

    /// Assembles [`Assets`] from pre-loaded [`BaseAssets`], pre-scanned surface
    /// plug-ins, and shared `Arc<Index>`, `Arc<Catalog>`, and `Arc<ArchivePool>`.
    pub fn from_base(
        base: BaseAssets,
        floor_plugins: BTreeMap<u16, SurfacePlugin>,
        wall_plugins: BTreeMap<u16, SurfacePlugin>,
        index: Arc<Index>,
        catalog: Arc<Catalog>,
        pool: Arc<ArchivePool>,
    ) -> Self {
        Self {
            id: NEXT_ASSETS_ID.fetch_add(1, Ordering::Relaxed),
            floors: base.floors,
            walls: base.walls,
            sprites: base.sprites,
            floor_plugins,
            wall_plugins,
            index,
            catalog,
            pool,
            files: BTreeMap::new(),
            file_use_clock: 0,
            floor_palettes: BTreeMap::new(),
            wall_palettes: BTreeMap::new(),
            sprite_palettes: BTreeMap::new(),
            headline_sprites: BTreeMap::new(),
            headline_pictures: BTreeMap::new(),
            headline_misses: BTreeSet::new(),
            gray_palette: Palette(vec![[255, 255, 255]; 256]),
            global_palette: base.global_palette,
            definitions: BTreeMap::new(),
            floor_images: BTreeMap::new(),
            pool_images: BTreeMap::new(),
            pool_corners: BTreeMap::new(),
            water_images: BTreeMap::new(),
            patterns: BTreeMap::new(),
            shapes: BTreeMap::new(),
            groups: BTreeMap::new(),
            object_shapes: BTreeMap::new(),
            trims: BTreeMap::new(),
            pools: base.pools,
            shadow_masks: BTreeMap::new(),
        }
    }

    /// Unique identity of this immutable `Assets` instance (install + index +
    /// catalog), used by [`crate::LotCache`] to prevent sharing entries across
    /// distinct catalogs or installs.
    pub(crate) fn instance_id(&self) -> u64 {
        self.id
    }

    /// The lamps' pools of light, if the game's `lightMap.dat` is there
    /// and the size the original's layout gives. The original works the
    /// maps out itself when the file is missing (0x4bb5bc, 0x4a38b6);
    /// that is not ported, so without the file no pools are drawn.
    pub fn pools(&self) -> Option<&Pools> {
        self.pools.as_ref()
    }

    pub fn index(&self) -> &Index {
        &self.index
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// Plug-in floor patterns (`.flr`) indexed by catalog key.
    pub fn floor_plugins(&self) -> &BTreeMap<u16, SurfacePlugin> {
        &self.floor_plugins
    }

    /// Plug-in wall patterns (`.wll`) indexed by catalog key.
    pub fn wall_plugins(&self) -> &BTreeMap<u16, SurfacePlugin> {
        &self.wall_plugins
    }

    /// Replaces the loaded headline sprite archive and clears decoded headline
    /// sprites, for synthetic tests.
    #[doc(hidden)]
    pub fn set_headline_sprites(&mut self, iff: Iff) {
        self.sprites = Some(iff);
        self.sprite_palettes.clear();
        self.headline_sprites.clear();
    }

    /// Inserts a synthetic kind-7 headline picture for `(guid, zoom)`, for tests.
    #[doc(hidden)]
    pub fn set_headline_picture(&mut self, guid: u32, zoom: Zoom, image: Image) {
        self.headline_misses.remove(&(guid, zoom));
        self.headline_pictures.insert((guid, zoom), image);
    }

    #[cfg(test)]
    pub(crate) fn synthetic_for_tests() -> Self {
        let mut empty = vec![0u8; 64];
        empty[..13].copy_from_slice(b"IFF FILE 2.5:");
        let floors = Iff::parse(empty.clone()).expect("empty iff");
        let walls = Iff::parse(empty).expect("empty iff");
        let index = Index {
            root: std::path::PathBuf::new(),
            mounts: Vec::new(),
            resources: Vec::new(),
            diagnostics: Vec::new(),
        };
        let catalog = Catalog {
            global: 0,
            objects: Vec::new(),
            by_guid: BTreeMap::new(),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        let base = BaseAssets {
            floors,
            walls,
            sprites: None,
            pools: None,
            global_palette: None,
        };
        Self::from_base(
            base,
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(index),
            Arc::new(catalog),
            Arc::new(ArchivePool::new()),
        )
    }

    #[cfg(test)]
    pub(crate) fn insert_test_object(
        &mut self,
        guid: u32,
        group: u16,
        direction: u32,
        zoom: Zoom,
        parts: Vec<Part>,
    ) {
        let resource = self.definitions.len() + 1;
        self.definitions.insert(
            guid,
            Some(Definition {
                resource,
                graphic: group,
                graphics: 1,
                kind: 4,
                dynamic_base: 0,
                wall_style: 0,
                wall_shape: 0,
                slots: Vec::new(),
                shadow: None,
                shadow_strength: 0,
                master_word_69: 0,
                animated: false,
            }),
        );
        let spans = parts
            .iter()
            .map(|p| RowSpans::for_sprite(&p.image))
            .collect();
        self.groups.insert(
            (resource, group, direction, zoom.index()),
            CachedGroup { parts, spans },
        );
    }

    #[cfg(test)]
    pub(crate) fn set_test_object_animated(&mut self, guid: u32, animated: bool) {
        if let Some(Some(def)) = self.definitions.get_mut(&guid) {
            def.animated = animated;
        }
    }

    #[cfg(test)]
    pub(crate) fn set_test_object_graphics(&mut self, guid: u32, graphics: u16, dynamic_base: i16) {
        if let Some(Some(def)) = self.definitions.get_mut(&guid) {
            def.graphics = graphics;
            def.dynamic_base = dynamic_base;
        }
    }

    #[cfg(test)]
    pub(crate) fn insert_test_floor(&mut self, id: u16, zoom: Zoom, image: Image) {
        self.floor_images
            .insert((id, zoom.index()), Some(CachedImage::from_sprite(image)));
    }

    #[cfg(test)]
    pub(crate) fn set_test_pools(&mut self, pools: Pools) {
        self.pools = Some(pools);
    }
}
