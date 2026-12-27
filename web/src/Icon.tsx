// Render a pdf0 icon by name.
//
// SHARED operations are drawn from the 0-suite kit's action registry
// (`@forkable-co/ui/icons`) so a given operation looks identical in pdf0 and
// every other suite app. pdf0's page/edit/review DOMAIN glyphs (rotate,
// insert-page, redact, watermark, flatten, prepress, ocr, …) have no cross-app
// equivalent and stay local in `src/icons.ts`, injected as before.
//
// Call sites are unchanged: everything still renders via `<Icon name="…" />`.
import { actionIcons, type ActionName } from "@forkable-co/ui/icons";
import { iconSvg } from "./icons";

// pdf0 icon name -> shared registry operation. For these the glyph is owned by
// the kit, so pdf0 draws exactly what the rest of the suite draws.
const SHELL: Record<string, ActionName> = {
  trash: "delete",
  duplicate: "duplicate",
  find: "find",
  replace: "replace",
  lock: "lock",
  info: "info",
  bookmark: "bookmark",
  comment: "comment",
  share: "share",
  download: "download",
  upload: "upload",
  zoomIn: "zoomIn",
  zoomOut: "zoomOut",
  zoomReset: "zoomReset",
  close: "close",
  check: "check",
  signature: "signature",
  pageFirst: "first",
  pagePrev: "chevronLeft",
  pageNext: "chevronRight",
  pageLast: "last",
  moveUp: "chevronUp",
  moveDown: "chevronDown",
};

export function Icon({ name, className }: { name: string; className?: string }) {
  const cls = `icon${className ? ` ${className}` : ""}`;

  const shell = SHELL[name];
  if (shell) {
    // Glyph owned by the shared registry. `.icon svg` CSS sizes it; stroke 1.8
    // matches pdf0's local line weight so kit + domain icons read as one set.
    const Glyph = actionIcons[shell];
    return (
      <span className={cls} aria-hidden>
        <Glyph strokeWidth={1.8} />
      </span>
    );
  }

  // pdf0-domain glyph, injected from the app-local set.
  const svg = iconSvg(name);
  if (!svg) return null;
  return (
    <span
      className={cls}
      aria-hidden
      // eslint-disable-next-line react/no-danger
      dangerouslySetInnerHTML={{ __html: svg }}
    />
  );
}
