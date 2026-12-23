use crate::{
    api::{Control, Monitor, TrayState, View, reason},
    options::Options,
};
use std::{
    env, io,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    sync::mpsc::{Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
    System::{
        Diagnostics::ToolHelp::*, RemoteDesktop::ProcessIdToSessionId, Threading::CREATE_NO_WINDOW,
    },
    UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP},
};

fn session(process: u32) -> Option<u32> {
    let mut id = 0;
    (unsafe { ProcessIdToSessionId(process, &mut id) } != 0).then_some(id)
}

// Other people signed in to this computer can run their own Syncthing.
fn running() -> bool {
    process_in_session("syncthing.exe", session(std::process::id()))
}

fn process_in_session(name: &str, own: Option<u32>) -> bool {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return true;
        }
        let mut p = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut p);
        while ok != 0 {
            let end = p
                .szExeFile
                .iter()
                .position(|&x| x == 0)
                .unwrap_or(p.szExeFile.len());
            if String::from_utf16_lossy(&p.szExeFile[..end]).eq_ignore_ascii_case(name)
                && session(p.th32ProcessID) == own
            {
                break;
            }
            ok = Process32NextW(snap, &mut p);
        }
        CloseHandle(snap);
        ok != 0
    }
}

/// Looks next to the tray, in the usual places and in PATH.
pub fn detect_syncthing() -> Option<PathBuf> {
    let installed = env::current_exe().map(|exe| exe.with_file_name("syncthing"));
    let defaults = [
        ("ProgramFiles", "Syncthing"),
        ("LOCALAPPDATA", r"Programs\Syncthing"),
    ]
    .into_iter()
    .filter_map(|(base, path)| env::var_os(base).map(|dir| PathBuf::from(dir).join(path)));
    let path = env::var_os("PATH").unwrap_or_default();
    installed
        .into_iter()
        .chain(defaults)
        .chain(env::split_paths(&path))
        .map(|dir| dir.join("syncthing.exe"))
        .find(|exe| exe.is_absolute() && exe.is_file())
}

/// The copy chosen in Settings if it still exists, otherwise the detected one.
pub fn find_syncthing() -> Option<PathBuf> {
    Some(PathBuf::from(Options::load().syncthing_path))
        .filter(|path| path.is_absolute() && path.is_file())
        .or_else(detect_syncthing)
}

fn syncthing() -> Command {
    let program = find_syncthing().unwrap_or_else(|| "syncthing.exe".into());
    let mut cmd = Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

pub fn browser() {
    thread::spawn(|| {
        let _ = syncthing().arg("browser").status();
    });
}

pub enum Action {
    Start,
    Control(Control),
    Quit,
}

impl Action {
    pub fn transition_label(&self) -> Option<&'static str> {
        match self {
            Self::Start => Some("Starting…"),
            Self::Control(Control::Restart) => Some("Restarting…"),
            Self::Control(Control::Shutdown) | Self::Quit => Some("Stopping…"),
            Self::Control(Control::Pause | Control::Resume | Control::Rescan) => None,
        }
    }
}

pub enum Update {
    Rescanned { failed: bool },
    Status { view: View, failed: bool },
    Handling,
    Quit,
}

#[derive(Clone)]
pub struct Ui(pub Sender<Update>, pub u32);
impl Ui {
    pub fn rescan(&self) {
        // A long scan must not block status polling or shutdown.
        let ui = self.clone();
        thread::spawn(move || {
            let failed = Control::Rescan.send().is_err();
            ui.send(Update::Rescanned { failed });
        });
    }

    fn send(&self, event: Update) {
        if self.0.send(event).is_ok() {
            unsafe {
                PostThreadMessageW(self.1, WM_APP, 0, 0);
            }
        }
    }
}

fn start() -> io::Result<bool> {
    if running() {
        return Ok(false);
    }
    // Leave Syncthing's own process monitor enabled. On Windows dropping
    // the child handle lets it run independently without a tray supervisor.
    drop(syncthing().args(["serve", "--no-browser"]).spawn()?);
    Ok(true)
}

/// Keeps short syncs, and pauses between files, from making the icon blink.
#[derive(Default)]
struct SyncIcon {
    started: Option<Instant>,
    last_shown: Option<Instant>,
}

impl SyncIcon {
    fn settle(&mut self, state: TrayState, now: Instant) -> TrayState {
        if state == TrayState::Syncing {
            let started = *self.started.get_or_insert(now);
            if self.last_shown.is_some() || now - started >= Duration::from_secs(3) {
                self.last_shown = Some(now);
                return TrayState::Syncing;
            }
            return TrayState::Running;
        }
        self.started = None;
        if state == TrayState::Running
            && self
                .last_shown
                .is_some_and(|shown| now - shown < Duration::from_secs(2))
        {
            return TrayState::Syncing;
        }
        self.last_shown = None;
        state
    }
}

