//! Which cards to play or discard: `hands.lua`.

use crate::random::Random;
use crate::shapes::{Table, by_worth, worth};
use crate::sort::lua_sort;
use crate::{Engine, View, Weights};
use balatro_exact::{
    Action, BlindKind, Card, Cards, ConsumableKind, Dice, Edition, Enhancement, Hand, High, JokerKind,
    Low, Rules, RunState, Score, Seal, Suit,
};

/// Cards that `quick_best` can look at.
pub(crate) const MOST_CARDS: usize = 64;

/// A possible play with its worst and best score.
#[derive(Clone, Copy)]
struct Candidate {
    cards: Cards,
    score: f64,
    high: f64,
    dollars: i64,
    /// Value of what grows, in dollars.
    growth: f64,
    hand: Hand,
}

impl Candidate {
    fn size(&self) -> u32 {
        self.cards.count_ones()
    }

    fn both(&self) -> f64 {
        self.score + self.high
    }
}

/// A play or discard that is worth considering.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Choice {
    pub action: Action,
    /// Estimated chance to win the blind.
    pub value: f64,
    /// Average points of a play, 0 for a discard.
    pub expected: f64,
    /// The poker hand of a play.
    pub hand: Option<Hand>,
    /// Dollars from playing it and from the cards that stay in hand, 0 unless it wins for certain.
    pub dollars: f64,
}

impl Choice {
    pub fn is_play(&self) -> bool {
        matches!(self.action, Action::Play(_))
    }
}

/// The positions in `cards`, ascending.
fn bits(cards: Cards) -> impl DoubleEndedIterator<Item = usize> + Clone {
    (0..64 - cards.leading_zeros() as usize).filter(move |i| cards >> i & 1 != 0)
}

/// The visible cards at these positions.
fn at(hand: &[Option<Card>], cards: Cards) -> impl DoubleEndedIterator<Item = &Card> + Clone {
    let of = (0..64).zip(hand).filter(move |(i, _)| cards >> i & 1 != 0);
    of.filter_map(|(_, card)| card.as_ref())
}

/// The first `n` positions as bits.
fn first(positions: &[usize], n: usize) -> Cards {
    positions.iter().take(n).fold(0, |m, i| m | 1 << i)
}

/// All plays of up to five of these positions that contain `forced`, in the order of the Lua engine.
fn all_plays(from: &[usize], pick: Cards, forced: Cards, plays: &mut Vec<Cards>) {
    if pick != 0 && pick & forced == forced {
        plays.push(pick);
    }
    if pick.count_ones() < 5 {
        for (n, i) in from.iter().enumerate() {
            all_plays(&from[n + 1..], pick | 1 << i, forced, plays);
        }
    }
}

/// Chance to still collect `need` points when `now` is certain and more hands follow.
fn chance_to_win(w: &Weights, need: f64, now: f64, future: f64) -> f64 {
    if now >= need {
        return 1.0;
    }
    if future <= 0.0 {
        return 0.0;
    }
    // 1 means that exactly the average result is needed.
    let part = (need - now) / future;
    1.0 / (1.0 + (w.chance_slope * (part - w.chance_center)).exp())
}

/// Points that this many hands and discards are worth.
fn future_points(w: &Weights, hands: i32, discards: i32, (fresh, improved): (f64, f64)) -> f64 {
    if hands <= 0 {
        return 0.0;
    }
    let of = f64::from;
    let gain = improved - fresh;
    of(hands) * fresh
        + of(discards.min(hands)) * gain
        + of((discards - hands).min(hands).max(0)) * gain * w.more_discards
}

/// What the hands that follow may add up to.
struct Future {
    average: f64,
    /// Possible sums, ascending.
    sums: Vec<f64>,
}

impl Future {
    /// Chance to still collect `need` points when `now` is certain.
    fn chance(&self, w: &Weights, need: f64, now: f64) -> f64 {
        let rough = chance_to_win(w, need, now, self.average);
        if self.sums.is_empty() || now >= need || w.sampled_future <= 0.0 {
            return rough;
        }
        let missed = self.sums.partition_point(|&sum| now + sum < need);
        let sampled = 1.0 - missed as f64 / self.sums.len() as f64;
        rough + w.sampled_future * (sampled - rough)
    }
}

