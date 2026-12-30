use crate::card::{Card, Edition, Enhancement, Rules, Suit};
use crate::data::{
    BackKind, BlindKind, Cfg, ConsumableKind, Debuff, Hand, JokerKind, VoucherKind, config, number,
};

/// A joker with the part of its `ability` table that can change.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Joker {
    pub kind: JokerKind,
    pub edition: Edition,
    pub debuff: bool,
    pub eternal: bool,
    pub perishable: bool,
    pub rental: bool,
    pub pinned: bool,
    pub face_down: bool,
    /// The game's `added_to_deck`: permanent effects like hand size are applied.
    pub in_deck: bool,
    /// Rounds until a perishable joker is debuffed.
    pub perish_tally: u8,
    /// The hand To Do List asks for.
    pub hand: Option<Hand>,
    /// Unique among jokers and consumables, increasing in order of creation.
    pub id: u32,
    pub cost: i32,
    pub sell_cost: i32,
    /// Added to the sell value by Egg and Gift Card.
    pub extra_value: i32,
    /// `RunState::hands_played` when the joker was created.
    pub hands_played_at_create: u32,
    /// Loyalty Card: hands remaining; Yorick: discards remaining; Invisible Joker: rounds; Seltzer: hands left;
    /// Rocket: dollars; Turtle Bean: hand size; Driver's License, Steel Joker, Stone Joker, Cloud 9: card tally.
    pub counter: i32,
    /// `ability.mult`.
    pub mult: f64,
    /// `ability.x_mult`, for Caino `ability.caino_xmult`.
    pub x_mult: f64,
    /// `ability.extra.chips`.
    pub chips: f64,
}

impl Joker {
    /// A fresh joker. The hand of To Do List is random and has to be set by the caller.
    pub fn new(kind: JokerKind, id: u32, hands_played: u32) -> Self {
        let table = kind.info().config;
        let counter = match kind {
            JokerKind::LoyaltyCard => number(table, "extra.every", 0.0),
            JokerKind::Yorick => number(table, "extra.discards", 0.0),
            JokerKind::Seltzer => number(table, "extra", 0.0),
            JokerKind::Rocket => number(table, "extra.dollars", 0.0),
            JokerKind::TurtleBean => number(table, "extra.h_size", 0.0),
            _ => 0.0,
        };
        let mut joker = Joker {
            kind,
            edition: Edition::None,
            debuff: false,
            eternal: false,
            perishable: false,
            rental: false,
            pinned: false,
            face_down: false,
            in_deck: false,
            perish_tally: 0,
            hand: None,
            id,
            cost: 0,
            sell_cost: 0,
            extra_value: 0,
            hands_played_at_create: hands_played,
            counter: counter as i32,
            mult: number(table, "mult", 0.0),
            x_mult: number(table, "Xmult", 1.0),
            chips: number(table, "extra.chips", 0.0),
        };
        joker.set_cost(0, 0);
        joker
    }

    /// `Card:set_cost`.
    pub fn set_cost(&mut self, inflation: i32, discount_percent: i32) {
        let full = f64::from(self.kind.info().cost + self.edition.cost() + inflation) + 0.5;
        let cost = (full * f64::from(100 - discount_percent) / 100.0).floor() as i32;
        self.cost = if self.rental { 1 } else { cost.max(1) };
        self.sell_cost = (self.cost / 2).max(1) + self.extra_value;
    }
}

/// A tarot, planet or spectral card.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Consumable {
    pub kind: ConsumableKind,
    pub negative: bool,
    pub debuff: bool,
    pub id: u32,
    pub cost: i32,
    pub sell_cost: i32,
    pub extra_value: i32,
}

/// Level and statistics of a poker hand.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HandLevel {
    pub level: i32,
    pub chips: f64,
    pub mult: f64,
    pub played: u32,
    pub played_this_round: u32,
    pub visible: bool,
}

impl HandLevel {
    pub fn new(hand: Hand) -> Self {
        let info = hand.info();
        HandLevel {
            level: 1,
            chips: info.chips,
            mult: info.mult,
            played: 0,
            played_this_round: 0,
            visible: info.visible,
        }
    }

