//! Plays many complete runs and reports how well the engine does, or whether other weights do better.

use balatro_engine::{End, Engine, Model, Samples, Weights, play};
use balatro_exact::{BackKind, Options, Run};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const HELP: &str = "\
tune [options]
  --runs N              complete runs to play (1000)
  --first N             number of the first run (1); seeds are the prefix and the number
  --seed PREFIX         prefix of the seeds (TUNE)
  --threads N           (4)
  --deck NAME           red, blue, ... (red)
  --stake N             1 White to 8 Gold (1)
  --set KEY=VALUE       a weight, such as weak=45, flat.j_egg=3, income.j_golden=4, project.j_ramen=-0.3,
                        voucher.v_hone=9 or consumable.c_death=4
  --samples KEY=N       a sample count: build, outlook, draw, order, hidden, hidden_plays, luck, plays, plays_filled,
                        discards, search
  --vs KEY=VALUE        play every run a second time with this weight changed as well, and compare
  --vs-samples KEY=N    the same with a sample count
  --model FILE          what decides between the rounds: a model made by `learn`, `standard` or `none` for the rules
                        (standard)
  --vs-model FILE       play every run a second time with this model
  --csv FILE            write the result of every run
  --weights             list the weights and stop";

#[derive(Clone)]
struct Setup {
    weights: Weights,
    samples: Samples,
    model: Option<Arc<Model>>,
}

impl Setup {
    fn set_model(&mut self, path: &str) -> Result<(), String> {
        self.model = match path {
            "none" => None,
            "standard" => Some(Model::standard()),
            _ => {
                let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
                let model = Model::from_bytes(&bytes).ok_or(format!("{path} is no model"))?;
                Some(Arc::new(model))
            }
        };
        Ok(())
    }

    fn set_weight(&mut self, text: &str) -> Result<(), String> {
        let (key, value) = pair(text)?;
        self.weights.set(key, value).map_err(|e| e.to_string())
    }

    fn set_samples(&mut self, text: &str) -> Result<(), String> {
        let (key, value): (_, usize) = pair(text)?;
        if self.samples.set(key, value) {
            Ok(())
        } else {
            Err(format!("no such sample count: {text}"))
        }
    }
}

struct Args {
    runs: usize,
    first: usize,
    prefix: String,
    threads: usize,
    options: Options,
    setups: Vec<Setup>,
    csv: Option<String>,
}

fn pair<T: std::str::FromStr>(text: &str) -> Result<(&str, T), String> {
    let (key, value) = text.split_once('=').ok_or("KEY=VALUE expected")?;
    let value = value
        .parse()
        .map_err(|_| format!("{value} is not a number"))?;
    Ok((key, value))
}

fn number<T: std::str::FromStr>(text: &str) -> Result<T, String> {
    text.parse().map_err(|_| format!("{text} is not a number"))
}