/// The state after playing the cards, without new cards.
fn state_after_play(view: &View, cards: Cards) -> RunState {
    let mut state = view.state().clone();
    let mut positions = [0; 5];
    let mut count = 0;
    for (i, at) in bits(view.known()).enumerate() {
        if cards >> at & 1 != 0 {
            positions[count] = i;
            count += 1;
        }
    }
    state.play_hand(&positions[..count], &mut Low);
    state
}

/// The state after discarding the cards, without new cards.
fn state_after_discard(view: &View, cards: Cards) -> RunState {
    let mut state = view.state().clone();
    let gone: Vec<Card> = at(view.hand(), cards).copied().collect();
    state.hand.retain(|c| gone.iter().all(|g| g.id != c.id));
    state.discards_left -= 1;
    state.round_discards_used += 1;
    let rules = Rules::new(&state);
    let castle = state.castle;
    for joker in &mut state.jokers {
        match joker.kind {
            JokerKind::GreenJoker => joker.mult = (joker.mult - 1.0).max(0.0),
            JokerKind::Ramen => joker.x_mult -= 0.01 * gone.len() as f64,
            JokerKind::HitTheRoad => {
                let jacks = gone.iter().filter(|c| !c.debuff && c.rank_id() == 11);
                joker.x_mult += 0.5 * jacks.count() as f64;
            }
            JokerKind::Castle => {
                let fits = gone.iter().filter(|c| c.is_suit(castle, rules));
                joker.chips += 3.0 * fits.count() as f64;
            }
            _ => {}
        }
    }
    state.discard.extend(gone);
    state
}

/// Sets of cards worth keeping when discarding.
fn keep_sets(view: &View) -> Vec<Cards> {
    let hand = view.hand();
    let known: Vec<usize> = bits(view.known()).collect();
    let card = |i: usize| hand[i].as_ref().expect("a visible card");
    let mut sets: Vec<Cards> = Vec::with_capacity(24);
    let add = |sets: &mut Vec<Cards>, set: Cards| {
        if (set.count_ones() as usize) < known.len() && !sets.contains(&set) {
            sets.push(set);
        }
    };
    let mut sorted = known.clone();
    sorted.sort_unstable_by_key(|&i| by_worth(card(i)));
    let mut groups = [0u64; 15];
    for &i in &known {
        if card(i).enhancement != Enhancement::Stone {
            groups[usize::from(card(i).rank)] |= 1 << i;
        }
    }

    let rules = Rules::new(view.state());
    for suit in Suit::ALL {
        let of_suit = |i: &usize| card(*i).flush_suits(rules) & suit.bit() != 0;
        let flush: Vec<usize> = sorted.iter().copied().filter(of_suit).collect();
        if flush.len() >= 3 {
            add(&mut sets, first(&flush, 5));
        }
        if flush.len() > 5 {
            add(&mut sets, first(&flush, flush.len()));
        }
    }
    let mut windows: Vec<Cards> = (1..=10)
        .map(|low| {
            (low..low + 5).fold(0, |m, rank| {
                m | groups[if rank == 1 { 14 } else { rank }].isolate_lowest_one()
            })
        })
        .filter(|window| window.count_ones() >= 3)
        .collect();
    lua_sort(&mut windows, |a, b| a.count_ones() > b.count_ones());
    for &window in windows.iter().take(3) {
        add(&mut sets, window);
    }
    let (mut multi, mut best) = (0, 0u64);
    for &group in &groups {
        if group.count_ones() >= 2 {
            multi |= group;
            add(&mut sets, group);
            if group.count_ones() >= best.count_ones() {
                best = group;
            }
        }
    }
    if multi != 0 {
        add(&mut sets, multi);
        let other = sorted.iter().find(|&&i| best >> i & 1 == 0);
        add(&mut sets, best | other.map_or(0, |i| 1 << i));
    }
    for n in [1, 3, 4] {
        add(&mut sets, first(&sorted, n));
    }
    // Cards that work from the hand stay as well.
    let has = |kind| {
        view.state()
            .jokers
            .iter()
            .any(|j| j.kind == kind && !j.debuff)
    };
    let (baron, moon) = (has(JokerKind::Baron), has(JokerKind::ShootTheMoon));
    let passive = known.iter().filter(|&&i| {
        let c = card(i);
        let works = c.enhancement == Enhancement::Steel || c.rank == 13 && baron;
        !c.debuff && (works || c.rank == 12 && moon)
    });
    let passive = passive.fold(0, |m, i| m | 1 << i);
    if passive != 0 {
        for i in 0..sets.len() {
            let set = sets[i] | passive;
            add(&mut sets, set);
        }
        add(&mut sets, passive);
    }
    sets
}

