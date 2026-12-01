//! The Options panel's Terrain Detail (`0x4e6025` → `0x49c314`) and
//! Character Detail (`0x4e6085` → `0x5a1a1c`/`0x5a1a8f`/`0x5d166b`)
//! radios, end to end through the shell. Both are local drawing settings:
//! neither touches the world, its hash or what a co-op peer sees.

use crate::common::{TempDir, goth_options, install_root};
use sims_game::Game;
use sims_game::coop::{CoopStartOptions, CoopTransport};
use sims_net::{ManifestDigest, MemoryMesh, SessionConfig, Transport};
use sims_people::tint::MeshDetail;
use sims_ui::command::{Command, DetailLevel, Mode, OptionsRadio, OptionsTab};
use std::path::Path;

/// The reference house opened at 800×600, not yet drawn.
fn open(install: &Path, play: bool) -> Game {
    let mut options = goth_options(install.to_path_buf());
    options.play = play;
    let mut game = Game::open(&options).expect("open the reference house");
    game.resize([800, 600]);
    game
}

/// Sets the Graphics tab's two detail radios through an `Options.iff`, as
/// a saved preference file is read (`0x4e6505..0x4e685e`).
fn set_detail(game: &mut Game, dir: &Path, terrain: DetailLevel, character: DetailLevel) {
    let mut options = *game.options();
    options.graphics.terrain_detail = terrain;
    options.graphics.character_detail = character;
    let path = dir.join("Options.iff");
    options.save_iff(&path).expect("write Options.iff");
    game.load_options(&path).expect("read Options.iff");
    assert_eq!(game.options().graphics.terrain_detail, terrain);
    assert_eq!(game.options().graphics.character_detail, character);
}

/// Presses the Options panel item that sends `command`.
fn press(game: &mut Game, command: &Command) {
    let item = game
        .panel()
        .iter()
        .find(|i| i.command.as_ref() == Some(command))
        .unwrap_or_else(|| panic!("no Options item for {command:?}"))
        .rect;
    game.press([item.x + item.width / 2, item.y + item.height / 2]);
}

fn frame(game: &mut Game) -> Vec<u32> {
    game.render();
    game.canvas().color.clone()
}

#[test]
fn terrain_detail_high_medium_low_high_redraws_the_grass_and_comes_back() {
    let Some(install) = install_root() else {
        eprintln!("skipping: SIMS_INSTALL not set");
        return;
    };
    let dir = TempDir::new("sims-terrain-detail");
    let mut game = open(&install, false);
    // High whatever the install's own preference file says.
    set_detail(&mut game, &dir, DetailLevel::High, DetailLevel::High);
    let hash = game.lot().world().hash();
    let high = frame(&mut game);
    assert_eq!(frame(&mut game), high, "a steady High frame draws the same");

    set_detail(&mut game, &dir, DetailLevel::Med, DetailLevel::High);
    let medium = frame(&mut game);
    assert_ne!(medium, high, "Medium grows fewer blades than High");
    assert_eq!(
        frame(&mut game),
        medium,
        "a steady Medium frame draws the same"
    );

    set_detail(&mut game, &dir, DetailLevel::Low, DetailLevel::High);
    let low = frame(&mut game);
    assert_ne!(low, medium, "Low grows no blades");
    assert_ne!(low, high);

    set_detail(&mut game, &dir, DetailLevel::High, DetailLevel::High);
    assert_eq!(
        frame(&mut game),
        high,
        "back at High the grass is as it was"
    );
    assert_eq!(
        game.lot().world().hash(),
        hash,
        "terrain detail is not world state"
    );
}

