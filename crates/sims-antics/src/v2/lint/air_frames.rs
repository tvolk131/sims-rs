//! `.air` frames: index words, local culprits, frame parsing and verified frames.

use super::*;

/// `word[N]` literal indices in `.air` text: `(word, N)` for decimal and hex `N`.
pub(super) fn raw_index_words(code: &str) -> Vec<(&str, i64)> {
    let mut out = Vec::new();
    for (pos, _) in code.match_indices('[') {
        // Identifier bytes are ASCII, so the byte after the last other byte starts a char.
        let word_start = code.as_bytes()[..pos]
            .iter()
            .rposition(|&b| !(b.is_ascii_alphanumeric() || b == b'_'))
            .map_or(0, |n| n + 1);
        let word = &code[word_start..pos];
        let Some(len) = code[pos + 1..].find(']') else {
            continue;
        };
        if let Some(n) = parse_air_int(code[pos + 1..pos + 1 + len].trim())
            && !word.is_empty()
        {
            out.push((word, n));
        }
    }
    out
}

/// An `.air` integer literal: decimal or `0x` hex, `_` separators allowed.
fn parse_air_int(text: &str) -> Option<i64> {
    let text = text.replace('_', "");
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// The `$Local:N` / `$TimeLocal:N` tokens of a string: `(token as written, N)`. The game's
/// loader may read `¡` as `o` and `Õ` as `'` (as the MIR's `strings_read` does), so a
/// `$L¡cal:N` is one too.
pub(super) fn local_tokens(text: &str) -> Vec<(String, usize)> {
    let loaded = text.replace('\u{a1}', "o").replace('\u{d5}', "'");
    let mut out = Vec::new();
    for prefix in ["$Local:", "$TimeLocal:"] {
        for (pos, _) in loaded.match_indices(prefix) {
            let digits: String = loaded[pos + prefix.len()..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            if let Ok(n) = digits.parse() {
                // The mapping is char for char: the written token is at the same chars.
                let at = loaded[..pos].chars().count();
                let len = prefix.len() + digits.len();
                out.push((text.chars().skip(at).take(len).collect(), n));
            }
        }
    }
    out
}

/// The v2 `let` an `.air` local name lowers from (`__v_count_3` -> `count`).
pub(super) fn let_source_name(air: &str) -> Option<&str> {
    let rest = air.strip_prefix("__v_")?;
    let (name, id) = rest.rsplit_once('_')?;
    (!name.is_empty() && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some(name)
}

/// What a crowded frame's locals are, largest groups first (`None` when no group
/// repeats), e.g. "12 × `ingredient`".
pub(super) fn local_culprits(frame: &AirFrame) -> Option<String> {
    let mut groups: BTreeMap<String, usize> = BTreeMap::new();
    for slot in &frame.slots[frame.raw_slots..] {
        let base = let_source_name(slot).map_or_else(
            || match slot.rsplit_once('_') {
                Some((head, id)) if id.bytes().all(|b| b.is_ascii_digit()) => {
                    format!("`{head}` temporaries")
                }
                _ => format!("`{slot}`"),
            },
            |name| format!("`{name}`"),
        );
        *groups.entry(base).or_default() += 1;
    }
    let mut parts: Vec<(usize, String)> = groups
        .into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(name, n)| (n, format!("{n} × {name}")))
        .collect();
    parts.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut shown: Vec<String> = parts.into_iter().take(3).map(|(_, p)| p).collect();
    if frame.raw_slots > 0 {
        shown.insert(
            0,
            format!(
                "{} raw slot(s) up to `local[{}]` before the named locals",
                frame.raw_slots,
                frame.raw_slots - 1
            ),
        );
    }
    (!shown.is_empty()).then(|| shown.join(", "))
}

/// The frames of a lowered `.air` file's trees. Named locals take slots in declaration
/// order after the highest explicit `local[N]` (`.air` lowering's rule). Other forms can
/// reserve slots too (numeric primitive locals), so the caller keeps a frame only when
/// the compiled tree has exactly as many locals ([`verified_frames`]).
pub(super) fn parse_air_frames(air: &str) -> Vec<AirFrame> {
    fn header(line: &str) -> Option<(u16, String, Option<usize>)> {
        let mut parts = line.splitn(3, ' ');
        let word = parts.next()?;
        let id = parts.next()?.parse().ok()?;
        let rest = parts.next()?;
        if !word.bytes().all(|b| b.is_ascii_lowercase()) || !rest.trim_end().ends_with('{') {
            return None;
        }
        let label = rest.strip_prefix('"')?;
        // The label's closing quote: a `\"` inside it is part of the label.
        let bytes = label.as_bytes();
        let mut end = 0;
        while end < bytes.len() && bytes[end] != b'"' {
            end += if bytes[end] == b'\\' { 2 } else { 1 };
        }
        if end >= bytes.len() {
            return None;
        }
        let args = label
            .get(end + 1..)?
            .split_once("args:")
            .and_then(|(_, r)| {
                let r = r.trim_start();
                r[..r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len())]
                    .parse()
                    .ok()
            });
        // The label as the source wrote it: `\x` is `x`.
        let mut decoded = String::new();
        let mut chars = label.get(..end)?.chars();
        while let Some(c) = chars.next() {
            decoded.push(if c == '\\' { chars.next()? } else { c });
        }
        Some((id, decoded, args))
    }
    fn frame(id: u16, label: String, args: Option<usize>, body: &str) -> Option<AirFrame> {
        let code = strip_air_comments(body);
        let mut lets = Vec::new();
        let mut explicit: Option<usize> = None;
        let mut prev: Option<&str> = None;
        let bytes = code.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i];
            if c == b'"' {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
                prev = None;
                continue;
            }
            if c.is_ascii_alphabetic() || c == b'_' {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let word = &code[start..i];
                if word == "local" && code[i..].trim_start().starts_with('[') {
                    let rest = &code[i..].trim_start()[1..];
                    let inner = rest.split(']').next().unwrap_or("").trim();
                    match parse_air_int(inner).map(usize::try_from) {
                        // A frame holds at most 255 locals; anything else is the
                        // compiler's to reject.
                        Some(Ok(n)) if n < 256 => explicit = Some(explicit.map_or(n, |m| m.max(n))),
                        _ => return None,
                    }
                    prev = None;
                    continue;
                }
                if matches!(prev, Some("let" | "local")) {
                    lets.push(word.to_owned());
                    prev = None;
                } else {
                    prev = Some(word);
                }
                continue;
            }
            if !c.is_ascii_whitespace() {
                prev = None;
            }
            i += 1;
        }
        let raw_slots = explicit.map_or(0, |m| m + 1);
        let slots = (0..raw_slots)
            .map(|n| format!("local[{n}]"))
            .chain(lets)
            .collect();
        Some(AirFrame {
            id,
            label,
            slots,
            raw_slots,
            args,
        })
    }
    let mut out = Vec::new();
    let mut current: Option<(u16, String, Option<usize>, String)> = None;
    for line in air.lines() {
        if let Some((_, _, _, body)) = &mut current {
            if line == "}" {
                let (id, label, args, body) = current.take().expect("open tree");
                out.extend(frame(id, label, args, &body));
            } else {
                body.push_str(line);
                body.push('\n');
            }
        } else if let Some((id, label, args)) = header(line) {
            current = Some((id, label, args, String::new()));
        }
    }
    out
}

