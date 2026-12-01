//! Household and neighborhood HTML web-page exporter (`PlayOptions::export_html`,
//! Complete Collection 1.91 `opt+5`, `0x4e6304` / `0x4e6308` -> `0x4f2880` /
//! `0x4e18b5` -> `0x4e2e4c` -> `0x4dcaf0` / `0x4dde45` / `0x4dd83c`).
//!
//! When the player has **Export HTML** enabled and saves a local residential
//! lot (or evicts a household, `0x4e29c8` -> `0x4e18b5`), writes the
//! household's HTML summary pages (`familyhome.html`, `house.html` when
//! occupied, `familymember1.html`..`familymemberN.html`, optional
//! `scrapbook1.html`) and refreshes the neighborhood directory (`index.html`,
//! plus `neighborhood.html` / `family{n}.html` when read-only templates are
//! present) under an explicitly configured writable directory (never inside
//! `$SIMS_INSTALL`).
//!
//! If read-only `UserData/Web Templates/` files are present in the install,
//! native `^^^^sims_*^^^^` tokens (`0x6c7e3c..0x6c8bb4`) are substituted with
//! HTML-escaped values (and any remaining unmatched `^^^^sims_*^^^^`
//! placeholders are stripped cleanly); otherwise clean, self-contained UTF-8
//! HTML5 pages are generated.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Maximum template file size accepted from read-only install templates (1 MiB).
const MAX_TEMPLATE_BYTES: u64 = 1024 * 1024;
/// Maximum length of a sanitized path segment.
const MAX_COMPONENT_LEN: usize = 64;

/// Whether `family_id` is an ordinary player household eligible for HTML export.
///
/// Mirrors `0x4e2efe..0x4e2f48` (`cmp eax, 0xbc2; jl`), which skips
/// unoccupied/null (`0`) and system/NPC families (`2000`, `3000..=3009`,
/// `4000`, `5000`, `5500`, `6000`).
pub fn is_exportable_family_id(family_id: u16) -> bool {
    !matches!(
        family_id,
        0 | 2000 | 3000..=3009 | 4000 | 5000 | 5500 | 6000
    )
}

/// Escapes HTML special characters (`&`, `<`, `>`, `"`, `'`) so arbitrary
/// family names, biographies, lot descriptions, and album captions cannot
/// inject markup or break attributes.
pub fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\0' => {}
            _ => out.push(ch),
        }
    }
    out
}

/// Converts `raw` into a safe single directory/file name segment:
/// - retains only ASCII alphanumeric, `_`, and `-` (collapsing spaces into `_`),
/// - strips path separators, dots, NULs, and control characters,
/// - avoids reserved Windows device names (`CON`, `PRN`, `AUX`, `NUL`,
///   `COM1..=9`, `LPT1..=9`),
/// - caps length to [`MAX_COMPONENT_LEN`], and
/// - falls back to `fallback` if nothing usable remains.
pub fn sanitize_path_component(raw: &str, fallback: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_COMPONENT_LEN));
    let mut last_underscore = false;
    for ch in raw.chars() {
        if out.len() >= MAX_COMPONENT_LEN {
            break;
        }
        if ch.is_ascii_alphanumeric() || ch == '-' {
            out.push(ch);
            last_underscore = false;
        } else if (ch == '_' || ch.is_ascii_whitespace()) && !out.is_empty() && !last_underscore {
            out.push('_');
            last_underscore = true;
        }
    }
    while out.ends_with('_') || out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() || is_reserved_windows_name(&out) {
        let fb = fallback
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .take(MAX_COMPONENT_LEN)
            .collect::<String>();
        if fb.is_empty() || is_reserved_windows_name(&fb) {
            return "Family".to_owned();
        }
        return fb;
    }
    out
}

fn is_reserved_windows_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Computes the deterministic relative folder name for a household:
/// - Occupied (`house > 0`, `0x4dcaf0`): `<SanitizedName>_<house>_Sim_Lane`
/// - Houseless (`house == 0`, `0x4ddf68..0x4ddfe8`): `<SanitizedName>`
pub fn family_folder_name(family_name: &str, family_id: u16, house: u32) -> String {
    let base = sanitize_path_component(family_name, &format!("Family{family_id}"));
    if house > 0 {
        format!("{base}_{house}_Sim_Lane")
    } else {
        base
    }
}

/// One household member exported to `familymember{1..=N}.html`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyMemberExport {
    pub guid: u32,
    pub name: String,
    pub bio: String,
    pub is_child: bool,
    pub is_pet: bool,
    pub skills: [(String, u8); 6],
    /// Personality traits in native order (`Neat`, `Outgoing`, `Active`, `Playful`, `Nice`), `0..=10`.
    pub personality: [u8; 5],
}

/// One photo-album entry exported to `scrapbook1.html`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrapbookEntryExport {
    pub title: String,
    pub caption: String,
    pub sim_day: Option<u32>,
}

/// Household snapshot exported by `0x4e2e4c` -> `0x4dcaf0` / `0x4dde45`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyExport {
    pub family_id: u16,
    pub family_name: String,
    pub house: u32,
    pub lot_address: String,
    pub lot_name: String,
    pub lot_description: String,
    pub funds: i32,
    pub house_value: i32,
    pub net_worth: i32,
    pub days_existed: u32,
    pub friends: u32,
    pub magic_tokens: i32,
    pub members: Vec<FamilyMemberExport>,
    pub scrapbook: Vec<ScrapbookEntryExport>,
}

/// Summary row for one family in the neighborhood directory (`0x4dd83c`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeighborhoodFamilySummary {
    pub family_id: u16,
    pub family_name: String,
    pub house: u32,
    pub lot_address: String,
    pub member_count: usize,
    pub net_worth: i32,
}

/// Neighborhood directory snapshot exported to `index.html` (`0x4dd83c`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeighborhoodExport {
    pub neighborhood_id: String,
    pub slot: u8,
    pub families: Vec<NeighborhoodFamilySummary>,
}

/// Files written by [`export_family_and_neighborhood`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportReport {
    pub neighborhood_dir: PathBuf,
    pub index_path: PathBuf,
    pub family_dir: Option<PathBuf>,
    pub written_files: Vec<PathBuf>,
}

