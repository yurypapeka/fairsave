// Хранилище окна с бэкендом, которым управляет тест: что и когда уходит бэкенду, чьи ответы и чьи
// действия доходят до экрана.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { type Backend, installBackend } from "../lib/api";
import type { DownloadEvent, DownloadResponse, EngineStatus, ProbeResponse, Problem } from "../lib/contract";
import { PROBLEMS } from "../lib/fixtures/problems";
import * as MOCK from "../lib/mock";
import { FIXTURES, URLS } from "../lib/mock";
import { getSettings, initSettings } from "../lib/settings";
import { CANCELLED_MS, NOTICE_MS, createStore } from "./store";
import { ENGINE, ready } from "./testkit";

type Answer<T> = { id: string; answer: (value: T) => void; fail: (error: unknown) => void };

/** Бэкенд, ответы которого даёт тест: answer/fail у каждой команды */
function fake() {
  const probes: Answer<ProbeResponse>[] = [];
  const jobs: (Answer<DownloadResponse> & {
    request: Parameters<Backend["download"]>[0];
    emit: (e: DownloadEvent) => void;
  })[] = [];
  const dock: (number | null)[] = [];
  const cancelled: string[] = [];
  let push: (s: EngineStatus) => void = () => undefined;
  const defer = <T>(id: string, list: Answer<T>[], extra: object = {}) =>
    new Promise<T>((answer, fail) => void list.push({ id, answer, fail, ...extra } as Answer<T>));
  const backend = {
    engineStatus: vi.fn<Backend["engineStatus"]>(async () => ENGINE),
    onEngineStatus: vi.fn<Backend["onEngineStatus"]>(async (cb) => {
      push = cb;
      return () => undefined;
    }),
    engineUpdate: vi.fn<Backend["engineUpdate"]>(async () => ENGINE),
    toolsSync: vi.fn<Backend["toolsSync"]>(async () => ENGINE),
    appUpdateCheck: vi.fn<Backend["appUpdateCheck"]>(async () => ENGINE),
    siteIcon: async () => null,
    probe: vi.fn<Backend["probe"]>((_url, id) => defer(id, probes)),
    download: vi.fn<Backend["download"]>((request, emit) => defer(request.job_id, jobs, { request, emit })),
    cancel: (id: string) => void cancelled.push(id),
    pickFolder: vi.fn<Backend["pickFolder"]>(async () => "/Volumes/Work"),
    readClipboard: vi.fn<Backend["readClipboard"]>(async () => null),
    downloadDir: async () => "/OUT",
    homeDir: async () => "/Users/yury",
    setDockProgress: (percent: number | null) => void dock.push(percent),
  };
  return { backend, probes, jobs, dock, cancelled, push: (s: EngineStatus) => push(s) };
}

const flush = () => vi.advanceTimersByTimeAsync(0);

async function open() {
  const f = fake();
  const backend = f.backend as unknown as Backend;
  installBackend(backend);
  const store = createStore(backend);
  store.start();
  await flush();
  const screen = () => store.getSnapshot().state.screen;
  return { ...f, store, actions: store.actions, screen };
}

/** Окно с прочитанной ссылкой */
async function withForm() {
  const w = await open();
  w.actions.submit(URLS.bbb);
  w.probes[0].answer(FIXTURES.bbb);
  await flush();
  expect(w.screen().name).toBe("ready");
  return w;
}

/** Окно с отказом чтения */
async function withFailure(problem: Problem) {
  const w = await open();
  w.actions.submit(URLS.bbb);
  w.probes[0].answer({ status: "failed", problem });
  await flush();
  return w;
}

beforeEach(async () => {
  vi.useFakeTimers();
  await initSettings({ load: async () => ({ language: "en" }), save: async () => undefined });
});
afterEach(() => vi.useRealTimers());

describe("движок", () => {
  it("сначала подписка, потом запрос: событие между ними не теряется, а старый снимок его не перекрывает", async () => {
    const f = fake();
    const newer = { ...ENGINE, rev: 5 };
    f.backend.engineStatus.mockImplementation(async () => {
      f.push(newer);
      return { ...ENGINE, rev: 4 };
    });
    const store = createStore(f.backend as unknown as Backend);
    store.start();
    await flush();
    expect(store.getSnapshot().state.engine).toBe(newer);
    expect(store.getSnapshot()).toMatchObject({ downloadsDir: "/OUT", home: "/Users/yury" });
  });

  it("«Проверить обновления» спрашивает всё сразу; отказ одной команды другим не мешает", async () => {
    const { actions, backend, push } = await open();
    backend.toolsSync.mockRejectedValue("no such command");
    backend.engineUpdate.mockResolvedValue({ ...ENGINE, rev: 1, ytdlp_version: "2026.12.12" });
    expect(await actions.checkUpdates()).toBe("updated");
    expect(backend.appUpdateCheck).toHaveBeenCalledOnce();
    // Движок уже занят сам — второй раз не спрашиваем
    push({ ...ENGINE, rev: 2, update: { phase: "checking" } });
    expect(await actions.checkUpdates()).toBeNull();
    expect(backend.engineUpdate).toHaveBeenCalledOnce();
  });

  it("«Повторить» настройки — только то, что упало", async () => {
    const { actions, backend, push } = await open();
    push({ ...MOCK.engineMissing("mac", { ffmpeg: MOCK.OFFLINE }), rev: 1 });
    await actions.retrySetup();
    expect(backend.toolsSync).toHaveBeenCalledOnce();
    expect(backend.engineUpdate).not.toHaveBeenCalled();
  });
});

