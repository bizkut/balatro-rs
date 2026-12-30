//! Random pools and the creation of cards (`create_card`, `get_current_pool` and their relatives).

use crate::card::{Card, Edition, Enhancement, Seal, Suit};
use crate::data::{
    BlindKind, ConsumableKind, ConsumableSet, Hand, JOKERS, JokerKind, PackKind, PackSet, TagKind,
    VoucherKind,
};
use crate::rng::Key;
use crate::run::{Item, Offer, Run};
use crate::state::{Consumable, Joker};

/// Where a new joker appears; only the shop and packs add stickers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Shop,
    Pack,
    Owned,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rarity {
    Random,
    Common,
    Uncommon,
    Rare,
    Legendary,
}

const fn of_rarity<const N: usize>(rarity: u8) -> [JokerKind; N] {
    let mut found = [JokerKind::Joker; N];
    let (mut i, mut n) = (0, 0);
    while i < JOKERS.len() {
        if JOKERS[i].rarity == rarity {
            found[n] = JokerKind::ALL[i];
            n += 1;
        }
        i += 1;
    }
    assert!(n == N);
    found
}

/// Jokers by rarity in collection order.
static POOLS: (&[JokerKind], &[JokerKind], &[JokerKind], &[JokerKind]) = (
    &of_rarity::<61>(1),
    &of_rarity::<64>(2),
    &of_rarity::<20>(3),
    &of_rarity::<5>(4),
);

const TAROTS: usize = 22;
const PLANETS: usize = 12;

/// Which jokers and consumables exist somewhere (`used_jokers`), which keeps them out of the pools.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Used {
    jokers: [u64; 3],
    consumables: u64,
}

impl Used {
    fn joker(&self, kind: JokerKind) -> bool {
        self.jokers[kind as usize / 64] >> (kind as usize % 64) & 1 != 0
    }

    fn consumable(&self, kind: ConsumableKind) -> bool {
        self.consumables >> kind as u8 & 1 != 0
    }
}

/// Rank and suit of a card of `G.P_CARDS`, whose keys sort as `C_2` ... `C_9`, `C_A`, `C_J`, `C_K`, `C_Q`, `C_T`, `D_2`.
fn front(index: usize) -> (u8, Suit) {
    const RANKS: [u8; 13] = [2, 3, 4, 5, 6, 7, 8, 9, 14, 11, 13, 12, 10];
    const SUITS: [Suit; 4] = [Suit::Clubs, Suit::Diamonds, Suit::Hearts, Suit::Spades];
    (RANKS[index % 13], SUITS[index / 13])
}

/// All 52 cards in the order in which a new deck gets them.
pub(crate) fn fronts() -> impl Iterator<Item = (u8, Suit)> {
    (0..52).map(front)
}

impl Run {
    fn ante_key(&self, name: &str) -> Key {
        Key::new(name).number(self.state.ante)
    }

    pub(crate) fn new_id(&mut self) -> u32 {
        self.state.next_id += 1;
        self.state.next_id - 1
    }

    /// `next(find_joker(name))`.
    pub(crate) fn has_joker(&self, kind: JokerKind) -> bool {
        self.state
            .jokers
            .iter()
            .any(|j| j.kind == kind && !j.debuff)
    }

    /// `pseudorandom_element` with the resampling of `create_card` until `available` accepts the entry.
    /// `None` when nothing is available.
    fn pick(
        &mut self,
        key: Key,
        n: usize,
        available: impl Fn(&Run, usize) -> bool,
    ) -> Option<usize> {
        let first = self.rng.index(key, n);
        if available(self, first) {
            return Some(first);
        }
        if !(0..n).any(|i| available(self, i)) {
            return None;
        }
        (2..).find_map(|it| {
            let i = self.rng.index(key.text("_resample").number(it), n);
            available(self, i).then_some(i)
        })
    }

    // Jokers -----------------------------------------------------------------------------------------------------

    fn joker_available(&self, kind: JokerKind, showman: bool) -> bool {
        let info = kind.info();
        (showman || !self.used.joker(kind))
            && (info.rarity == 4 || !self.locks.jokers.contains(&kind))
            && match kind {
                JokerKind::GrosMichel => !self.state.gros_michel_extinct,
                JokerKind::Cavendish => self.state.gros_michel_extinct,
                _ => true,
            }
            && info
                .enhancement_gate
                .is_none_or(|gate| self.state.playing_cards().any(|c| c.enhancement == gate))
    }

