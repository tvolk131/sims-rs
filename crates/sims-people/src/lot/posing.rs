//! Updating people from the world: dressing them and posing them.

use super::*;

impl People {
    /// Follows `world`: loads the body of each person who appeared or
    /// changed clothes, and forgets people who are gone. A person wears
    /// what their suit picks ([`crate::suit::dress`]). Returns one line
    /// for each person whose body could not be loaded now, or whose suit
    /// could not be followed and who is drawn in their record's clothes
    /// (each is said once, until the person changes again).
    pub fn update(&mut self, world: &World) -> Vec<String> {
        let mut problems = Vec::new();
        self.people
            .retain(|id, _| world.objects.get(id).is_some_and(|o| o.person.is_some()));
        let people = &self.people;
        // A level belongs to the person it faded on, not to their ID.
        self.levels.retain(|id, _| {
            let guid = world.objects.get(id).map(|o| o.guid);
            people.get(id).map(|l| l.key.guid) == guid
        });
        for (&id, object) in &world.objects {
            let Some(person) = &object.person else {
                continue;
            };
            let authoritative = world
                .person_outfits
                .get(&id)
                .filter(|po| person_outfit_is_authoritative(po));
            let written = crate::house::written_rows(world, object.guid);
            if self
                .people
                .get(&id)
                .is_some_and(|l| l.key.matches(object.guid, &written, person, authoritative))
            {
                continue;
            }
            let key = Key::of(object.guid, written, person, authoritative);
            // The model built (again): its meshes take the default detail.
            // One built again for new clothes is tinted again at once with
            // the flags it last drew with (0x5857d1, 0x58d776); a new one
            // is tinted when first drawn.
            let meshes = match self.people.get(&id) {
                Some(was) => {
                    let mut meshes = was.meshes.get();
                    meshes.rebuild(self.mesh_default);
                    meshes
                }
                None => Meshes::new(self.mesh_default),
            };
            let body = self
                .cast
                .residents_in(world, [(id, object.guid, &**person)])
                .and_then(|found| {
                    let resident = found
                        .into_iter()
                        .next()
                        .ok_or_else(|| format!("person {id} is not a person type"))?;
                    let (body, warnings) = match authoritative {
                        Some(po) => Body::load_lenient_live(&self.assets, &resident.skeleton, po)?,
                        None => {
                            let outfit = match self.dress(world, object.guid, person) {
                                Ok(Some(outfit)) => outfit,
                                Ok(None) => resident.outfit,
                                Err(e) => {
                                    problems.push(format!(
                                        "person {id} is drawn in their record's clothes: {e}"
                                    ));
                                    resident.outfit
                                }
                            };
                            Body::load_lenient(&self.assets, &resident.skeleton, &outfit)?
                        }
                    };
                    for warning in warnings {
                        problems.push(format!("person {id}: {warning}"));
                    }
                    Ok((body, resident.skeleton))
                })
                .map_err(|e| format!("person {id} is not drawn: {e}"));
            if let Err(e) = &body {
                problems.push(e.clone());
            }
            let textures_565 = match &body {
                Ok((b, _)) => b
                    .parts
                    .iter()
                    .map(|p| p.texture_name.is_some().then(|| p.texture.expanded_565()))
                    .collect(),
                Err(_) => Vec::new(),
            };
            self.people.insert(
                id,
                Loaded {
                    key,
                    body,
                    textures_565,
                    cached_pose: None,
                    meshes: Cell::new(meshes),
                },
            );
        }
        problems
    }

    /// What `person` (of the type `guid`, read with the rows `world`
    /// wrote, [`Cast::rows_of`]) wears for their suit, or None for suit 0,
    /// whose clothes are the record's (or, for a record that names no
    /// body, the type's default outfit).
    fn dress(
        &mut self,
        world: &World,
        guid: u32,
        person: &Person,
    ) -> Result<Option<Outfit>, String> {
        if person.data.get(SUIT).copied().unwrap_or(0) == 0 {
            return Ok(None);
        }
        let assets = &self.assets;
        let wardrobe = self.wardrobe.get_or_insert_with(|| Wardrobe::of(assets));
        let rows = self.cast.rows_of(world, guid)?;
        let clothes = dress(
            &Clothes::of(person, &rows),
            &person.data,
            &rows,
            self.cast.careers(),
            wardrobe,
        )?;
        Ok(Some(clothes.wear(person, &rows)))
    }

