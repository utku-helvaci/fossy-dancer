#!/usr/bin/env bash
# Downloads third-party dancer sprite sheets into assets/dancers/.
#
# The artwork belongs to its authors and is fetched for personal use only.
# assets/ is git-ignored, so none of it ever ends up in this repository.
#
# Usage: scripts/fetch-assets.sh [destination]   (default: assets/dancers)
#
# To also copy the stock Fruity Dance sheets from your own FL Studio install:
#   FL_STUDIO_DIR="/path/to/FL Studio" scripts/fetch-assets.sh
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dest="${1:-$repo_root/assets/dancers}"
cache="$repo_root/assets/.cache"
mkdir -p "$dest" "$cache"

download() { # url file
  curl --fail --location --silent --show-error --retry 3 \
    --user-agent "fruity-dancer-asset-fetch" --output "$2.part" "$1"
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
echo "Saved to $dest"
echo "Run scripts/install.sh to install the plugin and copy these dancers to"
echo "${XDG_DATA_HOME:-$HOME/.local/share}/fruity-dancer/dancers"
