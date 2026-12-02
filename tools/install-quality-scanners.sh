#!/usr/bin/env bash
set -euo pipefail

# Linux x64 CI only. SHA-256 values are pinned to upstream release assets.
# Verify before unpacking; install only the intended executable.
dest=${1:?provide a dedicated scanner directory}
mkdir -p "$dest"
fetch() {
  local url=$1 digest=$2 archive=$3 member=$4 exe=$5
  curl --fail --silent --show-error --location --retry 3 --proto '=https' --proto-redir '=https' "$url" -o "$dest/$archive"
  printf '%s  %s\n' "$digest" "$dest/$archive" | sha256sum --check --strict
  tar -xOzf "$dest/$archive" "$member" > "$dest/$exe"
  chmod 0755 "$dest/$exe"
  rm -- "$dest/$archive"
}

fetch 'https://github.com/EmbarkStudios/cargo-deny/releases/download/0.22.1/cargo-deny-0.22.1-x86_64-unknown-linux-musl.tar.gz' \
  13f7e825e9cb811c2f8de63f29b0f45851dfb53004029f0f2501af524728364d \
  cargo-deny.tar.gz cargo-deny-0.22.1-x86_64-unknown-linux-musl/cargo-deny cargo-deny
fetch 'https://github.com/gitleaks/gitleaks/releases/download/v8.30.1/gitleaks_8.30.1_linux_x64.tar.gz' \
  551f6fc83ea457d62a0d98237cbad105af8d557003051f41f3e7ca7b3f2470eb \
  gitleaks.tar.gz gitleaks gitleaks
fetch 'https://github.com/anchore/syft/releases/download/v1.57.2/syft_1.57.2_linux_amd64.tar.gz' \
  ad92bd3ec1b94a3df01d4d0aec199afa9c42b72e86da436ff5f837914d32706b \
  syft.tar.gz syft syft

if [[ -n ${GITHUB_PATH:-} ]]; then
  printf '%s\n' "$dest" >> "$GITHUB_PATH"
fi
"$dest/cargo-deny" --version
"$dest/gitleaks" version
"$dest/syft" version
