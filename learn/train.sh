#!/bin/bash
# Trains the network and measures it. See README.md.
set -euo pipefail

usage() {
    cat <<'TEXT'
train.sh start DIR [options]      start training in the background, or go on where DIR stopped
train.sh stop DIR                 save a checkpoint and stop
train.sh log DIR                  show what is going on, until Ctrl-C
train.sh evaluate DIR [options]   play held-out seeds with the last checkpoint and with the engine
train.sh test                     compare the network in Rust with the one that is trained

Options of start: python/train.py --help. Options of evaluate: strategy --help.
BALATRO_LEARN_VENV   the Python environment (~/.cache/balatro-learn/venv), made when it does not exist
CARGO_TARGET_DIR     where Rust builds
TEXT
    exit 2
}

[ $# -ge 1 ] || usage
command=$1
shift
here=$(cd "$(dirname "$0")" && pwd)
export PATH="$PATH:$HOME/.cargo/bin"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$here/../target}"
venv="${BALATRO_LEARN_VENV:-$HOME/.cache/balatro-learn/venv}"

build() {
    nice -n 19 cargo build --release -q -j 4 --manifest-path "$here/Cargo.toml"
}

python_environment() {
    [ -x "$venv/bin/python" ] || uv venv -q --python 3.12 "$venv"
    uv pip install -q --python "$venv/bin/python" -r "$here/requirements.txt"
}

running() {
    [ -f "$dir/pid" ] && kill -0 "$(cat "$dir/pid")" 2>/dev/null
}

if [ "$command" = test ]; then
    build
    python_environment
    exec "$venv/bin/python" "$here/python/test_model.py"
fi
[ $# -ge 1 ] || usage
dir=$1
shift

case $command in
start)
    if running; then
        echo "already training in $dir" >&2
        exit 1
    fi
    build
    python_environment
    mkdir -p "$dir"
    touch "$dir/output.txt"
    lines=$(wc -l <"$dir/output.txt")
    # caffeinate keeps the Mac awake as long as the training runs.
    awake=$(command -v caffeinate >/dev/null && echo "caffeinate -i" || true)
    nohup $awake nice -n 19 "$venv/bin/python" -u "$here/python/train.py" --dir "$dir" "$@" \
        >>"$dir/output.txt" 2>&1 </dev/null &
    for _ in $(seq 60); do
        sleep 1
        if tail -n +$((lines + 1)) "$dir/output.txt" | grep -q parameters && running; then
            echo "training in $dir; stop with: $0 stop $dir"
            exit
        fi
        kill -0 $! 2>/dev/null || break
    done
    tail -5 "$dir/output.txt" >&2
    exit 1
    ;;
stop)
    running || { echo "nothing trains in $dir" >&2; exit 1; }
    pid=$(cat "$dir/pid")
    kill -TERM "$pid"
    while kill -0 "$pid" 2>/dev/null; do sleep 1; done
    tail -1 "$dir/output.txt"
    ;;
log)
    exec tail -n 20 -F "$dir/output.txt"
    ;;
evaluate)
    build
    hands=$(grep -q '"hands": true' "$dir/settings.json" && echo --hands || true)
    nice -n 19 "$CARGO_TARGET_DIR/release/strategy" --net "$dir/last/net.bin" $hands \
        --measure "$(sed -n 's/.*"measure": \([0-9]*\).*/\1/p' "$dir/settings.json")" "$@"
    ;;
*)
    usage
    ;;
esac
