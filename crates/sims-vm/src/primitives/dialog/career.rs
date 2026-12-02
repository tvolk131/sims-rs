//! The career passes and a career's text.

use super::*;

impl Machine<'_, '_> {
    /// `text` after the formatter's career passes (`$JobOffer`, `$JobDesc`
    /// and `$Job`, in that order, 0x44c966 to 0x44cae0). Each token found
    /// casts the running object to a person (0x44c9bc) and picks a career
    /// and a level:
    ///
    /// - with both numbers read ([`local_token`]; -1 is none, 0x44c9c4,
    ///   0x44c9cc) and both locals (0x44c9d9 to 0x44c9ef), the two locals'
    ///   values (0x44c9fc, 0x44ca0b);
    /// - with both read but not both locals, career 0 and the level last
    ///   stored (0x44ca23) in the formatter's portrait argument
    ///   (`[ebp+0x14]`): before any, the low word of the caller's pointer,
    ///   which is not known, and fails loudly unless there is no career 0;
    /// - with one missing, the person's career and level (data words 56
    ///   and 57, +0x5fc and +0x5fe).
    ///
    /// It then reads the person's gender (word 65, +0x60e, bit 0, 0x44ca27)
    /// whatever the numbers were, which faults for an object that is not
    /// a person. A career (0x404cb3, by ID) with the level (from 0, below
    /// its count, 0x44ca42 to 0x44ca65) writes its text
    /// ([`Machine::career_text`]): the offer (0x4035d0, 0x4557c0), the
    /// level's description (+0x3b4, 0x455750) or the level's title
    /// (0x4033d2, 0x4557c0). Otherwise the token stays.
    ///
    /// A text that is not known, or that holds its token past its first
    /// character (so the pass would never end, [`never_ends`]), fails
    /// loudly when `exact_text`; otherwise the token is left for the
    /// interface to present, which needs the texts to end their passes
    /// ([`crate::Program::career_texts_end`]).
    pub(super) fn career_passes(
        &self,
        mut text: String,
        what: &str,
        exact_text: bool,
    ) -> Result<String, Trap> {
        let count = self.frame()?.locals.len();
        let data = self.me()?.person.as_ref().map(|person| &person.data);
        let word = |data: &Vec<i16>, word: usize| {
            data.get(word)
                .copied()
                .ok_or_else(|| Trap::invalid(format!("a person has no data word {word}")))
        };
        let mut stored_level: Option<i16> = None;
        let mut left = false;
        for (kind, token) in CAREER.into_iter().enumerate() {
            let left_before = left;
            text = local_pass(text, token, what, "0x44c966", |first, second| {
                let mut career = 0;
                let mut level = stored_level;
                if first != -1 && second != -1 {
                    if let (Some(n1), Some(n2)) =
                        (in_locals(first, count), in_locals(second, count))
                    {
                        career = self.formatter_local(n1, what, token, "0x44c9fc")?;
                        level = Some(self.formatter_local(n2, what, token, "0x44ca0b")?);
                    }
                } else if let Some(data) = data {
                    career = word(data, JOB)?;
                    level = Some(word(data, JOB_LEVEL)?);
                }
                let Some(data) = data else {
                    return Err(Trap::invalid(format!(
                        "{what} text holds a career token (`$JobOffer`, `$JobDesc`, `$Job`), \
                         whose pass casts the object running the tree to a person (0x44bf1a, \
                         0x44c9bc) and reads it (0x44ca27): it is not one, so the original \
                         faults ({token})"
                    )));
                };
                if level.is_some() {
                    stored_level = level;
                }
                let female = word(data, GENDER)? & 1 != 0;
                let written = match level {
                    Some(level) => self.career_text(kind, career, level, female),
                    None => match self.program.careers.as_ref() {
                        Some(careers)
                            if !careers.list_unknown
                                && !careers.iter().any(|c| c.id == i32::from(career)) =>
                        {
                            Ok(None)
                        }
                        _ => Err(format!(
                            "its level is the low word of the formatter's portrait argument \
                             (0x44ca23), a pointer the caller passed, for career {career}"
                        )),
                    },
                };
                // A `$JobOffer` or `$JobDesc` left for the interface holds
                // `$Job`, which a later pass finds: when that pass writes
                // text, the token left would not be presented as it is.
                if left_before && matches!(written, Ok(Some(_))) {
                    return Err(Trap::unsupported(format!(
                        "{what} text holds `{token}`, which writes text, and an earlier career \
                         token whose text is not known was left for the interface, which this \
                         pass may find (0x44bf1a, 0x44ca9f to 0x44cad3): not ported"
                    )));
                }
                let why = match written {
                    Ok(Some(name)) if !never_ends(token, &name) => return Ok(Some(name)),
                    Ok(None) => return Ok(None),
                    Ok(Some(name)) => format!(
                        "it is replaced by {name:?}, which holds it past its first character, \
                         so the pass never ends (0x44ca9f to 0x44cad3)"
                    ),
                    Err(why) => why,
                };
                if exact_text {
                    return Err(Trap::unsupported(format!(
                        "{what} text holds `{token}`, and {why} (0x44bf1a, 0x44c966): not ported"
                    )));
                }
                left = true;
                Ok(None)
            })?;
        }
        if left && !self.program.career_texts_end {
            return Err(Trap::unsupported(format!(
                "{what} text holds a career token, and the career texts are not known to hold \
                 none past their first character, which would never end its pass (0x44bf1a, \
                 0x44ca9f to 0x44cad3): not ported ({text:?})"
            )));
        }
        Ok(text)
    }

