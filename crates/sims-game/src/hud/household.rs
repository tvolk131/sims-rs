//! The household the panel shows, its relationship signs and the live selection.

use super::*;

impl Hud {
    /// What the panel shows of `world`: the household with what the next
    /// level of each one's career needs, zoning-aware family friends
    /// (`0x4cfcdb`), and, while the relationship panel is open, the people
    /// the selected Sim knows (read only then: the lookup goes through
    /// every neighborhood record), or while the house panel shows (the
    /// strip open on it), the house's ratings.
    pub fn snapshot(&self, world: &World, residential: bool) -> Snapshot {
        self.for_panel(
            self.household(world, residential, None)
                .with_fame(world, &self.known, &self.fame),
            world,
        )
    }

    /// True if a help/info balloon or tooltip is currently open or fading on
    /// screen.
    pub(crate) fn has_visible_balloon(&self) -> bool {
        self.last_balloon.is_some()
            || self.items.iter().any(|item| {
                matches!(
                    item.kind,
                    hud::Kind::Balloon(_)
                        | hud::Kind::OptionsBalloon(_)
                        | hud::Kind::OptionsTooltip(_)
                )
            })
    }

    /// Takes the exact clipped write bounds recorded by `Frame` during the
    /// most recent [`Hud::draw_for_lot_at_with_selection`] call, or `None` if
    /// the frame did not complete tracked drawing (requiring a full restore).
    pub(crate) fn take_last_color_dirty_rects(&mut self) -> Option<Vec<[i32; 4]>> {
        self.last_color_dirty_rects.take()
    }

    #[cfg(test)]
    pub(crate) fn set_superstar_fame_for_test(&mut self, fame: Fame) {
        self.known.superstar = true;
        self.fame = fame;
    }

    /// The active household's live member roster (`0x4e97dc`): reads the
    /// family named by global 9 from `world.families` when families are
    /// loaded, falling back to the neighborhood roster opened from disk.
    /// Global 9 at 0 names the family numbered 0 (0x428041 at
    /// 0x42827c..0x42830d), which a solo traveler leads
    /// (0x4f1c87..0x4f1cec).
    pub(super) fn members<'a>(&'a self, world: &'a World) -> &'a [u32] {
        if world.families.is_empty() {
            return &self.members;
        }
        let id = i32::from(world.globals.get(9).copied().unwrap_or(0));
        world
            .families
            .iter()
            .find(|f| f.id == id)
            .map_or(&[], |f| f.members.as_slice())
    }

    /// Household resident object IDs in roster order (`Snapshot::residents`),
    /// the order the next Sim (0x445501) cycles through: Space and `n`
    /// (0x48de56) and the open pie's Space (`0x51ba2d`).
    pub fn resident_object_ids(&self, world: &World) -> Vec<u16> {
        Snapshot::read(world, self.members(world))
            .residents
            .into_iter()
            .map(|r| r.object)
            .collect()
    }

    /// The household with zoning-aware family friends, career needs/grades,
    /// and the Superstar pack flag. When `selected_override` is `Some`,
    /// overrides `selected` and `selected_guid` in-place without cloning `World`.
    ///
    /// Expensive Superstar `friend_star_power` scans are deferred to
    /// [`Hud::for_panel`] so non-Fame frames avoid scanning all neighbors.
    pub(super) fn household(
        &self,
        world: &World,
        residential: bool,
        selected_override: Option<Option<u16>>,
    ) -> Snapshot {
        let mut snap = Snapshot::read(world, self.members(world));
        if let Some(sel) = selected_override {
            let selected_obj =
                sel.and_then(|id| world.objects.get(&id).filter(|o| o.person.is_some()));
            snap.selected = selected_obj.map(|o| o.id);
            snap.selected_guid = selected_obj.map(|o| o.guid);
        }
        snap.superstar = self.known.superstar;
        snap.emergency_active |= self.emergency_override;
        snap.with_idle_speed(self.effective_idle_speed(world))
            .with_zoning(world, residential, self.known.friendship)
            .with_careers(&self.careers)
    }

