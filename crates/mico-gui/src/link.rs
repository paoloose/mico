//! Connection to the daemon, behind a trait so the UI can be tested with a mock.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use mico_config::Paths;
use mico_ipc::{Client, ClientError, Event, GraphInfo, Request, Response, SharedClient, Topic};

const CLIENT: &str = concat!("mico-gui/", env!("CARGO_PKG_VERSION"));

/// Connection state shown in the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkState {
    Connecting,
    Connected {
        backend: String,
    },
    Disconnected(String),
    Incompatible(String),
    /// The user turned Mico off: the daemon is stopped and Mico Mic does not exist.
    Off,
}

/// Something that happened on the connection.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Event(Event),
    Reply(Response),
    GraphApplied(Result<GraphInfo, String>),
    /// The `apply_graph` was refused because the patch changed meanwhile.
    GraphConflict,
    Error(String),
}

/// What the UI needs from a daemon connection.
pub trait DaemonLink {
    /// Fire-and-forget request; the reply arrives through [`DaemonLink::poll`].
    fn send(&mut self, req: Request);
    /// Everything received since the last call (also drives reconnection).
    fn poll(&mut self) -> Vec<Incoming>;
    fn state(&self) -> LinkState;
    /// Turns Mico on (starts the daemon) or off (stops it, which removes Mico Mic).
    fn set_power(&mut self, on: bool);
    fn keep_running(&mut self) -> Result<(), String> {
        Ok(())
    }
}

struct Pending {
    reply: mpsc::Receiver<Result<Response, ClientError>>,
    apply_graph: bool,
}

/// The real connection over the Unix socket, with automatic reconnect and daemon start.
pub struct SocketLink {
    socket: PathBuf,
    client: Option<SharedClient>,
    connecting: Option<mpsc::Receiver<Result<Client, ClientError>>>,
    events: Option<mpsc::Receiver<Event>>,
    pending: Vec<Pending>,
    apply_send_error: Option<String>,
    state: LinkState,
    next_attempt: Instant,
    startup_until: Option<Instant>,
    /// False after the user turned Mico off: no automatic daemon start until turned on.
    wanted: bool,
}

impl std::fmt::Debug for SocketLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SocketLink")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Default for SocketLink {
    fn default() -> Self {
        Self::new(Paths::from_env().socket())
    }
}

impl SocketLink {
    pub fn new(socket: PathBuf) -> Self {
        Self {
            socket,
            client: None,
            connecting: None,
            events: None,
            pending: Vec::new(),
            apply_send_error: None,
            state: LinkState::Connecting,
            next_attempt: Instant::now(),
            startup_until: None,
            wanted: true,
        }
    }

    fn try_connect(&mut self) -> Vec<Incoming> {
        // The socket can be bound for several seconds before audio setup
        // finishes. Never block a frame waiting for the Hello reply.
        let Some(rx) = &self.connecting else {
            let (tx, rx) = mpsc::channel();
            let socket = self.socket.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Client::connect(&socket, CLIENT));
            });
            self.connecting = Some(rx);
            return Vec::new();
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return Vec::new(),
            Err(mpsc::TryRecvError::Disconnected) => Err(ClientError::Closed),
        };
        self.connecting = None;
        match result {
            Ok(c) => {
                let backend = c.welcome().backend.clone();
                let (client, events) = c.into_shared();
                if let Ok(rx) = client.send(Request::Subscribe {
                    topics: vec![Topic::State, Topic::Meters, Topic::Voices],
                }) {
                    self.pending.push(Pending {
                        reply: rx,
                        apply_graph: false,
                    });
                }
                if let Ok(rx) = client.send(Request::GetGraph) {
                    self.pending.push(Pending {
                        reply: rx,
                        apply_graph: false,
                    });
                }
                self.startup_until = None;
                self.client = Some(client);
                self.events = Some(events);
                // started by someone else (e.g. `mico play`) while we were off
                self.wanted = true;
                self.state = LinkState::Connected { backend };
                Vec::new()
            }
            Err(ClientError::NotRunning(_)) if !self.wanted => {
                self.state = LinkState::Off;
                self.next_attempt = Instant::now() + Duration::from_secs(1);
                Vec::new()
            }
            Err(ClientError::Incompatible(why)) => {
                self.startup_until = None;
                self.state = LinkState::Incompatible(why);
                self.next_attempt = Instant::now() + Duration::from_secs(3);
                Vec::new()
            }
            Err(ClientError::NotRunning(_)) if self.wanted && self.startup_until.is_none() => {
                self.startup_until = Some(Instant::now() + Duration::from_secs(15));
                if let Err(err) = start_daemon() {
                    self.state = LinkState::Disconnected(format!("Cannot start micod: {err}"));
                    self.next_attempt = Instant::now() + Duration::from_secs(15);
                    return Vec::new();
                }
                self.state = LinkState::Connecting;
                self.next_attempt = Instant::now() + Duration::from_millis(300);
                Vec::new()
            }
            Err(_) if self.startup_until.is_some_and(|d| Instant::now() < d) => {
                self.state = LinkState::Connecting;
                self.next_attempt = Instant::now() + Duration::from_millis(200);
                Vec::new()
            }
            Err(e) => {
                self.state = LinkState::Disconnected(e.to_string());
                self.next_attempt = Instant::now() + Duration::from_secs(1);
                Vec::new()
            }
        }
    }
}

