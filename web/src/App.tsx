import { useCallback, useEffect, useRef, useState } from "react";
import {
  Backstage,
  BackstageSectionHead,
  Button,
  CyclingGreeting,
  Field,
  IconButton,
  Select,
  Spinner,
  SuiteHeader,
  Tabs,
  TextField,
  type SuiteApp,
} from "@forkable-co/ui";
import {
  api,
  currentUser,
  downloadUrl,
  capabilities,
  findText,
  inspect,
  pageImageUrl,
  pageInfo,
  runTool,
  CommandFailed,
  type DocumentSummary,
  type FindMatch,
  type Overview,
} from "./api";
import { Icon } from "./Icon";
import { Ribbon, type RunExtra } from "./Ribbon";
import { EditDialog, type Cmd, type DialogSpec } from "./dialogs";
import { ToolExplorer } from "./ToolExplorer";
import { BookmarksPanel } from "./BookmarksPanel";
import { CommentsPanel } from "./CommentsPanel";
import { FormsPanel } from "./FormsPanel";
import { ComparePanel } from "./ComparePanel";
import { SignaturesPanel } from "./SignaturesPanel";
import { PrepressPanel } from "./PrepressPanel";
import { OcrPanel } from "./OcrPanel";
import type { RibbonItem, ToolMode } from "./ribbonLayout";
import { t, tn, LocalePicker } from "./i18n";

/** The products this deployment can reach, for the suite launcher. Standalone,
 *  pdf0 is the only entitled app; an umbrella/suite deploy populates the siblings
 *  from id0 entitlements (a follow-up — see the platform identity docs). */
const APPS: SuiteApp[] = [{ key: "pdf0", name: "pdf0", href: "/app/" }];

// When pdf0 runs inside the suite shell (the gateway renders it in an iframe), the
// shell already provides the suite header + app switcher + account menu; rendering
// our own would stack a second header (the "janky double shell"). Detect embedding
// and suppress ours. Standalone pdf0 (its own login, no shell) still shows it.
const EMBEDDED = (() => {
  try {
    return window.self !== window.top;
  } catch {
    // Cross-origin access to window.top throws — that only happens when embedded.
    return true;
  }
})();

const RENDER_DPI = 150;
const THUMB_DPI = 36;

// The care0-family wordmark: the product name in the display face (ink), with a
// trailing dot in the accent — the house mark shared with word0. and grid0.
function Wordmark() {
  return (
    <span className="brand-mark">
      pdf0 {/* i18n-ignore: brand wordmark */}
      <span className="brand-dot" aria-hidden>
        .
      </span>
    </span>
  );
}

export default function App() {
  const [principal, setPrincipal] = useState<{ ok: boolean } | null>(null);
  const [email, setEmail] = useState<string>("");

  useEffect(() => {
    currentUser().then((u) => setPrincipal({ ok: u !== null }));
  }, []);

  if (principal === null)
    return (
      <div className="splash">
        <Spinner size={22} /> <span>{t("Loading…")}</span>
      </div>
    );
  return principal.ok ? (
    <Workspace email={email} onSignOut={() => setPrincipal({ ok: false })} />
  ) : (
    <SignIn
      onIn={(e) => {
        setEmail(e);
        setPrincipal({ ok: true });
      }}
    />
  );
}

function SignIn({ onIn }: { onIn: (email: string) => void }) {
  const [mode, setMode] = useState("login");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [org, setOrg] = useState("");
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);
    setBusy(true);
    try {
      if (mode === "login") {
        const { error } = await api.POST("/v1/auth/login", { body: { email, password } });
        if (error) return setError(t("Sign-in failed — check your email and password."));
      } else {
        const { error } = await api.POST("/v1/auth/signup", {
          body: { email, password, display_name: name || email, org_name: org || "My org" },
        });
        if (error) return setError(t("Sign-up failed — that email may already be in use."));
      }
      onIn(email);
    } finally {
      setBusy(false);
    }
  }

  return (
    <main className="signin">
      <div className="signin-card">
        <div className="signin-head">
          <Wordmark />
          <p>{t("Self-hostable, multi-tenant PDF editing.")}</p>
        </div>
        <Tabs
          variant="segmented"
          label={t("Sign in or create an organisation")}
          value={mode}
          onValueChange={setMode}
          items={[
            { value: "login", label: t("Sign in") },
            { value: "signup", label: t("Create org") },
          ]}
        />
        <form onSubmit={submit} className="signin-form">
          {mode === "signup" && (
            <>
              <Field label={t("Your name")}>{(p) => <TextField {...p} value={name} onChange={(e) => setName(e.target.value)} />}</Field>
              <Field label={t("Organisation")}>{(p) => <TextField {...p} value={org} onChange={(e) => setOrg(e.target.value)} />}</Field>
            </>
          )}
          <Field label={t("Email")}>
            {(p) => <TextField {...p} type="email" required value={email} onChange={(e) => setEmail(e.target.value)} />}
          </Field>
          <Field label={t("Password")}>
            {(p) => (
              <TextField {...p} type="password" required minLength={8} value={password} onChange={(e) => setPassword(e.target.value)} />
            )}
          </Field>
          {error && (
            <p className="signin-error" role="alert">
              {error}
            </p>
          )}
          <Button type="submit" variant="primary" loading={busy}>
            {mode === "login" ? t("Sign in") : t("Create organisation")}
          </Button>
        </form>
      </div>
    </main>
  );
}

