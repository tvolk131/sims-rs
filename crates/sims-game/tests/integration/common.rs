//! Helpers the integration test modules share.

use sims_game::game::Game;
use sims_game::game::goth_house;
use sims_game::neighborhood::NeighborhoodShell;
use sims_game::open_pack::discover_open_pack_dir;
use sims_game::{Frames, Options};
use sims_net::MemoryMesh;
use sims_sim::World;
use sims_ui::command::Command;
use sims_ui::frame::Rect;
use sims_ui::hud::Kind;
use sims_vm::boot::save::Saved;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// A fresh folder under the system's temporary folder, removed with all it
/// holds when this is dropped (on a failed assertion's unwinding too), so
/// a run leaves nothing behind. Its name carries `prefix`, the process ID
/// and a count, so tests running at once never share one.
pub struct TempDir(PathBuf);

impl TempDir {
    #[track_caller]
    pub fn new(prefix: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }

    /// The folder.
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The install `SIMS_INSTALL` names, or `None` to skip when it is unset or
/// not a folder.
pub fn install_root() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("SIMS_INSTALL")?);
    dir.is_dir().then_some(dir)
}

/// Options that open the Goth house below `install`, answering dialogs
/// with button 3 and without play mode.
pub fn goth_options(install: PathBuf) -> Options {
    Options {
        house: goth_house(&install),
        install,
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    }
}

/// Changes the lot's world as `edit` does, through a save and a restore.
#[track_caller]
pub fn patch_world(game: &mut Game, edit: impl FnOnce(&mut World)) {
    let lot = game.lot_mut();
    let saved = lot.save().expect("save");
    let body = saved.world().encode();
    let encoded = saved.encode();
    let tail = encoded[8..]
        .strip_prefix(body.as_slice())
        .expect("the world comes first");
    let mut world = saved.world().clone();
    edit(&mut world);
    let mut rebuilt = encoded[..8].to_vec();
    rebuilt.extend_from_slice(&world.encode());
    rebuilt.extend_from_slice(tail);
    lot.restore(Saved::decode(&rebuilt).expect("decode"))
        .expect("restore");
}

/// The open pack in play mode, waiting for answers, at 800×600, after its
/// first tick.
#[track_caller]
pub fn open_pack_game() -> Game {
    let pack = discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game
}

/// The object of `guid` on the lot.
#[track_caller]
pub fn object_id(game: &Game, guid: u32) -> u16 {
    *game
        .lot()
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.guid == guid)
        .unwrap_or_else(|| panic!("no object {guid:#x}"))
        .0
}

/// The dialog drawn: its caller and its lines.
pub fn drawn_dialog(game: &mut Game) -> Option<(u16, Vec<String>)> {
    game.render();
    game.dialog()
        .map(|l| (l.caller, l.lines.iter().map(|(s, _)| s.clone()).collect()))
}

/// Starts `host` hosting on `mesh` with `options` and `peer` joining it
/// as `peer_name`, on two new nodes named `nodes` (the host's first), both
/// with `manifest`.
#[track_caller]
pub fn start_coop_pair(
    mesh: &MemoryMesh,
    host: &mut Game,
    peer: &mut Game,
    [host_node, peer_node]: [&str; 2],
    manifest: sims_net::ManifestDigest,
    peer_name: &str,
    options: sims_game::coop::CoopStartOptions,
) {
    use sims_net::Transport as _;
    let host_tx = mesh.add_node(host_node);
    let host_addr = host_tx.local_address().clone();
    let peer_tx = mesh.add_node(peer_node);
    host.coop_start_host_with_transport(
        sims_game::coop::CoopTransport::memory(host_tx),
        manifest,
        options,
    )
    .expect("host start");
    peer.coop_start_join_with_transport(
        sims_game::coop::CoopTransport::memory(peer_tx),
        host_addr,
        manifest,
        peer_name,
    )
    .expect("peer join");
}

/// Delivers the mesh's messages and lets the host and the peer handle
/// them, twice.
#[track_caller]
pub fn pump(mesh: &MemoryMesh, host: &mut Game, peer: &mut Game) {
    for _ in 0..2 {
        let _ = mesh.step_n(4);
        host.coop_pump(true, true).expect("host pump");
        let _ = mesh.step_n(4);
        peer.coop_pump(false, true).expect("peer pump");
    }
}

/// A point the neighborhood map hits as lot `lot_id` at 800×600, below
/// its top bar, if any.
pub fn find_lot_hit_point(shell: &NeighborhoodShell, lot_id: u16) -> Option<[i32; 2]> {
    let viewport = [800u32, 600u32];
    let map = shell.map();
    let lot = map.lot(lot_id)?;
    let [left, top, right, bottom] = map.lot_screen_rect(lot, viewport);
    let y_start = top.max(sims_ui::neighborhood::BAR_HEIGHT + 2);
    for y in (y_start..bottom.min(600)).step_by(2) {
        for x in (left.max(0)..right.min(800)).step_by(2) {
            if map.hit_test(viewport, [x, y]) == Some(lot_id) {
                return Some([x, y]);
            }
        }
    }
    None
}

/// The middle of `rect`.
pub fn rect_center(rect: Rect) -> [i32; 2] {
    [rect.x + rect.width / 2, rect.y + rect.height / 2]
}

/// The middle of the control panel's button for `command`.
#[track_caller]
pub fn panel_button(game: &Game, command: Command) -> [i32; 2] {
    rect_center(
        game.panel()
            .iter()
            .find(|item| item.command.as_ref() == Some(&command))
            .unwrap()
            .rect,
    )
}

/// The pause button's `(paused, lit)` cell.
#[track_caller]
pub fn pause_cell(game: &Game) -> (bool, bool) {
    match game
        .panel()
        .iter()
        .find(|item| item.command == Some(Command::TogglePause))
        .unwrap()
        .kind
    {
        Kind::Pause { paused, lit } => (paused, lit),
        _ => unreachable!(),
    }
}
