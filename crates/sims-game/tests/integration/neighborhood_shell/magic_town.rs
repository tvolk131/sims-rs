//! Move-in rollback, Magic Town, MagiCoins and the family bin.

use super::*;

#[test]
fn move_in_rollback_magic_town_magicoins_pace_sync_and_family_bin_clicks() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL is not set; skipping Round 1 regression suite");
        return;
    };
    let install = PathBuf::from(root);
    let (tmp_dir, saves_path) = temp_redb("r1-fixes");

    let mut shell = NeighborhoodShell::open(
        install.clone(),
        saves_path,
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("NeighborhoodShell opens");
    shell.resize([800, 600]);

    // 1. Magic Town residential MagiCoin cost & validation (P1 #4) + MTDesc.iff lookup (P2 #2).
    assert_eq!(
        sims_vm::lifecycle::magic_town_lot_cost(Some(&install), 90),
        1000
    );
    assert_eq!(
        sims_vm::lifecycle::magic_town_lot_cost(Some(&install), 91),
        1500
    );
    assert_eq!(
        sims_vm::lifecycle::magic_town_lot_cost(Some(&install), 92),
        1000
    );
    assert_eq!(
        sims_vm::lifecycle::magic_town_lot_cost(Some(&install), 5),
        0
    );

    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::MagicTown)
        .expect("switch to Magic Town");
    let lot92_pt = find_lot_hit_point(&shell, 92).expect("Magic Town lot 92 hit point");
    shell.hover(lot92_pt);
    assert!(shell.neighborhood_state().hovered_lot.is_none());
    shell.tick_shell(sims_game::neighborhood::HOVER_CARD_DELAY_US);
    let hovered92 = shell
        .neighborhood_state()
        .hovered_lot
        .as_ref()
        .expect("lot 92 hover card after steady hover");
    assert_eq!(hovered92.magic_cost, 1000);
    assert!(
        !hovered92.house_name.is_empty(),
        "MTDesc.iff STR# 2092 lot name should populate hover card"
    );

    let chosen = shell.family_bin_entries()[0].clone();
    let chosen_id = chosen.id as u16;
    // Give chosen household plenty of Simoleons, 0 MagiCoins.
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let origin = (nh.instance_id, nh.revision);
        nh.families.get_mut(&chosen_id).unwrap().budget = 50_000;
        shell
            .store()
            .save_neighborhood_checked("UserData", origin.0, origin.1, &nh)
            .unwrap()
            .expect("commit boosted budget");
    }
    shell.refresh_from_store().unwrap();

    // Insufficient secondary currency must open the native 1-button unaffordable
    // notice (`STR# 132[2..3]`, `0x55618b..0x5561bc -> 0x55623a`) instead of a
    // 2-button Move-In confirmation, and lifecycle::move_in must also reject it.
    shell.start_move_in(chosen_id).unwrap();
    shell.press(lot92_pt);
    shell.release(lot92_pt);
    let notice = shell
        .shell_dialog_message()
        .expect("lot 92 must open unaffordable notice when family lacks secondary currency");
    assert_eq!(
        notice.buttons.len(),
        1,
        "unaffordable notice must be a 1-button OK dialog, not a 2-button Move-In confirm"
    );
    shell.key_dialog(DialogKey::Enter);
    assert!(!shell.has_dialog());
    assert!(
        shell.stored_neighborhood().family_in(92).is_none(),
        "lot 92 must remain vacant after unaffordable notice"
    );
    let err = sims_vm::lifecycle::move_in(&install, shell.store(), "UserData", chosen_id, 92)
        .expect_err("lifecycle::move_in must reject insufficient MagiCoins");
    assert!(
        matches!(
            err,
            sims_vm::lifecycle::LifecycleError::InsufficientMagicCoins {
                available: 0,
                required: 1000,
                ..
            }
        ),
        "expected InsufficientMagicCoins, got {err}"
    );

    // Grant 1,250 MagiCoins to the family's first member in NGBH inventories.
    {
        let mut nh = shell
            .store()
            .load_neighborhood("UserData")
            .unwrap()
            .unwrap();
        let origin = (nh.instance_id, nh.revision);
        let first_guid = nh.families[&chosen_id].members[0];
        let neighbor_id = nh
            .neighbors
            .iter()
            .flatten()
            .find(|r| r.guid == first_guid)
            .expect("member neighbor record")
            .id;
        if let Some(inv) = nh
            .inventories
            .iter_mut()
            .flatten()
            .find(|inv| inv.neighbor == neighbor_id)
        {
            inv.items.push(sims_formats::neighborhood::InventoryItem {
                kind: sims_vm::lifecycle::MAGIC_COIN_TOKEN_KIND,
                guid: sims_vm::lifecycle::MAGIC_COIN_TOKEN_GUID,
                count: 1250,
            });
        } else {
            nh.inventories
                .push(Some(sims_formats::neighborhood::Inventory {
                    neighbor: neighbor_id,
                    items: vec![sims_formats::neighborhood::InventoryItem {
                        kind: sims_vm::lifecycle::MAGIC_COIN_TOKEN_KIND,
                        guid: sims_vm::lifecycle::MAGIC_COIN_TOKEN_GUID,
                        count: 1250,
                    }],
                }));
        }
        shell
            .store()
            .save_neighborhood_checked("UserData", origin.0, origin.1, &nh)
            .unwrap()
            .expect("commit MagiCoins");
    }
    shell.refresh_from_store().unwrap();
    assert_eq!(
        sims_vm::lifecycle::family_magic_coins(shell.stored_neighborhood(), chosen_id),
        1250
    );
    assert!(
        shell
            .family_bin_entries()
            .iter()
            .any(|e| e.id == u32::from(chosen_id) && e.magic_coins == 1250)
    );

    // Now Move-In to Magic Town lot 92 succeeds and deducts 1,000 MagiCoins.
    sims_vm::lifecycle::move_in(&install, shell.store(), "UserData", chosen_id, 92)
        .expect("Magic Town Move-In succeeds with sufficient MagiCoins");
    shell.refresh_from_store().unwrap();
    assert_eq!(
        sims_vm::lifecycle::family_magic_coins(shell.stored_neighborhood(), chosen_id),
        250,
        "Magic Town lot 92 purchase must deduct 1,000 MagiCoins"
    );

    // Evict back to bin for the rollback test.
    shell.execute_evict(92).expect("evict from lot 92");

    // 2. Move-In rollback on failed lot boot (P1 #2).
    shell
        .switch_kind(sims_render::neighborhood::NeighborhoodKind::Unleashed)
        .expect("switch back to main neighborhood");
    let bad_lot = shell
        .map()
        .lots
        .iter()
        .find(|lot| {
            lot.status == LotStatus::Vacant
                && shell
                    .stored_neighborhood()
                    .is_residential(u32::from(lot.id))
                && sims_vm::lifecycle::lot_price(
                    shell.store(),
                    "UserData",
                    u32::from(lot.id),
                    sims_sim::neighborhood_store::DEFAULT_ARCH_VALUE_MULTIPLIER,
                )
                .is_ok_and(|price| price <= 50_000)
        })
        .expect("vacant residential lot for rollback test")
        .id;
    let budget_before = shell.stored_neighborhood().families[&chosen_id].budget;
    // Corrupt base house bytes AFTER price check won't run if corrupt, so keep
    // valid SIMI or break enter_lot via a bogus saved lot blob so lot_price
    // fails? Wait: lot_price reads saved_lot first! Instead, store a minimal
    // SIMI-only IFF (passes lot_price, fails House::open during enter_lot!).
    let base_bytes = shell
        .store()
        .load_base_house("UserData", u32::from(bad_lot))
        .unwrap()
        .unwrap();
    let iff = sims_formats::iff::Iff::parse(base_bytes).unwrap();
    let simi_chunk = iff
        .chunks
        .iter()
        .find(|c| &c.tag == b"SIMI")
        .expect("SIMI chunk");
    let simi_only = sims_formats::iff::write(&[sims_formats::iff::ChunkData {
        tag: *b"SIMI",
        id: simi_chunk.id,
        flags: 0,
        label: String::new(),
        data: iff.data(simi_chunk).to_vec(),
    }])
    .unwrap();
    shell
        .store()
        .save_base_house("UserData", u32::from(bad_lot), &simi_only)
        .unwrap();
    let err = shell
        .execute_move_in(chosen_id, u32::from(bad_lot))
        .expect_err("move-in must fail when lot boot fails");
    assert!(
        err.contains("rolled back"),
        "error should report rollback: {err}"
    );
    let after_rb = shell
        .store()
        .load_neighborhood("UserData")
        .unwrap()
        .unwrap();
    assert!(after_rb.family_in(u32::from(bad_lot)).is_none());
    assert_eq!(after_rb.families[&chosen_id].house, 0);
    assert_eq!(after_rb.families[&chosen_id].budget, budget_before);

    // 3. F9 / reopen pace sync (P2 #3).
    shell.enter_lot(5).expect("enter Goth house");
    {
        let game = shell.game_mut().unwrap();
        game.set_speed(sims_ui::command::Speed::Fast);
    }
    shell.save_current_lot().expect("save at Fast speed");
    let _ = shell.take_audio_inputs();
    let objects = shell.game().unwrap().lot().world().objects.len();
    shell.restore_current_lot().expect("F9 restore");
    // 0x44279a: the lot clear stops each object's sounds (kind 23), not
    // every sound, so an unowned track plays on.
    assert!(shell.restored_in_place());
    let restore_audio = shell.take_audio_inputs();
    assert!(!restore_audio.contains(&Input::Events(vec![SoundEvent::StopAll])));
    let stops = restore_audio
        .iter()
        .filter_map(|input| match input {
            Input::Events(events) => Some(events),
            _ => None,
        })
        .flatten()
        .filter(|event| matches!(event, SoundEvent::StopObject { .. }))
        .count();
    assert!(stops >= objects, "{stops} stops for {objects} objects");
    let mut feed = sound::Feed::default();
    let mut inputs = Vec::new();
    feed.update(shell.game_mut().unwrap(), |input| inputs.push(input));
    assert!(
        inputs.contains(&Input::Speed(sims_sim::speed::FAST)),
        "restoring a Fast-speed save must sync Pace/audio speed to Fast: {inputs:?}"
    );
    shell.leave_lot(false).unwrap();

    // 4. Family Bin rapid double-click on Cancel button is NOT swallowed (P2 #5).
    shell.open_family_bin();
    assert_eq!(shell.screen(), ScreenKind::FamilyBin);
    let bin_layout = sims_ui::family_bin::FamilyBinLayout::compute(
        800,
        600,
        shell.family_bin_entries().len(),
        0,
        sims_ui::family_bin::FamilyBinMode::Standard,
    );
    let cancel_rect = bin_layout
        .button_rect(sims_ui::family_bin::FamilyBinButton::Cancel)
        .expect("Cancel button rect");
    let cancel_pt = [
        cancel_rect.x + cancel_rect.width / 2,
        cancel_rect.y + cancel_rect.height / 2,
    ];
    shell.double_click(cancel_pt);
    shell.release(cancel_pt);
    assert_eq!(
        shell.screen(),
        ScreenKind::Neighborhood,
        "rapid second click on Family Bin Cancel button must fall through to press/release"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
