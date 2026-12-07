//! Auto-saving the home lot, exporting HTML, and the family bin's
//! Export button.

use super::*;

#[test]
fn pump_auto_save_persists_home_lot_once_and_respects_fences() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping pump_auto_save integration test");
        return;
    };
    let install = PathBuf::from(root);
    let tmp_dir = crate::common::TempDir::new("autosave-req");
    let saves_path = tmp_dir.join("saves.redb");

    let mut shell = NeighborhoodShell::open(
        install.clone(),
        saves_path.clone(),
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("open neighborhood shell");

    let occupied_lot = shell
        .map()
        .lots
        .iter()
        .find(|l| matches!(l.status, LotStatus::Occupied { .. }))
        .expect("occupied residential lot")
        .id as u32;
    shell.enter_lot(occupied_lot).expect("enter occupied lot");
    assert_eq!(shell.screen(), ScreenKind::Lot);

    // No request pending initially.
    assert!(!shell.pump_auto_save());

    // Advance one tick so the lot is dirty, then set the transient simulator
    // auto-save flag (`cSimulator + 0xe0`) and drain via `pump_auto_save()`.
    assert!(
        shell
            .store()
            .load_saved_lot("UserData", occupied_lot)
            .expect("query saved lot before")
            .is_none(),
        "no saved lot blob should exist before auto-save"
    );
    let rev_before = shell
        .store()
        .load_neighborhood("UserData")
        .expect("load nh before")
        .expect("UserData")
        .revision;
    let expected_globals = {
        let game = shell.game_mut().expect("active lot");
        game.run(1);
        game.lot_mut().request_auto_save();
        assert!(game.auto_save_requested());
        game.lot().world().globals.clone()
    };

    // While Save Manager is open, `pump_auto_save()` must defer without
    // clearing the request or writing behind the captured slot list.
    assert!(shell.open_save_manager(None));
    assert!(
        !shell.pump_auto_save(),
        "Save Manager modal must defer auto-save"
    );
    assert!(
        shell.game().expect("active lot").auto_save_requested(),
        "deferral during Save Manager must preserve cSimulator+0xe0"
    );
    assert!(
        shell
            .store()
            .load_saved_lot("UserData", occupied_lot)
            .expect("query saved lot during modal")
            .is_none(),
        "deferred auto-save must not write while Save Manager is open"
    );
    shell.close_save_manager();

    assert!(
        shell.pump_auto_save(),
        "pump_auto_save must save and redraw once Save Manager closes"
    );
    {
        let game = shell.game_mut().expect("active lot");
        assert!(
            !game.auto_save_requested(),
            "pump_auto_save must clear cSimulator+0xe0 immediately (0x46dabf)"
        );
        assert!(
            !game.dirty(),
            "successful auto-save must clear dirty flag (0x4f28ab)"
        );
    }
    let rev_after = shell
        .store()
        .load_neighborhood("UserData")
        .expect("load nh after")
        .expect("UserData")
        .revision;
    assert!(
        rev_after > rev_before,
        "auto-save must advance neighborhood revision ({rev_before} -> {rev_after})"
    );
    let saved_bytes = shell
        .store()
        .load_saved_lot("UserData", occupied_lot)
        .expect("load saved lot")
        .expect("auto-save must persist the lot into the neighborhood store");
    let saved = sims_vm::boot::save::Saved::decode(&saved_bytes).expect("decode saved lot");
    assert_eq!(saved.world().globals, expected_globals);
    // Calling `pump_auto_save()` again with no new request is a no-op.
    assert!(!shell.pump_auto_save());

    drop(shell);
    drop(tmp_dir);
}

