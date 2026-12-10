//! Painting walls, their openings and parts, trims and caps, and where wall
//! sprites are placed.

use super::*;

impl<'a> Painter<'a> {
    /// The wallpaper on each side of a wall, first along its normal (the
    /// old prototype's `faces` in
    /// `legacy-final:crates/sims-render/src/walls.rs`, checked there against the
    /// original's wall records).
    fn sides(&self, level: usize, x: i32, y: i32, bit: u8) -> [u16; 2] {
        let walls = &self.lot.levels[level].walls;
        let cell = |x: i32, y: i32| -> WallCell {
            if self.lot.contains(x, y) {
                walls[Lot::cell(x as usize, y as usize)]
            } else {
                WallCell::default()
            }
        };
        let t = cell(x, y);
        match bit {
            lot::WEST => [t.patterns[0], cell(x - 1, y).patterns[3]],
            lot::NORTH => [t.patterns[1], cell(x, y - 1).patterns[2]],
            _ => [t.patterns[3], t.patterns[2]],
        }
    }

    /// The objects that cut their own shape into a wall on a level, by the
    /// wall they stand in (the old prototype's `object_apertures` in
    /// `legacy-final:crates/sims-render/src/walls.rs`), stored as `(resource, wall_shape)`.
    fn wall_objects(&mut self, level: i32) -> BTreeMap<Edge, (usize, u16)> {
        wall_objects_on_level(self.world, self.assets, level)
    }

    /// Draws a level's walls.
    pub(super) fn walls(&mut self, level: i32, cut: &Cut, corners: &Level) {
        let openings = self.wall_objects(level);
        self.walls_with_openings(level, cut, corners, &openings);
    }

    /// Draws a level's walls using precomputed wall-shaping object apertures.
    pub(super) fn walls_with_openings(
        &mut self,
        level: i32,
        cut: &Cut,
        corners: &Level,
        openings: &BTreeMap<Edge, (usize, u16)>,
    ) {
        let index = (level - 1) as usize;
        let zoom = self.camera.zoom.index();
        // The original draws the walls run by run, in its wall graph's
        // order ([`wall_order`]).
        let ordered = wall_order(self.camera, self.lot, index);
        // What the row buffer holds when a level's walls start is not
        // modeled: it starts empty.
        self.row_blits.clear();
        self.row_colors = wall_rows::Colors::default();
        let mut last: Option<([i32; 2], Segment)> = None;
        for (x, y, s) in ordered {
            self.row_buffer = RowBuffer::Only;
            if let Some((tile, before)) = last.take() {
                self.mid_run_cap_rows(level, corners, (tile, &before), ([x, y], &s));
            }
            self.row_buffer = RowBuffer::Draw;
            last = Some(([x, y], Segment { ..s }));
            let wall = self.lot.levels[index].walls[Lot::cell(x as usize, y as usize)];
            let style = if s.bit == lot::WEST {
                wall.styles[0]
            } else {
                wall.styles[1]
            };
            let patterns = self.sides(index, x, y, s.bit);
            let n = self.rotate_direction(s.normal);
            let front = shown_side(n);
            let cut = cut.cuts(self.camera, [x, y], s.bit, style);
            // In live and buy modes (`0x416920 != 0`), a cut door-like
            // wall (styles 3, 5, 6, 15 and 23) zeroes its pass count
            // (`0x53e9ce` to `0x53ea2b`) and draws no wall stub across
            // the doorway.
            if cut && caps::door_like(style) {
                continue;
            }
            let key = edge(s.from, s.to);
            let opening = openings.get(&key).copied();
            let pattern = patterns[front];
            let ends = [s.from, s.to].map(|c| self.corner_screen(c, level));
            let heights = [s.from, s.to].map(|c| self.corner_elevation(c) / 16);
            let frame = wall_frame(ends);
            // A cut wall marked for a cap at one end stands full
            // height there: the original draws it in shape 7 or 8,
            // then lays a strip of trim-coloured pattern (252 or
            // 253, shape 9 or 10) down that end (0x53ea55 to
            // 0x53ebb5). Door-like walls are drawn as usual.
            let flags = corners.flags(([x, y], s.bit));
            let capped = (flags & 6 != 0 && !caps::door_like(style)).then_some(if flags & 2 != 0 {
                8
            } else {
                7
            });
            // The side that shows takes the light of the room on
            // that side: sampled just beside the wall's middle, so
            // a split tile gives the triangle touching the wall.
            // Without a room there the wall pass keeps the light it
            // last read, first 1 (0x53dbb4, 0x53dc78); ours takes 1.
            let fraction = self
                .lot
                .room_fraction_at(index, wall_side(&s, front), self.camera.rotation)
                .unwrap_or(1.0);
            let seen = seen_tile(self.camera, s.from, s.to);
            // Fences have no cut shape and stay up.
            let drew = match capped {
                Some(shape) => self.place_wall_parts(
                    pattern,
                    shape,
                    None,
                    false,
                    zoom,
                    frame,
                    ends,
                    heights,
                    level,
                    Some(fraction),
                    seen,
                    None,
                    0,
                ),
                None => {
                    self.place_wall_parts(
                        pattern,
                        style,
                        opening,
                        cut,
                        zoom,
                        frame,
                        ends,
                        heights,
                        level,
                        Some(fraction),
                        seen,
                        None,
                        0,
                    ) || (cut
                        && self.place_wall_parts(
                            pattern,
                            style,
                            opening,
                            false,
                            zoom,
                            frame,
                            ends,
                            heights,
                            level,
                            Some(fraction),
                            seen,
                            None,
                            0,
                        ))
                }
            };
            if !drew {
                self.stats.missing_walls += 1;
                continue;
            }
            if let Some(shape) = capped {
                // In room 0's light, or 1 without one, held by the time
                // of day's cap, and no pools (0x53eba8 to 0x53ebb5).
                let outdoor = self.lot.outdoor_light.unwrap_or(1.0);
                // On an edge-on diagonal the strip is always pattern 252
                // in shape 9, whichever end is marked (0x53eb6d to
                // 0x53ebf5), moved up before drawing.
                if frame == 3 {
                    let lift = edge_on_strip_lift(self.camera.zoom);
                    self.place_edge_on_strip(zoom, ends, heights, level, outdoor, lift);
                } else {
                    let (trim, mask) = if shape == 7 { (252, 9) } else { (253, 10) };
                    self.place_wall_parts(
                        trim,
                        mask,
                        None,
                        false,
                        zoom,
                        frame,
                        ends,
                        heights,
                        level,
                        Some(outdoor),
                        None,
                        None,
                        0,
                    );
                }
            }
            self.stats.walls += 1;
        }
        self.row_buffer = RowBuffer::Skip;
    }

