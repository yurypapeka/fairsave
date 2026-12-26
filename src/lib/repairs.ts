// Починки движка: что сделано и что делается прямо сейчас. Чистые функции.
import type { ComponentPhase, EngineStatus, Repair, Repairing, ToolName } from "./contract";
import { assertNever } from "./exhaustive";
import { component, phaseFraction, releaseVersion, toolLabel } from "./engine";
import { type Fmt, formatBytes, formatBytesPair, formatPercent } from "./format";
import type { I18n } from "../i18n";

/** Что движок починил — одной фразой; «не удалось» здесь не показываем. */
export function repairText(r: Repair, t: I18n["t"]): string | null {
  switch (r.action) {
    case "updated_extractor":
      return t("repair.updated", { from: r.from ?? "—", to: r.to });
    case "installed_po_token":
      return t("repair.installed", { version: r.version });
    case "installed_tool":
      return t("repair.installedTool", { tool: toolLabel(r.tool), version: releaseVersion(r.version) });
    case "not_possible":
      return null;
    default:
      return assertNever(r);
  }
}

/** «Ставлю ffmpeg · 4,10 / 10,5 МБ», «Проверяю ffmpeg…», хода ещё нет — «Ставлю ffmpeg…». */
function installText(phase: ComponentPhase | undefined, name: ToolName, { t, lang, unitBase }: Fmt): string {
  const tool = toolLabel(name);
  if (phase?.phase === "verifying") return t("tool.verifying", { tool });
  if (phase?.phase !== "downloading") return t("tool.installing", { tool });
  const { done, total } = phase;
  const progress = total ? formatBytesPair(done, total, lang, unitBase) : formatBytes(done, lang, unitBase);
  return t("tool.installingProgress", { tool, progress });
}

/**
 * Ход починки: строка — с числом, когда оно есть («YouTube изменился — обновляю yt-dlp · 42%»), и доля
 * для полосы. Числа — из engine://status; провайдер токенов хода не сообщает (fraction null).
 * site — имя сайта ссылки: извлекатель обновляют не только из-за YouTube.
 */
export function repairProgress(
  r: Repairing,
  fmt: Fmt,
  site: string | null,
  engine: EngineStatus | null,
): { text: string; fraction: number | null } {
  const { t } = fmt;
  switch (r.action) {
    case "update_extractor": {
      const fraction = engine ? phaseFraction(engine.update) : null;
      const name = { site: site ?? t("site.generic") };
      const text =
        fraction === null
          ? t("repair.update_extractor", name)
          : t("repair.update_extractorProgress", { ...name, percent: formatPercent(fraction) });
      return { text, fraction };
    }
    case "install_tool": {
      const phase = component(engine, r.tool)?.phase;
      return { text: installText(phase, r.tool, fmt), fraction: phase ? phaseFraction(phase) : null };
    }
    case "install_po_token":
      return { text: t("repair.install_po_token"), fraction: null };
    default:
      return assertNever(r);
  }
}
