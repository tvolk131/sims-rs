//! Subjects that are not regular files, and multi-tile objects.

use super::*;

#[cfg(unix)]
#[test]
fn a_subject_that_is_not_a_regular_file_is_refused() {
    // Compiling a FIFO named as the subject would block on the open.
    let dir = scratch("fifo-subject");
    let fifo = dir.join("subject.antics");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo");
    assert!(made.success());
    let path = dir.join("spec.test.toml");
    std::fs::write(
        &path,
        "[subject]\nantics = \"subject.antics\"\n\n[[test]]\nname = \"t\"\ntree = 1\n",
    )
    .unwrap();
    let e = run_test_file(&TestFile::read(&path).unwrap(), &path)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("subject.antics") && e.contains("not a regular file"),
        "{e}"
    );
}

/// The bed's cases: the Sim starts sleeping within three turns (the settle sound proves
/// the action ran), and a busy Sim never starts it.
const BED_CASES: &str = r#"
[sim]
motives = { energy = 0 }

[[test]]
name = "left"
interaction = "Sleep (Left Side)"
turns = 3
expect = { result = "yield", sounds = ["open_double_bed_settle"] }

[[test]]
name = "busy"
interaction = "Sleep (Left Side)"
turns = 3
given = { sim = { priority = 100 } }
expect = { result = "yield" }
"#;

/// A copy of `open-pack`'s sources in `dir` (the compiler wants the subject inside its
/// pack), its double bed given a Main that does not return if the pack's has none (an
/// object without one gets `return true;`, which the lot update faults on) and its
/// entries' walks over taken out (the runner's lot has no routes). Returns the pack and
/// the bed.
fn looping_bed(dir: &Path) -> (PathBuf, PathBuf) {
    let pack = dir.join("pack");
    for sub in ["", "objects", "templates", "common"] {
        std::fs::create_dir_all(pack.join(sub)).unwrap();
        // Copied in name order (the listing's own order depends on the filesystem).
        #[allow(clippy::disallowed_methods)]
        let mut entries: Vec<_> = std::fs::read_dir(open_pack().join(sub))
            .unwrap()
            .map(|e| e.unwrap())
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name();
            let keep = Path::new(&name)
                .extension()
                .is_some_and(|x| x == "antics" || x == "toml");
            if keep && e.file_type().unwrap().is_file() {
                std::fs::copy(e.path(), pack.join(sub).join(&name)).unwrap();
            }
        }
    }
    let bed = pack.join("objects/open-double-bed.antics");
    // The runner's lot has no routes, so the bed's entries would give up on their walk over:
    // the copy's entries start where the Sim stands, so the cases test the tiles, not routing.
    let walk = "        if !approach_near(sim) {\n            return false;\n        }\n";
    let src = std::fs::read_to_string(&bed)
        .unwrap()
        .replace(walk, "")
        .replace("use crate::common::helpers::approach_near;\n", "");
    assert!(!src.contains("approach_near"), "every walk is taken out");
    let at = src.find("\nimpl Object for ").expect("the bed's object");
    let close = at + src[at..].find("\n}\n").unwrap() + 1;
    let text = if src[at..close].contains("fn run(") {
        src
    } else {
        format!(
            "{}\n    fn run(&mut self) {{\n        loop {{\n            sleep(1);\n        }}\n    }}\n{}",
            &src[..close],
            &src[close..]
        )
    };
    std::fs::write(&bed, text).unwrap();
    (pack, bed)
}

fn assert_bed(r: &FileReport) {
    let f = failures(r, "left");
    assert!(f.is_empty(), "{f:?}");
    assert_eq!(
        failures(r, "busy"),
        vec![
            "result: expected yield, got unavailable (the Sim never started \"Sleep (Left \
                 Side)\" in 3 turns (it is still queued; a Sim whose person.priority is not 0 \
                 is busy))"
                .to_owned()
        ]
    );
}

