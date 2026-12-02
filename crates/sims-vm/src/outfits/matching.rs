//! Matching suits and textures to patterns, the suit scan order, and body pairs.

use super::*;

/// One node of the native pattern matcher (`0x472657`, `0x4726c5`, `0x47275d`),
/// stored as Windows-1252 bytes.
#[derive(Debug, Clone)]
enum PatternStep {
    Literal(Vec<u8>),
    Choice(Vec<u8>, Vec<u8>),
    Skip(usize),
}

/// Prefix pattern automaton (`0x472657`–`0x4729b2`), returning the maximum
/// matched prefix byte length on Windows-1252 ASCII-case-insensitive comparison.
#[derive(Debug, Clone, Default)]
pub(super) struct Pattern {
    steps: Vec<PatternStep>,
}

impl Pattern {
    pub(super) fn push_literal(&mut self, s: &str) {
        self.steps.push(PatternStep::Literal(encode_cp1252(s)));
    }

    pub(super) fn push_choice(&mut self, a: &str, b: &str) {
        // 0x4726c5 -> 0x4727f1: the NFA always starts at node 0, so a choice
        // appended to an empty pattern can only enter its first branch `a`;
        // `b` is unreachable without a preceding node.
        if self.steps.is_empty() {
            self.steps.push(PatternStep::Literal(encode_cp1252(a)));
        } else {
            self.steps
                .push(PatternStep::Choice(encode_cp1252(a), encode_cp1252(b)));
        }
    }

    pub(super) fn push_skip(&mut self, count: usize) {
        self.steps.push(PatternStep::Skip(count));
    }

    /// `0x4727f1`: returns the longest matched prefix length (in Windows-1252
    /// bytes) across all paths, or `0` if no path completes all steps.
    pub(super) fn match_len(&self, cand: &[u8]) -> usize {
        if self.steps.is_empty() {
            return 0;
        }
        let mut best = 0usize;
        self.walk(0, 0, cand, &mut best);
        best
    }

    fn walk(&self, step_idx: usize, pos: usize, cand: &[u8], best: &mut usize) {
        let Some(step) = self.steps.get(step_idx) else {
            if pos > *best {
                *best = pos;
            }
            return;
        };
        let try_lit = |bytes: &[u8], best: &mut usize| {
            if pos + bytes.len() <= cand.len()
                && cand[pos..pos + bytes.len()].eq_ignore_ascii_case(bytes)
            {
                self.walk(step_idx + 1, pos + bytes.len(), cand, best);
            }
        };
        match step {
            PatternStep::Literal(lit) => try_lit(lit, best),
            PatternStep::Choice(a, b) => {
                try_lit(a, best);
                try_lit(b, best);
            }
            PatternStep::Skip(n) => {
                if pos + *n <= cand.len() {
                    self.walk(step_idx + 1, pos + *n, cand, best);
                }
            }
        }
    }
}

/// Fuzzy best-ratio selector (`0x472a25`), comparing `matched / cp1252_len` in
/// double precision against the stored `f32` score with the native epsilon at
/// `0x667878` (`0.0001_f32`).
#[derive(Default)]
pub(super) struct BestMatch<'a> {
    pub(super) name: &'a str,
    score: f32,
    matched: usize,
}

impl<'a> BestMatch<'a> {
    pub(super) fn consider(&mut self, candidate: &'a str, cand_len: usize, matched: usize) {
        if matched == 0 || cand_len == 0 {
            return;
        }
        let fraction = matched as f64 / cand_len as f64;
        let old = f64::from(self.score);
        if fraction > old
            || ((fraction - old).abs() <= f64::from(0.0001_f32) && matched > self.matched)
        {
            self.name = candidate;
            self.score = fraction as f32;
            self.matched = matched;
        }
    }
}

