// Выбор дорожек: качество, кодек, звук и его язык — из лестницы форматов ролика. Чистые функции;
// avoid — форматы, упавшие с DRM (Form.drmFailed): их берём, только если других нет.
import type { AudioRow, Ladder, Presets, VideoCodec, VideoRow, VideoVariant } from "../lib/contract";
import { type LastChoice, type PresetKey, isCodecChoice } from "../lib/settings";

export interface Selection {
  videoOn: boolean;
  audioOn: boolean;
  /** format_id выбранного варианта видео (вариант = качество × кодек) */
  video: string | null;
  /** format_id выбранной аудиодорожки */
  audio: string | null;
  /**
   * Кодек, выбранный щелчком или пресетом «Небольшой файл»: другое качество держит его, если
   * он там есть. null — не выбирал, у каждого качества честно лучший.
   */
  codecPref: VideoCodec | null;
}

type Avoid = ReadonlySet<string>;
const NOTHING: Avoid = new Set();

export const hasVideo = (ladder: Ladder) => ladder.video.length > 0;
export const hasAudio = (ladder: Ladder) => ladder.audio.length > 0;
/** Прямая ссылка на файл: выбирать не из чего, «лучшее доступное» (null/null) */
export const isBestAvailable = (ladder: Ladder) => !hasVideo(ladder) && !hasAudio(ladder);

interface FoundVariant {
  row: VideoRow;
  rowIndex: number;
  variant: VideoVariant;
}

export function findVariant(ladder: Ladder, formatId: string | null): FoundVariant | null {
  if (!formatId) return null;
  for (const [rowIndex, row] of ladder.video.entries()) {
    const variant = row.variants.find((v) => v.format_id === formatId);
    if (variant) return { row, rowIndex, variant };
  }
  return null;
}

export function findAudio(ladder: Ladder, formatId: string | null): AudioRow | null {
  return ladder.audio.find((a) => a.format_id === formatId) ?? null;
}

/** Что качается на самом деле: у конвертации — её исходный формат (VideoVariant.source). */
export function downloadId(v: VideoVariant): string {
  return v.source ?? v.format_id;
}

/** Кодек, выбранный человеком, иначе первый — лучший по бэкенду. */
function byCodec(variants: VideoVariant[], pref: VideoCodec | null): VideoVariant | null {
  return variants.find((v) => v.codec === pref) ?? variants[0] ?? null;
}

/** Вариант качества, минуя упавшие с DRM (у конвертации — её исходник: качается он); null — годных нет. */
function usableVariant(row: VideoRow, pref: VideoCodec | null, avoid: Avoid): VideoVariant | null {
  return byCodec(
    row.variants.filter((v) => !avoid.has(downloadId(v))),
    pref,
  );
}

function pickVariant(row: VideoRow, pref: VideoCodec | null, avoid: Avoid): VideoVariant | null {
  return usableVariant(row, pref, avoid) ?? byCodec(row.variants, pref);
}

/**
 * Ближайшая годная строка видео после from — следующая по качеству вниз, иначе лучшая
 * годная выше. AI-апскейл не берём. null — годных нет.
 */
function nextVideo(ladder: Ladder, from: number, pref: VideoCodec | null, avoid: Avoid): VideoVariant | null {
  for (const row of [...ladder.video.slice(from + 1), ...ladder.video.slice(0, from + 1)]) {
    const v = row.upscaled ? null : usableVariant(row, pref, avoid);
    if (v) return v;
  }
  return null;
}

/** Пресеты и запасной выбор не берут AI-апскейл. */
function firstRealRow(ladder: Ladder, avoid: Avoid): VideoRow | null {
  const real = ladder.video.filter((r) => !r.upscaled);
  return real.find((r) => usableVariant(r, null, avoid)) ?? real[0] ?? ladder.video[0] ?? null;
}

/** Оригинальная дорожка, а не автодубляж. */
function firstOriginalAudio(ladder: Ladder, avoid: Avoid): AudioRow | null {
  const ok = ladder.audio.filter((a) => !avoid.has(a.format_id));
  return ok.find((a) => a.original) ?? ok[0] ?? ladder.audio.find((a) => a.original) ?? ladder.audio[0] ?? null;
}

/** Включённые группы: выбранные, если они у ролика есть; ни одной — все, что есть. */
export function groupsOn(ladder: Ladder, videoOn: boolean, audioOn: boolean): Pick<Selection, "videoOn" | "audioOn"> {
  const v = hasVideo(ladder) && (videoOn || !hasAudio(ladder));
  const a = hasAudio(ladder) && (audioOn || !hasVideo(ladder));
  return v || a ? { videoOn: v, audioOn: a } : { videoOn: hasVideo(ladder), audioOn: hasAudio(ladder) };
}

/** Меньшая сторона кадра: у Shorts 1080×1920 — 1080. */
export function sideOf(row: VideoRow): number {
  return row.width ? Math.min(row.width, row.height) : row.height;
}

