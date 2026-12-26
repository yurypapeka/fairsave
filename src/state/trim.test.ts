// Ползунок триммера: настоящие функции Mantine (RangeSlider) — ровно то, что он делает
// с позицией ручки, — и наши правила поверх них.
import { describe, expect, it } from "vitest";
// @ts-expect-error — у внутренних модулей Mantine нет типов
import { getChangeValue } from "../../node_modules/@mantine/core/esm/components/Slider/utils/get-change-value/get-change-value.mjs";
// @ts-expect-error — у внутренних модулей Mantine нет типов
import { getFloatingValue } from "../../node_modules/@mantine/core/esm/components/Slider/utils/get-floating-value/get-floating-value.mjs";
import type { Span } from "../lib/contract";
import { fromSlider, isTrimmable, normalizeTrim, snapToChapters, trimShare } from "./trim";

/** RangeSlider.setRangedValue для правой ручки в позиции x (0..1). */
function dragEnd(value: Span, x: number, duration: number, precision: number): Span {
  const val: number = getChangeValue({ value: x, min: 0, max: duration, step: 1, precision });
  const end = Math.min(Math.max(val, 0), duration);
  return [getFloatingValue(value[0], precision), getFloatingValue(end, precision)];
}

describe("ползунок с дробной длиной ролика", () => {
  // 52.209 — длина ролика Vimeo из format.ts
  it.each([52.209, 140.3, 62.45, 635.6, 62])(
    "правый край — конец ролика, а не отрезок без хвоста: %d с",
    (duration) => {
      const raw = dragEnd([0, duration], 1, duration, 1);
      expect(normalizeTrim(fromSlider(raw, duration), duration)).toBeNull();
    },
  );

  it("без fromSlider щелчок по правой ручке отрезал бы хвост", () => {
    expect(normalizeTrim(dragEnd([0, 52.209], 1, 52.209, 0), 52.209)).toEqual([0, 52]);
  });

  it("набранное в поле начало не округляется, когда тянут конец", () => {
    expect(fromSlider(dragEnd([3.7, 52.209], 0.5, 52.209, 1), 52.209)).toEqual([3.7, 26]);
    // Шаг 1 без точности округлял бы и вторую ручку
    expect(dragEnd([3.7, 52.209], 0.5, 52.209, 0)[0]).toBe(4);
  });

  it("середина остаётся отрезком", () => {
    expect(fromSlider([10, 51], 52.209)).toEqual([10, 51]);
    expect(fromSlider([10, 52], 52.209)).toEqual([10, 52.209]);
  });
});

describe("отрезок", () => {
  it.each<[string, Span, Span | null | undefined]>([
    ["как есть", [60, 75], [60, 75]],
    ["до десятых", [60.04, 75.26], [60, 75.3]],
    // *700-710 за концом 635-секундного видео yt-dlp отдал 1021 байт мусора и назвал успехом
    ["конец за роликом — до конца ролика", [630, 710], [630, 635]],
    ["весь ролик — не отрезок", [0, 635], null],
    ["почти весь — тоже", [0.04, 634.97], null],
    ["перевёрнутый", [20, 10], undefined],
    ["короче секунды", [10, 10.5], undefined],
    ["не число", [Number.NaN, 5], undefined],
  ])("%s", (_name, range, expected) => {
    expect(normalizeTrim(range, 635)).toEqual(expected);
  });

  it("триммер — у ролика от 2 с и не у эфира", () => {
    expect(isTrimmable({ duration: 635, is_live: false })).toBe(true);
    expect(isTrimmable({ duration: 1.9, is_live: false })).toBe(false);
    expect(isTrimmable({ duration: null, is_live: false })).toBe(false);
    expect(isTrimmable({ duration: 635, is_live: true })).toBe(false);
  });

  it("доля ролика: без отрезка и без длины — весь", () => {
    expect(trimShare([60, 75], 600)).toBe(15 / 600);
    expect(trimShare(null, 600)).toBe(1);
    expect(trimShare([60, 75], null)).toBe(1);
  });
});

describe("прилипание ручек к главам", () => {
  const bounds = [0, 79, 248, 562, 1309];
  // [было, стало, результат]: двигается та ручка, что изменилась
  it.each<[string, Span, Span, Span]>([
    ["ближе порога — на границу", [0, 1309], [75, 1309], [79, 1309]],
    ["конец тоже", [0, 1309], [0, 250], [0, 248]],
    ["дальше порога — как есть", [0, 1309], [70, 1309], [70, 1309]],
    ["не двигавшаяся ручка не прилипает, даже рядом с границей", [77, 310], [77, 300], [77, 300]],
    ["отрезок не короче секунды", [70, 79.5], [78.5, 79.5], [78.5, 79.5]],
  ])("%s", (_name, was, now, snapped) => {
    expect(snapToChapters(now, was, bounds, 5)).toEqual(snapped);
  });
});
