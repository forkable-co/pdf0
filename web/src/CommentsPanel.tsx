// The Comments panel: a review surface over the engine's annotation tools. Lists
// every comment, jumps to its page, and lets you set a review status, reply,
// delete, and drop a quick note. Visual placement of shaped annotations stays in
// the Tool Explorer / canvas; this is the list-and-review workflow.
//
// Reads via engine.read (comment_list); edits are version-threaded writes
// (comment_add / comment_set_status / comment_reply / comment_delete), each
// comment addressed by its `id` from comment_list.

import { useCallback, useEffect, useState } from "react";
import { Button, Field, IconButton, Select, TextField, Textarea } from "@forkable-co/ui";
import { readTool, runTool, CommandFailed } from "./api";
import { Icon } from "./Icon";
import { t } from "./i18n";

type Reply = { contents?: string; text?: string; author?: string; status?: string };
type Comment = {
  id?: string;
  page?: number;
  index?: number;
  type?: string;
  author?: string;
  /** comment_list returns the body as `contents` (older shapes used `text`). */
  contents?: string;
  text?: string;
  status?: string | null;
  replies?: Reply[];
};

const STATUSES = ["none", "accepted", "rejected", "cancelled", "completed"];

export type CommentsPanelProps = {
  docId: string;
  version: number;
  currentPage: number;
  onJump: (page: number) => void;
  onClose: () => void;
  onDidWrite: (version: number) => void;
};

async function loadComments(docId: string): Promise<Comment[]> {
  const out = await readTool(docId, "comment_list", {});
  const r = (out.result ?? {}) as { comments?: Comment[] };
  if (Array.isArray(r.comments)) return r.comments;
  if (Array.isArray(out.result)) return out.result as Comment[];
  return [];
}

export function CommentsPanel({ docId, version, currentPage, onJump, onClose, onDidWrite }: CommentsPanelProps) {
  const [comments, setComments] = useState<Comment[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  const [replyTo, setReplyTo] = useState<string | null>(null);
  const [replyText, setReplyText] = useState("");

  const reload = useCallback(async () => {
    try {
      setComments(await loadComments(docId));
      setError(null);
    } catch {
      setError(t("Couldn't load comments."));
    }
  }, [docId]);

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
        else {
          if (out.changed) onDidWrite(out.version);
          await reload();
        }
        return out.ok;
      } catch (e) {
        setError(e instanceof CommandFailed ? e.message : t("The command could not be run."));
        return false;
      } finally {
        setBusy(false);
      }
    },
    [docId, version, onDidWrite, reload],
  );

  async function addNote(e: React.FormEvent) {
    e.preventDefault();
    if (!note.trim()) return;
    // A sticky note near the top-left of the current page (72pt = 1in in). Move or
    // restyle it with the comment tools in All tools.
    const ok = await write("comment_add", { page: currentPage, type: "note", at: [72, 72], contents: note.trim() });
    if (ok) setNote("");
  }

  async function sendReply(id: string) {
    if (!replyText.trim()) return;
    const ok = await write("comment_reply", { id, text: replyText.trim() });
    if (ok) {
      setReplyTo(null);
      setReplyText("");
    }
  }

  return (
    <aside className="side cm" aria-label={t("Comments")}>
      <div className="side-head">
        <h2>{t("Comments")}</h2>
        <IconButton size="sm" icon={<Icon name="close" />} label={t("Close")} onClick={onClose} />
      </div>

      <form className="cm-add" onSubmit={addNote}>
        <Field label={t("New note on page {n}", { n: currentPage })}>
          {(p) => <Textarea {...p} rows={2} value={note} onChange={(e) => setNote(e.target.value)} placeholder={t("Write a note…")} />}
        </Field>
        <Button type="submit" variant="primary" loading={busy} disabled={!note.trim()}>{t("Add note")}</Button>
      </form>

      {error && <p className="cm-error" role="alert">{error}</p>}

      {comments == null ? (
        <p className="empty">{t("Loading…")}</p>
      ) : comments.length === 0 ? (
        <p className="empty">{t("No comments yet.")}</p>
      ) : (
        <ul className="cm-list">
          {comments.map((c, i) => {
            const id = c.id ?? "";
            return (
              <li key={id || i} className="cm-item">
                <div className="cm-top">
                  <button className="cm-jump" disabled={c.page == null} onClick={() => c.page != null && onJump(c.page)} title={c.page != null ? t("Go to page {n}", { n: c.page }) : undefined}>
                    <span className="cm-type">{c.type ?? "comment"}</span>
                    {c.page != null && <span className="cm-page">{t("p.{n}", { n: c.page })}</span>}
                  </button>
                  <IconButton size="sm" icon={<Icon name="trash" />} label={t("Delete comment")} disabled={busy || !id} onClick={() => id && write("comment_delete", { id })} />
                </div>
                {c.author && <p className="cm-author">{c.author}</p>}
                {(c.contents || c.text) && <p className="cm-text">{c.contents || c.text}</p>}
                {c.replies && c.replies.length > 0 && (
                  <ul className="cm-replies">
                    {c.replies.map((r, ri) => (
                      <li key={ri}>
                        <span className="cm-reply-author">{r.author || t("Reply")}:</span> {r.contents || r.text}
                      </li>
                    ))}
                  </ul>
                )}
                <div className="cm-row2">
                  <Select
                    ariaLabel={t("Review status")}
                    variant="ghost"
                    // The engine reports status capitalised ("Accepted"); match case-insensitively.
                    value={STATUSES.includes((c.status ?? "").toLowerCase()) ? (c.status ?? "").toLowerCase() : "none"}
                    onChange={(s) => id && write("comment_set_status", { id, status: s })}
                    disabled={busy || !id}
                    options={STATUSES.map((s) => ({ value: s, label: s }))}
                  />
                  <Button variant="ghost" size="sm" disabled={busy || !id} onClick={() => setReplyTo(replyTo === id ? null : id)}>{t("Reply")}</Button>
                </div>
                {replyTo === id && (
                  <form className="cm-reply-form" onSubmit={(e) => { e.preventDefault(); sendReply(id); }}>
                    <TextField autoFocus value={replyText} onChange={(e) => setReplyText(e.target.value)} placeholder={t("Reply…")} />
                    <Button type="submit" variant="primary" size="sm" loading={busy} disabled={!replyText.trim()}>{t("Send")}</Button>
                  </form>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </aside>
  );
}
