//! Left panel, drawn like Notefy's file tree: the page tree with nesting by
//! drag and drop, new page, collapse/expand, and the database row at the bottom.

use super::Quillo;
use super::widgets::{ICON_BTN, icon_button, icon_button_at, truncated};
use crate::icon;
use eframe::egui::{self, FontId, Margin, RichText, Stroke};
use quillo_core::Id;

/// Tree geometry, the same as Notefy's file tree.
const ROW_H: f32 = 27.0;
const INDENT: f32 = 17.0;
const CHEVRON_X: f32 = 10.0;
const TEXT_X: f32 = 22.0;

/// What is being dragged in the tree.
#[derive(Clone, Copy)]
struct DragPage(Id);

/// What a click in the tree asked for, done after drawing.
enum TreeAction {
    Open(Id),
    Toggle(Id),
    NewInside(Id),
    /// New page from a template, inside a page or at the top level.
    FromTemplate(Option<Id>, &'static str),
    Move(Id, Option<Id>),
    Delete(Id),
}

impl Quillo {
    pub(crate) fn sidebar(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        let full = ui.max_rect();
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 0.0);

        // top row lines up with the nav bar (40px, border below)
        ui.allocate_ui_with_layout(
            egui::vec2(full.width(), 40.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add_space(6.0);
                if icon_button(ui, icon::NEW_PAGE, "New page (Ctrl+N)", false).clicked() {
                    self.new_page(None);
                }
                let tpl = icon_button(ui, icon::FILES, "New page from a template", false);
                let mut chosen = None;
                egui::Popup::menu(&tpl).show(|ui| {
                    ui.set_min_width(200.0);
                    for t in self.templates() {
                        if ui.button(t.name).on_hover_text(t.description).clicked() {
                            chosen = Some(t.key);
                            ui.close();
                        }
                    }
                });
                if let Some(key) = chosen {
                    self.new_from_template(None, key);
                }
                let any_open = !self.expanded.is_empty();
                let (ic, tip) = if any_open {
                    (icon::COLLAPSE_ALL, "Collapse all")
                } else {
                    (icon::EXPAND_ALL, "Expand all")
                };
                if icon_button(ui, ic, tip, false).clicked() {
                    if any_open {
                        self.expanded.clear();
                    } else {
                        let parents: Vec<Id> =
                            self.pages.iter().filter_map(|p| p.parent_id).collect();
                        self.expanded.extend(parents);
                    }
                }
                self.reminder_button(ui);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(6.0);
                    if icon_button(ui, icon::SIDEBAR, "Hide sidebar (Ctrl+\\)", false).clicked() {
                        self.sidebar_open = false;
                    }
                });
            },
        );
        ui.painter().hline(
            full.x_range(),
            full.top() + 39.5,
            Stroke::new(1.0, p.border),
        );

        // database row pinned to the bottom, like Notefy's vault row
        egui::Panel::bottom("db-row")
            .exact_size(40.0)
            .frame(
                egui::Frame::new()
                    .fill(p.panel)
                    .inner_margin(Margin::symmetric(8, 0)),
            )
            .show(ui, |ui| self.db_row(ui));

        if !self.remind.upcoming.is_empty() {
            egui::Panel::bottom("upcoming")
                .show_separator_line(true)
                .frame(
                    egui::Frame::new()
                        .fill(p.panel)
                        .inner_margin(Margin::symmetric(8, 0)),
                )
                .show(ui, |ui| self.upcoming_list(ui));
        }

        let mut acts = Vec::new();
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        if self.pages.is_empty() {
                            ui.label(RichText::new("No pages yet").color(p.muted));
                        }
                        self.tree(ui, None, 0, &mut acts);

                        // empty space below the tree = drop to the top level
                        let (rect, resp) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), ui.available_height().max(40.0)),
                            egui::Sense::click(),
                        );
                        if resp.dnd_hover_payload::<DragPage>().is_some() {
                            ui.painter().rect_stroke(
                                rect.shrink(2.0),
                                4.0,
                                Stroke::new(1.0, p.link),
                                egui::StrokeKind::Inside,
                            );
                        }
                        if let Some(d) = resp.dnd_release_payload::<DragPage>() {
                            acts.push(TreeAction::Move(d.0, None));
                        }
                        if resp.double_clicked() {
                            self.new_page(None);
                        }
                    });
            });
        for a in acts {
            match a {
                TreeAction::Open(id) => self.open_page(id),
                TreeAction::Toggle(id) => {
                    if !self.expanded.remove(&id) {
                        self.expanded.insert(id);
                    }
                }
                TreeAction::NewInside(id) => self.new_page(Some(id)),
                TreeAction::FromTemplate(parent, key) => self.new_from_template(parent, key),
                TreeAction::Move(id, to) => self.move_page(id, to),
                TreeAction::Delete(id) => self.pending_delete = Some(id),
            }
        }
    }

    /// The pages inside `parent`, and theirs when expanded.
    fn tree(
        &self,
        ui: &mut egui::Ui,
        parent: Option<Id>,
        depth: usize,
        acts: &mut Vec<TreeAction>,
    ) {
        let p = self.pal();
        for page in self.children_of(parent) {
            let has_kids = self.pages.iter().any(|c| c.parent_id == Some(page.id));
            let open = has_kids && self.expanded.contains(&page.id);
            let selected = self.current == Some(page.id);

            let (rect, resp) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), ROW_H),
                egui::Sense::click_and_drag(),
            );
            resp.dnd_set_drag_payload(DragPage(page.id));
            let drop_hover = resp
                .dnd_hover_payload::<DragPage>()
                .is_some_and(|d| d.0 != page.id);
            if let Some(d) = resp.dnd_release_payload::<DragPage>()
                && d.0 != page.id
            {
                acts.push(TreeAction::Move(d.0, Some(page.id)));
            }

            let painter = ui.painter();
            let row = rect.shrink2(egui::vec2(0.0, 1.0));
            if drop_hover {
                painter.rect_filled(row, 4.0, p.surface);
                painter.rect_stroke(row, 4.0, Stroke::new(1.0, p.link), egui::StrokeKind::Inside);
            } else if selected {
                painter.rect_filled(row, 4.0, p.surface);
            } else if resp.hovered() {
                painter.rect_filled(row, 4.0, p.surface.gamma_multiply(0.6));
            }
            for k in 0..depth {
                let x = rect.left() + k as f32 * INDENT + CHEVRON_X;
                painter.vline(x, rect.y_range(), Stroke::new(1.0, p.border));
            }
            let x0 = rect.left() + depth as f32 * INDENT;
            let cy = rect.center().y;
            if has_kids {
                painter.text(
                    egui::pos2(x0 + CHEVRON_X, cy),
                    egui::Align2::CENTER_CENTER,
                    if open {
                        icon::CHEVRON_DOWN
                    } else {
                        icon::CHEVRON
                    },
                    FontId::proportional(12.0),
                    p.muted,
                );
            }
            let mark = icon::FILE;
            painter.text(
                egui::pos2(x0 + TEXT_X, cy),
                egui::Align2::LEFT_CENTER,
                mark,
                FontId::proportional(14.0),
                p.muted,
            );
            let (name, color) = if page.title.is_empty() {
                ("Untitled", p.muted)
            } else {
                (
                    page.title.as_str(),
                    if selected { p.text } else { p.accent },
                )
            };
            let text_x = x0 + TEXT_X + 22.0;
            let room = rect.right() - text_x - if resp.hovered() { ICON_BTN + 4.0 } else { 6.0 };
            let g = truncated(ui, name, 14.0, color, room);
            ui.painter()
                .galley(egui::pos2(text_x, cy - g.size().y / 2.0), g, color);

            // + on hover: a page inside this one
            if resp.hovered() || resp.contains_pointer() {
                let r = egui::Rect::from_center_size(
                    egui::pos2(rect.right() - ICON_BTN / 2.0 - 2.0, cy),
                    egui::Vec2::splat(ICON_BTN - 6.0),
                );
                if icon_button_at(
                    ui,
                    r,
                    resp.id.with("add"),
                    icon::ADD,
                    "New page inside",
                    false,
                )
                .clicked()
                {
                    acts.push(TreeAction::NewInside(page.id));
                }
            }

            if resp.clicked() {
                let on_chevron = resp
                    .interact_pointer_pos()
                    .is_some_and(|pos| pos.x < x0 + TEXT_X - 4.0);
                if has_kids && on_chevron {
                    acts.push(TreeAction::Toggle(page.id));
                } else {
                    acts.push(TreeAction::Open(page.id));
                }
            }
            resp.context_menu(|ui| {
                if ui.button("New page inside").clicked() {
                    acts.push(TreeAction::NewInside(page.id));
                }
                ui.menu_button("New from template inside", |ui| {
                    for t in self.templates() {
                        if ui.button(t.name).on_hover_text(t.description).clicked() {
                            acts.push(TreeAction::FromTemplate(Some(page.id), t.key));
                            ui.close();
                        }
                    }
                });
                if page.parent_id.is_some() && ui.button("Move to top level").clicked() {
                    acts.push(TreeAction::Move(page.id, None));
                }
                if ui
                    .button(RichText::new(format!("{}  Delete", icon::TRASH)).color(p.task[0]))
                    .clicked()
                {
                    acts.push(TreeAction::Delete(page.id));
                }
            });

            if open {
                self.tree(ui, Some(page.id), depth + 1, acts);
            }
        }
    }

    fn db_row(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        ui.horizontal_centered(|ui| {
            let (name, tip) = match &self.db_path {
                Some(path) => (
                    path.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    path.display().to_string(),
                ),
                None => ("not saved".into(), "Changes are kept in memory only".into()),
            };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let version = concat!("v", env!("CARGO_PKG_VERSION"));
                ui.label(RichText::new(version).size(11.0).color(p.muted));
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let label = RichText::new(format!("{}  Quillo · {name}", icon::VAULT))
                        .size(13.5)
                        .color(p.text);
                    ui.add(egui::Label::new(label).truncate())
                        .on_hover_text(tip);
                });
            });
        });
    }

    /// "Delete this page?" with its subpages counted.
    pub(crate) fn delete_dialog(&mut self, ctx: &egui::Context) {
        let Some(id) = self.pending_delete else {
            return;
        };
        let Some(page) = self.page(id).cloned() else {
            self.pending_delete = None;
            return;
        };
        let p = self.pal();
        let mut inside = 0;
        let mut stack = vec![id];
        while let Some(at) = stack.pop() {
            for c in self.children_of(Some(at)) {
                inside += 1;
                stack.push(c.id);
            }
        }
        let name = if page.title.is_empty() {
            "Untitled"
        } else {
            &page.title
        };
        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("quillo-delete")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label(
                RichText::new(format!("Delete \u{201c}{name}\u{201d}?"))
                    .size(16.0)
                    .strong(),
            );
            ui.add_space(6.0);
            let what = match inside {
                0 => "Its blocks go with it.".to_string(),
                1 => "Its blocks and the 1 page inside it go with it.".to_string(),
                n => format!("Its blocks and the {n} pages inside it go with it."),
            };
            ui.label(RichText::new(format!("{what} This can't be undone.")).color(p.muted));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui
                    .button(RichText::new("Delete").color(p.task[0]))
                    .clicked()
                {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
            });
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(false);
        }
        if let Some(yes) = answer {
            self.pending_delete = None;
            if yes {
                self.delete_page(id);
            }
        }
    }
}
