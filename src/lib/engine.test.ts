// Движок без окна: полоса первого запуска и когда её держать, строка подвала, что перезапускает «Повторить»,
// итог проверки обновлений. Данные — настоящие версии и размеры (TOOLS в mock.ts).
import { describe, expect, it } from "vitest";
import type { ComponentPhase, EngineStatus } from "./contract";
import {
  checkOutcome,
  engineBusy,
  footerInfo,
  NO_TOTALS,
  SETUP_LINE,
  releaseVersion,
  rememberTotals,
  setupDone,
  setupFailure,
  setupProgress,
  setupRetry,
  setupVisible,
  ytdlpStatusText,
} from "./engine";
import { type Fmt, formatBytesPair } from "./format";
import { makeI18n } from "../i18n";
import {
  OFFLINE,
  SHA_MISMATCH as SHA,
  TOOLS,
  downloadingPhase,
  engineFirstRun,
  engineMissing,
  engineReady,
  installedComponent,
} from "./mock";
import offline from "./fixtures/engine-offline-first-run.json";
import firstRun from "./fixtures/engine-first-run.json";
import { type State, initialState, reduce } from "../state/machine";

const en: Fmt = { t: makeI18n("en").t, lang: "en", unitBase: 1000 };
const ru: Fmt = { t: makeI18n("ru").t, lang: "ru", unitBase: 1000 };

/** yt-dlp стоит, ffmpeg и Deno — в заданных фазах (их ещё нет). */
const ytdlpOnly = (ffmpeg: ComponentPhase, deno: ComponentPhase) => engineMissing("mac", { ffmpeg, deno });

describe("размеры парой: единица один раз", () => {
  // [байты, архив, язык, единица, строка]
  it.each([
    // настоящий zip сборки fs1 (27 229 784 Б)
    [4_101_485, TOOLS.mac.ffmpeg.archive, "en", 1000, "4.10 / 27.2 MB"],
    [4_101_485, TOOLS.mac.ffmpeg.archive, "ru", 1000, "4,10 / 27,2 МБ"],
    [512_000, TOOLS.mac.ffmpeg.archive, "en", 1000, "512 KB / 27.2 MB"],
    // Первое событие загрузки — всегда done = 0: ноль без единицы
    [0, TOOLS.mac.deno.archive, "ru", 1000, "0 / 38,5 МБ"],
    // zip BtbN 2026-09-30: 76 972 461 Б = 73,4 МиБ — проводник пишет «73,4 МБ»
    [30_000_000, TOOLS.windows.ffmpeg.archive, "en", 1024, "28.6 / 73.4 MB"],
  ] as const)("%i из %i (%s, %i) → %s", (done, total, lang, base, text) => {
    expect(formatBytesPair(done, total, lang, base)).toBe(text);
  });
});

/** Настоящий первый запуск (depctl status --events, 26.12): загрузка прорежена, все смены фаз на месте. */
const FIRST_RUN = firstRun as unknown as EngineStatus[];
/** Архивы ffmpeg 9.1-fs1, Deno 2.9.8 и yt-dlp 2026.12.12. */
const FIRST_RUN_SIZES = { ffmpeg: 27_244_405, deno: 38_770_795, ytdlp: 55_660_414 };
const FIRST_RUN_TOTAL = 27_244_405 + 38_770_795 + 55_660_414;

/** Полоса первого запуска на каждом статусе — через настоящий редьюсер. */
function progressAlong(statuses: EngineStatus[]): ({ done: number; total: number } | null)[] {
  let st: State = initialState;
  return statuses.map((status) => {
    st = reduce(st, { type: "engine", status });
    return setupVisible(st.engine) ? setupProgress(st.engine!, st.setupTotals) : { done: -1, total: -1 };
  });
}

