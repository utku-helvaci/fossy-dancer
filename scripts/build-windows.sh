#!/usr/bin/env bash
# Cross-compiles Fossy Dancer for 64-bit Windows and packs it into
#   dist/fossy-dancer-<version>-windows-x86_64.zip
# which holds:
#   Fossy Dancer.exe    the standalone app, which also runs the desktop dancer
#   Fossy Dancer.clap   the CLAP plugin
#   Fossy Dancer.vst3   the VST3 plugin, with a copy of the app inside (Contents/Resources) so
#                       the plugin can show the desktop dancer
#   README.md, LICENSE
#
# Needs the Rust target and the MinGW-w64 cross compiler:
#   rustup target add x86_64-pc-windows-gnu
#   Arch: sudo pacman -S mingw-w64-gcc      Debian/Ubuntu: sudo apt install gcc-mingw-w64-x86-64
set -euo pipefail

target=x86_64-pc-windows-gnu
name="Fossy Dancer"

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

if ! command -v x86_64-w64-mingw32-gcc >/dev/null; then
  echo "error: the MinGW-w64 cross compiler (x86_64-w64-mingw32-gcc) is missing." >&2
  echo "Install mingw-w64-gcc (Arch) or gcc-mingw-w64-x86-64 (Debian/Ubuntu)." >&2
  exit 1
fi
if command -v rustup >/dev/null && ! rustup target list --installed | grep -qx "$target"; then
  echo "error: the Rust target is missing. Run: rustup target add $target" >&2
  exit 1
fi

cargo xtask bundle fossy_dancer --release --target "$target"

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
target_dir="${CARGO_TARGET_DIR:-$repo_root/target}"
bundled="$target_dir/bundled"
package="fossy-dancer-$version-windows-x86_64"
stage="$target_dir/windows/$package"

# target/bundled also holds the Linux bundles, so copy only the Windows files.
rm -rf -- "$stage"
mkdir -p -- "$stage/$name.vst3/Contents/x86_64-win" "$stage/$name.vst3/Contents/Resources"
cp -- "$bundled/$name.exe" "$stage/"
cp -- "$bundled/$name.clap" "$stage/"
cp -- "$bundled/$name.vst3/Contents/x86_64-win/$name.vst3" "$stage/$name.vst3/Contents/x86_64-win/"
cp -- "$bundled/$name.exe" "$stage/$name.vst3/Contents/Resources/"
cp -- README.md LICENSE "$stage/"

mkdir -p dist
rm -f -- "dist/$package.zip"
(cd "$stage/.." && zip -qr "$repo_root/dist/$package.zip" "$package")
echo "Wrote dist/$package.zip"
