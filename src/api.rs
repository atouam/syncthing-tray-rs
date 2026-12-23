use crate::Result;
use reqwest::{Url, blocking::Client, redirect::Policy};
use serde::Deserialize;
use serde_json::Value;
use std::{
    env, fs, io,
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Config {
    gui: Gui,
}

#[derive(Deserialize)]
struct Gui {
    #[serde(rename = "@tls", default)]
    tls: bool,
    address: String,
    apikey: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Pause,
    Resume,
    Rescan,
    Restart,
    Shutdown,
}

impl Control {
    pub fn send(self) -> Result<()> {
        Api::discover()?.post(self)
    }
}

struct Api {
    client: Client,
    base: Url,
    key: String,
}

fn local_url(address: &str, tls: bool) -> Result<Url> {
    let scheme = if tls { "https" } else { "http" };
    let mut url = Url::parse(&format!("{scheme}://{address}/rest/"))?;
    match url.host_str() {
        Some("0.0.0.0" | "localhost") => url.set_host(Some("127.0.0.1"))?,
        Some("[::]") => url.set_host(Some("[::1]"))?,
        Some("127.0.0.1" | "[::1]") => (),
        _ => return Err("Web UI is on a network address".into()),
    }
    Ok(url)
}

/// A short explanation for the menu and tooltip.
pub fn reason(error: &(dyn std::error::Error + 'static)) -> String {
    let Some(error) = error.downcast_ref::<reqwest::Error>() else {
        return error.to_string();
    };
    match error.status().map(|status| status.as_u16()) {
        Some(401 | 403) => "API key rejected".into(),
        Some(status) => format!("Syncthing returned error {status}"),
        None => "Web UI not responding".into(),
    }
}

fn read_config(path: &std::path::Path) -> Result<Config> {
    let xml = fs::read_to_string(path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => "Syncthing config not found",
        _ => "Cannot read Syncthing config",
    })?;
    Ok(quick_xml::de::from_str(&xml).map_err(|_| "Syncthing config is invalid")?)
}

impl Api {
    fn discover() -> Result<Self> {
        let dir = env::var_os("STHOMEDIR")
            .or_else(|| env::var_os("STCONFDIR"))
            .map(PathBuf::from)
            .unwrap_or(
                PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("Missing LocalAppData")?)
                    .join("Syncthing"),
            );
        let Config { gui } = read_config(&dir.join("config.xml"))?;
        Self::new(&gui)
    }

    fn new(gui: &Gui) -> Result<Self> {
        let base = local_url(&gui.address, gui.tls)?;
        // Syncthing's self-signed certificate names the computer, not the
        // loopback address. local_url and the redirect policy keep every
        // request on this computer, so any certificate is acceptable here.
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .tls_danger_accept_invalid_certs(true)
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(6))
            .build()?;
        Ok(Self {
            client,
            base,
            key: gui.apikey.clone(),
        })
    }

    fn get(&self, route: &str, params: &[(&str, &str)]) -> Result<Value> {
        let mut url = self.base.join(route)?;
        url.query_pairs_mut().extend_pairs(params);
        Ok(self
            .client
            .get(url)
            .header("X-API-Key", &self.key)
            .send()?
            .error_for_status()?
            .json()?)
    }

    fn post(&self, action: Control) -> Result<()> {
        let route = match action {
            Control::Pause => "system/pause",
            Control::Resume => "system/resume",
            Control::Rescan => "db/scan",
            Control::Restart => "system/restart",
            Control::Shutdown => "system/shutdown",
        };
        let request = self
            .client
            .post(self.base.join(route)?)
            .header("X-API-Key", &self.key);
        // Syncthing can hold the request open until the scan finishes.
        let response = if action == Control::Rescan {
            request.timeout(Duration::from_secs(3600))
        } else {
            request
        }
        .send()?;
        if !response.status().is_success() {
            return Err("Syncthing rejected action".into());
        }
        Ok(())
    }
}

