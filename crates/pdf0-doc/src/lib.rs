//! Shared, engine-only PDF logic for pdf0: the format gateway and the document
//! read-model shapers, used by the server (`crates/server`) and — since it depends
//! only on `serde_json`, not on the engine or the HTTP layer — reusable by a
//! future client that talks to the same PdfCraft tool surface.
//!
//! PdfCraft's own documents are PDFs; pdf0 stores them verbatim. "Formats" here
//! are the import source and the export/download targets the engine's
//! `doc_export_*` tools produce (Word, text, HTML, …), mapped in [`format`]. The
//! [`read`] shapers turn the engine's `doc_info` / `command_list` / `text_extract`
//! tool JSON into the stable shapes the API returns.

#![forbid(unsafe_code)]

pub mod format;
pub mod read;
