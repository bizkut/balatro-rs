//! The state as the game exports it, made from a simulated run or from a recorded state of the real game.

#![allow(dead_code)] // not every test uses everything

use balatro_exact::*;
use serde_json::{Map, Value, json};

fn edition(edition: Edition) -> Value {
    match edition {
        Edition::None => Value::Null,
        Edition::Foil => "foil".into(),
        Edition::Holographic => "holo".into(),
        Edition::Polychrome => "polychrome".into(),
        Edition::Negative => "negative".into(),
    }
}

fn card(card: &Card) -> Value {
    json!({
        "sort": card.id,
        "rank": card.rank,
        "suit": format!("{:?}", card.suit),
        "enhancement": card.enhancement.key(),
        "edition": edition(card.edition),
        "seal": (card.seal != Seal::None).then(|| format!("{:?}", card.seal)),
        "debuff": card.debuff,
        "perma_bonus": card.perma_bonus,
        "played_this_ante": card.played_this_ante,
        "set": "PlayingCard",
    })
}

fn joker(joker: &Joker) -> Value {
    let mut ability = json!({
        "mult": joker.mult,
        "x_mult": joker.x_mult,
        "extra_value": joker.extra_value,
        "hands_played_at_create": joker.hands_played_at_create,
        "perish_tally": joker.perish_tally,
        "to_do_poker_hand": joker.hand.map(|hand| hand.info().key),
        "extra": {"chips": joker.chips},
    });
    let counter = json!(joker.counter);
    match joker.kind {
        JokerKind::Caino => {
            ability["caino_xmult"] = joker.x_mult.into();
            ability["x_mult"] = 1.into();
        }
        JokerKind::LoyaltyCard => ability["loyalty_remaining"] = counter,
        JokerKind::Yorick => ability["yorick_discards"] = counter,
        JokerKind::InvisibleJoker => ability["invis_rounds"] = counter,
        JokerKind::Seltzer => ability["extra"] = counter,
        JokerKind::Rocket => ability["extra"]["dollars"] = counter,
        JokerKind::TurtleBean => ability["extra"]["h_size"] = counter,
        JokerKind::DriversLicense => ability["driver_tally"] = counter,
        JokerKind::SteelJoker => ability["steel_tally"] = counter,
        JokerKind::StoneJoker => ability["stone_tally"] = counter,
        JokerKind::Cloud9 => ability["nine_tally"] = counter,
        _ => {}
    }
    json!({
        "key": joker.kind.info().key,
        "set": "Joker",
        "sort": joker.id,
        "edition": edition(joker.edition),
        "debuff": joker.debuff,
        "face_down": joker.face_down,
        "eternal": joker.eternal,
        "perishable": joker.perishable,
        "rental": joker.rental,
        "pinned": joker.pinned,
        "cost": joker.cost,
        "sell_cost": joker.sell_cost,
        "ability": ability,
    })
}

fn consumable(card: &Consumable) -> Value {
    json!({
        "key": card.kind.info().key,
        "set": "Tarot",
        "sort": card.id,
        "edition": card.negative.then_some("negative"),
        "debuff": card.debuff,
        "cost": card.cost,
        "sell_cost": card.sell_cost,
        "ability": {"extra_value": card.extra_value},
    })
}

fn offer(offer: &Offer) -> Value {
    let mut value = match &offer.item {
        Item::Joker(it) => joker(it),
        Item::Consumable(it) => consumable(it),
        Item::Card(it) => card(it),
    };
    value["cost"] = offer.cost.into();
    value["ability"]["couponed"] = offer.couponed.into();
    value
}

