//! Templates in the app: start a page from one, or fill a blank page with one.
//!
//! The templates themselves live in `quillo_core::template`; this file only
//! connects them to the sidebar menu and to the "Start with a template" list
//! on a blank page.

use super::Quillo;
use quillo_core::{Id, Template, TemplateContext, template};

impl Quillo {
    /// The templates on offer, filled in with today's date and the time.
    pub(crate) fn templates(&self) -> Vec<Template> {
        template::builtin(&TemplateContext::now())
    }

    /// Make a page from the template `key` inside `parent` (`None` = top
    /// level) and open it.
    pub(crate) fn new_from_template(&mut self, parent: Option<Id>, key: &str) {
        let Some(t) = template::find(key, &TemplateContext::now()) else {
            return;
        };
        let r = self.store.create_page_from_template(parent, &t);
        let Some(page) = self.ok(r) else { return };
        if let Some(p) = parent {
            self.expanded.insert(p);
        }
        self.reload_pages();
        self.open_page(page.id);
        self.focus_first_empty();
    }

    /// Fill the open page from the template `key`. Only offered while the
    /// page is blank, so nothing typed is lost.
    pub(crate) fn use_template_here(&mut self, key: &str) {
        let Some(id) = self.current else { return };
        let Some(t) = template::find(key, &TemplateContext::now()) else {
            return;
        };
        let r = self.store.apply_template(id, &t);
        let Some(page) = self.ok(r) else { return };
        self.title_edit = page.title.clone();
        if let Some(p) = self.pages.iter_mut().find(|p| p.id == id) {
            *p = page;
        }
        self.load_blocks();
        self.focus_first_empty();
    }

    /// True when the open page has no text and no pages inside it: the time
    /// to offer templates.
    pub(crate) fn page_is_blank(&self) -> bool {
        let Some(id) = self.current else { return false };
        self.blocks.len() <= 1
            && self
                .blocks
                .iter()
                .all(|b| b.content.kind() == "paragraph" && b.content.plain_text().is_empty())
            && self.children_of(Some(id)).is_empty()
    }

    /// Put the cursor in the first empty block (the first thing to fill in).
    fn focus_first_empty(&mut self) {
        let first = self
            .rows
            .iter()
            .filter_map(|r| self.blocks.iter().find(|b| b.id == r.id))
            .find(|b| b.content.has_text() && b.content.plain_text().is_empty())
            .map(|b| b.id);
        if let Some(b) = first {
            self.focus = Some((b, super::Caret::End));
        }
    }
}
