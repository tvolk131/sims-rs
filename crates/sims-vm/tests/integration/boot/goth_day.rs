//! The Goth house's whole day under strict mode and under the recorded frames.

use super::*;

/// `sims boot <install> UserData/Houses/House05.iff --ticks 2881
/// --answers 3` gives this hash.
const TICK_2881: &str = "1c35e511b989396f535182e4708f0236c47508b22c36d895aac10ecbe7fd47a0";
/// The same state's hash under snapshot format 31, which had no dirty
/// portrait types ([`sims_sim::World::dirty_portraits`]) at the end.
const TICK_2881_31: &str = "19d7b50f5b2bfac7a956243431234932a50b70cd127d10df879aa2cb447b4d2e";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
const TICK_2881_30: &str = "74fec2adeef2e9989a771cda7c804c71c316f3a3079cfadb0297303ba1e2f7bd";
/// The same state's hash under snapshot format 29, which had no person
/// types made while the game runs ([`sims_sim::World::characters`]) at
/// the end.
const TICK_2881_29: &str = "02c627905a1ecda4dd7f7c69cd34c4b761e151f17cf3219087aa42b916c27f04";
/// The same at tick 3432.
const TICK_3432: &str = "bdec938512fe1b57e3794375aa79497b8995cd3497c1023d51284c72067e391d";
/// The same state's hash under snapshot format 31.
const TICK_3432_31: &str = "0fde2e4c331a9886d91f904c397e027e543eac965bd597eccc47db63f78726c1";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
const TICK_3432_30: &str = "4d6afff42d138ca4897cc6444879538129409a21f8e5e6e4380cbaa5283d1158";
/// The same state's hash under snapshot format 29, which had no person
/// types made while the game runs ([`sims_sim::World::characters`]) at
/// the end.
const TICK_3432_29: &str = "0319f1e79ae994cd1bb261ff5f97d337733974aa88521e358802f97cad66877b";
/// The same at tick 3602, the update before the two neighbors are made.
const TICK_3602: &str = "86a4973ecc82ea69659cb0e0bdbf9f8b867004cbab69be314352729162cc854e";
/// The same state's hash under snapshot format 31.
const TICK_3602_31: &str = "e8e4f6fbf1ca47ca227b41ab16b18614f5ee5a560948325613282e536807af56";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
const TICK_3602_30: &str = "fc4abfd2c3b7d10cc490e0aed6c6e6c02d4c69c078470319f30ba73844315c91";
/// The same state's hash under snapshot format 29, which had no person
/// types made while the game runs ([`sims_sim::World::characters`]) at
/// the end.
const TICK_3602_29: &str = "72420f0bab54d2357f6c2007b3d94bab905067a0cafa242c4e6902302706f1b7";
/// The same at tick 3603, after the two neighbors are made.
const TICK_3603: &str = "d63adb8f22e90455f0a702c6352a4337796083ab267ed5fda6257746d08d3f02";
/// The same state's hash under snapshot format 31.
const TICK_3603_31: &str = "98fc002d96b1afd8e4a8abf5de638d86b6c70dfcb567e0bd79c8bc21c6d04a4f";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
const TICK_3603_30: &str = "512738a0ecce31e27efd58e297632a3de66775f4df3eed76adf002f068a48d67";
/// The same state's hash under snapshot format 29, which had no person
/// types made while the game runs ([`sims_sim::World::characters`]) at
/// the end.
const TICK_3603_29: &str = "d2596aa251487225ce687aa8b69daf749e857d87b650e3a00c4cc34b877f9e89";
/// The same at tick 3912.
const TICK_3912: &str = "d1ed0b309460fd0e1d338b8c71b28a6a2c713aa6b92c378af2da745c47ff0f83";
/// The same state's hash under snapshot format 31.
const TICK_3912_31: &str = "95d787696736ad2187b34b1248218e59db3e54721c7372884380bf53a1df9a6f";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
const TICK_3912_30: &str = "869973a29b9ec91cb38a0a5c3dc461315dcadc2034942635bd276928dc2a733f";
/// The same state's hash under snapshot format 29, which had no person
/// types made while the game runs ([`sims_sim::World::characters`]) at
/// the end.
const TICK_3912_29: &str = "4709b76086b6c75eb736f45d20bae15272df19352656c1a8a53312d73c23a162";
/// The same at tick 9906.
const TICK_9906: &str = "d630e0f02bf88ba7b955223daafcbb29668db33e57839cf2db396a54699c5298";
/// The same state's hash under snapshot format 31.
const TICK_9906_31: &str = "cd6bf73af970a9fb740e063ad6f2f52614f525c8fb85d413fe6f4910dc9c83f5";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
const TICK_9906_30: &str = "0729bdb1be01619a16bdfb2852da323bf1237ecc1bf8bfa156ea52b75a506992";
/// The same state's hash under snapshot format 29, which had no person
/// types made while the game runs ([`sims_sim::World::characters`]) at
/// the end.
const TICK_9906_29: &str = "458debd6fa82f9cd865b4334cdd950af01942ee517cf039657728eb6422a54f2";
/// The same at tick 20186.
const TICK_20186: &str = "58aec17557a340a501be645247d8e9b97353d810e0a456577edf140e26102882";
/// The same state's hash under snapshot format 31.
const TICK_20186_31: &str = "20c02362265912d3469be08f31e90e6bfecd59ddd33db3332e1b4be3da0ae0bb";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
const TICK_20186_30: &str = "5ee29d0a10fc9f489b1cb1c76025ec81bcebc77fbf5c508072bf867c48dce5bb";
/// The same state's hash under snapshot format 29, which had no person
/// types made while the game runs ([`sims_sim::World::characters`]) at
/// the end.
const TICK_20186_29: &str = "a282f437760e7a7b5308007acc06d094a26bf6a563f7bc9863ac5d1b3013d80e";
/// The same at tick 31478, when the day turns.
const TICK_31478: &str = "89e73f89da7f801d50e6305a9636520249ece061c8bf8628c563d72b1e9d7bab";
/// The same state's hash under snapshot format 31.
const TICK_31478_31: &str = "eadda68a0fdb21dd003cafccca2a89018f0a07dbac3dfd77683c7e3dad2c9b75";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
const TICK_31478_30: &str = "e4d6da3c5ee38e6bed9bcd533159e916ee1680f163539a83e5a34900890b19ff";
/// The same state's hash under snapshot format 29, which had no person
/// types made while the game runs ([`sims_sim::World::characters`]) at
/// the end.
const TICK_31478_29: &str = "387eded5b6d27220500d121b74d48bb67b17b6f2875c81a9e3e65a0111825476";
/// Where to start the C runtime's generator for House 69's load in track
/// 2's second run: state 1 after this many draws, fitted so that our
/// load's own 4,730 draws reach the recording's entry state (state 1 after
/// 405,850 draws). It is the offset for booting from the original's own
/// files with [`Lot::load_with`], so it stands for the open's import and
/// pools and for any of our load's draws the original makes earlier
/// (the indicators, the adult skeleton). That the generator ran on from
/// state 1 with no reseed is assumed, not observed.
pub(super) const FILE_BOOT_DRAWS: u32 = 401_120;
/// Where our open of run 2 starts the C runtime: state 1 after this many
/// draws, fitted so that the first pool person's GUID low word and traits
/// are the original's. It stands for startup, the neighborhood view and
/// the `Patch` import, which our open does not draw for. That the
/// generator ran on from state 1 with no reseed is assumed, not observed.
pub(super) const OPEN_DRAWS: u32 = 84_947;
/// The frames track 2's House 69 recordings drew: after updates 0 to 2,
/// 29, 59, 89, 101 and 102, then every 30th from 123
/// (`house69-ud2-ticks-20261120/watch.jsonl`, the frame watch outside
/// an update).
pub(super) const RECORDED_FRAMES: &str = "0,1,2,29,59,89,101,102,123+30";
/// The imported House 69's state at entry (format 32), a regression pin of
/// our run. Track 2's recording of it (`house69-ud2-ticks-20261120`)
/// differs at entry in object 2's last result; see the decision
/// `20261120-ud2-house-69-boots-from-the-originals-import.md` for what
/// the comparison reads and skips.
pub(super) const IMPORTED_69: &str =
    "ffd020edb61f09e4953b7efb5f5019cb0553148dfd23e5112071c8f411fb8ff6";
