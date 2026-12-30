# balatro-learn

A learned strategy for Balatro. A small attention network decides about blinds, shops, packs, consumables and what to
sell; `balatro-engine` plays the hands. It first learns to do what the engine does, then improves with PPO in
`balatro-exact`. With `--hands` the network also chooses among the plays and discards that the engine considers, and
decides when to use or sell something during a hand.

## Contents

- `Env`, `Vector`: runs one after another, and many of them at once on a few threads. The engine cashes out, orders jokers
  and plays hands; only the other decisions are asked for. Runs that never end are stopped and count as lost.
- `Observation`: a decision as numbers, from the `View` of a player and the measurements of the engine (`Appraiser`),
  which come from the same view. One token for everything that can be bought, used or sold, and numbers about the rest.
  `actions` tells what is possible; cards on which a consumable is used come from the engine.
- `Profile`: what is not unlocked yet. Training samples a profile for every run.
- `Search`: plays hands by trying the engine's choices on many orders of the deck. Too slow for training; it tells how
  much better hands could be played (`strategy --search 16`).
- `Net`: the network in plain Rust, without dependencies. `Player` plays with it: `player.decide(&view)`.
- `python/`: the trainer (MLX). It loads the shared library of this crate with `ctypes`.

## Reward

0.02 for each of the 24 blinds that is beaten for the first time, and 1 for winning. A skipped blind is paid together with
the next one that is beaten. Nothing is paid for money, jokers or anything else.

## Training

Needs macOS on Apple silicon, Rust and [uv](https://docs.astral.sh/uv/).

```bash
learn/train.sh start DIR                         # in the background, until it is stopped
learn/train.sh start DIR --minutes 480           # or for a time
learn/train.sh day DIR                           # 2 threads, the graphics chip rests half of the time
learn/train.sh night DIR                         # 6 threads, no rest
learn/train.sh log DIR
learn/train.sh stop DIR                          # saves a checkpoint first; so does SIGTERM
learn/train.sh start DIR                         # goes on
learn/train.sh evaluate DIR --runs 2000          # held-out seeds, next to the engine
```

The Mac does not fall asleep by itself while a training runs. After a crash it goes on from the last checkpoint, which is
at most five minutes old; after five crashes in a row it gives up.

`DIR` belongs outside of the repository:

| file | |
| --- | --- |
| `program/` | the program that belongs to this training, with the commit it was built from and `libbalatro.dylib` for the real game. Later changes of the repository do not touch it |
| `last/` | the last checkpoint. `net.bin` has the averaged weights for `Net::load` |
| `best/` | the one that won most of the runs in `evaluated_wins` |
| `history/` | every network that was evaluated |
| `log.jsonl` | a line per update: win rate and average ante of the latest 2,000 training runs (which explore), losses, entropy, KL, explained variance, decisions per second, memory in GB |
| `settings.json`, `kept.json` | settings that cannot be changed later, and those that can |
| `output.txt` | messages and errors |

Every ten minutes complete runs are played without exploring (`evaluated_wins`), always the same seeds, to watch the
training and to choose the best network. Report `evaluate`, whose seeds are used for nothing else.

`--init DIR/last` begins a new training with the weights of another one, for example with `--imitate 0` and other
settings of PPO. `python/train.py --help` lists everything.

The teacher and all values of items come from the `balatro-engine` that is linked, so a better engine gives a better
start. A network fits only the observation it was trained with: when `observe.rs` or the engine's measurements change,
train again.

## First measurements

Red Deck, White Stake, held-out seeds that were used for nothing else, always the most probable action, 95 % intervals.
Mac mini with M4 Pro, 4 threads and the graphics chip, while other programs were running.

| | runs | won | average ante |
| --- | --- | --- | --- |
| engine of the first trial | 2000 | 16.95% (15.4 to 18.7) | 6.38 |
| after imitating it, 6 minutes | 2000 | 15.45% (13.9 to 17.1) | 6.27 |
| after 38 minutes of PPO, 101,000 runs | 2000 | 75.35% (73.4 to 77.2) | 8.23 |
| the same network, random unlocks | 1000 | 77.20% (74.5 to 79.7) | 8.28 |
| better engine of the second trial | 1000 | 37.50% (34.6 to 40.5) | 7.15 |
| `--hands` after 12 minutes, 24,600 runs in all | 1000 | 58.50% (55.4 to 61.5) | 7.83 |

With `--search 16` the network of the first trial won 80.6% instead of 75.0% of the same 500 runs (+5.6 +- 3.7), so the
engine's hands cost about five points. That is what `--hands` is for.

A long training would be:

```bash
learn/train.sh start DIR --hands --imitate 3e6 --anneal 1.5e8 --evaluate-minutes 30 --evaluate-runs 1000
```

## Tests

`cargo test --release -p balatro-learn` checks that the possible actions are the legal ones, that nothing hidden changes an
observation, that results depend on seeds only, and the reward. `learn/train.sh test` compares the network in Rust with
the one that is trained.
