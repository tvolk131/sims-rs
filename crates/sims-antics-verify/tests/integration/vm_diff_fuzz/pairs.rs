//! Seeded generation of synthetic tree pairs: a random tree `A`, and `B` made from it by
//! rewrites that keep its behavior and, often, one that may not.

use crate::equiv_helpers::{expr, prim, tree};
use sims_antics::ir::BhavChunk;
use sims_formats::behavior::Instruction;

/// The tree ID both sides use: a private tree, which the checkers compare as the same tree.
pub const TREE: u16 = 4096;

pub const T: u8 = 0xFE;
pub const F: u8 = 0xFF;
pub const ERR: u8 = 0xFD;

// Expression scopes the generator uses.
pub const MY_ATTR: u8 = 0;
pub const STACK_ATTR: u8 = 1;
pub const MY_DATA: u8 = 3;
pub const STACK_DATA: u8 = 4;
pub const GLOBAL: u8 = 6;
pub const LIT: u8 = 7;
pub const TEMP: u8 = 8;
pub const PARAM: u8 = 9;
pub const STACK_OBJ: u8 = 10;
pub const TEMP_AT_TEMP: u8 = 11;
pub const STACK_TEMP: u8 = 13;
pub const STACK_ATTR_AT_PARAM: u8 = 22;
pub const LOCAL: u8 = 25;

/// Boundary words of 16-bit arithmetic, flag numbers and object IDs.
pub const BOUNDARY: [i16; 17] = [
    i16::MIN,
    i16::MIN + 1,
    -2,
    -1,
    0,
    1,
    2,
    3,
    7,
    8,
    15,
    16,
    17,
    255,
    256,
    i16::MAX - 1,
    i16::MAX,
];

/// A splitmix64 stream: deterministic for a seed on every platform.
#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x5EED_F022_D1FF_0000)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `0..n` (`n > 0`).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// True `num` times in `den`.
    pub fn chance(&mut self, num: u64, den: u64) -> bool {
        self.next() % den < num
    }

    pub fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }

    /// A word: a boundary value, a small number or any word.
    pub fn word(&mut self) -> i16 {
        match self.below(8) {
            0..=3 => self.pick(&BOUNDARY),
            4..=6 => self.below(9) as i16 - 4,
            _ => self.next() as i16,
        }
    }
}

/// The shape of a generated tree.
#[derive(Clone, Copy)]
struct Shape {
    args: u8,
    locals: u16,
}

impl Shape {
    /// A readable operand, `(scope, index)`, mostly in range.
    fn read(self, rng: &mut Rng) -> (u8, i16) {
        match rng.below(20) {
            0..=4 => (LIT, rng.word()),
            5..=8 => (TEMP, rng.below(8) as i16),
            9..=10 => self.frame(rng, PARAM),
            11..=12 => self.frame(rng, LOCAL),
            13 => (MY_ATTR, rng.below(8) as i16),
            14 => (STACK_ATTR, rng.below(8) as i16),
            15 => (GLOBAL, rng.pick(&[0, 1, 2, 5, 31, 33, 34])),
            16 => (
                rng.pick(&[MY_DATA, STACK_DATA]),
                rng.pick(&[0, 1, 4, 25, 71]),
            ),
            17 => (STACK_OBJ, 0),
            18 => (rng.pick(&[STACK_TEMP, TEMP_AT_TEMP]), rng.below(8) as i16),
            _ => (
                STACK_ATTR_AT_PARAM,
                rng.below(usize::from(self.args) + 1) as i16,
            ),
        }
    }

    /// A writable operand, mostly in range.
    fn write(self, rng: &mut Rng) -> (u8, i16) {
        match rng.below(20) {
            0..=6 => (TEMP, rng.below(8) as i16),
            7..=9 => self.frame(rng, LOCAL),
            10..=11 => self.frame(rng, PARAM),
            12..=13 => (MY_ATTR, rng.below(8) as i16),
            14 => (STACK_ATTR, rng.below(8) as i16),
            15 => (STACK_TEMP, rng.below(8) as i16),
            16 => (TEMP_AT_TEMP, rng.below(8) as i16),
            17 => (STACK_OBJ, 0),
            18 => (MY_DATA, rng.pick(&[0, 1, 4, 71])),
            _ => (LIT, rng.word()),
        }
    }

    /// A parameter or local index: in range, or one past the end now and then.
    fn frame(self, rng: &mut Rng, scope: u8) -> (u8, i16) {
        let count = if scope == PARAM {
            usize::from(self.args)
        } else {
            usize::from(self.locals)
        };
        if count == 0 || rng.chance(1, 12) {
            (scope, count as i16)
        } else {
            (scope, rng.below(count) as i16)
        }
    }
}