    /// `level_up_hand`; `amount` may be negative.
    pub fn level_up(&mut self, hand: Hand, amount: i32) {
        let info = hand.info();
        self.level = (self.level + amount).max(0);
        let above = f64::from(self.level - 1);
        self.mult = (info.mult + info.level_mult * above).max(1.0);
        self.chips = (info.chips + info.level_chips * above).max(0.0);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Blind {
    /// `None` between rounds.
    pub kind: Option<BlindKind>,
    /// Chips needed.
    pub chips: f64,
    pub disabled: bool,
    /// The boss effect applied to the last hand, which is what Matador looks at.
    pub triggered: bool,
    /// The Fish and Crimson Heart: a hand was just played.
    pub prepped: bool,
    /// The Eye: hands already played, bit `Hand as u8`.
    pub hands: u16,
    /// The Mouth: the only hand allowed.
    pub only_hand: Option<Hand>,
    /// The Water: discards taken away.
    pub discards_sub: i32,
    /// The Needle: hands taken away.
    pub hands_sub: i32,
}

impl Blind {
    pub const NONE: Blind = Blind {
        kind: None,
        chips: 0.0,
        disabled: false,
        triggered: false,
        prepped: false,
        hands: 0,
        only_hand: None,
        discards_sub: 0,
        hands_sub: 0,
    };

    pub fn is_active(&self, kind: BlindKind) -> bool {
        self.kind == Some(kind) && !self.disabled
    }

    /// `Blind:debuff_card` for a playing card: whether the card is debuffed,
    /// for good or by this blind.
    pub fn debuffs(&self, card: &Card, rules: Rules) -> bool {
        if card.perma_debuff {
            return true;
        }
        let Some(kind) = self.kind.filter(|_| !self.disabled) else {
            return false;
        };
        match (kind, kind.info().debuff) {
            (_, Debuff::Suit(suit)) => card.suits_base(rules) & suit.bit() != 0,
            (_, Debuff::Face) => card.is_face_base(rules),
            (BlindKind::ThePillar, _) => card.played_this_ante,
            (BlindKind::VerdantLeaf, _) => true,
            _ => false,
        }
    }

    /// `Card:set_ability` during a run: the new ability table forgets `played_this_ante` and the permanent
    /// debuff, then the blind decides again about the debuff.
    pub fn enhance(&self, card: &mut Card, enhancement: Enhancement, rules: Rules) {
        card.enhancement = enhancement;
        card.played_this_ante = false;
        card.perma_debuff = false;
        card.debuff = self.debuffs(card, rules);
    }
}

/// Redeemed vouchers.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Vouchers(u32);

impl Vouchers {
    pub fn has(self, voucher: VoucherKind) -> bool {
        self.0 & 1 << voucher as u8 != 0
    }

    pub fn insert(&mut self, voucher: VoucherKind) {
        self.0 |= 1 << voucher as u8;
    }
}

/// Challenge rules that change scoring.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Modifiers {
    /// Chips can never exceed the current dollars.
    pub chips_dollar_cap: bool,
    /// Scored cards stay debuffed.
    pub debuff_played_cards: bool,
}

/// Rank and suit The Idol asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Target {
    pub rank: u8,
    pub suit: Suit,
}

