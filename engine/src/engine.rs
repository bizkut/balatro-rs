use crate::random::Random;
use crate::{Judged, Model, Sample, View, Weights};
use balatro_exact::{Action, ConsumableKind, Dice, Phase, Run, Slot};
use std::sync::Arc;

/// How often things are sampled: more is slower but less noisy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Samples {
    /// Hands on which builds are compared in the shop.
    pub build: usize,
    /// Fresh hands that tell what the hands still to come are worth.
    pub outlook: usize,
    /// Draws after each play or discard that is considered.
    pub draw: usize,
    /// Hands on which joker orders are compared.
    pub order: usize,
    /// Guesses of face-down cards per play.
    pub hidden: usize,
    /// Plays that are checked with guesses of face-down cards.
    pub hidden_plays: usize,
    /// Rolls of a lucky play in the last hand.
    pub luck: usize,
    /// Different plays that are considered.
    pub plays: usize,
    /// The same with versions that also get rid of useless cards.
    pub plays_filled: usize,
    /// Discards out of all possible ones that are considered next to the usual ones.
    pub discards: usize,
    /// Orders of the deck on which every promising play and discard is tried, 0 for none. Much slower.
    pub search: usize,
}

impl Default for Samples {
    fn default() -> Self {
        Samples {
            build: 24,
            outlook: 16,
            draw: 40,
            order: 4,
            hidden: 6,
            hidden_plays: 15,
            luck: 20,
            plays: 6,
            plays_filled: 12,
            discards: 0,
            search: 0,
        }
    }
}

impl Samples {
    /// Sets a number by its name. Returns `false` if there is none.
    pub fn set(&mut self, name: &str, n: usize) -> bool {
        let field = match name {
            "build" => &mut self.build,
            "outlook" => &mut self.outlook,
            "draw" => &mut self.draw,
            "order" => &mut self.order,
            "hidden" => &mut self.hidden,
            "hidden_plays" => &mut self.hidden_plays,
            "luck" => &mut self.luck,
            "plays" => &mut self.plays,
            "discards" => &mut self.discards,
            "search" => &mut self.search,
            "plays_filled" => &mut self.plays_filled,
            _ => return false,
        };
        *field = if matches!(name, "discards" | "search") {
            n
        } else {
            n.max(1)
        };
        true
    }
}

/// What the engine wants to do.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Decision {
    Act(Action),
    /// Put the jokers into this order, given as their current positions.
    Arrange(Vec<usize>),
}

impl Decision {
    pub fn is_legal(&self, run: &Run) -> bool {
        match self {
            Decision::Act(action) => run.is_legal(*action),
            Decision::Arrange(order) => {
                let mut sorted = order.clone();
                sorted.sort_unstable();
                sorted.into_iter().eq(0..run.state.jokers.len())
            }
        }
    }

    pub fn perform(&self, run: &mut Run) -> Result<(), balatro_exact::Illegal> {
        match self {
            Decision::Act(action) => run.step(*action),
            Decision::Arrange(order) => {
                run.arrange_jokers(order);
                Ok(())
            }
        }
    }
}

/// What the engine remembers between decisions.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Memory {
    /// Id of the joker for which another one was sold.
    pub pending: Option<u32>,
    /// Round and ids of the jokers that are already in the best order.
    pub ordered: Option<(u32, Vec<u32>)>,
    /// The last situation in which consumables were considered: round, hands played, discards used, consumables.
    pub considered: Option<(u32, u32, u32, Vec<ConsumableKind>)>,
    /// Round and number of jokers of the values in `outlook`.
    pub outlook_for: Option<(u32, usize)>,
    /// Average best score of a fresh hand, without and with one discard.
    pub outlook: (f64, f64),
}

/// Plays one run; every run needs a new engine.
#[derive(Clone, Debug)]
pub struct Engine {
    pub(crate) weights: Weights,
    pub(crate) samples: Samples,
    pub(crate) random: Random,
    pub(crate) model: Option<Arc<Model>>,
    /// The last decision that the model judged.
    pub(crate) judged: Option<(View, Vec<Judged>)>,
    /// Judged states, when somebody wants them.
    pub(crate) record: Option<Vec<Sample>>,
    /// Chance to skip a blind just to see what happens.
    pub curious: f64,
    pub memory: Memory,
}

impl Engine {
    /// `seed` is for the engine's own random numbers and must not depend on hidden things of the run.
    pub fn new(weights: &Weights, samples: Samples, seed: u64) -> Self {
        Engine {
            weights: weights.clone(),
            samples,
            random: Random::new(seed),
            model: None,
            judged: None,
            record: None,
            curious: 0.0,
            memory: Memory::default(),
        }
    }

    /// Lets a model decide everything between two rounds.
    pub fn with_model(mut self, model: Arc<Model>) -> Self {
        self.model = Some(model);
        self
    }

    /// Decides what to do next; `None` when there is nothing left to do.
    pub fn decide(&mut self, view: &View) -> Option<Decision> {
        let decision = self.choose(view);
        if let Some(Decision::Act(action)) = decision {
            self.note(view, action);
        }
        decision
    }

    fn choose_blind(&mut self, view: &View) -> Action {
        if self.curious > 0.0 && view.next_blind() != Slot::Boss {
            let curious = self.random.roll("") < self.curious;
            if curious {
                return Action::SkipBlind;
            }
        }
        self.choose_judged(view, 0.0).unwrap_or(Action::SelectBlind)
    }

    fn choose(&mut self, view: &View) -> Option<Decision> {
        let act = |action| Some(Decision::Act(action));
        match view.phase() {
            Phase::Blind => act(self.choose_blind(view)),
            Phase::Hand => {
                let prepared = self.prepare_hand(view);
                prepared.or_else(|| self.decide_hand(view).map(Decision::Act))
            }
            Phase::CashOut => act(Action::CashOut),
            Phase::Shop => act(self.decide_shop(view)),
            Phase::Pack => act(self.decide_pack(view)),
            Phase::Over => None,
        }
    }
}
