use crate::card::{Card, Rules, Suit};
use crate::data::Hand;

/// Result of `G.FUNCS.get_poker_hand_info`. Cards are bits: bit `i` is the `i`-th card given.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PokerHand {
    pub hand: Hand,
    /// Every hand the cards contain, see [`PokerHand::contains`].
    contained: u16,
    /// Cards that form the hand, without Splash and stone cards.
    pub cards: u8,
}

impl Hand {
    pub(crate) const fn bit(self) -> u16 {
        1 << self as u8
    }
}

impl PokerHand {
    /// Whether the cards contain `hand`, as Jolly Joker and others ask.
    pub fn contains(&self, hand: Hand) -> bool {
        self.contained & hand.bit() != 0
    }

    pub(crate) fn contains_any(&self, hands: u16) -> bool {
        self.contained & hands != 0
    }
}

/// `get_flush`: the cards of the first suit with enough cards.
fn flush(cards: &[Card], rules: Rules, need: u32) -> u8 {
    let suits = |i: usize| cards[i].flush_suits(rules);
    let of_suit = |suit: Suit| {
        (0..cards.len()).fold(0u8, |m, i| m | u8::from(suits(i) & suit.bit() != 0) << i)
    };
    Suit::ALL
        .into_iter()
        .map(of_suit)
        .find(|m| m.count_ones() >= need)
        .unwrap_or(0)
}

/// `get_straight`: all cards of the first long enough run, which may skip single ranks with Shortcut.
fn straight(by_rank: &[u8; 15], rules: Rules, need: u32) -> u8 {
    let (mut run, mut length, mut found, mut skipped) = (0, 0, false, false);
    for j in 1..=14 {
        let here = by_rank[if j == 1 { 14 } else { j }];
        if here != 0 {
            length += 1;
            skipped = false;
            run |= here;
        } else if rules.shortcut && !skipped && j != 14 {
            skipped = true;
        } else {
            if found {
                break;
            }
            (run, length, skipped) = (0, 0, false);
        }
        found |= length >= need;
    }
    if found { run } else { 0 }
}

/// Classifies 1 to 5 cards.
pub fn poker_hand(cards: &[Card], rules: Rules) -> PokerHand {
    assert!((1..=5).contains(&cards.len()), "a hand has 1 to 5 cards");
    let mut by_rank = [0u8; 15];
    for (i, card) in cards.iter().enumerate() {
        by_rank[card.rank_id() as usize] |= 1 << i;
    }
    let need = if rules.four_fingers { 4 } else { 5 };
    let (mut flush_cards, mut straight_cards) = (0, 0);
    if cards.len() as u32 >= need {
        flush_cards = flush(cards, rules, need);
        straight_cards = straight(&by_rank, rules, need);
    }

    // `get_X_same` wants exactly that many cards of a rank. `highest` is a stone card if there is nothing else.
    let (mut five, mut four, mut three, mut pairs, mut pair_count, mut highest) =
        (0, 0, 0, 0, 0, 1);
    for &same in &by_rank[2..] {
        match same.count_ones() {
            0 => continue,
            1 => {}
            2 => {
                pairs |= same;
                pair_count += 1;
            }
            3 => three = same,
            4 => four = same,
            _ => five = same,
        }
        highest = same.isolate_lowest_one();
    }
    let full_house = if three != 0 && pair_count > 0 {
        three | pairs
    } else {
        0
    };

    let mut found = [0u8; 12];
    if flush_cards != 0 {
        found[Hand::FlushFive as usize] = five;
        found[Hand::FlushHouse as usize] = full_house;
        if straight_cards != 0 {
            found[Hand::StraightFlush as usize] = flush_cards | straight_cards;
        }
    }
    found[Hand::FiveOfAKind as usize] = five;
    found[Hand::FourOfAKind as usize] = four;
    found[Hand::FullHouse as usize] = full_house;
    found[Hand::Flush as usize] = flush_cards;
    found[Hand::Straight as usize] = straight_cards;
    found[Hand::ThreeOfAKind as usize] = three;
    found[Hand::TwoPair as usize] = if pair_count == 2 { pairs } else { full_house };
    found[Hand::Pair as usize] = pairs;
    found[Hand::HighCard as usize] = highest;

    let best = found
        .iter()
        .position(|&m| m != 0)
        .expect("there is always a high card");
    let mut contained = found
        .iter()
        .rev()
        .fold(0, |m, &cards| m << 1 | u16::from(cards != 0));
    // Bigger sets count as the smaller ones too.
    for (bigger, smaller) in [
        (Hand::FiveOfAKind, Hand::FourOfAKind),
        (Hand::FourOfAKind, Hand::ThreeOfAKind),
        (Hand::ThreeOfAKind, Hand::Pair),
    ] {
        if contained & bigger.bit() != 0 {
            contained |= smaller.bit();
        }
    }
    PokerHand {
        hand: Hand::ALL[best],
        contained,
        cards: found[best],
    }
}
