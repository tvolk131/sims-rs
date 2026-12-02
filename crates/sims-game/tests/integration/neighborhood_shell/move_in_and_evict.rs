//! Move-in refusals, hover highlights, the evict and bulldoze chain, and
//! switching kinds.

use super::*;

fn mark_base_house_tutorial(shell: &mut NeighborhoodShell, house: u32) {
    let mut bytes = shell
        .store()
        .load_base_house("UserData", house)
        .expect("load base house")
        .expect("base house bytes");
    let mut pos = 64usize;
    let mut patched = false;
    while pos + 76 <= bytes.len() {
        let tag = &bytes[pos..pos + 4];
        let size = u32::from_be_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        assert!(size >= 76 && pos + size <= bytes.len());
        if tag == b"SIMI" {
            // 76-byte chunk header + 4 outer + 4 version + 4 "IMIS" + 26 * 2 bytes.
            let g26_off = pos + 76 + 12 + 26 * 2;
            bytes[g26_off..g26_off + 2].copy_from_slice(&1i16.to_le_bytes());
            patched = true;
            break;
        }
        pos += size;
    }
    assert!(patched, "base house {house} must contain a SIMI chunk");
    shell
        .store()
        .save_base_house("UserData", house, &bytes)
        .expect("save patched tutorial base house");
    shell
        .refresh_from_store()
        .expect("refresh tutorial metadata");
}

fn load_uitext_str_table(install_root: &Path, table_id: u16) -> Vec<String> {
    let install = sims_content::Install::detect(install_root).expect("detect install");
    let bytes = std::fs::read(install.file("GameData/UIText.iff").expect("UIText.iff"))
        .expect("read UIText.iff");
    let iff = sims_formats::iff::Iff::parse(bytes).expect("parse UIText.iff");
    let chunk = iff.get(b"STR#", table_id).expect("STR# chunk");
    let table =
        sims_formats::strings::StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk))
            .expect("parse STR#");
    (0..32)
        .map(|i| table.get(i, 1).unwrap_or("").to_owned())
        .collect()
}