function Workspace({ email, onSignOut }: { email: string; onSignOut: () => void }) {
  const [docs, setDocs] = useState<DocumentSummary[]>([]);
  // The document open in the full editor. pdf0 keeps no store of its own: this is a
  // file0 document, edited in place — every command writes a new `pdf` rendition
  // back to file0, and we hold file0's edit lock for the session (single-editor).
  const [editing, setEditing] = useState<DocumentSummary | null>(null);
  // A file0 document open read-only (the viewer), or picked from the deep-link but
  // not yet View-vs-Edit resolved (so "open a PDF" is never a dead reader).
  const [viewing, setViewing] = useState<SuiteDoc | null>(null);
  const [choice, setChoice] = useState<SuiteDoc | null>(null);
  const [ocrEnabled, setOcrEnabled] = useState(false);

  // Hold (and heartbeat) the edit lease while a document is open in the editor, and
  // release it when the editor closes or switches documents — file0's lease is 60s,
  // so a 30s heartbeat keeps it; the cleanup runs on every change of `editing`.
  useEffect(() => {
    if (!editing) return;
    const id = editing.id;
    const h = window.setInterval(() => {
      void fetch(`/v1/file0/documents/${id}/lock`, { method: "POST", credentials: "include" });
    }, 30000);
    return () => {
      window.clearInterval(h);
      void fetch(`/v1/file0/documents/${id}/lock`, { method: "DELETE", credentials: "include" });
    };
  }, [editing]);

  // Deployment capabilities (OCR is off unless the operator provisioned models).
  useEffect(() => {
    capabilities().then((c) => setOcrEnabled(c.ocr)).catch(() => setOcrEnabled(false));
  }, []);

  const refresh = useCallback(async () => {
    const { data } = await api.GET("/v1/documents");
    setDocs(data ?? []);
    return data ?? [];
  }, []);
  useEffect(() => {
    refresh();
  }, [refresh]);

  // Open a document in the editor, editing the file0 document in place: take its
  // edit lock, then load its real metadata (version/page count) to seed the editor.
  // A 409 means another editor holds it — fall back to the read-only viewer rather
  // than clobbering them; a non-PDF or unreadable document does the same.
  const openForEdit = useCallback(async (id: string, title?: string) => {
    setChoice(null);
    const lock = await fetch(`/v1/file0/documents/${id}/lock`, {
      method: "POST",
      credentials: "include",
    });
    if (!lock.ok) {
      setViewing({ id, title: title ?? id, created_at: "" });
      return;
    }
    const { data } = await api.GET("/v1/documents/{id}", { params: { path: { id } } });
    if (data) {
      setEditing(data);
    } else {
      await fetch(`/v1/file0/documents/${id}/lock`, { method: "DELETE", credentials: "include" });
      setViewing({ id, title: title ?? id, created_at: "" });
    }
  }, []);

  // Leaving the editor: clearing `editing` releases the lock (effect cleanup) and
  // refreshes the library. Each command already persisted to file0, so there is no
  // separate save.
  const closeEdit = useCallback(() => {
    setEditing(null);
    void refresh();
  }, [refresh]);

  // Deep-link: the shell routes "open a PDF that lives in file0" here as
  // `/app/?open=<file0-doc-id>` (see id0.rs `enter`). Resolve the document's title
  // and offer View vs Edit (never a dead reader), then strip the param so a reload
  // doesn't re-trigger it.
  useEffect(() => {
    const id = new URLSearchParams(window.location.search).get("open");
    if (!id) return;
    window.history.replaceState(null, "", window.location.pathname);
    let live = true;
    fetch("/v1/documents", { credentials: "include" })
      .then((r) => (r.ok ? (r.json() as Promise<DocumentSummary[]>) : []))
      .then((items) => {
        if (!live) return;
        const found = items.find((d) => d.id === id);
        setChoice({ id, title: found?.title ?? id, created_at: "" });
      })
      .catch(() => live && setChoice({ id, title: id, created_at: "" }));
    return () => {
      live = false;
    };
  }, []);

  async function signOut() {
    await api.POST("/v1/auth/logout");
    onSignOut();
  }

  return (
    <div className="app">
      {!EMBEDDED && (
        <SuiteHeader
          product=""
          brand={<Wordmark />}
          apps={APPS}
          current="pdf0"
          user={{ name: email || t("Account"), email: email || undefined }}
          onSignOut={signOut}
        />
      )}
      {/* Standalone only: the suite shell owns the account chrome + language setting. */}
      {!EMBEDDED && (
        <div className="locale-bar" style={{ display: "flex", justifyContent: "flex-end", padding: "4px 8px" }}>
          <LocalePicker className="locale-picker" />
        </div>
      )}
      {editing ? (
        <Editor
          key={editing.id}
          doc={editing}
          ocrEnabled={ocrEnabled}
          onBack={closeEdit}
          onChanged={refresh}
          onOpenDoc={(id) => void openForEdit(id)}
        />
      ) : viewing ? (
        <FileViewer doc={viewing} onBack={() => setViewing(null)} />
      ) : choice ? (
        <OpenChoice
          doc={choice}
          onView={() => {
            const d = choice;
            setChoice(null);
            setViewing(d);
          }}
          onEdit={() => void openForEdit(choice.id, choice.title)}
          onCancel={() => setChoice(null)}
        />
      ) : (
        <Library
          docs={docs}
          onEdit={(id, title) => void openForEdit(id, title)}
          onView={(d) => setViewing(d)}
          onRefresh={refresh}
        />
      )}
    </div>
  );
}

