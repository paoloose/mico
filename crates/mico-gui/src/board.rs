use crate::theme::Hint as _;
mod folders;

use std::collections::{HashMap, HashSet};

use egui::{Color32, RichText, Ui, Vec2};
use mico_ipc::{BoardEdit, ClipInfo, Preparing, Request};

use crate::theme;

/// Virtual filters use a prefix that cannot be used in collection names.
pub const FAVORITES: &str = "\u{1}favorites";
pub const UNFILED: &str = "\u{1}unfiled";

#[derive(Default)]
pub(crate) struct Board {
    pub names: Vec<String>,
    pub active: String, // import destination only
    collapsed: HashSet<String>,
    pub progress: HashMap<String, Preparing>,
    query: String,
    new_name: String,
    creating: bool,
    pub preview: bool,
    pub browser: folders::Browser,
}

#[derive(Clone)]
enum Drag {
    Bank(String),
    Pad(String),
}

pub(crate) fn bank_label(bank: &str) -> &str {
    match bank {
        FAVORITES => "Favorites",
        UNFILED => "Unsorted",
        "" => "All sounds",
        name => name,
    }
}

impl Board {
    pub fn import_collection(&self) -> &str {
        match self.active.as_str() {
            FAVORITES | UNFILED => "",
            name => name,
        }
    }

    pub fn filters(&self) -> impl Iterator<Item = &str> {
        [FAVORITES, "", UNFILED]
            .into_iter()
            .chain(self.names.iter().map(String::as_str))
    }

    pub fn in_collection(c: &ClipInfo, filter: &str) -> bool {
        match filter {
            FAVORITES => c.favorite.is_some(),
            UNFILED => c.bank.is_empty(),
            "" => true,
            name => name == c.bank,
        }
    }

