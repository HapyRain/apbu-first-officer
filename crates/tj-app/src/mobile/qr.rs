//! Zero-dependency pure-Rust QR Code encoder (ISO/IEC 18004, Byte mode, Versions 1-6, ECC level M).
//!
//! Used by the desktop handshake page to render a scannable QR for the LAN pairing URL.

#![allow(dead_code)]

use std::fmt;

/// Encoding error returned by [`encode_qr`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrError {
    /// Payload exceeds the maximum byte capacity of Version 6-M (106 bytes).
    TooLong { len: usize, max_bytes: usize },
}

impl fmt::Display for QrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong { len, max_bytes } => {
                write!(f, "QR payload too long: {len} bytes (max {max_bytes} bytes for V1-6 M)")
            }
        }
    }
}

impl std::error::Error for QrError {}

/// Encoded QR symbol matrix (row-major, `true` = dark module).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    version: u8,
    size: usize,
    mask: u8,
    modules: Vec<bool>,
}

impl QrMatrix {
    /// QR version (1-6).
    pub fn version(&self) -> u8 {
        self.version
    }

    /// Side length in modules (`17 + 4 * version`).
    pub fn size(&self) -> usize {
        self.size
    }

    /// Selected data mask pattern (0-7).
    pub fn mask(&self) -> u8 {
        self.mask
    }

    /// Returns `true` when the module at column `x`, row `y` is dark. Out-of-bounds reads are light.
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        if x >= self.size || y >= self.size {
            return false;
        }
        self.modules[y * self.size + x]
    }

    /// Returns row `y` as a slice of columns (`true` = dark). Empty slice when out of bounds.
    pub fn row(&self, y: usize) -> &[bool] {
        if y >= self.size {
            return &[];
        }
        &self.modules[y * self.size..(y + 1) * self.size]
    }

    /// All modules in row-major order (`y * size + x`).
    pub fn modules(&self) -> &[bool] {
        &self.modules
    }

    /// ASCII rendering (`##` dark, `  ` light) for debugging and unit tests.
    pub fn to_ascii(&self) -> String {
        let mut out = String::new();
        for y in 0..self.size {
            for x in 0..self.size {
                out.push_str(if self.is_dark(x, y) { "##" } else { "  " });
            }
            out.push('\n');
        }
        out
    }
}

/// Encodes `data` as a Byte-mode QR code, choosing the smallest Version 1-6 at ECC level M.
pub fn encode_qr(data: &str) -> Result<QrMatrix, QrError> {
    let bytes = data.as_bytes();
    let info = choose_version(bytes.len())?;
    let version = info.version;
    let data_codewords = build_data_codewords(info, bytes);
    let codewords = encode_codewords(info, &data_codewords);
    let base = build_base_grid(info, &codewords);

    let mut best: Option<(u32, u8, Grid)> = None;
    for mask in 0..8u8 {
        let mut candidate = base.clone();
        apply_mask(&mut candidate, mask);
        draw_format_bits(&mut candidate, format_word(mask));
        let score = penalty_score(&candidate);
        if best.as_ref().is_none_or(|(best_score, _, _)| score < *best_score) {
            best = Some((score, mask, candidate));
        }
    }
    let (_, mask, grid) = best.expect("mask loop always runs");
    Ok(QrMatrix {
        version,
        size: info.size,
        mask,
        modules: grid.modules,
    })
}

// ---------------------------------------------------------------------------
// Capacity / version tables (ECC Level M)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct VersionInfo {
    version: u8,
    size: usize,
    data_codewords: usize,
    ecc_per_block: usize,
    /// `(block_count, data_codewords_per_block)` groups.
    blocks: &'static [(usize, usize)],
}

