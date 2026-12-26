// Что уйдёт на скачивание: запрос, ожидаемый размер, расширение файла. Чистые функции над формой.
import type { DownloadRequest, Size, SponsorMode } from "../lib/contract";
import { directLinkExt, predictExt } from "../lib/container";
import { type Form, effectiveSponsor, effectiveSubtitles, tracksOf } from "./form";
import { downloadId, isBestAvailable } from "./selection";
import { trimShare } from "./trim";

/** Байты размера; null — сайт его не назвал. */
export function sizeBytes(size: Size): number | null {
  return size.kind === "unknown" ? null : size.bytes;
}

interface SizeEstimate {
  bytes: number;
  /** «≈»: оценка по битрейту (HLS) или пропорция отрезка */
  approx: boolean;
}

/** Размер файла по выбранным дорожкам; null — хоть один неизвестен. */
export function sizeOf(form: Form): SizeEstimate | null {
  const { video, audio } = tracksOf(form);
  const sizes = [video?.size, audio?.size].filter((s) => s !== undefined);
  const bytes = sizes.map(sizeBytes).filter((b) => b !== null);
  if (!sizes.length || bytes.length < sizes.length) return null;
  const share = trimShare(form.trim, form.media.duration);
  return {
    bytes: bytes.reduce((a, b) => a + b, 0) * share,
    approx: share < 1 || sizes.some((s) => s.kind === "estimated"),
  };
}

export function predictedExt(form: Form, editorReady: boolean): string | null {
  // Прямая ссылка на файл: выбирать не из чего, расширение — из адреса, как у yt-dlp
  if (isBestAvailable(form.ladder)) {
    return form.media.extractor === "Generic" ? directLinkExt(form.media.webpage_url) : null;
  }
  const { video, audio } = tracksOf(form);
  // Конвертация пишет .mp4 сама, что бы ни склеил yt-dlp (convert.rs)
  return video?.source ? "mp4" : predictExt(video, audio, editorReady);
}

/** Будет ли перепаковка webm → mkv (yt-dlp --remux-video, только с видео). */
export function willRemux(form: Form, editorReady: boolean): boolean {
  const { video, audio } = tracksOf(form);
  return editorReady && !!video && !video.source && predictExt(video, audio, false) === "webm";
}

/** Секунды для --download-sections: не больше трёх знаков. */
const round3 = (x: number) => Math.round(x * 1000) / 1000;

export function buildRequest(
  form: Form,
  opts: { jobId: string; outDir: string; editorReady: boolean; sponsorMode: SponsorMode },
): DownloadRequest {
  const { video, audio } = tracksOf(form);
  const subs = effectiveSubtitles(form);
  // Строка «HEVC» — конвертация: качается её исходный формат, перекодирует движок
  const convert = video?.source ? "hevc" : null;
  return {
    job_id: opts.jobId,
    probe_id: form.probeId,
    url: form.media.webpage_url,
    video: video && downloadId(video),
    audio: audio?.format_id ?? null,
    out_dir: opts.outDir,
    file_stem: form.media.file_stem,
    // Конвертация пишет .mp4 сама: перепаковка .webm в .mkv перед ней ни к чему
    editor_ready: opts.editorReady && !!video && !convert,
    section: form.trim && [round3(form.trim[0]), round3(form.trim[1])],
    subtitles: subs && { lang: subs.lang, auto: subs.auto },
    sponsorblock: effectiveSponsor(form, opts.sponsorMode) ? opts.sponsorMode : null,
    convert,
  };
}
