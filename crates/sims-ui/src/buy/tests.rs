//! Tests for the Buy Mode catalog, layout, labels and sell popup.

use super::catalog::read_ttab_usage;
use super::*;

#[allow(clippy::too_many_arguments)]
fn make_item(
    guid: u32,
    price: i32,
    name: &str,
    description: &str,
    room_sort: u16,
    function_sort: u16,
    function_subsort: u16,
    ratings: [i16; 7],
    skill_flags: u16,
) -> BuyItem {
    BuyItem {
        guid,
        price,
        name: name.into(),
        description: description.into(),
        room_sort,
        function_sort,
        function_subsort,
        downtown_sort: 0,
        vacation_sort: 0,
        community_sort: 0,
        studio_sort: 0,
        magic_sort: 0,
        build_mode_type: 0,
        ratings,
        skill_flags,
        usage_restriction: None,
        group_activity: false,
    }
}

fn sample_catalog() -> BuyCatalog {
    BuyCatalog::from_items(vec![
        make_item(
            0x1111_1111,
            200,
            "Fancy Chair",
            "Comfy.",
            0x20, // Dining Room
            0x01, // Seating
            0x01, // Dining Chairs
            [0, 4, 0, 0, 0, 0, 1],
            0,
        ),
        make_item(
            0x26bf_bb29,
            80,
            "Werkbunnst All Purpose Chair",
            "Minimal.",
            0x20,
            0x01,
            0x01,
            [0, 2, 0, 0, 0, 0, 0],
            0,
        ),
        make_item(
            0x2222_2222,
            450,
            "Comfy Sofa",
            "Soft.",
            0x08, // Living Room
            0x01, // Seating
            0x04, // Sofas
            [0, 6, 0, 0, 3, 0, 2],
            0x04, // + Logic
        ),
    ])
}

#[test]
fn the_sell_prompt_writes_its_refund_as_money() {
    // `0x50ced4`: the locale's currency formatter, as the Buy popup's
    // price and the panels write money.
    let labels = SellLabels {
        dispose: "gone: %".into(),
        sell: "sell % for $.\r\nok".into(),
        cannot_delete: "keep %".into(),
        build_dispose: "build-gone: %".into(),
        build_sell: "build-sell % for $.".into(),
        build_cannot_delete: "build-keep %".into(),
    };
    let info = |refund, can_delete, is_build_object| SellInfo {
        guid: 0,
        name: "Item".into(),
        refund,
        can_delete,
        is_build_object,
    };
    assert_eq!(
        labels.format(&info(6500, true, false)),
        ["sell Item for $6,500.", "ok"]
    );
    assert_eq!(
        labels.format(&info(250, true, false)),
        ["sell Item for $250.", "ok"]
    );
    assert_eq!(
        labels.format(&info(1_234_567, true, false))[0],
        "sell Item for $1,234,567."
    );
    assert_eq!(labels.format(&info(0, true, false)), ["gone: Item"]);
    // `0x50ce27` tests the refund against 0, so a negative value still
    // reads as a sale.
    assert!(labels.format(&info(-5, true, false))[0].starts_with("sell Item for "));
    assert_eq!(labels.format(&info(6500, false, false)), ["keep Item"]);
    // Build Mode items (`OBJD + 0x8a != 0`, `0x50cdf1`) use entries 3..=5.
    assert_eq!(
        labels.format(&info(320, true, true)),
        ["build-sell Item for $320."]
    );
    assert_eq!(labels.format(&info(0, true, true)), ["build-gone: Item"]);
    assert_eq!(labels.format(&info(320, false, true)), ["build-keep Item"]);
    // Empty object name falls back to `<Unknown>` (`0x50ce80`).
    assert_eq!(
        labels.format(&SellInfo {
            guid: 0,
            name: String::new(),
            refund: 0,
            can_delete: false,
            is_build_object: false,
        }),
        ["keep <Unknown>"]
    );
}

#[test]
fn dispose_popup_layout_slide_and_fallback_window_rendering() {
    let labels = SellLabels::default();
    let info = SellInfo {
        guid: 0x1234,
        name: "Chair".into(),
        refund: 120,
        can_delete: true,
        is_build_object: false,
    };
    // Native `0x50a104..0x50a134`: x = 220 (`[0x6f3640] = 0xdc`), y = 500,
    // width = 580, height = 100 at 800×600.
    let prompt = layout_dispose_popup([800, 600], &labels, &info);
    assert_eq!(prompt.rect, Rect::new(DISPOSE_POPUP_X, 500, 580, STRIP));

    // Slide interpolator: clock_us == 0 snaps immediately; live clock slides
    // monotonically from `STRIP` (100) down to 0 over `DISPOSE_SLIDE_DURATION_US`.
    let mut slide = DisposeSlideState::default();
    assert_eq!(slide.offset_y(true, 0, STRIP), 0);
    // Advancing from clock_us == 0 to 1 µs must stay snapped at 0 (no jump out of view).
    assert_eq!(slide.offset_y(true, 1, STRIP), 0);
    assert!(!slide.is_animating(1));
    slide.reset();
    assert_eq!(slide.offset_y(true, 1_000_000, STRIP), STRIP);
    let mid = slide.offset_y(true, 1_000_000 + DISPOSE_SLIDE_DURATION_US / 2, STRIP);
    assert!((45..=55).contains(&mid), "mid slide offset={mid}");
    assert_eq!(
        slide.offset_y(true, 1_000_000 + DISPOSE_SLIDE_DURATION_US, STRIP),
        0
    );
    assert_eq!(slide.offset_y(false, 2_000_000, STRIP), 0);

    // Fallback window rendering without UIGraphics art fills the popup rect
    // and respects slide clipping (`slide_offset_y = 60` leaves y=500..559 untouched).
    let art = Art::default();
    let thumbs = Thumbnails::default();
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    draw_dispose_popup(&mut frame, &art, &thumbs, &prompt, 60);
    assert_eq!(frame.pixel(250, 510), Some([0, 0, 0]));
    assert_eq!(frame.pixel(250, 560), Some([120, 148, 212]));
    assert_eq!(frame.pixel(250, 575), Some([20, 32, 92]));
    // Left cluster x < 220 is untouched.
    assert_eq!(frame.pixel(219, 575), Some([0, 0, 0]));
}