#[derive(PartialEq, Eq)]
pub struct Folder {
    pub label: String,
    pub path: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrayState {
    Running,
    Syncing,
    Paused,
    Transition,
    Stopped,
    Error,
}

pub struct View {
    pub tray_state: TrayState,
    pub title: String,
    /// Why Syncthing cannot be started or reached.
    pub problem: Option<String>,
    details: Option<String>,
    pub folders: Vec<Folder>,
    pub paused: bool,
    pub can_rescan: bool,
}

impl View {
    pub fn disconnected(running: bool) -> Self {
        let (tray_state, title) = if running {
            (TrayState::Transition, "Connecting…")
        } else {
            (TrayState::Stopped, "Stopped")
        };
        Self {
            tray_state,
            title: title.into(),
            problem: None,
            details: None,
            folders: vec![],
            paused: false,
            can_rescan: false,
        }
    }

    pub fn online(&self) -> bool {
        self.details.is_some()
    }

    pub fn tooltip(&self) -> String {
        match self.details.as_ref().or(self.problem.as_ref()) {
            Some(details) => format!("Syncthing — {}\n{details}", self.title),
            None => format!("Syncthing — {}", self.title),
        }
    }

    /// The first menu line.
    pub fn menu_label(&self) -> &str {
        match (&self.problem, self.tray_state) {
            (Some(problem), _) => problem,
            (None, TrayState::Stopped) => "Offline",
            _ => &self.title,
        }
    }
}

fn speed(rate: f64) -> String {
    if rate >= 1048576. {
        format!("{:.1} MiB/s", rate / 1048576.)
    } else {
        format!("{:.1} KiB/s", rate / 1024.)
    }
}

#[derive(Default)]
struct Progress {
    total: u64,
    need: u64,
    done: usize,
    error: bool,
    syncing: bool,
    scanning: bool,
    pending: bool,
    paused: usize,
}

impl Progress {
    fn add(&mut self, s: &Value) {
        self.total += s["globalBytes"].as_u64().unwrap_or_default();
        let need = s["needBytes"].as_u64().unwrap_or_default();
        self.need += need;
        let state = s["state"].as_str().unwrap_or_default();
        let error = state == "error"
            || s["pullErrors"].as_u64().unwrap_or_default() > 0
            || !s["error"].as_str().unwrap_or_default().is_empty();
        self.scanning |= matches!(
            state,
            "scanning" | "scan-waiting" | "cleaning" | "clean-waiting"
        );
        self.syncing |= matches!(state, "syncing" | "sync-waiting" | "sync-preparing");
        let pending =
            state != "idle" || s["needTotalItems"].as_u64().unwrap_or_default() > 0 || need > 0;
        self.error |= error;
        self.pending |= pending;
        self.done += usize::from(!pending && !error);
    }

    fn tray_state(&self, devices_paused: bool, count: usize) -> TrayState {
        if self.error {
            TrayState::Error
        } else if devices_paused || (count > 0 && self.paused == count) {
            TrayState::Paused
        } else if self.syncing {
            TrayState::Syncing
        } else {
            TrayState::Running
        }
    }

    fn status(&self, state: TrayState) -> String {
        if self.error {
            "Folder error".into()
        } else if state == TrayState::Paused {
            "Paused".into()
        } else if self.syncing && self.need > 0 && self.total > 0 {
            let done = self.total.saturating_sub(self.need);
            format!("Syncing ({}%)", done.saturating_mul(100) / self.total)
        } else if self.syncing {
            "Syncing…".into()
        } else if self.scanning {
            "Scanning…".into()
        } else if self.pending {
            "Waiting to sync".into()
        } else if self.paused == 1 {
            "1 folder paused".into()
        } else if self.paused > 0 {
            format!("{} folders paused", self.paused)
        } else {
            "Up to date".into()
        }
    }
}

pub struct Monitor {
    api: Api,
    since: u64,
    previous: Option<(Instant, u64, u64)>,
    folders: Value,
    summaries: std::collections::HashMap<String, Value>,
    refreshed: Instant,
}

impl Monitor {
    pub fn connect() -> Result<Self> {
        let api = Api::discover()?;
        let events = api.get("events", &[("limit", "1")])?;
        let since = events[0]["id"].as_u64().unwrap_or_default();
        let folders = api.get("config/folders", &[])?;
        Ok(Self {
            api,
            since,
            previous: None,
            folders,
            summaries: Default::default(),
            refreshed: Instant::now(),
        })
    }

