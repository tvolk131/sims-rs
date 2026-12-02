//! Drawing a person's animator and posture base clips.

use super::*;

fn draw(fx: &mut Fixture) -> Result<(), sims_vm::Fault> {
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.draw_frame(&mut fx.world, 1)
}

/// The standing Sim after its first tick, turned part of the way from
/// direction 2 towards 3 as a turn leaves it.
fn turning() -> Fixture {
    let mut fx = standing();
    tick(&mut fx).unwrap();
    // The fixture's definition word 102 (1102) has bit 3, which makes the
    // body follow person word 8.
    sim_definition(&mut fx)[102] &= !8;
    let a = fx.world.animators.get_mut(&SIM).unwrap();
    assert!(a.undrawn);
    a.position[2] = F32::from_bits(0x4010_0000);
    a.destination[2] = F32::from_bits(0x4040_0000);
    fx
}

#[test]
fn the_first_draw_places_the_animator_again() {
    // 0x590c05: byte +0xdb unsets the position (0x589361), and the
    // placement (0x592132) puts the person's tile and direction into the
    // position and the destination.
    let mut fx = turning();
    fx.sim_mut().data[1] = 5;
    draw(&mut fx).unwrap();
    let a = &fx.world.animators[&SIM];
    assert!(!a.undrawn);
    let bits = |v: [F32; 3]| v.map(F32::to_bits);
    let placed = [0x42c8_0000, 0x4348_0000, 0x40a0_0000];
    assert_eq!(bits(a.position), placed);
    assert_eq!(bits(a.destination), placed);
    // Later draws change nothing.
    let a = fx.world.animators.get_mut(&SIM).unwrap();
    a.position[2] = F32::from_bits(0x4010_0000);
    let before = fx.world.hash();
    draw(&mut fx).unwrap();
    assert_eq!(fx.world.hash(), before);
}

#[test]
fn a_person_the_view_does_not_draw_keeps_its_animator() {
    // 0x4ab56d: tiles 1 to the lot's size minus 2, and the level shown.
    for position in [[8, 200, 1], [100, 16 * 63, 1], [100, 200, 2]] {
        let mut fx = turning();
        fx.sim_mut().position = position;
        fx.sim_mut().person.as_mut().unwrap().data[40] = 0;
        let before = fx.world.hash();
        draw(&mut fx).unwrap();
        assert_eq!(fx.world.hash(), before, "{position:?}");
    }
    // One level up, with person word 40 set, it is drawn.
    let mut fx = turning();
    fx.sim_mut().position = [100, 200, 2];
    fx.sim_mut().person.as_mut().unwrap().data[40] = 1;
    draw(&mut fx).unwrap();
    assert!(!fx.world.animators[&SIM].undrawn);
}

#[test]
fn a_draw_reads_the_appearance_and_clears_the_body_word() {
    // Byte +0xd8 reads the appearance (person words 22 and 23 become 0);
    // with person word 65 bit 1 or 2, word 8 becomes 0 (0x58a2e5).
    let mut fx = turning();
    fx.world.animators.get_mut(&SIM).unwrap().profile_stale = true;
    let person = fx.sim_mut().person.as_mut().unwrap();
    (person.data[22], person.data[8], person.data[65]) = (4, 3, 2);
    draw(&mut fx).unwrap();
    let person = fx.sim().person.as_ref().unwrap();
    assert_eq!((person.data[22], person.data[8]), (0, 0));
    assert!(!fx.world.animators[&SIM].profile_stale);
    // Without those bits word 8 stays.
    let mut fx = turning();
    let person = fx.sim_mut().person.as_mut().unwrap();
    (person.data[8], person.data[65]) = (3, 1);
    draw(&mut fx).unwrap();
    assert_eq!(fx.sim().person.as_ref().unwrap().data[8], 3);
}

