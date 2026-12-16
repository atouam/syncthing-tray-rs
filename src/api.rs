use crate::Result;
use reqwest::{Url, blocking::Client, redirect::Policy};
use serde::Deserialize;
use serde_json::Value;
use std::{
    env, fs,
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
        _ => return Err("Expected a local Syncthing GUI address".into()),
    }
    Ok(url)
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
        let Config { gui } = quick_xml::de::from_str(&fs::read_to_string(dir.join("config.xml"))?)?;
        let base = local_url(&gui.address, gui.tls)?;
        let mut builder = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(6));
        if gui.tls
            && let Ok(pem) = fs::read(dir.join("https-cert.pem"))
        {
            builder = builder.tls_certs_merge([reqwest::Certificate::from_pem(&pem)?]);
        }
        Ok(Self {
            client: builder.build()?,
            base,
            key: gui.apikey,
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
    Paused,
    Transition,
    Stopped,
    Error,
}

pub struct View {
    pub tray_state: TrayState,
    pub title: String,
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
        match &self.details {
            Some(details) => format!("Syncthing — {}\n{details}", self.title),
            None => format!("Syncthing — {}", self.title),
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
    fn normal_activity_keeps_the_same_icon() {
        let mut p = Progress::default();
        p.add(&json!({"state":"idle", "needTotalItems":1}));
        assert_eq!(p.tray_state(false, 1), TrayState::Running);
        p.add(&json!({"state":"scanning"}));
        assert_eq!(p.tray_state(false, 2), TrayState::Running);
        assert_eq!(p.status(TrayState::Running), "Scanning…");
        p.add(&json!({"state":"syncing"}));
        assert_eq!(p.tray_state(false, 3), TrayState::Running);
        assert_eq!(p.status(TrayState::Running), "Syncing…");
        p.add(&json!({"state":"idle","pullErrors":1}));
        assert_eq!(p.tray_state(true, 4), TrayState::Error);
    }

    #[test]
    fn all_tray_resources_load() {
        use TrayState::*;
        assert_eq!(crate::icon_id(Transition), crate::icon_id(Stopped));
        for state in [Running, Paused, Transition, Stopped, Error] {
            crate::icon(state).unwrap();
        }
    }

    #[test]
    #[ignore = "requires isolated test profile on port 48384"]
    fn isolated_server() -> Result<()> {
        assert_eq!(
            PathBuf::from(env::var("STHOMEDIR")?),
            env::current_dir()?.join("target/test-profile")
        );
        let mut m = Monitor::connect()?;
        assert_eq!(m.api.base.as_str(), "http://127.0.0.1:48384/rest/");
        let v = m.snapshot()?;
        assert_eq!(v.folders[0].label, "Tray Test");
        assert!(v.can_rescan);
        m.api.post(Control::Rescan)?;
        println!("{}", v.tooltip());
        for cmd in [Control::Pause, Control::Resume] {
            m.api.post(cmd)?;
            m.wait()?;
            std::thread::sleep(Duration::from_millis(500));
            let view = m.snapshot()?;
            println!("{}", view.tooltip());
            assert_eq!(view.paused, cmd == Control::Pause);
        }
        let uptime = m.api.get("system/status", &[])?["uptime"]
            .as_u64()
            .ok_or("Missing uptime")?;
        m.api.post(Control::Restart)?;
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(500));
            if let Ok(status) = m.api.get("system/status", &[])
                && status["uptime"].as_u64().is_some_and(|t| t < uptime)
            {
                use crate::platform::{Action, Ui, Update, worker};
                let (actions, rx) = std::sync::mpsc::channel();
                let (tx, updates) = std::sync::mpsc::channel();
                actions.send(Action::Quit)?;
                worker(rx, Ui(tx, 0));
                assert!(matches!(updates.recv()?, Update::Quit));
                for _ in 0..30 {
                    std::thread::sleep(Duration::from_millis(200));
                    if m.api.get("system/status", &[]).is_err() {
                        return Ok(());
                    }
                }
                return Err("Quit left Syncthing running".into());
            }
        }
        Err("Restart timed out".into())
    }
}
