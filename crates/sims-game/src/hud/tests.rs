//! The HUD tests.

use super::*;
use sims_ui::command::{Mode, Speed};
use sims_ui::frame::Rect;
use sims_ui::queue::{Icon, Picture};

#[test]
fn the_sign_hook_runs_on_going_live_and_on_a_new_selection_in_live_mode() {
    let mut hook = SignHook::default();
    assert!(!hook.runs(false, Some(1)), "not in live mode");
    assert!(hook.runs(true, Some(1)), "going live");
    assert!(!hook.runs(true, Some(1)), "nothing changed");
    assert!(hook.runs(true, Some(2)), "a new selection");
    assert!(hook.runs(true, None), "the selection gone");
    assert!(!hook.runs(false, Some(3)), "a selection outside live mode");
    assert!(hook.runs(true, Some(3)), "back in live mode");
    assert!(!hook.runs(true, Some(3)));
}

#[test]
fn floor_up_needs_something_on_the_upper_level_outside_build_mode() {
    let full = 64 * 64;
    let mut world = World::empty();
    world.size = 10;
    assert!(!upper_level_holds_anything(&world), "no arrays");
    for (id, stride) in [(101, 2), (102, 14), (103, 2)] {
        world.arrays.insert(
            id,
            sims_formats::lot::Array {
                width: 64,
                height: 64,
                stride,
                encoding: 0,
                data: vec![0; full * stride],
            },
        );
    }
    assert!(!upper_level_holds_anything(&world));
    for mode in [Mode::Live, Mode::Buy, Mode::Build] {
        assert!(!floor_up_enabled(mode, &world), "{mode:?}");
    }
    let cell = |x: usize, y: usize| x * 64 + y;
    // A tile outside the lot's size does not count.
    for (id, at) in [(101, cell(10, 3) * 2), (103, cell(3, 10) * 2)] {
        world.arrays.get_mut(&id).unwrap().data[at] = 1;
    }
    assert!(!upper_level_holds_anything(&world));
    // A wall cell's style words without segments do not count.
    world.arrays.get_mut(&102).unwrap().data[cell(2, 2) * 14 + 2] = 1;
    assert!(!upper_level_holds_anything(&world));
    for (id, at) in [
        (101, cell(9, 0) * 2 + 1),
        (102, cell(0, 9) * 14),
        (103, cell(4, 4) * 2 + 1),
    ] {
        let mut one = world.clone();
        one.arrays.get_mut(&id).unwrap().data[at] = 1;
        assert!(upper_level_holds_anything(&one), "array {id}");
        assert!(floor_up_enabled(Mode::Live, &one));
    }
}

/// A flat, empty lot of `size` tiles with both levels' arrays, as
/// `World::rebuild_rooms` needs them.
fn flat_lot(size: i16) -> World {
    let array = |stride: usize, fill: u8| sims_formats::lot::Array {
        width: 64,
        height: 64,
        stride,
        encoding: 0,
        data: vec![fill; 64 * 64 * stride],
    };
    let mut world = World::empty();
    world.size = size;
    world.arrays.insert(0, array(4, 20));
    world.arrays.insert(9, array(1, 255));
    for (floors, walls, flags) in [(1, 2, 8), (101, 102, 108)] {
        world.arrays.insert(floors, array(2, 0));
        world.arrays.insert(walls, array(14, 0));
        world.arrays.insert(flags, array(1, 0));
    }
    world
}

fn lot_cell(world: &mut World, array: u16, x: usize, y: usize) -> &mut [u8] {
    let array = world.arrays.get_mut(&array).unwrap();
    let stride = array.stride;
    &mut array.data[(x * 64 + y) * stride..][..stride]
}

