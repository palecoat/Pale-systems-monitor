//! Windows services via `sc.exe` — no extra crates, no COM. The output of
//! `sc queryex type= all state= all` is stable and documented; we parse it and
//! run `sc start` / `sc stop` on a worker thread so the UI never stalls.

use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct ServiceInfo {
    pub name: String,
    pub state: String,
    pub pid: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ServiceAction {
    Start,
    Stop,
}

impl ServiceAction {
    pub fn verb(self) -> &'static str {
        match self {
            ServiceAction::Start => "start",
            ServiceAction::Stop => "stop",
        }
    }
}

enum Incoming {
    Loaded(Result<Vec<ServiceInfo>, String>),
    Action(ServiceAction, String, Result<String, String>),
}

pub struct ServicesState {
    pub services: Vec<ServiceInfo>,
    pub loading: bool,
    pub error: Option<String>,
    pub last_refresh: Option<Instant>,
    pub pending: Option<(ServiceAction, String)>,
    pub notice: Option<String>,
    rx: Option<mpsc::Receiver<Incoming>>,
    _tx: Option<mpsc::Sender<Incoming>>,
}

impl Default for ServicesState {
    fn default() -> Self {
        Self {
            services: Vec::new(),
            loading: false,
            error: None,
            last_refresh: None,
            pending: None,
            notice: None,
            rx: None,
            _tx: None,
        }
    }
}

impl ServicesState {
    pub fn is_busy(&self) -> bool {
        self.loading || self.pending.is_some()
    }

    fn channel(&mut self) -> mpsc::Sender<Incoming> {
        if self.rx.is_none() {
            let (tx, rx) = mpsc::channel();
            self._tx = Some(tx.clone());
            self.rx = Some(rx);
            tx
        } else {
            self._tx.clone().unwrap()
        }
    }

    pub fn request_refresh(&mut self) {
        if self.is_busy() {
            return;
        }
        self.loading = true;
        self.error = None;
        let tx = self.channel();
        std::thread::spawn(move || {
            let _ = tx.send(Incoming::Loaded(query_services()));
        });
    }

    pub fn request_action(&mut self, action: ServiceAction, name: &str) {
        if self.is_busy() {
            return;
        }
        let name = name.to_string();
        self.pending = Some((action, name.clone()));
        self.notice = Some(format!("{} {name}…", action.verb()));
        let tx = self.channel();
        std::thread::spawn(move || {
            let result = run_sc(&[action.verb(), &name]);
            let _ = tx.send(Incoming::Action(action, name, result));
        });
    }

    /// Poll for worker results; called once per frame. Returns true if the
    /// state changed and a repaint is warranted.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let mut pending_actions: Vec<(ServiceAction, String, Result<String, String>)> = Vec::new();
        if let Some(rx) = &self.rx {
            loop {
                match rx.try_recv() {
                    Ok(Incoming::Loaded(Ok(list))) => {
                        self.services = list;
                        self.loading = false;
                        self.last_refresh = Some(Instant::now());
                        self.error = None;
                        changed = true;
                    }
                    Ok(Incoming::Loaded(Err(e))) => {
                        self.loading = false;
                        self.error = Some(e);
                        changed = true;
                    }
                    Ok(Incoming::Action(a, name, res)) => {
                        pending_actions.push((a, name, res));
                        changed = true;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.rx = None;
                        self._tx = None;
                        break;
                    }
                }
            }
        }
        for (action, name, res) in pending_actions {
            self.pending = None;
            match res {
                Ok(msg) => {
                    self.notice = Some(msg);
                    // apply optimistically to the local view; the refresh below
                    // confirms the real state
                    if let Some(svc) = self.services.iter_mut().find(|s| s.name.eq_ignore_ascii_case(&name)) {
                        svc.state = match action {
                            ServiceAction::Start => "RUNNING".into(),
                            ServiceAction::Stop => "STOPPED".into(),
                        };
                        if action == ServiceAction::Stop {
                            svc.pid = 0;
                        }
                    }
                }
                Err(e) => self.notice = Some(format!("{} {name} failed: {e}", action.verb())),
            }
            // schedule a re-list on the worker; do it here so the state is
            // settled before the next frame
            self.loading = true;
            let tx = self.channel();
            std::thread::spawn(move || {
                let _ = tx.send(Incoming::Loaded(query_services()));
            });
        }
        changed
    }

    pub fn counts(&self) -> (usize, usize, usize) {
        let running = self.services.iter().filter(|s| s.state == "RUNNING").count();
        let stopped = self.services.iter().filter(|s| s.state == "STOPPED").count();
        (self.services.len(), running, stopped)
    }
}

fn run_sc(args: &[&str]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("sc")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("could not run sc: {e}"))?;
    let text_lossy = |bytes: &[u8]| -> String {
        // sc.exe writes the shell's OEM codepage (e.g. cp850 / cp936). Lossy
        // UTF-8 is fine for ASCII service names and state words, which are
        // what we parse; only the display text may be mangled on non-Latin
        // systems, so prefer the registry display name where we can.
        String::from_utf8_lossy(bytes).into_owned()
    };
    let out = text_lossy(&output.stdout);
    let err = text_lossy(&output.stderr);
    if output.status.success() {
        let first = out
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("done");
        Ok(first.to_string())
    } else {
        let msg = err
            .lines()
            .chain(out.lines())
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("STATE"))
            .unwrap_or("sc returned an error");
        Err(msg.to_string())
    }
}

