use crate::card::{Card, Edition, Enhancement, Rules, Seal, Suit};
use crate::data::{
    BackKind, BlindKind, ConsumableSet, Debuff, Hand, JokerKind, VoucherKind, hand_named, number,
};
use crate::hand::{PokerHand, poker_hand};
use crate::state::{Blind, HandLevel, Joker, RunState};

/// Source of luck. Calls come in the order of the game and carry the keys of its random number streams.
pub trait Dice {
    /// `pseudorandom(key)`: a number in [0, 1). A chance succeeds when the number is below it.
    fn roll(&mut self, key: &'static str) -> f64;
    /// `pseudorandom(key, min, max)`: a whole number, both ends included.
    fn range(&mut self, key: &'static str, min: i32, max: i32) -> i32;
}

/// Every chance fails, unless it is certain, and ranges give their minimum.
pub struct Low;
/// Every chance succeeds and ranges give their maximum.
pub struct High;

impl Dice for Low {
    fn roll(&mut self, _: &'static str) -> f64 {
        0.9999999
    }
    fn range(&mut self, _: &'static str, min: i32, _: i32) -> i32 {
        min
    }
}

impl Dice for High {
    fn roll(&mut self, _: &'static str) -> f64 {
        0.0
    }
    fn range(&mut self, _: &'static str, _: i32, max: i32) -> i32 {
        max
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Score {
    pub hand: Hand,
    pub chips: f64,
    pub mult: f64,
    /// `floor(chips * mult)`.
    pub score: f64,
    /// Dollars won or lost by scoring. The dollar per card that The Tooth takes comes before and is not included.
    pub dollars: i64,
    /// Whether any dice were rolled; if not, the result is certain.
    pub luck: bool,
}

/// A consumable that a joker creates after scoring; the caller has to draw it from the random pool.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Created {
    pub set: ConsumableSet,
    /// The `key_append` given to `create_card`.
    pub key: &'static str,
}

/// Everything a play changes, before it is applied to the state.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// The cards played, after scoring.
    pub played: Vec<Card>,
    /// The cards held, followed by the copies DNA made. Copies still have the id of the original.
    pub held: Vec<Card>,
    pub copies: usize,
    pub jokers: Vec<Joker>,
    /// Indices of jokers that are used up, ascending.
    pub eaten: Vec<usize>,
    /// The hand played, with its new level and counters.
    pub level: HandLevel,
    pub blind: Blind,
    /// The balance after everything is paid.
    pub dollars: i64,
    /// Bits of the played cards that took part in scoring.
    pub scoring: u8,
    /// Bits of the played cards that are destroyed.
    pub destroyed: u8,
    pub created: Vec<Created>,
}

/// What [`RunState::play_hand`] leaves to the caller.
#[derive(Clone, PartialEq, Debug)]
pub struct Played {
    pub score: Score,
    pub created: Vec<Created>,
    pub destroyed: Vec<Card>,
    /// Jokers that are used up; they are already removed.
    pub eaten: Vec<JokerKind>,
}

/// A joker effect: what acts, through Blueprint and Brainstorm, and on whose values.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Act {
    pub kind: JokerKind,
    pub at: usize,
}

/// One joker in the final pass.
#[derive(Clone, Copy, Debug)]
struct Main {
    act: Option<Act>,
    edition: Edition,
    uncommon: bool,
}

/// Evaluates plays of one state. Building it scans the state once, every evaluation is then cheap and leaves the
/// state alone.
#[derive(Debug)]
pub struct Scorer<'a> {
    state: &'a RunState,
    rules: Rules,
    jokers: Vec<Joker>,
    main: Vec<Main>,
    before: Vec<Act>,
    retrigger: Vec<Act>,
    individual: Vec<Act>,
    held: Vec<Act>,
    after: Vec<Act>,
    /// Caino and Glass Joker, which watch destroyed cards.
    destroy: Vec<Act>,
    mimes: u32,
    baseballs: u32,
    matadors: u32,
    sixth_sense: bool,
    raised_fist: bool,
    /// Planets of each hand that Observatory counts.
    observatory: [u8; 12],
    out: Outcome,
}

/// A config number of a joker, looked up at compile time.
macro_rules! cfg {
    ($kind:ident, $key:literal) => {
        const { JokerKind::$kind.number($key) }
    };
}

/// Hand type and bonuses of the jokers that ask for a hand.
#[derive(Clone, Copy)]
struct Typed {
    hands: u16,
    mult: f64,
    chips: f64,
}

const TYPED: [Typed; JokerKind::ALL.len()] = {
    let mut all = [Typed {
        hands: 0,
        mult: 0.0,
        chips: 0.0,
    }; JokerKind::ALL.len()];
    let mut i = 0;
    while i < all.len() {
        let table = JokerKind::ALL[i].info().config;
        if let Some(hand) = hand_named(table, "type") {
            let (mult, chips) = (number(table, "t_mult", 0.0), number(table, "t_chips", 0.0));
            all[i] = Typed {
                hands: hand.bit(),
                mult,
                chips,
            };
        }
        i += 1;
    }
    all
};

