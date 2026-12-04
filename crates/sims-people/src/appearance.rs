//! What a person wears: the appearances its saved record names, and from
//! them the meshes and skin textures it is drawn with.
//!
//! A person's record (`sims_formats::saved_objects::Person::appearance`)
//! names five appearances, each with a texture string: the body, an
//! unused pair, the left hand, the right hand and the head. Accessories
//! follow. For example Bella Goth's body is `b004fafit_01` with
//! `BODY=b004fafitmed_fatale01`.
//!
//! An appearance is a record of an appearance catalog (`<name>.cmx.bcf`,
//! or the text form `<name>.cmx`). It binds meshes to bones, such as
//! `xskin-b004fafit_01-PELVIS-BODY` to `PELVIS`. A mesh is a `.bmf` file,
//! or failing that the text form `.skn` (the original tries the binary
//! form first, 0x59e32a, as the old prototype found:
//! legacy-final:crates/sims-content/src/avatar.rs, `mesh_resource`).
//!
//! The texture string is `KEY=texture`. A mesh whose name contains `KEY`
//! (case matters) takes that texture: `BODY` above, `HAND` for the hands
//! (`xskin-hflo-L_HAND-HANDFL`), `HEAD-HEAD` for a head. Any other mesh
//! keeps the texture its own file names, such as the glasses of a head
//! (`xskin-c006fc_nerd-HEAD-NERDSPECS`, texture `nerdspecs`). This is the
//! old prototype's reading of the original's 0x599e87
//! (legacy-final:crates/sims-content/src/saved_avatar.rs, `texture_override`).

use crate::assets::{Assets, Search};
use crate::rig;
use crate::texture::{Texture, read_bmp};
use sims_formats::avatar::catalog::{Asset, Binary};
use sims_formats::avatar::index::Kind;
use sims_formats::avatar::{
    Appearance, Catalog, Cmx, Mesh, Skeleton, read_bcf, read_bmf, read_cmx, read_skn,
};
use sims_formats::saved_objects::{Accessory, Person};
use sims_sim::{BoundSlot, PersonOutfit};
use std::collections::BTreeMap;

/// The appearances a person wears, each with its texture string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outfit {
    pub parts: Vec<(String, String)>,
}

/// The name the original writes for an empty appearance slot (the string
/// at 0x6c0fd4): the pets' body strings name their heads so (it writes it
/// over rows 3 and 31 to 33 at 0x40a5d8), and a slot with no suit is
/// listed so (0x58fc68). No catalog holds an appearance of that name, so
/// the slot binds nothing.
pub const NO_APPEARANCE: &str = "NONE";

/// Whether an outfit names a part with `name`: not empty, nor
/// [`NO_APPEARANCE`] (case-insensitive, since `0x5874ca` lowercases suit
/// names to `"none"`).
pub fn names_a_part(name: &str) -> bool {
    !name.is_empty() && !name.eq_ignore_ascii_case(NO_APPEARANCE)
}

/// Whether `outfit` holds authoritative live simulation attachment state rather
/// than an uninitialized `PersonOutfit::new()` placeholder.
///
/// Once the simulation initializes live attachments (`outfit.initialized`, set
/// by `cTSPerson::Read`, `GROWN` load skipping serialized attachments,
/// `cTSPerson::Reset`, `cTSPerson::Dress`, or live `ChangeSuit` updates), or
/// when `last_dressed != [-1; 4]` or any non-empty slot is present (migrated or
/// hand-built live outfits), `World::person_outfits` is authoritative — even if
/// all slots are currently empty.
pub fn person_outfit_is_authoritative(outfit: &PersonOutfit) -> bool {
    outfit.initialized
        || outfit.last_dressed != [-1; 4]
        || [
            outfit.body.as_ref(),
            outfit.body_alt.as_ref(),
            outfit.extra_left.as_ref(),
            outfit.extra_right.as_ref(),
            outfit.head.as_ref(),
        ]
        .into_iter()
        .flatten()
        .chain(outfit.accessories.iter())
        .any(|slot| !slot.suit.is_empty())
}

/// Non-empty bound slots of `outfit` in live attachment order (`0x599427`
/// appends each newly attached slot; `0x583559` removes the replaced entry).
///
/// Ties (such as `order == 0` on migrated saves or hand-constructed fixtures)
/// preserve `cTSPerson::Read` canonical slot order: `body`, `body_alt`,
/// `extra_left`, `extra_right`, `head`, then `accessories`.
///
/// Unlike raw fallback strings, already-bound live slots are NOT filtered
/// against [`NO_APPEARANCE`]: `0x583559` passes every non-empty suit name
/// (including a registered lowercase `"none"` appearance) byte-for-byte to
/// `0x5a044d`.
pub fn person_outfit_ordered_slots(outfit: &PersonOutfit) -> Vec<&BoundSlot> {
    let mut slots: Vec<&BoundSlot> = [
        outfit.body.as_ref(),
        outfit.body_alt.as_ref(),
        outfit.extra_left.as_ref(),
        outfit.extra_right.as_ref(),
        outfit.head.as_ref(),
    ]
    .into_iter()
    .flatten()
    .chain(outfit.accessories.iter())
    .filter(|slot| !slot.suit.is_empty())
    .collect();
    // `sort_by_key` is a stable sort, so equal `order` values (including 0)
    // keep their canonical `Read` order above.
    slots.sort_by_key(|slot| slot.order);
    slots
}

/// Iterates the non-empty `(appearance, texture)` pairs of `outfit` in live
/// attachment order ([`person_outfit_ordered_slots`]).
pub fn person_outfit_parts(outfit: &PersonOutfit) -> Vec<(&str, &str)> {
    person_outfit_ordered_slots(outfit)
        .into_iter()
        .map(|slot| (slot.suit.as_str(), slot.texture.as_str()))
        .collect()
}

impl Outfit {
    /// The appearances bound on a live simulation [`PersonOutfit`]
    /// (`World::person_outfits`, written by `cTSPerson::Dress` at `0x58a178`
    /// and `cTSPerson::Read` at `0x591a52`), in live attachment order
    /// ([`person_outfit_ordered_slots`]).
    pub fn from_person_outfit(outfit: &PersonOutfit) -> Self {
        Self {
            parts: person_outfit_ordered_slots(outfit)
                .into_iter()
                .map(|slot| (slot.suit.clone(), slot.texture.clone()))
                .collect(),
        }
    }

    /// The appearances a saved person record names, in `cTSPerson::Read` order:
    /// body `[0..2]`, secondary body `[2..4]`, left hand `[4..6]`, right hand
    /// `[6..8]`, head `[8..10]`, then the accessories. Empty names and
    /// [`NO_APPEARANCE`] are skipped.
    pub fn from_person(person: &Person) -> Self {
        let a = &person.appearance;
        let mut parts: Vec<(String, String)> = [(0, 1), (2, 3), (4, 5), (6, 7), (8, 9)]
            .into_iter()
            .map(|(m, t)| (a[m].clone(), a[t].clone()))
            .collect();
        parts.extend(
            person
                .accessories
                .iter()
                .map(|x| (x.name.clone(), x.binding.clone())),
        );
        parts.retain(|(name, _)| names_a_part(name));
        Self { parts }
    }

    /// The default outfit a person type's body strings give, for a person
    /// whose record names none (a person a script made, before anything
    /// chose its clothes): the body (row 1), left hand (row 17), right
    /// hand (row 18) and head (row 2), counting from 0, each written
    /// `appearance,KEY=texture`. A row may hold a second descriptor after
    /// a `;`; the first is the everyday one. Empty names and [`NO_APPEARANCE`]
    /// are skipped.
    pub fn from_body_strings(strings: &[String]) -> Self {
        let mut parts: Vec<(String, String)> = [1, 17, 18, 2]
            .into_iter()
            .filter_map(|row| strings.get(row))
            .map(|s| body_string(s))
            .collect();
        parts.retain(|(name, _)| names_a_part(name));
        Self { parts }
    }

    /// Appends any renderable `accessories` (skipping empty and
    /// [`NO_APPEARANCE`] names) onto this outfit.
    pub fn with_accessories(mut self, accessories: &[Accessory]) -> Self {
        self.parts.extend(
            accessories
                .iter()
                .filter(|x| names_a_part(&x.name))
                .map(|x| (x.name.clone(), x.binding.clone())),
        );
        self
    }

    /// Preserves a saved person record's secondary body (`appearance[2..4]`,
    /// inserted right after the primary body slot) and renderable
    /// `accessories` when the fallback path built default clothes from body
    /// strings because `appearance[0]` was empty.
    pub fn with_saved_extras(mut self, person: &Person) -> Self {
        if names_a_part(&person.appearance[2]) {
            let at = usize::from(!self.parts.is_empty());
            self.parts.insert(
                at,
                (person.appearance[2].clone(), person.appearance[3].clone()),
            );
        }
        self.with_accessories(&person.accessories)
    }
}

/// A body string's everyday appearance and its texture string: the part
/// before any `;`, split at its first `,` (see
/// [`Outfit::from_body_strings`]).
pub fn body_string(s: &str) -> (String, String) {
    let first = s.split_once(';').map_or(s, |(a, _)| a);
    match first.split_once(',') {
        Some((name, textures)) => (name.trim().to_owned(), textures.trim().to_owned()),
        None => (first.trim().to_owned(), String::new()),
    }
}

/// One mesh to draw, bound to the skeleton.
#[derive(Debug, Clone)]
pub struct Part {
    /// The appearance the mesh belongs to.
    pub appearance: String,
    /// The bone the appearance binds the mesh to.
    pub bone: usize,
    /// For each bone the mesh names, the skeleton's bone.
    pub bones: Vec<usize>,
    pub mesh: Mesh,
    /// The texture's name, or None when the mesh has none.
    pub texture_name: Option<String>,
    pub texture: Texture,
    /// The appearance marks the binding as censored (a part shown only
    /// with the censor off).
    pub censor: u32,
}

/// A person ready to pose: its skeleton and the meshes it wears.
#[derive(Debug, Clone)]
pub struct Body {
    pub skeleton: Skeleton,
    pub parts: Vec<Part>,
}

/// Native fallback material name (`0x5d1486`: `s_Flesh_006d63bc`) selected
/// when the texture chosen by `0x599955` fails to load.
const FALLBACK_MATERIAL: &str = "Flesh";
/// Native default material name (`0x5d1486`: `s_default_006c0a4c`) selected
/// when a mesh has no texture name.
const DEFAULT_MATERIAL: &str = "default";

/// The colour and power fields of the 0x50-byte material record Direct3D 6
/// takes (`D3DMATERIAL`; the record's size word and texture handle are not
/// kept): the colours as (red, green, blue, alpha) and the specular power.
/// [`builtin_material`] gives the one `0x5d41db` fills for a built-in name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    /// Record `+0x04`.
    pub diffuse: [f32; 4],
    /// Record `+0x14`.
    pub ambient: [f32; 4],
    /// Record `+0x24`.
    pub specular: [f32; 4],
    /// Record `+0x34`.
    pub emissive: [f32; 4],
    /// Record `+0x44`.
    pub power: f32,
}

