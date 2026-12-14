//! The open page: the breadcrumb bar, the title and the blocks.
//!
//! Each block is a frameless `TextEdit` with a marker in front of it (bullet,
//! number, checkbox, toggle arrow, quote bar) and two handles in the margin
//! that show on hover: `+` adds a block below, the grip opens the block menu.

use super::blocks::Action;
use super::widgets::{icon_button, icon_button_at, truncated};
use super::{Caret, Quillo, Row};
use crate::icon;
use crate::theme::{bold_family, italic_family};
use eframe::egui::{
    self, Color32, FontFamily, FontId, Key, Margin, Modifiers, Sense, Stroke,
    text::{CCursor, CCursorRange, LayoutJob, TextFormat},
    text_edit::TextEditState,
};
use quillo_core::{BlockContent, BlockKind};

/// Notion-like readable column, as in Notefy's editor.
const MAX_TEXT_W: f32 = 720.0;
/// Body text size (Notefy's editor uses 16 too).
const TEXT_SIZE: f32 = 16.0;
/// Indent per nesting level.
const INDENT_W: f32 = 26.0;
/// Room for the marker (bullet, number, checkbox…) in front of text.
const MARK_W: f32 = 26.0;
/// The two hover handles left of a block.
const HANDLE: f32 = 22.0;
/// Room for a to-do's due date at the end of its row.
const DUE_W: f32 = 118.0;

fn block_id(id: quillo_core::Id) -> egui::Id {
    egui::Id::unique(("quillo-block", id))
}

fn title_id() -> egui::Id {
    egui::Id::unique("quillo-title")
}

