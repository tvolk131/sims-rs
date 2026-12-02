//! Buy mode: moving and selling, refunds and surface slots.

use super::*;

/// Strict 1,200-update replay of Track 2's Complete Collection 1.91
/// `goth-buy-move-sell-20261121` recording on its exact drawn-frame schedule
/// (`0,1,2,3+30`, verified across all 432 `watch.jsonl` rows):
/// - Live updates `1..=93` (`tick 88445..=88537`, `funds=2542`, `n_obj=345`);
/// - `F2` -> Buy Mode (`g[19]=2`) at `u=94` (partial passes `94..=903`);
/// - Seating `(258, 524)` -> Werkbunnst Chair `(437, 523)` -> hover `(480, 380)`
///   creating chair `260` + cursor `261` at `[584, 472, 1]` (`dir=2`) at `u=304`;
/// - Buy chair `260` (`$80`, `funds=2462`) at `u=454` with repeat `261`/`263`;
/// - `Escape` cancels repeat preview at `u=484` (`n_obj=346`, `260.data[26]=0`);
/// - Click `(480, 365)` picks up chair `260` at `u=544` (`cursor 261.dir=2`);
/// - Move `(550, 380)` with native grab offset -> `[632, 440, 1]` at `u=574`;
/// - `.` rotates chair `260` to `dir=4` (`cursor 261.dir=2`) at `u=604`;
/// - Click `(550, 380)` drops chair `260` at `[632, 440, 1]` `dir=4` at `u=694`;
/// - Click `(432, 230)` picks up 2-tile porch bench `173`/`174` at `u=784`
///   (showing the STR# 136 Sell Prompt for `"Parque Fresco del Aire Bench"` /
///   `"$250"`);
/// - `Delete` sells bench `173`/`174` at `u=844` (`funds=2712`, `+250`);
/// - `F1` -> Live Mode (`g[19]=0`) at `u=904` (`tick=88538`, purging `173`/`174`
///   and spawning chair helper `261`, `n_obj=345`);
/// - Live updates `904..=1200` (`tick=88834`, `lot_rng=1_819_397_574`,
///   `global_rng=270_289_136`, Mortimer `21` autonomously sitting in chair
///   `260`'s helper `261` with action `(1, 261, 4102)` at `u=1144` and `u=1200`).
#[test]
fn buy_mode_move_and_sell_replays_recorded_goth_session() {
    use sims_ui::command::Mode;
    let Some(install) = install() else {
        return;
    };
    let frames = Frames::parse("0,1,2,3+30").expect("a schedule");
    let schedule = frames.clone();
    let mut game = Game::open(&Options {
        frames,
        ..options(install)
    })
    .expect("the Goth house opens");
    game.resize([800, 600]);
    game.render();

    // Live Mode updates 1..=93 (`tick=88537`, `funds=2542`, `n_obj=345`).
    run_to(&mut game, &schedule, 93);
    assert_eq!(game.lot().world().ticks, 88_537);
    assert_eq!(game.lot().world().globals[19], 0);
    assert_eq!(game.lot().world().budget.funds, 2542);
    assert_eq!(game.lot().world().lot_rng.state(), 2_189_872_521);
    assert_eq!(game.lot().world().global_rng.state(), 270_289_136);
    assert_eq!(game.lot().world().objects.len(), 345);
    assert!(game.lot().world().objects.contains_key(&173));
    assert!(game.lot().world().objects.contains_key(&174));

    // F2 -> Buy Mode before u=94 (partial pass: tick stays 88537, g[19]=2).
    game.set_mode(Mode::Buy);
    assert_eq!(game.lot().world().globals[19], 2);
    run_to(&mut game, &schedule, 94);
    assert_eq!(game.lot().world().ticks, 88_537);
    assert_eq!(game.lot().world().globals[19], 2);

    // Click Seating (258, 524) and Werkbunnst Chair (437, 523).
    run_to(&mut game, &schedule, 184);
    game.press([258, 524]);
    game.release([258, 524]);
    run_to(&mut game, &schedule, 274);
    game.press([437, 523]);
    game.release([437, 523]);
    assert_eq!(game.buy_selected(), Some(0x26bf_bb29));

    // Popup card carries formatted STR# 160 ratings (`Comfort: 2`), dynamically
    // expands past 127 px (`0x50845d`), and renders the rating pixels visibly.
    let popup = game
        .buy_layout()
        .popup
        .as_ref()
        .expect("selected chair popup")
        .clone();
    assert!(
        popup.ratings.iter().any(|r| r == "Comfort: 2"),
        "expected Comfort: 2 on Werkbunnst Chair popup, got {:?}",
        popup.ratings
    );
    assert!(
        popup.rect.height > 127,
        "popup card must grow past 127 px to fit description + Comfort: 2, got height {}",
        popup.rect.height
    );
    let canvas = game.render();
    let rating_band_top = (popup.rect.y + popup.rect.height - 28).max(popup.rect.y);
    let rating_band_bottom = popup.rect.y + popup.rect.height;
    let rating_pixels = (rating_band_top..rating_band_bottom)
        .flat_map(|y| (popup.rect.x + 178..popup.rect.x + popup.rect.width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, b] = canvas.pixel_rgb(x as usize, y as usize);
            r > 120 && g > 110 && r > b
        })
        .count();
    assert!(
        rating_pixels > 20,
        "expected visible Comfort: 2 rating pixels in bottom band of popup, got {rating_pixels}"
    );

    // Move onto lawn at recorded (480, 380) before u=304 -> creates chair 260
    // + cursor 261 at [584, 472, 1], facing 2 (`n_obj=347`).
    run_to(&mut game, &schedule, 303);
    let buy_spot = recorded([480, 380]);
    game.hover(buy_spot);
    run_to(&mut game, &schedule, 304);
    let chair_id = game.buy_cursor().expect("chair cursor").held;
    assert_eq!(chair_id, 260);
    assert_eq!(game.lot().world().objects.len(), 347);
    assert_eq!(
        game.lot().world().objects[&chair_id].position,
        [584, 472, 1]
    );
    assert_eq!(game.lot().world().objects[&chair_id].data[1], 2);

    // Place chair 260 at recorded (480, 380) before u=454 (`funds=2462`,
    // `n_obj=348` with repeat chair 261 + cursor 263).
    run_to(&mut game, &schedule, 453);
    game.press(buy_spot);
    game.release(buy_spot);
    run_to(&mut game, &schedule, 454);
    assert_eq!(game.lot().world().budget.funds, 2462);
    assert_eq!(game.lot().world().globals[13], 2462);
    assert_eq!(game.lot().world().objects.len(), 348);

    // Escape cancels repeat preview before u=484 (`n_obj=346`, `260.data[26]=0`).
    run_to(&mut game, &schedule, 483);
    assert!(game.cancel_buy());
    run_to(&mut game, &schedule, 484);
    assert!(game.buy_cursor().is_none());
    assert_eq!(game.lot().world().objects.len(), 346);
    assert_eq!(game.lot().world().objects[&chair_id].data[26], 0);
    game.render();

    // Click (480, 365) (backrest of chair 260) before u=544: Hand Tool picks up
    // chair 260 with click-to-pick-up (`n_obj=347`, cursor 261 dir=2).
    run_to(&mut game, &schedule, 543);
    let pickup_chair = recorded([480, 365]);
    assert_eq!(game.under(pickup_chair), Some(chair_id));
    game.press(pickup_chair);
    game.release(pickup_chair);
    run_to(&mut game, &schedule, 544);
    let picked = game
        .buy_cursor()
        .expect("chair stays attached after click-to-pick-up")
        .clone();
    assert!(picked.is_existing());
    assert_eq!(picked.held, 260);
    assert_eq!(picked.cursor, 261);
    assert_eq!(game.lot().world().objects.len(), 347);
    assert_eq!(
        game.lot().world().objects[&chair_id].position,
        [584, 472, 1]
    );
    assert_eq!(
        game.lot().world().objects[&picked.cursor].position,
        [584, 472, 1]
    );
    assert_eq!(game.lot().world().objects[&picked.cursor].data[1], 2);
    assert_eq!(
        game.lot().world().objects[&chair_id].data[26],
        picked.cursor as i16
    );
    assert_eq!(game.lot().world().budget.funds, 2462);

    // Move to recorded (550, 380) before u=574: grab offset places chair 260 &
    // cursor 261 at exact recorded tile [632, 440, 1].
    run_to(&mut game, &schedule, 573);
    let drop_chair = recorded([550, 380]);
    game.hover(drop_chair);
    run_to(&mut game, &schedule, 574);
    assert_eq!(
        game.lot().world().objects[&chair_id].position,
        [632, 440, 1]
    );
    assert_eq!(
        game.lot().world().objects[&picked.cursor].position,
        [632, 440, 1]
    );

    // `.` rotates held chair to facing 4 while Tile Cursor keeps facing 2 at u=604.
    run_to(&mut game, &schedule, 603);
    assert!(game.rotate_held(true));
    run_to(&mut game, &schedule, 604);
    assert_eq!(game.lot().world().objects[&chair_id].data[1], 4);
    assert_eq!(game.lot().world().objects[&picked.cursor].data[1], 2);

    // Click (550, 380) drops chair 260 at [632, 440, 1] facing 4 before u=694.
    run_to(&mut game, &schedule, 693);
    game.press(drop_chair);
    game.release(drop_chair);
    run_to(&mut game, &schedule, 694);
    assert!(game.buy_cursor().is_none());
    assert!(!game.lot().world().objects.contains_key(&picked.cursor));
    assert_eq!(game.lot().world().objects.len(), 346);
    assert_eq!(
        game.lot().world().objects[&chair_id].position,
        [632, 440, 1]
    );
    assert_eq!(game.lot().world().objects[&chair_id].data[1], 4);
    assert_eq!(game.lot().world().objects[&chair_id].data[26], 0);
    assert_eq!(game.lot().world().budget.funds, 2462);
    game.render();

    // Click (432, 230) picks up 2-tile porch bench 173/174 before u=784 (`n_obj=348`).
    run_to(&mut game, &schedule, 783);
    let pickup_bench = recorded([432, 230]);
    let bench_hit = game.under(pickup_bench);
    assert!(
        matches!(bench_hit, Some(173 | 174)),
        "expected porch bench 173/174 at {pickup_bench:?}, got {bench_hit:?}"
    );
    game.press(pickup_bench);
    game.release(pickup_bench);
    run_to(&mut game, &schedule, 784);
    let bench_cur = game
        .buy_cursor()
        .expect("bench stays attached after click-to-pick-up")
        .clone();
    assert!(bench_cur.is_existing());
    assert_eq!(Some(bench_cur.held), bench_hit);
    assert_eq!(game.lot().world().objects[&173].position, [424, 360, 1]);
    assert_eq!(game.lot().world().objects[&174].position, [424, 376, 1]);
    assert_eq!(game.lot().world().objects[&bench_cur.cursor].data[1], 2);
    assert_eq!(game.lot().world().objects[&173].data[41], 250);
    assert_eq!(game.lot().world().objects.len(), 348);
    // Holding an existing object replaces the Buy catalog strip with the
    // native STR# 136 Sell Prompt (`0x487d7a` -> `0x4cf90b` -> `0x50a343`).
    assert!(game.buy_layout().widgets.is_empty());
    let prompt = game
        .buy_layout()
        .sell_prompt
        .as_ref()
        .expect("sell prompt shown while holding porch bench")
        .clone();
    assert_eq!(prompt.name, "Parque Fresco del Aire Bench");
    assert_eq!(prompt.refund, 250);
    assert!(prompt.can_delete);
    let prompt_text = prompt.lines.join("\n");
    assert!(
        prompt_text.contains("Parque Fresco del Aire Bench") && prompt_text.contains("$250"),
        "unexpected sell prompt lines: {:?}",
        prompt.lines
    );
    let canvas = game.render();
    // Native `after-sell.png` draws the bench isometric preview (`0x4384c8`)
    // at x=264..343, y=509..590 (centered at 304, 550), line 1 starting at
    // (399, 517), and line 2 starting at y=536.
    let mut portrait_min_x = i32::MAX;
    let mut portrait_max_x = 0;
    let mut portrait_min_y = i32::MAX;
    let mut portrait_max_y = 0;
    let mut portrait_pixels = 0usize;
    // `PanelBack.bmp` (`4910`) has a horizontal blue gradient across the strip
    // and is vertically uniform across its interior, so compare each pixel
    // against the column-matched strip background just above the portrait.
    for y in 505..597 {
        for x in 252..390 {
            let bg = canvas.pixel_rgb(x as usize, 506);
            let [r, g, b] = canvas.pixel_rgb(x as usize, y as usize);
            let diff =
                r.abs_diff(bg[0]) as u32 + g.abs_diff(bg[1]) as u32 + b.abs_diff(bg[2]) as u32;
            if diff > 45 {
                portrait_pixels += 1;
                portrait_min_x = portrait_min_x.min(x);
                portrait_max_x = portrait_max_x.max(x);
                portrait_min_y = portrait_min_y.min(y);
                portrait_max_y = portrait_max_y.max(y);
            }
        }
    }
    assert!(
        portrait_pixels > 1500
            && (260..=268).contains(&portrait_min_x)
            && (339..=347).contains(&portrait_max_x)
            && (506..=513).contains(&portrait_min_y)
            && (586..=594).contains(&portrait_max_y),
        "expected bench portrait near x=264..343 y=509..590, got {portrait_pixels} px at x={portrait_min_x}..{portrait_max_x} y={portrait_min_y}..{portrait_max_y}"
    );
    let mut text_min_x = i32::MAX;
    let mut text_min_y = i32::MAX;
    let mut line1_max_y = 0;
    let mut line2_min_y = i32::MAX;
    let mut line2_max_y = 0;
    let mut prompt_text_pixels = 0usize;
    for y in 505..595 {
        for x in 395..780 {
            let [r, g, b] = canvas.pixel_rgb(x as usize, y as usize);
            if r > 180 && g > 180 && b > 200 {
                prompt_text_pixels += 1;
                text_min_x = text_min_x.min(x);
                text_min_y = text_min_y.min(y);
                if y < 532 {
                    line1_max_y = line1_max_y.max(y);
                } else {
                    line2_min_y = line2_min_y.min(y);
                    line2_max_y = line2_max_y.max(y);
                }
            }
        }
    }
    assert!(
        prompt_text_pixels > 80
            && (397..=402).contains(&text_min_x)
            && (515..=520).contains(&text_min_y)
            && (524..=527).contains(&line1_max_y)
            && (534..=539).contains(&line2_min_y)
            && (546..=550).contains(&line2_max_y),
        "expected 10pt sell prompt text line 1 near (399, 517..526) and line 2 near y=536..548, got {prompt_text_pixels} bright px at x={text_min_x}, line1={text_min_y}..{line1_max_y}, line2={line2_min_y}..{line2_max_y}"
    );

    // Delete sells porch bench 173/174 before u=844: refunds $250 (2462 -> 2712),
    // deletes 2-tile Tile Cursor, detaches 173/174 to [-16, -16, 1] (`n_obj=346`),
    // and plays `UI_moneyback` (`0x487e18` -> `0x492ad4`).
    run_to(&mut game, &schedule, 843);
    let _ = game.take_sounds();
    assert!(game.sell_held());
    let sell_sounds = game.take_sounds();
    assert!(
        sell_sounds.contains(&SoundEvent::Play {
            object: -4,
            name: "UI_moneyback".into(),
        }),
        "expected UI_moneyback on nonzero sale, got {sell_sounds:?}"
    );
    run_to(&mut game, &schedule, 844);
    assert!(game.buy_cursor().is_none());
    assert!(!game.lot().world().objects.contains_key(&bench_cur.cursor));
    assert_eq!(game.lot().world().budget.funds, 2712);
    assert_eq!(game.lot().world().globals[13], 2712);
    assert_eq!(game.lot().world().objects[&173].position, [-16, -16, 1]);
    assert_eq!(game.lot().world().objects[&174].position, [-16, -16, 1]);
    assert_eq!(game.lot().world().objects.len(), 346);

    // F1 -> Live Mode before u=904: purges detached 173 & 174 (`0x48c20e`),
    // sets g[19]=0, spawns chair 260 helper 261 (`n_obj=345`, `tick=88538`),
    // and replays Live updates 904..=1200 to exact oracle parity.
    run_to(&mut game, &schedule, 903);
    assert_eq!(game.lot().world().ticks, 88_537);
    game.set_mode(Mode::Live);
    assert_eq!(game.lot().world().globals[19], 0);
    assert!(!game.lot().world().objects.contains_key(&173));
    assert!(!game.lot().world().objects.contains_key(&174));
    run_to(&mut game, &schedule, 904);
    assert_eq!(game.lot().world().ticks, 88_538);
    assert_eq!(game.lot().world().objects.len(), 345);
    assert_eq!(game.lot().world().objects[&chair_id].data[26], 261);
    assert!(game.lot().world().objects.contains_key(&261));
    assert_eq!(
        game.lot().world().objects[&chair_id].position,
        [632, 440, 1]
    );
    assert_eq!(game.lot().world().objects[&chair_id].data[1], 4);
    assert_eq!(game.lot().world().budget.funds, 2712);

    // Update 1144 (scenario `after` shot): Mortimer autonomously sitting in
    // chair 260's helper 261 (`uid=1, target=261, action=4102`), exact RNGs.
    run_to(&mut game, &schedule, 1144);
    assert_eq!(game.lot().world().ticks, 88_778);
    assert_eq!(game.lot().world().objects.len(), 345);
    assert_eq!(game.lot().world().lot_rng.state(), 4_116_324_892);
    assert_eq!(game.lot().world().global_rng.state(), 270_289_136);
    let mortimer_1144 = game.lot().world().objects[&21].person.as_ref().unwrap();
    assert_eq!(
        (
            mortimer_1144.active.uid,
            mortimer_1144.active.target,
            mortimer_1144.active.action
        ),
        (1, 261, 4102)
    );

    // Final update 1200: exact tick 88834, funds 2712, object count 345,
    // exact lot & global RNGs, and Mortimer still active on chair 260 helper 261.
    run_to(&mut game, &schedule, 1200);
    assert_eq!(game.lot().world().ticks, 88_834);
    assert_eq!(game.lot().world().objects.len(), 345);
    assert_eq!(game.lot().world().budget.funds, 2712);
    assert_eq!(game.lot().world().lot_rng.state(), 1_819_397_574);
    assert_eq!(game.lot().world().global_rng.state(), 270_289_136);
    let mortimer_1200 = game.lot().world().objects[&21].person.as_ref().unwrap();
    assert_eq!(
        (
            mortimer_1200.active.uid,
            mortimer_1200.active.target,
            mortimer_1200.active.action
        ),
        (1, 261, 4102)
    );
    assert_eq!(
        game.lot().world().objects[&chair_id].position,
        [632, 440, 1]
    );
    assert_eq!(game.lot().world().objects[&chair_id].data[1], 4);
    assert!(game.problems().is_empty(), "{:?}", game.problems());
    assert!(game.stopped().is_none(), "{:?}", game.stopped());
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// Selling a build object from the Hand Tool (`0x487e18`) refunds by the
/// build-object list its catalog master is in (`0x485870`, `0x487ae6`):
/// 80 % for build types 1, 2, 3, 5 and 6, nothing for 4, the whole value
/// otherwise; the Undo record keeps the unscaled value (`0x487e85`), which
/// Undo charges back and Redo refunds.
#[test]
fn buy_mode_build_object_sell_refund_scale() {
    use sims_vm::SellRefund;
    let Some(install) = install() else {
        return;
    };
    let mut lot = Lot::load(&install, &goth_house(&install), &[3], Frames::default()).unwrap();
    for _ in 0..60 {
        lot.step().unwrap();
    }
    lot.set_mode(sims_vm::PanelMode::Buy).unwrap();
    let master = |lot: &Lot, id: u16| {
        let guid = lot.world().objects[&id].guid;
        let index = *lot.catalog().by_guid.get(&guid)?;
        let def = lot.catalog().objects.get(index)?;
        lot.program()
            .master_definition(def.resource, def.chunk)
            .ok()
            .flatten()
            .copied()
    };
    let mut ids: Vec<u16> = lot.world().objects.keys().copied().collect();
    ids.sort_unstable();
    let mut scaled = None;
    for &id in &ids {
        let Some(words) = master(&lot, id) else {
            continue;
        };
        let (value, mode) = lot.sell_refund(id).unwrap();
        let expected = if words[0x4e / 2] != 0 {
            SellRefund::Full
        } else {
            match words[0x8a / 2] {
                1 | 2 | 3 | 5 | 6 => SellRefund::Scaled,
                4 => SellRefund::Nothing,
                _ => SellRefund::Full,
            }
        };
        assert_eq!(mode, expected, "object {id}");
        if mode == SellRefund::Scaled
            && value > 2
            && scaled.is_none()
            && lot.can_pick_up(id).unwrap()
            && lot.can_delete(id).unwrap()
        {
            scaled = Some((id, value));
        }
    }
    let (id, value) = scaled.expect("a sellable 80 % build object on the Goth lot");
    let refund = SellRefund::Scaled.refund(value);
    assert_ne!(refund, value);
    let funds = lot.world().budget.funds;
    let held = lot.buy_pick_up(id).unwrap().expect("picked up");
    assert_eq!(held.budget_category, 7);
    assert!(lot.buy_sell(&held).unwrap());
    assert_eq!(lot.world().budget.funds, funds + refund);
    assert!(lot.buy_undo().unwrap());
    assert_eq!(lot.world().budget.funds, funds + refund - value);
    assert!(lot.buy_redo().unwrap());
    assert_eq!(lot.world().budget.funds, funds + refund);
}