    /// Passes the mid-run cap between two segments of a run through the row
    /// buffer. The original draws it just before the second segment
    /// (`0x53e3c0` to `0x53e770`); the rest of it is drawn with the trims.
    fn mid_run_cap_rows(
        &mut self,
        level: i32,
        corners: &Level,
        (a_tile, a): ([i32; 2], &Segment),
        (b_tile, b): ([i32; 2], &Segment),
    ) {
        let line = |s: &Segment| [s.to[0] - s.from[0], s.to[1] - s.from[1]];
        let ([ax, ay], [bx, by]) = (line(a), line(b));
        if ax * by != ay * bx {
            return;
        }
        let Some(corner) = [a.from, a.to]
            .into_iter()
            .find(|c| [b.from, b.to].contains(c))
        else {
            return;
        };
        let Some(c) = corners.corners.corners.get(&corner).filter(|c| !c.record) else {
            return;
        };
        let of_run = [(a_tile, a.bit), (b_tile, b.bit)].map(|face| corners.index.get(&face));
        for &(cap, low, owner, light_wall) in &c.run_caps {
            if of_run.contains(&Some(&owner)) {
                self.cap(
                    level,
                    &corners.corners,
                    &corners.faces,
                    corner,
                    c,
                    cap,
                    low,
                    Some((owner, light_wall)),
                );
            }
        }
    }

    /// Passes a wall blit through the row buffer: what the shape holds and
    /// the pattern leaves empty takes what is left there (see `wall_rows`).
    fn pass_row_buffer(
        &mut self,
        blit: RowBlit,
        at: [i32; 2],
        [x0, x1]: [usize; 2],
        depth: WallDepthMode,
    ) {
        let assets: &Assets = self.assets;
        if let Some(this) = blit.resolve(assets)
            && this.reads_leftovers()
        {
            // What was drawn since the last wall that looked.
            for earlier in self.row_blits.drain(..) {
                if let Some(earlier) = earlier.resolve(assets) {
                    self.row_colors.write(&earlier);
                }
            }
            let pixels: Vec<_> = self
                .row_colors
                .leftovers(&this)
                .into_iter()
                .map(|(x, y, rgb)| ([at[0] + x as i32, at[1] + y as i32], rgb))
                .filter(|&([x, _], _)| (x0 as i32..x1 as i32).contains(&x))
                .collect();
            let ys = pixels.iter().map(|&([_, y], _)| y as usize);
            if let (Some(y0), Some(y1)) = (ys.clone().min(), ys.max()) {
                if let Some(record) = &mut self.view {
                    record.note_leftovers(self.camera.origin, at, &pixels);
                }
                self.commands.push(DrawCmd {
                    y0,
                    y1: y1 + 1,
                    kind: DrawCmdKind::WallLeftovers { pixels, depth },
                });
            }
        }
        self.row_blits.push(blit);
    }

