//! The install's assets, the cast preloaded for a lot, and the Goths' house.

use super::*;

/// Immutable install-wide assets cached on [`crate::neighborhood::NeighborhoodShell`]
/// across lot entries and travel transitions so switching or re-entering lots
/// avoids re-scanning `SIMS_INSTALL` (`Index`, `Catalog`, `ArchivePool`,
/// surface plug-ins, `HudStatic`, `HudShared`, `ContentAssets`, and
/// `PeopleLibrary`).
pub struct InstallAssets {
    pub(crate) install: Install,
    pub(crate) pool: Arc<ArchivePool>,
    pub(crate) base_index: Arc<Index>,
    pub(crate) base_catalog: Arc<Catalog>,
    pub(crate) floor_plugins: BTreeMap<u16, SurfacePlugin>,
    pub(crate) wall_plugins: BTreeMap<u16, SurfacePlugin>,
    pub(crate) hud_static: HudStatic,
    pub(crate) hud_shared: HudShared,
    pub(crate) content_assets: ContentAssets,
    pub(crate) people_library: PeopleLibrary,
    pub(crate) avatar_registry: Option<Arc<AvatarRegistry>>,
    pub(crate) base_preloaded_cast: Option<PreloadedCast>,
    pub(crate) vm_cache: Arc<sims_vm::lifecycle::VmInstallCache>,
    /// Whether [`Self::base_index`] is the VM cache's base index (the same
    /// root, mounts, resources and diagnostics), so a lot's people can be spliced into
    /// the cache's base catalog
    /// ([`sims_vm::lifecycle::VmInstallCache::catalog_with_character_files`]).
    /// A caller-supplied index that differs keeps the whole build.
    pub(crate) splice_base: bool,
}

impl InstallAssets {
    /// Returns the warm install-wide VM cache reused across lot entries.
    pub fn vm_cache(&self) -> &Arc<sims_vm::lifecycle::VmInstallCache> {
        &self.vm_cache
    }

    /// Loads all immutable install-wide assets in parallel, optionally reusing
    /// an already-opened [`ArchivePool`] and base [`Index`] (e.g. from
    /// [`crate::neighborhood::NeighborhoodShell::open`]).
    pub fn load(
        install: &Install,
        pool: Arc<ArchivePool>,
        existing_base_index: Option<Arc<Index>>,
        existing_base_catalog: Option<Arc<Catalog>>,
    ) -> Result<Self, String> {
        let (idx_cat_shared_res, plugins, hud_static_res, people_res, registry_res, vm_cache_res) =
            std::thread::scope(|scope| {
                let plugins_handle = scope.spawn(|| Surfaces::plugins_with_pool(install, &pool));
                let hud_handle = scope.spawn(|| HudStatic::load(install, Arc::clone(&pool)));
                let people_handle = scope.spawn(|| -> Result<_, String> {
                    let content_assets = ContentAssets::scan(&install.root)?;
                    let people_library = PeopleLibrary::scan_with_pool(&content_assets, &pool)?;
                    Ok((content_assets, people_library))
                });
                let registry_handle =
                    scope.spawn(|| AvatarRegistry::load_with_pool(install, &pool));
                let vm_cache_handle = scope.spawn(|| {
                    sims_vm::lifecycle::VmInstallCache::load(&install.root)
                        .map(Arc::new)
                        .map_err(|e| e.to_string())
                });
                let idx_cat_shared_res = (|| -> Result<_, String> {
                    let base_index = match existing_base_index {
                        Some(idx) => idx,
                        None => Arc::new(Index::build(install).map_err(|e| e.to_string())?),
                    };
                    let base_catalog = match existing_base_catalog {
                        Some(cat) => cat,
                        None => Arc::new(
                            Catalog::build_with_pool(&base_index, &pool)
                                .map_err(|e| e.to_string())?,
                        ),
                    };
                    let hud_shared = HudShared::load(&base_index, &base_catalog, &pool)?;
                    Ok((base_index, base_catalog, hud_shared))
                })();
                (
                    idx_cat_shared_res,
                    plugins_handle
                        .join()
                        .expect("install assets surface plugins worker panicked"),
                    hud_handle
                        .join()
                        .expect("install assets hud static worker panicked"),
                    people_handle
                        .join()
                        .expect("install assets people worker panicked"),
                    registry_handle
                        .join()
                        .expect("install assets avatar registry worker panicked"),
                    vm_cache_handle
                        .join()
                        .expect("install assets vm cache worker panicked"),
                )
            });
        let (base_index, base_catalog, hud_shared) = idx_cat_shared_res?;
        let (floor_plugins, wall_plugins) = plugins;
        let hud_static = hud_static_res?;
        let (content_assets, people_library) = people_res?;
        let vm_cache = vm_cache_res?;
        let splice_base = {
            let cached = vm_cache.base_index();
            Arc::ptr_eq(&base_index, cached)
                || (base_index.root == cached.root
                    && base_index.mounts == cached.mounts
                    && base_index.resources == cached.resources
                    && base_index.diagnostics == cached.diagnostics)
        };
        let avatar_registry = registry_res.ok().map(Arc::new);
        let base_preloaded_cast = avatar_registry.as_ref().and_then(|registry| {
            let person_types = base_catalog
                .objects
                .iter()
                .filter(|o| o.kind == 2)
                .map(|o| o.guid);
            ContentPeople::load_each_with_registry(
                &base_index,
                &base_catalog,
                person_types,
                registry,
                &pool,
            )
            .ok()
            .map(|(people_types, unresolved_people)| PreloadedCast {
                skeleton_names: people_types
                    .skeletons
                    .into_iter()
                    .map(|(guid, skel)| (guid, skel.name))
                    .collect(),
                unresolved: unresolved_people,
            })
        });
        Ok(Self {
            install: install.clone(),
            pool,
            base_index,
            base_catalog,
            floor_plugins,
            wall_plugins,
            hud_static,
            hud_shared,
            content_assets,
            people_library,
            avatar_registry,
            base_preloaded_cast,
            vm_cache,
            splice_base,
        })
    }