#[test]
fn move_in_refusal_notices_and_hover_highlight_parity() {
    let Some(install) = crate::common::install_root() else {
        return;
    };
    let tmp_dir = crate::common::TempDir::new("sims-game-movein-notices");
    let saves = tmp_dir.join("saves.redb");
    let mut shell =
        NeighborhoodShell::open(install.clone(), saves, 1, true, vec![], Frames::default())
            .expect("open NeighborhoodShell");
    shell.resize([800, 600]);

    let move_in_strings = load_uitext_str_table(&install, 132);

    // Pick a Family Bin household and set its budget to 100 so built/vacant lots are unaffordable.
    let bin_fam_id = shell
        .family_bin_entries()
        .first()
        .expect("at least one Family Bin household")
        .id as u16;
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        nh.families.get_mut(&bin_fam_id).unwrap().budget = 100;
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("commit low budget");
    }
    shell.refresh_from_store().unwrap();
    mark_base_house_tutorial(&mut shell, 1);
    shell.start_move_in(bin_fam_id).expect("enter Move-In mode");

    // 1. Tutorial lot 1 (`GLOBAL_26 != 0`) -> refuses with `STR# 132[16..17]`
    //    and suppresses hover highlight (`0x558614`, `0x55c787`).
    if let Some(tut_pt) = find_lot_hit_point(&shell, 1) {
        shell.hover(tut_pt);
        assert!(
            !shell.should_highlight_hovered_lot(),
            "tutorial lot 1 must not highlight in Move-In mode"
        );
        shell.press(tut_pt);
        shell.release(tut_pt);
        let msg = shell
            .shell_dialog_message()
            .expect("tutorial Move-In notice");
        assert_eq!(msg.buttons.len(), 1);
        assert_eq!(msg.title, move_in_strings[16]);
        assert_eq!(msg.text, move_in_strings[17]);
        shell.key_dialog(DialogKey::Enter);
    }

    // 2. Occupied residential lot 5 -> refuses with `STR# 132[14..15]` and no highlight.
    let occ_pt = find_lot_hit_point(&shell, 5).expect("lot 5 hit point");
    shell.hover(occ_pt);
    assert!(
        !shell.should_highlight_hovered_lot(),
        "occupied lot 5 must not highlight in Move-In mode"
    );
    shell.press(occ_pt);
    shell.release(occ_pt);
    let msg = shell
        .shell_dialog_message()
        .expect("occupied Move-In notice");
    assert_eq!(msg.buttons.len(), 1);
    assert_eq!(msg.title, move_in_strings[14]);
    assert_eq!(msg.text, move_in_strings[15]);
    shell.key_dialog(DialogKey::Enter);

    // 3. Vacant residential lot 4 with $100 budget -> refuses with `STR# 132[2..3]` and no highlight.
    let vac_pt = find_lot_hit_point(&shell, 4).expect("lot 4 hit point");
    shell.hover(vac_pt);
    assert!(
        !shell.should_highlight_hovered_lot(),
        "unaffordable vacant lot 4 must not highlight in Move-In mode"
    );
    shell.press(vac_pt);
    shell.release(vac_pt);
    let msg = shell
        .shell_dialog_message()
        .expect("unaffordable Move-In notice");
    assert_eq!(msg.buttons.len(), 1);
    assert_eq!(msg.title, move_in_strings[2]);
    assert_eq!(msg.text, move_in_strings[3]);
    shell.key_dialog(DialogKey::Enter);

    // 4. Community lot on Neighborhood 1 -> `STR# 132[12..13]` and no highlight.
    if let Some(comm_lot) = shell
        .map()
        .lots
        .iter()
        .find(|l| {
            !shell.stored_neighborhood().is_residential(u32::from(l.id))
                && find_lot_hit_point(&shell, l.id).is_some()
        })
        .map(|l| l.id)
    {
        let comm_pt = find_lot_hit_point(&shell, comm_lot).unwrap();
        shell.hover(comm_pt);
        assert!(
            !shell.should_highlight_hovered_lot(),
            "community lot {comm_lot} must not highlight in Move-In mode"
        );
        shell.press(comm_pt);
        shell.release(comm_pt);
        let msg = shell
            .shell_dialog_message()
            .expect("community Move-In notice");
        assert_eq!(msg.buttons.len(), 1);
        assert_eq!(msg.title, move_in_strings[12]);
        assert_eq!(msg.text, move_in_strings[13]);
        shell.key_dialog(DialogKey::Enter);
    }

    // 5. Boost funds and re-enter Move-In -> vacant lot 4 now highlights!
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        nh.families.get_mut(&bin_fam_id).unwrap().budget = 50_000;
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("commit high budget");
    }
    shell.refresh_from_store().unwrap();
    shell.start_move_in(bin_fam_id).unwrap();
    shell.hover(vac_pt);
    assert!(
        shell.should_highlight_hovered_lot(),
        "affordable vacant residential lot 4 must highlight in Move-In mode"
    );

    // 6. Switch to MagicTown: non-residential lot (93..=98) refuses with
    //    `STR# 132[22..23]` (`cWinMagicTown::MoveInClick` `0x5560d7..0x5560e5`) and no highlight.
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::MagicTown)
        .expect("switch to MagicTown");
    shell.start_move_in(bin_fam_id).unwrap();
    if let Some(mt_comm) = (93u16..=98).find(|&id| find_lot_hit_point(&shell, id).is_some()) {
        let mt_pt = find_lot_hit_point(&shell, mt_comm).unwrap();
        shell.hover(mt_pt);
        assert!(
            !shell.should_highlight_hovered_lot(),
            "community lot {mt_comm} must not highlight in Move-In mode"
        );
        shell.press(mt_pt);
        shell.release(mt_pt);
        let msg = shell
            .shell_dialog_message()
            .expect("community Move-In notice on MagicTown");
        assert_eq!(msg.buttons.len(), 1);
        assert_eq!(msg.title, move_in_strings[22]);
        assert_eq!(msg.text, move_in_strings[23]);
        shell.key_dialog(DialogKey::Enter);
    }
}

