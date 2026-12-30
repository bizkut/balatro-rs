//! Tarots, planets and spectral cards: `Card:can_use_consumeable` and `Card:use_consumeable`.

use crate::card::{Card, Edition, Enhancement, Rules, Seal, Suit};
use crate::create::{Place, Rarity};
use crate::data::{ConsumableKind, ConsumableSet, Hand, JokerKind, PackSet, number};
use crate::rng::Key;
use crate::run::{Phase, Run};

impl ConsumableKind {
    /// How many cards of the hand it needs, (0, 0) when none.
    pub fn targets(self) -> (u32, u32) {
        let table = self.info().config;
        let most = number(table, "max_highlighted", 0.0) as u32;
        match self {
            ConsumableKind::Aura => (1, 1),
            _ if most == 0 => (0, 0),
            _ => (number(table, "min_highlighted", 1.0) as u32, most),
        }
    }

    /// The enhancement it gives to cards.
    pub fn enhancement(self) -> Option<Enhancement> {
        Some(match self {
            ConsumableKind::TheMagician => Enhancement::Lucky,
            ConsumableKind::TheEmpress => Enhancement::Mult,
            ConsumableKind::TheHierophant => Enhancement::Bonus,
            ConsumableKind::TheLovers => Enhancement::Wild,
            ConsumableKind::TheChariot => Enhancement::Steel,
            ConsumableKind::Justice => Enhancement::Glass,
            ConsumableKind::TheDevil => Enhancement::Gold,
            ConsumableKind::TheTower => Enhancement::Stone,
            _ => return None,
        })
    }

    /// The suit it gives to cards.
    pub fn suit(self) -> Option<Suit> {
        Some(match self {
            ConsumableKind::TheStar => Suit::Diamonds,
            ConsumableKind::TheMoon => Suit::Clubs,
            ConsumableKind::TheSun => Suit::Hearts,
            ConsumableKind::TheWorld => Suit::Spades,
            _ => return None,
        })
    }

    fn seal(self) -> Option<Seal> {
        Some(match self {
            ConsumableKind::Talisman => Seal::Gold,
            ConsumableKind::DejaVu => Seal::Red,
            ConsumableKind::Trance => Seal::Blue,
            ConsumableKind::Medium => Seal::Purple,
            _ => return None,
        })
    }
}

/// The bits of `mask` as positions, ascending.
pub(crate) fn positions(mask: u64) -> impl DoubleEndedIterator<Item = usize> + Clone {
    (0..64).filter(move |i| mask >> i & 1 != 0)
}

impl Run {
    /// Whether the hand on the table accepts cards with targets.
    pub(crate) fn has_open_hand(&self) -> bool {
        match &self.pack {
            Some(pack) => matches!(pack.kind.info().set, PackSet::Arcana | PackSet::Spectral),
            None => self.phase == Phase::Hand,
        }
    }

    /// Everything about using a consumable except the number of targets. `owned` ones free their own slot.
    pub(crate) fn can_use(&self, kind: ConsumableKind, owned: bool) -> bool {
        use ConsumableKind::*;
        let state = &self.state;
        let any_plain = || state.jokers.iter().any(|j| j.edition == Edition::None);
        match kind {
            TheHermit | Temperance | BlackHole => true,
            _ if kind.info().hand.is_some() => true,
            TheWheelOfFortune | Ectoplasm | Hex => any_plain(),
            Ankh => !state.jokers.is_empty() && state.joker_slots > 1 && self.has_joker_room(),
            TheEmperor | TheHighPriestess => owned || self.has_consumable_room(),
            TheFool => {
                (owned || self.has_consumable_room())
                    && state.last_tarot_planet.is_some_and(|last| last != TheFool)
            }
            Judgement | TheSoul | Wraith => self.has_joker_room(),
            Familiar | Grim | Incantation | Immolate | Sigil | Ouija => {
                self.has_open_hand() && state.hand.len() > 1
            }
            _ => self.has_open_hand() && !state.hand.is_empty(),
        }
    }

    /// Uses a consumable that has already left its place. `targets` are positions in the hand; Death copies the
    /// rightmost of them.
    pub(crate) fn use_consumable(&mut self, kind: ConsumableKind, targets: u64) {
        self.using = true;
        self.apply_consumable(kind, targets);
        self.using = false;
    }

