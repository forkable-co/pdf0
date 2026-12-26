//! Document commands as a `zero-command` registry — the platform's moat.
//!
//! Every action goes through a registered, named command run against a headless
//! PdfCraft engine, driven here through [`pdfcraft_automation::Automation`] (the
//! engine's own tool set). The same registry is drivable by HTTP today and by a
//! CLI or MCP/agent surface later, so all share one code path and one place to
//! gate writes. The HTTP layer (`routes/commands.rs`) loads the document bytes,
//! authorizes, builds a [`DocCtx`], dispatches here, and persists the result.
//!
//! `engine.execute` bridges the engine's **entire** tool catalogue
//! (`Automation::call`): rather than hand-wrapping each of PdfCraft's ~230 tools,
//! one command forwards a `{ command, params }` call to the engine, with the
//! document id injected and filesystem/session tools fenced off (see
//! [`is_fenced`]). `engine.commands` lists the catalogue. `document.inspect`,
//! `document.text`, `document.pages` and `document.render` are convenience
//! **reads** over the same document; `document.export` serialises it.
//!
//! The engine's `Automation` works on files under a confinement root, so a
//! [`DocCtx`] opens the stored bytes into a per-instance temp directory. v0 opens
//! a fresh context per request (no warm/live sessions — a later slice); a page
//! render cache in front keeps repeat reads cheap.

use std::sync::Mutex;

use async_trait::async_trait;
use pdfcraft_automation::{Automation, Content};
use serde_json::{Map, Value, json};
use tempfile::TempDir;
use zero_command::{Command, CommandError, CommandMeta, Registry, Risk};

/// A headless engine context holding one open PDF, for one request.
pub struct DocCtx {
    inner: Mutex<Inner>,
}

struct Inner {
    automation: Automation,
    /// Kept alive so the confinement root (and the files we write into it) outlive
    /// the context; dropped with it.
    _root: TempDir,
    /// The engine's id for the document we opened.
    doc: u64,
}

/// The stored-file name inside the confinement root for the working document.
const WORKING: &str = "doc.pdf";
/// The stored-file name for the older revision opened alongside it for a compare.
const OTHER: &str = "other.pdf";
/// Where the marked-up compare result is saved inside the confinement root.
const COMPARED: &str = "compared.pdf";

impl DocCtx {
    /// Open stored PDF bytes into a fresh confinement root.
    pub fn open(bytes: &[u8]) -> Result<Self, String> {
        let root = TempDir::new().map_err(|e| format!("temp root: {e}"))?;
        std::fs::write(root.path().join(WORKING), bytes).map_err(|e| format!("spill: {e}"))?;
        let mut automation =
            Automation::new().with_root(root.path()).map_err(|e| format!("root confine: {e}"))?;
        let opened = call_json(&mut automation, "doc_open", &json!({ "path": WORKING }))?;
        let doc = doc_id(&opened).ok_or("doc_open did not return a document id")?;
        Ok(Self { inner: Mutex::new(Inner { automation, _root: root, doc }) })
    }

