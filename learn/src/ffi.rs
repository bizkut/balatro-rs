//! What the trainer calls from Python with `ctypes`.

use crate::observe::{ACTIONS, GLOBAL_FEATURES, KINDS, TOKEN_FEATURES, TOKENS};
use crate::{Config, Net, Observation, Opponent, Rows, Unlocks, Vector, evaluate};
use balatro_engine::Model;
use balatro_exact::{BackKind, Options};
use std::ffi::{CStr, c_char};
use std::slice::{from_raw_parts, from_raw_parts_mut};
use std::sync::Arc;

/// Settings with plain types.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Settings {
    pub deck: u32,
    pub stake: u32,
    /// 0 everything, 1 a new profile, 2 random.
    pub unlocks: u32,
    pub measure: u32,
    /// Samples of the engine in a hand: `draw`, `outlook`, `order`, `plays`, `plays_filled`, `luck`; 0 for the usual.
    pub samples: [u32; 6],
    pub most_decisions: u32,
    pub teach: u32,
    /// Whether the network chooses plays and discards as well.
    pub hands: u32,
    pub blind_reward: f32,
    pub win_reward: f32,
    /// Whether the network sees the win chances of the engine's model.
    pub judged: u32,
    /// File of the model with which the engine judges win chances, or null.
    pub model: *const c_char,
}

impl Settings {
    /// `None` when the model cannot be read.
    ///
    /// # Safety
    /// `model` is null or a text that ends with 0.
    unsafe fn config(&self) -> Option<Config> {
        let mut model = None;
        if !self.model.is_null() {
            let path = unsafe { CStr::from_ptr(self.model) }.to_string_lossy();
            let bytes = std::fs::read(path.as_ref()).ok()?;
            model = Some(Arc::new(Model::from_bytes(&bytes)?));
        }
        let mut config = Config {
            options: Options {
                deck: BackKind::ALL[self.deck as usize],
                stake: self.stake as u8,
                ..Options::default()
            },
            unlocks: [Unlocks::All, Unlocks::Fresh, Unlocks::Random][self.unlocks as usize],
            measure: self.measure as usize,
            blind_reward: self.blind_reward,
            win_reward: self.win_reward,
            most_decisions: self.most_decisions,
            teach: self.teach != 0,
            hands: self.hands != 0,
            judged: self.judged != 0,
            model,
            ..Config::default()
        };
        let names = ["draw", "outlook", "order", "plays", "plays_filled", "luck"];
        for (name, n) in names.into_iter().zip(self.samples).filter(|(_, n)| *n > 0) {
            config.samples.set(name, n as usize);
        }
        Some(config)
    }
}

/// Arrays with one row per environment, see [`Rows`].
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Arrays {
    pub tokens: *mut f32,
    pub kinds: *mut i32,
    pub counts: *mut i32,
    pub globals: *mut f32,
    pub masks: *mut u8,
    pub advice: *mut i32,
    pub rewards: *mut f32,
    pub ends: *mut u8,
    pub finals: *mut i32,
}

impl Arrays {
    /// # Safety
    /// Every pointer must lead to `n` rows that nobody else uses.
    unsafe fn rows<'a>(&self, n: usize) -> Rows<'a> {
        unsafe {
            Rows {
                tokens: from_raw_parts_mut(self.tokens, n * TOKENS * TOKEN_FEATURES),
                kinds: from_raw_parts_mut(self.kinds, n * TOKENS),
                counts: from_raw_parts_mut(self.counts, n),
                globals: from_raw_parts_mut(self.globals, n * GLOBAL_FEATURES),
                masks: from_raw_parts_mut(self.masks, n * ACTIONS),
                advice: from_raw_parts_mut(self.advice, n),
                rewards: from_raw_parts_mut(self.rewards, n),
                ends: from_raw_parts_mut(self.ends, n),
                finals: from_raw_parts_mut(self.finals, n * 2),
            }
        }
    }
}

/// Writes `TOKENS`, `TOKEN_FEATURES`, `GLOBAL_FEATURES`, `KINDS` and `ACTIONS`.
///
/// # Safety
/// `sizes` must have room for 5 numbers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn learn_sizes(sizes: *mut u32) {
    let all = [TOKENS, TOKEN_FEATURES, GLOBAL_FEATURES, KINDS, ACTIONS];
    for (i, size) in all.into_iter().enumerate() {
        unsafe { sizes.add(i).write(size as u32) };
    }
}