function Library({
  docs,
  onEdit,
  onView,
  onRefresh,
}: {
  docs: DocumentSummary[];
  onEdit: (id: string, title?: string) => void;
  onView: (doc: SuiteDoc) => void;
  onRefresh: () => Promise<DocumentSummary[]>;
}) {
  const [busy, setBusy] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);

  async function upload(file: File) {
    setBusy(true);
    try {
      const created = await api.POST("/v1/documents/import", {
        body: (await file.arrayBuffer()) as unknown as never,
        headers: { "content-type": "application/pdf", "x-filename": file.name },
      });
      await onRefresh();
      const id = (created.data as { id?: string } | undefined)?.id;
      if (id) onEdit(id, file.name);
    } finally {
      setBusy(false);
    }
  }

  const importAction = (
    <>
      <input
        ref={fileRef}
        type="file"
        accept="application/pdf,.pdf"
        hidden
        onChange={(e) => e.target.files?.[0] && upload(e.target.files[0])}
      />
      <div className="ui-backstage-actions">
        <Button variant="primary" loading={busy} onClick={() => fileRef.current?.click()}>
          <Icon name="upload" /> {t("Import a PDF")}
        </Button>
      </div>
    </>
  );

  // The library is file0's — pdf0 keeps no store of its own (store retirement,
  // 0-contrib content-plane 1d). Each row opens in the full editor (edit in place)
  // or the read-only viewer.
  const library =
    docs.length === 0 ? (
      <p className="empty">{t("No documents in the suite library yet.")}</p>
    ) : (
      <section className="library-suite">
        <ul className="doclist">
          {docs.map((d) => (
            <li key={d.id}>
              <button className="doclist-open" onClick={() => onEdit(d.id, d.title)}>
                <Icon name="doc" className="doclist-ic" />
                <span className="doclist-main">
                  <span className="doclist-title">{d.title}</span>
                </span>
              </button>
              <Button variant="ghost" onClick={() => onView({ id: d.id, title: d.title, created_at: d.created_at })}>
                {t("View")}
              </Button>
              <Button variant="primary" onClick={() => onEdit(d.id, d.title)}>
                {t("Edit")}
              </Button>
            </li>
          ))}
        </ul>
      </section>
    );

  return (
    <Backstage
      product={t("pdf0")}
      accent="#dc2626"
      greeting={<CyclingGreeting />}
      sections={[{ key: "library", label: t("Library") }]}
      active="library"
      onSelect={() => {}}
    >
      <BackstageSectionHead title={t("Import")} />
      {importAction}
      <BackstageSectionHead title={t("Suite library")} />
      {library}
    </Backstage>
  );
}

type SuiteDoc = { id: string; title: string; created_at: string };

// The View-vs-Edit choice shown when a file0 document is opened from the shell
// deep-link, so "open a PDF from file0" lands on intent, never a dead reader.
function OpenChoice({
  doc,
  onView,
  onEdit,
  onCancel,
}: {
  doc: SuiteDoc;
  onView: () => void;
  onEdit: () => void;
  onCancel: () => void;
}) {
  return (
    <main className="file0-choice">
      <div className="file0-choice-card">
        <Icon name="doc" className="file0-choice-ic" />
        <h2 className="file0-choice-title">{doc.title}</h2>
        <p className="file0-choice-sub">{t("Suite library (file0)")}</p>
        <div className="file0-choice-actions">
          <Button variant="ghost" onClick={onView}>
            {t("View")}
          </Button>
          <Button variant="primary" onClick={onEdit}>
            {t("Edit / annotate")}
          </Button>
        </div>
        <Button variant="ghost" onClick={onCancel}>
          {t("Cancel")}
        </Button>
      </div>
    </main>
  );
}

