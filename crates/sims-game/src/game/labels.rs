//! Who the Phonebook lists, wardrobe rows and outfit names, catalog names, Charm costumes, pet breeds, and whether two trips are the same.

use super::*;

/// Whether `record` may appear in `caller`'s Phonebook (see
/// [`Game::build_phonebook_snapshot`]).
pub(super) fn phonebook_eligible(
    record: &sims_sim::neighbors::Neighbor,
    caller: i16,
    caller_family: i16,
    families: &[sims_sim::neighbors::Family],
    row: &sims_sim::neighbors::Row,
) -> bool {
    let family = record
        .data
        .get(sims_sim::neighbors::FAMILY)
        .copied()
        .unwrap_or(0);
    let kind = record
        .data
        .get(sims_sim::neighbors::KIND)
        .copied()
        .unwrap_or(0);
    // `0x522ea1`: not the caller's family; below 2000 a family needs an
    // ID and a house (`[family + 0x110] >= 1`). Native reaches a neighbor
    // only as a member GUID of a family in the neighborhood's list.
    let family_ok = family != caller_family
        && families.iter().any(|f| {
            f.id == i32::from(family)
                && f.members.contains(&record.guid)
                && (family >= 2000 || (family != 0 && f.house >= 1))
        });
    // `0x522f17`: kind at most 1 and a relationship row with values
    // (`0x464f74` gives the first row's value count).
    record.id > 0 && record.id != caller && kind <= 1 && family_ok && !row.values.is_empty()
}

/// The suit category letter of `Dialog` kind 6 mode `0..=5`. `0x5097c9`
/// turns the mode into the view kind `0, 4, 2, 5, 0x11, 0x12` (any other
/// mode is kind 0), whose lists filter by the letters at `0x6c0fac`
/// (`0x408bf5` `B`, `0x4098f1` `F`, `0x409b08` `S`, `0x409d1f` `L`, then
/// `W` and `H`): everyday `b`, formal `f`, swimwear `s`, pajamas `l`,
/// winter `w`, and Superstar high fashion `h`.
pub(super) fn wardrobe_mode_category(mode: i16) -> u8 {
    match mode {
        1 => b'f',
        2 => b's',
        3 => b'l',
        4 => b'w',
        5 => b'h',
        _ => b'b',
    }
}

/// The person's body string row of `Dialog` kind 6 mode `0..=5`: the view
/// kind's resolver (`0x40d0a4`, `0x40d52f`, `0x40d847`, `0x40db5f`,
/// `0x40de77`, `0x40e18f`) reads 1-based slot `2, 0x1f, 0x20, 0x21, 0x22,
/// 0x23` through `0x472ec4`: everyday 1, formal 30, swim 31, pajamas 32,
/// winter 33, high fashion 34.
pub(super) fn wardrobe_mode_row(mode: i16) -> usize {
    match mode {
        1 => 30,
        2 => 31,
        3 => 32,
        4 => 33,
        5 => 34,
        _ => 1,
    }
}

/// The `(suit, texture)` an outfit row compares by (`0x5874ca`): the part
/// before any `;`, split at the first `,`, each kept to the 63 characters
/// of its 64-byte buffer and lowercased, since `0x472f92` compares both
/// with `0x46f874`, which ignores ASCII case.
pub(super) fn outfit_key(row: &str) -> (String, String) {
    let half = row.split(';').next().unwrap_or("");
    let (suit, texture) = half.split_once(',').unwrap_or((half, ""));
    let fit = |s: &str| -> String { s.chars().take(63).collect::<String>().to_ascii_lowercase() };
    (fit(suit), fit(texture))
}

/// A definition's `CATS` bytes and its `CTSS` table, both numbered by
/// definition word 41, read as the loader reads them:
///
/// - in the byte order the resource's flags give: without flag 0x10 it is
///   big-endian (`0x470351`);
/// - in a table of length-prefixed strings, bytes 0xa1 become `o` and
///   0xd5 become `'` (`0x470f45..0x470f5b`).
pub(super) fn catalog_strings(
    iff: &sims_formats::iff::Iff,
    table: u16,
) -> (Option<&[u8]>, Option<sims_formats::strings::StringTable>) {
    use sims_formats::strings::{Format, StringTable, decode};
    let cats = iff.get(b"CATS", table).map(|c| iff.data(c));
    let ctss = iff.get(b"CTSS", table).and_then(|c| {
        let mut table = StringTable::parse_chunk(iff.data(c), iff.resource_flags(c)).ok()?;
        if matches!(table.format, Format::Pascal | Format::MacResource) {
            for entry in &mut table.entries {
                let bytes: Vec<u8> = entry
                    .raw_text
                    .iter()
                    .map(|&b| match b {
                        0xa1 => b'o',
                        0xd5 => b'\'',
                        b => b,
                    })
                    .collect();
                entry.text = decode(&bytes, entry.language);
            }
        }
        Some(table)
    });
    (cats, ctss)
}

