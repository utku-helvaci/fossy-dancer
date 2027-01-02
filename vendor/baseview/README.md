# baseview, as Fossy Dancer uses it

A copy of [baseview](https://github.com/RustAudio/baseview), the library that opens the plugin's
window. It is licensed under MIT or Apache-2.0, at your choice. `Cargo.toml` in the root of this
repository makes nih-plug and egui-baseview use this copy.

It is commit `9a0b42c`, the one nih-plug asks for, with these later changes from upstream:

- [#215](https://github.com/RustAudio/baseview/pull/215) and
  [#209](https://github.com/RustAudio/baseview/pull/209), for Linux: closing a window frees its
  OpenGL context, and waits until the window is gone. Without them, NVIDIA's driver leaves the
  plugin's window empty after it has been opened a few times.
- [#194](https://github.com/RustAudio/baseview/pull/194), for Linux: the right modifier keys.
- [#198](https://github.com/RustAudio/baseview/pull/198) and
  [#204](https://github.com/RustAudio/baseview/pull/204), for macOS: closing a window frees its
  OpenGL view, and a view outside a window does not crash.

One change is not from upstream: closing a window on Linux waits at most three seconds (in
`src/x11/window.rs`).

Newer versions of baseview need a newer nih-plug. They also keep every key pressed in the plugin's
window on Windows from the host ([#212](https://github.com/RustAudio/baseview/pull/212)), so its
space bar would no longer play the song.