impl Material {
    /// The white material: diffuse and ambient (1, 1, 1, 1), specular and
    /// emissive 0, power 5. It is what `0x5d41db` fills for `"default"` and
    /// `"white"` (`0x5d452b`), and what every textured material starts as
    /// (`0x5d44dc` asks `0x5d41db` for `"default"`, and `0x5d44ed` attaches
    /// the bitmap with `0x5d47f9`).
    ///
    /// It is also what every material of a person's model ends as. The
    /// model's build (`0x58a178`), on its normal path (two early exits skip
    /// this; decision `20261203-sims-people-materials-wiggle-and-skinning`),
    /// ends by passing the model's stored tint
    /// flags to `0x5a1a8f` (`0x58d75e`–`0x58d776`), and with none set
    /// `0x5a1a8f` overwrites the diffuse, ambient, specular and emissive
    /// colours of every material of every mesh with these (`0x5a1abb`–
    /// `0x5a1bb3`), keeping the texture (`0x5d484a`) and the power. A tint
    /// overwrites them with its colour instead ([`crate::tint`]). So no
    /// built-in material's own colours reach a person's pixels: a person's
    /// mesh drawn with a built-in material is white ([`Body::load_lenient`]).
    pub const WHITE: Self = Self {
        diffuse: [1.0; 4],
        ambient: [1.0; 4],
        specular: [0.0; 4],
        emissive: [0.0; 4],
        power: 5.0,
    };

    /// The diffuse colour as 8-bit RGBA, each channel `round(255 · c)`.
    pub fn diffuse_rgba(&self) -> [u8; 4] {
        self.diffuse
            .map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8)
    }
}

/// The record `0x5d41db` fills for a case-sensitive built-in untextured
/// material name, which it checks before any bitmap lookup (`0x5cfeda`).
///
/// It clears the 0x50 bytes and sets the size word to 0x50
/// (`0x5d41f0`–`0x5d4205`), then for each name the diffuse colour and the
/// ambient colour, the ambient's alpha 1 (`0x5d456a`) and the power 5
/// (`0x5d4575`). Specular and emissive stay 0. Every diffuse alpha is 1.
///
/// The ambient is the diffuse for every name but three:
///
/// | name | diffuse (RGB) | ambient (RGB) |
/// | --- | --- | --- |
/// | `Jeans` | `0x3ea6a6a7`, `0x3ef8f8f9`, `0x3f33b3b4` | `0x3e808081`, `0x3e868687`, `0x3eb2b2b3` (`0x5d43a0`–`0x5d43ae`) |
/// | `Shoes` | `0x3de8e8e9` × 3 (`[0x67363c]`) | 0, 0, 0 (`0x5d43df`–`0x5d43e9`) |
/// | `T-shirt` | `0x3f72f2f3`, `0x3f65e5e6` × 2 (`[0x673638]`) | `0x3f47c7c8`, `0x3f65e5e6` × 2 (`0x5d440e`, `0x5d4564`) |
///
/// None of the three is named by a shipped mesh. The only built-in name a
/// shipped mesh gives is `"white"` (the censor boxes). Nor do these colours
/// reach a person's pixels: see [`Material::WHITE`].
pub fn builtin_material(name: &str) -> Option<Material> {
    let f = f32::from_bits;
    let (diffuse, ambient) = match name {
        "red" => ([1.0, 0.0, 0.0], None),
        "blue" => ([0.0, 0.0, 1.0], None),
        "black" => ([0.0, 0.0, 0.0], None),
        // `[0x666578]`.
        "grey" | "gray" => ([0.5, 0.5, 0.5], None),
        "yellow" => ([1.0, 1.0, 0.0], None),
        "green" => ([0.0, 1.0, 0.0], None),
        "default" | "white" => ([1.0, 1.0, 1.0], None),
        // `[0x666a40]` and 0.1 (`0x3dcccccd`).
        "BeigeMatte" => ([0.6, 0.6, 0.1], None),
        "Jeans" => (
            [f(0x3ea6_a6a7), f(0x3ef8_f8f9), f(0x3f33_b3b4)],
            Some([f(0x3e80_8081), f(0x3e86_8687), f(0x3eb2_b2b3)]),
        ),
        "Shoes" => ([f(0x3de8_e8e9); 3], Some([0.0; 3])),
        "T-shirt" => (
            [f(0x3f72_f2f3), f(0x3f65_e5e6), f(0x3f65_e5e6)],
            Some([f(0x3f47_c7c8), f(0x3f65_e5e6), f(0x3f65_e5e6)]),
        ),
        "Flesh" => ([f(0x3f75_f5f6), f(0x3f38_b8b9), f(0x3f2a_aaab)], None),
        // `[0x666a44]`.
        "Roof" => ([0.4, f(0x3eb4_b4b5), f(0x3ea4_a4a5)], None),
        _ => return None,
    };
    let ambient = ambient.unwrap_or(diffuse);
    Some(Material {
        diffuse: [diffuse[0], diffuse[1], diffuse[2], 1.0],
        ambient: [ambient[0], ambient[1], ambient[2], 1.0],
        specular: [0.0; 4],
        emissive: [0.0; 4],
        power: 5.0,
    })
}

/// A built-in material's diffuse colour as 8-bit RGBA
/// ([`builtin_material`], [`Material::diffuse_rgba`]).
pub fn builtin_material_rgba(name: &str) -> Option<[u8; 4]> {
    builtin_material(name).map(|m| m.diffuse_rgba())
}

/// The texture a person's mesh is drawn with for the material `name`
/// when it is a built-in one: a white texel, as the model's build leaves
/// every material white ([`Material::WHITE`]), and a built-in material
/// has no bitmap.
fn builtin_person_texture(name: &str) -> Option<Texture> {
    builtin_material(name).map(|_| Texture::solid(Material::WHITE.diffuse_rgba()))
}

