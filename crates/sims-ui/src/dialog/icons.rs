//! A dialog's icon: catalog text, person portraits, object icons and the named and job icons.

use super::*;

/// OBJD byte offsets used when resolving object display names and portraits.
const OBJD_MASTER_OFFSET: usize = 0x14;
const OBJD_SUB_INDEX_OFFSET: usize = 0x16;
const OBJD_CTSS_OFFSET: usize = 0x52;
const PERSON_KIND: u16 = 2;
/// `BMP_` 2002 is the character portrait embedded in `Characters/*.iff` (`0x4e9338`).
const PORTRAIT_BMP_ID: u16 = 2002;
const FACE_SIZE: u32 = 45;

/// Reads the definition's localized catalog name and description via 1.91's
/// `0x457d3b` / `0x4061e3` rules (`CATS` `description\0name\0`, `CTSS` in
/// loader order, person multi-language fallback, `*<OBJD label>` fallback).
fn catalog_text(guid: u32, world: &World, index: &Index, catalog: &Catalog) -> Option<CatalogText> {
    let resolved_guid = world.characters.definition(guid);
    let obj = catalog.object(resolved_guid)?;
    let res = index.resources.get(obj.resource)?;
    let bytes = res.read().ok()?;
    let iff = Iff::parse(bytes).ok()?;
    let chunk = iff.get(b"OBJD", obj.chunk)?;
    let data = iff.data(chunk);
    let ctss_id = if data.len() >= OBJD_CTSS_OFFSET + 2 {
        u16::from_le_bytes([data[OBJD_CTSS_OFFSET], data[OBJD_CTSS_OFFSET + 1]])
    } else {
        0
    };
    let cats = iff.get(b"CATS", ctss_id).map(|c| iff.data(c));
    let ctss = iff
        .get(b"CTSS", ctss_id)
        .map(|c| (iff.data(c), iff.resource_flags(c)));
    CatalogText::read(
        cats,
        ctss,
        iff.label_bytes(chunk),
        US_ENGLISH,
        obj.kind == PERSON_KIND,
    )
    .ok()
}

/// Reads a localized catalog display name (`0x4573d9` / `0x457d3b` / `0x4061e3`)
/// for `guid`, honoring runtime Make New Character names and cached `Faces`.
pub(super) fn catalog_display_name(
    guid: u32,
    world: &World,
    index: &Index,
    catalog: &Catalog,
    faces: Option<&Faces>,
    character_names: Option<&std::collections::BTreeMap<u32, String>>,
) -> Option<String> {
    if let Some(name) = character_names
        .and_then(|m| m.get(&guid))
        .filter(|s| !s.is_empty())
    {
        return Some(name.clone());
    }
    if let Some(name) = faces.and_then(|f| f.name(guid)).filter(|s| !s.is_empty()) {
        return Some(name.to_owned());
    }
    let text = catalog_text(guid, world, index, catalog)?;
    let name = sims_formats::strings::decode(&text.name, US_ENGLISH);
    (!name.is_empty()).then_some(name)
}

/// Reads the localized catalog description (`0x4573de` / `0x457d3b` +0xc /
/// `0x4061e3`, `CTSS` slot 2 or `CATS` first C-string) for `guid`. Returns
/// `""` when the definition has no description.
pub(super) fn catalog_description(
    guid: u32,
    world: &World,
    index: &Index,
    catalog: &Catalog,
) -> String {
    catalog_text(guid, world, index, catalog)
        .map(|text| sims_formats::strings::decode(&text.description, US_ENGLISH))
        .unwrap_or_default()
}

/// Whether `guid` is in the interface's table of person types (`0x4e9753`,
/// `OBJD` type 2 at startup or created by Make New Character), matching
/// `sims_vm`'s `listed_person_type` used by `$NeighborLocal` (`0x44c616`).
pub(super) fn is_listed_person(guid: u32, world: &World, catalog: &Catalog) -> bool {
    world.characters.made.contains_key(&guid)
        || catalog.object(guid).is_some_and(|o| o.kind == PERSON_KIND)
}

