//! Rules that the exported plays do not reach.

mod common;

use balatro_exact::JokerKind::*;
use balatro_exact::Suit::*;
use balatro_exact::*;
use common::first_round;

/// Mult of a lone ace, whose own mult is 1.
fn ace_mult(state: &RunState) -> f64 {
    Scorer::new(state).evaluate(&[0], &mut Low).mult
}

#[test]
fn copies_follow_chains_and_stop_at_loops_and_debuffs() {
    let ace = [(14, Spades)];
    // Blueprint copies Brainstorm, which copies the first joker.
    let mut state = first_round(&[Joker, Blueprint, Brainstorm], &ace);
    assert_eq!(ace_mult(&state), 1.0 + 3.0 * 4.0);
    state.jokers[0].debuff = true;
    assert_eq!(ace_mult(&state), 1.0);
    state.jokers[0].debuff = false;
    state.jokers[2].debuff = true;
    assert_eq!(ace_mult(&state), 1.0 + 4.0);
    assert_eq!(
        ace_mult(&first_round(&[Blueprint, Brainstorm, Joker], &ace)),
        1.0 + 4.0
    );
    assert_eq!(ace_mult(&first_round(&[Joker, Blueprint], &ace)), 1.0 + 4.0);
}

#[test]
fn debuffed_jokers_lose_their_edition_but_count_for_baseball_card() {
    let mut state = first_round(&[BaseballCard, Fibonacci], &[(14, Spades)]);
    state.jokers[1].edition = Edition::Holographic;
    assert_eq!(ace_mult(&state), (1.0 + 8.0 + 10.0) * 1.5);
    state.jokers[1].debuff = true;
    assert_eq!(ace_mult(&state), 1.5);
}

#[test]
fn dna_feeds_hologram_in_the_same_hand() {
    let mut state = first_round(&[Blueprint, DNA, Hologram], &[(14, Spades), (2, Hearts)]);
    let played = state.play_hand(&[0], &mut Low);
    assert_eq!(played.score.mult, 1.5);
    assert_eq!(state.jokers[2].x_mult, 1.5);
    assert_eq!(
        state.hand.iter().map(|c| c.rank).collect::<Vec<_>>(),
        [2, 14, 14]
    );
    assert_eq!((state.playing_card_count(), state.next_card_id), (54, 55));
}

#[test]
fn midas_mask_brings_cards_under_the_debuff_of_the_blind() {
    // A stone card has no suit, a gold card has one again.
    let mut state = first_round(&[Pareidolia, MidasMask], &[(14, Spades)]);
    state.blind.kind = Some(BlindKind::TheGoad);
    state.hand[0].enhancement = Enhancement::Stone;
    let mut scorer = Scorer::new(&state);
    assert_eq!(scorer.evaluate(&[0], &mut Low).chips, 5.0);
    let card = scorer.outcome().played[0];
    assert_eq!((card.enhancement, card.debuff), (Enhancement::Gold, true));
}

#[test]
fn used_up_negative_jokers_take_their_slot_along() {
    let mut state = first_round(&[Seltzer, Joker], &[(14, Spades)]);
    state.jokers[0].edition = Edition::Negative;
    state.jokers[0].counter = 1;
    state.joker_slots = 6;
    // Seltzer still repeats the ace in its last hand.
    assert_eq!(
        state.play_hand(&[0], &mut Low).score.chips,
        5.0 + 2.0 * 11.0
    );
    assert_eq!((state.jokers.len(), state.joker_slots), (1, 5));
}

#[test]
fn challenge_rules_apply() {
    let mut state = first_round(&[], &[(14, Spades), (2, Hearts)]);
    state.modifiers = Modifiers {
        chips_dollar_cap: true,
        debuff_played_cards: true,
    };
    state.dollars = 12;
    assert_eq!(state.play_hand(&[0, 1], &mut Low).score.chips, 12.0);
    assert_eq!(
        state.discard.iter().map(|c| c.debuff).collect::<Vec<_>>(),
        [true, false]
    );
}