#[test]
fn what_a_draw_does_not_port_fails_loudly() {
    let failed = |fx: &mut Fixture| match draw(fx).unwrap_err().trap.into_kind() {
        sims_vm::TrapKind::Unsupported(message) => message,
        other => panic!("{other:?}"),
    };
    // The skin waits for its update on a later draw (when byte +0xd9 is not
    // known to be set; the first draw sets +0xd9 at 0x58939e and updates it).
    let mut fx = turning();
    let a = fx.world.animators.get_mut(&SIM).unwrap();
    a.undrawn = false;
    a.skin_dirty = true;
    assert!(failed(&mut fx).contains("skin"));
    // Drawn before, and not placed.
    let mut fx = turning();
    let a = fx.world.animators.get_mut(&SIM).unwrap();
    a.undrawn = false;
    a.position[0] = UNSET;
    assert!(failed(&mut fx).contains("+0xda"));
    // A body that follows word 8 (`0x58a1ed`) is ported via `outfits::dress_person`.
    let mut fx = turning();
    sim_definition(&mut fx)[102] |= 8;
    fx.sim_mut().person.as_mut().unwrap().data[8] = 1;
    draw(&mut fx).unwrap();
    assert_eq!(fx.sim().person.as_ref().unwrap().data[8], 1);
    // The type in the view's second list.
    let mut fx = turning();
    sim_definition(&mut fx)[101] |= 2;
    assert!(failed(&mut fx).contains("second list"));
}

/// The standing Sim sitting (posture 1) with its base layer free to start:
/// definition word 102 clear, person word 64 clear, and an adult, so its
/// clips are named by the global file's adult tables (152 and 153).
/// Names posture 0's base clip (its clip 3) [`CLIP`], in the global
/// table 150, for an adult whose word 64 is clear.
pub(super) fn name_standing_clip(fx: &mut Fixture) {
    let person = fx.sim_mut().person.as_mut().unwrap();
    person.data[58] = 30;
    person.data[64] = 0;
    fx.program
        .libraries
        .get_mut(&GLOBAL)
        .unwrap()
        .strings
        .insert(
            150,
            vec![String::new(), String::new(), String::new(), CLIP.into()],
        );
}

fn sitting(name: &str) -> Fixture {
    let mut fx = standing();
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .definitions
        .get_mut(&128)
        .unwrap()[102] = 0;
    let person = fx.sim_mut().person.as_mut().unwrap();
    person.data[0] = 1;
    person.data[58] = 30;
    person.data[64] = 0;
    for table in [152, 153] {
        fx.program
            .libraries
            .get_mut(&GLOBAL)
            .unwrap()
            .strings
            .insert(table, vec![String::new(), name.into()]);
    }
    fx
}

#[test]
fn the_base_update_keeps_a_scripts_clip_until_the_posture_changes() {
    // 0x590430 for a standing Sim whose definition word 102 lets the base
    // layer start, with a clip Animate Sim put in the base slot.
    let script = || Base::Script {
        clip: CLIP.into(),
        reverse: false,
        start: 0,
    };
    let base_after = |kind: i16, noted: i32, flags: i16| {
        let mut fx = standing();
        sim_definition(&mut fx)[102] = flags;
        name_standing_clip(&mut fx);
        fx.sim_mut().person.as_mut().unwrap().data[65] = kind;
        fx.world.animators.insert(
            SIM,
            sims_sim::animator::Animator {
                posture: noted,
                base: script(),
                ..LOADED
            },
        );
        let mut layer = Layer::start(CLIP, F32::from_bits(HUNDRED), 4, true, 0, false, 0);
        layer.mode = 1;
        layer.priority = -10;
        fx.world.base_layers.insert(SIM, layer);
        tick(&mut fx).unwrap();
        let a = &fx.world.animators[&SIM];
        (a.base.clone(), a.posture)
    };
    // A person of kind at most 1 keeps it while the posture is the one
    // noted.
    assert_eq!(base_after(0, 0, 0), (script(), 0));
    assert_eq!(base_after(1, 0, 0), (script(), 0));
    // Any other kind has it replaced by the posture's clip.
    assert_eq!(base_after(2, 0, 0), (Base::Posture, 0));
    // Another posture noted clears it, and the posture's clip starts.
    assert_eq!(base_after(0, 1, 0), (Base::Posture, 0));
    // With bit 2 of word 102 set, it is cleared and nothing starts; with
    // the posture unchanged, it stays whatever the kind.
    assert_eq!(base_after(0, 1, 4), (Base::Empty, 1));
    assert_eq!(base_after(2, 0, 4), (script(), 0));
    // The reset (0x589220) empties the slot too.
    let mut a = sims_sim::animator::Animator {
        base: script(),
        ..LOADED
    };
    a.reset().unwrap();
    assert!(a.base == Base::Empty && a.skin_dirty);
}

