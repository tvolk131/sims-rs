//! Careers and their strings: character files, icons, sprites, fame and grade strings, and which language's strings are read.

use super::*;

/// A career as the original holds it (a record of 0x74 bytes in the list
/// at 0x6de848).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Career {
    /// The CARR chunk's ID, sign-extended (0x403eff).
    pub id: i32,
    /// Its levels, as the chunk holds them (0x4035e7; records of 0x3c0
    /// bytes, the 21 numbers first, then the strings from +0x54).
    pub levels: Vec<Level>,
    /// The `Work` set's string table of the career's ID, which the career
    /// loader reads its name, offers, level lists and descriptions from
    /// (0x403fe5, 0x404057 to 0x404322).
    pub strings: LoadedStrings,
    /// The table of the ID plus 1000 (0x40404a), which the loader reads
    /// the level titles from when it loads (0x40427a to 0x40430f).
    pub titles: LoadedStrings,
}

/// A string table as the loader reads it (0x47028b), for the career and
/// fame tables the dialog formatter's passes read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LoadedStrings {
    /// Not known: the file is not read as ported (another component of
    /// its resource set, or a table read in a way not ported,
    /// [`unported_strings`]), or a fixture that did not say. A pass that
    /// needs it fails loudly.
    #[default]
    Unknown,
    /// The file has no such table, so the load fails (0x47028b returns
    /// non-zero) and the table stays empty.
    Missing,
    /// The table's US English entries, in the loader's order
    /// ([`loaded_order`]).
    Loaded(Vec<String>),
}

/// The career list and the tables beside it the dialog formatter reads
/// (0x44bf1a): `$Grade`'s (`work.iff` STR# 4097, loaded into 0x6de7d8 at
/// 0x403f43 and read by 0x4034ce) and `$FameTitleLocal`'s (the fame
/// table's titles, 0x404e74 and 0x405241). It derefs to the list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Careers {
    /// The careers, in the original's order ([`Program::careers`]).
    pub list: Vec<Career>,
    /// STR# 4097 of the `Work` set: the grade names.
    pub grades: LoadedStrings,
    /// STR# 1 of [`FAME_FILE`], all of it: the fame object's titles are
    /// its entries 1 to 11 (0x4050b1 to 0x405159).
    pub fame: LoadedStrings,
    /// Whether the list is not known to be the one the original's loader
    /// holds: the `Work` resource set is not `work.iff` alone
    /// ([`sole_work_file`]), so a career it holds may be missing from the
    /// list, or one it lacks found. The career tokens then fail loudly.
    pub list_unknown: bool,
}

impl From<Vec<Career>> for Careers {
    fn from(list: Vec<Career>) -> Self {
        Self {
            list,
            ..Self::default()
        }
    }
}

impl std::ops::Deref for Careers {
    type Target = Vec<Career>;
    fn deref(&self) -> &Vec<Career> {
        &self.list
    }
}

impl std::ops::DerefMut for Careers {
    fn deref_mut(&mut self) -> &mut Vec<Career> {
        &mut self.list
    }
}

/// The fame table's file (0x6c0e84, opened in the game data directory by
/// 0x4fff1b through 0x415336 entry 0): its STR# 1 holds the fame titles.
pub const FAME_FILE: &str = "GameData/fame.iff";

/// The ID of the grade names' table in the `Work` set (0x403f43).
const GRADE_STRINGS: u16 = 0x1001;

/// The careers of `work.iff`, or None when the table cannot be had from
/// it. See [`Program::careers`].
/// The numbers of the `User%05d.iff` files directly in `characters`, the
/// neighborhood's `Characters` folder as the index lists it
/// ([`sims_content::Index::add_characters`]), matching the name without
/// regard to ASCII case, as the file system does. These are the files
/// Make New Character's copy finds there (0x4722b8 returning -0x2b).
pub fn character_files(index: &sims_content::Index, characters: &Path) -> BTreeSet<i32> {
    let Some(mount) = index
        .mounts
        .iter()
        .position(|m| m.path == sims_content::Index::CHARACTERS)
    else {
        return BTreeSet::new();
    };
    index
        .resources
        .iter()
        .filter(|r| r.mount == mount && r.member.is_none())
        .filter(|r| r.path.parent() == Some(characters))
        .filter_map(|r| {
            let name = r.name();
            let name = name.to_ascii_lowercase();
            let digits = name.strip_prefix("user")?.strip_suffix(".iff")?;
            let plain = digits.len() == 5 && digits.bytes().all(|b| b.is_ascii_digit());
            plain.then(|| digits.parse().ok()).flatten()
        })
        .collect()
}

