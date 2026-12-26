// Движок — yt-dlp, ffmpeg (вместе с ffprobe) и Deno: правила для экрана «Настройка», строки движка и
// настроек. Чистые функции.
import type {
  ComponentPhase,
  ComponentStatus,
  EngineStatus,
  MissingTool,
  ToolName,
  UpdateFailure,
  UpdatePhase,
} from "./contract";
import { assertNever } from "./exhaustive";
import { formatPercent } from "./format";
import type { I18n, MessageKey } from "../i18n";

/** Свои компоненты, которые ставит и обновляет движок (кроме yt-dlp). */
export const TOOL_NAMES: readonly ToolName[] = ["ffmpeg", "deno"];

/** Имя для человека: ffmpeg — как бинарник (так его зовёт весь остальной текст), Deno — как проект. */
export function toolLabel(name: ToolName): string {
  return name === "deno" ? "Deno" : "ffmpeg";
}

export function component(engine: EngineStatus | null, name: ToolName): ComponentStatus | null {
  return engine?.components.find((c) => c.name === name) ?? null;
}

/** Идёт прямо сейчас: проверка, загрузка или сверка файлов. */
function isActive(p: ComponentPhase | UpdatePhase): boolean {
  return p.phase === "checking" || p.phase === "downloading" || p.phase === "verifying";
}

export function isInstalled(c: ComponentStatus | null): c is ComponentStatus & { version: string } {
  return !!c && c.version !== null;
}

/** 0..1 для тонкой полосы; null — доля неизвестна. */
export function phaseFraction(p: ComponentPhase | UpdatePhase): number | null {
  return p.phase === "downloading" && p.total ? Math.min(1, p.done / p.total) : null;
}

/** Почему инструмент не встал — строка под «Не удалось установить ffmpeg»; null — без причины. */
export const SETUP_LINE: Record<UpdateFailure, MessageKey | null> = {
  network: "setup.line.network",
  disk: "setup.line.disk",
  verification: "setup.line.verification",
  blocked: "setup.line.blocked",
  other: null,
};

/** Что ставит первый запуск — yt-dlp и свои ffmpeg с Deno. */
type SetupItem = "ytdlp" | ToolName;
const SETUP_ITEMS: readonly SetupItem[] = ["ytdlp", ...TOOL_NAMES];

function itemDone(engine: EngineStatus, item: SetupItem): boolean {
  return item === "ytdlp" ? engine.ytdlp_version !== null : isInstalled(component(engine, item));
}

/** Все три на месте — окно пускает к ссылке. */
export function setupDone(engine: EngineStatus): boolean {
  return SETUP_ITEMS.every((item) => itemDone(engine, item));
}

/**
 * Экран «Настройка» — пока не встали yt-dlp, ffmpeg и Deno. Обновление и откат его не
 * вызывают (версия подменяется одной записью); возвращается он, только если копия
 * пропала и движок ставит её заново.
 */
export function setupVisible(engine: EngineStatus | null): boolean {
  return !!engine && !setupDone(engine);
}

function itemPhase(engine: EngineStatus, item: SetupItem): UpdatePhase | ComponentPhase | null {
  return item === "ytdlp" ? engine.update : (component(engine, item)?.phase ?? null);
}

/** Размер каждой загрузки первого запуска, байты: его называет только фаза downloading. */
export type SetupTotals = Partial<Record<SetupItem, number>>;

export const NO_TOTALS: SetupTotals = {};

/**
 * Запомнить размеры загрузок, пока статус их называет: скачанный инструмент размер больше
 * не сообщает (сверка, idle до конца всей синхронизации, «updated»), а полоса одна на все
 * три — без памяти общий размер сжимался бы, и полоса прыгала бы вперёд.
 */
export function rememberTotals(prev: SetupTotals, engine: EngineStatus): SetupTotals {
  let out = prev;
  for (const item of SETUP_ITEMS) {
    const p = itemPhase(engine, item);
    if (p?.phase === "downloading" && p.total && out[item] !== p.total) out = { ...out, [item]: p.total };
  }
  return out;
}

/**
 * Общий ход первого запуска: скачано и всего, байты. null — кто-то из недостающих ещё не
 * назвал размер (yt-dlp сверяет подпись сумм до загрузки): полоса пустая, зато потом не
 * сдаёт назад. Скачанный (сверяется, встал, ждёт версии) — его байты целиком; стоявший
 * до запуска — не в счёт.
 */
