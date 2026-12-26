// The OCR panel: make a scanned document searchable by recognising its text and
// adding it as an invisible layer over the page image (engine ocr_recognize).
//
// Shown only when the server reports OCR available (GET /v1/capabilities → ocr),
// which it is only when the operator has provisioned the models (PDFCRAFT_MODELS).
// So this panel never appears on a deployment that can't actually run OCR —
// honest state, and no model bytes ship with pdf0.

import { useState } from "react";
import { Button, Field, IconButton, Select } from "@forkable-co/ui";
import { runTool, CommandFailed } from "./api";
import { Icon } from "./Icon";

type OcrResult = { words?: number; pages?: unknown[] };

// The languages the built-in ocrs models read. English is the default.
const LANGS = [
  { value: "en", label: "English" },
  { value: "fr", label: "French" },
  { value: "de", label: "German" },
  { value: "es", label: "Spanish" },
  { value: "it", label: "Italian" },
  { value: "pt", label: "Portuguese" },
];

export type OcrPanelProps = {
  docId: string;
  version: number;
  onClose: () => void;
  onDidWrite: (version: number) => void;
};

export function OcrPanel({ docId, version, onClose, onDidWrite }: OcrPanelProps) {
  const [lang, setLang] = useState("en");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<OcrResult | null>(null);

  async function recognize() {
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      // All pages; pages that already have text are skipped by the engine.
      const out = await runTool(docId, "ocr_recognize", { lang }, version);
      if (!out.ok) setError(out.message ?? "OCR could not run.");
      else {
        setResult((out.result ?? {}) as OcrResult);
        if (out.changed) onDidWrite(out.version);
      }
    } catch (e) {
      setError(e instanceof CommandFailed ? e.message : "OCR could not run.");
    } finally {
      setBusy(false);
    }
  }

  const pages = result?.pages?.length ?? 0;

  return (
    <aside className="side ocr" aria-label="OCR">
      <div className="side-head">
        <h2>Make searchable (OCR)</h2>
        <IconButton size="sm" icon={<Icon name="close" />} label="Close" onClick={onClose} />
      </div>

      <p className="ocr-intro">
        Recognise the text on scanned pages and add it as an invisible, searchable layer. The page image is not changed, and pages that already have text are left alone.
      </p>

      <Field label="Language">
        {() => <Select ariaLabel="OCR language" value={lang} onChange={setLang} options={LANGS} />}
      </Field>

      {error && <p className="ocr-error" role="alert">{error}</p>}

      {result && (
        <p className="ocr-result">
          Recognised <strong>{result.words ?? 0}</strong> word{(result.words ?? 0) === 1 ? "" : "s"} across {pages} page{pages === 1 ? "" : "s"}. The document is now searchable.
        </p>
      )}

      <Button variant="primary" loading={busy} disabled={busy} onClick={recognize}>
        Recognise text
      </Button>
    </aside>
  );
}
