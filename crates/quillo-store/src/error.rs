use quillo_core::{CoreError, Id};
use thiserror::Error;

/// Everything that can go wrong in the storage layer.
#[derive(Debug, Error)]
pub enum StoreError {
    /// The page or block with this id does not exist.
    #[error("{what} {id} not found")]
    NotFound { what: &'static str, id: Id },

    /// The change breaks one of the model's rules (from quillo-core).
    #[error(transparent)]
    Invalid(#[from] CoreError),

    /// The change makes no sense for the current data, like moving a page
    /// inside itself.
    #[error("{0}")]
    BadMove(String),

    /// Something in the file could not be read back, like a broken id.
    #[error("stored data is corrupt: {0}")]
    Corrupt(String),

    /// The database file was made by a newer Quillo.
    #[error("this database has schema version {0}, newer than this Quillo understands")]
    TooNew(i64),

    /// A lower-level SQLite error.
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

pub type StoreResult<T> = std::result::Result<T, StoreError>;
