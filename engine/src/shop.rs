//! Everything outside of playing hands: `shop.lua`.
//!
//! Effects on the score are measured with the real scorer on sampled hands, the others have a value in dollars.

mod appraise;

pub use appraise::{Appraisal, Appraised, Appraiser};

use crate::hands::MOST_CARDS;
use crate::random::Random;
use crate::shapes::{Play, Shaping, Table};
use crate::weights::{Growth, growth};
use crate::{Decision, Engine, View, Weights};
use balatro_exact::{
    Action, BlindKind, Card, ConsumableKind, Edition, Hand, High, Item, Joker, JokerKind, PackKind,
    PackSet, RunState, VoucherKind,
};

const WIN_ANTE: i32 = 8;

/// Sampled cards on which builds are compared. All builds see the same, so differences are not noise.
#[derive(Clone, Debug)]
struct Pools {
    cards: Vec<Card>,
    size: usize,
    /// The plays worth trying with the current jokers, which are the same for most others.
    shaping: Shaping,
    shapes: Vec<Vec<Play>>,
}

/// How strong a build is.
#[derive(Clone, Copy, Debug)]
struct Power {
    /// Average log of the best score.
    log: f64,
    /// Average dollars earned by it.
    dollars: f64,
}

/// The build at the start of a decision.
#[derive(Clone, Debug)]
struct Build {
    pools: Pools,
    now: Power,
    /// Average log of the best score as things are now.
    log: f64,
    /// How many times over an average round would beat the next boss.
    strength: f64,
    /// Dollars that multiplying the score by e is worth.
    per_log: f64,
}

/// Value of an offer, and the joker to sell for it when there is no room.
#[derive(Clone, Copy)]
struct Worth {
    value: f64,
    victim: Option<usize>,
}

impl From<f64> for Worth {
    fn from(value: f64) -> Self {
        Worth {
            value,
            victim: None,
        }
    }
}

/// The joker as it will be a few rounds from now.
fn project(w: &Weights, joker: &mut Joker) {
    let number = match growth(joker.kind) {
        Some(Growth::Mult) => &mut joker.mult,
        Some(Growth::XMult) => &mut joker.x_mult,
        Some(Growth::Chips) => &mut joker.chips,
        None => return,
    };
    *number = (*number + w.project[joker.kind as usize]).max(0.0);
}

fn hand_size(state: &RunState) -> usize {
    state.hand_size.max(1) as usize
}

fn power(w: &Weights, state: &RunState, jokers: Vec<Joker>, pools: &Pools, later: bool) -> Power {
    let mut state = RunState {
        jokers,
        ..state.clone()
    };
    if later {
        state.jokers.iter_mut().for_each(|j| project(w, j));
        // Hieroglyph can lead to ante 0, where hands must not get weaker than nothing.
        let antes = f64::from((state.ante - 1).max(0));
        for level in &mut state.hands {
            level.mult += w.base_mult * antes;
            level.chips += w.base_chips * antes;
        }
    }
    let per_round = state.hands_per_round.max(1);
    let (played, held) = (state.hands_played, hand_size(&state).saturating_sub(5));
    let same_shapes = Shaping::new(&state) == pools.shaping;
    let (mut log, mut dollars) = (0.0, 0);
    for (i, shapes) in pools.shapes.iter().enumerate() {
        let pool = &pools.cards[i * pools.size..][..pools.size];
        // Spread over the hands of a round, for jokers that care which hand it is.
        state.hands_left = per_round - i as i32 % per_round;
        state.discards_left = if i % 3 == 2 { 0 } else { 2 };
        state.hands_played = played + i as u32 + 1;
        // The same luck for every build.
        let mut luck = Random::new(i as u64);
        let mut table = Table::new(&state);
        let best = if same_shapes {
            table.best_of(shapes, pool, held, &mut luck)
        } else {
            table.quick_best(pool, held, &mut luck)
        };
        if let Some(best) = best {
            log += (best.score.score + 1.0).ln();
            dollars += best.score.dollars;
        }
    }
    let count = pools.shapes.len() as f64;
    Power {
        log: log / count,
        dollars: dollars as f64 / count,
    }
}

