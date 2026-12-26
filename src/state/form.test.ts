// Форма: правки человека, инвариант «видео или звук», субтитры, вставки, DRM. Данные — живые пробы.
import { describe, expect, it } from "vitest";
import type { ProbeResponse, Span } from "../lib/contract";
import probeHtml5 from "../lib/fixtures/probe-html5-subs.json";
import { audioCodecLabel, resolutionLabel } from "../lib/labels";
import { FIXTURES } from "../lib/mock";
import {
  type FormEdit,
  applyFormEdit,
  effectiveSponsor,
  effectiveSubtitles,
  formRestore,
  groupLocked,
  makeForm,
  selectedLabel,
  sponsorWholeOnly,
  sponsorsInRange,
  subtitlesNeedVideo,
  tracksOf,
  withDrmFailure,
} from "./form";
import { edited, formFrom, requestFor } from "./testkit";

type Ok = Extract<ProbeResponse, { status: "ok" }>;
const video = (on: boolean): FormEdit => ({ type: "toggle_video", on });
const audio = (on: boolean): FormEdit => ({ type: "toggle_audio", on });
const trim = (range: Span | null): FormEdit => ({ type: "set_trim", range });

/** Проба BBB, где лучший формат — совмещённый: картинка и звук одним файлом */
function combinedProbe(): Ok {
  const probe = structuredClone(FIXTURES.bbb);
  probe.ladder.video[0].variants[0].combined = true;
  return probe;
}

describe("группы видео и звука", () => {
  it("последнюю включённую группу выключить нельзя", () => {
    const base = formFrom(FIXTURES.bbb);
    const silent = edited(base, audio(false));
    expect(silent.sel).toMatchObject({ videoOn: true, audioOn: false });
    expect(applyFormEdit(silent, video(false))).toBeNull();
    const listen = edited(base, video(false));
    expect(listen.sel).toMatchObject({ videoOn: false, audioOn: true });
    expect(applyFormEdit(listen, audio(false))).toBeNull();
  });

  it("выключатель заперт ровно там, где правка его не примет", () => {
    const locks = (...edits: FormEdit[]) => {
      const form = edited(formFrom(FIXTURES.bbb), ...edits);
      return [groupLocked(form, "video"), groupLocked(form, "audio")];
    };
    expect(locks()).toEqual([false, false]);
    expect(locks(audio(false))).toEqual([true, false]);
    expect(locks(video(false))).toEqual([false, true]);
  });

  it("совмещённый формат несёт звук сам: отдельной дорожки нет, видео выключается и без группы звука", () => {
    const form = formFrom(combinedProbe());
    expect(tracksOf(form)).toMatchObject({ video: { format_id: "315" }, audio: null });
    const silent = edited(form, audio(false));
    expect(groupLocked(silent, "video")).toBe(false);
    expect(edited(silent, video(false)).sel).toMatchObject({ videoOn: false, audioOn: true });
  });
});

describe("отрезок", () => {
  it("тот же отрезок, перевёрнутый и у ролика без длины — правки нет", () => {
    const form = edited(formFrom(FIXTURES.bbb), trim([60, 75]));
    expect(form.trim).toEqual([60, 75]);
    for (const same of [trim([60, 75]), trim([20, 10])]) expect(applyFormEdit(form, same)).toBeNull();
    expect(edited(form, trim([0, 635])).trim).toBeNull();
    const live = { ...form, media: { ...form.media, is_live: true } };
    expect(applyFormEdit(live, trim([1, 5]))).toBeNull();
  });
});

describe("субтитры", () => {
  it("только с видео: без него не уходят, а выбор помнится", () => {
    const form = edited(formFrom(FIXTURES.ted), { type: "set_subs", key: "en" });
    expect(effectiveSubtitles(form)).toMatchObject({ lang: "en", auto: false });
    const listen = edited(form, video(false));
    expect([subtitlesNeedVideo(listen), effectiveSubtitles(listen)]).toEqual([true, null]);
    expect(effectiveSubtitles(edited(listen, video(true)))).toMatchObject({ lang: "en" });
    expect(applyFormEdit(form, { type: "set_subs", key: "xx" })).toBeNull();
  });

  it("язык по умолчанию — ручная дорожка на языке окна, иначе первая", () => {
    const { media, ladder, presets } = FIXTURES.ted;
    const key = (uiLang?: string) =>
      makeForm({ probeId: "p", media, ladder, presets, preset: "max_quality", uiLang }).subsKey;
    expect(key("ru")).toBe("ru");
    expect(key("xx")).toBe(key());
  });

  it("«лучшее доступное» — видео: файл страницы с <track> несёт субтитры", () => {
    // HTML5 <video> с одним <source> и <track kind=subtitles>, ни одной строки
    const form = edited(formFrom(probeHtml5 as unknown as Ok), { type: "set_subs", key: "en" });
    expect(tracksOf(form)).toEqual({ video: null, videoRow: null, audio: null });
    expect(subtitlesNeedVideo(form)).toBe(false);
    expect(effectiveSubtitles(form)).toMatchObject({ lang: "en", auto: false });
  });
});

