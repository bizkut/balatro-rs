# balatro-exact

The rules of Balatro 1.0.1o, reproduced exactly and fast enough for search and reinforcement learning. The original
Lua source is the only authority; results are checked against scores computed by the running game.

## Contents

- `RunState`: a whole run without its random number streams. Cards, jokers, consumables, hand levels, blind, vouchers,
  deck, limits and counters.
- `JOKERS`, `CONSUMABLES`, `VOUCHERS`, `BACKS`, `BLINDS`, `HANDS`: the tables of `game.lua`, indexed by `JokerKind`
  and so on. `kind.info()` gives the entry, `from_key("j_joker")` finds one by the key of the game.
- `poker_hand`: which hand 1 to 5 cards make and which hands they contain.
- `Scorer`: scores plays without changing the state.
- `RunState::play_hand`: plays a hand and applies every change.

```rust,ignore
let mut scorer = Scorer::new(&state); // scans the state once
let worst = scorer.evaluate(&[0, 2, 3], &mut Low); // positions in state.hand, in the order they are played
let best = scorer.evaluate(&[0, 2, 3], &mut High);
let after = scorer.outcome(); // jokers, cards and hand level after the last evaluation

let played = state.play_hand(&[0, 2, 3], &mut dice);
```

Luck comes from the `Dice` trait. It is asked in the order of the game with the names of the game's random streams
(`lucky_mult`, `lucky_money`, `8ball`, `business`, `bloodstone`, `parking`, `space`, `misprint`, `glass`), so an
implementation backed by the seeded streams reproduces a real run.

## Tests

```bash
BALATRO_ORACLE=/path/to/oracle cargo test -p balatro-exact --release
cargo bench -p balatro-exact
```

- `tests/oracle.rs` replays `scores.jsonl`, exported from the game by `agent/tests/export_scores.lua`, and compares
  hand, chips, mult, score, dollars, joker values, cards and hand level. `BALATRO_ORACLE` is its directory or the file
  itself. Without it the test is skipped. Differences are grouped by joker and by hand.
- `tests/game_lua.rs` compares all tables with `game.lua` in `../Balatro/unpacked` or the directory
  `BALATRO_SOURCE`. Without the file it is skipped.

## Not modelled

There are no known gaps in scoring. These parts belong to the caller of `play_hand`:

- The Hook discards two cards before the hand is scored.
- The consumables that jokers create are returned as `Played::created`, because drawing them needs the random pools.
- Drawing cards, the end of the round and everything outside of playing a hand.

These parts have no effect on the rules of a run and are left out: statistics, unlocks and high scores, including
`cards_played` and `hand_usage`, and `first_used_hand_level`, which `evaluate_play` reads but nothing in the game sets.

`Card::id` is stable. The game instead renumbers `playing_card` whenever a card is removed.
