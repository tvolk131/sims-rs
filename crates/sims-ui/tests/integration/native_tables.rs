//! The UI's static position tables against an image of the 1.91
//! executable. `SIMS_BINARY` names a dump of the loaded process based at
//! `0x400000` (its zero-initialised tables are filled at start-up, so the
//! file on disk will not do); without it these tests do nothing.

use sims_ui::command::{Command, Mode};
use sims_ui::household::Snapshot;
use sims_ui::hud::{self, CLUSTER, Controls, Kind, id};
use sims_ui::native_tables::{NativeTable, tables};
use sims_ui::options::OptionsTexts;

const IMAGE_BASE: u32 = 0x40_0000;

fn image() -> Option<Vec<u8>> {
    let path = std::env::var_os("SIMS_BINARY")?;
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|e| panic!("SIMS_BINARY {}: {e}", path.to_string_lossy()));
    assert!(bytes.starts_with(b"MZ"), "SIMS_BINARY is not an image");
    Some(bytes)
}

/// `n` `[i32; 2]` pairs at `address`.
fn pairs(image: &[u8], address: u32, n: usize) -> Vec<[i32; 2]> {
    let start = (address - IMAGE_BASE) as usize;
    let word = |at: usize| i32::from_le_bytes(image[at..at + 4].try_into().unwrap());
    (0..n)
        .map(|i| [word(start + 8 * i), word(start + 8 * i + 4)])
        .collect()
}

