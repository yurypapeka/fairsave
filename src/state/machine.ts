// Машина состояний окна: окно — её отображение. Редьюсер чистый: время и id приходят
// в событиях, эффекты — в store.ts.
import type {
  DownloadEvent,
  DownloadNote,
  DownloadRequest,
  DownloadResponse,
  EngineStatus,
  Problem,
  ProbeEvent,
  ProbeResponse,
  Repair,
  Repairing,
} from "../lib/contract";
import { assertNever } from "../lib/exhaustive";
import { NO_TOTALS, type SetupTotals, rememberTotals, setupVisible } from "../lib/engine";
import { normalizeUrl } from "../lib/url";
import type { DefaultChoice, LastChoice } from "../lib/settings";
import {
  type Form,
  type FormEdit,
  type FormRestore,
  applyFormEdit,
  formRestore,
  makeForm,
  withDrmFailure,
} from "./form";
import { type Job, applyProgress, applyRepaired, applyRepairing, repairingOf, startJob } from "./job";
import { isFailed } from "./selectors";

export interface ProblemState {
  problem: Problem;
  since: number;
  /** retry_after: раньше этого момента «Повторить» не принимается */
  retryAt: number | null;
  /** Идёт действие по отказу: выбор папки или ночная сборка */
  pending: boolean;
  /** Ночную сборку проверили: новее установленной нет */
  noNewer: boolean;
  detailsOpen: boolean;
}

export interface DoneResult {
  path: string;
  bytes: number;
  notes: DownloadNote[];
  repairs: Repair[];
  request: DownloadRequest;
}

export type Screen =
  | { name: "idle" }
  | {
      name: "probing";
      url: string;
      probeId: string;
      startedAt: number;
      repairing: Repairing | null;
      repairs: Repair[];
      /** Когда кончилась последняя починка: с неё начинается новая попытка чтения */
      repairedAt: number | null;
      restore: FormRestore | null;
    }
  | ({ name: "probe_failed"; url: string; restore: FormRestore | null } & ProblemState)
  /** cancelled — короткая заметка «Загрузка отменена» */
  | { name: "ready"; url: string; form: Form; cancelled: boolean }
  | { name: "downloading"; url: string; form: Form; job: Job }
  | ({ name: "download_failed"; url: string; form: Form } & ProblemState)
  | { name: "done"; url: string; form: Form; result: DoneResult };

export interface State {
  /** Движок живёт сам по себе: обновление yt-dlp не блокирует форму */
  engine: EngineStatus | null;
  /**
   * Размеры загрузок первого запуска (rememberTotals): скачанный инструмент размер уже не
   * называет, а полоса одна на все три. Вне первого запуска — пусто.
   */
  setupTotals: SetupTotals;
  screen: Screen;
}

export type StateEvent =
  | { type: "engine"; status: EngineStatus }
  | { type: "submit"; text: string; probeId: string; now: number }
  | { type: "reprobe"; probeId: string; now: number }
  | { type: "probe_event"; probeId: string; event: ProbeEvent; now: number }
  | {
      type: "probe_done";
      probeId: string;
      response: ProbeResponse;
      preset: DefaultChoice;
      /** Выбор прошлого скачивания — для preset «last» */
      last?: LastChoice | null;
      now: number;
      uiLang?: string;
    }
  | { type: "probe_error"; probeId: string; message: string; now: number }
  | { type: "clear" }
  /** Правки формы — form.ts applyFormEdit */
  | FormEdit
  | { type: "download"; request: DownloadRequest; now: number }
  | { type: "download_event"; jobId: string; event: DownloadEvent; now: number }
  | { type: "download_done"; jobId: string; response: DownloadResponse; now: number }
  | { type: "download_error"; jobId: string; message: string; now: number }
  | { type: "cancel" }
  /** Действие по отказу началось или кончилось ничем */
  | { type: "pending"; on: boolean }
  /** Ночную сборку проверили: новее установленной нет */
  | { type: "no_newer" }
  | { type: "toggle_details" }
  | { type: "back_to_form" }
  | { type: "dismiss_cancelled" }
  /** Окно не смогло нарисовать экран (CrashGuard) */
  | { type: "crashed"; message: string; now: number };

export const initialState: State = { engine: null, setupTotals: NO_TOTALS, screen: { name: "idle" } };

/** Не ссылка — отказ, собранный окном без бэкенда. */
function invalidUrlProblem(): Problem {
  return { failure: { kind: "invalid_url" }, recovery: { action: "impossible" }, detail: "", repairs: [] };
}

/** Упал сам вызов команды (IPC) или окно, а не yt-dlp. */
function localErrorProblem(detail: string): Problem {
  return { failure: { kind: "local_error", detail }, recovery: { action: "retry_now" }, detail, repairs: [] };
}

/**
 * Сколько ждать перед «Повторить». Не начавшийся эфир бэкенд отдаёт как retry_after 300 с,
 * но когда он начнётся, не знает никто — его повторяют сразу.
 */
