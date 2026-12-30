//! What the network sees and what it can do. Everything comes from the [`View`] of a player and from the engine's
//! measurements, which come from the same view.

use crate::Profile;
use balatro_engine::{Appraisal, Appraised, View};
use balatro_exact::*;

/// Things that can be bought, used or sold at once.
pub const TOKENS: usize = 24;
/// Numbers about each of them.
pub const TOKEN_FEATURES: usize = 60;
/// Numbers about everything else.
pub const GLOBAL_FEATURES: usize = 361;
/// Two actions per token, then those that belong to none.
pub const ACTIONS: usize = 2 * TOKENS + 6;

const SELECT: usize = 2 * TOKENS;
const SKIP: usize = SELECT + 1;
const REROLL_BOSS: usize = SELECT + 2;
const REROLL: usize = SELECT + 3;
const LEAVE: usize = SELECT + 4;
const SKIP_PACK: usize = SELECT + 5;

/// Numbers of the different things; 0 means no thing.
const JOKER: usize = 1;
const CONSUMABLE: usize = JOKER + JokerKind::ALL.len();
const VOUCHER: usize = CONSUMABLE + ConsumableKind::ALL.len();
const PACK: usize = VOUCHER + VoucherKind::ALL.len();
const CARD: usize = PACK + 15;
/// How many different things there are.
pub const KINDS: usize = CARD + 13;

/// Where a thing lies.
#[derive(Clone, Copy)]
enum Place {
    Joker,
    Consumable,
    Item,
    Voucher,
    Pack,
    PackCard,
}

/// Columns of the numbers about a thing, after six for its place.
mod column {
    pub const COST: usize = 6;
    pub const SELL: usize = 7;
    pub const LEGAL: usize = 8; // and 9
    pub const COUPONED: usize = 10;
    pub const ROOM: usize = 11;
    pub const EDITION: usize = 12; // to 15
    pub const ETERNAL: usize = 16;
    pub const PERISHABLE: usize = 17;
    pub const RENTAL: usize = 18;
    pub const PINNED: usize = 19;
    pub const DEBUFF: usize = 20;
    pub const PERISH: usize = 21;
    pub const MULT: usize = 22;
    pub const X_MULT: usize = 23;
    pub const CHIPS: usize = 24;
    pub const COUNTER: usize = 25;
    pub const EXTRA_VALUE: usize = 26;
    pub const LOG: usize = 27;
    pub const SWAP: usize = 28;
    pub const VICTIM: usize = 29;
    pub const DOLLARS: usize = 30;
    pub const SIDE: usize = 31;
    pub const VALUE: usize = 32;
    pub const NET: usize = 33;
    pub const GOOD: usize = 34;
    pub const TARGETS: usize = 35;
    pub const LEVEL: usize = 36;
    pub const BEST: usize = 37;
    pub const SUIT: usize = 38; // to 41
    pub const ENHANCEMENT: usize = 42; // to 49
    pub const SEAL: usize = 50; // to 53
    pub const SUIT_SHARE: usize = 54;
    pub const OWNED: usize = 55;
    pub const LEFT: usize = 56;
    pub const INTEREST: usize = 57;
    pub const TOP: usize = 58;
    pub const PLAYED: usize = 59;
}

/// One decision as numbers.
#[derive(Clone, PartialEq, Debug)]
pub struct Observation {
    /// How many tokens there are.
    pub count: usize,
    pub kinds: [u16; TOKENS],
    /// `TOKEN_FEATURES` numbers for every token.
    pub tokens: [f32; TOKENS * TOKEN_FEATURES],
    pub globals: [f32; GLOBAL_FEATURES],
    /// What every action of the network does, `None` where it is not possible.
    pub actions: [Option<Action>; ACTIONS],
}

/// The most probable of the possible actions.
pub fn best_legal(logits: &[f32; ACTIONS], actions: &[Option<Action>; ACTIONS]) -> Option<usize> {
    let legal = (0..ACTIONS).filter(|&i| actions[i].is_some());
    legal.max_by(|&a, &b| logits[a].total_cmp(&logits[b]).then(b.cmp(&a)))
}

/// Compresses big numbers of both signs.
fn log(x: f64) -> f64 {
    x.signum() * x.abs().ln_1p()
}

fn flag(x: bool) -> f64 {
    f64::from(u8::from(x))
}