/// The same state's hash under snapshot format 31, which had no dirty
/// portrait types ([`sims_sim::World::dirty_portraits`]) at the end.
pub(super) const IMPORTED_69_31: &str =
    "1bc128440944c2a9bfd8dc189aaa51249ee96b3eb0187dc721dcad28e4519447";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
pub(super) const IMPORTED_69_30: &str =
    "9ca0dd8afe6c5b848be0d6cdd3c8b03c006e1f2d612843c1a6bb8fc02a6bccb0";
/// The same after 1000 ticks, with the recording's frames: a regression
/// pin, which differs from the recording's update 1000 in object 2's last
/// result.
pub(super) const IMPORTED_69_1000: &str =
    "125946e1704ba6aa9c044e84c013e7f1feeb215edc8aecf4a90492525d603038";
/// The same state's hash under snapshot format 31.
pub(super) const IMPORTED_69_1000_31: &str =
    "d0a4eeb7b002caf2bd1cf872c829a9517d11665cf5dc68a9cfd6c6a01c73c210";
/// The same state's hash under snapshot format 30.
pub(super) const IMPORTED_69_1000_30: &str =
    "8d0258ba3e1a8922a59f365ad4a4031d76a9365d97d20a264c1e039cd829a921";
/// The same at tick 43200, a whole day from the load.
const TICK_43200: &str = "df6eb544be87b93233011f355999ac9abb0c36dc5e914f2f7c0fe2f49967b19a";
/// The same state's hash under snapshot format 31.
const TICK_43200_31: &str = "c3b7a6b9a8180d9e5e6463ba4e3638313cdec8d52bdaae28918bb05ce987e915";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
const TICK_43200_30: &str = "b9a5b6ba4df149edcf1f7f68be72a6c2a02e4f692864bce1b543e062f29379e4";
/// The same state's hash under snapshot format 29, which had no person
/// types made while the game runs ([`sims_sim::World::characters`]) at
/// the end.
const TICK_43200_29: &str = "723a4322520c6497fcc6317247dd5079f2b4812e64bc11f7a114dbef7883c0bd";

