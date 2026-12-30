//! Q37(d) — Pure-Rust ISO/IEC 18004 QR Code Generator & Decoder (zero external crates).
//!
//! - Encoder: Byte-mode UTF-8 QR codes (Versions 1..=15, Level M error correction, up to 412 bytes)
//!   with exact GF(256) Reed-Solomon, alignment patterns, all 8 masks scored by runs, blocks, and balance,
//!   BCH(15,5) format bits, and BCH(18,6) version bits.
//! - Decoder: Local adaptive thresholding -> 1:1:3:1:1 finder pattern detection & geometric orientation ->
//!   bilinear/projective grid sampling -> BCH format decoding -> unmasking -> multi-block GF(256)
//!   Reed-Solomon error correction (Berlekamp-Massey + Chien + Forney) -> Numeric/Alphanumeric/Byte parser.

use aether_core::few::SortFew;
use crate::media::img::BgraImage;

// ---- GF(256) arithmetic (primitive polynomial x^8 + x^4 + x^3 + x^2 + 1 = 0x11D) ----

struct GfTables {
    exp: [u8; 512],
    log: [u8; 256],
}

fn gf() -> &'static GfTables {
    static T: std::sync::OnceLock<GfTables> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut x = 1u16;
        for i in 0..255usize {
            exp[i] = x as u8;
            log[x as usize] = i as u8;
            x <<= 1;
            if (x & 0x100) != 0 {
                x ^= 0x11D;
            }
        }
        for i in 255..512 {
            exp[i] = exp[i - 255];
        }
        GfTables { exp, log }
    })
}

#[inline]
fn gf_mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    let t = gf();
    t.exp[t.log[a as usize] as usize + t.log[b as usize] as usize]
}

#[inline]
fn gf_inv(a: u8) -> u8 {
    let t = gf();
    t.exp[255 - t.log[a as usize] as usize]
}

fn rs_generator(ec_len: usize) -> Vec<u8> {
    let t = gf();
    let mut poly = vec![1u8];
    for i in 0..ec_len {
        let root = t.exp[i];
        let mut next = vec![0u8; poly.len() + 1];
        for (j, &c) in poly.iter().enumerate() {
            next[j] ^= c;
            next[j + 1] ^= gf_mul(c, root);
        }
        poly = next;
    }
    poly
}

fn rs_remainder(data: &[u8], ec_len: usize) -> Vec<u8> {
    let gen = rs_generator(ec_len);
    let mut rem = vec![0u8; ec_len];
    for &b in data {
        let factor = b ^ rem[0];
        rem.copy_within(1.., 0);
        rem[ec_len - 1] = 0;
        for j in 0..ec_len {
            rem[j] ^= gf_mul(gen[j + 1], factor);
        }
    }
    rem
}

/// Correct up to `ec_len / 2` byte errors in `codeword` (`data || ec`) in-place via Berlekamp-Massey + Forney.
fn rs_correct(cw: &mut [u8], ec_len: usize) -> bool {
    let t = gf();
    let n = cw.len();
    let mut syn = vec![0u8; ec_len];
    let mut any_err = false;
    for (i, s) in syn.iter_mut().enumerate() {
        let x = t.exp[i];
        let mut acc = 0u8;
        for &c in cw.iter() {
            acc = gf_mul(acc, x) ^ c;
        }
        *s = acc;
        if acc != 0 {
            any_err = true;
        }
    }
    if !any_err {
        return true;
    }

    // Berlekamp-Massey for error locator polynomial Lambda(x)
    let mut c_poly = vec![1u8];
    let mut b_poly = vec![1u8];
    let mut l = 0usize;
    let mut m = 1usize;
    let mut b_disc = 1u8;
    for r in 0..ec_len {
        let mut d = syn[r];
        for i in 1..=l {
            if i < c_poly.len() {
                d ^= gf_mul(c_poly[i], syn[r - i]);
            }
        }
        if d == 0 {
            m += 1;
        } else {
            let old_c = c_poly.clone();
            let scale = gf_mul(d, gf_inv(b_disc));
            let need = b_poly.len() + m;
            if c_poly.len() < need {
                c_poly.resize(need, 0);
            }
            for (i, &bv) in b_poly.iter().enumerate() {
                c_poly[i + m] ^= gf_mul(scale, bv);
            }
            if 2 * l <= r {
                l = r + 1 - l;
                b_poly = old_c;
                b_disc = d;
                m = 1;
            } else {
                m += 1;
            }
        }
    }
    if l == 0 || l > ec_len / 2 {
        return false;
    }

    // Chien search for error positions
    let mut err_pos = Vec::with_capacity(l);
    let mut x_inv_list = Vec::with_capacity(l);
    for pos in 0..n {
        let x_inv = t.exp[(255 - (n - 1 - pos) % 255) % 255];
        let mut val = 0u8;
        let mut xp = 1u8;
        for &coeff in &c_poly {
            val ^= gf_mul(coeff, xp);
            xp = gf_mul(xp, x_inv);
        }
        if val == 0 {
            err_pos.push(pos);
            x_inv_list.push(x_inv);
        }
    }
    if err_pos.len() != l {
        return false;
    }

    // Error evaluator polynomial Omega(x) = (S(x) * Lambda(x)) mod x^ec_len
    let mut omega = vec![0u8; ec_len];
    for i in 0..ec_len {
        let mut acc = 0u8;
        for j in 0..c_poly.len().min(i + 1) {
            acc ^= gf_mul(c_poly[j], syn[i - j]);
        }
        omega[i] = acc;
    }

    // Forney algorithm: e_k = X_k * Omega(X_k^-1) / Lambda'(X_k^-1)
    for (&pos, &xi) in err_pos.iter().zip(x_inv_list.iter()) {
        let mut num = 0u8;
        let mut xp = 1u8;
        for &ov in &omega {
            num ^= gf_mul(ov, xp);
            xp = gf_mul(xp, xi);
        }
        // Formal derivative in GF(2^m): odd powers only
        let mut den = 0u8;
        let xi2 = gf_mul(xi, xi);
        let mut xp = 1u8;
        let mut idx = 1usize;
        while idx < c_poly.len() {
            den ^= gf_mul(c_poly[idx], xp);
            xp = gf_mul(xp, xi2);
            idx += 2;
        }
        if den == 0 {
            return false;
        }
        // The roots begin at alpha^0, so the place of the error is a factor.
        let mag = gf_mul(gf_mul(num, gf_inv(den)), gf_inv(xi));
        cw[pos] ^= mag;
    }

    // Re-verify syndromes are all zero
    for i in 0..ec_len {
        let x = t.exp[i];
        let mut acc = 0u8;
        for &c in cw.iter() {
            acc = gf_mul(acc, x) ^ c;
        }
        if acc != 0 {
            return false;
        }
    }
    true
}

