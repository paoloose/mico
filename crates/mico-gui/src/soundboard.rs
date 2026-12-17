//! The shared Sound Library and per-node collections.

use crate::theme::Hint as _;
use std::sync::mpsc;

use egui::{Color32, RichText, Ui, Vec2};
use mico_graph::Graph;
use mico_ipc::{ClipInfo, Request};

use crate::app::{MicoApp, board_label};
use crate::board::{Board, FAVORITES, bank_label};
use crate::icons::Icon;
use crate::link::pick_audio_files;
use crate::theme;

/// Below this width the queue goes below the pads.
const NARROW: f32 = 760.0;

impl MicoApp {
    pub(crate) fn board_view(&mut self, ui: &mut Ui, board: &str) {
        if self.board.browser.open {
            self.folders(ui);
            return;
        }
        let graph = self.patch.graph().cloned();
        self.board_strip(ui, graph.as_ref(), board);
        ui.add_space(8.);
        self.library_toolbar(ui);
        ui.add_space(8.);
        if ui.available_width() < NARROW {
            egui::ScrollArea::vertical().show(ui, |ui| {
                self.pads(ui, board);
                ui.add_space(16.0);
                self.deck(ui, board);
            });
            return;
        }
        // Never let a long title or a new transport reflow the pad grid.
        let deck = (ui.available_width() * 0.32).clamp(300., 410.);
        egui::Panel::left("library-queue")
            .resizable(true)
            .default_size(deck)
            .size_range(260.0..=(ui.available_width() - 330.).min(560.))
            .frame(egui::Frame::new().inner_margin(egui::Margin {
                right: 12,
                ..Default::default()
            }))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                egui::ScrollArea::vertical()
                    .id_salt("deck")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.deck(ui, board));
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(egui::Margin {
                left: 12,
                ..Default::default()
            }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("pads")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.pads(ui, board));
            });
    }

    pub(crate) fn default_board(&self) -> Option<String> {
        let g = self.patch.graph()?;
        let boards = g.soundboards();
        let selected = self.desktop.last_board.as_deref();
        boards
            .min_by_key(|n| Some(n.id.as_str()) != selected)
            .map(|n| n.id.clone())
    }

    pub(crate) fn play_sound(&mut self, clip: &str, board: &str) {
        self.link.send(if self.desktop.start_paused {
            Request::PlayPaused {
                clip: clip.into(),
                board: board.into(),
            }
        } else {
            Request::Play {
                clip: clip.into(),
                board: Some(board.into()),
                gain_db: None,
            }
        });
    }

    pub(crate) fn pause_option(&mut self, ui: &mut Ui) {
        let help = "New soundboard pads wait for Resume before playing.";
        if ui
            .checkbox(&mut self.desktop.start_paused, "Start paused")
            .hint(help)
            .changed()
        {
            self.save_desktop();
        }
    }

    fn board_strip(&mut self, ui: &mut Ui, graph: Option<&Graph>, board: &str) {
        egui::Frame::new().fill(theme::CARD).corner_radius(theme::RADIUS).inner_margin(egui::Margin::symmetric(12,8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().interact_size.y = 28.;
                ui.horizontal_wrapped(|ui| {
                    let preview = self.board.preview;
                    let image = Icon::Headphones.image(ui,if preview {theme::accent()} else {theme::DIM},16.);
                    if ui.add(egui::Button::image_and_text(image,"Only me").selected(preview))
                        .hint("Listen to the first five seconds of a pad without sending it to Mico Mic. Other sounds keep playing.")
                        .clicked() {
                        self.board.preview = !preview;
                        if preview && self.cue.is_some() {
                            self.link.send(Request::Record { action: mico_ipc::RecordAction::StopPreview });
                        }
                    }
                    ui.separator();
                    if preview {
                        ui.label(RichText::new("Pads bypass Mico Mic · 5 second preview").color(theme::accent()));
                    } else {
                        ui.label(RichText::new("Play through").color(theme::DIM));
                        egui::ComboBox::from_id_salt("default-board")
                            .selected_text(board_label(graph,board)).width(126.).truncate()
                            .show_ui(ui, |ui| {
                                if let Some(g) = graph {
                                    for n in g.soundboards() {
                                        if ui.selectable_label(board==n.id,self.title(n)).clicked() {
                                            self.desktop.last_board=Some(n.id.clone());
                                            self.view=crate::shell::View::Board(n.id.clone());
                                            self.save_desktop();
                                        }
                                    }
                                }
                            }).response.hint("Choose the default soundboard for library pads");
                        if let Some(node)=graph.and_then(|g|g.node(board)) {
                            ui.allocate_ui(Vec2::new(158.,28.), |ui| {self.gain_bar_tinted(ui,node,"Level",theme::accent());});
                        }
                        self.pause_option(ui);
                    }
                    if let Some(g)=graph.filter(|_| !preview) {
                        ui.scope(|ui| {
                            ui.visuals_mut().override_text_color=Some(theme::DIM);
                            self.destinations(ui,g,board);
                        });
                    }
                });
            });
    }

    fn library_toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 28.;
            if ui
                .add(egui::Button::image_and_text(
                    Icon::Import.image(ui, theme::accent(), 16.),
                    "Add sounds…",
                ))
                .hint("Choose files to add to Unsorted")
                .clicked()
                && self.picker.is_none()
            {
                let (tx, rx) = mpsc::channel();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let _ = tx.send(pick_audio_files());
                    ctx.request_repaint();
                });
                self.picker = Some(rx);
            }
            if ui.button("New collection…").clicked() {
                self.board.begin_collection();
            }
            self.board.search(ui);
        });
        if self.picker_missing {
            ui.label(RichText::new("Drop files or a folder here to add sounds.").color(theme::DIM));
        }
        let mut actions = Vec::new();
        self.board.new_collection(ui, &mut actions);
        for r in actions {
            self.link.send(r);
        }
    }

    /// What is playing out of this board.
    fn deck(&mut self, ui: &mut Ui, board: &str) {
        ui.horizontal(|ui| {
            ui.label(theme::caption("Queue"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(egui::Button::image_and_text(
                        Icon::Stop.image(ui, theme::DIM, 14.),
                        "Stop all",
                    ))
                    .hint("Stop sounds on all boards")
                    .clicked()
                {
                    self.link.send(Request::StopAll);
                }
            });
        });
        ui.add_space(4.0);
        let requests = self.now_playing.draw(ui, &self.clips, board);
        for r in requests {
            self.link.send(r);
        }
    }

    fn preview_pad(&mut self, r: egui::Response, clip: &ClipInfo) {
        use mico_ipc::RecordAction;
        let previewing = self.cue.as_ref() == Some(&clip.id);
        let monitor = self.status.as_ref().and_then(|s| s.monitor.as_ref());
        let available = self
            .patch
            .live
            .as_ref()
            .and_then(|i| i.graph.node(mico_graph::HEADPHONES))
            .is_some_and(|n| n.enabled);
        let enabled = previewing
            || (clip.loaded && self.recorder.take.is_none() && monitor.is_some() && available);
        let label = if previewing {
            "Stop preview"
        } else {
            "Only me"
        };
        r.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                enabled,
                format!("{label} · {}", clip.name),
            )
        });
        let device = monitor.map_or("local output", |m| m.description.as_str());
        let tip = if enabled {
            format!(
                "{label} · {} · First 5 seconds on {device}. Bypasses Mico Mic.",
                clip.name
            )
        } else {
            "Load this sound, finish recording and choose an unmuted local output in Patch."
                .to_owned()
        };
        if r.hint(tip).clicked() && enabled {
            let action = if previewing {
                RecordAction::StopPreview
            } else if let Some(dev) = monitor {
                RecordAction::PreviewClip {
                    clip: clip.id.clone(),
                    monitor: dev.name.clone(),
                }
            } else {
                return;
            };
            self.link.send(Request::Record { action });
        }
    }

    pub(crate) fn pads(&mut self, ui: &mut Ui, board: &str) {
        let clips = self.clips.clone();
        let mut actions = Vec::new();
        if clips.is_empty() {
            egui::Frame::new()
                .stroke(egui::Stroke::new(1.0, theme::LINE))
                .corner_radius(theme::RADIUS)
                .inner_margin(20)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("Drop audio, video or a folder here.").color(theme::DIM),
                        );
                    });
                });
        }
        self.board.preparation(ui, &clips, &mut actions);
        let mut found = false;
        let groups: Vec<_> = self
            .board
            .filters()
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        let drag = crate::board::dragging(ui);
        for name in groups {
            let visible = self.board.visible(&clips, &name);
            if visible.is_empty() && self.board.searching() {
                continue;
            }
            found = true;
            ui.push_id(&name, |ui| {
                if drag && name == FAVORITES {
                    ui.set_opacity(0.3);
                }
                if self.board.section(ui, &name, visible.len(), &mut actions) && !visible.is_empty()
                {
                    ui.add_space(3.);
                    self.pad_grid(ui, board, &name, &visible, &mut actions);
                }
                ui.add_space(6.);
            });
        }
        crate::board::paint_drag(ui, &clips);
        if !found {
            ui.label(RichText::new("No matching sounds").color(theme::DIM));
        }
        for request in actions {
            self.link.send(request);
        }
    }

    fn pad_grid(
        &mut self,
        ui: &mut Ui,
        board: &str,
        name: &str,
        visible: &[&ClipInfo],
        actions: &mut Vec<Request>,
    ) {
        ui.scope(|ui| {
            let gap = 8.0;
            ui.spacing_mut().item_spacing = Vec2::splat(gap);
            let width = ui.available_width();
            let columns = ((width + gap) / (150.0 + gap)).floor().clamp(1.0, 8.0);
            let pad_width = ((width - gap * (columns - 1.0)) / columns).floor();
            let columns = columns as usize;
            let (order, ghost, target) = crate::board::pad_order(
                ui,
                name,
                visible,
                columns,
                Vec2::new(pad_width + gap, 96. + gap),
                actions,
            );
            for (line, clips) in order.chunks(columns).enumerate() {
                ui.horizontal(|ui| {
                    for (col, &c) in clips.iter().enumerate() {
                        let i = line * columns + col;
                        let progress = self.now_playing.progress(&c.id);
                        let r = ui
                            .push_id(&c.id, |ui| pad(ui, c, pad_width, progress))
                            .inner;
                        if self.board.preview && self.cue.as_ref() == Some(&c.id) {
                            ui.painter().rect_stroke(
                                r.rect,
                                theme::RADIUS,
                                egui::Stroke::new(2., theme::accent()),
                                egui::StrokeKind::Inside,
                            );
                        }
                        crate::board::start_pad(&r, name, c);
                        if ghost == Some(i) {
                            ui.painter().rect_filled(
                                r.rect,
                                theme::RADIUS,
                                Color32::from_black_alpha(162),
                            );
                            if target.is_some() {
                                ui.painter().rect_stroke(
                                    r.rect,
                                    theme::RADIUS,
                                    (2., theme::accent()),
                                    egui::StrokeKind::Inside,
                                );
                            }
                        } else if ghost.is_none()
                            && let Some(index) = target
                            && (index == i || index == visible.len() && i + 1 == index)
                        {
                            let x = if index == i {
                                r.rect.left() - 2.
                            } else {
                                r.rect.right() + 2.
                            };
                            ui.painter()
                                .vline(x, r.rect.y_range(), (3., theme::accent()));
                            for y in [r.rect.top(), r.rect.bottom()] {
                                ui.painter()
                                    .circle_filled(egui::pos2(x, y), 3., theme::accent());
                            }
                        }
                        if crate::board::dragging(ui) {
                            continue;
                        }
                        if let Some(on) = star_button(ui, r.rect, c) {
                            actions.push(Request::UpdateClip {
                                clip: c.id.clone(),
                                patch: mico_ipc::ClipPatch {
                                    favorite: Some(on),
                                    ..Default::default()
                                },
                            });
                        }
                        let mut tip = format!(
                            "{} · {:.1}s · {}",
                            c.name,
                            c.duration_secs,
                            board_label(self.patch.graph(), board)
                        );
                        if let Some(h) = &c.hotkey {
                            tip.push_str(&format!(" · {h}"));
                        }
                        if let Some(e) = &c.error {
                            tip.push_str(&format!("\n{e}"));
                        }
                        if self.board.preview {
                            self.preview_pad(r.clone(), c);
                        } else if r.clone().hint(tip).clicked() && c.loaded {
                            self.play_sound(&c.id, board);
                        }
                        crate::board::context_menu(&r, |ui| {
                            if ui.button("Edit…").clicked() {
                                self.edit_clip(&c.id);
                                ui.close();
                            }
                            if ui.button("Stop").clicked() {
                                self.link.send(Request::Stop { clip: c.id.clone() });
                                ui.close();
                            }
                            self.board.pad_menu(ui, c, name, visible, actions);
                            if ui.button("Remove sound…").clicked() {
                                self.confirm_remove = Some(c.id.clone());
                                ui.close();
                            }
                        });
                    }
                });
            }
        });
    }
}

