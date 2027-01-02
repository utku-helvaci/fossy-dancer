//! The plugin's side of the desktop dancer: finding and starting the helper process, feeding it
//! and picking up what it reports. Nothing here runs on the audio thread.

use super::{DesktopSettings, Report, Update, HELPER_FLAG, PROTOCOL};
use crate::chord_view::ChordHistory;
use crate::language::{self, tr};
use crate::params::DancerParams;
use crate::shared::SharedState;
use crate::stage::ViewSettings;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How often the helper hears from the plugin.
const UPDATE_INTERVAL: Duration = Duration::from_millis(16);
/// How long the helper gets to quit by itself before it is killed.
const QUIT_TIMEOUT: Duration = Duration::from_millis(1500);

/// Set when running as the standalone app, which is its own helper.
static STANDALONE_EXECUTABLE: OnceLock<PathBuf> = OnceLock::new();

/// Tells the plugin code that it runs inside the standalone app at `executable`.
pub fn set_standalone_executable(executable: PathBuf) {
    let _ = STANDALONE_EXECUTABLE.set(executable);
}

/// Whether the plugin code runs inside the standalone app rather than in a host.
pub fn standalone() -> bool {
    STANDALONE_EXECUTABLE.get().is_some()
}

pub struct DesktopDancer {
    params: Arc<DancerParams>,
    shared: Arc<SharedState>,
    running: Mutex<Option<Running>>,
    status: Arc<Mutex<Option<String>>>,
}

struct Running {
    child: Child,
    stop: Arc<AtomicBool>,
    writer: Option<JoinHandle<()>>,
    reader: Option<JoinHandle<()>>,
    /// Set when the helper reports that the user closed it.
    closed: Arc<AtomicBool>,
}

impl DesktopDancer {
    pub fn new(params: Arc<DancerParams>, shared: Arc<SharedState>) -> Self {
        Self {
            params,
            shared,
            running: Mutex::new(None),
            status: Arc::new(Mutex::new(None)),
        }
    }

    /// A problem with the desktop dancer, for the editor.
    pub fn status(&self) -> Option<String> {
        self.status.lock().ok().and_then(|status| status.clone())
    }

    fn set_status(&self, status: Option<String>) {
        if let Ok(mut current) = self.status.lock() {
            *current = status;
        }
    }

    /// Starts or stops the helper to match the settings. Cheap when nothing changes, so the
    /// editor calls it every frame.
    pub fn sync(&self) {
        let Ok(mut running) = self.running.try_lock() else {
            return;
        };
        let wanted = self.params.desktop_settings().shown;

        if let Some(current) = running.as_mut() {
            if matches!(current.child.try_wait(), Ok(Some(_)) | Err(_)) {
                let current = running.take().expect("checked above");
                let closed_by_user = current.closed.load(Ordering::Relaxed);
                current.stop();
                if !closed_by_user && wanted {
                    // Do not restart a helper that keeps failing.
                    self.set_shown(false);
                    self.set_status(Some(tr!("The desktop dancer stopped unexpectedly.").to_owned()));
                }
                return;
            }
        }

        match (wanted, running.is_some()) {
            (true, false) => match self.start() {
                Ok(started) => {
                    self.set_status(None);
                    *running = Some(started);
                }
                Err(err) => {
                    self.set_shown(false);
                    self.set_status(Some(err));
                }
            },
            (false, true) => {
                if let Some(current) = running.take() {
                    current.stop();
                }
            }
            _ => {}
        }
    }

    /// Closes the desktop dancer, if it is open, without changing the settings.
    pub fn stop(&self) {
        if let Ok(mut running) = self.running.lock() {
            if let Some(current) = running.take() {
                current.stop();
            }
        }
    }

    fn set_shown(&self, shown: bool) {
        if let Ok(mut settings) = self.params.desktop.write() {
            settings.shown = shown;
        }
    }

    fn start(&self) -> Result<Running, String> {
        let executable = helper_executable()?;
        let settings = self.params.desktop_settings();
        let mut command = Command::new(&executable);
        command
            .arg(HELPER_FLAG)
            .arg(PROTOCOL.to_string())
            .arg(format!("--size={}x{}", settings.size.0, settings.size.1));
        if let Some((x, y)) = settings.position {
            command.arg(format!("--position={x},{y}"));
        }
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        }
        let mut child = command
            .spawn()
            .map_err(|err| tr!("Could not start the desktop dancer ({file}): {err}", file = executable.display(), err))?;

        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let stop = Arc::new(AtomicBool::new(false));
        let closed = Arc::new(AtomicBool::new(false));

