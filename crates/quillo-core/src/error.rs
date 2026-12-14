use thiserror::Error;

/// Rule violations that the core model can detect on its own, without a database.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CoreError {
    #[error("a page title can be at most {max} characters, got {got}")]
    TitleTooLong { max: usize, got: usize },

    #[error("a '{kind}' block cannot contain other blocks")]
    CannotHaveChildren { kind: &'static str },
}

pub type Result<T> = std::result::Result<T, CoreError>;
