//! Patching a cached lot pass to a frame that differs from it only in how
//! the interface marks objects (which are pointed or moving for now,
//! [`Highlights`], and which the lot pass leaves to a later one), in the
//! objects the clock moved (before a scroll), or in its cutaway mask
//! (after one).
//!
//! The lot pass's pixels are its draw commands rasterized in order, each
//! pixel by itself: a command's pixels depend only on the command and on
//! what the commands before it left at the same pixel. Two frames whose
//! commands differ only by a few edits therefore draw the same pixel
//! wherever none of the edited commands reaches. [`paint_lot_patched`]
//! generates the new frame's commands, finds one longest common
//! subsequence of the old and new commands, and repaints, from the
//! background up through every command, only the rectangles that the
//! commands outside it reach.
//!
//! The commands of level 1's environment (before its objects) are not
//! compared when only the marks or the objects changed:
//! [`LotCache`](crate::LotCache) keys its level-1 environment without the
//! marks, and checks that what it draws of the objects (floor shadows and
//! wall openings) is the same, so they are the same in both frames. When
//! the cutaway mask changed too, which cuts level 1's walls, the whole
//! frames' commands are compared ([`Before::All`]).

use super::*;
use crate::canvas::Rect;
use scroll::tidy;

/// The draw commands of a lot pass from its level-1 objects on, kept with
/// a cached surface so that [`paint_lot_patched`] can patch it.
pub(crate) struct LotTail(Vec<DrawCmd>);

impl LotTail {
    /// The commands `painter` generated after level 1's environment.
    fn take(painter: &mut Painter<'_>) -> Self {
        let from = painter.tail_from.min(painter.commands.len());
        Self(painter.commands.split_off(from))
    }

    /// All the commands of a pass that started at level 1's objects.
    pub(super) fn all(painter: &mut Painter<'_>) -> Self {
        Self(std::mem::take(&mut painter.commands))
    }
}

impl Painter<'_> {
    /// The commands generated after level 1's environment, as a [`LotTail`].
    pub(super) fn take_tail(&mut self) -> LotTail {
        LotTail::take(self)
    }
}

/// Every draw command of a lot pass, and where level 1's objects start
/// among them.
pub(crate) struct LotCommands {
    all: Vec<DrawCmd>,
    tail_from: usize,
}

impl LotCommands {
    /// All the commands `painter` generated.
    pub(super) fn take(painter: &mut Painter<'_>) -> Self {
        let all = std::mem::take(&mut painter.commands);
        let tail_from = painter.tail_from.min(all.len());
        Self { all, tail_from }
    }

    /// The commands from level 1's objects on.
    pub(crate) fn into_tail(mut self) -> LotTail {
        LotTail(self.all.split_off(self.tail_from))
    }
}

/// What [`paint_lot_patched`] compares the new frame's commands with: the
/// cached surface's [`LotTail`] when its level-1 environment is the new
/// frame's, or all of its commands when it may not be.
pub(crate) enum Before<'a> {
    Tail(&'a LotTail),
    All(&'a LotCommands),
}

/// How many insertions and deletions the comparison of two tails looks
/// for before it takes every command between their common head and tail
/// as changed.
const MOST_EDITS: usize = 2048;

/// Repaints `canvas`, which holds the lot pass of the same frame but for
/// its marks and objects (and, with [`Before::All`], its cutaway mask),
/// with `previous` its commands, as the lot pass of `world` with `held`,
/// `cut_mask` and `highlights`, bit for bit as [`paint_lot_with_env_hook`]
/// paints it. With [`Before::Tail`], level 1's environment must be the
/// same in both.
/// Returns its [`Stats`], [`ViewDependence`] and [`LotTail`], and the
/// rectangles it repainted. `canvas` must be exactly `width * height`
/// pixels.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_lot_patched(
    world: &World,
    lot: &Lot,
    assets: &mut Assets,
    camera: &Camera,
    viewport: (u32, u32),
    preview: Option<(u16, u16)>,
    options: RenderOptions,
    canvas: &mut Canvas,
    previous: Before<'_>,
    grass: &Grass,
    held: BTreeSet<u16>,
    cut_mask: Option<&Mask>,
    level1_openings: Option<&BTreeMap<Edge, (usize, u16)>>,
    highlights: &Highlights,
) -> (Stats, ViewDependence, LotTail, Vec<Rect>) {
    let time_of_day = world.globals.get(4).copied().unwrap_or(lot.time_of_day);
    let house = world.globals.get(10).copied().unwrap_or(0);
    canvas.reset_drawn();
    let mut painter = Painter::new(
        world,
        lot,
        assets,
        camera,
        viewport,
        preview,
        options,
        canvas,
        Pass::Lot,
        Some(grass),
        held,
        None,
    );
    painter.highlights = highlights;
    painter.view = Some(ViewDependence::new());
    painter.lot_levels(cut_mask, level1_openings, |_| {});
    let view = painter.view.take().expect("the view is recorded above");
    let from = painter.tail_from.min(painter.commands.len());
    let rects = {
        let (old, new) = match previous {
            Before::Tail(tail) => (&tail.0[..], &painter.commands[from..]),
            Before::All(all) => (&all.all[..], &painter.commands[..]),
        };
        let (gone, came) = outside_common(old, new, MOST_EDITS);
        let assets: &Assets = painter.assets;
        let edited = |cmds: &'_ [DrawCmd], flags: Vec<bool>| {
            cmds.iter()
                .zip(flags)
                .filter(|&(_, edited)| edited)
                .filter_map(|(cmd, _)| footprint(cmd, assets))
                .collect::<Vec<_>>()
        };
        let mut rects = edited(old, gone);
        rects.extend(edited(new, came));
        tidy(rects, painter.canvas.width, painter.canvas.height)
    };
    painter.flush_into(rects.clone(), background(time_of_day, house));
    let tail = painter.take_tail();
    (painter.stats, view, tail, rects)
}

