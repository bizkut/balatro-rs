"""Teaches the network the engine's strategy, then improves it with PPO. See ../README.md."""

import argparse
import json
import os
import resource
import signal
import subprocess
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

LENGTHS = (8, 12, 16, TOKENS)  # decisions are learned from together with others of about as many tokens

parser = argparse.ArgumentParser(description=__doc__)
add = parser.add_argument
add("--dir", type=Path, required=True, help="where checkpoints and logs go; an existing run goes on")
add("--minutes", type=float, default=0, help="stop after this time, 0 for never")
add("--decisions", type=float, default=0, help="stop after this many decisions in total, 0 for never")
kept = parser.add_argument_group("kept for the next start, where they can be changed")
add = kept.add_argument
add("--threads", type=int, default=4, help="for the environments")
add("--rest", type=float, default=0, help="part of the time in which the graphics chip does nothing for this training")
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
add("--samples", type=int, nargs=6, default=[0] * 6,
    help="draw outlook order plays plays_filled luck of the engine in a hand, 0 for as many as when it plays")
add("--hands", action="store_true", help="also choose among the engine's plays and discards")
add("--teacher", default="model", choices=["model", "rules"], help="how the engine decides between two rounds")
add("--judged", action="store_true", help="show the network what the engine's model thinks, which takes time")
add("--imitate", type=float, default=1.5e6, help="decisions to learn from the engine first")
add("--width", type=int, default=128)
add("--layers", type=int, default=3)
add("--blind-reward", type=float, default=0.02)
add("--win-reward", type=float, default=1.0)
add("--discount", type=float, default=0.999, help="per decision")
add("--trace", type=float, default=0.96, help="lambda of the advantage estimates")
add("--epochs", type=int, default=2)
add("--batch", type=int, default=4096)
add("--parts", type=int, default=4, help="pieces of a batch, between which the environments go on")
add("--precision", type=int, default=16, choices=[16, 32], help="bits of the numbers inside the network")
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
KEPT = [a.dest for a in kept._group_actions]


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
        self.twin = Net(args.width, args.layers)  # only a shape for other weights
        self.collected, self.parts = None, []
        kept = [self.net.state, mx.random.state]
        self.act = mx.compile(self._act, inputs=kept, outputs=[mx.random.state])
        self.slopes = {
            imitate: mx.compile(partial(self._slopes, imitate), inputs=[self.net.state])
            for imitate in (False, True)
        }
        state = [self.net.state, self.optimizer.state]
        self.apply = mx.compile(self._apply, inputs=state, outputs=state)
        self.add = mx.compile(lambda a, b: tree_map(mx.add, a, b))
        self.averaged = 0
        self.blend = mx.compile(
            lambda old, new, part: tree_map(lambda a, b: a + part * (b - a), old, new)
        )

    @property
    def size(self):
        return sum(p.size for _, p in tree_flatten(self.net.parameters()))

    def _run(self, weights, *seen):
        """The network with these weights, inside with numbers of half the size if that is wanted, which is faster."""
        kind = mx.bfloat16 if self.args.precision == 16 else mx.float32
        half = lambda x: x.astype(kind) if x.dtype == mx.float32 else x
        self.twin.update(tree_map(half, weights))
        return [x.astype(mx.float32) for x in self.twin(*(half(x) for x in seen))]

    def _act(self, tokens, kinds, counts, globals, masks):
        logits, values, wins = self._run(self.net.parameters(), tokens, kinds, counts, globals)
        logits = masked(logits, masks)
        actions = mx.random.categorical(logits)
        chosen = mx.take_along_axis(nn.log_softmax(logits), actions[:, None], axis=1)[:, 0]
        return actions, chosen, values, mx.sigmoid(wins)

    def fresh_optimizer(self):
        self.optimizer.state.update(tree_map(mx.zeros_like, self.optimizer.state))

    def _slopes(self, imitate, batch, entropy_weight, spread):
        args = self.args

        def loss(weights_of_net):
            weights = batch["weights"]
            mean = lambda x: (x * weights).sum() / weights.sum()
            seen = [batch[k] for k in ("tokens", "kinds", "counts", "globals")]
            logits, values, wins = self._run(weights_of_net, *seen)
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

        (_, numbers), slopes = mx.value_and_grad(loss)(self.net.trainable_parameters())
        return mx.stack(numbers), slopes

    def _apply(self, slopes, share):
        slopes, norm = optim.clip_grad_norm(tree_map(lambda x: x * share, slopes), 1.0)
        self.optimizer.update(self.net, slopes)
        return norm

    def learn(self, imitate, batch, rate, entropy_weight, spread, last):
        """Learns from a part of a batch. Returns the numbers of the whole batch after its last part."""
        numbers, slopes = self.slopes[imitate](batch, mx.array(entropy_weight), mx.array(spread))
        self.collected = self.add(self.collected, slopes) if self.parts else slopes
        self.parts.append(numbers)
        mx.eval(numbers, self.collected)
        if not last:
            return None
        self.optimizer.learning_rate = mx.array(rate)
        norm = self.apply(self.collected, mx.array(1 / len(self.parts)))
        # The average of few updates must not remember the random beginning.
        part = max(1 - self.args.average, 10 / (10 + self.averaged))
        self.average = self.blend(self.average, self.net.parameters(), mx.array(part))
        self.averaged += 1
        mx.eval(norm, self.net.state, self.optimizer.state, self.average)
        numbers = np.array([*np.mean([np.array(x) for x in self.parts], axis=0), norm.item()])
        self.collected, self.parts = None, []
        if not np.isfinite(numbers).all():
            raise FloatingPointError(f"the update gave {numbers}")
        return numbers

    def export(self, path):
        """Writes the averaged weights for `src/net.rs`."""
        net = Net(self.args.width, self.args.layers)
        net.update(self.average)
        net.save(path, self.args.hands, self.args.measure, self.args.judged)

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
        """All decisions once in random order, together with others of about the same length."""
        order = random.permutation(self.steps * self.count)
        counts = self.data["counts"][order]
        result, spare, shortest = [], order[:0], 0
        for length in LENGTHS:
            chosen = np.concatenate([spare, order[(counts > shortest) & (counts <= length)]])
            if shortest == 0:
                chosen = np.concatenate([chosen, order[counts == 0]])
            random.shuffle(chosen)
            # What does not fill a batch goes to the longer ones.
            full = len(chosen) if length == TOKENS else len(chosen) - len(chosen) % size
            result += [(chosen[i : min(i + size, full)], length) for i in range(0, full, size)]
            spare, shortest = chosen[full:], length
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
        self.state = dict(decisions=0, runs=0, seconds=0.0, updates=0, starts=0, rate=args.rate, best=-1.0)
        # Between two checkpoints there is only the old one for a moment.
        checkpoints = [self.folder / name for name in ("last", "old")]
        if last := next((c for c in checkpoints if (c / "state.json").exists()), None):
            self.learner.load(last)
            self.state |= json.loads((last / "state.json").read_text())
            print(f"goes on after {self.state['decisions']:,} decisions", flush=True)
        elif args.init:
            self.learner.load(Path(args.init), optimizer=False)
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
                judged=args.judged,
                model=args.teacher == "model",
                samples=args.samples,
                blind_reward=args.blind_reward,
                win_reward=args.win_reward,
            )
            | changes
        )

    def save(self, name="last"):
        """Puts a complete checkpoint in place of the one with this name."""
        new, last, old = (self.folder / name for name in ("new", name, "old"))
        remove(new)
        new.mkdir()
        self.learner.save(new)
        (new / "state.json").write_text(json.dumps(self.state))
        remove(old)
        if last.exists():
            last.rename(old)
        new.rename(last)
        remove(old)

    def follow(self, envs):
        """Takes over changes of the kept settings, which `train.sh day` and `night` make while this runs."""
        for key, value in json.loads((self.folder / "kept.json").read_text()).items():
            if getattr(self.args, key) != value:
                setattr(self.args, key, value)
                print(f"{key} is {value} now", flush=True)
        envs.set_threads(self.args.threads)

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
        """Plays complete runs with the averaged weights, always the same ones, and keeps the best network."""
        path = self.folder / "evaluated.bin"
        self.learner.export(path)
        args, start = self.args, time.time()
        options = self.options(samples=[0] * 6)
        results = []
        for first in range(0, args.evaluate_runs, 50):
            if self.stop:
                return
            count = min(50, args.evaluate_runs - first)
            results.append(environments.evaluate(path, "DEV0", 1 + first, count, args.threads, options))
        antes = np.concatenate(results)[:, 0]
        wins = float((antes == 9).mean())
        self.log(evaluated_wins=wins, evaluated_ante=antes.mean(), evaluated_seconds=time.time() - start)
        history = self.folder / "history"
        history.mkdir(exist_ok=True)
        path.replace(history / f"{self.state['decisions'] // 1000:09d}k.bin")
        # A luckier one may win against a better one; with many runs the difference is small.
        if wins > self.state["best"]:
            self.state["best"] = wins
            self.save("best")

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
        clock = saved = evaluated = time.time()
        # A restart after a crash does not get more time.
        started = float(os.environ.get("BALATRO_LEARN_STARTED", clock))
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
            total = len(queue)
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
                enough = total * (args.steps - 1 - t) // args.steps
                while queue and (len(queue) > enough or not step.done()):
                    if epoch_kl > args.most_kl and not update_imitates and not learner.parts:
                        queue = []
                        break
                    chosen, length = queue.pop()
                    done = self.progress()
                    if update_imitates:
                        rate = args.imitate_rate * (1 - 0.8 * min(state["decisions"] / args.imitate, 1))
                    else:
                        rate = state["rate"]
                    entropy = args.entropy + (args.entropy_last - args.entropy) * done
                    batch = before.batch(chosen, length, args.batch // args.parts)
                    last = len(learner.parts) == args.parts - 1 or not queue
                    began = time.time()
                    results = learner.learn(update_imitates, batch, rate, entropy, spread, last)
                    if args.rest:
                        time.sleep((time.time() - began) * args.rest / (1 - args.rest))
                    if last:
                        numbers.append(results)
                        state["updates"] += 1
                        if not update_imitates:
                            epoch_kl = 0.9 * epoch_kl + 0.1 * results[4]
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
            unit = 1 if sys.platform == "darwin" else 1024  # Linux counts in KB
            busy["memory"] = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss * unit / 2**30
            busy["metal"] = (mx.get_active_memory() + mx.get_cache_memory()) / 2**30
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
                    queue = before.batches(args.batch // args.parts, random) + queue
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
            self.follow(envs)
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


def keep(path, values):
    new = path.with_suffix(".new")
    new.write_text(json.dumps(values, default=str, indent=1))
    new.replace(path)


def main():
    args = parser.parse_args()
    args.dir.mkdir(parents=True, exist_ok=True)
    given = {a.dest for a in parser._actions if any(o in sys.argv for o in a.option_strings)}
    settings, changeable = args.dir / "settings.json", args.dir / "kept.json"
    if settings.exists():
        # What was decided at the start stays, or the checkpoint would not fit.
        old = json.loads(settings.read_text())
        changed = [k for k in FIXED if k in given and str(getattr(args, k)) != str(old[k])]
        if changed:
            sys.exit(f"{args.dir} was started with other settings: {', '.join(changed)}")
        vars(args).update(old)
    else:
        keep(settings, {k: getattr(args, k) for k in FIXED})
    if changeable.exists():
        old = json.loads(changeable.read_text())
        vars(args).update({k: v for k, v in old.items() if k not in given})
    if not 0 <= args.rest < 1:
        sys.exit("--rest is a part from 0 to less than 1")
    keep(changeable, {k: getattr(args, k) for k in KEPT})
    lock = args.dir / "pid"
    if lock.exists() and trains(lock.read_text()):
        sys.exit(f"process {lock.read_text()} already trains in {args.dir}")
    lock.write_text(str(os.getpid()))
    try:
        training = Training(args)
        print(f"{training.learner.size:,} parameters", flush=True)
        training.run()
    finally:
        lock.unlink()


def trains(pid):
    """Whether this process is a training; after a restart of the Mac its number can belong to another one."""
    found = subprocess.run(["ps", "-p", pid, "-o", "command="], capture_output=True, text=True)
    return "train.py" in found.stdout


if __name__ == "__main__":
    main()
