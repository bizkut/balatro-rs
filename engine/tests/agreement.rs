//! Asks the engine at every state of recorded runs of the Lua engine and compares the decisions. It only fails when a
//! decision is illegal or a recording cannot be replayed: the engine was improved on purpose, so how often both agree is
//! only reported. `BALATRO_ORACLE` is
//! the `trace.jsonl` or its directory. `SEEDS=20` asks with that many different random numbers, `SHOW=1` lists all
//! disagreements.

#[path = "../../exact/tests/common/mod.rs"]
mod common;

use balatro_engine::{Decision, Engine, Samples, View, Weights};
use balatro_exact::*;
use common::replay::{Recording, action, perform, read, replay};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Tells the engine what the Lua engine remembered when it made the move, and returns whether the move only
/// finished an exchange of jokers.
fn remember(engine: &mut Engine, run: &Run, recording: &Recording, n: usize) -> bool {
    let act = |n: usize| {
        recording
            .lines
            .get(n)
            .map_or("", |line| line["action"]["act"].as_str().unwrap_or(""))
    };
    let follows = n > 0 && act(n - 1) == "sell";
    engine.memory.pending = None;
    if follows {
        let offered = match action(&recording.lines[n]["action"]) {
            Some(Action::Buy(i)) => Some(&run.shop.items[usize::from(i)]),
            Some(Action::Take(i)) => run.pack.as_ref().map(|p| &p.cards[usize::from(i)]),
            _ => None,
        };
        if let Some(Item::Joker(joker)) = offered.map(|o| o.item) {
            engine.memory.pending = Some(joker.id);
        }
    }
    follows
}

/// What the Lua engine remembers after its move.
fn remember_after(engine: &mut Engine, run: &Run, act: &str) {
    let state = &run.state;
    if run.phase == Phase::Hand {
        let ids = state.jokers.iter().map(|j| j.id).collect();
        engine.memory.ordered = Some((state.round, ids));
        if act != "arrange_jokers" {
            let kinds = state.consumables.iter().map(|c| c.kind).collect();
            let (played, used) = (state.round_hands_played, state.round_discards_used);
            engine.memory.considered = Some((state.round, played, used, kinds));
        }
    }
}

/// Names of the cards an action is about.
fn describe(run: &Run, decision: &Decision) -> String {
    let state = &run.state;
    let hand = |cards: Cards| {
        let chosen = state
            .hand
            .iter()
            .zip(0..)
            .filter(|(_, i)| cards >> i & 1 != 0);
        let names = chosen.map(|(c, _)| {
            let hidden = if c.face_down { "?" } else { "" };
            format!("{hidden}{}{:.1}", c.rank, format!("{:?}", c.suit))
        });
        names.collect::<Vec<_>>().join(" ")
    };
    let item = |offer: &Offer| match offer.item {
        Item::Joker(j) => format!("{:?} {:?} ${}", j.kind, j.edition, offer.cost),
        Item::Consumable(c) => format!("{:?} ${}", c.kind, offer.cost),
        Item::Card(c) => format!(
            "{} {:?} {:?} ${}",
            c.rank, c.suit, c.enhancement, offer.cost
        ),
    };
    let Decision::Act(action) = decision else {
        return format!("{decision:?}");
    };
    let pack = |i: u8| {
        run.pack
            .as_ref()
            .map_or(String::new(), |p| item(&p.cards[usize::from(i)]))
    };
    match *action {
        Action::Play(cards) => format!("play {}", hand(cards)),
        Action::Discard(cards) => format!("discard {}", hand(cards)),
        Action::Buy(i) => format!("buy {}", item(&run.shop.items[usize::from(i)])),
        Action::BuyAndUse(i) => format!("buy and use {}", item(&run.shop.items[usize::from(i)])),
        Action::Redeem(i) => format!("redeem {:?}", run.shop.vouchers[usize::from(i)].kind),
        Action::Open(i) => format!("open {:?}", run.shop.packs[usize::from(i)].kind),
        Action::SellJoker(i) => format!("sell {:?}", state.jokers[usize::from(i)].kind),
        Action::Use { index, targets, .. } => format!(
            "use {:?} on {}",
            state.consumables[usize::from(index)].kind,
            hand(targets)
        ),
        Action::UsePack { index, targets, .. } => {
            format!("take {} for {}", pack(index), hand(targets))
        }
        Action::Take(i) => format!("take {}", pack(i)),
        other => format!("{other:?}"),
    }
}

