//! A key of the tests that signs as the release does: Ed25519 over the BLAKE2b of the file. Slow and not
//! safe against a listener, so only for tests. `minisign-verify` says whether it is right.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha2::{Digest, Sha512};

type Number = [u64; 4];

const P: Number = [
    0xffff_ffff_ffff_ffed,
    0xffff_ffff_ffff_ffff,
    0xffff_ffff_ffff_ffff,
    0x7fff_ffff_ffff_ffff,
];
/// The order of the base point.
const L: Number = [
    0x5812_631a_5cf5_d3ed,
    0x14de_f9de_a2f7_9cd6,
    0,
    0x1000_0000_0000_0000,
];
const BASE_X: Number = [
    0xc956_2d60_8f25_d51a,
    0x692c_c760_9525_a7b2,
    0xc0a4_e231_fdd6_dc5c,
    0x2169_36d3_cd6e_53fe,
];
const BASE_Y: Number = [
    0x6666_6666_6666_6658,
    0x6666_6666_6666_6666,
    0x6666_6666_6666_6666,
    0x6666_6666_6666_6666,
];

/// `a - b` and whether it went below zero.
fn minus(a: Number, b: Number) -> (Number, bool) {
    let (mut out, mut borrow) = ([0; 4], false);
    for i in 0..4 {
        let (part, first) = a[i].overflowing_sub(b[i]);
        let (part, second) = part.overflowing_sub(borrow.into());
        (out[i], borrow) = (part, first || second);
    }
    (out, borrow)
}

fn product(a: Number, b: Number) -> [u64; 8] {
    let mut out = [0u64; 8];
    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let sum = u128::from(out[i + j]) + u128::from(a[i]) * u128::from(b[j]) + carry;
            (out[i + j], carry) = (sum as u64, sum >> 64);
        }
        out[i + 4] = carry as u64;
    }
    out
}

/// The rest of a long number, bit by bit.
fn rest(long: &[u64; 8], by: Number) -> Number {
    let mut out = [0u64; 4];
    for bit in (0..512).rev() {
        for i in (1..4).rev() {
            out[i] = out[i] << 1 | out[i - 1] >> 63;
        }
        out[0] = out[0] << 1 | (long[bit / 64] >> (bit % 64) & 1);
        let (less, below) = minus(out, by);
        if !below {
            out = less;
        }
    }
    out
}

fn sum(a: Number, b: Number, by: Number) -> Number {
    let mut long = [0u64; 8];
    let mut carry = 0u128;
    for i in 0..4 {
        let part = u128::from(a[i]) + u128::from(b[i]) + carry;
        (long[i], carry) = (part as u64, part >> 64);
    }
    long[4] = carry as u64;
    rest(&long, by)
}

fn difference(a: Number, b: Number) -> Number {
    sum(a, minus(P, b).0, P)
}

fn times(a: Number, b: Number) -> Number {
    // 2^256 is 38 for this field, so the upper half folds into the lower one.
    let mut long = product(a, b);
    for _ in 0..2 {
        let upper = [long[4], long[5], long[6], long[7]];
        let folded = product(upper, [38, 0, 0, 0]);
        long[4..].fill(0);
        let mut carry = 0u128;
        for i in 0..8 {
            let part = u128::from(long[i]) + u128::from(folded[i]) + carry;
            (long[i], carry) = (part as u64, part >> 64);
        }
    }
    let mut out = [long[0], long[1], long[2], long[3]];
    if long[4] != 0 {
        return rest(&long, P);
    }
    while let (less, false) = minus(out, P) {
        out = less;
    }
    out
}

fn inverse(a: Number) -> Number {
    let power = minus(P, [2, 0, 0, 0]).0;
    let mut out = [1, 0, 0, 0];
    for bit in (0..256).rev() {
        out = times(out, out);
        if power[bit / 64] >> (bit % 64) & 1 == 1 {
            out = times(out, a);
        }
    }
    out
}

#[derive(Clone, Copy)]
struct Point([Number; 4]);

fn plus(a: Point, b: Point, d2: Number) -> Point {
    let (Point([x1, y1, z1, t1]), Point([x2, y2, z2, t2])) = (a, b);
    let a = times(difference(y1, x1), difference(y2, x2));
    let b = times(sum(y1, x1, P), sum(y2, x2, P));
    let c = times(times(t1, d2), t2);
    let d = times(sum(z1, z1, P), z2);
    let (e, f, g, h) = (
        difference(b, a),
        difference(d, c),
        sum(d, c, P),
        sum(b, a, P),
    );
    Point([times(e, f), times(g, h), times(f, g), times(e, h)])
}

/// The base point so many times, as its 32 bytes.
fn base_times(n: Number) -> [u8; 32] {
    let d = times(minus(P, [121_665, 0, 0, 0]).0, inverse([121_666, 0, 0, 0]));
    let d2 = sum(d, d, P);
    let one = [1, 0, 0, 0];
    let base = Point([BASE_X, BASE_Y, one, times(BASE_X, BASE_Y)]);
    let mut out = Point([[0; 4], one, one, [0; 4]]);
    for bit in (0..256).rev() {
        out = plus(out, out, d2);
        if n[bit / 64] >> (bit % 64) & 1 == 1 {
            out = plus(out, base, d2);
        }
    }
    let Point([x, y, z, _]) = out;
    let z = inverse(z);
    let (x, y) = (times(x, z), times(y, z));
    let mut bytes = to_bytes(y);
    bytes[31] |= (x[0] as u8 & 1) << 7;
    bytes
}