        let writer = {
            let (params, shared, stop) = (self.params.clone(), self.shared.clone(), stop.clone());
            std::thread::Builder::new()
                .name(String::from("fossy-dancer-desktop-writer"))
                .spawn(move || feed(stdin, &params, &shared, &stop))
                .map_err(|err| err.to_string())?
        };
        let reader = {
            let (params, status, closed) = (self.params.clone(), self.status.clone(), closed.clone());
            std::thread::Builder::new()
                .name(String::from("fossy-dancer-desktop-reader"))
                .spawn(move || {
                    for line in BufReader::new(stdout).lines() {
                        let Ok(line) = line else {
                            break;
                        };
                        if let Ok(report) = serde_json::from_str::<Report>(&line) {
                            apply_report(report, &params, &status, &closed);
                        }
                    }
                })
                .map_err(|err| err.to_string())?
        };

        Ok(Running {
            child,
            stop,
            writer: Some(writer),
            reader: Some(reader),
            closed,
        })
    }
}

impl Drop for DesktopDancer {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Running {
    /// Asks the helper to quit by closing its input, and kills it if it does not.
    fn stop(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(writer) = self.writer.take() {
            writer.thread().unpark();
            let _ = writer.join();
        }
        let deadline = Instant::now() + QUIT_TIMEOUT;
        while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// Sends the helper the current state until told to stop or the helper goes away. Dropping
/// `stdin` at the end tells the helper to quit.
fn feed(mut stdin: ChildStdin, params: &DancerParams, shared: &SharedState, stop: &AtomicBool) {
    // The chords heard, for the spotlights: kept here, as the editor may be closed.
    let mut history = ChordHistory::default();
    while !stop.load(Ordering::Relaxed) {
        let settings = params.desktop_settings();
        let now = Instant::now();
        shared.desktop_lights.store(settings.spotlights, Ordering::Relaxed);
        let mut view = ViewSettings::from_params(params, shared);
        if settings.podium {
            view.podium = Some(params.selected_podium());
        }
        if settings.spotlights {
            history.update(shared.harmony(), now);
            view.lights = Some(history.lights(&params.chord_colors(), now));
        } else {
            history.clear();
        }
        let update = Update {
            view,
            transport: shared.snapshot().into(),
            always_on_top: settings.always_on_top,
            click_through: settings.click_through,
            language: Some(language::current()),
        };
        let Ok(mut line) = serde_json::to_vec(&update) else {
            break;
        };
        line.push(b'\n');
        if stdin.write_all(&line).and_then(|()| stdin.flush()).is_err() {
            break;
        }
        std::thread::park_timeout(UPDATE_INTERVAL);
    }
    shared.desktop_lights.store(false, Ordering::Relaxed);
}

fn apply_report(report: Report, params: &DancerParams, status: &Mutex<Option<String>>, closed: &AtomicBool) {
    let update = |change: &dyn Fn(&mut DesktopSettings)| {
        if let Ok(mut settings) = params.desktop.write() {
            change(&mut settings);
        }
    };
    match report {
        Report::Moved { x, y } => update(&|settings| settings.position = Some((x, y))),
        Report::Resized { width, height } => update(&|settings| settings.size = (width, height)),
        Report::AlwaysOnTop(on) => update(&|settings| settings.always_on_top = on),
        Report::ClickThrough(on) => update(&|settings| settings.click_through = on),
        Report::Podium(on) => update(&|settings| settings.podium = on),
        Report::Spotlights(on) => update(&|settings| settings.spotlights = on),
        Report::Closed => {
            closed.store(true, Ordering::Relaxed);
            update(&|settings| settings.shown = false);
        }
        Report::Status(text) => {
            if let Ok(mut status) = status.lock() {
                *status = (!text.is_empty()).then(|| tr!("Desktop dancer: {text}", text));
            }
        }
    }
}

/// Finds the program that shows the desktop dancer: the standalone app.
fn helper_executable() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("FOSSY_DANCER_BIN").filter(|path| !path.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    if let Some(path) = STANDALONE_EXECUTABLE.get() {
        return Ok(path.clone());
    }

    let own = own_library_path();
    let names: &[&str] = if cfg!(windows) {
        &["Fossy Dancer.exe", "fossy-dancer.exe"]
    } else if cfg!(target_os = "macos") {
        // Inside a macOS bundle the plugin's own binary is called "Fossy Dancer".
        &["fossy-dancer"]
    } else {
        &["fossy-dancer", "Fossy Dancer"]
    };
    let mut dirs = Vec::new();
    if let Some(dir) = own.as_deref().and_then(Path::parent) {
        dirs.push(dir.to_path_buf());
        // Inside a VST3 bundle, next to the binary's folder.
        dirs.push(dir.join("..").join("Resources"));
    }
    // Where the Windows installer puts the app, and where the README suggests putting it.
    #[cfg(windows)]
    {
        for variable in ["ProgramW6432", "ProgramFiles"] {
            if let Some(root) = std::env::var_os(variable) {
                dirs.push(PathBuf::from(root).join("Fossy Dancer"));
            }
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join("Programs").join("Fossy Dancer"));
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&paths));
    }
    #[cfg(target_os = "macos")]
    dirs.extend(["/usr/local/bin", "/opt/homebrew/bin"].map(PathBuf::from));
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join(".local/bin"));
        }
        dirs.extend(["/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    }

    #[allow(unused_mut)]
    let mut candidates: Vec<PathBuf> = Vec::new();
    // The app as installed on macOS.
    #[cfg(target_os = "macos")]
    {
        let app = Path::new("Fossy Dancer.app/Contents/MacOS/Fossy Dancer");
        candidates.push(Path::new("/Applications").join(app));
        if let Some(home) = std::env::var_os("HOME") {
            candidates.push(PathBuf::from(home).join("Applications").join(app));
        }
    }
    candidates.extend(dirs.iter().flat_map(|dir| names.iter().map(move |name| dir.join(name))));

    let own = own.and_then(|path| path.canonicalize().ok());
    candidates
        .into_iter()
        .filter(|path| path.is_file())
        .find(|path| own.is_none() || path.canonicalize().ok() != own)
        .ok_or_else(|| {
            tr!(
                "Could not find the Fossy Dancer app, which shows the desktop dancer. Install it as \
                 the README describes, or set FOSSY_DANCER_BIN to its location."
            )
            .to_owned()
        })
}

/// The file this code was loaded from: the plugin library, or the standalone app.
#[cfg(unix)]
fn own_library_path() -> Option<PathBuf> {
    use std::ffi::CStr;
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: `dladdr` only reads the address and fills in `info`. `dli_fname` points to a
    // string owned by the dynamic linker that lives as long as the library stays loaded.
    unsafe {
        let mut info: libc::Dl_info = std::mem::zeroed();
        if libc::dladdr(own_library_path as *const libc::c_void, &mut info) == 0 || info.dli_fname.is_null() {
            return None;
        }
        let path = CStr::from_ptr(info.dli_fname);
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(path.to_bytes())))
    }
}

