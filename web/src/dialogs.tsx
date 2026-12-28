// Parameter dialogs for the pdf0 ribbon: each collects one engine tool's
// arguments and hands the caller a list of commands to run (Properties runs a
// short sequence — rename + set-info — so each write builds on the last). Every
// control is a shared @forkable-co/ui primitive, composed in the kit Dialog
// shell (portal, backdrop, focus trap, Esc/outside dismiss). The field names and
// enum values are the engine's own (crates/automation/src/tools.rs), so a dialog
// cannot ask for an argument the tool would reject.

import { useState, type ReactNode } from "react";
import { Button, Checkbox, ColorField, Dialog, Field, Select, Slider, TextField, Textarea } from "@forkable-co/ui";
import type { DialogKind } from "./ribbonLayout";
import type { Overview } from "./api";
import { t } from "./i18n";

/** One engine tool invocation (`tool` + its params), run via `runTool`. */
export type Cmd = { tool: string; params: Record<string, unknown> };

/** Which dialog is open, plus the canvas point for the click-to-place Add Text
 *  dialog (not reachable from the ribbon). */
export type DialogSpec = { kind: DialogKind | "addText"; point?: { page: number; x: number; y: number } };

type Props = {
  spec: DialogSpec;
  pageCount: number;
  /** 1-based current page, the default target for page-scoped inserts. */
  currentPage: number;
  overview: Overview | null;
  /** Hand the commands to the host to run (then it closes the dialog). */
  onSubmit: (cmds: Cmd[]) => void;
  onClose: () => void;
};

const TITLES: Record<DialogSpec["kind"], string> = {
  properties: "Document properties",
  insertBlank: "Insert a blank page",
  pageNumbers: "Add page numbers",
  scale: "Resize pages",
  replace: "Find & replace",
  watermark: "Add a watermark",
  flatten: "Flatten",
  protect: "Protect with a password",
  addText: "Add text",
};

/** A labelled row around a bare control (Select/Slider/ColorField, which don't
 *  take Field's id wiring). Text inputs use the kit Field directly. */
function Row({ label, children }: { label: ReactNode; children: ReactNode }) {
  return (
    <div className="dlg-row">
      <span className="dlg-row-label">{label}</span>
      {children}
    </div>
  );
}

