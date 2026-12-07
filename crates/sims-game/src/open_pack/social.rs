//! The clean-room starter Sim's own interaction table: what one Sim may do
//! with another (Chat, Joke, Compliment, Hug), and the entry a player's
//! cancel queues to cut the Sim's running walk short.
//!
//! **Cancelling.** The VM's cancel of a running action (`sims_vm`'s
//! `cancel.rs`) zeroes the action's priority (person data word 33) and,
//! when the person's own table has an entry with menu number 33, queues
//! that entry's action on the person at priority 50. A walk polls
//! `wants_interrupt` at every step and stops when the front queued action
//! outranks the running priority, so that queued action is what stops the
//! Sim where it stands. Without the entry nothing is queued and the walk
//! runs to its end. The entry here ([`STOP_MENU`]) does nothing itself:
//! its check never passes, so no menu lists it, autonomy never takes it
//! (threshold 0, not autonomous), and once the Sim's idle loop takes it
//! off the queue it is dropped. Its only work is being there.
//!
//! One walk is not cut short: a Sim in critical Hunger, Bladder or Energy
//! walking to the object that helps holds off idle interrupts for the walk
//! (`hold_need_for_walk` in the pack's helpers sets person data word 71),
//! or its own need would stop every step and it could never get there.
//! The VM's `wants_interrupt` honours word 71 for the queued stop entry
//! too, so a cancel of such a walk lets the Sim finish walking; the
//! interaction still sees the zeroed priority on arrival (`arrived`) and
//! gives up without doing anything. The stop entry waits in the queue for
//! the Sim's next interruptible moment (a starving Sim's next walk to food
//! holds interrupts off again), where it is dropped without running; it
//! can cut that moment's action short once, and the Sim then chooses
//! again.
//!
//! **Socials.** Each entry is listed on the *target* Sim's table and run by
//! the Sim that chooses it, with the target as stack object. The check
//! refuses the Sim itself (`stack_obj == my.id`) and a target in critical
//! need; autonomy's scan (check argument 0 set) takes a social up only for
//! a lonely Sim ([`LONELY`]); Hug also asks for a warm daily relationship. The shared
//! [`SOCIALIZE_TREE`] walks over (`approach_near`'s Go To Relative
//! Position: anywhere near, facing the target), then talks in stretches:
//! each raises both Sims' Social (and Fun for a joke) and both sides'
//! daily and lifetime relationship through the Relationship primitive
//! (opcode 26). Every stretch is paid only after its wait, once the talk
//! is checked again: it ends on a cancel, on the initiator's own critical
//! need, when the target falls into critical need, or when the target
//! cannot be reached; a target that walked off in the wait (to
//! [`TALK_RANGE`] tiles or more) gives nothing that stretch and is
//! followed at the start of the next. The checks and every stretch also
//! make sure both Sims have a neighborhood record (person data word 31),
//! where the Relationship primitive keeps their bond, before reading or
//! writing it: a Sim without one is offered no social and a talk with it
//! ends before anything is paid.
//!
//! Every name, number and string here is original.

use sims_antics::encode::{encode_bhav, encode_string_table, encode_ttab};
use sims_antics::ir::{IFF_CONVERTED_FLAG, StringEntry, StringFormat, StringTableChunk, TtabChunk};
use sims_formats::behavior::{Interaction, MotiveAdvertisement};
use sims_formats::iff::ChunkData;

/// The starter Sim's interaction table (and its pie strings).
pub(super) const SIM_TABLE: u16 = 300;

/// The menu number of the entry the VM's cancel queues on the person
/// (`CANCEL_MENU` in `sims_vm`'s `cancel.rs`).
pub(super) const STOP_MENU: u32 = 33;

/// The trees, beside the Sim's `Init` (4096) and `Main` (4097).
const STOP_TREE: u16 = 4098;
const STOP_CHECK_TREE: u16 = 4099;
const SOCIAL_CHECK_TREE: u16 = 4100;
const HUG_CHECK_TREE: u16 = 4101;
const SOCIALIZE_TREE: u16 = 4102;