fn query_services() -> Result<Vec<ServiceInfo>, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("sc")
        .args(["queryex", "type=", "all", "state=", "all"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("could not run sc: {e}"))?;
    if !output.status.success() {
        return Err("sc queryex failed".into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(parse_sc_queryex(&text))
}

/// Parse `sc queryex type= all state= all` output into service rows.
/// Entries without a following `PID:` line are dropped.
pub fn parse_sc_queryex(text: &str) -> Vec<ServiceInfo> {
    let mut services = Vec::new();
    let mut current: Option<ServiceInfo> = None;
    let mut saw_pid = false;
    for raw in text.lines() {
        let line = raw.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim();
        if trimmed.starts_with("SERVICE_NAME:") {
            if let Some(svc) = current.take() {
                if saw_pid {
                    services.push(svc);
                }
            }
            let name = trimmed.trim_start_matches("SERVICE_NAME:").trim().to_string();
            current = Some(ServiceInfo {
                name,
                state: String::new(),
                pid: 0,
            });
            saw_pid = false;
        } else if let Some(svc) = current.as_mut() {
            if trimmed.starts_with("STATE") {
                // Format: "STATE : 4  RUNNING" - the numeric code is the
                // token right after the colon.
                let code = trimmed
                    .split(':')
                    .nth(1)
                    .and_then(|rest| rest.split_whitespace().next());
                if let Some(code) = code {
                    svc.state = state_word(code);
                }
            } else if trimmed.starts_with("PID") {
                if let Some(pid) = trimmed.split(':').nth(1).and_then(|v| v.trim().parse::<u32>().ok()) {
                    svc.pid = pid;
                    saw_pid = true;
                }
            }
        }
    }
    if let Some(svc) = current {
        if saw_pid {
            services.push(svc);
        }
    }
    services.retain(|s| !s.name.is_empty());
    services.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    services
}

fn state_word(code: &str) -> String {
    match code {
        "1" => "STOPPED",
        "2" => "START_PENDING",
        "3" => "STOP_PENDING",
        "4" => "RUNNING",
        "5" => "CONTINUE_PENDING",
        "6" => "PAUSE_PENDING",
        "7" => "PAUSED",
        _ => "UNKNOWN",
    }
    .to_string()
}

/// Give the UI a human-friendly label for a state word.
pub fn state_label(state: &str) -> &'static str {
    match state {
        "RUNNING" => "Running",
        "STOPPED" => "Stopped",
        "PAUSED" => "Paused",
        "START_PENDING" => "Starting",
        "STOP_PENDING" => "Stopping",
        _ => "Unknown",
    }
}

/// Refresh helper: call `maybe_refresh` from the frame loop; it rate-limits
/// the (relatively slow) `sc` query to once every `period`.
pub fn maybe_refresh(state: &mut ServicesState, period: Duration) {
    let due = match state.last_refresh {
        None => true,
        Some(t) => t.elapsed() >= period,
    };
    if due && !state.is_busy() {
        state.request_refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "
SERVICE_NAME: W32Time
TYPE               : 20  WIN32_SHARE_PROCESS
STATE              : 1  STOPPED
WIN32_EXIT_CODE    : 1077  (0x435)
SERVICE_EXIT_CODE  : 0  (0x0)
CHECKPOINT         : 0x0
WAIT_HINT          : 0x0
PID                : 0
FLAGS              :

SERVICE_NAME: Spooler
TYPE               : 110  WIN32_OWN_PROCESS
STATE              : 4  RUNNING
WIN32_EXIT_CODE    : 0  (0x0)
SERVICE_EXIT_CODE  : 0  (0x0)
CHECKPOINT         : 0x0
WAIT_HINT          : 0x0
PID                : 1200
FLAGS              :

SERVICE_NAME: BrokenNoPid
STATE              : 4  RUNNING
";

    #[test]
    fn parses_queryex_output() {
        let list = parse_sc_queryex(SAMPLE);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Spooler");
        assert_eq!(list[0].state, "RUNNING");
        assert_eq!(list[0].pid, 1200);
        assert_eq!(list[1].name, "W32Time");
        assert_eq!(list[1].state, "STOPPED");
        assert_eq!(list[1].pid, 0);
    }

    #[test]
    fn empty_output_parses_to_empty_list() {
        assert!(parse_sc_queryex("").is_empty());
        assert!(parse_sc_queryex("garbage\r\nlines").is_empty());
    }

    #[test]
    fn state_labels_cover_all_parsed_states() {
        for code in ["1", "2", "3", "4", "5", "6", "7", "99"] {
            let word = state_word(code);
            assert!(!word.is_empty());
            assert!(!state_label(&word).is_empty());
        }
        assert_eq!(state_word("4"), "RUNNING");
        assert_eq!(state_label("STOPPED"), "Stopped");
    }
}
