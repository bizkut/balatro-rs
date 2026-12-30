//! Plays hands by trying the promising plays and discards on many possible orders of the deck.
//!
//! Everything starts from a [`View`]: cards that nobody has seen are dealt anew for every try, so nothing hidden is used.

use crate::hands::{Choice, state_after_discard};
use crate::random::Random;
use crate::{Engine, Samples, View};
use balatro_exact::{Action, BlindKind, Card, Cards, Dice, RunState};

/// Choices that are tried on all decks, after a first look at all choices.
const FINALISTS: usize = 6;

/// A round as it could be: a view in which nothing is hidden, with the deck in some order.
#[derive(Clone)]
struct World {
    view: View,
    random: Random,
}

impl World {
    fn new(view: &View, mut random: Random) -> World {
        let mut unseen = view.unseen().to_vec();
        let count = unseen.len();
        random.pick(&mut unseen, count);
        let mut state = view.state().clone();
        state.hand.clear();
        for card in view.hand() {
            let card = card.or_else(|| unseen.pop());
            state.hand.extend(card);
        }
        // Cards that were discarded face down are not in the deck any more.
        state.deck = unseen;
        state.deck.truncate(view.deck_size());
        if state.jokers.iter().any(|joker| joker.face_down) {
            let count = state.jokers.len();
            random.pick(&mut state.jokers, count);
        }
        let view = view.with_open_state(state, view.forced());
        World { view, random }
    }

    /// Plays or discards and draws. `Some` with the result when the round is over.
    fn act(&mut self, action: Action) -> Option<bool> {
        let mut state = match action {
            Action::Play(cards) => {
                let mut state = self.view.state().clone();
                let cards = self.hook(&mut state, cards);
                let positions: Vec<usize> = (0..64).filter(|i| cards >> i & 1 != 0).collect();
                state.play_hand(&positions, &mut self.random);
                if state.chips >= state.blind.chips {
                    return Some(true);
                }
                if state.hands_left < 1 {
                    return Some(false);
                }
                state
            }
            Action::Discard(cards) => state_after_discard(&self.view, cards),
            _ => return Some(false),
        };
        let count = if state.blind.is_active(BlindKind::TheSerpent) {
            3
        } else {
            state.hand_size.max(0) as usize - state.hand.len().min(state.hand_size.max(0) as usize)
        };
        let from = state.deck.len().saturating_sub(count);
        let drawn = state.deck.split_off(from);
        state.hand.extend(drawn);
        if state.hand.is_empty() {
            return Some(false);
        }
        if state.blind.is_active(BlindKind::CrimsonHeart) && matches!(action, Action::Play(_)) {
            let before = state.jokers.iter().position(|joker| joker.debuff);
            let count = state.jokers.len();
            if count > 0 {
                let mut next = self.random.range("", 0, count as i32 - 1) as usize;
                if Some(next) == before && count > 1 {
                    next = (next + 1) % count;
                }
                for (i, joker) in state.jokers.iter_mut().enumerate() {
                    joker.debuff = i == next;
                }
            }
        }
        let mut forced = 0;
        if state.blind.is_active(BlindKind::CeruleanBell) {
            forced = 1 << self.random.range("", 0, state.hand.len() as i32 - 1);
        }
        self.view = self.view.with_open_state(state, forced);
        None
    }

    /// The Hook discards two of the other cards first. Returns the new positions of the played cards.
    fn hook(&mut self, state: &mut RunState, cards: Cards) -> Cards {
        if !state.blind.is_active(BlindKind::TheHook) {
            return cards;
        }
        let mut held: Vec<usize> = (0..state.hand.len())
            .filter(|i| cards >> i & 1 == 0)
            .collect();
        let gone = self.random.pick(&mut held, 2);
        let gone = gone.iter().fold(0u64, |m, i| m | 1 << i);
        let mut kept: Vec<Card> = Vec::with_capacity(state.hand.len());
        let mut positions = 0;
        for (i, card) in state.hand.iter().enumerate() {
            if gone >> i & 1 != 0 {
                state.discard.push(*card);
            } else {
                positions |= (cards >> i & 1) << kept.len();
                kept.push(*card);
            }
        }
        state.hand = kept;
        positions
    }
}

impl Engine {
    /// Whether the engine beats the blind in this world after an action, without searching itself.
    fn beats(&self, world: &World, action: Action) -> bool {
        let mut world = world.clone();
        let mut engine = Engine {
            samples: Samples {
                draw: self.samples.draw.min(10),
                discards: 0,
                search: 0,
                ..self.samples
            },
            random: world.random.clone(),
            model: None,
            record: None,
            memory: self.memory.clone(),
            weights: self.weights.clone(),
            curious: 0.0,
        };
        let mut next = action;
        loop {
            if let Some(won) = world.act(next) {
                return won;
            }
            match engine.consider_hand(&world.view, false).first() {
                Some(choice) => next = choice.action,
                None => return false,
            }
        }
    }

    /// The best of these choices, of which the first is the one to beat.
    pub(crate) fn search(&mut self, view: &View, choices: &[Choice]) -> Option<Action> {
        let own = choices.first()?.action;
        if choices.len() == 1 {
            return Some(own);
        }
        let worlds: Vec<World> = (0..self.samples.search)
            .map(|_| World::new(view, self.random.fork()))
            .collect();
        let (few, rest) = worlds.split_at(worlds.len().div_ceil(4));
        let wins = |worlds: &[World], action| {
            let won = worlds.iter().filter(|world| self.beats(world, action));
            won.count() as f64
        };
        // The estimate of the engine decides between equals.
        let first = |choice: &Choice| wins(few, choice.action) + 0.5 * choice.value;
        let mut rated: Vec<(f64, &Choice)> = choices.iter().map(|c| (first(c), c)).collect();
        if rated[0].0 >= few.len() as f64 + 0.45 {
            return Some(own);
        }
        rated[1..].sort_by(|a, b| b.0.total_cmp(&a.0));
        rated.truncate(FINALISTS);
        let mut best = (f64::NEG_INFINITY, own);
        for (sum, choice) in rated {
            let sum = sum + wins(rest, choice.action);
            if sum > best.0 {
                best = (sum, choice.action);
            }
        }
        Some(best.1)
    }
}
