//! Portrait placement plans and objects placed from outside the lot.

use super::*;

/// Resolves the house view's centre tile pick (`0x4a7b58` cut to a tile by
/// `0x433067`: view-rotated `[x, y]`) into the unturned lot fine point that
/// `0x4347f0` clamps at `0x4349e5` (`start_tile`):
///
/// 1. Bounds check (`0x434891` → `0x434cb7`): test `pick` against the
///    rotated lot's interior bounds (`[min_x + 1..=max_x - 1, min_y + 1..=max_y - 1]`,
///    set by `0x4791a6` from the 64-tile turn table `0x407704`).
/// 2. Fallback (`0x43489e` to `0x4348fa`): if outside, replace with the
///    rotated lot's midpoint tile `[(size / 2) + min_x, (size / 2) + min_y]`
///    (byte-wrapping addition, `0x434c85`), converted to tile centre
///    `((t << 4) | 8)` (`0x434c98`).
/// 3. Inverse view turn (`0x4348fd` to `0x43491c`): turn the fine point
///    within the 1024-unit square (`0x47bc1f`) by `(-rotation) & 3`.
///
/// Any sub-tile offset `0..=15` from `0x4a99f9` maps identically after
/// `0x47bc1f` and `>> 4` at `0x4349e5` (`(1023 - ((t << 4) | f)) >> 4 == 63 - t`),
/// so the tile pick determines the start tile losslessly.
pub(crate) fn portrait_start(size: i32, rotation: u8, pick: [i8; 2]) -> Result<[i32; 2], Trap> {
    if size < 1 {
        return Err(Trap::unsupported(format!(
            "a dialog's portrait search on a lot {size} tiles wide: the rotated bounds \
             table (0x4791a6, 0x434f58) requires a positive lot size"
        )));
    }
    if size > FULL && rotation & 3 != 0 {
        return Err(Trap::unsupported(format!(
            "a dialog's portrait search on a lot {size} tiles wide, turned: its corners \
             are past the table of turns (0x434f58)"
        )));
    }
    let far_min = FULL - size;
    let [min_x, min_y] = match rotation & 3 {
        1 => [far_min, 0],
        2 => [far_min, far_min],
        3 => [0, far_min],
        _ => [0, 0],
    };
    let [max_x, max_y] = [min_x + size - 1, min_y + size - 1];
    let [tx, ty] = [i32::from(pick[0]), i32::from(pick[1])];
    let in_bounds = tx > min_x && tx < max_x && ty > min_y && ty < max_y;
    let [a, b] = if in_bounds {
        [(tx << 4) | 8, (ty << 4) | 8]
    } else {
        let half = (size / 2) as u8;
        let fx = i32::from(half.wrapping_add(min_x as u8) as i8);
        let fy = i32::from(half.wrapping_add(min_y as u8) as i8);
        [(fx << 4) | 8, (fy << 4) | 8]
    };
    // 0x47bc1f with square 0x400 (SPAN = 0x3ff) and (-rotation) & 3.
    const SPAN: i32 = 0x3ff;
    Ok(match (4 - i32::from(rotation & 3)) & 3 {
        1 => [SPAN.wrapping_sub(b), a],
        2 => [SPAN.wrapping_sub(a), SPAN.wrapping_sub(b)],
        3 => [b, SPAN.wrapping_sub(a)],
        _ => [a, b],
    })
}

