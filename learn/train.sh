#!/bin/bash
# Trains the network and measures it. See README.md.
set -euo pipefail

usage() {
    cat <<'TEXT'
train.sh start DIR [options]      start training in the background, or go on where DIR stopped
train.sh stop DIR                 save a checkpoint and stop
train.sh day DIR                  be gentle: 2 threads, and the graphics chip rests half of the time
train.sh night DIR                use the computer: 6 threads and no rest
train.sh log DIR                  show what is going on, until Ctrl-C
train.sh evaluate DIR [options]   play held-out seeds with the last checkpoint and with the engine
train.sh test                     compare the network in Rust with the one that is trained

`day` and `night` work while it trains and stay for the next start.
DIR keeps the program with which it was started, so its checkpoints work whatever changes here.
Options of start: python/train.py --help. Options of evaluate: strategy --help; --net for another checkpoint of DIR.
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
[ "$(uname)" = Darwin ] && library=libbalatro_learn.dylib || library=libbalatro_learn.so

build() {
    nice -n 19 cargo build --release -q -j 4 --manifest-path "$here/Cargo.toml"
}

python_environment() {
    [ -x "$venv/bin/python" ] || uv venv -q --python 3.12 "$venv"
    uv pip install -q --python "$venv/bin/python" -r "$1/requirements.txt"
}

if [ "$command" = test ]; then
    build
    python_environment "$here"
    # On NVIDIA, MLX multiplies less exactly unless told otherwise.
    MLX_ENABLE_TF32=0 exec "$venv/bin/python" "$here/python/test_model.py"
fi
[ $# -ge 1 ] || usage
mkdir -p "$1"
dir=$(cd "$1" && pwd)
shift
program="$dir/program"

running() {
    [ -f "$dir/pid" ] && ps -p "$(cat "$dir/pid")" -o command= 2>/dev/null | grep -q train.py
}

# Puts the program into DIR, where nothing changes it any more.
install_program() {
    build
    rm -rf "$program.new"
    mkdir -p "$program.new"
    cp "$CARGO_TARGET_DIR/release/$library" "$CARGO_TARGET_DIR/release/strategy" "$program.new/"
    cp -R "$here/python" "$here/requirements.txt" "$program.new/"
    rm -rf "$program.new/python/__pycache__"
    (
        cd "$here/.."
        git rev-parse HEAD
        git status --short
        git diff HEAD
    ) >"$program.new/commit.txt"
    "$here/../bridge/build.sh" "$program.new" 2>/dev/null || echo "without libbalatro.dylib for the real game" >&2
    mv "$program.new" "$program"
}

# Starts the training again when it crashes, unless it does so again and again.
supervise() {
    local crashes=0
    export BALATRO_LEARN_LIB="$program/$library" BALATRO_LEARN_STARTED
    BALATRO_LEARN_STARTED=$(date +%s)
    while :; do
        local began=$SECONDS code=0
        nice -n 19 "$venv/bin/python" -u "$program/python/train.py" --dir "$dir" "$@" || code=$?
        [ $code -ne 0 ] || return 0
        [ $((SECONDS - began)) -lt 900 ] || crashes=0
        crashes=$((crashes + 1))
        echo "$(date '+%F %T') crash $crashes with code $code"
        [ $crashes -lt 5 ] || return 1
        sleep $((crashes * 10))
    done
}

case $command in
start)
    if running; then
        echo "already training in $dir" >&2
        exit 1
    fi
    [ -d "$program" ] || install_program
    python_environment "$program"
    touch "$dir/output.txt"
    lines=$(wc -l <"$dir/output.txt")
    # caffeinate keeps the Mac awake as long as the training runs.
    awake=$(command -v caffeinate >/dev/null && echo "caffeinate -i" || true)
    nohup $awake bash "$here/train.sh" supervise "$dir" "$@" >>"$dir/output.txt" 2>&1 </dev/null &
    for _ in $(seq 60); do
        sleep 1
        new=$(tail -n +$((lines + 1)) "$dir/output.txt")
        if grep -q "parameters" <<<"$new" && running; then
            echo "training in $dir; stop with: $0 stop $dir"
            exit
        fi
        grep -q " crash " <<<"$new" && break
    done
    tail -n 5 "$dir/output.txt" >&2
    pkill -f "train.sh supervise $dir" || true
    exit 1
    ;;
supervise)
    supervise "$@"
    ;;
stop)
    # First whoever would start it again, in case it is waiting for that.
    running || { pkill -f "train.sh supervise $dir" || true; echo "nothing trains in $dir" >&2; exit 1; }
    pid=$(cat "$dir/pid")
    kill -TERM "$pid"
    while kill -0 "$pid" 2>/dev/null; do sleep 1; done
    tail -n 1 "$dir/output.txt"
    ;;
day | night)
    [ $command = day ] && threads=2 rest=0.5 || { threads=6 rest=0; }
    [ -f "$dir/kept.json" ] || { echo "no training in $dir" >&2; exit 1; }
    sed -E "s/(\"threads\": )[0-9.]+/\1$threads/; s/(\"rest\": )[0-9.]+/\1$rest/" "$dir/kept.json" >"$dir/kept.new"
    mv "$dir/kept.new" "$dir/kept.json"
    echo "$threads threads, rest $rest, from the next update on"
    ;;
log)
    exec tail -n 20 -F "$dir/output.txt"
    ;;
evaluate)
    nice -n 19 "$program/strategy" --net "$dir/last/net.bin" "$@"
    ;;
*)
    usage
    ;;
esac
