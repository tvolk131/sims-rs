//! The avatar registry's diagnostics, its skeleton lookups and the
//! skeletons it exports.

use super::*;

impl AvatarRegistry {
    /// Non-fatal diagnostics recorded for skipped unreadable avatar catalogs
    /// and malformed download provider `.iff` files during [`Self::load`].
    pub fn diagnostics(&self) -> &BTreeMap<String, String> {
        &self.diagnostics
    }

    /// Whether every skeleton lookup performed so far on this registry is
    /// order-independent: no earlier eager catalog or `.ndx` file failed to
    /// decode its skeletons, and no lazy `.ndx` skeleton load mutated the
    /// registry table. When true, reusing resolved person types for a subset
    /// of GUIDs is identical to loading those GUIDs from a fresh registry.
    pub fn is_order_independent(&self) -> bool {
        self.first_skeleton_error.is_none() && !self.used_indexed_skeleton
    }

    /// Resolves the skeleton named `name` byte-for-byte (`0x5a0384`,
    /// `0x5a280f`), loading an `.ndx`-indexed `.bcf` catalog on demand
    /// (`0x5a3810` → `0x59e60e` → `0x59f087`). Every skeleton decoded from
    /// that catalog before any error is immediately registered (filling
    /// existing unloaded entries via `0x5a2207` and preserving already-loaded
    /// or previously attempted entries via `0x59f18c`). An unresolved lazy
    /// lookup is marked attempted (`0x5a389b`) so later catalog loads cannot
    /// overwrite it.
    pub fn skeleton(&mut self, name: &str) -> Result<Skeleton> {
        let Some((reg_step, entry)) = self.skeletons.get(name) else {
            return Err(Error::Unsupported(match &self.first_skeleton_error {
                Some((_, reason)) => {
                    format!("0x5a0384: {reason}, so whether it defines {name:?} is unknown")
                }
                None => format!("0x5a03c0: no skeleton file defines the skeleton {name:?}"),
            }));
        };
        if let Some((err_step, reason)) = &self.first_skeleton_error
            && *reg_step >= *err_step
        {
            return Err(Error::Unsupported(format!(
                "0x5a0384: {reason}, so whether it defines {name:?} is unknown"
            )));
        }
        let alpha_step = *reg_step;
        let (ndx_location, directory, catalog_bcf) = match entry {
            SkeletonEntry::Loaded {
                file,
                place,
                scales,
                bones,
            } => {
                return Ok(Skeleton {
                    name: name.to_owned(),
                    file: file.clone(),
                    place: *place,
                    scales: scales.clone(),
                    bones: bones.clone(),
                });
            }
            SkeletonEntry::Failed(reason) => return Err(Error::Unsupported(reason.clone())),
            SkeletonEntry::Indexed {
                ndx_location,
                directory,
                catalog_bcf,
            } => (ndx_location.clone(), directory.clone(), catalog_bcf.clone()),
        };
        self.used_indexed_skeleton = true;

        let Some(resource) = self.paths.files.lookup_by_key(&directory.key, &catalog_bcf) else {
            let catalog = decode(&catalog_bcf, 1);
            let reason = format!(
                "0x5a3810: {ndx_location} points skeleton {name:?} to {catalog:?}, \
                 which is missing in {}",
                directory.label
            );
            if let Some((_, entry)) = self.skeletons.get_mut(name) {
                *entry = SkeletonEntry::Failed(reason.clone());
            }
            return Err(Error::Unsupported(reason));
        };
        let location = resource.location(&self.root);
        let bytes = resource.read()?;
        let mut binary = Binary::new(&bytes);
        let (decoded, error) = read_bcf_skeletons(&mut binary);
        let all_scales: Vec<Vec<i32>> = decoded
            .iter()
            .map(|(_, scales, _)| scales.clone())
            .collect();
        for (place, (skel_name, _, bones)) in decoded.into_iter().enumerate() {
            let loaded = SkeletonEntry::Loaded {
                file: location.clone(),
                place,
                scales: all_scales.clone(),
                bones,
            };
            match self.skeletons.get_mut(&skel_name) {
                Some((entry_step, entry @ SkeletonEntry::Indexed { .. })) => {
                    *entry_step = (*entry_step).min(alpha_step);
                    *entry = loaded;
                }
                Some((_, SkeletonEntry::Loaded { .. } | SkeletonEntry::Failed(_))) => {}
                None => {
                    self.skeletons.insert(skel_name, (alpha_step, loaded));
                }
            }
        }
        if let Some((
            _,
            SkeletonEntry::Loaded {
                file,
                place,
                scales,
                bones,
            },
        )) = self.skeletons.get(name)
        {
            return Ok(Skeleton {
                name: name.to_owned(),
                file: file.clone(),
                place: *place,
                scales: scales.clone(),
                bones: bones.clone(),
            });
        }
        let reason = if let Some(error) = error {
            format!("0x5a3810: the skeletons of {location} do not decode ({error})")
        } else {
            format!(
                "0x5a03c0: {ndx_location} points skeleton {name:?} to {location}, \
                 which does not define it"
            )
        };
        if let Some((_, entry)) = self.skeletons.get_mut(name) {
            *entry = SkeletonEntry::Failed(reason.clone());
        }
        Err(Error::Unsupported(reason))
    }

