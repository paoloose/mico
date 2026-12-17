//! Browsing snapshots is local. Only Go live changes the daemon graph.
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
    selection: Option<String>,
    copy: bool,
    pub pending: Option<(Scene, Scene, String)>,
}

impl MicoApp {
    pub(crate) fn scenes_menu(&mut self, ui: &mut egui::Ui) {
        let active = &self.desktop.active_scene;
        let title = format!("Scene: {active}");
        let button = ui
            .add_sized([132., 24.], egui::Button::new(&title).truncate())
            .on_hover_text(title);
        // A user may already have saved a snapshot called Default.
        let default = if self.desktop.scenes.contains_key("Default") {
            "Factory default"
        } else {
            "Default"
        };
        if button.clicked() {
            self.scenes.selection = Some(active.clone());
        }
        egui::Popup::from_toggle_button_response(&button)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(282.);
                let Some(g) = self.patch.graph().cloned() else {
                    return;
                };
                if self.patch.busy() || self.scenes.pending.is_some() {
                    ui.spinner();
                    return;
                }
                ui.label(theme::caption("New scene"));
                ui.checkbox(&mut self.scenes.copy, "Copy current studio");
                let basic = Scene::capture(&mico_graph::studio_graph(), &Desktop::default());
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.scenes.name)
                            .hint_text("Scene name")
                            .desired_width(195.),
                    );
                    let name = self.scenes.name.trim().to_owned();
                    if ui
                        .add_enabled(
                            !name.is_empty()
                                && name != default
                                && !self.desktop.scenes.contains_key(&name),
                            egui::Button::new("Save"),
                        )
                        .clicked()
                    {
                        self.desktop.scenes.insert(
                            name.clone(),
                            if self.scenes.copy {
                                Scene::capture(&g, &self.desktop)
                            } else {
                                basic.clone()
                            },
                        );
                        self.scenes.copy = false;
                        self.scenes.selection = Some(name);
                        self.scenes.name.clear();
                        self.save_desktop();
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(160.)
                    .show(ui, |ui| {
                        if ui
                            .selectable_label(
                                self.scenes.selection.as_deref() == Some(default),
                                default,
                            )
                            .clicked()
                        {
                            self.scenes.selection = Some(default.into());
                        }
                        for name in self.desktop.scenes.keys() {
                            if ui
                                .add(
                                    egui::Button::selectable(
                                        self.scenes.selection.as_ref() == Some(name),
                                        name,
                                    )
                                    .truncate(),
                                )
                                .clicked()
                            {
                                self.scenes.selection = Some(name.clone());
                            }
                        }
                        if self.desktop.previous_scene.is_some()
                            && ui
                                .selectable_label(
                                    self.scenes.selection.is_none(),
                                    "Previous studio",
                                )
                                .clicked()
                        {
                            self.scenes.selection = None;
                        }
                    });
                let selected = self.scenes.selection.clone();
                let Some(scene) = (match &selected {
                    Some(name) if name == default => Some(&basic),
                    Some(name) => self.desktop.scenes.get(name),
                    None => self.desktop.previous_scene.as_ref(),
                }) else {
                    return;
                };
                ui.separator();
                ui.label(theme::caption(&format!(
                    "{} modules   ·   {} cables",
                    scene.graph.nodes.len(),
                    scene.graph.links.len()
                )));
                ui.add(
                    egui::Label::new(
                        scene
                            .graph
                            .nodes
                            .iter()
                            .map(|n| n.title())
                            .collect::<Vec<_>>()
                            .join(" · "),
                    )
                    .wrap(),
                );
                let busy = self.recorder.take.is_some()
                    || g.boards().any(|n| !self.now_playing.ids(&n.id).is_empty());
                if busy {
                    ui.label(theme::caption(
                        "Stop recording and playback to switch scenes.",
                    ));
                }
                let scene = scene.clone();
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!busy, egui::Button::new("Go live"))
                        .clicked()
                    {
                        self.link.send(Request::RecallScene {
                            base_revision: g.revision,
                            graph: scene.graph.clone(),
                        });
                        self.scenes.pending = Some((
                            Scene::capture(&g, &self.desktop),
                            scene,
                            selected
                                .clone()
                                .or_else(|| self.desktop.previous_scene_name.clone())
                                .unwrap_or_else(|| default.into()),
                        ));
                        ui.close();
                    }
                    if let Some(name) = selected
                        && name != default
                    {
                        ui.menu_button("Manage", |ui| {
                            if ui.button("Replace with current studio").clicked() {
                                self.desktop
                                    .scenes
                                    .insert(name.clone(), Scene::capture(&g, &self.desktop));
                                self.save_desktop();
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    name != self.desktop.active_scene,
                                    egui::Button::new("Delete saved scene"),
                                )
                                .clicked()
                            {
                                self.desktop.scenes.remove(&name);
                                self.scenes.selection = None;
                                self.save_desktop();
                                ui.close();
                            }
                        });
                    }
                });
            });
    }

    pub(crate) fn finish_scene(&mut self) {
        let Some((previous, s, name)) = self.scenes.pending.take() else {
            return;
        };
        self.patch.clear();
        let d = &mut self.desktop;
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
