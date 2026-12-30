//! Replays plays that the real game scored. `BALATRO_ORACLE` is the directory of `scores.jsonl` or a file.

mod common;

use balatro_exact::*;
use common::*;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

fn close(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() <= 1e-9 * a.abs().max(b.abs())
}

/// Spoils the values that the game derives from the rest of the state in every frame.
fn spoil_derived(joker: &mut Joker) {
    use JokerKind::*;
    match joker.kind {
        Throwback | JokerStencil => joker.x_mult = -7.0,
        Swashbuckler => joker.mult = -7.0,
        DriversLicense | SteelJoker | StoneJoker | Cloud9 => joker.counter = -7,
        _ => {}
    }
}

fn same_joker(ours: &Joker, theirs: &Joker) -> bool {
    close(ours.mult, theirs.mult)
        && close(ours.x_mult, theirs.x_mult)
        && close(ours.chips, theirs.chips)
        && (ours.counter, ours.hand, ours.extra_value)
            == (theirs.counter, theirs.hand, theirs.extra_value)
}

/// Compares one evaluation with the export and lists the differences.
fn compare(state: &RunState, score: &Score, out: &Outcome, want: &Value) -> Vec<String> {
    let mut diffs = Vec::new();
    let mut check = |what: &str, ours: f64, theirs: f64, equal: bool| {
        if !equal {
            diffs.push(format!("{what}: {ours} instead of {theirs}"));
        }
    };
    for (what, ours) in [("chips", score.chips), ("mult", score.mult)] {
        let theirs = number(&want[what]);
        check(what, ours, theirs, close(ours, theirs));
    }
    for (what, ours) in [("score", score.score), ("dollars", score.dollars as f64)] {
        let theirs = number(&want[what]);
        check(what, ours, theirs, ours == theirs);
    }
    let after = &want["after"];
    let (ours, theirs) = (f64::from(out.level.level), number(&after["level"]));
    check("level", ours, theirs, ours == theirs);
    if want["hand"] != score.hand.info().key {
        diffs.push(format!(
            "hand: {:?} instead of {}",
            score.hand, want["hand"]
        ));
    }

    let theirs = after["cards"].as_array().unwrap();
    assert_eq!(theirs.len(), out.played.len());
    for (ours, theirs) in out.played.iter().zip(theirs) {
        let bonus = number(&theirs["perma_bonus"]);
        if ours.enhancement != enhancement(&theirs["enhancement"])
            || f64::from(ours.perma_bonus) != bonus
        {
            diffs.push(format!("card {ours:?} instead of {theirs}"));
        }
    }

    // Glass Joker grows in an event after scoring, which the exporter does not run.
    let is_broken = |&(i, c): &(usize, &Card)| {
        out.destroyed & 1 << i != 0 && c.enhancement == Enhancement::Glass
    };
    let shattered = out.played.iter().enumerate().filter(is_broken).count() as f64;
    let theirs = after["jokers"].as_array().unwrap();
    assert_eq!(theirs.len(), state.jokers.len());
    for ((ours, before), theirs) in out.jokers.iter().zip(&state.jokers).zip(theirs) {
        let mut expected = *before;
        set_ability(&mut expected, theirs);
        if expected.kind == JokerKind::GlassJoker && !expected.debuff {
            expected.x_mult += 0.75 * shattered;
        }
        if !same_joker(ours, &expected) {
            diffs.push(format!("joker {ours:?} instead of {theirs}"));
        }
    }
    diffs
}