#[test]
fn a_sell_popups_empty_preview_stays_blank_and_only_no_preview_falls_back() {
    // 0x4384c8 takes a zoom that draws nothing, so the preview is blank;
    // the catalog art stands in only where no preview was read.
    let info = SellInfo {
        guid: 0x1234,
        name: "Chair".into(),
        refund: 120,
        can_delete: true,
        is_build_object: false,
    };
    let prompt = layout_dispose_popup([800, 600], &SellLabels::default(), &info);
    let art = Art::default();
    let thumbnail = sims_formats::bitmap::Image {
        width: 20,
        height: 20,
        rgba: [250, 10, 10, 255].repeat(400),
    };
    let mut thumbs = Thumbnails::default();
    thumbs.insert(
        0x1234,
        Some(crate::thumbnail::Item {
            thumbnail: Some(thumbnail),
        }),
    );
    let draw = |thumbs: &Thumbnails| {
        let mut frame = Frame::new(800, 600, [0, 0, 0]);
        draw_dispose_popup(&mut frame, &art, thumbs, &prompt, 0);
        // The preview's centre: (168 - 20) / 2 + 10 across, (100 - 20) / 2
        // + 10 down.
        frame.pixel(prompt.rect.x + 84, prompt.rect.y + 50)
    };
    assert_eq!(draw(&thumbs), Some([250, 10, 10]));
    thumbs.insert_balloon(
        0x1234,
        Some([const { crate::thumbnail::Rendered::Empty }; 3]),
    );
    assert_ne!(draw(&thumbs), Some([250, 10, 10]));
}

#[test]
fn a_sell_popup_draws_the_preview_graphic_and_graphic_0_only_without_it() {
    // 0x50cd37 → 0x4e52e4 draws the definition's preview graphic
    // (0x457569) with 0x4384c8's fit of the 168 by 100 rect: zooms 3, 2,
    // 1, the first leaving 3 pixels each side.
    use crate::thumbnail::Rendered;
    let info = SellInfo {
        guid: 0x1234,
        name: "Item".into(),
        refund: 120,
        can_delete: true,
        is_build_object: false,
    };
    let prompt = layout_dispose_popup([800, 600], &SellLabels::default(), &info);
    let art = Art::default();
    let solid = |w: u32, h: u32, rgb: [u8; 3]| {
        Rendered::Picture(sims_formats::bitmap::Image {
            width: w,
            height: h,
            rgba: [rgb[0], rgb[1], rgb[2], 255].repeat((w * h) as usize),
        })
    };
    let mut thumbs = Thumbnails::default();
    thumbs.insert(
        0x1234,
        Some(crate::thumbnail::Item {
            thumbnail: Some(sims_formats::bitmap::Image {
                width: 20,
                height: 20,
                rgba: [250, 10, 10, 255].repeat(400),
            }),
        }),
    );
    let draw = |thumbs: &Thumbnails, x: i32, y: i32| {
        let mut frame = Frame::new(800, 600, [0, 0, 0]);
        draw_dispose_popup(&mut frame, &art, thumbs, &prompt, 0);
        frame.pixel(prompt.rect.x + x, prompt.rect.y + y)
    };
    let centre = |thumbs: &Thumbnails| draw(thumbs, 84, 50);
    // Graphic 0 alone: its fit, the host having read nothing else.
    thumbs.insert_balloon(
        0x1234,
        Some([
            solid(10, 10, [10, 250, 10]),
            solid(20, 20, [10, 250, 10]),
            solid(30, 30, [10, 250, 10]),
        ]),
    );
    assert_eq!(centre(&thumbs), Some([10, 250, 10]));
    // The preview graphic wins once read. Zoom 3 (170 wide) leaves no
    // margin and zoom 2 (160 by 90) leaves 4 and 5, so zoom 2 is drawn,
    // centred: its left edge at (168 - 160) / 2 = 4.
    thumbs.insert_dialog_preview(
        0x1234,
        Some([
            solid(40, 40, [9, 9, 250]),
            solid(160, 90, [10, 10, 200]),
            solid(170, 90, [10, 10, 150]),
        ]),
    );
    assert_eq!(centre(&thumbs), Some([10, 10, 200]));
    assert_eq!(draw(&thumbs, 4, 5), Some([10, 10, 200]));
    assert_ne!(draw(&thumbs, 3, 50), Some([10, 10, 200]));
    // A preview graphic whose fit takes an empty zoom leaves the preview
    // blank, graphic 0 or not: zoom 3 is empty and fits, so zoom 1's
    // picture is not drawn either, and the slot shows the window behind.
    thumbs.insert_dialog_preview(
        0x1234,
        Some([solid(40, 40, [9, 9, 250]), Rendered::Empty, Rendered::Empty]),
    );
    assert_eq!(centre(&thumbs), Some([20, 32, 92]));
}

