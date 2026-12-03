#!/usr/bin/env bash
# Installs Fossy Dancer from this folder for the current user:
#   ~/.clap/Fossy Dancer.clap
#   ~/.vst3/Fossy Dancer.vst3
#   ~/.local/bin/fossy-dancer                 the standalone app, which also shows the desktop dancer
# and creates ~/.local/share/fossy-dancer/dancers/ for sprite sheets and VRM models.
#
# Usage: ./install.sh              install, replacing an earlier install
#        ./install.sh --uninstall  remove the app and plugins again (your dancers stay)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
clap_dir="$HOME/.clap"
vst3_dir="$HOME/.vst3"
bin_dir="$HOME/.local/bin"
dancer_dir="${XDG_DATA_HOME:-$HOME/.local/share}/fossy-dancer/dancers"

# Removing before copying gives the files new inodes, so a DAW that has the old plugin loaded
# keeps working until it restarts.
rm -rf -- "$clap_dir/Fossy Dancer.clap" "$vst3_dir/Fossy Dancer.vst3" "$bin_dir/fossy-dancer"

if [[ "${1:-}" == "--uninstall" ]]; then
  echo "Removed Fossy Dancer. Your dancers are still in $dancer_dir"
  exit 0
fi

mkdir -p -- "$clap_dir" "$vst3_dir" "$bin_dir" "$dancer_dir"
cp -- "$here/Fossy Dancer.clap" "$clap_dir/"
cp -r -- "$here/Fossy Dancer.vst3" "$vst3_dir/"
install -m 755 -- "$here/fossy-dancer" "$bin_dir/fossy-dancer"

cat <<EOF
Installed:
  CLAP        $clap_dir/Fossy Dancer.clap
  VST3        $vst3_dir/Fossy Dancer.vst3
  Standalone  $bin_dir/fossy-dancer
  Dancers     $dancer_dir (put sprite sheets and .vrm models here)
EOF
if [[ ":$PATH:" != *":$bin_dir:"* ]]; then
  echo "To start the app by name, add $bin_dir to your PATH. The plugins find it either way."
fi
