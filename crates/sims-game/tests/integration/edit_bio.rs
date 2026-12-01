use crate::common::{TempDir, goth_options, install_root};
use sims_formats::{behavior::ObjectDefinition, iff::Iff, strings::StringTable};
use sims_game::{
    Frames, Game,
    coop::{CoopStartOptions, CoopTransport},
    hud::DialogKey,
    neighborhood::NeighborhoodShell,
};
use sims_net::{ManifestDigest, MemoryMesh, Transport};
use sims_ui::{command::Command, frame::Rect, hud::Kind};

const SCREEN: [i32; 2] = [800, 600];
const BIO: &str = "Bio one.\nSecond line.";

fn center(rect: Rect) -> [i32; 2] {
    [rect.x + rect.width / 2, rect.y + rect.height / 2]
}

fn another_portrait(game: &mut Game) -> (u16, u32, [i32; 2]) {
    game.resize(SCREEN);
    game.render();
    let selected = game.local_selected_sim();
    game.panel()
        .iter()
        .find_map(|item| match item.command {
            Some(Command::Select { sim }) if Some(sim) != selected => {
                let guid = game.lot().world().objects.get(&sim)?.guid;
                Some((sim, guid, center(item.rect)))
            }
            _ => None,
        })
        .expect("a second portrait")
}

fn ctrl_click(game: &mut Game, point: [i32; 2]) {
    game.set_ctrl(true);
    game.press(point);
    game.release(point);
    game.set_ctrl(false);
}

fn button(game: &Game, index: usize) -> [i32; 2] {
    let (_, editor) = game.edit_bio_dialog().unwrap();
    center(editor.layout(SCREEN).buttons[index])
}

fn catalog_pair(game: &NeighborhoodShell, guid: u32) -> (String, String) {
    let files = game
        .store()
        .load_character_files(game.neighborhood_id())
        .unwrap();
    for bytes in files.into_values() {
        let Ok(iff) = Iff::parse(bytes) else {
            continue;
        };
        for chunk in iff.all(b"OBJD") {
            let Ok(definition) = ObjectDefinition::parse(iff.data(chunk)) else {
                continue;
            };
            if definition.guid != guid {
                continue;
            }
            let table = iff.get(b"CTSS", definition.catalog).unwrap();
            let strings = StringTable::parse(iff.data(table)).unwrap();
            return (
                strings.get(0, 1).unwrap_or_default().to_owned(),
                strings.get(1, 1).unwrap_or_default().to_owned(),
            );
        }
    }
    panic!("portrait character file is missing");
}

