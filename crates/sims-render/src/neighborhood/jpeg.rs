//! Decoding the map's baseline JPEG artwork into a 5-6-5 surface.

use super::*;

const JPEG_ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone, Default)]
struct JpegHuffTable {
    values: Vec<u8>,
    max_code: [i32; 17],
    val_offset: [i32; 17],
}

impl JpegHuffTable {
    fn build(counts: &[u8; 16], symbols: &[u8]) -> Option<Self> {
        let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
        if total != symbols.len() || total > 256 {
            return None;
        }
        let mut code: u32 = 0;
        let mut max_code = [-1i32; 17];
        let mut val_offset = [0i32; 17];
        let mut k = 0i32;
        for (len_idx, &count) in counts.iter().enumerate() {
            let bits = len_idx + 1;
            if count > 0 {
                val_offset[bits] = k - code as i32;
                code += u32::from(count);
                k += i32::from(count);
                max_code[bits] = (code - 1) as i32;
            }
            code <<= 1;
        }
        Some(Self {
            values: symbols.to_vec(),
            max_code,
            val_offset,
        })
    }
}

struct JpegBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_count: u8,
    pending_marker: Option<u8>,
}

impl<'a> JpegBitReader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            bit_buf: 0,
            bit_count: 0,
            pending_marker: None,
        }
    }

    fn next_byte(&mut self) -> Option<u8> {
        if self.pending_marker.is_some() {
            return Some(0);
        }
        let &b = self.data.get(self.pos)?;
        self.pos += 1;
        if b == 0xff {
            while self.data.get(self.pos) == Some(&0xff) {
                self.pos += 1;
            }
            let &next = self.data.get(self.pos)?;
            self.pos += 1;
            if next == 0x00 {
                return Some(0xff);
            }
            self.pending_marker = Some(next);
            return Some(0);
        }
        Some(b)
    }

    fn read_bit(&mut self) -> Option<u32> {
        if self.bit_count == 0 {
            let b = self.next_byte()?;
            self.bit_buf = u32::from(b);
            self.bit_count = 8;
        }
        self.bit_count -= 1;
        Some((self.bit_buf >> self.bit_count) & 1)
    }

    fn read_bits(&mut self, n: u8) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.read_bit()?;
        }
        Some(v)
    }

    fn decode_huff(&mut self, table: &JpegHuffTable) -> Option<u8> {
        let mut code = 0i32;
        for bits in 1..=16usize {
            code = (code << 1) | (self.read_bit()? as i32);
            if code <= table.max_code[bits] {
                let idx = (code + table.val_offset[bits]) as usize;
                return table.values.get(idx).copied();
            }
        }
        None
    }

    fn receive_extend(&mut self, n: u8) -> Option<i32> {
        if n == 0 {
            return Some(0);
        }
        if n > 15 {
            return None;
        }
        let v = self.read_bits(n)? as i32;
        let vt = 1i32 << (n - 1);
        Some(if v < vt { v + (-1 << n) + 1 } else { v })
    }

    fn consume_restart(&mut self) {
        self.bit_buf = 0;
        self.bit_count = 0;
        if let Some(m) = self.pending_marker {
            if (0xd0..=0xd7).contains(&m) {
                self.pending_marker = None;
            }
            return;
        }
        while self.pos + 1 < self.data.len() && self.data[self.pos] == 0xff {
            let m = self.data[self.pos + 1];
            if m == 0xff {
                self.pos += 1;
            } else if (0xd0..=0xd7).contains(&m) {
                self.pos += 2;
                break;
            } else {
                break;
            }
        }
    }

    fn finish_scan_pos(&self) -> usize {
        if self.pending_marker.is_some() {
            self.pos.saturating_sub(2)
        } else {
            self.pos
        }
    }
}

#[derive(Clone, Default)]
struct JpegComponent {
    id: u8,
    h_samp: usize,
    v_samp: usize,
    qt_id: usize,
    blocks_x: usize,
    blocks_y: usize,
    coeffs: Vec<[i32; 64]>,
}

