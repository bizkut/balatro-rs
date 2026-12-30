"""Teaches the network the engine's strategy, then improves it with PPO. See ../README.md."""

import argparse
import json
import math
import os
import signal
import sys
import time
from collections import deque
from concurrent.futures import ThreadPoolExecutor
from functools import partial
from pathlib import Path

import mlx.core as mx
import mlx.nn as nn
import mlx.optimizers as optim
import numpy as np
from mlx.utils import tree_flatten, tree_map, tree_unflatten

import environment as environments
from environment import ACTIONS, TOKENS, Environments
from model import Net

SHORT = 12  # tokens of the usual minibatch; nine of ten decisions have no more

parser = argparse.ArgumentParser(description=__doc__)
add = parser.add_argument
add("--dir", type=Path, required=True, help="where checkpoints and logs go; an existing run goes on")
add("--minutes", type=float, default=0, help="stop after this time, 0 for never")
add("--decisions", type=float, default=0, help="stop after this many decisions in total, 0 for never")
add("--threads", type=int, default=4, help="for the environments")
add("--checkpoint-minutes", type=float, default=5)
add("--evaluate-minutes", type=float, default=10, help="play complete runs so often, 0 for never")
add("--evaluate-runs", type=int, default=400)
fixed = parser.add_argument_group("decided when a run starts")
add = fixed.add_argument
add("--seed", type=int, default=1)
add("--init", type=Path, help="start with the weights of this checkpoint (weights.safetensors)")
add("--environments", type=int, default=1024)
add("--steps", type=int, default=64, help="decisions per environment between updates")
add("--deck", default="red")
add("--stake", type=int, default=1)
add("--unlocks", default="random", choices=["all", "fresh", "random"])
add("--measure", type=int, default=12, help="hands on which builds are measured")
add("--samples", type=int, nargs=6, default=[7, 8, 3, 5, 8, 12], help="draw outlook order plays plays_filled luck")
add("--hands", action="store_true", help="also choose among the engine's plays and discards")
add("--imitate", type=float, default=1.5e6, help="decisions to learn from the engine first")
add("--width", type=int, default=128)
add("--layers", type=int, default=3)
add("--blind-reward", type=float, default=0.02)
add("--win-reward", type=float, default=1.0)
add("--discount", type=float, default=0.999, help="per decision")
add("--trace", type=float, default=0.96, help="lambda of the advantage estimates")
add("--epochs", type=int, default=2)
add("--batch", type=int, default=4096)
add("--imitate-rate", type=float, default=1e-3)
add("--rate", type=float, default=1.5e-4, help="learning rate of PPO at the start; --kl changes it")
add("--kl", type=float, default=0.01, help="how far a rollout should move the policy")
add("--entropy", type=float, default=0.01)
add("--entropy-last", type=float, default=0.003)
add("--anneal", type=float, default=2e7, help="PPO decisions after which the last entropy weight is reached")
add("--clip", type=float, default=0.2)
add("--most-kl", type=float, default=0.03, help="no more updates with a rollout beyond this")
add("--average", type=float, default=0.995, help="decay of the averaged weights that are exported")
FIXED = [a.dest for a in fixed._group_actions]


def masked(logits, masks):
    return mx.where(masks > 0, logits, -1e9)