/// Follows Blueprint and Brainstorm from joker `i` to the joker that acts, which must be able to.
pub(crate) fn resolve(jokers: &[Joker], mut i: usize) -> Option<Act> {
    for _ in 0..=jokers.len() {
        let joker = jokers.get(i).filter(|j| !j.debuff)?;
        i = match joker.kind {
            JokerKind::Blueprint => i + 1,
            JokerKind::Brainstorm if i == 0 => return None,
            JokerKind::Brainstorm => 0,
            kind => return Some(Act { kind, at: i }),
        };
    }
    None
}

/// Running totals of an evaluation.
struct Tally<'d, D> {
    dice: &'d mut D,
    luck: bool,
    probability: f64,
    chips: f64,
    mult: f64,
    chips_cap: f64,
    /// The balance that jokers see; dollars won arrive only after scoring.
    balance: i64,
    /// Dollars won so far.
    dollars: i64,
    /// Dollars won that Bull and Bootstraps already see.
    dollar_buffer: i64,
    consumable_room: i32,
}

impl<D: Dice> Tally<'_, D> {
    fn chance(&mut self, key: &'static str, odds: f64) -> bool {
        self.luck = true;
        self.dice.roll(key) < self.probability / odds
    }

    fn add_chips(&mut self, chips: f64) {
        self.chips = (self.chips + chips).min(self.chips_cap);
    }

    fn pay(&mut self, dollars: f64) {
        self.dollars += dollars as i64;
        self.dollar_buffer += dollars as i64;
    }

    fn create(&mut self, created: &mut Vec<Created>, set: ConsumableSet, key: &'static str) {
        self.consumable_room -= 1;
        created.push(Created { set, key });
    }
}

fn bits(mask: u8) -> impl Iterator<Item = usize> {
    (0..5).filter(move |i| mask & 1 << i != 0)
}

impl<'a> Scorer<'a> {
    pub fn new(state: &'a RunState) -> Self {
        use JokerKind::*;
        assert!(state.hand.len() <= 64, "at most 64 cards in hand");
        let mut jokers = state.jokers.clone();
        state.refresh(&mut jokers);
        let mut s = Scorer {
            state,
            rules: Rules::new(state),
            main: Vec::with_capacity(jokers.len()),
            before: Vec::new(),
            retrigger: Vec::new(),
            individual: Vec::new(),
            held: Vec::new(),
            after: Vec::new(),
            destroy: Vec::new(),
            mimes: 0,
            baseballs: 0,
            matadors: 0,
            sixth_sense: false,
            raised_fist: false,
            observatory: [0; 12],
            out: Outcome {
                played: Vec::with_capacity(5),
                held: Vec::with_capacity(state.hand.len() + 1),
                copies: 0,
                jokers: Vec::with_capacity(jokers.len()),
                eaten: Vec::new(),
                level: state.hands[0],
                blind: state.blind,
                dollars: 0,
                scoring: 0,
                destroyed: 0,
                created: Vec::new(),
            },
            jokers,
        };
        for (i, joker) in s.jokers.iter().enumerate() {
            let act = resolve(&s.jokers, i);
            s.main.push(Main {
                act,
                edition: if joker.debuff {
                    Edition::None
                } else {
                    joker.edition
                },
                uncommon: joker.kind.info().rarity == 2,
            });
            let Some(act) = act else { continue };
            let copied = act.at != i;
            match act.kind {
                SpaceJoker | ToDoList | DNA => s.before.push(act),
                SpareTrousers | SquareJoker | Runner | MidasMask | Vampire | RideTheBus
                | Obelisk | GreenJoker
                    if !copied =>
                {
                    s.before.push(act)
                }
                SockAndBuskin | HangingChad | Dusk | Hack => s.retrigger.push(act),
                Seltzer => {
                    s.retrigger.push(act);
                    if !copied {
                        s.after.push(act);
                    }
                }
                IceCream if !copied => s.after.push(act),
                LuckyCat | WeeJoker if !copied => s.individual.push(act),
                Hiker | Photograph | EightBall | TheIdol | ScaryFace | SmileyFace
                | GoldenTicket | Scholar | WalkieTalkie | BusinessCard | Fibonacci | EvenSteven
                | OddTodd | GreedyJoker | LustyJoker | WrathfulJoker | GluttonousJoker
                | RoughGem | OnyxAgate | Arrowhead | Bloodstone | AncientJoker | Triboulet => {
                    s.individual.push(act)
                }
                ShootTheMoon | Baron | ReservedParking => s.held.push(act),
                RaisedFist => {
                    s.held.push(act);
                    s.raised_fist = true;
                }
                Mime => s.mimes += const { Mime.number("extra") as u32 },
                BaseballCard => s.baseballs += 1,
                Matador => s.matadors += 1,
                Caino | GlassJoker if !copied => s.destroy.push(act),
                SixthSense if !copied => s.sixth_sense = true,
                _ => {}
            }
        }
        if state.vouchers.has(VoucherKind::Observatory) {
            for card in state.consumables.iter().filter(|c| !c.debuff) {
                if let Some(hand) = card.kind.info().hand {
                    s.observatory[hand as usize] += 1;
                }
            }
        }
        s
    }

