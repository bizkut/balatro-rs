//! Replays complete runs of the real game: starts from the seed, repeats every recorded action and compares the
//! complete state before each one. `BALATRO_ORACLE` is a directory with `trace*.jsonl` files or one such file.

mod common;

use balatro_exact::*;
use common::*;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

fn find<T: Copy>(all: &[T], key: &Value, key_of: impl Fn(T) -> &'static str) -> T {
    let found = all.iter().find(|x| key == key_of(**x));
    *found.unwrap_or_else(|| panic!("unknown key {key}"))
}

fn position(v: &Value) -> usize {
    number(v) as usize - 1
}

fn positions(v: &Value) -> Cards {
    v.as_array()
        .map_or(0, |list| list.iter().fold(0, |m, i| m | 1 << position(i)))
}

fn edition_named(v: &Value) -> Edition {
    edition(&v["edition"])
}

/// Performs a recorded action.
/// A move of the player. Help from outside the rules and sorting the jokers are none.
fn action(v: &Value) -> Option<Action> {
    let index = v["index"].as_u64().map_or(0, |i| i as u8 - 1);
    let area = v["area"].as_str().unwrap_or("");
    let cards = positions(&v["cards"]);
    let targets = positions(&v["targets"]);
    let source = v["rightmost"].as_u64().map(|i| i as u8 - 1);
    Some(match (v["act"].as_str().expect("act"), area) {
        ("select_blind", _) => Action::SelectBlind,
        ("skip_blind", _) => Action::SkipBlind,
        ("reroll_boss", _) => Action::RerollBoss,
        ("play", _) => Action::Play(cards),
        ("discard", _) => Action::Discard(cards),
        ("cash_out", _) => Action::CashOut,
        ("leave_shop", _) => Action::LeaveShop,
        ("reroll", _) => Action::Reroll,
        ("buy", _) => Action::Buy(index),
        ("buy_and_use", _) => Action::BuyAndUse(index),
        ("redeem", _) => Action::Redeem(index),
        ("open", _) => Action::Open(index),
        ("sell", "joker") => Action::SellJoker(index),
        ("sell", _) => Action::SellConsumable(index),
        ("use", "pack") => Action::UsePack {
            index,
            targets,
            source,
        },
        ("use", _) => Action::Use {
            index,
            targets,
            source,
        },
        ("take", _) => Action::Take(index),
        ("skip_pack", _) => Action::SkipPack,
        _ => return None,
    })
}

fn perform(run: &mut Run, v: &Value) -> Result<(), Illegal> {
    if let Some(action) = action(v) {
        return run.step(action);
    }
    let key = v["key"].as_str().unwrap_or("");
    match v["act"].as_str().expect("act") {
        "arrange_jokers" => {
            let order: Vec<_> = v["order"]
                .as_array()
                .unwrap()
                .iter()
                .map(position)
                .collect();
            run.arrange_jokers(&order);
        }
        "grant_joker" => {
            run.grant_joker(JokerKind::from_key(key).expect("joker"), edition_named(v));
        }
        "grant_consumable" => {
            run.grant_consumable(ConsumableKind::from_key(key).expect("consumable"));
        }
        "grant_tag" => {
            run.grant_tag(TagKind::from_key(key).expect("tag"), None);
        }
        "grant_dollars" => {
            run.grant_dollars(number(&v["amount"]) as i64);
        }
        "grant_boss" => {
            run.blinds.kinds[2] = BlindKind::from_key(key).expect("boss");
        }
        "grant_voucher" => {
            run.grant_voucher(VoucherKind::from_key(key).expect("voucher"));
        }
        "grant_ante" => {
            run.state.ante += number(&v["amount"]) as i32;
        }
        "grant_levels" => {
            for hand in Hand::ALL {
                run.grant_levels(hand, number(&v["amount"]) as i32);
            }
        }
        other => panic!("unknown action {other}"),
    }
    Ok(())
}

#[derive(Default)]
struct Diff(Vec<String>);

impl Diff {
    fn check<T: PartialEq + Debug>(&mut self, what: &str, ours: T, theirs: T) {
        if ours != theirs {
            self.0
                .push(format!("{what}: {ours:?} instead of {theirs:?}"));
        }
    }