/// What a play costs or earns beyond its points: dollars, things that pay when kept in hand, and glass that may
/// break.
fn side_value(w: &Weights, view: &View, play: &Candidate) -> f64 {
    let mut value = play.dollars as f64 + play.growth;
    let blue_pays = view.free_consumable_slots() > 0;
    for card in at(view.hand(), view.known() & !play.cards).filter(|c| !c.debuff) {
        if card.enhancement == Enhancement::Gold {
            value += w.held_gold;
        }
        if card.seal == Seal::Blue && blue_pays {
            value += w.held_blue_seal;
        }
    }
    let glass =
        at(view.hand(), play.cards).filter(|c| c.enhancement == Enhancement::Glass && !c.debuff);
    value + w.played_glass * glass.count() as f64
}

/// Value in dollars of everything that the last play evaluated with `table` lets grow.
fn growth(w: &Weights, view: &View, table: &Table) -> f64 {
    let after = table.outcome();
    let mut value = w.gained_card * after.created.len() as f64;
    for (old, new) in view.state().jokers.iter().zip(&after.jokers) {
        value += w.gained_mult * (new.mult - old.mult)
            + w.gained_x_mult * (new.x_mult - old.x_mult)
            + w.gained_chips * (new.chips - old.chips) / 10.0;
    }
    value
}

/// Draws from the unseen cards.
struct Draws<'a> {
    random: &'a mut Random,
    samples: usize,
    view: &'a View,
    unseen: Vec<Card>,
    pool: Vec<Card>,
}

impl Draws<'_> {
    /// Average of `value` of the best score after keeping the cards at `held` and drawing back up.
    fn after(&mut self, table: &mut Table, held: Cards, value: impl Fn(f64) -> f64) -> f64 {
        let (view, state) = (self.view, self.view.state());
        let limit = state.hand_size.max(0) as usize;
        let hidden = view.hand().len() - view.known().count_ones() as usize;
        let kept = held.count_ones() as usize;
        let mut draw = limit.saturating_sub(kept + hidden);
        if state.blind.is_active(BlindKind::TheSerpent) {
            draw = 3;
        }
        let draw = draw.min(view.deck_size()).min(MOST_CARDS - kept);
        self.pool.clear();
        self.pool.extend(at(view.hand(), held));
        let mut total = 0.0;
        for _ in 0..self.samples {
            let random = &mut *self.random;
            self.pool.truncate(kept);
            self.pool
                .extend_from_slice(random.pick(&mut self.unseen, draw));
            total += value(table.best_score(&self.pool, limit.saturating_sub(5), random));
        }
        total / self.samples as f64
    }
}

impl Engine {
    /// Samples of the best score of a fresh hand, for `Memory::futures`.
    fn futures(&mut self, view: &View, table: &mut Table) -> [Vec<f64>; 3] {
        const SAMPLES: usize = 48;
        let size = view.state().hand_size.max(1) as usize;
        let mut cards = view.all_cards().to_vec();
        let mut futures = [const { Vec::new() }; 3];
        let held = size.saturating_sub(5);
        for _ in 0..SAMPLES {
            let pool = self.random.pick(&mut cards, (size + 6).min(MOST_CARDS));
            for (n, scores) in futures.iter_mut().enumerate() {
                let seen = &pool[..(size + 3 * n).min(pool.len())];
                scores.push(table.best_score(seen, held, &mut self.random));
            }
        }
        futures
    }

    /// What this many more hands and discards may bring.
    fn future(&mut self, hands: i32, discards: i32) -> Future {
        const SUMS: usize = 160;
        let average = future_points(&self.weights, hands, discards, self.memory.outlook);
        let mut sums = Vec::new();
        if self.weights.sampled_future > 0.0 && hands > 0 {
            let once = discards.clamp(0, hands);
            let twice = (discards - hands).clamp(0, hands);
            sums = vec![0.0; SUMS];
            for sum in &mut sums {
                for hand in 0..hands {
                    let used = usize::from(hand < once) + usize::from(hand < twice);
                    let scores = &self.memory.futures[used];
                    let roll = self.random.roll("") * scores.len() as f64;
                    *sum += scores[roll as usize];
                }
            }
            sums.sort_unstable_by(f64::total_cmp);
        }
        Future { average, sums }
    }

