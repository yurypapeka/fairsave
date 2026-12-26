// Подписи строк — на настоящих свёртках живых проб.
import { describe, expect, it } from "vitest";
import type { ProbeResponse } from "./contract";
import { makeI18n, translatePlural } from "../i18n";
import type { Fmt } from "./format";
import {
  audioRowView,
  bestAvailableHint,
  channelsLabel,
  resolutionLabel,
  shortLanguageCode,
  videoRowView,
} from "./labels";
import { FIXTURES } from "./mock";
import twoSources from "./fixtures/probe-html5-two-sources.json";
import oneSource from "./fixtures/probe-html5-subs.json";

describe("«Лучшее доступное»: сколько файлов", () => {
  // Живая проба: <video> с двумя <source> (720p и 360p), кодеков нет, source_count 2
  const ladder = (p: unknown) => (p as Extract<ProbeResponse, { status: "ok" }>).ladder;
  it.each([
    ["en", ladder(twoSources).source_count, "The site offers 2 files — the best one is downloaded"],
    ["ru", ladder(twoSources).source_count, "Сайт отдаёт 2 файла — скачается лучший"],
    ["en", ladder(oneSource).source_count, "The site offers a single file"],
  ] as const)("%s, %i → %s", (lang, count, text) => {
    expect(bestAvailableHint(makeI18n(lang), count)).toBe(text);
  });
});

describe("строки VIDEO и AUDIO на живых пробах", () => {
  const fmt = (lang: "en" | "ru"): Fmt => ({ t: makeI18n(lang).t, lang, unitBase: 1000 });

  it("конвертация в HEVC: значок «C» называет исходник, размер — оценкой, ⓘ — только совместимость", () => {
    // Живая проба BBB с нашим ffmpeg 9.1: у 4K строка «HEVC» из VP9 315 (formats.rs add_conversions)
    const row = FIXTURES.bbbHevc.ladder.video[0];
    const hevc = row.variants.find((v) => v.format_id === "hevc:315")!;
    expect(videoRowView(hevc, row, false, 1, fmt("en"))).toEqual({
      label: "HEVC",
      drm: false,
      bitrate: "40 Mb/s",
      size: "≈ 3.18 GB",
      info: "Opens in Final Cut and QuickTime.",
      ariaLabel:
        "HEVC · Downloads VP9, then converts it to HEVC · 40 Mb/s · ≈ 3.18 GB · Opens in Final Cut and QuickTime.",
      upscaled: false,
      convertHint: "Downloads VP9, then converts it to HEVC",
    });
  });

  it("TED: всё качество — AI-апскейл, значок у качества, а не у кодека; DRM и отрезок — в подписи для чтеца", () => {
    const row = FIXTURES.ted.ladder.video[0];
    expect(row.upscaled).toBe(true);
    const view = videoRowView(row.variants[0], row, true, 0.5, fmt("ru"));
    expect(view).toMatchObject({ label: "VP9", upscaled: false, drm: true, convertHint: null, size: "≈ 51,5 МБ" });
    expect(view.ariaLabel).toBe(`VP9 · Защищён DRM — этот формат не скачался · 684 кбит/с · ≈ 51,5 МБ · ${view.info}`);
    // Vimeo HLS: сайт дал только пиковый битрейт — «до», размер из него — оценка сверху
    const vimeo = FIXTURES.vimeo.ladder.video[0];
    expect(videoRowView(vimeo.variants[0], vimeo, false, 1, fmt("en"))).toMatchObject({
      bitrate: "up to 2.6 Mb/s",
      size: "≈ 20.5 MB",
    });
  });

  it("звук: 5.1 — значком; неизвестный кодек Vimeo — как его назвал сайт, без размера и ⓘ", () => {
    expect(audioRowView(FIXTURES.bbbHevc.ladder.audio[0], false, 1, fmt("en"))).toEqual({
      label: "AAC",
      drm: false,
      bitrate: "388 kb/s",
      size: "30.8 MB",
      info: "Opens in any editor and player.",
      ariaLabel: "AAC · 5.1 · 388 kb/s · 30.8 MB · Opens in any editor and player.",
      channels: "5.1",
    });
    expect(audioRowView(FIXTURES.vimeo.ladder.audio[0], false, 1, fmt("en"))).toMatchObject({
      label: "English, high",
      channels: null,
      bitrate: null,
      size: "—",
      info: null,
    });
    expect([1, 2, 6, 8, 4, null].map((n) => channelsLabel(n, makeI18n("ru").t))).toEqual([
      null,
      null,
      "5.1",
      "7.1",
      "4 кан.",
      null,
    ]);
  });
});

describe("множественное число (Intl.PluralRules): правило, а не последняя цифра", () => {
  it.each([
    ["ru", 1, "Сайт отдаёт 1 файл — скачается лучший"],
    ["ru", 2, "Сайт отдаёт 2 файла — скачается лучший"],
    ["ru", 5, "Сайт отдаёт 5 файлов — скачается лучший"],
    ["ru", 11, "Сайт отдаёт 11 файлов — скачается лучший"],
    ["ru", 21, "Сайт отдаёт 21 файл — скачается лучший"],
    ["ru", 22, "Сайт отдаёт 22 файла — скачается лучший"],
    ["en", 1, "The site offers 1 file — the best one is downloaded"],
    ["en", 2, "The site offers 2 files — the best one is downloaded"],
  ] as const)("%s, %i", (lang, n, text) => {
    expect(translatePlural(lang, "best.available.hintMany", n)).toBe(text);
  });
});

describe("подписи строк", () => {
  it("качество — размер кадра: Shorts 1080×1920 вертикальный, TED 4:3 (живые пробы); не «1920p» по меньшей стороне", () => {
    const top = FIXTURES.shorts.ladder.video[0];
    expect([top.width, top.height]).toEqual([1080, 1920]);
    expect(resolutionLabel(top)).toBe("1080×1920");
    expect(resolutionLabel(FIXTURES.ted.ladder.video[0])).toBe("960×720");
    expect(resolutionLabel({ width: 3840, height: 1920, fps: 24 })).toBe("3840×1920");
    expect(resolutionLabel({ width: 2048, height: 858, fps: 24 })).toBe("2048×858");
  });

  it("частота — только выше 30, как в Final Cut; без ширины — по высоте", () => {
    expect(resolutionLabel(FIXTURES.bbb.ladder.video[0])).toBe("3840×2160 60p");
    expect(resolutionLabel(FIXTURES.ted.ladder.video[3])).toBe("320×240");
    expect(resolutionLabel({ width: null, height: 720, fps: 60 })).toBe("720p60");
    expect(resolutionLabel({ width: null, height: 720, fps: 30 })).toBe("720p");
  });

  it("язык дорожки без региона, если он не различает дорожки", () => {
    expect(shortLanguageCode("en-US", ["en-US", "de-DE"])).toBe("en");
    expect(shortLanguageCode("en-US", ["en-US", "en-GB"])).toBe("en-US");
  });
});
