#!/usr/bin/env bash
# Downloads third-party dancer sprite sheets into assets/dancers/, and sample VRM models into
# assets/vrm/ (where the tests look for them).
#
# The artwork belongs to its authors and is fetched for personal use only.
# assets/ is git-ignored, so none of it ever ends up in this repository.
#
# Usage: scripts/fetch-assets.sh [destination]   (default: assets/dancers; models always go to
#                                                 assets/vrm)
#
# To also copy the stock Fruity Dance sheets from your own FL Studio install:
#   FL_STUDIO_DIR="/path/to/FL Studio" scripts/fetch-assets.sh
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dest="${1:-$repo_root/assets/dancers}"
models="$repo_root/assets/vrm"
cache="$repo_root/assets/.cache"
mkdir -p "$dest" "$models" "$cache"

download() { # url file
  curl --fail --location --silent --show-error --retry 3 \
    --user-agent "fossy-dancer-asset-fetch" --output "$2.part" "$1"
  mv -- "$2.part" "$2"
}

echo "FL Chan HD (linked from Image-Line's Fruity Dance manual, art by Uruido)"
download "https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/content/FLChan_HD.zip" \
  "$cache/FLChan_HD.zip"
unzip -o -q -j "$cache/FLChan_HD.zip" Dance_Large.png Dance_Large.txt -d "$cache"
mv -- "$cache/Dance_Large.png" "$dest/FL Chan HD.png"
mv -- "$cache/Dance_Large.txt" "$dest/FL Chan HD.txt"

# Custom sheets from github.com/LinusKay/fruity-dance, pinned to a commit so
# they cannot change under us.
linuskay_commit=2c1cd92d948d5c8b08694d57478b43839486a5bb
for sheet in SpinBird JermaDance 3dConstruction; do
  echo "$sheet (github.com/LinusKay/fruity-dance)"
  for ext in png txt; do
    download "https://raw.githubusercontent.com/LinusKay/fruity-dance/$linuskay_commit/$sheet/$sheet.$ext" \
      "$dest/$sheet.$ext"
  done
done

# Sample VRM models, pinned to commits and checked against their checksums.
fetch_model() { # name url sha256
  echo "$1"
  download "$2" "$cache/$1.vrm"
  if ! echo "$3  $cache/$1.vrm" | sha256sum --check --quiet; then
    echo "  The download does not match the expected checksum; skipped." >&2
    rm -f -- "$cache/$1.vrm"
    return
  fi
  mv -- "$cache/$1.vrm" "$models/$1.vrm"
}
fetch_model Seed-san \
  "https://raw.githubusercontent.com/vrm-c/vrm-specification/837f156dbce43ad69183ce1bdab549961ae1c1ee/samples/Seed-san/vrm/Seed-san.vrm" \
  624d0d554bc205bbdc33e22a68a2c3c20edebb3e573011ead8878a65e5329b23
fetch_model VRM1_Constraint_Twist_Sample \
  "https://raw.githubusercontent.com/vrm-c/vrm-specification/bc5963677d82c2b809629190c08e9e3f29abb4ba/samples/VRM1_Constraint_Twist_Sample/vrm/VRM1_Constraint_Twist_Sample.vrm" \
  12c2b97e95e700783a6a550dc0eee2d7880aeedccef9ae67bc4c5a2f0f2631a2
fetch_model AliciaSolid_vrm-0.51 \
  "https://raw.githubusercontent.com/vrm-c/UniVRM/b989972883d3f638ff112449eccfd90f55638843/Tests/Models/Alicia_vrm-0.51/AliciaSolid_vrm-0.51.vrm" \
  237bb02efadf8c13a114af91dd8e860173081457dee87017e51011c448d05dc2

if [[ -n "${FL_STUDIO_DIR:-}" ]]; then
  artwork="$FL_STUDIO_DIR/Plugins/Fruity/Generators/Fruity Dance/Artwork"
  echo "Stock Fruity Dance sheets from $artwork"
  shopt -s nullglob nocaseglob
  files=("$artwork"/*.png "$artwork"/*.txt)
  shopt -u nullglob nocaseglob
  if (( ${#files[@]} == 0 )); then
    echo "  No sprite sheets found there." >&2
  else
    cp -- "${files[@]}" "$dest/"
  fi
fi

echo
echo "Saved to $dest and $models"
echo "Run scripts/install.sh to install the plugin and copy these dancers to"
echo "${XDG_DATA_HOME:-$HOME/.local/share}/fossy-dancer/dancers"