const COMPARE: [u8; 7] = [0, 1, 2, 8, 14, 15, 16];
const ASSIGN: [u8; 14] = [3, 4, 5, 5, 5, 6, 7, 9, 10, 12, 13, 18, 19, 20];

/// A branch target from node `i` of an `n`-node tree: mostly forward, so most trees end.
fn target(rng: &mut Rng, i: usize, n: usize) -> u8 {
    match rng.below(12) {
        0..=5 if i + 1 < n => (i + 1) as u8,
        6..=7 if i + 1 < n => (i + 1 + rng.below(n - i - 1)) as u8,
        8 => T,
        9 => F,
        10 if rng.chance(1, 4) => ERR,
        _ if i + 1 < n => (i + 1) as u8,
        _ => rng.pick(&[T, F]),
    }
}

fn random_node(rng: &mut Rng, shape: Shape, i: usize, n: usize) -> Instruction {
    let (t, f) = (target(rng, i, n), target(rng, i, n));
    match rng.below(20) {
        0..=7 => {
            let op = rng.pick(&COMPARE);
            expr(shape.read(rng), op, shape.read(rng), t, f)
        }
        8..=16 => {
            let op = rng.pick(&ASSIGN);
            let rhs = if matches!(op, 9 | 10) && rng.chance(3, 4) {
                (LIT, rng.below(18) as i16)
            } else {
                shape.read(rng)
            };
            expr(shape.write(rng), op, rhs, t, f)
        }
        17 => {
            // Increment or decrement and compare.
            let op = rng.pick(&[11, 17]);
            expr(shape.write(rng), op, shape.read(rng), t, f)
        }
        18 if shape.args > 0 => {
            // Sleep for `param[i]` ticks: yields in a thread, a fault in a synchronous run.
            let p = rng.below(usize::from(shape.args)) as i16;
            prim(0, words([p, 0, 0, 0]), t, f)
        }
        _ => {
            // Random Number: `dst = random(range)`.
            let (ds, di) = shape.write(rng);
            let (rs, ri) = if rng.chance(2, 3) {
                (LIT, rng.pick(&[1, 2, 3, 100, -1, 0]))
            } else {
                shape.read(rng)
            };
            prim(8, words([di, i16::from(ds), ri, i16::from(rs)]), t, f)
        }
    }
}

/// Four little-endian words as operand bytes.
pub fn words(w: [i16; 4]) -> [u8; 8] {
    let mut out = [0u8; 8];
    for (k, v) in w.iter().enumerate() {
        out[2 * k..2 * k + 2].copy_from_slice(&v.to_le_bytes());
    }
    out
}

/// A counted loop: `counter = c; loop { body; counter -= 1; if counter > 0 continue }`.
fn counted_loop(rng: &mut Rng, shape: Shape, start: usize) -> Vec<Instruction> {
    let counter = if shape.locals > 0 && rng.chance(1, 2) {
        (LOCAL, rng.below(usize::from(shape.locals)) as i16)
    } else {
        (TEMP, rng.below(8) as i16)
    };
    let s = start as u8;
    let mut body = shape.write(rng);
    if body == counter {
        body = (TEMP, (counter.1 + 1) % 8);
    }
    vec![
        expr(counter, 5, (LIT, 1 + rng.below(3) as i16), s + 1, s + 1),
        expr(
            body,
            rng.pick(&[3, 4, 6, 19]),
            shape.read(rng),
            s + 2,
            s + 2,
        ),
        expr(counter, 4, (LIT, 1), s + 3, s + 3),
        expr(counter, 0, (LIT, 0), s + 1, s + 4),
    ]
}

/// A random tree. Its last nodes may jump one past the end (a missing node) now and then.
pub fn random_tree(rng: &mut Rng) -> BhavChunk {
    let shape = Shape {
        args: rng.pick(&[0, 1, 1, 2, 3]),
        locals: rng.pick(&[0, 1, 2, 2, 3]),
    };
    let n = 2 + rng.below(7);
    let mut nodes: Vec<Instruction> = (0..n).map(|i| random_node(rng, shape, i, n)).collect();
    if rng.chance(1, 5) {
        // Splice a loop in after node 0: node 0 runs into it, and it runs on to node 1.
        let at = nodes.len();
        let mut l = counted_loop(rng, shape, at);
        let last = l.len() - 1;
        l[last].on_false = if n > 1 { 1 } else { T };
        nodes[0].on_true = at as u8;
        nodes.extend(l);
    }
    tree(TREE, shape.args, shape.locals, nodes)
}

// ---------------------------------------------------------------------------------
// Rewrites
// ---------------------------------------------------------------------------------