function waitFor(problem: Problem): number | null {
  const r = problem.recovery;
  if (r.action !== "retry_after" || problem.failure.kind === "live_not_started") return null;
  return r.seconds;
}

function problemState(problem: Problem, now: number): ProblemState {
  const wait = waitFor(problem);
  return {
    problem,
    since: now,
    retryAt: wait === null ? null : now + wait * 1000,
    pending: false,
    noNewer: false,
    detailsOpen: false,
  };
}

/** Действие по отказу закончилось ничем — кнопка перестаёт крутиться, форма снова правится. */
function releasePending(state: State): State {
  const s = state.screen;
  return isFailed(s) && s.pending ? { ...state, screen: { ...s, pending: false } } : state;
}

function probing(url: string, probeId: string, now: number, restore: FormRestore | null): Screen {
  return {
    name: "probing",
    url,
    probeId,
    startedAt: now,
    repairing: null,
    repairs: [],
    repairedAt: null,
    restore,
  };
}

/**
 * Правка формы в ready и download_failed. Любая правка гасит «Загрузка отменена»; правка
 * выбора после отказа возвращает в ready — отказ был про прошлый запрос. dismiss: false —
 * правка, которая запрос не меняет («Показать ещё»): карточка остаётся.
 */
function editForm(state: State, edit: (form: Form) => Form | null, dismiss = true): State {
  const s = state.screen;
  if (s.name !== "ready" && s.name !== "download_failed") return state;
  // Идёт действие по отказу (папка, ночная сборка) — форму не трогаем
  if (s.name === "download_failed" && s.pending) return state;
  const form = edit(s.form);
  if (!form || form === s.form) return state;
  // Отказ с ожиданием (retry_after) — про сайт, а не про выбор: карточка с отсчётом остаётся,
  // правка сохраняется, повтор — по сроку («download» проверяет retryAt; у правки нет now).
  if (s.name === "download_failed" && (!dismiss || s.retryAt !== null)) return { ...state, screen: { ...s, form } };
  return { ...state, screen: { name: "ready", url: s.url, form, cancelled: false } };
}

/** Отсчёт retry_after ещё идёт. */
const waiting = (s: ProblemState, now: number) => s.retryAt !== null && now < s.retryAt;

