//! SLOT decoding by version, as Sims.exe 1.91 reads it: 0x46e5ec for the
//! entry list and 0x46e0de for one entry.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use sims_formats::execution::Slots;
use sims_formats::far;
use sims_formats::iff::Iff;

/// Every SLOT chunk under `root`, from loose IFF files and FAR members,
/// labelled by file (and member) and chunk ID, and the labels of the
/// files with an IFF signature that do not parse.
fn install_slots(root: &Path) -> (Vec<(String, Vec<u8>)>, Vec<String>) {
    type Out = (Vec<(String, Vec<u8>)>, Vec<String>);
    fn chunks(label: &str, bytes: Vec<u8>, out: &mut Out) {
        let signed = bytes.starts_with(b"IFF FILE");
        let Ok(iff) = Iff::parse(bytes) else {
            if signed {
                out.1.push(label.to_owned());
            }
            return;
        };
        for chunk in iff.chunks.iter().filter(|c| &c.tag == b"SLOT") {
            out.0
                .push((format!("{label} #{}", chunk.id), iff.data(chunk).to_vec()));
        }
    }
    // The listing is sorted before use.
    #[allow(clippy::disallowed_methods)]
    fn walk(dir: &Path, out: &mut Out) {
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
    let mut out = (Vec::new(), Vec::new());
    walk(root, &mut out);
    out
}

/// A SLOT header of `version` with `count` entries, the first byte `first`.
fn header(first: u8, version: u32, count: u32) -> Vec<u8> {
    let mut b = vec![first, 0, 0, 0];
    b.extend(version.to_le_bytes());
    b.extend(b"TOLS");
    b.extend(count.to_le_bytes());
    b
}

/// One entry of version 0, 1 or 2 as 0x46e0f4 reads it: x, y, z (a
/// signed word before version 1), the kind, then a dropped word from 2.
fn legacy_entry(version: u32, kind: u16, offset: [f32; 3], dropped: u16) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend(offset[0].to_le_bytes());
    b.extend(offset[1].to_le_bytes());
    if version >= 1 {
        b.extend(offset[2].to_le_bytes());
    } else {
        b.extend((offset[2] as i16).to_le_bytes());
    }
    b.extend(kind.to_le_bytes());
    if version >= 2 {
        b.extend(dropped.to_le_bytes());
    }
    b
}

/// One entry of version 3 or 4 as 0x46e180 reads it: the kind, the
/// offset, the standing, sitting and ground words, the flags and, from
/// version 4, the snap target.
fn entry_3(version: u32, kind: u16, offset: [f32; 3], words: [i32; 4], snap: i32) -> Vec<u8> {
    let mut b = kind.to_le_bytes().to_vec();
    for n in offset {
        b.extend(n.to_le_bytes());
    }
    for n in words {
        b.extend(n.to_le_bytes());
    }
    if version >= 4 {
        b.extend(snap.to_le_bytes());
    }
    b
}

#[test]
fn versions_0_to_2_read_the_offset_and_kind_only() {
    for (version, stride) in [(0u32, 12), (1, 14), (2, 16)] {
        // A version-0 z is a whole number; later ones keep the fraction.
        let (z1, z2) = if version == 0 {
            (-7.0, 12.0)
        } else {
            (-7.75, 12.5)
        };
        let first = legacy_entry(version, 3, [1.5, -2.25, z1], 0xbeef);
        let second = legacy_entry(version, 0, [-4.0, 8.5, z2], 0xffff);
        assert_eq!(first.len(), stride, "v{version}");
        let mut b = header(0, version, 2);
        b.extend(&first);
        b.extend(&second);
        let slots = Slots::parse(&b).unwrap();
        assert_eq!(slots.version, version);
        assert_eq!(slots.entries.len(), 2, "v{version}");
        let [a, c] = [&slots.entries[0], &slots.entries[1]];
        assert_eq!((a.kind, a.offset), (3, [1.5, -2.25, z1]), "v{version}");
        assert_eq!((c.kind, c.offset), (0, [-4.0, 8.5, z2]), "v{version}");
        // 0x46e164..0x46e178 zero the words a later version stores; the
        // rest keep the defaults the version-4 reader gives them.
        for slot in [a, c] {
            assert_eq!(
                (slot.standing, slot.sitting, slot.ground, slot.flags),
                (0, 0, 0, 0),
                "v{version}"
            );
            assert_eq!(slot.snap_target, -1, "v{version}");
            assert_eq!(
                (slot.proximity, slot.max_size, slot.unknown),
                ([0; 3], 100, 0)
            );
            assert_eq!((slot.gradient, slot.height), (0.0, 0), "v{version}");
            assert_eq!((slot.facing, slot.resolution), (-2, 16), "v{version}");
        }
        assert_eq!(slots.routing(0), Some(a), "v{version}");
        assert!(slots.routing(1).is_none(), "v{version}");
        // Every cut of the header or either entry is short.
        for end in 0..b.len() {
            assert!(Slots::parse(&b[..end]).is_err(), "v{version} at {end}");
        }
        // Bytes after the last entry are not read.
        let mut longer = b.clone();
        longer.extend([0xff; 3]);
        assert_eq!(Slots::parse(&longer).unwrap(), slots, "v{version}");
    }
}

