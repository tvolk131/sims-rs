//! Superstar fame progression and friend star power.

use super::*;

/// Superstar fame progression data read from `GameData/fame.iff`
/// (`0x404e74`, `0x52bd10`): 11 levels (0 = 0.0 stars .. 10 = 5.0 stars).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fame {
    /// Panel title (`STR# 1[0]`, `"Fame"`).
    pub title: String,
    /// Level titles (`STR# 1[1..=11]`, `"Nobody"` .. `"Superstar"`).
    pub level_titles: Vec<String>,
    /// Format string when more friend star power is needed (`STR# 1[12]`,
    /// `"%s (Need %d)"`).
    pub need_friends_format: String,
    /// Friend star power needed at each level (`STR# 4[0..11]`).
    pub friend_star_power_needed: Vec<i32>,
    /// Fame score needed at each level (`STR# 5[0..11]`).
    pub score_needed: Vec<i32>,
    /// Skill points (`0..=10`) needed in [`SKILLS`] order at each level
    /// (`STR# 6[0..11]`).
    pub skills_needed: Vec<[i32; 6]>,
}

impl Fame {
    /// Reads `GameData/fame.iff` from `install`. Returns an empty [`Fame`]
    /// on installs without the file (pre-Superstar).
    pub fn load(install: &Install) -> Result<Self> {
        let Ok(path) = install.file("GameData/fame.iff") else {
            return Ok(Self::default());
        };
        let bytes = std::fs::read(&path).map_err(Error::Io)?;
        let iff = Iff::parse(bytes).map_err(Error::Format)?;
        let table = |id: u16| -> Result<Vec<String>> {
            let Some(chunk) = iff.get(b"STR#", id) else {
                return Ok(Vec::new());
            };
            let st = StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk))
                .map_err(Error::Format)?;
            Ok(loaded_us_english(&st.entries))
        };
        let panel = table(1)?;
        let friend_needed = table(4)?;
        let score_needed = table(5)?;
        let skills_needed = table(6)?;
        Ok(Self::from_tables(
            &panel,
            &friend_needed,
            &score_needed,
            &skills_needed,
        ))
    }

    /// Parses the four `fame.iff` `STR#` tables (`1`, `4`, `5`, `6`), matching
    /// `0x404e74` and `0x52bd10`.
    pub fn from_tables(
        panel: &[String],
        friend_needed: &[String],
        score_needed: &[String],
        skills_needed: &[String],
    ) -> Self {
        let parse_i32 = |s: &String| s.trim().parse::<i32>().unwrap_or(0);
        let parse_skills = |s: &String| -> [i32; 6] {
            let mut out = [0; 6];
            for (slot, part) in out.iter_mut().zip(s.split(',')) {
                *slot = part.trim().parse::<i32>().unwrap_or(0);
            }
            out
        };
        Self {
            title: panel.first().cloned().unwrap_or_default(),
            level_titles: panel.iter().skip(1).take(11).cloned().collect(),
            need_friends_format: panel.get(12).cloned().unwrap_or_default(),
            friend_star_power_needed: friend_needed.iter().take(11).map(parse_i32).collect(),
            score_needed: score_needed.iter().take(11).map(parse_i32).collect(),
            skills_needed: skills_needed.iter().take(11).map(parse_skills).collect(),
        }
    }

    /// The fame rank title for `level` (`0..=10`), matching `0x52d3e6`
    /// (`0x52c014` initializes the button to level 1 if out of range).
    pub fn level_title(&self, level: i16) -> &str {
        let idx = usize::try_from(level).ok().filter(|&i| i < 11);
        idx.and_then(|i| self.level_titles.get(i))
            .or_else(|| self.level_titles.get(1))
            .map_or("", String::as_str)
    }

    /// The fame rank title returned by `0x405241` for `$FameTitleLocal:N`
    /// (`0x44c797`): entries `0..=10` map to `STR# 1[1..=11]`, and any value
    /// outside `0..=10` (or absent from the table) returns `""`.
    pub fn dialog_title(&self, level: i16) -> &str {
        usize::try_from(level)
            .ok()
            .filter(|&i| i < 11)
            .and_then(|i| self.level_titles.get(i))
            .map_or("", String::as_str)
    }

    /// Required skill points (`0..=10`) still missing for `level` (`0x405190`):
    /// returns `req` in points where `skills[n] < req * 100`, else `0`.
    pub fn skill_needs(&self, level: i16, skills: &[i16; 6]) -> [i32; 6] {
        let Some(reqs) = usize::try_from(level)
            .ok()
            .filter(|&i| i < 11)
            .and_then(|i| self.skills_needed.get(i))
        else {
            return [0; 6];
        };
        std::array::from_fn(|n| {
            let req = reqs[n];
            if i32::from(skills[n]) < req.saturating_mul(100) {
                req
            } else {
                0
            }
        })
    }

    /// Friend star power needed for `level` (`0x40520b`).
    pub fn friend_star_power_needed(&self, level: i16) -> i32 {
        usize::try_from(level)
            .ok()
            .filter(|&i| i < 11)
            .and_then(|i| self.friend_star_power_needed.get(i).copied())
            .unwrap_or(0)
    }

    /// Formats the friend star power button label (`0x40529c`, `0x404dde`,
    /// `0x52d1af`): `"X.0"` / `"X.5"`, or `"%s (Need %d)"` when below the
    /// current level's required friend star power.
    pub fn format_friend_star_power(&self, level: i16, raw_half_stars: i32) -> String {
        let mut f = raw_half_stars as f32;
        if raw_half_stars > 0 {
            f *= 0.5f32;
        }
        let whole = f as i32;
        let suffix = if (f - whole as f32) != 0.0f32 {
            ".5"
        } else {
            ".0"
        };
        let current = format!("{whole}{suffix}");
        let needed = self.friend_star_power_needed(level);
        // 0x404dde: raw_half_stars * 0.5 >= needed (uses single-precision f32).
        if (raw_half_stars as f32) * 0.5f32 >= needed as f32 {
            current
        } else if self.need_friends_format.contains("%s") && self.need_friends_format.contains("%d")
        {
            self.need_friends_format
                .replacen("%s", &current, 1)
                .replacen("%d", &needed.to_string(), 1)
        } else {
            format!("{current} (Need {needed})")
        }
    }
}

