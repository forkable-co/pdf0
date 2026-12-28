// The Bookmarks panel: a first-class navigation surface over the engine's
// bookmark tools. The Tool Explorer can run these too, but a tree you can click
// to jump, with inline add/rename/delete, is what navigation actually needs.
//
// Reads go through the non-writing path (readTool → engine.read); edits are
// version-threaded writes (bookmark_add / bookmark_rename / bookmark_delete). A
// bookmark's `path` is the 1-based position chain the engine uses to address it
// (e.g. [2, 1] = first child of the second top-level bookmark).

import { useCallback, useEffect, useState } from "react";
import { Button, Field, IconButton, TextField } from "@forkable-co/ui";
import { readTool, runTool, CommandFailed } from "./api";
import { Icon } from "./Icon";
import { t } from "./i18n";

type Bookmark = {
  path: number[];
  title: string;
  page?: number;
  open?: boolean;
  children?: Bookmark[];
};

export type BookmarksPanelProps = {
  docId: string;
  version: number;
  currentPage: number;
  pageCount: number;
  onJump: (page: number) => void;
  onClose: () => void;
  onDidWrite: (version: number) => void;
};

/** Read the whole bookmark outline, following the tool's pagination. */
async function loadBookmarks(docId: string): Promise<Bookmark[]> {
  const all: Bookmark[] = [];
  let offset = 0;
  for (let guard = 0; guard < 100; guard++) {
    const out = await readTool(docId, "bookmark_list", { offset });
    const r = (out.result ?? {}) as { bookmarks?: Bookmark[]; next?: number | null };
    if (Array.isArray(r.bookmarks)) all.push(...r.bookmarks);
    if (r.next == null) break;
    offset = r.next;
  }
  return all;
}

export function BookmarksPanel({ docId, version, currentPage, pageCount, onJump, onClose, onDidWrite }: BookmarksPanelProps) {
  const [tree, setTree] = useState<Bookmark[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [title, setTitle] = useState("");
  const [page, setPage] = useState(String(currentPage));
  const [editing, setEditing] = useState<{ path: number[]; title: string } | null>(null);

  const reload = useCallback(async () => {
    try {
      setTree(await loadBookmarks(docId));
      setError(null);
    } catch {
      setError(t("Couldn't load bookmarks."));
    }
  }, [docId]);

  useEffect(() => {
    reload();
  }, [reload]);

  /** Run a bookmark write, thread the version, reload the tree, surface refusals. */
  const write = useCallback(
    async (tool: string, params: Record<string, unknown>) => {
      setBusy(true);
      setError(null);
      try {
        const out = await runTool(docId, tool, params, version);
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
    },
    [docId, version, onDidWrite, reload],
  );

  async function add(e: React.FormEvent) {
    e.preventDefault();
    const n = Number(page);
    if (!title.trim() || !Number.isInteger(n) || n < 1 || n > pageCount) return;
    await write("bookmark_add", { title: title.trim(), page: n });
    setTitle("");
  }

  function renderNode(b: Bookmark) {
    const depth = Math.max(0, b.path.length - 1);
    const isEditing = editing && editing.path.join(".") === b.path.join(".");
    return (
      <li key={b.path.join(".")}>
        <div className="bm-row" style={{ paddingLeft: 8 + depth * 14 }}>
          {isEditing ? (
            <form
              className="bm-edit"
              onSubmit={(e) => {
                e.preventDefault();
                const nt = editing!.title.trim();
                setEditing(null);
                if (nt && nt !== b.title) write("bookmark_rename", { path: b.path, title: nt });
              }}
            >
              <TextField
                autoFocus
                value={editing!.title}
                onChange={(ev) => setEditing({ path: b.path, title: ev.target.value })}
                onKeyDown={(ev) => ev.key === "Escape" && setEditing(null)}
              />
              <IconButton size="sm" type="submit" icon={<Icon name="apply" />} label={t("Save title")} />
            </form>
          ) : (
            <>
              <button
                className="bm-title"
                disabled={b.page == null}
                title={b.page != null ? t("Go to page {n}", { n: b.page }) : t("No target page")}
                onClick={() => b.page != null && onJump(b.page)}
              >
                <Icon name="bookmark" className="bm-ic" />
                <span className="bm-text">{b.title || t("(untitled)")}</span>
                {b.page != null && <span className="bm-page">{t("p.{n}", { n: b.page })}</span>}
              </button>
              <span className="bm-actions">
                <IconButton size="sm" icon={<Icon name="addText" />} label={t("Rename {title}", { title: b.title })} disabled={busy} onClick={() => setEditing({ path: b.path, title: b.title })} />
                <IconButton size="sm" icon={<Icon name="trash" />} label={t("Delete {title}", { title: b.title })} disabled={busy} onClick={() => write("bookmark_delete", { path: b.path })} />
              </span>
            </>
          )}
        </div>
        {b.children && b.children.length > 0 && <ul className="bm-children">{b.children.map(renderNode)}</ul>}
      </li>
    );
  }

  return (
    <aside className="side bm" aria-label={t("Bookmarks")}>
      <div className="side-head">
        <h2>{t("Bookmarks")}</h2>
        <IconButton size="sm" icon={<Icon name="close" />} label={t("Close")} onClick={onClose} />
      </div>

      <form className="bm-add" onSubmit={add}>
        <Field label={t("New bookmark")}>{(p) => <TextField {...p} value={title} onChange={(e) => setTitle(e.target.value)} placeholder={t("Title")} />}</Field>
        <div className="bm-add-row">
          <Field label={t("Page")}>{(p) => <TextField {...p} type="number" min={1} max={pageCount} value={page} onChange={(e) => setPage(e.target.value)} />}</Field>
          <Button type="submit" variant="primary" loading={busy} disabled={!title.trim()}>{t("Add")}</Button>
        </div>
      </form>

      {error && <p className="bm-error" role="alert">{error}</p>}

      {tree == null ? (
        <p className="empty">{t("Loading…")}</p>
      ) : tree.length === 0 ? (
        <p className="empty">{t("No bookmarks yet.")}</p>
      ) : (
        <ul className="bm-tree">{tree.map(renderNode)}</ul>
      )}
    </aside>
  );
}
