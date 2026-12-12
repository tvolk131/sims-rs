//! Lot prices: architecture value, the lot's values and the clock's time of day.

use super::*;
use crate::footsteps::FootstepFloors;
use sims_content::FloorCategories;

/// Architecture surface prices (`Build.iff` + pattern catalogs) needed by
/// `0x47b006` (`architecture_value`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LotPrices {
    pub(super) styles: BTreeMap<u16, i32>,
    pub(super) pool: i32,
    pub(super) floors: BTreeMap<u16, i32>,
    pub(super) walls: BTreeMap<u16, i32>,
    /// The category of each floor pattern, which a footstep reads
    /// ([`crate::footsteps`]): the base game's own file's
    /// (`GameData/floors.iff`, keys 1 to 29) and the plug-in files'. The
    /// original keeps each pattern's in its catalog entry (+0x2c, from the
    /// label of the pattern's `SPR2`, 0x49fd95).
    pub(super) floor_categories: FootstepFloors,
}

impl LotPrices {
    pub(crate) fn load(install: &Install, surfaces: &Surfaces) -> Self {
        Self::read(install, surfaces, || {
            FootstepFloors::load(install, &surfaces.floors)
        })
    }

    /// [`LotPrices::load`] with the plug-in floor patterns' categories from
    /// the scan that built `surfaces`
    /// ([`sims_content::Surfaces::build_with_floor_categories_and_pool`]),
    /// so they are not scanned again.
    pub(crate) fn with_floor_plug_ins(
        install: &Install,
        surfaces: &Surfaces,
        plug_ins: FloorCategories,
    ) -> Self {
        Self::read(install, surfaces, || {
            FootstepFloors::with_plug_ins(install, plug_ins)
        })
    }

    /// Reads `Build.iff`'s tables, then the floor categories
    /// (`floor_categories`), in that order.
    fn read(
        install: &Install,
        surfaces: &Surfaces,
        floor_categories: impl FnOnce() -> FootstepFloors,
    ) -> Self {
        let tables: BTreeMap<u16, StringTable> = install
            .file("GameData/Build.iff")
            .ok()
            .and_then(|path| Iff::parse(std::fs::read(path).ok()?).ok())
            .map(|iff| {
                [
                    STYLE_TABLE,
                    FLOOR_TABLE,
                    WALL_TABLE,
                    POOL_TABLE,
                    FLOOR_DEFAULT_TABLE,
                    WALL_DEFAULT_TABLE,
                ]
                .into_iter()
                .filter_map(|id| {
                    let chunk = iff.get(b"STR#", id)?;
                    Some((
                        id,
                        StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk))
                            .ok()?,
                    ))
                })
                .collect()
            })
            .unwrap_or_default();
        let price = |table: u16, entry: u16| -> Option<i32> {
            let at = usize::from(entry).checked_sub(1)? * 3;
            Some(atoi(&tables.get(&table)?.entry(at, US_ENGLISH)?.raw_text))
        };
        let mut styles: BTreeMap<u16, i32> = PRICED_STYLES
            .iter()
            .zip(1u16..)
            .map(|(&style, entry)| (style, price(STYLE_TABLE, entry).unwrap_or(0)))
            .collect();
        styles.insert(SECOND_STYLE, styles[&PRICED_STYLES[0]]);
        let pool = price(POOL_TABLE, 1).unwrap_or(0);
        let mut floors = BTreeMap::new();
        for key in 1u16..=29 {
            floors.insert(key, price(FLOOR_TABLE, key).unwrap_or(0));
        }
        let mut walls = BTreeMap::new();
        for key in (0u16..=30).chain(248..=255) {
            walls.insert(key, price(WALL_TABLE, key).unwrap_or(0));
        }
        let plug_ins = |catalog: &SurfaceCatalog, default: i32, out: &mut BTreeMap<u16, i32>| {
            for file in catalog.files.iter().skip(1) {
                for &key in file.keys.values() {
                    out.insert(key, file.price.unwrap_or(default));
                }
            }
        };
        plug_ins(
            &surfaces.floors,
            price(FLOOR_DEFAULT_TABLE, 1).unwrap_or(0),
            &mut floors,
        );
        plug_ins(
            &surfaces.walls,
            price(WALL_DEFAULT_TABLE, 1).unwrap_or(0),
            &mut walls,
        );
        Self {
            styles,
            pool,
            floors,
            walls,
            floor_categories: floor_categories(),
        }
    }

    /// The floor patterns' categories by key ([`LotPrices::floor_categories`]
    /// field).
    pub(crate) fn floor_categories(&self) -> &FootstepFloors {
        &self.floor_categories
    }
}

fn atoi(bytes: &[u8]) -> i32 {
    let mut i = 0;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
        i += 1;
    }
    let negative = match bytes.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let mut value = 0i64;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        value = value
            .wrapping_mul(10)
            .wrapping_add(i64::from(bytes[i] - b'0'));
        i += 1;
    }
    if negative {
        value.wrapping_neg() as i32
    } else {
        value as i32
    }
}