    /// The wiggle bone scales of the skeleton named `name` (`0x5a0384`,
    /// `0x598da3`).
    pub fn skeleton_scales(&mut self, name: &str) -> Result<Vec<i32>> {
        let skeleton = self.skeleton(name)?;
        Ok(skeleton.scales[skeleton.place].clone())
    }

    /// Exports the startup registry's skeleton state for runtime lookup
    /// (`0x5a0384`, `0x59f18c`–`0x59f19f`, `0x5a389b`):
    /// - `loaded`: every already-`Loaded` skeleton (eager `.bcf` catalogs plus
    ///   any `.ndx` catalogs and their siblings already loaded for the
    ///   requested person GUIDs);
    /// - `indexed`: each still-unloaded `.ndx` entry mapped to its catalog
    ///   location (`Ok(loc)`) or blocking error (`Err(reason)`);
    /// - `catalogs`: decoded skeletons (and optional error) for each catalog
    ///   referenced by `indexed`, so runtime lookups fill unloaded sibling
    ///   entries in exact runtime call order.
    pub(super) fn export_skeletons(&self) -> ExportedSkeletons {
        let mut loaded = BTreeMap::new();
        let mut indexed = BTreeMap::new();
        let catalogs = self.indexed_catalogs.clone();
        for (name, (reg_step, entry)) in &self.skeletons {
            if let Some((err_step, reason)) = &self.first_skeleton_error
                && *reg_step >= *err_step
            {
                indexed.insert(
                    name.clone(),
                    Err(format!(
                        "0x5a0384: {reason}, so whether it overrides {name:?} is unknown"
                    )),
                );
                continue;
            }
            match entry {
                SkeletonEntry::Loaded {
                    file,
                    place,
                    scales,
                    bones,
                } => {
                    loaded.insert(
                        name.clone(),
                        Skeleton {
                            name: name.clone(),
                            file: file.clone(),
                            place: *place,
                            scales: scales.clone(),
                            bones: bones.clone(),
                        },
                    );
                }
                SkeletonEntry::Failed(reason) => {
                    indexed.insert(name.clone(), Err(reason.clone()));
                }
                SkeletonEntry::Indexed {
                    ndx_location,
                    directory,
                    catalog_bcf,
                } => match self.paths.files.lookup_by_key(&directory.key, catalog_bcf) {
                    Some(resource) => {
                        let location = resource.catalog_key(&self.root);
                        indexed.insert(name.clone(), Ok(location));
                    }
                    None => {
                        let catalog_name = decode(catalog_bcf, 1);
                        indexed.insert(
                            name.clone(),
                            Err(format!(
                                "0x5a3810: {ndx_location} points skeleton {name:?} to \
                                 {}/{catalog_name}, which is missing",
                                directory.label
                            )),
                        );
                    }
                },
            }
        }
        ExportedSkeletons {
            loaded,
            indexed,
            catalogs,
        }
    }
}