class Learner:
    """The network, its optimizer and the averaged weights."""

    def __init__(self, args):
        self.args = args
        mx.random.seed(args.seed)
        self.net = Net(args.width, args.layers)
        mx.eval(self.net.parameters())
        self.optimizer = optim.Adam(args.rate, eps=1e-5, bias_correction=True)
        self.optimizer.init(self.net.trainable_parameters())
        self.average = tree_map(lambda x: mx.array(x), self.net.parameters())
        state = [self.net.state, self.optimizer.state, mx.random.state]
        self.act = mx.compile(self._act, inputs=state, outputs=[mx.random.state])
        self.improve = mx.compile(partial(self._update, False), inputs=state, outputs=state)
        self.imitate = mx.compile(partial(self._update, True), inputs=state, outputs=state)
        self.averaged = 0
        self.blend = mx.compile(
            lambda old, new, part: tree_map(lambda a, b: a + part * (b - a), old, new)
        )

    @property
    def size(self):
        return sum(p.size for _, p in tree_flatten(self.net.parameters()))

    def _act(self, tokens, kinds, counts, globals, masks):
        logits, values, wins = self.net(tokens, kinds, counts, globals)
        logits = masked(logits, masks)
        actions = mx.random.categorical(logits)
        chosen = mx.take_along_axis(nn.log_softmax(logits), actions[:, None], axis=1)[:, 0]
        return actions, chosen, values, mx.sigmoid(wins)

    def fresh_optimizer(self):
        self.optimizer.state.update(tree_map(mx.zeros_like, self.optimizer.state))

    def _update(self, imitate, batch, entropy_weight, spread):
        args = self.args

        def loss(batch):
            weights = batch["weights"]
            mean = lambda x: (x * weights).sum() / weights.sum()
            seen = [batch[k] for k in ("tokens", "kinds", "counts", "globals")]
            logits, values, wins = self.net(*seen)
            logs = nn.log_softmax(masked(logits, batch["masks"]))
            entropy = mean(-(mx.exp(logs) * mx.where(batch["masks"] > 0, logs, 0)).sum(axis=1))
            # As a part of what there is to explain, so that it matters as much as the policy.
            wrong = mean((values - batch["returns"]) ** 2) / spread
            doubt = mean(nn.losses.binary_cross_entropy(wins, batch["chances"], reduction="none"))
            chosen = mx.take_along_axis(logs, batch["actions"][:, None], axis=1)[:, 0]
            if imitate:
                known = batch["known"] * weights
                policy = -(chosen * known).sum() / mx.maximum(known.sum(), 1)
                right = (mx.argmax(logs, axis=1) == batch["actions"]) * known
                agree = right.sum() / mx.maximum(known.sum(), 1)
                return policy + 0.25 * (wrong + doubt), (policy, wrong, doubt, entropy, agree, agree)
            change = chosen - batch["logs"]
            ratio = mx.exp(change)
            gain = batch["gains"]
            limited = mx.clip(ratio, 1 - args.clip, 1 + args.clip)
            policy = -mean(mx.minimum(ratio * gain, limited * gain))
            kl = mean(ratio - 1 - change)
            clipped = mean(mx.abs(ratio - 1) > args.clip)
            total = policy + 0.25 * (wrong + doubt) - entropy_weight * entropy
            return total, (policy, wrong, doubt, entropy, kl, clipped)

        (_, numbers), slopes = nn.value_and_grad(self.net, loss)(batch)
        slopes, norm = optim.clip_grad_norm(slopes, 1.0)
        self.optimizer.update(self.net, slopes)
        return mx.stack([*numbers, norm])

    def update(self, imitate, batch, rate, entropy_weight, spread):
        self.optimizer.learning_rate = mx.array(rate)
        step = self.imitate if imitate else self.improve
        numbers = step(batch, mx.array(entropy_weight), mx.array(spread))
        # The average of few updates must not remember the random beginning.
        part = max(1 - self.args.average, 10 / (10 + self.averaged))
        self.average = self.blend(self.average, self.net.parameters(), mx.array(part))
        self.averaged += 1
        mx.eval(numbers, self.net.state, self.optimizer.state, self.average)
        numbers = np.array(numbers)
        if not np.isfinite(numbers).all():
            raise FloatingPointError(f"the update gave {numbers}")
        return numbers

    def export(self, path):
        """Writes the averaged weights for `src/net.rs`."""
        net = Net(self.args.width, self.args.layers)
        net.update(self.average)
        net.save(path, self.args.hands, self.args.measure)

    def save(self, folder):
        for name, tree in dict(
            weights=self.net.parameters(), average=self.average, optimizer=self.optimizer.state
        ).items():
            mx.save_safetensors(str(folder / f"{name}.safetensors"), dict(tree_flatten(tree)))
        self.export(folder / "net.bin")

    def load(self, folder, optimizer=True):
        read = lambda name: tree_unflatten(list(mx.load(str(folder / f"{name}.safetensors")).items()))
        self.net.update(read("weights"))
        self.average = read("average")
        self.averaged = round(10 / (1 - self.args.average))
        if optimizer:
            self.optimizer.state.update(read("optimizer"))


