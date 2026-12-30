//! Run states for tests: built by hand or exported from the game (`agent/tests/snapshot.lua`).
#![allow(dead_code)] // every test uses a part of it

pub mod replay;

use balatro_exact::*;
use serde_json::Value;

#[track_caller]
pub fn number(v: &Value) -> f64 {
    let number = v.as_f64();
    assert!(number.is_some(), "not a number: {v}");
    number.unwrap_or_default()
}

#[track_caller]
fn int(v: &Value) -> i64 {
    let n = number(v);
    assert_eq!(n, n.trunc());
    n as i64
}

fn flag(v: &Value) -> bool {
    v.as_bool().unwrap_or(false)
}

pub fn suit(v: &Value) -> Suit {
    let name = v.as_str().expect("suit");
    Suit::ALL
        .into_iter()
        .find(|s| format!("{s:?}") == name)
        .expect("suit")
}

pub fn enhancement(v: &Value) -> Enhancement {
    Enhancement::ALL
        .into_iter()
        .find(|e| Some(e.key()) == v.as_str())
        .expect("enhancement")
}

pub fn edition(v: &Value) -> Edition {
    match v.as_str() {
        None => Edition::None,
        Some("foil") => Edition::Foil,
        Some("holo") => Edition::Holographic,
        Some("polychrome") => Edition::Polychrome,
        Some("negative") => Edition::Negative,
        Some(other) => panic!("edition {other}"),
    }
}

pub fn card(v: &Value) -> Card {
    let mut card = Card::new(
        // Cards for sale have no number yet.
        v["id"].as_f64().unwrap_or(0.0) as u32,
        int(&v["rank"]) as u8,
        suit(&v["suit"]),
    );
    card.enhancement = enhancement(&v["enhancement"]);
    card.edition = edition(&v["edition"]);
    card.seal = match v["seal"].as_str() {
        None => Seal::None,
        Some("Gold") => Seal::Gold,
        Some("Red") => Seal::Red,
        Some("Blue") => Seal::Blue,
        Some("Purple") => Seal::Purple,
        Some(other) => panic!("seal {other}"),
    };
    card.debuff = flag(&v["debuff"]);
    card.perma_bonus = int(&v["perma_bonus"]) as u32;
    card.played_this_ante = flag(&v["played_this_ante"]);
    card.face_down = flag(&v["face_down"]);
    card.forced_selection = flag(&v["forced"]);
    card
}

pub fn cards(v: &Value) -> Vec<Card> {
    v.as_array().expect("cards").iter().map(card).collect()
}

/// Sets everything that is stored in the game's `ability` table.
pub fn set_ability(joker: &mut Joker, ability: &Value) {
    let extra = &ability["extra"];
    let caino = joker.kind == JokerKind::Caino;
    joker.mult = number(&ability["mult"]);
    joker.x_mult = number(&ability[if caino { "caino_xmult" } else { "x_mult" }]);
    joker.chips = extra["chips"].as_f64().unwrap_or(0.0);
    joker.hand = ability["to_do_poker_hand"]
        .as_str()
        .map(|h| Hand::from_key(h).expect("hand"));
    joker.extra_value = int(&ability["extra_value"]) as i32;
    joker.hands_played_at_create = int(&ability["hands_played_at_create"]) as u32;
    let counter = match joker.kind {
        JokerKind::LoyaltyCard => &ability["loyalty_remaining"],
        JokerKind::Yorick => &ability["yorick_discards"],
        JokerKind::InvisibleJoker => &ability["invis_rounds"],
        JokerKind::Seltzer => extra,
        JokerKind::Rocket => &extra["dollars"],
        JokerKind::TurtleBean => &extra["h_size"],
        JokerKind::DriversLicense => &ability["driver_tally"],
        JokerKind::SteelJoker => &ability["steel_tally"],
        JokerKind::StoneJoker => &ability["stone_tally"],
        JokerKind::Cloud9 => &ability["nine_tally"],
        _ => return,
    };
    joker.counter = int(counter) as i32;
}