const M_VERSIONS: [VersionInfo; 6] = [
    VersionInfo {
        version: 1,
        size: 21,
        data_codewords: 16,
        ecc_per_block: 10,
        blocks: &[(1, 16)],
    },
    VersionInfo {
        version: 2,
        size: 25,
        data_codewords: 28,
        ecc_per_block: 16,
        blocks: &[(1, 28)],
    },
    VersionInfo {
        version: 3,
        size: 29,
        data_codewords: 44,
        ecc_per_block: 26,
        blocks: &[(1, 44)],
    },
    VersionInfo {
        version: 4,
        size: 33,
        data_codewords: 64,
        ecc_per_block: 18,
        blocks: &[(2, 32)],
    },
    VersionInfo {
        version: 5,
        size: 37,
        data_codewords: 86,
        ecc_per_block: 24,
        blocks: &[(2, 43)],
    },
    VersionInfo {
        version: 6,
        size: 41,
        data_codewords: 108,
        ecc_per_block: 16,
        blocks: &[(4, 27)],
    },
];

fn version_info(version: u8) -> VersionInfo {
    M_VERSIONS[(version as usize).saturating_sub(1).min(M_VERSIONS.len() - 1)]
}

fn max_data_bytes(info: VersionInfo) -> usize {
    (info.data_codewords * 8).saturating_sub(4 + 8) / 8
}

fn choose_version(len: usize) -> Result<VersionInfo, QrError> {
    for info in M_VERSIONS {
        if len <= max_data_bytes(info) {
            return Ok(info);
        }
    }
    let max_bytes = max_data_bytes(M_VERSIONS[M_VERSIONS.len() - 1]);
    Err(QrError::TooLong { len, max_bytes })
}

// ---------------------------------------------------------------------------
// Bit buffer & data codewords
// ---------------------------------------------------------------------------

struct BitBuffer {
    bits: Vec<bool>,
}

impl BitBuffer {
    fn new() -> Self {
        Self { bits: Vec::new() }
    }

    fn len(&self) -> usize {
        self.bits.len()
    }

    fn push_bit(&mut self, bit: bool) {
        self.bits.push(bit);
    }

    fn push_bits(&mut self, value: u32, count: u32) {
        for shift in (0..count).rev() {
            self.bits.push((value >> shift) & 1 != 0);
        }
    }

    fn into_bytes(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.bits.len().div_ceil(8));
        for chunk in self.bits.chunks(8) {
            let mut byte = 0u8;
            for (i, &bit) in chunk.iter().enumerate() {
                if bit {
                    byte |= 1 << (7 - i);
                }
            }
            out.push(byte);
        }
        out
    }
}

fn build_data_codewords(info: VersionInfo, data: &[u8]) -> Vec<u8> {
    let capacity_bits = info.data_codewords * 8;
    let mut bits = BitBuffer::new();
    // Byte mode indicator 0100 + 8-bit character count (versions 1-9).
    bits.push_bits(0b0100, 4);
    bits.push_bits(data.len() as u32, 8);
    for &byte in data {
        bits.push_bits(byte as u32, 8);
    }
    let remaining = capacity_bits.saturating_sub(bits.len());
    for _ in 0..remaining.min(4) {
        bits.push_bit(false);
    }
    while bits.len() % 8 != 0 {
        bits.push_bit(false);
    }
    let mut codewords = bits.into_bytes();
    let mut pad = [0xECu8, 0x11].into_iter().cycle();
    while codewords.len() < info.data_codewords {
        if let Some(byte) = pad.next() {
            codewords.push(byte);
        }
    }
    codewords.truncate(info.data_codewords);
    codewords
}

