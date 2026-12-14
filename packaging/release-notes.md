Fossy Dancer is a character that dances in time with your DAW: a CLAP and VST3 plugin plus a standalone app. It plays sprite sheets in the Fruity Dance format and 3D VRM and MMD models, dances imported MMD, VRM, BVH and FBX motions, hears the beat in audio, shows the chords it hears, and can dance right on your desktop, on its own or on a podium under spotlights in the chords' colors. Not affiliated with or endorsed by Image-Line.

| System | Download |
|---|---|
| Windows 10 and 11 (64-bit) | `fossy-dancer-{version}-windows-x86_64-setup.exe` (installer), or `fossy-dancer-{version}-windows-x86_64.zip` |
| macOS 11 and later (Apple silicon and Intel) | `fossy-dancer-{version}-macos-universal.zip` |
| Linux (x86_64, glibc 2.35 or newer: Ubuntu 22.04, Debian 12, Fedora 36 and later) | `fossy-dancer-{version}-linux-x86_64.tar.gz` |

The only dancer included is the built-in stick figure, and the only podium the built-in round stage. The README explains where to put sprite sheets, VRM and MMD models (`.vrm`, `.pmx`, `.pmd`), motions (`.vmd`, `.vrma`, `.bvh`, `.fbx`) and podiums (`.glb`, `.gltf`, `.vrm`, `.obj`, `.pmx`, `.pmd`).

### Windows

Run `fossy-dancer-{version}-windows-x86_64-setup.exe`. It installs the VST3 and CLAP plugins and the app, and adds an uninstaller to Windows' list of apps. The installer is not signed, so SmartScreen may warn you first: choose **More info**, then **Run anyway**.

Or, from the zip:

1. Copy the `Fossy Dancer.vst3` folder to `C:\Program Files\Common Files\VST3\`, and `Fossy Dancer.clap` to `C:\Program Files\Common Files\CLAP\`.
2. Copy `Fossy Dancer.exe`, the standalone app, to `%LOCALAPPDATA%\Programs\Fossy Dancer\`. The CLAP plugin needs it there to show the desktop dancer.
3. The files are not signed, so SmartScreen may warn you when you first start the app. Choose **More info**, then **Run anyway**.

### macOS

1. Move `Fossy Dancer.app` to **Applications**, `Fossy Dancer.clap` to `~/Library/Audio/Plug-Ins/CLAP/` and `Fossy Dancer.vst3` to `~/Library/Audio/Plug-Ins/VST3/`.
2. The files are not notarized by Apple, so macOS refuses to open them at first. Allow them once in Terminal:
   ```sh
   xattr -dr com.apple.quarantine "/Applications/Fossy Dancer.app" \
     ~/Library/Audio/Plug-Ins/CLAP/"Fossy Dancer.clap" ~/Library/Audio/Plug-Ins/VST3/"Fossy Dancer.vst3"
   ```
3. Dancers go in `~/Library/Application Support/Fossy Dancer/dancers/`.

### Linux

```sh
tar xzf fossy-dancer-{version}-linux-x86_64.tar.gz
fossy-dancer-{version}-linux-x86_64/install.sh
```

This installs the plugins to `~/.clap` and `~/.vst3` and the app to `~/.local/bin/fossy-dancer`. Run `install.sh --uninstall` to remove them. Arch users can also build a package with `packaging/arch/PKGBUILD`.

`SHA256SUMS.txt` lists the checksums of the downloads.
