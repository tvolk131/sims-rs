//! Encoding names and strings, the initial body strings, and synthesizing a character's IFF and its neighbor record.

use super::*;

/// Encodes a Windows-1252 string without interior NUL bytes.
pub(super) fn encode_w1252(text: &str, field: &str) -> Result<Vec<u8>, CafError> {
    let bytes = encode_name(text).ok_or_else(|| {
        CafError::InvalidText(format!("{field} contains characters outside Windows-1252"))
    })?;
    if bytes.contains(&0) {
        return Err(CafError::InvalidText(format!(
            "{field} must not contain NUL bytes"
        )));
    }
    Ok(bytes)
}

/// Encodes `text` for Complete Collection string-table `language` (`1..=20`),
/// verifying that decoding the emitted bytes under `language`'s code page
/// round-trips verbatim (preventing Windows-1252 bytes such as `é` from being
/// tagged with non-1252 languages like Russian `13` where they decode as `й`).
pub(super) fn encode_for_language(
    text: &str,
    language: u8,
    field: &str,
) -> Result<Vec<u8>, CafError> {
    if !(1..=20).contains(&language) {
        return Err(CafError::InvalidText(format!(
            "language code {language} outside native 1..=20 range"
        )));
    }
    let bytes = encode_w1252(text, field)?;
    if decode(&bytes, language) != text {
        return Err(CafError::InvalidText(format!(
            "{field} contains characters that cannot round-trip under language {language}"
        )));
    }
    Ok(bytes)
}

/// Encodes a Complete Collection localized (`-3`) string table (`STR#` / `CTSS` /
/// `FAMs`), including the native 1-byte-per-row trailing zero slack allocated
/// by `0x46fc9f` / `0x47090e`.
pub(super) fn encode_localized_strings<'a>(
    rows: impl IntoIterator<Item = (u8, &'a [u8], &'a [u8])>,
) -> Result<Vec<u8>, CafError> {
    let mut data = vec![0xfd, 0xff, 0, 0];
    let mut count = 0usize;
    for (language, text, comment) in rows {
        data.push(language);
        data.extend_from_slice(text);
        data.push(0);
        data.extend_from_slice(comment);
        data.push(0);
        count += 1;
    }
    let count_word = i16::try_from(count)
        .map_err(|_| CafError::InvalidText("string table exceeds i16::MAX entries".into()))?;
    data[2..4].copy_from_slice(&count_word.to_le_bytes());
    data.resize(data.len() + count, 0);
    Ok(data)
}

/// Encodes a `FAMs` (or `CTSS #1000`) localized string table holding the family
/// last name in `language`, matching `01-after-create/Neighborhood.iff` `FAMs 7`.
pub fn encode_fams(family_name: &str, language: u8) -> Result<Vec<u8>, CafError> {
    let raw = encode_for_language(family_name.trim(), language, "family name")?;
    encode_localized_strings([(language, raw.as_slice(), &[][..])])
}

/// Serializes a [`Family`] into a native `FAMI` chunk payload (version 9
/// `IMAF`), matching `01-after-create/Neighborhood.iff` `FAMI 7` byte-for-byte.
#[must_use]
pub fn encode_fami(family: &Family) -> Vec<u8> {
    let mut upgraded = family.clone();
    upgraded.upgrade_to_v9();
    let mut out = Vec::with_capacity(40 + upgraded.members.len() * 4 + upgraded.tail.len());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&upgraded.version.to_le_bytes());
    out.extend_from_slice(b"IMAF");
    out.extend_from_slice(&upgraded.house.to_le_bytes());
    out.extend_from_slice(&upgraded.number.to_le_bytes());
    out.extend_from_slice(&upgraded.budget.to_le_bytes());
    out.extend_from_slice(&upgraded.architecture_value.to_le_bytes());
    out.extend_from_slice(&upgraded.friends.to_le_bytes());
    out.extend_from_slice(&upgraded.flags.to_le_bytes());
    out.extend_from_slice(&(upgraded.members.len() as u32).to_le_bytes());
    for &guid in &upgraded.members {
        out.extend_from_slice(&guid.to_le_bytes());
    }
    out.extend_from_slice(&upgraded.tail);
    out
}

/// Extracts the 3-letter body shape (`"fit"`, `"fat"`, `"skn"`, or `"chd"`)
/// from a CAF everyday body appearance name (e.g. `"b002fafit_01"` -> `"fit"`).
fn body_outfit_shape(age: Age, body_appearance: &str) -> &'static str {
    match age {
        Age::Child => "chd",
        Age::Adult => match body_appearance
            .get(6..9)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("fat") => "fat",
            Some("skn") => "skn",
            _ => "fit",
        },
    }
}

