//! The starter house manifest: rooms, placements, people, doorways and windows.

use super::*;

/// One rectangular room stamped into the starter house's floor and wall grids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarterRoomSpec {
    pub name: String,
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
    pub floor_id: u16,
    pub wall_pattern: u16,
    pub wall_style: u16,
    pub enclose_walls: bool,
}

/// One placed furniture item inside the starter house.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarterPlacementSpec {
    pub object_slug: String,
    pub x: i32,
    pub y: i32,
    pub level: i32,
    pub direction: i16,
}

/// One starter Sim in the clean-room household.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarterSimSpec {
    pub name: String,
    pub guid: u32,
    pub neighbor_id: i16,
    pub x: i32,
    pub y: i32,
    pub cooking: i16,
    pub mechanical: i16,
    pub charisma: i16,
    pub neat: i16,
    pub outgoing: i16,
    pub active: i16,
    pub playful: i16,
    pub nice: i16,
}

/// Wall edge for an interior or exterior doorway opening.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DoorwaySide {
    West,
    North,
}

/// Wall style a doorway with an [`StarterDoorwaySpec::object`] gives its segment: a door's
/// (the engine counts it among the styles a Sim may route across, it still bounds the rooms on
/// either side and keeps the outdoors out, and a cutaway draws no stub for it).
pub const DOORWAY_WALL_STYLE: u16 = 3;

/// One traversable wall opening punched through a room boundary.
///
/// Without an `object` the wall segment is removed, which joins the rooms on either side into
/// one (and an opening to the outside makes them all outdoors). With one, the segment stays, in
/// [`DOORWAY_WALL_STYLE`], and the object (a two-tile door: its lead tile on the west or north
/// side of the wall, its second tile one tile on, across the wall) is placed in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarterDoorwaySpec {
    pub x: usize,
    pub y: usize,
    pub side: DoorwaySide,
    /// The door object's slug, if the doorway has one.
    pub object: Option<String>,
}

impl StarterDoorwaySpec {
    /// Where the doorway's object goes: its lead tile on the far side of the wall from `(x, y)`
    /// (west or north of it), turned so its second tile is `(x, y)`.
    pub fn placement(&self) -> Option<StarterPlacementSpec> {
        let object_slug = self.object.clone()?;
        let (x, y) = (self.x as i32, self.y as i32);
        let (x, y, direction) = match self.side {
            // A door tile one tile on at facing 6 is one tile east.
            DoorwaySide::West => (x - 1, y, 6),
            // At facing 0 it is one tile south.
            DoorwaySide::North => (x, y - 1, 0),
        };
        Some(StarterPlacementSpec {
            object_slug,
            x,
            y,
            level: 1,
            direction,
        })
    }
}

/// Wall style a starter-house [`StarterWindowSpec`] gives the wall segment behind it: a window's
/// (it bounds the rooms on either side and keeps the outdoors out like a plain wall, a Sim does
/// not route across it, and Build Mode's wall tool sells the window on a segment in this style
/// before it demolishes or draws over the segment, as it does a door).
pub const WINDOW_WALL_STYLE: u16 = 22;

/// Object type (definition word 9) of a window or a door: the engine's portals.
pub const PORTAL_OBJECT_TYPE: u16 = 8;

/// The side of its tile a starter-house window's wall is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowSide {
    West,
    North,
    East,
    South,
}

/// One window hung on a wall of the starter house: the object (a group of one lead tile) stands
/// on tile `(x, y)` with the wall on its `side` behind it, facing into the room, and that wall
/// segment takes [`WINDOW_WALL_STYLE`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarterWindowSpec {
    pub x: usize,
    pub y: usize,
    pub side: WindowSide,
    /// The window object's slug.
    pub object: String,
}

impl WindowSide {
    /// The side's name in `starter-house.toml`.
    pub fn name(self) -> &'static str {
        match self {
            Self::West => "west",
            Self::North => "north",
            Self::East => "east",
            Self::South => "south",
        }
    }
}