/// Computes the architecture value (`0x47b006`) over levels 1 and 2 and
/// returns `(architecture_value, has_architecture_for_global_22)`.
pub(crate) fn architecture_value_and_built(world: &World, prices: &LotPrices) -> (i32, bool) {
    let full = FULL_SIZE as usize;
    let size = usize::try_from(world.size).unwrap_or(0).min(full);
    let array = |id: u16, stride: usize| {
        world
            .arrays
            .get(&id)
            .filter(|a| a.stride == stride && a.data.len() == full * full * stride)
            .map(|a| a.data.as_slice())
    };
    let mut walls_sum = 0i32;
    let mut rest = 0i32;
    let mut built = false;
    let floor_price = |key: u16| prices.floors.get(&key).copied().unwrap_or(0);
    for level in 0..2 {
        let (Some(flags), Some(floors), Some(walls)) = (
            array(TILE_FLAGS[level], 1),
            array(FLOORS[level], 2),
            array(WALLS[level], WALL_CELL),
        ) else {
            continue;
        };
        for b in 0..size {
            for a in 0..size {
                let cell = a * full + b;
                if flags[cell] & TILE_LOCKED != 0 {
                    continue;
                }
                let wall = ExpandedWall::get(walls, size, a, b);
                let segments = u32::from(wall.segments);
                if segments != 0 {
                    built = true;
                }
                let style = |index: usize| match index {
                    0..6 => wall.styles[index].unwrap_or(0),
                    _ => wall.patterns.get(index - 6).copied().unwrap_or(0),
                };
                let mut bit = segments & segments.wrapping_neg();
                while bit != 0 {
                    let index = bit.trailing_zeros() as usize;
                    let kind = style(index);
                    walls_sum =
                        walls_sum.wrapping_add(prices.styles.get(&kind).copied().unwrap_or(0));
                    if PATTERNED_WALL_STYLES.contains(&kind) {
                        let side = index + usize::from(bit == 0x10 || bit == 0x20);
                        let pattern = wall.patterns.get(side).copied().unwrap_or(0);
                        rest = rest.wrapping_add(prices.walls.get(&pattern).copied().unwrap_or(0));
                    }
                    loop {
                        bit <<= 1;
                        if segments & bit == bit || bit >= 0x20 {
                            break;
                        }
                    }
                    if bit >= 0x20 {
                        break;
                    }
                }
                let floor = u16::from_le_bytes([floors[cell * 2], floors[cell * 2 + 1]]);
                if floor != 0 {
                    built = true;
                }
                if floor == SPLIT_FLOOR {
                    if segments & 0x30 != 0 {
                        for half in [style(0), wall.patterns[0]] {
                            if half != 0 {
                                rest = rest.wrapping_add(floor_price(half) / 2);
                            }
                        }
                    }
                } else if floor != 0 {
                    rest = rest.wrapping_add(floor_price(floor));
                }
                if level == 0
                    && let Some(pool) = array(POOL_ARRAY, 1)
                {
                    if pool[cell] < POOL_TILE_LIMIT {
                        built = true;
                        rest = rest.wrapping_add(prices.pool);
                    } else if pool[cell] == POOL_TILE_LIMIT {
                        // 0x47b1cc: pool byte 0x10 marks global 22 built at zero cost.
                        built = true;
                    }
                }
            }
        }
    }
    ((walls_sum / 2).wrapping_add(rest), built)
}

/// Runs `0x416085` (`0x444cb9` + `0x47b006`): recomputes `objects_value`,
/// `architecture_value`, globals 22/23/37, and family flags `(has_category_1,
/// has_category_9)`.
pub(super) fn update_lot_values(
    world: &mut World,
    interpreter: &Interpreter<'_>,
    prices: &LotPrices,
) -> Result<(bool, bool), LifecycleError> {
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
        .map_err(|e| LifecycleError::Lot(e.to_string()))?;
    if let Some(slot) = world.globals.get_mut(BUILT) {
        *slot = i16::from(built_from_objects || built_from_arch);
    }
    let active_family = i32::from(world.globals.get(9).copied().unwrap_or(0));
    if active_family != 0 {
        let entry = world.family_flags.entry(active_family).or_insert(0);
        *entry &= !0x3;
        if has_cat1 {
            *entry |= 0x1;
        }
        if has_cat9 {
            *entry |= 0x2;
        }
    }
    Ok((has_cat1, has_cat9))
}

/// Broadcasts a named BHAV tree (`0x444741`: `"evict lot"` / `"reset lot"`) to
/// every registered object whose own resource defines a BHAV of that name.
pub(super) fn broadcast_tree(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    name: &str,
    arg0: i16,
) -> Result<usize, Fault> {
    let mut ran = 0usize;
    for id in world.order.clone() {
        let Some(guid) = world.objects.get(&id).map(|o| o.guid) else {
            continue;
        };
        let Some(definition) =
            crate::interpreter::object_definition(interpreter.catalog, world, guid)
        else {
            continue;
        };
        let Some(library) = interpreter.program.libraries.get(&definition.resource) else {
            continue;
        };
        let tree_id = library
            .names
            .iter()
            .find(|(_, label)| label.eq_ignore_ascii_case(name))
            .map(|(&chunk_id, _)| chunk_id);
        if let Some(tree_id) = tree_id {
            let _ = interpreter.run_tree(
                world,
                id,
                tree_id,
                0,
                &[arg0, 0, 0, 0],
                crate::TURN_BUDGET,
            )?;
            ran += 1;
        }
    }
    Ok(ran)
}

/// Computes the time of day for an hour (`0x46d525`).
pub(super) fn time_of_day(hours: i16) -> i16 {
    match hours {
        ..=5 => 2,
        6 => 3,
        7..=17 => 0,
        18 => 1,
        _ => 2,
    }
}
