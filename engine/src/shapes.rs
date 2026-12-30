//! Finds the best play in a set of cards without trying all of them.

use balatro_exact::{
    BlindKind, Card, Dice, Edition, Enhancement, Joker, JokerKind, Outcome, Rules, RunState, Score,
    Scorer, Seal, Suit,
};

/// Chips a card adds by itself; only breaks ties between otherwise equal cards.
pub(crate) fn worth(card: &Card) -> i32 {
    let mut worth = 0;
    if !card.debuff {
        worth = card.chips() as i32;
        worth += 8 * match card.enhancement {
            Enhancement::Mult => 4,
            Enhancement::Lucky => 20,
            Enhancement::Glass => 10,
            _ => 0,
        };
    }
    worth += match card.edition {
        Edition::Polychrome | Edition::Holographic => 60,
        Edition::Foil => 40,
        Edition::None | Edition::Negative => 0,
    };
    worth + if card.seal == Seal::Red { 20 } else { 0 }
}

/// Sorts the most valuable cards to the front, then the older ones.
pub(crate) fn by_worth(card: &Card) -> (i32, u32) {
    (-worth(card), card.id)
}

/// Up to 5 cards, as positions in the list they come from, in the order they are played.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Play {
    at: [u8; 5],
    len: u8,
}

impl Play {
    fn new(at: &[u8]) -> Self {
        let mut play = Play::default();
        play.extend(at.iter().copied());
        play
    }

    /// Adds cards until there are 5.
    fn extend(&mut self, more: impl IntoIterator<Item = u8>) {
        for i in more.into_iter().take(5 - self.len()) {
            self.at[self.len()] = i;
            self.len += 1;
        }
    }

    fn with(mut self, more: &[u8]) -> Self {
        self.extend(more.iter().copied());
        self
    }

    fn len(&self) -> usize {
        usize::from(self.len)
    }

    pub fn positions(&self) -> &[u8] {
        &self.at[..self.len()]
    }

    pub fn bits(&self) -> u64 {
        self.positions().iter().fold(0, |m, i| m | 1 << i)
    }
}

/// The best cards of every rank, at most 5.
struct Ranks {
    at: [[u8; 5]; 15],
    count: [u8; 15],
}

impl Ranks {
    fn new(cards: &[Card], of: impl Iterator<Item = u8>) -> Self {
        let mut ranks = Ranks {
            at: [[0; 5]; 15],
            count: [0; 15],
        };
        for i in of {
            let rank = usize::from(cards[usize::from(i)].rank);
            let count = &mut ranks.count[rank];
            if *count < 5 {
                ranks.at[rank][usize::from(*count)] = i;
                *count += 1;
            }
        }
        ranks
    }

    fn of(&self, rank: usize) -> &[u8] {
        &self.at[rank][..usize::from(self.count[rank])]
    }

    /// The best card of a rank; 1 is an ace too.
    fn best(&self, rank: usize) -> Option<u8> {
        let rank = if rank == 1 { 14 } else { rank };
        (rank <= 14 && self.count[rank] > 0).then(|| self.at[rank][0])
    }
}

/// Everything outside of the cards that `find_shapes` depends on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Shaping {
    rules: Rules,
    square: bool,
    /// The Psychic.
    five: bool,
}

impl Shaping {
    pub fn new(state: &RunState) -> Self {
        let square = |j: &Joker| j.kind == JokerKind::SquareJoker && !j.debuff;
        Shaping {
            rules: Rules::new(state),
            square: state.jokers.iter().any(square),
            five: state.blind.is_active(BlindKind::ThePsychic),
        }
    }

