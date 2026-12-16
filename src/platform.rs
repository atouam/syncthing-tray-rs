use crate::api::{Control, Monitor, TrayState, View};
use std::{
    env, io,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    sync::mpsc::{Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use windows_registry::CURRENT_USER;
use windows_sys::Win32::{
    Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
    System::{Diagnostics::ToolHelp::*, Threading::CREATE_NO_WINDOW},
    UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP},
};

const OPTIONS: &str = r"Software\syncthing-tray";
const AUTO: &str = "StartSyncthing";

pub fn auto_start_enabled() -> bool {
    CURRENT_USER
        .open(OPTIONS)
        .and_then(|k| k.get_u32(AUTO))
        .unwrap_or_default()
        != 0
}

pub fn set_auto_start(on: bool) -> crate::Result<()> {
    CURRENT_USER.create(OPTIONS)?.set_u32(AUTO, u32::from(on))?;
    Ok(())
}

fn running() -> bool {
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
            if String::from_utf16_lossy(&p.szExeFile[..end]).eq_ignore_ascii_case("syncthing.exe") {
                break;
            }
            ok = Process32NextW(snap, &mut p);
        }
        CloseHandle(snap);
        ok != 0
    }
}

fn syncthing() -> Command {
    // Use the per-user Inno Setup record, including custom destinations.
    let bundled = CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\syncthing-tray.syncthing_is1")
        .and_then(|key| key.get_string("InstallLocation"))
        .ok()
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("syncthing.exe"));
    let defaults = [
        ("ProgramFiles", r"Syncthing\syncthing.exe"),
        ("LOCALAPPDATA", r"Programs\Syncthing\syncthing.exe"),
    ]
    .into_iter()
    .filter_map(|(base, path)| env::var_os(base).map(|dir| PathBuf::from(dir).join(path)));
    let installed = bundled
        .into_iter()
        .chain(defaults)
        .find(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from("syncthing.exe"));
    let mut cmd = Command::new(installed);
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

pub fn worker(rx: Receiver<Action>, ui: Ui) {
    let mut auto = auto_start_enabled();
    let mut starting = false;
    let mut monitor = None;
    let mut delay = 0;
    let mut stopping: Option<Instant> = None;
    let mut restarting: Option<Instant> = None;
    let mut disconnected = None;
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
        let mut failed = false;
        if let Some(since) = stopping {
            let alive = running();
            if alive && since.elapsed() < Duration::from_secs(30) {
                delay = 250;
                continue;
            }
            failed = alive;
            stopping = None;
        }
        if monitor.is_none() {
            monitor = Monitor::connect().ok();
        }
        if (auto || matches!(action, Some(Action::Start))) && monitor.is_none() {
            match start() {
                Ok(spawned) => starting = spawned,
                Err(_) => failed = true,
            }
        }
        auto = false;
        if let Some(Action::Control(cmd)) = action {
            if cmd.send().is_err() {
                failed = true;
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
        if let Some(m) = &mut monitor {
            if let Ok(view) = m.snapshot() {
                starting = false;
                restarting = None;
                disconnected = None;
                ui.send(Update::Status { view, failed });
                if m.wait().is_ok() {
                    delay = 350;
                    continue;
                }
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
        } else if disconnected.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(15)
        {
            view.tray_state = TrayState::Error;
            view.title = "Web UI unavailable".into();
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
fn commands_show_transitions_before_the_api_replies() {
    for (action, label) in [
        (Action::Start, "Starting…"),
        (Action::Control(Control::Restart), "Restarting…"),
        (Action::Control(Control::Shutdown), "Stopping…"),
        (Action::Quit, "Stopping…"),
    ] {
        assert_eq!(action.transition_label(), Some(label));
    }
    for command in [Control::Pause, Control::Resume] {
        assert!(Action::Control(command).transition_label().is_none());
    }
}
