//! `pdf0-server probe` — a developer aid that dumps the PdfCraft engine's headless
//! tool catalogue (and, with `PDF0_PROBE_PDF=<path>`, opens/inspects/renders/saves
//! a PDF), so the command layer can be checked against the engine's real argument
//! and result shapes. Not reached in normal operation.

use pdfcraft_automation::{Automation, Content, tools};
use serde_json::{Value, json};

pub fn run() -> anyhow::Result<()> {
    let defs = tools();
    println!("=== tools() ({} tools) ===", defs.len());
    for d in &defs {
        println!(
            "- {name}  read_only={ro} destructive={de} command={cmd:?}\n    schema={schema}",
            name = d.name,
            ro = d.read_only,
            de = d.destructive,
            cmd = d.command,
            schema = serde_json::to_string(&d.input_schema).unwrap_or_default(),
        );
    }

    let Ok(path) = std::env::var("PDF0_PROBE_PDF") else {
        println!("\n(set PDF0_PROBE_PDF=<path> to also open/inspect/render/save a PDF)");
        return Ok(());
    };

    let root = tempfile::tempdir()?;
    let mut a = Automation::new().with_root(root.path())?;
    let bytes = std::fs::read(&path)?;
    std::fs::write(root.path().join("in.pdf"), &bytes)?;
    println!("\n=== doc_open(in.pdf) [{} bytes] ===", bytes.len());
    let opened = call(&mut a, "doc_open", &json!({ "path": "in.pdf" }));
    println!("{opened}");
    let doc = opened.get("doc").cloned().unwrap_or(json!(0));

    for (name, args) in [
        ("doc_info", json!({ "doc": doc })),
        ("text_extract", json!({ "doc": doc, "pages": [1] })),
    ] {
        println!("\n=== {name} ===\n{}", truncate(&call(&mut a, name, &args)));
    }

    println!("\n=== page_render(doc, page 1, dpi 72) ===");
    match a.call("page_render", &json!({ "doc": doc, "page": 1, "dpi": 72 })) {
        Ok(contents) => {
            for c in contents {
                match c {
                    Content::Png { data, width, height } => {
                        println!("PNG {width}x{height}, {} bytes", data.len())
                    }
                    Content::Json(v) => println!("JSON {}", truncate(&v)),
                }
            }
        }
        Err(e) => println!("ERR {e:?}"),
    }
    Ok(())
}

fn call(a: &mut Automation, name: &str, args: &Value) -> Value {
    match a.call(name, args) {
        Ok(contents) => {
            let parts: Vec<Value> = contents
                .into_iter()
                .map(|c| match c {
                    Content::Json(v) => v,
                    Content::Png { data, width, height } => {
                        json!({ "png": { "w": width, "h": height, "bytes": data.len() } })
                    }
                })
                .collect();
            if parts.len() == 1 { parts.into_iter().next().unwrap_or(Value::Null) } else { Value::Array(parts) }
        }
        Err(e) => json!({ "error": format!("{e:?}") }),
    }
}

fn truncate(v: &Value) -> String {
    let s = serde_json::to_string_pretty(v).unwrap_or_default();
    if s.len() > 2000 { format!("{}…(+{} bytes)", &s[..2000], s.len() - 2000) } else { s }
}
