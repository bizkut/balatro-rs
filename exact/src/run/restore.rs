//! Runs that begin in the middle.

use super::{BlindState, Blinds, Locks, Offer, Options, Pack, Phase, Run, Shop, Tag};
use crate::data::{Hand, PackKind, VoucherKind};
use crate::rng::Rng;
use crate::state::RunState;

/// What a player can see of a run that goes on somewhere else, for [`Run::restore`]. Cards whose place is hidden can
/// lie anywhere in the deck.
#[derive(Clone, PartialEq, Debug)]
pub struct Known {
    pub state: RunState,
    pub phase: Phase,
    pub blinds: Blinds,
    /// The hands for the Orbital Tags of this ante, indexed by `Slot as usize`.
    pub orbital: Option<[Hand; 3]>,
    pub tags: Vec<Tag>,
    pub shop: Shop,
    /// The open pack and how many cards can still be chosen.
    pub pack: Option<(PackKind, Vec<Offer>, u8)>,
    pub ectoplasm_cost: i32,
    pub locks: Locks,
}

impl Run {
    /// A run in this state. What is possible now and the rest of the current blind follow the rules exactly. What comes
    /// later is random, and things that `Known` does not tell are as in a new run: bosses that were met, planets that
    /// were used, jokers that must not be offered twice.
    pub fn restore(known: Known, seed: &str) -> Run {
        let options = Options {
            deck: known.state.back,
            stake: known.state.stake,
            locks: known.locks,
            ..Options::default()
        };
        let mut run = Run::new(seed, &options);
        for voucher in VoucherKind::ALL {
            // The deck may have brought some of them.
            if known.state.vouchers.has(voucher) && !run.state.vouchers.has(voucher) {
                run.apply_voucher(voucher);
            }
        }
        run.rng = Rng::new(seed);
        run.orbital = known
            .orbital
            .map(|hands| (known.state.ante, hands))
            .into_iter()
            .collect();
        run.state = known.state;
        run.phase = known.phase;
        run.blinds = known.blinds;
        run.tags = known.tags;
        run.shop = known.shop;
        run.voucher = None;
        run.ecto_minus = known.ectoplasm_cost;
        let choosing = run.blinds.states.contains(&BlindState::Select);
        let from = if choosing { Phase::Blind } else { Phase::Shop };
        run.pack = known.pack.map(|(kind, cards, choices)| Pack {
            kind,
            cards,
            choices,
            from,
        });
        run
    }
}
