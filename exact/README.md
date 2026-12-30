# balatro-exact

The rules of Balatro 1.0.1o, reproduced exactly and fast enough for search and reinforcement learning. The original
Lua source is the only authority; results are checked against scores computed by the running game.

## Contents

- `Run`: a complete run from a seed, with every deck, stake, blind, tag, voucher, pack and card. `Run::new`,
  `phase`, `legal_actions`, `is_legal`, `step` and `Clone`.
- `RunState` (`run.state`): cards, jokers, consumables, hand levels, blind, limits and counters.
- `Rng`: the random number streams of the game.
- `JOKERS`, `CONSUMABLES`, `VOUCHERS`, `BACKS`, `BLINDS`, `TAGS`, `PACKS`, `HANDS`: the tables of `game.lua`, indexed by
  `JokerKind` and so on. `kind.info()` gives the entry, `from_key("j_joker")` finds one by the key of the game.
- `Scorer`: scores plays without changing the state, `poker_hand`: which hand 1 to 5 cards make and contain.

```rust,ignore
let mut run = Run::new("ABCD1234", &Options { deck: BackKind::Blue, stake: 3, ..Options::default() });
let mut actions = Vec::new();
while run.phase != Phase::Over && !run.won {
    run.legal_actions(&mut actions);
    run.step(choose(&run, &actions))?;
}
```

Actions name positions in the lists of the run, counted from 0. Selected cards are bits: `Action::Play(0b101)` plays
the first and the third card in hand. `legal_actions` leaves out moving jokers and cards, which is always possible.
After the win at ante 8 a run goes on as an endless one.

A run knows hidden things: the order of the deck, cards that lie face down (`Card::face_down`, `Joker::face_down`) and
the random numbers. A player must not look at them.

```rust,ignore
let mut scorer = Scorer::new(&run.state); // scans the state once
let worst = scorer.evaluate(&[0, 2, 3], &mut Low); // positions in state.hand, in the order they are played
let best = scorer.evaluate(&[0, 2, 3], &mut High);
let after = scorer.outcome(); // jokers, cards and hand level after the last evaluation
```

`Scorer` does not know that The Hook discards two cards first. Luck comes from the `Dice` trait: `Low`, `High`, or
`Rng` for the numbers of the seed.

## Options

- `Locks`: jokers, vouchers and tags that are not unlocked or discovered. By default everything is available.
- `hand_order`: LuaJIT mixes a random number into its string hashes, so the order of the game's table of poker hands
  changes with every start of the game. The first hand of To Do List and its later ones, the hand of Orbital Tags and
  ties for the most played hand depend on it, even with the same seed. To replay a real run, pass the order that
  `pairs(G.GAME.hands)` has there.

## Tests

```bash
BALATRO_ORACLE=/path/to/oracle cargo test -p balatro-exact --release
cargo bench -p balatro-exact
```

- `tests/trace.rs` replays recorded runs of the real game and compares the complete state before every action: hand,
  order of the deck, shop, packs, jokers, money, tags and everything else that the game would save. It reads all
  `trace*.jsonl` files in the directory `BALATRO_ORACLE`, or a single one. `agent/tests/soak.lua` (with `TRACE=1`)
  records sensible play, `agent/tests/trace_random.lua` random actions with all decks and stakes.
- `tests/oracle.rs` replays `scores.jsonl`, exported by `agent/tests/export_scores.lua`, and compares single plays with
  the worst and the best luck.
- `tests/game_lua.rs` compares all tables with `game.lua` in `../Balatro/unpacked` or the directory `BALATRO_SOURCE`.
- Tests without their files are skipped.

## Not modelled

- Challenges, except for the two rules that change scoring (`Modifiers`).
- Sorting the hand by suit; `Action::MoveCard` can do the same.
- Statistics, unlocks, high scores and the tutorial.
- Pictures: the first Buffoon Pack and the packs of Charm and Meteor Tags have two pictures with the same contents.
  The game chooses with random numbers that depend on animations, here it is always the first.
- A hand without cards while the deck still has some, after destroying all of them: the game waits forever, here
  `legal_actions` then only offers to sell or use what is left.
- `Card::id` is stable and increases with age, like the game's `sort_id`. `playing_card` is renumbered by the game
  whenever a card is removed.
