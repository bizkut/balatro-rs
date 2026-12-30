//! The chance to win a run, judged between two rounds.
//!
//! A [`Case`] is the run as it would be after a decision. Its features are scores of sampled hands, measured with the
//! exact scorer against what the next blinds need, and what the player owns. A [`Model`] turns them into a chance; its
//! numbers were fitted to the results of many runs by `bin/learn.rs`.

use crate::View;
use crate::random::Random;
use crate::shapes::{Play, Shaping, Table};
use crate::weights::{Growth, Weights, growth};
use balatro_exact::{
    Blind, BlindKind, Card, ConsumableKind, Debuff, Edition, Enhancement, Hand, High, Joker,
    JokerKind, PackKind, PackSet, Rules, RunState, Seal, Slot, Tag, TagKind, VoucherKind,
};
use std::sync::{Arc, LazyLock};

/// Hands on which every case is judged. They are drawn in the same way in every run, so that luck does not make
/// states look different.
const HANDS: usize = 24;
/// Cards seen in a round beyond the hand size.
const EXTRA: usize = 3;
/// Room for jokers and vouchers that increase the hand size.
const SPARE: usize = 5;

/// What happens right after a decision before the player decides again.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Pending {
    Nothing,
    Pack(PackKind),
    Reroll,
    /// A consumable whose effect is random or changes cards.
    Use(ConsumableKind),
}

/// Average and spread of the logarithm of the best score.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Strength {
    log: f64,
    spread: f64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Strengths {
    now: Strength,
    /// With the hand levels of the last ante and jokers that have grown.
    late: Strength,
    /// Against the boss of this ante.
    boss: Strength,
}

/// A run after a decision.
#[derive(Clone, Debug)]
pub(crate) struct Case {
    pub state: RunState,
    pub next: Slot,
    pub tags: Vec<Tag>,
    pub pending: Pending,
    strengths: Option<Strengths>,
}

/// What stays the same for all cases of a decision.
pub(crate) struct Sight {
    cards: Vec<Card>,
    boss_cards: Vec<Card>,
    /// Cards per hand in `cards`.
    stride: usize,
    /// Hand size for which `shapes` was made.
    size: usize,
    shaping: Shaping,
    shapes: Vec<Vec<Play>>,
    blinds: [BlindKind; 3],
    /// Chips for a blind with multiplier 1 in the current ante, and in the one before.
    chips: [f64; 2],
    ante: i32,
}

/// Features by number, with their values.
pub type Features = Vec<(u16, f32)>;

/// A judged state: features and how far the run is, for fitting a [`Model`].
#[derive(Clone, PartialEq, Debug)]
pub struct Sample {
    pub stage: f32,
    pub features: Features,
}

/// Parts of the run between which a model interpolates, in blinds from the start.
const KNOTS: [f32; 6] = [0.0, 3.0, 7.0, 12.0, 17.0, 23.0];

// Positions of the features ----------------------------------------------------------------------------------------

const BIAS: u16 = 0;
const SLOT: u16 = 1;
const NOW: u16 = SLOT + 3;
const TENTS: u16 = 13;
const BOSS_MARGIN: u16 = NOW + TENTS;
const LATE: u16 = BOSS_MARGIN + TENTS;
const SPREAD: u16 = LATE + TENTS;
const DOLLARS: u16 = SPREAD + 1;
const DOLLAR_KNOTS: [f64; 11] = [
    0.0, 4.0, 8.0, 12.0, 17.0, 22.0, 27.0, 35.0, 50.0, 75.0, 110.0,
];
pub(crate) const JOKERS: u16 = DOLLARS + DOLLAR_KNOTS.len() as u16;
const GROWN: u16 = JOKERS + 150;
const EDITIONS: u16 = GROWN + 150;
const COUNT: u16 = EDITIONS + 4;
const FREE: u16 = COUNT + 8;
pub(crate) const HELD: u16 = FREE + 6;
pub(crate) const VOUCHERS: u16 = HELD + 52;
const DECK: u16 = VOUCHERS + 32;
const RANKS: u16 = DECK + 18;
const LIMITS: u16 = RANKS + 13;
const LEVELS: u16 = LIMITS + 6;
const BOSS: u16 = LEVELS + 12;
pub(crate) const TAGS: u16 = BOSS + 30;
pub(crate) const PACKS: u16 = TAGS + 24;
const REROLL: u16 = PACKS + 18;
pub(crate) const USES: u16 = REROLL + 2;
/// Number of features.
pub const FEATURES: usize = (USES + 52) as usize;

