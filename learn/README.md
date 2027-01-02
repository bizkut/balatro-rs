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

Needs macOS on Apple silicon, Rust and [uv](https://docs.astral.sh/uv/). It also starts on Linux (glibc 2.39 or newer, such
as Ubuntu 24.04), where MLX uses an NVIDIA graphics card. An RTX PRO 4500 with 28 vCPUs was not faster than a Mac with M4 Pro: 13,000 to
14,000 decisions per second, with the card busy a third of the time. The training would need larger batches to use it.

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

## A training step by step

1. **Install** Rust and uv. The first start builds the program and makes a Python environment in
   `~/.cache/balatro-learn/venv` (`BALATRO_LEARN_VENV` changes the place).
2. **Try it** for a few minutes. This checks the whole way, not how good it gets:

   ```bash
   learn/train.sh start ~/balatro-training/test --hands --minutes 5 --imitate 2e5
   learn/train.sh log ~/balatro-training/test
   ```
3. **Start the long training**:

   ```bash
   learn/train.sh start ~/balatro-training/white --hands --imitate 1e6 --anneal 1.5e8 --evaluate-minutes 30 --evaluate-runs 1000
   ```

   `--imitate` is how many decisions it copies from the engine first. `--anneal` is how long it keeps trying unusual
   moves; it should be near the length of the training in decisions. Without `--hands` the network leaves the plays and
   discards to the engine.
4. **Watch** `evaluated_wins` in `log.jsonl`, not the win rate of the training runs, which explore. Results of 1,000 runs
   move by some 2 points by chance, so look at several.
5. **Measure** when it no longer improves: `learn/train.sh evaluate DIR --runs 5000 --unlocks random`. Add
   `--net DIR/best/net.bin` for the best checkpoint instead of the last one.

### Other decks and stakes

`--deck blue --stake 3` at the start trains for one deck and one stake (1 White to 8 Gold); `evaluate` needs the same
options. `--init OTHER/best --imitate 0` starts with the weights of another training. The network sees deck and stake,
but only Red Deck on White Stake has been trained and measured so far.

### Unlocked items

By default a quarter of the runs have everything unlocked, a quarter the locks of a new profile, and the rest a random part.
The network is told what is locked. `--unlocks all` or `fresh` trains for one kind only.

### In the real game

```bash
bridge/build.sh FOLDER                  # libbalatro.dylib
cp DIR/best/net.bin FOLDER/network.bin
```

Library and network must come from the same version of the code; `DIR/program/libbalatro.dylib` always fits the networks in
`DIR`. [`bridge/README.md`](../bridge/README.md) describes the C interface and the state it needs.

## Measurements

Red Deck, White Stake, held-out seeds that were used to choose nothing, always the most probable action, 95 % intervals.
Mac with M4 Pro, 4 threads and the graphics chip, while other programs were running.

| | runs | won | average ante |
| --- | --- | --- | --- |
| first trial: engine without a model | 2000 | 16.95% (15.4 to 18.7) | 6.38 |
| after 38 minutes of PPO, 101,000 runs | 2000 | 75.35% (73.4 to 77.2) | 8.23 |
| now, random unlocks: engine with its model | 2000 | 77.50% (75.6 to 79.3) | 8.30 |
| `--hands`, 14 minutes in all, 30,000 runs | 2000 | 83.50% (81.8 to 85.1) | 8.44 |
| the long training below, 7 h 20 min, 386 million decisions, random unlocks | 10000 | **95.46%** (95.0 to 95.9) | 8.86 |
| the engine with its model on the same seeds | 10000 | 84.74% (84.0 to 85.4) | 8.48 |

What was tried for the speed of learning, 2,000 development seeds each, one training per setting:

| | won |
| --- | --- |
| 5 minutes from the same network: 2 epochs, 16 bits | 72.4% |
| 2 epochs, 32 bits, 20 % fewer decisions | 72.6% |
| 1 epoch, 16 bits | 68.4% |
| 10 minutes from nothing: the engine's model is only the teacher | 83.5% |
| the network also sees what the model thinks (`--judged`), half as many decisions | 77.4% |

The long training stopped getting better after about 4 hours. Its network plays hands better without the search: on the same
1,500 runs an earlier checkpoint won 93.9% without and 90.9% with `--search 16`.

A long training:

```bash
learn/train.sh start DIR --hands --imitate 1e6 --anneal 1.5e8 --evaluate-minutes 30 --evaluate-runs 1000
```

## Tests

`cargo test --release -p balatro-learn` checks that the possible actions are the legal ones, that nothing hidden changes an
observation, that results depend on seeds only, and the reward. `learn/train.sh test` compares the network in Rust with
the one that is trained.
