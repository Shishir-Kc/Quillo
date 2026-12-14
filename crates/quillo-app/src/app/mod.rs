//! The Quillo app. All state lives in [`Quillo`]; each piece of the UI is an
//! `impl Quillo` block in its own file, the same pattern as Notefy:
//!
//! | File | What lives there |
//! |---|---|
//! | `mod.rs` | `Quillo` (all state), opening pages, the per-frame layout, shortcuts. |
//! | `sidebar.rs` | Left panel: the page tree (nest by drag and drop), new page, delete. |
//! | `editor.rs` | The open page: breadcrumb, title, blocks drawn one by one. |
//! | `blocks.rs` | What block keys do (Enter, Backspace, Tab, shortcuts). No drawing. |
//! | `welcome.rs` | The pages made on the very first start. |
//! | `widgets.rs` | Icon buttons and truncated labels, as in Notefy. |
//!
//! The store is the source of truth: every edit is written to SQLite at once,
//! and after a change in structure (new block, move, delete) the page's
//! blocks are read back, so what is drawn is always what is saved.

mod blocks;
mod editor;
mod reminders;
mod sidebar;
mod templates;
mod welcome;
mod widgets;

use crate::theme::{DARK, Palette, apply_theme, install_fonts};
use eframe::egui::{self, Margin};
use quillo_core::{Block, BlockContent, BlockNode, Id, Page};
use quillo_store::{NewPage, Store, StoreResult};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::{Duration, Instant},
};

/// Below this window width the sidebar hides itself, as in Notefy.
const NARROW: f32 = 700.0;

/// One visible block, in the order it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Row {
    pub id: Id,
    /// How deep it is nested (0 = directly on the page).
    pub depth: usize,
    /// For numbered list items, the number shown (1, 2, 3…).
    pub number: Option<usize>,
}

/// Where to put the text cursor when a block gets focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Caret {
    Start,
    End,
    /// After this many characters.
    At(usize),
}

pub(crate) struct Quillo {
    store: Store,
    /// The database file, shown in the sidebar (`None` = in memory).
    db_path: Option<PathBuf>,
    /// Every page, for the sidebar tree.
    pages: Vec<Page>,
    /// Pages whose subpages are shown in the sidebar.
    expanded: HashSet<Id>,
    /// The open page.
    current: Option<Id>,
    /// The open page's title as typed.
    title_edit: String,
    /// Select the title next frame (after "New page").
    focus_title: bool,
    /// The open page's blocks, flat, as stored.
    blocks: Vec<Block>,
    /// The visible blocks in drawing order (children of closed toggles left out).
    rows: Vec<Row>,
    /// Text being edited, one buffer per block.
    texts: HashMap<Id, String>,
    /// Toggles that are open (not saved, like Notion's default).
    open_toggles: HashSet<Id>,
    /// Give this block the keyboard next frame.
    focus: Option<(Id, Caret)>,
    /// The focused block's cursor row and row count, from the last frame
    /// (arrow keys leave a block from its first or last row).
    caret_row: Option<(Id, usize, usize)>,
    /// The block under the mouse last frame (its handles show).
    hovered: Option<Id>,
    sidebar_open: bool,
    /// Sidebar hidden because the window got narrow (comes back when wide).
    auto_hidden: bool,
    narrow: bool,
    /// Page waiting for "Delete?" to be answered.
    pending_delete: Option<Id>,
    /// Reminders: the worker, the settings and the Upcoming list.
    remind: reminders::RemindState,
    /// A short message in the corner, like an error, and when it was shown.
    notice: Option<(String, Instant)>,
}

