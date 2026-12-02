//! Build mode's drags, roof pitches and terrain overlays.

use super::*;

#[derive(Debug, Clone)]
pub(super) enum BuildDrag {
    Wall {
        start_corner: [i32; 2],
        end_corner: [i32; 2],
        style: WallStyle,
        mode: WallDragMode,
        plan: Option<WallPlan>,
    },
    Floor {
        start_tile: [i32; 2],
        end_tile: [i32; 2],
        floor_id: u16,
        mode: FloorDragMode,
        split_half: Option<u8>,
        plan: Option<FloorPlan>,
    },
    Wallpaper {
        faces: Vec<WallFace>,
        pattern_id: u16,
        mode: WallpaperDragMode,
        plan: Option<WallpaperPlan>,
    },
    Terrain {
        start: [i32; 2],
        end: [i32; 2],
        mode: TerrainMode,
        plan: Option<TerrainPlan>,
    },
    Water {
        start_tile: [i32; 2],
        end_tile: [i32; 2],
        mode: WaterMode,
        plan: Option<WaterPlan>,
    },
    Pool {
        start_tile: [i32; 2],
        end_tile: [i32; 2],
        mode: PoolMode,
        plan: Option<PoolPlan>,
    },
}

pub(super) fn parse_base_roof_from_house_bytes(bytes: &[u8]) -> Option<RoofState> {
    let iff = sims_formats::iff::Iff::parse(bytes.to_vec()).ok()?;
    let chunk = iff.get(b"HOUS", 0)?;
    let view = sims_formats::lot::HouseView::parse(iff.data(chunk)).ok()?;
    Some(RoofState::from_house_view(&view))
}

pub(super) const fn vm_roof_pitch(preset: RoofPitchPreset) -> VmRoofPitch {
    match preset {
        RoofPitchPreset::Flat => VmRoofPitch::Flat,
        RoofPitchPreset::Shallow => VmRoofPitch::Shallow,
        RoofPitchPreset::Medium => VmRoofPitch::Medium,
        RoofPitchPreset::Steep => VmRoofPitch::Steep,
    }
}

pub(super) const fn ui_roof_pitch_preset(pitch: VmRoofPitch) -> RoofPitchPreset {
    match pitch {
        VmRoofPitch::Flat => RoofPitchPreset::Flat,
        VmRoofPitch::Shallow => RoofPitchPreset::Shallow,
        VmRoofPitch::Medium => RoofPitchPreset::Medium,
        VmRoofPitch::Steep => RoofPitchPreset::Steep,
    }
}

pub(super) const fn render_roof_pitch(pitch: VmRoofPitch) -> RenderRoofPitch {
    match pitch {
        VmRoofPitch::Flat => RenderRoofPitch::Flat,
        VmRoofPitch::Shallow => RenderRoofPitch::Shallow,
        VmRoofPitch::Medium => RenderRoofPitch::Medium,
        VmRoofPitch::Steep => RenderRoofPitch::Steep,
    }
}

pub(super) fn terrain_coord_for_mode(fine: [i32; 2], active: usize, mode: TerrainMode) -> [i32; 2] {
    match mode {
        TerrainMode::RestoreGrass | TerrainMode::RemoveGrass => [fine[0] >> 4, fine[1] >> 4],
        TerrainMode::Raise
        | TerrainMode::Lower
        | TerrainMode::Level
        | TerrainMode::LevelAverage => sims_vm::snap_wall_corner(fine, active),
    }
}

pub(super) fn terrain_overlay_for_drag(
    start: [i32; 2],
    end: [i32; 2],
    mode: TerrainMode,
) -> TerrainOverlay {
    let vertex_drag_target = || {
        if start == end {
            TerrainTarget::Vertex(end)
        } else {
            let min_x = start[0].min(end[0]);
            let max_x = start[0].max(end[0]);
            let min_y = start[1].min(end[1]);
            let max_y = start[1].max(end[1]);
            TerrainTarget::Rect {
                start: [min_x.saturating_sub(1), min_y.saturating_sub(1)],
                end: [max_x, max_y],
            }
        }
    };
    match mode {
        TerrainMode::Raise => TerrainOverlay {
            tool: RenderTerrainTool::Raise,
            target: vertex_drag_target(),
        },
        TerrainMode::Lower => TerrainOverlay {
            tool: RenderTerrainTool::Lower,
            target: vertex_drag_target(),
        },
        TerrainMode::Level | TerrainMode::LevelAverage => TerrainOverlay {
            tool: RenderTerrainTool::Level,
            target: TerrainTarget::Rect { start, end },
        },
        TerrainMode::RestoreGrass => TerrainOverlay {
            tool: RenderTerrainTool::Grass,
            target: if start == end {
                TerrainTarget::Brush {
                    center: end,
                    radius: 0,
                }
            } else {
                TerrainTarget::Rect { start, end }
            },
        },
        TerrainMode::RemoveGrass => TerrainOverlay {
            tool: RenderTerrainTool::Soil,
            target: if start == end {
                TerrainTarget::Brush {
                    center: end,
                    radius: 0,
                }
            } else {
                TerrainTarget::Rect { start, end }
            },
        },
    }
}