/// Redirects one edge into `to` (any node's true or false branch, or the entry when
/// `to` is node 0, which cannot move) through a new node `ins`, which then goes to `to`.
fn insert_before(rng: &mut Rng, bhav: &mut BhavChunk, mut ins: Instruction) -> bool {
    let n = bhav.instructions.len();
    if n >= 200 {
        return false;
    }
    let edges: Vec<(usize, bool)> = (0..n)
        .flat_map(|i| [(i, true), (i, false)])
        .filter(|&(i, side)| {
            let ins = &bhav.instructions[i];
            let t = if side { ins.on_true } else { ins.on_false };
            t != ERR
        })
        .collect();
    if edges.is_empty() {
        return false;
    }
    let (i, side) = rng.pick(&edges);
    let node = &mut bhav.instructions[i];
    let to = if side { node.on_true } else { node.on_false };
    // A node whose two branches agree is a jump either way: move both.
    let both = node.on_true == node.on_false;
    if side || both {
        node.on_true = n as u8;
    }
    if !side || both {
        node.on_false = n as u8;
    }
    if ins.on_true == 0xAA {
        ins.on_true = to;
    }
    if ins.on_false == 0xAA {
        ins.on_false = to;
    }
    bhav.instructions.push(ins);
    true
}

/// Rewrites that keep what the tree does (as the checkers' relations see it, give or
/// take frame residue, which a strict check observes).
fn keep_rewrite(rng: &mut Rng, bhav: &mut BhavChunk) -> &'static str {
    let n = bhav.instructions.len();
    let shape = Shape {
        args: bhav.args,
        locals: bhav.locals,
    };
    let i = rng.below(n);
    match rng.below(10) {
        0 => {
            // Renumber every node but the entry.
            let mut order: Vec<usize> = (1..n).collect();
            for k in (1..order.len()).rev() {
                order.swap(k, rng.below(k + 1));
            }
            let mut new_index = vec![0u8; n];
            for (pos, &old) in order.iter().enumerate() {
                new_index[old] = (pos + 1) as u8;
            }
            let map = |t: u8| {
                if usize::from(t) < n {
                    new_index[usize::from(t)]
                } else {
                    t
                }
            };
            let mut nodes = vec![bhav.instructions[0].clone()];
            nodes.extend(order.iter().map(|&old| bhav.instructions[old].clone()));
            for ins in &mut nodes {
                ins.on_true = map(ins.on_true);
                ins.on_false = map(ins.on_false);
            }
            bhav.instructions = nodes;
            "renumber"
        }
        1 => {
            let k = rng.below(8) as i16;
            insert_before(rng, bhav, expr((TEMP, k), 5, (TEMP, k), 0xAA, 0xAA));
            "self-assign temp"
        }
        2 => {
            let (x, op) = (shape.read(rng), rng.pick(&[0, 1]));
            insert_before(rng, bhav, expr(x, op, x, 0xAA, 0xAA));
            "dummy compare"
        }
        3 => {
            let ins = &mut bhav.instructions[i];
            if ins.opcode == 2 {
                let complement = match ins.operands[5] {
                    0 => Some(15),
                    15 => Some(0),
                    1 => Some(14),
                    14 => Some(1),
                    2 => Some(16),
                    16 => Some(2),
                    _ => None,
                };
                if let Some(c) = complement {
                    ins.operands[5] = c;
                    std::mem::swap(&mut ins.on_true, &mut ins.on_false);
                }
            }
            "negate compare"
        }
        4 => {
            let ins = &mut bhav.instructions[i];
            if ins.opcode == 2 {
                let swapped = match ins.operands[5] {
                    0 => Some(1),
                    1 => Some(0),
                    14 => Some(15),
                    15 => Some(14),
                    2 => Some(2),
                    16 => Some(16),
                    _ => None,
                };
                if let Some(s) = swapped {
                    let ops = ins.operands;
                    ins.operands[0..2].copy_from_slice(&ops[2..4]);
                    ins.operands[2..4].copy_from_slice(&ops[0..2]);
                    ins.operands[6] = ops[7];
                    ins.operands[7] = ops[6];
                    ins.operands[5] = s;
                }
            }
            "swap compare operands"
        }
        5 => {
            let ins = &mut bhav.instructions[i];
            if ins.opcode == 2 && ins.operands[7] == LIT && matches!(ins.operands[5], 3 | 4) {
                let c = i16::from_le_bytes([ins.operands[2], ins.operands[3]]);
                ins.operands[5] = 7 - ins.operands[5];
                ins.operands[2..4].copy_from_slice(&c.wrapping_neg().to_le_bytes());
            }
            "x -= c as x += -c"
        }
        6 => {
            // Duplicate a node behind one edge into it.
            let copy = bhav.instructions[i].clone();
            let edges: Vec<usize> = (0..n)
                .filter(|&k| {
                    let ins = &bhav.instructions[k];
                    usize::from(ins.on_true) == i || usize::from(ins.on_false) == i
                })
                .collect();
            if !edges.is_empty() && n < 200 {
                let k = rng.pick(&edges);
                let ins = &mut bhav.instructions[k];
                if usize::from(ins.on_true) == i {
                    ins.on_true = n as u8;
                } else {
                    ins.on_false = n as u8;
                }
                bhav.instructions.push(copy);
            }
            "duplicate node"
        }
        7 => {
            let (k, op) = (rng.below(8) as i16, rng.pick(&[3, 18]));
            insert_before(rng, bhav, expr((TEMP, k), op, (LIT, 0), 0xAA, 0xAA));
            "temp += 0"
        }
        8 => {
            // A write to a fresh local nothing reads.
            bhav.locals += 1;
            let l = bhav.locals as i16 - 1;
            let w = rng.word();
            insert_before(rng, bhav, expr((LOCAL, l), 5, (LIT, w), 0xAA, 0xAA));
            "dead local write"
        }
        _ => {
            // A jump node.
            insert_before(rng, bhav, expr((LIT, 0), 2, (LIT, 0), 0xAA, 0xAA));
            "0 == 0 jump"
        }
    }
}

