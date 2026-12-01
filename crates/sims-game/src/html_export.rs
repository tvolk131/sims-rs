//! Household and neighborhood HTML web-page exporter (`PlayOptions::export_html`,
//! Complete Collection 1.91 `opt+5`, `0x4e6304` / `0x4e6308` -> `0x4f2880` /
//! `0x4e18b5` -> `0x4e2e4c` -> `0x4dcaf0` / `0x4dde45` / `0x4dd83c`).
//!
//! When the player has **Export HTML** enabled and saves a local residential
//! lot, writes the household's HTML summary pages (`familyhome.html`,
//! `house.html`, `familymember{i}.html`, optional `scrapbook0.html`) and
//! refreshes the neighborhood directory (`index.html`) under an explicitly
//! configured writable directory (never inside `$SIMS_INSTALL`).
//!
//! If read-only `UserData/Web Templates/` files are present in the install,
//! native `^^^^sims_*^^^^` tokens (`0x6c803c..0x6c8bb4`) are substituted with
//! HTML-escaped values; otherwise clean, self-contained UTF-8 HTML5 pages are
//! generated.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Maximum template file size accepted from read-only install templates (1 MiB).
const MAX_TEMPLATE_BYTES: u64 = 1024 * 1024;
/// Maximum length of a sanitized path segment.
const MAX_COMPONENT_LEN: usize = 64;

