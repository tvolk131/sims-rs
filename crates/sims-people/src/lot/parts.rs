//! Drawing a person's parts, hiding and showing people by level, censoring,
//! and projecting lot vertices.

use super::*;

/// Draws one skinned part of a person on the lot into `target`, with or
/// without room lamps, culling counter-clockwise screen-space back faces
/// as Direct3D 6's default `D3DRENDERSTATE_CULLMODE` (`D3DCULL_CCW`, never
/// overridden in `0x5ce911`–`0x5cea52`, `0x5d34c6`–`0x5d37f1`, or
/// `0x5d38d5`–`0x5d3c69`) does.
///
/// A person `tint`ed by their words ([`Tint::of_person`]) lights each
/// vertex with [`Tint::lit`] from the light they take unheld, lamps
/// included; the caller blends ([`Blended`]) when the tint does. A mesh
/// at [`MeshDetail::Low`] is not lit at all: each vertex takes shade 1,
/// so each pixel is the texel.
#[allow(clippy::too_many_arguments)]
fn draw_lot_part_scratch<T: Target + ?Sized>(
    target: &mut T,
    part: &crate::appearance::Part,
    texture: &Texture,
    skinned: &crate::skin::Skinned,
    lighting: Lighting,
    lamps: &[Lamp],
    tint: Tint,
    detail: MeshDetail,
    project: impl Fn(Vec3) -> Vec3,
    shades: &mut Vec<Shade>,
    screen: &mut Vec<Vec3>,
) {
    let towards = lighting.towards.normalize();
    shades.clear();
    if detail == MeshDetail::Low {
        shades.resize(skinned.normals.len(), Shade::Grey(1.0));
    } else if tint.lit([0.0; 3]).is_some() {
        let unheld = Lighting {
            held: false,
            ..lighting
        };
        shades.extend(skinned.normals.iter().map(|&n| {
            let light = unheld.shade_with_unit(n, towards, lamps).channels();
            Shade::Colour(tint.lit(light).unwrap_or(light))
        }));
    } else if lamps.is_empty() {
        shades.extend(
            skinned
                .normals
                .iter()
                .map(|&n| Shade::Grey(lighting.shade_unit(n, towards))),
        );
    } else {
        shades.extend(
            skinned
                .normals
                .iter()
                .map(|&n| lighting.shade_with_unit(n, towards, lamps)),
        );
    }
    draw_shaded_culled_with_texture_scratch(
        target, part, texture, skinned, shades, project, screen,
    );
}

/// [`draw_lot_part_scratch`] for one part of a person's body: uses a
/// pre-expanded 5-6-5 [`Texture`] when `part` is textured (avoiding per-pixel
/// [`Packed565`] bit-unpacking/repacking) and wraps `target` in [`Blended`]
/// when the model's meshes blend ([`Meshes::blends`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_person_part<T: Target + ?Sized>(
    target: &mut T,
    part: &crate::appearance::Part,
    texture: &Texture,
    skinned: &crate::skin::Skinned,
    lighting: Lighting,
    lamps: &[Lamp],
    meshes: Meshes,
    project: impl Fn(Vec3) -> Vec3,
    shades: &mut Vec<Shade>,
    screen: &mut Vec<Vec3>,
) {
    let (tint, detail) = (meshes.material(), meshes.detail);
    if meshes.blends() {
        draw_lot_part_scratch(
            &mut Blended(target),
            part,
            texture,
            skinned,
            lighting,
            lamps,
            tint,
            detail,
            project,
            shades,
            screen,
        );
    } else {
        draw_lot_part_scratch(
            target, part, texture, skinned, lighting, lamps, tint, detail, project, shades, screen,
        );
    }
}

#[cfg(test)]
pub(super) fn draw_lot_part<T: Target + ?Sized>(
    target: &mut T,
    part: &crate::appearance::Part,
    skinned: &crate::skin::Skinned,
    lighting: Lighting,
    lamps: &[Lamp],
    project: impl Fn(Vec3) -> Vec3,
) {
    let mut shades = Vec::new();
    let mut screen = Vec::new();
    draw_lot_part_scratch(
        target,
        part,
        &part.texture,
        skinned,
        lighting,
        lamps,
        Tint::default(),
        MeshDetail::High,
        project,
        &mut shades,
        &mut screen,
    );
}

/// Object data word 34: nonzero, the object is hidden.
const HIDDEN: usize = 34;

/// Person word 40: nonzero, a person on the level above the top one shown
/// is drawn all the same (0x4ab623).
pub(super) const SHOWN_FROM_BELOW: usize = 40;

/// Whether the object `id` is hidden (object data word 34, +0x8e).
pub(super) fn hidden(world: &World, id: u16) -> bool {
    world
        .objects
        .get(&id)
        .and_then(|o| o.data.get(HIDDEN))
        .is_some_and(|&w| w != 0)
}

/// Whether what has a 3D graphic is drawn on `tile` (x, y, level) of a lot
/// `size` tiles across with `top` the top level shown (0x4ab5c0 to
/// 0x4ab5f2): on no higher level, and not on the lot's outermost tiles.
pub(super) fn tile_shown(size: i32, tile: [i32; 3], top: i32) -> bool {
    let inner = 1..size - 1;
    tile[2] <= top && inner.contains(&tile[0]) && inner.contains(&tile[1])
}

