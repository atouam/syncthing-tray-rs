//! The tray's own settings, kept in %APPDATA%\syncthing-tray\settings.json.

use crate::Result;
use serde::{Deserialize, Serialize};
use std::{env, fs, path::PathBuf};

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Options {
    pub start_syncthing: bool,
    /// Path of syncthing.exe. Empty unless another copy than the detected one was chosen.
    pub syncthing_path: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            start_syncthing: true,
            syncthing_path: String::new(),
        }
    }
}

fn file() -> Result<PathBuf> {
    let dir = env::var_os("APPDATA").ok_or("Missing AppData")?;
    Ok(PathBuf::from(dir).join(r"syncthing-tray\settings.json"))
}

impl Options {
    /// Uses the defaults when the file is missing or invalid.
    pub fn load() -> Self {
        file()
            .and_then(|path| Ok(serde_json::from_slice(&fs::read(path)?)?))
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let path = file()?;
        fs::create_dir_all(path.with_file_name(""))?;
        // Replacing the file in one step never leaves a half-written one.
        let new = path.with_extension("tmp");
        fs::write(&new, serde_json::to_vec_pretty(self)?)?;
        fs::rename(new, path)?;
        Ok(())
    }
}

#[test]
fn missing_values_use_the_defaults() {
    let options: Options = serde_json::from_str(r#"{"syncthing_path":"C:\\st.exe"}"#).unwrap();
    assert!(options.start_syncthing);
    assert_eq!(options.syncthing_path, r"C:\st.exe");
}
