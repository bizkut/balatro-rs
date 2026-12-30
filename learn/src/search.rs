//! Plays hands by trying the engine's choices on many possible orders of the deck. Slow, to measure how much better
//! hands could be played than the engine plays them.

use crate::random::Random;
use balatro_engine::{Decision, Engine, Samples, View, Weights};
use balatro_exact::{Action, Phase, Run};

/// Gives everything that a player cannot know another value that is just as likely: the order of the deck, cards and
/// jokers that lie face down, and all future random numbers.
pub fn resample(run: &mut Run, seed: u64) {
    let mut random = Random::new(seed);
    run.reseed(&random.seed());
    let state = &mut run.state;
    let mut unseen = std::mem::take(&mut state.deck);
    let hidden = state.hand.iter().chain(&state.discard);
    unseen.extend(hidden.filter(|card| card.face_down));
    // Not in the order in which they really are.
    unseen.sort_unstable_by_key(|card| card.id);
    random.shuffle(&mut unseen);
    let hidden = state.hand.iter_mut().chain(&mut state.discard);
    for place in hidden.filter(|card| card.face_down) {
        let card = unseen.pop().expect("as many as before");
        // These belong to the place and not to the card.
        let forced_selection = place.forced_selection;
        *place = card;
        (place.face_down, place.forced_selection) = (true, forced_selection);
    }
    for card in &mut unseen {
        (card.face_down, card.forced_selection) = (false, false);
    }
    state.deck = unseen;
    if state.jokers.iter().any(|joker| joker.face_down) {
        state.jokers.sort_unstable_by_key(|joker| joker.id);
        random.shuffle(&mut state.jokers);
    }
}

/// A better but much slower player of hands.
#[derive(Clone, Debug)]
pub struct Search {
    engine: Engine,
    random: Random,
    worlds: u64,
    most: usize,
}

impl Search {
    /// `worlds`: orders of the deck on which every choice is tried.
    pub fn new(worlds: u64, samples: Samples, seed: u64) -> Self {
        Search {
            engine: Engine::new(&Weights::default(), samples, seed),
            random: Random::new(!seed),
            worlds,
            most: 12,
        }
    }

    /// The engine finishes the blind after this action. Whether it wins.
    fn wins(run: &Run, action: Action, seed: u64) -> bool {
        let quick = Samples {
            outlook: 4,
            draw: 4,
            order: 1,
            hidden: 2,
            hidden_plays: 5,
            luck: 6,
            plays: 3,
            plays_filled: 5,
            ..Samples::default()
        };
        let mut run = run.clone();
        resample(&mut run, seed);
        let mut engine = Engine::new(&Weights::default(), quick, seed);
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

    /// The play or discard that wins the blind most often. `None` without any cards.
    pub fn decide(&mut self, run: &Run) -> Option<Action> {
        let choices = self.engine.consider_hand(&View::new(run), false);
        let mut best = *choices.first()?;
        if choices.len() == 1 {
            return Some(best.action);
        }
        let mut order: Vec<_> = choices.iter().collect();
        order.sort_by(|a, b| b.value.total_cmp(&a.value));
        let worlds: Vec<u64> = (0..self.worlds).map(|_| self.random.next()).collect();
        let mut most = f64::NEG_INFINITY;
        // The engine's own choice comes first and stays when nothing is better.
        for choice in std::iter::once(&choices[0]).chain(order.into_iter().take(self.most)) {
            let wins = worlds
                .iter()
                .filter(|w| Self::wins(run, choice.action, **w));
            let value = wins.count() as f64 / worlds.len() as f64 + 0.05 * choice.value;
            if value > most + 1e-9 {
                (best, most) = (*choice, value);
            }
        }
        Some(best.action)
    }
}