    /// `create_card('Joker', ...)`.
    pub(crate) fn create_joker(&mut self, rarity: Rarity, append: &str, place: Place) -> Joker {
        let mut rolled = rarity;
        if matches!(rarity, Rarity::Random | Rarity::Legendary) {
            let poll = self.rng.unit(self.ante_key("rarity").text(append));
            if rarity == Rarity::Random {
                rolled = match poll {
                    p if p > 0.95 => Rarity::Rare,
                    p if p > 0.7 => Rarity::Uncommon,
                    _ => Rarity::Common,
                };
            }
        }
        let ante = self.state.ante;
        let (pool, key) = match rolled {
            Rarity::Uncommon => (POOLS.1, Key::new("Joker2").text(append).number(ante)),
            Rarity::Rare => (POOLS.2, Key::new("Joker3").text(append).number(ante)),
            Rarity::Legendary => (POOLS.3, Key::new("Joker4")),
            _ => (POOLS.0, Key::new("Joker1").text(append).number(ante)),
        };
        let showman = self.has_joker(JokerKind::Showman);
        let found = self.pick(key, pool.len(), |run, i| {
            run.joker_available(pool[i], showman)
        });
        let mut joker = self.new_joker(found.map_or(JokerKind::Joker, |i| pool[i]));

        if place != Place::Owned {
            let (sticker, rental) = match place {
                Place::Shop => ("etperpoll", "ssjr"),
                _ => ("packetper", "packssjr"),
            };
            let info = joker.kind.info();
            let poll = self.rng.unit(self.ante_key(sticker));
            if self.state.stake >= 4 && poll > 0.7 {
                joker.eternal = info.eternal_compat;
            } else if self.state.stake >= 7 && poll > 0.4 && poll <= 0.7 && info.perishable_compat {
                joker.perishable = true;
                joker.perish_tally = 5;
            }
            if self.state.stake >= 8 {
                joker.rental = self.rng.unit(self.ante_key(rental)) > 0.7;
            }
        }
        let key = Key::new("edi").text(append).number(ante);
        joker.edition = self.poll_edition(key, 1.0, false);
        joker.set_cost(self.inflation, self.discount);
        joker
    }

    /// A joker card as `Card:init` makes it.
    pub(crate) fn new_joker(&mut self, kind: JokerKind) -> Joker {
        let id = self.new_id();
        self.used.jokers[kind as usize / 64] |= 1 << (kind as usize % 64);
        let mut joker = Joker::new(kind, id, self.state.hands_played);
        if kind == JokerKind::ToDoList {
            joker.hand = Some(self.random_visible_hand("to_do", None));
        }
        joker.set_cost(self.inflation, self.discount);
        joker
    }

    /// `copy_card` of a joker.
    pub(crate) fn copy_joker(&mut self, original: Joker, strip_negative: bool) -> Joker {
        // The copy starts as a fresh card, so To Do List rolls a hand that is then overwritten.
        let id = self.new_joker(original.kind).id;
        let mut copy = Joker {
            id,
            in_deck: false,
            face_down: false,
            ..original
        };
        if strip_negative && copy.edition == Edition::Negative {
            copy.edition = Edition::None;
        }
        copy.set_cost(self.inflation, self.discount);
        copy
    }

    /// A visible hand in the order of the game's hash table, which differs between starts of the game.
    pub(crate) fn random_visible_hand(&mut self, key: &str, except: Option<Hand>) -> Hand {
        let visible =
            |hand: &Hand| self.state.hands[*hand as usize].visible && Some(*hand) != except;
        let order = self.hand_order;
        let n = order.iter().copied().filter(visible).count();
        let i = self.rng.index(Key::new(key), n);
        let visible =
            |hand: &Hand| self.state.hands[*hand as usize].visible && Some(*hand) != except;
        order
            .into_iter()
            .filter(visible)
            .nth(i)
            .expect("some hands are always visible")
    }

    /// `poll_edition` without a guarantee.
    fn poll_edition(&mut self, key: Key, factor: f64, no_negative: bool) -> Edition {
        let poll = self.rng.unit(key);
        let rate = self.edition_rate;
        if poll > 1.0 - 0.003 * factor && !no_negative {
            Edition::Negative
        } else if poll > 1.0 - 0.006 * rate * factor {
            Edition::Polychrome
        } else if poll > 1.0 - 0.02 * rate * factor {
            Edition::Holographic
        } else if poll > 1.0 - 0.04 * rate * factor {
            Edition::Foil
        } else {
            Edition::None
        }
    }

