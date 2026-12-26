// Отладочный прогон настоящего окна. Бэкенд в debug-сборке отдаёт сценарий из FAIRSAVE_E2E
// (команда e2e_script), окно проходит его как человек — вставка → форма → выбор → «Скачать»
// → при желании «Отменить», — а каждый переход машины уходит JSON-строкой в e2e_log
// («[e2e] <line>» в stdout).
//
// Модуль грузится только динамическим импортом под __FAIRSAVE_E2E__ (main.tsx): в релизе
// ни его, ни имён команд e2e_* нет. Флаг, а не import.meta.env.DEV: `tauri build --debug`
// собирает фронтенд как production (DEV = false).
import { invoke, isTauri } from "@tauri-apps/api/core";
import { effectiveSponsor, effectiveSubtitles, tracksOf } from "../state/form";
import type { State, StateEvent } from "../state/machine";
import { predictedExt } from "../state/request";
import type { Store } from "../state/store";
import { api } from "./api";
import { isInstalled, setupProgress, setupVisible } from "./engine";
import type { EngineStatus, Repairing } from "./contract";
import { cspViolations, onCspViolation, styleHealth } from "./cspWatch";
import { getSettings, initSettings } from "./settings";

/**
 * Что человек нажал бы после задания:
 *   settle          дождаться конца проверки при старте (у yt-dlp итог, свои компоненты
 *                   стоят или честно не встали)
 *   sync            проверить ffmpeg и Deno сейчас — то же, что фоновая проверка раз в 6 часов
 *   licenses        открыть «О программе и лицензии» (в лог — весь ответ licenses())
 *   app_check       «Проверить обновления» — о самом приложении
 *   app_install     дождаться «Доступна версия …» и нажать «Установить»
 *   app_restart     дождаться «установится при выходе» и нажать «Перезапустить»
 *   trim:<a>-<b>    вернуться к форме готового задания и скачать отрезок a–b с той же
 *                   пробы (без нового извлечения: --load-info-json)
 *   wait:<мс>       пауза: снаружи в это время меняют издателя (манифест, сеть)
 */
const STEPS = ["settle", "sync", "licenses", "app_check", "app_install", "app_restart"] as const;
type NamedStep = (typeof STEPS)[number];
type E2EStep = NamedStep | `trim:${number}-${number}` | `wait:${number}`;

export interface E2EScript {
  /** Без ссылки прогон только ждёт движок и выполняет `then` (запуск без пробы) */
  url?: string;
  /** Нажать «Скачать»; без этого прогон заканчивается на готовой форме */
  download?: boolean;
  /** Строка видео и звук по id формата — как щелчок по списку (маленькие форматы для E2E) */
  video?: string;
  audio?: string;
  /** Включить встроенные субтитры (язык — какой выбрала форма) */
  subs?: boolean;
  /** Включить метки SponsorBlock (режим — из настроек, по умолчанию «главами») */
  sponsor?: boolean;
  /** Отрезок в секундах, как его выставил бы триммер */
  section?: [number, number];
  /** Нажать «Отменить» через столько мс после начала загрузки */
  cancelAfterMs?: number;
  /** Папка для этого прогона; настройки человека не трогаем */
  outDir?: string;
  /** После задания (без ссылки — сразу после готовности движка) */
  then?: E2EStep[];
}

function parseStep(x: unknown): E2EStep | null {
  if (typeof x !== "string") return null;
  const named = STEPS.find((s) => s === x);
  if (named) return named;
  const t = /^trim:(\d+(?:\.\d+)?)-(\d+(?:\.\d+)?)$/.exec(x);
  if (t) return `trim:${Number(t[1])}-${Number(t[2])}`;
  const m = /^wait:(\d{1,6})$/.exec(x);
  return m && `wait:${Number(m[1])}`;
}

/** Сколько ждать формы: проба 1.4 с, с починкой — 23 с; берём с запасом */
const PROBE_TIMEOUT_MS = 180_000;
/** Сколько ждать конца загрузки: 4K целиком при 28 МБ/с — ≈50 с, отрезок 300 с — ≈2 мин */
const DOWNLOAD_TIMEOUT_MS = 30 * 60_000;
/** Сколько ждать готовности yt-dlp при первом запуске (архив ≈54 МБ) */
const ENGINE_TIMEOUT_MS = 300_000;

