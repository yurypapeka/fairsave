// Подписи строк: «3840×2160 60p», «VP9», «AAC · 129 kb/s». Чистые функции.
import type { AudioCodec, AudioRow, Size, VideoCodec, VideoRow, VideoVariant } from "./contract";
import { type Fmt, formatBitrate, formatSize } from "./format";
import type { I18n, MessageKey } from "../i18n";

/** Значки AI (апскейл) и C (конвертация) не переводятся */
export const BADGE_AI = "AI";
export const BADGE_CONVERT = "C";

/**
 * Пояснение к «Лучшему доступному»: «один файл» — только когда он один. Страница с
 * <video> и двумя <source> (720p и 360p, без кодеков — строк нет) файлов отдаёт два.
 */
export function bestAvailableHint(i18n: Pick<I18n, "t" | "tp">, sourceCount: number): string {
  return sourceCount > 1 ? i18n.tp("best.available.hintMany", sourceCount) : i18n.t("best.available.hint");
}

/**
 * Качество — размер кадра, как его отдаёт сайт: «3840×1920», Shorts — «1080×1920», широкий
 * кадр — «2048×858» (YouTube зовёт тот же список 2160p, 1440p, 1080p — классом по ширине).
 * Частота — только выше 30: «3840×2160 60p». Ширину сайт не назвал — по высоте: «720p», «720p60».
 */
export function resolutionLabel(row: Pick<VideoRow, "height" | "width" | "fps">): string {
  const fps = row.fps && row.fps > 30 ? Math.round(row.fps) : null;
  if (!row.width) return `${row.height}p${fps ?? ""}`;
  return `${row.width}×${row.height}${fps ? ` ${fps}p` : ""}`;
}

/** HEVC под разными именами: hvc1/hev1 (MP4), h265, bytevc1 (TikTok). */
const HEVC = /^(hvc1|hev1|hevc|h265|bytevc1)/i;

export function videoCodecLabel(codec: VideoCodec, ext?: string, codecId?: string | null): string {
  switch (codec) {
    case "av1":
      return "AV1";
    case "vp9":
      return "VP9";
    case "h264":
      return "H.264";
    case "hevc":
      return "HEVC";
    case "other":
      // Не имя контейнера вместо кодека («MP4»), если сырой кодек его называет
      if (codecId && HEVC.test(codecId)) return "HEVC";
      if (codecId && /^vp0?8/i.test(codecId)) return "VP8";
      return (ext ?? "").toUpperCase();
  }
}

export function audioCodecLabel(codec: AudioCodec): string | null {
  switch (codec) {
    case "opus":
      return "Opus";
    case "aac":
      return "AAC";
    case "other":
      return null;
  }
}

/**
 * Код языка для подписи дорожки: «en-US» → «en», если другого английского среди
 * дорожек нет. Иначе Intl пишет «American English», «Brazilian Portuguese»,
 * «Spanish (United States)» — в узкой строке это шум. Регион остаётся, только
 * когда он и есть разница (en-US рядом с en-GB).
 */
export function shortLanguageCode(code: string, all: string[]): string {
  const base = code.split("-")[0];
  const sameBase = all.filter((c) => c.split("-")[0] === base);
  return sameBase.length > 1 ? code : base;
}

/** Подпись дорожки звука: кодек; неизвестный кодек (Vimeo HLS) — то, что написал сайт. */
export function audioLabel(r: Pick<AudioRow, "codec" | "tier" | "ext">): string {
  return audioCodecLabel(r.codec) ?? r.tier ?? r.ext.toUpperCase();
}

/** Каналы — значком у кодека, только больше стерео: «5.1», «7.1», иначе «6 кан.». */
export function channelsLabel(channels: number | null, t: I18n["t"]): string | null {
  if (!channels || channels <= 2) return null;
  if (channels === 6) return t("audio.channels51");
  if (channels === 8) return t("audio.channels71");
  return t("audio.channels", { n: channels });
}

