//! What a player can do.

use crate::consumable::positions;
use crate::data::{ConsumableKind, JokerKind, TagKind, VoucherKind};
use crate::run::{Item, Phase, Run, Slot, Tag};
use crate::{Edition, Hand};

/// Cards in hand by position from the left, as bits.
pub type Cards = u64;

/// A decision. Positions count from 0 in the lists of [`Run`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Action {
    SelectBlind,
    SkipBlind,
    /// Director's Cut and Retcon: another boss for $10.
    RerollBoss,
    Play(Cards),
    Discard(Cards),
    CashOut,
    LeaveShop,
    /// New cards in the shop.
    Reroll,
    /// Buys `shop.items[_]`.
    Buy(u8),
    BuyAndUse(u8),
    /// Buys `shop.vouchers[_]`.
    Redeem(u8),
    /// Buys and opens `shop.packs[_]`.
    Open(u8),
    SellJoker(u8),
    SellConsumable(u8),
    /// Uses an own consumable on `targets`. `source` is the card that Death copies; it moves to the right end of the
    /// hand. Without it, Death copies the rightmost target.
    Use {
        index: u8,
        targets: Cards,
        source: Option<u8>,
    },
    /// Uses a consumable of the open pack.
    UsePack {
        index: u8,
        targets: Cards,
        source: Option<u8>,
    },
    /// Takes a joker or playing card of the open pack.
    Take(u8),
    SkipPack,
    /// Puts the joker at `from` at position `to`.
    MoveJoker {
        from: u8,
        to: u8,
    },
    /// Puts the card at `from` at position `to` until the hand is sorted again.
    MoveCard {
        from: u8,
        to: u8,
    },
}

/// The action is not possible now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Illegal;

impl std::fmt::Display for Illegal {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("the action is not possible now")
    }
}

impl std::error::Error for Illegal {}

impl Run {
    fn can_pay(&self, cost: i32) -> bool {
        cost <= 0 || i64::from(cost) <= self.state.dollars - self.state.bankrupt_at
    }

    /// Cards of the hand that every selection must contain because of Cerulean Bell.
    pub fn forced_cards(&self) -> Cards {
        let hand = self.state.hand.iter().zip(0..);
        hand.filter(|(card, _)| card.forced_selection)
            .fold(0, |m, (_, i)| m | 1 << i)
    }

    fn is_selection(&self, cards: Cards, least: u32, most: u32) -> bool {
        let forced = self.forced_cards();
        (least..=most).contains(&cards.count_ones())
            && (cards == 0 || cards.ilog2() < self.state.hand.len() as u32)
            && cards & forced == forced
    }

    fn fits_targets(&self, kind: ConsumableKind, targets: Cards, source: Option<u8>) -> bool {
        let (least, most) = kind.targets();
        if most == 0 {
            return targets == 0 && source.is_none();
        }
        self.is_selection(targets, least, most)
            && source
                .is_none_or(|i| kind == ConsumableKind::Death && i < 64 && targets >> i & 1 != 0)
            && (kind != ConsumableKind::Aura
                || positions(targets).all(|i| self.state.hand[i].edition == Edition::None))
    }

    fn has_room_for(&self, item: &Item) -> bool {
        match item {
            Item::Joker(joker) => joker.edition == Edition::Negative || self.has_joker_room(),
            Item::Consumable(card) => card.negative || self.has_consumable_room(),
            Item::Card(_) => true,
        }
    }