/// Builds the 35-row `STR# 200` (`bodystring`) table for a CAF Sim before
/// [`refresh_outfits`] populates the nude/underwear/hands/gloves/high-fashion
/// rows (`[15..=22]`, `[27..=29]`, `[34]`).
fn build_initial_body_strings(
    spec: &SimSpec,
    include_fallback_defaults: bool,
    use_cd_typo_sleepwear: bool,
) -> Vec<String> {
    let g = spec.gender.code();
    let tone = spec.skin_tone.code();
    let shape = body_outfit_shape(spec.age, spec.body_appearance.trim());
    let mut rows = vec![String::new(); 35];

    rows[0] = spec.age.skeleton_name().to_owned();
    rows[1] = format!(
        "{},BODY={}",
        spec.body_appearance.trim(),
        spec.body_texture.trim()
    );
    rows[2] = format!(
        "{},HEAD-HEAD={}",
        spec.head_appearance.trim(),
        spec.head_texture.trim()
    );
    rows[3] = "HEAD".to_owned();
    rows[4] = "Top".to_owned();
    rows[5] = "R_HAND".to_owned();
    rows[6] = "Palm".to_owned();
    rows[12] = spec.gender.profile_name().to_owned();
    rows[13] = spec.age.age_string().to_owned();
    rows[14] = tone.to_owned();

    // Formal (row 30), swimwear (row 31), sleepwear (row 32), winterwear (row 33),
    // high-fashion (row 34). Matches Complete Collection `User00172.iff` (adult)
    // and `User00165.iff`..`User00171.iff` (children).
    match spec.age {
        Age::Adult => {
            rows[30] = format!("f100{g}a{shape}_original,BODY=f100{g}a{shape}{tone}_original");
            rows[31] = format!("s100{g}a{shape}_original,BODY=s100{g}a{shape}{tone}_original");
            rows[32] = format!("l100{g}a{shape}_original,BODY=l100{g}a{shape}{tone}_original");
            rows[33] = format!("w100{g}a{shape}_original,BODY=w100{g}a{shape}{tone}_original");
            // Row 34 is filled by `refresh_outfits` (0x409315 high-fashion selector).
        }
        Age::Child => {
            // Complete Collection ships `L100FCChddrk_orignal.bmp` (missing the
            // second 'i' in "original") for dark-skinned female child sleepwear.
            let sleep_suffix = if use_cd_typo_sleepwear
                && spec.gender == Gender::Female
                && spec.skin_tone == SkinTone::Dark
            {
                "orignal"
            } else {
                "original"
            };
            rows[30] = "ADDED".to_owned();
            rows[31] = format!("s100{g}c{shape}_original,BODY=s100{g}c{shape}{tone}_original");
            rows[32] =
                format!("l100{g}c{shape}_original,BODY=l100{g}c{shape}{tone}_{sleep_suffix}");
            rows[33] = format!("w100{g}c{shape}_original,BODY=w100{g}c{shape}{tone}_original");
            rows[34] = "ADDED".to_owned();
        }
    }

    if include_fallback_defaults {
        let hand_g = if spec.age == Age::Child { 'u' } else { g };
        let nude_g = if spec.age == Age::Child { 'u' } else { g };
        rows[15] = format!("n{nude_g}{shape}_01,BODY=n{nude_g}{shape}{tone}_01");
        rows[16] = match spec.age {
            Age::Adult => format!("n{nude_g}{shape}_01,BODY=u{g}{shape}{tone}_lguard01"),
            Age::Child => format!("n{nude_g}{shape}_01,BODY=u{g}{shape}{tone}_undies01"),
        };
        rows[17] = format!("H{hand_g}LO,HAND=huao{tone}");
        rows[18] = format!("H{hand_g}RO,HAND=huao{tone}");
        rows[19] = format!("H{hand_g}LP,HAND=huap{tone}");
        rows[20] = format!("H{hand_g}RP,HAND=huap{tone}");
        rows[21] = format!("H{hand_g}LC,HAND=huac{tone}");
        rows[22] = format!("H{hand_g}RC,HAND=huac{tone}");
        if spec.age == Age::Adult {
            rows[27] = format!("f{g}{shape}_01,BODY=f{g}{shape}{tone}_01");
        } else {
            rows[27] = ",BODY=".to_owned();
        }
    }
    rows
}