    /// Create a fresh blank one-page PDF.
    pub fn new_blank() -> Result<Self, String> {
        let root = TempDir::new().map_err(|e| format!("temp root: {e}"))?;
        let mut automation =
            Automation::new().with_root(root.path()).map_err(|e| format!("root confine: {e}"))?;
        let created = call_json(&mut automation, "doc_create", &json!({ "from": "blank" }))?;
        let doc = doc_id(&created).ok_or("doc_create did not return a document id")?;
        Ok(Self { inner: Mutex::new(Inner { automation, _root: root, doc }) })
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Inner>, CommandError> {
        self.inner.lock().map_err(|_| CommandError::Failed("engine lock poisoned".into()))
    }

    /// Run one engine tool by name against this document, reporting an **honest**
    /// outcome: whether the engine accepted it (`ok`), whether the document
    /// actually changed (`changed`, from the engine's own `dirty` flag), and the
    /// tool's JSON result. A read tool never reports `changed`.
    pub fn run_tool(&self, name: &str, mut params: Value) -> Result<EngineOutcome, CommandError> {
        let mut g = self.lock()?;
        let doc = g.doc;
        // Inject the managed document id so a caller never names another document.
        if let Value::Object(ref mut m) = params {
            m.insert("doc".into(), json!(doc));
        } else {
            params = json!({ "doc": doc });
        }
        let read_only = is_read_only(name);
        let result = match g.automation.call(name, &params) {
            Ok(contents) => fold(contents),
            Err(e) => {
                return Ok(EngineOutcome { result: Value::Null, ok: false, changed: false, message: Some(format!("{e:?}")) });
            }
        };
        let changed = !read_only && is_dirty(&mut g.automation, doc);
        Ok(EngineOutcome { result, ok: true, changed, message: None })
    }

    /// The engine's full tool catalogue for this document (`command_list`), as the
    /// stable `{commands:[…]}` array — for a toolbar's labels/shortcuts/enablement.
    pub fn commands(&self) -> Result<Value, CommandError> {
        let mut g = self.lock()?;
        let doc = g.doc;
        let list = call_json(&mut g.automation, "command_list", &json!({ "doc": doc }))
            .map_err(CommandError::Failed)?;
        Ok(pdf0_doc::read::commands(&list))
    }

    /// A trimmed document overview (`doc_info` → [`pdf0_doc::read::overview`]).
    pub fn inspect(&self) -> Result<Value, CommandError> {
        let mut g = self.lock()?;
        let doc = g.doc;
        let info = call_json(&mut g.automation, "doc_info", &json!({ "doc": doc }))
            .map_err(CommandError::Failed)?;
        Ok(pdf0_doc::read::overview(&info))
    }

    /// Extracted page text (`text_extract`); `pages` is an optional 1-based list.
    pub fn text(&self, pages: Option<Vec<u64>>) -> Result<Value, CommandError> {
        let mut g = self.lock()?;
        let doc = g.doc;
        let mut args = Map::new();
        args.insert("doc".into(), json!(doc));
        if let Some(p) = pages {
            args.insert("pages".into(), json!(p));
        }
        call_json(&mut g.automation, "text_extract", &Value::Object(args)).map_err(CommandError::Failed)
    }

    /// The document's page count (from `doc_info`).
    pub fn page_count(&self) -> i32 {
        let Ok(mut g) = self.lock() else { return 0 };
        let doc = g.doc;
        call_json(&mut g.automation, "doc_info", &json!({ "doc": doc }))
            .ok()
            .map(|info| pdf0_doc::read::overview(&info)["pages"].as_i64().unwrap_or(0) as i32)
            .unwrap_or(0)
    }

    /// Render one page (1-based) to PNG bytes at `dpi`.
    pub fn render_png(&self, page: u32, dpi: f64) -> Result<Vec<u8>, CommandError> {
        let mut g = self.lock()?;
        let doc = g.doc;
        let contents = g
            .automation
            .call("page_render", &json!({ "doc": doc, "page": page, "dpi": dpi }))
            .map_err(|e| CommandError::Failed(format!("{e:?}")))?;
        for c in contents {
            if let Content::Png { data, .. } = c {
                return Ok(data);
            }
        }
        Err(CommandError::Failed("page_render returned no image".into()))
    }

    /// Serialise the document to its chosen export `format`'s bytes (ADR 0002).
    /// `pdf` returns the saved PDF; Office/text go through the engine exporters,
    /// writing into the confinement root and reading the bytes back.
    pub fn export(&self, format: &str) -> Result<Vec<u8>, CommandError> {
        use pdf0_doc::format::{Target, target_kind};
        let kind = target_kind(format)
            .ok_or_else(|| CommandError::BadParams(format!("unsupported export format: {format}")))?;
        let mut g = self.lock()?;
        let doc = g.doc;
        let ext = pdf0_doc::format::file_extension(format);
        let out = format!("out.{ext}");
        let (tool, args) = match kind {
            Target::Raw => ("doc_save", json!({ "doc": doc, "path": out, "full": true })),
            Target::Office => ("doc_export_office", json!({ "doc": doc, "path": out })),
            Target::Text => ("doc_export_text", json!({ "doc": doc, "path": out })),
        };
        call_json(&mut g.automation, tool, &args).map_err(CommandError::Failed)?;
        let path = g._root.path().join(&out);
        std::fs::read(&path).map_err(|e| CommandError::Failed(format!("read export: {e}")))
    }

    /// Serialise the current PDF bytes (write-behind after an edit).
    pub fn serialize(&self) -> Result<Vec<u8>, CommandError> {
        self.export(pdf0_doc::format::DEFAULT_FORMAT)
    }

    /// Compare this (newer) document against `other` (the older revision): mark
    /// every difference into this document as a comment (`doc_compare_mark`) and
    /// return the marked PDF bytes together with the engine's change summary
    /// (`doc_compare` — counts and each change's text/pages).
    ///
    /// The older side is spilled into the *same* confinement root and opened as a
    /// second engine document, so `doc_compare`'s `other` argument takes it by its
    /// open-document handle (an integer, not a path): pdf0 never un-confines a
    /// filesystem path (ADR 0002). Request-scoped, like the rest of [`DocCtx`];
    /// both open documents are dropped with the context.
    pub fn compare_into(&self, other: &[u8]) -> Result<(Vec<u8>, Value), CommandError> {
        let mut g = self.lock()?;
        let new = g.doc;
        std::fs::write(g._root.path().join(OTHER), other)
            .map_err(|e| CommandError::Failed(format!("spill other: {e}")))?;
        let opened = call_json(&mut g.automation, "doc_open", &json!({ "path": OTHER }))
            .map_err(CommandError::Failed)?;
        let old = doc_id(&opened)
            .ok_or_else(|| CommandError::Failed("doc_open (other) returned no document id".into()))?;

        // The change summary (a read): identical, counts, and each change.
        let mut summary = call_json(&mut g.automation, "doc_compare", &json!({ "doc": new, "other": old }))
            .map_err(CommandError::Failed)?;
        // Mark the differences into the newer document as review comments, and
        // fold the number of comments drawn into the summary.
        let marked = call_json(&mut g.automation, "doc_compare_mark", &json!({ "doc": new, "other": old }))
            .map_err(CommandError::Failed)?;
        if let (Value::Object(s), Some(c)) = (&mut summary, marked.get("comments")) {
            s.insert("comments".into(), c.clone());
        }

        // Save the marked newer document and read its bytes back (as `export`).
        call_json(&mut g.automation, "doc_save", &json!({ "doc": new, "path": COMPARED, "full": true }))
            .map_err(CommandError::Failed)?;
        let path = g._root.path().join(COMPARED);
        let bytes = std::fs::read(&path)
            .map_err(|e| CommandError::Failed(format!("read compared: {e}")))?;
        Ok((bytes, summary))
    }

    /// Whether the open document carries at least one *applied* signature. Such a
    /// document must not be rewritten: our normalising [`serialize`] does a full
    /// save, which the engine refuses on a signed file because it would invalidate
    /// the signature. Import stores a signed PDF as its original bytes instead.
    pub fn is_signed(&self) -> bool {
        let Ok(mut g) = self.lock() else { return false };
        let doc = g.doc;
        call_json(&mut g.automation, "sign_list", &json!({ "doc": doc }))
            .ok()
            .and_then(|v| v.get("signed").and_then(Value::as_u64))
            .is_some_and(|n| n > 0)
    }

    /// The OCR engine to use, or `None` when OCR is unavailable. Reads the engine's
    /// `ocr_status` (no `doc` — it is a global tool) and returns the first *loaded*
    /// engine, preferring the in-process `ocrs` (higher quality) over the bundled
    /// `tesseract`. Used at startup to decide the OCR capability and tell the UI
    /// which engine to name on `ocr_recognize` (whose own default is `ocrs`).
    pub fn ocr_engine(&self) -> Option<String> {
        let mut g = self.lock().ok()?;
        let status = call_json(&mut g.automation, "ocr_status", &json!({})).ok()?;
        let engines = status.get("engines").and_then(Value::as_array)?;
        let usable: Vec<&str> = engines
            .iter()
            .filter(|e| e.get("available").and_then(Value::as_bool).unwrap_or(false))
            .filter_map(|e| e.get("id").and_then(Value::as_str))
            .collect();
        if usable.contains(&"ocrs") {
            Some("ocrs".into())
        } else {
            usable.first().map(|s| (*s).to_string())
        }
    }
}

/// The honest result of running one engine tool (see [`DocCtx::run_tool`]).
pub struct EngineOutcome {
    /// The tool's own JSON result (`Null` when it errored).
    pub result: Value,
    /// The engine accepted and ran the tool without error.
    pub ok: bool,
    /// The document actually changed (so it is worth persisting + a new version).
    pub changed: bool,
    /// The engine's own error/guidance text when `ok == false`.
    pub message: Option<String>,
}

impl EngineOutcome {
    fn to_json(&self, command: &str) -> Value {
        json!({
            "command": command,
            "ok": self.ok,
            "changed": self.changed,
            "result": self.result,
            "message": self.message,
        })
    }
}

/// Session/file/batch tools are managed by the [`DocCtx`] lifecycle or would reach
/// the filesystem, so they are not reachable through `engine.execute`. Everything
/// else (page edits, annotations, redaction, forms, metadata, reads) is.
fn is_fenced(name: &str) -> bool {
    const FENCED: &[&str] = &[
        "doc_open", "doc_open_revision", "doc_close", "doc_save", "doc_create",
        "doc_create_multiple", "doc_combine", "doc_split", "doc_batch", "doc_bates_multi",
        "page_insert_file", "doc_import_data", "doc_export_office", "doc_export_text",
        "doc_export_images", "doc_export_all_images", "doc_export_data", "doc_print",
        "image_save", "bookmark_export", "measure_export", "accessibility_review_save",
    ];
    FENCED.contains(&name)
}

/// Keys the engine uses for a filesystem path, a list of them, or a directory.
const PATH_KEYS: &[&str] = &["path", "paths", "input", "output", "files", "dir", "folder"];

/// A tool whose JSON arguments reach the filesystem (a path/file list). Refused by
/// `engine.execute` so a command can only touch the managed document, never disk
/// (ADR 0002).
///
/// The fence keys on *value*, not merely on key name, because the engine reuses
/// some of these names for in-document structure: a bookmark's `path` is a list of
/// 1-based positions (`[2, 1]`), and `measure_snap.paths` is a boolean. Every
/// filesystem path the engine takes is a string (or a list / batch-entry of
/// strings), so a key counts only when its value is, or contains, a string. This
/// still refuses any real path — including one smuggled inside a `path` array —
/// while letting the purely in-document structural tools (bookmark edit, snap)
/// through.
fn has_path_arg(params: &Value) -> bool {
    let Some(m) = params.as_object() else { return false };
    PATH_KEYS.iter().any(|k| m.get(*k).is_some_and(value_is_fs_path))
}

/// Whether a JSON value is, or contains, a filesystem-path string. A bare string,
/// or any string nested in an array (a file list) or an object (a batch entry such
/// as `{ input, output }`), counts; numbers, booleans and integer arrays (a
/// structural bookmark path) do not.
fn value_is_fs_path(v: &Value) -> bool {
    match v {
        Value::String(_) => true,
        Value::Array(items) => items.iter().any(value_is_fs_path),
        Value::Object(map) => map.values().any(value_is_fs_path),
        _ => false,
    }
}

/// Whether a tool's schema *requires* a filesystem path, so it cannot run through
/// `engine.execute` (which has no disk). Distinct from [`has_path_arg`], which
/// inspects a concrete call: this inspects the advertised schema to decide whether
/// the tool is offerable at all. A required path key whose schema is string-typed
/// (or a list / batch of strings) needs a file; an optional one does not (the UI
/// omits it), and a structural integer `path` does not.
fn tool_needs_file(schema: &Value) -> bool {
    let Some(props) = schema.get("properties").and_then(Value::as_object) else { return false };
    let Some(required) = schema.get("required").and_then(Value::as_array) else { return false };
    required
        .iter()
        .filter_map(Value::as_str)
        .filter(|k| PATH_KEYS.contains(k))
        .any(|k| props.get(k).is_some_and(prop_is_fs_path))
}

/// Whether a property *schema* describes a filesystem path: a string, a list of
/// strings, or a list of batch entries that themselves carry a path string.
fn prop_is_fs_path(prop: &Value) -> bool {
    match prop.get("type").and_then(Value::as_str) {
        Some("string") => true,
        Some("array") => prop.get("items").is_some_and(|it| match it.get("type").and_then(Value::as_str) {
            Some("string") => true,
            Some("object") => it
                .get("properties")
                .and_then(Value::as_object)
                .is_some_and(|p| PATH_KEYS.iter().any(|k| p.get(*k).is_some_and(prop_is_fs_path))),
            _ => false,
        }),
        _ => false,
    }
}

/// Whether the engine marks a tool read-only (from `tools()` metadata).
fn is_read_only(name: &str) -> bool {
    pdfcraft_automation::tools()
        .iter()
        .find(|t| t.name == name)
        .map(|t| t.read_only)
        .unwrap_or(false)
}

/// The document's current `dirty` flag (does it hold unsaved edits?) via `doc_list`.
fn is_dirty(a: &mut Automation, doc: u64) -> bool {
    call_json(a, "doc_list", &json!({}))
        .ok()
        .and_then(|v| {
            v.get("documents")?.as_array()?.iter().find_map(|d| {
                (d.get("doc").and_then(Value::as_u64) == Some(doc))
                    .then(|| d.get("dirty").and_then(Value::as_bool).unwrap_or(false))
            })
        })
        .unwrap_or(false)
}

/// Call a tool and fold its `Vec<Content>` to a single JSON value (a lone PNG is
/// summarised rather than inlined), or an `Err(String)` from a tool error.
fn call_json(a: &mut Automation, name: &str, args: &Value) -> Result<Value, String> {
    a.call(name, args).map(fold).map_err(|e| format!("{e:?}"))
}

/// Fold a tool's `Vec<Content>` into one JSON value.
fn fold(contents: Vec<Content>) -> Value {
    let parts: Vec<Value> = contents
        .into_iter()
        .map(|c| match c {
            Content::Json(v) => v,
            Content::Png { data, width, height } => {
                json!({ "png": { "width": width, "height": height, "bytes": data.len() } })
            }
        })
        .collect();
    match parts.len() {
        1 => parts.into_iter().next().unwrap_or(Value::Null),
        _ => Value::Array(parts),
    }
}

/// Pull the document id out of a `doc_open`/`doc_create` result (`doc`, or nested
/// under `document`).
fn doc_id(v: &Value) -> Option<u64> {
    v.get("doc")
        .and_then(Value::as_u64)
        .or_else(|| v.pointer("/document/doc").and_then(Value::as_u64))
}

// --- the registry ------------------------------------------------------------

/// Build the document-command registry.
pub fn registry() -> Registry<DocCtx> {
    let mut r = Registry::new();
    r.register(std::sync::Arc::new(EngineCommands));
    r.register(std::sync::Arc::new(EngineCatalogue));
    r.register(std::sync::Arc::new(EngineRead));
    r.register(std::sync::Arc::new(EngineExecute));
    r.register(std::sync::Arc::new(DocumentInspect));
    r.register(std::sync::Arc::new(DocumentText));
    r
}

fn cmd_meta(id: &str, summary: &str, params: &str, writes: bool) -> CommandMeta {
    CommandMeta {
        id: id.into(),
        summary: summary.into(),
        description: String::new(),
        params: params.into(),
        param_schema: Vec::new(),
        writes,
        risk: Risk::Safe,
        scopes: Vec::new(),
    }
}

/// `engine.commands` — list the engine's full tool/command catalogue for this
/// document (id, label, menu, shortcut, params, enabled).
struct EngineCommands;

#[async_trait]
impl Command<DocCtx> for EngineCommands {
    fn meta(&self) -> CommandMeta {
        cmd_meta(
            "engine.commands",
            "List the PdfCraft engine's command catalogue (id, label, menu, shortcut, params, enabled).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        ctx.commands()
    }
}

/// `engine.catalogue` — the engine's tool catalogue the web client can actually
/// drive: every non-fenced tool with its name, title, description, JSON Schema and
/// read-only/destructive/needs-file flags. Served straight from
/// `pdfcraft_automation::tools()` so the UI can never drift from the engine. A
/// non-writing read; the UI fetches it once and renders a form per tool.
struct EngineCatalogue;

#[async_trait]
impl Command<DocCtx> for EngineCatalogue {
    fn meta(&self) -> CommandMeta {
        cmd_meta(
            "engine.catalogue",
            "The engine's reachable tool catalogue (name, title, description, schema, flags) for the UI.",
            "{}",
            false,
        )
    }

