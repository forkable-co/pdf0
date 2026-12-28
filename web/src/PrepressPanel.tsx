// The Prepress panel: print-production checks and marks for the open document.
//
//  • Preflight (engine.read print_readiness): image resolution, page boxes/bleed,
//    output intents, non-embedded fonts, PDF/A-2b result, overprint — a read.
//  • Inks (engine.read print_inks): the spot/process inks the document names.
//  • Printer marks (doc_printer_marks / doc_remove_marks): add or remove trim,
//    bleed, registration and colour-bar marks — version-threaded writes.
//
// Local printer selection and ICC-profile conversion (print_color_profiles,
// doc_print) are deliberately absent: they target a desktop's printers and
// installed profiles, which a headless multi-tenant server does not have. Export
// the PDF and print it from your browser instead (honest state).

import { useCallback, useEffect, useState } from "react";
import { Button, Chip, IconButton } from "@forkable-co/ui";
import { readTool, runTool, CommandFailed } from "./api";
import { Icon } from "./Icon";
import { t } from "./i18n";

type Finding = { id?: string; severity?: string; message?: string; page?: number | null };
type Readiness = { text?: string; findings?: Finding[]; fonts_not_embedded?: string[]; resolution_unknown?: boolean };
type Ink = { name?: string; process?: boolean; pages?: number[] };
type InkList = { inks?: Ink[]; dropped?: number; complete?: boolean };

const SEVERITY_TONE: Record<string, "danger" | "accent" | "muted"> = {
  error: "danger",
  warning: "accent",
  info: "muted",
};

export type PrepressPanelProps = {
  docId: string;
  version: number;
  onJump: (page: number) => void;
  onClose: () => void;
  onDidWrite: (version: number) => void;
};

export function PrepressPanel({ docId, version, onJump, onClose, onDidWrite }: PrepressPanelProps) {
  const [readiness, setReadiness] = useState<Readiness | null>(null);
  const [inks, setInks] = useState<InkList | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const reload = useCallback(async () => {
    try {
      const [r, i] = await Promise.all([
        readTool(docId, "print_readiness", {}),
        readTool(docId, "print_inks", {}),
      ]);
      // print_readiness fails (rather than reporting clean) on an unreadable doc.
      setReadiness(r.ok ? ((r.result ?? {}) as Readiness) : { text: r.message ?? t("Preflight could not run.") });
      setInks((i.result ?? {}) as InkList);
      setError(null);
    } catch {
      setError(t("Couldn't run prepress checks."));
    }
    // version: re-read after a marks write changes the document.
  }, [docId, version]);

  useEffect(() => {
    reload();
  }, [reload]);

  const write = useCallback(
    async (tool: string, params: Record<string, unknown>) => {
      setBusy(true);
      setError(null);
      try {
        const out = await runTool(docId, tool, params, version);
        if (!out.ok) setError(out.message ?? t("The engine refused that."));
        else if (out.changed) onDidWrite(out.version);
      } catch (e) {
        setError(e instanceof CommandFailed ? e.message : t("The command could not be run."));
      } finally {
        setBusy(false);
      }
    },
    [docId, version, onDidWrite],
  );

  const findings = readiness?.findings ?? [];

  return (
    <aside className="side pp" aria-label={t("Prepress")}>
      <div className="side-head">
        <h2>{t("Prepress")}</h2>
        <IconButton size="sm" icon={<Icon name="close" />} label={t("Close")} onClick={onClose} />
      </div>

      {error && <p className="pp-error" role="alert">{error}</p>}

      <section className="pp-section">
        <h3>{t("Preflight")}</h3>
        {readiness == null ? (
          <p className="empty">{t("Checking…")}</p>
        ) : (
          <>
            {readiness.text && <p className="pp-report">{readiness.text}</p>}
            {findings.length > 0 && (
              <ul className="pp-findings">
                {findings.map((f, i) => (
                  <li key={f.id || i} className="pp-finding">
                    <Chip tone={SEVERITY_TONE[(f.severity ?? "").toLowerCase()] ?? "muted"}>{f.severity ?? "note"}</Chip>
                    <span className="pp-finding-msg">{f.message}</span>
                    {f.page != null && (
                      <button className="pp-jump" onClick={() => onJump(f.page!)} title={t("Go to page {n}", { n: f.page! })}>{t("p.{n}", { n: f.page })}</button>
                    )}
                  </li>
                ))}
              </ul>
            )}
            {readiness.fonts_not_embedded && readiness.fonts_not_embedded.length > 0 && (
              <p className="pp-note">{t("Fonts not embedded: {fonts}", { fonts: readiness.fonts_not_embedded.join(", ") })}</p>
            )}
          </>
        )}
      </section>

      <section className="pp-section">
        <h3>{t("Inks")}</h3>
        {inks == null ? (
          <p className="empty">{t("Checking…")}</p>
        ) : (inks.inks ?? []).length === 0 ? (
          <p className="empty">{t("No named inks (process colour only).")}</p>
        ) : (
          <ul className="pp-inks">
            {(inks.inks ?? []).map((ink, i) => (
              <li key={ink.name || i} className="pp-ink">
                <Chip tone={ink.process ? "muted" : "accent"}>{ink.process ? t("process") : t("spot")}</Chip>
                <span className="pp-ink-name">{ink.name}</span>
                {ink.pages && ink.pages.length > 0 && <span className="pp-ink-pages">{t("p.{pages}", { pages: ink.pages.join(", ") })}</span>}
              </li>
            ))}
            {inks.complete === false && <li className="pp-note">{t("Some inks were not listed (document too complex to walk fully).")}</li>}
          </ul>
        )}
      </section>

      <section className="pp-section">
        <h3>{t("Printer marks")}</h3>
        <p className="pp-note">{t("Trim, bleed, registration and colour-bar marks for print production.")}</p>
        <div className="pp-actions">
          <Button variant="primary" loading={busy} disabled={busy} onClick={() => write("doc_printer_marks", {})}>
            {t("Add marks")}
          </Button>
          <Button variant="ghost" disabled={busy} onClick={() => write("doc_remove_marks", { kind: "printer_marks" })}>
            {t("Remove")}
          </Button>
        </div>
      </section>
    </aside>
  );
}