pub fn worker(rx: Receiver<Action>, ui: Ui) {
    let mut auto = Options::load().start_syncthing;
    let mut starting = false;
    let mut monitor = None;
    let mut delay = 0;
    let mut stopping: Option<Instant> = None;
    let mut restarting: Option<Instant> = None;
    let mut disconnected = None;
    let mut start_problem: Option<&str> = None;
    let mut failure: Option<Instant> = None;
    let mut sync_icon = SyncIcon::default();
    loop {
        let action = rx.recv_timeout(Duration::from_millis(delay)).ok();
        if matches!(action, Some(Action::Quit)) {
            // Give a starting daemon time to bring up its API. Never force-kill it.
            for attempt in 0..4 {
                if Control::Shutdown.send().is_ok() || !running() {
                    break;
                }
                if attempt < 3 {
                    thread::sleep(Duration::from_millis(500));
                }
            }
            ui.send(Update::Quit);
            return;
        }
        if action.as_ref().and_then(Action::transition_label).is_some() {
            // All snapshots queued before this marker predate the user's command.
            ui.send(Update::Handling);
        }
        if action.is_some() {
            start_problem = None;
            failure = None;
        }
        if let Some(since) = stopping {
            let alive = running();
            if alive && since.elapsed() < Duration::from_secs(30) {
                delay = 250;
                continue;
            }
            if alive {
                failure = Some(Instant::now());
            }
            stopping = None;
        }
        let mut problem = None;
        if monitor.is_none() {
            match Monitor::connect() {
                Ok(connected) => monitor = Some(connected),
                Err(error) => problem = Some(reason(&*error)),
            }
        }
        if (auto || matches!(action, Some(Action::Start))) && monitor.is_none() {
            match start() {
                Ok(spawned) => starting = spawned,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    start_problem = Some("Syncthing not found");
                }
                Err(_) => start_problem = Some("Could not start Syncthing"),
            }
        }
        auto = false;
        if let Some(Action::Control(cmd)) = action {
            if cmd.send().is_err() {
                failure = Some(Instant::now());
            } else if matches!(cmd, Control::Shutdown | Control::Restart) {
                monitor = None;
                disconnected = None;
                if cmd == Control::Shutdown {
                    stopping = Some(Instant::now());
                    delay = 0;
                } else {
                    restarting = Some(Instant::now());
                    delay = 750;
                }
                continue;
            } else if let Some(m) = &mut monitor {
                m.invalidate();
            }
        }
        // Keep the message up long enough to be noticed.
        let failed = failure.is_some_and(|since| since.elapsed() < Duration::from_secs(15));
        if let Some(m) = &mut monitor {
            let result = m.snapshot().and_then(|mut view| {
                view.tray_state = sync_icon.settle(view.tray_state, Instant::now());
                starting = false;
                restarting = None;
                disconnected = None;
                start_problem = None;
                ui.send(Update::Status { view, failed });
                m.wait()
            });
            match result {
                Ok(()) => {
                    delay = 350;
                    continue;
                }
                Err(error) => problem = Some(reason(&*error)),
            }
            monitor = None;
        }
        let alive = running();
        restarting = restarting.filter(|start| start.elapsed() < Duration::from_secs(15));
        let mut view = View::disconnected(alive || restarting.is_some());
        if restarting.is_some() {
            view.title = "Restarting…".into();
        } else if !alive {
            starting = false;
            disconnected = None;
            view.problem = start_problem.map(Into::into);
        } else if disconnected.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(15)
        {
            view.tray_state = TrayState::Error;
            view.title = "Connection failed".into();
            view.problem = problem;
        } else if starting {
            view.title = "Starting…".into();
        }
        delay = if view.tray_state == TrayState::Transition {
            750
        } else {
            3000
        };
        ui.send(Update::Status { view, failed });
    }
}

#[test]
fn sync_icon_ignores_short_syncs_and_gaps() {
    use TrayState::*;
    let start = Instant::now();
    let mut icon = SyncIcon::default();
    let mut at = |ms, state| icon.settle(state, start + Duration::from_millis(ms));
    // A short sync never shows.
    assert_eq!(at(0, Syncing), Running);
    assert_eq!(at(1000, Running), Running);
    // A longer one shows after three seconds and bridges a short gap.
    assert_eq!(at(2000, Syncing), Running);
    assert_eq!(at(5000, Syncing), Syncing);
    assert_eq!(at(6000, Running), Syncing);
    assert_eq!(at(6500, Syncing), Syncing);
    assert_eq!(at(8500, Running), Running);
    // Errors and pauses show at once.
    assert_eq!(at(9000, Syncing), Running);
    assert_eq!(at(12000, Syncing), Syncing);
    assert_eq!(at(12100, Error), Error);
    assert_eq!(at(12200, Running), Running);
}

#[test]
fn only_this_session_counts_as_running() {
    let exe = env::current_exe().unwrap();
    let name = exe.file_name().unwrap().to_str().unwrap();
    let own = session(std::process::id());
    assert!(own.is_some());
    assert!(process_in_session(name, own));
    assert!(!process_in_session(name, own.map(|id| id + 1)));
}