/// [`tile_shown`] for a person, who is also drawn one level above the top
/// one while person word 40 is set (0x4ab611 to 0x4ab62b).
pub(super) fn person_shown(size: i32, tile: [i32; 3], top: i32, person: &Person) -> bool {
    tile_shown(size, tile, top)
        || (tile[2].checked_sub(1) == Some(top)
            && person.data.get(SHOWN_FROM_BELOW).is_some_and(|&w| w != 0))
}

/// `points` in the lot renderer's units ([`View::lot_point`]).
pub(super) fn person_attach(view: &View, points: &Attach) -> sims_render::PersonAttach {
    let at = |p: Option<Vec3>| p.map(|p| view.lot_point(p));
    sims_render::PersonAttach {
        palm: at(points.palm),
        head_top: at(points.head_top),
        pelvis: at(points.pelvis),
    }
}

/// The censor boxes of the skeleton `skeleton`: the parts of its
/// `<skeleton>-needs` appearance, boxes bound to its bones, each with the
/// censor bits that choose it. The original adds this appearance to every
/// person and never draws it; the censor reads where its boxes are.
pub(super) fn censor_boxes(
    assets: &Assets,
    skeleton: &sims_formats::avatar::Skeleton,
) -> Result<Vec<Part>, String> {
    let name = format!("{}-needs", skeleton.name);
    let appearance = crate::appearance::load_appearance(assets, &name)?;
    let mut parts = Vec::new();
    for binding in &appearance.bindings {
        let bone = rig::bone(skeleton, &binding.bone).ok_or_else(|| {
            format!(
                "a censor box binds to a bone the skeleton {:?} lacks",
                skeleton.name
            )
        })?;
        let mesh = crate::appearance::load_mesh(assets, &binding.mesh)?;
        let bones = mesh
            .bones
            .iter()
            .map(|b| {
                rig::bone(skeleton, b).ok_or_else(|| {
                    format!(
                        "a censor box names a bone the skeleton {:?} lacks",
                        skeleton.name
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        parts.push(Part {
            appearance: name.clone(),
            bone,
            bones,
            mesh,
            texture_name: None,
            texture: crate::texture::Texture::solid([0, 0, 0, 255]),
            censor: binding.censor,
        });
    }
    Ok(parts)
}

/// Which censor boxes a censor word chooses: the boxes whose censor bits
/// meet it, or every box (bits 0 to 6) when the word has bit 7.
fn censor_mask(word: i16) -> u32 {
    if word & 0x80 != 0 {
        0x7f
    } else {
        u32::from(word as u16)
    }
}

/// `person_id`, posed as `cached`, as the censor sees them: None unless
/// their censor word (person data word 30, `+0x5c8`) is set. The bounds
/// are those of the chosen boxes' posed vertices on the screen
/// (`0x591248`), and the position is the skeleton root's
/// ([`View::lot_point`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn censored(
    world: &World,
    assets: &Assets,
    boxes: &mut BTreeMap<String, Result<Vec<Part>, String>>,
    view: &View,
    person_id: u16,
    level: i32,
    body: &Body,
    cached: &CachedPose,
    skinned: &mut Skinned,
) -> Option<sims_render::Censored> {
    let word = world
        .objects
        .get(&person_id)?
        .person
        .as_ref()?
        .data
        .get(30)
        .copied()
        .filter(|&w| w != 0)?;
    let mask = censor_mask(word);
    let parts = boxes
        .entry(body.skeleton.name.clone())
        .or_insert_with(|| censor_boxes(assets, &body.skeleton));
    let mut bounds: Option<[f32; 4]> = None;
    if let Ok(parts) = parts {
        for part in parts.iter().filter(|p| p.censor & mask != 0) {
            skin_into(part, &cached.bones, skinned);
            for &p in &skinned.positions {
                let (fine, elevation) = view.place_on(p, level);
                let [x, y] = view.screen(fine, elevation, level);
                let b = bounds.get_or_insert([x, y, x, y]);
                *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
        }
    }
    Some(sims_render::Censored {
        id: person_id,
        bounds,
        position: view.lot_point(cached.root.translation),
        level,
    })
}

/// Projects a world point for lot rasterization: [`View::place_on`] and
/// [`View::screen`], shifted by `(+0.5, +0.5)` so [`crate::raster`]'s
/// half-integer pixel-centre sampler matches Direct3D 6's integer pixel
/// centres (`0x49b0de`, `0x5cf263`, `0x5d3b44`).
pub(super) fn project_lot_vertex(
    view: &View,
    p: Vec3,
    level: i32,
    depth: &impl Fn([f32; 2], f32, i32) -> f32,
) -> Vec3 {
    let (fine, elevation) = view.place_on(p, level);
    let [x, y] = view.screen(fine, elevation, level);
    Vec3::new(x + 0.5, y + 0.5, depth(fine, elevation, level))
}

/// Turns a fine position (or, with `size` 0, a direction) by `rotation`
/// quarter turns, as the lot renderer's `rotate_fine` does.
pub(super) fn rotate(rotation: u8, [x, y]: [f32; 2], size: f32) -> [f32; 2] {
    match rotation & 3 {
        1 => [size - y, x],
        2 => [size - x, size - y],
        3 => [y, size - x],
        _ => [x, y],
    }
}
