// The pdf0 command ribbon: a kit Tabs strip over the curated tab/group/button
// layout (ribbonLayout.ts). The chrome (the ribbon shell, group boxes, labels)
// is app-local — the grid0/word0 pattern — but every control is a shared
// @forkable-co/ui primitive: ToolbarButton for the workhorse buttons (with
// `pressed` for the active tool mode and `hasMenu` for dropdowns), Menu for the
// Rotate/Download dropdowns, Tabs for the tab strip. This is the convergence on
// the central UI crate: no hand-rolled buttons or menus.

import { Menu, Tabs, ToolbarButton } from "@forkable-co/ui";
import { Icon } from "./Icon";
import { RIBBON, type RibbonItem, type ToolMode } from "./ribbonLayout";
import { t } from "./i18n";

/** Extra payload a click carries: a dropdown choice's params, or a download
 *  format. Plain clicks pass nothing. */
export type RunExtra = { params?: Record<string, unknown>; format?: string };

export type RibbonProps = {
  tab: string;
  onTab: (tab: string) => void;
  /** The active canvas tool mode, so mode buttons show their pressed state. */
  mode: ToolMode;
  /** A command is running — buttons disable to avoid racing writes. */
  busy: boolean;
  /** Whether a document is open; with none, editing buttons are disabled. */
  hasDoc: boolean;
  /** Whether OCR is available on this deployment; when false the OCR button is
   *  hidden entirely (not shown-but-broken). Defaults to shown. */
  ocrEnabled?: boolean;
  onRun: (item: RibbonItem, extra?: RunExtra) => void;
};

function icon(name: string, big?: boolean) {
  return <Icon name={name} className={big ? "rb-icon rb-icon--big" : "rb-icon"} />;
}

/** Whether an item needs an open document (everything except Import). */
function needsDoc(item: RibbonItem): boolean {
  return !(item.kind === "action" && item.action === "import");
}

export function Ribbon({ tab, onTab, mode, busy, hasDoc, ocrEnabled = true, onRun }: RibbonProps) {
  const active = RIBBON.find((rt) => rt.name === tab) ?? RIBBON[0];
  // Hide deployment-gated buttons (today: OCR) and any group left empty by that.
  const groups = active.groups
    .map((g) => ({ ...g, items: g.items.filter((it) => ocrEnabled || !(it.kind === "action" && it.action === "ocr")) }))
    .filter((g) => g.items.length > 0);

  const button = (item: RibbonItem) => {
    const disabled = busy || (needsDoc(item) && !hasDoc);
    const common = {
      big: item.big,
      size: (item.big ? "md" : "sm") as "md" | "sm",
      label: t(item.label),
      disabled,
      className: "rb-btn",
    };

    if (item.kind === "choices" || item.kind === "download") {
      const choices =
        item.kind === "choices"
          ? item.choices.map((c) => ({ label: c.label, icon: c.icon, onClick: () => onRun(item, { params: c.params }) }))
          : item.choices.map((c) => ({ label: c.label, icon: undefined, onClick: () => onRun(item, { format: c.format }) }));
      return (
        <Menu.Root key={item.label}>
          <Menu.Trigger
            render={
              <ToolbarButton {...common} icon={icon(item.icon, item.big)} hasMenu>
                {t(item.label)}
              </ToolbarButton>
            }
          />
          <Menu.Content>
            {choices.map((c) => (
              <Menu.Item key={c.label} icon={c.icon ? <Icon name={c.icon} /> : undefined} onClick={c.onClick}>
                {t(c.label)}
              </Menu.Item>
            ))}
          </Menu.Content>
        </Menu.Root>
      );
    }

    const pressed = item.kind === "mode" ? mode === item.mode : undefined;
    return (
      <ToolbarButton key={item.label} {...common} icon={icon(item.icon, item.big)} pressed={pressed} onClick={() => onRun(item)}>
        {t(item.label)}
      </ToolbarButton>
    );
  };

  return (
    <div className="ribbon">
      <Tabs
        className="ribbon-tabs"
        variant="line"
        label={t("Ribbon tabs")}
        value={active.name}
        onValueChange={onTab}
        items={RIBBON.map((rt) => ({ value: rt.name, label: t(rt.name) }))}
      />
      <div className="ribbon-groups">
        {groups.map((g) => (
          <div className="ribbon-group" key={g.name}>
            <div className="ribbon-group-items">{g.items.map(button)}</div>
            <div className="ribbon-group-name">{t(g.name)}</div>
          </div>
        ))}
      </div>
    </div>
  );
}