#[test]
#[allow(clippy::disallowed_methods)]
fn export_html_writes_family_and_index_when_enabled_and_skips_when_disabled() {
    let Some(install) = crate::common::install_root() else {
        return;
    };
    let tmp_dir = crate::common::TempDir::new("sims-game-export-html");
    let saves = tmp_dir.join("saves.redb");
    let export_root = tmp_dir.join("web-pages");
    let mut shell = NeighborhoodShell::open(install, saves, 1, true, vec![], Frames::default())
        .expect("open NeighborhoodShell");
    shell.resize([800, 600]);
    shell.set_html_export_root(Some(export_root.clone()));

    let occupied_lot = shell
        .stored_neighborhood()
        .families
        .values()
        .find(|f| f.house > 0 && !f.members.is_empty())
        .map(|f| f.house as u32)
        .expect("at least one occupied residential lot");
    shell.enter_lot(occupied_lot).expect("enter occupied lot");

    // 1. With Export HTML enabled (default), saving writes `<export_root>/UserData/index.html`
    //    and `<family_folder>/familyhome.html`, `house.html`, and `familymember0.html`.
    assert!(shell.game().expect("active lot").options().play.export_html);
    shell.save_current_lot().expect("save with export_html on");
    let nh_dir = export_root.join("UserData");
    let index_path = nh_dir.join("index.html");
    assert!(
        index_path.is_file(),
        "Export HTML enabled must write UserData/index.html"
    );
    let mut family_dirs: Vec<_> = std::fs::read_dir(&nh_dir)
        .expect("read nh_dir")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    family_dirs.sort();
    assert_eq!(family_dirs.len(), 1, "one family folder should be exported");
    let fam_dir = &family_dirs[0];
    assert!(fam_dir.join("familyhome.html").is_file());
    assert!(fam_dir.join("house.html").is_file());
    assert!(fam_dir.join("familymember1.html").is_file());
    let exported_home =
        std::fs::read_to_string(fam_dir.join("familyhome.html")).expect("read familyhome");
    assert!(
        !exported_home.contains("^^^^sims_"),
        "exported native template must not leak unresolved tokens"
    );

    // 2. Disable Export HTML via the Options Play tab checkbox and point at a
    //    fresh export folder: saving must NOT write any HTML files.
    let disabled_root = tmp_dir.join("web-pages-disabled");
    shell.set_html_export_root(Some(disabled_root.clone()));
    {
        let game = shell.game_mut().expect("active lot");
        game.set_mode(sims_ui::command::Mode::Options);
        let _ = game.render();
        let play_tab = game
            .panel()
            .iter()
            .find(|i| {
                i.command
                    == Some(sims_ui::command::Command::OpenOptionsTab(
                        sims_ui::command::OptionsTab::Play,
                    ))
            })
            .map(|i| [i.rect.x + i.rect.width / 2, i.rect.y + i.rect.height / 2])
            .expect("Play options tab");
        let _ = game.press(play_tab);
        let _ = game.render();
        let export_cb = game
            .panel()
            .iter()
            .find(|i| {
                i.command
                    == Some(sims_ui::command::Command::ToggleOption(
                        sims_ui::command::OptionsToggle::ExportHtml,
                    ))
            })
            .map(|i| [i.rect.x + i.rect.width / 2, i.rect.y + i.rect.height / 2])
            .expect("Export HTML checkbox");
        let _ = game.press(export_cb);
        assert!(!game.options().play.export_html);
    }
    shell.save_current_lot().expect("save with export_html off");
    assert!(
        !disabled_root.exists(),
        "Export HTML disabled must not create export directory or files"
    );

    drop(shell);
    drop(tmp_dir);
}

/// The files in `dir`, sorted so the listing does not depend on the
/// filesystem.
#[allow(clippy::disallowed_methods)]
fn sorted_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("export dir made")
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    files
}

