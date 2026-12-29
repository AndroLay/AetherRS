//! Re-export the isolated `aether-ocr` crate so `aethersnip` and `aethertools`
//! share the exact same on-device Windows OCR engine as `apps/aether-photos`.

pub use aether_ocr::{join, nearest, on_word, read, Word};