    /// Places a wall face from borrowed `(pattern, shape)` sprites in `assets`,
    /// without cloning or pre-allocating a masked image. Returns `false` if the
    /// pattern/shape sprites are missing or incompatible in size.
    #[allow(clippy::too_many_arguments)]
    fn place_wall_parts(
        &mut self,
        pattern: u16,
        style: u16,
        opening: Option<(usize, u16)>,
        cut: bool,
        zoom: usize,
        frame: usize,
        ends: [[i32; 2]; 2],
        heights: [i32; 2],
        level: i32,
        light: Option<f32>,
        seen: Option<(bool, [i32; 2])>,
        columns: Option<[i32; 2]>,
        raise: i32,
    ) -> bool {
        let Some((pat, shp, pools)) = self
            .assets
            .wall_parts(pattern, style, opening, cut, zoom, frame)
        else {
            return false;
        };
        let fills = |image: &CanvasImage| {
            image
                .width
                .checked_mul(image.height)
                .and_then(|n| n.checked_mul(4))
                == Some(image.rgba.len())
        };
        if (pat.width, pat.height) != (shp.width, shp.height) || !fills(pat) || !fills(shp) {
            return false;
        }
        if pat.is_empty() || self.canvas.color.is_empty() {
            return true;
        }
        let pat_w = pat.width;
        let pat_h = pat.height;
        let (at, anchor) = wall_placement(
            self.camera,
            &self.depth,
            pat_w,
            pat_h,
            frame,
            ends,
            heights,
            level,
            raise,
        );
        let Some((x0, x1, _, _, _, _)) = clip_x(at[0], pat_w, self.canvas.width, columns) else {
            return true;
        };
        let (y0, y1, _) = clip_span(at[1], pat_h, self.canvas.height);
        if x0 >= x1 || y0 >= y1 {
            return true;
        }
        let sprite_left = at[0];
        let first = self.depth.wall_start(frame == 0);
        let brightest = self.lot.brightest();
        let plain = light.map_or(Light::FULL, |f| Light::from_fraction(f, brightest));
        let index = (level - 1) as usize;
        let drawn_base = light.and_then(|f| Light::drawn_fraction(f, brightest));
        // `0x4c7c1a`: `[0x6f018a]` skips only dynamic wall lamp pools while
        // preserving base room shading.
        let wall_light = match (self.options.lighting, drawn_base, seen) {
            (true, Some(base), Some((along_y, tile))) => {
                let lamps =
                    Self::wall_lamp_coords(self.lot, self.camera, pools, index, along_y, tile);
                if lamps[0].is_some() {
                    WallLight::WallPools {
                        base,
                        zoom,
                        along_y,
                        rise: pools::wall_rise(zoom) as i64,
                        lamps,
                    }
                } else {
                    WallLight::Flat(plain)
                }
            }
            _ => WallLight::Flat(plain),
        };
        let use_plain_cut = cut && style == 22;
        let use_object = !use_plain_cut && matches!(style, 22 | 23) && opening.is_some();
        let mask_ref = if use_object {
            let (resource, wall_shape) = opening.expect("opening checked");
            SpriteRef::ObjectShape(resource, wall_shape, false, zoom, frame as u8)
        } else if use_plain_cut {
            SpriteRef::Shape(1, true, zoom, frame as u8)
        } else {
            SpriteRef::Shape(style, cut, zoom, frame as u8)
        };
        let depth_mode = match frame {
            0 | 1 => WallDepthMode::Straight {
                anchor,
                first,
                sprite_left,
            },
            _ => WallDepthMode::Diagonal {
                anchor,
                edge_on: frame == 3,
            },
        };
        let pattern = SpriteRef::Pattern(pattern, zoom, frame as u8);
        if self.row_buffer != RowBuffer::Only {
            self.commands.push(DrawCmd {
                y0,
                y1,
                kind: DrawCmdKind::MaskedWall {
                    pattern,
                    mask: mask_ref,
                    at,
                    columns,
                    light: wall_light,
                    depth: depth_mode,
                },
            });
        }
        if let WallLight::Flat(light) = wall_light
            && self.row_buffer != RowBuffer::Skip
        {
            let rows = self.decoded_rows(at[1], [y0, y1]);
            let blit = RowBlit {
                pattern,
                mask: mask_ref,
                light,
                rows,
            };
            self.pass_row_buffer(blit, at, [x0, x1], depth_mode);
        }
        true
    }

