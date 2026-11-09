//! 極簡 QR Code 產生器（位元組模式、錯誤更正等級 M、版本 1～10），給遙控器網址用。

/// （資料碼字總數, 每區塊錯誤更正碼字, 區塊數1, 每區塊資料1, 區塊數2, 每區塊資料2）
const M_TABLE: [(usize, usize, usize, usize, usize, usize); 10] = [
    (26, 10, 1, 16, 0, 0),
    (44, 16, 1, 28, 0, 0),
    (70, 26, 1, 44, 0, 0),
    (100, 18, 2, 32, 0, 0),
    (134, 24, 2, 43, 0, 0),
    (172, 16, 4, 27, 0, 0),
    (196, 18, 4, 31, 0, 0),
    (242, 22, 2, 38, 2, 39),
    (292, 22, 3, 36, 2, 37),
    (346, 26, 4, 43, 1, 44),
];

const ALIGN: [&[usize]; 10] = [&[], &[6, 18], &[6, 22], &[6, 26], &[6, 30], &[6, 34], &[6, 22, 38], &[6, 24, 42], &[6, 26, 46], &[6, 28, 50]];

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut r = 0u8;
    while b != 0 {
        if b & 1 != 0 {
            r ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    r
}

fn rs_ecc(data: &[u8], n: usize) -> Vec<u8> {
    // 生成多項式
    let mut gen = vec![0u8; n];
    gen[n - 1] = 1;
    let mut root = 1u8;
    for _ in 0..n {
        for j in 0..n {
            gen[j] = gf_mul(gen[j], root);
            if j + 1 < n {
                gen[j] ^= gen[j + 1];
            }
        }
        root = gf_mul(root, 2);
    }
    let mut res = vec![0u8; n];
    for &b in data {
        let f = b ^ res[0];
        res.remove(0);
        res.push(0);
        for j in 0..n {
            res[j] ^= gf_mul(gen[j], f);
        }
    }
    res
}

pub struct Qr {
    pub size: usize,
    m: Vec<bool>,
    func: Vec<bool>,
}

impl Qr {
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.m[y * self.size + x]
    }
    fn set(&mut self, x: usize, y: usize, v: bool) {
        self.m[y * self.size + x] = v;
        self.func[y * self.size + x] = true;
    }
}

pub fn encode(text: &[u8]) -> Option<Qr> {
    let mut ver = 0;
    for v in 1..=10 {
        let (_, ec, b1, d1, b2, d2) = M_TABLE[v - 1];
        let _ = ec;
        let cap = b1 * d1 + b2 * d2;
        let cc_bits = if v < 10 { 8 } else { 16 };
        if 4 + cc_bits + text.len() * 8 <= cap * 8 {
            ver = v;
            break;
        }
    }
    if ver == 0 {
        return None;
    }
    let (_, ec, b1, d1, b2, d2) = M_TABLE[ver - 1];
    let cap = b1 * d1 + b2 * d2;
    // 位元串
    let mut bits: Vec<bool> = Vec::new();
    let push = |v: u32, n: usize, bits: &mut Vec<bool>| {
        for i in (0..n).rev() {
            bits.push((v >> i) & 1 != 0);
        }
    };
    push(0b0100, 4, &mut bits);
    push(text.len() as u32, if ver < 10 { 8 } else { 16 }, &mut bits);
    for &b in text {
        push(b as u32, 8, &mut bits);
    }
    let room = cap * 8;
    let term = (room - bits.len()).min(4);
    push(0, term, &mut bits);
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut data: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0u8, |a, &b| (a << 1) | b as u8)).collect();
    let mut pad = 0xECu8;
    while data.len() < cap {
        data.push(pad);
        pad = if pad == 0xEC { 0x11 } else { 0xEC };
    }
    // 分區塊、加錯誤更正碼、交錯
    let mut blocks: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut p = 0;
    for (n, d) in [(b1, d1), (b2, d2)] {
        for _ in 0..n {
            let blk = data[p..p + d].to_vec();
            p += d;
            let e = rs_ecc(&blk, ec);
            blocks.push((blk, e));
        }
    }
    let mut cw = Vec::new();
    let maxd = d1.max(d2);
    for i in 0..maxd {
        for (d, _) in &blocks {
            if i < d.len() {
                cw.push(d[i]);
            }
        }
    }
    for i in 0..ec {
        for (_, e) in &blocks {
            cw.push(e[i]);
        }
    }
    let size = ver * 4 + 17;
    let mut q = Qr { size, m: vec![false; size * size], func: vec![false; size * size] };
    // 時序圖樣
    for i in 0..size {
        q.set(6, i, i % 2 == 0);
        q.set(i, 6, i % 2 == 0);
    }
    // 定位圖樣
    for (cx, cy) in [(3isize, 3isize), (size as isize - 4, 3), (3, size as isize - 4)] {
        for dy in -4..=4isize {
            for dx in -4..=4isize {
                let (x, y) = (cx + dx, cy + dy);
                if x >= 0 && y >= 0 && (x as usize) < size && (y as usize) < size {
                    let d = dx.abs().max(dy.abs());
                    q.set(x as usize, y as usize, d != 2 && d != 4);
                }
            }
        }
    }
    // 校正圖樣
    let al = ALIGN[ver - 1];
    for (i, &ax) in al.iter().enumerate() {
        for (j, &ay) in al.iter().enumerate() {
            let last = al.len() - 1;
            if (i == 0 && j == 0) || (i == 0 && j == last) || (i == last && j == 0) {
                continue;
            }
            for dy in -2..=2isize {
                for dx in -2..=2isize {
                    q.set((ax as isize + dx) as usize, (ay as isize + dy) as usize, dx.abs().max(dy.abs()) != 1);
                }
            }
        }
    }
    // 預留格式資訊區
    draw_format(&mut q, 0);
    // 版本資訊
    if ver >= 7 {
        let mut rem = ver as u32;
        for _ in 0..12 {
            rem = (rem << 1) ^ ((rem >> 11) * 0x1F25);
        }
        let b = (ver as u32) << 12 | rem;
        for i in 0..18 {
            let bit = (b >> i) & 1 != 0;
            let (a, c) = (size - 11 + i % 3, i / 3);
            q.set(a, c, bit);
            q.set(c, a, bit);
        }
    }
    // 放資料
    let mut i = 0usize;
    let mut right = size as isize - 1;
    while right >= 1 {
        if right == 6 {
            right = 5;
        }
        for vert in 0..size {
            for j in 0..2 {
                let x = (right - j) as usize;
                let upward = ((right + 1) & 2) == 0;
                let y = if upward { size - 1 - vert } else { vert };
                if !q.func[y * size + x] && i < cw.len() * 8 {
                    q.m[y * size + x] = (cw[i >> 3] >> (7 - (i & 7))) & 1 != 0;
                    i += 1;
                }
            }
        }
        right -= 2;
    }
    // 選最好的遮罩
    let mut best = (u32::MAX, 0);
    for mask in 0..8 {
        let mut t = Qr { size, m: q.m.clone(), func: q.func.clone() };
        apply_mask(&mut t, mask);
        draw_format(&mut t, mask);
        let p = penalty(&t);
        if p < best.0 {
            best = (p, mask);
        }
    }
    apply_mask(&mut q, best.1);
    draw_format(&mut q, best.1);
    Some(q)
}

