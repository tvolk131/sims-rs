//! Skeleton names and scales, mesh bones, and reading CMX, BCF and suit
//! files.

use super::*;

/// The skeleton the definition `guid` names: the first of its body
/// strings (the string table its word 19 names, 0x457f60). Unlike
/// [`People::load`], this reads any definition, such as the pools'
/// person templates, whose OBJD types are not 2.
pub fn skeleton_name(index: &Index, catalog: &Catalog, guid: u32) -> Result<String> {
    let object = catalog
        .object(guid)
        .ok_or_else(|| Error::Unsupported(format!("no definition has the GUID {guid:#010x}")))?;
    let resource = &index.resources[object.resource];
    let body = body_strings(index, resource, object.chunk)?;
    body.first()
        .filter(|name| !name.is_empty())
        .cloned()
        .ok_or_else(|| {
            Error::Unsupported(format!(
                "{}: the definition's body strings name no skeleton",
                resource.location(&index.root)
            ))
        })
}

/// The bone scales of the skeleton named `name`, looked up through
/// [`AvatarRegistry`] (`0x5a0384`, `0x5a280f`). For multiple lookups on one
/// install, reuse [`AvatarRegistry::load`].
pub fn skeleton_scales(install: &Install, name: &str) -> Result<Vec<i32>> {
    AvatarRegistry::load(install)?.skeleton_scales(name)
}

/// A skeleton file's skeletons: each one's name, bone scales and bones.
pub(super) type DecodedSkeletons = Vec<(String, Vec<i32>, Vec<Bone>)>;

/// Decodes `<mesh>.bmf` (`0x59e36d` → `0x59a932`), or `<mesh>.skn`
/// (`0x59e403` → `0x59a629`) ONLY when no `<mesh>.bmf` is found across the
/// avatar search paths (`0x59e10b`–`0x59e134`), returning the mesh's required
/// bone names (`0x599f8a..0x59a01c`). Once a `.bmf` file opens, a decode
/// failure at `0x59e3be` returns `None` (`0x59e3e1`) without falling back to
/// `.skn`.
pub(super) fn valid_mesh_bones(
    paths: &AvatarPaths,
    mesh: &str,
    cache: &mut BTreeMap<String, Option<Vec<String>>>,
    pool: &ArchivePool,
) -> Option<Vec<String>> {
    if mesh.is_empty() {
        return None;
    }
    let key = mesh.to_ascii_lowercase();
    if let Some(cached) = cache.get(&key) {
        return cached.clone();
    }
    let bones = valid_mesh_bones_uncached(paths, &key, pool);
    cache.insert(key, bones.clone());
    bones
}

pub(super) fn valid_mesh_bones_uncached(
    paths: &AvatarPaths,
    key_lower: &str,
    pool: &ArchivePool,
) -> Option<Vec<String>> {
    if key_lower.is_empty() {
        return None;
    }
    let base = encode_name(key_lower).unwrap_or_else(|| key_lower.as_bytes().to_vec());
    let mut bmf_name = base.clone();
    bmf_name.extend_from_slice(b".bmf");
    let mut found_bmf = false;
    let mut bones = None;
    for dir in paths.appearance.iter().chain(&paths.indexed) {
        if let Some(resource) = paths.files.lookup_by_key(&dir.key, &bmf_name) {
            found_bmf = true;
            if let Ok(bytes) = resource.read_with(pool)
                && let Ok(decoded) = read_bmf(&bytes)
            {
                bones = Some(decoded.bones);
            }
            break;
        }
    }
    if !found_bmf {
        let mut skn_name = base;
        skn_name.extend_from_slice(b".skn");
        for dir in paths.appearance.iter().chain(&paths.indexed) {
            if let Some(resource) = paths.files.lookup_by_key(&dir.key, &skn_name) {
                if let Ok(bytes) = resource.read_with(pool)
                    && let Ok(decoded) = read_skn(&bytes)
                {
                    bones = Some(decoded.bones);
                }
                break;
            }
        }
    }
    bones
}