/// The file the headlines' sprite cache reads: the game data directory
/// (0x415336 entry 0) and "sprites" (entry 1), joined at 0x4ee8fe.
pub const ICON_FILE: &str = "GameData/Sprites.iff";

/// Reads the frame count the headlines' sprite cache gives each sprite of
/// [`ICON_FILE`] (0x4c8deb), by sprite ID. None when the install has no
/// such file.
pub fn icon_frames(install: &sims_content::Install) -> Result<Option<BTreeMap<u16, i32>>> {
    let path = match install.file(ICON_FILE) {
        Ok(path) => path,
        Err(sims_content::Error::Missing { .. }) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let bytes = std::fs::read(&path).map_err(|source| sims_content::Error::Io {
        path: path.clone(),
        source,
    })?;
    let location = path.display().to_string();
    let iff = Iff::parse(bytes).map_err(|e| sims_content::Error::format(&location, e))?;
    sprite_frames(&iff).map(Some)
}

/// The frame count the sprite cache (0x4c8e0d) gives each sprite of
/// `iff`, by sprite ID, as 0x4c8deb hands it on: 0 unless the header's
/// version (sprite +0x20) is at least 500.
///
/// The cache looks up the resources by ID ([`Iff::get`]: live chunks of
/// the default variant, through the resource map when there is one), an
/// SPR# of the ID first and an SPR2 only when there is none. For an SPR#
/// the sprite (0x4c154e) takes the version and the count from the
/// header's first two words, then halves the count for versions 501 and
/// 503 and divides it by five for 506 (0x4c1604 to 0x4c1631). An SPR2's
/// are its first two words as they stand (0x4c1757).
///
/// The resource layer hands an SPR# to a callback that swaps the header's
/// bytes (0x4c8f63) unless the resource's conversion flag, 0x10, is set
/// (0x41d3a7 tests bit 4 of the entry's word at +4): the header is
/// big-endian without the flag and little-endian with it. With a resource
/// map that word is the map entry's flags (read at 0x41b7fa..0x41b805), so
/// the flags are [`Iff::resource_flags`], the map's when there is one and
/// the chunk header's otherwise (copied at 0x41c597..0x41c59b). Verified
/// against the disassembly. The install's `Sprites.iff` has a map;
/// its SPR# entries and chunk headers all have flags 0, and every sprite
/// is version 502 written big-endian.
pub fn sprite_frames(iff: &Iff) -> Result<BTreeMap<u16, i32>> {
    let header = |data: &[u8]| -> Option<[[u8; 4]; 2]> {
        Some([
            *data.first_chunk::<4>()?,
            *data.get(4..8)?.first_chunk::<4>()?,
        ])
    };
    let resources = |tag: &'static [u8; 4]| {
        let ids: std::collections::BTreeSet<u16> = iff.all(tag).map(|c| c.id).collect();
        ids.into_iter().filter_map(move |id| iff.get(tag, id))
    };
    let mut frames = BTreeMap::new();
    for chunk in resources(b"SPR#") {
        let [version, count] = header(iff.data(chunk))
            .ok_or_else(|| Error::Unsupported(format!("SPR# #{} has no header", chunk.id)))?;
        let (version, count) = if iff.resource_flags(chunk) & 0x10 != 0 {
            (i32::from_le_bytes(version), i32::from_le_bytes(count))
        } else {
            (i32::from_be_bytes(version), i32::from_be_bytes(count))
        };
        let count = match version {
            0x1f5 | 0x1f7 => count / 2,
            0x1fa => count / 5,
            _ => count,
        };
        frames.insert(chunk.id, if version >= 500 { count } else { 0 });
    }
    for chunk in resources(b"SPR2") {
        if frames.contains_key(&chunk.id) {
            continue;
        }
        let [version, count] = header(iff.data(chunk))
            .ok_or_else(|| Error::Unsupported(format!("SPR2 #{} has no header", chunk.id)))?;
        let (version, count) = (i32::from_le_bytes(version), i32::from_le_bytes(count));
        frames.insert(chunk.id, if version >= 500 { count } else { 0 });
    }
    Ok(frames)
}

