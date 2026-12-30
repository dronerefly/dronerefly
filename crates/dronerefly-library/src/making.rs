//! For the crates that make a library which reads its logs itself: what is read of a log, how what
//! the user types is kept, how text is searched, and the takeoffs on a map. The same everywhere.

pub use crate::flight::stem;
pub use crate::map::Placed;
pub use crate::reading::{form_of, Detail, Hashes, Reading};
pub use crate::text::{file_name, fold, with_hash};
pub use crate::typed::{color, start, tags, Start};
