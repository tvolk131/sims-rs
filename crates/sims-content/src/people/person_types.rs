//! Loading people's skeletons and profiles by GUID, matching suit heads
//! to skeletons, and decoding body strings and skin tones.

use super::*;

impl People {
    /// Finds the skeleton and profile of each person type in `guids`. A
    /// GUID that is not a person type (OBJD type 2) is skipped.
    ///
    /// Skeletons and suits are resolved through [`AvatarRegistry`], matching
    /// the original's startup avatar search paths (`0x5835ed`): eager
    /// `.cmx` and `.bcf` catalogs (`GameData/Skins` first,
    /// `ExpansionShared/Skeletons`, expansions in reverse, loose downloads),
    /// then `.ndx` index files (`GameData/Animation/Animation.ndx` and
    /// indexed downloads), with byte-exact skeleton lookup (`0x5a0384`,
    /// `0x5a280f`) where the first registration wins (`0x59f132`).
    pub fn load(
        install: &Install,
        index: &Index,
        catalog: &Catalog,
        guids: impl IntoIterator<Item = u32>,
    ) -> Result<Self> {
        let (people, mut unresolved) = Self::load_each(install, index, catalog, guids)?;
        match unresolved.pop_first() {
            Some((_, reason)) => Err(Error::Unsupported(reason)),
            None => Ok(people),
        }
    }

    /// As [`People::load`], but a person type whose skeleton name is missing
    /// or whose skeleton cannot be resolved is left out of `skeletons` instead
    /// of failing the whole load, while its [`Profile`] and `portrait_head`
    /// metadata are retained so runtime-made clones with a valid skeleton
    /// override can still be constructed and rendered. Returns the types left
    /// out of `skeletons`, by GUID, with the reason.
    pub fn load_each(
        install: &Install,
        index: &Index,
        catalog: &Catalog,
        guids: impl IntoIterator<Item = u32>,
    ) -> Result<(Self, BTreeMap<u32, String>)> {
        let pool = ArchivePool::new();
        Self::load_each_with_pool(install, index, catalog, guids, &pool)
    }

    /// Like [`People::load_each`], reusing open archive handles from `pool`
    /// and running body-string/skin-tone parsing in parallel with
    /// [`AvatarRegistry::load_with_pool`] while preserving exact original
    /// error order (`body_strings` -> `skin_tones` -> `AvatarRegistry::load`).
    pub fn load_each_with_pool(
        install: &Install,
        index: &Index,
        catalog: &Catalog,
        guids: impl IntoIterator<Item = u32>,
        pool: &ArchivePool,
    ) -> Result<(Self, BTreeMap<u32, String>)> {
        let guids: Vec<u32> = guids.into_iter().collect();
        let (rows_res, registry_res) = std::thread::scope(|scope| {
            let reg_handle = scope.spawn(|| AvatarRegistry::load_with_pool(install, pool));
            let rows_res = Self::load_body_rows(index, catalog, &guids, pool);
            (
                rows_res,
                reg_handle.join().expect("avatar registry worker panicked"),
            )
        });
        let rows = rows_res?;
        let registry = registry_res?;
        Ok(Self::resolve_rows_owned(rows, registry))
    }

    /// Like [`People::load_each`], resolving skeletons through a preloaded
    /// `Result<AvatarRegistry>` (consumed by value without cloning registry
    /// tables) so body-string and skin-tone errors are always reported before
    /// any registry-load error, matching [`People::load_each`].
    pub fn load_each_with_registry_result(
        index: &Index,
        catalog: &Catalog,
        guids: impl IntoIterator<Item = u32>,
        registry_res: Result<AvatarRegistry>,
        pool: &ArchivePool,
    ) -> Result<(Self, BTreeMap<u32, String>)> {
        let guids: Vec<u32> = guids.into_iter().collect();
        let rows = Self::load_body_rows(index, catalog, &guids, pool)?;
        let registry = registry_res?;
        Ok(Self::resolve_rows_owned(rows, registry))
    }