fn suits_and_ranks(cards: &[Card]) -> ([f64; 4], [f64; 13]) {
    let (mut suits, mut ranks) = ([0.0; 4], [0.0; 13]);
    for card in cards.iter().filter(|c| c.enhancement != Enhancement::Stone) {
        suits[card.suit as usize] += 1.0;
        ranks[usize::from(card.rank) - 2] += 1.0;
    }
    (suits, ranks)
}

struct Writer<'a> {
    observation: &'a mut Observation,
    view: &'a View,
    suits: [f64; 4],
    hands: [f64; 12],
    played: f64,
}

impl Writer<'_> {
    fn set(&mut self, column: usize, value: f64) {
        let row = self.observation.count * TOKEN_FEATURES;
        self.observation.tokens[row + column] = value.clamp(-8.0, 8.0) as f32;
    }

    /// Finishes a token. Things beyond the last token cannot be seen, which takes 19 more than usual.
    fn finish(&mut self, kind: usize, place: Place, known: &Appraised, legal: [Option<Action>; 2]) {
        use column::*;
        self.set(place as usize, 1.0);
        self.set(LOG, known.log);
        self.set(SWAP, known.swap_log);
        self.set(DOLLARS, known.dollars / 3.0);
        self.set(SIDE, known.side / 10.0);
        self.set(VALUE, known.value / 20.0);
        self.set(NET, known.net / 20.0);
        self.set(GOOD, flag(known.net > 0.0));
        let targets = known.targets.map_or(0, |(cards, _)| cards.count_ones());
        self.set(TARGETS, f64::from(targets) / 3.0);
        let at = self.observation.count;
        for (k, action) in legal.into_iter().enumerate() {
            self.set(LEGAL + k, flag(action.is_some()));
            self.observation.actions[2 * at + k] = action;
        }
        self.observation.kinds[at] = kind as u16;
        self.observation.count += 1;
    }

    fn is_full(&self) -> bool {
        self.observation.count == TOKENS
    }

    fn edition(&mut self, edition: Edition) {
        if edition != Edition::None {
            self.set(column::EDITION + edition as usize - 1, 1.0);
        }
    }

    fn price(&mut self, cost: i32) {
        let state = self.view.state();
        let interest =
            |dollars: i64| state.interest_cap.min(dollars.max(0)) / 5 * state.interest_amount;
        let left = state.dollars - i64::from(cost);
        self.set(column::COST, f64::from(cost) / 10.0);
        self.set(column::LEFT, left as f64 / 25.0);
        let lost = interest(state.dollars) - interest(left);
        self.set(column::INTEREST, lost as f64 / 5.0);
    }

    /// Returns its number.
    fn joker(&mut self, joker: &Joker) -> usize {
        use column::*;
        self.edition(joker.edition);
        self.set(SELL, f64::from(joker.sell_cost) / 10.0);
        self.set(ETERNAL, flag(joker.eternal));
        self.set(PERISHABLE, flag(joker.perishable));
        self.set(RENTAL, flag(joker.rental));
        self.set(PINNED, flag(joker.pinned));
        self.set(DEBUFF, flag(joker.debuff));
        self.set(PERISH, f64::from(joker.perish_tally) / 5.0);
        self.set(MULT, log(joker.mult) / 3.0);
        self.set(X_MULT, joker.x_mult - 1.0);
        self.set(CHIPS, log(joker.chips) / 5.0);
        self.set(COUNTER, f64::from(joker.counter) / 10.0);
        self.set(EXTRA_VALUE, f64::from(joker.extra_value) / 10.0);
        let jokers = self.view.state().jokers.iter();
        let same = jokers.filter(|j| j.kind == joker.kind && j.id != joker.id);
        self.set(OWNED, same.count() as f64);
        JOKER + joker.kind as usize
    }

    fn consumable(&mut self, card: &Consumable) -> usize {
        use column::*;
        if card.negative {
            self.edition(Edition::Negative);
        }
        self.set(SELL, f64::from(card.sell_cost) / 10.0);
        self.set(DEBUFF, flag(card.debuff));
        if let Some(hand) = card.kind.info().hand {
            let level = &self.view.state().hands[hand as usize];
            self.set(LEVEL, f64::from(level.level) / 10.0);
            self.set(BEST, self.hands[hand as usize]);
            self.set(PLAYED, f64::from(level.played) / self.played);
        }
        if let Some(suit) = card.kind.suit() {
            self.set(SUIT_SHARE, self.suits[suit as usize]);
        }
        let own = self.view.state().consumables.iter();
        let same = own.filter(|c| c.kind == card.kind && c.id != card.id);
        self.set(OWNED, same.count() as f64);
        CONSUMABLE + card.kind as usize
    }

    fn card(&mut self, card: &Card) -> usize {
        use column::*;
        self.edition(card.edition);
        self.set(SUIT + card.suit as usize, 1.0);
        self.set(SUIT_SHARE, self.suits[card.suit as usize]);
        if card.enhancement != Enhancement::None {
            self.set(ENHANCEMENT + card.enhancement as usize - 1, 1.0);
        }
        if card.seal != Seal::None {
            self.set(SEAL + card.seal as usize - 1, 1.0);
        }
        CARD + usize::from(card.rank) - 2
    }

    fn item(&mut self, item: &Item) -> usize {
        self.set(column::ROOM, flag(self.view.has_room(item)));
        match item {
            Item::Joker(joker) => self.joker(joker),
            Item::Consumable(card) => self.consumable(card),
            Item::Card(card) => self.card(card),
        }
    }
}

