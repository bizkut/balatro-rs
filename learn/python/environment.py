"""The Rust environments as numpy arrays."""

import ctypes as c
import os
from pathlib import Path

import numpy as np

DECKS = """red blue yellow green black magic nebula ghost abandoned checkered zodiac painted anaglyph plasma
erratic""".split()


class Settings(c.Structure):
    _fields_ = [
        ("deck", c.c_uint32),
        ("stake", c.c_uint32),
        ("unlocks", c.c_uint32),
        ("measure", c.c_uint32),
        ("samples", c.c_uint32 * 6),
        ("most_decisions", c.c_uint32),
        ("teach", c.c_uint32),
        ("hands", c.c_uint32),
        ("blind_reward", c.c_float),
        ("win_reward", c.c_float),
        ("judged", c.c_uint32),
        ("model", c.c_char_p),
    ]


def settings(
    deck="red",
    stake=1,
    unlocks="random",
    measure=16,
    samples=(0, 0, 0, 0, 0, 0),
    teach=False,
    hands=False,
    blind_reward=0.02,
    win_reward=1.0,
    most_decisions=1000,
    model=None,
    judged=False,
):
    """`samples`: draw, outlook, order, plays, plays_filled and luck of the engine in a hand, 0 for the usual. `model`: file with
    which the engine judges win chances; `judged`: whether the network sees them."""
    return Settings(
        DECKS.index(deck),
        stake,
        ["all", "fresh", "random"].index(unlocks),
        measure,
        (c.c_uint32 * 6)(*samples),
        most_decisions,
        int(teach),
        int(hands),
        blind_reward,
        win_reward,
        int(judged),
        str(model).encode() if model else None,
    )


class Arrays(c.Structure):
    _fields_ = [
        (name, c.c_void_p)
        for name in "tokens kinds counts globals masks advice rewards ends finals".split()
    ]


def _load():
    path = os.environ.get("BALATRO_LEARN_LIB")
    if not path:
        target = os.environ.get("CARGO_TARGET_DIR", Path(__file__).parents[2] / "target")
        name = "libbalatro_learn.dylib" if os.uname().sysname == "Darwin" else "libbalatro_learn.so"
        path = Path(target) / "release" / name
    lib = c.CDLL(str(path))
    lib.learn_new.restype = c.c_void_p
    lib.learn_new.argtypes = [c.c_void_p, c.c_uint32, c.c_uint32, c.c_uint64, c.c_void_p]
    lib.learn_free.argtypes = [c.c_void_p]
    lib.learn_teach.argtypes = [c.c_void_p, c.c_uint32, c.c_void_p]
    lib.learn_threads.argtypes = [c.c_void_p, c.c_uint32]
    lib.learn_step.argtypes = [c.c_void_p, c.c_void_p, c.c_void_p]
    lib.learn_evaluate.argtypes = [
        c.c_char_p,
        c.c_char_p,
        c.c_uint64,
        c.c_uint32,
        c.c_uint32,
        c.c_void_p,
        c.c_void_p,
    ]
    lib.learn_infer.argtypes = [c.c_char_p, c.c_uint32] + [c.c_void_p] * 7
    return lib


LIB = _load()
_sizes = (c.c_uint32 * 5)()
LIB.learn_sizes(_sizes)
TOKENS, TOKEN_FEATURES, GLOBAL_FEATURES, KINDS, ACTIONS = _sizes


def rows(n):
    """Zeros for `n` rows of everything that describes a decision."""
    return dict(
        tokens=np.zeros((n, TOKENS, TOKEN_FEATURES), np.float32),
        kinds=np.zeros((n, TOKENS), np.int32),
        counts=np.zeros(n, np.int32),
        globals=np.zeros((n, GLOBAL_FEATURES), np.float32),
        masks=np.zeros((n, ACTIONS), np.uint8),
    )


class Environments:
    """Many runs at once. After every step the arrays hold the next decisions."""

    def __init__(self, options, count, threads, seed):
        self.count = count
        self.seen = rows(count)
        self.advice = np.zeros(count, np.int32)
        self.rewards = np.zeros(count, np.float32)
        self.ends = np.zeros(count, np.uint8)  # 1 lost, 2 won, 3 stopped
        self.finals = np.zeros((count, 2), np.int32)  # ante, decisions
        own = [self.advice, self.rewards, self.ends, self.finals]
        self.arrays = Arrays(*(a.ctypes.data for a in [*self.seen.values(), *own]))
        self.pointer = LIB.learn_new(c.byref(options), count, threads, seed, c.byref(self.arrays))
        if not self.pointer:
            raise OSError("cannot read the model of the engine")

    def teach(self, on):
        LIB.learn_teach(self.pointer, int(on), c.byref(self.arrays))

    def set_threads(self, count):
        LIB.learn_threads(self.pointer, count)

    def step(self, actions):
        actions = np.ascontiguousarray(actions, np.int32)
        assert actions.shape == (self.count,)
        LIB.learn_step(self.pointer, actions.ctypes.data, c.byref(self.arrays))

    def close(self):
        LIB.learn_free(self.pointer)


def evaluate(path, prefix, first, count, threads, options):
    """Complete runs with an exported network, or the engine if `path` is None: the last ante, 9 for a win, and the
    number of decisions."""
    results = np.zeros((count, 2), np.int32)
    path = None if path is None else str(path).encode()
    data = results.ctypes.data
    if LIB.learn_evaluate(path, prefix.encode(), first, count, threads, c.byref(options), data):
        raise OSError(f"cannot read {path}")
    return results


def infer(path, seen):
    """What the network in Rust says: logits, values and chances to win."""
    n = len(seen["counts"])
    logits = np.zeros((n, ACTIONS), np.float32)
    values, wins = np.zeros(n, np.float32), np.zeros(n, np.float32)
    given = [np.ascontiguousarray(seen[k]) for k in ("tokens", "kinds", "counts", "globals")]
    results = (logits, values, wins)
    if LIB.learn_infer(str(path).encode(), n, *(a.ctypes.data for a in (*given, *results))):
        raise OSError(f"cannot read {path}")
    return results