/// Reads a text `.cmx` catalog's skeleton count and appearances (`0x59e746`,
/// `0x594d73`), collecting every decoded appearance `(name, head_meshes)` in
/// file order before any error so parallel workers can merge into the registry
/// in exact startup precedence order (`0x59ea68`/`0x59eb11`). Returns
/// `Err((true, e))` if the header, skeleton count or a non-empty skeleton
/// section fails (so skeleton lookup must fail loudly), and `Err((false, e))`
/// if an appearance record fails after 0 skeletons.
type ParsedCmxCatalog = (
    Vec<(String, Vec<String>)>,
    std::result::Result<(), (bool, sims_formats::Error)>,
);

pub(super) fn parse_cmx_catalog(bytes: &[u8]) -> ParsedCmxCatalog {
    let mut appearances = Vec::new();
    let mut cmx = match Cmx::new(bytes) {
        Ok(cmx) => cmx,
        Err(e) => return (appearances, Err((true, e))),
    };
    let skel_count = match cmx.count(Kind::Skeleton) {
        Ok(Some(count)) => count,
        Ok(None) => {
            return (
                appearances,
                Err((
                    true,
                    sims_formats::Error::new(bytes.len(), "missing CMX skeleton count"),
                )),
            );
        }
        Err(e) => return (appearances, Err((true, e))),
    };
    if skel_count > 0
        && let Err(e) = cmx.read(Kind::Skeleton)
    {
        return (appearances, Err((true, e)));
    }
    let app_count = match cmx.count(Kind::Appearance) {
        Ok(Some(count)) => count,
        Ok(None) => return (appearances, Ok(())),
        Err(e) => return (appearances, Err((false, e))),
    };
    for _ in 0..app_count {
        match cmx.read(Kind::Appearance) {
            Ok(Asset::Appearance(appearance)) => {
                let meshes: Vec<String> = appearance
                    .bindings
                    .into_iter()
                    .filter(|b| b.bone == "HEAD")
                    .map(|b| b.mesh)
                    .collect();
                appearances.push((appearance.name, meshes));
            }
            Ok(_) => {}
            Err(e) => return (appearances, Err((false, e))),
        }
    }
    (appearances, Ok(()))
}

#[cfg(test)]
pub(super) fn read_cmx_catalog(
    bytes: &[u8],
    suits: &mut BTreeSet<String>,
    suit_table: &mut SuitTable,
    head_bindings: &mut BTreeMap<String, Vec<String>>,
) -> std::result::Result<(), (bool, sims_formats::Error)> {
    let (appearances, status) = parse_cmx_catalog(bytes);
    for (name, meshes) in appearances {
        if suits.insert(name.clone()) {
            let key = encode_name(&name).unwrap_or_else(|| name.as_bytes().to_vec());
            if !suit_table.contains(&key) {
                suit_table.insert_name(key);
            }
            if !meshes.is_empty() {
                head_bindings.insert(name, meshes);
            }
        }
    }
    status
}

/// Reads the `Kind::Skeleton` group of a binary `.bcf` catalog record by
/// record (`0x59f087`), keeping any skeletons decoded before an error.
pub(super) fn read_bcf_skeletons(
    binary: &mut Binary<'_>,
) -> (DecodedSkeletons, Option<sims_formats::Error>) {
    let mut out = Vec::new();
    let count = match binary.count(Kind::Skeleton) {
        Ok(Some(count)) => count,
        Ok(None) => {
            return (
                out,
                Some(sims_formats::Error::new(
                    binary.position(),
                    "missing BCF skeleton count",
                )),
            );
        }
        Err(error) => return (out, Some(error)),
    };
    for _ in 0..count {
        match binary.read(Kind::Skeleton) {
            Ok(Asset::Skeleton(skeleton)) => {
                let scales = skeleton
                    .bones
                    .iter()
                    .map(|b| b.wiggle.gradient_scale)
                    .collect();
                let bones = skeleton
                    .bones
                    .into_iter()
                    .map(|b| Bone {
                        name: b.name,
                        parent: b.parent,
                        translation: b.translation.map(f32::to_bits),
                        rotation: b.rotation.map(f32::to_bits),
                        blends: b.flags[2] != 0,
                    })
                    .collect();
                out.push((skeleton.name, scales, bones));
            }
            Ok(_) => {}
            Err(error) => return (out, Some(error)),
        }
    }
    (out, None)
}

