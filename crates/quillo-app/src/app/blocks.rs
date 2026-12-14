//! What the keys do inside blocks: typing, Enter, Backspace, Tab, Shift+Tab,
//! arrows, markdown shortcuts, and the block menu's actions. No drawing here,
//! so all of it can be tested without a window.

use super::{Caret, Quillo};
use quillo_core::{BlockContent, BlockKind, Id};
use quillo_store::BlockPlace;

/// Something a block asked for while it was drawn. Collected during the frame
/// and done afterwards, so nothing changes while the UI still borrows it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Action {
    /// The text was edited.
    Edited(Id, String),
    /// Enter with the cursor after this many characters: split the block.
    Enter(Id, usize),
    /// Backspace with the cursor at the very start.
    BackspaceAtStart(Id),
    Indent(Id),
    Outdent(Id),
    /// Arrow up from the first row / down from the last row.
    FocusPrev(Id),
    FocusNext(Id),
    ToggleCheck(Id),
    ToggleOpen(Id),
    TurnInto(Id, BlockKind),
    SetLanguage(Id, String),
    AddBelow(Id),
    /// Add a first block inside an empty toggle.
    AddChild(Id),
    Delete(Id),
    /// Set or clear a to-do's due date.
    SetDue(Id, Option<chrono::NaiveDateTime>),
    /// Quiet a due to-do's reminders for a while.
    SnoozeDue(Id),
    /// Stop a due to-do's repeating reminders.
    StopDue(Id),
    /// Fill the blank page from the template with this key.
    UseTemplate(&'static str),
    /// A click in the empty space under the last block.
    ClickBelow,
    OpenPage(Id),
}

/// Byte offset of the `chars`-th character (egui cursors count characters,
/// Rust strings slice by bytes; mixing them up breaks non-English text).
pub(crate) fn char_to_byte(s: &str, chars: usize) -> usize {
    s.char_indices().nth(chars).map_or(s.len(), |(b, _)| b)
}

impl Quillo {
    pub(crate) fn apply(&mut self, action: Action) {
        // Any edit may add, tick or remove a to-do with a due date.
        self.remind.dirty = true;
        match action {
            Action::Edited(id, text) => self.edit_text(id, &text),
            Action::Enter(id, at) => self.enter(id, at),
            Action::BackspaceAtStart(id) => self.backspace_at_start(id),
            Action::Indent(id) => self.indent(id),
            Action::Outdent(id) => self.outdent(id),
            Action::FocusPrev(id) => self.focus_neighbour(id, false),
            Action::FocusNext(id) => self.focus_neighbour(id, true),
            Action::ToggleCheck(id) => self.toggle_check(id),
            Action::ToggleOpen(id) => {
                if !self.open_toggles.remove(&id) {
                    self.open_toggles.insert(id);
                }
                self.layout_rows();
            }
            Action::TurnInto(id, kind) => self.turn_into(id, kind),
            Action::SetLanguage(id, lang) => self.set_language(id, lang),
            Action::AddBelow(id) => {
                if let Some(new) = self.insert_after(id, BlockKind::Paragraph.empty()) {
                    self.focus = Some((new, Caret::Start));
                }
            }
            Action::AddChild(id) => self.add_child(id),
            Action::Delete(id) => self.delete_block(id),
            Action::ClickBelow => self.click_below(),
            Action::OpenPage(id) => self.open_page(id),
            Action::UseTemplate(key) => self.use_template_here(key),
            Action::SetDue(id, due) => self.set_due(id, due),
            Action::SnoozeDue(id) => self.quiet_due(id, false),
            Action::StopDue(id) => self.quiet_due(id, true),
        }
    }

    /// Save new text for a block. A markdown shortcut typed at the start of a
    /// plain text block turns it into that kind (`# ` → heading, and so on).
    pub(crate) fn edit_text(&mut self, id: Id, text: &str) {
        let Some(block) = self.block(id).cloned() else {
            return;
        };
        self.texts.insert(id, text.to_string());
        if matches!(block.content, BlockContent::Paragraph { .. })
            && let Some((kind, used)) = BlockKind::from_shortcut(text)
        {
            let rest = &text[used..];
            if kind == BlockKind::Divider {
                // the line becomes a divider and typing goes on below it
                self.save_content(id, BlockContent::Divider);
                if let Some(new) = self.insert_after(id, BlockKind::Paragraph.empty()) {
                    self.focus = Some((new, Caret::Start));
                }
            } else {
                let mut content = kind.empty();
                content.set_text(rest);
                self.save_content(id, content);
                self.texts.insert(id, rest.to_string());
                self.focus = Some((id, Caret::Start));
            }
            return;
        }
        let mut content = block.content.clone();
        content.set_text(text);
        if content != block.content {
            self.save_content(id, content);
        }
    }

