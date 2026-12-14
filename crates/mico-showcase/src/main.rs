//! Headless Linux film renderer. The shipped application needs no EGL context here.
#[cfg(target_os = "linux")]
mod audio;
#[cfg(target_os = "linux")]
mod film;
#[cfg(target_os = "linux")]
mod overlays;
#[cfg(target_os = "linux")]
mod render;
#[cfg(target_os = "linux")]
#[path = "../../mico-gui/examples/support/mod.rs"]
mod support;

#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    render::run()
}
#[cfg(not(target_os = "linux"))]
fn main() {
    panic!("Generate showcase media on Linux")
}
