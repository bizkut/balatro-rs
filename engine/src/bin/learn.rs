//! Fits the model that judges states between two rounds: `play` collects states and results of runs, `fit` learns from
//! them how likely each state wins.

use balatro_engine::{Engine, FEATURES, Model, Sample, Samples, Weights, play};
use balatro_exact::{ConsumableKind, JokerKind, Options, Run, VoucherKind};
use std::io::{BufReader, BufWriter, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const HELP: &str = "\
learn play FILE [options]   play runs and write what was seen
learn fit MODEL DATA... [options]
options
  --runs N --first N --seed PREFIX --threads N
  --model FILE     play with this model instead of the rules, or start fitting from it
  --shake X        random taste of every run (rules: in dollars, model: in log odds)
  --curious P      chance to skip a blind
  --hidden N       size of the hidden layer (32)
  --epochs N       (4)
  --rate X         step size (0.002)
  --decay X        pull towards zero (1e-5)
  --trust X        learn from later states of the run as judged by the model of a first fit: how much of the
                   result still counts one blind later, 1 for the result alone (1)";

/// All states of a run and whether it was won.
struct Record {
    won: bool,
    samples: Vec<Sample>,
}

fn write_record(out: &mut impl Write, record: &Record) -> std::io::Result<()> {
    out.write_all(&[u8::from(record.won)])?;
    out.write_all(&(record.samples.len() as u32).to_le_bytes())?;
    for sample in &record.samples {
        out.write_all(&sample.stage.to_le_bytes())?;
        out.write_all(&(sample.features.len() as u16).to_le_bytes())?;
        for (i, value) in &sample.features {
            out.write_all(&i.to_le_bytes())?;
            out.write_all(&value.to_le_bytes())?;
        }
    }
    Ok(())
}

fn read_records(path: &str) -> std::io::Result<Vec<Record>> {
    let mut input = BufReader::new(std::fs::File::open(path)?);
    let mut records = Vec::new();
    let mut won = [0];
    while input.read(&mut won)? == 1 {
        let (mut four, mut two) = ([0; 4], [0; 2]);
        input.read_exact(&mut four)?;
        let count = u32::from_le_bytes(four);
        let mut samples = Vec::with_capacity(count as usize);
        for _ in 0..count {
            input.read_exact(&mut four)?;
            let stage = f32::from_le_bytes(four);
            input.read_exact(&mut two)?;
            let count = u16::from_le_bytes(two);
            let mut features = Vec::with_capacity(usize::from(count));
            for _ in 0..count {
                input.read_exact(&mut two)?;
                input.read_exact(&mut four)?;
                features.push((u16::from_le_bytes(two), f32::from_le_bytes(four)));
            }
            samples.push(Sample { stage, features });
        }
        records.push(Record {
            won: won[0] != 0,
            samples,
        });
    }
    Ok(records)
}

/// Numbers that only depend on their seed.
struct Noise(u64);

impl Noise {
    fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ z >> 31) >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Nearly normal with deviation 1.
    fn normal(&mut self) -> f64 {
        (0..12).map(|_| self.unit()).sum::<f64>() - 6.0
    }
}

/// The rules with random tastes.
fn shaken_weights(size: f64, seed: u64) -> Weights {
    let mut weights = Weights::default();
    if size > 0.0 {
        let mut noise = Noise(seed ^ 0xABCD);
        for kind in JokerKind::ALL {
            weights.flat[kind as usize] += size * noise.normal();
        }
        for kind in VoucherKind::ALL {
            weights.voucher[kind as usize] += size * noise.normal();
        }
        for kind in ConsumableKind::ALL {
            weights.consumable[kind as usize] += size / 3.0 * noise.normal();
        }
        for pack in [
            &mut weights.buffoon,
            &mut weights.arcana,
            &mut weights.celestial,
            &mut weights.spectral,
            &mut weights.standard,
            &mut weights.keep_weak,
            &mut weights.keep_fair,
            &mut weights.keep_strong,
        ] {
            *pack += size / 2.0 * noise.normal();
        }
        weights.log_ante *= (0.3 * noise.normal()).exp();
        weights.planet *= (0.3 * noise.normal()).exp();
    }
    weights
}

struct Args {
    runs: usize,
    first: usize,
    seed: String,
    threads: usize,
    model: Option<Model>,
    shake: f64,
    curious: f64,
    hidden: usize,
    epochs: usize,
    rate: f32,
    decay: f32,
    trust: f32,
    files: Vec<String>,
}