    /// The text career token `kind` ([`CAREER`]'s order) writes for career
    /// `id` at `level` (0x44ca32 to 0x44cab9), None when there is no such
    /// career or level (the token stays), or why it is not known.
    ///
    /// The career loader (0x403d64) fills the texts of the first 11
    /// careers of the list, 16 when the expansions word (+0x66, a signed
    /// word) is above 0, and 5 more when it is at least 0x20 (0x403f53 to
    /// 0x403f75), but not the one at place 10 (0x403f8f), from the string
    /// table of the career's ID (0x403fe5; [`crate::Career::strings`]). A
    /// career whose table loads takes, 0-based: entry 1 and 2 as the male
    /// and female offers (+0x5c, +0x68, 0x4040b0 to 0x4040fb); and for
    /// each of the first ten levels k (0x404347), entry 4 + 2k as the
    /// description (+0x3b4, 0x404315), and as the male and female titles
    /// (+0x54, +0xe0, through 128-byte copies, 0x40413b) entries 3 + 2k and
    /// 23 + k of the table of the ID plus 1000 ([`crate::Career::titles`];
    /// 0x40427a to 0x40430f), or entries 1003 + 2k and 1023 + k of the
    /// career's own when that one does not load (0x4041c8 to 0x404269). A
    /// level past the tenth, or of a career not loaded, keeps the CARR's
    /// male title (+0x54, [`sims_formats::career::Level::strings`] 0, read
    /// at 0x4035e7) and an empty female title, description and offers.
    ///
    /// `$JobOffer` writes the female offer for a woman when it is not
    /// empty, else the male one (0x4035d0), from its start pointer: an
    /// empty one is not known to have one (0x4557c0 would read a null).
    /// `$JobDesc` writes the description. `$Job` writes the female title
    /// for a woman when it is not empty, else the male one (0x4033d2).
    /// Not known: a table that is not read as ported, an entry the table
    /// does not have (the loader copies the null 0x4704fa gives), a loaded
    /// career with fewer than ten levels (the loader writes past them),
    /// and a title of 127 bytes or more, which the copies may cut.
    fn career_text(
        &self,
        kind: usize,
        id: i16,
        level: i16,
        female: bool,
    ) -> Result<Option<String>, String> {
        let careers = self.program.careers.as_ref().ok_or_else(|| {
            "there is no career table: the install has no work.iff, or has a Careers.txt, \
             whose loader (0x4036e8) is not ported"
                .to_owned()
        })?;
        if careers.list_unknown {
            return Err(
                "the career list is not known to be the original's: the Work resource set is \
                 not work.iff alone (0x404cb3)"
                    .to_owned(),
            );
        }
        let Some((place, career)) = careers
            .iter()
            .enumerate()
            .find(|(_, career)| career.id == i32::from(id))
        else {
            return Ok(None);
        };
        let expansions = self.program.expansions as i16;
        let mut filled = if expansions > 0 { 16 } else { 11 };
        if expansions >= 0x20 {
            filled += 5;
        }
        let table = if place < filled && place != 10 {
            match &career.strings {
                LoadedStrings::Loaded(table) => Some(table),
                LoadedStrings::Missing => None,
                LoadedStrings::Unknown => {
                    return Err(format!(
                        "career {id}'s string table is not read as ported (0x403fe5)"
                    ));
                }
            }
        } else {
            None
        };
        let entry = |table: &[String], at: usize| {
            table.get(at).cloned().ok_or_else(|| {
                format!(
                    "career {id}'s string table has no entry {at}, and the loader copies the \
                     null it gets (0x4704fa)"
                )
            })
        };
        // A copy into a fixed buffer of `size` bytes (0x46f748), which may
        // cut a text that does not fit with room to spare.
        let fits = |text: &str, size: usize| {
            if text.chars().count() >= size - 1 {
                return Err(format!(
                    "career {id}'s text {text:?} is {} bytes or more, which the loader's \
                     {size}-byte copy may cut (0x46f748)",
                    size - 1
                ));
            }
            Ok(())
        };
        if let Some(table) = table {
            // The loader fills the whole career before any token reads it
            // (0x403fe5 to 0x404347), so an entry any level lacks is not
            // known for every token, whatever level the token names. It
            // reads the name (entry 0, a 64-byte copy), the offers (1 and
            // 2), and for each of ten levels the table's own titles (3 + 2k
            // and 23 + k, 128-byte copies), the description (4 + 2k) and
            // the titles below.
            if career.levels.len() < 10 {
                return Err(format!(
                    "career {id} has {} levels, and the loader writes the texts of ten \
                     (0x404347)",
                    career.levels.len()
                ));
            }
            fits(&entry(table, 0)?, 0x40)?;
            for at in [1, 2].into_iter().chain((0..10).map(|k| 4 + 2 * k)) {
                entry(table, at)?;
            }
            for k in 0..10 {
                fits(&entry(table, 3 + 2 * k)?, 0x80)?;
                fits(&entry(table, 23 + k)?, 0x80)?;
            }
            let (titles, base) = match &career.titles {
                LoadedStrings::Loaded(titles) => (titles, 0),
                LoadedStrings::Missing => (table, 1000),
                LoadedStrings::Unknown => {
                    return Err(format!(
                        "career {id}'s title table (its ID plus 1000) is not read as ported \
                         (0x40404a)"
                    ));
                }
            };
            for k in 0..10 {
                fits(&entry(titles, base + 3 + 2 * k)?, 0x80)?;
                fits(&entry(titles, base + 23 + k)?, 0x80)?;
            }
        }
        let Some((k, record)) = usize::try_from(level)
            .ok()
            .and_then(|k| Some((k, career.levels.get(k)?)))
        else {
            return Ok(None);
        };
        match kind {
            0 => {
                let (male, woman) = match table {
                    Some(table) => (entry(table, 1)?, entry(table, 2)?),
                    None => (String::new(), String::new()),
                };
                let offer = if female && !woman.is_empty() {
                    woman
                } else {
                    male
                };
                if offer.is_empty() {
                    return Err(format!(
                        "career {id}'s offer is empty, and 0x4557c0 reads it from a start \
                         pointer that is not known to be one (0x4035d0, 0x44cab0)"
                    ));
                }
                Ok(Some(offer))
            }
            1 => match table {
                Some(table) if k < 10 => entry(table, 4 + 2 * k).map(Some),
                _ => Ok(Some(String::new())),
            },
            _ => {
                let (male, woman) = match (table, &career.titles) {
                    (Some(_), LoadedStrings::Loaded(titles)) if k < 10 => {
                        (entry(titles, 3 + 2 * k)?, entry(titles, 23 + k)?)
                    }
                    (Some(table), _) if k < 10 => {
                        (entry(table, 1003 + 2 * k)?, entry(table, 1023 + k)?)
                    }
                    _ => (record.strings[0].clone(), String::new()),
                };
                for title in [&male, &woman] {
                    fits(title, 0x80)?;
                }
                Ok(Some(if female && !woman.is_empty() {
                    woman
                } else {
                    male
                }))
            }
        }
    }

    pub(super) fn set_temp(&mut self, temp: usize, value: i16) -> Result<(), Trap> {
        let object = self.me_mut()?;
        let slot = object
            .temps
            .get_mut(temp)
            .ok_or_else(|| Trap::native(2, "temp out of range"))?;
        *slot = value;
        Ok(())
    }
}