impl Interpreter<'_> {
    /// Plans how `UI Effect`, `Dialog`, and pet portrait creation (`0x4e9652`
    /// → `0x4e96fe`) places its temporary person on the lot.
    ///
    /// - When [`Interpreter::view_centre`] is given, or when every interior
    ///   start lands on the same unique tile, returns [`PortraitPutPlan::Exact`]
    ///   so the caller executes [`Interpreter::put_person`] directly (including
    ///   `function::PLACED`, `WALLS_CHANGED`, `SEAT`, `BEFORE_REMOVAL`,
    ///   `LIGHTS_ROOM`, `FLAGS_2`, `note_room`, and `ensure_indicators`).
    /// - When no tile is found from the view centre (or from every interior
    ///   start), returns [`PortraitPutPlan::NoTile`].
    /// - When `view_centre` is unset and multiple tiles are reachable: uses the
    ///   O(1) tile-independent fast path ([`PortraitPutPlan::FastPlaced`]) when
    ///   no tile-sensitive hook is active, or returns
    ///   [`PortraitPutPlan::Candidates`] so the caller can verify whether all
    ///   reachable tiles produce identical post-removal state.
    pub(crate) fn portrait_put_plan(
        &self,
        world: &mut World,
        id: u16,
        caller: &str,
    ) -> Result<PortraitPutPlan, Fault> {
        let datum = |world: &World, index: usize| {
            datum(world, id, index).map_err(|trap| Fault {
                object: id,
                at: None,
                trap,
            })
        };
        let rules = PORTRAIT_SEARCH_RULES;
        let explicit_start = if let Some(coop) = self.coop {
            // In co-op mode, portrait placement NEVER reads local camera
            // panning (`self.view_centre`). An optional authoritative
            // lot-coordinate `portrait_anchor` searches directly from that lot
            // tile without rotation-dependent un-rotation.
            if let Some([tx, ty]) = coop.borrow().portrait_anchor {
                let size = i32::from(world.size);
                let x = i32::from(tx);
                let y = i32::from(ty);
                if x < 1 || y < 1 || x >= size - 1 || y >= size - 1 {
                    return Err(Fault {
                        object: id,
                        at: None,
                        trap: Trap::invalid(format!(
                            "co-op portrait anchor ({tx}, {ty}) is outside lot bounds 1..{}",
                            size - 1
                        )),
                    });
                }
                Some([(x << 4) | 8, (y << 4) | 8])
            } else {
                None
            }
        } else if let Some(pick) = self.view_centre {
            Some(
                portrait_start(i32::from(world.size), self.view_rotation, pick).map_err(
                    |trap| Fault {
                        object: id,
                        at: None,
                        trap,
                    },
                )?,
            )
        } else {
            None
        };
        let tiles: Vec<[i8; 2]> = match explicit_start {
            Some(from) => {
                let Some(pos) = self.search(world, id, from, 1, rules)? else {
                    return Ok(PortraitPutPlan::NoTile);
                };
                return Ok(PortraitPutPlan::Exact(pos));
            }
            None => {
                let mut copy = world.clone();
                let cells = crate::both_ways::Cells::of(self);
                let probe = Interpreter {
                    asked: None,
                    callbacks_must_be_pure: true,
                    ..cells.on(self)
                };
                let mut ends = match probe.search_from_anywhere(&mut copy, id, 1, rules) {
                    Ok(ends) => ends,
                    Err(fault)
                        if matches!(
                            fault.trap.kind(),
                            crate::fault::TrapKind::Unsupported(msg)
                                if msg.contains(
                                    "while a dialog's portrait searched for a tile from every start"
                                )
                        ) =>
                    {
                        let size = i32::from(world.size);
                        let last = (size - 2).max(1);
                        let mut starts = Vec::new();
                        for x in 1..=last {
                            for y in 1..=last {
                                starts.push([(x << 4) | 8, (y << 4) | 8]);
                            }
                        }
                        let reason = fault
                            .trap
                            .to_string()
                            .replace("a dialog's portrait", caller);
                        return Ok(PortraitPutPlan::Starts { starts, reason });
                    }
                    Err(fault) => return Err(fault),
                };
                if let Some(starts) = ends.remove(&None) {
                    if ends.is_empty() {
                        return Ok(PortraitPutPlan::NoTile);
                    }
                    let listed: Vec<String> = starts
                        .iter()
                        .take(8)
                        .map(|[x, y]| format!("{x},{y}"))
                        .collect();
                    let reason = format!(
                        "{caller} puts a person on a tile searched for from the house view's \
                         centre (0x4e96dd, 0x4347f0, 0x4a677c; `Lot::set_view_centre`), and no \
                         view centre is given, and from {} of the starts ({}{}) no tile is found \
                         while other starts find one: the outcome (placed vs unput removal at \
                         0x4e9706) depends on the missing view centre",
                        starts.len(),
                        listed.join("; "),
                        if starts.len() > 8 { "; ..." } else { "" },
                    );
                    // Because `search_from_anywhere` proved overlap callbacks
                    // are pure for every interior start, one representative
                    // start for `None` plus one per distinct reachable tile
                    // covers every distinct (0x4e96fe vs 0x4e9706) outcome.
                    let mut rep_starts = Vec::with_capacity(1 + ends.len());
                    if let Some(&[x, y]) = starts.first() {
                        rep_starts.push([(i32::from(x) << 4) | 8, (i32::from(y) << 4) | 8]);
                    }
                    for tile_starts in ends.values() {
                        if let Some(&[x, y]) = tile_starts.first() {
                            rep_starts.push([(i32::from(x) << 4) | 8, (i32::from(y) << 4) | 8]);
                        }
                    }
                    return Ok(PortraitPutPlan::Starts {
                        starts: rep_starts,
                        reason,
                    });
                }
                ends.into_keys().flatten().collect()
            }
        };
        if let &[[tx, ty]] = tiles.as_slice() {
            return Ok(PortraitPutPlan::Exact([
                (i32::from(tx) << 4) | 8,
                (i32::from(ty) << 4) | 8,
            ]));
        }
        let has_callback = [
            WALLS_CHANGED,
            function::PLACED,
            BEFORE_REMOVAL,
            SEAT_CHANGED,
            SEAT,
        ]
        .iter()
        .any(|&f| self.function_tree(world, id, f) != 0);
        // 0x433517 -> 0x433612 -> 0x4337d8 walks objects held in the person's
        // slots too, and 0x433366 / 0x4335b9..0x4335cc skips arrival
        // notifications (`placed_from_outside`) when Init already placed the
        // person on the lot, so either case skips the O(1) shortcut and runs
        // full `put_person` on each candidate tile.
        let holds_objects = world
            .objects
            .get(&id)
            .is_some_and(|o| o.slots.iter().any(|slot| slot.object != 0));
        let already_on_lot = capture_raw(world, id)
            .map_err(|trap| Fault {
                object: id,
                at: None,
                trap,
            })?
            .on_lot;
        let takes_head_marker = world.objects.get(&id).is_some_and(|o| {
            o.selected
                || (self.program.expansions & EXPANSION_SUPERSTAR != 0
                    && o.person
                        .as_ref()
                        .is_some_and(|p| p.data.get(81).copied().unwrap_or(0) >= 10))
        });
        let tile_sensitive = has_callback
            || holds_objects
            || already_on_lot
            || takes_head_marker
            || datum(world, data::LIGHTS_ROOM)? != 0
            || datum(world, data::FLAGS_2)? as u16 & 0x400 != 0
            || world.indicators[0] == 0;
        let room_changed = if tile_sensitive {
            true
        } else {
            let mut rooms = BTreeSet::new();
            for &[a, b] in &tiles {
                rooms.insert(find::room(world, a, b, 1).map_err(|trap| Fault {
                    object: id,
                    at: None,
                    trap,
                })?);
            }
            let mut changed = false;
            for room in rooms {
                let mut copy = world.clone();
                if let Some(word) = copy
                    .objects
                    .get_mut(&id)
                    .and_then(|o| o.data.get_mut(data::ROOM))
                {
                    *word = room;
                }
                self.note_room(&mut copy, id).map_err(|trap| Fault {
                    object: id,
                    at: None,
                    trap,
                })?;
                if copy.rooms != world.rooms {
                    changed = true;
                    break;
                }
            }
            changed
        };
        if !room_changed {
            self.placed_from_outside(world, id)?;
            return Ok(PortraitPutPlan::FastPlaced);
        }
        Ok(PortraitPutPlan::Candidates(
            tiles
                .into_iter()
                .map(|[tx, ty]| [(i32::from(tx) << 4) | 8, (i32::from(ty) << 4) | 8])
                .collect(),
        ))
    }

    /// What the interface does when an object comes onto the lot from
    /// outside (0x44752e). If the lot has no indicator objects yet it
    /// creates them ([`Interpreter::ensure_indicators`], 0x445e4a). For a
    /// person it then does more, in this order:
    ///
    /// - the person is the selected Sim: the first indicator goes into its
    ///   head slot ([`Interpreter::mark_selected`], 0x4475d2);
    /// - person word 77 names an object (is above 0): the person has a
    ///   date with it, and the second indicator moves onto its head
    ///   (0x4477fb; taken off the lot first if the person is selected);
    /// - the person is not selected and person word 81 is 10 or more:
    ///   with bit 0x40 of the installed-expansions mask (application field
    ///   +0x66, [`crate::Program::expansions`]), a pooled star marker
    ///   (`STAR_MARKER`, `0xE933_7020`) moves into its head slot
    ///   ([`Interpreter::mark_star`], 0x447a82).
    ///
    /// A person word 77 below 0 names no object and does nothing.
    pub(super) fn placed_from_outside(&self, world: &mut World, id: u16) -> Result<(), Fault> {
        self.ensure_indicators(world)?;
        let Some(object) = world.objects.get(&id) else {
            return Ok(());
        };
        if object.person.is_none() {
            return Ok(());
        }
        let selected = object.selected;
        if selected {
            self.mark_selected(world, id)?;
        }
        let object = world.objects.get(&id).ok_or_else(|| Fault {
            object: id,
            at: None,
            trap: missing(),
        })?;
        let person = object.person.as_ref().ok_or_else(|| Fault {
            object: id,
            at: None,
            trap: Trap::invalid("a person stopped being one".into()),
        })?;
        let word = |index: usize| person.data.get(index).copied().unwrap_or(0);
        let (date, fame) = (word(77), word(81));
        // 0x4477c8..0x447a2d: a person whose word 77 is above 0 has a date
        // with the object of that ID. If the person is selected the second
        // indicator first leaves the lot (virtual function 0x50 with 1);
        // then, if the object exists (0x40743b), the indicator goes onto its
        // head ([`Interpreter::mark_date`]).
        let second = world.indicators[1];
        if second != 0 && date > 0 {
            if selected {
                self.take_off(world, second, true)?;
            }
            if let Some(target) = registered(world, date) {
                self.mark_date(world, target)?;
            }
        }
        if !selected && fame >= 10 {
            self.mark_star(world, id, true)?;
        }
        Ok(())
    }
}
