// pdf0's command ribbon, curated from the PdfCraft engine's real tool catalogue
// (crates/automation/src/tools.rs) and scoped to what the v0 server can actually
// run: the document is server-authoritative and stateless-per-request, and
// `engine.execute` fences off session/file tools and any filesystem argument
// (ADR 0002). So every button here either runs an in-place engine tool, opens a
// dialog that collects that tool's parameters, switches a canvas tool mode, or
// invokes an app action (import / info / share / download). Tools that need a
// path — insert-from-file, combine, split, extract-to-disk, image/file
// watermark — are deliberately absent, not shown-but-broken (honest state).

/** Which pages an engine tool acts on. "selected" → the current page; "all" →
 *  omit `pages` so the engine applies to every page; "none" → a document-level
 *  tool that takes no page list. */
export type Scope = "selected" | "all" | "none";

/** The canvas interaction modes. "select" views/navigates; "redact" drags a box
 *  to mark a redaction (`redact_mark`); "text" clicks to place a text box
 *  (`page_add_text`, via the Add Text dialog pre-filled with the point). */
export type ToolMode = "select" | "redact" | "text";

export type DialogKind =
  | "insertBlank"
  | "pageNumbers"
  | "scale"
  | "replace"
  | "watermark"
  | "flatten"
  | "protect"
  | "properties";

export type RibbonChoice = { label: string; params: Record<string, unknown>; icon?: string };

export type RibbonItem =
  | {
      kind: "tool";
      label: string;
      icon: string;
      big?: boolean;
      tool: string;
      scope?: Scope;
      params?: Record<string, unknown>;
      /** For page_move: move the selected page by this many positions. */
      delta?: number;
      destructive?: boolean;
    }
  | {
      kind: "choices";
      label: string;
      icon: string;
      big?: boolean;
      tool: string;
      scope?: Scope;
      choices: RibbonChoice[];
    }
  | { kind: "dialog"; label: string; icon: string; big?: boolean; dialog: DialogKind }
  | { kind: "mode"; label: string; icon: string; big?: boolean; mode: ToolMode }
  | { kind: "action"; label: string; icon: string; big?: boolean; action: "import" | "info" | "share" | "find" | "tools" | "bookmarks" | "comments" | "forms" | "compare" | "signatures" | "prepress" | "ocr" }
  | {
      kind: "download";
      label: string;
      icon: string;
      big?: boolean;
      choices: { label: string; format?: string }[];
    };

export type RibbonGroup = { name: string; items: RibbonItem[] };
export type RibbonTab = { name: string; groups: RibbonGroup[] };

export const RIBBON: RibbonTab[] = [
  {
    name: "Home",
    groups: [
      {
        name: "File",
        items: [
          { kind: "action", label: "Import", icon: "upload", big: true, action: "import" },
          {
            kind: "download",
            label: "Download",
            icon: "download",
            big: true,
            choices: [
              { label: "PDF", format: undefined },
              { label: "Word (.docx)", format: "docx" },
              { label: "Plain text (.txt)", format: "txt" },
            ],
          },
        ],
      },
      {
        name: "Document",
        items: [
          { kind: "dialog", label: "Properties", icon: "doc", dialog: "properties" },
          { kind: "action", label: "Info", icon: "info", action: "info" },
          { kind: "action", label: "Bookmarks", icon: "bookmark", action: "bookmarks" },
          { kind: "action", label: "Share", icon: "share", action: "share" },
        ],
      },
      {
        name: "Advanced",
        items: [{ kind: "action", label: "All tools", icon: "tools", big: true, action: "tools" }],
      },
    ],
  },
  {
    name: "Pages",
    groups: [
      {
        name: "Arrange",
        items: [
          {
            kind: "choices",
            label: "Rotate",
            icon: "rotateCw",
            big: true,
            tool: "page_rotate",
            scope: "selected",
            choices: [
              { label: "90° clockwise", params: { degrees: 90 }, icon: "rotateCw" },
              { label: "90° counter-clockwise", params: { degrees: -90 }, icon: "rotateCcw" },
              { label: "180°", params: { degrees: 180 }, icon: "rotate180" },
            ],
          },
          { kind: "tool", label: "Delete", icon: "trash", tool: "page_delete", scope: "selected", destructive: true },
          { kind: "tool", label: "Duplicate", icon: "duplicate", tool: "page_duplicate", scope: "selected" },
          { kind: "tool", label: "Move up", icon: "moveUp", tool: "page_move", scope: "selected", delta: -1 },
          { kind: "tool", label: "Move down", icon: "moveDown", tool: "page_move", scope: "selected", delta: 1 },
          { kind: "tool", label: "Reverse all", icon: "reverse", tool: "page_reverse", scope: "none" },
        ],
      },
      {
        name: "Insert",
        items: [
          { kind: "dialog", label: "Blank page", icon: "insertPage", big: true, dialog: "insertBlank" },
          { kind: "dialog", label: "Page numbers", icon: "pageNumber", big: true, dialog: "pageNumbers" },
        ],
      },
      {
        name: "Transform",
        items: [{ kind: "dialog", label: "Resize", icon: "scale", big: true, dialog: "scale" }],
      },
    ],
  },
  {
    name: "Edit",
    groups: [
      {
        name: "Text",
        items: [
          { kind: "mode", label: "Add text", icon: "addText", big: true, mode: "text" },
          { kind: "action", label: "Find", icon: "find", big: true, action: "find" },
          { kind: "dialog", label: "Replace", icon: "replace", big: true, dialog: "replace" },
        ],
      },
      {
        name: "Forms",
        items: [{ kind: "action", label: "Fill form", icon: "form", big: true, action: "forms" }],
      },
      {
        // Shown only when the server reports OCR available (see Ribbon's ocrEnabled).
        name: "Scan",
        items: [{ kind: "action", label: "OCR", icon: "ocr", big: true, action: "ocr" }],
      },
    ],
  },
  {
    name: "Review",
    groups: [
      {
        name: "Markup",
        items: [{ kind: "action", label: "Comments", icon: "comment", big: true, action: "comments" }],
      },
      {
        name: "Revisions",
        items: [{ kind: "action", label: "Compare", icon: "compare", big: true, action: "compare" }],
      },
      {
        name: "Signatures",
        items: [{ kind: "action", label: "Signatures", icon: "signature", big: true, action: "signatures" }],
      },
      {
        name: "Prepress",
        items: [{ kind: "action", label: "Prepress", icon: "prepress", big: true, action: "prepress" }],
      },
      {
        name: "Redact",
        items: [
          { kind: "mode", label: "Mark", icon: "redact", big: true, mode: "redact" },
          { kind: "tool", label: "Apply", icon: "apply", tool: "redact_apply", scope: "none" },
          { kind: "tool", label: "Clear", icon: "clear", tool: "redact_clear", scope: "none" },
        ],
      },
      {
        name: "Secure",
        items: [
          { kind: "dialog", label: "Watermark", icon: "watermark", big: true, dialog: "watermark" },
          { kind: "dialog", label: "Flatten", icon: "flatten", dialog: "flatten" },
          { kind: "dialog", label: "Protect", icon: "lock", dialog: "protect" },
        ],
      },
    ],
  },
];
