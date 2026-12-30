//! What the network sees and what it can do. Everything comes from the [`View`] of a player and from the engine's
//! measurements, which come from the same view.

use crate::Profile;
use balatro_engine::{Appraisal, Appraised, Choice, Judged, View};
use balatro_exact::*;

/// Things that can be bought, used or sold at once.
pub const TOKENS: usize = 24;
/// Numbers about each of them.
pub const TOKEN_FEATURES: usize = 66;
/// Numbers about everything else.
pub const GLOBAL_FEATURES: usize = 389;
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
const HAND: usize = CARD + 13;
const DISCARD: usize = HAND + Hand::ALL.len();
/// How many different things there are.
pub const KINDS: usize = DISCARD + 2;

/// Plays and discards among the tokens.
const CHOICES: usize = 8;

/// Where a thing lies.
#[derive(Clone, Copy)]
enum Place {
    Joker,
    Consumable,
    Item,
    Voucher,
    Pack,
    PackCard,
    /// A play or discard.
    Choice = 60,
}

/// Columns of the numbers about a thing, after six for its place; 60 is the place of plays and discards.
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
    pub const CARDS: usize = 61;
    pub const FACES: usize = 62;
    pub const RANK: usize = 63;
    pub const JUDGED: usize = 64; // and 65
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

    /// Finishes a token. Things beyond the last token cannot be seen, which takes much more than usual.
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
        // The game derives the numbers of these from everything else in every frame, so they say nothing new, and here
        // they are not always up to date.
        let derived = matches!(
            joker.kind,
            JokerKind::Throwback
                | JokerKind::JokerStencil
                | JokerKind::Swashbuckler
                | JokerKind::DriversLicense
                | JokerKind::SteelJoker
                | JokerKind::StoneJoker
                | JokerKind::Cloud9
        );
        if !derived {
            self.set(MULT, log(joker.mult) / 3.0);
            self.set(X_MULT, joker.x_mult - 1.0);
            self.set(CHIPS, log(joker.chips) / 5.0);
            self.set(COUNTER, f64::from(joker.counter) / 10.0);
        }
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

    /// Describes a decision. `choices` are the plays and discards to choose from, first the engine's own; empty outside of
    /// a hand. `judged` are win chances of actions between two rounds, first of going on, or empty.
    pub fn new(
        view: &View,
        known: &Appraisal,
        choices: &[Choice],
        judged: &[Judged],
        profile: &Profile,
    ) -> Self {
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
        writer.choices(choices);
        writer.things(known);
        observation.mark_best();
        observation.general(view);
        let general = observation.judge(judged);
        observation.describe(view, known, profile, &suits, &ranks, general);
        observation
    }

    /// Marks the thing that the engine values most.
    fn mark_best(&mut self) {
        let net = |i: usize| self.tokens[i * TOKEN_FEATURES + column::NET];
        let offers = (0..self.count).filter(|&i| {
            let row = &self.tokens[i * TOKEN_FEATURES..];
            let offered = [Place::Item, Place::Voucher, Place::Pack, Place::PackCard];
            offered.into_iter().any(|place| row[place as usize] > 0.0)
        });
        let best = offers
            .filter(|&i| net(i) > 0.0)
            .max_by(|&a, &b| net(a).total_cmp(&net(b)));
        if let Some(best) = best {
            self.tokens[best * TOKEN_FEATURES + column::TOP] = 1.0;
        }
    }

    /// Writes how much better than going on every action is judged. Returns the numbers for the actions without a token:
    /// whether anything was judged, going on, skipping the blind and a reroll.
    fn judge(&mut self, judged: &[Judged]) -> [f64; 4] {
        let Some(first) = judged.first() else {
            return [0.0; 4];
        };
        let better = |other: &Judged| f64::from(other.value - first.value);
        // The best joker to buy decides what selling another one for it is worth.
        let find = |action: &Action| {
            let same = judged[1..].iter().filter(|other| other.action == *action);
            same.map(better).max_by(f64::total_cmp)
        };
        for at in 0..self.count {
            for k in 0..2 {
                let found = self.actions[2 * at + k].as_ref().and_then(find);
                if let Some(value) = found {
                    let number = &mut self.tokens[at * TOKEN_FEATURES + column::JUDGED + k];
                    *number = value.clamp(-8.0, 8.0) as f32;
                }
            }
        }
        let general = |action| find(&action).unwrap_or(0.0);
        [
            1.0,
            f64::from(first.value) / 2.0,
            general(Action::SkipBlind),
            general(Action::Reroll),
        ]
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
        judged: [f64; 4],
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

        let phase = [Phase::Blind, Phase::Shop, Phase::Pack, Phase::Hand];
        one_of(&mut push, 4, phase.iter().position(|p| *p == view.phase()));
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

        // The current hand.
        let playing = view.phase() == Phase::Hand;
        let now = |value: f64| if playing { value } else { 0.0 };
        let blind = &state.blind;
        push(now(state.chips / blind.chips.max(1.0)));
        push(now((blind.chips - state.chips).max(1.0).ln() / 10.0));
        push(now(of(state.hands_left) / 5.0));
        push(now(of(state.discards_left) / 5.0));
        push(now(of(state.round_hands_played) / 5.0));
        push(now(of(state.round_discards_used) / 5.0));
        push(now(flag(blind.disabled)));
        push(now(view.hand().len() as f64 / 10.0));
        push(now(view.hand().iter().filter(|c| c.is_none()).count()
            as f64
            / 5.0));
        push(now(view.deck_size() as f64 / 52.0));
        push(now(flag(blind.only_hand.is_some())));
        // Hands that The Eye does not allow any more, or the only one that The Mouth allows.
        for hand in Hand::ALL {
            let used = blind.hands >> hand as u8 & 1 != 0;
            push(now(flag(used || blind.only_hand == Some(hand))));
        }
        judged.into_iter().for_each(&mut push);
        assert_eq!(at, GLOBAL_FEATURES, "every number has its place");
    }
}