#[test]
fn the_popup_writes_its_price_as_money() {
    assert_eq!(card_header("Item", 80), "Item    $80");
    assert_eq!(card_header("Item B", 6_500), "Item B    $6,500");
    assert_eq!(card_header("Item C", 1_234_567), "Item C    $1,234,567");
}

#[test]
fn buy_catalog_sorts_by_price_and_filters_subcategories() {
    let cat = sample_catalog();
    let mut state = BuyState::default();
    assert!(state.apply(&Command::BuyCategory(0))); // Seating -> Dining Chairs (sub 0)
    let dining: Vec<u32> = cat.filtered(&state).iter().map(|i| i.guid).collect();
    assert_eq!(dining, [0x26bf_bb29, 0x1111_1111]);

    assert!(state.apply(&Command::BuySubcategory(2))); // Sofas
    let sofas: Vec<u32> = cat.filtered(&state).iter().map(|i| i.guid).collect();
    assert_eq!(sofas, [0x2222_2222]);

    assert!(state.apply(&Command::BuySubcategory(7))); // All Seating (0xff)
    let all: Vec<u32> = cat.filtered(&state).iter().map(|i| i.guid).collect();
    assert_eq!(all, [0x26bf_bb29, 0x1111_1111, 0x2222_2222]);

    // Equal-price items compare raw Windows-1252 CTSS bytes (`0x4cd9a5`
    // -> `0x430100` -> `memcmp` at `0x6363e0`), so `Zoo` precedes `apple`
    // and `™` (`0x99`) precedes `©` (`0xA9`).
    let tied = BuyCatalog::from_items(vec![
        make_item(1, 100, "apple", "", 1, 1, 1, [0; 7], 0),
        make_item(2, 100, "Zoo", "", 1, 1, 1, [0; 7], 0),
        make_item(3, 100, "Lamp©", "", 1, 1, 1, [0; 7], 0),
        make_item(4, 100, "Lamp™", "", 1, 1, 1, [0; 7], 0),
    ]);
    let names: Vec<&str> = tied.all().iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["Lamp™", "Lamp©", "Zoo", "apple"]);
}

#[test]
fn buy_layout_hits_recorded_seating_and_first_slot_coords() {
    let cat = sample_catalog();
    let art = Art::default();
    let mut state = BuyState::default();
    let top = layout([800, 600], &cat, &state, &art, 2542);
    // Recorded click (258, 524) hits Seating (category 0).
    assert_eq!(top.press([258, 524]), Some(Command::BuyCategory(0)));

    state.apply(&Command::BuyCategory(0));
    let seating = layout([800, 600], &cat, &state, &art, 2542);
    // Recorded click (437, 523) hits slot 0 (Werkbunnst Chair, $80).
    assert_eq!(
        seating.press([437, 523]),
        Some(Command::BuyItem(0x26bf_bb29))
    );
    // Selecting an item populates formatted ratings on the popup card.
    state.selected = Some(0x2222_2222);
    let with_popup = layout([800, 600], &cat, &state, &art, 2542);
    let popup = with_popup.popup.expect("popup card for selected item");
    assert_eq!(
        popup.ratings,
        vec!["Comfort: 6", "Energy: 3", "Room: 2", "+ Logic"]
    );
    // Second Buy click toggles sort between ByFunction and ByRoom and
    // returns to top-level categories.
    assert!(state.apply(&Command::BuyToggleSort));
    assert_eq!(state.sort, BuySort::ByRoom);
    assert_eq!(state.category, None);
    assert_eq!(state.selected, None);
    assert!(state.apply(&Command::BuyToggleSort));
    assert_eq!(state.sort, BuySort::ByFunction);
}

/// A synthetic `UIText.iff` whose category tables (STR# 150, 200–207
/// and 210) hold `T<id>.<n>` in US English.
fn category_labels() -> BuyLabels {
    let mut tables = vec![(150u16, 56usize), (210, 5)];
    tables.extend((200..=207).map(|id| (id, 4)));
    let payloads: Vec<(u16, Vec<u8>)> = tables
        .into_iter()
        .map(|(id, count)| {
            let mut bytes = (-3i16).to_le_bytes().to_vec();
            bytes.extend((count as u16).to_le_bytes());
            for n in 1..=count {
                bytes.push(1);
                bytes.extend(format!("T{id}.{n}").into_bytes());
                bytes.extend([0, 0]);
            }
            (id, bytes)
        })
        .collect();
    let chunks: Vec<(&[u8; 4], u16, &[u8])> = payloads
        .iter()
        .map(|(id, bytes)| (b"STR#", *id, bytes.as_slice()))
        .collect();
    let mut file = build_iff(&chunks);
    // Mark each chunk little-endian (flag 0x10), as UIText.iff's are.
    let mut at = 64;
    while at + 76 <= file.len() {
        let size = u32::from_be_bytes(file[at + 4..at + 8].try_into().unwrap()) as usize;
        file[at + 10..at + 12].copy_from_slice(&0x10u16.to_be_bytes());
        at += size;
    }
    let iff = Iff::parse(file).expect("synthetic UIText.iff");
    BuyLabels::from_iff(&iff, 1).expect("category tables")
}

