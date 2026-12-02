//! `TTAB` decoding by version, as Sims.exe 1.91 reads it: 0x475cc0 for the
//! header, 0x475f57 from version 6 and 0x47603d before it.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use sims_formats::behavior::{Interaction, InteractionTable};
use sims_formats::far;
use sims_formats::iff::Iff;

/// Bytes in the little-endian order the tables use.
#[derive(Default)]
struct Bytes(Vec<u8>);

impl Bytes {
    fn table(count: u16, version: u16) -> Self {
        Self(Vec::new()).w(count).w(version)
    }
    fn w(mut self, value: u16) -> Self {
        self.0.extend(value.to_le_bytes());
        self
    }
    fn d(mut self, value: u32) -> Self {
        self.0.extend(value.to_le_bytes());
        self
    }
    fn f(mut self, value: f32) -> Self {
        self.0.extend(value.to_le_bytes());
        self
    }
}

fn only(bytes: &Bytes) -> Interaction {
    let table = InteractionTable::parse(&bytes.0).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(table.interactions.len(), 1);
    table.interactions[0].clone()
}

/// (minimum, delta, personality) for each motive.
fn ads(entry: &Interaction) -> Vec<(i16, i16, u16)> {
    entry
        .motives
        .iter()
        .map(|m| (m.minimum, m.delta, m.personality))
        .collect()
}

/// Sixteen zero advertisements with `deltas` set at their motives.
fn sixteen(deltas: &[(usize, i16)]) -> Vec<(i16, i16, u16)> {
    let mut out = vec![(0, 0, 0); 16];
    for &(motive, delta) in deltas {
        out[motive].1 = delta;
    }
    out
}

/// The fields the constructor (0x475e23) sets and the readers before
/// version 6 may leave: (test, flags, string index, attenuation code,
/// autonomy, joining index).
fn header(entry: &Interaction) -> (u16, u32, u32, u32, u32, i32) {
    (
        entry.test,
        entry.flags,
        entry.string_index,
        entry.attenuation_code,
        entry.autonomy,
        entry.joining_index,
    )
}

#[test]
fn version_0_names_each_motive_and_keeps_the_constructor_s_defaults() {
    // 0x476056: action, count, then (motive, value) pairs. No test word.
    let entry = only(
        &Bytes::table(1, 0)
            .w(0x1001)
            .w(3)
            .w(5)
            .w(40)
            .w(0)
            .w(0xfff6)
            .w(5)
            .w(7),
    );
    assert_eq!(entry.action, 0x1001);
    // Code 3 and string index = the entry's place (0x475dff).
    assert_eq!(header(&entry), (0, 0, 0, 3, 50, -1));
    // A motive named twice keeps the last value.
    assert_eq!(ads(&entry), sixteen(&[(0, -10), (5, 7)]));
}

#[test]
fn version_1_adds_the_test_word_and_numbers_strings_by_place() {
    // 0x4760c0: action, test, count, then pairs.
    let bytes = Bytes::table(2, 1)
        .w(0x1001)
        .w(0x1002)
        .w(1)
        .w(15)
        .w(9)
        .w(0x1003)
        .w(0)
        .w(0)
        .w(0xffff);
    let table = InteractionTable::parse(&bytes.0).unwrap();
    let [first, second] = &table.interactions[..] else {
        panic!("{:?}", table.interactions);
    };
    assert_eq!(header(first), (0x1002, 0, 0, 3, 50, -1));
    assert_eq!(ads(first), sixteen(&[(15, 9)]));
    assert_eq!((second.action, second.test), (0x1003, 0));
    assert_eq!(second.string_index, 1);
    assert_eq!(ads(second), sixteen(&[]));
}

#[test]
fn versions_0_and_1_refuse_a_motive_outside_the_sixteen_slots() {
    // The original indexes the 16-slot array unchecked (0x476094,
    // 0x476108) and writes outside it.
    for motive in [16u16, 0xffff] {
        let v0 = Bytes::table(1, 0).w(1).w(1).w(motive).w(1);
        let v1 = Bytes::table(1, 1).w(1).w(2).w(1).w(motive).w(1);
        for bytes in [v0, v1] {
            let error = InteractionTable::parse(&bytes.0).unwrap_err();
            assert!(error.to_string().contains("slots"), "{error}");
        }
    }
}