    fn check_list<T: PartialEq + Debug>(&mut self, what: &str, ours: &[T], theirs: &[T]) {
        self.check(&format!("number of {what}"), ours.len(), theirs.len());
        let mut pairs = ours.iter().zip(theirs).enumerate();
        if let Some((i, (a, b))) = pairs.find(|(_, (a, b))| a != b) {
            self.0.push(format!("{what} {i}: {a:?} instead of {b:?}"));
        }
    }
}

/// What the export says about a playing card.
fn plain_card(card: &Card, in_hand: bool) -> Card {
    Card {
        id: 0,
        original_suit: card.suit,
        in_deck: false,
        face_down: in_hand && card.face_down,
        ..*card
    }
}

fn plain_joker(joker: &Joker) -> Joker {
    // Sums of 0.1 and similar steps are the same numbers as in the game, so no tolerance is needed.
    Joker {
        id: 0,
        in_deck: false,
        pinned: false,
        ..*joker
    }
}

fn plain_cards(cards: &[Card], in_hand: bool) -> Vec<Card> {
    cards.iter().map(|card| plain_card(card, in_hand)).collect()
}

fn plain_offer(offer: &Offer) -> (String, i32) {
    let item = match &offer.item {
        Item::Joker(joker) => {
            let mut joker = Joker {
                cost: 0,
                ..plain_joker(joker)
            };
            spoil_derived(&mut joker);
            format!("{joker:?}")
        }
        Item::Consumable(card) => format!(
            "{:?}",
            Consumable {
                id: 0,
                cost: 0,
                ..*card
            }
        ),
        Item::Card(card) => format!("{:?}", plain_card(card, false)),
    };
    (item, offer.cost)
}

fn read_offer(v: &Value) -> (String, i32) {
    let item = match v["set"].as_str().expect("set") {
        "Joker" => Item::Joker(joker(0, v)),
        "PlayingCard" => Item::Card(card(v)),
        _ => Item::Consumable(consumable(0, v)),
    };
    plain_offer(&Offer {
        item,
        cost: number(&v["cost"]) as i32,
        couponed: false,
    })
}

/// Sort ids say which card is older. They are other numbers than ours but must have the same order.
fn check_age(diff: &mut Diff, ours: &[Card], theirs: &Value) {
    let sorted = |ids: Vec<f64>| {
        let mut order: Vec<usize> = (0..ids.len()).collect();
        order.sort_by(|&a, &b| ids[a].total_cmp(&ids[b]));
        order
    };
    let list = theirs.as_array().unwrap();
    if list.iter().all(|c| c["sort"].is_number()) && list.len() == ours.len() {
        let theirs = sorted(list.iter().map(|c| number(&c["sort"])).collect());
        diff.check(
            "age of the cards",
            sorted(ours.iter().map(|c| f64::from(c.id)).collect()),
            theirs,
        );
    }
}

/// Without the last digit of packs, which only selects a picture.
fn pack_name(key: &str) -> String {
    key.trim_end_matches(|c: char| c.is_ascii_digit())
        .to_string()
}

