// Отказ → то, что видит человек: одна фраза цвета отказа и не больше одного действия.
// Новый вид отказа или действия в contract.ts не соберётся, пока здесь не решат, что показывать.
import type { EngineStatus, Failure, Problem, Recovery, Repair } from "./contract";
import { assertNever } from "./exhaustive";
import { isNightly, toolLabel, toolOf } from "./engine";
import { type Lang, type MessageKey, translate } from "../i18n";
import type { Os } from "./platform";
import { siteName } from "./url";

export type ProblemAction =
  /** «Повторить»; при retry_after — после обратного отсчёта */
  | "retry"
  | "nightly"
  /** Уже на последней ночной: проверить ещё раз, не вышла ли новая */
  | "check_update"
  | "choose_folder"
  /** Полон диск папки сохранения: другая папка на нём не поможет; открывает тот же выбор папки */
  | "choose_disk"
  | "reload"
  | "no_subs";

/**
 * Цвет отказа — по тому, можно ли выбраться: красный — невозможное и ошибка в самой ссылке
 * (как ошибка поля); есть действие или можно подождать — жёлтый; нужна другая ссылка или
 * вход (плейлист, канал, токен) — серый.
 */
export type ProblemTone = "danger" | "warning" | "dim";

export interface ProblemView {
  tone: ProblemTone;
  headline: string;
  action: ProblemAction | null;
}

export interface ProblemContext {
  stage: "probe" | "download";
  engine: EngineStatus | null;
  os: Os;
  lang: Lang;
  /** Ссылка: по ней называется сайт в тексте отказа */
  url?: string | null;
  /** DRM только у части форматов (MediaInfo.has_drm): отказ скачивания — про этот формат */
  partialDrm?: boolean;
  /** Подпись строки, на которую после отказа DRM ушёл выбор (withDrmFailure) */
  drmNext?: string | null;
  /** Ночную сборку проверили: новее установленной нет */
  noNewer?: boolean;
}

export function toneFor(
  { failure, recovery }: Pick<Problem, "failure" | "recovery">,
  ctx: Pick<ProblemContext, "stage" | "partialDrm"> = { stage: "probe" },
): ProblemTone {
  switch (failure.kind) {
    // DRM у одного формата — не тупик: другой формат может пройти
    case "drm":
      return ctx.stage === "download" && ctx.partialDrm ? "warning" : "danger";
    case "invalid_url":
    case "truncated_url":
    case "site_not_found":
      return "danger";
    // «Нечего скачать» — не сбой: ссылка открылась, в ней просто нет медиа (как у плейлиста)
    case "playlist":
    case "channel":
    case "no_formats":
      return "dim";
  }
  switch (recovery.action) {
    case "impossible":
      return "danger";
    case "retry_now":
    case "retry_after":
    case "update_extractor":
    case "install_tool":
    case "fix_locally":
      return "warning";
    case "provide_cookies":
    case "enable_po_token":
      return "dim";
    default:
      return assertNever(recovery);
  }
}

const did = (problem: Problem, action: Repair["action"]) => problem.repairs.some((r) => r.action === action);

/** Движок пробовал починить и не смог — по машинной причине. */
function couldNot(problem: Problem, reason: Extract<Repair, { action: "not_possible" }>["reason"]): boolean {
  return problem.repairs.some((r) => r.action === "not_possible" && r.reason === reason);
}

/** Обновиться не вышло — свежий yt-dlp не пробовали. */
const updateNeverRan = (problem: Problem) => couldNot(problem, "update_failed") && !did(problem, "updated_extractor");

/** Стоит самое новое, что есть: ждать исправления, а не ставить ночную сборку. */
const newest = (ctx: ProblemContext) => isNightly(ctx.engine) || !!ctx.noNewer;

