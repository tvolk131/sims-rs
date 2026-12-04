//! Labels, finding resources in a file, type attributes, definition words, string tables and native portrait bitmaps.

use super::*;

/// The file the default button labels come from (0x435fee, 0x43600a):
/// its STR# 142.
pub const LABEL_FILE: &str = "GameData/UIText.iff";

/// Whether the default button labels a dialog may show hold no `$`
/// ([`Program::labels_hold_no_token`]), for the install at `root`. They
/// come from the `UIText` resource set of `GameData`, which the composite
/// opener makes as it makes `Work`'s (`career_texts_end_with_pool`), so this is
/// false unless that directory holds exactly one entry or archive member
/// named `UIText` with any extension (a `.dir` that is not a directory
/// included, as there), the file [`LABEL_FILE`], and every
/// string table of ID 142 in it (STR#, and CST, which the loader falls
/// back to, 0x4702c7) holds no `$` byte, deleted chunks included.
pub fn labels_hold_no_token(root: &Path) -> Result<bool> {
    const LABELS: u16 = 142;
    let Some(directory) = find(root, "GameData") else {
        return Ok(false);
    };
    match resource_set(&directory, "UIText")? {
        Some(set) if set.len() == 1 => {}
        _ => return Ok(false),
    }
    let path = match find(root, LABEL_FILE) {
        Some(path) if path.is_file() => path,
        _ => return Ok(false),
    };
    let bytes = std::fs::read(&path).map_err(|source| sims_content::Error::Io {
        path: path.clone(),
        source,
    })?;
    let location = path.display().to_string();
    let iff = Iff::parse(bytes).map_err(|e| sims_content::Error::format(&location, e))?;
    if !strings_read_as_ported(&iff, Some(LABELS)) {
        return Ok(false);
    }
    Ok(!iff.chunks.iter().any(|chunk| {
        matches!(&chunk.tag, b"STR#" | b"\0CST")
            && chunk.id == LABELS
            && iff.data(chunk).contains(&b'$')
    }))
}

/// Whether the loader reads every string table (STR#) resource of `iff`
/// (or only that of ID `only`) within its bytes, so that a check of them
/// for a `$` byte holds: the resource map matches the chunks (0x41bfdd to
/// 0x41c032), and each table is of a layout the loader reads as ported
/// ([`unported_strings`], with the flags the map states), parses, and is
/// not one the loader reads again for English ([`english_fallback`]). A
/// table it reads otherwise may be read past its end, or have a string's
/// bytes read as entries.
pub(super) fn strings_read_as_ported(iff: &Iff, only: Option<u16>) -> bool {
    iff.map_error().is_none()
        && iff
            .all(b"STR#")
            .filter(|chunk| only.is_none_or(|id| chunk.id == id))
            .all(|chunk| {
                let data = iff.data(chunk);
                unported_strings(iff.resource_flags(chunk), data).is_none()
                    && sims_formats::strings::StringTable::parse(data)
                        .is_ok_and(|table| !english_fallback(&table.entries))
            })
}

/// `relative` (`/`-separated) under `root`, each component matched
/// exactly or else ignoring ASCII case, as Windows does (the first match in
/// name order); None when one is absent.
pub(super) fn find(root: &Path, relative: &str) -> Option<std::path::PathBuf> {
    let mut path = root.to_path_buf();
    for component in relative.split('/') {
        let exact = path.join(component);
        if exact.symlink_metadata().is_ok() {
            path = exact;
            continue;
        }
        // Sorted below.
        #[allow(clippy::disallowed_methods)]
        let mut names: Vec<_> = std::fs::read_dir(&path)
            .ok()?
            .filter_map(|entry| entry.ok().map(|entry| entry.file_name()))
            .collect();
        names.sort();
        let name = names.into_iter().find(|name| {
            name.to_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(component))
        })?;
        path.push(name);
    }
    Some(path)
}

/// The names of the entries of `directory`, and of the members the
/// archives (FAR: an entry not a directory whose name ends in `far`) in it
/// place there, whose name up to
/// its first `.` is `stem`, ignoring ASCII case: whatever a resource set
/// of that name there could be made of. None when an archive there cannot
/// be read or has members the index leaves out
/// ([`sims_content::far_members`]), which may be any.
pub(super) fn resource_set(directory: &Path, stem: &str) -> Result<Option<Vec<String>>> {
    let named = |name: &str| {
        name.split('.')
            .next()
            .is_some_and(|first| first.eq_ignore_ascii_case(stem))
    };
    let io = |source| sims_content::Error::Io {
        path: directory.to_path_buf(),
        source,
    };
    // Sorted below.
    #[allow(clippy::disallowed_methods)]
    let mut entries: Vec<_> = std::fs::read_dir(directory)
        .map_err(io)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<_>>()
        .map_err(io)?;
    entries.sort();
    let mut set = Vec::new();
    for path in entries {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if named(&name) {
            set.push(name.clone());
        }
        // The original takes an entry that is not a directory (0x5ba7d4
        // to 0x5ba7d9) whose name ends in the letters `far`, with or
        // without a dot, as an archive (0x5ba86d to 0x5ba8a7), as the
        // index does, and tries to mount it (0x5ba8d6). A metadata failure
        // (a dangling link, say) or a non-regular entry (a named pipe,
        // whose open would block) fails closed without opening it; a
        // regular file that `far_members` cannot open, read, or parse
        // fails closed too.
        let archive = name.len() >= 3
            && name.is_char_boundary(name.len() - 3)
            && name[name.len() - 3..].eq_ignore_ascii_case("far");
        if archive {
            let Ok(meta) = std::fs::metadata(&path) else {
                return Ok(None);
            };
            if meta.is_dir() {
                continue;
            }
            if !meta.is_file() {
                return Ok(None);
            }
            let Ok((members, skipped)) = sims_content::far_members(&path) else {
                return Ok(None);
            };
            if !skipped.is_empty() {
                return Ok(None);
            }
            // A member whose name holds a path is placed in a
            // subdirectory (0x5b9dbc, `/` read as `\\`, 0x5b96c8), not here.
            for member in members {
                if !member.name.contains(['\\', '/']) && named(&member.name) {
                    set.push(member.name);
                }
            }
        }
    }
    Ok(Some(set))
}