impl Quillo {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>, db_path: PathBuf) -> Self {
        install_fonts(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx);
        if let Some(dir) = db_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut app = match Store::open(&db_path) {
            Ok(store) => Self::with_store(store, Some(db_path)),
            Err(e) => {
                // Still start, so the message can be read, but keep nothing.
                let mut app = Self::with_store(
                    Store::in_memory().expect("in-memory SQLite always opens"),
                    None,
                );
                app.say(format!(
                    "Couldn't open {}: {e}. Changes won't be saved.",
                    db_path.display()
                ));
                app
            }
        };
        app.start_reminders(&cc.egui_ctx);
        app
    }

    /// App state over `store`, without any egui setup (also used by tests).
    pub(crate) fn with_store(store: Store, db_path: Option<PathBuf>) -> Self {
        let mut app = Self {
            store,
            db_path,
            pages: vec![],
            expanded: HashSet::new(),
            current: None,
            title_edit: String::new(),
            focus_title: false,
            blocks: vec![],
            rows: vec![],
            texts: HashMap::new(),
            open_toggles: HashSet::new(),
            focus: None,
            caret_row: None,
            hovered: None,
            sidebar_open: true,
            auto_hidden: false,
            narrow: false,
            pending_delete: None,
            notice: None,
            remind: reminders::RemindState::default(),
        };
        app.reload_pages();
        if app.pages.is_empty() {
            let r = welcome::create(&mut app.store);
            app.ok(r);
            app.reload_pages();
        }
        if let Some(first) = app.roots().first().map(|p| p.id) {
            app.open_page(first);
        }
        app
    }

    pub(crate) fn pal(&self) -> &'static Palette {
        &DARK
    }

    /// Show a short message in the corner for a few seconds.
    pub(crate) fn say(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), Instant::now()));
    }

    /// Unwrap a store result, showing the error instead of crashing.
    pub(crate) fn ok<T>(&mut self, r: StoreResult<T>) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.say(e.to_string());
                None
            }
        }
    }

    // ----------------------------------------------------------------- pages

    pub(crate) fn reload_pages(&mut self) {
        let r = self.store.all_pages();
        if let Some(mut pages) = self.ok(r) {
            pages.sort_by_key(|p| p.position);
            self.pages = pages;
        }
    }

    /// Top-level pages, in order.
    pub(crate) fn roots(&self) -> Vec<&Page> {
        self.children_of(None)
    }

    /// Pages directly inside `parent`, in order.
    pub(crate) fn children_of(&self, parent: Option<Id>) -> Vec<&Page> {
        self.pages
            .iter()
            .filter(|p| p.parent_id == parent)
            .collect()
    }

    pub(crate) fn page(&self, id: Id) -> Option<&Page> {
        self.pages.iter().find(|p| p.id == id)
    }

    /// The open page and the pages above it, top level first.
    pub(crate) fn current_path(&self) -> Vec<&Page> {
        let mut path = vec![];
        let mut at = self.current.and_then(|id| self.page(id));
        while let Some(p) = at {
            path.push(p);
            at = p.parent_id.and_then(|id| self.page(id));
        }
        path.reverse();
        path
    }

    /// Open a page: load its blocks and show the pages above it in the sidebar.
    pub(crate) fn open_page(&mut self, id: Id) {
        let Some(page) = self.page(id).cloned() else {
            return;
        };
        self.current = Some(id);
        self.title_edit = page.title;
        self.open_toggles.clear();
        self.focus = None;
        self.caret_row = None;
        // unfold the sidebar down to it
        let mut at = page.parent_id;
        while let Some(p) = at {
            self.expanded.insert(p);
            at = self.page(p).and_then(|p| p.parent_id);
        }
        self.load_blocks();
    }

    /// Make a page inside `parent` (`None` = top level) and open it with its
    /// title ready to type.
    pub(crate) fn new_page(&mut self, parent: Option<Id>) {
        let r = self.store.create_page(NewPage {
            parent_id: parent,
            ..Default::default()
        });
        let Some(page) = self.ok(r) else { return };
        if let Some(p) = parent {
            self.expanded.insert(p);
        }
        self.reload_pages();
        self.open_page(page.id);
        self.focus_title = true;
    }

    /// Save the title as typed.
    pub(crate) fn rename_current(&mut self) {
        let Some(id) = self.current else { return };
        let title = self.title_edit.clone();
        let r = self.store.rename_page(id, &title);
        if let Some(page) = self.ok(r)
            && let Some(p) = self.pages.iter_mut().find(|p| p.id == id)
        {
            *p = page;
        }
    }

    /// Move a page into `parent` (`None` = top level), at the end.
    pub(crate) fn move_page(&mut self, id: Id, parent: Option<Id>) {
        let r = self.store.move_page(id, parent, None);
        if self.ok(r).is_some() {
            if let Some(p) = parent {
                self.expanded.insert(p);
            }
            self.reload_pages();
        }
    }

    /// Delete a page and all inside it. If the open page went with it, open
    /// another one.
    pub(crate) fn delete_page(&mut self, id: Id) {
        let open_gone = self.current_path().iter().any(|p| p.id == id);
        let parent = self.page(id).and_then(|p| p.parent_id);
        let r = self.store.delete_page(id);
        if self.ok(r).is_none() {
            return;
        }
        self.reload_pages();
        if open_gone {
            self.current = None;
            self.blocks.clear();
            self.rows.clear();
            let next = parent.or_else(|| self.roots().first().map(|p| p.id));
            if let Some(next) = next {
                self.open_page(next);
            }
        }
    }

    // ---------------------------------------------------------------- blocks

    /// Read the open page's blocks back from the store and lay them out.
    pub(crate) fn load_blocks(&mut self) {
        let Some(page) = self.current else { return };
        let r = self.store.blocks(page);
        let Some(mut blocks) = self.ok(r) else { return };
        if blocks.is_empty() {
            // a page always has a line to type in
            let r = self.store.create_block(
                quillo_store::BlockPlace::end_of(page),
                BlockContent::Paragraph {
                    text: Default::default(),
                },
            );
            blocks.extend(self.ok(r));
        }
        self.blocks = blocks;
        // fresh buffers, but keep a buffer for blocks that are still here so
        // an IME or half-typed text is never thrown away mid-word
        let keep: HashMap<Id, String> = std::mem::take(&mut self.texts);
        for b in &self.blocks {
            let text = keep
                .get(&b.id)
                .filter(|t| **t == b.content.plain_text())
                .cloned()
                .unwrap_or_else(|| b.content.plain_text());
            self.texts.insert(b.id, text);
        }
        self.layout_rows();
    }

    /// Work out `rows`: the blocks to draw, in order, with depth and numbers.
    pub(crate) fn layout_rows(&mut self) {
        fn walk(nodes: &[BlockNode], depth: usize, open: &HashSet<Id>, out: &mut Vec<Row>) {
            let mut number = 0;
            for n in nodes {
                let numbered = matches!(n.block.content, BlockContent::NumberedListItem { .. });
                number = if numbered { number + 1 } else { 0 };
                out.push(Row {
                    id: n.block.id,
                    depth,
                    number: numbered.then_some(number),
                });
                let closed = matches!(n.block.content, BlockContent::Toggle { .. })
                    && !open.contains(&n.block.id);
                if !closed {
                    walk(&n.children, depth + 1, open, out);
                }
            }
        }
        let tree = BlockNode::build_tree(self.blocks.clone());
        let mut rows = vec![];
        walk(&tree, 0, &self.open_toggles, &mut rows);
        self.rows = rows;
    }

    pub(crate) fn block(&self, id: Id) -> Option<&Block> {
        self.blocks.iter().find(|b| b.id == id)
    }

    // ------------------------------------------------------------------ keys

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        // Ctrl+Shift+N is checked first: egui's Ctrl+N match ignores an extra
        // Shift, so checking Ctrl+N first would swallow Ctrl+Shift+N.
        let (new_sub, new_top, sidebar) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::N),
                i.consume_key(Modifiers::COMMAND, Key::N),
                i.consume_key(Modifiers::COMMAND, Key::Backslash),
            )
        });
        if new_sub {
            self.new_page(self.current);
        } else if new_top {
            self.new_page(None);
        }
        if sidebar {
            self.sidebar_open = !self.sidebar_open;
        }
    }

    /// The message in the bottom-right corner, if any.
    fn notice_corner(&mut self, ui: &mut egui::Ui) {
        const SHOW_FOR: Duration = Duration::from_secs(5);
        let Some((msg, at)) = &self.notice else {
            return;
        };
        if at.elapsed() > SHOW_FOR {
            self.notice = None;
            return;
        }
        let p = self.pal();
        let rect = ui.max_rect();
        egui::Area::new(egui::Id::unique("quillo-notice"))
            .fixed_pos(rect.right_bottom() - egui::vec2(380.0, 64.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(p.panel)
                    .stroke(egui::Stroke::new(1.0, p.border))
                    .corner_radius(6)
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_max_width(340.0);
                        ui.label(egui::RichText::new(msg.as_str()).color(p.task[0]));
                    });
            });
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
}

