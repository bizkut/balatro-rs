//! Measures how well hands are played: hard blinds out of many runs, each played with many orders of the deck.

use balatro_engine::{Decision, Engine, Model, Samples, View, Weights, play_with};
use balatro_exact::{Action, Options, Phase, Run};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

const HELP: &str = "\
hands [options]
  --runs N         runs from which the blinds come (600)
  --seed PREFIX    prefix of their seeds (HANDS)
  --model FILE     what decides between the rounds of those runs
  --worlds N       orders of the deck for every blind (16)
  --threads N      (3)
  --try K=V,K=V    weights or sample counts to compare with the defaults; repeat for more
  --search N       compare with a slow search that tries every choice on this many decks
  --search-all N   the same with every possible play and discard";

/// Plays the blind that comes next with another future. Whether it is beaten.
fn beats(run: &Run, weights: &Weights, samples: Samples, world: usize) -> bool {
    let mut run = run.clone();
    run.reseed(&format!("WORLD{world}"));
    let mut engine = Engine::new(weights, samples, world as u64);
    let mut next = Some(Decision::Act(Action::SelectBlind));
    while let Some(decision) = next {
        decision.perform(&mut run).expect("a possible decision");
        if run.phase != Phase::Hand || run.won {
            return run.phase != Phase::Over;
        }
        next = engine.decide(&View::new(&run));
    }
    false
}

/// Another order of the deck. This is only for measuring: cards that lie face down stay what they are.
fn shuffle(run: &mut Run, seed: u64) {
    run.reseed(&format!("S{seed}"));
    let mut state = seed;
    for i in (1..run.state.deck.len()).rev() {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (state ^ state >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        run.state
            .deck
            .swap(i, ((z ^ z >> 31) % (i as u64 + 1)) as usize);
    }
}

/// Whether the quick engine beats the blind after this action.
fn finishes(run: &Run, action: Action, weights: &Weights, seed: u64) -> bool {
    let quick = Samples {
        draw: 10,
        discards: 0,
        ..Samples::default()
    };
    let mut run = run.clone();
    shuffle(&mut run, seed);
    let mut engine = Engine::new(weights, quick, seed);
    let mut next = Some(Decision::Act(action));
    while let Some(decision) = next {
        if decision.perform(&mut run).is_err() {
            return false;
        }
        if run.phase != Phase::Hand || run.won {
            return run.phase != Phase::Over;
        }
        next = engine.decide(&View::new(&run));
    }
    false
}

/// Plays a blind slowly: every choice of the engine, or with `wide` every possible one, is tried on many decks.
fn searches(run: &Run, weights: &Weights, world: usize, decks: u64, wide: bool) -> bool {
    let mut run = run.clone();
    run.reseed(&format!("WORLD{world}"));
    let mut engine = Engine::new(weights, Samples::default(), world as u64);
    let mut next = Some(Decision::Act(Action::SelectBlind));
    let mut step = 0;
    while let Some(decision) = next {
        decision.perform(&mut run).expect("a possible decision");
        if run.phase != Phase::Hand || run.won {
            return run.phase != Phase::Over;
        }
        next = engine.decide(&View::new(&run));
        step += 1;
        let Some(Decision::Act(own @ (Action::Play(_) | Action::Discard(_)))) = next else {
            continue;
        };
        let mut all: Vec<Action> = engine
            .consider_hand(&View::new(&run), false)
            .iter()
            .map(|choice| choice.action)
            .collect();
        if all.len() < 2 {
            continue;
        }
        if wide {
            run.legal_actions(&mut all);
            all.retain(|a| matches!(a, Action::Play(_) | Action::Discard(_)));
        }
        all.retain(|a| *a != own);
        let rate = |action, from: u64, to: u64| {
            let seed = |deck| (world as u64) << 40 | step << 32 | deck;
            let won = (from..to).filter(|&d| finishes(&run, action, weights, seed(d)));
            won.count() as f64
        };
        let mut rated: Vec<(f64, Action)> = Vec::new();
        for action in std::iter::once(own).chain(all) {
            rated.push((rate(action, 0, decks / 4), action));
        }
        rated.sort_by(|a, b| b.0.total_cmp(&a.0));
        rated.truncate(if wide { 16 } else { 6 });
        if rated.iter().all(|(_, a)| *a != own) {
            rated.push((rate(own, 0, decks / 4), own));
        }
        for (sum, action) in &mut rated {
            *sum += rate(*action, decks / 4, decks) + if *action == own { 0.5 } else { 0.0 };
        }
        let best = rated.iter().max_by(|a, b| a.0.total_cmp(&b.0));
        next = best.map(|(_, action)| Decision::Act(*action));
    }
    false
}

/// Does `work` for all numbers below `count` and returns the results in order.
fn on_threads<T: Send>(threads: usize, count: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let one = || {
        let mut done = Vec::new();
        loop {
            let n = next.fetch_add(1, Ordering::Relaxed);
            if n >= count {
                return done;
            }
            done.push((n, work(n)));
        }
    };
    let mut all: Vec<(usize, T)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(one)).collect();
        let joined = threads
            .into_iter()
            .flat_map(|t| t.join().expect("no panic"));
        joined.collect()
    });
    all.sort_unstable_by_key(|(n, _)| *n);
    all.into_iter().map(|(_, result)| result).collect()
}

