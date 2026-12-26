// Отрезок триммера: границы, прилипание к главам, доля ролика. Чистые функции.
import type { MediaInfo, Span } from "../lib/contract";

/** Минимальная длина отрезка: короче yt-dlp отдаёт мусор и зовёт это успехом */
export const MIN_TRIM = 1;

/** Триммер — у ролика от 2 с и не у эфира. */
export function isTrimmable(media: Pick<MediaInfo, "duration" | "is_live">): boolean {
  return !!media.duration && media.duration >= 2 && !media.is_live;
}

/** Доля отрезка в ролике; весь ролик — 1. */
export function trimShare(trim: Span | null, duration: number | null): number {
  return trim && duration ? (trim[1] - trim[0]) / duration : 1;
}

const round1 = (x: number) => Math.round(x * 10) / 10;

/**
 * Конечные 0 ≤ from < to ≤ duration, не короче секунды. Весь ролик — null (без
 * --download-sections). Некорректное → undefined: поле вернёт старое.
 */
export function normalizeTrim(range: Span, duration: number): Span | null | undefined {
  let [from, to] = range;
  if (!Number.isFinite(from) || !Number.isFinite(to) || !(duration > 0)) return undefined;
  from = Math.min(Math.max(0, round1(from)), duration);
  to = Math.min(Math.max(0, round1(to)), duration);
  if (to - from < MIN_TRIM - 1e-9) return undefined;
  if (from <= 0.05 && to >= duration - 0.05) return null;
  return [from, to];
}

/**
 * Значение ползунка → отрезок. Шаг ползунка — целая секунда, а длина ролика — нет (52.209 с):
 * Mantine не дотягивает ручку дальше 52, поэтому последняя целая секунда и дальше — конец
 * ролика. Только для ползунка: набранное в поле — как есть.
 */
export function fromSlider(range: Span, duration: number): Span {
  const [a, b] = range;
  return [a, b >= Math.floor(duration) ? duration : b];
}

/**
 * Прилипание к границам глав: двигается та ручка, чьё значение изменилось; ближе threshold к
 * границе — встаёт ровно на неё, если отрезок не становится короче секунды. Границы — начала
 * и концы глав, начало и конец ролика.
 */
export function snapToChapters(next: Span, prev: Span, bounds: number[], threshold: number): Span {
  const near = (v: number) => {
    let best: number | null = null;
    for (const b of bounds)
      if (Math.abs(b - v) <= threshold && (best === null || Math.abs(b - v) < Math.abs(best - v))) best = b;
    return best;
  };
  let [a, b] = next;
  if (a !== prev[0]) {
    const s = near(a);
    if (s !== null && b - s >= MIN_TRIM) a = s;
  }
  if (b !== prev[1]) {
    const s = near(b);
    if (s !== null && s - a >= MIN_TRIM) b = s;
  }
  return [a, b];
}