    /// Average best score of a fresh hand, without and with one discard.
    fn outlook(&mut self, view: &View, table: &mut Table) -> (f64, f64) {
        let size = view.state().hand_size.max(1) as usize;
        let mut cards = view.all_cards().to_vec();
        let (mut fresh, mut improved) = (0.0, 0.0);
        let samples = self.samples.outlook;
        for _ in 0..samples {
            let pool = self.random.pick(&mut cards, (size + 3).min(MOST_CARDS));
            let held = size.saturating_sub(5);
            improved += table.best_score(pool, held, &mut self.random);
            fresh += table.best_score(&pool[..size.min(pool.len())], held, &mut self.random);
        }
        (fresh / samples as f64, improved / samples as f64)
    }

    /// Decides between playing and discarding. `None` without any cards.
    pub(crate) fn decide_hand(&mut self, view: &View) -> Option<Action> {
        let choices = self.consider_hand(view, false);
        choices.first().map(|choice| choice.action)
    }

    /// Plays and discards that are worth considering, first the one that the engine chooses. Nothing without any cards.
    /// `all`: more than one when a play wins for certain, the best of every poker hand.
    pub fn consider_hand(&mut self, view: &View, all: bool) -> Vec<Choice> {
        let state = view.state();
        let hand = view.hand();
        if hand.is_empty() {
            return Vec::new();
        }
        let (known, forced) = (view.known(), view.forced());
        let hidden: Vec<usize> = (0..hand.len()).filter(|i| known >> i & 1 == 0).collect();
        let need = state.blind.chips - state.chips;
        let (hands, discards) = (state.hands_left, state.discards_left);

        let mut plays = Vec::new();
        let positions: Vec<usize> = bits(known).collect();
        all_plays(&positions, 0, forced, &mut plays);
        if plays.is_empty() {
            // Everything or a forced card is face down: play unknown cards, or swap them while discards are left.
            let free = (0..hand.len()).filter(|i| forced >> i & 1 == 0);
            let more = free.take(5 - forced.count_ones().min(5) as usize);
            let cards = more.fold(forced, |m, i| m | 1 << i);
            let action = if known == 0 && discards > 0 {
                Action::Discard(cards)
            } else {
                Action::Play(cards)
            };
            return vec![Choice {
                action,
                value: 0.0,
                expected: 0.0,
                hand: None,
                dollars: 0.0,
            }];
        }

        // Exact scores of every possible play, best first.
        let mut table = Table::new(state);
        let mut plays: Vec<Candidate> = plays
            .into_iter()
            .map(|cards| {
                let held = at(hand, known & !cards);
                let low: Score = table.evaluate(at(hand, cards), held.clone(), &mut Low);
                let growth = growth(&self.weights, view, &table);
                let high = if low.luck {
                    table.evaluate(at(hand, cards), held, &mut High).score
                } else {
                    low.score
                };
                Candidate {
                    cards,
                    score: low.score,
                    high,
                    dollars: low.dollars,
                    growth,
                    hand: low.hand,
                }
            })
            .collect();
        lua_sort(&mut plays, |a, b| {
            if a.score != b.score {
                a.score > b.score
            } else {
                a.size() < b.size()
            }
        });

        let mut unseen = view.unseen().to_vec();
        // Face-down cards still count while held. They could be any card not seen yet, so the scores of the best
        // plays become a range over random guesses.
        if !hidden.is_empty() {
            for play in plays.iter_mut().take(self.samples.hidden_plays) {
                for k in 1..=self.samples.hidden {
                    let guess = self.random.pick(&mut unseen, hidden.len());
                    let held = at(hand, known & !play.cards).chain(guess);
                    let cards = at(hand, play.cards);
                    let score = if k % 2 == 0 {
                        table.evaluate(cards, held, &mut High)
                    } else {
                        table.evaluate(cards, held, &mut Low)
                    };
                    play.score = play.score.min(score.score);
                    play.high = play.high.max(score.score);
                }
            }
            lua_sort(&mut plays, |a, b| a.score > b.score);
        }

        // 1. A hand that wins for certain.
        let mut win: Option<(f64, Candidate)> = None;
        for play in plays.iter().take_while(|p| p.score >= need) {
            let value = side_value(&self.weights, view, play);
            let better = win.is_none_or(|(best, cards)| {
                value > best + 0.01 || value > best - 0.01 && play.size() < cards.size()
            });
            if better {
                win = Some((value, *play));
            }
        }
        if let Some((dollars, play)) = win {
            let choice = |dollars, play: &Candidate| Choice {
                action: Action::Play(play.cards),
                value: 1.0,
                expected: play.both() / 2.0,
                hand: Some(play.hand),
                dollars,
            };
            let mut choices = vec![choice(dollars, &play)];
            if all {
                let mut known = 1u16 << play.hand as u8;
                for play in plays.iter().take_while(|p| p.score >= need) {
                    if known >> play.hand as u8 & 1 == 0 {
                        known |= 1 << play.hand as u8;
                        choices.push(choice(side_value(&self.weights, view, play), play));
                    }
                }
            }
            return choices;
        }

        // 2. Compare the best plays and discards by the chance they leave to win the blind.
        let outlook_for = Some((state.round, state.jokers.len()));
        if self.memory.outlook_for != outlook_for {
            self.memory.outlook = self.outlook(view, &mut table);
            if self.weights.sampled_future > 0.0 {
                self.memory.futures = self.futures(view, &mut table);
            }
            self.memory.outlook_for = outlook_for;
        }
        let after_play = self.future(hands - 2, discards);
        let after_discard = self.future(hands - 1, discards - 1);

        // The best few plays, each also filled up with cards that are in the way.
        lua_sort(&mut plays, |a, b| {
            if a.both() != b.both() {
                a.both() > b.both()
            } else {
                a.size() < b.size()
            }
        });
        let mut picked: Vec<Candidate> = Vec::with_capacity(self.samples.plays_filled);
        let mut types = [0; 12];
        for play in &plays {
            if picked.len() >= self.samples.plays {
                break;
            }
            types[play.hand as usize] += 1;
            if types[play.hand as usize] <= 2 {
                picked.push(*play);
            }
        }
        let sets = if hands > 1 || discards > 0 {
            keep_sets(view)
        } else {
            Vec::new()
        };
        if hands > 1 {
            let least = plays[0].both() * 0.98;
            for &set in &sets {
                let good = plays.iter().take_while(|p| p.both() >= least);
                let filled = |p: &&Candidate| p.size() == 5 && p.cards & set == 0;
                picked.extend(good.copied().find(|p| filled(&p)));
                if picked.len() >= self.samples.plays_filled {
                    break;
                }
            }
        }

        let w = &self.weights;
        let luck = self.samples.luck;
        let mut draws = Draws {
            random: &mut self.random,
            samples: self.samples.draw,
            view,
            unseen,
            pool: Vec::with_capacity(MOST_CARDS),
        };
        let mut choices: Vec<Choice> = Vec::with_capacity(picked.len() + sets.len());
        for play in &picked {
            let expected = play.both() / 2.0;
            let held = known & !play.cards;
            let value = if hands > 1 {
                let value = |best: f64| after_play.chance(w, need, expected + best);
                if w.foresight > 0.0 {
                    let next = state_after_play(view, play.cards);
                    draws.after(&mut Table::new(&next), held, value)
                } else {
                    draws.after(&mut table, held, value)
                }
            } else if play.high >= need {
                let random = &mut *draws.random;
                let mut roll = |_: &usize| {
                    let score = table.evaluate(at(hand, play.cards), at(hand, held), random);
                    score.score >= need
                };
                (0..luck).filter(&mut roll).count() as f64 / luck as f64
            } else {
                0.0
            };
            let value = value + w.chance_dollar * (play.dollars as f64 + play.growth);
            choices.push(Choice {
                action: Action::Play(play.cards),
                value,
                expected,
                hand: Some(play.hand),
                dollars: 0.0,
            });
        }

        if discards > 0 {
            let mut tried = Vec::with_capacity(sets.len());
            for &set in &sets {
                let mut useless: Vec<usize> = bits(known & !set).collect();
                useless.sort_unstable_by_key(|&i| {
                    std::cmp::Reverse(by_worth(hand[i].as_ref().expect("a visible card")))
                });
                useless.truncate(5);
                let free = 5 - useless.len();
                useless.extend(hidden.iter().take(free));
                let mut drop = first(&useless, 5);
                if drop & forced != forced {
                    let others = useless.iter().filter(|&&i| forced >> i & 1 == 0);
                    let more = others.take(5 - forced.count_ones() as usize);
                    drop = more.fold(forced, |m, i| m | 1 << i);
                }
                if drop == 0 || tried.contains(&drop) {
                    continue;
                }
                tried.push(drop);
                let value = |best: f64| after_discard.chance(w, need, best);
                let value = if w.foresight > 0.0 {
                    let next = state_after_discard(view, drop);
                    draws.after(&mut Table::new(&next), known & !drop, value)
                } else {
                    draws.after(&mut table, known & !drop, value)
                };
                choices.push(Choice {
                    action: Action::Discard(drop),
                    value,
                    expected: 0.0,
                    hand: None,
                    dollars: 0.0,
                });
            }
        }

        lua_sort(&mut choices, |a, b| {
            if (a.value - b.value).abs() > 1e-9 {
                a.value > b.value
            } else if a.is_play() != b.is_play() {
                !a.is_play()
            } else {
                a.expected > b.expected
            }
        });
        // With no realistic chance left, take the points.
        if choices[0].value < 0.001 && choices[0].is_play() {
            let mut best = 0;
            for (i, choice) in choices.iter().enumerate().filter(|(_, c)| c.is_play()) {
                if choice.expected > choices[best].expected {
                    best = i;
                }
            }
            choices[..=best].rotate_right(1);
        }
        choices
    }