#[test]
fn postures_1_and_2_start_their_base_clip_once_it_is_found() {
    // Posture 1's base clip is its clip 1, found without timed events: the
    // base layer starts.
    let mut fx = sitting(CLIP);
    assert!(
        fx.world
            .animators
            .get(&SIM)
            .is_none_or(|a| a.base == Base::Empty)
    );
    tick(&mut fx).unwrap();
    let animator = &fx.world.animators[&SIM];
    assert_eq!((animator.posture, &animator.base), (1, &Base::Posture));
    // A clip with no name starts nothing (0x5904af): the posture is noted
    // and the slot stays empty. A name no file holds fails loudly
    // (0x59dc32). A clip with timed events starts.
    let mut fx = sitting("");
    tick(&mut fx).unwrap();
    let animator = &fx.world.animators[&SIM];
    assert_eq!((animator.posture, &animator.base), (1, &Base::Empty));
    assert!(!fx.world.base_layers.contains_key(&SIM));
    let mut fx = sitting("a-clip-no-file-holds");
    assert!(tick(&mut fx).unwrap_err().to_string().contains("0x59dc32"));
    let mut fx = sitting(CLIP);
    fx.program.animations.insert(
        "test.far",
        Clip {
            name: CLIP.into(),
            skill: SKILL.into(),
            duration: HUNDRED,
            distance: 0,
            moving: false,
            frames: 4,
            motions: 1,
            tracks: vec![track(&[(0, &[("xevt", "1")])])],
            channels: Vec::new(),
            samples: [0, 0],
        },
    );
    tick(&mut fx).unwrap();
    assert_eq!(fx.world.animators[&SIM].base, Base::Posture);
    assert_eq!(fx.world.base_layers[&SIM].clip, CLIP);
    // Posture 2's base clip is its clip 2, not clip 1: with the name at
    // clip 2 the layer starts, and with it at clip 1 only, clip 2 has no
    // name.
    for (names, found) in [(["", "x", CLIP], true), (["", CLIP, ""], false)] {
        let mut fx = sitting("");
        fx.sim_mut().person.as_mut().unwrap().data[0] = 2;
        for table in [152, 153] {
            fx.program
                .libraries
                .get_mut(&GLOBAL)
                .unwrap()
                .strings
                .insert(table, names.iter().map(|n| n.to_string()).collect());
        }
        tick(&mut fx).unwrap();
        let animator = &fx.world.animators[&SIM];
        let base = if found { Base::Posture } else { Base::Empty };
        assert_eq!((animator.posture, &animator.base), (2, &base));
    }
}

#[test]
fn a_seated_animator_clears_a_clip_still_playing_and_stops_walking() {
    // States 1 and 2 (0x58f0eb, 0x58f12e): the foreground clip is cleared
    // and the base layer brought up to date, then the animator stops
    // walking. In state 1, person word 78 holds the clip.
    let seated = |state: i32, hold: i16| {
        let mut fx = standing();
        fx.sim_mut().person.as_mut().unwrap().data[78] = hold;
        fx.world.animators.insert(
            SIM,
            sims_sim::animator::Animator {
                state,
                walking: true,
                foreground: Some(layer(0)),
                ..LOADED
            },
        );
        tick(&mut fx).unwrap();
        let a = &fx.world.animators[&SIM];
        (a.foreground.is_some(), a.walking, a.state)
    };
    assert_eq!(seated(1, 0), (false, false, 1));
    assert_eq!(seated(2, 0), (false, false, 2));
    assert_eq!(seated(1, 1), (true, false, 1));
    assert_eq!(seated(2, 1), (false, false, 2));
}