// Read-only viewer for a document that lives in file0 (the content plane), rendered
// in place over the page images file0 serves — no copy into pdf0's store. This is
// the "View" choice; "Edit / annotate" opens the full editor on a working copy
// (see startEdit / `/v1/file0/documents/{id}/open`).
function FileViewer({ doc, onBack }: { doc: SuiteDoc; onBack: () => void }) {
  const [info, setInfo] = useState<{ count: number; fingerprint: string } | null>(null);
  const [err, setErr] = useState(false);
  useEffect(() => {
    let live = true;
    fetch(`/v1/file0/documents/${doc.id}/pages`, { credentials: "include" })
      .then((r) => (r.ok ? r.json() : Promise.reject(new Error("open"))))
      .then((d) => {
        if (live) setInfo(d as { count: number; fingerprint: string });
      })
      .catch(() => live && setErr(true));
    return () => {
      live = false;
    };
  }, [doc.id]);

  return (
    <main className="file0-viewer">
      <div className="file0-viewer-bar">
        <IconButton icon={<Icon name="pagePrev" />} label={t("Back")} onClick={onBack} />
        <span className="file0-viewer-title">{doc.title}</span>
        <span className="file0-viewer-sub">{t("Suite library (file0)")}</span>
      </div>
      {err ? (
        <p className="empty">{t("Couldn't open this document.")}</p>
      ) : !info ? (
        <div className="empty">
          <Spinner size={22} /> <span>{t("Loading…")}</span>
        </div>
      ) : (
        <div className="file0-pages">
          {Array.from({ length: info.count }, (_, i) => i + 1).map((n) => (
            <img
              key={n}
              className="file0-page"
              alt={tn("Page {n}", "Page {n}", n, { n })}
              src={`/v1/file0/documents/${doc.id}/pages/${n}?dpi=144&v=${encodeURIComponent(
                info.fingerprint,
              )}`}
            />
          ))}
        </div>
      )}
    </main>
  );
}

type Toast = { text: string; tone: "ok" | "warn" } | null;

