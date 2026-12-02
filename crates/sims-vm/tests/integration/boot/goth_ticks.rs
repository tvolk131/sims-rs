//! The Goth house to tick 33, and its footsteps.

use super::*;

/// `sims boot <install> UserData/Houses/House05.iff --ticks 33 --answers 3`
/// gives this hash with the default frames (snapshot format 32).
const TICK_33: &str = "7fc16846136f3dd5b18a941d4173446d42a799451883d990ed10534b5e994e6d";
/// The same state's hash under snapshot format 31, which had no dirty
/// portrait types ([`sims_sim::World::dirty_portraits`]) at the end.
const TICK_33_31: &str = "2b92c91c5b17dc809efe537e4ee8eaf58c9472ed6bc6f59147f5b785a0c856d8";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
const TICK_33_30: &str = "cb8c3c739e9152c4ce5e52dcb00917ed3f442f693da2236eb83e228e70821af2";
/// The same state's hash under snapshot format 29, which had no person
/// types made while the game runs ([`sims_sim::World::characters`]) at
/// the end.
const TICK_33_29: &str = "2638e19cbc85b069bb535a578ad198636d1fac4c136ef9e14276ace6349a3e76";
/// The same state's hash under snapshot format 28, which had no record
/// of the people whose animator was asked to stop its route
/// ([`sims_sim::World::stops_asked`]) at the end.
const TICK_33_28: &str = "d80e6bce974c4dee88c971c085394f566f7c27a277ad53e87c92d9d43b24767b";
/// The same state's hash under snapshot format 28 before the load kept
/// the people's saved head targets ([`without_saved_targets`]).
const TICK_33_UNTARGETED: &str = "52c4c0712c1a4f0ada5ca1de5ff4c150f7679011940a83d2d94549f4ce657941";
/// The same state's hash under snapshot format 27, which had no poses
/// the load left in the skins ([`sims_sim::World::held_poses`]) either.
const TICK_33_27: &str = "b589af8b447c8423b2eccc225c5369afb447769147e0eccc8f7948b5e85d742f";
/// The same state's hash under snapshot format 26, which had no
/// neighborhood data words ([`sims_sim::World::neighborhood_data`]) at
/// the end.
const TICK_33_26: &str = "6d75241b287a461413772353407deaa478c650786a071f394af53a0615877c17";
/// The same state's hash under snapshot format 25, which had no record of
/// the bones the skins moved ([`sims_sim::World::translated_bones`])
/// either.
const TICK_33_25: &str = "d1597b36e4f366b626771f3bdadc24971d9d3d3293cdb3971c0ff1c2070fbe4a";
/// The same state's hash under snapshot format 24, which had no base
/// layers ([`sims_sim::World::base_layers`]) either.
const TICK_33_24: &str = "f168838ed577652092d9d0f63d73c673ae6e35aa611cd7ce9b7763b1b1590016";
/// The same state's hash under snapshot format 23, which had no headlines
/// ([`sims_sim::World::headlines`]) either.
const TICK_33_23: &str = "9793d7b1dbe85cc28bdee601c5c48a3311c0b360188a34f9b1ce3a1fc1e24246";
/// The same state's hash under snapshot format 22, which had no families
/// ([`sims_sim::World::families`]) either.
const TICK_33_22: &str = "df613032818282316988f8f6da93c53ece0e93eb12e268c6f5b40b1f994f96e7";

/// `sims boot <install> UserData/Houses/House05.iff --ticks 1103 --answers
/// 3` gives this hash, the tick before the salesman leaves.
pub(super) const TICK_1103: &str =
    "eedfc4514d339f5974e74f2cc8a9dfe7abf046ce1182fbd67ce1d1bfd280785b";
/// The same state's hash under snapshot format 31, which had no dirty
/// portrait types ([`sims_sim::World::dirty_portraits`]) at the end.
pub(super) const TICK_1103_31: &str =
    "251262c7f68366bcb78e52134c37caa134bacd0ae674168202b5ef99fb328bdf";
/// The same state's hash under snapshot format 30, which had no person
/// types whose portrait the interface built ([`sims_sim::World::portraits`])
/// at the end.
pub(super) const TICK_1103_30: &str =
    "2de410b64f9b2ea57d1a1baad6eec85d655dd106c74a9465548b9a4590ffffe5";
/// The same state's hash under snapshot format 29, which had no person
/// types made while the game runs ([`sims_sim::World::characters`]) at
/// the end.
pub(super) const TICK_1103_29: &str =
    "ff408bffa41b5e0634b688f511ed9efc8c162313cea6d17ad4d541fd6c84c413";
/// The same state's hash under snapshot format 28, which had no record
/// of the people whose animator was asked to stop its route
/// ([`sims_sim::World::stops_asked`]) at the end.
pub(super) const TICK_1103_28: &str =
    "40fd32a2e877c42ba2d8a3a75dc2f73283306330384ce5b0f887b857b502e7a4";
/// The same state's hash under snapshot format 27, which had no poses
/// the load left in the skins ([`sims_sim::World::held_poses`]) either.
pub(super) const TICK_1103_27: &str =
    "28cd08590f881bc7a17d6ae7b2257646d155f43c4a5897bf2bad690686daf806";
/// The same state's hash under snapshot format 26.
pub(super) const TICK_1103_26: &str =
    "eba032ce275585a0e57d3ffaefe893019846999da12efe090fce4c12cd8d24c1";
