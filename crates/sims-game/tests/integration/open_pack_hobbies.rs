//! The open pack's hobby objects, bought from the Buy catalog and placed in
//! the starter house: a Sim paints at the easel (training Creativity and
//! lifting Fun), leaves the canvas partway and picks it up again where it
//! was, finishes it and sells it for a price that rises with the painter's
//! Creativity; and a Sim plays chess (training Logic and lifting Fun) while
//! the other Sim joins the game across the table, both sharing Social, the
//! challenger getting up when the game ends.

use crate::common::{open_pack_game, patch_world};
use sims_game::game::Game;

/// The open pack's easel and chess table.
const EASEL: u32 = 0x7F00_00A0;
const CHESS_TABLE: u32 = 0x7F00_00A1;

/// The catalog prices.
const EASEL_PRICE: i32 = 250;
const CHESS_TABLE_PRICE: i32 = 450;

/// The easel's menu numbers and attributes.
const PAINT: u32 = 0;
const SELL_PAINTING: u32 = 1;
const EASEL_OCCUPIED: usize = 0;
const PROGRESS: usize = 1;
const FINISHED: usize = 2;
const QUALITY: usize = 3;
const STROKES: usize = 4;
const PAINTINGS_SOLD: usize = 5;
const LAST_SALE: usize = 6;
/// A finished canvas's progress.
const CANVAS_GOAL: i16 = 200;

/// The chess table's menu numbers and attributes.
const PLAY_CHESS: u32 = 0;
const JOIN_CHESS: u32 = 1;
const TABLE_OCCUPIED: usize = 0;
const CHALLENGER_SEATED: usize = 1;
const MOVES: usize = 2;
const GAMES_PLAYED: usize = 3;
const GAMES_WITH_CHALLENGER: usize = 4;
const HOST_SEATED: usize = 5;
const CHALLENGER_PRESENT: usize = 6;
const GAME_NUMBER: usize = 7;
/// The moves of a whole game.
const MAX_MOVES: i16 = 30;

/// A painting's sale goes into the budget's first income row.
const SALE_CATEGORY: usize = 1;

/// Person data: Creativity and Logic skill, and the word that stops motives
/// decaying.
const CREATIVITY: usize = 15;
const LOGIC: usize = 18;
const NO_MOTIVE_DECAY: usize = 29;

/// Motives.
const ENERGY: usize = 5;
const COMFORT: usize = 6;
const HUNGER: usize = 7;
const HYGIENE: usize = 8;
const BLADDER: usize = 9;
const SOCIAL: usize = 14;
const FUN: usize = 15;

fn attr(game: &Game, id: u16, index: usize) -> i16 {
    game.lot().world().objects[&id].attributes[index]
}

fn motive(game: &Game, sim: u16, motive: usize) -> f32 {
    game.lot().world().objects[&sim]
        .person
        .as_ref()
        .expect("a person")
        .motives[motive]
}

fn person(game: &Game, sim: u16, word: usize) -> i16 {
    game.lot().world().objects[&sim]
        .person
        .as_ref()
        .expect("a person")
        .data[word]
}

fn funds(game: &Game) -> i32 {
    game.lot().world().budget.funds
}

/// Today's budget entry for `category` (income is negative).
fn today(game: &Game, category: usize) -> i32 {
    game.lot().world().budget.days[0].expect("today's entry")[category]
}

/// The household's Sims, the selected one first.
fn household(game: &Game) -> (u16, u16) {
    let me = game.local_selected_sim().expect("a selected Sim");
    let other = game
        .lot()
        .world()
        .objects
        .iter()
        .find(|(id, o)| **id != me && o.person.is_some())
        .map(|(&id, _)| id)
        .expect("a second Sim");
    (me, other)
}

