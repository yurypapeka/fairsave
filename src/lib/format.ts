// Числа, время, пути и имена файлов для человека; чистые функции. useFmt — их параметры из
// контекста окна.
import { useMemo } from "react";
import type { Span } from "./contract";
import { type I18n, type Lang, translate, useI18n } from "../i18n";
import { usePlatform } from "./platform";

/** Всё, что нужно для текста: перевод, язык чисел, основание единиц. */
export interface Fmt {
  t: I18n["t"];
  lang: Lang;
  unitBase: 1000 | 1024;
}

/** Fmt окна: язык — из I18nProvider, единицы — из платформы. */
export function useFmt(): Fmt {
  const { t, lang } = useI18n();
  const { unitBase } = usePlatform();
  return useMemo(() => ({ t, lang, unitBase }), [t, lang, unitBase]);
}

function numberFormat(lang: Lang, digits: number): Intl.NumberFormat {
  return new Intl.NumberFormat(lang === "ru" ? "ru-RU" : "en-US", {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  });
}

/** Три значащие цифры, как в Finder: 1.36 GB, 473 MB, 10.3 MB, 5.29 MB. */
function sig3(value: number): number {
  // Границы — после округления: 9.996 — это «10.0», а не «10.00»
  if (value >= 99.95) return 0;
  if (value >= 9.995) return 1;
  return 2;
}

/**
 * Размер файла. base = 1000 на Mac (как Finder), 1024 на Windows (как проводник,
 * который при этом тоже пишет «МБ»). Совпадает с тем, что человек увидит в системе.
 */
export function formatBytes(bytes: number, lang: Lang, base: 1000 | 1024): string {
  const units = ["unit.B", "unit.KB", "unit.MB", "unit.GB", "unit.TB"] as const;
  if (!Number.isFinite(bytes) || bytes < 0) bytes = 0;
  if (bytes < base) return `${Math.round(bytes)} ${translate(lang, "unit.B")}`;
  let value = bytes;
  let i = 0;
  while (value >= base && i < units.length - 1) {
    value /= base;
    i += 1;
  }
  // 999.6 → «1000 MB» выглядит нелепо: переносим в следующую единицу
  if (Math.round(value) >= 1000 && i < units.length - 1) {
    value /= base;
    i += 1;
  }
  return `${numberFormat(lang, sig3(value)).format(value)} ${translate(lang, units[i])}`;
}

/** Размер для показа: «≈ 1,37 ГБ» — оценка, «1,37 ГБ» — точный. */
export function formatSize(bytes: number, approx: boolean, lang: Lang, base: 1000 | 1024): string {
  return (approx ? "≈ " : "") + formatBytes(bytes, lang, base);
}

/**
 * «4,10 / 10,5 МБ»: единица один раз, если у обоих чисел она одна, иначе — у каждого:
 * «512 КБ / 10,5 МБ». Ноль — без единицы: первое событие загрузки всегда done = 0, и
 * «0 Б / 38,5 МБ» читалось бы как две разные величины.
 */
export function formatBytesPair(done: number, total: number, lang: Lang, base: 1000 | 1024): string {
  const a = formatBytes(done, lang, base);
  const b = formatBytes(total, lang, base);
  const unitOf = (s: string) => s.slice(s.lastIndexOf(" ") + 1);
  const left = done === 0 ? "0" : unitOf(a) === unitOf(b) ? a.slice(0, a.lastIndexOf(" ")) : a;
  return translate(lang, "progress.of", { done: left, total: b });
}

/**
 * Битрейт в кбит/с от бэкенда. Битрейты всегда десятичные — это не размер файла.
 * ≥ 10 Мбит/с — целые («17 Mb/s»), 1–10 — одна цифра после запятой без «.0».
 */
export function formatBitrate(kbps: number, lang: Lang): string {
  if (kbps < 999.5) {
    return `${numberFormat(lang, 0).format(Math.round(kbps))} ${translate(lang, "unit.kbps")}`;
  }
  const mbps = kbps / 1000;
  const digits = mbps >= 9.95 || Number.isInteger(Math.round(mbps * 10) / 10) ? 0 : 1;
  const rounded = digits === 0 ? Math.round(mbps) : mbps;
  return `${numberFormat(lang, digits).format(rounded)} ${translate(lang, "unit.Mbps")}`;
}

/** Целые секунды → часы, минуты, секунды. */
function hms(whole: number): { h: number; m: number; s: number } {
  return { h: Math.floor(whole / 3600), m: Math.floor((whole % 3600) / 60), s: whole % 60 };
}

const pad2 = (n: number) => String(n).padStart(2, "0");

/**
 * Таймкод поля триммера. Разделитель дроби — точка в обоих языках: это таймкод, а не
 * число. decimals: 0 — целые секунды, 1 — всегда одна цифра после точки (оба конца
 * отрезка одной точности); без него — дробь, только если она есть.
 */
export function formatTimecode(seconds: number, hours = false, decimals?: 0 | 1): string {
  const tenths = decimals === 0 ? Math.round(Math.max(0, seconds)) * 10 : Math.round(Math.max(0, seconds) * 10);
  const whole = Math.floor(tenths / 10);
  const frac = tenths % 10;
  const { h, m, s } = hms(whole);
  const base = h > 0 || hours ? `${h}:${pad2(m)}:${pad2(s)}` : `${m}:${pad2(s)}`;
  if (decimals === 1 || (decimals === undefined && frac)) return `${base}.${frac}`;
  return base;
}