fn button_labels(layout: &BuyLayout) -> Vec<(Command, String)> {
    layout
        .widgets
        .iter()
        .filter(|w| matches!(w.kind, BuyWidgetKind::Button { .. }))
        .filter_map(|w| Some((w.command.clone()?, w.label.clone())))
        .collect()
}

#[test]
fn category_buttons_carry_their_buy_labels() {
    let cat = sample_catalog().with_category_labels(category_labels());
    let art = Art::default();
    let mut state = BuyState::default();

    // Residential by function: STR# 150 row 1 (strings 9 to 16).
    let top = layout([800, 600], &cat, &state, &art, 0);
    let labels = button_labels(&top);
    assert_eq!(labels.len(), 8);
    for (i, (command, label)) in labels.iter().enumerate() {
        assert_eq!(*command, Command::BuyCategory(i));
        assert_eq!(*label, format!("T150.{}", 9 + i));
    }

    // Inside Seating: function row 0 (STR# 200) for slots 0 to 3, then
    // STR# 210's 4, 5, 2 and 3 for slots 4 to 7; Seating shows no 4/5.
    state.apply(&Command::BuyCategory(0));
    let seating = button_labels(&layout([800, 600], &cat, &state, &art, 0));
    let sub = |n: usize| {
        seating
            .iter()
            .find(|(c, _)| *c == Command::BuySubcategory(n))
            .map(|(_, l)| l.clone())
    };
    assert_eq!(sub(0).as_deref(), Some("T200.1"));
    assert_eq!(sub(3).as_deref(), Some("T200.4"));
    assert_eq!(sub(4), None);
    assert_eq!(sub(6).as_deref(), Some("T210.2"));
    assert_eq!(sub(7).as_deref(), Some("T210.3"));
    assert!(
        seating
            .iter()
            .any(|(c, l)| *c == Command::BuyBack && l.is_empty()),
        "the back button has no category label"
    );

    // Miscellaneous (category 7) reads STR# 207 and shows Pets/Magic.
    state.apply(&Command::BuyCategory(7));
    let misc = button_labels(&layout([800, 600], &cat, &state, &art, 0));
    let label_of = |n: usize| {
        misc.iter()
            .find(|(c, _)| *c == Command::BuySubcategory(n))
            .map(|(_, l)| l.clone())
    };
    assert_eq!(label_of(0).as_deref(), Some("T207.1"));
    assert_eq!(label_of(4).as_deref(), Some("T210.4"));
    assert_eq!(label_of(5).as_deref(), Some("T210.5"));

    // Residential by room: STR# 150 row 0; its subcategories are the
    // functions, row 1.
    state.apply(&Command::BuyBack);
    state.apply(&Command::BuyToggleSort);
    let rooms = button_labels(&layout([800, 600], &cat, &state, &art, 0));
    assert_eq!(rooms[0].1, "T150.1");
    assert_eq!(rooms[7].1, "T150.8");
    state.apply(&Command::BuyCategory(2));
    let bedroom = button_labels(&layout([800, 600], &cat, &state, &art, 0));
    assert!(
        bedroom
            .iter()
            .any(|(c, l)| *c == Command::BuySubcategory(2) && l == "T150.11")
    );
}

#[test]
fn commercial_roots_hide_columns_four_to_six() {
    let cat = sample_catalog().with_category_labels(category_labels());
    let art = Art::default();
    for (zone, catalog) in [
        (BuyZone::Downtown, 2),
        (BuyZone::Vacation, 3),
        (BuyZone::Community, 4),
        (BuyZone::StudioTown, 5),
    ] {
        assert_eq!(zone.catalog(BuySort::ByFunction), catalog);
        assert_eq!(zone.root_columns(), vec![0, 1, 2, 3, 7]);
        let mut state = BuyState::default();
        state.set_zone(zone);
        let labels = button_labels(&layout([800, 600], &cat, &state, &art, 0));
        let expected: Vec<String> = [0, 1, 2, 3, 7]
            .iter()
            .map(|c| format!("T150.{}", catalog * 8 + c + 1))
            .collect();
        assert_eq!(
            labels.iter().map(|(_, l)| l.clone()).collect::<Vec<_>>(),
            expected,
            "{zone:?}"
        );
        // A column's label matches its category's sort bit.
        for (i, column) in zone.root_columns().into_iter().enumerate() {
            assert_eq!(COMMERCIAL_BITS[i], 1 << column);
        }
    }
    // Magic Town reads row 5, with buttons 2 and 3 from row 5 column 4
    // and row 4 column 2.
    let mut state = BuyState::default();
    state.set_zone(BuyZone::MagicTown);
    assert_eq!(state.zone.catalog(state.sort), 6);
    let magic: Vec<String> = button_labels(&layout([800, 600], &cat, &state, &art, 0))
        .into_iter()
        .map(|(_, l)| l)
        .collect();
    assert_eq!(
        magic,
        ["T150.41", "T150.42", "T150.45", "T150.35", "T150.48"]
    );
    // Inside a commercial category the subcategories are the functions.
    state.apply(&Command::BuyCategory(1));
    let sub = button_labels(&layout([800, 600], &cat, &state, &art, 0));
    assert!(
        sub.iter()
            .any(|(c, l)| *c == Command::BuySubcategory(7) && l == "T150.16")
    );
}

