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
/// Where the face goes in a portrait cell, and its size: 1.91's
/// globals `0x6f2658..0x6f2664` (5, 2, 35, 41), after the cell's 45 by
/// 45 at `0x6f2650` and `0x6f2654`.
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
    /// A strip's whole first third, where it is larger than the face
    /// [`Faces::face`] keeps: the atlas stretches all of it.
    thirds: BTreeMap<u32, Image>,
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
                Some(chunk) => first_face(&bitmap::bmp(iff.data(chunk)).map_err(Error::Format)?),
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
        let mut strips = Vec::new();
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
            if let Some(third) = face {
                strips.push((guid, third));
            }
        }
        let mut faces = Self {
            faces: BTreeMap::new(),
            thirds: BTreeMap::new(),
            moods,
            thumbnails,
            names,
            bios,
        };
        for (guid, third) in strips {
            faces.insert_third(guid, third);
        }
        Ok(faces)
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

    /// Sets the face of `guid` from its strip's first third: the panels'
    /// face is its top left, at most 35 by 41; the atlas keeps it whole.
    pub(crate) fn insert_third(&mut self, guid: u32, third: Image) {
        let [_, _, width, height] = FACE;
        let Some(face) = third.crop(0, 0, third.width.min(width), third.height.min(height)) else {
            return;
        };
        let whole = (face.width, face.height) == (third.width, third.height);
        self.insert(guid, face);
        if !whole {
            self.thirds.insert(guid, third);
        }
    }

    pub fn insert(&mut self, guid: u32, face: Image) {
        self.thirds.remove(&guid);
        self.faces.insert(guid, face);
    }

    /// The face of `guid` the panels show: its strip's first third, cut
    /// to at most 35 by 41 from the top left.
    pub fn face(&self, guid: u32) -> Option<&Image> {
        self.faces.get(&guid)
    }

    /// The face of `guid` the portrait atlas draws (`0x4e7082`): its
    /// strip's whole first third, which [`Faces::face`] is unless the
    /// third is larger than 35 by 41.
    pub(crate) fn atlas_face(&self, guid: u32) -> Option<&Image> {
        self.thirds.get(&guid).or_else(|| self.faces.get(&guid))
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

    /// The 45 by 45 portrait of `guid` in cell `cell` (0 to 3) of 1.91's
    /// portrait atlas (`0x4e7082`): the template's pixels there, with the
    /// face stretched into the cell's 35 by 41 face rect at (5, 2).
    pub fn portrait(&self, art: &Art, guid: u32, cell: u32) -> Option<Image> {
        if cell >= 4 {
            return None;
        }
        Some(portrait_cell(
            art.image(TEMPLATE)?,
            cell,
            self.atlas_face(guid)?,
        ))
    }
}

/// The face 1.91 takes from a `BMP_` [`FACES`] strip: its first third,
/// `(l, t, l + (r - l) / 3, b)` (`0x4e719f..0x4e71c7`), at the strip's
/// own size. None when the third is empty.
pub(crate) fn first_face(strip: &Image) -> Option<Image> {
    strip.crop(0, 0, strip.width / 3, strip.height)
}

/// Cell `cell` of 1.91's portrait atlas (`0x4e7082`), 45 by 45: the
/// whole portrait template `template` with `face` drawn on it.
///
/// - The atlas is a fixed size (`4 * 45` by `3 * 45`,
///   `0x4e70d2..0x4e70e6`). The template is blitted into it at its own
///   size (`0x4e716d..0x4e7196`), and readers take fixed 45 by 45 rects
///   (the dialog's at `0x4363e8..0x4363f7`). So the cell is always 45 by
///   45 and holds the template's pixels from (`45 * cell`, 0), whatever
///   the template's width; what a smaller template leaves uncovered is
///   transparent here.
/// - The face goes in the 35 by 41 rect at (5, 2) ([`FACE`]) through the
///   bitmap blit `0x5dee3e` and the DirectDraw wrapper's slot `+0x1c`
///   (`0x60505f`), which hands both rects to `IDirectDrawSurface::Blt`, so
///   a source of another size is stretched. Every person's strip in the
///   install is 105 by 41, a third of exactly 35 by 41; another size is
///   stretched nearest neighbour (`floor(i * source / target)` on each
///   axis, the rule the port's other `Blt` stretches use).
/// - The atlas is keyed with the interface's key colour (`0x4e711e`,
///   `[0x6f2ab4]`), and its readers blit it keyed (`0x52477c`), so every
///   pixel of that colour, the face's too, is transparent.
pub(crate) fn portrait_cell(template: &Image, cell: u32, face: &Image) -> Image {
    const CELL: u32 = 45;
    let origin = cell.saturating_mul(CELL);
    let mut cell = Image {
        width: CELL,
        height: CELL,
        rgba: vec![0; (CELL * CELL * 4) as usize],
    };
    let mut put = |x: u32, y: u32, p: [u8; 4]| {
        if x < CELL && y < CELL {
            let i = ((y * CELL + x) * 4) as usize;
            cell.rgba[i..i + 4].copy_from_slice(&p);
        }
    };
    for y in 0..CELL {
        for x in 0..CELL {
            if let Some(p) = origin.checked_add(x).and_then(|tx| template.pixel(tx, y)) {
                put(x, y, p);
            }
        }
    }
    let [left, top, width, height] = FACE;
    if face.width > 0 && face.height > 0 {
        for y in 0..height {
            let sy = (u64::from(y) * u64::from(face.height) / u64::from(height)) as u32;
            for x in 0..width {
                let sx = (u64::from(x) * u64::from(face.width) / u64::from(width)) as u32;
                if let Some(p) = face.pixel(sx, sy) {
                    put(x + left, y + top, p);
                }
            }
        }
    }
    cell.key(crate::art::KEY);
    cell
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
