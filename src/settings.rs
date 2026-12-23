//! The Settings window: a native dialog laid out in settings.rc.

use crate::{Result, options::Options, platform, startup};
use std::{
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    ptr,
    sync::atomic::{AtomicPtr, Ordering::Relaxed},
    thread,
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::{Dialogs::*, *},
            Input::KeyboardAndMouse::EnableWindow,
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const ICON: usize = 1;
const DIALOG: usize = 100;
const STARTUP: i32 = 101;
const AUTO_START: i32 = 102;
const PROGRAM: i32 = 103;
const BROWSE: i32 = 104;
const ABOUT: i32 = 105;
const DETECT: i32 = 106;

static WINDOW: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(ptr::null_mut());

/// Opens the window, or brings it to the front. It runs on its own thread so
/// the tray keeps updating.
pub fn open() {
    let window = WINDOW.load(Relaxed);
    if window.is_null() {
        thread::spawn(run);
    } else {
        unsafe { SetForegroundWindow(window) };
    }
}

fn run() {
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LINK_CLASS,
        });
        DialogBoxParamW(
            GetModuleHandleW(ptr::null()),
            DIALOG as *const u16,
            ptr::null_mut(),
            Some(procedure),
            0,
        );
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn text(window: HWND) -> String {
    let mut buffer = [0; 1024];
    let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
    String::from_utf16_lossy(&buffer[..length as usize])
}

fn show_program(window: HWND, path: Option<PathBuf>) {
    let path = path.map(|path| path.to_string_lossy().into_owned());
    let path = wide(path.as_deref().unwrap_or("Not found"));
    unsafe { SetDlgItemTextW(window, PROGRAM, path.as_ptr()) };
}

fn load(window: HWND) {
    let startup = startup::state();
    let options = Options::load();
    show_program(window, platform::find_syncthing());
    let about = wide(concat!(
        "Version ",
        env!("CARGO_PKG_VERSION"),
        " · <a>GitHub</a>"
    ));
    unsafe {
        let icon = LoadIconW(GetModuleHandleW(ptr::null()), ICON as *const u16);
        SendMessageW(window, WM_SETICON, ICON_SMALL as WPARAM, icon as LPARAM);
        CheckDlgButton(window, STARTUP, (startup == startup::State::On).into());
        if startup == startup::State::Unavailable {
            EnableWindow(GetDlgItem(window, STARTUP), 0);
            SetDlgItemTextW(window, STARTUP, w!("Start with Windows (unavailable)"));
        }
        CheckDlgButton(window, AUTO_START, options.start_syncthing.into());
        SetDlgItemTextW(window, ABOUT, about.as_ptr());
    }
}

fn save(window: HWND) -> Result<()> {
    let program = PathBuf::from(text(unsafe { GetDlgItem(window, PROGRAM) }));
    // Keep detecting it each time unless another copy was chosen.
    let chosen = program.is_absolute() && platform::detect_syncthing().as_ref() != Some(&program);
    let checked = |id| unsafe { IsDlgButtonChecked(window, id) == BST_CHECKED };
    let startup = checked(STARTUP);
    if startup != (startup::state() == startup::State::On) {
        startup::set_enabled(startup)?;
    }
    Options {
        start_syncthing: checked(AUTO_START),
        syncthing_path: if chosen {
            program.to_string_lossy().into_owned()
        } else {
            String::new()
        },
    }
    .save()
}