// ---------------------------------------------------------------------------
// GF(256) Reed-Solomon (primitive polynomial 0x11D)
// ---------------------------------------------------------------------------

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut product = 0u8;
    for _ in 0..8 {
        if b & 1 != 0 {
            product ^= a;
        }
        let high = a & 0x80;
        a <<= 1;
        if high != 0 {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    product
}

/// Builds the monic RS generator polynomial of the given degree in descending coefficient order.
fn rs_generator(degree: usize) -> Vec<u8> {
    let mut poly = vec![1u8]; // ascending coefficients
    let mut root = 1u8;
    for _ in 0..degree {
        let mut next = vec![0u8; poly.len() + 1];
        for (k, &coeff) in poly.iter().enumerate() {
            next[k] ^= gf_mul(coeff, root);
            next[k + 1] ^= coeff;
        }
        poly = next;
        root = gf_mul(root, 2);
    }
    poly.reverse(); // descending: leading coeff first (monic -> poly[0] == 1)
    poly
}

/// Computes `degree` Reed-Solomon error-correction codewords for `data` (descending output order).
fn rs_remainder(data: &[u8], degree: usize) -> Vec<u8> {
    if degree == 0 {
        return Vec::new();
    }
    let generator = rs_generator(degree);
    let mut rem = vec![0u8; degree];
    for &byte in data {
        let factor = byte ^ rem[0];
        for i in 0..degree - 1 {
            rem[i] = rem[i + 1] ^ gf_mul(generator[i + 1], factor);
        }
        rem[degree - 1] = gf_mul(generator[degree], factor);
    }
    rem
}

fn encode_codewords(info: VersionInfo, data: &[u8]) -> Vec<u8> {
    debug_assert_eq!(data.len(), info.data_codewords);
    let mut blocks: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut offset = 0usize;
    for &(count, per_block) in info.blocks {
        for _ in 0..count {
            let chunk = &data[offset..offset + per_block];
            offset += per_block;
            let ecc = rs_remainder(chunk, info.ecc_per_block);
            blocks.push((chunk.to_vec(), ecc));
        }
    }
    debug_assert_eq!(offset, data.len());

    let mut codewords = Vec::new();
    let max_data_len = blocks.iter().map(|(d, _)| d.len()).max().unwrap_or(0);
    for i in 0..max_data_len {
        for (block_data, _) in &blocks {
            if let Some(&byte) = block_data.get(i) {
                codewords.push(byte);
            }
        }
    }
    for i in 0..info.ecc_per_block {
        for (_, block_ecc) in &blocks {
            codewords.push(block_ecc[i]);
        }
    }
    codewords
}

// ---------------------------------------------------------------------------
// Matrix construction
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Grid {
    size: usize,
    modules: Vec<bool>,
    is_function: Vec<bool>,
}

impl Grid {
    fn new(size: usize) -> Self {
        Self {
            size,
            modules: vec![false; size * size],
            is_function: vec![false; size * size],
        }
    }

    fn set_function(&mut self, x: usize, y: usize, dark: bool) {
        let idx = y * self.size + x;
        self.modules[idx] = dark;
        self.is_function[idx] = true;
    }
}

fn build_base_grid(info: VersionInfo, codewords: &[u8]) -> Grid {
    let mut grid = Grid::new(info.size);
    draw_function_patterns(&mut grid, info.version);
    place_data(&mut grid, codewords);
    grid
}

fn draw_function_patterns(grid: &mut Grid, version: u8) {
    let size = grid.size;
    // Timing patterns.
    for i in 0..size {
        grid.set_function(6, i, i % 2 == 0);
        grid.set_function(i, 6, i % 2 == 0);
    }
    // Finder patterns (+ separators).
    draw_finder(grid, 3, 3);
    draw_finder(grid, size as isize - 4, 3);
    draw_finder(grid, 3, size as isize - 4);

    // Alignment patterns (versions 2-6 have one at bottom-right after skipping finder corners).
    if version >= 2 {
        let centers: [isize; 2] = [6, size as isize - 7];
        let n = centers.len();
        for i in 0..n {
            for j in 0..n {
                if (i == 0 && j == 0) || (i == 0 && j == n - 1) || (i == n - 1 && j == 0) {
                    continue;
                }
                draw_alignment(grid, centers[i], centers[j]);
            }
        }
    }

    // Reserve format information modules + dark module with dummy bits.
    draw_format_bits(grid, 0);
}

fn draw_finder(grid: &mut Grid, cx: isize, cy: isize) {
    let size = grid.size as isize;
    for dy in -4..=4 {
        for dx in -4..=4 {
            let x = cx + dx;
            let y = cy + dy;
            if x < 0 || y < 0 || x >= size || y >= size {
                continue;
            }
            let dist = dx.abs().max(dy.abs());
            let dark = dist != 2 && dist != 4;
            grid.set_function(x as usize, y as usize, dark);
        }
    }
}

fn draw_alignment(grid: &mut Grid, cx: isize, cy: isize) {
    for dy in -2isize..=2 {
        for dx in -2isize..=2 {
            let dist = dx.abs().max(dy.abs());
            let dark = dist != 1;
            grid.set_function((cx + dx) as usize, (cy + dy) as usize, dark);
        }
    }
}

fn draw_format_bits(grid: &mut Grid, bits: u16) {
    let size = grid.size;
    let get = |i: u32| (bits >> i) & 1 != 0;
    for i in 0..=5u32 {
        grid.set_function(8, i as usize, get(i));
    }
    grid.set_function(8, 7, get(6));
    grid.set_function(8, 8, get(7));
    grid.set_function(7, 8, get(8));
    for i in 9..=14u32 {
        grid.set_function(14 - i as usize, 8, get(i));
    }
    for i in 0..8u32 {
        grid.set_function(size - 1 - i as usize, 8, get(i));
    }
    for i in 8..=14u32 {
        grid.set_function(8, size - 15 + i as usize, get(i));
    }
    grid.set_function(8, size - 8, true);
}

fn place_data(grid: &mut Grid, codewords: &[u8]) {
    let size = grid.size;
    let total_bits = codewords.len() * 8;
    let mut bit_index = 0usize;
    let mut right = size as isize - 1;
    while right >= 1 {
        if right == 6 {
            right = 5;
        }
        let upward = ((right + 1) & 2) == 0;
        for vert in 0..size {
            let y = if upward { size - 1 - vert } else { vert };
            for j in 0..2 {
                let x = (right - j) as usize;
                let idx = y * size + x;
                if !grid.is_function[idx] && bit_index < total_bits {
                    let byte = codewords[bit_index / 8];
                    let bit = (byte >> (7 - (bit_index % 8))) & 1 != 0;
                    grid.modules[idx] = bit;
                    bit_index += 1;
                }
            }
        }
        right -= 2;
    }
    debug_assert_eq!(bit_index, total_bits);
}

fn mask_condition(mask: u8, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y) % 2 == 0,
        1 => y % 2 == 0,
        2 => x % 3 == 0,
        3 => (x + y) % 3 == 0,
        4 => (x / 3 + y / 2) % 2 == 0,
        5 => (x * y) % 2 + (x * y) % 3 == 0,
        6 => ((x * y) % 2 + (x * y) % 3) % 2 == 0,
        7 => ((x + y) % 2 + (x * y) % 3) % 2 == 0,
        _ => false,
    }
}