/// Ground-floor walls round the tiles 2 and 3 in both directions, each
/// mirrored in its neighbour, with a wall style that closes a room.
fn wall_in(world: &mut World) {
    let style = |world: &mut World, x, y, word: usize| {
        lot_cell(world, 2, x, y)[2 + word * 2..][..2].copy_from_slice(&1u16.to_le_bytes());
    };
    for n in 2..4 {
        for x in [2, 4] {
            lot_cell(world, 2, x, n)[0] |= 1;
            lot_cell(world, 2, x - 1, n)[0] |= 4;
            style(world, x, n, 0);
        }
        for y in [2, 4] {
            lot_cell(world, 2, n, y)[0] |= 2;
            lot_cell(world, 2, n, y - 1)[0] |= 8;
            style(world, n, y, 1);
        }
    }
}

/// Floor-up in each of Live, Buy and Build modes.
fn floor_up_by_mode(world: &World) -> [bool; 3] {
    [Mode::Live, Mode::Buy, Mode::Build].map(|mode| floor_up_enabled(mode, world))
}

#[test]
fn build_mode_also_allows_floor_up_over_anything_that_could_hold_a_floor() {
    const OUTSIDE: [bool; 3] = [false, false, false];
    const BUILD_ONLY: [bool; 3] = [false, false, true];
    const EVERY_MODE: [bool; 3] = [true, true, true];

    // Nothing walled in, nothing upstairs: no mode.
    let mut world = flat_lot(10);
    world.rebuild_rooms().unwrap();
    assert!(!upper_level_supported(&world));
    assert_eq!(floor_up_by_mode(&world), OUTSIDE);
    // No upper flags at all (an empty world) is the same.
    assert_eq!(floor_up_by_mode(&World::empty()), OUTSIDE);

    // Walls round ground tiles: their upper tiles could hold a floor,
    // which only Build mode cares about (the same on a community lot:
    // the gate does not look at zoning).
    let mut walled = flat_lot(10);
    wall_in(&mut walled);
    walled.rebuild_rooms().unwrap();
    assert!(upper_level_supported(&walled));
    assert!(!upper_level_holds_anything(&walled));
    assert_eq!(floor_up_by_mode(&walled), BUILD_ONLY);

    // A floor upstairs counts in every mode.
    let mut floored = walled.clone();
    lot_cell(&mut floored, 101, 2, 2)[0] = 1;
    floored.rebuild_rooms().unwrap();
    assert_eq!(floor_up_by_mode(&floored), EVERY_MODE);

    // So does an object on the upper grid, supported or not.
    let mut object = flat_lot(10);
    object.arrays.insert(
        UPPER_GRID,
        sims_formats::lot::Array {
            width: 64,
            height: 64,
            stride: 2,
            encoding: 0,
            data: vec![0; 64 * 64 * 2],
        },
    );
    object.rebuild_rooms().unwrap();
    lot_cell(&mut object, UPPER_GRID, 5, 5)[0] = 7;
    assert!(!upper_level_supported(&object));
    assert_eq!(floor_up_by_mode(&object), EVERY_MODE);

    // Walled-in tiles on sloped ground cannot be built over.
    let mut sloped = flat_lot(10);
    wall_in(&mut sloped);
    for x in 1..6 {
        for y in 1..6 {
            lot_cell(&mut sloped, 0, x, y)[3] = 21;
        }
    }
    sloped.rebuild_rooms().unwrap();
    assert!(!upper_level_supported(&sloped));
    assert_eq!(floor_up_by_mode(&sloped), OUTSIDE);

    // The rebuild clears the flags first: tearing the walls down
    // takes Build mode's floor-up away again.
    let mut torn = walled.clone();
    torn.arrays.insert(2, flat_lot(10).arrays[&2].clone());
    torn.rebuild_rooms().unwrap();
    assert_eq!(floor_up_by_mode(&torn), OUTSIDE);

    // Only bit 1 of a well-formed flags array counts, on a tile the
    // rebuild visits: not the lot's border, nor past its size.
    let mut odd = flat_lot(10);
    lot_cell(&mut odd, UPPER_FLAGS, 3, 3)[0] = 0xfe;
    assert!(!upper_level_supported(&odd));
    for (x, y) in [(0, 3), (3, 9), (20, 20), (63, 63)] {
        let mut outside = odd.clone();
        lot_cell(&mut outside, UPPER_FLAGS, x, y)[0] = 1;
        assert!(!upper_level_supported(&outside), "({x}, {y})");
    }
    for (x, y) in [(1, 1), (8, 8), (3, 3)] {
        let mut inside = odd.clone();
        lot_cell(&mut inside, UPPER_FLAGS, x, y)[0] = 1;
        assert!(upper_level_supported(&inside), "({x}, {y})");
    }
    lot_cell(&mut odd, UPPER_FLAGS, 3, 3)[0] = 1;
    odd.arrays.get_mut(&UPPER_FLAGS).unwrap().stride = 2;
    assert!(!upper_level_supported(&odd));
    odd.arrays.get_mut(&UPPER_FLAGS).unwrap().stride = 1;
    assert!(upper_level_supported(&odd));
    let mut short = odd.clone();
    short
        .arrays
        .get_mut(&UPPER_FLAGS)
        .unwrap()
        .data
        .truncate(64 * 63);
    assert!(!upper_level_supported(&short), "a short array");
    let mut long = odd.clone();
    long.arrays.get_mut(&UPPER_FLAGS).unwrap().data.push(0);
    assert!(!upper_level_supported(&long), "a long array");
    let mut reshaped = odd.clone();
    let array = reshaped.arrays.get_mut(&UPPER_FLAGS).unwrap();
    (array.width, array.height) = (32, 128);
    assert!(!upper_level_supported(&reshaped), "32 by 128");
}