impl Body {
    /// Loads the skeleton named `skeleton` ([`load_skeleton`], such as
    /// `adult`) and every part of `outfit`.
    pub fn load(assets: &Assets, skeleton: &str, outfit: &Outfit) -> Result<Self, String> {
        let skeleton = load_skeleton(assets, skeleton)?;
        let mut parts = Vec::new();
        for (name, textures) in &outfit.parts {
            let (appearance, path) = load_appearance_on_path(assets, name)?;
            for binding in &appearance.bindings {
                let bone = rig::bone(&skeleton, &binding.bone).ok_or_else(|| {
                    format!(
                        "the appearance {name:?} binds to the bone {:?}, which the skeleton \
                         {:?} lacks",
                        binding.bone, skeleton.name
                    )
                })?;
                let mesh = load_mesh_in(assets, &binding.mesh, path)?;
                let bones = mesh
                    .bones
                    .iter()
                    .map(|b| {
                        rig::bone(&skeleton, b).ok_or_else(|| {
                            format!("the mesh {:?} names the missing bone {b:?}", mesh.name)
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let texture_name = texture_for(&binding.mesh, textures)
                    .or_else(|| (!mesh.texture.is_empty()).then(|| mesh.texture.clone()));
                let texture = match &texture_name {
                    Some(t) => load_texture(assets, t)?,
                    None => Texture::solid([200, 200, 200, 255]),
                };
                parts.push(Part {
                    appearance: name.clone(),
                    bone,
                    bones,
                    mesh,
                    texture_name,
                    texture,
                    censor: binding.censor,
                });
            }
        }
        Ok(Self { skeleton, parts })
    }

    /// Like [`Body::load`], matching `Sims.exe`'s per-slot and per-binding
    /// resilience (`0x583559`, `0x595629`, `0x599955`, `0x5d1486`): an
    /// unresolved appearance, bone, or mesh is skipped with a warning rather
    /// than hiding the entire person, and when the selected texture (matched
    /// non-empty override, or else the mesh's own texture) fails to load,
    /// `0x5d1486` takes the built-in `"Flesh"`. A built-in material is drawn
    /// white ([`Material::WHITE`]). Returns
    /// `Err` only when the skeleton itself cannot load or when every attempted
    /// part fails to load.
    pub fn load_lenient(
        assets: &Assets,
        skeleton: &str,
        outfit: &Outfit,
    ) -> Result<(Self, Vec<String>), String> {
        Self::load_lenient_with(
            assets,
            skeleton,
            outfit
                .parts
                .iter()
                .map(|(name, textures)| (name.as_str(), textures.as_str(), None, false)),
        )
    }

    /// Loads a live [`PersonOutfit`] in exact attachment order
    /// ([`person_outfit_ordered_slots`]), resolving each bound slot against
    /// its VM-selected catalog (`BoundSlot::catalog`) and exact byte name
    /// (`0x5a044d`), with `0x583559` / `0x595629` / `0x599955` / `0x5d1486`
    /// resilience.
    pub fn load_lenient_live(
        assets: &Assets,
        skeleton: &str,
        outfit: &PersonOutfit,
    ) -> Result<(Self, Vec<String>), String> {
        let slots = person_outfit_ordered_slots(outfit);
        Self::load_lenient_with(
            assets,
            skeleton,
            slots.into_iter().map(|slot| {
                (
                    slot.suit.as_str(),
                    slot.texture.as_str(),
                    slot.catalog.as_deref(),
                    true,
                )
            }),
        )
    }

    fn load_lenient_with<'a>(
        assets: &Assets,
        skeleton: &str,
        slots: impl IntoIterator<Item = (&'a str, &'a str, Option<&'a str>, bool)>,
    ) -> Result<(Self, Vec<String>), String> {
        let skeleton = load_skeleton(assets, skeleton)?;
        let mut parts = Vec::new();
        let mut warnings = Vec::new();
        let mut first_slot_error: Option<String> = None;
        for (name, textures, catalog, exact_live) in slots {
            let appearance = if exact_live {
                load_appearance_live_on_path(assets, name, catalog)
            } else {
                load_appearance_on_path(assets, name)
            };
            let (appearance, path) = match appearance {
                Ok(found) => found,
                Err(e) => {
                    if first_slot_error.is_none() {
                        first_slot_error = Some(e.clone());
                    }
                    warnings.push(e);
                    continue;
                }
            };
            for binding in &appearance.bindings {
                let Some(bone) = rig::bone(&skeleton, &binding.bone) else {
                    let msg = format!(
                        "the appearance {name:?} binds to the bone {:?}, which the skeleton \
                         {:?} lacks",
                        binding.bone, skeleton.name
                    );
                    if first_slot_error.is_none() {
                        first_slot_error = Some(msg.clone());
                    }
                    warnings.push(msg);
                    continue;
                };
                let mesh = match load_mesh_in(assets, &binding.mesh, path) {
                    Ok(mesh) => mesh,
                    Err(e) => {
                        if first_slot_error.is_none() {
                            first_slot_error = Some(e.clone());
                        }
                        warnings.push(e);
                        continue;
                    }
                };
                let bones = match mesh
                    .bones
                    .iter()
                    .map(|b| {
                        rig::bone(&skeleton, b).ok_or_else(|| {
                            format!("the mesh {:?} names the missing bone {b:?}", mesh.name)
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()
                {
                    Ok(bones) => bones,
                    Err(e) => {
                        if first_slot_error.is_none() {
                            first_slot_error = Some(e.clone());
                        }
                        warnings.push(e);
                        continue;
                    }
                };
                // 0x599955 picks one material/texture name: a matched non-empty
                // override from 0x599e87, or else the mesh's own texture (when
                // empty, 0x5d1486 selects built-in "default"). 0x5cfeda checks
                // case-sensitive built-in materials (`0x5d41db`) BEFORE image
                // lookup, and on a missing image 0x5d1486 falls back to
                // built-in "Flesh" (never back to mesh.texture). A built-in
                // material has no bitmap, and the model's build leaves every
                // material white (`Material::WHITE`), so it draws white.
                let selected_tex = texture_for(&binding.mesh, textures)
                    .or_else(|| (!mesh.texture.is_empty()).then(|| mesh.texture.clone()));
                let builtin = |name: &str| {
                    let texture = builtin_person_texture(name).expect("a built-in material");
                    (Some(name.to_owned()), texture)
                };
                let (texture_name, texture) = match selected_tex {
                    Some(t) if builtin_material(&t).is_some() => builtin(&t),
                    Some(t) => match load_texture(assets, &t) {
                        Ok(tex) => (Some(t), tex),
                        Err(e) => {
                            warnings.push(e);
                            builtin(FALLBACK_MATERIAL)
                        }
                    },
                    None => builtin(DEFAULT_MATERIAL),
                };
                parts.push(Part {
                    appearance: name.to_owned(),
                    bone,
                    bones,
                    mesh,
                    texture_name,
                    texture,
                    censor: binding.censor,
                });
            }
        }
        if parts.is_empty()
            && let Some(err) = first_slot_error
        {
            return Err(err);
        }
        Ok((Self { skeleton, parts }, warnings))
    }
}

/// The texture a texture string gives the mesh `mesh`: the part after the
/// first `=`, if the part before it is in the mesh's name (0x599e87).
/// None when the string gives the mesh nothing, and the mesh's own
/// texture is used.
pub fn texture_for(mesh: &str, textures: &str) -> Option<String> {
    if mesh.is_empty() {
        return None;
    }
    let (key, value) = textures.split_once('=')?;
    (mesh.contains(key) && !value.is_empty()).then(|| value.to_owned())
}

/// The skeleton named `name`, from `<name>-skeleton.cmx.bcf` or, when no
/// file has that name, `<name>_skeleton.cmx.bcf`.
///
/// The original keys skeletons by the name inside the file, not the
/// file's: the avatar registry's scan at startup (0x59f844, through the
/// reader 0x59f087) reads every skeleton file of its folders. People's
/// files are named with a hyphen; the pets' (in the shared expansion
/// archive's skeletons folder) with an underscore.
///
/// A file that cannot be read, or holds no skeleton of that name, does
/// not end the search: the next file is tried, as the registry finds the
/// name in whichever file holds it.
pub fn load_skeleton(assets: &Assets, name: &str) -> Result<Skeleton, String> {
    let files = skeleton_files(name);
    let mut tried: Vec<&String> = files.iter().filter(|f| assets.contains(f)).collect();
    if tried.is_empty() {
        // Neither is listed: the hyphened name is read as before, for
        // its error.
        tried.push(&files[0]);
    }
    named_skeleton(
        tried.into_iter().map(|file| {
            let read = assets
                .read(file)
                .and_then(|bytes| read_bcf(&bytes).map_err(|e| format!("{file}: {e}")))
                .map(|catalog| catalog.skeletons);
            (file.as_str(), read)
        }),
        name,
    )
}

/// The first skeleton named `name` (ignoring case) in `files`, each a
/// file name and its skeletons (or why they could not be read), in the
/// order they are tried. When none has it, every file's reason.
fn named_skeleton<'a>(
    files: impl IntoIterator<Item = (&'a str, Result<Vec<Skeleton>, String>)>,
    name: &str,
) -> Result<Skeleton, String> {
    let mut reasons = Vec::new();
    for (file, skeletons) in files {
        match skeletons {
            Ok(skeletons) => match skeletons
                .into_iter()
                .find(|s| s.name.eq_ignore_ascii_case(name))
            {
                Some(skeleton) => return Ok(skeleton),
                None => reasons.push(format!("{file} holds no skeleton named {name:?}")),
            },
            Err(e) => reasons.push(e),
        }
    }
    Err(reasons.join("; "))
}

/// The files that may hold the skeleton `name`, in the order they are
/// tried ([`load_skeleton`]).
fn skeleton_files(name: &str) -> [String; 2] {
    [
        format!("{name}-skeleton.cmx.bcf"),
        format!("{name}_skeleton.cmx.bcf"),
    ]
}

/// The appearance named `name`, from the catalog the original takes it
/// from.
///
/// The original loads every catalog in its search folders at startup and
/// keeps the first appearance of each name: a later record of a name
/// already loaded is released (0x59f087, the records' loop, and 0x5954a5).
/// Its file list takes the folders in the registry's order
/// ([`Search::Skins`]) and in each folder both kinds of catalog, text
/// (`.cmx`) and binary (`.bcf`): 0x59f844 lists them in one call
/// (0x5c1a7d, folder by folder through 0x5c1ab3 and 0x5c1af4) for one
/// file group, whose extensions are both kinds (0x59e139..0x59e15b), and
/// skips a file name already listed from an earlier folder (0x5c11d6).
/// `load_order` puts the install's catalogs in that order and `index`
/// keeps the first of each name, so an appearance the base game's skins
/// and an expansion both give is found in `GameData/Skins`, whichever
/// kind of catalog each holds it in, as in the original.
///
/// Two things are approximated. Files in one folder are taken in name
/// order; the original's order there is its file map's, which is not
/// ported, and no folder of the install holds two catalogs that give the
/// same appearance. And catalogs in folders the original does not search
/// (such as an expansion's object folder) are loaded after all the others,
/// where the original may not load them at all.
pub fn load_appearance(assets: &Assets, name: &str) -> Result<Appearance, String> {
    load_appearance_on_path(assets, name).map(|(appearance, _)| appearance)
}

/// [`load_appearance`], with the search path its meshes are looked up on
/// ([`load_mesh_in`]): the path its catalog was read on. The original
/// keeps that path in the appearance (+0x10): the registry's path for one
/// the registry read (0x59f844 is given 0x6f6bc0), the index's for one
/// an index named (0x5a0212 is given 0x6f6bbc, and 0x59fc48 records it in
/// the placeholder, 0x5a2326); its mesh loader 0x59e32a looks the mesh up
/// on that path (0x59e1b6, 0x59e59b).
pub(crate) fn load_appearance_on_path(
    assets: &Assets,
    name: &str,
) -> Result<(Appearance, Search), String> {
    let (file, resource) = appearance_index(assets)
        .get(&name.to_ascii_lowercase())
        .ok_or_else(|| format!("no catalog holds the appearance {name:?}"))?;
    let bytes = resource.read().map_err(|e| format!("{file}: {e}"))?;
    let appearance = parse_catalog(file, &bytes)?
        .appearances
        .into_iter()
        .find(|a| a.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("{file} no longer holds the appearance {name:?}"))?;
    Ok((appearance, assets.path_of(&assets.folder(resource))))
}

/// Resolves a live simulation appearance slot (`BoundSlot`), honoring the
/// VM-selected catalog location (`catalog`, from `AvatarRegistry` / runtime
/// `.ndx` loads) when present and matching appearance names byte-for-byte
/// (`0x5a044d`, against `0x594d73`/`0x5950f5`-lowercased catalog entries).
pub fn load_appearance_live(
    assets: &Assets,
    name: &str,
    catalog: Option<&str>,
) -> Result<Appearance, String> {
    load_appearance_live_on_path(assets, name, catalog).map(|(appearance, _)| appearance)
}

/// [`load_appearance_live`], with the search path its meshes are looked
/// up on, as [`load_appearance_on_path`] gives it: the path of the
/// catalog's folder.
pub(crate) fn load_appearance_live_on_path(
    assets: &Assets,
    name: &str,
    catalog: Option<&str>,
) -> Result<(Appearance, Search), String> {
    if let Some(loc) = catalog {
        let bytes = assets.read_location(loc)?;
        let appearance = parse_vm_appearances(loc, &bytes)?
            .into_iter()
            .find(|a| a.name == name)
            .ok_or_else(|| format!("{loc} holds no appearance named {name:?}"))?;
        let path = assets.find_location(loc).map_or(Search::Skins, |resource| {
            assets.path_of(&assets.folder(resource))
        });
        return Ok((appearance, path));
    }
    if name.bytes().any(|b| b.is_ascii_uppercase()) {
        return Err(format!("no catalog holds the appearance {name:?}"));
    }
    let (file, resource) = appearance_index(assets)
        .get(name)
        .ok_or_else(|| format!("no catalog holds the appearance {name:?}"))?;
    let bytes = resource.read().map_err(|e| format!("{file}: {e}"))?;
    let appearance = parse_vm_appearances(file, &bytes)?
        .into_iter()
        .find(|a| a.name == name)
        .ok_or_else(|| format!("{file} holds no appearance named {name:?}"))?;
    Ok((appearance, assets.path_of(&assets.folder(resource))))
}

/// Parses all appearance records from a `.cmx` or `.bcf` catalog using the
/// exact VM readers (`Cmx` / `Binary`: lowercasing appearance names per
/// `0x594d73`/`0x5950f5`, tolerating mixed skeleton/appearance/animation `.bcf`
/// catalogs, and keeping records decoded before any trailing error).
fn parse_vm_appearances(file: &str, bytes: &[u8]) -> Result<Vec<Appearance>, String> {
    let mut out = Vec::new();
    if file.to_ascii_lowercase().ends_with(".bcf") {
        let mut binary = Binary::new(bytes);
        let skel_count = binary
            .count(Kind::Skeleton)
            .map_err(|e| format!("{file}: {e}"))?
            .ok_or_else(|| format!("{file}: missing BCF skeleton count"))?;
        for _ in 0..skel_count {
            binary
                .read(Kind::Skeleton)
                .map_err(|e| format!("{file}: {e}"))?;
        }
        let app_count = binary
            .count(Kind::Appearance)
            .map_err(|e| format!("{file}: {e}"))?
            .ok_or_else(|| format!("{file}: missing BCF appearance count"))?;
        for _ in 0..app_count {
            match binary.read(Kind::Appearance) {
                Ok(Asset::Appearance(a)) => out.push(a),
                Ok(_) => {}
                Err(e) => {
                    if out.is_empty() {
                        return Err(format!("{file}: {e}"));
                    }
                    break;
                }
            }
        }
        Ok(out)
    } else {
        let mut cmx = Cmx::new(bytes).map_err(|e| format!("{file}: {e}"))?;
        let skel_count = cmx
            .count(Kind::Skeleton)
            .map_err(|e| format!("{file}: {e}"))?
            .ok_or_else(|| format!("{file}: missing CMX skeleton count"))?;
        if skel_count > 0 {
            cmx.read(Kind::Skeleton)
                .map_err(|e| format!("{file}: {e}"))?;
        }
        let Some(app_count) = cmx
            .count(Kind::Appearance)
            .map_err(|e| format!("{file}: {e}"))?
        else {
            return Ok(out);
        };
        for _ in 0..app_count {
            match cmx.read(Kind::Appearance) {
                Ok(Asset::Appearance(a)) => out.push(a),
                Ok(_) => {}
                Err(e) => {
                    if out.is_empty() {
                        return Err(format!("{file}: {e}"));
                    }
                    break;
                }
            }
        }
        Ok(out)
    }
}

/// The name of every appearance the install's catalogs give, in
/// lowercase and in name order (see [`load_appearance`]). Reads every
/// catalog the first time.
pub fn appearance_names(assets: &Assets) -> impl Iterator<Item = &str> {
    appearance_index(assets).keys().map(String::as_str)
}

/// Where each appearance is loaded from, built on first use using a
/// scan-scoped [`sims_content::ArchivePool`] and parallel worker threads while
/// preserving exact deterministic [`load_order`] precedence (first-seen wins).
fn appearance_index(assets: &Assets) -> &BTreeMap<String, (String, sims_content::Resource)> {
    assets.appearances(|| {
        let workers = std::thread::available_parallelism()
            .map(usize::from)
            .unwrap_or(1)
            .clamp(1, 8);
        build_appearance_index(assets, workers)
    })
}

fn build_appearance_index(
    assets: &Assets,
    max_workers: usize,
) -> BTreeMap<String, (String, sims_content::Resource)> {
    let mut files = Vec::new();
    for file in assets.names().filter(|n| is_catalog(n)) {
        for resource in assets.sources(file) {
            let rank = assets.rank(Search::Skins, &assets.folder(resource));
            files.push((file.to_owned(), rank, resource.clone()));
        }
    }
    let ordered = load_order(files);
    let pool = sims_content::ArchivePool::new();
    let decode_one = |(file, resource): &(String, sims_content::Resource)| -> Vec<String> {
        // Binary catalogs whose first 8 bytes are all zero hold 0 skeletons
        // and 0 appearances (typically pure-animation `.cmx.bcf` files), so
        // they contribute no entries to the appearance index. Small archive
        // members (<= 512 B, covering nearly all appearance `.cmx.bcf` files)
        // are read in one `pread` to avoid a second syscall.
        let bytes = if file.ends_with(".bcf") {
            if resource.member.as_ref().is_some_and(|m| m.size <= 512) {
                let Ok(bytes) = resource.read_with(&pool) else {
                    return Vec::new();
                };
                if bytes.len() < 8 || bytes[..8] == [0; 8] {
                    return Vec::new();
                }
                bytes
            } else {
                let Ok(head) = resource.read_head_with(&pool, 8) else {
                    return Vec::new();
                };
                if head.len() < 8 || head == [0; 8] {
                    return Vec::new();
                }
                let Ok(bytes) = resource.read_with(&pool) else {
                    return Vec::new();
                };
                bytes
            }
        } else {
            let Ok(bytes) = resource.read_with(&pool) else {
                return Vec::new();
            };
            bytes
        };
        let Ok(catalog) = parse_catalog(file, &bytes) else {
            return Vec::new();
        };
        catalog
            .appearances
            .into_iter()
            .map(|a| a.name.to_ascii_lowercase())
            .collect()
    };
    let workers = if ordered.len() <= 1 {
        1
    } else {
        max_workers.clamp(1, 8).min(ordered.len())
    };
    let names_per_file: Vec<Vec<String>> = if workers <= 1 {
        ordered.iter().map(decode_one).collect()
    } else {
        let chunk_size = ordered.len().div_ceil(workers);
        std::thread::scope(|scope| {
            let handles: Vec<_> = ordered
                .chunks(chunk_size)
                .map(|chunk| scope.spawn(move || chunk.iter().map(decode_one).collect::<Vec<_>>()))
                .collect();
            let mut out = Vec::with_capacity(ordered.len());
            for handle in handles {
                out.extend(handle.join().expect("appearance index worker panicked"));
            }
            out
        })
    };
    merge_appearance_names(ordered.into_iter().zip(names_per_file))
}

/// Keeps the first location in `entries` that defines each lowercase
/// appearance name.
fn merge_appearance_names<T, I>(entries: impl IntoIterator<Item = (T, I)>) -> BTreeMap<String, T>
where
    T: Clone,
    I: IntoIterator<Item = String>,
{
    let mut map = BTreeMap::new();
    for (location, names) in entries {
        for name in names {
            map.entry(name).or_insert_with(|| location.clone());
        }
    }
    map
}

/// Whether the file `name` (lowercase) is an appearance catalog: a text or
/// binary catalog that is not a skeleton's.
fn is_catalog(name: &str) -> bool {
    (name.ends_with(".cmx") || name.ends_with(".cmx.bcf")) && !name.ends_with("-skeleton.cmx.bcf")
}

/// Catalog files, each with its lowercase file name and its folder's
/// place on the registry's path ([`Assets::rank`] for [`Search::Skins`]),
/// in the order the original loads them: by folder, both kinds of catalog
/// together, and in one folder by the order given. A file name already
/// taken from an earlier folder is dropped.
///
/// The registry's folders are the base game's person folders, then the
/// shared expansion folders, then each expansion's from the newest back,
/// then the first expansion's ([`sims_content::assets::SKIN_FOLDERS`]),
/// then the download folders without an index of their own. The index's
/// folders are read after all of those (0x5843cb..0x584562, 0x5a0212
/// after 0x59f844): `GameData/Animation`, then the download folders with
/// one ([`Assets::path_of`]). Any folder neither names comes last.
fn load_order<T>(mut files: Vec<(String, usize, T)>) -> Vec<(String, T)> {
    files.sort_by_key(|(_, rank, _)| *rank);
    let mut seen = std::collections::BTreeSet::new();
    files
        .into_iter()
        .filter(|(file, _, _)| seen.insert(file.clone()))
        .map(|(file, _, item)| (file, item))
        .collect()
}

/// For each appearance name (lowercase), the first catalog in `catalogs`
/// that holds it. A catalog that could not be read is skipped, as the
/// original goes on after a file it cannot read.
#[cfg(test)]
fn index<T>(catalogs: impl IntoIterator<Item = (T, Result<Catalog, String>)>) -> BTreeMap<String, T>
where
    T: Clone,
{
    merge_appearance_names(catalogs.into_iter().map(|(location, catalog)| {
        let names = match catalog {
            Ok(catalog) => catalog
                .appearances
                .into_iter()
                .map(|a| a.name.to_ascii_lowercase())
                .collect(),
            Err(_) => Vec::new(),
        };
        (location, names)
    }))
}

/// The catalog `bytes` hold: binary for a `.bcf` file name, text
/// otherwise.
fn parse_catalog(file: &str, bytes: &[u8]) -> Result<Catalog, String> {
    if file.ends_with(".bcf") {
        read_bcf(bytes).map_err(|e| format!("{file}: {e}"))
    } else {
        read_cmx(bytes).map_err(|e| format!("{file}: {e}"))
    }
}

/// The mesh named `name`, from `<name>.bmf` or `<name>.skn`, on the
/// registry's search path ([`load_mesh_in`]).
pub fn load_mesh(assets: &Assets, name: &str) -> Result<Mesh, String> {
    load_mesh_in(assets, name, Search::Skins)
}

/// The mesh named `name` on `search`, the path the appearance that binds
/// it was read on (`load_appearance_on_path`). 0x59e32a looks the binary
/// group (`.bmf`) up over that path, then the text group (`.skn`), so a
/// `.skn` on the path wins over a `.bmf` only in the fallback after it.
/// The original finds nothing past the path; the port then takes
/// `<name>.bmf`, then `<name>.skn`, from the first folder that holds one
/// ([`Assets::read_in`]).
pub fn load_mesh_in(assets: &Assets, name: &str, search: Search) -> Result<Mesh, String> {
    let binary = format!("{name}.bmf");
    let text = format!("{name}.skn");
    let read = |resource: &sims_content::Resource, file: &str| {
        resource.read().map_err(|e| format!("{file}: {e}"))
    };
    if let Some(resource) = assets.find_on_path(&binary, search) {
        read_bmf(&read(resource, &binary)?).map_err(|e| format!("{binary}: {e}"))
    } else if let Some(resource) = assets.find_on_path(&text, search) {
        read_skn(&read(resource, &text)?).map_err(|e| format!("{text}: {e}"))
    } else if assets.contains(&binary) {
        read_bmf(&assets.read_in(&binary, search)?).map_err(|e| format!("{binary}: {e}"))
    } else if assets.contains(&text) {
        read_skn(&assets.read_in(&text, search)?).map_err(|e| format!("{text}: {e}"))
    } else {
        Err(format!("no file holds the mesh {name:?}"))
    }
}

/// The texture named `name`, found as 0x5c9a3b finds it. It asks 0x5c1c65
/// for an image, whose extensions 0x5c80eb lists as `.bmp` then `.tga`.
/// 0x5c1c65 tries one extension on every folder of the texture path before
/// the next (0x5c1c8f..0x5c1cb5). So a `.bmp` in a later folder beats a
/// `.tga` in an earlier one, and a `.tga` is read only when no folder on
/// the path holds the `.bmp`. A folder whose file cannot be opened is
/// passed over (0x5c22f0 fails, and 0x5c1cfd..0x5c1d24 go on to the next
/// folder); a file that opens but does not decode is the end of the search
/// (0x5c9abd..0x5c9ac4). A `.bmp` is decoded by 0x5c9b34 ([`read_bmp`]), a
/// `.tga` by 0x5cb16b (`sims_formats::bitmap::tga`). The original also
/// looks in each folder for `<name>/_*_.<ext>` (0x5c20a7..0x5c2147); no
/// installed texture is laid out that way, and the port does not. The
/// original finds nothing past the path. The port then takes the `.bmp`,
/// then the `.tga`, from the first folder past the path that holds one, as
/// [`load_mesh_in`] does.
pub fn load_texture(assets: &Assets, name: &str) -> Result<Texture, String> {
    let bmp = format!("{name}.bmp");
    let tga = format!("{name}.tga");
    let decode = |file: &str, bytes: &[u8]| {
        if file.ends_with(".bmp") {
            read_bmp(bytes).map_err(|e| format!("{file}: {e}"))
        } else {
            sims_formats::bitmap::tga(bytes)
                .map(|image| Texture {
                    width: image.width,
                    height: image.height,
                    rgba: image.rgba,
                })
                .map_err(|e| format!("{file}: {e}"))
        }
    };
    for file in [&bmp, &tga] {
        let mut on_path: Vec<_> = assets
            .sources(file)
            .iter()
            .map(|resource| {
                (
                    assets.rank(Search::Textures, &assets.folder(resource)),
                    resource,
                )
            })
            .filter(|&(rank, _)| Search::Textures.holds(rank))
            .collect();
        on_path.sort_by_key(|&(rank, _)| rank);
        for (_, resource) in on_path {
            if let Ok(bytes) = resource.read() {
                return decode(file, &bytes);
            }
        }
    }
    for file in [&bmp, &tga] {
        let past_path = assets.sources(file).iter().find(|resource| {
            !Search::Textures.holds(assets.rank(Search::Textures, &assets.folder(resource)))
        });
        if let Some(resource) = past_path {
            let bytes = resource.read().map_err(|e| format!("{file}: {e}"))?;
            return decode(file, &bytes);
        }
    }
    Err(format!("no person file is named {bmp:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every built-in material of `0x5d41db`, to the bit: only three have
    /// an ambient colour of their own, and the 8-bit diffuse colours of
    /// [`builtin_material_rgba`] are unchanged.
    #[test]
    fn the_builtin_materials_are_the_originals_table() {
        let rgb = |m: [f32; 4]| [m[0], m[1], m[2]].map(f32::to_bits);
        /// A name, its diffuse and (when it differs) ambient colour bits,
        /// and its 8-bit diffuse colour.
        type Row = (&'static str, [u32; 3], Option<[u32; 3]>, [u8; 4]);
        let table: [Row; 15] = [
            ("red", [0x3f80_0000, 0, 0], None, [255, 0, 0, 255]),
            ("blue", [0, 0, 0x3f80_0000], None, [0, 0, 255, 255]),
            ("black", [0; 3], None, [0, 0, 0, 255]),
            ("grey", [0x3f00_0000; 3], None, [128, 128, 128, 255]),
            ("gray", [0x3f00_0000; 3], None, [128, 128, 128, 255]),
            (
                "yellow",
                [0x3f80_0000, 0x3f80_0000, 0],
                None,
                [255, 255, 0, 255],
            ),
            ("green", [0, 0x3f80_0000, 0], None, [0, 255, 0, 255]),
            ("default", [0x3f80_0000; 3], None, [255; 4]),
            ("white", [0x3f80_0000; 3], None, [255; 4]),
            (
                "BeigeMatte",
                [0x3f19_999a, 0x3f19_999a, 0x3dcc_cccd],
                None,
                [153, 153, 26, 255],
            ),
            (
                "Jeans",
                [0x3ea6_a6a7, 0x3ef8_f8f9, 0x3f33_b3b4],
                Some([0x3e80_8081, 0x3e86_8687, 0x3eb2_b2b3]),
                [83, 124, 179, 255],
            ),
            ("Shoes", [0x3de8_e8e9; 3], Some([0; 3]), [29, 29, 29, 255]),
            (
                "T-shirt",
                [0x3f72_f2f3, 0x3f65_e5e6, 0x3f65_e5e6],
                Some([0x3f47_c7c8, 0x3f65_e5e6, 0x3f65_e5e6]),
                [242, 229, 229, 255],
            ),
            (
                "Flesh",
                [0x3f75_f5f6, 0x3f38_b8b9, 0x3f2a_aaab],
                None,
                [245, 184, 170, 255],
            ),
            (
                "Roof",
                [0x3ecc_cccd, 0x3eb4_b4b5, 0x3ea4_a4a5],
                None,
                [102, 90, 82, 255],
            ),
        ];
        for (name, diffuse, ambient, rgba) in table {
            let m = builtin_material(name).expect(name);
            assert_eq!(rgb(m.diffuse), diffuse, "{name} diffuse");
            assert_eq!(rgb(m.ambient), ambient.unwrap_or(diffuse), "{name} ambient");
            assert_eq!((m.diffuse[3], m.ambient[3]), (1.0, 1.0), "{name} alpha");
            assert_eq!((m.specular, m.emissive), ([0.0; 4], [0.0; 4]), "{name}");
            assert_eq!(m.power.to_bits(), 0x40a0_0000, "{name} power");
            assert_eq!(builtin_material_rgba(name), Some(rgba), "{name} rgba");
        }
        for name in ["Grey", "WHITE", "flesh", "t-shirt", ""] {
            assert_eq!(builtin_material(name), None, "{name:?}");
        }
        assert_eq!(
            Material::WHITE,
            Material {
                diffuse: [1.0; 4],
                ambient: [1.0; 4],
                specular: [0.0; 4],
                emissive: [0.0; 4],
                power: 5.0,
            }
        );
    }

    /// A pet's head row names no appearance: its outfit is the body alone.
    #[test]
    fn an_empty_slot_names_no_part() {
        let mut strings = vec![String::new(); 35];
        strings[0] = "bones".into();
        strings[1] = "coat,BODY=coat".into();
        strings[2] = NO_APPEARANCE.into();
        let outfit = Outfit::from_body_strings(&strings);
        assert_eq!(outfit.parts, [("coat".to_owned(), "BODY=coat".to_owned())]);
    }

    /// A skeleton is looked for under the hyphened name first, then the
    /// underscored one the pets' files have.
    #[test]
    fn a_skeleton_file_is_hyphened_or_underscored() {
        assert_eq!(
            skeleton_files("bones"),
            ["bones-skeleton.cmx.bcf", "bones_skeleton.cmx.bcf"]
        );
    }

    /// A hyphened file holding another skeleton, or one that cannot be
    /// read, does not hide the underscored file that holds the name.
    #[test]
    fn the_skeleton_is_found_in_whichever_file_holds_its_name() {
        let named = |name: &str| Skeleton {
            name: name.to_owned(),
            bones: Vec::new(),
        };
        let found = named_skeleton(
            [
                ("a-skeleton", Ok(vec![named("other")])),
                ("a_skeleton", Ok(vec![named("x"), named("Bones")])),
            ],
            "bones",
        );
        assert_eq!(found.map(|s| s.name).as_deref(), Ok("Bones"));
        let found = named_skeleton(
            [
                ("a-skeleton", Err("unreadable".to_owned())),
                ("a_skeleton", Ok(vec![named("bones")])),
            ],
            "bones",
        );
        assert!(found.is_ok());
        let missing = named_skeleton(
            [
                ("a-skeleton", Ok(vec![named("other")])),
                ("a_skeleton", Err("unreadable".to_owned())),
            ],
            "bones",
        )
        .unwrap_err();
        assert!(
            missing.contains("a-skeleton") && missing.contains("unreadable"),
            "{missing}"
        );
    }

    #[test]
    fn a_type_without_clothes_chosen_wears_its_default_rows() {
        let mut strings = vec![String::new(); 35];
        strings[0] = "adult".into();
        strings[1] = "body_01,BODY=bodytex".into();
        strings[2] = "head_01,HEAD-HEAD=headtex".into();
        strings[17] = "HfLO,HAND=huaolgt".into();
        strings[18] = "HfRO;HfRG,HAND=other".into();
        let outfit = Outfit::from_body_strings(&strings);
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            outfit.parts,
            [
                pair("body_01", "BODY=bodytex"),
                pair("HfLO", "HAND=huaolgt"),
                pair("HfRO", ""),
                pair("head_01", "HEAD-HEAD=headtex"),
            ]
        );
        // Short or empty tables give what they have, and never panic.
        assert!(Outfit::from_body_strings(&[]).parts.is_empty());
        assert_eq!(
            Outfit::from_body_strings(&strings[..2]).parts,
            [pair("body_01", "BODY=bodytex")]
        );
    }

    #[test]
    fn catalogs_load_by_folder_both_kinds_together() {
        let file =
            |name: &str, folder: &str, id: u32| (name.to_owned(), Search::Skins.rank(folder), id);
        let order = load_order(vec![
            file("a.cmx.bcf", "gamedata/skins", 1),
            file("a.cmx", "deluxe/skins", 2),
            file("b.cmx", "somewhere/else", 3),
            file("b.cmx", "expansionpack7/skins", 4),
            file("c.cmx", "gamedata/skins", 5),
            file("b.cmx", "gamedata/skins", 6),
            file("d.cmx.bcf", "expansionshared/skins", 7),
        ]);
        let ids: Vec<u32> = order.iter().map(|(_, id)| *id).collect();
        // By folder, a binary catalog in an earlier folder before a text one
        // in a later folder; a name already taken from an earlier folder is
        // dropped (3 and 4 lose to 6); one folder keeps the order given.
        assert_eq!(ids, [1, 5, 6, 7, 2]);
        assert_eq!(order[0].0, "a.cmx.bcf");
    }

    #[test]
    fn the_first_catalog_that_holds_a_name_keeps_it() {
        let catalog = |names: &[&str]| {
            let appearances = names
                .iter()
                .map(|name| Appearance {
                    name: (*name).into(),
                    kind: 0,
                    bindings: Vec::new(),
                })
                .collect();
            Ok(Catalog {
                skeletons: Vec::new(),
                appearances,
            })
        };
        let index = index([
            (1, catalog(&["Shirt"])),
            (2, Err("unreadable".to_owned())),
            (3, catalog(&["shirt", "Hat"])),
        ]);
        assert_eq!(index.get("shirt"), Some(&1));
        // A catalog that cannot be read does not stop the ones after it.
        assert_eq!(index.get("hat"), Some(&3));
        assert_eq!(index.len(), 2);
    }

    #[test]
    fn a_texture_string_names_the_meshes_whose_names_hold_its_key() {
        let s = "HEAD-HEAD=c006fcmed_nerd";
        assert_eq!(
            texture_for("xskin-c006fc_nerd-HEAD-HEAD", s).as_deref(),
            Some("c006fcmed_nerd")
        );
        assert_eq!(texture_for("xskin-c006fc_nerd-HEAD-NERDSPECS", s), None);
        assert_eq!(
            texture_for("xskin-hflo-L_HAND-HANDFL", "HAND=huaomed").as_deref(),
            Some("huaomed")
        );
        // The key's case matters.
        assert_eq!(
            texture_for("xskin-hflo-L_HAND-HANDFL", "hand=huaomed"),
            None
        );
        assert_eq!(texture_for("x-BODY", "BODY="), None);
        assert_eq!(texture_for("x-BODY", ""), None);
        assert_eq!(texture_for("", "=a"), None);
    }

    #[test]
    fn person_outfit_builds_live_attachment_order_and_preserves_none() {
        let slot = |suit: &str, texture: &str, order: u64| sims_sim::BoundSlot {
            suit: suit.into(),
            texture: texture.into(),
            has_head: None,
            order,
            catalog: None,
        };
        let empty = sims_sim::PersonOutfit::new();
        assert!(!person_outfit_is_authoritative(&empty));
        assert!(Outfit::from_person_outfit(&empty).parts.is_empty());

        // Accessory-only live outfit IS authoritative (not discarded as placeholder).
        let mut acc_only = sims_sim::PersonOutfit::new();
        acc_only.accessories.push(slot("prop_item", "", 1));
        assert!(person_outfit_is_authoritative(&acc_only));
        assert_eq!(
            Outfit::from_person_outfit(&acc_only).parts,
            [("prop_item".to_owned(), String::new())]
        );

        // Initialized empty live outfit (e.g. GROWN load or Read outfit whose
        // only accessory was removed) stays authoritative.
        let mut init_empty = sims_sim::PersonOutfit::new();
        init_empty.initialized = true;
        assert!(person_outfit_is_authoritative(&init_empty));
        assert!(Outfit::from_person_outfit(&init_empty).parts.is_empty());

        // Dressed outfit with all slots unbound IS authoritative.
        let mut dressed_empty = sims_sim::PersonOutfit::new();
        dressed_empty.last_dressed = [0, 0, 0, 0];
        assert!(person_outfit_is_authoritative(&dressed_empty));
        assert!(Outfit::from_person_outfit(&dressed_empty).parts.is_empty());

        // Registered lowercase "none" bound by the VM is preserved (not filtered).
        let mut none_head = sims_sim::PersonOutfit::new();
        none_head.head = Some(slot("none", "HEAD-HEAD=n", 1));
        assert!(person_outfit_is_authoritative(&none_head));
        assert_eq!(
            Outfit::from_person_outfit(&none_head).parts,
            [("none".to_owned(), "HEAD-HEAD=n".to_owned())]
        );

        // Equal `order == 0` preserves `cTSPerson::Read` canonical order.
        let po_read = sims_sim::PersonOutfit {
            head: Some(slot("head_a", "HEAD-HEAD=htex", 0)),
            body: Some(slot("body_a", "BODY=btex", 0)),
            body_alt: Some(slot("alt_a", "", 0)),
            extra_left: Some(slot("hand_l", "HAND=hltex", 0)),
            extra_right: Some(slot("hand_r", "HAND=hrtex", 0)),
            accessories: vec![
                slot("", "", 0),
                slot("acc_one", "", 0),
                slot("acc_two", "PROP=ptex", 0),
            ],
            last_dressed: [41, 0, 1, 2],
            workwear_cache: None,
            initialized: true,
            next_attachment_order: 1,
        };
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            Outfit::from_person_outfit(&po_read).parts,
            [
                pair("body_a", "BODY=btex"),
                pair("alt_a", ""),
                pair("hand_l", "HAND=hltex"),
                pair("hand_r", "HAND=hrtex"),
                pair("head_a", "HEAD-HEAD=htex"),
                pair("acc_one", ""),
                pair("acc_two", "PROP=ptex"),
            ]
        );

        // Monotonic live `order` places rebound head AFTER earlier headwear.
        let po_rebound = sims_sim::PersonOutfit {
            body: Some(slot("body_a", "BODY=btex", 2)),
            accessories: vec![slot("hat_acc", "", 5)],
            head: Some(slot("head_new", "HEAD-HEAD=h2", 7)),
            ..sims_sim::PersonOutfit::new()
        };
        assert_eq!(
            Outfit::from_person_outfit(&po_rebound).parts,
            [
                pair("body_a", "BODY=btex"),
                pair("hat_acc", ""),
                pair("head_new", "HEAD-HEAD=h2"),
            ]
        );
    }

    /// A one-texel 24-bit bitmap of `rgb`.
    fn one_texel_bmp([r, g, b]: [u8; 3]) -> Vec<u8> {
        let mut out = b"BM".to_vec();
        out.extend(58u32.to_le_bytes());
        out.extend(0u32.to_le_bytes());
        out.extend(54u32.to_le_bytes());
        out.extend(40u32.to_le_bytes());
        out.extend(1i32.to_le_bytes());
        out.extend(1i32.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(24u16.to_le_bytes());
        out.extend([0u8; 24]);
        out.extend([b, g, r, 0]);
        out
    }

    /// A one-texel 32-bit TGA of `rgba`.
    fn one_texel_tga([r, g, b, a]: [u8; 4]) -> Vec<u8> {
        let mut out = vec![0u8, 0, 2];
        out.extend([0u8; 9]);
        out.extend(1u16.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend([32, 0x28]);
        out.extend([b, g, r, a]);
        out
    }

    /// 0x5c9a3b asks 0x5c1c65 for `.bmp` on the whole texture path, then
    /// `.tga` (0x5c80eb's order): a `.tga` alone is read, and a `.bmp` in a
    /// later folder beats a `.tga` in an earlier one.
    #[test]
    fn a_texture_is_a_bmp_on_the_whole_path_then_a_tga() {
        let install = ScratchInstall::new("tga");
        install.write(
            "GameData/Textures/only.tga",
            &one_texel_tga([10, 20, 30, 40]),
        );
        install.write(
            "ExpansionShared/Skins/both.tga",
            &one_texel_tga([1, 2, 3, 4]),
        );
        install.write("GameData/Textures/both.bmp", &one_texel_bmp([50, 60, 70]));
        let assets = Assets::scan(&install.0).unwrap();
        assert_eq!(
            load_texture(&assets, "only").unwrap(),
            Texture {
                width: 1,
                height: 1,
                rgba: vec![10, 20, 30, 40],
            }
        );
        assert_eq!(
            load_texture(&assets, "both").unwrap().rgba,
            [50, 60, 70, 255]
        );
        assert!(load_texture(&assets, "none").is_err());
    }

    #[test]
    fn a_texture_that_cannot_be_opened_is_passed_over_but_one_that_cannot_be_decoded_is_not() {
        let install = ScratchInstall::new("open");
        install.write("ExpansionShared/Skins/gone.bmp", &one_texel_bmp([1, 2, 3]));
        install.write("GameData/Textures/gone.bmp", &one_texel_bmp([4, 5, 6]));
        install.write("ExpansionShared/Skins/bad.bmp", b"not a bitmap");
        install.write("GameData/Textures/bad.bmp", &one_texel_bmp([7, 8, 9]));
        let assets = Assets::scan(&install.0).unwrap();
        assert_eq!(load_texture(&assets, "gone").unwrap().rgba, [1, 2, 3, 255]);
        std::fs::rename(
            install.0.join("ExpansionShared/Skins/gone.bmp"),
            install.0.join("moved.bin"),
        )
        .unwrap();
        assert_eq!(load_texture(&assets, "gone").unwrap().rgba, [4, 5, 6, 255]);
        assert!(load_texture(&assets, "bad").is_err());

        // Past the path the port reads only what is past it, not the `.bmp`
        // it already passed over.
        let install = ScratchInstall::new("past");
        install.write("GameData/Textures/stale.bmp", &one_texel_bmp([1, 2, 3]));
        install.write("GameData/Animation/stale.tga", &one_texel_tga([4, 5, 6, 7]));
        let assets = Assets::scan(&install.0).unwrap();
        std::fs::rename(
            install.0.join("GameData/Textures/stale.bmp"),
            install.0.join("moved.bin"),
        )
        .unwrap();
        assert_eq!(load_texture(&assets, "stale").unwrap().rgba, [4, 5, 6, 7]);
    }

    /// Minimal temporary install directory, removed unconditionally on `Drop`.
    struct ScratchInstall(std::path::PathBuf);

    impl ScratchInstall {
        fn new(tag: &str) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "sims-people-appearance-{tag}-{}-{n}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, rel: &str, bytes: &[u8]) {
            let path = self.0.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, bytes).unwrap();
        }
    }

    impl Drop for ScratchInstall {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn bcf_string(out: &mut Vec<u8>, s: &str) {
        out.push(s.len() as u8);
        out.extend_from_slice(s.as_bytes());
    }

    fn synthetic_skeleton_bcf(skel_name: &str) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&1u32.to_le_bytes()); // 1 skeleton
        bcf_string(&mut out, skel_name);
        out.extend_from_slice(&2u32.to_le_bytes()); // 2 bones: ROOT, HEAD
        for (name, parent) in [("ROOT", "NULL"), ("HEAD", "ROOT")] {
            bcf_string(&mut out, name);
            bcf_string(&mut out, parent);
            out.extend_from_slice(&0u32.to_le_bytes()); // 0 property lists
            for f in [0.0f32, 0.0, 0.0] {
                out.extend_from_slice(&f.to_le_bytes());
            }
            for f in [0.0f32, 0.0, 0.0, 1.0] {
                out.extend_from_slice(&f.to_le_bytes());
            }
            for flag in [1u32, 0, 0] {
                out.extend_from_slice(&flag.to_le_bytes());
            }
            out.extend_from_slice(&0i32.to_le_bytes()); // wiggle scale
            out.extend_from_slice(&0.0f32.to_le_bytes()); // wiggle amp
        }
        out.extend_from_slice(&0u32.to_le_bytes()); // 0 appearances
        out.extend_from_slice(&0u32.to_le_bytes()); // 0 animations
        out
    }

    fn synthetic_cmx(appearances: &[(&str, &[(&str, &str)])]) -> Vec<u8> {
        let mut text = format!("// Synthetic CMX\nversion 300\n0\n{}\n", appearances.len());
        for (name, bindings) in appearances {
            text.push_str(&format!("{name}\n0\n0\n{}\n", bindings.len()));
            for (bone, mesh) in *bindings {
                text.push_str(&format!("{bone}\n{mesh}\n0\n0\n"));
            }
        }
        text.push_str("0\n");
        text.into_bytes()
    }

    fn synthetic_skn(name: &str, texture: &str, bone: &str, z: f32) -> Vec<u8> {
        format!(
            "{name}\n{texture}\n1\n{bone}\n1\n0 1 2\n1\n0 0 3 0 0\n\
             3\n0.0 0.0\n1.0 0.0\n0.5 1.0\n0\n3\n\
             -0.5 -0.5 {z} 0.0 0.0 1.0\n\
             0.5 -0.5 {z} 0.0 0.0 1.0\n\
             0.0 0.5 {z} 0.0 0.0 1.0\n"
        )
        .into_bytes()
    }

    fn synthetic_bmp_rgb(rgb: [u8; 3]) -> Vec<u8> {
        // Minimal 1x1 24-bit uncompressed Windows BMP (58 bytes).
        let mut out = Vec::with_capacity(58);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&58u32.to_le_bytes()); // file size
        out.extend_from_slice(&0u32.to_le_bytes()); // reserved
        out.extend_from_slice(&54u32.to_le_bytes()); // pixel offset
        out.extend_from_slice(&40u32.to_le_bytes()); // DIB header size
        out.extend_from_slice(&1i32.to_le_bytes()); // width
        out.extend_from_slice(&1i32.to_le_bytes()); // height
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&24u16.to_le_bytes()); // bpp
        out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        out.extend_from_slice(&4u32.to_le_bytes()); // image size
        out.extend_from_slice(&0i32.to_le_bytes()); // x ppm
        out.extend_from_slice(&0i32.to_le_bytes()); // y ppm
        out.extend_from_slice(&0u32.to_le_bytes()); // colors used
        out.extend_from_slice(&0u32.to_le_bytes()); // important colors
        out.extend_from_slice(&[rgb[2], rgb[1], rgb[0], 0]); // BGR + pad
        out
    }

    #[test]
    fn live_none_appearance_binds_and_renders_on_body_and_pie_head() {
        let dir = ScratchInstall::new("live_none");
        dir.write(
            "GameData/Skins/test-skeleton.cmx.bcf",
            &synthetic_skeleton_bcf("test"),
        );
        dir.write(
            "GameData/Skins/none_head.cmx",
            &synthetic_cmx(&[("none", &[("HEAD", "xskin-none-HEAD-HEAD")])]),
        );
        dir.write(
            "GameData/Skins/xskin-none-HEAD-HEAD.skn",
            &synthetic_skn("xskin-none-HEAD-HEAD", "tex_none", "HEAD", 0.0),
        );
        dir.write(
            "GameData/Skins/tex_none.bmp",
            &synthetic_bmp_rgb([180, 120, 80]),
        );
        let assets = Assets::scan(&dir.0).unwrap();
        let mut po = sims_sim::PersonOutfit::new();
        let order = po.next_order();
        po.head = Some(sims_sim::BoundSlot {
            suit: "none".into(),
            texture: "HEAD-HEAD=tex_none".into(),
            has_head: Some(true),
            order,
            catalog: Some("GameData/Skins/none_head.cmx".into()),
        });
        let (body, warnings) = Body::load_lenient_live(&assets, "test", &po).unwrap();
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        assert_eq!(body.parts.len(), 1);
        assert_eq!(body.parts[0].appearance, "none");
        let pie = crate::pie_head::draw_body(&body, [64, 64], crate::pie_head::Look::neutral())
            .expect("registered lowercase 'none' head renders in pie menu");
        assert!(
            pie.rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 0),
            "pie head must draw visible pixels for registered 'none' appearance"
        );
    }

    #[test]
    fn live_attachment_order_places_rebound_head_after_headwear() {
        let dir = ScratchInstall::new("attach_order");
        dir.write(
            "GameData/Skins/test-skeleton.cmx.bcf",
            &synthetic_skeleton_bcf("test"),
        );
        dir.write(
            "GameData/Skins/parts.cmx",
            &synthetic_cmx(&[
                ("head_mesh", &[("HEAD", "xskin-h-HEAD-HEAD")]),
                ("hat_mesh", &[("HEAD", "xskin-hat-HEAD-HAT")]),
            ]),
        );
        dir.write(
            "GameData/Skins/xskin-h-HEAD-HEAD.skn",
            &synthetic_skn("xskin-h-HEAD-HEAD", "tex_head", "HEAD", 0.0),
        );
        dir.write(
            "GameData/Skins/xskin-hat-HEAD-HAT.skn",
            &synthetic_skn("xskin-hat-HEAD-HAT", "tex_hat", "HEAD", 0.0),
        );
        dir.write(
            "GameData/Skins/tex_head.bmp",
            &synthetic_bmp_rgb([220, 40, 40]),
        );
        dir.write(
            "GameData/Skins/tex_hat.bmp",
            &synthetic_bmp_rgb([40, 40, 220]),
        );
        let assets = Assets::scan(&dir.0).unwrap();

        let mut po = sims_sim::PersonOutfit::new();
        let o_hat = po.next_order();
        let o_head = po.next_order();
        po.accessories.push(sims_sim::BoundSlot {
            suit: "hat_mesh".into(),
            texture: String::new(),
            has_head: Some(true),
            order: o_hat,
            catalog: Some("GameData/Skins/parts.cmx".into()),
        });
        po.head = Some(sims_sim::BoundSlot {
            suit: "head_mesh".into(),
            texture: String::new(),
            has_head: Some(true),
            order: o_head,
            catalog: Some("GameData/Skins/parts.cmx".into()),
        });
        let (body, warnings) = Body::load_lenient_live(&assets, "test", &po).unwrap();
        assert!(warnings.is_empty());
        let apps: Vec<&str> = body.parts.iter().map(|p| p.appearance.as_str()).collect();
        assert_eq!(apps, ["hat_mesh", "head_mesh"]);
    }

    #[test]
    fn lenient_missing_override_texture_uses_builtin_flesh_and_default_materials() {
        let dir = ScratchInstall::new("tex_fallback");
        dir.write(
            "GameData/Skins/test-skeleton.cmx.bcf",
            &synthetic_skeleton_bcf("test"),
        );
        dir.write(
            "GameData/Skins/body.cmx",
            &synthetic_cmx(&[
                ("body_app", &[("ROOT", "xskin-b-ROOT-BODY")]),
                ("default_app", &[("ROOT", "xskin-d-ROOT-BODY")]),
            ]),
        );
        dir.write(
            "GameData/Skins/xskin-b-ROOT-BODY.skn",
            &synthetic_skn("xskin-b-ROOT-BODY", "mesh_default", "ROOT", 0.0),
        );
        dir.write(
            "GameData/Skins/xskin-d-ROOT-BODY.skn",
            &synthetic_skn("xskin-d-ROOT-BODY", "default", "ROOT", 0.0),
        );
        dir.write(
            "GameData/Skins/mesh_default.bmp",
            &synthetic_bmp_rgb([10, 200, 10]),
        );

        // 1. With NO Flesh BMP on disk: matched missing override resolves the
        //    case-sensitive built-in "Flesh" material (0x5d1486 -> 0x5d41db),
        //    NOT mesh_default; unmatched override uses mesh_default. The
        //    model's build then leaves the material white (0x58d776 ->
        //    0x5a1abb), so it is drawn white, not in Flesh's colour.
        let assets = Assets::scan(&dir.0).unwrap();
        let matched_missing = Outfit {
            parts: vec![("body_app".into(), "BODY=missing_override".into())],
        };
        let (body, warnings) = Body::load_lenient(&assets, "test", &matched_missing).unwrap();
        assert!(warnings.iter().any(|w| w.contains("missing_override")));
        assert_eq!(body.parts.len(), 1);
        assert_eq!(body.parts[0].texture_name.as_deref(), Some("Flesh"));
        assert_eq!(
            body.parts[0].texture.rgba, [255; 4],
            "matched missing override must draw the built-in Flesh material white, as the \
             model's build leaves it"
        );
        assert_ne!(builtin_material_rgba("Flesh"), Some([255; 4]));

        let unmatched = Outfit {
            parts: vec![("body_app".into(), "OTHER=missing_override".into())],
        };
        let (body_unmatched, warnings_unmatched) =
            Body::load_lenient(&assets, "test", &unmatched).unwrap();
        assert!(warnings_unmatched.is_empty());
        assert_eq!(
            body_unmatched.parts[0].texture_name.as_deref(),
            Some("mesh_default")
        );

        // 2. Built-in "default" material resolves directly without BMP lookup.
        let default_mat = Outfit {
            parts: vec![("default_app".into(), String::new())],
        };
        let (body_def, warnings_def) = Body::load_lenient(&assets, "test", &default_mat).unwrap();
        assert!(warnings_def.is_empty(), "{warnings_def:?}");
        assert_eq!(body_def.parts[0].texture_name.as_deref(), Some("default"));
        assert_eq!(
            body_def.parts[0].texture.rgba,
            builtin_material_rgba("default").unwrap()
        );

        // 3. A coloured built-in name given as an override is drawn white too.
        let jeans = Outfit {
            parts: vec![("body_app".into(), "BODY=Jeans".into())],
        };
        let (body_jeans, warnings_jeans) = Body::load_lenient(&assets, "test", &jeans).unwrap();
        assert!(warnings_jeans.is_empty(), "{warnings_jeans:?}");
        assert_eq!(body_jeans.parts[0].texture_name.as_deref(), Some("Jeans"));
        assert_eq!(body_jeans.parts[0].texture.rgba, [255; 4]);

        // 4. Built-in "Flesh" material is case-sensitive ("flesh" is not built-in).
        assert!(builtin_material_rgba("Flesh").is_some());
        assert!(builtin_material_rgba("flesh").is_none());
    }

    #[test]
    fn live_slot_honors_vm_catalog_identity_exact_case_and_provider_folders() {
        let dir = ScratchInstall::new("catalog_id");
        dir.write(
            "GameData/Skins/test-skeleton.cmx.bcf",
            &synthetic_skeleton_bcf("test"),
        );
        // Earlier folder defines `shared_suit` with mesh A; `GameData/People1`
        // defines mesh B; a custom provider directory outside `SOURCES` defines
        // mesh C.
        dir.write(
            "GameData/Skins/cat_a.cmx",
            &synthetic_cmx(&[("shared_suit", &[("ROOT", "xskin-a-ROOT-BODY")])]),
        );
        dir.write(
            "GameData/People1/Cat_B.cmx",
            &synthetic_cmx(&[("shared_suit", &[("ROOT", "xskin-b-ROOT-BODY")])]),
        );
        dir.write(
            "CustomProvider/Cat_C.cmx",
            &synthetic_cmx(&[("shared_suit", &[("ROOT", "xskin-c-ROOT-BODY")])]),
        );
        for mesh in [
            "xskin-a-ROOT-BODY",
            "xskin-b-ROOT-BODY",
            "xskin-c-ROOT-BODY",
        ] {
            dir.write(
                &format!("GameData/Skins/{mesh}.skn"),
                &synthetic_skn(mesh, "tex_a", "ROOT", 0.0),
            );
        }
        dir.write(
            "GameData/Skins/tex_a.bmp",
            &synthetic_bmp_rgb([100, 150, 200]),
        );
        let assets = Assets::scan(&dir.0).unwrap();

        // Default `load_appearance` picks `cat_a.cmx` (GameData/Skins).
        assert_eq!(
            load_appearance(&assets, "shared_suit").unwrap().bindings[0].mesh,
            "xskin-a-ROOT-BODY"
        );

        // Live slot carrying canonical catalog identity in `GameData/People1`
        // picks `Cat_B.cmx`.
        let mut po = sims_sim::PersonOutfit::new();
        po.initialized = true;
        let order = po.next_order();
        po.body = Some(sims_sim::BoundSlot {
            suit: "shared_suit".into(),
            texture: String::new(),
            has_head: Some(false),
            order,
            catalog: Some("gamedata/people1/cat_b.cmx".into()),
        });
        let (body_b, warnings_b) = Body::load_lenient_live(&assets, "test", &po).unwrap();
        assert!(warnings_b.is_empty());
        assert_eq!(body_b.parts[0].mesh.name, "xskin-b-ROOT-BODY");

        // Live slot pointing to a VM-mounted provider folder outside `SOURCES`
        // resolves directly via `Assets::read_location`.
        po.body.as_mut().unwrap().catalog = Some("customprovider/cat_c.cmx".into());
        let (body_c, warnings_c) = Body::load_lenient_live(&assets, "test", &po).unwrap();
        assert!(warnings_c.is_empty());
        assert_eq!(body_c.parts[0].mesh.name, "xskin-c-ROOT-BODY");

        // A missing known catalog location fails explicitly rather than
        // silently falling back to `cat_a.cmx`.
        assert!(
            load_appearance_live(&assets, "shared_suit", Some("missing/cat_missing.cmx")).is_err(),
            "missing known catalog must report an error instead of falling back"
        );

        // Exact-case live lookup without catalog refuses uppercase mismatch.
        assert!(load_appearance_live(&assets, "SHARED_SUIT", None).is_err());
    }

    #[test]
    fn lenient_binding_resilience_skips_bad_keeps_valid_duplicates_and_errors_when_empty() {
        let dir = ScratchInstall::new("binding_resilience");
        dir.write(
            "GameData/Skins/test-skeleton.cmx.bcf",
            &synthetic_skeleton_bcf("test"),
        );
        dir.write(
            "GameData/Skins/mixed.cmx",
            &synthetic_cmx(&[
                (
                    "bad_then_dup",
                    &[
                        ("NO_SUCH_BONE", "xskin-ok-ROOT-BODY"),
                        ("ROOT", "xskin-missing-ROOT-BODY"),
                        ("ROOT", "xskin-ok-ROOT-BODY"),
                        ("ROOT", "xskin-ok-ROOT-BODY"),
                    ],
                ),
                ("all_bad", &[("NO_SUCH_BONE", "xskin-ok-ROOT-BODY")]),
            ]),
        );
        dir.write(
            "GameData/Skins/xskin-ok-ROOT-BODY.skn",
            &synthetic_skn("xskin-ok-ROOT-BODY", "tex_ok", "ROOT", 0.0),
        );
        dir.write(
            "GameData/Skins/tex_ok.bmp",
            &synthetic_bmp_rgb([120, 140, 160]),
        );
        let assets = Assets::scan(&dir.0).unwrap();

        // Bad bindings warn and skip; BOTH duplicate valid bindings attach (0x595629).
        let outfit = Outfit {
            parts: vec![("bad_then_dup".into(), String::new())],
        };
        let (body, warnings) = Body::load_lenient(&assets, "test", &outfit).unwrap();
        assert_eq!(
            warnings.len(),
            2,
            "expected 2 bad-binding warnings: {warnings:?}"
        );
        assert_eq!(
            body.parts.len(),
            2,
            "0x595629 must append each successful binding including duplicates"
        );

        // Zero usable geometry returns Err.
        let empty_geom = Outfit {
            parts: vec![("all_bad".into(), String::new())],
        };
        assert!(Body::load_lenient(&assets, "test", &empty_geom).is_err());
    }

    #[test]
    fn default_body_strings_with_accessories_preserves_valid_accessories() {
        let mut strings = vec![String::new(); 20];
        strings[1] = "body_a,BODY=btex".into();
        strings[2] = "head_a,HEAD-HEAD=htex".into();
        strings[17] = "hand_l,HAND=hltex".into();
        strings[18] = "hand_r,HAND=hrtex".into();
        let accessories = vec![
            Accessory {
                name: String::new(),
                binding: String::new(),
            },
            Accessory {
                name: "none".into(),
                binding: String::new(),
            },
            Accessory {
                name: "attached_prop".into(),
                binding: "PROP=ptex".into(),
            },
        ];
        let outfit = Outfit::from_body_strings(&strings).with_accessories(&accessories);
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            outfit.parts,
            [
                pair("body_a", "BODY=btex"),
                pair("hand_l", "HAND=hltex"),
                pair("hand_r", "HAND=hrtex"),
                pair("head_a", "HEAD-HEAD=htex"),
                pair("attached_prop", "PROP=ptex"),
            ]
        );

        // `with_saved_extras` preserves saved `body_alt` (`appearance[2..4]`)
        // alongside accessories even when `appearance[0]` is empty.
        let mut person = crate::person::tests::blank_person();
        person.appearance[2] = "saved_alt".into();
        person.appearance[3] = "ALT=sa".into();
        person.accessories = accessories;
        let outfit_with_alt = Outfit::from_body_strings(&strings).with_saved_extras(&person);
        assert_eq!(
            outfit_with_alt.parts,
            [
                pair("body_a", "BODY=btex"),
                pair("saved_alt", "ALT=sa"),
                pair("hand_l", "HAND=hltex"),
                pair("hand_r", "HAND=hrtex"),
                pair("head_a", "HEAD-HEAD=htex"),
                pair("attached_prop", "PROP=ptex"),
            ]
        );
    }

    fn synthetic_far(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = b"FAR!byAZ".to_vec();
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // manifest offset placeholder
        let mut offsets = Vec::with_capacity(entries.len());
        for &(_, data) in entries {
            offsets.push(out.len() as u32);
            out.extend_from_slice(data);
        }
        let manifest_off = out.len() as u32;
        out[12..16].copy_from_slice(&manifest_off.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for (&(name, data), off) in entries.iter().zip(offsets) {
            let len = data.len() as u32;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&off.to_le_bytes());
            out.extend_from_slice(&(name.len() as u32).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
        }
        out
    }

    #[test]
    fn parallel_appearance_index_preserves_load_order_and_skips_empty_bcf() {
        let dir = ScratchInstall::new("parallel_appearance_index");
        // Put the winning definition of `shared_suit` at index 0 in `load_order`
        // (worker 0 under a 2-worker split) and a competing definition inside a
        // FAR archive in `GameData/People1` (near the end, worker 1).
        dir.write(
            "GameData/Skins/a_early.cmx",
            &synthetic_cmx(&[("Shared_Suit", &[("ROOT", "mesh_from_skins")])]),
        );
        for i in 0..16 {
            let file = format!("GameData/Skins/cat_{i:02}.cmx");
            let unique = format!("suit_{i:02}");
            let mesh = format!("mesh_skins_{i:02}");
            dir.write(&file, &synthetic_cmx(&[(&unique, &[("ROOT", &mesh)])]));
        }
        // Same catalog file name in two folders: earlier folder wins and later
        // copy is dropped by `load_order`.
        dir.write(
            "GameData/Skins/dup_file.cmx",
            &synthetic_cmx(&[("dup_win", &[("ROOT", "mesh_dup_win")])]),
        );
        // FAR-backed catalogs in GameData/People1 (second worker batch):
        // - `z_late.cmx` competes for `shared_suit` and defines `people1_only`
        // - `dup_file.cmx` is dropped because `GameData/Skins/dup_file.cmx` won
        // - `far_anim_only.cmx.bcf` has all-zero header (0 skeletons, 0 appearances)
        let late_cmx = synthetic_cmx(&[
            ("shared_suit", &[("ROOT", "mesh_from_people1")]),
            ("people1_only", &[("ROOT", "mesh_people1_only")]),
        ]);
        let dropped_cmx = synthetic_cmx(&[("dup_dropped", &[("ROOT", "mesh_dup_dropped")])]);
        let anim_only_bcf = [0u8; 32];
        dir.write(
            "GameData/People1/people1.far",
            &synthetic_far(&[
                ("z_late.cmx", &late_cmx),
                ("dup_file.cmx", &dropped_cmx),
                ("far_anim_only.cmx.bcf", &anim_only_bcf),
            ]),
        );
        // Loose all-zero/short `.cmx.bcf` and corrupt `.cmx` must be skipped cleanly.
        dir.write("GameData/Skins/anim_only.cmx.bcf", &[0u8; 32]);
        dir.write("GameData/Skins/short.cmx.bcf", &[0u8; 4]);
        dir.write("GameData/Skins/broken.cmx", b"not a valid cmx catalog");

        let assets = Assets::scan(&dir.0).unwrap();

        // Force 2 workers so `a_early.cmx` (first half) and `z_late.cmx`
        // (second half, FAR-backed) are guaranteed to run on different workers.
        let seq = build_appearance_index(&assets, 1);
        let par2 = build_appearance_index(&assets, 2);
        assert_eq!(
            par2.keys().collect::<Vec<_>>(),
            seq.keys().collect::<Vec<_>>()
        );
        for (k, (file_par, res_par)) in &par2 {
            let (file_seq, res_seq) = &seq[k];
            assert_eq!(file_par, file_seq, "mismatch on appearance {k}");
            assert_eq!(res_par.path, res_seq.path, "path mismatch on {k}");
        }
        assert_eq!(par2["shared_suit"].0, "a_early.cmx");
        assert_eq!(par2["people1_only"].0, "z_late.cmx");
        assert!(par2["people1_only"].1.member.is_some());

        let names: Vec<&str> = appearance_names(&assets).collect();
        for i in 0..16 {
            let expected = format!("suit_{i:02}");
            assert!(
                names.contains(&expected.as_str()),
                "missing {expected} in {names:?}"
            );
        }
        assert!(names.contains(&"shared_suit"));
        assert!(names.contains(&"people1_only"));
        assert!(names.contains(&"dup_win"));
        assert!(!names.contains(&"dup_dropped"));

        assert_eq!(
            load_appearance(&assets, "shared_suit").unwrap().bindings[0].mesh,
            "mesh_from_skins"
        );
        assert_eq!(
            load_appearance(&assets, "people1_only").unwrap().bindings[0].mesh,
            "mesh_people1_only"
        );
    }

    /// A suit read through an index (a download folder holding an index
    /// named after itself) looks its meshes up on the index's path, a
    /// suit the registry read on the registry's (0x59e32a, on the
    /// appearance's own path, 0x59e1b6 and 0x59e59b): a `.bmf` on the
    /// path, then a `.skn` on it, before either from the fallback.
    #[test]
    fn a_suit_takes_its_meshes_from_the_path_it_was_read_on() {
        let dir = ScratchInstall::new("mesh_path");
        let z = |mesh: &Mesh| mesh.vertices[0].position[2];
        dir.write(
            "GameData/Skins/test-skeleton.cmx.bcf",
            &synthetic_skeleton_bcf("test"),
        );
        dir.write("Downloads/Pets/Pets.ndx", b"");
        dir.write(
            "Downloads/Pets/pets.cmx",
            &synthetic_cmx(&[("pet_suit", &[("HEAD", "xskin-p-HEAD-HEAD")])]),
        );
        dir.write(
            "GameData/Skins/registry.cmx",
            &synthetic_cmx(&[("registry_suit", &[("HEAD", "xskin-r-HEAD-HEAD")])]),
        );
        for (folder, mesh, at) in [
            ("Downloads/Pets", "xskin-p-HEAD-HEAD", 1.0),
            ("GameData/Skins", "xskin-p-HEAD-HEAD", 2.0),
            ("GameData/Skins", "xskin-r-HEAD-HEAD", 3.0),
            ("Downloads/Pets", "xskin-r-HEAD-HEAD", 4.0),
        ] {
            dir.write(
                &format!("{folder}/{mesh}.skn"),
                &synthetic_skn(mesh, "tex", "HEAD", at),
            );
        }
        dir.write(
            "Downloads/Pets/xskin-q-HEAD-HEAD.skn",
            &synthetic_skn("xskin-q-HEAD-HEAD", "tex", "HEAD", 5.0),
        );
        dir.write("GameData/Skins/xskin-q-HEAD-HEAD.bmf", b"not a mesh");
        dir.write("GameData/Skins/tex.bmp", &synthetic_bmp_rgb([90, 90, 90]));
        let assets = Assets::scan(&dir.0).unwrap();

        let (pet, path) = load_appearance_on_path(&assets, "pet_suit").unwrap();
        assert_eq!(path, Search::Index);
        let mesh = load_mesh_in(&assets, &pet.bindings[0].mesh, path).unwrap();
        assert_eq!(z(&mesh), 1.0);
        // The registry's order would take the base game's copy.
        assert_eq!(z(&load_mesh(&assets, "xskin-p-HEAD-HEAD").unwrap()), 2.0);

        // 0x59e32a takes a `.skn` on the path before a `.bmf` off it.
        let mesh = load_mesh_in(&assets, "xskin-q-HEAD-HEAD", Search::Index).unwrap();
        assert_eq!(z(&mesh), 5.0);
        // On the registry's path the `.bmf` (not a mesh) is taken first.
        assert!(load_mesh(&assets, "xskin-q-HEAD-HEAD").is_err());

        let (registry, path) = load_appearance_on_path(&assets, "registry_suit").unwrap();
        assert_eq!(path, Search::Skins);
        let mesh = load_mesh_in(&assets, &registry.bindings[0].mesh, path).unwrap();
        assert_eq!(z(&mesh), 3.0);

        // A live slot's catalog gives the same path.
        let (_, path) =
            load_appearance_live_on_path(&assets, "pet_suit", Some("Downloads/Pets/pets.cmx"))
                .unwrap();
        assert_eq!(path, Search::Index);
        let outfit = Outfit {
            parts: vec![("pet_suit".into(), String::new())],
        };
        let body = Body::load(&assets, "test", &outfit).unwrap();
        assert_eq!(body.parts[0].mesh.vertices[0].position[2], 1.0);
    }

    /// Without an index of its own, a download folder is on the registry's
    /// path, before the base game's archives of `GameData/Animation`.
    #[test]
    fn an_indexed_download_folders_catalogs_load_after_the_animation_archives() {
        let file = |name: &str, rank: usize, id: u32| (name.to_owned(), rank, id);
        let dir = ScratchInstall::new("catalog_order");
        dir.write("Downloads/Pets/Pets.ndx", b"");
        let assets = Assets::scan(&dir.0).unwrap();
        let rank = |folder: &str| assets.rank(Search::Skins, folder);
        let order = load_order(vec![
            file("a.cmx", rank("downloads/pets"), 1),
            file("b.cmx", rank("gamedata/animation"), 2),
            file("c.cmx", rank("downloads/plain"), 3),
            file("d.cmx", rank("gamedata/skins"), 4),
        ]);
        let ids: Vec<u32> = order.iter().map(|(_, id)| *id).collect();
        assert_eq!(ids, [4, 3, 2, 1]);
    }
}