    /// Places the edge-on diagonal cap strip (pattern 252 masked top-left by
    /// shape 9, frame 3) without cloning either sprite.
    fn place_edge_on_strip(
        &mut self,
        zoom: usize,
        ends: [[i32; 2]; 2],
        heights: [i32; 2],
        level: i32,
        outdoor_light: f32,
        raise: i32,
    ) {
        let Some((pat, shp)) = self.assets.edge_on_strip_parts(zoom) else {
            return;
        };
        let fills = |image: &CanvasImage| {
            image
                .width
                .checked_mul(image.height)
                .and_then(|n| n.checked_mul(4))
                == Some(image.rgba.len())
        };
        if shp.width < pat.width || shp.height < pat.height || !fills(pat) || !fills(shp) {
            return;
        }
        if pat.is_empty() || self.canvas.color.is_empty() {
            return;
        }
        let pat_w = pat.width;
        let pat_h = pat.height;
        let (at, anchor) = wall_placement(
            self.camera,
            &self.depth,
            pat_w,
            pat_h,
            3,
            ends,
            heights,
            level,
            raise,
        );
        let Some((x0, x1, _, _, _, _)) = clip_x(at[0], pat_w, self.canvas.width, None) else {
            return;
        };
        let (y0, y1, _) = clip_span(at[1], pat_h, self.canvas.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let light = Light::from_fraction(outdoor_light, self.lot.brightest());
        let pattern = SpriteRef::Pattern(252, zoom, 3);
        let mask = SpriteRef::Shape(9, false, zoom, 3);
        let depth = WallDepthMode::Diagonal {
            anchor,
            edge_on: true,
        };
        self.commands.push(DrawCmd {
            y0,
            y1,
            kind: DrawCmdKind::MaskedWall {
                pattern,
                mask,
                at,
                columns: None,
                light: WallLight::Flat(light),
                depth,
            },
        });
        if self.row_buffer != RowBuffer::Skip {
            let rows = self.decoded_rows(at[1], [y0, y1]);
            let blit = RowBlit {
                pattern,
                mask,
                light,
                rows,
            };
            self.pass_row_buffer(blit, at, [x0, x1], depth);
        }
    }

    /// The sprite rows of a wall at screen row `top` that the original
    /// decodes: those in the view, of the canvas rows `y0..y1` it covers.
    fn decoded_rows(&self, top: i32, [y0, y1]: [usize; 2]) -> std::ops::Range<usize> {
        let row = |y: i64| usize::try_from(y - i64::from(top)).unwrap_or(0);
        let end = (y1 as i64).min(i64::from(self.clip_bottom));
        row(y0 as i64)..row(end.max(y0 as i64))
    }

    /// A level's walls as the original's corner pass sees them (see
    /// `caps`).
    pub(super) fn corners(&self, level: i32, cut: &Cut) -> Level {
        let index = (level - 1) as usize;
        let size = self.lot.size as i32;
        let mut walls = Vec::new();
        let mut faces = Vec::new();
        for x in 0..size {
            for y in 0..size {
                let wall = self.lot.levels[index].walls[Lot::cell(x as usize, y as usize)];
                for s in segments(x, y) {
                    if wall.segments & s.bit == 0 {
                        continue;
                    }
                    let style = if s.bit == lot::WEST {
                        wall.styles[0]
                    } else {
                        wall.styles[1]
                    };
                    walls.push(caps::Wall {
                        lot: [s.from, s.to],
                        view: [s.from, s.to].map(|c| self.rotate_corner(c)),
                        style,
                        cut: cut.cuts(self.camera, [x, y], s.bit, style),
                    });
                    faces.push(([x, y], s.bit));
                }
            }
        }
        Level {
            corners: Corners::new(walls),
            index: faces.iter().enumerate().map(|(i, &f)| (f, i)).collect(),
            faces,
        }
    }

    /// The wood trim along the tops of a level's walls and the caps on
    /// their exposed ends (0x53c227). Each corner a wall touches takes one
    /// trim sprite whose frame shows the walls meeting there: standing
    /// walls' trim at the storey's height, cut walls' at the cut height.
    /// Which walls count, and the cap, follow the original's corner
    /// records (see `caps`). Every trim takes the outdoors' light, not its
    /// room's.
    pub(super) fn trims(&mut self, level: i32, corners: &Level) {
        let Level { corners, faces, .. } = corners;
        let zoom = self.camera.zoom;
        let half = zoom.tile_width() / 2;
        let cut_height = [6, 12, 23][zoom.index()];
        let (corner_light, run_light) = trim_lights(self.lot.outdoor_light, self.lot.brightest());
        for (&corner, c) in &corners.corners {
            let light = if c.record { corner_light } else { run_light };
            let at = self.corner_screen(corner, level);
            let view = self.rotate_corner(corner);
            let ground = self.corner_elevation(corner) / 16;
            let record_trims = [(c.cut, true), (c.standing, false)];
            let trims: &[(u8, bool)] = if c.record {
                &record_trims
            } else {
                &c.run_trims
            };
            for &(bits, is_cut) in trims {
                let height = if is_cut {
                    cut_height
                } else {
                    zoom.floor_height()
                };
                let Some(frame) = trim_frame(bits) else {
                    continue;
                };
                // Cut trim running along a view diagonal through a corner
                // record's top or bottom (bits 0x10 and 0x40, `0x53c41d`–
                // `0x53c4fa`) comes from the standing walls' set; lone 0x10
                // sits a little higher when zoomed in. Non-record wall-run cut
                // trims always take the depth-sprite cut set (`0x53e2fa`–
                // `0x53e362`), with runs along view `(1, 1)` (`bits & 0x50`)
                // lifted by `2 >> (3 - zoom)` (`0x53e300`–`0x53e313`).
                let diagonal = is_cut && c.record && bits & 0x50 != 0;
                let lift = trim_lift(is_cut, c.record, bits, zoom);
                let set = is_cut && !diagonal;
                let flat_offset = flat_trim_offset(is_cut, c.record, bits, level);
                // The original subtracts one more pixel from x; its corner
                // point sits one to the right of ours (fitted to the
                // screenshot).
                let Some(x) = at[0].checked_sub(half) else {
                    continue;
                };
                let mut pieces: [(bool, i32, Option<[i32; 2]>); 3] =
                    [(set, lift, None), (false, 0, None), (false, 0, None)];
                let mut piece_count = 1usize;
                // With 0x10, the cut set's frame is laid again over the
                // part of the corner where a wall leaves along +x (bit 8,
                // right of a point just past the corner) or +y (bit 4,
                // left of a point just short of it), at the plain cut
                // height (0x53c509 to 0x53c640).
                if diagonal && bits & 0x10 != 0 {
                    let z = zoom.index() as i32 + 1;
                    let (step, nudge) = (8 << z, 8 >> (3 - z));
                    if bits & 8 != 0 {
                        pieces[piece_count] = (true, 0, Some([x + step + nudge, i32::MAX]));
                        piece_count += 1;
                    }
                    if bits & 4 != 0 {
                        pieces[piece_count] = (true, 0, Some([i32::MIN, x + step - nudge]));
                        piece_count += 1;
                    }
                }
                // A cut trim is placed as an object would be at the
                // middle of the view tile below the corner, on the ground
                // there (0x4b9613 from 0x53e24d; the old prototype's
                // `geometry_side.rs` reads the same point).
                let last = self.lot.size as i32 - 1;
                let anchor = trim_anchor(&self.depth, self.camera, view, level, |[x, y]| {
                    let (x, y) = (x.clamp(0, last), y.clamp(0, last));
                    self.lot.heights[Lot::cell(x as usize, y as usize)]
                });
                let left = x;
                for &(set, lift, columns) in &pieces[..piece_count] {
                    let rise = zoom.tile_height() / 2 + height + lift;
                    let Some(y) = at[1].checked_sub(rise) else {
                        continue;
                    };
                    let Some(image) = self.assets.trim(set, zoom).get(frame) else {
                        continue;
                    };
                    let img_w = image.width;
                    let img_h = image.height;
                    let has_depth = image.depth.is_some();
                    if set && !has_depth {
                        continue;
                    }
                    let Some((x0, x1, _, _, _, _)) = clip_x(x, img_w, self.canvas.width, columns)
                    else {
                        continue;
                    };
                    let (y0, y1, _) = clip_span(y, img_h, self.canvas.height);
                    if x0 >= x1 || y0 >= y1 {
                        continue;
                    }
                    let sprite = SpriteRef::Trim(set, zoom.index(), frame as u16);
                    if set {
                        // A cut trim takes its depth from its depth sprite,
                        // by column from the whole sprite's left, and is
                        // not drawn without one (0x4c8b1f).
                        self.commands.push(DrawCmd {
                            y0,
                            y1,
                            kind: DrawCmdKind::DepthSprite {
                                sprite,
                                at: [x, y],
                                flip: false,
                                slack: 1,
                                columns,
                                pen: None,
                                shading: SpriteShading::Flat(light),
                                depth: PixelDepthMode::Trim { anchor, left },
                            },
                        });
                        continue;
                    }
                    // The trim lies on the wall tops, one depth a row
                    // (0x4c8849, with `flat_offset` for diagonal trims).
                    self.commands.push(DrawCmd {
                        y0,
                        y1,
                        kind: DrawCmdKind::RowDepthSprite {
                            sprite,
                            at: [x, y],
                            columns,
                            sub_rect: None,
                            clip_bottom: None,
                            light: RowLight::Flat(light),
                            depth: RowDepthMode::FlatTrim {
                                view,
                                ground,
                                level,
                                flat_offset,
                                top_y: y,
                            },
                        },
                    });
                }
            }
            if c.record {
                if let Some((cap, low)) = c.cap {
                    self.cap(level, corners, faces, corner, c, cap, low, None);
                }
            } else {
                for &(cap, low, owner, light_wall) in &c.run_caps {
                    self.cap(
                        level,
                        corners,
                        faces,
                        corner,
                        c,
                        cap,
                        low,
                        Some((owner, light_wall)),
                    );
                }
            }
        }
    }

    /// Draws a corner's cap (0x53c6b7 for corner records, 0x53e3c0 for
    /// mid-run caps): a narrow upright slice of a wall face on the cap's
    /// line, in the plain wall shape and the pattern of the wall in the
    /// cap's slot, standing in the tile the cap names and cut to a column
    /// beside the corner.
    #[allow(clippy::too_many_arguments)]
    fn cap(
        &mut self,
        level: i32,
        corners: &Corners,
        faces: &[([i32; 2], u8)],
        corner: [i32; 2],
        c: &caps::Corner,
        cap: Cap,
        low: bool,
        mid_run: Option<(usize, usize)>,
    ) {
        let owner = match mid_run {
            Some((owner, _)) => owner,
            None => {
                let Some(owner) = c.slots[cap.slot] else {
                    return;
                };
                owner
            }
        };
        let index = (level - 1) as usize;
        let face = |i: usize| {
            let ([x, y], bit) = faces[i];
            let s = segments(x, y).into_iter().find(|s| s.bit == bit)?;
            let n = self.rotate_direction(s.normal);
            Some(([x, y], s, usize::from(n[0] + n[1] < 0)))
        };
        let Some(([x, y], s, front)) = face(owner) else {
            return;
        };
        let pattern = self.sides(index, x, y, s.bit)[front];
        // At a corner record, the light of the first wall at the corner on
        // the cap's line, else of the slot's wall (0x53c97f). Along a run
        // (`mid_run`), the run's seen-side room stored at `0x53f95b..0x53fac7`
        // and read once at `0x53dc6d` / reused at `0x53e701`.
        let lit = match mid_run {
            Some((_, light_wall)) => light_wall,
            None => c
                .slots
                .iter()
                .flatten()
                .copied()
                .find(|&i| corners.walls[i].line() == cap.line)
                .unwrap_or(owner),
        };
        // At a corner record, in the light its room shows through the setter
        // (0x53c9df), or without a room there in full light (0x53c9e9). Along
        // a run (`mid_run`, 0x53e701), without a room the run's light stays
        // at 1 through the setter (`0x53dbb4`), so after dark it is capped.
        let fraction = match face(lit) {
            Some((_, s, front)) => {
                self.lot
                    .room_fraction_at(index, wall_side(&s, front), self.camera.rotation)
            }
            None => return,
        };
        let fraction = if mid_run.is_some() {
            Some(fraction.unwrap_or(1.0))
        } else {
            fraction
        };
        let [tx, ty] = [c.view[0] + cap.offset[0], c.view[1] + cap.offset[1]];
        let ends = match cap.line {
            Line::Y => [[tx, ty], [tx, ty + 1]],
            Line::X => [[tx, ty], [tx + 1, ty]],
            Line::Rising => [[tx, ty], [tx + 1, ty + 1]],
            Line::Falling => [[tx + 1, ty], [tx, ty + 1]],
        };
        // The phantom face stays within the lot's corners.
        let full = lot::FULL as i32;
        if ends.iter().flatten().any(|v| !(0..=full).contains(v)) {
            return;
        }
        // It stands on the corner's own ground (0x53c7e2 projects the
        // corner's position).
        let ground = self.corner_elevation(corner);
        let ends = ends.map(|[x, y]| self.camera.project_fine([x * 16, y * 16], level, ground));
        let zoom = self.camera.zoom.index();
        let frame = wall_frame(ends);
        // The plain wall's shape, or style 255's for a corner-record wall of
        // that style (0x53c8c1); mid-run caps always use style 1 (0x53e652).
        let style = if mid_run.is_none() && corners.walls[owner].style == 255 {
            255
        } else {
            PLAIN_STYLE
        };
        // The column beside the corner, in the original's corner point
        // (one pixel right of ours).
        let cx = self.corner_screen(corner, level)[0].saturating_add(1);
        let width = cap.width << zoom;
        let columns = if cap.right {
            [
                cx.saturating_sub(1),
                cx.saturating_sub(1).saturating_add(width),
            ]
        } else {
            [cx.saturating_sub(width), cx]
        };
        let step = ground / 16;
        // The cap takes the pools of the lamps on its own seen side, as a
        // wall on its line would (0x53ca0a, 0x53ca41). Its ends are view
        // corners; the view tile with it on its low edge starts at the
        // first.
        let seen = match cap.line {
            Line::Y => Some((true, self.camera.unrotate_tile([tx, ty]))),
            Line::X => Some((false, self.camera.unrotate_tile([tx, ty]))),
            Line::Rising | Line::Falling => None,
        };
        self.place_wall_parts(
            pattern,
            style,
            None,
            low,
            zoom,
            frame,
            ends,
            [step; 2],
            level,
            fraction,
            seen,
            Some(columns),
            0,
        );
    }

    /// Returns `(along, dist)` lamp table keys for a straight wall face along
    /// view y (`along_y`) or x from the lamps marked on lot tile `[x, y]`.
    fn wall_lamp_coords(
        lot: &Lot,
        camera: &Camera,
        pools: Option<&Pools>,
        level: usize,
        along_y: bool,
        [x, y]: [i32; 2],
    ) -> [Option<(i32, usize)>; 2] {
        let Some(pools) = pools else {
            return [None, None];
        };
        let Some(record) = usize::try_from(x)
            .ok()
            .zip(usize::try_from(y).ok())
            .and_then(|(x, y)| lot.lamps[level].get(Lot::cell(x, y)).copied())
        else {
            return [None, None];
        };
        let zoom = camera.zoom.index();
        let mut out = [None, None];
        let mut count = 0;
        for lamp in record.0.into_iter().flatten() {
            let offset = rotate_direction(camera.rotation, lamp.map(i32::from));
            if let Some((along, dist)) = pools::wall_lamp(along_y, offset)
                && pools.wall_ref(along_y, zoom, along, dist).is_some()
            {
                out[count] = Some((along, dist));
                count += 1;
            }
        }
        out
    }
}

/// Extra upward screen lift in pixels for diagonal cut wall trims:
/// - Corner records with lone bit `0x10` (`0x53c47a`–`0x53c496`): `[0, 2, 5]`
///   at far, medium, and near zoom.
/// - Non-record wall-run cut trims along view `(1, 1)` (`bits & 0x50 != 0`,
///   `0x53e300`–`0x53e313`): `2 >> (3 - zoom)` = `[0, 1, 2]` before `0x4c8b1f`.
/// - All other trims: `0`.
pub(super) fn trim_lift(is_cut: bool, is_record: bool, bits: u8, zoom: Zoom) -> i32 {
    if !is_cut {
        return 0;
    }
    if is_record {
        if bits == 0x10 {
            [0, 2, 5][zoom.index()]
        } else {
            0
        }
    } else if bits & 0x50 != 0 {
        [0, 1, 2][zoom.index()]
    } else {
        0
    }
}

/// Depth offset passed to `0x4c8849` for flat-depth wall trims:
/// - Cut diagonal corner trims (`bits & 0x50 != 0`, `0x53c478`–`0x53c4af`):
///   `900` (`0x384`) for `0x10`, `770` (`0x302`) for `0x40` on level 1, and
///   `700` (`0x2bc`) for `0x40` on level 2 (`0x40` wins when both bits set).
/// - Standing corner trims (`0x53c65f`–`0x53c675`): `-100` (`-0x64`) when
///   `bits & 0x40 != 0` on level 2.
/// - All other flat trims (including wall-run trims at `0x540473`): `0`.
pub(super) fn flat_trim_offset(is_cut: bool, is_record: bool, bits: u8, level: i32) -> i32 {
    if !is_record {
        return 0;
    }
    if is_cut && bits & 0x50 != 0 {
        if bits & 0x40 != 0 {
            if level == 2 { 700 } else { 770 }
        } else {
            900
        }
    } else if !is_cut && bits & 0x40 != 0 && level == 2 {
        -100
    } else {
        0
    }
}

/// The lights of a level's trims, in room 0's light (the outdoors') as a
/// fraction, `outdoor` (None without a room 0), at a time of day whose
/// brightest is `brightest`: (at a corner record, along a run between
/// them). Both take room 0's light through the drawing's light setter
/// (0x4b4525). Without a room 0 the corner pass resets to full light,
/// uncapped (0x53c3a7 to 0x53c3c6), but the wall pass, which draws the
/// trim along a run, passes 1 through the setter (0x53dbb4, 0x53e2f5), so
/// after dark that trim is held at the cap.
pub(super) fn trim_lights(outdoor: Option<f32>, brightest: f32) -> (Light, Light) {
    let corner = outdoor.map_or(Light::FULL, |light| Light::from_fraction(light, brightest));
    let run = Light::from_fraction(outdoor.unwrap_or(1.0), brightest);
    (corner, run)
}

/// Where a cut wall's trim at view corner `view` on `level` takes its
/// depth from: the middle of the view tile whose top corner that is, on
/// the terrain there. `heights` gives a lot tile's four corner heights.
/// The original looks the terrain up at the middle (0x478dfe), which
/// falls on the diagonal between the tile's corners (0, 0) and (1, 1)
/// ([`sims_sim::head::altitude_at`]).
pub(super) fn trim_anchor(
    depth: &Depth,
    camera: &Camera,
    view: [i32; 2],
    level: i32,
    heights: impl Fn([i32; 2]) -> [u8; 4],
) -> Anchor {
    let tile = camera.unrotate_tile(view);
    let ground = sims_sim::head::altitude_at(heights(tile), 8, 8).to_f32();
    let middle = [view[0] * 16 + 8, view[1] * 16 + 8];
    place(depth, camera, middle, level, ground)
}

/// Computes `(at, anchor)` for a wall face of dimensions `(width, height)`
/// standing between projected ends `[a, b]` on `level` with terrain `heights`.
#[allow(clippy::too_many_arguments)]
fn wall_placement(
    camera: &Camera,
    depth: &Depth,
    width: usize,
    height: usize,
    frame: usize,
    [a, b]: [[i32; 2]; 2],
    heights: [i32; 2],
    level: i32,
    raise: i32,
) -> ([i32; 2], Anchor) {
    let rise = 4 << camera.zoom.level();
    let left = if a[0] <= b[0] { a } else { b };
    let (w, h) = (width as i32, height as i32);
    // The sprite's bottom row sits one pixel above the corner's projected point
    // (matched against the original's screen, 2026-11-14).
    let at = match frame {
        0 | 2 => [left[0], left[1] - h],
        1 => [left[0], left[1] - (h - rise)],
        // An edge-on diagonal stands centred on its column, a pixel higher at
        // far zoom, two at medium and four at near than the other frames.
        _ => {
            let bottom = if a[1] > b[1] { a } else { b };
            let lift = 1 << camera.zoom.index();
            [bottom[0] - w / 2, bottom[1] - h - lift]
        }
    };
    let anchor = match (frame, a[1].cmp(&b[1])) {
        (2, _) if a[0] <= b[0] => depth.anchor(a[1], heights[0] as f32, level),
        (2, _) => depth.anchor(b[1], heights[1] as f32, level),
        (3, _) => {
            let mean = (heights[0] + heights[1]) as f32 / 2.0;
            depth.anchor((a[1] + b[1]) / 2, mean, level)
        }
        (_, std::cmp::Ordering::Less) => depth.anchor(b[1], heights[1] as f32, level),
        _ => depth.anchor(a[1], heights[0] as f32, level),
    };
    ([at[0], at[1] - raise], anchor)
}

/// How far up the original moves the strip on a marked edge-on diagonal:
/// `(92 >> (3 - zoom)) + 1`, or `+ 2` at near zoom, passed to OffsetRect
/// before the strip is drawn (0x53eb6d to 0x53ebf5).
pub(super) fn edge_on_strip_lift(zoom: crate::Zoom) -> i32 {
    let level = zoom.level() as i32;
    (92 >> (3 - level)) + if level == 3 { 2 } else { 1 }
}

/// Which side of a wall shows, as an index into `Scene::sides` (0 the
/// side its normal points to, 1 the other), from its normal turned into
/// the view. A wall shows the side facing the camera. An edge-on
/// diagonal (normal (1, −1) or (−1, 1) in the view) faces neither way and
/// shows the side facing view direction (−1, 1), as the original's runs
/// store it (0x53f6c1, turned with the view at 0x53d93a).
pub(super) fn shown_side(normal: [i32; 2]) -> usize {
    if normal[0] + normal[1] == 0 {
        usize::from(normal != [-1, 1])
    } else {
        usize::from(normal[0] + normal[1] < 0)
    }
}

/// The frame of a wall by its direction on screen, from the screen points
/// of its two ends.
fn wall_frame([a, b]: [[i32; 2]; 2]) -> usize {
    let (left, right) = if a[0] <= b[0] { (a, b) } else { (b, a) };
    if left[0] == right[0] {
        3
    } else if left[1] == right[1] {
        2
    } else if left[1] > right[1] {
        0
    } else {
        1
    }
}

/// The part of an image drawn with its left edge at screen column `x`
/// that falls within screen columns `from` (inclusive) to `to`
/// (exclusive), and how many columns were cut off its left; None if
/// nothing is left.
#[cfg(test)]
pub(super) fn within(image: &Image, x: i32, [from, to]: [i32; 2]) -> Option<(Image, i32)> {
    let width = i64::try_from(image.width).ok()?;
    let left = (i64::from(from) - i64::from(x)).clamp(0, width);
    let right = (i64::from(to) - i64::from(x)).clamp(left, width);
    if left == right {
        return None;
    }
    let (left, right) = (usize::try_from(left).ok()?, usize::try_from(right).ok()?);
    let w = right - left;
    let mut rgba = Vec::with_capacity(w * image.height * 4);
    let mut depth = image
        .depth
        .as_ref()
        .map(|_| Vec::with_capacity(w * image.height));
    for row in 0..image.height {
        let start = row * image.width;
        rgba.extend_from_slice(image.rgba.get((start + left) * 4..(start + right) * 4)?);
        if let (Some(out), Some(d)) = (depth.as_mut(), image.depth.as_ref()) {
            out.extend_from_slice(d.get(start + left..start + right)?);
        }
    }
    let part = Image {
        width: w,
        height: image.height,
        rgba,
        depth,
    };
    Some((part, i32::try_from(left).ok()?))
}

/// Image sub-rectangle `[ix0, iy0, ix1, iy1]` kept for one half of a split
/// floor tile (identical to `split_half` without cloning the image).
pub(super) fn split_half_rect(
    camera: &Camera,
    width: usize,
    height: usize,
    segments: u8,
    half: usize,
) -> [usize; 4] {
    let half_h = ((4 << camera.zoom.level()) as usize).min(height);
    let corner = ((8 << camera.zoom.level()) as usize).min(width);
    let level = (segments & lot::DESCENDING != 0) != (camera.rotation & 1 == 1);
    let [x, y] = unrotate_local(camera, if level { [4, 4] } else { [4, 12] });
    let first = if segments & lot::DESCENDING != 0 {
        x + y < 16
    } else {
        x < y
    };
    let upper = first == (half == 0);
    match (level, upper) {
        (true, true) => [0, 0, width, half_h],
        (true, false) => [0, half_h, width, height],
        (false, true) => [0, 0, corner, height],
        (false, false) => [corner, 0, width, height],
    }
}

/// One half of a floor image for a tile a diagonal wall splits: half 0
/// holds corner (0, 0) under a descending wall, or corner (0, 1) under an
/// ascending one.
#[cfg(test)]
pub(super) fn split_half(camera: &Camera, image: &Image, segments: u8, half: usize) -> Image {
    let [ix0, iy0, ix1, iy1] = split_half_rect(camera, image.width, image.height, segments, half);
    let mut out = image.clone();
    for py in 0..image.height {
        for px in 0..image.width {
            if !(ix0..ix1).contains(&px) || !(iy0..iy1).contains(&py) {
                out.rgba[(py * image.width + px) * 4 + 3] = 0;
            }
        }
    }
    out
}

/// A position inside a tile (sixteenths), from view to lot axes.
fn unrotate_local(camera: &Camera, [x, y]: [i32; 2]) -> [i32; 2] {
    match camera.rotation & 3 {
        1 => [y, 16 - x],
        2 => [16 - x, 16 - y],
        3 => [16 - y, x],
        _ => [x, y],
    }
}