    pub fn rules(&self) -> Rules {
        self.rules
    }

    /// Everything the last evaluation changed.
    pub fn outcome(&self) -> &Outcome {
        &self.out
    }

    /// Scores the cards at the positions `play` of the hand, in this order, while the others are held.
    ///
    /// This is what happens from pressing the button to the final score (`evaluate_play`): one hand is used up and
    /// The Tooth takes its dollars. The Hook has to discard its cards before.
    pub fn evaluate<D: Dice>(&mut self, play: &[usize], dice: &mut D) -> Score {
        let hand = &self.state.hand;
        let chosen = play.iter().fold(0u64, |m, &i| m | 1 << i);
        assert!(
            chosen.count_ones() as usize == play.len(),
            "a card is played twice"
        );
        let held = hand
            .iter()
            .enumerate()
            .filter(|(i, _)| chosen & 1 << i == 0);
        self.evaluate_cards(
            play.iter().map(|&i| &hand[i]),
            held.map(|(_, card)| card),
            dice,
        )
    }

    /// Like [`Scorer::evaluate`], but for any cards instead of those in the hand of the state: 1 to 5 to play while
    /// `held` stay in hand. Everything else, like the number of cards in the deck, still comes from the state.
    pub fn evaluate_cards<'c, D: Dice>(
        &mut self,
        play: impl IntoIterator<Item = &'c Card>,
        held: impl IntoIterator<Item = &'c Card>,
        dice: &mut D,
    ) -> Score {
        let state = self.state;
        let rules = self.rules;
        let out = &mut self.out;
        out.eaten.clear();
        out.created.clear();
        out.destroyed = 0;
        out.copies = 0;
        out.jokers.clone_from(&self.jokers);
        out.played.clear();
        out.played.extend(play.into_iter().map(|card| Card {
            played_this_ante: true,
            forced_selection: false,
            face_down: false,
            ..*card
        }));
        out.held.clear();
        out.held.extend(held);
        out.blind = state.blind;
        out.blind.triggered = false;

        let poker = poker_hand(&out.played, rules);
        let hand = poker.hand;
        let stones = (out.played.iter().enumerate())
            .filter(|(_, c)| rules.splash || c.enhancement == Enhancement::Stone)
            .fold(0, |m, (i, _)| m | 1 << i);
        out.scoring = poker.cards | stones;
        out.level = state.hands[hand as usize];
        out.level.played += 1;
        out.level.played_this_round += 1;
        out.level.visible = true;

        let mut t = Tally {
            dice,
            luck: false,
            probability: state.probability,
            chips: 0.0,
            mult: 0.0,
            chips_cap: f64::INFINITY,
            balance: state.dollars,
            dollars: 0,
            dollar_buffer: 0,
            consumable_room: state.consumable_slots - state.consumables.len() as i32,
        };
        if state.blind.is_active(BlindKind::TheTooth) {
            t.balance -= self.out.played.len() as i64;
        }
        let balance = t.balance;
        if self.blind_forbids(hand, &mut t) {
            if self.out.blind.triggered {
                for _ in 0..self.matadors {
                    t.pay(cfg!(Matador, "extra"));
                }
            }
        } else {
            self.score_cards(&poker, &mut t);
        }
        self.after();
        self.out.dollars = balance + t.dollars;

        let score = (t.chips * t.mult).floor();
        Score {
            hand,
            chips: t.chips,
            mult: t.mult,
            score,
            dollars: t.dollars,
            luck: t.luck,
        }
    }

    /// `Blind:debuff_hand`: whether the hand does not score.
    fn blind_forbids<D: Dice>(&mut self, hand: Hand, t: &mut Tally<D>) -> bool {
        let out = &mut self.out;
        let Some(kind) = out.blind.kind.filter(|_| !out.blind.disabled) else {
            return false;
        };
        let forbidden = match kind {
            BlindKind::TheEye => {
                let repeated = out.blind.hands & hand.bit() != 0;
                out.blind.hands |= hand.bit();
                repeated
            }
            BlindKind::TheMouth => *out.blind.only_hand.get_or_insert(hand) != hand,
            BlindKind::TheArm => {
                if out.level.level > 1 {
                    out.blind.triggered = true;
                    out.level.level_up(hand, -1);
                }
                false
            }
            BlindKind::TheOx => {
                if hand == self.state.most_played {
                    out.blind.triggered = true;
                    t.dollars -= t.balance;
                    t.balance = 0;
                }
                false
            }
            _ => match kind.info().debuff {
                Debuff::MinCards(least) => out.played.len() < usize::from(least),
                _ => false,
            },
        };
        out.blind.triggered |= forbidden;
        forbidden
    }

    fn score_cards<D: Dice>(&mut self, poker: &PokerHand, t: &mut Tally<D>) {
        if self.state.modifiers.chips_dollar_cap {
            t.chips_cap = t.balance.max(0) as f64;
        }
        self.before(poker, t);
        t.mult = self.out.level.mult;
        t.chips = self.out.level.chips;
        if self.out.blind.is_active(BlindKind::TheFlint) {
            self.out.blind.triggered = true;
            t.mult = (t.mult * 0.5 + 0.5).floor().max(1.0);
            t.chips = (t.chips.min(t.chips_cap) * 0.5 + 0.5).floor().max(0.0);
        }
        t.chips = t.chips.min(t.chips_cap);

        self.score_played(t);
        self.score_held(t);
        self.score_jokers(poker, t);

        if self.state.back == BackKind::Plasma {
            let half = ((t.chips + t.mult) / 2.0).floor();
            t.mult = half;
            t.chips = half.min(t.chips_cap);
        }
        self.destroy_cards(t);
    }

    /// Jokers that act before the cards score.
    fn before<D: Dice>(&mut self, poker: &PokerHand, t: &mut Tally<D>) {
        use JokerKind::*;
        let (state, rules, out) = (self.state, self.rules, &mut self.out);
        // A card that lost its enhancement to one Vampire is ignored by the next, even if Midas Mask acts between.
        let mut drained = 0u8;
        for act in &self.before {
            let joker = &mut out.jokers[act.at];
            match act.kind {
                SpareTrousers => {
                    if poker.contains_any(Hand::TwoPair.bit() | Hand::FullHouse.bit()) {
                        joker.mult += cfg!(SpareTrousers, "extra");
                    }
                }
                SpaceJoker => {
                    if t.chance("space", cfg!(SpaceJoker, "extra")) {
                        out.level.level_up(poker.hand, 1);
                    }
                }
                SquareJoker => {
                    if out.played.len() == 4 {
                        joker.chips += cfg!(SquareJoker, "extra.chip_mod");
                    }
                }
                Runner => {
                    if poker.contains(Hand::Straight) {
                        joker.chips += cfg!(Runner, "extra.chip_mod");
                    }
                }
                MidasMask => {
                    for i in bits(out.scoring) {
                        if out.played[i].is_face(rules) {
                            out.blind
                                .enhance(&mut out.played[i], Enhancement::Gold, rules);
                        }
                    }
                }
                Vampire => {
                    let mut count = 0;
                    for i in bits(out.scoring & !drained) {
                        let card = &mut out.played[i];
                        if card.enhancement != Enhancement::None && !card.debuff {
                            count += 1;
                            drained |= 1 << i;
                            out.blind.enhance(card, Enhancement::None, rules);
                        }
                    }
                    joker.x_mult += cfg!(Vampire, "extra") * f64::from(count);
                }
                ToDoList => {
                    if joker.hand == Some(poker.hand) {
                        t.pay(cfg!(ToDoList, "extra.dollars"));
                    }
                }
                DNA => {
                    if state.round_hands_played == 0 && out.played.len() == 1 {
                        out.held.push(out.played[0]);
                        out.copies += 1;
                        for joker in &mut out.jokers {
                            if joker.kind == Hologram && !joker.debuff {
                                joker.x_mult += cfg!(Hologram, "extra");
                            }
                        }
                    }
                }
                RideTheBus => {
                    if bits(out.scoring).any(|i| out.played[i].is_face(rules)) {
                        joker.mult = 0.0;
                    } else {
                        joker.mult += cfg!(RideTheBus, "extra");
                    }
                }
                Obelisk => {
                    let most_played = Hand::ALL.into_iter().all(|other| {
                        let level = &state.hands[other as usize];
                        other == poker.hand || !level.visible || level.played < out.level.played
                    });
                    if !most_played {
                        joker.x_mult += cfg!(Obelisk, "extra");
                    } else if joker.x_mult > 1.0 {
                        joker.x_mult = 1.0;
                    }
                }
                GreenJoker => joker.mult += cfg!(GreenJoker, "extra.hand_add"),
                _ => unreachable!(),
            }
        }
    }

    fn score_played<D: Dice>(&mut self, t: &mut Tally<D>) {
        let first = self.out.scoring.trailing_zeros() as usize;
        let rules = self.rules;
        let first_face = bits(self.out.scoring)
            .find(|&i| self.out.played[i].is_face(rules))
            .unwrap_or(5);
        for i in bits(self.out.scoring) {
            let card = self.out.played[i];
            if card.debuff {
                self.out.blind.triggered = true;
                continue;
            }
            let mut times = 1 + u32::from(card.seal == Seal::Red);
            for act in &self.retrigger {
                times += self.retriggers(act.kind, &card, i == first);
            }
            for _ in 0..times {
                let lucky = self.score_card(i, t);
                for k in 0..self.individual.len() {
                    self.score_individual(self.individual[k], i, lucky, i == first_face, t);
                }
            }
        }
    }

    /// How often a joker repeats a scoring card.
    fn retriggers(&self, kind: JokerKind, card: &Card, first: bool) -> u32 {
        use JokerKind::*;
        let (applies, times) = match kind {
            SockAndBuskin => (card.is_face(self.rules), cfg!(SockAndBuskin, "extra")),
            HangingChad => (first, cfg!(HangingChad, "extra")),
            Dusk => (self.state.hands_left == 1, cfg!(Dusk, "extra")),
            Seltzer => (true, 1.0),
            Hack => (matches!(card.rank_id(), 2..=5), cfg!(Hack, "extra")),
            _ => unreachable!(),
        };
        if applies { times as u32 } else { 0 }
    }

    /// The card's own effects. Returns whether a lucky card was lucky.
    fn score_card<D: Dice>(&self, i: usize, t: &mut Tally<D>) -> bool {
        let card = &self.out.played[i];
        let mut lucky = false;
        t.add_chips(card.chips());
        let seal_dollars = if card.seal == Seal::Gold { 3.0 } else { 0.0 };
        match card.enhancement {
            Enhancement::Mult => t.mult += 4.0,
            Enhancement::Lucky => {
                if t.chance("lucky_mult", 5.0) {
                    lucky = true;
                    t.mult += 20.0;
                }
                if t.chance("lucky_money", 15.0) {
                    lucky = true;
                    t.pay(20.0);
                }
            }
            Enhancement::Glass => t.mult *= 2.0,
            _ => {}
        }
        t.pay(seal_dollars);
        match card.edition {
            Edition::Foil => t.add_chips(Edition::FOIL_CHIPS),
            Edition::Holographic => t.mult += Edition::HOLO_MULT,
            Edition::Polychrome => t.mult *= Edition::POLY_X_MULT,
            Edition::None | Edition::Negative => {}
        }
        lucky
    }

    /// Effect of one joker on one scoring card, which is not debuffed.
    fn score_individual<D: Dice>(
        &mut self,
        act: Act,
        i: usize,
        lucky: bool,
        first_face: bool,
        t: &mut Tally<D>,
    ) {
        use JokerKind::*;
        let (state, rules) = (self.state, self.rules);
        let card = &mut self.out.played[i];
        let joker = &mut self.out.jokers[act.at];
        let rank = card.rank_id();
        match act.kind {
            Hiker => card.perma_bonus += cfg!(Hiker, "extra") as u32,
            LuckyCat if lucky => joker.x_mult += cfg!(LuckyCat, "extra"),
            WeeJoker if rank == 2 => joker.chips += cfg!(WeeJoker, "extra.chip_mod"),
            Photograph if first_face => t.mult *= cfg!(Photograph, "extra"),
            EightBall => {
                if t.consumable_room > 0 && rank == 8 && t.chance("8ball", cfg!(EightBall, "extra"))
                {
                    t.create(&mut self.out.created, ConsumableSet::Tarot, "8ba");
                }
            }
            TheIdol if rank == state.idol.rank && card.is_suit(state.idol.suit, rules) => {
                t.mult *= cfg!(TheIdol, "extra");
            }
            ScaryFace if card.is_face(rules) => t.add_chips(cfg!(ScaryFace, "extra")),
            SmileyFace if card.is_face(rules) => t.mult += cfg!(SmileyFace, "extra"),
            GoldenTicket if card.enhancement == Enhancement::Gold => {
                t.pay(cfg!(GoldenTicket, "extra"));
            }
            Scholar if rank == 14 => {
                t.add_chips(cfg!(Scholar, "extra.chips"));
                t.mult += cfg!(Scholar, "extra.mult");
            }
            WalkieTalkie if matches!(rank, 4 | 10) => {
                t.add_chips(cfg!(WalkieTalkie, "extra.chips"));
                t.mult += cfg!(WalkieTalkie, "extra.mult");
            }
            BusinessCard => {
                if card.is_face(rules) && t.chance("business", cfg!(BusinessCard, "extra")) {
                    t.pay(2.0);
                }
            }
            Fibonacci if matches!(rank, 2 | 3 | 5 | 8 | 14) => t.mult += cfg!(Fibonacci, "extra"),
            EvenSteven if matches!(rank, 2 | 4 | 6 | 8 | 10) => {
                t.mult += cfg!(EvenSteven, "extra");
            }
            OddTodd if matches!(rank, 3 | 5 | 7 | 9 | 14) => t.add_chips(cfg!(OddTodd, "extra")),
            GreedyJoker if card.is_suit(Suit::Diamonds, rules) => {
                t.mult += cfg!(GreedyJoker, "extra.s_mult");
            }
            LustyJoker if card.is_suit(Suit::Hearts, rules) => {
                t.mult += cfg!(LustyJoker, "extra.s_mult");
            }
            WrathfulJoker if card.is_suit(Suit::Spades, rules) => {
                t.mult += cfg!(WrathfulJoker, "extra.s_mult");
            }
            GluttonousJoker if card.is_suit(Suit::Clubs, rules) => {
                t.mult += cfg!(GluttonousJoker, "extra.s_mult");
            }
            RoughGem if card.is_suit(Suit::Diamonds, rules) => t.pay(cfg!(RoughGem, "extra")),
            OnyxAgate if card.is_suit(Suit::Clubs, rules) => t.mult += cfg!(OnyxAgate, "extra"),
            Arrowhead if card.is_suit(Suit::Spades, rules) => t.add_chips(cfg!(Arrowhead, "extra")),
            Bloodstone => {
                if card.is_suit(Suit::Hearts, rules)
                    && t.chance("bloodstone", cfg!(Bloodstone, "extra.odds"))
                {
                    t.mult *= cfg!(Bloodstone, "extra.Xmult");
                }
            }
            AncientJoker if card.is_suit(state.ancient, rules) => {
                t.mult *= cfg!(AncientJoker, "extra");
            }
            Triboulet if matches!(rank, 12 | 13) => t.mult *= cfg!(Triboulet, "extra"),
            _ => {}
        }
    }

    fn score_held<D: Dice>(&mut self, t: &mut Tally<D>) {
        // Raised Fist takes the last of the lowest cards; a debuffed one still blocks the others.
        let mut lowest = None;
        if self.raised_fist {
            let held = self.out.held.iter().enumerate();
            let ranked = held.filter(|(_, c)| c.enhancement != Enhancement::Stone);
            lowest = ranked.rev().min_by_key(|(_, c)| c.rank).map(|(i, _)| i);
        }
        for i in 0..self.out.held.len() {
            let card = self.out.held[i];
            let steel = card.enhancement == Enhancement::Steel && !card.debuff;
            if !steel && self.held.is_empty() {
                continue;
            }
            let mut left = 1;
            let mut first = true;
            while left > 0 {
                left -= 1;
                if steel {
                    t.mult *= 1.5;
                }
                let mut any = steel;
                for act in &self.held {
                    any |=
                        Self::score_held_joker(act.kind, &card, lowest == Some(i), self.rules, t);
                }
                // Cards without any effect are not repeated; the message about a debuffed card counts as one.
                if std::mem::take(&mut first) && any {
                    left += u32::from(card.seal == Seal::Red && !card.debuff) + self.mimes;
                }
            }
        }
    }

    /// Effect of one joker on a held card; `false` when the game's function returns nothing.
    fn score_held_joker<D: Dice>(
        kind: JokerKind,
        card: &Card,
        lowest: bool,
        rules: Rules,
        t: &mut Tally<D>,
    ) -> bool {
        use JokerKind::*;
        let applies = match kind {
            ShootTheMoon => card.rank_id() == 12,
            Baron => card.rank_id() == 13,
            ReservedParking => {
                card.is_face(rules) && t.chance("parking", cfg!(ReservedParking, "extra.odds"))
            }
            RaisedFist => lowest,
            _ => unreachable!(),
        };
        if applies && !card.debuff {
            match kind {
                ShootTheMoon => t.mult += 13.0,
                Baron => t.mult *= cfg!(Baron, "extra"),
                ReservedParking => t.pay(cfg!(ReservedParking, "extra.dollars")),
                _ => t.mult += 2.0 * f64::from(card.nominal()),
            }
        }
        applies
    }

    fn score_jokers<D: Dice>(&mut self, poker: &PokerHand, t: &mut Tally<D>) {
        for i in 0..self.main.len() {
            let main = self.main[i];
            match main.edition {
                Edition::Foil => t.add_chips(Edition::FOIL_CHIPS),
                Edition::Holographic => t.mult += Edition::HOLO_MULT,
                _ => {}
            }
            if let Some(act) = main.act {
                self.score_joker(act, poker, t);
            }
            if main.uncommon {
                for _ in 0..self.baseballs {
                    t.mult *= cfg!(BaseballCard, "extra");
                }
            }
            if main.edition == Edition::Polychrome {
                t.mult *= Edition::POLY_X_MULT;
            }
        }
        for _ in 0..self.observatory[poker.hand as usize] {
            t.mult *= const { number(VoucherKind::Observatory.info().config, "extra", 0.0) };
        }
    }

    /// The effect a joker has on its own turn.
    fn score_joker<D: Dice>(&mut self, act: Act, poker: &PokerHand, t: &mut Tally<D>) {
        use JokerKind::*;
        let (state, rules, out) = (self.state, self.rules, &mut self.out);
        let joker = &mut out.jokers[act.at];
        let money = t.balance + t.dollar_buffer;
        let has_room = t.consumable_room > 0;
        match act.kind {
            Constellation | Vampire | Hologram | Campfire | Madness | Obelisk | LuckyCat
            | GlassJoker | Ramen | HitTheRoad | Yorick | Throwback | JokerStencil | Caino => {
                if joker.x_mult > 1.0 {
                    t.mult *= joker.x_mult;
                }
            }
            TheDuo | TheTrio | TheFamily | TheOrder | TheTribe => {
                if poker.contains_any(TYPED[act.kind as usize].hands) {
                    t.mult *= joker.x_mult;
                }
            }
            JollyJoker | ZanyJoker | MadJoker | CrazyJoker | DrollJoker | SlyJoker | WilyJoker
            | CleverJoker | DeviousJoker | CraftyJoker => {
                let typed = TYPED[act.kind as usize];
                if poker.contains_any(typed.hands) {
                    t.mult += typed.mult;
                    t.add_chips(typed.chips);
                }
            }
            Joker | CeremonialDagger | Swashbuckler | SpareTrousers | RideTheBus | FlashCard
            | Popcorn | GreenJoker | RedCard => t.mult += joker.mult.max(0.0),
            WeeJoker | Castle | SquareJoker | Runner | IceCream => t.add_chips(joker.chips),
            LoyaltyCard => {
                let every = cfg!(LoyaltyCard, "extra.every") as i32;
                let played = state.hands_played as i32 - joker.hands_played_at_create as i32;
                joker.counter = (every - 1 - played).rem_euclid(every + 1);
                if joker.counter == every {
                    t.mult *= cfg!(LoyaltyCard, "extra.Xmult");
                }
            }
            HalfJoker => {
                if out.played.len() <= const { HalfJoker.number("extra.size") as usize } {
                    t.mult += cfg!(HalfJoker, "extra.mult");
                }
            }
            AbstractJoker => t.mult += self.main.len() as f64 * cfg!(AbstractJoker, "extra"),
            Acrobat if state.hands_left == 1 => t.mult *= cfg!(Acrobat, "extra"),
            MysticSummit if state.discards_left == 0 => t.mult += cfg!(MysticSummit, "extra.mult"),
            Misprint => {
                let (min, max) = (cfg!(Misprint, "extra.min"), cfg!(Misprint, "extra.max"));
                t.luck = true;
                t.mult += f64::from(t.dice.range("misprint", min as i32, max as i32));
            }
            Banner if state.discards_left > 0 => {
                t.add_chips(f64::from(state.discards_left) * cfg!(Banner, "extra"));
            }
            Stuntman => t.add_chips(cfg!(Stuntman, "extra.chip_mod")),
            Matador if out.blind.triggered => t.pay(cfg!(Matador, "extra")),
            Supernova => t.mult += f64::from(out.level.played),
            Vagabond => {
                if has_room && t.balance <= const { Vagabond.number("extra") as i64 } {
                    t.create(&mut out.created, ConsumableSet::Tarot, "vag");
                }
            }
            Superposition => {
                if has_room
                    && poker.contains(Hand::Straight)
                    && bits(out.scoring).any(|i| out.played[i].rank_id() == 14)
                {
                    t.create(&mut out.created, ConsumableSet::Tarot, "sup");
                }
            }
            Seance => {
                if has_room && poker.contains(Hand::StraightFlush) {
                    t.create(&mut out.created, ConsumableSet::Spectral, "sea");
                }
            }
            FlowerPot => {
                if has_all_suits(&out.played, out.scoring, rules) {
                    t.mult *= cfg!(FlowerPot, "extra");
                }
            }
            SeeingDouble => {
                if has_club_and_other(&out.played, out.scoring, rules) {
                    t.mult *= cfg!(SeeingDouble, "extra");
                }
            }
            BlueJoker => t.add_chips(cfg!(BlueJoker, "extra") * state.deck.len() as f64),
            Erosion => {
                let cards = (state.playing_card_count() + out.copies) as i32;
                let missing = (state.starting_deck_size - cards).max(0);
                t.mult += cfg!(Erosion, "extra") * f64::from(missing);
            }
            StoneJoker => t.add_chips(cfg!(StoneJoker, "extra") * f64::from(joker.counter)),
            SteelJoker => t.mult *= 1.0 + cfg!(SteelJoker, "extra") * f64::from(joker.counter),
            Bull => t.add_chips(cfg!(Bull, "extra") * money.max(0) as f64),
            DriversLicense if joker.counter >= 16 => t.mult *= cfg!(DriversLicense, "extra"),
            Blackboard => {
                let black = Suit::Spades.bit() | Suit::Clubs.bit();
                if out.held.iter().all(|c| c.flush_suits(rules) & black != 0) {
                    t.mult *= cfg!(Blackboard, "extra");
                }
            }
            FortuneTeller => t.mult += f64::from(state.tarots_used),
            GrosMichel => t.mult += cfg!(GrosMichel, "extra.mult"),
            Cavendish => t.mult *= cfg!(Cavendish, "extra.Xmult"),
            CardSharp if out.level.played_this_round > 1 => {
                t.mult *= cfg!(CardSharp, "extra.Xmult")
            }
            Bootstraps => {
                let steps = money.div_euclid(const { Bootstraps.number("extra.dollars") as i64 });
                t.mult += cfg!(Bootstraps, "extra.mult") * steps.max(0) as f64;
            }
            _ => {}
        }
    }

    fn destroy_cards<D: Dice>(&mut self, t: &mut Tally<D>) {
        let (state, rules, out) = (self.state, self.rules, &mut self.out);
        for i in bits(out.scoring) {
            let card = &out.played[i];
            let mut destroyed = false;
            if self.sixth_sense
                && out.played.len() == 1
                && card.rank_id() == 6
                && state.round_hands_played == 0
            {
                if t.consumable_room > 0 {
                    t.create(&mut out.created, ConsumableSet::Spectral, "sixth");
                }
                destroyed = true;
            }
            if card.enhancement == Enhancement::Glass && !card.debuff {
                destroyed |= t.chance("glass", 4.0);
            }
            out.destroyed |= u8::from(destroyed) << i;
        }
        for act in &self.destroy {
            let cards = bits(out.destroyed).map(|i| &out.played[i]);
            let joker = &mut out.jokers[act.at];
            if act.kind == JokerKind::Caino {
                let faces = cards.filter(|c| c.is_face(rules)).count();
                joker.x_mult += faces as f64 * cfg!(Caino, "extra");
            } else {
                let glass = cards
                    .filter(|c| c.enhancement == Enhancement::Glass)
                    .count();
                joker.x_mult += cfg!(GlassJoker, "extra") * glass as f64;
            }
        }
    }

    /// Jokers that shrink after every hand, scored or not.
    fn after(&mut self) {
        for act in &self.after {
            let joker = &mut self.out.jokers[act.at];
            if act.kind == JokerKind::IceCream {
                let step = cfg!(IceCream, "extra.chip_mod");
                if joker.chips - step <= 0.0 {
                    self.out.eaten.push(act.at);
                } else {
                    joker.chips -= step;
                }
            } else if joker.counter <= 1 {
                self.out.eaten.push(act.at);
            } else {
                joker.counter -= 1;
            }
        }
    }
}

