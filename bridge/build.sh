#!/bin/bash
# Builds libbalatro.dylib for Apple silicon and Intel and puts it into a folder: build.sh FOLDER
set -euo pipefail
[ $# -eq 1 ] || { echo "build.sh FOLDER" >&2; exit 2; }
folder=$1
cd "$(dirname "$0")"
export PATH="$PATH:$HOME/.cargo/bin" MACOSX_DEPLOYMENT_TARGET=11.0
# No paths of this computer in the library.
export RUSTFLAGS="--remap-path-prefix=$HOME=/home --remap-path-prefix=$(cd .. && pwd)=/balatro"
target="${CARGO_TARGET_DIR:-$PWD/../target}"
libraries=()
for cpu in aarch64 x86_64; do
    nice -n 19 cargo build --release -q -j 4 --lib --target "$cpu-apple-darwin"
    libraries+=("$target/$cpu-apple-darwin/release/libbalatro.dylib")
done
mkdir -p "$folder"
# A new file, because a library that is in use must not change.
lipo -create "${libraries[@]}" -output "$folder/libbalatro.new"
strip -x "$folder/libbalatro.new"
install_name_tool -id "@rpath/libbalatro.dylib" "$folder/libbalatro.new"
codesign --force --sign - "$folder/libbalatro.new"
mv "$folder/libbalatro.new" "$folder/libbalatro.dylib"