impl Quillo {
    /// Top bar: sidebar button (when hidden), the page path, new subpage.
    pub(crate) fn nav_bar(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        let mut open = None;
        ui.horizontal_centered(|ui| {
            if !self.sidebar_open
                && icon_button(ui, icon::SIDEBAR, "Show sidebar (Ctrl+\\)", false).clicked()
            {
                self.sidebar_open = true;
            }
            let path = self.current_path();
            let last = path.len().saturating_sub(1);
            for (i, page) in path.iter().enumerate() {
                if i > 0 {
                    ui.label(egui::RichText::new(icon::CHEVRON).size(12.0).color(p.muted));
                }
                let name = if page.title.is_empty() {
                    "Untitled"
                } else {
                    &page.title
                };
                let color = if i == last { p.text } else { p.muted };
                let g = truncated(ui, name, 13.5, color, 220.0);
                let resp = ui.add(egui::Button::new(g).frame(false));
                if resp.clicked() && i != last {
                    open = Some(page.id);
                }
            }
            if self.current.is_some() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(
                        ui,
                        icon::NEW_PAGE,
                        "New page inside this one (Ctrl+Shift+N)",
                        false,
                    )
                    .clicked()
                    {
                        self.new_page(self.current);
                    }
                });
            }
        });
        if let Some(id) = open {
            self.open_page(id);
        }
    }

    /// The page itself: title, blocks, subpages.
    pub(crate) fn editor(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        let Some(page_id) = self.current else {
            ui.centered_and_justified(|ui| {
                ui.label(egui::RichText::new("No page open. Make one with Ctrl+N.").color(p.muted));
            });
            return;
        };
        let ctx = ui.ctx().clone();
        if std::mem::take(&mut self.focus_title) {
            let mut st = TextEditState::load(&ctx, title_id()).unwrap_or_default();
            st.cursor.set_char_range(Some(CCursorRange::two(
                CCursor::new(0),
                CCursor::new(self.title_edit.chars().count()),
            )));
            st.store(&ctx, title_id());
            ctx.memory_mut(|m| m.request_focus(title_id()));
        }

        let mut actions = Vec::new();
        let mut hovered = None;
        egui::ScrollArea::vertical()
            .id_salt(("editor", page_id))
            .auto_shrink(false)
            .show(ui, |ui| {
                let avail = ui.available_width();
                let pad = ((avail - MAX_TEXT_W) / 2.0).max(2.0 * HANDLE + 12.0);
                let width = (avail - 2.0 * pad).max(120.0);
                ui.add_space(36.0);

                // inline title, like Notefy's
                let title_focused = ui.memory(|m| m.has_focus(title_id()));
                let enter =
                    title_focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.title_edit)
                            .id(title_id())
                            .frame(egui::Frame::NONE)
                            .margin(Margin::ZERO)
                            .font(FontId::new(32.0, bold_family()))
                            .text_color(p.text)
                            .hint_text("Untitled")
                            .desired_width(width),
                    );
                    if resp.changed() {
                        actions.push(TitleOrBlock::Title);
                    }
                });
                if enter && let Some(first) = self.rows.first() {
                    self.focus = Some((first.id, Caret::Start));
                }
                ui.add_space(22.0);

                ui.spacing_mut().item_spacing.y = 2.0;
                let rows = self.rows.clone();
                for row in rows {
                    let r = self.block_row(ui, row, pad, width, &mut actions);
                    if ui.rect_contains_pointer(r) {
                        hovered = Some(row.id);
                    }
                }

                // subpages, listed under the blocks
                let subpages: Vec<_> = self
                    .children_of(Some(page_id))
                    .into_iter()
                    .map(|s| (s.id, s.title.clone()))
                    .collect();
                if !subpages.is_empty() {
                    ui.add_space(12.0);
                }
                for (id, title) in subpages {
                    ui.horizontal(|ui| {
                        ui.add_space(pad);
                        let mark = icon::FILE;
                        let name = if title.is_empty() {
                            "Untitled".into()
                        } else {
                            title
                        };
                        let text = egui::RichText::new(format!("{mark}  {name}"))
                            .size(TEXT_SIZE)
                            .color(p.text)
                            .underline();
                        if ui
                            .add(egui::Button::new(text).frame(false))
                            .on_hover_text("Open page")
                            .clicked()
                        {
                            actions.push(TitleOrBlock::Block(Action::OpenPage(id)));
                        }
                    });
                }

                // a blank page offers templates
                if self.page_is_blank() {
                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        ui.add_space(pad);
                        ui.label(
                            egui::RichText::new("Start with a template")
                                .size(14.0)
                                .color(p.muted),
                        );
                    });
                    ui.add_space(6.0);
                    for t in self.templates() {
                        ui.horizontal(|ui| {
                            ui.add_space(pad);
                            let text = egui::RichText::new(format!("{}  {}", icon::FILES, t.name))
                                .size(TEXT_SIZE)
                                .color(p.text);
                            if ui
                                .add(egui::Button::new(text).frame(false))
                                .on_hover_text(t.description)
                                .clicked()
                            {
                                actions.push(TitleOrBlock::Block(Action::UseTemplate(t.key)));
                            }
                            ui.label(egui::RichText::new(t.description).size(13.0).color(p.muted));
                        });
                        ui.add_space(4.0);
                    }
                }

                // the space below: a click starts a new line at the end
                let h = ui.available_height().max(160.0);
                let (_, resp) = ui.allocate_exact_size(egui::vec2(avail, h), Sense::click());
                if resp.clicked() {
                    actions.push(TitleOrBlock::Block(Action::ClickBelow));
                }
            });
        self.hovered = hovered;

        for a in actions {
            match a {
                TitleOrBlock::Title => self.rename_current(),
                TitleOrBlock::Block(a) => self.apply(a),
            }
        }
    }

    /// Draw one block; returns the rectangle it took (handles included).
    fn block_row(
        &mut self,
        ui: &mut egui::Ui,
        row: Row,
        pad: f32,
        width: f32,
        actions: &mut Vec<TitleOrBlock>,
    ) -> egui::Rect {
        let p = self.pal();
        let Some(block) = self.block(row.id).cloned() else {
            return egui::Rect::NOTHING;
        };
        let id = block_id(block.id);
        let ctx = ui.ctx().clone();
        let indent = row.depth as f32 * INDENT_W;
        let mut push = |a: Action| actions.push(TitleOrBlock::Block(a));

        // room above headings, as in a document
        let (size, family, top) = match &block.content {
            BlockContent::Heading { level, .. } => match level.get() {
                1 => (TEXT_SIZE * 1.85, bold_family(), 18.0),
                2 => (TEXT_SIZE * 1.55, bold_family(), 12.0),
                _ => (TEXT_SIZE * 1.3, bold_family(), 8.0),
            },
            BlockContent::Code { .. } => (14.5, FontFamily::Monospace, 4.0),
            BlockContent::Quote { .. } => (TEXT_SIZE, italic_family(), 0.0),
            _ => (TEXT_SIZE, FontFamily::Proportional, 0.0),
        };
        ui.add_space(top);

        // keys go to the focused block before its TextEdit sees them
        if ui.memory(|m| m.has_focus(id)) {
            self.block_keys(ui, &block.content, block.id, &mut push);
        }
        // a focus request from last frame's action
        if let Some((fid, caret)) = self.focus
            && fid == block.id
        {
            let len = self.texts.get(&block.id).map_or(0, |t| t.chars().count());
            let at = match caret {
                Caret::Start => 0,
                Caret::End => len,
                Caret::At(n) => n.min(len),
            };
            let mut st = TextEditState::load(&ctx, id).unwrap_or_default();
            st.cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
            st.store(&ctx, id);
            ctx.memory_mut(|m| m.request_focus(id));
            self.focus = None;
        }

        let checked = matches!(block.content, BlockContent::ToDo { checked: true, .. });
        let color = if checked { p.muted } else { p.text };
        let marked = matches!(
            block.content,
            BlockContent::BulletedListItem { .. }
                | BlockContent::NumberedListItem { .. }
                | BlockContent::ToDo { .. }
                | BlockContent::Toggle { .. }
                | BlockContent::Quote { .. }
        );
        let mark_w = if marked { MARK_W } else { 0.0 };
        let text_w = (width - indent - mark_w).max(60.0);

        let inner = ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(pad - 2.0 * HANDLE - 6.0 + indent);
            let handles = ui
                .allocate_exact_size(egui::vec2(2.0 * HANDLE + 6.0, HANDLE), Sense::hover())
                .0;
            let (mark_rect, _) = ui.allocate_exact_size(egui::vec2(mark_w, 1.0), Sense::hover());

            let mut out = None;
            match &block.content {
                BlockContent::Divider => {
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(text_w, 20.0), Sense::click());
                    ui.painter()
                        .hline(rect.x_range(), rect.center().y, Stroke::new(1.0, p.border));
                    if resp.clicked() {
                        push(Action::FocusNext(block.id));
                    }
                }
                BlockContent::Code { language, .. } => {
                    egui::Frame::new()
                        .fill(p.panel)
                        .stroke(Stroke::new(1.0, p.border))
                        .corner_radius(6)
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.set_width(text_w - 28.0);
                            ui.vertical(|ui| {
                                let mut lang = language.clone().unwrap_or_default();
                                let r = ui.add(
                                    egui::TextEdit::singleline(&mut lang)
                                        .id(id.with("lang"))
                                        .frame(egui::Frame::NONE)
                                        .margin(Margin::ZERO)
                                        .font(FontId::proportional(12.0))
                                        .text_color(p.muted)
                                        .hint_text("language")
                                        .desired_width(120.0),
                                );
                                if r.changed() {
                                    push(Action::SetLanguage(block.id, lang));
                                }
                                ui.add_space(6.0);
                                out = Some(self.text_field(
                                    ui,
                                    block.id,
                                    size,
                                    family.clone(),
                                    color,
                                    false,
                                    text_w - 28.0,
                                    "Code",
                                ));
                            });
                        });
                }
                content => {
                    let hint = match content {
                        BlockContent::Heading { level, .. } => match level.get() {
                            1 => "Heading 1",
                            2 => "Heading 2",
                            _ => "Heading 3",
                        },
                        BlockContent::BulletedListItem { .. }
                        | BlockContent::NumberedListItem { .. } => "List",
                        BlockContent::ToDo { .. } => "To-do",
                        BlockContent::Toggle { .. } => "Toggle",
                        BlockContent::Quote { .. } => "Quote",
                        _ if ui.memory(|m| m.has_focus(id)) => {
                            "Type, or start a line with # - [] > \" ``` ---"
                        }
                        _ => "",
                    };
                    let due = match content {
                        BlockContent::ToDo { due, .. } => Some(*due),
                        _ => None,
                    };
                    let field_w = if due.is_some() {
                        text_w - DUE_W
                    } else {
                        text_w
                    };
                    out = Some(self.text_field(
                        ui,
                        block.id,
                        size,
                        family.clone(),
                        color,
                        checked,
                        field_w,
                        hint,
                    ));
                    if let Some(due) = due {
                        let show = self.hovered == Some(block.id) || ui.memory(|m| m.has_focus(id));
                        due_chip(ui, p, block.id, due, checked, show, &mut push);
                    }
                }
            }
            (handles, mark_rect, out)
        });
        let (handles, mark_rect, out) = inner.inner;
        let row_rect = inner.response.rect.with_min_x(handles.left());

        // after drawing: what the text did
        if let Some((resp, first_row_y, cursor_row, row_count)) = out {
            if resp.changed()
                && let Some(text) = self.texts.get(&block.id)
            {
                push(Action::Edited(block.id, text.clone()));
            }
            if resp.has_focus() {
                self.caret_row = Some((block.id, cursor_row, row_count));
            }
            self.paint_marker(
                ui,
                &block.content,
                row,
                mark_rect,
                first_row_y,
                &resp,
                &mut push,
            );
        }

        // hover handles: + adds below, the grip opens the block menu
        let show = self.hovered == Some(block.id);
        let plus_rect = egui::Rect::from_min_size(handles.min, egui::Vec2::splat(HANDLE));
        let grip_rect = plus_rect.translate(egui::vec2(HANDLE, 0.0));
        // `interact`, not `allocate_rect`: these sit over space already laid out
        let plus = ui.interact(plus_rect, id.with("plus"), Sense::click());
        let grip = ui.interact(grip_rect, id.with("grip"), Sense::click());
        if show || grip.hovered() || plus.hovered() {
            for (r, ic, hot) in [
                (plus_rect, icon::ADD, plus.hovered()),
                (grip_rect, icon::GRIPPER, grip.hovered()),
            ] {
                if hot {
                    ui.painter().rect_filled(r, 4.0, p.surface);
                }
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    ic,
                    FontId::proportional(14.0),
                    if hot { p.text } else { p.muted },
                );
            }
        }
        if plus.on_hover_text("Add a block below").clicked() {
            push(Action::AddBelow(block.id));
        }
        let grip = grip.on_hover_text("Turn into, delete");
        egui::Popup::menu(&grip).show(|ui| {
            ui.set_min_width(180.0);
            ui.menu_button("Turn into", |ui| {
                for kind in BlockKind::ALL {
                    let on = kind == block.content.block_kind();
                    if ui.selectable_label(on, kind.label()).clicked() {
                        push(Action::TurnInto(block.id, kind));
                        ui.close();
                    }
                }
            });
            if ui.button("Add block below").clicked() {
                push(Action::AddBelow(block.id));
            }
            if ui
                .button(egui::RichText::new(format!("{}  Delete", icon::TRASH)).color(p.task[0]))
                .clicked()
            {
                push(Action::Delete(block.id));
            }
        });

        // an open toggle with nothing inside invites a first block
        if matches!(block.content, BlockContent::Toggle { .. })
            && self.open_toggles.contains(&block.id)
            && !self
                .blocks
                .iter()
                .any(|b| b.parent_block_id == Some(block.id))
        {
            ui.horizontal(|ui| {
                ui.add_space(pad + indent + INDENT_W + MARK_W);
                let t = egui::RichText::new("Empty toggle. Click to add a block.")
                    .size(14.0)
                    .color(p.muted);
                if ui.add(egui::Button::new(t).frame(false)).clicked() {
                    push(Action::AddChild(block.id));
                }
            });
        }
        row_rect
    }

    /// The block's text box. Returns its response, the y of the middle of its
    /// first row (to line markers up), and the cursor's row and the row count.
    #[allow(clippy::too_many_arguments)]
    fn text_field(
        &mut self,
        ui: &mut egui::Ui,
        block: quillo_core::Id,
        size: f32,
        family: FontFamily,
        color: Color32,
        strike: bool,
        width: f32,
        hint: &str,
    ) -> (egui::Response, f32, usize, usize) {
        let p = self.pal();
        let font = FontId::new(size, family);
        let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, wrap: f32| {
            let mut job = LayoutJob::default();
            job.append(
                text.as_str(),
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color,
                    line_height: Some(size * 1.5),
                    strikethrough: if strike {
                        Stroke::new(1.0, p.muted)
                    } else {
                        Stroke::NONE
                    },
                    ..Default::default()
                },
            );
            job.wrap.max_width = wrap;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let text = self.texts.entry(block).or_default();
        let out = egui::TextEdit::multiline(text)
            .id(block_id(block))
            .frame(egui::Frame::NONE)
            .margin(Margin::ZERO)
            .desired_width(width)
            .desired_rows(1)
            .hint_text(
                egui::RichText::new(hint)
                    .color(p.muted.gamma_multiply(0.7))
                    .size(size),
            )
            .layouter(&mut layouter)
            .show(ui);
        let first_y = out
            .galley
            .rows
            .first()
            .map_or(out.galley_pos.y + size * 0.75, |r| {
                out.galley_pos.y + r.rect().center().y
            });
        let rows = out.galley.rows.len().max(1);
        let cursor_row = out
            .cursor_range
            .map_or(0, |c| out.galley.layout_from_cursor(c.primary).row);
        (out.response.response, first_y, cursor_row, rows)
    }

    /// Keys a focused block handles itself, before its text box sees them.
    fn block_keys(
        &mut self,
        ui: &mut egui::Ui,
        content: &BlockContent,
        id: quillo_core::Id,
        push: &mut impl FnMut(Action),
    ) {
        let st = TextEditState::load(ui.ctx(), block_id(id));
        let range = st.and_then(|s| s.cursor.char_range());
        let (at, collapsed) = range.map_or((0, true), |r| (r.primary.index.0, r.is_empty()));
        let (row, rows) = self
            .caret_row
            .filter(|c| c.0 == id)
            .map_or((0, 1), |c| (c.1, c.2));
        let code = matches!(content, BlockContent::Code { .. });
        ui.input_mut(|i| {
            // in code, Enter is a new line; Ctrl+Enter leaves the block
            if code {
                if i.consume_key(Modifiers::COMMAND, Key::Enter) {
                    push(Action::AddBelow(id));
                }
            } else if i.consume_key(Modifiers::NONE, Key::Enter) {
                push(Action::Enter(id, at));
            }
            if i.consume_key(Modifiers::SHIFT, Key::Tab) {
                push(Action::Outdent(id));
            } else if i.consume_key(Modifiers::NONE, Key::Tab) {
                push(Action::Indent(id));
            }
            if collapsed && at == 0 && i.consume_key(Modifiers::NONE, Key::Backspace) {
                push(Action::BackspaceAtStart(id));
            }
            if collapsed && row == 0 && i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                push(Action::FocusPrev(id));
            }
            if collapsed && row + 1 >= rows && i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                push(Action::FocusNext(id));
            }
        });
    }

    /// Bullet, number, checkbox, toggle arrow or quote bar in front of the text.
    #[allow(clippy::too_many_arguments)]
    fn paint_marker(
        &self,
        ui: &mut egui::Ui,
        content: &BlockContent,
        row: Row,
        mark: egui::Rect,
        cy: f32,
        text: &egui::Response,
        push: &mut impl FnMut(Action),
    ) {
        let p = self.pal();
        let center = egui::pos2(mark.center().x - 3.0, cy);
        let painter = ui.painter();
        match content {
            BlockContent::BulletedListItem { .. } => {
                let dot = ["•", "◦", "▪"][row.depth % 3];
                painter.text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    dot,
                    FontId::proportional(TEXT_SIZE + 2.0),
                    p.text,
                );
            }
            BlockContent::NumberedListItem { .. } => {
                let n = format!("{}.", row.number.unwrap_or(1));
                painter.text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    n,
                    FontId::proportional(TEXT_SIZE),
                    p.text,
                );
            }
            BlockContent::ToDo { checked, .. } => {
                let r = egui::Rect::from_center_size(center, egui::Vec2::splat(16.0));
                let resp = ui.interact(
                    r.expand(3.0),
                    egui::Id::unique(("quillo-check", row.id)),
                    Sense::click(),
                );
                if *checked {
                    painter.rect_filled(r, 3.0, p.link);
                    painter.text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        icon::CHECK,
                        FontId::proportional(13.0),
                        p.bg,
                    );
                } else {
                    let c = if resp.hovered() { p.text } else { p.muted };
                    painter.rect_stroke(r, 3.0, Stroke::new(1.5, c), egui::StrokeKind::Inside);
                }
                if resp.clicked() {
                    push(Action::ToggleCheck(row.id));
                }
            }
            BlockContent::Toggle { .. } => {
                let open = self.open_toggles.contains(&row.id);
                let r = egui::Rect::from_center_size(center, egui::Vec2::splat(20.0));
                let resp = icon_button_at(
                    ui,
                    r,
                    egui::Id::unique(("quillo-toggle", row.id)),
                    if open {
                        icon::CHEVRON_DOWN
                    } else {
                        icon::CHEVRON
                    },
                    if open { "Close" } else { "Open" },
                    false,
                );
                if resp.clicked() {
                    push(Action::ToggleOpen(row.id));
                }
            }
            BlockContent::Quote { .. } => {
                let x = mark.left() + 4.0;
                let y = text.rect.y_range();
                painter.vline(x, y, Stroke::new(3.0, p.link));
            }
            _ => {}
        }
    }
}