/// How many times over an average round would beat the next boss, and the dollars that multiplying the score by e is
/// worth. `log`: average log of the best score as things are now.
fn judge(w: &Weights, view: &View, log: f64) -> (f64, f64) {
    let state = view.state();
    let hands = f64::from(state.hands_per_round);
    let strength = log.exp() * hands * w.hand_share / view.boss_chips();
    // Targets about double every ante, so power never stops mattering, but it matters most when the next boss looks
    // dangerous.
    let per_log = if strength < w.fair_from {
        w.weak
    } else if strength < w.strong_from {
        w.fair
    } else {
        w.strong
    };
    let later = 1.0 + w.log_ante * f64::from(state.ante - 1).max(0.0);
    (strength, per_log * later)
}

/// The jokers after buying `card` instead of `instead`.
fn list_with(jokers: &[Joker], card: &Joker, instead: Option<usize>) -> Vec<Joker> {
    let kept = jokers.iter().enumerate();
    let kept = kept.filter(|(i, _)| Some(*i) != instead).map(|(_, j)| j);
    kept.chain([card]).copied().collect()
}

fn rounds_left(state: &RunState) -> f64 {
    f64::from(((WIN_ANTE - state.ante) * 3 + 2).clamp(2, 9))
}

/// Jokers that multiply mult.
fn multiplies(kind: JokerKind) -> bool {
    use JokerKind::*;
    matches!(
        kind,
        JokerStencil
            | LoyaltyCard
            | SteelJoker
            | Blackboard
            | Constellation
            | Cavendish
            | CardSharp
            | Madness
            | Vampire
            | Hologram
            | Baron
            | Obelisk
            | Photograph
            | LuckyCat
            | BaseballCard
            | AncientJoker
            | Ramen
            | Campfire
            | Acrobat
            | Throwback
            | Bloodstone
            | GlassJoker
            | FlowerPot
            | TheIdol
            | SeeingDouble
            | HitTheRoad
            | TheDuo
            | TheTrio
            | TheFamily
            | TheOrder
            | TheTribe
            | DriversLicense
            | Caino
            | Triboulet
            | Yorick
            | Blueprint
            | Brainstorm
    )
}

/// What a joker is worth beyond its score.
fn side_value(w: &Weights, state: &RunState, joker: &Joker) -> f64 {
    let kind = joker.kind as usize;
    let mut value = w.flat[kind] + w.joker_income[kind] * paid_rounds(w, state) * w.income;
    if multiplies(joker.kind) || joker.edition == Edition::Polychrome {
        value += w.x_mult;
    }
    if joker.edition == Edition::Negative {
        value += w.negative;
    }
    if joker.perishable {
        value *= w.perishable;
    }
    if joker.rental {
        value -= 2.5 * rounds_left(state) * w.rental;
    }
    value
}

/// Rounds for which income counts.
fn paid_rounds(w: &Weights, state: &RunState) -> f64 {
    w.income_rounds.min(rounds_left(state) - 3.0).max(0.0)
}

/// Lost interest makes money more expensive than it looks.
fn real_cost(w: &Weights, state: &RunState, cost: i32) -> f64 {
    let cap = state.interest_cap as f64 / 5.0;
    let interest =
        |dollars: i64| cap.min((dollars.max(0) / 5) as f64) * state.interest_amount as f64;
    let after = state.dollars - i64::from(cost);
    f64::from(cost) + (interest(state.dollars) - interest(after)) * w.interest
}

/// Whether it changes cards that have to be chosen.
pub(crate) fn has_targets(kind: ConsumableKind) -> bool {
    kind.targets().1 > 0
}