const hex = (c: string) => c.replace(/^#/, "");

export function EditDialog({ spec, pageCount, currentPage, overview, onSubmit, onClose }: Props) {
  return (
    <Dialog
      open
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      title={t(TITLES[spec.kind])}
      size={spec.kind === "replace" || spec.kind === "protect" || spec.kind === "addText" ? "md" : "sm"}
    >
      <Body spec={spec} pageCount={pageCount} currentPage={currentPage} overview={overview} onSubmit={onSubmit} onClose={onClose} />
    </Dialog>
  );
}

/** The footer (Cancel / primary) shared by every dialog body. */
function Foot({ onClose, onOk, okLabel = "Apply", danger }: { onClose: () => void; onOk: () => void; okLabel?: string; danger?: boolean }) {
  return (
    <div className="dlg-foot">
      <Button variant="ghost" onClick={onClose}>
        {t("Cancel")}
      </Button>
      <Button variant={danger ? "danger" : "primary"} onClick={onOk}>
        {t(okLabel)}
      </Button>
    </div>
  );
}

function num(s: string): number | undefined {
  const n = Number(s);
  return s.trim() !== "" && Number.isFinite(n) ? n : undefined;
}

function Body({ spec, pageCount, currentPage, overview, onSubmit, onClose }: Props) {
  switch (spec.kind) {
    case "properties":
      return <PropertiesBody overview={overview} onSubmit={onSubmit} onClose={onClose} />;
    case "insertBlank":
      return <InsertBlankBody currentPage={currentPage} onSubmit={onSubmit} onClose={onClose} />;
    case "pageNumbers":
      return <PageNumbersBody pageCount={pageCount} onSubmit={onSubmit} onClose={onClose} />;
    case "scale":
      return <ScaleBody onSubmit={onSubmit} onClose={onClose} />;
    case "replace":
      return <ReplaceBody onSubmit={onSubmit} onClose={onClose} />;
    case "watermark":
      return <WatermarkBody onSubmit={onSubmit} onClose={onClose} />;
    case "flatten":
      return <FlattenBody onSubmit={onSubmit} onClose={onClose} />;
    case "protect":
      return <ProtectBody onSubmit={onSubmit} onClose={onClose} />;
    case "addText":
      return <AddTextBody point={spec.point!} onSubmit={onSubmit} onClose={onClose} />;
  }
}

type BodyProps = { onSubmit: (cmds: Cmd[]) => void; onClose: () => void };

function PropertiesBody({ overview, onSubmit, onClose }: BodyProps & { overview: Overview | null }) {
  const [title, setTitle] = useState(overview?.title ?? "");
  const [author, setAuthor] = useState(overview?.author ?? "");
  const [subject, setSubject] = useState(overview?.subject ?? "");
  const [keywords, setKeywords] = useState(overview?.keywords ?? "");
  const ok = () => {
    const cmds: Cmd[] = [];
    // Title goes through doc_set_info (the PDF /Title metadata), not doc_rename —
    // doc_rename only relabels the engine's in-memory handle and isn't persisted.
    const info: [string, string, string][] = [
      ["Title", title, overview?.title ?? ""],
      ["Author", author, overview?.author ?? ""],
      ["Subject", subject, overview?.subject ?? ""],
      ["Keywords", keywords, overview?.keywords ?? ""],
    ];
    for (const [key, value, was] of info) if (value !== was) cmds.push({ tool: "doc_set_info", params: { key, value } });
    onSubmit(cmds);
  };
  return (
    <>
      <Field label={t("Title")}>{(p) => <TextField {...p} value={title} onChange={(e) => setTitle(e.target.value)} />}</Field>
      <Field label={t("Author")}>{(p) => <TextField {...p} value={author} onChange={(e) => setAuthor(e.target.value)} />}</Field>
      <Field label={t("Subject")}>{(p) => <TextField {...p} value={subject} onChange={(e) => setSubject(e.target.value)} />}</Field>
      <Field label={t("Keywords")}>{(p) => <TextField {...p} value={keywords} onChange={(e) => setKeywords(e.target.value)} />}</Field>
      <Foot onClose={onClose} onOk={ok} okLabel="Save" />
    </>
  );
}

function InsertBlankBody({ currentPage, onSubmit, onClose }: BodyProps & { currentPage: number }) {
  const [at, setAt] = useState(String(currentPage + 1));
  const [width, setWidth] = useState("");
  const [height, setHeight] = useState("");
  const ok = () => {
    const params: Record<string, unknown> = { at: num(at) ?? currentPage + 1 };
    if (num(width) != null) params.width = num(width);
    if (num(height) != null) params.height = num(height);
    onSubmit([{ tool: "page_insert_blank", params }]);
  };
  return (
    <>
      <Field label={t("Insert as page")} hint={t("Where the blank page lands (1-based).")}>
        {(p) => <TextField {...p} type="number" min={1} value={at} onChange={(e) => setAt(e.target.value)} />}
      </Field>
      <Field label={t("Width (points)")} hint={t("Leave blank to match the neighbouring page.")}>
        {(p) => <TextField {...p} type="number" value={width} onChange={(e) => setWidth(e.target.value)} />}
      </Field>
      <Field label={t("Height (points)")}>
        {(p) => <TextField {...p} type="number" value={height} onChange={(e) => setHeight(e.target.value)} />}
      </Field>
      <Foot onClose={onClose} onOk={ok} okLabel="Insert" />
    </>
  );
}

const PAGE_STYLES = [
  { value: "decimal", label: "1, 2, 3" },
  { value: "upper-roman", label: "I, II, III" },
  { value: "lower-roman", label: "i, ii, iii" },
  { value: "upper-alpha", label: "A, B, C" },
  { value: "lower-alpha", label: "a, b, c" },
  { value: "none", label: "No numeral" },
];

function PageNumbersBody({ pageCount, onSubmit, onClose }: BodyProps & { pageCount: number }) {
  const [from, setFrom] = useState("1");
  const [to, setTo] = useState(String(pageCount));
  const [start, setStart] = useState("1");
  const [prefix, setPrefix] = useState("");
  const [style, setStyle] = useState("decimal");
  const ok = () => {
    // The engine requires the page range (`from`/`to`, 1-based) to number.
    const params: Record<string, unknown> = { style, from: num(from) ?? 1, to: num(to) ?? pageCount };
    if (num(start) != null) params.start = num(start);
    if (prefix) params.prefix = prefix;
    onSubmit([{ tool: "page_number", params }]);
  };
  return (
    <>
      <Row label={t("Numeral style")}>
        <Select value={style} onChange={setStyle} options={PAGE_STYLES.map((o) => ({ ...o, label: t(o.label) }))} />
      </Row>
      <div className="dlg-row2">
        <Field label={t("From page")}>{(p) => <TextField {...p} type="number" min={1} value={from} onChange={(e) => setFrom(e.target.value)} />}</Field>
        <Field label={t("To page")}>{(p) => <TextField {...p} type="number" min={1} value={to} onChange={(e) => setTo(e.target.value)} />}</Field>
      </div>
      <Field label={t("Start numbering at")}>{(p) => <TextField {...p} type="number" value={start} onChange={(e) => setStart(e.target.value)} />}</Field>
      <Field label={t("Prefix")} hint={t('e.g. "Page " → "Page 1".')}>
        {(p) => <TextField {...p} value={prefix} onChange={(e) => setPrefix(e.target.value)} />}
      </Field>
      <Foot onClose={onClose} onOk={ok} okLabel="Add numbers" />
    </>
  );
}

function ScaleBody({ onSubmit, onClose }: BodyProps) {
  const [width, setWidth] = useState("595");
  const [height, setHeight] = useState("842");
  const [mode, setMode] = useState("fit");
  const [orientation, setOrientation] = useState("match");
  const ok = () => {
    const params: Record<string, unknown> = { mode, orientation };
    if (num(width) != null) params.width = num(width);
    if (num(height) != null) params.height = num(height);
    onSubmit([{ tool: "page_scale", params }]);
  };
  return (
    <>
      <Field label={t("Width (points)")} hint={t("A4 ≈ 595 × 842; US Letter ≈ 612 × 792.")}>
        {(p) => <TextField {...p} type="number" value={width} onChange={(e) => setWidth(e.target.value)} />}
      </Field>
      <Field label={t("Height (points)")}>
        {(p) => <TextField {...p} type="number" value={height} onChange={(e) => setHeight(e.target.value)} />}
      </Field>
      <Row label={t("Mode")}>
        <Select
          value={mode}
          onChange={setMode}
          options={[
            { value: "fit", label: t("Fit inside") },
            { value: "fill", label: t("Fill (may crop)") },
          ]}
        />
      </Row>
      <Row label={t("Orientation")}>
        <Select
          value={orientation}
          onChange={setOrientation}
          options={[
            { value: "match", label: t("Match each page") },
            { value: "exact", label: t("Exactly as given") },
          ]}
        />
      </Row>
      <Foot onClose={onClose} onOk={ok} okLabel="Resize" />
    </>
  );
}

function ReplaceBody({ onSubmit, onClose }: BodyProps) {
  const [find, setFind] = useState("");
  const [replace, setReplace] = useState("");
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [wholeWords, setWholeWords] = useState(false);
  const [all, setAll] = useState(true);
  const ok = () => {
    if (!find) return;
    onSubmit([
      {
        tool: "text_replace",
        params: { find, replace, case_sensitive: caseSensitive, whole_words: wholeWords, all },
      },
    ]);
  };
  return (
    <>
      <Field label={t("Find")}>{(p) => <TextField {...p} value={find} onChange={(e) => setFind(e.target.value)} />}</Field>
      <Field label={t("Replace with")}>{(p) => <TextField {...p} value={replace} onChange={(e) => setReplace(e.target.value)} />}</Field>
      <div className="dlg-checks">
        <Checkbox label={t("Match case")} checked={caseSensitive} onCheckedChange={setCaseSensitive} />
        <Checkbox label={t("Whole words only")} checked={wholeWords} onCheckedChange={setWholeWords} />
        <Checkbox label={t("Replace every match")} checked={all} onCheckedChange={setAll} />
      </div>
      <Foot onClose={onClose} onOk={ok} okLabel="Replace" />
    </>
  );
}

function WatermarkBody({ onSubmit, onClose }: BodyProps) {
  const [text, setText] = useState("DRAFT");
  const [opacity, setOpacity] = useState(0.5);
  const [rotation, setRotation] = useState("45");
  const [scale, setScale] = useState("0.5");
  const [color, setColor] = useState("#c1272d");
  const [behind, setBehind] = useState(false);
  const ok = () => {
    if (!text) return;
    const params: Record<string, unknown> = { text, opacity, color: hex(color), behind };
    if (num(rotation) != null) params.rotation = num(rotation);
    if (num(scale) != null) params.scale = num(scale);
    onSubmit([{ tool: "doc_watermark", params }]);
  };
  return (
    <>
      <Field label={t("Text")}>{(p) => <TextField {...p} value={text} onChange={(e) => setText(e.target.value)} />}</Field>
      <Row label={t("Opacity — {pct}%", { pct: Math.round(opacity * 100) })}>
        <Slider value={opacity} onValueChange={setOpacity} min={0.05} max={1} step={0.05} />
      </Row>
      <Field label={t("Rotation (degrees, counter-clockwise)")}>
        {(p) => <TextField {...p} type="number" value={rotation} onChange={(e) => setRotation(e.target.value)} />}
      </Field>
      <Field label={t("Size (fraction of the page)")}>
        {(p) => <TextField {...p} type="number" value={scale} onChange={(e) => setScale(e.target.value)} />}
      </Field>
      <Row label={t("Colour")}>
        <ColorField value={color} onChange={(e) => setColor(e.target.value)} />
      </Row>
      <div className="dlg-checks">
        <Checkbox label={t("Place behind the page content")} checked={behind} onCheckedChange={setBehind} />
      </div>
      <Foot onClose={onClose} onOk={ok} okLabel="Add watermark" />
    </>
  );
}

function FlattenBody({ onSubmit, onClose }: BodyProps) {
  const [comments, setComments] = useState(true);
  const [fields, setFields] = useState(true);
  return (
    <>
      <p className="dlg-note">
        {t("Flattening bakes annotations and form fields into the page content so they can no longer be edited or filled.")}
      </p>
      <div className="dlg-checks">
        <Checkbox label={t("Flatten comments & annotations")} checked={comments} onCheckedChange={setComments} />
        <Checkbox label={t("Flatten form fields")} checked={fields} onCheckedChange={setFields} />
      </div>
      <Foot onClose={onClose} onOk={() => onSubmit([{ tool: "doc_flatten", params: { comments, fields } }])} okLabel="Flatten" />
    </>
  );
}

const PRINTING = [
  { value: "high", label: "Allow (high quality)" },
  { value: "low", label: "Allow (low quality)" },
  { value: "none", label: "Disallow" },
];
const CHANGES = [
  { value: "any-except-extract", label: "Any except page extraction" },
  { value: "comment-fill-sign", label: "Comment, fill & sign" },
  { value: "fill-sign", label: "Fill & sign only" },
  { value: "pages", label: "Page layout only" },
  { value: "none", label: "None" },
];

function ProtectBody({ onSubmit, onClose }: BodyProps) {
  const [open, setOpen] = useState("");
  const [perms, setPerms] = useState("");
  const [printing, setPrinting] = useState("high");
  const [changes, setChanges] = useState("any-except-extract");
  const [copy, setCopy] = useState(true);
  const ok = () => {
    const params: Record<string, unknown> = { printing, changes, copy };
    if (open) params.open_password = open;
    if (perms) params.permissions_password = perms;
    onSubmit([{ tool: "doc_protect", params }]);
  };
  return (
    <>
      <p className="dlg-note">{t("Passwords are sent to your server to encrypt the document; pdf0 never stores them.")}</p>
      <Field label={t("Open password")} hint={t("Required to open the document. Leave blank for none.")}>
        {(p) => <TextField {...p} type="password" value={open} onChange={(e) => setOpen(e.target.value)} />}
      </Field>
      <Field label={t("Permissions password")} hint={t("Required to change permissions.")}>
        {(p) => <TextField {...p} type="password" value={perms} onChange={(e) => setPerms(e.target.value)} />}
      </Field>
      <Row label={t("Printing")}>
        <Select value={printing} onChange={setPrinting} options={PRINTING.map((o) => ({ ...o, label: t(o.label) }))} />
      </Row>
      <Row label={t("Allowed changes")}>
        <Select value={changes} onChange={setChanges} options={CHANGES.map((o) => ({ ...o, label: t(o.label) }))} />
      </Row>
      <div className="dlg-checks">
        <Checkbox label={t("Allow copying text and graphics")} checked={copy} onCheckedChange={setCopy} />
      </div>
      <Foot onClose={onClose} onOk={ok} okLabel="Protect" />
    </>
  );
}

function AddTextBody({ point, onSubmit, onClose }: BodyProps & { point: { page: number; x: number; y: number } }) {
  const [text, setText] = useState("");
  const [font, setFont] = useState("helvetica");
  const [size, setSize] = useState("12");
  const [bold, setBold] = useState(false);
  const [italic, setItalic] = useState(false);
  const [color, setColor] = useState("#111111");
  const ok = () => {
    if (!text) return;
    onSubmit([
      {
        tool: "page_add_text",
        params: {
          page: point.page,
          at: [Math.round(point.x), Math.round(point.y)],
          text,
          font,
          size: num(size) ?? 12,
          bold,
          italic,
          color: hex(color),
        },
      },
    ]);
  };
  return (
    <>
      <p className="dlg-note">
        {t("Placing on page {page} at ({x}, {y}) pt.", {
          page: point.page,
          x: Math.round(point.x),
          y: Math.round(point.y),
        })}
      </p>
      <Field label={t("Text")}>{(p) => <Textarea {...p} rows={3} value={text} onChange={(e) => setText(e.target.value)} />}</Field>
      <Row label={t("Font")}>
        <Select
          value={font}
          onChange={setFont}
          options={[
            { value: "helvetica", label: "Helvetica" },
            { value: "times", label: "Times" },
            { value: "courier", label: "Courier" },
          ]}
        />
      </Row>
      <Field label={t("Size (points)")}>{(p) => <TextField {...p} type="number" value={size} onChange={(e) => setSize(e.target.value)} />}</Field>
      <Row label={t("Colour")}>
        <ColorField value={color} onChange={(e) => setColor(e.target.value)} />
      </Row>
      <div className="dlg-checks">
        <Checkbox label={t("Bold")} checked={bold} onCheckedChange={setBold} />
        <Checkbox label={t("Italic")} checked={italic} onCheckedChange={setItalic} />
      </div>
      <Foot onClose={onClose} onOk={ok} okLabel="Add text" />
    </>
  );
}