/// Motive indices an advertisement is laid out by.
const SOCIAL: usize = 14;
const FUN: usize = 15;

/// An interaction table entry flag: never chosen by autonomy (and a debug
/// entry, starred, in the pie menu; only the never-listed stop entry has
/// it).
const NOT_AUTONOMOUS: u32 = 0x80;

/// The autonomy threshold of the socials a Sim takes up by itself.
const SOCIAL_AUTONOMY: u32 = 50;

/// One social: its label, tree, check, whether autonomy may choose it and
/// what it advertises (`(motive, delta)` in thousandths of a point), and
/// what each stretch of it gives.
struct Social {
    menu: u32,
    label: &'static str,
    tree: u16,
    check: u16,
    autonomous: bool,
    ads: &'static [(usize, i16)],
    /// Social and Fun each Sim gains a stretch.
    social: i16,
    fun: i16,
    /// The daily relationship each side gains a stretch (the lifetime
    /// one gains [`LIFETIME_STEP`]).
    daily: i16,
    stretches: i16,
}

const SOCIALS: [Social; 4] = [
    Social {
        menu: 0,
        label: "Chat",
        tree: 4103,
        check: SOCIAL_CHECK_TREE,
        autonomous: true,
        ads: &[(SOCIAL, 90)],
        social: 6,
        fun: 0,
        daily: 2,
        stretches: 8,
    },
    Social {
        menu: 1,
        label: "Joke",
        tree: 4104,
        check: SOCIAL_CHECK_TREE,
        autonomous: true,
        ads: &[(SOCIAL, 60), (FUN, 40)],
        social: 4,
        fun: 5,
        daily: 2,
        stretches: 6,
    },
    Social {
        menu: 2,
        label: "Compliment",
        tree: 4105,
        check: SOCIAL_CHECK_TREE,
        autonomous: false,
        ads: &[],
        social: 5,
        fun: 0,
        daily: 4,
        stretches: 4,
    },
    Social {
        menu: 3,
        label: "Hug",
        tree: 4106,
        check: HUG_CHECK_TREE,
        autonomous: false,
        ads: &[],
        social: 10,
        fun: 2,
        daily: 5,
        stretches: 3,
    },
];

/// The daily relationship (column 0, from the Sim to its target) a Hug
/// needs.
const HUG_MIN_DAILY: i16 = 30;
/// At or below this, a need is critical: a Sim in it is not talked to, and
/// stops talking.
const CRITICAL_NEED: i16 = -80;
/// A Sim takes up a social by itself only while its Social is below this
/// (the check's argument 0 is 1 in autonomy's scan, 0 for the player's
/// choice, which is never held back).
const LONELY: i16 = 50;
/// The lifetime relationship each side gains a stretch of any social.
const LIFETIME_STEP: i16 = 1;
/// Game ticks of one stretch of talk.
const STRETCH_TICKS: i16 = 15;
/// A target this many tiles away or farther (Get Distance To counts whole
/// tiles, rounding down) is out of talking range: it is walked to again,
/// and a stretch it spends there gives nothing.
const TALK_RANGE: i16 = 2;
/// Person data word 31: a person's neighbor ID, which names its record in
/// the neighborhood, where the Relationship primitive keeps two lot
/// persons' relationships.
const NEIGHBOR_ID: u16 = 31;

