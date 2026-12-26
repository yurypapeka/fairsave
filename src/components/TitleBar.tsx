import type { FooterInfo } from "../lib/engine";
import { TitleStatus } from "./EngineLine";
import { CoffeeButton, SettingsButton } from "./ToolbarButtons";
import classes from "./TitleBar.module.css";

/**
 * Полоса заголовка macOS (titleBarStyle Overlay, 32 px): тянется за любое место —
 * data-tauri-drag-region="deep" + core:window:allow-start-dragging. Справа — кофе и шестерёнка
 * (из перетаскивания исключены явно: data-tauri-drag-region="false"), левее — строка движка.
 */
export function TitleBar({
  fakeLights,
  status,
  onSettings,
  onStatus,
}: {
  fakeLights: boolean;
  status: FooterInfo | null;
  onSettings: () => void;
  /** Щелчок по строке движка: отказ — проверить ещё раз, остальное — настройки (App.tsx) */
  onStatus: () => void;
}) {
  return (
    <div className={classes.bar} data-tauri-drag-region="deep">
      {fakeLights && (
        <span className={classes.lights} aria-hidden>
          <i data-k="close" />
          <i data-k="minimize" />
          <i data-k="zoom" />
        </span>
      )}
      {status && <TitleStatus info={status} onClick={onStatus} />}
      <CoffeeButton size={28} className={classes.coffee} tooltipPosition="bottom-end" />
      <SettingsButton size={28} className={classes.gear} tooltipPosition="bottom-end" onClick={onSettings} />
    </div>
  );
}
