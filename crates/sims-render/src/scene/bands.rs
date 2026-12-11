//! Rasterizing draw commands in parallel row bands.

use super::*;
use std::sync::{Mutex, PoisonError};

pub(super) const MAX_BAND_WORKERS: usize = 8;

/// The machine's parallelism, at most [`MAX_BAND_WORKERS`]: how many bands
/// a large flush splits into, and whether a flush may draw its bands on
/// more than one thread.
pub(super) fn worker_count() -> usize {
    std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
        .clamp(1, MAX_BAND_WORKERS)
}

pub(super) fn default_band_count(width: usize, height: usize, cmd_count: usize) -> usize {
    if height < 128 || width.saturating_mul(height) < 128 * 128 || cmd_count < 32 {
        return 1;
    }
    worker_count()
}

/// Calls `draw` on every band. With `parallel` and more than one band, the
/// calling thread draws the first band and a scoped thread each of the
/// others; no thread outlives the call, so none spins or waits between
/// flushes. A band whose thread cannot be started is drawn by the calling
/// thread after its own band. Otherwise every band is drawn in order on
/// the calling thread.
pub(super) fn draw_bands<B: Send>(bands: &mut [B], parallel: bool, draw: impl Fn(&mut B) + Sync) {
    let Some((first, rest)) = bands.split_first_mut() else {
        return;
    };
    if rest.is_empty() || !parallel {
        draw(first);
        rest.iter_mut().for_each(&draw);
        return;
    }
    // Each worker's band sits behind its own lock, so that a band whose
    // thread fails to start is still reachable from here. Only one thread
    // ever takes a given lock.
    let rest: Vec<Mutex<&mut B>> = rest.iter_mut().map(Mutex::new).collect();
    let draw = &draw;
    std::thread::scope(|scope| {
        let mut unstarted = Vec::new();
        for slot in &rest {
            let started = spawn_band(scope, move || {
                draw(&mut slot.lock().unwrap_or_else(PoisonError::into_inner));
            });
            if started.is_err() {
                unstarted.push(slot);
            }
        }
        draw(first);
        for slot in unstarted {
            draw(&mut slot.lock().unwrap_or_else(PoisonError::into_inner));
        }
    });
}

fn spawn_band<'scope, 'env>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    work: impl FnOnce() + Send + 'scope,
) -> std::io::Result<()> {
    #[cfg(test)]
    if tests::FAIL_BAND_SPAWNS.with(|n| n.replace(n.get().saturating_sub(1)) > 0) {
        return Err(std::io::Error::other("band spawn failure (test)"));
    }
    std::thread::Builder::new()
        .spawn_scoped(scope, work)
        .map(drop)
}