/// Resolves the master GUID for a multi-tile object (`0x45728d..0x43ae0a`).
/// Returns `None` for a multi-tile sub-object whose group has no master
/// (`0x436345..0x43634d`), matching native mode-0 icon handling.
pub(super) fn master_guid_opt(
    guid: u32,
    world: &World,
    index: &Index,
    catalog: &Catalog,
) -> Option<u32> {
    if world.characters.made.contains_key(&guid) {
        return Some(guid);
    }
    let obj = catalog.object(guid)?;
    let res = index.resources.get(obj.resource)?;
    let bytes = res.read().ok()?;
    let iff = Iff::parse(bytes).ok()?;
    let chunk = iff.get(b"OBJD", obj.chunk)?;
    let data = iff.data(chunk);
    if data.len() < OBJD_SUB_INDEX_OFFSET + 2 {
        return Some(guid);
    }
    let master = i16::from_le_bytes([data[OBJD_MASTER_OFFSET], data[OBJD_MASTER_OFFSET + 1]]);
    let sub_index =
        i16::from_le_bytes([data[OBJD_SUB_INDEX_OFFSET], data[OBJD_SUB_INDEX_OFFSET + 1]]);
    if master == 0 || sub_index == -1 {
        return Some(guid);
    }
    for (&cand_guid, &idx) in &catalog.by_guid {
        let cand = &catalog.objects[idx];
        if cand.resource != obj.resource {
            continue;
        }
        let Some(c) = iff.get(b"OBJD", cand.chunk) else {
            continue;
        };
        let d = iff.data(c);
        if d.len() >= OBJD_SUB_INDEX_OFFSET + 2 {
            let cm = i16::from_le_bytes([d[OBJD_MASTER_OFFSET], d[OBJD_MASTER_OFFSET + 1]]);
            let cs = i16::from_le_bytes([d[OBJD_SUB_INDEX_OFFSET], d[OBJD_SUB_INDEX_OFFSET + 1]]);
            if cm == master && cs == -1 {
                return Some(cand_guid);
            }
        }
    }
    None
}

