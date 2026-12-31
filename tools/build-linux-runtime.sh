#!/usr/bin/env bash
# Builds the Linux runtime for one exact Brave build and stages it for the
# manager and for a runtime release.
#
#   tools/build-linux-runtime.sh <native repository> <brave program> \
#     <Brave symbol file> <output folder>
#
# The symbol file is `brave.sym` from the symbols Brave publishes with each
# release. Embed the result with
#   BMS_REGULAR_RUNTIME_ASSETS=<output folder>/manager-assets
set -euo pipefail

if [[ $# -ne 4 ]]; then
  sed -n '5,6s/^# *//p' "$0" >&2
  exit 2
fi
shop=$(cd "$(dirname "$0")/.." && pwd)
native=$(realpath "$1") brave=$(realpath "$2") symbols=$(realpath "$3")
mkdir -p "$4"
out=$(realpath "$4")
for folder in bindings manager-assets release-assets; do
  # Only this build's files may end up in the runtime.
  rm -rf "${out:?}/$folder"
  mkdir "$out/$folder"
done

node "$native/tools/generate-linux-bindings.mjs" "$brave" "$symbols" \
  "$out/bindings/native-bindings.h" "$out/bindings/bindings.json" &
bindings=$!
(cd "$shop" && cargo build --locked --release -p bms-native-layout --features regular-profile-preview)
wait "$bindings"

adapter=$out/manager-assets/brave-modworks-adapter.so
"$native/tools/build-linux-adapter.sh" "$out/bindings/native-bindings.h" \
  "$shop/native/layout-abi" "${CARGO_TARGET_DIR:-$shop/target}/release/libbms_native_layout.a" \
  "$adapter"

# The name the manager reads from an installed Brave, for the same program.
probe=$(cd "$shop" && cargo run --locked --release -q -p bms-compatibility -- "$brave")
version=$(sed -n 's/^brave=//p' <<<"$probe")
build_id=$(sed -n 's/^build_id=//p' <<<"$probe")
if [[ $build_id != "$(jq -r .buildId "$out/bindings/bindings.json")" ]]; then
  echo 'The bindings belong to another Brave build.' >&2
  exit 1
fi
jq -n --arg version "$version" --arg build_id "$build_id" \
  --arg adapter_sha256 "$(sha256sum "$adapter" | cut -d' ' -f1)" \
  '{$version, $build_id, $adapter_sha256}' >"$out/manager-assets/runtime-linux.json"

install -m 644 "$out/manager-assets/runtime-linux.json" "$out/release-assets/runtime-linux.json"
install -m 644 "$adapter" "$out/release-assets/runtime-linux-adapter.so"
cat "$out/release-assets/runtime-linux.json"
