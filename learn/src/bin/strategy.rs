//! Measures how well a trained network plays complete runs, next to the engine on the same seeds.

use balatro_engine::{Model, Samples};
use balatro_exact::{BackKind, Options};
use balatro_learn::{Config, Game, Net, Opponent, Unlocks, Vector, evaluate, replay};
use std::sync::Arc;
use std::time::Instant;

const HELP: &str = "\
strategy [options]
  --net FILE            an exported network; without it only the engine plays
  --runs N              complete runs to play (1000)
  --first N             number of the first run (1); seeds are the prefix and the number
  --seed PREFIX         prefix of the seeds (HELDOUT0, which never appears in training)
  --threads N           (4)
  --deck NAME           red, blue, ... (red)
  --stake N             1 White to 8 Gold (1)
  --unlocks NAME        all, fresh or random (all)
  --model FILE          let the engine judge win chances with this model
  --samples KEY=N       a sample count of the engine, see balatro-engine
  --search N            try the engine's plays and discards on N orders of the deck, which takes long (0)
  --alone               do not play the seeds with the engine as well
  --csv FILE            write the result of every run
  --bench N             instead measure N steps of 256 environments that do what the engine says";

struct Args {
    net: Option<String>,
    runs: u64,
    first: u64,
    prefix: String,
    threads: usize,
    alone: bool,
    csv: Option<String>,
    bench: usize,
    config: Config,
}

fn number<T: std::str::FromStr>(text: &str) -> Result<T, String> {
    text.parse().map_err(|_| format!("{text} is not a number"))
}

fn read_args(mut list: impl Iterator<Item = String>) -> Result<Option<Args>, String> {
    let mut args = Args {
        net: None,
        runs: 1000,
        first: 1,
        prefix: String::from("HELDOUT0"),
        threads: 4,
        alone: false,
        csv: None,
        bench: 0,
        config: Config {
            unlocks: Unlocks::All,
            samples: Samples::default(),
            ..Config::default()
        },
    };
    while let Some(name) = list.next() {
        match name.as_str() {
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(None);
            }
            "--alone" => {
                args.alone = true;
                continue;
            }
            _ => {}
        }
        let value = list.next().ok_or(format!("{name} needs a value"))?;
        match name.as_str() {
            "--net" => args.net = Some(value),
            "--runs" => args.runs = number(&value)?,
            "--first" => args.first = number(&value)?,
            "--seed" => args.prefix = value,
            "--threads" => args.threads = number(&value)?,
            "--deck" => {
                let key = format!("b_{}", value.to_lowercase());
                let deck = BackKind::from_key(&key).ok_or(format!("no deck {value}"))?;
                args.config.options = Options {
                    deck,
                    ..args.config.options
                };
            }
            "--stake" => args.config.options.stake = number(&value)?,
            "--unlocks" => {
                args.config.unlocks = match value.as_str() {
                    "all" => Unlocks::All,
                    "fresh" => Unlocks::Fresh,
                    "random" => Unlocks::Random,
                    _ => return Err(format!("no unlocks {value}")),
                }
            }
            "--model" => {
                let bytes = std::fs::read(&value).map_err(|error| format!("{value}: {error}"))?;
                let model = Model::from_bytes(&bytes).ok_or(format!("{value} is no model"))?;
                args.config.model = Some(Arc::new(model));
            }
            "--search" => args.config.search = number(&value)?,
            "--samples" => {
                let (key, n) = value.split_once('=').ok_or("KEY=N expected")?;
                if !args.config.samples.set(key, number(n)?) {
                    return Err(format!("no sample count {key}"));
                }
            }
            "--csv" => args.csv = Some(value),
            "--bench" => args.bench = number(&value)?,
            _ => return Err(format!("unknown option {name}")),
        }
    }
    if args.runs == 0 || args.threads == 0 || !(1..=8).contains(&args.config.options.stake) {
        return Err(String::from(
            "runs and threads start at 1, stakes go from 1 to 8",
        ));
    }
    Ok(Some(args))
}

