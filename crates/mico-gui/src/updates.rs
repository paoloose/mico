//! Only official installations check GitHub. Downloads are pinned to the tag
//! that was offered and verified before passing them to a native installer.
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

const REPO: &str = "paoloose/mico-the-micophone";
const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
}

#[derive(Debug)]
struct Offer {
    version: Version,
    file: &'static str,
    hash: String,
}

fn offer(release: Release, file: &'static str) -> Option<Offer> {
    let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
    if release.draft
        || release.prerelease
        || !version.pre.is_empty()
        || !version.build.is_empty()
        || version
            .cmp_precedence(&Version::parse(CURRENT).ok()?)
            .is_le()
    {
        return None;
    }
    let digest = release
        .assets
        .into_iter()
        .find(|a| a.name == file)?
        .digest?;
    let hash = digest.strip_prefix("sha256:")?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(Offer {
        version,
        file,
        hash: hash.to_ascii_lowercase(),
    })
}

fn command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    cmd.stdin(std::process::Stdio::null());
    cmd
}

fn run(cmd: &mut Command) -> io::Result<()> {
    if cmd.status()?.success() {
        Ok(())
    } else {
        Err(io::Error::other("command failed"))
    }
}

fn curl() -> Command {
    let mut c = command(if cfg!(windows) { "curl.exe" } else { "curl" });
    c.args([
        "-q",
        "-fsSL",
        "--proto",
        "=https",
        "--connect-timeout",
        "8",
        "-A",
        concat!("Mico/", env!("CARGO_PKG_VERSION")),
    ]);
    c
}

fn check(file: &'static str) -> Option<Offer> {
    let output = curl()
        .args(["--max-time", "15", "--max-filesize", "2097152"])
        .arg(format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    offer(serde_json::from_slice(&output.stdout).ok()?, file)
}

fn verify(path: &Path, hash: &str) -> io::Result<()> {
    let mut digest = Sha256::new();
    use std::io::Read;
    let mut input = fs::File::open(path)?;
    let mut buffer = [0; 16384];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
    }
    let actual: String = digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if actual != hash {
        return Err(io::Error::other("release checksum mismatch"));
    }
    Ok(())
}

fn download(item: Offer) -> io::Result<Download> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(item.file);
    run(curl()
        .args(["--max-time", "600", "--max-filesize", "524288000", "-o"])
        .arg(&path)
        .arg(format!(
            "https://github.com/{REPO}/releases/download/v{}/{}",
            item.version, item.file
        )))?;
    verify(&path, &item.hash)?;
    Ok(Download { dir, path })
}

struct Download {
    dir: tempfile::TempDir,
    path: PathBuf,
}

#[cfg(target_os = "linux")]
const TAR: &str = "mico-linux-x86_64.tar.gz";
#[cfg(target_os = "linux")]
const DEB: &str = "mico-linux-amd64.deb";
#[cfg(target_os = "linux")]
const RPM: &str = "mico-linux-x86_64.rpm";

fn artifact(root: &Path) -> Option<&'static str> {
    #[cfg(target_os = "linux")]
    {
        if !cfg!(target_arch = "x86_64") || !root.join("SHA256SUMS").is_file() {
            return None;
        }
        if root == Path::new("/usr/lib/mico") {
            if run(command("dpkg-query").args(["-S", "/usr/lib/mico/mico-gui"])).is_ok() {
                return Some(DEB);
            }
            if run(command("rpm").args(["-qf", "/usr/lib/mico/mico-gui"])).is_ok() {
                return Some(RPM);
            }
            return None;
        }
        root.join("install.sh").is_file().then_some(TAR)
    }
    #[cfg(target_os = "macos")]
    {
        (root == Path::new("/Applications/Mico.app/Contents/MacOS")).then_some("mico-macos.dmg")
    }
    #[cfg(windows)]
    {
        root.join("unins000.exe")
            .is_file()
            .then_some(if cfg!(target_arch = "aarch64") {
                "mico-windows-arm64-setup.exe"
            } else {
                "mico-windows-x86_64-setup.exe"
            })
    }
}