/// A five-pointed star centred on `c`.
pub(crate) fn paint_star(p: &egui::Painter, c: egui::Pos2, r: f32, fill: Color32, edge: Color32) {
    let pts: Vec<egui::Pos2> = (0..10)
        .map(|k| {
            let a = std::f32::consts::PI * (k as f32 / 5.0) - std::f32::consts::FRAC_PI_2;
            let rad = if k % 2 == 0 { r } else { r * 0.45 };
            c + Vec2::new(a.cos(), a.sin()) * rad
        })
        .collect();
    // a star is not convex: fan it from the centre
    for k in 0..10 {
        p.add(egui::Shape::convex_polygon(
            vec![c, pts[k], pts[(k + 1) % 10]],
            fill,
            egui::Stroke::NONE,
        ));
    }
    let mut ring = pts;
    ring.push(ring[0]);
    p.add(egui::Shape::line(ring, egui::Stroke::new(0.8, edge)));
}

/// The favorite star in a pad's bottom-right corner: shown while the pad is hovered, always
/// (accented, outlined so it stands out on any pad color) once it is a favorite. Returns the new
/// state when clicked.
fn star_button(ui: &mut Ui, pad: egui::Rect, clip: &ClipInfo) -> Option<bool> {
    let fav = clip.favorite.is_some();
    let rect = egui::Rect::from_center_size(
        pad.right_bottom() - Vec2::new(16.0, 16.0),
        Vec2::splat(22.0),
    );
    let r = ui.interact(
        rect,
        ui.scope_id().with(("star", &clip.id)),
        egui::Sense::click(),
    );
    let name = format!("Favorite {}", clip.name);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, fav, &name));
    let shown = fav || ui.rect_contains_pointer(pad);
    if shown {
        let p = ui.painter();
        let (fill, edge) = if fav {
            (theme::GOLD, Color32::BLACK)
        } else if r.hovered() {
            (theme::mix(theme::GOLD, Color32::BLACK, 0.3), Color32::BLACK)
        } else {
            (Color32::TRANSPARENT, Color32::WHITE)
        };
        paint_star(p, rect.center(), 8.0, fill, edge);
    }
    let r = r.hint(if fav {
        "Favorite: shown in the Soundboard module. Click to remove"
    } else {
        "Add to favorites (shown in the Soundboard module)"
    });
    r.clicked().then_some(!fav)
}