    fn apply_consumable(&mut self, kind: ConsumableKind, targets: u64) {
        use ConsumableKind::*;
        let set = kind.info().set;
        match set {
            ConsumableSet::Tarot => self.state.tarots_used += 1,
            ConsumableSet::Planet => self.planets_used |= 1 << (kind as u8 - Mercury as u8),
            ConsumableSet::Spectral => {}
        }
        let extra = number(kind.info().config, "extra", 0.0) as i32;
        let rules = Rules::new(&self.state);
        let blind = self.state.blind;
        let rebase = |card: &mut Card| card.debuff = blind.debuffs(card, rules);

        if let Some(enhancement) = kind.enhancement() {
            for i in positions(targets) {
                blind.enhance(&mut self.state.hand[i], enhancement, rules);
            }
        } else if let Some(suit) = kind.suit() {
            for i in positions(targets) {
                self.state.hand[i].suit = suit;
                rebase(&mut self.state.hand[i]);
            }
        } else if let Some(seal) = kind.seal() {
            for i in positions(targets) {
                self.state.hand[i].seal = seal;
            }
        } else if let Some(hand) = kind.info().hand {
            self.state.hands[hand as usize].level_up(hand, 1);
        }
        match kind {
            Death => {
                if let Some(source) = positions(targets).next_back() {
                    for i in positions(targets).filter(|&i| i != source) {
                        let Card {
                            id,
                            original_suit,
                            face_down,
                            in_deck,
                            ..
                        } = self.state.hand[i];
                        self.state.hand[i] = Card {
                            id,
                            original_suit,
                            face_down,
                            in_deck,
                            ..self.state.hand[source]
                        };
                    }
                }
            }
            Strength => {
                for i in positions(targets) {
                    let card = &mut self.state.hand[i];
                    card.rank = if card.rank == 14 { 2 } else { card.rank + 1 };
                    rebase(card);
                }
            }
            TheHangedMan => {
                let hand = &self.state.hand;
                let glass =
                    positions(targets).filter(|&i| hand[i].enhancement == Enhancement::Glass);
                let growth = const { JokerKind::GlassJoker.number("extra") } * glass.count() as f64;
                for joker in &mut self.state.jokers {
                    if joker.kind == JokerKind::GlassJoker && !joker.debuff {
                        joker.x_mult += growth;
                    }
                }
                self.destroy_held(targets, rules);
            }
            TheFool => {
                if let (Some(last), true) =
                    (self.state.last_tarot_planet, self.has_consumable_room())
                {
                    self.gain_consumable(last);
                }
            }
            TheHermit => self.state.dollars += self.state.dollars.clamp(0, i64::from(extra)),
            Temperance => {
                let value: i32 = self.state.jokers.iter().map(|j| j.sell_cost).sum();
                self.state.dollars += i64::from(value.min(extra));
            }
            TheEmperor | TheHighPriestess => {
                let (set, append) = if kind == TheEmperor {
                    (ConsumableSet::Tarot, "emp")
                } else {
                    (ConsumableSet::Planet, "pri")
                };
                for _ in 0..2 {
                    if self.has_consumable_room() {
                        let card = self.create_consumable(set, append, false);
                        self.add_consumable(card);
                    }
                }
            }
            Judgement | TheSoul | Wraith => {
                let (rarity, append) = match kind {
                    Judgement => (Rarity::Random, "jud"),
                    TheSoul => (Rarity::Legendary, "sou"),
                    _ => (Rarity::Rare, "wra"),
                };
                let joker = self.create_joker(rarity, append, Place::Owned);
                self.gain_joker(joker);
                if kind == Wraith {
                    self.state.dollars = 0;
                }
            }
            TheWheelOfFortune => {
                let key = "wheel_of_fortune";
                if self.rng.unit(Key::new(key)) < self.state.probability / f64::from(extra) {
                    let i = self.random_plain_joker(key);
                    let edition = self.sure_edition(key);
                    self.set_edition(i, edition);
                }
            }
            Ectoplasm => {
                let i = self.random_plain_joker("ectoplasm");
                self.set_edition(i, Edition::Negative);
                self.change_hand_size(-self.ecto_minus);
                self.ecto_minus += 1;
            }
            Hex => {
                let chosen = self.random_plain_joker("hex");
                self.set_edition(chosen, Edition::Polychrome);
                self.lose_jokers(self.mortal_jokers() & !(1 << chosen));
            }
            Ankh => {
                let mortal = self.mortal_jokers();
                let all = self.jokers_by_id(|_, _| true);
                let chosen = all[self.rng.index(Key::new("ankh_choice"), all.len())];
                let original = self.state.jokers[chosen];
                self.lose_jokers(mortal & !(1 << chosen));
                let copy = self.copy_joker(original, true);
                self.gain_joker(copy);
            }
            Familiar | Grim | Incantation => {
                let mut order: Vec<usize> = (0..self.state.hand.len()).collect();
                order.sort_unstable_by_key(|&i| self.state.hand[i].id);
                let i = order[self.rng.index(Key::new("random_destroy"), order.len())];
                self.destroy_held(1 << i, rules);
                for _ in 0..extra {
                    self.conjure_card(kind);
                }
                self.playing_cards_added(extra as usize);
            }
            Immolate => {
                let mut order: Vec<(u32, usize)> = self
                    .state
                    .hand
                    .iter()
                    .zip(0..)
                    .map(|(card, i)| (card.id, i))
                    .collect();
                self.rng
                    .shuffle(Key::new("immolate"), &mut order, |entry| entry.0);
                let burnt = order.iter().take(5).fold(0, |m, (_, i)| m | 1 << i);
                self.destroy_held(burnt, rules);
                self.state.dollars += 20;
            }
            Aura => {
                let edition = self.sure_edition("aura");
                for i in positions(targets) {
                    self.state.hand[i].edition = edition;
                }
            }
            Cryptid => {
                for i in positions(targets) {
                    for _ in 0..extra {
                        let id = self.new_id();
                        let card = self.state.hand[i];
                        let copy = Card {
                            id,
                            original_suit: card.suit,
                            face_down: false,
                            in_deck: true,
                            ..card
                        };
                        self.state.hand.push(copy);
                    }
                    self.playing_cards_added(extra as usize);
                }
            }
            Sigil => {
                const SUITS: [Suit; 4] = [Suit::Spades, Suit::Hearts, Suit::Diamonds, Suit::Clubs];
                let suit = SUITS[self.rng.index(Key::new("sigil"), 4)];
                for card in &mut self.state.hand {
                    card.suit = suit;
                    rebase(card);
                }
            }
            Ouija => {
                let rank = 2 + self.rng.index(Key::new("ouija"), 13) as u8;
                for card in &mut self.state.hand {
                    card.rank = rank;
                    rebase(card);
                }
                self.change_hand_size(-1);
            }
            BlackHole => {
                for hand in Hand::ALL {
                    self.state.hands[hand as usize].level_up(hand, 1);
                }
            }
            _ => {}
        }
        if set == ConsumableSet::Planet {
            for joker in &mut self.state.jokers {
                if joker.kind == JokerKind::Constellation && !joker.debuff {
                    joker.x_mult += const { JokerKind::Constellation.number("extra") };
                }
            }
        }
        if set != ConsumableSet::Spectral {
            self.state.last_tarot_planet = Some(kind);
        }
    }