    /// Returns a [`PreloadedCast`] matching `(index, catalog)`. When
    /// neighborhood character files are mounted, reuses cached base entries
    /// only when both the winning `OBJD` definition and its resolved
    /// semi-global file are unchanged, re-resolving all inline or affected
    /// person types against the cached [`AvatarRegistry`].
    pub(crate) fn preloaded_cast_for(
        &self,
        index: &Index,
        catalog: &Catalog,
        has_character_files: bool,
    ) -> Option<PreloadedCast> {
        let mut preloaded = self.base_preloaded_cast.clone()?;
        if !has_character_files {
            return Some(preloaded);
        }
        let registry = self.avatar_registry.as_ref()?;
        let semi_global_loc = |idx: &Index, cat: &Catalog, resource: usize| {
            cat.semi_globals
                .get(&resource)
                .map(|opt| opt.map(|target| idx.resources[target].location(&idx.root)))
        };
        let mut to_resolve = Vec::new();
        for (&guid, &obj_idx) in &catalog.by_guid {
            let obj = &catalog.objects[obj_idx];
            if obj.kind != 2 {
                preloaded.skeleton_names.remove(&guid);
                preloaded.unresolved.remove(&guid);
                continue;
            }
            let unchanged = !index.resources[obj.resource].is_inline()
                && self.base_catalog.object(guid).is_some_and(|base_obj| {
                    base_obj.kind == 2
                        && base_obj.chunk == obj.chunk
                        && index.resources[obj.resource].location(&index.root)
                            == self.base_index.resources[base_obj.resource]
                                .location(&self.base_index.root)
                        && semi_global_loc(index, catalog, obj.resource)
                            == semi_global_loc(
                                &self.base_index,
                                &self.base_catalog,
                                base_obj.resource,
                            )
                });
            if !unchanged {
                to_resolve.push(guid);
            }
        }
        if !to_resolve.is_empty() {
            let (extra, unresolved) = ContentPeople::load_each_with_registry(
                index, catalog, to_resolve, registry, &self.pool,
            )
            .ok()?;
            for (guid, skel) in extra.skeletons {
                preloaded.unresolved.remove(&guid);
                preloaded.skeleton_names.insert(guid, skel.name);
            }
            for (guid, reason) in unresolved {
                preloaded.skeleton_names.remove(&guid);
                preloaded.unresolved.insert(guid, reason);
            }
        }
        Some(preloaded)
    }
}

/// Whether a household is living on the lot: global 9 names its family, or
/// the family numbered 0 holds a solo traveler. A solo arrival leaves global
/// 9 at 0 and makes family 0 the traveler alone (0x4f1c87..0x4f1cec, with
/// 0x410a41 erasing then adding the member).
pub(super) fn live_household(world: &sims_sim::World) -> bool {
    world.globals.get(9).copied().unwrap_or(0) != 0
        || world
            .families
            .iter()
            .any(|f| f.id == 0 && !f.members.is_empty())
}

/// The Goths' house in an install at `root`, the house the boot goal
/// checks against the original.
pub fn goth_house(root: &Path) -> PathBuf {
    root.join("UserData/Houses/House05.iff")
}