#[test]
fn version_2_reads_the_attenuation_drops_a_word_and_fills_values_in_order() {
    // 0x476139: action, test, count, float (code 0), a dropped word, then
    // one value per motive.
    let entry = only(
        &Bytes::table(1, 2)
            .w(0x1001)
            .w(0x1002)
            .w(3)
            .f(0.25)
            .w(0x7777)
            .w(10)
            .w(0)
            .w(0xffec),
    );
    assert_eq!(header(&entry), (0x1002, 0, 0, 0, 50, -1));
    assert_eq!(entry.attenuation.to_bits(), 0.25f32.to_bits());
    assert_eq!(ads(&entry), sixteen(&[(0, 10), (2, -20)]));
}

#[test]
fn version_3_reads_a_sign_extended_flags_word() {
    // 0x4761cd: action, test, count, flags word (movsx), float (code 0),
    // then one value per motive.
    let entry = only(
        &Bytes::table(1, 3)
            .w(0x1001)
            .w(0)
            .w(2)
            .w(0x8005)
            .f(0.5)
            .w(1)
            .w(2),
    );
    assert_eq!(header(&entry), (0, 0xffff_8005, 0, 0, 50, -1));
    assert_eq!(entry.attenuation.to_bits(), 0.5f32.to_bits());
    assert_eq!(ads(&entry), sixteen(&[(0, 1), (1, 2)]));
}

#[test]
fn version_4_reads_a_word_count_and_no_joining_index() {
    // 0x476268: action, test, count word, flags, string index, float
    // (code 0), autonomy, then one value per motive; the joining index
    // stays the constructor's -1.
    let entry = only(
        &Bytes::table(1, 4)
            .w(0x1001)
            .w(0x1002)
            .w(2)
            .d(0x0000_0105)
            .d(7)
            .f(0.125)
            .d(30)
            .w(4)
            .w(0xfffb),
    );
    assert_eq!(header(&entry), (0x1002, 0x105, 7, 0, 30, -1));
    assert_eq!(entry.attenuation.to_bits(), 0.125f32.to_bits());
    assert_eq!(ads(&entry), sixteen(&[(0, 4), (1, -5)]));
}

#[test]
fn version_5_adds_the_joining_index_and_drops_values_past_sixteen() {
    // 0x476316: as version 4 with the joining index after the autonomy.
    // Values past the 16th are read (the cursor moves past them) and
    // dropped (0x47639a).
    let mut bytes = Bytes::table(2, 5)
        .w(0x1001)
        .w(0x1002)
        .w(17)
        .d(1)
        .d(3)
        .f(0.0)
        .d(50)
        .d(2);
    for value in 1..=17 {
        bytes = bytes.w(value);
    }
    bytes = bytes
        .w(0x1003)
        .w(0)
        .w(0)
        .d(0)
        .d(4)
        .f(0.0)
        .d(0)
        .d(0xffff_ffff);
    let table = InteractionTable::parse(&bytes.0).unwrap();
    let [first, second] = &table.interactions[..] else {
        panic!("{:?}", table.interactions);
    };
    assert_eq!(header(first), (0x1002, 1, 3, 0, 50, 2));
    let filled: Vec<_> = (0..16).map(|m| (m, m as i16 + 1)).collect();
    assert_eq!(ads(first), sixteen(&filled));
    assert_eq!(second.action, 0x1003);
    assert_eq!(header(second), (0, 0, 4, 0, 0, -1));
    assert_eq!(ads(second), sixteen(&[]));
}

#[test]
fn version_5_with_a_dword_count_reads_as_the_original_does() {
    // The install's version 5 tables hold the count as a dword. 1.91
    // reads it as a word (0x476335), so every later field is read two
    // bytes early.
    let entry = only(
        &Bytes::table(1, 5)
            .w(0x1001)
            .w(0x1002)
            .d(16)
            .d(1)
            .d(0)
            .f(0.02)
            .d(50)
            .d(0xffff_ffff)
            .w(10)
            .w(0)
            .w(5)
            .w(0)
            .w(0x19)
            .w(0)
            .w(0)
            .w(0)
            .w(0)
            .w(0)
            .w(0)
            .w(0)
            .w(0)
            .w(0)
            .w(0)
            .w(0),
    );
    assert_eq!(entry.flags, 0x0001_0000);
    assert_eq!(entry.string_index, 0);
    assert_eq!(entry.attenuation.to_bits(), 0xd70a_0000);
    assert_eq!(entry.autonomy, 0x0032_3ca3);
    assert_eq!(entry.joining_index, 0xffff_0000_u32 as i32);
    assert_eq!(ads(&entry), sixteen(&[(0, -1), (1, 10), (3, 5), (5, 0x19)]));
}