    /// Fills `list` with a few plays that contain the best one in nearly every hand: the strongest example of each hand
    /// type.
    pub fn find_shapes(&self, cards: &[Card], list: &mut Vec<Play>) {
        let Shaping {
            rules,
            square,
            five,
        } = *self;
        list.clear();
        let need = if rules.four_fingers { 4 } else { 5 };
        let (mut stones, mut plain) = (Play::default(), [0u8; 64]);
        let mut count = 0;
        for (card, i) in cards.iter().zip(0..) {
            if card.enhancement == Enhancement::Stone {
                stones.extend([i]);
            } else {
                plain[count] = i;
                count += 1;
            }
        }
        let plain = &mut plain[..count];
        let mut keys = [(0, 0); 64];
        for (key, card) in keys.iter_mut().zip(cards) {
            *key = by_worth(card);
        }
        plain.sort_unstable_by_key(|&i| keys[usize::from(i)]);
        let plain = &*plain;
        let ranks = Ranks::new(cards, plain.iter().copied());

        let mut add = |core: Play| {
            if core.len() == 0 {
                return;
            }
            list.push(core);
            // Stone cards always score, so they fill free places.
            if core.len() < 5 && stones.len() > 0 {
                list.push(core.with(stones.positions()));
            }
        };

        let suits = |i: u8| cards[usize::from(i)].flush_suits(rules);
        for suit in Suit::ALL {
            let of_suit = || {
                plain
                    .iter()
                    .copied()
                    .filter(|&i| suits(i) & suit.bit() != 0)
            };
            let count = of_suit().count();
            if count >= need {
                let mut best = Play::default();
                best.extend(of_suit());
                add(best);
            }
            if count >= 5 {
                // Flush House and Flush Five: groups inside one suit.
                let same = Ranks::new(cards, of_suit());
                for rank in 2..=14 {
                    let group = same.of(rank);
                    if group.len() >= 5 {
                        add(Play::new(group));
                    }
                    if group.len() >= 3 {
                        for other in (2..=14).filter(|&r| r != rank && same.count[r] >= 2) {
                            add(Play::new(&group[..3]).with(&same.of(other)[..2]));
                        }
                    }
                }
                for low in 1..=(if need == 4 { 12 } else { 11 }) {
                    let mut run = Play::default();
                    run.extend((low..low + 5).filter_map(|rank| same.best(rank)));
                    if run.len() >= need {
                        add(run);
                    }
                }
            }
        }

        // Straights: walk upwards from every rank, taking the best card of each.
        let mut straights = 0;
        for low in (1..=10).rev() {
            let (mut run, mut gap) = (Play::default(), false);
            for rank in low..=14 {
                if let Some(i) = ranks.best(rank) {
                    run.extend([i]);
                    gap = false;
                    if run.len() == 5 {
                        break;
                    }
                } else if rules.shortcut && !gap && run.len() > 0 {
                    gap = true;
                } else {
                    break;
                }
            }
            if run.len() >= need {
                straights += 1;
                add(run);
                if run.len() == 5 && need == 4 {
                    add(Play::new(&run.at[..4]));
                }
                if straights == 2 {
                    break;
                }
            }
        }

        let (mut pairs, mut trips) = ([0; 13], [0; 13]);
        let (mut pair_count, mut trip_count) = (0, 0);
        for rank in 2..=14 {
            let group = ranks.of(rank);
            for size in [5, 4] {
                if group.len() >= size {
                    add(Play::new(&group[..size]));
                }
            }
        }
        for rank in (2..=14).rev() {
            if ranks.count[rank] >= 3 {
                trips[trip_count] = rank;
                trip_count += 1;
            }
            if ranks.count[rank] >= 2 {
                pairs[pair_count] = rank;
                pair_count += 1;
            }
        }
        let pairs = &pairs[..pair_count.min(3)];
        for &trip in &trips[..trip_count.min(2)] {
            let three = Play::new(&ranks.of(trip)[..3]);
            add(three);
            for &pair in pairs.iter().take(2).filter(|&&pair| pair != trip) {
                add(three.with(&ranks.of(pair)[..2]));
            }
        }
        for (i, &pair) in pairs.iter().enumerate() {
            let two = Play::new(&ranks.of(pair)[..2]);
            add(two);
            for &other in &pairs[i + 1..] {
                add(two.with(&ranks.of(other)[..2]));
            }
        }
        if let Some(&best) = plain.first() {
            add(Play::new(&[best]));
        }
        if stones.len() > 0 {
            list.push(stones);
        }

        // Rules that depend on how many cards are played.
        if five || rules.splash {
            for i in 0..list.len() {
                let mut play = list[i];
                if play.len() < 5 {
                    let bits = play.bits();
                    let free = plain.iter().copied().filter(|i| bits >> i & 1 == 0);
                    if rules.splash {
                        play.extend(free);
                    } else {
                        play.extend(free.rev());
                    }
                    list.push(play);
                }
            }
        }
        if square && plain.len() >= 4 {
            for i in 0..list.len() {
                let mut play = list[i];
                if play.len() < 4 {
                    let bits = play.bits();
                    let free = plain.iter().copied().filter(|i| bits >> i & 1 == 0);
                    play.extend(free.take(4 - play.len()));
                    list.push(play);
                }
            }
        }
    }
}