describe("чтение", () => {
  it("вставили другую ссылку — прежняя проба отменена, её ответ не ложится на экран", async () => {
    const { actions, probes, cancelled, screen } = await open();
    actions.submit(URLS.bbb);
    actions.submit(URLS.ted);
    expect(cancelled).toEqual([probes[0].id]);
    probes[0].answer(FIXTURES.bbb);
    await flush();
    expect(screen()).toMatchObject({ name: "probing", url: URLS.ted });
    probes[1].answer(FIXTURES.ted);
    await flush();
    expect(screen()).toMatchObject({ name: "ready", form: { media: { id: "iG9CE55wbtY" } } });
    // Ответившую пробу отменять нечего
    actions.clear();
    expect(cancelled).toHaveLength(1);
  });

  it("очистили поле — проба отменена", async () => {
    const { actions, probes, cancelled, screen } = await open();
    actions.submit(URLS.bbb);
    actions.clear();
    expect([screen().name, cancelled]).toEqual(["idle", [probes[0].id]]);
  });

  it("отказал сам вызов — сбой на этом компьютере", async () => {
    const { actions, probes, screen } = await open();
    actions.submit(URLS.bbb);
    probes[0].fail(new Error("command probe not found"));
    await flush();
    expect(screen()).toMatchObject({
      problem: { failure: { kind: "local_error" }, detail: "command probe not found" },
    });
  });

  it("спрашивать ли о вставках — по настройке", async () => {
    await initSettings({ load: async () => ({ language: "en", sponsorLookup: false }), save: async () => undefined });
    const { actions, backend } = await open();
    actions.submit(URLS.bbb);
    expect(backend.probe.mock.calls[0].slice(0, 3)).toMatchObject([URLS.bbb, expect.any(String), false]);
  });
});

describe("скачивание", () => {
  it("второе нажатие «Скачать» второго задания не заводит; выбор запомнен для «Как в прошлый раз»", async () => {
    const { actions, jobs } = await withForm();
    expect(getSettings().lastChoice).toBeNull();
    actions.download();
    actions.download();
    expect(jobs).toHaveLength(1);
    expect(jobs[0].request).toMatchObject({ video: "315", audio: "140", out_dir: "/OUT", job_id: jobs[0].id });
    expect(getSettings().lastChoice).toMatchObject({ side: 2160, audioCodec: "aac" });
  });

  it("прогресс — на значке в Dock; кончилось задание — убран", async () => {
    const { actions, jobs, dock } = await withForm();
    actions.download();
    jobs[0].emit({
      event: "progress",
      progress: {
        phase: "downloading",
        track: "video",
        done: 681_134_740,
        total: 1_362_269_481,
        speed: null,
        eta: null,
        fraction: 0.5,
      },
    });
    jobs[0].answer({ status: "failed", problem: PROBLEMS.network });
    await flush();
    const [start, zero, half, end] = dock;
    expect([start, zero, end, dock.length]).toEqual([null, 0, null, 4]);
    expect(half).toBeGreaterThan(40);
  });

  it("отмена: задание отменено один раз, «Загрузка отменена» гаснет сама", async () => {
    const { actions, jobs, cancelled, screen } = await withForm();
    actions.download();
    actions.cancel();
    expect(cancelled).toEqual([jobs[0].id]);
    jobs[0].answer({ status: "cancelled", repairs: [] });
    await flush();
    expect(cancelled).toHaveLength(1);
    expect(screen()).toMatchObject({ name: "ready", cancelled: true });
    await vi.advanceTimersByTimeAsync(CANCELLED_MS);
    expect(screen()).toMatchObject({ name: "ready", cancelled: false });
  });

  it("окно упало посреди загрузки — задание отменено, а не качает в пустоту", async () => {
    const { actions, jobs, cancelled, dock, screen } = await withForm();
    actions.download();
    actions.crashed("boom");
    expect([screen().name, cancelled, dock[dock.length - 1]]).toEqual(["probe_failed", [jobs[0].id], null]);
  });

  it("«Скачать без субтитров» — тем же выбором, но без них", async () => {
    const { actions, probes, jobs } = await open();
    actions.submit(URLS.ted);
    probes[0].answer(FIXTURES.ted);
    await flush();
    actions.dispatch({ type: "set_subs", key: "en" });
    actions.download();
    jobs[0].answer({ status: "failed", problem: PROBLEMS.subtitles_failed });
    await flush();
    actions.downloadWithoutSubs();
    expect(jobs.map((j) => j.request.subtitles)).toEqual([{ lang: "en", auto: false }, null]);
  });
});

