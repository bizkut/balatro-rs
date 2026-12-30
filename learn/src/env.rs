use crate::observe::{ACTIONS, Observation};
use crate::random::Random;
use crate::{Profile, Unlocks};
use balatro_engine::{Appraiser, Decision, Engine, Samples, View, Weights};
use balatro_exact::{Options, Phase, Run, Slot};

/// Settings of the training environment.
#[derive(Clone, Debug)]
pub struct Config {
    /// Deck and stake; the locks come from `unlocks`.
    pub options: Options,
    pub unlocks: Unlocks,
    /// Sample counts of the engine that plays the hands.
    pub samples: Samples,
    /// Hands on which builds are measured for the observation.
    pub measure: usize,
    /// Reward for each of the 24 blinds, once.
    pub blind_reward: f32,
    /// Reward for winning.
    pub win_reward: f32,
    /// A run with more decisions than this goes around in circles and counts as lost.
    pub most_decisions: u32,
    /// Ask the engine what it would do at every decision, which takes time.
    pub teach: bool,
    /// Orders of the deck on which hands are tried in evaluations, 0 to leave them to the engine.
    pub search: u64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            options: Options::default(),
            unlocks: Unlocks::Random,
            samples: Samples::default(),
            measure: 16,
            blind_reward: 0.02,
            win_reward: 1.0,
            most_decisions: 1000,
            teach: false,
            search: 0,
        }
    }
}

/// How a run ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Finished {
    pub won: bool,
    /// The ante of the last blind, 9 after a win.
    pub ante: i32,
    /// Strategic decisions.
    pub decisions: u32,
    pub truncated: bool,
}

/// What an action led to.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Outcome {
    pub reward: f32,
    /// The run is over and another one has begun.
    pub finished: Option<Finished>,
}

/// Runs one after another. Only strategic decisions are asked for, the engine plays the hands.
#[derive(Clone, Debug)]
pub struct Env {
    config: Config,
    random: Random,
    run: Run,
    engine: Engine,
    appraiser: Appraiser,
    profile: Profile,
    /// The position of the current blind, counted from 0 in ante 1.
    blind: i32,
    /// Blinds that were paid for already. Hieroglyph leads back to earlier ones.
    paid: i32,
    decisions: u32,
    observation: Observation,
    advice: Option<usize>,
}

/// Lets the engine play the current hand until the next strategic decision. Returns `false` when there is none.
fn play_hands(run: &mut Run, engine: &mut Engine) -> bool {
    loop {
        if run.won || run.phase == Phase::Over {
            return false;
        }
        if !matches!(run.phase, Phase::Hand | Phase::CashOut) {
            return true;
        }
        // Without any cards the game waits forever, which counts as lost.
        let Some(decision) = engine.decide(&View::new(run)) else {
            return false;
        };
        decision
            .perform(run)
            .expect("the engine plays by the rules");
    }
}

pub(crate) fn measuring(samples: Samples, hands: usize) -> Samples {
    Samples {
        build: hands.max(1),
        ..samples
    }
}

impl Env {
    pub fn new(config: &Config, seed: u64) -> Self {
        let mut random = Random::new(seed);
        // The first run is replaced at once.
        let mut env = Env {
            run: Run::new("1", &config.options),
            engine: Engine::new(&Weights::default(), config.samples, 0),
            appraiser: Appraiser::new(&Weights::default(), config.samples, 0),
            profile: Profile::default(),
            blind: 0,
            paid: 0,
            decisions: 0,
            observation: Observation::empty(),
            advice: None,
            config: config.clone(),
            random: Random::new(random.next()),
        };
        env.restart();
        env
    }

    pub fn set_teach(&mut self, teach: bool) {
        self.config.teach = teach;
        if teach && self.advice.is_none() {
            self.look();
        }
    }

