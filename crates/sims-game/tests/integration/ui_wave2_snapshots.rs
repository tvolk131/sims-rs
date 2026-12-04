//! Headless snapshots of the UI Honesty Audit Wave 2 panels on the Goth
//! house (Lot 5) with the real Complete Collection art: the native phone
//! book (kind 10), the filtered wardrobe (kind 6), charm (kind 14) and pet
//! (kind 9) pickers, the Spellbook, the Photo Album, the Travel dialog and
//! the Import Family picker.
//!
//! Each panel must open and draw. `SIMS_UI_SNAPSHOT_OUT=<dir>` also writes
//! one PNG per panel for visual review. Needs `SIMS_INSTALL`; skips cleanly
//! without it.

use crate::common::TempDir;
use sims_content::ui_graphics::{US_ENGLISH, UiGraphics};
use sims_content::{Catalog, Index, Install};
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;
use sims_game::game::goth_house;
use sims_game::hud::DialogKey;
use sims_game::neighborhood::NeighborhoodShell;
use sims_game::{Frames, Game, Options};
use sims_render::{Canvas, png};
use sims_sim::neighbors::{FAMILY, KIND, Row};
use sims_ui::art::Art;
use sims_ui::neighborhood::{BarButton, BarLayout};
use sims_ui::shop::ShopCommand;
use sims_vm::{SpecialPanelRequest, SpecialPanelResponse};
use std::path::{Path, PathBuf};

const SIZE: [i32; 2] = [800, 600];

/// The folder `name` names, or `None` when it is unset. A set variable
/// that is not a folder fails the test instead of skipping it, so a typo or
/// an unmounted fixture cannot pass with nothing checked.
fn env_dir(name: &str) -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os(name)?);
    assert!(dir.is_dir(), "{name}={} is not a folder", dir.display());
    Some(dir)
}

fn snapshot(name: &str, canvas: &Canvas) {
    let Some(out) = std::env::var_os("SIMS_UI_SNAPSHOT_OUT").map(PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&out).expect("create snapshot dir");
    std::fs::write(out.join(format!("{name}.png")), png::encode(canvas)).expect("write PNG");
}