fn tents(features: &mut Features, first: u16, value: f64, least: f64, step: f64) {
    let at = ((value - least) / step).clamp(0.0, f64::from(TENTS - 1));
    let low = at.floor().min(f64::from(TENTS - 2));
    let part = (at - low) as f32;
    features.push((first + low as u16, 1.0 - part));
    features.push((first + low as u16 + 1, part));
}

fn dollar_tents(features: &mut Features, dollars: f64) {
    let last = DOLLAR_KNOTS.len() - 1;
    let dollars = dollars.clamp(0.0, DOLLAR_KNOTS[last]);
    let high = DOLLAR_KNOTS
        .iter()
        .position(|&k| dollars <= k)
        .unwrap_or(last)
        .max(1);
    let part = (dollars - DOLLAR_KNOTS[high - 1]) / (DOLLAR_KNOTS[high] - DOLLAR_KNOTS[high - 1]);
    features.push((DOLLARS + high as u16 - 1, 1.0 - part as f32));
    features.push((DOLLARS + high as u16, part as f32));
}

/// Bosses that change how much a hand scores.
fn weakens(kind: BlindKind) -> bool {
    use BlindKind::*;
    kind.info().debuff != Debuff::None || matches!(kind, TheFlint | TheArm | TheWater | TheManacle)
}

fn size_of(state: &RunState) -> usize {
    state.hand_size.max(1) as usize
}