/// Whether it does something to the whole hand.
pub(crate) fn takes_hand(kind: ConsumableKind) -> bool {
    use ConsumableKind::*;
    matches!(
        kind,
        Familiar | Grim | Incantation | Immolate | Sigil | Ouija
    )
}

impl Engine {
    /// Average logarithm of the best score of a fresh hand with the current build.
    pub fn power(&mut self, view: &View) -> f64 {
        self.assess(view).log
    }

    /// Random hands out of these cards.
    fn pools(&mut self, state: &RunState, mut cards: Vec<Card>) -> Pools {
        let size = (hand_size(state) + 3).min(MOST_CARDS);
        let mut pools = Pools {
            cards: Vec::with_capacity(size * self.samples.build),
            size: size.min(cards.len()),
            shaping: Shaping::new(state),
            shapes: Vec::with_capacity(self.samples.build),
        };
        for _ in 0..self.samples.build {
            let pool = self.random.pick(&mut cards, size);
            pools.cards.extend_from_slice(pool);
            let mut shapes = Vec::with_capacity(24);
            pools.shaping.find_shapes(pool, &mut shapes);
            pools.shapes.push(shapes);
        }
        pools
    }

    fn assess(&mut self, view: &View) -> Build {
        let state = view.state();
        let pools = self.pools(state, view.all_cards().to_vec());
        let w = &self.weights;
        let now = power(w, state, state.jokers.clone(), &pools, true);
        let real = power(w, state, state.jokers.clone(), &pools, false);
        let (strength, per_log) = judge(w, view, real.log);
        Build {
            pools,
            now,
            log: real.log,
            strength,
            per_log,
        }
    }

    fn joker_value(&self, view: &View, build: &Build, card: &Joker) -> Worth {
        let (w, state) = (&self.weights, view.state());
        let jokers = &state.jokers;
        if card.kind == JokerKind::JokerStencil && jokers.len() > 3 {
            return 0.0.into();
        }
        let gain = |instead| {
            let list = list_with(jokers, card, instead);
            let new = power(w, state, list, &build.pools, true);
            (new.log - build.now.log) * build.per_log
                + (new.dollars - build.now.dollars)
                    * w.paid_hands
                    * paid_rounds(w, state)
                    * w.income
        };
        let own = side_value(w, state, card);
        if view.has_joker_room(card) {
            // A free slot is worth filling early on.
            let early = if jokers.len() < 3 { w.early_slot } else { 0.0 };
            return (gain(None) + own + early).into();
        }
        let mut best = Worth::from(f64::NEG_INFINITY);
        for (i, joker) in jokers.iter().enumerate().filter(|(_, j)| !j.eternal) {
            let lost = side_value(w, state, joker) - f64::from(joker.sell_cost);
            let value = gain(Some(i)) + own - lost - w.replace;
            if value > best.value {
                best = Worth {
                    value,
                    victim: Some(i),
                };
            }
        }
        best
    }

    fn planet_value(&self, view: &View, build: &Build, hand: Hand) -> f64 {
        let (w, state) = (&self.weights, view.state());
        let mut state = state.clone();
        let (level, info) = (&mut state.hands[hand as usize], hand.info());
        level.level += 1;
        level.mult += info.level_mult;
        level.chips += info.level_chips;
        let jokers = state.jokers.clone();
        let new = power(w, &state, jokers, &build.pools, true);
        let grows = |j: &Joker| j.kind == JokerKind::Constellation && !j.debuff;
        let extra = if state.jokers.iter().any(grows) {
            w.constellation
        } else {
            0.0
        };
        (new.log - build.now.log) * build.per_log * w.planet + w.planet_flat + extra
    }

    /// `price`: what has to be paid before it is used.
    fn consumable_value(
        &self,
        view: &View,
        build: &Build,
        kind: ConsumableKind,
        price: i32,
    ) -> f64 {
        match kind.info().hand {
            Some(hand) => self.planet_value(view, build, hand),
            None => self.plain_value(view, kind, price),
        }
    }