    pub fn search(&mut self, ui: &mut Ui) {
        ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .hint_text("Search all sounds")
                .align(egui::Align2::LEFT_CENTER)
                .desired_width((ui.available_width() - 12.).clamp(80., 320.)),
        );
    }

    pub fn searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    pub fn new_collection(&mut self, ui: &mut Ui, actions: &mut Vec<Request>) {
        let bank_name = ui.scope_id().with("bank-name");
        if !self.creating {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.new_name)
                    .id(bank_name)
                    .hint_text("Collection name")
                    .desired_width(170.)
                    .align(egui::Align2::LEFT_CENTER),
            );
            if field.gained_focus()
                || self.new_name.is_empty() && !ui.memory(|m| m.has_focus(bank_name))
            {
                field.request_focus();
            }
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let has_name = !self.new_name.trim().is_empty();
            if ui
                .add_enabled(has_name, egui::Button::new("Create collection"))
                .clicked()
                || (enter && has_name)
            {
                actions.push(Request::EditBoard {
                    edit: BoardEdit::Create {
                        name: std::mem::take(&mut self.new_name),
                    },
                });
                self.creating = false;
                self.query.clear();
            }
            if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.creating = false;
                self.new_name.clear();
            }
        });
    }

    pub fn begin_collection(&mut self) {
        self.creating = true;
    }

    /// The whole strip toggles visibility and accepts drops, even while collapsed.
    pub fn section(
        &mut self,
        ui: &mut Ui,
        name: &str,
        count: usize,
        actions: &mut Vec<Request>,
    ) -> bool {
        use crate::icons::Icon;
        let title = bank_label(name);
        let closed = self.collapsed.contains(name);
        let index = self.names.iter().position(|s| s == name);
        let (rect, r) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), 32.),
            egui::Sense::click_and_drag(),
        );
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
        let p = ui.painter_at(rect);
        p.rect_filled(
            rect,
            theme::RADIUS,
            if r.hovered() {
                theme::CONTROL
            } else {
                theme::CARD
            },
        );
        let icon = if closed { Icon::Expand } else { Icon::Collapse };
        icon.image(ui, theme::DIM, 14.).paint_at(
            ui,
            egui::Rect::from_center_size(rect.left_center() + Vec2::new(14., 0.), Vec2::splat(14.)),
        );
        let start = if name == FAVORITES {
            crate::soundboard::paint_star(
                &p,
                rect.left_center() + Vec2::new(35., 0.),
                7.,
                theme::GOLD,
                Color32::BLACK,
            );
            49.
        } else {
            28.
        };
        let mut text = egui::text::LayoutJob::simple(
            title.into(),
            egui::FontId::proportional(14.),
            theme::TEXT,
            (rect.width() - start - 65.).max(1.),
        );
        text.wrap.max_rows = 1;
        let galley = ui.fonts_mut(|f| f.layout_job(text));
        p.galley(
            rect.left_center() + Vec2::new(start, -galley.size().y / 2.),
            galley,
            theme::TEXT,
        );
        p.text(
            rect.right_center() - Vec2::new(12., 0.),
            egui::Align2::RIGHT_CENTER,
            count,
            egui::FontId::monospace(12.),
            theme::DIM,
        );
        if r.clicked() && !self.collapsed.remove(name) {
            self.collapsed.insert(name.to_owned());
        }
        if let Some(i) = index {
            r.dnd_set_drag_payload(Drag::Bank(name.into()));
            context_menu(&r, |ui| {
                for (label, allowed, to) in [
                    ("Move collection up", i > 0, i.saturating_sub(1)),
                    ("Move collection down", i + 1 < self.names.len(), i + 2),
                ] {
                    if allowed && ui.button(label).clicked() {
                        actions.push(Request::EditBoard {
                            edit: BoardEdit::MoveBank {
                                bank: name.into(),
                                before: self.names.get(to).cloned(),
                            },
                        });
                        ui.close();
                    }
                }
                if ui.button("Delete collection · keep sounds").clicked() {
                    actions.push(Request::EditBoard {
                        edit: BoardEdit::Delete { bank: name.into() },
                    });
                    ui.close();
                }
            });
        }
        if name == FAVORITES {
            if !dragging(ui) {
                r.hint("Star sounds to show them here");
            }
            return !self.collapsed.contains(name);
        }
        if r.dragged() && index.is_some() {
            p.rect_filled(rect, theme::RADIUS, Color32::from_black_alpha(145));
        }
        let lower = ui.input(|i| {
            i.pointer
                .interact_pos()
                .is_some_and(|pos| pos.y > rect.center().y)
        });
        let bank_target = index.map(|i| i + usize::from(lower));
        let accepts_bank = |from: &str| {
            bank_target.is_some_and(|target| {
                self.names
                    .iter()
                    .position(|s| s == from)
                    .is_some_and(|i| target != i && target != i + 1)
            })
        };
        match r.dnd_hover_payload::<Drag>().as_deref() {
            Some(Drag::Bank(from)) if accepts_bank(from) => {
                let y = if lower {
                    rect.bottom() - 1.
                } else {
                    rect.top() + 1.
                };
                p.hline(rect.x_range(), y, (2., theme::accent()));
            }
            Some(Drag::Pad(..)) => {
                p.rect_filled(rect, theme::RADIUS, theme::accent().gamma_multiply(0.15));
                p.rect_stroke(
                    rect,
                    theme::RADIUS,
                    (1.5, theme::accent()),
                    egui::StrokeKind::Inside,
                );
            }
            _ => {}
        }
        if let Some(drag) = r.dnd_release_payload::<Drag>() {
            match &*drag {
                Drag::Bank(bank) => {
                    if let Some(i) = bank_target
                        && accepts_bank(bank)
                    {
                        actions.push(Request::EditBoard {
                            edit: BoardEdit::MoveBank {
                                bank: bank.clone(),
                                before: self.names.get(i).cloned(),
                            },
                        });
                    }
                }
                Drag::Pad(id) => drop_pad(actions, name, id, None),
            }
        }
        if !dragging(ui) {
            r.hint(if index.is_some() {
                format!("{title} · Drag to reorder or drop sounds here")
            } else {
                format!("{title} · Drop sounds here")
            });
        }
        !self.collapsed.contains(name)
    }

    pub fn visible<'a>(&self, clips: &'a [ClipInfo], name: &str) -> Vec<&'a ClipInfo> {
        let query = self.query.trim().to_lowercase();
        let mut visible: Vec<_> = clips
            .iter()
            .filter(|c| {
                Self::in_collection(c, name)
                    && c.preparing.is_none()
                    && (query.is_empty()
                        || c.name.to_lowercase().contains(&query)
                        || c.emoji.as_deref().is_some_and(|e| e.contains(&query)))
            })
            .collect();
        if name == FAVORITES {
            visible.sort_by_key(|c| c.favorite);
        }
        visible
    }

    pub fn pad_menu(
        &self,
        ui: &mut Ui,
        clip: &ClipInfo,
        collection: &str,
        bank_clips: &[&ClipInfo],
        actions: &mut Vec<Request>,
    ) {
        let request = |bank: &str, before: Option<String>| Request::EditBoard {
            edit: BoardEdit::MovePad {
                clip: clip.id.clone(),
                bank: bank.into(),
                before,
            },
        };
        if collection != FAVORITES
            && let Some(i) = bank_clips.iter().position(|c| c.id == clip.id)
        {
            if i > 0 && ui.button("Move pad earlier").clicked() {
                actions.push(request(&clip.bank, Some(bank_clips[i - 1].id.clone())));
                ui.close();
            }
            if i + 1 < bank_clips.len() && ui.button("Move pad later").clicked() {
                actions.push(request(
                    &clip.bank,
                    bank_clips.get(i + 2).map(|c| c.id.clone()),
                ));
                ui.close();
            }
        }
        ui.menu_button("Move to collection", |ui| {
            for bank in std::iter::once("")
                .chain(self.names.iter().map(String::as_str))
                .filter(|b| *b != clip.bank)
            {
                if ui
                    .button(if bank.is_empty() { "Unsorted" } else { bank })
                    .clicked()
                {
                    actions.push(request(bank, None));
                    ui.close();
                }
            }
        });
        if let Some(progress) = self.progress.get(&clip.id).or(clip.preparing.as_ref()) {
            ui.add(egui::ProgressBar::new(progress.fraction).text(&progress.stage));
            if ui.button("Cancel import").clicked() {
                actions.push(Request::CancelImport {
                    clip: clip.id.clone(),
                });
                ui.close();
            }
        }
    }

    pub fn preparation(&self, ui: &mut Ui, clips: &[ClipInfo], actions: &mut Vec<Request>) {
        for c in clips.iter().filter(|c| c.preparing.is_some()) {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&c.name).color(theme::DIM));
                if let Some(p) = self.progress.get(&c.id).or(c.preparing.as_ref()) {
                    ui.add(
                        egui::ProgressBar::new(p.fraction)
                            .desired_width(110.0)
                            .text(&p.stage),
                    );
                } else {
                    ui.spinner();
                }
                if ui.button("Cancel import").clicked() {
                    actions.push(Request::CancelImport { clip: c.id.clone() });
                }
            });
        }
    }
}