#[test]
fn evict_bulldoze_two_step_chain_tutorial_and_trip_guards() {
    let Some(install) = crate::common::install_root() else {
        return;
    };
    let tmp_dir = crate::common::TempDir::new("sims-game-evict-chain");
    let saves = tmp_dir.join("saves.redb");
    let mut shell =
        NeighborhoodShell::open(install.clone(), saves, 1, true, vec![], Frames::default())
            .expect("open NeighborhoodShell");
    shell.resize([800, 600]);

    let bulldoze_strings = load_uitext_str_table(&install, 131);
    let move_in_strings = load_uitext_str_table(&install, 132);
    mark_base_house_tutorial(&mut shell, 1);
    let bdoze_btn = find_bar_button_point(&shell, BarButton::Bulldoze);
    shell.press(bdoze_btn);
    shell.release(bdoze_btn);
    assert_eq!(shell.neighborhood_state().mode, NeighborhoodMode::Bulldoze);

    // 1. Tutorial lot 1 refuses Bulldoze/Evict with `STR# 131[12..13]` and does not highlight.
    if let Some(tut_pt) = find_lot_hit_point(&shell, 1) {
        shell.hover(tut_pt);
        assert!(
            !shell.should_highlight_hovered_lot(),
            "tutorial lot 1 must not highlight in Bulldoze mode"
        );
        shell.press(tut_pt);
        shell.release(tut_pt);
        let msg = shell
            .shell_dialog_message()
            .expect("tutorial bulldoze notice");
        assert_eq!(msg.buttons.len(), 1);
        assert_eq!(msg.title, bulldoze_strings[12]);
        assert_eq!(msg.text, bulldoze_strings[13]);
        shell.key_dialog(DialogKey::Enter);
    }

    // 2. Unbuilt vacant lot (`SIMI` global 22 == 0, e.g. lot 50/51/65/79) does
    //    not highlight in Bulldoze or Rezone mode (`0x55c775`, `0x55c792`), and
    //    clicking it on the main map opens `STR# 132[4..5]` regardless of zoning (`0x55888b`).
    let unbuilt_lot = [50u16, 51, 65, 79]
        .into_iter()
        .find(|&id| find_lot_hit_point(&shell, id).is_some())
        .expect("at least one unbuilt lot (g22 == 0) exists on main map");
    let empty_pt = find_lot_hit_point(&shell, unbuilt_lot).expect("unbuilt lot hit point");
    shell.hover(empty_pt);
    assert!(
        !shell.should_highlight_hovered_lot(),
        "unbuilt vacant lot {unbuilt_lot} must not highlight in Bulldoze mode"
    );
    shell.press(empty_pt);
    shell.release(empty_pt);
    let msg = shell
        .shell_dialog_message()
        .expect("empty lot bulldoze notice");
    assert_eq!(msg.buttons.len(), 1);
    assert_eq!(msg.title, move_in_strings[4]);
    assert_eq!(msg.text, move_in_strings[5]);
    shell.key_dialog(DialogKey::Enter);

    // Check Rezone hover parity (`0x55c792 -> 0x55c775`): unbuilt vacant lot does not highlight.
    shell.press(bdoze_btn);
    shell.release(bdoze_btn);
    assert_eq!(shell.neighborhood_state().mode, NeighborhoodMode::Normal);
    let rezone_btn = find_bar_button_point(&shell, BarButton::Rezone);
    shell.press(rezone_btn);
    shell.release(rezone_btn);
    assert_eq!(shell.neighborhood_state().mode, NeighborhoodMode::Rezone);
    shell.hover(empty_pt);
    assert!(
        !shell.should_highlight_hovered_lot(),
        "unbuilt vacant lot {unbuilt_lot} must not highlight in Rezone mode"
    );
    shell.press(rezone_btn);
    shell.release(rezone_btn);
    shell.press(bdoze_btn);
    shell.release(bdoze_btn);
    assert_eq!(shell.neighborhood_state().mode, NeighborhoodMode::Bulldoze);

    // 3. Resident away on a trip (`secondary_house != 0`) -> refuses with `STR# 131[17]`/`[16]`.
    let lot5_pt = find_lot_hit_point(&shell, 5).expect("lot 5 hit point");
    let lot5_fam_id = shell
        .stored_neighborhood()
        .family_in(5)
        .expect("lot 5 occupied")
        .0;
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        nh.families
            .get_mut(&lot5_fam_id)
            .unwrap()
            .set_secondary_house(21);
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("mark family away at lot 21");
    }
    shell.refresh_from_store().unwrap();
    shell.press(lot5_pt);
    shell.release(lot5_pt);
    let msg = shell
        .shell_dialog_message()
        .expect("away-family bulldoze notice");
    assert_eq!(msg.buttons.len(), 1);
    assert_eq!(msg.title, bulldoze_strings[17]);
    assert_eq!(msg.text, bulldoze_strings[16]);
    shell.key_dialog(DialogKey::Enter);

    // 4. Visitor present on destination lot 21 (`NeighborhoodKind::Downtown`) ->
    //    refuses with 1-button `STR# 131[19]`/`[20]`.
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Downtown)
        .expect("switch to destination map");
    let dt_bdoze_btn = sims_ui::travel::TravelLayout::compute(800, 600, shell.travel_state())
        .controls
        .iter()
        .find(|c| c.control == sims_ui::travel::TravelControl::Bulldoze)
        .map(|c| [c.rect.x + c.rect.width / 2, c.rect.y + c.rect.height / 2])
        .expect("destination bulldoze button");
    shell.press(dt_bdoze_btn);
    shell.release(dt_bdoze_btn);
    let lot21_pt = find_lot_hit_point(&shell, 21).expect("lot 21 hit point");
    shell.press(lot21_pt);
    shell.release(lot21_pt);
    let msg = shell
        .shell_dialog_message()
        .expect("visiting-family bulldoze notice");
    assert_eq!(msg.buttons.len(), 1);
    assert_eq!(msg.title, bulldoze_strings[19]);
    assert_eq!(msg.text, bulldoze_strings[20]);
    shell.key_dialog(DialogKey::Enter);

    // Clear the simulated trip and check built destination lot 21 prompts `STR# 131[14..15]`.
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        nh.families
            .get_mut(&lot5_fam_id)
            .unwrap()
            .set_secondary_house(0);
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("clear simulated trip");
    }
    shell.refresh_from_store().unwrap();
    shell.press(lot21_pt);
    shell.release(lot21_pt);
    let msg = shell
        .shell_dialog_message()
        .expect("destination built lot bulldoze confirm");
    assert_eq!(msg.buttons.len(), 2);
    assert_eq!(msg.title, bulldoze_strings[14]);
    assert_eq!(msg.text, bulldoze_strings[15]);
    shell.key_dialog(DialogKey::Escape);

    // 4b. Visitor present on `NeighborhoodKind::Vacation` lot 40 (`0x56a317..0x56a3a6`):
    //     prompts 2-button `STR# 131[19]` / `[18]`, chains into `STR# 131[14..15]`,
    //     and answering No returns the household home (clearing both `secondary_house`
    //     and `FAMILY_FLAG_BIT_3` at `0x427920..0x427932`) and saves destination cleanup
    //     while keeping lot 40 standing.
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        let fam = nh.families.get_mut(&lot5_fam_id).unwrap();
        fam.set_secondary_house(40);
        fam.flags |= sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3;
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("mark family visiting lot 40");
    }
    shell.refresh_from_store().unwrap();
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Vacation)
        .expect("switch to vacation destination map");
    let vac_bdoze_btn = sims_ui::travel::TravelLayout::compute(800, 600, shell.travel_state())
        .controls
        .iter()
        .find(|c| c.control == sims_ui::travel::TravelControl::Bulldoze)
        .map(|c| [c.rect.x + c.rect.width / 2, c.rect.y + c.rect.height / 2])
        .expect("vacation bulldoze button");
    shell.press(vac_bdoze_btn);
    shell.release(vac_bdoze_btn);
    let lot40_pt = find_lot_hit_point(&shell, 40).expect("lot 40 hit point");
    shell.press(lot40_pt);
    shell.release(lot40_pt);
    let vac_msg = shell
        .shell_dialog_message()
        .expect("vacation visitor eviction confirm");
    assert_eq!(vac_msg.buttons.len(), 2);
    assert_eq!(vac_msg.title, bulldoze_strings[19]);
    assert_eq!(vac_msg.text, bulldoze_strings[18]);
    shell.key_dialog(DialogKey::Enter);
    if let Some(vac_bdoze_msg) = shell.shell_dialog_message() {
        assert_eq!(vac_bdoze_msg.buttons.len(), 2);
        assert_eq!(vac_bdoze_msg.title, bulldoze_strings[14]);
        assert_eq!(vac_bdoze_msg.text, bulldoze_strings[15]);
        shell.key_dialog(DialogKey::Escape);
    }
    assert!(!shell.has_dialog());
    let fam_after_vac = &shell.stored_neighborhood().families[&lot5_fam_id];
    assert_eq!(
        fam_after_vac.secondary_house(),
        0,
        "vacation visitor eviction must return visiting household home"
    );
    assert_eq!(
        fam_after_vac.flags & sims_sim::neighborhood_store::FAMILY_FLAG_BIT_3,
        0,
        "vacation visitor eviction must clear family flag bit 3 (0x427920..0x427932)"
    );
    assert!(
        shell
            .store()
            .load_saved_lot("UserData", 40)
            .unwrap()
            .is_some(),
        "vacation return-only eviction must save cleaned destination lot state"
    );

    // 5. Return to main map and test two-step Evict -> `STR# 131[0..1]` chain on built
    //    lot 5: answering Yes evicts, demolishes, and triggers HTML export (`0x4e29c8`).
    let export_root = tmp_dir.join("evict-bulldoze-html");
    shell.set_html_export_root(Some(export_root.clone()));
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Unleashed)
        .expect("return to main map");
    let bdoze_btn = find_bar_button_point(&shell, BarButton::Bulldoze);
    shell.press(bdoze_btn);
    shell.release(bdoze_btn);
    shell.hover(lot5_pt);
    assert!(
        shell.should_highlight_hovered_lot(),
        "occupied built lot 5 must highlight in Bulldoze mode"
    );
    shell.press(lot5_pt);
    shell.release(lot5_pt);
    let evict_msg = shell.shell_dialog_message().expect("Evict confirm");
    assert_eq!(evict_msg.title, bulldoze_strings[2]);
    assert_eq!(evict_msg.buttons.len(), 2);

    // Confirm Evict (Yes) -> chains into `STR# 131[0..1]`.
    shell.key_dialog(DialogKey::Enter);
    let bdoze_msg = shell
        .shell_dialog_message()
        .expect("Evict on built lot must chain into STR# 131[0..1] confirm");
    assert_eq!(bdoze_msg.title, bulldoze_strings[0]);
    assert_eq!(bdoze_msg.text, bulldoze_strings[1]);
    assert_eq!(bdoze_msg.buttons.len(), 2);

    // Answer Yes -> household evicted, house demolished, and HTML exported.
    shell.key_dialog(DialogKey::Enter);
    assert!(!shell.has_dialog());
    assert!(shell.stored_neighborhood().family_in(5).is_none());
    assert!(
        shell
            .family_bin_entries()
            .iter()
            .any(|e| e.id == u32::from(lot5_fam_id)),
        "evicted household must be in Family Bin"
    );
    assert!(
        export_root.join("UserData").join("index.html").is_file(),
        "Evict + Bulldoze must trigger option-gated HTML export (0x4e29c8)"
    );
    let saved_lot5 = shell
        .store()
        .load_saved_lot("UserData", 5)
        .unwrap()
        .expect("bulldozed lot 5 saved");
    let decoded_lot5 = sims_vm::boot::save::Saved::decode(&saved_lot5).unwrap();
    assert_eq!(
        decoded_lot5.world().budget.objects_value,
        0,
        "Yes on chained STR# 131[0..1] must clear all valued objects"
    );
    assert_eq!(
        decoded_lot5.world().budget.architecture_value,
        0,
        "Yes on chained STR# 131[0..1] must demolish all architecture"
    );

    // 6. Test the No/Escape branch of chained Evict -> `STR# 131[0..1]` on occupied
    //    built lot 7: answering No still evicts the household while keeping the
    //    house architecture standing (`0x5589bf..0x558a2f`).
    let lot7_pt = find_lot_hit_point(&shell, 7).expect("lot 7 hit point");
    let lot7_fam_id = shell
        .stored_neighborhood()
        .family_in(7)
        .expect("lot 7 occupied")
        .0;
    shell.press(lot7_pt);
    shell.release(lot7_pt);
    let evict7_msg = shell.shell_dialog_message().expect("lot 7 Evict confirm");
    assert_eq!(evict7_msg.title, bulldoze_strings[2]);
    shell.key_dialog(DialogKey::Enter);
    let bdoze7_msg = shell
        .shell_dialog_message()
        .expect("lot 7 Evict chains into STR# 131[0..1]");
    assert_eq!(bdoze7_msg.title, bulldoze_strings[0]);
    shell.key_dialog(DialogKey::Escape);
    assert!(!shell.has_dialog());
    assert!(shell.stored_neighborhood().family_in(7).is_none());
    assert!(
        shell
            .family_bin_entries()
            .iter()
            .any(|e| e.id == u32::from(lot7_fam_id)),
        "answering No on chained STR# 131[0..1] must still evict household to Family Bin"
    );
    let saved_lot7 = shell
        .store()
        .load_saved_lot("UserData", 7)
        .unwrap()
        .expect("evicted lot 7 saved");
    let decoded_lot7 = sims_vm::boot::save::Saved::decode(&saved_lot7).unwrap();
    assert!(
        decoded_lot7.world().budget.architecture_value > 0,
        "answering No on chained STR# 131[0..1] must keep the house standing"
    );

    // 7. Stale confirmation fence: open vacant-lot Bulldoze confirmation on lot 7,
    //    move a household into lot 7 directly via the store while the dialog is open,
    //    then confirm -> fence must reject the stale confirmation with `STR# 131[10..11]`
    //    and leave the newly moved-in household intact!
    let lot7_vacant_pt = find_lot_hit_point(&shell, 7).expect("vacant lot 7 hit point");
    shell.press(lot7_vacant_pt);
    shell.release(lot7_vacant_pt);
    let stale_confirm = shell
        .shell_dialog_message()
        .expect("vacant built lot 7 opens ConfirmBulldoze");
    assert_eq!(stale_confirm.buttons.len(), 2);
    assert_eq!(stale_confirm.title, bulldoze_strings[0]);
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        nh.families.get_mut(&lot7_fam_id).unwrap().budget = 100_000;
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("boost funds");
    }
    sims_vm::lifecycle::move_in(&install, shell.store(), "UserData", lot7_fam_id, 7)
        .expect("concurrent move_in into lot 7");
    shell.key_dialog(DialogKey::Enter);
    let err_notice = shell
        .shell_dialog_message()
        .expect("stale ConfirmBulldoze must open STR# 131[10..11] error notice");
    assert_eq!(err_notice.buttons.len(), 1);
    assert_eq!(err_notice.title, bulldoze_strings[10]);
    assert_eq!(err_notice.text, bulldoze_strings[11]);
    shell.key_dialog(DialogKey::Enter);
    let live_after_stale = shell
        .store()
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap();
    assert_eq!(
        live_after_stale.family_in(7).map(|(id, _)| id),
        Some(lot7_fam_id),
        "stale Bulldoze confirmation must not evict a newly moved-in household"
    );
}

