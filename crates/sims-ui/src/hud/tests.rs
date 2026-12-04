//! The live-mode panel tests and their shared fixtures.

use super::draw::meter;
use super::panels::{
    HOUSE_FONT, JOB_SKILL_BUTTON, RATING_BARS, SKILL_BAR, SKILL_FONT, TRAIT_FONT, house_labels,
    job_layout, job_title, tall_panel, trait_rows,
};
use super::relationships::{
    BAR_BASE, BAR_GREEN, NUMBER_BACK, RELATION_FONT, blend565, relation_colors,
};
use super::work::{
    CAREER_ROWS, TITLE_BOTTOM, WORK_FONTS, WORK_LEFT, WORK_WIDTH, performance_name, work_icon,
};
use super::*;
use crate::household::Resident;

mod balloons;
mod cluster;
mod job;
mod parity;
mod strip;
mod subpanels;

fn snapshot() -> Snapshot {
    Snapshot {
        hour: 6,
        minute: 30,
        funds: 2542,
        show_money: true,
        paused: false,
        idle_speed: false,
        residential: true,
        emergency_active: false,
        residents: [21, 18, 16]
            .into_iter()
            .map(|object| Resident {
                object,
                guid: u32::from(object),
                motives: [50.; 16],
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
            })
            .collect(),
        selected: Some(21),
        selected_guid: None,
        family_friends: 0,
        cluster_friends: 0,
        relations: Vec::new(),
        superstar: false,
        house: crate::house::House::default(),
        inventory: Vec::new(),
    }
}

/// Art with an 8-point font of one glyph, "M": 3 by 4, solid.
fn art_with_a_font() -> Art {
    let mut art = Art::default();
    art.insert_font(
        8,
        Font::new(sims_formats::ffn::Font {
            flags: 0,
            glyphs: vec![sims_formats::ffn::Glyph {
                code: u16::from(b'M'),
                width: 3,
                height: 4,
                atlas_x: 0,
                atlas_y: 0,
                first_bearing: 0,
                bearing_x: 0,
                bearing_y: 0,
            }],
            width: 3,
            height: 4,
            coverage: vec![15; 12],
        }),
    );
    art
}

/// An image of one color.
fn solid(width: u32, height: u32, rgb: [u8; 3]) -> Image {
    Image {
        width,
        height,
        rgba: [rgb[0], rgb[1], rgb[2], 255].repeat((width * height) as usize),
    }
}

fn relation(id: i16, daily: i32, family: bool, friends: bool) -> Relation {
    Relation {
        guid: 1000 + id as u32,
        id,
        daily,
        lifetime: -daily,
        friends,
        pink_heart: false,
        red_heart: false,
        star: id == 4,
        family,
        ..Relation::default()
    }
}

/// The pixels in `frame` left of `right` that are not black.
fn inked(frame: &Frame, right: i32) -> Vec<[i32; 2]> {
    let height = i32::try_from(frame.height()).unwrap_or(0);
    (0..right)
        .flat_map(|x| (0..height).map(move |y| [x, y]))
        .filter(|&[x, y]| frame.pixel(x, y).is_some_and(|p| p != [0; 3]))
        .collect()
}

/// The gadget buttons' commands, by button.
fn gadget_commands(items: &[Item]) -> Vec<(i32, Command)> {
    items
        .iter()
        .filter_map(|i| match (&i.kind, &i.command) {
            (Kind::Button { id, .. }, Some(c)) if (id::NEEDS..=id::GIFTS).contains(id) => {
                Some((*id, c.clone()))
            }
            _ => None,
        })
        .collect()
}