#[test]
fn version_6_reads_every_field_as_later_versions_do() {
    // 0x475f37 sends version 6 to the full reader (0x475f57): the
    // attenuation code, then minimum, delta and personality per motive.
    let fields = |version: u16| {
        let entry = only(
            &Bytes::table(1, version)
                .w(0x1001)
                .w(0x1002)
                .d(2)
                .d(0x21)
                .d(4)
                .d(2)
                .f(0.0)
                .d(40)
                .d(1)
                .w(0xff9c)
                .w(45)
                .w(0)
                .w(0xffec)
                .w(0xfff6)
                .w(2)
                .w(0xdead),
        );
        (header(&entry), entry.attenuation.to_bits(), ads(&entry))
    };
    let six = fields(6);
    assert_eq!(six.0, (0x1002, 0x21, 4, 2, 40, 1));
    assert_eq!(six.2, vec![(-100, 45, 0), (-20, -10, 2)]);
    // Bytes after the last entry are not read.
    assert_eq!(fields(7), six);
    assert_eq!(fields(8), six);
}

#[test]
fn an_impossible_count_before_version_6_is_refused() {
    for version in 0..6u16 {
        let bytes = Bytes::table(500, version).w(0).w(0).w(0).w(0);
        assert!(InteractionTable::parse(&bytes.0).is_err(), "{version}");
    }
}

/// Every `TTAB` in the install's IFF files and the IFF members of its FAR
/// archives, with where it came from.
fn install_tables(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn chunks(label: &str, bytes: Vec<u8>, out: &mut Vec<(String, Vec<u8>)>) {
        let Ok(iff) = Iff::parse(bytes) else {
            return;
        };
        for chunk in iff.chunks.iter().filter(|c| &c.tag == b"TTAB") {
            out.push((format!("{label} #{}", chunk.id), iff.data(chunk).to_vec()));
        }
    }
    // The listing is sorted before use.
    #[allow(clippy::disallowed_methods)]
    fn walk(dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let mut entries: Vec<PathBuf> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(&path, out);
                continue;
            }
            let name = path.to_string_lossy().to_lowercase();
            if name.ends_with(".iff") {
                chunks(&name, fs::read(&path).unwrap(), out);
            } else if name.ends_with(".far") {
                let bytes = fs::read(&path).unwrap();
                let len = bytes.len() as u64;
                let Ok(offset) = far::manifest_offset(&bytes, len) else {
                    continue;
                };
                let directory = far::directory(&bytes[offset as usize..], len).unwrap();
                for entry in directory {
                    if !entry.within_payload(offset) {
                        continue;
                    }
                    let start = entry.offset as usize;
                    let member = bytes[start..start + entry.stored_size as usize].to_vec();
                    chunks(&format!("{name}:{}", entry.name), member, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out
}

#[test]
fn every_install_table_before_version_6_loads_with_sixteen_slots() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("skipping: set SIMS_INSTALL to read the install's interaction tables");
        return;
    };
    // (version, has entries) -> tables.
    let mut seen = BTreeMap::<(u16, bool), usize>::new();
    let mut headerless = Vec::new();
    for (label, data) in install_tables(&root) {
        if data.len() < 4 {
            // Read past their end by the original (0x464917); refused here.
            assert!(InteractionTable::parse(&data).is_err(), "{label}");
            headerless.push(data.len());
            continue;
        }
        let table = InteractionTable::parse(&data).unwrap_or_else(|e| panic!("{label}: {e}"));
        *seen
            .entry((table.version, !table.interactions.is_empty()))
            .or_default() += 1;
        if table.version < 6 {
            for entry in &table.interactions {
                assert_eq!(entry.motives.len(), 16, "{label}");
            }
        }
    }
    // The stock install holds 8 tables of version 2, 11 of version 3, 23
    // of version 5 and one empty table of version 6 (no version 4). Extra
    // copies under the install only raise the counts.
    for (key, least) in [
        ((2, true), 8),
        ((3, true), 11),
        ((5, true), 23),
        ((6, false), 1),
    ] {
        let found = seen.get(&key).copied().unwrap_or(0);
        assert!(found >= least, "{key:?}: {found} < {least}; {seen:?}");
    }
    eprintln!("chunks too short for a header: {headerless:?}");
}
