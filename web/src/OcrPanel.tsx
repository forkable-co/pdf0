// The OCR panel: make a scanned document searchable by recognising its text and
// adding it as an invisible layer over the page image (engine ocr_recognize).
//
// Shown only when the server reports OCR available (GET /v1/capabilities → ocr),
// which it is only when the operator has provisioned the models (PDFCRAFT_MODELS).
// So this panel never appears on a deployment that can't actually run OCR —
// honest state, and no model bytes ship with pdf0.

import { useEffect, useState } from "react";
import { Button, Field, IconButton, Select } from "@forkable-co/ui";
import { capabilities, runTool, CommandFailed } from "./api";
import { Icon } from "./Icon";
import { t } from "./i18n";

type OcrResult = { words?: number; pages?: unknown[] };

// Human labels for the engine ids the server reports.
const ENGINE_LABEL: Record<string, string> = { ocrs: "ocrs", tesseract: "Tesseract" };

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
  const [engine, setEngine] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<OcrResult | null>(null);

  // The engine the server will use (ocrs or tesseract), from /v1/capabilities.
  // ocr_recognize defaults to ocrs, so when only tesseract is present (the bundled
  // self-host default) we must name it explicitly — the server already resolved it.
  useEffect(() => {
    capabilities()
      .then((c) => setEngine(c.ocr_engine))
      .catch(() => setEngine(null));
  }, []);

  async function recognize() {
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      // All pages; pages that already have text are skipped by the engine.
      const params: Record<string, unknown> = { language: lang };
      if (engine) params.engine = engine;
      const out = await runTool(docId, "ocr_recognize", params, version);
      if (!out.ok) setError(out.message ?? t("OCR could not run."));
      else {
        setResult((out.result ?? {}) as OcrResult);
        if (out.changed) onDidWrite(out.version);
      }
    } catch (e) {
      setError(e instanceof CommandFailed ? e.message : t("OCR could not run."));
    } finally {
      setBusy(false);
    }
  }

  const pages = result?.pages?.length ?? 0;

  return (
    <aside className="side ocr" aria-label={t("OCR")}>
      <div className="side-head">
        <h2>{t("Make searchable (OCR)")}</h2>
        <IconButton size="sm" icon={<Icon name="close" />} label={t("Close")} onClick={onClose} />
      </div>

      <p className="ocr-intro">
        {t("Recognise the text on scanned pages and add it as an invisible, searchable layer. The page image is not changed, and pages that already have text are left alone.")}
      </p>

      <Field label={t("Language")}>
        {() => <Select ariaLabel={t("OCR language")} value={lang} onChange={setLang} options={LANGS.map((o) => ({ ...o, label: t(o.label) }))} />}
      </Field>

      {engine && <p className="ocr-engine">{t("Engine: {name}", { name: ENGINE_LABEL[engine] ?? engine })}</p>}

      {error && <p className="ocr-error" role="alert">{error}</p>}

      {result && (
        <p className="ocr-result">
          {t("Recognised {words} words across {pages} pages — the document is now searchable.", { words: result.words ?? 0, pages })}
        </p>
      )}

      <Button variant="primary" loading={busy} disabled={busy} onClick={recognize}>
        {t("Recognise text")}
      </Button>
    </aside>
  );
}