impl StarterWindowSpec {
    /// Where the window goes: on its tile, facing away from its wall (an object's wall behind it
    /// is south of it at facing 0, west at 2, north at 4 and east at 6).
    pub fn placement(&self) -> StarterPlacementSpec {
        let direction = match self.side {
            WindowSide::South => 0,
            WindowSide::West => 2,
            WindowSide::North => 4,
            WindowSide::East => 6,
        };
        StarterPlacementSpec {
            object_slug: self.object.clone(),
            x: self.x as i32,
            y: self.y as i32,
            level: 1,
            direction,
        }
    }

    /// The wall segment behind the window, as the tile whose west or north edge it is.
    pub fn wall(&self) -> (usize, usize, DoorwaySide) {
        match self.side {
            WindowSide::West => (self.x, self.y, DoorwaySide::West),
            WindowSide::North => (self.x, self.y, DoorwaySide::North),
            WindowSide::East => (self.x + 1, self.y, DoorwaySide::West),
            WindowSide::South => (self.x, self.y + 1, DoorwaySide::North),
        }
    }
}

/// Parsed `starter-house.toml` manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StarterHouseManifest {
    pub house_name: String,
    pub family_name: String,
    pub family_bio: String,
    pub lot_number: i32,
    pub funds: i32,
    pub camera_direction: i16,
    pub roof: String,
    pub rooms: Vec<StarterRoomSpec>,
    pub doorways: Vec<StarterDoorwaySpec>,
    pub windows: Vec<StarterWindowSpec>,
    pub placements: Vec<StarterPlacementSpec>,
    pub sims: Vec<StarterSimSpec>,
}

