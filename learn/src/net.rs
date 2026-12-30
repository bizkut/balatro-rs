//! The network in plain Rust. `python/model.py` has the same one for training.

use crate::observe::{ACTIONS, GLOBAL_FEATURES, KINDS, Observation, TOKEN_FEATURES, TOKENS};
use std::io::{Error, ErrorKind, Read, Result};

const MAGIC: &[u8; 8] = b"BALLRN02";

/// `y = x W + b`.
#[derive(Clone, Debug)]
struct Linear {
    /// One row for every input.
    weight: Vec<f32>,
    bias: Vec<f32>,
}

impl Linear {
    fn apply(&self, x: &[f32], y: &mut [f32]) {
        y.copy_from_slice(&self.bias);
        self.add(x, y);
    }

    fn add(&self, x: &[f32], y: &mut [f32]) {
        let n = y.len();
        let mut rows = self.weight.chunks_exact(4 * n);
        let (inputs, others) = x.as_chunks::<4>();
        for (x, rows) in inputs.iter().zip(rows.by_ref()) {
            // Many inputs are 0.
            if *x == [0.0; 4] {
                continue;
            }
            let (a, rest) = rows.split_at(n);
            let (b, rest) = rest.split_at(n);
            let (c, d) = rest.split_at(n);
            for ((((y, a), b), c), d) in y.iter_mut().zip(a).zip(b).zip(c).zip(d) {
                *y += x[0] * a + x[1] * b + x[2] * c + x[3] * d;
            }
        }
        let rows = rows.remainder().chunks_exact(n);
        for (x, row) in others.iter().zip(rows) {
            for (y, w) in y.iter_mut().zip(row) {
                *y += x * w;
            }
        }
    }
}

#[derive(Clone, Debug)]
struct Norm {
    weight: Vec<f32>,
    bias: Vec<f32>,
}

impl Norm {
    fn apply(&self, x: &[f32], y: &mut [f32]) {
        let n = x.len() as f32;
        let mean = x.iter().sum::<f32>() / n;
        let variance = x.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / n;
        let scale = 1.0 / (variance + 1e-5).sqrt();
        for (((y, x), w), b) in y.iter_mut().zip(x).zip(&self.weight).zip(&self.bias) {
            *y = (x - mean) * scale * w + b;
        }
    }
}

fn silu(x: &mut [f32]) {
    x.iter_mut().for_each(|x| *x /= 1.0 + (-*x).exp());
}

/// Two layers with SiLU between them.
#[derive(Clone, Debug)]
struct Pair(Linear, Linear);

impl Pair {
    fn apply(&self, x: &[f32], y: &mut [f32]) {
        let mut hidden = vec![0.0; self.0.bias.len()];
        self.0.apply(x, &mut hidden);
        silu(&mut hidden);
        self.1.apply(&hidden, y);
    }
}

#[derive(Clone, Debug)]
struct Block {
    before_attention: Norm,
    query: Linear,
    out: Linear,
    before_forward: Norm,
    forward: Pair,
}

/// What the network thinks of a decision.
#[derive(Clone, PartialEq, Debug)]
pub struct Output {
    /// Only comparable among possible actions.
    pub logits: [f32; ACTIONS],
    /// Expected reward until the end of the run.
    pub value: f32,
    /// Chance to win the run.
    pub win: f32,
}

/// A trained network.
#[derive(Clone, Debug)]
pub struct Net {
    /// Whether it was trained to choose plays and discards as well.
    pub hands: bool,
    /// Whether it needs the win chances of the engine's model.
    pub judged: bool,
    /// Hands on which builds were measured in training.
    pub measure: usize,
    width: usize,
    heads: usize,
    kinds: Vec<f32>,
    things: Linear,
    general: Pair,
    blocks: Vec<Block>,
    last: Norm,
    of_token: Pair,
    of_none: Pair,
    value: Pair,
}

struct Reader<R>(R);

impl<R: Read> Reader<R> {
    fn number(&mut self) -> Result<usize> {
        let mut bytes = [0; 4];
        self.0.read_exact(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes) as usize)
    }

    fn floats(&mut self, n: usize) -> Result<Vec<f32>> {
        let mut bytes = vec![0; 4 * n];
        self.0.read_exact(&mut bytes)?;
        let floats = bytes.as_chunks().0.iter();
        Ok(floats.map(|b| f32::from_le_bytes(*b)).collect())
    }

    fn linear(&mut self, from: usize, to: usize) -> Result<Linear> {
        let stored = self.floats(from * to)?;
        let mut weight = vec![0.0; from * to];
        for (o, row) in stored.chunks_exact(from).enumerate() {
            for (i, w) in row.iter().enumerate() {
                weight[i * to + o] = *w;
            }
        }
        Ok(Linear {
            weight,
            bias: self.floats(to)?,
        })
    }

    fn pair(&mut self, from: usize, hidden: usize, to: usize) -> Result<Pair> {
        Ok(Pair(self.linear(from, hidden)?, self.linear(hidden, to)?))
    }

    fn norm(&mut self, n: usize) -> Result<Norm> {
        Ok(Norm {
            weight: self.floats(n)?,
            bias: self.floats(n)?,
        })
    }
}