    /// Returns the frozen `last_live_snapshot` during `DoModal` (or computes
    /// `fallback` if none has been captured yet). If the Job tab was opened
    /// after the snapshot was captured (e.g. switched from Needs right before a
    /// modal opened), enriches the frozen selected resident's Fame fields once.
    pub(super) fn held_live_snapshot(
        &mut self,
        world: &World,
        fallback: impl FnOnce(&Self) -> Snapshot,
    ) -> Snapshot {
        if let Some(mut held) = self.last_live_snapshot.take() {
            // Signal `0x108` (`0x4f68a4` -> `0x4ce81c`) updates `iface+0x64`
            // synchronously even while `DoModal` holds the live panel refresh.
            held.emergency_active = !world.fires.is_empty() || self.emergency_override;
            if self.controls.panel == Some(UiPanel::Job) && !self.last_live_snapshot_has_fame {
                held = held.with_selected_fame(world, &self.known, &self.fame);
                self.last_live_snapshot_has_fame = true;
            }
            let out = held.clone();
            self.last_live_snapshot = Some(held);
            out
        } else {
            fallback(self)
        }
    }

    /// `snapshot` with what the open panel reads besides.
    pub(super) fn for_panel(&self, snapshot: Snapshot, world: &World) -> Snapshot {
        match self.controls.panel {
            Some(UiPanel::Job) => snapshot.with_selected_fame(world, &self.known, &self.fame),
            Some(UiPanel::Relationships) => snapshot
                .with_relations(world, self.members(world), &self.known)
                .with_relation_surnames(|fam_id| {
                    self.families.get(&fam_id).map(|info| info.name.as_str())
                }),
            Some(UiPanel::Gifts) if self.controls.expanded => {
                snapshot.with_inventory(world, |guid| {
                    self.buy_catalog
                        .as_ref()
                        .map(|cat| cat.display_for_object(guid).1)
                        .unwrap_or_default()
                })
            }
            Some(UiPanel::House) if self.controls.expanded && snapshot.residential => {
                snapshot.with_house(world, &self.house, &self.kinds)
            }
            _ => snapshot,
        }
    }

    /// The live panel's need histories and bars, for tests.
    #[cfg(test)]
    pub(crate) fn needs_trend(&self) -> &NeedsTrend {
        &self.needs_trend
    }

    /// The HUD's artwork, for tests that add a bitmap.
    #[cfg(test)]
    pub(crate) fn art_mut(&mut self) -> &mut Art {
        &mut self.art
    }

    /// The HUD's balloon texts, for tests that supply synthetic tables.
    #[cfg(test)]
    pub(crate) fn texts_mut(&mut self) -> &mut Texts {
        &mut self.texts
    }

    /// The HUD's cached faces/names/bios, for tests that supply synthetic people.
    #[cfg(test)]
    pub(crate) fn faces_mut(&mut self) -> &mut Faces {
        &mut self.faces
    }

    /// The HUD's acquaintance registry, for tests that add synthetic neighbors.
    #[cfg(test)]
    pub(crate) fn known_mut(&mut self) -> &mut Acquaintances {
        &mut self.known
    }

    pub(super) fn relation_sign_for(
        &self,
        world: &World,
        relation: &sims_ui::household::Relation,
    ) -> Option<(u32, i16)> {
        let full_name = balloon::format_relation_full_name(
            self.faces.name(relation.guid).unwrap_or_default(),
            &relation.surname,
        );
        if full_name.is_empty() {
            return None;
        }
        let data = sims_ui::household::person_data_for_guid(world, relation.guid)?;
        if data.get(sims_ui::household::ZODIAC).copied() != Some(0) {
            return None;
        }
        let sign = sims_ui::household::nearest_zodiac_sign(|n| data.get(n).copied().unwrap_or(0));
        Some((relation.guid, i16::from(sign)))
    }

