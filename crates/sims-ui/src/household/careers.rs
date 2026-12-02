//! Career tracks, levels, titles and grade strings.

use super::*;

/// Maximum source bytes copied into a 128-byte career title buffer (`0x40413b`).
pub(super) const CAREER_TITLE_MAX_BYTES: usize = 0x7f;

/// The careers of `work.iff`, by the ID of their `CARR` resource, as
/// the original looks a person's career up (0x404cb3), with the levels'
/// titles and the Child Report Card grade strings (`STR# 4097`, `0x403f43`).
#[derive(Debug, Clone, Default)]
pub struct Careers {
    careers: BTreeMap<i16, Vec<Level>>,
    /// Each career's levels' titles, a man's and a woman's, as the job
    /// panel and dialogs show them (+0x54, +0xe0).
    titles: BTreeMap<i16, Vec<[String; 2]>>,
    /// The same from the career's first table (+0x16c, +0x1f8), as a list
    /// of people shows them ([`Careers::list_title`]).
    list_titles: BTreeMap<i16, Vec<[String; 2]>>,
    /// Each career's levels' descriptions (`STR#` entry `4 + 2*k`).
    descriptions: BTreeMap<i16, Vec<String>>,
    /// Each career's male and female offers (`STR#` entries `1` and `2`,
    /// `+0x5c` and `+0x68`, read by `0x4035d0` for `$JobOffer`).
    offers: BTreeMap<i16, [String; 2]>,
    /// School grade strings (`work.iff STR# 4097`, `"A+"` .. `"F (off to military school)"`).
    grades: Vec<String>,
}

/// The career, in `work.iff`'s order, whose titles the original never
/// reads (0x403f8f): school, which has no `STR#`.
const UNTITLED: usize = 10;

impl Careers {
    /// Reads every `CARR` of the install's `work.iff`, the levels' titles
    /// and the school grade strings from `STR# 4097` (0x403f43). An
    /// install without the file has no careers.
    ///
    /// A career's strings are in the `STR#` of its ID (0x403f26), in US
    /// English; a career without that table keeps none (0x403fec). Its
    /// level `k`'s description is string `4 + 2k` (+0x3b4). The titles the
    /// game shows, a man's and a woman's (+0x54, +0xe0), are strings
    /// `3 + 2k` and `23 + k` of a second table, the `STR#` of the ID plus
    /// 1000 (0x404027..0x404057, 0x40427a..0x40430f). Without that table
    /// they are strings 1000 further on in the first (0x4041d4..0x404269),
    /// which no career has. The first table's own titles go to +0x16c and
    /// +0x1f8 ([`Careers::list_title`]).
    ///
    /// The second tables differ: they spell some titles differently
    /// ("Back-up Musician", "Free Lance Photographer", "Douser",
    /// "Papparazzi"), and the Livin' Large careers' woman's titles are
    /// empty, so the man's shows ([`Careers::title`]).
    ///
    /// The original reads the titles of only the first 11, 16 or 21
    /// careers, by the game's expansion level (0x403f53); here every
    /// career's, which is all 21 of the full install's.
    pub fn load(index: &Index) -> Result<Self> {
        Self::load_with_pool(index, &ArchivePool::new())
    }

