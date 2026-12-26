// Что окно читает из состояния: раскладка, строка чтения, текст мимо поля, имя файла, строка движка.
import { describe, expect, it } from "vitest";
import type { DownloadEvent, ProbeEvent } from "../lib/contract";
import { PROBLEMS, PROBLEM_VARIANTS, REPAIR_UPDATED, toolInstallFailed } from "../lib/fixtures/problems";
import * as MOCK from "../lib/mock";
import { FIXTURES, URLS } from "../lib/mock";
import { type State, type StateEvent, initialState, reduce } from "./machine";
import { SLOW_MS, fileNameOf, footerHidden, footerMute, layoutOf, outsideText, probingStatus } from "./selectors";
import { ENGINE, T0, downloadFailed, downloading, idle, probeFailed, probing, ready, run } from "./testkit";

const engine = (status = ENGINE): StateEvent => ({ type: "engine", status });
const noFfmpeg = (phase: Parameters<typeof MOCK.absentComponent>[1]) => MOCK.engineMissing("mac", { ffmpeg: phase });
const setup = () => reduce(initialState, engine({ ...ENGINE, ytdlp_version: null }));

describe("раскладка", () => {
  const field = { setup: false, centered: true, alone: true, failed: false, fieldProblem: null };
  it.each<[string, () => State, object]>([
    ["пустое окно: поле посередине, с тенью", idle, field],
    ["чтение — так же", probing, field],
    [
      "отказ чтения: фраза вплотную под полем, поле обведено",
      () => probeFailed(PROBLEMS.private),
      { ...field, alone: false, failed: true, fieldProblem: PROBLEMS.private },
    ],
    ["форма: поле наверху", ready, { ...field, centered: false, alone: false }],
    [
      "настройка: полоса посередине",
      () => run([engine(noFfmpeg(MOCK.downloadingPhase("mac", "ffmpeg", 0.39)))]),
      { ...field, setup: true },
    ],
    ["настройка упала", () => run([engine(noFfmpeg(MOCK.OFFLINE))]), { ...field, setup: true, failed: true }],
    [
      "настройка поверх отказа чтения: он не виден и поле не обводит",
      () => run([engine(noFfmpeg({ phase: "idle" }))], probeFailed(PROBLEMS.network)),
      { ...field, setup: true, alone: false },
    ],
  ])("%s", (_name, state, layout) => {
    expect(layoutOf(state())).toEqual(layout);
  });
});

describe("текст мимо поля", () => {
  const FILE = "Big Buck Bunny 60fps 4K [aqz-KE-bpKQ].webm";
  const TITLE = "Rihanna Woo instrumental";
  const failedRead = () => probeFailed(PROBLEMS.network);
  // Случайный ⌘V не выбрасывает настроенную форму; формы нет — терять нечего, та же вставка, что в поле
  it.each<[string, () => State, string | null, string]>([
    ["форма: имя файла", ready, FILE, "no_link"],
    ["форма: пустой буфер", ready, "", "no_link"],
    ["форма: буфера нет", ready, null, "no_link"],
    ["форма: ссылка", ready, URLS.ted, "submit"],
    ["загрузка: ссылка", downloading, URLS.ted, "busy"],
    ["настройка: ссылка", setup, URLS.ted, "setup"],
    ["пустое окно: не ссылка", idle, TITLE, "submit"],
    ["чтение: не ссылка", probing, TITLE, "submit"],
    ["отказ чтения: не ссылка", failedRead, TITLE, "submit"],
    ["пустое окно: пустой буфер", idle, "", "no_link"],
    ["чтение: буфера нет", probing, null, "no_link"],
  ])("%s → %s", (_name, state, text, expected) => {
    expect(outsideText(state(), text)).toBe(expected);
  });
});

/** Починка во время чтения */
const inProbe = (...events: [ProbeEvent, number][]) =>
  run(
    events.map(([event, now]) => ({ type: "probe_event", probeId: "p1", event, now })),
    probing(),
  );
/** Починка во время загрузки */
const inDownload = (...events: DownloadEvent[]) =>
  run(
    events.map((event) => ({ type: "download_event", jobId: "j1", event, now: T0 + 9000 })),
    downloading(),
  );
const UPDATING = { event: "repairing", action: "update_extractor" } as const;
const UPDATED = { event: "repaired", repair: REPAIR_UPDATED } as const;
const INSTALLING = { event: "repairing", action: "install_tool", tool: "deno" } as const;

