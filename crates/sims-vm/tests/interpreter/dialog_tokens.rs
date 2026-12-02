//! The dialog formatter's token passes (0x44bf1a) seen through the exact
//! text an Add/Change Action String entry keeps as its pie label: the
//! person runs the lamp's check tree with the lamp as its stack object.
//! Synthetic; no game data.

use crate::push::{action_string, named_menu_lot, with_test};
use crate::support::*;
use sims_formats::career::Level;
use sims_vm::{Career, Careers, LoadedStrings};

/// The catalog string table both definitions name here (word 41).
const NAMES: u16 = 100;

/// A menu lot whose check tree 4302 sets its locals to `locals` and names
/// its entry with `text`; the person and the lamp have the catalog
/// strings `[name, description]` of [`names`].
fn fixture(text: &str, locals: &[i16]) -> Fixture {
    let mut fx = named_menu_lot(vec![with_test(4, 0, 4302)], &[text]);
    names(
        &mut fx,
        SIM_FILE,
        SIM_GUID,
        &["Testperson", "A test person"],
    );
    names(&mut fx, LAMP_FILE, LAMP_GUID, &["Testlamp", "A test lamp"]);
    let mut instructions: Vec<_> = locals
        .iter()
        .enumerate()
        .map(|(i, &value)| assign(scope::LOCALS, i as i16, scope::LITERAL, value, i as u8 + 1))
        .collect();
    instructions.push(ins(50, RETURN_TRUE, RETURN_FALSE, action_string(1)));
    fx.add(
        LAMP_FILE,
        4302,
        shaped(0x8002, 0, 4, locals.len() as u16, instructions),
    );
    fx
}

/// Gives type `guid` of `file` the US English catalog strings `entries`.
fn names(fx: &mut Fixture, file: usize, guid: u32, entries: &[&str]) {
    let chunk = fx.catalog.object(guid).unwrap().chunk;
    let library = fx.program.libraries.get_mut(&file).unwrap();
    library.definitions.get_mut(&chunk).unwrap()[41] = NAMES as i16;
    library.catalog_strings.insert(
        NAMES,
        entries.iter().map(|text| (1, (*text).to_owned())).collect(),
    );
}

/// The label the entry is named with, or the fault.
fn label(fx: &mut Fixture) -> Result<String, sims_vm::Fault> {
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP)?;
    Ok(listed[0].name.clone().unwrap())
}

/// The fault the label fails with, as text, and whether it is unported.
fn fault(fx: &mut Fixture) -> (String, bool) {
    let fault = label(fx).unwrap_err();
    (fault.to_string(), fault.trap.unported())
}

fn strings(texts: &[&str]) -> LoadedStrings {
    LoadedStrings::Loaded(texts.iter().map(|t| (*t).to_owned()).collect())
}

#[test]
fn attributes_and_locals_name_objects() {
    // `$Attrib:N` writes the stack object's attribute N in decimal
    // (0x44c2f3); `$NameAttrib:N` and `$NameLocal:N` the catalog name of
    // the object an attribute or a local names (0x44c3cb, 0x44c468). A
    // number past the attributes or the locals, an ID of no object, and
    // one of 0 or below leave the token.
    let mut fx = fixture(
        "$Attrib:0/$Attrib:1/$Attrib:3|$NameAttrib:1 $NameAttrib:2 $NameAttrib:0|\
         $NameLocal:0 $NameLocal:1 $NameLocal:2 $NameLocal:9",
        &[LAMP as i16, 0, 99],
    );
    fx.lamp_mut().attributes = vec![-7, SIM as i16, 0];
    assert_eq!(
        label(&mut fx).unwrap(),
        "-7/2/$Attrib:3|Testperson $NameAttrib:2 $NameAttrib:0|\
         Testlamp $NameLocal:1 $NameLocal:2 $NameLocal:9"
    );
    // A name that is not known fails loudly, as `$Me`'s does.
    let mut fx = fixture("$NameLocal:0", &[SIM as i16]);
    names(&mut fx, SIM_FILE, SIM_GUID, &[""]);
    let (said, unported) = fault(&mut fx);
    assert!(said.contains("0x44c468") && unported, "{said}");
    // A name that holds its token past its first character never ends.
    let mut fx = fixture("$NameLocal:0", &[SIM as i16]);
    names(&mut fx, SIM_FILE, SIM_GUID, &["a $NameLocal:0"]);
    let (said, unported) = fault(&mut fx);
    assert!(said.contains("never ends") && unported, "{said}");
    // A token the pass writes is read by the passes after it, and not by
    // the ones before: `$Attrib` writes no token, `$NameAttrib` writes one
    // `$NameLocal` then reads.
    let mut fx = fixture("$NameAttrib:0", &[LAMP as i16]);
    fx.lamp_mut().attributes = vec![SIM as i16];
    names(&mut fx, SIM_FILE, SIM_GUID, &["$NameLocal:0 and $Attrib:0"]);
    assert_eq!(label(&mut fx).unwrap(), "Testlamp and $Attrib:0");
}

