//! The Buy Mode catalog: loading objects, filtering, sorting and reading
//! their usage restrictions.

use super::*;

/// All residential-buyable objects from an install, sorted by `(price, name)`
/// as `0x4cd149` / `0x4cd9a5` orders them.
#[derive(Debug, Clone, Default)]
pub struct BuyCatalog {
    items: Vec<BuyItem>,
    /// Maps each non-master part GUID of a multi-tile object to its master OBJD GUID.
    master_by_part: std::collections::BTreeMap<u32, u32>,
    /// Display names for non-catalog objects (e.g. `room_sort == 0`) read from CTSS/OBJD.
    fallback_names: std::collections::BTreeMap<u32, String>,
    pub(super) rating_labels: RatingLabels,
    pub(super) sell_labels: SellLabels,
    /// The category buttons' text (`UIText.iff` STR# 150, 200–207 and
    /// 210, 0x5057a2–0x5058cb), if loaded.
    category_labels: Option<BuyLabels>,
    /// Which subcategory buttons are enabled (`0x5050e4`'s matrices).
    availability: BuyAvailability,
}

/// OBJD byte offsets read by `0x4cb8e7..0x4cbaa8` and `0x457a36`; the words
/// the catalog builder reads are [`sims_content::BuyDefinition`]'s.
const OBJD_PRICE: usize = 0x24;
const OBJD_ROOM_SORT: usize = 0x4e;
const OBJD_FUNC_SORT: usize = 0x50;
const OBJD_BUILD_TYPE: usize = 0x8a;
const OBJD_RATING_BASE: usize = 0xa4;
const OBJD_RATING_SKILLS: usize = 0xb2;
const OBJD_FUNC_SUBSORT: usize = 0xbc;
const OBJD_DOWNTOWN_SORT: usize = 0xbe;
const OBJD_VACATION_SORT: usize = 0xc2;
const OBJD_COMMUNITY_SORT: usize = 0xc6;
const OBJD_STUDIO_SORT: usize = 0xce;
const OBJD_MAGIC_SORT: usize = 0xd0;

