//! Reading object types' catalog items, their icons and their balloon and dialog pictures, and the definition words they read.

use super::*;

impl Thumbnails {
    /// No items yet, rendering missing thumbnails on `art`'s template
    /// colours (0x4cbfee: the pixel at the middle of cells 0 and 1).
    pub fn with_template(art: &Art) -> Self {
        let centre = SIZE / 2;
        let background = |cell: u32| {
            art.cell(TEMPLATE, 4, cell)
                .and_then(|image| image.pixel(centre, centre))
                .unwrap_or([0; 4])
        };
        Self {
            backgrounds: [background(0), background(1)],
            ..Self::default()
        }
    }

    /// Reads the catalog item `guid`'s objects show, if it was not read.
    /// A type with no file, no definition or no item has none. A file
    /// that cannot be read is an error, and the type is kept with no
    /// item; a thumbnail that does not decode is an error too, but the
    /// item is kept, without its thumbnail, as when it has none. Either
    /// way the type is not read again.
    pub fn read(&mut self, index: &Index, catalog: &Catalog, guid: u32) -> Result<()> {
        if self.items.contains_key(&guid) {
            return Ok(());
        }
        let asked = self.shadows.asked;
        let global = self.global.get(&index.root);
        let shadows = &mut self.shadows;
        match item(
            index,
            catalog,
            guid,
            self.backgrounds,
            shadows,
            global.as_deref(),
        ) {
            Ok((item, problem)) => {
                if self.shadows.asked != asked {
                    self.shadowed.insert(guid);
                }
                self.items.insert(guid, item);
                problem.map_or(Ok(()), Err)
            }
            Err(e) => {
                self.items.insert(guid, None);
                Err(e)
            }
        }
    }

    /// Renders and caches the isometric balloon pictures (zooms 1..=3) for
    /// `guid` (`0x51068b -> 0x4e5306 -> 0x4384c8`), if not already cached.
    /// A balloon's picture record keeps graphic 0 (`0x51035b` passes 0 to
    /// `0x51023e`, read back from `+0x34` at `0x510687`).
    pub fn read_balloon(&mut self, index: &Index, catalog: &Catalog, guid: u32) -> Result<()> {
        let global = self.global.get(&index.root);
        read_pictures(
            &mut self.balloon_pictures,
            (index, catalog, global.as_deref()),
            guid,
            |_| 0,
        )
    }

    /// Renders and caches the isometric pictures (zooms 1..=3) a dialog
    /// draws for `guid` (`0x4e52e4 -> 0x4e5306 -> 0x4384c8`), with the
    /// definition's preview graphic (`0x457569`), if not already cached.
    pub fn read_dialog_preview(
        &mut self,
        index: &Index,
        catalog: &Catalog,
        guid: u32,
    ) -> Result<()> {
        let global = self.global.get(&index.root);
        read_pictures(
            &mut self.dialog_previews,
            (index, catalog, global.as_deref()),
            guid,
            preview_graphic,
        )
    }

    /// Sets the `GameData/floors.iff` rendered thumbnails take their floor
    /// shadow masks from, as tests and hosts with their own art do, in
    /// place of the index's install's. Items already rendered with masks
    /// are read again.
    pub fn set_floors(&mut self, floors: Iff) {
        self.shadows = FloorShadows {
            floors: Some(Some(floors)),
            ..FloorShadows::default()
        };
        for guid in std::mem::take(&mut self.shadowed) {
            self.items.remove(&guid);
        }
    }

    /// Sets `guid`'s item, as tests and hosts with their own art do.
    pub fn insert(&mut self, guid: u32, item: Option<Item>) {
        self.shadowed.remove(&guid);
        self.items.insert(guid, item);
    }

    /// Sets `guid`'s rendered isometric balloon pictures `[zoom 1, zoom 2, zoom 3]`,
    /// for synthetic tests.
    pub fn insert_balloon(&mut self, guid: u32, pictures: Option<[Rendered; 3]>) {
        self.balloon_pictures.insert(guid, pictures);
    }

    /// Sets `guid`'s rendered dialog pictures `[zoom 1, zoom 2, zoom 3]`,
    /// for synthetic tests.
    pub fn insert_dialog_preview(&mut self, guid: u32, pictures: Option<[Rendered; 3]>) {
        self.dialog_previews.insert(guid, pictures);
    }

    /// Whether `guid`'s definition was read for its balloon pictures, so
    /// [`Thumbnails::balloon_picture`]'s None means the fit took a zoom
    /// that draws nothing rather than that there is no preview.
    pub fn has_balloon_pictures(&self, guid: u32) -> bool {
        self.balloon_pictures
            .get(&guid)
            .is_some_and(Option::is_some)
    }