/// The trees ([`SOCIALIZE_TREE`]'s arguments: Social and Fun per stretch,
/// daily relationship per stretch, stretches).
fn trees() -> String {
    // `then` for each need of `who`'s that is critical, indented `indent`.
    let critical = |who: &str, then: &str, indent: &str| {
        ["hunger", "bladder", "energy"]
            .into_iter()
            .map(|need| {
                format!(
                    "{indent}if {who}.motive.{need} <= {CRITICAL_NEED} {{\n{indent}    \
                     {then}\n{indent}}}\n"
                )
            })
            .collect::<String>()
    };
    let raise = |who: &str, motive: &str, by: &str| {
        format!(
            "        {who}.motive.{motive} += {by};\n        if {who}.motive.{motive} > 100 {{ \
             {who}.motive.{motive} := 100; }}\n"
        )
    };
    // One side's column of the relationship grows by `by`, to at most 100.
    let bond = |column: u8, dir: u8, by: &str| {
        format!(
            "        relationship(column: {column}, dir: {dir}, value: temp[0]);\n        temp[0] += \
             {by};\n        if temp[0] > 100 {{ temp[0] := 100; }}\n        relationship(column: \
             {column}, dir: {dir}, flags: 4, value: temp[0]);\n"
        )
    };
    let mut stretch = String::new();
    for who in ["my", "stack"] {
        stretch += &raise(who, "social", "param[0]");
        stretch += &raise(who, "fun", "param[1]");
    }
    for dir in [0, 1] {
        stretch += &bond(0, dir, "param[2]");
        stretch += &bond(1, dir, &LIFETIME_STEP.to_string());
    }
    // `then` unless `who`'s neighbor ID names a record in the
    // neighborhood. The Relationship primitive faults (native error 0x15)
    // on a missing record, so every tree that reads or writes one asks
    // first. Set To Next's neighbor mode from the ID less one gives the
    // first record at or after the ID: the ID itself when it has one.
    let record = |who: &str, then: &str, indent: &str| {
        format!(
            "{indent}temp[1] := {who}.person[{NEIGHBOR_ID}];\n{indent}if temp[1] <= 0 {{\n{indent}    \
             {then}\n{indent}}}\n{indent}temp[2] := temp[1];\n{indent}temp[2] -= 1;\n{indent}if \
             !set_to_next(neighbor, dest: temp[2]) {{\n{indent}    {then}\n{indent}}}\n{indent}if \
             temp[2] != temp[1] {{\n{indent}    {then}\n{indent}}}\n"
        )
    };
    let records =
        |then: &str, indent: &str| record("my", then, indent) + &record("stack", then, indent);
    let refuse = critical("stack", "return false;", "    ") + &records("return false;", "    ");
    let unrecorded = records("break;", "        ");
    let me_critical = critical("my", "break;", "        ");
    let start_records = records("return false;", "    ");
    let target_critical = critical("stack", "break;", "        ");
    let mut source = format!(
        r#"
tree {STOP_TREE} "Stop" {{
    return true;
}}
tree {STOP_CHECK_TREE} "Stop Check" {{
    return false;
}}
tree {SOCIAL_CHECK_TREE} "Social Check" (args: 1) {{
    if stack_obj == my.id {{
        return false;
    }}
{refuse}    if param[0] != 0 {{
        if my.motive.social >= {LONELY} {{
            return false;
        }}
    }}
    return true;
}}
tree {HUG_CHECK_TREE} "Hug Check" {{
    if stack_obj == my.id {{
        return false;
    }}
{refuse}    if !relationship(column: 0, dir: 0, flags: 1, value: temp[0]) {{
        return false;
    }}
    if temp[0] < {HUG_MIN_DAILY} {{
        return false;
    }}
    return true;
}}
tree {SOCIALIZE_TREE} "Socialize" (args: 4, locals: 2) {{
{start_records}    if !go_to_relative(location: -1, facing: 255, options: 0) {{
        return false;
    }}
    local[0] := 0;
    while local[0] < param[3] {{
        get_distance_to(temp[0]);
        if temp[0] >= {TALK_RANGE} {{
            if !go_to_relative(location: -1, facing: 255, options: 0) {{
                break;
            }}
        }}
        idle({STRETCH_TICKS});
        local[0] += 1;
        if my.priority == 0 {{
            break;
        }}
{me_critical}{target_critical}{unrecorded}        get_distance_to(temp[0]);
        if temp[0] >= {TALK_RANGE} {{
            continue;
        }}
{stretch}    }}
    return true;
}}
"#
    );
    for social in &SOCIALS {
        source += &format!(
            "tree {} \"{}\" {{\n    subroutine({SOCIALIZE_TREE}, {}, {}, {}, {});\n    return \
             true;\n}}\n",
            social.tree, social.label, social.social, social.fun, social.daily, social.stretches,
        );
    }
    source
}