impl eframe::App for Quillo {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let p = self.pal();
        self.shortcuts(&ctx);
        self.reminder_tick(&ctx);

        // narrow window: give the page the room (the sidebar can still be opened by hand)
        let win_w = ui.available_width();
        if (win_w < NARROW) != self.narrow {
            self.narrow = !self.narrow;
            if self.narrow {
                self.auto_hidden = std::mem::take(&mut self.sidebar_open);
            } else if std::mem::take(&mut self.auto_hidden) {
                self.sidebar_open = true;
            }
        }

        let before = self.sidebar_open;
        let mut open = before;
        egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(270.0)
            .size_range(200.0..=(win_w - 320.0).clamp(200.0, 480.0))
            .frame(egui::Frame::new().fill(p.panel))
            .show_collapsible(ui, &mut open, |ui| self.sidebar(ui));
        if open != before {
            self.sidebar_open = open;
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.bg))
            .show(ui, |ui| {
                egui::Panel::top("nav-bar")
                    .exact_size(40.0)
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::new()
                            .fill(p.bg)
                            .inner_margin(Margin::symmetric(12, 0)),
                    )
                    .show(ui, |ui| self.nav_bar(ui));
                self.editor(ui);
                self.notice_corner(ui);
            });

        self.delete_dialog(&ctx);
    }
}

#[cfg(test)]
mod tests;
