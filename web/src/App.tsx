import { useCallback, useEffect, useRef, useState } from "react";
import { api, currentUser, type DocumentSummary } from "./api";

/// The pdf0 viewer: sign in, upload/import PDFs, list them, and view a document's
/// pages (rendered server-side to PNG) with download links. A minimal v0 surface
/// over the API — the full editing UI is a later slice.
export default function App() {
  const [authed, setAuthed] = useState<boolean | null>(null);

  useEffect(() => {
    currentUser().then((u) => setAuthed(u !== null));
  }, []);

  if (authed === null) return <main className="wrap">Loading…</main>;
  return authed ? <Workspace onSignOut={() => setAuthed(false)} /> : <SignIn onIn={() => setAuthed(true)} />;
}

function SignIn({ onIn }: { onIn: () => void }) {
  const [mode, setMode] = useState<"login" | "signup">("login");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [org, setOrg] = useState("");
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);
    if (mode === "login") {
      const { error } = await api.POST("/v1/auth/login", { body: { email, password } });
      if (error) return setError("Sign-in failed.");
    } else {
      const { error } = await api.POST("/v1/auth/signup", {
        body: { email, password, display_name: name || email, org_name: org || "My org" },
      });
      if (error) return setError("Sign-up failed.");
    }
    onIn();
  }

  return (
    <main className="wrap narrow">
      <h1>pdf0</h1>
      <p className="muted">Self-hostable, multi-tenant PDF service.</p>
      <form onSubmit={submit} className="card">
        <div className="tabs">
          <button type="button" className={mode === "login" ? "on" : ""} onClick={() => setMode("login")}>Sign in</button>
          <button type="button" className={mode === "signup" ? "on" : ""} onClick={() => setMode("signup")}>Create org</button>
        </div>
        {mode === "signup" && (
          <>
            <label>Your name<input value={name} onChange={(e) => setName(e.target.value)} /></label>
            <label>Organisation<input value={org} onChange={(e) => setOrg(e.target.value)} /></label>
          </>
        )}
        <label>Email<input type="email" value={email} onChange={(e) => setEmail(e.target.value)} required /></label>
        <label>Password<input type="password" value={password} onChange={(e) => setPassword(e.target.value)} required minLength={8} /></label>
        {error && <p className="error" role="alert">{error}</p>}
        <button type="submit" className="primary">{mode === "login" ? "Sign in" : "Create organisation"}</button>
      </form>
    </main>
  );
}

function Workspace({ onSignOut }: { onSignOut: () => void }) {
  const [docs, setDocs] = useState<DocumentSummary[]>([]);
  const [open, setOpen] = useState<DocumentSummary | null>(null);
  const [busy, setBusy] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);

  const refresh = useCallback(async () => {
    const { data } = await api.GET("/v1/documents");
    setDocs(data ?? []);
  }, []);
  useEffect(() => { refresh(); }, [refresh]);

  async function upload(file: File) {
    setBusy(true);
    try {
      await api.POST("/v1/documents/import", {
        // openapi-fetch passes the raw body through for octet-stream bodies.
        body: (await file.arrayBuffer()) as unknown as never,
        headers: { "content-type": "application/pdf", "x-filename": file.name },
      });
      await refresh();
    } finally {
      setBusy(false);
    }
  }

  async function signOut() {
    await api.POST("/v1/auth/logout");
    onSignOut();
  }

  if (open) return <Viewer doc={open} onBack={() => setOpen(null)} />;

  return (
    <main className="wrap">
      <header className="bar">
        <h1>pdf0</h1>
        <button onClick={signOut} className="ghost">Sign out</button>
      </header>
      <div className="card">
        <input
          ref={fileRef}
          type="file"
          accept="application/pdf,.pdf"
          hidden
          onChange={(e) => e.target.files?.[0] && upload(e.target.files[0])}
        />
        <button className="primary" disabled={busy} onClick={() => fileRef.current?.click()}>
          {busy ? "Uploading…" : "Import a PDF"}
        </button>
      </div>
      {docs.length === 0 ? (
        <p className="muted">No documents yet — import a PDF to begin.</p>
      ) : (
        <ul className="docs">
          {docs.map((d) => (
            <li key={d.id}>
              <button className="docrow" onClick={() => setOpen(d)}>
                <span className="title">{d.title}</span>
                <span className="meta">{d.page_count} page{d.page_count === 1 ? "" : "s"} · {(d.byte_len / 1024).toFixed(0)} KB</span>
              </button>
              <a className="ghost" href={`/v1/documents/${d.id}/download`}>PDF</a>
              <a className="ghost" href={`/v1/documents/${d.id}/download?format=docx`}>Word</a>
              <a className="ghost" href={`/v1/documents/${d.id}/download?format=txt`}>Text</a>
            </li>
          ))}
        </ul>
      )}
    </main>
  );
}

function Viewer({ doc, onBack }: { doc: DocumentSummary; onBack: () => void }) {
  const [info, setInfo] = useState<{ count: number; version: number } | null>(null);
  useEffect(() => {
    api.GET("/v1/documents/{id}/pages", { params: { path: { id: doc.id } } }).then(({ data }) =>
      setInfo(data ? { count: data.count, version: data.version } : null),
    );
  }, [doc.id]);

  return (
    <main className="wrap">
      <header className="bar">
        <button onClick={onBack} className="ghost">← Back</button>
        <h1 className="title">{doc.title}</h1>
        <a className="ghost" href={`/v1/documents/${doc.id}/download`}>Download</a>
      </header>
      {!info ? (
        <p className="muted">Rendering…</p>
      ) : (
        <div className="pages">
          {Array.from({ length: info.count }, (_, i) => i + 1).map((page) => (
            <img
              key={page}
              className="page"
              loading="lazy"
              alt={`Page ${page}`}
              src={`/v1/documents/${doc.id}/pages/${page}?dpi=150&v=${info.version}`}
            />
          ))}
        </div>
      )}
    </main>
  );
}