/// A pad: the clip's color, a large emoji, its name and length; while playing, a lighter fill
/// shows how far it got.
pub(crate) fn pad(
    ui: &mut Ui,
    clip: &ClipInfo,
    width: f32,
    progress: Option<f32>,
) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::new(width, 96.0), egui::Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, clip.loaded, &clip.name));
    paint_pad(ui, clip, rect, progress, r.hovered(), r.has_focus());
    r
}

/// Paint without allocating a second interactive pad for the dragged copy.
pub(crate) fn paint_pad(
    ui: &Ui,
    clip: &ClipInfo,
    rect: egui::Rect,
    progress: Option<f32>,
    hovered: bool,
    focused: bool,
) {
    let color = clip
        .color
        .as_deref()
        .and_then(|hex| Color32::from_hex(hex).ok())
        .unwrap_or(theme::accent());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let base = theme::mix(theme::CARD, color, if hovered { 0.5 } else { 0.42 });
    painter.rect_filled(rect, theme::RADIUS, base);
    if let Some(f) = progress.filter(|_| clip.playing) {
        let done = egui::Rect::from_min_max(
            rect.min,
            egui::pos2(
                rect.left() + rect.width() * f.clamp(0.0, 1.0),
                rect.bottom(),
            ),
        );
        painter.rect_filled(done, theme::RADIUS, theme::mix(base, Color32::WHITE, 0.14));
    }
    if clip.playing || focused {
        painter.rect_stroke(
            rect,
            theme::RADIUS,
            if clip.playing {
                egui::Stroke::new(2.0, theme::OK)
            } else {
                egui::Stroke::new(1.5, theme::FOCUS)
            },
            egui::StrokeKind::Inside,
        );
    }
    let icon_rect = egui::Rect::from_min_size(rect.min + Vec2::new(10.0, 10.0), Vec2::splat(30.0));
    if !clip
        .emoji
        .as_deref()
        .is_some_and(|emoji| crate::emoji::glyph(ui, icon_rect, emoji))
    {
        Icon::Signal
            .image(ui, theme::TEXT, 24.0)
            .paint_at(ui, icon_rect.shrink(3.0));
    }
    painter.text(
        rect.right_top() + Vec2::new(-10.0, 10.0),
        egui::Align2::RIGHT_TOP,
        format!("{:.1}s", clip.duration_secs),
        egui::FontId::monospace(10.0),
        theme::TEXT,
    );
    let mut job = egui::text::LayoutJob::simple(
        clip.name.clone(),
        egui::FontId::proportional(13.0),
        if clip.loaded { theme::TEXT } else { theme::DIM },
        (rect.width() - 40.0).max(1.0),
    );
    job.wrap.max_rows = 2;
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    painter.galley(
        rect.left_bottom() + Vec2::new(10.0, -9.0 - galley.size().y),
        galley,
        theme::TEXT,
    );
}

