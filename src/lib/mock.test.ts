// Мок для скриншотов строится прогоном настоящего редьюсера: каждый сид обязан
// собраться и попасть на свой экран, иначе скриншот молча показал бы не то.
import { afterEach, describe, expect, it, vi } from "vitest";
import type { DownloadEvent, DownloadRequest, EngineStatus } from "./contract";
import { SEED_NAMES, URLS, createMockBackend, engineMissing, engineReady, mockLicenses, seedState } from "./mock";
import { setupDone, setupProgress, setupVisible } from "./engine";
import { type State, initialState, reduce } from "../state/machine";
import { DEFAULT_SETTINGS, sanitizeSettings } from "./settings";

function expectedScreen(name: string): State["screen"]["name"] | "setup" {
  if (name.startsWith("setup-")) return "setup";
  if (name.startsWith("problem-")) return "probe_failed";
  if (name.startsWith("download-failed")) return "download_failed";
  if (name.startsWith("downloading")) return "downloading";
  if (name.startsWith("done")) return "done";
  if (name.startsWith("probing")) return "probing";
  if (name === "idle") return "idle";
  return "ready";
}

describe("сиды скриншотов", () => {
  for (const os of ["mac", "windows"] as const) {
    it(`${os}: все ${SEED_NAMES.length} сидов строятся и попадают на свой экран`, () => {
      for (const name of SEED_NAMES) {
        const seed = seedState(name, os, 1_790_700_000_000);
        expect(seed, name).not.toBeNull();
        const want = expectedScreen(name);
        // Экран настройки — пока не встали yt-dlp, ffmpeg и Deno (setup-*), и только тогда
        expect(setupVisible(seed!.state.engine), name).toBe(want === "setup");
        if (want !== "setup") expect(seed!.state.screen.name, name).toBe(want);
      }
    });
  }

  it("неизвестное имя — null, а не пустое окно", () => {
    expect(seedState("nope", "mac")).toBeNull();
  });
});

