// Отказы для мока: вид отказа и действие — как их считает бэкенд (extract/failure.rs), а
// технический текст — настоящие строки yt-dlp из живых прогонов и тестов extract/classify.rs, как их
// отдаёт бэкенд (extract/detail.rs: без адресов, токенов и папки пользователя); нет настоящей — пусто.
import type { Failure, FailureKind, Problem, Recovery, Repair } from "../contract";

/** Строка yt-dlp, когда имя сайта не находится (macOS, живой вывод 2026.11.23). */
export function siteNotFoundLine(host: string, id: string): string {
  const conn = `HTTPSConnection(host='${host}', port=443): Failed to resolve '${host}' ([Errno 8] nodename nor servname provided, or not known)`;
  return `ERROR: [generic] ${id}: Unable to download webpage: ${conn} (caused by TransportError("${conn}"))`;
}

const line = {
  private: "ERROR: [youtube] yZIXLfi8CZQ: Private video",
  removed:
    "ERROR: [youtube] 6SJNVb0GnPI: This video has been removed for violating YouTube's policy on hate speech. Learn more about combating hate speech in your country.",
  unsupported: "ERROR: Unsupported URL: https://example.com/",
  vimeoLogin:
    "ERROR: [vimeo] 76979871: The web client only works when logged-in. Use --cookies, --cookies-from-browser, --username and --password, --netrc-cmd, or --netrc (vimeo) to provide account credentials. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ  for how to manually pass cookies",
  drm: "ERROR: This format is DRM protected; Try selecting another format with --format or add --check-formats to automatically fallback to the next best format",
  http401:
    "ERROR: [vimeo] 1084537: Unable to download webpage: HTTP Error 401: Unauthorized (caused by <HTTPError 401: Unauthorized>)",
  formatGone:
    "ERROR: [youtube] aqz-KE-bpKQ: Requested format is not available. Use --list-formats for a list of available formats",
  noFfmpeg:
    "ERROR: You have requested merging of multiple formats but ffmpeg is not installed. Aborting due to --abort-on-error",
  noFfprobe:
    "ERROR: Postprocessing: Unable to determine video duration: ffprobe not found. Please install or provide the path using --ffmpeg-location",
  ffmpeg403: "ERROR: ffmpeg exited with code 8",
  // Через мёртвый прокси
  network:
    "ERROR: [youtube] aqz-KE-bpKQ: Unable to download API page: ('Unable to connect to proxy', NewConnectionError(\"HTTPSConnection(host='127.0.0.1', port=9): Failed to establish a new connection: [Errno 61] Connection refused\"))",
  // Имя сайта не находится (0.47 с вместе с проверкой DNS)
  siteNotFound: siteNotFoundLine("www.nonexistent-fairsave-check.invalid", "watch?v=5LmDMv-HR18"),
  // Падение yt-dlp на --remove-chapters '*10-20' + --sponsorblock-remove
  traceback: "TypeError: cannot use 'list' as a set element (unhashable type: 'list')",
  // Строки из исходников yt-dlp
  // yt-dlp#12762, дословно: апостроф типографский (U+2019), как у самого YouTube
  bot: "ERROR: [youtube] 5oKpoqmUj64: Sign in to confirm you\u2019re not a bot. Use --cookies-from-browser or --cookies for the authentication.",
  rateLimited:
    "ERROR: [youtube] abc: This content isn't available, try again later. The current session has been rate-limited by YouTube.",
  age: "ERROR: Sign in to confirm your age. This video may be inappropriate for some users.",
  // Формат YoutubeDL.py: полные имена стран (ISO3166Utils.short2full), своя строка
  geo: "ERROR: [youtube] aqz-KE-bpKQ: The uploader has not made this video available in your country\nThis video is available in United States, Canada.\nYou might want to use a VPN or a proxy server (with --proxy) to workaround.",
  outdated: "ERROR: unable to download video data: HTTP Error 403: Forbidden",
  sabr: "WARNING: Some web_safari client https formats have been skipped as they are missing a URL. YouTube is forcing SABR streaming for this client.",
  http503: "ERROR: Unable to download: HTTP Error 503: Service Unavailable",
  // Старый эфир Lofi Girl и watch?v= с 10 знаками id (yt-dlp 2026.11.23)
  liveNoRecording: "ERROR: [youtube] jfKfPfyJRdk: This live stream recording is not available.",
  truncated:
    "ERROR: [youtube:truncated_id] aqz-KE-bpK: Incomplete YouTube ID aqz-KE-bpK. URL https://www.youtube.com/watch?v=aqz-KE-bpK looks truncated.",
} as const;

