// Сценарий отладочного прогона: разбор входа и сжатие состояния для строки лога.
import { describe, expect, it } from "vitest";
import { parseScript, summarize } from "./e2e";
import { seedState } from "./mock";

describe("сценарий отладочного прогона", () => {
  it("принимает полный сценарий", () => {
    expect(
      parseScript({
        url: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
        download: true,
        section: [60, 75],
        cancelAfterMs: 1500,
        outDir: "/tmp/out",
      }),
    ).toEqual({
      url: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
      download: true,
      section: [60, 75],
      cancelAfterMs: 1500,
      outDir: "/tmp/out",
    });
  });

  it("мусор отбрасывается по полям, без ссылки и шагов сценария нет", () => {
    expect(parseScript(null)).toBeNull();
    expect(parseScript({ download: true })).toBeNull();
    expect(parseScript({ download: true, then: ["reboot", 5] })).toBeNull();
    expect(parseScript({ url: "x", subs: "yes", section: [1, "2"], cancelAfterMs: -1 })).toEqual({ url: "x" });
  });

  it("выбор форматов, субтитры, SponsorBlock и шаги настроек", () => {
    // Сценарий живого прогона окна: маленькие форматы TED, затем «Проверить сейчас»
    expect(
      parseScript({
        url: "https://www.youtube.com/watch?v=iG9CE55wbtY",
        download: true,
        video: "160",
        audio: "140",
        subs: true,
        sponsor: true,
        then: ["settle", "wait:1500", "sync", "licenses", "app_restart", "trim:30-40", "wait:x", "trim:5"],
      }),
    ).toEqual({
      url: "https://www.youtube.com/watch?v=iG9CE55wbtY",
      download: true,
      video: "160",
      audio: "140",
      subs: true,
      sponsor: true,
      then: ["settle", "wait:1500", "sync", "licenses", "app_restart", "trim:30-40"],
    });
    // Без ссылки — только запуск и шаги (подмена манифеста, переезд данных): без пробы
    expect(parseScript({ then: ["settle"] })).toEqual({ then: ["settle"] });
  });

  it("строка лога — сжатое состояние, а не вся лестница форматов", () => {
    const ready = seedState("ready", "mac")!.state;
    const s = summarize(ready);
    expect(s).toMatchObject({ screen: "ready", video: "315", audio: "140", ext: "mkv", trim: null });
    expect(JSON.stringify(s).length).toBeLessThan(400);

    const dl = summarize(seedState("downloading", "mac")!.state);
    expect(dl).toMatchObject({ screen: "downloading", stage: "video", phase: "downloading" });

    const failed = summarize(seedState("download-failed-folder", "mac")!.state);
    expect(failed).toMatchObject({ screen: "download_failed", failure: { kind: "folder_not_writable" } });
  });
});