describe("спонсорские вставки", () => {
  const form = edited(formFrom(FIXTURES.sb), { type: "toggle_sponsor", on: true });
  const segments = form.media.sponsor_segments;
  const at = Math.round(segments[0].start);

  it("отрезку — только задевающие его; вырезать — лишь из целого видео, выбор помнится", () => {
    const hit = edited(form, trim([Math.max(0, at - 5), at + 5]));
    expect(sponsorsInRange(hit)).toEqual([segments[0]]);
    expect([effectiveSponsor(hit, "mark"), effectiveSponsor(hit, "remove")]).toEqual([true, false]);
    expect([sponsorWholeOnly(hit, "mark"), sponsorWholeOnly(hit, "remove")]).toEqual([false, true]);
    expect(effectiveSponsor(edited(hit, trim(null)), "remove")).toBe(true);
  });

  it("отрезок мимо вставок — меток нет", () => {
    // Промежуток между вставками (или до первой, или после последней) длиннее 10 с
    const edges = [0, ...segments.flatMap((s) => [s.start, s.end]), form.media.duration ?? 0];
    const gap = edges.flatMap((a, i): Span[] => (i % 2 === 0 && edges[i + 1] - a >= 10 ? [[a, edges[i + 1]]] : []))[0];
    const miss = edited(form, trim(gap));
    expect(miss.trim).not.toBeNull();
    expect(sponsorsInRange(miss)).toEqual([]);
    expect(effectiveSponsor(miss, "mark")).toBe(false);
  });

  it("у видео без вставок включать нечего", () => {
    expect(applyFormEdit(formFrom(FIXTURES.bbb), { type: "toggle_sponsor", on: true })).toBeNull();
  });
});

describe("«Прочитать ссылку заново»", () => {
  const before = edited(formFrom(FIXTURES.ted), { type: "select_variant", formatId: "134" }, trim([60, 75]), {
    type: "set_subs",
    key: "ru",
  });
  const again = (probe: Ok) =>
    makeForm({ ...probe, probeId: "p2", preset: "max_quality", restore: formRestore(before) });

  it("выбор, отрезок и субтитры на месте", () => {
    expect(again(FIXTURES.ted)).toMatchObject({ sel: before.sel, trim: [60, 75], subsKey: "ru", subsOn: true });
  });

  it("чего у ролика больше нет, то по умолчанию", () => {
    const { ladder, sel, subsOn } = again(FIXTURES.vimeo);
    expect(FIXTURES.vimeo.media.subtitles.map((x) => x.lang)).not.toContain("ru");
    expect([sel.video, sel.audio, subsOn]).toEqual([
      ladder.video[0].variants[0].format_id,
      ladder.audio[0].format_id,
      false,
    ]);
  });
});

describe("DRM у части форматов", () => {
  const label = {
    video: resolutionLabel,
    audio: (a: { codec: "opus" | "aac" | "other" }) => audioCodecLabel(a.codec) ?? "?",
  };
  const hls = (n: number) => `hls-akfire_interconnect_quic-${n}`;

  it("упавший формат запомнен, выбор уходит на следующую строку вниз; карточка её называет", () => {
    // Vimeo (probe-vimeo.json): 720p → отказ
    const form = formFrom(FIXTURES.vimeo);
    expect(form.sel.video).toBe(hls(2644));
    const first = withDrmFailure(form, requestFor(form));
    expect([first.drmFailed, first.sel.video]).toEqual([[hls(2644)], hls(1526)]);
    expect(selectedLabel(first, label)).toBe("960×540");
    const second = withDrmFailure(first, requestFor(first));
    expect([second.drmFailed, second.sel.video]).toEqual([[hls(2644), hls(1526)], hls(794)]);
  });

  it("пресеты и перечитанная ссылка обходят упавшие форматы", () => {
    const form = formFrom(FIXTURES.vimeo);
    const failed = withDrmFailure(form, requestFor(form));
    const restore = { ...formRestore(failed), sel: { ...failed.sel, video: "gone" } };
    for (const preset of ["max_quality", "compact"] as const) {
      const again = makeForm({ ...FIXTURES.vimeo, probeId: "p2", preset, restore });
      expect([again.drmFailed, again.sel.video]).toEqual([[hls(2644)], hls(1526)]);
    }
  });

  it("звук без видео: другая дорожка того же языка; годных нет — выбор на месте, называть нечего", () => {
    const form = edited(formFrom(FIXTURES.bbb), video(false));
    const after = withDrmFailure(form, { video: null, audio: "140" });
    expect([after.sel.audio, selectedLabel(after, label)]).toEqual(["250", "Opus"]);
    const both = withDrmFailure(after, { video: null, audio: "250" });
    expect([both.sel.audio, selectedLabel(both, label)]).toEqual(["250", null]);
  });

  it("упал исходник конвертации — другая строка из того же исходника не берётся", () => {
    const form = edited(formFrom(FIXTURES.bbbHevc), { type: "select_variant", formatId: "hevc:315" });
    const failed = withDrmFailure(form, requestFor(form));
    expect([failed.drmFailed, failed.sel.video]).toEqual([["315"], "hevc:308"]);
  });
});
