import { describe, expect, it } from "vitest";
import { type MessageKey, en, enPlural } from "./en";
import { ru, ruPlural } from "./ru";

const LANGS = [
  ["en", en, enPlural],
  ["ru", ru, ruPlural],
] as const;

// Окно не называет себя по имени ни в подсказках, ни во фразах отказов; имя — только в заголовке «О программе».
describe("фразы окна не называют приложение по имени", () => {
  it.each(LANGS)("%s", (_, dict, plural) => {
    const texts = [
      ...Object.entries(dict).filter(([key]) => key !== "about.app"),
      ...Object.entries(plural).flatMap(([key, forms]) => Object.values(forms).map((text) => [key, text] as const)),
    ];
    expect(texts.length).toBeGreaterThan(180);
    for (const [key, text] of texts) expect(`${key}: ${text}`).not.toMatch(/FairSave/);
  });
});

// Ссылка бывает и на звук (SoundCloud), поэтому «видео» — только о видеодорожке.
describe("фразы окна не называют скачиваемое видео", () => {
  const TRACK = ["group.video", "group.needOne", "quality.label", "opt.subtitlesNeedVideo"];
  it.each(LANGS)("%s", (_, dict) => {
    const texts = Object.entries(dict).filter(([key]) => !TRACK.includes(key));
    for (const [key, text] of texts) expect(`${key}: ${text}`).not.toMatch(/: .*(video|видео|ролик)/i);
  });
});

// ⓘ строки говорит только о ней самой, без отсылок к соседним строкам.
describe("ⓘ кодека не называет другие кодеки", () => {
  const CODECS = { h264: "H.264", vp9: "VP9", av1: "AV1", hevc: "HEVC", aac: "AAC", opus: "Opus" } as const;
  it.each(LANGS)("%s", (_, dict) => {
    for (const [codec, name] of Object.entries(CODECS)) {
      const text = dict[`info.${codec}` as MessageKey];
      expect(text).toBeTruthy();
      for (const other of Object.values(CODECS)) {
        if (other !== name) expect(`info.${codec}: ${text}`).not.toContain(other);
      }
    }
  });
});
