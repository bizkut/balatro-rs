//! The environment against the rules of the game: possible actions, hidden information, repeatability and rewards.

use balatro_engine::{Appraiser, Engine, Model, Samples, View, Weights};
use balatro_exact::*;
use balatro_learn::{Config, *};
use std::sync::Arc;

fn quick() -> Samples {
    Samples {
        build: 3,
        outlook: 4,
        draw: 3,
        order: 2,
        plays: 3,
        plays_filled: 4,
        ..Samples::default()
    }
}

/// `hands`: whether plays and discards are asked for as well.
fn config(hands: bool) -> Config {
    Config {
        hands,
        samples: quick(),
        measure: 3,
        ..Config::default()
    }
}

struct Pick(u64);

impl Pick {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }
}

/// Mostly the engine's advice, sometimes any possible action, so that runs get far and see everything.
fn choose(env: &Env, pick: &mut Pick) -> usize {
    let actions = &env.observation().actions;
    let legal: Vec<usize> = (0..ACTIONS).filter(|&i| actions[i].is_some()).collect();
    match env.advice() {
        Some(advice) if pick.below(5) > 0 => advice,
        _ => legal[pick.below(legal.len())],
    }
}

#[test]
fn offers_exactly_the_legal_actions() {
    let mut pick = Pick(1);
    let mut all = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for seed in 0..12 {
        let mut env = Env::new(
            &Config {
                teach: true,
                ..config(seed % 2 == 0)
            },
            seed,
        );
        for _ in 0..250 {
            let (run, actions) = (env.run(), &env.observation().actions);
            assert!(
                env.advice().is_some(),
                "the engine's choice is one of the actions"
            );
            for action in actions.iter().flatten() {
                assert!(run.is_legal(*action), "{action:?}");
                seen.insert(std::mem::discriminant(action));
            }
            run.legal_actions(&mut all);
            if env.observation().count < TOKENS {
                // The engine selects cards, unless it advises against using something.
                let plain = |a: &&Action| {
                    !matches!(
                        a,
                        Action::Play(_)
                            | Action::Discard(_)
                            | Action::Use { targets: 1.., .. }
                            | Action::UsePack { targets: 1.., .. }
                    )
                };
                for action in all.iter().filter(plain) {
                    assert!(actions.contains(&Some(*action)), "{action:?} is missing");
                }
            }
            env.step(choose(&env, &mut pick));
        }
    }
    // Everything except boss rerolls, which need a voucher.
    assert!(
        seen.len() >= 15,
        "only {} kinds of actions were seen",
        seen.len()
    );
}

/// Another run that looks the same to a player.
fn disguised(run: &Run, seed: u64) -> Run {
    let mut other = run.clone();
    other.reseed(&format!("OTHER{seed}"));
    let state = &mut other.state;
    state.deck.reverse();
    state.deck.rotate_left(run.state.deck.len() / 3);
    let hidden = state.hand.iter_mut().chain(&mut state.discard);
    for (card, other) in hidden.filter(|c| c.face_down).zip(&mut state.deck) {
        std::mem::swap(card, other);
        std::mem::swap(&mut card.face_down, &mut other.face_down);
    }
    // The targets of these jokers can only be read on the jokers.
    let owned = state.jokers.iter().map(|j| j.kind);
    let shop = run
        .shop
        .items
        .iter()
        .chain(run.pack.iter().flat_map(|p| &p.cards));
    let offered = shop.filter_map(|o| match o.item {
        Item::Joker(joker) => Some(joker.kind),
        _ => None,
    });
    let visible: Vec<JokerKind> = owned.chain(offered).collect();
    if !visible.contains(&JokerKind::TheIdol) {
        state.idol.rank = if state.idol.rank == 2 { 14 } else { 2 };
    }
    if !visible.contains(&JokerKind::AncientJoker) {
        state.ancient = Suit::ALL[(state.ancient as usize + 1) % 4];
    }
    if !visible.contains(&JokerKind::Castle) {
        state.castle = Suit::ALL[(state.castle as usize + 1) % 4];
    }
    if run.phase != Phase::Shop {
        other.voucher = None;
    }
    other
}

#[test]
fn sees_nothing_hidden() {
    let mut pick = Pick(2);
    let mut hidden = 0;
    let model = Arc::new(Model::new(4, 1).shaken(0.3, 2));
    for seed in 0..40 {
        let mut env = Env::new(
            &Config {
                teach: true,
                ..config(seed % 2 == 0)
            },
            seed,
        );
        let new = |seed| {
            let engine = Engine::new(&Weights::default(), quick(), seed);
            let engine = engine.with_model(model.clone());
            (engine, Appraiser::new(&Weights::default(), quick(), seed))
        };
        let (mut one, mut two) = (new(seed), new(seed));
        for step in 0..200 {
            let run = env.run();
            let other = disguised(run, step);
            assert_ne!(*run, other);
            let observe = |run: &Run, (engine, appraiser): &mut (Engine, Appraiser)| {
                let view = View::new(run);
                if run.phase == Phase::Hand {
                    let choices = engine.consider_hand(&view, true);
                    let known = appraiser.appraise_hand(&view);
                    return Observation::new(&view, &known, &choices, &[], env.profile());
                }
                let judged = engine.judge_actions(&view);
                assert!(!judged.is_empty());
                let known = appraiser.appraise(&view);
                Observation::new(&view, &known, &[], &judged, env.profile())
            };
            let (a, b) = (observe(run, &mut one), observe(&other, &mut two));
            assert!(a == b, "seed {seed}, step {step}, {:?}", run.phase);
            hidden += usize::from(run.state.hand.iter().any(|card| card.face_down));
            env.step(choose(&env, &mut pick));
        }
    }
    assert!(hidden > 10, "{hidden} hands had cards that lie face down");
}

