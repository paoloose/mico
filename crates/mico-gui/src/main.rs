//! `mico-gui`: the Mico the Micophone window.
// a window, not a console program (debug builds keep the console for their log)
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    #[cfg(target_os = "macos")]
    if needs_driver_setup() {
        return Ok(());
    }

    let options = eframe::NativeOptions {
        viewport: mico_gui::shell::main_viewport("Mico the Micophone"),
        centered: cfg!(windows),
        ..Default::default()
    };
    eframe::run_native(
        "Mico the Micophone",
        options,
        Box::new(|cc| {
            mico_gui::theme::apply(&cc.egui_ctx);
            let desktop = mico_config::Paths::from_env().desktop_file;
            let tour = !desktop.exists() || std::env::var("MICO_TOUR").as_deref() == Ok("1");
            let mut app = mico_gui::MicoApp::new(Box::new(mico_gui::SocketLink::default()))
                .with_desktop_file(desktop)
                .with_updates();
            app.show_guide = tour;
            #[cfg(windows)]
            let app = app.with_renderer(cc);
            Ok(Box::new(app))
        }),
    )
}

// Finder copies only Mico.app. The native installer adds the HAL driver and
// reopens Mico after Core Audio has restarted. Bare development builds skip this.
#[cfg(target_os = "macos")]
fn needs_driver_setup() -> bool {
    use std::{path::Path, process::Command};

    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(contents) = exe.parent().and_then(Path::parent) else {
        return false;
    };
    let package = contents.join("Resources/Install Mico.pkg");
    if !package.is_file() {
        return false;
    }
    if contents != Path::new("/Applications/Mico.app/Contents") {
        let _ = Command::new("/usr/bin/osascript")
            .args(["-e", r#"display alert "Drag Mico to Applications" message "Open Mico from Applications to set up the virtual microphone." "#])
            .status();
        return true;
    }
    let driver = Path::new("/Library/Audio/Plug-Ins/HAL/Mico Mic.driver/Contents");
    if driver.join("MacOS/MicoMic").is_file()
        && Command::new("/usr/libexec/PlistBuddy")
            .args(["-c", "Print :CFBundleVersion"])
            .arg(driver.join("Info.plist"))
            .output()
            .is_ok_and(|out| {
                out.status.success()
                    && String::from_utf8_lossy(&out.stdout).trim() == env!("CARGO_PKG_VERSION")
            })
    {
        return false;
    }
    if !Command::new("/usr/bin/open")
        .arg(package)
        .status()
        .is_ok_and(|s| s.success())
    {
        let _ = Command::new("/usr/bin/osascript")
            .args(["-e", r#"display alert "Couldn’t open Install Mico.pkg" message "See the macOS steps at mico.paoloose.site/download/ for help." "#])
            .status();
    }
    true
}
