// Запрос на скачивание, размер и расширение файла — по выбору на живых пробах.
import { describe, expect, it } from "vitest";
import { FIXTURES } from "../lib/mock";
import { predictedExt, sizeOf, willRemux } from "./request";
import { edited, formFrom, requestFor } from "./testkit";

describe("запрос", () => {
  it("4K VP9 + AAC целиком; секунды отрезка — до десятых", () => {
    const form = formFrom(FIXTURES.bbb);
    expect(requestFor(form)).toEqual({
      job_id: "j1",
      probe_id: "p1",
      url: form.media.webpage_url,
      video: "315",
      audio: "140",
      out_dir: "/OUT",
      file_stem: form.media.file_stem,
      editor_ready: true,
      section: null,
      subtitles: null,
      sponsorblock: null,
      convert: null,
    });
    const clip = edited(form, { type: "set_trim", range: [60.04, 75.26] });
    expect(requestFor(clip).section).toEqual([60, 75.3]);
  });

  it("только звук — ни видео, ни перепаковки; прямая ссылка — ни одного формата", () => {
    const listen = edited(formFrom(FIXTURES.bbb), { type: "toggle_video", on: false });
    expect(requestFor(listen)).toMatchObject({ video: null, audio: "140", editor_ready: false });
    expect(requestFor(formFrom(FIXTURES.direct))).toMatchObject({ video: null, audio: null });
  });

  it("субтитры и вставки — действующие: вырезать из отрезка нельзя", () => {
    const form = edited(formFrom(FIXTURES.sb), { type: "toggle_subs", on: true }, { type: "toggle_sponsor", on: true });
    expect(requestFor(form)).toMatchObject({ subtitles: { lang: "en-orig", auto: true }, sponsorblock: "mark" });
    expect(requestFor(form, { sponsorMode: "remove" }).sponsorblock).toBe("remove");
    const at = Math.round(form.media.sponsor_segments[0].start);
    const clip = edited(form, { type: "set_trim", range: [at, at + 5] });
    expect(requestFor(clip)).toMatchObject({ subtitles: { lang: "en-orig", auto: true }, sponsorblock: "mark" });
    expect(requestFor(clip, { sponsorMode: "remove" }).sponsorblock).toBeNull();
  });

  it("«HEVC» качает исходник и просит конвертацию: .mp4, без перепаковки в .mkv", () => {
    const own = formFrom(FIXTURES.bbbHevc);
    const hevc = edited(own, { type: "select_variant", formatId: "hevc:315" });
    expect(requestFor(hevc)).toMatchObject({ video: "315", convert: "hevc", editor_ready: false });
    expect([predictedExt(hevc, true), willRemux(hevc, true)]).toEqual(["mp4", false]);
    expect(requestFor(own)).toMatchObject({ video: "315", convert: null, editor_ready: true });
  });
});

describe("размер", () => {
  it("точные байты дорожек; у отрезка — его доля, со знаком «≈»", () => {
    const form = formFrom(FIXTURES.bbb);
    expect(sizeOf(form)).toEqual({ bytes: 1_362_269_481 + 10_271_496, approx: false });
    const clip = sizeOf(edited(form, { type: "set_trim", range: [60, 75] }))!;
    expect(clip.approx).toBe(true);
    expect(clip.bytes).toBeCloseTo((1_372_540_977 * 15) / 635);
  });

  it("неизвестен хоть у одной дорожки (звук Vimeo) или дорожек нет — неизвестен весь", () => {
    const vimeo = formFrom(FIXTURES.vimeo);
    expect(vimeo.ladder.audio[0].size.kind).toBe("unknown");
    expect(sizeOf(vimeo)).toBeNull();
    expect(sizeOf(edited(vimeo, { type: "toggle_audio", on: false }))).toMatchObject({ approx: true });
    expect(sizeOf(formFrom(FIXTURES.direct))).toBeNull();
  });
});