/// Decodes a baseline (`SOF0`), extended sequential (`SOF1`), or progressive
/// (`SOF2`) 8-bit JPEG image directly into a 5-6-5 [`Surface565`] using
/// IJG-compatible integer 8×8 IDCT and YCbCr-to-RGB conversion (`0x4b8285`).
pub(super) fn decode_jpeg_to_surface565(data: &[u8]) -> Option<Surface565> {
    if data.len() < 4 || data[0] != 0xff || data[1] != 0xd8 {
        return None;
    }
    let mut pos = 2usize;
    let mut qtables: [Option<[i32; 64]>; 4] = [None, None, None, None];
    let mut dc_tables: [Option<JpegHuffTable>; 4] = [None, None, None, None];
    let mut ac_tables: [Option<JpegHuffTable>; 4] = [None, None, None, None];
    let mut width = 0usize;
    let mut height = 0usize;
    let mut progressive = false;
    let mut comps: Vec<JpegComponent> = Vec::new();
    let mut comp_has_scan: Vec<bool> = Vec::new();
    let mut h_max = 1usize;
    let mut v_max = 1usize;
    let mut mcu_cols = 0usize;
    let mut mcu_rows = 0usize;
    let mut restart_interval = 0usize;
    while pos + 1 < data.len() {
        while pos < data.len() && data[pos] != 0xff {
            pos += 1;
        }
        while pos < data.len() && data[pos] == 0xff {
            pos += 1;
        }
        if pos >= data.len() {
            break;
        }
        let marker = data[pos];
        pos += 1;
        if marker == 0xd9 {
            break;
        }
        if marker == 0x00 || marker == 0x01 || (0xd0..=0xd8).contains(&marker) {
            continue;
        }
        if pos + 2 > data.len() {
            return None;
        }
        let seg_len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > data.len() {
            return None;
        }
        let seg = &data[pos + 2..pos + seg_len];
        pos += seg_len;

        match marker {
            0xdb => {
                // DQT
                let mut i = 0;
                while i < seg.len() {
                    let pq_tq = seg[i];
                    i += 1;
                    let pq = pq_tq >> 4;
                    let tq = (pq_tq & 0x0f) as usize;
                    if tq >= 4 {
                        return None;
                    }
                    let mut qt = [0i32; 64];
                    if pq == 0 {
                        if i + 64 > seg.len() {
                            return None;
                        }
                        for k in 0..64 {
                            qt[k] = i32::from(seg[i + k]);
                        }
                        i += 64;
                    } else if pq == 1 {
                        if i + 128 > seg.len() {
                            return None;
                        }
                        for k in 0..64 {
                            qt[k] =
                                i32::from(u16::from_be_bytes([seg[i + k * 2], seg[i + k * 2 + 1]]));
                        }
                        i += 128;
                    } else {
                        return None;
                    }
                    qtables[tq] = Some(qt);
                }
            }
            0xc4 => {
                // DHT
                let mut i = 0;
                while i < seg.len() {
                    if i + 17 > seg.len() {
                        return None;
                    }
                    let tc_th = seg[i];
                    let tc = tc_th >> 4;
                    let th = (tc_th & 0x0f) as usize;
                    if th >= 4 || tc > 1 {
                        return None;
                    }
                    let counts: [u8; 16] = seg[i + 1..i + 17].try_into().ok()?;
                    let total: usize = counts.iter().map(|&c| usize::from(c)).sum();
                    if i + 17 + total > seg.len() {
                        return None;
                    }
                    let table = JpegHuffTable::build(&counts, &seg[i + 17..i + 17 + total])?;
                    if tc == 0 {
                        dc_tables[th] = Some(table);
                    } else {
                        ac_tables[th] = Some(table);
                    }
                    i += 17 + total;
                }
            }
            0xdd => {
                // DRI
                if seg.len() < 2 {
                    return None;
                }
                restart_interval = usize::from(u16::from_be_bytes([seg[0], seg[1]]));
            }
            0xc0..=0xc2 => {
                // SOF0 / SOF1 / SOF2
                if seg.len() < 6 || seg[0] != 8 {
                    return None;
                }
                progressive = marker == 0xc2;
                height = usize::from(u16::from_be_bytes([seg[1], seg[2]]));
                width = usize::from(u16::from_be_bytes([seg[3], seg[4]]));
                let ncomp = usize::from(seg[5]);
                if width == 0
                    || height == 0
                    || width
                        .checked_mul(height)
                        .is_none_or(|p| p > MAX_SURFACE_PIXELS)
                    || !matches!(ncomp, 1 | 3 | 4)
                    || seg.len() < 6 + ncomp * 3
                {
                    return None;
                }
                comps.clear();
                comp_has_scan.clear();
                h_max = 1;
                v_max = 1;
                for c in 0..ncomp {
                    let id = seg[6 + c * 3];
                    let hv = seg[6 + c * 3 + 1];
                    let h = usize::from(hv >> 4);
                    let v = usize::from(hv & 0x0f);
                    let qt_id = usize::from(seg[6 + c * 3 + 2]);
                    if !(1..=4).contains(&h) || !(1..=4).contains(&v) || qt_id >= 4 {
                        return None;
                    }
                    h_max = h_max.max(h);
                    v_max = v_max.max(v);
                    comps.push(JpegComponent {
                        id,
                        h_samp: h,
                        v_samp: v,
                        qt_id,
                        blocks_x: 0,
                        blocks_y: 0,
                        coeffs: Vec::new(),
                    });
                }
                mcu_cols = width.div_ceil(h_max * 8);
                mcu_rows = height.div_ceil(v_max * 8);
                for comp in &mut comps {
                    comp.blocks_x = mcu_cols.checked_mul(comp.h_samp)?;
                    comp.blocks_y = mcu_rows.checked_mul(comp.v_samp)?;
                    let total_blocks = comp.blocks_x.checked_mul(comp.blocks_y)?;
                    if total_blocks > MAX_SURFACE_PIXELS / 16 + 4096 {
                        return None;
                    }
                    comp.coeffs = vec![[0i32; 64]; total_blocks];
                }
                comp_has_scan = vec![false; comps.len()];
            }
            0xda => {
                // SOS
                if comps.is_empty() || seg.is_empty() {
                    return None;
                }
                let ns = usize::from(seg[0]);
                if ns == 0 || ns > comps.len() || seg.len() < 1 + ns * 2 + 3 {
                    return None;
                }
                let mut scan_comps = Vec::with_capacity(ns);
                for i in 0..ns {
                    let cs = seg[1 + i * 2];
                    let td_ta = seg[1 + i * 2 + 1];
                    let comp_idx = comps.iter().position(|c| c.id == cs)?;
                    scan_comps.push((comp_idx, usize::from(td_ta >> 4), usize::from(td_ta & 0x0f)));
                }
                let ss = usize::from(seg[1 + ns * 2]);
                let se = usize::from(seg[1 + ns * 2 + 1]);
                let approx = seg[1 + ns * 2 + 2];
                let ah = approx >> 4;
                let al = approx & 0x0f;
                if ss > se || se >= 64 || ah > 15 || al > 15 {
                    return None;
                }

                let mut br = JpegBitReader::new(data, pos);
                let mut dc_pred = [0i32; 4];
                let mut eobrun = 0u32;
                let mut mcus_done = 0usize;

                let decode_block = |br: &mut JpegBitReader<'_>,
                                    block: &mut [i32; 64],
                                    dc_pred: &mut [i32; 4],
                                    eobrun: &mut u32,
                                    comp_idx: usize,
                                    td: usize,
                                    ta: usize|
                 -> Option<()> {
                    if !progressive {
                        let dc_t = dc_tables.get(td)?.as_ref()?;
                        let ac_t = ac_tables.get(ta)?.as_ref()?;
                        let s = br.decode_huff(dc_t)?;
                        let diff = br.receive_extend(s)?;
                        dc_pred[comp_idx] += diff;
                        block[0] = dc_pred[comp_idx];
                        let mut k = 1usize;
                        while k < 64 {
                            let rs = br.decode_huff(ac_t)?;
                            let r = usize::from(rs >> 4);
                            let s = rs & 0x0f;
                            if s == 0 {
                                if r == 15 {
                                    k += 16;
                                } else {
                                    break;
                                }
                            } else {
                                k += r;
                                if k >= 64 {
                                    return None;
                                }
                                block[k] = br.receive_extend(s)?;
                                k += 1;
                            }
                        }
                    } else if ss == 0 && se == 0 {
                        if ah == 0 {
                            let dc_t = dc_tables.get(td)?.as_ref()?;
                            let s = br.decode_huff(dc_t)?;
                            let diff = br.receive_extend(s)?;
                            dc_pred[comp_idx] += diff;
                            block[0] = dc_pred[comp_idx] << al;
                        } else {
                            let bit = br.read_bit()? as i32;
                            block[0] |= bit << al;
                        }
                    } else {
                        let ac_t = ac_tables.get(ta)?.as_ref()?;
                        let p1 = 1i32 << al;
                        let m1 = -1i32 << al;
                        if ah == 0 {
                            if *eobrun > 0 {
                                *eobrun -= 1;
                            } else {
                                let mut k = ss;
                                while k <= se {
                                    let rs = br.decode_huff(ac_t)?;
                                    let r = usize::from(rs >> 4);
                                    let s = rs & 0x0f;
                                    if s == 0 {
                                        if r == 15 {
                                            k += 16;
                                        } else {
                                            *eobrun = (1u32 << r) + br.read_bits(r as u8)? - 1;
                                            break;
                                        }
                                    } else {
                                        k += r;
                                        if k > se {
                                            return None;
                                        }
                                        block[k] = br.receive_extend(s)? << al;
                                        k += 1;
                                    }
                                }
                            }
                        } else {
                            let mut k = ss;
                            if *eobrun == 0 {
                                while k <= se {
                                    let rs = br.decode_huff(ac_t)?;
                                    let mut r = usize::from(rs >> 4);
                                    let s = rs & 0x0f;
                                    let new_val = if s == 0 {
                                        if r != 15 {
                                            *eobrun = (1u32 << r) + br.read_bits(r as u8)?;
                                            break;
                                        }
                                        0
                                    } else if s == 1 {
                                        if br.read_bit()? == 1 { p1 } else { m1 }
                                    } else {
                                        return None;
                                    };
                                    while k <= se {
                                        if block[k] != 0 {
                                            if br.read_bit()? == 1
                                                && (block[k].unsigned_abs() & (p1 as u32)) == 0
                                            {
                                                block[k] += if block[k] > 0 { p1 } else { m1 };
                                            }
                                        } else {
                                            if r == 0 {
                                                break;
                                            }
                                            r -= 1;
                                        }
                                        k += 1;
                                    }
                                    if s != 0 {
                                        if k > se {
                                            return None;
                                        }
                                        block[k] = new_val;
                                        k += 1;
                                    } else if k <= se {
                                        // ZRL (s == 0, r == 15): advance past the 16th zero.
                                        k += 1;
                                    }
                                }
                            }
                            if *eobrun > 0 {
                                while k <= se {
                                    if block[k] != 0
                                        && br.read_bit()? == 1
                                        && (block[k].unsigned_abs() & (p1 as u32)) == 0
                                    {
                                        block[k] += if block[k] > 0 { p1 } else { m1 };
                                    }
                                    k += 1;
                                }
                                *eobrun -= 1;
                            }
                        }
                    }
                    Some(())
                };

                if ns == 1 {
                    let (ci, td, ta) = scan_comps[0];
                    let comp_w = (width * comps[ci].h_samp).div_ceil(h_max);
                    let comp_h = (height * comps[ci].v_samp).div_ceil(v_max);
                    let bw = comp_w.div_ceil(8).min(comps[ci].blocks_x);
                    let bh = comp_h.div_ceil(8).min(comps[ci].blocks_y);
                    let stride = comps[ci].blocks_x;
                    let total_mcus = bw * bh;
                    for by in 0..bh {
                        for bx in 0..bw {
                            if restart_interval > 0
                                && mcus_done > 0
                                && mcus_done.is_multiple_of(restart_interval)
                            {
                                br.consume_restart();
                                dc_pred = [0; 4];
                                eobrun = 0;
                            }
                            let idx = by * stride + bx;
                            decode_block(
                                &mut br,
                                &mut comps[ci].coeffs[idx],
                                &mut dc_pred,
                                &mut eobrun,
                                ci,
                                td,
                                ta,
                            )?;
                            mcus_done += 1;
                            if mcus_done >= total_mcus {
                                break;
                            }
                        }
                    }
                } else {
                    for my in 0..mcu_rows {
                        for mx in 0..mcu_cols {
                            if restart_interval > 0
                                && mcus_done > 0
                                && mcus_done.is_multiple_of(restart_interval)
                            {
                                br.consume_restart();
                                dc_pred = [0; 4];
                                eobrun = 0;
                            }
                            for &(ci, td, ta) in &scan_comps {
                                let hs = comps[ci].h_samp;
                                let vs = comps[ci].v_samp;
                                let stride = comps[ci].blocks_x;
                                for dy in 0..vs {
                                    for dx in 0..hs {
                                        let idx = (my * vs + dy) * stride + (mx * hs + dx);
                                        decode_block(
                                            &mut br,
                                            &mut comps[ci].coeffs[idx],
                                            &mut dc_pred,
                                            &mut eobrun,
                                            ci,
                                            td,
                                            ta,
                                        )?;
                                    }
                                }
                            }
                            mcus_done += 1;
                        }
                    }
                }
                for &(ci, _, _) in &scan_comps {
                    comp_has_scan[ci] = true;
                }
                pos = br.finish_scan_pos();
            }
            _ => {}
        }
    }

    if comps.is_empty()
        || width == 0
        || height == 0
        || !comp_has_scan.iter().all(|&has_scan| has_scan)
    {
        return None;
    }

    // Dequantize + integer 8×8 IDCT for every component plane.
    let mut planes: Vec<(usize, usize, Vec<u8>)> = Vec::with_capacity(comps.len());
    for comp in &comps {
        let qt = qtables[comp.qt_id]?;
        let pw = comp.blocks_x * 8;
        let ph = comp.blocks_y * 8;
        let mut plane = vec![0u8; pw * ph];
        for by in 0..comp.blocks_y {
            for bx in 0..comp.blocks_x {
                let mut deq = [0i32; 64];
                let raw = &comp.coeffs[by * comp.blocks_x + bx];
                for k in 0..64 {
                    deq[JPEG_ZIGZAG[k]] = raw[k].saturating_mul(qt[k]);
                }
                let out = jpeg_idct_8x8(&deq);
                for r in 0..8 {
                    let dst = (by * 8 + r) * pw + bx * 8;
                    plane[dst..dst + 8].copy_from_slice(&out[r * 8..r * 8 + 8]);
                }
            }
        }
        planes.push((pw, ph, plane));
    }

    let mut pixels = vec![0u16; width * height];
    for y in 0..height {
        for x in 0..width {
            let sample = |ci: usize| -> i32 {
                let (pw, ph, ref p) = planes[ci];
                let sx = (x * comps[ci].h_samp / h_max).min(pw - 1);
                let sy = (y * comps[ci].v_samp / v_max).min(ph - 1);
                i32::from(p[sy * pw + sx])
            };
            let rgb = match comps.len() {
                1 => {
                    let v = sample(0) as u8;
                    [v, v, v]
                }
                3 | 4 => {
                    // Shipped `gimex.dll` (`0x600185b5..0x600185dc`) calls
                    // `ijl10.dll` (`ijlInit` sets `JPGColor = IJL_YCBCR (3)`,
                    // `DIBColor = IJL_BGR (2)`, `DIBChannels = 3`) with
                    // `cconversion_reqd = 1` without overriding `JPGColor`, so
                    // all 3-component (including direct-RGB) and 4-component
                    // (CMYK / YCCK) JPEGs convert channels 0..3 as YCbCr -> RGB.
                    let c0 = sample(0);
                    let cb = sample(1) - 128;
                    let cr = sample(2) - 128;
                    let r = (c0 + ((91_881 * cr + 32_768) >> 16)).clamp(0, 255) as u8;
                    let g =
                        (c0 + ((-22_554 * cb - 46_802 * cr + 32_768) >> 16)).clamp(0, 255) as u8;
                    let b = (c0 + ((116_130 * cb + 32_768) >> 16)).clamp(0, 255) as u8;
                    [r, g, b]
                }
                _ => return None,
            };
            // Match shipped `gimex.dll` (`0x6001860b..0x600186aa`), whose
            // in-place right-to-left BGR->BGRA expansion (`dst = 4*x`,
            // `src = 3*x`) overwrites `src[1..3]` at `x == 1` (`[b, b, b]`)
            // and `src[2]` at `x == 2` (`[b, g, b]`).
            let rgb = match x {
                1 => [rgb[2], rgb[2], rgb[2]],
                2 => [rgb[2], rgb[1], rgb[2]],
                _ => rgb,
            };
            pixels[y * width + x] = pack_565(rgb);
        }
    }

    Some(Surface565 {
        width,
        height,
        pixels,
    })
}

