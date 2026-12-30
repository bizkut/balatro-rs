//! Turns the state that the game exports into a run. Reads only what a player can see.

use crate::read::{Field, Result};
use balatro_exact::*;

fn suit(name: &str) -> Option<Suit> {
    Some(match name {
        "Spades" => Suit::Spades,
        "Hearts" => Suit::Hearts,
        "Clubs" => Suit::Clubs,
        "Diamonds" => Suit::Diamonds,
        _ => return None,
    })
}

fn blind_state(name: &str) -> Option<BlindState> {
    Some(match name {
        "Upcoming" => BlindState::Upcoming,
        "Select" => BlindState::Select,
        "Current" => BlindState::Current,
        "Defeated" => BlindState::Defeated,
        "Skipped" => BlindState::Skipped,
        _ => return None,
    })
}

fn phase(name: &str) -> Option<Phase> {
    Some(match name {
        "blind" => Phase::Blind,
        "hand" => Phase::Hand,
        "cash_out" => Phase::CashOut,
        "shop" => Phase::Shop,
        "pack" => Phase::Pack,
        _ => return None,
    })
}

/// A pack of this set; its size does not matter once it is open.
fn pack_kind(set: &str) -> Option<PackKind> {
    Some(match set {
        "Arcana" => PackKind::ArcanaNormal1,
        "Celestial" => PackKind::CelestialNormal1,
        "Spectral" => PackKind::SpectralNormal1,
        "Standard" => PackKind::StandardNormal1,
        "Buffoon" => PackKind::BuffoonNormal1,
        _ => return None,
    })
}

fn edition(v: &Field) -> Result<Edition> {
    let of = |name: &str| {
        Some(match name {
            "foil" => Edition::Foil,
            "holo" => Edition::Holographic,
            "polychrome" => Edition::Polychrome,
            "negative" => Edition::Negative,
            _ => return None,
        })
    };
    Ok(v.maybe_named(of, "an edition")?.unwrap_or(Edition::None))
}

fn card(v: &Field) -> Result<Card> {
    let rank = v.get("rank");
    let mut card = Card::new(
        v.get("sort").int()?,
        rank.int()?,
        v.get("suit").named(suit, "a suit")?,
    );
    if !(2..=14).contains(&card.rank) {
        return Err(rank.wrong("a rank from 2 to 14"));
    }
    let enhancement = |key: &str| Enhancement::ALL.into_iter().find(|e| e.key() == key);
    card.enhancement = v
        .get("enhancement")
        .named(enhancement, "the key of an enhancement")?;
    card.edition = edition(&v.get("edition"))?;
    let seal = |name: &str| {
        Some(match name {
            "Gold" => Seal::Gold,
            "Red" => Seal::Red,
            "Blue" => Seal::Blue,
            "Purple" => Seal::Purple,
            _ => return None,
        })
    };
    card.seal = v
        .get("seal")
        .maybe_named(seal, "a seal")?
        .unwrap_or(Seal::None);
    card.debuff = v.get("debuff").flag()?;
    card.perma_bonus = v.get("perma_bonus").int_or(0)?;
    card.played_this_ante = v.get("played_this_ante").flag()?;
    Ok(card)
}