#[test]
fn the_performance_blinks_green_every_333_ms_and_stops_unlit() {
    let ms = |n: u64| n * 1_000;
    let mut blink = PerformanceBlink::default();
    assert_eq!(blink.next_blink_us(0), None);
    assert!(!blink.sync(true, ms(10)));
    assert_eq!(blink.next_blink_us(ms(10)), Some(ms(333)));
    assert!(!blink.sync(true, ms(342)));
    assert!(blink.sync(true, ms(343)), "lit one period after it starts");
    assert!(blink.lit);
    assert!(!blink.sync(true, ms(500)));
    assert!(blink.sync(true, ms(676)));
    assert!(!blink.lit);
    assert!(blink.sync(true, ms(1009)));
    // When it is no longer wanted it goes out at once, and starts
    // unlit again later.
    assert!(blink.sync(false, ms(1010)));
    assert!(!blink.lit);
    assert_eq!(blink.next_blink_us(ms(1010)), None);
    assert!(!blink.sync(false, ms(2000)));
    assert!(!blink.sync(true, ms(2000)));
    assert!(!blink.lit);
}

#[test]
fn a_change_of_the_funds_lights_the_old_amount_then_the_new_one() {
    let ms = |n: u64| n * 1_000;
    let shown = |amount, lit| Some(hud::FundsShown { amount, lit });
    let mut flash = FundsFlash::default();
    assert_eq!(flash.step(1_358, ms(10)), None);
    assert_eq!(flash.step(1_358, ms(40)), None);
    assert_eq!(flash.next_us(ms(40)), None);
    // The change keeps the old amount, lit, for 250 ms.
    assert_eq!(flash.step(1_348, ms(100)), shown(1_358, true));
    assert_eq!(flash.next_us(ms(100)), Some(ms(250)));
    // A second change in that time only replaces the amount to come.
    assert_eq!(flash.step(1_338, ms(200)), shown(1_358, true));
    assert_eq!(flash.step(1_338, ms(349)), shown(1_358, true));
    assert!(!flash.due(ms(349)));
    assert!(flash.due(ms(350)), "a due step asks for a frame");
    // Then the new amount, still lit, for 200 ms.
    assert_eq!(flash.step(1_338, ms(350)), shown(1_338, true));
    assert_eq!(flash.next_us(ms(350)), Some(ms(200)));
    assert_eq!(flash.step(1_338, ms(400)), shown(1_338, true));
    // A change in that part shows at once.
    assert_eq!(flash.step(1_328, ms(450)), shown(1_328, true));
    assert_eq!(flash.step(1_328, ms(549)), shown(1_328, true));
    // Then the box's own color.
    assert_eq!(flash.step(1_328, ms(550)), None);
    assert!(!flash.lit);
    assert_eq!(flash.next_us(ms(550)), None);
    // A change on the frame that ends the flash is consumed with it:
    // the box keeps the amount before it, unlit, until the next change.
    let mut ending = FundsFlash::default();
    assert_eq!(ending.step(100, ms(10)), None);
    assert_eq!(ending.step(90, ms(20)), shown(100, true));
    assert_eq!(ending.step(90, ms(270)), shown(90, true));
    assert_eq!(ending.step(80, ms(470)), shown(90, false));
    assert_eq!(ending.step(80, ms(500)), shown(90, false));
    assert_eq!(ending.next_us(ms(500)), None);
    assert_eq!(ending.step(70, ms(600)), shown(90, true));
    // A still frame shows the funds as they stand and ends a flash.
    assert_eq!(flash.step(1_000, ms(600)), shown(1_328, true));
    assert_eq!(flash.step(1_000, 0), None);
    assert_eq!(flash.step(1_000, ms(700)), None);
    assert_eq!(flash.next_us(ms(700)), None);
    // Above the cap the box's text does not change, so nothing flashes.
    assert_eq!(flash.step(10_000_000, ms(800)), shown(1_000, true));
    assert_eq!(flash.step(10_000_000, ms(1_050)), shown(9_999_999, true));
    assert_eq!(flash.step(10_000_000, ms(1_250)), None);
    assert_eq!(flash.step(10_001_000, ms(1_300)), None);
    assert!(!flash.lit);
    assert_eq!(flash.next_us(ms(1_300)), None);
}

