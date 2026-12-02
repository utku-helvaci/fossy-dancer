# Fossy Dancer

A character that dances in time with your DAW. It is a Linux plugin (CLAP and VST3, plus a
standalone app) built with [nih-plug](https://github.com/robbert-vdh/nih-plug). It plays sprite
sheets in the same format as FL Studio's Fruity Dance, so existing Fruity Dance dancers work
unchanged.

Audio and MIDI pass straight through, so you can drop it anywhere in a chain.

This repository contains no third-party artwork. It ships one original stick-figure dancer that
is drawn in code. Other dancers are downloaded by a script into the git-ignored `assets/`
folder (see [Dancers](#dancers)).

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

## Building

You need Rust (stable, 1.80 or newer) and the X11, OpenGL, ALSA and JACK development files.

- Arch: `sudo pacman -S --needed base-devel alsa-lib libx11 libxcb libxcursor libxkbcommon mesa pipewire-jack`
- Debian/Ubuntu: `sudo apt install libasound2-dev libgl-dev libjack-dev libx11-xcb-dev libxcb1-dev libxcb-dri2-0-dev libxcb-icccm4-dev libxcursor-dev libxkbcommon-dev libxcb-shape0-dev libxcb-xfixes0-dev`

```sh
cargo xtask bundle fossy_dancer --release   # bundles end up in target/bundled/
scripts/fetch-assets.sh                       # optional: download dancers into assets/dancers/
scripts/install.sh                            # build, then install for the current user
```

`install.sh` puts the CLAP plugin in `~/.clap`, the VST3 plugin in `~/.vst3` and the standalone
app in `~/.local/bin/fossy-dancer`. It also copies `assets/dancers/` to
`~/.local/share/fossy-dancer/dancers/`.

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
given with `--tempo`.

## Dancers

Fossy Dancer looks for sprite sheets in these places, in this order:

1. The folders listed in `$FOSSY_DANCER_PATH`, separated by `:`.
2. `~/.local/share/fossy-dancer/dancers/` (`$XDG_DATA_HOME/fossy-dancer/dancers/`).
3. `/usr/local/share/fossy-dancer/dancers/` and `/usr/share/fossy-dancer/dancers/`, or
   `fossy-dancer/dancers/` in each folder of `$XDG_DATA_DIRS`. These are shared by all users.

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

### What `fetch-assets.sh` downloads

| Dancer | Source | Rights |
|---|---|---|
| FL Chan HD | `FLChan_HD.zip`, linked from Image-Line's Fruity Dance manual. Art by Uruido. | © Image-Line |
| SpinBird, JermaDance, 3dConstruction | [LinusKay/fruity-dance](https://github.com/LinusKay/fruity-dance), pinned to a commit | No license stated |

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
- **A dancer is missing.** Check that the image and the text file are in one of the dancer
  folders, then press **Rescan**. Problems with a sheet show up as a message under the controls.

## License

Fossy Dancer is free software under the GNU General Public License, version 3 or (at your
option) any later version. See [LICENSE](LICENSE). The GPLv3 also covers the VST3 bindings
that nih-plug uses.

The license covers this repository only. Dancer artwork downloaded by
`scripts/fetch-assets.sh` belongs to its authors and is not covered by it.
