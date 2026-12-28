// The Tool Explorer: the UI's path to *full* engine parity. It fetches the live
// tool catalogue (`engine.catalogue`) and renders, for every tool the hosted v0
// can actually drive, a real form generated from the tool's own JSON Schema —
// run live against the document (reads through `engine.read`, writes through
// `engine.execute`, version-threaded). The curated ribbon gives polished UX for
// the common operations; this gives honest, complete coverage of the rest.
//
// Nothing here is faked: a control exists only because the engine advertises that
// parameter, and the result shown is the engine's own honest outcome. Tools whose
// schema requires a local file (`needs_file`) can't run in the stateless hosted
// v0, so they are listed but disabled, with the reason — not hidden, not broken.

import { useEffect, useMemo, useState } from "react";
import { Button, Checkbox, Chip, Dialog, Field, IconButton, Select, Spinner, TextField, Textarea } from "@forkable-co/ui";
import { catalogue, readTool, runTool, CommandFailed, type EngineTool, type JsonSchema, type ToolOutcome } from "./api";
import { Icon } from "./Icon";
import { t } from "./i18n";

/** Friendly category for a tool, from its name prefix. */
const CATEGORY: Record<string, string> = {
  page: "Pages", doc: "Document", text: "Text", form: "Forms", fill: "Fill & sign",
  comment: "Comments", comments: "Comments", bookmark: "Bookmarks", link: "Links", links: "Links",
  accessibility: "Accessibility", measure: "Measure", redact: "Redaction", object: "Content",
  content: "Content", edit: "History", pdfa: "Standards", standards: "Standards",
  print: "Prepress", printer: "Prepress", printers: "Prepress", layer: "Layers", view: "View",
  sign: "Signatures", ocr: "OCR", js: "JavaScript", image: "Images", model: "3D models",
  attachment: "Attachments", stamp: "Stamps", action: "Actions", command: "Commands", render: "Render",
  xfa: "Forms",
};
const categoryOf = (name: string) => CATEGORY[name.split("_")[0]] ?? "Other";
const humanize = (s: string) => s.replace(/_/g, " ").replace(/^\w/, (c) => c.toUpperCase());

export type ToolExplorerProps = {
  docId: string;
  version: number;
  currentPage: number;
  onClose: () => void;
  /** A write landed: the new version, so the host can refresh pages/overview. */
  onDidWrite: (version: number) => void;
};

