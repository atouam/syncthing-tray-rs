use crate::Result;
use std::{env, path::Path};
use windows_registry::CURRENT_USER;

const NAME: &str = "syncthing-tray";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVAL: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const POLICY: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    On,
    Disabled,
    Unavailable,
}

// Treat a missing value or key as absent. Access errors must not be
// mistaken for an empty slot that this copy can overwrite.
fn optional<T>(value: windows_registry::Result<T>) -> Result<Option<T>> {
    match value {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.code().0 as u32 == 0x80070002 => Ok(None), // ERROR_FILE_NOT_FOUND
        Err(e) => Err(e.into()),
    }
}

fn classify(exe: &Path, command: Option<&str>, approval: Option<&[u8]>) -> State {
    let Some(command) = command else {
        return State::Off;
    };
    let command = command.trim();
    let path = Path::new(
        command
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(command),
    );
    if path != exe && !matches!((path.canonicalize(), exe.canonicalize()), (Ok(a), Ok(b)) if a == b)
    {
        // The checkbox describes this executable. Leave any other registration
        // alone unless the user explicitly enables this copy.
        return State::Off;
    }
    // Explorer's flags are undocumented. Leave unknown formats untouched.
    match approval {
        None | Some([2 | 6, 0, 0, 0, ..]) => State::On,
        Some([3 | 7, 0, 0, 0, ..]) => State::Disabled,
        _ => State::Unavailable,
    }
}

fn inspect(exe: &Path) -> Result<State> {
    let restricted = optional(
        CURRENT_USER
            .open(POLICY)
            .and_then(|k| k.get_u32("DisableCurrentUserRun")),
    )?;
    if restricted.unwrap_or(0) != 0 {
        return Ok(State::Unavailable);
    }
    let command = optional(CURRENT_USER.open(RUN).and_then(|k| k.get_string(NAME)))?;
    if command.is_none() {
        return Ok(State::Off);
    }
    let approval = optional(CURRENT_USER.open(APPROVAL).and_then(|k| k.get_bytes(NAME)))?;
    Ok(classify(exe, command.as_deref(), approval.as_deref()))
}

pub fn state() -> State {
    env::current_exe()
        .ok()
        .and_then(|exe| inspect(&exe).ok())
        .unwrap_or(State::Unavailable)
}

#[derive(Debug, PartialEq)]
enum Change {
    Register,
    RemoveRun,
    RestoreApproval,
    None,
}

fn on_click(state: State, enabled: bool) -> Change {
    match (state, enabled) {
        (State::Off, true) => Change::Register,
        (State::On | State::Disabled, false) => Change::RemoveRun,
        (State::Disabled, true) => Change::RestoreApproval,
        _ => Change::None,
    }
}

// Called only for a user click. Refreshing the menu must never change approval.
pub fn set_enabled(enabled: bool) -> Result<()> {
    let exe = env::current_exe()?;
    // Check ownership and approval again in case they changed while the menu was open.
    let mut change = on_click(inspect(&exe)?, enabled);
    if change == Change::Register {
        let path = exe.to_str().ok_or("Invalid startup path")?;
        CURRENT_USER
            .create(RUN)?
            .set_string(NAME, format!("\"{path}\""))?;
        // A disabled approval can outlive a removed Run entry. Confirm that
        // this copy owns the new registration before clearing that flag.
        change = on_click(inspect(&exe)?, enabled);
    }
    let key = match change {
        Change::RemoveRun => RUN,
        Change::RestoreApproval => APPROVAL,
        _ => return Ok(()),
    };
    CURRENT_USER
        .options()
        .write()
        .open(key)?
        .remove_value(NAME)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tray_icon::menu::CheckMenuItem;

    #[test]
    fn only_explicit_enable_can_restore_approval() {
        assert_eq!(on_click(State::Disabled, true), Change::RestoreApproval);
        assert_eq!(on_click(State::Off, true), Change::Register);
        assert_eq!(on_click(State::On, true), Change::None);
        assert_eq!(on_click(State::Off, false), Change::None);
        for state in [State::Disabled, State::On] {
            assert_eq!(on_click(state, false), Change::RemoveRun);
        }
        for enabled in [false, true] {
            assert_eq!(on_click(State::Unavailable, enabled), Change::None);
        }
    }

    #[test]
    fn registration_ownership_and_approval() {
        let exe = Path::new(r"C:\Tray Tools\syncthing-tray.exe");
        let command = format!("\"{}\"", exe.display());
        assert_eq!(classify(exe, None, Some(&[3])), State::Off);
        assert_eq!(classify(exe, Some(&command), None), State::On);
        assert_eq!(classify(exe, exe.to_str(), Some(&[2, 0, 0, 0])), State::On);
        assert_eq!(classify(exe, exe.to_str(), Some(&[3])), State::Unavailable);
        assert_eq!(
            classify(exe, exe.to_str(), Some(&[9, 0, 0, 0])),
            State::Unavailable
        );
        for flag in [3, 7] {
            assert_eq!(
                classify(exe, Some(&command), Some(&[flag, 0, 0, 0])),
                State::Disabled
            );
        }
    }

    #[test]
    fn another_path_is_replaced_only_on_explicit_enable() {
        let exe = Path::new(r"C:\Program Files\syncthing-tray\syncthing-tray.exe");
        let other = r#""C:\Old Folder\syncthing-tray.exe""#;
        for flag in [2, 3, 6, 7] {
            let approval = [flag, 0, 0, 0];
            let state = classify(exe, Some(other), Some(&approval));
            assert_eq!(state, State::Off);
            assert_eq!(on_click(state, false), Change::None);
            assert_eq!(on_click(state, true), Change::Register);
            let registered = classify(exe, exe.to_str(), Some(&approval));
            let expected = if matches!(flag, 3 | 7) {
                Change::RestoreApproval
            } else {
                Change::None
            };
            assert_eq!(on_click(registered, true), expected);
        }
    }

    #[test]
    fn menu_refreshes_the_same_checkbox() {
        let item = CheckMenuItem::new("", true, false, None);
        for (state, checked, enabled, label) in [
            (State::On, true, true, "Start with Windows"),
            (State::Disabled, false, true, "Start with Windows"),
            (State::Off, false, true, "Start with Windows"),
            (
                State::Unavailable,
                false,
                false,
                "Start with Windows (unavailable)",
            ),
            (State::On, true, true, "Start with Windows"),
        ] {
            crate::display_startup(&item, state);
            assert_eq!(item.is_checked(), checked);
            assert_eq!(item.is_enabled(), enabled);
            assert_eq!(item.text(), label);
        }
    }
}