/// A multi-tile object stands as a group; the room's placement is for one-tile objects.
#[test]
fn a_placed_multi_tile_object_is_a_setup_error() {
    let bed_dir = scratch("placed-bed");
    let (pack, bed) = looping_bed(&bed_dir);
    let r = run_spec(
        "placed-bed-spec",
        &[],
        &format!(
            "[subject]\nantics = \"{}\"\npack = \"{}\"\n\n[lot]\nroom = true\n{BED_CASES}",
            bed.display(),
            pack.display()
        ),
    );
    let f = failures(&r, "left");
    assert!(
        f.len() == 1
            && f[0].starts_with("setup: placing the subject: ")
            && f[0].contains("multi-tile object")
            && f[0].contains("one-tile objects only"),
        "{f:?}"
    );
}

/// `expect.objects` counts one-tile objects: a multi-tile object's tiles carry GUIDs of
/// their own, so counting the slug's GUID would say nothing about its instances.
#[test]
fn expect_objects_on_a_multi_tile_object_is_a_setup_error() {
    let bed_dir = scratch("objects-bed");
    let (pack, bed) = looping_bed(&bed_dir);
    let r = run_spec(
        "objects-bed-spec",
        &[],
        &format!(
            "[subject]\nantics = \"{}\"\npack = \"{}\"\n\n[sim]\nmotives = {{ energy = 0 }}\n\n[[test]]\nname = \"counted\"\ninteraction = \"Sleep (Left Side)\"\nturns = 3\nexpect = {{ objects = {{ open-double-bed = 1 }} }}\n",
            bed.display(),
            pack.display()
        ),
    );
    let f = failures(&r, "counted");
    assert!(
        f.len() == 1
            && f[0].starts_with("setup: expect.objects.open-double-bed: ")
            && f[0].contains("multi-tile object")
            && f[0].contains("one-tile objects only"),
        "{f:?}"
    );
}

/// A multi-tile object's pie menu targets its lead tile; the runner runs the entry on
/// the target the menu gives it.
#[test]
fn a_multi_tile_objects_interaction_runs() {
    let bed_dir = scratch("tiles-bed");
    let (pack, bed) = looping_bed(&bed_dir);
    let r = run_spec(
        "tiles",
        &[],
        &format!(
            "[subject]\nantics = \"{}\"\npack = \"{}\"\n{BED_CASES}",
            bed.display(),
            pack.display()
        ),
    );
    assert_bed(&r);
}

/// A tile whose OBJD word 7 is -1 uses its group master's interaction table (sims-vm's
/// `Program::interactions`); its names are the master table's TTAs. The fixture is the
/// compiled `open-double-bed` with every tile but the master set to inherit.
#[test]
fn a_tile_that_inherits_its_masters_table_keeps_its_names() {
    use sims_formats::iff::{ChunkData, Iff};
    let dir = scratch("inherited");
    let (pack, bed) = looping_bed(&dir);
    let bytes = sims_antics::v2::compile_v2_object_file(&bed, Some(&pack))
        .unwrap()
        .iff_bytes;
    let iff = Iff::parse(bytes).unwrap();
    let word = |data: &[u8], i: usize| i16::from_le_bytes([data[2 * i], data[2 * i + 1]]);
    let mut patched = 0;
    let chunks: Vec<ChunkData> = iff
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .map(|c| {
            let mut data = iff.data(c).to_vec();
            if &c.tag == b"OBJD" && word(&data, 10) != 0 && word(&data, 11) != -1 {
                assert!(word(&data, 7) > 0, "the tile names a table of its own");
                data[14..16].copy_from_slice(&(-1i16).to_le_bytes());
                patched += 1;
            }
            ChunkData {
                tag: c.tag,
                id: c.id,
                flags: c.flags,
                label: c.label.clone(),
                data,
            }
        })
        .collect();
    assert!(patched >= 2, "the bed's tiles: {patched}");
    std::fs::write(
        dir.join("inherited.iff"),
        sims_antics::encode::encode_iff_with_rsmp(&chunks).unwrap(),
    )
    .unwrap();
    let path = dir.join("inherited.test.toml");
    std::fs::write(
        &path,
        format!("[subject]\niff = \"inherited.iff\"\n{BED_CASES}"),
    )
    .unwrap();
    let r = run_test_file(&TestFile::read(&path).unwrap(), &path).unwrap();
    assert_bed(&r);
}