    /// `poll_edition(key, nil, true, true)`: always an edition, never negative.
    pub(crate) fn sure_edition(&mut self, key: &'static str) -> Edition {
        match self.rng.unit(Key::new(key)) {
            p if p > 0.85 => Edition::Polychrome,
            p if p > 0.5 => Edition::Holographic,
            p if p > 0.0 => Edition::Foil,
            _ => Edition::None,
        }
    }

    // Consumables ------------------------------------------------------------------------------------------------

    /// `create_card` for a consumable. `soulable` cards from packs can turn into The Soul or Black Hole.
    pub(crate) fn create_consumable(
        &mut self,
        set: ConsumableSet,
        append: &str,
        soulable: bool,
    ) -> Consumable {
        let showman = self.has_joker(JokerKind::Showman);
        let free = |run: &Run, kind| showman || !run.used.consumable(kind);
        let name = match set {
            ConsumableSet::Tarot => "Tarot",
            ConsumableSet::Planet => "Planet",
            ConsumableSet::Spectral => "Spectral",
        };
        if soulable {
            let mut special = None;
            let soul = self.ante_key(["soul_Tarot", "soul_Planet", "soul_Spectral"][set as usize]);
            for (kind, other_set) in [
                (ConsumableKind::TheSoul, ConsumableSet::Planet),
                (ConsumableKind::BlackHole, ConsumableSet::Tarot),
            ] {
                if set != other_set && free(self, kind) && self.rng.unit(soul) > 0.997 {
                    special = Some(kind);
                }
            }
            if let Some(kind) = special {
                return self.new_consumable(kind);
            }
        }
        let (start, n, fallback) = match set {
            ConsumableSet::Tarot => (0, TAROTS, ConsumableKind::Strength),
            ConsumableSet::Planet => (TAROTS, PLANETS, ConsumableKind::Pluto),
            ConsumableSet::Spectral => {
                let n = ConsumableKind::ALL.len() - TAROTS - PLANETS;
                (TAROTS + PLANETS, n, ConsumableKind::Incantation)
            }
        };
        let key = Key::new(name).text(append).number(self.state.ante);
        let found = self.pick(key, n, |run, i| {
            let kind = ConsumableKind::ALL[start + i];
            free(run, kind)
                && match (kind, kind.info().hand) {
                    (ConsumableKind::TheSoul | ConsumableKind::BlackHole, _) => false,
                    // Planets of the secret hands appear once the hand has been played.
                    (_, Some(hand)) if !hand.info().visible => {
                        run.state.hands[hand as usize].played > 0
                    }
                    _ => true,
                }
        });
        self.new_consumable(found.map_or(fallback, |i| ConsumableKind::ALL[start + i]))
    }

    pub(crate) fn new_consumable(&mut self, kind: ConsumableKind) -> Consumable {
        let id = self.new_id();
        self.used.consumables |= 1 << kind as u8;
        let mut card = Consumable {
            kind,
            negative: false,
            debuff: false,
            id,
            cost: 0,
            sell_cost: 0,
            extra_value: 0,
        };
        self.price_consumable(&mut card);
        card
    }

    /// `Card:set_cost` of a consumable.
    pub(crate) fn price_consumable(&self, card: &mut Consumable) {
        let info = card.kind.info();
        let edition = if card.negative {
            Edition::Negative.cost()
        } else {
            0
        };
        card.cost = self.price(info.cost + edition);
        if info.set == ConsumableSet::Planet && self.has_joker(JokerKind::Astronomer) {
            card.cost = 0;
        }
        card.sell_cost = (card.cost / 2).max(1) + card.extra_value;
    }

    /// The price of something with this base cost after inflation and discount.
    pub(crate) fn price(&self, base: i32) -> i32 {
        let full = f64::from(base + self.inflation) + 0.5;
        ((full * f64::from(100 - self.discount) / 100.0).floor() as i32).max(1)
    }

    /// `Card:remove`: the kind can appear again unless another one is owned.
    pub(crate) fn release_joker(&mut self, kind: JokerKind) {
        if !self.state.jokers.iter().any(|j| j.kind == kind) {
            self.used.jokers[kind as usize / 64] &= !(1 << (kind as usize % 64));
        }
    }

    pub(crate) fn release_consumable(&mut self, kind: ConsumableKind) {
        if !self.state.consumables.iter().any(|c| c.kind == kind) {
            self.used.consumables &= !(1 << kind as u8);
        }
    }

