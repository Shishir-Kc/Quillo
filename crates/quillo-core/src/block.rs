//! Blocks: the pieces a page is made of.
//!
//! Each block has a `content` that says what kind of block it is and holds
//! its data. Blocks are ordered by `position`, and some kinds (like toggles and
//! list items) can hold child blocks, which is how indentation works.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{CoreError, Id, Result, RichText};

/// Heading size: 1 is the biggest, like Notion's H1, H2 and H3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct HeadingLevel(u8);

impl HeadingLevel {
    pub fn new(level: u8) -> Option<Self> {
        (1..=3).contains(&level).then_some(Self(level))
    }
    pub fn get(self) -> u8 {
        self.0
    }
}

impl TryFrom<u8> for HeadingLevel {
    type Error = String;
    fn try_from(v: u8) -> std::result::Result<Self, Self::Error> {
        Self::new(v).ok_or_else(|| format!("heading level must be 1, 2 or 3, got {v}"))
    }
}

impl From<HeadingLevel> for u8 {
    fn from(h: HeadingLevel) -> u8 {
        h.0
    }
}

/// Language name for syntax highlighting in a code block, like "rust".
/// Kept as free text so the frontend decides which languages it supports.
pub type CodeLanguage = String;

/// What a block is and what it holds.
///
/// In JSON the kind is the `type` field, for example:
/// `{"type": "to_do", "text": [{"text": "Buy milk"}], "checked": false}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlockContent {
    Paragraph {
        #[serde(default)]
        text: RichText,
    },
    Heading {
        level: HeadingLevel,
        #[serde(default)]
        text: RichText,
    },
    BulletedListItem {
        #[serde(default)]
        text: RichText,
    },
    NumberedListItem {
        #[serde(default)]
        text: RichText,
    },
    ToDo {
        #[serde(default)]
        text: RichText,
        #[serde(default)]
        checked: bool,
        /// When it is due, in the user's local time (wall clock, no zone).
        /// Reminders fire at this time; `None` means no due date.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        due: Option<chrono::NaiveDateTime>,
    },
    Toggle {
        #[serde(default)]
        text: RichText,
    },
    Code {
        /// Code is plain text: styling inside code makes no sense.
        #[serde(default)]
        code: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<CodeLanguage>,
    },
    Quote {
        #[serde(default)]
        text: RichText,
    },
    Divider,
}

impl BlockContent {
    /// The kind as a short name, the same string used in JSON's `type`
    /// field and in the database's `kind` column.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Paragraph { .. } => "paragraph",
            Self::Heading { .. } => "heading",
            Self::BulletedListItem { .. } => "bulleted_list_item",
            Self::NumberedListItem { .. } => "numbered_list_item",
            Self::ToDo { .. } => "to_do",
            Self::Toggle { .. } => "toggle",
            Self::Code { .. } => "code",
            Self::Quote { .. } => "quote",
            Self::Divider => "divider",
        }
    }

    /// Whether this kind of block may hold child blocks.
    ///
    /// Like Notion: text-like blocks can be indented under, while dividers,
    /// code blocks and headings cannot.
    pub fn can_have_children(&self) -> bool {
        !matches!(
            self,
            Self::Divider | Self::Code { .. } | Self::Heading { .. }
        )
    }

    /// Fail with a clear error if this block may not hold children.
    pub fn ensure_can_have_children(&self) -> Result<()> {
        if self.can_have_children() {
            Ok(())
        } else {
            Err(CoreError::CannotHaveChildren { kind: self.kind() })
        }
    }

    /// The block's text without styling, for search and previews.
    pub fn plain_text(&self) -> String {
        match self {
            Self::Paragraph { text }
            | Self::Heading { text, .. }
            | Self::BulletedListItem { text }
            | Self::NumberedListItem { text }
            | Self::ToDo { text, .. }
            | Self::Toggle { text }
            | Self::Quote { text } => text.to_plain_string(),
            Self::Code { code, .. } => code.clone(),
            Self::Divider => String::new(),
        }
    }
}