/// Synthesizes a Complete Collection 1.91 character IFF (`User%05d.iff`) in
/// memory by cloning `template` (`TemplatePerson.iff`, GUID `0x7fd96b54`),
/// patching `OBJD 128`, `CTSS 2000`, `STR# 200` (with [`refresh_outfits`] when
/// `wardrobe` is `Some`), and embedding `BMP_ 2002..=2007`.
pub fn synthesize_character_iff(
    template: &Iff,
    spec: &SimSpec,
    guid: u32,
    file_number: i32,
    language: u8,
    wardrobe: Option<&ImportWardrobe>,
) -> Result<Vec<u8>, CafError> {
    if guid == 0 || guid == TEMPLATE_PERSON_GUID {
        return Err(CafError::NoFreeGuid);
    }
    if !(0..CHARACTER_FILE_LIMIT).contains(&file_number) {
        return Err(CafError::NoFreeCharacterFile);
    }
    if !(1..=20).contains(&language) {
        return Err(CafError::InvalidText(format!(
            "language code {language} outside native 1..=20 range"
        )));
    }
    let first_name = spec.first_name.trim();
    if first_name.is_empty() {
        return Err(CafError::EmptyFirstName { member: 0 });
    }
    let raw_name = encode_for_language(first_name, language, "Sim first name")?;
    let raw_bio = encode_for_language(&spec.bio, language, "Sim bio")?;

    // Copy every live resource from TemplatePerson except deleted slots and old portraits.
    let mut chunks = Vec::new();
    let tags: BTreeSet<[u8; 4]> = template.chunks.iter().map(|c| c.tag).collect();
    for tag in tags {
        let live = template.resource_order(&tag)?;
        for chunk in live {
            if tag == *b"XXXX" || (tag == *b"BMP_" && (2002..=2007).contains(&chunk.id)) {
                continue;
            }
            chunks.push(ChunkData {
                tag,
                id: chunk.id,
                flags: chunk.flags,
                label: chunk.label.clone(),
                data: template.data(chunk).to_vec(),
            });
        }
    }

    // Locate and patch the single default-variant person OBJD.
    let mut objds = chunks
        .iter_mut()
        .filter(|chunk| chunk.tag == *b"OBJD" && chunk.flags >> 8 == 0);
    let definition = match (objds.next(), objds.next()) {
        (Some(def), None) => def,
        _ => {
            return Err(CafError::TemplateInvalid(
                "expected exactly one default-variant OBJD in TemplatePerson".into(),
            ));
        }
    };
    if definition.data.len() < 0x90 {
        return Err(CafError::TemplateInvalid(
            "TemplatePerson OBJD shorter than 0x90 bytes".into(),
        ));
    }
    let obj_type = u16::from_le_bytes(definition.data[0x12..0x14].try_into().unwrap());
    let tpl_guid = u32::from_le_bytes(definition.data[0x1c..0x20].try_into().unwrap());
    let body_str_id = u16::from_le_bytes(definition.data[0x26..0x28].try_into().unwrap());
    let catalog_id = u16::from_le_bytes(definition.data[0x52..0x54].try_into().unwrap());
    if obj_type != 2 || tpl_guid != TEMPLATE_PERSON_GUID {
        return Err(CafError::TemplateInvalid(format!(
            "TemplatePerson OBJD type={obj_type} guid={tpl_guid:#010x} mismatch"
        )));
    }
    if body_str_id != 200 {
        return Err(CafError::TemplateInvalid(format!(
            "TemplatePerson OBJD body string table is {body_str_id}, expected 200"
        )));
    }
    definition.data[0x1c..0x20].copy_from_slice(&guid.to_le_bytes());
    definition.data[0x8c..0x90].copy_from_slice(&TEMPLATE_PERSON_GUID.to_le_bytes());
    let mut objd_label = format!("user{file_number:05} - ").into_bytes();
    objd_label.extend_from_slice(&raw_name);
    objd_label.truncate(63);
    definition.label = decode_name(&objd_label);

    // Build and replace STR# 200 (`bodystring`).
    let write_body_strings =
        |chunks: &mut Vec<ChunkData>, use_cd_typo: bool| -> Result<(), CafError> {
            let body_rows = build_initial_body_strings(spec, wardrobe.is_none(), use_cd_typo);
            let mut encoded_body_rows = Vec::with_capacity(body_rows.len());
            for row in &body_rows {
                encoded_body_rows.push(encode_w1252(row, "STR# 200 row")?);
            }
            let str200_data = encode_localized_strings(
                encoded_body_rows
                    .iter()
                    .map(|text| (DEFAULT_LANGUAGE, text.as_slice(), &[][..])),
            )?;
            upsert_chunk(
                chunks,
                ChunkData {
                    tag: *b"STR#",
                    id: 200,
                    flags: CHUNK_CONVERTED,
                    label: "bodystring".to_owned(),
                    data: str200_data,
                },
            );
            Ok(())
        };
    write_body_strings(&mut chunks, false)?;

    if let Some(wardrobe) = wardrobe
        && let Err(err) = refresh_outfits(&mut chunks, wardrobe)
    {
        if spec.age == Age::Child
            && spec.gender == Gender::Female
            && spec.skin_tone == SkinTone::Dark
        {
            write_body_strings(&mut chunks, true)?;
            refresh_outfits(&mut chunks, wardrobe)?;
        } else {
            return Err(err.into());
        }
    }

    // Build and replace CTSS (typically 2000) with [first_name, bio] in `language`.
    chunks.retain(|chunk| {
        !(chunk.tag == *b"CATS" && chunk.id == catalog_id && chunk.flags >> 8 == 0)
    });
    let ctss_data = encode_localized_strings([
        (language, raw_name.as_slice(), &[][..]),
        (language, raw_bio.as_slice(), &[][..]),
    ])?;
    upsert_chunk(
        &mut chunks,
        ChunkData {
            tag: *b"CTSS",
            id: catalog_id,
            flags: CHUNK_CONVERTED,
            label: String::new(),
            data: ctss_data,
        },
    );

    // Embed all six 24-bit Windows BMP portraits (BMP_ 2002..=2007).
    let fallback_portraits;
    let portraits = match &spec.portraits {
        Some(provided) => provided,
        None => {
            fallback_portraits = PortraitBitmaps::placeholder();
            &fallback_portraits
        }
    };
    for kind in PortraitKind::ALL {
        upsert_chunk(
            &mut chunks,
            ChunkData {
                tag: *b"BMP_",
                id: kind.chunk_id(),
                flags: CHUNK_CONVERTED,
                label: kind.label().to_owned(),
                data: portraits.chunk_bytes(kind).to_vec(),
            },
        );
    }

    Ok(write_iff(&chunks)?)
}

