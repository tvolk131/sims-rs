//! Skinning: places a mesh's vertices on the posed bones, in 1.91's order
//! (`0x599bf2` → `0x59a020`, then `0x59a4e9` from `0x59a196`).
//!
//! 1. **Transform.** Each binding row moves its vertices, then its blend
//!    vertices, by the row's bone (`0x59a020`–`0x59a170`: positions with
//!    the bone's rotation and translation, mode 6 of `0x5a8260`; normals
//!    with its rotation alone, mode 2). The blend vertices go into the
//!    same buffer after the mesh's own (`0x59a0bc`: `first_blend +
//!    vertex count`), so a blend's position and normal are on its bone
//!    before any blending.
//! 2. **Blend.** Then `0x59a4e9` walks the blends in the mesh's order and
//!    blends each transformed blend vertex into its transformed target
//!    (`0x59a55a`). The weight is an integer `w` in `0..=32768` (the
//!    reader gives `w / 32768`):
//!    - `w <= 0` leaves the target as it is (`0x59a565`);
//!    - `w >= 32768` copies the blend vertex's position and normal over
//!      the target's (`0x59a56b`–`0x59a59a`), with no normalizing;
//!    - otherwise each of the six coordinates becomes
//!      `((32768 − w) · target + w · blend) · (1/32768)` (the floats
//!      32768 at `0x6720ec` and 1/32768 at `0x6720e8`; `0x59a59f`–
//!      `0x59a617`), and the normal is normalized (`0x49b698`: the length
//!      is `sqrt((x² + y²) + z²)`, `0x49b6be`, and each coordinate is
//!      multiplied by `1 / length`), each operation rounded as the FPU's
//!      precision control has it.
//!
//! The port keeps that order and those three cases: it transforms a
//! blend vertex inside the blend loop, but a blend reads only its own
//! transform and its target's, and the mesh readers refuse two blends on
//! one target (where 1.91 would blend the second into the first's
//! normalized result). It blends an interior weight as
//! `target + (blend − target) · w / 32768` in floats, and normalizes
//! every normal at the end (the last pass of `skin_into`), not the
//! blended ones alone (1.91 turns the file's other normals and leaves
//! their length as it is). The two blend formulas differ by a few units
//! in the last place of the larger input coordinate. 1.91's arithmetic
//! under single precision draws other pixels on four screenshot-ratchet
//! scenes (two of them with fewer people pixels matching), so it is not
//! adopted without a capture that tells them apart (decision
//! `20261203-sims-people-materials-wiggle-and-skinning`).

use crate::appearance::Part;
use crate::math::{Transform, Vec3};
use crate::rig;

/// A mesh's vertices on the posed body: positions and unit normals, in
/// the mesh's vertex order.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Skinned {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
}

/// Places `part`'s vertices on the bones `world` (one per skeleton bone,
/// from [`rig::Pose::world`]), reusing `out`'s allocations.
pub(crate) fn skin_into(part: &Part, world: &[Transform], out: &mut Skinned) {
    let mesh = &part.mesh;
    let n = mesh.vertices.len();
    out.positions.clear();
    out.normals.clear();
    out.positions.reserve(n);
    out.normals.reserve(n);

    // Hoist the active bone transform once per contiguous bone run and append
    // via `TrustedLen` slice iterators so allocations are neither zero-filled
    // nor bounds-checked per vertex, preserving exact `f32` operation order.
    let mut start = 0usize;
    while start < n {
        let bone_idx = mesh.vertices[start].bone;
        let mut end = start + 1;
        while end < n && mesh.vertices[end].bone == bone_idx {
            end += 1;
        }
        let m = world[part.bones[bone_idx]];
        let verts = &mesh.vertices[start..end];
        out.positions
            .extend(verts.iter().map(|v| m.point(rig::position(v.position))));
        out.normals
            .extend(verts.iter().map(|v| m.vector(rig::position(v.normal))));
        start = end;
    }

    let nb = mesh.blends.len();
    let mut bstart = 0usize;
    while bstart < nb {
        let bone_idx = mesh.blends[bstart].bone;
        let mut bend = bstart + 1;
        while bend < nb && mesh.blends[bend].bone == bone_idx {
            bend += 1;
        }
        let m = world[part.bones[bone_idx]];
        for b in &mesh.blends[bstart..bend] {
            if b.weight <= 0.0 {
                continue;
            }
            let p = m.point(rig::position(b.position));
            let norm = m.vector(rig::position(b.normal));
            if b.weight >= 1.0 {
                out.positions[b.vertex] = p;
                out.normals[b.vertex] = norm;
            } else {
                out.positions[b.vertex] = out.positions[b.vertex].lerp(p, b.weight);
                out.normals[b.vertex] = out.normals[b.vertex].lerp(norm, b.weight);
            }
        }
        bstart = bend;
    }

    let (norm_chunks, norm_rem) = out.normals.as_chunks_mut::<4>();
    for nc in norm_chunks {
        for n in nc.iter_mut() {
            *n = n.normalize();
        }
    }
    for n in norm_rem {
        *n = n.normalize();
    }
}

