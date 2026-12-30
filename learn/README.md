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
learn/train.sh start DIR --threads 4             # in the background, until it is stopped
learn/train.sh start DIR --minutes 480           # or for a time
learn/train.sh log DIR
learn/train.sh stop DIR                          # saves a checkpoint first; so does Ctrl-C or SIGTERM
learn/train.sh start DIR                         # goes on
learn/train.sh evaluate DIR --runs 2000          # held-out seeds, next to the engine
```

`DIR` belongs outside of the repository. `log.jsonl` in it has one line per update: win rate and average ante of the
latest 2,000 training runs (which explore), losses, entropy, KL, explained variance and decisions per second. Every ten
minutes complete runs are played without exploring (`evaluated_wins`), on seeds that are only good for watching: choose
between networks with them, but report `evaluate`.

`--init DIR/last` begins a new training with the weights of another one, for example with `--imitate 0` and other
settings of PPO. `python/train.py --help` lists everything.

The teacher and all values of items come from the `balatro-engine` that is linked, so a better engine gives a better
start. `last/net.bin` holds the averaged weights for `Net::load`. A network fits only the observation it was trained with:
when `observe.rs` or the engine's measurements change, train again.

## Tests

`cargo test --release -p balatro-learn` checks that the possible actions are the legal ones, that nothing hidden changes an
observation, that results depend on seeds only, and the reward. `learn/train.sh test` compares the network in Rust with
the one that is trained.