/// Small changes that usually change what the tree does.
fn perturb(rng: &mut Rng, bhav: &mut BhavChunk) -> &'static str {
    let n = bhav.instructions.len();
    let shape = Shape {
        args: bhav.args,
        locals: bhav.locals,
    };
    let i = rng.below(n);
    let ins = &mut bhav.instructions[i];
    match rng.below(8) {
        0 => {
            let w = 2 * rng.below(2);
            let old = i16::from_le_bytes([ins.operands[w], ins.operands[w + 1]]);
            let new = if rng.chance(1, 2) {
                old.wrapping_add(rng.pick(&[1, -1]))
            } else {
                rng.word()
            };
            ins.operands[w..w + 2].copy_from_slice(&new.to_le_bytes());
            "change a word"
        }
        1 if ins.opcode == 2 => {
            let op = ins.operands[5];
            ins.operands[5] = if COMPARE.contains(&op) {
                rng.pick(&COMPARE)
            } else {
                rng.pick(&ASSIGN)
            };
            "change operator"
        }
        2 if ins.opcode == 2 => {
            let (s, x) = if rng.chance(1, 2) {
                shape.read(rng)
            } else {
                shape.write(rng)
            };
            let side = rng.below(2);
            ins.operands[6 + side] = s;
            ins.operands[2 * side..2 * side + 2].copy_from_slice(&x.to_le_bytes());
            "change operand"
        }
        3 => {
            std::mem::swap(&mut ins.on_true, &mut ins.on_false);
            "swap branches"
        }
        4 => {
            let t = target(rng, i, n);
            if rng.chance(1, 2) {
                ins.on_true = t;
            } else {
                ins.on_false = t;
            }
            "retarget"
        }
        5 if n > 1 => {
            let j = rng.below(n);
            let (a, b) = (bhav.instructions[i].clone(), bhav.instructions[j].clone());
            bhav.instructions[i].operands = b.operands;
            bhav.instructions[i].opcode = b.opcode;
            bhav.instructions[j].operands = a.operands;
            bhav.instructions[j].opcode = a.opcode;
            "swap node bodies"
        }
        6 if ins.opcode == 2 => {
            // Swap the scopes of the two operands (indices stay).
            let ops = bhav.instructions[i].operands;
            bhav.instructions[i].operands[6] = ops[7];
            bhav.instructions[i].operands[7] = ops[6];
            "swap scopes"
        }
        _ => {
            let k = rng.below(8) as i16;
            let x = shape.read(rng);
            insert_before(rng, bhav, expr((TEMP, k), 5, x, 0xAA, 0xAA));
            "insert temp write"
        }
    }
}

/// A pair `(A, B)` and the rewrites that made `B`.
pub fn pair(seed: u64) -> (BhavChunk, BhavChunk, Vec<&'static str>) {
    let mut rng = Rng::new(seed);
    let a = random_tree(&mut rng);
    let mut b = a.clone();
    let mut how = Vec::new();
    for _ in 0..1 + rng.below(3) {
        how.push(keep_rewrite(&mut rng, &mut b));
    }
    if rng.chance(3, 5) {
        how.push(perturb(&mut rng, &mut b));
    }
    (a, b, how)
}
