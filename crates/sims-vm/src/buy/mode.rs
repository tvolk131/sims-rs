//! Switching the panel mode and updating the come-and-see marker.

use super::*;

impl Interpreter<'_> {
    /// Switches the simulation's active UI mode (`0x4cea5d` + `0x4ce44f`).
    ///
    /// Transitioning from a non-Live mode back to [`PanelMode::Live`] runs
    /// [`Interpreter::go_live`] (`0x416534`: marks all rooms uncounted,
    /// updates lot statistics, and sets global 19 to 0). Entering Buy, Build,
    /// Options, or Camera writes global 19 directly (`0x4ce44f`).
    pub fn set_mode(&self, world: &mut World, mode: PanelMode) -> Result<(), Fault> {
        let current = panel_mode(world);
        if mode == PanelMode::Live && current != PanelMode::Live {
            return self.go_live(world);
        }
        let target = mode_global(mode);
        let len = world.globals.len();
        let slot = world.globals.get_mut(MODE_GLOBAL).ok_or_else(|| Fault {
            object: 0,
            at: None,
            trap: Trap::invalid(format!("global {MODE_GLOBAL} out of range ({len} globals)")),
        })?;
        *slot = target;
        Ok(())
    }

    /// Spawns or repositions `"comeandsee"` (`0xf3aaa62f`) markers for newly
    /// bought / moved objects when leaving Buy or Build Mode back to Live Mode
    /// (`0x4cea5d` → `0x4ceac2` → `0x40726a`).
    pub fn update_comeandsee(&self, world: &mut World) -> Result<(), Fault> {
        if self.catalog.object(COMEANDSEE_GUID).is_none() {
            return Ok(());
        }
        let lot = world.globals.get(10).copied().unwrap_or(0);
        let zoning = if lot == 0 {
            1
        } else {
            self.program.zoning.get(&lot).copied().unwrap_or(0)
        };
        // 0x407299..0x4072e7: skip Downtown (21..=30), Studio (81..=89),
        // Vacation (40..=49), and Magic (zoning == 2).
        if (21..=30).contains(&lot)
            || (81..=89).contains(&lot)
            || (40..=49).contains(&lot)
            || zoning == 2
        {
            return Ok(());
        }
        let cur_hour = world.globals.first().copied().unwrap_or(0);
        let cur_day = world.globals.get(1).copied().unwrap_or(0);
        let cur_min = world.globals.get(5).copied().unwrap_or(0);
        let cur_month = world.globals.get(7).copied().unwrap_or(0);
        let cur_year = world.globals.get(8).copied().unwrap_or(0);
        // 0x4072ed: walk the object registry linked list (`[registry + 0x30]`
        // / `[obj + 0xe0]`, mirrored in `world.order` newest-first).
        let ids: Vec<u16> = world.order.clone();
        for id in ids {
            let Some(obj) = world.objects.get(&id) else {
                continue;
            };
            if !on_lot([obj.position[0], obj.position[1]]) {
                continue;
            }
            // 0x40731e (`[obj + 0x8e] == 0`, data[34]) and 0x40732c
            // (`[obj + 0x5b] & 0x40 == 0`, data[8] & 0x4000).
            if obj.data.get(34).copied().unwrap_or(0) != 0 {
                continue;
            }
            if (obj.data.get(8).copied().unwrap_or(0) as u16 & 0x4000) != 0 {
                continue;
            }
            // 0x407351..0x40735f: only process the lead tile of multi-tile objects.
            if obj.multipart.as_ref().is_some_and(|m| m.parent != 0) {
                continue;
            }
            let fail = |trap| Fault {
                object: id,
                at: None,
                trap,
            };
            let words = self.words(world, id).map_err(fail)?;
            if words[word::TYPE] != 4 {
                continue;
            }
            // 0x407365 → 0x4074df: check whether `id` already owns a comeandsee
            // marker via its relationship table (`row.values[0] > 0`).
            let existing = world.objects.get(&id).and_then(|o| {
                o.relationships.iter().find_map(|row| {
                    if row.present == 0 || row.values.first().copied().unwrap_or(0) <= 0 {
                        return None;
                    }
                    let target = u16::try_from(row.target).ok()?;
                    world
                        .objects
                        .get(&target)
                        .filter(|t| t.guid == COMEANDSEE_GUID)
                        .map(|_| target)
                })
            });
            let helper = if let Some(helper) = existing {
                helper
            } else {
                // 0x407374 → 0x43520d: age in sim-minutes must be 0 (bought at
                // the current clock minute) and lot must be residential (`0x40745f`).
                let Some(o) = world.objects.get(&id) else {
                    continue;
                };
                let age_zero = o.data.get(21).copied().unwrap_or(0) == cur_min
                    && o.data.get(24).copied().unwrap_or(0) == cur_hour
                    && o.data.get(45).copied().unwrap_or(0) == cur_year
                    && o.data.get(46).copied().unwrap_or(0) == cur_month
                    && o.data.get(47).copied().unwrap_or(0) == cur_day;
                if !age_zero || zoning != 1 {
                    continue;
                }
                let helper = self.create(world, COMEANDSEE_GUID)?;
                // 0x4073bb (`0x464fe2`) + 0x4073cb (`0x4650c3`): set relationship
                // `(id -> helper)[0] = 1`.
                if let Some(o) = world.objects.get_mut(&id) {
                    let key = i32::from(helper);
                    if let Some(row) = o
                        .relationships
                        .iter_mut()
                        .find(|r| r.present != 0 && r.target == key)
                    {
                        row.values.resize(1, 0);
                        row.values[0] = 1;
                    } else {
                        o.relationships
                            .push(sims_formats::saved_objects::Relationship {
                                present: 1,
                                target: key,
                                values: vec![1],
                            });
                    }
                }
                helper
            };
            // 0x4073d5 → 0x4071a3: average fine `(x, y)` across all group tiles.
            let parts = if world
                .objects
                .get(&id)
                .is_some_and(|o| o.multipart.is_some())
            {
                self.parts(world, id).map_err(fail)?
            } else {
                vec![id]
            };
            let mut sum_x = 0i64;
            let mut sum_y = 0i64;
            let mut count = 0i64;
            for part in parts {
                if let Some(o) = world.objects.get(&part) {
                    sum_x += i64::from(o.position[0]);
                    sum_y += i64::from(o.position[1]);
                    count += 1;
                }
            }
            let Some(o) = world.objects.get(&id) else {
                continue;
            };
            let level = o.position[2];
            let target_pos = if count > 0 {
                [(sum_x / count) as i32, (sum_y / count) as i32]
            } else {
                [o.position[0], o.position[1]]
            };
            let needs_place = world.objects.get(&helper).is_some_and(|h| {
                !on_lot([h.position[0], h.position[1]])
                    || h.position != [target_pos[0], target_pos[1], level]
            });
            if needs_place {
                self.put(
                    world,
                    helper,
                    Place {
                        on_lot: true,
                        position: target_pos,
                        container: None,
                        slot: -1,
                        level,
                    },
                    true,
                )?;
            }
        }
        Ok(())
    }
}