#[test]
fn strict_mode_runs_the_goth_houses_whole_day() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    // The second answer is the adoption call's at tick 17707 (see below).
    let mut lot = Lot::load_viewed(
        &root,
        &house,
        &[3, 3],
        Frames::default(),
        Some(GOTH_VIEW_CENTRE),
    )
    .unwrap();
    assert_eq!(lot.view_centre(), Some(GOTH_VIEW_CENTRE));
    // The clock: globals 0, 5 and 6 are the hour, minute and second.
    let clock = |lot: &Lot| {
        let globals = &lot.world().globals;
        (globals[0], globals[5], globals[6])
    };
    assert_eq!(clock(&lot), (6, 30, 44));
    for _ in 1..=2703 {
        lot.step().unwrap();
    }
    assert_school_bus(&lot);
    for _ in 2704..=2881 {
        lot.step().unwrap();
        // At tick 2747 objects 12 and 334 run Special Effect, which sets
        // global 11. The idle call clears it after the update that set it
        // (0x46da98, 0x46dacc), so no update ends with it set.
        assert_eq!(lot.world().globals[11], 0);
    }
    assert_eq!(lot.world().hash_hex(), TICK_2881);
    assert_eq!(digest(&format_31_bytes(lot.world())), TICK_2881_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), TICK_2881_30);
    assert_eq!(digest(&format_29_bytes(lot.world())), TICK_2881_29);
    // Each update is two game seconds, 30 a game minute, so a day is
    // 43,200 updates.
    assert_eq!(clock(&lot), (8, 6, 46));
    for _ in 2882..=3432 {
        lot.step().unwrap();
    }
    assert_eq!(lot.world().hash_hex(), TICK_3432);
    assert_eq!(digest(&format_31_bytes(lot.world())), TICK_3432_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), TICK_3432_30);
    assert_eq!(digest(&format_29_bytes(lot.world())), TICK_3432_29);
    assert_eq!(clock(&lot), (8, 25, 8));
    for _ in 3433..=3602 {
        lot.step().unwrap();
    }
    assert_eq!(lot.world().hash_hex(), TICK_3602);
    assert_eq!(digest(&format_31_bytes(lot.world())), TICK_3602_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), TICK_3602_30);
    assert_eq!(digest(&format_29_bytes(lot.world())), TICK_3602_29);
    assert_eq!(clock(&lot), (8, 30, 48));
    // Tick 3603: object 354 (tree 0x1022) picks two neighbor records at
    // random, makes the person of each off the lot (Create New Object
    // Instance mode 6, flag 0x4) as objects 12 and 24, the lowest IDs
    // free, writes their person words 80 and 81, and removes them both;
    // they are deleted at the end of the update. The factory's signal
    // 0xe2 makes each a visitor (0x42a2b4), so each runs "init visitor"
    // (tree 0x200b), with its seven random draws.
    let tick = lot.step().unwrap();
    assert_eq!(tick.removed, [12, 24]);
    assert!(!lot.world().objects.contains_key(&12));
    assert!(!lot.world().objects.contains_key(&24));
    assert_eq!(lot.world().hash_hex(), TICK_3603);
    assert_eq!(digest(&format_31_bytes(lot.world())), TICK_3603_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), TICK_3603_30);
    assert_eq!(digest(&format_29_bytes(lot.world())), TICK_3603_29);
    // Each update to tick 4154 leaves the three random streams as track
    // 2's recording `goth-day-20261115` has them. At 4155 the recording's
    // global stream moves, and not here: taken to be the censor mosaic
    // drawn over person 18 (0x4ac707 → 0x4ac301), which the strict boot
    // does not draw (unverified). The lot and C runtime streams go on
    // matching under frames fitted to the recording (see the test after
    // this one). These are the
    // recording's values after 3603.
    let streams = |lot: &Lot| {
        let world = lot.world();
        (
            world.lot_rng.state(),
            world.global_rng.state(),
            world.crt_rng.state(),
        )
    };
    assert_eq!(streams(&lot), (3_752_373_095, 270_289_136, 2_930_731_800));
    for _ in 3604..=3912 {
        lot.step().unwrap();
    }
    assert_eq!(lot.world().hash_hex(), TICK_3912);
    assert_eq!(digest(&format_31_bytes(lot.world())), TICK_3912_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), TICK_3912_30);
    assert_eq!(digest(&format_29_bytes(lot.world())), TICK_3912_29);
    assert_eq!(clock(&lot), (8, 41, 8));
    for _ in 3913..=4154 {
        lot.step().unwrap();
    }
    // The recording's streams at 4154.
    assert_eq!(streams(&lot), (1_611_871_021, 270_289_136, 2_930_731_800));
    for _ in 4155..=9906 {
        lot.step().unwrap();
    }
    assert_eq!(lot.world().hash_hex(), TICK_9906);
    assert_eq!(digest(&format_31_bytes(lot.world())), TICK_9906_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), TICK_9906_30);
    assert_eq!(digest(&format_29_bytes(lot.world())), TICK_9906_29);
    assert_eq!(clock(&lot), (12, 0, 56));
    // The date: globals 1, 7 and 8 are the day, month and year, global 28
    // the days played.
    let date = |lot: &Lot| {
        let globals = &lot.world().globals;
        (globals[1], globals[7], globals[8], globals[28])
    };
    assert_eq!(date(&lot), (16, 6, 1997, 0));
    // Tick 15750: a person off the lot gets its model matrix at height 0
    // (0x45ee1d). Tick 17707: the neighbor controller (object 5, tree
    // 0x100b) has neighbor 24 call about adopting a baby, a dialog of
    // kind 1 (STR 301); strict mode answers it with the second load
    // answer, 3, "No". Tick 18170: object 26's route loses its stack
    // object and fails (0x45ae8d).
    for _ in 9907..=20186 {
        lot.step().unwrap();
    }
    assert_eq!(lot.world().hash_hex(), TICK_20186);
    assert_eq!(digest(&format_31_bytes(lot.world())), TICK_20186_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), TICK_20186_30);
    assert_eq!(digest(&format_29_bytes(lot.world())), TICK_20186_29);
    // Tick 24605: object 28's route ends while the person it asked to
    // move runs that action, which is cancelled as the player cancels a
    // running action (0x45d617).
    for _ in 20187..=31477 {
        lot.step().unwrap();
    }
    assert_eq!(clock(&lot), (23, 59, 58));
    // The values the house was saved with: the objects' (simulator
    // +0xa0) and the architecture's (+0xa4).
    let values = |lot: &Lot| {
        let budget = &lot.world().budget;
        (budget.objects_value, budget.architecture_value)
    };
    assert_eq!(values(&lot), (14660, 15277));
    // Tick 31478: the hours reach 24 and the day turns (0x46d3e9): the
    // date, the objects' daily update, the budget, and signal 0xdc.
    lot.step().unwrap();
    // The statistics work the objects' value out again after the objects
    // lost value for the day (unverified: the run has left the recording
    // by then). The run before Set To Next mode 3 followed a group's
    // links had 12653; before Find Location For mode 5 fixed its swapped
    // axes it had 12524. The architecture's value is worked out again
    // too (0x47b006 plus the objects that add to it, 0x416121): this
    // house's walls, floors and architecture objects come to the saved
    // 15277. The recording agrees on the mechanism: there a 1500-valued
    // architecture object is gone by update 25000, +0xa4 keeps 15277
    // until this update and then drops by exactly 1500, to 13777.
    assert_eq!(values(&lot), (12539, 15277));
    assert_eq!(lot.world().hash_hex(), TICK_31478);
    assert_eq!(digest(&format_31_bytes(lot.world())), TICK_31478_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), TICK_31478_30);
    assert_eq!(digest(&format_29_bytes(lot.world())), TICK_31478_29);
    assert_eq!((date(&lot), clock(&lot)), ((17, 6, 1997, 1), (0, 0, 0)));
    // Tick 37803: object 359 (tree 0x100a) makes an object ahead of its
    // stack object (Create New Object Instance mode 3, flags 0x19).
    for _ in 31479..=43200 {
        lot.step().unwrap();
    }
    // A whole day from the load: the clock is back where it started.
    assert_eq!(lot.world().hash_hex(), TICK_43200);
    assert_eq!(digest(&format_31_bytes(lot.world())), TICK_43200_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), TICK_43200_30);
    assert_eq!(digest(&format_29_bytes(lot.world())), TICK_43200_29);
    assert_eq!((date(&lot), clock(&lot)), ((17, 6, 1997, 1), (6, 30, 44)));
}