impl BlockContent {
    /// Replace the block's text with plain text, keeping its kind (and the
    /// to-do's tick, the code's language). Unchanged text keeps its styling.
    pub fn set_text(&mut self, new: &str) {
        if self.plain_text() == new {
            return;
        }
        match self {
            Self::Paragraph { text }
            | Self::Heading { text, .. }
            | Self::BulletedListItem { text }
            | Self::NumberedListItem { text }
            | Self::ToDo { text, .. }
            | Self::Toggle { text }
            | Self::Quote { text } => *text = RichText::plain(new),
            Self::Code { code, .. } => *code = new.to_string(),
            Self::Divider => {}
        }
    }

    /// Whether this block has text to edit (everything but the divider).
    pub fn has_text(&self) -> bool {
        !matches!(self, Self::Divider)
    }

    /// The kind as a [`BlockKind`], for menus.
    pub fn block_kind(&self) -> BlockKind {
        match self {
            Self::Paragraph { .. } => BlockKind::Paragraph,
            Self::Heading { level, .. } => match level.get() {
                1 => BlockKind::Heading1,
                2 => BlockKind::Heading2,
                _ => BlockKind::Heading3,
            },
            Self::BulletedListItem { .. } => BlockKind::BulletedList,
            Self::NumberedListItem { .. } => BlockKind::NumberedList,
            Self::ToDo { .. } => BlockKind::ToDo,
            Self::Toggle { .. } => BlockKind::Toggle,
            Self::Code { .. } => BlockKind::Code,
            Self::Quote { .. } => BlockKind::Quote,
            Self::Divider => BlockKind::Divider,
        }
    }

    /// The same block turned into another kind ("Turn into" in Notion).
    /// Text moves across; styling is kept unless the new kind is code.
    pub fn turned_into(&self, kind: BlockKind) -> BlockContent {
        let text = match self {
            Self::Paragraph { text }
            | Self::Heading { text, .. }
            | Self::BulletedListItem { text }
            | Self::NumberedListItem { text }
            | Self::ToDo { text, .. }
            | Self::Toggle { text }
            | Self::Quote { text } => text.clone(),
            Self::Code { code, .. } => RichText::plain(code.as_str()),
            Self::Divider => RichText::default(),
        };
        let mut out = kind.with_text(text);
        // keep the tick and the due date when going from to-do to to-do
        if let (
            Self::ToDo {
                checked: was,
                due: was_due,
                ..
            },
            BlockContent::ToDo { checked, due, .. },
        ) = (self, &mut out)
        {
            *checked = *was;
            *due = *was_due;
        }
        out
    }
}

/// The kinds of block a user can pick, in menu order. Headings are split by
/// level because that is how people think of them ("Heading 2").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockKind {
    Paragraph,
    Heading1,
    Heading2,
    Heading3,
    BulletedList,
    NumberedList,
    ToDo,
    Toggle,
    Quote,
    Code,
    Divider,
}

impl BlockKind {
    pub const ALL: [BlockKind; 11] = [
        Self::Paragraph,
        Self::Heading1,
        Self::Heading2,
        Self::Heading3,
        Self::BulletedList,
        Self::NumberedList,
        Self::ToDo,
        Self::Toggle,
        Self::Quote,
        Self::Code,
        Self::Divider,
    ];

