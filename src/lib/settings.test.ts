import { describe, expect, it, vi } from "vitest";
import { systemLang } from "../i18n";
import {
  type Settings,
  getSettings,
  initSettings,
  sanitizeLastChoice,
  sanitizeSettings,
  updateSettings,
} from "./settings";

/** Хранилище в памяти: что лежит в файле и что в него записали. */
function memory(file: Partial<Record<keyof Settings, unknown>> | Error) {
  const saved: Settings[] = [];
  return {
    saved,
    store: {
      load: async () => {
        if (file instanceof Error) throw file;
        return { ...file } as Partial<Settings>;
      },
      save: async (s: Settings) => {
        saved.push({ ...s });
      },
    },
  };
}

describe("язык окна", () => {
  // WKWebView отдаёт только первый язык системы: es-ES → английский
  it.each([
    ["ru-RU", "ru"],
    ["ru", "ru"],
    ["en-US", "en"],
    ["es-ES", "en"],
    ["fr-FR", "en"],
  ])("язык системы %s → %s", (system, lang) => {
    expect(systemLang(system)).toBe(lang);
  });

  // [файл, язык системы, язык в настройках, сколько раз записали]
  it.each<[string, Partial<Record<keyof Settings, unknown>> | Error, "ru" | "en", string, number]>([
    ["первый запуск — язык системы, и сразу в файл", {}, "ru", "ru", 1],
    [
      "старое «auto» — как первый запуск, остальное не теряется",
      { language: "auto", preset: "compact", outDir: "/Volumes/Work" },
      "en",
      "en",
      1,
    ],
    ["выбранный язык системе не уступает, файл не переписывается", { language: "en" }, "ru", "en", 0],
    ["файл не прочитался — язык системы в памяти, файл не трогаем", new Error("broken json"), "ru", "ru", 0],
  ])("%s", async (_name, file, system, expected, writes) => {
    const m = memory(file);
    await initSettings(m.store, undefined, system);
    expect(getSettings().language).toBe(expected);
    expect(m.saved).toHaveLength(writes);
    if (file instanceof Error) return;
    if (writes)
      expect(m.saved[0]).toMatchObject({
        language: expected,
        ...(file.language === "auto" ? { preset: "compact", outDir: "/Volumes/Work" } : {}),
      });
    if (file.language === "auto") expect(getSettings()).toMatchObject({ preset: "compact", outDir: "/Volumes/Work" });
  });
});

describe("updateSettings", () => {
  it("записи идут по очереди: медленная старая не ложится поверх новой", async () => {
    const m = memory({ language: "ru" });
    const slow = [20, 0];
    const save = async (s: Settings) => {
      await new Promise((r) => setTimeout(r, slow.shift()));
      await m.store.save(s);
    };
    await initSettings({ ...m.store, save });
    updateSettings({ preset: "compact" });
    updateSettings({ preset: "last" });
    expect(getSettings().preset).toBe("last");
    await vi.waitFor(() => expect(m.saved).toHaveLength(2));
    expect(m.saved[1].preset).toBe("last");
  });
});

describe("sanitizeSettings", () => {
  it("пресета «Для монтажа» нет: сохранённый «editor_friendly» читается как «Лучшее качество»", () => {
    expect(sanitizeSettings({ preset: "editor_friendly" }).preset).toBe("max_quality");
    expect(sanitizeSettings({ preset: "compact" }).preset).toBe("compact");
  });
});

describe("sanitizeLastChoice", () => {
  const last = {
    videoOn: true,
    audioOn: true,
    side: 720,
    codec: "h264",
    audioCodec: "aac",
    audioBitrate: 129,
  } as const;
  it("мусор с диска — null, оба выключены — null", () => {
    expect(sanitizeLastChoice(null)).toBeNull();
    expect(sanitizeLastChoice({ videoOn: "yes" })).toBeNull();
    expect(sanitizeLastChoice({ videoOn: false, audioOn: false })).toBeNull();
  });

  it("неверные поля — null по полю; HEVC — выбор кодека, переживает перезапуск", () => {
    expect(sanitizeLastChoice({ videoOn: true, audioOn: false, side: -5, codec: "prores", audioCodec: 3 })).toEqual({
      videoOn: true,
      audioOn: false,
      side: null,
      codec: null,
      audioCodec: null,
      audioBitrate: null,
    });
    expect(sanitizeLastChoice({ videoOn: true, audioOn: true, side: 2160, codec: "hevc" })?.codec).toBe("hevc");
  });

  it("настройки хранят «Как в прошлый раз»", () => {
    expect(sanitizeSettings({ preset: "last", lastChoice: last })).toMatchObject({ preset: "last", lastChoice: last });
  });
});