/// The table's entries, in menu order, with the stop entry last.
fn entries() -> Vec<Interaction> {
    let mut entries: Vec<Interaction> = SOCIALS
        .iter()
        .map(|social| {
            let mut motives = Vec::new();
            for &(motive, delta) in social.ads {
                if motives.len() <= motive {
                    motives.resize(
                        motive + 1,
                        MotiveAdvertisement {
                            minimum: 0,
                            delta: 0,
                            personality: 0,
                        },
                    );
                }
                motives[motive].delta = delta;
            }
            Interaction {
                action: social.tree,
                test: social.check,
                string_index: social.menu,
                // A player-only social has threshold 0, which autonomy
                // never takes; flag 0x80 would mark it a debug entry in the
                // pie menu.
                flags: 0,
                autonomy: if social.autonomous {
                    SOCIAL_AUTONOMY
                } else {
                    0
                },
                attenuation_code: 0,
                attenuation: 0.02,
                joining_index: -1,
                motives,
                flags2: 0,
            }
        })
        .collect();
    entries.push(Interaction {
        action: STOP_TREE,
        test: STOP_CHECK_TREE,
        string_index: STOP_MENU,
        flags: NOT_AUTONOMOUS,
        autonomy: 0,
        attenuation_code: 0,
        attenuation: 0.0,
        joining_index: -1,
        motives: Vec::new(),
        flags2: 0,
    });
    entries
}

/// The chunks the starter Sim's file gains: the trees, the interaction
/// table and its pie strings (a label at each menu number, empty between
/// the socials and the stop entry).
pub(super) fn sim_table_chunks() -> Result<Vec<ChunkData>, String> {
    let compiled = sims_antics::compile_antics(&trees())
        .map_err(|e| format!("compiling the starter Sim's socials: {e}"))?;
    let mut chunks = Vec::new();
    for (&id, bhav) in &compiled.behaviors {
        chunks.push(ChunkData {
            tag: *b"BHAV",
            id,
            flags: IFF_CONVERTED_FLAG,
            label: bhav.label.clone(),
            data: encode_bhav(bhav).map_err(|e| e.to_string())?,
        });
    }
    let table = TtabChunk::new(SIM_TABLE, "Open Sim Interactions", entries());
    chunks.push(ChunkData {
        tag: *b"TTAB",
        id: SIM_TABLE,
        flags: IFF_CONVERTED_FLAG,
        label: table.label.clone(),
        data: encode_ttab(&table).map_err(|e| e.to_string())?,
    });
    let mut labels = vec![""; STOP_MENU as usize + 1];
    for social in &SOCIALS {
        labels[social.menu as usize] = social.label;
    }
    labels[STOP_MENU as usize] = "Stop";
    let strings = StringTableChunk::new(
        *b"TTAs",
        SIM_TABLE,
        "Open Sim Interaction Strings",
        StringFormat::Localized,
        labels.into_iter().map(StringEntry::english).collect(),
    );
    chunks.push(ChunkData {
        tag: *b"TTAs",
        id: SIM_TABLE,
        flags: IFF_CONVERTED_FLAG,
        label: strings.label.clone(),
        data: encode_string_table(&strings).map_err(|e| e.to_string())?,
    });
    Ok(chunks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trees_compile_and_the_table_has_the_stop_entry() {
        let chunks = sim_table_chunks().expect("the socials compile");
        let bhavs: Vec<u16> = chunks
            .iter()
            .filter(|c| &c.tag == b"BHAV")
            .map(|c| c.id)
            .collect();
        for social in &SOCIALS {
            assert!(
                bhavs.contains(&social.tree),
                "{} has its tree",
                social.label
            );
        }
        for tree in [
            STOP_TREE,
            STOP_CHECK_TREE,
            SOCIAL_CHECK_TREE,
            HUG_CHECK_TREE,
            SOCIALIZE_TREE,
        ] {
            assert!(bhavs.contains(&tree), "tree {tree} compiled");
        }
        let entries = entries();
        let stop = entries
            .iter()
            .find(|e| e.string_index == STOP_MENU)
            .expect("a menu-33 entry");
        assert_eq!((stop.autonomy, stop.flags), (0, NOT_AUTONOMOUS));
    }
}
