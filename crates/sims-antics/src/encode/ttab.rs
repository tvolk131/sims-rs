//! Interaction table (`TTAB`) encoding, including the pre-version-6 layout and motive words.

use super::*;

/// Encodes a `TTAB` pie-menu interaction table chunk (versions `0..=10`, both
/// uncompressed and bit-packed compressed). Each version is written in the
/// layout `sims_formats::behavior::InteractionTable::parse` reads, which is
/// 1.91's (0x47603d before version 6, 0x475f57 from it) apart from version
/// 10's second flags dword, which 1.91 does not read. Fields a version has
/// no room for are not written.
pub fn encode_ttab(chunk: &TtabChunk) -> Result<Vec<u8>> {
    let count = u16::try_from(chunk.interactions.len())
        .map_err(|_| Error::new("TTAB interaction count exceeds u16::MAX"))?;
    let mut out = Vec::new();
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&chunk.version.to_le_bytes());
    if count == 0 {
        out.extend_from_slice(&chunk.trailing);
        return Ok(out);
    }
    if chunk.version > 10 {
        return Err(Error::new(format!(
            "unsupported TTAB version {}",
            chunk.version
        )));
    }
    if chunk.version < 6 {
        encode_ttab_before_version_6(chunk, &mut out)?;
        out.extend_from_slice(&chunk.trailing);
        return Ok(out);
    }
    let compressed = chunk.version >= 9 && chunk.compressed;
    if chunk.version >= 9 {
        out.push(if compressed {
            1
        } else if chunk.compression_byte != 1 {
            chunk.compression_byte
        } else {
            0
        });
    }

    if !compressed {
        for inter in &chunk.interactions {
            if inter.motives.len() > 256 {
                return Err(Error::new("TTAB motive advertisement count exceeds 256"));
            }
            out.extend_from_slice(&inter.action.to_le_bytes());
            out.extend_from_slice(&inter.test.to_le_bytes());
            out.extend_from_slice(&(inter.motives.len() as u32).to_le_bytes());
            out.extend_from_slice(&inter.flags.to_le_bytes());
            out.extend_from_slice(&inter.string_index.to_le_bytes());
            out.extend_from_slice(&inter.attenuation_code.to_le_bytes());
            out.extend_from_slice(&inter.attenuation.to_bits().to_le_bytes());
            out.extend_from_slice(&inter.autonomy.to_le_bytes());
            out.extend_from_slice(&(inter.joining_index as u32).to_le_bytes());
            for motive in &inter.motives {
                out.extend_from_slice(&(motive.minimum as u16).to_le_bytes());
                out.extend_from_slice(&(motive.delta as u16).to_le_bytes());
                out.extend_from_slice(&motive.personality.to_le_bytes());
            }
            if chunk.version > 9 {
                out.extend_from_slice(&inter.flags2.to_le_bytes());
            }
        }
    } else {
        let mut bw = BitWriter::new();
        let mut hints = chunk.compressed_width_hints.iter().copied();
        for inter in &chunk.interactions {
            if inter.motives.len() > 256 {
                return Err(Error::new("TTAB motive advertisement count exceeds 256"));
            }
            bw.write_field(u32::from(inter.action), 16, hints.next());
            bw.write_field(u32::from(inter.test), 16, hints.next());
            bw.write_field(inter.motives.len() as u32, 32, hints.next());
            bw.write_field(inter.flags, 32, hints.next());
            bw.write_field(inter.string_index, 32, hints.next());
            if chunk.version > 6 {
                bw.write_field(inter.attenuation_code, 32, hints.next());
            }
            bw.write_field(inter.attenuation.to_bits(), 32, hints.next());
            bw.write_field(inter.autonomy, 32, hints.next());
            bw.write_field(inter.joining_index as u32, 32, hints.next());
            for motive in &inter.motives {
                if chunk.version > 6 {
                    bw.write_field(u32::from(motive.minimum as u16), 16, hints.next());
                }
                bw.write_field(u32::from(motive.delta as u16), 16, hints.next());
                if chunk.version > 6 {
                    bw.write_field(u32::from(motive.personality), 16, hints.next());
                }
            }
            if chunk.version > 9 {
                bw.write_field(inter.flags2, 32, hints.next());
            }
        }
        out.extend_from_slice(&bw.finish(chunk.trailing_bits));
    }

    out.extend_from_slice(&chunk.trailing);
    Ok(out)
}

/// The motive slots of a `TTAB` entry before version 6 (0x4755a7, whose two
/// callers both push 16).
const TTAB_MOTIVE_SLOTS: usize = 16;