impl BuyCatalog {
    /// Builds the residential Buy Mode catalog from `index` and `catalog`
    /// (`0x4cd149`, `0x4cd9a5`).
    ///
    /// Which definitions the catalog lists, and their name and description,
    /// are [`Catalog::buy_entries`]'s (`0x4cd81a..0x4cd8ab`, `0x457d3b`),
    /// for the GUID's registered definition. Of those, it keeps the ones
    /// with any residential or commercial sort word (`0x4cb905..0x4cbaa8`).
    /// Every other definition but a person or a non-master tile keeps its
    /// catalog name for [`Self::display_for_object`].
    pub fn load(index: &Index, catalog: &Catalog) -> Self {
        let mut items = Vec::new();
        let mut fallback_names = BTreeMap::new();
        // A multi-tile object's master GUID by (file, master ID), and each
        // part's (GUID, file, master ID). Where one file has two masters
        // with an ID, the greater GUID wins, as when files were read GUID
        // by GUID.
        let mut master_guids: BTreeMap<(usize, u16), u32> = BTreeMap::new();
        let mut part_masters: Vec<(u32, usize, u16)> = Vec::new();
        // The GUIDs each definition is registered under (`by_guid`), in
        // ascending order. `Catalog::build` gives each definition at most
        // its own GUID, but every entry is honored, as reading the files
        // GUID by GUID did.
        let mut guids_of: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        for (&guid, &object) in &catalog.by_guid {
            guids_of.entry(object).or_default().push(guid);
        }
        // One pass over the object files: `buy_entries` decides the listing
        // and text, and shows each definition in its open file so the
        // catalog's own words are read from the same parse. It reports
        // unreadable files as diagnostics and leaves them out, as reading
        // them here would.
        // The availability matrices (`0x5050e4`), built from the native
        // list rather than this catalog's items: see below.
        let mut availability = BuyAvailability::default();
        let _ = catalog.buy_entries_visiting(index, US_ENGLISH, |visit| {
            // Registration appends every definition to the vector the
            // native list is built from (`0x43bd8b`; walked at
            // `0x4cd81d..0x4cd836`) and keeps one per GUID in its map
            // (`0x43bda9..0x43bdb1`), so a definition a later one replaced
            // under its GUID still marks the matrices. The list appends
            // (`0x4cd8a6`) whatever passes the eligibility tests
            // (`0x4cd840..0x4cd86b`), its text read or not: `buy_entries`
            // lists exactly those whose text it reads, and every
            // `BuyEligibility::Listed` one passes those tests.
            if visit.entry.is_some() || visit.definition.eligibility() == BuyEligibility::Listed {
                let data = visit.iff.data(visit.chunk);
                let word = |offset| read_i16(data, offset) as u16;
                availability.add(&SortWords {
                    room: word(OBJD_ROOM_SORT),
                    function: word(OBJD_FUNC_SORT),
                    subsort: word(OBJD_FUNC_SUBSORT),
                    zones: [
                        word(OBJD_DOWNTOWN_SORT),
                        word(OBJD_VACATION_SORT),
                        word(OBJD_COMMUNITY_SORT),
                        word(OBJD_STUDIO_SORT),
                        word(OBJD_MAGIC_SORT),
                    ],
                });
            }
            // Only a GUID's registered definition is listed here.
            let Some(guids) = guids_of.get(&visit.object) else {
                return;
            };
            let resource = catalog.objects[visit.object].resource;
            for &guid in guids {
                let iff = visit.iff;
                let chunk = visit.chunk;
                let definition = *visit.definition;
                let data = iff.data(chunk);
                if definition.master != 0 {
                    if definition.is_master() {
                        master_guids
                            .entry((resource, definition.master))
                            .and_modify(|g: &mut u32| *g = (*g).max(guid))
                            .or_insert(guid);
                    } else {
                        part_masters.push((guid, resource, definition.master));
                    }
                }
                // 0x4575b8, 0x4575d2: never a non-master tile or a person.
                if definition.eligibility() == BuyEligibility::Excluded {
                    continue;
                }
                // 0x4cb905..0x4cbaa8: keep the object whenever any residential
                // (`+0x4e` room or `+0x50` function) or expansion commercial
                // catalog sort word is nonzero.
                let room_sort = read_i16(data, OBJD_ROOM_SORT) as u16;
                let function_sort = read_i16(data, OBJD_FUNC_SORT) as u16;
                let downtown_sort = read_i16(data, OBJD_DOWNTOWN_SORT) as u16;
                let vacation_sort = read_i16(data, OBJD_VACATION_SORT) as u16;
                let community_sort = read_i16(data, OBJD_COMMUNITY_SORT) as u16;
                let studio_sort = read_i16(data, OBJD_STUDIO_SORT) as u16;
                let magic_sort = read_i16(data, OBJD_MAGIC_SORT) as u16;
                let any_sort = room_sort
                    | function_sort
                    | downtown_sort
                    | vacation_sort
                    | community_sort
                    | studio_sort
                    | magic_sort;
                let (raw_name, description) = match visit.entry {
                    Some(entry) if any_sort != 0 => (
                        entry.text.name.clone(),
                        decode_text(&entry.text.description),
                    ),
                    listing => {
                        let cats = iff.get(b"CATS", definition.strings).map(|c| iff.data(c));
                        let ctss = iff
                            .get(b"CTSS", definition.strings)
                            .map(|c| (iff.data(c), iff.resource_flags(c)));
                        match CatalogText::read(
                            cats,
                            ctss,
                            iff.label_bytes(chunk),
                            US_ENGLISH,
                            false,
                        ) {
                            Ok(text) => {
                                fallback_names.insert(guid, decode_text(&text.name));
                                continue;
                            }
                            // Unreadable text takes the native empty-name
                            // rule: `*` and the OBJD label.
                            Err(_) => {
                                let mut name = b"*".to_vec();
                                name.extend_from_slice(iff.label_bytes(chunk));
                                // `buy_entries` leaves out a definition whose
                                // catalog text it cannot read, so a damaged
                                // CATS or CTSS would hide a buyable object.
                                // List one that has a sort word and graphics,
                                // a master, or an interaction table, as the
                                // earlier rule did; damaged text never lists
                                // an object that would not be listed anyway.
                                let buyable = definition.eligibility() == BuyEligibility::Listed
                                    || definition.interactions > 0;
                                if listing.is_none() && any_sort != 0 && buyable {
                                    (name, String::new())
                                } else {
                                    fallback_names.insert(guid, decode_text(&name));
                                    continue;
                                }
                            }
                        }
                    }
                };
                let price = i32::from(read_i16(data, OBJD_PRICE));
                let function_subsort = read_i16(data, OBJD_FUNC_SUBSORT) as u16;
                let build_mode_type = read_i16(data, OBJD_BUILD_TYPE);
                let mut ratings = [0i16; 7];
                for (i, slot) in ratings.iter_mut().enumerate() {
                    *slot = read_i16(data, OBJD_RATING_BASE + i * 2);
                }
                let skill_flags = read_i16(data, OBJD_RATING_SKILLS) as u16;
                let (usage_restriction, group_activity) =
                    read_ttab_usage(iff, definition.interactions);
                items.push((
                    raw_name.clone(),
                    BuyItem {
                        guid,
                        price,
                        name: decode_text(&raw_name),
                        description,
                        room_sort,
                        function_sort,
                        function_subsort,
                        downtown_sort,
                        vacation_sort,
                        community_sort,
                        studio_sort,
                        magic_sort,
                        build_mode_type,
                        ratings,
                        skill_flags,
                        usage_restriction,
                        group_activity,
                    },
                ));
            }
        });
        let master_by_part = part_masters
            .into_iter()
            .filter_map(|(part, file, master)| Some((part, *master_guids.get(&(file, master))?)))
            .collect();

        // 0x4cd9a5 -> 0x430100 -> memcmp (0x6363e0): sort by price ascending,
        // then raw catalog name bytes (Windows-1252) ascending, then GUID.
        items.sort_by(|(raw_a, a), (raw_b, b)| {
            a.price
                .cmp(&b.price)
                .then_with(|| raw_a.cmp(raw_b))
                .then_with(|| a.guid.cmp(&b.guid))
        });

        let items: Vec<BuyItem> = items.into_iter().map(|(_, item)| item).collect();
        Self {
            availability,
            items,
            master_by_part,
            fallback_names,
            rating_labels: RatingLabels::default(),
            sell_labels: SellLabels::default(),
            category_labels: None,
        }
    }