#[test]
fn pause_blink_toggles_every_500ms_and_resets_unlit() {
    let mut blink = ClockBlink::default();
    let normal = (sims_sim::speed::NORMAL, -1);
    let idle_normal = (sims_sim::speed::IDLE, sims_sim::speed::NORMAL);
    let idle_ultra = (sims_sim::speed::IDLE, sims_sim::speed::ULTRA);
    let reset_normal = (sims_sim::speed::NORMAL, sims_sim::speed::NORMAL);
    assert!(!blink.pause_lit());
    // Entering Live-mode pause starts unlit (cyan row 0, 0x53b707..0x53b74d).
    assert!(!blink.sync(
        true,
        Mode::Live,
        false,
        Some(Speed::Normal),
        normal,
        100_000
    ));
    assert!(!blink.pause_lit());
    // 499.999 ms later: still unlit.
    assert!(!blink.sync(
        true,
        Mode::Live,
        false,
        Some(Speed::Normal),
        normal,
        599_999
    ));
    assert!(!blink.pause_lit());
    // At 500 ms: flips to lit (red row 1, 0x53b500..0x53b528).
    assert!(blink.sync(
        true,
        Mode::Live,
        false,
        Some(Speed::Normal),
        normal,
        600_000
    ));
    assert!(blink.pause_lit());
    // At 1000 ms: flips back to unlit.
    assert!(blink.sync(
        true,
        Mode::Live,
        false,
        Some(Speed::Normal),
        normal,
        1_100_000
    ));
    assert!(!blink.pause_lit());
    // A 1-second stall (2x 500 ms) toggles once and re-arms 500 ms from
    // the current clock (0x53b500..0x53b52e -> 0x5daf1c..0x5daf31).
    assert!(blink.sync(
        true,
        Mode::Live,
        false,
        Some(Speed::Normal),
        normal,
        2_100_000
    ));
    assert!(blink.pause_lit());
    assert!(!blink.sync(
        true,
        Mode::Live,
        false,
        Some(Speed::Normal),
        normal,
        2_599_999
    ));
    assert!(blink.sync(
        true,
        Mode::Live,
        false,
        Some(Speed::Normal),
        normal,
        2_600_000
    ));
    assert!(!blink.pause_lit());
    // Unpausing clears lit and kills the timer; re-pausing starts fresh unlit.
    assert!(blink.sync(
        true,
        Mode::Live,
        false,
        Some(Speed::Normal),
        normal,
        3_100_000
    ));
    assert!(blink.pause_lit());
    assert!(blink.sync(
        false,
        Mode::Live,
        false,
        Some(Speed::Normal),
        normal,
        3_200_000
    ));
    assert!(!blink.pause_lit());
    assert!(!blink.sync(
        true,
        Mode::Live,
        false,
        Some(Speed::Normal),
        normal,
        3_400_000
    ));
    assert!(!blink.pause_lit());
    assert!(!blink.sync(
        true,
        Mode::Live,
        false,
        Some(Speed::Normal),
        normal,
        3_899_999
    ));
    assert!(blink.sync(
        true,
        Mode::Live,
        false,
        Some(Speed::Normal),
        normal,
        3_900_000
    ));
    assert!(blink.pause_lit());

    // Switching directly from lit Pause (state 2) to Ultra (state 3)
    // clears pause_lit, starts ultra_lit unlit, and toggles ultra_lit at
    // 500 ms (`0x53b6bc -> 0x53b757`, `0x53b4c9..0x53b4fe`).
    assert!(blink.sync(
        false,
        Mode::Live,
        true,
        Some(Speed::Normal),
        idle_normal,
        4_000_000
    ));
    assert!(!blink.pause_lit());
    assert!(!blink.ultra_lit());
    assert!(!blink.sync(
        false,
        Mode::Live,
        true,
        Some(Speed::Normal),
        idle_normal,
        4_499_999
    ));
    assert!(blink.sync(
        false,
        Mode::Live,
        true,
        Some(Speed::Normal),
        idle_normal,
        4_500_000
    ));
    assert!(blink.ultra_lit());

    // Scripted `0x10c` speed refresh at 4_700_000 clears Ultra's selected
    // bit (`0x53b121..0x53b128`) without resetting the running 500 ms
    // timer (`since = 4_500_000`), so the next callback at 5_000_000 turns
    // Ultra back on.
    assert!(blink.sync(
        false,
        Mode::Live,
        true,
        Some(Speed::Normal),
        reset_normal,
        4_700_000
    ));
    assert!(!blink.ultra_lit());
    assert!(!blink.sync(
        false,
        Mode::Live,
        true,
        Some(Speed::Normal),
        reset_normal,
        4_999_999
    ));
    assert!(blink.sync(
        false,
        Mode::Live,
        true,
        Some(Speed::Normal),
        reset_normal,
        5_000_000
    ));
    assert!(blink.ultra_lit());
    // Leaving idle speed clears state 3.
    assert!(blink.sync(
        false,
        Mode::Live,
        false,
        Some(Speed::Normal),
        normal,
        5_100_000
    ));
    assert!(!blink.ultra_lit());

    // Entering idle speed from state 0 with Ultra selected arms state 3
    // (`0x53b56f..0x53b57b`); callback at 5_700_000 skips toggle and
    // re-arms (`0x53b4e4 -> 0x53b521`). A scripted reset to Normal at
    // 5_900_000 then flips Ultra on at 6_200_000 (existing cadence, not
    // delayed by a fresh 500 ms).
    assert!(!blink.sync(
        false,
        Mode::Live,
        true,
        Some(Speed::Ultra),
        idle_ultra,
        5_200_000
    ));
    assert!(!blink.ultra_lit());
    assert!(!blink.sync(
        false,
        Mode::Live,
        true,
        Some(Speed::Ultra),
        idle_ultra,
        5_700_000
    ));
    assert!(!blink.ultra_lit());
    assert!(!blink.sync(
        false,
        Mode::Live,
        true,
        Some(Speed::Normal),
        reset_normal,
        5_900_000
    ));
    assert!(!blink.ultra_lit());
    assert!(!blink.sync(
        false,
        Mode::Live,
        true,
        Some(Speed::Normal),
        reset_normal,
        6_199_999
    ));
    assert!(blink.sync(
        false,
        Mode::Live,
        true,
        Some(Speed::Normal),
        reset_normal,
        6_200_000
    ));
    assert!(blink.ultra_lit());
}