/// Drops plays that will hardly be the best one after another purchase: keeps the best ones and the best of every
/// hand type.
fn keep_promising(table: &mut Table, plays: &mut Vec<Play>, pool: &[Card], held: usize) {
    const BEST: usize = 4;
    let mut scored: Vec<(f64, Hand, Play)> = plays
        .iter()
        .map(|&play| {
            let score = table.score(play, pool, held, &mut High);
            (score.score, score.hand, play)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut seen = 0u16;
    plays.clear();
    for (i, (_, hand, play)) in scored.into_iter().enumerate() {
        let bit = 1 << hand as u16;
        if i < BEST || seen & bit == 0 {
            plays.push(play);
        }
        seen |= bit;
    }
}

impl Sight {
    pub fn new(view: &View) -> Sight {
        let state = view.state();
        let mut cards = view.all_cards().to_vec();
        let size = size_of(state);
        let stride = (size + EXTRA + SPARE).min(cards.len()).min(60);
        let mut random = Random::new(0x5EED);
        let shaping = Shaping::new(state);
        let mut table = Table::new(state);
        let mut pools = Vec::with_capacity(stride * HANDS);
        let mut shapes = Vec::with_capacity(HANDS);
        for _ in 0..HANDS {
            let pool = random.pick(&mut cards, stride);
            pools.extend_from_slice(pool);
            let mut found = Vec::with_capacity(24);
            let pool = &pool[..(size + EXTRA).min(stride)];
            shaping.find_shapes(pool, &mut found);
            keep_promising(&mut table, &mut found, pool, size.saturating_sub(5));
            shapes.push(found);
        }
        let blinds = view.blinds().kinds;
        let boss = Blind {
            kind: Some(blinds[2]),
            ..Blind::NONE
        };
        let rules = Rules::new(state);
        let mut boss_cards = Vec::new();
        if weakens(blinds[2]) {
            boss_cards = pools.clone();
            for card in &mut boss_cards {
                card.debuff = boss.debuffs(card, rules);
            }
        }
        const AMOUNTS: [f64; 9] = [
            100.0, 300.0, 800.0, 2000.0, 5000.0, 11000.0, 20000.0, 35000.0, 50000.0,
        ];
        let amount = |ante: i32| AMOUNTS[ante.clamp(0, 8) as usize];
        let chips = view.blind_chips();
        Sight {
            cards: pools,
            boss_cards,
            stride,
            size,
            shaping,
            shapes,
            blinds,
            chips: [chips, chips * amount(state.ante - 1) / amount(state.ante)],
            ante: state.ante,
        }
    }

    fn strength(&self, state: &RunState, against_boss: bool) -> Strength {
        let boss = self.blinds[2];
        let mut size = size_of(state) + EXTRA;
        if against_boss && boss == BlindKind::TheWater {
            size -= EXTRA;
        }
        if against_boss && boss == BlindKind::TheManacle {
            size -= 1;
        }
        let size = size.min(self.stride);
        let cards = if against_boss && !self.boss_cards.is_empty() {
            &self.boss_cards
        } else {
            &self.cards
        };
        let held = size_of(state).saturating_sub(5);
        let same =
            size == (self.size + EXTRA).min(self.stride) && Shaping::new(state) == self.shaping;
        let mut state = state.clone();
        if against_boss {
            state.blind = Blind {
                kind: Some(boss),
                chips: self.chips[0] * boss.info().mult,
                ..Blind::NONE
            };
        }
        let per_round = state.hands_per_round.max(1);
        let played = state.hands_played;
        let (mut sum, mut squares) = (0.0, 0.0);
        for (i, shapes) in self.shapes.iter().enumerate() {
            let pool = &cards[i * self.stride..][..size];
            // Spread over the hands of a round, for jokers that care which hand it is.
            state.hands_left = per_round - i as i32 % per_round;
            state.discards_left = if i % 3 == 2 { 0 } else { 2 };
            state.hands_played = played + i as u32 + 1;
            let mut luck = Random::new(i as u64);
            let mut table = Table::new(&state);
            let best = if same {
                table.best_of(shapes, pool, held, &mut luck)
            } else {
                table.quick_best(pool, held, &mut luck)
            };
            let log = best.map_or(0.0, |b| (b.score.score + 1.0).ln());
            sum += log;
            squares += log * log;
        }
        let mean = sum / HANDS as f64;
        Strength {
            log: mean,
            spread: (squares / HANDS as f64 - mean * mean).max(0.0).sqrt(),
        }
    }

    fn strengths(&self, w: &Weights, state: &RunState) -> Strengths {
        let now = self.strength(state, false);
        let boss = if weakens(self.blinds[2]) {
            self.strength(state, true)
        } else {
            now
        };
        let mut grown = state.clone();
        for joker in &mut grown.jokers {
            project(w, joker);
        }
        for level in &mut grown.hands {
            level.mult += 21.0;
            level.chips += 90.0;
        }
        Strengths {
            now,
            late: self.strength(&grown, false),
            boss,
        }
    }

    /// The state of a case as numbers.
    pub fn sample(&self, w: &Weights, case: &mut Case) -> Sample {
        let strengths = match case.strengths {
            Some(known) => known,
            None => *case.strengths.insert(self.strengths(w, &case.state)),
        };
        let state = &case.state;
        let stage = ((state.ante - 1) * 3 + case.next as i32).clamp(0, 23) as f32;
        let mut f: Features = Vec::with_capacity(64);
        let hands = f64::from(state.hands_per_round.max(1)).ln();
        let chips = if state.ante < self.ante {
            self.chips[1]
        } else {
            self.chips[0]
        };
        f.push((BIAS, 1.0));
        f.push((SLOT + case.next as u16, 1.0));
        let next = self.blinds[case.next as usize];
        let need = |kind: BlindKind| (chips * kind.info().mult).ln();
        let against = |kind: BlindKind| {
            let hands = if kind == BlindKind::TheNeedle {
                0.0
            } else {
                hands
            };
            hands - need(kind)
        };
        let boss = strengths.boss.log + against(self.blinds[2]);
        let now = if case.next == Slot::Boss {
            boss
        } else {
            strengths.now.log + against(next)
        };
        tents(&mut f, NOW, now, -2.0, 0.4);
        tents(&mut f, BOSS_MARGIN, boss, -2.0, 0.4);
        tents(&mut f, LATE, strengths.late.log + hands - 11.5, -3.0, 0.4);
        f.push((SPREAD, strengths.now.spread as f32));
        dollar_tents(&mut f, state.dollars as f64);

        for joker in &state.jokers {
            let kind = joker.kind as u16;
            f.push((JOKERS + kind, 1.0));
            let grown = grown(joker);
            if grown != 0.0 {
                f.push((GROWN + kind, grown));
            }
            if joker.edition != Edition::None {
                f.push((EDITIONS + joker.edition as u16 - 1, 1.0));
            }
        }
        let count = state.jokers.len();
        f.push((COUNT + count.min(7) as u16, 1.0));
        let free = (state.joker_slots - count as i32).clamp(0, 5);
        f.push((FREE + free as u16, 1.0));
        for card in &state.consumables {
            f.push((HELD + card.kind as u16, 1.0));
        }
        for voucher in VoucherKind::ALL {
            if state.vouchers.has(voucher) {
                f.push((VOUCHERS + voucher as u16, 1.0));
            }
        }
        deck_features(state, &mut f);
        let limits = [
            state.hands_per_round - 4,
            state.discards_per_round - 4,
            state.hand_size - 8,
            state.consumable_slots - 2,
            state.joker_slots - 5,
            state.free_rerolls,
        ];
        for (limit, i) in limits.into_iter().zip(0u16..) {
            if limit != 0 {
                f.push((LIMITS + i, limit as f32));
            }
        }
        for (level, i) in state.hands.iter().zip(0u16..) {
            if level.level != 1 {
                f.push((LEVELS + i, (level.level - 1) as f32 / 4.0));
            }
        }
        f.push((BOSS + self.blinds[2] as u16, 1.0));
        for tag in &case.tags {
            f.push((TAGS + tag.kind as u16, 1.0));
        }
        match case.pending {
            Pending::Nothing => {}
            Pending::Pack(kind) => {
                let info = kind.info();
                let size = match (info.choose, info.size) {
                    (2.., _) => 2,
                    (_, 0..4) => 0,
                    _ => 1,
                };
                let set = info.set as u16;
                f.push((PACKS + set * 3 + size, 1.0));
                if info.set == PackSet::Buffoon && free > 0 {
                    f.push((PACKS + 15 + size, 1.0));
                }
            }
            Pending::Reroll => {
                f.push((REROLL, 1.0));
                if free > 0 {
                    f.push((REROLL + 1, 1.0));
                }
            }
            Pending::Use(kind) => f.push((USES + kind as u16, 1.0)),
        }
        // The same card twice counts twice.
        f.sort_unstable_by_key(|(i, _)| *i);
        f.dedup_by(|b, a| {
            let same = a.0 == b.0;
            if same {
                a.1 += b.1;
            }
            same
        });
        Sample { stage, features: f }
    }
}

/// How far a joker has grown, about 1 after some rounds.
fn grown(joker: &Joker) -> f32 {
    let counter = f64::from(joker.counter);
    (match (growth(joker.kind), joker.kind) {
        (Some(Growth::Mult), _) => joker.mult / 15.0,
        (Some(Growth::XMult), _) => joker.x_mult - 1.0,
        (Some(Growth::Chips), _) => joker.chips / 80.0,
        (_, JokerKind::Rocket) => counter / 5.0,
        (_, JokerKind::Egg | JokerKind::GiftCard) => f64::from(joker.extra_value) / 10.0,
        (_, JokerKind::InvisibleJoker) => counter / 2.0,
        _ => 0.0,
    }) as f32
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

fn deck_features(state: &RunState, f: &mut Features) {
    let mut counts = [0u16; 18];
    let (mut suits, mut ranks) = ([0u16; 4], [0u16; 15]);
    let mut size = 0u16;
    for card in state.playing_cards() {
        size += 1;
        if card.enhancement != Enhancement::None {
            counts[card.enhancement as usize - 1] += 1;
        }
        if card.edition != Edition::None {
            counts[8 + card.edition as usize - 1] += 1;
        }
        if card.seal != Seal::None {
            counts[12 + card.seal as usize - 1] += 1;
        }
        if card.enhancement != Enhancement::Stone {
            suits[card.suit as usize] += 1;
            ranks[usize::from(card.rank)] += 1;
        }
    }
    for (count, i) in counts.into_iter().zip(0u16..) {
        if count > 0 {
            f.push((DECK + i, f32::from(count) / 4.0));
        }
    }
    if size != 52 {
        f.push((DECK + 16, (f32::from(size) - 52.0) / 5.0));
    }
    let most = suits.into_iter().max().unwrap_or(0);
    if most != 13 {
        f.push((DECK + 17, (f32::from(most) - 13.0) / 5.0));
    }
    for (&count, i) in ranks[2..].iter().zip(0u16..) {
        if count != 4 {
            f.push((RANKS + i, (f32::from(count) - 4.0) / 3.0));
        }
    }
}

impl Case {
    pub fn new(view: &View) -> Case {
        Case {
            state: view.state().clone(),
            next: view.next_blind(),
            tags: view.tags().to_vec(),
            pending: Pending::Nothing,
            strengths: None,
        }
    }

    /// The jokers or hands have changed.
    fn changed(&mut self) {
        self.strengths = None;
    }

    pub fn pay(&mut self, dollars: i32) {
        self.earn(-i64::from(dollars));
    }

    pub fn earn(&mut self, dollars: i64) {
        self.state.dollars += dollars;
        let cares = |j: &Joker| matches!(j.kind, JokerKind::Bull | JokerKind::Bootstraps);
        if self.state.jokers.iter().any(cares) {
            self.changed();
        }
    }

    /// The permanent effects of a joker outside of scoring.
    fn apply(&mut self, joker: &Joker, sign: i32) {
        use JokerKind::*;
        let state = &mut self.state;
        match joker.kind {
            Juggler => state.hand_size += sign,
            Drunkard => state.discards_per_round += sign,
            MerryAndy => {
                state.discards_per_round += 3 * sign;
                state.hand_size -= sign;
            }
            Troubadour => {
                state.hand_size += 2 * sign;
                state.hands_per_round -= sign;
            }
            Stuntman => state.hand_size -= 2 * sign,
            TurtleBean => state.hand_size += joker.counter * sign,
            ToTheMoon => state.interest_amount += i64::from(sign),
            OopsAllSixes if sign > 0 => state.probability *= 2.0,
            OopsAllSixes => state.probability /= 2.0,
            _ => {}
        }
        if joker.edition == Edition::Negative {
            state.joker_slots += sign;
        }
        self.changed();
    }

    pub fn gain_joker(&mut self, joker: &Joker) {
        self.apply(joker, 1);
        self.state.jokers.push(*joker);
    }

    pub fn sell_joker(&mut self, i: usize) {
        let joker = self.state.jokers.remove(i);
        self.apply(&joker, -1);
        self.earn(i64::from(joker.sell_cost));
    }

    pub fn level_up(&mut self, hand: Hand) {
        self.state.hands[hand as usize].level_up(hand, 1);
        self.changed();
    }

    pub fn redeem(&mut self, voucher: VoucherKind) {
        use VoucherKind::*;
        let state = &mut self.state;
        state.vouchers.insert(voucher);
        match voucher {
            Grabber | NachoTong => state.hands_per_round += 1,
            Wasteful | Recyclomancy => state.discards_per_round += 1,
            PaintBrush | Palette => state.hand_size += 1,
            CrystalBall => state.consumable_slots += 1,
            Antimatter => state.joker_slots += 1,
            Hieroglyph => {
                state.hands_per_round -= 1;
                state.ante -= 1;
            }
            Petroglyph => {
                state.discards_per_round -= 1;
                state.ante -= 1;
            }
            _ => return,
        }
        self.changed();
    }

    /// Uses a consumable. Effects that are not certain wait.
    pub fn consume(&mut self, kind: ConsumableKind) {
        if let Some(hand) = kind.info().hand {
            self.level_up(hand);
            for joker in &mut self.state.jokers {
                if joker.kind == JokerKind::Constellation && !joker.debuff {
                    joker.x_mult += 0.1;
                }
            }
            return;
        }
        match kind {
            ConsumableKind::TheHermit => self.earn(self.state.dollars.clamp(0, 20)),
            ConsumableKind::Temperance => {
                let value: i32 = self.state.jokers.iter().map(|j| j.sell_cost).sum();
                self.earn(i64::from(value.min(50)));
            }
            ConsumableKind::BlackHole => {
                for hand in Hand::ALL {
                    self.level_up(hand);
                }
            }
            _ => self.pending = Pending::Use(kind),
        }
    }

    /// Skips the next blind.
    pub fn skip(&mut self, tag: Tag) {
        self.next = if self.next == Slot::Small {
            Slot::Big
        } else {
            Slot::Boss
        };
        self.state.skips += 1;
        if tag.kind != TagKind::Double {
            let copies = self.tags.len();
            self.tags.retain(|t| t.kind != TagKind::Double);
            for _ in self.tags.len()..copies {
                self.tags.push(tag);
            }
        }
        self.tags.push(tag);
        if self
            .state
            .jokers
            .iter()
            .any(|j| j.kind == JokerKind::Throwback)
        {
            self.changed();
        }
    }
}

// The model --------------------------------------------------------------------------------------------------------

/// A small neural network next to a linear model: the logarithm of the odds to win.
#[derive(Clone, PartialEq, Debug)]
pub struct Model {
    hidden: usize,
    /// One weight per feature and knot.
    linear: Vec<f32>,
    /// `hidden` weights per feature and knot.
    first: Vec<f32>,
    offsets: Vec<f32>,
    second: Vec<f32>,
}

const INPUTS: usize = FEATURES * KNOTS.len();

impl Sample {
    /// Inputs of the model: every feature at the two knots around the stage.
    pub fn inputs(&self) -> impl Iterator<Item = (usize, f32)> {
        let last = KNOTS.len() - 1;
        let high = KNOTS
            .iter()
            .position(|&k| self.stage <= k)
            .unwrap_or(last)
            .max(1);
        let part = (self.stage - KNOTS[high - 1]) / (KNOTS[high] - KNOTS[high - 1]);
        self.features.iter().flat_map(move |&(i, value)| {
            let at = usize::from(i) * KNOTS.len() + high;
            [(at - 1, value * (1.0 - part)), (at, value * part)]
        })
    }
}

impl Model {
    /// The model that comes with the engine. How it was made is in `README.md`.
    pub fn standard() -> Arc<Model> {
        static MODEL: LazyLock<Arc<Model>> = LazyLock::new(|| {
            let bytes = include_bytes!("model.bin");
            Arc::new(Model::from_bytes(bytes).expect("a model with these features"))
        });
        MODEL.clone()
    }

    /// A model that knows nothing, to be trained.
    pub fn new(hidden: usize, seed: u64) -> Model {
        use balatro_exact::Dice;
        let mut random = Random::new(seed);
        let scale = if hidden > 0 { 0.1 } else { 0.0 };
        let mut small = |n: usize| -> Vec<f32> {
            (0..n)
                .map(|_| ((random.roll("") - 0.5) * scale) as f32)
                .collect()
        };
        Model {
            hidden,
            linear: vec![0.0; INPUTS],
            first: small(INPUTS * hidden),
            offsets: vec![0.0; hidden],
            second: small(hidden),
        }
    }

    /// Logarithm of the odds to win.
    pub fn judge(&self, sample: &Sample) -> f32 {
        self.judge_with(sample, &mut vec![0.0; self.hidden])
    }

    /// The same; `inner` gets the values of the hidden layer.
    pub fn judge_with(&self, sample: &Sample, inner: &mut [f32]) -> f32 {
        let mut sum = 0.0;
        inner.copy_from_slice(&self.offsets);
        for (i, value) in sample.inputs() {
            sum += self.linear[i] * value;
            let row = &self.first[i * self.hidden..][..self.hidden];
            for (x, weight) in inner.iter_mut().zip(row) {
                *x += weight * value;
            }
        }
        let outer = inner.iter().zip(&self.second);
        sum + outer.map(|(x, weight)| x.max(0.0) * weight).sum::<f32>()
    }

    /// The model with random tastes, so that runs try different things.
    pub fn shaken(&self, size: f32, seed: u64) -> Model {
        use balatro_exact::Dice;
        let mut random = Random::new(seed);
        let mut model = self.clone();
        for feature in tastes() {
            // Nearly a normal distribution.
            let sum: f64 = (0..6).map(|_| random.roll("") - 0.5).sum();
            let taste = size * (sum * std::f64::consts::SQRT_2) as f32;
            let at = usize::from(feature) * KNOTS.len();
            for weight in &mut model.linear[at..at + KNOTS.len()] {
                *weight += taste;
            }
        }
        model
    }

    pub fn hidden(&self) -> usize {
        self.hidden
    }

    pub fn numbers(&self) -> [&[f32]; 4] {
        [&self.linear, &self.first, &self.offsets, &self.second]
    }

    /// All numbers of the model: linear, first layer, offsets, second layer.
    pub fn numbers_mut(&mut self) -> [&mut [f32]; 4] {
        [
            &mut self.linear,
            &mut self.first,
            &mut self.offsets,
            &mut self.second,
        ]
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = (self.hidden as u32).to_le_bytes().to_vec();
        let all = [&self.linear, &self.first, &self.offsets, &self.second];
        for number in all.into_iter().flatten() {
            bytes.extend_from_slice(&number.to_le_bytes());
        }
        bytes
    }

    /// `None` when the bytes were not written by [`Model::to_bytes`] with the same features.
    pub fn from_bytes(bytes: &[u8]) -> Option<Model> {
        let (head, rest) = bytes.split_first_chunk::<4>()?;
        let hidden = u32::from_le_bytes(*head) as usize;
        let (numbers, []) = rest.as_chunks::<4>() else {
            return None;
        };
        if numbers.len() != INPUTS * (1 + hidden) + 2 * hidden {
            return None;
        }
        let mut numbers = numbers.iter().map(|b| f32::from_le_bytes(*b));
        let mut take = |n: usize| numbers.by_ref().take(n).collect();
        Some(Model {
            hidden,
            linear: take(INPUTS),
            first: take(INPUTS * hidden),
            offsets: take(hidden),
            second: take(hidden),
        })
    }
}

/// Features that stand for a choice.
fn tastes() -> impl Iterator<Item = u16> {
    (JOKERS..JOKERS + 150)
        .chain(HELD..DECK)
        .chain(TAGS..FEATURES as u16)
}
