//! The manifest's scenes: parsing them and the streams and recordings they name.

use super::*;

/// The recording a scene replays and the leg its lot is:
/// `recording = <name> <house>`, as indexes in [`RECORDINGS`] and its legs.
fn recording(name: &str, value: &str) -> Result<(usize, usize), String> {
    let words: Vec<&str> = value.split_whitespace().collect();
    let [which, house] = words[..] else {
        return Err(format!(
            "{name}: `recording` is a recording's name and a house"
        ));
    };
    let index = RECORDINGS
        .iter()
        .position(|r| r.name == which)
        .ok_or(format!(
            "{name}: no recording {which:?}; known: {:?}",
            RECORDINGS.iter().map(|r| r.name).collect::<Vec<_>>()
        ))?;
    let legs = RECORDINGS[index].legs;
    let leg = house
        .parse::<u32>()
        .ok()
        .and_then(|house| legs.iter().position(|l| l.house == house))
        .ok_or(format!(
            "{name}: recording {which:?} runs no house {house:?}; it runs {:?}",
            legs.iter().map(|l| l.house).collect::<Vec<_>>()
        ))?;
    Ok((index, leg))
}

/// What the recording's update left, which the replay must reach:
/// `streams = <tick> <lot stream> <global stream> <C runtime stream>`.
fn streams(name: &str, value: &str) -> Result<[u32; 4], String> {
    let words: Vec<&str> = value.split_whitespace().collect();
    let [_, _, _, _] = words[..] else {
        return Err(format!(
            "{name}: `streams` is a tick and the lot, global and C runtime streams"
        ));
    };
    let mut out = [0; 4];
    for (slot, word) in out.iter_mut().zip(&words) {
        *slot = word
            .parse()
            .map_err(|_| format!("{name}: `streams` {word:?} is not a 32-bit number"))?;
    }
    Ok(out)
}

/// What a lot's update left: tick and the three streams, as `streams`.
pub(super) fn streams_of(game: &Game) -> [u32; 4] {
    let world = game.lot().world();
    [
        world.ticks,
        world.lot_rng.state(),
        world.global_rng.state(),
        world.crt_rng.state(),
    ]
}

/// One scene of the manifest.
#[derive(Debug)]
pub(super) struct Scene {
    pub(super) name: String,
    /// The recording the scene replays and its leg (indexes in
    /// [`RECORDINGS`] and its legs);
    /// none for the Goth house.
    pub(super) recording: Option<(usize, usize)>,
    /// The recording's tick and streams after the scene's update, which
    /// the replay must hold (given with `recording`, always).
    pub(super) streams: Option<[u32; 4]>,
    pub(super) tick: u32,
    pub(super) paused_ticks: u32,
    /// Camera rotation already active before pausing an unrecorded scene
    /// (`0..=3`, default `0`). Any difference from `camera.rotation` is
    /// applied via `Move::Rotate(true)` after pausing so the native
    /// `0x4a7f9b -> 0x4b1bda` refresh runs in exact order.
    pub(super) pre_rotation: u8,
    pub(super) camera: Camera,
    pub(super) paused: bool,
    pub(super) strip: bool,
    /// The live-mode panel the strip shows: opened with its own button,
    /// or, in a replay, the one the recording opened.
    pub(super) panel: Option<LivePanel>,
    /// Where the player pressed to open the selected Sim's pie menu on the
    /// object under that point, for the frame only.
    pub(super) pie: Option<[i32; 2]>,
    /// Where the player pressed the selected person's family portrait, so
    /// that its tip balloon shows, for the frame only.
    pub(super) tip: Option<[i32; 2]>,
    /// The points the pointer moves to, in order, before the frame, so the
    /// cutaway holds the rooms the original's pointer passed over. The
    /// scene's camera starts with none.
    pub(super) pointer: Vec<[i32; 2]>,
    pub(super) file: String,
    pub(super) original_sha256: String,
    pub(super) ours_sha256: String,
    /// Left out: [left, top, right, bottom) rectangles.
    pub(super) leave_out: Vec<[i64; 4]>,
    /// Each class's floor, in hundredths of a percent.
    pub(super) floors: BTreeMap<&'static str, u32>,
    /// Written with `floors = none`: only `SIMS_RATCHET_NEW` sets its
    /// floors.
    pub(super) new: bool,
    /// The manifest's lines that hold `ours` and `floors`, which an update
    /// rewrites.
    pub(super) ours_line: usize,
    pub(super) floors_line: usize,
}