#[test]
fn token_names_come_from_the_persons_inventory() {
    // `$TokenNameLocal:N` (0x44c490): the token at local N's place in the
    // inventory of the person's neighbor ID (word 31) names a type by its
    // GUID; its name replaces the token. A place past the tokens, a GUID
    // of no type, and a number past the locals leave it.
    let item = |guid| sims_sim::neighbors::Item {
        kind: 0,
        guid,
        count: 1,
    };
    let make = |text: &str, locals: &[i16]| {
        let mut fx = fixture(text, locals);
        fx.sim_mut().person.as_mut().unwrap().data[31] = 5;
        fx.world
            .neighbors
            .inventories
            .push(sims_sim::neighbors::Inventory {
                neighbor: 5,
                items: vec![item(0x9999), item(LAMP_GUID)],
            });
        fx
    };
    let mut fx = make(
        "$TokenNameLocal:0 $TokenNameLocal:1 $TokenNameLocal:2 $TokenNameLocal:3 \
         $TokenNameLocal:7",
        &[1, 0, 2, -1],
    );
    let inventories = fx.world.neighbors.inventories.clone();
    assert_eq!(
        label(&mut fx).unwrap(),
        "Testlamp $TokenNameLocal:1 $TokenNameLocal:2 $TokenNameLocal:3 $TokenNameLocal:7"
    );
    assert_eq!(fx.world.neighbors.inventories, inventories);
    // With no inventory for the ID, the original adds one (0x42a8a1): not
    // ported, and nothing changes.
    let mut fx = make("$TokenNameLocal:0", &[1]);
    fx.sim_mut().person.as_mut().unwrap().data[31] = 6;
    let inventories = fx.world.neighbors.inventories.clone();
    let (said, unported) = fault(&mut fx);
    assert!(said.contains("0x42a8a1") && unported, "{said}");
    assert_eq!(fx.world.neighbors.inventories, inventories);
    // With no inventory but no local either, nothing is looked up.
    let mut fx = make("$TokenNameLocal:1", &[1]);
    fx.sim_mut().person.as_mut().unwrap().data[31] = 6;
    assert_eq!(label(&mut fx).unwrap(), "$TokenNameLocal:1");
}

