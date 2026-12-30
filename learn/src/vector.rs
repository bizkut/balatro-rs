use crate::observe::{ACTIONS, GLOBAL_FEATURES, TOKEN_FEATURES, TOKENS};
use crate::{Config, Env};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Where the numbers of all environments go, one row each. The sizes are those in `observe`.
pub struct Rows<'a> {
    pub tokens: &'a mut [f32],
    pub kinds: &'a mut [i32],
    pub counts: &'a mut [i32],
    pub globals: &'a mut [f32],
    /// 1 for possible actions.
    pub masks: &'a mut [u8],
    /// What the engine would do, -1 when it was not asked.
    pub advice: &'a mut [i32],
    pub rewards: &'a mut [f32],
    /// 0, or how the last run ended: 1 lost, 2 won, 3 truncated.
    pub ends: &'a mut [u8],
    /// Ante and decisions of a run that ended.
    pub finals: &'a mut [i32],
}

struct Row<'a> {
    tokens: &'a mut [f32],
    kinds: &'a mut [i32],
    count: &'a mut i32,
    globals: &'a mut [f32],
    mask: &'a mut [u8],
    advice: &'a mut i32,
    reward: &'a mut f32,
    end: &'a mut u8,
    last: &'a mut [i32],
}

impl Row<'_> {
    fn write(&mut self, env: &Env) {
        let seen = env.observation();
        self.tokens.copy_from_slice(&seen.tokens);
        for (to, kind) in self.kinds.iter_mut().zip(seen.kinds) {
            *to = i32::from(kind);
        }
        *self.count = seen.count as i32;
        self.globals.copy_from_slice(&seen.globals);
        for (to, action) in self.mask.iter_mut().zip(&seen.actions) {
            *to = u8::from(action.is_some());
        }
        *self.advice = env.advice().map_or(-1, |action| action as i32);
    }
}

impl<'a> Rows<'a> {
    fn split(self) -> impl Iterator<Item = Row<'a>> {
        let rows = self
            .tokens
            .as_chunks_mut::<{ TOKENS * TOKEN_FEATURES }>()
            .0
            .iter_mut();
        let rows = rows.zip(self.kinds.as_chunks_mut::<TOKENS>().0);
        let rows = rows.zip(self.counts);
        let rows = rows.zip(self.globals.as_chunks_mut::<GLOBAL_FEATURES>().0);
        let rows = rows.zip(self.masks.as_chunks_mut::<ACTIONS>().0);
        let ends = self.advice.iter_mut().zip(self.rewards).zip(self.ends);
        let ends = ends.zip(self.finals.as_chunks_mut::<2>().0);
        rows.zip(ends).map(
            |(((((tokens, kinds), count), globals), mask), (((advice, reward), end), last))| Row {
                tokens,
                kinds,
                count,
                globals,
                mask,
                advice,
                reward,
                end,
                last,
            },
        )
    }
}

/// Many environments that take their steps at the same time on a few threads. The results do not depend on the
/// number of threads.
pub struct Vector {
    envs: Vec<Env>,
    threads: usize,
}

impl Vector {
    pub fn new(config: &Config, count: usize, threads: usize, seed: u64) -> Self {
        let mut random = crate::random::Random::new(seed);
        Vector {
            envs: (0..count)
                .map(|_| Env::new(config, random.next()))
                .collect(),
            threads: threads.max(1),
        }
    }

    pub fn set_threads(&mut self, threads: usize) {
        self.threads = threads.max(1);
    }

    pub fn len(&self) -> usize {
        self.envs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.envs.is_empty()
    }

    pub fn envs(&self) -> &[Env] {
        &self.envs
    }

    /// Whether the engine is asked what it would do.
    pub fn set_teach(&mut self, teach: bool) {
        self.envs.iter_mut().for_each(|env| env.set_teach(teach));
    }

    pub fn write(&self, rows: Rows) {
        for (env, mut row) in self.envs.iter().zip(rows.split()) {
            row.write(env);
        }
    }

    /// One action for every environment; -1 does what the engine would do.
    ///
    /// # Panics
    /// When an action is not possible.
    pub fn step(&mut self, actions: &[i32], rows: Rows) {
        assert_eq!(actions.len(), self.envs.len(), "one action each");
        let jobs = self.envs.iter_mut().zip(actions).zip(rows.split());
        let jobs: Vec<_> = jobs.map(|job| Mutex::new(Some(job))).collect();
        let next = AtomicUsize::new(0);
        let work = || {
            while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                let taken = job.lock().expect("no job fails twice").take();
                let ((env, &action), mut row) = taken.expect("every job is taken once");
                let action = usize::try_from(action).ok().or(env.advice());
                let outcome = env.step(action.expect("the engine was asked"));
                *row.reward = outcome.reward;
                let end = outcome.finished;
                *row.end = end.map_or(0, |end| match (end.won, end.truncated) {
                    (true, _) => 2,
                    (false, true) => 3,
                    (false, false) => 1,
                });
                let numbers = end.map_or([0, 0], |end| [end.ante, end.decisions as i32]);
                row.last.copy_from_slice(&numbers);
                row.write(env);
            }
        };
        std::thread::scope(|scope| {
            (1..self.threads).for_each(|_| {
                scope.spawn(work);
            });
            work();
        });
    }
}