/// Reads the manifest: a `[name]` line opens a scene, then one
/// `key = value` line for each setting. `#` starts a comment line.
pub(super) fn parse(text: &str) -> Result<Vec<Scene>, String> {
    let mut scenes = Vec::new();
    let mut fields: Vec<(usize, &str, &str)> = Vec::new();
    let mut name: Option<&str> = None;
    let mut finish = |name: Option<&str>, fields: &mut Vec<(usize, &str, &str)>| {
        if let Some(name) = name {
            scenes.push(scene(name, fields));
        }
        fields.clear();
    };
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            finish(name, &mut fields);
            let new = rest
                .strip_suffix(']')
                .ok_or(format!("line {}: {line}", n + 1))?;
            // The name names the difference images too.
            if new.is_empty()
                || !new
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            {
                return Err(format!(
                    "line {}: a scene's name is lowercase letters, digits and hyphens: {new:?}",
                    n + 1
                ));
            }
            name = Some(new);
            continue;
        }
        let (key, value) = line
            .split_once(" = ")
            .ok_or(format!("line {}: not `key = value`: {line}", n + 1))?;
        if name.is_none() {
            return Err(format!(
                "line {}: a setting before the first scene: {line}",
                n + 1
            ));
        }
        fields.push((n, key, value));
    }
    finish(name, &mut fields);
    let scenes: Vec<Scene> = scenes.into_iter().collect::<Result<_, _>>()?;
    let mut names = std::collections::BTreeSet::new();
    if let Some(twice) = scenes.iter().find(|s| !names.insert(s.name.as_str())) {
        return Err(format!("two scenes named {:?}", twice.name));
    }
    if let Some(missing) = BASELINE.iter().find(|b| !names.contains(*b)) {
        return Err(format!(
            "no `[{missing}]`: the baseline scenes stay in the manifest"
        ));
    }
    if let Some(reset) = scenes
        .iter()
        .find(|s| s.new && BASELINE.contains(&s.name.as_str()))
    {
        return Err(format!(
            "`[{}]` is a baseline scene: it keeps its hash and floors (`none` is only for a \
             new scene)",
            reset.name
        ));
    }
    Ok(scenes)
}

/// A floor in hundredths of a percent: `96.51` is 9651. A floor is
/// written with digits, a point and exactly two decimals, at most
/// `100.00`.
pub(super) fn hundredths(word: &str) -> Option<u32> {
    let (whole, part) = word.split_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // At most three whole digits before any arithmetic, so nothing can
    // overflow.
    if !digits(whole) || whole.len() > 3 || part.len() != 2 || !digits(part) {
        return None;
    }
    let value = whole.parse::<u32>().ok()? * 100 + part.parse::<u32>().ok()?;
    (value <= 10_000).then_some(value)
}

