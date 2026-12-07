//! The Build planners as a live lot runs them: with its definitions, its
//! view rotation and its placement bypass.

use super::*;

impl Lot {
    /// Plans a wall drag on this lot as
    /// [`crate::plan_wall_drag_with_definitions`] does, in this lot's view
    /// rotation (rotation 0 while a co-op session is attached, as the peers
    /// plan), with the placement bypass ([`Lot::placement_bypass`]): the
    /// drag's locks (`0x4887a4`) and the `CanDelete` of the doors and
    /// windows a demolition sells (`0x43544c`) pass under it.
    pub fn plan_wall_drag(
        &self,
        corners: [[i32; 2]; 2],
        level: u8,
        style: WallStyle,
        mode: WallDragMode,
        prices: &BuildPrices,
    ) -> WallPlan {
        let definitions = Definitions {
            catalog: Some(&self.catalog),
            program: Some(&self.program),
        };
        let rotation = if self.coop.is_some() {
            0
        } else {
            self.view_rotation
        };
        walls::plan(
            &self.world,
            definitions,
            corners,
            level,
            style,
            mode,
            prices,
            rotation,
            self.placement_bypass(),
        )
    }

    /// Plans a floor edit on this lot as [`crate::plan_floor_edit`] does,
    /// with the placement bypass ([`Lot::placement_bypass`]).
    #[allow(clippy::too_many_arguments)]
    pub fn plan_floor_edit(
        &self,
        start_tile: [i32; 2],
        end_tile: [i32; 2],
        level: u8,
        floor_id: u16,
        mode: FloorDragMode,
        prices: &BuildPrices,
        split_half: Option<u8>,
    ) -> FloorPlan {
        floors::plan_floor(
            &self.world,
            [start_tile, end_tile],
            level,
            floor_id,
            mode,
            prices,
            split_half,
            self.placement_bypass(),
        )
    }

    /// Plans a wallpaper edit on this lot as [`crate::plan_wallpaper_edit`]
    /// does, with the placement bypass ([`Lot::placement_bypass`]).
    pub fn plan_wallpaper_edit(
        &self,
        faces: &[WallFace],
        level: u8,
        pattern_id: u16,
        mode: WallpaperDragMode,
        prices: &BuildPrices,
    ) -> WallpaperPlan {
        wallpaper::plan_wallpaper(
            &self.world,
            faces,
            level,
            pattern_id,
            mode,
            prices,
            self.placement_bypass(),
        )
    }

    /// The wall faces of `room_id` on `level` a Shift fill reaches on this
    /// lot ([`crate::room_wallpaper_faces`]), with the placement bypass
    /// ([`Lot::placement_bypass`]).
    pub fn room_wallpaper_faces(&self, room_id: i16, level: u8) -> Vec<WallFace> {
        wallpaper::room_faces(&self.world, room_id, level, self.placement_bypass())
    }

    /// Plans a terrain or grass edit on this lot as
    /// [`crate::plan_terrain_edit`] does, with the placement bypass
    /// ([`Lot::placement_bypass`]).
    pub fn plan_terrain_edit(
        &self,
        start: [i32; 2],
        end: [i32; 2],
        mode: TerrainMode,
        prices: &ToolPrices,
    ) -> TerrainPlan {
        terrain::plan_terrain(
            &self.world,
            [start, end],
            mode,
            prices,
            self.placement_bypass(),
        )
    }

    /// Plans a pond water edit on this lot as [`crate::plan_water_edit`]
    /// does, with the placement bypass ([`Lot::placement_bypass`]). The
    /// plan's [`WaterPlan::reference`] is the one a press on `start_tile`
    /// records now.
    pub fn plan_water_edit(
        &self,
        start_tile: [i32; 2],
        end_tile: [i32; 2],
        mode: WaterMode,
        prices: &ToolPrices,
    ) -> WaterPlan {
        let reference = water::water_press_reference(&self.world, start_tile);
        self.plan_water_drag(reference, start_tile, end_tile, mode, prices)
    }

    /// [`Lot::plan_water_edit`] for a drag whose press recorded `reference`
    /// ([`WaterPlan::reference`] of the press's plan). In paint mode
    /// (`+0x2c` clear) 1.91 records the corners of the tile under the
    /// cursor on each move while no drag is held (`0x497388` →
    /// `0x49751e..0x49758d`), so a drag starts with its press tile's.
    /// While the drag is held it records nothing, and the validator
    /// (`0x498310`) reads that copy on every move. Ground that changes
    /// under a drag therefore refuses it rather than moving its level.
    pub fn plan_water_drag(
        &self,
        reference: [u8; 4],
        start_tile: [i32; 2],
        end_tile: [i32; 2],
        mode: WaterMode,
        prices: &ToolPrices,
    ) -> WaterPlan {
        water::plan_water_with_reference(
            &self.world,
            [start_tile, end_tile],
            reference,
            mode,
            prices,
            self.land_checks(),
        )
    }

    /// Plans a pool edit on this lot as [`crate::plan_pool_edit`] does, with
    /// the placement bypass ([`Lot::placement_bypass`]) and the lot's
    /// definitions, so Pool removal refuses only a pool fixture (build type
    /// 7) on its tiles, as 1.91 does (`0x4900a6..0x4900cc`).
    pub fn plan_pool_edit(
        &self,
        start_tile: [i32; 2],
        end_tile: [i32; 2],
        mode: PoolMode,
        prices: &ToolPrices,
    ) -> PoolPlan {
        pools_roofs::plan_pool(
            &self.world,
            [start_tile, end_tile],
            mode,
            prices,
            self.land_checks(),
        )
    }

    /// Whether the Water validator refuses the drag from `start_tile` to
    /// `end_tile` on this lot outright (paint `0x498310`, remove
    /// `0x498127`), with the checks [`Lot::plan_water_edit`] uses. A drag
    /// the validator accepts that changes no tile (a paint over pond
    /// water, a removal on dry land) is not refused, though its plan is not
    /// `valid`. The Water press runs this on its own tile and starts no
    /// drag when it refuses (`0x4978d4..0x497909`).
    pub fn water_drag_refused(
        &self,
        start_tile: [i32; 2],
        end_tile: [i32; 2],
        mode: WaterMode,
    ) -> bool {
        water::water_drag_refused(
            &self.world,
            [start_tile, end_tile],
            mode,
            self.land_checks(),
        )
    }

    /// Whether the Pool validator refuses the drag from `start_tile` to
    /// `end_tile` on this lot outright (dig `0x48fa7b`, remove `0x48fe8b`),
    /// with the checks [`Lot::plan_pool_edit`] uses. A drag the validator
    /// accepts that changes no tile (a dig over pool, a removal on dry
    /// land) is not refused, though its plan is not `valid`. The Pool press
    /// runs this on its own tile and starts no drag when it refuses
    /// (`0x48f15b..0x48f190`).
    pub fn pool_drag_refused(
        &self,
        start_tile: [i32; 2],
        end_tile: [i32; 2],
        mode: PoolMode,
    ) -> bool {
        pools_roofs::pool_drag_refused(
            &self.world,
            [start_tile, end_tile],
            mode,
            self.land_checks(),
        )
    }

    fn land_checks(&self) -> LandChecks<'_> {
        LandChecks {
            bypass: self.placement_bypass(),
            definitions: Some((&self.catalog, &self.program)),
        }
    }
}