    pub(crate) fn release_offers(&mut self, offers: Vec<Offer>) {
        for offer in offers {
            match offer.item {
                Item::Joker(joker) => self.release_joker(joker.kind),
                Item::Consumable(card) => self.release_consumable(card.kind),
                Item::Card(_) => {}
            }
        }
    }

    // Playing cards ----------------------------------------------------------------------------------------------

    pub(crate) fn random_front(&mut self, key: Key) -> (u8, Suit) {
        front(self.rng.index(key, 52))
    }

    pub(crate) fn new_card(&mut self, (rank, suit): (u8, Suit), enhancement: Enhancement) -> Card {
        Card {
            enhancement,
            ..Card::new(self.new_id(), rank, suit)
        }
    }

    fn create_playing_card(&mut self, enhanced: bool, append: &str) -> Card {
        let ante = self.state.ante;
        let mut enhancement = Enhancement::None;
        if enhanced {
            let key = Key::new("Enhanced").text(append).number(ante);
            enhancement = Enhancement::ALL[1 + self.rng.index(key, 8)];
        }
        let front = self.random_front(Key::new("front").text(append).number(ante));
        self.new_card(front, enhancement)
    }

    /// `seal_type` of standard packs and Certificate.
    pub(crate) fn random_seal(&mut self, key: Key) -> Seal {
        match self.rng.unit(key) {
            p if p > 0.75 => Seal::Red,
            p if p > 0.5 => Seal::Blue,
            p if p > 0.25 => Seal::Gold,
            _ => Seal::Purple,
        }
    }

    // Shop and packs ---------------------------------------------------------------------------------------------

    /// The part of `create_card_for_shop` without tags.
    pub(crate) fn create_shop_item(&mut self) -> Offer {
        let rates = self.rates;
        let illusion = self.state.vouchers.has(VoucherKind::Illusion);
        let total = rates.joker + rates.tarot + rates.planet + rates.playing_card + rates.spectral;
        let poll = self.rng.unit(self.ante_key("cdt")) * total;
        let enhanced = illusion && self.rng.unit(Key::new("illusion")) > 0.6;
        let mut sum = 0.0;
        let mut within = |rate: f64| {
            sum += rate;
            poll <= sum
        };
        if within(rates.joker) {
            let joker = self.create_joker(Rarity::Random, "sho", Place::Shop);
            return Offer::new(Item::Joker(joker), joker.cost);
        }
        let set = if within(rates.tarot) {
            Some(ConsumableSet::Tarot)
        } else if within(rates.planet) {
            Some(ConsumableSet::Planet)
        } else if within(rates.playing_card) {
            None
        } else {
            Some(ConsumableSet::Spectral)
        };
        if let Some(set) = set {
            let card = self.create_consumable(set, "sho", false);
            return Offer::new(Item::Consumable(card), card.cost);
        }
        let mut card = self.create_playing_card(enhanced, "sho");
        if illusion && self.rng.unit(Key::new("illusion")) > 0.8 {
            card.edition = match self.rng.unit(Key::new("illusion")) {
                p if p > 1.0 - 0.15 => Edition::Polychrome,
                p if p > 0.5 => Edition::Holographic,
                _ => Edition::Foil,
            };
        }
        Offer::new(Item::Card(card), self.price(1 + card.edition.cost()))
    }

    pub(crate) fn create_pack_card(&mut self, set: PackSet, first: bool) -> Offer {
        let vouchers = self.state.vouchers;
        let card = match set {
            PackSet::Arcana => {
                if vouchers.has(VoucherKind::OmenGlobe)
                    && self.rng.unit(Key::new("omen_globe")) > 0.8
                {
                    self.create_consumable(ConsumableSet::Spectral, "ar2", true)
                } else {
                    self.create_consumable(ConsumableSet::Tarot, "ar1", true)
                }
            }
            PackSet::Celestial => match self.telescope_planet().filter(|_| first) {
                Some(planet) => self.new_consumable(planet),
                None => self.create_consumable(ConsumableSet::Planet, "pl1", true),
            },
            PackSet::Spectral => self.create_consumable(ConsumableSet::Spectral, "spe", true),
            PackSet::Standard => {
                let enhanced = self.rng.unit(self.ante_key("stdset")) > 0.6;
                let mut card = self.create_playing_card(enhanced, "sta");
                card.edition = self.poll_edition(self.ante_key("standard_edition"), 2.0, true);
                if self.rng.unit(self.ante_key("stdseal")) > 1.0 - 0.02 * 10.0 {
                    card.seal = self.random_seal(self.ante_key("stdsealtype"));
                }
                return Offer::new(Item::Card(card), self.price(1 + card.edition.cost()));
            }
            PackSet::Buffoon => {
                let joker = self.create_joker(Rarity::Random, "buf", Place::Pack);
                return Offer::new(Item::Joker(joker), joker.cost);
            }
        };
        Offer::new(Item::Consumable(card), card.cost)
    }