/// Checks whether `candidate` resolves inside or equal to `forbidden_root`
/// (walking up to the nearest existing ancestor when `candidate` does not yet
/// exist on disk).
pub fn is_inside_root(candidate: &Path, forbidden_root: &Path) -> bool {
    let Ok(canon_forbidden) = fs::canonicalize(forbidden_root) else {
        return false;
    };
    let mut probe = candidate;
    loop {
        if let Ok(canon) = fs::canonicalize(probe) {
            return canon.starts_with(&canon_forbidden);
        }
        let Some(parent) = probe.parent() else {
            return false;
        };
        if parent.as_os_str().is_empty() {
            return false;
        }
        probe = parent;
    }
}

/// Exports the household pages (when `family` is `Some` and has an exportable
/// family ID) and refreshes the neighborhood directory `index.html` under
/// `export_root/<sanitized_neighborhood_id>/`.
///
/// Security & containment guarantees:
/// - Refuses to write inside `forbidden_install_root` (when supplied).
/// - Rejects symlinks at `export_root`, `neighborhood_dir`, `family_dir`, and
///   every output file, verifying canonical containment within `export_root`.
/// - Reads optional `templates_dir` strictly read-only, rejecting symlinked
///   template directories/files and canonical escapes outside `templates_dir`.
/// - HTML-escapes all user-supplied strings and strips any unmatched
///   `^^^^sims_*^^^^` placeholders in template mode.
pub fn export_family_and_neighborhood(
    export_root: &Path,
    forbidden_install_root: Option<&Path>,
    templates_dir: Option<&Path>,
    family: Option<&FamilyExport>,
    neighborhood: &NeighborhoodExport,
) -> Result<ExportReport, String> {
    if let Some(install_root) = forbidden_install_root
        && is_inside_root(export_root, install_root)
    {
        return Err(format!(
            "refusing to export HTML inside install directory {}",
            install_root.display()
        ));
    }

    let canon_root = ensure_safe_root_dir(export_root)?;
    if let Some(install_root) = forbidden_install_root
        && let Ok(canon_install) = fs::canonicalize(install_root)
        && canon_root.starts_with(&canon_install)
    {
        return Err(format!(
            "refusing to export HTML inside install directory {}",
            install_root.display()
        ));
    }

    let nh_segment = sanitize_path_component(
        &neighborhood.neighborhood_id,
        &format!("UserData{}", neighborhood.slot.max(1)),
    );
    let neighborhood_dir = ensure_safe_child_dir(&canon_root, &nh_segment)?;

    let safe_templates = templates_dir.and_then(canonicalize_safe_template_root);

    let mut written_files = Vec::new();
    let mut family_dir_out = None;

    if let Some(fam) = family
        && is_exportable_family_id(fam.family_id)
    {
        let folder = family_folder_name(&fam.family_name, fam.family_id, fam.house);
        let family_dir = ensure_safe_child_dir(&neighborhood_dir, &folder)?;

        let house_tpl_dir = safe_templates.as_deref().and_then(|root| {
            if fam.house > 0 {
                find_safe_child_dir(root, &format!("{}_Sim_Lane", fam.house))
                    .or_else(|| find_safe_child_dir(root, "1_Sim_Lane"))
            } else {
                find_safe_child_dir(root, "0_Sim_Lane")
                    .or_else(|| find_safe_child_dir(root, "1_Sim_Lane"))
            }
        });

        let common_tokens = family_tokens(fam, neighborhood);

        // Optional stylesheet copy from read-only templates.
        if let (Some(tpl_root), Some(tpl_dir)) =
            (safe_templates.as_deref(), house_tpl_dir.as_deref())
            && let Some(css) = read_safe_template_file(tpl_root, tpl_dir, "thesims.css")
        {
            let css_path = family_dir.join("thesims.css");
            write_file_safe(&family_dir, &css_path, css.as_bytes())?;
            written_files.push(css_path);
        }

        // `familyhome.html`
        let home_html = safe_templates
            .as_deref()
            .zip(house_tpl_dir.as_deref())
            .and_then(|(root, dir)| read_safe_template_file(root, dir, "familyhome.html"))
            .map(|tpl| apply_template_tokens(&tpl, &common_tokens, true))
            .unwrap_or_else(|| render_family_home_html(fam, neighborhood));
        let home_path = family_dir.join("familyhome.html");
        write_file_safe(&family_dir, &home_path, home_html.as_bytes())?;
        written_files.push(home_path);

        // `house.html` (occupied families, `0x4dcaf0`)
        if fam.house > 0 {
            let house_html = safe_templates
                .as_deref()
                .zip(house_tpl_dir.as_deref())
                .and_then(|(root, dir)| read_safe_template_file(root, dir, "house.html"))
                .map(|tpl| apply_template_tokens(&tpl, &common_tokens, true))
                .unwrap_or_else(|| render_house_html(fam));
            let house_path = family_dir.join("house.html");
            write_file_safe(&family_dir, &house_path, house_html.as_bytes())?;
            written_files.push(house_path);
        }

        // `familymember1.html`..`familymemberN.html` (1-based, matching `0x6c800c`/`0x6c848c`)
        let member_tpl = safe_templates
            .as_deref()
            .zip(house_tpl_dir.as_deref())
            .and_then(|(root, dir)| read_safe_template_file(root, dir, "familymemberX.html"));
        for (idx, member) in fam.members.iter().enumerate() {
            let num = idx + 1;
            let member_html = member_tpl
                .as_deref()
                .map(|tpl| {
                    let mut tokens = common_tokens.clone();
                    insert_member_tokens(&mut tokens, member, num);
                    apply_template_tokens(tpl, &tokens, true)
                })
                .unwrap_or_else(|| render_member_html(fam, member, num));
            let member_path = family_dir.join(format!("familymember{num}.html"));
            write_file_safe(&family_dir, &member_path, member_html.as_bytes())?;
            written_files.push(member_path);
        }

        // `scrapbook1.html` (1-based, matching `0x6c8454` / `0x6c8464`)
        if !fam.scrapbook.is_empty() {
            let scrap_html = safe_templates
                .as_deref()
                .zip(house_tpl_dir.as_deref())
                .and_then(|(root, dir)| read_safe_template_file(root, dir, "scrapbookX.html"))
                .map(|tpl| {
                    let mut tokens = common_tokens.clone();
                    insert_scrapbook_tokens(&mut tokens, &fam.scrapbook);
                    apply_template_tokens(&tpl, &tokens, true)
                })
                .unwrap_or_else(|| render_scrapbook_html(fam));
            let scrap_path = family_dir.join("scrapbook1.html");
            write_file_safe(&family_dir, &scrap_path, scrap_html.as_bytes())?;
            written_files.push(scrap_path);
        }

        family_dir_out = Some(family_dir);
    }

    // Optional native `neighborhood.html` and `family{n}.html` (`0x4db210`, `0x4dd83c`)
    if let Some(tpl_root) = safe_templates.as_deref() {
        let nbhd_tokens = neighborhood_tokens(&neighborhood_dir, neighborhood);
        if let Some(nbhd_tpl) = read_safe_template_file(tpl_root, tpl_root, "neighborhood.html") {
            let rendered = apply_template_tokens(&nbhd_tpl, &nbhd_tokens, true);
            let nbhd_path = neighborhood_dir.join("neighborhood.html");
            write_file_safe(&neighborhood_dir, &nbhd_path, rendered.as_bytes())?;
            written_files.push(nbhd_path);
        }
        if let Some(fam_x_tpl) = read_safe_template_file(tpl_root, tpl_root, "familyX.html") {
            let exported = exported_summaries(&neighborhood_dir, neighborhood);
            for (idx, fam) in exported.iter().enumerate() {
                let mut tokens = nbhd_tokens.clone();
                insert_neighborhood_family_x_tokens(&mut tokens, fam);
                let rendered = apply_template_tokens(&fam_x_tpl, &tokens, true);
                let out_path = neighborhood_dir.join(format!("family{}.html", idx + 1));
                write_file_safe(&neighborhood_dir, &out_path, rendered.as_bytes())?;
                written_files.push(out_path);
            }
        }
    }

    // Self-contained neighborhood directory `index.html` (links only families
    // whose exported `familyhome.html` actually exists on disk, never dead links).
    let index_html = render_neighborhood_index_html(&neighborhood_dir, neighborhood);
    let index_path = neighborhood_dir.join("index.html");
    write_file_safe(&neighborhood_dir, &index_path, index_html.as_bytes())?;
    written_files.push(index_path.clone());

    Ok(ExportReport {
        neighborhood_dir,
        index_path,
        family_dir: family_dir_out,
        written_files,
    })
}