describe("строка чтения", () => {
  const LATEST: ProbeEvent = {
    event: "repaired",
    repair: { action: "not_possible", reason: "already_latest", version: "2026.08.19", why: "" },
  };
  const fixed: [ProbeEvent, number][] = [
    [UPDATING, T0 + 1400],
    [UPDATED, T0 + 20_000],
  ];
  // «Всё ещё читаю» меряется от конца починки: 2026.07.04 → 403 → автообновление → 2026.08.19
  it.each<[string, State, number, string]>([
    ["читаю", probing(), 2000, "reading"],
    ["после 8 с — «всё ещё читаю»", probing(), SLOW_MS + 1, "slow"],
    ["чинится, сколько бы ни шло", inProbe([UPDATING, T0 + 1400]), 15_000, "repairing"],
    ["починилось — «Пробую ещё раз»", inProbe(...fixed), 20_000 + SLOW_MS, "retrying"],
    ["и снова долго", inProbe(...fixed), 20_001 + SLOW_MS, "slow"],
    // Уже последняя: движок не повторяет, обещать повтор нельзя
    ["бесполезная починка повтора не обещает", inProbe([LATEST, T0 + 3000]), 4000, "reading"],
  ])("%s", (_name, { screen }, dt, status) => {
    if (screen.name !== "probing") throw new Error(screen.name);
    expect(probingStatus(screen, T0 + dt)).toBe(status);
  });
});

describe("строка движка", () => {
  it.each<[string, State, boolean]>([
    ["загрузка", downloading(), false],
    ["загрузка: обновление yt-dlp — полосой", inDownload(UPDATING), true],
    ["загрузка: обновление кончилось", inDownload(UPDATING, UPDATED), false],
    ["загрузка: ставится инструмент — о нём молчит footerMute", inDownload(INSTALLING), false],
    ["чтение", probing(), false],
    ["чтение: любая починка — под полем", inProbe([INSTALLING, T0 + 900]), true],
    ["чтение: починка кончилась", inProbe([UPDATING, T0 + 900], [UPDATED, T0 + 901]), false],
  ])("молчит, пока ход показывает экран — %s: %s", (_name, state, hidden) => {
    expect(footerHidden(state)).toBe(hidden);
  });

  it.each<[string, State, string | null]>([
    ["форма", ready(), null],
    ["ставится Deno", inDownload(INSTALLING), "deno"],
    ["не встал Deno", downloadFailed(toolInstallFailed("js_runtime", "offline")), "deno"],
    ["нет ffprobe — он в ffmpeg", downloadFailed(PROBLEM_VARIANTS.missingFfprobe), "ffmpeg"],
    ["другой отказ", downloadFailed(PROBLEMS.network), null],
  ])("не повторяет то, что уже сказал экран: %s → %s", (_name, state, tool) => {
    expect(footerMute(state)).toBe(tool);
  });
});

describe("имя файла", () => {
  const STEM = "Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film [aqz-KE-bpKQ]";
  const trimmed = () => reduce(ready(), { type: "set_trim", range: [60, 75] });

  it("на «Скачать» — предсказанное: отрезок и настройка .mkv меняют его", () => {
    expect(fileNameOf(idle().screen, true)).toBeNull();
    expect(fileNameOf(ready().screen, true)).toBe(`${STEM}.mkv`);
    expect(fileNameOf(trimmed().screen, true)).toBe(`${STEM} (1m00s-1m15s).mkv`);
    const opus = reduce(ready(), { type: "select_audio", formatId: "250" });
    expect([fileNameOf(opus.screen, true), fileNameOf(opus.screen, false)]).toEqual([`${STEM}.mkv`, `${STEM}.webm`]);
  });

  it("во время загрузки — по запросу, а не по живой настройке; выбранное бэкендом важнее", () => {
    const opus = reduce(ready(), { type: "select_audio", formatId: "250" });
    expect(fileNameOf(downloading(opus).screen, false)).toBe(`${STEM}.mkv`);
    const planned = inDownload({ event: "planned", file_stem: `${STEM} (2)` });
    expect(fileNameOf(planned.screen, true)).toBe(`${STEM} (2).mkv`);
  });

  it("расширения сайт не назвал — имя без него", () => {
    const direct = structuredClone(FIXTURES.direct);
    expect(fileNameOf(ready(direct).screen, true)).toMatch(/\.mp4$/);
    direct.media.webpage_url = "https://example.com/watch";
    expect(fileNameOf(ready(direct).screen, true)).toBe(direct.media.file_stem);
  });
});