// ---- QR Version & EC tables (ISO/IEC 18004) ----

/// `(ec_per_block, g1_blocks, g1_data, g2_blocks, g2_data)` for Versions 1..=15 across EC levels:
/// 0=L, 1=M, 2=Q, 3=H.
#[derive(Clone, Copy)]
struct EcSpec {
    ec_per_block: usize,
    g1_blocks: usize,
    g1_data: usize,
    g2_blocks: usize,
    g2_data: usize,
}

impl EcSpec {
    fn total_data(self) -> usize {
        self.g1_blocks * self.g1_data + self.g2_blocks * self.g2_data
    }
    fn total_codewords(self) -> usize {
        self.total_data() + (self.g1_blocks + self.g2_blocks) * self.ec_per_block
    }
}

const fn e(ec: usize, b1: usize, d1: usize, b2: usize, d2: usize) -> EcSpec {
    EcSpec { ec_per_block: ec, g1_blocks: b1, g1_data: d1, g2_blocks: b2, g2_data: d2 }
}

// Index: [version - 1][ecl] where ecl: 0=L, 1=M, 2=Q, 3=H
const EC_TABLE: [[EcSpec; 4]; 15] = [
    [e(7, 1, 19, 0, 0), e(10, 1, 16, 0, 0), e(13, 1, 13, 0, 0), e(17, 1, 9, 0, 0)], // V1
    [e(10, 1, 34, 0, 0), e(16, 1, 28, 0, 0), e(22, 1, 22, 0, 0), e(28, 1, 16, 0, 0)], // V2
    [e(15, 1, 55, 0, 0), e(26, 1, 44, 0, 0), e(18, 2, 17, 0, 0), e(22, 2, 13, 0, 0)], // V3
    [e(20, 1, 80, 0, 0), e(18, 2, 32, 0, 0), e(26, 2, 24, 0, 0), e(16, 4, 9, 0, 0)], // V4
    [e(26, 1, 108, 0, 0), e(24, 2, 43, 0, 0), e(18, 2, 15, 2, 16), e(22, 2, 11, 2, 12)], // V5
    [e(18, 2, 68, 0, 0), e(16, 4, 27, 0, 0), e(24, 4, 19, 0, 0), e(28, 4, 15, 0, 0)], // V6
    [e(20, 2, 78, 0, 0), e(18, 4, 31, 0, 0), e(18, 2, 14, 4, 15), e(26, 4, 13, 1, 14)], // V7
    [e(24, 2, 97, 0, 0), e(22, 2, 38, 2, 39), e(22, 4, 18, 2, 19), e(26, 4, 14, 2, 15)], // V8
    [e(30, 2, 116, 0, 0), e(22, 3, 36, 2, 37), e(20, 4, 16, 4, 17), e(24, 4, 12, 4, 13)], // V9
    [e(18, 2, 68, 2, 69), e(26, 4, 43, 1, 44), e(24, 6, 19, 2, 20), e(28, 6, 15, 2, 16)], // V10
    [e(20, 4, 81, 0, 0), e(30, 1, 50, 4, 51), e(28, 4, 22, 4, 23), e(24, 3, 12, 8, 13)], // V11
    [e(24, 2, 92, 2, 93), e(22, 6, 36, 2, 37), e(26, 4, 20, 6, 21), e(28, 7, 14, 4, 15)], // V12
    [e(26, 4, 107, 0, 0), e(22, 8, 37, 1, 38), e(24, 8, 20, 4, 21), e(22, 12, 11, 4, 12)], // V13
    [e(30, 3, 115, 1, 116), e(24, 4, 40, 5, 41), e(20, 11, 16, 5, 17), e(24, 11, 12, 5, 13)], // V14
    [e(22, 5, 87, 1, 88), e(24, 5, 41, 5, 42), e(30, 5, 24, 7, 25), e(24, 11, 12, 7, 13)], // V15
];