/**
 * Сколько знаков у таймкодов отрезка. Ползунок ходит целыми секундами; десятые
 * бывают, только если их набрали в поле, — тогда оба конца и длина с одной цифрой
 * после точки. Начало и конец ролика (0 и длительность) в счёт не идут: дробная
 * длительность (у Vimeo — 52.209 с) не повод показывать десятые у отрезка.
 */
export function trimDecimals(range: Span | null, duration: number): 0 | 1 {
  if (!range) return 0;
  const typed = (v: number) => v > 0.05 && v < duration - 0.05 && Math.round(v * 10) % 10 !== 0;
  return typed(range[0]) || typed(range[1]) ? 1 : 0;
}

/**
 * Концы отрезка так, как их показывает триммер: часы — если ролик не короче часа,
 * десятые — по trimDecimals у обоих концов.
 */
export function formatTrimRange(range: Span, duration: number | null): [string, string] {
  if (!duration) return [formatTimecode(range[0]), formatTimecode(range[1])];
  const hours = duration >= 3600;
  const decimals = trimDecimals(range, duration);
  return [formatTimecode(range[0], hours, decimals), formatTimecode(range[1], hours, decimals)];
}

/**
 * Разбор поля таймкода: «1:05», «1:02:03», «65», «65.5», «1:05,5» (русская запятая).
 * Мусор → null (поле вернёт прежнее значение).
 */
export function parseTimecode(text: string): number | null {
  const t = text.trim().replace(",", ".");
  if (!t) return null;
  if (!/^\d+(?::\d{1,2}){0,2}(?:\.\d+)?$/.test(t)) return null;
  const [main, frac] = t.split(".");
  const parts = main.split(":").map((p) => Number(p));
  if (parts.some((p) => !Number.isFinite(p))) return null;
  // Минуты и секунды после первого поля — не больше 59
  if (parts.length > 1 && parts.slice(1).some((p) => p > 59)) return null;
  let seconds = 0;
  for (const p of parts) seconds = seconds * 60 + p;
  if (frac) seconds += Number(`0.${frac}`);
  return seconds;
}

/** Процент без дробей: «34 %» пишем как «34%» в обоих языках — компактно в узком окне. */
export function formatPercent(fraction: number): string {
  return `${Math.floor(Math.min(1, Math.max(0, fraction)) * 100)}%`;
}

/**
 * Суффикс имени обрезанного файла, как его строит бэкенд: «<stem> (1m05s-2m30s)», часы —
 * «1h02m03s». Нужен только для предсказания имени.
 */
export function trimSuffix(section: Span): string {
  const part = (t: number) => {
    const { h, m, s } = hms(Math.floor(t));
    return h > 0 ? `${h}h${pad2(m)}m${pad2(s)}s` : `${m}m${pad2(s)}s`;
  };
  return ` (${part(section[0])}-${part(section[1])})`;
}

/**
 * Путь для показа: на Mac домашняя папка — «~», на Windows путь как есть
 * (проводник «~» не знает).
 */
export function displayPath(path: string, home: string | null, tildeHome: boolean): string {
  if (tildeHome && home) {
    const h = home.replace(/[\\/]+$/, "");
    if (path === h) return "~";
    if (path.startsWith(h + "/")) return "~" + path.slice(h.length);
  }
  return path;
}

/**
 * Название, которое влезает в width пикселей (measure — ширина строки тем же шрифтом):
 * целиком, иначе с одним многоточием. «middle» — как Finder: «Managing Expectati…and
 * Projects.mkv» (CSS-обрезка оставляла дыру перед расширением). «end» — перед суффиксом
 * отрезка: «Big Buck Bunny 60… (8m32s-9m31s).mkv». Пробелы у многоточия срезаются. Режем по
 * видимым знакам: половина эмодзи или буква без своего ударения — чужой знак.
 */
export function fitTitle(title: string, width: number, measure: (s: string) => number, mode: "end" | "middle"): string {
  if (measure(title) <= width) return title;
  const chars = Array.from(new Intl.Segmenter().segment(title), (s) => s.segment);
  const build = (n: number): string => {
    if (mode === "end") return `${chars.slice(0, n).join("").trimEnd()}…`;
    // Конец названия — меньшая часть: начало узнаётся быстрее
    const tailLen = Math.floor(n * 0.4);
    const head = chars
      .slice(0, n - tailLen)
      .join("")
      .trimEnd();
    let tail = chars.slice(chars.length - tailLen).join("");
    // Конец — с начала слова: «…Short Film», а не «…ion Short Film»
    const space = tail.indexOf(" ");
    if (space >= 0 && tail.length - space - 1 >= 3) tail = tail.slice(space + 1);
    return `${head}…${tail.trimStart()}`;
  };
  let lo = 0;
  let hi = chars.length - 1;
  while (lo < hi) {
    const mid = Math.ceil((lo + hi) / 2);
    if (measure(build(mid)) <= width) lo = mid;
    else hi = mid - 1;
  }
  return build(lo);
}

/**
 * Имя файла по частям для обрезки в узкой строке: «<название> [<id>] (1m05s-2m30s) (2).mkv».
 * Режется только название, а суффикс отрезка и расширение видны всегда — по ним человек
 * узнаёт свой файл; « [id]» вызывающий может не показывать. Полное имя — в подсказке.
 */
export function splitFileName(name: string): { title: string; id: string; tail: string } {
  const m = name.match(/^(.*?)( \[[^[\]]+\])?((?: \([^()]*\))*)(\.[A-Za-z0-9]{1,5})?$/);
  if (!m || !m[1]) return { title: name, id: "", tail: "" };
  return { title: m[1], id: m[2] ?? "", tail: (m[3] ?? "") + (m[4] ?? "") };
}