/// Reads the arguments; `None` when only help was wanted.
fn read_args(mut list: impl Iterator<Item = String>) -> Result<Option<Args>, String> {
    let mut args = Args {
        runs: 1000,
        first: 1,
        prefix: String::from("TUNE"),
        threads: 4,
        options: Options::default(),
        setups: Vec::new(),
        csv: None,
    };
    let mut base = Setup {
        weights: Weights::default(),
        samples: Samples::default(),
        model: Some(Model::standard()),
    };
    let mut changes = Vec::new();
    while let Some(name) = list.next() {
        if name == "--help" || name == "-h" {
            println!("{HELP}");
            return Ok(None);
        }
        if name == "--weights" {
            println!("{:#?}", base.weights);
            return Ok(None);
        }
        let value = list.next().ok_or(format!("{name} needs a value"))?;
        match name.as_str() {
            "--runs" => args.runs = number(&value)?,
            "--first" => args.first = number(&value)?,
            "--seed" => args.prefix = value,
            "--threads" => args.threads = number(&value)?,
            "--deck" => {
                let key = format!("b_{}", value.to_lowercase());
                args.options.deck = BackKind::from_key(&key).ok_or(format!("no deck {value}"))?;
            }
            "--stake" => args.options.stake = number(&value)?,
            "--set" => base.set_weight(&value)?,
            "--samples" => base.set_samples(&value)?,
            "--model" => base.set_model(&value)?,
            "--vs" | "--vs-samples" | "--vs-model" => changes.push((name, value)),
            "--csv" => args.csv = Some(value),
            _ => return Err(format!("unknown option {name}")),
        }
    }
    if args.runs == 0 || args.threads == 0 || !(1..=8).contains(&args.options.stake) {
        return Err(String::from(
            "runs and threads start at 1, stakes go from 1 to 8",
        ));
    }
    args.setups.push(base);
    if !changes.is_empty() {
        let mut other = args.setups[0].clone();
        for (name, value) in changes {
            match name.as_str() {
                "--vs" => other.set_weight(&value)?,
                "--vs-model" => other.set_model(&value)?,
                _ => other.set_samples(&value)?,
            }
        }
        args.setups.push(other);
    }
    Ok(Some(args))
}

#[derive(Clone, Copy)]
struct Played {
    end: End,
    time: Duration,
}

/// Plays all runs with all setups. The results do not depend on the number of threads.
fn play_all(args: &Args) -> Vec<Vec<Played>> {
    let count = args.runs * args.setups.len();
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let job = next.fetch_add(1, Ordering::Relaxed);
            if job >= count {
                return done;
            }
            let number = args.first + job / args.setups.len();
            let setup = &args.setups[job % args.setups.len()];
            let start = Instant::now();
            let mut run = Run::new(&format!("{}{number}", args.prefix), &args.options);
            let mut engine = Engine::new(&setup.weights, setup.samples, number as u64);
            if let Some(model) = &setup.model {
                engine = engine.with_model(model.clone());
            }
            let end = play(&mut run, &mut engine);
            let time = start.elapsed();
            done.push((job, Played { end, time }));
        }
    };
    let mut all: Vec<(usize, Played)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..args.threads).map(|_| scope.spawn(work)).collect();
        let results = threads.into_iter();
        results
            .flat_map(|t| t.join().expect("a run failed"))
            .collect()
    });
    all.sort_unstable_by_key(|(job, _)| *job);
    let of = |s| all.iter().skip(s).step_by(args.setups.len());
    (0..args.setups.len())
        .map(|s| of(s).map(|(_, played)| *played).collect())
        .collect()
}

/// Mean and its standard error.
fn mean(values: impl Iterator<Item = f64> + Clone) -> (f64, f64) {
    let n = values.clone().count() as f64;
    let mean = values.clone().sum::<f64>() / n;
    let squares: f64 = values.map(|v| (v - mean).powi(2)).sum();
    (mean, (squares / (n - 1.0).max(1.0) / n).sqrt())
}

/// 95 % interval of a rate (Wilson).
fn interval(hits: usize, n: usize) -> (f64, f64) {
    const Z: f64 = 1.96;
    let (n, rate) = (n as f64, hits as f64 / n as f64);
    let scale = 1.0 + Z * Z / n;
    let center = (rate + Z * Z / (2.0 * n)) / scale;
    let half = Z * (rate * (1.0 - rate) / n + Z * Z / (4.0 * n * n)).sqrt() / scale;
    ((center - half).max(0.0), (center + half).min(1.0))
}