    /// The planet of the most played hand, for Telescope.
    fn telescope_planet(&self) -> Option<ConsumableKind> {
        if !self.state.vouchers.has(VoucherKind::Telescope) {
            return None;
        }
        let mut best = (0, None);
        for hand in Hand::ALL {
            let level = &self.state.hands[hand as usize];
            if level.visible && level.played > best.0 {
                best = (level.played, Some(ConsumableKind::planet_for(hand)));
            }
        }
        best.1
    }

    /// `get_pack`. The first pack of a run is always a normal Buffoon Pack; which of the two pictures it has
    /// depends on animations, here it is the first.
    pub(crate) fn next_pack(&mut self) -> PackKind {
        if !std::mem::replace(&mut self.first_pack_shown, true) {
            return PackKind::BuffoonNormal1;
        }
        let total = PackKind::ALL
            .iter()
            .fold(0.0, |sum, k| sum + k.info().weight);
        let poll = self.rng.unit(self.ante_key("shop_pack")) * total;
        let mut sum = 0.0;
        let hit = |kind: &PackKind| {
            let weight = kind.info().weight;
            sum += weight;
            sum >= poll && sum - weight <= poll
        };
        PackKind::ALL
            .into_iter()
            .find(hit)
            .expect("the weights cover the poll")
    }

    /// `get_next_voucher_key`.
    pub(crate) fn next_voucher(&mut self, from_tag: bool) -> VoucherKind {
        let key = if from_tag {
            Key::new("Voucher_fromtag")
        } else {
            self.ante_key("Voucher")
        };
        let found = self.pick(key, VoucherKind::ALL.len(), |run, i| {
            let kind = VoucherKind::ALL[i];
            let owned = run.state.vouchers;
            !owned.has(kind)
                && kind.info().requires.is_none_or(|base| owned.has(base))
                && !run.shop.vouchers.iter().any(|v| v.kind == kind)
                && !run.locks.vouchers.contains(&kind)
        });
        found.map_or(VoucherKind::Blank, |i| VoucherKind::ALL[i])
    }

    /// `get_next_tag_key`.
    pub(crate) fn next_tag(&mut self) -> TagKind {
        let found = self.pick(self.ante_key("Tag"), TagKind::ALL.len(), |run, i| {
            let kind = TagKind::ALL[i];
            kind.info().min_ante <= run.state.ante && !run.locks.tags.contains(&kind)
        });
        found.map_or(TagKind::Handy, |i| TagKind::ALL[i])
    }

    /// `get_new_boss`: one of the bosses used least so far.
    pub(crate) fn next_boss(&mut self) -> BlindKind {
        let ante = self.state.ante;
        let showdown = ante >= 2 && ante % crate::run::WIN_ANTE == 0;
        let eligible = |kind: &BlindKind| {
            kind.info().boss.is_some_and(|boss| {
                boss.showdown == showdown && (showdown || i32::from(boss.min_ante) <= ante.max(1))
            })
        };
        let uses = |kind: &BlindKind| self.bosses_used[*kind as usize];
        let all = BlindKind::ALL.into_iter().filter(eligible);
        let least = all
            .clone()
            .map(|k| uses(&k))
            .min()
            .expect("every ante has bosses");
        let mut names = [("", BlindKind::SmallBlind); BlindKind::ALL.len()];
        let mut n = 0;
        for kind in all.filter(|k| uses(k) == least) {
            names[n] = (kind.info().key, kind);
            n += 1;
        }
        names[..n].sort_unstable();
        let boss = names[self.rng.index(Key::new("boss"), n)].1;
        self.bosses_used[boss as usize] += 1;
        boss
    }
}

impl ConsumableKind {
    /// The planet that levels up `hand`.
    pub fn planet_for(hand: Hand) -> ConsumableKind {
        let mut planets = ConsumableKind::ALL.into_iter();
        planets
            .find(|k| k.info().hand == Some(hand))
            .expect("every hand has a planet")
    }
}
