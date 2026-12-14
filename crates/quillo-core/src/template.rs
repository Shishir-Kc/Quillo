//! Templates: ready-made pages for everyday work, like meeting notes.
//!
//! A template is plain data: a title and a tree of blocks. Applying one to a
//! page is the store's job (`Store::apply_template`), so this module stays
//! free of I/O and is easy to test.
//!
//! To add a template, write a function like [`meeting_notes`] that returns a
//! [`Template`] and add it to [`builtin`]. The app's menus list whatever
//! `builtin` returns, so nothing else needs to change.

use crate::block::{BlockContent, BlockKind};
use crate::rich_text::RichText;

/// One block of a template, with the blocks nested under it.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateBlock {
    pub content: BlockContent,
    pub children: Vec<TemplateBlock>,
}

impl TemplateBlock {
    /// A block with nothing nested under it.
    pub fn new(content: BlockContent) -> Self {
        TemplateBlock {
            content,
            children: Vec::new(),
        }
    }

    /// A block of `kind` holding `text`.
    pub fn text(kind: BlockKind, text: impl Into<String>) -> Self {
        Self::new(kind.with_text(RichText::plain(text)))
    }

    /// The same block with `children` nested under it.
    pub fn with_children(mut self, children: Vec<TemplateBlock>) -> Self {
        self.children = children;
        self
    }
}

/// A ready-made page.
#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    /// Stable name for code and tests, like `"meeting_notes"`.
    pub key: &'static str,
    /// What menus show, like "Meeting notes".
    pub name: &'static str,
    /// One line on what it is for.
    pub description: &'static str,
    /// The title a new page gets.
    pub title: String,
    /// The page's blocks, in order.
    pub blocks: Vec<TemplateBlock>,
}

impl Template {
    /// Every block in the template, nested ones included, parents first.
    pub fn all_blocks(&self) -> Vec<&TemplateBlock> {
        fn walk<'a>(blocks: &'a [TemplateBlock], out: &mut Vec<&'a TemplateBlock>) {
            for b in blocks {
                out.push(b);
                walk(&b.children, out);
            }
        }
        let mut out = Vec::new();
        walk(&self.blocks, &mut out);
        out
    }
}

/// What a template fills in when it is used: today's date and the time.
/// Kept as text so callers (and tests) choose the format and the clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateContext {
    /// Like "2026-12-14".
    pub date: String,
    /// Like "14:30".
    pub time: String,
}

impl TemplateContext {
    /// The local date and time right now.
    pub fn now() -> Self {
        let now = chrono::Local::now();
        TemplateContext {
            date: now.format("%Y-%m-%d").to_string(),
            time: now.format("%H:%M").to_string(),
        }
    }
}

/// Every template Quillo ships with, in menu order.
pub fn builtin(ctx: &TemplateContext) -> Vec<Template> {
    vec![meeting_notes(ctx)]
}

/// The built-in template with this key, if there is one.
pub fn find(key: &str, ctx: &TemplateContext) -> Option<Template> {
    builtin(ctx).into_iter().find(|t| t.key == key)
}

/// Meeting notes: when, who, what to cover, what was said, what was decided,
/// and who does what next (as to-dos, so they can be ticked off).
pub fn meeting_notes(ctx: &TemplateContext) -> Template {
    use BlockKind::*;
    let h2 = |text: &str| TemplateBlock::text(Heading2, text);
    Template {
        key: "meeting_notes",
        name: "Meeting notes",
        description: "Date, attendees, agenda, notes, decisions and action items",
        title: format!("Meeting notes {}", ctx.date),
        blocks: vec![
            TemplateBlock::text(BulletedList, format!("Date: {}", ctx.date)),
            TemplateBlock::text(BulletedList, format!("Time: {}", ctx.time)),
            TemplateBlock::text(BulletedList, "Attendees: "),
            h2("Agenda"),
            TemplateBlock::text(NumberedList, ""),
            h2("Notes"),
            TemplateBlock::text(BulletedList, ""),
            h2("Decisions"),
            TemplateBlock::text(BulletedList, ""),
            h2("Action items"),
            TemplateBlock::text(ToDo, ""),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> TemplateContext {
        TemplateContext {
            date: "2026-12-14".into(),
            time: "11:45".into(),
        }
    }

    #[test]
    fn meeting_notes_has_every_section_and_fills_the_date() {
        let t = meeting_notes(&ctx());
        assert_eq!(t.title, "Meeting notes 2026-12-14");
        let texts: Vec<String> = t
            .all_blocks()
            .iter()
            .map(|b| b.content.plain_text())
            .collect();
        for want in [
            "Date: 2026-12-14",
            "Time: 11:45",
            "Attendees: ",
            "Agenda",
            "Notes",
            "Decisions",
            "Action items",
        ] {
            assert!(texts.iter().any(|t| t == want), "missing {want:?}");
        }
        // action items are to-dos, so they can be ticked
        assert_eq!(t.blocks.last().unwrap().content.kind(), "to_do");
    }

    #[test]
    fn builtin_templates_are_valid() {
        let all = builtin(&ctx());
        assert!(!all.is_empty());
        let mut keys: Vec<_> = all.iter().map(|t| t.key).collect();
        keys.dedup();
        assert_eq!(keys.len(), all.len(), "keys must be unique");
        for t in &all {
            crate::page::validate_title(&t.title).unwrap();
            assert!(find(t.key, &ctx()).is_some());
            for b in t.all_blocks() {
                if !b.children.is_empty() {
                    b.content.ensure_can_have_children().unwrap();
                }
                // no emojis anywhere in a template
                assert!(
                    b.content.plain_text().chars().all(|c| (c as u32) < 0x2600),
                    "{} has an emoji or symbol",
                    t.key
                );
            }
        }
    }
}