pub fn joker(id: usize, v: &Value) -> Joker {
    let kind = JokerKind::from_key(v["key"].as_str().unwrap()).expect("joker");
    let mut joker = Joker::new(kind, id as u32, 0);
    joker.edition = edition(&v["edition"]);
    joker.debuff = flag(&v["debuff"]);
    joker.face_down = flag(&v["face_down"]);
    joker.eternal = flag(&v["eternal"]);
    joker.perishable = flag(&v["perishable"]);
    joker.rental = flag(&v["rental"]);
    joker.perish_tally = v["ability"]["perish_tally"].as_f64().unwrap_or(0.0) as u8;
    joker.cost = int(&v["cost"]) as i32;
    joker.sell_cost = int(&v["sell_cost"]) as i32;
    set_ability(&mut joker, &v["ability"]);
    joker
}

pub fn consumable(id: usize, v: &Value) -> Consumable {
    Consumable {
        kind: ConsumableKind::from_key(v["key"].as_str().unwrap()).expect("consumable"),
        negative: edition(&v["edition"]) == Edition::Negative,
        debuff: flag(&v["debuff"]),
        id: id as u32,
        cost: int(&v["cost"]) as i32,
        sell_cost: int(&v["sell_cost"]) as i32,
        extra_value: int(&v["ability"]["extra_value"]) as i32,
    }
}

fn hand_name(v: &Value) -> Option<Hand> {
    v.as_str().map(|h| Hand::from_key(h).expect("hand"))
}

/// `hand` replaces the hand of the state, which is not sorted by position.
pub fn state(v: &Value, hand: &Value) -> RunState {
    let i = |key: &str| int(&v[key]);
    let blind = &v["blind"];
    let list = |key: &str| v[key].as_array().expect("list").iter().enumerate();
    let mut vouchers = Vouchers::default();
    for (_, key) in list("vouchers") {
        vouchers.insert(VoucherKind::from_key(key.as_str().unwrap()).expect("voucher"));
    }
    let mut state = RunState {
        stake: i("stake") as u8,
        back: BackKind::ALL
            .into_iter()
            .find(|b| v["back"] == b.info().name)
            .expect("back"),
        modifiers: Modifiers::default(),
        ante: i("ante") as i32,
        round: i("round") as u32,
        dollars: i("dollars"),
        bankrupt_at: i("bankrupt_at"),
        chips: number(&v["chips"]),
        hands_left: i("hands_left") as i32,
        discards_left: i("discards_left") as i32,
        round_hands_played: i("round_hands_played") as u32,
        round_discards_used: i("round_discards_used") as u32,
        hands_played: i("hands_played") as u32,
        skips: i("skips") as u32,
        unused_discards: i("unused_discards") as u32,
        probability: number(&v["probability"]),
        hands_per_round: i("hands_per_round") as i32,
        discards_per_round: i("discards_per_round") as i32,
        hand_size: i("hand_size") as i32,
        joker_slots: i("joker_slots") as i32,
        consumable_slots: i("consumable_slots") as i32,
        interest_cap: i("interest_cap"),
        interest_amount: i("interest_amount"),
        reroll_cost: i("reroll_cost") as i32,
        free_rerolls: i("free_rerolls") as i32,
        starting_deck_size: i("starting_deck_size") as i32,
        tarots_used: i("tarots_used") as u32,
        last_tarot_planet: v["last_tarot_planet"]
            .as_str()
            .and_then(ConsumableKind::from_key),
        gros_michel_extinct: flag(&v["gros_michel_extinct"]),
        most_played: hand_name(&v["most_played"]).expect("hand"),
        last_hand: hand_name(&v["last_hand"]),
        idol: Target {
            rank: int(&v["idol"]["rank"]) as u8,
            suit: suit(&v["idol"]["suit"]),
        },
        ancient: suit(&v["ancient"]),
        castle: suit(&v["castle"]),
        mail: i("mail") as u8,
        hands: Hand::ALL.map(|hand| {
            let h = &v["hands"][hand.info().key];
            HandLevel {
                level: int(&h["level"]) as i32,
                chips: number(&h["chips"]),
                mult: number(&h["mult"]),
                played: int(&h["played"]) as u32,
                played_this_round: int(&h["played_this_round"]) as u32,
                visible: flag(&h["visible"]),
            }
        }),
        blind: Blind {
            kind: blind["key"]
                .as_str()
                .map(|k| BlindKind::from_key(k).expect("blind")),
            chips: blind["chips"].as_f64().unwrap_or(0.0),
            disabled: flag(&blind["disabled"]),
            triggered: flag(&blind["triggered"]),
            prepped: flag(&blind["prepped"]),
            hands: Hand::ALL
                .into_iter()
                .filter(|h| flag(&blind["hands"][h.info().key]))
                .fold(0, |m, h| m | 1 << h as u8),
            only_hand: hand_name(&blind["only_hand"]),
            ..Blind::NONE
        },
        vouchers,
        jokers: list("jokers").map(|(i, j)| joker(i, j)).collect(),
        consumables: list("consumables").map(|(i, c)| consumable(i, c)).collect(),
        hand: cards(hand),
        deck: cards(&v["deck"]),
        discard: cards(&v["discard"]),
        next_id: 0,
    };
    state.next_id = 1 + state.playing_cards().map(|c| c.id).max().unwrap_or(0);
    state
}