    /// Whether `guid`'s definition was read for its dialog pictures
    /// ([`Thumbnails::read_dialog_preview`]), so
    /// [`Thumbnails::dialog_preview`]'s None means the fit took a zoom that
    /// draws nothing rather than that there is no preview.
    pub fn has_dialog_preview(&self, guid: u32) -> bool {
        self.dialog_previews.get(&guid).is_some_and(Option::is_some)
    }

    /// The picture of `guid` with its definition's preview graphic
    /// (`0x457569`) that `0x4e52e4` draws into a `slot_width` by
    /// `slot_height` slot: `0x4384c8`'s fit with no forced zoom, as
    /// [`Thumbnails::balloon_picture`] takes it with `None`.
    pub fn dialog_preview(&self, guid: u32, slot_width: i32, slot_height: i32) -> Option<&Image> {
        let zooms = self.dialog_previews.get(&guid)?.as_ref()?;
        fitted(zooms, None, slot_width, slot_height)
    }

    /// `guid`'s item, if it was read and there is one.
    pub fn item(&self, guid: u32) -> Option<&Item> {
        self.items.get(&guid)?.as_ref()
    }

    /// The isometric picture of `guid` chosen for a balloon slot of size
    /// `(slot_width, slot_height)` (`0x4384c8`):
    /// - when `zoom` is `Some(z)`, uses zoom `z` directly
    ///   (`0x4385cf..0x438659`, e.g. Hunger right-slot override `2` from
    ///   `0x6f3994`/`0x6f3914`); a zoom outside `1..=3` has no view and
    ///   draws nothing;
    /// - otherwise tries zooms `3`, `2`, `1` in order and takes the first
    ///   whose horizontal and vertical half-margins are each at least `3`
    ///   pixels, falling back to zoom `1` (`0x438660..0x438702`). A zoom
    ///   that draws nothing ([`Rendered::Empty`]) fits any slot at least
    ///   7 by 7, so it is taken and the slot stays blank.
    pub fn balloon_picture(
        &self,
        guid: u32,
        zoom: Option<u32>,
        slot_width: i32,
        slot_height: i32,
    ) -> Option<&Image> {
        let zooms = self.balloon_pictures.get(&guid)?.as_ref()?;
        fitted(zooms, zoom, slot_width, slot_height)
    }

    /// A dialog's picture of `guid`'s objects, for one that is not a person
    /// (0x436408..0x436533), once [`Thumbnails::read`] and
    /// [`Thumbnails::read_dialog_preview`] have read the type:
    ///
    /// - None when the type has no catalog item (definition +0x84 null).
    /// - Otherwise 120 by 120 ([`DIALOG_PICTURE`]), filled with
    ///   [`DIALOG_PICTURE_FILL`] (0x4364f2..0x436506), and the object drawn
    ///   by 0x4e52e4 through 0x4384c8 with no forced zoom and no mode, so
    ///   without its shadow: the nearest zoom leaving at least 3 pixels each
    ///   side, else the far one, centred with halves rounding toward zero
    ///   (as [`Thumbnails::balloon_picture`] fits), clipped to the square. A type
    ///   with no picture, or whose nearest zoom draws nothing (an empty
    ///   zoom fits, so it is taken), leaves the fill alone.
    ///
    /// The surface itself is 125 by 127 (0x4364b6); only its 120 by 120
    /// corner is shown.
    pub fn dialog_picture(&self, guid: u32) -> Option<Image> {
        self.item(guid)?;
        let side = DIALOG_PICTURE;
        let [r, g, b] = DIALOG_PICTURE_FILL;
        let mut rgba = [r, g, b, 255].repeat((side * side) as usize);
        let side = i64::from(side);
        let picture = self
            .dialog_previews
            .get(&guid)
            .and_then(Option::as_ref)
            .and_then(|zooms| fitted(zooms, None, side as i32, side as i32));
        if let Some(picture) = picture {
            let (w, h) = (i64::from(picture.width), i64::from(picture.height));
            let (left, top) = ((side - w) / 2, (side - h) / 2);
            for py in 0..h {
                for px in 0..w {
                    let (x, y) = (left + px, top + py);
                    if !(0..side).contains(&x) || !(0..side).contains(&y) {
                        continue;
                    }
                    let Some(src) = picture.pixel(px as u32, py as u32) else {
                        continue;
                    };
                    let at = ((y * side + x) * 4) as usize;
                    let a = u32::from(src[3]);
                    for c in 0..3 {
                        rgba[at + c] =
                            ((u32::from(src[c]) * a + u32::from(rgba[at + c]) * (255 - a) + 127)
                                / 255) as u8;
                    }
                }
            }
        }
        Some(Image {
            width: DIALOG_PICTURE,
            height: DIALOG_PICTURE,
            rgba,
        })
    }

