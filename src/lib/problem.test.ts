// Отказ → экран: у каждого вида отказа одна фраза и не больше одного действия. Отказы —
// фикстуры с настоящими строками yt-dlp; новый вид в contract.ts не соберётся, пока его нет
// в Record<FailureKind, …> fixtures/problems.ts.
import { describe, expect, it } from "vitest";
import type { FailureKind, Problem } from "./contract";
import { PROBLEMS, PROBLEM_VARIANTS, toolInstallFailed } from "./fixtures/problems";
import { engineReady } from "./mock";
import { type ProblemContext, describeProblem, logOf } from "./problem";

const mac = engineReady("mac");
const ctx = (over: Partial<ProblemContext> = {}): ProblemContext => ({
  stage: "probe",
  engine: mac,
  os: "mac",
  lang: "en",
  ...over,
});
const view = (p: Problem, over: Partial<ProblemContext> = {}) => describeProblem(p, ctx(over));
const headline = (p: Problem, over: Partial<ProblemContext> = {}) => view(p, over).headline;

const KINDS = Object.keys(PROBLEMS) as FailureKind[];
const YT = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";

describe("каждый вид отказа показывается", () => {
  it.each([
    ["en", "probe"],
    ["en", "download"],
    ["ru", "probe"],
    ["ru", "download"],
  ] as const)("%s, %s: одна фраза без точки, подстановки закрыты", (lang, stage) => {
    for (const kind of KINDS) {
      const v = view(PROBLEMS[kind], { lang, stage });
      expect(v.headline, kind).not.toBe("");
      expect(v.headline, kind).not.toMatch(/[{}]/);
      expect(v.headline, kind).not.toMatch(/\.$/);
    }
  });

  it("технические строки — только в журнале: ни в одной фразе их нет", () => {
    const v = view(PROBLEMS.conversion_failed, { stage: "download" });
    expect([v.tone, v.action, v.headline]).toEqual(["danger", null, "Couldn't convert to HEVC"]);
    expect(logOf(PROBLEMS.conversion_failed)).toContain("Cannot create compression session: -12903");
    // Подробность отказа, у которого журнал пуст, — сама его строка
    expect(logOf({ ...PROBLEMS.unrecognized, detail: "" })).toMatch(/^TypeError: cannot use 'list'/);
    expect(logOf(PROBLEMS.playlist)).toBe("");
  });
});

