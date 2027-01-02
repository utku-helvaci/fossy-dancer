# Fossy Dancer

A character that dances in time with your DAW. It is a plugin for Linux, Windows and macOS (CLAP
and VST3, plus a standalone app) built with [nih-plug](https://github.com/robbert-vdh/nih-plug). It
plays sprite sheets in the same format as FL Studio's Fruity Dance, so existing Fruity Dance
dancers work unchanged, and 3D models: VRM avatars and MikuMikuDance (MMD) models. 3D dancers can
also dance motions from files: MMD and VRM animations, and BVH and FBX motion capture. The dancer
can also leave the plugin window and dance right on your desktop, on its own or on a podium
under spotlights in the colors of the chords it hears.

<p align="center">
  <img src="docs/dancing.gif" width="176" alt="The built-in stick figure dancing: Bounce, Sway, Raise the roof and Kick">
</p>

Audio and MIDI pass straight through, so you can drop it anywhere in a chain.

This repository contains no third-party artwork. It ships one original stick-figure dancer that
is drawn in code, and one original podium, built in Blender by `scripts/make-podium.py`. Other
dancers and models are downloaded by a script into the git-ignored `assets/` folder (see
[Dancers](#dancers)).

Not affiliated with or endorsed by Image-Line. FL Studio and Fruity Dance are their trademarks.

## Features

- Dances in sync with the host's tempo and song position. While the transport is stopped it
  plays the first row (the idle animation), keeps dancing at the last tempo, or freezes. Notes
  played live, from a MIDI keyboard for example, make it dance then too.
- Hears the beat: without a playing transport, it finds the tempo and the beats in the audio
  coming in and dances to them. See [Hearing the beat](#hearing-the-beat).
- Notes select moves: the base note (C4 by default) plays the first move, the next semitone the
  second move, and so on. The Move parameter can also be automated.
- Listens to the MIDI channels and the audio channels you choose. See
  [Choosing what it listens to](#choosing-what-it-listens-to).
- Shows the harmony: a chord wheel for each chord heard, stacked with the ones before, a
  spectrogram of the notes with each chord boxed in its color, and four spotlights in the colors
  of the last four chords, in the order they came. Their beams sweep with the beat and follow
  the dancer's hands and feet. You choose the colors, and turn the chord wheels any way you like
  with the mouse. See [Seeing the harmony](#seeing-the-harmony).
- Podiums: the dancer can stand on a podium, in the plugin window or on the desktop. One comes
  built in; add your own (glTF, VRM, OBJ or MMD models) or download one from a link. See
  [Podiums](#podiums).
- Or let music theory choose: the dancer finds the key and the chords and gives every chord of
  the key its own move, so the dance follows the chord progression. See
  [Following the harmony](#following-the-harmony).
- MIDI in → MIDI out pass-through. This covers notes, CCs, pitch bend, pressure, program changes
  and SysEx up to 512 bytes, and can be switched off.
- Audio in → audio out pass-through (stereo or mono), which can also be switched off.
- Fruity Dance's controls: Speed, Sync changes (switch moves only at the end of a row),
  Mirror, Blend (crossfade between frames) and Reflect (floor reflection). Size is added on top.
- Hold the mouse button down on the dancer to play its "Held" row. Drag the dancer to move it,
  and double-click it to put it back in the middle.
- Chroma-key backgrounds (green, blue or magenta), and controls you can hide, for capturing the
  window in OBS.
- 3D dancers: VRM avatars (VRM 0.x and 1.0) and MikuMikuDance models (PMX and PMD), with toon
  shading, hair and clothes that swing, and facial expressions. See [3D models](#3d-models).
- Imported moves: 3D dancers also dance motions from files, in time with the music:
  MikuMikuDance's VMD, VRM animations (VRMA), and BVH and FBX motion capture, Mixamo's
  included. See [Motions](#motions).
- A desktop dancer: the dancer in a borderless window with a transparent background, on top of
  your other windows, on its own or on a podium under the chord spotlights. See
  [Desktop dancer](#desktop-dancer).
- A short guide shows you around the first time the window opens, and the Windows installer
  walks you through installing.
- Speaks English and Turkish. See [Language](#language).
- Tells you when a new version is out. See [Update check](#update-check).

## Installing

Download the archive for your system from the
[releases page](https://github.com/utku-helvaci/fossy-dancer/releases).

**Linux** (x86_64, glibc 2.35 or newer: Ubuntu 22.04, Debian 12, Fedora 36 and later): unpack
`fossy-dancer-<version>-linux-x86_64.tar.gz` and run the `install.sh` inside. It puts the plugins
in `~/.clap` and `~/.vst3` and the standalone app in `~/.local/bin/fossy-dancer`.
`install.sh --uninstall` removes them again. On Arch you can build a package instead; see
[Arch Linux package](#arch-linux-package).

**Windows** (10 and 11, 64-bit): run `fossy-dancer-<version>-windows-x86_64-setup.exe` and follow
its steps, in English or Turkish. It installs the VST3 plugin to `C:\Program Files\Common Files\VST3\`, the CLAP plugin
to `C:\Program Files\Common Files\CLAP\` and the app to `C:\Program Files\Fossy Dancer\`, with
Start menu shortcuts, and it adds an uninstaller to Windows' list of apps. Its last pages say how
to find the plugin in your DAW and where dancers go, and it can start the app for you. Or, without
the installer, unpack `fossy-dancer-<version>-windows-x86_64.zip`, then:

1. Copy the `Fossy Dancer.vst3` folder to `C:\Program Files\Common Files\VST3\`.
2. Copy `Fossy Dancer.clap` to `C:\Program Files\Common Files\CLAP\`.
3. Copy `Fossy Dancer.exe`, the standalone app, to `%LOCALAPPDATA%\Programs\Fossy Dancer\`.
   The CLAP plugin looks for it there to show the [desktop dancer](#desktop-dancer). The VST3
   plugin brings its own copy.

The installer and the files are not signed, so SmartScreen may warn you the first time you start
them. Choose **More info**, then **Run anyway**.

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
app in `~/.local/bin/fossy-dancer`. It also copies `assets/dancers/`, the models in
`assets/vrm/` and the folders in `assets/mmd/` to `~/.local/share/fossy-dancer/dancers/`.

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

`scripts/package.sh windows-installer` then wraps that archive in
`dist/fossy-dancer-<version>-windows-x86_64-setup.exe`. It needs NSIS's `makensis`, which runs
on Linux too (`sudo apt install nsis`); the installer script is `packaging/windows/installer.nsi`.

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
`cargo test export_doodle -- --ignored`, which writes the sheet to `target/doodle.png`. To see
what the beat detection hears in a song, run
`BEAT_WAV=song.wav cargo test --release hears_a_wav_file -- --ignored --nocapture` (16-bit WAV).

Tests that need the models from `scripts/fetch-assets.sh` skip them when they are missing. To see
every move of every model in `assets/vrm/` and `assets/mmd/`, run
`cargo test --release --lib vrm_snapshots -- --ignored`, which writes one picture per model to
`target/vrm-snapshots/`. With `FOSSY_SNAPSHOT_MOTION=path/to/dance.vmd` it shows moments of that
motion instead, and with `FOSSY_SNAPSHOT_SPOTLIGHTS=1` lit by two colored spotlights. It renders
without a window, so it needs a GPU driver with EGL. The same goes for
`cargo test --release --lib chord_view_snapshot -- --ignored`, which draws the chord wheels, the
spectrogram and the spotlights for a made-up progression to `target/chord-views.png` and the wheels
seen from several sides to `target/wheel-cameras.png`, of
`cargo test --release --lib window_snapshots -- --ignored`, which draws every page of the plugin
window in every language to `target/window-*.png`, and of
`cargo test --release --lib podium_snapshot -- --ignored`, which draws the dancer on the podium
under the spotlights while Dm7, G7, C and Esus4 come in, as on the desktop and in the plugin
window, to `target/podium-stage.png`. `FOSSY_SNAPSHOT_MODEL` picks the dancer (a model file, or
`builtin`), `FOSSY_SNAPSHOT_PODIUM` the podium (a file, or `none`), and `FOSSY_SNAPSHOT_LIGHTS=0`
turns the spotlights off. To try downloading a podium, run
`FOSSY_DOWNLOAD_URL=https://… cargo test --lib downloads_a_link -- --ignored --nocapture`.

To measure how well it hears chords in audio, put songs whose chords you know in a folder, as
`NAME.wav` (16-bit) with `NAME.txt` beside it (a line per chord: its start in seconds and its
name, like `2.4 G7`), and run
`CHORD_SONGS=folder cargo test --release --lib hears_the_chords_of_songs -- --ignored --nocapture`.

The texts of the other languages are in tables like `src/language/turkish.rs`, next to the English
ones they stand for. `cargo test` lists any text that lacks its translation.

`scripts/try-app.py` uses the app the way a person would on a Windows or macOS desktop: it drags
the desktop dancer, clicks through its menu and takes pictures. The workflow **Try** runs it on
GitHub's machines, together with pluginval and clap-validator, also without OpenGL; start it by
hand under **Actions** before a release.

To check an FBX motion against the BVH it was made from (by Blender, say), run
`FOSSY_BVH=dance.bvh FOSSY_FBX=dance.fbx cargo test --lib matches_a_bvh_file -- --ignored --nocapture`.

## Using it

<p align="center">
  <img src="docs/plugin-window.png" width="880" alt="The plugin window, on the left with the built-in dancer on a podium under spotlights in front of five chord wheels, and on the right with its settings open">
</p>

The first time the window opens, a short guide walks you through the steps below, with the
controls for each; **Guide** under **Settings** brings it back.

1. Add Fossy Dancer to a track and open its window. To pick moves with notes, use a track that
   receives MIDI, or route MIDI to it.
2. Pick a dancer and a move at the top. **Settings** holds everything else.
3. Draw notes to change moves during the song: C4 (MIDI note 60) is the first move, C#4 the
   second, and so on. The move menu lists the note for each move. Some DAWs, such as FL Studio
   and Ableton Live, call MIDI note 60 "C3".

The dancer dances while the song plays. While the transport is stopped it dances to the beat it
hears in the audio, if there is one, and to notes you play to it, until two beats after the last
one ends. Otherwise it does what **When stopped** says. At normal speed, one row of 8 frames
lasts 2 beats. Speed scales that from 1/4x to 4x.

The light next to the MIDI light flashes on every beat the dancer follows: amber for the host's,
blue for a beat heard in the audio. Hover it to see the tempo.

### Hearing the beat

With **Hear the beat** on (under **Settings**, on by default), Fossy Dancer listens to its audio
input whenever the transport is not playing. It splits the audio into bands from the kick drum
to the cymbals, finds where sounds start, works out how fast they repeat over the last few
seconds, and dances on the beats it finds. It needs a few seconds of steady rhythm to lock on,
holds through short breaks, and lets go after about a second and a half of silence. Most dance
music has a tempo between 90 and 160 BPM; very fast music may be danced at half speed.

Put Fossy Dancer on a track or bus that plays audio, after the instrument if the track has one.
A MIDI track without an instrument before it has no audio to listen to.

### Choosing what it listens to

By default the dancer follows notes on all 16 MIDI channels and hears the beat and the chords in
both audio channels. Under **Settings**, **MIDI channels** has a button for each channel: click
one to stop or start listening to it, shift-click it to listen to that channel alone, press
**All** to listen to every channel again and **None** to listen to none. A channel's number
lights up when MIDI comes in on it, so you can see where your notes arrive. Notes on the other
channels still go on to the MIDI output, but they don't pick moves, make the dancer dance or
count as chords. The MIDI light at the top shows them dimmed.

**Audio channels** picks the input the beat and the chords are heard in: left and right
together, just one of them (for example when the drums come in on one side), or **None**, when the
beat should come from the host only and the chords from MIDI notes only. **Audio thru** still
passes both channels. The project saves both choices.

### Standalone

`fossy-dancer` (or `target/bundled/Fossy Dancer`) runs without a DAW. Run `fossy-dancer
--help` to see the audio and MIDI options. The app always listens for the beat in its audio
input, so route music into it (on PipeWire, connect a player's output to it in a patchbay such as
qpwgraph) and it dances along. Without a beat, with `--backend jack` it follows JACK transport
and dances to the MIDI notes it receives; on PipeWire, start it through `pw-jack`. Otherwise it
dances at the tempo given with `--tempo`. Add `--desktop` to show the dancer on the desktop right
away. The window follows your screen's scaling; on Linux and Windows, `--dpi-scale 1.5` sets it
yourself.

### Desktop dancer

![The plugin window and, beside it, the desktop dancer dancing right on the desktop wallpaper, with no window around it](docs/desktop-dancer.png)

Turn on **Show on desktop** under **Settings**, or start the standalone app with `--desktop`.
The dancer then also dances in a window of its own, with no frame and a transparent background,
in the bottom-right corner of the screen. It shows the same dancer and move as the plugin window
and keeps the same tempo.

- Drag the dancer to move it, and scroll over it to make it bigger or smaller.
- Right-click it for a menu: **Bigger**, **Smaller**, **Always on top**, **Podium**,
  **Spotlights**, **Click-through** and **Hide**. All but the first two are also under
  **Settings**.
- **Podium** stands it on the podium chosen under **Settings** (see [Podiums](#podiums)), and
  **Spotlights** lights it with the chord spotlights (see [Seeing the harmony](#seeing-the-harmony)).
  Both are off at first, so the dancer stays as it was. Clicks pass through the beams to the
  windows below.
- Clicks on the transparent parts of the window reach the windows below. With **Click-through**,
  clicks on the dancer pass through too. Turn it off under **Settings** to move the dancer
  again.
- It stays off the taskbar, and clicking it leaves the keyboard to the program you use, so your
  DAW's shortcuts keep working.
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

### Following the harmony

Turn on **Follow harmony** under **Settings**, and music theory picks the moves. Fossy Dancer
listens to the MIDI notes it receives, or to its audio input when no notes come in. It works out
the key of the music (over the last half minute or so) and the chord that is playing. Every chord
of the key gets its own move, by its step in the key:

| Chord | Role | 3D dancers | Built-in dancer |
|---|---|---|---|
| I | home | Bounce | Bounce |
| ii | | Kick | Kick |
| iii | | Sway | Sway |
| IV | moving away | Wave | Sway |
| V | tension | Raise the roof | Raise the roof |
| vi | | Clap | Sway |
| vii | | Spin | Raise the roof |

So a song that comes back to the same chords comes back to the same moves. Chords from outside
the key count as the nearest step: in C major, B♭ dances like vii. Sprite sheets give their
moves to I, IV, V, vi, ii, iii and vii in that order, skipping the first row, which sheets use
for waiting. Moves named Bounce, Sway, Kick and so on go to the steps in the table instead.

3D dancers also show how a chord feels: they look sad on minor chords and surprised on
diminished and augmented ones.

The line under the dancer menu shows what Fossy Dancer hears, for example
"C major · G7 (V7), from MIDI". Some tips:

- MIDI is the most reliable source. Send it the notes of a chord track: a pad, a piano, a
  chord clip. Block chords, strums, stabs, a bass with chords on the off-beat and a melody on
  top all work, and the sustain pedal counts. Chords broken into single notes need a few of them
  before they are clear.
- From audio, chords that sound together come through even in a full mix with drums, about half
  a second after they start. Chords picked one note at a time are often mistaken, and heavy
  distortion gets in the way.
- A chord that turns into another within a quarter of a second, like the G of a strummed G7,
  does not count as one of its own.
- With **Sync changes** on, a new chord's move starts when the current row ends: within two
  beats at normal speed.
- While it is on, notes no longer select moves directly. A move you pick by hand stays until
  the next chord change.

### Seeing the harmony

Under **Settings**, **Show** turns on three views of the chords Fossy Dancer hears: from MIDI
notes or, without them, from the audio. They work with or without **Follow harmony**; without
it, the moves stay as they are.

- **Chord wheel**: the circle of fifths, with the major chords around the outside, their
  relative minor chords inside them and the diminished chords innermost. The chord that plays is
  lit in its color and named in the middle with its roman numeral, and the key's seven chords are
  framed and numbered. Each new chord brings a wheel to the front, and the wheels before it line
  up behind it, fading away. They start at the upper left of the stage, stacking below and to the
  right; the mouse moves and turns them (see below).
- **Spectrogram**: a strip along the top of the stage with the notes from C3 to B6 over the last
  25 seconds, quiet ones dark and loud ones bright. Each chord is boxed and named in its color,
  with its notes marked across the box, and MIDI notes show as white marks.
- **Spotlights**: four lamps above the stage shine in the colors of the last four chords, left to
  right in the order the chords came, just like the spectrogram. After Dm7, G7, C and Esus4 with
  the standard colors, they are pink, orange, red and green from the left. A new chord's color
  comes in on the right lamp with a flash while the others move one lamp to the left. Lamps
  without a chord yet shine a dim white. The beams sweep over the stage in a slow figure of
  eight with the beat, wider the more the dancer moves, and each follows one of a 3D dancer's
  hands or feet. So they fall on the dancer only now and then, lighting it in their color where
  they pass. When the music stops they come together on the dancer. While they shine, the other
  stage lights dim; sprite sheets are lit with a glow in the colors of the beams near them. The
  desktop dancer has its own **Spotlights** switch.

<p align="center">
  <img src="docs/chord-wheels.png" width="880" alt="The chord wheels behind the built-in dancer, three times: at the upper left as they start, moved down and fanned out to the upper right, and turned away so they look narrower">
</p>

The chord wheels stand in a straight line, one behind the other, and you look at them through a
camera without perspective (an orthographic one): the older wheels look as large as the newest and
only peek out from behind it. In the plugin window, drag on the background beside the dancer:

| Drag with | What it does |
|---|---|
| the left button | Moves the wheels across the stage. |
| the right button | Turns the camera around the line of wheels: the older ones come out from behind the newest the way you drag, further apart the further you go, and back again. The wheels always turn along to face the camera. |
| the middle button, or Shift and the right button | Turns the wheels away from the camera, until you see them almost edge on. |

Double-click with a button to put back what it changes. A left drag that starts on the dancer
moves the dancer instead. The project saves how you look at the wheels.

**Chord colors** sets the color of each place on the wheel. A chord's relative minor shares its
color a shade darker, and the diminished chord beside them darker still, so chords that belong
together look alike. **Reset** brings back the rainbow. The project saves the colors.

### Podiums

<p align="center">
  <img src="docs/podium.png" width="600" alt="The built-in stick figure on the round podium under four spotlights in the colors of Dm7, G7, C and Esus4, pink, orange, red and green from the left, with the podium's light strips green for Esus4: on the desktop on the left, in the plugin window on the right">
</p>

Turn on **Podium** under **Settings** (next to the chord views), or **Podium** for the desktop
dancer, to stand the dancer on a podium. The podium menu next to **Podium** picks which:

- **Round stage**, built in: a dark two-tier podium with brushed metal edges and three light
  strips, which glow in the newest chord's color while the spotlights shine. It is original
  work, modeled for Fossy Dancer by `scripts/make-podium.py`, which builds it in Blender and
  saves it as `resources/podium.glb`:
  `blender --background --factory-startup --python scripts/make-podium.py -- resources/podium.glb`.
- Podiums of your own, from the podium folder: `podiums` next to the dancer folder
  (`~/.local/share/fossy-dancer/podiums` on Linux, `%APPDATA%\Fossy Dancer\podiums` on Windows,
  `~/Library/Application Support/Fossy Dancer/podiums` on macOS). **Open podium folder** opens it,
  and **Rescan** finds podiums added since. Shared ones can go in `podiums` beside the shared
  dancer folders, and `FOSSY_PODIUM_PATH` adds more folders.

A podium can be any glTF scene (`.glb`, or `.gltf` with its files beside it), a VRM model, a
Wavefront OBJ file with its MTL materials, or an MMD model (PMX or PMD, such as an MMD stage or
an お立ち台 podium), in its own folder or a subfolder. Whatever its size, it is drawn a little
narrower than the dancer is tall, and the dancer stands in the middle of its top: the highest
surface at its middle, so railings and decorations around it do not count. Materials named like light strips
("LED", "light", "glow", "neon", "strip") that glow by themselves take the chord colors too.

To download a podium, paste a link to one into the field under the podium menu and press
**Download**: a model file, or a ZIP archive with one (like Sketchfab's glTF downloads). It is
saved, or unpacked, into the podium folder and chosen right away. The request goes only to the
link you give and sends nothing beyond what every web request carries. A `.gltf` file that keeps
its data in other files needs its archive instead. Free podiums are rare: Sketchfab lists many,
each under its own license, but its downloads need an account, so download those in your browser
and unpack them into the podium folder.

### Language

Fossy Dancer speaks English and Turkish. It follows the system's language: on Linux the locale
(`LANGUAGE`, `LC_ALL`, `LC_MESSAGES` or `LANG`), on Windows the display language and on macOS the
preferred languages. If that is another language, or the system does not say, it speaks English.

To pick one yourself, choose it next to 🌐 at the bottom of **Settings** or on the first page of
the guide. The choice applies to every instance, the standalone app and the desktop dancer, and is
kept in `language.json` next to the dancer folder. What your DAW shows of Fossy Dancer, such as
the names of its parameters, stays English.

### Update check

When you open the plugin window, Fossy Dancer asks GitHub at most once a day whether a newer
version is out. If one is, a line under the settings links to its download page. The request
goes to GitHub's public API (`api.github.com`) for this project's latest release and sends
nothing beyond what every web request carries, such as your IP address. Turn it off with
**Check for updates** under **Settings**. The setting and the last answer are kept in
`updates.json` next to the dancer folder, so they apply to every instance and to the standalone
app.

## Dancers

Fossy Dancer looks for sprite sheets, 3D models and motions in these places, in this order:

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

### 3D models

Fossy Dancer also plays [VRM](https://vrm.dev/en/) avatars: `.vrm` files in version 0.x or 1.0,
like the ones VRoid Studio exports. Put the file in a dancer folder, and it shows up in the
dancer menu with "(3D)" after its name. A model needs no text file. It dances Fossy Dancer's own
moves (Bounce, Sway, Raise the roof, Kick, Clap, Spin and Wave, with Waiting as the idle
animation and Held while you hold the mouse button), and notes select them as they do a sheet's
rows.

MikuMikuDance models work the same way: `.pmx` and `.pmd` files. Copy the model's whole folder,
with its textures, into a dancer folder. Fossy Dancer finds the model's skeleton by MMD's
standard bone names (センター, 上半身, 左腕 and so on, and the leg "D" bones of models that have
them), raises its arms out of MMD's A-pose for the moves, and makes the bones that MMD's physics
moves (hair, skirts, ribbons) swing as spring bones. Its facial morphs (まばたき, 笑い, あ, お
and others) become the expressions. A folder with a PMX or PMD file in it is not searched for
sprite sheets, so the model's textures do not show up as dancers.

Models are drawn with their toon materials (MToon, including outlines, rim light and matcaps).
Spring bones make hair and clothes swing, also when you drag the desktop dancer around.
Constraints, facial expressions and blinking are supported too. Mirror, Size, Reflect and
Pixel art work as they do for sheets.

Every VRM model states its terms of use. The plugin window shows the model's title, authors and
license under the controls. MMD models come with a readme that states theirs. Follow them, for
example the model's rules on credit and commercial use.

### Motions

3D dancers can also dance motions from files: MikuMikuDance's VMD motions (the kind MMD dance
videos are made with), VRM animations (`.vrma`), and motion capture in BVH (`.bvh`) and FBX
(`.fbx`), which most animation tools, Mixamo and motion capture libraries export. Put them in a
dancer folder, next to the
models or in a folder of their own, and press **Rescan**. Each one becomes an extra move after
the built-in ones, named after its file, for every 3D dancer, VRM or MMD. Notes and the Move
parameter select them like any other move.

A motion plays in time with the music: Fossy Dancer works out the tempo the motion was made for
from how its movement repeats, and plays it faster or slower to match the song. To give it the
tempo yourself, put it in the file name, like `wavefile_131bpm.vmd`. Motions loop, follow the
song position, and stay in the middle of the stage even when the original dance walks about.

VMD motions are made for MMD's own model, so on other models the hands may not meet exactly
where they did in the original. Leg IK keeps the feet on the floor. Camera motions and motions
that only move the face are not dances, and are skipped.

BVH files name their joints and pick their axes as they please. Fossy Dancer knows the usual
skeletons: MotionBuilder and Mixamo, the CMU library's conversions, 3ds Max Biped, Poser and
Second Life, Xsens, Unreal and the like. It works out which way is up and ahead and the pose the
skeleton rests in, turns the dance to face you and puts its feet on the floor. A T-pose frame at
the start, which some conversions add, is left out. Fingers move if the file has them. Skeletons
that are not human, such as animals, are skipped.

FBX files work the same way, binary or text, from FBX 2011 (version 7) on. An FBX file may hold a
whole character; only its skeleton's animation is used, the first one that moves. The skeleton
rests where its skin was bound to it. A file without a skin keeps only the pose it was saved in,
so export motions from Blender and similar tools with the timeline on the rest pose or a T-pose:
otherwise the head and feet stay turned the way that pose turns them.

### What `fetch-assets.sh` downloads

Sprite sheets go to `assets/dancers/`, VRM models to `assets/vrm/`, and MMD models and all
motions to `assets/mmd/`, where the tests look for them.

| Dancer | Source | Rights |
|---|---|---|
| FL Chan HD | `FLChan_HD.zip`, linked from Image-Line's Fruity Dance manual. Art by Uruido. | © Image-Line |
| SpinBird, JermaDance, 3dConstruction | [LinusKay/fruity-dance](https://github.com/LinusKay/fruity-dance), pinned to a commit | No license stated |
| Seed-san (3D) | Sample model from [vrm-c/vrm-specification](https://github.com/vrm-c/vrm-specification), pinned to a commit | © VirtualCast, Inc., [VRM Public License 1.0](https://vrm.dev/licenses/1.0/), credit required |
| VRM1 Constraint Twist Sample (3D) | Sample model from [vrm-c/vrm-specification](https://github.com/vrm-c/vrm-specification), pinned to a commit | © pixiv Inc., [VRM Public License 1.0](https://vrm.dev/licenses/1.0/) |
| AliciaSolid (3D) | Test model from [vrm-c/UniVRM](https://github.com/vrm-c/UniVRM), pinned to a commit | © DWANGO Co., Ltd., [Alicia Solid terms of use](https://3d.nicovideo.jp/alicia/rule.html) |
| Gene (MMD model) and two of its motions | The light version from [mmdagent-ex/gene](https://github.com/mmdagent-ex/gene), pinned to a commit | CG-CA Gene © 2023 by Nagoya Institute of Technology, Moonshot R&D Goal 1 Avatar Symbiotic Society, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/); the design is for academic and personal non-commercial use |
| Miku Ver.2 (MMD model) | The model that comes with MikuMikuDance, from three.js's r160 examples | By Animasa; Hatsune Miku © Crypton Future Media, [piapro guidelines](https://piapro.net/en_for_creators.html) |
| WAVEFILE (VMD dance) | From three.js's r160 examples. Motion by hino, song by ラマーズP | Free to modify and redistribute; commercial use needs the author's consent |
| three-vrm test (VRMA) | Test animation from [pixiv/three-vrm](https://github.com/pixiv/three-vrm), pinned to a commit | © pixiv Inc., MIT |
| Pirouette (BVH dance) | From three.js's r160 examples, converted from the [CMU Graphics Lab Motion Capture Database](http://mocap.cs.cmu.edu/) (subject 5, modern dance) | Free for research and commercial use. CMU asks for this credit: "The data used in this project was obtained from mocap.cs.cmu.edu. The database was created with funding from NSF EIA-0196217." |
| Samba Dancing (FBX dance) | From three.js's r160 examples, a character and dance made with [Mixamo](https://www.mixamo.com/) | © Adobe. Mixamo's terms allow using it in your own projects, not passing the file on |
| Salsa and Charleston (BVH dances) | The [CMU Graphics Lab Motion Capture Database](http://mocap.cs.cmu.edu/), subjects 60 and 93, in Bruce Hahne's BVH conversion, from [sfd158/cmu-mocap](https://github.com/sfd158/cmu-mocap) pinned to a commit | No restrictions on use, from CMU or the converter; CMU asks for the same credit |

If you own FL Studio, `FL_STUDIO_DIR="/path/to/FL Studio" scripts/fetch-assets.sh` also copies
its stock Fruity Dance sheets.

All of these belong to their authors. They are downloaded for personal use and are git-ignored,
so they never end up in this repository. Do not redistribute them, for example by putting them
in release archives.

## Troubleshooting

- **The standalone app hears nothing.** With JACK, its audio inputs are not connected
  automatically. Connect a player's output to them in a patchbay such as qpwgraph or Helvum, or
  start it with `--connect-jack-inputs`.
- **The standalone app hears nothing on Windows.** There it only hears JACK so far: nih-plug's
  support for Windows' own sound and MIDI devices stops at the first sound. Use the plugin in a
  DAW to dance to music; without anything to hear, the app dances at the tempo given with
  `--tempo`.
- **The standalone app stops reacting to audio and MIDI on PipeWire.** nih-plug's JACK support
  stops when the buffer size changes, which PipeWire does when other apps start playing. Start the
  app with a fixed buffer size: `PIPEWIRE_QUANTUM=1024/48000 pw-jack fossy-dancer`.
- **The dancer does not dance.** It dances while the song plays, to a beat it hears in the
  audio, or while you play notes to it. With the transport stopped and neither coming in, it
  waits, unless **When stopped** is set to **Keep dancing**. Notes only count on the
  **MIDI channels** it listens to: if the MIDI light flashes dimmed, they come in on another
  channel. Also check the move menu: **Waiting** is the idle animation of the built-in and 3D
  dancers, and projects saved with version 0.3.0 or older start on it.
- **Ardour does not list Fossy Dancer after an update.** Ardour leaves out plugins that changed
  since it last scanned them. Open **Window > Plugin Manager** and press **Discover New/Updated**.
- **The dancer is slightly ahead of the music in REAPER.** REAPER processes FX ahead of playback
  (anticipative FX processing), so the plugin sees song positions before you hear them. Turn
  anticipative processing off for the dancer's track, or record-arm the track with monitoring
  on.
- **A dancer is missing.** Check that the image and the text file (or the `.vrm` file) are in one
  of the dancer folders, then press **Rescan**. Problems with a sheet or model show up as a
  message under the controls.
- **A podium is missing, or the dancer floats above it.** Podiums go in the podium folder, not
  the dancer folder; press **Rescan** after adding one. The dancer stands on the highest surface
  at the podium's middle: a podium with something in its middle, like a pole, needs that taken
  out.
- **The desktop dancer has a black background.** The window manager does not composite windows.
  On X11, start a compositor (picom, for example) or turn compositing on in your desktop's
  settings.
- **"Fossy Dancer could not open its window", or the plugin's window stays empty.** The graphics
  driver has no OpenGL 3.2. Install the latest driver from the graphics card's maker. Remote
  desktops and virtual machines often have none.
- **"Could not find the Fossy Dancer app".** The plugin needs the standalone app to show the
  desktop dancer. Install it as described in [Desktop dancer](#desktop-dancer), or set
  `FOSSY_DANCER_BIN` to its path.

## License

Fossy Dancer is free software under the GNU General Public License, version 3 or (at your
option) any later version. See [LICENSE](LICENSE). The GPLv3 also covers the VST3 bindings
that nih-plug uses.

The license covers this repository only, including the built-in podium. Dancer artwork and models
downloaded by `scripts/fetch-assets.sh` belong to their authors and are not covered by it, and
neither are podiums you download.