/// Ensures `export_root` exists as a non-symlink directory and returns its
/// canonical path.
fn ensure_safe_root_dir(export_root: &Path) -> Result<PathBuf, String> {
    match fs::symlink_metadata(export_root) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(format!(
                    "export root is not a regular directory: {}",
                    export_root.display()
                ));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(export_root)
                .map_err(|e| format!("create {}: {e}", export_root.display()))?;
            let meta = fs::symlink_metadata(export_root)
                .map_err(|e| format!("stat {}: {e}", export_root.display()))?;
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(format!(
                    "export root is not a regular directory: {}",
                    export_root.display()
                ));
            }
        }
        Err(err) => return Err(format!("stat {}: {err}", export_root.display())),
    }
    fs::canonicalize(export_root)
        .map_err(|e| format!("canonicalize {}: {e}", export_root.display()))
}

/// Creates or verifies a single non-symlink child directory inside a canonical
/// `parent` directory and asserts canonical containment.
fn ensure_safe_child_dir(canon_parent: &Path, segment: &str) -> Result<PathBuf, String> {
    let child = canon_parent.join(segment);
    if child.parent() != Some(canon_parent) {
        return Err(format!(
            "refusing to create directory outside export root: {}",
            child.display()
        ));
    }
    match fs::symlink_metadata(&child) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(format!(
                    "refusing to write through non-directory or symlink: {}",
                    child.display()
                ));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(&child).map_err(|e| format!("create {}: {e}", child.display()))?;
        }
        Err(err) => return Err(format!("stat {}: {err}", child.display())),
    }
    let canon_child =
        fs::canonicalize(&child).map_err(|e| format!("canonicalize {}: {e}", child.display()))?;
    if !canon_child.starts_with(canon_parent) {
        return Err(format!(
            "directory escaped export root: {}",
            canon_child.display()
        ));
    }
    Ok(canon_child)
}

/// Writes `bytes` atomically to `path` inside a canonical directory `canon_dir`,
/// refusing to follow or overwrite symlinks or escape `canon_dir`.
fn write_file_safe(canon_dir: &Path, path: &Path, bytes: &[u8]) -> Result<(), String> {
    if path.parent() != Some(canon_dir) {
        return Err(format!(
            "refusing to write outside export directory: {}",
            path.display()
        ));
    }
    if let Ok(meta) = fs::symlink_metadata(path)
        && (meta.file_type().is_symlink() || !meta.file_type().is_file())
    {
        return Err(format!(
            "refusing to overwrite symlink or non-file: {}",
            path.display()
        ));
    }
    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = canon_dir.join(format!(".export-{}-{seq}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp_path)
        .map_err(|e| format!("create temp {}: {e}", tmp_path.display()))?;
    if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_data()) {
        drop(file);
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("write {}: {err}", path.display()));
    }
    drop(file);
    // Re-check destination before rename so we never replace a symlink placed
    // concurrently.
    if let Ok(meta) = fs::symlink_metadata(path)
        && (meta.file_type().is_symlink() || !meta.file_type().is_file())
    {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "refusing to overwrite symlink or non-file: {}",
            path.display()
        ));
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("rename {}: {err}", path.display()));
    }
    Ok(())
}

/// Canonicalizes `templates_dir` only if it is a real directory (not a symlink).
fn canonicalize_safe_template_root(templates_dir: &Path) -> Option<PathBuf> {
    let meta = fs::symlink_metadata(templates_dir).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return None;
    }
    fs::canonicalize(templates_dir).ok()
}

fn find_child_case_insensitive(dir: &Path, target: &str) -> Option<PathBuf> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    entries.into_iter().find(|path| {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(target))
    })
}

/// Finds a non-symlink child directory inside canonical `canon_root`.
fn find_safe_child_dir(canon_root: &Path, target: &str) -> Option<PathBuf> {
    let candidate = find_child_case_insensitive(canon_root, target)?;
    let meta = fs::symlink_metadata(&candidate).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return None;
    }
    let canon = fs::canonicalize(&candidate).ok()?;
    canon.starts_with(canon_root).then_some(canon)
}