/**
 * Дорожка AAC к выбору H.264: того же языка, иначе оригинальная. H.264 выбирают ради
 * совместимости, а с Opus он склеится в .mkv, который Final Cut не откроет.
 */
function aacFor(ladder: Ladder, current: AudioRow | null, avoid: Avoid): AudioRow | null {
  if (current?.codec === "aac") return current;
  const ok = ladder.audio.filter((a) => a.codec === "aac" && !avoid.has(a.format_id));
  const lang = current?.language ?? null;
  return ok.find((a) => a.language === lang) ?? ok.find((a) => a.original) ?? null;
}

/** «und» (ISO 639 — язык не определён): дорожки без языка рядом с названными — своей группой */
export const UNDETERMINED = "und";
const languageOf = (row: AudioRow) => row.language ?? UNDETERMINED;

/**
 * Дорожки, возможные с выбранным видео. С конвертацией — только AAC: другой звук в файл не попал
 * бы, его перекодировал бы convert.rs. У языка без AAC остаются все.
 */
export function audioFor(ladder: Ladder, sel: Selection): AudioRow[] {
  if (!sel.videoOn || !findVariant(ladder, sel.video)?.variant.source) return ladder.audio;
  const withAac = new Set(ladder.audio.filter((a) => a.codec === "aac").map(languageOf));
  return ladder.audio.filter((a) => a.codec === "aac" || !withAac.has(languageOf(a)));
}

/** Звук, невозможный с выбранным видео, уступает AAC того же языка. */
export function withPossibleAudio(ladder: Ladder, sel: Selection, avoid: Avoid = NOTHING): Selection {
  const current = findAudio(ladder, sel.audio);
  const rows = audioFor(ladder, sel);
  if (!current || rows.includes(current)) return sel;
  const same = rows.filter((a) => languageOf(a) === languageOf(current));
  const next = same.find((a) => !avoid.has(a.format_id)) ?? same[0];
  return { ...sel, audio: next.format_id };
}

/** Другое качество (список в заголовке VIDEO); включает группу видео. null — ничего не меняется. */
export function withQuality(ladder: Ladder, sel: Selection, index: number, avoid: Avoid = NOTHING): Selection | null {
  const row = ladder.video[index];
  const variant = row ? pickVariant(row, sel.codecPref, avoid) : null;
  if (!variant || (sel.videoOn && findVariant(ladder, sel.video)?.rowIndex === index)) return null;
  return { ...sel, video: variant.format_id, videoOn: true };
}

/**
 * Кодек выбранного качества — выбор человека: его держит и другое качество. H.264 заодно
 * берёт AAC: с Opus вышел бы .mkv. null — такого формата нет или он уже выбран.
 */
export function withVariant(ladder: Ladder, sel: Selection, id: string, avoid: Avoid = NOTHING): Selection | null {
  const variant = findVariant(ladder, id)?.variant;
  if (!variant || (sel.videoOn && sel.video === id && sel.codecPref === variant.codec)) return null;
  const aac = variant.codec === "h264" ? aacFor(ladder, findAudio(ladder, sel.audio), avoid) : null;
  return { ...sel, video: id, codecPref: variant.codec, videoOn: true, audio: aac?.format_id ?? sel.audio };
}

/** Языки звука для списка в заголовке AUDIO, оригинал первым; назван один — списка нет (пусто). */
export function audioLanguages(rows: AudioRow[]): { code: string; original: boolean }[] {
  if (new Set(rows.flatMap((r) => r.language ?? [])).size < 2) return [];
  const originals = new Set(rows.filter((r) => r.original).map(languageOf));
  return [...new Set(rows.map(languageOf))]
    .map((code) => ({ code, original: originals.has(code) }))
    .sort((a, b) => Number(b.original) - Number(a.original));
}

/** Сколько строк звука видно сразу (как formats::VISIBLE_ROWS); остальные — «Показать ещё». */
const VISIBLE_ROWS = 4;

/**
 * Строки звука на экране: дорожки выбранного языка (язык у ролика один — все), первые
 * VISIBLE_ROWS и выбранная. hidden — сколько прячет «Показать ещё».
 */
export function visibleAudio(
  rows: AudioRow[],
  selected: string | null,
  all: boolean,
): { language: string | null; rows: AudioRow[]; hidden: number } {
  const current = rows.find((r) => r.format_id === selected) ?? null;
  const shown = current ?? rows.find((r) => r.original) ?? rows[0];
  const language = shown && audioLanguages(rows).length ? languageOf(shown) : null;
  const pool = language === null ? rows : rows.filter((r) => languageOf(r) === language);
  const visible = pool.filter((r, i) => all || i < VISIBLE_ROWS || r === current);
  return { language, rows: visible, hidden: Math.max(0, pool.length - VISIBLE_ROWS) };
}