#[test]
fn an_icon_takes_one_press_until_released_or_gone() {
    let icon = |uid| Icon {
        uid,
        picture: Picture::Object(1),
        yellow: false,
        cancelled: false,
        rect: Rect::new(32, 32, 45, 45),
    };
    let mut pressed = Pressed::default();
    assert!(pressed.press(7));
    assert!(!pressed.press(7));
    // A cancel that failed lets the icon be pressed again.
    pressed.release(7);
    assert!(pressed.press(7));
    // Shown again, the press stays; gone, it goes.
    let mut queue = Queue {
        person: Some(1),
        pet: false,
        icons: vec![icon(7)],
    };
    pressed.keep(&queue);
    assert!(!pressed.press(7));
    queue.icons.clear();
    pressed.keep(&queue);
    assert!(pressed.press(7));
}

#[test]
fn shown_headline_steps_every_twelve_ticks_and_gates_unselected_visibility() {
    let mut forward = ShownHeadline {
        guid: 1,
        backdrop: 0,
        icon: sims_vm::HeadlineIcon::Sprite(805),
        overlay: 0,
        always_visible: true,
        frames: 3,
        frame: 0,
        step: 1,
        ticks: 0,
    };
    // Always-visible skill bar draws for both selected and unselected people.
    assert_eq!(
        forward.for_draw(10, Some(99)),
        Some(sims_render::HeadlineDraw {
            backdrop: 0,
            icon: Some(sims_render::HeadlineIconDraw::Sprite { id: 805, frame: 0 }),
            overlay: 0,
        })
    );
    for _ in 0..11 {
        forward.step();
        assert_eq!(forward.frame, 0);
    }
    forward.step();
    assert_eq!(forward.frame, 1);
    for _ in 0..24 {
        forward.step();
    }
    assert_eq!(forward.frame, 0);

    // Reverse animation wraps from 0 back to frames - 1, and gates on selection
    // when always_visible is false.
    let mut reverse = ShownHeadline {
        always_visible: false,
        frame: 0,
        step: -1,
        ticks: 0,
        ..forward
    };
    assert_eq!(reverse.for_draw(10, Some(99)), None);
    assert!(reverse.for_draw(10, Some(10)).is_some());
    for _ in 0..12 {
        reverse.step();
    }
    assert_eq!(reverse.frame, 2);

    // Kind-7 catalog picture is preserved even with backdrop 3 (0) and no overlay.
    let picture_only = ShownHeadline {
        backdrop: 0,
        icon: sims_vm::HeadlineIcon::Picture(0x1234),
        overlay: 0,
        always_visible: true,
        ..forward
    };
    assert_eq!(
        picture_only.for_draw(10, Some(99)),
        Some(sims_render::HeadlineDraw {
            backdrop: 0,
            icon: Some(sims_render::HeadlineIconDraw::Picture(0x1234)),
            overlay: 0,
        })
    );

    // Empty sprite (id == 0) with no backdrop or overlay draws nothing.
    let empty = ShownHeadline {
        backdrop: 0,
        icon: sims_vm::HeadlineIcon::Sprite(0),
        overlay: 0,
        always_visible: true,
        ..forward
    };
    assert_eq!(empty.for_draw(10, Some(10)), None);
}

