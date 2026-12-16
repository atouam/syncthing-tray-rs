use std::{cell::Cell, mem::transmute, ptr};
use windows_registry::CURRENT_USER;
use windows_sys::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        System::{
            LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
            SystemInformation::OSVERSIONINFOW,
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
        },
    },
    core::w,
};

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(i32)]
enum Mode {
    Default = 0,
    Dark = 2,
    Light = 3,
}

fn preference(light: Option<u32>, high_contrast: bool) -> Mode {
    match (light, high_contrast) {
        (Some(0), false) => Mode::Dark,
        (Some(1), false) => Mode::Light,
        _ => Mode::Default,
    }
}

fn current() -> Mode {
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            ptr::from_mut(&mut contrast).cast(),
            0,
        )
    };
    let light = CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|key| key.get_u32("AppsUseLightTheme"))
        .ok();
    preference(light, ok == 0 || contrast.dwFlags & HCF_HIGHCONTRASTON != 0)
}

type SetMode = unsafe extern "system" fn(Mode) -> i32;
type Flush = unsafe extern "system" fn();
struct Theme {
    set: SetMode,
    flush: Flush,
    last: Cell<Mode>,
}

impl Theme {
    fn load() -> Option<Self> {
        let mut version = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        // Before Windows 10 1903 ordinal 135 had a different signature.
        if unsafe { RtlGetVersion(&mut version) } != 0 || version.dwBuildNumber < 18362 {
            return None;
        }
        // These private exports are optional. Keep the system module loaded
        // for the process lifetime so both function pointers stay valid.
        unsafe {
            let dll = LoadLibraryExW(
                w!("uxtheme.dll"),
                ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if dll.is_null() {
                return None;
            }
            let set = GetProcAddress(dll, 135 as *const u8)?;
            let flush = GetProcAddress(dll, 136 as *const u8)?;
            Some(Self {
                set: transmute::<unsafe extern "system" fn() -> isize, SetMode>(set),
                flush: transmute::<unsafe extern "system" fn() -> isize, Flush>(flush),
                last: Cell::new(Mode::Default),
            })
        }
    }

    fn update(&self, mode: Mode) {
        if self.last.replace(mode) != mode {
            unsafe {
                (self.set)(mode);
                (self.flush)();
            }
        }
    }
}

pub fn apply() {
    thread_local! { static THEME: Option<Theme> = Theme::load(); }
    THEME.with(|theme| {
        if let Some(theme) = theme {
            theme.update(current());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn follows_app_theme_and_respects_contrast() {
        assert_eq!(preference(Some(0), false), Mode::Dark);
        assert_eq!(preference(Some(1), false), Mode::Light);
        assert_eq!(preference(Some(0), true), Mode::Default);
        assert_eq!(preference(None, false), Mode::Default);
    }

    #[test]
    fn native_theme_switch() {
        if let Some(theme) = Theme::load() {
            for mode in [Mode::Dark, Mode::Light, current(), Mode::Default] {
                theme.update(mode);
            }
        }
    }
}