describe("фразы", () => {
  const engine = (channel: "stable" | "nightly") => engineReady("mac", { channel });
  // [описание, отказ, контекст, фраза]
  const cases: [string, Problem, Partial<ProblemContext>, string][] = [
    [
      "конвертация, ru",
      PROBLEMS.conversion_failed,
      { lang: "ru", stage: "download" },
      "Не удалось перекодировать в HEVC",
    ],
    ["сайт не найден, en", PROBLEMS.site_not_found, {}, "Site not found"],
    ["сайт не найден, ru", PROBLEMS.site_not_found, { lang: "ru" }, "Сайт не найден"],
    ["опечатка в домене — не «Нет связи»", PROBLEMS.network, { lang: "ru" }, "Нет связи"],
    ["пропавшая папка, mac", PROBLEMS.folder_missing, { stage: "download" }, "This folder isn't there anymore"],
    [
      "пропавшая папка, windows",
      PROBLEMS.folder_missing,
      { stage: "download", os: "windows" },
      "This folder isn't there anymore",
    ],
    ["пропавшая папка, ru", PROBLEMS.folder_missing, { lang: "ru", stage: "download" }, "Этой папки больше нет"],
    ["нечего скачать", PROBLEMS.no_formats, {}, "Nothing to download at this link"],
    [
      "полон системный диск",
      PROBLEM_VARIANTS.noDiskSystem,
      { stage: "download" },
      "Not enough space on the system disk",
    ],
    ["автообновление не помогло, ru", PROBLEMS.extractor_outdated, { lang: "ru" }, "Сайт что-то поменял"],
    ["автообновление не помогло, en", PROBLEM_VARIANTS.outdatedLatest, {}, "The site changed something"],
    [
      "то же на ночной",
      PROBLEMS.extractor_outdated,
      { engine: engine("nightly") },
      "The site changed something, and there's no fix yet",
    ],
    [
      "новее ночной нет",
      PROBLEMS.extractor_outdated,
      { noNewer: true },
      "The site changed something, and there's no fix yet",
    ],
    [
      "обновление упало",
      PROBLEM_VARIANTS.outdatedUpdateFailed,
      { engine: engineReady("mac", { ytdlp_version: "2026.07.04" }) },
      "The site changed something, and yt-dlp couldn't update",
    ],
    ["SABR, en", PROBLEMS.sabr_only, {}, "YouTube needs a token, and the token provider didn't start"],
    ["SABR, ru", PROBLEMS.sabr_only, { lang: "ru" }, "YouTube нужен токен, а провайдер токенов не запустился"],
    ["гео-блок без списка стран, ru", PROBLEM_VARIANTS.geoCodes, { lang: "ru" }, "Недоступно в вашей стране"],
    ["гео-блок, en", PROBLEMS.geo_blocked, {}, "Not available in your country"],
    [
      "сайт из ссылки, Vimeo",
      PROBLEM_VARIANTS.rateLimitedVimeo,
      { url: "https://vimeo.com/76979871" },
      "vimeo.com is limiting requests",
    ],
    ["сайт из ссылки, YouTube, ru", PROBLEMS.extractor_outdated, { url: YT, lang: "ru" }, "YouTube что-то поменял"],
    ["ссылки нет — без имени сайта", PROBLEMS.extractor_outdated, { url: null }, "The site changed something"],
    [
      "возрастной гейт, niconico",
      PROBLEMS.age_restricted,
      { url: "https://www.nicovideo.jp/watch/sm9" },
      "Age-restricted: signing in isn't supported yet",
    ],
    [
      "возрастной гейт, YouTube, ru",
      PROBLEMS.age_restricted,
      { url: YT, lang: "ru" },
      "Возрастное ограничение: вход пока не поддерживается",
    ],
    ["вход, ru", PROBLEMS.login_required, { lang: "ru" }, "Нужен вход в аккаунт, а он пока не поддерживается"],
    ["пустой плейлист, ru", PROBLEM_VARIANTS.playlistEmpty, { lang: "ru" }, "По этой ссылке нечего скачать"],
    ["HTTP 503", PROBLEMS.http_error, {}, "The site is having trouble (error 503)"],
    ["HTTP 401, en", PROBLEM_VARIANTS.http401, {}, "The site refused access (error 401)"],
    ["HTTP 401, ru", PROBLEM_VARIANTS.http401, { lang: "ru" }, "Сайт отказал в доступе (ошибка 401)"],
    ["ожидание, лимит запросов", PROBLEMS.rate_limited, { url: YT }, "YouTube is limiting requests"],
    ["ожидание, бот", PROBLEMS.bot_check, { lang: "ru" }, "YouTube принял запрос за бота"],
    [
      "папка недоступна, mac",
      PROBLEMS.folder_not_writable,
      { stage: "download" },
      "macOS didn't allow saving to this folder",
    ],
    [
      "папка недоступна, windows, ru",
      PROBLEMS.folder_not_writable,
      { stage: "download", os: "windows", lang: "ru" },
      "Windows не разрешила сохранить в эту папку",
    ],
    [
      "DRM у части форматов",
      PROBLEMS.drm,
      { stage: "download", partialDrm: true },
      "This format is DRM-protected — choose another",
    ],
    ["DRM у всего ролика", PROBLEMS.drm, { stage: "probe" }, "DRM-protected"],
    [
      "DRM, выбор ушёл на строку, en",
      PROBLEMS.drm,
      { stage: "download", partialDrm: true, drmNext: "1920×1080" },
      "This format is DRM-protected — 1920×1080 is selected instead",
    ],
    [
      "DRM, выбор ушёл на строку, ru",
      PROBLEMS.drm,
      { stage: "download", partialDrm: true, drmNext: "1920×1080", lang: "ru" },
      "Этот формат защищён DRM — выбран 1920×1080",
    ],
    [
      "DRM, годных строк нет",
      PROBLEMS.drm,
      { stage: "download", partialDrm: true, drmNext: null },
      "This format is DRM-protected — choose another",
    ],
    // Пока инструмента нет, на экране «Настройка»: отказ виден, когда он уже встал
    ["ffprobe входит в ffmpeg", PROBLEM_VARIANTS.missingFfprobe, {}, "ffmpeg is installed now"],
    ["Deno не вставал, ru", toolInstallFailed("js_runtime", "offline"), { lang: "ru" }, "Deno уже установлен"],
    ["обрезанная ссылка, ru", PROBLEMS.truncated_url, { lang: "ru" }, "Ссылка обрезана"],
    ["обрезанная ссылка, en", PROBLEMS.truncated_url, {}, "The link is cut off"],
    ["эфир без записи, ru", PROBLEMS.live_no_recording, { lang: "ru" }, "Эфир закончился без записи"],
    ["эфир без записи, en", PROBLEMS.live_no_recording, {}, "The stream has ended without a recording"],
    ["канал, ru", PROBLEMS.channel, { lang: "ru" }, "Это канал — вставьте ссылку на что\u2011то\u00a0одно"],
    ["канал, en", PROBLEMS.channel, {}, "This is a channel — paste a link to one item"],
    [
      "сбой на компьютере, чтение ссылки",
      {
        ...PROBLEMS.local_error,
        failure: { kind: "local_error", detail: "yt-dlp is not installed yet" },
        detail: "yt-dlp is not installed yet",
      },
      { lang: "ru" },
      "Сбой на этом компьютере",
    ],
    [
      "сбой на компьютере, скачивание",
      PROBLEMS.local_error,
      { stage: "download" },
      "Something went wrong on this computer",
    ],
  ];
  it.each(cases)("%s", (_name, problem, over, expected) => {
    expect(headline(problem, over)).toBe(expected);
  });

  it("ожидание — фраза без чисел", () => {
    for (const p of [PROBLEMS.rate_limited, PROBLEMS.captcha, PROBLEMS.bot_check, PROBLEMS.http_error]) {
      expect(headline(p, { url: YT })).not.toMatch(/\d:\d/);
    }
  });
});

