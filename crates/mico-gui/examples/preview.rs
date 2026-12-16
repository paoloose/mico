//! The window with made-up data and no daemon, for working on the look:
//! `cargo run -p mico-gui --example preview [-- MODE]`.
//!
//! Use `stale` for a version mismatch and `review` to show the recording player.
//! Modes: `voice` (Voice Tweaker), `live` (two apps on air), `muted`, `off`, `nofx` (no effects), `apps` (an
//! application source on the Patch), `meter` (a Meter module on the microphone; `scope`, `spectrum`, `spectrogram` or `stereo` for its other
//! views), `keys` (a Keyboard module), `adder` (an Adder grouping two cables), `lfo` (an LFO on a plugin control), `player` (a Player with a
//! selected sound), `spawn` (the add menu open), `board` (the Soundboard
//! tab), `settings` (the Settings tab), `session` (Session details), `inspector` (the first
//! plugin in its own window), `editor` (pad editor), `missingmic` (Windows endpoint unavailable),
//! `library` (the plugin library window, reading the real registry through the `mico` CLI).
//! Choose `classic` or `glacier` to preview the alternate color themes.
//! Combine them with commas, e.g.
//! `live,spawn`. The fixtures: two devices, five clips (one playing), two Input Sensitivity
//! instances with different thresholds (the second bypassed). Edits on the Patch apply to a
//! fake daemon in memory; nothing here touches the sound server.

mod support;
use mico_gui::MicoApp;
use support::plugin_list;
struct Preview {
    app: MicoApp,
    edit: Option<String>,
}

impl eframe::App for Preview {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.app.draw(ui);
        if !self.app.clips.is_empty()
            && let Some(id) = self.edit.take()
        {
            self.app.edit_clip(&id);
        }
    }
}

fn main() -> eframe::Result {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let modes: Vec<String> = arg.split(',').map(str::to_string).collect();
    let options = eframe::NativeOptions {
        viewport: mico_gui::shell::main_viewport("Mico the Micophone (preview)"),
        ..Default::default()
    };
    eframe::run_native(
        "mico-preview",
        options,
        Box::new(move |cc| {
            mico_gui::theme::apply(&cc.egui_ctx);
            let mut app = MicoApp::new(Box::new(support::fixture(&modes, None)));
            for mode in &modes {
                match mode.as_str() {
                    "spawn" => {
                        app.fx.plugins = Some(plugin_list());
                        app.open_add_menu(egui::pos2(520.0, 160.0));
                    }
                    "session" => app.session_open = true,
                    // runs the real `mico plugin catalog` (MICO_CLI_BIN, MICO_HOME apply)
                    "library" => app.open_library(&cc.egui_ctx),
                    "inspector" => {
                        app.fx.inspectors.insert("B".into());
                    }
                    "guide" => app.show_guide = true,
                    "mix" | "controls" => app.view = mico_gui::shell::View::Controls,
                    "player" => {
                        app.desktop
                            .player_sounds
                            .insert("player-1".into(), "t2".into());
                    }
                    "board" => app.view = mico_gui::shell::View::Board("board".into()),
                    "classic" => app.desktop.theme = mico_gui::theme::Palette::Classic,
                    "glacier" => app.desktop.theme = mico_gui::theme::Palette::Glacier,
                    "settings" => app.view = mico_gui::shell::View::Settings,
                    _ => {}
                }
            }
            let edit = modes.iter().any(|m| m == "editor").then(|| "2".to_string());
            Ok(Box::new(Preview { app, edit }))
        }),
    )
}
