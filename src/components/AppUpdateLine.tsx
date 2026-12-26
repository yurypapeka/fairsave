// Новая версия приложения — строкой под переключателем автообновления: что с ней и не больше одного действия.
import type { AppUpdate } from "../lib/contract";
import { api } from "../lib/api";
import { assertNever } from "../lib/exhaustive";
import { formatPercent } from "../lib/format";
import { useI18n } from "../i18n";
import { LinkButton } from "./LinkButton";
import classes from "./AppUpdateLine.module.css";

export function AppUpdateLine({ update, jobRunning }: { update: AppUpdate; jobRunning: boolean }) {
  const { t } = useI18n();
  const line = (text: string, action?: string, run?: () => void) => (
    <div className={classes.line} role="status">
      {text}
      {action && run && (
        <>
          {" · "}
          <LinkButton onClick={run}>{action}</LinkButton>
        </>
      )}
    </div>
  );
  switch (update.phase) {
    case "off":
    case "idle":
    // Отказ проверки — итогом в строке «Проверить обновления»
    case "check_failed":
      return null;
    case "available":
      return line(t("update.available", { version: update.version }), t("update.install"), api().appUpdateInstall);
    case "downloading":
      return line(
        t("update.downloading", {
          version: update.version,
          percent: update.percent === null ? "…" : formatPercent(update.percent / 100),
        }),
      );
    case "ready":
      return jobRunning
        ? line(t("update.ready", { version: update.version }))
        : line(t("update.ready", { version: update.version }), t("update.restart"), api().appUpdateRestart);
    case "manual": {
      const { version, page } = update;
      return page
        ? line(t("update.available", { version }), t("update.download"), () => api().openUrl(page))
        : line(t("update.available", { version }));
    }
    case "download_failed":
      return line(t("update.failed", { version: update.version }), t("action.retry"), api().appUpdateInstall);
    default:
      return assertNever(update);
  }
}
