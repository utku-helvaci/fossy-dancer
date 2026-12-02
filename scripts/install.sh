#!/usr/bin/env bash
# Builds the plugin in release mode and installs it for the current user:
#   ~/.clap/Fruity Dancer.clap
#   ~/.vst3/Fruity Dancer.vst3
#   ~/.local/bin/fruity-dancer                  standalone app
#   ~/.local/share/fruity-dancer/dancers/       sprite sheets from assets/dancers
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

cargo xtask bundle fruity_dancer --release

bundled="$repo_root/target/bundled"
clap_dir="$HOME/.clap"
vst3_dir="$HOME/.vst3"
bin_dir="$HOME/.local/bin"
dancer_dir="${XDG_DATA_HOME:-$HOME/.local/share}/fruity-dancer/dancers"
mkdir -p "$clap_dir" "$vst3_dir" "$bin_dir" "$dancer_dir"

# Replace the previous install of these bundles only.
rm -rf -- "$clap_dir/Fruity Dancer.clap" "$vst3_dir/Fruity Dancer.vst3"
cp -r -- "$bundled/Fruity Dancer.clap" "$clap_dir/"
cp -r -- "$bundled/Fruity Dancer.vst3" "$vst3_dir/"
install -m 755 -- "$bundled/Fruity Dancer" "$bin_dir/fruity-dancer"

shopt -s nullglob
sheets=("$repo_root"/assets/dancers/*)
shopt -u nullglob
if (( ${#sheets[@]} )); then
  cp -r -- "${sheets[@]}" "$dancer_dir/"
fi

cat <<EOF
Installed:
  CLAP        $clap_dir/Fruity Dancer.clap
  VST3        $vst3_dir/Fruity Dancer.vst3
  Standalone  $bin_dir/fruity-dancer
  Dancers     $dancer_dir (${#sheets[@]} files copied)
EOF
