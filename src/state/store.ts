// Состояние окна и всё, что вокруг него трогает мир: движок, проба, скачивание, отмена, действия
// по отказам, прогресс в Dock. Живёт вне React — окно подписывается (useFairSave). Переходы
// считает чистый редьюсер (machine.ts).
import type { Backend } from "../lib/api";
import { type CheckOutcome, checkOutcome, engineBusy, setupRetry, setupVisible } from "../lib/engine";
import type { EngineStatus } from "../lib/contract";
import { errorText } from "../lib/errorText";
import { getSettings, updateSettings } from "../lib/settings";
import { prefetchSiteIcon } from "../lib/siteIcon";
import type { MessageKey } from "../i18n";
import { lastChoiceOf } from "./form";
import { type Screen, type State, type StateEvent, initialState, reduce } from "./machine";
import { buildRequest } from "./request";
import { outsideText, problemSince } from "./selectors";

/** Сколько висят заметка под полем ссылки и «Загрузка отменена» */
export const NOTICE_MS = 2600;
export const CANCELLED_MS = 4000;

export interface Snapshot {
  state: State;
  /** Заметка под полем ссылки */
  notice: MessageKey | null;
  /** Папка загрузок и домашняя папка системы; null — ещё не узнали */
  downloadsDir: string | null;
  home: string | null;
}

type Timer = ReturnType<typeof setTimeout>;
const ignore = () => undefined;

let ids = 0;
/** Не crypto.randomUUID: в WebKit macOS 12.0–12.2 его ещё нет. */
const newId = () => `${Date.now().toString(36)}-${(ids += 1).toString(36)}`;

/** Команда бэкенда, которой живёт экран: проба или скачивание. */
function commandOf(s: Screen): string | null {
  return s.name === "probing" ? s.probeId : s.name === "downloading" ? s.job.id : null;
}