export function ToolExplorer({ docId, version, currentPage, onClose, onDidWrite }: ToolExplorerProps) {
  const [tools, setTools] = useState<EngineTool[] | null>(null);
  const [error, setError] = useState(false);
  const [q, setQ] = useState("");
  const [selected, setSelected] = useState<EngineTool | null>(null);

  useEffect(() => {
    let live = true;
    catalogue(docId).then(
      (t) => live && setTools(t),
      () => live && setError(true),
    );
    return () => {
      live = false;
    };
  }, [docId]);

  const groups = useMemo(() => {
    if (!tools) return [];
    const needle = q.trim().toLowerCase();
    const match = (t: EngineTool) =>
      !needle || t.name.includes(needle) || t.title.toLowerCase().includes(needle) || t.description.toLowerCase().includes(needle);
    const byCat = new Map<string, EngineTool[]>();
    for (const t of tools.filter(match)) {
      const c = categoryOf(t.name);
      (byCat.get(c) ?? byCat.set(c, []).get(c)!).push(t);
    }
    return [...byCat.entries()]
      .map(([cat, ts]) => ({
        cat,
        // runnable first, then file-only; each alphabetical by title.
        tools: ts.sort((a, b) => Number(a.needs_file) - Number(b.needs_file) || a.title.localeCompare(b.title)),
      }))
      .sort((a, b) => a.cat.localeCompare(b.cat));
  }, [tools, q]);

  return (
    <aside className="side side--wide tx" aria-label={t("All engine tools")}>
      <div className="side-head">
        <h2>{t("All tools")}</h2>
        <IconButton size="sm" icon={<Icon name="close" />} label={t("Close")} onClick={onClose} />
      </div>
      <p className="tx-sub">{t("Every engine operation available here, from the live catalogue. Curated buttons cover the common ones; this covers them all.")}</p>
      <Field label={t("Search tools")}>
        {(p) => <TextField {...p} value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("rotate, redact, bookmark…")} />}
      </Field>

      {error ? (
        <p className="empty" role="alert">{t("Couldn't load the tool catalogue.")}</p>
      ) : !tools ? (
        <p className="tx-loading"><Spinner size={16} /> {t("Loading catalogue…")}</p>
      ) : groups.length === 0 ? (
        <p className="empty">{t("No tool matches “{q}”.", { q })}</p>
      ) : (
        <div className="tx-list">
          {groups.map((g) => (
            <section key={g.cat} className="tx-cat">
              <h3 className="tx-cat-name">{t(g.cat)}</h3>
              <ul>
                {g.tools.map((tool) => (
                  <li key={tool.name}>
                    <button
                      className="tx-tool"
                      disabled={tool.needs_file}
                      title={tool.needs_file ? t("Needs a local file — not available in the hosted app") : tool.description}
                      onClick={() => setSelected(tool)}
                    >
                      <span className="tx-tool-main">
                        <span className="tx-tool-title">{tool.title}</span>
                        <span className="tx-tool-name">{tool.name}</span>
                      </span>
                      <span className="tx-badges">
                        {tool.needs_file && <Chip tone="muted">{t("needs a file")}</Chip>}
                        {!tool.needs_file && tool.read_only && <Chip tone="accent">{t("read")}</Chip>}
                        {!tool.needs_file && tool.destructive && <Chip tone="danger">{t("destructive")}</Chip>}
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          ))}
        </div>
      )}

      {selected && (
        <ToolForm
          tool={selected}
          docId={docId}
          version={version}
          currentPage={currentPage}
          onClose={() => setSelected(null)}
          onDidWrite={onDidWrite}
        />
      )}
    </aside>
  );
}

/** The non-`doc` parameters of a tool, in schema order. (`doc` is injected by the
 *  server, so it is never asked for.) */
function fields(schema: JsonSchema): [string, JsonSchema][] {
  return Object.entries(schema.properties ?? {}).filter(([k]) => k !== "doc");
}

/** A value from a text control, coerced to the type the schema asks for. Returns
 *  `{ value }` to include, `{ omit: true }` to leave out an empty optional, or
 *  `{ error }` to block submit. */
function coerce(spec: JsonSchema, raw: string): { value?: unknown; omit?: boolean; error?: string } {
  const text = raw.trim();
  if (text === "") return { omit: true };
  const ty = spec.type;
  if (spec.enum) return { value: text };
  if (ty === "integer" || ty === "number") {
    const n = Number(text);
    if (!Number.isFinite(n)) return { error: t("Enter a number.") };
    if (ty === "integer" && !Number.isInteger(n)) return { error: t("Enter a whole number.") };
    return { value: n };
  }
  if (ty === "array") {
    const it = spec.items?.type;
    if (it === "integer" || it === "number") {
      const parts = text.split(/[\s,]+/).filter(Boolean).map(Number);
      if (parts.some((n) => !Number.isFinite(n))) return { error: t("A comma-separated list of numbers.") };
      return { value: parts };
    }
    try {
      const v = JSON.parse(text);
      if (!Array.isArray(v)) return { error: t("Enter a JSON array.") };
      return { value: v };
    } catch {
      return { error: t("Invalid JSON.") };
    }
  }
  if (ty === "object") {
    try {
      return { value: JSON.parse(text) };
    } catch {
      return { error: t("Invalid JSON.") };
    }
  }
  return { value: text };
}

/** Is this an array of numbers (a comma field) vs. a JSON textarea? */
const isNumberArray = (s: JsonSchema) => s.type === "array" && (s.items?.type === "integer" || s.items?.type === "number");
const wantsTextarea = (s: JsonSchema) =>
  s.type === "object" || (s.type === "array" && !isNumberArray(s)) || (s.type === "string" && (s.maxLength ?? 0) > 200);

function ToolForm({
  tool,
  docId,
  version,
  currentPage,
  onClose,
  onDidWrite,
}: {
  tool: EngineTool;
  docId: string;
  version: number;
  currentPage: number;
  onClose: () => void;
  onDidWrite: (version: number) => void;
}) {
  const required = new Set(tool.schema.required ?? []);
  const props = useMemo(() => fields(tool.schema), [tool]);

  // Initial values: a `page` field defaults to the current page; booleans to false.
  const init = useMemo(() => {
    const s: Record<string, string> = {};
    const b: Record<string, boolean> = {};
    for (const [name, spec] of props) {
      if (spec.type === "boolean") b[name] = spec.default === true;
      else if (name === "page") s[name] = String(currentPage);
      else s[name] = spec.default != null && typeof spec.default !== "object" ? String(spec.default) : "";
    }
    return { s, b };
  }, [props, currentPage]);

  const [strs, setStrs] = useState<Record<string, string>>(init.s);
  const [bools, setBools] = useState<Record<string, boolean>>(init.b);
  const [errs, setErrs] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<ToolOutcome | null>(null);
  const [failed, setFailed] = useState<string | null>(null);

  async function run() {
    const params: Record<string, unknown> = {};
    const nextErrs: Record<string, string> = {};
    for (const [name, spec] of props) {
      if (spec.type === "boolean") {
        if (bools[name]) params[name] = true;
        else if (required.has(name)) params[name] = false;
        continue;
      }
      const r = coerce(spec, strs[name] ?? "");
      if (r.error) nextErrs[name] = r.error;
      else if (r.omit) {
        if (required.has(name)) nextErrs[name] = t("Required.");
      } else params[name] = r.value;
    }
    setErrs(nextErrs);
    if (Object.keys(nextErrs).length > 0) return;

    setBusy(true);
    setFailed(null);
    setOutcome(null);
    try {
      const out = tool.read_only
        ? await readTool(docId, tool.name, params)
        : await runTool(docId, tool.name, params, version);
      setOutcome(out);
      if (!tool.read_only && out.changed) onDidWrite(out.version);
    } catch (e) {
      setFailed(e instanceof CommandFailed ? e.message : t("The command could not be run."));
    } finally {
      setBusy(false);
    }
  }

  const control = (name: string, spec: JsonSchema) => {
    if (spec.type === "boolean") {
      return (
        <Checkbox
          key={name}
          checked={bools[name] ?? false}
          onCheckedChange={(c) => setBools((b) => ({ ...b, [name]: c }))}
          label={<span>{humanize(name)}{spec.description ? <span className="tx-hint"> — {spec.description}</span> : null}</span>}
        />
      );
    }
    const label = humanize(name) + (required.has(name) ? " *" : "");
    const hint = spec.description || (isNumberArray(spec) ? t("Comma-separated numbers") : wantsTextarea(spec) ? t("JSON") : undefined);
    const set = (v: string) => setStrs((s) => ({ ...s, [name]: v }));
    return (
      <Field key={name} label={label} hint={hint} error={errs[name]}>
        {(p) =>
          spec.enum ? (
            <Select
              {...p}
              value={strs[name] ?? ""}
              onChange={set}
              placeholder={t("Choose…")}
              options={spec.enum.map((v) => ({ value: String(v), label: String(v) }))}
            />
          ) : wantsTextarea(spec) ? (
            <Textarea {...p} rows={3} value={strs[name] ?? ""} onChange={(e) => set(e.target.value)} />
          ) : (
            <TextField
              {...p}
              type={spec.type === "integer" || spec.type === "number" ? "number" : "text"}
              value={strs[name] ?? ""}
              onChange={(e) => set(e.target.value)}
            />
          )
        }
      </Field>
    );
  };

  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      size="md"
      title={tool.title}
      description={<span className="tx-form-name">{tool.name}{tool.read_only ? " · " + t("read-only") : ""}</span>}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>{t("Close")}</Button>
          <Button variant="primary" loading={busy} onClick={run}>
            {tool.read_only ? t("Run") : t("Apply")}
          </Button>
        </>
      }
    >
      <div className="tx-form">
        <p className="tx-desc">{tool.description}</p>
        {tool.destructive && (
          <p className="tx-warn" role="note"><Icon name="info" /> {t("This can remove content and cannot be undone from here.")}</p>
        )}
        {props.length === 0 && <p className="tx-hint">{t("No parameters.")}</p>}
        {props.map(([name, spec]) => control(name, spec))}

        {failed && <p className="tx-result tx-result--warn" role="alert">{failed}</p>}
        {outcome && (
          <div className={`tx-result ${outcome.ok ? "" : "tx-result--warn"}`} role="status">
            <strong>{outcome.ok ? (tool.read_only ? t("Result") : outcome.changed ? t("Applied — document updated.") : t("Ran — no change.")) : t("The engine refused this:")}</strong>
            {outcome.message && <p>{outcome.message}</p>}
            {outcome.result != null && <pre className="tx-json">{JSON.stringify(outcome.result, null, 2)}</pre>}
          </div>
        )}
      </div>
    </Dialog>
  );
}