    pub fn is_legal(&self, action: Action) -> bool {
        let state = &self.state;
        let in_phase = |phase| self.phase == phase;
        let offer = |i: u8| {
            self.shop
                .items
                .get(usize::from(i))
                .filter(|_| in_phase(Phase::Shop))
        };
        let packed = |i: u8| self.pack.as_ref().and_then(|p| p.cards.get(usize::from(i)));
        match action {
            Action::SelectBlind => in_phase(Phase::Blind),
            Action::SkipBlind => in_phase(Phase::Blind) && self.blinds.next != Slot::Boss,
            Action::RerollBoss => in_phase(Phase::Blind) && self.can_reroll_boss(),
            Action::Play(cards) => in_phase(Phase::Hand) && self.is_selection(cards, 1, 5),
            Action::Discard(cards) => {
                in_phase(Phase::Hand) && state.discards_left > 0 && self.is_selection(cards, 1, 5)
            }
            Action::CashOut => in_phase(Phase::CashOut),
            Action::LeaveShop => in_phase(Phase::Shop),
            Action::Reroll => in_phase(Phase::Shop) && self.can_pay(state.reroll_cost),
            Action::Buy(i) => {
                offer(i).is_some_and(|o| self.can_pay(o.cost) && self.has_room_for(&o.item))
            }
            Action::BuyAndUse(i) => offer(i).is_some_and(|o| match o.item {
                Item::Consumable(card) => {
                    self.can_pay(o.cost)
                        && card.kind.targets().1 == 0
                        && self.can_use(card.kind, false)
                }
                _ => false,
            }),
            Action::Redeem(i) => {
                let voucher = self.shop.vouchers.get(usize::from(i));
                // Unlike other cards, a voucher needs a balance even if it were free.
                voucher.is_some_and(|v| {
                    in_phase(Phase::Shop) && i64::from(v.cost) <= state.dollars - state.bankrupt_at
                })
            }
            Action::Open(i) => {
                let pack = self.shop.packs.get(usize::from(i));
                pack.is_some_and(|p| in_phase(Phase::Shop) && self.can_pay(p.cost))
            }
            Action::SellJoker(i) => {
                !in_phase(Phase::Over)
                    && state.jokers.get(usize::from(i)).is_some_and(|j| !j.eternal)
            }
            Action::SellConsumable(i) => {
                !in_phase(Phase::Over) && usize::from(i) < state.consumables.len()
            }
            Action::Use {
                index,
                targets,
                source,
            } => {
                !in_phase(Phase::Over)
                    && state.consumables.get(usize::from(index)).is_some_and(|c| {
                        self.can_use(c.kind, true) && self.fits_targets(c.kind, targets, source)
                    })
            }
            Action::UsePack {
                index,
                targets,
                source,
            } => packed(index).is_some_and(|o| match o.item {
                Item::Consumable(c) => {
                    self.can_use(c.kind, false) && self.fits_targets(c.kind, targets, source)
                }
                _ => false,
            }),
            Action::Take(i) => packed(i).is_some_and(|o| match o.item {
                Item::Consumable(_) => false,
                item => self.has_room_for(&item),
            }),
            Action::SkipPack => in_phase(Phase::Pack),
            Action::MoveJoker { from, to } => {
                !in_phase(Phase::Over) && usize::from(from.max(to)) < state.jokers.len()
            }
            Action::MoveCard { from, to } => usize::from(from.max(to)) < state.hand.len(),
        }
    }

    /// Performs an action and everything that follows until the next decision.
    pub fn step(&mut self, action: Action) -> Result<(), Illegal> {
        if !self.is_legal(action) {
            return Err(Illegal);
        }
        match action {
            Action::SelectBlind => self.select_blind(),
            Action::SkipBlind => self.skip_blind(),
            Action::RerollBoss => self.reroll_boss(),
            Action::Play(cards) => self.play(cards),
            Action::Discard(cards) => self.discard(cards),
            Action::CashOut => self.cash_out(),
            Action::LeaveShop => self.leave_shop(),
            Action::Reroll => self.reroll_shop(),
            Action::Buy(i) => self.buy(usize::from(i)),
            Action::BuyAndUse(i) => {
                let offer = self.shop.items.remove(usize::from(i));
                self.state.dollars -= i64::from(offer.cost);
                if let Item::Consumable(card) = offer.item {
                    self.use_consumable(card.kind, 0);
                    self.release_consumable(card.kind);
                }
            }
            Action::Redeem(i) => self.redeem(usize::from(i)),
            Action::Open(i) => self.buy_pack(usize::from(i)),
            Action::SellJoker(i) => self.sell_joker(usize::from(i)),
            Action::SellConsumable(i) => self.sell_consumable(usize::from(i)),
            Action::Use {
                index,
                targets,
                source,
            } => {
                let targets = self.move_source(targets, source);
                let card = self.state.consumables.remove(usize::from(index));
                self.use_consumable(card.kind, targets);
                if card.negative {
                    self.state.consumable_slots -= 1;
                }
                self.release_consumable(card.kind);
                self.refresh_debuffs();
                self.check_disabled_blind();
                self.check_empty();
            }
            Action::UsePack {
                index,
                targets,
                source,
            } => {
                let targets = self.move_source(targets, source);
                let pack = self.pack.as_mut().expect("an open pack");
                if let Item::Consumable(card) = pack.cards.remove(usize::from(index)).item {
                    self.use_consumable(card.kind, targets);
                    self.release_consumable(card.kind);
                }
                self.pack_card_taken();
            }
            Action::Take(i) => {
                let pack = self.pack.as_mut().expect("an open pack");
                match pack.cards.remove(usize::from(i)).item {
                    Item::Joker(joker) => self.gain_joker(joker),
                    Item::Card(card) => self.gain_card(card),
                    Item::Consumable(_) => {}
                }
                self.pack_card_taken();
            }
            Action::SkipPack => self.skip_pack(),
            Action::MoveJoker { from, to } => {
                let joker = self.state.jokers.remove(usize::from(from));
                self.state.jokers.insert(usize::from(to), joker);
            }
            Action::MoveCard { from, to } => {
                let card = self.state.hand.remove(usize::from(from));
                self.state.hand.insert(usize::from(to), card);
            }
        }
        Ok(())
    }

    /// Moves the card that Death copies to the right end. Returns the new positions of the targets.
    fn move_source(&mut self, targets: Cards, source: Option<u8>) -> Cards {
        let Some(source) = source else { return targets };
        let card = self.state.hand.remove(usize::from(source));
        self.state.hand.push(card);
        let left = targets & ((1 << source) - 1);
        let right = targets & !((2 << source) - 1);
        left | right >> 1 | 1 << (self.state.hand.len() - 1)
    }