/// The menu numbers `sim` is offered on `object`.
fn menu(game: &mut Game, sim: u16, object: u16) -> Vec<u32> {
    let mut menus: Vec<u32> = game
        .lot_mut()
        .pie_menu(sim, object)
        .expect("a listing")
        .entries
        .into_iter()
        .map(|e| e.action.table_index as u32)
        .collect();
    menus.sort_unstable();
    menus
}

fn offered(game: &mut Game, sim: u16, object: u16, entry: u32) -> bool {
    menu(game, sim, object).contains(&entry)
}

fn active(game: &Game, sim: u16) -> sims_formats::saved_objects::Interaction {
    game.lot().world().objects[&sim]
        .person
        .as_ref()
        .unwrap()
        .active
        .clone()
}

fn tiles_apart(game: &Game, a: u16, b: u16) -> f64 {
    let at = |id: u16| {
        let p = game.lot().world().objects[&id].position;
        [f64::from(p[0]) / 16.0, f64::from(p[1]) / 16.0]
    };
    let ([ax, ay], [bx, by]) = (at(a), at(b));
    let (dx, dy) = (ax - bx, ay - by);
    (dx * dx + dy * dy).sqrt()
}

/// Sets `motives` on each of `sims`.
fn set_motives(game: &mut Game, sims: &[u16], motives: &[(usize, f32)]) {
    patch_world(game, |world| {
        for id in sims {
            let person = world.objects.get_mut(id).unwrap().person.as_mut().unwrap();
            for &(motive, value) in motives {
                person.motives[motive] = value;
            }
        }
    });
}

/// Sets person data `word` to `value` on `sim`.
fn set_person(game: &mut Game, sim: u16, word: usize, value: i16) {
    patch_world(game, |world| {
        world
            .objects
            .get_mut(&sim)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[word] = value;
    });
}

/// Sets attribute `index` of `object` to `value`.
fn set_attr(game: &mut Game, object: u16, index: usize, value: i16) {
    patch_world(game, |world| {
        world.objects.get_mut(&object).unwrap().attributes[index] = value;
    });
}

/// Every need comfortably met, and Fun and Social low enough to want more.
fn rested(game: &mut Game, sims: &[u16]) {
    let full: Vec<(usize, f32)> = [ENERGY, COMFORT, HUNGER, HYGIENE, BLADDER]
        .into_iter()
        .map(|m| (m, 90.0))
        .chain([(SOCIAL, 0.0), (FUN, 0.0)])
        .collect();
    set_motives(game, sims, &full);
}

/// Runs ticks until `done` holds (at most `limit`), failing on an error or
/// a stop; returns how many ran.
#[track_caller]
fn run_until(game: &mut Game, limit: u32, mut done: impl FnMut(&Game) -> bool) -> u32 {
    let mut ran = 0;
    while ran < limit && !done(game) {
        assert_eq!(game.run(1), 1, "the lot stopped: {:?}", game.stopped());
        ran += 1;
    }
    assert!(game.errors().is_empty(), "{:?}", game.errors());
    ran
}

/// Queues `menu` of `target` on `sim` and runs until it has started;
/// returns its uid.
#[track_caller]
fn start(game: &mut Game, sim: u16, target: u16, menu: u32) -> i32 {
    let uid = game
        .lot_mut()
        .queue_interaction(sim, target, menu)
        .expect("an order")
        .expect("the queue takes it");
    run_until(game, 300, |g| active(g, sim).uid == uid);
    assert_eq!(active(game, sim).uid, uid, "menu {menu} starts");
    uid
}

/// The starter house's living room and bedroom, inside their walls (a tile
/// in from each, so a whole ring of tiles around a spot is in the room), in
/// tiles. The living room comes first; with its doorways' archways in it,
/// a second bought hobby finds its spot in the bedroom.
const ROOMS: [([i32; 2], [i32; 2]); 2] = [([23, 25], [28, 29]), ([23, 19], [27, 22])];