    /// Pins the Relationships card balloon captured before `DoModal` so a
    /// viewport resize while modal cannot rebind or hide the held balloon.
    pub(super) fn pin_modal_held_relation(&mut self) {
        let Some(held) = self.modal_held_relation.as_ref() else {
            return;
        };
        if !self.controls.expanded
            || self.controls.mode != Mode::Live
            || self.controls.panel != Some(UiPanel::Relationships)
            || !matches!(self.controls.help, Some(Help::Relation(_)))
        {
            return;
        }
        let mut pinned = false;
        let mut strip_owner = None;
        for item in &mut self.items {
            if item.kind == hud::Kind::Stretched(hud::id::STRIP) {
                strip_owner = Some(item.rect);
            }
            match &mut item.kind {
                hud::Kind::Relation { relation, lit } => {
                    *lit = relation.guid == held.guid
                        || self
                            .controls
                            .pointer
                            .is_some_and(|[px, py]| item.rect.contains(px, py));
                }
                hud::Kind::RelationHelp { relation, .. } => {
                    *relation = held.clone();
                    pinned = true;
                }
                _ => {}
            }
        }
        if !pinned && let Some(owner) = strip_owner {
            self.items.push(Item {
                rect: owner,
                kind: hud::Kind::RelationHelp {
                    relation: held.clone(),
                    owner,
                },
                command: None,
            });
        }
    }

    /// Commits clamped Relationships/Interests pages (`0x51db4b`, `0x51e1cc`)
    /// and dismisses any open balloon that became invalid for the current
    /// selection (such as a missing Relationships card slot or a mismatched
    /// zodiac sign) when not held by `cGZWinMgr::DoModal`.
    pub(crate) fn sync_live_selection_refresh(
        &mut self,
        world: &World,
        residential: bool,
        view_size: [i32; 2],
    ) {
        if self.do_modal_held() || !self.controls.expanded || self.controls.mode != Mode::Live {
            return;
        }
        let household = self.household(world, residential, self.drawn_selection);
        let snapshot = self.for_panel(household, world);
        hud::clamp_pages(&mut self.controls, &snapshot, view_size);
        let relation_slot = match self.controls.help {
            Some(Help::Relation(slot)) => Some(
                hud::visible_relations(&snapshot, &self.controls, view_size)
                    .2
                    .get(usize::from(slot))
                    .copied()
                    .cloned(),
            ),
            _ => None,
        };
        let relation_slot_missing = matches!(relation_slot, Some(None));
        if let Some(help) = self.controls.help
            && (!hud::help_stays_open(help, &snapshot, self.controls.panel)
                || relation_slot_missing)
        {
            self.controls.help = None;
            self.job_help = None;
            self.modal_held_relation = None;
            self.close_balloon_fade();
            self.play(WHOOSH);
        } else if let Some(Some(relation)) = relation_slot {
            self.modal_held_relation = Some(relation);
        }
    }

    /// Consumes the Relationships card zodiac write resolved directly from the
    /// hit layout during [`Hud::press`].
    pub(crate) fn take_pressed_relation_sign(&mut self) -> Option<(u32, i16)> {
        self.pressed_relation_sign.take()
    }

    /// The Relationships card balloon's zodiac-sign write hook (`0x528bdd` ->
    /// `0x528c9c`): when a Relationships card balloon is open on the live strip,
    /// returns `(guid, sign)` for the open card's neighbor when its `0x4e9af8`
    /// full name is non-empty and its `0x4ea662` person or neighbor-record
    /// `data[70]` is still `0`.
    pub fn relation_sign_to_save(
        &self,
        world: &World,
        residential: bool,
        view_size: [i32; 2],
    ) -> Option<(u32, i16)> {
        if !self.controls.expanded
            || self.controls.mode != Mode::Live
            || self.controls.panel != Some(UiPanel::Relationships)
        {
            return None;
        }
        let Help::Relation(slot) = self.controls.help? else {
            return None;
        };
        let household = self.household(world, residential, self.drawn_selection);
        let snapshot = self.for_panel(household, world);
        let (_, _, visible) = hud::visible_relations(&snapshot, &self.controls, view_size);
        let relation = *visible.get(usize::from(slot))?;
        self.relation_sign_for(world, relation)
    }

    pub(super) fn laid_out_view_size(&self) -> [i32; 2] {
        self.items
            .iter()
            .find(|i| i.kind == hud::Kind::Stretched(hud::id::STRIP))
            .map_or([800, 600], |i| {
                [
                    i.rect.x.saturating_add(i.rect.width),
                    i.rect.y.saturating_add(i.rect.height),
                ]
            })
    }
}