#[test]
fn category_labels_are_empty_without_buy_labels_and_draw_safely() {
    let cat = sample_catalog();
    let art = Art::default();
    let state = BuyState::default();
    let top = layout([800, 600], &cat, &state, &art, 0);
    assert!(top.widgets.iter().all(|w| w.label.is_empty()));
    let labelled = sample_catalog().with_category_labels(category_labels());
    let top = layout([800, 600], &labelled, &state, &art, 0);
    let first = top.widgets[0].rect;
    let mut frame = Frame::new(800, 600, [0, 0, 0]);
    draw(
        &mut frame,
        &art,
        &Thumbnails::default(),
        &top,
        Some([first.x + 1, first.y + 1]),
    );
}

/// Builds a minimal IFF 2.5 buffer from `(type_code, id, payload)` chunks.
fn build_iff(chunks: &[(&[u8; 4], u16, &[u8])]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"IFF FILE 2.5:TYPE FOLLOWED BY SIZE\0 JAMIE DOORNBOS & MAXIS 1");
    buf.resize(64, 0);
    for &(tag, id, payload) in chunks {
        let size = (76 + payload.len()) as u32;
        buf.extend_from_slice(tag);
        buf.extend_from_slice(&size.to_be_bytes());
        buf.extend_from_slice(&id.to_be_bytes());
        buf.extend_from_slice(&0u16.to_be_bytes()); // flags
        buf.extend_from_slice(&[0u8; 64]); // label
        buf.extend_from_slice(payload);
    }
    buf
}

#[test]
fn function_only_residential_item_is_left_out_of_by_function() {
    // The fill loop (`0x5077bb..0x5079b2`) checks the room word
    // (`0x4cb905` at `0x5078a3`) before the function subsort
    // (`0x4cb93b`), so an object with `room_sort == 0` is not listed
    // by function even though its function bits match.
    let function_only = make_item(0x3333_3333, 150, "Item A", "", 0, 0x01, 0x01, [0; 7], 0);
    let roomed = make_item(0x4444_4444, 160, "Item B", "", 0x08, 0x01, 0x01, [0; 7], 0);
    let cat = BuyCatalog::from_items(vec![function_only, roomed]);
    // Zone membership is unchanged.
    assert_eq!(cat.items_for_zone(BuyZone::Residential).len(), 2);
    let mut state = BuyState::default();
    assert!(state.apply(&Command::BuyCategory(0)));
    let shown: Vec<u32> = cat.filtered(&state).iter().map(|i| i.guid).collect();
    assert_eq!(shown, [0x4444_4444]);
    assert!(state.apply(&Command::BuySubcategory(7))); // 0xff: every subsort
    let shown: Vec<u32> = cat.filtered(&state).iter().map(|i| i.guid).collect();
    assert_eq!(shown, [0x4444_4444]);
}

#[test]
fn commercial_subcategory_seven_needs_a_function_bit() {
    // `0x4cb91d` at `0x5078f4`: commercial subcategory 7 lists only
    // objects whose function word has bit 0x40; a zero function word
    // is not a fallback.
    let mut no_function = make_item(1, 10, "Item A", "", 0, 0, 0, [0; 7], 0);
    let mut misc = make_item(2, 20, "Item B", "", 0, 0x40, 0, [0; 7], 0);
    for item in [&mut no_function, &mut misc] {
        item.downtown_sort = 0x01;
        item.vacation_sort = 0x01;
        item.community_sort = 0x01;
        item.studio_sort = 0x01;
        item.magic_sort = 0x01;
    }
    let cat = BuyCatalog::from_items(vec![no_function, misc]);
    for zone in [
        BuyZone::Downtown,
        BuyZone::Vacation,
        BuyZone::Community,
        BuyZone::StudioTown,
        BuyZone::MagicTown,
    ] {
        let mut state = BuyState::default();
        state.set_zone(zone);
        state.apply(&Command::BuyCategory(0));
        state.apply(&Command::BuySubcategory(7));
        let shown: Vec<u32> = cat.filtered(&state).iter().map(|i| i.guid).collect();
        assert_eq!(shown, [2], "{zone:?}");
    }
}

#[test]
fn reselecting_the_current_subcategory_does_nothing() {
    // `0x4cf4c4`/`0x4cf547`/`0x4cf6aa` return early when unchanged.
    let mut state = BuyState::default();
    state.apply(&Command::BuyCategory(0));
    state.apply(&Command::BuySubcategory(2));
    state.apply(&Command::BuyPage(1));
    state.selected = Some(7);
    let before = state;
    assert!(!state.apply(&Command::BuySubcategory(2)));
    assert_eq!(state, before);
    assert_eq!(state.page, 1);
}

