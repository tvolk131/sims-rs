use crate::common::install_dir as install;
use crate::common::intersects;
use sims_content::Install;
use sims_content::ui_graphics::UiGraphics;
use sims_formats::bitmap::Image;
use sims_ui::art::Art;
use sims_ui::frame::{Frame, Rect};
use sims_ui::shop::{
    CHOICE_VIEW, ChoiceDialog, ChoiceMetrics, CurrencyKind, ShopCommand, ShopItem, ShopKind,
    ShopPickerDialog, ShopSnapshot, ShopStrings, TITLE_FONT, Wallet, WardrobeCategory, load_art,
};

fn center(r: Rect) -> (i32, i32) {
    (r.x + r.width / 2, r.y + r.height / 2)
}

fn sample_icon(rgb: [u8; 3]) -> Image {
    let mut rgba = Vec::with_capacity(16 * 12 * 4);
    for _ in 0..(16 * 12) {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    Image {
        width: 16,
        height: 12,
        rgba,
    }
}

fn sample_boutique_snapshot() -> ShopSnapshot {
    ShopSnapshot {
        kind: ShopKind::DowntownBoutique(WardrobeCategory::Formal),
        title_override: None,
        buy_label_override: None,
        shopper_name: Some("Bella".into()),
        wallet: Wallet {
            simoleons: 350,
            magic_coins: 40,
        },
        items: vec![
            ShopItem {
                id: "formal_01".into(),
                name: "Evening Gown".into(),
                description: "Classic formal outfit for Downtown dinners.".into(),
                price: 250,
                currency: CurrencyKind::Simoleons,
                icon: Some(sample_icon([200, 40, 60])),
                supports_try_on: true,
                owned: false,
                available: true,
            },
            ShopItem {
                id: "formal_02".into(),
                name: "Designer Tuxedo".into(),
                description: "High-fashion formal wear beyond current budget.".into(),
                price: 500,
                currency: CurrencyKind::Simoleons,
                icon: Some(sample_icon([40, 60, 180])),
                supports_try_on: true,
                owned: false,
                available: true,
            },
            ShopItem {
                id: "formal_03".into(),
                name: "Owned Jacket".into(),
                description: "Already in household wardrobe.".into(),
                price: 120,
                currency: CurrencyKind::Simoleons,
                icon: None,
                supports_try_on: true,
                owned: true,
                available: true,
            },
        ],
        tried_on_item_id: None,
        preview_image: None,
        preview_label: None,
        hide_wallet_and_prices: false,
        choice: None,
        body_shapes: Vec::new(),
    }
}

#[test]
fn boutique_try_on_buy_affordability_and_cancel_flow() {
    let snap = sample_boutique_snapshot();
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let size = [800, 600];

    // First item is affordable and supports Try On.
    assert!(dialog.can_try_on_selected(&snap));
    assert!(dialog.can_buy_selected(&snap));
    assert_eq!(dialog.selected_status_hint(&snap), None);

    let layout = dialog.layout(size, &snap);
    let (tx, ty) = center(layout.try_on_btn);
    dialog.pointer_down(size, &snap, tx, ty);
    assert_eq!(
        dialog.pointer_up(size, &snap, tx, ty),
        Some(ShopCommand::TryOn {
            item_id: "formal_01".into()
        })
    );

    let (bx, by) = center(layout.buy_btn);
    dialog.pointer_down(size, &snap, bx, by);
    assert_eq!(
        dialog.pointer_up(size, &snap, bx, by),
        Some(ShopCommand::Buy {
            item_id: "formal_01".into(),
            currency: CurrencyKind::Simoleons,
            price: 250,
        })
    );

    // Second item is unaffordable (§500 > §350): Try On works, Buy is blocked.
    assert!(dialog.select_next(&snap));
    assert!(dialog.can_try_on_selected(&snap));
    assert!(!dialog.can_buy_selected(&snap));
    assert_eq!(
        dialog.selected_status_hint(&snap),
        Some("Insufficient Simoleons")
    );
    dialog.pointer_down(size, &snap, bx, by);
    assert_eq!(dialog.pointer_up(size, &snap, bx, by), None);

    // Third item is already owned: Buy is blocked.
    assert!(dialog.select_next(&snap));
    assert!(!dialog.can_buy_selected(&snap));
    assert_eq!(dialog.selected_status_hint(&snap), Some("Already owned"));

    // Escape closes dialog and emits Cancel.
    assert_eq!(dialog.escape(), Some(ShopCommand::Cancel));
    assert!(!dialog.is_open());
}

#[test]
fn choice_dialog_is_a_view_between_arrows_with_ok_and_cancel() {
    // `cWinClothingChoiceDlg` (`0x5090d0`): no list, a 200×300 3D view with
    // the 300/301 arrows beside it, OK and Cancel below.
    let mut snap = sample_boutique_snapshot();
    snap.choice = Some(ChoiceDialog::Clothing);
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let size = [800, 600];
    let layout = dialog.layout(size, &snap);
    let view = layout.preview_pane.expect("3D view");
    assert_eq!([view.width as u32, view.height as u32], CHOICE_VIEW);
    assert!(layout.visible_cards.is_empty(), "no list");
    let previous = layout.previous_btn.expect("previous arrow");
    let next = layout.next_btn.expect("next arrow");
    assert!(previous.x + previous.width <= view.x);
    assert!(next.x >= view.x + view.width);
    assert!(!intersects(layout.buy_btn, layout.cancel_btn));
    assert!(layout.buy_btn.y >= view.y + view.height);
    // A 300 by 400 window centred on the screen (0x4417c6..0x441908),
    // margins from its own edges (0x509454..0x5095a0): the view centred
    // between the title's height plus 18 and 18 above 33-high buttons,
    // which sit 9 above the bottom with three equal gaps.
    let rect = |r: Rect| [r.x, r.y, r.width, r.height];
    assert_eq!(rect(layout.dialog), [250, 100, 300, 400]);
    assert_eq!(rect(view), [300, 143, 200, 300]);
    assert_eq!(rect(previous), [273, 276, 18, 34]);
    assert_eq!(rect(next), [509, 276, 18, 34]);
    assert_eq!(rect(layout.buy_btn), [283, 458, 100, 33]);
    assert_eq!(rect(layout.cancel_btn), [416, 458, 100, 33]);
    assert_eq!(layout.title_bar.y, 109);

    let try_on = |id: &str| Some(ShopCommand::TryOn { item_id: id.into() });
    // The arrows wrap (`0x40d360`, `0x40d229`): previous on the first
    // outfit shows the last, next on the last shows the first.
    let (px, py) = center(previous);
    dialog.pointer_down(size, &snap, px, py);
    assert_eq!(dialog.pointer_up(size, &snap, px, py), try_on("formal_03"));
    let (nx, ny) = center(next);
    dialog.pointer_down(size, &snap, nx, ny);
    assert_eq!(dialog.pointer_up(size, &snap, nx, ny), try_on("formal_01"));
    dialog.pointer_down(size, &snap, nx, ny);
    assert_eq!(dialog.pointer_up(size, &snap, nx, ny), try_on("formal_02"));
    assert_eq!(dialog.choose(&snap, false), try_on("formal_01"));
    // An item that cannot be tried on is still shown (as its fallback).
    let mut plain = snap.clone();
    plain.items[1].supports_try_on = false;
    assert_eq!(dialog.choose(&plain, true), try_on("formal_02"));
    assert_eq!(dialog.choose(&plain, false), try_on("formal_01"));
    // One choice: the arrows have nowhere to go.
    let mut single = snap.clone();
    single.items.truncate(1);
    assert_eq!(dialog.choose(&single, true), None);
    // The wardrobe's arrows pass over outfits of another body shape
    // (`0x40d6fa..0x40d714`), keeping each outfit's own place in the list.
    let mut shaped = snap.clone();
    shaped.body_shapes = vec!["fit".into(), "fat".into(), "fit".into()];
    let mut arrows = dialog.clone();
    arrows.select_item("formal_01");
    assert_eq!(arrows.choose(&shaped, true), try_on("formal_03"));
    assert_eq!(arrows.choose(&shaped, true), try_on("formal_01"));
    assert_eq!(arrows.choose(&shaped, false), try_on("formal_03"));
    // The only `fat` outfit: an arrow comes back to it and nothing moves.
    arrows.select_item("formal_02");
    assert_eq!(arrows.choose(&shaped, true), None);
    assert_eq!(arrows.choose(&shaped, false), None);

    // Cancel closes without buying.
    let mut cancelled = dialog.clone();
    let (cx, cy) = center(layout.cancel_btn);
    cancelled.pointer_down(size, &snap, cx, cy);
    assert_eq!(
        cancelled.pointer_up(size, &snap, cx, cy),
        Some(ShopCommand::Cancel)
    );
    assert!(!cancelled.is_open());

    // OK buys the outfit on show.
    let (bx, by) = center(layout.buy_btn);
    dialog.pointer_down(size, &snap, bx, by);
    assert_eq!(
        dialog.pointer_up(size, &snap, bx, by),
        Some(ShopCommand::Buy {
            item_id: "formal_01".into(),
            currency: CurrencyKind::Simoleons,
            price: 250,
        })
    );
}

#[test]
fn buy_cancels_if_item_removed_or_repriced_between_press_and_release() {
    let snap = sample_boutique_snapshot();
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let size = [800, 600];

    // Press Buy on formal_01 at §250.
    let layout = dialog.layout(size, &snap);
    let (bx, by) = center(layout.buy_btn);
    assert!(dialog.pointer_down(size, &snap, bx, by));

    // Reprice formal_01 to §300 before release -> must NOT silently accept the new price.
    let mut repriced = snap.clone();
    repriced.items[0].price = 300;
    assert_eq!(dialog.pointer_up(size, &repriced, bx, by), None);

    // Press Buy again, then remove formal_01 before release -> must NOT buy a replacement item.
    assert!(dialog.pointer_down(size, &snap, bx, by));
    let mut removed = snap.clone();
    removed.items.remove(0);
    removed.items[0].price = 100; // even if the replacement is affordable
    assert_eq!(dialog.pointer_up(size, &removed, bx, by), None);
}

#[test]
fn keyboard_selection_scrolls_card_into_view_at_compact_viewport() {
    let snap = sample_boutique_snapshot();
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let size = [320, 240];

    for expected_idx in 0..snap.items.len() {
        let layout = dialog.layout(size, &snap);
        assert!(
            layout
                .visible_cards
                .iter()
                .any(|&(idx, _)| idx == expected_idx),
            "selected card {expected_idx} must be visible in {:?}",
            layout.visible_cards
        );
        if expected_idx + 1 < snap.items.len() {
            assert!(dialog.select_next(&snap));
        }
    }
}

#[test]
fn magic_vendor_magicoins_and_negative_price_guard() {
    let snap = ShopSnapshot {
        kind: ShopKind::MagicVendor,
        title_override: None,
        buy_label_override: None,
        shopper_name: Some("Mortimer".into()),
        wallet: Wallet {
            simoleons: 1_000,
            magic_coins: 20,
        },
        items: vec![
            ShopItem {
                id: "dragon_scales".into(),
                name: "Dragon Scales".into(),
                description: "Spell ingredient sold for MagiCoins.".into(),
                price: 25,
                currency: CurrencyKind::MagiCoins,
                icon: Some(sample_icon([160, 80, 220])),
                supports_try_on: false,
                owned: false,
                available: true,
            },
            ShopItem {
                id: "toadstool".into(),
                name: "Toadstools".into(),
                description: "Affordable MagiCoin ingredient.".into(),
                price: 15,
                currency: CurrencyKind::MagiCoins,
                icon: None,
                supports_try_on: false,
                owned: false,
                available: true,
            },
            ShopItem {
                id: "corrupt_price".into(),
                name: "Glitched Charm".into(),
                description: "Invalid negative price must be rejected.".into(),
                price: -5,
                currency: CurrencyKind::MagiCoins,
                icon: None,
                supports_try_on: false,
                owned: false,
                available: true,
            },
        ],
        tried_on_item_id: None,
        preview_image: None,
        preview_label: None,
        hide_wallet_and_prices: false,
        choice: None,
        body_shapes: Vec::new(),
    };

    let mut dialog = ShopPickerDialog::new();
    dialog.open();

    // 25 MC > 20 MC (even though Simoleons = 1000).
    assert!(!dialog.can_try_on_selected(&snap));
    assert!(!dialog.can_buy_selected(&snap));
    assert_eq!(
        dialog.selected_status_hint(&snap),
        Some("Insufficient MagiCoins")
    );

    // 15 MC <= 20 MC: affordable.
    assert!(dialog.select_next(&snap));
    assert!(dialog.can_buy_selected(&snap));
    assert_eq!(
        dialog.submit(&snap),
        Some(ShopCommand::Buy {
            item_id: "toadstool".into(),
            currency: CurrencyKind::MagiCoins,
            price: 15,
        })
    );

    // Negative price is never buyable.
    assert!(dialog.select_next(&snap));
    assert!(!dialog.can_buy_selected(&snap));
    assert_eq!(dialog.selected_status_hint(&snap), Some("Invalid price"));
    assert_eq!(CurrencyKind::Simoleons.format_price(120), "\u{00a7}120");
    assert_eq!(CurrencyKind::MagiCoins.format_price(25), "25 MC");
}

#[test]
fn responsive_layout_and_scrolling_cover_all_shop_kinds() {
    let mut snap = sample_boutique_snapshot();
    for i in 4..12 {
        snap.items.push(ShopItem {
            id: format!("item_{i}"),
            name: format!("Catalog Item {i}"),
            description: "Scrollable item card description.".into(),
            price: 50 * i,
            currency: CurrencyKind::Simoleons,
            icon: Some(sample_icon([80, 140, 200])),
            supports_try_on: true,
            owned: false,
            available: true,
        });
    }

    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let strings = ShopStrings::default();
    let art = Art::default();

    for kind in [
        ShopKind::DowntownBoutique(WardrobeCategory::Swimwear),
        ShopKind::DowntownBoutique(WardrobeCategory::Pajamas),
        ShopKind::DowntownBoutique(WardrobeCategory::Winterwear),
        ShopKind::VacationKiosk,
        ShopKind::PetAdoption,
        ShopKind::StudioWardrobe,
        ShopKind::MagicVendor,
    ] {
        assert!(!strings.title_for(kind).is_empty());
        assert!(!strings.buy_label_for(kind).is_empty());
    }

    for size in [
        [320, 240],
        [640, 480],
        [800, 600],
        [1280, 720],
        [1920, 1080],
    ] {
        let layout = dialog.layout(size, &snap);
        assert!(layout.scroll_up.is_some());
        assert!(layout.scroll_down.is_some());
        assert!(!intersects(layout.title_bar, layout.wallet_bar));
        assert!(!intersects(layout.wallet_bar, layout.list_area));
        assert!(!intersects(layout.list_area, layout.detail_bar));
        assert!(!intersects(layout.detail_bar, layout.buy_btn));
        assert!(!intersects(layout.try_on_btn, layout.buy_btn));
        assert!(!intersects(layout.buy_btn, layout.cancel_btn));

        let mut frame = Frame::new(size[0], size[1], [0, 0, 0]);
        dialog.draw(&mut frame, &snap, &strings, &art);
        assert!(frame.rgb().iter().any(|&px| px != [0, 0, 0]));
    }

    assert!(dialog.scroll(2, [800, 600], &snap));
    assert_eq!(dialog.scroll_offset(), 2);
}

#[test]
fn try_on_preview_pane_renders_image_rotate_buttons_and_fallback() {
    let mut snap = sample_boutique_snapshot();
    snap.tried_on_item_id = Some("formal_01".into());
    snap.preview_image = Some(sample_icon([220, 180, 140]));
    snap.preview_label = Some("Evening Gown".into());

    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let size = [800, 600];
    let layout = dialog.layout(size, &snap);
    let pane = layout.preview_pane.expect("preview pane laid out");
    let left = layout.rotate_left_btn.expect("rotate left button");
    let right = layout.rotate_right_btn.expect("rotate right button");
    assert!(!intersects(layout.list_area, pane));
    assert!(!intersects(left, right));

    let (lx, ly) = center(left);
    dialog.pointer_down(size, &snap, lx, ly);
    assert_eq!(
        dialog.pointer_up(size, &snap, lx, ly),
        Some(ShopCommand::RotatePreview(-45))
    );

    let (rx, ry) = center(right);
    dialog.pointer_down(size, &snap, rx, ry);
    assert_eq!(
        dialog.pointer_up(size, &snap, rx, ry),
        Some(ShopCommand::RotatePreview(45))
    );

    // Fallback when preview_image is unavailable disables rotate commands cleanly.
    snap.preview_image = None;
    snap.preview_label = Some("Preview unavailable".into());
    dialog.pointer_down(size, &snap, rx, ry);
    assert_eq!(dialog.pointer_up(size, &snap, rx, ry), None);
    let mut frame = Frame::new(size[0], size[1], [0, 0, 0]);
    dialog.draw(&mut frame, &snap, &ShopStrings::default(), &Art::default());
    assert!(frame.rgb().iter().any(|&px| px != [0, 0, 0]));
}

#[test]
fn complete_collection_live_install_loads_uitext_and_renders_shop_picker() {
    let Some(root) = install() else {
        return;
    };
    let install = Install::detect(&root).expect("detect install");
    let ui = UiGraphics::open(&install).expect("open UIGraphics");
    let art = load_art(&ui, 1).expect("load shop art");
    assert!(
        art.missing.is_empty(),
        "missing native 1.91 shop resources: {:?}",
        art.missing
    );

    let strings = ShopStrings::load(&install, 1).expect("load UIText.iff shop strings");
    assert!(!strings.buy_clothing.is_empty());
    assert!(!strings.buy_pet.is_empty());
    assert!(!strings.cancel.is_empty());
    assert!(!strings.title_formalwear.is_empty());
    assert!(!strings.title_swimwear.is_empty());
    assert!(!strings.title_pajamas.is_empty());
    assert!(!strings.title_pet.is_empty());
    // Each choice dialog is titled from its own table: `STR# 220[4]`,
    // `STR# 221[4]` and the Charm's `STR# 273[4]` (`0x536c26`).
    assert_eq!(
        strings.choice_title(ChoiceDialog::Clothing),
        "Please Select Outfit"
    );
    assert_eq!(
        strings.choice_title(ChoiceDialog::Charm),
        "Choose the New You"
    );
    // The English defaults match those entries, so a localized table pins
    // which resource each title comes from.
    let german = ShopStrings::load(&install, 4).expect("load German UIText.iff strings");
    assert_eq!(
        german.choice_title(ChoiceDialog::Charm),
        "Wähle Dein neues Ich"
    );
    assert_eq!(
        german.choice_title(ChoiceDialog::Clothing),
        "Bitte ein Outfit auswählen."
    );

    let snap = sample_boutique_snapshot();
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    dialog.draw(&mut frame, &snap, &strings, &art);

    let non_black = frame.rgb().iter().filter(|&&px| px != [0, 0, 0]).count();
    assert!(
        non_black > 25_000,
        "expected rich 1.91 9-slice shop dialog rendering, got {non_black} non-black pixels"
    );
}

/// A font with every ASCII letter and the space, each `width` by `height`
/// with a 1-pixel bearing: `width + 1` a character, the line `height`.
fn letters_font(width: u8, height: u8) -> sims_ui::font::Font {
    use sims_formats::ffn;
    let glyphs = (b' '..=b'z')
        .map(|code| ffn::Glyph {
            code: u16::from(code),
            width,
            height,
            atlas_x: 0,
            atlas_y: 0,
            first_bearing: 0,
            bearing_x: 1,
            bearing_y: 0,
        })
        .collect();
    sims_ui::font::Font::new(ffn::Font {
        flags: 9,
        glyphs,
        width: u16::from(width),
        height: u16::from(height),
        coverage: vec![15; usize::from(width) * usize::from(height)],
    })
}

/// The art a choice dialog measures with: the title font (9 by 14), the
/// buttons' 12-point font (5 by 10) and a `WinBtn` strip of four
/// `cell`-wide cells.
fn choice_art(cell: u32) -> Art {
    let mut art = Art::default();
    art.insert_font(TITLE_FONT, letters_font(9, 14));
    art.insert_font(12, letters_font(5, 10));
    art.insert_font(10, letters_font(3, 6));
    art.insert(
        sims_ui::dialog::BUTTON,
        Image {
            width: 4 * cell,
            height: 33,
            rgba: [40, 60, 150, 255].repeat(4 * cell as usize * 33),
        },
    );
    art
}

fn rect(r: Rect) -> [i32; 4] {
    [r.x, r.y, r.width, r.height]
}

#[test]
fn the_pet_choice_dialog_is_300_square_with_its_view_between_the_arrows() {
    // The pet dialog's window is 300 by 300 (0x441c0f..0x441d29): arrows 9
    // in from each side, the view filling the room between them from the
    // title's line plus 18 to 36 above the buttons (0x521e41..0x521f7d).
    let mut snap = sample_boutique_snapshot();
    snap.choice = Some(ChoiceDialog::Pet);
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let layout = dialog.layout([800, 600], &snap);
    assert_eq!(rect(layout.dialog), [250, 150, 300, 300]);
    // 20-pixel title line without fonts: top 150 + 20 + 18, bottom
    // 450 - 33 - 36.
    assert_eq!(rect(layout.preview_pane.unwrap()), [277, 188, 246, 193]);
    assert_eq!(rect(layout.previous_btn.unwrap()), [259, 267, 18, 34]);
    assert_eq!(rect(layout.next_btn.unwrap()), [523, 267, 18, 34]);
    assert_eq!(rect(layout.buy_btn), [283, 408, 100, 33]);
    assert_eq!(rect(layout.cancel_btn), [416, 408, 100, 33]);
    assert_eq!(layout.title_bar.y, 159);

    // Measured at its first draw: the title's line moves the view down.
    let art = choice_art(65);
    let strings = ShopStrings {
        title_pet: "Pick".into(),
        ..ShopStrings::default()
    };
    let mut frame = Frame::new(800, 600, [0; 3]);
    dialog.draw(&mut frame, &snap, &strings, &art);
    let layout = dialog.layout([800, 600], &snap);
    // 4 letters of 10 plus 5, a 14-pixel line, centred 9 from the top.
    assert_eq!(rect(layout.title_bar), [250 + (300 - 45) / 2, 159, 45, 14]);
    assert_eq!(rect(layout.preview_pane.unwrap()), [277, 182, 246, 199]);
    assert_eq!(rect(layout.previous_btn.unwrap()), [259, 264, 18, 34]);
    // The title's text (white) starts 2 into its box (0x5ea024..
    // 0x5ea03d); Cancel's label (normal) is in the 12-point font, 10
    // rows, not the 10-point one the list's buttons prefer.
    let rows = |rect: Rect, colour: [u8; 3]| -> Vec<i32> {
        (rect.y..rect.y + rect.height)
            .filter(|&y| (rect.x..rect.x + rect.width).any(|x| frame.pixel(x, y) == Some(colour)))
            .collect()
    };
    let title_rows = rows(layout.dialog, [255, 255, 255]);
    assert_eq!(title_rows.first(), Some(&(159 + 2)));
    assert_eq!(title_rows.len(), 14);
    assert_eq!(rows(layout.cancel_btn, [195, 205, 205]).len(), 10);

    // A rendered picture bigger than the view keeps its bottom on the
    // view's, where native stands the model (20 above it, 0x56cf92..
    // 0x56cfa4): rows of the 200 by 300 picture coloured by their row,
    // cut to the last 193 and centred across the 246-wide view.
    let mut fresh = ShopPickerDialog::new();
    fresh.open();
    let mut rgba = Vec::new();
    for y in 0..300u32 {
        for _ in 0..200 {
            rgba.extend_from_slice(&[(y % 256) as u8, 1, 2, 255]);
        }
    }
    snap.preview_image = Some(Image {
        width: 200,
        height: 300,
        rgba,
    });
    let mut frame = Frame::new(800, 600, [0; 3]);
    fresh.draw(&mut frame, &snap, &ShopStrings::default(), &Art::default());
    let view = fresh.layout([800, 600], &snap).preview_pane.unwrap();
    let left = view.x + 23;
    assert_eq!(frame.pixel(left, view.y), Some([107, 1, 2]));
    assert_eq!(
        frame.pixel(left + 199, view.y + 192),
        Some([(299 % 256) as u8, 1, 2])
    );
    // Nothing of the picture outside the view: the dialog's fill.
    let fill = frame.pixel(view.x, view.y + 5);
    assert_ne!(fill, Some([112, 1, 2]));
    for (x, y) in [
        (left, view.y - 1),
        (left, view.y + 193),
        (left - 1, view.y + 5),
        (left + 200, view.y + 5),
    ] {
        assert_eq!(frame.pixel(x, y), fill, "({x}, {y})");
    }
}

#[test]
fn a_choice_dialog_measures_its_title_and_buttons_and_widens_to_fit() {
    let art = choice_art(65);
    let mut strings = ShopStrings {
        title_wardrobe: "Wardrobe".into(),
        ok: "OK".into(),
        cancel: "Cancel".into(),
        ..ShopStrings::default()
    };
    // The title in the 16-point font, plus 5 on its width only (0x50923e).
    let title = art.font(TITLE_FONT).unwrap();
    let metrics = ChoiceMetrics::measure(ChoiceDialog::Clothing, &strings, &art);
    assert_eq!(
        metrics.title,
        [title.width("Wardrobe") + 5, title.line_height]
    );
    assert_eq!(metrics.title, [8 * 10 + 5, 14]);
    // A short label leaves a button at its least, 100 (0x5e7e13).
    assert_eq!([metrics.ok_width, metrics.cancel_width], [100, 100]);
    // A long one: its box width in the 12-point font plus 2 * ((65 - 1) /
    // 2 - 10) = 44 (0x5f745c).
    let buttons = art.font(12).unwrap();
    strings.cancel_charm = "Keep things as they are".into();
    let charm = ChoiceMetrics::measure(ChoiceDialog::Charm, &strings, &art);
    let label = buttons.box_width(&strings.cancel_charm);
    assert!(label > 100 - 44);
    assert_eq!(charm.cancel_width, label + 44);
    assert_eq!(charm.ok_width, 100);
    // Narrower cells, less room: 2 * ((41 - 1) / 2 - 10) = 20.
    let narrow = ChoiceMetrics::measure(ChoiceDialog::Charm, &strings, &choice_art(41));
    assert_eq!(narrow.cancel_width, label + 20);
    // Each dialog takes its own table's Cancel (entry 3).
    strings.cancel_pet = "No pet".into();
    assert_eq!(strings.choice_cancel(ChoiceDialog::Pet), "No pet");
    assert_eq!(strings.choice_cancel(ChoiceDialog::Clothing), "Cancel");
    // Without fonts: no title width, a 20 line, 100-wide buttons.
    assert_eq!(
        ChoiceMetrics::measure(ChoiceDialog::Clothing, &strings, &Art::default()),
        ChoiceMetrics::default()
    );
    assert_eq!(
        ChoiceMetrics::default(),
        ChoiceMetrics {
            title: [0, 20],
            ok_width: 100,
            cancel_width: 100,
        }
    );

    // The charm's buttons still fit 300 with 15 between: it stays 300.
    let cancel = charm.cancel_width;
    assert!(100 + cancel + 15 <= 300);
    let mut snap = sample_boutique_snapshot();
    snap.choice = Some(ChoiceDialog::Charm);
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let mut frame = Frame::new(800, 600, [0; 3]);
    dialog.draw(&mut frame, &snap, &strings, &art);
    assert_eq!(dialog.choice_metrics(ChoiceDialog::Charm), charm);
    let layout = dialog.layout([800, 600], &snap);
    assert_eq!(rect(layout.dialog), [250, 100, 300, 400]);
    // Three equal gaps: OK one in, Cancel one after OK.
    let gap = (300 - 100 - cancel) / 3;
    assert_eq!(rect(layout.buy_btn), [250 + gap, 458, 100, 33]);
    assert_eq!(rect(layout.cancel_btn), [350 + 2 * gap, 458, cancel, 33]);
    // The view and arrows as ever, under a 14-pixel title line: the area
    // from 100 + 14 + 18 to 500 - 33 - 18.
    assert_eq!(rect(layout.preview_pane.unwrap()), [300, 140, 200, 300]);
    assert_eq!(rect(layout.previous_btn.unwrap()), [273, 273, 18, 34]);
    assert_eq!(rect(layout.next_btn.unwrap()), [509, 273, 18, 34]);

    // A title wider than the window (0x509320..0x5093dc): the window is
    // the title's box plus 10, centred again; the view stays centred in
    // it, its arrows 9 outside it, and the buttons split the new width.
    strings.title_charm = "Atitlethatistoolongforthewindow".into();
    let wide = ChoiceMetrics::measure(ChoiceDialog::Charm, &strings, &art);
    assert_eq!(wide.title[0], 31 * 10 + 5);
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    dialog.draw(&mut frame, &snap, &strings, &art);
    let layout = dialog.layout([800, 600], &snap);
    let width = 315 + 10;
    assert_eq!(rect(layout.dialog), [(800 - width) / 2, 100, width, 400]);
    let x = layout.dialog.x;
    assert_eq!(rect(layout.title_bar), [x + 5, 109, 315, 14]);
    let side = (width - 18 - 200) / 2;
    assert_eq!(
        rect(layout.preview_pane.unwrap()),
        [x + 9 + side, 140, 200, 300]
    );
    assert_eq!(layout.previous_btn.unwrap().x, x + 9 + side - 27);
    assert_eq!(layout.next_btn.unwrap().x, x + width - 9 - side + 9);
    let gap = (width - 100 - cancel) / 3;
    assert_eq!(layout.buy_btn.x, x + gap);
    assert_eq!(layout.cancel_btn.x, x + 100 + 2 * gap);

    // Buttons wider than the window: their widths and 15, plus 10.
    strings.title_charm = "Short".into();
    strings.ok = "Accept this one and close the dialog".into();
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    dialog.draw(&mut frame, &snap, &strings, &art);
    let ok = buttons.box_width(&strings.ok) + 44;
    let layout = dialog.layout([800, 600], &snap);
    assert_eq!(layout.dialog.width, ok + cancel + 15 + 10);
    assert_eq!(layout.buy_btn.width, ok);

    // A press before the first draw holds the geometry it was pressed in
    // until its release, drawn and hit alike: Cancel unmeasured
    // (416..516) stays under the pointer while the draw measures the
    // dialog, and only after the release does the widened OK take its
    // place.
    let mut early = ShopPickerDialog::new();
    early.open();
    assert!(early.pointer_down([800, 600], &snap, 420, 470));
    early.draw(&mut frame, &snap, &strings, &art);
    assert_eq!(early.choice_metrics(ChoiceDialog::Charm).ok_width, ok);
    let held = early.layout([800, 600], &snap);
    assert_eq!(rect(held.cancel_btn), [416, 458, 100, 33]);
    assert_eq!(
        early.pointer_up([800, 600], &snap, 420, 470),
        Some(ShopCommand::Cancel)
    );
    assert!(!early.is_open(), "Cancel closes it");
    // Let go elsewhere instead, and the measured layout takes over.
    let mut early = ShopPickerDialog::new();
    early.open();
    assert!(early.pointer_down([800, 600], &snap, 420, 470));
    early.draw(&mut frame, &snap, &strings, &art);
    assert_eq!(early.pointer_up([800, 600], &snap, 10, 10), None);
    let measured = early.layout([800, 600], &snap);
    assert_eq!(measured.buy_btn.width, ok);
    assert!(measured.buy_btn.contains(420, 470));

    // Without the 12-point font, a button is measured in the 10-point
    // one its label is then painted in.
    let mut small = Art::default();
    small.insert_font(10, letters_font(3, 6));
    let fallback = ChoiceMetrics::measure(ChoiceDialog::Charm, &strings, &small);
    let ten = small.font(10).unwrap();
    assert_eq!(fallback.ok_width, ten.box_width(&strings.ok) + 44);

    // Another choice than the one measured, or a reopened dialog, takes
    // the defaults until it is drawn again.
    assert_eq!(
        dialog.choice_metrics(ChoiceDialog::Pet),
        ChoiceMetrics::default()
    );
    dialog.open();
    assert_eq!(
        dialog.choice_metrics(ChoiceDialog::Charm),
        ChoiceMetrics::default()
    );
    assert_eq!(
        rect(dialog.layout([800, 600], &snap).dialog),
        [250, 100, 300, 400]
    );
}

#[test]
fn the_pet_dialog_can_be_measured_when_it_opens() {
    // Native measures the pet dialog's title and buttons and lays the
    // window and its view out when it makes it (0x521a30..0x521a60,
    // 0x521abc..0x521d0c, 0x521e41..0x521f7d): measured at open, the
    // layout and the view's size are the measured ones before any draw.
    let art = choice_art(65);
    let strings = ShopStrings {
        title_pet: "Pick".into(),
        ..ShopStrings::default()
    };
    let mut snap = sample_boutique_snapshot();
    snap.choice = Some(ChoiceDialog::Pet);
    // Unmeasured: a 20-pixel line, 246 by 193.
    assert_eq!(
        ShopPickerDialog::choice_view_size(ChoiceDialog::Pet, ChoiceMetrics::default()),
        [246, 193]
    );
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let metrics = dialog.measure_choice(ChoiceDialog::Pet, &strings, &art);
    assert_eq!(
        metrics,
        ChoiceMetrics::measure(ChoiceDialog::Pet, &strings, &art)
    );
    // "Pick": 4 letters of 10 plus 5, the 16-point line 14 high; the
    // buttons at their least.
    assert_eq!(
        metrics,
        ChoiceMetrics {
            title: [45, 14],
            ok_width: 100,
            cancel_width: 100,
        }
    );
    assert_eq!(dialog.choice_metrics(ChoiceDialog::Pet), metrics);
    let layout = dialog.layout([800, 600], &snap);
    assert_eq!(rect(layout.dialog), [250, 150, 300, 300]);
    assert_eq!(rect(layout.title_bar), [250 + (300 - 45) / 2, 159, 45, 14]);
    // The area from 150 + 14 + 18 to 450 - 33 - 36, between the arrows.
    assert_eq!(rect(layout.preview_pane.unwrap()), [277, 182, 246, 199]);
    assert_eq!(
        ShopPickerDialog::choice_view_size(ChoiceDialog::Pet, metrics),
        [246, 199]
    );
    // The first draw keeps the measures it was opened with.
    let mut frame = Frame::new(800, 600, [0; 3]);
    dialog.draw(&mut frame, &snap, &strings, &Art::default());
    assert_eq!(dialog.choice_metrics(ChoiceDialog::Pet), metrics);
    assert_eq!(dialog.layout([800, 600], &snap), layout);

    // A title wider than the window widens it to the title's box plus 10
    // (0x521b2a..0x521be6), and the view with it.
    let wide = ShopStrings {
        title_pet: "Atitlethatistoolongforthewindow".into(),
        ..ShopStrings::default()
    };
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let metrics = dialog.measure_choice(ChoiceDialog::Pet, &wide, &art);
    assert_eq!(metrics.title, [315, 14]);
    let layout = dialog.layout([800, 600], &snap);
    assert_eq!(rect(layout.dialog), [(800 - 325) / 2, 150, 325, 300]);
    assert_eq!(
        rect(layout.preview_pane.unwrap()),
        [layout.dialog.x + 27, 182, 325 - 54, 199]
    );
    assert_eq!(
        ShopPickerDialog::choice_view_size(ChoiceDialog::Pet, metrics),
        [271, 199]
    );
    // The clothing and charm views are 200 by 300 whatever the measures
    // (0x509779).
    for choice in [ChoiceDialog::Clothing, ChoiceDialog::Charm] {
        assert_eq!(
            ShopPickerDialog::choice_view_size(choice, metrics),
            sims_ui::shop::CHOICE_VIEW
        );
    }
    // The window widened to the wider of the title and the buttons and
    // 15, plus 10, less 2 by (9 + 18); 213 less the title's line.
    // Measures of any size give a size without overflowing.
    for title in [[0, 20], [45, 14], [315, 14], [400, 60], [0, 250]] {
        for ok_width in [100, 180, 260] {
            let metrics = ChoiceMetrics {
                title,
                ok_width,
                cancel_width: 100,
            };
            let view = ShopPickerDialog::choice_view_size(ChoiceDialog::Pet, metrics);
            let width = title[0].max(ok_width + 100 + 15);
            let width = if width > 300 { width + 10 } else { 300 };
            assert_eq!(
                view,
                [
                    u32::try_from(width - 54).unwrap(),
                    u32::try_from((213 - title[1]).max(0)).unwrap()
                ],
                "{title:?} {ok_width}"
            );
        }
    }
    for metrics in [
        ChoiceMetrics {
            title: [i32::MAX, i32::MAX],
            ok_width: i32::MAX,
            cancel_width: i32::MAX,
        },
        ChoiceMetrics {
            title: [i32::MIN, i32::MIN],
            ok_width: i32::MIN,
            cancel_width: i32::MIN,
        },
    ] {
        for choice in [
            ChoiceDialog::Pet,
            ChoiceDialog::Clothing,
            ChoiceDialog::Charm,
        ] {
            let _ = ShopPickerDialog::choice_view_size(choice, metrics);
        }
        assert_eq!(
            ShopPickerDialog::choice_view_size(ChoiceDialog::Clothing, metrics),
            sims_ui::shop::CHOICE_VIEW
        );
    }
    assert_eq!(
        ShopPickerDialog::choice_view_size(
            ChoiceDialog::Pet,
            ChoiceMetrics {
                title: [i32::MAX, i32::MAX],
                ok_width: 100,
                cancel_width: 100,
            }
        ),
        [u32::try_from(i32::MAX - 54).unwrap(), 0]
    );
    // Measuring another choice replaces the measures; reopening clears
    // them.
    dialog.measure_choice(ChoiceDialog::Charm, &wide, &art);
    assert_eq!(
        dialog.choice_metrics(ChoiceDialog::Pet),
        ChoiceMetrics::default()
    );
    dialog.open();
    assert_eq!(
        dialog.choice_metrics(ChoiceDialog::Charm),
        ChoiceMetrics::default()
    );
}

fn long_boutique_snapshot() -> ShopSnapshot {
    let mut snap = sample_boutique_snapshot();
    for i in 4..12 {
        snap.items.push(ShopItem {
            id: format!("item_{i}"),
            name: format!("Catalog Item {i}"),
            description: "Scrollable item card description.".into(),
            price: 50 * i,
            currency: CurrencyKind::Simoleons,
            icon: Some(sample_icon([80, 140, 200])),
            supports_try_on: true,
            owned: false,
            available: true,
        });
    }
    snap
}

fn shop_pixels(dialog: &ShopPickerDialog, snap: &ShopSnapshot, size: [u32; 2]) -> Vec<[u8; 3]> {
    let mut frame = Frame::new(size[0], size[1], [0, 0, 0]);
    dialog.draw(&mut frame, snap, &ShopStrings::default(), &Art::default());
    frame.rgb().to_vec()
}

#[test]
fn a_scroll_under_a_still_pointer_lights_the_card_now_under_it() {
    let snap = long_boutique_snapshot();
    let size = [800, 600];
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let layout = dialog.layout(size, &snap);
    let (x, y) = center(layout.visible_cards[1].1);
    dialog.pointer_move(size, &snap, x, y);

    assert!(dialog.scroll(1, size, &snap));
    let mut fresh = ShopPickerDialog::new();
    fresh.open();
    assert!(fresh.scroll(1, size, &snap));
    fresh.pointer_move(size, &snap, x, y);
    assert!(
        shop_pixels(&dialog, &snap, size) == shop_pixels(&fresh, &snap, size),
        "the hover follows the card now under the pointer, not the card it was on"
    );
    // A move to the same point after the scroll changes nothing.
    assert!(!dialog.pointer_move_changed(size, &snap, x, y));

    // Leaving the window clears it, and a later scroll lights nothing.
    assert!(dialog.clear_hover());
    assert!(dialog.scroll(1, size, &snap));
    let mut away = ShopPickerDialog::new();
    away.open();
    assert!(away.scroll(2, size, &snap));
    assert!(shop_pixels(&dialog, &snap, size) == shop_pixels(&away, &snap, size));
}

#[test]
fn a_selection_the_list_follows_lights_the_card_now_under_the_pointer() {
    let snap = long_boutique_snapshot();
    let size = [800, 600];
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let layout = dialog.layout(size, &snap);
    assert!(layout.visible_cards.len() >= 2);
    let (x, y) = center(layout.visible_cards[0].1);
    dialog.pointer_move(size, &snap, x, y);

    // Down to the last item: the list follows it, so the top card (under
    // the pointer) is another item, and not the selected one.
    let steps = snap.items.len() - 1;
    for _ in 0..steps {
        assert!(dialog.select_next(&snap));
    }
    let top = dialog.layout(size, &snap).visible_cards[0].0;
    assert!(top != 0 && top != steps, "the selection scrolled the list");

    let mut fresh = ShopPickerDialog::new();
    fresh.open();
    for _ in 0..steps {
        assert!(fresh.select_next(&snap));
    }
    fresh.pointer_move(size, &snap, x, y);
    assert!(shop_pixels(&dialog, &snap, size) == shop_pixels(&fresh, &snap, size));
    // The card the draw lights is the one under the pointer, so a move to
    // the same point changes nothing.
    assert!(!dialog.pointer_move_changed(size, &snap, x, y));
}

#[test]
fn a_wheel_after_a_followed_selection_moves_the_list_from_where_it_shows() {
    let snap = long_boutique_snapshot();
    let size = [800, 600];
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let (x, y) = center(dialog.layout(size, &snap).visible_cards[0].1);
    dialog.pointer_move(size, &snap, x, y);
    // Wheeled to the bottom, then a selection near the top pulls the list
    // back up to it.
    assert!(dialog.scroll(100, size, &snap));
    let bottom = dialog.layout(size, &snap).visible_cards[0].0;
    assert!(dialog.select_next(&snap));
    let top = dialog.layout(size, &snap).visible_cards[0].0;
    assert!(top < bottom);

    // A wheel back down to the bottom moves the list on show.
    assert!(dialog.scroll((bottom - top) as i32, size, &snap));
    assert_eq!(dialog.layout(size, &snap).visible_cards[0].0, bottom);
    let mut fresh = ShopPickerDialog::new();
    fresh.open();
    assert!(fresh.select_next(&snap));
    assert!(fresh.scroll(100, size, &snap));
    fresh.pointer_move(size, &snap, x, y);
    assert!(shop_pixels(&dialog, &snap, size) == shop_pixels(&fresh, &snap, size));
    assert!(!dialog.pointer_move_changed(size, &snap, x, y));
}

#[test]
fn a_move_onto_a_button_the_preview_slid_under_the_pointer_redraws() {
    let snap = sample_boutique_snapshot();
    let size = [800, 600];
    let mut dialog = ShopPickerDialog::new();
    dialog.open();
    let plain = dialog.layout(size, &snap);
    // Near the right edge of Try On.
    let try_on = plain.try_on_btn;
    let (x, y) = (try_on.x + try_on.width - 4, try_on.y + try_on.height / 2);
    dialog.pointer_move(size, &snap, x, y);
    let lit = plain.hit(x, y);
    assert!(lit.is_some());

    // Trying the item on opens the preview, which widens the dialog: another
    // button is now under the still pointer, while Try On stays lit until
    // the pointer moves.
    let mut tried = snap.clone();
    tried.tried_on_item_id = Some(snap.items[0].id.clone());
    let widened = dialog.layout(size, &tried);
    assert!(widened.hit(x + 1, y).is_some());
    assert_ne!(widened.hit(x + 1, y), lit);
    assert!(dialog.pointer_move_changed(size, &tried, x + 1, y));
    assert!(!dialog.pointer_move_changed(size, &tried, x + 2, y));
}