impl Net {
    /// Reads a file written by `python/model.py`.
    pub fn read(source: impl Read) -> Result<Net> {
        let wrong = |what: &str| Error::new(ErrorKind::InvalidData, what.to_string());
        let mut file = Reader(source);
        let mut magic = [0; 8];
        file.0.read_exact(&mut magic)?;
        if &magic != MAGIC {
            return Err(wrong("not an exported network"));
        }
        let expected = [TOKENS, TOKEN_FEATURES, GLOBAL_FEATURES, KINDS, ACTIONS];
        for size in expected {
            if file.number()? != size {
                return Err(wrong("the network was made for another observation"));
            }
        }
        let [width, layers, heads, forward, hidden] = [(); 5].map(|()| file.number());
        let (width, layers, heads) = (width?, layers?, heads?);
        let (forward, hidden) = (forward?, hidden?);
        let (hands, measure) = (file.number()?, file.number()?);
        let judged = file.number()? != 0;
        let small = |n: usize| (1..=4096).contains(&n);
        if ![width, layers, heads, forward, hidden, measure]
            .into_iter()
            .all(small)
            || width % heads != 0
        {
            return Err(wrong("sizes that make no sense"));
        }
        let net = Net {
            hands: hands != 0,
            judged,
            measure,
            width,
            heads,
            kinds: file.floats(KINDS * width)?,
            things: file.linear(TOKEN_FEATURES, width)?,
            general: file.pair(GLOBAL_FEATURES, hidden, width)?,
            blocks: (0..layers)
                .map(|_| {
                    Ok(Block {
                        before_attention: file.norm(width)?,
                        query: file.linear(width, 3 * width)?,
                        out: file.linear(width, width)?,
                        before_forward: file.norm(width)?,
                        forward: file.pair(width, forward, width)?,
                    })
                })
                .collect::<Result<_>>()?,
            last: file.norm(width)?,
            of_token: file.pair(width, width, 2)?,
            of_none: file.pair(width, width, ACTIONS - 2 * TOKENS)?,
            value: file.pair(width, width, 2)?,
        };
        if file.0.read(&mut [0])? != 0 {
            return Err(wrong("more numbers than expected"));
        }
        Ok(net)
    }

    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Net> {
        Net::read(std::io::BufReader::new(std::fs::File::open(path)?))
    }

    pub fn run(&self, seen: &Observation) -> Output {
        let d = self.width;
        let n = seen.count + 1;
        // The first row stands for everything that belongs to no token.
        let mut rows = vec![0.0; n * d];
        let (first, others) = rows.split_at_mut(d);
        self.general.apply(&seen.globals, first);
        let tokens = seen
            .tokens
            .as_chunks::<TOKEN_FEATURES>()
            .0
            .iter()
            .zip(seen.kinds);
        for (row, (features, kind)) in others.chunks_exact_mut(d).zip(tokens) {
            self.things.apply(features, row);
            let kind = &self.kinds[usize::from(kind) * d..][..d];
            row.iter_mut().zip(kind).for_each(|(x, k)| *x += k);
        }
        let mut normed = vec![0.0; d];
        let mut change = vec![0.0; d];
        let mut queries = vec![0.0; n * 3 * d];
        for block in &self.blocks {
            for (row, query) in rows.chunks_exact(d).zip(queries.chunks_exact_mut(3 * d)) {
                block.before_attention.apply(row, &mut normed);
                block.query.apply(&normed, query);
            }
            let size = d / self.heads;
            let scale = 1.0 / (size as f32).sqrt();
            let mut found = vec![0.0; d];
            let mut weights = vec![0.0; n];
            for (row, own) in rows.chunks_exact_mut(d).zip(queries.chunks_exact(3 * d)) {
                found.fill(0.0);
                for head in 0..self.heads {
                    let at = head * size;
                    let query = &own[at..][..size];
                    for (weight, other) in weights.iter_mut().zip(queries.chunks_exact(3 * d)) {
                        let key = &other[d + at..][..size];
                        *weight = query.iter().zip(key).map(|(q, k)| q * k).sum::<f32>() * scale;
                    }
                    let most = weights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                    weights.iter_mut().for_each(|w| *w = (*w - most).exp());
                    let all: f32 = weights.iter().sum();
                    let found = &mut found[at..][..size];
                    for (weight, other) in weights.iter().zip(queries.chunks_exact(3 * d)) {
                        let value = &other[2 * d + at..][..size];
                        for (f, v) in found.iter_mut().zip(value) {
                            *f += weight / all * v;
                        }
                    }
                }
                block.out.add(&found, row);
                row.iter_mut()
                    .zip(&block.out.bias)
                    .for_each(|(x, b)| *x += b);
            }
            for row in rows.chunks_exact_mut(d) {
                block.before_forward.apply(row, &mut normed);
                block.forward.apply(&normed, &mut change);
                row.iter_mut().zip(&change).for_each(|(x, c)| *x += c);
            }
        }
        let mut output = Output {
            logits: [0.0; ACTIONS],
            value: 0.0,
            win: 0.0,
        };
        let (of_tokens, of_none) = output.logits.split_at_mut(2 * TOKENS);
        for (i, row) in rows.chunks_exact(d).enumerate() {
            self.last.apply(row, &mut normed);
            if i == 0 {
                self.of_none.apply(&normed, of_none);
                let mut both = [0.0; 2];
                self.value.apply(&normed, &mut both);
                output.value = both[0];
                output.win = 1.0 / (1.0 + (-both[1]).exp());
            } else {
                self.of_token
                    .apply(&normed, &mut of_tokens[2 * (i - 1)..][..2]);
            }
        }
        output
    }
}
