//! Times complete runs with random legal actions.

use balatro_exact::*;
use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;

/// A tiny random number generator (xorshift), so that the runs are always the same.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Plays until the run is lost or `most` steps are done. Kinds of actions are equally likely, so the many ways to
/// select cards do not crowd out the rest. Returns the number of steps.
fn play(run: &mut Run, random: &mut Random, actions: &mut Vec<Action>, most: usize) -> usize {
    for step in 0..most {
        if run.phase == Phase::Over {
            return step;
        }
        run.legal_actions(actions);
        let Some(first) = (!actions.is_empty()).then(|| actions[random.below(actions.len())])
        else {
            return step;
        };
        let mut action = first;
        if run.phase != Phase::Hand && random.below(4) == 0 {
            action = actions[0];
        }
        run.step(action).expect("legal");
    }
    most
}

fn bench(c: &mut Criterion) {
    let options = Options::default();
    let mut actions = Vec::new();

    let mut random = Random(1);
    let mut late = Run::new("BENCH", &options);
    late.grant_dollars(1000);
    for hand in Hand::ALL {
        late.grant_levels(hand, 100);
    }
    play(&mut late, &mut random, &mut actions, 100);
    println!(
        "run in the middle: {:?}, round {}",
        late.phase, late.state.round
    );

    c.bench_function("new run", |b| {
        b.iter(|| Run::new(black_box("BENCH"), &options))
    });
    c.bench_function("clone a run", |b| b.iter(|| black_box(&late).clone()));
    c.bench_function("list legal actions of 8 cards", |b| {
        let mut run = Run::new("BENCH", &options);
        run.step(Action::SelectBlind).expect("legal");
        b.iter(|| black_box(&run).legal_actions(&mut actions))
    });
    c.bench_function("play a hand", |b| {
        let mut run = Run::new("BENCH", &options);
        run.step(Action::SelectBlind).expect("legal");
        b.iter_batched(
            || run.clone(),
            |mut run| {
                run.step(Action::Play(0b11111)).expect("legal");
                run
            },
            criterion::BatchSize::SmallInput,
        )
    });

    let (mut steps, mut runs) = (0, 0);
    let start = std::time::Instant::now();
    while start.elapsed().as_millis() < 2000 {
        runs += 1;
        let mut run = Run::new(&format!("R{runs}"), &options);
        steps += play(&mut run, &mut random, &mut actions, 10_000);
    }
    let seconds = start.elapsed().as_secs_f64();
    println!(
        "random runs: {:.0} runs/s, {:.0} steps/s including the list of legal actions",
        runs as f64 / seconds,
        steps as f64 / seconds
    );
}

criterion_group!(benches, bench);
criterion_main!(benches);