/// Resolves the master GUID for a multi-tile object, falling back to `guid`
/// when reading an object thumbnail directly.
/// Whether `guid`'s own definition is a tile of a multi-tile object other
/// than its lead (master ID not 0, sub-index not -1, 0x4575b8), read from
/// its OBJD rather than through the catalog's lead lookup.
fn is_non_lead_tile(guid: u32, index: &Index, catalog: &Catalog) -> bool {
    let Some(obj) = catalog.object(guid) else {
        return false;
    };
    let Some(Ok(bytes)) = index.resources.get(obj.resource).map(|res| res.read()) else {
        return false;
    };
    let Ok(iff) = Iff::parse(bytes) else {
        return false;
    };
    let Some(data) = iff.get(b"OBJD", obj.chunk).map(|chunk| iff.data(chunk)) else {
        return false;
    };
    let word = |at: usize| {
        data.get(at..at + 2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
    };
    matches!(
        (word(OBJD_MASTER_OFFSET), word(OBJD_SUB_INDEX_OFFSET)),
        (Some(master), Some(sub)) if master != 0 && sub != -1
    )
}

fn master_guid_for(guid: u32, index: &Index, catalog: &Catalog) -> u32 {
    let Some(obj) = catalog.object(guid) else {
        return guid;
    };
    let Some(res) = index.resources.get(obj.resource) else {
        return guid;
    };
    let Ok(bytes) = res.read() else {
        return guid;
    };
    let Ok(iff) = Iff::parse(bytes) else {
        return guid;
    };
    let Some(chunk) = iff.get(b"OBJD", obj.chunk) else {
        return guid;
    };
    let data = iff.data(chunk);
    if data.len() < OBJD_SUB_INDEX_OFFSET + 2 {
        return guid;
    }
    let master = i16::from_le_bytes([data[OBJD_MASTER_OFFSET], data[OBJD_MASTER_OFFSET + 1]]);
    let sub_index =
        i16::from_le_bytes([data[OBJD_SUB_INDEX_OFFSET], data[OBJD_SUB_INDEX_OFFSET + 1]]);
    if master == 0 || sub_index == -1 {
        return guid;
    }
    for (&cand_guid, &idx) in &catalog.by_guid {
        let cand = &catalog.objects[idx];
        if cand.resource != obj.resource {
            continue;
        }
        let Some(c) = iff.get(b"OBJD", cand.chunk) else {
            continue;
        };
        let d = iff.data(c);
        if d.len() >= OBJD_SUB_INDEX_OFFSET + 2 {
            let cm = i16::from_le_bytes([d[OBJD_MASTER_OFFSET], d[OBJD_MASTER_OFFSET + 1]]);
            let cs = i16::from_le_bytes([d[OBJD_SUB_INDEX_OFFSET], d[OBJD_SUB_INDEX_OFFSET + 1]]);
            if cm == master && cs == -1 {
                return cand_guid;
            }
        }
    }
    guid
}

/// Whether `guid`'s definition is a person's (0x4575d2, `OBJD` +0x12 is
/// 2): a made character, else the catalog's definition of `guid`, else a
/// live person object of a type the catalog lacks. A neighbour record
/// says nothing by itself, as the neighbourhood also keeps records of
/// other kinds (0x436399 tests the record's definition).
fn is_person_guid(guid: u32, world: &World, catalog: &Catalog) -> bool {
    if world.characters.made.contains_key(&guid) {
        return true;
    }
    if let Some(object) = catalog.object(guid) {
        return object.kind == PERSON_KIND;
    }
    world
        .objects
        .values()
        .any(|o| o.guid == guid && o.person.is_some())
}

/// Whether the interface's person table has an entry for `guid`
/// (0x4e9753): every registered definition of type 2 adds one, so a
/// later definition of another kind with the same GUID leaves it there,
/// and Make New Character adds its own (as `sims_vm`'s
/// `in_portrait_table`).
pub(super) fn in_portrait_table(guid: u32, world: &World, catalog: &Catalog) -> bool {
    world.characters.made.contains_key(&guid)
        || catalog
            .objects
            .iter()
            .any(|o| o.guid == guid && o.kind == PERSON_KIND)
}

/// Normalizes a character portrait bitmap into a 45×45 face image so
/// `dialog::layout` backs it with the portrait backing bitmap (`4992`,
/// `0x524a6c..0x524ae7`).
fn normalize_face_45(src: &Image) -> Image {
    if src.width == FACE_SIZE && src.height == FACE_SIZE {
        return src.clone();
    }
    // Many character `BMP_ 2002` strips pack multiple square cells side by side.
    let src_w =
        if src.height > 0 && src.width >= src.height * 2 && src.width.is_multiple_of(src.height) {
            src.height
        } else {
            src.width.max(1)
        };
    let src_h = src.height.max(1);
    let mut rgba = vec![0u8; (FACE_SIZE * FACE_SIZE * 4) as usize];
    for y in 0..FACE_SIZE {
        let sy = ((u64::from(y) * u64::from(src_h)) / u64::from(FACE_SIZE))
            .min(u64::from(src_h - 1)) as u32;
        for x in 0..FACE_SIZE {
            let sx = ((u64::from(x) * u64::from(src_w)) / u64::from(FACE_SIZE))
                .min(u64::from(src_w - 1)) as u32;
            if let Some(px) = src.pixel(sx, sy) {
                let off = ((y * FACE_SIZE + x) * 4) as usize;
                rgba[off..off + 4].copy_from_slice(&px);
            }
        }
    }
    Image {
        width: FACE_SIZE,
        height: FACE_SIZE,
        rgba,
    }
}

/// Resolves a 45×45 person portrait for `guid` (backed by the portrait
/// backing bitmap `4992`): the interface's face (0x4e92a8: the table entry's bitmap),
/// else the type file's `BMP_` 2002 alone (0x4e9260 with `0x7d2`, through
/// 0x4e893e and 0x5a5752); no other picture stands in. Where 1.91 then
/// renders the face itself (0x4e8c5d, a person's head drawn by the people
/// renderer) this has none.
pub(super) fn resolve_person_portrait(
    guid: u32,
    world: &World,
    index: &Index,
    catalog: &Catalog,
    faces: Option<&Faces>,
) -> Option<Image> {
    if let Some(face) = faces.and_then(|f| f.face(guid)) {
        return Some(normalize_face_45(face));
    }
    let lookup_guid = world
        .characters
        .made
        .get(&guid)
        .map_or(guid, |made| made.template);
    if let Some(face) = faces.and_then(|f| f.face(lookup_guid)) {
        return Some(normalize_face_45(face));
    }
    let obj = catalog.object(lookup_guid)?;
    let res = index.resources.get(obj.resource)?;
    let bytes = res.read().ok()?;
    let iff = Iff::parse(bytes).ok()?;
    let chunk = iff.get(b"BMP_", PORTRAIT_BMP_ID)?;
    let mut img = bitmap::bmp(iff.data(chunk)).ok()?;
    img.key(KEY);
    Some(normalize_face_45(&img))
}

/// Resolves a catalog icon / thumbnail for non-person object `guid`.
fn resolve_object_icon(
    guid: u32,
    index: &Index,
    catalog: &Catalog,
    thumbnails: Option<&mut Thumbnails>,
    art: Option<&Art>,
) -> Option<Image> {
    let master = master_guid_for(guid, index, catalog);
    let extract = |thumbs: &mut Thumbnails| -> Option<Image> {
        let _ = thumbs.read(index, catalog, master);
        if let Some(art) = art
            && let Some(icon) = thumbs.icon(art, master)
        {
            return Some(icon);
        }
        let thumb = thumbs.item(master).and_then(|i| i.thumbnail.as_ref())?;
        let w = if thumb.width > crate::thumbnail::SIZE {
            thumb.width / 2
        } else {
            thumb.width
        };
        let h = thumb.height;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                if let Some(px) = thumb.pixel(x, y) {
                    let off = ((y * w + x) * 4) as usize;
                    rgba[off..off + 4].copy_from_slice(&px);
                }
            }
        }
        Some(Image {
            width: w,
            height: h,
            rgba,
        })
    };
    if let Some(thumbs) = thumbnails {
        extract(thumbs)
    } else {
        let mut temp = Thumbnails::default();
        extract(&mut temp)
    }
}

