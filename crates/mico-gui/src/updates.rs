//! Only official installations check GitHub. Downloads are pinned to the tag
//! that was offered and verified before passing them to a native installer.
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, channel},
    },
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
    #[serde(default)]
    size: u64,
}

#[derive(Debug)]
struct Offer {
    version: Version,
    file: &'static str,
    hash: String,
    size: u64,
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
    let asset = release.assets.into_iter().find(|a| a.name == file)?;
    let digest = asset.digest?;
    let hash = digest.strip_prefix("sha256:")?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(Offer {
        version,
        file,
        hash: hash.to_ascii_lowercase(),
        size: asset.size,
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
    let status = cmd
        .status()
        .map_err(|e| io::Error::other(format!("{:?}: {e}", cmd.get_program())))?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{:?} failed ({status})",
            cmd.get_program()
        )))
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
        .args([
            "--retry",
            "2",
            "--retry-max-time",
            "60",
            "--max-time",
            "15",
            "--max-filesize",
            "2097152",
        ])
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

fn authenticate(item: &Offer, key: &str, signature: &[u8]) -> io::Result<()> {
    let invalid = || io::Error::other("Update signature verification failed");
    if key.len() != 64 || !key.is_ascii() {
        return Err(invalid());
    }
    let mut bytes = [0; 32];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&key[2 * i..2 * i + 2], 16).map_err(|_| invalid())?;
    }
    let key = ed25519_dalek::VerifyingKey::from_bytes(&bytes).map_err(|_| invalid())?;
    let signature = ed25519_dalek::Signature::from_slice(signature).map_err(|_| invalid())?;
    let message = format!(
        "mico-update-v1\nv{}\n{}\n{}\n",
        item.version, item.file, item.hash
    );
    key.verify_strict(message.as_bytes(), &signature)
        .map_err(|_| invalid())
}

#[derive(Default)]
struct Transfer {
    bytes: AtomicU64,
    cancelled: AtomicBool,
}

fn download(item: &Offer, transfer: &Transfer) -> io::Result<Download> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(item.file);
    let url = format!(
        "https://github.com/{REPO}/releases/download/v{}/{}",
        item.version, item.file
    );
    // Only a debug executable accepts a disposable test key at runtime.
    #[cfg(debug_assertions)]
    let key = std::env::var("MICO_TEST_UPDATE_PUBLIC_KEY").ok();
    #[cfg(not(debug_assertions))]
    let key: Option<String> = None;
    let key = key
        .as_deref()
        .or(option_env!("MICO_UPDATE_PUBLIC_KEY"))
        .filter(|k| !k.is_empty())
        .ok_or_else(|| {
            io::Error::other("No release verification key in this build. Install manually.")
        })?;
    let signature = curl()
        .args(["--max-time", "20", "--max-filesize", "64"])
        .arg(format!("{url}.sig"))
        .output()?;
    if !signature.status.success() {
        return Err(io::Error::other("Release signature unavailable"));
    }
    authenticate(item, key, &signature.stdout)?;
    let mut child = curl()
        .args(["--max-time", "600", "--max-filesize", "524288000", "-o"])
        .arg(&path)
        .arg(url)
        .spawn()?;
    loop {
        if transfer.cancelled.load(Ordering::Relaxed) {
            let _ = child.kill();
            child.wait()?;
            return Err(io::Error::other("Download cancelled"));
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(io::Error::other(format!("curl failed ({status})")));
            }
            break;
        }
        if let Ok(metadata) = path.metadata() {
            transfer.bytes.store(metadata.len(), Ordering::Relaxed);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    verify(&path, &item.hash)?;
    Ok(Download {
        dir,
        path,
        #[cfg(target_os = "macos")]
        version: item.version.clone(),
    })
}