/// While a favorite is dragged in the module: the one dragged and where it would land.
#[derive(Clone)]
struct FavoriteDrag {
    clip: String,
    to: usize,
}

impl MicoApp {
    pub(crate) fn soundboard_body(&mut self, ui: &mut Ui, graph: &Graph, node: &mico_graph::Node) {
        self.board_controls(ui, graph, node);
        for r in self.now_playing.compact(ui, &self.clips, &node.id) {
            self.link.send(r);
        }
    }

    pub(crate) fn board_controls(&mut self, ui: &mut Ui, graph: &Graph, node: &mico_graph::Node) {
        let board = &node.id;
        self.gain_bar(ui, node, "Level");
        self.port_meter(ui, graph, node, "out", true, "level");
        let mut chosen = self
            .desktop
            .collections
            .get(board)
            .cloned()
            .unwrap_or_else(|| {
                if self.clips.iter().any(|c| c.favorite.is_some()) {
                    FAVORITES.into()
                } else {
                    String::new()
                }
            });
        if !self.board.filters().any(|c| c == chosen) {
            chosen.clear();
        }
        let old = chosen.clone();
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt(("collection", board))
                .width((ui.available_width() - 110.).max(54.))
                .truncate()
                .selected_text(bank_label(&chosen))
                .show_ui(ui, |ui| {
                    for filter in self.board.filters() {
                        ui.selectable_value(&mut chosen, filter.into(), bank_label(filter));
                    }
                })
                .response
                .hint("Choose a collection of sounds for this board");
            self.pause_option(ui);
        });
        if old != chosen {
            self.desktop
                .collections
                .insert(board.clone(), chosen.clone());
            self.save_desktop();
        }
        self.collection_pads(ui, board, &chosen);
    }

    pub(crate) fn collection_pads(&mut self, ui: &mut Ui, board: &str, collection: &str) {
        let mut favs: Vec<ClipInfo> = self
            .clips
            .iter()
            .filter(|c| Board::in_collection(c, collection))
            .cloned()
            .collect();
        if collection == FAVORITES {
            favs.sort_by_key(|c| c.favorite);
        }
        if favs.is_empty() {
            ui.label(theme::caption("No sounds here yet"));
            return;
        }
        const S: f32 = 28.0;
        const GAP: f32 = 4.0;
        let width = ui.available_width();
        let per_row = (((width + GAP) / (S + GAP)).floor() as usize).max(1);
        let rows = favs.len().div_ceil(per_row);
        if rows > 4 {
            egui::ScrollArea::vertical()
                .id_salt(("sound-pads", board))
                .max_height(4. * (S + GAP))
                .show(ui, |ui| self.compact_grid(ui, board, collection, favs));
        } else {
            self.compact_grid(ui, board, collection, favs);
        }
    }

    fn compact_grid(&mut self, ui: &mut Ui, board: &str, collection: &str, favs: Vec<ClipInfo>) {
        const S: f32 = 28.0;
        const GAP: f32 = 4.0;
        let width = ui.available_width();
        let per_row = (((width + GAP) / (S + GAP)).floor() as usize).max(1);
        let rows = favs.len().div_ceil(per_row);
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(width, rows as f32 * (S + GAP) - GAP),
            egui::Sense::hover(),
        );
        let slot = |i: usize| {
            egui::Rect::from_min_size(
                rect.min
                    + Vec2::new(
                        (i % per_row) as f32 * (S + GAP),
                        (i / per_row) as f32 * (S + GAP),
                    ),
                Vec2::splat(S),
            )
        };
        let drag_id = ui.scope_id().with(("favorite-drag", board));
        let mut drag: Option<FavoriteDrag> = ui.data(|d| d.get_temp(drag_id));
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let mut drop = false;
        let mut hovered = None;
        for (i, c) in favs.iter().enumerate() {
            let r = ui.interact(
                slot(i),
                ui.scope_id().with(("favorite", &c.id)),
                egui::Sense::click_and_drag(),
            );
            let name = c.name.clone();
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, c.loaded, &name));
            if r.drag_started() && collection == FAVORITES {
                drag = Some(FavoriteDrag {
                    clip: c.id.clone(),
                    to: i,
                });
            }
            if r.drag_stopped() {
                drop = true;
            }
            if r.clicked() && c.loaded {
                self.play_sound(&c.id, board);
            }
            if drag.is_none() {
                if r.hovered() {
                    hovered = Some(i);
                }
                r.hint(&c.name);
            }
        }
        // where the dragged one would land: the slot nearest the pointer
        if let (Some(d), Some(p)) = (&mut drag, pointer) {
            d.to = (0..favs.len())
                .min_by(|&a, &b| {
                    slot(a)
                        .center()
                        .distance(p)
                        .total_cmp(&slot(b).center().distance(p))
                })
                .unwrap_or(0);
        }
        let order: Vec<&ClipInfo> = match &drag {
            Some(d) => {
                let mut rest: Vec<&ClipInfo> = favs.iter().filter(|c| c.id != d.clip).collect();
                if let Some(c) = favs.iter().find(|c| c.id == d.clip) {
                    rest.insert(d.to.min(rest.len()), c);
                }
                rest
            }
            None => favs.iter().collect(),
        };
        let p = ui.painter();
        if drag.is_some() {
            // the strip is in "placing" mode: outlined, showing the order it would end in
            p.rect_stroke(
                rect.expand(3.0),
                theme::RADIUS,
                egui::Stroke::new(1.0, theme::FOCUS),
                egui::StrokeKind::Outside,
            );
        }
        for (i, c) in order.iter().enumerate() {
            let target = slot(i);
            let key = drag_id.with(&c.id);
            let x =
                ui.ctx()
                    .animate_value_with_time(key.with("x"), target.left() - rect.left(), 0.12);
            let y =
                ui.ctx()
                    .animate_value_with_time(key.with("y"), target.top() - rect.top(), 0.12);
            let r = egui::Rect::from_min_size(rect.min + Vec2::new(x, y), target.size());
            let ghost = drag.as_ref().is_some_and(|d| d.clip == c.id);
            let color = c
                .color
                .as_deref()
                .and_then(|h| Color32::from_hex(h).ok())
                .unwrap_or(theme::accent());
            if ghost {
                p.rect_filled(
                    r,
                    theme::RADIUS,
                    theme::mix(theme::CARD, theme::accent(), 0.15),
                );
                p.rect_stroke(
                    r,
                    theme::RADIUS,
                    egui::Stroke::new(1.5, theme::FOCUS),
                    egui::StrokeKind::Inside,
                );
            } else {
                let fill = theme::mix(theme::CARD, color, if c.playing { 0.55 } else { 0.3 });
                p.rect_filled(r, theme::RADIUS, fill);
                if hovered == Some(i) {
                    p.rect_stroke(
                        r,
                        theme::RADIUS,
                        egui::Stroke::new(1., theme::TEXT.gamma_multiply(0.55)),
                        egui::StrokeKind::Inside,
                    );
                }
                if c.playing {
                    p.rect_stroke(
                        r,
                        theme::RADIUS,
                        egui::Stroke::new(1.5, theme::OK),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            let inner = r.shrink(5.0);
            let shown = c
                .emoji
                .as_deref()
                .is_some_and(|e| crate::emoji::glyph(ui, inner, e));
            if !shown {
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    c.name
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .to_string(),
                    egui::FontId::proportional(13.0),
                    theme::TEXT,
                );
            }
            if ghost {
                // dimmed: it is only where the tile would go
                ui.painter()
                    .rect_filled(r, theme::RADIUS, Color32::from_black_alpha(120));
            }
        }
        if let (Some(d), Some(p)) = (&drag, pointer) {
            // the tile itself follows the pointer, above everything
            if let Some(c) = favs.iter().find(|c| c.id == d.clip) {
                let layer = egui::LayerId::new(egui::Order::Tooltip, drag_id);
                let painter = ui.ctx().layer_painter(layer);
                let r = egui::Rect::from_center_size(p, Vec2::splat(S));
                painter.rect_filled(
                    r,
                    theme::RADIUS,
                    theme::mix(theme::CARD, theme::accent(), 0.4),
                );
                painter.rect_stroke(
                    r,
                    theme::RADIUS,
                    egui::Stroke::new(1.5, theme::FOCUS),
                    egui::StrokeKind::Inside,
                );
                if let Some(e) = c.emoji.as_deref() {
                    let inner = r.shrink(5.0);
                    let mut ui2 = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(r));
                    ui2.set_clip_rect(r);
                    crate::emoji::glyph(&ui2, inner, e);
                }
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if drop && let Some(d) = drag.take() {
            let from = favs.iter().position(|c| c.id == d.clip).unwrap_or(d.to);
            if from != d.to {
                let before = order.get(d.to + 1).map(|c| c.id.clone());
                self.link.send(Request::EditBoard {
                    edit: mico_ipc::BoardEdit::MoveFavorite {
                        clip: d.clip.clone(),
                        before,
                    },
                });
            }
        }
        ui.data_mut(|data| match drag {
            Some(d) => {
                data.insert_temp(drag_id, d);
            }
            None => data.remove::<FavoriteDrag>(drag_id),
        });
    }
}

#[cfg(feature = "showcase")]
impl MicoApp {
    pub fn showcase_pad(&self, ui: &mut Ui, index: usize, progress: Option<f32>) {
        pad(ui, &self.clips[index], 128., progress);
    }
}
