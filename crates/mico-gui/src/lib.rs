//! The Mico desktop window (egui). The binary is `mico-gui`; the library exists so the UI can
//! be tested with a mock daemon connection.

pub mod app;
pub mod desktop;
pub mod diagnostics;
pub mod effects;
pub mod library;
pub mod link;
mod scenes;
pub mod shell;
pub mod theme;

pub use app::MicoApp;
pub use link::{DaemonLink, Incoming, LinkState, SocketLink};

mod app_icons;
mod board;
mod emoji;
mod icons;
mod meter_views;
mod mix;
mod now_playing;
mod patch;
mod player;
mod recording;
mod settings;
#[cfg(windows)]
mod software_renderer;
mod soundboard;
mod updates;
mod welcome;
mod widgets;

/// Opens a link or file with the desktop's default app: `open` on macOS, the shell's handler
/// on Windows, `xdg-open` elsewhere.
pub(crate) fn open_external(target: &str) -> std::io::Result<()> {
    if cfg!(windows) {
        return std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", target])
            .spawn()
            .map(drop);
    }
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(drop)
}

#[cfg(feature = "showcase")]
impl MicoApp {
    pub fn showcase_playbacks(&mut self, playing: Vec<mico_ipc::PlaybackInfo>) {
        self.now_playing.frame(playing);
    }
}