fn compare(run: &Run, v: &Value) -> Vec<String> {
    let mut diff = Diff::default();
    let theirs = state(v, &v["hand"]);
    let mut ours = run.state.clone();
    ours.refresh_jokers();

    macro_rules! same {
        ($($field:ident),*) => { $(diff.check(stringify!($field), ours.$field, theirs.$field);)* };
    }
    same!(
        stake,
        back,
        ante,
        round,
        dollars,
        bankrupt_at,
        chips,
        hands_left,
        discards_left,
        round_hands_played,
        round_discards_used,
        hands_played,
        skips,
        unused_discards,
        probability,
        hands_per_round,
        discards_per_round,
        joker_slots,
        consumable_slots,
        interest_cap,
        interest_amount,
        reroll_cost,
        free_rerolls,
        starting_deck_size,
        tarots_used,
        last_tarot_planet,
        gros_michel_extinct,
        most_played,
        last_hand,
        idol,
        ancient,
        castle,
        mail,
        vouchers
    );
    diff.check("hand_size", ours.hand_size.max(0), theirs.hand_size);
    for hand in Hand::ALL {
        let i = hand as usize;
        diff.check(&format!("{hand:?}"), ours.hands[i], theirs.hands[i]);
    }
    // Selecting cards already changes `triggered`, but playing a hand sets it again.
    let blind = Blind {
        triggered: theirs.blind.triggered,
        discards_sub: 0,
        hands_sub: 0,
        ..ours.blind
    };
    if blind.kind.is_some() || theirs.blind.kind.is_some() {
        // The game keeps the hands of The Eye and The Mouth until they come again.
        let mut theirs = theirs.blind;
        if theirs.kind != Some(BlindKind::TheEye) {
            theirs.hands = 0;
        }
        if theirs.kind != Some(BlindKind::TheMouth) {
            theirs.only_hand = None;
        }
        diff.check("blind", blind, theirs);
    }
    let jokers = |state: &RunState| state.jokers.iter().map(plain_joker).collect::<Vec<_>>();
    diff.check_list("joker", &jokers(&ours), &jokers(&theirs));
    let consumables = |state: &RunState| {
        state
            .consumables
            .iter()
            .map(|c| Consumable { id: 0, ..*c })
            .collect::<Vec<_>>()
    };
    diff.check_list("consumable", &consumables(&ours), &consumables(&theirs));
    for (what, ours, theirs, list) in [
        ("hand", &ours.hand, &theirs.hand, &v["hand"]),
        ("deck", &ours.deck, &theirs.deck, &v["deck"]),
        ("discard", &ours.discard, &theirs.discard, &v["discard"]),
    ] {
        let in_hand = what == "hand";
        diff.check_list(
            what,
            &plain_cards(ours, in_hand),
            &plain_cards(theirs, in_hand),
        );
        check_age(&mut diff, ours, list);
    }

    let tag_name = |tag: &Tag| {
        (
            tag.kind.info().key.to_string(),
            tag.hand.map(|h| h.info().key.to_string()),
        )
    };
    let tags: Vec<_> = run.tags.iter().map(tag_name).collect();
    let read_tag = |t: &Value| {
        let key = t["key"].as_str().unwrap().to_string();
        let hand = t["hand"]
            .as_str()
            .filter(|_| key == "tag_orbital")
            .map(String::from);
        (key, hand)
    };
    let theirs: Vec<_> = v["tags"].as_array().unwrap().iter().map(read_tag).collect();
    diff.check_list("tag", &tags, &theirs);

    // The rest is only part of the snapshots before an action.
    let Some(phase) = v["phase"].as_str() else {
        return diff.0;
    };
    let ours = match run.phase {
        Phase::Blind => "blind",
        Phase::Hand => "hand",
        Phase::CashOut => "cash_out",
        Phase::Shop => "shop",
        Phase::Pack => "pack",
        Phase::Over => "over",
    };
    diff.check("phase", ours, phase);
    if let Some(won) = v["won"].as_bool() {
        diff.check("won", run.won, won);
    }
    diff.check(
        "next blind",
        &format!("{:?}", run.blinds.next)[..],
        v["blind_on_deck"].as_str().unwrap(),
    );
    for slot in Slot::ALL {
        let (name, i) = (format!("{slot:?}"), slot as usize);
        let kind = run.blinds.kinds[i].info().key;
        diff.check(
            "blind choice",
            kind,
            v["blind_choices"][&name].as_str().unwrap(),
        );
        let state = format!("{:?}", run.blinds.states[i]);
        diff.check(
            "blind state",
            &state[..],
            v["blind_states"][&name].as_str().unwrap(),
        );
        if let Some(tag) = run.blinds.tags.get(i) {
            diff.check(
                "blind tag",
                tag.info().key,
                v["blind_tags"][&name].as_str().unwrap(),
            );
        }
    }
    diff.check(
        "voucher",
        run.voucher.map(|k| k.info().key),
        v["voucher"].as_str(),
    );
    if phase == "cash_out" {
        diff.check("payout", run.payout as f64, number(&v["payout"]));
    }
    if phase == "shop" {
        let shop = &v["shop"];
        let offers = |list: &Value| {
            list.as_array()
                .unwrap()
                .iter()
                .map(read_offer)
                .collect::<Vec<_>>()
        };
        let ours: Vec<_> = run.shop.items.iter().map(plain_offer).collect();
        diff.check_list("shop item", &ours, &offers(&shop["cards"]));
        let priced = |v: &Value| {
            (
                v["key"].as_str().unwrap().to_string(),
                number(&v["cost"]) as i32,
            )
        };
        let ours: Vec<_> = (run.shop.vouchers.iter())
            .map(|o| (o.kind.info().key.to_string(), o.cost))
            .collect();
        let theirs: Vec<_> = shop["vouchers"]
            .as_array()
            .unwrap()
            .iter()
            .map(priced)
            .collect();
        diff.check_list("shop voucher", &ours, &theirs);
        let ours: Vec<_> = run
            .shop
            .packs
            .iter()
            .map(|o| (pack_name(o.kind.info().key), o.cost))
            .collect();
        let theirs: Vec<_> = (shop["packs"].as_array().unwrap().iter())
            .map(|v| {
                (
                    pack_name(v["key"].as_str().unwrap()),
                    number(&v["cost"]) as i32,
                )
            })
            .collect();
        diff.check_list("shop pack", &ours, &theirs);
    }
    if phase == "pack" {
        let pack = run.pack.as_ref();
        let ours: Vec<_> = pack
            .iter()
            .flat_map(|p| &p.cards)
            .map(plain_offer)
            .collect();
        let theirs: Vec<_> = v["pack"]["cards"]
            .as_array()
            .unwrap()
            .iter()
            .map(read_offer)
            .collect();
        diff.check_list("pack card", &ours, &theirs);
        let choices = pack.map_or(0, |p| p.choices);
        diff.check(
            "pack choices",
            f64::from(choices),
            number(&v["pack"]["choices"]),
        );
    }
    diff.0
}

