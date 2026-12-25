//! The document-format gateway: the single place that knows pdf0's storage format
//! (always `pdf`), which uploads it can import, and which download/export targets
//! the engine can produce — plus each target's MIME type, file extension, and the
//! PdfCraft tool that writes it.
//!
//! Pure string/logic: it holds no engine handle, so the server and a future client
//! share one source of truth about formats.

/// pdf0's storage and identity format. Documents are stored as the PDF bytes the
/// engine round-trips, so this is always `pdf`.
pub const DEFAULT_FORMAT: &str = "pdf";

/// A download/export target: the engine tool that writes it and the extension it is
/// served as. `Raw` means "the stored PDF bytes, unchanged" (no conversion).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    /// Serve the stored PDF bytes unchanged.
    Raw,
    /// `doc_export_office` picks the writer from the output file's extension.
    Office,
    /// `doc_export_text` writes plain text.
    Text,
}

/// Normalise a format/extension token: no leading dot, lower-case, common aliases
/// collapsed to the canonical token the gateway uses.
pub fn normalize(ext: &str) -> String {
    let e = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    match e.as_str() {
        "text" => "txt".to_string(),
        "markdown" => "md".to_string(),
        "htm" | "xhtml" => "html".to_string(),
        _ => e,
    }
}

/// Whether pdf0 can import an upload of this format into a document. v0 imports
/// PDFs (the engine's native document); other sources (images, text) are a later
/// slice via `doc_create`.
pub fn is_supported_source(ext: &str) -> bool {
    normalize(ext) == DEFAULT_FORMAT
}

/// The download/export targets pdf0 can produce from a stored PDF.
pub const EXPORT_TARGETS: &[&str] = &["pdf", "docx", "pptx", "html", "rtf", "md", "txt"];

/// Whether `ext` is a download/export target pdf0 can produce.
pub fn is_export_target(ext: &str) -> bool {
    EXPORT_TARGETS.contains(&normalize(ext).as_str())
}

/// How a target is produced: the stored bytes (`pdf`), the Office exporter (docx,
/// pptx, html, rtf, md), or the text exporter (txt). `None` for an unknown target.
pub fn target_kind(format: &str) -> Option<Target> {
    match normalize(format).as_str() {
        "pdf" => Some(Target::Raw),
        "docx" | "pptx" | "html" | "rtf" | "md" => Some(Target::Office),
        "txt" => Some(Target::Text),
        _ => None,
    }
}

/// The file-name extension a target's bytes are served as (the token itself today).
pub fn file_extension(format: &str) -> String {
    normalize(format)
}

/// The MIME type to serve a target's bytes as.
pub fn content_type(format: &str) -> &'static str {
    match normalize(format).as_str() {
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "html" => "text/html; charset=utf-8",
        "rtf" => "application/rtf",
        "md" => "text/markdown; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// The format a file name implies, normalised; `None` if it has no supported
/// source extension.
pub fn detect_from_filename(name: &str) -> Option<String> {
    let ext = name.rsplit_once('.').map(|(_, e)| e)?;
    let e = normalize(ext);
    is_supported_source(&e).then_some(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_is_the_default_and_only_source() {
        assert_eq!(DEFAULT_FORMAT, "pdf");
        assert!(is_supported_source("pdf"));
        assert!(is_supported_source(".PDF"));
        assert!(!is_supported_source("docx"));
    }

    #[test]
    fn normalise_collapses_aliases() {
        assert_eq!(normalize(".Markdown"), "md");
        assert_eq!(normalize("TEXT"), "txt");
        assert_eq!(normalize("HTM"), "html");
    }

    #[test]
    fn targets_map_to_the_right_exporter() {
        assert_eq!(target_kind("pdf"), Some(Target::Raw));
        assert_eq!(target_kind("docx"), Some(Target::Office));
        assert_eq!(target_kind("html"), Some(Target::Office));
        assert_eq!(target_kind("txt"), Some(Target::Text));
        assert_eq!(target_kind("xyz"), None);
        assert!(is_export_target("rtf"));
        assert!(!is_export_target("xyz"));
    }

    #[test]
    fn content_type_and_extension() {
        assert_eq!(content_type("pdf"), "application/pdf");
        assert!(content_type("docx").contains("wordprocessingml"));
        assert_eq!(file_extension(".MD"), "md");
    }

    #[test]
    fn detect_from_filename_reads_extension() {
        assert_eq!(detect_from_filename("report.PDF").as_deref(), Some("pdf"));
        assert_eq!(detect_from_filename("notes.docx"), None);
        assert_eq!(detect_from_filename("no-extension"), None);
    }
}