    /// The 45 by 45 picture of `guid`'s objects (0x4ccaa0), or None when
    /// they have no catalog item (or it was not read), or the template is
    /// not loaded.
    pub fn icon(&self, art: &Art, guid: u32) -> Option<Image> {
        let item = self.item(guid)?;
        let mut icon = art.cell(TEMPLATE, 4, 0)?;
        if let Some(thumbnail) = &item.thumbnail {
            paste(&mut icon, thumbnail);
        }
        Some(icon)
    }
}

/// The picture of `zooms` 0x4384c8 fits into a `width` by `height` slot,
/// or None when the zoom it takes draws nothing:
/// - when `zoom` is `Some(z)`, zoom `z` (`0x4385cf..0x438659`). The fit
///   takes the caller's zoom unchecked into the camera (0x4b4509 stores
///   it at `+0x20`) and the draw looks for a view of exactly that zoom
///   (0x438973 → 0x407847), so a zoom outside `1..=3` finds none and
///   draws nothing. 1.91's only forced zoom is 2 (`0x6f3990`/`0x6f3994`,
///   `0x6f3910`/`0x6f3914`).
/// - otherwise the first of zooms `3`, `2`, `1` whose half-margins
///   `(left - right + side) / 2` (toward zero) are each at least `3`
///   pixels, falling back to zoom `1` (`0x438660..0x438702`). A zoom
///   that draws nothing ([`Rendered::Empty`]) keeps 0x43878f's empty
///   rect, whose `left - right` wraps to `-1`, so it fits a slot at
///   least 7 by 7 and is taken: the slot stays blank rather than falling
///   to a farther zoom. One past this port's budget
///   ([`Rendered::Oversized`]) never fits.
fn fitted(zooms: &[Rendered; 3], zoom: Option<u32>, width: i32, height: i32) -> Option<&Image> {
    let picture = |z: usize| match &zooms[z - 1] {
        Rendered::Picture(image) => Some(image),
        Rendered::Empty | Rendered::Oversized => None,
    };
    if let Some(z) = zoom {
        return usize::try_from(z)
            .ok()
            .filter(|z| (1..=3).contains(z))
            .and_then(picture);
    }
    let (width, height) = (i64::from(width), i64::from(height));
    for z in [3usize, 2, 1] {
        let size = match &zooms[z - 1] {
            Rendered::Picture(image) => Some((i64::from(image.width), i64::from(image.height))),
            Rendered::Empty => Some((1, 1)),
            Rendered::Oversized => None,
        };
        if let Some((w, h)) = size
            && (width - w) / 2 >= 3
            && (height - h) / 2 >= 3
        {
            return picture(z);
        }
    }
    picture(1)
}

/// Reads `guid`'s pictures into `cache` once, drawing the graphic
/// `graphic` picks from its definition; a file that cannot be read is an
/// error and caches none.
fn read_pictures(
    cache: &mut BTreeMap<u32, Option<[Rendered; 3]>>,
    (index, catalog, global): (&Index, &Catalog, Option<&Palette>),
    guid: u32,
    graphic: fn(&[u8]) -> i32,
) -> Result<()> {
    if cache.contains_key(&guid) {
        return Ok(());
    }
    match object_pictures(index, catalog, guid, graphic, global) {
        Ok(pictures) => {
            cache.insert(guid, pictures);
            Ok(())
        }
        Err(e) => {
            cache.insert(guid, None);
            Err(e)
        }
    }
}

/// Puts `thumbnail` over `icon` as 0x4ccaa0 blits it: its left half when
/// it is wider than the icon, centred, offsets rounding toward zero.
fn paste(icon: &mut Image, thumbnail: &Image) {
    let size = i64::from(SIZE);
    let width = i64::from(thumbnail.width);
    let width = if width > size { width / 2 } else { width };
    let height = i64::from(thumbnail.height);
    let left = (size - width) / 2;
    let top = (size - height) / 2;
    for y in 0..height {
        for x in 0..width {
            let (tx, ty) = (left + x, top + y);
            if !(0..i64::from(icon.width)).contains(&tx)
                || !(0..i64::from(icon.height)).contains(&ty)
            {
                continue;
            }
            let (Ok(sx), Ok(sy), Ok(tx), Ok(ty)) = (
                u32::try_from(x),
                u32::try_from(y),
                usize::try_from(tx),
                usize::try_from(ty),
            ) else {
                continue;
            };
            let Some(pixel) = thumbnail.pixel(sx, sy) else {
                continue;
            };
            let at = (ty * icon.width as usize + tx) * 4;
            if let Some(target) = icon.rgba.get_mut(at..at + 4) {
                target.copy_from_slice(&pixel);
            }
        }
    }
}

