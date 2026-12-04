//! Drawing people on the lot and as pie heads.

use super::*;

impl People {
    /// Renders `person`'s pie-menu 3D head ([`crate::pie_head::draw_body`])
    /// into an RGBA [`crate::raster::Canvas`] of `size` pixels looking as
    /// `look` specifies. Call [`People::update`] first so the person's body
    /// is loaded.
    pub fn pie_head(
        &self,
        person: u16,
        size: [u32; 2],
        look: crate::pie_head::Look,
    ) -> Result<crate::raster::Canvas, String> {
        let loaded = self
            .people
            .get(&person)
            .ok_or_else(|| format!("person {person} is not loaded"))?;
        let (body, _) = loaded.body.as_ref().map_err(Clone::clone)?;
        crate::pie_head::draw_body(body, size, look).map_err(|e| format!("person {person}: {e}"))
    }

    /// Renders `person`'s pie-menu 3D head positioned at `center` inside the
    /// active house `viewport` ([`crate::pie_head::draw_body_in_viewport`]),
    /// clipped to the house viewport boundary and native near/far frustum for
    /// `zoom` rather than the 201×201 face bitmap (`0x462621` → `0x462985`).
    /// Call [`People::update`] first.
    pub fn pie_head_in_viewport(
        &self,
        person: u16,
        viewport: [u32; 2],
        center: [i32; 2],
        zoom: sims_render::Zoom,
        look: crate::pie_head::Look,
    ) -> Result<crate::pie_head::DrawnHead, String> {
        let loaded = self
            .people
            .get(&person)
            .ok_or_else(|| format!("person {person} is not loaded"))?;
        let (body, _) = loaded.body.as_ref().map_err(Clone::clone)?;
        crate::pie_head::draw_body_in_viewport(body, viewport, center, zoom, look)
            .map_err(|e| format!("person {person}: {e}"))
    }

    /// Draws every placed person on the camera's levels over a lot the lot
    /// renderer has drawn into `canvas` (`sims_render::draw_lot` first,
    /// and `sims_render::draw_held` after, as the original's frame does),
    /// each pixel tested against the lot's depth: walls, furniture and
    /// floors in front of a person hide them. Depth is the lot renderer's
    /// [`Depth::point`]; the pixels go in by its sprite rule
    /// ([`sims_render::Canvas::put`]). Uses the full canvas dimensions as
    /// the house viewport for [`View::eye`].
    pub fn draw_on_lot(
        &mut self,
        world: &World,
        camera: &Camera,
        canvas: &mut sims_render::Canvas,
    ) -> Drawn {
        let viewport = (canvas.width as u32, canvas.height as u32);
        self.draw_on_lot_in_viewport(world, camera, viewport, canvas)
    }

    /// Like [`People::draw_on_lot`], using `viewport` `(width, height)` as
    /// the active 3D house viewport passed to [`View::eye`] (`0x49ae5e`,
    /// `0x4f4b43`, `0x4d363b`, `0x53b2eb` → `0x4b136b` → `0x49b0bf` →
    /// `0x5cf1b6`: `(width, height)` with the bottom strip closed,
    /// `(width, height - 100)` with the strip open).
    pub fn draw_on_lot_in_viewport(
        &mut self,
        world: &World,
        camera: &Camera,
        viewport: (u32, u32),
        canvas: &mut sims_render::Canvas,
    ) -> Drawn {
        let depth = Depth::new(camera);
        self.draw_in_viewport(world, camera, viewport, canvas, |fine, elevation, level| {
            person_depth(&depth, fine, elevation, level)
        })
    }

    /// Like [`People::draw_on_lot_in_viewport`], for a second view of the
    /// lot (the picture-in-picture window): what the main view's last draw
    /// recorded (its people's attach points, censored people and level
    /// fades) is kept as it was, so it still describes the main view.
    /// Returns the draw and the people it drew censored, for the second
    /// view's own censor mosaic.
    pub fn draw_on_lot_in_second_viewport(
        &mut self,
        world: &World,
        camera: &Camera,
        viewport: (u32, u32),
        canvas: &mut sims_render::Canvas,
    ) -> (Drawn, Vec<sims_render::Censored>) {
        let kept = (
            self.drawn_attach.clone(),
            self.drawn_censor.clone(),
            self.levels.clone(),
            self.drew_fading,
        );
        let drawn = self.draw_on_lot_in_viewport(world, camera, viewport, canvas);
        let censored = std::mem::take(&mut self.drawn_censor);
        (
            self.drawn_attach,
            self.drawn_censor,
            self.levels,
            self.drew_fading,
        ) = kept;
        (drawn, censored)
    }

