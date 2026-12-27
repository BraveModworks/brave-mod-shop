#!/usr/bin/env bash
# Builds the manager's Linux x64 packages: deb, rpm, AppImage and an Arch PKGBUILD.
#
# Run from any folder after `npm ci` in apps/manager:
#   scripts/package-linux.sh [stable|beta] [output folder] [runtime folder]
# The runtime folder is the `manager-assets` that tools/build-linux-runtime.sh
# writes. With it, the manager can apply mods to that Brave build right away.
# Without it, the manager looks for a published runtime for the installed Brave.
# Build on the oldest distribution to support: the packages need at least the
# glibc of the system that built them. CI uses Ubuntu 22.04.
#
# The output names are fixed. The manager updater and the website look for them.
set -euo pipefail

channel=${1:-stable}
app=$(cd "$(dirname "$0")/.." && pwd)
tauri=$app/src-tauri
target=${CARGO_TARGET_DIR:-$tauri/target}
overlay=$tauri/tauri.$channel.json
if [[ $channel != stable && $channel != beta ]]; then
  echo 'Usage: package-linux.sh [stable|beta] [output folder] [runtime folder]' >&2
  exit 2
fi
if [[ $(uname -sm) != 'Linux x86_64' ]]; then
  echo 'Linux packages are built on Linux x64.' >&2
  exit 1
fi

version=$(node -p '
  const read = (file) => JSON.parse(require("fs").readFileSync(file, "utf8"));
  read(process.argv[1]).version ?? read(process.argv[2]).version
' "$overlay" "$tauri/tauri.conf.json")
number='(0|[1-9][0-9]*)'
pattern="^$number\.$number\.$number\$"
[[ $channel == beta ]] && pattern="^$number\.$number\.$number-beta\.$number\$"
if [[ ! $version =~ $pattern ]]; then
  echo "Version $version doesn't match the $channel channel." >&2
  exit 1
fi
out=${2:-$target/release/linux/$version}

unset BMS_REGULAR_RUNTIME_ASSETS BMS_REGULAR_RUNTIME_REVISION
if [[ -n ${3:-} ]]; then
  runtime=$(realpath "$3")
  pinned=$(node -p '
    const { version, build_id, adapter_sha256 } = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"));
    if (!version || !/^[0-9a-f]{40}$/.test(build_id)) throw new Error("Invalid runtime manifest");
    adapter_sha256
  ' "$runtime/runtime-linux.json")
  sha256sum --check --quiet <<<"$pinned  $runtime/brave-modworks-adapter.so"
  export BMS_REGULAR_RUNTIME_ASSETS=$runtime
fi

bundles=$target/release/bundle
# Only this build's packages may be picked up below.
rm -rf "$bundles/deb" "$bundles/rpm" "$bundles/appimage"
(cd "$app" && npm run tauri -- build --ci --bundles deb,rpm,appimage \
  --config "$overlay" --config "$tauri/tauri.linux-package.json" \
  --features regular-profile-dev -- --locked)

one() {
  local found=("$bundles/$1"/*."$2")
  if [[ ${#found[@]} -ne 1 || ! -s ${found[0]} ]]; then
    echo "Expected exactly one .$2 package." >&2
    exit 1
  fi
  printf '%s' "${found[0]}"
}
mkdir -p "$out"
install -m 644 "$(one deb deb)" "$out/BraveModworks-amd64.deb"
install -m 644 "$(one rpm rpm)" "$out/BraveModworks-x86_64.rpm"
install -m 755 "$(one appimage AppImage)" "$out/BraveModworks-x86_64.AppImage"

limit=$((192 * 1024 * 1024))
if (($(stat -c %s "$out/BraveModworks-x86_64.AppImage") > limit)); then
  echo 'The AppImage is over the 192 MiB the updater accepts.' >&2
  exit 1
fi

digest=$(sha256sum "$out/BraveModworks-amd64.deb" | cut -d' ' -f1)
# pacman versions can't contain a hyphen.
sed -e "s/@PKGVER@/${version//-/_}/" -e "s/@VERSION@/$version/" -e "s/@SHA256@/$digest/" \
  "$app/packaging/arch/PKGBUILD.in" >"$out/PKGBUILD"
(cd "$out" && sha256sum BraveModworks-* PKGBUILD >SHA256SUMS-linux.txt)
echo "$out"
