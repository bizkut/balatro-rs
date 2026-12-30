//! Whole runs: every decision is possible, runs end, the same seeds give the same results, and nothing hidden
//! changes a decision.

use balatro_engine::{Decision, Engine, Samples, View, Weights, play};
use balatro_exact::*;

fn engine(seed: u64) -> Engine {
    Engine::new(&Weights::default(), Samples::default(), seed)
}

/// `play` panics when a decision is impossible or a run does not end.
#[test]
fn plays_all_decks_and_stakes() {
    for (n, deck) in (0u8..).zip([BackKind::ALL; 3].concat()) {
        let options = Options {
            deck,
            stake: n % 8 + 1,
            ..Options::default()
        };
        let seed = format!("DECK{n}");
        let end = play(&mut Run::new(&seed, &options), &mut engine(u64::from(n)));
        assert!(end.round > 0);
        if n % 8 == 0 {
            let again = play(&mut Run::new(&seed, &options), &mut engine(u64::from(n)));
            assert_eq!(end, again, "{seed}");
        }
    }
}

/// Another run that looks the same to a player: other cards lie face down, the deck and hidden jokers have another
/// order.
fn disguised(run: &Run) -> Run {
    let mut other = run.clone();
    let state = &mut other.state;
    state.deck.reverse();
    state.deck.rotate_left(run.state.deck.len() / 3);
    let hidden = state.hand.iter_mut().chain(&mut state.discard);
    for (card, other) in hidden.filter(|c| c.face_down).zip(&mut state.deck) {
        std::mem::swap(card, other);
        std::mem::swap(&mut card.face_down, &mut other.face_down);
    }
    if state.jokers.iter().any(|j| j.face_down) {
        state.jokers.reverse();
    }
    other
}

#[test]
fn never_uses_hidden_information() {
    let bosses = [
        BlindKind::TheHouse,
        BlindKind::TheWheel,
        BlindKind::TheMark,
        BlindKind::TheFish,
        BlindKind::AmberAcorn,
    ];
    let mut hidden = [0; 3];
    for (n, boss) in [bosses; 3].concat().into_iter().enumerate() {
        let mut run = Run::new(&format!("HIDDEN{n}"), &Options::default());
        let mut engine = engine(n as u64);
        while run.state.ante < 4 && run.phase != Phase::Over {
            if run.blinds.next != Slot::Boss {
                run.blinds.kinds[2] = boss;
            }
            let view = View::new(&run);
            let disguised = disguised(&run);
            assert_eq!(view, View::new(&disguised), "{boss:?}");
            let state = &run.state;
            hidden[0] += state.hand.iter().filter(|c| c.face_down).count();
            hidden[1] += state.discard.iter().filter(|c| c.face_down).count();
            hidden[2] += state.jokers.iter().filter(|j| j.face_down).count();
            let Some(decision) = engine.decide(&view) else {
                break;
            };
            decision.perform(&mut run).expect("a legal move");
        }
    }
    assert!(
        hidden.iter().all(|&n| n > 0),
        "nothing was hidden: {hidden:?}"
    );
}

#[test]
fn puts_multipliers_to_the_right() {
    let mut run = Run::new("ORDER", &Options::default());
    for kind in [JokerKind::Cavendish, JokerKind::Joker, JokerKind::HalfJoker] {
        run.grant_joker(kind, Edition::None);
    }
    run.step(Action::SelectBlind).expect("the first blind");
    let mut engine = engine(1);
    let decision = engine.decide(&View::new(&run)).expect("a hand");
    let Decision::Arrange(order) = &decision else {
        panic!("{decision:?} instead of another order");
    };
    assert_eq!(order[2], 0, "Cavendish comes last: {order:?}");
    decision.perform(&mut run).expect("possible");
    let next = engine.decide(&View::new(&run));
    assert!(
        matches!(next, Some(Decision::Act(_))),
        "only once: {next:?}"
    );
}

#[test]
fn takes_a_certain_win() {
    let mut run = Run::new("WIN", &Options::default());
    run.step(Action::SelectBlind).expect("the first blind");
    run.state.blind.chips = 1.0;
    let Some(Decision::Act(Action::Play(cards))) = engine(1).decide(&View::new(&run)) else {
        panic!("any play wins");
    };
    assert_eq!(cards.count_ones(), 1, "with as few cards as possible");
}
