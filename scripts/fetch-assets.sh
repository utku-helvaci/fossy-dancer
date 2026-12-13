#!/usr/bin/env bash
# Downloads third-party dancer sprite sheets into assets/dancers/, sample VRM models into
# assets/vrm/, and sample MikuMikuDance models with MMD, VRM, BVH and FBX motions into
# assets/mmd/ (where the tests look for them).
#
# The artwork belongs to its authors and is fetched for personal use only.
# assets/ is git-ignored, so none of it ever ends up in this repository.
#
# Usage: scripts/fetch-assets.sh [destination]   (default: assets/dancers; models always go to
#                                                 assets/vrm and assets/mmd)
#
# To also copy the stock Fruity Dance sheets from your own FL Studio install:
#   FL_STUDIO_DIR="/path/to/FL Studio" scripts/fetch-assets.sh
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
dest="${1:-$repo_root/assets/dancers}"
models="$repo_root/assets/vrm"
mmd="$repo_root/assets/mmd"
cache="$repo_root/assets/.cache"
mkdir -p "$dest" "$models" "$mmd" "$cache"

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

# Sample MikuMikuDance models and motions, pinned to commits and checked against their
# checksums. Each lands at its path under assets/mmd.
fetch_file() { # path-under-assets/mmd url sha256
  local target="$mmd/$1"
  mkdir -p "$(dirname -- "$target")"
  download "$2" "$cache/mmd-file"
  if ! echo "$3  $cache/mmd-file" | sha256sum --check --quiet; then
    echo "  $1 does not match the expected checksum; skipped." >&2
    rm -f -- "$cache/mmd-file"
    return
  fi
  mv -- "$cache/mmd-file" "$target"
}

echo "Gene (MMD model, github.com/mmdagent-ex/gene)"
gene=https://raw.githubusercontent.com/mmdagent-ex/gene/c7eace43dffaccff6ad0597433ef85fa57c91e03
fetch_file Gene/Gene_light.pmx "$gene/Gene_light.pmx" 7ce1902e0c834a79db7070c50dcb6444d73d734f6725cad35ea25aa2dbeca4b3
while read -r texture sum; do
  fetch_file "Gene/light/$texture" "$gene/light/$texture" "$sum"
done <<'TEXTURES'
arm.png f0e877599fc6a95c0acfbce15298a55698651306643b66540fdb5fe03b6f10f0
bottoms.png 02d6ac23a8be586b008aba314b9f8c1d32d013f467ce1038301b78f78a5a19bc
extra.png e225077191671f9a92539f4548d90d56ebf609e7f1673879eb8f877042d61a5e
eye.png 905d0c73fb5863559947af8166324f1371b57b2bedb07fa50f7640aada9321d8
eye2.png e6e50b6fc355e5d8f4b4db4fb7d067957adb8923c9710095150121e7720528a0
eye_msk.png 294a82febd2347e71a653252a36a54f2022f00225d14f9c05314d08ca377610f
eye_red.png 640f482c8ba1db646e818538782dd9168c311ebef00b2f3dcdc078d22c4e0230
face.png d30fa6fef9d261bbc09564b374f0fb8f2220e02bace4cae09b74950afc623406
hair2.png 525530c116b784b43c96c2941841739bd90024f2581ad529ca59203b63993ca3
iraira.png b286c96debf7b1e482cd5ebab9a740560be490c284f38759c0edc291d9009390
pale.png fe28decbd5cac41f99e9789796f166a6c0e60060c07082e20721cf43718429a7
top.png 60fc47dbd91667b7e9b82bfab8ff2bdc583a2fe5ba7fa4a33351afa77324ef7f
TEXTURES
fetch_file motions/gene_01_happy.vmd "$gene/motion/01_happy.vmd" 8da8b93dfc2dba19535246126558f82238c915ff8a90b2d05dfba17a333f903e
fetch_file motions/gene_02_laugh.vmd "$gene/motion/02_laugh.vmd" 714c04a833285aacc7b75039d872fc852c6df75025296bae0a707e5bbb3e159e

echo "Miku Ver.2 (MMD model) and the WAVEFILE dance (three.js r160 examples)"
threejs=https://raw.githubusercontent.com/mrdoob/three.js/d04539a76736ff500cae883d6a38b3dd8643c548/examples/models/mmd
fetch_file miku_v2/miku_v2.pmd "$threejs/miku/miku_v2.pmd" 45a5a2fb897266a1b371b30cf53ed9435d375ddea9fce7f095bba2739b9bdae5
fetch_file miku_v2/eyeM2.bmp "$threejs/miku/eyeM2.bmp" a318f2d5bd22e3ac3a5b8cab4021fd68e25042e7730e8c04720cee68e3548565
fetch_file motions/wavefile_v2.vmd "$threejs/vmds/wavefile_v2.vmd" 9cf9264ccbefcc2c4c10175bbc66270b1de2a392a08d11bd0b3d233b6b737cbf

echo "A VRM animation (github.com/pixiv/three-vrm)"
fetch_file motions/three-vrm-test.vrma \
  "https://raw.githubusercontent.com/pixiv/three-vrm/63dd83ce7834b4b8ffaedda71c7d8e5fffa421dd/packages/three-vrm-animation/examples/models/test.vrma" \
  38d0fd12d61e896f1a970b5e358ebb41a96c8d5ee8e284496ea18f0ba1f04e7b

echo "BVH dances from the CMU Graphics Lab Motion Capture Database (mocap.cs.cmu.edu)"
fetch_file motions/pirouette.bvh \
  "https://raw.githubusercontent.com/mrdoob/three.js/d04539a76736ff500cae883d6a38b3dd8643c548/examples/models/bvh/pirouette.bvh" \
  bed46806d1c1e03d5165f9bfecadff0a57409522d5d3096b863484b5aef15eaa
cmu=https://raw.githubusercontent.com/sfd158/cmu-mocap/09a07f54f3bbb58797325f009282d0b2048a2871/data
fetch_file motions/cmu_60_01_salsa.bvh "$cmu/060/60_01.bvh" 39bd3f3b0e32b54437c0e45161a437d5719f09cb9105dfe37fb9310004ab497d
fetch_file motions/cmu_93_08_charleston.bvh "$cmu/093/93_08.bvh" be4f6dceaf98a89ac101b011593aa60e140b6a4452a2e4a8928fd297f3b04fa0

echo "An FBX dance made with Mixamo (three.js r160 examples)"
fetch_file motions/samba_dancing.fbx \
  "https://raw.githubusercontent.com/mrdoob/three.js/d04539a76736ff500cae883d6a38b3dd8643c548/examples/models/fbx/Samba%20Dancing.fbx" \
  b9003ee562c87bf03051c3a502411b0808d3513f1d74a2011f7530d9f067069f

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
echo "Saved to $dest, $models and $mmd"
echo "Run scripts/install.sh to install the plugin and copy these dancers to"
echo "${XDG_DATA_HOME:-$HOME/.local/share}/fossy-dancer/dancers"