#[test]
fn replays_the_game() {
    let Ok(path) = std::env::var("BALATRO_ORACLE") else {
        println!("skipped: BALATRO_ORACLE is not set");
        return;
    };
    let mut path = PathBuf::from(path);
    if path.is_dir() {
        path.push("scores.jsonl");
    }
    let (mut plays, mut evaluations, mut failed) = (0, 0, 0);
    let mut by_joker: BTreeMap<&str, usize> = BTreeMap::new();
    let mut by_hand: BTreeMap<String, usize> = BTreeMap::new();
    let mut examples = Vec::new();

    for (n, line) in BufReader::new(File::open(&path).unwrap())
        .lines()
        .enumerate()
    {
        let line: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let exported = state(&line["state"], &line["hand"]);
        assert_eq!(
            number(&line["state"]["deck_count"]) as usize,
            exported.deck.len()
        );
        check_state(n, &exported);

        // Scoring must not depend on stored copies of derived values.
        let mut stale = exported.clone();
        stale.jokers.iter_mut().for_each(spoil_derived);
        let mut scorer = Scorer::new(&stale);
        for entry in line["plays"].as_array().unwrap() {
            plays += 1;
            let ids = entry["play"]
                .as_array()
                .unwrap()
                .iter()
                .map(|id| number(id) as u32);
            let play: Vec<usize> = ids
                .map(|id| exported.hand.iter().position(|c| c.id == id).unwrap())
                .collect();
            for luck in ["low", "high"] {
                let low = luck == "low";
                let score = if low {
                    scorer.evaluate(&play, &mut Low)
                } else {
                    scorer.evaluate(&play, &mut High)
                };
                let Some(want) = entry.get(luck) else {
                    assert!(!score.luck, "line {n}: luck is involved only here");
                    continue;
                };
                evaluations += 1;
                let mut diffs = compare(&exported, &score, scorer.outcome(), want);
                if score.luck != entry.get("high").is_some() {
                    diffs.push(format!("luck: {} is wrong", score.luck));
                }
                let mut played = stale.clone();
                let result = if low {
                    played.play_hand(&play, &mut Low)
                } else {
                    played.play_hand(&play, &mut High)
                };
                check_applied(&stale, &played, &result, scorer.outcome(), score);
                if diffs.is_empty() {
                    continue;
                }
                failed += 1;
                for joker in &exported.jokers {
                    *by_joker.entry(joker.kind.info().key).or_default() += 1;
                }
                *by_hand.entry(want["hand"].to_string()).or_default() += 1;
                if examples.len() < 10 {
                    let jokers: Vec<_> = exported.jokers.iter().map(|j| j.kind).collect();
                    examples.push(format!(
                        "line {n} {luck} {play:?} {:?} {jokers:?}\n    {}",
                        exported.blind.kind,
                        diffs.join("\n    ")
                    ));
                }
            }
        }
    }
    println!("{plays} plays, {evaluations} evaluations, {failed} mismatches");
    assert!(plays > 0);
    assert!(
        failed == 0,
        "{failed} of {evaluations} evaluations differ\nby joker: {:?}\nby hand: {:?}\n{}",
        ranked(by_joker),
        ranked(by_hand),
        examples.join("\n")
    );
}

fn ranked(counts: BTreeMap<impl ToString, usize>) -> Vec<(usize, String)> {
    let mut counts: Vec<_> = counts
        .into_iter()
        .map(|(k, n)| (n, k.to_string()))
        .collect();
    counts.sort_by(|a, b| b.cmp(a));
    counts
}

/// Everything that can be derived from the exported state must agree with it.
fn check_state(n: usize, state: &RunState) {
    let mut refreshed = state.clone();
    refreshed.refresh_jokers();
    for (ours, theirs) in refreshed.jokers.iter().zip(&state.jokers) {
        assert!(
            same_joker(ours, theirs),
            "line {n}: {ours:?} instead of {theirs:?}"
        );
        let mut priced = *theirs;
        priced.set_cost(0, 0);
        assert_eq!(priced, *theirs, "line {n}");
    }
    let rules = Rules::new(state);
    for card in state.playing_cards() {
        assert_eq!(
            state.blind.debuffs(card, rules),
            card.debuff,
            "line {n}: {card:?}"
        );
    }
    for (hand, level) in Hand::ALL.into_iter().zip(&state.hands) {
        let mut fresh = HandLevel::new(hand);
        fresh.level_up(hand, level.level - 1);
        assert_eq!(
            (fresh.chips, fresh.mult),
            (level.chips, level.mult),
            "line {n}: {hand:?}"
        );
    }
}

/// Applying a play must agree with evaluating it, and no card may get lost.
fn check_applied(
    before: &RunState,
    after: &RunState,
    result: &Played,
    out: &Outcome,
    score: Score,
) {
    assert_eq!(result.score, score);
    assert_eq!(after.hands[score.hand as usize], out.level);
    assert_eq!(after.jokers.len(), before.jokers.len() - out.eaten.len());
    assert_eq!(
        after.hand.len(),
        before.hand.len() - out.played.len() + out.copies
    );
    assert_eq!(
        after.playing_card_count() + result.destroyed.len(),
        before.playing_card_count() + out.copies
    );
    let mut ids: Vec<_> = after.playing_cards().map(|c| c.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), after.playing_card_count());
    let tooth = if before.blind.is_active(BlindKind::TheTooth) {
        out.played.len()
    } else {
        0
    };
    assert_eq!(after.dollars, before.dollars - tooth as i64 + score.dollars);
}