    /// Cards a hand-changing consumable should be used on, and the card that Death copies. `None` if there is no
    /// good target.
    pub(crate) fn targets(&self, view: &View, kind: ConsumableKind) -> Option<(Cards, Option<u8>)> {
        use ConsumableKind::*;
        let (hand, state) = (view.hand(), view.state());
        let known: Vec<usize> = bits(view.known()).collect();
        let card = |i: usize| hand[i].as_ref().expect("a visible card");
        let best = Table::new(state).quick_best(&state.hand, usize::MAX, &mut Low)?;
        let in_play = best.play.bits();
        let in_play = known
            .iter()
            .enumerate()
            .filter(|(n, _)| in_play >> n & 1 != 0)
            .fold(0u64, |m, (_, i)| m | 1 << i);
        let bonus = |i: usize| if in_play >> i & 1 != 0 { 100 } else { 0 };
        let worth = |i: usize| worth(card(i));
        let useful = |i: usize| worth(i) + bonus(i);
        let ranked = |filter: &dyn Fn(&Card) -> bool, value: &dyn Fn(usize) -> i32| {
            let fits = known.iter().copied().filter(|&i| filter(card(i)));
            let mut list: Vec<usize> = fits.collect();
            list.sort_unstable_by_key(|&i| (-value(i), card(i).id));
            list
        };
        let plain = |c: &Card| c.enhancement == Enhancement::None;
        let most = kind.targets().1 as usize;

        let list = if let Some(suit) = kind.suit() {
            let mut counts = [0; 4];
            for c in view.all_cards() {
                counts[c.suit as usize] += 1;
            }
            let lead = counts.into_iter().max().unwrap_or(0) - counts[suit as usize];
            if f64::from(lead) > self.weights.suit_lead {
                return None; // the deck leans towards another suit
            }
            ranked(
                &|c| c.suit != suit && c.enhancement != Enhancement::Stone,
                &worth,
            )
        } else if let Some(enhancement) = kind.enhancement() {
            match enhancement {
                Enhancement::Steel | Enhancement::Gold => ranked(&plain, &|i| worth(i) - bonus(i)),
                Enhancement::Stone => ranked(&plain, &|i| -useful(i)),
                _ => ranked(&plain, &useful),
            }
        } else {
            match kind {
                Death => {
                    let list = ranked(&|_| true, &worth);
                    let (good, bad) = (list[0], list[list.len() - 1]);
                    if list.len() < 2 || f64::from(worth(good) - worth(bad)) < self.weights.death {
                        return None;
                    }
                    return Some((1 << good | 1 << bad, Some(good as u8)));
                }
                TheHangedMan => ranked(
                    &|c| plain(c) && c.edition == Edition::None && c.seal == Seal::None,
                    &|i| -useful(i),
                ),
                Strength => ranked(
                    &|c| c.rank < 14 && c.enhancement != Enhancement::Stone,
                    &useful,
                ),
                Aura => ranked(&|c| c.edition == Edition::None, &useful),
                Cryptid => ranked(&|_| true, &useful),
                _ => ranked(&|c| c.seal == Seal::None, &useful),
            }
        };
        (!list.is_empty()).then(|| (first(&list, most), None))
    }
}