#[test]
fn version_0_reads_z_as_a_signed_word() {
    // 0x46e133 reads a word, 0x46e138 sign-extends it and 0x46e13f
    // loads it as a whole number.
    let mut b = header(0, 0, 1);
    b.extend(0f32.to_le_bytes());
    b.extend(0f32.to_le_bytes());
    b.extend(0xfffdu16.to_le_bytes());
    b.extend(3u16.to_le_bytes());
    assert_eq!(
        Slots::parse(&b).unwrap().entries[0].offset,
        [0.0, 0.0, -3.0]
    );
    b[24..26].copy_from_slice(&0x7fffu16.to_le_bytes());
    assert_eq!(Slots::parse(&b).unwrap().entries[0].offset[2], 32767.0);
}

#[test]
fn version_3_is_version_4_without_the_snap_target() {
    let words = [1, 2, 3, 0x600];
    let first = entry_3(3, 3, [1.5, -2.0, 7.0], words, 0);
    let second = entry_3(3, 0, [0.5, 0.25, -1.0], [4, 5, 6, 7], 0);
    assert_eq!(first.len(), 30);
    let mut b = header(0, 3, 2);
    b.extend(&first);
    b.extend(&second);
    let slots = Slots::parse(&b).unwrap();
    assert_eq!(slots.entries.len(), 2);
    let a = &slots.entries[0];
    assert_eq!((a.kind, a.offset), (3, [1.5, -2.0, 7.0]));
    assert_eq!((a.standing, a.sitting, a.ground, a.flags), (1, 2, 3, 0x600));
    assert_eq!(a.snap_target, -1);
    // The flags stay as stored: 1.91's facing conversion below version 9
    // (0x46e254) is not done here.
    assert_eq!(a.facing, -2);
    let c = &slots.entries[1];
    assert_eq!((c.kind, c.offset), (0, [0.5, 0.25, -1.0]));
    assert_eq!((c.standing, c.sitting, c.ground, c.flags), (4, 5, 6, 7));
    for end in 0..b.len() {
        assert!(Slots::parse(&b[..end]).is_err(), "at {end}");
    }

    // The same entries as version 4 add the snap target and nothing
    // else: the version-4 defaults are as before.
    let mut four = header(0, 4, 2);
    four.extend(entry_3(4, 3, [1.5, -2.0, 7.0], words, 9));
    four.extend(entry_3(4, 0, [0.5, 0.25, -1.0], [4, 5, 6, 7], -1));
    let four = Slots::parse(&four).unwrap();
    assert_eq!(four.entries[0].snap_target, 9);
    let mut expected = slots.entries.clone();
    expected[0].snap_target = 9;
    assert_eq!(four.entries, expected);
    for slot in &four.entries {
        assert_eq!(
            (slot.proximity, slot.max_size, slot.unknown),
            ([0; 3], 100, 0)
        );
        assert_eq!((slot.gradient, slot.height), (0.0, 0));
        assert_eq!((slot.facing, slot.resolution), (-2, 16));
    }
}