/** Другой язык звука — та же ступень битрейта, что была выбрана (лучшая → лучшая). */
export function withLanguage(ladder: Ladder, sel: Selection, code: string): Selection | null {
  const possible = audioFor(ladder, sel);
  const same = (l: string) => possible.filter((r) => languageOf(r) === l);
  const current = findAudio(ladder, sel.audio);
  const rank = current ? same(languageOf(current)).indexOf(current) : 0;
  const next = same(code);
  const row = next[Math.min(rank, next.length - 1)];
  return row ? { ...sel, audio: row.format_id, audioOn: true } : null;
}

/**
 * «Как в прошлый раз» на новом ролике, качество первым: та же высота (или лучшая ниже), в ней
 * тот же кодек, если есть; звук того же кодека и ближайшего битрейта на языке оригинала.
 * Чего у ролика нет — как «Лучшее качество».
 */
export function selectionFromLast(ladder: Ladder, last: LastChoice, avoid: Avoid = NOTHING): Selection {
  // Кодека у ролика нет вовсе — не держим его: другое качество брало бы его зря
  const codec = ladder.video.some((r) => r.variants.some((v) => v.codec === last.codec)) ? last.codec : null;
  const real = ladder.video.filter((r) => !r.upscaled && usableVariant(r, null, avoid));
  const { side } = last;
  const sameSide = side ? (real.find((r) => sideOf(r) <= side) ?? real[real.length - 1]) : real[0];
  const row = sameSide ?? firstRealRow(ladder, avoid);

  const original = firstOriginalAudio(ladder, avoid);
  const lang = original?.language ?? null;
  const sameLang = ladder.audio.filter((a) => a.language === lang && !avoid.has(a.format_id));
  const sameCodec = sameLang.filter((a) => a.codec === last.audioCodec);
  const candidates = sameCodec.length ? sameCodec : sameLang;
  const target = last.audioBitrate;
  const off = (a: AudioRow) => Math.abs((a.bitrate ?? 0) - (target ?? 0));
  const nearest = target ? candidates.reduce<AudioRow | null>((b, a) => (b && off(b) <= off(a) ? b : a), null) : null;

  return {
    ...groupsOn(ladder, last.videoOn, last.audioOn),
    video: (row && pickVariant(row, codec, avoid))?.format_id ?? null,
    audio: (nearest ?? candidates[0] ?? original)?.format_id ?? null,
    codecPref: codec,
  };
}

/** Пресет; его выбор упал с DRM — ближайшая годная строка того же кодека вниз по качеству. */
export function selectionFromPreset(
  ladder: Ladder,
  presets: Presets,
  preset: PresetKey,
  avoid: Avoid = NOTHING,
): Selection {
  const choice = presets[preset];
  const chosen = findVariant(ladder, choice.video);
  let variant = chosen?.variant ?? null;
  if (chosen && avoid.has(chosen.variant.format_id)) {
    variant = nextVideo(ladder, chosen.rowIndex, chosen.variant.codec, avoid);
  }
  if (!variant) {
    const row = firstRealRow(ladder, avoid);
    variant = row && pickVariant(row, null, avoid);
  }
  const audio = findAudio(ladder, choice.audio);
  return {
    videoOn: hasVideo(ladder),
    audioOn: hasAudio(ladder),
    video: variant?.format_id ?? null,
    audio: (audio && !avoid.has(audio.format_id) ? audio : firstOriginalAudio(ladder, avoid))?.format_id ?? null,
    // «Лучшее качество» кодек не запоминает — у каждого качества свой лучший; «Небольшой
    // файл» запоминает: в этом его смысл (720p в H.264 вдвое тяжелее AV1)
    codecPref: preset === "max_quality" || !isCodecChoice(variant?.codec) ? null : variant.codec,
  };
}

/**
 * Формат упал с DRM: выбор уходит на следующую годную строку вниз по качеству, у звука — на
 * другую дорожку, того же языка в первую очередь. Годных нет — остаётся.
 */
export function pastDrm(
  ladder: Ladder,
  sel: Selection,
  failed: { video: string | null; audio: string | null },
  avoid: Avoid,
): Selection {
  if (failed.video) {
    // Запрос несёт исходный формат и у конвертации — сравниваем с тем, что качалось
    const chosen = findVariant(ladder, sel.video);
    if (!chosen || downloadId(chosen.variant) !== failed.video) return sel;
    const next = nextVideo(ladder, chosen.rowIndex, sel.codecPref, avoid);
    return next ? { ...sel, video: next.format_id, videoOn: true } : sel;
  }
  if (!failed.audio || sel.audio !== failed.audio) return sel;
  const at = ladder.audio.findIndex((a) => a.format_id === failed.audio);
  const order = [...ladder.audio.slice(at + 1), ...ladder.audio.slice(0, at)].filter((a) => !avoid.has(a.format_id));
  const next = order.find((a) => a.language === ladder.audio[at]?.language) ?? order[0];
  return next ? { ...sel, audio: next.format_id, audioOn: true } : sel;
}