/** Сценарий из бэкенда проверяем: руками написанный JSON не должен ронять окно. */
export function parseScript(raw: unknown): E2EScript | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  const text = (v: unknown) => (typeof v === "string" && v ? v : undefined);
  const flag = (v: unknown) => (typeof v === "boolean" ? v : undefined);
  const number = (v: unknown): v is number => typeof v === "number" && Number.isFinite(v);
  const then = Array.isArray(r.then) ? r.then.map(parseStep).filter((x) => x !== null) : [];
  const url = text(r.url);
  // Ни ссылки, ни шагов — делать нечего: сценария нет
  if (!url && !then.length) return null;
  const section = Array.isArray(r.section) && r.section.length === 2 && r.section.every(number) ? r.section : null;
  const script: E2EScript = {
    url,
    download: flag(r.download),
    video: text(r.video),
    audio: text(r.audio),
    subs: flag(r.subs),
    sponsor: flag(r.sponsor),
    section: section ? [section[0], section[1]] : undefined,
    cancelAfterMs: number(r.cancelAfterMs) && r.cancelAfterMs >= 0 ? r.cancelAfterMs : undefined,
    outDir: text(r.outDir),
    then: then.length ? then : undefined,
  };
  return script;
}

/**
 * Сжатое состояние для строки лога: имя экрана и то, что на нём важно.
 * Полное состояние не пишем — в нём вся лестница форматов (десятки КБ на строку).
 */
export function summarize(state: State): Record<string, unknown> {
  const s = state.screen;
  const base = { screen: s.name };
  switch (s.name) {
    case "idle":
      return base;
    case "probing":
      return { ...base, url: s.url, ...repairingSummary(s.repairing), repairs: s.repairs };
    case "probe_failed":
    case "download_failed": {
      const { failure, recovery, repairs } = s.problem;
      return { ...base, failure, recovery, repairs };
    }
    case "ready": {
      const t = tracksOf(s.form);
      const { editorReady, sponsorMode } = getSettings();
      return {
        ...base,
        title: s.form.media.title,
        video: t.video?.format_id ?? null,
        audio: t.audio?.format_id ?? null,
        ext: predictedExt(s.form, editorReady),
        trim: s.form.trim,
        subs: effectiveSubtitles(s.form)?.lang ?? null,
        sponsor: effectiveSponsor(s.form, sponsorMode),
        cancelled: s.cancelled,
      };
    }
    case "downloading": {
      const j = s.job;
      return {
        ...base,
        job: j.id,
        stage: j.current,
        phase: j.last.phase,
        overall: Math.round(j.overall * 1000) / 1000,
        ...repairingSummary(j.repairing),
        cancelling: j.cancelling,
      };
    }
    case "done": {
      const { path, bytes, notes, repairs } = s.result;
      return { ...base, path, bytes, notes, repairs };
    }
  }
}

/** Починка в логе — двумя полями, как их шлёт бэкенд. */
function repairingSummary(r: Repairing | null) {
  return { repairing: r?.action ?? null, repairing_tool: r?.action === "install_tool" ? r.tool : null };
}

/** Событие без тяжёлых данных: ответ пробы целиком в лог не идёт. */
function eventSummary(e: StateEvent): Record<string, unknown> {
  const { type } = e;
  switch (e.type) {
    case "engine":
      return {
        type,
        ytdlp: e.status.ytdlp_version,
        rev: e.status.rev,
        update: e.status.update.phase,
        // Имя, версия, фаза и байты — живой прогон первого запуска должен показать
        // установку «с ходом», а не только итог
        tools: e.status.components.map((c) => [
          c.name,
          c.version,
          c.phase.phase === "downloading" ? `${c.phase.done}/${c.phase.total ?? "?"}` : c.phase.phase,
        ]),
        app: e.status.app_update,
      };
    case "probe_event":
    case "download_event":
      return { type, event: e.event };
    case "probe_done":
      return { type, status: e.response.status, repairs: e.response.status === "ok" ? e.response.repairs : undefined };
    case "download_done":
      return { type, status: e.response.status };
    case "download":
      return { type, request: e.request };
    default:
      return { type };
  }
}