/// Reads a single regular, non-symlink template file inside `dir`, verifying
/// canonical containment within `canon_root` and a [`MAX_TEMPLATE_BYTES`] cap.
fn read_safe_template_file(canon_root: &Path, dir: &Path, file_name: &str) -> Option<String> {
    let path = find_child_case_insensitive(dir, file_name)?;
    let meta = fs::symlink_metadata(&path).ok()?;
    if meta.file_type().is_symlink()
        || !meta.file_type().is_file()
        || meta.len() > MAX_TEMPLATE_BYTES
    {
        return None;
    }
    let canon = fs::canonicalize(&path).ok()?;
    if !canon.starts_with(canon_root) {
        return None;
    }
    let bytes = fs::read(&canon).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Substitutes native `^^^^sims_*^^^^` tokens (`0x6c7e3c..0x6c8bb4`) in a
/// single forward scan so substituted values containing `^^^^` can never loop
/// or trigger secondary expansions. When `strip_unmatched_sims_tokens` is
/// `true`, any remaining `^^^^sims_*^^^^` placeholder not present in `tokens`
/// is replaced with `""` so raw template markers never leak into output HTML.
pub fn apply_template_tokens(
    template: &str,
    tokens: &BTreeMap<String, String>,
    strip_unmatched_sims_tokens: bool,
) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("^^^^") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 4..];
        let Some(end) = after_open.find("^^^^") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let key = &after_open[..end];
        let full = &rest[start..start + 4 + end + 4];
        if let Some(val) = tokens.get(key) {
            out.push_str(val);
        } else if strip_unmatched_sims_tokens && key.starts_with("sims_") {
            // Strip unrecognized `^^^^sims_*^^^^` markers cleanly.
        } else {
            out.push_str(full);
        }
        rest = &after_open[end + 4..];
    }
    out.push_str(rest);
    out
}

fn has_exported_family_home(neighborhood_dir: &Path, fam: &NeighborhoodFamilySummary) -> bool {
    let folder = family_folder_name(&fam.family_name, fam.family_id, fam.house);
    let home = neighborhood_dir.join(folder).join("familyhome.html");
    fs::symlink_metadata(&home)
        .is_ok_and(|m| m.file_type().is_file() && !m.file_type().is_symlink())
}

fn exported_summaries<'a>(
    neighborhood_dir: &Path,
    neighborhood: &'a NeighborhoodExport,
) -> Vec<&'a NeighborhoodFamilySummary> {
    let mut out: Vec<&NeighborhoodFamilySummary> = neighborhood
        .families
        .iter()
        .filter(|f| {
            is_exportable_family_id(f.family_id) && has_exported_family_home(neighborhood_dir, f)
        })
        .collect();
    out.sort_by_key(|f| f.family_id);
    out
}

fn family_tokens(
    fam: &FamilyExport,
    neighborhood: &NeighborhoodExport,
) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert("sims_web_character_set".into(), "utf-8".into());
    map.insert("sims_web_language_code".into(), "en-us".into());
    map.insert("sims_game_edition".into(), "1.91".into());
    map.insert("sims_family_name".into(), html_escape(&fam.family_name));
    map.insert(
        "sims_family_nummembers".into(),
        fam.members.len().to_string(),
    );
    map.insert("sims_family_cashbalance".into(), fam.funds.to_string());
    map.insert("sims_family_numfriends".into(), fam.friends.to_string());
    map.insert("sims_family_daysexist".into(), fam.days_existed.to_string());
    map.insert(
        "sims_family_magic_token_count".into(),
        fam.magic_tokens.to_string(),
    );
    map.insert("sims_family_cheats".into(), String::new());
    map.insert(
        "sims_house_address".into(),
        html_escape(if !fam.lot_address.is_empty() {
            &fam.lot_address
        } else if !fam.lot_name.is_empty() {
            &fam.lot_name
        } else {
            ""
        }),
    );
    map.insert("sims_house_value".into(), fam.house_value.to_string());
    map.insert("sims_house_lotsize".into(), "0".into());
    map.insert("sims_house_squarefeet".into(), "0".into());
    map.insert("sims_house_numfloors".into(), "1".into());
    map.insert("sims_house_numbedrooms".into(), "0".into());
    map.insert("sims_house_numbathrooms".into(), "0".into());
    for rating in ["size", "furnishings", "yard", "upkeep", "layout"] {
        map.insert(format!("sims_house_ratings_{rating}"), "0".into());
    }
    // Native `familyhome.html` member slots (`0x6c8024`: `^^^^sims_familymember{1..=8}_name^^^^`).
    for idx in 0..8 {
        let n = idx + 1;
        if let Some(member) = fam.members.get(idx) {
            insert_numbered_member_tokens(&mut map, member, &n.to_string(), n);
        } else {
            map.insert(format!("sims_familymember{n}_name"), String::new());
        }
    }
    map.insert(
        "sims_neighborhood_numfamilies".into(),
        neighborhood
            .families
            .iter()
            .filter(|f| is_exportable_family_id(f.family_id))
            .count()
            .to_string(),
    );
    map
}

fn insert_numbered_member_tokens(
    map: &mut BTreeMap<String, String>,
    member: &FamilyMemberExport,
    slot_key: &str,
    num: usize,
) {
    let prefix = format!("sims_familymember{slot_key}");
    map.insert(format!("{prefix}_name"), html_escape(&member.name));
    map.insert(format!("{prefix}_number"), num.to_string());
    map.insert(format!("{prefix}_description"), html_escape(&member.bio));
    map.insert(format!("{prefix}_guid"), format!("0x{:08X}", member.guid));
    map.insert(
        format!("{prefix}_kidadult"),
        if member.is_child { "Child" } else { "Adult" }.into(),
    );
    map.insert(
        format!("{prefix}_species"),
        if member.is_pet { "Pet" } else { "Human" }.into(),
    );
    map.insert(format!("{prefix}_gender"), String::new());
    map.insert(format!("{prefix}_career"), String::new());
    map.insert(format!("{prefix}_job"), String::new());
    map.insert(format!("{prefix}_performance"), "0".into());
    map.insert(format!("{prefix}_salary"), "0".into());
    map.insert(format!("{prefix}_zodiac"), String::new());
    map.insert(format!("{prefix}_famescore"), "0".into());
    map.insert(format!("{prefix}_has_wand"), "0".into());
    const TRAITS: [&str; 5] = ["neat", "outgoing", "active", "playful", "nice"];
    for (i, trait_name) in TRAITS.iter().enumerate() {
        map.insert(
            format!("{prefix}_personality_{trait_name}"),
            member.personality[i].to_string(),
        );
    }
    for (skill_name, level) in &member.skills {
        let key = format!(
            "{prefix}_skill_{}",
            skill_name.to_ascii_lowercase().replace(' ', "_")
        );
        map.insert(key, level.to_string());
    }
}

