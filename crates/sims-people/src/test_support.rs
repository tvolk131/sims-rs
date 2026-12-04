//! Fixtures several modules' unit tests share: a blank lot object, a bone
//! at rest and a mesh binding of one bone.

use sims_formats::avatar::{Bone, MeshBinding, Wiggle};

/// Object `id` of `guid` at fine `position`, with nothing else set: no
/// object data, no person, footprint and every word 0, every list empty.
/// Tests set what they read with struct update syntax.
pub(crate) fn object(id: u16, guid: u32, position: [i32; 3]) -> sims_sim::Object {
    sims_sim::Object {
        id,
        guid,
        footprint: [0; 4],
        position,
        unknown_short: 0,
        attributes: Vec::new(),
        temps: Default::default(),
        data: Vec::new(),
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: 0,
        relationships: Vec::new(),
        slots: Vec::new(),
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: None,
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    }
}

/// A bone `name` under `parent`, offset `translation` from it and not
/// turned (identity rotation), with no properties, flags or wiggle.
pub(crate) fn rest_bone(name: &str, parent: Option<usize>, translation: [f32; 3]) -> Bone {
    Bone {
        name: name.into(),
        parent,
        translation,
        rotation: [0.0, 0.0, 0.0, 1.0],
        properties: Vec::new(),
        flags: [0; 3],
        wiggle: Wiggle::default(),
    }
}

/// A mesh's only binding: its first `vertex_count` vertices to the mesh's
/// bone 0, with no blends.
pub(crate) fn one_bone_binding(vertex_count: usize) -> MeshBinding {
    MeshBinding {
        bone: 0,
        first_vertex: 0,
        vertex_count,
        first_blend: 0,
        blend_count: 0,
    }
}