    /// Write a block's content and update the copy we draw from.
    pub(super) fn save_content(&mut self, id: Id, content: BlockContent) -> bool {
        let r = self.store.update_block(id, content);
        let Some(saved) = self.ok(r) else {
            return false;
        };
        let kind_changed = self
            .block(id)
            .is_some_and(|b| b.content.kind() != saved.content.kind());
        if let Some(b) = self.blocks.iter_mut().find(|b| b.id == id) {
            *b = saved;
        }
        if kind_changed {
            self.layout_rows(); // numbering may change
        }
        true
    }

    /// Add `content` right after block `id`, as its next sibling. Returns the new id.
    pub(crate) fn insert_after(&mut self, id: Id, content: BlockContent) -> Option<Id> {
        let b = self.block(id)?.clone();
        let place = BlockPlace {
            page_id: b.page_id,
            parent_block_id: b.parent_block_id,
            position: Some(b.position + 1),
        };
        let r = self.store.create_block(place, content);
        let new = self.ok(r)?;
        self.load_blocks();
        Some(new.id)
    }

    /// Enter: split the block at the cursor. The text after the cursor moves
    /// to a new block below. Lists and to-dos continue as the same kind; an
    /// empty list item turns back into plain text instead (as in Notion).
    pub(crate) fn enter(&mut self, id: Id, at: usize) {
        let Some(block) = self.block(id).cloned() else {
            return;
        };
        let text = self.texts.get(&id).cloned().unwrap_or_default();
        let listy = matches!(
            block.content,
            BlockContent::BulletedListItem { .. }
                | BlockContent::NumberedListItem { .. }
                | BlockContent::ToDo { .. }
                | BlockContent::Toggle { .. }
        );
        if listy && text.is_empty() {
            self.turn_into(id, BlockKind::Paragraph);
            return;
        }
        let split = char_to_byte(&text, at);
        let (keep, moved) = (text[..split].to_string(), text[split..].to_string());
        if !moved.is_empty() {
            self.edit_text(id, &keep);
        }
        let kind = match block.content.block_kind() {
            k @ (BlockKind::BulletedList | BlockKind::NumberedList | BlockKind::ToDo) => k,
            BlockKind::Toggle => BlockKind::Toggle,
            _ => BlockKind::Paragraph,
        };
        let mut content = kind.empty();
        content.set_text(&moved);
        // An open toggle's new line goes inside it, at the top (as in Notion).
        let new = if matches!(block.content, BlockContent::Toggle { .. })
            && self.open_toggles.contains(&id)
        {
            let place = BlockPlace {
                page_id: block.page_id,
                parent_block_id: Some(id),
                position: Some(0),
            };
            let r = self.store.create_block(
                place,
                BlockKind::Paragraph.with_text(quillo_core::RichText::plain(moved.as_str())),
            );
            let made = self.ok(r).map(|b| b.id);
            self.load_blocks();
            made
        } else {
            self.insert_after(id, content)
        };
        if let Some(new) = new {
            self.focus = Some((new, Caret::Start));
        }
    }

    /// Backspace at the start of a block: a styled block turns back into
    /// text; a nested one moves out a level; otherwise it joins the block above.
    pub(crate) fn backspace_at_start(&mut self, id: Id) {
        let Some(block) = self.block(id).cloned() else {
            return;
        };
        if !matches!(block.content, BlockContent::Paragraph { .. }) {
            self.turn_into(id, BlockKind::Paragraph);
            self.focus = Some((id, Caret::Start));
            return;
        }
        if block.parent_block_id.is_some() {
            self.outdent(id);
            return;
        }
        let Some(i) = self.rows.iter().position(|r| r.id == id) else {
            return;
        };
        let Some(prev) = i.checked_sub(1).map(|j| self.rows[j].id) else {
            return;
        };
        let Some(prev_block) = self.block(prev).cloned() else {
            return;
        };
        if matches!(prev_block.content, BlockContent::Divider) {
            self.delete_block(prev);
            self.focus = Some((id, Caret::Start));
            return;
        }
        let has_children = self.blocks.iter().any(|b| b.parent_block_id == Some(id));
        if has_children {
            return; // nothing sensible to join into; leave it
        }
        // join: the text goes onto the end of the block above
        let above = self.texts.get(&prev).cloned().unwrap_or_default();
        let here = self.texts.get(&id).cloned().unwrap_or_default();
        let caret = above.chars().count();
        self.edit_text(prev, &format!("{above}{here}"));
        self.delete_block(id);
        self.focus = Some((prev, Caret::At(caret)));
    }

    /// Tab: nest the block under the block above it (its previous sibling).
    pub(crate) fn indent(&mut self, id: Id) {
        let Some(b) = self.block(id).cloned() else {
            return;
        };
        let Some(prev) = self
            .blocks
            .iter()
            .find(|o| o.parent_block_id == b.parent_block_id && o.position == b.position - 1)
            .cloned()
        else {
            return; // first in its list: nothing to nest under
        };
        if !prev.content.can_have_children() {
            return;
        }
        let place = BlockPlace {
            page_id: b.page_id,
            parent_block_id: Some(prev.id),
            position: None,
        };
        let r = self.store.move_block(id, place);
        if self.ok(r).is_some() {
            self.open_toggles.insert(prev.id); // so it stays in view
            self.load_blocks();
            self.keep_caret(id);
        }
    }