    /// Like [`People::draw_on_lot_in_viewport`], additionally populating
    /// `written_rects` with the exact tight bounding rectangles `[x0, y0, x1, y1)`
    /// of every pixel written for each drawn person and plumb bob.
    pub fn draw_on_lot_in_viewport_tracked(
        &mut self,
        world: &World,
        camera: &Camera,
        viewport: (u32, u32),
        canvas: &mut sims_render::Canvas,
        written_rects: &mut Vec<sims_render::canvas::Rect>,
    ) -> Drawn {
        let depth = Depth::new(camera);
        let mut tracked = TrackedLotCanvas::new(canvas, written_rects);
        let drawn = self.draw_in_viewport(
            world,
            camera,
            viewport,
            &mut tracked,
            |fine, elevation, level| person_depth(&depth, fine, elevation, level),
        );
        tracked.flush();
        drawn
    }

    /// Like [`People::draw_on_lot_in_viewport_tracked`], calling `held`
    /// with each person's ID, attach points ([`People::held_attach`]) and
    /// the canvas just before drawing the person, as the original's person
    /// draw draws what the person holds first (`0x459e45`, then the person
    /// at `0x45a131`). A person whose body strings could not be read has
    /// no points and no call.
    pub fn draw_on_lot_in_viewport_tracked_holding(
        &mut self,
        world: &World,
        camera: &Camera,
        viewport: (u32, u32),
        canvas: &mut sims_render::Canvas,
        written_rects: &mut Vec<sims_render::canvas::Rect>,
        mut held: impl FnMut(u16, sims_render::PersonAttach, &mut sims_render::Canvas),
    ) -> Drawn {
        let depth = Depth::new(camera);
        let view = View::new(camera);
        let mut tracked = TrackedLotCanvas::new(canvas, written_rects);
        let drawn = self.draw_in_viewport_holding(
            world,
            camera,
            viewport,
            &mut tracked,
            |fine, elevation, level| person_depth(&depth, fine, elevation, level),
            &mut |id, points, target: &mut TrackedLotCanvas| {
                held(id, person_attach(&view, points), target.canvas);
            },
        );
        tracked.flush();
        drawn
    }

    /// Draws every placed person on the camera's levels into `target`,
    /// far to near. `depth` gives the target's depth for a point: its fine
    /// view position, elevation above its level in near-zoom pixels, and
    /// the level (the lot renderer's [`Depth::point`]). Uses `target.size()`
    /// as the house viewport for [`View::eye`]. Call [`People::update`] first.
    pub fn draw<T: Target + ?Sized>(
        &mut self,
        world: &World,
        camera: &Camera,
        target: &mut T,
        depth: impl Fn([f32; 2], f32, i32) -> f32,
    ) -> Drawn {
        self.draw_in_viewport(world, camera, target.size(), target, depth)
    }

    /// Like [`People::draw`], taking the active 3D house `viewport` size
    /// `(width, height)` for [`View::eye`] (`0x49b0de`) independently of
    /// `target.size()` (e.g. `800×500` over an `800×600` framebuffer when
    /// the live-mode strip is open).
    pub fn draw_in_viewport<T: Target + ?Sized>(
        &mut self,
        world: &World,
        camera: &Camera,
        viewport: (u32, u32),
        target: &mut T,
        depth: impl Fn([f32; 2], f32, i32) -> f32,
    ) -> Drawn {
        self.draw_in_viewport_holding(world, camera, viewport, target, depth, &mut |_, _, _| {})
    }

