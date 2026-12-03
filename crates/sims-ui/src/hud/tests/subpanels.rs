//! The personality, relationships and zodiac sub-panels, and text placement.

use super::*;
use crate::hud::panels::label_colour;

#[test]
fn the_personality_panel_shows_the_selected_sims_traits() {
    let mut s = snapshot();
    s.residents[0].personality = [250, -5, 1500, 0, 999];
    s.residents[0].zodiac = Some(9);
    let controls = Controls {
        expanded: true,
        panel: Some(Panel::Personality),
        ..Controls::default()
    };
    let items = layout([800, 600], &s, &controls);
    let panels: Vec<&Item> = items
        .iter()
        .filter(|i| matches!(i.kind, Kind::Personality { .. }))
        .collect();
    // The subpanel, as the needs' is.
    assert_eq!(panels.len(), 1);
    assert_eq!(panels[0].rect, Rect::new(520, 500, 280, 100));
    assert_eq!(
        panels[0].kind,
        Kind::Personality {
            traits: [250, -5, 1500, 0, 999],
            zodiac: Some(9),
            pet: false,
        }
    );
    // Presses go through it; nobody selected, no panel.
    assert_eq!(press(&items, [700, 520]), None);
    s.selected = None;
    let items = layout([800, 600], &s, &controls);
    assert!(
        !items
            .iter()
            .any(|i| matches!(i.kind, Kind::Personality { .. }))
    );

    // Drawn with a font whose labels are 0 wide: every bar's label is
    // 3 wide and its bar starts 3 after, so the 40-pixel bars run from
    // 159, and 3 more pixels end the bar's gadget at 202.
    let (empty, full) = ([1, 1, 1], [2, 2, 2]);
    let mut art = Art::default();
    art.insert_font(TRAIT_FONT, crate::font::tests::font());
    art.insert(id::TRAIT_EMPTY, solid(40, 14, empty));
    art.insert(id::TRAIT_FULL, solid(40, 16, full));
    let line = art.font(TRAIT_FONT).unwrap().line_height;
    assert!(line < 14);
    let mut frame = Frame::new(220, 110, [0; 3]);
    draw_personality(
        &mut frame,
        &art,
        Rect::new(0, 0, 220, 100),
        &[250, -5, 1500, 0, 999],
        false,
        Pointer::default(),
        US_ENGLISH,
    );
    // 4 pixels a point: 2, none, 10 (all 40), none, 9.
    for (n, points) in [2, 0, 10, 0, 9].into_iter().enumerate() {
        let y = 8 + 18 * n as i32;
        let row: Vec<_> = (150..210).map(|x| frame.pixel(x, y).unwrap()).collect();
        let filled = row.iter().filter(|&&p| p == full).count();
        assert_eq!(filled, 4 * points, "bar {n}");
        assert_eq!(row[159 - 150], if points > 0 { full } else { empty });
        assert_eq!(row[158 - 150], [0; 3]);
        assert_eq!(row[198 - 150], if points == 10 { full } else { empty });
        assert_eq!(row[199 - 150], [0; 3]);
        // The empty bar is 14 high from the row's top; the full one,
        // 16 high, starts a pixel above it (0x5212b2).
        let top = 8 + 18 * n as i32;
        let filled = if points > 0 { full } else { [0; 3] };
        assert_eq!(frame.pixel(159, top - 1), Some(filled), "bar {n}");
        assert_eq!(frame.pixel(159, top + 14), Some(filled), "bar {n}");
        assert_eq!(frame.pixel(159, top + 15), Some([0; 3]), "bar {n}");
        assert_eq!(frame.pixel(198, top + 13), Some(row[198 - 150]));
        assert_eq!(
            frame.pixel(198, top - 1),
            Some(if points == 10 { full } else { [0; 3] })
        );
    }
    // Coordinates at the edge of i32 draw nothing rather than panic.
    let far = Rect::new(i32::MAX, i32::MAX, 220, 100);
    draw_personality(
        &mut frame,
        &art,
        far,
        &[1000; 5],
        false,
        Pointer::default(),
        US_ENGLISH,
    );
    let near = Rect::new(i32::MIN, i32::MIN, 220, 100);
    draw_personality(
        &mut frame,
        &art,
        near,
        &[1000; 5],
        false,
        Pointer::default(),
        US_ENGLISH,
    );
}

#[test]
fn a_text_box_centres_its_line_by_the_rows_an_a_inks() {
    // `A` inks rows 0 and 1 of the hanging font's 4-high line: a box
    // 13 high from 10 puts its top at 10 + (13 - 2) / 2.
    let font = crate::font::tests::hanging_font();
    assert_eq!(text_box_y(&font, 10, 13), 15);
    assert_eq!(text_box_y(&font, 10, 12), 15);
    // The odd pixel is cut toward zero, not floored: (1 - 2) / 2 is 0.
    assert_eq!(text_box_y(&font, 10, 1), 10);
    // Without an `A` glyph its slot is empty, zero high at the line's
    // top, as the original's table keeps it: 10 + 13 / 2.
    let without_a = crate::font::tests::without_a();
    assert_eq!(text_box_y(&without_a, 10, 13), 16);
}