class Rollout:
    """The decisions of all environments over some steps."""

    def __init__(self, steps, count):
        self.steps, self.count = steps, count
        flat = environments.rows(steps * count)
        self.seen = {k: v.reshape(steps, count, *v.shape[1:]) for k, v in flat.items()}
        numbers = lambda kind: np.zeros((steps, count), kind)
        self.actions, self.advice = numbers(np.int32), numbers(np.int32)
        self.logs = numbers(np.float32)
        self.values, self.wins = numbers(np.float32), numbers(np.float32)
        self.rewards, self.ends = numbers(np.float32), numbers(np.uint8)

    def gains(self, rewards, values, last, discount, trace):
        """Generalised advantage estimates; `last` are the values of the decisions after the rollout."""
        gains = np.zeros((self.steps, self.count), np.float32)
        gain = np.zeros(self.count, np.float32)
        after = last
        for t in reversed(range(self.steps)):
            goes_on = self.ends[t] == 0
            surprise = rewards[t] + discount * after * goes_on - values[t]
            gain = surprise + discount * trace * goes_on * gain
            gains[t] = gain
            after = values[t]
        return gains

    def finish(self, last, last_wins, imitate, args):
        """Estimates what every decision was worth; `last` belongs to the decisions after the rollout."""
        gains = self.gains(self.rewards, self.values, last, args.discount, args.trace)
        chances = self.wins + self.gains(self.ends == 2, self.wins, last_wins, 1, args.trace)
        returns = gains + self.values
        self.spread = max(float(returns.var()), 0.05)  # little when no run ended yet
        self.explained = 1 - (returns - self.values).var() / max(returns.var(), 1e-9)
        n = self.steps * self.count
        self.data = {k: v.reshape(n, *v.shape[2:]) for k, v in self.seen.items()}
        actions = self.advice if imitate else self.actions
        self.data |= dict(
            actions=np.maximum(actions, 0).reshape(n),
            known=(actions >= 0).astype(np.float32).reshape(n),
            logs=self.logs.reshape(n),
            returns=returns.reshape(n),
            chances=chances.clip(0, 1).reshape(n),
            gains=((gains - gains.mean()) / (gains.std() + 1e-8)).reshape(n),
        )

    def batches(self, size, random):
        """All decisions once in random order: many batches with few tokens, some with all."""
        order = random.permutation(self.steps * self.count)
        short = self.data["counts"][order] <= SHORT
        few, many = order[short], order[~short]
        spare = len(few) % size
        few, many = few[: len(few) - spare], np.concatenate([many, few[len(few) - spare :]])
        random.shuffle(many)
        result = [(few[i : i + size], SHORT) for i in range(0, len(few), size)]
        result += [(many[i : i + size], TOKENS) for i in range(0, len(many), size)]
        random.shuffle(result)
        return result

    def batch(self, chosen, length, size):
        weights = np.ones(size, np.float32)
        weights[len(chosen) :] = 0
        chosen = np.concatenate([chosen, np.zeros(size - len(chosen), chosen.dtype)])
        cut = lambda k, v: v[:, :length] if k in ("tokens", "kinds") else v
        batch = {k: mx.array(cut(k, v[chosen])) for k, v in self.data.items()}
        return batch | dict(weights=mx.array(weights))