    /// Value of a consumable that is no planet.
    fn plain_value(&self, view: &View, kind: ConsumableKind, price: i32) -> f64 {
        use ConsumableKind::*;
        let (w, state) = (&self.weights, view.state());
        let jokers = &state.jokers;
        let own = w.consumable[kind as usize];
        let when = |good, value| if good { value } else { 0.0 };
        match kind {
            TheHermit => (state.dollars - i64::from(price)).clamp(0, 20) as f64 * w.money,
            Temperance => {
                let value: i32 = jokers.iter().map(|j| j.sell_cost).sum();
                f64::from(value.min(50)) * w.money
            }
            Judgement | TheSoul => when(view.free_joker_slots() > 0, own),
            Wraith => when(
                view.free_joker_slots() > 0,
                w.wraith - state.dollars as f64 * w.wraith_dollar,
            ),
            TheWheelOfFortune => when(jokers.iter().any(|j| j.edition == Edition::None), own),
            Ectoplasm => when(!jokers.is_empty() && view.ectoplasm_cost() <= 1, own),
            // Both destroy all other jokers.
            Hex | Ankh => when(jokers.len() == 1, w.lone_joker),
            TheFool => {
                let last = state.last_tarot_planet;
                when(last.is_some_and(|last| last != TheFool), w.fool)
            }
            Immolate if state.dollars < 25 => w.immolate_poor,
            Immolate => w.immolate_rich,
            _ => own,
        }
    }

    /// An own consumable that can be used right away.
    fn use_owned(&mut self, view: &View, in_hand: bool) -> Option<Action> {
        let state = view.state();
        let mut build = None;
        for (i, card) in state.consumables.iter().enumerate() {
            let (kind, index) = (card.kind, i as u8);
            let needs_hand = has_targets(kind) || takes_hand(kind);
            if needs_hand && !in_hand || !needs_hand && !view.is_usable(i) {
                continue;
            }
            // Only planets need to know the build.
            let value = if let Some(hand) = kind.info().hand {
                let build = build.get_or_insert_with(|| self.assess(view));
                self.planet_value(view, build, hand)
            } else {
                self.plain_value(view, kind, 0)
            };
            if value <= 0.0 {
                continue;
            }
            if needs_hand {
                let (targets, source) = if takes_hand(kind) {
                    (0, None)
                } else {
                    match self.targets(view, kind) {
                        Some(found) => found,
                        None => continue,
                    }
                };
                let possible = if takes_hand(kind) {
                    view.is_usable(i)
                } else {
                    view.accepts(kind, targets)
                };
                return possible.then_some(Action::Use {
                    index,
                    targets,
                    source,
                });
            }
            // The Hermit doubles money, so it waits until there is some, unless the slot is needed.
            let wait = kind == ConsumableKind::TheHermit
                && (state.dollars as f64) < self.weights.hermit_from
                && view.free_consumable_slots() > 0;
            let makes = matches!(
                kind,
                ConsumableKind::TheEmperor | ConsumableKind::TheHighPriestess
            );
            if !wait && !(makes && view.free_consumable_slots() < 0) {
                return Some(Action::Use {
                    index,
                    targets: 0,
                    source: None,
                });
            }
        }
        None
    }

    fn pack_value(&self, view: &View, build: &Build, kind: PackKind) -> f64 {
        let (w, state, info) = (&self.weights, view.state(), kind.info());
        let mut value = match info.set {
            PackSet::Arcana => w.arcana,
            PackSet::Celestial => w.celestial,
            PackSet::Standard => w.standard,
            PackSet::Buffoon => w.buffoon,
            PackSet::Spectral => w.spectral,
        };
        if info.set == PackSet::Buffoon {
            if view.free_joker_slots() <= 0 {
                value *= w.buffoon_full;
            }
            if state.jokers.len() < 3 {
                value += w.buffoon_early;
            }
        }
        if info.set == PackSet::Celestial && state.vouchers.has(VoucherKind::Telescope) {
            value += w.telescope;
        }
        if info.name.starts_with("Mega") {
            value *= w.mega;
        } else if info.name.starts_with("Jumbo") {
            value *= w.jumbo;
        }
        if build.strength < w.fair_from && info.set != PackSet::Standard {
            value *= w.weak_pack;
        }
        value
    }