function p(failure: Failure, recovery: Recovery, detail = "", repairs: Repair[] = []): Problem {
  return { failure, recovery, detail, repairs };
}

/** Версии — настоящие: 2026.07.04 не качала ничего (403), 2026.08.19 работала (CLAUDE.md §5). */
export const REPAIR_UPDATED: Repair = { action: "updated_extractor", from: "2026.07.04", to: "2026.08.19" };
/** Обновление само не удалось */
const REPAIR_UPDATE_FAILED: Repair = {
  action: "not_possible",
  reason: "update_failed",
  version: null,
  why: "обновление не удалось: сеть: error sending request",
};
const REPAIR_LATEST: Repair = {
  action: "not_possible",
  reason: "already_latest",
  version: "2026.08.19",
  why: "уже последняя версия",
};

/** По одному отказу каждого вида — окно обязано показать любой. */
export const PROBLEMS: Record<FailureKind, Problem> = {
  not_found: p({ kind: "not_found" }, { action: "impossible" }, line.removed),
  invalid_url: p({ kind: "invalid_url" }, { action: "impossible" }),
  http_error: p({ kind: "http_error", status: 503 }, { action: "retry_after", seconds: 60 }, line.http503),
  private: p({ kind: "private" }, { action: "impossible" }, line.private),
  members_only: p({ kind: "members_only" }, { action: "impossible" }),
  age_restricted: p({ kind: "age_restricted" }, { action: "provide_cookies" }, line.age),
  geo_blocked: p(
    { kind: "geo_blocked", countries: ["United States", "Canada"] },
    { action: "impossible" },
    line.geo,
  ),
  login_required: p({ kind: "login_required" }, { action: "provide_cookies" }, line.vimeoLogin),
  captcha: p({ kind: "captcha" }, { action: "retry_after", seconds: 1800 }),
  rate_limited: p({ kind: "rate_limited" }, { action: "retry_after", seconds: 600 }, line.rateLimited),
  bot_check: p({ kind: "bot_check" }, { action: "retry_after", seconds: 1800 }, line.bot),
  sabr_only: p({ kind: "sabr_only" }, { action: "enable_po_token" }, line.sabr, [
    {
      action: "not_possible",
      reason: "po_token_failed",
      version: null,
      why: "провайдер токенов не запустился",
    },
  ]),
  po_token_required: p({ kind: "po_token_required" }, { action: "enable_po_token" }, "", [
    { action: "installed_po_token", version: "2.0.0" },
  ]),
  drm: p({ kind: "drm" }, { action: "impossible" }, line.drm),
  live_not_started: p({ kind: "live_not_started" }, { action: "retry_after", seconds: 300 }),
  live_no_recording: p({ kind: "live_no_recording" }, { action: "impossible" }, line.liveNoRecording),
  truncated_url: p({ kind: "truncated_url" }, { action: "impossible" }, line.truncated),
  network: p({ kind: "network" }, { action: "retry_now" }, line.network),
  site_not_found: p({ kind: "site_not_found" }, { action: "impossible" }, line.siteNotFound),
  unsupported_site: p({ kind: "unsupported_site" }, { action: "impossible" }, line.unsupported),
  extractor_outdated: p({ kind: "extractor_outdated" }, { action: "update_extractor" }, line.outdated, [
    REPAIR_UPDATED,
  ]),
  // Перенос в папку на внешнем диске (живой прогон: Errno 28 при MoveFiles на полный том)
  no_disk_space: p(
    { kind: "no_disk_space", in_output: true },
    { action: "fix_locally" },
    "OSError: [Errno 28] No space left on device: '~/Library/Caches/app.fairsave.desktop/jobs/get-68524/big [big].mp4' -> '/Volumes/FSSMALL/big [big].mp4'",
  ),
  unrecognized: p({ kind: "unrecognized", detail: line.traceback }, { action: "retry_now" }, line.traceback),
  playlist: p({ kind: "playlist", count: 4 }, { action: "impossible" }),
  channel: p({ kind: "channel" }, { action: "impossible" }),
  missing_tool: p({ kind: "missing_tool", tool: "ffmpeg" }, { action: "install_tool" }, line.noFfmpeg),
  format_unavailable: p({ kind: "format_unavailable" }, { action: "retry_now" }, line.formatGone),
  folder_not_writable: p({ kind: "folder_not_writable" }, { action: "fix_locally" }),
  // Папка на внешнем диске, диск отключён (engine/plan.rs)
  folder_missing: p({ kind: "folder_missing" }, { action: "fix_locally" }, "the folder doesn't exist: /Volumes/Footage/Downloads"),
  timeout: p({ kind: "timeout" }, { action: "retry_now" }),
  clip_empty: p({ kind: "clip_empty" }, { action: "impossible" }, "the clip came out empty (1021 bytes): the range may be outside the video"),
  // Отказ hevc_videotoolbox (кадр 12000×12000, наш ffmpeg 9.1, Apple M3)
  conversion_failed: p(
    { kind: "conversion_failed", detail: "[hevc_videotoolbox @ 0x7af1028a80] Cannot create compression session: -12903" },
    { action: "impossible" },
    [
      "[hevc_videotoolbox @ 0x7af1028a80] Cannot create compression session: -12903",
      "[hevc_videotoolbox @ 0x7af1028a80] Try -allow_sw 1. The hardware encoder may be busy, or not supported.",
      "[vost#0:0/hevc_videotoolbox @ 0x7af0c34000] [enc:hevc_videotoolbox @ 0x7af10300a0] Error while opening encoder - maybe incorrect parameters such as bit_rate, rate, width or height.",
    ].join("\n"),
  ),
  local_error: p(
    { kind: "local_error", detail: "can't start yt-dlp: Permission denied (os error 13)" },
    { action: "retry_now" },
    "can't start yt-dlp: Permission denied (os error 13)",
  ),
  subtitles_failed: p({ kind: "subtitles_failed" }, { action: "retry_now" }),
  // Прямая ссылка «download» с application/octet-stream, yt-dlp 2026.08.19: код 0,
  // ext unknown_video, форматов нет
  no_formats: p(
    { kind: "no_formats" },
    { action: "impossible" },
    "[generic] direct file link that is not a known media type (ext unknown_video): yt-dlp gives no format list",
  ),
};