    async fn run(&self, _ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        let tools: Vec<Value> = pdfcraft_automation::tools()
            .into_iter()
            .filter(|t| !is_fenced(t.name))
            .map(|t| {
                json!({
                    "name": t.name,
                    "title": t.title,
                    "description": t.description,
                    "read_only": t.read_only,
                    "destructive": t.destructive,
                    "needs_file": tool_needs_file(&t.input_schema),
                    "schema": t.input_schema,
                })
            })
            .collect();
        Ok(json!({ "tools": tools }))
    }
}

/// `engine.execute` — run any engine tool by name against the document. The bridge
/// to the whole catalogue; treated as a write (gated by `edit`). Session/file
/// tools and filesystem arguments are fenced off (see [`is_fenced`]/[`has_path_arg`]).
struct EngineExecute;

#[async_trait]
impl Command<DocCtx> for EngineExecute {
    fn meta(&self) -> CommandMeta {
        cmd_meta(
            "engine.execute",
            "Run a PdfCraft engine tool by name against the document.",
            "{ command: string, params?: object }",
            true,
        )
    }

    async fn run(&self, ctx: &DocCtx, params: Value) -> Result<Value, CommandError> {
        let command = params
            .get("command")
            .and_then(Value::as_str)
            .ok_or_else(|| CommandError::BadParams("`command` (string) is required".into()))?
            .to_string();
        if is_fenced(&command) {
            return Err(CommandError::BadParams(format!(
                "`{command}` is managed by the server (session/file tool) and not available here"
            )));
        }
        let inner = params.get("params").cloned().filter(|v| !v.is_null()).unwrap_or_else(|| json!({}));
        if has_path_arg(&inner) {
            return Err(CommandError::BadParams(
                "filesystem arguments (path/paths/files/…) are not allowed here".into(),
            ));
        }
        let outcome = ctx.run_tool(&command, inner)?;
        Ok(outcome.to_json(&command))
    }
}

/// `engine.read` — run a **read-only** engine tool by name (an inspection: list
/// comments, enumerate form fields, extract text, check accessibility, …). Unlike
/// `engine.execute` this is a non-writing command, so it needs only `view`, never
/// re-serialises the document, and never bumps the version — reading a document
/// must not create a new version of it. A tool that is not marked read-only, or is
/// fenced, is refused, so this can never be a back door around the `edit` gate.
struct EngineRead;

#[async_trait]
impl Command<DocCtx> for EngineRead {
    fn meta(&self) -> CommandMeta {
        cmd_meta(
            "engine.read",
            "Run a read-only PdfCraft engine tool (an inspection) against the document.",
            "{ command: string, params?: object }",
            false,
        )
    }