struct Arrays {
    tokens: Vec<f32>,
    kinds: Vec<i32>,
    counts: Vec<i32>,
    globals: Vec<f32>,
    masks: Vec<u8>,
    advice: Vec<i32>,
    rewards: Vec<f32>,
    ends: Vec<u8>,
    finals: Vec<i32>,
}

impl Arrays {
    fn new(n: usize) -> Self {
        Arrays {
            tokens: vec![0.0; n * TOKENS * TOKEN_FEATURES],
            kinds: vec![0; n * TOKENS],
            counts: vec![0; n],
            globals: vec![0.0; n * GLOBAL_FEATURES],
            masks: vec![0; n * ACTIONS],
            advice: vec![0; n],
            rewards: vec![0.0; n],
            ends: vec![0; n],
            finals: vec![0; 2 * n],
        }
    }

    fn rows(&mut self) -> Rows<'_> {
        Rows {
            tokens: &mut self.tokens,
            kinds: &mut self.kinds,
            counts: &mut self.counts,
            globals: &mut self.globals,
            masks: &mut self.masks,
            advice: &mut self.advice,
            rewards: &mut self.rewards,
            ends: &mut self.ends,
            finals: &mut self.finals,
        }
    }
}

#[test]
fn repeats_itself_with_any_number_of_threads() {
    const N: usize = 6;
    let run = |threads| {
        let mut vector = Vector::new(&config(true), N, threads, 5);
        let mut arrays = Arrays::new(N);
        vector.write(arrays.rows());
        let (mut pick, mut sums) = (Pick(3), Vec::new());
        for _ in 0..150 {
            let choose = |env: &Env| choose(env, &mut pick) as i32;
            let actions: Vec<i32> = vector.envs().iter().map(choose).collect();
            vector.step(&actions, arrays.rows());
            let sum = |x: &[f32]| x.iter().map(|x| f64::from(*x)).sum::<f64>();
            sums.push((
                sum(&arrays.tokens),
                sum(&arrays.globals),
                sum(&arrays.rewards),
                arrays.finals.clone(),
                arrays.masks.clone(),
            ));
        }
        sums
    };
    let once = run(1);
    let again = run(3);
    for (step, (a, b)) in once.iter().zip(&again).enumerate() {
        assert!(a.0.is_finite() && a.1.is_finite(), "step {step}");
        assert!(
            a == b,
            "step {step}: {:?} and {:?}",
            (a.0, a.1, a.2),
            (b.0, b.1, b.2)
        );
    }
    assert!(
        once.iter().any(|step| step.3.iter().any(|n| *n > 0)),
        "a run ended"
    );
}

/// The rewards of whole runs with the engine's strategy, which never skips blinds.
#[test]
fn rewards_are_the_blinds_that_were_beaten() {
    let mut losses = 0;
    for seed in 0..6 {
        let config = Config {
            teach: true,
            ..config(seed % 2 == 0)
        };
        let mut env = Env::new(&config, seed);
        let (mut total, mut blind, mut beaten, mut runs) = (0.0, 0, 0, 0);
        while runs < 3 {
            let run = env.run();
            if run.phase == Phase::Blind {
                let next = (run.state.ante - 1) * 3 + run.blinds.next as i32 + 1;
                if next != blind {
                    beaten = beaten.max(blind); // or it would not be over
                    blind = next;
                }
            }
            let outcome = env.step(env.advice().expect("the engine was asked"));
            total += outcome.reward;
            if let Some(end) = outcome.finished {
                let expected = if end.won {
                    24.0 * config.blind_reward + config.win_reward
                } else {
                    losses += 1;
                    beaten as f32 * config.blind_reward
                };
                assert!(
                    (total - expected).abs() < 1e-4,
                    "{total}, not {expected}: {end:?}"
                );
                (total, blind, beaten, runs) = (0.0, 0, 0, runs + 1);
            }
        }
    }
    assert!(losses > 0);
}

#[test]
fn resampled_runs_look_the_same() {
    let bosses = [
        BlindKind::TheHouse,
        BlindKind::TheFish,
        BlindKind::CeruleanBell,
        BlindKind::AmberAcorn,
    ];
    let mut pick = Pick(4);
    let mut hidden = 0;
    for (seed, boss) in (1u64..).zip(bosses) {
        let mut run = Run::new(&format!("HIDDEN0{seed}"), &Options::default());
        for kind in [
            JokerKind::Joker,
            JokerKind::JollyJoker,
            JokerKind::HalfJoker,
        ] {
            run.grant_joker(kind, Edition::None);
        }
        run.blinds.next = Slot::Boss;
        run.blinds.kinds[2] = boss;
        run.step(Action::SelectBlind).expect("the boss");
        while run.phase == Phase::Hand {
            hidden += run.state.hand.iter().filter(|c| c.face_down).count();
            hidden += run.state.jokers.iter().filter(|j| j.face_down).count();
            let mut other = run.clone();
            resample(&mut other, seed);
            assert_ne!(run, other);
            assert_eq!(View::new(&run), View::new(&other), "{boss:?}");
            let mut all = Vec::new();
            run.legal_actions(&mut all);
            all.retain(|a| matches!(a, Action::Play(_) | Action::Discard(_)));
            run.step(all[pick.below(all.len())]).expect("legal");
        }
    }
    assert!(hidden > 10);
}