pub(super) fn rasterize_band(
    band: &mut CanvasBand<'_>,
    cmds: &[ResolvedCmd<'_>],
    depth_table: &Depth,
    pools: Option<&Pools>,
    grass: Option<&Grass>,
) {
    let by0 = band.y0;
    let by1 = band.y1;
    for cmd in cmds {
        if cmd.y1 <= by0 || cmd.y0 >= by1 {
            continue;
        }
        match &cmd.kind {
            ResolvedCmdKind::GrassTile {
                view,
                heights,
                shades,
                colors,
                left,
                bottom,
                zoom,
                depth,
                depth_clamped,
                clip_bottom,
            } => {
                let Some(grass) = grass else {
                    continue;
                };
                if *depth > i32::from(u16::MAX) {
                    continue;
                }
                let canvas_w = i64::try_from(band.width).unwrap_or(i64::MAX);
                let x_lo = i64::try_from(band.x_lo).unwrap_or(i64::MAX);
                let x_hi = i64::try_from(band.x_hi).unwrap_or(i64::MAX);
                let by0_i32 = by0 as i32;
                let by1_i32 = by1 as i32;
                let palette = grass.packed_palette(*view);
                let blade_info = grass.tile_blade_info(*view, *zoom);
                grass::for_each_column(
                    *left,
                    *bottom,
                    *heights,
                    *shades,
                    *colors,
                    *zoom,
                    |column| {
                        if column.height <= 0
                            || i64::from(column.x) + 4 <= 0
                            || i64::from(column.x) >= canvas_w
                            || i64::from(column.x) + 4 <= x_lo
                            || i64::from(column.x) >= x_hi
                        {
                            return;
                        }
                        let clipped = column.clipped(0, *clip_bottom);
                        clipped.for_each_row_packed_in_band(
                            palette,
                            by0_i32,
                            by1_i32,
                            |row, pixels| {
                                band.plot_grass_span(column.x, row, *depth, *depth_clamped, pixels);
                            },
                        );
                        if let Some(info) = blade_info {
                            let index = ((column.x - *left) / 4) as usize;
                            grass.for_each_blade_in_band(
                                info,
                                palette,
                                &column,
                                index,
                                *clip_bottom,
                                by0_i32,
                                by1_i32,
                                |bx, top, bottom, color| {
                                    band.plot_grass_blade(
                                        bx,
                                        top,
                                        bottom,
                                        *depth,
                                        *depth_clamped,
                                        color,
                                    );
                                },
                            );
                        }
                    },
                );
            }
            ResolvedCmdKind::TerrainGrid {
                left,
                y_left,
                y_top,
                y_right,
                half_w,
                step,
                mask,
                clip_bottom,
            } => {
                let by0_i32 = by0 as i32;
                let by1_i32 = (by1 as i32).min(*clip_bottom);
                if (*mask & 1) != 0 {
                    let dy = y_top.wrapping_sub(*y_left).wrapping_shl(16) / *half_w;
                    let mut y_fp = y_left.wrapping_shl(16);
                    let mut px = *left;
                    while px < *left + *half_w {
                        let py = y_fp >> 16;
                        if py >= by0_i32 && py < by1_i32 {
                            band.plot_color(px, py, [0, 0, 0]);
                        }
                        px = px.wrapping_add(*step);
                        y_fp = y_fp.wrapping_add(dy.wrapping_mul(*step));
                    }
                }
                if (*mask & 2) != 0 {
                    let dy = y_right.wrapping_sub(*y_top).wrapping_shl(16) / *half_w;
                    let mut y_fp = y_top.wrapping_shl(16);
                    let mut px = *left + *half_w;
                    while px < *left + *half_w * 2 {
                        let py = y_fp >> 16;
                        if py >= by0_i32 && py < by1_i32 {
                            band.plot_color(px, py, [0, 0, 0]);
                        }
                        px = px.wrapping_add(*step);
                        y_fp = y_fp.wrapping_add(dy.wrapping_mul(*step));
                    }
                }
            }
            ResolvedCmdKind::RowDepthSprite {
                image,
                spans,
                at,
                columns,
                sub_rect,
                clip_bottom,
                light,
                depth,
            } => {
                let row_depth = |sy: i32| match *depth {
                    RowDepthMode::Floor { base_d, first_row } => {
                        depth_table.floor_row(base_d, first_row, sy)
                    }
                    RowDepthMode::FlatTrim {
                        view,
                        ground,
                        level,
                        flat_offset,
                        top_y,
                    } => depth_table.flat(view, ground, level, flat_offset, top_y, sy),
                };
                match *light {
                    RowLight::Flat(flat_light) => {
                        band.blit_row_depth_flat(
                            image,
                            spans,
                            *at,
                            flat_light,
                            *columns,
                            *sub_rect,
                            *clip_bottom,
                            None,
                            row_depth,
                        );
                    }
                    RowLight::FloorPools {
                        base,
                        zoom,
                        origins,
                        offset,
                    } => {
                        if let Some(pools) = pools {
                            band.blit_row_depth_shaded(
                                image,
                                spans,
                                *at,
                                |ix, iy| {
                                    let mut sum = base;
                                    for o in origins.into_iter().flatten() {
                                        sum += u32::from(pools.at(
                                            zoom,
                                            o[0] + offset[0] + ix as i32,
                                            o[1] + offset[1] + iy as i32,
                                        ));
                                    }
                                    Light::from_sum(sum)
                                },
                                *columns,
                                *sub_rect,
                                *clip_bottom,
                                None,
                                row_depth,
                            );
                        }
                    }
                }
            }
            ResolvedCmdKind::WaterOverlay {
                image,
                spans,
                at,
                clip_bottom,
                light,
                water_base,
                first_row,
            } => {
                band.draw_water_overlay(image, spans, *at, *clip_bottom, *light, None, |sy| {
                    depth_table.floor_row(*water_base, *first_row, sy)
                });
            }
            ResolvedCmdKind::ShadowMask {
                mask,
                at,
                strength,
                base_d,
                first_row,
            } => {
                band.shade_mask(mask, *at, *strength, |row| {
                    depth_table
                        .floor_row(*base_d, *first_row, row)
                        .saturating_sub(65)
                });
            }
            ResolvedCmdKind::MaskedWall {
                pattern,
                pat_spans,
                mask,
                mask_spans,
                at,
                columns,
                light,
                depth,
            } => {
                let wall_depth = match *depth {
                    WallDepthMode::Straight {
                        anchor,
                        first,
                        sprite_left,
                    } => WallDepth::Straight {
                        anchor,
                        first,
                        sprite_left,
                    },
                    WallDepthMode::Diagonal { anchor, edge_on } => {
                        WallDepth::Diagonal { anchor, edge_on }
                    }
                };
                match *light {
                    ResolvedWallLight::Flat(plain) => {
                        band.draw_wall_masked_flat(
                            pattern,
                            pat_spans,
                            mask,
                            mask_spans,
                            *at,
                            *columns,
                            plain,
                            None,
                            depth_table,
                            wall_depth,
                        );
                    }
                    ResolvedWallLight::WallPools {
                        base,
                        rise,
                        pools: wall_pools,
                    } => {
                        band.draw_wall_masked_shaded(
                            pattern,
                            pat_spans,
                            mask,
                            mask_spans,
                            *at,
                            *columns,
                            |x, y| {
                                let mut sum = base;
                                let py = y as i64 - rise;
                                for p in wall_pools.into_iter().flatten() {
                                    sum += u32::from(p.at(x as i64, py));
                                }
                                Light::from_sum(sum)
                            },
                            None,
                            depth_table,
                            wall_depth,
                        );
                    }
                }
            }
            ResolvedCmdKind::WallLeftovers { pixels, depth } => {
                for &([sx, sy], rgb) in pixels.iter() {
                    band.plot_wall_pixel(sx, sy, depth.at(depth_table, sx, sy), rgb);
                }
            }
            ResolvedCmdKind::DepthSprite {
                image,
                spans,
                at,
                flip,
                slack,
                columns,
                pen,
                shading,
                depth,
            } => match *shading {
                SpriteShading::Flat(light) => {
                    let sprite_depth = match *depth {
                        PixelDepthMode::Flat(d) => SpriteDepth::Flat(d),
                        PixelDepthMode::Sprite(anchor) => SpriteDepth::Sprite(anchor),
                        PixelDepthMode::Trim { anchor, left } => SpriteDepth::Trim { anchor, left },
                    };
                    band.blit_depth_sprite_flat(
                        image,
                        spans,
                        *at,
                        *flip,
                        light,
                        *slack,
                        *columns,
                        *pen,
                        depth_table,
                        sprite_depth,
                    );
                }
                SpriteShading::Blocked => {
                    let depth_fn = |sx: i32, sy: i32, byte: u8| match *depth {
                        PixelDepthMode::Flat(d) => Some(d),
                        PixelDepthMode::Sprite(anchor) => depth_table.sprite(anchor, byte),
                        PixelDepthMode::Trim { anchor, left } => {
                            depth_table.trim(anchor, sy, sx.saturating_sub(left), byte)
                        }
                    };
                    band.blit_depth_sprite_tinted(
                        image, spans, *at, *flip, *slack, *columns, *pen, depth_fn,
                    );
                }
                SpriteShading::Pointed => {
                    let depth_fn = |sx: i32, sy: i32, byte: u8| match *depth {
                        PixelDepthMode::Flat(d) => Some(d),
                        PixelDepthMode::Sprite(anchor) => depth_table.sprite(anchor, byte),
                        PixelDepthMode::Trim { anchor, left } => {
                            depth_table.trim(anchor, sy, sx.saturating_sub(left), byte)
                        }
                    };
                    band.blit_depth_sprite_mapped(
                        image,
                        spans,
                        *at,
                        *flip,
                        *slack,
                        *columns,
                        *pen,
                        depth_fn,
                        crate::canvas::tint_pointed,
                    );
                }
            },
            ResolvedCmdKind::LegacyColorSprite {
                image,
                at,
                flip,
                pen,
                shading,
            } => match *shading {
                SpriteShading::Flat(light) => {
                    band.blit_legacy_color_sprite(image, *at, *flip, *pen, |rgb| light.apply(rgb));
                }
                SpriteShading::Blocked => {
                    band.blit_legacy_color_sprite(
                        image,
                        *at,
                        *flip,
                        *pen,
                        crate::canvas::tint_blocked,
                    );
                }
                SpriteShading::Pointed => {
                    band.blit_legacy_color_sprite(
                        image,
                        *at,
                        *flip,
                        *pen,
                        crate::canvas::tint_pointed,
                    );
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::draw_bands;
    use std::cell::Cell;
    use std::thread::{self, ThreadId};

    thread_local! {
        /// How many of the calling thread's next band spawns fail.
        pub(super) static FAIL_BAND_SPAWNS: Cell<usize> = const { Cell::new(0) };
    }

    /// Draws eight bands, each recording its index and drawing thread.
    fn draw(parallel: bool, failing: usize) -> Vec<(usize, Option<ThreadId>)> {
        FAIL_BAND_SPAWNS.with(|n| n.set(failing));
        let mut bands: Vec<(usize, Option<ThreadId>)> = (0..8).map(|i| (i, None)).collect();
        draw_bands(&mut bands, parallel, |band| {
            assert!(band.1.is_none(), "band {} drawn twice", band.0);
            band.1 = Some(thread::current().id());
        });
        FAIL_BAND_SPAWNS.with(|n| n.set(0));
        bands
    }

    #[test]
    fn serial_bands_draw_on_the_calling_thread() {
        let me = thread::current().id();
        for (_, by) in draw(false, 0) {
            assert_eq!(by, Some(me));
        }
    }

    #[test]
    fn parallel_bands_draw_the_first_here_and_the_rest_elsewhere() {
        let me = thread::current().id();
        let bands = draw(true, 0);
        assert_eq!(bands[0].1, Some(me));
        for (i, by) in &bands[1..] {
            assert!(
                by.is_some_and(|by| by != me),
                "band {i} not drawn on a worker"
            );
        }
    }

    #[test]
    fn a_band_whose_thread_cannot_start_is_drawn_here() {
        let me = thread::current().id();
        // The first three spawns fail: bands 1 to 3 fall back to this thread.
        let bands = draw(true, 3);
        for (i, by) in &bands {
            let here = by == &Some(me);
            assert_eq!(here, *i <= 3, "band {i}: drawn here = {here}");
        }
        // Every spawn fails: every band is still drawn once, here.
        for (_, by) in draw(true, 7) {
            assert_eq!(by, Some(me));
        }
    }
}