#[cfg(target_os = "linux")]
fn install(d: Download, root: &Path) -> io::Result<()> {
    match artifact(root) {
        Some(TAR) => {
            run(command("tar")
                .arg("-xzf")
                .arg(&d.path)
                .arg("-C")
                .arg(d.dir.path()))?;
            let mut cmd = command("sh");
            cmd.arg(d.dir.path().join("mico/install.sh")).arg("--local");
            if root.ends_with("lib/mico")
                && root.parent().and_then(Path::parent).is_some_and(|p| {
                    p.join("bin/mico-gui").read_link().ok() == Some(root.join("mico-gui"))
                })
            {
                cmd.env("MICO_PREFIX", root.parent().unwrap().parent().unwrap());
            } else {
                cmd.arg(root);
            }
            run(&mut cmd)
        }
        Some(DEB) => run(command("pkexec")
            .args(["/usr/bin/apt-get", "install", "-y"])
            .arg(d.path)),
        Some(RPM) => {
            let args = if Path::new("/usr/bin/dnf").is_file() {
                ["/usr/bin/dnf", "install", "-y"]
            } else {
                ["/usr/bin/zypper", "--non-interactive", "install"]
            };
            run(command("pkexec").args(args).arg(d.path))
        }
        _ => Err(io::Error::other("installation changed")),
    }
}

// The native installers close and relaunch Mico themselves. Wait in a
// separate process so they retain their media until setup finishes.
#[cfg(target_os = "macos")]
fn install(d: Download, _: &Path) -> io::Result<()> {
    let mount = d.dir.path().join("disk");
    fs::create_dir(&mount)?;
    run(command("/usr/bin/hdiutil")
        .args(["attach", "-readonly", "-nobrowse", "-mountpoint"])
        .arg(&mount)
        .arg(&d.path))?;
    // Open a writable copy and release the disk image before Installer starts.
    let package = d.dir.path().join("Install Mico.pkg");
    let copied = fs::copy(mount.join("Install Mico.pkg"), &package);
    if let Err(err) = run(command("/usr/bin/hdiutil").arg("detach").arg(&mount)) {
        // Never recursively remove a temporary directory with a mounted volume.
        let _ = d.dir.keep();
        return Err(err);
    }
    copied?;
    fs::remove_dir(mount)?;
    fs::remove_file(d.path)?;
    command("/bin/sh")
        .args([
            "-c",
            r#"/usr/bin/open -W "$1"; unlink "$1" && rmdir "$2""#,
            "mico",
        ])
        .arg(package)
        .arg(d.dir.path())
        .spawn()?;
    let _ = d.dir.keep();
    Ok(())
}

