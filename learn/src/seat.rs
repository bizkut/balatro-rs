use crate::{Config, Observation, Profile};
use balatro_engine::{Appraiser, Choice, Decision, Engine, Samples, View, Weights};
use balatro_exact::{BlindKind, Phase, RunState};

/// What a run waits for.
pub(crate) enum Look {
    /// The engine decides about this.
    Do(Decision),
    /// The network has to choose.
    Choose(Box<Observation>),
    /// Nothing is possible any more.
    Nothing,
}

/// Where the network sits in a run: turns what a player sees into decisions for the network and does everything else with
/// the engine. Training and playing share it. Every run needs a new one.
#[derive(Clone, Debug)]
pub(crate) struct Seat {
    engine: Engine,
    appraiser: Appraiser,
    profile: Profile,
    hands: bool,
    judged: bool,
    /// The plays and discards of the last look at a hand.
    choices: Vec<Choice>,
}

impl Seat {
    /// `seed` must not depend on hidden things of the run.
    pub fn new(config: &Config, profile: Profile, seed: u64) -> Self {
        let weights = Weights::default();
        let measuring = Samples {
            build: config.measure.max(1),
            ..config.samples
        };
        let mut engine = Engine::new(&weights, config.samples, seed);
        if let Some(model) = &config.model {
            engine = engine.with_model(model.clone());
        }
        Seat {
            engine,
            appraiser: Appraiser::new(&weights, measuring, !seed),
            profile,
            hands: config.hands,
            judged: config.judged,
            choices: Vec::new(),
        }
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Whether there is anything to decide besides the only sensible play.
    fn is_open(&self, state: &RunState) -> bool {
        let leaf = state.blind.is_active(BlindKind::VerdantLeaf) && !state.jokers.is_empty();
        self.choices.len() > 1 || !state.consumables.is_empty() || leaf
    }

    /// What the engine does without a network.
    pub fn engine_decides(&mut self, view: &View) -> Option<Decision> {
        self.engine.decide(view)
    }

    pub fn look(&mut self, view: &View) -> Look {
        self.choices.clear();
        let known = match view.phase() {
            Phase::Blind | Phase::Shop | Phase::Pack => self.appraiser.appraise(view),
            Phase::Hand if self.hands => {
                if let Some(order) = self.engine.arrange(view) {
                    return Look::Do(order);
                }
                self.choices = self.engine.consider_hand(view, true);
                let Some(first) = self.choices.first() else {
                    return Look::Nothing;
                };
                if !self.is_open(view.state()) {
                    return Look::Do(Decision::Act(first.action));
                }
                self.appraiser.appraise_hand(view)
            }
            _ => return self.engine.decide(view).map_or(Look::Nothing, Look::Do),
        };
        let judged = if self.judged {
            self.engine.judge_actions(view)
        } else {
            Vec::new()
        };
        let seen = Observation::new(view, &known, &self.choices, &judged, &self.profile);
        Look::Choose(Box::new(seen))
    }

    /// The action that the engine would choose after `look`. `None` when it is not among the possible ones.
    pub fn advise(&mut self, view: &View, seen: &Observation) -> Option<usize> {
        let action = if view.phase() == Phase::Hand {
            let selling = self.engine.sell_in_hand(view);
            let using = selling.or_else(|| self.engine.use_in_hand(view));
            using.or(self.choices.first().map(|choice| choice.action))
        } else {
            match self.engine.decide(view) {
                Some(Decision::Act(action)) => Some(action),
                _ => None,
            }
        };
        seen.actions
            .iter()
            .position(|a| a.is_some() && *a == action)
    }
}