function log(line: Record<string, unknown>): void {
  void invoke("e2e_log", { line: JSON.stringify(line) }).catch(() => undefined);
}

const stateOf = (store: Store): State => store.getSnapshot().state;

function waitFor(store: Store, pred: (s: State) => boolean, timeoutMs: number): Promise<State | null> {
  return new Promise((resolve) => {
    if (pred(stateOf(store))) return resolve(stateOf(store));
    const finish = (s: State | null) => {
      clearTimeout(timer);
      unsubscribe();
      resolve(s);
    };
    const timer = setTimeout(() => finish(null), timeoutMs);
    const unsubscribe = store.subscribe(() => {
      if (pred(stateOf(store))) finish(stateOf(store));
    });
  });
}

/** Начало прогона: у строк шагов то же время «t», что у переходов машины */
let runT0 = 0;
const at = () => Math.round(performance.now() - runT0);
/** Прогон один на процесс окна: перезагрузка страницы его не повторяет */
const RAN_KEY = "fairsave.e2e.ran";

/** Запустить сценарий, если бэкенд его отдал. */
export async function runE2E(store: Store): Promise<void> {
  if (!__FAIRSAVE_E2E__ || !isTauri() || sessionStorage.getItem(RAN_KEY)) return;
  const script = parseScript(await invoke<unknown>("e2e_script").catch(() => null));
  if (!script) return;
  sessionStorage.setItem(RAN_KEY, "1");

  // Папка прогона — в настройки ЭТОЙ сессии, и только в память: иначе она ушла бы в settings.json
  // настоящего каталога приложения на машине владельца
  if (script.outDir) {
    await initSettings(
      { load: async () => ({ ...getSettings() }), save: async () => undefined },
      { outDir: script.outDir },
    );
  }

  runT0 = performance.now();
  let prev = stateOf(store).screen.name;
  // CSP (lib/cspWatch.ts): что накопилось до прогона — в строку «start», новое — сразу
  const offCsp = onCspViolation((v) => log({ t: at(), e2e: "csp", violation: v }));
  const offState = store.watch((s, e) => {
    const next = s.screen.name;
    // Полоса первого запуска (setupProgress): живой прогон должен показать, что она не
    // сдаёт назад и не стоит пустой, когда размеры уже названы
    const setup =
      e.type === "engine" && setupVisible(s.engine) ? { setup: setupProgress(e.status, s.setupTotals) } : {};
    log({ t: at(), from: prev, to: next, event: eventSummary(e), state: summarize(s), ...setup });
    prev = next;
  });

  log({ t: 0, e2e: "start", script, csp: { violations: cspViolations(), ...styleHealth() } });
  const outcome = await drive(store, script);
  const csp = { violations: cspViolations().length, ...styleHealth() };
  log({ t: at(), e2e: "end", outcome, state: summarize(stateOf(store)), csp });
  // Ещё 3 с слушаем: сообщение канала может прийти позже ответа команды —
  // такие строки видно по t больше, чем у «end».
  setTimeout(() => {
    offState();
    offCsp();
  }, 3000);
}

async function drive(store: Store, script: E2EScript): Promise<string> {
  // Первый запуск: поля нет, пока не встали yt-dlp, ffmpeg и Deno — человек бы подождал
  const engine = await waitFor(store, (s) => !!s.engine && !setupVisible(s.engine), ENGINE_TIMEOUT_MS);
  if (!engine) return "engine_not_ready";

  const outcome = script.url ? await job(store, script, script.url) : "engine_ready";
  for (const step of script.then ?? []) await runStep(store, step);
  return outcome;
}