#[test]
fn catalog_descriptions_fame_titles_and_grades() {
    // `$CatalogLocal:N` writes the description (slot 2) of the type of the
    // object local N names (0x4573de); an empty one is written as it is.
    let mut fx = fixture(
        "[$CatalogLocal:0][$CatalogLocal:1][$CatalogLocal:2]",
        &[LAMP as i16, SIM as i16, 0],
    );
    names(&mut fx, SIM_FILE, SIM_GUID, &["Testperson", ""]);
    assert_eq!(label(&mut fx).unwrap(), "[A test lamp][][$CatalogLocal:2]");
    // A table with no description, or no name, is not known.
    for entries in [&["Testlamp"][..], &["", "A test lamp"][..]] {
        let mut fx = fixture("$CatalogLocal:0", &[LAMP as i16]);
        names(&mut fx, LAMP_FILE, LAMP_GUID, entries);
        let (said, unported) = fault(&mut fx);
        assert!(said.contains("0x4573de") && unported, "{entries:?}: {said}");
    }

    // `$FameTitleLocal:N` writes title v of local N's value v: entry v + 1
    // of the fame table from 0 to 10 (0x405241), empty otherwise.
    // `$Grade:N` writes grade N, N itself (0x4034ce), empty past the table.
    let fame: Vec<String> = (0..12).map(|i| format!("F{i}")).collect();
    let careers = Careers {
        list: Vec::new(),
        grades: strings(&["G0", "G1"]),
        fame: LoadedStrings::Loaded(fame),
        list_unknown: false,
    };
    let text = "$FameTitleLocal:0,$FameTitleLocal:1,$FameTitleLocal:2,$FameTitleLocal:3,\
                $FameTitleLocal:9|$Grade:0,$Grade:1,$Grade:3,$Grade:4,$Grade:9";
    let mut fx = fixture(text, &[0, 10, 11, -1, 1]);
    fx.program.careers = Some(careers.clone());
    assert_eq!(
        label(&mut fx).unwrap(),
        "F1,F11,,,$FameTitleLocal:9|G0,G1,,,$Grade:9"
    );
    // No grade table loads: every grade is empty. Tables not known fail,
    // but only for a token that needs them: a fame title out of 0 to 10
    // needs none.
    let mut fx = fixture("$Grade:0.", &[3]);
    fx.program.careers = Some(Careers {
        grades: LoadedStrings::Missing,
        ..careers.clone()
    });
    assert_eq!(label(&mut fx).unwrap(), ".");
    let mut fx = fixture("$FameTitleLocal:0.", &[11]);
    assert_eq!(label(&mut fx).unwrap(), ".");
    for (text, at) in [("$Grade:0", "0x4034ce"), ("$FameTitleLocal:0", "0x405241")] {
        let mut fx = fixture(text, &[3]);
        let (said, unported) = fault(&mut fx);
        assert!(said.contains(at) && unported, "{text}: {said}");
        let mut fx = fixture(text, &[3]);
        fx.program.careers = Some(Careers {
            list: Vec::new(),
            grades: LoadedStrings::Unknown,
            fame: strings(&["F0", "F1"]),
            list_unknown: false,
        });
        let (said, unported) = fault(&mut fx);
        assert!(said.contains(at) && unported, "{text}: {said}");
    }
    // A grade that makes a career token with the text around it is read
    // by the career pass, which runs after.
    let mut fx = fixture("$Jo$Grade:0", &[0]);
    fx.program.careers = Some(Careers {
        list: vec![career(0)],
        grades: strings(&["b"]),
        ..careers
    });
    let data = &mut fx.sim_mut().person.as_mut().unwrap().data;
    (data[56], data[57]) = (0, 0);
    assert_eq!(label(&mut fx).unwrap(), "T3");
    // A token a pass removes is not looked for again from its start: the
    // search goes on from one past it (0x44caf6), past the `$` of a token
    // right after it.
    let mut fx = fixture("$Grade:0$Grade:1", &[0, 0]);
    fx.program.careers = Some(Careers {
        grades: strings(&["", "G1"]),
        ..Careers::default()
    });
    assert_eq!(label(&mut fx).unwrap(), "$Grade:1");
    let mut fx = fixture("$Grade:1$Grade:0", &[0, 0]);
    fx.program.careers = Some(Careers {
        grades: strings(&["G0", "G1"]),
        ..Careers::default()
    });
    assert_eq!(label(&mut fx).unwrap(), "G1G0");
}