describe("действия по отказам", () => {
  it("ночная сборка новее — ссылка читается снова; новее нет — отказ это помнит", async () => {
    const { actions, backend, probes, screen } = await withFailure(PROBLEMS.extractor_outdated);
    await actions.tryNightly();
    expect(backend.engineUpdate).toHaveBeenCalledWith("nightly");
    expect(screen()).toMatchObject({ name: "probe_failed", pending: false, noNewer: true });
    const updated = { phase: "updated", from: "2026.08.19", to: "2026.08.20.1" } as const;
    backend.engineUpdate.mockResolvedValue({ ...ENGINE, rev: 1, update: updated });
    await actions.tryNightly();
    expect(screen().name).toBe("probing");
    expect(probes).toHaveLength(2);
  });

  it("пока ставилась ночная, вставили другую ссылку — её не трогаем", async () => {
    const { actions, backend, probes, screen } = await withFailure(PROBLEMS.extractor_outdated);
    let done: (s: EngineStatus) => void = () => undefined;
    backend.engineUpdate.mockReturnValue(new Promise((r) => (done = r)));
    const action = actions.tryNightly();
    expect(screen()).toMatchObject({ pending: true });
    vi.advanceTimersByTime(1000);
    actions.submit(URLS.ted);
    probes[1].answer({ status: "failed", problem: PROBLEMS.network });
    await flush();
    done({ ...ENGINE, rev: 1, update: { phase: "updated", from: null, to: "2026.08.20.1" } });
    await action;
    expect(screen()).toMatchObject({ name: "probe_failed", url: URLS.ted, pending: false });
    expect(probes).toHaveLength(2);
  });

  it("выбрали папку — скачивание повторяется в неё; передумали — отказ на месте", async () => {
    const { actions, backend, jobs, screen } = await withForm();
    actions.download();
    jobs[0].answer({ status: "failed", problem: PROBLEMS.folder_not_writable });
    await flush();
    backend.pickFolder.mockResolvedValueOnce(null);
    await actions.chooseFolderAndRetry();
    expect(screen()).toMatchObject({ name: "download_failed", pending: false });
    await actions.chooseFolderAndRetry();
    expect(jobs.map((j) => j.request.out_dir)).toEqual(["/OUT", "/Volumes/Work"]);
  });
});

describe("вставка", () => {
  it("кнопка ⌘V: текст — в поле, пустой буфер — заметка, и та гаснет", async () => {
    const { store, actions, backend, screen } = await open();
    await actions.pasteIntoField();
    expect(store.getSnapshot().notice).toBe("url.clipboardEmpty");
    await vi.advanceTimersByTimeAsync(NOTICE_MS);
    expect(store.getSnapshot().notice).toBeNull();
    backend.readClipboard.mockResolvedValue("Rihanna Woo instrumental");
    await actions.pasteIntoField();
    expect(screen()).toMatchObject({ name: "probe_failed", problem: { failure: { kind: "invalid_url" } } });
  });

  it("мимо поля: форма остаётся и говорит заметкой, во время загрузки — «занято»", async () => {
    const { store, actions, screen } = await withForm();
    actions.dropText("Big Buck Bunny.webm");
    expect([screen().name, store.getSnapshot().notice]).toEqual(["ready", "url.dropNoLink"]);
    actions.download();
    actions.pasteText(URLS.ted);
    expect([screen().name, store.getSnapshot().notice]).toEqual(["downloading", "url.busy"]);
  });
});

describe("застывший экран мока", () => {
  it("показывает состояние и ничего не запускает", async () => {
    const f = fake();
    const store = createStore(f.backend as unknown as Backend, ready());
    store.start();
    await flush();
    store.actions.submit(URLS.ted);
    store.actions.download();
    expect(f.backend.onEngineStatus).not.toHaveBeenCalled();
    expect([f.probes.length, f.jobs.length, f.dock.length]).toEqual([0, 0, 0]);
  });
});