/// Places `part`'s vertices on the bones `world` (one per skeleton bone,
/// from [`rig::Pose::world`]).
pub fn skin(part: &Part, world: &[Transform]) -> Skinned {
    let mut out = Skinned {
        positions: Vec::new(),
        normals: Vec::new(),
    };
    skin_into(part, world, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Quat;
    use crate::texture::Texture;
    use sims_core::{Ext, F32};
    use sims_formats::avatar::{Blend, Mesh, MeshBinding, Vertex};

    /// A two-bone mesh: one vertex at the origin on bone 0, facing +Z, and
    /// one blend vertex at the origin on bone 1, facing +Z, blended into it
    /// with weight `w` (of 32768), as the reader gives it.
    fn part(w: u32) -> Part {
        let mesh = Mesh {
            name: "test".into(),
            texture: String::new(),
            bones: vec!["A".into(), "B".into()],
            bindings: vec![
                MeshBinding {
                    bone: 0,
                    first_vertex: 0,
                    vertex_count: 1,
                    first_blend: 0,
                    blend_count: 0,
                },
                MeshBinding {
                    bone: 1,
                    first_vertex: 1,
                    vertex_count: 0,
                    first_blend: 0,
                    blend_count: 1,
                },
            ],
            triangles: Vec::new(),
            vertices: vec![Vertex {
                position: [0.0; 3],
                normal: [0.0, 0.0, 1.0],
                uv: [0.0; 2],
                bone: 0,
            }],
            blends: vec![Blend {
                vertex: 0,
                weight: w as f32 / 32768.0,
                position: [0.0; 3],
                normal: [0.0, 0.0, 1.0],
                bone: 1,
            }],
        };
        Part {
            appearance: "test".into(),
            bone: 0,
            bones: vec![0, 1],
            mesh,
            texture_name: None,
            texture: Texture::solid([255; 4]),
            censor: 0,
        }
    }

    /// Bone 0 ten units along +X; bone 1 twenty along +X, turned a quarter
    /// about +Y (taking +Z to +X).
    fn world() -> [Transform; 2] {
        let h = std::f32::consts::FRAC_1_SQRT_2;
        [
            Transform {
                rotation: Quat::IDENTITY,
                translation: Vec3::new(10.0, 0.0, 0.0),
            },
            Transform {
                rotation: Quat::new(0.0, h, 0.0, h),
                translation: Vec3::new(20.0, 0.0, 0.0),
            },
        ]
    }

    /// 1.91 transforms first and blends after (`0x59a020`, then `0x59a4e9`
    /// from `0x59a196`): an even blend lands halfway between the two
    /// bones' places, and its normal halfway between their turns. Blending
    /// in the file's frame first would leave the vertex on bone 0 alone.
    #[test]
    fn blends_mix_the_transformed_vertices() {
        let skinned = skin(&part(16384), &world());
        assert_eq!(skinned.positions, [Vec3::new(15.0, 0.0, 0.0)]);
        let n = skinned.normals[0];
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!((n - Vec3::new(h, 0.0, h)).length() < 1e-6, "{n:?}");
    }

    /// Weight 0 leaves the vertex (`0x59a565`); 32768 puts the blend
    /// vertex in its place (`0x59a56b`–`0x59a59a`).
    #[test]
    fn the_end_weights_keep_or_replace() {
        let kept = skin(&part(0), &world());
        assert_eq!(kept.positions, [Vec3::new(10.0, 0.0, 0.0)]);
        assert_eq!(kept.normals, [Vec3::new(0.0, 0.0, 1.0)]);
        let replaced = skin(&part(32768), &world());
        let blend = world()[1];
        assert_eq!(replaced.positions, [blend.point(Vec3::ZERO)]);
        assert_eq!(
            replaced.normals,
            [blend.vector(Vec3::new(0.0, 0.0, 1.0)).normalize()]
        );
        // A copy, not a blend at weight 1: `2²⁴ + (0.5 − 2²⁴)` rounds to 0.
        let mut far = part(32768);
        far.mesh.vertices[0].position = [16_777_216.0, 0.0, 0.0];
        far.mesh.blends[0].position = [0.5, 0.0, 0.0];
        let at_origin = [Transform::IDENTITY; 2];
        assert_eq!(skin(&far, &at_origin).positions[0].x, 0.5);
    }

    /// `0x59a59f`–`0x59a617` on the x87 under single precision, operation
    /// by operation, as `sims_core::Ext` models the FPU.
    fn oracle_coordinate(target: f32, blend: f32, w: i32) -> f32 {
        let ext = |v: f32| F32::from_f32(v).ext();
        let keep = (Ext::from_i32(32768) - Ext::from_i32(w)).single();
        let a = (keep * ext(target)).single();
        let b = (Ext::from_i32(w) * ext(blend)).single();
        let sum = (a + b).single();
        (sum * ext(1.0 / 32768.0)).to_f32().to_f32()
    }

    /// The port's interior blend (see the module documentation) stays
    /// within `4 · ε · max(|target|, |blend|)` of 1.91's single-precision
    /// arithmetic (a bound on the inputs' scale, not on the result's: a
    /// result much smaller than its inputs can be many of its own units
    /// in the last place away), and is not always 1.91's to the bit.
    #[test]
    fn an_interior_blend_stays_near_the_originals_arithmetic() {
        let coordinates = [
            0.1f32,
            -0.7,
            0.333_333_34,
            1.234_567,
            -2.5e-3,
            17.25,
            0.9999,
        ];
        let weights = [1, 7, 4096, 12345, 16384, 20000, 32767];
        let mut unlike = 0;
        for &w in &weights {
            for &target in &coordinates {
                for &blend in &coordinates {
                    let mut p = part(w as u32);
                    p.mesh.vertices[0].position = [target, 0.0, 0.0];
                    p.mesh.blends[0].position = [blend, 0.0, 0.0];
                    let at_origin = [Transform::IDENTITY; 2];
                    let got = skin(&p, &at_origin).positions[0].x;
                    let want = oracle_coordinate(target, blend, w);
                    let scale = target.abs().max(blend.abs());
                    assert!(
                        (got - want).abs() <= 4.0 * f32::EPSILON * scale,
                        "{target} {blend} {w}: {got} {want}"
                    );
                    unlike += usize::from(got.to_bits() != want.to_bits());
                }
            }
        }
        assert!(unlike > 0);
    }
}