fn apply_mask(grid: &mut Grid, mask: u8) {
    let size = grid.size;
    for y in 0..size {
        for x in 0..size {
            let idx = y * size + x;
            if !grid.is_function[idx] && mask_condition(mask, x, y) {
                grid.modules[idx] = !grid.modules[idx];
            }
        }
    }
}

fn format_word(mask: u8) -> u16 {
    // ECC level M format indicator is 00, so the 5-bit data is just the 3-bit mask.
    let data: u32 = mask as u32 & 0b111;
    let mut rem = data << 10;
    for bit in (10u32..=14).rev() {
        if (rem >> bit) & 1 != 0 {
            rem ^= 0x537u32 << (bit - 10);
        }
    }
    (((data << 10) | (rem & 0x3FF)) ^ 0x5412) as u16
}

// ---------------------------------------------------------------------------
// Mask penalty scoring
// ---------------------------------------------------------------------------

const PENALTY_N1: u32 = 3;
const PENALTY_N2: u32 = 3;
const PENALTY_N3: u32 = 40;
const PENALTY_N4: u32 = 10;

fn penalty_score(grid: &Grid) -> u32 {
    let size = grid.size;
    let modules = &grid.modules;
    let mut score = 0u32;

    let mut row = Vec::with_capacity(size);
    for y in 0..size {
        row.clear();
        row.extend_from_slice(&modules[y * size..(y + 1) * size]);
        score += line_penalty(&row);
    }
    let mut col = Vec::with_capacity(size);
    for x in 0..size {
        col.clear();
        col.extend((0..size).map(|y| modules[y * size + x]));
        score += line_penalty(&col);
    }

    for y in 0..size - 1 {
        for x in 0..size - 1 {
            let c = modules[y * size + x];
            if modules[y * size + x + 1] == c
                && modules[(y + 1) * size + x] == c
                && modules[(y + 1) * size + x + 1] == c
            {
                score += PENALTY_N2;
            }
        }
    }

    let dark = modules.iter().filter(|&&m| m).count() as u32;
    let total = (size * size) as u32;
    let percent = dark as f64 * 100.0 / total as f64;
    let k = ((percent - 50.0).abs() / 5.0).floor() as u32;
    score += k * PENALTY_N4;
    score
}