/// The rectangle holding every pixel `cmd` can draw, or None when it draws
/// none (its sprite is missing). Its rows are `y0..y1`, which bands rely
/// on; a sprite's columns are those of its image, the others' the whole
/// canvas's.
fn footprint(cmd: &DrawCmd, assets: &Assets) -> Option<Rect> {
    let rows = |y0: usize, y1: usize| {
        let y0 = i32::try_from(y0).unwrap_or(i32::MAX);
        let y1 = i32::try_from(y1).unwrap_or(i32::MAX);
        (y0, y1)
    };
    let (y0, y1) = rows(cmd.y0, cmd.y1);
    let sprite_columns = |sprite: SpriteRef, at: [i32; 2], columns: Option<[i32; 2]>| {
        let (image, _) = sprite.resolve(assets)?;
        let width = i32::try_from(image.width).unwrap_or(i32::MAX);
        let mut x0 = at[0];
        let mut x1 = at[0].saturating_add(width);
        if let Some([from, to]) = columns {
            x0 = x0.max(from);
            x1 = x1.min(to);
        }
        Some((x0, x1))
    };
    let (x0, x1) = match cmd.kind {
        DrawCmdKind::DepthSprite {
            sprite,
            at,
            columns,
            ..
        } => sprite_columns(sprite, at, columns)?,
        DrawCmdKind::LegacyColorSprite { sprite, at, .. } => sprite_columns(sprite, at, None)?,
        _ => (i32::MIN, i32::MAX),
    };
    Some([x0, y0, x1, y1])
}

/// For two sequences, which items lie outside one common subsequence of
/// them: `(outside_a, outside_b)`, a flag per item. Every pair the
/// subsequence matches is equal and in the same order in both. The search
/// (Myers' O((N + M) D)) gives up past `most_edits` insertions and
/// deletions; then every item between the common head and tail is outside.
pub(super) fn outside_common<T: PartialEq>(
    a: &[T],
    b: &[T],
    most_edits: usize,
) -> (Vec<bool>, Vec<bool>) {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (a_end, b_end) = (a.len() - tail, b.len() - tail);
    let mut out_a = vec![false; a.len()];
    let mut out_b = vec![false; b.len()];
    match middle_edits(&a[head..a_end], &b[head..b_end], most_edits) {
        Some((edited_a, edited_b)) => {
            out_a[head..a_end].copy_from_slice(&edited_a);
            out_b[head..b_end].copy_from_slice(&edited_b);
        }
        None => {
            out_a[head..a_end].fill(true);
            out_b[head..b_end].fill(true);
        }
    }
    (out_a, out_b)
}