function Editor({ doc, ocrEnabled, onBack, onChanged, onOpenDoc }: { doc: DocumentSummary; ocrEnabled: boolean; onBack: () => void; onChanged: () => void; onOpenDoc: (id: string) => void }) {
  const [version, setVersion] = useState(doc.version);
  const [pageCount, setPageCount] = useState(doc.page_count);
  const [page, setPage] = useState(1);
  const [zoom, setZoom] = useState(1);
  const [mode, setMode] = useState<ToolMode>("select");
  const [tab, setTab] = useState("Home");
  const [busy, setBusy] = useState(false);
  const [dialog, setDialog] = useState<DialogSpec | null>(null);
  const [panel, setPanel] = useState<"none" | "info" | "find" | "share" | "tools" | "bookmarks" | "comments" | "forms" | "compare" | "signatures" | "prepress" | "ocr">("none");
  const [overview, setOverview] = useState<Overview | null>(null);
  const [toast, setToast] = useState<Toast>(null);
  const fileRef = useRef<HTMLInputElement>(null);

  const refreshPages = useCallback(async () => {
    const info = await pageInfo(doc.id);
    if (info) {
      setPageCount(info.count);
      setVersion(info.version);
      setPage((p) => Math.min(Math.max(1, p), info.count));
    }
  }, [doc.id]);

  const loadOverview = useCallback(async () => {
    setOverview(await inspect(doc.id));
  }, [doc.id]);

  useEffect(() => {
    loadOverview();
  }, [loadOverview]);

  const flash = (text: string, tone: "ok" | "warn" = "ok") => {
    setToast({ text, tone });
    window.setTimeout(() => setToast(null), 3200);
  };

  /** Run a sequence of engine tools, threading the version so each write builds
   *  on the last. Surfaces the engine's own message on an honest refusal. */
  const runCmds = useCallback(
    async (cmds: Cmd[], note?: string) => {
      if (cmds.length === 0) {
        flash(t("Nothing to change."));
        return;
      }
      setBusy(true);
      let v = version;
      let changedAny = false;
      let failure: string | null = null;
      try {
        for (const c of cmds) {
          const out = await runTool(doc.id, c.tool, c.params, v);
          if (!out.ok) {
            failure = out.message ?? t("The engine refused that command.");
            break;
          }
          v = out.version;
          changedAny = changedAny || out.changed;
        }
      } catch (e) {
        failure = e instanceof CommandFailed ? e.message : t("The command could not be run.");
      }
      setVersion(v);
      if (changedAny) {
        await refreshPages();
        await loadOverview();
        onChanged();
      }
      setBusy(false);
      if (failure) flash(failure, "warn");
      else if (changedAny) flash(note ?? t("Done."));
      else flash(t("No change was made."));
    },
    [doc.id, version, refreshPages, loadOverview, onChanged],
  );

  /** Build an engine tool's params from a ribbon item (page scope + move delta)
   *  and run it. */
  const runItem = useCallback(
    (item: Extract<RibbonItem, { kind: "tool" | "choices" }>, extra?: RunExtra) => {
      const params: Record<string, unknown> = { ...(item.kind === "tool" ? item.params : {}), ...(extra?.params ?? {}) };
      if (item.scope === "selected") params.pages = [page];
      if (item.kind === "tool" && item.delta) {
        const to = Math.min(Math.max(1, page + item.delta), pageCount);
        if (to === page) {
          flash(t("Already at the end."));
          return;
        }
        params.pages = [page];
        params.to = to;
      }
      const note =
        item.kind === "tool" && item.destructive
          ? t("{label} — done.", { label: t(item.label) })
          : t("{label} applied.", { label: t(item.label).replace(/…$/, "") });
      runCmds([{ tool: item.tool, params }], note);
    },
    [page, pageCount, runCmds],
  );

  const triggerDownload = (format?: string) => {
    const a = document.createElement("a");
    a.href = downloadUrl(doc.id, format);
    a.rel = "noopener";
    document.body.appendChild(a);
    a.click();
    a.remove();
  };

  async function importOver(file: File) {
    // Import creates a NEW document; the editor stays on the current one and the
    // library refreshes so the new one is listed.
    setBusy(true);
    try {
      await api.POST("/v1/documents/import", {
        body: (await file.arrayBuffer()) as unknown as never,
        headers: { "content-type": "application/pdf", "x-filename": file.name },
      });
      onChanged();
      flash(t("Imported — find it in your documents."));
    } finally {
      setBusy(false);
    }
  }

  const onRun = useCallback(
    (item: RibbonItem, extra?: RunExtra) => {
      switch (item.kind) {
        case "tool":
        case "choices":
          runItem(item, extra);
          break;
        case "dialog":
          setDialog({ kind: item.dialog });
          break;
        case "mode":
          setMode((m) => (m === item.mode ? "select" : item.mode));
          break;
        case "download":
          triggerDownload(extra?.format);
          break;
        case "action":
          if (item.action === "import") fileRef.current?.click();
          else if (item.action === "info") setPanel((p) => (p === "info" ? "none" : "info"));
          else if (item.action === "find") setPanel((p) => (p === "find" ? "none" : "find"));
          else if (item.action === "share") setPanel((p) => (p === "share" ? "none" : "share"));
          else if (item.action === "tools") setPanel((p) => (p === "tools" ? "none" : "tools"));
          else if (item.action === "bookmarks") setPanel((p) => (p === "bookmarks" ? "none" : "bookmarks"));
          else if (item.action === "comments") setPanel((p) => (p === "comments" ? "none" : "comments"));
          else if (item.action === "forms") setPanel((p) => (p === "forms" ? "none" : "forms"));
          else if (item.action === "compare") setPanel((p) => (p === "compare" ? "none" : "compare"));
          else if (item.action === "signatures") setPanel((p) => (p === "signatures" ? "none" : "signatures"));
          else if (item.action === "prepress") setPanel((p) => (p === "prepress" ? "none" : "prepress"));
          else if (item.action === "ocr") setPanel((p) => (p === "ocr" ? "none" : "ocr"));
          break;
      }
    },
    [runItem],
  );

  return (
    <div className="editor">
      <input ref={fileRef} type="file" accept="application/pdf,.pdf" hidden onChange={(e) => e.target.files?.[0] && importOver(e.target.files[0])} />
      <div className="editor-topbar">
        <IconButton icon={<Icon name="pagePrev" />} label={t("Back to documents")} onClick={onBack} />
        <span className="editor-title" title={doc.title}>
          {doc.title}
        </span>
        {busy && <Spinner size={16} />}
      </div>

      <Ribbon tab={tab} onTab={setTab} mode={mode} busy={busy} hasDoc ocrEnabled={ocrEnabled} onRun={onRun} />

      <div className="editor-body">
        <ThumbRail docId={doc.id} pageCount={pageCount} version={version} current={page} onSelect={setPage} onPageTool={(tool, p, params) => runCmds([{ tool, params: { ...params, pages: [p] } }], t("Page updated."))} busy={busy} />

        <section className="stage">
          <PageCanvas
            docId={doc.id}
            page={page}
            version={version}
            zoom={zoom}
            mode={mode}
            onRedact={(rect) => runCmds([{ tool: "redact_mark", params: { page, rect } }], t("Redaction marked — use Review ▸ Apply to burn it in."))}
            onTextPoint={(pt) => setDialog({ kind: "addText", point: { page, x: pt.x, y: pt.y } })}
          />
          <div className="stage-toolbar">
            <div className="pager">
              <IconButton size="sm" icon={<Icon name="pageFirst" />} label={t("First page")} disabled={page <= 1} onClick={() => setPage(1)} />
              <IconButton size="sm" icon={<Icon name="pagePrev" />} label={t("Previous page")} disabled={page <= 1} onClick={() => setPage((p) => p - 1)} />
              <span className="pager-count">
                {page} / {pageCount}
              </span>
              <IconButton size="sm" icon={<Icon name="pageNext" />} label={t("Next page")} disabled={page >= pageCount} onClick={() => setPage((p) => p + 1)} />
              <IconButton size="sm" icon={<Icon name="pageLast" />} label={t("Last page")} disabled={page >= pageCount} onClick={() => setPage(pageCount)} />
            </div>
            <Tabs
              variant="segmented"
              label={t("Tool")}
              value={mode}
              onValueChange={(m) => setMode(m as ToolMode)}
              items={[
                { value: "select", label: t("Select") },
                { value: "redact", label: t("Redact") },
                { value: "text", label: t("Add text") },
              ]}
            />
            <div className="zoomer">
              <IconButton size="sm" icon={<Icon name="zoomOut" />} label={t("Zoom out")} disabled={zoom <= 0.3} onClick={() => setZoom((z) => Math.max(0.3, +(z - 0.15).toFixed(2)))} />
              <button className="zoom-reset" onClick={() => setZoom(1)}>
                {Math.round(zoom * 100)}%
              </button>
              <IconButton size="sm" icon={<Icon name="zoomIn" />} label={t("Zoom in")} disabled={zoom >= 3} onClick={() => setZoom((z) => Math.min(3, +(z + 0.15).toFixed(2)))} />
            </div>
          </div>
        </section>

        {panel === "info" && <InfoPanel overview={overview} doc={doc} onClose={() => setPanel("none")} />}
        {panel === "find" && <FindPanel docId={doc.id} onJump={(p) => setPage(p)} onClose={() => setPanel("none")} />}
        {panel === "share" && <SharePanel docId={doc.id} onClose={() => setPanel("none")} onFlash={flash} />}
        {panel === "tools" && (
          <ToolExplorer
            docId={doc.id}
            version={version}
            currentPage={page}
            onClose={() => setPanel("none")}
            onDidWrite={(v) => {
              setVersion(v);
              refreshPages();
              loadOverview();
              onChanged();
            }}
          />
        )}
        {panel === "bookmarks" && (
          <BookmarksPanel
            docId={doc.id}
            version={version}
            currentPage={page}
            pageCount={pageCount}
            onJump={(p) => setPage(p)}
            onClose={() => setPanel("none")}
            onDidWrite={(v) => {
              setVersion(v);
              onChanged();
            }}
          />
        )}
        {panel === "comments" && (
          <CommentsPanel
            docId={doc.id}
            version={version}
            currentPage={page}
            onJump={(p) => setPage(p)}
            onClose={() => setPanel("none")}
            onDidWrite={(v) => {
              setVersion(v);
              refreshPages();
              onChanged();
            }}
          />
        )}
        {panel === "forms" && (
          <FormsPanel
            docId={doc.id}
            version={version}
            onJump={(p) => setPage(p)}
            onClose={() => setPanel("none")}
            onDidWrite={(v) => {
              setVersion(v);
              refreshPages();
              onChanged();
            }}
          />
        )}
        {panel === "compare" && (
          <ComparePanel
            docId={doc.id}
            docTitle={doc.title}
            onOpenDoc={onOpenDoc}
            onClose={() => setPanel("none")}
          />
        )}
        {panel === "signatures" && (
          <SignaturesPanel
            docId={doc.id}
            version={version}
            onJump={(p) => setPage(p)}
            onClose={() => setPanel("none")}
          />
        )}
        {panel === "prepress" && (
          <PrepressPanel
            docId={doc.id}
            version={version}
            onJump={(p) => setPage(p)}
            onClose={() => setPanel("none")}
            onDidWrite={(v) => {
              setVersion(v);
              refreshPages();
              onChanged();
            }}
          />
        )}
        {panel === "ocr" && (
          <OcrPanel
            docId={doc.id}
            version={version}
            onClose={() => setPanel("none")}
            onDidWrite={(v) => {
              setVersion(v);
              refreshPages();
              onChanged();
            }}
          />
        )}
      </div>

      {dialog && (
        <EditDialog
          spec={dialog}
          pageCount={pageCount}
          currentPage={page}
          overview={overview}
          onClose={() => setDialog(null)}
          onSubmit={(cmds) => {
            setDialog(null);
            runCmds(cmds);
          }}
        />
      )}

      {toast && (
        <div className={`toast toast--${toast.tone}`} role="status">
          {toast.text}
        </div>
      )}
    </div>
  );
}