struct Download {
    #[cfg(target_os = "macos")]
    version: Version,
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
fn system_install(args: [&str; 3], package: &Path) -> io::Result<()> {
    let status = command("pkexec")
        .args(args)
        .arg(package)
        .status()
        .map_err(|e| {
            io::Error::other(format!(
                "Could not run pkexec ({e}). Use the command-line installer."
            ))
        })?;
    match status.code() {
        Some(0) => Ok(()),
        Some(126) => Err(io::Error::other("Administrator approval was cancelled.")),
        Some(127) => Err(io::Error::other(
            "Authorization failed. Check the desktop authentication agent.",
        )),
        _ => Err(io::Error::other(format!(
            "{} failed ({status}). Wait for other package operations to finish or install manually.",
            args[0]
        ))),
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
        Some(DEB) => system_install(["/usr/bin/apt-get", "install", "-y"], &d.path),
        Some(RPM) => {
            let args = if Path::new("/usr/bin/dnf").is_file() {
                ["/usr/bin/dnf", "install", "-y"]
            } else {
                ["/usr/bin/zypper", "--non-interactive", "install"]
            };
            system_install(args, &d.path)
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
    run(command("/bin/sh")
        .args(["-c", include_str!("updates/macos.sh"), "mico"])
        .arg(package)
        .arg(d.dir.path())
        .arg(d.version.to_string()))
}

#[cfg(windows)]
fn install(d: Download, _: &Path) -> io::Result<()> {
    run(command("powershell.exe")
        .env("MICO_SETUP", &d.path)
        .env("MICO_SETUP_DIR", d.dir.path())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("updates/windows.ps1"),
        ]))
}

fn lock_update(dir: &Path) -> io::Result<fs::File> {
    fs::create_dir_all(dir)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("update.lock"))?;
    lock.try_lock().map_err(|e| {
        io::Error::other(format!(
            "Cannot lock update. Another window may be updating Mico ({e})."
        ))
    })?;
    Ok(lock)
}

fn prepare(root: &Path) -> io::Result<()> {
    let mut cli =
        mico_ipc::helper_command(root.join(format!("mico{}", std::env::consts::EXE_SUFFIX)));
    run(cli.args(["daemon", "update-check"])).map_err(|e| {
        io::Error::other(format!(
            "Cannot confirm audio is idle. Finish calls and save recordings. {e}"
        ))
    })
}

enum State {
    Idle,
    Available(Offer),
    Downloading(Arc<Transfer>, u64),
    Ready(Download),
    Installing,
    #[cfg(target_os = "linux")]
    Installed,
    Failed(String),
}

