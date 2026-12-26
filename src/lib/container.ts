// Предсказание расширения итогового файла — порт yt-dlp get_compatible_ext
// (utils/_utils.py:3100, 2026.08.19). Окну нужно показать имя файла до скачивания
// («…[id].mkv», а не «.mp4»); итоговый путь всё равно приходит от бэкенда.
import type { AudioRow, VideoVariant } from "./contract";

const COMPATIBLE_CODECS: Record<"mp4" | "webm", ReadonlySet<string>> = {
  mp4: new Set(["av1", "hevc", "avc1", "mp4a", "ac-4", "h264", "aacl", "ec-3"]),
  webm: new Set(["av1", "vp9", "vp8", "opus", "vrbs", "vp9x", "vp8x"]),
};

const COMPATIBLE_EXTS: ReadonlyArray<ReadonlySet<string>> = [
  new Set(["mp3", "mp4", "m4a", "m4p", "m4b", "m4r", "m4v", "ismv", "isma", "mov"]),
  new Set(["webm", "weba"]),
];

/** Расширения медиа для прямой ссылки: «watch.php» или «stream.m3u8» в имени не показываем. */
const DIRECT_MEDIA_EXTS: ReadonlySet<string> = new Set([
  "mp4",
  "m4v",
  "mov",
  "webm",
  "mkv",
  "avi",
  "flv",
  "3gp",
  "ts",
  "wmv",
  "mpg",
  "mpeg",
  "ogv",
  "mp3",
  "m4a",
  "aac",
  "opus",
  "ogg",
  "oga",
  "flac",
  "wav",
  "wma",
]);

/**
 * Расширение прямой ссылки на файл: у такой пробы нет формата с кодеком, а расширения
 * бэкенд не передаёт. yt-dlp берёт его из адреса (determine_ext: последняя «.xxx» пути
 * до «?»); так и делаем, только для расширений медиа. Нет в адресе — не выдумываем.
 */
export function directLinkExt(url: string): string | null {
  const guess = url.split("?")[0].split(".").pop() ?? "";
  if (!/^[A-Za-z0-9]+$/.test(guess)) return null;
  return DIRECT_MEDIA_EXTS.has(guess.toLowerCase()) ? guess : null;
}

/** «avc1.64002a» → «avc1», «vp09.00.51.08» → «vp9» */
const sanitize = (codec: string | null) => codec?.split(".")[0].replace(/0/g, "").toLowerCase() ?? null;

/** Порт get_compatible_ext для одной видео- и одной звуковой дорожки; null — сайт кодека не назвал. */
export function getCompatibleExt(video: [string | null, string], audio: [string | null, string]): string {
  const [vcodec, acodec] = [sanitize(video[0]), sanitize(audio[0])];
  const [vext, aext] = [video[1], audio[1]];
  if (vcodec !== null && acodec !== null) {
    for (const ext of ["mp4", "webm"] as const) {
      if (COMPATIBLE_CODECS[ext].has(vcodec) && COMPATIBLE_CODECS[ext].has(acodec)) return ext;
    }
  }
  return vext === aext || COMPATIBLE_EXTS.some((set) => set.has(vext) && set.has(aext)) ? vext : "mkv";
}

/**
 * Расширение итогового файла для выбранных дорожек.
 * Одна дорожка — её собственный ext (склейки нет). Две — get_compatible_ext.
 * editorReady: `--remux-video "webm>mkv"` бэкенда, только при наличии видео.
 */
export function predictExt(video: VideoVariant | null, audio: AudioRow | null, editorReady: boolean): string | null {
  let ext = video?.ext ?? audio?.ext ?? null;
  if (video && audio && !video.combined) {
    ext = getCompatibleExt([video.codec_id, video.ext], [audio.codec_id, audio.ext]);
  }
  if (editorReady && video && ext === "webm") return "mkv";
  return ext;
}
