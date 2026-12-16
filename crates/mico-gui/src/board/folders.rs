//! Browse folders without importing until the user chooses files. Filesystem work
//! runs off the frame thread, including OS discovery and the native dialog.
use crate::theme::Hint as _;
use crate::{MicoApp, icons::Icon, link::is_audio, theme};
use egui::{RichText, Ui};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::mpsc,
};

#[derive(Default)]
pub(crate) struct Browser {
    pub open: bool,
    path: PathBuf,
    location: String,
    error: Option<String>,
    destination: String,
    query: String,
    rows: Vec<(PathBuf, bool)>,
    selected: BTreeSet<PathBuf>,
    pending: Option<mpsc::Receiver<Result<Option<Directory>, String>>>,
}
struct Directory {
    path: PathBuf,
    rows: Vec<(PathBuf, bool)>,
    bookmark: bool,
}

fn music_directory() -> Option<PathBuf> {
    #[cfg(windows)]
    let configured = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("powershell")
            .args(["-NoProfile","-Command","[Console]::OutputEncoding = [Text.Encoding]::UTF8; [Environment]::GetFolderPath('MyMusic')"])
            .creation_flags(0x0800_0000).output().ok()
    };
    #[cfg(target_os = "linux")]
    let configured = std::process::Command::new("xdg-user-dir")
        .arg("MUSIC")
        .output()
        .ok();
    #[cfg(any(windows, target_os = "linux"))]
    if let Some(out) = configured.filter(|o| o.status.success()) {
        let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        if path.is_absolute() && path.is_dir() && Some(&path) != std::env::home_dir().as_ref() {
            return Some(path);
        }
    }
    std::env::home_dir().map(|home| home.join("Music"))
}

fn list(path: PathBuf, bookmark: bool) -> Result<Directory, String> {
    let mut rows = vec![];
    for file in std::fs::read_dir(&path)
        .map_err(|e| format!("{} · {e}", path.display()))?
        .flatten()
    {
        let p = file.path();
        if file.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let folder = p.is_dir();
        if folder || is_audio(&p) && p.is_file() {
            rows.push((p, folder));
        }
    }
    rows.sort_by_cached_key(|(p, folder)| (!folder, label(p).to_lowercase()));
    Ok(Directory {
        path,
        rows,
        bookmark,
    })
}

fn label(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

impl Browser {
    fn load(&mut self, path: Option<PathBuf>, choose: bool, bookmark: bool) {
        let (tx, rx) = mpsc::channel();
        self.open = true;
        self.error = None;
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let path = if choose {
                crate::recording::choose_folder(path)
            } else {
                Ok(path.or_else(music_directory))
            };
            let _ = tx.send(path.and_then(|p| p.map(|p| list(p, bookmark)).transpose()));
        });
    }
}

impl MicoApp {
    pub(crate) fn browse_folder(&mut self, path: PathBuf) {
        self.board.browser.load(Some(path), false, true);
        self.view = crate::shell::View::Board(self.default_board().unwrap_or_default());
    }

    pub(crate) fn browse_button(&mut self) {
        let b = &mut self.board.browser;
        b.open = true;
        let path = (!b.path.as_os_str().is_empty()).then(|| b.path.clone());
        b.load(path, false, false);
    }