fn apply_mask(q: &mut Qr, mask: usize) {
    let n = q.size;
    for y in 0..n {
        for x in 0..n {
            if q.func[y * n + x] {
                continue;
            }
            let inv = match mask {
                0 => (x + y) % 2 == 0,
                1 => y % 2 == 0,
                2 => x % 3 == 0,
                3 => (x + y) % 3 == 0,
                4 => (x / 3 + y / 2) % 2 == 0,
                5 => x * y % 2 + x * y % 3 == 0,
                6 => (x * y % 2 + x * y % 3) % 2 == 0,
                _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
            };
            if inv {
                q.m[y * n + x] = !q.m[y * n + x];
            }
        }
    }
}

fn draw_format(q: &mut Qr, mask: usize) {
    // 等級 M 的格式位元為 00
    let data = mask as u32;
    let mut rem = data;
    for _ in 0..10 {
        rem = (rem << 1) ^ ((rem >> 9) * 0x537);
    }
    let bits = (data << 10 | rem) ^ 0x5412;
    let b = |i: u32| (bits >> i) & 1 != 0;
    let n = q.size;
    for i in 0..=5 {
        q.set(8, i, b(i as u32));
    }
    q.set(8, 7, b(6));
    q.set(8, 8, b(7));
    q.set(7, 8, b(8));
    for i in 9..15 {
        q.set(14 - i, 8, b(i as u32));
    }
    for i in 0..8 {
        q.set(n - 1 - i, 8, b(i as u32));
    }
    for i in 8..15 {
        q.set(8, n - 15 + i, b(i as u32));
    }
    q.set(8, n - 8, true);
}

fn penalty(q: &Qr) -> u32 {
    let n = q.size;
    let mut p = 0u32;
    // 連續同色
    for horiz in [true, false] {
        for a in 0..n {
            let mut run = 1;
            for b in 1..n {
                let (c, prev) = if horiz { (q.get(b, a), q.get(b - 1, a)) } else { (q.get(a, b), q.get(a, b - 1)) };
                if c == prev {
                    run += 1;
                    if run == 5 {
                        p += 3;
                    } else if run > 5 {
                        p += 1;
                    }
                } else {
                    run = 1;
                }
            }
        }
    }
    // 2×2 方塊
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let c = q.get(x, y);
            if c == q.get(x + 1, y) && c == q.get(x, y + 1) && c == q.get(x + 1, y + 1) {
                p += 3;
            }
        }
    }
    // 黑白比例
    let dark = q.m.iter().filter(|&&v| v).count() as i64;
    let total = (n * n) as i64;
    let k = ((dark * 20 - total * 10).abs() + total - 1) / total - 1;
    p + (k.max(0) as u32) * 10
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes() {
        assert_eq!(super::encode(b"http://192.168.1.10:8765/?k=abcdef1234").unwrap().size, 29);
        assert!(super::encode(&[b'a'; 200]).is_some());
    }
}