    /// Attaches localized `UIText.iff STR# 160` rating labels to this catalog.
    pub fn with_rating_labels(mut self, rating_labels: RatingLabels) -> Self {
        self.rating_labels = rating_labels;
        self
    }

    /// Attaches the category buttons' text ([`BuyLabels`], `UIText.iff`
    /// STR# 150, 200–207 and 210) to this catalog. Without it the buttons
    /// have no label.
    pub fn with_category_labels(mut self, labels: BuyLabels) -> Self {
        self.category_labels = Some(labels);
        self
    }

    /// The text 0x506765 gives category button `column` (STR# 150 column,
    /// or subcategory slot inside a category) for `state`'s zone, sort and
    /// open category, or an empty string without [`BuyLabels`].
    pub fn category_label(&self, state: &BuyState, column: usize) -> String {
        let Some(labels) = &self.category_labels else {
            return String::new();
        };
        let catalog = state.zone.catalog(state.sort);
        // +0x46c is nonzero inside a category; the function row is the open
        // category (by function).
        let (subcatalog, row) = match state.category {
            Some(category) => (1, category),
            None => (0, 0),
        };
        decode_text(labels.label(catalog, subcatalog, row, column))
    }

    /// Attaches localized `UIText.iff STR# 136` sell prompt labels to this catalog.
    pub fn with_sell_labels(mut self, sell_labels: SellLabels) -> Self {
        self.sell_labels = sell_labels;
        self
    }

    /// Constructs a catalog from explicit items (for unit tests).
    pub fn from_items(mut items: Vec<BuyItem>) -> Self {
        items.sort_by(|a, b| {
            a.price
                .cmp(&b.price)
                .then_with(|| cp1252_bytes(&a.name).cmp(&cp1252_bytes(&b.name)))
                .then_with(|| a.guid.cmp(&b.guid))
        });
        Self {
            availability: BuyAvailability::build(&items),
            items,
            master_by_part: std::collections::BTreeMap::new(),
            fallback_names: std::collections::BTreeMap::new(),
            rating_labels: RatingLabels::default(),
            sell_labels: SellLabels::default(),
            category_labels: None,
        }
    }

    /// Looks up an item by its catalog master GUID.
    pub fn get(&self, guid: u32) -> Option<&BuyItem> {
        self.items.iter().find(|item| item.guid == guid)
    }

    /// Resolves any multi-tile part GUID to its master OBJD GUID, returning
    /// `guid` unchanged for single-tile or master GUIDs.
    pub fn master_guid(&self, guid: u32) -> u32 {
        self.master_by_part.get(&guid).copied().unwrap_or(guid)
    }

    /// Looks up the catalog master [`BuyItem`] for either a master GUID or any
    /// non-master part GUID of a multi-tile object.
    pub fn get_for_object(&self, guid: u32) -> Option<&BuyItem> {
        self.get(self.master_guid(guid))
    }