impl Writer<'_> {
    fn choices(&mut self, choices: &[Choice]) {
        use column::*;
        let Some(first) = choices.first() else { return };
        // The engine's choice, then those with the best chances.
        let mut others: Vec<&Choice> = choices[1..].iter().collect();
        others.sort_by(|a, b| b.value.total_cmp(&a.value));
        let state = self.view.state();
        let need = (state.blind.chips - state.chips).max(1.0);
        for (i, choice) in std::iter::once(first)
            .chain(others)
            .take(CHOICES)
            .enumerate()
        {
            let (Action::Play(cards) | Action::Discard(cards)) = choice.action else {
                continue;
            };
            let count = f64::from(cards.count_ones());
            self.set(CARDS, count / 5.0);
            let hand = self.view.hand().iter().enumerate();
            let chosen = hand.filter(|(i, _)| cards >> i & 1 != 0);
            let (mut ranks, mut faces) = (0.0, 0.0);
            let row = self.observation.count * TOKEN_FEATURES;
            for card in chosen.filter_map(|(_, card)| card.as_ref()) {
                let mut add = |column: usize| self.observation.tokens[row + column] += 0.2;
                add(SUIT + card.suit as usize);
                if card.enhancement != Enhancement::None {
                    add(ENHANCEMENT + card.enhancement as usize - 1);
                }
                if card.seal != Seal::None {
                    add(SEAL + card.seal as usize - 1);
                }
                if card.edition != Edition::None {
                    add(EDITION + card.edition as usize - 1);
                }
                ranks += f64::from(card.rank) / 14.0;
                faces += flag((11..=13).contains(&card.rank));
            }
            self.set(RANK, ranks / count);
            self.set(FACES, faces / 5.0);
            self.set(TOP, flag(i == 0));
            let (mut kind, mut reach) = (DISCARD, 0.0);
            if choice.is_play() {
                kind = choice.hand.map_or(DISCARD + 1, |hand| HAND + hand as usize);
                reach = (choice.expected.max(1.0) / need).ln() / 2.0;
            }
            if let Some(hand) = choice.hand {
                let level = &state.hands[hand as usize];
                self.set(LEVEL, f64::from(level.level) / 10.0);
                self.set(BEST, self.hands[hand as usize]);
                self.set(PLAYED, f64::from(level.played) / self.played);
            }
            let known = Appraised {
                log: choice.expected.ln_1p() / 5.0,
                dollars: choice.dollars,
                swap_log: reach,
                value: 20.0 * choice.value,
                ..Appraised::default()
            };
            self.finish(kind, Place::Choice, &known, [Some(choice.action), None]);
        }
    }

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
            // Amber Acorn hides which joker lies where, so one that cannot be sold could be anywhere.
            let sure = !joker.face_down || state.jokers.iter().all(|j| !j.eternal);
            let sell = (sure && !joker.eternal).then_some(Action::SellJoker(i as u8));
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