/// The 120×120 dialog picture of non-person object `guid`
/// ([`Thumbnails::dialog_picture`], 0x436408..0x436533), or None when its
/// definition has no catalog item (+0x84): that includes a tile of a
/// multi-tile object other than its lead, as a `$Object` token can name
/// (0x44c1af), since only a lead keeps one.
fn resolve_object_picture(
    guid: u32,
    index: &Index,
    catalog: &Catalog,
    thumbnails: Option<&mut Thumbnails>,
) -> Option<Image> {
    if is_non_lead_tile(guid, index, catalog) {
        return None;
    }
    let picture = |thumbs: &mut Thumbnails| {
        let _ = thumbs.read(index, catalog, guid);
        let _ = thumbs.read_dialog_preview(index, catalog, guid);
        thumbs.dialog_picture(guid)
    };
    match thumbnails {
        Some(thumbs) => picture(thumbs),
        None => picture(&mut Thumbnails::default()),
    }
}

/// Resolves a dialog's icon for `guid` (0x436399..0x436533), for icon
/// modes 0 and 2:
/// - a person (0x4575d2, `OBJD` type 2) shows its 45×45 portrait
///   ([`resolve_person_portrait`]) when the interface's table lists its
///   type (0x4e9753, [`in_portrait_table`]); an unlisted type (`-1`,
///   0x4363ba) or a listed one with no portrait (0x4e92a8 false,
///   0x4363da) has no icon. A person never shows an object's picture.
/// - anything else shows its 120×120 picture (0x436408..0x436533).
pub(super) fn resolve_guid_icon(
    guid: u32,
    world: &World,
    index: &Index,
    catalog: &Catalog,
    faces: Option<&Faces>,
    thumbnails: Option<&mut Thumbnails>,
) -> Option<Image> {
    if is_person_guid(guid, world, catalog) {
        if !in_portrait_table(guid, world, catalog) {
            return None;
        }
        return resolve_person_portrait(guid, world, index, catalog, faces);
    }
    resolve_object_picture(guid, index, catalog, thumbnails)
}

/// What a named dialog icon asks for: icon mode 4's formatted string
/// operand 1, read at 0x436536..0x436933 when nothing set the icon yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamedIcon {
    /// `gz N` and `gzi N`: UI bitmap N (0x4368b6, loaded by 0x5a578d).
    /// A category of two letters keeps only the first quarter of the
    /// width, a button strip's first cell (0x4368ff); `gzi` keeps it all.
    Global { id: i32, button_cell: bool },
    /// `my N`: `BMP_` N in the caller's own file (0x43665a..0x43669e,
    /// 0x5a5752), whole.
    Mine(i32),
    /// `guid N`: the catalog picture of type N (0x4366d8..0x436728:
    /// 0x43ac10, its picture at +0x84, 45 by 45).
    Type(u32),
    /// `rel`: the third of the five faces of the person the selected Sim's
    /// relationship list starts with (0x436762..0x436816: 0x4e986d,
    /// 0x4e9deb listing everyone, 0x4e94a4). The number is not read.
    Relation,
    /// `job N`: row N of the 22 job pictures; -1 is the school's row 11
    /// (0x436850..0x4368b4, 0x530a7b).
    Job(i32),
}

