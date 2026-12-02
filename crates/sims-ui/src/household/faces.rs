//! Portraits, mood faces, first names and bios from the people's objects.

use super::*;

/// The face of a person in their character file: `BMP_` 2002 holds three
/// faces side by side, and the panel shows the first.
pub const FACES: u16 = 2002;
/// The relationship panel's faces of a person: `BMP_` 2003 holds five
/// side by side, on red through green, for the lifetime relationship
/// (0x4e94a4 asks for 2003).
pub const MOODS: u16 = 2003;
/// A person's 25 by 25 thumbnail, framed in blue on black: `BMP_` 2004,
/// which the neighborhood's lot card draws for each member (`0x4e9556`
/// reads it through `0x4e9260(person, 0x7d4)`).
pub const THUMBNAIL: u16 = 2004;
/// The portrait frame the face is drawn on (kPeopleTemplate): four 45 by
/// 45 cells.
pub const TEMPLATE: i32 = 4600;
/// Where the face goes in a portrait cell, and its size: the old
/// prototype's layout (legacy/crates/sims-app/src/original_hud.rs
/// `Thumbnails`, `[45, 45, 5, 2, 35, 41]`).
const FACE: [u32; 4] = [5, 2, 35, 41];

/// The definition word that names a type's catalog strings (`CTSS`):
/// word 41 of its `OBJD`. A person's first name is the table's first
/// string; Mortimer's file has 2000 there, and `CTSS` 2000 starts with
/// "Mortimer".
const CATALOG_STRINGS: usize = 41;

/// The faces and first names of people, by the GUID of their type.
#[derive(Debug, Clone, Default)]
pub struct Faces {
    faces: BTreeMap<u32, Image>,
    moods: BTreeMap<u32, Image>,
    thumbnails: BTreeMap<u32, Image>,
    names: BTreeMap<u32, String>,
    bios: BTreeMap<u32, String>,
}

impl Faces {
    /// Reads the faces and the first name of each of `guids` from its
    /// character file. A type with no file, no faces or no name is left
    /// out of what it lacks; a face that does not decode is an error.
    pub fn load(index: &Index, catalog: &Catalog, guids: &[u32]) -> Result<Self> {
        Self::load_with_pool(index, catalog, guids, &ArchivePool::new())
    }

    /// Like [`Faces::load`], reusing open archive handles from `pool` and
    /// decoding character portraits in parallel while inserting in exact
    /// `guids` order.
    pub fn load_with_pool(
        index: &Index,
        catalog: &Catalog,
        guids: &[u32],
        pool: &ArchivePool,
    ) -> Result<Self> {
        type FaceRow = Result<
            Option<(
                u32,
                Option<String>,
                Option<String>,
                Option<Image>,
                Option<Image>,
                Option<Image>,
            )>,
        >;
        let decode_one = |&guid: &u32| -> FaceRow {
            let Some(object) = catalog.object(guid) else {
                return Ok(None);
            };
            let Some(resource) = index.resources.get(object.resource) else {
                return Ok(None);
            };
            let iff = Iff::parse(resource.read_with(pool).map_err(Error::Content)?)
                .map_err(Error::Format)?;
            let (name, bio) = catalog_name_and_bio(&iff, object.chunk);
            let mood = match iff.get(b"BMP_", MOODS) {
                Some(chunk) => Some(bitmap::bmp(iff.data(chunk)).map_err(Error::Format)?),
                None => None,
            };
            // The thumbnail only serves the lot card, which falls back to
            // the face: one that does not decode is taken as missing.
            let thumbnail = iff
                .get(b"BMP_", THUMBNAIL)
                .and_then(|chunk| bitmap::bmp(iff.data(chunk)).ok());
            let face = match iff.get(b"BMP_", FACES) {
                Some(chunk) => {
                    let image = bitmap::bmp(iff.data(chunk)).map_err(Error::Format)?;
                    image.crop(
                        0,
                        0,
                        (image.width / 3).min(FACE[2]),
                        image.height.min(FACE[3]),
                    )
                }
                None => None,
            };
            Ok(Some((guid, name, bio, mood, face, thumbnail)))
        };
        let workers = if guids.len() <= 2 {
            1
        } else {
            std::thread::available_parallelism()
                .map(usize::from)
                .unwrap_or(1)
                .clamp(1, 8)
                .min(guids.len())
        };
        let rows: Vec<FaceRow> = if workers <= 1 {
            guids.iter().map(decode_one).collect()
        } else {
            let chunk_size = guids.len().div_ceil(workers);
            std::thread::scope(|scope| {
                let handles: Vec<_> = guids
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || chunk.iter().map(decode_one).collect::<Vec<_>>())
                    })
                    .collect();
                let mut out = Vec::with_capacity(guids.len());
                for handle in handles {
                    out.extend(handle.join().expect("faces worker panicked"));
                }
                out
            })
        };
        let mut faces = BTreeMap::new();
        let mut moods = BTreeMap::new();
        let mut thumbnails = BTreeMap::new();
        let mut names = BTreeMap::new();
        let mut bios = BTreeMap::new();
        for row in rows {
            let Some((guid, name, bio, mood, face, thumbnail)) = row? else {
                continue;
            };
            if let Some(bio) = bio {
                bios.insert(guid, bio);
            }
            if let Some(thumbnail) = thumbnail {
                thumbnails.insert(guid, thumbnail);
            }
            if let Some(name) = name {
                names.insert(guid, name);
            }
            if let Some(mood) = mood {
                moods.insert(guid, mood);
            }
            if let Some(face) = face {
                faces.insert(guid, face);
            }
        }
        Ok(Self {
            faces,
            moods,
            thumbnails,
            names,
            bios,
        })
    }

    /// The first name of `guid`'s people, if their file gives one.
    pub fn name(&self, guid: u32) -> Option<&str> {
        self.names.get(&guid).map(String::as_str)
    }

    pub fn insert_name(&mut self, guid: u32, name: &str) {
        self.names.insert(guid, name.to_owned());
    }

    /// What `guid`'s character file says of the person, if it says
    /// anything: its catalog strings' second string, which the portrait's
    /// balloon shows (`0x4e9a81` → `0x457d3b`, the string at `+0xc`).
    pub fn bio(&self, guid: u32) -> Option<&str> {
        self.bios.get(&guid).map(String::as_str)
    }

    pub fn insert_bio(&mut self, guid: u32, bio: &str) {
        self.bios.insert(guid, bio.to_owned());
    }

    pub fn insert(&mut self, guid: u32, face: Image) {
        self.faces.insert(guid, face);
    }

    pub fn face(&self, guid: u32) -> Option<&Image> {
        self.faces.get(&guid)
    }

    pub fn insert_moods(&mut self, guid: u32, moods: Image) {
        self.moods.insert(guid, moods);
    }

    /// The relationship panel's five faces of `guid` ([`MOODS`]).
    pub fn moods(&self, guid: u32) -> Option<&Image> {
        self.moods.get(&guid)
    }

    pub fn insert_thumbnail(&mut self, guid: u32, thumbnail: Image) {
        self.thumbnails.insert(guid, thumbnail);
    }

    /// The framed 25 by 25 thumbnail of `guid` ([`THUMBNAIL`]).
    pub fn thumbnail(&self, guid: u32) -> Option<&Image> {
        self.thumbnails.get(&guid)
    }

    /// The 45 by 45 portrait of `guid` on cell `cell` of the template.
    pub fn portrait(&self, art: &Art, guid: u32, cell: u32) -> Option<Image> {
        let mut portrait = art.cell(TEMPLATE, 4, cell)?;
        let face = self.face(guid)?;
        for y in 0..face.height.min(FACE[3]) {
            for x in 0..face.width.min(FACE[2]) {
                let (Some(p), Some(i)) = (
                    face.pixel(x, y),
                    portrait.width.checked_mul(y + FACE[1]).and_then(|r| {
                        r.checked_add(x + FACE[0])?
                            .checked_mul(4)
                            .map(|i| i as usize)
                    }),
                ) else {
                    continue;
                };
                if let Some(target) = portrait.rgba.get_mut(i..i + 4) {
                    target.copy_from_slice(&p);
                }
            }
        }
        Some(portrait)
    }
}

