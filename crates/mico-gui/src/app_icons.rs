//! Resolve a stable audio application identity once, keeping the texture after
//! the playback stream disappears. Never execute a desktop entry or launch an app.
use crate::theme::Hint as _;
use egui::{TextureHandle, Ui, Vec2};
use mico_graph::Application;
use std::{collections::HashMap, process::Command, thread::JoinHandle};

enum Entry {
    Loading(JoinHandle<Option<Vec<u8>>>),
    Ready(Option<TextureHandle>),
}

#[derive(Default)]
pub(crate) struct Icons(HashMap<String, Entry>);

fn decode(ui: &Ui, png: &[u8]) -> Option<TextureHandle> {
    let image = eframe::icon_data::from_png_bytes(png).ok()?;
    let pixels = egui::ColorImage::from_rgba_unmultiplied(
        [image.width as usize, image.height as usize],
        &image.rgba,
    );
    Some(
        ui.ctx()
            .load_texture("application", pixels, egui::TextureOptions::LINEAR),
    )
}

impl Icons {
    pub fn show(&mut self, ui: &mut Ui, app: &Application) {
        let entry = self.0.entry(app.id.clone()).or_insert_with(|| {
            // Deterministic even on the headless film builder, which has no icon theme.
            #[cfg(feature = "showcase")]
            if app.id == "app:Spotify" {
                return Entry::Ready(decode(ui, include_bytes!("../assets/spotify.png")));
            }
            let app = app.clone();
            Entry::Loading(std::thread::spawn(move || resolve(&app)))
        });
        if matches!(entry,Entry::Loading(t) if t.is_finished())
            && let Entry::Loading(task) = std::mem::replace(entry, Entry::Ready(None))
        {
            *entry = Entry::Ready(task.join().ok().flatten().and_then(|png| decode(ui, &png)));
        }
        let (rect, r) = ui.allocate_exact_size(Vec2::splat(20.), egui::Sense::hover());
        r.hint(&app.name);
        if let Entry::Ready(Some(tex)) = entry {
            egui::Image::from_texture(&*tex).paint_at(ui, rect);
        } else {
            if matches!(entry, Entry::Loading(_)) {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
            ui.painter().rect_filled(rect, 5., crate::theme::CONTROL);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                app.name
                    .chars()
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .to_string(),
                egui::FontId::proportional(13.),
                crate::theme::TEXT,
            );
        }
    }
}

fn resolve(app: &Application) -> Option<Vec<u8>> {
    let id = app.id.split_once(':').map_or(app.id.as_str(), |(_, id)| id);
    let mut cmd = command();
    if let Ok(output) = cmd
        .env("MICO_ICON_NAME", &app.name)
        .env("MICO_ICON_ID", id)
        .output()
        && output.status.success()
        && output.stdout.starts_with(b"\x89PNG")
    {
        return Some(output.stdout);
    }
    #[cfg(target_os = "linux")]
    for name in [id.to_owned(), app.name.to_lowercase()] {
        if !name
            .chars()
            .all(|c| c.is_alphanumeric() || ".-_".contains(c))
        {
            continue;
        }
        for dir in [
            "icons/hicolor/48x48/apps",
            "icons/hicolor/64x64/apps",
            "icons/hicolor/128x128/apps",
            "pixmaps",
        ] {
            if let Ok(png) = std::fs::read(format!("/usr/share/{dir}/{name}.png")) {
                return Some(png);
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn command() -> Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new("powershell");
    cmd.creation_flags(0x0800_0000).args(["-NoProfile","-NonInteractive","-Command",r#"
        Add-Type -AssemblyName System.Drawing
        $name=$env:MICO_ICON_NAME
        foreach ($p in Get-Process) {
            if (!$p.Path -or $p.Path.StartsWith('\\')) {continue}
            if ($p.ProcessName -eq $name -or $p.FileVersionInfo.FileDescription -eq $name -or $p.FileVersionInfo.ProductName -eq $name) {
                $icon=[Drawing.Icon]::ExtractAssociatedIcon($p.Path)
                if ($icon) {
                    $icon.ToBitmap().Save([Console]::OpenStandardOutput(),[Drawing.Imaging.ImageFormat]::Png)
                    break
                }
            }
        }
    "#]);
    cmd
}

#[cfg(target_os = "macos")]
fn command() -> Command {
    let mut cmd = Command::new("osascript");
    cmd.args(["-l","JavaScript","-e",r#"
        ObjC.import('AppKit')
        const ws = $.NSWorkspace.sharedWorkspace
        const name = $.NSProcessInfo.processInfo.environment.objectForKey('MICO_ICON_NAME')
        const path = ws.fullPathForApplication(name)
        if (path.js) {
            const bitmap = $.NSBitmapImageRep.imageRepWithData(ws.iconForFile(path).TIFFRepresentation)
            $.NSFileHandle.fileHandleWithStandardOutput.writeData(bitmap.representationUsingTypeProperties(4, $({})))
        }
    "#]);
    cmd
}

#[cfg(not(any(target_os = "macos", windows)))]
fn command() -> Command {
    let mut cmd = Command::new("/usr/bin/python3");
    cmd.args(["-I","-c",r#"
import gi, os, sys
gi.require_version("Gtk","3.0")
from gi.repository import Gio, Gtk
name, ident = os.environ['MICO_ICON_NAME'], os.environ['MICO_ICON_ID']
keys = {name.casefold(), ident.casefold()}
theme = Gtk.IconTheme.get_default() or Gtk.IconTheme.new()
def emit(info):
    if info:
        try:
            sys.stdout.buffer.write(info.load_icon().save_to_bufferv("png", [], [])[1])
            sys.exit(0)
        except Exception:
            pass
for app in Gio.AppInfo.get_all():
    fields = (app.get_name(), app.get_display_name(), os.path.basename(app.get_executable() or ''), (app.get_id() or '').removesuffix('.desktop'))
    if app.get_icon() and any((s or '').casefold() in keys for s in fields):
        emit(theme.lookup_by_gicon(app.get_icon(), 48, Gtk.IconLookupFlags.FORCE_SIZE))
for key in [ident, name, ident.lower(), name.lower()]:
    if '/' not in key:
        emit(theme.lookup_icon(key, 48, Gtk.IconLookupFlags.FORCE_SIZE))
"#]);
    cmd
}