    pub(crate) fn folders(&mut self, ui: &mut Ui) {
        let mut b = std::mem::take(&mut self.board.browser);
        if let Some(rx) = &b.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(80));
                }
                other => {
                    b.pending = None;
                    match other {
                        Ok(Ok(Some(dir))) => {
                            b.location = dir.path.display().to_string();
                            b.path = dir.path.clone();
                            b.rows = dir.rows;
                            b.selected.clear();
                            b.query.clear();
                            if dir.bookmark && !self.desktop.music_folders.contains(&dir.path) {
                                self.desktop.music_folders.push(dir.path);
                                self.save_desktop();
                            }
                        }
                        Ok(Err(e)) => b.error = Some(e),
                        Err(_) => self.toast("Could not open the folder"),
                        _ => {}
                    }
                }
            }
        }

        if !self.board.names.contains(&b.destination) {
            b.destination.clear();
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 28.;
            if ui.button("Back to sounds").clicked() {
                b.open = false;
                b.selected.clear();
            }
            ui.separator();
            ui.label(RichText::new("Add to").color(theme::DIM));
            egui::ComboBox::from_id_salt("import-collection")
                .width(128.)
                .truncate()
                .selected_text(if b.destination.is_empty() {
                    "Unsorted"
                } else {
                    &b.destination
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut b.destination, String::new(), "Unsorted");
                    for bank in &self.board.names {
                        ui.selectable_value(&mut b.destination, bank.clone(), bank);
                    }
                });
            let add = if b.selected.is_empty() {
                "Add selected".into()
            } else {
                format!("Add selected ({})", b.selected.len())
            };
            if ui
                .add_enabled(
                    !b.selected.is_empty() && b.pending.is_none(),
                    egui::Button::new(add),
                )
                .clicked()
            {
                self.board.active = b.destination.clone();
                self.import(std::mem::take(&mut b.selected).into_iter().collect());
                self.board.active.clear();
                self.board.query.clear();
                self.board.collapsed.remove(if b.destination.is_empty() {
                    super::UNFILED
                } else {
                    &b.destination
                });
                b.open = false;
            }
            if !b.selected.is_empty() && ui.button("Clear selection").clicked() {
                b.selected.clear();
            }
        });
        ui.add_space(8.);
        let wide = ui.available_width() >= 560.;
        if wide {
            egui::Panel::left("library-locations")
                .exact_size(180.)
                .resizable(false)
                .frame(egui::Frame::new().fill(theme::CARD).inner_margin(8))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("location-list")
                        .show(ui, |ui| self.places(ui, &mut b));
                });
        } else {
            ui.menu_button("Locations", |ui| self.places(ui, &mut b));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(egui::Margin {
                left: 12,
                ..Default::default()
            }))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = 28.;
                    if ui
                        .add_enabled(b.path.parent().is_some(), egui::Button::new("Up"))
                        .hint("Go to parent folder")
                        .clicked()
                        && let Some(parent) = b.path.parent()
                    {
                        b.load(Some(parent.to_owned()), false, false);
                    }
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut b.location)
                            .hint_text("Folder path")
                            .align(egui::Align2::LEFT_CENTER)
                            .desired_width((ui.available_width() - 70.).max(80.)),
                    );
                    if ui.button("Go").clicked()
                        || field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        b.load(Some(PathBuf::from(&b.location)), false, true);
                    }
                });
                if let Some(error) = &b.error {
                    ui.label(RichText::new(error).color(theme::WARN));
                }
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut b.query)
                            .hint_text("Search this folder")
                            .align(egui::Align2::LEFT_CENTER)
                            .desired_width(160.),
                    );
                    ui.add(egui::Label::new(RichText::new(label(&b.path)).strong()).truncate())
                        .hint(b.path.display().to_string());
                });
                ui.separator();
                b.contents(ui);
            });
        self.board.browser = b;
    }

    fn places(&mut self, ui: &mut Ui, b: &mut Browser) {
        ui.label(theme::caption("Locations"));
        if folder_button(ui, "Music", false)
            .hint("Your system Music folder")
            .clicked()
        {
            b.load(None, false, false);
        }
        if let Some(home) = std::env::home_dir()
            && folder_button(ui, "Home", b.path == home).clicked()
        {
            b.load(Some(home), false, false);
        }
        ui.add_space(10.);
        ui.label(theme::caption("Saved folders"));
        if ui
            .add(egui::Button::image_and_text(
                Icon::Plus.image(ui, theme::accent(), 14.),
                "Open folder…",
            ))
            .clicked()
        {
            b.load(
                (!b.path.as_os_str().is_empty()).then(|| b.path.clone()),
                true,
                true,
            );
        }
        for path in self.desktop.music_folders.clone() {
            let r =
                folder_button(ui, &label(&path), path == b.path).hint(path.display().to_string());
            if r.clicked() {
                b.load(Some(path.clone()), false, false);
            }
            r.context_menu(|ui| {
                if ui.button("Forget folder").clicked() {
                    self.desktop.music_folders.retain(|p| p != &path);
                    self.save_desktop();
                    ui.close();
                }
            });
        }
    }
}

fn folder_button(ui: &mut Ui, name: &str, selected: bool) -> egui::Response {
    let icon = Icon::Import.image(ui, theme::accent(), 16.);
    ui.add(
        egui::Button::selectable(selected, (icon, name))
            .selected(selected)
            .frame_when_inactive(false)
            .min_size(egui::vec2(ui.available_width(), 28.))
            .truncate(),
    )
}

impl Browser {
    fn contents(&mut self, ui: &mut Ui) {
        if self.pending.is_some() {
            ui.spinner();
            return;
        }
        let query = self.query.trim().to_lowercase();
        let rows: Vec<_> = self
            .rows
            .iter()
            .filter(|(p, _)| query.is_empty() || label(p).to_lowercase().contains(&query))
            .collect();
        if rows.is_empty() {
            ui.label(RichText::new("No matching folders or media files").color(theme::DIM));
        }
        let mut next = None;
        let open = egui::ScrollArea::vertical()
            .id_salt(("media-files", &self.path, &query))
            .auto_shrink([false, false]);
        open.show_rows(ui, 28., rows.len(), |ui, range| {
            for i in range {
                let (path, is_folder) = rows[i];
                let title = label(path);
                if *is_folder {
                    if folder_button(ui, &title, false)
                        .hint(path.display().to_string())
                        .clicked()
                    {
                        next = Some(path.clone());
                    }
                } else {
                    let mut on = self.selected.contains(path);
                    ui.scope(|ui| {
                        ui.spacing_mut().interact_size.y = 28.;
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                        if ui
                            .checkbox(&mut on, title)
                            .hint(path.display().to_string())
                            .changed()
                        {
                            if on {
                                self.selected.insert(path.clone());
                            } else {
                                self.selected.remove(path);
                            }
                        }
                    });
                }
            }
        });
        if let Some(path) = next {
            self.load(Some(path), false, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browser_lists_only_directories_and_supported_media() {
        let tmp = tempfile::tempdir().unwrap();
        for name in [".hidden.wav", "a.M4A", "b.mp4", "notes.txt"] {
            std::fs::write(tmp.path().join(name), []).unwrap();
        }
        std::fs::create_dir(tmp.path().join("Songs")).unwrap();
        let listing = list(tmp.path().to_owned(), true).unwrap();
        assert_eq!(
            listing
                .rows
                .iter()
                .map(|(p, _)| label(p))
                .collect::<Vec<_>>(),
            ["Songs", "a.M4A", "b.mp4"]
        );
    }
}