pub(crate) struct Updates {
    root: PathBuf,
    state: State,
    worker: Option<Receiver<State>>,
    #[cfg(target_os = "linux")]
    inode: u64,
    #[cfg(target_os = "linux")]
    directory: String,
    next_poll: Instant,
    lock: Option<fs::File>,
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
        #[cfg(target_os = "linux")]
        let directory = root.metadata().ok()?;
        let mut this = Self {
            #[cfg(target_os = "linux")]
            directory: format!("{}:{}", directory.dev(), directory.ino()),
            root,
            state: State::Idle,
            worker: None,
            #[cfg(target_os = "linux")]
            inode: exe.metadata().ok()?.ino(),
            next_poll: Instant::now(),
            lock: None,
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

    #[cfg(windows)]
    pub fn installing(&self) -> bool {
        matches!(self.state, State::Installing)
    }

    pub fn show(&mut self, ui: &mut egui::Ui, busy: bool) -> bool {
        #[cfg(target_os = "macos")]
        if self.root == Path::new("/Applications/Mico.app/Contents/MacOS")
            && Instant::now() >= self.next_poll
        {
            self.next_poll = Instant::now() + Duration::from_secs(1);
            if Path::new("/var/run/mico-installing").is_dir() && !busy {
                return true;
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
                    self.state = State::Failed("Update worker stopped unexpectedly.".into());
                    self.worker = None;
                }
                Err(_) => {}
            }
        }
        #[cfg(target_os = "linux")]
        if self.worker.is_none()
            && matches!(self.state, State::Idle | State::Available(_))
            && Instant::now() >= self.next_poll
        {
            self.next_poll = Instant::now() + Duration::from_secs(4);
            if self.replaced() && !busy {
                let Ok(lock) = lock_update(&mico_config::Paths::from_env().state_dir) else {
                    return false;
                };
                self.lock = Some(lock);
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
        #[cfg(target_os = "linux")]
        if matches!(self.state, State::Installed) && !busy {
            if self.replaced()
                && command("/bin/sh")
                    .args(["-c", include_str!("updates/restart.sh"), "mico-restart"])
                    .arg(std::process::id().to_string())
                    .arg(&self.root)
                    .arg(&self.directory)
                    .spawn()
                    .is_ok()
            {
                self.state = State::Idle;
                return true;
            }
            self.state = State::Failed("Could not restart Mico. Reopen it manually.".into());
        }
        if matches!(
            self.state,
            State::Idle | State::Available(_) | State::Failed(_)
        ) {
            self.lock = None;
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
                            std::mem::replace(&mut self.state, State::Idle)
                    {
                        match lock_update(&mico_config::Paths::from_env().state_dir) {
                            Ok(lock) => {
                                self.lock = Some(lock);
                                let transfer = Arc::new(Transfer::default());
                                self.state = State::Downloading(transfer.clone(), item.size);
                                self.work(move || {
                                    let result = download(&item, &transfer);
                                    if transfer.cancelled.load(Ordering::Relaxed) {
                                        State::Available(item)
                                    } else {
                                        result.map_or_else(
                                            |e| State::Failed(format!("Download failed. {e}")),
                                            State::Ready,
                                        )
                                    }
                                });
                            }
                            Err(e) => self.state = State::Failed(e.to_string()),
                        }
                    }
                    if ui.button("Later").clicked() && matches!(self.state, State::Available(_)) {
                        self.state = State::Idle;
                    }
                }
                State::Downloading(transfer, size) => {
                    ui.spinner();
                    let bytes = transfer.bytes.load(Ordering::Relaxed);
                    if *size > 0 {
                        ui.add(
                            egui::ProgressBar::new(bytes as f32 / *size as f32)
                                .desired_width(170.0)
                                .show_percentage(),
                        );
                    }
                    ui.label(format!(
                        "Downloading and verifying Mico… {:.1} MiB",
                        bytes as f64 / 1048576.0
                    ));
                    if ui.button("Cancel").clicked() {
                        transfer.cancelled.store(true, Ordering::Relaxed);
                    }
                }
                State::Ready(_) if !busy => {
                    if let State::Ready(d) = std::mem::replace(&mut self.state, State::Installing) {
                        let root = self.root.clone();
                        self.work(
                            move || match prepare(&root).and_then(|()| install(d, &root)) {
                                Err(e) => {
                                    State::Failed(format!("Installation cancelled or failed. {e}"))
                                }
                                #[cfg(target_os = "linux")]
                                Ok(()) => State::Installed,
                                #[cfg(not(target_os = "linux"))]
                                Ok(()) => State::Idle,
                            },
                        );
                    }
                }
                State::Ready(_) => {
                    ui.label(
                        "Waiting for audio status, calls and unsaved recordings before updating.",
                    );
                    if ui.button("Cancel").clicked() {
                        self.state = State::Idle;
                    }
                }
                #[cfg(target_os = "linux")]
                State::Installed if busy => {
                    ui.label(
                        "Waiting for audio status, calls and unsaved recordings before restart.",
                    );
                }
                State::Failed(reason) => {
                    ui.label(reason);
                    if ui.button("Check again").clicked() {
                        let root = self.root.clone();
                        self.state = State::Idle;
                        self.work(move || {
                            artifact(&root)
                                .and_then(check)
                                .map_or(State::Idle, State::Available)
                        });
                    }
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
                size: 3,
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
    fn signature_binds_version_platform_and_digest() {
        use ed25519_dalek::{Signer, SigningKey};
        let signing = SigningKey::from_bytes(&[7; 32]);
        let key = signing
            .verifying_key()
            .to_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let mut item = offer(release("v999.10.0"), "app").unwrap();
        let signature = signing
            .sign(format!("mico-update-v1\nv999.10.0\napp\n{}\n", item.hash).as_bytes())
            .to_bytes();
        authenticate(&item, &key, &signature).unwrap();
        assert!(authenticate(&item, &key, &signature[..63]).is_err());
        assert!(authenticate(&item, &"00".repeat(32), &signature).is_err());
        item.version.patch += 1;
        assert!(authenticate(&item, &key, &signature).is_err());
        item.version.patch -= 1;
        item.file = "different";
        assert!(authenticate(&item, &key, &signature).is_err());
        item.file = "app";
        item.hash = "00".repeat(32);
        assert!(authenticate(&item, &key, &signature).is_err());
    }

    #[test]
    fn update_lock_releases_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let guard = lock_update(dir.path()).unwrap();
        assert!(lock_update(dir.path()).is_err());
        drop(guard);
        lock_update(dir.path()).unwrap();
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
