use crate::random::Random;
use crate::{Config, Net, Player, Profile, Search};
use balatro_engine::{Decision, Engine, View, Weights};
use balatro_exact::{Action, Options, Phase, Run};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Who plays.
#[derive(Clone, Debug)]
pub enum Opponent {
    Engine,
    /// The network with the engine's hands, always the most probable action.
    Net(Arc<Net>),
}

/// A complete run.
#[derive(Clone, Debug)]
pub struct Game {
    pub seed: String,
    pub options: Options,
    pub won: bool,
    /// The ante of the last blind, 9 after a win.
    pub ante: i32,
    /// Decisions about strategy.
    pub decisions: u32,
    pub truncated: bool,
    /// Everything that was done.
    pub moves: Vec<Decision>,
}

fn play(who: &Opponent, seed: String, options: Options, number: u64, config: &Config) -> Game {
    let mut run = Run::new(&seed, &options);
    let profile = Profile {
        locks: options.locks.clone(),
    };
    let mut engine = Engine::new(&Weights::default(), config.samples, number);
    let mut player = match who {
        Opponent::Engine => None,
        Opponent::Net(net) => Some(Player::new(
            net.clone(),
            profile,
            config.samples,
            config.measure,
            number,
        )),
    };
    let mut search = Search::new(config.search, config.samples, number);
    let (mut moves, mut decisions) = (Vec::new(), 0);
    while !run.won && run.phase != Phase::Over && decisions < config.most_decisions {
        let view = View::new(&run);
        let decision = match &mut player {
            Some(player) => player.decide(&view),
            None => engine.decide(&view),
        };
        let Some(mut decision) = decision else {
            break;
        };
        let hand = matches!(
            decision,
            Decision::Act(Action::Play(_) | Action::Discard(_))
        );
        if config.search > 0 && hand {
            decision = Decision::Act(search.decide(&run).expect("the engine found something"));
        }
        decisions += u32::from(!matches!(run.phase, Phase::Hand | Phase::CashOut));
        decision.perform(&mut run).expect("a legal move");
        moves.push(decision);
    }
    Game {
        won: run.won,
        ante: if run.won { 9 } else { run.state.ante },
        truncated: decisions >= config.most_decisions && !run.won,
        seed,
        options,
        decisions,
        moves,
    }
}

/// Plays the seeds `prefix` + number. The same numbers have the same runs and unlocked things for every player, and
/// results do not depend on the number of threads.
pub fn evaluate(
    who: &Opponent,
    prefix: &str,
    numbers: std::ops::Range<u64>,
    threads: usize,
    config: &Config,
) -> Vec<Game> {
    let numbers: Vec<u64> = numbers.collect();
    let next = AtomicUsize::new(0);
    let work = || {
        let mut games = Vec::new();
        while let Some(&number) = numbers.get(next.fetch_add(1, Ordering::Relaxed)) {
            let mut random = Random::new(number);
            let locks = Profile::sample(config.unlocks, &mut random).locks;
            let options = Options {
                locks,
                ..config.options.clone()
            };
            let seed = format!("{prefix}{number}");
            games.push((number, play(who, seed, options, number, config)));
        }
        games
    };
    let mut games: Vec<(u64, Game)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads.max(1)).map(|_| scope.spawn(work)).collect();
        let games = threads.into_iter();
        games
            .flat_map(|t| t.join().expect("a game failed"))
            .collect()
    });
    games.sort_unstable_by_key(|(number, _)| *number);
    games.into_iter().map(|(_, game)| game).collect()
}

/// Repeats the moves of a game with nothing but the rules and tells whether they end in the same way.
pub fn replay(game: &Game) -> bool {
    let mut run = Run::new(&game.seed, &game.options);
    let legal =
        (game.moves.iter()).all(|m| !run.won && m.is_legal(&run) && m.perform(&mut run).is_ok());
    legal && run.won == game.won && (run.won || run.state.ante == game.ante)
}