/// The end of a run: a won game is shown before the blind is removed, a lost one while its events still run.
fn compare_end(run: &Run, line: &Value) -> Vec<String> {
    let (mut diff, v) = (Diff::default(), &line["state"]);
    let won = line["finished"] == "won";
    if won {
        diff.check("won", run.won, true);
    }
    diff.check("lost", run.phase == Phase::Over, !won);
    let theirs = state(v, &v["hand"]);
    diff.check("ante", run.state.ante, theirs.ante);
    diff.check("round", run.state.round, theirs.round);
    diff.check("chips", run.state.chips, theirs.chips);
    diff.check("hands", run.state.hands, theirs.hands);
    diff.0
}

/// The order of the poker hands is not recorded in older traces. A wrong To Do List or most played hand tells which
/// two hands are swapped.
fn swapped_hands(run: &Run, v: &Value) -> Option<(Hand, Hand)> {
    let theirs = v["jokers"].as_array()?.iter();
    let offered = v["shop"]["cards"]
        .as_array()
        .into_iter()
        .chain(v["pack"]["cards"].as_array());
    let theirs = theirs.chain(offered.flatten());
    let packed = run.pack.iter().flat_map(|p| &p.cards);
    let offers = run
        .shop
        .items
        .iter()
        .chain(packed)
        .filter_map(|o| match o.item {
            Item::Joker(joker) => Some(joker),
            _ => None,
        });
    let ours: Vec<Hand> = run
        .state
        .jokers
        .iter()
        .copied()
        .chain(offers)
        .filter_map(|j| j.hand)
        .collect();
    let theirs: Vec<Hand> = theirs
        .filter_map(|j| {
            j["ability"]["to_do_poker_hand"]
                .as_str()
                .and_then(Hand::from_key)
        })
        .collect();
    let pairs = ours.into_iter().zip(theirs);
    let most_played = Hand::from_key(v["most_played"].as_str()?)?;
    pairs
        .chain([(run.state.most_played, most_played)])
        .find(|(a, b)| a != b)
}

struct Recording {
    options: Options,
    seed: String,
    knows_order: bool,
    lines: Vec<Value>,
}

