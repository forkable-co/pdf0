// pdf0's own icon set — a small, self-contained collection of 24×24 line icons
// drawn with `currentColor` so each inherits its button's text colour (and the
// forkable theme). Kept app-local on purpose: pdf0 needs ~30 glyphs for its
// page/edit/review tools, so we author them here rather than vendor another
// app's large set. `iconSvg(name)` returns the full <svg> markup (or "" when a
// name is unknown), injected by <Icon> (src/Icon.tsx).

const SVG =
  '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">';
const wrap = (body: string) => `${SVG}${body}</svg>`;

export const ICONS: Record<string, string> = {
  rotateCw: wrap('<path d="M21 12a9 9 0 1 1-3-6.7"/><path d="M21 4v4h-4"/>'),
  rotateCcw: wrap('<path d="M3 12a9 9 0 1 0 3-6.7"/><path d="M3 4v4h4"/>'),
  rotate180: wrap('<path d="M12 3a9 9 0 1 1-9 9"/><path d="M12 7V3L8 5"/>'),
  trash: wrap(
    '<path d="M4 7h16"/><path d="M9 7V5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"/><path d="M6 7l1 13a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1l1-13"/><path d="M10 11v6M14 11v6"/>',
  ),
  duplicate: wrap(
    '<rect x="9" y="9" width="11" height="11" rx="1.5"/><path d="M5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1"/>',
  ),
  moveUp: wrap('<path d="M12 19V5"/><path d="M6 11l6-6 6 6"/>'),
  moveDown: wrap('<path d="M12 5v14"/><path d="M6 13l6 6 6-6"/>'),
  reverse: wrap('<path d="M7 7h11l-3-3M17 17H6l3 3"/>'),
  insertPage: wrap(
    '<path d="M6 3h8l4 4v10a2 2 0 0 1-2 2h-2"/><path d="M14 3v4h4"/><path d="M4 14h8M8 10v8"/>',
  ),
  pageNumber: wrap(
    '<rect x="4" y="3" width="16" height="18" rx="2"/><path d="M8 17h8"/><path d="M10 7l-1 1M10 7v4"/><path d="M14 7h1.5a1 1 0 0 1 0 2H14l2 2"/>',
  ),
  scale: wrap('<rect x="4" y="4" width="16" height="16" rx="1.5"/><path d="M9 9h6v6"/><path d="M15 9l-6 6"/>'),
  addText: wrap('<path d="M4 6h11"/><path d="M9 6v12"/><path d="M17 11h4M19 9v4"/>'),
  find: wrap('<circle cx="11" cy="11" r="6"/><path d="M20 20l-3.5-3.5"/>'),
  replace: wrap('<circle cx="10" cy="10" r="5"/><path d="M18 13.5L18 20M14.5 17h7"/><path d="M13.5 13.5L21 21"/>'),
  redact: wrap('<rect x="4" y="9" width="16" height="6" rx="1" fill="currentColor" stroke="none"/><path d="M4 5h16M4 19h16"/>'),
  apply: wrap('<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M8 12l3 3 5-6"/>'),
  clear: wrap('<rect x="3" y="3" width="18" height="18" rx="2"/><path d="M9 9l6 6M15 9l-6 6"/>'),
  watermark: wrap('<path d="M12 3C8 9 6 12 6 15a6 6 0 0 0 12 0c0-3-2-6-6-12z"/>'),
  flatten: wrap('<path d="M4 8l8-4 8 4-8 4-8-4z"/><path d="M4 12l8 4 8-4"/><path d="M4 16l8 4 8-4"/>'),
  lock: wrap('<rect x="5" y="11" width="14" height="9" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/>'),
  info: wrap('<circle cx="12" cy="12" r="9"/><path d="M12 11v5"/><path d="M12 8h.01"/>'),
  tools: wrap('<path d="M4 7h10"/><path d="M4 12h16"/><path d="M4 17h7"/><circle cx="17" cy="7" r="2"/><circle cx="14" cy="17" r="2"/>'),
  bookmark: wrap('<path d="M6 4h12a1 1 0 0 1 1 1v15l-7-4-7 4V5a1 1 0 0 1 1-1z"/>'),
  comment: wrap('<path d="M4 5h16a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H9l-4 4v-4H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1z"/>'),
  form: wrap('<rect x="4" y="4" width="16" height="16" rx="2"/><path d="M8 9h8"/><path d="M8 13h5"/><path d="M8 17h3"/>'),
  share: wrap(
    '<circle cx="6" cy="12" r="2.5"/><circle cx="18" cy="6" r="2.5"/><circle cx="18" cy="18" r="2.5"/><path d="M8.2 10.8l7.6-3.6M8.2 13.2l7.6 3.6"/>',
  ),
  download: wrap('<path d="M12 4v10"/><path d="M8 11l4 4 4-4"/><path d="M5 19h14"/>'),
  upload: wrap('<path d="M12 20V10"/><path d="M8 13l4-4 4 4"/><path d="M5 5h14"/>'),
  zoomIn: wrap('<circle cx="11" cy="11" r="6"/><path d="M20 20l-3.5-3.5"/><path d="M11 8.5v5M8.5 11h5"/>'),
  zoomOut: wrap('<circle cx="11" cy="11" r="6"/><path d="M20 20l-3.5-3.5"/><path d="M8.5 11h5"/>'),
  zoomReset: wrap('<circle cx="11" cy="11" r="6"/><path d="M20 20l-3.5-3.5"/><path d="M9 11h4"/>'),
  pageFirst: wrap('<path d="M18 5l-7 7 7 7"/><path d="M7 5v14"/>'),
  pagePrev: wrap('<path d="M15 5l-7 7 7 7"/>'),
  pageNext: wrap('<path d="M9 5l7 7-7 7"/>'),
  pageLast: wrap('<path d="M6 5l7 7-7 7"/><path d="M17 5v14"/>'),
  pointer: wrap('<path d="M5 3l6 16 2.3-6.7L20 10 5 3z"/>'),
  close: wrap('<path d="M6 6l12 12M18 6L6 18"/>'),
  check: wrap('<path d="M5 12l5 5L20 7"/>'),
  compare: wrap('<rect x="3" y="4" width="8" height="16" rx="1"/><rect x="13" y="4" width="8" height="16" rx="1"/><path d="M12 2v20"/>'),
  signature: wrap('<path d="M3 17c2.5 0 3-9 4.5-9S9 15 10.5 15 12 9 13.5 9 15 13 17 13c1.2 0 2-.6 3-1.5"/><path d="M3 21h18"/>'),
  prepress: wrap('<path d="M4 4v4M4 4h4M20 4v4M20 4h-4M4 20v-4M4 20h4M20 20v-4M20 20h-4"/><circle cx="12" cy="12" r="3"/><path d="M12 8.5v7M8.5 12h7"/>'),
  ocr: wrap('<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7 9h2M7 13h5M7 16h8"/><path d="M15 7l2 2 2-4" stroke-width="1.6"/>'),
  doc: wrap('<path d="M7 3h7l5 5v13a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z"/><path d="M14 3v5h5"/>'),
};

export function iconSvg(name: string): string {
  return ICONS[name] ?? "";
}