describe("живой мок отвечает как бэкенд", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  async function settle<T>(p: Promise<T>): Promise<T> {
    let done = false;
    const out = p.then((v) => {
      done = true;
      return v;
    });
    for (let i = 0; i < 2000 && !done; i++) await vi.advanceTimersByTimeAsync(250);
    return out;
  }

  it("первый запуск — порядок живого прогона: ffmpeg и Deno параллельно с yt-dlp, версия — вместе с концом установки", async () => {
    vi.useFakeTimers();
    const b = createMockBackend({ os: "mac", firstRun: true });
    const seen: EngineStatus[] = [];
    await b.onEngineStatus((s) => seen.push(s));
    await settle(
      new Promise<void>((resolve) => {
        void b.onEngineStatus((s) => {
          if (setupDone(s)) resolve();
        });
      }),
    );
    // Подряд идущие разные фазы (как e2e1-status.pushes: checking → downloading → verifying → idle)
    const steps = (name: "ffmpeg" | "deno") =>
      seen
        .map((s) => s.components.find((c) => c.name === name)!.phase.phase)
        .filter((p, i, all) => i === 0 || p !== all[i - 1]);
    expect(steps("ffmpeg")).toEqual(["checking", "downloading", "verifying", "idle"]);
    // Фазы ставятся по одной, и каждая — отдельный статус: на первом Deno ещё idle (как №1 живого)
    expect(steps("deno")).toEqual(["idle", "checking", "downloading", "verifying", "idle"]);
    // Параллельно, а не по очереди: оба качаются, пока качается yt-dlp
    expect(
      seen.some((s) => s.update.phase === "downloading" && s.components.every((c) => c.phase.phase === "downloading")),
    ).toBe(true);
    const last = seen[seen.length - 1];
    expect(last.components.map((c) => [c.name, c.version])).toEqual([
      ["ffmpeg", "9.0.2-fs1"],
      ["deno", "2.9.7"],
    ]);
    expect(seen.map((s) => s.rev)).toEqual(seen.map((_, i) => i + 1));
    // Байты ffmpeg растут до размера настоящего zip сборки издателя (fs1, конфигурация smartcut)
    const totals = seen
      .map((s) => s.components[0].phase)
      .filter((p): p is Extract<typeof p, { phase: "downloading" }> => p.phase === "downloading");
    expect(totals[0].total).toBe(27_229_784);
    expect(totals[totals.length - 1].done).toBeGreaterThan(totals[0].done);
    // Через настоящий редьюсер полоса не сдаёт назад, общий размер не меняется, а окно
    // открывается только с последним статусом
    let st: State = initialState;
    const bar = seen.map((status) => {
      st = reduce(st, { type: "engine", status });
      return setupVisible(st.engine) ? setupProgress(st.engine!, st.setupTotals) : "open";
    });
    expect(bar.indexOf("open")).toBe(bar.length - 1);
    const shown = bar.filter((p): p is { done: number; total: number } => p !== null && p !== "open");
    expect(shown.length).toBeGreaterThan(10);
    expect(new Set(shown.map((p) => p.total)).size).toBe(1);
    for (let i = 1; i < shown.length; i++) expect(shown[i].done).toBeGreaterThanOrEqual(shown[i - 1].done);
    expect(shown[shown.length - 1].done).toBe(shown[0].total);
  });

  it("заданию нужен ffmpeg, а его нет — repairing install_tool → repaired installed_tool, загрузка идёт дальше", async () => {
    vi.useFakeTimers();
    const initial = engineMissing("mac", { ffmpeg: { phase: "idle" } });
    const b = createMockBackend({ os: "mac", initial });
    const events: DownloadEvent[] = [];
    const req: DownloadRequest = {
      job_id: "j1",
      probe_id: null,
      url: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
      video: "160",
      audio: "140",
      out_dir: "/Users/yury/Downloads",
      file_stem: "Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film [aqz-KE-bpKQ]",
      editor_ready: true,
      section: null,
      subtitles: null,
      sponsorblock: null,
      convert: null,
    };
    const res = await settle(b.download(req, (e) => events.push(e)));
    const kinds = events.map((e) => (e.event === "progress" ? `progress:${e.progress.phase}` : e.event));
    expect(kinds.slice(0, 4)).toEqual(["repairing", "repaired", "planned", "progress:resolving"]);
    expect(events[0]).toEqual({ event: "repairing", action: "install_tool", tool: "ffmpeg" });
    expect(events[1]).toEqual({
      event: "repaired",
      repair: { action: "installed_tool", tool: "ffmpeg", version: "9.0.2-fs1" },
    });
    expect(kinds).toContain("progress:merging");
    expect(res).toMatchObject({ status: "finished", repairs: [{ action: "installed_tool", tool: "ffmpeg" }] });
    expect((await b.engineStatus()).components[0].version).toBe("9.0.2-fs1");
  });

  it("лицензии: настоящие тексты по платформе (macOS — своя сборка и её библиотеки, Windows — BtbN LGPLv3)", async () => {
    vi.useFakeTimers();
    const mac = await settle(createMockBackend({ os: "mac" }).licenses());
    // Главная строка — установленная версия и исходники из манифеста
    expect(mac[0]).toMatchObject({
      name: "FFmpeg",
      version: "9.0.2-fs1",
      license: "LGPL-2.1-or-later",
      source_url: "https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz",
    });
    expect(mac[0].text).toContain("GNU LESSER GENERAL PUBLIC LICENSE");
    // Файлы LICENSES/ настоящего zip fs1 в порядке сортировки имён, *PATENTS* — отдельной строкой
    expect(mac.map((l) => l.name)).toEqual([
      "FFmpeg",
      "FFmpeg (license notes)",
      "FFmpeg build notice (source offer)",
      "SVT-AV1",
      "SVT-AV1 (patent grant)",
      "dav1d",
      "libvpx",
      "libvpx (patent grant)",
      "Opus",
      "Deno",
      "yt-dlp",
    ]);
    expect(mac.find((l) => l.name.startsWith("FFmpeg build notice"))!.text).toContain(
      "FairSave ffmpeg build 9.0.2-fs1",
    );
    expect(
      mac
        .filter((l) => l.name !== "FFmpeg" && l.name !== "Deno" && l.name !== "yt-dlp")
        .every((l) => l.version === null && l.source_url === null),
    ).toBe(true);
    const win = await settle(createMockBackend({ os: "windows" }).licenses());
    expect(win[0]).toMatchObject({ name: "FFmpeg", version: "n9.0.2-17-g2a571b6068", license: "LGPL-3.0-or-later" });
    expect(win[0].text).toContain("Version 3, 29 June 2007");
  });

  it("лицензии только того, что стоит; yt-dlp — всегда", () => {
    const missing = engineMissing("mac", { ffmpeg: { phase: "idle" }, deno: { phase: "idle" } });
    expect(mockLicenses("mac", missing).map((l) => l.name)).toEqual(["yt-dlp"]);
  });
});

describe("SponsorBlock — только если человек не выключил", () => {
  it("по умолчанию спрашивать, выключенное сохраняется, мусор — по умолчанию", () => {
    expect(DEFAULT_SETTINGS.sponsorLookup).toBe(true);
    expect(sanitizeSettings({ sponsorLookup: false }).sponsorLookup).toBe(false);
    expect(sanitizeSettings({ sponsorLookup: "no" }).sponsorLookup).toBe(true);
  });

  it("проба без SponsorBlock — без вставок (как у бэкенда: contract MediaInfo.sponsor_segments)", async () => {
    vi.useFakeTimers();
    const b = createMockBackend({ os: "mac", initial: engineReady("mac") });
    const run = async (sponsorblock: boolean) => {
      const p = b.probe(URLS.sb, `p-${sponsorblock}`, sponsorblock, () => undefined);
      await vi.runAllTimersAsync();
      return p;
    };
    const asked = await run(true);
    const skipped = await run(false);
    expect(asked.status === "ok" && asked.media.sponsor_segments.length).toBeGreaterThan(0);
    expect(skipped.status === "ok" && skipped.media.sponsor_segments).toEqual([]);
    vi.useRealTimers();
  });
});