    /// Updates each eligible placed Sim's cached pose (and optionally skins
    /// uncensored parts) in place, populating `self.scratch.ready` and
    /// returning any posing problems. With `sample` false, held bones are
    /// left as they are ([`People::posed_leaving_held_bones`]).
    pub(super) fn refresh_poses(
        &mut self,
        world: &World,
        top: i32,
        skin_parts: bool,
        sample: bool,
    ) -> Vec<String> {
        let mut player =
            Player::with_clips(&self.assets, &self.library, std::mem::take(&mut self.clips));
        self.scratch.ready.clear();
        let mut problems = Vec::new();
        let size = i32::from(world.size);
        if self.hold_bones {
            Self::forget_gone_skins(&mut self.held, world);
        }
        for (&id, animator) in &world.animators {
            let (Some(loaded), Some(object)) = (self.people.get_mut(&id), world.objects.get(&id))
            else {
                continue;
            };
            let Ok((body, skeleton)) = &loaded.body else {
                continue;
            };
            let Some(person) = &object.person else {
                continue;
            };
            let tile = World::tile(object.position).map(i32::from);
            let level = tile[2];
            let [x, y, _] = tile;
            // A draw leaves out what the original's lists do; a caller
            // that only asks for poses gets everyone up to `top`.
            let wanted = if skin_parts {
                person_shown(size, tile, top, person)
            } else {
                level <= top
            };
            if !(0..size).contains(&x) || !(0..size).contains(&y) || !wanted {
                continue;
            }
            let Some(placed) = animator.placed_position() else {
                continue;
            };
            let Some(mut root) = placement(animator) else {
                continue;
            };
            // The terrain lifts a person on every level, as it lifts the
            // floors the renderer draws there (0x592132 adds the altitude
            // whatever the level, sampled at the offset-adjusted position
            // 0x5921f0..0x592261).
            let at = [placed[0], placed[1]];
            let ground = sims_sim::head::ground_height(world, at)
                .map(F32::to_f32)
                .unwrap_or(0.0);
            root.translation.y = ground;
            let ground_bits = ground.to_bits();
            // The scale the body node holds, which the person's tick
            // samples from person data word 85 (0x45cd0b, 0x5a0932): only
            // the drawn parts take it.
            let scale = crate::person::drawn_body_scale(world, id);
            let scale_bits = scale.to_bits();
            let base_layer = world.base_layers.get(&id);
            // Only a filled slot the simulation keeps no playback for
            // needs a clip chosen here: the posture's the base update
            // noted, or, for a layer the load read, the person's own.
            let base = match (&animator.base, base_layer) {
                (Base::Posture | Base::Loaded, None) => {
                    let posture = if animator.base == Base::Posture {
                        animator.posture
                    } else {
                        person.data.first().copied().unwrap_or(0).into()
                    };
                    let definition = world.characters.definition(object.guid);
                    self.cast
                        .base_clip(definition, person, skeleton, posture)
                        .unwrap_or_default()
                }
                _ => String::new(),
            };

            // The bones the skin holds, when they are kept: a new skin
            // starts at rest, and a pose cached from the old one is
            // dropped. A person left out above samples nothing, as 1.91
            // updates only a drawn skin (+0x109).
            let held = if self.hold_bones {
                if Self::held_bones(&mut self.held, world, id, object.guid, &body.skeleton) {
                    loaded.cached_pose = None;
                }
                self.held.get_mut(&id)
            } else {
                None
            };
            // A drawn skin samples its layers once for each state they
            // reach, apart from the render cache: a frame that moves only
            // the ground or the head's turn does not sample them again
            // over their own result. A hidden body is not drawn, so it
            // does not sample (its pose, for what it carries, goes over a
            // copy of the held bones).
            let body_hidden = super::parts::hidden(world, id) || !placed_in_lot_bounds(placed);
            let sampled = held.as_ref().map(|h| {
                h.sampled
                    .as_ref()
                    .is_some_and(|k| k.matches(animator, base_layer, &base))
            });
            let must_sample = sample && sampled == Some(false) && !body_hidden;

            let pose_hit = !must_sample
                && loaded.cached_pose.as_ref().is_some_and(|c| {
                    c.key
                        .matches(animator, placed, ground_bits, scale_bits, base_layer, &base)
                });

            if !pose_hit {
                let posed = match held {
                    Some(held) if must_sample => {
                        let posed = player.pose_held(
                            &mut held.pose,
                            &body.skeleton,
                            animator,
                            base_layer,
                            &base,
                        );
                        if posed.is_ok() {
                            held.sampled = Some(SampleKey::from_state(animator, base_layer, &base));
                        }
                        posed
                    }
                    Some(held) if sampled == Some(true) => {
                        let mut pose = held.pose.clone();
                        pose.turn_head(&body.skeleton, animator.head.turn);
                        Ok(pose)
                    }
                    Some(held) => {
                        let mut copy = held.pose.clone();
                        player.pose_held(&mut copy, &body.skeleton, animator, base_layer, &base)
                    }
                    None => player.pose(&body.skeleton, animator, base_layer, &base),
                };
                match posed {
                    Ok(pose) => {
                        let key = PoseCacheKey::from_state(
                            animator,
                            placed,
                            ground_bits,
                            scale_bits,
                            base_layer,
                            &base,
                        );
                        let bones = pose.world(&body.skeleton, root);
                        if let Some(cached) = &mut loaded.cached_pose {
                            cached.key = key;
                            cached.root = root;
                            cached.scale = scale;
                            cached.bones = bones;
                            cached.skinned_ready = false;
                        } else {
                            loaded.cached_pose = Some(CachedPose {
                                key,
                                root,
                                scale,
                                bones,
                                skinned_parts: Vec::new(),
                                skinned_ready: false,
                            });
                        }
                    }
                    Err(e) => {
                        loaded.cached_pose = None;
                        problems.push(format!("person {id} is not posed: {e}"));
                        continue;
                    }
                }
            }

            if skin_parts
                && let Some(cached) = &mut loaded.cached_pose
                && !cached.skinned_ready
            {
                let uncensored = body.parts.iter().filter(|p| p.censor == 0).count();
                if cached.skinned_parts.len() < uncensored {
                    cached.skinned_parts.resize_with(uncensored, || Skinned {
                        positions: Vec::new(),
                        normals: Vec::new(),
                    });
                } else {
                    cached.skinned_parts.truncate(uncensored);
                }
                for (part, out) in body
                    .parts
                    .iter()
                    .filter(|p| p.censor == 0)
                    .zip(&mut cached.skinned_parts)
                {
                    skin_into(part, &cached.bones, out);
                    crate::person::scale_body(&mut out.positions, cached.root.translation, scale);
                }
                cached.skinned_ready = true;
            }
            self.scratch.ready.push((id, level));
        }
        self.clips = player.into_clips();
        problems
    }