/** Задание целиком, как его прошёл бы человек; итог — строкой для лога. */
async function job(store: Store, script: E2EScript, url: string): Promise<string> {
  const { actions } = store;
  actions.submit(url);
  const probed = await waitFor(
    store,
    (s) => s.screen.name === "ready" || s.screen.name === "probe_failed",
    PROBE_TIMEOUT_MS,
  );
  if (!probed) return "probe_timeout";
  if (probed.screen.name === "probe_failed") return "probe_failed";

  // Щелчки по списку: строка видео (по варианту) и звук
  if (script.video) actions.dispatch({ type: "select_variant", formatId: script.video });
  if (script.audio) actions.dispatch({ type: "select_audio", formatId: script.audio });
  if (script.subs) actions.dispatch({ type: "toggle_subs", on: true });
  if (script.sponsor) actions.dispatch({ type: "toggle_sponsor", on: true });
  if (script.section) actions.dispatch({ type: "set_trim", range: script.section });
  if (!script.download) return "ready";

  // «Отменить» вне загрузки ничего не делает
  if (script.cancelAfterMs !== undefined) setTimeout(actions.cancel, script.cancelAfterMs);
  return download(store);
}

/** Нажать «Скачать» и дождаться конца задания: готово, отказ или отмена. */
async function download(store: Store): Promise<string> {
  store.actions.download();
  if (stateOf(store).screen.name !== "downloading") return "download_blocked";
  const done = await waitFor(store, (s) => s.screen.name !== "downloading", DOWNLOAD_TIMEOUT_MS);
  switch (done?.screen.name) {
    case "done":
      return "finished";
    case "ready":
      return "cancelled";
    case undefined:
      return "download_timeout";
    default:
      return "failed";
  }
}

/** Компоненты одной строкой: что стоит и фаза — до и после шага видно разницу. */
function tools(st: EngineStatus | null): unknown[] {
  return (st?.components ?? []).map((c) => [
    c.name,
    c.version,
    c.phase.phase === "failed" ? `failed:${c.phase.reason}` : c.phase.phase,
  ]);
}

/**
 * Проверка при старте закончилась: у yt-dlp итог (а не «idle» — так выглядит статус с
 * диска до начала проверки), каждый компонент стоит или честно не встал.
 */
function settled({ engine }: State): boolean {
  if (!engine || !["up_to_date", "updated", "failed"].includes(engine.update.phase)) return false;
  return engine.components.every((c) => c.phase.phase === "failed" || (c.phase.phase === "idle" && isInstalled(c)));
}

async function runStep(store: Store, step: E2EStep): Promise<void> {
  const t0 = at();
  const line = (extra: Record<string, unknown>) =>
    log({ t: at(), e2e: "step", step, ms: at() - t0, ...extra, tools: tools(stateOf(store).engine) });
  if (step.startsWith("wait:")) {
    await new Promise((r) => setTimeout(r, Number(step.slice(5))));
    return line({});
  }
  if (step.startsWith("trim:")) {
    const [a, b] = step.slice(5).split("-").map(Number);
    const { name } = stateOf(store).screen;
    if (name !== "done" && name !== "download_failed") return line({ skipped: name });
    store.actions.dispatch({ type: "back_to_form" });
    store.actions.dispatch({ type: "set_trim", range: [a, b] });
    const outcome = await download(store);
    return line({ outcome, state: summarize(stateOf(store)) });
  }
  switch (step as NamedStep) {
    case "settle":
      return line({ ok: (await waitFor(store, settled, ENGINE_TIMEOUT_MS)) !== null });
    case "sync":
      await api().toolsSync();
      return line({});
    case "app_check":
      return line({ app: (await api().appUpdateCheck()).app_update });
    case "app_install":
    case "app_restart": {
      const phase = step === "app_install" ? "available" : "ready";
      const reached = await waitFor(store, (s) => s.engine?.app_update.phase === phase, 60_000);
      line({ ok: reached !== null, app: stateOf(store).engine?.app_update });
      if (reached) (step === "app_install" ? api().appUpdateInstall : api().appUpdateRestart)();
      return;
    }
    case "licenses":
      // Весь ответ: строка лога — заодно проверка контракта LicenseInfo[]
      return line(
        await api()
          .licenses()
          .then((licenses) => ({ licenses }))
          .catch((err) => ({ error: String(err) })),
      );
  }
}