/// Everything about a run that a player sees, in format 1.
pub fn export(run: &Run) -> Value {
    let state = &run.state;
    let hands: Map<String, Value> = Hand::ALL
        .into_iter()
        .map(|hand| {
            let it = &state.hands[hand as usize];
            let value = json!({
                "level": it.level,
                "chips": it.chips,
                "mult": it.mult,
                "played": it.played,
                "played_this_round": it.played_this_round,
                "visible": it.visible,
            });
            (hand.info().key.to_string(), value)
        })
        .collect();
    let all = state.hand.iter().chain(&state.discard);
    let mut unseen: Vec<&Card> = all.filter(|c| c.face_down).chain(&state.deck).collect();
    unseen.sort_by_key(|c| c.id);
    let place = |c: &Card| {
        let mut value = if c.face_down {
            json!({"face_down": true})
        } else {
            card(c)
        };
        value["forced"] = c.forced_selection.into();
        value
    };
    let mut jokers = state.jokers.clone();
    if jokers.iter().any(|j| j.face_down) {
        jokers.sort_by_key(|j| j.id);
    }
    let blind = state.blind.kind.map(|kind| {
        let used = Hand::ALL
            .into_iter()
            .filter(|h| state.blind.hands >> *h as u8 & 1 != 0);
        let used: Map<String, Value> = used
            .map(|h| (h.info().key.to_string(), true.into()))
            .collect();
        json!({
            "key": kind.info().key,
            "chips": state.blind.chips,
            "disabled": state.blind.disabled,
            "triggered": state.blind.triggered,
            "prepped": state.blind.prepped,
            "hands": used,
            "only_hand": state.blind.only_hand.map(|h| h.info().key),
        })
    });
    let phase = match run.phase {
        Phase::Blind => "blind",
        Phase::Hand => "hand",
        Phase::CashOut => "cash_out",
        Phase::Shop => "shop",
        Phase::Pack => "pack",
        Phase::Over => "over",
    };
    let hand_name = |hand: Option<Hand>| hand.map(|h| h.info().key);
    let mut value = json!({
        "format": 1, "phase": phase,
        "stake": state.stake, "back": state.back.info().name, "ante": state.ante, "round": state.round,
        "dollars": state.dollars, "bankrupt_at": state.bankrupt_at, "chips": state.chips,
        "hands_left": state.hands_left, "discards_left": state.discards_left,
        "round_hands_played": state.round_hands_played, "round_discards_used": state.round_discards_used,
        "hands_played": state.hands_played, "skips": state.skips, "unused_discards": state.unused_discards,
        "probability": state.probability, "hands_per_round": state.hands_per_round,
        "discards_per_round": state.discards_per_round, "hand_size": state.hand_size,
        "joker_slots": state.joker_slots, "consumable_slots": state.consumable_slots,
        "interest_cap": state.interest_cap, "interest_amount": state.interest_amount,
        "reroll_cost": state.reroll_cost, "free_rerolls": state.free_rerolls,
    });
    let more = json!({
        "starting_deck_size": state.starting_deck_size, "tarots_used": state.tarots_used,
        "most_played": hand_name(Some(state.most_played)), "last_hand": hand_name(state.last_hand),
        "last_tarot_planet": state.last_tarot_planet.map(|k| k.info().key),
        "gros_michel_extinct": state.gros_michel_extinct,
        "vouchers": VoucherKind::ALL.into_iter().filter(|v| state.vouchers.has(*v)).map(|v| v.info().key)
            .collect::<Vec<_>>(),
        "hands": hands, "blind": blind,
        "jokers": jokers.iter().map(joker).collect::<Vec<_>>(),
        "consumables": state.consumables.iter().map(consumable).collect::<Vec<_>>(),
        "hand": state.hand.iter().map(place).collect::<Vec<_>>(),
        "discard": state.discard.iter().filter(|c| !c.face_down).map(card).collect::<Vec<_>>(),
        "unseen": unseen.into_iter().map(card).collect::<Vec<_>>(),
        "deck_size": state.deck.len(),
        "idol": {"rank": state.idol.rank, "suit": format!("{:?}", state.idol.suit)},
        "ancient": format!("{:?}", state.ancient), "castle": format!("{:?}", state.castle), "mail": state.mail,
        "ectoplasm_cost": run.ectoplasm_cost(), "boss_rerolled": run.blinds.boss_rerolled,
        "tags": run.tags.iter().map(|t| json!({"key": t.kind.info().key, "hand": hand_name(t.hand)}))
            .collect::<Vec<_>>(),
    });
    let fields = value.as_object_mut().expect("an object");
    fields.extend(more.as_object().expect("an object").clone());
    for (i, slot) in Slot::ALL.into_iter().enumerate() {
        let name = format!("{slot:?}");
        value["blind_choices"][&name] = run.blinds.kinds[i].info().key.into();
        value["blind_states"][&name] = format!("{:?}", run.blinds.states[i]).into();
        if let Some(tag) = run.blinds.tags.get(i) {
            value["blind_tags"][&name] = tag.info().key.into();
        }
    }
    add_new(&mut value, run);
    if run.phase == Phase::Shop {
        let priced = |key: &str, cost: i32| json!({"key": key, "cost": cost});
        value["shop"] = json!({
            "cards": run.shop.items.iter().map(offer).collect::<Vec<_>>(),
            "vouchers": run.shop.vouchers.iter().map(|v| priced(v.kind.info().key, v.cost)).collect::<Vec<_>>(),
            "packs": run.shop.packs.iter().map(|p| {
                let mut value = priced(p.kind.info().key, p.cost);
                value["ability"] = json!({"couponed": p.couponed});
                value
            }).collect::<Vec<_>>(),
        });
    }
    if let Some(pack) = &run.pack {
        value["pack"] = json!({
            "cards": pack.cards.iter().map(offer).collect::<Vec<_>>(),
            "choices": pack.choices,
            "set": format!("{:?}", pack.kind.info().set),
        });
    }
    value
}