    /// Like [`People::load_each_with_registry_result`], returning the loaded
    /// [`AvatarRegistry`] so callers such as `Cast` can retain it across
    /// refreshes.
    #[allow(clippy::type_complexity)]
    pub fn load_each_with_registry_cached(
        index: &Index,
        catalog: &Catalog,
        guids: impl IntoIterator<Item = u32>,
        registry_res: Result<AvatarRegistry>,
        pool: &ArchivePool,
    ) -> Result<((Self, BTreeMap<u32, String>), AvatarRegistry)> {
        let guids: Vec<u32> = guids.into_iter().collect();
        let rows = Self::load_body_rows(index, catalog, &guids, pool)?;
        let registry = registry_res?;
        let loaded = Self::resolve_rows_borrowed(rows, &registry);
        Ok((loaded, registry))
    }

    /// Like [`People::load_each`], resolving skeletons immutably through an
    /// already built [`AvatarRegistry`] and reusing `pool` for archive reads
    /// while caching semi-global skin-tone tables and reading character files
    /// in parallel.
    pub fn load_each_with_registry(
        index: &Index,
        catalog: &Catalog,
        guids: impl IntoIterator<Item = u32>,
        registry: &AvatarRegistry,
        pool: &ArchivePool,
    ) -> Result<(Self, BTreeMap<u32, String>)> {
        let guids: Vec<u32> = guids.into_iter().collect();
        let rows = Self::load_body_rows(index, catalog, &guids, pool)?;
        Ok(Self::resolve_rows_borrowed(rows, registry))
    }

