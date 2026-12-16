//! Browse folders without importing until the user chooses files. Filesystem work
//! runs off the frame thread, including OS discovery and the native dialog.
use crate::theme::Hint as _;
use crate::{MicoApp, link::is_audio, theme};
use egui::{RichText, Ui};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::mpsc,
};

#[derive(Default)]
pub(crate) struct Browser {
    pub open: bool,
    path: String,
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

    pub(crate) fn browse_button(&mut self, ui: &mut Ui) {
        let b = &mut self.board.browser;
        if ui
            .selectable_label(b.open, "Browse folders")
            .hint("Explore Music or open another folder. Only selected files are copied.")
            .clicked()
        {
            b.open = !b.open;
            if b.open && b.path.is_empty() {
                b.load(None, false, false);
            }
        }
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
                            b.path = dir.path.display().to_string();
                            b.rows = dir.rows;
                            b.selected.clear();
                            b.query.clear();
                            if dir.bookmark && !self.desktop.music_folders.contains(&dir.path) {
                                self.desktop.music_folders.push(dir.path);
                                self.save_desktop();
                            }
                        }
                        Ok(Err(e)) => self.toast(e),
                        Err(_) => self.toast("Could not open the folder"),
                        _ => {}
                    }
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Music").clicked() {
                b.load(None, false, false);
            }
            if ui.button("Open folder…").clicked() {
                b.load(Some(PathBuf::from(&b.path)), true, true);
            }
            for path in self.desktop.music_folders.clone() {
                let r = ui
                    .selectable_label(path == Path::new(&b.path), label(&path))
                    .hint(path.display().to_string());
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
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Up").clicked()
                && let Some(parent) = Path::new(&b.path).parent()
            {
                b.load(Some(parent.to_owned()), false, false);
            }
            let field = ui.add(
                egui::TextEdit::singleline(&mut b.path)
                    .hint_text("Folder path")
                    .align(egui::Align2::LEFT_CENTER)
                    .desired_width((ui.available_width() - 60.).max(80.)),
            );
            if ui.button("Go").clicked()
                || field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                b.load(Some(PathBuf::from(&b.path)), false, true);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut b.query)
                    .hint_text("Search this folder")
                    .align(egui::Align2::LEFT_CENTER)
                    .desired_width(150.),
            );
            if ui
                .add_enabled(
                    !b.selected.is_empty(),
                    egui::Button::new(format!(
                        "Add {} to {}",
                        b.selected.len(),
                        super::bank_label(self.board.import_collection())
                    )),
                )
                .clicked()
            {
                self.import(std::mem::take(&mut b.selected).into_iter().collect());
                b.open = false;
                if self.board.active == super::FAVORITES {
                    self.board.active.clear();
                }
            }
            if ui.button("Back to sounds").clicked() {
                b.open = false;
            }
        });
        ui.separator();
        if b.pending.is_some() {
            ui.spinner();
        } else {
            let query = b.query.trim().to_lowercase();
            let rows: Vec<_> = b
                .rows
                .iter()
                .filter(|(p, _)| query.is_empty() || label(p).to_lowercase().contains(&query))
                .collect();
            if rows.is_empty() {
                ui.label(RichText::new("No matching folders or media files").color(theme::DIM));
            }
            let mut next = None;
            egui::ScrollArea::vertical()
                .id_salt("music-browser")
                .max_height(380.)
                .show_rows(ui, 26., rows.len(), |ui, range| {
                    for i in range {
                        let (p, folder) = rows[i];
                        if *folder {
                            if crate::icons::Icon::Import.button(ui, &label(p)).clicked() {
                                next = Some(p.clone());
                            }
                        } else {
                            let mut on = b.selected.contains(p);
                            if ui
                                .add(egui::Checkbox::new(&mut on, label(p)))
                                .hint(p.display().to_string())
                                .changed()
                            {
                                if on {
                                    b.selected.insert(p.clone());
                                } else {
                                    b.selected.remove(p);
                                }
                            }
                        }
                    }
                });
            if let Some(path) = next {
                b.load(Some(path), false, false);
            }
        }
        self.board.browser = b;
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