/// Writes the entries of a table before version 6 in the layout 0x47603d
/// reads (see `sims_formats::behavior::InteractionTable::parse`).
///
/// An entry's lifted [`TtabMotiveWords`] are written back while they still
/// fold into its motives as 1.91 folds them; otherwise, as for a chunk
/// built by hand, the words come from the motives (see
/// [`ttab_motive_words`]). Versions before 4 have no string index, autonomy
/// or joining index, versions before 2 no flags or attenuation, version 3
/// only a flags word, and no version here has a minimum, personality,
/// attenuation code or second flags dword.
fn encode_ttab_before_version_6(chunk: &TtabChunk, out: &mut Vec<u8>) -> Result<()> {
    let version = chunk.version;
    // The kept words belong to the interactions by place, so once the two
    // lists differ in length (an interaction added or removed) none is used.
    let kept_words = if chunk.motive_words.len() == chunk.interactions.len() {
        chunk.motive_words.as_slice()
    } else {
        &[]
    };
    for (place, inter) in chunk.interactions.iter().enumerate() {
        let kept = kept_words.get(place);
        let derived;
        let words = match kept.filter(|words| ttab_words_fold_into(version, words, &inter.motives))
        {
            Some(words) => words,
            None => {
                derived = ttab_motive_words(version, inter, kept)?;
                &derived
            }
        };
        out.extend_from_slice(&inter.action.to_le_bytes());
        if version > 0 {
            out.extend_from_slice(&inter.test.to_le_bytes());
        }
        out.extend_from_slice(&words.count.to_le_bytes());
        match version {
            0 | 1 => {}
            2 => {
                out.extend_from_slice(&inter.attenuation.to_bits().to_le_bytes());
                out.extend_from_slice(&words.dropped.to_le_bytes());
            }
            3 => {
                // 1.91 sign-extends the word into the flags dword.
                out.extend_from_slice(&(inter.flags as u16).to_le_bytes());
                out.extend_from_slice(&inter.attenuation.to_bits().to_le_bytes());
            }
            _ => {
                out.extend_from_slice(&inter.flags.to_le_bytes());
                out.extend_from_slice(&inter.string_index.to_le_bytes());
                out.extend_from_slice(&inter.attenuation.to_bits().to_le_bytes());
                out.extend_from_slice(&inter.autonomy.to_le_bytes());
                if version == 5 {
                    out.extend_from_slice(&inter.joining_index.to_le_bytes());
                }
            }
        }
        for word in &words.words {
            out.extend_from_slice(&word.to_le_bytes());
        }
    }
    Ok(())
}

/// Whether 0x47603d reads `words` into exactly `motives`: 16 slots, each
/// with minimum and personality 0 and the delta its value last stored.
fn ttab_words_fold_into(
    version: u16,
    words: &TtabMotiveWords,
    motives: &[MotiveAdvertisement],
) -> bool {
    if !ttab_words_match_count(version, words)
        || motives.len() != TTAB_MOTIVE_SLOTS
        || motives.iter().any(|m| m.minimum != 0 || m.personality != 0)
    {
        return false;
    }
    let mut slots = [0i16; TTAB_MOTIVE_SLOTS];
    if version < 2 {
        for &[motive, value] in words.words.as_chunks::<2>().0 {
            let Some(slot) = usize::try_from(motive)
                .ok()
                .and_then(|motive| slots.get_mut(motive))
            else {
                return false;
            };
            *slot = value;
        }
    } else {
        for (slot, &value) in slots.iter_mut().zip(&words.words) {
            *slot = value;
        }
    }
    slots
        .iter()
        .zip(motives)
        .all(|(&value, m)| m.delta == value)
}

/// Whether `words` holds as many words as its count reads.
fn ttab_words_match_count(version: u16, words: &TtabMotiveWords) -> bool {
    let per_motive = if version < 2 { 2 } else { 1 };
    words.words.len() == usize::try_from(words.count).unwrap_or(0) * per_motive
}

/// The motive words that store `inter`'s motives before version 6: each
/// motive's delta as its value (the minimum is 0 there), named by index in
/// versions 0 and 1. An entry has 16 slots, so more motives are refused.
///
/// What 1.91 reads and does not keep is taken from the `kept` words of a
/// lifted entry whose motives were edited: version 2's dropped word, and
/// from version 2 the values past the 16th.
fn ttab_motive_words(
    version: u16,
    inter: &Interaction,
    kept: Option<&TtabMotiveWords>,
) -> Result<TtabMotiveWords> {
    if inter.motives.len() > TTAB_MOTIVE_SLOTS {
        return Err(Error::new(format!(
            "TTAB version {version} has {TTAB_MOTIVE_SLOTS} motive slots, and the entry \
             has {} motives",
            inter.motives.len()
        )));
    }
    let unread = kept
        .filter(|kept| version > 1 && ttab_words_match_count(version, kept))
        .and_then(|kept| kept.words.get(TTAB_MOTIVE_SLOTS..))
        .unwrap_or(&[]);
    // Values past the 16th need every slot before them written; 1.91 reads
    // a slot with no value as 0.
    let padding = if unread.is_empty() {
        0
    } else {
        TTAB_MOTIVE_SLOTS - inter.motives.len()
    };
    let count = i16::try_from(inter.motives.len() + padding + unread.len())
        .map_err(|_| Error::new("TTAB motive advertisement count exceeds i16::MAX"))?;
    let words = if version < 2 {
        (0i16..)
            .zip(&inter.motives)
            .flat_map(|(motive, m)| [motive, m.delta])
            .collect()
    } else {
        inter
            .motives
            .iter()
            .map(|m| m.delta)
            .chain(std::iter::repeat_n(0, padding))
            .chain(unread.iter().copied())
            .collect()
    };
    Ok(TtabMotiveWords {
        count,
        dropped: kept.map_or(0, |kept| kept.dropped),
        words,
    })
}
