//! Rich text: a line of text split into spans, each with its own styling.
//!
//! "Hello **world**" becomes two spans: `Hello ` (plain) and `world` (bold).
//! This mirrors how Notion stores text and makes it easy for a frontend editor
//! to render and edit.

use serde::{Deserialize, Serialize};

/// Styling that applies to one span of text. All flags default to `false`,
/// and the JSON leaves out flags that are off, so plain text stays small.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Annotations {
    #[serde(skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub italic: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub underline: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub strikethrough: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub code: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// One run of text with the same styling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextSpan {
    pub text: String,
    #[serde(default, flatten)]
    pub annotations: Annotations,
    /// Optional link target, like `https://example.com`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

impl TextSpan {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            annotations: Annotations::default(),
            link: None,
        }
    }
}

/// A whole piece of rich text: a list of spans.
///
/// In JSON it is just an array:
/// `[{"text": "Hello "}, {"text": "world", "bold": true}]`
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RichText(pub Vec<TextSpan>);

impl RichText {
    /// Rich text with a single unstyled span.
    pub fn plain(text: impl Into<String>) -> Self {
        Self(vec![TextSpan::plain(text)])
    }

    /// The text with all styling removed. Handy for search and previews.
    pub fn to_plain_string(&self) -> String {
        self.0.iter().map(|s| s.text.as_str()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_serializes_without_flags() {
        let json = serde_json::to_string(&RichText::plain("hi")).unwrap();
        assert_eq!(json, r#"[{"text":"hi"}]"#);
    }

    #[test]
    fn styled_span_round_trips() {
        let json = r#"[{"text":"Hello "},{"text":"world","bold":true,"link":"https://x.dev"}]"#;
        let rt: RichText = serde_json::from_str(json).unwrap();
        assert!(rt.0[1].annotations.bold);
        assert_eq!(rt.to_plain_string(), "Hello world");
        assert_eq!(serde_json::to_string(&rt).unwrap(), json);
    }
}
