use balatro_exact::Dice;

/// The engine's own random numbers (SplitMix64), which have nothing to do with those of the game.
#[derive(Clone, Debug)]
pub(crate) struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Random(seed)
    }

    /// Another source of random numbers.
    pub fn fork(&mut self) -> Random {
        Random(self.next())
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ z >> 31
    }

    fn below(&mut self, n: usize) -> usize {
        ((u128::from(self.next()) * n as u128) >> 64) as usize
    }

    /// Moves `n` random items, or all if there are fewer, to the front and returns them.
    pub fn pick<'a, T>(&mut self, items: &'a mut [T], n: usize) -> &'a [T] {
        let n = n.min(items.len());
        for i in 0..n {
            let j = i + self.below(items.len() - i);
            items.swap(i, j);
        }
        &items[..n]
    }
}

impl Dice for Random {
    fn roll(&mut self, _: &'static str) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn range(&mut self, _: &'static str, min: i32, max: i32) -> i32 {
        min + self.below((max - min + 1) as usize) as i32
    }
}