pub(super) fn upsert_chunk(chunks: &mut Vec<ChunkData>, replacement: ChunkData) {
    if let Some(existing) = chunks.iter_mut().find(|chunk| {
        chunk.tag == replacement.tag && chunk.id == replacement.id && chunk.flags >> 8 == 0
    }) {
        *existing = replacement;
    } else {
        chunks.push(replacement);
    }
}

/// Synthesizes a Complete Collection 1.91 `NBRS` [`Neighbor`] record for a
/// freshly created CAF Sim, matching `01-after-create/Neighborhood.iff`
/// slot 464 (`user00172`):
///
/// - `version = 10`, `version_extra = Some(9)`, `person_mode = 9`
/// - 15 default interests drawn via [`Draws::default_traits`] (`0x459a9c`)
/// - 5 personality words (`[7, 6, 3, 5, 2]`) scaled `0..=10 -> 0..=1000`
/// - `age` (`[58]`), `skin` (`[60]`), `family` (`[61]`), `gender` (`[65]`)
/// - Child school career `-1` (`[56]`) and starting grade `4` (`[57]`)
/// - `zodiac` word (`[70]`) left `0` (computed on demand via `0x4841fc`, not
///   persisted in `NBRS`)
#[must_use]
pub fn synthesize_neighbor(
    spec: &SimSpec,
    id: i16,
    guid: u32,
    file_number: i32,
    family_id: u16,
    rng: &mut CrtRng,
) -> Neighbor {
    let mut person_data = vec![0i16; PERSON_WORDS];
    let mut draws = Draws {
        stream: rng,
        count: 0,
    };
    for (word, value) in draws.default_traits() {
        person_data[word] = value;
    }
    for (word, value) in spec.personality.to_nbrs_words() {
        person_data[word] = value;
    }
    person_data[person_word::AGE] = spec.age.age_years();
    person_data[person_word::SKIN] = spec.skin_tone.nbrs_index();
    person_data[person_word::FAMILY] = family_id as i16;
    person_data[person_word::GENDER] = spec.gender.nbrs_value();
    if spec.age == Age::Child {
        person_data[person_word::JOB] = CHILD_SCHOOL_CAREER;
        person_data[person_word::JOB_LEVEL_OR_GRADE] = CHILD_START_GRADE;
    }

    Neighbor {
        version: 10,
        version_extra: Some(SAVED_REVISION),
        name: format!("user{file_number:05}"),
        unknown_zero: 0,
        person_mode: SAVED_REVISION,
        person_data,
        id,
        guid,
        unknown_negative: -1,
        relationships: Vec::new(),
    }
}