function ThumbRail({
  docId,
  pageCount,
  version,
  current,
  onSelect,
  onPageTool,
  busy,
}: {
  docId: string;
  pageCount: number;
  version: number;
  current: number;
  onSelect: (page: number) => void;
  onPageTool: (tool: string, page: number, params?: Record<string, unknown>) => void;
  busy: boolean;
}) {
  return (
    <aside className="rail" aria-label={t("Pages")}>
      {Array.from({ length: pageCount }, (_, i) => i + 1).map((p) => (
        <div key={p} className={`thumb${p === current ? " is-current" : ""}`}>
          <button className="thumb-btn" onClick={() => onSelect(p)} aria-current={p === current ? "page" : undefined}>
            <img loading="lazy" alt={t("Page {n}", { n: p })} src={pageImageUrl(docId, p, THUMB_DPI, version)} />
          </button>
          <span className="thumb-n">{p}</span>
          <div className="thumb-actions">
            <IconButton size="sm" icon={<Icon name="rotateCw" />} label={t("Rotate page {n}", { n: p })} disabled={busy} onClick={() => onPageTool("page_rotate", p, { degrees: 90 })} />
            <IconButton size="sm" icon={<Icon name="duplicate" />} label={t("Duplicate page {n}", { n: p })} disabled={busy} onClick={() => onPageTool("page_duplicate", p)} />
            <IconButton size="sm" icon={<Icon name="trash" />} label={t("Delete page {n}", { n: p })} disabled={busy || pageCount <= 1} onClick={() => onPageTool("page_delete", p)} />
          </div>
        </div>
      ))}
    </aside>
  );
}

