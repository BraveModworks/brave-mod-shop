#!/usr/bin/env bash
set -euo pipefail

native_tools=$1/tools
output=$2
work=$(mktemp -d "$RUNNER_TEMP/brave-symbols.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT

fail() {
  echo "::error::$1"
  exit 1
}

report() {
  printf 'abi_status=%s\n' "$1" >> "$GITHUB_OUTPUT"
}

mkdir -p "$output"
if ! curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
  --connect-timeout 20 --max-time 240 --retry 2 --retry-max-time 60 \
  "$ARCHIVE_URL" -o "$work/brave.zip"; then
  fail 'The verified Brave archive could not be downloaded.'
fi
if ! printf '%s  %s\n' "$ARCHIVE_SHA256" "$work/brave.zip" | sha256sum --check --status; then
  fail 'The Brave archive did not match its official SHA-256.'
fi
if ! unzip -qq -j "$work/brave.zip" 'brave.exe' "$BRAVE_BUILD/chrome.dll" -d "$work" >/dev/null 2>&1; then
  fail 'The Brave archive did not contain the expected Windows x64 binaries.'
fi
rm -f -- "$work/brave.zip"

if ! pe_json=$(node "$native_tools/pe-symbols.mjs" "$work/chrome.dll" 2>"$work/pe.log"); then
  fail 'The Brave PE debug identity could not be read.'
fi
pdb_url=$(jq -er .url <<< "$pe_json")
if [[ ! "$pdb_url" =~ ^https://brave-symbols\.s3\.brave\.com/chrome\.dll\.pdb/[0-9A-F]{33,40}/chrome\.dll\.pdb$ ]]; then
  fail 'The Brave PE did not identify an official chrome.dll PDB.'
fi
if ! http_status=$(curl --silent --show-error --compressed --proto '=https' \
  --connect-timeout 20 --max-time 300 --retry 2 --retry-max-time 60 \
  --write-out '%{http_code}' "$pdb_url" -o "$work/chrome.dll.pdb"); then
  fail 'The official symbol server request failed before a PDB could be verified.'
fi
case "$http_status" in
  200) [[ -s "$work/chrome.dll.pdb" ]] || fail 'The symbol server returned an empty PDB.' ;;
  403|404) report symbols-unavailable; exit 0 ;;
  *) fail "The official symbol server returned HTTP $http_status." ;;
esac

status=0
node "$native_tools/generate-native-bindings.mjs" --auto-verify-abi \
  "$work/chrome.dll.pdb" "$work/chrome.dll" \
  "$output/native-bindings.h" "$output/native-bindings.json" > "$work/generator.log" 2>&1 || status=$?
case "$status" in
  0) ;;
  3)
    if grep -Eq '^(Missing (required|variant) symbol:)' "$work/generator.log"; then
      component=symbol
    elif grep -Eq '^(Missing required vtable:|Vtable receiver/slot mismatch:)' "$work/generator.log"; then
      component=vtable
    else
      component=layout
    fi
    printf 'abi_component=%s\n' "$component" >> "$GITHUB_OUTPUT"
    report abi-mismatch
    exit 0
    ;;
  *) fail 'The binding generator could not verify the official PE and PDB.' ;;
esac

brave_sha=$(sha256sum "$work/brave.exe" | cut -d' ' -f1)
chrome_sha=$(sha256sum "$work/chrome.dll" | cut -d' ' -f1)
if [[ ! -s "$output/native-bindings.h" ]] ||
  ! jq -e --arg sha "$chrome_sha" \
    '.sha256 == $sha and (.group_border | type == "boolean")' "$output/native-bindings.json" >/dev/null; then
  fail 'The generated bindings did not identify the verified Brave image.'
fi
jq -n --arg version "$BRAVE_BUILD" --arg tag "$BRAVE_TAG" \
  --arg archive_sha256 "$ARCHIVE_SHA256" --arg brave_sha256 "$brave_sha" \
  --arg chrome_sha256 "$chrome_sha" \
  '{version: $version, tag: $tag, archive_sha256: $archive_sha256, brave_sha256: $brave_sha256, chrome_sha256: $chrome_sha256}' \
  > "$output/browser-pins.json"
printf 'brave_sha256=%s\nchrome_sha256=%s\ngroup_border=%s\n' \
  "$brave_sha" "$chrome_sha" "$(jq -r .group_border "$output/native-bindings.json")" >> "$GITHUB_OUTPUT"
report compatible
