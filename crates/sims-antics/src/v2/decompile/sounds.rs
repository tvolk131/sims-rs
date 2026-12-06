//! The object's sound list: a lift writes an FWAV as `const NAME: Sound = Sound::fwav(N, "wav");`
//! in the inherent `impl`, and those no code names (an animation's events play them by WAV
//! name) move to `const SOUNDS: &[Sound] = &[..];` in `impl Object for`. The bytes stay: an
//! object with a sound list writes its FWAVs in id order, the order a lift writes them in.

/// Whether `text` names `ident` other than in its declaration line `decl`: any whole-word
/// occurrence, in code, a string or a comment alike.
fn named_elsewhere(text: &str, ident: &str, decl: &str) -> bool {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.lines().filter(|l| *l != decl).any(|line| {
        line.match_indices(ident).any(|(at, _)| {
            let before = line[..at].chars().next_back();
            let after = line[at + ident.len()..].chars().next();
            !before.is_some_and(is_word) && !after.is_some_and(is_word)
        })
    })
}

/// `const NAME: Sound = Sound::fwav(N, "wav");` (four spaces in) as `(NAME, N, entry)`, the
/// entry the `Sound::fwav(..)` it lists.
fn sound_const(line: &str) -> Option<(&str, u16, &str)> {
    let rest = line.strip_prefix("    const ")?;
    let (name, rest) = rest.split_once(": Sound = ")?;
    let entry = rest.strip_suffix(';')?;
    let args = entry.strip_prefix("Sound::fwav(")?.strip_suffix(')')?;
    let (id, wav) = args.split_once(", ")?;
    if !wav.starts_with('"')
        || !wav.ends_with('"')
        || wav.len() < 2
        || wav[1..wav.len() - 1].contains('"')
    {
        return None;
    }
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    Some((name, id.parse().ok()?, entry))
}

/// `text` with the sound consts no code names listed in `impl Object for`'s `SOUNDS` (see the
/// module docs); unchanged for an object from a template (whose sounds may override its
/// template's), one whose sounds are not all written in id order, or one with two sounds of one
/// WAV name.
pub(super) fn list_unnamed_sounds(text: String) -> String {
    if text.contains("from_template") || text.contains("const SOUNDS:") {
        return text;
    }
    let lines: Vec<&str> = text.lines().collect();
    let sounds: Vec<(usize, &str, u16, &str)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| sound_const(l).map(|(n, id, e)| (i, n, id, e)))
        .collect();
    if !sounds.windows(2).all(|w| w[0].2 < w[1].2) {
        return text;
    }
    // FWAVs sharing a name: the compiler gives the first declared the name and the later ones a
    // placeholder by id, so moving one would change which is first (and could make a
    // placeholder collide with another FWAV's name).
    let mut wavs = std::collections::BTreeSet::new();
    if !sounds.iter().all(|(.., entry)| {
        let wav = entry.split_once(", ").map_or(*entry, |(_, w)| w);
        wavs.insert(wav.to_ascii_lowercase())
    }) {
        return text;
    }
    let unnamed: Vec<&(usize, &str, u16, &str)> = sounds
        .iter()
        .filter(|(i, name, ..)| !named_elsewhere(&text, name, lines[*i]))
        .collect();
    if unnamed.is_empty() {
        return text;
    }
    // The end of `impl Object for`'s consts: its `VARIANTS` list's `];`, or its last
    // one-line `const`.
    let Some(object) = lines.iter().position(|l| l.starts_with("impl Object for ")) else {
        return text;
    };
    let mut at = None;
    let mut in_list = false;
    for (i, l) in lines.iter().enumerate().skip(object + 1) {
        if in_list {
            if *l == "    ];" {
                in_list = false;
                at = Some(i);
            }
            continue;
        }
        if l.starts_with("    const ") && l.ends_with("= &[") {
            in_list = true;
        } else if l.starts_with("    const ") && l.ends_with(';') {
            at = Some(i);
        } else {
            break;
        }
    }
    let Some(at) = at else {
        return text;
    };
    if unnamed.iter().any(|(i, ..)| *i <= at) {
        return text;
    }
    let moved: std::collections::BTreeSet<usize> = unnamed.iter().map(|(i, ..)| *i).collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 2);
    for (i, l) in lines.iter().enumerate() {
        if moved.contains(&i) {
            continue;
        }
        // The blank line after the sounds goes with them when none stays.
        if l.is_empty()
            && i > 0
            && moved.contains(&(i - 1))
            && out.last().is_some_and(|p| p.is_empty())
        {
            continue;
        }
        out.push((*l).to_owned());
        if i == at {
            out.push("    const SOUNDS: &[Sound] = &[".to_owned());
            for (.., entry) in &unnamed {
                out.push(format!("        {entry},"));
            }
            out.push("    ];".to_owned());
        }
    }
    let mut joined = out.join("\n");
    if text.ends_with('\n') {
        joined.push('\n');
    }
    joined
}