#[test]
fn a_family_named_fails_loudly_and_one_not_named_leaves_the_token() {
    // `$FamilyAssets:N` names a family by local N (0x425d69); `$Family`
    // the family of the neighbor record the stack object names (word 61).
    // Neither the assets nor the name are kept, so a family found fails
    // loudly; otherwise the tokens stay, `$Family` finding what is left
    // of `$FamilyAssets`.
    let family = |id| sims_sim::neighbors::Family {
        id,
        house: 0,
        members: Vec::new(),
        friends: 0,
        stale: false,
    };
    let mut fx = fixture("$FamilyAssets:0 $FamilyAssets:5 $Family", &[7]);
    fx.world.families = vec![family(8)].into();
    assert_eq!(
        label(&mut fx).unwrap(),
        "$FamilyAssets:0 $FamilyAssets:5 $Family"
    );
    let mut fx = fixture("$FamilyAssets:0", &[8]);
    fx.world.families = vec![family(8)].into();
    let (said, unported) = fault(&mut fx);
    assert!(said.contains("0x410271") && unported, "{said}");
    // The lamp, the stack object, names record 1.
    let mut data = vec![0; sims_sim::neighbors::PERSON_WORDS];
    data[61] = 8;
    let record = sims_sim::neighbors::Neighbor {
        id: LAMP as i16,
        guid: LAMP_GUID,
        revision: 1,
        data,
        relationships: Vec::new(),
        friends: 0,
        stale: false,
    };
    for (families, fails) in [(vec![family(8)], true), (vec![family(9)], false)] {
        let mut fx = fixture("x $FamilyAssets:3", &[]);
        let slots = &mut fx.world.neighbors.slots;
        slots.resize(slots.len().max(1), None);
        slots[0] = Some(record.clone());
        fx.world.families = families.into();
        match fails {
            true => {
                let (said, unported) = fault(&mut fx);
                assert!(said.contains("0x410241") && unported, "{said}");
            }
            false => assert_eq!(label(&mut fx).unwrap(), "x $FamilyAssets:3"),
        }
    }
}

/// Level `k` of a test career: its CARR title `L{k}`.
fn level(k: usize) -> Level {
    let mut strings: [String; 5] = Default::default();
    strings[0] = format!("L{k}");
    Level {
        values: [0; 21],
        strings,
    }
}

/// A career of ID `id` with ten levels and string tables whose entry `i`
/// is `S{i}` (1100 of them) and `T{i}` (40).
fn career(id: i32) -> Career {
    let table = |prefix: &str, count: usize| {
        LoadedStrings::Loaded((0..count).map(|i| format!("{prefix}{i}")).collect())
    };
    Career {
        id,
        levels: (0..10).map(level).collect(),
        strings: table("S", 1100),
        titles: table("T", 40),
    }
}

/// A fixture whose person has career `id` at `level`, and gender `female`.
fn employed(text: &str, locals: &[i16], careers: Vec<Career>, id: i16, level: i16) -> Fixture {
    let mut fx = fixture(text, locals);
    fx.program.careers = Some(careers.into());
    let data = &mut fx.sim_mut().person.as_mut().unwrap().data;
    (data[56], data[57]) = (id, level);
    fx
}

#[test]
fn career_tokens_write_the_loaded_career_texts() {
    // With no numbers, the person's career and level (words 56 and 57):
    // the offer is entry 1 (2 for a woman), the description entry 4 + 2k,
    // the title entry 3 + 2k of the title table (23 + k for a woman).
    let text = "$JobOffer|$JobDesc|$Job";
    let mut fx = employed(text, &[], vec![career(1), career(3)], 3, 2);
    assert_eq!(label(&mut fx).unwrap(), "S1|S8|T7");
    let mut fx = employed(text, &[], vec![career(3)], 3, 2);
    fx.sim_mut().person.as_mut().unwrap().data[65] = 1;
    assert_eq!(label(&mut fx).unwrap(), "S2|S8|T25");
    // A woman's empty offer or title gives the man's (0x4035d0, 0x4033d2).
    let mut female_empty = career(3);
    if let LoadedStrings::Loaded(table) = &mut female_empty.strings {
        table[2].clear();
    }
    if let LoadedStrings::Loaded(table) = &mut female_empty.titles {
        table[25].clear();
    }
    let mut fx = employed(text, &[], vec![female_empty], 3, 2);
    fx.sim_mut().person.as_mut().unwrap().data[65] = 1;
    assert_eq!(label(&mut fx).unwrap(), "S1|S8|T7");
    // With both numbers locals, the locals' career and level.
    let mut fx = employed("$Job:0:1 $JobDesc:1:0", &[3, 4], vec![career(3)], 0, 0);
    assert_eq!(label(&mut fx).unwrap(), "T11 $JobDesc:1:0");
    // No career of the ID, a level below 0 or past the levels: the token
    // stays.
    for (id, level) in [(4, 0), (3, -1), (3, 10)] {
        let mut fx = employed(text, &[], vec![career(3)], id, level);
        assert_eq!(label(&mut fx).unwrap(), text, "{id} {level}");
    }
    // Without the title table, entries 1003 + 2k and 1023 + k of the
    // career's own (0x4041c8).
    let mut untitled = career(3);
    untitled.titles = LoadedStrings::Missing;
    let mut fx = employed("$Job", &[], vec![untitled], 3, 2);
    assert_eq!(label(&mut fx).unwrap(), "S1007");
}

