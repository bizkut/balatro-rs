//! Times scoring of one play with 5 jokers, on a fixed state.

#[path = "../tests/common/mod.rs"]
mod common;

use balatro_exact::JokerKind::*;
use balatro_exact::Suit::*;
use balatro_exact::*;
use criterion::{Criterion, black_box, criterion_group, criterion_main};

fn run_state() -> RunState {
    let jokers = [Blueprint, Fibonacci, SockAndBuskin, Baron, CrazyJoker];
    // A straight with a face card, then two kings and an ace.
    let mut state = common::first_round(
        &jokers,
        &[
            (7, Spades),
            (8, Spades),
            (9, Hearts),
            (10, Spades),
            (11, Spades),
            (13, Spades),
            (13, Hearts),
            (14, Clubs),
        ],
    );
    state.hand[1].enhancement = Enhancement::Mult;
    state.hand[2].seal = Seal::Red;
    state.hand[3].edition = Edition::Polychrome;
    state.hand[5].enhancement = Enhancement::Steel;
    state
}

fn bench(c: &mut Criterion) {
    let state = run_state();
    let mut scorer = Scorer::new(&state);
    println!("{:?}", scorer.evaluate(&[0, 1, 2, 3, 4], &mut Low));
    c.bench_function("evaluate one play, 5 jokers", |b| {
        b.iter(|| scorer.evaluate(black_box(&[0, 1, 2, 3, 4]), &mut Low))
    });
    c.bench_function("prepare a state, 5 jokers", |b| {
        b.iter(|| Scorer::new(black_box(&state)).rules())
    });
    let plays: Vec<Vec<usize>> = (1u32..256)
        .filter(|m| m.count_ones() <= 5)
        .map(|m| (0..8).filter(|i| m & 1 << i != 0).collect())
        .collect();
    c.bench_function("best of all 218 plays", |b| {
        b.iter(|| {
            let mut scorer = Scorer::new(black_box(&state));
            plays
                .iter()
                .map(|p| scorer.evaluate(p, &mut Low).score)
                .fold(0.0, f64::max)
        })
    });
}

criterion_group!(benches, bench);
criterion_main!(benches);
