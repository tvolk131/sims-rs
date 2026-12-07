//! The host's language reaching the panel's draw, the Live tool's Space
//! in co-op, Space and `n` with someone outside the household selected,
//! and the open pie's Space without a click.

use super::*;
use crate::game::PieKey;

fn clicked(sounds: &[SoundEvent]) -> bool {
    sounds
        .iter()
        .any(|s| matches!(s, SoundEvent::Play { name, .. } if name == crate::hud::CLICK))
}

/// Each draw hands `Hud::language` (`[[0x6e48bc]+0x64]`) to `sims-ui` as
/// `Controls::language`: language 0x13 lifts the personality rows 3
/// pixels (0x5213aa), and US English and 0x12 draw the same frame.
#[test]
fn the_hud_draws_the_panel_in_its_language() {
    use sims_content::ui_graphics::US_ENGLISH;
    let mut game = open_pack_800x600();
    game.hud.controls.panel = Some(sims_ui::command::Panel::Personality);
    game.hud.controls.pointer = None;
    game.render();
    assert_eq!(game.hud.controls.language, US_ENGLISH);
    let english = game.canvas.color.clone();
    assert_ne!(sims_ui::hud::personality_lift(0x13), 0);

    game.hud.set_language(0x13);
    game.render();
    assert_eq!(game.hud.controls.language, 0x13);
    assert!(
        game.canvas.color != english,
        "language 0x13 moves the personality labels"
    );

    game.hud.set_language(0x12);
    game.render();
    assert_eq!(game.hud.controls.language, 0x12);
    assert!(
        game.canvas.color == english,
        "language 0x12 draws as US English"
    );

    game.hud.set_language(US_ENGLISH);
    game.render();
    assert!(game.canvas.color == english);
}

fn start_coop_host(game: &mut Game, node: &str) {
    let mesh = sims_net::MemoryMesh::new(4721);
    let transport = mesh.add_node(node);
    game.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(transport),
        sims_net::ManifestDigest([0x47; 32]),
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: true,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start host");
    let _ = game.coop_pump(true, true).expect("pump");
    assert!(game.coop.is_active());
}

/// In co-op the Live tool's Space (0x48de94) sends the selection as a
/// lockstep command: the view stays where it is, and a follow stays on,
/// until the local player's `SelectPerson` has run. Then the view ends
/// the follow of another Sim and centres on the one selected
/// (0x48dead..0x48dec8, `Game::resolve_space_centre`). No click.
#[test]
fn coop_space_centres_once_its_selection_applies() {
    let mut host = open_pack_800x600();
    assert_eq!(host.run(1), 1);
    host.render();
    start_coop_host(&mut host, "mem://space-centre-host");
    let _ = host.take_sounds();
    let first = host.local_selected_sim().expect("a selected Sim");

    // A follow of the first Sim (after the scroll, which ends a follow)
    // stays on until the selection runs.
    host.apply(Move::Scroll([-200, 120]));
    assert!(host.toggle_follow(first));
    assert_eq!(host.followed(), Some(first));
    let before = host.view.camera;
    assert!(host.select_next_sim());
    assert_eq!(host.local_selected_sim(), Some(first), "not selected yet");
    assert_eq!(host.view.camera, before, "the view waits for the batch");
    assert_eq!(host.followed(), Some(first));
    assert!(!clicked(&host.take_sounds()), "Space plays no click");

    let _ = host.coop_pump(true, true).expect("pump");
    let second = host.local_selected_sim().expect("the next Sim");
    assert_ne!(second, first);
    assert_eq!(
        host.followed(),
        None,
        "centring on another Sim ends the follow"
    );
    assert_ne!(host.view.camera, before, "the view centres on the next Sim");
    assert!(!clicked(&host.take_sounds()));

    // A mode change before the batch forgets the centring; the selection
    // still applies.
    host.apply(Move::Scroll([-200, 120]));
    let before = host.view.camera;
    assert!(host.select_next_sim());
    host.set_mode(Mode::Buy);
    host.set_mode(Mode::Live);
    for _ in 0..4 {
        let _ = host.coop_pump(true, true).expect("pump");
    }
    assert_ne!(host.local_selected_sim(), Some(second));
    assert_eq!(
        host.view.camera, before,
        "the forgotten centring moves nothing"
    );
}