/// Creates environments and writes their first observations. Null when the model of the engine cannot be read.
///
/// # Safety
/// `settings` must be valid and `arrays` must have `count` rows.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn learn_new(
    settings: *const Settings,
    count: u32,
    threads: u32,
    seed: u64,
    arrays: *const Arrays,
) -> *mut Vector {
    let Some(config) = (unsafe { (*settings).config() }) else {
        return std::ptr::null_mut();
    };
    let vector = Vector::new(&config, count as usize, threads as usize, seed);
    vector.write(unsafe { (*arrays).rows(vector.len()) });
    Box::into_raw(Box::new(vector))
}

/// # Safety
/// `vector` comes from `learn_new` and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn learn_free(vector: *mut Vector) {
    drop(unsafe { Box::from_raw(vector) });
}

/// # Safety
/// `vector` comes from `learn_new` and `arrays` has a row for each environment.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn learn_teach(vector: *mut Vector, teach: u32, arrays: *const Arrays) {
    let vector = unsafe { &mut *vector };
    vector.set_teach(teach != 0);
    vector.write(unsafe { (*arrays).rows(vector.len()) });
}

/// # Safety
/// `vector` comes from `learn_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn learn_threads(vector: *mut Vector, threads: u32) {
    unsafe { &mut *vector }.set_threads(threads as usize);
}

/// Performs one action per environment, -1 for that of the engine.
///
/// # Safety
/// `vector` comes from `learn_new`; `actions` and `arrays` have a row for each environment.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn learn_step(
    vector: *mut Vector,
    actions: *const i32,
    arrays: *const Arrays,
) {
    let vector = unsafe { &mut *vector };
    let n = vector.len();
    vector.step(unsafe { from_raw_parts(actions, n) }, unsafe {
        (*arrays).rows(n)
    });
}

/// Plays `count` complete runs with the network at `path`, or with the engine alone if it is null. Writes the last ante
/// of each, 9 for a win, and the number of decisions. Returns 0, or 1 when the network or the model cannot be read.
///
/// # Safety
/// The strings must end with 0, `results` must have room for `2 * count` numbers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn learn_evaluate(
    path: *const c_char,
    prefix: *const c_char,
    first: u64,
    count: u32,
    threads: u32,
    settings: *const Settings,
    results: *mut i32,
) -> i32 {
    let text = |s| unsafe { CStr::from_ptr(s) }.to_string_lossy();
    let who = if path.is_null() {
        Opponent::Engine
    } else {
        match Net::load(text(path).as_ref()) {
            Ok(net) => Opponent::Net(Arc::new(net)),
            Err(_) => return 1,
        }
    };
    let Some(config) = (unsafe { (*settings).config() }) else {
        return 1;
    };
    let seeds = first..first + u64::from(count);
    let games = evaluate(&who, &text(prefix), seeds, threads as usize, &config);
    for (i, game) in games.iter().enumerate() {
        unsafe {
            results.add(2 * i).write(game.ante);
            results.add(2 * i + 1).write(game.decisions as i32);
        }
    }
    0
}

/// Runs the network at `path` on observations, to compare it with the trainer. Returns 0, or 1 when it cannot be read.
///
/// # Safety
/// The pointers must lead to `n` rows, `values` and `wins` to `n` numbers and `logits` to `n * ACTIONS`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn learn_infer(
    path: *const c_char,
    n: u32,
    tokens: *const f32,
    kinds: *const i32,
    counts: *const i32,
    globals: *const f32,
    logits: *mut f32,
    values: *mut f32,
    wins: *mut f32,
) -> i32 {
    let path = unsafe { CStr::from_ptr(path) }.to_string_lossy();
    let Ok(net) = Net::load(path.as_ref()) else {
        return 1;
    };
    for i in 0..n as usize {
        let mut seen = Observation::empty();
        unsafe {
            const SIZE: usize = TOKENS * TOKEN_FEATURES;
            seen.count = *counts.add(i) as usize;
            seen.tokens
                .copy_from_slice(from_raw_parts(tokens.add(i * SIZE), SIZE));
            let rows = from_raw_parts(kinds.add(i * TOKENS), TOKENS);
            seen.kinds
                .iter_mut()
                .zip(rows)
                .for_each(|(k, r)| *k = *r as u16);
            let row = from_raw_parts(globals.add(i * GLOBAL_FEATURES), GLOBAL_FEATURES);
            seen.globals.copy_from_slice(row);
            let output = net.run(&seen);
            from_raw_parts_mut(logits.add(i * ACTIONS), ACTIONS).copy_from_slice(&output.logits);
            values.add(i).write(output.value);
            wins.add(i).write(output.win);
        }
    }
    0
}