#[test]
fn the_relationship_panel_lists_a_page_of_people() {
    let mut s = snapshot();
    s.relations = (1..=7)
        .map(|n| relation(n, 10 * i32::from(n), n <= 2, n % 2 == 1))
        .collect();
    let mut controls = Controls {
        expanded: true,
        panel: Some(Panel::Relationships),
        ..Controls::default()
    };
    let panel = Rect::new(520, 500, 280, 100);
    let entries = |items: &[Item]| -> Vec<(Rect, i16)> {
        items
            .iter()
            .filter_map(|i| match &i.kind {
                Kind::Relation { relation, .. } => Some((i.rect, relation.id)),
                _ => None,
            })
            .collect()
    };
    let items = layout([800, 600], &s, &controls);
    // The title, in the 7-point font at the measured place.
    assert!(items.iter().any(|i| matches!(
        &i.kind,
        Kind::Text { text, size: RELATION_FONT, .. } if text == "Relationships"
    ) && (i.rect.x, i.rect.y) == (520 + 7, 500 + 2)));
    // The buttons down the left: everyone chosen, the Superstar one
    // disabled.
    let buttons: Vec<_> = items
        .iter()
        .filter_map(|i| match i.kind {
            Kind::Button { id, selected, .. } if (4108..=4111).contains(&id) => {
                Some((id, i.rect, selected, i.command.clone()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        buttons,
        [
            (
                id::FAMILY,
                // Under the title, a font-slot-6 line (13) plus one (`0x51dd1d`).
                panel.offset(3, 14).with_size(20, 20),
                false,
                Some(Command::ShowRelations(Relations::Family))
            ),
            (
                id::FRIENDS,
                panel.offset(2, 35).with_size(20, 20),
                false,
                Some(Command::ShowRelations(Relations::Friends))
            ),
            (
                id::STARS,
                panel.offset(2, 56).with_size(20, 20),
                false,
                None
            ),
            (
                id::EVERYONE,
                panel.offset(2, 77).with_size(20, 20),
                true,
                Some(Command::ShowRelations(Relations::Everyone))
            ),
        ]
    );
    // Five a page, 45 apart from (35, 18); the arrow on.
    let row = |ids: &[i16]| -> Vec<(Rect, i16)> {
        ids.iter()
            .enumerate()
            .map(|(n, id)| (panel.offset(35 + 45 * n as i32, 18).with_size(45, 90), *id))
            .collect()
    };
    assert_eq!(entries(&items), row(&[1, 2, 3, 4, 5]));
    let arrows = |items: &[Item]| -> Vec<(i32, Rect, Option<Command>)> {
        items
            .iter()
            .filter_map(|i| match i.kind {
                Kind::Button { id, .. } if id == id::PAGE_BACK || id == id::PAGE_ON => {
                    Some((id, i.rect, i.command.clone()))
                }
                _ => None,
            })
            .collect()
    };
    // The arrows centred below the 13-high line (`0x51ddec`), the
    // right one 2 in from the panel's edge.
    let on = (
        id::PAGE_ON,
        panel.offset(269, 32).with_size(9, 49),
        Some(Command::RelationsPage(1)),
    );
    let back = (
        id::PAGE_BACK,
        panel.offset(24, 32).with_size(9, 49),
        Some(Command::RelationsPage(0)),
    );
    assert_eq!(arrows(&items), std::slice::from_ref(&on));
    assert_eq!(press(&items, [520 + 270, 540]), on.2.clone());
    controls.apply(&Command::RelationsPage(1));
    let items = layout([800, 600], &s, &controls);
    assert_eq!(entries(&items), row(&[6, 7]));
    assert_eq!(arrows(&items), std::slice::from_ref(&back));
    // A page past the end shows the last.
    controls.relations_page = 9;
    assert_eq!(entries(&layout([800, 600], &s, &controls)), row(&[6, 7]));
    // The family's list, and the friends'.
    controls.apply(&Command::ShowRelations(Relations::Family));
    let items = layout([800, 600], &s, &controls);
    assert_eq!(entries(&items), row(&[1, 2]));
    assert!(arrows(&items).is_empty());
    controls.relations = Relations::Friends;
    let items = layout([800, 600], &s, &controls);
    assert_eq!(entries(&items), row(&[1, 3, 5, 7]));
    // With the Superstar pack its button can be pressed, and lists
    // those with fame.
    s.superstar = true;
    let items = layout([800, 600], &s, &controls);
    let stars = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Button { id, .. } if id == id::STARS));
    assert_eq!(
        stars.and_then(|i| i.command.clone()),
        Some(Command::ShowRelations(Relations::Stars))
    );
    controls.apply(&Command::ShowRelations(Relations::Stars));
    assert_eq!(entries(&layout([800, 600], &s, &controls)), row(&[4]));
    s.superstar = false;
    controls.relations = Relations::Friends;
    // The pointer on an entry lights it.
    controls.pointer = Some([520 + 35 + 45 + 10, 540]);
    let lit: Vec<bool> = layout([800, 600], &s, &controls)
        .iter()
        .filter_map(|i| match i.kind {
            Kind::Relation { lit, .. } => Some(lit),
            _ => None,
        })
        .collect();
    assert_eq!(lit, [false, true, false, false]);
    // Moving between entries, or off them, changes what is lit, and each
    // card takes a press to open its Relationships card balloon.
    let items = layout([800, 600], &s, &controls);
    let second = lit_relation(&items, controls.pointer).expect("an entry under the pointer");
    assert!(matches!(
        items[second].kind,
        Kind::Relation { lit: true, .. }
    ));
    assert_eq!(hovered(&items, controls.pointer), Some(second));
    assert_eq!(
        press(&items, controls.pointer.unwrap()),
        Some(Command::Help(Help::Relation(1)))
    );
    let first = lit_relation(&items, Some([520 + 35 + 10, 540]));
    assert!(first.is_some_and(|n| n != second));
    assert_eq!(lit_relation(&items, Some([0, 0])), None);
    // Nobody selected, no panel.
    s.selected = None;
    let items = layout([800, 600], &s, &controls);
    assert!(entries(&items).is_empty());
    assert!(arrows(&items).is_empty());
}

#[test]
fn relationship_bars_lean_from_the_panels_color_to_green_and_red() {
    // From the original's blend table: none of the lean is the base
    // (green losing its low bit), all of it the color.
    assert_eq!(blend565(BAR_BASE, BAR_GREEN, 0), 0x42cb);
    assert_eq!(blend565(BAR_BASE, BAR_GREEN, 31), BAR_GREEN);
    assert_eq!(relation_colors(-100, false), ([66, 89, 90], [214, 0, 0]));
    assert_eq!(relation_colors(0, false), ([33, 146, 74], [140, 40, 41]));
    assert_eq!(relation_colors(0, true), ([33, 170, 49], [165, 40, 41]));
    assert_eq!(relation_colors(100, false), ([0, 203, 57], [66, 89, 90]));
}

#[test]
fn a_personality_label_is_centred_on_its_bar_by_the_row_under_an_a() {
    // The hanging font's line is 4 high but its `A` ends at row 2:
    // on an 8-high bar the label goes (8 - 2) / 2 = 3 down, so the `g`
    // of "Outgoing" (rows 2 and 3) first inks row 8 + 18 + 3 + 2.
    let mut art = Art::default();
    art.insert_font(TRAIT_FONT, crate::font::tests::hanging_font());
    let bar = |rgb: [u8; 3]| Image {
        width: 40,
        height: 8,
        rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(40 * 8),
    };
    art.insert(id::TRAIT_EMPTY, bar([1, 1, 1]));
    art.insert(id::TRAIT_FULL, bar([2, 2, 2]));
    let mut frame = Frame::new(220, 110, [0; 3]);
    draw_personality(
        &mut frame,
        &art,
        Rect::new(0, 0, 220, 100),
        &[0; 5],
        false,
        Pointer::default(),
        US_ENGLISH,
    );
    let top = (0..110)
        .find(|&y| (0..220).any(|x| frame.pixel(x, y) == Some(LABEL)))
        .expect("the `g` is drawn");
    assert_eq!(top, 8 + 18 + 3 + 2);
}

#[test]
fn right_aligned_and_centred_text_moves_by_the_fonts_measure() {
    use crate::font::tests::{digit_font, hanging_font_plus};
    let solid = |w: u32, h: u32| Image {
        width: w,
        height: h,
        rgba: [1, 1, 1, 255].repeat((w * h) as usize),
    };
    // Two fonts with the same advances, one with a `width_extra` of
    // 1: what is right aligned by the measure (`+0x68`) moves a pixel
    // left; what is drawn from the left does not.
    let shifted = |narrow: &[[i32; 2]], by: i32| -> Vec<[i32; 2]> {
        narrow.iter().map(|&[x, y]| [x - by, y]).collect()
    };
    let house = |font| {
        let mut art = Art::default();
        art.insert_font(HOUSE_FONT, font);
        art.insert(id::RATING_EMPTY, solid(40, 14));
        art.insert(id::TRAIT_FULL, solid(40, 16));
        let mut frame = Frame::new(220, 110, [0; 3]);
        let mut s = snapshot();
        s.house.bathrooms = 1;
        draw_house(
            &mut frame,
            &art,
            Rect::new(0, 0, 220, 100),
            &s.house,
            Pointer::default(),
        );
        inked(&frame, 156)
    };
    // The facts ("Bathrooms", "Bedrooms": a `B`) and a rating label
    // ("Furnishings": a `g`).
    let narrow = house(hanging_font_plus(0));
    assert!(narrow.iter().any(|&[x, _]| x < 80), "a fact is drawn");
    assert!(narrow.iter().any(|&[x, _]| x > 80), "a label is drawn");
    assert_eq!(house(hanging_font_plus(3)), shifted(&narrow, 1));
    let skills = |font| {
        let mut art = Art::default();
        art.insert_font(SKILL_FONT, font);
        art.insert(id::SKILL_EMPTY, solid(40, 11));
        art.insert(id::SKILL_FULL, solid(40, 11));
        let mut frame = Frame::new(220, 110, [0; 3]);
        let panel = Rect::new(0, 0, 220, 100);
        draw_skills(&mut frame, &art, panel, &[0; 6], &[0; 6]);
        inked(&frame, 156)
    };
    let narrow = skills(hanging_font_plus(0));
    assert!(!narrow.is_empty(), "\"Cooking\" and \"Logic\" draw a `g`");
    assert_eq!(skills(hanging_font_plus(3)), shifted(&narrow, 1));
    // A relationship's number, "7", centred in the 45-wide box: at
    // 22 - 1 / 2 = 22 measured 1 wide, at 22 - 2 / 2 = 21 measured 2.
    let number = |font| {
        let mut art = Art::default();
        art.insert_font(RELATION_FONT, font);
        let relation = Relation {
            guid: 7,
            id: 1,
            daily: 7,
            lifetime: 0,
            friends: false,
            pink_heart: false,
            red_heart: false,
            star: false,
            family: false,
            ..Relation::default()
        };
        let mut frame = Frame::new(60, 120, [0; 3]);
        let r = Rect::new(0, 10, 45, 90);
        draw_relation(
            &mut frame,
            &art,
            &Faces::default(),
            r,
            &relation,
            false,
            false,
        );
        (0..45)
            .find(|&x| frame.pixel(x, 8) == Some(LABEL))
            .expect("the number is drawn")
    };
    assert_eq!(number(digit_font(0)), 22);
    assert_eq!(number(digit_font(6)), 21);
}

#[test]
fn a_relationship_entrys_numbers_take_the_four_state_text_colours() {
    // 0x5284a2..0x5284ca: pressed (its balloon open) cyan, else hovered
    // white, else the labels' colour.
    let mut art = Art::default();
    art.insert_font(RELATION_FONT, crate::font::tests::digit_font(0));
    let relation = Relation {
        guid: 7,
        id: 1,
        daily: 7,
        ..Relation::default()
    };
    let drawn = |lit, open| {
        let mut frame = Frame::new(60, 120, [0; 3]);
        let r = Rect::new(0, 10, 45, 90);
        draw_relation(&mut frame, &art, &Faces::default(), r, &relation, lit, open);
        [
            LABEL,
            crate::dialog::BUTTON_HOVER,
            crate::dialog::BUTTON_SELECTED,
        ]
        .into_iter()
        .filter(|&c| (0..45).any(|x| frame.pixel(x, 8) == Some(c)))
        .collect::<Vec<_>>()
    };
    assert_eq!(drawn(false, false), [LABEL]);
    assert_eq!(drawn(true, false), [crate::dialog::BUTTON_HOVER]);
    assert_eq!(drawn(true, true), [crate::dialog::BUTTON_SELECTED]);
}

#[test]
fn a_drawn_relationship_entry_is_pressed_while_its_balloon_is_open() {
    let mut art = Art::default();
    art.insert_font(RELATION_FONT, crate::font::tests::digit_font(0));
    let rect = Rect::new(0, 10, 45, 90);
    let person = |guid: u32| Relation {
        guid,
        id: 1,
        daily: 7,
        ..Relation::default()
    };
    // Slot 0 shows guid 7; the balloon, if any, shows `balloon`.
    let colour = |lit, balloon: Option<u32>| {
        let mut items = vec![Item {
            rect,
            kind: Kind::Relation {
                relation: person(7),
                lit,
            },
            command: Some(Command::Help(Help::Relation(0))),
        }];
        if let Some(guid) = balloon {
            items.push(Item {
                rect: Rect::new(0, 0, 0, 0),
                kind: Kind::RelationHelp {
                    relation: person(guid),
                    owner: Rect::new(0, 0, 0, 0),
                },
                command: None,
            });
        }
        let mut frame = Frame::new(60, 120, [0; 3]);
        let controls = Controls {
            help: balloon.map(|_| Help::Relation(0)),
            ..Controls::default()
        };
        draw(&mut frame, &art, &Faces::default(), &items, &controls);
        (0..45).find_map(|x| frame.pixel(x, 8).filter(|&c| c != rgb565(NUMBER_BACK)))
    };
    let (hover, open) = (crate::dialog::BUTTON_HOVER, crate::dialog::BUTTON_SELECTED);
    assert_eq!(colour(true, Some(7)), Some(open));
    // The same once `fit` has laid the balloon out.
    let mut fitted = vec![Item {
        rect,
        kind: Kind::Relation {
            relation: person(7),
            lit: true,
        },
        command: Some(Command::Help(Help::Relation(0))),
    }];
    let mut laid = crate::balloon::lay_out(&art, &crate::balloon::Text::default(), rect);
    laid.relation = Some(7);
    fitted.push(Item {
        rect: laid.rect,
        kind: Kind::Balloon(laid),
        command: None,
    });
    let mut frame = Frame::new(60, 120, [0; 3]);
    draw(
        &mut frame,
        &art,
        &Faces::default(),
        &fitted,
        &Controls::default(),
    );
    assert!((0..45).any(|x| frame.pixel(x, 8) == Some(open)));
    // The balloon kept another person after slot 0 moved (a resize):
    // the hovered entry is only hovered.
    assert_eq!(colour(true, Some(8)), Some(hover));
    assert_eq!(colour(true, None), Some(hover));
    assert_eq!(colour(false, Some(7)), Some(LABEL));
}

#[test]
fn a_relationship_entry_follows_the_originals_edges() {
    let r = Rect::new(10, 10, 45, 90);
    let relation = |daily: i32, lifetime: i32| Relation {
        guid: 7,
        id: 1,
        daily,
        lifetime,
        friends: false,
        pink_heart: false,
        red_heart: true,
        star: false,
        family: false,
        ..Relation::default()
    };
    // The face: lifetime plus 100 over the strip's cell width, as the
    // original divides. With 40-pixel cells (the install's) 0 is the
    // middle face; with 4-pixel ones, the last.
    let strip = |cell: u32| {
        let mut moods = solid(cell * 5, 2, [0; 3]);
        for face in 0..5 {
            for x in 0..cell {
                let i = ((face * cell + x) * 4) as usize;
                moods.rgba[i..i + 3].copy_from_slice(&[10 * (face as u8 + 1); 3]);
            }
        }
        moods
    };
    for (cell, lifetime, face) in [(40, 0, 2), (40, -61, 0), (40, 60, 4), (4, 0, 4)] {
        let mut faces = Faces::default();
        faces.insert_moods(7, strip(cell));
        let mut frame = Frame::new(80, 120, [0; 3]);
        draw_relation(
            &mut frame,
            &Art::default(),
            &faces,
            r,
            &relation(0, lifetime),
            false,
            false,
        );
        let x = 10 + (45 - cell as i32) / 2;
        assert_eq!(
            frame.pixel(x, 10),
            Some([10 * (face + 1); 3]),
            "{cell} {lifetime}"
        );
    }
    // An empty bar still gets its dark line, a pixel left of the bar
    // (0x5287e9 asks only for room on the right); a full one none.
    let back = [5; 3];
    let mut frame = Frame::new(80, 120, back);
    let faces = Faces::default();
    draw_relation(
        &mut frame,
        &Art::default(),
        &faces,
        r,
        &relation(-97, 100),
        false,
        false,
    );
    let (green, red) = relation_colors(100, false);
    assert_eq!(frame.pixel(11, 10), Some([0; 3]));
    assert_eq!(frame.pixel(12, 10), Some(red));
    assert_eq!(frame.pixel(11, 14), Some(back));
    assert_eq!(frame.pixel(51, 14), Some(green));
    assert_eq!(frame.pixel(52, 14), Some(back));
    // A heart without the smiley's art goes where the install's
    // 9-wide smiley would put it.
    let mut art = Art::default();
    art.insert(id::RED_HEART, solid(9, 9, [2, 2, 2]));
    let mut frame = Frame::new(80, 120, [0; 3]);
    draw_relation(&mut frame, &art, &faces, r, &relation(0, 0), false, false);
    assert_eq!(frame.pixel(23, 18), Some([0; 3]));
    assert_eq!(frame.pixel(24, 18), Some([2; 3]));
}

#[test]
fn a_relationship_entry_shows_the_face_numbers_bars_and_icons() {
    // Five 4 by 6 faces, each its own color.
    let mut moods = solid(20, 6, [0; 3]);
    for face in 0..5u32 {
        for y in 0..6 {
            for x in 0..4 {
                let i = ((y * 20 + face * 4 + x) * 4) as usize;
                moods.rgba[i..i + 3].copy_from_slice(&[10 * (face as u8 + 1); 3]);
            }
        }
    }
    let mut faces = Faces::default();
    faces.insert_moods(7, moods);
    let mut art = Art::default();
    art.insert(id::FRIENDS_ICON, solid(9, 9, [1, 1, 1]));
    art.insert(id::RED_HEART, solid(9, 9, [2, 2, 2]));
    art.insert(id::PINK_HEART, solid(9, 9, [3, 3, 3]));
    let r = Rect::new(10, 10, 45, 90);
    let draw = |relation: &Relation, art: &Art| {
        let mut frame = Frame::new(80, 120, [0; 3]);
        draw_relation(&mut frame, art, &faces, r, relation, false, false);
        frame
    };
    let mut relation = Relation {
        guid: 7,
        id: 1,
        daily: 50,
        lifetime: 100,
        friends: true,
        pink_heart: true,
        red_heart: true,
        star: false,
        family: false,
        ..Relation::default()
    };
    // No font: no numbers, and the bars right under the face.
    let frame = draw(&relation, &art);
    // The face for 100 is the last, centred: x 30 to 33.
    assert_eq!(frame.pixel(30, 10), Some([50; 3]));
    assert_eq!(frame.pixel(29, 10), Some([0; 3]));
    let (green, red) = relation_colors(100, false);
    // The daily bar, 2 high at y 16 from x 12: 30 green, then red,
    // with the dark line on the last green pixel.
    assert_eq!(frame.pixel(12, 16), Some(green));
    assert_eq!(frame.pixel(40, 17), Some(green));
    assert_eq!(frame.pixel(41, 16), Some([0; 3]));
    assert_eq!(frame.pixel(42, 16), Some(red));
    assert_eq!(frame.pixel(51, 17), Some(red));
    assert_eq!(frame.pixel(52, 16), Some([0; 3]));
    assert_eq!(frame.pixel(12, 18), Some([0; 3]));
    // The lifetime bar, 4 high from y 20, all of it green.
    assert_eq!(frame.pixel(12, 20), Some(green));
    assert_eq!(frame.pixel(51, 23), Some(green));
    assert_eq!(frame.pixel(51, 24), Some([0; 3]));
    // The icons at y 16 + 8 - 2: the smiley, and the red heart 3 on.
    assert_eq!(frame.pixel(12, 22), Some([1; 3]));
    assert_eq!(frame.pixel(24, 22), Some([2; 3]));
    relation.red_heart = false;
    assert_eq!(draw(&relation, &art).pixel(24, 22), Some([3; 3]));
    // A font: the number over the face's last two rows, the bars
    // under it.
    let font = crate::font::tests::font();
    let fh = font.line_height;
    art.insert_font(RELATION_FONT, font);
    let frame = draw(&relation, &art);
    let back = rgb565(NUMBER_BACK);
    assert_eq!(frame.pixel(10, 14), Some(back));
    assert_eq!(frame.pixel(54, 14 + fh - 1), Some(back));
    assert_eq!(frame.pixel(30, 13), Some([50; 3]));
    assert_eq!(frame.pixel(12, 14 + fh), Some(green));
    assert_eq!(frame.pixel(40, 14 + fh + 8), Some(back));
    assert_eq!(frame.pixel(11, 14 + fh + 8), Some([0; 3]));
    // Far coordinates do not overflow.
    let mut frame = Frame::new(4, 4, [0; 3]);
    for at in [i32::MAX - 10, i32::MIN + 10] {
        draw_relation(
            &mut frame,
            &art,
            &faces,
            Rect::new(at, at, 45, 90),
            &relation,
            true,
            false,
        );
    }
}

#[test]
fn the_sign_of_the_zodiac_goes_at_the_panels_bottom_left() {
    let mut art = Art::default();
    art.insert_font(ZODIAC_FONT, crate::font::tests::font());
    let line = art.font(ZODIAC_FONT).unwrap().line_height;
    // "Aries": only its `A` is in the test font, drawn a pixel in
    // (its bearing) from 5 in, at 100 - line - 5 down.
    let mut frame = Frame::new(40, 110, [0; 3]);
    draw_zodiac(
        &mut frame,
        &art,
        Rect::new(0, 0, 280, 100),
        1,
        Pointer::default(),
    );
    let top = 100 - line - 5;
    assert_eq!(frame.pixel(6, top), Some(LABEL));
    assert_eq!(frame.pixel(5, top), Some([0; 3]));
    assert_eq!(frame.pixel(6, top - 1), Some([0; 3]));
    // Without the font nothing is drawn, and far places do not
    // overflow.
    let mut frame = Frame::new(4, 4, [0; 3]);
    draw_zodiac(
        &mut frame,
        &Art::default(),
        Rect::new(0, 0, 280, 100),
        1,
        Pointer::default(),
    );
    assert!(frame.rgb().iter().all(|p| *p == [0; 3]));
    for at in [i32::MAX - 2, i32::MIN + 2] {
        draw_zodiac(
            &mut frame,
            &art,
            Rect::new(at, at, 280, 100),
            12,
            Pointer::default(),
        );
    }
}

#[test]
fn pressing_the_sign_opens_its_balloon_over_the_panel() {
    let mut s = snapshot();
    s.residents[0].zodiac = Some(1);
    let mut controls = Controls {
        expanded: true,
        panel: Some(Panel::Personality),
        ..Controls::default()
    };
    let mut art = Art::default();
    // A font whose box measure is a pixel wider than its advances.
    art.insert_font(ZODIAC_FONT, crate::font::tests::hanging_font_plus(3));
    let line = art.font(ZODIAC_FONT).unwrap().line_height;
    let texts = Texts::signs(&[], &[], &[]);
    // Before fit the sign cannot be pressed; after, its name can.
    let mut items = layout([800, 600], &s, &controls);
    let bottom_left = [525, 600 - 5 - line];
    assert_eq!(press(&items, bottom_left), None);
    fit(&mut items, &art, &texts, &Faces::default());
    let sign = items
        .iter()
        .find(|i| matches!(i.kind, Kind::Sign { .. }))
        .unwrap();
    // Only the test font's `A` has width; the press area takes the box
    // measure (`+0x68`, 0x51cdb7), a pixel past the advances.
    let font = art.font(ZODIAC_FONT).unwrap();
    let width = font.box_width("Aries");
    assert_eq!(width, font.width("Aries") + 1);
    assert_eq!(sign.rect, Rect::new(525, 600 - 5 - line, width, line));
    let command = press(&items, bottom_left).unwrap();
    assert_eq!(command, Command::Help(Help::Sign(1)));
    assert!(!command.changes_simulation());

    // Open, the balloon is the last item, flush right on the strip.
    controls.apply(&command);
    assert_eq!(controls.help, Some(Help::Sign(1)));
    let mut items = layout([800, 600], &s, &controls);
    fit(&mut items, &art, &texts, &Faces::default());
    let last = items.last().unwrap();
    assert!(matches!(last.kind, Kind::Balloon(_)));
    assert_eq!(last.rect, Rect::new(241, 373, 559, 127));
    // It takes no press or move over the lot (the lot view's), and asks
    // for nothing.
    assert!(on_balloon(&items, [300, 400]));
    assert!(!covers(&items, [300, 400]));
    assert_eq!(press(&items, [300, 400]), None);
    draw(
        &mut Frame::new(800, 600, [0; 3]),
        &art,
        &Faces::default(),
        &items,
        &controls,
    );

    // Another panel closes it; so does pressing the sign again.
    let mut other = controls;
    other.apply(&Command::OpenPanel(Panel::Needs));
    assert_eq!(other.help, None);
    let mut same = controls;
    same.apply(&Command::OpenPanel(Panel::Personality));
    assert_eq!(same.help, Some(Help::Sign(1)));
    let mut again = controls;
    again.apply(&command);
    assert_eq!(again.help, None);
    // Even another Sim's sign: the panel has one balloon (0x51c025).
    let mut again = controls;
    again.apply(&Command::Help(Help::Sign(4)));
    assert_eq!(again.help, None);
    again.apply(&Command::Help(Help::Sign(4)));
    assert_eq!(again.help, Some(Help::Sign(4)));
    let mut closed = controls;
    closed.apply(&Command::TogglePanel);
    assert_eq!(closed.help, None);
    // A sign outside 1 to 12 does nothing, open or not.
    for sign in [0, 13] {
        let mut odd = controls;
        odd.apply(&Command::Help(Help::Sign(sign)));
        assert_eq!(odd.help, Some(Help::Sign(1)));
        odd.help = None;
        odd.apply(&Command::Help(Help::Sign(sign)));
        assert_eq!(odd.help, None);
    }
    // With another panel showing, no balloon is laid out.
    let mut elsewhere = controls;
    elsewhere.panel = Some(Panel::Needs);
    let items = layout([800, 600], &s, &elsewhere);
    assert!(!items.iter().any(|i| matches!(i.kind, Kind::Help { .. })));
}

/// The colours of the pixels inked in `rows` left of `right`, past the
/// bars' own colours (1 and 2) and the black background.
fn ink_colours(frame: &Frame, rows: std::ops::Range<i32>, right: i32) -> Vec<[u8; 3]> {
    let mut colours = Vec::new();
    for y in rows {
        for x in 0..right {
            let Some(p) = frame.pixel(x, y) else { continue };
            if ![[0; 3], [1; 3], [2; 3]].contains(&p) && !colours.contains(&p) {
                colours.push(p);
            }
        }
    }
    colours
}

#[test]
fn a_text_gadget_is_cyan_while_pressed_and_white_while_hovered() {
    use crate::dialog::{BUTTON_HOVER, BUTTON_SELECTED};
    // 0x5e3b40 for a 4-state, type-0 gadget: pressed (+0xe0) 1, else
    // hovered (+0x169) 2, else 0; the table gives cyan, white, 0xc679.
    let r = Rect::new(10, 10, 20, 8);
    let p = |at, down| Pointer { at, down };
    assert_eq!(label_colour(r, p(None, None)), LABEL);
    assert_eq!(label_colour(r, p(Some([9, 10]), None)), LABEL);
    assert_eq!(label_colour(r, p(Some([10, 10]), None)), BUTTON_HOVER);
    assert_eq!(label_colour(r, p(Some([29, 17]), None)), BUTTON_HOVER);
    assert_eq!(label_colour(r, p(Some([30, 17]), None)), LABEL);
    // Down on it and over it: pressed. Dragged off: neither (0x5e475c
    // unpresses it and clears the hover).
    assert_eq!(
        label_colour(r, p(Some([20, 12]), Some([10, 10]))),
        BUTTON_SELECTED
    );
    assert_eq!(label_colour(r, p(Some([40, 12]), Some([10, 10]))), LABEL);
    // Down on another gadget, which has the mouse: no hover here.
    assert_eq!(label_colour(r, p(Some([20, 12]), Some([0, 0]))), LABEL);
}

#[test]
fn the_personality_rows_zodiac_and_house_labels_follow_the_pointer() {
    use crate::dialog::{BUTTON_HOVER, BUTTON_SELECTED};
    // The hanging font inks "Outgoing" (row 1, its `g`) and "Active"
    // (row 2, its `A`); the rows are 8 high (the bar) from 8 + 18 n and
    // end at 202, the bar's gadget included.
    let mut art = Art::default();
    art.insert_font(TRAIT_FONT, crate::font::tests::hanging_font());
    let bar = |rgb: [u8; 3]| Image {
        width: 40,
        height: 8,
        rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(40 * 8),
    };
    art.insert(id::TRAIT_EMPTY, bar([1, 1, 1]));
    art.insert(id::TRAIT_FULL, bar([2, 2, 2]));
    let panel = Rect::new(0, 0, 220, 100);
    let draw = |pointer| {
        let mut frame = Frame::new(220, 110, [0; 3]);
        draw_personality(&mut frame, &art, panel, &[0; 5], false, pointer, US_ENGLISH);
        let row = |n: i32| ink_colours(&frame, 8 + 18 * n..16 + 18 * n, 158);
        (row(1), row(2))
    };
    assert_eq!(draw(Pointer::default()), (vec![LABEL], vec![LABEL]));
    // The row's hit test is its text box (0x521749..0x521785): the
    // widest label's measure plus 3, ending at 202 - 3 - 40 - 3 = 156,
    // the row high from where the text goes, (8 - 2) / 2 = 3 below the
    // row's top 26 (0x521508). Over row 1's label box, at its last
    // column and its top row.
    let over = Some([155, 29]);
    let hovered = Pointer {
        at: over,
        down: None,
    };
    assert_eq!(draw(hovered), (vec![BUTTON_HOVER], vec![LABEL]));
    let pressed = Pointer {
        at: over,
        down: Some([150, 30]),
    };
    assert_eq!(draw(pressed), (vec![BUTTON_SELECTED], vec![LABEL]));
    // Past the text box (the bar and the row's end), above it, or
    // between rows, nothing is hovered.
    for at in [[156, 29], [180, 29], [201, 29], [150, 28], [150, 40]] {
        let pointer = Pointer {
            at: Some(at),
            down: None,
        };
        assert_eq!(draw(pointer), (vec![LABEL], vec![LABEL]), "{at:?}");
    }

    // The sign: a box from (5, 100 - line - 5), "Aries"'s measure wide
    // and the line high.
    let mut art = Art::default();
    art.insert_font(ZODIAC_FONT, crate::font::tests::font());
    let font = art.font(ZODIAC_FONT).unwrap();
    let (line, measure) = (font.line_height, font.box_width("Aries"));
    let top = 100 - line - 5;
    let sign = |at, down| {
        let mut frame = Frame::new(40, 110, [0; 3]);
        draw_zodiac(&mut frame, &art, panel, 1, Pointer { at, down });
        frame.pixel(6, top).unwrap()
    };
    assert_eq!(sign(Some([5, top]), None), BUTTON_HOVER);
    assert_eq!(
        sign(Some([4 + measure, top + line - 1]), None),
        BUTTON_HOVER
    );
    assert_eq!(sign(Some([5 + measure, top]), None), LABEL);
    assert_eq!(sign(Some([5, top]), Some([5, top])), BUTTON_SELECTED);

    // A house rating's label: its measure wide, its right end 3 left of
    // the bar at 157, the line high from the rating's top (Furnishings:
    // 25, its `g`).
    let mut art = Art::default();
    art.insert_font(HOUSE_FONT, crate::font::tests::hanging_font());
    art.insert(id::RATING_EMPTY, bar([1, 1, 1]));
    art.insert(id::TRAIT_FULL, bar([2, 2, 2]));
    let font = art.font(HOUSE_FONT).unwrap();
    let left = 157 - 3 - font.box_width("Furnishings");
    let s = snapshot();
    let house = |at, down| {
        let mut frame = Frame::new(220, 110, [0; 3]);
        draw_house(&mut frame, &art, panel, &s.house, Pointer { at, down });
        ink_colours(&frame, 25..25 + font.line_height, 157)
    };
    assert_eq!(house(None, None), vec![LABEL]);
    assert_eq!(house(Some([left, 25]), None), vec![BUTTON_HOVER]);
    assert_eq!(house(Some([left - 1, 25]), None), vec![LABEL]);
    assert_eq!(
        house(Some([left, 25]), Some([153, 25])),
        vec![BUTTON_SELECTED]
    );
}

#[test]
fn personality_labels_go_three_pixels_higher_in_language_0x13() {
    // 0x5213aa..0x5213b9: language 0x13 takes 3 off the text box's top
    // and bottom; every other language leaves it.
    for language in 0..=u8::MAX {
        let lift = if language == 0x13 { 3 } else { 0 };
        assert_eq!(personality_lift(language), lift, "{language:#x}");
    }
    // The `g` of "Outgoing" first inks row 8 + 18 + 3 + 2 in US English
    // (see above), 3 higher in 0x13; the bars and the rows' hover do
    // not move.
    let mut art = Art::default();
    art.insert_font(TRAIT_FONT, crate::font::tests::hanging_font());
    let bar = |rgb: [u8; 3]| Image {
        width: 40,
        height: 8,
        rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(40 * 8),
    };
    art.insert(id::TRAIT_EMPTY, bar([1, 1, 1]));
    art.insert(id::TRAIT_FULL, bar([2, 2, 2]));
    let draw = |language, pointer| {
        let mut frame = Frame::new(220, 110, [0; 3]);
        let panel = Rect::new(0, 0, 220, 100);
        draw_personality(&mut frame, &art, panel, &[0; 5], false, pointer, language);
        frame
    };
    let first = |frame: &Frame, colour| {
        (0..110)
            .find(|&y| (0..220).any(|x| frame.pixel(x, y) == Some(colour)))
            .expect("the `g` is drawn")
    };
    let english = draw(US_ENGLISH, Pointer::default());
    let lifted = draw(0x13, Pointer::default());
    assert_eq!(first(&english, LABEL), 8 + 18 + 3 + 2);
    assert_eq!(first(&lifted, LABEL), 8 + 18 + 2);
    // The bars, from 159, are where they were.
    for y in 0..110 {
        for x in 159..220 {
            assert_eq!(english.pixel(x, y), lifted.pixel(x, y), "({x}, {y})");
        }
    }
    assert_eq!(english.pixel(159, 26), Some([1, 1, 1]));
    // Row 1's hit box still starts at 29: the lift moves only the
    // paint's text box.
    let hovered = Pointer {
        at: Some([155, 29]),
        down: None,
    };
    let frame = draw(0x13, hovered);
    assert_eq!(
        first(&frame, crate::dialog::BUTTON_HOVER),
        8 + 18 + 2,
        "row 1 hovered"
    );
}

#[test]
fn the_panel_draws_personality_labels_in_the_controls_language() {
    // `hud::draw` hands `Controls::language` to the personality rows: US
    // English by default, the labels 3 higher in language 0x13
    // (0x5213aa..0x5213b9), and the bars where they were.
    assert_eq!(Controls::default().language, US_ENGLISH);
    let mut art = Art::default();
    art.insert_font(TRAIT_FONT, crate::font::tests::hanging_font());
    let bar = |rgb: [u8; 3]| Image {
        width: 40,
        height: 8,
        rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(40 * 8),
    };
    art.insert(id::TRAIT_EMPTY, bar([1, 1, 1]));
    art.insert(id::TRAIT_FULL, bar([2, 2, 2]));
    let items = [Item {
        rect: Rect::new(0, 0, 220, 100),
        kind: Kind::Personality {
            traits: [0; 5],
            zodiac: None,
            pet: false,
        },
        command: None,
    }];
    let draw = |controls: &Controls| {
        let mut frame = Frame::new(220, 110, [0; 3]);
        crate::hud::draw(&mut frame, &art, &Faces::default(), &items, controls);
        frame
    };
    let first = |frame: &Frame| {
        (0..110)
            .find(|&y| (0..220).any(|x| frame.pixel(x, y) == Some(LABEL)))
            .expect("the `g` is drawn")
    };
    let english = draw(&Controls::default());
    let lifted = draw(&Controls {
        language: 0x13,
        ..Controls::default()
    });
    assert_eq!(first(&english), 8 + 18 + 3 + 2);
    assert_eq!(first(&lifted), 8 + 18 + 2);
    for y in 0..110 {
        for x in 159..220 {
            assert_eq!(english.pixel(x, y), lifted.pixel(x, y), "({x}, {y})");
        }
    }
    // Another language lifts nothing: the frame is US English's.
    let other = draw(&Controls {
        language: 0x12,
        ..Controls::default()
    });
    assert!(
        (0..110).all(|y| (0..220).all(|x| other.pixel(x, y) == english.pixel(x, y))),
        "language 0x12 draws as US English"
    );
}
