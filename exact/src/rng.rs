//! The random numbers of the game: one stream per key, each seeded by the key and the seed of the run, feeding
//! LuaJIT's `math.random`.

use crate::score::Dice;
use std::f64::consts::{E, PI};

/// The name of a stream, built without allocating.
#[derive(Clone, Copy)]
pub(crate) struct Key {
    text: [u8; 48],
    len: usize,
}

impl Key {
    pub(crate) fn new(text: &str) -> Self {
        Key {
            text: [0; 48],
            len: 0,
        }
        .text(text)
    }

    pub(crate) fn text(mut self, text: &str) -> Self {
        self.text[self.len..self.len + text.len()].copy_from_slice(text.as_bytes());
        self.len += text.len();
        self
    }

    pub(crate) fn number(mut self, n: i32) -> Self {
        if n < 0 {
            self = self.text("-");
        }
        let (mut digits, mut at, mut rest) = ([0u8; 10], 10, n.unsigned_abs());
        loop {
            at -= 1;
            digits[at] = b'0' + (rest % 10) as u8;
            rest /= 10;
            if rest == 0 {
                break;
            }
        }
        self.text(std::str::from_utf8(&digits[at..]).expect("digits"))
    }

    fn bytes(&self) -> &[u8] {
        &self.text[..self.len]
    }

    /// FNV-1a, never 0.
    fn hash(&self) -> u64 {
        let step = |h: u64, &b: &u8| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        self.bytes().iter().fold(0xcbf2_9ce4_8422_2325, step) | 1
    }
}

/// `pseudohash` of the two texts one after the other.
fn pseudohash(key: &[u8], seed: &[u8]) -> f64 {
    let bytes = seed.iter().rev().chain(key.iter().rev());
    bytes
        .zip((1..=key.len() + seed.len()).rev())
        .fold(1.0, |num, (&byte, i)| {
            (1.1239285023 / num * f64::from(byte) * PI + PI * i as f64) % 1.0
        })
}

/// `tonumber(string.format('%.13f', x))` for 0 <= x < 1: rounds the exact value, ties to even.
fn round13(x: f64) -> f64 {
    const SCALE: u128 = 10_000_000_000_000;
    let bits = x.to_bits();
    let exponent = (bits >> 52) as i32;
    if exponent < 1023 - 60 {
        return 0.0;
    }
    let mantissa = u128::from(bits & ((1 << 52) - 1) | 1 << 52);
    let shift = 1075 - exponent;
    let exact = mantissa * SCALE;
    let (whole, rest) = (exact >> shift, exact & ((1 << shift) - 1));
    let half = 1u128 << (shift - 1);
    let up = rest > half || rest == half && whole & 1 == 1;
    (whole + u128::from(up)) as f64 / SCALE as f64
}

/// LuaJIT's `math.random` after `math.randomseed(seed)`.
pub(crate) struct LuaRandom([u64; 4]);

impl LuaRandom {
    fn new(seed: f64) -> Self {
        let mut d = seed;
        let state = [1u64 << 1, 1 << 6, 1 << 9, 1 << 17].map(|least| {
            d = d * PI + E;
            let bits = d.to_bits();
            if bits < least { bits + least } else { bits }
        });
        let mut random = LuaRandom(state);
        for _ in 0..10 {
            random.step();
        }
        random
    }

    /// The Tausworthe generator of LuaJIT with period 2^223.
    fn step(&mut self) -> u64 {
        const PARTS: [(u32, u32, u32, u32); 4] = [
            (63, 31, 18, 45),
            (58, 19, 28, 30),
            (55, 24, 7, 48),
            (47, 21, 8, 39),
        ];
        let mut r = 0;
        for (z, (k, q, s, shift)) in self.0.iter_mut().zip(PARTS) {
            *z = (((*z << q) ^ *z) >> shift) ^ ((*z & (u64::MAX << (64 - k))) << s);
            r ^= *z;
        }
        r
    }

    /// `math.random()`.
    pub(crate) fn unit(&mut self) -> f64 {
        f64::from_bits(self.step() & ((1 << 52) - 1) | 0x3ff0_0000_0000_0000) - 1.0
    }

    /// `math.random(n) - 1`.
    pub(crate) fn index(&mut self, n: usize) -> usize {
        (self.unit() * n as f64) as usize
    }
}