/// Whether nothing but a person stands on tile `[x, y]` of the ground
/// floor.
fn tile_free(game: &Game, x: i32, y: i32) -> bool {
    !game.lot().world().objects.values().any(|o| {
        o.person.is_none()
            && o.position[2] == 1
            && o.position[0].div_euclid(16) == x
            && o.position[1].div_euclid(16) == y
    })
}

/// Buys `guid` from the Buy catalog and places it in the starter house's
/// living room (or else its bedroom, [`ROOMS`]) in ordinary Buy Mode (the
/// `move_objects` cheat off), on the first tile that is free with every
/// tile beside it free too (so a Sim reaches it from any side); checks the
/// household paid `price` for it and returns it.
#[track_caller]
fn buy(game: &mut Game, guid: u32, price: i32) -> u16 {
    let before = funds(game);
    let tile = ROOMS
        .iter()
        .flat_map(|&([x0, y0], [x1, y1])| {
            (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| [x, y]))
        })
        .find(|&[x, y]| (-1..=1).all(|dx| (-1..=1).all(|dy| tile_free(game, x + dx, y + dy))))
        .expect("a free spot in the living room or the bedroom");
    assert!(!game.lot().move_objects(), "the cheat is off");
    let mut cursor = game
        .lot_mut()
        .buy_start(guid, 1, 0)
        .expect("buy_start")
        .expect("the catalog sells it and the household can afford it");
    assert!(
        game.lot_mut()
            .buy_move(&mut cursor, [tile[0] * 16 + 8, tile[1] * 16 + 8], 1)
            .expect("buy_move"),
        "placed at {tile:?}"
    );
    let id = game.lot_mut().buy_commit(&cursor).expect("commit");
    assert_eq!(funds(game), before - price, "the catalog price is paid");
    assert_eq!(game.lot().world().objects[&id].guid, guid);
    id
}

/// Sells the finished canvas on `easel` as `sim`: checks the price paid,
/// into the budget's income row, and the blank canvas put up.
#[track_caller]
fn sell_painting(game: &mut Game, sim: u16, easel: u16, price: i16) {
    assert!(offered(game, sim, easel, SELL_PAINTING));
    let (before, income_before) = (funds(game), today(game, SALE_CATEGORY));
    let sold = attr(game, easel, PAINTINGS_SOLD);
    let uid = start(game, sim, easel, SELL_PAINTING);
    run_until(game, 1_000, |g| attr(g, easel, PAINTINGS_SOLD) != sold);
    let apart = tiles_apart(game, sim, easel);
    assert!(apart <= 2.0, "sold beside the easel, not {apart} tiles off");
    run_until(game, 300, |g| active(g, sim).uid != uid);
    assert_ne!(active(game, sim).uid, uid, "the sale is over");
    // The dialog naming the price only informs: the game goes on past it.
    assert!(game.asking().is_none(), "nothing waits for the player");
    assert_eq!(
        funds(game),
        before + i32::from(price),
        "the household is paid"
    );
    assert_eq!(
        today(game, SALE_CATEGORY),
        income_before - i32::from(price),
        "as income"
    );
    assert_eq!(attr(game, easel, LAST_SALE), price);
    assert_eq!(attr(game, easel, PAINTINGS_SOLD), sold + 1);
    assert_eq!(attr(game, easel, PROGRESS), 0, "a blank canvas goes up");
    assert_eq!(attr(game, easel, FINISHED), 0);
    assert_eq!(attr(game, easel, QUALITY), 0);
    assert!(!offered(game, sim, easel, SELL_PAINTING), "nothing to sell");
    assert!(
        offered(game, sim, easel, PAINT),
        "the new canvas is painted"
    );
}