/// Flower Pot: every card stands for one suit still missing, wild cards choose last. Debuffed cards count, except
/// for debuffed wild cards.
fn has_all_suits(cards: &[Card], scoring: u8, rules: Rules) -> bool {
    const ORDER: [Suit; 4] = [Suit::Hearts, Suit::Diamonds, Suit::Spades, Suit::Clubs];
    let mut found = 0;
    for wild in [false, true] {
        for card in bits(scoring).map(|i| &cards[i]) {
            if (card.enhancement == Enhancement::Wild) == wild {
                let suits = if wild {
                    card.suits(rules)
                } else {
                    card.suits_base(rules)
                };
                let missing = ORDER.into_iter().find(|s| suits & !found & s.bit() != 0);
                found |= missing.map_or(0, Suit::bit);
            }
        }
    }
    found == 0b1111
}

/// Seeing Double: a wild card stands for one suit, club first.
fn has_club_and_other(cards: &[Card], scoring: u8, rules: Rules) -> bool {
    const ORDER: [Suit; 4] = [Suit::Clubs, Suit::Diamonds, Suit::Spades, Suit::Hearts];
    let mut found = 0;
    for wild in [false, true] {
        for card in bits(scoring).map(|i| &cards[i]) {
            if (card.enhancement == Enhancement::Wild) == wild {
                let suits = card.suits(rules);
                if wild {
                    let missing = ORDER.into_iter().find(|s| suits & !found & s.bit() != 0);
                    found |= missing.map_or(0, Suit::bit);
                } else {
                    found |= suits;
                }
            }
        }
    }
    let club = Suit::Clubs.bit();
    found & club != 0 && found & !club != 0
}