function PageCanvas({
  docId,
  page,
  version,
  zoom,
  mode,
  onRedact,
  onTextPoint,
}: {
  docId: string;
  page: number;
  version: number;
  zoom: number;
  mode: ToolMode;
  onRedact: (rect: [number, number, number, number]) => void;
  onTextPoint: (pt: { x: number; y: number }) => void;
}) {
  const imgRef = useRef<HTMLImageElement>(null);
  const [nat, setNat] = useState<{ w: number; h: number } | null>(null);
  const [drag, setDrag] = useState<{ x0: number; y0: number; x1: number; y1: number } | null>(null);

  // CSS width at 96dpi-equivalent, scaled by zoom; null until the image loads.
  const baseW = nat ? (nat.w * 96) / RENDER_DPI : null;
  const width = baseW != null ? baseW * zoom : undefined;

  const toPoints = (clientX: number, clientY: number) => {
    const img = imgRef.current;
    if (!img || !nat) return null;
    const r = img.getBoundingClientRect();
    const Pw = (nat.w * 72) / RENDER_DPI;
    const Ph = (nat.h * 72) / RENDER_DPI;
    const x = ((clientX - r.left) / r.width) * Pw;
    const y = ((clientY - r.top) / r.height) * Ph;
    return { x: Math.max(0, Math.min(Pw, x)), y: Math.max(0, Math.min(Ph, y)) };
  };

  const cssPoint = (clientX: number, clientY: number) => {
    const img = imgRef.current;
    if (!img) return { x: 0, y: 0 };
    const r = img.getBoundingClientRect();
    return { x: clientX - r.left, y: clientY - r.top };
  };

  const onPointerDown = (e: React.PointerEvent) => {
    if (mode === "text") {
      const pt = toPoints(e.clientX, e.clientY);
      if (pt) onTextPoint(pt);
      return;
    }
    if (mode === "redact") {
      (e.target as Element).setPointerCapture?.(e.pointerId);
      const c = cssPoint(e.clientX, e.clientY);
      setDrag({ x0: c.x, y0: c.y, x1: c.x, y1: c.y });
    }
  };
  const onPointerMove = (e: React.PointerEvent) => {
    if (mode === "redact" && drag) {
      const c = cssPoint(e.clientX, e.clientY);
      setDrag({ ...drag, x1: c.x, y1: c.y });
    }
  };
  const onPointerUp = () => {
    if (mode === "redact" && drag) {
      const img = imgRef.current;
      if (img && nat && Math.abs(drag.x1 - drag.x0) > 3 && Math.abs(drag.y1 - drag.y0) > 3) {
        const r = img.getBoundingClientRect();
        const Pw = (nat.w * 72) / RENDER_DPI;
        const Ph = (nat.h * 72) / RENDER_DPI;
        const toX = (css: number) => (css / r.width) * Pw;
        const toY = (css: number) => (css / r.height) * Ph;
        const x0 = toX(Math.min(drag.x0, drag.x1));
        const x1 = toX(Math.max(drag.x0, drag.x1));
        const y0 = toY(Math.min(drag.y0, drag.y1));
        const y1 = toY(Math.max(drag.y0, drag.y1));
        onRedact([Math.round(x0), Math.round(y0), Math.round(x1), Math.round(y1)]);
      }
      setDrag(null);
    }
  };

  return (
    <div className={`canvas-scroll mode-${mode}`}>
      <div className="page-stage" style={{ width }}>
        <img
          ref={imgRef}
          className="page-img"
          key={`${page}-${version}`}
          alt={t("Page {n}", { n: page })}
          src={pageImageUrl(docId, page, RENDER_DPI, version)}
          onLoad={(e) => setNat({ w: e.currentTarget.naturalWidth, h: e.currentTarget.naturalHeight })}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          draggable={false}
        />
        {mode === "redact" && drag && (
          <div
            className="redact-rect"
            style={{
              left: Math.min(drag.x0, drag.x1),
              top: Math.min(drag.y0, drag.y1),
              width: Math.abs(drag.x1 - drag.x0),
              height: Math.abs(drag.y1 - drag.y0),
            }}
          />
        )}
      </div>
    </div>
  );
}

