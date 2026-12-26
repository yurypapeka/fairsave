import { type RefObject, useState } from "react";
import { useResizeObserver } from "./resize";

/** Не влезает ли текст: многоточие или line-clamp (пиксель округления — не обрезка). */
export function isTruncated(el: Element): boolean {
  return el.scrollHeight > el.clientHeight + 1 || el.scrollWidth > el.clientWidth + 1;
}

/**
 * Обрезан ли текст — для подсказки с полным текстом: она нужна только обрезанному.
 * Перемеряется, когда меняется сам текст или размер элемента (окно тянут).
 */
export function useTruncated(ref: RefObject<Element | null>, text: string): boolean {
  const [truncated, setTruncated] = useState(false);
  useResizeObserver([ref], () => setTruncated(!!ref.current && isTruncated(ref.current)), [ref, text]);
  return truncated;
}
