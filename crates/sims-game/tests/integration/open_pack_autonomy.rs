//! The open pack's Sims live on their own: left alone, both walk from
//! object to object, choosing by their motives, and the lot runs on
//! without a stop, an error, a dialog, or a Sim stuck on one thing.

use crate::common::open_pack_game;
use sims_game::game::Game;
use std::collections::{BTreeMap, BTreeSet};

/// The needs: energy, comfort, hunger, hygiene, bladder, social and fun
/// (room scores the surroundings, and mood is computed from the rest).
const NEEDS: [usize; 7] = [5, 6, 7, 8, 9, 14, 15];

/// How often (in ticks) the watch samples the Sims.
const SAMPLE: u32 = 25;

/// What one Sim did over a watched run.
#[derive(Debug, Default)]
struct Life {
    /// The objects (by GUID) whose interactions it ran.
    used: BTreeSet<u32>,
    /// Interactions started (a new active uid).
    starts: u32,
    /// The longest stretch (in ticks) one interaction stayed active.
    longest_hold: u32,
    /// Tiles walked, sample to sample.
    walked: f64,
    /// The lowest need seen, and which.
    lowest: i32,
    lowest_motive: usize,
    last_uid: i32,
    held: u32,
    last_pos: Option<[i32; 2]>,
}

/// Runs `ticks` ticks with nobody at the controls, sampling the household
/// every [`SAMPLE`] ticks. Every sample checks the lot ran every tick (no
/// stop), shows no dialog, and logged no error.
fn live(game: &mut Game, ticks: u32) -> BTreeMap<u16, Life> {
    let sims: Vec<u16> = game
        .lot()
        .world()
        .objects
        .iter()
        .filter(|(_, o)| o.person.is_some())
        .map(|(&id, _)| id)
        .collect();
    assert_eq!(sims.len(), 2, "the open pack's household");
    let mut lives: BTreeMap<u16, Life> = sims
        .iter()
        .map(|&id| {
            (
                id,
                Life {
                    lowest: i32::MAX,
                    ..Life::default()
                },
            )
        })
        .collect();
    let mut at = 0;
    while at < ticks {
        let ran = game.run(SAMPLE);
        assert_eq!(
            ran,
            SAMPLE,
            "the lot stopped at tick {at}: {:?} (asking: {:?})",
            game.stopped(),
            game.asking().map(|a| a.shown.object)
        );
        at += ran;
        assert!(game.errors().is_empty(), "tick {at}: {:?}", game.errors());
        assert!(
            game.asking().is_none(),
            "tick {at}: a Sim's own choice asks"
        );
        let world = game.lot().world();
        for (&id, life) in &mut lives {
            let sim = &world.objects[&id];
            let person = sim.person.as_ref().expect("a person");
            let pos = [sim.position[0], sim.position[1]];
            if let Some(last) = life.last_pos {
                let dx = f64::from(pos[0] - last[0]) / 16.0;
                let dy = f64::from(pos[1] - last[1]) / 16.0;
                life.walked += (dx * dx + dy * dy).sqrt();
            }
            life.last_pos = Some(pos);
            let active = &person.active;
            if active.uid != 0 && active.uid == life.last_uid {
                life.held += SAMPLE;
            } else {
                life.held = 0;
                if active.uid != 0 {
                    life.starts += 1;
                }
            }
            life.last_uid = active.uid;
            life.longest_hold = life.longest_hold.max(life.held);
            if active.action != 0
                && let Some(target) = u16::try_from(active.target)
                    .ok()
                    .and_then(|t| world.objects.get(&t))
                && target.person.is_none()
            {
                life.used.insert(target.guid);
            }
            for m in NEEDS {
                if (person.motives[m] as i32) < life.lowest {
                    life.lowest = person.motives[m] as i32;
                    life.lowest_motive = m;
                }
            }
        }
    }
    lives
}

#[test]
fn the_open_pack_sims_walk_from_object_to_object_on_their_own() {
    let mut game = open_pack_game();
    let lives = live(&mut game, 4_000);
    for (sim, life) in &lives {
        assert!(
            life.used.len() >= 5,
            "Sim {sim} used only {:x?}: {life:?}",
            life.used
        );
        assert!(life.walked >= 15.0, "Sim {sim} hardly walked: {life:?}");
        // Neither thrashing between choices (a start every few ticks) nor
        // stuck on one (a sleep is the longest thing a Sim does).
        assert!(
            (6..=4_000 / 60).contains(&life.starts),
            "Sim {sim}'s choices: {life:?}"
        );
        assert!(life.longest_hold <= 2_000, "Sim {sim} is stuck: {life:?}");
        assert!(life.lowest >= 0, "Sim {sim} is left in need: {life:?}");
    }
}

/// A long run, past the tick (26,281) where the old starter Sim's Main,
/// spinning in its wait for input without yielding, ran an object out of
/// instruction budget and stopped the lot.
#[test]
fn the_open_pack_lot_runs_past_a_full_day_without_a_fault() {
    let mut game = open_pack_game();
    let lives = live(&mut game, 28_000);
    for (sim, life) in &lives {
        assert!(life.used.len() >= 8, "Sim {sim}: {life:?}");
        assert!(life.longest_hold <= 2_000, "Sim {sim} is stuck: {life:?}");
        assert!(life.lowest >= 0, "Sim {sim} is left in need: {life:?}");
    }
}
