//! Declarative `.aetherpack` parser, security validator, and exporter.
//!
//! Enforces strict safety guarantees both inside `aetherstore.exe` and in CI:
//! - Zero executable or script files allowed.
//! - Zero path traversal (`..`, absolute paths, drive prefixes, Windows reserved device names).
//! - Anti zip-bomb limits (max uncompressed total bytes, max entry count, max compression ratio).
//! - Bounded image dimensions (`<= 4096x4096 px`) verified from headers without full bitmap decode.
//! - Optional SHA-256 verification against the GitHub catalog index.

#![forbid(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]

pub mod manifest;
pub mod validate;

pub use manifest::{
    PackAuthor, PackCategory, PackCommunity, PackComponents, PackManifest, PackMeta, PackPreviews,
};
pub use validate::{
    export_pack, extract_validated_pack, is_forbidden_extension, probe_image_dimensions,
    validate_entry_path, validate_pack, ExportedPack, PackError, ValidatedPack, ValidationLimits,
};
