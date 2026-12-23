#![windows_subsystem = "windows"]

mod api;
mod options;
mod platform;
mod settings;
mod startup;
mod theme;

use api::{Control, Folder, TrayState};
use platform::{Action, Update};
use std::{io, path::PathBuf, process::Command, ptr, sync::mpsc, thread};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
    menu::{
        Icon as MenuIcon, IconMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem,
        Submenu,
    },
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::{CreateMutexW, GetCurrentThreadId},
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn icon_id(state: TrayState) -> u16 {
    match state {
        TrayState::Running => 1,
        TrayState::Transition | TrayState::Stopped => 2,
        TrayState::Paused => 3,
        TrayState::Error => 4,
        TrayState::Syncing => 5,
    }
}

fn icon(state: TrayState) -> Result<Icon> {
    Ok(Icon::from_resource(icon_id(state), Some((32, 32)))?)
}

fn status_dot(state: TrayState) -> Result<MenuIcon> {
    let [r, g, b] = match state {
        TrayState::Running | TrayState::Syncing => [34, 178, 83],
        TrayState::Paused | TrayState::Transition => [230, 154, 23],
        TrayState::Error => [222, 61, 58],
        TrayState::Stopped => [136, 143, 152],
    };
    // Center a 10 px circle in the native 16 px menu bitmap. Fade the
    // outermost pixel according to its distance from the edge.
    let mut pixels = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let distance = (x as f32 - 7.5).hypot(y as f32 - 7.5);
            let alpha = (5.5 - distance).clamp(0.0, 1.0);
            pixels.extend_from_slice(&[r, g, b, (alpha * 255.0).round() as u8]);
        }
    }
    Ok(MenuIcon::from_rgba(pixels, 16, 16)?)
}

fn open_folder(path: &str) {
    let target = if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
        PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(rest)
    } else {
        PathBuf::from(path)
    };
    if target.is_absolute() && target.is_dir() {
        let _ = Command::new("explorer.exe").arg(target).spawn();
    }
}