fn insert_member_tokens(
    map: &mut BTreeMap<String, String>,
    member: &FamilyMemberExport,
    num: usize,
) {
    insert_numbered_member_tokens(map, member, "X", num);
}

fn insert_scrapbook_tokens(map: &mut BTreeMap<String, String>, scrapbook: &[ScrapbookEntryExport]) {
    map.insert("sims_scrapbook_numpages".into(), "1".into());
    map.insert("sims_scrapbook_currpagenum".into(), "1".into());
    map.insert("sims_scrapbook_prevpage".into(), "scrapbook1.html".into());
    map.insert("sims_scrapbook_nextpage".into(), "scrapbook1.html".into());
    for (idx, entry) in scrapbook.iter().enumerate() {
        let n = idx + 1;
        let caption = if entry.title.is_empty() {
            html_escape(&entry.caption)
        } else if entry.caption.is_empty() {
            html_escape(&entry.title)
        } else {
            format!(
                "{}: {}",
                html_escape(&entry.title),
                html_escape(&entry.caption)
            )
        };
        map.insert(format!("sims_scrapbook{n}_caption"), caption.clone());
        if idx == 0 {
            map.insert("sims_scrapbookX_caption".into(), caption);
            map.insert("sims_scrapbookX_snapshot".into(), String::new());
        }
    }
}

fn insert_neighborhood_family_x_tokens(
    map: &mut BTreeMap<String, String>,
    fam: &NeighborhoodFamilySummary,
) {
    let folder = family_folder_name(&fam.family_name, fam.family_id, fam.house);
    let no_spaces = sanitize_path_component(&fam.family_name, &format!("Family{}", fam.family_id));
    map.insert(
        "sims_neighborhood_familyX_id".into(),
        fam.family_id.to_string(),
    );
    map.insert(
        "sims_neighborhood_familyX_targetURL".into(),
        format!("{folder}/familyhome.html"),
    );
    map.insert(
        "sims_neighborhood_familyX_lot".into(),
        fam.house.to_string(),
    );
    map.insert(
        "sims_neighborhood_familyX_name".into(),
        html_escape(&fam.family_name),
    );
    map.insert("sims_neighborhood_familyX_name_nospaces".into(), no_spaces);
    map.insert(
        "sims_neighborhood_familyX_nummembers".into(),
        fam.member_count.to_string(),
    );
}

fn neighborhood_tokens(
    neighborhood_dir: &Path,
    neighborhood: &NeighborhoodExport,
) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert("sims_web_character_set".into(), "utf-8".into());
    map.insert("sims_web_language_code".into(), "en-us".into());
    map.insert("sims_game_edition".into(), "1.91".into());
    let exported = exported_summaries(neighborhood_dir, neighborhood);
    map.insert(
        "sims_neighborhood_numfamilies".into(),
        exported.len().to_string(),
    );
    for (idx, fam) in exported.iter().enumerate() {
        let n = idx + 1;
        let folder = family_folder_name(&fam.family_name, fam.family_id, fam.house);
        let no_spaces =
            sanitize_path_component(&fam.family_name, &format!("Family{}", fam.family_id));
        map.insert(
            format!("sims_neighborhood_family{n}_id"),
            fam.family_id.to_string(),
        );
        map.insert(
            format!("sims_neighborhood_family{n}_targetURL"),
            format!("{folder}/familyhome.html"),
        );
        map.insert(
            format!("sims_neighborhood_family{n}_lot"),
            fam.house.to_string(),
        );
        map.insert(
            format!("sims_neighborhood_family{n}_name"),
            html_escape(&fam.family_name),
        );
        map.insert(
            format!("sims_neighborhood_family{n}_name_nospaces"),
            no_spaces,
        );
        map.insert(
            format!("sims_neighborhood_family{n}_nummembers"),
            fam.member_count.to_string(),
        );
    }
    map
}

fn render_family_home_html(fam: &FamilyExport, neighborhood: &NeighborhoodExport) -> String {
    let name = html_escape(&fam.family_name);
    let addr = html_escape(if !fam.lot_address.is_empty() {
        &fam.lot_address
    } else if !fam.lot_name.is_empty() {
        &fam.lot_name
    } else {
        "Family Bin"
    });
    let mut members_html = String::new();
    for (idx, member) in fam.members.iter().enumerate() {
        let num = idx + 1;
        let mname = html_escape(&member.name);
        let role = if member.is_pet {
            "Pet"
        } else if member.is_child {
            "Child"
        } else {
            "Adult"
        };
        members_html.push_str(&format!(
            "<li><a href=\"familymember{num}.html\">{mname}</a> ({role})</li>\n"
        ));
    }
    let house_link = if fam.house > 0 {
        "<p><a href=\"house.html\">House Details</a></p>\n"
    } else {
        ""
    };
    let scrap_link = if !fam.scrapbook.is_empty() {
        "<p><a href=\"scrapbook1.html\">Photo Album</a></p>\n"
    } else {
        ""
    };
    format!(
        "<!DOCTYPE html>\n\
<html lang=\"en\">\n\
<head>\n\
<meta charset=\"utf-8\">\n\
<title>{name} Family</title>\n\
</head>\n\
<body>\n\
<h1>{name} Family</h1>\n\
<p>Neighborhood {slot} &mdash; {addr}</p>\n\
<ul>\n\
<li>Funds: &sect;{funds}</li>\n\
<li>House Value: &sect;{house_value}</li>\n\
<li>Net Worth: &sect;{net_worth}</li>\n\
</ul>\n\
<h2>Household Members ({count})</h2>\n\
<ul>\n\
{members_html}</ul>\n\
{house_link}{scrap_link}<p><a href=\"../index.html\">Back to Neighborhood</a></p>\n\
</body>\n\
</html>\n",
        slot = neighborhood.slot,
        funds = fam.funds,
        house_value = fam.house_value,
        net_worth = fam.net_worth,
        count = fam.members.len(),
    )
}