#[test]
fn category_pages_are_remembered_across_back_and_buy_entry() {
    let mut state = BuyState::default();
    state.apply(&Command::BuyCategory(0));
    assert!(state.apply(&Command::BuyPage(1)));
    assert!(state.apply(&Command::BuyPage(1)));
    assert_eq!(state.page, 2);
    // `0x4cf3c8(0)`: Back shows page 0 and saves nothing.
    assert!(state.apply(&Command::BuyBack));
    assert_eq!(state.page, 0);
    // `0x4cf83f` stored the page each change left, so the second page
    // turn remembered page 1.
    assert!(state.apply(&Command::BuyCategory(0)));
    assert_eq!(state.page, 1);

    // Entering Buy Mode again (`0x4cebfc`) keeps the memory.
    state.reset();
    assert_eq!(state.category, None);
    assert_eq!(state.page, 0);
    state.apply(&Command::BuyCategory(0));
    assert_eq!(state.page, 1);

    // Subcategories: the old one's page is saved and the new one's
    // loaded (`0x4cf3da`, `0x4cf47a`).
    state.apply(&Command::BuyPage(2)); // saves 1 under (0, 0), shows 3
    state.apply(&Command::BuySubcategory(3)); // saves 3 under (0, 0)
    assert_eq!(state.page, 0);
    state.apply(&Command::BuyPage(1)); // saves 0 under (0, 3)
    state.apply(&Command::BuySubcategory(0)); // saves 1 under (0, 3)
    assert_eq!(state.page, 3);
    state.apply(&Command::BuySubcategory(3));
    assert_eq!(state.page, 1);

    // A category press forces subcategory 0 and shows its page; the
    // memory is shared by every sort.
    state.apply(&Command::BuyBack);
    state.apply(&Command::BuyToggleSort);
    assert_eq!(state.sort, BuySort::ByRoom);
    state.apply(&Command::BuyCategory(0));
    assert_eq!((state.subcategory, state.page), (0, 3));
    state.apply(&Command::BuyCategory(1));
    assert_eq!((state.subcategory, state.page), (0, 0));

    // `0x4cfe1c` forgets everything.
    state.clear_page_memory();
    state.apply(&Command::BuyCategory(0));
    assert_eq!(state.page, 0);
}

#[test]
fn buy_button_toggles_sort_only_on_residential_and_downtown_lots() {
    // `0x53a4c2..0x53a4e0`: catalog modes 3 to 6 skip `0x4cf3af`.
    assert!(BuyState::buy_button_toggles_sort(BuyZone::Residential));
    assert!(BuyState::buy_button_toggles_sort(BuyZone::Downtown));
    for zone in [
        BuyZone::Vacation,
        BuyZone::Community,
        BuyZone::StudioTown,
        BuyZone::MagicTown,
    ] {
        assert!(!BuyState::buy_button_toggles_sort(zone), "{zone:?}");
    }
}

#[test]
fn unzoned_lots_get_the_residential_catalog() {
    // `0x42b9e3` returns 0 → `0x40747c` false → `0x4cebf4`.
    for lot in [1, 58, 60, 68, 69] {
        assert_eq!(BuyZone::for_lot(lot, None), BuyZone::Residential, "{lot}");
        assert_eq!(BuyZone::for_lot(lot, Some(1)), BuyZone::Residential);
        assert_eq!(BuyZone::for_lot(lot, Some(2)), BuyZone::Community);
    }
    assert_eq!(BuyZone::for_lot(25, None), BuyZone::Downtown);
    assert_eq!(BuyZone::for_lot(42, None), BuyZone::Vacation);
    assert_eq!(BuyZone::for_lot(85, None), BuyZone::StudioTown);
    assert_eq!(BuyZone::for_lot(95, None), BuyZone::MagicTown);
}

/// Encodes a minimal TTAB v7 chunk from `(string_index, flags, joining_index)` tuples.
fn build_ttab(rows: &[(u32, u32, i32)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(rows.len() as u16).to_le_bytes());
    out.extend_from_slice(&7u16.to_le_bytes()); // version 7 (no compression flag)
    for &(string_index, flags, joining_index) in rows {
        out.extend_from_slice(&4096u16.to_le_bytes()); // action
        out.extend_from_slice(&0u16.to_le_bytes()); // test
        out.extend_from_slice(&0u32.to_le_bytes()); // motive count
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&string_index.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // attenuation_code
        out.extend_from_slice(&0f32.to_le_bytes()); // attenuation
        out.extend_from_slice(&50u32.to_le_bytes()); // autonomy
        out.extend_from_slice(&joining_index.to_le_bytes());
    }
    out
}