fn open_goth(root: &Path) -> Game {
    let mut game = Game::open(&Options {
        house: goth_house(root),
        install: root.to_path_buf(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("open Goth house");
    game.resize(SIZE);
    game.render();
    game
}

/// The GUID of a person type whose skeleton (`STR# 200` entry 0) is a dog's.
fn dog_guid(install: &Install) -> Option<u32> {
    let index = Index::build(install).ok()?;
    let catalog = Catalog::build(&index).ok()?;
    catalog
        .objects
        .iter()
        .filter(|o| o.kind == 2)
        .find_map(|o| {
            let bytes = index.resources.get(o.resource)?.read().ok()?;
            let iff = Iff::parse(bytes).ok()?;
            let chunk = iff.get(b"STR#", 200)?;
            let table = StringTable::parse(iff.data(chunk)).ok()?;
            let skeleton = table.get(0, 1)?.to_ascii_lowercase();
            skeleton.contains("dog").then_some(o.guid)
        })
}

/// Asserts the panel actually painted: at least a third of the central
/// 400×300 window differs from `before`, the same view with no panel.
fn assert_drawn(name: &str, before: &[u32], after: &Canvas) {
    assert_eq!(
        before.len(),
        after.color.len(),
        "{name}: frame size changed"
    );
    let (w, h) = (after.width, after.color.len() / after.width);
    let (x0, y0) = (w / 2 - 200, h / 2 - 150);
    let changed = (y0..y0 + 300)
        .flat_map(|y| (x0..x0 + 400).map(move |x| y * w + x))
        .filter(|&i| before[i] != after.color[i])
        .count();
    assert!(
        changed * 3 >= 400 * 300,
        "{name} must draw over the view: only {changed} of 120000 central pixels changed"
    );
}

/// Asserts the album drew the native `scrapback.bmp` (1200, 700×560,
/// centered): its left bevel (`x` 2..16, `y` 100..400, covered by nothing
/// else) matches the bitmap. The 9-slice fallback fails this.
fn assert_scrapback(install: &Install, canvas: &Canvas) {
    let ui = UiGraphics::open(install).expect("open UIGraphics");
    let art = sims_ui::album::load_art(&ui, US_ENGLISH).expect("load album art");
    let scrap = art
        .image(sims_ui::album::SCRAP_BACK)
        .expect("scrapback.bmp loads");
    assert_eq!([scrap.width, scrap.height], [700, 560]);
    let h = canvas.color.len() / canvas.width;
    let (ox, oy) = ((canvas.width - 700) / 2, (h - 560) / 2);
    let (mut opaque, mut matched) = (0, 0);
    for y in 100..400 {
        for x in 2..16 {
            let i = (y * 700 + x) * 4;
            let px = &scrap.rgba[i..i + 4];
            if px[3] != 255 {
                continue;
            }
            opaque += 1;
            let ours = canvas.color[(oy + y) * canvas.width + ox + x];
            let ours = [(ours >> 16) as u8, (ours >> 8) as u8, ours as u8];
            if ours.iter().zip(px).all(|(a, b)| a.abs_diff(*b) <= 8) {
                matched += 1;
            }
        }
    }
    assert!(
        opaque >= 1000,
        "scrapback's left bevel is opaque ({opaque})"
    );
    assert!(
        matched * 100 >= opaque * 95,
        "the album draws native scrapback.bmp: {matched} of {opaque} bevel pixels match"
    );
}

/// Opens `request` over `world` (closing the previous panel), checks a
/// modal is up and painted, and snapshots it.
fn preview(
    game: &mut Game,
    name: &str,
    request: SpecialPanelRequest,
    world: &sims_sim::World,
    before: &[u32],
) {
    game.preview_special_panel(request.clone(), world);
    game.render();
    assert!(game.has_dialog(), "{name} must open a modal");
    assert_eq!(game.active_special_panel_request(), Some(&request));
    assert_drawn(name, before, game.canvas());
    snapshot(name, game.canvas());
}

#[test]
fn wave2_panels_open_and_draw_with_native_art() {
    let Some(root) = env_dir("SIMS_INSTALL") else {
        eprintln!("skipping: set SIMS_INSTALL to snapshot the Wave 2 panels");
        return;
    };
    let install = Install::detect(&root).expect("open install");

    let mut game = open_goth(&root);
    let before = game.canvas().color.clone();
    let world = game.lot().world().clone();
    let sim = world.selected().expect("Mortimer selected");
    let neighbor = world.objects[&sim]
        .person
        .as_ref()
        .and_then(|p| p.data.get(31).copied())
        .expect("Mortimer's neighbor id");

    // A fresh Mortimer knows only his family, whom the phone book leaves
    // out ("doesn't know anyone"). Give him ten townies to page through.
    preview(
        &mut game,
        "phonebook-empty",
        SpecialPanelRequest::CallNeighbor {
            caller_neighbor: neighbor,
        },
        &world,
        &before,
    );
    assert!(
        game.phonebook_snapshot()
            .expect("phone book")
            .entries
            .is_empty()
    );
    let mut social_world = world.clone();
    let goth_family = social_world
        .neighbors
        .slots
        .iter()
        .flatten()
        .find(|r| r.id == neighbor)
        .map(|r| r.data[FAMILY])
        .expect("Mortimer's record");
    // Callable as `0x522ea1` has it: a member of a listed family other
    // than the caller's, which below ID 2000 needs a house.
    let callable = |r: &&sims_sim::neighbors::Neighbor| {
        let family = r.data[FAMILY];
        r.id > 0
            && r.data[KIND] <= 1
            && family != goth_family
            && world.families.iter().any(|f| {
                f.id == i32::from(family)
                    && f.members.contains(&r.guid)
                    && (family >= 2000 || (family != 0 && f.house >= 1))
            })
    };
    let candidates: Vec<i16> = social_world
        .neighbors
        .slots
        .iter()
        .flatten()
        .filter(callable)
        .map(|r| r.id)
        .take(11)
        .collect();
    assert!(candidates.len() >= 2, "the neighborhood has other families");
    // The last candidate gets a row without values, which `0x522f17`
    // skips; the first gets a second row, listed once.
    let (&unmet, townies) = candidates.split_last().expect("candidates");
    let townies = townies.to_vec();
    let mortimer = social_world
        .neighbors
        .slots
        .iter_mut()
        .flatten()
        .find(|r| r.id == neighbor)
        .expect("Mortimer's record");
    for (i, &id) in townies.iter().enumerate() {
        let i = i as i32;
        mortimer.relationships.push(Row {
            target: i32::from(id),
            values: vec![i * 22 - 60, i * 15 - 30],
        });
    }
    mortimer.relationships.push(Row {
        target: i32::from(unmet),
        values: Vec::new(),
    });
    mortimer.relationships.push(Row {
        target: i32::from(townies[0]),
        values: vec![90, 90],
    });
    preview(
        &mut game,
        "phonebook",
        SpecialPanelRequest::CallNeighbor {
            caller_neighbor: neighbor,
        },
        &social_world,
        &before,
    );
    let listed: Vec<i16> = game
        .phonebook_snapshot()
        .expect("phone book")
        .entries
        .iter()
        .map(|e| e.neighbor_id)
        .collect();
    assert_eq!(
        listed, townies,
        "every townie Mortimer knows is listed once, in his row order"
    );

    preview(
        &mut game,
        "wardrobe-everyday",
        SpecialPanelRequest::WardrobeShop {
            person: sim,
            mode: 0,
        },
        &world,
        &before,
    );
    let wardrobe = game.shop_snapshot().expect("wardrobe").clone();
    assert!(
        !wardrobe.items.is_empty(),
        "the everyday wardrobe lists outfits"
    );
    // The view opens on Mortimer as he is (`0x56d3d9`), and the chosen
    // outfit is the first one equal to his everyday row
    // (`b004mafit_01,BODY=B004MAFitlgt_rat`, matched ignoring case as
    // `0x40d0a4` does), not the list's first.
    let worn = wardrobe
        .tried_on_item_id
        .clone()
        .expect("the wardrobe opens on the outfit Mortimer wears");
    let at = wardrobe
        .items
        .iter()
        .position(|item| item.id == worn)
        .expect("a listed outfit");
    assert_ne!(at, 0, "Mortimer's outfit is not the list's first");
    assert_eq!(
        game.shop_dialog()
            .chosen_item(&wardrobe)
            .map(|item| item.id.as_str()),
        Some(worn.as_str()),
        "the worn outfit is the one OK answers"
    );
    assert!(
        matches!(
            game.shop_dialog().submit(&wardrobe),
            Some(ShopCommand::Buy { item_id, .. }) if item_id == worn
        ),
        "OK untouched answers the worn outfit, not the first"
    );
    assert!(
        wardrobe.preview_image.is_some(),
        "the wardrobe opens with the outfit in 3D: {:?}",
        wardrobe.preview_label
    );
    // Previous shows the outfit before it.
    assert!(game.shop_select_prev(), "the previous arrow moves");
    assert_eq!(
        game.shop_snapshot()
            .expect("wardrobe")
            .tried_on_item_id
            .as_ref(),
        Some(&wardrobe.items[at - 1].id),
        "previous shows the outfit before the worn one"
    );
    preview(
        &mut game,
        "charm-transform",
        SpecialPanelRequest::CharmTransform { person: sim },
        &world,
        &before,
    );
    // `cWinCharmDlg` (`0x536a6b`) steps eight costume presets, starting at
    // preset 0; for an adult man preset 0 is suit 48 (`0x5374d3`), and an
    // immediate OK sends it (`0x5373df`).
    let charm = game.shop_snapshot().expect("charm").clone();
    assert_eq!(charm.items.len(), 8, "the Charm has eight presets");
    assert_eq!(
        charm.tried_on_item_id.as_deref(),
        Some("special_charm:0"),
        "the Charm opens on preset 0"
    );
    // The arrows wrap through all eight: previous from preset 0 is 7.
    assert!(game.shop_select_prev(), "the previous arrow moves");
    assert_eq!(
        game.shop_snapshot()
            .expect("charm")
            .tried_on_item_id
            .as_deref(),
        Some("special_charm:7"),
        "previous wraps from preset 0 to 7"
    );
    assert!(game.shop_select_next(), "the next arrow moves");
    game.shop_submit();
    assert_eq!(
        game.preview_special_panel_reply(),
        Some(&SpecialPanelResponse::Selection {
            accepted: true,
            index: 48,
        }),
        "OK on preset 0 sends suit 48 for an adult man"
    );
    // It is `cWinCharmDlg`, titled from its own `STR# 273` (`0x536c26`).
    assert_eq!(charm.choice, Some(sims_ui::shop::ChoiceDialog::Charm));
    // Cancel sends the suit on show as well (`0x5373fc`), not accepted:
    // preset 2 is 44 for an adult man.
    let charm_on = |game: &mut Game, world: &sims_sim::World| {
        game.preview_special_panel(SpecialPanelRequest::CharmTransform { person: sim }, world);
        game.render();
    };
    charm_on(&mut game, &world);
    assert!(game.shop_select_next() && game.shop_select_next());
    game.shop_escape();
    assert_eq!(
        game.preview_special_panel_reply(),
        Some(&SpecialPanelResponse::Selection {
            accepted: false,
            index: 44,
        }),
        "Cancel on preset 2 sends suit 44 for an adult man"
    );
    // A woman's table (`0x5374de`: word 65 equal to 1): preset 1 is 43.
    let mut woman = world.clone();
    woman
        .objects
        .get_mut(&sim)
        .expect("Mortimer")
        .person
        .as_mut()
        .expect("person")
        .data[KIND] = 1;
    charm_on(&mut game, &woman);
    assert!(game.shop_select_next());
    game.shop_submit();
    assert_eq!(
        game.preview_special_panel_reply(),
        Some(&SpecialPanelResponse::Selection {
            accepted: true,
            index: 43,
        }),
        "OK on preset 1 sends suit 43 for an adult woman"
    );
    // A child (word 58 nonzero and below 18, compared signed): even
    // presets are the boy's 53, odd ones the skeleton, 60; age -1 counts.
    for age in [10, -1] {
        let mut child = world.clone();
        child
            .objects
            .get_mut(&sim)
            .expect("Mortimer")
            .person
            .as_mut()
            .expect("person")
            .data[58] = age;
        charm_on(&mut game, &child);
        game.shop_submit();
        assert_eq!(
            game.preview_special_panel_reply(),
            Some(&SpecialPanelResponse::Selection {
                accepted: true,
                index: 53,
            }),
            "OK on preset 0 sends the boy's 53 at age {age}"
        );
        charm_on(&mut game, &child);
        assert!(game.shop_select_prev());
        game.shop_submit();
        assert_eq!(
            game.preview_special_panel_reply(),
            Some(&SpecialPanelResponse::Selection {
                accepted: true,
                index: 60,
            }),
            "OK on preset 7 sends the skeleton, 60, at age {age}"
        );
    }
    let mut girl = world.clone();
    {
        let data = &mut girl
            .objects
            .get_mut(&sim)
            .expect("Mortimer")
            .person
            .as_mut()
            .expect("person")
            .data;
        data[KIND] = 1;
        data[58] = 8;
    }
    charm_on(&mut game, &girl);
    game.shop_submit();
    assert_eq!(
        game.preview_special_panel_reply(),
        Some(&SpecialPanelResponse::Selection {
            accepted: true,
            index: 54,
        }),
        "OK on preset 0 sends the girl's 54"
    );

    // A dog in Mortimer's place, so the pet picker has a skeleton to turn.
    if let Some(guid) = dog_guid(&install) {
        let mut dog_world = world.clone();
        let dog = dog_world.objects.get_mut(&sim).expect("Mortimer");
        dog.guid = guid;
        dog.person.as_mut().expect("person").data[KIND] = 2;
        preview(
            &mut game,
            "pet-picker",
            SpecialPanelRequest::PetPicker { pet: sim },
            &dog_world,
            &before,
        );
        // The pet dialog's view opens on the animal as it is (`0x521fd8`,
        // kind 0). This type's everyday row is `racoon,BODY=racoon`, which
        // no listed breed equals, so nothing is chosen: OK would answer
        // `-1`, and the next arrow goes to the first breed (`0x40d1bb`).
        let snap = game.shop_snapshot().expect("pet picker").clone();
        assert_eq!(snap.tried_on_item_id, None, "no breed equals the racoon");
        assert!(game.shop_dialog().chosen_item(&snap).is_none());
        assert_eq!(
            game.shop_dialog().submit(&snap),
            Some(ShopCommand::NoSelection),
            "OK with no breed in the view answers -1"
        );
        assert_eq!(snap.preview_label.as_deref(), Some("Current outfit"));
        assert!(
            snap.preview_image.is_some(),
            "the pet picker shows the animal in 3D"
        );
        assert!(game.shop_select_next(), "the next arrow moves");
        let snap = game.shop_snapshot().expect("pet picker");
        assert_eq!(
            snap.tried_on_item_id.as_deref(),
            snap.items.first().map(|item| item.id.as_str()),
            "next from no breed shows the first breed"
        );
        assert!(
            snap.preview_image.is_some(),
            "the pet picker previews the breed in 3D: {:?}",
            snap.preview_label
        );

        game.shop_rotate_preview(45);
        game.render();
        snapshot("pet-picker-preview", game.canvas());

        // Also verify a runtime-made pet (`Make New Character`, cloned GUID not
        // in catalog.by_guid) still resolves its base skeleton and renders 3D!
        let mut made_dog_world = world.clone();
        let synthetic_guid = 0x9999_0001u32;
        made_dog_world.characters.made.insert(
            synthetic_guid,
            sims_sim::characters::Character {
                template: guid,
                file: 999,
                strings: std::collections::BTreeMap::new(),
            },
        );
        let made_dog = made_dog_world.objects.get_mut(&sim).expect("slot");
        made_dog.guid = synthetic_guid;
        made_dog.person.as_mut().expect("person").data[KIND] = 2;
        preview(
            &mut game,
            "pet-picker-made",
            SpecialPanelRequest::PetPicker { pet: sim },
            &made_dog_world,
            &before,
        );
        let made_snap = game.shop_snapshot().expect("made pet picker");
        assert!(
            made_snap.items.iter().all(|item| item.supports_try_on),
            "runtime-made pet must resolve its base template skeleton for 3D try-on"
        );
        assert!(
            made_snap.preview_image.is_some(),
            "runtime-made pet must render a 3D preview"
        );

        // Cat fallback branch: when STR# 200[0] has an unknown skeleton override,
        // `pet_preview_skeleton` must reject the unloadable name, fall back to
        // native `"kat"` (`0x40ce61`), and render a 3D cat breed preview.
        let mut cat_fallback_world = world.clone();
        let cat_guid = 0x9999_0002u32;
        cat_fallback_world.characters.made.insert(
            cat_guid,
            sims_sim::characters::Character {
                template: cat_guid,
                file: 998,
                strings: std::collections::BTreeMap::from([(0, "no_such_skeleton".to_owned())]),
            },
        );
        let cat_obj = cat_fallback_world.objects.get_mut(&sim).expect("slot");
        cat_obj.guid = cat_guid;
        cat_obj.person.as_mut().expect("person").data[KIND] = 4;
        preview(
            &mut game,
            "pet-picker-cat-fallback",
            SpecialPanelRequest::PetPicker { pet: sim },
            &cat_fallback_world,
            &before,
        );
        let cat_snap = game.shop_snapshot().expect("cat picker");
        assert!(
            !cat_snap.items.is_empty() && cat_snap.items.iter().all(|item| item.supports_try_on),
            "cat fallback must resolve native kat skeleton for 3D try-on"
        );
        assert!(game.shop_select_next(), "cat picker moves to first breed");
        let cat_snap = game.shop_snapshot().expect("cat picker after next");
        assert!(
            cat_snap.preview_image.is_some(),
            "cat fallback must render a 3D cat breed preview on the kat skeleton: {:?}",
            cat_snap.preview_label
        );
    } else {
        panic!("Complete Collection must define a dog person type");
    }

    preview(
        &mut game,
        "spellbook",
        SpecialPanelRequest::SpellBook { caller: Some(sim) },
        &world,
        &before,
    );
    assert!(game.book_open(), "Spellbook opens");
    let title = &game.book_snapshot().expect("Spellbook").title;
    assert_eq!(title, "Goth Family Spellbook");

    // Shell panels: Photo Album, Travel dialog, Import Family.
    let tmp = TempDir::new("sims-ui-wave2-snapshots");
    let mut shell = NeighborhoodShell::open(
        root.clone(),
        tmp.join("saves.redb"),
        1,
        true,
        vec![3],
        Frames::default(),
    )
    .expect("open NeighborhoodShell");
    shell.resize(SIZE);
    shell.enter_lot(5).expect("enter Goth house");
    shell.render();
    let lot_view = shell.canvas().color.clone();

    shell.open_photo_album().expect("open Photo Album");
    shell.render();
    assert!(shell.album_open());
    assert_drawn("photo-album", &lot_view, shell.canvas());
    assert_scrapback(&install, shell.canvas());
    snapshot("photo-album", shell.canvas());
    shell.close_photo_album();

    shell
        .open_default_travel_dialog()
        .expect("open the Travel dialog");
    shell.render();
    assert!(shell.travel_dialog_open());
    assert_drawn("travel-dialog", &lot_view, shell.canvas());
    snapshot("travel-dialog", shell.canvas());
    shell.close_travel_dialog();

    shell.leave_lot(false).expect("back to the neighborhood");
    shell.render();
    let neighborhood_view = shell.canvas().color.clone();
    // Export the Goths as a `.FAM` so the Import picker has a family to list.
    let stored = shell
        .store()
        .load_neighborhood("UserData")
        .expect("load UserData")
        .expect("UserData exists");
    let family = stored.family_in(5).expect("Goths on lot 5").0;
    let chars = shell
        .store()
        .load_character_files("UserData")
        .expect("load characters");
    let fam = sims_vm::caf::export_family_fam(&stored, &chars, family, "Snapshot", 1, true)
        .expect("export .FAM");
    let import_dir = tmp.join("Import");
    std::fs::create_dir_all(&import_dir).expect("Import dir");
    std::fs::write(import_dir.join("Snapshot_99.FAM"), fam).expect("write .FAM");
    shell.add_import_search_dir(import_dir);
    let layout = BarLayout::compute(800, 600, shell.neighborhood_state(), &Art::default());
    let rect = layout
        .button(BarButton::ImportFamily)
        .expect("Import Family button")
        .hit_rect;
    let point = [rect.x + rect.width / 2, rect.y + rect.height / 2];
    shell.press(point);
    shell.release(point);
    shell.render();
    assert!(shell.import_picker_open(), "Import Family opens its picker");
    assert_drawn("import-family", &neighborhood_view, shell.canvas());
    snapshot("import-family", shell.canvas());
}

/// Every point on the lot (on a 6 px grid, off the panel) with something
/// under it.
fn lot_points(game: &Game) -> Vec<[i32; 2]> {
    (0..SIZE[1])
        .step_by(6)
        .flat_map(|y| (0..SIZE[0]).step_by(6).map(move |x| [x, y]))
        .filter(|&p| !game.over_panel(p) && game.under(p).is_some())
        .collect()
}

/// The Goth house `ticks` in, Mortimer selected, with no modal up.
fn goth_at(root: &Path, ticks: u32) -> Game {
    let mut game = open_goth(root);
    game.run(ticks);
    game.render();
    game
}

/// A point on the lot whose pie-menu listing changes the world at `ticks`
/// (its check trees commit), found on a throwaway copy of the same lot.
fn mutating_point(root: &Path, ticks: u32) -> [i32; 2] {
    let mut probe = goth_at(root, ticks);
    for point in lot_points(&probe) {
        let before = probe.lot().world().hash_hex();
        probe.hover(point);
        if probe.lot().world().hash_hex() != before {
            return point;
        }
    }
    panic!("no listing on the Goth lot changes the world at tick {ticks}");
}

const TICKS: u32 = 93;

#[test]
fn a_panel_preview_never_changes_the_world() {
    let Some(root) = env_dir("SIMS_INSTALL") else {
        return;
    };
    let target = mutating_point(&root, TICKS);
    let mut game = goth_at(&root, TICKS);
    let world = game.lot().world().clone();
    let sim = world.selected().expect("Mortimer selected");
    let neighbor = world.objects[&sim]
        .person
        .as_ref()
        .and_then(|p| p.data.get(31).copied())
        .expect("Mortimer's neighbor id");
    let before = game.lot().world().hash_hex();

    game.preview_special_panel(
        SpecialPanelRequest::CallNeighbor {
            caller_neighbor: neighbor,
        },
        &world,
    );
    game.render();
    assert_eq!(game.lot().world().hash_hex(), before, "opening a preview");
    // Pointing at the lot behind the modal lists nothing, ending on the
    // target so the pointer is left over it.
    for point in lot_points(&game).into_iter().chain([target]) {
        game.hover(point);
        game.render();
        assert_eq!(game.listed(), None, "nothing is listed behind a modal");
    }
    assert_eq!(
        game.lot().world().hash_hex(),
        before,
        "hovering behind a preview"
    );
    // Dismissing leaves no stale pointer for the next frame to list.
    game.dialog_confirm_key(DialogKey::Escape);
    game.render();
    game.render();
    assert!(!game.has_dialog(), "Escape dismisses the preview");
    assert_eq!(
        game.listed(),
        None,
        "nothing is listed until the pointer moves"
    );
    assert_eq!(
        game.lot().world().hash_hex(),
        before,
        "dismissing a preview"
    );

    // Fresh pointer input over the target does list, and changes the world.
    game.hover(target);
    assert!(
        game.listed().is_some(),
        "with no modal, pointing lists a pie menu"
    );
    assert_ne!(
        game.lot().world().hash_hex(),
        before,
        "the target's listing changes the world"
    );
}

#[test]
fn the_community_shop_blocks_listing_behind_it() {
    let Some(root) = env_dir("SIMS_INSTALL") else {
        return;
    };
    let target = mutating_point(&root, TICKS);
    let mut game = goth_at(&root, TICKS);
    let before = game.lot().world().hash_hex();
    assert!(
        game.open_shop(sims_ui::shop::ShopKind::PetAdoption),
        "the shop opens for a live household"
    );
    game.render();
    for point in lot_points(&game).into_iter().chain([target]) {
        game.hover(point);
        game.render();
        assert_eq!(game.listed(), None, "nothing is listed behind the shop");
    }
    assert_eq!(
        game.lot().world().hash_hex(),
        before,
        "hovering behind the shop"
    );
    // Escape closes the shop with the pointer still over the target; the
    // redraws after it must not list (and run checks under) that pointer.
    let _ = game.dialog_confirm_key(DialogKey::Escape);
    assert!(!game.shop_open(), "Escape closes the shop");
    game.render();
    game.render();
    assert_eq!(game.listed(), None, "closing the shop lists nothing");
    assert_eq!(
        game.lot().world().hash_hex(),
        before,
        "closing the shop runs no lot check"
    );
    game.hover(target);
    game.render();
    assert!(game.listed().is_some(), "fresh pointer input lists again");
    assert_ne!(
        game.lot().world().hash_hex(),
        before,
        "the target's checks run once the shop is gone"
    );
}

#[test]
fn enter_behind_a_panel_preview_leaves_the_vm_prompt_pending() {
    let Some(root) = env_dir("SIMS_INSTALL") else {
        return;
    };
    // No scripted answers: the Goths' opening dialog waits for the player.
    let mut game = Game::open(&Options {
        house: goth_house(&root),
        install: root.to_path_buf(),
        answers: Vec::new(),
        play: false,
        frames: Frames::default(),
    })
    .expect("open Goth house");
    game.resize(SIZE);
    // Tick until the opening dialog stops the lot to wait for the player.
    game.run(50);
    game.render();
    assert!(game.asking().is_some(), "the opening dialog waits");
    let world = game.lot().world().clone();
    let sim = world.selected().expect("Mortimer selected");

    game.preview_special_panel(SpecialPanelRequest::CharmTransform { person: sim }, &world);
    game.render();
    game.dialog_submit();
    game.render();
    // Enter picks in the preview in front, which answers nothing and closes
    // it; the VM prompt behind stays pending.
    assert!(
        game.asking().is_some(),
        "Enter goes to the preview in front, not the VM prompt behind it"
    );
    assert!(
        game.active_special_panel_request().is_none(),
        "a pick closes the preview"
    );

    // Escape on a phone book preview closes only the preview.
    let neighbor = world.objects[&sim]
        .person
        .as_ref()
        .and_then(|p| p.data.get(31).copied())
        .expect("Mortimer's neighbor id");
    game.preview_special_panel(
        SpecialPanelRequest::CallNeighbor {
            caller_neighbor: neighbor,
        },
        &world,
    );
    game.render();
    game.dialog_confirm_key(DialogKey::Escape);
    game.render();
    assert!(game.asking().is_some(), "Escape closes only the preview");
    assert!(game.active_special_panel_request().is_none());

    // With no preview up, Enter presses the prompt's button, which answers
    // it when its 200 ms press timer fires (`0x5248a8`).
    game.dialog_submit();
    game.render();
    assert!(game.asking().is_some(), "the press is still showing");
    game.advance(200_000);
    game.render();
    assert!(
        game.asking().is_none(),
        "with no preview, Enter answers the prompt"
    );
}
