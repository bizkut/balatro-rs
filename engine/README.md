# balatro-engine

Plays Balatro without a language model, on top of `balatro-exact`. It began as a copy of the engine of the Balatro agent
(`Balatro/agent/engine/*.lua`) and has become much stronger than it: a small fitted model decides everything between two
rounds, and rules with the exact scorer play the hands.

## Contents

- `Engine::decide(&View) -> Option<Decision>`: the next move. An engine remembers a few things about its run, so every run
  needs a new one.
- `Engine::with_model(Model::standard())`: lets the model decide about blinds, shops and packs. Without a model the rules
  of the first engine do.
- `Engine::judge_actions(&View) -> Vec<Judged>`: every action between two rounds with its judged chance to win.
- `Engine::consider_hand(&View, all) -> Vec<Choice>`: the plays and discards worth considering, best first.
- `View::new(&Run)`: what a player sees. The engine gets nothing else.
- `Weights`: all tunable numbers of the rules, most with the names of the table `W` in `shop.lua`.
- `Samples`: how often draws and hands are sampled, speed against quality. `discards` adds more discards to those
  considered, `search` tries every choice on that many orders of the deck, which takes some 10 times as long.
- `play(&mut Run, &mut Engine) -> End`: a complete run.

## The model

`src/value.rs` describes the run as it would be after an action in about 700 numbers: how the scores of 24 sampled hands,
measured with the exact scorer, compare with what the next blind, the boss and the last ante need; money; jokers and how
far they have grown; vouchers, tags, consumables, hand levels and the deck; and a pack or new cards that are about to be
opened. A linear model and 16 hidden units
turn them, with weights that change over the run, into the logarithm of the odds to win.
The engine takes the action with the best odds.

The weights are in `src/model.bin` and were fitted to nothing but the results of runs that the engine played itself:

```bash
learn=target/release/learn
$learn play d0.bin --runs 30000 --first 10001 --shake 6 --curious 0.05                      # the rules: 20% won
$learn fit m0.bin d0.bin --hidden 0
$learn play d1.bin --runs 30000 --first 50001 --model m0.bin --shake 0.25 --curious 0.02
$learn fit m1.bin d0.bin d1.bin --hidden 0 --decay 1e-2 --epochs 3 --trust 0.85
$learn play d2.bin --runs 20000 --first 100001 --model m1.bin --shake 0.07 --curious 0.01
$learn play d3.bin --runs 40000 --first 200001 --model m1.bin --shake 0.2 --curious 0.02
$learn fit m2.bin d2.bin d3.bin --hidden 0 --decay 1e-2 --epochs 3 --trust 0.85
$learn play d4.bin --runs 50000 --first 300001 --model m2.bin --shake 0.15 --curious 0.015
$learn fit m3.bin d2.bin d3.bin d4.bin --hidden 16 --rate 0.0007 --decay 3e-2 --epochs 4 --trust 0.75
```

The whole takes less than two hours with 4 threads. The hands were improved between `d2` and `d3`, so it does not give exactly
the same file again. What helps: wide exploration (data of a good player who tries little made the next model worse), and
a hidden layer only once there are more than 100,000 runs. A further round of 60,000 runs gained nothing measurable
(+0.2 +- 1.3 points).

`--shake` gives every run random tastes, so that the data tell what else could have been done; `--curious` skips blinds
at random. With `--trust` a state also learns from how later states of its run are judged, which has less luck in it than
the result. The seeds are `LEARN` and a number, none of which is used for measuring. After a change of the features all
models have to be fitted again.

## Measuring

```bash
cargo run --release -p balatro-engine -- --runs 2000
cargo run --release -p balatro-engine -- --runs 2000 --vs gained_mult=1
cargo run --release -p balatro-engine -- --runs 2000 --model none --vs-model standard
```

`--vs` plays every seed twice, without and with the change, and prints the difference with its 95 % interval. Results
depend only on the seeds and options, not on the number of threads. `--help` lists everything, `--weights` all numbers.
A run ends with the win at ante 8 or when it is lost. The average ante counts a win as 9, like `agent/tests/bench.sh`.

`hands` plays only the hard blinds out of many runs, each with several orders of the deck. It shows within seconds what
changes of the hand play are worth. `study` writes one line per blind to find out why runs are lost. `balatro-learn`'s
`strategy` also plays with other unlocks and repeats every run with the simulator alone.

## Results

Red Deck, White Stake, 95 % intervals, on seeds that were used for nothing before:

| | runs | won | average ante | runs/s, 3 threads |
| --- | --- | --- | --- | --- |
| first engine, the rules of the Lua engine | 5000 | 16.3% (15.3 to 17.4) | 6.38 | 63 |
| the same rules with better weights and hands, `--model none` | 4000 (others) | 38.8% (37.3 to 40.3) | | |
| standard model and better hands | 5000 | 86.0% (85.0 to 86.9) | 8.53 | 31 |
| the same with the locks of a new profile | 2000 | 83.9% (82.2 to 85.5) | 8.43 | |
| the same with random unlocks | 2000 | 84.8% (83.1 to 86.3) | 8.48 | |

With `--samples search=16` it won 87.6% instead of 86.8% of 1000 runs (+0.8 +- 2.1), at 0.8 instead of 0.08 seconds per run.
Of the runs that are still lost, 93% end at a boss, 36% in ante 8, and every fifth against Violet Vessel, which needs three
times the chips of other bosses; in a quarter of them less than a tenth of the chips was missing.

All wins of the last two rows were repeated by the simulator alone. The model was fitted with everything unlocked. The
rule-based player `expert/` of [BalatroAI](https://github.com/alex-furrier/BalatroAI), from which ideas but no code or
tables were taken, won 31.2% (28.4 to 34.1) of 1000 runs in its own simulator with everything unlocked.

## Fair play

`View` has no seed, random number streams or order of the deck. Cards that lie face down, in the hand or since they were
discarded, are mixed with the deck and sorted by age, and Amber Acorn's jokers are sorted by age too. A test exchanges
everything hidden and checks that the view and every decision stay the same, also with the model and the search. The
search deals the cards that nobody has seen anew for every try. The engine has its own random numbers.

## Tests

`tests/agreement.rs` replays runs recorded by `agent/tests/soak.lua` (with `TRACE=1`) and asks the engine at every state:

```bash
BALATRO_ORACLE=/path/to/trace.jsonl SEEDS=30 SHOW=1 cargo test --release -p balatro-engine --test agreement -- --nocapture
```

The rules were improved on purpose since then, so the numbers only tell how far they have moved away, and the
test fails only when a decision is illegal. Sampling makes close decisions random, in both engines. The last column of the table says how often two engines with
different random numbers agree; when the Lua engine agrees as often, only its random numbers are different.

## Differences from the Lua engine

- It draws from the deck and the face-down cards together. The Lua engine leaves the face-down cards out, which tells
  something about them, and it scores face-down jokers in their real order.
- It skips offers of a pack that cannot be used now, such as Ectoplasm when every joker has an edition. In Lua the game
  refuses them and the agent skips the pack after three attempts.
