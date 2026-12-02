//! Screenshots and frames: reading them, hashing them, and the share of each class of pixel that
//! matches.

use super::*;

pub(super) fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A binary PPM (P6, 8 bits a channel) of 800 by 600.
pub(super) fn read_ppm(bytes: &[u8]) -> Result<Vec<[u8; 3]>, String> {
    let mut fields = Vec::new();
    let mut at = 0;
    while fields.len() < 4 {
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if bytes.get(at) == Some(&b'#') {
            while at < bytes.len() && bytes[at] != b'\n' {
                at += 1;
            }
            continue;
        }
        if at >= bytes.len() {
            return Err("the header ends early".into());
        }
        let start = at;
        while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        fields.push(String::from_utf8_lossy(&bytes[start..at]).into_owned());
    }
    let size = format!("{WIDTH} {HEIGHT}");
    if fields[0] != "P6" || format!("{} {}", fields[1], fields[2]) != size || fields[3] != "255" {
        return Err(format!("not an 8-bit P6 of {size}: {fields:?}"));
    }
    let pixels = bytes.get(at + 1..).unwrap_or_default();
    if pixels.len() != WIDTH * HEIGHT * 3 {
        return Err(format!("{} bytes of pixels", pixels.len()));
    }
    Ok(pixels.chunks(3).map(|c| [c[0], c[1], c[2]]).collect())
}

/// The colour in 16-bit colour: 5 bits of red, 6 of green, 5 of blue.
fn key([r, g, b]: [u8; 3]) -> [u8; 3] {
    [r >> 3, g >> 2, b >> 3]
}

/// Matched and counted pixels for each class.
type Shares = BTreeMap<&'static str, (u64, u64)>;

/// The share matched, in hundredths of a percent, rounded down: a share
/// meets a floor exactly when this is at least the floor. `counted` is
/// not zero.
pub(super) fn share_of((matched, counted): (u64, u64)) -> u32 {
    u32::try_from(matched * 10_000 / counted).expect("at most 10000")
}

pub(super) fn shown(hundredths: u32) -> String {
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}

pub(super) fn compare(
    game: &Game,
    canvas: &Canvas,
    original: &[[u8; 3]],
    leave_out: &[[i64; 4]],
    mut diff: Option<&mut Canvas>,
) -> Shares {
    let world = game.lot().world();
    let ours = canvas.rgb565();
    let mut shares: Shares = CLASSES.iter().map(|&c| (c, (0, 0))).collect();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (xi, yi) = (x as i64, y as i64);
            if leave_out
                .iter()
                .any(|r| (r[0]..r[2]).contains(&xi) && (r[1]..r[3]).contains(&yi))
            {
                continue;
            }
            let point = [x as i32, y as i32];
            let class = if game.over_panel(point) {
                "panel"
            } else {
                match canvas.id_at(point[0], point[1]) {
                    None => "surface",
                    Some(id) => match world.objects.get(&id) {
                        Some(o) if o.person.is_some() => "people",
                        _ => "objects",
                    },
                }
            };
            let i = y * WIDTH + x;
            let same = key(ours[i]) == key(original[i]);
            for c in ["frame", class] {
                let entry = shares.get_mut(c).expect("a class");
                entry.0 += u64::from(same);
                entry.1 += 1;
            }
            if let Some(d) = diff.as_deref_mut() {
                let [r, g, b] = ours[i];
                let grey = ((u32::from(r) + u32::from(g) + u32::from(b)) / 6) as u8;
                d.color[i] = sims_render::pack_rgb(if same {
                    [grey, grey, grey]
                } else {
                    [255, 0, 255]
                });
            }
        }
    }
    shares
}
