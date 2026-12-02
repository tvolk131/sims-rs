//! The sound tables' parsers, on hand-written files.

use sims_audio::fsc::Score;
use sims_audio::hit::{HEADER, Operand, Program};
use sims_audio::hot::{Hot, Value, hit_list_items, hot_number, number};
use sims_audio::hsm::Symbols;
use sims_audio::module::Module;

fn header() -> Vec<u8> {
    let mut bytes = b"HIT!".to_vec();
    bytes.extend(1u32.to_le_bytes());
    bytes.extend(8u32.to_le_bytes());
    bytes.extend(b"TRAX");
    bytes
}

/// Two routines. Track data 0x100 at 16: `loadb v1,2; cmp v1,SimSpeed;
/// ifne 0x101; end`. Track data 0x101 at 30: `note_on v1; wait_samp;
/// jump 0x100; jump v2; end`.
fn program() -> Vec<u8> {
    let mut bytes = header();
    bytes.extend([4, 5, 2]); // loadb v1, 2
    bytes.extend([20, 5, 100]); // cmp v1, SimSpeed
    bytes.push(63); // ifne
    bytes.extend(0x101u32.to_le_bytes());
    bytes.push(12); // end
    assert_eq!(bytes.len(), 28);
    bytes.extend([0, 0]); // padding, to put the second routine at 30
    bytes.extend([2, 5]); // note_on v1
    bytes.push(11); // wait_samp
    bytes.push(13); // jump 0x100
    bytes.extend(0x100u32.to_le_bytes());
    bytes.extend([13, 6]); // jump v2
    bytes.push(12); // end
    bytes
}

#[test]
fn hit_programs_decode_by_the_opcode_table() {
    let program = Program::parse(&program()).unwrap();
    assert_eq!((program.major, program.minor), (1, 8));
    let is_target = |id: u32| id == 0x100 || id == 0x101;
    let first = program.decode(HEADER as u32, &is_target).unwrap();
    assert_eq!(
        (first.name(), first.values(), first.length),
        ("loadb", vec![5, 2], 3)
    );
    let branch = program.decode(22, &is_target).unwrap();
    assert_eq!(branch.name(), "ifne");
    assert_eq!(branch.operands, [(Operand::Target, 0x101)]);

    let code = program.decode(30, &is_target).unwrap();
    assert_eq!(code.name(), "note_on");
    // Both forms of jump: a track data ID, then a register.
    let long = program.decode(33, &is_target).unwrap();
    assert_eq!(
        (long.operands[0], long.length),
        ((Operand::Target, 0x100), 5)
    );
    let short = program.decode(38, &is_target).unwrap();
    assert_eq!(
        (short.operands[0], short.length),
        ((Operand::Register, 6), 2)
    );

    // Opcode 0 (the padding) is not an instruction.
    assert!(program.decode(28, &is_target).is_err());
    assert!(program.decode(8, &is_target).is_err());
}

#[test]
fn hit_programs_reject_bad_input() {
    assert!(Program::parse(b"HIT!\x01\0\0\0\x08\0\0\0XXXX").is_err());
    let mut cut = header();
    cut.extend([5, 5, 1, 2]); // loadl v1 with three of four bytes
    let program = Program::parse(&cut).unwrap();
    assert!(program.decode(16, &|_| false).is_err());
    assert!(program.disassemble(&|_| false).is_err());
    let mut bytes = header();
    bytes.extend([12, 12]);
    let code = Program::parse(&bytes)
        .unwrap()
        .disassemble(&|_| false)
        .unwrap();
    assert_eq!(code.len(), 2);
}

const HSM: &str = "note 1 (0x1)\r\nv1 5 (0x5)\r\nSimSpeed 100 (0x64)\r\n\
                   tkd_Generic 256 (0x100)\r\nGeneric 16 (0x10)\r\n\
                   tkd_Generic 999 (0x3e7)\r\nPchRing 7 (0x7)\r\n";