/// A definition's catalog name (`0x457d3b`, which fills it by
/// `0x4061e3`):
///
/// - with a `CATS` resource, its second string (`0x40631f..0x406352`);
/// - else `CTSS` slot 1 in the game's language, US English
///   (`0x470ca7(0, 0)`, `0x471411(1, -1)`). For a person whose name is
///   empty (`0x4062c1`), `0x47145f(1, 0)` probes language codes 1 to 20
///   in order (indices 0 to 19, each a code less one, `0x470e32`) and
///   takes slot 1 of the first that has one, even when its text is empty
///   (`0x471465..0x471479`);
/// - a name still empty becomes `*` and the definition's own name, its
///   `OBJD` label (`0x457db4..0x457de2`, `"*"` at `0x6c12fc`), so it is
///   never empty.
///
/// A language's slot 1 is the first entry of its last run in the table,
/// as the loader inserts each run in front (`program::loaded_order` in
/// `sims-vm`).
pub(super) fn definition_catalog_name(
    cats: Option<&[u8]>,
    ctss: Option<&sims_formats::strings::StringTable>,
    person: bool,
    label: &str,
) -> String {
    let slot_one = |language: u8| {
        let entries = &ctss?.entries;
        let mut first = None;
        let mut run = None;
        for entry in entries {
            if run != Some(entry.language) {
                run = Some(entry.language);
                if entry.language == language {
                    first = Some(entry.text.clone());
                }
            }
        }
        first
    };
    let name = match cats {
        Some(raw) => raw
            .split(|&b| b == 0)
            .nth(1)
            .map(|raw| sims_formats::strings::decode(raw, US_ENGLISH))
            .unwrap_or_default(),
        None => {
            let name = slot_one(US_ENGLISH).unwrap_or_default();
            if name.is_empty() && person {
                // The probe walks indices 0..=19, and the loader files a
                // string under its code less one (`0x470e32`), so codes 1
                // to 20 (Korean). The reader gives code 0 language 1.
                (1..=20).find_map(slot_one).unwrap_or_default()
            } else {
                name
            }
        }
    };
    if name.is_empty() {
        format!("*{label}")
    } else {
        name
    }
}

/// Every `(suit, "suit,BODY=texture")` of category `first` that a person
/// of the given sex, age and skin tone can wear, in native wardrobe order:
/// the filter of `ImportWardrobe::pick` (`0x409663`) — a 9-byte suit prefix
/// `<first>NNN<sex|u><age>xxx` and textures `<prefix><skin>…` — with the
/// category letter in place of `b`.
/// A wardrobe suit's body shape as the clothing dialog's arrows read it:
/// up to three characters after the first six (`0x40d1f0..0x40d1fc`,
/// `b004mafit_01` → `fit`). The port's suit names are those of its
/// wardrobe list ([`category_outfits`]).
pub(super) fn body_shape(suit: &str) -> &str {
    let bytes = suit.as_bytes();
    let start = bytes.len().min(6);
    let end = bytes.len().min(9);
    suit.get(start..end).unwrap_or("")
}

/// The Charm Transform's suit for `preset` (`0x5374d3`): children
/// alternate one costume with the skeleton (60), adults pick from an
/// eight-entry table by sex (jump tables `0x537595` and `0x5375b5`).
pub(super) fn charm_suit(preset: usize, female: bool, child: bool) -> i16 {
    const MALE: [i16; 8] = [48, 58, 44, 45, 39, 46, 47, 40];
    const FEMALE: [i16; 8] = [48, 43, 44, 49, 39, 50, 51, 52];
    match (child, preset.is_multiple_of(2)) {
        (true, true) if female => 54,
        (true, true) => 53,
        (true, false) => 60,
        (false, _) if female => FEMALE[preset % 8],
        (false, _) => MALE[preset % 8],
    }
}

/// A name for a Charm costume, from its body in the VM's suit table
/// (`sims_vm` `costume_spec`, `0x58a948..0x58d475`). Native shows no name;
/// the port shows it while the view cannot draw the costume.
pub(super) fn charm_costume_label(suit: i16) -> &'static str {
    match suit {
        39 => "Blue Genie",
        40 => "Minotaur",
        43 | 58 => "Vampire",
        44 => "Werewolf",
        45 => "Headless",
        46 => "Troll",
        47 => "Hunchback",
        48 => "Sorcerer",
        49 => "Witch",
        50 => "Ogress",
        51 => "Crone",
        52 => "Nymph",
        53 => "Goblin",
        54 => "Wizard Girl",
        60 => "Skeleton",
        _ => "Costume",
    }
}

