//! The placement cursor and what stands on a tile.

use super::*;

/// Walks an object and everything linked below it, slot by slot, slot 0
/// included (0x43f364, 0x43f379). The next object is read after the
/// caller has dealt with the current one.
pub(crate) struct Cursor {
    root: u16,
    pub(super) current: Option<u16>,
    /// Objects already visited across the entire walk so cyclic slot-0 or
    /// container links (`A <-> B`) return an error instead of looping forever.
    visited: BTreeSet<u16>,
}

impl Cursor {
    pub(super) fn from_root(root: Option<u16>) -> Cursor {
        let mut visited = BTreeSet::new();
        if let Some(r) = root {
            visited.insert(r);
        }
        Cursor {
            root: root.unwrap_or(0),
            current: root,
            visited,
        }
    }

    /// A walk of the objects on a tile, as 0x43f331 starts it from a
    /// three-byte location (column, row, level; 0x432500): none for a tile
    /// outside the lot's size (lot +0x10) or off levels 1 and 2.
    pub(crate) fn on_tile(world: &World, at: [i8; 3]) -> Cursor {
        let size = i32::from(world.size);
        let inside = |n: i8| n >= 0 && i32::from(n) < size;
        let root = if inside(at[0]) && inside(at[1]) && (1..=2).contains(&at[2]) {
            head(world, at)
        } else {
            None
        };
        Cursor::from_root(root)
    }

    /// The object the walk is at; None when it has ended.
    pub(crate) fn current(&self) -> Option<u16> {
        self.current
    }

    /// Moves to the next object (0x43f379), reading the links as they are
    /// now.
    pub(crate) fn advance(&mut self, world: &World) -> Result<(), Trap> {
        let Some(mut node) = self.current else {
            return Ok(());
        };
        let mut from = 0;
        let mut ascended = BTreeSet::new();
        loop {
            if !ascended.insert(node) {
                return Err(Trap::invalid("the objects on a tile link in a loop".into()));
            }
            let object = world.objects.get(&node).ok_or_else(missing)?;
            for entry in object.slots.iter().skip(from) {
                if let Some(child) = registered(world, entry.object) {
                    if !self.visited.insert(child) {
                        return Err(Trap::invalid("the objects on a tile link in a loop".into()));
                    }
                    self.current = Some(child);
                    return Ok(());
                }
            }
            self.current = None;
            if node == self.root {
                return Ok(());
            }
            let before = registered(world, datum(world, node, data::BEFORE)?)
                .ok_or_else(|| Trap::invalid(format!("object {node} is linked from no object")))?;
            from = usize::try_from(i32::from(datum(world, node, data::SLOT)?) + 1)
                .map_err(|_| Trap::invalid(format!("object {node} is linked from no slot")))?;
            node = before;
        }
    }
}

/// Whether an object stands on the lot (0x432595): it takes the object's
/// place ([`capture`], 0x4325b5, which can change its slot word), whose
/// flag 0x4325b5 sets from 0x422632 on the object's own position, tested
/// against the lot's size ([`off_lot`]), not the arrays' 64 tiles of
/// [`on_lot`].
pub(crate) fn stands_on_lot(world: &mut World, id: u16) -> Result<bool, Trap> {
    capture(world, id)?;
    let [first, second, _] = position(world, id)?;
    Ok(!off_lot(world, [first, second]))
}

/// The objects standing on a tile, with everything they hold, in the
/// order the lot links them (0x43f331, 0x43f379). The tile is given as
/// the lot's rooms list it: column, row and level.
pub(crate) fn standing_on(world: &World, at: [u8; 3]) -> Result<Vec<u16>, Trap> {
    let Some(root) = head(world, [at[0] as i8, at[1] as i8, at[2] as i8]) else {
        return Ok(Vec::new());
    };
    let mut cursor = Cursor::from_root(Some(root));
    let mut chain = Vec::new();
    while let Some(current) = cursor.current {
        if chain.contains(&current) {
            return Err(Trap::invalid("the objects on a tile link in a loop".into()));
        }
        chain.push(current);
        cursor.advance(world)?;
    }
    Ok(chain)
}

/// The first object on a tile inside the lot's size, for scripts (Set To
/// Next mode 9).
pub(crate) fn first_on(world: &World, at: [i32; 2], level: i8) -> Option<u16> {
    let size = i32::from(world.size);
    if !(0..size.min(FULL)).contains(&at[0]) || !(0..size.min(FULL)).contains(&at[1]) {
        return None;
    }
    head(world, [at[0] as i8, at[1] as i8, level])
}