#[test]
fn ttab_usage_matches_191_sparse_joining_id_and_pets_precedence() {
    // Sparse menu string IDs: `joining_index = 42` matches `string_index == 42`
    // even though `interactions.len() == 2` (`0x41f12c`).
    let sparse_ttab = build_ttab(&[(10, 0, 42), (42, 0, -1)]);
    let iff = Iff::parse(build_iff(&[(b"TTAB", 128, &sparse_ttab)])).unwrap();
    assert_eq!(read_ttab_usage(&iff, 128), (None, true));

    // Nonexistent low `joining_index = 0` must NOT match when no interaction
    // has `string_index == 0` (even though `0 < interactions.len()`).
    let bogus_join = build_ttab(&[(10, 0, 0), (20, 0, -1)]);
    let iff_bogus = Iff::parse(build_iff(&[(b"TTAB", 128, &bogus_join)])).unwrap();
    assert_eq!(read_ttab_usage(&iff_bogus, 128), (None, false));

    // Pet restriction labels (`STR# 160[17..=19]`): dog-only, cat-only, and
    // both-species Pets Only must all be reachable without shadowing each other.
    let pet_flags = (1 << 4) | (1 << 6);
    let dog_ttab = build_ttab(&[(1, pet_flags | (1 << 9), -1)]);
    let iff_dog = Iff::parse(build_iff(&[(b"TTAB", 128, &dog_ttab)])).unwrap();
    assert_eq!(
        read_ttab_usage(&iff_dog, 128),
        (Some(UsageRestriction::DogsOnly), false)
    );
    let cat_ttab = build_ttab(&[(1, pet_flags | (1 << 10), -1)]);
    let iff_cat = Iff::parse(build_iff(&[(b"TTAB", 128, &cat_ttab)])).unwrap();
    assert_eq!(
        read_ttab_usage(&iff_cat, 128),
        (Some(UsageRestriction::CatsOnly), false)
    );
    let both_pets_ttab = build_ttab(&[(1, pet_flags | (1 << 9) | (1 << 10), -1)]);
    let iff_pets = Iff::parse(build_iff(&[(b"TTAB", 128, &both_pets_ttab)])).unwrap();
    assert_eq!(
        read_ttab_usage(&iff_pets, 128),
        (Some(UsageRestriction::PetsOnly), false)
    );
}

/// A definition with the given residential words and commercial words
/// (`[downtown, vacation, community, studio, magic]`).
fn availability_item(room: u16, function: u16, subsort: u16, zones: [u16; 5]) -> BuyItem {
    let mut item = make_item(1, 1, "Item", "", room, function, subsort, [0; 7], 0);
    [
        item.downtown_sort,
        item.vacation_sort,
        item.community_sort,
        item.studio_sort,
        item.magic_sort,
    ] = zones;
    item
}

/// The cells of catalog `catalog` that are marked.
fn marked_cells(availability: &BuyAvailability, catalog: usize) -> Vec<(usize, usize)> {
    (0..8)
        .flat_map(|row| (0..8).map(move |column| (row, column)))
        .filter(|&(row, column)| availability.marked(catalog, row, column))
        .collect()
}

#[test]
fn availability_marks_the_first_match_in_each_sort() {
    // `0x5050e4`: by room and by function mark one cell each, by first
    // matching bit (`0x5070c3`, `0x507152`, `0x5071e5`); each commercial
    // zone marks rows 0 to 3 and 7 for its set category bits, at the
    // first function bit's column.
    let item = availability_item(0xff, 0xff, 0x80, [0xff; 5]);
    let a = BuyAvailability::build([&item]);
    assert_eq!(marked_cells(&a, 0), [(0, 0)]);
    // Subsort `0x80` is column 6, like `0x10` (`0x50726e..0x507276`).
    assert_eq!(marked_cells(&a, 1), [(0, 6)]);
    for catalog in 2..7 {
        assert_eq!(
            marked_cells(&a, catalog),
            [(0, 0), (1, 0), (2, 0), (3, 0), (7, 0)],
            "catalog {catalog}"
        );
    }

    // Room `0x02` is row 2 (`ROOM_BITS`); function `0x20` is column 2
    // (`FUNCTION_BITS`); subsort `0x20` is column 4. Only the downtown
    // word's `0x04` bit is set: row 2 of catalog 2.
    let item = availability_item(0x02, 0x20, 0x20, [0x04, 0, 0, 0, 0]);
    let a = BuyAvailability::build([&item]);
    assert_eq!(marked_cells(&a, 0), [(2, 2)]);
    assert_eq!(marked_cells(&a, 1), [(2, 4)]);
    assert_eq!(marked_cells(&a, 2), [(2, 2)]);
    assert!((3..7).all(|c| marked_cells(&a, c).is_empty()));

    // By function needs both the function and the subsort word
    // (`0x4cb99a`, `0x4cb9b2`).
    let item = availability_item(0, 0x01, 0, [0; 5]);
    assert_eq!(BuyAvailability::build([&item]), BuyAvailability::default());
}

#[test]
fn availability_keeps_the_native_spill_of_a_missing_bit() {
    // A first-bit helper returns −1 when no supported bit is set, and the
    // byte write lands one cell back in the flat `0x6f2c68` block
    // (reverse catalog order).
    // Room row 7 with no function bit: column −1 is row 6, column 7.
    let item = availability_item(0x40, 0, 0, [0; 5]);
    let a = BuyAvailability::build([&item]);
    assert_eq!(marked_cells(&a, 0), [(6, 7)]);
    // Room row 0 with no function bit: the by-function matrix's last cell.
    let item = availability_item(0x08, 0, 0, [0; 5]);
    let a = BuyAvailability::build([&item]);
    assert!(marked_cells(&a, 0).is_empty());
    assert_eq!(marked_cells(&a, 1), [(7, 7)]);
    // Downtown row 0 with no function bit: the vacation matrix's last cell.
    let item = availability_item(0, 0, 0, [0x01, 0, 0, 0, 0]);
    let a = BuyAvailability::build([&item]);
    assert_eq!(marked_cells(&a, 3), [(7, 7)]);
    // The last zone's row 0 with no function bit writes `0x6f2c67`, before
    // the block: no matrix changes.
    let item = availability_item(0, 0, 0, [0, 0, 0, 0, 0x01]);
    assert_eq!(BuyAvailability::build([&item]), BuyAvailability::default());
    // A function word with only bits above `0x80` gives by-function row
    // −1: row 7 of the next block down, the first commercial matrix.
    let item = availability_item(0, 0x100, 0x01, [0; 5]);
    let a = BuyAvailability::build([&item]);
    assert!(marked_cells(&a, 1).is_empty());
    assert_eq!(marked_cells(&a, 2), [(7, 0)]);
}

