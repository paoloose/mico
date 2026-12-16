//! Each player selects one sound from the shared library. A selection never
//! starts playback or moves the clip out of a collection.
use crate::theme::Hint as _;
use egui::Ui;
use mico_graph::{Graph, Node};
use mico_ipc::{Request, Transport};

use crate::{MicoApp, now_playing::stamp, theme};

impl MicoApp {
    pub(crate) fn player_body(&mut self, ui: &mut Ui, graph: &Graph, node: &Node) {
        let board = &node.id;
        self.gain_bar(ui, node, "Level");
        self.port_meter(ui, graph, node, "out", true, "level");
        let current = self.desktop.player_sounds.get(board).cloned();
        let selected = current
            .as_deref()
            .and_then(|id| self.clips.iter().find(|c| c.id == id))
            .cloned();
        let mut next = None;
        let mut query = ui
            .data(|d| d.get_temp::<String>(ui.scope_id().with(("player-search", board))))
            .unwrap_or_default();
        let query_id = ui.scope_id().with(("player-search", board));
        let width = ui.available_width();
        let selector = egui::ComboBox::from_id_salt(("player-sound", board))
            .width(width)
            .truncate()
            .selected_text(
                selected
                    .as_ref()
                    .map_or("Choose a sound…", |c| c.name.as_str()),
            )
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                let field = ui.add(
                    egui::TextEdit::singleline(&mut query)
                        .hint_text("Search all sounds")
                        .align(egui::Align2::LEFT_CENTER)
                        .desired_width((width - 20.).max(100.)),
                );
                if !field.has_focus() && !ui.input(|i| i.pointer.any_down()) {
                    field.request_focus();
                }
                let search = query.trim().to_lowercase();
                let mut found = false;
                for c in &self.clips {
                    if !c.name.to_lowercase().contains(&search)
                        && !c.bank.to_lowercase().contains(&search)
                    {
                        continue;
                    }
                    found = true;
                    let r = ui.add(
                        egui::Button::selectable(current.as_ref() == Some(&c.id), &c.name)
                            .truncate(),
                    );
                    if r.hint(format!("{} · {}", c.name, stamp(c.duration_secs)))
                        .clicked()
                    {
                        next = Some(c.id.clone());
                        query.clear();
                        ui.close();
                    }
                }
                if !found {
                    ui.label(theme::caption("No matching sounds"));
                }
            });
        selector.response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "Choose a sound…")
        });
        ui.data_mut(|d| d.insert_temp(query_id, query));
        let playing = self.now_playing.ids(board);
        if let Some(id) = next
            && current.as_ref() != Some(&id)
        {
            for playback in playing {
                self.link.send(Request::Transport {
                    playback,
                    action: Transport::Stop,
                });
            }
            self.desktop.player_sounds.insert(board.clone(), id);
            self.save_desktop();
            return;
        }
        if let Some(clip) = selected {
            if clip.loaded {
                for request in self.now_playing.track(ui, board, &clip) {
                    self.link.send(request);
                }
            } else {
                ui.label(theme::caption("Track unavailable"));
            }
        } else if self.clips.is_empty() {
            ui.label(theme::caption("Add music in Sound Library."));
        } else {
            ui.label(theme::caption("Choose a backing track or loop."));
        }
    }
}