/// Makes the selected Sim someone outside the household: the family the
/// roster reads (global 9's, `Hud::members`) keeps only the other
/// resident. Returns the outsider and the resident.
fn select_an_outsider(game: &mut Game) -> (u16, u16) {
    game.render();
    let world = game.lot.world();
    let outsider = world.selected().expect("a selected Sim");
    let residents = game.hud.resident_object_ids(world);
    let resident = *residents
        .iter()
        .find(|&&id| id != outsider)
        .expect("the open pack's household has two Sims");
    let guid = |id: u16| world.objects[&id].guid;
    let (outsider_guid, resident_guid) = (guid(outsider), guid(resident));
    assert_ne!(outsider_guid, resident_guid);
    game.mutate_world_via_saved(|w| {
        let id = i32::from(w.globals.get(9).copied().unwrap_or(0));
        let mut families: Vec<sims_sim::neighbors::Family> = w.families.iter().cloned().collect();
        match families.iter_mut().find(|f| f.id == id) {
            Some(family) => family.members.retain(|&g| g != outsider_guid),
            None => families.push(sims_sim::neighbors::Family {
                id,
                house: 0,
                members: vec![resident_guid],
                friends: 0,
                stale: false,
            }),
        }
        w.families = families.into();
    })
    .expect("the household without the selected Sim");
    assert_eq!(game.lot.world().selected(), Some(outsider));
    let residents = game.hud.resident_object_ids(game.lot.world());
    assert!(residents.contains(&resident) && !residents.contains(&outsider));
    (outsider, resident)
}

/// The open pack's window pane, which has no interactions and so no pie.
const OPEN_WINDOW_PANE: u32 = 0x7F00_00C1;

/// Opens the pie of an object (not a person, nor a window) on the drawn lot
/// through a press and release, and returns where.
fn open_an_object_pie(game: &mut Game) -> [i32; 2] {
    game.render();
    let point = (40..440)
        .step_by(8)
        .flat_map(|y| (40..760).step_by(8).map(move |x| [x, y]))
        .find(|&pt| {
            game.under(pt).is_some_and(|id| {
                let object = &game.lot.world().objects[&id];
                object.person.is_none() && object.guid != OPEN_WINDOW_PANE
            })
        })
        .expect("an object on the open-pack lot");
    let _ = game.press(point);
    let _ = game.release(point);
    assert!(game.menu().is_some(), "the press opens the object's pie");
    point
}

/// With someone outside the household selected, 0x445501 finds no index
/// (0x445677) and selects nobody: Space and `n` leave the selection and
/// the view alone. So does the open pie's Space, whose answer −2 still
/// closes the pie and presses again (0x48dc0d, 0x48d09e..0x48d103): the
/// pie opens again at the same place, for the same Sim.
#[test]
fn space_and_n_leave_an_outsider_selected() {
    let mut game = open_pack_800x600();
    let (outsider, _) = select_an_outsider(&mut game);
    let _ = game.take_sounds();
    let camera = game.view.camera;

    assert!(!game.select_next_sim());
    assert!(!game.select_next_sim_in_place());
    assert_eq!(game.cycle_next_sim(), None);
    assert_eq!(game.lot.world().selected(), Some(outsider));
    assert_eq!(game.view.camera, camera);
    assert!(game.note.is_none(), "nothing was refused");
    assert!(!clicked(&game.take_sounds()));

    let point = open_an_object_pie(&mut game);
    let target = game.menu().map(|m| m.object);
    let _ = game.take_sounds();
    assert_eq!(game.pie_key(PieKey::Space), Some(Outcome::redraw()));
    assert_eq!(game.lot.world().selected(), Some(outsider));
    let menu = game.menu().expect("the press again opens the pie again");
    assert_eq!(
        (Some(menu.person), Some(menu.object)),
        (Some(outsider), target)
    );
    assert_eq!(menu.opened_at(), point);
    assert!(game.note.is_none());
    assert!(!clicked(&game.take_sounds()));
}

/// The open pie's Space (0x51ba53..0x51ba5d) selects through 0x445501,
/// and neither it nor the answer −2 (0x51ba62 → 0x5eb762, 0x48dc0d →
/// 0x48dce2) plays a click: only a click's select does (0x4cfa51).
#[test]
fn the_pie_space_selects_the_next_sim_without_a_click() {
    let mut game = open_pack_800x600();
    assert_eq!(game.run(1), 1);
    game.render();
    open_an_object_pie(&mut game);
    let first = game.lot.world().selected();
    let _ = game.take_sounds();

    assert_eq!(game.pie_key(PieKey::Space), Some(Outcome::redraw()));
    let second = game.lot.world().selected();
    assert_ne!(second, first, "the pie's Space selects the next Sim");
    assert!(
        !clicked(&game.take_sounds()),
        "the pie's Space plays no click"
    );
    assert_eq!(game.menu().map(|m| Some(m.person)), Some(second));
}
