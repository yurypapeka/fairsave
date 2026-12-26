// Числа и строки для человека: единицы по платформе (Finder — 1000, проводник — 1024),
// русская десятичная запятая, таймкоды триммера, суффикс обрезанного файла, имя в узкой строке.
import { describe, expect, it } from "vitest";
import {
  displayPath,
  formatBitrate,
  formatBytes,
  fitTitle,
  formatTimecode,
  parseTimecode,
  splitFileName,
  trimDecimals,
  trimSuffix,
  formatTrimRange,
} from "./format";

// Размеры — точные filesize живой пробы BBB (315 + 140) и размер провайдера токенов
// из живого EngineStatus (fixtures-be/engine-status-ready.json)
const BBB_315_140 = 1_362_269_481 + 10_271_496;
const AAC_140 = 10_271_496;
const POT_BYTES = 153_962_970;

/** Intl ставит в русские числа неразрывный пробел — сравниваем без него */
const plain = (s: string) => s.replace(/\u00a0|\u202f/g, " ");

describe("размеры: как в системном файловом менеджере", () => {
  it.each([
    [BBB_315_140, "en", 1000, "1.37 GB"],
    [AAC_140, "en", 1000, "10.3 MB"],
    [POT_BYTES, "en", 1000, "154 MB"],
    [BBB_315_140, "en", 1024, "1.28 GB"],
    [AAC_140, "en", 1024, "9.80 MB"],
    [POT_BYTES, "en", 1024, "147 MB"],
    [BBB_315_140, "ru", 1000, "1,37 ГБ"],
    [AAC_140, "ru", 1024, "9,80 МБ"],
    // 999.6 MB не пишется как «1000 MB»
    [999_600_000, "en", 1000, "1.00 GB"],
    // три знака — и там, где округление переходит через десяток
    [9_996_000, "en", 1000, "10.0 MB"],
    [99_960_000, "en", 1000, "100 MB"],
  ] as const)("%i Б, %s, %i → %s", (bytes, lang, base, text) => {
    expect(plain(formatBytes(bytes, lang, base))).toBe(text);
  });
});

describe("битрейт: всегда десятичный", () => {
  it.each([
    [17162, "en", "17 Mb/s"],
    [8982, "en", "9 Mb/s"],
    [8982, "ru", "9 Мбит/с"],
    [4319, "en", "4.3 Mb/s"],
    [4319, "ru", "4,3 Мбит/с"],
    [129.5, "en", "130 kb/s"],
    [999.6, "en", "1 Mb/s"],
  ] as const)("%f кбит/с, %s → %s", (kbps, lang, text) => {
    expect(plain(formatBitrate(kbps, lang))).toBe(text);
  });
});

describe("таймкоды триммера", () => {
  it.each([
    [[512.5], "8:32.5"],
    [[571], "9:31"],
    [[3723], "1:02:03"],
    [[65, true], "0:01:05"],
    // оба конца одной точности: ползунок тянется целыми секундами, десятые — только набранные в поле
    [[512, false, 0], "8:32"],
    [[571, false, 1], "9:31.0"],
    [[58.5, false, 1], "0:58.5"],
    [[52.209, false, 0], "0:52"],
  ] as [Parameters<typeof formatTimecode>, string][])("форматирование %j → %s", (args, text) => {
    expect(formatTimecode(...args)).toBe(text);
  });

  it.each([
    [[512, 571], 635, 0],
    [[512.5, 571], 635, 1],
    // дробная длительность ролика (Vimeo: 52.209 с) — не повод для десятых у отрезка
    [[10, 52.209], 52.209, 0],
    [null, 52.209, 0],
  ] as [[number, number] | null, number, number][])("знаков у отрезка %j из %f → %i", (range, length, digits) => {
    expect(trimDecimals(range, length)).toBe(digits);
  });

  it.each([
    ["1:05", 65],
    ["65", 65],
    ["1:05,5", 65.5],
    ["1:02:03", 3723],
    ["1:75", null],
    ["abc", null],
    ["", null],
  ])("разбор «%s» → %s", (text, seconds) => {
    expect(parseTimecode(text)).toBe(seconds);
  });

  it.each([
    [[60, 75], " (1m00s-1m15s)"],
    [[3723, 3730.5], " (1h02m03s-1h02m10s)"],
  ] as [[number, number], string][])("суффикс обрезанного файла как у бэкенда %j", (range, suffix) => {
    expect(trimSuffix(range)).toBe(suffix);
  });

  // Mantine (precision 1) округлял нетронутый конец 52.209 до 52.2; триммер писал «0:12 … 0:52»,
  // а строка загрузки — «0:12–0:52.2»: число, которого человек не видел
  it.each([
    [[12, 52.2], 52.209, ["0:12", "0:52"]],
    [[8.5, 20], 634.6, ["0:08.5", "0:20.0"]],
    [[60, 75], 3700, ["0:01:00", "0:01:15"]],
  ] as [[number, number], number, [string, string]][])(
    "отрезок в строке загрузки %j из %f — как в триммере",
    (range, length, shown) => {
      expect(formatTrimRange(range, length)).toEqual(shown);
    },
  );
});