#[test]
fn character_detail_is_taken_per_model_and_never_reaches_the_world() {
    let Some(install) = install_root() else {
        eprintln!("skipping: SIMS_INSTALL not set");
        return;
    };
    let dir = TempDir::new("sims-character-detail");

    // At night (after the rooms' light is counted again) a person's light
    // is below 1, so Medium and High modulate the texels and Low does not;
    // in full daylight the three draw alike, as the original's MODULATE by
    // a diffuse of 1 does.
    let night = |game: &mut Game| {
        game.lot_mut().set_hour(22).expect("set the clock");
        for _ in 0..30 {
            game.lot_mut().step().expect("a tick");
        }
    };
    let mut high = open(&install, false);
    set_detail(&mut high, &dir, DetailLevel::High, DetailLevel::High);
    night(&mut high);
    let high_frame = frame(&mut high);
    assert_eq!(high.character_detail(), MeshDetail::High);

    // A lot opened with Low saved builds every model at Low, or at Medium
    // when it is tinted (`0x5a1a1c`).
    let mut low = open(&install, false);
    night(&mut low);
    set_detail(&mut low, &dir, DetailLevel::High, DetailLevel::Low);
    let hash = low.lot().world().hash();
    assert_eq!(hash, high.lot().world().hash());
    let low_frame = frame(&mut low);
    assert_eq!(low.character_detail(), MeshDetail::Low);
    // People with a model drawn (one away from the lot has none).
    let people: Vec<u16> = low
        .lot()
        .world()
        .people
        .iter()
        .copied()
        .filter(|&p| high.mesh_detail(p).is_some())
        .collect();
    assert!(!people.is_empty(), "the reference house has people");
    let mut at_low = Vec::new();
    for &person in &people {
        let detail = low.mesh_detail(person);
        assert_eq!(high.mesh_detail(person), Some(MeshDetail::High));
        assert!(
            matches!(detail, Some(MeshDetail::Low | MeshDetail::Medium)),
            "person {person} at {detail:?}"
        );
        if detail == Some(MeshDetail::Low) {
            at_low.push(person);
        }
    }
    assert!(!at_low.is_empty(), "some model is untinted");
    assert_ne!(low_frame, high_frame, "Low draws people's texels unlit");

    // Changing the radio retints each model with the flags it has now
    // (`0x5a1a8f`): an untinted one keeps the detail it was built at until
    // it is built again; a tinted one takes the new level.
    set_detail(&mut low, &dir, DetailLevel::High, DetailLevel::High);
    frame(&mut low);
    assert_eq!(low.character_detail(), MeshDetail::High);
    for &person in &people {
        let expected = if at_low.contains(&person) {
            MeshDetail::Low
        } else {
            MeshDetail::High
        };
        assert_eq!(low.mesh_detail(person), Some(expected), "person {person}");
    }
    // Reading the preference file again runs the setter again, the same
    // level or not (0x4e6633): the default it finds is High now.
    set_detail(&mut low, &dir, DetailLevel::High, DetailLevel::High);
    for &person in &people {
        assert_eq!(
            low.mesh_detail(person),
            Some(MeshDetail::High),
            "person {person}"
        );
    }
    set_detail(&mut low, &dir, DetailLevel::High, DetailLevel::Med);
    frame(&mut low);
    set_detail(&mut low, &dir, DetailLevel::High, DetailLevel::Low);
    frame(&mut low);
    assert_eq!(
        low.lot().world().hash(),
        hash,
        "character detail is not world state"
    );
}

/// Each press of the radio runs the setter at once (`0x4e6085`), not the
/// next frame: High → Medium → Low with no frame between leaves an
/// untinted model at Medium (the default the Low press found), and a
/// tinted one at Medium (Low is Medium for it).
#[test]
fn each_character_detail_press_runs_the_setter_before_the_next_frame() {
    let Some(install) = install_root() else {
        eprintln!("skipping: SIMS_INSTALL not set");
        return;
    };
    let dir = TempDir::new("sims-character-detail-press");
    let mut game = open(&install, false);
    set_detail(&mut game, &dir, DetailLevel::High, DetailLevel::High);
    frame(&mut game);
    let people: Vec<u16> = game
        .lot()
        .world()
        .people
        .iter()
        .copied()
        .filter(|&p| game.mesh_detail(p) == Some(MeshDetail::High))
        .collect();
    assert!(!people.is_empty(), "the reference house has people");

    game.set_mode(Mode::Options);
    press(&mut game, &Command::OpenOptionsTab(OptionsTab::Graphics));
    let radio = |level| Command::SetDetail {
        radio: OptionsRadio::CharacterDetail,
        level,
    };
    press(&mut game, &radio(DetailLevel::Med));
    press(&mut game, &radio(DetailLevel::Low));
    assert_eq!(game.options().graphics.character_detail, DetailLevel::Low);
    assert_eq!(game.character_detail(), MeshDetail::Low);
    for &person in &people {
        assert_eq!(
            game.mesh_detail(person),
            Some(MeshDetail::Medium),
            "person {person}"
        );
    }
}