/// The state of a whole run, without the random number streams.
#[derive(Clone, PartialEq, Debug)]
pub struct RunState {
    pub stake: u8,
    pub back: BackKind,
    pub modifiers: Modifiers,
    pub ante: i32,
    pub round: u32,
    pub dollars: i64,
    /// Lowest balance allowed, negative with Credit Card.
    pub bankrupt_at: i64,
    /// Chips scored in this round.
    pub chips: f64,
    pub hands_left: i32,
    pub discards_left: i32,
    pub round_hands_played: u32,
    pub round_discards_used: u32,
    /// Hands played in the whole run.
    pub hands_played: u32,
    pub skips: u32,
    pub unused_discards: u32,
    /// `probabilities.normal`: doubled by each Oops! All 6s.
    pub probability: f64,
    pub hands_per_round: i32,
    pub discards_per_round: i32,
    /// Can be negative, which counts as 0.
    pub hand_size: i32,
    pub joker_slots: i32,
    pub consumable_slots: i32,
    pub interest_cap: i64,
    pub interest_amount: i64,
    pub reroll_cost: i32,
    pub free_rerolls: i32,
    pub starting_deck_size: i32,
    pub tarots_used: u32,
    pub last_tarot_planet: Option<ConsumableKind>,
    pub gros_michel_extinct: bool,
    /// The hand The Ox punishes.
    pub most_played: Hand,
    pub last_hand: Option<Hand>,
    pub idol: Target,
    pub ancient: Suit,
    pub castle: Suit,
    pub mail: u8,
    /// Indexed by `Hand as usize`.
    pub hands: [HandLevel; 12],
    pub blind: Blind,
    pub vouchers: Vouchers,
    pub jokers: Vec<Joker>,
    pub consumables: Vec<Consumable>,
    /// Cards in hand from left to right.
    pub hand: Vec<Card>,
    /// Draw pile; the game draws from the end.
    pub deck: Vec<Card>,
    pub discard: Vec<Card>,
    /// Id of the next card of any kind.
    pub next_id: u32,
}

impl RunState {
    /// All playing cards that exist (`G.playing_cards`), in no particular order.
    pub fn playing_cards(&self) -> impl Iterator<Item = &Card> {
        self.deck.iter().chain(&self.hand).chain(&self.discard)
    }

    pub fn playing_card_count(&self) -> usize {
        self.deck.len() + self.hand.len() + self.discard.len()
    }

    /// Recomputes what `Card:update` derives in every frame from the rest of the state: the values of
    /// Throwback, Joker Stencil, Swashbuckler, Driver's License, Steel Joker, Stone Joker and Cloud 9.
    /// Scoring does this on its own.
    pub fn refresh_jokers(&mut self) {
        let mut jokers = std::mem::take(&mut self.jokers);
        self.refresh(&mut jokers);
        self.jokers = jokers;
    }

    /// `jokers` stands in for `self.jokers`.
    pub(crate) fn refresh(&self, jokers: &mut [Joker]) {
        let tally =
            |counts: fn(&Card) -> bool| self.playing_cards().filter(|c| counts(c)).count() as i32;
        for i in 0..jokers.len() {
            match jokers[i].kind {
                JokerKind::Throwback => {
                    const STEP: f64 = JokerKind::Throwback.number("extra");
                    jokers[i].x_mult = 1.0 + f64::from(self.skips) * STEP;
                }
                JokerKind::JokerStencil => {
                    let stencils = jokers.iter().filter(|j| j.kind == JokerKind::JokerStencil);
                    let free = self.joker_slots - jokers.len() as i32 + stencils.count() as i32;
                    jokers[i].x_mult = f64::from(free);
                }
                JokerKind::Swashbuckler => {
                    let all: i32 = jokers.iter().map(|j| j.sell_cost).sum();
                    jokers[i].mult = f64::from(all - jokers[i].sell_cost);
                }
                JokerKind::DriversLicense => {
                    jokers[i].counter = tally(|c| c.enhancement != Enhancement::None);
                }
                JokerKind::SteelJoker => {
                    jokers[i].counter = tally(|c| c.enhancement == Enhancement::Steel);
                }
                JokerKind::StoneJoker => {
                    jokers[i].counter = tally(|c| c.enhancement == Enhancement::Stone);
                }
                JokerKind::Cloud9 => jokers[i].counter = tally(|c| c.rank_id() == 9),
                _ => {}
            }
        }
    }
}

impl JokerKind {
    /// A number of the config table that must exist; checked at compile time when used in a constant.
    pub(crate) const fn number(self, key: &str) -> f64 {
        match config(self.info().config, key) {
            Some(Cfg::Num(n)) => n,
            _ => panic!("no such number in the config"),
        }
    }
}