fn to_bytes(n: Number) -> [u8; 32] {
    let mut out = [0; 32];
    for (to, part) in out.chunks_mut(8).zip(n) {
        to.copy_from_slice(&part.to_le_bytes());
    }
    out
}

fn number(bytes: &[u8]) -> Number {
    std::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..][..8].try_into().unwrap()))
}

fn hash(parts: &[&[u8]]) -> Number {
    let all: [u8; 64] = Sha512::digest(parts.concat()).into();
    let (low, high) = (number(&all[..32]), number(&all[32..]));
    let long = std::array::from_fn(|i| if i < 4 { low[i] } else { high[i - 4] });
    rest(&long, L)
}

fn blake2b(data: &[u8]) -> [u8; 64] {
    const IV: [u64; 8] = [
        0x6a09_e667_f3bc_c908,
        0xbb67_ae85_84ca_a73b,
        0x3c6e_f372_fe94_f82b,
        0xa54f_f53a_5f1d_36f1,
        0x510e_527f_ade6_82d1,
        0x9b05_688c_2b3e_6c1f,
        0x1f83_d9ab_fb41_bd6b,
        0x5be0_cd19_137e_2179,
    ];
    const ORDER: [[usize; 16]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
        [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
        [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
        [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
        [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
        [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
        [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
        [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
        [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    ];
    const MIX: [[usize; 4]; 8] = [
        [0, 4, 8, 12],
        [1, 5, 9, 13],
        [2, 6, 10, 14],
        [3, 7, 11, 15],
        [0, 5, 10, 15],
        [1, 6, 11, 12],
        [2, 7, 8, 13],
        [3, 4, 9, 14],
    ];
    let mut h = IV;
    h[0] ^= 0x0101_0040;
    let blocks = data.len().div_ceil(128).max(1);
    for n in 0..blocks {
        let part = &data[n * 128..data.len().min((n + 1) * 128)];
        let mut block = [0; 128];
        block[..part.len()].copy_from_slice(part);
        let m: [u64; 16] =
            std::array::from_fn(|i| u64::from_le_bytes(block[i * 8..][..8].try_into().unwrap()));
        let mut v: [u64; 16] = std::array::from_fn(|i| if i < 8 { h[i] } else { IV[i - 8] });
        v[12] ^= (n * 128 + part.len()) as u64;
        if n + 1 == blocks {
            v[14] = !v[14];
        }
        for round in 0..12 {
            for (i, [a, b, c, d]) in MIX.into_iter().enumerate() {
                let order = ORDER[round % 10];
                for (word, turns) in [(2 * i, [32, 24]), (2 * i + 1, [16, 63])] {
                    v[a] = v[a].wrapping_add(v[b]).wrapping_add(m[order[word]]);
                    v[d] = (v[d] ^ v[a]).rotate_right(turns[0]);
                    v[c] = v[c].wrapping_add(v[d]);
                    v[b] = (v[b] ^ v[c]).rotate_right(turns[1]);
                }
            }
        }
        for i in 0..8 {
            h[i] ^= v[i] ^ v[i + 8];
        }
    }
    let mut out = [0; 64];
    for (to, part) in out.chunks_mut(8).zip(h) {
        to.copy_from_slice(&part.to_le_bytes());
    }
    out
}

pub struct TestKey {
    scalar: Number,
    prefix: [u8; 32],
    public: [u8; 32],
}

const ID: &[u8] = b"testtest";

impl TestKey {
    pub fn new(seed: u8) -> Self {
        let mut all: [u8; 64] = Sha512::digest([seed; 32]).into();
        all[0] &= 0xf8;
        all[31] = all[31] & 0x7f | 0x40;
        let scalar = number(&all[..32]);
        Self {
            scalar,
            prefix: all[32..].try_into().unwrap(),
            public: base_times(scalar),
        }
    }

    /// As the key stands in the app.
    pub fn public(&self) -> String {
        let key = STANDARD.encode([b"Ed", ID, &self.public[..]].concat());
        STANDARD.encode(format!("untrusted comment: a key of the tests\n{key}\n"))
    }

    fn sign_bytes(&self, data: &[u8]) -> [u8; 64] {
        let r = hash(&[&self.prefix, data]);
        let first = base_times(r);
        let k = hash(&[&first, &self.public, data]);
        let second = sum(r, rest(&product(k, self.scalar), L), L);
        let mut out = [0; 64];
        out[..32].copy_from_slice(&first);
        out[32..].copy_from_slice(&to_bytes(second));
        out
    }

    /// The signature as it stands in `latest.json`.
    pub fn sign(&self, file: &[u8]) -> String {
        let signature = self.sign_bytes(&blake2b(file));
        let comment = "timestamp:1\tfile:Notedown.app.tar.gz";
        let whole = self.sign_bytes(&[&signature[..], comment.as_bytes()].concat());
        let first = STANDARD.encode([b"ED", ID, &signature[..]].concat());
        let last = STANDARD.encode(whole);
        STANDARD.encode(format!(
            "untrusted comment: made in a test\n{first}\ntrusted comment: {comment}\n{last}\n"
        ))
    }
}