#[test]
fn hsm_symbols_keep_every_line_and_find_the_last() {
    // The original sets each line's name in its map (0x57d151), so the
    // last of several wins.
    let symbols = Symbols::parse(HSM.as_bytes()).unwrap();
    assert_eq!(symbols.lines.len(), 7);
    assert_eq!(symbols.get("tkd_Generic"), Some(999));
    assert_eq!(symbols.get("SimSpeed"), Some(100));
    assert_eq!(symbols.get("simspeed"), None);
    assert!(Symbols::parse(b"lonely\n").is_err());
    assert!(Symbols::parse(b"name value\n").is_err());
}

const HOT: &str = "[Options]\r\nVersion=1\r\n\r\n\
[EventMappingEquate]\r\nkSndobPlay=1\r\nkSndobKill=4\r\n\
[TrackData]\r\n0x100=0x10\r\n0x101=0x1e\r\n\
[Patch]\r\n7=0,Ring,\"sounddata\\phone\\ring.xa\",0,0\r\n\
8=0,Step,Step2,\"sounddata\\step.xa\",0\r\n\
[GlobalHitList]\r\n20=7,8\r\n21=0x7-9, 12\r\n22=\r\n23=8,a_name,1.2\r\n\
[Track]\r\n30=0,ring,0x10,0,10,0,0,@tkd_Generic,@PchRing\r\n\
31=0,step,0x10,0,10,0,0,0x101,0\r\n\
[EventMapping]\r\nPhone_Ring=kSndobPlay,30\r\nstep=1,31,5\r\nstop=kSndobKill\r\nphone_ring=1,31\r\n";

#[test]
fn hot_tables_read_every_section() {
    let hot = Hot::parse(HOT.as_bytes()).unwrap();
    assert_eq!(hot.options["Version"], "1");
    assert_eq!(hot.equates["kSndobKill"], 4);
    assert_eq!(hot.track_data[&0x101], 0x1e);
    assert_eq!(hot.patches[&7].path, "sounddata\\phone\\ring.xa");
    assert_eq!(hot.patches[&8].path, "sounddata\\step.xa");
    // `%ld-%ld` (0x57b9f9): `0x7-9` reads 0 and stops at the `x`; a name
    // reads 0 and `1.2` reads 1.
    assert_eq!(hot.hit_lists[&20], [7, 8]);
    assert_eq!(hot.hit_lists[&21], [0, 12]);
    assert!(hot.hit_lists[&22].is_empty());
    assert_eq!(hot.hit_lists[&23], [8, 0, 1]);
    let ring = &hot.tracks[&30];
    assert_eq!(ring.name, "ring");
    assert_eq!(ring.volume, Value::Number(16));
    assert_eq!(ring.entry, Value::Symbol("tkd_Generic".into()));
    assert_eq!(hot.events.len(), 4);
    // Lookups ignore case and the first event of a name wins.
    let event = hot.event("PHONE_RING").unwrap();
    assert_eq!(event.kind, Value::Name("kSndobPlay".into()));
    assert_eq!(event.track, Some(Value::Number(30)));
    assert_eq!(hot.event("step").unwrap().rest, [Value::Number(5)]);
    assert_eq!(hot.event("stop").unwrap().track, None);

    let symbols = Symbols::parse(HSM.as_bytes()).unwrap();
    assert_eq!(hot.number(&event.kind, &symbols), Some(1));
    assert_eq!(hot.number(&ring.patch, &symbols), Some(7));
    assert_eq!(hot.number(&Value::Name("nope".into()), &symbols), None);
    // A symbol no HSM defines is 0 (0x57d1df).
    assert_eq!(hot.number(&Value::Symbol("nope".into()), &symbols), Some(0));
}

#[test]
fn hit_list_items_read_as_the_original_reads_them() {
    let items = |value: &str| hit_list_items(value, 1000).unwrap();
    assert_eq!(items("1,3-5,7"), [1, 3, 4, 5, 7]);
    // A high bound of 0 is the low one; a range the wrong way adds none.
    assert_eq!(items("9-0,5-3"), [9]);
    // Names and dotted pairs.
    assert_eq!(items("PchName,2370.2376"), [0, 2370]);
    // An empty item makes the rest one item, read as `%ld-%ld` reads it.
    assert_eq!(items("1,,4,6"), [1, 4]);
    assert_eq!(items(",4-5,6"), [4, 5]);
    // A trailing comma and an empty list add nothing.
    assert_eq!(items("2,"), [2]);
    assert!(items("").is_empty());
    assert!(hit_list_items("1-2000", 1000).is_none());
    // A list ID given again replaces the list.
    let hot = Hot::parse(b"[GlobalHitList]\n5=1,2\n5=3\n").unwrap();
    assert_eq!(hot.hit_lists[&5], [3]);
}