    /// Each placed person whose body is loaded, posed as the world has
    /// them now, in object ID order. A person on a level above `top`, or
    /// whose object is off the lot, is left out. Call [`People::update`] first, so new people are loaded.
    pub fn posed(&mut self, world: &World, top: i32) -> (Vec<Posed<'_>>, Vec<String>) {
        self.posed_with(world, top, true)
    }

    /// [`People::posed`], but with [`People::hold_bones`] on no skin
    /// samples its layers: each pose that would goes over a copy of the
    /// held bones. For a caller that shows a person apart from the lot's
    /// draw (a portrait), so that it cannot move bones the lot has not
    /// drawn. With holding off it is [`People::posed`].
    pub fn posed_leaving_held_bones(
        &mut self,
        world: &World,
        top: i32,
    ) -> (Vec<Posed<'_>>, Vec<String>) {
        self.posed_with(world, top, false)
    }

    fn posed_with(
        &mut self,
        world: &World,
        top: i32,
        sample: bool,
    ) -> (Vec<Posed<'_>>, Vec<String>) {
        let problems = self.refresh_poses(world, top, false, sample);
        let mut posed = Vec::with_capacity(self.scratch.ready.len());
        for &(id, level) in &self.scratch.ready {
            if let Some(loaded) = self.people.get(&id)
                && let Ok((body, _)) = &loaded.body
                && let Some(cached) = &loaded.cached_pose
            {
                posed.push(Posed {
                    id,
                    level,
                    root: cached.root,
                    bones: cached.bones.clone(),
                    body,
                });
            }
        }
        (posed, problems)
    }
}

impl People {
    /// Whether each person's skin keeps its bones from frame to frame, as
    /// 1.91's does ([`People::set_hold_bones`]).
    pub fn hold_bones(&self) -> bool {
        self.hold_bones
    }

    /// Sets whether each person's skin keeps its bones from frame to
    /// frame ([`Player::pose_held`]). On, a bone no layer writes
    /// keeps the pose the last layer to write it left, and a blending bone
    /// at a partial weight blends from it; each skin starts at rest. Off
    /// (the default), every frame is posed over the rest pose, as on a
    /// skin just made.
    ///
    /// The bones a skin holds depend on every frame it was posed for, as
    /// 1.91 samples a skin only when it draws it. A caller should turn
    /// this on only where it poses people on every frame it draws: a
    /// replay that runs updates without drawing them holds the bones of
    /// the last frame it drew instead. Changing it starts every skin again
    /// and drops the cached poses.
    ///
    /// While it is on, a skin starts again at rest for a person not posed
    /// before, a person whose object changed type or skeleton, and a
    /// person whose skin the simulation made again (the bones it notes as
    /// translated since the skin was made, [`World::translated_bones`],
    /// lost one). New clothes keep the bones.
    pub fn set_hold_bones(&mut self, on: bool) {
        if self.hold_bones == on {
            return;
        }
        self.hold_bones = on;
        self.held.clear();
        for loaded in self.people.values_mut() {
            loaded.cached_pose = None;
        }
    }
}

/// Native `cTSPerson` horizontal visibility bound (`0x590b9f`, `0x590bb6`,
/// `0x590dc0`): both offset-adjusted horizontal coordinates (`position + offset`)
/// must be `>= 0.0` (and not NaN) for the person's body to draw.
pub(super) fn placed_in_lot_bounds(placed: [F32; 3]) -> bool {
    placed[0].to_f32() >= 0.0 && placed[1].to_f32() >= 0.0
}
