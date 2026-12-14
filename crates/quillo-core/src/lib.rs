//! # quillo-core
//!
//! The heart of Quillo: what a page is, what a block is, and the rules they
//! follow. This crate knows nothing about databases or HTTP, so the same types
//! can later be reused by a desktop app, a WASM frontend or a sync engine.
//!
//! The model in one picture:
//!
//! ```text
//! Page "Notes"                      (root page, parent_id = None)
//! ├── block: heading "Week 1"
//! ├── block: toggle "Details"
//! │   ├── block: paragraph "..."    (nested block, parent_block_id = toggle)
//! │   └── block: to_do "..."
//! └── Page "Lecture 1"              (nested page, parent_id = "Notes")
//!     └── block: paragraph "..."
//! ```

pub mod block;
pub mod due;
pub mod error;
pub mod page;
pub mod reminder;
pub mod rich_text;
pub mod template;

pub use block::{Block, BlockContent, BlockKind, BlockNode, CodeLanguage, HeadingLevel};
pub use error::{CoreError, Result};
pub use page::{Page, PageDetail};
pub use reminder::{DueItem, Reminder, ReminderKind, RepeatState};
pub use rich_text::{Annotations, RichText, TextSpan};
pub use template::{Template, TemplateBlock, TemplateContext};

/// Every page and block is identified by a UUID (version 7, so ids sort by
/// creation time, which keeps database indexes tidy).
pub type Id = uuid::Uuid;

/// Make a new random, time-ordered id.
pub fn new_id() -> Id {
    uuid::Uuid::now_v7()
}