#[test]
fn careers_the_loader_skips_keep_their_carr_titles() {
    // The loader fills the first 11 careers, 16 with an expansion, 21 with
    // expansion word 0x20 and up, but never the one at place 10
    // (0x403f53 to 0x403f92). One not filled has its CARR title, and an
    // empty description and offer: an empty offer is not known.
    let list: Vec<Career> = (0..20).map(career).collect();
    for (expansions, id, title) in [
        (0, 3, "T7"),
        (0, 10, "L2"),
        (0, 11, "L2"),
        (1, 11, "T7"),
        (1, 16, "L2"),
        (0x20, 16, "T7"),
        (0x8000, 11, "L2"),
    ] {
        let mut fx = employed("$Job/$JobDesc", &[], list.clone(), id, 2);
        fx.program.expansions = expansions;
        let desc = if title.starts_with('T') { "S8" } else { "" };
        assert_eq!(
            label(&mut fx).unwrap(),
            format!("{title}/{desc}"),
            "{expansions} {id}"
        );
    }
    let mut fx = employed("$JobOffer", &[], list.clone(), 10, 2);
    let (said, unported) = fault(&mut fx);
    assert!(said.contains("0x4035d0") && unported, "{said}");
    // A table that does not load is a career not filled.
    let mut missing = career(3);
    missing.strings = LoadedStrings::Missing;
    let mut fx = employed("$Job", &[], vec![missing], 3, 2);
    assert_eq!(label(&mut fx).unwrap(), "L2");
}