fn render_house_html(fam: &FamilyExport) -> String {
    let name = html_escape(&fam.family_name);
    let lot_name = html_escape(if fam.lot_name.is_empty() {
        &fam.lot_address
    } else {
        &fam.lot_name
    });
    let addr = html_escape(&fam.lot_address);
    let desc = html_escape(&fam.lot_description);
    format!(
        "<!DOCTYPE html>\n\
<html lang=\"en\">\n\
<head>\n\
<meta charset=\"utf-8\">\n\
<title>{name} House (Lot {lot})</title>\n\
</head>\n\
<body>\n\
<h1>{lot_name}</h1>\n\
<p>Address: {addr} (Lot {lot})</p>\n\
<p>{desc}</p>\n\
<ul>\n\
<li>House Value: &sect;{house_value}</li>\n\
<li>Household Funds: &sect;{funds}</li>\n\
<li>Net Worth: &sect;{net_worth}</li>\n\
</ul>\n\
<p><a href=\"familyhome.html\">Back to {name} Family</a></p>\n\
</body>\n\
</html>\n",
        lot = fam.house,
        house_value = fam.house_value,
        funds = fam.funds,
        net_worth = fam.net_worth,
    )
}

fn render_member_html(fam: &FamilyExport, member: &FamilyMemberExport, num: usize) -> String {
    let fam_name = html_escape(&fam.family_name);
    let name = html_escape(&member.name);
    let bio = html_escape(&member.bio);
    let mut skills_html = String::new();
    for (skill, level) in &member.skills {
        skills_html.push_str(&format!("<li>{}: {level}/10</li>\n", html_escape(skill)));
    }
    format!(
        "<!DOCTYPE html>\n\
<html lang=\"en\">\n\
<head>\n\
<meta charset=\"utf-8\">\n\
<title>{name} &mdash; {fam_name}</title>\n\
</head>\n\
<body>\n\
<h1>{name}</h1>\n\
<p>Member #{num} of the {fam_name} family</p>\n\
<h2>Biography</h2>\n\
<p>{bio}</p>\n\
<h2>Skills</h2>\n\
<ul>\n\
{skills_html}</ul>\n\
<p><a href=\"familyhome.html\">Back to {fam_name} Family</a></p>\n\
</body>\n\
</html>\n"
    )
}

fn render_scrapbook_html(fam: &FamilyExport) -> String {
    let fam_name = html_escape(&fam.family_name);
    let mut items = String::new();
    for entry in &fam.scrapbook {
        let title = html_escape(&entry.title);
        let caption = html_escape(&entry.caption);
        let day = entry
            .sim_day
            .map(|d| format!(" (Day {d})"))
            .unwrap_or_default();
        items.push_str(&format!(
            "<article><h2>{title}{day}</h2><p>{caption}</p></article>\n"
        ));
    }
    format!(
        "<!DOCTYPE html>\n\
<html lang=\"en\">\n\
<head>\n\
<meta charset=\"utf-8\">\n\
<title>{fam_name} Photo Album</title>\n\
</head>\n\
<body>\n\
<h1>{fam_name} Photo Album</h1>\n\
{items}<p><a href=\"familyhome.html\">Back to {fam_name} Family</a></p>\n\
</body>\n\
</html>\n"
    )
}

