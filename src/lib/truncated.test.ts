import { describe, expect, it } from "vitest";
import { isTruncated } from "./truncated";

// Размеры — как их отдаёт настоящее окно (мок): название BBB в две строки при ширине 360 —
// 39 px из 39; удлинённое до трёх строк — 78 из 39
const box = (sw: number, cw: number, sh: number, ch: number) =>
  ({ scrollWidth: sw, clientWidth: cw, scrollHeight: sh, clientHeight: ch }) as unknown as Element;

describe("isTruncated — подсказка с полным текстом только у обрезанного", () => {
  it.each([
    ["название влезло в две строки", box(300, 300, 39, 39), false],
    ["line-clamp спрятал третью строку", box(300, 300, 78, 39), true],
    ["многоточие в одну строку", box(412, 300, 19, 19), true],
    ["пиксель округления — не обрезка", box(301, 300, 20, 19), false],
  ])("%s", (_name, el, expected) => {
    expect(isTruncated(el)).toBe(expected);
  });
});