/// IJG 13-bit fixed-point separable 8×8 inverse DCT (`jidctint.c`), returning
/// level-shifted (`+128`) samples clamped to `0..=255`. Uses `i64` intermediates
/// so adversarial quantization/coefficient combinations never overflow in debug builds.
fn jpeg_idct_8x8(block: &[i32; 64]) -> [u8; 64] {
    const CONST_BITS: u32 = 13;
    const PASS1_BITS: u32 = 2;
    const FIX_0_298631336: i64 = 2446;
    const FIX_0_390180644: i64 = 3196;
    const FIX_0_541196100: i64 = 4433;
    const FIX_0_765366865: i64 = 6270;
    const FIX_0_899976223: i64 = 7373;
    const FIX_1_175875602: i64 = 9633;
    const FIX_1_501321110: i64 = 12299;
    const FIX_1_847759065: i64 = 15137;
    const FIX_1_961570560: i64 = 16069;
    const FIX_2_053119869: i64 = 16819;
    const FIX_2_562915447: i64 = 20995;
    const FIX_3_072711026: i64 = 25172;
    let descale = |x: i64, n: u32| x.saturating_add(1i64 << (n - 1)) >> n;

    let mut ws = [0i64; 64];
    for c in 0..8 {
        let d0 = i64::from(block[c]);
        let d1 = i64::from(block[8 + c]);
        let d2 = i64::from(block[16 + c]);
        let d3 = i64::from(block[24 + c]);
        let d4 = i64::from(block[32 + c]);
        let d5 = i64::from(block[40 + c]);
        let d6 = i64::from(block[48 + c]);
        let d7 = i64::from(block[56 + c]);
        if (d1 | d2 | d3 | d4 | d5 | d6 | d7) == 0 {
            let dc = d0.saturating_mul(1 << PASS1_BITS);
            for r in 0..8 {
                ws[r * 8 + c] = dc;
            }
            continue;
        }
        let z1 = (d2 + d6) * FIX_0_541196100;
        let tmp2 = z1 + d6 * -FIX_1_847759065;
        let tmp3 = z1 + d2 * FIX_0_765366865;
        let tmp0 = (d0 + d4) << CONST_BITS;
        let tmp1 = (d0 - d4) << CONST_BITS;
        let tmp10 = tmp0 + tmp3;
        let tmp13 = tmp0 - tmp3;
        let tmp11 = tmp1 + tmp2;
        let tmp12 = tmp1 - tmp2;

        let mut tmp0 = d7;
        let mut tmp1 = d5;
        let mut tmp2 = d3;
        let mut tmp3 = d1;
        let z1 = tmp0 + tmp3;
        let z2 = tmp1 + tmp2;
        let mut z3 = tmp0 + tmp2;
        let mut z4 = tmp1 + tmp3;
        let z5 = (z3 + z4) * FIX_1_175875602;
        tmp0 *= FIX_0_298631336;
        tmp1 *= FIX_2_053119869;
        tmp2 *= FIX_3_072711026;
        tmp3 *= FIX_1_501321110;
        let z1 = z1 * -FIX_0_899976223;
        let z2 = z2 * -FIX_2_562915447;
        z3 = z3 * -FIX_1_961570560 + z5;
        z4 = z4 * -FIX_0_390180644 + z5;
        tmp0 += z1 + z3;
        tmp1 += z2 + z4;
        tmp2 += z2 + z3;
        tmp3 += z1 + z4;

        let shift = CONST_BITS - PASS1_BITS;
        ws[c] = descale(tmp10 + tmp3, shift);
        ws[56 + c] = descale(tmp10 - tmp3, shift);
        ws[8 + c] = descale(tmp11 + tmp2, shift);
        ws[48 + c] = descale(tmp11 - tmp2, shift);
        ws[16 + c] = descale(tmp12 + tmp1, shift);
        ws[40 + c] = descale(tmp12 - tmp1, shift);
        ws[24 + c] = descale(tmp13 + tmp0, shift);
        ws[32 + c] = descale(tmp13 - tmp0, shift);
    }

    let mut out = [0u8; 64];
    let shift = CONST_BITS + PASS1_BITS + 3;
    let clamp = |v: i64| (descale(v, shift).saturating_add(128)).clamp(0, 255) as u8;
    for r in 0..8 {
        let base = r * 8;
        let w0 = ws[base];
        let w1 = ws[base + 1];
        let w2 = ws[base + 2];
        let w3 = ws[base + 3];
        let w4 = ws[base + 4];
        let w5 = ws[base + 5];
        let w6 = ws[base + 6];
        let w7 = ws[base + 7];
        if (w1 | w2 | w3 | w4 | w5 | w6 | w7) == 0 {
            let dc = (descale(w0, PASS1_BITS + 3).saturating_add(128)).clamp(0, 255) as u8;
            out[base..base + 8].fill(dc);
            continue;
        }
        let z1 = (w2 + w6) * FIX_0_541196100;
        let tmp2 = z1 + w6 * -FIX_1_847759065;
        let tmp3 = z1 + w2 * FIX_0_765366865;
        let tmp10 = (w0 + w4) << CONST_BITS;
        let tmp11 = (w0 - w4) << CONST_BITS;
        let t10 = tmp10 + tmp3;
        let t13 = tmp10 - tmp3;
        let t11 = tmp11 + tmp2;
        let t12 = tmp11 - tmp2;

        let mut tmp0 = w7;
        let mut tmp1 = w5;
        let mut tmp2 = w3;
        let mut tmp3 = w1;
        let z1 = tmp0 + tmp3;
        let z2 = tmp1 + tmp2;
        let mut z3 = tmp0 + tmp2;
        let mut z4 = tmp1 + tmp3;
        let z5 = (z3 + z4) * FIX_1_175875602;
        tmp0 *= FIX_0_298631336;
        tmp1 *= FIX_2_053119869;
        tmp2 *= FIX_3_072711026;
        tmp3 *= FIX_1_501321110;
        let z1 = z1 * -FIX_0_899976223;
        let z2 = z2 * -FIX_2_562915447;
        z3 = z3 * -FIX_1_961570560 + z5;
        z4 = z4 * -FIX_0_390180644 + z5;
        tmp0 += z1 + z3;
        tmp1 += z2 + z4;
        tmp2 += z2 + z3;
        tmp3 += z1 + z4;

        out[base] = clamp(t10 + tmp3);
        out[base + 7] = clamp(t10 - tmp3);
        out[base + 1] = clamp(t11 + tmp2);
        out[base + 6] = clamp(t11 - tmp2);
        out[base + 2] = clamp(t12 + tmp1);
        out[base + 5] = clamp(t12 - tmp1);
        out[base + 3] = clamp(t13 + tmp0);
        out[base + 4] = clamp(t13 - tmp0);
    }
    out
}