describe("первый запуск: обязательный шаг, пока не встали все три", () => {
  it("ждёт yt-dlp, ffmpeg и Deno; обновление и отказ обновления экран не возвращают", () => {
    expect(setupVisible(engineFirstRun({ phase: "checking" }, { phase: "idle" }, { phase: "idle" }))).toBe(true);
    // yt-dlp встал, ffmpeg и Deno ещё качаются — окно не открывается
    expect(
      setupVisible(ytdlpOnly(downloadingPhase("mac", "ffmpeg", 0.75), downloadingPhase("mac", "deno", 0.32))),
    ).toBe(true);
    expect(setupDone(engineReady("mac"))).toBe(true);
    expect(setupVisible(engineReady("mac"))).toBe(false);
    const e = engineReady("mac", {
      components: [installedComponent("mac", "ffmpeg", { phase: OFFLINE }), installedComponent("mac", "deno")],
    });
    expect(setupVisible(e)).toBe(false);
    expect(setupVisible(null)).toBe(false);
  });

  it("живой прогон: полоса пустая, пока не назван размер каждой загрузки, потом только растёт", () => {
    const bar = progressAlong(FIRST_RUN);
    // Последним размер называет Deno (№9), окно открывается с последним статусом
    expect(bar.map((p) => p === null)).toEqual(bar.map((_, i) => i < 9));
    expect(bar.map((p) => p?.done === -1)).toEqual(bar.map((_, i) => i === bar.length - 1));
    const shown = bar.slice(9, -1) as { done: number; total: number }[];
    expect(new Set(shown.map((p) => p.total))).toEqual(new Set([FIRST_RUN_TOTAL]));
    for (let i = 1; i < shown.length; i++) expect(shown[i].done, `№${9 + i}`).toBeGreaterThanOrEqual(shown[i - 1].done);
    // Последний сверяется — полоса полная
    expect(shown[shown.length - 1].done).toBe(FIRST_RUN_TOTAL);
  });

  it("размеры помнятся только на первом запуске: открылось окно — память пуста", () => {
    let st: State = initialState;
    for (const status of FIRST_RUN.slice(0, 20)) st = reduce(st, { type: "engine", status });
    expect(st.setupTotals).toEqual(FIRST_RUN_SIZES);
    st = reduce(st, { type: "engine", status: FIRST_RUN[FIRST_RUN.length - 1] });
    expect(st.setupTotals).toBe(NO_TOTALS);
    expect(rememberTotals(NO_TOTALS, engineReady("mac"))).toBe(NO_TOTALS);
  });

  it("всё недостижимо — «Нет связи» один раз; иначе — что именно не встало и почему", () => {
    const off = engineFirstRun({ phase: "failed", reason: "network", message: "x" }, OFFLINE, OFFLINE);
    expect(setupFailure(off)).toEqual({ kind: "offline" });
    const disk = engineFirstRun(
      { phase: "failed", reason: "disk", message: "x" },
      { phase: "idle" },
      { phase: "idle" },
    );
    expect(setupFailure(disk)).toEqual({ kind: "failed", tool: "yt-dlp", reason: "disk" });
    expect(setupFailure(ytdlpOnly(SHA, { phase: "idle" }))).toEqual({
      kind: "failed",
      tool: "ffmpeg",
      reason: "verification",
    });
    // Идёт своим ходом — отказа нет
    expect(setupFailure(ytdlpOnly(downloadingPhase("mac", "ffmpeg", 0.4), { phase: "checking" }))).toBeNull();
    // Копия стоит, не встало обновление — это не первый запуск
    expect(
      setupFailure(
        engineReady("mac", {
          components: [installedComponent("mac", "ffmpeg", { phase: OFFLINE }), installedComponent("mac", "deno")],
        }),
      ),
    ).toBeNull();
  });

  it("живой прогон без сети (e2e4-offline.json): издатель лежит, yt-dlp встал — «Не удалось установить ffmpeg»", () => {
    const real = offline as unknown as EngineStatus;
    expect(setupVisible(real)).toBe(true);
    const f = setupFailure(real);
    expect(f).toEqual({ kind: "failed", tool: "ffmpeg", reason: "network" });
    if (f?.kind !== "failed") throw new Error("ожидали отказ");
    // yt-dlp с GitHub встал — сеть есть, не ответил сервер загрузки FairSave
    expect(ru.t("setup.failed", { tool: f.tool })).toBe("Не удалось установить ffmpeg");
    expect(en.t(SETUP_LINE[f.reason]!, { retry: "try again" })).toBe(
      "The download server isn't answering — wait a bit and try again.",
    );
    expect(setupRetry(real)).toEqual({ ytdlp: false, tools: true });
  });

  it("пропуск без своей копии (нет сборки, версия уже не встала) бэкенд называет отказом — без пояснения", () => {
    const skipped = ytdlpOnly(
      { phase: "failed", reason: "other", message: "9.0.2-fs1 failed here before" },
      { phase: "idle" },
    );
    expect(setupFailure(skipped)).toEqual({ kind: "failed", tool: "ffmpeg", reason: "other" });
    expect(SETUP_LINE.other).toBeNull();
    expect(setupRetry(skipped)).toEqual({ ytdlp: false, tools: true });
  });

  it("«Повторить» знает, что перезапускать: yt-dlp, свои инструменты или оба", () => {
    expect(setupRetry(engineFirstRun({ phase: "failed", reason: "network", message: "" }, OFFLINE, OFFLINE))).toEqual({
      ytdlp: true,
      tools: true,
    });
    expect(setupRetry(ytdlpOnly(OFFLINE, { phase: "idle" }))).toEqual({ ytdlp: false, tools: true });
    expect(setupRetry(ytdlpOnly(downloadingPhase("mac", "ffmpeg", 0.4), { phase: "idle" }))).toEqual({
      ytdlp: false,
      tools: false,
    });
  });

  it("подпись полосы — «Настройка» (не только первый запуск), строка отказа кончается ссылкой «повторите попытку»", () => {
    expect(en.t("setup.title")).toBe("Setup");
    expect(ru.t("setup.title")).toBe("Настройка");
    const retry = ru.t("setup.retryInline");
    expect(ru.t("setup.line.offline", { retry })).toBe("Проверьте подключение к интернету и повторите попытку.");
    expect(ru.t(SETUP_LINE.disk!, { retry })).toBe("Освободите место на диске и повторите попытку.");
    expect(en.t("setup.line.offline", { retry: en.t("setup.retryInline") })).toBe(
      "Check your internet connection and try again.",
    );
  });
});