#[test]
fn the_header_boundaries() {
    let entry = legacy_entry(1, 3, [1.0, 2.0, 3.0], 0);
    let chunk = |first: u8, version: u32, magic: &[u8; 4]| {
        let mut b = header(first, version, 1);
        b[8..12].copy_from_slice(magic);
        b.extend(&entry);
        b.resize(16 + 70, 0);
        b
    };
    assert!(Slots::parse(&chunk(0, 1, b"TOLS")).is_ok());
    // 1.91 compares the version as signed (0x46e0e1): 11 to 0x7fffffff
    // read as version 10 and 0x80000000 on as version 0. Refused here.
    for version in [11, 12, 0x7fff_ffff, 0x8000_0000, u32::MAX] {
        let error = Slots::parse(&chunk(0, version, b"TOLS")).unwrap_err();
        assert!(
            error.to_string().contains("unsupported SLOT version"),
            "{version}: {error}"
        );
    }
    // 1.91 does not check the magic; required here.
    let error = Slots::parse(&chunk(0, 1, b"SLOT")).unwrap_err();
    assert!(error.to_string().contains("invalid SLOT magic"), "{error}");
    // A non-zero first byte has 1.91 byte-swap the count and the integer
    // fields (0x464edd), not the version or the floats. Here the first
    // word is read and dropped, and every field stays little-endian.
    assert_eq!(
        Slots::parse(&chunk(1, 1, b"TOLS")).unwrap(),
        Slots::parse(&chunk(0, 1, b"TOLS")).unwrap()
    );
}

#[test]
fn non_finite_geometry_is_refused_at_every_version() {
    // 1.91 never checks that the offset or gradient is finite (it scales
    // the gradient below version 10); refused here.
    for version in 0u32..=10 {
        let stride = [12, 14, 16, 30, 34, 54, 54, 58, 62, 66, 70][version as usize];
        let base = if version <= 2 {
            legacy_entry(version, 3, [1.0, 2.0, 3.0], 0)
        } else {
            let mut e = entry_3(version, 3, [1.0, 2.0, 3.0], [0; 4], -1);
            e.resize(stride, 0);
            e
        };
        assert_eq!(base.len(), stride, "v{version}");
        let mut ok = header(0, version, 1);
        ok.extend(&base);
        assert!(Slots::parse(&ok).is_ok(), "v{version}");
        // Byte offsets of x, y and z (z is a word in version 0).
        let fields = if version <= 2 {
            vec![0, 4, 8]
        } else {
            vec![2, 6, 10]
        };
        let gradient = (version >= 7).then_some(54);
        for at in fields
            .into_iter()
            .filter(|&at| version > 0 || at != 8)
            .chain(gradient)
        {
            for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                let mut b = ok.clone();
                b[16 + at..16 + at + 4].copy_from_slice(&bad.to_le_bytes());
                let error = Slots::parse(&b).unwrap_err();
                assert!(
                    error.to_string().contains("non-finite SLOT geometry"),
                    "v{version} at {at}: {error}"
                );
            }
        }
    }
}

#[test]
fn every_install_slot_parses_whole_with_a_zero_first_byte() {
    let Some(root) = std::env::var_os("SIMS_INSTALL").map(PathBuf::from) else {
        eprintln!("skipping: set SIMS_INSTALL to read the install's SLOT chunks");
        return;
    };
    let mut versions = BTreeMap::<u32, usize>::new();
    let (chunks, unparsed) = install_slots(&root);
    assert!(
        unparsed.is_empty(),
        "IFF files that do not parse: {unparsed:?}"
    );
    for (label, data) in chunks {
        // Parsing refuses a short chunk, another magic and a non-finite
        // offset or gradient.
        let slots = Slots::parse(&data).unwrap_or_else(|e| panic!("{label}: {e}"));
        *versions.entry(slots.version).or_default() += 1;
        assert_eq!(data[0], 0, "{label}: 1.91 would byte-swap it");
        let stride = match slots.version {
            4 => 34,
            5 | 6 => 54,
            7 => 58,
            8 => 62,
            9 => 66,
            10 => 70,
            v => panic!("{label}: version {v}"),
        };
        assert_eq!(data.len(), 16 + stride * slots.entries.len(), "{label}");
    }
    // The stock install holds 51 SLOT chunks of version 4, 677 of 6, 71
    // of 7, 15 of 8, one of 9 and 899 of 10: none of version 3 or older,
    // none of 5 and none past 10. Extra copies only raise the counts.
    for (version, least) in [(4, 51), (6, 677), (7, 71), (8, 15), (9, 1), (10, 899)] {
        let found = versions.get(&version).copied().unwrap_or(0);
        assert!(
            found >= least,
            "v{version}: {found} < {least}; {versions:?}"
        );
    }
}