impl DaemonLink for SocketLink {
    fn send(&mut self, req: Request) {
        let apply_graph = matches!(
            req,
            Request::ApplyGraph { .. } | Request::RecallScene { .. }
        );
        if let Some(c) = &self.client {
            match c.send(req) {
                Ok(reply) => self.pending.push(Pending { reply, apply_graph }),
                Err(error) => {
                    if apply_graph {
                        self.apply_send_error = Some(error.to_string());
                    }
                    self.client = None;
                }
            }
        } else if apply_graph {
            self.apply_send_error = Some("Connect to Mico before applying routing changes".into());
        }
    }

    fn poll(&mut self) -> Vec<Incoming> {
        let mut out = Vec::new();
        if let Some(error) = self.apply_send_error.take() {
            out.push(Incoming::GraphApplied(Err(error)));
        }
        // Drain the terminal event before discarding a disconnected socket.
        if let Some(ev) = &self.events {
            while let Ok(e) = ev.try_recv() {
                if matches!(e, Event::TurningOff) {
                    self.wanted = false;
                }
                out.push(Incoming::Event(e));
            }
        }
        if !self.wanted && self.client.is_some() {
            self.client = None;
            self.events = None;
            self.state = LinkState::Off;
            self.next_attempt = Instant::now() + Duration::from_secs(2);
        }
        if self.client.as_ref().is_some_and(|c| !c.is_alive()) {
            self.client = None;
            self.events = None;
            self.state = if self.wanted {
                LinkState::Connecting
            } else {
                LinkState::Off
            };
            self.next_attempt = Instant::now() + Duration::from_millis(500);
            self.startup_until = None;
        }
        if self.client.is_none() && Instant::now() >= self.next_attempt {
            out.extend(self.try_connect());
        }
        self.pending
            .retain(|pending| match pending.reply.try_recv() {
                Ok(Ok(Response::Graph(graph))) if pending.apply_graph => {
                    out.push(Incoming::GraphApplied(Ok(graph)));
                    false
                }
                Ok(Ok(_)) if pending.apply_graph => {
                    out.push(Incoming::GraphApplied(Err(
                        "Mico returned an unexpected routing reply".into(),
                    )));
                    false
                }
                Ok(Ok(r)) => {
                    out.push(Incoming::Reply(r));
                    false
                }
                Ok(Err(e)) => {
                    let conflict = matches!(&e, mico_ipc::ClientError::Daemon(body)
                        if body.code == mico_ipc::ErrorCode::Conflict);
                    out.push(if pending.apply_graph && conflict {
                        Incoming::GraphConflict
                    } else if pending.apply_graph {
                        Incoming::GraphApplied(Err(e.to_string()))
                    } else {
                        Incoming::Error(e.to_string())
                    });
                    false
                }
                Err(mpsc::TryRecvError::Empty) => true,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if pending.apply_graph {
                        out.push(Incoming::GraphApplied(Err(
                            "Connection lost while applying routing".into(),
                        )));
                    }
                    false
                }
            });
        out
    }

    fn state(&self) -> LinkState {
        self.state.clone()
    }

    fn keep_running(&mut self) -> Result<(), String> {
        self.client
            .as_ref()
            .ok_or("Mico is disconnected")?
            .request(Request::KeepRunning, Duration::from_secs(2))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn set_power(&mut self, on: bool) {
        self.connecting = None;
        if on && matches!(self.state, LinkState::Incompatible(_)) {
            // Only replace a daemon after the user explicitly requests it. Recheck
            // first in case another window already performed the upgrade.
            self.wanted = true;
            self.state = LinkState::Connecting;
            let socket = self.socket.clone();
            let (tx, rx) = mpsc::channel();
            self.connecting = Some(rx);
            self.next_attempt = Instant::now();
            std::thread::spawn(move || {
                let result = (|| {
                    match Client::connect(&socket, CLIENT) {
                        Err(ClientError::Incompatible(_)) => mico_ipc::client::shutdown(&socket)?,
                        other => return other,
                    }
                    let until = Instant::now() + Duration::from_secs(5);
                    loop {
                        std::thread::sleep(Duration::from_millis(150));
                        match Client::connect(&socket, CLIENT) {
                            Err(
                                ClientError::Incompatible(_)
                                | ClientError::Closed
                                | ClientError::Io(_),
                            ) if Instant::now() < until => continue,
                            other => return other,
                        }
                    }
                })();
                let _ = tx.send(result);
            });
            return;
        }
        if on {
            self.wanted = true;
            self.startup_until = None;
            self.state = LinkState::Connecting;
            self.next_attempt = Instant::now();
            return;
        }
        self.wanted = false;
        if let Some(c) = self.client.take() {
            // wait briefly for the reply so the request is not lost if the window exits now
            let _ = c.request(Request::Shutdown, Duration::from_millis(500));
        }
        self.events = None;
        self.pending.clear();
        self.state = LinkState::Off;
        // give the daemon time to exit before looking for it again
        self.next_attempt = Instant::now() + Duration::from_secs(2);
    }
}

