//! The needs and mood meters, and drawing the laid-out panel.

use super::*;

/// The needs in the panel's order, left column first, with their motive
/// numbers (`crates/sims-sim/src/motives.rs`). The order is the
/// original's screen.
pub const NEEDS: [(&str, usize); 8] = [
    ("Hunger", 7),
    ("Energy", 5),
    ("Comfort", 6),
    ("Fun", 15),
    ("Hygiene", 8),
    ("Social", 14),
    ("Bladder", 9),
    ("Room", 13),
];

/// The mood gauge's bars (0x51b366): the mood, rounded, becomes -5 to 5
/// bars, green rising from the middle or red falling from it. The scale
/// is the original's float constant (0x3d6028c2, about 0.0547), read by
/// the old prototype (legacy-final:crates/sims-app/src/original_hud.rs).
pub(super) fn mood_bars(items: &mut Vec<Item>, gadget: Rect, mood: f32) {
    let Some(n) = mood_segments(mood) else {
        return;
    };
    let bars = |id: i32, source: Rect, y: i32| Item {
        rect: Rect::new(gadget.x + 12, gadget.y + y, source.width, source.height),
        kind: Kind::Bars { id, source },
        command: None,
    };
    if n > 0 {
        let top = 25 - n * 5;
        items.push(bars(
            id::GREEN_BARS,
            Rect::new(0, top, 27, 25 - top),
            3 + top,
        ));
    } else if n < 0 {
        items.push(bars(id::RED_BARS, Rect::new(0, 0, 27, -n * 5), 73));
    } else {
        items.push(bars(id::GREEN_BARS, Rect::new(0, 23, 27, 2), 26));
        items.push(bars(id::RED_BARS, Rect::new(0, 0, 27, 2), 73));
    }
}

/// The number of mood bars, -5 to 5, or None for a mood that is not a
/// number.
pub fn mood_segments(mood: f32) -> Option<i32> {
    let mood = f64::from(mood).round();
    if !mood.is_finite() {
        return None;
    }
    let scale = f64::from(f32::from_bits(0x3d60_28c2));
    Some(((mood + 100.) * scale - 5.).round().clamp(-5., 5.) as i32)
}

/// A motive meter's look (`0x513c39` -> `0x5138a2` -> `0x5137e2`, drawn by
/// `0x513585..0x513795`). The filled part is `width` of 60 pixels; its color
/// runs from grey to green with the value, and the rest from red to grey.
pub(super) fn meter(value: f32) -> (i32, [u8; 3], [u8; 3]) {
    let value = needs_history::meter_value(value);
    let mix = |end: [u8; 3], t: f64| {
        let step = (t * 255. + 0.5).trunc() as u8;
        let factor = f64::from(step) * f64::from(1.0f32 / 255.);
        let start = [64., 93., 95.];
        std::array::from_fn(|i| {
            (start[i] + (f64::from(end[i]) - start[i]) * factor + 0.5).trunc() as u8
        })
    };
    let factor = f64::from(value + 50) * f64::from(0.01f32);
    let width = ((f64::from(value + 100) * f64::from(0.3f32) + 0.5).trunc() as i32).min(60);
    // `0x5138dd` and `0x513927` pass `f32` (`fstp dword ptr [esp]`) to `0x5137e2`.
    let left_t = f64::from((factor.clamp(0., 1.)) as f32);
    let right_t = f64::from((1. - factor.clamp(0., 1.)) as f32);
    (width, mix([0, 202, 57], left_t), mix([209, 0, 0], right_t))
}

/// Draws the panel into `frame` without object catalog thumbnails. Pieces
/// whose art is missing are left out.
pub fn draw(frame: &mut Frame, art: &Art, faces: &Faces, items: &[Item], controls: &Controls) {
    draw_with_thumbnails(frame, art, faces, None, items, controls);
}