fn read(path: &PathBuf) -> Vec<Recording> {
    let mut runs: Vec<Recording> = Vec::new();
    let mut start = Value::Null;
    let mut fresh = true;
    for line in BufReader::new(File::open(path).unwrap()).lines() {
        let line: Value = serde_json::from_str(&line.unwrap()).unwrap();
        if line["start"].is_object() {
            start = line["start"].clone();
            fresh = true;
            continue;
        }
        if fresh {
            let v = &line["state"];
            let order = start["hands"].as_array();
            let hands: Option<Vec<Hand>> = order.map(|o| {
                o.iter()
                    .map(|h| Hand::from_key(h.as_str().unwrap()).unwrap())
                    .collect()
            });
            runs.push(Recording {
                options: Options {
                    deck: find(&BackKind::ALL, &v["back"], |b| b.info().name),
                    stake: number(&v["stake"]) as u8,
                    locks: Locks::default(),
                    hand_order: hands.map_or(Hand::ALL, |h| h.try_into().unwrap()),
                },
                seed: v["seed"].as_str().unwrap().to_string(),
                knows_order: !start.is_null(),
                lines: Vec::new(),
            });
            fresh = false;
        }
        fresh |= line["finished"].is_string();
        runs.last_mut().unwrap().lines.push(line);
    }
    runs
}

/// Returns the number of states that were equal and the first difference.
fn replay(recording: &mut Recording) -> (usize, Option<String>) {
    let mut guesses = 0;
    'again: loop {
        let mut run = Run::new(&recording.seed, &recording.options);
        let mut last = String::from("start");
        for (n, line) in recording.lines.iter().enumerate() {
            let v = &line["state"];
            let finished = line["finished"].is_string();
            let diffs = match line["finished"].as_str() {
                Some("won" | "lost") => compare_end(&run, line),
                // Stopped somewhere, maybe in the middle of an event.
                Some(_) => Vec::new(),
                None => compare(&run, v),
            };
            if !diffs.is_empty() {
                let swap =
                    swapped_hands(&run, v).filter(|_| !recording.knows_order && guesses < 100);
                if let Some((a, b)) = swap {
                    guesses += 1;
                    let order = &mut recording.options.hand_order;
                    let at = |hand| order.iter().position(|h| *h == hand).unwrap();
                    let (a, b) = (at(a), at(b));
                    order.swap(a, b);
                    continue 'again;
                }
                let list = diffs.join("\n    ");
                return (n, Some(format!("state {n} after {last}:\n    {list}")));
            }
            if finished {
                break;
            }
            for refused in line["refused"].as_array().into_iter().flatten() {
                if action(refused).is_some_and(|a| run.is_legal(a)) {
                    return (n, Some(format!("state {n}: allowed {refused}")));
                }
            }
            if perform(&mut run, &line["action"]).is_err() {
                return (n, Some(format!("state {n}: refused {}", line["action"])));
            }
            last = line["action"].to_string();
        }
        return (recording.lines.len(), None);
    }
}

#[test]
fn replays_whole_runs() {
    let Some(path) = std::env::var_os("BALATRO_ORACLE").map(PathBuf::from) else {
        println!("skipped: BALATRO_ORACLE is not set");
        return;
    };
    let is_trace = |p: &PathBuf| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with("trace") && name.ends_with(".jsonl")
    };
    let mut files = vec![path.clone()];
    if path.is_dir() {
        files = std::fs::read_dir(&path)
            .unwrap()
            .map(|f| f.unwrap().path())
            .collect();
    }
    files.retain(is_trace);
    files.sort();
    let mut failures = BTreeMap::new();
    for file in &files {
        let (mut runs, mut states, mut total) = (0, 0, 0);
        for mut recording in read(file) {
            let (equal, failure) = replay(&mut recording);
            runs += 1;
            states += equal;
            total += recording.lines.len();
            if let Some(failure) = failure {
                let Options { deck, stake, .. } = &recording.options;
                let name = format!(
                    "{} {} {deck:?} stake {stake}",
                    file.display(),
                    recording.seed
                );
                failures.insert(name, failure);
            }
        }
        println!(
            "{}: {runs} runs, {states} of {total} states equal",
            file.display()
        );
    }
    let list: Vec<String> = failures.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    assert!(
        list.is_empty(),
        "{} runs differ\n{}",
        list.len(),
        list.join("\n")
    );
}
