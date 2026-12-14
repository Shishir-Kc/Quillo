use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{BlockNode, CoreError, Id, Result};

/// Longest title we accept. Notion has no hard limit, but a limit protects
/// the server from silly inputs.
pub const MAX_TITLE_LEN: usize = 2000;

/// A page. Pages can live at the top level (`parent_id` is `None`) or inside
/// another page, which is how nesting works.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub id: Id,
    /// The page this one lives inside, or `None` for a top-level page.
    pub parent_id: Option<Id>,
    pub title: String,
    /// Optional short text shown next to the title. The app sets none
    /// today; the column is kept for later (for example a Nerd Font icon).
    pub icon: Option<String>,
    /// Order among its sibling pages, starting at 0.
    pub position: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Everything a frontend needs to show one page: the page itself, the pages
/// nested directly inside it, and its blocks as a tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageDetail {
    pub page: Page,
    pub subpages: Vec<Page>,
    pub blocks: Vec<BlockNode>,
}

/// Check a title before saving it. An empty title is fine: Notion shows those
/// as "Untitled".
pub fn validate_title(title: &str) -> Result<()> {
    let len = title.chars().count();
    if len > MAX_TITLE_LEN {
        return Err(CoreError::TitleTooLong {
            max: MAX_TITLE_LEN,
            got: len,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_title_is_allowed() {
        assert!(validate_title("").is_ok());
    }

    #[test]
    fn very_long_title_is_rejected() {
        let long = "a".repeat(MAX_TITLE_LEN + 1);
        assert!(matches!(
            validate_title(&long),
            Err(CoreError::TitleTooLong { .. })
        ));
    }
}
