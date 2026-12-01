//! Skinning: places a mesh's vertices on the posed bones.
//!
//! Each vertex belongs to one bone (its binding's) and is moved with it
//! (`0x59a020`–`0x59a170`). A blended vertex also has a second position and
//! normal on another bone, with a weight in `0..=32768` (`0x59a4e9`,
//! `0x59a55a`–`0x59a625`): `weight <= 0` skips blending (`0x59a565`),
//! `weight >= 32768` copies the secondary bone's position and normal directly
//! (`0x59a56b`–`0x59a59a`), and interior weights `1..32768` interpolate
//! `weight / 32768` toward the blend and re-normalize the normal (`0x49b698`,
//! `0x59a59f`–`0x59a625`).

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