pub(super) fn category_outfits(
    wardrobe: &sims_content::ImportWardrobe,
    first: u8,
    female: bool,
    child: bool,
    skin: &str,
) -> Vec<(String, String)> {
    let Some(skin_bytes) = sims_formats::far::encode_name(&skin.to_ascii_lowercase()) else {
        return Vec::new();
    };
    let sex = if female { b'f' } else { b'm' };
    let age = if child { b'c' } else { b'a' };
    let mut out = Vec::new();
    for suit in wardrobe.suits() {
        if suit.len() < 9
            || !suit[0].eq_ignore_ascii_case(&first)
            || !(suit[4].eq_ignore_ascii_case(&sex) || suit[4].eq_ignore_ascii_case(&b'u'))
            || !suit[5].eq_ignore_ascii_case(&age)
        {
            continue;
        }
        let mut prefix = suit[..9].to_ascii_lowercase();
        prefix.extend_from_slice(&skin_bytes);
        for tex in wardrobe.textures() {
            if tex.len() >= prefix.len() && tex[..prefix.len()].eq_ignore_ascii_case(&prefix) {
                let suit_str: String = sims_formats::strings::decode(suit, 1)
                    .to_ascii_lowercase()
                    .chars()
                    .take(63)
                    .collect();
                let tex_str = sims_formats::strings::decode(tex, 1);
                let desc: String = format!("BODY={tex_str}").chars().take(63).collect();
                out.push((suit_str.clone(), format!("{suit_str},{desc}")));
            }
        }
    }
    out
}

/// A readable outfit name from a wardrobe row: the texture's name after its
/// first `_` (`"b002fafitmed_mom02"` -> `"Mom02"`, `"h551mafitlgt_TuxedoBasic"`
/// -> `"Tuxedo Basic"`), falling back to the suit's.
pub(super) fn outfit_display_label(suit: &str, row: &str) -> String {
    let texture = row
        .split_once(',')
        .and_then(|(_, desc)| desc.split_once('='))
        .map(|(_, tex)| tex.trim())
        .unwrap_or("");
    let tail = |name: &str| name.split_once('_').map(|(_, t)| t.to_owned());
    let raw = tail(texture)
        .or_else(|| tail(suit))
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| suit.to_owned());
    humanize_identifier(&raw)
}

/// `"TuxedoBasic"` -> `"Tuxedo Basic"`, `"mom02"` -> `"Mom02"`,
/// `"red_dress"` -> `"Red Dress"`.
fn humanize_identifier(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 4);
    let mut prev: Option<char> = None;
    for c in raw.chars() {
        if c == '_' || c == '-' {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            prev = Some(' ');
            continue;
        }
        let boundary = prev.is_some_and(|p| p.is_ascii_lowercase() && c.is_ascii_uppercase());
        if boundary {
            out.push(' ');
        }
        let start = prev.is_none_or(|p| p == ' ');
        if start || boundary {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        prev = Some(c);
    }
    out.trim().to_owned()
}

/// A pet body row's breed (`"b000dog,BODY=B000dog_lab"` -> `"Labrador
/// Retriever"`), from the Unleashed texture names, title-casing any
/// unlisted one.
pub(super) fn pet_breed_label(row: &str) -> String {
    let texture = row
        .split_once(',')
        .and_then(|(_, desc)| desc.split_once('='))
        .map(|(_, tex)| tex.trim())
        .unwrap_or(row);
    let key = texture
        .split_once('_')
        .map_or(texture, |(_, t)| t)
        .to_ascii_lowercase();
    let known = match key.as_str() {
        "lab" => "Labrador Retriever",
        "aussie" => "Australian Shepherd",
        "dalmation" | "dalmatian" => "Dalmatian",
        "cairn" => "Cairn Terrier",
        "poodle" => "Poodle",
        "pinkpoodle" => "Pink Poodle",
        "jack" => "Jack Russell Terrier",
        "springer" => "Springer Spaniel",
        "setter" => "Irish Setter",
        "greyhound" => "Greyhound",
        "beagle" => "Beagle",
        "rott" => "Rottweiler",
        "bulldog" => "Bulldog",
        "scottish" => "Scottish Terrier",
        "shep" => "German Shepherd",
        "chihuahua" => "Chihuahua",
        "tabby" => "Tabby",
        "tabbybrown" => "Brown Tabby",
        "silver" => "Silver Tabby",
        "calico" => "Calico",
        "calicoblk" => "Black Calico",
        "calicored" => "Red Calico",
        "persian" => "Persian",
        "bluemanx" => "Blue Manx",
        "ragdoll" => "Ragdoll",
        "siamese" => "Siamese",
        "tortoise" => "Tortoiseshell",
        "bombay" => "Bombay",
        "spotted" => "Spotted",
        "sphinx" => "Sphynx",
        "albino" => "Albino",
        _ => return humanize_identifier(&key),
    };
    known.to_owned()
}

/// Whether two trip requests are the same trip: the same house, party and
/// caller. `saved` is left out, because a later Generic Sims Call 17 adds
/// to a pending request's `saved` without changing the trip.
pub(super) fn same_trip(a: &sims_sim::TripRequest, b: &sims_sim::TripRequest) -> bool {
    a.house == b.house
        && a.leader_guid == b.leader_guid
        && a.family == b.family
        && a.caller == b.caller
}