    /// Like [`Careers::load`], reusing open archive handles from `pool`.
    pub fn load_with_pool(index: &Index, pool: &ArchivePool) -> Result<Self> {
        let mut out = Self::default();
        let Some((_, file)) = index.named("work.iff").next() else {
            return Ok(out);
        };
        let iff =
            Iff::parse(file.read_with(pool).map_err(Error::Content)?).map_err(Error::Format)?;
        if let Some(chunk) = iff.get(b"STR#", GRADE_STRINGS) {
            let table = StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk))
                .map_err(Error::Format)?;
            out.grades = loaded_us_english(&table.entries);
        }
        for (n, chunk) in iff
            .resource_order(b"CARR")
            .map_err(Error::Format)?
            .into_iter()
            .enumerate()
        {
            let career = Career::parse(iff.data(chunk)).map_err(Error::Format)?;
            let id = chunk.id as i16;
            if n != UNTITLED
                && let Some(strings) = iff.get(b"STR#", chunk.id)
            {
                let table =
                    StringTable::parse_chunk(iff.data(strings), iff.resource_flags(strings))
                        .map_err(Error::Format)?;
                let loaded = loaded_us_english_entries(&table.entries);
                let text = |i: usize| loaded.get(i).map_or_else(String::new, |e| e.text.clone());
                let bounded_text = |i: usize| {
                    loaded.get(i).map_or_else(String::new, |e| {
                        decode_bounded_entry(e, CAREER_TITLE_MAX_BYTES)
                    })
                };
                let shown_table = match iff.get(b"STR#", chunk.id.wrapping_add(1000)) {
                    Some(chunk) => Some(
                        StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk))
                            .map_err(Error::Format)?,
                    ),
                    None => None,
                };
                let shown_entries = shown_table
                    .as_ref()
                    .map(|t| loaded_us_english_entries(&t.entries));
                let title = |i: usize| match &shown_entries {
                    Some(entries) => entries.get(i).map_or_else(String::new, |e| {
                        decode_bounded_entry(e, CAREER_TITLE_MAX_BYTES)
                    }),
                    None => bounded_text(i + 1000),
                };
                // 0x404347 fills only the first 10 levels from `STR#` (with
                // 128-byte title copies at `0x40413b..0x404310`); levels past
                // the tenth keep `CARR`'s male title (`strings[0]`) and empty
                // female title / description.
                let titles = career
                    .levels
                    .iter()
                    .enumerate()
                    .map(|(k, level)| {
                        if k < 10 {
                            [title(3 + 2 * k), title(23 + k)]
                        } else {
                            [level.strings[0].clone(), String::new()]
                        }
                    })
                    .collect();
                let list_titles = (0..career.levels.len())
                    .map(|k| {
                        if k < 10 {
                            [bounded_text(3 + 2 * k), bounded_text(23 + k)]
                        } else {
                            [String::new(), String::new()]
                        }
                    })
                    .collect();
                let descriptions = (0..career.levels.len())
                    .map(|k| {
                        if k < 10 {
                            text(4 + 2 * k)
                        } else {
                            String::new()
                        }
                    })
                    .collect();
                // 0x4040b0..0x4040fb: male offer is entry 1 (`+0x5c`), female
                // offer is entry 2 (`+0x68`), never falling back to entry 0.
                let offers = [text(1), text(2)];
                out.titles.insert(id, titles);
                out.list_titles.insert(id, list_titles);
                out.descriptions.insert(id, descriptions);
                out.offers.insert(id, offers);
            }
            out.careers.insert(id, career.levels);
        }
        Ok(out)
    }

    /// Adds or replaces a career, as tests do.
    pub fn insert(&mut self, id: i16, levels: Vec<Level>) {
        self.careers.insert(id, levels);
    }

    /// Adds or replaces a career's titles, a man's and a woman's for
    /// each level, as tests do.
    pub fn insert_titles(&mut self, id: i16, titles: Vec<[String; 2]>) {
        self.titles.insert(id, titles);
    }

    /// Adds or replaces a career's levels' descriptions, as tests do.
    pub fn insert_descriptions(&mut self, id: i16, descriptions: Vec<String>) {
        self.descriptions.insert(id, descriptions);
    }

    /// Adds or replaces a career's male and female offers (`STR#` entries 1
    /// and 2), as tests do.
    pub fn insert_offers(&mut self, id: i16, offers: [String; 2]) {
        self.offers.insert(id, offers);
    }

    /// Sets the school grade strings (`work.iff STR# 4097`), as tests do.
    pub fn insert_grades(&mut self, grades: Vec<String>) {
        self.grades = grades;
    }

    /// The school grade label for `grade` (`person.data[57]`, `0x4034ce`
    /// reading 1-based `grade + 1` from `work.iff STR# 4097`, returning `""`
    /// when out of range).
    pub fn grade(&self, grade: i16) -> &str {
        usize::try_from(grade)
            .ok()
            .and_then(|i| self.grades.get(i))
            .map_or("", String::as_str)
    }

    /// Whether career `career` exists (0x404cb3).
    pub fn has(&self, career: i16) -> bool {
        self.careers.contains_key(&career)
    }

    /// The title of level `level` of career `career` as the game shows it
    /// (0x4033d2, from the second table): a woman's where the level has
    /// one, else the level's; empty for a level without a title. The live
    /// job panel (0x53074c, at 0x530e79) and `$Job` (0x44ca89) read it.
    pub fn title(&self, career: i16, level: i32, female: bool) -> Option<&str> {
        pick_title(&self.titles, career, level, female)
    }

    /// The title from the career's first table (0x4033a4), chosen the same
    /// way. Only a list box of people reads it: 0x52ff7e (vtable 0x66e354,
    /// at 0x530674) fills a row's first column with it, next to a number
    /// and a field of the person, which the port does not draw.
    pub fn list_title(&self, career: i16, level: i32, female: bool) -> Option<&str> {
        pick_title(&self.list_titles, career, level, female)
    }

    /// The description of level `level` of career `career` (`STR#` entry `4 + 2*k`),
    /// used by `$JobDesc` (`0x44c966`).
    pub fn description(&self, career: i16, level: i32) -> Option<&str> {
        self.descriptions
            .get(&career)?
            .get(usize::try_from(level).ok()?)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }

    /// The career offer text for `career` (`0x4035d0`: female offer entry 2
    /// when `female` and non-empty, else male offer entry 1).
    pub fn offer(&self, career: i16, female: bool) -> Option<&str> {
        let [man, woman] = self.offers.get(&career)?;
        let picked = if female && !woman.is_empty() {
            woman
        } else {
            man
        };
        (!picked.is_empty()).then_some(picked.as_str())
    }

    /// Level `level` (from 0) of career `career` as `0x404cb3` + `0x44ca42`
    /// look it up (matching any registered `CARR` ID, including `0`).
    pub(crate) fn dialog_level(&self, career: i16, level: i32) -> Option<&Level> {
        self.careers.get(&career)?.get(usize::try_from(level).ok()?)
    }

    /// `$JobOffer` replacement (`0x44ca42..0x44ca65`, `0x4035d0`, `0x44cab9`):
    /// validates that `career` and `level` exist first, then selects the female
    /// offer when `female` and non-empty else the male offer (returning `Some("")`
    /// when the selected offer is empty, since native career construction
    /// initializes both offer strings with NUL-terminated empty buffers).
    pub fn dialog_offer(&self, career: i16, level: i32, female: bool) -> Option<&str> {
        self.dialog_level(career, level)?;
        let picked = self.offers.get(&career).map_or("", |[man, woman]| {
            if female && !woman.is_empty() {
                woman.as_str()
            } else {
                man.as_str()
            }
        });
        Some(picked)
    }

    /// `$JobDesc` replacement (`0x44ca42..0x44ca9f`): returns `Some(desc)`
    /// (including `""`) whenever `career` and `level` exist.
    pub fn dialog_description(&self, career: i16, level: i32) -> Option<&str> {
        self.dialog_level(career, level)?;
        let desc = self
            .descriptions
            .get(&career)
            .and_then(|descs| descs.get(usize::try_from(level).ok()?))
            .map_or("", String::as_str);
        Some(desc)
    }

    /// `$Job` replacement (`0x44ca42..0x44ca8f`, `0x4033d2`): returns the
    /// loaded title (female when `female` and non-empty, else male), or the
    /// `CARR` level's `strings[0]` when the career's `STR#` was not loaded
    /// (including `""`), whenever `career` and `level` exist.
    pub fn dialog_title(&self, career: i16, level: i32, female: bool) -> Option<&str> {
        let lvl = self.dialog_level(career, level)?;
        Some(
            pick_title(&self.titles, career, level, female)
                .unwrap_or_else(|| lvl.strings[0].as_str()),
        )
    }

    /// Level `level` (from 0) of career `career`, if both exist.
    pub fn level(&self, career: i16, level: i32) -> Option<&Level> {
        if career == 0 {
            return None;
        }
        self.careers.get(&career)?.get(usize::try_from(level).ok()?)
    }
}