pub(super) fn scene(name: &str, fields: &[(usize, &str, &str)]) -> Result<Scene, String> {
    const KEYS: [&str; 21] = [
        "about",
        "recording",
        "streams",
        "tick",
        "paused_ticks",
        "pre_rotation",
        "zoom",
        "rotation",
        "level",
        "origin",
        "walls",
        "paused",
        "strip",
        "panel",
        "pie",
        "tip",
        "pointer",
        "original",
        "ours",
        "leave_out",
        "floors",
    ];
    for (n, key, _) in fields {
        if !KEYS.contains(key) {
            return Err(format!("{name}: line {}: no setting {key:?}", n + 1));
        }
        if *key != "leave_out" && fields.iter().filter(|f| f.1 == *key).count() > 1 {
            return Err(format!("{name}: `{key}` is given twice"));
        }
    }
    let get = |key: &str| -> Result<(usize, &str), String> {
        fields
            .iter()
            .find(|f| f.1 == key)
            .map(|f| (f.0, f.2))
            .ok_or(format!("{name}: no `{key}`"))
    };
    let number = |key: &str, word: &str| -> Result<i64, String> {
        word.parse()
            .map_err(|_| format!("{name}: `{key}`: {word:?}"))
    };
    let yes = |key: &str| -> Result<bool, String> {
        match get(key)?.1 {
            "yes" => Ok(true),
            "no" => Ok(false),
            other => Err(format!("{name}: `{key}` is yes or no, not {other:?}")),
        }
    };
    let origin: Vec<i64> = get("origin")?
        .1
        .split_whitespace()
        .map(|w| number("origin", w))
        .collect::<Result<_, _>>()?;
    let [x, y] = origin[..] else {
        return Err(format!("{name}: `origin` is two numbers"));
    };
    let camera = Camera {
        zoom: match get("zoom")?.1 {
            "far" => Zoom::Far,
            "medium" => Zoom::Medium,
            "near" => Zoom::Near,
            other => return Err(format!("{name}: zoom {other:?}")),
        },
        rotation: {
            let rot = u8::try_from(number("rotation", get("rotation")?.1)?)
                .map_err(|e| format!("{name}: {e}"))?;
            if rot > 3 {
                return Err(format!(
                    "{name}: rotation {rot} out of range (expected 0..=3)"
                ));
            }
            rot
        },
        level: i32::try_from(number("level", get("level")?.1)?)
            .map_err(|e| format!("{name}: {e}"))?,
        origin: [
            i32::try_from(x).map_err(|e| format!("{name}: {e}"))?,
            i32::try_from(y).map_err(|e| format!("{name}: {e}"))?,
        ],
        walls: match get("walls")?.1 {
            "up" => Walls::Up,
            "cutaway" => Walls::Cutaway,
            "down" => Walls::Down,
            other => return Err(format!("{name}: walls {other:?}")),
        },
        focus: Default::default(),
    };
    let (file, original_sha256) = get("original")?
        .1
        .split_once(' ')
        .ok_or(format!("{name}: `original` is a file and its SHA-256"))?;
    // A plain file name: the references are the files in SIMS_RATCHET.
    let plain = matches!(
        Path::new(file).components().collect::<Vec<_>>()[..],
        [std::path::Component::Normal(_)]
    );
    if !plain || file.contains(['/', '\\']) {
        return Err(format!(
            "{name}: `original` {file:?} is not a plain file name inside SIMS_RATCHET"
        ));
    }
    let (ours_line, ours) = get("ours")?;
    let mut leave_out = Vec::new();
    for (_, _, value) in fields.iter().filter(|f| f.1 == "leave_out") {
        let words: Vec<&str> = value.splitn(5, ' ').collect();
        if words.len() < 5 {
            return Err(format!("{name}: `leave_out` is a rectangle and a reason"));
        }
        let mut rect = [0; 4];
        for (r, w) in rect.iter_mut().zip(&words) {
            *r = number("leave_out", w)?;
        }
        let [left, top, right, bottom] = rect;
        // Inside the frame and not empty: a typo must not hide the rest
        // of a row.
        if !(0 <= left && left < right && right <= WIDTH as i64)
            || !(0 <= top && top < bottom && bottom <= HEIGHT as i64)
        {
            return Err(format!(
                "{name}: `leave_out` {rect:?} is not a rectangle inside {WIDTH} by {HEIGHT}"
            ));
        }
        leave_out.push(rect);
    }
    let (floors_line, floor_words) = get("floors")?;
    // `floors = none` with `ours = none` starts a new scene:
    // SIMS_RATCHET_NEW sets both. One without the other is an error.
    let new = floor_words == "none";
    if new != (ours == "none") {
        return Err(format!(
            "{name}: a new scene has both `ours = none` and `floors = none`, not one of them"
        ));
    }
    let words: Vec<&str> = if new {
        Vec::new()
    } else {
        floor_words.split_whitespace().collect()
    };
    let mut floors = BTreeMap::new();
    for pair in words.chunks(2) {
        let [class, value] = pair else {
            return Err(format!("{name}: `floors` is class and share pairs"));
        };
        let Some(&class) = CLASSES.iter().find(|c| *c == class) else {
            return Err(format!("{name}: no class {class:?}"));
        };
        let floor = hundredths(value).ok_or(format!(
            "{name}: floor {value:?} is not a share with two decimals, at most 100.00"
        ))?;
        if floors.insert(class, floor).is_some() {
            return Err(format!("{name}: two floors for {class}"));
        }
    }
    let paused = yes("paused")?;
    let paused_ticks = match fields.iter().find(|f| f.1 == "paused_ticks") {
        Some((_, _, value)) => {
            if !paused {
                return Err(format!("{name}: `paused_ticks` requires `paused = yes`"));
            }
            u32::try_from(number("paused_ticks", value)?)
                .map_err(|e| format!("{name}: `paused_ticks`: {e}"))?
        }
        None => 0,
    };
    let recording = match fields.iter().find(|f| f.1 == "recording") {
        Some((_, _, value)) => Some(recording(name, value)?),
        None => None,
    };
    let streams = match fields.iter().find(|f| f.1 == "streams") {
        Some((_, _, value)) => Some(streams(name, value)?),
        None => None,
    };
    let tick =
        u32::try_from(number("tick", get("tick")?.1)?).map_err(|e| format!("{name}: {e}"))?;
    if recording.is_some() != streams.is_some() {
        return Err(format!(
            "{name}: `recording` and `streams` go together: a replay is held to the \
             recording at every scene"
        ));
    }
    if recording.is_some() && paused_ticks != 0 {
        return Err(format!("{name}: `paused_ticks` is not run on a replay"));
    }
    let pre_rotation = match fields.iter().find(|f| f.1 == "pre_rotation") {
        Some((_, _, value)) => {
            if recording.is_some() {
                return Err(format!("{name}: `pre_rotation` is not used on a replay"));
            }
            let rot = u8::try_from(number("pre_rotation", value)?)
                .map_err(|e| format!("{name}: `pre_rotation`: {e}"))?;
            if rot > 3 {
                return Err(format!(
                    "{name}: pre_rotation {rot} out of range (expected 0..=3)"
                ));
            }
            rot
        }
        None => 0,
    };
    let strip = yes("strip")?;
    let panel = match fields.iter().find(|f| f.1 == "panel") {
        Some((_, _, value)) => {
            if !strip {
                return Err(format!("{name}: `panel` requires `strip = yes`"));
            }
            Some(match *value {
                "needs" => LivePanel::Needs,
                "interests" => LivePanel::Interests,
                "relationships" => LivePanel::Relationships,
                "personality" => LivePanel::Personality,
                "job" => LivePanel::Job,
                "gifts" => LivePanel::Gifts,
                "house" => LivePanel::House,
                other => return Err(format!("{name}: panel {other:?}")),
            })
        }
        None => None,
    };
    let pie = match fields.iter().find(|f| f.1 == "pie") {
        Some((_, _, value)) => {
            let words: Vec<i64> = value
                .split_whitespace()
                .map(|w| number("pie", w))
                .collect::<Result<_, _>>()?;
            let [x, y] = words[..] else {
                return Err(format!("{name}: `pie` is two numbers"));
            };
            if !(0..WIDTH as i64).contains(&x) || !(0..HEIGHT as i64).contains(&y) {
                return Err(format!("{name}: `pie` ({x}, {y}) is outside the frame"));
            }
            if recording.is_none() {
                return Err(format!(
                    "{name}: `pie` is only for a scene a recording reaches"
                ));
            }
            Some([x as i32, y as i32])
        }
        None => None,
    };
    let tip = match fields.iter().find(|f| f.1 == "tip") {
        Some((_, _, value)) => {
            let words: Vec<i64> = value
                .split_whitespace()
                .map(|w| number("tip", w))
                .collect::<Result<_, _>>()?;
            let [x, y] = words[..] else {
                return Err(format!("{name}: `tip` is two numbers"));
            };
            if !(0..WIDTH as i64).contains(&x) || !(0..HEIGHT as i64).contains(&y) {
                return Err(format!("{name}: `tip` ({x}, {y}) is outside the frame"));
            }
            if recording.is_none() {
                return Err(format!(
                    "{name}: `tip` is only for a scene a recording reaches"
                ));
            }
            Some([x as i32, y as i32])
        }
        None => None,
    };
    let pointer = match fields.iter().find(|f| f.1 == "pointer") {
        Some((_, _, value)) => {
            let words: Vec<i64> = value
                .split_whitespace()
                .map(|w| number("pointer", w))
                .collect::<Result<_, _>>()?;
            if words.is_empty() || !words.len().is_multiple_of(2) {
                return Err(format!("{name}: `pointer` is pairs of numbers"));
            }
            if recording.is_none() {
                return Err(format!(
                    "{name}: `pointer` is only for a scene a recording reaches"
                ));
            }
            words
                .chunks(2)
                .map(|pair| {
                    let [x, y] = [pair[0], pair[1]];
                    if !(0..WIDTH as i64).contains(&x) || !(0..HEIGHT as i64).contains(&y) {
                        return Err(format!("{name}: `pointer` ({x}, {y}) is outside the frame"));
                    }
                    Ok([x as i32, y as i32])
                })
                .collect::<Result<_, _>>()?
        }
        None => Vec::new(),
    };
    Ok(Scene {
        name: name.to_string(),
        recording,
        streams,
        tick,
        paused_ticks,
        pre_rotation,
        camera,
        paused,
        strip,
        panel,
        pie,
        tip,
        pointer,
        file: file.to_string(),
        original_sha256: original_sha256.to_string(),
        ours_sha256: ours.to_string(),
        leave_out,
        floors,
        new,
        ours_line,
        floors_line,
    })
}