/// Draws the panel into `frame`, using `thumbnails` (when provided) for
/// object picture slots inside help balloons. Pieces whose art is missing
/// are left out.
pub fn draw_with_thumbnails(
    frame: &mut Frame,
    art: &Art,
    faces: &Faces,
    thumbnails: Option<&Thumbnails>,
    items: &[Item],
    controls: &Controls,
) {
    // The person the relationship balloon shows, before or after `fit`.
    let open_relation = items.iter().find_map(|i| match &i.kind {
        Kind::RelationHelp { relation, .. } => Some(relation.guid),
        Kind::Balloon(balloon) => balloon.relation,
        _ => None,
    });
    // A personality row or house label is pressed while its balloon is
    // open (`latch_colour`). A balloon `fit` could not lay out, for want
    // of its text, stays an unfitted item and shows nothing, so its label
    // is not pressed either. The host may draw the items without the
    // laid-out balloon while it fades, so a missing `Kind::Balloon` does
    // not count.
    let unshown = |help: Help| {
        items.iter().any(|i| match &i.kind {
            Kind::TraitHelp { index, .. } => help == Help::Trait(*index),
            Kind::Help { help: h, .. } => *h == help,
            _ => false,
        })
    };
    let open_trait = match controls.help {
        Some(help @ Help::Trait(index)) if !unshown(help) => Some(index),
        _ => None,
    };
    let open_house = match controls.help {
        Some(help @ Help::House(index)) if !unshown(help) => Some(index),
        _ => None,
    };
    for item in items {
        let r = item.rect;
        match &item.kind {
            Kind::Image(id) => {
                if let Some(image) = art.image(*id) {
                    frame.draw_all(image, [r.x, r.y]);
                }
            }
            Kind::Stretched(id) => {
                if let Some(image) = art.image(*id) {
                    let w = i32::try_from(image.width).unwrap_or(0);
                    let h = i32::try_from(image.height).unwrap_or(0);
                    if *id == id::STRIP && r.width > w && w > 16 {
                        // `PanelBack.bmp` (`804×100`) ends with an 8 px dark
                        // right bezel (`796..804`). On viewports wider than
                        // 1024 px (`r.width > 804`), repeat an interior navy
                        // column (`w - 16`) across the extension and place the
                        // right bezel at the viewport's right edge so no dark
                        // vertical band appears at `x = 1024`. Widths <= 1024
                        // take the `else` branch and stay 100% bit-exact.
                        const RIGHT_BEZEL: i32 = 8;
                        let body_w = w - RIGHT_BEZEL;
                        frame.draw(image, Rect::new(0, 0, body_w, h), [r.x, r.y]);
                        let left = i64::from(r.x);
                        let fill_col = w - 16;
                        let start = i64::from(body_w).max(-left);
                        let end =
                            i64::from(r.width - RIGHT_BEZEL).min(i64::from(frame.width()) - left);
                        for x in start..end {
                            frame.draw(
                                image,
                                Rect::new(fill_col, 0, 1, h),
                                [(left + x) as i32, r.y],
                            );
                        }
                        frame.draw(
                            image,
                            Rect::new(body_w, 0, RIGHT_BEZEL, h),
                            [r.x.saturating_add(r.width - RIGHT_BEZEL), r.y],
                        );
                    } else {
                        frame.draw(image, Rect::new(0, 0, w.min(r.width), h), [r.x, r.y]);
                        // The last column repeated across the part of the
                        // item that is inside the frame.
                        let left = i64::from(r.x);
                        let start = i64::from(w).max(-left);
                        let end = i64::from(r.width).min(i64::from(frame.width()) - left);
                        for x in start..end {
                            frame.draw(image, Rect::new(w - 1, 0, 1, h), [(left + x) as i32, r.y]);
                        }
                    }
                }
            }
            Kind::Button {
                id,
                cells,
                selected,
            } => {
                let hover = controls.pointer.is_some_and(|[x, y]| r.contains(x, y));
                let pressed = hover
                    && controls
                        .pressed_options_action
                        .is_some_and(|action| item.command == Some(Command::OptionsAction(action)));
                let cell = if *selected || pressed {
                    Cell::Selected
                } else if item.command.is_none() {
                    Cell::Disabled
                } else if hover {
                    Cell::Hover
                } else {
                    Cell::Normal
                };
                if let Some(image) = art.cell(*id, *cells, cell as u32) {
                    frame.draw_all(&image, [r.x, r.y]);
                }
            }
            Kind::Toggle { id, checked } => {
                let hover = controls.pointer.is_some_and(|[x, y]| r.contains(x, y));
                options::draw_toggle(frame, art, r, *id, *checked, item.command.is_some(), hover);
            }
            Kind::Slider { value, .. } => {
                options::draw_slider(frame, art, r, *value);
            }
            Kind::Cell { id, cells, cell } => {
                if let Some(image) = art.cell(*id, *cells, *cell) {
                    frame.draw_all(&image, [r.x, r.y]);
                }
            }
            Kind::Friends(count) => {
                if let Some(font) = art.font(10) {
                    let money_width = font.width("$9,999,999");
                    let right = r.x.saturating_add(r.width).saturating_sub(money_width);
                    let text = count.to_string();
                    let x = right.saturating_sub(font.width(&text));
                    font.draw(frame, &text, [x, r.y], GREEN);
                }
            }
            Kind::Pause { paused, lit } => {
                if let Some(image) = art.image(id::PAUSE) {
                    // 0x5e3b40..0x5e3c3e (4-column cGZWinBtn): disabled -> 3,
                    // selected -> 1, hovered -> 2, normal -> 0.
                    // 0x5e4b0f draws src_x = col * 15, src_y = row * 15.
                    let hover = controls.pointer.is_some_and(|[x, y]| r.contains(x, y));
                    let cell = if item.command.is_none() {
                        Cell::Disabled
                    } else if *paused {
                        Cell::Selected
                    } else if hover {
                        Cell::Hover
                    } else {
                        Cell::Normal
                    };
                    let col = (cell as i32) * 15;
                    let row = if *lit { 15 } else { 0 };
                    frame.draw(image, Rect::new(col, row, 15, 15), [r.x, r.y]);
                }
            }
            Kind::Portrait {
                guid,
                selected,
                badge,
            } => {
                let cell = if *selected {
                    Cell::Selected
                } else {
                    Cell::Normal
                };
                if let Some(portrait) = faces.portrait(art, *guid, cell as u32) {
                    frame.draw_all(&portrait, [r.x, r.y]);
                }
                draw_portrait_badge(frame, art, *badge, r);
            }
            Kind::Bars { id, source } => {
                if let Some(image) = art.image(*id) {
                    frame.draw(image, *source, [r.x, r.y]);
                }
            }
            Kind::Text {
                text,
                size,
                rgb,
                align,
            } => {
                if let Some(font) = art.font(*size) {
                    let (x, width, w) = (
                        i64::from(r.x),
                        i64::from(r.width),
                        i64::from(font.width(text)),
                    );
                    let x = match align {
                        Align::Left => x,
                        // Odd space is split with the extra pixel on the
                        // left, as the original's labels are.
                        Align::Center => x + (width - w + 1).div_euclid(2),
                        // Signed truncation toward zero, as the cluster
                        // clock centers (`0x539f3e..0x539f43`).
                        Align::CenterTrunc => x + (width - w) / 2,
                        Align::Right => x + width - w,
                    };
                    let x = x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                    font.draw(frame, text, [x, r.y], *rgb);
                }
            }
            Kind::Personality {
                traits,
                zodiac,
                pet,
            } => {
                let pointer = Pointer::of(controls);
                let open = open_trait;
                draw_personality(
                    frame,
                    art,
                    r,
                    traits,
                    *pet,
                    pointer,
                    controls.language,
                    open,
                );
                if let Some(sign) = zodiac {
                    draw_zodiac(frame, art, r, *sign, pointer);
                }
            }
            Kind::Skills { skills, needs } => {
                let layout = job_layout(r, controls.language);
                draw_skills(frame, art, r, skills, needs, &layout);
            }
            Kind::PetSkills { kind, skills } => draw_pet_skills(frame, art, r, *kind, skills),
            Kind::ReportCard { grade } => draw_report_card(frame, art, r, grade),
            Kind::Fame {
                fame_level,
                fame_title,
                skills,
                needs,
                friends_text,
            } => draw_fame(
                frame,
                art,
                r,
                controls.pointer,
                *fame_level,
                fame_title,
                skills,
                needs,
                friends_text,
            ),
            Kind::Work {
                work,
                performance,
                family_friends,
            } => draw_work(
                frame,
                art,
                r,
                work,
                *performance,
                *family_friends,
                controls.performance_lit,
                &job_layout(r, controls.language),
            ),
            Kind::Relation { relation, lit } => {
                // The entry stays pressed while the balloon shows its
                // person (0x51c09c..0x51c0c0), wherever its slot moved.
                let open = *lit && open_relation == Some(relation.guid);
                draw_relation(frame, art, faces, r, relation, *lit, open);
            }
            Kind::Interest {
                icon_id,
                points,
                label,
            } => draw_interest(frame, art, r, *icon_id, *points, label),
            Kind::InventoryItem { entry, selected } => {
                let hovered = controls.pointer.is_some_and(|[x, y]| r.contains(x, y));
                draw_inventory_item(frame, art, thumbnails, r, entry, *selected, hovered);
            }
            Kind::House { house } => {
                draw_house(frame, art, r, house, Pointer::of(controls), open_house);
            }
            Kind::Needs { .. }
            | Kind::ReportCardButton { .. }
            | Kind::Area
            | Kind::JobGadget { .. }
            | Kind::Sign { .. }
            | Kind::TraitLabel { .. }
            | Kind::HouseLabel { .. }
            | Kind::Help { .. }
            | Kind::JobHelp { .. }
            | Kind::TraitHelp { .. }
            | Kind::RelationHelp { .. } => {}
            Kind::Balloon(b) => balloon::draw_with_thumbnails(frame, art, thumbnails, b),
            Kind::OptionsBalloon(b) => options::draw_balloon(frame, art, b),
            Kind::OptionsTooltip(tip) => options::draw_tooltip(frame, art, r, tip),
            Kind::Trend(arrows) => {
                for ([x, y], rgb) in arrows.pixels([r.x, r.y]) {
                    let [_, red, green, blue] = rgb.to_be_bytes();
                    frame.fill(Rect::new(x, y, 1, 1), [red, green, blue]);
                }
            }
            Kind::Meter(value) => {
                let (width, left, right) = meter(*value);
                frame.fill(r, right);
                frame.fill(r.with_size(width, r.height), left);
                // 0x51376e draws the divider only with two pixels left.
                if width > 0 && 60 - width > 1 {
                    let x = r.x.saturating_add(width - 1);
                    frame.fill(Rect::new(x, r.y, 1, r.height), [0, 0, 0]);
                }
            }
        }
    }
}
