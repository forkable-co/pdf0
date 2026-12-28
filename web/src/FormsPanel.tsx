// The Forms panel: fill a PDF's interactive form. Enumerates the fields
// (form_fields) and renders a typed control for each — text box, checkbox, or a
// choice list — then writes them all in one go (form_fill) or resets to defaults
// (form_reset). Adding/removing fields and scripts stays in the Tool Explorer;
// this is the fill-it-in workflow.
//
// Reads via engine.read (form_fields); edits are version-threaded writes.

import { useCallback, useEffect, useMemo, useState } from "react";
import { Button, Checkbox, Field, IconButton, Select, TextField } from "@forkable-co/ui";
import { readTool, runTool, CommandFailed } from "./api";
import { Icon } from "./Icon";
import { t } from "./i18n";

type FormField = {
  name: string;
  type?: string;
  value?: unknown;
  options?: string[];
  page?: number;
  required?: boolean;
  read_only?: boolean;
};

const CHOICE = new Set(["combo", "radio", "list"]);

export type FormsPanelProps = {
  docId: string;
  version: number;
  onJump: (page: number) => void;
  onClose: () => void;
  onDidWrite: (version: number) => void;
};

async function loadFields(docId: string): Promise<FormField[]> {
  const out = await readTool(docId, "form_fields", {});
  const r = (out.result ?? {}) as { fields?: FormField[] };
  if (Array.isArray(r.fields)) return r.fields;
  if (Array.isArray(out.result)) return out.result as FormField[];
  return [];
}

/** A checkbox's current on/off from its engine value (a bool, or an on-state name). */
function isChecked(v: unknown): boolean {
  if (typeof v === "boolean") return v;
  if (typeof v === "string") return v !== "" && v.toLowerCase() !== "off";
  return false;
}

export function FormsPanel({ docId, version, onJump, onClose, onDidWrite }: FormsPanelProps) {
  const [fields, setFields] = useState<FormField[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [edits, setEdits] = useState<Record<string, string | boolean>>({});

  const reload = useCallback(async () => {
    try {
      const f = await loadFields(docId);
      setFields(f);
      setError(null);
      // Seed the editable values from the current field values.
      const seed: Record<string, string | boolean> = {};
      for (const fld of f) {
        if (fld.type === "checkbox") seed[fld.name] = isChecked(fld.value);
        else seed[fld.name] = fld.value == null ? "" : String(fld.value);
      }
      setEdits(seed);
    } catch {
      setError(t("Couldn't load form fields."));
    }
  }, [docId]);

  useEffect(() => {
    reload();
  }, [reload]);

  const editable = useMemo(() => (fields ?? []).filter((f) => f.type !== "signature" && f.type !== "button" && !f.read_only), [fields]);

  async function fill() {
    const values: Record<string, unknown> = {};
    for (const f of editable) values[f.name] = edits[f.name];
    setBusy(true);
    setError(null);
    try {
      const out = await runTool(docId, "form_fill", { values }, version);
      if (!out.ok) setError(out.message ?? t("The engine refused that."));
      else {
        if (out.changed) onDidWrite(out.version);
        await reload();
      }
    } catch (e) {
      setError(e instanceof CommandFailed ? e.message : t("The command could not be run."));
    } finally {
      setBusy(false);
    }
  }

  async function reset() {
    setBusy(true);
    setError(null);
    try {
      const out = await runTool(docId, "form_reset", {}, version);
      if (out.ok && out.changed) onDidWrite(out.version);
      await reload();
    } catch (e) {
      setError(e instanceof CommandFailed ? e.message : t("The command could not be run."));
    } finally {
      setBusy(false);
    }
  }

  const control = (f: FormField) => {
    const ro = f.read_only || f.type === "signature" || f.type === "button";
    const labelNode = (
      <span className="fm-label">
        {f.name}
        {f.required ? " *" : ""}
        {f.page != null && (
          <button type="button" className="fm-page" onClick={() => onJump(f.page!)} title={t("Go to page {n}", { n: f.page! })}>{t("p.{n}", { n: f.page })}</button>
        )}
      </span>
    );
    if (ro) {
      return (
        <div key={f.name} className="fm-field">
          {labelNode}
          <p className="fm-ro">{f.type === "signature" ? t("Signature field") : f.type === "button" ? t("Button") : String(f.value ?? "—")}</p>
        </div>
      );
    }
    if (f.type === "checkbox") {
      return (
        <div key={f.name} className="fm-field">
          <Checkbox checked={edits[f.name] === true} onCheckedChange={(c) => setEdits((e) => ({ ...e, [f.name]: c }))} label={labelNode} />
        </div>
      );
    }
    if (CHOICE.has(f.type ?? "") && f.options && f.options.length > 0) {
      return (
        <Field key={f.name} label={labelNode}>
          {(p) => (
            <Select
              {...p}
              value={typeof edits[f.name] === "string" ? (edits[f.name] as string) : ""}
              onChange={(v) => setEdits((e) => ({ ...e, [f.name]: v }))}
              placeholder={t("Choose…")}
              options={f.options!.map((o) => ({ value: o, label: o }))}
            />
          )}
        </Field>
      );
    }
    return (
      <Field key={f.name} label={labelNode}>
        {(p) => <TextField {...p} value={typeof edits[f.name] === "string" ? (edits[f.name] as string) : ""} onChange={(ev) => setEdits((e) => ({ ...e, [f.name]: ev.target.value }))} />}
      </Field>
    );
  };

  return (
    <aside className="side fm" aria-label={t("Form fields")}>
      <div className="side-head">
        <h2>{t("Form")}</h2>
        <IconButton size="sm" icon={<Icon name="close" />} label={t("Close")} onClick={onClose} />
      </div>

      {error && <p className="fm-error" role="alert">{error}</p>}

      {fields == null ? (
        <p className="empty">{t("Loading…")}</p>
      ) : fields.length === 0 ? (
        <p className="empty">{t("This document has no interactive form fields.")}</p>
      ) : (
        <>
          <div className="fm-fields">{fields.map(control)}</div>
          <div className="fm-actions">
            <Button variant="ghost" onClick={reset} loading={busy} disabled={!fields.length}>{t("Reset")}</Button>
            <Button variant="primary" onClick={fill} loading={busy} disabled={!editable.length}>{t("Fill form")}</Button>
          </div>
        </>
      )}
    </aside>
  );
}