#[test]
fn biography_commits_without_saving_the_lot_and_survives_a_lot_save() {
    let Some(install) = install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to exercise biography persistence");
        return;
    };
    let temp = TempDir::new("edit-bio");
    let mut shell = NeighborhoodShell::open(
        install.clone(),
        temp.join("store.redb"),
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .unwrap();
    shell.resize(SCREEN);
    shell.enter_lot(5).unwrap();
    let (sim, guid, point) = another_portrait(shell.game_mut().unwrap());
    let (name, original) = catalog_pair(&shell, guid);
    let saved_lot = shell
        .store()
        .load_saved_lot(shell.neighborhood_id(), 5)
        .unwrap();

    let game = shell.game_mut().unwrap();
    let selection = game.local_selected_sim();
    let hash = game.lot().world().hash();
    let ticks = game.lot().ticks();
    ctrl_click(game, point);
    let (target, editor) = game
        .edit_bio_dialog()
        .expect("Control-click opens the editor");
    assert_eq!(target, guid);
    assert_eq!(editor.text(), original);
    assert_eq!(game.local_selected_sim(), selection);
    assert!(game.has_dialog_entry());
    game.render();
    assert!(game.panel().iter().any(|item| matches!(
        item.kind,
        Kind::Pause {
            paused: true,
            lit: true
        }
    )));
    assert_eq!(game.advance(2_000_000), 0);
    assert_eq!(game.run(2), 0);
    assert_eq!(game.lot().ticks(), ticks);
    assert!(game.dialog_paste(Some("Discard me.")));
    assert!(game.dialog_confirm_key(DialogKey::Escape).redraw);
    assert!(!game.has_dialog());
    assert_eq!(game.lot().world().hash(), hash);
    assert_eq!(game.portrait_bio(guid).unwrap_or_default(), original);
    assert_eq!(catalog_pair(&shell, guid), (name.clone(), original.clone()));

    let game = shell.game_mut().unwrap();
    ctrl_click(game, point);
    assert!(game.dialog_paste(Some("Discard me.")));
    let cancel = button(game, 1);
    shell.press(cancel);
    shell.release(cancel);
    assert!(!shell.has_dialog());
    assert_eq!(catalog_pair(&shell, guid), (name.clone(), original));

    let game = shell.game_mut().unwrap();
    ctrl_click(game, point);
    assert!(game.dialog_paste(Some("Bio one.")));
    assert!(game.dialog_submit().redraw);
    assert!(game.has_dialog());
    for ch in "Second line.".chars() {
        assert!(game.type_dialog_char(ch));
    }
    let ok = button(game, 0);
    shell.press(ok);
    shell.release(ok);
    assert!(!shell.has_dialog());
    assert_eq!(shell.game().unwrap().portrait_bio(guid), Some(BIO));
    assert_eq!(catalog_pair(&shell, guid), (name.clone(), BIO.into()));
    assert_eq!(
        shell
            .store()
            .load_saved_lot(shell.neighborhood_id(), 5)
            .unwrap(),
        saved_lot
    );
    assert_eq!(shell.game().unwrap().lot().world().hash(), hash);

    let game = shell.game_mut().unwrap();
    game.render();
    game.press(point);
    game.release(point);
    assert_eq!(game.local_selected_sim(), Some(sim));
    assert!(!game.has_dialog());
    game.portrait_tip_now();
    game.render();
    assert!(game.panel().iter().any(|item| {
        matches!(&item.kind, Kind::Balloon(balloon) if balloon.lines.join(" ").contains("Bio one. Second line."))
    }));

    shell.save_current_lot().unwrap();
    assert_eq!(catalog_pair(&shell, guid), (name, BIO.into()));
    shell.leave_lot(false).unwrap();
    shell.enter_lot(5).unwrap();
    assert_eq!(shell.game().unwrap().portrait_bio(guid), Some(BIO));
}

#[test]
fn biography_closes_on_host_start_and_neither_peer_can_open_it() {
    let Some(install) = install_root() else {
        eprintln!("skipping: set SIMS_INSTALL to exercise the biography co-op guard");
        return;
    };
    let mut options = goth_options(install);
    options.play = true;
    let mut host = Game::open(&options).unwrap();
    let mut peer = Game::open(&options).unwrap();
    let (_, guid, point) = another_portrait(&mut host);
    let original = host.portrait_bio(guid).map(str::to_owned);
    ctrl_click(&mut host, point);
    assert!(host.dialog_paste(Some(BIO)));

    let mesh = MemoryMesh::new(13);
    let host_tx = mesh.add_node("mem://bio-host");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://bio-peer");
    let manifest = ManifestDigest([0x65; 32]);
    host.coop_start_host_with_transport(
        CoopTransport::memory(host_tx),
        manifest,
        CoopStartOptions {
            prime_tick_on_start: true,
            ..CoopStartOptions::default()
        },
    )
    .unwrap();
    assert!(host.edit_bio_dialog().is_none());
    assert_eq!(host.portrait_bio(guid), original.as_deref());
    peer.coop_start_join_with_transport(
        CoopTransport::memory(peer_tx),
        host_addr,
        manifest,
        "Peer",
    )
    .unwrap();
    let (_, _, point) = another_portrait(&mut peer);
    ctrl_click(&mut peer, point);
    assert!(peer.edit_bio_dialog().is_none());

    for _ in 0..40 {
        mesh.step_n(4);
        host.coop_pump(false, true).unwrap();
        mesh.step_n(4);
        peer.coop_pump(false, true).unwrap();
        if peer.coop_controller().snapshot_restore_count() > 0 {
            break;
        }
    }
    assert!(peer.coop_controller().snapshot_restore_count() > 0);
    for game in [&mut host, &mut peer] {
        let (_, _, point) = another_portrait(game);
        ctrl_click(game, point);
        assert!(game.edit_bio_dialog().is_none());
    }

    // A guest that has left still holds the host's world: its local saves
    // stay blocked, and so does the editor.
    peer.leave_coop();
    assert!(!peer.coop_active());
    assert!(peer.coop_blocks_local_save());
    let (_, _, point) = another_portrait(&mut peer);
    ctrl_click(&mut peer, point);
    assert!(peer.edit_bio_dialog().is_none());
}