/// The master of a tile's group in its file (0x43ae0a): the first
/// definition, in the file's order, of the same group (word 10) whose word
/// 11 is -1 (0x43adf7).
pub(super) fn group_master<'a>(
    library: &'a Library,
    words: &[i16; DEFINITION_WORDS],
) -> Option<&'a [i16; DEFINITION_WORDS]> {
    library
        .definition_order
        .iter()
        .filter_map(|id| library.definitions.get(id))
        .find(|parent| parent[10] == words[10] && parent[11] == -1)
}

pub(super) fn careers_with_pool(index: &Index, pool: &ArchivePool) -> Result<Option<Careers>> {
    if index.named("Careers.txt").next().is_some() {
        return Ok(None);
    }
    let Some((_, file)) = index.named("work.iff").next() else {
        return Ok(None);
    };
    let location = file.location(&index.root);
    let iff =
        Iff::parse(file.read_with(pool)?).map_err(|e| sims_content::Error::format(&location, e))?;
    let chunks = iff
        .resource_order(b"CARR")
        .map_err(|e| sims_content::Error::format(&location, e))?;
    // The string tables come from the `Work` resource set, read as ported
    // only when it is this file alone ([`sole_work_file`]).
    let sole = sole_work_file(index, pool)?.map(|_| &iff);
    let list = chunks
        .iter()
        .map(|chunk| {
            let levels = sims_formats::career::Career::parse(iff.data(chunk))
                .map_err(|e| {
                    sims_content::Error::format(&format!("{location} CARR #{}", chunk.id), e)
                })?
                .levels;
            // The loader names the tables by the record's ID cut to a
            // word (0x403fda, 0x40403e).
            let id = chunk.id;
            Ok(Career {
                id: i32::from(id as i16),
                levels,
                strings: loaded_strings(sole, id),
                titles: loaded_strings(sole, id.wrapping_add(1000)),
            })
        })
        .collect::<Result<_>>()?;
    Ok(Some(Careers {
        list,
        grades: loaded_strings(sole, GRADE_STRINGS),
        fame: fame_strings(&index.root),
        list_unknown: sole.is_none(),
    }))
}

/// String table `id` of `iff` as the loader reads it (0x47028b, 0x46feac
/// with argument 3 zero), or [`LoadedStrings::Unknown`] when `iff` is
/// None or the table is read in a way not ported: a resource map that does
/// not match the chunks, a layout [`unported_strings`] names, a table that
/// does not parse or is read again for English ([`english_fallback`]), or
/// no STR# but a CST, which the loader falls back to (0x4702c7).
fn loaded_strings(iff: Option<&Iff>, id: u16) -> LoadedStrings {
    let Some(iff) = iff else {
        return LoadedStrings::Unknown;
    };
    if iff.map_error().is_some() {
        return LoadedStrings::Unknown;
    }
    let Some(chunk) = iff.get(b"STR#", id) else {
        return if iff.get(b"\0CST", id).is_some() {
            LoadedStrings::Unknown
        } else {
            LoadedStrings::Missing
        };
    };
    let data = iff.data(chunk);
    if unported_strings(iff.resource_flags(chunk), data).is_some() {
        return LoadedStrings::Unknown;
    }
    match sims_formats::strings::StringTable::parse(data) {
        Ok(table) if !english_fallback(&table.entries) => {
            LoadedStrings::Loaded(loaded_order(&table.entries))
        }
        _ => LoadedStrings::Unknown,
    }
}