    /// Shift+Tab: move the block out one level, right after its parent.
    pub(crate) fn outdent(&mut self, id: Id) {
        let Some(b) = self.block(id).cloned() else {
            return;
        };
        let Some(parent) = b.parent_block_id.and_then(|p| self.block(p).cloned()) else {
            return;
        };
        let place = BlockPlace {
            page_id: b.page_id,
            parent_block_id: parent.parent_block_id,
            position: Some(parent.position + 1),
        };
        let r = self.store.move_block(id, place);
        if self.ok(r).is_some() {
            self.load_blocks();
            self.keep_caret(id);
        }
    }

    /// After a move, give the block the keyboard back with the cursor where it was.
    fn keep_caret(&mut self, id: Id) {
        let at = self.caret_row.filter(|c| c.0 == id).map(|_| Caret::End);
        self.focus = Some((id, at.unwrap_or(Caret::End)));
    }

    /// Arrow keys past the first or last row go to the block above or below.
    pub(crate) fn focus_neighbour(&mut self, id: Id, down: bool) {
        let Some(i) = self.rows.iter().position(|r| r.id == id) else {
            return;
        };
        let mut j = i;
        loop {
            j = if down {
                j + 1
            } else {
                match j.checked_sub(1) {
                    Some(j) => j,
                    None => return,
                }
            };
            let Some(row) = self.rows.get(j) else { return };
            if self.block(row.id).is_some_and(|b| b.content.has_text()) {
                let caret = if down { Caret::Start } else { Caret::End };
                self.focus = Some((row.id, caret));
                return;
            }
        }
    }

    pub(crate) fn toggle_check(&mut self, id: Id) {
        let Some(b) = self.block(id).cloned() else {
            return;
        };
        if let BlockContent::ToDo { text, checked, due } = b.content {
            self.save_content(
                id,
                BlockContent::ToDo {
                    text,
                    checked: !checked,
                    due,
                },
            );
        }
    }

    pub(crate) fn turn_into(&mut self, id: Id, kind: BlockKind) {
        let Some(b) = self.block(id).cloned() else {
            return;
        };
        if self.save_content(id, b.content.turned_into(kind)) {
            self.load_blocks();
            if kind == BlockKind::Toggle {
                self.open_toggles.insert(id);
                self.layout_rows();
            }
            if kind != BlockKind::Divider {
                self.focus = Some((id, Caret::End));
            }
        }
    }

    pub(crate) fn set_language(&mut self, id: Id, lang: String) {
        let Some(b) = self.block(id).cloned() else {
            return;
        };
        if let BlockContent::Code { code, .. } = b.content {
            let language = Some(lang.trim().to_string()).filter(|l| !l.is_empty());
            self.save_content(id, BlockContent::Code { code, language });
        }
    }

    pub(crate) fn add_child(&mut self, parent: Id) {
        let Some(b) = self.block(parent).cloned() else {
            return;
        };
        let place = BlockPlace {
            page_id: b.page_id,
            parent_block_id: Some(parent),
            position: Some(0),
        };
        let r = self.store.create_block(place, BlockKind::Paragraph.empty());
        if let Some(new) = self.ok(r) {
            self.open_toggles.insert(parent);
            self.load_blocks();
            self.focus = Some((new.id, Caret::Start));
        }
    }

    /// Delete a block (and what is nested in it); the keyboard goes to the
    /// block above.
    pub(crate) fn delete_block(&mut self, id: Id) {
        let prev = self
            .rows
            .iter()
            .position(|r| r.id == id)
            .and_then(|i| i.checked_sub(1))
            .map(|i| self.rows[i].id);
        let r = self.store.delete_block(id);
        if self.ok(r).is_some() {
            self.texts.remove(&id);
            self.load_blocks();
            if let Some(prev) = prev.filter(|p| self.block(*p).is_some()) {
                self.focus = Some((prev, Caret::End));
            }
        }
    }

    /// A click under the last block: type there. Reuses the last block if it
    /// is already an empty line of text, like Notion.
    pub(crate) fn click_below(&mut self) {
        let Some(last) = self.rows.last().copied() else {
            return;
        };
        let reuse = last.depth == 0
            && self.block(last.id).is_some_and(|b| {
                matches!(b.content, BlockContent::Paragraph { .. })
                    && b.content.plain_text().is_empty()
            });
        if reuse {
            self.focus = Some((last.id, Caret::Start));
            return;
        }
        let Some(page) = self.current else { return };
        let r = self
            .store
            .create_block(BlockPlace::end_of(page), BlockKind::Paragraph.empty());
        if let Some(new) = self.ok(r) {
            self.load_blocks();
            self.focus = Some((new.id, Caret::Start));
        }
    }
}