    async fn run(&self, ctx: &DocCtx, params: Value) -> Result<Value, CommandError> {
        let command = params
            .get("command")
            .and_then(Value::as_str)
            .ok_or_else(|| CommandError::BadParams("`command` (string) is required".into()))?
            .to_string();
        if is_fenced(&command) {
            return Err(CommandError::BadParams(format!(
                "`{command}` is managed by the server (session/file tool) and not available here"
            )));
        }
        if !is_read_only(&command) {
            return Err(CommandError::BadParams(format!(
                "`{command}` writes; run it through engine.execute (which requires edit)"
            )));
        }
        let inner = params.get("params").cloned().filter(|v| !v.is_null()).unwrap_or_else(|| json!({}));
        if has_path_arg(&inner) {
            return Err(CommandError::BadParams(
                "filesystem arguments (path/paths/files/…) are not allowed here".into(),
            ));
        }
        let outcome = ctx.run_tool(&command, inner)?;
        Ok(outcome.to_json(&command))
    }
}

/// `document.inspect` — a trimmed overview of the document (pages, metadata, form/
/// annotation/font counts). A non-writing read.
struct DocumentInspect;

#[async_trait]
impl Command<DocCtx> for DocumentInspect {
    fn meta(&self) -> CommandMeta {
        cmd_meta("document.inspect", "A trimmed overview of the document (pages, metadata, counts).", "{}", false)
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        ctx.inspect()
    }
}

/// `document.text` — extracted page text. A non-writing read.
struct DocumentText;

#[async_trait]
impl Command<DocCtx> for DocumentText {
    fn meta(&self) -> CommandMeta {
        cmd_meta("document.text", "Extracted page text.", "{ pages?: number[] }", false)
    }