#[test]
fn track_fields_read_numbers_as_0x5d82c6_does() {
    // Hexadecimal after 0x, or with a letter a to f anywhere; else
    // decimal, up to the first character that is not a digit.
    assert_eq!(hot_number("0x1F"), 31);
    assert_eq!(hot_number("1e"), 30);
    assert_eq!(hot_number("12"), 12);
    assert_eq!(hot_number("12z"), 12);
    assert_eq!(hot_number("99999999999"), i64::from(i32::MAX));
    // A field is a number only when it starts with a digit: `-5` is an
    // equate (0 here), and `@name` is a symbol in `[Track]` but an equate
    // in `[EventMapping]`.
    let hot =
        Hot::parse(b"[Track]\n1=0,t,-5,1e,0,0,0,@entry,0\n[EventMapping]\nE=@kind,1\n").unwrap();
    let track = &hot.tracks[&1];
    assert_eq!(track.volume, Value::Name("-5".into()));
    assert_eq!(track.args, Value::Number(30));
    assert_eq!(track.entry, Value::Symbol("entry".into()));
    assert_eq!(hot.event("E").unwrap().kind, Value::Name("@kind".into()));
}

#[test]
fn modules_link_symbols_in_load_order() {
    // Each module's `@name`s come from one map of every HSM loaded so
    // far, a later definition replacing an earlier one (0x57d151,
    // 0x57d1b2): `b` uses a symbol only `a` defines, and `a`'s own
    // `shared` is replaced by `b`'s for modules loaded after `b`.
    let hot = |entry: &str| format!("[Track]\n1=0,t,0,0,0,0,0,@{entry},0\n");
    let a = Module::parse(
        "a",
        &program(),
        b"only_a 7\nshared 1\n",
        hot("shared").as_bytes(),
    )
    .unwrap();
    let b = Module::parse("b", &program(), b"shared 2\n", hot("only_a").as_bytes()).unwrap();
    let c = Module::parse("c", &program(), b"", hot("shared").as_bytes()).unwrap();
    // Alone, a module sees only its own symbols.
    assert_eq!(b.entry(1), Some(0));
    let mut modules = vec![a, b, c];
    Module::link(&mut modules, &[0, 1, 2]);
    assert_eq!(modules[0].entry(1), Some(1));
    assert_eq!(modules[1].entry(1), Some(7));
    assert_eq!(modules[2].entry(1), Some(2));
    // Loaded the other way, `a` sees `b`'s `shared` before its own.
    Module::link(&mut modules, &[1, 2, 0]);
    assert_eq!(modules[1].entry(1), Some(0));
    assert_eq!(modules[2].entry(1), Some(2));
    assert_eq!(modules[0].entry(1), Some(1));
}

#[test]
fn hot_tables_reject_bad_lines() {
    for bad in [
        "[Track\n",
        "[Options]\nno equals sign\n",
        "[Mystery]\na=b\n",
        "[TrackData]\n0x100=far\n",
        "[Patch]\n1=0,name,unquoted\n",
        "[Track]\n1=0,short,1,2\n",
    ] {
        assert!(Hot::parse(bad.as_bytes()).is_err(), "{bad:?}");
    }
}

#[test]
fn equates_read_any_value_as_a_number() {
    // 0x57baf6 reads an equate's value with 0x5d82c6 whatever it starts
    // with: `one` has an `e`, so it is hexadecimal, and stops at the `o`.
    let hot = Hot::parse(b"[EventMappingEquate]\nk=one\nj=0x10\nk2=12\n").unwrap();
    assert_eq!(hot.equates["k"], 0);
    assert_eq!(hot.equates["j"], 16);
    assert_eq!(hot.equates["k2"], 12);
}