/// The same state's hash under snapshot format 25.
pub(super) const TICK_1103_25: &str =
    "e6694cc922b8164e7ef3c8b690ca9cf67a1037b21568fa7bc944e4997d9c00b5";
/// The same state's hash under snapshot format 24.
pub(super) const TICK_1103_24: &str =
    "29bcebd6b87a9b15b737861bf8b4f7ebe13a6f2307607f4b18930f6002653f03";

/// The tile the Goth day's boots give for the house view's centre
/// ([`Lot::load_viewed`], [`Lot::set_view_centre`]): the lot's middle tile. It is a stand-in
/// start tile, not the original's camera. Every start — including the four
/// no-room starts (`19,24`, `23,31`, `26,28`, `26,31`), which remove the cat
/// unput (`0x4e9706`) and fall back to `BMP_` 2002 (`0x4e9260`, no second
/// build at `0x4e938c`) — as well as `view_centre = None` reaches the exact
/// same state ([`every_start_gives_one_state`]).
/// Which camera the original opens the Goths' house with is not traced.
pub(super) const GOTH_VIEW_CENTRE: [i8; 2] = [32, 32];

#[test]
fn the_goth_house_steps_to_tick_33() {
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    assert!(lot.load_report().stopped.is_none());
    assert!(lot.load_report().finished.is_some());
    // The house saved camera direction 0, and the comparison harness saw
    // it open at rotation 0; Generic Sims Call 12 reads it.
    assert_eq!(lot.view_rotation(), 0);
    let loaded = lot.world().clone();
    let start = lot.world().ticks;
    for tick in 1..=33 {
        lot.step().unwrap();
        assert_eq!(lot.ticks(), tick);
        assert_eq!(lot.world().ticks, start.wrapping_add(tick));
    }
    // The family panel redraws after each update, so the Goth family's
    // friend count is up to date, as in every capture of the original.
    let goths = lot.world().families.iter().find(|f| f.id == 5).unwrap();
    assert_eq!((goths.friends, goths.stale), (0, false));
    // No headline shows.
    assert!(lot.world().headlines.is_empty());
    // The routing history: the five earlier days are the save's, and
    // today's went up by a sample for each of the three members at each
    // of the three tenth ticks.
    let (before, after) = (loaded.routing_history(), lot.routing_history());
    assert_eq!(after.history, before.history);
    let sampled = after.today.total - before.today.total;
    assert_eq!(
        (sampled, after.today.routing - before.today.routing),
        (9, 0)
    );
    assert_eq!(after.totals().total, before.totals().total + sampled);
    assert_eq!(lot.world().hash_hex(), TICK_33);
    assert_eq!(digest(&format_31_bytes(lot.world())), TICK_33_31);
    assert_eq!(digest(&format_30_bytes(lot.world())), TICK_33_30);
    assert_eq!(digest(&format_29_bytes(lot.world())), TICK_33_29);
    assert_eq!(digest(&format_28_bytes(lot.world())), TICK_33_28);
    // A person whose head has not measured since the load still holds the
    // target the save held; without them it is the state pinned before.
    let old = without_saved_targets(lot.world(), &loaded);
    assert_eq!(digest(&format_28_bytes(&old)), TICK_33_UNTARGETED);
    assert_eq!(digest(&format_27_bytes(&old)), TICK_33_27);
    assert_eq!(digest(&format_26_bytes(&old)), TICK_33_26);
    assert_eq!(digest(&format_25_bytes(&old)), TICK_33_25);
    let mut bytes = format_24_bytes(&old);
    assert_eq!(digest(&bytes), TICK_33_24);
    let headlines = postcard::to_allocvec(&old.headlines).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - headlines.len()), headlines);
    assert_eq!(digest(&bytes), TICK_33_23);
    let families = postcard::to_allocvec(&old.families).unwrap();
    assert_eq!(bytes.split_off(bytes.len() - families.len()), families);
    assert_eq!(digest(&bytes), TICK_33_22);
}

#[test]
fn the_goths_footsteps_sound_of_what_they_walk_on() {
    // A clip's "footstep" events play a sound picked from the surface
    // under the walker (0x5915e1, `footsteps.rs`), and noting them leaves
    // the lot where TICK_33 has it.
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = PathBuf::from(root);
    let house = root.join("UserData/Houses/House05.iff");
    let mut lot = Lot::load(&root, &house, &[3], Frames::default()).unwrap();
    let mut steps = std::collections::BTreeMap::<String, usize>::new();
    for tick in 1..=400 {
        let update = lot.step().unwrap();
        if tick == 33 {
            assert_eq!(lot.world().hash_hex(), TICK_33);
        }
        for sound in update.sounds {
            if let sims_vm::SoundEvent::Play { name, .. } = sound
                && name.starts_with("footstep_")
            {
                *steps.entry(name).or_default() += 1;
            }
        }
    }
    // Our own count, pinned (no capture of the original's sounds).
    let pinned = [
        ("footstep_hard", 10),
        ("footstep_medium", 6),
        ("footstep_soft", 14),
        ("footstep_terrain", 33),
    ];
    assert_eq!(
        steps,
        pinned.map(|(n, c)| (n.to_owned(), c)).into_iter().collect()
    );
    let known = [
        "hard",
        "medium",
        "soft",
        "terrain",
        "plant",
        "trash",
        "ash",
        "roach",
        "puddle",
        "pool_swim_stroke",
        "snow",
    ];
    for name in steps.keys() {
        let word = name
            .trim_start_matches("footstep_")
            .trim_end_matches("_noshoe");
        assert!(known.contains(&word), "{name}");
    }
}