#[test]
fn detail_options_are_local_to_each_coop_player() {
    let Some(install) = install_root() else {
        eprintln!("skipping: SIMS_INSTALL not set");
        return;
    };
    let dir = TempDir::new("sims-detail-coop");
    let mut host = open(&install, true);
    let mut peer = open(&install, true);
    set_detail(&mut host, &dir, DetailLevel::High, DetailLevel::High);
    host.render();
    // The peer opens at Low and goes to High before it joins: its
    // untinted models stay at Low until the snapshot replaces the world.
    set_detail(&mut peer, &dir, DetailLevel::High, DetailLevel::Low);
    peer.render();
    set_detail(&mut peer, &dir, DetailLevel::High, DetailLevel::High);
    peer.render();
    let peer_people: Vec<u16> = peer
        .lot()
        .world()
        .people
        .iter()
        .copied()
        .filter(|&p| peer.mesh_detail(p) == Some(MeshDetail::Low))
        .collect();
    assert!(!peer_people.is_empty(), "an untinted model keeps Low");

    let mesh = MemoryMesh::new(7);
    let host_tx = mesh.add_node("mem://host");
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node("mem://peer");
    let manifest = ManifestDigest([0x5A; 32]);
    host.coop_start_host_with_transport(
        CoopTransport::memory(host_tx),
        manifest,
        CoopStartOptions {
            player_name: "Host".into(),
            session_config: SessionConfig {
                fingerprint_interval: 4,
                ..SessionConfig::default()
            },
            prime_tick_on_start: true,
            ..CoopStartOptions::default()
        },
    )
    .expect("host start");
    peer.coop_start_join_with_transport(
        CoopTransport::memory(peer_tx),
        host_addr,
        manifest,
        "Peer",
    )
    .expect("peer join");
    let pump = |host: &mut Game, peer: &mut Game| {
        for _ in 0..2 {
            let _ = mesh.step_n(4);
            host.coop_pump(true, true).expect("host pump");
            let _ = mesh.step_n(4);
            peer.coop_pump(false, true).expect("peer pump");
        }
    };
    for _ in 0..40 {
        pump(&mut host, &mut peer);
        if peer.coop_controller().snapshot_restore_count() >= 1 {
            break;
        }
    }
    assert_eq!(peer.coop_controller().snapshot_restore_count(), 1);
    // The restored world's people are new models, built at High.
    peer.render();
    // Each model kept at Low is there again with the same ID, at High.
    for &person in &peer_people {
        assert_eq!(
            peer.mesh_detail(person),
            Some(MeshDetail::High),
            "person {person} after the restore"
        );
    }

    // The peer turns both radios down; the host keeps High.
    set_detail(&mut peer, &dir, DetailLevel::Low, DetailLevel::Low);
    for _ in 0..8 {
        pump(&mut host, &mut peer);
        host.render();
        peer.render();
    }
    assert_eq!(host.options().graphics.terrain_detail, DetailLevel::High);
    assert_eq!(host.options().graphics.character_detail, DetailLevel::High);
    assert_eq!(host.character_detail(), MeshDetail::High);
    assert_eq!(peer.character_detail(), MeshDetail::Low);
    assert_eq!(
        host.lot().coop_world_hash(),
        peer.lot().coop_world_hash(),
        "detail options never reach the shared world"
    );
    assert_eq!(host.lot().ticks(), peer.lot().ticks());
}