#[test]
fn switch_kind_clears_open_modals_and_album_skips_townie_family_zero() {
    let Some(install) = crate::common::install_root() else {
        return;
    };
    let tmp_dir = crate::common::TempDir::new("sims-game-modal-album-cleanup");
    let saves = tmp_dir.join("saves.redb");
    let mut shell = NeighborhoodShell::open(install, saves, 1, true, vec![], Frames::default())
        .expect("open NeighborhoodShell");
    shell.resize([800, 600]);

    // 1. Opening Photo Album from Neighborhood map with no hovered/selected lot
    //    must skip family 0 (townie pool) and open a real playable household's album.
    assert!(
        shell.stored_neighborhood().families.contains_key(&0),
        "imported UserData contains family 0 (townie pool)"
    );
    shell
        .open_photo_album()
        .expect("open_photo_album on Neighborhood map must skip family 0");
    assert!(shell.has_dialog(), "photo album modal should be open");

    // 2. Switching map kind must close the open photo album so no stale modal leaks.
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Downtown)
        .expect("switch to destination map");
    assert!(
        !shell.has_dialog(),
        "switch_kind must close open photo album modal"
    );

    // 3. Also verify a shell dialog (Quit confirmation) is cleared by switch_kind.
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Unleashed)
        .expect("switch back to main map");
    let quit_btn = find_bar_button_point(&shell, BarButton::Quit);
    shell.press(quit_btn);
    shell.release(quit_btn);
    assert!(shell.has_shell_dialog(), "Quit button opens shell dialog");
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Downtown)
        .expect("switch to destination map while dialog open");
    assert!(
        !shell.has_shell_dialog(),
        "switch_kind must clear any open shell dialog"
    );

    // 4. Verify `switch_kind` also closes an open co-op lobby modal.
    shell.open_coop_lobby(None);
    assert!(shell.coop_lobby_open() && shell.has_dialog());
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Unleashed)
        .expect("switch back while co-op lobby open");
    assert!(
        !shell.coop_lobby_open() && !shell.has_dialog(),
        "switch_kind must close open co-op lobby"
    );

    // 5. Hovering a lot whose family record is family 0 must still fall back to a
    //    playable household rather than failing on family_id == 0.
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let (inst, rev) = (nh.instance_id, nh.revision);
        nh.families.get_mut(&0).unwrap().house = 4;
        nh.revision = nh.revision.saturating_add(1);
        shell
            .store()
            .save_neighborhood_checked("UserData", inst, rev, &nh)
            .unwrap()
            .expect("associate family 0 with lot 4");
    }
    shell.refresh_from_store().unwrap();
    let lot4_pt = find_lot_hit_point(&shell, 4).expect("lot 4 hit point");
    shell.hover(lot4_pt);
    assert_eq!(shell.hovered_lot_id(), Some(4));
    shell
        .open_photo_album()
        .expect("open_photo_album must skip hovered lot assigned to family 0");
    assert!(shell.has_dialog());
}