/// The Goth house under frames fitted to the recording
/// `goth-day-20261115`, which watched no frames: one after each of the
/// first three updates and after every 30th from 33 through 4143, then
/// after every 30th from 4154. The recording's frames drift against its
/// updates (see `docs/decisions/20261118-goth-day-frame-schedule.md`);
/// these two stretches are the ones its streams constrain, and the
/// schedule is unverified. A frame counts the rooms, and which updates
/// find them counted shows in the lot stream (at 5490 here).
#[test]
fn the_goth_day_under_the_recordings_frames_keeps_its_streams() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut after = vec![0, 1, 2, 3];
    after.extend((33..=4143).step_by(30));
    let frames = Frames {
        after,
        every: vec![(4154, 30)],
    };
    let mut lot = Lot::load_viewed(&root, &house, &[3, 3], frames, Some(GOTH_VIEW_CENTRE)).unwrap();
    let streams = |lot: &Lot| {
        let world = lot.world();
        (
            world.lot_rng.state(),
            world.global_rng.state(),
            world.crt_rng.state(),
        )
    };
    // The recording's lot and C runtime streams after each update named.
    // Its global stream is 270,289,136 through 4154 and moves from 4155,
    // taken to be the censor mosaic, which is not drawn here (unverified;
    // `docs/decisions/20261118-goth-day-global-draws-are-censor-mosaic.md`).
    // Nothing the port runs draws from it, so here it stays.
    let recorded: [(u32, u32, u32); 15] = [
        (4154, 1_611_871_021, 2_930_731_800),
        (5490, 629_487_932, 3_377_018_407),
        // At 6756 the recording's C runtime stream moves 1,920 draws as
        // a cat's skeleton is built, one skeleton's worth: the kat file was
        // read before (`sims_vm::READ_BEFORE_THE_FIRST_LOAD`).
        (6756, 1_545_421_094, 3_332_047_783),
        (10358, 2_810_847_759, 2_767_048_999),
        (13960, 2_153_618_513, 1_658_190_486),
        (16111, 3_053_854_566, 1_658_190_486),
        // Tick 16112: object 26's Burn moves person 18 to its tile's
        // centre, which resets an animator playing "A2O-panic-loop2". The
        // reset takes the playing clip off (0x592878); with the fade gate
        // clear it is not faded out (`Animator::clear_foreground`).
        (16112, 758_465_277, 1_658_190_486),
        // Another cat at 17562, one skeleton's worth again.
        (17562, 2_627_106_894, 750_951_283),
        // Tick 17929 (after this): person 18's tree 0x0189 takes a
        // neighbor out of its family (Generic Sims Call routine 6,
        // 0x44fc53).
        (17928, 387_178_320, 750_951_283),
        // Tick 21237: a person of the type 0xA23F4AEA is made, of the
        // adult skeleton only (1,392 draws). Its record took the person of
        // that type removed at 18072 (Remove Object Instance saves a
        // removed person into its record, 0x425a69), so its interests are
        // not low and no default traits are drawn.
        (21237, 3_454_917_543, 2_789_594_787),
        (24715, 3_833_359_413, 1_381_078_483),
        // Tick 24716: person 12 takes itself off the lot and then, before
        // its animator's tick, runs Go To Routing Slot, which reads its
        // animator. The step runs both ways, with and without the
        // animator's refresh at the take-off (0x58da12), and the two agree
        // (`docs/decisions/20261120-a-step-runs-both-ways-while-a-refresh-is-pending.md`).
        (24716, 2_341_770_929, 1_381_078_483),
        // Tick 24719: object 18's dialog shows a neighbor's portrait (icon
        // mode 2). Nobody of that cat's type is on the lot, so the
        // interface makes one and removes it at once (0x4e9652, 0x44123f):
        // one cat skeleton's worth of draws.
        (24719, 2_341_770_929, 226_159_443),
        // Tick 24766: a dog is made, one dog skeleton's worth (1,776): the
        // dog file was read before the load too.
        (24766, 3_051_544_665, 3_626_526_211),
        (36717, 2_118_795_333, 3_741_955_181),
    ];
    let mut tick = 0;
    for (at, lot_rng, crt) in recorded {
        while tick < at {
            if tick == 24718 {
                // At 24719 every start — including the four no-room tiles
                // (19,24; 23,31; 26,28; 26,31) via 0x4e9706 + BMP_ 2002 —
                // and view_centre = None all reach the exact same state.
                every_start_gives_one_state(&mut lot);
            }
            lot.step().unwrap();
            tick += 1;
        }
        assert_eq!(streams(&lot), (lot_rng, 270_289_136, crt), "after {at}");
    }
    // From 36718 this schedule's lot stream moves exactly one update
    // before the original's at 36718, 36929, 37058, 37126 and 37215 (the
    // value there is the original's at the next update), and matches again
    // at the next update. Those five are this schedule's
    // doing: the original drew frames at phase 25 from 28315 to 39595, not
    // 14, and under the frames it drew the lot stream matches at every
    // update of the day
    // (`the_goth_day_under_the_frames_the_original_drew_keeps_its_streams`).
    // `goth-day-20261115` itself draws the raccoon's 41445 and 41893 one
    // update early against the frame-watched recording, which this run
    // matches there: the two runs of the original differ, for a reason
    // not established (see
    // `docs/decisions/20261127-goth-late-day-rng-parity.md`). The C runtime
    // stream matches the recording's at every update of the day.
    //
    // At tick 39610 the raccoon (object 10) runs Special Effect with flag
    // 0x40 clear while everyone sleeps at idle speed 1000; message 0x10c
    // drops the lot back to normal speed 760 (0x44abda..0x44abee →
    // 0x4f684c..0x4f6873), matching `goth-day-20261115`'s update 39610.
    while tick < 39_609 {
        lot.step().unwrap();
        tick += 1;
    }
    assert_eq!(
        (lot.world().speed(), lot.world().return_speed()),
        (1000, 760)
    );
    lot.step().unwrap();
    tick += 1;
    assert_eq!(
        (lot.world().speed(), lot.world().return_speed()),
        (760, 760)
    );
    while tick < 40_494 {
        lot.step().unwrap();
        tick += 1;
    }
    assert_eq!(
        (lot.world().speed(), lot.world().return_speed()),
        (760, 760)
    );
    lot.step().unwrap();
    tick += 1;
    assert_eq!((lot.world().speed(), lot.world().return_speed()), (760, -1));
    // At tick 41446 the raccoon (object 10) runs Wander (tree 419 node 8:
    // Find Location For mode 5) and places its wander target (object 37,
    // GUID 0x000007C4) at [648, 312, 1] (tile (40, 19)), as the
    // frame-watched recording `goth-day-frame-20261121` does at 41446
    // (`goth-day-20261115` does it at 41445; the two runs of the original
    // differ there).
    while tick < 41_446 {
        lot.step().unwrap();
        tick += 1;
    }
    let wander = &lot.world().objects[&37];
    assert_eq!(wander.guid, 0x0000_07c4);
    assert_eq!(wander.position, [648, 312, 1]);
    while tick < 43_200 {
        lot.step().unwrap();
        tick += 1;
    }
    assert_eq!(
        streams(&lot),
        (5_524_294, 270_289_136, 2_700_240_999),
        "after 43200"
    );
}

