//! The bridge against the players of `balatro-learn`, step by step.

mod common;
#[path = "../../exact/tests/common/mod.rs"]
mod game;

use balatro::{NewRun, Player};
use balatro_engine::{Decision, View};
use balatro_exact::*;
use balatro_learn::{Config, Net, Profile};
use common::{export, mask};
use serde_json::{Value, json};
use std::sync::Arc;

/// A tiny network without training, which does nonsense but asks for everything.
fn net() -> Net {
    Net::read(&include_bytes!("../../learn/tests/data/net.bin")[..]).expect("a network")
}

fn new_player(net: Option<Net>, locks: &Locks, seed: u64) -> Player {
    let mut player = Player::new(net);
    player.new_run(NewRun {
        locks: locks.clone(),
        player_seed: seed,
        search: 0,
    });
    player
}

/// Reads an answer like the recorded actions of the game.
fn decision(answer: &Value) -> Decision {
    let action = &answer["action"];
    match game::replay::action(action) {
        Some(action) => Decision::Act(action),
        None => Decision::Arrange(
            (action["order"].as_array().expect("an order").iter())
                .map(|i| i.as_u64().expect("a position") as usize - 1)
                .collect(),
        ),
    }
}

/// Plays a run with both and returns the number of steps.
fn compare(run: &mut Run, net: Option<Net>, locks: &Locks, seed: u64, most: usize) -> usize {
    let mut bridge = new_player(net.clone(), locks, seed);
    let profile = Profile {
        locks: locks.clone(),
    };
    let alone = net.is_none();
    let mut player =
        balatro_learn::Player::new(net.map(Arc::new), &Config::default(), profile, seed);
    for step in 0..most {
        if run.won || run.phase == Phase::Over {
            return step;
        }
        let expected = player.decide(&View::new(run));
        let answer = bridge.decide(&export(run)).expect("a good state");
        let Some(expected) = expected else {
            assert!(answer["action"].is_null());
            return step;
        };
        let name = format!("{} step {step} {:?}", run.seed(), run.phase);
        assert_eq!(decision(&answer), expected.decision, "{name}");
        assert_eq!(
            answer["by"] == "engine",
            expected.opinion.is_none(),
            "{name}"
        );
        if alone {
            let judged = expected.judged.iter().map(|(_, win)| f64::from(*win));
            let most = judged.fold(f64::NEG_INFINITY, f64::max);
            let win = answer["win"].as_f64();
            assert_eq!(win.is_some(), !expected.judged.is_empty(), "{name}");
            assert!(win.is_none_or(|win| win < most + 1e-3), "{name}");
            for other in answer["alternatives"].as_array().into_iter().flatten() {
                assert!(
                    other["win"].is_number() && other["action"].is_object(),
                    "{name}"
                );
            }
        }
        if let Some(opinion) = expected.opinion {
            let win = answer["win"].as_f64().expect("a chance");
            assert!((win - f64::from(opinion.win)).abs() < 1e-3, "{name}");
            let others = answer["alternatives"].as_array().expect("a list").len();
            assert_eq!(others, (opinion.actions.len() - 1).min(2), "{name}");
        }
        if let Decision::Act(Action::Play(_)) = expected.decision {
            let score = &answer["score"];
            assert!(score["needed"].is_number(), "{name}");
            assert!(score["low"].as_f64() <= score["high"].as_f64(), "{name}");
        }
        expected.decision.perform(run).expect("a legal move");
    }
    most
}

/// With many jokers, cards and bosses that hide something.
#[test]
fn decides_like_the_player() {
    let bosses = [
        BlindKind::TheHouse,
        BlindKind::CeruleanBell,
        BlindKind::AmberAcorn,
        BlindKind::TheEye,
        BlindKind::TheFish,
        BlindKind::TheMouth,
        BlindKind::ThePillar,
        BlindKind::VerdantLeaf,
    ];
    let mut steps = 0;
    for (seed, deck) in (0u64..).zip([BackKind::ALL; 2].concat()) {
        let locks = Locks {
            jokers: vec![JokerKind::Blueprint],
            ..Locks::default()
        };
        let options = Options {
            deck,
            // Without eternal jokers, which cannot be sold.
            stake: seed as u8 % 3 + 1,
            locks: locks.clone(),
            ..Options::default()
        };
        let mut run = Run::new(&format!("BRIDGE0{seed}"), &options);
        run.blinds.kinds[2] = bosses[seed as usize % bosses.len()];
        run.grant_dollars(30);
        for i in 0..4 {
            let kind = JokerKind::ALL[(seed as usize * 4 + i) % 150];
            let edition = [Edition::None, Edition::Foil, Edition::Negative][i % 3];
            run.grant_joker(kind, edition);
        }
        for i in 0..2 {
            run.grant_consumable(ConsumableKind::ALL[(seed as usize * 2 + i) % 52]);
        }
        let net = (seed % 2 == 0).then(net);
        steps += compare(&mut run, net, &locks, seed, 150);
    }
    assert!(steps > 1000, "only {steps} steps");
}

