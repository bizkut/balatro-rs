//! A complete run: blinds, rounds, shops and packs.
//!
//! The game spreads its rules over queued events. The functions here do the same things in the order in which
//! those events end up running.

mod restore;

pub use restore::Known;

use crate::card::{Card, Edition, Enhancement, Rules, Seal, Suit};
use crate::create::{Place, Rarity, Used, fronts};
use crate::data::{
    BackKind, BlindKind, Cfg, ConsumableKind, ConsumableSet, Debuff, Hand, JokerKind, PackKind,
    PackSet, TagKind, VoucherKind, config, number,
};
use crate::hand::poker_hand;
use crate::rng::{Key, Rng};
use crate::score::{Act, resolve};
use crate::state::{Blind, Consumable, HandLevel, Joker, Modifiers, RunState, Target, Vouchers};

pub(crate) const WIN_ANTE: i32 = 8;

/// The decision a run waits for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// Select or skip the next blind.
    Blind,
    /// Play or discard cards.
    Hand,
    /// The round is won, the payout is shown.
    CashOut,
    Shop,
    /// A booster pack is open.
    Pack,
    /// The run is lost.
    Over,
}

/// One of the three blinds of an ante.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    Small,
    Big,
    Boss,
}

impl Slot {
    pub const ALL: [Slot; 3] = [Slot::Small, Slot::Big, Slot::Boss];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BlindState {
    Upcoming,
    Select,
    Current,
    Defeated,
    Skipped,
}

/// The blinds of the current ante, indexed by `Slot as usize`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Blinds {
    pub next: Slot,
    pub kinds: [BlindKind; 3],
    pub states: [BlindState; 3],
    /// Tags for skipping the small and the big blind.
    pub tags: [TagKind; 2],
    pub boss_rerolled: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tag {
    pub kind: TagKind,
    /// The hand an Orbital Tag levels up.
    pub hand: Option<Hand>,
}

/// What the shop and packs offer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    Joker(Joker),
    Consumable(Consumable),
    Card(Card),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Offer {
    pub item: Item,
    pub cost: i32,
    /// Made free by a tag.
    pub couponed: bool,
}

impl Offer {
    pub(crate) fn new(item: Item, cost: i32) -> Self {
        Offer {
            item,
            cost,
            couponed: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct VoucherOffer {
    pub kind: VoucherKind,
    pub cost: i32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PackOffer {
    pub kind: PackKind,
    pub cost: i32,
    pub couponed: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Shop {
    pub items: Vec<Offer>,
    pub vouchers: Vec<VoucherOffer>,
    pub packs: Vec<PackOffer>,
}

/// An open booster pack.
#[derive(Clone, PartialEq, Debug)]
pub struct Pack {
    pub kind: PackKind,
    pub cards: Vec<Offer>,
    /// Cards that can still be chosen.
    pub choices: u8,
    from: Phase,
}

/// How often each kind of card appears in the shop.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Rates {
    pub joker: f64,
    pub tarot: f64,
    pub planet: f64,
    pub playing_card: f64,
    pub spectral: f64,
}

/// What the player has not unlocked or discovered yet, so that it is not offered. Empty by default.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Locks {
    pub jokers: Vec<JokerKind>,
    pub vouchers: Vec<VoucherKind>,
    /// Tags whose joker or edition has not been discovered, see `TagInfo::requires`.
    pub tags: Vec<TagKind>,
}

/// Settings of a new run.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Options {
    pub deck: BackKind,
    /// 1 White to 8 Gold.
    pub stake: u8,
    pub locks: Locks,
    /// The order in which the game's hash table lists the poker hands. To Do List and Orbital Tag pick a position in
    /// this order, and it decides ties for the hand that The Ox punishes. LuaJIT mixes a random number into its hashes, so every start of the game has another order.
    pub hand_order: [Hand; 12],
}

impl Default for Options {
    fn default() -> Self {
        Options {
            deck: BackKind::Red,
            stake: 1,
            locks: Locks::default(),
            hand_order: Hand::ALL,
        }
    }
}

/// A run of the game.
#[derive(Clone, PartialEq, Debug)]
pub struct Run {
    pub state: RunState,
    pub(crate) rng: Rng,
    pub phase: Phase,
    /// The boss of ante 8 is defeated. The run goes on as an endless one.
    pub won: bool,
    pub blinds: Blinds,
    pub tags: Vec<Tag>,
    pub shop: Shop,
    pub pack: Option<Pack>,
    /// Dollars that cashing out pays.
    pub payout: i64,
    /// The voucher of this ante, until it is redeemed.
    pub voucher: Option<VoucherKind>,
    pub(crate) hand_order: [Hand; 12],
    pub(crate) locks: Locks,
    pub(crate) used: Used,
    pub(crate) rates: Rates,
    pub(crate) edition_rate: f64,
    pub(crate) inflation: i32,
    /// Percent off all prices.
    pub(crate) discount: i32,
    pub(crate) shop_size: usize,
    pub(crate) first_pack_shown: bool,
    pub(crate) bosses_used: [u8; 30],
    /// Hands of the Orbital Tags by ante and slot.
    orbital: Vec<(i32, [Hand; 3])>,
    reroll_base: i32,
    reroll_increase: i32,
    /// D6 Tag: rerolls start at $0 in this shop.
    free_start: bool,
    /// Hand size of Juggle Tags, taken back after the round.
    juggled: i32,
    /// Hand size that the next Ectoplasm takes.
    pub(crate) ecto_minus: i32,
    /// Different planets used, for Satellite.
    pub(crate) planets_used: u16,
    /// A consumable is being used, which is a state of its own in the game.
    pub(crate) using: bool,
}

/// `get_blind_amount`: chips for the small blind.
fn blind_amount(ante: i32, scaling: usize) -> f64 {
    const AMOUNTS: [[f64; 8]; 3] = [
        [
            300.0, 800.0, 2000.0, 5000.0, 11000.0, 20000.0, 35000.0, 50000.0,
        ],
        [
            300.0, 900.0, 2600.0, 8000.0, 20000.0, 36000.0, 60000.0, 100000.0,
        ],
        [
            300.0, 1000.0, 3200.0, 9000.0, 25000.0, 60000.0, 110000.0, 200000.0,
        ],
    ];
    let amounts = &AMOUNTS[scaling];
    match ante {
        ..1 => 100.0,
        1..=8 => amounts[ante as usize - 1],
        _ => {
            let c = f64::from(ante - 8);
            let d = 1.0 + 0.2 * c;
            let amount = (amounts[7] * (1.6 + (0.75 * c).powf(d)).powf(c)).floor();
            amount - amount % 10f64.powf((amount.log10() - 1.0).floor())
        }
    }
}

impl Run {
    pub fn new(seed: &str, options: &Options) -> Run {
        let deck = options.deck.info().config;
        let of_deck = |key| number(deck, key, 0.0) as i32;
        let stake = options.stake;
        let hands = 4 + of_deck("hands");
        let mut discards = 3 + of_deck("discards");
        if stake >= 5 {
            discards -= 1;
        }
        let anywhere = Target {
            rank: 14,
            suit: Suit::Spades,
        };
        let mut run = Run {
            state: RunState {
                stake,
                back: options.deck,
                modifiers: Modifiers::default(),
                ante: 1,
                round: 0,
                dollars: 4 + i64::from(of_deck("dollars")),
                bankrupt_at: 0,
                chips: 0.0,
                hands_left: hands,
                discards_left: discards,
                round_hands_played: 0,
                round_discards_used: 0,
                hands_played: 0,
                skips: 0,
                unused_discards: 0,
                probability: 1.0,
                hands_per_round: hands,
                discards_per_round: discards,
                hand_size: 8 + of_deck("hand_size"),
                joker_slots: 5 + of_deck("joker_slot"),
                consumable_slots: 2 + of_deck("consumable_slot"),
                interest_cap: 25,
                interest_amount: 1,
                reroll_cost: 5,
                free_rerolls: 0,
                starting_deck_size: 0,
                tarots_used: 0,
                last_tarot_planet: None,
                gros_michel_extinct: false,
                most_played: Hand::HighCard,
                last_hand: None,
                idol: anywhere,
                ancient: Suit::Spades,
                castle: Suit::Spades,
                mail: 14,
                hands: Hand::ALL.map(HandLevel::new),
                blind: Blind::NONE,
                vouchers: Vouchers::default(),
                jokers: Vec::with_capacity(8),
                consumables: Vec::with_capacity(4),
                hand: Vec::with_capacity(16),
                deck: Vec::with_capacity(64),
                discard: Vec::with_capacity(64),
                next_id: 1,
            },
            rng: Rng::new(seed),
            phase: Phase::Blind,
            won: false,
            blinds: Blinds {
                next: Slot::Small,
                kinds: [
                    BlindKind::SmallBlind,
                    BlindKind::BigBlind,
                    BlindKind::TheHook,
                ],
                states: [
                    BlindState::Select,
                    BlindState::Upcoming,
                    BlindState::Upcoming,
                ],
                tags: [TagKind::Handy; 2],
                boss_rerolled: false,
            },
            tags: Vec::new(),
            shop: Shop::default(),
            pack: None,
            payout: 0,
            voucher: None,
            hand_order: options.hand_order,
            locks: options.locks.clone(),
            used: Used::default(),
            rates: Rates {
                joker: 20.0,
                tarot: 4.0,
                planet: 4.0,
                playing_card: 0.0,
                spectral: number(deck, "spectral_rate", 0.0),
            },
            edition_rate: 1.0,
            inflation: 0,
            discount: 0,
            shop_size: 2,
            first_pack_shown: false,
            bosses_used: [0; 30],
            orbital: Vec::new(),
            reroll_base: 5,
            reroll_increase: 0,
            free_start: false,
            juggled: 0,
            ecto_minus: 1,
            planets_used: 0,
            using: false,
        };
        for (key, value) in deck {
            if let (true, Cfg::Str(voucher)) = (key.starts_with("voucher"), value) {
                run.apply_voucher(VoucherKind::from_key(voucher).expect("voucher of the deck"));
            }
        }
        run.blinds.kinds[2] = run.next_boss();
        run.voucher = Some(run.next_voucher(false));
        run.blinds.tags = [run.next_tag(), run.next_tag()];

        run.create_deck();
        run.rng
            .shuffle(Key::new("shuffle"), &mut run.state.deck, |card| card.id);
        run.reset_targets(true);
        if options.deck == BackKind::Checkered {
            // The targets above were still chosen from the original suits.
            for card in &mut run.state.deck {
                card.suit = match card.suit {
                    Suit::Clubs => Suit::Spades,
                    Suit::Diamonds => Suit::Hearts,
                    suit => suit,
                };
            }
        }
        for (key, value) in deck {
            if let (true, Cfg::Str(card)) = (key.starts_with("consumables"), value) {
                let kind = ConsumableKind::from_key(card).expect("consumable of the deck");
                run.gain_consumable(kind);
            }
        }
        run.enter_blind_select();
        run
    }

    /// The seed as text.
    pub fn seed(&self) -> &str {
        self.rng.seed()
    }

    fn create_deck(&mut self) {
        let mut cards: Vec<(u8, Suit)> = match self.state.back {
            BackKind::Erratic => (0..52)
                .map(|_| self.random_front(Key::new("erratic")))
                .collect(),
            BackKind::Abandoned => fronts()
                .filter(|(rank, _)| !(11..=13).contains(rank))
                .collect(),
            _ => fronts().collect(),
        };
        let position = |card: &(u8, Suit)| fronts().position(|front| front == *card);
        cards.sort_by_key(position);
        for front in cards {
            let card = self.new_card(front, Enhancement::None);
            self.state.deck.push(card);
        }
        self.state.starting_deck_size = self.state.deck.len() as i32;
    }

    /// `reset_idol_card`, `reset_mail_rank`, `reset_ancient_card` and `reset_castle_card`.
    fn reset_targets(&mut self, first: bool) {
        let mut cards: Vec<(u32, Target)> = (self.state.playing_cards())
            .filter(|c| c.enhancement != Enhancement::Stone)
            .map(|c| {
                (
                    c.id,
                    Target {
                        rank: c.rank,
                        suit: c.suit,
                    },
                )
            })
            .collect();
        cards.sort_unstable_by_key(|c| c.0);
        let ante = self.state.ante;
        let mut any = |name: &str| {
            (!cards.is_empty())
                .then(|| cards[self.rng.index(Key::new(name).number(ante), cards.len())].1)
        };
        // Without any card the game keeps the rank numbers it had.
        if let Some(idol) = any("idol") {
            self.state.idol = idol;
        } else {
            self.state.idol.suit = Suit::Spades;
        }
        if let Some(mail) = any("mail") {
            self.state.mail = mail.rank;
        }
        self.state.castle = any("cas").map_or(Suit::Spades, |card| card.suit);
        let last = if first {
            None
        } else {
            Some(self.state.ancient)
        };
        let n = if first { 4 } else { 3 };
        let i = self.rng.index(Key::new("anc").number(ante), n);
        let mut suits = Suit::ALL.into_iter().filter(|s| Some(*s) != last);
        self.state.ancient = suits.nth(i).expect("one of the other suits");
    }

    // Jokers and consumables that come and go ----------------------------------------------------------------------

    /// `Blind:set_blind(nil, true)`, queued whenever a joker or consumable comes or goes: the blind decides again
    /// which playing cards are debuffed.
    pub(crate) fn refresh_debuffs(&mut self) {
        let rules = Rules::new(&self.state);
        let RunState {
            blind,
            hand,
            deck,
            discard,
            ..
        } = &mut self.state;
        for card in hand.iter_mut().chain(deck).chain(discard) {
            card.debuff = blind.debuffs(card, rules);
        }
    }

    /// The permanent effects of a joker in `Card:add_to_deck` (`sign` 1) and `Card:remove_from_deck` (-1).
    fn apply_joker(&mut self, joker: &Joker, sign: i32) {
        use JokerKind::*;
        let table = joker.kind.info().config;
        let of = |key| number(table, key, 0.0) as i32 * sign;
        let hand_size = of("h_size");
        if hand_size != 0 {
            self.change_hand_size(hand_size);
        }
        let discards = of("d_size");
        if discards != 0 {
            self.state.discards_per_round += discards;
            self.state.discards_left = (self.state.discards_left + discards).max(0);
        }
        match joker.kind {
            CreditCard => self.state.bankrupt_at -= i64::from(of("extra")),
            Chicot if sign > 0 && !self.state.blind.disabled => self.disable_blind(),
            ChaosTheClown => {
                self.state.free_rerolls += sign;
                self.update_reroll_cost(false);
            }
            TurtleBean => self.change_hand_size(joker.counter * sign),
            OopsAllSixes if sign > 0 => self.state.probability *= 2.0,
            OopsAllSixes => self.state.probability /= 2.0,
            ToTheMoon => self.state.interest_amount += i64::from(of("extra")),
            Troubadour => {
                self.change_hand_size(of("extra.h_size"));
                self.state.hands_per_round += of("extra.h_plays");
            }
            Stuntman => self.change_hand_size(-of("extra.h_size")),
            _ => {}
        }
    }

    /// `card:add_to_deck()` and `G.jokers:emplace(card)`.
    pub(crate) fn gain_joker(&mut self, mut joker: Joker) {
        joker.in_deck = true;
        self.apply_joker(&joker, 1);
        if joker.edition == Edition::Negative {
            self.state.joker_slots += 1;
        }
        self.state.jokers.push(joker);
        if joker.kind == JokerKind::Astronomer {
            self.update_prices();
        }
        self.refresh_debuffs();
    }

    /// `Card:remove` of an owned joker.
    pub(crate) fn lose_joker(&mut self, i: usize) {
        let joker = self.state.jokers.remove(i);
        if joker.in_deck {
            self.apply_joker(&joker, -1);
        }
        if joker.edition == Edition::Negative {
            self.state.joker_slots -= 1;
        }
        self.release_joker(joker.kind);
        if joker.in_deck {
            if joker.kind == JokerKind::Astronomer {
                self.update_prices();
            }
            self.refresh_debuffs();
        }
    }

    /// Removes all jokers with a set bit.
    pub(crate) fn lose_jokers(&mut self, mut mask: u64) {
        while mask != 0 {
            let i = mask.ilog2();
            mask &= !(1 << i);
            self.lose_joker(i as usize);
        }
    }

    /// `Card:set_debuff` of an owned joker.
    fn set_joker_debuff(&mut self, i: usize, debuff: bool) {
        let joker = self.state.jokers[i];
        let debuff = debuff || joker.perishable && joker.perish_tally == 0;
        if debuff == joker.debuff {
            return;
        }
        // The game changes `added_to_deck` first; its functions do nothing when it already fits.
        if joker.in_deck == debuff {
            self.state.jokers[i].in_deck = !debuff;
            self.apply_joker(&joker, if debuff { -1 } else { 1 });
        }
        self.state.jokers[i].debuff = debuff;
        if joker.kind == JokerKind::Astronomer {
            self.update_prices();
        }
        self.refresh_debuffs();
    }

    /// Creates a certain consumable and puts it into a slot.
    pub(crate) fn gain_consumable(&mut self, kind: ConsumableKind) {
        let card = self.new_consumable(kind);
        self.add_consumable(card);
    }

    pub(crate) fn add_consumable(&mut self, card: Consumable) {
        if card.negative {
            self.state.consumable_slots += 1;
        }
        self.state.consumables.push(card);
        self.refresh_debuffs();
    }

    pub(crate) fn has_consumable_room(&self) -> bool {
        (self.state.consumables.len() as i32) < self.state.consumable_slots
    }

    pub(crate) fn has_joker_room(&self) -> bool {
        (self.state.jokers.len() as i32) < self.state.joker_slots
    }

    /// `Card:set_cost` for everything there is.
    pub(crate) fn update_prices(&mut self) {
        let (inflation, discount) = (self.inflation, self.discount);
        for joker in &mut self.state.jokers {
            joker.set_cost(inflation, discount);
        }
        let mut consumables = std::mem::take(&mut self.state.consumables);
        let mut shop = std::mem::take(&mut self.shop);
        let mut pack = self.pack.take();
        // `price_consumable` looks at the jokers only.
        for card in &mut consumables {
            self.price_consumable(card);
        }
        let packed = pack.iter_mut().flat_map(|p| &mut p.cards);
        for offer in shop.items.iter_mut().chain(packed) {
            self.price_offer(offer);
        }
        for voucher in &mut shop.vouchers {
            voucher.cost = self.price(voucher.kind.info().cost);
        }
        for pack in &mut shop.packs {
            self.price_pack(pack);
        }
        self.state.consumables = consumables;
        self.shop = shop;
        self.pack = pack;
    }

    pub(crate) fn price_offer(&self, offer: &mut Offer) {
        offer.cost = match &mut offer.item {
            Item::Joker(joker) => {
                joker.set_cost(self.inflation, self.discount);
                joker.cost
            }
            Item::Consumable(card) => {
                self.price_consumable(card);
                card.cost
            }
            Item::Card(card) => self.price(1 + card.edition.cost()),
        };
        if offer.couponed {
            offer.cost = 0;
        }
    }

    fn price_pack(&self, pack: &mut PackOffer) {
        let info = pack.kind.info();
        let free = info.set == PackSet::Celestial && self.has_joker(JokerKind::Astronomer);
        pack.cost = if free || pack.couponed {
            0
        } else {
            self.price(info.cost)
        };
    }

    /// `playing_card_joker_effects`: Hologram grows with every new playing card.
    pub(crate) fn playing_cards_added(&mut self, count: usize) {
        for joker in &mut self.state.jokers {
            if joker.kind == JokerKind::Hologram && !joker.debuff {
                joker.x_mult += count as f64 * const { JokerKind::Hologram.number("extra") };
            }
        }
    }

    /// `calculate_reroll_cost`.
    fn update_reroll_cost(&mut self, increase: bool) {
        self.state.free_rerolls = self.state.free_rerolls.max(0);
        if self.state.free_rerolls > 0 {
            self.state.reroll_cost = 0;
            return;
        }
        if increase {
            self.reroll_increase += 1;
        }
        let base = if self.free_start { 0 } else { self.reroll_base };
        self.state.reroll_cost = base + self.reroll_increase;
    }

    // Blind selection --------------------------------------------------------------------------------------------

    fn enter_blind_select(&mut self) {
        self.phase = Phase::Blind;
        let done = |state| matches!(state, BlindState::Defeated | BlindState::Skipped);
        let next = Slot::ALL
            .into_iter()
            .find(|s| !done(self.blinds.states[*s as usize]));
        self.blinds.next = next.unwrap_or(Slot::Boss);
        self.blinds.states[self.blinds.next as usize] = BlindState::Select;
        let ante = self.state.ante;
        if !self.orbital.iter().any(|(a, _)| *a == ante) {
            let hands = Slot::ALL.map(|_| self.random_visible_hand("orbital", None));
            self.orbital.push((ante, hands));
        }
        self.apply_immediate_tags();
        self.open_next_tag();
    }

    /// The tag for skipping this blind.
    pub fn skip_tag(&self, slot: Slot) -> Option<Tag> {
        let kind = *self.blinds.tags.get(slot as usize)?;
        let hands = self
            .orbital
            .iter()
            .find(|(ante, _)| *ante == self.state.ante)?
            .1;
        let hand = (kind == TagKind::Orbital).then_some(hands[slot as usize]);
        Some(Tag { kind, hand })
    }

    /// `add_tag`: Double Tags copy the new tag and are used up.
    pub(crate) fn add_tag(&mut self, tag: Tag) {
        let mut copies = 0;
        if tag.kind != TagKind::Double {
            copies = self.tags.len();
            self.tags.retain(|t| t.kind != TagKind::Double);
            copies -= self.tags.len();
        }
        self.tags.extend(std::iter::repeat_n(tag, 1 + copies));
    }

    pub(crate) fn skip_blind(&mut self) {
        let slot = self.blinds.next;
        let tag = self
            .skip_tag(slot)
            .expect("only small and big blinds are skipped");
        self.state.skips += 1;
        self.add_tag(tag);
        let next = if slot == Slot::Small {
            Slot::Big
        } else {
            Slot::Boss
        };
        self.blinds.states[slot as usize] = BlindState::Skipped;
        self.blinds.states[next as usize] = BlindState::Select;
        self.blinds.next = next;
        self.apply_immediate_tags();
        self.open_next_tag();
    }

    fn apply_immediate_tags(&mut self) {
        let mut i = 0;
        while i < self.tags.len() {
            let tag = self.tags[i];
            let table = tag.kind.info().config;
            let of = |key| number(table, key, 0.0) as i64;
            match tag.kind {
                TagKind::TopUp => {
                    for _ in 0..of("spawn_jokers") {
                        if self.has_joker_room() {
                            let joker = self.create_joker(Rarity::Common, "top", Place::Owned);
                            self.gain_joker(joker);
                        }
                    }
                }
                TagKind::Skip => {
                    self.state.dollars += i64::from(self.state.skips) * of("skip_bonus");
                }
                TagKind::Garbage => {
                    let discards = i64::from(self.state.unused_discards);
                    self.state.dollars += discards * of("dollars_per_discard");
                }
                TagKind::Handy => {
                    let hands = i64::from(self.state.hands_played);
                    self.state.dollars += hands * of("dollars_per_hand");
                }
                TagKind::Economy => {
                    self.state.dollars += self.state.dollars.clamp(0, of("max"));
                }
                TagKind::Orbital => {
                    if let Some(hand) = tag.hand {
                        self.state.hands[hand as usize].level_up(hand, of("levels") as i32);
                    }
                }
                _ => {
                    i += 1;
                    continue;
                }
            }
            self.tags.remove(i);
        }
    }

    /// The first tag that opens a pack or changes the boss.
    fn open_next_tag(&mut self) {
        let is_choice = |tag: &Tag| {
            matches!(
                config(tag.kind.info().config, "type"),
                Some(Cfg::Str("new_blind_choice"))
            )
        };
        while let Some(i) = self.tags.iter().position(is_choice) {
            let pack = match self.tags.remove(i).kind {
                TagKind::Charm => PackKind::ArcanaMega1,
                TagKind::Meteor => PackKind::CelestialMega1,
                TagKind::Ethereal => PackKind::SpectralNormal1,
                TagKind::Standard => PackKind::StandardMega1,
                TagKind::Buffoon => PackKind::BuffoonMega1,
                _ => {
                    self.replace_boss();
                    continue;
                }
            };
            self.open_pack(pack);
            return;
        }
    }

    pub(crate) fn can_reroll_boss(&self) -> bool {
        let vouchers = self.state.vouchers;
        self.state.dollars - self.state.bankrupt_at >= 10
            && (vouchers.has(VoucherKind::Retcon)
                || vouchers.has(VoucherKind::DirectorsCut) && !self.blinds.boss_rerolled)
    }

    pub(crate) fn reroll_boss(&mut self) {
        self.state.dollars -= 10;
        self.replace_boss();
        self.open_next_tag();
    }

    /// `reroll_boss`. Drawing the new boss marks the next blind for selection.
    fn replace_boss(&mut self) {
        self.blinds.boss_rerolled = true;
        self.blinds.kinds[2] = self.next_boss();
        self.blinds.states[self.blinds.next as usize] = BlindState::Select;
    }

    // Start of a round -------------------------------------------------------------------------------------------

    /// `select_blind` and `new_round`.
    pub(crate) fn select_blind(&mut self) {
        let slot = self.blinds.next;
        let state = &mut self.state;
        state.round += 1;
        self.blinds.states[slot as usize] = BlindState::Current;
        state.discards_left = state.discards_per_round.max(0);
        state.hands_left = state.hands_per_round.max(1);
        state.round_hands_played = 0;
        state.round_discards_used = 0;
        self.reroll_increase = 0;
        for hand in &mut state.hands {
            hand.played_this_round = 0;
        }
        let chaos = state
            .jokers
            .iter()
            .filter(|j| j.kind == JokerKind::ChaosTheClown && !j.debuff);
        state.free_rerolls = chaos.count() as i32;
        self.update_reroll_cost(false);

        let kind = self.blinds.kinds[slot as usize];
        self.set_blind(kind);
        let shuffles = kind == BlindKind::AmberAcorn && self.state.jokers.len() > 1;
        let (disables, late) = self.setting_blind(kind, shuffles);
        let key = Key::new("nr").number(self.state.ante);
        self.rng.shuffle(key, &mut self.state.deck, |card| card.id);
        // Disabling The Manacle draws a card. After it more room is filled twice, by itself and by drawing the hand.
        if disables > 0 {
            self.disable_blind();
        }
        self.fill_hand(!late);
        for _ in 1..disables {
            self.disable_blind();
        }
    }

    /// Chips that a blind with multiplier 1 needs in the current ante.
    pub fn blind_chips(&self) -> f64 {
        let scaling = match self.state.stake {
            ..3 => 0,
            3..6 => 1,
            _ => 2,
        };
        let size = if self.state.back == BackKind::Plasma {
            2.0
        } else {
            1.0
        };
        blind_amount(self.state.ante, scaling) * size
    }

    /// Hand size that the next Ectoplasm takes.
    pub fn ectoplasm_cost(&self) -> i32 {
        self.ecto_minus
    }

    /// `Blind:set_blind`.
    fn set_blind(&mut self, kind: BlindKind) {
        let base = self.blind_chips();
        let state = &mut self.state;
        state.blind = Blind {
            kind: Some(kind),
            chips: base * kind.info().mult,
            prepped: kind != BlindKind::TheFish,
            ..Blind::NONE
        };
        match kind {
            BlindKind::TheWater => {
                state.blind.discards_sub = std::mem::take(&mut state.discards_left);
            }
            BlindKind::TheNeedle => {
                state.blind.hands_sub = state.hands_per_round - 1;
                state.hands_left -= state.blind.hands_sub;
            }
            BlindKind::TheManacle => state.hand_size -= 1,
            BlindKind::AmberAcorn => state.jokers.iter_mut().for_each(|j| j.face_down = true),
            _ => {}
        }
        self.refresh_debuffs();
        self.release_joker_debuffs();
    }

    /// `Blind:debuff_card` for jokers: everything except Crimson Heart ends the debuff.
    fn release_joker_debuffs(&mut self) {
        if !self.state.blind.is_active(BlindKind::CrimsonHeart) {
            for i in 0..self.state.jokers.len() {
                self.set_joker_debuff(i, false);
            }
        }
    }

    /// `Blind:disable`, for a boss. Two Chicots do this twice, which gives back twice as much.
    pub(crate) fn disable_blind(&mut self) {
        let blind = &mut self.state.blind;
        let Some(kind) = blind.kind.filter(|k| k.info().boss.is_some()) else {
            return;
        };
        blind.disabled = true;
        self.state
            .jokers
            .iter_mut()
            .for_each(|j| j.face_down = false);
        match kind {
            BlindKind::TheWater => self.state.discards_left += blind.discards_sub,
            BlindKind::TheNeedle => self.state.hands_left += blind.hands_sub,
            BlindKind::TheWall => blind.chips /= 2.0,
            BlindKind::VioletVessel => blind.chips /= 3.0,
            BlindKind::TheWheel | BlindKind::TheHouse | BlindKind::TheMark | BlindKind::TheFish => {
                self.state.hand.iter_mut().for_each(|c| c.face_down = false);
            }
            BlindKind::CeruleanBell => {
                self.state
                    .hand
                    .iter_mut()
                    .for_each(|c| c.forced_selection = false);
            }
            BlindKind::TheManacle => {
                self.change_hand_size(1);
                self.draw_cards(1);
            }
            _ => {}
        }
        self.refresh_debuffs();
        self.release_joker_debuffs();
    }

    /// Ends the round when disabling the boss made the chips enough.
    pub(crate) fn check_disabled_blind(&mut self) {
        let blind = &self.state.blind;
        if self.phase == Phase::Hand && blind.disabled && self.state.chips >= blind.chips {
            self.end_round();
        }
    }

    /// Jokers with `context.setting_blind`. Some act at once, others queue an event, and some events queue another
    /// one that runs after the blind is set up.
    /// Returns how often the boss gets disabled once the deck is shuffled, and whether messages of other jokers delay
    /// that until the hand is being drawn.
    fn setting_blind(&mut self, kind: BlindKind, shuffles: bool) -> (usize, bool) {
        use JokerKind::*;
        enum Event {
            Slice(usize, usize),
            Jokers(i32),
            Stone,
            Burglar,
            Tarot,
        }
        let is_boss = kind.info().boss.is_some();
        let mut events = Vec::new();
        let (mut disables, mut late) = (0, false);
        let mut sliced = 0u64;
        let mut joker_room = self.state.joker_slots - self.state.jokers.len() as i32;
        let mut consumable_room = self.state.consumable_slots - self.state.consumables.len() as i32;
        for i in 0..self.state.jokers.len() {
            let Some(Act { kind, at }) = resolve(&self.state.jokers, i) else {
                continue;
            };
            if sliced & (1 << i | 1 << at) != 0 {
                continue;
            }
            match kind {
                Chicot if at == i && is_boss => {
                    if disables == 0 {
                        late = events
                            .iter()
                            .any(|e| matches!(e, Event::Burglar | Event::Tarot));
                    }
                    disables += 1;
                }
                Madness if at == i && !is_boss => {
                    self.state.jokers[i].x_mult += const { Madness.number("extra") };
                    let victims = self
                        .jokers_by_id(|j, joker| j != i && !joker.eternal && sliced & 1 << j == 0);
                    if !victims.is_empty() {
                        let victim = victims[self.rng.index(Key::new("madness"), victims.len())];
                        sliced |= 1 << victim;
                    }
                }
                Burglar => events.push(Event::Burglar),
                RiffRaff if joker_room > 0 => {
                    let count = joker_room.min(2);
                    joker_room -= count;
                    events.push(Event::Jokers(count));
                }
                Cartomancer if consumable_room > 0 => {
                    consumable_room -= 1;
                    events.push(Event::Tarot);
                }
                CeremonialDagger if at == i => {
                    let next = self.state.jokers.get(i + 1);
                    if next.is_some_and(|j| !j.eternal) && sliced & 1 << (i + 1) == 0 {
                        sliced |= 1 << (i + 1);
                        joker_room += 1;
                        events.push(Event::Slice(i, i + 1));
                    }
                }
                MarbleJoker => {
                    self.playing_cards_added(1);
                    events.push(Event::Stone);
                }
                _ => {}
            }
        }
        for event in &events {
            match *event {
                Event::Slice(i, victim) => {
                    let cost = self.state.jokers[victim].sell_cost;
                    self.state.jokers[i].mult += f64::from(cost * 2);
                }
                Event::Jokers(count) => {
                    for _ in 0..count {
                        let joker = self.create_joker(Rarity::Common, "rif", Place::Owned);
                        self.gain_joker(joker);
                    }
                }
                Event::Stone => {
                    let front = self.random_front(Key::new("marb_fr"));
                    let card = self.new_card(front, Enhancement::Stone);
                    self.state.deck.push(card);
                }
                Event::Burglar => {
                    self.state.discards_left = 0;
                    self.state.hands_left += const { Burglar.number("extra") as i32 };
                }
                Event::Tarot => {}
            }
        }
        self.lose_jokers(sliced);
        if shuffles {
            for _ in 0..3 {
                self.rng
                    .shuffle(Key::new("aajk"), &mut self.state.jokers, |joker| joker.id);
            }
        }
        for event in events {
            if let Event::Tarot = event {
                let card = self.create_consumable(ConsumableSet::Tarot, "car", false);
                self.add_consumable(card);
            }
        }
        (disables, late)
    }

    /// Positions of the jokers that fit, in order of creation, as `pseudorandom_element` sees them.
    pub(crate) fn jokers_by_id(&self, fits: impl Fn(usize, &Joker) -> bool) -> Vec<usize> {
        let jokers = &self.state.jokers;
        let mut found: Vec<usize> = (0..jokers.len()).filter(|&i| fits(i, &jokers[i])).collect();
        found.sort_unstable_by_key(|&i| jokers[i].id);
        found
    }

    // Drawing ----------------------------------------------------------------------------------------------------

    /// `CardArea:change_size` of the hand: more room is filled at once during a round, but not by consumables.
    pub(crate) fn change_hand_size(&mut self, delta: i32) {
        self.state.hand_size += delta;
        if delta > 0
            && self.state.hand_size > 1
            && self.phase == Phase::Hand
            && !self.using
            && !self.state.hand.is_empty()
        {
            self.draw_cards(delta as usize);
        }
    }

    /// Draws cards and sorts the hand.
    fn draw_cards(&mut self, count: usize) {
        let state = &mut self.state;
        let blind = state.blind;
        let hides = blind.kind.filter(|_| !blind.disabled);
        let rules = Rules::new(state);
        let mut drawn = false;
        for _ in 0..count {
            let Some(mut card) = state.deck.pop() else {
                break;
            };
            card.face_down = match hides {
                Some(BlindKind::TheWheel) => {
                    self.rng.unit(Key::new("wheel")) < state.probability / 7.0
                }
                Some(BlindKind::TheHouse) => {
                    state.round_hands_played == 0 && state.round_discards_used == 0
                }
                Some(BlindKind::TheMark) => card.is_face_base(rules),
                Some(BlindKind::TheFish) => blind.prepped,
                _ => false,
            };
            state.hand.push(card);
            drawn = true;
        }
        if drawn {
            self.sort_hand();
        }
    }

    /// `CardArea:sort`: by rank, then by suit, then the older card first. Stone cards go to the right.
    pub(crate) fn sort_hand(&mut self) {
        let nominal = |card: &Card| {
            let suit = |suit| match suit {
                Suit::Diamonds => 0.01,
                Suit::Clubs => 0.02,
                Suit::Hearts => 0.03,
                Suit::Spades => 0.04,
            };
            let face = f64::from(card.rank.saturating_sub(10)) * 0.1;
            let factor = if card.enhancement == Enhancement::Stone {
                -1000.0
            } else {
                1.0
            };
            let original = suit(card.original_suit) * 0.1 * 0.0001;
            f64::from(card.nominal()) + face + (suit(card.suit) + original) * factor
        };
        let order = |a: &Card, b: &Card| {
            // Sums in another order may differ in the last bits.
            let by_nominal = nominal(b) - nominal(a);
            if by_nominal.abs() < 1e-9 {
                a.id.cmp(&b.id)
            } else {
                by_nominal.total_cmp(&0.0)
            }
        };
        self.state.hand.sort_by(order);
    }

    /// `DRAW_TO_HAND`: fills the hand, then the first hand of a round wakes some jokers and the boss acts.
    pub(crate) fn draw_to_hand(&mut self) {
        self.fill_hand(true);
    }

    fn fill_hand(&mut self, juggle_draws: bool) {
        let mut juggled = 0;
        while let Some(i) = self.tags.iter().position(|t| t.kind == TagKind::Juggle) {
            self.tags.remove(i);
            let size = const { number(TagKind::Juggle.info().config, "h_size", 0.0) as i32 };
            self.juggled += size;
            self.state.hand_size += size;
            if juggle_draws && !self.state.hand.is_empty() && self.state.hand_size > 1 {
                juggled += size;
            }
        }
        if self.state.hand_size <= 0 && self.state.hand.is_empty() {
            self.phase = Phase::Over;
            return;
        }
        let started = self.state.round_hands_played > 0 || self.state.round_discards_used > 0;
        let count = if self.state.blind.is_active(BlindKind::TheSerpent) && started {
            3
        } else {
            (self.state.hand_size.max(0) - self.state.hand.len() as i32).max(0)
        };
        self.draw_cards((count + juggled) as usize);
        if !started {
            self.first_hand_drawn();
        }
        self.phase = Phase::Hand;
        self.drawn_to_hand();
        self.check_empty();
    }

    /// Without any cards left, the round ends.
    pub(crate) fn check_empty(&mut self) {
        if self.phase == Phase::Hand && self.state.hand.is_empty() && self.state.deck.is_empty() {
            self.end_round();
        }
    }

    /// Certificate.
    fn first_hand_drawn(&mut self) {
        for i in 0..self.state.jokers.len() {
            let act = resolve(&self.state.jokers, i);
            if act.is_some_and(|a| a.kind == JokerKind::Certificate) {
                self.playing_cards_added(1);
                let front = self.random_front(Key::new("cert_fr"));
                let mut card = self.new_card(front, Enhancement::None);
                card.seal = self.random_seal(Key::new("certsl"));
                card.debuff = self.state.blind.debuffs(&card, Rules::new(&self.state));
                self.state.hand.push(card);
                self.sort_hand();
            }
        }
    }

    /// `Blind:drawn_to_hand`.
    fn drawn_to_hand(&mut self) {
        let prepped = std::mem::take(&mut self.state.blind.prepped);
        if self.state.blind.is_active(BlindKind::CeruleanBell) {
            let hand = &mut self.state.hand;
            if !hand.is_empty() && !hand.iter().any(|c| c.forced_selection) {
                let mut order: Vec<usize> = (0..hand.len()).collect();
                order.sort_unstable_by_key(|&i| hand[i].id);
                let i = self.rng.index(Key::new("cerulean_bell"), order.len());
                hand[order[i]].forced_selection = true;
            }
        }
        if prepped && self.state.blind.is_active(BlindKind::CrimsonHeart) {
            let few = self.state.jokers.len() < 2;
            let able = self.jokers_by_id(|_, joker| !joker.debuff || few);
            for i in 0..self.state.jokers.len() {
                self.set_joker_debuff(i, false);
            }
            if !able.is_empty() {
                let i = able[self.rng.index(Key::new("crimson_heart"), able.len())];
                self.set_joker_debuff(i, true);
            }
        }
    }

    // Playing and discarding ---------------------------------------------------------------------------------------

    /// Plays the cards of the hand with a set bit.
    pub(crate) fn play(&mut self, mut chosen: u64) {
        for card in &mut self.state.hand {
            card.forced_selection = false;
        }
        let mut late_dollars = 0;
        if self.state.blind.is_active(BlindKind::TheHook) {
            let hand = &self.state.hand;
            let mut held: Vec<usize> = (0..hand.len()).filter(|i| chosen & 1 << i == 0).collect();
            held.sort_unstable_by_key(|&i| hand[i].id);
            let mut hooked = 0u64;
            for _ in 0..held.len().min(2) {
                let i = self.rng.index(Key::new("hook"), held.len());
                hooked |= 1 << held.remove(i);
            }
            if hooked != 0 {
                late_dollars = self.discard_cards(hooked, true);
                // Close the gaps that the discarded cards left.
                let kept = (0..64).filter(|i| hooked & 1 << i == 0);
                chosen = kept
                    .enumerate()
                    .fold(0, |m, (to, from)| m | (chosen >> from & 1) << to);
            }
        }
        let mut cards = [0; 5];
        let mut n = 0;
        while chosen != 0 {
            cards[n] = chosen.trailing_zeros() as usize;
            chosen &= chosen - 1;
            n += 1;
        }
        let played = self.state.play_hand(&cards[..n], &mut self.rng);
        self.state.dollars += late_dollars;
        for created in &played.created {
            let card = self.create_consumable(created.set, created.key, false);
            self.add_consumable(card);
        }
        for &kind in &played.eaten {
            self.release_joker(kind);
        }
        if !played.eaten.is_empty() || played.destroyed.iter().any(|c| c.in_deck) {
            self.refresh_debuffs();
        }
        if self.state.chips >= self.state.blind.chips || self.state.hands_left < 1 {
            self.end_round();
        } else {
            self.draw_to_hand();
        }
    }

    pub(crate) fn discard(&mut self, chosen: u64) {
        let late_dollars = self.discard_cards(chosen, false);
        self.state.dollars += late_dollars;
        self.state.discards_left -= 1;
        self.state.round_discards_used += 1;
        self.draw_to_hand();
    }

    /// `discard_cards_from_highlighted`. Returns the dollars of Faceless Joker, which arrive only after scoring when
    /// The Hook discards.
    fn discard_cards(&mut self, chosen: u64, hook: bool) -> i64 {
        use JokerKind::*;
        let rules = Rules::new(&self.state);
        for card in &mut self.state.hand {
            card.forced_selection = false;
        }
        let first = self.state.round_discards_used == 0;
        let mut cards: Vec<Card> = Vec::with_capacity(5);
        let mut at = 0;
        self.state.hand.retain(|card| {
            let taken = chosen >> at & 1 != 0;
            at += 1;
            if taken {
                cards.push(*card);
            }
            !taken
        });
        let jokers = self.state.jokers.len();
        if first && !hook {
            let hand = poker_hand(&cards, rules).hand;
            for i in 0..jokers {
                if resolve(&self.state.jokers, i).is_some_and(|a| a.kind == BurntJoker) {
                    self.state.hands[hand as usize].level_up(hand, 1);
                }
            }
        }
        let (mut late_dollars, mut tarots, mut eaten, mut destroyed) = (0, 0, 0u64, 0u8);
        let mut room = self.state.consumable_slots - self.state.consumables.len() as i32;
        let faces = cards.iter().filter(|c| c.is_face(rules)).count();
        for (n, card) in cards.iter().enumerate() {
            if card.seal == Seal::Purple && !card.debuff && room > 0 {
                room -= 1;
                tarots += 1;
            }
            let last = n + 1 == cards.len();
            for i in 0..jokers {
                let Some(Act { kind, at }) = resolve(&self.state.jokers, i) else {
                    continue;
                };
                let joker = &mut self.state.jokers[at];
                match kind {
                    MailInRebate if !card.debuff && card.rank_id() == self.state.mail => {
                        self.state.dollars += const { MailInRebate.number("extra") as i64 };
                    }
                    FacelessJoker if last && faces >= 3 => {
                        late_dollars += const { FacelessJoker.number("extra.dollars") as i64 };
                    }
                    _ if at != i => {}
                    Ramen => {
                        let step = const { Ramen.number("extra") };
                        if joker.x_mult - step <= 1.0 {
                            eaten |= 1 << i;
                        } else {
                            joker.x_mult -= step;
                        }
                    }
                    Yorick => {
                        if joker.counter <= 1 {
                            joker.counter = const { Yorick.number("extra.discards") as i32 };
                            joker.x_mult += const { Yorick.number("extra.xmult") };
                        } else {
                            joker.counter -= 1;
                        }
                    }
                    TradingCard if first && cards.len() == 1 => {
                        self.state.dollars += const { TradingCard.number("extra") as i64 };
                        destroyed |= 1 << n;
                    }
                    Castle if card.is_suit(self.state.castle, rules) => {
                        joker.chips += const { Castle.number("extra.chip_mod") };
                    }
                    HitTheRoad if !card.debuff && card.rank_id() == 11 => {
                        joker.x_mult += const { HitTheRoad.number("extra") };
                    }
                    GreenJoker if last => {
                        let step = const { GreenJoker.number("extra.discard_sub") };
                        joker.mult = (joker.mult - step).max(0.0);
                    }
                    _ => {}
                }
            }
        }
        let is_destroyed = |n: usize| destroyed >> n & 1 != 0;
        let gone: Vec<Card> = (0..cards.len())
            .filter(|&n| is_destroyed(n))
            .map(|n| cards[n])
            .collect();
        if !gone.is_empty() {
            self.cards_destroyed(&gone, rules, true);
        }
        let kept = cards.iter().enumerate().filter(|(n, _)| !is_destroyed(*n));
        self.state.discard.extend(kept.map(|(_, card)| *card));
        for _ in 0..tarots {
            let card = self.create_consumable(ConsumableSet::Tarot, "8ba", false);
            self.add_consumable(card);
        }
        if gone.iter().any(|c| c.in_deck) {
            self.refresh_debuffs();
        }
        self.lose_jokers(eaten);
        late_dollars
    }

    /// `context.remove_playing_cards`: Caino, and Glass Joker for cards that are already marked as shattered.
    pub(crate) fn cards_destroyed(&mut self, cards: &[Card], rules: Rules, shattered: bool) {
        let faces = cards.iter().filter(|c| c.is_face(rules)).count() as f64;
        let glass = cards
            .iter()
            .filter(|c| c.enhancement == Enhancement::Glass)
            .count() as f64;
        for joker in self.state.jokers.iter_mut().filter(|j| !j.debuff) {
            match joker.kind {
                JokerKind::Caino => {
                    joker.x_mult += faces * const { JokerKind::Caino.number("extra") };
                }
                JokerKind::GlassJoker if shattered => {
                    joker.x_mult += const { JokerKind::GlassJoker.number("extra") } * glass;
                }
                _ => {}
            }
        }
    }

    // End of a round -----------------------------------------------------------------------------------------------

    /// `end_round` and `evaluate_round`.
    fn end_round(&mut self) {
        let info = self.state.blind.kind.expect("a round has a blind").info();
        let is_boss = info.boss.is_some();
        let beaten = self.state.chips >= self.state.blind.chips;
        // Counted before a perished Drunkard takes its discard back.
        let unused = self.state.discards_left.max(0) as u32;
        if !self.end_of_round_jokers(is_boss, !beaten) {
            self.phase = Phase::Over;
            return;
        }
        if is_boss && self.state.ante == WIN_ANTE {
            self.won = true;
        }
        let state = &mut self.state;
        state.unused_discards += unused;
        if is_boss {
            // The loop of the game does not remember the order of the hand it found, so the last one wins ties.
            let played = |hand: Hand| state.hands[hand as usize].played;
            let most = self.hand_order.into_iter().max_by_key(|hand| played(*hand));
            state.most_played = most.expect("there are hands");
        }
        self.end_of_round_cards();

        let state = &mut self.state;
        state.discard.append(&mut state.hand);
        if is_boss {
            state.ante += 1;
        }
        // The pile goes under the deck card by card and keeps its order.
        state.discard.append(&mut state.deck);
        std::mem::swap(&mut state.discard, &mut state.deck);
        for card in &mut state.deck {
            card.forced_selection = false;
            card.face_down = false;
            card.played_this_ante &= !is_boss;
        }
        self.blinds.states[self.blinds.next as usize] = BlindState::Defeated;
        if is_boss {
            self.voucher = Some(self.next_voucher(false));
        }
        self.state.hand_size -= std::mem::take(&mut self.juggled);
        if std::mem::take(&mut self.free_start) {
            self.update_reroll_cost(false);
        }
        self.reset_targets(false);
        self.phase = Phase::CashOut;
        self.evaluate_round(if beaten { info.dollars } else { 0 }, is_boss);
    }

    /// `context.end_of_round` of the jokers, their rent and their expiry. Returns whether the run goes on.
    fn end_of_round_jokers(&mut self, is_boss: bool, mut game_over: bool) -> bool {
        use JokerKind::*;
        let mut eaten = 0u64;
        for i in 0..self.state.jokers.len() {
            let joker = &mut self.state.jokers[i];
            if !joker.debuff {
                match joker.kind {
                    Campfire if is_boss => joker.x_mult = 1.0,
                    HitTheRoad => joker.x_mult = 1.0,
                    Rocket if is_boss => {
                        joker.counter += const { Rocket.number("extra.increase") as i32 };
                    }
                    TurtleBean => {
                        if joker.counter <= 1 {
                            eaten |= 1 << i;
                        } else {
                            joker.counter -= 1;
                            self.state.hand_size -= 1;
                        }
                    }
                    InvisibleJoker => joker.counter += 1,
                    Popcorn => {
                        let step = const { Popcorn.number("extra") };
                        if joker.mult - step <= 0.0 {
                            eaten |= 1 << i;
                        } else {
                            joker.mult -= step;
                        }
                    }
                    ToDoList => {
                        let current = joker.hand;
                        let hand = self.random_visible_hand("to_do", current);
                        self.state.jokers[i].hand = Some(hand);
                    }
                    Egg => {
                        joker.extra_value += const { Egg.number("extra") as i32 };
                        joker.set_cost(self.inflation, self.discount);
                    }
                    GiftCard => self.raise_values(),
                    GrosMichel | Cavendish => {
                        let (key, odds) = if joker.kind == GrosMichel {
                            ("gros_michel", const { GrosMichel.number("extra.odds") })
                        } else {
                            ("cavendish", const { Cavendish.number("extra.odds") })
                        };
                        if self.rng.unit(Key::new(key)) < self.state.probability / odds {
                            eaten |= 1 << i;
                            self.state.gros_michel_extinct |= key == "gros_michel";
                        }
                    }
                    MrBones if game_over && self.state.chips / self.state.blind.chips >= 0.25 => {
                        eaten |= 1 << i;
                        game_over = false;
                    }
                    _ => {}
                }
            }
            let joker = &mut self.state.jokers[i];
            if joker.rental {
                self.state.dollars -= 3;
            }
            if joker.perishable && joker.perish_tally > 0 {
                joker.perish_tally -= 1;
                if joker.perish_tally == 0 {
                    self.set_joker_debuff(i, true);
                }
            }
        }
        if !game_over {
            self.lose_jokers(eaten);
        }
        !game_over
    }

    /// Gift Card.
    fn raise_values(&mut self) {
        let step = const { JokerKind::GiftCard.number("extra") as i32 };
        for joker in &mut self.state.jokers {
            joker.extra_value += step;
            joker.set_cost(self.inflation, self.discount);
        }
        for i in 0..self.state.consumables.len() {
            let mut card = self.state.consumables[i];
            card.extra_value += step;
            self.price_consumable(&mut card);
            self.state.consumables[i] = card;
        }
    }

    /// Gold cards and blue seals of the cards still held.
    fn end_of_round_cards(&mut self) {
        let mimes = (0..self.state.jokers.len())
            .filter(|&i| {
                resolve(&self.state.jokers, i).is_some_and(|act| act.kind == JokerKind::Mime)
            })
            .count();
        let mut room = self.state.consumable_slots - self.state.consumables.len() as i32;
        let mut planets = 0;
        for i in 0..self.state.hand.len() {
            let card = self.state.hand[i];
            if card.debuff {
                continue;
            }
            let mut left = 1;
            let mut first = true;
            while left > 0 {
                left -= 1;
                let mut any = false;
                if card.enhancement == Enhancement::Gold {
                    self.state.dollars += 3;
                    any = true;
                }
                if card.seal == Seal::Blue && room > 0 {
                    room -= 1;
                    planets += 1;
                    any = true;
                }
                if std::mem::take(&mut first) && any {
                    left += usize::from(card.seal == Seal::Red) + mimes;
                }
            }
        }
        if let Some(hand) = self.state.last_hand {
            for _ in 0..planets {
                self.gain_consumable(ConsumableKind::planet_for(hand));
            }
        }
    }

    /// `evaluate_round`: adds up the payout, then the blind is gone.
    fn evaluate_round(&mut self, blind_dollars: i32, is_boss: bool) {
        use JokerKind::*;
        let skipped_reward =
            self.state.stake >= 2 && self.state.blind.kind == Some(BlindKind::SmallBlind);
        let mut dollars = if skipped_reward {
            0
        } else {
            i64::from(blind_dollars)
        };
        let deck = self.state.back.info().config;
        let of_deck = |key, default| number(deck, key, default) as i64;
        dollars += i64::from(self.state.hands_left.max(0)) * of_deck("extra_hand_bonus", 1.0);
        dollars += i64::from(self.state.discards_left.max(0)) * of_deck("extra_discard_bonus", 0.0);

        let nines = || {
            self.state
                .playing_cards()
                .filter(|c| c.rank_id() == 9)
                .count() as i64
        };
        for joker in self.state.jokers.iter().filter(|j| !j.debuff) {
            dollars += match joker.kind {
                GoldenJoker => const { GoldenJoker.number("extra") as i64 },
                Cloud9 => nines() * const { Cloud9.number("extra") as i64 },
                Rocket => i64::from(joker.counter),
                Satellite => i64::from(self.planets_used.count_ones()),
                DelayedGratification if self.state.round_discards_used == 0 => {
                    let step = const { DelayedGratification.number("extra") as i64 };
                    i64::from(self.state.discards_left.max(0)) * step
                }
                _ => 0,
            };
        }
        if is_boss {
            if self.state.back == BackKind::Anaglyph {
                self.add_tag(Tag {
                    kind: TagKind::Double,
                    hand: None,
                });
            }
            let before = self.tags.len();
            self.tags.retain(|tag| tag.kind != TagKind::Investment);
            dollars += 25 * (before - self.tags.len()) as i64;
        }
        if self.state.dollars >= 5 && config(deck, "no_interest").is_none() {
            let steps = (self.state.dollars / 5).min(self.state.interest_cap / 5);
            dollars += self.state.interest_amount * steps;
        }
        self.payout = dollars;

        // `Blind:defeat`.
        if self.state.blind.is_active(BlindKind::TheManacle) {
            self.state.hand_size += 1;
        }
        self.state
            .jokers
            .iter_mut()
            .for_each(|j| j.face_down = false);
        self.state.blind = Blind::NONE;
        self.refresh_debuffs();
        self.release_joker_debuffs();
    }

    pub(crate) fn cash_out(&mut self) {
        let key = Key::new("cashout").number(self.state.ante);
        self.rng.shuffle(key, &mut self.state.deck, |card| card.id);
        self.state.dollars += std::mem::take(&mut self.payout);
        self.state.discards_left = self.state.discards_per_round.max(0);
        self.state.hands_left = self.state.hands_per_round.max(1);
        self.state.chips = 0.0;
        if self.blinds.states[Slot::Boss as usize] == BlindState::Defeated {
            self.blinds.tags = [self.next_tag(), self.next_tag()];
            self.blinds.states = [BlindState::Upcoming; 3];
            self.blinds.next = Slot::Small;
            self.blinds.kinds[2] = self.next_boss();
            self.blinds.boss_rerolled = false;
        }
        self.enter_shop();
    }

    // Shop ---------------------------------------------------------------------------------------------------------

    fn take_tag(&mut self, kind: TagKind) -> bool {
        let found = self.tags.iter().position(|t| t.kind == kind);
        found.map(|i| self.tags.remove(i)).is_some()
    }

    fn enter_shop(&mut self) {
        self.phase = Phase::Shop;
        if self.take_tag(TagKind::D6) {
            self.free_start = true;
            self.update_reroll_cost(false);
        }
        self.fill_shop();
        if let Some(kind) = self.voucher {
            self.offer_voucher(kind);
        }
        for _ in 0..2 {
            let kind = self.next_pack();
            let mut pack = PackOffer {
                kind,
                cost: 0,
                couponed: false,
            };
            self.price_pack(&mut pack);
            self.shop.packs.push(pack);
        }
        while self.take_tag(TagKind::Voucher) {
            let kind = self.next_voucher(true);
            self.offer_voucher(kind);
        }
        if self.take_tag(TagKind::Coupon) {
            for offer in &mut self.shop.items {
                (offer.couponed, offer.cost) = (true, 0);
            }
            for pack in &mut self.shop.packs {
                (pack.couponed, pack.cost) = (true, 0);
            }
        }
    }

    fn offer_voucher(&mut self, kind: VoucherKind) {
        let cost = self.price(kind.info().cost);
        self.shop.vouchers.push(VoucherOffer { kind, cost });
    }

    /// Fills the free places for jokers and other cards. Tags for editions look at the new cards at the end, except
    /// for the joker of an Uncommon or Rare Tag, which they see at once.
    fn fill_shop(&mut self) {
        let start = self.shop.items.len();
        let mut from_tag = 0u32;
        for i in start..self.shop_size {
            let mut offer = match self.create_tag_joker() {
                Some(joker) => {
                    let mut offer = Offer::new(Item::Joker(joker), 0);
                    offer.couponed = true;
                    from_tag |= 1 << i;
                    self.apply_edition_tag(&mut offer);
                    offer
                }
                None => self.create_shop_item(),
            };
            self.price_offer(&mut offer);
            self.shop.items.push(offer);
        }
        for i in start..self.shop.items.len() {
            if from_tag & 1 << i == 0 {
                let mut offer = self.shop.items[i];
                self.apply_edition_tag(&mut offer);
                self.shop.items[i] = offer;
            }
        }
    }

    /// Uncommon and Rare Tags.
    fn create_tag_joker(&mut self) -> Option<Joker> {
        let is_joker = |tag: &Tag| matches!(tag.kind, TagKind::Uncommon | TagKind::Rare);
        while let Some(i) = self.tags.iter().position(is_joker) {
            if self.tags.remove(i).kind == TagKind::Uncommon {
                return Some(self.create_joker(Rarity::Uncommon, "uta", Place::Shop));
            }
            // A Rare Tag fails when all rare jokers are owned.
            let owned = |kind: &&JokerKind| {
                kind.info().rarity == 3 && self.state.jokers.iter().any(|j| j.kind == **kind)
            };
            if JokerKind::ALL.iter().filter(owned).count() < 20 {
                return Some(self.create_joker(Rarity::Rare, "rta", Place::Shop));
            }
        }
        None
    }

    /// Foil, Holographic, Polychrome and Negative Tags: the first one goes to a joker without an edition.
    fn apply_edition_tag(&mut self, offer: &mut Offer) {
        let edition_of = |kind| match kind {
            TagKind::Foil => Edition::Foil,
            TagKind::Holographic => Edition::Holographic,
            TagKind::Polychrome => Edition::Polychrome,
            TagKind::Negative => Edition::Negative,
            _ => Edition::None,
        };
        let Item::Joker(joker) = &mut offer.item else {
            return;
        };
        if joker.edition != Edition::None {
            return;
        }
        if let Some(i) = self
            .tags
            .iter()
            .position(|t| edition_of(t.kind) != Edition::None)
        {
            joker.edition = edition_of(self.tags.remove(i).kind);
            offer.couponed = true;
            self.price_offer(offer);
        }
    }

    pub(crate) fn reroll_shop(&mut self) {
        self.state.dollars -= i64::from(self.state.reroll_cost);
        let free = self.state.free_rerolls > 0;
        self.state.free_rerolls = (self.state.free_rerolls - 1).max(0);
        self.update_reroll_cost(!free);
        let old = std::mem::take(&mut self.shop.items);
        self.release_offers(old);
        self.fill_shop();
        for joker in &mut self.state.jokers {
            if joker.kind == JokerKind::FlashCard && !joker.debuff {
                joker.mult += const { JokerKind::FlashCard.number("extra") };
            }
        }
    }

    pub(crate) fn buy(&mut self, i: usize) {
        let offer = self.shop.items.remove(i);
        match offer.item {
            Item::Joker(mut joker) => {
                joker.cost = offer.cost;
                self.gain_joker(joker);
            }
            Item::Consumable(card) => {
                self.add_consumable(Consumable {
                    cost: offer.cost,
                    ..card
                });
            }
            Item::Card(card) => self.gain_card(card),
        }
        self.state.dollars -= i64::from(offer.cost);
    }

    /// A playing card goes on the bottom of the deck.
    pub(crate) fn gain_card(&mut self, mut card: Card) {
        card.in_deck = true;
        self.playing_cards_added(1);
        self.state.deck.insert(0, card);
    }

    pub(crate) fn redeem(&mut self, i: usize) {
        let offer = self.shop.vouchers.remove(i);
        self.state.dollars -= i64::from(offer.cost);
        self.voucher = None;
        self.apply_voucher(offer.kind);
    }

    /// `Card:apply_to_run`.
    pub(crate) fn apply_voucher(&mut self, kind: VoucherKind) {
        use VoucherKind::*;
        self.state.vouchers.insert(kind);
        let extra = number(kind.info().config, "extra", 0.0);
        let whole = extra as i32;
        match kind {
            Overstock | OverstockPlus => {
                self.shop_size += 1;
                if self.phase == Phase::Shop {
                    self.fill_shop();
                }
            }
            TarotMerchant | TarotTycoon => self.rates.tarot = 4.0 * extra,
            PlanetMerchant | PlanetTycoon => self.rates.planet = 4.0 * extra,
            Hone | GlowUp => self.edition_rate = extra,
            MagicTrick | Illusion => self.rates.playing_card = extra,
            CrystalBall => self.state.consumable_slots += 1,
            ClearanceSale | Liquidation => {
                self.discount = whole;
                self.update_prices();
            }
            RerollSurplus | RerollGlut => {
                self.reroll_base -= whole;
                self.state.reroll_cost = (self.state.reroll_cost - whole).max(0);
            }
            SeedMoney | MoneyTree => self.state.interest_cap = i64::from(whole),
            Grabber | NachoTong => {
                self.state.hands_per_round += whole;
                self.state.hands_left += whole;
            }
            PaintBrush | Palette => self.state.hand_size += 1,
            Wasteful | Recyclomancy => {
                self.state.discards_per_round += whole;
                self.state.discards_left += whole;
            }
            Antimatter => self.state.joker_slots += 1,
            Hieroglyph => {
                self.state.ante -= whole;
                self.state.hands_per_round -= whole;
                self.state.hands_left -= whole;
            }
            Petroglyph => {
                self.state.ante -= whole;
                self.state.discards_per_round -= whole;
                self.state.discards_left = (self.state.discards_left - whole).max(0);
            }
            Telescope | Observatory | OmenGlobe | Blank | DirectorsCut | Retcon => {}
        }
    }

    pub(crate) fn leave_shop(&mut self) {
        for i in 0..self.state.jokers.len() {
            let act = resolve(&self.state.jokers, i);
            if act.is_some_and(|a| a.kind == JokerKind::Perkeo)
                && !self.state.consumables.is_empty()
            {
                let mut order: Vec<usize> = (0..self.state.consumables.len()).collect();
                order.sort_unstable_by_key(|&i| self.state.consumables[i].id);
                let picked = order[self.rng.index(Key::new("perkeo"), order.len())];
                let id = self.new_id();
                let original = self.state.consumables[picked];
                let mut copy = Consumable {
                    id,
                    negative: true,
                    ..original
                };
                self.price_consumable(&mut copy);
                self.add_consumable(copy);
            }
        }
        let shop = std::mem::take(&mut self.shop);
        self.release_offers(shop.items);
        self.enter_blind_select();
    }

    // Packs --------------------------------------------------------------------------------------------------------

    pub(crate) fn buy_pack(&mut self, i: usize) {
        let offer = self.shop.packs.remove(i);
        self.state.dollars -= i64::from(offer.cost);
        self.open_pack(offer.kind);
    }

    /// `Card:open`. Hallucination decides at once, but its cards come after those of the pack.
    fn open_pack(&mut self, kind: PackKind) {
        let room = self.state.consumable_slots - self.state.consumables.len() as i32;
        let mut tarots = 0;
        for i in 0..self.state.jokers.len() {
            let act = resolve(&self.state.jokers, i);
            if act.is_some_and(|a| a.kind == JokerKind::Hallucination) && tarots < room {
                let odds = const { JokerKind::Hallucination.number("extra") };
                let key = Key::new("halu").number(self.state.ante);
                if self.rng.unit(key) < self.state.probability / odds {
                    tarots += 1;
                }
            }
        }
        let info = kind.info();
        let mut cards = Vec::with_capacity(usize::from(info.size));
        for i in 0..info.size {
            cards.push(self.create_pack_card(info.set, i == 0));
        }
        for _ in 0..tarots {
            let card = self.create_consumable(ConsumableSet::Tarot, "hal", false);
            self.add_consumable(card);
        }
        let from = self.phase;
        self.phase = Phase::Pack;
        self.pack = Some(Pack {
            kind,
            cards,
            choices: info.choose,
            from,
        });
        if matches!(info.set, PackSet::Arcana | PackSet::Spectral) {
            let count = self.state.hand_size.max(0) as usize;
            self.draw_cards(count.saturating_sub(self.state.hand.len()));
        }
    }

    /// One card was chosen.
    pub(crate) fn pack_card_taken(&mut self) {
        let pack = self.pack.as_mut().expect("an open pack");
        if pack.choices > 1 && !pack.cards.is_empty() {
            pack.choices -= 1;
        } else {
            self.end_pack();
        }
    }

    pub(crate) fn skip_pack(&mut self) {
        for joker in &mut self.state.jokers {
            if joker.kind == JokerKind::RedCard && !joker.debuff {
                joker.mult += const { JokerKind::RedCard.number("extra") };
            }
        }
        self.end_pack();
    }

    /// `end_consumeable`.
    fn end_pack(&mut self) {
        let pack = self.pack.take().expect("an open pack");
        self.release_offers(pack.cards);
        // The hand goes under the deck from left to right.
        let state = &mut self.state;
        state.hand.reverse();
        state.hand.append(&mut state.deck);
        std::mem::swap(&mut state.hand, &mut state.deck);
        self.phase = pack.from;
        self.open_next_tag();
    }

    // Selling ------------------------------------------------------------------------------------------------------

    pub(crate) fn sell_joker(&mut self, i: usize) {
        let joker = self.state.jokers[i];
        let act = resolve(&self.state.jokers, i);
        match act.map(|a| a.kind) {
            Some(JokerKind::Luchador) if !self.state.blind.disabled => self.disable_blind(),
            Some(JokerKind::DietCola) => self.add_tag(Tag {
                kind: TagKind::Double,
                hand: None,
            }),
            Some(JokerKind::InvisibleJoker)
                if joker.kind == JokerKind::InvisibleJoker
                    && joker.counter
                        >= const { JokerKind::InvisibleJoker.number("extra") as i32 } =>
            {
                let others = self.jokers_by_id(|j, _| j != i);
                let room = self.state.jokers.len() as i32 <= self.state.joker_slots;
                if !others.is_empty() && room {
                    let chosen = others[self.rng.index(Key::new("invisible"), others.len())];
                    let mut copy = self.copy_joker(self.state.jokers[chosen], true);
                    if copy.kind == JokerKind::InvisibleJoker {
                        copy.counter = 0;
                    }
                    self.gain_joker(copy);
                }
            }
            _ => {}
        }
        self.state.dollars += i64::from(joker.sell_cost);
        self.card_sold(Some(i));
        self.lose_joker(i);
        if self.state.blind.kind == Some(BlindKind::VerdantLeaf) {
            self.disable_blind();
        }
        if self.phase == Phase::Hand && self.state.chips >= self.state.blind.chips {
            // The round ends while the sold joker is still fading, so its rent is due once more.
            self.state.dollars -= if joker.rental { 3 } else { 0 };
        }
        self.check_disabled_blind();
        self.check_empty();
    }

    pub(crate) fn sell_consumable(&mut self, i: usize) {
        self.state.dollars += i64::from(self.state.consumables[i].sell_cost);
        self.card_sold(None);
        self.lose_consumable(i);
    }

    pub(crate) fn lose_consumable(&mut self, i: usize) {
        let card = self.state.consumables.remove(i);
        if card.negative {
            self.state.consumable_slots -= 1;
        }
        self.release_consumable(card.kind);
        self.refresh_debuffs();
    }

    /// `context.selling_card`: Campfire.
    fn card_sold(&mut self, sold: Option<usize>) {
        for (i, joker) in self.state.jokers.iter_mut().enumerate() {
            if joker.kind == JokerKind::Campfire && !joker.debuff && Some(i) != sold {
                joker.x_mult += const { JokerKind::Campfire.number("extra") };
            }
        }
    }

    /// The least number of cards that scores, for The Psychic.
    pub fn min_cards(&self) -> usize {
        let blind = &self.state.blind;
        match blind
            .kind
            .filter(|_| !blind.disabled)
            .map(|k| k.info().debuff)
        {
            Some(Debuff::MinCards(n)) => usize::from(n),
            _ => 1,
        }
    }
}