/// `/` and `?` (`0x486b9e` → `0x486bd7`) move the held object to the next
/// slot of the surface it sits on that takes it, wrapping, when the surface
/// has at least two container slots; elsewhere they do nothing.
#[test]
fn buy_mode_slash_cycles_the_held_surface_slot() {
    let Some(install) = install() else {
        return;
    };
    let mut lot = Lot::load(&install, &goth_house(&install), &[3], Frames::default()).unwrap();
    for _ in 0..60 {
        lot.step().unwrap();
    }
    lot.set_mode(sims_vm::PanelMode::Buy).unwrap();
    let mut ids: Vec<u16> = lot.world().objects.keys().copied().collect();
    ids.sort_unstable();
    let mut tested = false;
    for &id in &ids {
        if !lot.can_pick_up(id).unwrap() {
            continue;
        }
        let Some(mut held) = lot.buy_pick_up(id).unwrap() else {
            continue;
        };
        let Some((container, slot)) = held.container else {
            // Not on a surface: the key does nothing.
            if !tested {
                assert!(!lot.buy_cycle_slot(&mut held).unwrap());
            }
            lot.buy_cancel(&held).unwrap();
            continue;
        };
        let slots = lot.world().objects[&container].slots.len() - 1;
        if slots < 2 {
            assert!(!lot.buy_cycle_slot(&mut held).unwrap());
            assert_eq!(held.container, Some((container, slot)));
            lot.buy_cancel(&held).unwrap();
            continue;
        }
        let mut seen = vec![slot];
        for _ in 0..slots {
            assert!(lot.buy_cycle_slot(&mut held).unwrap());
            let (now_in, now_slot) = held.container.expect("still on the surface");
            assert_eq!(now_in, container);
            assert!(usize::try_from(now_slot).unwrap() < slots);
            assert_eq!(lot.world().objects[&held.held].data[2], container as i16);
            seen.push(now_slot);
        }
        // The slots that take the object form one cycle, so a round of at
        // most `slots` presses comes back to the starting slot.
        assert!(seen[1..].contains(&slot), "{seen:?}");
        // Hidden (the pointer left the lot), the object is in no container,
        // so the key does nothing and puts it nowhere.
        let mut hidden = held.clone();
        lot.buy_hide(&mut hidden).unwrap();
        let before = lot.world().objects[&hidden.held].clone();
        assert!(!lot.buy_cycle_slot(&mut hidden).unwrap());
        let after = &lot.world().objects[&hidden.held];
        assert_eq!(after.position, before.position);
        assert_eq!(after.data, before.data);
        lot.buy_cancel(&hidden).unwrap();
        if seen.iter().any(|&s| s != slot) {
            // Until it is back, each press moves on to a later slot, wrapping
            // past the last only once.
            let back = 1 + seen[1..].iter().position(|&s| s == slot).unwrap();
            let round = &seen[..=back];
            assert!(round.windows(2).all(|w| w[0] != w[1]), "{seen:?}");
            assert_eq!(
                round.windows(2).filter(|w| w[1] < w[0]).count(),
                1,
                "{seen:?}"
            );
            tested = true;
            break;
        }
    }
    assert!(tested, "an object that moves between slots of its surface");
}