/// The hands for Orbital Tags, which only show in skip tags.
fn add_new(value: &mut Value, run: &Run) {
    // Without an Orbital Tag nobody sees them, but the game has chosen them when the ante began.
    let shown = [Slot::Small, Slot::Big].map(|slot| run.skip_tag(slot));
    if shown.iter().any(Option::is_some) {
        let hand = |tag: Option<Tag>| {
            tag.and_then(|t| t.hand)
                .unwrap_or(Hand::HighCard)
                .info()
                .key
        };
        value["orbital"] = json!({"Small": hand(shown[0]), "Big": hand(shown[1])});
    }
}

/// Leaves out of a complete export of the game (`snapshot.full`) what a player cannot see and adds what is new, as the
/// Lua side does. `run` is the same run, which knows which discarded cards were never seen.
pub fn mask(full: &Value, run: &Run) -> Value {
    let mut state = full.clone();
    add_ages(&mut state, run);
    let fields = state.as_object_mut().expect("a state");
    fields.remove("seed");
    fields.remove("voucher");
    let deck = fields.remove("deck").expect("a deck");
    let mut unseen = deck.as_array().expect("cards").clone();
    let size = unseen.len();
    let hidden = |card: &Value| card["face_down"] == true;
    for place in fields["hand"].as_array_mut().expect("a hand") {
        if hidden(place) {
            let new = json!({"face_down": true, "forced": place["forced"]});
            unseen.push(std::mem::replace(place, new));
        }
    }
    let discard = fields
        .insert(String::from("discard"), json!([]))
        .expect("cards");
    let mut seen = Vec::new();
    for (card, ours) in discard
        .as_array()
        .expect("cards")
        .iter()
        .zip(&run.state.discard)
    {
        if ours.face_down {
            unseen.push(card.clone());
        } else {
            seen.push(card.clone());
        }
    }
    let by_age = |list: &mut Vec<Value>| {
        list.sort_by(|a, b| {
            a["sort"]
                .as_f64()
                .partial_cmp(&b["sort"].as_f64())
                .expect("numbers")
        });
    };
    by_age(&mut unseen);
    let jokers = fields["jokers"].as_array_mut().expect("jokers");
    if jokers.iter().any(hidden) {
        by_age(jokers);
    }
    state["discard"] = seen.into();
    state["unseen"] = unseen.into();
    state["deck_size"] = size.into();
    state["format"] = 1.into();
    state["boss_rerolled"] = run.blinds.boss_rerolled.into();
    state["ectoplasm_cost"] = run.ectoplasm_cost().into();
    if let Some(pack) = &run.pack {
        state["pack"]["set"] = format!("{:?}", pack.kind.info().set).into();
    }
    add_new(&mut state, run);
    state
}

/// Older recordings have no `sort`.
fn add_ages(state: &mut Value, run: &Run) {
    let ours = &run.state;
    let cards = |list: &[Card]| list.iter().map(|card| card.id).collect::<Vec<_>>();
    let offers = |list: &[Offer]| {
        let id = |offer: &Offer| match &offer.item {
            Item::Joker(joker) => joker.id,
            Item::Consumable(card) => card.id,
            Item::Card(card) => card.id,
        };
        list.iter().map(id).collect::<Vec<_>>()
    };
    let lists = [
        ("/deck", cards(&ours.deck)),
        ("/hand", cards(&ours.hand)),
        ("/discard", cards(&ours.discard)),
        ("/jokers", ours.jokers.iter().map(|j| j.id).collect()),
        (
            "/consumables",
            ours.consumables.iter().map(|c| c.id).collect(),
        ),
        ("/shop/cards", offers(&run.shop.items)),
        (
            "/pack/cards",
            offers(run.pack.as_ref().map_or(&[], |pack| &pack.cards)),
        ),
    ];
    for (path, ids) in lists {
        let list = state.pointer_mut(path).and_then(Value::as_array_mut);
        for (item, id) in list.into_iter().flatten().zip(ids) {
            if item["sort"].is_null() {
                item["sort"] = id.into();
            }
        }
    }
}