const ALIGN_CENTERS: [&[usize]; 15] = [
    &[],
    &[6, 18],
    &[6, 22],
    &[6, 26],
    &[6, 30],
    &[6, 34],
    &[6, 22, 38],
    &[6, 24, 42],
    &[6, 26, 46],
    &[6, 28, 50],
    &[6, 30, 54],
    &[6, 32, 58],
    &[6, 34, 62],
    &[6, 26, 46, 66],
    &[6, 26, 48, 70],
];

/// Format bit code for `(ecl_bits, mask)` where `ecl_bits`: L=1, M=0, Q=3, H=2.
fn format_bits(ecl_bits: u32, mask: u32) -> u32 {
    let data = ((ecl_bits & 3) << 3) | (mask & 7);
    let mut rem = data << 10;
    for i in (10..=14).rev() {
        if ((rem >> i) & 1) != 0 {
            rem ^= 0x537 << (i - 10);
        }
    }
    ((data << 10) | rem) ^ 0x5412
}

fn version_bits(ver: usize) -> u32 {
    let mut rem = (ver as u32) << 12;
    for i in (12..=17).rev() {
        if ((rem >> i) & 1) != 0 {
            rem ^= 0x1F25 << (i - 12);
        }
    }
    ((ver as u32) << 12) | rem
}

fn mask_bit(mask: u32, r: usize, c: usize) -> bool {
    match mask {
        0 => (r + c) % 2 == 0,
        1 => r % 2 == 0,
        2 => c % 3 == 0,
        3 => (r + c) % 3 == 0,
        4 => (r / 2 + c / 3) % 2 == 0,
        5 => ((r * c) % 2) + ((r * c) % 3) == 0,
        6 => (((r * c) % 2) + ((r * c) % 3)) % 2 == 0,
        _ => (((r + c) % 2) + ((r * c) % 3)) % 2 == 0,
    }
}

/// Build the boolean function-pattern mask (`true` = reserved function module, `false` = data module).
fn function_mask(ver: usize) -> Vec<bool> {
    let n = 17 + 4 * ver;
    let mut func = vec![false; n * n];
    let mark_rect = |func: &mut [bool], r0: usize, c0: usize, h: usize, w: usize| {
        for r in r0..(r0 + h).min(n) {
            for c in c0..(c0 + w).min(n) {
                func[r * n + c] = true;
            }
        }
    };
    // 3 finder patterns + separators + format strips
    mark_rect(&mut func, 0, 0, 9, 9);
    mark_rect(&mut func, 0, n - 8, 9, 8);
    mark_rect(&mut func, n - 8, 0, 8, 9);
    // Timing patterns
    for i in 0..n {
        func[6 * n + i] = true;
        func[i * n + 6] = true;
    }
    // Alignment patterns
    let centers = ALIGN_CENTERS[ver - 1];
    for &cr in centers {
        for &cc in centers {
            let near_tl = cr <= 8 && cc <= 8;
            let near_tr = cr <= 8 && cc >= n - 9;
            let near_bl = cr >= n - 9 && cc <= 8;
            if !near_tl && !near_tr && !near_bl {
                mark_rect(&mut func, cr - 2, cc - 2, 5, 5);
            }
        }
    }
    // Version information blocks (V >= 7)
    if ver >= 7 {
        mark_rect(&mut func, 0, n - 11, 6, 3);
        mark_rect(&mut func, n - 11, 0, 3, 6);
    }
    func
}

#[derive(Clone, Debug)]
pub struct QrMatrix {
    pub version: usize,
    pub size: usize,
    pub modules: Vec<bool>,
}

impl QrMatrix {
    /// Render QR matrix to a crisp white-bordered BGRA image (`quiet = 4` modules on each side).
    pub fn render_bgra(&self, module_px: u32) -> BgraImage {
        let m = module_px.clamp(2, 24) as usize;
        let quiet = 4usize;
        let dim = (self.size + quiet * 2) * m;
        let mut px = vec![0xFFFF_FFFFu32; dim * dim];
        for r in 0..self.size {
            for c in 0..self.size {
                if self.modules[r * self.size + c] {
                    let y0 = (r + quiet) * m;
                    let x0 = (c + quiet) * m;
                    for dy in 0..m {
                        let row = (y0 + dy) * dim + x0;
                        for dx in 0..m {
                            px[row + dx] = 0xFF11_1318;
                        }
                    }
                }
            }
        }
        BgraImage { px, w: dim as u32, h: dim as u32 }
    }
}

/// Format a standard Wi-Fi QR payload (`WIFI:T:WPA;S:...;P:...;;`).
pub fn wifi_payload(ssid: &str, password: &str, open: bool) -> String {
    let esc = |s: &str| {
        s.replace('\\', r"\\")
            .replace(';', r"\;")
            .replace(',', r"\,")
            .replace(':', r"\:")
            .replace('"', "\\\"")
    };
    if open || password.is_empty() {
        format!("WIFI:T:nopass;S:{};;", esc(ssid))
    } else {
        format!("WIFI:T:WPA;S:{};P:{};;", esc(ssid), esc(password))
    }
}