impl RunState {
    /// Plays the cards at the positions `play` of the hand and applies everything that follows until they are in
    /// the discard pile. Left to the caller: The Hook's discards before, creating the returned consumables,
    /// drawing cards and the end of the round.
    pub fn play_hand<D: Dice>(&mut self, play: &[usize], dice: &mut D) -> Played {
        let mut scorer = Scorer::new(self);
        let score = scorer.evaluate(play, dice);
        let out = scorer.out;

        self.hands_left -= 1;
        self.hands_played += 1;
        self.round_hands_played += 1;
        self.dollars = out.dollars;

        self.chips += score.score;
        self.hands[score.hand as usize] = out.level;
        self.last_hand = Some(score.hand);
        self.blind = out.blind;
        self.blind.prepped |= self.blind.is_active(BlindKind::TheFish)
            || self.blind.is_active(BlindKind::CrimsonHeart) && !self.jokers.is_empty();

        self.jokers = out.jokers;
        let mut eaten = Vec::new();
        for &i in out.eaten.iter().rev() {
            let joker = self.jokers.remove(i);
            if joker.edition == Edition::Negative {
                self.joker_slots -= 1;
            }
            eaten.push(joker.kind);
        }
        self.hand = out.held;
        self.hand
            .iter_mut()
            .for_each(|card| card.forced_selection = false);
        let first_copy = self.hand.len() - out.copies;
        for copy in &mut self.hand[first_copy..] {
            copy.in_deck = true;
            copy.id = self.next_id;
            self.next_id += 1;
        }
        let mut destroyed = Vec::new();
        for (i, mut card) in out.played.into_iter().enumerate() {
            if self.modifiers.debuff_played_cards && out.scoring & 1 << i != 0 {
                card.perma_debuff = true;
                card.debuff = true;
            }
            let pile = if out.destroyed & 1 << i != 0 {
                &mut destroyed
            } else {
                &mut self.discard
            };
            pile.push(card);
        }
        Played {
            score,
            created: out.created,
            destroyed,
            eaten,
        }
    }
}