fn main() {
    let (mut runs, mut prefix, mut worlds, mut threads) = (600, String::from("HANDS"), 16, 3);
    let mut model = None;
    let mut tries = vec![(
        String::from("defaults"),
        Weights::default(),
        Samples::default(),
        None,
    )];
    let mut args = std::env::args().skip(1);
    while let Some(name) = args.next() {
        let Some(value) = args.next() else {
            println!("{HELP}");
            return;
        };
        let number = || value.parse::<usize>().expect("a number");
        match name.as_str() {
            "--runs" => runs = number(),
            "--worlds" => worlds = number(),
            "--threads" => threads = number(),
            "--seed" => prefix = value,
            "--model" => {
                let bytes = std::fs::read(&value).expect("the model can be read");
                model = Some(Arc::new(Model::from_bytes(&bytes).expect("a model")));
            }
            "--try" => {
                let (mut weights, mut samples) = (Weights::default(), Samples::default());
                for change in value.split(',') {
                    let (key, to) = change.split_once('=').expect("K=V");
                    let count = to.parse().unwrap_or(0);
                    if !samples.set(key, count) {
                        let to = to.parse().expect("a number");
                        weights.set(key, to).expect("a weight or sample count");
                    }
                }
                tries.push((value, weights, samples, None));
            }
            "--search" | "--search-all" => tries.push((
                format!("{name} {value}"),
                Weights::default(),
                Samples::default(),
                Some((number() as u64, name == "--search-all")),
            )),
            _ => panic!("unknown option {name}\n{HELP}"),
        }
    }
    let (weights, samples) = (Weights::default(), Samples::default());
    let found = on_threads(threads, runs, |n| {
        let mut run = Run::new(&format!("{prefix}{n}"), &Options::default());
        let mut engine = Engine::new(&weights, samples, n as u64);
        if let Some(model) = &model {
            engine = engine.with_model(model.clone());
        }
        let mut starts = Vec::new();
        play_with(&mut run, &mut engine, |run, decision| {
            if *decision == Decision::Act(Action::SelectBlind) {
                starts.push(run.clone());
            }
        });
        // Only blinds that are not sure to be beaten tell anything.
        starts.retain(|run| !(1000..1006).all(|world| beats(run, &weights, samples, world)));
        starts
    });
    let blinds: Vec<Run> = found.into_iter().flatten().collect();
    println!("{} hard blinds, {worlds} decks each", blinds.len());
    let mut first: Vec<f64> = Vec::new();
    for (name, weights, samples, search) in &tries {
        let start = Instant::now();
        let rates = on_threads(threads, blinds.len(), |n| {
            let won = (0..worlds).filter(|&world| match search {
                Some((decks, wide)) => searches(&blinds[n], weights, world, *decks, *wide),
                None => beats(&blinds[n], weights, *samples, world),
            });
            won.count() as f64 / worlds as f64
        });
        if first.is_empty() {
            first.clone_from(&rates);
        }
        let count = rates.len() as f64;
        let mean = rates.iter().sum::<f64>() / count;
        let gains = || rates.iter().zip(&first).map(|(a, b)| a - b);
        let gain = gains().sum::<f64>() / count;
        let error = (gains().map(|g| (g - gain).powi(2)).sum::<f64>() / count / count).sqrt();
        println!(
            "{:6.2}% beaten  {:+.2} +- {:.2}  {:5.1} s  {name}",
            100.0 * mean,
            100.0 * gain,
            196.0 * error,
            start.elapsed().as_secs_f64()
        );
    }
}