#[test]
fn career_texts_not_known_fail_loudly_for_an_exact_label() {
    let fails = |mut fx: Fixture, said_in: &str| {
        let (said, unported) = fault(&mut fx);
        assert!(said.contains(said_in) && unported, "{said_in}: {said}");
        assert!(said.contains("0x44c966"), "{said}");
    };
    // No career table.
    let mut fx = fixture("$Job", &[]);
    fx.program.careers = None;
    fails(fx, "no career table");
    // A table not read as ported, or an entry it lacks.
    let mut unknown = career(3);
    unknown.strings = LoadedStrings::Unknown;
    fails(
        employed("$Job", &[], vec![unknown], 3, 2),
        "not read as ported",
    );
    let mut short = career(3);
    short.titles = strings(&["T0"]);
    fails(employed("$Job", &[], vec![short], 3, 2), "no entry 3");
    // The loader fills the whole career first, so an entry of another
    // level, or of another token, that the table lacks is not known for
    // every token.
    let mut short = career(3);
    if let LoadedStrings::Loaded(table) = &mut short.strings {
        table.truncate(5);
    }
    for text in ["$JobDesc", "$JobOffer", "$Job"] {
        fails(employed(text, &[], vec![short.clone()], 3, 0), "no entry 6");
    }
    // The table's own titles are read even with a title table.
    let mut short = career(3);
    if let LoadedStrings::Loaded(table) = &mut short.strings {
        table.truncate(24);
    }
    fails(employed("$JobOffer", &[], vec![short], 3, 0), "no entry 24");
    // A name the loader's 64-byte copy may cut.
    let mut named = career(3);
    if let LoadedStrings::Loaded(table) = &mut named.strings {
        table[0] = "x".repeat(0x3f);
    }
    fails(employed("$JobOffer", &[], vec![named], 3, 0), "64-byte");
    // A level past the levels of a career whose fill is not known.
    let mut few = career(3);
    few.levels.truncate(9);
    fails(employed("$Job", &[], vec![few], 3, 9), "ten");
    let mut untitled = career(3);
    untitled.titles = LoadedStrings::Unknown;
    fails(
        employed("$JobOffer", &[], vec![untitled], 3, 0),
        "title table",
    );
    // A career list not known to be the original's: a career it lacks
    // is not known to be missing.
    let mut fx = employed("$Job", &[], vec![career(3)], 4, 2);
    fx.program.careers.as_mut().unwrap().list_unknown = true;
    fails(fx, "not known to be the original's");
    // A loaded career with fewer than ten levels.
    let mut few = career(3);
    few.levels.truncate(9);
    fails(employed("$Job", &[], vec![few], 3, 2), "ten");
    // A title the loader's copies may cut.
    let mut long = career(3);
    if let LoadedStrings::Loaded(table) = &mut long.titles {
        table[7] = "x".repeat(0x7f);
    }
    fails(employed("$Job", &[], vec![long], 3, 2), "127 bytes");
    // A text that holds its token past its first character never ends.
    let mut again = career(3);
    if let LoadedStrings::Loaded(table) = &mut again.titles {
        table[7] = "a $Job".to_owned();
    }
    fails(employed("$Job", &[], vec![again], 3, 2), "never ends");
    // Both numbers read but not both locals: career 0 at the level the
    // pass last stored, which before any is not known.
    fails(
        employed("$Job:5:6", &[], vec![career(0)], 0, 2),
        "portrait argument",
    );
    let mut fx = employed("$Job:5:6", &[], vec![career(3)], 3, 2);
    assert_eq!(label(&mut fx).unwrap(), "$Job:5:6");
    let mut fx = employed("$JobOffer $Job:5:6", &[], vec![career(0)], 0, 2);
    assert_eq!(label(&mut fx).unwrap(), "S1 T7");
}

#[test]
fn a_dialogs_career_text_not_known_is_left_for_the_interface() {
    // Not exact text (a dialog's), a career text that is not known leaves
    // its token, as before the passes were ported, while the texts are
    // known to end (`career_texts_end`); a known one is written.
    let dialog = |careers: Option<Careers>, ends: bool, text: &str| {
        let mut fx = Fixture::new();
        fx.program.careers = careers;
        fx.program.career_texts_end = ends;
        fx.program
            .libraries
            .get_mut(&SIM_FILE)
            .unwrap()
            .strings
            .insert(301, vec![text.to_owned()]);
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![ins(
                36,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, 0, 1, 0, 0, 0, 0, 1 | 1 << 1],
            )]),
        );
        let data = &mut fx.sim_mut().person.as_mut().unwrap().data;
        (data[56], data[57]) = (3, 2);
        fx.run_with(SIM, 4096, 0, &[], 1000)
    };
    let text = "$JobOffer and $Job";
    assert_eq!(dialog(None, true, text), Ok(true));
    assert_eq!(dialog(Some(vec![career(3)].into()), true, text), Ok(true));
    assert_eq!(dialog(Some(vec![career(3)].into()), false, text), Ok(true));
    let fault = dialog(None, false, text).unwrap_err().to_string();
    assert!(fault.contains("0x44ca9f"), "{fault}");
    // A `$JobOffer` left (the career at place 10 is not filled, so its
    // offer is empty) holds a `$Job` the last pass would write over: that
    // fails loudly. One the last pass leaves too is fine.
    let mut list: Vec<Career> = (20..31).map(career).collect();
    list[10].id = 3;
    let fault = dialog(Some(list.clone().into()), true, "$JobOffer")
        .unwrap_err()
        .to_string();
    assert!(fault.contains("left for the interface"), "{fault}");
    list[10].levels.truncate(2);
    assert_eq!(dialog(Some(list.into()), true, "$JobOffer"), Ok(true));
}