#[cfg(windows)]
fn install(d: Download, _: &Path) -> io::Result<()> {
    command("powershell.exe").env("MICO_SETUP", &d.path).args(["-NoProfile","-NonInteractive","-Command",r#"
        try { Start-Process -FilePath $env:MICO_SETUP -ArgumentList '/SILENT','/NORESTART','/MICORESTART=1' -Wait -ErrorAction Stop }
        finally { Remove-Item -LiteralPath $env:MICO_SETUP; [IO.Directory]::Delete((Split-Path $env:MICO_SETUP)) }
    "#]).spawn()?;
    let _ = d.dir.keep();
    Ok(())
}

enum State {
    Idle,
    Available(Offer),
    Downloading,
    Ready(Download),
    Installing,
    Installed,
    Failed,
}

pub(crate) struct Updates {
    root: PathBuf,
    state: State,
    worker: Option<Receiver<State>>,
    #[cfg(target_os = "linux")]
    inode: u64,
    next_poll: Instant,
}

impl Updates {
    pub fn start() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        let root = exe.parent()?.to_owned();
        if !root
            .join(format!("mico{}", std::env::consts::EXE_SUFFIX))
            .is_file()
        {
            return None;
        }
        #[cfg(target_os = "linux")]
        use std::os::unix::fs::MetadataExt;
        #[cfg(target_os = "linux")]
        if !root.join("SHA256SUMS").is_file() {
            return None;
        }
        let mut this = Self {
            root,
            state: State::Idle,
            worker: None,
            #[cfg(target_os = "linux")]
            inode: exe.metadata().ok()?.ino(),
            next_poll: Instant::now(),
        };
        let path = this.root.clone();
        this.work(move || {
            artifact(&path)
                .and_then(check)
                .map_or(State::Idle, State::Available)
        });
        Some(this)
    }

    fn work(&mut self, task: impl FnOnce() -> State + Send + 'static) {
        let (tx, rx) = channel();
        self.worker = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(task());
        });
    }

    // For external DEB, RPM and portable upgrades, wait for the whole payload
    // to match its new manifest before switching processes.
    #[cfg(target_os = "linux")]
    fn replaced(&self) -> bool {
        use std::os::unix::fs::MetadataExt;
        self.root
            .join("mico-gui")
            .metadata()
            .is_ok_and(|m| m.ino() != self.inode)
            && self.root.join("SHA256SUMS").exists()
    }

    pub fn show(&mut self, ui: &mut egui::Ui, busy: bool) -> bool {
        #[cfg(target_os = "macos")]
        if self.root == Path::new("/Applications/Mico.app/Contents/MacOS")
            && Instant::now() >= self.next_poll
        {
            self.next_poll = Instant::now() + Duration::from_secs(1);
            if Path::new("/var/run/mico-installing").is_dir() {
                if !busy {
                    return true;
                }
            } else if matches!(self.state, State::Installed) {
                self.state = State::Idle;
            }
        }
        if let Some(rx) = &self.worker {
            match rx.try_recv() {
                Ok(state) => {
                    self.state = state;
                    self.worker = None;
                    self.next_poll = Instant::now() + Duration::from_secs(5);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.state = State::Failed;
                    self.worker = None;
                }
                Err(_) => {}
            }
        }
        #[cfg(target_os = "linux")]
        if self.worker.is_none() && Instant::now() >= self.next_poll {
            self.next_poll = Instant::now() + Duration::from_secs(4);
            if self.replaced() && !busy {
                let root = self.root.clone();
                self.work(move || {
                    if run(command("sha256sum").current_dir(&root).args([
                        "--quiet",
                        "-c",
                        "SHA256SUMS",
                    ]))
                    .is_ok()
                    {
                        State::Installed
                    } else {
                        State::Idle
                    }
                });
                self.state = State::Installing;
            }
        }
        if matches!(self.state, State::Installed) && !busy {
            #[cfg(target_os = "linux")]
            {
                if self.replaced()
                    && command("/bin/sh")
                        .args([
                            "-c",
                            r#"
                        while kill -0 "$1" 2>/dev/null; do sleep 0.2; done
                        "$2/mico" daemon stop
                        exec "$2/mico-gui"
                    "#,
                            "mico-restart",
                        ])
                        .arg(std::process::id().to_string())
                        .arg(&self.root)
                        .spawn()
                        .is_ok()
                {
                    self.state = State::Idle;
                    return true;
                }
                self.state = State::Failed;
            }
            #[cfg(windows)]
            if Instant::now() >= self.next_poll {
                self.state = State::Idle;
            }
        }
        if matches!(self.state, State::Idle) {
            return false;
        }
        egui::Panel::top("updates").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| match &self.state {
                State::Available(item) => {
                    ui.label(format!("Mico {} is available", item.version));
                    if ui.button("Update and restart").clicked()
                        && let State::Available(item) =
                            std::mem::replace(&mut self.state, State::Downloading)
                    {
                        self.work(move || download(item).map_or(State::Failed, State::Ready));
                    }
                    if ui.button("Later").clicked() && matches!(self.state, State::Available(_)) {
                        self.state = State::Idle;
                    }
                }
                State::Downloading => {
                    ui.spinner();
                    ui.label("Downloading and verifying Mico…");
                }
                State::Ready(_) if !busy => {
                    if let State::Ready(d) = std::mem::replace(&mut self.state, State::Installing) {
                        let root = self.root.clone();
                        self.work(move || {
                            install(d, &root).map_or(State::Failed, |_| State::Installed)
                        });
                    }
                }
                State::Ready(_) | State::Installed if busy => {
                    ui.label("Finish your call and save your recording to restart Mico.");
                    if matches!(self.state, State::Ready(_)) && ui.button("Cancel").clicked() {
                        self.state = State::Idle;
                    }
                }
                State::Failed => {
                    ui.label("Update couldn't finish.");
                    if ui.button("Download manually").clicked() {
                        let _ = crate::open_external(&format!(
                            "https://github.com/{REPO}/releases/latest"
                        ));
                    }
                    if ui.button("Dismiss").clicked() {
                        self.state = State::Idle;
                    }
                }
                _ => {
                    ui.spinner();
                    ui.label("Installing Mico…");
                }
            });
        });
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.to_owned(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: "app".into(),
                digest: Some(format!("sha256:{}", "ab".repeat(32))),
            }],
        }
    }
    #[test]
    fn only_newer_stable_tag_with_matching_digest() {
        let next = "v999.10.0";
        assert!(offer(release(next), "app").is_some());
        for tag in [
            "v0.0.0",
            "v999.10.0-beta",
            "v999.10.0+local",
            "v1/../../evil",
            &format!("v{CURRENT}"),
        ] {
            assert!(offer(release(tag), "app").is_none());
        }
        assert!(offer(release(next), "another arch").is_none());
        let mut r = release(next);
        r.draft = true;
        assert!(offer(r, "app").is_none());
        let mut r = release(next);
        r.assets[0].digest = None;
        assert!(offer(r, "app").is_none());
    }
    #[test]
    fn verify_download_before_install() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("asset");
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        fs::write(&path, b"abc").unwrap();
        verify(&path, expected).unwrap();
        fs::write(&path, b"abd").unwrap();
        assert!(verify(&path, expected).is_err());
    }
}
