//! Fixtures several modules' unit tests share: a household member with
//! nothing set, and a person object on the lot with given person data.

use crate::household::{Resident, Work};
use sims_formats::saved_objects::{Interaction, Person};

/// A household member with only its object ID (and the same GUID) set:
/// every motive, skill, word and flag 0, false or empty. Tests set what
/// they read with struct update syntax.
pub(crate) fn blank_resident(object: u16) -> Resident {
    Resident {
        object,
        guid: u32::from(object),
        motives: [0.0; 16],
        personality: [0; 5],
        zodiac: None,
        skills: [0; 6],
        job: [0; 2],
        has_career: false,
        needs: [0; 6],
        child: false,
        school_age: false,
        female: false,
        pet: false,
        pet_kind: None,
        performance: 0,
        school_grade: String::new(),
        fame_score: 0,
        fame_level: 0,
        fame_title: String::new(),
        fame_needs: [0; 6],
        fame_friends_text: String::new(),
        work: Work::default(),
        interests: [0; 19],
        portrait_words: [0; 2],
        sign_word: 0,
    }
}

/// An interaction slot with nothing in it (table index -1).
fn idle_interaction() -> Interaction {
    Interaction {
        join: 0,
        uid: 0,
        caller: 0,
        target: 0,
        icon: 0,
        table_index: -1,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    }
}

/// A person with person data `data`, idle (the active and last
/// interactions empty) and otherwise zeroed.
fn idle_person(data: Vec<i16>) -> Person {
    Person {
        animation_events: 0,
        engaged: 0,
        appearance: Default::default(),
        accessories: Vec::new(),
        animations: Default::default(),
        routing_state: 0,
        floats: [0.0; 9],
        previous_motives: [0.0; 16],
        motives: [0.0; 16],
        data,
        routing_frames: 0,
        active: idle_interaction(),
        last: idle_interaction(),
        queue: Vec::new(),
        object_uses: Vec::new(),
        motive_deltas: Vec::new(),
    }
}

/// Object `id` of `guid` (128 zero object-data words, unselected) as an
/// idle person with person data `data`.
pub(crate) fn person_object(id: u16, guid: u32, data: Vec<i16>) -> sims_sim::Object {
    let mut object = crate::house::tests::object(id, guid, 0, 0);
    object.person = Some(Box::new(idle_person(data)));
    object
}