    #[allow(clippy::type_complexity)]
    fn load_body_rows(
        index: &Index,
        catalog: &Catalog,
        guids: &[u32],
        pool: &ArchivePool,
    ) -> Result<(
        BTreeMap<u32, Profile>,
        BTreeMap<u32, String>,
        BTreeMap<u32, Vec<String>>,
        BTreeMap<u32, String>,
    )> {
        let mut seen = BTreeSet::new();
        let mut targets: Vec<(u32, usize, u16, Option<usize>)> = Vec::new();
        for &guid in guids {
            let Some(object) = catalog.object(guid) else {
                continue;
            };
            if object.kind != 2 || !seen.insert(guid) {
                continue;
            }
            let semi_global = catalog
                .semi_globals
                .get(&object.resource)
                .copied()
                .flatten();
            targets.push((guid, object.resource, object.chunk, semi_global));
        }

        // Pre-load each unique semi-global's STR# 8192 skin tones once, keeping
        // `None` on failure so any earlier GUID's bad body strings are reported
        // before a later semi-global error (matching original sequential order).
        let unique_semis: Vec<usize> = targets
            .iter()
            .filter_map(|&(_, _, _, sg)| sg)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut semi_tones: BTreeMap<usize, Option<Vec<String>>> = BTreeMap::new();
        for semi in unique_semis {
            let tones = skin_tones_with_pool(index, &index.resources[semi], pool).ok();
            semi_tones.insert(semi, tones);
        }

        let parse_body = |&(_, res_idx, chunk, _): &(u32, usize, u16, Option<usize>)| {
            body_strings_with_pool(index, &index.resources[res_idx], chunk, pool)
        };
        let workers = worker_count(targets.len());
        let bodies: Vec<Result<Vec<String>>> = if workers <= 1 {
            targets.iter().map(parse_body).collect()
        } else {
            let chunk_size = targets.len().div_ceil(workers);
            std::thread::scope(|scope| {
                let handles: Vec<_> = targets
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || chunk.iter().map(parse_body).collect::<Vec<_>>())
                    })
                    .collect();
                let mut out = Vec::with_capacity(targets.len());
                for handle in handles {
                    out.extend(handle.join().expect("people body worker panicked"));
                }
                out
            })
        };

        let mut unresolved = BTreeMap::new();
        let mut names = BTreeMap::new();
        let mut profiles = BTreeMap::new();
        let mut default_suits: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        for ((guid, res_idx, _, semi_global), body_res) in targets.into_iter().zip(bodies) {
            let body = body_res?;
            let row = |n: usize| body.get(n).cloned();
            let suit_name = |n: usize| {
                body.get(n)
                    .map(|raw| {
                        raw.split(';')
                            .next()
                            .unwrap_or(raw)
                            .split(',')
                            .next()
                            .unwrap_or(raw)
                            .to_ascii_lowercase()
                    })
                    .filter(|s| !s.is_empty() && s != "none")
            };
            let initial_suits: Vec<String> = [BODY_SUIT, HEAD_SUIT]
                .into_iter()
                .filter_map(suit_name)
                .collect();
            default_suits.insert(guid, initial_suits);
            let tones = match semi_global {
                Some(sg) => match semi_tones.get(&sg) {
                    Some(Some(cached)) => cached.clone(),
                    _ => skin_tones_with_pool(index, &index.resources[sg], pool)?,
                },
                None => Vec::new(),
            };
            let suit_rows: BTreeMap<usize, String> = body
                .iter()
                .enumerate()
                .skip(3)
                .filter(|(_, text)| !text.is_empty())
                .map(|(i, text)| (i, text.clone()))
                .collect();
            profiles.insert(
                guid,
                Profile {
                    body: row(BODY_SUIT),
                    head: row(HEAD_SUIT),
                    gender: row(GENDER),
                    age: row(AGE),
                    skin: row(SKIN),
                    tones,
                    rig: std::array::from_fn(|i| row(RIG + i)),
                    suit_rows,
                },
            );
            let location = index.resources[res_idx].location(&index.root);
            if let Some(name) = body.first().filter(|name| !name.is_empty()).cloned() {
                names.insert(guid, name);
            } else {
                unresolved.insert(
                    guid,
                    format!("{location}: the person's body strings name no skeleton"),
                );
            }
        }
        Ok((profiles, names, default_suits, unresolved))
    }

    #[allow(clippy::type_complexity)]
    fn resolve_rows_parts(
        names: &BTreeMap<u32, String>,
        default_suits: BTreeMap<u32, Vec<String>>,
        unresolved: &mut BTreeMap<u32, String>,
        registry: &AvatarRegistry,
    ) -> (
        ExportedSkeletons,
        BTreeMap<u32, Skeleton>,
        BTreeMap<u32, bool>,
    ) {
        // Export startup skeletons BEFORE per-GUID resolution so `.ndx`
        // skeletons stay unloaded in `indexed_skeletons` / `indexed_catalogs`
        // rather than leaking into `skeletons_by_name` or overwriting sibling
        // `.ndx` entries in GUID order (`0x5a0384`, `0x59f18c`–`0x59f19f`).
        let exported = registry.export_skeletons();
        let mut skeletons = BTreeMap::new();
        for (&guid, name) in names {
            if let Some(skeleton) = exported.loaded.get(name) {
                skeletons.insert(guid, skeleton.clone());
            } else if let Some(entry) = exported.indexed.get(name) {
                match entry {
                    Ok(loc) => {
                        let (items, decode_error) = &exported.catalogs[loc];
                        if let Some(skeleton) = items.iter().find(|s| s.name == *name) {
                            skeletons.insert(guid, skeleton.clone());
                        } else {
                            let reason = if let Some(error) = decode_error {
                                format!("0x5a3810: the skeletons of {loc} do not decode ({error})")
                            } else {
                                format!("0x5a03c0: {loc} does not define skeleton {name:?}")
                            };
                            unresolved.insert(guid, reason);
                        }
                    }
                    Err(reason) => {
                        unresolved.insert(guid, reason.clone());
                    }
                }
            } else {
                let reason = match &registry.first_skeleton_error {
                    Some((_, reason)) => {
                        format!("0x5a0384: {reason}, so whether it defines {name:?} is unknown")
                    }
                    None => format!("0x5a03c0: no skeleton file defines the skeleton {name:?}"),
                };
                unresolved.insert(guid, reason);
            }
        }
        let mut portrait_head = BTreeMap::new();
        for (guid, suits) in default_suits {
            let skel = skeletons.get(&guid);
            if suits.iter().any(|s| {
                suit_head_matches_skeleton_parts(
                    &registry.head_mesh_bones,
                    s,
                    registry.head_suits.contains(s),
                    skel,
                )
            }) {
                portrait_head.insert(guid, true);
            } else if registry.suit_errors.is_empty() {
                portrait_head.insert(guid, false);
            }
        }
        (exported, skeletons, portrait_head)
    }

    #[allow(clippy::type_complexity)]
    fn resolve_rows_owned(
        (profiles, names, default_suits, mut unresolved): (
            BTreeMap<u32, Profile>,
            BTreeMap<u32, String>,
            BTreeMap<u32, Vec<String>>,
            BTreeMap<u32, String>,
        ),
        registry: AvatarRegistry,
    ) -> (Self, BTreeMap<u32, String>) {
        let (exported, skeletons, portrait_head) =
            Self::resolve_rows_parts(&names, default_suits, &mut unresolved, &registry);
        (
            Self {
                skeletons,
                skeletons_by_name: exported.loaded,
                indexed_skeletons: exported.indexed,
                indexed_catalogs: exported.catalogs,
                skeleton_names: names,
                profiles,
                suits: registry.suits,
                eager_suits: registry.eager_suits,
                eager_suit_catalogs: registry.eager_suit_catalogs,
                indexed_suits: registry.indexed_suits,
                indexed_suit_catalogs: registry.indexed_suit_catalogs,
                indexed_suit_head_bones: registry.indexed_suit_head_bones,
                suit_errors: registry.suit_errors,
                head_suits: registry.head_suits,
                head_mesh_bones: registry.head_mesh_bones,
                portrait_head,
                suit_table: registry.suit_table,
                textures: registry.textures,
            },
            unresolved,
        )
    }

    #[allow(clippy::type_complexity)]
    fn resolve_rows_borrowed(
        (profiles, names, default_suits, mut unresolved): (
            BTreeMap<u32, Profile>,
            BTreeMap<u32, String>,
            BTreeMap<u32, Vec<String>>,
            BTreeMap<u32, String>,
        ),
        registry: &AvatarRegistry,
    ) -> (Self, BTreeMap<u32, String>) {
        let (exported, skeletons, portrait_head) =
            Self::resolve_rows_parts(&names, default_suits, &mut unresolved, registry);
        (
            Self {
                skeletons,
                skeletons_by_name: exported.loaded,
                indexed_skeletons: exported.indexed,
                indexed_catalogs: exported.catalogs,
                skeleton_names: names,
                profiles,
                suits: registry.suits.clone(),
                eager_suits: registry.eager_suits.clone(),
                eager_suit_catalogs: registry.eager_suit_catalogs.clone(),
                indexed_suits: registry.indexed_suits.clone(),
                indexed_suit_catalogs: registry.indexed_suit_catalogs.clone(),
                indexed_suit_head_bones: registry.indexed_suit_head_bones.clone(),
                suit_errors: registry.suit_errors.clone(),
                head_suits: registry.head_suits.clone(),
                head_mesh_bones: registry.head_mesh_bones.clone(),
                portrait_head,
                suit_table: registry.suit_table.clone(),
                textures: registry.textures.clone(),
            },
            unresolved,
        )
    }

    /// Whether `suit` has a `"HEAD"` mesh binding whose required bones all
    /// exist in `skeleton` (`0x599f8a..0x59a01c`). When `head_mesh_bones` has
    /// no entry for `suit` or `skeleton` has no decoded bone names (synthetic
    /// fixtures), falls back to `has_head`.
    pub fn suit_head_matches_skeleton(
        &self,
        suit: &str,
        has_head: bool,
        skeleton: Option<&Skeleton>,
    ) -> bool {
        self.suit_head_matches_skeleton_with_bones(
            suit,
            has_head,
            self.head_mesh_bones.get(suit).map(Vec::as_slice),
            skeleton,
        )
    }

    /// Like [`People::suit_head_matches_skeleton`], using an explicit
    /// catalog-specific `mesh_bones` override when available (for runtime-loaded
    /// `.ndx` catalogs where first registration wins at `0x59f34c..0x59f35f`).
    pub fn suit_head_matches_skeleton_with_bones(
        &self,
        _suit: &str,
        has_head: bool,
        mesh_bones: Option<&[Vec<String>]>,
        skeleton: Option<&Skeleton>,
    ) -> bool {
        suit_head_matches_skeleton_bones(mesh_bones, has_head, skeleton)
    }
}