    pub fn invalidate(&mut self) {
        self.previous = None;
        self.summaries.clear();
    }

    pub fn wait(&mut self) -> Result<()> {
        let events = self.api.get(
            "events",
            &[("since", &self.since.to_string()), ("timeout", "2")],
        )?;
        let mut reload = self.refreshed.elapsed() >= Duration::from_secs(60);
        for event in events.as_array().ok_or("Invalid events")? {
            self.since = event["id"].as_u64().ok_or("Invalid event ID")?;
            let data = &event["data"];
            match event["type"].as_str() {
                Some("ConfigSaved" | "FolderPaused" | "FolderResumed") => reload = true,
                Some("FolderSummary") => {
                    if let Some(id) = data["folder"].as_str() {
                        self.summaries.insert(id.into(), data["summary"].clone());
                    }
                }
                Some(
                    "StateChanged" | "FolderErrors" | "LocalIndexUpdated" | "RemoteIndexUpdated",
                ) => {
                    if let Some(id) = data["folder"].as_str() {
                        self.summaries.remove(id);
                    }
                }
                _ => (),
            }
        }
        if reload {
            self.folders = self.api.get("config/folders", &[])?;
            self.summaries.clear();
            self.refreshed = Instant::now();
        }
        Ok(())
    }

    pub fn snapshot(&mut self) -> Result<View> {
        let connections = self.api.get("system/connections", &[])?;
        let peers = connections["connections"]
            .as_object()
            .ok_or("Invalid connections")?;
        let paused = !peers.is_empty() && peers.values().all(|d| d["paused"] == true);
        let connected = peers.values().filter(|d| d["connected"] == true).count();
        let total = &connections["total"];
        let down = total["inBytesTotal"].as_u64().unwrap_or_default();
        let up = total["outBytesTotal"].as_u64().unwrap_or_default();
        let now = Instant::now();
        let rates = if let Some((then, d, u)) = self.previous.replace((now, down, up)) {
            let secs = now.duration_since(then).as_secs_f64().max(0.001);
            format!(
                "↓ {}   ↑ {}",
                speed(down.saturating_sub(d) as f64 / secs),
                speed(up.saturating_sub(u) as f64 / secs)
            )
        } else {
            "↓ —   ↑ —".into()
        };
        let mut progress = Progress::default();
        let mut folders = vec![];
        for f in self.folders.as_array().ok_or("Invalid folders")? {
            let id = f["id"].as_str().ok_or("Missing ID")?;
            let label = f["label"].as_str().filter(|v| !v.is_empty()).unwrap_or(id);
            folders.push(Folder {
                label: label.into(),
                path: f["path"].as_str().ok_or("Missing path")?.into(),
            });
            if f["paused"] == true {
                progress.paused += 1;
                continue;
            }
            if let Some(summary) = self.summaries.get(id) {
                progress.add(summary);
            } else if let Ok(summary) = self.api.get("db/status", &[("folder", id)]) {
                progress.add(&summary);
                self.summaries.insert(id.into(), summary);
            } else {
                progress.error = true;
            }
        }
        let tray_state = progress.tray_state(paused, folders.len());
        let title = progress.status(tray_state);
        let details = format!(
            "{rates}\n{connected}/{} devices connected · {}/{} folders synced",
            peers.len(),
            progress.done,
            folders.len()
        );
        Ok(View {
            tray_state,
            title,
            problem: None,
            details: Some(details),
            can_rescan: folders.len() > progress.paused,
            folders,
            paused,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn rescan_posts_without_a_folder_filter() -> Result<()> {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let api = Api {
            client: Client::builder().no_proxy().build()?,
            base: local_url(&listener.local_addr()?.to_string(), false)?,
            key: "test".into(),
        };
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&socket);
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            for line in reader.lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                .unwrap();
            request
        });
        api.post(Control::Rescan)?;
        assert_eq!(server.join().unwrap(), "POST /rest/db/scan HTTP/1.1\r\n");
        Ok(())
    }

