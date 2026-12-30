use crate::env::measuring;
use crate::{Net, Observation, Profile, best_legal};
use balatro_engine::{Appraiser, Decision, Engine, Samples, View, Weights};
use balatro_exact::Phase;
use std::sync::Arc;

/// Plays one run: the network decides about strategy, the engine plays the hands. Every run needs a new player.
#[derive(Clone, Debug)]
pub struct Player {
    net: Arc<Net>,
    engine: Engine,
    appraiser: Appraiser,
    profile: Profile,
}

impl Player {
    /// `measure`: hands on which builds are measured, as in training. `seed` must not depend on hidden things of the
    /// run.
    pub fn new(
        net: Arc<Net>,
        profile: Profile,
        samples: Samples,
        measure: usize,
        seed: u64,
    ) -> Self {
        let weights = Weights::default();
        Player {
            net,
            engine: Engine::new(&weights, samples, seed),
            appraiser: Appraiser::new(&weights, measuring(samples, measure), !seed),
            profile,
        }
    }

    pub fn observe(&mut self, view: &View) -> Observation {
        let known = self.appraiser.appraise(view);
        Observation::new(view, &known, &self.profile)
    }

    /// The next move; `None` when there is nothing left to do.
    pub fn decide(&mut self, view: &View) -> Option<Decision> {
        if !matches!(view.phase(), Phase::Blind | Phase::Shop | Phase::Pack) {
            return self.engine.decide(view);
        }
        let seen = self.observe(view);
        let best = best_legal(&self.net.run(&seen).logits, &seen.actions)?;
        seen.actions[best].map(Decision::Act)
    }
}