fn browse(window: HWND) {
    let mut path = [0; 1024];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: window,
        lpstrFilter: w!("Syncthing\0syncthing*.exe\0Programs\0*.exe\0"),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    unsafe {
        if GetOpenFileNameW(&mut dialog) != 0 {
            SetDlgItemTextW(window, PROGRAM, path.as_ptr());
        }
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    match message {
        WM_INITDIALOG => {
            WINDOW.store(window, Relaxed);
            load(window);
            unsafe { SetForegroundWindow(window) };
            return 1;
        }
        WM_DESTROY => WINDOW.store(ptr::null_mut(), Relaxed),
        WM_COMMAND => match (wparam & 0xffff) as i32 {
            BROWSE => browse(window),
            DETECT => show_program(window, platform::detect_syncthing()),
            IDOK => match save(window) {
                Ok(()) => unsafe {
                    EndDialog(window, 1);
                },
                Err(error) => unsafe {
                    let message = wide(&error.to_string());
                    MessageBoxW(
                        window,
                        message.as_ptr(),
                        w!("Syncthing Tray"),
                        MB_ICONWARNING,
                    );
                },
            },
            IDCANCEL => unsafe {
                EndDialog(window, 0);
            },
            _ => return 0,
        },
        WM_NOTIFY => {
            let header = unsafe { &*(lparam as *const NMHDR) };
            match (header.idFrom as i32, header.code) {
                (ABOUT, NM_CLICK | NM_RETURN) => {
                    let _ = Command::new("explorer.exe")
                        .raw_arg(env!("CARGO_PKG_REPOSITORY"))
                        .spawn();
                }
                _ => return 0,
            }
        }
        _ => return 0,
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use windows_registry::CURRENT_USER;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegOverridePredefKey};

    const TEST_KEY: &str = r"Software\syncthing-tray-test";

    fn show() -> (thread::JoinHandle<()>, HWND) {
        let dialog = thread::spawn(run);
        for _ in 0..100 {
            thread::sleep(Duration::from_millis(50));
            let window = WINDOW.load(Relaxed);
            if !window.is_null() && unsafe { IsWindowVisible(window) } != 0 {
                return (dialog, window);
            }
        }
        panic!("the window did not open");
    }

    // Everything here uses a temporary registry key and folder, never the real settings.
    // It must run alone, because both apply to the whole process.
    #[test]
    #[ignore = "opens the Settings window"]
    fn saves_and_restores_settings() {
        // A failed run can leave these behind.
        let _ = CURRENT_USER.remove_tree(TEST_KEY);
        let dir = std::env::temp_dir().join("syncthing-tray-test");
        let _ = std::fs::remove_dir_all(&dir);
        let key = CURRENT_USER.create(TEST_KEY).unwrap();
        unsafe {
            RegOverridePredefKey(HKEY_CURRENT_USER, key.as_raw() as _);
            std::env::set_var("APPDATA", &dir);
        }
        let program = std::env::current_exe().unwrap();
        let program = program.to_str().unwrap();
        let saved = Options {
            start_syncthing: false,
            syncthing_path: program.into(),
        };
        assert_eq!(Options::load(), Options::default());

        let (dialog, window) = show();
        unsafe {
            CheckDlgButton(window, STARTUP, BST_CHECKED);
            CheckDlgButton(window, AUTO_START, BST_UNCHECKED);
            SetDlgItemTextW(window, PROGRAM, wide(program).as_ptr());
            SendMessageW(window, WM_COMMAND, IDOK as WPARAM, 0);
        }
        dialog.join().unwrap();
        assert_eq!(startup::state(), startup::State::On);
        assert_eq!(Options::load(), saved);

        let (dialog, window) = show();
        unsafe {
            assert_eq!(IsDlgButtonChecked(window, STARTUP), BST_CHECKED);
            assert_eq!(IsDlgButtonChecked(window, AUTO_START), BST_UNCHECKED);
            assert_eq!(text(GetDlgItem(window, PROGRAM)), program);
            SendMessageW(window, WM_COMMAND, DETECT as WPARAM, 0);
            assert_ne!(text(GetDlgItem(window, PROGRAM)), program);
            CheckDlgButton(window, STARTUP, BST_UNCHECKED);
            SendMessageW(window, WM_COMMAND, IDCANCEL as WPARAM, 0);
        }
        dialog.join().unwrap();
        assert_eq!(startup::state(), startup::State::On);
        assert_eq!(Options::load(), saved);

        unsafe { RegOverridePredefKey(HKEY_CURRENT_USER, ptr::null_mut()) };
        CURRENT_USER.remove_tree(TEST_KEY).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
