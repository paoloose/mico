//! Commit the selected scene and the outgoing edits only after daemon acknowledgement.
use crate::{
    MicoApp,
    desktop::{Desktop, NodePos},
    theme,
};
use mico_graph::Graph;
use mico_ipc::Request;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Scene {
    graph: Graph,
    routing: BTreeMap<String, NodePos>,
    widths: BTreeMap<String, f32>,
    heights: BTreeMap<String, f32>,
    collapsed: BTreeSet<String>,
    view: Option<[f32; 4]>,
    collections: BTreeMap<String, String>,
    player_sounds: BTreeMap<String, String>,
    board: Option<String>,
}
impl Scene {
    fn capture(graph: &Graph, d: &Desktop) -> Self {
        Self {
            graph: graph.clone(),
            routing: d.routing.clone(),
            widths: d.widths.clone(),
            heights: d.heights.clone(),
            collapsed: d.collapsed.clone(),
            view: d.patch_view,
            collections: d.collections.clone(),
            player_sounds: d.player_sounds.clone(),
            board: d.last_board.clone(),
        }
    }
}

#[derive(Default)]
pub(crate) struct Session {
    name: String,
    rename: bool,
    copy: bool,
    pub pending: Option<(Scene, Scene, String)>,
}

impl MicoApp {
    pub(crate) fn scenes_menu(&mut self, ui: &mut egui::Ui) {
        let active = self.desktop.active_scene.clone();
        let title = format!("Scene: {active}");
        let button = ui
            .add_sized([144., 24.], egui::Button::new(&title).truncate())
            .on_hover_text(title);
        if button.clicked() {
            self.scenes.name.clear();
            self.scenes.rename = false;
            self.scenes.copy = false;
        }
        egui::Popup::from_toggle_button_response(&button)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(260.);
                let Some(g) = self.patch.graph().cloned() else {
                    return;
                };
                if self.patch.busy() || self.scenes.pending.is_some() {
                    ui.spinner();
                    return;
                }
                let busy = self.recorder.take.is_some()
                    || g.boards().any(|n| !self.now_playing.ids(&n.id).is_empty());
                let mut switch = None;
                let mut delete = None;
                let mut names: Vec<_> = self.desktop.scenes.keys().cloned().collect();
                if !names.contains(&active) {
                    names.insert(0, active.clone());
                }
                egui::ScrollArea::vertical()
                    .max_height(175.)
                    .show(ui, |ui| {
                        for name in names {
                            ui.horizontal(|ui| {
                                let current = name == active;
                                if ui
                                    .add_enabled(
                                        current || !busy,
                                        egui::Button::selectable(current, &name)
                                            .truncate()
                                            .min_size(egui::vec2(222., 24.)),
                                    )
                                    .clicked()
                                    && !current
                                {
                                    switch =
                                        Some((name.clone(), self.desktop.scenes[&name].clone()));
                                }
                                if !current {
                                    ui.menu_button("…", |ui| {
                                        if ui.button("Delete scene").clicked() {
                                            delete = Some(name.clone());
                                            ui.close();
                                        }
                                    });
                                }
                            });
                        }
                    });
                if let Some(name) = delete {
                    self.desktop.scenes.remove(&name);
                    self.save_desktop();
                }
                if busy {
                    ui.label(theme::caption(
                        "Finish recording and playback to switch scenes.",
                    ));
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(!self.scenes.rename, "New scene")
                        .clicked()
                    {
                        self.scenes.rename = false;
                        self.scenes.name.clear();
                    }
                    if ui
                        .selectable_label(self.scenes.rename, "Rename current")
                        .clicked()
                    {
                        self.scenes.rename = true;
                        self.scenes.name = active.clone();
                    }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.scenes.name)
                        .hint_text("Scene name")
                        .desired_width(f32::INFINITY),
                );
                if !self.scenes.rename {
                    ui.checkbox(&mut self.scenes.copy, "Copy current studio");
                }
                let name = self.scenes.name.trim().to_owned();
                let valid =
                    !name.is_empty() && name != active && !self.desktop.scenes.contains_key(&name);
                if ui
                    .add_enabled(
                        valid && (self.scenes.rename || !busy),
                        egui::Button::new(if self.scenes.rename {
                            "Rename"
                        } else {
                            "Create"
                        }),
                    )
                    .clicked()
                {
                    if self.scenes.rename {
                        self.desktop.scenes.remove(&active);
                        self.desktop
                            .scenes
                            .insert(name.clone(), Scene::capture(&g, &self.desktop));
                        self.desktop.active_scene = name;
                        self.save_desktop();
                        ui.close();
                    } else {
                        let next = if self.scenes.copy {
                            Scene::capture(&g, &self.desktop)
                        } else {
                            Scene::capture(&mico_graph::studio_graph(), &Desktop::default())
                        };
                        switch = Some((name, next));
                    }
                }
                if let Some((name, scene)) = switch {
                    self.link.send(Request::RecallScene {
                        base_revision: g.revision,
                        graph: scene.graph.clone(),
                    });
                    self.scenes.pending = Some((Scene::capture(&g, &self.desktop), scene, name));
                    ui.close();
                }
            });
    }

    pub(crate) fn finish_scene(&mut self) {
        let Some((previous, s, name)) = self.scenes.pending.take() else {
            return;
        };
        self.patch.clear();
        let d = &mut self.desktop;
        d.scenes.insert(d.active_scene.clone(), previous.clone());
        d.scenes.insert(name.clone(), s.clone());
        d.previous_scene_name = Some(std::mem::replace(&mut d.active_scene, name));
        d.previous_scene = Some(previous);
        d.routing = s.routing;
        d.widths = s.widths;
        d.heights = s.heights;
        d.collapsed = s.collapsed;
        d.patch_view = s.view;
        d.collections = s.collections;
        d.player_sounds = s.player_sounds;
        d.last_board = s.board;
        self.patch.collapsed = d.collapsed.clone();
        self.patch.view = egui::Rect::ZERO;
        if let Some([a, b, c, e]) = s.view {
            self.patch.view = egui::Rect::from_min_max(egui::pos2(a, b), egui::pos2(c, e));
        }
        self.save_desktop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scenes_survive_restart_without_recursive_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("desktop.toml");
        let mut d = Desktop::default();
        let graph = mico_graph::default_graph();
        d.scenes.insert("Call".into(), Scene::capture(&graph, &d));
        d.previous_scene = Some(Scene::capture(&graph, &d));
        d.save(&path).unwrap();
        assert_eq!(d, Desktop::load(&path));
    }
}