export function reduce(state: State, event: StateEvent): State {
  const s = state.screen;
  switch (event.type) {
    case "engine":
      if (state.engine && event.status.rev < state.engine.rev) return state;
      return {
        ...state,
        engine: event.status,
        setupTotals: setupVisible(event.status) ? rememberTotals(state.setupTotals, event.status) : NO_TOTALS,
      };

    case "submit": {
      // Одна загрузка за раз: поле во время загрузки только для чтения
      if (s.name === "downloading") return state;
      // Настройка: поля нет, но ⌘V и перетаскивание доходят сюда — ждём, пока встанут все три
      if (setupVisible(state.engine)) return state;
      const url = normalizeUrl(event.text);
      if (!url) {
        return {
          ...state,
          screen: {
            name: "probe_failed",
            url: event.text.trim(),
            restore: null,
            ...problemState(invalidUrlProblem(), event.now),
          },
        };
      }
      if (s.name === "probing" && s.url === url) return state;
      // Та же ссылка, что в форме (случайный ⌘V): новая проба сбросила бы отрезок и выбор
      if ((s.name === "ready" || s.name === "download_failed") && s.url === url) return state;
      // Отсчёт retry_after у пробы: та же ссылка ждёт срока, как и «Повторить»
      if (s.name === "probe_failed" && s.url === url && waiting(s, event.now)) return state;
      return { ...state, screen: probing(url, event.probeId, event.now, null) };
    }

    case "reprobe": {
      if (!isFailed(s)) return state;
      if (waiting(s, event.now) || s.problem.failure.kind === "invalid_url") return releasePending(state);
      // Окно упало до ссылки (crashed): читать нечего
      if (!s.url) return { ...state, screen: { name: "idle" } };
      const restore = s.name === "probe_failed" ? s.restore : formRestore(s.form);
      return { ...state, screen: probing(s.url, event.probeId, event.now, restore) };
    }

    case "probe_event": {
      if (s.name !== "probing" || s.probeId !== event.probeId) return state;
      const e = event.event;
      switch (e.event) {
        case "repairing":
          return { ...state, screen: { ...s, repairing: repairingOf(e) } };
        case "repaired":
          return {
            ...state,
            screen: { ...s, repairing: null, repairs: [...s.repairs, e.repair], repairedAt: event.now },
          };
        default:
          return assertNever(e);
      }
    }

    case "probe_done": {
      // Устаревший ответ (человек уже вставил другую ссылку или очистил поле)
      if (s.name !== "probing" || s.probeId !== event.probeId) return state;
      const r = event.response;
      switch (r.status) {
        case "ok": {
          const form = makeForm({
            probeId: event.probeId,
            media: r.media,
            ladder: r.ladder,
            presets: r.presets,
            preset: event.preset,
            last: event.last ?? null,
            uiLang: event.uiLang,
            restore: s.restore,
          });
          return { ...state, screen: { name: "ready", url: s.url, form, cancelled: false } };
        }
        case "failed":
          return {
            ...state,
            screen: {
              name: "probe_failed",
              url: s.url,
              restore: s.restore,
              ...problemState(r.problem, event.now),
            },
          };
        default:
          return assertNever(r);
      }
    }

    case "probe_error": {
      if (s.name !== "probing" || s.probeId !== event.probeId) return state;
      return {
        ...state,
        screen: {
          name: "probe_failed",
          url: s.url,
          restore: s.restore,
          ...problemState(localErrorProblem(event.message), event.now),
        },
      };
    }

    case "clear":
      if (s.name === "downloading") return state;
      return { ...state, screen: { name: "idle" } };

    case "select_quality":
    case "select_variant":
    case "select_audio":
    case "select_language":
    case "toggle_video":
    case "toggle_audio":
    case "set_trim":
    case "toggle_subs":
    case "set_subs":
    case "toggle_sponsor":
    case "toggle_more_audio":
      return editForm(state, (form) => applyFormEdit(form, event), event.type !== "toggle_more_audio");

    case "download": {
      if (s.name !== "ready" && s.name !== "download_failed") return state;
      // Отказ в повторе снимает «идёт действие»: иначе крутилка вечна, а форма заперта (editForm)
      if (s.name === "download_failed" && waiting(s, event.now)) return releasePending(state);
      const job = startJob(event.request, s.form, event.now);
      return { ...state, screen: { name: "downloading", url: s.url, form: s.form, job } };
    }

    case "download_event": {
      if (s.name !== "downloading" || s.job.id !== event.jobId) return state;
      const e = event.event;
      let job: Job;
      switch (e.event) {
        case "planned":
          job = s.job.fileStem === e.file_stem ? s.job : { ...s.job, fileStem: e.file_stem };
          break;
        case "progress":
          job = applyProgress(s.job, e.progress, event.now);
          break;
        case "repairing":
          job = applyRepairing(s.job, e);
          break;
        case "repaired":
          job = applyRepaired(s.job, e.repair, event.now);
          break;
        default:
          return assertNever(e);
      }
      return job === s.job ? state : { ...state, screen: { ...s, job } };
    }

    case "download_done": {
      if (s.name !== "downloading" || s.job.id !== event.jobId) return state;
      const r = event.response;
      switch (r.status) {
        case "finished":
          return {
            ...state,
            screen: {
              name: "done",
              url: s.url,
              form: s.form,
              result: { path: r.path, bytes: r.bytes, notes: r.notes, repairs: r.repairs, request: s.job.request },
            },
          };
        case "cancelled":
          return { ...state, screen: { name: "ready", url: s.url, form: s.form, cancelled: true } };
        case "failed": {
          // DRM у части форматов (has_drm): формат помечаем, выбор уходит на следующую годную строку
          const partialDrm = r.problem.failure.kind === "drm" && s.form.media.has_drm;
          return {
            ...state,
            screen: {
              name: "download_failed",
              url: s.url,
              form: partialDrm ? withDrmFailure(s.form, s.job.request) : s.form,
              ...problemState(r.problem, event.now),
            },
          };
        }
        default:
          return assertNever(r);
      }
    }

    case "download_error": {
      if (s.name !== "downloading" || s.job.id !== event.jobId) return state;
      return {
        ...state,
        screen: {
          name: "download_failed",
          url: s.url,
          form: s.form,
          ...problemState(localErrorProblem(event.message), event.now),
        },
      };
    }

    case "cancel":
      if (s.name !== "downloading" || s.job.cancelling) return state;
      return { ...state, screen: { ...s, job: { ...s.job, cancelling: true } } };

    case "pending":
      if (!event.on) return releasePending(state);
      return isFailed(s) ? { ...state, screen: { ...s, pending: true } } : state;

    case "no_newer":
      return isFailed(s) ? { ...state, screen: { ...s, pending: false, noNewer: true } } : state;

    case "toggle_details":
      if (!isFailed(s)) return state;
      return { ...state, screen: { ...s, detailsOpen: !s.detailsOpen } };

    case "back_to_form":
      if (s.name !== "done" && s.name !== "download_failed") return state;
      return { ...state, screen: { name: "ready", url: s.url, form: s.form, cancelled: false } };

    case "dismiss_cancelled":
      return s.name === "ready" && s.cancelled ? { ...state, screen: { ...s, cancelled: false } } : state;

    case "crashed":
      return {
        ...state,
        screen: {
          name: "probe_failed",
          url: "url" in s ? s.url : "",
          restore: null,
          ...problemState(localErrorProblem(event.message), event.now),
        },
      };

    default:
      return assertNever(event);
  }
}