export function setupProgress(engine: EngineStatus, totals: SetupTotals): { done: number; total: number } | null {
  let done = 0;
  let total = 0;
  for (const item of SETUP_ITEMS) {
    const p = itemPhase(engine, item);
    if (p?.phase === "downloading" && p.total) {
      done += Math.min(p.done, p.total);
      total += p.total;
      continue;
    }
    const size = totals[item];
    if (size === undefined) {
      if (itemDone(engine, item)) continue;
      return null;
    }
    total += size;
    if (itemDone(engine, item)) {
      done += size;
      continue;
    }
    switch (p?.phase) {
      // Скачан: сверяется или ждёт, пока статус назовёт версию
      case "verifying":
      case "idle":
      case "updated":
      case "up_to_date":
        done += size;
        break;
      case "downloading":
        done += Math.min(p.done, size);
        break;
      // Повтор после отказа (checking) и сам отказ — с нуля
      default:
        break;
    }
  }
  return total > 0 ? { done, total } : null;
}

/**
 * Почему первый запуск стоит. yt-dlp не скачался по сети — недостижимо всё: «Нет связи»
 * один раз. Иначе — что именно не встало: свои ffmpeg и Deno идут с сервера загрузки
 * FairSave, yt-dlp — с GitHub, и отказ одного другим не объясняется.
 */
export type SetupFailure = { kind: "offline" } | { kind: "failed"; tool: string; reason: UpdateFailure };

export function setupFailure(engine: EngineStatus): SetupFailure | null {
  const u = engine.update;
  if (!itemDone(engine, "ytdlp") && u.phase === "failed") {
    return u.reason === "network" ? { kind: "offline" } : { kind: "failed", tool: "yt-dlp", reason: u.reason };
  }
  for (const name of TOOL_NAMES) {
    const p = component(engine, name)?.phase;
    if (!itemDone(engine, name) && p?.phase === "failed")
      return { kind: "failed", tool: toolLabel(name), reason: p.reason };
  }
  return null;
}

/** Что «Повторить» на экране первого запуска перезапускает: yt-dlp, свои инструменты или оба. */
export function setupRetry(engine: EngineStatus): { ytdlp: boolean; tools: boolean } {
  const ytdlp = !itemDone(engine, "ytdlp") && engine.update.phase === "failed";
  const tools = TOOL_NAMES.some((n) => !itemDone(engine, n) && component(engine, n)?.phase.phase === "failed");
  return { ytdlp, tools };
}

/** Компонент, в который входит недостающий инструмент: ffprobe — внутри ffmpeg. */
export function toolOf(tool: MissingTool): ToolName {
  return tool === "js_runtime" ? "deno" : "ffmpeg";
}

/**
 * Ночная ли сборка стоит. Канал — то, что запомнено; разовая «ночная» из кнопки
 * канал не меняет, но у её версии четыре компонента.
 */
export function isNightly(engine: EngineStatus | null): boolean {
  if (!engine) return false;
  if (engine.channel === "nightly") return true;
  return (engine.ytdlp_version ?? "").split(".").length >= 4;
}

export interface FooterInfo {
  /** О чём строка — «yt-dlp 2026.08.19 · ночная», «ffmpeg 9.0.2» (номер выпуска, releaseVersion) */
  subject: string;
  /** То же без версии — «yt-dlp», «ffmpeg»: в полосе заголовка macOS состояние важнее номера */
  name: string;
  /** Что с ним сейчас; null — только версия (ночная сборка) */
  status: string | null;
  warning: boolean;
}

/**
 * Фаза обновления одной строкой. null — сказать нечего (спокойная фаза, первая установка).
 * failedKey — отказ не по сети: у yt-dlp и у своего компонента фразы разные.
 */
function phaseStatusText(p: UpdatePhase | ComponentPhase, t: I18n["t"], failedKey: MessageKey): string | null {
  switch (p.phase) {
    case "idle":
      return null;
    case "checking":
      return t("footer.checking");
    case "downloading":
      return t("footer.updating", { percent: p.total ? formatPercent(p.done / p.total) : "…" });
    case "verifying":
      return t("footer.verifying");
    case "updated":
      // Первая установка (from = null) ничего не обновляла; версия — рядом в той же строке
      return p.from === null ? null : t("footer.updated");
    case "up_to_date":
      return t("footer.upToDate");
    case "failed":
      // «Не удалось проверить» — только когда не дошли до сети; полный диск или
      // неверная подпись — это «не удалось обновить»
      return t(p.reason === "network" ? "footer.offline" : failedKey);
    default:
      return assertNever(p);
  }
}

/** Состояние обновления yt-dlp одной строкой: подвал и строка yt-dlp в настройках. */
export function ytdlpStatusText(u: UpdatePhase, t: I18n["t"]): string | null {
  return phaseStatusText(u, t, "footer.failed");
}