/// A GUI launch must not start a persistent user service. The daemon tracks
/// GUI connections so that a crashed window also releases the virtual device.
fn start_daemon() -> std::io::Result<()> {
    let name = format!("micod{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::current_exe()?.with_file_name(&name);
    let mut cmd = mico_ipc::helper_command(if path.exists() {
        path
    } else {
        PathBuf::from(name)
    });
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::{CREATE_NO_WINDOW, NORMAL_PRIORITY_CLASS};
        // Do not inherit the software renderer's reduced priority.
        cmd.creation_flags((CREATE_NO_WINDOW | NORMAL_PRIORITY_CLASS).0);
    }
    cmd.env("MICO_GUI_MANAGED", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    let mut child = crate::software_renderer::spawn_daemon(&mut cmd)?;
    #[cfg(not(windows))]
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// The AppleScript that asks for audio files on macOS and prints one POSIX path per line.
const MAC_CHOOSER: &str = r#"set picked to choose file with prompt "Add clips" of type {"public.audio", "public.movie"} with multiple selections allowed
set out to ""
repeat with f in picked
set out to out & POSIX path of f & linefeed
end repeat
return out"#;

/// The PowerShell that asks for audio files on Windows (the system's open dialog) and prints
/// one path per line, in UTF-8.
const WINDOWS_CHOOSER: &str = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
Add-Type -AssemblyName System.Windows.Forms; \
$d = New-Object System.Windows.Forms.OpenFileDialog; \
$d.Title = 'Add clips'; $d.Multiselect = $true; \
$d.Filter = 'Media|*.wav;*.mp3;*.ogg;*.oga;*.flac;*.m4a;*.mp4;*.m4v;*.mov;*.webm;*.mkv;*.avi;*.wmv'; \
if ($d.ShowDialog() -eq 'OK') { $d.FileNames }";

/// Opens a native file chooser: the system one on macOS and Windows, zenity/kdialog/qarma
/// elsewhere when available. Returns None when no chooser exists (the window then explains
/// drag and drop).
pub fn pick_audio_files() -> Option<Vec<PathBuf>> {
    if cfg!(windows) {
        #[cfg(windows)]
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-STA", "-Command", WINDOWS_CHOOSER]);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // no console window
        let o = cmd.output().ok()?;
        return Some(
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(PathBuf::from)
                .collect(),
        );
    }
    if cfg!(target_os = "macos") {
        // cancelling makes osascript fail with nothing on stdout: no files
        let o = std::process::Command::new("osascript")
            .args(["-e", MAC_CHOOSER])
            .output()
            .ok()?;
        return Some(
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(PathBuf::from)
                .collect(),
        );
    }
    let filters = "*.wav *.mp3 *.ogg *.oga *.flac *.m4a *.mp4 *.m4v *.mov *.mkv *.webm *.avi *.wmv";
    let filters = format!("{filters} {}", filters.to_uppercase());
    let tries: [(&str, Vec<String>); 3] = [
        (
            "zenity",
            vec![
                "--file-selection".into(),
                "--multiple".into(),
                "--separator=\n".into(),
                "--title=Add clips".into(),
                format!("--file-filter=Media | {filters}"),
            ],
        ),
        (
            "qarma",
            vec![
                "--file-selection".into(),
                "--multiple".into(),
                "--separator=\n".into(),
            ],
        ),
        (
            "kdialog",
            vec![
                "--getopenfilename".into(),
                ".".into(),
                format!("Media ({filters})"),
                "--multiple".into(),
                "--separate-output".into(),
            ],
        ),
    ];
    for (prog, args) in tries {
        match std::process::Command::new(prog).args(&args).output() {
            Ok(o) => {
                let files = String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(PathBuf::from)
                    .collect();
                return Some(files);
            }
            Err(_) => continue,
        }
    }
    None
}

/// Whether a dropped file looks like audio.
pub fn is_audio(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "wav"
                | "mp3"
                | "ogg"
                | "oga"
                | "flac"
                | "m4a"
                | "mp4"
                | "m4v"
                | "mov"
                | "mkv"
                | "webm"
                | "avi"
                | "wmv"
        )
    })
}