describe("пути", () => {
  it("на Mac домашняя папка — «~», на Windows путь как есть", () => {
    expect(displayPath("/Users/yury/Downloads", "/Users/yury", true)).toBe("~/Downloads");
    expect(displayPath("C:\\Users\\yury\\Downloads", "C:\\Users\\yury", false)).toBe("C:\\Users\\yury\\Downloads");
  });
});

describe("название в узкой строке: одно многоточие, без дыр и слипшегося «….mkv»", () => {
  // Ширина — по символу на пиксель: проверяем раскладку, а не шрифт
  const mono = (t: string) => t.length;
  const bbb = "Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film";

  it("влезает — целиком", () => {
    expect(fitTitle(bbb, 200, mono, "middle")).toBe(bbb);
  });

  it("одно расширение — посередине, как Finder; конец — с начала слова", () => {
    const fitted = fitTitle(bbb, 34, mono, "middle");
    expect(fitted.length).toBeLessThanOrEqual(34);
    expect(fitted.match(/…/g)).toHaveLength(1);
    expect(fitted).toBe("Big Buck Bunny 60fps 4K…Short Film");
    expect(fitted.endsWith("Short Film")).toBe(true);
    expect(fitted).not.toMatch(/\s…|…\s/);
  });

  it("перед суффиксом отрезка — с конца, пробел у многоточия срезан", () => {
    const fitted = fitTitle(bbb, 27, mono, "end");
    expect(fitted).toBe("Big Buck Bunny 60fps 4K -…");
    expect(fitted.length).toBeLessThanOrEqual(27);
  });

  it("знак из нескольких кодов не рвётся: ни половинки эмодзи, ни «и» без кратки", () => {
    const title = "👨‍👩‍👧 Семе\u0438\u0306ныи\u0306 архив 🇺🇦🎬 2026 👩🏽‍🚀 космос";
    const graphemes = [...new Intl.Segmenter("ru", { granularity: "grapheme" }).segment(title)].map((g) => g.segment);
    for (let width = 1; width <= title.length; width++) {
      for (const at of ["middle", "end"] as const) {
        const parts = fitTitle(title, width, mono, at).split("…");
        for (const g of parts.flatMap((x) => [...new Intl.Segmenter("ru").segment(x)].map((y) => y.segment)))
          expect(graphemes, `${width}, ${at}`).toContain(g);
      }
    }
  });

  it("места нет совсем — одно многоточие", () => {
    expect(fitTitle(bbb, 1, mono, "middle")).toBe("…");
  });
});

describe("имя файла по частям: название режется первым, суффикс и расширение — никогда", () => {
  // Настоящие итоговые пути живых загрузок (fixtures-be: download-section, download-collision)
  it("отрезок: суффикс времени остаётся в хвосте", () => {
    expect(
      splitFileName(
        "Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film [aqz-KE-bpKQ] (1m00s-1m15s).webm",
      ),
    ).toEqual({
      title: "Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film",
      id: " [aqz-KE-bpKQ]",
      tail: " (1m00s-1m15s).webm",
    });
  });

  it("уникальность « (2)» — тоже хвост", () => {
    expect(
      splitFileName("Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film [aqz-KE-bpKQ] (2).webm").tail,
    ).toBe(" (2).webm");
  });

  it("прямая ссылка: id равен названию, ничего не теряется", () => {
    expect(splitFileName("mov_bbb [mov_bbb].mp4")).toEqual({ title: "mov_bbb", id: " [mov_bbb]", tail: ".mp4" });
  });

  it("скобки внутри названия не принимаются за id (TED с полноширинными знаками yt-dlp)", () => {
    expect(splitFileName("Do schools kill creativity？ ｜ Sir Ken Robinson ｜ TED [iG9CE55wbtY].mkv")).toEqual({
      title: "Do schools kill creativity？ ｜ Sir Ken Robinson ｜ TED",
      id: " [iG9CE55wbtY]",
      tail: ".mkv",
    });
  });
});
