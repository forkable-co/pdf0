//! Read-model shapers: turn the PdfCraft engine's tool JSON (`doc_info`,
//! `command_list`, `text_extract`) into the stable, trimmed shapes pdf0's API
//! returns, so the wire contract doesn't leak the engine's full internal payloads
//! and stays steady across engine revisions.
//!
//! Pure JSON → JSON (serde_json only), so the server and a future client share
//! one definition of the read model.

use serde_json::{Map, Value, json};

/// The number of pages reported by a `doc_open`/`doc_info`/`doc_list` document
/// object (`pages`), or 0 when absent.
pub fn page_count(doc_obj: &Value) -> i64 {
    doc_obj.get("pages").and_then(Value::as_i64).unwrap_or(0)
}

/// A trimmed document overview from `doc_info` output: the fields a viewer needs,
/// without the engine's full font/annotation dumps. Unknown/absent fields are
/// simply omitted.
pub fn overview(info: &Value) -> Value {
    let doc = info.get("document").cloned().unwrap_or(Value::Null);
    let mut o = Map::new();
    o.insert("pages".into(), json!(page_count(&doc)));
    for key in ["title", "author", "subject", "creator", "producer"] {
        if let Some(v) = info.get(key).filter(|v| !v.is_null()) {
            o.insert(key.into(), v.clone());
        }
    }
    o.insert(
        "encrypted".into(),
        json!(doc.get("encrypted").and_then(Value::as_bool).unwrap_or(false)),
    );
    if let Some(v) = info.get("file_size") {
        o.insert("fileSize".into(), v.clone());
    }
    // Field / annotation / font / attachment counts (not the full dumps).
    for (src, dst) in [
        ("fields", "formFields"),
        ("annotations", "annotations"),
        ("attachments", "attachments"),
        ("fonts", "fonts"),
    ] {
        if let Some(n) = info.get(src).and_then(Value::as_array).map(Vec::len) {
            o.insert(dst.into(), json!(n));
        }
    }
    Value::Object(o)
}

/// Pass the engine's `command_list` output through unchanged (already a stable
/// `{commands: [{id,label,menu,shortcut,params,tool,enabled}]}` shape). Returns an
/// empty list if the key is missing.
pub fn commands(command_list: &Value) -> Value {
    command_list
        .get("commands")
        .cloned()
        .unwrap_or_else(|| json!([]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_count_reads_pages() {
        assert_eq!(page_count(&json!({ "pages": 15 })), 15);
        assert_eq!(page_count(&json!({})), 0);
    }

    #[test]
    fn overview_trims_to_the_viewer_fields() {
        let info = json!({
            "author": "Pete Taylor",
            "creator": "Word",
            "file_size": 373682,
            "document": { "pages": 15, "encrypted": false },
            "fields": [],
            "fonts": [{ "name": "ArialMT" }, { "name": "Calibri" }],
            "annotations": [],
        });
        let o = overview(&info);
        assert_eq!(o["pages"], json!(15));
        assert_eq!(o["author"], json!("Pete Taylor"));
        assert_eq!(o["encrypted"], json!(false));
        assert_eq!(o["fileSize"], json!(373682));
        assert_eq!(o["formFields"], json!(0));
        assert_eq!(o["fonts"], json!(2), "counts fonts, not the full dump");
        // The full fonts array is not leaked.
        assert!(o.get("subject").is_none(), "absent fields are omitted");
    }

    #[test]
    fn commands_passes_through_the_array() {
        let cl = json!({ "commands": [{ "id": "file.open", "enabled": true }] });
        let c = commands(&cl);
        assert_eq!(c.as_array().map(Vec::len), Some(1));
        assert_eq!(commands(&json!({})), json!([]));
    }
}