    /// Collects all legal actions except moving cards and jokers. With `source`, Death lists both directions.
    pub fn legal_actions(&self, actions: &mut Vec<Action>) {
        actions.clear();
        if self.phase == Phase::Hand {
            self.selections(1, 5, |cards| actions.push(Action::Play(cards)));
            if self.state.discards_left > 0 {
                self.selections(1, 5, |cards| actions.push(Action::Discard(cards)));
            }
        }
        let mut add = |action| {
            if self.is_legal(action) {
                actions.push(action);
            }
        };
        match self.phase {
            Phase::Over => return,
            Phase::Blind => {
                add(Action::SelectBlind);
                add(Action::SkipBlind);
                add(Action::RerollBoss);
            }
            Phase::Hand => {}
            Phase::CashOut => add(Action::CashOut),
            Phase::Shop => {
                add(Action::LeaveShop);
                add(Action::Reroll);
                for i in 0..self.shop.items.len() as u8 {
                    add(Action::Buy(i));
                    add(Action::BuyAndUse(i));
                }
                (0..self.shop.vouchers.len() as u8).for_each(|i| add(Action::Redeem(i)));
                (0..self.shop.packs.len() as u8).for_each(|i| add(Action::Open(i)));
            }
            Phase::Pack => {
                add(Action::SkipPack);
                let cards = self.pack.iter().flat_map(|p| &p.cards);
                for (offer, index) in cards.zip(0u8..) {
                    match offer.item {
                        Item::Consumable(card) => {
                            self.uses(card.kind, |targets, source| {
                                add(Action::UsePack {
                                    index,
                                    targets,
                                    source,
                                });
                            });
                        }
                        _ => add(Action::Take(index)),
                    }
                }
            }
        }
        (0..self.state.jokers.len() as u8).for_each(|i| add(Action::SellJoker(i)));
        for (card, index) in self.state.consumables.iter().zip(0u8..) {
            add(Action::SellConsumable(index));
            self.uses(card.kind, |targets, source| {
                add(Action::Use {
                    index,
                    targets,
                    source,
                })
            });
        }
    }

    /// All selections of cards of this size that contain the forced cards.
    fn selections(&self, least: u32, most: u32, mut visit: impl FnMut(Cards)) {
        let n = self.state.hand.len() as u32;
        let forced = self.forced_cards();
        for size in least..=most.min(n) {
            // Steps through all numbers with `size` bits (Gosper's hack).
            let mut cards = (1u64 << size) - 1;
            while cards >> n == 0 {
                if cards & forced == forced {
                    visit(cards);
                }
                let low = cards.isolate_lowest_one();
                let next = cards + low;
                cards = ((next ^ cards) / low) >> 2 | next;
            }
        }
    }

    fn uses(&self, kind: ConsumableKind, mut visit: impl FnMut(Cards, Option<u8>)) {
        let (least, most) = kind.targets();
        if most == 0 {
            visit(0, None);
        } else if self.has_open_hand() {
            self.selections(least, most, |cards| {
                if kind == ConsumableKind::Death {
                    positions(cards).for_each(|i| visit(cards, Some(i as u8)));
                } else {
                    visit(cards, None);
                }
            });
        }
    }

    /// Puts the jokers into this order, given as their current positions.
    pub fn arrange_jokers(&mut self, order: &[usize]) {
        let jokers = &mut self.state.jokers;
        assert_eq!(order.len(), jokers.len(), "every joker needs a place");
        assert!(
            (0..order.len()).all(|i| order.contains(&i)),
            "every joker needs one place"
        );
        *jokers = order.iter().map(|&i| jokers[i]).collect();
    }

    // Help from outside the rules, for tests and training scenarios --------------------------------------------------

    /// Adds a joker like the game's `add_joker`.
    pub fn grant_joker(&mut self, kind: JokerKind, edition: Edition) {
        let mut joker = self.new_joker(kind);
        joker.edition = edition;
        joker.set_cost(self.inflation, self.discount);
        self.gain_joker(joker);
    }

    pub fn grant_consumable(&mut self, kind: ConsumableKind) {
        self.gain_consumable(kind);
    }

    /// Adds a tag as if a blind had been skipped for it; `hand` is for Orbital Tags.
    pub fn grant_tag(&mut self, kind: TagKind, hand: Option<Hand>) {
        self.add_tag(Tag { kind, hand });
    }

    /// Applies a voucher without buying it.
    pub fn grant_voucher(&mut self, kind: VoucherKind) {
        self.apply_voucher(kind);
    }

    /// Replaces the random numbers, so that everything that is not decided yet comes out differently. The cards that
    /// lie face down and the order of the deck stay.
    pub fn reseed(&mut self, seed: &str) {
        self.rng = crate::Rng::new(seed);
    }

    pub fn grant_dollars(&mut self, dollars: i64) {
        self.state.dollars += dollars;
    }

    pub fn grant_levels(&mut self, hand: Hand, levels: i32) {
        self.state.hands[hand as usize].level_up(hand, levels);
    }
}
