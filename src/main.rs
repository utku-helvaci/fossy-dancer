// Release builds on Windows are GUI programs, so no console window opens next to them.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use fossy_dancer::{app, FossyDancer};
use nih_plug::prelude::*;

/// Runs the plugin as a standalone app. With the JACK backend it follows JACK transport; see
/// `--help` for the audio and MIDI options. Started with `--desktop-helper`, it is instead the
/// window of the desktop dancer, run by the plugin.
fn main() {
    let mut args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some(app::HELPER_FLAG) {
        std::process::exit(app::run_desktop_helper(&args[2..]));
    }

    #[cfg(windows)]
    attach_console();
    if let Some(index) = args.iter().position(|arg| arg == "--desktop") {
        args.remove(index);
        app::show_on_desktop_at_start();
    }
    if args.iter().skip(1).any(|arg| arg == "--help" || arg == "-h") {
        println!("{}\n", app::options_help());
    }
    // nih-plug draws the window at 100% unless told otherwise.
    #[cfg(not(target_os = "macos"))]
    if !args.iter().any(|arg| arg.starts_with("--dpi-scale")) {
        if let Some(scale) = app::system_scale() {
            args.push(format!("--dpi-scale={scale}"));
        }
    }
    // Windows' sound cards ask for more at once than nih-plug can give, which ends its audio
    // thread. So the app only opens one when it has something to hear or play.
    #[cfg(windows)]
    if !app::uses_sound(&args) {
        args.push("--backend=dummy".to_owned());
    }
    if let Ok(executable) = std::env::current_exe() {
        app::set_standalone_executable(executable);
    }
    if let Err(panic) = std::panic::catch_unwind(|| nih_export_standalone_with_args::<FossyDancer, _>(args)) {
        app::tell_failure(panic.as_ref());
        std::process::exit(1);
    }
}

/// Shows `--help` and log output in the console the app was started from, if any. A GUI
/// program has no console of its own.
#[cfg(windows)]
fn attach_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    // SAFETY: AttachConsole has no preconditions; it fails harmlessly without a parent console.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}