    /// Name shown in menus.
    pub fn label(self) -> &'static str {
        match self {
            Self::Paragraph => "Text",
            Self::Heading1 => "Heading 1",
            Self::Heading2 => "Heading 2",
            Self::Heading3 => "Heading 3",
            Self::BulletedList => "Bulleted list",
            Self::NumberedList => "Numbered list",
            Self::ToDo => "To-do list",
            Self::Toggle => "Toggle list",
            Self::Quote => "Quote",
            Self::Code => "Code",
            Self::Divider => "Divider",
        }
    }

    /// A new block of this kind holding `text`.
    pub fn with_text(self, text: RichText) -> BlockContent {
        let heading = |n| BlockContent::Heading {
            level: HeadingLevel::new(n).expect("1 to 3"),
            text: text.clone(),
        };
        match self {
            Self::Paragraph => BlockContent::Paragraph { text },
            Self::Heading1 => heading(1),
            Self::Heading2 => heading(2),
            Self::Heading3 => heading(3),
            Self::BulletedList => BlockContent::BulletedListItem { text },
            Self::NumberedList => BlockContent::NumberedListItem { text },
            Self::ToDo => BlockContent::ToDo {
                text,
                checked: false,
                due: None,
            },
            Self::Toggle => BlockContent::Toggle { text },
            Self::Quote => BlockContent::Quote { text },
            Self::Code => BlockContent::Code {
                code: text.to_plain_string(),
                language: None,
            },
            Self::Divider => BlockContent::Divider,
        }
    }

    /// An empty block of this kind.
    pub fn empty(self) -> BlockContent {
        self.with_text(RichText::default())
    }

    /// Markdown-style shortcuts typed at the start of a text block, as in
    /// Notion: `# ` makes a heading, `- ` a bullet, `[] ` a to-do, `> ` a
    /// toggle, `" ` a quote, ```` ``` ```` a code block, `---` a divider.
    ///
    /// Returns the kind and how many bytes of the text the shortcut used.
    pub fn from_shortcut(text: &str) -> Option<(BlockKind, usize)> {
        const PREFIXES: [(&str, BlockKind); 12] = [
            ("### ", BlockKind::Heading3),
            ("## ", BlockKind::Heading2),
            ("# ", BlockKind::Heading1),
            ("- ", BlockKind::BulletedList),
            ("* ", BlockKind::BulletedList),
            ("1. ", BlockKind::NumberedList),
            ("[] ", BlockKind::ToDo),
            ("[ ] ", BlockKind::ToDo),
            ("> ", BlockKind::Toggle),
            ("\" ", BlockKind::Quote),
            ("```", BlockKind::Code),
            ("---", BlockKind::Divider),
        ];
        PREFIXES.iter().find_map(|&(prefix, kind)| {
            let whole_only = matches!(kind, BlockKind::Divider);
            let hit = if whole_only {
                text == prefix
            } else {
                text.starts_with(prefix)
            };
            hit.then_some((kind, prefix.len()))
        })
    }
}

/// One block as stored: where it lives and what it holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: Id,
    /// The page this block belongs to.
    pub page_id: Id,
    /// The block this one is nested under, or `None` if it sits directly on the page.
    pub parent_block_id: Option<Id>,
    /// Order among its siblings, starting at 0.
    pub position: i64,
    pub content: BlockContent,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A block together with its children, ready to render as a tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockNode {
    #[serde(flatten)]
    pub block: Block,
    pub children: Vec<BlockNode>,
}