/** Размер строки; ratio — доля отрезка (у отрезка размер — «≈»). Неизвестен — «—». */
function rowSize(size: Size, ratio: number, fmt: Fmt): string {
  switch (size.kind) {
    case "unknown":
      return "—";
    case "exact":
      return formatSize(size.bytes * ratio, ratio < 1, fmt.lang, fmt.unitBase);
    case "estimated":
      // HLS: размер посчитан из пикового битрейта — это оценка сверху
      return formatSize(size.bytes * ratio, true, fmt.lang, fmt.unitBase);
  }
}

/** ⓘ строки — только что её откроет: кадр и частота — в названии качества, битрейт — в строке. */
const VIDEO_INFO: Partial<Record<VideoCodec, MessageKey>> = {
  h264: "info.h264",
  vp9: "info.vp9",
  av1: "info.av1",
  hevc: "info.hevc",
};
const AUDIO_INFO: Partial<Record<AudioCodec, MessageKey>> = { aac: "info.aac", opus: "info.opus" };

/** Строка под качеством VIDEO или в AUDIO: всё, что в ней написано, и подпись для чтеца экрана. */
export interface RowView {
  label: string;
  /** Формат уже упал с DRM — замок */
  drm: boolean;
  bitrate: string | null;
  size: string;
  /** ⓘ — совместимость */
  info: string | null;
  ariaLabel: string;
}

export interface VideoRowView extends RowView {
  /** AI у кодека — только когда апскейл не всё качество (иначе значок у качества) */
  upscaled: boolean;
  /** Конвертация — значком «C»; в подсказке — что качается и во что перекодируется */
  convertHint: string | null;
}

export interface AudioRowView extends RowView {
  channels: string | null;
}

const joined = (...parts: (string | false | null)[]) => parts.filter(Boolean).join(" · ");

/** Битрейт колонкой, как у звука: средний — числом; пиковый (HLS: размера сайт не дал) — «до 8 Мбит/с». */
function videoBitrate(v: VideoVariant, fmt: Fmt): string | null {
  if (!v.bitrate) return null;
  const rate = formatBitrate(v.bitrate, fmt.lang);
  return v.bitrate_is_average ? rate : fmt.t("bitrate.peak", { rate });
}

/** Строка кодека качества row; ratio — доля отрезка. */
export function videoRowView(v: VideoVariant, row: VideoRow, drm: boolean, ratio: number, fmt: Fmt): VideoRowView {
  const { t } = fmt;
  const label = videoCodecLabel(v.codec, v.ext, v.codec_id);
  const bitrate = videoBitrate(v, fmt);
  const size = rowSize(v.size, ratio, fmt);
  const upscaled = v.upscaled && !row.upscaled;
  const source = v.source ? row.variants.find((x) => x.format_id === v.source) : undefined;
  const convertHint = v.source
    ? t("hint.convert", { codec: source ? videoCodecLabel(source.codec, source.ext, source.codec_id) : v.source })
    : null;
  const infoKey = VIDEO_INFO[v.codec];
  const info = infoKey ? t(infoKey) : null;
  return {
    label,
    drm,
    bitrate,
    size,
    info,
    ariaLabel: joined(label, upscaled && BADGE_AI, convertHint, drm && t("badge.drm"), bitrate, size, info),
    upscaled,
    convertHint,
  };
}

/**
 * Дорожка звука: «AAC» — подпись, «129 kb/s» — тусклым, как кодек и битрейт у видео: обе группы
 * читаются одной сеткой. Кодек, битрейт, каналы — в строке; в ⓘ — только что откроет Final Cut.
 */
export function audioRowView(r: AudioRow, drm: boolean, ratio: number, fmt: Fmt): AudioRowView {
  const { t } = fmt;
  const label = audioLabel(r);
  const bitrate = r.bitrate ? formatBitrate(r.bitrate, fmt.lang) : null;
  const channels = channelsLabel(r.channels, t);
  const size = rowSize(r.size, ratio, fmt);
  const infoKey = AUDIO_INFO[r.codec];
  const info = infoKey ? t(infoKey) : null;
  return {
    label,
    drm,
    bitrate,
    size,
    info,
    ariaLabel: joined(label, channels, drm && t("badge.drm"), bitrate, size, info),
    channels,
  };
}