/** «ffmpeg 9.0.2»: вне настроек — номер выпуска, без сборочного хвоста (releaseVersion). */
function subjectOf(c: ComponentStatus): string {
  return c.version ? `${toolLabel(c.name)} ${releaseVersion(c.version)}` : toolLabel(c.name);
}

/**
 * Строка подвала — сведённые фазы yt-dlp и компонентов («Обновляю ffmpeg · 34 %»). Порядок —
 * по важности: загрузка yt-dlp, загрузка компонента, проверка, отказы (yt-dlp первым),
 * «обновлено» и ночная. null — сказать нечего, строка не занимает места.
 */
export function footerInfo(
  engine: EngineStatus,
  opts: {
    nightly: boolean;
    updatedShown: boolean;
    ytdlpStatus: string | null;
    /** Про этот компонент экран уже говорит (причина у «Скачать», отказ, этап) — не повторяем */
    mute?: ToolName | null;
  },
  t: I18n["t"],
): FooterInfo | null {
  const u = engine.update;
  const nightly = opts.nightly ? ` · ${t("footer.nightly")}` : "";
  const ytdlp = engine.ytdlp_version ? `yt-dlp ${engine.ytdlp_version}${nightly}` : "yt-dlp";
  const line = (status: string | null, warning: boolean): FooterInfo => ({
    subject: ytdlp,
    name: `yt-dlp${nightly}`,
    status,
    warning,
  });
  const comps = engine.components.filter((c) => c.name !== opts.mute);
  const of = (pred: (c: ComponentStatus) => boolean) => comps.find(pred) ?? null;
  const tool = (c: ComponentStatus, warning = false): FooterInfo => ({
    subject: subjectOf(c),
    name: toolLabel(c.name),
    // В подвале — только обновление: пока копии нет, окно показывает «Настройку»
    status: phaseStatusText(c.phase, t, "footer.failedUpdate"),
    warning,
  });

  if (u.phase === "downloading" || u.phase === "verifying") return line(opts.ytdlpStatus, false);
  const moving = of((c) => c.phase.phase === "downloading" || c.phase.phase === "verifying");
  if (moving) return tool(moving);
  if (u.phase === "checking") return line(opts.ytdlpStatus, false);
  const checking = of((c) => c.phase.phase === "checking");
  if (checking) return tool(checking);
  if (u.phase === "failed") return line(opts.ytdlpStatus, true);
  const failed = of((c) => c.phase.phase === "failed");
  if (failed) return tool(failed, true);
  // «Обновлено» — только после настоящего обновления: первая установка (from = null) не в счёт
  if (u.phase === "updated" && u.from !== null && opts.updatedShown) return line(opts.ytdlpStatus, false);
  if (opts.nightly) return line(null, false);
  return null;
}

/**
 * Номер выпуска без сборочного хвоста: «n9.0.1-11-ge47273f4d9» (BtbN), «9.0.2-fs1» → «9.0.2».
 * Вне настроек — только он; «-fsN» отличает в настройках текущую версию от отката.
 */
export function releaseVersion(version: string): string {
  const m = version.match(/^n?(\d+\.\d+(?:\.\d+)?)/);
  return m ? m[1] : version;
}

/**
 * Итог «Проверить обновления» — по снимку до и последнему после: что-то обновилось —
 * «Обновлено», отказ хоть у одного — «Не удалось проверить», иначе — «Актуальная версия».
 * null — есть новая версия приложения, и о ней говорит своя строка (AppUpdateLine).
 */
export type CheckOutcome = "updated" | "up_to_date" | "failed";

export function checkOutcome(before: EngineStatus, after: EngineStatus): CheckOutcome | null {
  const version = (e: EngineStatus, name: ToolName) => component(e, name)?.version ?? null;
  const changed =
    (after.ytdlp_version !== null && after.ytdlp_version !== before.ytdlp_version) ||
    TOOL_NAMES.some((n) => version(after, n) !== null && version(after, n) !== version(before, n));
  if (changed) return "updated";
  const app = after.app_update.phase;
  const failed =
    after.update.phase === "failed" ||
    app === "check_failed" ||
    after.components.some((c) => c.phase.phase === "failed");
  if (failed) return "failed";
  return app === "off" || app === "idle" ? "up_to_date" : null;
}

/** Движок сам обновляет или ставит что-то прямо сейчас (yt-dlp или свои ffmpeg и Deno). */
export function engineBusy(engine: EngineStatus): boolean {
  return isActive(engine.update) || engine.components.some((c) => isActive(c.phase));
}