describe("подвал: одна строка на всё, что происходит с движком", () => {
  const opts = { nightly: false, updatedShown: true, ytdlpStatus: null };
  const fmt = en;

  it("тихо — строки нет", () => {
    expect(footerInfo(engineReady("mac"), opts, fmt.t)).toBeNull();
  });

  it("обновление ffmpeg: «ffmpeg 9.0.2 · Updating · 34%»", () => {
    const upd = engineReady("mac", {
      components: [
        installedComponent("mac", "ffmpeg", {
          version: TOOLS.mac.ffmpeg.previous,
          phase: downloadingPhase("mac", "ffmpeg", 0.34),
        }),
        installedComponent("mac", "deno"),
      ],
    });
    // Вне настроек — номер выпуска: «-fs1» и хвост BtbN «-11-ge47273f4d9» человеку ничего не говорят
    expect(footerInfo(upd, opts, fmt.t)).toEqual({
      subject: "ffmpeg 9.0.2",
      name: "ffmpeg",
      status: "Updating · 34%",
      warning: false,
    });
    const win = engineReady("windows", {
      components: [
        installedComponent("windows", "ffmpeg", {
          version: TOOLS.windows.ffmpeg.previous,
          phase: downloadingPhase("windows", "ffmpeg", 0.34),
        }),
        installedComponent("windows", "deno"),
      ],
    });
    expect(footerInfo(win, opts, fmt.t)?.subject).toBe("ffmpeg 9.0.1");
  });

  it("загрузка yt-dlp важнее загрузки компонента; проверка — после них", () => {
    const both = engineReady("mac", {
      update: { phase: "downloading", done: 1, total: 2 },
      components: [
        installedComponent("mac", "ffmpeg", { phase: downloadingPhase("mac", "ffmpeg", 0.5) }),
        installedComponent("mac", "deno"),
      ],
    });
    expect(footerInfo(both, { ...opts, ytdlpStatus: "Updating · 50%" }, fmt.t)?.subject).toBe("yt-dlp 2026.08.19");
    const check = engineReady("mac", {
      update: { phase: "checking" },
      components: [
        installedComponent("mac", "ffmpeg", { phase: downloadingPhase("mac", "ffmpeg", 0.5) }),
        installedComponent("mac", "deno"),
      ],
    });
    expect(footerInfo(check, { ...opts, ytdlpStatus: "Checking for updates…" }, fmt.t)?.subject).toBe("ffmpeg 9.0.2");
  });

  it("ручная проверка ffmpeg не дошла до сервера — предупреждением; отказ yt-dlp — первым", () => {
    // Окно открыто — значит, всё стоит (setupVisible): в подвале только обновление
    const stale = engineReady("mac", {
      components: [
        installedComponent("mac", "ffmpeg", { phase: OFFLINE }),
        installedComponent("mac", "deno", { phase: OFFLINE }),
      ],
    });
    expect(footerInfo(stale, opts, fmt.t)).toEqual({
      subject: "ffmpeg 9.0.2",
      name: "ffmpeg",
      status: "Couldn't check for updates",
      warning: true,
    });
    const both = { ...stale, update: { phase: "failed", reason: "network", message: "" } as const };
    expect(footerInfo(both, { ...opts, ytdlpStatus: "Couldn't check for updates" }, fmt.t)).toEqual({
      subject: "yt-dlp 2026.08.19",
      name: "yt-dlp",
      status: "Couldn't check for updates",
      warning: true,
    });
  });

  it("про компонент, о котором уже говорит экран, подвал молчит (mute)", () => {
    expect(footerInfo(ytdlpOnly(OFFLINE, { phase: "idle" }), { ...opts, mute: "ffmpeg" }, fmt.t)).toBeNull();
  });

  it("ночная — только версия", () => {
    expect(footerInfo(engineReady("mac"), { ...opts, nightly: true }, fmt.t)).toEqual({
      subject: "yt-dlp 2026.08.19 · nightly",
      name: "yt-dlp · nightly",
      status: null,
      warning: false,
    });
  });
});