/// Number of a pack: its set and size, without its picture.
fn pack_kind(kind: PackKind) -> usize {
    let info = kind.info();
    let size = if info.name.starts_with("Mega") {
        2
    } else {
        usize::from(info.name.starts_with("Jumbo"))
    };
    PACK + 3 * info.set as usize + size
}

impl Observation {
    /// An observation with everything 0.
    pub fn empty() -> Self {
        Observation {
            count: 0,
            kinds: [0; TOKENS],
            tokens: [0.0; TOKENS * TOKEN_FEATURES],
            globals: [0.0; GLOBAL_FEATURES],
            actions: [None; ACTIONS],
        }
    }

    /// Describes a decision before a blind, in a shop or about a pack.
    pub fn new(view: &View, known: &Appraisal, profile: &Profile) -> Self {
        let mut observation = Observation::empty();
        let state = view.state();
        let (suits, ranks) = suits_and_ranks(view.all_cards());
        let cards = view.all_cards().len().max(1) as f64;
        let played: u32 = state.hands.iter().map(|hand| hand.played).sum();
        let mut writer = Writer {
            observation: &mut observation,
            view,
            suits: suits.map(|n| n / cards),
            hands: known.hands,
            played: f64::from(played.max(1)),
        };
        writer.things(known);
        observation.mark_best();
        observation.general(view);
        observation.describe(view, known, profile, &suits, &ranks);
        observation
    }

    /// Marks the thing that the engine values most.
    fn mark_best(&mut self) {
        let net = |i: usize| self.tokens[i * TOKEN_FEATURES + column::NET];
        let offers = (0..self.count).filter(|&i| {
            let row = &self.tokens[i * TOKEN_FEATURES..];
            row[Place::Joker as usize] == 0.0 && row[Place::Consumable as usize] == 0.0
        });
        let best = offers
            .filter(|&i| net(i) > 0.0)
            .max_by(|&a, &b| net(a).total_cmp(&net(b)));
        if let Some(best) = best {
            self.tokens[best * TOKEN_FEATURES + column::TOP] = 1.0;
        }
    }

    /// The actions that belong to no token.
    fn general(&mut self, view: &View) {
        let mut allow = |at: usize, possible: bool, action| {
            self.actions[at] = possible.then_some(action);
        };
        match view.phase() {
            Phase::Blind => {
                allow(SELECT, true, Action::SelectBlind);
                allow(SKIP, view.blinds().next != Slot::Boss, Action::SkipBlind);
                allow(REROLL_BOSS, view.can_reroll_boss(), Action::RerollBoss);
            }
            Phase::Shop => {
                let cost = view.state().reroll_cost;
                allow(REROLL, view.can_pay(cost), Action::Reroll);
                allow(LEAVE, true, Action::LeaveShop);
            }
            Phase::Pack => allow(SKIP_PACK, true, Action::SkipPack),
            _ => {}
        }
    }