class Training:
    def __init__(self, args):
        self.args = args
        self.folder = args.dir
        self.learner = Learner(args)
        self.state = dict(decisions=0, runs=0, seconds=0.0, updates=0, starts=0, rate=args.rate)
        if (self.folder / "last").exists():
            last = self.folder / "last"
            self.learner.load(last)
            self.state = json.loads((last / "state.json").read_text())
            print(f"goes on after {self.state['decisions']:,} decisions", flush=True)
        elif args.init:
            self.learner.load(args.init, optimizer=False)
        self.stop = False
        for name in (signal.SIGINT, signal.SIGTERM):
            signal.signal(name, self.ask_to_stop)

    def ask_to_stop(self, *_):
        print("stopping after this step", flush=True)
        self.stop = True

    @property
    def imitating(self):
        return self.state["decisions"] < self.args.imitate

    def options(self, **changes):
        args = self.args
        return environments.settings(
            **dict(
                deck=args.deck,
                stake=args.stake,
                unlocks=args.unlocks,
                measure=args.measure,
                hands=args.hands,
                samples=args.samples,
                blind_reward=args.blind_reward,
                win_reward=args.win_reward,
            )
            | changes
        )

    def save(self):
        """Puts a complete checkpoint in place of the last one."""
        new, last, old = (self.folder / name for name in ("new", "last", "old"))
        remove(new)
        new.mkdir()
        self.learner.save(new)
        (new / "state.json").write_text(json.dumps(self.state))
        remove(old)
        if last.exists():
            last.rename(old)
        new.rename(last)
        remove(old)

    def log(self, **numbers):
        entry = dict(
            decisions=self.state["decisions"],
            minutes=round(self.state["seconds"] / 60, 2),
            stage="imitate" if self.imitating else "ppo",
        ) | {k: float(f"{v:.5g}") for k, v in numbers.items()}
        with open(self.folder / "log.jsonl", "a") as file:
            file.write(json.dumps(entry) + "\n")
        shown = " ".join(f"{k} {v:g}" for k, v in entry.items() if k != "stage")
        print(f"[{entry['stage']}] {shown}", flush=True)

    def evaluate(self):
        path = self.folder / "evaluated.bin"
        self.learner.export(path)
        args = self.args
        options = self.options(unlocks="all", samples=[0] * 6)
        start = time.time()
        results = environments.evaluate(path, "DEV0", 1, args.evaluate_runs, args.threads, options)
        antes = results[:, 0]
        self.log(
            evaluated_wins=(antes == 9).mean(),
            evaluated_ante=antes.mean(),
            evaluated_seconds=time.time() - start,
        )

    def progress(self):
        """0 at the start of PPO, 1 when the entropy weight has reached its last value."""
        done = (self.state["decisions"] - self.args.imitate) / self.args.anneal
        return min(max(done, 0.0), 1.0)

    def run(self):
        args, state, learner = self.args, self.state, self.learner
        state["starts"] += 1
        random = np.random.default_rng([args.seed, state["starts"]])
        mx.random.seed(int(random.integers(1 << 31)))
        n = args.environments
        started = clock = saved = evaluated = time.time()
        options = self.options(teach=self.imitating)
        envs = Environments(options, n, args.threads, int(random.integers(1 << 62)))
        worker = ThreadPoolExecutor(1)
        rollout, before = Rollout(args.steps, n), Rollout(args.steps, n)
        recent = deque(maxlen=2000)
        queue, numbers, over = [], [], False
        spent = dict(waiting=0.0, acting=0.0, updating=0.0)
        update_imitates = teaching = self.imitating
        epoch_kl, spread = 0.0, None

        def act():
            seen = envs.seen
            length = min(TOKENS, -(-int(seen["counts"].max()) // 4) * 4)
            cut = lambda k: seen[k][:, :length] if k in ("tokens", "kinds") else seen[k]
            keys = ("tokens", "kinds", "counts", "globals", "masks")
            return [np.array(x) for x in learner.act(*(mx.array(cut(k)) for k in keys))]

        while not over:
            quota = math.ceil(len(queue) / args.steps)
            for t in range(args.steps):
                start = time.time()
                actions, logs, values, wins = act()
                if teaching:
                    # First what the engine does, then more and more of what the network does.
                    trust = max(0.2, 1 - state["decisions"] / args.imitate)
                    follow = (random.random(n) < trust) & (envs.advice >= 0)
                    actions = np.where(follow, envs.advice, actions).astype(np.int32)
                for k, v in envs.seen.items():
                    rollout.seen[k][t] = v
                rollout.actions[t], rollout.logs[t] = actions, logs
                rollout.values[t], rollout.wins[t] = values, wins
                rollout.advice[t] = envs.advice
                spent["acting"] += time.time() - start
                # The processor plays while the graphics chip learns from the last rollout.
                step = worker.submit(envs.step, actions)
                start = time.time()
                for _ in range(quota):
                    if queue and not (epoch_kl > args.most_kl and not update_imitates):
                        chosen, length = queue.pop()
                        done = self.progress()
                        if update_imitates:
                            rate = args.imitate_rate * (1 - 0.8 * min(state["decisions"] / args.imitate, 1))
                        else:
                            rate = state["rate"]
                        entropy = args.entropy + (args.entropy_last - args.entropy) * done
                        batch = before.batch(chosen, length, args.batch)
                        numbers.append(learner.update(update_imitates, batch, rate, entropy, spread))
                        state["updates"] += 1
                        if not update_imitates:
                            epoch_kl = 0.9 * epoch_kl + 0.1 * numbers[-1][4]
                spent["updating"] += time.time() - start
                start = time.time()
                step.result()
                spent["waiting"] += time.time() - start
                rollout.rewards[t], rollout.ends[t] = envs.rewards, envs.ends
                ended = envs.ends > 0
                recent.extend(zip(envs.finals[ended, 0], envs.finals[ended, 1], envs.ends[ended]))
                state["runs"] += int(ended.sum())
                state["decisions"] += n
                if self.stop:
                    break
            now = time.time()
            state["seconds"] += now - clock
            seconds, clock = now - clock, now
            if self.stop:
                break  # an unfinished rollout is lost
            if numbers:
                mean = np.mean(numbers, axis=0)
                names = ["policy_loss", "value_loss", "win_loss", "entropy"]
                names += ["agreement"] * 2 if update_imitates else ["kl", "clipped"]
                results = dict(zip([*names, "gradient"], mean))
                results |= dict(updates=len(numbers), explained=before.explained)
                if not update_imitates:
                    results["rate"] = state["rate"]
                    slower, faster = results["kl"] > 1.5 * args.kl, results["kl"] < args.kl / 1.5
                    change = 1 / 1.25 if slower else 1.25 if faster else 1
                    state["rate"] = min(max(state["rate"] * change, 2e-5), 1e-3)
            else:
                results = {}
            if recent:
                antes, lengths, ends = np.array(recent).T
                results |= dict(
                    wins=(ends == 2).mean(),
                    ante=antes.mean(),
                    length=lengths.mean(),
                    stopped=(ends == 3).mean(),
                )
            busy = {k: v / seconds for k, v in spent.items()}
            self.log(runs=state["runs"], speed=n * args.steps / seconds, **results, **busy)
            spent = dict.fromkeys(spent, 0.0)

            _, _, *last = act()
            rollout.finish(*last, teaching, args)
            rollout, before = before, rollout
            queue, numbers, epoch_kl = [], [], 0.0
            spread = before.spread if spread is None else 0.9 * spread + 0.1 * before.spread
            if update_imitates and not teaching:
                # The network still followed the engine while it played this, so PPO starts with the next rollout.
                learner.fresh_optimizer()
            else:
                for _ in range(args.epochs):
                    queue = before.batches(args.batch, random) + queue
            update_imitates = teaching
            if teaching and not self.imitating:
                teaching = False
                envs.teach(False)
            if now - saved > 60 * args.checkpoint_minutes:
                self.save()
                saved = now
            if args.evaluate_minutes and now - evaluated > 60 * args.evaluate_minutes:
                self.evaluate()
                evaluated = time.time()
            over = bool(args.minutes) and now - started > 60 * args.minutes
            over |= bool(args.decisions) and state["decisions"] >= args.decisions
            clock = time.time()  # evaluations and checkpoints are not training
        self.save()
        worker.shutdown()
        envs.close()
        print(f"saved {self.folder / 'last'}", flush=True)


def remove(folder):
    if folder.exists():
        for file in folder.iterdir():
            file.unlink()
        folder.rmdir()


def main():
    args = parser.parse_args()
    args.dir.mkdir(parents=True, exist_ok=True)
    settings = args.dir / "settings.json"
    if settings.exists():
        # What was decided at the start stays, or the checkpoint would not fit.
        kept = json.loads(settings.read_text())
        given = {a.dest for a in fixed._group_actions if any(o in sys.argv for o in a.option_strings)}
        changed = [k for k in given if str(getattr(args, k)) != str(kept[k])]
        if changed:
            sys.exit(f"{args.dir} was started with other settings: {', '.join(changed)}")
        for key, value in kept.items():
            setattr(args, key, value)
    else:
        chosen = {k: getattr(args, k) for k in FIXED}
        settings.write_text(json.dumps(chosen, default=str, indent=1))
    lock = args.dir / "pid"
    if lock.exists() and is_running(int(lock.read_text())):
        sys.exit(f"process {lock.read_text()} already trains in {args.dir}")
    lock.write_text(str(os.getpid()))
    try:
        training = Training(args)
        print(f"{training.learner.size:,} parameters", flush=True)
        training.run()
    finally:
        lock.unlink()


def is_running(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


if __name__ == "__main__":
    main()