    #[test]
    fn errors_explain_themselves() -> Result<()> {
        use std::io::{Read, Write};
        let explain = |result: Result<Value>| reason(&*result.unwrap_err());
        let gui = |address: String| Gui {
            tls: false,
            address,
            apikey: "test".into(),
        };
        assert_eq!(
            reason(&*Api::new(&gui("192.168.1.5:8384".into())).err().unwrap()),
            "Web UI is on a network address"
        );
        let missing = std::path::Path::new("target/no-such-profile/config.xml");
        assert_eq!(
            reason(&*read_config(missing).err().unwrap()),
            "Syncthing config not found"
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let api = Api::new(&gui(listener.local_addr()?.to_string()))?;
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let _ = socket.read(&mut [0; 1024]).unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        });
        assert_eq!(explain(api.get("events", &[])), "API key rejected");
        server.join().unwrap();
        // The listener is closed now.
        assert_eq!(explain(api.get("events", &[])), "Web UI not responding");
        Ok(())
    }

    #[test]
    fn offline_menu_shows_the_problem() {
        let mut view = View::disconnected(false);
        assert_eq!(view.menu_label(), "Offline");
        assert_eq!(view.tooltip(), "Syncthing — Stopped");
        view.problem = Some("Syncthing not found".into());
        assert_eq!(view.menu_label(), "Syncthing not found");
        assert_eq!(view.tooltip(), "Syncthing — Stopped\nSyncthing not found");
        assert_eq!(View::disconnected(true).menu_label(), "Connecting…");
    }

    #[test]
    fn restrict_api_to_loopback() {
        assert!(local_url("example.org:8384", false).is_err());
        assert_eq!(
            local_url("0.0.0.0:8384", false).unwrap().as_str(),
            "http://127.0.0.1:8384/rest/"
        );
    }

    #[test]
    fn progress_and_priority() {
        let mut p = Progress::default();
        p.add(&json!({"state":"idle","globalBytes":50}));
        p.add(&json!({"state":"syncing","globalBytes":50,"needBytes":26}));
        assert_eq!(p.status(p.tray_state(false, 2)), "Syncing (74%)");
        assert_eq!(p.status(p.tray_state(true, 2)), "Paused");
        p.add(&json!({"state":"error"}));
        assert_eq!(p.status(p.tray_state(true, 3)), "Folder error");
    }

    #[test]
    fn tray_state_tracks_full_pause_and_process_lifetime() {
        assert_eq!(View::disconnected(false).tray_state, TrayState::Stopped);
        assert_eq!(View::disconnected(true).tray_state, TrayState::Transition);
        let mut p = Progress::default();
        assert_eq!(p.tray_state(false, 0), TrayState::Running);
        assert_eq!(p.tray_state(true, 2), TrayState::Paused);
        p.paused = 1;
        assert_eq!(p.tray_state(false, 2), TrayState::Running);
        assert_eq!(p.tray_state(false, 1), TrayState::Paused);
    }

    #[test]
    fn only_syncing_changes_the_icon_during_normal_activity() {
        let mut p = Progress::default();
        p.add(&json!({"state":"idle", "needTotalItems":1}));
        assert_eq!(p.tray_state(false, 1), TrayState::Running);
        p.add(&json!({"state":"scanning"}));
        assert_eq!(p.tray_state(false, 2), TrayState::Running);
        assert_eq!(p.status(TrayState::Running), "Scanning…");
        p.add(&json!({"state":"syncing"}));
        assert_eq!(p.tray_state(false, 3), TrayState::Syncing);
        assert_eq!(p.status(TrayState::Syncing), "Syncing…");
        assert_eq!(p.tray_state(true, 3), TrayState::Paused);
        p.add(&json!({"state":"idle","pullErrors":1}));
        assert_eq!(p.tray_state(true, 4), TrayState::Error);
    }

    #[test]
    fn all_tray_resources_load() {
        use TrayState::*;
        assert_eq!(crate::icon_id(Transition), crate::icon_id(Stopped));
        for state in [Running, Syncing, Paused, Transition, Stopped, Error] {
            crate::icon(state).unwrap();
        }
    }
}