/// The type attribute record registering a definition makes, if any
/// ([`Program::type_attributes`]).
pub(crate) fn type_attribute_record(
    guid: u32,
    words: &[i16; DEFINITION_WORDS],
) -> Result<Option<TypeAttributes>> {
    let count = words[90];
    if count == 0 {
        return Ok(None);
    }
    if words[91] & 2 != 0 {
        return Err(Error::Unsupported(format!(
            "GUID 0x{guid:08X} resets its type attributes for each lot"
        )));
    }
    let count = usize::try_from(count).ok().filter(|&n| n < 32000);
    Ok(Some(TypeAttributes {
        guid,
        values: vec![0; count.unwrap_or(0)],
    }))
}

/// An OBJD's words as the original holds them. Registration (0x43ba52)
/// normalizes the resource with 0x431759 before reading any field
/// (legacy-final:crates/sims-sim/src/object_catalog/definition.rs:9): versions
/// 136 and 137 become 138, and if such a record is shorter than 216 bytes
/// and odd, its last byte is cleared. Every version is then cut or
/// zero-padded to 216 bytes, so all 108 words read, whatever the payload's
/// length.
pub(crate) fn definition_words(data: &[u8]) -> sims_formats::Result<[i16; DEFINITION_WORDS]> {
    let version = data
        .first_chunk::<4>()
        .map(|&b| u32::from_le_bytes(b))
        .ok_or_else(|| sims_formats::Error::new(0, "OBJD version absent"))?;
    let mut bytes = data.to_vec();
    if matches!(version, 136 | 137) {
        bytes[..4].copy_from_slice(&138u32.to_le_bytes());
        if bytes.len() < DEFINITION_WORDS * 2
            && !bytes.len().is_multiple_of(2)
            && let Some(last) = bytes.last_mut()
        {
            *last = 0;
        }
    }
    bytes.resize(DEFINITION_WORDS * 2, 0);
    let mut words = [0; DEFINITION_WORDS];
    for (word, pair) in words.iter_mut().zip(bytes.as_chunks::<2>().0) {
        *word = i16::from_le_bytes(*pair);
    }
    Ok(words)
}

/// A library's string table. One the reader here refuses is read as the
/// original's string loader reads it (0x46feac), in its resource's byte
/// order (`flags`): a big-endian version -1 table, say. Tables the reader
/// takes are kept as read, so the linked strings do not change.
pub(super) fn string_table(
    data: &[u8],
    flags: u16,
) -> sims_formats::Result<sims_formats::strings::StringTable> {
    use sims_formats::strings::StringTable;
    StringTable::parse(data).or_else(|_| StringTable::parse_chunk(data, flags))
}