/// The `v` notice reads the install's `UIText.iff` `STR# 154` entries 11
/// and 10 (0x4d104b).
#[test]
fn the_build_version_notice_reads_the_installs_misc_strings() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        return;
    };
    let install = Install::detect(std::path::Path::new(&root)).expect("the install");
    let (title, product) = dialog_input::build_version_strings(&install);
    assert_eq!(title, "Build Version");
    assert_eq!(product.as_deref(), Some("The Sims Complete Collection"));
}

/// Every help balloon trigger and inventory item is a `cTSWinBtn`
/// subclass with the default mask 9 that is never disabled, so a press
/// on one clicks (`0x5e44a8`). So is each Options help label
/// (`0x514578`). The Sound volume sliders are `cTSWinSlider`s, which call
/// no sound (#765).
#[test]
fn help_triggers_and_inventory_items_click_and_the_sliders_are_silent() {
    use pointer::{ButtonSound, button_sound, pressed_item};
    use sims_ui::balloon::{Help, JobGadget};
    use sims_ui::command::{Command, VolumeChannel};
    use sims_ui::household::InventoryEntry;
    use sims_ui::hud::{Item, Kind};
    let panel = Rect::new(0, 0, 400, 100);
    let at = |kind: Kind, command: Option<Command>| Item {
        rect: Rect::new(10, 10, 50, 20),
        kind,
        command,
    };
    let helps = [
        (
            Kind::Area,
            Help::Need {
                pet: false,
                index: 0,
            },
        ),
        (
            Kind::Area,
            Help::Need {
                pet: true,
                index: 7,
            },
        ),
        (Kind::Sign { sign: 3, panel }, Help::Sign(3)),
        (
            Kind::TraitLabel {
                index: 2,
                panel,
                language: 0,
            },
            Help::Trait(2),
        ),
        (Kind::Area, Help::ReportCard),
        (
            Kind::Area,
            Help::PetSkill {
                cat: true,
                index: 1,
            },
        ),
        (Kind::Area, Help::FameSkill(5)),
        (Kind::Area, Help::FameLevel(4)),
        (Kind::Area, Help::FameFriends),
        (Kind::Area, Help::JobSkill(0)),
        (Kind::Area, Help::JobGadget(JobGadget::Performance)),
        (Kind::Area, Help::Interest(18)),
        (Kind::Area, Help::Relation(0)),
        (Kind::HouseLabel { index: 8, panel }, Help::House(8)),
    ];
    for (kind, help) in helps {
        let item = at(kind, Some(Command::Help(help)));
        assert_eq!(button_sound(&item), Some(ButtonSound::Click), "{help:?}");
        let items = [item];
        let pressed = pressed_item(&items, [20, 20]).expect("the trigger takes the press");
        assert_eq!(button_sound(pressed), Some(ButtonSound::Click), "{help:?}");
    }
    let gift = at(
        Kind::InventoryItem {
            entry: InventoryEntry {
                kind: 0,
                guid: 7,
                count: 1,
                name: String::new(),
            },
            selected: false,
        },
        Some(Command::SelectInventoryItem(Some(7))),
    );
    assert_eq!(button_sound(&gift), Some(ButtonSound::Click));
    // An Options help label is a plain `cTSWinBtn` toggle (`0x514578`).
    let label = [at(
        Kind::Text {
            text: "Shadows".to_owned(),
            size: 10,
            rgb: [0; 3],
            align: sims_ui::hud::Align::Left,
        },
        Some(Command::OptionsHelp(sims_ui::command::OptionsHelp::Shadows)),
    )];
    let pressed = pressed_item(&label, [20, 20]).expect("the label takes the press");
    assert_eq!(button_sound(pressed), Some(ButtonSound::Click));
    // A text with nothing to ask for is no button.
    let plain = at(
        Kind::Text {
            text: "Sound".to_owned(),
            size: 10,
            rgb: [0; 3],
            align: sims_ui::hud::Align::Left,
        },
        None,
    );
    assert_eq!(button_sound(&plain), None);

    // The slider's press finds no button at all.
    let slider = [at(
        Kind::Slider {
            channel: VolumeChannel::Music,
            value: 5,
        },
        None,
    )];
    assert_eq!(pressed_item(&slider, [20, 20]), None);
    assert_eq!(button_sound(&slider[0]), None);
    // An area with nothing to ask for is no button.
    assert_eq!(button_sound(&at(Kind::Area, None)), None);
}
