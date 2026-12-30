use crate::seat::{Look, Seat};
use crate::{Config, Net, Observation, Profile, best_legal};
use balatro_engine::{Decision, View};
use std::sync::Arc;

/// Plays one run: the network decides, the engine does what the network was not trained for. Every run needs a new
/// player.
#[derive(Clone, Debug)]
pub struct Player {
    net: Arc<Net>,
    seat: Seat,
}

impl Player {
    /// `config` as in training. `seed` must not depend on hidden things of the run.
    pub fn new(net: Arc<Net>, config: &Config, profile: Profile, seed: u64) -> Self {
        Player {
            net,
            seat: Seat::new(config, profile, seed),
        }
    }

    /// The next move; `None` when there is nothing left to do.
    pub fn decide(&mut self, view: &View) -> Option<Decision> {
        match self.seat.look(view) {
            Look::Do(decision) => Some(decision),
            Look::Choose(seen) => self.choose(&seen),
            Look::Nothing => None,
        }
    }

    fn choose(&self, seen: &Observation) -> Option<Decision> {
        let best = best_legal(&self.net.run(seen).logits, &seen.actions)?;
        seen.actions[best].map(Decision::Act)
    }
}