    fn describe(
        &mut self,
        view: &View,
        known: &Appraisal,
        profile: &Profile,
        suits: &[f64; 4],
        ranks: &[f64; 13],
    ) {
        let state = view.state();
        let mut at = 0;
        let mut push = |value: f64| {
            self.globals[at] = value.clamp(-8.0, 8.0) as f32;
            at += 1;
        };
        fn one_of(push: &mut impl FnMut(f64), n: usize, chosen: Option<usize>) {
            (0..n).for_each(|i| push(flag(chosen == Some(i))));
        }
        fn of(x: impl Into<f64>) -> f64 {
            x.into()
        }

        let phase = [Phase::Blind, Phase::Shop, Phase::Pack];
        one_of(&mut push, 3, phase.iter().position(|p| *p == view.phase()));
        push(of(state.ante) / 8.0);
        one_of(&mut push, 9, Some(state.ante.clamp(0, 8) as usize));
        // The blind that comes next: in a shop it is not chosen yet.
        let blinds = view.blinds();
        let done = |s: BlindState| matches!(s, BlindState::Defeated | BlindState::Skipped);
        let next = Slot::ALL
            .into_iter()
            .find(|s| !done(blinds.states[*s as usize]))
            .unwrap_or(Slot::Boss);
        one_of(&mut push, 3, Some(next as usize));
        push(of(state.round) / 24.0);

        let dollars = state.dollars as f64;
        push(dollars / 25.0);
        push(log(dollars) / 5.0);
        let interest = state.dollars.clamp(0, state.interest_cap.max(0)) / 5;
        push((interest * state.interest_amount) as f64 / 5.0);
        push(state.bankrupt_at as f64 / 20.0);
        push(state.interest_cap as f64 / 100.0);
        push(state.interest_amount as f64);
        push(of(state.reroll_cost) / 10.0);
        push(flag(view.can_pay(state.reroll_cost)));
        push(of(state.free_rerolls));
        push(of(state.hands_per_round) / 5.0);
        push(of(state.discards_per_round) / 5.0);
        push(of(state.hand_size) / 10.0);
        push(of(state.joker_slots) / 5.0);
        push(of(view.free_joker_slots()) / 5.0);
        push(state.jokers.len() as f64 / 5.0);
        push(of(state.consumable_slots) / 3.0);
        push(of(view.free_consumable_slots()) / 3.0);
        push(of(state.skips) / 5.0);
        push(state.probability - 1.0);

        // How strong the build is against what comes.
        let boss = blinds.kinds[Slot::Boss as usize].info();
        let base = view.boss_chips() / boss.mult.max(2.0);
        let needed = base * blinds.kinds[next as usize].info().mult;
        let round = known.log + (of(state.hands_per_round.max(1)) * 0.75).ln();
        push(known.log / 10.0);
        push(known.later_log / 10.0);
        push(known.spread);
        push(known.dollars / 3.0);
        push(needed.ln() / 10.0);
        push(view.boss_chips().ln() / 10.0);
        push((round - needed.ln()) / 2.0);
        push((round - view.boss_chips().ln()) / 2.0);
        push((round - 100_000f64.ln()) / 4.0);
        for limit in [0.5, 1.0, 2.0, 3.0, 6.0] {
            push(flag(known.strength > limit));
        }

        let played: u32 = state.hands.iter().map(|hand| hand.played).sum();
        for (i, hand) in state.hands.iter().enumerate() {
            push(of(hand.level - 1) / 5.0);
            push(of(hand.played) / of(played.max(1)));
            push(known.hands[i]);
        }

        let cards = view.all_cards();
        push(cards.len() as f64 / 52.0);
        suits.iter().for_each(|n| push(n / 13.0));
        ranks.iter().for_each(|n| push(n / 4.0));
        let count = |has: &dyn Fn(&Card) -> bool| cards.iter().filter(|c| has(c)).count() as f64;
        for enhancement in &Enhancement::ALL[1..] {
            push(count(&|c| c.enhancement == *enhancement) / 5.0);
        }
        for seal in [Seal::Gold, Seal::Red, Seal::Blue, Seal::Purple] {
            push(count(&|c| c.seal == seal) / 3.0);
        }
        for edition in [Edition::Foil, Edition::Holographic, Edition::Polychrome] {
            push(count(&|c| c.edition == edition) / 3.0);
        }

        for voucher in VoucherKind::ALL {
            push(flag(state.vouchers.has(voucher)));
        }
        one_of(&mut push, 8, Some(usize::from(state.stake) - 1));
        one_of(&mut push, BackKind::ALL.len(), Some(state.back as usize));
        let boss = blinds.kinds[Slot::Boss as usize];
        one_of(&mut push, BlindKind::ALL.len(), Some(boss as usize));

        // Tags for skipping the next blind and the one after it.
        let tags = view.skip_tags();
        let tag = tags.get(next as usize).copied().flatten();
        let after = tags.get(next as usize + 1).copied().flatten();
        one_of(&mut push, TagKind::ALL.len(), tag.map(|t| t.kind as usize));
        one_of(
            &mut push,
            TagKind::ALL.len(),
            after.map(|t| t.kind as usize),
        );
        let hand = tag.and_then(|t| t.hand);
        one_of(&mut push, 12, hand.map(|hand| hand as usize));
        for kind in TagKind::ALL {
            push(view.tags().iter().filter(|t| t.kind == kind).count() as f64);
        }

        let pack = view.open_pack();
        push(pack.map_or(0.0, |(_, choices)| f64::from(choices) / 2.0));
        one_of(&mut push, 5, pack.map(|(kind, _)| kind.info().set as usize));
        profile.write(|value| push(f64::from(value)));
        assert_eq!(at, GLOBAL_FEATURES, "every number has its place");
    }
}