pub(crate) fn dragging(ui: &Ui) -> bool {
    egui::DragAndDrop::has_payload_of_type::<Drag>(ui.ctx())
}

pub(crate) fn paint_drag(ui: &mut Ui, clips: &[ClipInfo]) {
    let Some(drag) = egui::DragAndDrop::payload::<Drag>(ui.ctx()) else {
        return;
    };
    let Some(pos) = ui.input(|i| i.pointer.interact_pos()) else {
        return;
    };
    let clip = ui.clip_rect();
    if clip.contains(pos) {
        let speed = (28. - (pos.y - clip.top())).max(0.) - (28. - (clip.bottom() - pos.y)).max(0.);
        if speed != 0. {
            ui.scroll_with_delta(Vec2::new(0., speed * 0.35));
            ui.ctx().request_repaint();
        }
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("library-drag"));
    let p = ui.ctx().layer_painter(layer);
    let size = match &*drag {
        Drag::Bank(_) => Vec2::new(205., 34.),
        Drag::Pad(_) => Vec2::new(150., 96.),
    };
    let screen = ui.ctx().content_rect();
    let x = if pos.x + size.x + 12. > screen.right() {
        pos.x - size.x - 12.
    } else {
        pos.x + 12.
    };
    let origin = egui::pos2(x, (pos.y + 12.).min(screen.bottom() - size.y));
    let rect = egui::Rect::from_min_size(origin, size);
    p.rect_filled(rect.expand(3.), theme::RADIUS, theme::CANVAS);
    match &*drag {
        Drag::Pad(id) => {
            if let Some(c) = clips.iter().find(|c| c.id == *id) {
                let mut tile = ui.new_child(
                    egui::UiBuilder::new()
                        .layer_id(layer)
                        .max_rect(rect)
                        .disabled(),
                );
                tile.set_clip_rect(rect);
                tile.set_opacity(1.);
                crate::soundboard::paint_pad(&tile, c, rect, None, true, false);
            }
        }
        Drag::Bank(name) => {
            p.rect_filled(rect, theme::RADIUS, theme::CONTROL);
            p.with_clip_rect(rect.shrink(5.)).text(
                rect.left_center() + Vec2::new(8., 0.),
                egui::Align2::LEFT_CENTER,
                name,
                egui::FontId::proportional(14.),
                theme::TEXT,
            );
        }
    }
}