/// The best play found, with its score.
pub(crate) struct Best {
    pub score: Score,
    pub play: Play,
}

/// Scores plays of any cards in a certain state.
pub(crate) struct Table<'a> {
    scorer: Scorer<'a>,
    shaping: Shaping,
    plays: Vec<Play>,
}

impl<'a> Table<'a> {
    pub fn new(state: &'a RunState) -> Self {
        Table {
            scorer: Scorer::new(state),
            shaping: Shaping::new(state),
            plays: Vec::new(),
        }
    }

    pub fn evaluate<'c>(
        &mut self,
        play: impl IntoIterator<Item = &'c Card>,
        held: impl IntoIterator<Item = &'c Card>,
        dice: &mut impl Dice,
    ) -> Score {
        self.scorer.evaluate_cards(play, held, dice)
    }

    /// Everything that the last evaluation changed.
    pub fn outcome(&self) -> &Outcome {
        self.scorer.outcome()
    }

    /// Scores a play out of these cards while at most `limit` others stay in hand.
    pub fn score(
        &mut self,
        play: Play,
        cards: &[Card],
        limit: usize,
        dice: &mut impl Dice,
    ) -> Score {
        let bits = play.bits();
        let held = cards.iter().zip(0..).filter(|(_, i)| bits >> i & 1 == 0);
        self.scorer.evaluate_cards(
            play.positions().iter().map(|&i| &cards[usize::from(i)]),
            held.take(limit).map(|(card, _)| card),
            dice,
        )
    }

    /// The best of `plays` with these cards, at most 64, while at most `limit` others stay in hand.
    pub fn best_of(
        &mut self,
        plays: &[Play],
        cards: &[Card],
        limit: usize,
        dice: &mut impl Dice,
    ) -> Option<Best> {
        let mut best: Option<Best> = None;
        for &play in plays {
            let score = self.score(play, cards, limit, dice);
            if best.as_ref().is_none_or(|b| score.score > b.score.score) {
                best = Some(Best { score, play });
            }
        }
        best
    }

    /// The best play of these cards. `None` without cards.
    pub fn quick_best(
        &mut self,
        cards: &[Card],
        limit: usize,
        dice: &mut impl Dice,
    ) -> Option<Best> {
        let mut plays = std::mem::take(&mut self.plays);
        self.shaping.find_shapes(cards, &mut plays);
        let best = self.best_of(&plays, cards, limit, dice);
        self.plays = plays;
        best
    }

    /// Score of the best play, 0 without cards.
    pub fn best_score(&mut self, cards: &[Card], limit: usize, dice: &mut impl Dice) -> f64 {
        self.quick_best(cards, limit, dice)
            .map_or(0.0, |best| best.score.score)
    }
}
