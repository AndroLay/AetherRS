//! Layer 1 (`aether-index`): zero-UI file search ranking, tokenization, fuzzy matching,
//! content search, live filesystem search, and the mapped `AEPCIX03` PC file index.

#![deny(clippy::undocumented_unsafe_blocks)]

pub mod content;
pub mod fm_logic;
pub mod fold;
pub mod live;
pub mod pcindex;
pub mod rules;
pub mod search;
mod text;