#[cfg(windows)]
fn own_library_path() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
        GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    };
    // SAFETY: looks up the module that contains this function without changing its reference
    // count, then copies its file name into a buffer of the length given.
    unsafe {
        let mut module = std::ptr::null_mut();
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if GetModuleHandleExW(flags, own_library_path as *const u16, &mut module) == 0 {
            return None;
        }
        let mut buffer = vec![0u16; 32768];
        let length = GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) as usize;
        (length > 0 && length < buffer.len())
            .then(|| PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length])))
    }
}

#[cfg(not(any(unix, windows)))]
fn own_library_path() -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_update_the_saved_settings() {
        let params = DancerParams::new(Arc::new(SharedState::default()));
        let status = Mutex::new(None);
        let closed = AtomicBool::new(false);
        if let Ok(mut settings) = params.desktop.write() {
            settings.shown = true;
        }

        apply_report(Report::Moved { x: 10, y: -20 }, &params, &status, &closed);
        apply_report(Report::Resized { width: 200, height: 300 }, &params, &status, &closed);
        apply_report(Report::ClickThrough(true), &params, &status, &closed);
        apply_report(Report::Status(String::from("broken")), &params, &status, &closed);
        let settings = params.desktop_settings();
        assert_eq!(settings.position, Some((10, -20)));
        assert_eq!(settings.size, (200, 300));
        assert!(settings.click_through && settings.shown);
        assert_eq!(status.lock().unwrap().as_deref(), Some("Desktop dancer: broken"));

        apply_report(Report::Closed, &params, &status, &closed);
        assert!(!params.desktop_settings().shown);
        assert!(closed.load(Ordering::Relaxed));
    }

    #[test]
    fn finds_this_library() {
        let path = own_library_path();
        if cfg!(any(unix, windows)) {
            assert!(path.is_some_and(|path| path.exists()));
        }
    }
}
