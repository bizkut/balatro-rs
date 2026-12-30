//! The engine's measurements of everything that can be bought, used or sold, for players that decide on their own.

use super::{Build, Pools, Power, has_targets, power, real_cost, side_value};
use crate::hands::MOST_CARDS;
use crate::shapes::{Shaping, Table};
use crate::{Engine, Samples, View, Weights};
use balatro_exact::{Cards, ConsumableKind, Hand, Item, Joker, JokerKind, RunState};
use std::borrow::Cow;

/// What one thing is worth. Everything is 0 where it does not apply.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Appraised {
    /// How much the average log of the best score grows with it: a joker in a slot of its own, a planet's level.
    /// For an own joker: how much it would fall without it.
    pub log: f64,
    /// The same for dollars per hand.
    pub dollars: f64,
    /// How much the log grows when a joker replaces `victim`.
    pub swap_log: f64,
    /// The joker to sell for this one when there is no room.
    pub victim: Option<usize>,
    /// The engine's value of effects beyond the score, in dollars.
    pub side: f64,
    /// The engine's value of buying or using it, in dollars.
    pub value: f64,
    /// `value` minus the price and lost interest.
    pub net: f64,
    /// Cards in hand on which the engine would use it, and the one that Death copies.
    pub targets: Option<(Cards, Option<u8>)>,
}

/// The measurements of one decision, in the order of the lists of the view.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Appraisal {
    /// Average log of the best score of a hand.
    pub log: f64,
    /// Its standard deviation.
    pub spread: f64,
    /// Average log a few rounds from now, when growing jokers have grown.
    pub later_log: f64,
    /// Dollars earned per hand.
    pub dollars: f64,
    /// How many times over an average round would beat the next boss.
    pub strength: f64,
    /// How often each poker hand is the best one, indexed by `Hand as usize`.
    pub hands: [f64; 12],
    pub jokers: Vec<Appraised>,
    pub consumables: Vec<Appraised>,
    pub items: Vec<Appraised>,
    pub vouchers: Vec<Appraised>,
    pub packs: Vec<Appraised>,
    pub pack: Vec<Appraised>,
}

/// What was measured already for the same cards, hand levels and limits.
#[derive(Clone, Debug)]
struct Cache {
    /// The state without what does not matter for the score.
    state: RunState,
    /// Lists of jokers, the dollars if one of them counts those, and their power.
    powers: Vec<(Vec<Joker>, i64, Power)>,
    /// Jokers for which `planets`, `real`, `spread` and `hands` hold.
    jokers: Vec<Joker>,
    dollars: i64,
    planets: [Option<f64>; 12],
    real: f64,
    spread: f64,
    hands: [f64; 12],
}

/// Appraises one run after another. It never looks at more than the view.
#[derive(Clone, Debug)]
pub struct Appraiser {
    engine: Engine,
    build: Option<Build>,
    cache: Option<Cache>,
    /// The last measurements of the jokers, with the round and ids for which they hold.
    last: (u32, Vec<u32>, Appraisal),
}

/// Dollars, if one of the jokers turns them into score.
fn counted_dollars(jokers: &[Joker], dollars: i64) -> i64 {
    let counts = |j: &Joker| matches!(j.kind, JokerKind::Bull | JokerKind::Bootstraps);
    if jokers.iter().any(counts) {
        dollars
    } else {
        0
    }
}

/// The state without jokers and without what changes all the time but not the score.
fn background(state: &RunState) -> RunState {
    RunState {
        jokers: Vec::new(),
        dollars: 0,
        next_id: 0,
        reroll_cost: 0,
        free_rerolls: 0,
        last_tarot_planet: None,
        ..state.clone()
    }
}

/// `power` lowers all hands before ante 1, to which Hieroglyph can lead, until they score less than nothing.
fn grounded(state: &RunState) -> Cow<'_, RunState> {
    if state.ante >= 1 {
        return Cow::Borrowed(state);
    }
    Cow::Owned(RunState {
        ante: 1,
        ..state.clone()
    })
}