    pub(crate) fn decide_shop(&mut self, view: &View) -> Action {
        // A joker was sold to make room for this one.
        if let Some(id) = self.memory.pending.take() {
            let wanted = |item: &Item| matches!(item, Item::Joker(j) if j.id == id);
            let offers = view.shop_items().iter().enumerate();
            for (i, offer) in offers.filter(|(_, o)| wanted(&o.item)) {
                if view.can_pay(offer.cost) && view.has_room(&offer.item) {
                    return Action::Buy(i as u8);
                }
            }
        }
        if let Some(action) = self.use_owned(view, false) {
            return action;
        }
        if let Some(action) = self.choose_judged(view, self.weights.margin) {
            return action;
        }

        let build = self.assess(view);
        let (w, state) = (&self.weights, view.state());
        let (mut best, mut best_net) = (None, 0.0);
        let mut offer = |action, net: f64, wanted: Option<u32>| {
            if net > best_net {
                (best, best_net) = (Some((action, wanted)), net);
            }
        };
        for (i, item) in view.shop_items().iter().enumerate() {
            if !view.can_pay(item.cost) {
                continue;
            }
            let at = i as u8;
            let paid = real_cost(w, state, item.cost);
            match item.item {
                Item::Joker(joker) => {
                    let worth = self.joker_value(view, &build, &joker);
                    let net = worth.value - paid;
                    if let Some(victim) = worth.victim {
                        // Selling comes first, so the money from it counts as well.
                        let sell = Action::SellJoker(victim as u8);
                        offer(sell, net - w.make_room, Some(joker.id));
                    } else if view.has_joker_room(&joker) {
                        offer(Action::Buy(at), net, None);
                    }
                }
                Item::Consumable(card) => {
                    let value = self.consumable_value(view, &build, card.kind, item.cost);
                    let net = value - paid;
                    if !has_targets(card.kind) && !takes_hand(card.kind) {
                        if view.is_item_usable(i) {
                            offer(Action::BuyAndUse(at), net, None);
                        }
                    } else if view.has_consumable_room(&card) {
                        offer(Action::Buy(at), net, None);
                    }
                }
                Item::Card(card) => offer(Action::Buy(at), w.playing_card(&card) - paid, None),
            }
        }
        for (i, voucher) in view.shop_vouchers().iter().enumerate() {
            // Unlike other cards, a voucher needs a balance even if it were free.
            if i64::from(voucher.cost) > state.dollars - state.bankrupt_at {
                continue;
            }
            let mut value = w.voucher[voucher.kind as usize];
            if state.ante >= 7 {
                value *= w.late_voucher;
            }
            if build.strength < w.weak_voucher_below {
                value *= w.weak_voucher;
            }
            let net = value - real_cost(w, state, voucher.cost);
            offer(Action::Redeem(i as u8), net, None);
        }
        for (i, pack) in view.shop_packs().iter().enumerate() {
            if view.can_pay(pack.cost) {
                let value = self.pack_value(view, &build, pack.kind);
                let net = value - real_cost(w, state, pack.cost);
                offer(Action::Open(i as u8), net, None);
            }
        }
        if let Some((action, wanted)) = best {
            self.memory.pending = wanted;
            return action;
        }

        // Rerolling pays when money is above the interest cap, or when the build is too weak.
        let cost = state.reroll_cost;
        let spare = state.dollars - i64::from(cost);
        let keep = if build.strength < w.fair_from {
            w.keep_weak
        } else if build.strength < w.keep_strong_from {
            w.keep_fair
        } else {
            w.keep_strong
        };
        if view.can_pay(cost) && (cost == 0 || spare as f64 >= keep) {
            Action::Reroll
        } else {
            Action::LeaveShop
        }
    }