fn read_args(mut list: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut args = Args {
        runs: 1000,
        first: 1,
        seed: String::from("LEARN"),
        threads: 3,
        model: None,
        shake: 0.0,
        curious: 0.0,
        hidden: 32,
        epochs: 4,
        rate: 0.002,
        decay: 1e-5,
        trust: 1.0,
        files: Vec::new(),
    };
    fn number<T: std::str::FromStr>(text: &str) -> Result<T, String> {
        text.parse().map_err(|_| format!("{text} is not a number"))
    }
    while let Some(name) = list.next() {
        if !name.starts_with("--") {
            args.files.push(name);
            continue;
        }
        let value = list.next().ok_or(format!("{name} needs a value"))?;
        match name.as_str() {
            "--runs" => args.runs = number(&value)?,
            "--first" => args.first = number(&value)?,
            "--seed" => args.seed = value,
            "--threads" => args.threads = number(&value)?,
            "--shake" => args.shake = number(&value)?,
            "--curious" => args.curious = number(&value)?,
            "--hidden" => args.hidden = number(&value)?,
            "--epochs" => args.epochs = number(&value)?,
            "--rate" => args.rate = number(&value)?,
            "--decay" => args.decay = number(&value)?,
            "--trust" => args.trust = number(&value)?,
            "--model" => {
                let bytes = std::fs::read(&value).map_err(|e| format!("{value}: {e}"))?;
                args.model = Some(Model::from_bytes(&bytes).ok_or(format!("{value}: no model"))?);
            }
            _ => return Err(format!("unknown option {name}")),
        }
    }
    Ok(args)
}

fn play_runs(args: &Args, path: &str) -> std::io::Result<()> {
    let next = AtomicUsize::new(0);
    let model = args.model.as_ref();
    let work = || {
        let mut done = Vec::new();
        loop {
            let n = args.first + next.fetch_add(1, Ordering::Relaxed);
            if n >= args.first + args.runs {
                return done;
            }
            let mut run = Run::new(&format!("{}{n}", args.seed), &Options::default());
            let seed = n as u64;
            let mut engine = match model {
                Some(model) => Engine::new(&Weights::default(), Samples::default(), seed)
                    .with_model(Arc::new(
                        // Some runs try more than others.
                        model.shaken((args.shake * 2.0 * Noise(seed).unit()) as f32, seed),
                    )),
                None => Engine::new(&shaken_weights(args.shake, seed), Samples::default(), seed),
            };
            engine.curious = args.curious;
            engine.keep_samples();
            let end = play(&mut run, &mut engine);
            done.push(Record {
                won: end.won,
                samples: engine.take_samples(),
            });
        }
    };
    let records: Vec<Record> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..args.threads).map(|_| scope.spawn(work)).collect();
        let joined = threads
            .into_iter()
            .flat_map(|t| t.join().expect("a run failed"));
        joined.collect()
    });
    let won = records.iter().filter(|r| r.won).count();
    let states: usize = records.iter().map(|r| r.samples.len()).sum();
    println!("{} runs, {won} won, {states} states", records.len());
    let mut out = BufWriter::new(std::fs::File::create(path)?);
    for record in &records {
        write_record(&mut out, record)?;
    }
    out.flush()
}

/// Loss of a batch and its gradient.
struct Gradient {
    numbers: [Vec<f32>; 4],
}

impl Gradient {
    fn new(model: &mut Model) -> Self {
        let numbers = model.numbers_mut().map(|part| vec![0.0; part.len()]);
        Gradient { numbers }
    }

    fn add(&mut self, model: &Model, batch: &[(&Sample, f32)]) {
        let hidden = model.hidden();
        let [_, first, offsets, second] = model.numbers();
        let [d_linear, d_first, d_offsets, d_second] = &mut self.numbers;
        let mut inner = vec![0.0f32; hidden];
        let mut back = vec![0.0f32; hidden];
        for (sample, target) in batch {
            let logit = model.judge_with(sample, &mut inner);
            debug_assert_eq!(first.len(), FEATURES * offsets.len() * 6);
            let error = 1.0 / (1.0 + (-logit).exp()) - target;
            for (((b, &x), &weight), d) in
                back.iter_mut().zip(&inner).zip(second).zip(&mut *d_second)
            {
                *b = if x > 0.0 { error * weight } else { 0.0 };
                *d += error * x.max(0.0);
            }
            for (d, b) in d_offsets.iter_mut().zip(&back) {
                *d += b;
            }
            for (i, value) in sample.inputs() {
                d_linear[i] += error * value;
                for (d, b) in d_first[i * hidden..][..hidden].iter_mut().zip(&back) {
                    *d += b * value;
                }
            }
        }
    }
}

fn loss(model: &Model, set: &[(&Sample, f32)]) -> f64 {
    let mut inner = vec![0.0; model.hidden()];
    let each = set.iter().map(|(sample, target)| {
        let logit = f64::from(model.judge_with(sample, &mut inner));
        let target = f64::from(*target);
        (1.0 + logit.exp()).ln() - target * logit
    });
    each.sum::<f64>() / set.len().max(1) as f64
}

/// Average loss per part of the run, next to that of always giving the average.
fn report(model: &Model, set: &[(&Sample, f32)]) {
    for ante in 1..=8 {
        let of = |s: &&(&Sample, f32)| (s.0.stage as i32) / 3 + 1 == ante;
        let part: Vec<(&Sample, f32)> = set.iter().filter(of).copied().collect();
        let rate = part.iter().map(|s| f64::from(s.1)).sum::<f64>() / part.len().max(1) as f64;
        let plain = -(rate * rate.ln() + (1.0 - rate) * (1.0 - rate).ln());
        println!(
            "  ante {ante}: {:7} states, {:.1}% won, loss {:.4} instead of {plain:.4}",
            part.len(),
            100.0 * rate,
            loss(model, &part)
        );
    }
}