/// A bought easel is painted, left, painted again from where it was, and
/// its canvas sold; a more creative painter's canvas sells for more.
#[test]
fn an_easel_is_bought_painted_resumed_and_its_canvas_sold_for_creativity() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let easel = buy(&mut game, EASEL, EASEL_PRICE);
    assert!(offered(&mut game, me, easel, PAINT), "a blank canvas");
    assert!(
        !offered(&mut game, me, easel, SELL_PAINTING),
        "nothing to sell yet"
    );

    // A novice paints a few stretches, then is called away. With the other
    // Sim held still and busy with nothing, the easel is the painter's.
    rested(&mut game, &[me, other]);
    set_motives(&mut game, &[other], &[(FUN, 100.0), (SOCIAL, 100.0)]);
    set_person(&mut game, other, NO_MOTIVE_DECAY, 1);
    set_person(&mut game, me, NO_MOTIVE_DECAY, 1);
    set_person(&mut game, me, CREATIVITY, 0);
    let (fun, energy) = (motive(&game, me, FUN), motive(&game, me, ENERGY));
    let uid = start(&mut game, me, easel, PAINT);
    assert_eq!(attr(&game, easel, EASEL_OCCUPIED), 1, "the easel is held");
    run_until(&mut game, 1_000, |g| attr(g, easel, STROKES) >= 3);
    let apart = tiles_apart(&game, me, easel);
    assert!(
        apart <= 2.0,
        "painted beside the easel, not {apart} tiles off"
    );
    assert!(
        game.lot_mut().cancel(me, uid).expect("the cancel").counts,
        "the sitting is called off"
    );
    run_until(&mut game, 100, |g| active(g, me).uid != uid);
    assert_ne!(active(&game, me).uid, uid, "the Sim puts the brush down");
    let strokes = attr(&game, easel, STROKES);
    let progress = attr(&game, easel, PROGRESS);
    assert_eq!(progress, strokes * 5, "a novice's stretch adds five");
    assert_eq!(attr(&game, easel, FINISHED), 0);
    assert_eq!(attr(&game, easel, EASEL_OCCUPIED), 0, "the easel is free");
    assert_eq!(
        person(&game, me, CREATIVITY),
        strokes * 5,
        "Creativity is trained"
    );
    assert_eq!(motive(&game, me, FUN), fun + 3.0 * f32::from(strokes));
    assert_eq!(motive(&game, me, ENERGY), energy - f32::from(strokes));

    // The canvas is picked up where it was left, and finished: the novice's
    // Creativity, now past 200, signs it at tier 1.
    rested(&mut game, &[me]);
    set_person(&mut game, me, CREATIVITY, 190);
    assert!(offered(&mut game, me, easel, PAINT), "a canvas partway");
    let uid = start(&mut game, me, easel, PAINT);
    run_until(&mut game, 2_000, |g| active(g, me).uid != uid);
    assert_ne!(active(&game, me).uid, uid, "the canvas is finished");
    let resumed = attr(&game, easel, STROKES);
    assert_eq!(
        resumed,
        (CANVAS_GOAL - progress) / 5,
        "the rest of the canvas, from where it was left"
    );
    assert_eq!(attr(&game, easel, PROGRESS), CANVAS_GOAL);
    assert_eq!(attr(&game, easel, FINISHED), 1);
    assert_eq!(attr(&game, easel, QUALITY), 1, "signed at tier 1");
    assert_eq!(person(&game, me, CREATIVITY), 190 + resumed * 5);
    assert!(!offered(&mut game, me, easel, PAINT), "a finished canvas");

    // Sold, for $40 and $20 for its tier.
    sell_painting(&mut game, me, easel, 60);

    // A master's canvas: the last stretches of one, by a Sim at 1000
    // Creativity, sell for $40 and $20 a tier for five tiers.
    rested(&mut game, &[me]);
    set_person(&mut game, me, CREATIVITY, 1000);
    set_attr(&mut game, easel, PROGRESS, CANVAS_GOAL - 20);
    let uid = start(&mut game, me, easel, PAINT);
    run_until(&mut game, 1_000, |g| active(g, me).uid != uid);
    assert_eq!(
        attr(&game, easel, STROKES),
        2,
        "a master adds ten a stretch"
    );
    assert_eq!(attr(&game, easel, QUALITY), 5, "signed at tier 5");
    assert_eq!(
        person(&game, me, CREATIVITY),
        1000,
        "Creativity stops at 1000"
    );
    sell_painting(&mut game, me, easel, 140);
}