impl Appraiser {
    /// `seed` is for the sampled hands and must not depend on hidden things of the run.
    pub fn new(weights: &Weights, samples: Samples, seed: u64) -> Self {
        Appraiser {
            engine: Engine::new(weights, samples, seed),
            build: None,
            cache: None,
            last: (0, Vec::new(), Appraisal::default()),
        }
    }

    /// The same as [`Appraiser::appraise`] during a hand. While the jokers stay the same, their values are not measured
    /// again after every play; those of consumables and the cards for them always are.
    pub fn appraise_hand(&mut self, view: &View) -> Appraisal {
        let state = view.state();
        let ids = || state.jokers.iter().map(|joker| joker.id);
        if self.last.0 != state.round || !ids().eq(self.last.1.iter().copied()) {
            let new = self.appraise(view);
            self.last = (state.round, ids().collect(), new);
        }
        let mut known = Appraisal {
            consumables: Vec::with_capacity(state.consumables.len()),
            ..self.last.2.clone()
        };
        for (i, card) in state.consumables.iter().enumerate() {
            let own = self.consumable(view, card.kind, 0, view.is_usable(i));
            known.consumables.push(own);
        }
        known
    }

    /// Draws the hands on which this round's builds are compared, unless the cards are still the same.
    fn prepare(&mut self, view: &View) {
        let state = view.state();
        let now = background(state);
        let old = self.cache.as_ref().map(|cache| &cache.state);
        if old == Some(&now) {
            return;
        }
        let same_cards = old.is_some_and(|old| {
            old.round == now.round
                && old.hand_size == now.hand_size
                && (&old.deck, &old.hand, &old.discard) == (&now.deck, &now.hand, &now.discard)
        });
        self.cache = Some(Cache {
            state: now,
            powers: Vec::new(),
            jokers: Vec::new(),
            dollars: -1,
            planets: [None; 12],
            real: 0.0,
            spread: 0.0,
            hands: [0.0; 12],
        });
        if same_cards && self.build.is_some() {
            return;
        }
        let size = (super::hand_size(state) + 3).min(MOST_CARDS);
        let mut cards = view.all_cards().to_vec();
        let mut pools = Pools {
            cards: Vec::with_capacity(size * self.engine.samples.build),
            size: size.min(cards.len()),
            shaping: Shaping::new(state),
            shapes: Vec::with_capacity(self.engine.samples.build),
        };
        for _ in 0..self.engine.samples.build {
            let pool = self.engine.random.pick(&mut cards, size);
            pools.cards.extend_from_slice(pool);
            let mut shapes = Vec::with_capacity(24);
            pools.shaping.find_shapes(pool, &mut shapes);
            pools.shapes.push(shapes);
        }
        self.build = Some(Build {
            pools,
            now: Power {
                log: 0.0,
                dollars: 0.0,
            },
            strength: 0.0,
            per_log: 0.0,
        });
    }

    fn power(&mut self, view: &View, jokers: Vec<Joker>) -> Power {
        let (Some(cache), Some(build)) = (&mut self.cache, &self.build) else {
            unreachable!("prepared before")
        };
        let dollars = counted_dollars(&jokers, view.state().dollars);
        let known = cache.powers.iter();
        if let Some((.., power)) = known.rev().find(|(j, d, _)| *d == dollars && *j == jokers) {
            return *power;
        }
        let list = jokers.clone();
        let power = power(
            &self.engine.weights,
            &grounded(view.state()),
            jokers,
            &build.pools,
            true,
        );
        cache.powers.push((list, dollars, power));
        power
    }