/// What every state of a run should be judged as: a mix of the result and of the judgement of later states.
fn targets(record: &Record, teacher: Option<&Model>, trust: f32) -> Vec<f32> {
    let won = f32::from(u8::from(record.won));
    let mut targets = vec![won; record.samples.len()];
    if let Some(teacher) = teacher {
        for i in (1..targets.len()).rev() {
            let (this, last) = (&record.samples[i], &record.samples[i - 1]);
            let judged = 1.0 / (1.0 + (-teacher.judge(this)).exp());
            let part = trust.powf((this.stage - last.stage).max(0.0));
            targets[i - 1] = part * targets[i] + (1.0 - part) * judged;
        }
    }
    targets
}

fn fit(args: &Args) -> std::io::Result<()> {
    let mut records = Vec::new();
    for path in &args.files[2..] {
        records.append(&mut read_records(path)?);
    }
    let mut model = fit_once(args, &records, None);
    if args.trust < 1.0 {
        model = fit_once(args, &records, Some(&model));
    }
    std::fs::write(&args.files[1], model.to_bytes())
}

fn fit_once(args: &Args, records: &[Record], teacher: Option<&Model>) -> Model {
    let wanted: Vec<Vec<f32>> = records
        .iter()
        .map(|r| targets(r, teacher, args.trust))
        .collect();
    let train = records.iter().zip(&wanted).enumerate();
    let mut train: Vec<(&Sample, f32)> = train
        .filter(|(n, _)| n % 10 != 0)
        .flat_map(|(_, (r, targets))| r.samples.iter().zip(targets.iter().copied()))
        .collect();
    let test: Vec<(&Sample, f32)> = records
        .iter()
        .step_by(10)
        .flat_map(|r| r.samples.iter().map(|s| (s, f32::from(u8::from(r.won)))))
        .collect();
    println!(
        "{} runs, {} states",
        records.len(),
        train.len() + test.len()
    );
    let mut model = args
        .model
        .clone()
        .unwrap_or_else(|| Model::new(args.hidden, 1));
    let zero = || Gradient::new(&mut model.clone());
    let (mut speed, mut square) = (zero(), zero());
    let mut noise = Noise(5);
    const BATCH: usize = 1024;
    let total = args.epochs * train.len() / BATCH + 1;
    let (mut step, mut decay1, mut decay2) = (0, 1.0f32, 1.0f32);
    for epoch in 0..args.epochs {
        for i in (1..train.len()).rev() {
            let j = (noise.unit() * (i + 1) as f64) as usize;
            train.swap(i, j);
        }
        for batch in train.chunks(BATCH) {
            let parts: Vec<Gradient> = std::thread::scope(|scope| {
                let work = |part| {
                    let model = &model;
                    move || {
                        let mut gradient = Gradient::new(&mut model.clone());
                        gradient.add(model, part);
                        gradient
                    }
                };
                let threads: Vec<_> = batch
                    .chunks(BATCH.div_ceil(args.threads))
                    .map(|part| scope.spawn(work(part)))
                    .collect();
                threads
                    .into_iter()
                    .map(|t| t.join().expect("no panic"))
                    .collect()
            });
            // Adam with a falling step size.
            step += 1;
            decay1 *= 0.9;
            decay2 *= 0.999;
            let rate = args.rate * (1.0 - step as f32 / total as f32).max(0.02);
            for (p, numbers) in model.numbers_mut().into_iter().enumerate() {
                for i in 0..numbers.len() {
                    let sum: f32 = parts.iter().map(|g| g.numbers[p][i]).sum();
                    let g = sum / batch.len() as f32;
                    let m = &mut speed.numbers[p][i];
                    *m = 0.9 * *m + 0.1 * g;
                    let v = &mut square.numbers[p][i];
                    *v = 0.999 * *v + 0.001 * g * g;
                    let (m, v) = (*m / (1.0 - decay1), *v / (1.0 - decay2));
                    numbers[i] -= rate * (m / (v.sqrt() + 1e-8) + args.decay * numbers[i]);
                }
            }
        }
        println!(
            "epoch {}: loss {:.5}, on other runs {:.5}",
            epoch + 1,
            loss(&model, &train[..test.len().min(train.len())]),
            loss(&model, &test)
        );
    }
    report(&model, &test);
    model
}

fn main() {
    let args = read_args(std::env::args().skip(1)).unwrap_or_else(|error| {
        eprintln!("{error}\n\n{HELP}");
        std::process::exit(2);
    });
    let files: Vec<&str> = args.files.iter().map(String::as_str).collect();
    let result = match files[..] {
        ["play", path] => play_runs(&args, path),
        ["fit", _, _, ..] => fit(&args),
        _ => {
            println!("{HELP}");
            return;
        }
    };
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