/// A Sim near a critical need is not offered painting or chess, and is
/// once the need is only low.
#[test]
fn a_sim_near_a_critical_need_is_not_offered_a_hobby() {
    let mut game = open_pack_game();
    let (me, _) = household(&game);
    let easel = buy(&mut game, EASEL, EASEL_PRICE);
    let table = buy(&mut game, CHESS_TABLE, CHESS_TABLE_PRICE);
    for need in [HUNGER, BLADDER, ENERGY] {
        rested(&mut game, &[me]);
        set_motives(&mut game, &[me], &[(need, -85.0)]);
        assert!(
            !offered(&mut game, me, easel, PAINT),
            "motive {need} near critical"
        );
        assert!(
            !offered(&mut game, me, table, PLAY_CHESS),
            "motive {need} near critical"
        );
        set_motives(&mut game, &[me], &[(need, -60.0)]);
        assert!(offered(&mut game, me, easel, PAINT), "motive {need} low");
        assert!(
            offered(&mut game, me, table, PLAY_CHESS),
            "motive {need} low"
        );
    }
}

/// A bought chess table: one Sim starts a game, the other joins it across
/// the table; both train Logic and gain Fun and Social, and the challenger
/// gets up when the game ends.
#[test]
fn a_chess_table_is_bought_and_two_sims_play_a_game_together() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let table = buy(&mut game, CHESS_TABLE, CHESS_TABLE_PRICE);
    assert!(offered(&mut game, me, table, PLAY_CHESS));
    assert!(
        !offered(&mut game, other, table, JOIN_CHESS),
        "no game to join"
    );

    rested(&mut game, &[me, other]);
    for sim in [me, other] {
        set_person(&mut game, sim, NO_MOTIVE_DECAY, 1);
        set_person(&mut game, sim, LOGIC, 0);
    }
    // The other Sim is held still, wanting nothing (no social of its own
    // with the starter on its way), until it is sent to join.
    set_motives(&mut game, &[other], &[(FUN, 100.0), (SOCIAL, 100.0)]);
    let host = start(&mut game, me, table, PLAY_CHESS);
    assert_eq!(attr(&game, table, TABLE_OCCUPIED), 1);
    assert!(
        !offered(&mut game, other, table, PLAY_CHESS),
        "one game at a time"
    );
    // The starter holds the table from the moment it sets off, but the game
    // is on only once it sits down to it.
    assert_eq!(attr(&game, table, HOST_SEATED), 0, "still on the way");
    assert!(
        !offered(&mut game, other, table, JOIN_CHESS),
        "no game on until its starter reaches the table"
    );
    run_until(&mut game, 1_000, |g| attr(g, table, HOST_SEATED) == 1);
    assert_eq!(attr(&game, table, HOST_SEATED), 1, "the game is on");
    assert!(
        !offered(&mut game, me, table, JOIN_CHESS),
        "the starter does not play the other side of its own game"
    );
    assert!(
        offered(&mut game, other, table, JOIN_CHESS),
        "a game to join"
    );
    set_motives(&mut game, &[other], &[(FUN, 0.0), (SOCIAL, 0.0)]);
    let challenger = start(&mut game, other, table, JOIN_CHESS);
    assert_eq!(attr(&game, table, CHALLENGER_SEATED), 1);
    // Neither gains Social while the challenger walks over.
    assert_eq!(
        attr(&game, table, CHALLENGER_PRESENT),
        0,
        "still on the way"
    );
    assert_eq!(motive(&game, me, SOCIAL), 0.0, "no company yet");
    run_until(&mut game, 1_000, |g| person(g, other, LOGIC) > 0);
    assert_eq!(attr(&game, table, CHALLENGER_PRESENT), 1, "at the board");
    let apart = tiles_apart(&game, other, table);
    assert!(apart <= 2.0, "at the table, not {apart} tiles off");
    assert!(
        !offered(&mut game, me, table, JOIN_CHESS),
        "the challenger's seat is taken"
    );

    // The whole game: the starter's thirty moves end it, and the challenger
    // gets up with it.
    run_until(&mut game, 2_000, |g| active(g, me).uid != host);
    assert_ne!(active(&game, me).uid, host, "the game is over");
    run_until(&mut game, 100, |g| active(g, other).uid != challenger);
    assert_ne!(
        active(&game, other).uid,
        challenger,
        "the challenger gets up with it"
    );
    assert_eq!(attr(&game, table, TABLE_OCCUPIED), 0);
    assert_eq!(attr(&game, table, CHALLENGER_SEATED), 0);
    assert_eq!(attr(&game, table, MOVES), MAX_MOVES, "played to its end");
    assert_eq!(attr(&game, table, GAMES_PLAYED), 1);
    assert_eq!(attr(&game, table, GAMES_WITH_CHALLENGER), 1);
    assert_eq!(
        person(&game, me, LOGIC),
        MAX_MOVES * 6,
        "Logic for every move"
    );
    let joined = person(&game, other, LOGIC);
    assert!(
        joined > 0 && joined < MAX_MOVES * 6,
        "the challenger played the moves after it sat down: {joined}"
    );
    for sim in [me, other] {
        assert!(motive(&game, sim, FUN) > 30.0, "Sim {sim} had fun");
        assert!(
            motive(&game, sim, SOCIAL) > 10.0,
            "Sim {sim} shared some Social"
        );
    }
    assert!(
        motive(&game, me, ENERGY) <= 90.0 - f32::from(MAX_MOVES),
        "each move tires the starter"
    );
}