export const PROBLEM_VARIANTS = {
  http401: p({ kind: "http_error", status: 401 }, { action: "impossible" }, line.http401),
  playlistEmpty: p({ kind: "playlist", count: 0 }, { action: "impossible" }),
  outdatedLatest: p({ kind: "extractor_outdated" }, { action: "update_extractor" }, line.outdated, [
    REPAIR_LATEST,
  ]),
  outdatedTrim: p({ kind: "extractor_outdated" }, { action: "update_extractor" }, line.ffmpeg403, [
    REPAIR_UPDATED,
  ]),
  missingFfprobe: p({ kind: "missing_tool", tool: "ffprobe" }, { action: "install_tool" }, line.noFfprobe),
  missingDeno: p({ kind: "missing_tool", tool: "js_runtime" }, { action: "install_tool" }),
  // Обновление само упало (сеть до GitHub) — свежий yt-dlp не пробовали
  outdatedUpdateFailed: p({ kind: "extractor_outdated" }, { action: "update_extractor" }, line.outdated, [
    REPAIR_UPDATE_FAILED,
  ]),
  // Место кончилось во временной папке задания (системный диск), до переноса
  noDiskSystem: p({ kind: "no_disk_space", in_output: false }, { action: "fix_locally" }),
  geoCodes: p({ kind: "geo_blocked", countries: ["US", "CA", "GB"] }, { action: "impossible" }),
  rateLimitedVimeo: p({ kind: "rate_limited" }, { action: "retry_after", seconds: 600 }),
} as const;

/**
 * Заданию нужен инструмент, своего нет, и движок не смог его поставить. Как собирает бэкенд
 * (engine/plan.rs): до yt-dlp дело не дошло, why — причина отказа установки.
 */
export function toolInstallFailed(tool: "ffmpeg" | "js_runtime", why: string): Problem {
  return p(
    { kind: "missing_tool", tool },
    { action: "install_tool" },
    // Причину дописывает бэкенд (Problem::new); у пробы вывода yt-dlp нет: Deno ставился до разбора ссылки
    tool === "ffmpeg" ? `ffmpeg was not found\n${why}` : why,
    [{ action: "not_possible", reason: "tool_install_failed", version: null, why }],
  );
}