/// The catalog item `guid`'s objects show (see the module's notes), and
/// the error its thumbnail gave if it did not decode.
fn item(
    index: &Index,
    catalog: &Catalog,
    guid: u32,
    backgrounds: [[u8; 4]; 2],
    shadows: &mut FloorShadows,
    global: Option<&Palette>,
) -> Result<(Option<Item>, Option<Error>)> {
    let Some(object) = catalog.object(guid) else {
        return Ok((None, None));
    };
    let read = |resource: usize| -> Result<Option<Iff>> {
        let Some(resource) = index.resources.get(resource) else {
            return Ok(None);
        };
        let bytes = resource.read().map_err(Error::Content)?;
        Iff::parse(bytes).map(Some).map_err(Error::Format)
    };
    let Some(iff) = read(object.resource)? else {
        return Ok((None, None));
    };
    let Some(definition) = iff.get(b"OBJD", object.chunk).map(|c| iff.data(c)) else {
        return Ok((None, None));
    };
    let Some(lead) = lead(&iff, definition) else {
        return Ok((None, None));
    };
    if word(lead, KIND) == Some(PERSON) {
        return Ok((None, None));
    }
    let graphics = word(lead, MASTER).unwrap_or(0) != 0 || word(lead, GRAPHICS).unwrap_or(0) != 0;
    if !graphics {
        // The semi-global file is read only when the table is not in the
        // definition's own.
        let semi = match table(lead) {
            Some(id) if iff.get(b"TTAB", id).is_none() => {
                match catalog
                    .semi_globals
                    .get(&object.resource)
                    .copied()
                    .flatten()
                {
                    Some(resource) => read(resource)?,
                    None => None,
                }
            }
            _ => None,
        };
        if !interactions(&iff, semi.as_ref(), lead) {
            return Ok((None, None));
        }
    }
    let (mut thumbnail, problem) = thumbnail(&iff, lead, graphics);
    if thumbnail.is_none() && graphics {
        if casts_shadow(lead) {
            shadows.load(&index.root);
        }
        thumbnail = rendered(&iff, lead, backgrounds, shadows, global);
    }
    Ok((Some(Item { thumbnail }), problem))
}

/// The thumbnail kept for `definition`'s item (0x4cbdc3), and the error
/// its `BMP_` gave if it did not decode, which keeps none.
pub(super) fn thumbnail(
    iff: &Iff,
    definition: &[u8],
    graphics: bool,
) -> (Option<Image>, Option<Error>) {
    let id = word(definition, CATALOG_STRINGS).unwrap_or(0) as u16;
    match iff.get(b"BMP_", id).map(|c| bitmap::bmp(iff.data(c))) {
        Some(Ok(image)) => {
            let kept = !graphics || [image.width, image.height] == THUMBNAIL;
            (kept.then_some(image), None)
        }
        Some(Err(e)) => (None, Some(Error::Format(e))),
        None => (None, None),
    }
}

/// The ID of the interaction table `definition` names (0x45726a): its
/// word at byte 0x0e when that is above 0. Here `definition` is a lead,
/// so -1 (the lead's own) names none either.
fn table(definition: &[u8]) -> Option<u16> {
    word(definition, TABLE)
        .filter(|&id| id > 0)
        .map(|id| id as u16)
}

/// Whether `definition`'s interaction table has entries (0x4575a1): the
/// table it names, from its own file or else the semi-global one
/// (0x457cb0, 0x4569a3), whose count (its first word) is not 0.
pub(super) fn interactions(iff: &Iff, semi: Option<&Iff>, definition: &[u8]) -> bool {
    let Some(id) = table(definition) else {
        return false;
    };
    let chunk = iff
        .get(b"TTAB", id)
        .map(|c| iff.data(c))
        .or_else(|| semi.and_then(|semi| semi.get(b"TTAB", id).map(|c| semi.data(c))));
    chunk
        .and_then(|data| word(data, 0))
        .is_some_and(|count| count != 0)
}

/// The definition whose item `definition`'s objects show: itself, or for
/// a tile of a multi-tile object, its file's lead tile (0x43ae0a).
fn lead<'a>(iff: &'a Iff, definition: &'a [u8]) -> Option<&'a [u8]> {
    let master = word(definition, MASTER)?;
    if master == 0 {
        return Some(definition);
    }
    iff.all(b"OBJD")
        .map(|chunk| iff.data(chunk))
        .find(|d| word(d, MASTER) == Some(master) && word(d, SUB_INDEX) == Some(-1))
}

pub(super) fn word(definition: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_le_bytes(
        definition.get(at..at + 2)?.try_into().ok()?,
    ))
}