/// A challenger plays the game it sat down to: when that game ends and
/// another starts at once (here, its number moves on under the challenger),
/// the challenger gets up rather than carry on into a game it never joined,
/// and the starter plays on alone without Social.
#[test]
fn a_chess_challenger_gets_up_when_the_game_it_joined_gives_way_to_another() {
    let mut game = open_pack_game();
    let (me, other) = household(&game);
    let table = buy(&mut game, CHESS_TABLE, CHESS_TABLE_PRICE);
    rested(&mut game, &[me, other]);
    for sim in [me, other] {
        set_person(&mut game, sim, NO_MOTIVE_DECAY, 1);
    }
    let host = start(&mut game, me, table, PLAY_CHESS);
    run_until(&mut game, 1_000, |g| attr(g, table, HOST_SEATED) == 1);
    let challenger = start(&mut game, other, table, JOIN_CHESS);
    run_until(&mut game, 1_000, |g| {
        attr(g, table, CHALLENGER_PRESENT) == 1 && person(g, other, LOGIC) > 0
    });
    assert_eq!(attr(&game, table, CHALLENGER_PRESENT), 1, "at the board");

    let number = attr(&game, table, GAME_NUMBER);
    assert!(number > 0, "the game on the table is numbered");
    set_attr(&mut game, table, GAME_NUMBER, number + 1);
    run_until(&mut game, 100, |g| active(g, other).uid != challenger);
    assert_ne!(
        active(&game, other).uid,
        challenger,
        "the challenger gets up from a game it did not join"
    );
    assert_eq!(attr(&game, table, CHALLENGER_SEATED), 0);
    assert_eq!(attr(&game, table, CHALLENGER_PRESENT), 0);
    assert_eq!(active(&game, me).uid, host, "the starter plays on");

    let social = motive(&game, me, SOCIAL);
    let moves = attr(&game, table, MOVES);
    run_until(&mut game, 500, |g| attr(g, table, MOVES) >= moves + 2);
    assert!(attr(&game, table, MOVES) >= moves + 2, "moves go on");
    assert_eq!(
        motive(&game, me, SOCIAL),
        social,
        "no Social with no one across the table"
    );
}