function InfoPanel({ overview, doc, onClose }: { overview: Overview | null; doc: DocumentSummary; onClose: () => void }) {
  const rows: [string, string][] = [
    [t("Title"), (overview?.title as string) || doc.title],
    [t("Author"), (overview?.author as string) || "—"],
    [t("Subject"), (overview?.subject as string) || "—"],
    [t("Keywords"), (overview?.keywords as string) || "—"],
    [t("Pages"), String(overview?.pages ?? doc.page_count)],
    [t("Size"), `${(doc.byte_len / 1024).toFixed(0)} KB`],
    [t("Format"), doc.format.toUpperCase()],
  ];
  return (
    <aside className="side" aria-label={t("Document information")}>
      <div className="side-head">
        <h2>{t("Document info")}</h2>
        <IconButton size="sm" icon={<Icon name="close" />} label={t("Close")} onClick={onClose} />
      </div>
      <dl className="info-grid">
        {rows.map(([k, v]) => (
          <div key={k}>
            <dt>{k}</dt>
            <dd>{v}</dd>
          </div>
        ))}
      </dl>
    </aside>
  );
}

function FindPanel({ docId, onJump, onClose }: { docId: string; onJump: (page: number) => void; onClose: () => void }) {
  const [q, setQ] = useState("");
  const [results, setResults] = useState<FindMatch[] | null>(null);
  const [busy, setBusy] = useState(false);
  async function search(e: React.FormEvent) {
    e.preventDefault();
    if (!q.trim()) return;
    setBusy(true);
    try {
      setResults(await findText(docId, q.trim()));
    } finally {
      setBusy(false);
    }
  }
  return (
    <aside className="side" aria-label={t("Find text")}>
      <div className="side-head">
        <h2>{t("Find")}</h2>
        <IconButton size="sm" icon={<Icon name="close" />} label={t("Close")} onClick={onClose} />
      </div>
      <form onSubmit={search} className="find-form">
        <Field label={t("Search the document")}>{(p) => <TextField {...p} value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("Phrase to find")} />}</Field>
        <Button type="submit" variant="primary" loading={busy}>
          <Icon name="find" /> {t("Search")}
        </Button>
      </form>
      {results && (
        <div className="find-results">
          {results.length === 0 ? (
            <p className="empty">{t("No matches.")}</p>
          ) : (
            <ul>
              {results.map((m, i) => (
                <li key={i}>
                  <button onClick={() => onJump(m.page)}>
                    <span className="find-page">{t("p.{n}", { n: m.page })}</span>
                    <span className="find-snip">{m.text}</span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </aside>
  );
}

function SharePanel({ docId, onClose, onFlash }: { docId: string; onClose: () => void; onFlash: (t: string, tone?: "ok" | "warn") => void }) {
  const [userId, setUserId] = useState("");
  const [relation, setRelation] = useState("view");
  const [busy, setBusy] = useState(false);
  async function grant(e: React.FormEvent) {
    e.preventDefault();
    if (!userId.trim()) return;
    setBusy(true);
    try {
      const { error } = await api.POST("/v1/documents/{id}/grants", {
        params: { path: { id: docId } },
        body: { user_id: userId.trim(), relation },
      });
      if (error) onFlash(t("Could not share — check the user id."), "warn");
      else {
        onFlash(t("Shared."));
        setUserId("");
      }
    } finally {
      setBusy(false);
    }
  }
  return (
    <aside className="side" aria-label={t("Share document")}>
      <div className="side-head">
        <h2>{t("Share")}</h2>
        <IconButton size="sm" icon={<Icon name="close" />} label={t("Close")} onClick={onClose} />
      </div>
      <form onSubmit={grant} className="share-form">
        <Field label={t("User id")} hint={t("A user in your organisation.")}>
          {(p) => <TextField {...p} value={userId} onChange={(e) => setUserId(e.target.value)} />}
        </Field>
        <div className="dlg-row">
          <span className="dlg-row-label">{t("Access")}</span>
          <Select
            value={relation}
            onChange={setRelation}
            options={[
              { value: "view", label: t("Can view") },
              { value: "edit", label: t("Can edit") },
              { value: "manage", label: t("Can manage") },
            ]}
          />
        </div>
        <Button type="submit" variant="primary" loading={busy}>
          <Icon name="share" /> {t("Grant access")}
        </Button>
      </form>
    </aside>
  );
}

