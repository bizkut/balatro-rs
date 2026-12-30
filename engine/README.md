# balatro-engine

The engine of the Balatro agent (`Balatro/agent/engine/*.lua`), which plays without AI, for `balatro-exact`. It makes
the same decisions with the same formulas and sample counts, but plays a run in about 30 ms instead of 20 to 50 seconds,
so that its weights can be measured over thousands of runs.

## Contents

- `Engine::decide(&View) -> Option<Decision>`: the next move. An engine remembers a few things about its run, so every run
  needs a new one.
- `View::new(&Run)`: what a player sees. The engine gets nothing else.
- `Weights`: all tunable numbers, with the names of the table `W` in `shop.lua`.
- `Samples`: how often draws and hands are sampled, speed against quality.
- `play(&mut Run, &mut Engine) -> End`: a complete run.

## Measuring weights

```bash
cargo run --release -p balatro-engine -- --runs 2000 --set weak=45 --set flat.j_egg=3
cargo run --release -p balatro-engine -- --runs 2000 --vs weak=45
```

`--vs` plays every seed twice, without and with the change, and prints the difference with its 95 % interval. Results
depend only on the seeds and options, not on the number of threads. `--help` lists everything, `--weights` all numbers.

A run ends with the win at ante 8 or when it is lost. The average ante counts a win as 9, like `agent/tests/bench.sh`.

## Fair play

`View` has no seed, random number streams or order of the deck. Cards that lie face down, in the hand or since they were
discarded, are mixed with the deck and sorted by age, and Amber Acorn's jokers are sorted by age too. A test exchanges
everything hidden and checks that the view stays the same. The engine has its own random numbers.

## Tests

`tests/agreement.rs` replays runs recorded by `agent/tests/soak.lua` (with `TRACE=1`) and asks the engine at every state:

```bash
BALATRO_ORACLE=/path/to/trace.jsonl SEEDS=30 SHOW=1 cargo test --release -p balatro-engine --test agreement -- --nocapture
```

Sampling makes close decisions random, in both engines. The last column of the table says how often two engines with
different random numbers agree; when the Lua engine agrees as often, only its random numbers are different.

## Differences from the Lua engine

- It draws from the deck and the face-down cards together. The Lua engine leaves the face-down cards out, which tells
  something about them, and it scores face-down jokers in their real order.
- It skips offers of a pack that cannot be used now, such as Ectoplasm when every joker has an edition. In Lua the game
  refuses them and the agent skips the pack after three attempts.
