// The Compare panel: diff this document (the newer revision) against an older
// one and get a marked-up result — a new document with every difference drawn
// in as a review comment. Mirrors word0's Compare (a new third document owned by
// the caller), adapted to PDF: the engine's doc_compare gives the change summary
// and doc_compare_mark draws the comments (server-side, see routes/documents.rs).
//
// The older side comes either from the tenant's library (by id) or an upload.
// On success the panel offers to open the stored result.

import { useEffect, useState } from "react";
import { Button, Field, IconButton, Select, TextField } from "@forkable-co/ui";
import { api, compareWith, compareUpload, CommandFailed, type CompareResult, type DocumentSummary } from "./api";
import { Icon } from "./Icon";
import { t, tn } from "./i18n";

export type ComparePanelProps = {
  docId: string;
  docTitle: string;
  onOpenDoc: (id: string) => void;
  onClose: () => void;
};

type Source = "library" | "upload";

export function ComparePanel({ docId, docTitle, onOpenDoc, onClose }: ComparePanelProps) {
  const [source, setSource] = useState<Source>("library");
  const [others, setOthers] = useState<DocumentSummary[] | null>(null);
  const [otherId, setOtherId] = useState<string>("");
  const [file, setFile] = useState<File | null>(null);
  const [title, setTitle] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<CompareResult | null>(null);

  // The tenant's other documents, as the "older revision" choices.
  useEffect(() => {
    let live = true;
    api.GET("/v1/documents").then(({ data }) => {
      if (!live) return;
      const list = (data ?? []).filter((d) => d.id !== docId);
      setOthers(list);
      setOtherId((cur) => cur || list[0]?.id || "");
    });
    return () => {
      live = false;
    };
  }, [docId]);

  const canRun = source === "library" ? !!otherId : !!file;

  async function run() {
    setBusy(true);
    setError(null);
    try {
      const rtitle = title.trim() || undefined;
      const res = source === "library" ? await compareWith(docId, otherId, rtitle) : await compareUpload(docId, file!, rtitle);
      setResult(res);
    } catch (e) {
      setError(e instanceof CommandFailed ? e.message : t("Compare failed."));
    } finally {
      setBusy(false);
    }
  }

  function reset() {
    setResult(null);
    setError(null);
    setFile(null);
  }

  return (
    <aside className="side cmp" aria-label={t("Compare documents")}>
      <div className="side-head">
        <h2>{t("Compare")}</h2>
        <IconButton size="sm" icon={<Icon name="close" />} label={t("Close")} onClick={onClose} />
      </div>

      {result ? (
        <ResultView result={result} onOpen={() => onOpenDoc(result.id)} onAgain={reset} />
      ) : (
        <>
          <p className="cmp-intro">
            {t("Compare")} <strong>{docTitle}</strong>{" "}
            {t("(newer) against an older revision. The result is a new PDF with each change marked as a comment.")}
          </p>

          <Field label={t("Older revision")}>
            {() => (
              <Select
                ariaLabel={t("Where the older revision comes from")}
                value={source}
                onChange={(s) => setSource(s as Source)}
                options={[
                  { value: "library", label: t("From your documents") },
                  { value: "upload", label: t("Upload a PDF…") },
                ]}
              />
            )}
          </Field>

          {source === "library" ? (
            others == null ? (
              <p className="empty">{t("Loading…")}</p>
            ) : others.length === 0 ? (
              <p className="empty">{t("No other documents to compare against.")}</p>
            ) : (
              <Field label={t("Compare against")}>
                {() => (
                  <Select
                    ariaLabel={t("The older document to compare against")}
                    value={otherId}
                    onChange={setOtherId}
                    options={others.map((d) => ({ value: d.id, label: d.title }))}
                  />
                )}
              </Field>
            )
          ) : (
            <Field label={t("Older PDF file")}>
              {() => (
                <label className="cmp-file">
                  <input type="file" accept="application/pdf,.pdf" onChange={(e) => setFile(e.target.files?.[0] ?? null)} />
                  <span>{file ? file.name : t("Choose a PDF…")}</span>
                </label>
              )}
            </Field>
          )}

          <Field label={t("Result title (optional)")}>
            {(p) => <TextField {...p} value={title} onChange={(e) => setTitle(e.target.value)} placeholder={t("Compare: {title}", { title: docTitle })} />}
          </Field>

          {error && <p className="cmp-error" role="alert">{error}</p>}

          <Button variant="primary" loading={busy} disabled={!canRun || busy} onClick={run}>
            {t("Compare")}
          </Button>
        </>
      )}
    </aside>
  );
}

function ResultView({ result, onOpen, onAgain }: { result: CompareResult; onOpen: () => void; onAgain: () => void }) {
  const total = result.replaced + result.inserted + result.deleted;
  return (
    <div className="cmp-result">
      {result.identical ? (
        <p className="cmp-same">
          <Icon name="check" /> {t("The two revisions have identical text.")}
        </p>
      ) : (
        <>
          <p className="cmp-count">
            <strong>{total}</strong> {tn("change", "changes", total)} · {result.comments}{" "}
            {tn("comment", "comments", result.comments)} {t("drawn")}
          </p>
          <ul className="cmp-stats">
            <li><span className="cmp-dot cmp-ins" /> {t("{n} inserted", { n: result.inserted })}</li>
            <li><span className="cmp-dot cmp-del" /> {t("{n} deleted", { n: result.deleted })}</li>
            <li><span className="cmp-dot cmp-rep" /> {t("{n} replaced", { n: result.replaced })}</li>
          </ul>
          <p className="cmp-words">
            {t("{old} → {new} words", { old: result.old_words, new: result.new_words })}
          </p>
        </>
      )}
      <p className="cmp-saved">{t("Saved as “{title}”.", { title: result.title })}</p>
      <div className="cmp-actions">
        <Button variant="primary" onClick={onOpen}>{t("Open result")}</Button>
        <Button variant="ghost" onClick={onAgain}>{t("Compare again")}</Button>
      </div>
    </div>
  );
}