fn report(played: &[Played]) {
    let n = played.len();
    let wins = played.iter().filter(|p| p.end.won).count();
    let (low, high) = interval(wins, n);
    println!(
        "won           {wins} of {n}: {:.2}% (95% interval {:.2}% to {:.2}%)",
        100.0 * wins as f64 / n as f64,
        100.0 * low,
        100.0 * high
    );
    let (ante, error) = mean(played.iter().map(|p| f64::from(p.end.ante)));
    println!(
        "average ante  {ante:.3} +- {:.3} (a win counts as 9)",
        1.96 * error
    );
    println!("lost at ante");
    let last = played.iter().map(|p| p.end.ante).max().unwrap_or(0);
    let first = played.iter().map(|p| p.end.ante).min().unwrap_or(0).min(1);
    for ante in first..=last {
        let count = played.iter().filter(|p| p.end.ante == ante).count();
        let name = if ante == 9 {
            String::from("won")
        } else {
            ante.to_string()
        };
        let bar = "#".repeat((count * 60).div_ceil(n));
        println!(
            "  {name:>3} {count:6} {:5.1}% {bar}",
            100.0 * count as f64 / n as f64
        );
    }
    let mut times: Vec<f64> = played.iter().map(|p| p.time.as_secs_f64() * 1e3).collect();
    times.sort_unstable_by(f64::total_cmp);
    let (average, _) = mean(times.iter().copied());
    println!(
        "time per run  median {:.1} ms, mean {average:.1} ms, longest {:.1} ms",
        times[n / 2],
        times[n - 1]
    );
}

/// Differences between two setups that played the same seeds.
fn compare(a: &[Played], b: &[Played]) {
    let pairs = || a.iter().zip(b);
    let won = |p: &Played| f64::from(u8::from(p.end.won));
    let (wins, error) = mean(pairs().map(|(a, b)| won(b) - won(a)));
    let only = |x: bool| {
        pairs()
            .filter(|(a, b)| a.end.won != b.end.won && b.end.won == x)
            .count()
    };
    println!("\ndifference, second minus first, on the same seeds (95% interval)");
    println!(
        "  win rate      {:+.2}% +- {:.2}%   only the second won {}, only the first {}",
        100.0 * wins,
        196.0 * error,
        only(true),
        only(false)
    );
    let (ante, error) = mean(pairs().map(|(a, b)| f64::from(b.end.ante - a.end.ante)));
    let z = if error > 0.0 { ante / error } else { 0.0 };
    println!(
        "  average ante  {ante:+.3} +- {:.3}   {z:+.1} standard errors",
        1.96 * error
    );
}

fn main() {
    let args = match read_args(std::env::args().skip(1)) {
        Ok(Some(args)) => args,
        Ok(None) => return,
        Err(error) => {
            eprintln!("{error}\n\n{HELP}");
            std::process::exit(2);
        }
    };
    let start = Instant::now();
    let results = play_all(&args);
    let seconds = start.elapsed().as_secs_f64();
    let deck = args.options.deck.info().name;
    println!(
        "{deck}, stake {}, seeds {}{} to {}{}",
        args.options.stake,
        args.prefix,
        args.first,
        args.prefix,
        args.first + args.runs - 1
    );
    for (n, played) in results.iter().enumerate() {
        if results.len() > 1 {
            println!("\n{}", ["first", "second"][n]);
        }
        report(played);
    }
    if let [a, b] = &results[..] {
        compare(a, b);
    }
    let games = args.runs * args.setups.len();
    println!(
        "\n{games} games in {seconds:.1} s with {} threads: {:.1} games per second",
        args.threads,
        games as f64 / seconds
    );
    if let Some(path) = &args.csv {
        let mut text = String::from("setup,seed,won,ante,round,decisions\n");
        for (n, played) in results.iter().enumerate() {
            for (p, number) in played.iter().zip(args.first..) {
                let e = p.end;
                let won = u8::from(e.won);
                let seed = format!("{}{number}", args.prefix);
                text += &format!(
                    "{},{seed},{won},{},{},{}\n",
                    n + 1,
                    e.ante,
                    e.round,
                    e.decisions
                );
            }
        }
        if let Err(error) = std::fs::write(path, text) {
            eprintln!("{path}: {error}");
            std::process::exit(1);
        }
    }
}