/// Keeps the frames whose slot count is the compiled tree's local count, so a slot
/// layout the scan got wrong (a reserved slot it does not see, `#[frame(locals = )]`) is
/// dropped rather than trusted.
pub(super) fn verified_frames(
    frames: BTreeMap<String, Vec<AirFrame>>,
    compiled: Option<&[crate::compile::CompiledObject]>,
) -> BTreeMap<String, Vec<AirFrame>> {
    let single = frames.len() == 1;
    frames
        .into_iter()
        .map(|(name, list)| {
            let obj = compiled.and_then(|objects| {
                objects
                    .iter()
                    .find(|o| o.name == name)
                    .or_else(|| objects.first().filter(|_| single && objects.len() == 1))
            });
            let kept = list
                .into_iter()
                .filter(|f| {
                    obj.is_some_and(|o| {
                        o.behaviors
                            .values()
                            .any(|b| b.id == f.id && usize::from(b.locals) == f.slots.len())
                    })
                })
                .collect();
            (name, kept)
        })
        .collect()
}

/// Expands a lint input's objects, or `None` when it does not expand on its own.
/// The file's objects as `check` lowers them, or where lowering stopped (`None` when the
/// error has no place).
pub(super) fn expand_for_lint(
    input: &LintInput,
) -> std::result::Result<Vec<crate::v2::ExpandedV2Object>, Option<Span>> {
    let lowered = match pack_config(input) {
        // The file as the linter read it (`input.source`), not read again: the byte checks
        // build edits of that text, so the baseline must be built from it too.
        Some(config) => config.and_then(|(label, config)| {
            crate::v2::resolve_v2_source(&label, &input.source, &config)
                .and_then(|resolved| crate::v2::lower_resolved_module(&resolved))
        }),
        None => crate::v2::expand_v2_source_to_objects(
            &input.name,
            &input.source,
            &crate::v2::PackResolverConfig::default(),
        ),
    };
    lowered.map_err(|e| e.span)
}