/// The frames the original drew on the Goth day, as the frame-watched
/// recording `goth-day-frame-20261121` caught them (the draw guard set at
/// 0x4d1b60 between updates): `(first, last)` is a frame after `first`
/// and after every 30th update from it through `last`. The phase moves
/// with the original's wall clock.
const GOTH_DAY_FRAMES: [(u32, u32); 60] = [
    (0, 0),
    (1, 1),
    (2, 2),
    (3, 873),
    (901, 901),
    (902, 902),
    (903, 903),
    (923, 2723),
    (2747, 3437),
    (3458, 3488),
    (3494, 7304),
    (7321, 7321),
    (7322, 7322),
    (7340, 10700),
    (10712, 10712),
    (10713, 10713),
    (10728, 12978),
    (12986, 15296),
    (15298, 15298),
    (15299, 15329),
    (15341, 15341),
    (15358, 15598),
    (15611, 16451),
    (16474, 16564),
    (16567, 17917),
    (17929, 17929),
    (17930, 17990),
    (18007, 19177),
    (19194, 20004),
    (20032, 20032),
    (20033, 20093),
    (20102, 20102),
    (20103, 20103),
    (20129, 21149),
    (21153, 21243),
    (21246, 22356),
    (22374, 22374),
    (22375, 23065),
    (23089, 23149),
    (23151, 24711),
    (24719, 24719),
    (24720, 26100),
    (26103, 26103),
    (26104, 26104),
    (26127, 27927),
    (27948, 28218),
    (28219, 28309),
    (28315, 39595),
    (39609, 39609),
    (39610, 39610),
    (39611, 39611),
    (39640, 40480),
    (40495, 40495),
    (40496, 40496),
    (40507, 40537),
    (40539, 40749),
    (40766, 43646),
    (43655, 43655),
    (43656, 43656),
    (43676, 44186),
];