function headlineFor(failure: Failure, problem: Problem, ctx: ProblemContext): string {
  const { lang, os } = ctx;
  const site = siteName(ctx.url) ?? translate(lang, "site.generic");
  const t = (k: MessageKey, p?: Record<string, string | number>) => translate(lang, k, { site, ...p });
  switch (failure.kind) {
    case "http_error":
      return t(failure.status >= 500 ? "p.http_error.h5xx" : "p.http_error.h4xx", { status: failure.status });
    case "sabr_only":
    case "po_token_required":
      // Провайдер токенов движок ставит сам, и отказ доходит до окна, только если не помогло
      if (couldNot(problem, "po_token_failed")) return t("p.pot.hFailed");
      if (couldNot(problem, "po_token_already_installed") || did(problem, "installed_po_token")) {
        return t("p.pot.hInstalled");
      }
      return t(`p.${failure.kind}.h`);
    case "drm":
      if (ctx.stage !== "download" || !ctx.partialDrm) return t("p.drm.h");
      return ctx.drmNext ? t("p.drm.hFormatSelected", { format: ctx.drmNext }) : t("p.drm.hFormat");
    case "extractor_outdated":
      if (updateNeverRan(problem)) return t("p.extractor_outdated.hUpdateFailed");
      return t(newest(ctx) ? "p.extractor_outdated.hNightly" : "p.extractor_outdated.h");
    // Временная папка задания — на системном диске: другая папка сохранения не поможет
    case "no_disk_space":
      return t(failure.in_output ? "p.no_disk_space.h" : "p.no_disk_space.hSystem");
    case "playlist":
      return t(failure.count === 0 ? "p.no_formats.h" : "p.playlist.h");
    // Пока инструмента нет, окно показывает «Настройку»: этот отказ виден, когда он уже встал
    case "missing_tool":
      return t("p.missing_tool.h", { tool: toolLabel(toolOf(failure.tool)) });
    case "folder_not_writable":
      if (os === "mac") return t("p.folder_not_writable.hMac");
      return t(os === "windows" ? "p.folder_not_writable.hWin" : "p.folder_not_writable.h");
    default:
      return t(`p.${failure.kind}.h`);
  }
}

function actionFor(recovery: Recovery, problem: Problem, ctx: ProblemContext): ProblemAction | null {
  const { failure } = problem;
  switch (recovery.action) {
    // Входа в аккаунт пока нет — это говорит сама фраза
    case "impossible":
    case "provide_cookies":
      return null;
    // Движок уже ставил провайдер; его запуск может сорваться случайно — повтор даёт ещё один
    case "enable_po_token":
    case "retry_after":
    case "install_tool":
      return "retry";
    case "update_extractor":
      // Обновление не удалось — повтор запустит его снова (починка движка), а
      // ночная сборка пошла бы тем же упавшим путём
      if (updateNeverRan(problem)) return "retry";
      return newest(ctx) ? "check_update" : "nightly";
    case "retry_now":
      if (failure.kind === "format_unavailable") return "reload";
      if (failure.kind === "subtitles_failed") return ctx.stage === "download" ? "no_subs" : null;
      return "retry";
    case "fix_locally":
      if (failure.kind === "no_disk_space" && !failure.in_output) return "retry";
      // Проба ничего не пишет в папку сохранения — выбирать другую бессмысленно
      if (ctx.stage !== "download") return null;
      return failure.kind === "no_disk_space" ? "choose_disk" : "choose_folder";
    default:
      return assertNever(recovery);
  }
}

export function describeProblem(problem: Problem, ctx: ProblemContext): ProblemView {
  return {
    headline: headlineFor(problem.failure, problem, ctx),
    tone: toneFor(problem, ctx),
    action: actionFor(problem.recovery, problem, ctx),
  };
}

/** Журнал ошибок: технические строки без адресов и токенов — их вычистил бэкенд (extract/detail.rs). */
export function logOf({ detail, failure }: Problem): string {
  return detail || (failure.kind === "unrecognized" ? failure.detail : "");
}