// The tray callback runs on the menu's UI thread, before TrackPopupMenu.
thread_local! {
    static ONLINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn replace_actions(menu: &Menu, previous: usize, actions: &[&dyn IsMenuItem]) -> Result<()> {
    // Replace the header and actions together, keeping Settings and Quit in place.
    for _ in 0..previous {
        menu.remove_at(0);
    }
    menu.insert_items(actions, 0)?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Layout {
    Online,
    Stopped,
    StatusOnly,
}

fn layout(state: TrayState, online: bool) -> Layout {
    if online {
        Layout::Online
    } else if state == TrayState::Stopped {
        Layout::Stopped
    } else {
        Layout::StatusOnly
    }
}

fn run() -> Result<()> {
    unsafe {
        if CreateMutexW(ptr::null(), 0, w!("Local\\syncthing-tray")).is_null() {
            return Err(io::Error::last_os_error().into());
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
    }
    let status = Submenu::new("Online", true);
    let open = MenuItem::new("&Open Web UI", false, None);
    let folders = Submenu::new("Open &folder", false);
    let pause = MenuItem::new("&Pause all devices", false, None);
    let rescan = MenuItem::new("Rescan &all", false, None);
    let offline = IconMenuItem::new(
        "Connecting…",
        false,
        Some(status_dot(TrayState::Transition)?),
        None,
    );
    let start = MenuItem::new("&Start Syncthing", false, None);
    let restart = MenuItem::new("&Restart", false, None);
    let stop = MenuItem::new("S&top", false, None);
    status.append_items(&[&stop, &restart])?;
    let settings = MenuItem::new("S&ettings…", true, None);
    let quit = MenuItem::new("&Quit", true, None);
    let stopped_actions: &[&dyn IsMenuItem] = &[
        &offline,
        &PredefinedMenuItem::separator(),
        &start,
        &PredefinedMenuItem::separator(),
    ];
    let running_actions: &[&dyn IsMenuItem] = &[
        &status,
        &PredefinedMenuItem::separator(),
        &open,
        &folders,
        &PredefinedMenuItem::separator(),
        &pause,
        &rescan,
        &PredefinedMenuItem::separator(),
    ];
    let status_only: &[&dyn IsMenuItem] = &[&offline, &PredefinedMenuItem::separator()];
    let mut action_count = status_only.len();
    let menu = Menu::with_items(&[
        &offline,
        &PredefinedMenuItem::separator(),
        &settings,
        &PredefinedMenuItem::separator(),
        &quit,
    ])?;
    // tray-icon invokes this callback synchronously before showing the native menu.
    TrayIconEvent::set_event_handler(Some(|event| match event {
        TrayIconEvent::Click {
            button: MouseButton::Right,
            button_state: MouseButtonState::Up,
            ..
        } => theme::apply(),
        TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } if ONLINE.get() => platform::browser(),
        _ => {}
    }));
    let mut current_icon = TrayState::Transition;
    let tray = TrayIconBuilder::new()
        .with_tooltip("Syncthing — Checking status…")
        .with_icon(icon(current_icon)?)
        .with_menu_on_left_click(false)
        .with_menu(Box::new(menu.clone()))
        .build()?;
    let mut current_layout = Layout::StatusOnly;
    let mut show_status = |state, online, title: &str| -> Result<()> {
        let next = layout(state, online);
        if icon_id(current_icon) != icon_id(state) {
            tray.set_icon(Some(icon(state)?))?;
        }
        if current_icon != state || next != current_layout {
            if online {
                status.set_icon(Some(status_dot(state)?));
            } else {
                offline.set_icon(Some(status_dot(state)?));
            }
            current_icon = state;
        }
        // Rewriting unchanged text would make an open menu flicker.
        if online && status.text() != title {
            status.set_text(title);
        } else if !online && offline.text() != title {
            offline.set_text(title);
        }
        if next != current_layout {
            let items = match next {
                Layout::Online => running_actions,
                Layout::Stopped => stopped_actions,
                Layout::StatusOnly => status_only,
            };
            replace_actions(&menu, action_count, items)?;
            action_count = items.len();
            current_layout = next;
            ONLINE.set(online);
        }
        Ok(())
    };

    let (actions, rx) = mpsc::channel();
    let (tx, updates) = mpsc::channel();
    let ui = platform::Ui(tx, unsafe { GetCurrentThreadId() });
    let worker_ui = ui.clone();
    thread::spawn(move || platform::worker(rx, worker_ui));
    let mut scanning = false;
    let mut can_rescan = false;
    let mut paused = false;
    let mut awaiting_command = false;
    let mut entries: Vec<(MenuItem, Folder)> = vec![];
    let mut msg = MSG::default();
    loop {
        unsafe {
            match GetMessageW(&mut msg, ptr::null_mut(), 0, 0) {
                -1 => return Err(io::Error::last_os_error().into()),
                0 => return Ok(()),
                _ => {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        for event in MenuEvent::receiver().try_iter() {
            let id = &event.id;
            let command = if id == start.id() {
                Some(Action::Start)
            } else if id == restart.id() {
                Some(Action::Control(Control::Restart))
            } else if id == stop.id() {
                Some(Action::Control(Control::Shutdown))
            } else if id == quit.id() {
                quit.set_enabled(false);
                Some(Action::Quit)
            } else {
                None
            };
            if let Some(action) = command {
                if let Some(label) = action.transition_label() {
                    show_status(TrayState::Transition, false, label)?;
                    tray.set_tooltip(Some(format!("Syncthing — {label}")))?;
                    can_rescan = false;
                    awaiting_command = true;
                }
                actions.send(action)?;
            } else if id == open.id() {
                platform::browser()
            } else if id == rescan.id() && can_rescan && !scanning {
                scanning = true;
                rescan.set_enabled(false);
                rescan.set_text("Rescanning…");
                ui.rescan();
            } else if id == pause.id() {
                pause.set_enabled(false);
                actions.send(Action::Control(if paused {
                    Control::Resume
                } else {
                    Control::Pause
                }))?;
            } else if id == settings.id() {
                settings::open()
            } else if let Some((_, folder)) = entries.iter().find(|(item, _)| id == item.id()) {
                let path = folder.path.clone();
                thread::spawn(move || open_folder(&path));
            }
        }
        for update in updates.try_iter() {
            let (view, failed) = match update {
                Update::Quit => return Ok(()),
                Update::Rescanned { failed } => {
                    scanning = false;
                    rescan.set_enabled(can_rescan);
                    rescan.set_text(if failed && can_rescan {
                        "Rescan &all (last scan failed)"
                    } else {
                        "Rescan &all"
                    });
                    continue;
                }
                Update::Handling => {
                    awaiting_command = false;
                    continue;
                }
                _ if awaiting_command => continue,
                Update::Status { view, failed } => (view, failed),
            };
            let mut tooltip = view.tooltip();
            if failed {
                tooltip.insert_str(0, "Action failed\n");
            }
            let _ = tray.set_tooltip(Some(tooltip));
            let online = view.online();
            show_status(view.tray_state, online, view.menu_label())?;
            start.set_enabled(view.tray_state == TrayState::Stopped);
            for item in [&open, &stop, &restart, &pause] {
                item.set_enabled(online);
            }
            can_rescan = view.can_rescan;
            rescan.set_enabled(can_rescan && !scanning);
            paused = view.paused;
            pause.set_text(if paused {
                "&Resume all devices"
            } else {
                "&Pause all devices"
            });
            if entries.iter().map(|(_, folder)| folder).ne(&view.folders) {
                for (item, _) in entries.drain(..) {
                    folders.remove(&item)?
                }
                for folder in view.folders {
                    let item = MenuItem::new(folder.label.replace('&', "&&"), true, None);
                    folders.append(&item)?;
                    entries.push((item, folder));
                }
                folders.set_enabled(!entries.is_empty());
            }
        }
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}")
    }
}

#[test]
fn unavailable_api_hides_controls_without_offering_a_second_start() {
    use TrayState::*;
    assert_eq!(layout(Stopped, false), Layout::Stopped);
    assert_eq!(layout(Transition, false), Layout::StatusOnly);
    assert_eq!(layout(Error, false), Layout::StatusOnly);
    for state in [Running, Syncing, Paused, Error] {
        assert_eq!(layout(state, true), Layout::Online);
    }
}