impl StarterHouseManifest {
    /// Parses `open-pack/starter-house.toml`.
    pub fn parse(source: &str) -> Result<Self> {
        let root = parse_toml(source)?;
        for (key, value) in &root {
            match (key.as_str(), value) {
                ("house", TomlValue::Table(_)) => {}
                ("room" | "doorway" | "window" | "placement" | "sim", TomlValue::Array(_)) => {}
                (other, _) => {
                    return Err(Error::new(format!(
                        "unknown or invalid section '{other}' in starter-house.toml"
                    )));
                }
            }
        }
        let house = match root.get("house") {
            Some(TomlValue::Table(t)) => t,
            _ => return Err(Error::new("starter-house.toml requires a [house] section")),
        };

        let house_name = req_str(house, "name")?;
        let family_name =
            opt_str(house, "family_name").unwrap_or_else(|| "Open Household".to_owned());
        let family_bio = opt_str(house, "family_bio").unwrap_or_default();
        let lot_number = opt_i32(house, "lot_number")?.unwrap_or(1);
        if !(1..=99).contains(&lot_number) {
            return Err(Error::new(format!(
                "[house].lot_number {lot_number} must be in 1..=99"
            )));
        }
        let funds = opt_i32(house, "funds")?.unwrap_or(20_000);
        let camera_direction = opt_i16(house, "camera_direction")?.unwrap_or(0);
        let roof = opt_str(house, "roof").unwrap_or_else(|| "open_shingle".to_owned());

        let mut rooms = Vec::new();
        if let Some(TomlValue::Array(arr)) = root.get("room") {
            for item in arr {
                let TomlValue::Table(t) = item else {
                    return Err(Error::new("[[room]] entries must be tables"));
                };
                let name = opt_str(t, "name").unwrap_or_else(|| "Room".to_owned());
                let x0 = usize::from(req_u16(t, "x0")?);
                let y0 = usize::from(req_u16(t, "y0")?);
                let x1 = usize::from(req_u16(t, "x1")?);
                let y1 = usize::from(req_u16(t, "y1")?);
                if x0 >= x1 || y0 >= y1 || x1 >= 64 || y1 >= 64 {
                    return Err(Error::new(format!(
                        "[[room]] '{name}' bounds ({x0}..{x1}, {y0}..{y1}) outside 0..64"
                    )));
                }
                let floor_id = opt_u16(t, "floor_id")?.unwrap_or(30);
                let wall_pattern = opt_u16(t, "wall_pattern")?.unwrap_or(31);
                let wall_style = opt_u16(t, "wall_style")?.unwrap_or(1);
                let enclose_walls = opt_bool(t, "enclose_walls")?.unwrap_or(true);
                rooms.push(StarterRoomSpec {
                    name,
                    x0,
                    y0,
                    x1,
                    y1,
                    floor_id,
                    wall_pattern,
                    wall_style,
                    enclose_walls,
                });
            }
        }

        let mut doorways = Vec::new();
        if let Some(TomlValue::Array(arr)) = root.get("doorway") {
            for item in arr {
                let TomlValue::Table(t) = item else {
                    return Err(Error::new("[[doorway]] entries must be tables"));
                };
                let x = usize::from(req_u16(t, "x")?);
                let y = usize::from(req_u16(t, "y")?);
                if x >= 64 || y >= 64 {
                    return Err(Error::new(format!("[[doorway]] ({x}, {y}) outside 0..64")));
                }
                let side = match req_str(t, "side")?.as_str() {
                    "west" => DoorwaySide::West,
                    "north" => DoorwaySide::North,
                    other => {
                        return Err(Error::new(format!(
                            "unknown [[doorway]].side '{other}' (expected 'west' or 'north')"
                        )));
                    }
                };
                let object = match t.get("object") {
                    None => None,
                    Some(TomlValue::String(slug)) => Some(slug.clone()),
                    Some(_) => {
                        return Err(Error::new(format!(
                            "[[doorway]] ({x}, {y}).object must be an object's name"
                        )));
                    }
                };
                if object.is_some()
                    && match side {
                        DoorwaySide::West => x == 0,
                        DoorwaySide::North => y == 0,
                    }
                {
                    return Err(Error::new(format!(
                        "[[doorway]] ({x}, {y}) has no tile across its wall for its object"
                    )));
                }
                doorways.push(StarterDoorwaySpec { x, y, side, object });
            }
        }

        let mut windows = Vec::new();
        if let Some(TomlValue::Array(arr)) = root.get("window") {
            for item in arr {
                let TomlValue::Table(t) = item else {
                    return Err(Error::new("[[window]] entries must be tables"));
                };
                let x = usize::from(req_u16(t, "x")?);
                let y = usize::from(req_u16(t, "y")?);
                if x >= 64 || y >= 64 {
                    return Err(Error::new(format!("[[window]] ({x}, {y}) outside 0..64")));
                }
                let side = match req_str(t, "side")?.as_str() {
                    "west" => WindowSide::West,
                    "north" => WindowSide::North,
                    "east" => WindowSide::East,
                    "south" => WindowSide::South,
                    other => {
                        return Err(Error::new(format!(
                            "unknown [[window]].side '{other}' (expected 'west', 'north', \
                             'east' or 'south')"
                        )));
                    }
                };
                if (side == WindowSide::East && x == 63) || (side == WindowSide::South && y == 63) {
                    return Err(Error::new(format!(
                        "[[window]] ({x}, {y}) has no wall on its {} side inside the lot",
                        side.name()
                    )));
                }
                let object = req_str(t, "object")?;
                windows.push(StarterWindowSpec { x, y, side, object });
            }
        }

        let mut placements = Vec::new();
        if let Some(TomlValue::Array(arr)) = root.get("placement") {
            for item in arr {
                let TomlValue::Table(t) = item else {
                    return Err(Error::new("[[placement]] entries must be tables"));
                };
                let object_slug = req_str(t, "object")?;
                let x = opt_i32(t, "x")?.ok_or_else(|| Error::new("[[placement]] requires 'x'"))?;
                let y = opt_i32(t, "y")?.ok_or_else(|| Error::new("[[placement]] requires 'y'"))?;
                if !(0..64).contains(&x) || !(0..64).contains(&y) {
                    return Err(Error::new(format!(
                        "[[placement]] for '{object_slug}' ({x}, {y}) outside 0..64"
                    )));
                }
                let level = opt_i32(t, "level")?.unwrap_or(1);
                if !(1..=2).contains(&level) {
                    return Err(Error::new(format!(
                        "[[placement]] for '{object_slug}' level {level} must be 1 or 2"
                    )));
                }
                let direction = opt_i16(t, "direction")?.unwrap_or(0);
                if !matches!(direction, 0 | 2 | 4 | 6) {
                    return Err(Error::new(format!(
                        "[[placement]] for '{object_slug}' direction {direction} must be an even cardinal facing (0, 2, 4, or 6)"
                    )));
                }
                placements.push(StarterPlacementSpec {
                    object_slug,
                    x,
                    y,
                    level,
                    direction,
                });
            }
        }

        let mut sims = Vec::new();
        let mut seen_sim_guids = std::collections::BTreeSet::new();
        let mut seen_neighbor_ids = std::collections::BTreeSet::new();
        if let Some(TomlValue::Array(arr)) = root.get("sim") {
            for (idx, item) in arr.iter().enumerate() {
                let TomlValue::Table(t) = item else {
                    return Err(Error::new("[[sim]] entries must be tables"));
                };
                let name = req_str(t, "name")?;
                let guid = req_u32(t, "guid")?;
                if !seen_sim_guids.insert(guid) {
                    return Err(Error::new(format!("duplicate [[sim]] guid 0x{guid:08X}")));
                }
                let neighbor_id = opt_i16(t, "neighbor_id")?.unwrap_or((idx + 1) as i16);
                if neighbor_id <= 0 {
                    return Err(Error::new(format!(
                        "[[sim]] '{name}' neighbor_id {neighbor_id} must be positive"
                    )));
                }
                if !seen_neighbor_ids.insert(neighbor_id) {
                    return Err(Error::new(format!(
                        "duplicate [[sim]] neighbor_id {neighbor_id}"
                    )));
                }
                let x = opt_i32(t, "x")?.unwrap_or(28);
                let y = opt_i32(t, "y")?.unwrap_or(28);
                if !(0..64).contains(&x) || !(0..64).contains(&y) {
                    return Err(Error::new(format!(
                        "[[sim]] '{name}' coordinates ({x}, {y}) outside 0..64"
                    )));
                }
                sims.push(StarterSimSpec {
                    name,
                    guid,
                    neighbor_id,
                    x,
                    y,
                    cooking: opt_i16(t, "cooking")?.unwrap_or(200),
                    mechanical: opt_i16(t, "mechanical")?.unwrap_or(200),
                    charisma: opt_i16(t, "charisma")?.unwrap_or(200),
                    neat: opt_i16(t, "neat")?.unwrap_or(500),
                    outgoing: opt_i16(t, "outgoing")?.unwrap_or(500),
                    active: opt_i16(t, "active")?.unwrap_or(500),
                    playful: opt_i16(t, "playful")?.unwrap_or(500),
                    nice: opt_i16(t, "nice")?.unwrap_or(600),
                });
            }
        }
        sims.sort_by_key(|s| s.neighbor_id);
        for (idx, sim) in sims.iter().enumerate() {
            let expected = (idx + 1) as i16;
            if sim.neighbor_id != expected {
                return Err(Error::new(format!(
                    "[[sim]] neighbor_ids must be contiguous 1..={} (expected {expected}, got {})",
                    sims.len(),
                    sim.neighbor_id
                )));
            }
        }

        Ok(Self {
            house_name,
            family_name,
            family_bio,
            lot_number,
            funds,
            camera_direction,
            roof,
            rooms,
            doorways,
            windows,
            placements,
            sims,
        })
    }
}

/// Metadata for a single tile (or the sole tile of a single-tile object) inside [`PlacedObjectInfo`].
#[derive(Debug, Clone)]
pub struct PlacedTileInfo {
    pub name: String,
    pub guid: u32,
    pub attributes: usize,
    pub group: [i32; 3],
    pub is_lead: bool,
}

/// Metadata for a compiled object passed into [`build_starter_house_iff`].
#[derive(Debug, Clone)]
pub struct PlacedObjectInfo {
    pub slug: String,
    pub name: String,
    pub price: u16,
    pub is_multipart: bool,
    /// The object's type (its definition word 9, the master's for a multi-tile object).
    pub object_type: u16,
    pub tiles: Vec<PlacedTileInfo>,
}