fn joker(v: &Field) -> Result<Joker> {
    let kind = v
        .get("key")
        .named(JokerKind::from_key, "the key of a joker")?;
    let mut joker = Joker::new(kind, v.get("sort").int()?, 0);
    joker.edition = edition(&v.get("edition"))?;
    joker.debuff = v.get("debuff").flag()?;
    joker.face_down = v.get("face_down").flag()?;
    joker.eternal = v.get("eternal").flag()?;
    joker.perishable = v.get("perishable").flag()?;
    joker.rental = v.get("rental").flag()?;
    joker.pinned = v.get("pinned").flag()?;
    joker.cost = v.get("cost").int()?;
    joker.sell_cost = v.get("sell_cost").int()?;

    let ability = v.get("ability");
    let extra = ability.get("extra");
    let caino = kind == JokerKind::Caino;
    joker.perish_tally = ability.get("perish_tally").int_or(0)?;
    joker.mult = ability.get("mult").number()?;
    joker.x_mult = ability
        .get(if caino { "caino_xmult" } else { "x_mult" })
        .number()?;
    // `extra` is a table for some jokers and a number for others.
    joker.chips = extra.get("chips").number_or(0.0)?;
    joker.hand = ability
        .get("to_do_poker_hand")
        .maybe_named(Hand::from_key, "a poker hand")?;
    joker.extra_value = ability.get("extra_value").int_or(0)?;
    joker.hands_played_at_create = ability.get("hands_played_at_create").int_or(0)?;
    let counter = match kind {
        JokerKind::LoyaltyCard => ability.get("loyalty_remaining"),
        JokerKind::Yorick => ability.get("yorick_discards"),
        JokerKind::InvisibleJoker => ability.get("invis_rounds"),
        JokerKind::Seltzer => extra,
        JokerKind::Rocket => extra.get("dollars"),
        JokerKind::TurtleBean => extra.get("h_size"),
        JokerKind::DriversLicense => ability.get("driver_tally"),
        JokerKind::SteelJoker => ability.get("steel_tally"),
        JokerKind::StoneJoker => ability.get("stone_tally"),
        JokerKind::Cloud9 => ability.get("nine_tally"),
        _ => return Ok(joker),
    };
    // The game counts some of them only once the joker is owned.
    joker.counter = counter.int_or(joker.counter)?;
    Ok(joker)
}

fn consumable(v: &Field) -> Result<Consumable> {
    Ok(Consumable {
        kind: v
            .get("key")
            .named(ConsumableKind::from_key, "the key of a consumable")?,
        negative: edition(&v.get("edition"))? == Edition::Negative,
        debuff: v.get("debuff").flag()?,
        id: v.get("sort").int()?,
        cost: v.get("cost").int()?,
        sell_cost: v.get("sell_cost").int()?,
        extra_value: v.get("ability").get("extra_value").int_or(0)?,
    })
}

fn offer(v: &Field) -> Result<Offer> {
    let item = match v.get("set").text()? {
        "Joker" => Item::Joker(joker(v)?),
        "PlayingCard" => Item::Card(card(v)?),
        _ => Item::Consumable(consumable(v)?),
    };
    Ok(Offer {
        item,
        // In packs nothing has a price.
        cost: v.get("cost").int_or(0)?,
        couponed: v.get("ability").get("couponed").flag()?,
    })
}

fn blind(v: &Field) -> Result<Blind> {
    if v.is_null() {
        return Ok(Blind::NONE);
    }
    let mut hands = 0;
    for hand in Hand::ALL {
        if v.get("hands").get(hand.info().key).flag()? {
            hands |= 1 << hand as u8;
        }
    }
    let kind = v
        .get("key")
        .named(BlindKind::from_key, "the key of a blind")?;
    // The game keeps the hands of The Eye and The Mouth until they come again.
    Ok(Blind {
        kind: Some(kind),
        chips: v.get("chips").number()?,
        disabled: v.get("disabled").flag()?,
        triggered: v.get("triggered").flag()?,
        prepped: v.get("prepped").flag()?,
        hands: if kind == BlindKind::TheEye { hands } else { 0 },
        only_hand: if kind == BlindKind::TheMouth {
            v.get("only_hand")
                .maybe_named(Hand::from_key, "a poker hand")?
        } else {
            None
        },
        ..Blind::NONE
    })
}

/// The cards of the hand, the deck and the discard pile. Which card lies face down where is not known, so any cards that
/// were not seen can take these places.
fn cards(v: &Field) -> Result<(Vec<Card>, Vec<Card>, Vec<Card>)> {
    let mut unseen = v.get("unseen").map(card)?;
    // In no other order than that of their age, whatever the game sent.
    unseen.sort_by_key(|card| card.id);
    let mut hand = Vec::new();
    for place in v.get("hand").list()? {
        let hidden = place.get("face_down").flag()?;
        let mut card = if hidden {
            let any = unseen.pop();
            any.ok_or_else(|| place.wrong("one of the unseen cards, there are too few"))?
        } else {
            card(&place)?
        };
        card.face_down = hidden;
        card.forced_selection = place.get("forced").flag()?;
        hand.push(card);
    }
    let size = v.get("deck_size");
    let hidden = unseen.len().checked_sub(size.int::<usize>()?);
    let hidden =
        hidden.ok_or_else(|| size.wrong(format!("at most {} unseen cards", unseen.len())))?;
    let mut discard = v.get("discard").map(card)?;
    let face_down = unseen.drain(..hidden);
    discard.extend(face_down.map(|card| Card {
        face_down: true,
        ..card
    }));
    Ok((hand, unseen, discard))
}