    pub fn run(&self) -> &Run {
        &self.run
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    pub fn observation(&self) -> &Observation {
        &self.observation
    }

    /// The action that the engine would choose, if it was asked.
    pub fn advice(&self) -> Option<usize> {
        self.advice
    }

    fn restart(&mut self) {
        let seed = self.random.seed();
        self.profile = Profile::sample(self.config.unlocks, &mut self.random);
        let options = Options {
            locks: self.profile.locks.clone(),
            ..self.config.options.clone()
        };
        self.run = Run::new(&seed, &options);
        // The engine's luck has nothing to do with that of the run.
        let weights = Weights::default();
        let samples = self.config.samples;
        self.engine = Engine::new(&weights, samples, self.random.next());
        let measuring = measuring(samples, self.config.measure);
        self.appraiser = Appraiser::new(&weights, measuring, self.random.next());
        (self.blind, self.paid, self.decisions) = (0, 0, 0);
        self.look();
    }

    fn look(&mut self) {
        let view = View::new(&self.run);
        let known = self.appraiser.appraise(&view);
        self.observation = Observation::new(&view, &known, &self.profile);
        self.advice = None;
        if self.config.teach {
            let decision = self.engine.decide(&view);
            let actions = &self.observation.actions;
            self.advice = decision.and_then(|decision| match decision {
                Decision::Act(action) => actions.iter().position(|a| *a == Some(action)),
                Decision::Arrange(_) => None,
            });
        }
    }

    /// Performs an action and everything up to the next strategic decision.
    ///
    /// # Panics
    /// When the action is not possible.
    pub fn step(&mut self, action: usize) -> Outcome {
        assert!(action < ACTIONS, "action {action}");
        let action = self.observation.actions[action].expect("a possible action");
        if self.run.phase == Phase::Blind {
            let slot = self.run.blinds.next as i32;
            self.blind = (self.run.state.ante - 1) * Slot::ALL.len() as i32 + slot;
        }
        self.run.step(action).expect("a legal action");
        self.decisions += 1;
        let mut outcome = Outcome::default();
        let playing = self.run.phase == Phase::Hand;
        let goes_on = play_hands(&mut self.run, &mut self.engine);
        // Whoever sees another decision after a hand has beaten the blind.
        if playing && (goes_on || self.run.won) {
            let new = self.blind + 1 - self.paid;
            if new > 0 {
                // Skipped blinds are paid with the next one that is beaten.
                outcome.reward += new as f32 * self.config.blind_reward;
                self.paid = self.blind + 1;
            }
        }
        if self.run.won {
            outcome.reward += self.config.win_reward;
        }
        let truncated = goes_on && self.decisions >= self.config.most_decisions;
        if !goes_on || truncated {
            outcome.finished = Some(Finished {
                won: self.run.won,
                ante: if self.run.won { 9 } else { self.run.state.ante },
                decisions: self.decisions,
                truncated,
            });
            self.restart();
        } else {
            self.look();
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use balatro_exact::{Action, Edition, JokerKind};

    fn act(env: &mut Env, wanted: Action) -> Outcome {
        let actions = &env.observation.actions;
        let at = actions.iter().position(|a| *a == Some(wanted));
        env.step(at.unwrap_or_else(|| panic!("{wanted:?} is not offered")))
    }

    /// An environment whose run wins every blind.
    fn strong() -> Env {
        let mut env = Env::new(&Config::default(), 1);
        for _ in 0..5 {
            let run = &mut env.run;
            run.grant_joker(JokerKind::Triboulet, Edition::Polychrome);
            run.state.jokers.last_mut().expect("just granted").x_mult = 100.0;
        }
        for kind in [JokerKind::Cavendish, JokerKind::Joker] {
            env.run.grant_joker(kind, Edition::Polychrome);
        }
        for hand in balatro_exact::Hand::ALL {
            env.run.grant_levels(hand, 200);
        }
        env.look();
        env
    }

    #[test]
    fn pays_every_blind_once() {
        let mut env = strong();
        let blind = env.config.blind_reward;
        assert_eq!(act(&mut env, Action::SelectBlind).reward, blind);
        assert_eq!(env.run.phase, Phase::Shop);
        assert_eq!(act(&mut env, Action::LeaveShop).reward, 0.0);
        // The skipped blind is paid with the boss.
        assert_eq!(act(&mut env, Action::SkipBlind).reward, 0.0);
        while env.run.phase == Phase::Pack {
            act(&mut env, Action::SkipPack);
        }
        assert_eq!(act(&mut env, Action::SelectBlind).reward, 2.0 * blind);
        assert_eq!(env.run.state.ante, 2);
        // As Hieroglyph does.
        env.run.state.ante = 1;
        for _ in 0..3 {
            act(&mut env, Action::LeaveShop);
            assert_eq!(act(&mut env, Action::SelectBlind).reward, 0.0);
        }
        assert_eq!(env.run.state.ante, 2);
        act(&mut env, Action::LeaveShop);
        assert_eq!(act(&mut env, Action::SelectBlind).reward, blind);
    }

    #[test]
    fn a_win_pays_most_and_ends_the_run() {
        let mut env = strong();
        env.run.state.ante = 8;
        let (mut reward, mut last) = (0.0, None);
        while last.is_none() {
            let action = if env.run.phase == Phase::Shop {
                Action::LeaveShop
            } else {
                Action::SelectBlind
            };
            let outcome = act(&mut env, action);
            (reward, last) = (reward + outcome.reward, outcome.finished);
        }
        let last = last.expect("the run is over");
        assert!(last.won && last.ante == 9 && !last.truncated);
        let expected = 24.0 * env.config.blind_reward + env.config.win_reward;
        assert!((reward - expected).abs() < 1e-5, "{reward}");
        assert_eq!((env.run.state.ante, env.paid, env.decisions), (1, 0, 0));
    }

    #[test]
    fn stops_runs_that_never_end() {
        let config = Config {
            most_decisions: 3,
            ..Config::default()
        };
        let mut env = Env::new(&config, 1);
        env.run = strong().run;
        env.look();
        act(&mut env, Action::SelectBlind);
        act(&mut env, Action::LeaveShop);
        let end = act(&mut env, Action::SelectBlind).finished;
        assert!(end.expect("stopped").truncated);
    }
}
