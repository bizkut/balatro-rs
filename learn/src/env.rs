use crate::observe::{ACTIONS, Observation};
use crate::random::Random;
use crate::seat::{Look, Seat};
use crate::{Net, Profile, Unlocks};
use balatro_engine::{Decision, Model, Samples, View};
use balatro_exact::{Options, Phase, Run, Slot};
use std::sync::Arc;

/// Settings of the training environment.
#[derive(Clone, Debug)]
pub struct Config {
    /// Deck and stake; the locks come from `unlocks`.
    pub options: Options,
    pub unlocks: Unlocks,
    /// Let the network choose among the engine's plays and discards, and use or sell things during a hand.
    pub hands: bool,
    /// Win chances that the engine judges for what can be done between two rounds. With it the engine is a better teacher.
    pub model: Option<Arc<Model>>,
    /// Whether the network sees these chances, which takes time.
    pub judged: bool,
    /// Sample counts of the engine.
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

impl Config {
    /// The settings with which this network was trained.
    pub fn for_net(self, net: &Net) -> Self {
        Config {
            hands: net.hands,
            judged: net.judged,
            measure: net.measure,
            ..self
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            options: Options::default(),
            unlocks: Unlocks::Random,
            hands: false,
            model: None,
            judged: false,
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
    /// Decisions of the network.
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

/// Runs one after another. Only the decisions of the network are asked for, the engine does the rest.
#[derive(Clone, Debug)]
pub struct Env {
    config: Config,
    random: Random,
    run: Run,
    seat: Seat,
    /// The position of the current blind, counted from 0 in ante 1.
    blind: i32,
    /// Blinds that were paid for already. Hieroglyph leads back to earlier ones.
    paid: i32,
    decisions: u32,
    observation: Observation,
    advice: Option<usize>,
}

impl Env {
    pub fn new(config: &Config, seed: u64) -> Self {
        // The first run is replaced at once.
        let mut env = Env {
            run: Run::new("1", &config.options),
            seat: Seat::new(config, Profile::default(), 0),
            blind: 0,
            paid: 0,
            decisions: 0,
            observation: Observation::empty(),
            advice: None,
            config: config.clone(),
            random: Random::new(seed),
        };
        env.restart();
        env
    }

    pub fn set_teach(&mut self, teach: bool) {
        self.config.teach = teach;
        if teach && self.advice.is_none() {
            self.advice = self.seat.advise(&View::new(&self.run), &self.observation);
        }
    }

    pub fn run(&self) -> &Run {
        &self.run
    }

    pub fn profile(&self) -> &Profile {
        self.seat.profile()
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
        let profile = Profile::sample(self.config.unlocks, &mut self.random);
        let options = Options {
            locks: profile.locks.clone(),
            ..self.config.options.clone()
        };
        self.run = Run::new(&seed, &options);
        // The engine's luck has nothing to do with that of the run.
        self.seat = Seat::new(&self.config, profile, self.random.next());
        (self.blind, self.paid, self.decisions) = (0, 0, 0);
        self.go_on(&mut 0.0);
    }

    fn perform(&mut self, decision: &Decision, reward: &mut f32) {
        let run = &mut self.run;
        if run.phase == Phase::Blind {
            let slot = run.blinds.next as i32;
            self.blind = (run.state.ante - 1) * Slot::ALL.len() as i32 + slot;
        }
        let playing = run.phase == Phase::Hand;
        decision.perform(run).expect("a legal decision");
        let beaten = playing && (run.won || run.phase == Phase::CashOut);
        let new = self.blind + 1 - self.paid;
        if beaten && new > 0 {
            // Skipped blinds are paid with the next one that is beaten.
            *reward += new as f32 * self.config.blind_reward;
            self.paid = self.blind + 1;
        }
    }

    /// Lets the engine act until the next decision of the network. Returns `false` when the run is over, or when no card
    /// is left, where the game waits forever.
    fn go_on(&mut self, reward: &mut f32) -> bool {
        while !self.run.won && self.run.phase != Phase::Over {
            let view = View::new(&self.run);
            match self.seat.look(&view) {
                Look::Do(decision) => self.perform(&decision, reward),
                Look::Choose(seen) => {
                    self.observation = *seen;
                    let teach = self.config.teach;
                    let advice = teach.then(|| self.seat.advise(&view, &self.observation));
                    self.advice = advice.flatten();
                    return true;
                }
                Look::Nothing => return false,
            }
        }
        false
    }

    /// Performs an action and everything up to the next decision of the network.
    ///
    /// # Panics
    /// When the action is not possible.
    pub fn step(&mut self, action: usize) -> Outcome {
        assert!(action < ACTIONS, "action {action}");
        let action = self.observation.actions[action].expect("a possible action");
        let mut outcome = Outcome::default();
        self.decisions += 1;
        self.perform(&Decision::Act(action), &mut outcome.reward);
        let goes_on = self.go_on(&mut outcome.reward);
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
        env.go_on(&mut 0.0);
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
        env.go_on(&mut 0.0);
        act(&mut env, Action::SelectBlind);
        act(&mut env, Action::LeaveShop);
        let end = act(&mut env, Action::SelectBlind).finished;
        assert!(end.expect("stopped").truncated);
    }
}