fn suit_head_matches_skeleton_parts(
    head_mesh_bones: &BTreeMap<String, Vec<Vec<String>>>,
    suit: &str,
    has_head: bool,
    skeleton: Option<&Skeleton>,
) -> bool {
    suit_head_matches_skeleton_bones(
        head_mesh_bones.get(suit).map(Vec::as_slice),
        has_head,
        skeleton,
    )
}

fn suit_head_matches_skeleton_bones(
    mesh_bones: Option<&[Vec<String>]>,
    has_head: bool,
    skeleton: Option<&Skeleton>,
) -> bool {
    if !has_head {
        return false;
    }
    let Some(skel) = skeleton else {
        return true;
    };
    if skel.bones.is_empty() {
        return !skel.scales.get(skel.place).is_some_and(Vec::is_empty);
    }
    if !skel.bones.iter().any(|b| b.name == "HEAD") {
        return false;
    }
    let Some(meshes) = mesh_bones else {
        return true;
    };
    meshes.iter().any(|req_bones| {
        req_bones
            .iter()
            .all(|req| skel.bones.iter().any(|b| b.name == *req))
    })
}

/// US-English entries in the native loader's order (`0x470002`–`0x470049`):
/// when a later US-English run follows another language, it is inserted ahead
/// of the earlier run.
pub(super) fn loaded_english_rows(entries: &[sims_formats::strings::TextEntry]) -> Vec<String> {
    let mut loaded: Vec<String> = Vec::new();
    let mut run = None;
    let mut place = 0;
    for entry in entries {
        if run != Some(entry.language) {
            run = Some(entry.language);
            place = 0;
        }
        if entry.language == 1 {
            loaded.insert(place.min(loaded.len()), entry.text.clone());
            place += 1;
        }
    }
    loaded
}