/// Sums the fame half-stars (`word [neighbor + 0x116]`, person data word 81) of
/// all neighborhood characters (`0x423f30`: disk characters or runtime-created
/// `world.characters.made`) in a different non-zero family (`word [neighbor + 0xee]`)
/// who are mutual friends with `guid`'s Sim (`0x4ea6c4 -> 0x427237 -> 0x4271c5`).
pub fn friend_star_power(world: &World, guid: u32, known: &Acquaintances) -> i32 {
    let neighbors = &world.neighbors;
    let Some(viewer) = neighbors.first_of(guid) else {
        return 0;
    };
    let viewer_family = viewer
        .data
        .get(sims_sim::neighbors::FAMILY)
        .copied()
        .unwrap_or(0);
    let mut total = 0i32;
    for record in neighbors.slots.iter().flatten() {
        if record.id == viewer.id {
            continue;
        }
        let fame = i32::from(record.data.get(FAME).copied().unwrap_or(0));
        if fame == 0 {
            continue;
        }
        let family = record
            .data
            .get(sims_sim::neighbors::FAMILY)
            .copied()
            .unwrap_or(0);
        if family == 0 || family == viewer_family {
            continue;
        }
        if !known.characters.contains(&record.guid)
            && !world.characters.made.contains_key(&record.guid)
        {
            continue;
        }
        if sims_sim::neighbors::mutual_friends(viewer, record, known.friendship) {
            total = total.saturating_add(fame);
        }
    }
    total
}