    /// Measures the hands as they are now, which `power` does with all jokers grown.
    fn measure_now(&mut self, view: &View) {
        let (Some(cache), Some(build)) = (&mut self.cache, &mut self.build) else {
            unreachable!("prepared before")
        };
        let state = view.state();
        let dollars = counted_dollars(&state.jokers, state.dollars);
        if cache.jokers == state.jokers && cache.dollars == dollars {
            return;
        }
        let shaping = Shaping::new(state);
        if build.pools.shaping != shaping {
            build.pools.shaping = shaping;
            let Pools {
                cards,
                size,
                shapes,
                ..
            } = &mut build.pools;
            for (i, shapes) in shapes.iter_mut().enumerate() {
                shaping.find_shapes(&cards[i * *size..][..*size], shapes);
            }
        }
        cache.jokers.clone_from(&state.jokers);
        cache.dollars = dollars;
        cache.planets = [None; 12];
        cache.hands = [0.0; 12];
        let mut state = state.clone();
        let per_round = state.hands_per_round.max(1);
        let (played, held) = (
            state.hands_played,
            super::hand_size(&state).saturating_sub(5),
        );
        let pools = &build.pools;
        let share = 1.0 / pools.shapes.len() as f64;
        let (mut sum, mut squares) = (0.0, 0.0);
        for (i, shapes) in pools.shapes.iter().enumerate() {
            let pool = &pools.cards[i * pools.size..][..pools.size];
            state.hands_left = per_round - i as i32 % per_round;
            state.discards_left = if i % 3 == 2 { 0 } else { 2 };
            state.hands_played = played + i as u32 + 1;
            let mut luck = super::Random::new(i as u64);
            if let Some(best) = Table::new(&state).best_of(shapes, pool, held, &mut luck) {
                let log = (best.score.score + 1.0).ln();
                sum += log;
                squares += log * log;
                cache.hands[best.score.hand as usize] += share;
            }
        }
        cache.real = sum * share;
        cache.spread = (squares * share - cache.real * cache.real).max(0.0).sqrt();
    }

    fn planet(&mut self, view: &View, hand: Hand) -> f64 {
        let (Some(cache), Some(build)) = (&mut self.cache, &self.build) else {
            unreachable!("prepared before")
        };
        *cache.planets[hand as usize].get_or_insert_with(|| {
            let mut state = grounded(view.state()).into_owned();
            let (level, info) = (&mut state.hands[hand as usize], hand.info());
            level.level += 1;
            level.mult += info.level_mult;
            level.chips += info.level_chips;
            let jokers = state.jokers.clone();
            power(&self.engine.weights, &state, jokers, &build.pools, true).log - build.now.log
        })
    }

    /// Everything a player could want to know at a decision outside of a hand.
    pub fn appraise(&mut self, view: &View) -> Appraisal {
        self.prepare(view);
        self.measure_now(view);
        let state = view.state();
        let now = self.power(view, state.jokers.clone());
        let (Some(cache), Some(build)) = (&self.cache, &mut self.build) else {
            unreachable!("prepared before")
        };
        let mut result = Appraisal {
            log: cache.real,
            spread: cache.spread,
            later_log: now.log,
            dollars: now.dollars,
            hands: cache.hands,
            ..Appraisal::default()
        };
        let w = &self.engine.weights;
        let hands = f64::from(state.hands_per_round);
        build.now = now;
        build.strength = cache.real.exp() * hands * w.hand_share / view.boss_chips();
        build.per_log = if build.strength < w.fair_from {
            w.weak
        } else if build.strength < w.strong_from {
            w.fair
        } else {
            w.strong
        };
        let per_log = build.per_log;
        result.strength = build.strength;

        for (i, joker) in state.jokers.iter().enumerate() {
            let mut others = state.jokers.clone();
            others.remove(i);
            let without = self.power(view, others);
            result.jokers.push(Appraised {
                log: now.log - without.log,
                dollars: now.dollars - without.dollars,
                side: side_value(&self.engine.weights, state, joker),
                ..Appraised::default()
            });
        }
        let per_dollar = {
            let w = &self.engine.weights;
            w.paid_hands * super::paid_rounds(w, state) * w.income
        };
        // The joker that is missed least, for offers without room.
        let mut victim: Option<(usize, f64)> = None;
        for (i, (joker, own)) in state.jokers.iter().zip(&mut result.jokers).enumerate() {
            own.value = own.log * per_log + own.dollars * per_dollar + own.side;
            own.net = own.value - f64::from(joker.sell_cost);
            if !joker.eternal && victim.is_none_or(|(_, least)| own.net < least) {
                victim = Some((i, own.net));
            }
        }
        let victim = victim.map(|(i, _)| i);
        for (i, card) in state.consumables.iter().enumerate() {
            let usable = view.is_usable(i);
            let own = self.consumable(view, card.kind, 0, usable);
            result.consumables.push(own);
        }
        for (i, offer) in view.shop_items().iter().enumerate() {
            let usable = view.is_item_usable(i);
            let item = self.item(view, &offer.item, offer.cost, victim, &result, usable);
            result.items.push(item);
        }
        for (i, offer) in view.pack().iter().enumerate() {
            let usable = view.is_pack_card_usable(i);
            let item = self.item(view, &offer.item, 0, victim, &result, usable);
            result.pack.push(item);
        }
        let (Some(build), w) = (&self.build, &self.engine.weights) else {
            unreachable!("prepared before")
        };
        let bought = |value: f64, cost| Appraised {
            value,
            net: value - real_cost(w, state, cost),
            ..Appraised::default()
        };
        for voucher in view.shop_vouchers() {
            let mut value = w.voucher[voucher.kind as usize];
            if state.ante >= 7 {
                value *= w.late_voucher;
            }
            if build.strength < w.weak_voucher_below {
                value *= w.weak_voucher;
            }
            result.vouchers.push(bought(value, voucher.cost));
        }
        for pack in view.shop_packs() {
            let value = self.engine.pack_value(view, build, pack.kind);
            result.packs.push(bought(value, pack.cost));
        }
        result
    }