    pub(crate) fn decide_pack(&mut self, view: &View) -> Action {
        if let Some(id) = self.memory.pending.take() {
            for (i, offer) in view.pack().iter().enumerate() {
                if matches!(offer.item, Item::Joker(j) if j.id == id && view.has_joker_room(&j)) {
                    return Action::Take(i as u8);
                }
            }
        }
        if let Some(action) = self.choose_judged(view, 0.0) {
            return action;
        }
        let build = self.assess(view);
        let w = &self.weights;
        let (mut best, mut best_value) = (None, 0.0);
        let mut offer = |action, value: f64, wanted: Option<u32>| {
            if value > best_value {
                (best, best_value) = (Some((action, wanted)), value);
            }
        };
        for (i, card) in view.pack().iter().enumerate() {
            let index = i as u8;
            match card.item {
                Item::Joker(joker) => {
                    let worth = self.joker_value(view, &build, &joker);
                    if let Some(victim) = worth.victim {
                        let sell = Action::SellJoker(victim as u8);
                        offer(sell, worth.value - w.make_room, Some(joker.id));
                    } else if view.has_joker_room(&joker) {
                        offer(Action::Take(index), worth.value, None);
                    }
                }
                Item::Card(card) => offer(Action::Take(index), w.playing_card(&card), None),
                Item::Consumable(card) => {
                    let mut choice = Some((0, None));
                    if has_targets(card.kind) {
                        let found = self.targets(view, card.kind);
                        choice = found.filter(|(cards, _)| view.accepts(card.kind, *cards));
                    } else if !view.is_pack_card_usable(i) {
                        choice = None;
                    }
                    if let Some((targets, source)) = choice {
                        let value = self.consumable_value(view, &build, card.kind, 0);
                        let action = Action::UsePack {
                            index,
                            targets,
                            source,
                        };
                        offer(action, value, None);
                    }
                }
            }
        }
        match best {
            Some((action, wanted)) => {
                self.memory.pending = wanted;
                action
            }
            None => Action::SkipPack,
        }
    }