fn render_neighborhood_index_html(
    neighborhood_dir: &Path,
    neighborhood: &NeighborhoodExport,
) -> String {
    let mut exportable: Vec<&NeighborhoodFamilySummary> = neighborhood
        .families
        .iter()
        .filter(|f| is_exportable_family_id(f.family_id))
        .collect();
    exportable.sort_by_key(|f| f.family_id);
    let mut rows = String::new();
    for fam in exportable {
        let folder = family_folder_name(&fam.family_name, fam.family_id, fam.house);
        let name = html_escape(&fam.family_name);
        let addr = html_escape(if fam.lot_address.is_empty() {
            "Family Bin"
        } else {
            &fam.lot_address
        });
        let label = if has_exported_family_home(neighborhood_dir, fam) {
            format!("<a href=\"{folder}/familyhome.html\">{name}</a>")
        } else {
            name
        };
        rows.push_str(&format!(
            "<li>{label} &mdash; {addr} ({members} members, &sect;{worth})</li>\n",
            members = fam.member_count,
            worth = fam.net_worth,
        ));
    }
    format!(
        "<!DOCTYPE html>\n\
<html lang=\"en\">\n\
<head>\n\
<meta charset=\"utf-8\">\n\
<title>Neighborhood {slot}</title>\n\
</head>\n\
<body>\n\
<h1>Neighborhood {slot}</h1>\n\
<ul>\n\
{rows}</ul>\n\
</body>\n\
</html>\n",
        slot = neighborhood.slot,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "sims-html-export-{label}-{}-{id}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sample_member(guid: u32, name: &str, bio: &str) -> FamilyMemberExport {
        FamilyMemberExport {
            guid,
            name: name.to_owned(),
            bio: bio.to_owned(),
            is_child: false,
            is_pet: false,
            skills: [
                ("Cooking".into(), 3),
                ("Mechanical".into(), 2),
                ("Charisma".into(), 5),
                ("Body".into(), 4),
                ("Logic".into(), 6),
                ("Creativity".into(), 1),
            ],
            personality: [5, 6, 4, 7, 8],
        }
    }

    #[test]
    fn skips_exact_native_npc_and_system_family_ids() {
        for blocked in [0u16, 2000, 3000, 3005, 3009, 4000, 5000, 5500, 6000] {
            assert!(
                !is_exportable_family_id(blocked),
                "family {blocked} must be skipped (0x4e2efe..0x4e2f48)"
            );
        }
        // `0x4e2f42`: `cmp eax, 0xbc2; jl` -> 3010 is NOT in the skipped range.
        for allowed in [1u16, 2, 10, 1999, 2001, 2999, 3010, 3011, 4001, 6001] {
            assert!(
                is_exportable_family_id(allowed),
                "family {allowed} should be exportable"
            );
        }
    }

    #[test]
    fn sanitizes_traversal_reserved_names_houseless_folder_and_escapes_html() {
        assert_eq!(
            sanitize_path_component("../../etc/passwd", "Family1"),
            "etcpasswd"
        );
        assert_eq!(sanitize_path_component("CON", "Family2"), "Family2");
        assert_eq!(
            sanitize_path_component("   ...///   ", "Family3"),
            "Family3"
        );
        assert_eq!(
            sanitize_path_component("Alpha Beta", "Family4"),
            "Alpha_Beta"
        );
        assert_eq!(
            family_folder_name("Alpha Beta", 7, 5),
            "Alpha_Beta_5_Sim_Lane"
        );
        assert_eq!(family_folder_name("Alpha Beta", 7, 0), "Alpha_Beta");
        assert_eq!(
            html_escape("<script>alert(\"x\" & 'y')</script>"),
            "&lt;script&gt;alert(&quot;x&quot; &amp; &#39;y&#39;)&lt;/script&gt;"
        );
    }

    #[test]
    fn exports_self_contained_pages_and_avoids_dead_index_links() {
        let dir = TempDir::new("self-contained");
        let fam = FamilyExport {
            family_id: 7,
            family_name: "Alpha <Test>".into(),
            house: 5,
            lot_address: "5 Maple Avenue".into(),
            lot_name: "Maple Cottage".into(),
            lot_description: "Sunny & \"bright\" <home>".into(),
            funds: 12_345,
            house_value: 20_000,
            net_worth: 32_345,
            days_existed: 4,
            friends: 2,
            magic_tokens: 0,
            members: vec![
                sample_member(0x1001, "Sim One", "Likes <b>books</b> & tea."),
                sample_member(0x1002, "Sim Two", "Enjoys painting."),
            ],
            scrapbook: vec![ScrapbookEntryExport {
                title: "Day <1>".into(),
                caption: "Moved in & unpacked!".into(),
                sim_day: Some(1),
            }],
        };
        let nbhd = NeighborhoodExport {
            neighborhood_id: "../UserData".into(),
            slot: 1,
            families: vec![
                NeighborhoodFamilySummary {
                    family_id: 7,
                    family_name: fam.family_name.clone(),
                    house: 5,
                    lot_address: "5 Maple Avenue".into(),
                    member_count: 2,
                    net_worth: 32_345,
                },
                NeighborhoodFamilySummary {
                    family_id: 9,
                    family_name: "Unexported Bin".into(),
                    house: 0,
                    lot_address: String::new(),
                    member_count: 1,
                    net_worth: 20_000,
                },
                NeighborhoodFamilySummary {
                    family_id: 2000,
                    family_name: "System NPC".into(),
                    house: 0,
                    lot_address: String::new(),
                    member_count: 1,
                    net_worth: 0,
                },
            ],
        };

        let report =
            export_family_and_neighborhood(&dir.0, None, None, Some(&fam), &nbhd).expect("export");
        assert!(
            report
                .neighborhood_dir
                .starts_with(fs::canonicalize(&dir.0).unwrap())
        );
        assert_eq!(
            report.neighborhood_dir.file_name().and_then(|s| s.to_str()),
            Some("UserData")
        );
        let fam_dir = report.family_dir.as_ref().expect("family dir");
        assert_eq!(
            fam_dir.file_name().and_then(|s| s.to_str()),
            Some("Alpha_Test_5_Sim_Lane")
        );

        let home = fs::read_to_string(fam_dir.join("familyhome.html")).expect("home");
        assert!(home.contains("Alpha &lt;Test&gt;"));
        assert!(!home.contains("<Test>"));
        assert!(home.contains("familymember1.html"));
        assert!(home.contains("familymember2.html"));
        assert!(home.contains("house.html"));
        assert!(home.contains("scrapbook1.html"));

        let house = fs::read_to_string(fam_dir.join("house.html")).expect("house");
        assert!(house.contains("Sunny &amp; &quot;bright&quot; &lt;home&gt;"));

        let m1 = fs::read_to_string(fam_dir.join("familymember1.html")).expect("member1");
        assert!(m1.contains("Likes &lt;b&gt;books&lt;/b&gt; &amp; tea."));

        let scrap = fs::read_to_string(fam_dir.join("scrapbook1.html")).expect("scrap");
        assert!(scrap.contains("Day &lt;1&gt; (Day 1)"));
        assert!(scrap.contains("Moved in &amp; unpacked!"));

        let index = fs::read_to_string(&report.index_path).expect("index");
        assert!(index.contains("href=\"Alpha_Test_5_Sim_Lane/familyhome.html\""));
        // Unexported family is listed without a dead link.
        assert!(index.contains("Unexported Bin"));
        assert!(!index.contains("href=\"Unexported_Bin/familyhome.html\""));
        assert!(
            !index.contains("System NPC"),
            "NPC family 2000 must be filtered out of index.html"
        );
    }

    #[test]
    fn substitutes_exact_native_template_filenames_and_tokens_without_leaks() {
        let dir = TempDir::new("native-templates");
        let tpl_root = dir.0.join("templates");
        let house_tpl = tpl_root.join("5_Sim_Lane");
        fs::create_dir_all(&house_tpl).expect("tpl dir");
        fs::write(
            tpl_root.join("neighborhood.html"),
            "CHARSET=^^^^sims_web_character_set^^^^|LANG=^^^^sims_web_language_code^^^^",
        )
        .expect("neighborhood tpl");
        fs::write(
            tpl_root.join("familyX.html"),
            "ID=^^^^sims_neighborhood_familyX_id^^^^|URL=^^^^sims_neighborhood_familyX_targetURL^^^^|NAME=^^^^sims_neighborhood_familyX_name^^^^",
        )
        .expect("familyX tpl");
        fs::write(
            house_tpl.join("familyhome.html"),
            "FAM=^^^^sims_family_name^^^^|CASH=^^^^sims_family_cashbalance^^^^|M1=^^^^sims_familymember1_name^^^^|UNK=^^^^sims_unknown^^^^",
        )
        .expect("home tpl");
        fs::write(
            house_tpl.join("house.html"),
            "ADDR=^^^^sims_house_address^^^^|VAL=^^^^sims_house_value^^^^",
        )
        .expect("house tpl");
        fs::write(
            house_tpl.join("familymemberX.html"),
            "NUM=^^^^sims_familymemberX_number^^^^|NM=^^^^sims_familymemberX_name^^^^|BIO=^^^^sims_familymemberX_description^^^^|COOK=^^^^sims_familymemberX_skill_cooking^^^^",
        )
        .expect("member tpl");
        fs::write(house_tpl.join("thesims.css"), "body { color: #fff; }").expect("css");

        let out_root = dir.0.join("out");
        let fam = FamilyExport {
            family_id: 3,
            family_name: "^^^^sims_game_edition^^^^ & Co".into(),
            house: 5,
            lot_address: "5 Oak St".into(),
            lot_name: "Oak House".into(),
            lot_description: String::new(),
            funds: 500,
            house_value: 1000,
            net_worth: 1500,
            days_existed: 2,
            friends: 1,
            magic_tokens: 0,
            members: vec![sample_member(0x2001, "Sim <A>", "Bio & notes")],
            scrapbook: Vec::new(),
        };
        let nbhd = NeighborhoodExport {
            neighborhood_id: "UserData".into(),
            slot: 1,
            families: vec![NeighborhoodFamilySummary {
                family_id: 3,
                family_name: fam.family_name.clone(),
                house: 5,
                lot_address: "5 Oak St".into(),
                member_count: 1,
                net_worth: 1500,
            }],
        };

        let report =
            export_family_and_neighborhood(&out_root, None, Some(&tpl_root), Some(&fam), &nbhd)
                .expect("export with templates");
        let fam_dir = report.family_dir.as_ref().expect("fam dir");
        let home = fs::read_to_string(fam_dir.join("familyhome.html")).expect("home");
        assert_eq!(
            home,
            "FAM=^^^^sims_game_edition^^^^ &amp; Co|CASH=500|M1=Sim &lt;A&gt;|UNK="
        );
        let house = fs::read_to_string(fam_dir.join("house.html")).expect("house");
        assert_eq!(house, "ADDR=5 Oak St|VAL=1000");
        let m1 = fs::read_to_string(fam_dir.join("familymember1.html")).expect("m1");
        assert_eq!(m1, "NUM=1|NM=Sim &lt;A&gt;|BIO=Bio &amp; notes|COOK=3");
        assert!(fam_dir.join("thesims.css").is_file());

        let nbhd_page =
            fs::read_to_string(report.neighborhood_dir.join("neighborhood.html")).expect("nbhd");
        assert_eq!(nbhd_page, "CHARSET=utf-8|LANG=en-us");
        let fam1 = fs::read_to_string(report.neighborhood_dir.join("family1.html")).expect("fam1");
        assert!(fam1.starts_with("ID=3|URL="));
        assert!(fam1.contains("/familyhome.html|NAME=^^^^sims_game_edition^^^^ &amp; Co"));
    }

    #[test]
    fn refuses_export_inside_forbidden_install_root() {
        let dir = TempDir::new("install-fence");
        let install = dir.0.join("install");
        fs::create_dir_all(&install).expect("install");
        let inside = install.join("UserData/Web Pages");
        let nbhd = NeighborhoodExport {
            neighborhood_id: "UserData".into(),
            slot: 1,
            families: vec![],
        };
        let err = export_family_and_neighborhood(&inside, Some(&install), None, None, &nbhd)
            .expect_err("export inside install must be rejected");
        assert!(err.contains("install directory"));
        assert!(!inside.exists());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks_on_both_output_writes_and_template_reads() {
        use std::os::unix::fs::symlink;

        let dir = TempDir::new("symlink-hardening");
        let outside = dir.0.join("outside");
        fs::create_dir_all(&outside).expect("outside");
        let secret = outside.join("target.txt");
        fs::write(&secret, b"DO_NOT_OVERWRITE").expect("secret");

        // 1. Symlinked output file (`index.html` -> `outside/target.txt`) must be refused.
        let out_root = dir.0.join("out");
        let nh_dir = out_root.join("UserData");
        fs::create_dir_all(&nh_dir).expect("nh_dir");
        symlink(&secret, nh_dir.join("index.html")).expect("symlink index");
        let nbhd = NeighborhoodExport {
            neighborhood_id: "UserData".into(),
            slot: 1,
            families: vec![],
        };
        assert!(
            export_family_and_neighborhood(&out_root, None, None, None, &nbhd).is_err(),
            "symlinked index.html must be rejected"
        );
        assert_eq!(fs::read(&secret).unwrap(), b"DO_NOT_OVERWRITE");

        // 2. Symlinked template directory must be ignored cleanly (falling back
        //    to self-contained HTML without reading outside files).
        let tpl_root = dir.0.join("tpl");
        fs::create_dir_all(&tpl_root).expect("tpl_root");
        let outside_tpl = dir.0.join("outside_tpl");
        fs::create_dir_all(&outside_tpl).expect("outside_tpl");
        fs::write(outside_tpl.join("familyhome.html"), "SECRET_LEAK").expect("outside tpl");
        symlink(&outside_tpl, tpl_root.join("5_Sim_Lane")).expect("symlink tpl dir");

        let out_root2 = dir.0.join("out2");
        let fam = FamilyExport {
            family_id: 1,
            family_name: "Safe".into(),
            house: 5,
            lot_address: "5 Pine St".into(),
            lot_name: "Pine".into(),
            lot_description: String::new(),
            funds: 100,
            house_value: 200,
            net_worth: 300,
            days_existed: 1,
            friends: 0,
            magic_tokens: 0,
            members: vec![sample_member(0x3001, "Sim A", "Hi")],
            scrapbook: vec![],
        };
        let report =
            export_family_and_neighborhood(&out_root2, None, Some(&tpl_root), Some(&fam), &nbhd)
                .expect("fallback succeeds");
        let home = fs::read_to_string(report.family_dir.unwrap().join("familyhome.html")).unwrap();
        assert!(!home.contains("SECRET_LEAK"));
        assert!(home.contains("Safe Family"));
    }

    #[test]
    fn npc_family_export_writes_no_family_folder() {
        let dir = TempDir::new("npc-skip");
        let npc = FamilyExport {
            family_id: 4000,
            family_name: "Townies".into(),
            house: 1,
            lot_address: String::new(),
            lot_name: String::new(),
            lot_description: String::new(),
            funds: 0,
            house_value: 0,
            net_worth: 0,
            days_existed: 0,
            friends: 0,
            magic_tokens: 0,
            members: vec![],
            scrapbook: vec![],
        };
        let nbhd = NeighborhoodExport {
            neighborhood_id: "UserData".into(),
            slot: 1,
            families: vec![],
        };
        let report =
            export_family_and_neighborhood(&dir.0, None, None, Some(&npc), &nbhd).expect("export");
        assert!(report.family_dir.is_none());
        assert!(report.index_path.is_file());
    }
}