/// Returns the cached `0x409255` (`0x6e48a0`) walk of `AvatarRegistry`'s
/// appearance hash table, building and caching it on first non-empty use
/// (`0x40922f` retries whenever the cached vector is empty) from
/// `program.people.suit_table` (or `program.ordered_wardrobe` / `People` sets
/// in synthetic fixtures) plus any runtime-added `.bcf` sibling appearances
/// (`World::runtime_added_suits`). Shared identically by generated dressing
/// (`0x40e622`) and `Make New Character` (`0x40976a`, `0x40a436`).
pub(crate) fn suit_scan_order(program: &Program, world: &mut World) -> Vec<String> {
    if let Some(cached) = &world.suit_scan_cache
        && !cached.is_empty()
    {
        return Vec::clone(cached);
    }
    let people = &program.people;
    if people.suit_table.is_empty()
        && world.runtime_added_suits.is_empty()
        && let Some(Ok(ordered)) = &program.ordered_wardrobe
    {
        let scan: Vec<String> = ordered
            .suits()
            .iter()
            .map(|b| sims_formats::strings::decode(b, 1))
            .collect();
        if !scan.is_empty() {
            world.suit_scan_cache = Some(scan.clone().into());
        }
        return scan;
    }
    let mut table: SuitTable = if !people.suit_table.is_empty() {
        people.suit_table.clone()
    } else if let Some(Ok(ordered)) = &program.ordered_wardrobe {
        let mut t = SuitTable::default();
        for name in ordered.suits() {
            if !t.contains(name) {
                t.insert_name(name.clone());
            }
        }
        t
    } else {
        // Fallback for synthetic tests that populate `People` sets directly
        // without running `AvatarRegistry::load` or supplying `ordered_wardrobe`.
        let mut t = SuitTable::default();
        for name in people
            .eager_suits
            .iter()
            .chain(people.indexed_suits.keys())
            .chain(people.suits.iter())
            .chain(people.head_suits.iter())
        {
            let key = encode_cp1252(name);
            if !t.contains(&key) {
                t.insert_name(key);
            }
        }
        t
    };
    for name in &world.runtime_added_suits {
        let key = encode_cp1252(name);
        if !table.contains(&key) {
            table.insert_name(key);
        }
    }
    let scan = table.scan_names();
    if !scan.is_empty() {
        world.suit_scan_cache = Some(scan.clone().into());
    }
    scan
}

/// Returns the texture stem list (`0x40895a` / `0x6e48b0`), falling back to
/// `ordered_wardrobe.textures()` in synthetic fixtures where `people.textures`
/// is empty.
pub(crate) fn texture_list(program: &Program) -> Vec<String> {
    if !program.people.textures.is_empty() {
        return program.people.textures.clone();
    }
    if let Some(Ok(ordered)) = &program.ordered_wardrobe {
        return ordered
            .textures()
            .iter()
            .map(|b| sims_formats::strings::decode(b, 1))
            .collect();
    }
    Vec::new()
}

/// Extracts up to 3 raw Windows-1252 bytes starting at byte offset 6
/// (`0x40a727`, `0x40a840`, `0x40a880`, `0x40a8c0`, `0x40a900`, `0x40aa20`,
/// `0x40aa60`, `0x40ab55`), preserving case for bytewise `strcmp` (`0x634d50`).
pub(super) fn cp1252_body_type_raw(row: &str) -> Vec<u8> {
    let bytes = encode_cp1252(row);
    bytes
        .get(6..)
        .map(|rest| rest[..rest.len().min(3)].to_vec())
        .unwrap_or_default()
}

/// Extracts up to 3 bytes of body type starting at Windows-1252 byte offset 6
/// (`0x40b84a`, `0x40e59f` → `0x46f775`, `0x40afeb`), stopping at the end of
/// the string and lowercased in ASCII.
pub(super) fn cp1252_body_type(suit: &str) -> String {
    let raw = cp1252_body_type_raw(suit);
    sims_formats::strings::decode(&raw, 1).to_ascii_lowercase()
}

/// Expands a `$g`/`$b`/`$c` template (`0x40e477`) into a [`Pattern`].
fn expand_template_pattern(
    template: &str,
    gender_code: i32,
    body_type: &str,
    skin_3: &str,
) -> Pattern {
    let mut pattern = Pattern::default();
    let mut chars = template.chars().peekable();
    let mut lit = String::new();
    while let Some(ch) = chars.next() {
        if ch == '$' {
            if !lit.is_empty() {
                pattern.push_literal(&lit);
                lit.clear();
            }
            if let Some(next) = chars.next() {
                match next {
                    'g' | 'G' => {
                        let g = if gender_code == 1 { "f" } else { "m" };
                        pattern.push_choice(g, "u");
                    }
                    'b' | 'B' => {
                        pattern.push_literal(body_type);
                    }
                    'c' | 'C' => {
                        pattern.push_literal(skin_3);
                    }
                    _ => {}
                }
            }
            continue;
        }
        lit.push(ch);
    }
    if !lit.is_empty() {
        pattern.push_literal(&lit);
    }
    pattern
}

/// Matches a template against the cached `0x409255` appearance table
/// (`0x40e5ce` / `0x40e9b2`), returning the first entry with a non-zero match.
/// Calls `suit_scan_order` (`0x40e60e` → `0x40922f`) even when `template` is
/// empty so the shared `0x6e48a0` scan freezes identically to native code.
pub(super) fn match_registered_suit(
    program: &Program,
    world: &mut World,
    template: &str,
    gender_code: i32,
    body_type: &str,
    skin_3: &str,
) -> String {
    let pattern = expand_template_pattern(template, gender_code, body_type, skin_3);
    let scan = suit_scan_order(program, world);
    for name in &scan {
        let bytes = encode_cp1252(name);
        if pattern.match_len(&bytes) > 0 {
            return name.clone();
        }
    }
    String::new()
}