    /// The joker without which this round is easiest, once the blind is disabled.
    fn least_joker(&mut self, view: &View) -> Option<usize> {
        let mut state = view.state().clone();
        state.blind.disabled = true;
        let cards = state
            .hand
            .iter_mut()
            .chain(&mut state.deck)
            .chain(&mut state.discard);
        cards.for_each(|card| card.debuff = card.perma_debuff);
        let jokers = std::mem::take(&mut state.jokers);
        let all: Vec<Card> = state.playing_cards().copied().collect();
        let pools = self.pools(&state, all);
        let sold = (0..jokers.len()).filter(|&i| !jokers[i].eternal);
        let left = |i: usize| {
            let mut kept = jokers.clone();
            kept.remove(i);
            power(&self.weights, &state, kept, &pools, false).log
        };
        sold.map(|i| (left(i), i))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, i)| i)
    }

    /// Before the first hand: the best joker order, then consumables for the cards in hand.
    pub(crate) fn prepare_hand(&mut self, view: &View) -> Option<Decision> {
        if let Some(sell) = self.sell_in_hand(view) {
            return Some(Decision::Act(sell));
        }
        let order = self.arrange(view);
        order.or_else(|| self.use_in_hand(view).map(Decision::Act))
    }

    /// A joker to sell to get rid of the Verdant Leaf.
    pub fn sell_in_hand(&mut self, view: &View) -> Option<Action> {
        let state = view.state();
        let leaf = state.blind.is_active(BlindKind::VerdantLeaf);
        let victim = (self.weights.sell_for_leaf > 0.0 && leaf).then(|| self.least_joker(view));
        victim.flatten().map(|i| Action::SellJoker(i as u8))
    }

    /// A better order of the jokers, once per round and set of jokers.
    pub fn arrange(&mut self, view: &View) -> Option<Decision> {
        let state = view.state();
        let ids: Vec<u32> = state.jokers.iter().map(|j| j.id).collect();
        let ordered = Some((state.round, ids));
        if state.jokers.len() > 1
            && self.memory.ordered != ordered
            && !state.blind.is_active(BlindKind::AmberAcorn)
        {
            let order = self.best_order(view);
            let ids = order.iter().map(|&i| state.jokers[i].id).collect();
            self.memory.ordered = Some((state.round, ids));
            if !order.iter().copied().eq(0..order.len()) {
                return Some(Decision::Arrange(order));
            }
        }
        None
    }

    /// An own consumable for the cards in hand, asked once per hand and set of consumables.
    pub fn use_in_hand(&mut self, view: &View) -> Option<Action> {
        let state = view.state();
        if !state.consumables.is_empty() {
            let kinds = state.consumables.iter().map(|c| c.kind).collect();
            let (played, used) = (state.round_hands_played, state.round_discards_used);
            let now = Some((state.round, played, used, kinds));
            if self.memory.considered != now {
                self.memory.considered = now;
                return self.use_owned(view, true);
            }
        }
        None
    }

    /// Tries joker orders on sampled hands: all of them for up to 5 jokers, otherwise improving swaps.
    fn best_order(&mut self, view: &View) -> Vec<usize> {
        let mut state = view.state().clone();
        let jokers = std::mem::take(&mut state.jokers);
        let mut best: Vec<usize> = (0..jokers.len()).collect();
        // Pinned jokers always sort to the left by themselves.
        if jokers.iter().any(|j| j.pinned) {
            return best;
        }
        let mut cards = view.all_cards().to_vec();
        let mut plays: Vec<(Vec<Card>, Vec<Card>)> = Vec::with_capacity(self.samples.order);
        let mut table = Table::new(view.state());
        for _ in 0..self.samples.order {
            let size = (hand_size(&state) + 2).min(MOST_CARDS);
            let pool = self.random.pick(&mut cards, size);
            if let Some(found) = table.quick_best(pool, usize::MAX, &mut High) {
                let chosen = found.play.positions().iter();
                let bits = found.play.bits();
                let held = pool.iter().zip(0..).filter(|(_, i)| bits >> i & 1 == 0);
                plays.push((
                    chosen.map(|&i| pool[usize::from(i)]).collect(),
                    held.map(|(card, _)| *card).collect(),
                ));
            }
        }
        let mut value = |order: &[usize]| {
            state.jokers.clear();
            state.jokers.extend(order.iter().map(|&i| jokers[i]));
            let mut table = Table::new(&state);
            let score = |(play, held): &(Vec<Card>, Vec<Card>)| {
                (table.evaluate(play, held, &mut High).score + 1.0).ln()
            };
            plays.iter().map(score).sum::<f64>()
        };
        let mut best_value = value(&best);
        let mut improves = |order: &[usize], best: &mut Vec<usize>| {
            let new = value(order);
            let better = new > best_value + 1e-9;
            if better {
                best_value = new;
                best.copy_from_slice(order);
            }
            better
        };
        if jokers.len() <= 5 {
            let mut work = best.clone();
            permute(&mut work, 0, &mut |order| {
                improves(order, &mut best);
            });
        } else {
            for _ in 0..6 {
                let mut improved = false;
                for i in 0..best.len() - 1 {
                    for j in i + 1..best.len() {
                        let mut work = best.clone();
                        work.swap(i, j);
                        improved |= improves(&work, &mut best);
                    }
                }
                if !improved {
                    break;
                }
            }
        }
        best
    }
}

/// All orders of the items from `k` on, leaving them as they were.
fn permute(work: &mut [usize], k: usize, visit: &mut impl FnMut(&[usize])) {
    if k + 1 >= work.len() {
        visit(work);
        return;
    }
    for i in k..work.len() {
        work.swap(k, i);
        permute(work, k + 1, visit);
        work.swap(k, i);
    }
}
