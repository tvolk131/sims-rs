//! Clean-room procedural floor/wall surface (`.flr` / `.wll`) compiler and
//! starter `House01.iff` + `Neighborhood.iff` binary builders.
//!
//! All emitted IFF 2.5 files validate cleanly through `sims_formats` (`Iff`,
//! `SpriteSet`, `LegacySpriteSet`, `Array`, `House`, `HouseView`, `Simulator`,
//! `surface_map`, `ObjectTypes`, `Objects`, `Family`, `Neighbors`, `Neighborhood`).

use crate::art::{FurnitureShape, generate_furniture_sprites};
use crate::compile::compile_antics;
use crate::encode::{
    encode_bhav, encode_dgrp, encode_iff_with_rsmp, encode_legacy_spr, encode_objd, encode_objf,
    encode_palt, encode_spr2, encode_string_table,
};
use crate::error::{Error, Result};
use crate::ir::{
    IFF_CONVERTED_FLAG, LegacySprChunk, LegacySprFrame, ObjdSpec, ObjfChunk, PaltChunk, Spr2Chunk,
    Spr2Frame, Spr2Pixel, StringEntry, StringFormat, StringTableChunk,
};
use crate::manifest::{
    SpriteSpec, TomlValue, opt_bool, opt_i16, opt_i32, opt_str, opt_u16, parse_toml, req_str,
    req_u16,
};
use sims_formats::execution::ObjectFunction;
use sims_formats::iff::ChunkData;
use std::collections::BTreeMap;

mod family;
mod lot;
mod starter;
mod surfaces;
#[cfg(test)]
mod tests;

use family::{FieldWriter, build_person_data, write_idle_interaction};
pub use family::{build_starter_neighborhood_iff, build_starter_sim_iff};
pub use lot::build_starter_house_iff;
pub use starter::{
    DOORWAY_WALL_STYLE, DoorwaySide, PORTAL_OBJECT_TYPE, PlacedObjectInfo, PlacedTileInfo,
    StarterDoorwaySpec, StarterHouseManifest, StarterPlacementSpec, StarterRoomSpec,
    StarterSimSpec, StarterWindowSpec, WINDOW_WALL_STYLE, WindowSide,
};
pub use surfaces::{
    CompiledSurfaces, FloorPattern, FloorSurfaceSpec, SurfacesManifest, WallPattern,
    WallSurfaceSpec, compile_floor_iff, compile_surfaces, compile_wall_iff,
};

/// Bare ground-level wall cell matching `sims_sim::load::BARE_GROUND_WALL`.
const BARE_GROUND_WALL: [u8; 14] = [0, 0x0f, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];

fn encode_win1252_checked(s: &str) -> Result<Vec<u8>> {
    if s.as_bytes().contains(&0) {
        return Err(Error::new(format!("C-string '{s}' contains embedded NUL")));
    }
    let (bytes, _, had_errors) = encoding_rs::WINDOWS_1252.encode(s);
    if had_errors {
        return Err(Error::new(format!(
            "string '{s}' contains characters not representable in Windows-1252"
        )));
    }
    Ok(bytes.into_owned())
}

fn write_win1252_cstr(out: &mut Vec<u8>, s: &str) -> Result<()> {
    let encoded = encode_win1252_checked(s)?;
    out.extend_from_slice(&encoded);
    out.push(0);
    Ok(())
}

fn write_padded_cstr(out: &mut Vec<u8>, s: &str) -> Result<()> {
    let encoded = encode_win1252_checked(s)?;
    out.extend_from_slice(&encoded);
    out.push(0);
    if out.len() & 1 != 0 {
        out.push(0);
    }
    Ok(())
}

fn validate_surface_filename(name: &str, ext: &str) -> Result<()> {
    let valid = !name.is_empty()
        && !name.starts_with('.')
        && !name.contains("..")
        && name.ends_with(ext)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    if !valid {
        return Err(Error::new(format!(
            "invalid surface filename '{name}' (must be plain ASCII ending in '{ext}')"
        )));
    }
    Ok(())
}

fn req_u32(t: &BTreeMap<String, TomlValue>, key: &str) -> Result<u32> {
    match t.get(key) {
        Some(TomlValue::Int(v)) => u32::try_from(*v)
            .map_err(|_| Error::new(format!("key '{key}' value {v} out of u32 range"))),
        Some(_) => Err(Error::new(format!("key '{key}' must be an integer"))),
        None => Err(Error::new(format!("missing required u32 key '{key}'"))),
    }
}

fn req_rgb(t: &BTreeMap<String, TomlValue>, key: &str) -> Result<[u8; 3]> {
    match t.get(key) {
        Some(TomlValue::Array(items)) if items.len() == 3 => {
            let mut rgb = [0u8; 3];
            for (i, item) in items.iter().enumerate() {
                let TomlValue::Int(v) = item else {
                    return Err(Error::new(format!("'{key}' elements must be integers")));
                };
                rgb[i] = u8::try_from(*v)
                    .map_err(|_| Error::new(format!("'{key}' channel {v} out of 0..=255")))?;
            }
            Ok(rgb)
        }
        _ => Err(Error::new(format!("missing or invalid [r, g, b] '{key}'"))),
    }
}