pub(crate) fn start_pad(r: &egui::Response, name: &str, clip: &ClipInfo) {
    if name != FAVORITES && r.drag_started() {
        r.dnd_set_drag_payload(Drag::Pad(clip.id.clone()));
    }
}

/// Resolve against the original grid. The preview never changes the hit boxes.
pub(crate) fn pad_order<'a>(
    ui: &Ui,
    name: &str,
    visible: &[&'a ClipInfo],
    columns: usize,
    stride: Vec2,
    actions: &mut Vec<Request>,
) -> (Vec<&'a ClipInfo>, Option<usize>, Option<usize>) {
    let mut order = visible.to_vec();
    let Some(drag) = egui::DragAndDrop::payload::<Drag>(ui.ctx()) else {
        return (order, None, None);
    };
    let Drag::Pad(id) = &*drag else {
        return (order, None, None);
    };
    if name == FAVORITES {
        return (order, None, None);
    }
    let source = order.iter().position(|c| c.id == *id);
    let origin = ui.next_widget_position();
    let area = egui::Rect::from_min_size(
        origin,
        Vec2::new(
            ui.available_width(),
            stride.y * order.len().div_ceil(columns) as f32 - 8.,
        ),
    )
    .intersect(ui.clip_rect());
    let Some(pos) = ui
        .input(|i| i.pointer.interact_pos())
        .filter(|p| area.contains(*p))
    else {
        return (order, source, None);
    };
    let local = pos - origin;
    let row = (local.y / stride.y) as usize;
    let col = ((local.x + 4.) / stride.x).round() as usize;
    let mut index = (row * columns + col.min(columns)).min(order.len());
    if let Some(from) = source {
        let moving = order.remove(from);
        if from < index {
            index -= 1;
        }
        order.insert(index, moving);
    }
    if ui.input(|i| i.pointer.primary_released()) && source != Some(index) {
        let next = order
            .get(index + usize::from(source.is_some()))
            .map(|c| c.id.clone());
        drop_pad(actions, name, id, next);
    }
    (order, source.map(|_| index), Some(index))
}

fn drop_pad(actions: &mut Vec<Request>, name: &str, id: &str, before: Option<String>) {
    if name == FAVORITES || before.as_deref() == Some(id) {
        return;
    }
    actions.push(Request::EditBoard {
        edit: BoardEdit::MovePad {
            clip: id.into(),
            bank: if name == UNFILED {
                String::new()
            } else {
                name.into()
            },
            before,
        },
    });
}

pub(crate) fn edit_color(ui: &mut Ui, color: &mut String) {
    let mut picked = Color32::from_hex(color).unwrap_or(theme::accent());
    if ui.color_edit_button_srgba(&mut picked).changed() {
        *color = format!("#{:02x}{:02x}{:02x}", picked.r(), picked.g(), picked.b());
    }
}

/// Opens the same pad or bank menu with a secondary click or Shift+F10.
pub(crate) fn context_menu(response: &egui::Response, body: impl FnOnce(&mut Ui)) {
    let keyboard = response.has_focus()
        && response
            .ctx
            .input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F10));
    egui::Popup::menu(response)
        .open_memory(if keyboard || response.secondary_clicked() {
            Some(egui::SetOpenCommand::Bool(true))
        } else if response.clicked() {
            Some(egui::SetOpenCommand::Bool(false))
        } else {
            None
        })
        .show(body);
}
