# Fossy Dancer

A character that dances in time with your DAW. It is a plugin for Linux, Windows and macOS (CLAP
and VST3, plus a standalone app) built with [nih-plug](https://github.com/robbert-vdh/nih-plug). It
plays sprite sheets in the same format as FL Studio's Fruity Dance, so existing Fruity Dance
dancers work unchanged, and 3D avatars in the VRM format. The dancer can also leave the plugin
window and dance right on your desktop.

Audio and MIDI pass straight through, so you can drop it anywhere in a chain.

This repository contains no third-party artwork. It ships one original stick-figure dancer that
is drawn in code. Other dancers and models are downloaded by a script into the git-ignored
`assets/` folder (see [Dancers](#dancers)).

Not affiliated with or endorsed by Image-Line. FL Studio and Fruity Dance are their trademarks.

## Features

- Dances in sync with the host's tempo and song position. While the transport is stopped it
  plays the first row (the idle animation), keeps dancing at the last tempo, or freezes.
- Notes select moves: the base note (C4 by default) plays the first move, the next semitone the
  second move, and so on. The Move parameter can also be automated.
- MIDI in → MIDI out pass-through. This covers notes, CCs, pitch bend, pressure, program changes
  and SysEx up to 512 bytes, and can be switched off.
- Audio in → audio out pass-through (stereo or mono), which can also be switched off.
- Fruity Dance's controls: Speed, Sync changes (switch moves only at the end of a row),
  Mirror, Blend (crossfade between frames) and Reflect (floor reflection). Size is added on top.
- Hold the mouse button down on the stage to play the dancer's "Held" row. Drag to move the
  dancer, and double-click to put it back in the middle.
- Chroma-key backgrounds (green, blue or magenta), and controls you can hide, for capturing the
  window in OBS.
- 3D dancers: VRM avatars (VRM 0.x and 1.0) with toon shading, hair and clothes that swing, and
  facial expressions. See [3D models](#3d-models-vrm).
- A desktop dancer: the dancer in a borderless window with a transparent background, on top of
  your other windows. See [Desktop dancer](#desktop-dancer).

## Installing

Download the archive for your system from the
[releases page](https://github.com/utku-helvaci/fossy-dancer/releases).

**Linux** (x86_64, glibc 2.35 or newer: Ubuntu 22.04, Debian 12, Fedora 36 and later): unpack
`fossy-dancer-<version>-linux-x86_64.tar.gz` and run the `install.sh` inside. It puts the plugins
in `~/.clap` and `~/.vst3` and the standalone app in `~/.local/bin/fossy-dancer`.
`install.sh --uninstall` removes them again. On Arch you can build a package instead; see
[Arch Linux package](#arch-linux-package).

**Windows** (10 and 11, 64-bit): unpack `fossy-dancer-<version>-windows-x86_64.zip`, then:

1. Copy the `Fossy Dancer.vst3` folder to `C:\Program Files\Common Files\VST3\`.
2. Copy `Fossy Dancer.clap` to `C:\Program Files\Common Files\CLAP\`.
3. Copy `Fossy Dancer.exe`, the standalone app, to `%LOCALAPPDATA%\Programs\Fossy Dancer\`.
   The CLAP plugin looks for it there to show the [desktop dancer](#desktop-dancer). The VST3
   plugin brings its own copy.

The files are not signed, so SmartScreen may warn you the first time you start the app. Choose
**More info**, then **Run anyway**.

**macOS** (11 and later, Apple silicon and Intel): unpack
`fossy-dancer-<version>-macos-universal.zip`, then:

1. Move `Fossy Dancer.app` to **Applications**. The plugins look for it there to show the
   desktop dancer.
2. Move `Fossy Dancer.clap` to `~/Library/Audio/Plug-Ins/CLAP/` and `Fossy Dancer.vst3` to
   `~/Library/Audio/Plug-Ins/VST3/`.
3. The files are not notarized by Apple, so macOS refuses to open them at first. Allow them once
   in Terminal:

   ```sh
   xattr -dr com.apple.quarantine "/Applications/Fossy Dancer.app" \
     ~/Library/Audio/Plug-Ins/CLAP/"Fossy Dancer.clap" ~/Library/Audio/Plug-Ins/VST3/"Fossy Dancer.vst3"
   ```

The archives contain only the built-in dancer. See [Dancers](#dancers) for where to put others.

## Building

On Linux you need Rust (stable, 1.81 or newer) and the X11, OpenGL, ALSA and JACK development
files.

- Arch: `sudo pacman -S --needed base-devel alsa-lib libx11 libxcb libxcursor libxkbcommon mesa pipewire-jack`
- Debian/Ubuntu: `sudo apt install libasound2-dev libgl-dev libjack-dev libx11-xcb-dev libxcb1-dev libxcb-dri2-0-dev libxcb-icccm4-dev libxcursor-dev libxkbcommon-dev libxcb-shape0-dev libxcb-xfixes0-dev`

```sh
cargo xtask bundle fossy_dancer --release   # bundles end up in target/bundled/
scripts/fetch-assets.sh                       # optional: download dancers into assets/dancers/
scripts/install.sh                            # build, then install for the current user
```

`install.sh` puts the CLAP plugin in `~/.clap`, the VST3 plugin in `~/.vst3` and the standalone
app in `~/.local/bin/fossy-dancer`. It also copies `assets/dancers/` and the models in
`assets/vrm/` to `~/.local/share/fossy-dancer/dancers/`.

The desktop dancer also loads libxkbcommon-x11, libXcursor, libXi and libEGL when it starts.
Desktops nearly always have them already.

### Windows

The Windows version is cross-compiled from Linux. You need the Rust target and the MinGW-w64
cross compiler:

```sh
rustup target add x86_64-pc-windows-gnu
sudo pacman -S mingw-w64-gcc        # Debian/Ubuntu: sudo apt install gcc-mingw-w64-x86-64
scripts/build-windows.sh
```

This writes `dist/fossy-dancer-<version>-windows-x86_64.zip`, which installs as described in
[Installing](#installing). On Windows itself, install Rust and run
`cargo xtask bundle fossy_dancer --release`, then `bash scripts/package.sh windows` to pack the
same archive.

### macOS

Building for macOS needs a Mac with Rust and the Xcode command line tools
(`xcode-select --install`):

```sh
rustup target add x86_64-apple-darwin aarch64-apple-darwin
cargo xtask bundle-universal fossy_dancer --release   # one build for Apple silicon and Intel
scripts/package.sh macos                              # dist/fossy-dancer-<version>-macos-universal.zip
```

### Releases

`.github/workflows/build.yml` builds and tests every push on Linux, Windows and macOS. To make a
release, set the version in `Cargo.toml` (and `pkgver` in the PKGBUILD), commit, and push a tag
named after it:

```sh
git tag v0.2.0 && git push origin v0.2.0
```

The workflow then packs the Linux, Windows and macOS archives and attaches them to a draft
release with the notes from `packaging/release-notes.md`. Look it over on GitHub and publish
it.

### Arch Linux package

`packaging/arch/PKGBUILD` builds a package from this checkout, including uncommitted changes:

```sh
cd packaging/arch
makepkg -si
```

The package puts the plugins in `/usr/lib/clap` and `/usr/lib/vst3`, and the standalone app in
`/usr/bin/fossy-dancer`. It contains no dancers: keep them in
`~/.local/share/fossy-dancer/dancers/`, or in `/usr/share/fossy-dancer/dancers/` for every user.
If you used `scripts/install.sh` before, delete the copies it made in `~/.clap`, `~/.vst3` and
`~/.local/bin`, or your DAW will list the plugin twice.

### Tests

Run the tests with `cargo test`. To see every frame of the built-in dancer, run
`cargo test export_doodle -- --ignored`, which writes the sheet to `target/doodle.png`.

Tests that need the models from `scripts/fetch-assets.sh` skip them when they are missing. To see
every move of every model in `assets/vrm/`, run
`cargo test --release --lib vrm_snapshots -- --ignored`, which writes one picture per model to
`target/vrm-snapshots/`. It renders without a window, so it needs a GPU driver with EGL.

## Using it

1. Add Fossy Dancer to a track and open its window. To pick moves with notes, use a track that
   receives MIDI, or route MIDI to it.
2. Pick a dancer and a move at the top. **Settings** holds everything else.
3. Draw notes to change moves during the song: C4 (MIDI note 60) is the first move, C#4 the
   second, and so on. The move menu lists the note for each move. Some DAWs, such as FL Studio
   and Ableton Live, call MIDI note 60 "C3".

At normal speed, one row of 8 frames lasts 2 beats. Speed scales that from 1/4x to 4x.

### Standalone

`fossy-dancer` (or `target/bundled/Fossy Dancer`) runs without a DAW. Run `fossy-dancer
--help` to see the audio and MIDI options. With `--backend jack` it takes MIDI from JACK and
follows JACK transport. On PipeWire, start it through `pw-jack`. Otherwise it dances at the tempo
given with `--tempo`. Add `--desktop` to show the dancer on the desktop right away.

### Desktop dancer

Turn on **Show on desktop** under **Settings**, or start the standalone app with `--desktop`.
The dancer then also dances in a window of its own, with no frame and a transparent background,
in the bottom-right corner of the screen. It shows the same dancer and move as the plugin window
and keeps the same tempo.

- Drag the dancer to move it, and scroll over it to make it bigger or smaller.
- Right-click it for a menu: **Bigger**, **Smaller**, **Always on top**, **Click-through** and
  **Hide**. **Always on top** and **Click-through** are also under **Settings**.
- Clicks on the transparent parts of the window reach the windows below. With **Click-through**,
  clicks on the dancer pass through too. Turn it off under **Settings** to move the dancer
  again.
- The project remembers whether the dancer is shown, where it is and how big it is.

The window is drawn by the standalone app, which the plugin starts in the background and closes
along with itself. The plugin looks for the app in its own folder, inside its VST3 bundle
(`Contents/Resources`) and on your `PATH`. On Linux it also checks `~/.local/bin`,
`/usr/local/bin` and `/usr/bin`, on Windows `%LOCALAPPDATA%\Programs\Fossy Dancer\`, and on macOS
`Fossy Dancer.app` in `/Applications` or `~/Applications`. To use another copy, set
`FOSSY_DANCER_BIN` to its path.

On Linux the window needs a compositor for its transparency; most desktops run one. Under
Wayland it opens through XWayland, which lets it stay on top and remember where it was. Without
XWayland it opens as a Wayland window. Wayland lets no window place itself or stay on top, so
there the dancer catches every click on its window.

## Dancers

Fossy Dancer looks for sprite sheets and VRM models in these places, in this order:

1. The folders listed in `$FOSSY_DANCER_PATH`, separated by `:` (`;` on Windows).
2. `~/.local/share/fossy-dancer/dancers/` (`$XDG_DATA_HOME/fossy-dancer/dancers/`). On Windows
   it is `%APPDATA%\Fossy Dancer\dancers\`, and on macOS
   `~/Library/Application Support/Fossy Dancer/dancers/`.
3. `/usr/local/share/fossy-dancer/dancers/` and `/usr/share/fossy-dancer/dancers/`, or
   `fossy-dancer/dancers/` in each folder of `$XDG_DATA_DIRS`. On Windows it is
   `%PROGRAMDATA%\Fossy Dancer\dancers\`, and on macOS
   `/Library/Application Support/Fossy Dancer/dancers/`. These are shared by all users.

Subfolders are searched too, up to two levels deep. The editor's **Open dancer folder** button
opens the second folder. Press **Rescan** after adding files. Projects remember a dancer by its
file name, so moving a project to another computer works as long as the file is there too.

### Format

The format is the same as Fruity Dance's:

- An image (PNG, or JPG, BMP or GIF) that is **8 cells wide**, with one row per animation. Every
  cell has the same size. Transparency is respected.
- A text file with the same name (`MyDancer.png` + `MyDancer.txt`) that lists one row name per
  line, top to bottom.
- If the last row is named `Held`, it plays while the mouse button is held down on the stage.
  Every other row is a dance move. The first row doubles as the idle animation.

Sheets without a text file still load. In that case the row count is guessed from the image's
proportions. [FruityDancitor](https://github.com/TheWilley/FruityDancitor) is a good editor for
making your own sheets, for example from GIFs.

### 3D models (VRM)

Fossy Dancer also plays [VRM](https://vrm.dev/en/) avatars: `.vrm` files in version 0.x or 1.0,
like the ones VRoid Studio exports. Put the file in a dancer folder, and it shows up in the
dancer menu with "(3D)" after its name. A model needs no text file. It dances Fossy Dancer's own
moves (Bounce, Sway, Raise the roof, Kick, Clap, Spin and Wave, with Waiting as the idle
animation and Held while you hold the mouse button), and notes select them as they do a sheet's
rows.

Models are drawn with their toon materials (MToon, including outlines, rim light and matcaps).
Spring bones make hair and clothes swing, also when you drag the desktop dancer around.
Constraints, facial expressions and blinking are supported too. Mirror, Size, Reflect and
Pixel art work as they do for sheets.

Every VRM model states its terms of use. The plugin window shows the model's title, authors and
license under the controls. Follow them, for example the model's rules on credit and commercial
use.

### What `fetch-assets.sh` downloads

Sprite sheets go to `assets/dancers/`, and VRM models to `assets/vrm/`, where the tests look for
them.

| Dancer | Source | Rights |
|---|---|---|
| FL Chan HD | `FLChan_HD.zip`, linked from Image-Line's Fruity Dance manual. Art by Uruido. | © Image-Line |
| SpinBird, JermaDance, 3dConstruction | [LinusKay/fruity-dance](https://github.com/LinusKay/fruity-dance), pinned to a commit | No license stated |
| Seed-san (3D) | Sample model from [vrm-c/vrm-specification](https://github.com/vrm-c/vrm-specification), pinned to a commit | © VirtualCast, Inc., [VRM Public License 1.0](https://vrm.dev/licenses/1.0/), credit required |
| VRM1 Constraint Twist Sample (3D) | Sample model from [vrm-c/vrm-specification](https://github.com/vrm-c/vrm-specification), pinned to a commit | © pixiv Inc., [VRM Public License 1.0](https://vrm.dev/licenses/1.0/) |
| AliciaSolid (3D) | Test model from [vrm-c/UniVRM](https://github.com/vrm-c/UniVRM), pinned to a commit | © DWANGO Co., Ltd., [Alicia Solid terms of use](https://3d.nicovideo.jp/alicia/rule.html) |

If you own FL Studio, `FL_STUDIO_DIR="/path/to/FL Studio" scripts/fetch-assets.sh` also copies
its stock Fruity Dance sheets.

All of these belong to their authors. They are downloaded for personal use and are git-ignored,
so they never end up in this repository. Do not redistribute them, for example by putting them
in release archives.

## Troubleshooting

- **The dancer is slightly ahead of the music in REAPER.** REAPER processes FX ahead of playback
  (anticipative FX processing), so the plugin sees song positions before you hear them. Turn
  anticipative processing off for the dancer's track, or record-arm the track with monitoring
  on.
- **A dancer is missing.** Check that the image and the text file (or the `.vrm` file) are in one
  of the dancer folders, then press **Rescan**. Problems with a sheet or model show up as a
  message under the controls.
- **The desktop dancer has a black background.** The window manager does not composite windows.
  On X11, start a compositor (picom, for example) or turn compositing on in your desktop's
  settings.
- **"Could not find the Fossy Dancer app".** The plugin needs the standalone app to show the
  desktop dancer. Install it as described in [Desktop dancer](#desktop-dancer), or set
  `FOSSY_DANCER_BIN` to its path.

## License

Fossy Dancer is free software under the GNU General Public License, version 3 or (at your
option) any later version. See [LICENSE](LICENSE). The GPLv3 also covers the VST3 bindings
that nih-plug uses.

The license covers this repository only. Dancer artwork and models downloaded by
`scripts/fetch-assets.sh` belong to their authors and are not covered by it.
