#!/usr/bin/env bash
# Builds the plugin in release mode and installs it for the current user:
#   ~/.clap/Fossy Dancer.clap
#   ~/.vst3/Fossy Dancer.vst3
#   ~/.local/bin/fossy-dancer                  standalone app
#   ~/.local/share/fossy-dancer/dancers/       sprite sheets from assets/dancers, VRM models
#                                              from assets/vrm, and MMD models and motions
#                                              (their folders) from assets/mmd
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

cargo xtask bundle fossy_dancer --release

bundled="$repo_root/target/bundled"
clap_dir="$HOME/.clap"
vst3_dir="$HOME/.vst3"
bin_dir="$HOME/.local/bin"
dancer_dir="${XDG_DATA_HOME:-$HOME/.local/share}/fossy-dancer/dancers"
mkdir -p "$clap_dir" "$vst3_dir" "$bin_dir" "$dancer_dir"

# Replace the previous install of these bundles only.
rm -rf -- "$clap_dir/Fossy Dancer.clap" "$vst3_dir/Fossy Dancer.vst3"
cp -r -- "$bundled/Fossy Dancer.clap" "$clap_dir/"
cp -r -- "$bundled/Fossy Dancer.vst3" "$vst3_dir/"
install -m 755 -- "$bundled/Fossy Dancer" "$bin_dir/fossy-dancer"

shopt -s nullglob
sheets=("$repo_root"/assets/dancers/* "$repo_root"/assets/vrm/*.vrm "$repo_root"/assets/mmd/*)
shopt -u nullglob
if (( ${#sheets[@]} )); then
  cp -r -- "${sheets[@]}" "$dancer_dir/"
fi

cat <<EOF
Installed:
  CLAP        $clap_dir/Fossy Dancer.clap
  VST3        $vst3_dir/Fossy Dancer.vst3
  Standalone  $bin_dir/fossy-dancer
  Dancers     $dancer_dir (${#sheets[@]} files copied)
EOF
