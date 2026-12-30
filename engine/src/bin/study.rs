//! Plays runs and writes one line of CSV for every blind that was played, to find out why runs are lost.

use balatro_engine::{Decision, Engine, Model, Samples, View, Weights, play_with};
use balatro_exact::{Action, BlindKind, Hand, Options, Phase, Run};
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const HELP: &str = "study FILE RUNS FIRST PREFIX THREADS [model=FILE] [WEIGHT=VALUE ...]";

/// What is known when a blind starts.
struct Start {
    ante: i32,
    round: u32,
    blind: BlindKind,
    chips: f64,
    dollars: i64,
    power: f64,
    jokers: String,
    hand: Hand,
    level: i32,
    levels: i32,
    cards: usize,
    enhanced: usize,
}

fn start(run: &Run, power: f64) -> Start {
    let state = &run.state;
    let jokers: Vec<String> = state
        .jokers
        .iter()
        .map(|j| {
            format!(
                "{}:{:?}:{:.2}:{:.0}:{:.0}",
                j.kind.info().key,
                j.edition,
                j.x_mult,
                j.mult,
                j.chips
            )
        })
        .collect();
    let main = (0..12)
        .max_by_key(|&i| state.hands[i].played)
        .expect("twelve hands");
    Start {
        ante: state.ante,
        round: state.round,
        blind: state.blind.kind.expect("a blind"),
        chips: state.blind.chips,
        dollars: state.dollars,
        power,
        jokers: jokers.join("|"),
        hand: Hand::ALL[main],
        level: state.hands[main].level,
        levels: state.hands.iter().map(|h| h.level - 1).sum(),
        cards: state.playing_card_count(),
        enhanced: state
            .playing_cards()
            .filter(|c| c.enhancement != balatro_exact::Enhancement::None)
            .count(),
    }
}

fn study(
    number: usize,
    prefix: &str,
    weights: &Weights,
    samples: Samples,
    model: Option<&Arc<Model>>,
) -> String {
    let seed = format!("{prefix}{number}");
    let mut run = Run::new(&seed, &Options::default());
    let mut engine = Engine::new(weights, samples, number as u64);
    if let Some(model) = model {
        engine = engine.with_model(model.clone());
    }
    let mut meter = Engine::new(weights, samples, 7);
    let mut now: Option<Start> = None;
    let mut lines: Vec<String> = Vec::new();
    let (mut rerolls, mut bought, mut skips) = (0, 0, 0);
    let mut close = |start: Start, run: &Run, beaten: bool, rerolls: i32, bought: i32| {
        let s = &run.state;
        lines.push(format!(
            "{seed},{},{},{:?},{},{},{},{:.3},{:?},{},{},{},{},{},{},{},{},{},{}",
            start.ante,
            start.round,
            start.blind,
            start.chips,
            s.chips,
            i32::from(beaten),
            start.power,
            start.hand,
            start.level,
            start.levels,
            start.cards,
            start.enhanced,
            start.dollars,
            s.hands_left,
            s.discards_left,
            rerolls,
            bought,
            start.jokers
        ));
    };
    let end = play_with(&mut run, &mut engine, |run, decision| {
        let next_round = now.as_ref().is_some_and(|n| n.round != run.state.round);
        if (next_round || run.phase == Phase::CashOut)
            && let Some(start) = now.take()
        {
            close(start, run, true, rerolls, bought);
            (rerolls, bought) = (0, 0);
        }
        match decision {
            Decision::Act(Action::Reroll) => rerolls += 1,
            Decision::Act(Action::Buy(_) | Action::Open(_) | Action::Redeem(_)) => bought += 1,
            Decision::Act(Action::SkipBlind) => skips += 1,
            _ => {}
        }
        if run.phase == Phase::Hand
            && now.is_none()
            && matches!(
                decision,
                Decision::Act(Action::Play(_) | Action::Discard(_))
            )
        {
            now = Some(start(run, meter.power(&View::new(run))));
        }
    });
    if let Some(start) = now.take() {
        close(start, &run, end.won, rerolls, bought);
    }
    let mut text = String::new();
    for line in lines {
        text += &format!("{},{},{skips},{line}\n", i32::from(end.won), end.ante);
    }
    text
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, runs, first, prefix, threads, rest @ ..] = &args[..] else {
        eprintln!("{HELP}");
        std::process::exit(2);
    };
    let number = |text: &String| text.parse::<usize>().expect("a number");
    let (runs, first, threads) = (number(runs), number(first), number(threads));
    let mut weights = Weights::default();
    let mut model = None;
    for change in rest {
        let (key, value) = change.split_once('=').expect("WEIGHT=VALUE");
        if key == "model" {
            let bytes = std::fs::read(value).expect("the model can be read");
            model = Some(Arc::new(Model::from_bytes(&bytes).expect("a model")));
            continue;
        }
        let value = value.parse().expect("a number");
        weights.set(key, value).expect("a weight");
    }
    let next = AtomicUsize::new(0);
    let parts: Vec<Vec<(usize, String)>> = std::thread::scope(|scope| {
        let work = || {
            let mut done = Vec::new();
            loop {
                let n = next.fetch_add(1, Ordering::Relaxed);
                if n >= runs {
                    return done;
                }
                done.push((
                    n,
                    study(
                        first + n,
                        prefix,
                        &weights,
                        Samples::default(),
                        model.as_ref(),
                    ),
                ));
            }
        };
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        let joined = threads.into_iter().map(|t| t.join().expect("a run failed"));
        joined.collect()
    });
    let mut all: Vec<(usize, String)> = parts.into_iter().flatten().collect();
    all.sort_unstable();
    let mut out = std::fs::File::create(file).expect("the file can be written");
    writeln!(
        out,
        "won,end_ante,skips,seed,ante,round,blind,need,scored,beaten,power,hand,level,levels,cards,enhanced,\
         dollars,hands_left,discards_left,rerolls,bought,jokers"
    )
    .expect("written");
    for (_, text) in all {
        out.write_all(text.as_bytes()).expect("written");
    }
}