#[test]
fn ignores_what_is_hidden() {
    let options = Options::default();
    let mut run = Run::new("SECRET", &options);
    run.blinds.kinds[2] = BlindKind::TheHouse;
    run.blinds.next = Slot::Boss;
    run.step(Action::SelectBlind).expect("the boss");
    let plain = export(&run);
    let mut chatty = plain.clone();
    chatty["seed"] = "SECRET".into();
    chatty["voucher"] = "v_hone".into();
    chatty["deck"] = json!(run.state.deck.iter().map(|c| c.id).collect::<Vec<_>>());
    let cards = run.state.hand.iter();
    for (place, card) in chatty["hand"]
        .as_array_mut()
        .expect("a hand")
        .iter_mut()
        .zip(cards)
    {
        assert_eq!(place["face_down"], true);
        place["rank"] = card.rank.into();
        place["suit"] = format!("{:?}", card.suit).into();
        place["sort"] = card.id.into();
    }
    chatty["unseen"].as_array_mut().expect("cards").reverse();
    for net in [None, Some(net())] {
        let answer = |state| new_player(net.clone(), &options.locks, 1).decide(state);
        let expected = answer(&plain).expect("an answer");
        assert_eq!(answer(&chatty).expect("an answer"), expected);
    }
}

/// All ways to a value inside.
fn paths(value: &Value, path: &str, all: &mut Vec<String>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                all.push(format!("{path}/{name}"));
                paths(value, &format!("{path}/{name}"), all);
            }
        }
        Value::Array(items) => {
            for (i, value) in items.iter().enumerate().take(2) {
                all.push(format!("{path}/{i}"));
                paths(value, &format!("{path}/{i}"), all);
            }
        }
        _ => {}
    }
}

#[test]
fn survives_wrong_states_and_names_what_is_missing() {
    let mut run = Run::new("WRONG", &Options::default());
    run.grant_joker(JokerKind::Rocket, Edition::Foil);
    run.grant_consumable(ConsumableKind::Death);
    run.step(Action::SelectBlind).expect("the first blind");
    let hand = export(&run);
    run.state.blind.chips = 1.0;
    run.step(Action::Play(1)).expect("a win");
    run.step(Action::CashOut).expect("the shop");
    for state in [hand, export(&run)] {
        let mut all = Vec::new();
        paths(&state, "", &mut all);
        let mut errors = 0;
        for path in &all {
            for wrong in [
                Value::Null,
                json!(-3),
                json!(1e300),
                json!("x"),
                json!([{}]),
                json!({"a": 1}),
            ] {
                let mut state = state.clone();
                *state.pointer_mut(path).expect("a value") = wrong;
                let mut player = new_player(None, &Locks::default(), 1);
                if let Err(error) = player.decide(&state) {
                    let name = path.rsplit('/').find(|p| p.parse::<u32>().is_err());
                    assert!(error.contains(name.expect("a name")), "{path}: {error}");
                    errors += 1;
                }
            }
        }
        assert!(
            errors > 2 * all.len(),
            "{errors} errors at {} places",
            all.len()
        );
    }
    let mut state = export(&run);
    state["hands"]["Flush"]
        .as_object_mut()
        .expect("a hand")
        .remove("level");
    let error = new_player(None, &Locks::default(), 1)
        .decide(&state)
        .expect_err("incomplete");
    assert!(error.starts_with("hands.Flush.level is missing"), "{error}");
}

/// Recorded runs of the real game: the same decision for the state that the game wrote and for the run in `balatro-exact`.
/// `BALATRO_ORACLE` is a directory with `trace*.jsonl` files or one such file.
#[test]
fn decides_the_same_for_the_real_game() {
    let Some(path) = std::env::var_os("BALATRO_ORACLE").map(std::path::PathBuf::from) else {
        println!("skipped: BALATRO_ORACLE is not set");
        return;
    };
    let path = if path.is_dir() {
        path.join("trace.jsonl")
    } else {
        path
    };
    let (mut states, mut hidden) = (0, 0);
    for (n, mut recording) in (0u64..).zip(game::replay::read(&path)) {
        assert_eq!(game::replay::replay(&mut recording).1, None);
        let mut run = Run::new(&recording.seed, &recording.options);
        let net = (n % 2 == 0).then(net);
        let locks = Locks::default();
        let mut bridge = new_player(net.clone(), &locks, n);
        let config = Config::default();
        let mut player =
            balatro_learn::Player::new(net.map(Arc::new), &config, Profile::default(), n);
        for line in &recording.lines {
            if line["finished"].is_string() {
                break;
            }
            let expected = player.decide(&View::new(&run)).expect("a decision");
            let state = mask(&line["state"], &run);
            let answer = bridge.decide(&state).expect("a good state");
            let name = format!("{} state {states}", recording.seed);
            assert_eq!(decision(&answer), expected.decision, "{name}");
            if let Some(opinion) = expected.opinion {
                let win = answer["win"].as_f64().expect("a chance");
                assert!((win - f64::from(opinion.win)).abs() < 1e-3, "{name}");
            }
            hidden += usize::from(run.state.hand.iter().any(|card| card.face_down));
            states += 1;
            game::replay::perform(&mut run, &line["action"]).expect("a legal move");
        }
    }
    println!("{states} states, {hidden} with hidden cards");
    assert!(states > 0);
}
