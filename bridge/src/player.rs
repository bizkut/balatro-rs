use crate::answer;
use crate::read::{Field, Result};
use crate::state::read_state;
use balatro_engine::{Decision, View};
use balatro_exact::{Action, JokerKind, Locks, TagKind, VoucherKind};
use balatro_learn::{Config, Net, Profile, Search};
use serde_json::{Value, json};
use std::sync::Arc;

/// Alternatives that are shown besides the best action.
const ALTERNATIVES: usize = 2;

/// Settings of a run.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct NewRun {
    pub locks: Locks,
    pub player_seed: u64,
    /// Orders of the deck on which plays are tried, 0 for none.
    pub search: u64,
}

impl NewRun {
    pub fn read(options: &Value) -> Result<Self> {
        let v = Field::new(options);
        let locks = v.get("locks");
        // Missing means that everything is unlocked.
        let keys = |name| match locks.get(name).some() {
            Some(list) => list.list(),
            None => Ok(Vec::new()),
        };
        fn read<T>(keys: Vec<Field>, find: fn(&str) -> Option<T>) -> Result<Vec<T>> {
            let read = |key: &Field| key.named(find, "a key of the game");
            keys.iter().map(read).collect()
        }
        let search = v.get("search");
        if search.int_or(0u64)? > 1000 {
            return Err(search.wrong("at most 1000"));
        }
        Ok(NewRun {
            locks: Locks {
                jokers: read(keys("jokers")?, JokerKind::from_key)?,
                vouchers: read(keys("vouchers")?, VoucherKind::from_key)?,
                tags: read(keys("tags")?, TagKind::from_key)?,
            },
            player_seed: v.get("player_seed").int_or(0)?,
            search: search.int_or(0)?,
        })
    }
}

/// Plays with a network, or with the engine alone, whatever run the game shows.
pub struct Player {
    net: Option<Arc<Net>>,
    run: NewRun,
    player: balatro_learn::Player,
    search: Search,
}

impl Player {
    pub fn new(net: Option<Net>) -> Self {
        let net = net.map(Arc::new);
        let (player, search) = Player::begin(&net, &NewRun::default());
        Player {
            net,
            run: NewRun::default(),
            player,
            search,
        }
    }

    fn begin(net: &Option<Arc<Net>>, run: &NewRun) -> (balatro_learn::Player, Search) {
        let config = Config::default();
        let profile = Profile {
            locks: run.locks.clone(),
        };
        let seed = run.player_seed;
        (
            balatro_learn::Player::new(net.clone(), &config, profile, seed),
            Search::new(run.search, config.samples, seed),
        )
    }

    pub fn new_run(&mut self, run: NewRun) {
        (self.player, self.search) = Player::begin(&self.net, &run);
        self.run = run;
    }

    /// The answer to a state.
    pub fn decide(&mut self, state: &Value) -> Result<Value> {
        // The seed is for what nobody can know.
        let run = read_state(state, &self.run.locks, "UNKNOWN")?;
        let view = View::new(&run);
        let Some(found) = self.player.decide(&view) else {
            return Ok(json!({ "action": null }));
        };
        let mut decision = found.decision;
        let mut by = if found.opinion.is_some() {
            "network"
        } else {
            "engine"
        };
        let hand = matches!(
            decision,
            Decision::Act(Action::Play(_) | Action::Discard(_))
        );
        if hand
            && self.run.search > 0
            && let Some(better) = self.search.decide(&run)
        {
            (decision, by) = (Decision::Act(better), "search");
        }
        let mut answer = json!({"action": answer::action(&decision), "by": by});
        if let Some(opinion) = found.opinion {
            let short = |x: f32| (f64::from(x) * 1e4).round() / 1e4;
            answer["win"] = short(opinion.win).into();
            let chosen = |action: &Action| Decision::Act(*action) == decision;
            let own = opinion.actions.iter().find(|(action, _)| chosen(action));
            if let Some((_, probability)) = own {
                answer["probability"] = short(*probability).into();
            }
            let others = opinion.actions.iter().filter(|(action, _)| !chosen(action));
            let others = others.take(ALTERNATIVES).map(|(action, probability)| {
                json!({
                    "action": answer::action(&Decision::Act(*action)),
                    "probability": short(*probability),
                })
            });
            answer["alternatives"] = others.collect();
        }
        if let Decision::Act(Action::Play(cards)) = decision {
            answer["score"] = answer::score(&view, cards);
        }
        Ok(answer)
    }
}
