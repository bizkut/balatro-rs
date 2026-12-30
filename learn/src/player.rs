use crate::observe::ACTIONS;
use crate::seat::{Look, Seat};
use crate::{Config, Net, Observation, Profile};
use balatro_engine::{Decision, View};
use balatro_exact::Action;
use std::sync::Arc;

/// Plays one run: the network decides, the engine does what the network was not trained for. Every run needs a new
/// player.
#[derive(Clone, Debug)]
pub struct Player {
    /// Without it the engine decides everything.
    net: Option<Arc<Net>>,
    seat: Seat,
}

/// What the network thinks about a decision.
#[derive(Clone, PartialEq, Debug)]
pub struct Opinion {
    /// All possible actions with the network's preference for them, most probable first.
    pub actions: Vec<(Action, f32)>,
    /// Chance to win the run.
    pub win: f32,
}

/// A move, with the opinion of whoever was asked.
#[derive(Clone, PartialEq, Debug)]
pub struct Move {
    pub decision: Decision,
    /// That of the network.
    pub opinion: Option<Opinion>,
    /// The chances to win after different actions that the engine's model judged, best first. Empty without a model, and
    /// when the network decided.
    pub judged: Vec<(Action, f32)>,
}

impl Player {
    /// How the network was trained comes from the network. With `samples.search` the engine replaces its plays and discards
    /// by better ones. `seed` must not depend on hidden things of the run.
    pub fn new(net: Option<Arc<Net>>, config: &Config, profile: Profile, seed: u64) -> Self {
        let config = config.clone();
        let config = match &net {
            Some(net) => config.for_net(net),
            None => config,
        };
        Player {
            net,
            seat: Seat::new(&config, profile, seed),
        }
    }

    /// The next move; `None` when there is nothing left to do.
    pub fn decide(&mut self, view: &View) -> Option<Move> {
        let Some(net) = &self.net else {
            let (decision, judged) = self.seat.engine_decides(view)?;
            return Some(Move {
                decision,
                opinion: None,
                judged,
            });
        };
        match self.seat.look(view) {
            Look::Do(decision) => Some(Move {
                decision,
                opinion: None,
                judged: Vec::new(),
            }),
            Look::Choose(seen) => {
                let mut found = think(net, &seen)?;
                let action = match &found.decision {
                    Decision::Act(action @ (Action::Play(_) | Action::Discard(_))) => Some(*action),
                    _ => None,
                };
                if action.is_some()
                    && let Some(better) = self.seat.search(view)
                {
                    found.decision = Decision::Act(better);
                }
                Some(found)
            }
            Look::Nothing => None,
        }
    }
}

fn think(net: &Net, seen: &Observation) -> Option<Move> {
    let output = net.run(seen);
    let mut actions: Vec<(Action, f32)> = (0..ACTIONS)
        .filter_map(|i| seen.actions[i].map(|action| (action, output.logits[i])))
        .collect();
    // Equal ones stay in their order.
    actions.sort_by(|a, b| b.1.total_cmp(&a.1));
    let most = actions.first()?.1;
    actions.iter_mut().for_each(|(_, x)| *x = (*x - most).exp());
    let all: f32 = actions.iter().map(|(_, x)| x).sum();
    actions.iter_mut().for_each(|(_, x)| *x /= all);
    Some(Move {
        decision: Decision::Act(actions[0].0),
        opinion: Some(Opinion {
            actions,
            win: output.win,
        }),
        judged: Vec::new(),
    })
}