#[test]
fn every_registered_table_matches_the_image() {
    let Some(image) = image() else { return };
    let tables = tables();
    assert!(tables.len() >= 48, "{} tables registered", tables.len());
    let wrong: Vec<String> = tables
        .iter()
        .filter_map(|table: &NativeTable| {
            let ours = (table.points)();
            let native = pairs(&image, table.address, ours.len());
            (ours != native).then(|| {
                format!(
                    "{:#x} {}: ours {ours:?}, native {native:?}",
                    table.address, table.what
                )
            })
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The cluster's buttons (`0x6f4530..0x6f4558`, `0x6f45a0..0x6f4618`,
/// set at `0x537be9..0x537df1`), its clock box (`0x6f4578`) and its money
/// box's right end (x `0x6f4590`, y `0x6f459c`), as the HUD lays them
/// out. Three entries the original stores but never reads back as
/// positions (`0x6f4558`, `0x6f4594`, `0x6f4618`) are left out.
#[test]
fn hud_cluster_matches_the_image() {
    let Some(image) = image() else { return };
    let mut world = sims_sim::World::empty();
    world.budget.funds = 2500;
    let mut snapshot = Snapshot::read(&world, &[]);
    snapshot.show_money = true;
    snapshot.residential = true;
    let controls = Controls {
        mode: Mode::Live,
        ..Controls::default()
    };
    let size = [800, 600];
    let items =
        hud::layout_with_options(size, &snapshot, &controls, &OptionsTexts::default(), None);
    let origin = [0, size[1] - CLUSTER[1]];
    let local = |x: i32, y: i32| [x - origin[0], y - origin[1]];
    let button = |want: i32| {
        items
            .iter()
            .find_map(|item| match item.kind {
                Kind::Button { id, .. } if id == want => Some(local(item.rect.x, item.rect.y)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no button {want}"))
    };
    let buttons: [(u32, i32); 18] = [
        (0x6f4530, id::HELP),
        (0x6f4538, id::ULTRA),
        (0x6f4540, id::FAST),
        (0x6f4548, id::NORMAL),
        (0x6f45a0, id::PHOTO),
        (0x6f45a8, id::BUY),
        (0x6f45b0, id::BUILD),
        (0x6f45b8, id::OPTIONS),
        (0x6f45c0, id::LIVE),
        (0x6f45c8, id::WALLS_DOWN),
        (0x6f45d0, id::CUTAWAY),
        (0x6f45d8, id::WALLS_UP),
        (0x6f45e0, id::ZOOM_OUT),
        (0x6f45e8, id::ZOOM_IN),
        (0x6f45f0, id::ROTATE_LEFT),
        (0x6f45f8, id::ROTATE_RIGHT),
        (0x6f4600, id::FLOOR_DOWN),
        (0x6f4608, id::FLOOR_UP),
    ];
    let mut wrong = Vec::new();
    let mut check = |address: u32, what: String, ours: [i32; 2]| {
        let native = pairs(&image, address, 1)[0];
        if ours != native {
            wrong.push(format!(
                "{address:#x} {what}: ours {ours:?}, native {native:?}"
            ));
        }
    };
    for (address, want) in buttons {
        check(address, format!("button {want}"), button(want));
    }
    check(0x6f4610, format!("button {}", id::ROOF), button(id::ROOF));
    let pause = items
        .iter()
        .find(|item| matches!(item.kind, Kind::Pause { .. }))
        .expect("pause button");
    check(0x6f4550, "pause".into(), local(pause.rect.x, pause.rect.y));
    let clock = items
        .iter()
        .find(|item| matches!(&item.kind, Kind::Text { text, .. } if *text == snapshot.clock()))
        .expect("clock box");
    check(
        0x6f4578,
        "clock box".into(),
        local(clock.rect.x, clock.rect.y),
    );
    let money = items
        .iter()
        .find(|item| item.command == Some(Command::OpenBudget))
        .expect("money box");
    // `0x539077..0x53908e` takes the right end's x from `0x6f4590` and its
    // y from `0x6f459c`.
    let money_right = local(money.rect.x + money.rect.width, money.rect.y);
    let native_money = [
        pairs(&image, 0x6f4590, 1)[0][0],
        pairs(&image, 0x6f459c, 1)[0][0],
    ];
    if money_right != native_money {
        wrong.push(format!(
            "0x6f4590/0x6f459c money box's right end: ours {money_right:?}, native {native_money:?}"
        ));
    }
    let clock_right = local(clock.rect.x + clock.rect.width, 0)[0];
    let native_right = pairs(&image, 0x6f4580, 1)[0][0];
    if clock_right != native_right {
        wrong.push(format!(
            "0x6f4580 clock box's right: ours {clock_right}, native {native_right}"
        ));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Each Buy catalog's laid-out root and subcategory buttons stand at the
/// points the image's own table for that catalog holds (`0x506765`), so a
/// layout that reads another catalog's copy fails here even when every
/// copy is right. The addresses and the columns shown are written out
/// here rather than taken from `sims-ui`, so a wrong catalog mapping
/// fails too. The seven subcategory tables hold the same points, so for
/// subcategories this checks the points, not which table was read.
#[test]
fn buy_layouts_read_their_catalogs_tables() {
    use sims_ui::art::Art;
    use sims_ui::buy::{self, BuyCatalog, BuySort, BuyState, BuyZone};
    let Some(image) = image() else { return };
    let art = Art::default();
    let catalog = BuyCatalog::default();
    let size = [800, 600];
    let strip_y = size[1] - hud::STRIP;
    // `(zone, sort, root table, subcategory table)`, from the cases of
    // `0x506765`. A residential lot shows all eight columns, a commercial
    // one columns 0 to 3 and 7.
    let views = [
        (BuyZone::Residential, BuySort::ByRoom, 0x6f35d0, 0x6f3590),
        (
            BuyZone::Residential,
            BuySort::ByFunction,
            0x6f3550,
            0x6f3510,
        ),
        (BuyZone::Downtown, BuySort::ByFunction, 0x6f34d0, 0x6f3390),
        (BuyZone::Vacation, BuySort::ByFunction, 0x6f3450, 0x6f32d0),
        (BuyZone::Community, BuySort::ByFunction, 0x6f3410, 0x6f3290),
        (BuyZone::StudioTown, BuySort::ByFunction, 0x6f3490, 0x6f3350),
        (BuyZone::MagicTown, BuySort::ByFunction, 0x6f33d0, 0x6f3310),
    ];
    let mut wrong = Vec::new();
    for (zone, sort, root_table, subcategory_table) in views {
        let columns: Vec<usize> = if zone == BuyZone::Residential {
            (0..8).collect()
        } else {
            vec![0, 1, 2, 3, 7]
        };
        let roots = pairs(&image, root_table, 8);
        let subcategories = pairs(&image, subcategory_table, 8);
        let layout = |category: Option<usize>| {
            let mut state = BuyState::default();
            state.set_zone(zone);
            state.sort = sort;
            state.category = category;
            buy::layout(size, &catalog, &state, &art, 50_000)
        };
        let mut seen = 0;
        for w in &layout(None).widgets {
            if let Some(Command::BuyCategory(i)) = w.command {
                let [x, y] = roots[columns[i]];
                seen += 1;
                if [w.rect.x, w.rect.y] != [x, strip_y + y] {
                    wrong.push(format!(
                        "{zone:?} {sort:?} root {i}: ours {:?}, native {:?}",
                        [w.rect.x, w.rect.y - strip_y],
                        [x, y]
                    ));
                }
            }
        }
        assert_eq!(seen, columns.len(), "{zone:?} {sort:?} roots");
        for category in 0..columns.len() {
            let mut shown = 0;
            for w in &layout(Some(category)).widgets {
                if let Some(Command::BuySubcategory(sub)) = w.command {
                    shown += 1;
                    let [x, y] = subcategories[sub];
                    if [w.rect.x, w.rect.y] != [x, strip_y + y] {
                        wrong.push(format!(
                            "{zone:?} {sort:?} category {category} subcategory {sub}: ours {:?}, native {:?}",
                            [w.rect.x, w.rect.y - strip_y],
                            [x, y]
                        ));
                    }
                }
            }
            assert!(
                shown >= 4,
                "{zone:?} {sort:?} category {category}: {shown} subcategories"
            );
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