impl BlockNode {
    /// Turn a flat list of a page's blocks into a tree.
    ///
    /// Siblings come out sorted by `position`. Blocks whose parent is missing
    /// from the list are dropped, because they cannot be placed.
    pub fn build_tree(blocks: Vec<Block>) -> Vec<BlockNode> {
        use std::collections::HashMap;

        let mut by_parent: HashMap<Option<Id>, Vec<Block>> = HashMap::new();
        for b in blocks {
            by_parent.entry(b.parent_block_id).or_default().push(b);
        }
        for list in by_parent.values_mut() {
            list.sort_by_key(|b| b.position);
        }

        fn attach(parent: Option<Id>, map: &mut HashMap<Option<Id>, Vec<Block>>) -> Vec<BlockNode> {
            let Some(list) = map.remove(&parent) else {
                return Vec::new();
            };
            list.into_iter()
                .map(|block| {
                    let children = attach(Some(block.id), map);
                    BlockNode { block, children }
                })
                .collect()
        }

        attach(None, &mut by_parent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn to_do_json_shape() {
        let c = BlockContent::ToDo {
            text: RichText::plain("Buy milk"),
            checked: true,
            due: None,
        };
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(
            json,
            r#"{"type":"to_do","text":[{"text":"Buy milk"}],"checked":true}"#
        );
        let back: BlockContent = serde_json::from_str(&json).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn divider_has_no_fields() {
        let c: BlockContent = serde_json::from_str(r#"{"type":"divider"}"#).unwrap();
        assert_eq!(c, BlockContent::Divider);
        assert_eq!(c.kind(), "divider");
    }

    #[test]
    fn bad_heading_level_is_rejected() {
        let res: std::result::Result<BlockContent, _> =
            serde_json::from_str(r#"{"type":"heading","level":4,"text":[]}"#);
        assert!(res.is_err());
    }

    #[test]
    fn kind_matches_json_type() {
        let samples = [
            r#"{"type":"paragraph"}"#,
            r#"{"type":"heading","level":2}"#,
            r#"{"type":"bulleted_list_item"}"#,
            r#"{"type":"numbered_list_item"}"#,
            r#"{"type":"to_do"}"#,
            r#"{"type":"toggle"}"#,
            r#"{"type":"code","code":"fn main() {}","language":"rust"}"#,
            r#"{"type":"quote"}"#,
            r#"{"type":"divider"}"#,
        ];
        for s in samples {
            let c: BlockContent = serde_json::from_str(s).unwrap();
            let v: serde_json::Value = serde_json::from_str(s).unwrap();
            assert_eq!(c.kind(), v["type"].as_str().unwrap());
        }
    }

    #[test]
    fn children_rules() {
        assert!(
            BlockContent::Toggle {
                text: RichText::default()
            }
            .can_have_children()
        );
        assert!(!BlockContent::Divider.can_have_children());
        assert!(
            !BlockContent::Code {
                code: String::new(),
                language: None
            }
            .can_have_children()
        );
    }

    fn block(id: Id, parent: Option<Id>, position: i64) -> Block {
        Block {
            id,
            page_id: Id::nil(),
            parent_block_id: parent,
            position,
            content: BlockContent::Paragraph {
                text: RichText::default(),
            },
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn shortcuts() {
        assert_eq!(
            BlockKind::from_shortcut("# Title"),
            Some((BlockKind::Heading1, 2))
        );
        assert_eq!(
            BlockKind::from_shortcut("## "),
            Some((BlockKind::Heading2, 3))
        );
        assert_eq!(
            BlockKind::from_shortcut("[] buy"),
            Some((BlockKind::ToDo, 3))
        );
        assert_eq!(
            BlockKind::from_shortcut("---"),
            Some((BlockKind::Divider, 3))
        );
        assert_eq!(BlockKind::from_shortcut("--- no"), None);
        assert_eq!(BlockKind::from_shortcut("#hashtag"), None);
        assert_eq!(BlockKind::from_shortcut("plain"), None);
    }

    #[test]
    fn turn_into_keeps_text_and_tick() {
        let todo = BlockContent::ToDo {
            text: RichText::plain("x"),
            checked: true,
            due: chrono::NaiveDate::from_ymd_opt(2026, 12, 20)
                .and_then(|d| d.and_hms_opt(17, 0, 0)),
        };
        let h = todo.turned_into(BlockKind::Heading2);
        assert_eq!(h.plain_text(), "x");
        assert_eq!(h.block_kind(), BlockKind::Heading2);
        assert_eq!(todo.turned_into(BlockKind::ToDo), todo);
        for k in BlockKind::ALL {
            assert_eq!(k.empty().block_kind(), k);
        }
    }

    #[test]
    fn set_text_keeps_styling_when_unchanged() {
        let styled: RichText =
            serde_json::from_str(r#"[{"text":"a"},{"text":"b","bold":true}]"#).unwrap();
        let mut c = BlockContent::Paragraph {
            text: styled.clone(),
        };
        c.set_text("ab");
        assert_eq!(c, BlockContent::Paragraph { text: styled });
        c.set_text("abc");
        assert_eq!(c.plain_text(), "abc");
    }

    #[test]
    fn build_tree_nests_and_orders() {
        let a = crate::new_id();
        let b = crate::new_id();
        let c = crate::new_id();
        // Given out of order on purpose.
        let tree = BlockNode::build_tree(vec![
            block(c, Some(a), 0),
            block(b, None, 1),
            block(a, None, 0),
        ]);
        assert_eq!(tree.len(), 2);
        assert_eq!(tree[0].block.id, a);
        assert_eq!(tree[0].children[0].block.id, c);
        assert_eq!(tree[1].block.id, b);
    }
}