/// Whether a raw `BMP_` 2002 resource decodes cleanly through the original's
/// portrait bitmap reader (`0x4dece6` → `0x4ded4a..0x4df13d`).
///
/// Unlike `sims_formats::bitmap::bmp`, the original decoder does not reject
/// uncompressed 32-bit BMPs: `0x4ded62..0x4dedc9` checks only `"BM"`, non-zero
/// dimensions, and an optional `<= 256`-entry palette (where `used == 0` computes
/// `1u32.wrapping_shl((planes * bpp) as u32)`, matching x86 `shl eax, cl` at
/// `0x4dedb7`), and `0x4def5b..0x4df122` decodes RLE8 (`compression == 1`),
/// 8-bit plain (`bpp == 8`), or 3-bytes-per-pixel rows padded by `width & 3`
/// (`0x4df06a..0x4df11c`, which accepts 24-bit and 32-bit uncompressed BMPs).
pub(super) fn is_native_portrait_bmp(data: &[u8]) -> bool {
    const MAX_PIXELS: u64 = 4096 * 4096;
    if data.len() < 54 || &data[0..2] != b"BM" {
        return false;
    }
    let offset = u32::from_le_bytes(data[10..14].try_into().unwrap()) as usize;
    let width = i32::from_le_bytes(data[18..22].try_into().unwrap());
    let raw_height = i32::from_le_bytes(data[22..26].try_into().unwrap());
    if width <= 0 || raw_height == 0 || raw_height == i32::MIN {
        return false;
    }
    let w = width as usize;
    let h = raw_height.unsigned_abs() as usize;
    if (w as u64).saturating_mul(h as u64) > MAX_PIXELS {
        return false;
    }
    let planes = u16::from_le_bytes(data[26..28].try_into().unwrap());
    let bpp = u16::from_le_bytes(data[28..30].try_into().unwrap());
    let compression = u32::from_le_bytes(data[30..34].try_into().unwrap());
    let used_raw = u32::from_le_bytes(data[46..50].try_into().unwrap());
    let used = if used_raw != 0 {
        used_raw
    } else {
        1u32.wrapping_shl(u32::from(planes.wrapping_mul(bpp)))
    };
    // 0x4dee73..0x4deea6 / 0x4deec1..0x4deef3 read only the 3 BGR bytes of
    // each palette entry (advancing by 4 between entries), so the final
    // entry's 4th reserved byte is never read (`54 + (used - 1) * 4 + 3`).
    if (1..=256).contains(&used) {
        let Some(pal_end) = (used as usize - 1)
            .checked_mul(4)
            .and_then(|n| 57usize.checked_add(n))
        else {
            return false;
        };
        if pal_end > data.len() {
            return false;
        }
    }
    let Some(body) = data.get(offset..) else {
        return false;
    };
    if compression == 1 {
        // 0x4def0c..0x4df014 decodes RLE8 directly into a linear 16-bit
        // DirectDraw surface (`ebx = lPitch >> 1`, DWORD-aligned so
        // `pitch = (w + 1) & !1`; `row_step = +pitch` for top-down,
        // `-pitch` for bottom-up, starting at row `0` or `h - 1`). Runs
        // advance `edx` linearly without checking logical row width, so a run
        // that crosses a scanline or fills row padding still succeeds whenever
        // every written pixel stays within `[0, pitch * h)`.
        let Some(pitch) = w.checked_add(1).map(|n| n & !1) else {
            return false;
        };
        let Some(total) = pitch.checked_mul(h).and_then(|n| isize::try_from(n).ok()) else {
            return false;
        };
        let Ok(pitch_isize) = isize::try_from(pitch) else {
            return false;
        };
        let top_down = raw_height < 0;
        let row_step = if top_down { pitch_isize } else { -pitch_isize };
        let mut row_start = if top_down {
            0
        } else {
            (h as isize - 1) * pitch_isize
        };
        let mut cursor = row_start;
        let mut pos = 0usize;
        while pos + 2 <= body.len() {
            let count = usize::from(body[pos]);
            let val = body[pos + 1];
            pos += 2;
            if count > 0 {
                let n = count as isize;
                if cursor < 0 || cursor.checked_add(n).is_none_or(|end| end > total) {
                    return false;
                }
                cursor += n;
            } else {
                match val {
                    // 0x4def84 (EOL) and 0x4def97..0x4defab (delta) only adjust
                    // the cursor without writing pixels, so an extra EOL or a
                    // delta past row width before `00 01` (EOF) succeeds at
                    // 0x4df122 as long as no subsequent run writes out of bounds.
                    0 => {
                        row_start = row_start.saturating_add(row_step);
                        cursor = row_start;
                    }
                    1 => return true,
                    2 => {
                        if pos + 2 > body.len() {
                            return false;
                        }
                        let dx = isize::from(body[pos]);
                        let dy = isize::from(body[pos + 1]);
                        pos += 2;
                        let dy_off = dy.saturating_mul(row_step);
                        row_start = row_start.saturating_add(dy_off);
                        cursor = cursor.saturating_add(dx).saturating_add(dy_off);
                    }
                    n => {
                        let n = usize::from(n);
                        let n_isize = n as isize;
                        if cursor < 0 || cursor.checked_add(n_isize).is_none_or(|end| end > total) {
                            return false;
                        }
                        let advance = n + (n & 1);
                        if pos.checked_add(advance).is_none_or(|end| end > body.len()) {
                            return false;
                        }
                        pos += advance;
                        cursor += n_isize;
                    }
                }
            }
        }
        false
    } else if bpp == 8 {
        // 0x4df050..0x4df063 advances `esi` past the final row's padding and
        // immediately exits without dereferencing those padding bytes.
        let Some(stride) = w.checked_add(3).map(|n| n & !3) else {
            return false;
        };
        stride
            .checked_mul(h - 1)
            .and_then(|n| n.checked_add(w))
            .is_some_and(|need| need <= body.len())
    } else {
        // 0x4df10e..0x4df122 advances `esi` past `width & 3` on the final row
        // and immediately exits without reading the unused trailing padding.
        let Some(pixel_bytes) = w.checked_mul(3) else {
            return false;
        };
        let Some(row_bytes) = pixel_bytes.checked_add(w & 3) else {
            return false;
        };
        row_bytes
            .checked_mul(h - 1)
            .and_then(|n| n.checked_add(pixel_bytes))
            .is_some_and(|need| need <= body.len())
    }
}
