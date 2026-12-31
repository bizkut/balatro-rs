# balatro-rs

A toolbox of Rust crates for [Balatro](https://www.playbalatro.com/).

This is a fork of [evanofslack/balatro-rs](https://github.com/evanofslack/balatro-rs). It adds an exact simulator of
Balatro 1.0.1o, two players that win most runs, everything needed to train a stronger one on a Mac, and a library with
which the real game can use them.

## Features

- rules engine and move generator for simulation/RL (with python bindings)
- real save-file (`.jkr`) parsing, plus export/import of the game's actual save files
- byte-accurate port of the game's actual seed/RNG algorithm
- TUI for playing core game, CLIs for various other functionlity

- complete runs with the exact rules of 1.0.1o: all jokers, decks, stakes, tags, bosses and vouchers ([`exact`](exact))
- a player without a neural network that wins about 86% of runs ([`engine`](engine))
- a learned player and its trainer for Apple silicon ([`learn`](learn))
- a C library for the real game ([`bridge`](bridge))

## Players

Red Deck, White Stake, complete runs in [`exact`](exact), on seeds that were not used for training or tuning. The
players see only what a person would see: no seed, no order of the deck, no face-down cards.

| Player | Unlocked | Runs | Won (95% interval) |
| --- | --- | --- | --- |
| first rule-based engine | everything | 5,000 | 15.7% (14.7 to 16.7) |
| [`engine`](engine) today | everything | 2,000 | 86.3% (84.7 to 87.7) |
| [`learn`](learn), 14 minutes of training with an earlier engine as teacher | random part | 2,000 | 83.5% (81.8 to 85.1) |

Results of the real game, through [`bridge`](bridge), with the locks of a new profile: a network after 10 minutes of
training won 25 of 30 runs, the engine of that time 21 of 30. Other decks and stakes can be played, but nothing was
trained or measured for them yet.

## Crates

| Crate                                 | What it does                                                                                                                                                                         |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| [`core`](core) (package `balatro-rs`) | The rules engine: scoring, playing/discarding, blinds, shop, jokers/tarots/planets. Exposes an exhaustive move generator, meant as a base for simulation and reinforcement learning. |
| [`exact`](exact) (package `balatro-exact`) | Complete runs of Balatro 1.0.1o with every joker, deck, stake, tag and boss, checked state by state against the real game. Separate from `core`. |
| [`engine`](engine) (package `balatro-engine`) | A player on top of `exact`: exact scoring for hands, a small fitted model for shops, packs and blinds. With a tuner that compares settings over thousands of runs. |
| [`learn`](learn) (package `balatro-learn`) | A neural network that chooses strategy and hands, its trainer (PPO with MLX, Apple silicon) and inference in plain Rust. |
| [`bridge`](bridge) (package `balatro-bridge`) | A shared library with a C interface, with which the real game asks `engine` or a trained network what to do. |
| [`balatro-types`](balatro-types)      | Neutral vocabulary shared by everything, pure data, no behavior. `Card`, `Jokers`, `Tarot`, `Voucher`, etc.                                                                          |
| [`balatro-jkr`](balatro-jkr)          | Codec for Balatro's `.jkr` save-file container format.                                                                                                                               |
| [`balatro-profile`](balatro-profile)  | Reads real save/profile files into typed structs (using `balatro-jkr` + `balatro-types`).                                                                                            |
| [`balatro-seed`](balatro-seed)        | A byte-accurate port of Balatro's actual seed/RNG algorithm.                                                                                                                         |
| [`balatro-storage`](balatro-storage)  | Finds and copies the game's real save files in and out (macOS Apple Arcade today). Raw bytes only.                                                                                   |
| [`cli`](cli) (`balatro-cli`)          | Interactive terminal game over `core`.                                                                                                                                               |
| [`tui`](tui) (`balatro-tui`)          | Full ratatui-based terminal UI over `core::Game`.                                                                                                                                    |
| [`pylatro`](pylatro)                  | PyO3 Python bindings over `core`, for scripting and RL experimentation.                                                                                                              |

## Playing and measuring

```bash
# the engine plays 2,000 runs and prints how many it won
cargo run --release -p balatro-engine -- --runs 2000

# compare two settings on the same seeds
cargo run --release -p balatro-engine -- --runs 2000 --model none --vs-model standard
```

## Training a model

Needs a Mac with Apple silicon, [Rust](https://rustup.rs) and [uv](https://docs.astral.sh/uv/). The game itself is not
needed. `DIR` is any folder outside of the repository; it gets the checkpoints, the log and a copy of the program.

```bash
# 1. Start. It first copies the engine, then improves by playing. Runs in the background until it is stopped.
learn/train.sh start DIR --hands --imitate 1e6 --anneal 1.5e8 --evaluate-minutes 30 --evaluate-runs 1000

# 2. Watch, and choose how much of the computer it may use. Both work while it trains.
learn/train.sh log DIR
learn/train.sh day DIR        # 2 threads, the graphics chip rests half of the time
learn/train.sh night DIR      # 6 threads, no rest

# 3. Stop whenever you like; it saves first. The same start command goes on.
learn/train.sh stop DIR
learn/train.sh start DIR

# 4. Measure it on seeds that were never used, next to the engine.
learn/train.sh evaluate DIR --runs 2000 --unlocks random
```

The best network so far is `DIR/best/net.bin`. After some 15 minutes a network wins over 80% of runs. How far a long
training gets has not been measured yet. [`learn/README.md`](learn/README.md) explains the files, the reward, all
options, training for other decks and stakes, and how to use the network in the real game.

## Example of `core`

```rust
use balatro_rs::{action::Action, game::Game};
use rand::Rng;

fn main() {
    let mut g = Game::default();
    g.start();
    while !g.is_over() {
        // Get all available moves
        let actions: Vec<Action> = g.gen_actions().collect();
        if actions.is_empty() {
            break;
        }

        // Pick a random move and execute it
        let i = rand::thread_rng().gen_range(0..actions.len());
        let action = actions[i].clone();
        g.handle_action(action);
    }
    let result = g.result();
}
```

`Game` also exposes `gen_action_space()`, a fixed-size binary action mask,
for RL environments that want a stable action-space shape instead of a
variable-length iterator.

## `core` feature coverage

`core` does not implement all of Balatro and likely never will. Implemented
(including move generation):

- [x] identification and scoring of poker hands
- [x] playing/discarding/reordering of cards
- [x] blind pass/fail and game win/lose conditions
- [x] money/interest generation
- [x] ante progression (1-8) and blind progression (small/big/boss)
- [x] buying/selling/using jokers, tarots, planets and spectrals
- [x] card enhancements, editions, and seals in effect
- [x] boss blinds, vouchers
- [x] 74/150 jokers implemented so far (all 150 are in [`exact`](exact))

The following are missing and may or may not be added:

- [ ] skip tags
- [ ] alternative decks
- [ ] alternative stakes

## Building & running

```bash
# run all tests across the workspace
cargo test

# core library only
cargo test -p balatro-rs

# interactive terminal game
cargo run -p balatro-cli

# interactive terminal UI (starts a game)
cargo run -p balatro-tui

# record a run to the shared replay log (TUI or CLI)
# bare --record writes under data/replays/; or pass an explicit path
cargo run -p balatro-tui -- --record
cargo run -p balatro-tui -- --record run.log
cargo run -p balatro-cli -- --record

# replay library / watch a log
cargo run -p balatro-tui -- --library
cargo run -p balatro-tui -- --replay run.log


# explore a seed's full expected contents, byte-accurate vs. real Balatro
cargo run -p balatro-seed --bin explore -- SEED --ante 1

# inspect a real save/profile file
cargo run -p balatro-profile --bin profile -- save.jkr

# list/export/import the game's real save files (macOS Apple Arcade)
cargo run -p balatro-storage -- export --profile 1 --out ./backup

# dump a raw .jkr file's decoded contents
cargo run -p balatro-jkr --bin jkr -- meta.jkr

# score an existing game-state JSON (e.g. from balatro-edit) without a running game
cargo run -p balatro-rs --bin calc -- score state.json

# build the Python bindings (requires maturin)
cd pylatro && maturin develop
```

Each interface (`cli`, `tui`, `pylatro`, and the various CLI binaries) has
its own usage docs in its directory.