    /// `usable`: without targets.
    fn consumable(
        &mut self,
        view: &View,
        kind: ConsumableKind,
        price: i32,
        usable: bool,
    ) -> Appraised {
        let mut own = Appraised::default();
        if let Some(hand) = kind.info().hand {
            own.log = self.planet(view, hand);
            let w = &self.engine.weights;
            let per_log = self.build.as_ref().map_or(0.0, |build| build.per_log);
            let grows = |j: &Joker| j.kind == JokerKind::Constellation && !j.debuff;
            let grown = view.state().jokers.iter().any(grows);
            own.side = w.planet_flat + if grown { w.constellation } else { 0.0 };
            own.value = own.log * per_log * w.planet + own.side;
        } else {
            own.value = self.engine.plain_value(view, kind, price);
        }
        if has_targets(kind) {
            let found = self.engine.targets(view, kind);
            own.targets = found.filter(|(cards, _)| view.accepts(kind, *cards));
        } else {
            own.targets = usable.then_some((0, None));
        }
        own.net = own.value - real_cost(&self.engine.weights, view.state(), price);
        own
    }

    fn item(
        &mut self,
        view: &View,
        item: &Item,
        price: i32,
        victim: Option<usize>,
        known: &Appraisal,
        usable: bool,
    ) -> Appraised {
        let state = view.state();
        match item {
            Item::Consumable(card) => self.consumable(view, card.kind, price, usable),
            Item::Card(card) => {
                let w = &self.engine.weights;
                let value = w.playing_card(card);
                Appraised {
                    value,
                    net: value - real_cost(w, state, price),
                    ..Appraised::default()
                }
            }
            Item::Joker(joker) => {
                let with = self.power(view, super::list_with(&state.jokers, joker, None));
                let w = &self.engine.weights;
                let side = side_value(w, state, joker);
                let per_dollar = w.paid_hands * super::paid_rounds(w, state) * w.income;
                let (early, replace) = (w.early_slot, w.replace + w.make_room);
                let per_log = self.build.as_ref().map_or(0.0, |build| build.per_log);
                let mut own = Appraised {
                    log: with.log - known.later_log,
                    dollars: with.dollars - known.dollars,
                    side,
                    ..Appraised::default()
                };
                own.value = own.log * per_log + own.dollars * per_dollar + side;
                if view.has_joker_room(joker) {
                    if state.jokers.len() < 3 {
                        own.value += early;
                    }
                } else if let Some(i) = victim {
                    let list = super::list_with(&state.jokers, joker, Some(i));
                    let swapped = self.power(view, list);
                    own.swap_log = swapped.log - known.later_log;
                    own.victim = Some(i);
                    let lost = known.jokers[i].side - f64::from(state.jokers[i].sell_cost);
                    own.value = own.swap_log * per_log
                        + (swapped.dollars - known.dollars) * per_dollar
                        + side
                        - lost
                        - replace;
                } else {
                    own.value = 0.0;
                }
                own.net = own.value - real_cost(&self.engine.weights, state, price);
                own
            }
        }
    }
}
