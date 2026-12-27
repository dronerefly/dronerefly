//! What the user types, as every library keeps it.

use std::collections::BTreeSet;

use jiff::fmt::temporal::Pieces;
use jiff::Timestamp;

use crate::LibraryError;

type Result<T> = std::result::Result<T, LibraryError>;

/// Tags as they are kept: no space around, none empty, each once
pub fn tags(tags: &[String]) -> Vec<String> {
    let tags = tags
        .iter()
        .map(|tag| tag.trim())
        .filter(|tag| !tag.is_empty());
    let tags: BTreeSet<&str> = tags.collect();
    tags.into_iter().map(str::to_owned).collect()
}

/// Milliseconds since 1970, and the seconds the local time is ahead of UTC
pub type Start = (i64, i32);

/// A start as it is kept, none for an empty one
pub fn start(text: &str) -> Result<Option<Start>> {
    if text.is_empty() {
        return Ok(None);
    }
    let read = || {
        let at: Timestamp = text.parse().ok()?;
        let offset = Pieces::parse(text).ok()?.to_numeric_offset();
        let offset = offset.map_or(0, |offset| offset.seconds());
        Some((at.as_millisecond(), offset))
    };
    let start = read().ok_or_else(|| LibraryError::Other(format!("{text} isn't a date")))?;
    Ok(Some(start))
}

/// A color as it is kept, none for an empty one: whoever reads it draws with it as it is
pub fn color(color: &str) -> Result<Option<String>> {
    if color.is_empty() {
        return Ok(None);
    }
    let digits = color.strip_prefix('#');
    let valid = digits.is_some_and(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()));
    match valid {
        true => Ok(Some(color.to_ascii_lowercase())),
        false => Err(LibraryError::Other(format!("{color} isn't a color"))),
    }
}