/// What the editor collected during a frame.
enum TitleOrBlock {
    Title,
    Block(Action),
}

/// A to-do's due date at the end of its row: "today 17:00" (red once it has
/// passed), or a faint clock on hover when it has none. Clicking it opens a
/// box where a date is typed in plain words ("tomorrow 9am", "fri", "in 2h").
fn due_chip(
    ui: &mut egui::Ui,
    p: &crate::theme::Palette,
    block: quillo_core::Id,
    due: Option<chrono::NaiveDateTime>,
    checked: bool,
    show: bool,
    push: &mut impl FnMut(Action),
) {
    let now = super::reminders::now();
    let chip_id = egui::Id::unique(("quillo-due", block));
    let open = egui::Popup::is_id_open(ui.ctx(), chip_id.with("popup"));
    ui.add_space(8.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(DUE_W - 8.0, 26.0), Sense::click());
    let resp = resp.on_hover_text("Due date and reminder");
    let (text, color) = match due {
        Some(d) => {
            let late = d < now && !checked;
            let c = if checked {
                p.muted
            } else if late {
                p.task[0]
            } else {
                p.link
            };
            (
                format!("{} {}", icon::CLOCK, quillo_core::due::format_due(d, now)),
                c,
            )
        }
        None if show || open || resp.hovered() => (format!("{} Due", icon::CLOCK), p.muted),
        None => (String::new(), p.muted),
    };
    if !text.is_empty() {
        if resp.hovered() || open {
            ui.painter().rect_filled(rect, 4.0, p.surface);
        }
        let galley = ui
            .painter()
            .layout_no_wrap(text, FontId::proportional(12.5), color);
        let pos = egui::pos2(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0);
        ui.painter().with_clip_rect(rect).galley(pos, galley, color);
    }
    if resp.clicked() {
        // start the box with the date that is set, in a form it reads back
        let start = due
            .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default();
        ui.data_mut(|m| m.insert_temp(chip_id.with("typed"), start));
    }
    egui::Popup::from_toggle_button_response(&resp)
        .id(chip_id.with("popup"))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(240.0);
            let mut typed: String = ui
                .data(|m| m.get_temp(chip_id.with("typed")))
                .unwrap_or_default();
            ui.label(egui::RichText::new("Due").color(p.muted).size(12.0));
            let field = ui.add(
                egui::TextEdit::singleline(&mut typed)
                    .hint_text("tomorrow 9am, fri 5pm, in 2h")
                    .desired_width(f32::INFINITY),
            );
            if field.changed() {
                ui.data_mut(|m| m.insert_temp(chip_id.with("typed"), typed.clone()));
            }
            if !field.has_focus() && typed.is_empty() && due.is_none() {
                field.request_focus();
            }
            let parsed = quillo_core::due::parse_due(&typed, now);
            let preview = match (&parsed, typed.trim().is_empty()) {
                (_, true) => "Type a day or a time".to_string(),
                (Some(d), _) => quillo_core::due::format_due(*d, now),
                (None, _) => "I can't read that date".to_string(),
            };
            ui.label(egui::RichText::new(preview).color(p.muted).size(12.0));
            ui.add_space(4.0);
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.horizontal(|ui| {
                let set = ui.add_enabled(parsed.is_some(), egui::Button::new("Set"));
                if (set.clicked() || enter)
                    && let Some(a) = super::reminders::due_action(block, &typed, now)
                {
                    push(a);
                    ui.close();
                }
                if due.is_some() && ui.button("Clear").clicked() {
                    push(Action::SetDue(block, None));
                    ui.close();
                }
            });
            // past due: quiet it without ticking it
            if due.is_some_and(|d| d <= now) && !checked {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let snooze = format!("Snooze {} min", quillo_core::reminder::SNOOZE_MINUTES);
                    if ui.button(snooze).clicked() {
                        push(Action::SnoozeDue(block));
                        ui.close();
                    }
                    if ui
                        .button("Stop reminders")
                        .on_hover_text("No more reminders for this date")
                        .clicked()
                    {
                        push(Action::StopDue(block));
                        ui.close();
                    }
                });
            }
        });
}