/// The subcategory buttons' `(command, enabled)` in `layout`.
fn subcategory_buttons(layout: &BuyLayout) -> Vec<(usize, bool)> {
    layout
        .widgets
        .iter()
        .filter_map(|w| match (&w.command, &w.kind) {
            (Some(Command::BuySubcategory(sub)), BuyWidgetKind::Button { enabled, .. }) => {
                Some((*sub, *enabled))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn residential_subcategory_buttons_follow_the_matrices() {
    // Seating with dining chairs only (subsort `0x01`), a Miscellaneous
    // item in subsort `0x20` (column 4), and a living-room seat.
    let catalog = BuyCatalog::from_items(vec![
        availability_item(0x20, 0x01, 0x01, [0; 5]),
        availability_item(0x08, 0x40, 0x20, [0; 5]),
    ]);
    let art = Art::default();
    let mut state = BuyState {
        category: Some(0),
        ..BuyState::default()
    };
    // By function, Seating: buttons 0 to 3 and 6 read row 0; 4 and 5 are
    // hidden; 7 never reads a matrix (`0x506d79..0x506da2`).
    let shown = layout([800, 600], &catalog, &state, &art, 0);
    assert_eq!(
        subcategory_buttons(&shown),
        [
            (0, true),
            (1, false),
            (2, false),
            (3, false),
            (6, false),
            (7, true)
        ]
    );
    // By function, Miscellaneous (row 7): buttons 4 and 5 show and read
    // their cells (`0x506e97`, `0x506e1a`).
    state.category = Some(7);
    let shown = layout([800, 600], &catalog, &state, &art, 0);
    assert_eq!(
        subcategory_buttons(&shown),
        [
            (0, false),
            (1, false),
            (2, false),
            (3, false),
            (4, true),
            (5, false),
            (6, false),
            (7, true)
        ]
    );
    // By room, Dining (row 1, `0x20`): every button reads the cell
    // (`0x506fe7`), button 7 included.
    state.sort = BuySort::ByRoom;
    state.category = Some(1);
    let shown = layout([800, 600], &catalog, &state, &art, 0);
    let enabled: Vec<usize> = subcategory_buttons(&shown)
        .into_iter()
        .filter_map(|(sub, on)| on.then_some(sub))
        .collect();
    assert_eq!(enabled, [0]);
    // By room, Living (row 0, `0x08`): Miscellaneous is column 7.
    state.category = Some(0);
    let shown = layout([800, 600], &catalog, &state, &art, 0);
    let enabled: Vec<usize> = subcategory_buttons(&shown)
        .into_iter()
        .filter_map(|(sub, on)| on.then_some(sub))
        .collect();
    assert_eq!(enabled, [7]);
}

#[test]
fn commercial_subcategory_buttons_use_the_category_buttons_column() {
    // A definition in the fifth category (`0x80`, matrix row 7) of every
    // commercial zone, with function Surfaces (`0x02`, column 1).
    let catalog = BuyCatalog::from_items(vec![availability_item(0, 0x02, 0, [0x80; 5])]);
    let art = Art::default();
    for zone in [
        BuyZone::Downtown,
        BuyZone::Vacation,
        BuyZone::Community,
        BuyZone::StudioTown,
        BuyZone::MagicTown,
    ] {
        for category in 0..5 {
            let state = BuyState {
                zone,
                category: Some(category),
                ..BuyState::default()
            };
            let shown = layout([800, 600], &catalog, &state, &art, 0);
            let enabled: Vec<usize> = subcategory_buttons(&shown)
                .into_iter()
                .filter_map(|(sub, on)| on.then_some(sub))
                .collect();
            let expected: &[usize] = if category == 4 { &[1] } else { &[] };
            assert_eq!(enabled, expected, "{zone:?} category {category}");
            assert_eq!(subcategory_buttons(&shown).len(), 8);
        }
    }
    // Outside a category nothing is disabled.
    let state = BuyState {
        zone: BuyZone::Downtown,
        ..BuyState::default()
    };
    assert!(catalog.subcategory_enabled(&state, 3));
}

#[test]
fn a_subsort_in_two_columns_enables_only_its_first() {
    // Subsort `0x11` matches the filter in subcategories 0 (`0x01`) and 6
    // (`0x90`), but `0x5071e5` marks only column 0: in 1.91 button 6 stays
    // disabled while its list would show the item.
    let catalog = BuyCatalog::from_items(vec![availability_item(0x08, 0x01, 0x11, [0; 5])]);
    let mut state = BuyState {
        category: Some(0),
        subcategory: 6,
        ..BuyState::default()
    };
    assert!(!catalog.subcategory_enabled(&state, 6));
    assert_eq!(catalog.filtered(&state).len(), 1);
    state.subcategory = 0;
    assert!(catalog.subcategory_enabled(&state, 0));
    assert_eq!(catalog.filtered(&state).len(), 1);
}