/// Mean and half of its 95 % interval.
fn mean(values: impl Iterator<Item = f64> + Clone) -> (f64, f64) {
    let n = values.clone().count() as f64;
    let mean = values.clone().sum::<f64>() / n;
    let squares: f64 = values.map(|v| (v - mean).powi(2)).sum();
    (mean, 1.96 * (squares / (n - 1.0).max(1.0) / n).sqrt())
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

fn won(game: &Game) -> f64 {
    f64::from(u8::from(game.won))
}

fn report(name: &str, games: &[Game], seconds: f64) {
    let n = games.len();
    let wins = games.iter().filter(|g| g.won).count();
    let (low, high) = interval(wins, n);
    let (ante, error) = mean(games.iter().map(|g| f64::from(g.ante)));
    println!(
        "{name}\n  won           {wins} of {n}: {:.2}% (95% interval {:.2}% to {:.2}%)",
        100.0 * wins as f64 / n as f64,
        100.0 * low,
        100.0 * high
    );
    println!("  average ante  {ante:.3} +- {error:.3} (a win counts as 9)");
    print!("  lost at ante ");
    for ante in 0..=8 {
        let count = games.iter().filter(|g| g.ante == ante).count();
        print!(" {ante}: {:.1}%", 100.0 * count as f64 / n as f64);
    }
    let (decisions, _) = mean(games.iter().map(|g| f64::from(g.decisions)));
    let truncated = games.iter().filter(|g| g.truncated).count();
    println!("\n  decisions     {decisions:.1} per run, {truncated} runs stopped");
    let same = games.iter().filter(|g| g.won && replay(g)).count();
    println!("  replayed      {same} of {wins} wins are wins with the rules alone");
    println!("  speed         {:.1} runs per second", n as f64 / seconds);
}

fn compare(engine: &[Game], net: &[Game]) {
    let pairs = || engine.iter().zip(net);
    let (wins, error) = mean(pairs().map(|(a, b)| won(b) - won(a)));
    let only = |x: bool| {
        pairs()
            .filter(|(a, b)| a.won != b.won && b.won == x)
            .count()
    };
    println!(
        "network minus engine on the same seeds (95% interval)\n  win rate      {:+.2}% +- {:.2}%   \
         only the network won {}, only the engine {}",
        100.0 * wins,
        100.0 * error,
        only(true),
        only(false)
    );
    let (ante, error) = mean(pairs().map(|(a, b)| f64::from(b.ante - a.ante)));
    println!("  average ante  {ante:+.3} +- {error:.3}");
}

/// Speed of the environment without a network.
fn bench(args: &Args) {
    use balatro_learn::{ACTIONS, GLOBAL_FEATURES, Rows, TOKEN_FEATURES, TOKENS};
    const N: usize = 256;
    for teach in [true, false] {
        let config = Config {
            teach: true,
            ..args.config.clone()
        };
        let mut vector = Vector::new(&config, N, args.threads, 1);
        let mut tokens = vec![0.0; N * TOKENS * TOKEN_FEATURES];
        let (mut kinds, mut counts) = (vec![0; N * TOKENS], vec![0; N]);
        let (mut globals, mut masks) = (vec![0.0; N * GLOBAL_FEATURES], vec![0; N * ACTIONS]);
        let (mut advice, mut rewards) = (vec![0; N], vec![0.0; N]);
        let (mut ends, mut finals) = (vec![0; N], vec![0; 2 * N]);
        let mut random = 1u64;
        let (mut seconds, mut runs) = (0.0, 0);
        for step in 0..args.bench {
            let actions: Vec<i32> = if teach {
                vec![-1; N]
            } else {
                // Without advice: things that cost nothing much, and now and then something random.
                (vector.envs().iter())
                    .map(|env| {
                        random = random
                            .wrapping_mul(6_364_136_223_846_793_005)
                            .wrapping_add(1);
                        let seen = env.observation();
                        let legal = (0..ACTIONS).filter(|&i| seen.actions[i].is_some());
                        let legal: Vec<usize> = legal.collect();
                        legal[(random >> 33) as usize % legal.len()] as i32
                    })
                    .collect()
            };
            if step == 0 {
                vector.set_teach(teach);
            }
            let start = Instant::now();
            vector.step(
                &actions,
                Rows {
                    tokens: &mut tokens,
                    kinds: &mut kinds,
                    counts: &mut counts,
                    globals: &mut globals,
                    masks: &mut masks,
                    advice: &mut advice,
                    rewards: &mut rewards,
                    ends: &mut ends,
                    finals: &mut finals,
                },
            );
            seconds += start.elapsed().as_secs_f64();
            runs += ends.iter().filter(|e| **e > 0).count();
        }
        println!(
            "{}: {:.0} decisions per second, {runs} runs",
            if teach {
                "engine plays"
            } else {
                "random moves"
            },
            (N * args.bench) as f64 / seconds
        );
    }
}

fn main() {
    let fail = |error: String| -> ! {
        eprintln!("{error}\n\n{HELP}");
        std::process::exit(2);
    };
    let args = match read_args(std::env::args().skip(1)) {
        Ok(Some(args)) => args,
        Ok(None) => return,
        Err(error) => fail(error),
    };
    if args.bench > 0 {
        bench(&args);
        return;
    }
    let net = args.net.as_ref().map(|path| match Net::load(path) {
        Ok(net) => Opponent::Net(Arc::new(net)),
        Err(error) => fail(format!("{path}: {error}")),
    });
    println!(
        "{}, stake {}, unlocked: {:?}, seeds {}{} to {}{}",
        args.config.options.deck.info().name,
        args.config.options.stake,
        args.config.unlocks,
        args.prefix,
        args.first,
        args.prefix,
        args.first + args.runs - 1
    );
    let mut results = Vec::new();
    let engine = (!args.alone || net.is_none()).then_some(Opponent::Engine);
    let players = [("engine", engine), ("network", net)];
    for (name, player) in players {
        let Some(player) = player else { continue };
        let start = Instant::now();
        let seeds = args.first..args.first + args.runs;
        let games = evaluate(&player, &args.prefix, seeds, args.threads, &args.config);
        report(name, &games, start.elapsed().as_secs_f64());
        results.push((name, games));
    }
    if let [(_, engine), (_, net)] = &results[..] {
        compare(engine, net);
    }
    if let Some(path) = &args.csv {
        let mut text = String::from("player,seed,won,ante,decisions\n");
        for (name, games) in &results {
            for game in games {
                let won = u8::from(game.won);
                text += &format!(
                    "{name},{},{won},{},{}\n",
                    game.seed, game.ante, game.decisions
                );
            }
        }
        if let Err(error) = std::fs::write(path, text) {
            fail(format!("{path}: {error}"));
        }
    }
}