/// Matches a texture template against `People::textures` (`0x40e674` for body,
/// `0x40e891` for head), capping `base_tex` to the 63-byte `0x472ed2`/`0x472ee2`
/// field before slicing the optional `0x40b75a` suffix (`base_tex[17..]`) even
/// when `template` is empty (`0x40e6dc`–`0x40e6f1`, `0x40e8f9`–`0x40e90e`),
/// scoring via `0x472a25`, and capping the formatted descriptor to `max_len`
/// Windows-1252 bytes (`63` for body at `0x40e760`, `255` for head at `0x58c7c9`).
#[allow(clippy::too_many_arguments)]
pub(super) fn match_registered_texture(
    program: &Program,
    template: &str,
    gender_code: i32,
    body_type: &str,
    skin_3: &str,
    base_tex: &str,
    prefix: &str,
    max_len: usize,
) -> String {
    let mut pattern = expand_template_pattern(template, gender_code, body_type, skin_3);
    // 0x472ed2 / 0x472ee2 parse `base_tex` into a 63-byte field before
    // `0x40b75a` takes `strlen("BODY=") + 12 = 17` bytes off the front.
    let base_bytes = encode_cp1252(base_tex);
    let base_63 = &base_bytes[..base_bytes.len().min(63)];
    let suffix = if base_63.len() > 17 {
        sims_formats::strings::decode(&base_63[17..], 1)
    } else {
        String::new()
    };
    pattern.push_choice(&suffix, "");
    let textures = texture_list(program);
    let mut best = BestMatch::default();
    for tex in &textures {
        let bytes = encode_cp1252(tex);
        let matched = pattern.match_len(&bytes);
        best.consider(tex, bytes.len(), matched);
    }
    if best.name.is_empty() {
        String::new()
    } else {
        let out = format!("{prefix}{}", best.name);
        truncate_cp1252(&out, max_len).to_owned()
    }
}

/// Expands a hand template (`0x40e795`), replacing `$h` with `'O'`/`'P'`/`'C'`
/// for gesture 0/1/2 and `$g` with `'f'`/`'m'`, prefixing `"HAND="` on BOTH
/// the `$g`-absent (`0x40e7f3`) and `$g`-present (`0x40e856`) paths.
pub(super) fn expand_hand_template(template: &str, gesture: i16, gender_code: i32) -> String {
    let ch = match gesture {
        1 => 'P',
        2 => 'C',
        _ => 'O',
    };
    let pos_h = template.find("$h");
    let pos_g = template.find("$g");
    let Some(ph) = pos_h else {
        return template.to_owned();
    };
    let mut out = String::new();
    if pos_g.is_none() {
        out.push_str("HAND=");
    }
    out.push_str(&template[..ph]);
    out.push(ch);
    out.push_str(&template[ph + 2..]);
    if let Some(pg) = pos_g {
        let g = if gender_code == 1 { 'f' } else { 'm' };
        let split = pg.min(out.len());
        let mut s = String::from("HAND=");
        s.push_str(&out[..split]);
        s.push(g);
        if split + 2 <= out.len() {
            s.push_str(&out[split + 2..]);
        }
        out = s;
    }
    out
}

/// Formats `"{suit},BODY={tex}"` truncated to the 63-byte Windows-1252
/// `StackString<64>` capacity (`0x40be06`, `0x40c2ef`, `0x40c74a`, `0x40cb56`).
pub(super) fn format_generated_body_row(suit: &str, tex: &str) -> String {
    let out = format!("{suit},BODY={tex}");
    truncate_cp1252(&out, 63).to_owned()
}

/// Fuzzy-matches `(suit_pat, tex_pat)` against `scan` and `textures` via
/// `0x472a25` and formats `"{suit},BODY={tex}"` capped at 63 Windows-1252 bytes.
pub(super) fn match_body_pair(
    suit_pat: &Pattern,
    tex_pat: &Pattern,
    scan: &[String],
    textures: &[String],
) -> String {
    let mut best_suit = BestMatch::default();
    for name in scan {
        let bytes = encode_cp1252(name);
        best_suit.consider(name, bytes.len(), suit_pat.match_len(&bytes));
    }
    let mut best_tex = BestMatch::default();
    for tex in textures {
        let bytes = encode_cp1252(tex);
        best_tex.consider(tex, bytes.len(), tex_pat.match_len(&bytes));
    }
    format_generated_body_row(best_suit.name, best_tex.name)
}