/// STR# 1 of the install's [`FAME_FILE`] at `root`, as the fame table's
/// loader reads it (0x4fff1b: one file opened by its path, 0x46f61d, not
/// a resource set). [`LoadedStrings::Missing`] when there is no such
/// file; one that cannot be read or parsed is [`LoadedStrings::Unknown`],
/// as nothing else of the link depends on it.
pub fn fame_strings(root: &Path) -> LoadedStrings {
    let Some(path) = find(root, FAME_FILE) else {
        return LoadedStrings::Missing;
    };
    if !path.is_file() {
        return LoadedStrings::Unknown;
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return LoadedStrings::Unknown;
    };
    match Iff::parse(bytes) {
        Ok(iff) => loaded_strings(Some(&iff), 1),
        Err(_) => LoadedStrings::Unknown,
    }
}

/// Why the string loader (0x46feac, called with argument 3 zero) reads a
/// STR# resource with flags `flags` ([`Iff::resource_flags`]: the resource map's
/// when it has one) and bytes `data` in a way not ported, or None when it reads it as [`loaded_order`] does: a table of
/// format -1, -2 or -3 (0x46ff37, 0x46ff7f, 0x46ffcc) with a count read
/// as a signed word (`jle` at 0x46ff50, 0x46ff92) up to 0x7fff, whose
/// header the resource reader leaves as it is. It byte-swaps the header of
/// a resource without flag 0x10 (0x41d3a7 to 0x41d3d4, through 0x470351;
/// with a map the flags are the map entry's, read at 0x41b7fa..0x41b805
/// into the word 0x41d3a7 tests, and without one the chunk header's,
/// copied at 0x41c597..0x41c59b; verified against the disassembly. Every
/// STR# 301 of the recorded install has the flag), and reads any other
/// format with its leading word as the count and bytes 0xa1 and 0xd5
/// rewritten
/// (0x4700d7 to 0x47014c), so a version-0 table has no entries.
pub fn unported_strings(flags: u16, data: &[u8]) -> Option<&'static str> {
    if flags & 0x10 == 0 {
        return Some("is a chunk without flag 0x10, whose header the loader byte-swaps (0x41d3a7)");
    }
    let word = |at: usize| {
        data.get(at..at + 2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
    };
    match word(0) {
        Some(-3..=-1) => {}
        _ => {
            return Some(
                "has a format other than -1, -2 and -3, which the loader reads with its leading \
                 word as the count (0x4700d7 to 0x47014c)",
            );
        }
    }
    match word(2) {
        Some(count) if count >= 0 => None,
        Some(_) => Some("has a count above 0x7fff, which the loader reads as none (0x46ff50)"),
        None => Some("has no count, and the loader reads one past its end (0x46ff42)"),
    }
}

/// Whether the string loader (0x46feac) reads a table with entries
/// `entries` again for English, a way not ported: it has entries, and none
/// is in the wanted language, US English (language 1, which the reader
/// also gives an entry of language 0). With its fallback on, as for the
/// dialog's default labels (0x435fee) and the careers' strings (0x403f37),
/// the loader then scans the table again (0x47006b to 0x4700d0) in a way
/// that can read a string's bytes as a language byte.
pub(super) fn english_fallback(entries: &[sims_formats::strings::TextEntry]) -> bool {
    !entries.is_empty() && entries.iter().all(|entry| entry.language != 1)
}

/// The first-language entries of a string table, in the order the
/// original's loader (0x46feac, for a table of entries with a language,
/// 0x46ffcc to 0x470069) puts them in: it counts the entries of each run of
/// one language from 1 (the count starts again where the language
/// changes, 0x470002 to 0x47000b), and inserts each entry of the wanted
/// language at its place in its run (0x470482, which clamps the place to
/// the entries so far plus one and moves the rest along). A later run
/// therefore goes in front of the earlier ones. An entry with language 0
/// counts as the wanted language (0x46fffc), as the reader gives it 1
/// ([`sims_formats::strings::StringTable`]). The wanted language is US
/// English (see [`LibraryData::strings`]); its fallback to the English entries
/// when it has none (0x47006b to 0x4700d0) adds nothing for it.
pub fn loaded_order(entries: &[sims_formats::strings::TextEntry]) -> Vec<String> {
    let mut loaded: Vec<String> = Vec::new();
    let mut run = None;
    let mut place = 0;
    for entry in entries {
        if run != Some(entry.language) {
            run = Some(entry.language);
            place = 0;
        }
        if entry.language == 1 {
            loaded.insert(place.min(loaded.len()), entry.text.clone());
            place += 1;
        }
    }
    loaded
}

