// Порт yt-dlp get_compatible_ext: каждая пара кодеков YouTube плюс Vimeo HLS без acodec;
// где пара скачивалась вживую, ожидание — из строки «[Merger] Merging formats into …».
import { describe, expect, it } from "vitest";
import type { AudioRow, VideoVariant } from "./contract";
import { directLinkExt, getCompatibleExt, predictExt } from "./container";
import { FIXTURES } from "./mock";
import compatible from "./fixtures/compatible-ext.json";

const allVideo = (fx: keyof typeof FIXTURES) => FIXTURES[fx].ladder.video.flatMap((r) => r.variants);

function video(id: string, fx: keyof typeof FIXTURES = "bbb"): VideoVariant {
  const v = allVideo(fx).find((x) => x.format_id === id);
  if (!v) throw new Error(`нет формата ${id} в ${fx}`);
  return v;
}

function audio(id: string, fx: keyof typeof FIXTURES = "bbb"): AudioRow {
  const a = FIXTURES[fx].ladder.audio.find((x) => x.format_id === id);
  if (!a) throw new Error(`нет дорожки ${id} в ${fx}`);
  return a;
}

describe("get_compatible_ext: порт yt-dlp", () => {
  // [случай, [кодек, расширение] видео, то же у звука, ответ]
  type Track = [string | null, string];
  it.each<[string, Track, Track, string]>([
    // живой прогон 278+249: Merging formats into «…[aqz-KE-bpKQ].webm»
    ["VP9 + Opus", ["vp09.00.10.08", "webm"], ["opus", "webm"], "webm"],
    // живой прогон 160+139-9: Merging formats into «<...>.mp4»
    ["H.264 + AAC", ["avc1.4d400c", "mp4"], ["mp4a.40.5", "m4a"], "mp4"],
    ["VP9 + AAC: вместе не живут ни в mp4, ни в webm", ["vp9", "webm"], ["mp4a.40.2", "m4a"], "mkv"],
    ["AV1 + AAC", ["av01.0.13M.08", "mp4"], ["mp4a.40.2", "m4a"], "mp4"],
    ["AV1 + Opus: mp4 проверяется первым, но opus в нём нет", ["av01.0.13M.08", "mp4"], ["opus", "webm"], "webm"],
    ["H.264 + Opus", ["avc1.640028", "mp4"], ["opus", "webm"], "mkv"],
    ["нули выкидываются из кода целиком: «vp09» → «vp9»", ["vp09", "mp4"], ["opus", "mp4"], "webm"],
    ["сайт кодека не назвал (Vimeo HLS): решают расширения", ["avc1.64001F", "mp4"], [null, "mp4"], "mp4"],
    ["то же, а расширения из разных семейств", [null, "webm"], [null, "m4a"], "mkv"],
  ])("%s", (_name, v, a, ext) => {
    expect(getCompatibleExt(v, a)).toBe(ext);
  });
});

describe("predictExt: имя файла до скачивания", () => {
  // [видео, звук, перепаковка, расширение]; BBB: 315 — VP9, 299 — H.264, 401 — AV1, 140 — AAC, 250 — Opus
  it.each<[string | null, string | null, boolean, string]>([
    ["315", "140", false, "mkv"], // .mp4 честно не обещаем
    ["315", "140", true, "mkv"],
    ["315", "250", false, "webm"],
    ["315", "250", true, "mkv"], // --remux-video webm>mkv
    ["299", "140", true, "mp4"],
    ["299", "250", false, "mkv"],
    ["401", "140", true, "mp4"],
    ["401", "250", false, "webm"],
    ["401", "250", true, "mkv"],
    // одна дорожка — склейки нет; перепаковка звук не трогает
    [null, "140", true, "m4a"],
    [null, "250", true, "webm"],
    ["315", null, false, "webm"],
    ["315", null, true, "mkv"],
    ["299", null, true, "mp4"],
  ])("BBB: видео %s + звук %s, перепаковка %s → %s", (v, a, remux, ext) => {
    expect(predictExt(v === null ? null : video(v), a === null ? null : audio(a), remux)).toBe(ext);
  });

  it("Vimeo HLS: видео avc1/mp4 + звук без кодека/mp4 → mp4", () => {
    const v = FIXTURES.vimeo.ladder.video[0].variants[0];
    const a = FIXTURES.vimeo.ladder.audio[0];
    expect(predictExt(v, a, true)).toBe("mp4");
  });

  it("ничего не выбрано (прямая ссылка, E2) → расширение неизвестно до ответа бэкенда", () => {
    expect(predictExt(null, null, true)).toBeNull();
  });

  it("все 270 реальных пар кодек×расширение совпадают с yt-dlp", () => {
    // fixtures/compatible-ext.json — вывод самого get_compatible_ext
    const bad: string[] = [];
    for (const [vc, ac, ve, ae, expected] of compatible as [string | null, string | null, string, string, string][]) {
      const got = getCompatibleExt([vc, ve], [ac, ae]);
      if (got !== expected) bad.push(`${vc}/${ve} + ${ac}/${ae}: yt-dlp ${expected}, окно ${got}`);
    }
    expect(bad).toEqual([]);
  });
});

describe("directLinkExt: расширение из адреса, как его берёт yt-dlp (determine_ext), только медиа", () => {
  // Живая проба (fixtures/probe-direct.json): webpage_url и file_stem «mov_bbb [mov_bbb]»
  it.each<[string, string, string | null]>([
    ["адрес живой пробы", FIXTURES.direct.media.webpage_url, "mp4"],
    ["регистр как в адресе, запрос не мешает", "https://example.com/clip.MOV?token=1", "MOV"],
    ["страница, не файл", "https://example.com/watch.php?id=3", null],
    ["без расширения", "https://example.com/video", null],
    ["плейлист HLS — не файл", "https://example.com/live/stream.m3u8", null],
  ])("%s", (_name, url, ext) => {
    expect(directLinkExt(url)).toBe(ext);
  });
});
