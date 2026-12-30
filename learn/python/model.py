"""The network. `src/net.rs` has the same one for playing."""

import struct

import mlx.core as mx
import mlx.nn as nn
import numpy as np

from environment import ACTIONS, GLOBAL_FEATURES, KINDS, TOKEN_FEATURES, TOKENS


class Pair(nn.Module):
    def __init__(self, inputs, hidden, outputs):
        super().__init__()
        self.first = nn.Linear(inputs, hidden)
        self.second = nn.Linear(hidden, outputs)

    def __call__(self, x):
        return self.second(nn.silu(self.first(x)))


class Block(nn.Module):
    def __init__(self, width, heads, forward):
        super().__init__()
        self.heads = heads
        self.before_attention = nn.LayerNorm(width)
        self.query = nn.Linear(width, 3 * width)
        self.out = nn.Linear(width, width)
        self.before_forward = nn.LayerNorm(width)
        self.forward = Pair(width, forward, width)

    def __call__(self, x, mask):
        batch, length, width = x.shape
        size = width // self.heads
        parts = self.query(self.before_attention(x)).reshape(batch, length, 3, self.heads, size)
        q, k, v = parts.transpose(2, 0, 3, 1, 4)
        found = mx.fast.scaled_dot_product_attention(q, k, v, scale=size**-0.5, mask=mask)
        x = x + self.out(found.transpose(0, 2, 1, 3).reshape(batch, length, width))
        return x + self.forward(self.before_forward(x))


class Net(nn.Module):
    """Attention over the things that can be bought, used or sold, and one more token for everything else."""

    def __init__(self, width=128, layers=3, heads=4, forward=384, hidden=256):
        super().__init__()
        self.sizes = (width, layers, heads, forward, hidden)
        self.kinds = nn.Embedding(KINDS, width)
        self.things = nn.Linear(TOKEN_FEATURES, width)
        self.general = Pair(GLOBAL_FEATURES, hidden, width)
        self.blocks = [Block(width, heads, forward) for _ in range(layers)]
        self.last = nn.LayerNorm(width)
        self.of_token = Pair(width, width, 2)
        self.of_none = Pair(width, width, ACTIONS - 2 * TOKENS)
        self.value = Pair(width, width, 2)
        for block in self.blocks:
            block.out.weight = block.out.weight * 0.4
            block.forward.second.weight = block.forward.second.weight * 0.4
        for pair in (self.of_token, self.of_none):
            pair.second.weight = pair.second.weight * 0.01

    def __call__(self, tokens, kinds, counts, globals):
        """Any number of tokens up to TOKENS. Returns logits of all actions, the expected reward and the logit of the
        chance to win."""
        batch, length = kinds.shape
        x = self.kinds(kinds) + self.things(tokens)
        x = mx.concatenate([self.general(globals)[:, None], x], axis=1)
        mask = (mx.arange(length + 1)[None] <= counts[:, None])[:, None, None]
        for block in self.blocks:
            x = block(x, mask)
        x = self.last(x)
        of_tokens = self.of_token(x[:, 1:]).reshape(batch, 2 * length)
        unused = mx.zeros((batch, 2 * (TOKENS - length)), of_tokens.dtype)
        logits = mx.concatenate([of_tokens, unused, self.of_none(x[:, 0])], axis=1)
        value = self.value(x[:, 0])
        return logits, value[:, 0], value[:, 1]

    def save(self, path, hands, measure, judged):
        """Writes the file that `src/net.rs` reads. `hands`, `measure` and `judged` are settings of the training."""

        def pair(p):
            return [p.first.weight, p.first.bias, p.second.weight, p.second.bias]

        parts = [self.kinds.weight, self.things.weight, self.things.bias, *pair(self.general)]
        for b in self.blocks:
            parts += [b.before_attention.weight, b.before_attention.bias, b.query.weight]
            parts += [b.query.bias, b.out.weight, b.out.bias]
            parts += [b.before_forward.weight, b.before_forward.bias, *pair(b.forward)]
        parts += [self.last.weight, self.last.bias]
        parts += [*pair(self.of_token), *pair(self.of_none), *pair(self.value)]
        sizes = (TOKENS, TOKEN_FEATURES, GLOBAL_FEATURES, KINDS, ACTIONS, *self.sizes, int(hands), measure, int(judged))
        with open(path, "wb") as file:
            file.write(b"BALLRN02" + struct.pack("<13I", *sizes))
            for part in parts:
                file.write(np.array(part, np.float32).astype("<f4").tobytes())