/// Reads the catalog name and bio (`0x457d3b` / `0x4061e3`) of `OBJD` `chunk`
/// in `iff` via [`sims_content::CatalogText::read`], matching 1.91's `CATS`
/// (`description\0name\0`), multi-run `CTSS` loader order (`0x46ffcc`), and
/// person multi-language fallback. Returns `name = None` when neither `CATS`
/// nor `CTSS` provided a non-empty name (so dialog formatting falls through to
/// `CatalogText::read`'s `*<OBJD label>` while unnamed portraits keep `None`).
fn catalog_name_and_bio(iff: &Iff, chunk: u16) -> (Option<String>, Option<String>) {
    let Some(objd) = iff.get(b"OBJD", chunk) else {
        return (None, None);
    };
    let definition = iff.data(objd);
    let at = CATALOG_STRINGS * 2;
    let Some(id_bytes) = definition.get(at..at + 2).and_then(|b| b.try_into().ok()) else {
        return (None, None);
    };
    let id = u16::from_le_bytes(id_bytes);
    let kind = definition
        .get(0x12..0x14)
        .and_then(|b| b.try_into().ok())
        .map_or(PERSON_KIND, u16::from_le_bytes);
    let cats = iff.get(b"CATS", id).map(|c| iff.data(c));
    let ctss = iff
        .get(b"CTSS", id)
        .map(|c| (iff.data(c), iff.resource_flags(c)));
    // Use an empty sentinel label to detect whether `CatalogText::read` fell
    // back to `*<label>` because no `CATS`/`CTSS` name existed.
    let Ok(text) = sims_content::CatalogText::read(
        cats,
        ctss,
        b"",
        sims_content::ui_graphics::US_ENGLISH,
        kind == PERSON_KIND,
    ) else {
        return (None, None);
    };
    let has_catalog_name = if cats.is_some() || ctss.is_some() {
        // `CatalogText::read` writes `"*"` only when `text.name` was empty before
        // the `*<label>` fallback; re-check whether a real `"*"` came from CATS/CTSS.
        if text.name == b"*" {
            if let Some(cats) = cats {
                cats.iter().position(|&b| b == 0).is_some_and(|first| {
                    cats.get(first + 1..).is_some_and(|r| r.starts_with(b"*\0"))
                })
            } else {
                // Check whether `CTSS` actually held `"*"`.
                sims_content::CatalogText::read(
                    None,
                    ctss,
                    b"x",
                    sims_content::ui_graphics::US_ENGLISH,
                    kind == PERSON_KIND,
                )
                .is_ok_and(|probe| probe.name == b"*")
            }
        } else {
            !text.name.is_empty()
        }
    } else {
        false
    };
    let name = has_catalog_name
        .then(|| sims_formats::strings::decode(&text.name, sims_content::ui_graphics::US_ENGLISH));
    let bio = (!text.description.is_empty()).then(|| {
        sims_formats::strings::decode(&text.description, sims_content::ui_graphics::US_ENGLISH)
    });
    (name, bio)
}
