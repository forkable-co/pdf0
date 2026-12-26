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
      const t = title.trim() || undefined;
      const res = source === "library" ? await compareWith(docId, otherId, t) : await compareUpload(docId, file!, t);
      setResult(res);
    } catch (e) {
      setError(e instanceof CommandFailed ? e.message : "Compare failed.");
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
    <aside className="side cmp" aria-label="Compare documents">
      <div className="side-head">
        <h2>Compare</h2>
        <IconButton size="sm" icon={<Icon name="close" />} label="Close" onClick={onClose} />
      </div>

      {result ? (
        <ResultView result={result} onOpen={() => onOpenDoc(result.id)} onAgain={reset} />
      ) : (
        <>
          <p className="cmp-intro">
            Compare <strong>{docTitle}</strong> (newer) against an older revision. The result is a new PDF with each change marked as a comment.
          </p>

          <Field label="Older revision">
            {() => (
              <Select
                ariaLabel="Where the older revision comes from"
                value={source}
                onChange={(s) => setSource(s as Source)}
                options={[
                  { value: "library", label: "From your documents" },
                  { value: "upload", label: "Upload a PDF…" },
                ]}
              />
            )}
          </Field>

          {source === "library" ? (
            others == null ? (
              <p className="empty">Loading…</p>
            ) : others.length === 0 ? (
              <p className="empty">No other documents to compare against.</p>
            ) : (
              <Field label="Compare against">
                {() => (
                  <Select
                    ariaLabel="The older document to compare against"
                    value={otherId}
                    onChange={setOtherId}
                    options={others.map((d) => ({ value: d.id, label: d.title }))}
                  />
                )}
              </Field>
            )
          ) : (
            <Field label="Older PDF file">
              {() => (
                <label className="cmp-file">
                  <input type="file" accept="application/pdf,.pdf" onChange={(e) => setFile(e.target.files?.[0] ?? null)} />
                  <span>{file ? file.name : "Choose a PDF…"}</span>
                </label>
              )}
            </Field>
          )}

          <Field label="Result title (optional)">
            {(p) => <TextField {...p} value={title} onChange={(e) => setTitle(e.target.value)} placeholder={`Compare: ${docTitle}`} />}
          </Field>

          {error && <p className="cmp-error" role="alert">{error}</p>}

          <Button variant="primary" loading={busy} disabled={!canRun || busy} onClick={run}>
            Compare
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
          <Icon name="check" /> The two revisions have identical text.
        </p>
      ) : (
        <>
          <p className="cmp-count">
            <strong>{total}</strong> change{total === 1 ? "" : "s"} · {result.comments} comment{result.comments === 1 ? "" : "s"} drawn
          </p>
          <ul className="cmp-stats">
            <li><span className="cmp-dot cmp-ins" /> {result.inserted} inserted</li>
            <li><span className="cmp-dot cmp-del" /> {result.deleted} deleted</li>
            <li><span className="cmp-dot cmp-rep" /> {result.replaced} replaced</li>
          </ul>
          <p className="cmp-words">
            {result.old_words} → {result.new_words} words
          </p>
        </>
      )}
      <p className="cmp-saved">Saved as “{result.title}”.</p>
      <div className="cmp-actions">
        <Button variant="primary" onClick={onOpen}>Open result</Button>
        <Button variant="ghost" onClick={onAgain}>Compare again</Button>
      </div>
    </div>
  );
}