/// Myers' shortest edit script between `a` and `b`, as a flag per item
/// for those deleted from `a` and those inserted from `b`; None past
/// `most_edits` edits.
fn middle_edits<T: PartialEq>(
    a: &[T],
    b: &[T],
    most_edits: usize,
) -> Option<(Vec<bool>, Vec<bool>)> {
    let n = isize::try_from(a.len()).ok()?;
    let m = isize::try_from(b.len()).ok()?;
    let most = isize::try_from(most_edits.min(a.len() + b.len())).ok()?;
    // `v[k + offset]`: the furthest x reached on diagonal k = x - y.
    let offset = most + 1;
    let at = |k: isize| (k + offset) as usize;
    let mut v = vec![0isize; at(most + 2)];
    // Each round's `v` over the diagonals -d..=d as it starts, for the
    // walk back.
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut edits = None;
    'rounds: for d in 0..=most {
        trace.push(v[at(-d)..=at(d)].to_vec());
        for k in (-d..=d).step_by(2) {
            let mut x = if k == -d || (k != d && v[at(k - 1)] < v[at(k + 1)]) {
                v[at(k + 1)]
            } else {
                v[at(k - 1)] + 1
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[at(k)] = x;
            if x >= n && y >= m {
                edits = Some(d);
                break 'rounds;
            }
        }
    }
    let edits = edits?;
    let mut edited_a = vec![true; a.len()];
    let mut edited_b = vec![true; b.len()];
    let (mut x, mut y) = (n, m);
    for d in (0..=edits).rev() {
        // `before[k + d]` is `v[k]` as the round `d` started.
        let before = &trace[d as usize];
        let get = |k: isize| before[(k + d) as usize];
        let k = x - y;
        let (snake_x, snake_y, prev) = if d == 0 {
            (0, 0, (0, 0))
        } else if k == -d || (k != d && get(k - 1) < get(k + 1)) {
            // Came down from diagonal k + 1: an insertion from `b`.
            let px = get(k + 1);
            (px, px - (k + 1) + 1, (px, px - (k + 1)))
        } else {
            // Came right from diagonal k - 1: a deletion from `a`.
            let px = get(k - 1);
            (px + 1, px - (k - 1), (px, px - (k - 1)))
        };
        // The snake into (x, y) is matched pairs.
        while x > snake_x && y > snake_y {
            x -= 1;
            y -= 1;
            edited_a[x as usize] = false;
            edited_b[y as usize] = false;
        }
        (x, y) = prev;
    }
    Some((edited_a, edited_b))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The longest common subsequence's length, by dynamic programming.
    fn lcs(a: &[u8], b: &[u8]) -> usize {
        let mut row = vec![0usize; b.len() + 1];
        for x in a {
            let mut diagonal = 0;
            for (j, y) in b.iter().enumerate() {
                let above = row[j + 1];
                row[j + 1] = if x == y {
                    diagonal + 1
                } else {
                    above.max(row[j])
                };
                diagonal = above;
            }
        }
        row[b.len()]
    }

    fn kept(items: &[u8], outside: &[bool]) -> Vec<u8> {
        items
            .iter()
            .zip(outside)
            .filter(|&(_, &out)| !out)
            .map(|(&item, _)| item)
            .collect()
    }

    #[test]
    fn the_diff_keeps_a_longest_common_subsequence_or_gives_up_on_the_middle() {
        // A small xorshift, so the cases are the same every run.
        let mut state = 0x2545_f491_u32;
        let mut next = move |below: u32| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state % below
        };
        for case in 0..4000 {
            let len_a = next(24) as usize;
            let alphabet = 1 + next(5);
            let a: Vec<u8> = (0..len_a).map(|_| next(alphabet) as u8).collect();
            // Mostly small edits of `a`, sometimes unrelated sequences.
            let b: Vec<u8> = if case % 4 == 0 {
                (0..next(24)).map(|_| next(alphabet) as u8).collect()
            } else {
                let mut b = a.clone();
                for _ in 0..next(4) {
                    match next(3) {
                        0 if !b.is_empty() => {
                            b.remove(next(b.len() as u32) as usize);
                        }
                        1 => b.insert(next(b.len() as u32 + 1) as usize, next(alphabet) as u8),
                        _ if !b.is_empty() => {
                            let i = next(b.len() as u32) as usize;
                            b[i] = next(alphabet) as u8;
                        }
                        _ => {}
                    }
                }
                b
            };
            let (out_a, out_b) = outside_common(&a, &b, usize::MAX);
            let (kept_a, kept_b) = (kept(&a, &out_a), kept(&b, &out_b));
            assert_eq!(kept_a, kept_b, "{a:?} {b:?}");
            assert_eq!(kept_a.len(), lcs(&a, &b), "{a:?} {b:?}");
            // Capped, it still keeps a common subsequence.
            let (out_a, out_b) = outside_common(&a, &b, 1);
            assert_eq!(kept(&a, &out_a), kept(&b, &out_b), "{a:?} {b:?}");
        }
    }
}