    /// [`People::draw_in_viewport`], calling `held` with each person's ID
    /// and attach points just before drawing them.
    fn draw_in_viewport_holding<T: Target + ?Sized>(
        &mut self,
        world: &World,
        camera: &Camera,
        viewport: (u32, u32),
        target: &mut T,
        depth: impl Fn([f32; 2], f32, i32) -> f32,
        held: &mut dyn FnMut(u16, &Attach, &mut T),
    ) -> Drawn {
        let view = View::new(camera);
        let light = view.light();
        let eye = view.eye(viewport);
        let spin = bob::spin(self.clock);
        let bob_light = bob::light(camera.rotation);
        let mut problems = self.refresh_poses(world, camera.level, true, true);
        let People {
            assets,
            people: loaded_people,
            scratch,
            drawn_attach,
            cast,
            censor_boxes: boxes,
            drawn_censor,
            bobs,
            bob_models,
            levels,
            drew_fading,
            mesh_default,
            ..
        } = self;
        let mesh_default = *mesh_default;
        let (clock, pointed) = (self.clock, self.pointed);
        levels.retain(|id, _| world.animators.contains_key(id));
        bob_models.retain(|id, _| world.objects.contains_key(id));
        // A bob out of its holder's head slot was taken off; its next
        // placement builds it again.
        for (&id, model) in bob_models.iter_mut() {
            if bob::in_head_slot(world, model.holder()) != Some(id) {
                model.detach();
            }
        }
        *drew_fading = false;
        drawn_attach.clear();
        drawn_censor.clear();
        // Far to near by the root's depth, then by ID, so nearer soft
        // edges blend over farther people.
        scratch.draw_order.clear();
        for &(id, person_level) in &scratch.ready {
            if let Some(loaded) = loaded_people.get(&id)
                && let Some(cached) = &loaded.cached_pose
            {
                let (fine, elevation) = view.place_on(cached.root.translation, person_level);
                let far = depth(fine, elevation, person_level);
                scratch.draw_order.push((id, person_level, far));
            }
        }
        scratch
            .draw_order
            .sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
        if !scratch.draw_order.is_empty() {
            scratch.lit_lamps.populate(world);
        }
        let mut drawn_count = scratch.draw_order.len();
        for i in 0..scratch.draw_order.len() {
            let (person_id, person_level, _) = scratch.draw_order[i];
            let Some(loaded) = loaded_people.get(&person_id) else {
                continue;
            };
            let Ok((body, _)) = &loaded.body else {
                continue;
            };
            let Some(cached) = &loaded.cached_pose else {
                continue;
            };
            // A hidden person (object data word 34) is in no list the
            // original draws from (0x4aad39), and its sprite draw, which
            // draws what it holds, ends at once (0x459dc2): nothing of
            // it shows but a standard bob, an object of its own.
            // Native person visibility (`0x590b9f`, `0x590bb6`, `0x590dc0`)
            // also skips the body draw when either offset-adjusted horizontal
            // coordinate (`position + offset`) falls below `0.0` (or is NaN),
            // even if the owning object's tile passed tile visibility.
            let person_hidden = hidden(world, person_id);
            let body_hidden = person_hidden || !placed_in_lot_bounds(cached.key.placed);
            if body_hidden {
                drawn_count -= 1;
            }
            if person_hidden {
                drawn_attach.insert(person_id, Attach::default());
            }
            // Bound by the type's body strings (`0x5924a4`). A point they
            // leave unbound hides what its slot holds, so body strings we
            // could not read give no points at all (what the person holds
            // stays at its own position), not unbound ones.
            if !person_hidden
                && let Some(rows) = world
                    .objects
                    .get(&person_id)
                    .and_then(|o| cast.rows_of(world, o.guid).ok())
            {
                // The skin's matrix places them, scale and all (0x59638f).
                let points = attach::attach(&body.skeleton, &cached.bones, &rows)
                    .scaled(cached.root.translation, cached.scale);
                // What they hold goes first (`0x459e45`..`0x45a027`).
                target.set_id(None);
                held(person_id, &points, target);
                drawn_attach.insert(person_id, points);
            }
            let project = |p| project_lot_vertex(&view, p, person_level, &depth);
            let words = world
                .objects
                .get(&person_id)
                .and_then(|o| o.person.as_ref())
                .map_or(&[][..], |p| &p.data[..]);
            if !body_hidden {
                if let Some(censored) = censored(
                    world,
                    assets,
                    boxes,
                    &view,
                    person_id,
                    person_level,
                    body,
                    cached,
                    &mut scratch.bob_skinned,
                ) {
                    drawn_censor.push(censored);
                }
                // Each pixel the person draws names them, for a click.
                target.set_id(Some(person_id));
                // The level they stand in, or full light under the pointer
                // (0x590ddb..0x590df1), then as far as the fade has come.
                // Native `0x590dc7 -> 0x5912e1` skips lighting/fade updates
                // whenever body visibility is clear.
                let stands_in = if pointed == Some(person_id) {
                    1.0
                } else {
                    level(world, person_id, camera.rotation)
                };
                let fade = levels
                    .entry(person_id)
                    .or_insert(LevelFade::at_once(stands_in));
                if clock == 0 {
                    *fade = LevelFade::at_once(stands_in);
                } else {
                    fade.follow(stands_in, clock);
                }
                *drew_fading |= fade.fading(clock);
                let lighting = Lighting::standard(light, fade.level(clock));
                scratch.lit_lamps.lamps_for_into(
                    world,
                    person_level,
                    cached.root.translation + view.level_lift(person_level),
                    eye,
                    &mut scratch.lamps,
                );
                // The material their words tint them with (0x590c20..0x590c61),
                // given again when the flags change (0x590ed1..0x590f14).
                let mut meshes = loaded.meshes.get();
                if meshes.draw(Tint::of_person(words), mesh_default) {
                    loaded.meshes.set(meshes);
                }
                for ((part, tex_565), skinned) in body
                    .parts
                    .iter()
                    .zip(&loaded.textures_565)
                    .filter(|(p, _)| p.censor == 0)
                    .zip(&cached.skinned_parts)
                {
                    let texture = tex_565.as_ref().unwrap_or(&part.texture);
                    draw_person_part(
                        target,
                        part,
                        texture,
                        skinned,
                        lighting,
                        &scratch.lamps,
                        meshes,
                        project,
                        &mut scratch.shades,
                        &mut scratch.screen,
                    );
                }
            }
            // The plumb bob over their head, if they hold it: any object
            // in the head slot whose type has its own 3D graphic, in the
            // mode its suit picks (0x58f8ff). Its pixels name the bob
            // itself, so the pointer on it finds the bob, not the person:
            // the original's bob draw makes the bob the graphic under the
            // pointer when it changes the depth there (0x586455), and the
            // house view then lists the bob's pie (0x48ca2c → 0x48c834).
            let Some(bob_id) = bob::in_head_slot(world, person_id) else {
                continue;
            };
            let Some(suit) = world
                .objects
                .get(&bob_id)
                .and_then(|o| cast.animated_suit(world.characters.definition(o.guid)))
            else {
                continue;
            };
            let Some(mode) = bob::Mode::of_suit(&suit) else {
                continue;
            };
            // Its own graphic, built over this holder (selection's forced
            // reload, 0x44664c → 0x585555) at the detail new meshes take.
            bob_models
                .entry(bob_id)
                .and_modify(|m| {
                    m.over(person_id, mesh_default);
                })
                .or_insert_with(|| bob::Model::new(person_id, mesh_default));
            // The bob is an object in the 3D list itself: not when hidden
            // (0x4aad39) or off the levels and tiles shown, by its own tile
            // and level (0x4ab581 to 0x4ab5f2), not its holder's.
            let shown = world.objects.get(&bob_id).is_some_and(|o| {
                let tile = World::tile(o.position).map(i32::from);
                tile_shown(i32::from(world.size), tile, camera.level)
            });
            if !shown || hidden(world, bob_id) {
                continue;
            }
            // The holder's words tint the bob too (0x5862b2..0x58634d). The
            // bob's draw tints it again when the flags change
            // (0x586310..0x58634d), before it leaves out a date or star bob
            // (0x586418); it blends only while its meshes are at High.
            let tint = Tint::of_bob(words, person_hidden, mode == bob::Mode::Arrow);
            let blends = bob_models
                .get_mut(&bob_id)
                .is_some_and(|m| m.draw(tint, mesh_default));
            if !bob::drawn_over(world, person_id, mode) {
                continue;
            }
            // The head slot names the bone, the same for every person
            // (0x459677), and its bytes must match (0x431726).
            let Some(head) = body
                .skeleton
                .bones
                .iter()
                .position(|b| b.name == bob::HEAD_BONE)
                .and_then(|i| cached.bones.get(i))
            else {
                continue;
            };
            let loaded_bob = match bobs
                .entry(suit)
                .or_insert_with_key(|suit| Bob::load_suit(assets, suit))
            {
                Ok(loaded) => &*loaded,
                Err(e) => {
                    problems.push(format!(
                        "person {}'s plumb bob is not drawn: {e}",
                        person_id
                    ));
                    continue;
                }
            };
            // The mood, cut to an integer as the original's `_ftol` does.
            let mood = world
                .objects
                .get(&person_id)
                .and_then(|o| o.person.as_ref())
                .map_or(0, |p| p.motives[sims_sim::motives::MOOD] as i32);
            let colour = bob::colour_in(mode, mood);
            target.set_id(Some(bob_id));
            let bones = [bob::root(*head, cached.root, spin)];
            for part in &loaded_bob.parts {
                skin_into(part, &bones, &mut scratch.bob_skinned);
                scratch.shades.clear();
                scratch
                    .shades
                    .extend(scratch.bob_skinned.normals.iter().map(|&n| {
                        let light = bob::shade(colour, n, bob_light);
                        Shade::Colour(tint.lit(light).unwrap_or(light))
                    }));
                if blends {
                    draw_shaded_culled_scratch(
                        &mut Blended(target),
                        part,
                        &scratch.bob_skinned,
                        &scratch.shades,
                        project,
                        &mut scratch.screen,
                    );
                } else {
                    draw_shaded_culled_scratch(
                        target,
                        part,
                        &scratch.bob_skinned,
                        &scratch.shades,
                        project,
                        &mut scratch.screen,
                    );
                }
            }
        }
        target.set_id(None);
        drawn_censor.sort_by_key(|c| c.id);
        Drawn {
            people: drawn_count,
            problems,
        }
    }
}
