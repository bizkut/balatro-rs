//! Answers as JSON, with the names of `agent/executor.lua`.

use balatro_engine::{Decision, View};
use balatro_exact::{Action, Cards, High, Low, Scorer};
use serde_json::{Value, json};

/// Positions from 1.
fn positions(cards: Cards) -> Vec<u32> {
    (0..64)
        .filter(|i| cards >> i & 1 != 0)
        .map(|i| i + 1)
        .collect()
}

pub fn action(decision: &Decision) -> Value {
    let action = match decision {
        Decision::Act(action) => *action,
        Decision::Arrange(order) => {
            let order: Vec<usize> = order.iter().map(|i| i + 1).collect();
            return json!({"act": "arrange_jokers", "order": order});
        }
    };
    let plain = |act: &str| json!({ "act": act });
    let on = |act: &str, area: &str, i: u8| json!({"act": act, "area": area, "index": i + 1});
    let using = |area: &str, i: u8, targets: Cards, source: Option<u8>| {
        let mut value = on("use", area, i);
        if targets != 0 {
            value["targets"] = positions(targets).into();
        }
        if let Some(source) = source {
            value["rightmost"] = (source + 1).into();
        }
        value
    };
    match action {
        Action::SelectBlind => plain("select_blind"),
        Action::SkipBlind => plain("skip_blind"),
        Action::RerollBoss => plain("reroll_boss"),
        Action::Play(cards) => json!({"act": "play", "cards": positions(cards)}),
        Action::Discard(cards) => json!({"act": "discard", "cards": positions(cards)}),
        Action::CashOut => plain("cash_out"),
        Action::LeaveShop => plain("leave_shop"),
        Action::Reroll => plain("reroll"),
        Action::Buy(i) => on("buy", "shop", i),
        Action::BuyAndUse(i) => on("buy_and_use", "shop", i),
        Action::Redeem(i) => on("redeem", "voucher", i),
        Action::Open(i) => on("open", "booster", i),
        Action::SellJoker(i) => on("sell", "joker", i),
        Action::SellConsumable(i) => on("sell", "consumable", i),
        Action::Use {
            index,
            targets,
            source,
        } => using("consumable", index, targets, source),
        Action::UsePack {
            index,
            targets,
            source,
        } => using("pack", index, targets, source),
        Action::Take(i) => on("take", "pack", i),
        Action::SkipPack => plain("skip_pack"),
        // Nobody chooses these.
        Action::MoveJoker { from, to } => json!({"act": "move_joker", "from": from, "to": to}),
        Action::MoveCard { from, to } => json!({"act": "move_card", "from": from, "to": to}),
    }
}

/// What a play scores without and with luck, as far as its cards and those that stay in hand can be seen.
pub fn score(view: &View, cards: Cards) -> Value {
    let hand = view.hand().iter().enumerate();
    let (mut played, mut held) = (Vec::new(), Vec::new());
    for (i, card) in hand.filter_map(|(i, card)| Some((i, card.as_ref()?))) {
        if cards >> i & 1 != 0 {
            played.push(card);
        } else {
            held.push(card);
        }
    }
    let state = view.state();
    let needed = (state.blind.chips - state.chips).max(0.0);
    if played.is_empty() {
        return json!({ "needed": needed });
    }
    let mut scorer = Scorer::new(state);
    let low = scorer.evaluate_cards(played.iter().copied(), held.iter().copied(), &mut Low);
    let high = scorer.evaluate_cards(played, held, &mut High);
    json!({
        "hand": low.hand.info().key,
        "low": low.score,
        "high": high.score.max(low.score),
        "needed": needed,
    })
}