/// Decodes a body `STR#` chunk as the native body loader (`0x587b65` →
/// `0x46feac(0, 1)`) does:
/// - uses [`StringTable::parse_chunk`] with `flags` (honoring flag `0x10` for
///   little-endian length-prefixed tables at `0x4700d7`–`0x47014c`);
/// - for length-prefixed strings, truncates at the first embedded NUL
///   (`0x470404`–`0x470434`) and applies the `0xa1 -> 'o'` / `0xd5 -> '\''`
///   byte mapping (`0x4700f5`–`0x47010f`);
/// - orders version `-3` US-English entries with later runs inserted first
///   (`0x470002`–`0x470049`);
/// - when a version `-3` table has entries (`count > 0`) and none matched US
///   English (`0x46fae6 == 0`), runs the native byte-by-byte English rescan
///   (`0x47006b`–`0x4700d0`);
/// - pads short tables to 35 rows (`0x23`) with empty strings
///   (`0x587b7b`–`0x587ba5`).
pub(super) fn decode_body_string_table(
    data: &[u8],
    flags: u16,
    label: &str,
) -> Result<Vec<String>> {
    const BODY_ROWS: usize = 35;
    let parsed = StringTable::parse_chunk(data, flags).map_err(|e| Error::format(label, e))?;
    let mut loaded = if parsed.format == sims_formats::strings::Format::MacResource {
        parsed
            .entries
            .iter()
            .map(|entry| {
                let before_nul = entry
                    .raw_text
                    .split(|&b| b == 0)
                    .next()
                    .unwrap_or(&entry.raw_text);
                let mapped: Vec<u8> = before_nul
                    .iter()
                    .map(|&b| match b {
                        0xa1 => b'o',
                        0xd5 => b'\'',
                        _ => b,
                    })
                    .collect();
                decode(&mapped, 1)
            })
            .collect()
    } else {
        let mut loaded = loaded_english_rows(&parsed.entries);
        if parsed.format == sims_formats::strings::Format::Localized
            && loaded.is_empty()
            && !parsed.entries.is_empty()
        {
            let mut pos = 4usize;
            for _ in 0..parsed.entries.len() {
                let Some(&b) = data.get(pos) else {
                    return Err(Error::Unsupported(format!(
                        "{label}: English rescan (0x47006b..0x4700d0) reads past chunk end"
                    )));
                };
                pos += 1;
                if b == 1 {
                    let Some(end1) = data[pos..].iter().position(|&c| c == 0) else {
                        return Err(Error::Unsupported(format!(
                            "{label}: unterminated string in English rescan (0x4700a3)"
                        )));
                    };
                    loaded.push(decode(&data[pos..pos + end1], 1));
                    pos += end1 + 1;
                    let Some(end2) = data[pos..].iter().position(|&c| c == 0) else {
                        return Err(Error::Unsupported(format!(
                            "{label}: unterminated comment in English rescan (0x4700bf)"
                        )));
                    };
                    pos += end2 + 1;
                }
            }
        }
        loaded
    };
    if loaded.len() < BODY_ROWS {
        loaded.resize(BODY_ROWS, String::new());
    }
    Ok(loaded)
}

