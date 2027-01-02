#!/usr/bin/env bash
# Packs the bundles that `cargo xtask bundle` built into a release archive in dist/:
#   linux    fossy-dancer-<version>-linux-x86_64.tar.gz
#   windows  fossy-dancer-<version>-windows-x86_64.zip
#   macos    fossy-dancer-<version>-macos-universal.zip   (after `cargo xtask bundle-universal`)
#   windows-installer  fossy-dancer-<version>-windows-x86_64-setup.exe, from the Windows archive
#                      in dist/, with NSIS's makensis (which runs on Linux too)
#
# Usage: scripts/package.sh linux|windows|macos|windows-installer
set -euo pipefail

platform="${1:?usage: scripts/package.sh linux|windows|macos|windows-installer}"
name="Fossy Dancer"

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
target_dir="${CARGO_TARGET_DIR:-$repo_root/target}"
bundled="$target_dir/bundled"

if [[ "$platform" == windows-installer ]]; then
  package="fossy-dancer-$version-windows-x86_64"
  unpacked="$target_dir/package/installer"
  rm -rf -- "$unpacked"
  mkdir -p -- "$unpacked"
  unzip -q "dist/$package.zip" -d "$unpacked"
  # makensis starts from the script's folder, so it needs the whole path.
  makensis -V2 -INPUTCHARSET UTF8 -DVERSION="$version" -DSOURCE="$(realpath -- "$unpacked/$package")" \
    -DOUTFILE="$repo_root/dist/$package-setup.exe" packaging/windows/installer.nsi
  echo "dist/$package-setup.exe"
  exit 0
fi

case "$platform" in
  linux) package="fossy-dancer-$version-linux-x86_64" ;;
  windows) package="fossy-dancer-$version-windows-x86_64" ;;
  macos) package="fossy-dancer-$version-macos-universal" ;;
  *)
    echo "error: unknown platform '$platform' (linux, windows or macos)" >&2
    exit 2
    ;;
esac

stage_root="$target_dir/package"
stage="$stage_root/$package"
rm -rf -- "$stage"
mkdir -p -- "$stage" dist
cp -- README.md LICENSE "$stage/"

# target/bundled can hold bundles for several platforms, so copy only this platform's files.
case "$platform" in
  linux)
    cp -- "$bundled/$name.clap" "$stage/"
    mkdir -p -- "$stage/$name.vst3/Contents/x86_64-linux"
    cp -- "$bundled/$name.vst3/Contents/x86_64-linux/$name.so" "$stage/$name.vst3/Contents/x86_64-linux/"
    install -m 755 -- "$bundled/$name" "$stage/fossy-dancer"
    install -m 755 -- packaging/linux/install.sh "$stage/install.sh"
    archive="dist/$package.tar.gz"
    rm -f -- "$archive"
    tar -C "$stage_root" -czf "$archive" "$package"
    ;;
  windows)
    # The VST3 plugin carries a copy of the app, so it can show the desktop dancer.
    mkdir -p -- "$stage/$name.vst3/Contents/x86_64-win" "$stage/$name.vst3/Contents/Resources"
    cp -- "$bundled/$name.exe" "$bundled/$name.clap" "$stage/"
    cp -- "$bundled/$name.vst3/Contents/x86_64-win/$name.vst3" "$stage/$name.vst3/Contents/x86_64-win/"
    cp -- "$bundled/$name.exe" "$stage/$name.vst3/Contents/Resources/"
    archive="dist/$package.zip"
    rm -f -- "$archive"
    if command -v zip >/dev/null; then
      (cd "$stage_root" && zip -qr "$repo_root/$archive" "$package")
    else
      (cd "$stage_root" && 7z a -tzip -bso0 -bsp0 "$repo_root/$archive" "$package")
    fi
    ;;
  macos)
    cp -R -- "$bundled/$name.app" "$bundled/$name.clap" "$bundled/$name.vst3" "$stage/"
    # Without a developer certificate, sign ad hoc, so the bundles at least hold together.
    for bundle in "$stage/$name.app" "$stage/$name.clap" "$stage/$name.vst3"; do
      codesign --force --deep --sign - "$bundle"
    done
    archive="dist/$package.zip"
    rm -f -- "$archive"
    ditto -c -k --keepParent "$stage" "$archive"
    ;;
esac

echo "Wrote $archive"
