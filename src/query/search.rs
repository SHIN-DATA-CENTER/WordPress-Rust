//! Search-only projection. Never use this to compare logins, passwords, slugs or record IDs.
use icu_normalizer::ComposingNormalizer;
use rusqlite::{Connection, functions::FunctionFlags, types::ValueRef};

pub(super) fn key(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    ComposingNormalizer::new_nfkc()
        .normalize(text)
        .to_lowercase()
}

// Register with the connection, not the schema. Missing optional (e.g. media)
// values have no searchable text. SQLite lower() itself is ASCII-only.
pub(crate) fn register(db: &Connection) -> rusqlite::Result<()> {
    db.create_scalar_function(
        "wpr_search_key",
        1,
        FunctionFlags::SQLITE_UTF8
            | FunctionFlags::SQLITE_DETERMINISTIC
            | FunctionFlags::SQLITE_DIRECTONLY,
        |args| match args.get_raw(0) {
            ValueRef::Null => Ok(String::new()),
            ValueRef::Text(bytes) => std::str::from_utf8(bytes)
                .map(key)
                .map_err(|_| rusqlite::Error::InvalidQuery),
            _ => Err(rusqlite::Error::InvalidQuery),
        },
    )
}