impl Writer<'_> {
    fn things(&mut self, known: &Appraisal) {
        let view = self.view;
        let state = view.state();
        let offers = known.items.iter().chain(&known.pack);
        let victim = offers.filter_map(|offer| offer.victim).next();
        let in_shop = view.phase() == Phase::Shop;
        // What is offered comes first, so that it is always seen.
        for (i, (offer, own)) in view.shop_items().iter().zip(&known.items).enumerate() {
            if self.is_full() {
                return;
            }
            let at = i as u8;
            let paid = in_shop && view.can_pay(offer.cost);
            let buy = (paid && view.has_room(&offer.item)).then_some(Action::Buy(at));
            let usable = paid && view.is_item_usable(i);
            let kind = self.item(&offer.item);
            self.price(offer.cost);
            self.set(column::COUPONED, flag(offer.couponed));
            let legal = [buy, usable.then_some(Action::BuyAndUse(at))];
            self.finish(kind, Place::Item, own, legal);
        }
        for (i, (offer, own)) in view.shop_vouchers().iter().zip(&known.vouchers).enumerate() {
            if self.is_full() {
                return;
            }
            // Unlike other cards, a voucher needs a balance even if it were free.
            let paid = i64::from(offer.cost) <= state.dollars - state.bankrupt_at;
            self.price(offer.cost);
            let legal = [paid.then_some(Action::Redeem(i as u8)), None];
            let kind = VOUCHER + offer.kind as usize;
            self.finish(kind, Place::Voucher, own, legal);
        }
        for (i, (offer, own)) in view.shop_packs().iter().zip(&known.packs).enumerate() {
            if self.is_full() {
                return;
            }
            let paid = view.can_pay(offer.cost);
            self.price(offer.cost);
            self.set(column::COUPONED, flag(offer.couponed));
            let legal = [paid.then_some(Action::Open(i as u8)), None];
            self.finish(pack_kind(offer.kind), Place::Pack, own, legal);
        }
        for (i, (offer, own)) in view.pack().iter().zip(&known.pack).enumerate() {
            if self.is_full() {
                return;
            }
            let index = i as u8;
            let action = match offer.item {
                Item::Consumable(_) => own.targets.map(|(targets, source)| Action::UsePack {
                    index,
                    targets,
                    source,
                }),
                item => view.has_room(&item).then_some(Action::Take(index)),
            };
            let kind = self.item(&offer.item);
            self.finish(kind, Place::PackCard, own, [action, None]);
        }
        for (i, (joker, own)) in state.jokers.iter().zip(&known.jokers).enumerate() {
            if self.is_full() {
                return;
            }
            let kind = self.joker(joker);
            self.set(column::VICTIM, flag(victim == Some(i)));
            let sell = (!joker.eternal).then_some(Action::SellJoker(i as u8));
            self.finish(kind, Place::Joker, own, [sell, None]);
        }
        for (i, (card, own)) in state.consumables.iter().zip(&known.consumables).enumerate() {
            if self.is_full() {
                return;
            }
            let index = i as u8;
            let kind = self.consumable(card);
            let using = own.targets.map(|(targets, source)| Action::Use {
                index,
                targets,
                source,
            });
            let legal = [using, Some(Action::SellConsumable(index))];
            self.finish(kind, Place::Consumable, own, legal);
        }
    }
}