/// The rows a person's string set loads from its body strings table
/// (`data`, with the chunk's `flags`), as [`decode_body_string_table`]
/// decodes them: the US-English rows, padded to 35. `label` names the
/// table in errors.
pub fn decode_body_strings(data: &[u8], flags: u16, label: &str) -> Result<Vec<String>> {
    decode_body_string_table(data, flags, label)
}

/// The body strings of the person definition `chunk` of a character
/// file, decoded as `0x587b65` → `0x46feac(0, 1)`.
pub(super) fn body_strings(index: &Index, resource: &Resource, chunk: u16) -> Result<Vec<String>> {
    body_strings_with_pool(index, resource, chunk, &ArchivePool::new())
}

fn body_strings_with_pool(
    index: &Index,
    resource: &Resource,
    chunk: u16,
    pool: &ArchivePool,
) -> Result<Vec<String>> {
    let location = resource.location(&index.root);
    let iff = Iff::parse(resource.read_with(pool)?).map_err(|e| Error::format(&location, e))?;
    let missing = |what: &str| Error::Unsupported(format!("{location}: {what}"));
    let definition = iff
        .get(b"OBJD", chunk)
        .ok_or_else(|| missing("the person's definition is gone"))?;
    let table = iff
        .data(definition)
        .get(BODY_STRINGS..BODY_STRINGS + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| missing("the person's definition names no body strings"))?;
    let strings = iff
        .get(b"STR#", table)
        .ok_or_else(|| missing("the person's body strings are missing"))?;
    decode_body_string_table(
        iff.data(strings),
        iff.resource_flags(strings),
        &format!("{location} STR# #{table}"),
    )
}

/// The skin tone names of a semi-global file: its string table 8192.
fn skin_tones_with_pool(
    index: &Index,
    resource: &Resource,
    pool: &ArchivePool,
) -> Result<Vec<String>> {
    let location = resource.location(&index.root);
    let iff = Iff::parse(resource.read_with(pool)?).map_err(|e| Error::format(&location, e))?;
    let Some(chunk) = iff.get(b"STR#", SKIN_TONES) else {
        return Ok(Vec::new());
    };
    let table = StringTable::parse(iff.data(chunk))
        .map_err(|e| Error::format(&format!("{location} STR# #{SKIN_TONES}"), e))?;
    Ok(table
        .entries
        .iter()
        .filter(|entry| entry.language == 1)
        .map(|entry| entry.text.clone())
        .collect())
}
