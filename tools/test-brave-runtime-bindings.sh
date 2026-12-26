#!/usr/bin/env bash
# Exercise the shared Beta and Stable verification step without network access.
set -euo pipefail

export RUNNER_TEMP
RUNNER_TEMP=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/binding-test.XXXXXXXX")
trap 'rm -rf -- "$RUNNER_TEMP"' EXIT
export GITHUB_OUTPUT="$RUNNER_TEMP/status" BRAVE_TAG=v1.102.69 BRAVE_BUILD=159.1.102.69
export ARCHIVE_URL=https://example.invalid/brave.zip ARCHIVE_SHA256
ARCHIVE_SHA256=$(printf archive | sha256sum | cut -d' ' -f1)

# Stand in for network and native inputs. Leave status handling, SHA-256
# comparisons, JSON validation and GitHub outputs to the real verifier.
curl() {
  local asset=archive
  while [[ $# -gt 0 ]]; do
    case "$1" in
      https://brave-symbols.*) asset=pdb ;;
      -o) printf '%s' "$asset" > "$2"; break ;;
    esac
    shift
  done
  if [[ "$asset" == pdb ]]; then printf '%s' "$HTTP_STATUS"; fi
}
unzip() {
  printf brave > "${!#}/brave.exe"
  printf chrome > "${!#}/chrome.dll"
}
node() {
  case "$1" in
    */pe-symbols.mjs)
      echo '{"url":"https://brave-symbols.s3.brave.com/chrome.dll.pdb/0123456789ABCDEF0123456789ABCDEF1/chrome.dll.pdb"}' ;;
    */generate-native-bindings.mjs)
      if [[ "$GENERATOR_STATUS" != 0 ]]; then
        echo 'Missing required vtable: fixture' >&2
        return "$GENERATOR_STATUS"
      fi
      printf 'header' > "$5"
      printf '{"sha256":"%s","group_border":%s}' "$(sha256sum "$4" | cut -d' ' -f1)" "$BORDER" > "$6" ;;
    *) return 1 ;;
  esac
}
export -f curl unzip node

check() {
  export HTTP_STATUS="$1" GENERATOR_STATUS="$2" BORDER="$3"
  local result=0
  : > "$GITHUB_OUTPUT"
  bash tools/verify-brave-runtime-bindings.sh fixture "$RUNNER_TEMP/$4" > "$RUNNER_TEMP/log" 2>&1 || result=$?
  if [[ "$4" == error ]]; then
    [[ "$result" != 0 && ! -s "$GITHUB_OUTPUT" ]]
  else
    [[ "$result" == 0 ]] && grep -Fxq "abi_status=$4" "$GITHUB_OUTPUT"
  fi || { cat "$RUNNER_TEMP/log" "$GITHUB_OUTPUT"; exit 1; }
}

check 200 0 false compatible
grep -Fxq 'group_border=false' "$GITHUB_OUTPUT"
check 200 0 true compatible
grep -Fxq 'group_border=true' "$GITHUB_OUTPUT"
check 200 3 false abi-mismatch
grep -Fxq 'abi_component=vtable' "$GITHUB_OUTPUT"
check 403 0 false symbols-unavailable
check 404 0 false symbols-unavailable
check 500 0 false error
check 200 1 false error
check 200 0 null error