/// Encode UTF-8 text into a Level-M QR Code (Versions 1..=15, up to 412 bytes).
pub fn encode_qr(text: &str) -> Result<QrMatrix, String> {
    let data = text.as_bytes();
    if data.is_empty() {
        return Err("Write a text or a link first".into());
    }
    // Choose smallest version at Level M (index 1) that fits byte-mode payload + header.
    let mut chosen = None;
    for ver in 1..=15usize {
        let spec = EC_TABLE[ver - 1][1];
        let count_bits = if ver < 10 { 8 } else { 16 };
        let needed_bits = 4 + count_bits + data.len() * 8;
        if needed_bits <= spec.total_data() * 8 {
            chosen = Some((ver, spec, count_bits));
            break;
        }
    }
    let Some((ver, spec, count_bits)) = chosen else {
        return Err("The text is too long for a QR code. About 400 letters fit".into());
    };

    // Build bit stream: 0100 (byte mode) + length + bytes + terminator + pad bytes
    let cap_bits = spec.total_data() * 8;
    let mut bits: Vec<bool> = Vec::with_capacity(cap_bits);
    let push_bits = |bits: &mut Vec<bool>, val: usize, len: usize| {
        for i in (0..len).rev() {
            bits.push(((val >> i) & 1) != 0);
        }
    };
    push_bits(&mut bits, 0b0100, 4);
    push_bits(&mut bits, data.len(), count_bits);
    for &b in data {
        push_bits(&mut bits, b as usize, 8);
    }
    let term = (cap_bits - bits.len()).min(4);
    push_bits(&mut bits, 0, term);
    while bits.len() % 8 != 0 {
        bits.push(false);
    }
    let mut cw = Vec::with_capacity(spec.total_data());
    for chunk in bits.chunks_exact(8) {
        let mut b = 0u8;
        for &bit in chunk {
            b = (b << 1) | u8::from(bit);
        }
        cw.push(b);
    }
    let pad = [0xECu8, 0x11u8];
    let mut pi = 0;
    while cw.len() < spec.total_data() {
        cw.push(pad[pi & 1]);
        pi += 1;
    }

    // Split into blocks, compute RS EC bytes, and interleave
    let mut data_blocks: Vec<Vec<u8>> = Vec::new();
    let mut ec_blocks: Vec<Vec<u8>> = Vec::new();
    let mut pos = 0usize;
    for _ in 0..spec.g1_blocks {
        let blk = cw[pos..pos + spec.g1_data].to_vec();
        ec_blocks.push(rs_remainder(&blk, spec.ec_per_block));
        data_blocks.push(blk);
        pos += spec.g1_data;
    }
    for _ in 0..spec.g2_blocks {
        let blk = cw[pos..pos + spec.g2_data].to_vec();
        ec_blocks.push(rs_remainder(&blk, spec.ec_per_block));
        data_blocks.push(blk);
        pos += spec.g2_data;
    }

    let mut interleaved = Vec::with_capacity(spec.total_codewords());
    let max_d = spec.g1_data.max(spec.g2_data);
    for i in 0..max_d {
        for blk in &data_blocks {
            if i < blk.len() {
                interleaved.push(blk[i]);
            }
        }
    }
    for i in 0..spec.ec_per_block {
        for ec in &ec_blocks {
            interleaved.push(ec[i]);
        }
    }

    let n = 17 + 4 * ver;
    let func = function_mask(ver);
    let mut base = vec![false; n * n];

    // Draw 3 finder patterns
    let draw_finder = |base: &mut [bool], r0: usize, c0: usize| {
        for r in 0..7 {
            for c in 0..7 {
                let dark = r == 0 || r == 6 || c == 0 || c == 6 || (2..=4).contains(&r) && (2..=4).contains(&c);
                base[(r0 + r) * n + (c0 + c)] = dark;
            }
        }
    };
    draw_finder(&mut base, 0, 0);
    draw_finder(&mut base, 0, n - 7);
    draw_finder(&mut base, n - 7, 0);

    // Timing patterns
    for i in 8..(n - 8) {
        let dark = i % 2 == 0;
        base[6 * n + i] = dark;
        base[i * n + 6] = dark;
    }
    // Dark module
    base[(4 * ver + 9) * n + 8] = true;

    // Alignment patterns
    let centers = ALIGN_CENTERS[ver - 1];
    for &cr in centers {
        for &cc in centers {
            let near_tl = cr <= 8 && cc <= 8;
            let near_tr = cr <= 8 && cc >= n - 9;
            let near_bl = cr >= n - 9 && cc <= 8;
            if !near_tl && !near_tr && !near_bl {
                for dr in 0..5usize {
                    for dc in 0..5usize {
                        let dark = dr == 0 || dr == 4 || dc == 0 || dc == 4 || (dr == 2 && dc == 2);
                        base[(cr - 2 + dr) * n + (cc - 2 + dc)] = dark;
                    }
                }
            }
        }
    }

    // Version bits (V >= 7)
    if ver >= 7 {
        let vb = version_bits(ver);
        for i in 0..18usize {
            let dark = ((vb >> i) & 1) != 0;
            let r = i / 3;
            let c = n - 11 + (i % 3);
            base[r * n + c] = dark;
            base[c * n + r] = dark;
        }
    }

    // Place data bits in upward/downward 2-column zig-zag
    let mut bit_idx = 0usize;
    let total_bits = interleaved.len() * 8;
    let mut col = n as isize - 1;
    let mut upward = true;
    while col >= 0 {
        if col == 6 {
            col -= 1;
        }
        for step in 0..n {
            let r = if upward { n - 1 - step } else { step };
            for dc in 0..2isize {
                let c = (col - dc) as usize;
                if !func[r * n + c] {
                    let dark = if bit_idx < total_bits {
                        ((interleaved[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1) != 0
                    } else {
                        false
                    };
                    base[r * n + c] = dark;
                    bit_idx += 1;
                }
            }
        }
        upward = !upward;
        col -= 2;
    }

    // Try all 8 masks and pick the lowest penalty score
    let mut best_modules = Vec::new();
    let mut best_score = u32::MAX;
    for mask in 0..8u32 {
        let mut cand = base.clone();
        for r in 0..n {
            for c in 0..n {
                if !func[r * n + c] && mask_bit(mask, r, c) {
                    cand[r * n + c] = !cand[r * n + c];
                }
            }
        }
        write_format_bits(&mut cand, n, format_bits(0, mask)); // M = ecl_bits 0
        let sc = mask_penalty(&cand, n);
        if sc < best_score {
            best_score = sc;
            best_modules = cand;
        }
    }

    Ok(QrMatrix { version: ver, size: n, modules: best_modules })
}

fn write_format_bits(m: &mut [bool], n: usize, bits: u32) {
    let b = |i: usize| ((bits >> i) & 1) != 0;
    // Around top-left finder
    for i in 0..=5 {
        m[8 * n + i] = b(14 - i);
    }
    m[8 * n + 7] = b(8);
    m[8 * n + 8] = b(7);
    m[7 * n + 8] = b(6);
    for i in 0..=5 {
        m[(5 - i) * n + 8] = b(5 - i);
    }
    // Split across bottom-left and top-right
    for i in 0..7 {
        m[(n - 1 - i) * n + 8] = b(14 - i);
    }
    for i in 0..8 {
        m[8 * n + (n - 8 + i)] = b(7 - i);
    }
    m[(n - 8) * n + 8] = true; // dark module
}

fn mask_penalty(m: &[bool], n: usize) -> u32 {
    let mut pen = 0u32;
    // Rule 1: 5+ adjacent same-color modules in rows/cols
    for r in 0..n {
        let mut run = 1u32;
        for c in 1..n {
            if m[r * n + c] == m[r * n + c - 1] {
                run += 1;
                if run == 5 {
                    pen += 3;
                } else if run > 5 {
                    pen += 1;
                }
            } else {
                run = 1;
            }
        }
    }
    for c in 0..n {
        let mut run = 1u32;
        for r in 1..n {
            if m[r * n + c] == m[(r - 1) * n + c] {
                run += 1;
                if run == 5 {
                    pen += 3;
                } else if run > 5 {
                    pen += 1;
                }
            } else {
                run = 1;
            }
        }
    }
    // Rule 2: 2x2 same-color blocks
    for r in 0..n - 1 {
        for c in 0..n - 1 {
            let v = m[r * n + c];
            if m[r * n + c + 1] == v && m[(r + 1) * n + c] == v && m[(r + 1) * n + c + 1] == v {
                pen += 3;
            }
        }
    }
    // Rule 4: dark ratio balance
    let dark = m.iter().filter(|&&x| x).count();
    let pct = (dark * 100) / (n * n);
    let diff = pct.abs_diff(50) / 5;
    pen += (diff as u32) * 10;
    pen
}

// ---- Pure-Rust QR Decoder ----

#[derive(Clone, Copy, Debug)]
struct Finder {
    x: f64,
    y: f64,
    module_px: f64,
    count: usize,
}

fn binarize_adaptive(img: &BgraImage) -> Vec<bool> {
    let (w, h) = (img.w as usize, img.h as usize);
    let mut gray = vec![0u32; w * h];
    for (i, &p) in img.px.iter().take(w * h).enumerate() {
        let b = p & 0xFF;
        let g = (p >> 8) & 0xFF;
        let r = (p >> 16) & 0xFF;
        gray[i] = (r * 77 + g * 150 + b * 29) >> 8;
    }
    // Integral image for fast O(1) local mean
    let stride = w + 1;
    let mut integ = vec![0u64; stride * (h + 1)];
    for y in 0..h {
        let mut row_sum = 0u64;
        for x in 0..w {
            row_sum += gray[y * w + x] as u64;
            integ[(y + 1) * stride + (x + 1)] = integ[y * stride + (x + 1)] + row_sum;
        }
    }
    // Wide enough to see light around the squares of a code that fills the picture.
    let rad = (w.min(h) / 8).max(8);
    let mut dark = vec![false; w * h];
    for y in 0..h {
        let y0 = y.saturating_sub(rad);
        let y1 = (y + rad + 1).min(h);
        for x in 0..w {
            let x0 = x.saturating_sub(rad);
            let x1 = (x + rad + 1).min(w);
            let sum = integ[y1 * stride + x1] + integ[y0 * stride + x0]
                - integ[y0 * stride + x1]
                - integ[y1 * stride + x0];
            let area = ((x1 - x0) * (y1 - y0)) as u64;
            let mean = (sum / area.max(1)) as u32;
            dark[y * w + x] = (gray[y * w + x] * 100) < (mean * 90);
        }
    }
    dark
}

fn ratio_ok(s: &[usize; 5]) -> bool {
    let total: usize = s.iter().sum();
    if total < 7 {
        return false;
    }
    let unit = total as f64 / 7.0;
    let tol = unit * 0.65;
    (s[0] as f64 - unit).abs() <= tol
        && (s[1] as f64 - unit).abs() <= tol
        && (s[2] as f64 - 3.0 * unit).abs() <= tol * 2.0
        && (s[3] as f64 - unit).abs() <= tol
        && (s[4] as f64 - unit).abs() <= tol
}

fn cross_check_vertical(bin: &[bool], w: usize, h: usize, cy: usize, cx: usize, max_center: usize) -> Option<(f64, f64)> {
    let mut s = [0usize; 5];
    let mut y = cy as isize;
    while y >= 0 && bin[y as usize * w + cx] {
        s[2] += 1;
        y -= 1;
    }
    if y < 0 || s[2] > max_center * 2 {
        return None;
    }
    while y >= 0 && !bin[y as usize * w + cx] {
        s[1] += 1;
        y -= 1;
    }
    if y < 0 {
        return None;
    }
    while y >= 0 && bin[y as usize * w + cx] {
        s[0] += 1;
        y -= 1;
    }
    y = cy as isize + 1;
    while (y as usize) < h && bin[y as usize * w + cx] {
        s[2] += 1;
        y += 1;
    }
    if (y as usize) >= h {
        return None;
    }
    while (y as usize) < h && !bin[y as usize * w + cx] {
        s[3] += 1;
        y += 1;
    }
    if (y as usize) >= h {
        return None;
    }
    while (y as usize) < h && bin[y as usize * w + cx] {
        s[4] += 1;
        y += 1;
    }
    if !ratio_ok(&s) {
        return None;
    }
    let total: usize = s.iter().sum();
    let center_y = y as f64 - s[4] as f64 - s[3] as f64 - s[2] as f64 * 0.5;
    Some((center_y, total as f64 / 7.0))
}

fn find_finders(bin: &[bool], w: usize, h: usize) -> Vec<Finder> {
    let mut out: Vec<Finder> = Vec::new();
    let step = (h / 320).max(1);
    for y in (0..h).step_by(step) {
        let mut s = [0usize; 5];
        let mut state = 0usize;
        for x in 0..w {
            let d = bin[y * w + x];
            if d {
                if (state & 1) == 1 {
                    state += 1;
                }
                s[state] += 1;
            } else if (state & 1) == 0 {
                if state == 4 {
                    if ratio_ok(&s) {
                        let total: usize = s.iter().sum();
                        let cx = x as f64 - s[4] as f64 - s[3] as f64 - s[2] as f64 * 0.5;
                        let cxi = (cx as usize).min(w - 1);
                        if let Some((cy, vm)) = cross_check_vertical(bin, w, h, y, cxi, s[2]) {
                            let mod_px = ((total as f64 / 7.0) + vm) * 0.5;
                            let merged = out.iter_mut().find(|f| {
                                (f.x - cx).abs() <= mod_px * 2.5
                                    && (f.y - cy).abs() <= mod_px * 2.5
                                    && (f.module_px - mod_px).abs() <= mod_px * 0.5
                            });
                            if let Some(f) = merged {
                                let k = f.count as f64;
                                f.x = (f.x * k + cx) / (k + 1.0);
                                f.y = (f.y * k + cy) / (k + 1.0);
                                f.module_px = (f.module_px * k + mod_px) / (k + 1.0);
                                f.count += 1;
                            } else {
                                out.push(Finder { x: cx, y: cy, module_px: mod_px, count: 1 });
                            }
                        }
                    }
                    s = [s[2], s[3], s[4], 1, 0];
                    state = 3;
                } else {
                    state += 1;
                    s[state] += 1;
                }
            } else {
                s[state] += 1;
            }
        }
    }
    out.sort_few_by(|a, b| b.count.cmp(&a.count));
    out
}

fn order_finders(a: Finder, b: Finder, c: Finder) -> (Finder, Finder, Finder) {
    let dist2 = |p: Finder, q: Finder| (p.x - q.x).powi(2) + (p.y - q.y).powi(2);
    let dab = dist2(a, b);
    let dbc = dist2(b, c);
    let dca = dist2(c, a);
    // The vertex opposite the longest side (hypotenuse) is Top-Left.
    let (tl, p1, p2) = if dab >= dbc && dab >= dca {
        (c, a, b)
    } else if dbc >= dab && dbc >= dca {
        (a, b, c)
    } else {
        (b, a, c)
    };
    // Cross product determines which of (p1, p2) is Top-Right vs Bottom-Left.
    // In screen coordinates (y down): (TR - TL) x (BL - TL) > 0.
    let cross = (p1.x - tl.x) * (p2.y - tl.y) - (p1.y - tl.y) * (p2.x - tl.x);
    if cross >= 0.0 {
        (tl, p1, p2) // (TL, TR, BL)
    } else {
        (tl, p2, p1)
    }
}

fn decode_format(raw: u32) -> Option<(usize, u32)> {
    // Match against all 32 valid format codes (4 EC levels x 8 masks) allowing up to 3 bit errors.
    let mut best = None;
    let mut best_dist = 4u32;
    for ecl_bits in 0..4u32 {
        for mask in 0..8u32 {
            let target = format_bits(ecl_bits, mask);
            let dist = (raw ^ target).count_ones();
            if dist < best_dist {
                best_dist = dist;
                // Map ecl_bits (L=1, M=0, Q=3, H=2) -> table index (L=0, M=1, Q=2, H=3)
                let ecl_idx = match ecl_bits {
                    1 => 0,
                    0 => 1,
                    3 => 2,
                    _ => 3,
                };
                best = Some((ecl_idx, mask));
            }
        }
    }
    best
}

fn read_format_from_grid(grid: &[bool], n: usize) -> Option<(usize, u32)> {
    let mut f1 = 0u32;
    let coords1 = [
        (8, 0), (8, 1), (8, 2), (8, 3), (8, 4), (8, 5), (8, 7), (8, 8),
        (7, 8), (5, 8), (4, 8), (3, 8), (2, 8), (1, 8), (0, 8),
    ];
    for &(r, c) in &coords1 {
        f1 = (f1 << 1) | u32::from(grid[r * n + c]);
    }
    let mut f2 = 0u32;
    let coords2 = [
        (n - 1, 8), (n - 2, 8), (n - 3, 8), (n - 4, 8), (n - 5, 8), (n - 6, 8), (n - 7, 8),
        (8, n - 8), (8, n - 7), (8, n - 6), (8, n - 5), (8, n - 4), (8, n - 3), (8, n - 2), (8, n - 1),
    ];
    for &(r, c) in &coords2 {
        f2 = (f2 << 1) | u32::from(grid[r * n + c]);
    }
    decode_format(f1).or_else(|| decode_format(f2))
}

fn decode_grid(grid: &[bool], ver: usize) -> Option<String> {
    let n = 17 + 4 * ver;
    let (ecl_idx, mask) = read_format_from_grid(grid, n)?;
    let spec = EC_TABLE[ver - 1][ecl_idx];
    let func = function_mask(ver);

    let mut raw_bits: Vec<bool> = Vec::with_capacity(spec.total_codewords() * 8);
    let mut col = n as isize - 1;
    let mut upward = true;
    while col >= 0 {
        if col == 6 {
            col -= 1;
        }
        for step in 0..n {
            let r = if upward { n - 1 - step } else { step };
            for dc in 0..2isize {
                let c = (col - dc) as usize;
                if !func[r * n + c] {
                    let mut v = grid[r * n + c];
                    if mask_bit(mask, r, c) {
                        v = !v;
                    }
                    raw_bits.push(v);
                }
            }
        }
        upward = !upward;
        col -= 2;
    }

    let total_cw = spec.total_codewords();
    if raw_bits.len() < total_cw * 8 {
        return None;
    }
    let mut interleaved = Vec::with_capacity(total_cw);
    for i in 0..total_cw {
        let mut b = 0u8;
        for j in 0..8 {
            b = (b << 1) | u8::from(raw_bits[i * 8 + j]);
        }
        interleaved.push(b);
    }

    // De-interleave into blocks
    let num_blocks = spec.g1_blocks + spec.g2_blocks;
    let mut blocks: Vec<Vec<u8>> = Vec::with_capacity(num_blocks);
    for _ in 0..spec.g1_blocks {
        blocks.push(vec![0u8; spec.g1_data + spec.ec_per_block]);
    }
    for _ in 0..spec.g2_blocks {
        blocks.push(vec![0u8; spec.g2_data + spec.ec_per_block]);
    }
    let max_d = spec.g1_data.max(spec.g2_data);
    let mut pos = 0usize;
    for i in 0..max_d {
        for (bi, blk) in blocks.iter_mut().enumerate() {
            let dlen = if bi < spec.g1_blocks { spec.g1_data } else { spec.g2_data };
            if i < dlen {
                blk[i] = interleaved[pos];
                pos += 1;
            }
        }
    }
    for i in 0..spec.ec_per_block {
        for (bi, blk) in blocks.iter_mut().enumerate() {
            let dlen = if bi < spec.g1_blocks { spec.g1_data } else { spec.g2_data };
            blk[dlen + i] = interleaved[pos];
            pos += 1;
        }
    }

    // Reed-Solomon error correction per block
    let mut data_bytes = Vec::with_capacity(spec.total_data());
    for (bi, blk) in blocks.iter_mut().enumerate() {
        if !rs_correct(blk, spec.ec_per_block) {
            return None;
        }
        let dlen = if bi < spec.g1_blocks { spec.g1_data } else { spec.g2_data };
        data_bytes.extend_from_slice(&blk[..dlen]);
    }

    parse_data_bitstream(&data_bytes, ver)
}

fn parse_data_bitstream(bytes: &[u8], ver: usize) -> Option<String> {
    let mut bit_pos = 0usize;
    let total_bits = bytes.len() * 8;
    let read = |pos: &mut usize, count: usize| -> Option<usize> {
        if *pos + count > total_bits {
            return None;
        }
        let mut v = 0usize;
        for _ in 0..count {
            let b = (bytes[*pos / 8] >> (7 - (*pos % 8))) & 1;
            v = (v << 1) | (b as usize);
            *pos += 1;
        }
        Some(v)
    };

    const ALNUM: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
    let mut out_bytes: Vec<u8> = Vec::new();
    while bit_pos + 4 <= total_bits {
        let mode = read(&mut bit_pos, 4)?;
        match mode {
            0b0000 => break, // Terminator
            0b0001 => {
                // Numeric
                let len_bits = if ver < 10 { 10 } else { 12 };
                let mut rem = read(&mut bit_pos, len_bits)?;
                while rem >= 3 {
                    let v = read(&mut bit_pos, 10)?;
                    out_bytes.extend_from_slice(format!("{v:03}").as_bytes());
                    rem -= 3;
                }
                if rem == 2 {
                    let v = read(&mut bit_pos, 7)?;
                    out_bytes.extend_from_slice(format!("{v:02}").as_bytes());
                } else if rem == 1 {
                    let v = read(&mut bit_pos, 4)?;
                    out_bytes.extend_from_slice(format!("{v}").as_bytes());
                }
            }
            0b0010 => {
                // Alphanumeric
                let len_bits = if ver < 10 { 9 } else { 11 };
                let mut rem = read(&mut bit_pos, len_bits)?;
                while rem >= 2 {
                    let v = read(&mut bit_pos, 11)?;
                    out_bytes.push(*ALNUM.get(v / 45)?);
                    out_bytes.push(*ALNUM.get(v % 45)?);
                    rem -= 2;
                }
                if rem == 1 {
                    let v = read(&mut bit_pos, 6)?;
                    out_bytes.push(*ALNUM.get(v)?);
                }
            }
            0b0100 => {
                // Byte mode
                let len_bits = if ver < 10 { 8 } else { 16 };
                let count = read(&mut bit_pos, len_bits)?;
                for _ in 0..count {
                    out_bytes.push(read(&mut bit_pos, 8)? as u8);
                }
            }
            0b0111 => {
                // ECI header: skip assignment number
                let first = read(&mut bit_pos, 8)?;
                if (first & 0x80) != 0 {
                    let _ = read(&mut bit_pos, 8)?;
                    if (first & 0x40) != 0 {
                        let _ = read(&mut bit_pos, 8)?;
                    }
                }
            }
            _ => return None,
        }
    }
    if out_bytes.is_empty() {
        return None;
    }
    Some(String::from_utf8_lossy(&out_bytes).into_owned())
}

/// Decode a QR code from any BGRA image (file, clipboard, or screen capture), also light on dark as in dark designs.
pub fn decode_qr(img: &BgraImage) -> Result<String, String> {
    decode_once(img).or_else(|e| {
        let other = BgraImage { px: img.px.iter().map(|p| p ^ 0x00FF_FFFF).collect(), w: img.w, h: img.h };
        decode_once(&other).map_err(|_| e)
    })
}

fn decode_once(img: &BgraImage) -> Result<String, String> {
    if img.w < 21 || img.h < 21 {
        return Err("The picture is too small".into());
    }
    let bin = binarize_adaptive(img);
    let finders = find_finders(&bin, img.w as usize, img.h as usize);
    if finders.len() < 3 {
        return Err("No QR code was found in this picture".into());
    }

    let (w, h) = (img.w as usize, img.h as usize);
    let top_n = finders.len().min(8);
    // Try combinations of strongest 3 finder patterns
    for i in 0..top_n {
        for j in (i + 1)..top_n {
            for k in (j + 1)..top_n {
                let (tl, tr, bl) = order_finders(finders[i], finders[j], finders[k]);
                let d_x = ((tr.x - tl.x).powi(2) + (tr.y - tl.y).powi(2)).sqrt();
                let d_y = ((bl.x - tl.x).powi(2) + (bl.y - tl.y).powi(2)).sqrt();
                if d_x < 14.0 || d_y < 14.0 {
                    continue;
                }
                let ratio = (d_x / d_y).max(d_y / d_x);
                if ratio > 1.35 {
                    continue;
                }
                let est_mod = (tl.module_px + tr.module_px + bl.module_px) / 3.0;
                if est_mod < 0.8 {
                    continue;
                }
                let est_dim = (((d_x + d_y) * 0.5 / est_mod).round() as isize) + 7;
                let est_ver = ((est_dim - 17) as f64 / 4.0).round() as isize;
                // Try estimated version and immediate neighbors (+/- 1)
                for dv in [0isize, -1, 1] {
                    let ver = est_ver + dv;
                    if !(1..=15).contains(&ver) {
                        continue;
                    }
                    let ver = ver as usize;
                    let n = 17 + 4 * ver;
                    let span = (n - 7) as f64;
                    let ux = (tr.x - tl.x) / span;
                    let uy = (tr.y - tl.y) / span;
                    let vx = (bl.x - tl.x) / span;
                    let vy = (bl.y - tl.y) / span;
                    let ox = tl.x - 3.0 * ux - 3.0 * vx;
                    let oy = tl.y - 3.0 * uy - 3.0 * vy;
                    let mut grid = vec![false; n * n];
                    for r in 0..n {
                        for c in 0..n {
                            let sx = (ox + (c as f64) * ux + (r as f64) * vx).floor() as isize;
                            let sy = (oy + (c as f64) * uy + (r as f64) * vy).floor() as isize;
                            if sx >= 0 && (sx as usize) < w && sy >= 0 && (sy as usize) < h {
                                grid[r * n + c] = bin[sy as usize * w + sx as usize];
                            }
                        }
                    }
                    if let Some(decoded) = decode_grid(&grid, ver) {
                        return Ok(decoded);
                    }
                }
            }
        }
    }
    Err("There is a QR code, but it could not be read. Try a sharper picture from closer".into())
}