/// Whether `family_id` is an ordinary player household eligible for HTML export.
///
/// Mirrors `0x4e2efe..0x4e2f48`, which skips unoccupied/null (`0`) and
/// system/NPC families (`2000`, `3000..=3010`, `4000`, `5000`, `5500`, `6000`).
pub fn is_exportable_family_id(family_id: u16) -> bool {
    !matches!(
        family_id,
        0 | 2000 | 3000..=3010 | 4000 | 5000 | 5500 | 6000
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
/// - Houseless (`house == 0`, `0x4dde45`): `<SanitizedName>_<family_id>`
pub fn family_folder_name(family_name: &str, family_id: u16, house: u32) -> String {
    let base = sanitize_path_component(family_name, &format!("Family{family_id}"));
    if house > 0 {
        format!("{base}_{house}_Sim_Lane")
    } else {
        format!("{base}_{family_id}")
    }
}

/// One household member exported to `familymember{i}.html`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyMemberExport {
    pub name: String,
    pub bio: String,
    pub is_child: bool,
    pub is_pet: bool,
    pub skills: [(String, u8); 6],
}

/// One photo-album entry exported to `scrapbook0.html`.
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

/// Exports the household pages (when `family` is `Some` and has an exportable
/// family ID) and refreshes the neighborhood directory `index.html` under
/// `export_root/<sanitized_neighborhood_id>/`.
///
/// Never mutates `templates_dir`. All user-supplied text is HTML-escaped and
/// all path components are strictly sanitized against traversal.
pub fn export_family_and_neighborhood(
    export_root: &Path,
    templates_dir: Option<&Path>,
    family: Option<&FamilyExport>,
    neighborhood: &NeighborhoodExport,
) -> Result<ExportReport, String> {
    let nh_segment = sanitize_path_component(
        &neighborhood.neighborhood_id,
        &format!("UserData{}", neighborhood.slot.max(1)),
    );
    let neighborhood_dir = export_root.join(&nh_segment);
    fs::create_dir_all(&neighborhood_dir)
        .map_err(|e| format!("create {}: {e}", neighborhood_dir.display()))?;

    let mut written_files = Vec::new();
    let mut family_dir_out = None;

    if let Some(fam) = family
        && is_exportable_family_id(fam.family_id)
    {
        let folder = family_folder_name(&fam.family_name, fam.family_id, fam.house);
        let family_dir = neighborhood_dir.join(&folder);
        ensure_child_of(&neighborhood_dir, &family_dir)?;
        fs::create_dir_all(&family_dir)
            .map_err(|e| format!("create {}: {e}", family_dir.display()))?;

        let house_tpl_dir = templates_dir.and_then(|root| {
            if fam.house > 0 {
                find_child_case_insensitive(root, &format!("{}_Sim_Lane", fam.house))
                    .or_else(|| find_child_case_insensitive(root, "1_Sim_Lane"))
            } else {
                find_child_case_insensitive(root, "1_Sim_Lane")
            }
        });

        let common_tokens = family_tokens(fam, neighborhood);

        // Optional stylesheet copy from read-only templates.
        if let Some(tpl_dir) = house_tpl_dir.as_deref()
            && let Some(css) = read_template_file(tpl_dir, "thesims.css")
        {
            let css_path = family_dir.join("thesims.css");
            write_file_checked(&family_dir, &css_path, css.as_bytes())?;
            written_files.push(css_path);
        }

        // `familyhome.html`
        let home_html = house_tpl_dir
            .as_deref()
            .and_then(|dir| read_template_file(dir, "familyhome.html"))
            .map(|tpl| apply_template_tokens(&tpl, &common_tokens))
            .unwrap_or_else(|| render_family_home_html(fam, neighborhood));
        let home_path = family_dir.join("familyhome.html");
        write_file_checked(&family_dir, &home_path, home_html.as_bytes())?;
        written_files.push(home_path);

        // `house.html` (occupied families, `0x4dcaf0`)
        if fam.house > 0 {
            let house_html = house_tpl_dir
                .as_deref()
                .and_then(|dir| read_template_file(dir, "house.html"))
                .map(|tpl| apply_template_tokens(&tpl, &common_tokens))
                .unwrap_or_else(|| render_house_html(fam));
            let house_path = family_dir.join("house.html");
            write_file_checked(&family_dir, &house_path, house_html.as_bytes())?;
            written_files.push(house_path);
        }

        // `familymember{i}.html`
        let member_tpl = house_tpl_dir
            .as_deref()
            .and_then(|dir| read_template_file(dir, "familymemberX.html"));
        for (idx, member) in fam.members.iter().enumerate() {
            let member_html = member_tpl
                .as_deref()
                .map(|tpl| {
                    let mut tokens = common_tokens.clone();
                    insert_member_tokens(&mut tokens, member, idx);
                    apply_template_tokens(tpl, &tokens)
                })
                .unwrap_or_else(|| render_member_html(fam, member, idx));
            let member_path = family_dir.join(format!("familymember{idx}.html"));
            write_file_checked(&family_dir, &member_path, member_html.as_bytes())?;
            written_files.push(member_path);
        }

        // `scrapbook0.html` (when album entries exist)
        if !fam.scrapbook.is_empty() {
            let scrap_html = render_scrapbook_html(fam);
            let scrap_path = family_dir.join("scrapbook0.html");
            write_file_checked(&family_dir, &scrap_path, scrap_html.as_bytes())?;
            written_files.push(scrap_path);
        }

        family_dir_out = Some(family_dir);
    }

    // Neighborhood directory `index.html` (`0x4dd83c`)
    let index_html = templates_dir
        .and_then(|dir| read_template_file(dir, "index.html"))
        .map(|tpl| {
            let tokens = neighborhood_tokens(neighborhood);
            apply_template_tokens(&tpl, &tokens)
        })
        .unwrap_or_else(|| render_neighborhood_index_html(neighborhood));
    let index_path = neighborhood_dir.join("index.html");
    write_file_checked(&neighborhood_dir, &index_path, index_html.as_bytes())?;
    written_files.push(index_path.clone());

    Ok(ExportReport {
        neighborhood_dir,
        index_path,
        family_dir: family_dir_out,
        written_files,
    })
}

fn ensure_child_of(parent: &Path, child: &Path) -> Result<(), String> {
    if child.parent() != Some(parent) {
        return Err(format!(
            "refusing to write outside export directory: {}",
            child.display()
        ));
    }
    Ok(())
}

fn write_file_checked(dir: &Path, path: &Path, bytes: &[u8]) -> Result<(), String> {
    ensure_child_of(dir, path)?;
    fs::write(path, bytes).map_err(|e| format!("write {}: {e}", path.display()))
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

/// Reads a single regular template file inside `dir` (skipping symlinks and
/// files larger than [`MAX_TEMPLATE_BYTES`]).
fn read_template_file(dir: &Path, file_name: &str) -> Option<String> {
    let path = find_child_case_insensitive(dir, file_name)?;
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_TEMPLATE_BYTES {
        return None;
    }
    let bytes = fs::read(&path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Substitutes native `^^^^sims_*^^^^` tokens (`0x6c803c..0x6c8bb4`) in a
/// single forward scan so substituted values containing `^^^^` can never loop
/// or trigger secondary expansions.
pub fn apply_template_tokens(template: &str, tokens: &BTreeMap<String, String>) -> String {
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
        } else {
            out.push_str(full);
        }
        rest = &after_open[end + 4..];
    }
    out.push_str(rest);
    out
}

fn family_tokens(
    fam: &FamilyExport,
    neighborhood: &NeighborhoodExport,
) -> BTreeMap<String, String> {
    let mut map = neighborhood_tokens(neighborhood);
    let safe_name = html_escape(&fam.family_name);
    let no_spaces = sanitize_path_component(&fam.family_name, &format!("Family{}", fam.family_id));
    map.insert("sims_web_character_set".into(), "utf-8".into());
    map.insert("sims_web_language_code".into(), "en".into());
    map.insert("sims_game_edition".into(), "1.91".into());
    map.insert("sims_family_id".into(), fam.family_id.to_string());
    map.insert("sims_family_name".into(), safe_name.clone());
    map.insert("sims_family_name_nospaces".into(), no_spaces);
    map.insert(
        "sims_family_nummembers".into(),
        fam.members.len().to_string(),
    );
    map.insert("sims_family_funds".into(), fam.funds.to_string());
    map.insert("sims_family_networth".into(), fam.net_worth.to_string());
    map.insert("sims_house_lot".into(), fam.house.to_string());
    map.insert("sims_house_value".into(), fam.house_value.to_string());
    map.insert(
        "sims_house_address".into(),
        html_escape(if fam.lot_address.is_empty() {
            &fam.lot_name
        } else {
            &fam.lot_address
        }),
    );
    map.insert("sims_house_name".into(), html_escape(&fam.lot_name));
    map.insert(
        "sims_house_description".into(),
        html_escape(&fam.lot_description),
    );
    for (idx, member) in fam.members.iter().enumerate() {
        let n = idx + 1;
        map.insert(
            format!("sims_family_member{n}_name"),
            html_escape(&member.name),
        );
        map.insert(
            format!("sims_family_member{n}_bio"),
            html_escape(&member.bio),
        );
        map.insert(
            format!("sims_family_member{n}_url"),
            format!("familymember{idx}.html"),
        );
    }
    map
}

fn insert_member_tokens(
    map: &mut BTreeMap<String, String>,
    member: &FamilyMemberExport,
    idx: usize,
) {
    map.insert("sims_member_index".into(), idx.to_string());
    map.insert("sims_member_name".into(), html_escape(&member.name));
    map.insert("sims_member_bio".into(), html_escape(&member.bio));
    for (skill_name, level) in &member.skills {
        let key = format!(
            "sims_member_skill_{}",
            skill_name.to_ascii_lowercase().replace(' ', "_")
        );
        map.insert(key, level.to_string());
    }
}

fn neighborhood_tokens(neighborhood: &NeighborhoodExport) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert("sims_web_character_set".into(), "utf-8".into());
    map.insert("sims_web_language_code".into(), "en".into());
    map.insert("sims_game_edition".into(), "1.91".into());
    let mut exportable: Vec<&NeighborhoodFamilySummary> = neighborhood
        .families
        .iter()
        .filter(|f| is_exportable_family_id(f.family_id))
        .collect();
    exportable.sort_by_key(|f| f.family_id);
    map.insert(
        "sims_neighborhood_numfamilies".into(),
        exportable.len().to_string(),
    );
    for (idx, fam) in exportable.iter().enumerate() {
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
        "Unoccupied"
    });
    let mut members_html = String::new();
    for (idx, member) in fam.members.iter().enumerate() {
        let mname = html_escape(&member.name);
        let role = if member.is_pet {
            "Pet"
        } else if member.is_child {
            "Child"
        } else {
            "Adult"
        };
        members_html.push_str(&format!(
            "<li><a href=\"familymember{idx}.html\">{mname}</a> ({role})</li>\n"
        ));
    }
    let house_link = if fam.house > 0 {
        "<p><a href=\"house.html\">House Details</a></p>\n"
    } else {
        ""
    };
    let scrap_link = if !fam.scrapbook.is_empty() {
        "<p><a href=\"scrapbook0.html\">Photo Album</a></p>\n"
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

fn render_member_html(fam: &FamilyExport, member: &FamilyMemberExport, idx: usize) -> String {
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
</html>\n",
        num = idx + 1,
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

fn render_neighborhood_index_html(neighborhood: &NeighborhoodExport) -> String {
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
        rows.push_str(&format!(
            "<li><a href=\"{folder}/familyhome.html\">{name}</a> &mdash; {addr} ({members} members, &sect;{worth})</li>\n",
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
    use std::sync::atomic::{AtomicU64, Ordering};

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

    fn sample_member(name: &str, bio: &str) -> FamilyMemberExport {
        FamilyMemberExport {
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
        }
    }

    #[test]
    fn skips_native_npc_and_system_family_ids() {
        for blocked in [0u16, 2000, 3000, 3005, 3010, 4000, 5000, 5500, 6000] {
            assert!(
                !is_exportable_family_id(blocked),
                "family {blocked} must be skipped (0x4e2efe..0x4e2f48)"
            );
        }
        for allowed in [1u16, 2, 10, 1999, 2001, 2999, 3011, 4001, 6001] {
            assert!(
                is_exportable_family_id(allowed),
                "family {allowed} should be exportable"
            );
        }
    }

    #[test]
    fn sanitizes_traversal_reserved_names_and_escapes_html() {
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
            html_escape("<script>alert(\"x\" & 'y')</script>"),
            "&lt;script&gt;alert(&quot;x&quot; &amp; &#39;y&#39;)&lt;/script&gt;"
        );
    }

    #[test]
    fn exports_self_contained_family_house_members_scrapbook_and_index() {
        let dir = TempDir::new("self-contained");
        let fam = FamilyExport {
            family_id: 7,
            family_name: "Alpha <Test>".into(),
            house: 5,
            lot_address: "5 Maple Lane".into(),
            lot_name: "Maple Cottage".into(),
            lot_description: "Sunny & \"bright\" <home>".into(),
            funds: 12_345,
            house_value: 20_000,
            net_worth: 32_345,
            members: vec![
                sample_member("Sim One", "Likes <b>books</b> & tea."),
                sample_member("Sim Two", "Enjoys painting."),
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
                    lot_address: "5 Maple Lane".into(),
                    member_count: 2,
                    net_worth: 32_345,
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
            export_family_and_neighborhood(&dir.0, None, Some(&fam), &nbhd).expect("export");
        assert!(report.neighborhood_dir.starts_with(&dir.0));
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
        assert!(home.contains("familymember0.html"));
        assert!(home.contains("familymember1.html"));
        assert!(home.contains("house.html"));
        assert!(home.contains("scrapbook0.html"));

        let house = fs::read_to_string(fam_dir.join("house.html")).expect("house");
        assert!(house.contains("Sunny &amp; &quot;bright&quot; &lt;home&gt;"));

        let m0 = fs::read_to_string(fam_dir.join("familymember0.html")).expect("member0");
        assert!(m0.contains("Likes &lt;b&gt;books&lt;/b&gt; &amp; tea."));

        let scrap = fs::read_to_string(fam_dir.join("scrapbook0.html")).expect("scrap");
        assert!(scrap.contains("Day &lt;1&gt; (Day 1)"));
        assert!(scrap.contains("Moved in &amp; unpacked!"));

        let index = fs::read_to_string(&report.index_path).expect("index");
        assert!(index.contains("Alpha_Test_5_Sim_Lane/familyhome.html"));
        assert!(
            !index.contains("System NPC"),
            "NPC family 2000 must be filtered out of index.html"
        );
    }

    #[test]
    fn substitutes_native_template_tokens_without_double_expansion() {
        let dir = TempDir::new("templates");
        let tpl_root = dir.0.join("templates");
        let house_tpl = tpl_root.join("5_Sim_Lane");
        fs::create_dir_all(&house_tpl).expect("tpl dir");
        fs::write(
            tpl_root.join("index.html"),
            "N=^^^^sims_neighborhood_numfamilies^^^^|U=^^^^sims_neighborhood_family1_targetURL^^^^|F=^^^^sims_neighborhood_family1_name^^^^",
        )
        .expect("index tpl");
        fs::write(
            house_tpl.join("familyhome.html"),
            "FAM=^^^^sims_family_name^^^^|M1=^^^^sims_family_member1_name^^^^|UNK=^^^^sims_unknown^^^^",
        )
        .expect("home tpl");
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
            members: vec![sample_member("Sim <A>", "Bio")],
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

        let report = export_family_and_neighborhood(&out_root, Some(&tpl_root), Some(&fam), &nbhd)
            .expect("export with templates");
        let fam_dir = report.family_dir.as_ref().expect("fam dir");
        let home = fs::read_to_string(fam_dir.join("familyhome.html")).expect("home");
        assert_eq!(
            home,
            "FAM=^^^^sims_game_edition^^^^ &amp; Co|M1=Sim &lt;A&gt;|UNK=^^^^sims_unknown^^^^"
        );
        assert!(fam_dir.join("thesims.css").is_file());
        let index = fs::read_to_string(&report.index_path).expect("index");
        assert!(index.starts_with("N=1|U="));
        assert!(index.contains("/familyhome.html|F=^^^^sims_game_edition^^^^ &amp; Co"));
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
            members: vec![],
            scrapbook: vec![],
        };
        let nbhd = NeighborhoodExport {
            neighborhood_id: "UserData".into(),
            slot: 1,
            families: vec![],
        };
        let report =
            export_family_and_neighborhood(&dir.0, None, Some(&npc), &nbhd).expect("export");
        assert!(report.family_dir.is_none());
        assert!(report.index_path.is_file());
    }
}