fn kind_of(decision: &Decision) -> String {
    let text = format!("{decision:?}");
    let name = text.trim_start_matches("Act(");
    name.chars().take_while(|c| c.is_alphanumeric()).collect()
}

#[test]
fn compares_with_the_lua_engine() {
    let Some(path) = std::env::var_os("BALATRO_ORACLE").map(PathBuf::from) else {
        println!("skipped: BALATRO_ORACLE is not set");
        return;
    };
    let path = if path.is_dir() {
        path.join("trace.jsonl")
    } else {
        path
    };
    let number = |name: &str, default: u64| {
        std::env::var(name).map_or(default, |text| text.parse().expect("a number"))
    };
    let (seeds, show) = (number("SEEDS", 1), number("SHOW", 0) != 0);
    // Per phase: decisions that agree with Lua, pairs of seeds that agree with each other, states.
    let mut phases: BTreeMap<String, (u64, u64, u64)> = BTreeMap::new();
    let mut classes: BTreeMap<String, u64> = BTreeMap::new();
    for mut recording in read(&path) {
        let (_, failure) = replay(&mut recording);
        assert_eq!(failure, None);
        let mut run = Run::new(&recording.seed, &recording.options);
        let mut engines: Vec<Engine> = (0..seeds)
            .map(|seed| Engine::new(&Weights::default(), Samples::default(), seed))
            .collect();
        for (n, line) in recording.lines.iter().enumerate() {
            let v = &line["action"];
            let Some(act) = v["act"].as_str() else { break };
            let lua = match action(v) {
                Some(action) => Decision::Act(action),
                None => Decision::Arrange(
                    v["order"]
                        .as_array()
                        .expect("only jokers are arranged")
                        .iter()
                        .map(|i| i.as_u64().expect("a position") as usize - 1)
                        .collect(),
                ),
            };
            let view = View::new(&run);
            let mut follows = false;
            let mut others: BTreeMap<String, u64> = BTreeMap::new();
            for engine in &mut engines {
                follows = remember(engine, &run, &recording, n);
                let ours = engine.decide(&view).expect("the run goes on");
                assert!(ours.is_legal(&run), "{} {n}: {ours:?}", recording.seed);
                if ours != lua {
                    *others.entry(describe(&run, &ours)).or_default() += 1;
                    let class = format!(
                        "{:?}: {} instead of {}",
                        run.phase,
                        kind_of(&ours),
                        kind_of(&lua)
                    );
                    *classes.entry(class).or_default() += 1;
                }
            }
            let mut name = format!("{:?}", run.phase);
            if follows {
                name += " after a sale";
            } else if run.phase == Phase::Hand && run.state.hand.iter().any(|c| c.face_down) {
                name += " with hidden cards";
            }
            let phase = phases.entry(name).or_default();
            let wrong: u64 = others.values().sum();
            phase.0 += seeds - wrong;
            let pairs = |n: u64| n * n.saturating_sub(1);
            phase.1 += pairs(seeds - wrong) + others.values().map(|n| pairs(*n)).sum::<u64>();
            phase.2 += 1;
            if show && wrong > 0 {
                println!(
                    "{} {n} ante {} {:?} ${} needs {} hands {} discards {}: Lua {}, {}/{seeds} {others:?}",
                    recording.seed,
                    run.state.ante,
                    run.state.blind.kind,
                    run.state.dollars,
                    run.state.blind.chips - run.state.chips,
                    run.state.hands_left,
                    run.state.discards_left,
                    describe(&run, &lua),
                    seeds - wrong,
                );
            }
            for engine in &mut engines {
                remember_after(engine, &run, act);
            }
            perform(&mut run, v).expect("a legal move");
            if act == "arrange_jokers" {
                for engine in &mut engines {
                    remember_after(engine, &run, act);
                }
            }
        }
    }
    // Both numbers are equal when the engines only differ in their random numbers.
    println!("phase                    states  agree with Lua  agree among seeds");
    let (mut same, mut alike, mut all) = (0, 0, 0);
    let print = |name: &str, (same, alike, states): (u64, u64, u64)| {
        let part = |n: u64, all: u64| 100.0 * n as f64 / all.max(1) as f64;
        let (lua, own) = (
            part(same, states * seeds),
            part(alike, states * seeds * (seeds - 1)),
        );
        println!("{name:24} {states:6} {lua:14.1}% {own:17.1}%");
    };
    for (phase, counts) in &phases {
        print(phase, *counts);
        same += counts.0;
        alike += counts.1;
        all += counts.2;
    }
    print("all", (same, alike, all));
    for (class, count) in &classes {
        println!("{count:6} {class}");
    }
}
