//! The checks the ratchet runs on itself first, on every run: the floors and the arguments, the
//! manifest's scenes, the recordings' legs and the archive reader.

use super::*;

/// Checks the floor and argument parsing on every run, whatever the
/// build: a floor that parsed wrong would turn its class's check off.
pub(super) fn self_check() -> Result<(), String> {
    untar_self_check()?;
    for (word, want) in [
        ("96.51", Some(9651)),
        ("0.00", Some(0)),
        ("100.00", Some(10_000)),
        ("007.50", Some(750)),
        ("100.01", None),
        ("101.00", None),
        ("1000.00", None),
        ("42949672.96", None),
        ("4294967296.00", None),
        ("96.5", None),
        ("96.511", None),
        (".51", None),
        ("-1.00", None),
        ("+1.00", None),
        ("NaN", None),
        ("1e2", None),
        ("", None),
    ] {
        if hundredths(word) != want {
            return Err(format!(
                "floor {word:?} reads as {:?}, not {want:?}",
                hundredths(word)
            ));
        }
    }
    for (line, list, runs) in [
        ("", false, true),
        ("--skip --list", false, true),
        ("-- --list", false, false),
        ("--test-threads 1", false, true),
        ("--test-threads=1 ratch", false, true),
        ("--skip ratchet", false, false),
        ("--skip=rat", false, false),
        ("rat --exact", false, false),
        ("ratchet --exact", false, true),
        ("unrelated --list", true, false),
        ("--list", true, true),
        ("--ignored", false, false),
        ("--include-ignored", false, true),
        ("--skip=", false, false),
        ("--color always -q --nocapture", false, true),
    ] {
        let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        let args = Args::parse(&words).map_err(|e| format!("arguments {line:?}: {e}"))?;
        if args.list != list || args.selects(NAME) != runs {
            return Err(format!(
                "arguments {line:?}: list {}, runs {}; want list {list}, runs {runs}",
                args.list,
                args.selects(NAME)
            ));
        }
    }
    for line in [
        "--skip",
        "ratchet --skip",
        "--list=foo",
        "--exact=yes",
        "--ignored --include-ignored",
        "--frobnicate",
        "-x",
        "--test-threads 0",
        "--test-threads many",
        "--color sometimes",
        "--format fancy",
        "-Z nightly",
    ] {
        let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        if Args::parse(&words).is_ok() {
            return Err(format!(
                "arguments {line:?} are accepted, but libtest refuses them"
            ));
        }
    }
    for (text, want) in [
        ("# only comments\n", "no `[near-r2-0712-bench]`"),
        ("tick = 1\n[a]\n", "before the first scene"),
    ] {
        match parse(text) {
            Err(e) if e.contains(want) => {}
            other => {
                return Err(format!(
                    "manifest {text:?} gives {:?}, not an error naming {want:?}",
                    other.map(|s| s.len())
                ));
            }
        }
    }
    // One scene's settings, with `original`, `ours` and `floors` varied.
    let hash = "0".repeat(64);
    for (original, ours, floors, want) in [
        ("a.ppm", hash.as_str(), "frame 1.00", None),
        ("a.ppm", "none", "none", None),
        (
            "a.ppm",
            "none",
            "frame 1.00",
            Some("both `ours = none` and `floors = none`"),
        ),
        (
            "a.ppm",
            hash.as_str(),
            "none",
            Some("both `ours = none` and `floors = none`"),
        ),
        (
            "/tmp/a.ppm",
            hash.as_str(),
            "frame 1.00",
            Some("plain file name"),
        ),
        (
            "../a.ppm",
            hash.as_str(),
            "frame 1.00",
            Some("plain file name"),
        ),
        (
            "sub/a.ppm",
            hash.as_str(),
            "frame 1.00",
            Some("plain file name"),
        ),
        (
            "sub\\a.ppm",
            hash.as_str(),
            "frame 1.00",
            Some("plain file name"),
        ),
        (".", hash.as_str(), "frame 1.00", Some("plain file name")),
    ] {
        let original = format!("{original} {hash}");
        let fields = [
            (0, "tick", "1"),
            (1, "zoom", "far"),
            (2, "rotation", "0"),
            (3, "level", "1"),
            (4, "origin", "0 0"),
            (5, "walls", "up"),
            (6, "paused", "yes"),
            (7, "strip", "no"),
            (8, "original", original.as_str()),
            (9, "ours", ours),
            (10, "floors", floors),
        ];
        match (scene("a", &fields), want) {
            (Ok(_), None) => {}
            (Err(e), Some(want)) if e.contains(want) => {}
            (got, _) => {
                return Err(format!(
                    "scene with original {original:?}, ours {ours:?}, floors {floors:?} gives \
                     {:?}, want {want:?}",
                    got.map(|s| s.name)
                ));
            }
        }
    }
    let original = format!("a.ppm {hash}");
    for (paused, extra, want_ok, want_err) in [
        ("yes", None, Some(0), None),
        ("yes", Some("0"), Some(0), None),
        ("yes", Some("16817"), Some(16817), None),
        ("no", None, Some(0), None),
        ("no", Some("0"), None, Some("requires `paused = yes`")),
        ("no", Some("1"), None, Some("requires `paused = yes`")),
        ("yes", Some("-1"), None, Some("`paused_ticks`")),
        ("yes", Some("4294967296"), None, Some("`paused_ticks`")),
        ("yes", Some("abc"), None, Some("`paused_ticks`")),
    ] {
        let mut fields = vec![
            (0, "tick", "1"),
            (1, "zoom", "far"),
            (2, "rotation", "0"),
            (3, "level", "1"),
            (4, "origin", "0 0"),
            (5, "walls", "up"),
            (6, "paused", paused),
            (7, "strip", "no"),
            (8, "original", original.as_str()),
            (9, "ours", hash.as_str()),
            (10, "floors", "frame 1.00"),
        ];
        if let Some(value) = extra {
            fields.push((11, "paused_ticks", value));
        }
        match (scene("a", &fields), want_ok, want_err) {
            (Ok(s), Some(n), None) if s.paused_ticks == n => {}
            (Err(e), None, Some(want)) if e.contains(want) => {}
            (got, _, _) => {
                return Err(format!(
                    "scene with paused={paused:?}, paused_ticks={extra:?} gives {:?}, want \
                     ok={want_ok:?} err={want_err:?}",
                    got.map(|s| s.paused_ticks)
                ));
            }
        }
    }
    let dup_fields = [
        (0, "tick", "1"),
        (1, "zoom", "far"),
        (2, "rotation", "0"),
        (3, "level", "1"),
        (4, "origin", "0 0"),
        (5, "walls", "up"),
        (6, "paused", "yes"),
        (7, "paused_ticks", "1"),
        (8, "paused_ticks", "2"),
        (9, "strip", "no"),
        (10, "original", original.as_str()),
        (11, "ours", hash.as_str()),
        (12, "floors", "frame 1.00"),
    ];
    match scene("a", &dup_fields) {
        Err(e) if e.contains("given twice") => {}
        other => {
            return Err(format!(
                "scene with duplicate paused_ticks gives {:?}, want `given twice`",
                other.map(|s| s.paused_ticks)
            ));
        }
    }
    let bad_rot_fields = [
        (0, "tick", "1"),
        (1, "zoom", "far"),
        (2, "rotation", "4"),
        (3, "level", "1"),
        (4, "origin", "0 0"),
        (5, "walls", "up"),
        (6, "paused", "yes"),
        (7, "strip", "no"),
        (8, "original", original.as_str()),
        (9, "ours", hash.as_str()),
        (10, "floors", "frame 1.00"),
    ];
    match scene("a", &bad_rot_fields) {
        Err(e) if e.contains("out of range") => {}
        other => {
            return Err(format!(
                "scene with rotation 4 gives {:?}, want `out of range`",
                other.map(|s| s.camera.rotation)
            ));
        }
    }
    let bad_pre_rot_fields = [
        (0, "tick", "1"),
        (1, "zoom", "far"),
        (2, "rotation", "2"),
        (3, "pre_rotation", "4"),
        (4, "level", "1"),
        (5, "origin", "0 0"),
        (6, "walls", "up"),
        (7, "paused", "yes"),
        (8, "strip", "no"),
        (9, "original", original.as_str()),
        (10, "ours", hash.as_str()),
        (11, "floors", "frame 1.00"),
    ];
    match scene("a", &bad_pre_rot_fields) {
        Err(e) if e.contains("out of range") => {}
        other => {
            return Err(format!(
                "scene with pre_rotation 4 gives {:?}, want `out of range`",
                other.map(|s| s.pre_rotation)
            ));
        }
    }
    let first_recording = format!("{} {}", RECORDINGS[0].name, RECORDINGS[0].legs[0].house);
    let replay_pre_rot_fields = [
        (0, "recording", first_recording.as_str()),
        (1, "streams", "1 2 3 4"),
        (2, "tick", "1"),
        (3, "zoom", "far"),
        (4, "rotation", "2"),
        (5, "pre_rotation", "2"),
        (6, "level", "1"),
        (7, "origin", "0 0"),
        (8, "walls", "up"),
        (9, "paused", "yes"),
        (10, "strip", "no"),
        (11, "original", original.as_str()),
        (12, "ours", hash.as_str()),
        (13, "floors", "frame 1.00"),
    ];
    match scene("a", &replay_pre_rot_fields) {
        Err(e) if e.contains("not used on a replay") => {}
        other => {
            return Err(format!(
                "replay scene with pre_rotation gives {:?}, want `not used on a replay`",
                other.map(|s| s.pre_rotation)
            ));
        }
    }
    let portal = Some((0, 0));
    let at = Some([1, 2, 3, 4]);
    for (recording, streams, paused_ticks, want, want_err) in [
        (None, None, None, (None, None), None),
        (
            Some("magic-town-portal 96"),
            Some("1 2 3 4"),
            None,
            (portal, at),
            None,
        ),
        (
            Some("magic-town-portal 96"),
            Some(" 1  2 3 4"),
            Some("0"),
            (portal, at),
            None,
        ),
        (
            Some("magic-town-portal 96"),
            Some("0 0 0 4294967295"),
            None,
            (portal, Some([0, 0, 0, u32::MAX])),
            None,
        ),
        (
            Some("magic-town-portal 96"),
            Some("0 0 0 4294967296"),
            None,
            (None, None),
            Some("not a 32-bit number"),
        ),
        (
            Some("magic-town-portal 96"),
            Some("1 2 3"),
            None,
            (None, None),
            Some("`streams` is a tick"),
        ),
        (
            Some("magic-town-portal 96"),
            Some("1 2 3 4 5"),
            None,
            (None, None),
            Some("`streams` is a tick"),
        ),
        (
            Some("magic-town-portal 5"),
            Some("1 2 3 4"),
            None,
            (Some((0, 1)), at),
            None,
        ),
        (
            Some("magic-town-portal"),
            Some("1 2 3 4"),
            None,
            (None, None),
            Some("a recording's name and a house"),
        ),
        (
            Some("magic-town-portal 96 5"),
            Some("1 2 3 4"),
            None,
            (None, None),
            Some("a recording's name and a house"),
        ),
        (
            Some("magic-town-portal 40"),
            Some("1 2 3 4"),
            None,
            (None, None),
            Some("runs no house"),
        ),
        (
            Some("magic-town-portal x"),
            Some("1 2 3 4"),
            None,
            (None, None),
            Some("runs no house"),
        ),
        (
            Some("downtown 96"),
            Some("1 2 3 4"),
            None,
            (None, None),
            Some("no recording"),
        ),
        (
            Some("magic-town-portal 96"),
            None,
            None,
            (None, None),
            Some("go together"),
        ),
        (
            Some("magic-town-portal 5"),
            None,
            None,
            (None, None),
            Some("go together"),
        ),
        (
            None,
            Some("1 2 3 4"),
            None,
            (None, None),
            Some("go together"),
        ),
        (
            Some("magic-town-portal 96"),
            Some("1 2 3 4"),
            Some("1"),
            (None, None),
            Some("not run on a replay"),
        ),
    ] {
        let mut fields = vec![
            (0, "tick", "1"),
            (1, "zoom", "far"),
            (2, "rotation", "0"),
            (3, "level", "1"),
            (4, "origin", "0 0"),
            (5, "walls", "up"),
            (6, "paused", "yes"),
            (7, "strip", "no"),
            (8, "original", original.as_str()),
            (9, "ours", hash.as_str()),
            (10, "floors", "frame 1.00"),
        ];
        if let Some(value) = recording {
            fields.push((11, "recording", value));
        }
        if let Some(value) = streams {
            fields.push((12, "streams", value));
        }
        if let Some(value) = paused_ticks {
            fields.push((13, "paused_ticks", value));
        }
        match (scene("a", &fields), want_err) {
            (Ok(s), None) if (s.recording, s.streams) == want => {}
            (Err(e), Some(err)) if e.contains(err) => {}
            (got, _) => {
                return Err(format!(
                    "scene with recording={recording:?}, streams={streams:?}, \
                     paused_ticks={paused_ticks:?} gives {:?}, want {want:?} err={want_err:?}",
                    got.map(|s| (s.recording, s.streams))
                ));
            }
        }
    }
    // Every leg but the last leaves, after its checks and answers: by the
    // trip it asked for, or with no request to the neighborhood view when
    // the next leg is loaded from it. The last stays. (`run` checks that
    // the last leg's come before its last scene.)
    for recording in &RECORDINGS {
        let Some((last, earlier)) = recording.legs.split_last() else {
            return Err(format!("recording {} has no legs", recording.name));
        };
        if last.leaves_after.is_some() || last.asks_trip_at.is_some() {
            return Err(format!("recording {}: its last leg leaves", recording.name));
        }
        // The first leg departs and no other does; frames are in order.
        for (i, leg) in recording.legs.iter().enumerate() {
            if (i == 0) != (leg.via == Via::Depart) {
                return Err(format!(
                    "recording {}: house {} is reached by {:?} as leg {i}",
                    recording.name, leg.house, leg.via
                ));
            }
            // Two panels can show in one update; the answers' order holds
            // them to theirs.
            if !leg.panels.is_sorted_by(|a, b| a.0 <= b.0) {
                return Err(format!(
                    "recording {}: house {}'s special panels are not in order",
                    recording.name, leg.house
                ));
            }
            // An update may be followed by more than one frame (while the
            // Help topics window stopped the updates, Scenario 4's seg4j).
            if leg.frames.is_some_and(|f| !f.is_sorted_by(|a, b| a <= b)) {
                return Err(format!(
                    "recording {}: house {}'s frames are not in order",
                    recording.name, leg.house
                ));
            }
        }
        // A trip on or home needs a trip under way; the neighborhood view
        // is reached only from home.
        let mut travelling = false;
        for leg in recording.legs {
            match leg.via {
                Via::Depart => travelling = true,
                Via::On { .. } if travelling => {}
                Via::Home if travelling => travelling = false,
                Via::Load { .. } if !travelling => {}
                _ => {
                    return Err(format!(
                        "recording {}: house {} is reached by {:?} {} a trip",
                        recording.name,
                        leg.house,
                        leg.via,
                        if travelling { "during" } else { "with no" }
                    ));
                }
            }
        }
        for (leg, next) in earlier.iter().zip(&recording.legs[1..]) {
            let leaves = leg.leaves_after.ok_or(format!(
                "recording {}: house {} is not the last leg and never leaves",
                recording.name, leg.house
            ))?;
            let loaded = matches!(next.via, Via::Load { .. });
            if loaded != leg.asks_trip_at.is_none()
                || leg.asks_trip_at.is_some_and(|at| at > leaves)
            {
                return Err(format!(
                    "recording {}: house {} leaves at {leaves}, not after its trip request, \
                     or asks for a trip before the neighborhood view",
                    recording.name, leg.house
                ));
            }
            if leg.checks.iter().any(|(at, _)| *at > leaves)
                || leg.answers.iter().any(|reply| reply.update > leaves)
                || leg.panels.iter().any(|(at, _, _)| *at > leaves)
                || leg.inputs.iter().any(|(at, _)| *at > leaves)
            {
                return Err(format!(
                    "recording {}: house {} has a check, answer or input after it leaves",
                    recording.name, leg.house
                ));
            }
        }
    }
    let twice = [
        (0, "recording", "magic-town-portal 96"),
        (1, "recording", "magic-town-portal 96"),
        (2, "streams", "1 2 3 4"),
        (3, "tick", "1"),
        (4, "zoom", "far"),
        (5, "rotation", "0"),
        (6, "level", "1"),
        (7, "origin", "0 0"),
        (8, "walls", "up"),
        (9, "paused", "yes"),
        (10, "strip", "no"),
        (11, "original", original.as_str()),
        (12, "ours", hash.as_str()),
        (13, "floors", "frame 1.00"),
    ];
    match scene("a", &twice) {
        Err(e) if e.contains("given twice") => {}
        other => {
            return Err(format!(
                "scene with two recordings gives {:?}, want `given twice`",
                other.map(|s| s.recording)
            ));
        }
    }
    Ok(())
}

