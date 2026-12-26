// Что окно читает из состояния: производные машины без переходов. Чистые функции.
import type { Problem, ToolName } from "../lib/contract";
import { setupFailure, setupVisible, toolOf } from "../lib/engine";
import { trimSuffix } from "../lib/format";
import { normalizeUrl } from "../lib/url";
import type { Screen, State } from "./machine";
import { predictedExt } from "./request";

export type FailedScreen = Extract<Screen, { name: "probe_failed" | "download_failed" }>;

/** Отказ на экране — чтения ссылки или скачивания. */
export function isFailed(screen: Screen): screen is FailedScreen {
  return screen.name === "probe_failed" || screen.name === "download_failed";
}

/**
 * Метка отказа на экране (ProblemState.since); null — не отказ. Действие по отказу
 * запоминает её и повторяет задание, только если на экране всё тот же отказ.
 */
export function problemSince(screen: Screen): number | null {
  return isFailed(screen) ? screen.since : null;
}

/**
 * Имя файла: на «Скачать» — предсказанное, во время загрузки — по запросу задания, а не по живым
 * настройкам, и выбранное бэкендом («… (2)»), когда пришло. null — формы нет. Расширения сайт
 * не назвал (прямая ссылка без него в адресе) — имя без расширения.
 */
export function fileNameOf(screen: Screen, editorReady: boolean): string | null {
  if (!("form" in screen)) return null;
  const { form } = screen;
  const job = screen.name === "downloading" ? screen.job : null;
  const stem = job?.fileStem ?? form.media.file_stem + (form.trim ? trimSuffix(form.trim) : "");
  const ext = predictedExt(form, job ? job.request.editor_ready : editorReady);
  return ext ? `${stem}.${ext}` : stem;
}

/** Через сколько мс чтения сказать «всё ещё читаю» (пробы идут 0.6–2.6 с, выброс — 9.5 с) */
export const SLOW_MS = 8000;

export type ProbingStatus = "repairing" | "retrying" | "slow" | "reading";

/**
 * Строка под полем при чтении ссылки. «Всё ещё читаю» меряем от начала текущей попытки:
 * после починки сначала «Пробую ещё раз». not_possible повтора не запускает.
 */
export function probingStatus(screen: Extract<Screen, { name: "probing" }>, now: number): ProbingStatus {
  if (screen.repairing) return "repairing";
  const last = screen.repairs[screen.repairs.length - 1];
  const retried = !!last && last.action !== "not_possible";
  const from = retried && screen.repairedAt !== null ? screen.repairedAt : screen.startedAt;
  if (now - from > SLOW_MS) return "slow";
  return retried ? "retrying" : "reading";
}

/**
 * Текст мимо поля ссылки (⌘V где угодно, перетаскивание). На экране с формой не ссылка
 * экран не трогает — заметка под полем; формы нет — та же вставка, что в поле.
 */
export function outsideText(state: State, text: string | null): "busy" | "setup" | "no_link" | "submit" {
  if (state.screen.name === "downloading") return "busy";
  if (setupVisible(state.engine)) return "setup";
  if (text && normalizeUrl(text)) return "submit";
  return text?.trim() && !("form" in state.screen) ? "submit" : "no_link";
}

/**
 * Строка движка молчит, пока экран сам показывает ход починки: обновление yt-dlp во время
 * загрузки, любая починка при чтении ссылки (ProbingView).
 */
export function footerHidden(state: State): boolean {
  const s = state.screen;
  if (s.name === "probing") return s.repairing !== null;
  return s.name === "downloading" && s.job.repairing?.action === "update_extractor";
}

/**
 * Про какой свой компонент экран уже говорит сам — строка движка о нём молчит: починка
 * install_tool во время загрузки, отказ missing_tool.
 */
export function footerMute(state: State): ToolName | null {
  const s = state.screen;
  if (s.name === "downloading" && s.job.repairing?.action === "install_tool") return s.job.repairing.tool;
  if (isFailed(s) && s.problem.failure.kind === "missing_tool") return toolOf(s.problem.failure.tool);
  return null;
}

/** Раскладка окна по экрану. */
export interface Layout {
  /** Настройка: полоса на месте поля ссылки, пока не встали yt-dlp, ffmpeg и Deno */
  setup: boolean;
  /** Поле (полоса) посередине окна: пустое окно, чтение ссылки, отказ чтения, настройка; пришла форма — наверху */
  centered: boolean;
  /** Тень у поля посередине — пока под ним нет фразы отказа вплотную */
  alone: boolean;
  /** Под полем (полосой) посередине — фраза отказа */
  failed: boolean;
  /** Отказ чтения: поле обводится его цветом (toneFor) */
  fieldProblem: Problem | null;
}

export function layoutOf(state: State): Layout {
  const s = state.screen;
  const setup = setupVisible(state.engine);
  return {
    setup,
    centered: setup || s.name === "idle" || s.name === "probing" || s.name === "probe_failed",
    alone: s.name === "idle" || s.name === "probing",
    failed: setup ? !!state.engine && setupFailure(state.engine) !== null : s.name === "probe_failed",
    fieldProblem: s.name === "probe_failed" && !setup ? s.problem : null,
  };
}