describe("действие отказа", () => {
  const download = { stage: "download" } as const;
  const nightly = engineReady("mac", { channel: "nightly" });
  // [отказ, контекст, действие]
  const cases: [string, Problem, Partial<ProblemContext>, string | null][] = [
    ["приватное", PROBLEMS.private, {}, null],
    ["удалённое", PROBLEMS.not_found, {}, null],
    ["DRM", PROBLEMS.drm, {}, null],
    ["плейлист", PROBLEMS.playlist, {}, null],
    ["сеть", PROBLEMS.network, {}, "retry"],
    ["таймаут", PROBLEMS.timeout, {}, "retry"],
    ["формат больше не отдаётся", PROBLEMS.format_unavailable, download, "reload"],
    ["субтитры при скачивании", PROBLEMS.subtitles_failed, download, "no_subs"],
    ["ограничение частоты", PROBLEMS.rate_limited, {}, "retry"],
    ["проверка на бота", PROBLEMS.bot_check, {}, "retry"],
    ["извлекатель отстал", PROBLEMS.extractor_outdated, {}, "nightly"],
    ["извлекатель отстал на ночной", PROBLEMS.extractor_outdated, { engine: nightly }, "check_update"],
    ["новее ночной нет", PROBLEMS.extractor_outdated, { noNewer: true }, "check_update"],
    ["обновление упало", PROBLEM_VARIANTS.outdatedUpdateFailed, {}, "retry"],
    ["SABR", PROBLEMS.sabr_only, {}, "retry"],
    ["нужен PO-токен", PROBLEMS.po_token_required, {}, "retry"],
    ["нужен вход", PROBLEMS.login_required, {}, null],
    ["возрастной", PROBLEMS.age_restricted, {}, null],
    ["папка недоступна при скачивании", PROBLEMS.folder_not_writable, download, "choose_folder"],
    ["папка недоступна при пробе — проба на диск не пишет", PROBLEMS.folder_not_writable, { stage: "probe" }, null],
    ["полон диск папки — другой диск", PROBLEMS.no_disk_space, download, "choose_disk"],
    ["полон системный диск — повтор", PROBLEM_VARIANTS.noDiskSystem, download, "retry"],
    ["место кончилось при пробе", PROBLEMS.no_disk_space, {}, null],
    ["нет инструмента", PROBLEMS.missing_tool, {}, "retry"],
    ["ошибка в ссылке, ru", PROBLEMS.invalid_url, { lang: "ru" }, null],
    ["обрезанная ссылка", PROBLEMS.truncated_url, {}, null],
    ["канал", PROBLEMS.channel, {}, null],
    ["эфир без записи", PROBLEMS.live_no_recording, {}, null],
    ["сайт не найден", PROBLEMS.site_not_found, {}, null],
    ["перекодирование", PROBLEMS.conversion_failed, download, null],
  ];
  it.each(cases)("%s", (_name, problem, over, expected) => {
    expect(view(problem, over).action).toBe(expected);
  });
});

describe("цвет — по тому, можно ли выбраться", () => {
  // красный — невозможное; ясное действие или ожидание — жёлтый; вход, токен, не-ошибка — серый
  const cases: [string, Problem, Partial<ProblemContext>, string][] = [
    ["приватное", PROBLEMS.private, {}, "danger"],
    ["DRM", PROBLEMS.drm, {}, "danger"],
    ["удалённое", PROBLEMS.not_found, {}, "danger"],
    ["эфир без записи", PROBLEMS.live_no_recording, {}, "danger"],
    ["неверная ссылка", PROBLEMS.invalid_url, {}, "danger"],
    ["обрезанная ссылка", PROBLEMS.truncated_url, {}, "danger"],
    ["сайт не найден", PROBLEMS.site_not_found, {}, "danger"],
    ["DRM у всего ролика", PROBLEMS.drm, { stage: "probe" }, "danger"],
    ["DRM у части форматов", PROBLEMS.drm, { stage: "download", partialDrm: true }, "warning"],
    ["субтитры", PROBLEMS.subtitles_failed, {}, "warning"],
    ["извлекатель отстал", PROBLEMS.extractor_outdated, {}, "warning"],
    ["нет инструмента", PROBLEMS.missing_tool, {}, "warning"],
    ["папка недоступна", PROBLEMS.folder_not_writable, {}, "warning"],
    ["лимит запросов", PROBLEMS.rate_limited, {}, "warning"],
    ["вход", PROBLEMS.login_required, {}, "dim"],
    ["SABR", PROBLEMS.sabr_only, {}, "dim"],
    ["плейлист", PROBLEMS.playlist, {}, "dim"],
    ["канал", PROBLEMS.channel, {}, "dim"],
    ["пустой плейлист", PROBLEM_VARIANTS.playlistEmpty, {}, "dim"],
  ];
  it.each(cases)("%s", (_name, problem, over, expected) => {
    expect(view(problem, { stage: "download", ...over }).tone).toBe(expected);
  });
});