/// Checks [`untar`] on archives made here: a good one unpacks, and a
/// member outside the folder, one running past the end, and an end that
/// is not two zero blocks and zero padding are refused.
fn untar_self_check() -> Result<(), String> {
    fn member(name: &str, kind: u8, data: &[u8]) -> Vec<u8> {
        let mut block = [0u8; 512];
        block[..name.len()].copy_from_slice(name.as_bytes());
        let size = format!("{:011o}", data.len());
        block[124..135].copy_from_slice(size.as_bytes());
        block[156] = kind;
        let mut out = block.to_vec();
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(512) * 512, 0);
        out
    }
    let end = vec![0u8; 1024];
    let good = [
        member("d", b'5', b""),
        member("d/f", b'0', b"hello"),
        end.clone(),
    ]
    .concat();
    let dir = TempDir::new()?;
    untar(&good, &dir.0)?;
    let read = std::fs::read(dir.0.join("d/f")).map_err(|e| format!("untar self-check: {e}"))?;
    if read != b"hello" {
        return Err(format!("untar self-check: d/f holds {read:?}"));
    }
    let mut short = member("f", b'0', &[1; 600]);
    short.truncate(700);
    let mut trailing = [member("f", b'0', b"x"), end.clone()].concat();
    trailing.push(1);
    for (case, bytes, want) in [
        (
            "a parent",
            [member("../f", b'0', b"x"), end.clone()].concat(),
            "plain relative",
        ),
        (
            "an absolute path",
            [member("/f", b'0', b"x"), end.clone()].concat(),
            "plain relative",
        ),
        (
            "a link",
            [member("l", b'2', b""), end.clone()].concat(),
            "not handled",
        ),
        ("a short member", short, "past the end"),
        (
            "one zero block",
            [member("f", b'0', b"x"), vec![0; 512]].concat(),
            "zero blocks",
        ),
        ("data after the end", trailing, "zero blocks"),
        ("no end", member("f", b'0', b"x"), "no end"),
    ] {
        let dir = TempDir::new()?;
        match untar(&bytes, &dir.0) {
            Err(e) if e.contains(want) => {}
            other => {
                return Err(format!(
                    "untar self-check: {case} gives {other:?}, want {want:?}"
                ));
            }
        }
    }
    Ok(())
}