/// A first round with the cards `hand` (rank and suit) drawn from a standard deck.
pub fn first_round(jokers: &[JokerKind], hand: &[(u8, Suit)]) -> RunState {
    let mut deck: Vec<Card> = (0..52u32)
        .map(|i| Card::new(i + 1, (i % 13) as u8 + 2, Suit::ALL[i as usize / 13]))
        .collect();
    let draw = |&(rank, suit): &(u8, Suit)| {
        let i = deck
            .iter()
            .position(|c| (c.rank, c.suit) == (rank, suit))
            .expect("card left");
        deck.remove(i)
    };
    let hand = hand.iter().map(draw).collect();
    let target = Target {
        rank: 14,
        suit: Suit::Spades,
    };
    RunState {
        stake: 1,
        back: BackKind::Red,
        modifiers: Modifiers::default(),
        ante: 1,
        round: 1,
        dollars: 10,
        bankrupt_at: 0,
        chips: 0.0,
        hands_left: 4,
        discards_left: 3,
        round_hands_played: 0,
        round_discards_used: 0,
        hands_played: 0,
        skips: 0,
        unused_discards: 0,
        probability: 1.0,
        hands_per_round: 4,
        discards_per_round: 4,
        hand_size: 8,
        joker_slots: 5,
        consumable_slots: 2,
        interest_cap: 25,
        interest_amount: 1,
        reroll_cost: 5,
        free_rerolls: 0,
        starting_deck_size: 52,
        tarots_used: 0,
        last_tarot_planet: None,
        gros_michel_extinct: false,
        most_played: Hand::HighCard,
        last_hand: None,
        idol: target,
        ancient: Suit::Spades,
        castle: Suit::Spades,
        mail: 14,
        hands: Hand::ALL.map(HandLevel::new),
        blind: Blind {
            kind: Some(BlindKind::SmallBlind),
            chips: 300.0,
            ..Blind::NONE
        },
        vouchers: Vouchers::default(),
        jokers: jokers
            .iter()
            .zip(0..)
            .map(|(&kind, id)| Joker::new(kind, id, 0))
            .collect(),
        consumables: Vec::new(),
        hand,
        deck,
        discard: Vec::new(),
        next_id: 53,
    }
}

/// Spoils the values that the game derives from the rest of the state in every frame.
pub fn spoil_derived(joker: &mut Joker) {
    use JokerKind::*;
    match joker.kind {
        Throwback | JokerStencil => joker.x_mult = -7.0,
        Swashbuckler => joker.mult = -7.0,
        DriversLicense | SteelJoker | StoneJoker | Cloud9 => joker.counter = -7,
        _ => {}
    }
}