fn state(v: &Field) -> Result<RunState> {
    let hand_key = |name: &str| v.get(name).maybe_named(Hand::from_key, "a poker hand");
    let (hand, deck, discard) = cards(v)?;
    let mut vouchers = Vouchers::default();
    for key in v.get("vouchers").list()? {
        vouchers.insert(key.named(VoucherKind::from_key, "the key of a voucher")?);
    }
    let mut hands = Hand::ALL.map(HandLevel::new);
    for hand in Hand::ALL {
        let of = v.get("hands").get(hand.info().key);
        hands[hand as usize] = HandLevel {
            level: of.get("level").int()?,
            chips: of.get("chips").number()?,
            mult: of.get("mult").number()?,
            played: of.get("played").int()?,
            played_this_round: of.get("played_this_round").int()?,
            visible: of.get("visible").flag()?,
        };
    }
    let idol = v.get("idol");
    let mut jokers = v.get("jokers").map(joker)?;
    // Amber Acorn has mixed them.
    if jokers.iter().any(|joker| joker.face_down) {
        jokers.sort_by_key(|joker| joker.id);
    }
    let of_suit =
        |v: Field| -> Result<Suit> { Ok(v.maybe_named(suit, "a suit")?.unwrap_or(Suit::Spades)) };
    let back = |name: &str| BackKind::ALL.into_iter().find(|b| b.info().name == name);
    let stake = v.get("stake");
    if !(1..=8).contains(&stake.int::<u8>()?) {
        return Err(stake.wrong("a stake from 1 to 8"));
    }
    let next_id = 1
        + (hand.iter().chain(&deck).chain(&discard))
            .map(|card| card.id)
            .chain(jokers.iter().map(|joker| joker.id))
            .max()
            .unwrap_or(0);
    Ok(RunState {
        stake: stake.int()?,
        back: v.get("back").named(back, "the name of a deck")?,
        modifiers: Modifiers::default(),
        ante: v.get("ante").int()?,
        round: v.get("round").int()?,
        dollars: v.get("dollars").int()?,
        bankrupt_at: v.get("bankrupt_at").int()?,
        chips: v.get("chips").number()?,
        hands_left: v.get("hands_left").int()?,
        discards_left: v.get("discards_left").int()?,
        round_hands_played: v.get("round_hands_played").int()?,
        round_discards_used: v.get("round_discards_used").int()?,
        hands_played: v.get("hands_played").int()?,
        skips: v.get("skips").int()?,
        unused_discards: v.get("unused_discards").int()?,
        probability: v.get("probability").number()?,
        hands_per_round: v.get("hands_per_round").int()?,
        discards_per_round: v.get("discards_per_round").int()?,
        hand_size: v.get("hand_size").int()?,
        joker_slots: v.get("joker_slots").int()?,
        consumable_slots: v.get("consumable_slots").int()?,
        interest_cap: v.get("interest_cap").int()?,
        interest_amount: v.get("interest_amount").int()?,
        reroll_cost: v.get("reroll_cost").int()?,
        free_rerolls: v.get("free_rerolls").int()?,
        starting_deck_size: v.get("starting_deck_size").int()?,
        tarots_used: v.get("tarots_used").int()?,
        last_tarot_planet: v
            .get("last_tarot_planet")
            .maybe_named(ConsumableKind::from_key, "the key of a consumable")?,
        gros_michel_extinct: v.get("gros_michel_extinct").flag()?,
        most_played: hand_key("most_played")?.unwrap_or(Hand::HighCard),
        last_hand: hand_key("last_hand")?,
        idol: Target {
            rank: idol.get("rank").int_or(14)?,
            suit: of_suit(idol.get("suit"))?,
        },
        ancient: of_suit(v.get("ancient"))?,
        castle: of_suit(v.get("castle"))?,
        mail: v.get("mail").int_or(14)?,
        hands,
        blind: blind(&v.get("blind"))?,
        vouchers,
        jokers,
        consumables: v.get("consumables").map(consumable)?,
        hand,
        deck,
        discard,
        next_id,
    })
}

