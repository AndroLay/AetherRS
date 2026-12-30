//! The one search language: what the words and filters somebody typed mean, and which name fits best.
//!
//! The index, the search without an index, File Explorer, Fast Search and Start all go through [`Query`].

mod close;
mod filter;
mod keys;
mod kind;
mod query;
mod score;
mod word;

pub(crate) use close::Close;
pub use filter::About;
pub use kind::{CatFilter, has_ext};
pub use query::{Passed, Query, filters_in};
pub use score::{rank, word_starts};
pub(crate) use score::{behind, good};
pub use word::Word;