/// All random number streams of a run.
#[derive(Clone, PartialEq, Debug)]
pub struct Rng {
    seed: [u8; 16],
    seed_len: u8,
    hashed_seed: f64,
    /// Open hash table from the hash of a key, 0 for none, to the state of its stream.
    streams: Vec<(u64, f64)>,
    used: usize,
}

impl Rng {
    /// `seed` as the game shows it: up to 8 letters and digits, at most 16 are supported.
    pub fn new(seed: &str) -> Self {
        let mut bytes = [0; 16];
        bytes[..seed.len()].copy_from_slice(seed.as_bytes());
        Rng {
            seed: bytes,
            seed_len: seed.len() as u8,
            hashed_seed: pseudohash(b"", seed.as_bytes()),
            streams: vec![(0, 0.0); 128],
            used: 0,
        }
    }

    pub fn seed(&self) -> &str {
        std::str::from_utf8(&self.seed[..usize::from(self.seed_len)]).expect("made from a str")
    }

    fn slot(streams: &[(u64, f64)], hash: u64) -> usize {
        let mask = streams.len() - 1;
        let mut i = (hash >> 32) as usize & mask;
        while streams[i].0 != 0 && streams[i].0 != hash {
            i = (i + 1) & mask;
        }
        i
    }

    /// `pseudoseed(key)`, which moves the stream on.
    fn next_seed(&mut self, key: Key) -> f64 {
        let hash = key.hash();
        let mut i = Self::slot(&self.streams, hash);
        if self.streams[i].0 == 0 {
            if self.used * 2 >= self.streams.len() {
                let mut bigger = vec![(0, 0.0); self.streams.len() * 2];
                for &stream in self.streams.iter().filter(|s| s.0 != 0) {
                    let at = Self::slot(&bigger, stream.0);
                    bigger[at] = stream;
                }
                self.streams = bigger;
                i = Self::slot(&self.streams, hash);
            }
            let start = pseudohash(key.bytes(), &self.seed[..usize::from(self.seed_len)]);
            self.streams[i] = (hash, start);
            self.used += 1;
        }
        let state = &mut self.streams[i].1;
        *state = round13((2.134453429141 + *state * 1.72431234) % 1.0);
        (*state + self.hashed_seed) / 2.0
    }

    /// `math.random` seeded by the stream of `key`.
    pub(crate) fn random(&mut self, key: Key) -> LuaRandom {
        LuaRandom::new(self.next_seed(key))
    }

    /// `pseudorandom(key)`.
    pub(crate) fn unit(&mut self, key: Key) -> f64 {
        self.random(key).unit()
    }

    /// `pseudorandom_element` of a list with `n` entries: the position from 0.
    pub(crate) fn index(&mut self, key: Key, n: usize) -> usize {
        self.random(key).index(n)
    }

    /// `pseudoshuffle`; the game sorts by `sort_id` first, which `id` returns.
    pub(crate) fn shuffle<T>(&mut self, key: Key, list: &mut [T], id: impl Fn(&T) -> u32) {
        let mut random = self.random(key);
        list.sort_unstable_by_key(id);
        for i in (1..list.len()).rev() {
            list.swap(i, random.index(i + 1));
        }
    }
}

impl Dice for Rng {
    fn roll(&mut self, key: &'static str) -> f64 {
        self.unit(Key::new(key))
    }

    fn range(&mut self, key: &'static str, min: i32, max: i32) -> i32 {
        min + self.index(Key::new(key), (max - min + 1) as usize) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_equal_luajit() {
        // Printed by the LuaJIT of LÖVE 11.5: randomseed(0.5), random(), random(1, 10), random(7).
        let mut random = LuaRandom::new(0.5);
        assert_eq!(random.unit(), 0.09657393438653461);
        assert_eq!(1 + random.index(10), 10);
        assert_eq!(1 + random.index(7), 4);
        assert_eq!(round13(0.9876543210987654), 0.9876543210988);
        assert_eq!(round13(0.12345678901235), 0.1234567890123);
    }

    #[test]
    fn keys_are_written_like_in_lua() {
        assert_eq!(
            Key::new("Joker").number(12).text("sho").number(-3).bytes(),
            b"Joker12sho-3"
        );
        assert_eq!(Key::new("a").number(0).bytes(), b"a0");
    }
}