    /// Resolves the master GUID and display name of any object GUID (buyable
    /// catalog items and non-catalog objects alike).
    pub fn display_for_object(&self, guid: u32) -> (u32, String) {
        let master = self.master_guid(guid);
        if let Some(item) = self.get(master) {
            return (item.guid, item.name.clone());
        }
        let name = self
            .fallback_names
            .get(&master)
            .or_else(|| self.fallback_names.get(&guid))
            .cloned()
            .unwrap_or_default();
        (master, name)
    }

    /// The subcategory availability matrices (`0x5050e4`).
    pub fn availability(&self) -> &BuyAvailability {
        &self.availability
    }

    /// Whether `0x506765` enables subcategory button `sub` for `state`'s
    /// zone, sort and open category ([`BuyAvailability::subcategory_enabled`]).
    /// A commercial category's matrix row is its button's column
    /// ([`COMMERCIAL_BITS`]' bit: 0 to 3, or 7 for the fifth). Outside a
    /// category there are no subcategory buttons, and this is `true`.
    pub fn subcategory_enabled(&self, state: &BuyState, sub: usize) -> bool {
        let Some(category) = state.category else {
            return true;
        };
        let row = match state.zone {
            BuyZone::Residential => category,
            _ => match COMMERCIAL_BITS.get(category) {
                Some(bit) => bit.trailing_zeros() as usize,
                None => return false,
            },
        };
        self.availability
            .subcategory_enabled(state.zone.catalog(state.sort), row, sub)
    }

    /// Every buyable item across residential and commercial catalogs in sort order.
    pub fn all(&self) -> &[BuyItem] {
        &self.items
    }

    /// All catalog items available in `zone` (i.e. with a nonzero sort word
    /// for that zone), preserving `(price, raw_name, guid)` catalog sort order.
    pub fn items_for_zone(&self, zone: BuyZone) -> Vec<&BuyItem> {
        self.items
            .iter()
            .filter(|item| item.sort_word(zone) != 0)
            .collect()
    }

    /// Items matching the current `(zone, sort, category, subcategory)`
    /// selection (`0x507288`, `0x4cb8e7..0x4cbaa8`).
    pub fn filtered(&self, state: &BuyState) -> Vec<&BuyItem> {
        let Some(cat) = state.category else {
            return Vec::new();
        };
        if cat >= state.zone.category_count() || state.subcategory >= 8 {
            return Vec::new();
        }
        match state.zone {
            BuyZone::Residential => match state.sort {
                // The fill loop (`0x5077bb..0x5079b2`) first requires a
                // nonzero room word (`0x4cb905` at `0x5078a3`), then the
                // function bit and subsort (`0x4cb93b`).
                BuySort::ByFunction => {
                    let cat_bit = FUNCTION_BITS[cat];
                    let sub_mask = FUNCTION_SUB_MASKS[state.subcategory];
                    self.items
                        .iter()
                        .filter(|item| {
                            item.room_sort != 0
                                && (item.function_sort & cat_bit) != 0
                                && ((item.function_subsort & sub_mask) != 0
                                    || (sub_mask == 0xff && item.function_subsort == 0))
                        })
                        .collect()
                }
                BuySort::ByRoom => {
                    let room_bit = ROOM_BITS[cat];
                    let func_bit = FUNCTION_BITS[state.subcategory];
                    self.items
                        .iter()
                        .filter(|item| {
                            (item.room_sort & room_bit) != 0 && (item.function_sort & func_bit) != 0
                        })
                        .collect()
                }
            },
            // Every commercial zone: zone word & category bit (`0x4cb9cd`),
            // then function word & subcategory bit (`0x4cb91d` at
            // `0x5078f4`). Subcategory 7 has no "function word == 0"
            // fallback; that belongs to the residential subsort (`0x4cb93b`).
            zone => {
                let cat_bit = COMMERCIAL_BITS[cat];
                let func_bit = FUNCTION_BITS[state.subcategory];
                self.items
                    .iter()
                    .filter(|item| {
                        (item.sort_word(zone) & cat_bit) != 0
                            && (item.function_sort & func_bit) != 0
                    })
                    .collect()
            }
        }
    }
}