#[test]
fn numbers_read_decimal_hex_and_signs() {
    assert_eq!(number("42"), Some(42));
    assert_eq!(number(" 0x1F "), Some(31));
    assert_eq!(number("-7"), Some(-7));
    assert_eq!(number("-0x10"), Some(-16));
    assert_eq!(number(""), None);
    assert_eq!(number("1.2"), None);
    assert_eq!(number("0x"), None);
}

#[test]
fn modules_resolve_tracks_through_symbols() {
    let module = Module::parse("test", &program(), HSM.as_bytes(), HOT.as_bytes()).unwrap();
    // `tkd_Generic` is given twice; the last (999) wins.
    assert_eq!(module.entry(30), Some(999));
    assert_eq!(module.entry(31), Some(0x101));
    assert_eq!(module.address(0x101), Some(30));
    assert!(module.is_target(0x100) && !module.is_target(0x10));
    let code = module.program.disassemble(&|id| module.is_target(id));
    // The padding at 28 is not an instruction, so a linear walk fails.
    assert!(code.is_err());
}

fn score(cells: &[&str]) -> String {
    let mut text = String::from("version\t7\n# vol\tpri\tmin\tmax\trows\tcols\n");
    text.push_str("\t100\t5\t1\t4\t1\t2\t120\n# cell fields\n");
    for cell in cells {
        text.push_str(cell);
        text.push('\n');
    }
    text
}

#[test]
fn fsc_scores_read_the_score_and_its_cells() {
    let full = "\t1\t2\t3\t4\t5\t6\t7\t8\t9\t10\t11\t12\t13\t14\t15\t16\t17\t18\tbird.xa\t0";
    let empty = "\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\tNONE";
    let parsed = Score::parse(score(&[full, empty]).as_bytes()).unwrap();
    assert_eq!(parsed.version, 7);
    assert_eq!(parsed.fields, [100, 5, 1, 4, 1, 2, 120]);
    assert_eq!((parsed.rows, parsed.columns), (1, 2));
    let cell = parsed.cells[0].as_ref().unwrap();
    assert_eq!(cell.file, "bird.xa");
    assert_eq!(cell.fields, (1..=18).collect::<Vec<i64>>());
    assert_eq!(parsed.cells[1], None);

    assert!(
        Score::parse(score(&[full]).as_bytes()).is_err(),
        "a cell short"
    );
    assert!(Score::parse(b"vers 7\n").is_err());
    assert!(Score::parse(score(&[full, "\t1\t2\tbird.xa"]).as_bytes()).is_err());
}

#[test]
fn hit_list_ranges_stop_at_the_entry_cap() {
    // A hundred ranges of 10,001 IDs are a million entries from 800 bytes.
    let text = format!("[GlobalHitList]\n1={}\n", "1-10001,".repeat(100));
    let error = Hot::parse(text.as_bytes()).unwrap_err();
    assert!(error.to_string().contains("more than 100000"), "{error}");
    // Spread over several lists, the cap still counts the whole file.
    let mut text = String::from("[GlobalHitList]\n");
    for list in 0..10 {
        text.push_str(&format!("{list}=1-10001\n"));
    }
    assert!(Hot::parse(text.as_bytes()).is_err());
    // Just under it is fine.
    let text = format!("[GlobalHitList]\n1={}\n", "1-10000,".repeat(10));
    assert_eq!(
        Hot::parse(text.as_bytes()).unwrap().hit_lists[&1].len(),
        100_000
    );
}

#[test]
fn fsc_sizes_that_overflow_are_errors() {
    let text = "version\t7\n# fields\n1\t1\t1\t1\t4294967296\t4294967296\n# cells\n";
    let error = Score::parse(text.as_bytes()).unwrap_err();
    assert!(error.to_string().contains("too large"), "{error}");
    let text = "version\t7\n# fields\n1\t1\t1\t1\t257\t256\n# cells\n";
    assert!(Score::parse(text.as_bytes()).is_err());
}
