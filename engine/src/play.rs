use crate::{Decision, Engine, View};
use balatro_exact::{Phase, Run};

/// More decisions than any run needs; a run that reaches it goes around in circles.
const MOST_DECISIONS: u32 = 20_000;

/// How a run ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct End {
    pub won: bool,
    /// The ante of the last blind, 9 after a win.
    pub ante: i32,
    pub round: u32,
    pub decisions: u32,
}

/// Lets the engine play until the run is won or lost. A hand without cards while the deck still has some is lost
/// too: the game waits forever there.
///
/// # Panics
/// When the engine does something that is not possible or never finishes, which are bugs.
pub fn play(run: &mut Run, engine: &mut Engine) -> End {
    play_with(run, engine, |_, _| {})
}

/// The same, and shows `watch` every decision before it is performed.
///
/// # Panics
/// Like [`play`].
pub fn play_with(
    run: &mut Run,
    engine: &mut Engine,
    mut watch: impl FnMut(&Run, &Decision),
) -> End {
    let mut decisions = 0;
    while !run.won && run.phase != Phase::Over {
        let Some(decision) = engine.decide(&View::new(run)) else {
            break;
        };
        watch(run, &decision);
        assert!(
            decision.perform(run).is_ok(),
            "{}: {decision:?} is not possible in {:?}",
            run.seed(),
            run.phase
        );
        decisions += 1;
        assert!(decisions < MOST_DECISIONS, "{} never ends", run.seed());
    }
    End {
        won: run.won,
        ante: if run.won { 9 } else { run.state.ante },
        round: run.state.round,
        decisions,
    }
}