/** seed — застывший экран мока: состояние показывается, эффекты не бегут. */
export function createStore(backend: Backend, seed: State | null = null) {
  const frozen = seed !== null;
  let snapshot: Snapshot = { state: seed ?? initialState, notice: null, downloadsDir: null, home: null };
  const listeners = new Set<() => void>();
  const watchers = new Set<(state: State, event: StateEvent) => void>();
  /** Команда бэкенда, которая ещё не ответила */
  let running: string | null = null;
  let dockPercent: number | null = null;
  let noticeTimer: Timer | undefined;
  let cancelledTimer: Timer | undefined;

  const screen = () => snapshot.state.screen;

  function publish(patch: Partial<Snapshot>) {
    snapshot = { ...snapshot, ...patch };
    for (const l of listeners) l();
  }

  function dispatch(event: StateEvent) {
    const before = snapshot.state;
    const state = reduce(before, event);
    if (state !== before) publish({ state });
    for (const w of watchers) w(state, event);
    if (state !== before && !frozen) follow(before.screen, state.screen);
  }

  /** Экран сменился — запустить то, чем он живёт, и остановить то, что ему больше не нужно. */
  function follow(prev: Screen, next: Screen) {
    const id = commandOf(next);
    if (running !== null && running !== id) {
      // Ушли от чтения: очистили поле, вставили другую ссылку
      backend.cancel(running);
      running = null;
    }
    if (id !== null && id !== commandOf(prev)) {
      running = id;
      if (next.name === "probing") void probe(next.url, id);
      if (next.name === "downloading") void runJob(next.job.request);
    }
    showProgress(next.name === "downloading" ? Math.round(next.job.overall * 100) : null);
    const cancelled = next.name === "ready" && next.cancelled;
    if (cancelled !== (prev.name === "ready" && prev.cancelled)) {
      clearTimeout(cancelledTimer);
      if (cancelled) cancelledTimer = setTimeout(() => dispatch({ type: "dismiss_cancelled" }), CANCELLED_MS);
    }
  }

  function showProgress(percent: number | null) {
    if (percent === dockPercent) return;
    dockPercent = percent;
    backend.setDockProgress(percent);
  }

  /** Команда ответила: отменять её уже нечего. */
  function answered(id: string, event: StateEvent) {
    if (running === id) running = null;
    dispatch(event);
  }

  async function probe(url: string, probeId: string) {
    // Значок сайта — параллельно с чтением ссылки: к шапке он обычно уже готов
    prefetchSiteIcon(url);
    try {
      const response = await backend.probe(url, probeId, getSettings().sponsorLookup, (event) =>
        dispatch({ type: "probe_event", probeId, event, now: Date.now() }),
      );
      const { preset, lastChoice, language } = getSettings();
      const now = Date.now();
      answered(probeId, { type: "probe_done", probeId, response, preset, last: lastChoice, now, uiLang: language });
    } catch (err) {
      answered(probeId, { type: "probe_error", probeId, message: errorText(err), now: Date.now() });
    }
  }

  async function runJob(request: Parameters<Backend["download"]>[0]) {
    const jobId = request.job_id;
    try {
      const response = await backend.download(request, (event) =>
        dispatch({ type: "download_event", jobId, event, now: Date.now() }),
      );
      answered(jobId, { type: "download_done", jobId, response, now: Date.now() });
    } catch (err) {
      answered(jobId, { type: "download_error", jobId, message: errorText(err), now: Date.now() });
    }
  }

  const setEngine = (status: EngineStatus) => dispatch({ type: "engine", status });

  /** Подписаться на движок и узнать папки системы. */
  function start() {
    void backend
      .downloadDir()
      .then((downloadsDir) => publish({ downloadsDir }))
      .catch(ignore);
    void backend
      .homeDir()
      .then((home) => publish({ home }))
      .catch(ignore);
    if (frozen) return;
    // Сначала подписка, потом запрос — события до подписки теряются
    void backend
      .onEngineStatus(setEngine)
      .then(() => backend.engineStatus())
      .then(setEngine)
      .catch(ignore);
    // После перезагрузки страницы в Dock мог остаться прогресс
    backend.setDockProgress(null);
  }

  function flash(notice: MessageKey) {
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => publish({ notice: null }), NOTICE_MS);
    publish({ notice });
  }

  function submit(text: string) {
    if (screen().name === "downloading") return flash("url.busy");
    // Настройка: поля ссылки нет, и заметке негде стоять — окно откроется само
    const { engine } = snapshot.state;
    if (!engine || setupVisible(engine)) return;
    dispatch({ type: "submit", text, probeId: newId(), now: Date.now() });
  }

  /**
   * Текст мимо поля (⌘V где угодно, перетаскивание). На экране с формой не ссылка — форма остаётся
   * и под полем заметка: случайный ⌘V не должен выбрасывать настроенную форму. Формы нет (пустое
   * окно, чтение, отказ чтения) — та же вставка, что в поле: «Это не ссылка» ошибкой поля.
   */
  function submitOutside(text: string | null, noLink: MessageKey) {
    switch (outsideText(snapshot.state, text)) {
      case "busy":
        return flash("url.busy");
      case "setup":
        return;
      case "no_link":
        return flash(noLink);
      case "submit":
        return submit(text ?? "");
    }
  }

  const reprobe = () => dispatch({ type: "reprobe", probeId: newId(), now: Date.now() });

  function download() {
    const s = screen();
    if (s.name !== "ready" && s.name !== "download_failed") return;
    const { outDir, editorReady, sponsorMode } = getSettings();
    const request = buildRequest(s.form, {
      jobId: newId(),
      outDir: outDir ?? snapshot.downloadsDir ?? "",
      editorReady,
      sponsorMode,
    });
    dispatch({ type: "download", request, now: Date.now() });
    // «Как в прошлый раз» берёт выбор того, что человек действительно скачивал
    if (screen().name === "downloading") updateSettings({ lastChoice: lastChoiceOf(s.form) });
  }

  function retry() {
    if (screen().name === "probe_failed") reprobe();
    else download();
  }

  /**
   * Действие по отказу: пока идёт op, ссылка выключена. Его итог — только своему отказу: пока
   * качалась ночная сборка, могли вставить другую ссылку, и её не трогаем.
   */
  async function onProblem<T>(op: () => Promise<T | null>, done: (value: T | null) => void) {
    const since = problemSince(screen());
    dispatch({ type: "pending", on: true });
    const value = await op().catch(() => null);
    if (since !== null && problemSince(screen()) === since) done(value);
  }

  /** «Попробовать ночную сборку» и «Проверить ещё раз» на ночной */
  const tryNightly = () =>
    onProblem(
      async () => {
        const status = await backend.engineUpdate("nightly");
        setEngine(status);
        return status.update.phase;
      },
      (phase) => {
        if (phase === "updated") retry();
        else dispatch(phase === "up_to_date" ? { type: "no_newer" } : { type: "pending", on: false });
      },
    );

  async function pickFolder(): Promise<string | null> {
    const dir = await backend.pickFolder(getSettings().outDir ?? snapshot.downloadsDir).catch(() => null);
    if (dir) updateSettings({ outDir: dir });
    return dir;
  }

  const chooseFolderAndRetry = () =>
    onProblem(pickFolder, (dir) => (dir ? download() : dispatch({ type: "pending", on: false })));

  /** Команды движка параллельно; отказавшая состояния не меняет — оно придёт событием. */
  const refresh = (calls: Promise<EngineStatus>[]) => Promise.allSettled(calls.map((c) => c.then(setEngine)));

  /** «Повторить» на экране настройки: yt-dlp и/или свои инструменты — что упало. */
  async function retrySetup() {
    const status = snapshot.state.engine;
    if (!status) return;
    const { ytdlp, tools } = setupRetry(status);
    await refresh([...(ytdlp ? [backend.engineUpdate()] : []), ...(tools ? [backend.toolsSync()] : [])]);
  }

  /**
   * «Проверить обновления» (настройки, меню, щелчок по отказу в строке движка) — одна на всё: yt-dlp,
   * ffmpeg с Deno и приложение, параллельно. null — движка ещё нет, он занят сам или сказать
   * нечего (checkOutcome).
   */
  async function checkUpdates(): Promise<CheckOutcome | null> {
    const before = snapshot.state.engine;
    if (!before || engineBusy(before)) return null;
    await refresh([backend.engineUpdate(), backend.toolsSync(), backend.appUpdateCheck()]);
    return checkOutcome(before, snapshot.state.engine ?? before);
  }

  const actions = {
    dispatch,
    submit,
    /** ⌘V мимо поля */
    pasteFromClipboard: async () => submitOutside(await backend.readClipboard(), "url.clipboardEmpty"),
    /** Кнопка ⌘V в поле — та же вставка, что ⌘V в нём; пустой буфер — заметка, иначе кнопка казалась бы сломанной */
    async pasteIntoField() {
      const text = await backend.readClipboard();
      if (text?.trim()) submit(text);
      else flash("url.clipboardEmpty");
    },
    /** Вставка вне поля: событие paste уже несёт текст */
    pasteText: (text: string) => submitOutside(text, "url.clipboardEmpty"),
    dropText: (text: string) => submitOutside(text, "url.dropNoLink"),
    clear: () => dispatch({ type: "clear" }),
    download,
    cancel() {
      const s = screen();
      if (s.name !== "downloading") return;
      dispatch({ type: "cancel" });
      backend.cancel(s.job.id);
    },
    retry,
    reload: reprobe,
    downloadWithoutSubs() {
      dispatch({ type: "toggle_subs", on: false });
      download();
    },
    tryNightly,
    chooseFolderAndRetry,
    pickFolder,
    retrySetup,
    checkUpdates,
    crashed: (message: string) => dispatch({ type: "crashed", message, now: Date.now() }),
  };

  return {
    frozen,
    actions,
    start,
    getSnapshot: () => snapshot,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    /** Каждый переход вместе с событием — для отладочного прогона (e2e.ts) */
    watch(watcher: (state: State, event: StateEvent) => void) {
      watchers.add(watcher);
      return () => watchers.delete(watcher);
    },
  };
}

export type Store = ReturnType<typeof createStore>;
export type Actions = Store["actions"];