/// The first object on a point's tile that is not passed over (0x43244d),
/// the point given as the lot links objects (the first coordinate,
/// object +0xf8, first). The tile's first object (0x43248a, 0x432500:
/// none outside the lot's size or off levels 1 and 2), then each next
/// one on the tile (slot 0, 0x432823), is passed over when its data word
/// 8 has bit 2 set and bit 1 clear, or bit 2 clear and bit 4 set.
pub(crate) fn first_kept_on(world: &World, at: [i32; 2], level: i32) -> Result<Option<u16>, Trap> {
    let size = i32::from(world.size);
    let column = i32::from((at[0] >> 4) as i8);
    let row = i32::from((at[1] >> 4) as i8);
    if !(0..size).contains(&column) || !(0..size).contains(&row) {
        return Ok(None);
    }
    let mut next = read_head(world, at, level);
    let mut seen = BTreeSet::new();
    while let Some(id) = next {
        if !seen.insert(id) {
            return Err(Trap::invalid("the objects on a tile link in a loop".into()));
        }
        let flags = datum(world, id, data::FLAGS)?;
        let passed = if flags & 4 != 0 {
            flags & 2 == 0
        } else {
            flags & 0x10 != 0
        };
        if !passed {
            return Ok(Some(id));
        }
        next = slot(world, id, 0)?;
    }
    Ok(None)
}

/// The objects on the tile an object stands on, with everything they
/// hold, in the order the lot links them, for scripts (Set To Next mode
/// 8). None if the object is linked from no tile inside the lot's size.
pub(crate) fn on_tile(world: &World, id: u16) -> Result<Option<Vec<u16>>, Trap> {
    let mut root = id;
    let mut seen = BTreeSet::new();
    while let Some(before) = registered(world, datum(world, root, data::BEFORE)?) {
        if !seen.insert(root) {
            return Err(Trap::invalid("the objects on a tile link in a loop".into()));
        }
        root = before;
    }
    let at = tile(position(world, root)?);
    if first_on(world, [i32::from(at[0]), i32::from(at[1])], at[2]) != Some(root) {
        return Ok(None);
    }
    let mut cursor = Cursor::from_root(Some(root));
    let mut chain = Vec::new();
    while let Some(current) = cursor.current {
        if chain.contains(&current) {
            return Err(Trap::invalid("the objects on a tile link in a loop".into()));
        }
        chain.push(current);
        cursor.advance(world)?;
    }
    Ok(Some(chain))
}

/// An object's footprint as the lot stores it (0x433d16, 0x43519f): the
/// least first and second coordinates, then the greatest. A person is 6
/// wide, or nothing when person data word 68 or 84 has bit 0 set. Any
/// other object is as wide as its definition says, 16 if that is 0. Each
/// side then moves in by the definition's inset for it, turned to the
/// object's facing.
pub(super) fn footprint(
    position: [i32; 3],
    words: &[i16; DEFINITION_WORDS],
    facing: i16,
    person: Option<&[i16]>,
) -> Result<[i32; 4], Trap> {
    let field = |index: usize| -> Result<u16, Trap> {
        match person {
            None => Ok(0),
            Some(data) => data
                .get(index)
                .map(|&word| word as u16)
                .ok_or_else(|| Trap::invalid(format!("a person has no data word {index}"))),
        }
    };
    let width = if person.is_some() {
        if (field(68)? | field(84)?) & 1 != 0 {
            0
        } else {
            6
        }
    } else if words[word::SIZE] == 0 {
        16
    } else {
        i32::from(words[word::SIZE])
    };
    let half = width / 2;
    // The old prototype's order: greatest second coordinate, greatest
    // first, least second, least first.
    let (a, b) = (position[1], position[0]);
    let mut bounds = [a + half, b + half, a - half, b - half];
    let extension = if person.is_some() && facing & 1 == 0 {
        field(73)?
    } else {
        0
    };
    let mask = words[word::INSETS] as u16;
    // 0x433d8e to 0x433d97: with no insets or person extension, the
    // facing-dependent rotation is skipped completely.
    if mask == 0 && extension == 0 {
        return Ok([bounds[3], bounds[2], bounds[1], bounds[0]]);
    }
    // 0x433e02 to 0x433e46: `i = (8 - facing) / 2` indexes `inset[i % 4]`
    // through `inset[(i + 3) % 4]`. Facing above 9 yields a negative `i`
    // and would index before the stack array in the original.
    let i = (8 - i32::from(facing)) / 2;
    if i < 0 {
        return Err(Trap::unsupported(format!(
            "the footprint of an object facing {facing}"
        )));
    }
    let inset: [i32; 4] = std::array::from_fn(|i| {
        i32::from((mask >> (i * 4)) & 15) - i32::from((extension >> (i * 4)) & 15)
    });
    let i = (i as usize) % 4;
    bounds[2] += inset[i];
    bounds[1] -= inset[(i + 1) % 4];
    bounds[0] -= inset[(i + 2) % 4];
    bounds[3] += inset[(i + 3) % 4];
    Ok([bounds[3], bounds[2], bounds[1], bounds[0]])
}