    async fn run(&self, ctx: &DocCtx, params: Value) -> Result<Value, CommandError> {
        let pages = params
            .get("pages")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_u64).collect::<Vec<_>>());
        ctx.text(pages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL_PDF: &[u8] = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>endobj\nxref\n0 4\n0000000000 65535 f \n0000000009 00000 n \n0000000054 00000 n \n0000000106 00000 n \ntrailer<</Size 4/Root 1 0 R>>\nstartxref\n172\n%%EOF";

    #[tokio::test]
    async fn blank_document_serialises_to_a_pdf() {
        let ctx = DocCtx::new_blank().expect("create blank");
        let bytes = ctx.serialize().expect("serialize pdf");
        assert!(bytes.starts_with(b"%PDF"), "blank export is a PDF document");
        assert!(ctx.page_count() >= 1, "a blank PDF has at least one page");
    }

    /// A minimal digitally-signed PDF (see NOTICE): import must store it as-is.
    const SIGNED_PDF: &[u8] = include_bytes!("testdata_signed.pdf");

    #[tokio::test]
    async fn signed_pdf_is_detected_and_refuses_a_full_rewrite() {
        let ctx = DocCtx::open(SIGNED_PDF).expect("open signed pdf");
        assert!(ctx.is_signed(), "the fixture carries an applied signature");
        // A full-rewrite serialize is exactly what import must skip for a signed doc.
        assert!(ctx.serialize().is_err(), "rewriting a signed PDF is refused by the engine");
        // sign_list is readable and reports the signature (what the panel shows).
        let out = registry()
            .dispatch(&ctx, "engine.read", json!({ "command": "sign_list" }), false)
            .await
            .expect("sign_list read");
        let inner = &out["result"];
        assert!(inner["signed"].as_u64().unwrap_or(0) >= 1, "at least one signature is listed");
    }

    #[tokio::test]
    async fn a_blank_document_is_not_signed() {
        assert!(!DocCtx::new_blank().expect("blank").is_signed());
    }

    #[tokio::test]
    async fn compare_into_marks_differences_and_returns_a_pdf() {
        // Comparing a document against an identical copy finds no changes, draws
        // no comments, and still yields a valid marked-up PDF.
        let base = DocCtx::new_blank().expect("blank").serialize().expect("serialize");
        let ctx = DocCtx::open(&base).expect("open newer");
        let (bytes, summary) = ctx.compare_into(&base).expect("compare runs");
        assert!(bytes.starts_with(b"%PDF"), "the compare result is a PDF");
        assert!(DocCtx::open(&bytes).is_ok(), "the result re-opens as a document");
        assert_eq!(summary["identical"].as_bool(), Some(true), "identical copies compare equal");
        assert_eq!(summary["replaced"].as_u64(), Some(0));
        assert_eq!(summary["inserted"].as_u64(), Some(0));
        assert_eq!(summary["deleted"].as_u64(), Some(0));
        assert_eq!(summary["comments"].as_u64(), Some(0), "no differences, no comments drawn");
    }

    #[tokio::test]
    async fn catalogue_is_non_empty_and_carries_enabled_state() {
        let ctx = DocCtx::new_blank().expect("blank");
        let out = registry().dispatch(&ctx, "engine.commands", json!({}), false).await.expect("catalogue");
        let items = out.as_array().expect("array");
        assert!(items.len() > 10, "a substantial catalogue (got {})", items.len());
        assert!(items[0].get("id").and_then(Value::as_str).is_some(), "entry has an id");
        assert!(items[0].get("enabled").and_then(Value::as_bool).is_some(), "entry carries enabled state");
    }

    #[tokio::test]
    async fn engine_execute_needs_edit_scope() {
        let ctx = DocCtx::new_blank().expect("blank");
        let err = registry()
            .dispatch(&ctx, "engine.execute", json!({ "command": "edit_undo" }), false)
            .await
            .unwrap_err();
        assert!(matches!(err, CommandError::Denied), "engine.execute is write-gated");
    }

    #[tokio::test]
    async fn fenced_and_path_tools_are_refused() {
        let ctx = DocCtx::new_blank().expect("blank");
        let reg = registry();
        // A session/file tool is fenced.
        let e1 = reg.dispatch(&ctx, "engine.execute", json!({ "command": "doc_save" }), true).await.unwrap_err();
        assert!(matches!(e1, CommandError::BadParams(_)), "doc_save is fenced");
        // A filesystem argument is refused.
        let e2 = reg
            .dispatch(&ctx, "engine.execute", json!({ "command": "page_rotate", "params": { "path": "/etc/passwd" } }), true)
            .await
            .unwrap_err();
        assert!(matches!(e2, CommandError::BadParams(_)), "path args are refused");
        // A filesystem path smuggled inside an array is still refused.
        let e3 = reg
            .dispatch(&ctx, "engine.execute", json!({ "command": "bookmark_delete", "params": { "path": ["/etc/passwd"] } }), true)
            .await
            .unwrap_err();
        assert!(matches!(e3, CommandError::BadParams(_)), "a string inside a path array is refused");
        // A structural bookmark path (integer positions, not a file) is NOT fenced:
        // it reaches the engine, which reports its own honest outcome (here: no such
        // bookmark on a blank document), rather than the path-fence refusal.
        let ok = reg
            .dispatch(&ctx, "engine.execute", json!({ "command": "bookmark_delete", "params": { "path": [1] } }), true)
            .await;
        assert!(ok.is_ok(), "a structural integer path passes the fence, got {ok:?}");
    }

    #[test]
    fn fs_path_fence_keys_on_value_not_name() {
        // Strings, string lists and batch entries are filesystem paths.
        assert!(has_path_arg(&json!({ "path": "/etc/passwd" })));
        assert!(has_path_arg(&json!({ "paths": ["a.pdf", "b.pdf"] })));
        assert!(has_path_arg(&json!({ "files": [{ "input": "a.pdf", "output": "b.pdf" }] })));
        assert!(has_path_arg(&json!({ "path": ["ok", 1] })), "any string in the array counts");
        // In-document structural uses of the same key names are not filesystem paths.
        assert!(!has_path_arg(&json!({ "path": [2, 1] })), "a bookmark tree path");
        assert!(!has_path_arg(&json!({ "paths": true })), "measure_snap.paths flag");
        assert!(!has_path_arg(&json!({ "doc": 1, "page": 2 })), "no path key at all");
    }

    #[tokio::test]
    async fn catalogue_lists_reachable_tools_with_schema_and_flags() {
        let ctx = DocCtx::new_blank().expect("blank");
        let out = registry().dispatch(&ctx, "engine.catalogue", json!({}), false).await.expect("catalogue");
        let tools = out["tools"].as_array().expect("tools array");
        assert!(tools.len() > 100, "a substantial catalogue (got {})", tools.len());
        // No fenced tool is offered.
        assert!(!tools.iter().any(|t| t["name"] == "doc_save"), "fenced tools are excluded");
        // A known in-document tool is present with its schema and flags.
        let rotate = tools.iter().find(|t| t["name"] == "page_rotate").expect("page_rotate present");
        assert!(rotate["schema"]["properties"]["degrees"].is_object(), "carries the tool's own schema");
        assert_eq!(rotate["needs_file"], json!(false), "an in-document tool needs no file");
        // A file-only tool is flagged needs_file so the UI can defer it honestly.
        let add_img = tools.iter().find(|t| t["name"] == "page_add_image").expect("page_add_image present");
        assert_eq!(add_img["needs_file"], json!(true), "a required-path tool is flagged needs_file");
    }

    #[tokio::test]
    async fn engine_read_runs_reads_without_edit_and_refuses_writes() {
        let ctx = DocCtx::open(MINIMAL_PDF).expect("open minimal pdf");
        let reg = registry();
        // A read-only tool runs with no edit scope (view is enough) and is non-writing.
        let out = reg
            .dispatch(&ctx, "engine.read", json!({ "command": "text_extract" }), false)
            .await
            .expect("engine.read runs a read tool without edit");
        assert_eq!(out["ok"], json!(true), "the read ran: {out}");
        // A writing tool is refused through engine.read (no back door around edit).
        let err = reg
            .dispatch(&ctx, "engine.read", json!({ "command": "page_rotate", "params": { "degrees": 90 } }), false)
            .await
            .unwrap_err();
        assert!(matches!(err, CommandError::BadParams(_)), "a write tool is refused via engine.read");
        // A fenced tool is refused too.
        let fenced = reg
            .dispatch(&ctx, "engine.read", json!({ "command": "doc_save" }), false)
            .await
            .unwrap_err();
        assert!(matches!(fenced, CommandError::BadParams(_)), "a fenced tool is refused via engine.read");
    }

    #[tokio::test]
    async fn open_inspect_and_render_a_pdf() {
        let ctx = DocCtx::open(MINIMAL_PDF).expect("open minimal pdf");
        let info = ctx.inspect().expect("inspect");
        assert_eq!(info["pages"], json!(1), "one page: {info}");
        let png = ctx.render_png(1, 72.0).expect("render page 1");
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']), "render is a PNG");
    }
}