/// The Family Bin's Export button, clicked like a player would: select a
/// family, press and release Export, and the shell writes
/// `<saves>.userdata/<neighborhood>/Export/<Name>_<id>.FAM`, says so in a
/// notice, and offers the file in the Import picker.
#[test]
fn family_bin_export_button_writes_an_importable_fam_and_says_where() {
    use sims_ui::family_bin::{FamilyBinButton, FamilyBinLayout, FamilyBinMode};
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping Family Bin export");
        return;
    };
    let install = PathBuf::from(root);
    let (tmp_dir, saves_path) = temp_redb("bin-export");
    let mut shell = NeighborhoodShell::open(
        install,
        saves_path.clone(),
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("NeighborhoodShell opens");
    shell.resize([800, 600]);
    shell.open_family_bin();
    assert_eq!(shell.screen(), ScreenKind::FamilyBin);
    let entries = shell.family_bin_entries().to_vec();
    assert!(
        !entries.is_empty(),
        "the stock neighborhood has bin families"
    );
    let layout = FamilyBinLayout::compute(800, 600, entries.len(), 0, FamilyBinMode::Standard);
    let centre = |r: sims_ui::frame::Rect| [r.x + r.width / 2, r.y + r.height / 2];

    // Export is disabled until a family is chosen.
    let export = layout
        .button_rect(FamilyBinButton::ExportFamily)
        .expect("Export button rect");
    shell.press(centre(export));
    shell.release(centre(export));
    let export_dir = shell.family_export_dir();
    assert!(
        !export_dir.exists(),
        "nothing is exported with no family selected"
    );

    // Select the first row, then Export.
    let row = centre(layout.row_rects[0]);
    shell.press(row);
    shell.release(row);
    let family = entries[0].clone();
    shell.press(centre(export));
    shell.release(centre(export));

    let id = u16::try_from(family.id).unwrap();
    let files = sorted_files(&export_dir);
    assert_eq!(
        files.len(),
        1,
        "exactly one file, no partial left: {files:?}"
    );
    let path = &files[0];
    assert!(
        path.starts_with(sims_game::user_files::userdata_dir(&saves_path)),
        "exports go beside the saves file, never into the install: {}",
        path.display()
    );
    let file_name = path.file_name().unwrap().to_str().unwrap();
    assert!(
        file_name.ends_with(&format!("_{id}.FAM")),
        "named <Name>_<id>.FAM: {file_name}"
    );
    let bytes = std::fs::read(path).unwrap();
    let parsed = sims_formats::family_file::FamilyFile::parse(&bytes).expect("export parses");
    assert_eq!(parsed.export_info.family_id, id);
    assert!(
        parsed.export_info.member_ids.iter().any(|&m| m != 0),
        "the export carries its members"
    );

    // The player is told where it went.
    assert!(shell.has_dialog(), "a notice reports the export");
    let note = shell.note().expect("status note");
    assert!(
        note.contains(&path.display().to_string()),
        "the notice names the file: {note}"
    );

    // The Import picker offers it back.
    assert!(shell.importable_family_paths().contains(path));
    assert!(shell.has_importable_family());

    // Exporting again replaces the file rather than adding a second.
    shell.export_family(id).expect("re-export");
    assert_eq!(sorted_files(&export_dir), files);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

/// A saved lot of a format this build does not read refuses lot entry with
/// its own words, and names the `--saves` file and how to start fresh.
#[test]
fn a_lot_saved_in_another_format_names_the_save_file_on_entry() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping the save file hint test");
        return;
    };
    let install = PathBuf::from(root);
    let tmp_dir = crate::common::TempDir::new("save-file-hint");
    let saves_path = tmp_dir.join("saves.redb");
    let mut shell = NeighborhoodShell::open(
        install,
        saves_path.clone(),
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("open neighborhood shell");
    let occupied_lot = shell
        .map()
        .lots
        .iter()
        .find(|l| matches!(l.status, LotStatus::Occupied { .. }))
        .expect("occupied residential lot")
        .id as u32;

    // A saved lot whose header names an older layout.
    let mut stale = Vec::new();
    stale.extend_from_slice(&(sims_vm::boot::save::FORMAT - 1).to_le_bytes());
    stale.extend_from_slice(&sims_sim::SNAPSHOT_FORMAT.to_le_bytes());
    stale.extend_from_slice(&[0; 16]);
    let id = shell.neighborhood_id().to_owned();
    let state = shell.stored_neighborhood().clone();
    shell
        .store()
        .save_lot_and_neighborhood(&id, occupied_lot, &stale, &state)
        .expect("write the stale lot");

    let err = shell
        .enter_lot(occupied_lot)
        .expect_err("the stale lot refuses entry");
    let expected = format!(
        "save format {} with world format {}, expected {}",
        sims_vm::boot::save::FORMAT - 1,
        sims_sim::SNAPSHOT_FORMAT,
        sims_vm::boot::save::FORMAT,
    );
    assert!(err.contains(&expected), "the store's words stay: {err}");
    assert!(
        err.contains(&format!("(save file: {}", saves_path.display())),
        "names the save file: {err}"
    );
    assert!(err.contains("--saves <new file>"), "says how: {err}");
    assert_eq!(shell.screen(), ScreenKind::Neighborhood);
}

/// A travel envelope that does not decode refuses lot entry in its own
/// words, not as a lot format mismatch. Another envelope version names the
/// save file; a corrupt envelope of the current version does not, as a
/// fresh file would not fix a build's own record.
#[test]
fn a_travel_envelope_that_does_not_decode_refuses_entry_in_its_own_words() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping the travel envelope entry test");
        return;
    };
    let install = PathBuf::from(root);
    let tmp_dir = crate::common::TempDir::new("travel-envelope-hint");
    let saves_path = tmp_dir.join("saves.redb");
    let mut shell = NeighborhoodShell::open(
        install,
        saves_path.clone(),
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("open neighborhood shell");
    let lot = shell
        .map()
        .lots
        .iter()
        .find(|l| matches!(l.status, LotStatus::Occupied { .. }))
        .expect("occupied residential lot")
        .id as u32;
    let id = shell.neighborhood_id().to_owned();
    let write = |shell: &NeighborhoodShell, version: u32| {
        let mut bytes = b"TRVL".to_vec();
        bytes.extend_from_slice(&version.to_le_bytes());
        bytes.extend_from_slice(&[0xff; 4]);
        let state = shell.stored_neighborhood().clone();
        shell
            .store()
            .save_lot_and_neighborhood(&id, lot, &bytes, &state)
            .expect("write the envelope");
    };

    write(&shell, 0);
    let err = shell.enter_lot(lot).expect_err("version 0 refuses entry");
    assert!(
        err.contains("unsupported travel envelope version 0 (expected "),
        "the envelope's words: {err}"
    );
    assert!(
        err.contains(&format!("(save file: {}", saves_path.display())),
        "names the save file: {err}"
    );
    let current: u32 = err
        .split("(expected ")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .and_then(|n| n.parse().ok())
        .expect("the current envelope version");

    write(&shell, current);
    let err = shell
        .enter_lot(lot)
        .expect_err("a corrupt envelope refuses entry");
    assert!(err.contains("corrupt travel envelope"), "{err}");
    assert!(!err.contains("(save file: "), "no fresh-file hint: {err}");
    assert_eq!(shell.screen(), ScreenKind::Neighborhood);
}
