//! Document-format gateway — re-exported from the shared `pdf0-doc` crate so the
//! rest of the server uses `crate::format::…` while a future client shares the
//! same source of truth (the gateway is pure string/logic; the engine exporters
//! live in `crate::commands::DocCtx`).

pub use pdf0_doc::format::*;