    /// Bits of the jokers that are not eternal.
    fn mortal_jokers(&self) -> u64 {
        let jokers = self.state.jokers.iter().enumerate();
        jokers
            .filter(|(_, j)| !j.eternal)
            .fold(0, |m, (i, _)| m | 1 << i)
    }

    fn random_plain_joker(&mut self, key: &str) -> usize {
        let plain = self.jokers_by_id(|_, joker| joker.edition == Edition::None);
        plain[self.rng.index(Key::new(key), plain.len())]
    }

    /// `Card:set_edition` of an owned joker.
    fn set_edition(&mut self, i: usize, edition: Edition) {
        let joker = &mut self.state.jokers[i];
        joker.edition = edition;
        joker.set_cost(self.inflation, self.discount);
        if edition == Edition::Negative {
            self.state.joker_slots += 1;
        }
    }

    /// Destroys cards of the hand.
    fn destroy_held(&mut self, mask: u64, rules: Rules) {
        let hand = &mut self.state.hand;
        let mut gone = Vec::with_capacity(5);
        for i in positions(mask).rev() {
            gone.push(hand.remove(i));
        }
        self.cards_destroyed(&gone, rules, false);
        if gone.iter().any(|c| c.in_deck) {
            self.refresh_debuffs();
        }
    }

    /// One of the cards that Familiar, Grim and Incantation create.
    fn conjure_card(&mut self, kind: ConsumableKind) {
        // The lists of the game are in this order.
        const SUITS: [Suit; 4] = [Suit::Spades, Suit::Hearts, Suit::Diamonds, Suit::Clubs];
        const ENHANCEMENTS: [Enhancement; 7] = [
            Enhancement::Bonus,
            Enhancement::Mult,
            Enhancement::Wild,
            Enhancement::Glass,
            Enhancement::Steel,
            Enhancement::Gold,
            Enhancement::Lucky,
        ];
        let (key, rank) = match kind {
            ConsumableKind::Familiar => (
                "familiar_create",
                11 + self.rng.index(Key::new("familiar_create"), 3) as u8,
            ),
            ConsumableKind::Grim => ("grim_create", 14),
            _ => (
                "incantation_create",
                2 + self.rng.index(Key::new("incantation_create"), 9) as u8,
            ),
        };
        let suit = SUITS[self.rng.index(Key::new(key), 4)];
        let enhancement = ENHANCEMENTS[self.rng.index(Key::new("spe_card"), 7)];
        let card = self.new_card((rank, suit), enhancement);
        self.state.hand.push(card);
    }
}