fn line_penalty(line: &[bool]) -> u32 {
    let mut score = 0u32;
    // N1: runs of >= 5 same-color modules.
    let mut run_len = 1usize;
    for i in 1..line.len() {
        if line[i] == line[i - 1] {
            run_len += 1;
        } else {
            if run_len >= 5 {
                score += PENALTY_N1 + (run_len as u32 - 5);
            }
            run_len = 1;
        }
    }
    if run_len >= 5 {
        score += PENALTY_N1 + (run_len as u32 - 5);
    }

    // N3: finder-like 1:1:3:1:1 pattern with 4 light modules on either side.
    const PATTERN_A: [bool; 11] = [
        true, false, true, true, true, false, true, false, false, false, false,
    ];
    const PATTERN_B: [bool; 11] = [
        false, false, false, false, true, false, true, true, true, false, true,
    ];
    if line.len() >= 11 {
        for start in 0..=line.len() - 11 {
            let window = &line[start..start + 11];
            if window == PATTERN_A || window == PATTERN_B {
                score += PENALTY_N3;
            }
        }
    }
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finder_cell(lx: usize, ly: usize) -> bool {
        let border = lx == 0 || lx == 6 || ly == 0 || ly == 6;
        let core = (2..=4).contains(&lx) && (2..=4).contains(&ly);
        border || core
    }

    fn assert_finder(qr: &QrMatrix, x0: usize, y0: usize) {
        for ly in 0..7 {
            for lx in 0..7 {
                assert_eq!(
                    qr.is_dark(x0 + lx, y0 + ly),
                    finder_cell(lx, ly),
                    "finder mismatch at ({}, {}) corner ({x0},{y0})",
                    lx,
                    ly
                );
            }
        }
    }

    fn assert_timing_and_align(qr: &QrMatrix) {
        let size = qr.size();
        for i in 8..=size - 9 {
            assert_eq!(qr.is_dark(i, 6), i % 2 == 0, "horizontal timing at {i}");
            assert_eq!(qr.is_dark(6, i), i % 2 == 0, "vertical timing at {i}");
        }
        // Dark module at (col 8, row 4*version+9).
        assert!(qr.is_dark(8, 4 * qr.version() as usize + 9));
        if qr.version() >= 2 {
            let c = size - 7;
            for dy in -2i32..=2 {
                for dx in -2i32..=2 {
                    let dist = dx.abs().max(dy.abs());
                    let x = (c as i32 + dx) as usize;
                    let y = (c as i32 + dy) as usize;
                    assert_eq!(qr.is_dark(x, y), dist != 1, "alignment at {dx},{dy}");
                }
            }
        }
    }

    fn read_format_bits(qr: &QrMatrix) -> u16 {
        let size = qr.size();
        let mut bits = 0u16;
        let positions: [(usize, usize); 15] = [
            (8, 0),
            (8, 1),
            (8, 2),
            (8, 3),
            (8, 4),
            (8, 5),
            (8, 7),
            (8, 8),
            (7, 8),
            (5, 8),
            (4, 8),
            (3, 8),
            (2, 8),
            (1, 8),
            (0, 8),
        ];
        for (i, &(x, y)) in positions.iter().enumerate() {
            if qr.is_dark(x, y) {
                bits |= 1 << i;
            }
        }
        // Cross-check the second copy too.
        let mut second = 0u16;
        for i in 0..8u32 {
            if qr.is_dark(size - 1 - i as usize, 8) {
                second |= 1 << i;
            }
        }
        for i in 8..15u32 {
            if qr.is_dark(8, size - 15 + i as usize) {
                second |= 1 << i;
            }
        }
        assert_eq!(bits, second, "both format copies must agree");
        bits
    }

    #[test]
    fn finder_timing_alignment_and_format_valid() {
        let qr = encode_qr("HELLO WORLD").unwrap();
        assert_eq!(qr.version(), 1);
        assert_eq!(qr.size(), 21);
        assert_finder(&qr, 0, 0);
        assert_finder(&qr, 14, 0);
        assert_finder(&qr, 0, 14);
        assert_timing_and_align(&qr);
        let fmt = read_format_bits(&qr);
        assert_eq!(fmt, format_word(qr.mask()));
        let unmasked = fmt ^ 0x5412;
        let ecc = (unmasked >> 13) & 0b11;
        let mask = ((unmasked >> 10) & 0b111) as u8;
        assert_eq!(ecc, 0, "ECC level M indicator must be 00");
        assert_eq!(mask, qr.mask());
        // Verify BCH remainder is zero.
        let mut rem = unmasked;
        for bit in (10u32..=14).rev() {
            if (rem >> bit) & 1 != 0 {
                rem ^= 0x537u16 << (bit - 10);
            }
        }
        assert_eq!(rem & 0x3FF, 0);
    }

    #[test]
    fn version_selection_boundaries() {
        let cases = [
            (0usize, 1u8, 21usize),
            (14, 1, 21),
            (15, 2, 25),
            (26, 2, 25),
            (27, 3, 29),
            (42, 3, 29),
            (43, 4, 33),
            (62, 4, 33),
            (63, 5, 37),
            (84, 5, 37),
            (85, 6, 41),
            (106, 6, 41),
        ];
        for (len, version, size) in cases {
            let payload = "a".repeat(len);
            let qr = encode_qr(&payload).unwrap();
            assert_eq!(qr.version(), version, "len {len}");
            assert_eq!(qr.size(), size, "len {len}");
            assert_timing_and_align(&qr);
        }
        let too_long = "a".repeat(107);
        assert_eq!(
            encode_qr(&too_long),
            Err(QrError::TooLong {
                len: 107,
                max_bytes: 106
            })
        );
    }

    #[test]
    fn reed_solomon_generator_and_codewords_are_valid() {
        // Generator polynomial must be monic and vanish at alpha^0..alpha^(n-1).
        for degree in [10usize, 16, 18, 24, 26] {
            let gen = rs_generator(degree);
            assert_eq!(gen.len(), degree + 1);
            assert_eq!(gen[0], 1);
            let mut root = 1u8;
            for _ in 0..degree {
                assert_eq!(eval_poly(&gen, root), 0, "generator root failed");
                root = gf_mul(root, 2);
            }
        }

        for (version, payload_len) in [(1u8, 14usize), (2, 26), (4, 62), (5, 84), (6, 106)] {
            let info = version_info(version);
            let payload = vec![0x5Au8; payload_len];
            let data = build_data_codewords(info, &payload);
            assert_eq!(data.len(), info.data_codewords);
            let codewords = encode_codewords(info, &data);
            let block_count: usize = info.blocks.iter().map(|(c, _)| c).sum();
            assert_eq!(
                codewords.len(),
                info.data_codewords + block_count * info.ecc_per_block
            );

            // De-interleave into blocks and verify every block is a valid RS codeword.
            let mut expected_sizes = Vec::new();
            for &(count, per) in info.blocks {
                for _ in 0..count {
                    expected_sizes.push(per);
                }
            }
            let max_data = expected_sizes.iter().copied().max().unwrap_or(0);
            let mut data_blocks: Vec<Vec<u8>> = expected_sizes
                .iter()
                .map(|&per| Vec::with_capacity(per))
                .collect();
            let mut cursor = 0usize;
            for i in 0..max_data {
                for (block_idx, block) in data_blocks.iter_mut().enumerate() {
                    if i < expected_sizes[block_idx] {
                        block.push(codewords[cursor]);
                        cursor += 1;
                    }
                }
            }
            let mut ecc_blocks: Vec<Vec<u8>> = vec![Vec::new(); block_count];
            for _ in 0..info.ecc_per_block {
                for block in &mut ecc_blocks {
                    block.push(codewords[cursor]);
                    cursor += 1;
                }
            }
            assert_eq!(cursor, codewords.len());

            for (idx, block) in data_blocks.iter().enumerate() {
                assert_eq!(block.len(), expected_sizes[idx], "block {idx} size");
                let mut codeword = block.clone();
                codeword.extend_from_slice(&ecc_blocks[idx]);
                let mut root = 1u8;
                for _ in 0..info.ecc_per_block {
                    assert_eq!(
                        eval_poly(&codeword, root),
                        0,
                        "syndrome non-zero v{version} block {idx}"
                    );
                    root = gf_mul(root, 2);
                }
            }
        }
    }

    fn eval_poly(bytes: &[u8], x: u8) -> u8 {
        let mut acc = 0u8;
        for &b in bytes {
            acc = gf_mul(acc, x) ^ b;
        }
        acc
    }

    #[test]
    fn typical_lan_pairing_url_encodes() {
        let url = "http://192.168.1.23:48620/?t=0123456789abcdef0123456789abcdef";
        assert_eq!(url.len(), 61);
        let a = encode_qr(url).unwrap();
        let b = encode_qr(url).unwrap();
        assert_eq!(a, b, "encoding must be deterministic");
        assert_eq!(a.version(), 4);
        assert_eq!(a.size(), 33);
        assert_timing_and_align(&a);
        assert_finder(&a, 0, 0);
        assert_finder(&a, 26, 0);
        assert_finder(&a, 0, 26);
        assert_eq!(read_format_bits(&a), format_word(a.mask()));
    }

    #[test]
    fn selects_lowest_penalty_mask() {
        let qr = encode_qr("http://10.0.0.5:48620/?t=abcdef").unwrap();
        let info = version_info(qr.version());
        let data = build_data_codewords(info, b"http://10.0.0.5:48620/?t=abcdef");
        let codewords = encode_codewords(info, &data);
        let base = build_base_grid(info, &codewords);
        let mut best_score = u32::MAX;
        let mut best_mask = 0u8;
        for mask in 0..8u8 {
            let mut candidate = base.clone();
            apply_mask(&mut candidate, mask);
            draw_format_bits(&mut candidate, format_word(mask));
            let score = penalty_score(&candidate);
            if score < best_score {
                best_score = score;
                best_mask = mask;
            }
        }
        assert_eq!(qr.mask(), best_mask);
    }

    #[test]
    fn empty_payload_still_produces_valid_v1_symbol() {
        let qr = encode_qr("").unwrap();
        assert_eq!(qr.version(), 1);
        assert_eq!(qr.size(), 21);
        assert_timing_and_align(&qr);
    }
}