/// The SHA-256 of the frame-watched recording's lot and C runtime stream
/// states after each of its 44,200 updates, each as two little-endian
/// `u32`s in that order.
const GOTH_DAY_STREAMS: &str = "a637715181a34a398fd598eeac89ecf9cfa3f3137426d6f67f52bb4971dbdf78";

/// The Goth house under the frames the original drew
/// ([`GOTH_DAY_FRAMES`]): the lot and C runtime streams match the
/// original's after every update of the recorded 44,200, the late day
/// included (`docs/decisions/20261127-goth-late-day-rng-parity.md`). A
/// frame counts the rooms and clears queue flag 0x80, so the lot stream
/// depends on which updates a frame follows: under the fitted schedule
/// above it moves at five updates from 36718.
#[test]
fn the_goth_day_under_the_frames_the_original_drew_keeps_its_streams() {
    use sha2::Digest;
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let after = GOTH_DAY_FRAMES
        .iter()
        .flat_map(|&(first, last)| (first..=last).step_by(30))
        .collect();
    let frames = Frames {
        after,
        every: vec![],
    };
    let mut lot = Lot::load_viewed(&root, &house, &[3, 3], frames, Some(GOTH_VIEW_CENTRE)).unwrap();
    // The recording's lot and C runtime streams after some of its updates,
    // to say where a difference starts: every 4000th, the five the fitted
    // schedule moves, the out-of-update animator refresh at 40330 and the
    // raccoon's draws `goth-day-20261115` makes an update early.
    let named: BTreeMap<u32, (u32, u32)> = BTreeMap::from([
        (4000, (3_155_726_356, 2_930_731_800)),
        (8000, (338_639_505, 3_332_047_783)),
        (12000, (1_719_165_496, 2_767_048_999)),
        (16000, (3_136_581_033, 1_658_190_486)),
        (20000, (3_423_205_860, 750_951_283)),
        (24000, (721_853_175, 1_381_078_483)),
        (28000, (2_516_832_155, 3_190_147_790)),
        (32000, (3_196_126_627, 181_336_453)),
        (36000, (3_381_790_592, 881_272_253)),
        (36717, (2_118_795_333, 3_741_955_181)),
        (36718, (2_118_795_333, 3_741_955_181)),
        (36929, (213_478_759, 3_741_955_181)),
        (37058, (494_340_820, 3_741_955_181)),
        (37126, (3_914_581_231, 3_741_955_181)),
        (37215, (2_261_443_906, 3_741_955_181)),
        (40000, (1_247_714_781, 2_700_240_999)),
        (40330, (889_985_465, 2_700_240_999)),
        (40331, (1_448_996_191, 2_700_240_999)),
        (41445, (1_218_798_765, 2_700_240_999)),
        (41446, (576_479_792, 2_700_240_999)),
        (41893, (173_888_586, 2_700_240_999)),
        (43200, (5_524_294, 2_700_240_999)),
        (44000, (3_107_368_753, 1_813_896_902)),
        (44200, (1_033_384_786, 1_813_896_902)),
    ]);
    let mut streams = sha2::Sha256::new();
    for update in 1..=44_200 {
        lot.step().unwrap();
        let world = lot.world();
        let (lot_rng, crt) = (world.lot_rng.state(), world.crt_rng.state());
        if let Some(&theirs) = named.get(&update) {
            assert_eq!((lot_rng, crt), theirs, "after {update}");
        }
        streams.update(lot_rng.to_le_bytes());
        streams.update(crt.to_le_bytes());
    }
    let ours: String = streams
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(ours, GOTH_DAY_STREAMS);
}

// The Newbies' pins follow Remove Object Instance saving a removed
// person into its neighborhood record (0x451bee, 0x425a69;
// docs/decisions/20261119-generic-sims-call-6-and-the-saved-neighbor-record.md):
// with that save left out, the earlier pins all held.