fn shop(v: &Field) -> Result<Shop> {
    Ok(Shop {
        items: v.get("cards").map(offer)?,
        vouchers: v.get("vouchers").map(|v| {
            Ok(VoucherOffer {
                kind: v
                    .get("key")
                    .named(VoucherKind::from_key, "the key of a voucher")?,
                cost: v.get("cost").int()?,
            })
        })?,
        packs: v.get("packs").map(|v| {
            Ok(PackOffer {
                kind: v
                    .get("key")
                    .named(PackKind::from_key, "the key of a pack")?,
                cost: v.get("cost").int()?,
                couponed: v.get("ability").get("couponed").flag()?,
            })
        })?,
    })
}

/// The run that the game shows, as far as a player can know it: the order of the deck, cards that lie face down and
/// everything that comes later are not the real ones. `seed` decides about those.
pub fn read_state(v: &serde_json::Value, locks: &Locks, seed: &str) -> Result<Run> {
    let v = Field::new(v);
    let format = v.get("format");
    if format.int::<i32>()? != crate::ffi::FORMAT {
        return Err(format.wrong(crate::ffi::FORMAT));
    }
    let phase = v.get("phase").named(phase, "a phase")?;
    let state = state(&v)?;
    let mut blinds = Blinds {
        next: Slot::Boss,
        kinds: [
            BlindKind::SmallBlind,
            BlindKind::BigBlind,
            BlindKind::TheHook,
        ],
        states: [BlindState::Upcoming; 3],
        tags: [TagKind::Handy; 2],
        boss_rerolled: v.get("boss_rerolled").flag()?,
    };
    for (i, name) in ["Small", "Big", "Boss"].into_iter().enumerate() {
        let choice = v.get("blind_choices").get(name);
        blinds.kinds[i] = choice.named(BlindKind::from_key, "the key of a blind")?;
        let state = v.get("blind_states").get(name);
        blinds.states[i] = state.named(blind_state, "the state of a blind")?;
        if let Some(tag) = blinds.tags.get_mut(i) {
            let key = v.get("blind_tags").get(name);
            *tag = key.named(TagKind::from_key, "the key of a tag")?;
        }
    }
    let waiting = |s: &BlindState| !matches!(s, BlindState::Defeated | BlindState::Skipped);
    if let Some(next) = blinds.states.iter().position(waiting) {
        blinds.next = Slot::ALL[next];
    }
    let orbital = match v.get("orbital").some() {
        None => None,
        Some(hands) => {
            let of = |name| hands.get(name).maybe_named(Hand::from_key, "a poker hand");
            let (small, big) = (of("Small")?, of("Big")?);
            // The game chooses them when it first shows the tag.
            (small.or(big)).map(|any| [small.unwrap_or(any), big.unwrap_or(any), any])
        }
    };
    let tags = v.get("tags").map(|tag| {
        let kind = tag
            .get("key")
            .named(TagKind::from_key, "the key of a tag")?;
        // Other tags have a text that stands for no hand.
        let hand = if kind == TagKind::Orbital {
            tag.get("hand")
                .maybe_named(Hand::from_key, "a poker hand")?
        } else {
            None
        };
        Ok(Tag { kind, hand })
    })?;
    let pack = if phase == Phase::Pack {
        let pack = v.get("pack");
        let kind = pack.get("set").named(pack_kind, "the set of a pack")?;
        let choices = pack.get("choices").int()?;
        Some((kind, pack.get("cards").map(offer)?, choices))
    } else {
        None
    };
    Ok(Run::restore(
        Known {
            state,
            phase,
            blinds,
            orbital,
            tags,
            shop: if phase == Phase::Shop {
                shop(&v.get("shop"))?
            } else {
                Shop::default()
            },
            pack,
            ectoplasm_cost: v.get("ectoplasm_cost").int()?,
            locks: locks.clone(),
        },
        seed,
    ))
}