describe("версии и «Обновлено»", () => {
  it.each([
    [TOOLS.mac.ffmpeg.fresh, "9.0.2"],
    [TOOLS.mac.ffmpeg.version, "9.0.2"],
    [TOOLS.windows.ffmpeg.version, "9.0.2"],
    [TOOLS.windows.ffmpeg.previous, "9.0.1"],
    [TOOLS.mac.deno.version, "2.9.7"],
  ])("вне настроек — номер выпуска, без «-fsN» и сборочного хвоста: %s → %s", (version, release) => {
    expect(releaseVersion(version)).toBe(release);
  });

  it("«Обновлено» — без повтора версии и только после настоящего обновления", () => {
    const t = en.t;
    expect(ytdlpStatusText({ phase: "updated", from: "2026.07.04", to: "2026.08.19" }, t)).toBe("Updated");
    // Первая установка: экран настройки уже сказал «Готово»
    expect(ytdlpStatusText({ phase: "updated", from: null, to: "2026.08.19" }, t)).toBeNull();
    expect(ytdlpStatusText({ phase: "up_to_date", version: "2026.08.19" }, t)).toBe("Up to date");
    const opts = { nightly: false, updatedShown: true, mute: null };
    const first = engineReady("mac", { update: { phase: "updated", from: null, to: "2026.08.19" } });
    expect(footerInfo(first, { ...opts, ytdlpStatus: ytdlpStatusText(first.update, t) }, en.t)).toBeNull();
    const upd = engineReady("mac", {
      update: { phase: "updated", from: "2026.07.04", to: "2026.08.19" },
    });
    expect(footerInfo(upd, { ...opts, ytdlpStatus: ytdlpStatusText(upd.update, t) }, en.t)).toEqual({
      subject: "yt-dlp 2026.08.19",
      name: "yt-dlp",
      status: "Updated",
      warning: false,
    });
  });
});

describe("настройки: итог «Проверить обновления» — справа в той же строке", () => {
  const base = engineReady("mac");
  const ffmpeg = base.components[0];
  it("ничего не сменилось — «Актуальная версия»", () => {
    expect(checkOutcome(base, base)).toBe("up_to_date");
  });
  it("сменилась версия yt-dlp или компонента — «Обновлено»", () => {
    expect(checkOutcome(base, { ...base, ytdlp_version: "2099.01.01" })).toBe("updated");
    const next = { ...base, components: [{ ...ffmpeg, version: "9.0.3-fs1" }, base.components[1]] };
    expect(checkOutcome(base, next)).toBe("updated");
  });
  it("отказ yt-dlp, компонента или приложения — «Не удалось проверить»", () => {
    expect(checkOutcome(base, { ...base, update: { phase: "failed", reason: "network", message: "offline" } })).toBe(
      "failed",
    );
    const failed = {
      ...base,
      components: [
        { ...ffmpeg, phase: { phase: "failed" as const, reason: "network" as const, message: "x" } },
        base.components[1],
      ],
    };
    expect(checkOutcome(base, failed)).toBe("failed");
    expect(checkOutcome(base, { ...base, app_update: { phase: "check_failed" } })).toBe("failed");
  });
  it("нашлась новая версия приложения — о ней говорит своя строка, итога нет", () => {
    expect(checkOutcome(base, { ...base, app_update: { phase: "available", version: "0.2.0" } })).toBeNull();
    expect(checkOutcome(base, { ...base, app_update: { phase: "off" } })).toBe("up_to_date");
  });
  it("движок занят сам (проверка, загрузка, сверка) — строка крутится и не нажимается", () => {
    expect(engineBusy(base)).toBe(false);
    expect(engineBusy({ ...base, update: { phase: "checking" } })).toBe(true);
    expect(
      engineBusy({ ...base, components: [{ ...ffmpeg, phase: { phase: "verifying" } }, base.components[1]] }),
    ).toBe(true);
  });
});
