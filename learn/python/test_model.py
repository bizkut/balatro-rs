"""The network in Rust gives the same numbers as the one that is trained."""

import sys
import tempfile
from pathlib import Path

import mlx.core as mx
import numpy as np

import environment as environments
from environment import ACTIONS, TOKENS, Environments
from model import Net


def decisions(count, steps):
    """Decisions from runs with random actions."""
    envs = Environments(environments.settings(measure=3, samples=[2] * 6), count, 2, 7)
    random = np.random.default_rng(1)
    for _ in range(steps):
        envs.step((random.random(envs.seen["masks"].shape) * envs.seen["masks"]).argmax(1))
    seen = {k: v.copy() for k, v in envs.seen.items()}
    envs.close()
    return seen


def test_rust_is_the_same():
    seen = decisions(64, 60)
    mx.random.seed(1)
    net = Net()
    # Big weights in the last layers, so that differences would show.
    for pair in (net.of_token, net.of_none):
        pair.second.weight = pair.second.weight * 100
    keys = ("tokens", "kinds", "counts", "globals")
    logits, values, wins = net(*(mx.array(seen[k]) for k in keys))
    logits, values, wins = np.array(logits), np.array(values), np.array(mx.sigmoid(wins))
    with tempfile.NamedTemporaryFile() as file:
        net.save(file.name, hands=True, measure=3, judged=False)
        rust_logits, rust_values, rust_wins = environments.infer(file.name, seen)
    legal = seen["masks"] > 0
    assert legal.sum() > 200 and logits[legal].std() > 0.05
    assert np.abs(logits - rust_logits)[legal].max() < 1e-4
    assert np.abs(values - rust_values).max() < 1e-4
    assert np.abs(wins - rust_wins).max() < 1e-4 and wins.std() > 1e-3


def test_padding_changes_nothing():
    seen = decisions(16, 30)
    net = Net()
    longest = int(seen["counts"].max())
    assert longest < TOKENS
    cut = {k: mx.array(v[:, :longest] if k in ("tokens", "kinds") else v) for k, v in seen.items()}
    masks = cut.pop("masks")
    short, *_ = net(**cut)
    full, *_ = net(**{k: mx.array(seen[k]) for k in cut})
    assert short.shape == full.shape == (16, ACTIONS)
    assert mx.abs((short - full) * masks).max().item() < 1e-5


def write_fixture():
    """A tiny network and what it says about made-up numbers, for `tests/net.rs`."""
    folder = Path(__file__).parents[1] / "tests" / "data"
    folder.mkdir(exist_ok=True)
    mx.random.seed(3)
    net = Net(width=8, layers=2, heads=2, forward=8, hidden=8)
    seen = environments.rows(1)
    for key in ("tokens", "globals"):
        numbers = np.arange(seen[key].size, dtype=np.float32) * 37 % 101
        seen[key] = (numbers / 50 - 1).reshape(seen[key].shape)
    seen["kinds"] = np.arange(TOKENS, dtype=np.int32)[None] * 7 + 1
    seen["counts"][:] = 9
    keys = ("tokens", "kinds", "counts", "globals")
    logits, value, win = net(*(mx.array(seen[k]) for k in keys))
    net.save(folder / "net.bin", hands=True, measure=12, judged=False)
    numbers = [*np.array(logits)[0], value.item(), mx.sigmoid(win).item()]
    (folder / "output.txt").write_text("".join(f"{x:.7g}\n" for x in numbers))


if __name__ == "__main__":
    if sys.argv[1:] == ["fixture"]:
        write_fixture()
        sys.exit()
    test_rust_is_the_same()
    test_padding_changes_nothing()
    print("ok")