/// Reads the `Kind::Appearance` group of a binary `.bcf` catalog record by
/// record into an ordered list of `(name, head_meshes)` pairs, keeping any
/// records decoded before an error so parallel workers can merge in exact
/// startup order.
pub(super) fn read_bcf_appearances_list(
    binary: &mut Binary<'_>,
) -> (Vec<(String, Vec<String>)>, Option<sims_formats::Error>) {
    let mut out = Vec::new();
    let count = match binary.count(Kind::Appearance) {
        Ok(Some(count)) => count,
        Ok(None) => {
            return (
                out,
                Some(sims_formats::Error::new(
                    binary.position(),
                    "missing BCF appearance count",
                )),
            );
        }
        Err(error) => return (out, Some(error)),
    };
    for _ in 0..count {
        match binary.read(Kind::Appearance) {
            Ok(Asset::Appearance(appearance)) => {
                let meshes: Vec<String> = appearance
                    .bindings
                    .into_iter()
                    .filter(|b| b.bone == "HEAD")
                    .map(|b| b.mesh)
                    .collect();
                out.push((appearance.name, meshes));
            }
            Ok(_) => {}
            Err(error) => return (out, Some(error)),
        }
    }
    (out, None)
}

/// Reads the `Kind::Appearance` group of a binary `.bcf` catalog record by
/// record (`0x595140`, `0x5950f5` lowercasing each suit name). First
/// registration wins for duplicate appearance names (`0x59f2e6`/`0x59f34c`).
/// A short appearance count (`Ok(None)`) is treated as a read failure
/// (`0x59f1c1`).
pub(super) fn read_bcf_appearances(
    binary: &mut Binary<'_>,
    suits: &mut BTreeSet<String>,
    mut suit_table: Option<&mut SuitTable>,
    mut order: Option<&mut Vec<String>>,
    head_bindings: &mut BTreeMap<String, Vec<String>>,
) -> sims_formats::Result<()> {
    let Some(count) = binary.count(Kind::Appearance)? else {
        return Err(sims_formats::Error::new(
            binary.position(),
            "missing BCF appearance count",
        ));
    };
    for _ in 0..count {
        if let Asset::Appearance(appearance) = binary.read(Kind::Appearance)?
            && suits.insert(appearance.name.clone())
        {
            if let Some(table) = suit_table.as_deref_mut() {
                let key = encode_name(&appearance.name)
                    .unwrap_or_else(|| appearance.name.as_bytes().to_vec());
                if !table.contains(&key) {
                    table.insert_name(key);
                }
            }
            if let Some(order) = order.as_deref_mut() {
                order.push(appearance.name.clone());
            }
            let meshes: Vec<String> = appearance
                .bindings
                .into_iter()
                .filter(|b| b.bone == "HEAD")
                .map(|b| b.mesh)
                .collect();
            if !meshes.is_empty() {
                head_bindings.insert(appearance.name, meshes);
            }
        }
    }
    Ok(())
}

/// Adds the suits one avatar file defines to `suits`. A file too short
/// to hold a group's count ends there, as in the original.
pub(crate) fn read_suits(bytes: &[u8], suits: &mut BTreeSet<String>) -> sims_formats::Result<()> {
    let mut catalog = Binary::new(bytes);
    for kind in [Kind::Skeleton, Kind::Appearance] {
        let Some(count) = catalog.count(kind)? else {
            return Ok(());
        };
        for _ in 0..count {
            if let Asset::Appearance(appearance) = catalog.read(kind)? {
                suits.insert(appearance.name);
            }
        }
    }
    Ok(())
}