/// Reads a named icon the way 0x436552..0x436850 does:
///
/// - The text is split at its first space into a category and a number.
///   Every later space is dropped, so `gz 4 5 0 0` reads 4500, and the
///   string ends at a NUL.
/// - The category is compared without ASCII case (0x46f891).
/// - The number is the CRT's `atol` (0x636029 → 0x635f9e): leading
///   white space, a sign, then digits, wrapping on overflow.
/// - An unknown category, or a `gz`, `gzi` or `my` number of 0, shows
///   nothing.
pub fn named_icon(text: &str) -> Option<NamedIcon> {
    let mut category = Vec::new();
    let mut number = Vec::new();
    let mut second = false;
    for &byte in text.as_bytes().iter().take_while(|&&b| b != 0) {
        if byte == b' ' {
            second = true;
        } else if second {
            number.push(byte);
        } else {
            category.push(byte);
        }
    }
    let atol = || {
        let digits = number
            .iter()
            .position(|b| !matches!(b, b'\t' | b'\n' | 0x0b | 0x0c | b'\r'))
            .map_or(&[][..], |at| &number[at..]);
        let (negative, digits) = match digits.first() {
            Some(b'-') => (true, &digits[1..]),
            Some(b'+') => (false, &digits[1..]),
            _ => (false, digits),
        };
        let value = digits
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .fold(0u32, |n, d| {
                n.wrapping_mul(10).wrapping_add(u32::from(d - b'0'))
            });
        (if negative {
            value.wrapping_neg()
        } else {
            value
        }) as i32
    };
    let is = |name: &str| category.eq_ignore_ascii_case(name.as_bytes());
    if is("gz") || is("gzi") {
        let id = atol();
        (id != 0).then_some(NamedIcon::Global {
            id,
            button_cell: category.len() == 2,
        })
    } else if is("my") {
        let id = atol();
        (id != 0).then_some(NamedIcon::Mine(id))
    } else if is("guid") {
        Some(NamedIcon::Type(atol() as u32))
    } else if is("rel") {
        Some(NamedIcon::Relation)
    } else if is("job") {
        Some(NamedIcon::Job(atol()))
    } else {
        None
    }
}

/// The job pictures' row for `job` (0x530a7b): -1, the school, is row
/// 11, and only 0 to 21 name a row.
pub fn job_row(job: i32) -> Option<u32> {
    let row = if job == -1 { 11 } else { job };
    u32::try_from(row).ok().filter(|&row| row < 22)
}

/// The picture a named icon shows, or None where the original shows none.
pub(super) fn resolve_named_icon(
    named: NamedIcon,
    caller_guid: u32,
    world: &World,
    index: &Index,
    catalog: &Catalog,
    ctx: &mut DialogContext<'_>,
) -> Option<Image> {
    match named {
        NamedIcon::Global { id, button_cell } => {
            let image = match ctx.art.and_then(|art| art.image(id)) {
                Some(image) => image.clone(),
                None => ctx.ui?.bitmap(id, US_ENGLISH).ok()??,
            };
            global_picture(image, button_cell)
        }
        NamedIcon::Mine(id) => {
            let id = u16::try_from(id).ok()?;
            let object = catalog.object(world.characters.definition(caller_guid))?;
            let iff = Iff::parse(index.resources.get(object.resource)?.read().ok()?).ok()?;
            let mut image = bitmap::bmp(iff.data(iff.get(b"BMP_", id)?)).ok()?;
            image.key(KEY);
            Some(image)
        }
        NamedIcon::Type(guid) => {
            catalog.object(guid)?;
            resolve_object_icon(guid, index, catalog, ctx.thumbnails.as_deref_mut(), ctx.art)
        }
        NamedIcon::Relation => {
            let known = ctx.known?;
            let selected = world.objects.get(&world.selected()?)?;
            let first = crate::household::first_relation(world, selected.guid, ctx.members, known)?;
            let moods = match ctx.faces.and_then(|f| f.moods(first)) {
                Some(moods) => moods.clone(),
                None => {
                    let object = catalog.object(first)?;
                    let iff =
                        Iff::parse(index.resources.get(object.resource)?.read().ok()?).ok()?;
                    let mut image =
                        bitmap::bmp(iff.data(iff.get(b"BMP_", crate::household::MOODS)?)).ok()?;
                    image.key(KEY);
                    image
                }
            };
            let width = moods.width / 5;
            moods.crop(2 * width, 0, width, moods.height)
        }
        NamedIcon::Job(job) => job_picture(ctx.art?, job),
    }
}

/// A `gz`/`gzi` bitmap keyed (0x436928) and, for `gz`, cut to its first
/// quarter (0x4368ff..0x43690f).
pub(super) fn global_picture(mut image: Image, button_cell: bool) -> Option<Image> {
    image.key(KEY);
    if button_cell {
        image = image.crop(0, 0, image.width / 4, image.height)?;
    }
    Some(image)
}

/// Row [`job_row`] of the job pictures (`kJobPopupComposite`), the
/// height split evenly in 22 (0x530a95..0x530ad4).
pub(super) fn job_picture(art: &Art, job: i32) -> Option<Image> {
    let row = job_row(job)?;
    let image = art.image(crate::hud::id::JOB_POPUP)?;
    let height = image.height / 22;
    image.crop(0, height * row, image.width, height)
}