/// Parses an object's `TTAB` chunk to determine its user restriction
/// (`0x45775c..0x457978`: adults/kids/dogs/cats/pets only) and group-activity
/// flag (`0x4579da`) for `GameData/UIText.iff STR# 160[14..=19]`.
pub(super) fn read_ttab_usage(iff: &Iff, ttab_id: i16) -> (Option<UsageRestriction>, bool) {
    let Ok(id) = u16::try_from(ttab_id) else {
        return (None, false);
    };
    let Some(chunk) = iff.get(b"TTAB", id) else {
        return (None, false);
    };
    let Ok(table) = InteractionTable::parse(iff.data(chunk)) else {
        return (None, false);
    };
    let mut non_debug = 0usize;
    let mut adults_only = true;
    let mut kids_only = true;
    let mut dogs_only = true;
    let mut cats_only = true;
    let mut pets_only = true;
    let mut group_activity = false;
    for action in &table.interactions {
        let f = action.flags;
        // Bit 7 (0x80): debug interaction, skipped by `0x45775c..0x457a25`.
        if (f & (1 << 7)) != 0 {
            continue;
        }
        non_debug += 1;
        let no_kids = (f & (1 << 4)) != 0;
        let no_adults = (f & (1 << 6)) != 0;
        let dogs = (f & (1 << 9)) != 0;
        let cats = (f & (1 << 10)) != 0;
        if !no_kids || dogs || cats {
            adults_only = false;
        }
        if !no_adults || dogs || cats {
            kids_only = false;
        }
        if !no_adults || !no_kids || cats {
            dogs_only = false;
        }
        if !no_adults || !no_kids || dogs {
            cats_only = false;
        }
        if !no_adults || !no_kids {
            pets_only = false;
        }
        // 0x4579da -> 0x41f12c: `joining_index` references a target interaction
        // by its TTAB menu `string_index`, not its dense vector position.
        if action.joining_index >= 0
            && table
                .interactions
                .iter()
                .any(|other| other.string_index == action.joining_index as u32)
        {
            group_activity = true;
        }
    }
    if non_debug == 0 {
        return (None, false);
    }
    // Check `adults_only`, `kids_only`, then distinguish both-species `pets_only`
    // (`!(dogs_only ^ cats_only)`) from species-specific `dogs_only` / `cats_only`
    // so all three Unleashed pet restriction labels (`STR# 160[17..=19]`) remain reachable.
    let restriction = if adults_only {
        Some(UsageRestriction::AdultsOnly)
    } else if kids_only {
        Some(UsageRestriction::KidsOnly)
    } else if pets_only && !(dogs_only ^ cats_only) {
        Some(UsageRestriction::PetsOnly)
    } else if dogs_only {
        Some(UsageRestriction::DogsOnly)
    } else if cats_only {
        Some(UsageRestriction::CatsOnly)
    } else {
        None
    };
    (restriction, group_activity)
}

fn read_i16(data: &[u8], offset: usize) -> i16 {
    if offset + 2 > data.len() {
        return 0;
    }
    i16::from_le_bytes([data[offset], data[offset + 1]])
}

/// Catalog text, in the game's code page, as a string.
fn decode_text(bytes: &[u8]) -> String {
    sims_formats::strings::decode(bytes, US_ENGLISH)
}

/// Encodes a Unicode string to Windows-1252 bytes for `BuyCatalog::from_items`
/// so synthetic tests match native `0x430100` `memcmp` ordering on extended
/// characters such as `™` (`0x99`) vs `©` (`0xA9`).
fn cp1252_bytes(text: &str) -> Vec<u8> {
    const HIGH: [(char, u8); 27] = [
        ('\u{20AC}', 0x80),
        ('\u{201A}', 0x82),
        ('\u{0192}', 0x83),
        ('\u{201E}', 0x84),
        ('\u{2026}', 0x85),
        ('\u{2020}', 0x86),
        ('\u{2021}', 0x87),
        ('\u{02C6}', 0x88),
        ('\u{2030}', 0x89),
        ('\u{0160}', 0x8A),
        ('\u{2039}', 0x8B),
        ('\u{0152}', 0x8C),
        ('\u{017D}', 0x8E),
        ('\u{2018}', 0x91),
        ('\u{2019}', 0x92),
        ('\u{201C}', 0x93),
        ('\u{201D}', 0x94),
        ('\u{2022}', 0x95),
        ('\u{2013}', 0x96),
        ('\u{2014}', 0x97),
        ('\u{02DC}', 0x98),
        ('\u{2122}', 0x99),
        ('\u{0161}', 0x9A),
        ('\u{203A}', 0x9B),
        ('\u{0153}', 0x9C),
        ('\u{017E}', 0x9E),
        ('\u{0178}', 0x9F),
    ];
    let mut out = Vec::with_capacity(text.len());
    for ch in text.chars() {
        let code = ch as u32;
        if code <= 0x7F || (0xA0..=0xFF).contains(&code) {
            out.push(code as u8);
        } else if let Some(&(_, byte)) = HIGH.iter().find(|&&(c, _)| c == ch) {
            out.push(byte);
        } else {
            let mut buf = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        }
    }
    out
}