/// Whether no text the career passes may write holds a career token past
/// its first character ([`Program::career_texts_end`]). The careers'
/// strings come from the `Work` resource set of `ExpansionShared`
/// (0x403da2 to 0x403dd9, the directory found at 0x415336), which the
/// composite opener makes of every component it finds: `.iff`, `.fam`,
/// `.wll`, `.flr`, loose or in an archive there, and `.dir`, a filesystem
/// directory, which the directory reader (selected at 0x46f50f and
/// 0x46b5d9) lists with a `*.*` wildcard (0x5c3099 to 0x5c3102)
/// (0x46f50f to 0x46f542, opened at 0x46b627 to 0x46b699, searched at
/// 0x406a29). Only one component is ported, so this is false unless that
/// directory holds exactly one entry or archive member named `work` with
/// any extension ([`resource_set`]), `work.iff`, and it is the index's
/// only `work.iff`, which [`careers_with_pool`] reads. (A `.dir` that is a file or
/// an archive member, which the original does not open as one, makes it
/// false too: a check stricter than need be, not a port.) So do
/// a `Careers.txt` (0x403e31). Every string table of it (STR#, and CST,
/// which the loader falls back to, 0x4702c7) must hold no `$` byte at all,
/// deleted chunks included: the loader's ways not ported
/// ([`unported_strings`]) may read a string's bytes as entries. Every
/// career's name and level strings must hold no career token
/// ([`crate::primitives::dialog::may_hold_career_token`]): its suit names
/// hold `$`. A career that does not parse makes it false here, though
/// [`careers_with_pool`] fails the link first.
pub(super) fn career_texts_end_with_pool(index: &Index, pool: &ArchivePool) -> Result<bool> {
    let Some(iff) = sole_work_file(index, pool)? else {
        return Ok(false);
    };
    if !strings_read_as_ported(&iff, None) {
        return Ok(false);
    }
    let token = crate::primitives::dialog::may_hold_career_token;
    for chunk in &iff.chunks {
        let data = iff.data(chunk);
        match &chunk.tag {
            b"STR#" | b"\0CST" => {
                if data.contains(&b'$') {
                    return Ok(false);
                }
            }
            b"CARR" => {
                let Ok(career) = sims_formats::career::Career::parse(data) else {
                    return Ok(false);
                };
                if token(&career.name)
                    || career
                        .levels
                        .iter()
                        .any(|level| level.strings.iter().any(|text| token(text)))
                {
                    return Ok(false);
                }
            }
            _ => {}
        }
    }
    Ok(true)
}

/// `work.iff`, parsed, when it is the whole of the `Work` resource set the
/// career loader opens, the one component ported (see
/// [`career_texts_end_with_pool`]). None when it is not, or when there is
/// a `Careers.txt` (0x403e31).
fn sole_work_file(index: &Index, pool: &ArchivePool) -> Result<Option<Iff>> {
    if index.named("Careers.txt").next().is_some() {
        return Ok(None);
    }
    let Some(directory) = find(&index.root, "ExpansionShared") else {
        return Ok(None);
    };
    match resource_set(&directory, "work")? {
        Some(set) if set.len() == 1 && set[0].eq_ignore_ascii_case("work.iff") => {}
        _ => return Ok(None),
    }
    let mut works = index.named("work.iff");
    let (Some((_, file)), None) = (works.next(), works.next()) else {
        return Ok(None);
    };
    // A member whose name holds a path is in a subdirectory of its
    // archive's (0x5b9dbc), whose path is `file.path`.
    if file
        .member
        .as_ref()
        .is_some_and(|member| member.name.contains(['\\', '/']))
    {
        return Ok(None);
    }
    let parent = file.path.parent().map(|parent| parent.to_string_lossy());
    if !parent.is_some_and(|parent| parent.eq_ignore_ascii_case(&directory.to_string_lossy())) {
        return Ok(None);
    }
    let location = file.location(&index.root);
    let iff =
        Iff::parse(file.read_with(pool)?).map_err(|e| sims_content::Error::format(&location, e))?;
    Ok(Some(iff))
}
