use crate::theme::Hint as _;
mod folders;

use std::collections::HashMap;

use egui::{Color32, RichText, Ui, Vec2};
use mico_ipc::{BoardEdit, ClipInfo, Preparing, Request};

use crate::theme;

/// Virtual filters use a prefix that cannot be used in collection names.
pub const FAVORITES: &str = "\u{1}favorites";
pub const UNFILED: &str = "\u{1}unfiled";

#[derive(Default)]
pub(crate) struct Board {
    pub names: Vec<String>,
    pub active: String,
    pub progress: HashMap<String, Preparing>,
    query: String,
    new_name: String,
    creating: bool,
    pub preview: bool,
    pub browser: folders::Browser,
}

const TILE: Vec2 = Vec2::new(132.0, 52.0);

/// A bank as a large tile: its name and how many pads it holds.
fn tile(ui: &mut Ui, active: bool, name: &str, count: usize) -> egui::Response {
    if ui.max_rect().width() < 620. {
        let r = ui.add(
            egui::Button::new(name)
                .selected(active)
                .sense(egui::Sense::click_and_drag())
                .min_size(Vec2::new(0., 30.)),
        );
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, name));
        return r.hint(format!("{name} · {count} sounds"));
    }
    let (rect, r) = ui.allocate_exact_size(TILE, egui::Sense::click_and_drag());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, name));
    let hover = r.hovered() || r.dragged();
    let fill = if active {
        theme::mix(theme::CONTROL, theme::accent(), 0.22)
    } else if hover {
        theme::mix(theme::CONTROL, theme::TEXT, 0.06)
    } else {
        theme::CONTROL
    };
    let p = ui.painter_at(rect);
    p.rect_filled(rect, theme::RADIUS, fill);
    p.rect_stroke(
        rect,
        theme::RADIUS,
        egui::Stroke::new(1.0, if active { theme::accent() } else { theme::LINE }),
        egui::StrokeKind::Inside,
    );
    p.text(
        rect.left_top() + Vec2::new(10.0, 8.0),
        egui::Align2::LEFT_TOP,
        name,
        egui::FontId::proportional(14.0),
        theme::TEXT,
    );
    p.text(
        rect.left_bottom() + Vec2::new(10.0, -8.0),
        egui::Align2::LEFT_BOTTOM,
        if count == 1 {
            "1 pad".to_string()
        } else {
            format!("{count} pads")
        },
        egui::FontId::proportional(11.0),
        theme::DIM,
    );
    r.hint(name)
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

    /// The search field for the shown bank.
    pub fn search(&mut self, ui: &mut Ui) {
        // Leave enough room for the hint and caret even in a narrow soundboard window.
        let width = ui.available_width().clamp(110.0, 220.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .hint_text("Search sounds")
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(width),
        );
    }

    /// The banks as tiles; `clips` are the board's clips (for the counts).
    pub fn tabs(&mut self, ui: &mut Ui, clips: &[ClipInfo], actions: &mut Vec<Request>) {
        if !self.filters().any(|key| key == self.active) {
            self.active.clear();
        }
        let bank_name = ui.scope_id().with("bank-name");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(6.0);
            let filters: Vec<_> = self.filters().map(String::from).collect();
            for (index, name) in filters.iter().enumerate() {
                let count = clips
                    .iter()
                    .filter(|c| Self::in_collection(c, name))
                    .count();
                let tab = tile(ui, self.active == *name, bank_label(name), count);
                if tab.clicked() {
                    self.active = name.clone();
                    self.query.clear();
                }
                if index >= 3 {
                    tab.dnd_set_drag_payload(Drag::Bank(name.clone()));
                }
                if let Some(drag) = tab.dnd_release_payload::<Drag>() {
                    if name == FAVORITES
                        && let Drag::Pad(clip) = &*drag
                    {
                        actions.push(Request::UpdateClip {
                            clip: clip.clone(),
                            patch: mico_ipc::ClipPatch {
                                favorite: Some(true),
                                ..Default::default()
                            },
                        });
                        continue;
                    }
                    let edit = match &*drag {
                        Drag::Pad(clip) if !name.is_empty() => Some(BoardEdit::MovePad {
                            clip: clip.clone(),
                            bank: if name == UNFILED {
                                String::new()
                            } else {
                                name.clone()
                            },
                            before: None,
                        }),
                        Drag::Bank(bank) if index >= 3 => Some(BoardEdit::MoveBank {
                            bank: bank.clone(),
                            before: Some(name.clone()),
                        }),
                        _ => None,
                    };
                    if let Some(edit) = edit {
                        actions.push(Request::EditBoard { edit });
                    }
                }
                if index >= 3 {
                    let before = index.checked_sub(4).and_then(|i| self.names.get(i));
                    let after = self.names.get(index - 1);
                    context_menu(&tab, |ui| {
                        if let Some(before) = before
                            && ui.button("Move collection left").clicked()
                        {
                            actions.push(Request::EditBoard {
                                edit: BoardEdit::MoveBank {
                                    bank: name.clone(),
                                    before: Some(before.clone()),
                                },
                            });
                            ui.close();
                        }
                        if index - 2 < self.names.len()
                            && ui.button("Move collection right").clicked()
                        {
                            actions.push(Request::EditBoard {
                                edit: BoardEdit::MoveBank {
                                    bank: name.clone(),
                                    before: after.cloned(),
                                },
                            });
                            ui.close();
                        }
                        if ui.button("Delete collection · keep sounds").clicked() {
                            actions.push(Request::EditBoard {
                                edit: BoardEdit::Delete { bank: name.clone() },
                            });
                            ui.close();
                        }
                    });
                }
            }
            if ui
                .add_sized(
                    if ui.max_rect().width() < 620. {
                        Vec2::new(125., 30.)
                    } else {
                        TILE
                    },
                    egui::Button::new("New collection…").corner_radius(theme::RADIUS),
                )
                .clicked()
            {
                self.creating = true;
                ui.memory_mut(|mem| mem.request_focus(bank_name));
            }
        });
        if self.creating {
            ui.horizontal(|ui| {
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.new_name)
                        .id(bank_name)
                        .hint_text("Collection name")
                        .align(egui::Align2::LEFT_CENTER),
                );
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
                }
                if ui.button("Cancel").clicked() {
                    self.creating = false;
                }
            });
        }
    }

    pub fn visible<'a>(&self, clips: &'a [ClipInfo]) -> Vec<&'a ClipInfo> {
        let query = self.query.trim().to_lowercase();
        let mut visible: Vec<_> = clips
            .iter()
            .filter(|c| {
                Self::in_collection(c, &self.active)
                    && c.preparing.is_none()
                    && (c.name.to_lowercase().contains(&query)
                        || c.emoji.as_deref().is_some_and(|e| e.contains(&query)))
            })
            .collect();
        if self.active == FAVORITES {
            visible.sort_by_key(|c| c.favorite);
        }
        visible
    }

    pub fn configure_pad(
        &self,
        ui: &mut Ui,
        r: &egui::Response,
        clip: &ClipInfo,
        actions: &mut Vec<Request>,
    ) {
        r.dnd_set_drag_payload(Drag::Pad(clip.id.clone()));
        // Reordering a filtered list should never move a sound into another collection.
        if self.active.is_empty() {
            return;
        }
        if let Some(drag) = r.dnd_hover_payload::<Drag>()
            && matches!(&*drag, Drag::Pad(id) if id != &clip.id)
        {
            ui.painter().rect_stroke(
                r.rect,
                8,
                egui::Stroke::new(2.0, theme::FOCUS),
                egui::StrokeKind::Inside,
            );
        }
        if let Some(drag) = r.dnd_release_payload::<Drag>()
            && let Drag::Pad(id) = &*drag
            && id != &clip.id
        {
            actions.push(Request::EditBoard {
                edit: if self.active == FAVORITES {
                    BoardEdit::MoveFavorite {
                        clip: id.clone(),
                        before: Some(clip.id.clone()),
                    }
                } else {
                    BoardEdit::MovePad {
                        clip: id.clone(),
                        bank: clip.bank.clone(),
                        before: Some(clip.id.clone()),
                    }
                },
            });
        }
    }

    pub fn pad_menu(
        &self,
        ui: &mut Ui,
        clip: &ClipInfo,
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
        if self.active != FAVORITES
            && !self.active.is_empty()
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
        for c in clips
            .iter()
            .filter(|c| c.preparing.is_some() && Self::in_collection(c, &self.active))
        {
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
