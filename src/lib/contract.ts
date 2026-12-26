// Контракт между Rust и окном. Зеркало serde-вывода бэкенда — поля в snake_case,
// как их сериализует serde по умолчанию. Аргументы команд верхнего уровня Tauri
// переводит в camelCase сам (url, onEvent, jobId, outDir, fileStem).
//
// Менять только вместе с Rust: любое расхождение молча превращается в undefined.

export type Channel = "stable" | "nightly";

/** Отрезок [начало, конец], секунды */
export type Span = [number, number];

/** Чего не хватило заданию: ffprobe — внутри своего ffmpeg, js_runtime — Deno */
export type MissingTool = "ffmpeg" | "ffprobe" | "js_runtime";

export type Failure =
  | { kind: "not_found" }
  | { kind: "invalid_url" }
  | { kind: "http_error"; status: number }
  | { kind: "private" }
  | { kind: "members_only" }
  | { kind: "age_restricted" }
  | { kind: "geo_blocked"; countries: string[] }
  | { kind: "login_required" }
  | { kind: "captcha" }
  | { kind: "rate_limited" }
  | { kind: "bot_check" }
  | { kind: "sabr_only" }
  | { kind: "po_token_required" }
  | { kind: "drm" }
  | { kind: "live_not_started" }
  /** Эфир кончился, а записи нет (YouTube: «This live stream recording is not available.») */
  | { kind: "live_no_recording" }
  /** Ссылка обрезана: id видео YouTube короче 11 знаков или от ссылки остался `watch?feature=…` */
  | { kind: "truncated_url" }
  | { kind: "network" }
  /** Имя сайта не находится, а связь есть — опечатка в адресе (engine::site_missing) */
  | { kind: "site_not_found" }
  | { kind: "unsupported_site" }
  | { kind: "extractor_outdated" }
  /** in_output: места не хватило при переносе в папку сохранения (её диск полон);
   *  иначе — во временной папке задания на системном диске, и другая папка не поможет */
  | { kind: "no_disk_space"; in_output: boolean }
  | { kind: "unrecognized"; detail: string }
  | { kind: "playlist"; count: number | null }
  /** Ссылка на канал или его вкладку: id плейлиста — сам канал */
  | { kind: "channel" }
  | { kind: "missing_tool"; tool: MissingTool }
  | { kind: "format_unavailable" }
  | { kind: "folder_not_writable" }
  | { kind: "timeout" }
  | { kind: "subtitles_failed" }
  /** отрезок пуст или вне видео: проверили сами, yt-dlp вышел с кодом 0 */
  | { kind: "clip_empty" }
  /** сбой на этом компьютере (yt-dlp не запустился, нет временной папки) — не yt-dlp и не сайт */
  | { kind: "local_error"; detail: string }
  /** код 0, а скачивать нечего: ни одного формата, прямая ссылка — не медиа (не YouTube) */
  | { kind: "no_formats" }
  /** папки сохранения нет: внешний диск отключён, папку перенесли (не запрет системы) */
  | { kind: "folder_missing" }
  /** перекодирование в HEVC не удалось (convert.rs): первая строка ffmpeg или «no hardware HEVC encoder» */
  | { kind: "conversion_failed"; detail: string };

export type FailureKind = Failure["kind"];

export type Recovery =
  | { action: "impossible" }
  | { action: "update_extractor" }
  | { action: "enable_po_token" }
  | { action: "provide_cookies" }
  | { action: "retry_after"; seconds: number }
  | { action: "retry_now" }
  | { action: "fix_locally" }
  | { action: "install_tool" };

export type Repair =
  | { action: "updated_extractor"; from: string | null; to: string }
  | { action: "installed_po_token"; version: string }
  /** Заданию был нужен ffmpeg (или Deno), его не было — движок поставил его сам */
  | { action: "installed_tool"; tool: ToolName; version: string }
  | {
      action: "not_possible";
      /**
       * машиночитаемая причина: окно не разбирает текст из `why`. tool_install_failed — свой
       * ffmpeg или Deno не поставился; `why` — английский текст отказа компонента
       */
      reason:
        "already_latest" | "update_failed" | "po_token_already_installed" | "po_token_failed" | "tool_install_failed";
      /** установленная версия — для already_latest */
      version: string | null;
      why: string;
    };

/** Починка, которую начал движок; install_tool называет, какой компонент ставит. */
export type Repairing =
  { action: "update_extractor" | "install_po_token" } | { action: "install_tool"; tool: ToolName };

/**
 * Ход починки — у пробы и у скачивания. tool — только у install_tool («Ставлю Deno…»); у
 * остальных поля нет (skip_serializing_if).
 */
type RepairEvent = ({ event: "repairing" } & Repairing) | { event: "repaired"; repair: Repair };

export interface Problem {
  failure: Failure;
  recovery: Recovery;
  /** Сырой технический текст для «Подробностей». Может быть пустым. */
  detail: string;
  repairs: Repair[];
}

export type Size = { kind: "exact"; bytes: number } | { kind: "estimated"; bytes: number } | { kind: "unknown" };

/** hevc — свой HEVC сайта (hvc1/hev1) или наша конвертация (VideoVariant.source) */
export type VideoCodec = "av1" | "vp9" | "h264" | "hevc" | "other";
export type AudioCodec = "opus" | "aac" | "other";

export interface VideoVariant {
  format_id: string;
  codec: VideoCodec;
  /** vcodec как его дал yt-dlp («avc1.64002a», «hvc1.2.4.L153»); null — у сайта нет.
   *  Для get_compatible_ext: перечисление теряет HEVC, VP8 и разницу aac/mp4a. */
  codec_id: string | null;
  /** кбит/с; посчитан из точного размера, если он известен */
  bitrate: number | null;
  bitrate_is_average: boolean;
  size: Size;
  ext: string;
  /** Совмещённый формат (видео и звук в одном): аудио-группа не нужна */
  combined: boolean;
  /** «AI-upscaled» у YouTube (id с суффиксом -sr): детали дорисованы, а не из исходника */
  upscaled: boolean;
  /** Конвертация в HEVC (convert.rs): format_id исходного формата, который скачивается и
   *  перекодируется; у своих форматов сайта — null. Нет поля — фикстура снята до него. */
  source?: string | null;
}

export interface VideoRow {
  height: number;
  /** Подпись качества — размер кадра: «3840×1920», Shorts — «1080×1920» (labels.ts) */
  width: number | null;
  fps: number | null;
  hdr: boolean;
  /** Все варианты строки — AI-апскейл: пресеты такую строку не выбирают */
  upscaled: boolean;
  /** По убыванию реального качества; первый — лучший */
  variants: VideoVariant[];
}

export interface AudioRow {
  format_id: string;
  codec: AudioCodec;
  /** acodec как его дал yt-dlp («mp4a.40.2», «ec-3»); null — у сайта нет (Vimeo) */
  codec_id: string | null;
  bitrate: number | null;
  channels: number | null;
  language: string | null;
  size: Size;
  tier: string | null;
  ext: string;
  /** Оригинальная дорожка (language_preference ≥ 10 или «original» в описании), а не автодубляж */
  original: boolean;
}

export interface Ladder {
  video: VideoRow[];
  audio: AudioRow[];
  source_count: number;
}

interface Choice {
  video: string | null;
  audio: string | null;
}

export interface Presets {
  max_quality: Choice;
  compact: Choice;
}

export interface HeatPoint {
  start: number;
  end: number;
  /** 0..1 */
  value: number;
}

export interface Chapter {
  start: number;
  end: number | null;
  title: string;
}

export interface SubtitleLang {
  lang: string;
  name: string | null;
  /** автоматические субтитры (распознанные YouTube), а не загруженные автором */
  auto: boolean;
}

export interface MediaInfo {
  id: string;
  title: string;
  duration: number | null;
  extractor: string;
  webpage_url: string;
  domain: string | null;
  heatmap: HeatPoint[];
  chapters: Chapter[];
  subtitles: SubtitleLang[];
  is_live: boolean;
  /** У части форматов DRM (Vimeo): скачивание может не пройти, сказать заранее */
  has_drm: boolean;
  /** Имя файла без расширения, уже очищенное самим yt-dlp под наш шаблон */
  file_stem: string;
  /** Язык видео по данным сайта (для порядка субтитров и дорожек) */
  language: string | null;
  /** Спонсорские вставки SponsorBlock; пусто, если опция выключена, сайт не YouTube или API не ответил */
  sponsor_segments: SponsorSegment[];
}

export interface SponsorSegment {
  start: number;
  end: number;
  category: string;
}

export type ProbeResponse =
  | { status: "ok"; media: MediaInfo; ladder: Ladder; presets: Presets; repairs: Repair[] }
  | { status: "failed"; problem: Problem };

export type ProbeEvent = RepairEvent;

export type Track = "video" | "audio" | "single";

export type Progress =
  | { phase: "resolving" }
  | {
      phase: "downloading";
      track: Track;
      done: number;
      /** null у HLS и при обрезке: общий размер заранее неизвестен */
      total: number | null;
      /** байт/с */
      speed: number | null;
      /** секунды */
      eta: number | null;
      /** 0..1, когда долю можно посчитать: байты, фрагменты HLS или время ffmpeg при обрезке */
      fraction: number | null;
    }
  | { phase: "merging" }
  | { phase: "embedding_subtitles" }
  | { phase: "sponsor_segments"; removing: boolean }
  | { phase: "remuxing"; from: string; to: string }
  /** Конвертация в HEVC — после всего, что делает yt-dlp: дольше скачивания, с долей и остатком */
  | {
      phase: "converting";
      /** 0..1 по времени ffmpeg; null — длительность файла неизвестна */
      fraction: number | null;
      /** секунды */
      eta: number | null;
      /** во сколько раз быстрее реального времени */
      speed: number | null;
    };

export type SponsorMode = "mark" | "remove";

export interface DownloadRequest {
  job_id: string;
  /** id пробы: бэкенд берёт её сохранённый JSON (--load-info-json), если он свежий */
  probe_id: string | null;
  url: string;
  video: string | null;
  audio: string | null;
  out_dir: string;
  file_stem: string;
  editor_ready: boolean;
  section: Span | null;
  subtitles: { lang: string; auto: boolean } | null;
  sponsorblock: SponsorMode | null;
  /** Перекодировать скачанное: video — исходный формат строки «HEVC» (VideoVariant.source) */
  convert: "hevc" | null;
}

export type DownloadEvent =
  /** Свободное имя выбрано: «<stem> (2)», если «<stem>.*» уже есть в папке */
  { event: "planned"; file_stem: string } | { event: "progress"; progress: Progress } | RepairEvent;

/** Замечания к успешному скачиванию: машинные ключи, текст — в окне */
export type DownloadNote = "subtitles_missing" | "subtitles_unsupported" | "sponsorblock_unavailable";

export type DownloadResponse =
  | { status: "finished"; path: string; bytes: number; repairs: Repair[]; notes: DownloadNote[] }
  | { status: "cancelled"; repairs: Repair[] }
  | { status: "failed"; problem: Problem };

export type UpdatePhase =
  | { phase: "idle" }
  | { phase: "checking" }
  | { phase: "downloading"; done: number; total: number | null }
  | { phase: "verifying" }
  | { phase: "updated"; from: string | null; to: string }
  | { phase: "up_to_date"; version: string }
  | { phase: "failed"; reason: UpdateFailure; message: string };

/** Почему не обновились: «нет связи» — только network */
export type UpdateFailure = "network" | "disk" | "verification" | "blocked" | "other";

/** ffprobe ставится внутри компонента ffmpeg */
export type ToolName = "ffmpeg" | "deno";

export type ComponentPhase =
  | { phase: "idle" }
  | { phase: "checking" }
  | { phase: "downloading"; done: number; total: number | null }
  /** sha256 архива и файлов, распаковка, пробный запуск с проверкой лицензии */
  | { phase: "verifying" }
  | { phase: "failed"; reason: UpdateFailure; message: string };

export interface ComponentStatus {
  name: ToolName;
  /** null — ещё не стоит */
  version: string | null;
  phase: ComponentPhase;
  /** «LGPL-2.1-or-later» | «MIT» */
  license: string | null;
  /** где лежат исходники (LGPL) — для листа «О программе и лицензии» */
  source_url: string | null;
}

export interface LicenseInfo {
  name: string;
  version: string | null;
  license: string;
  text: string;
  source_url: string | null;
}

/** Обновление самого приложения (selfupdate.rs) */
export type AppUpdate =
  /** Сборка себя не обновляет — окно об этом молчит */
  | { phase: "off" }
  /** Новее нет, или ещё не проверяли */
  | { phase: "idle" }
  /** Автообновление выключено */
  | { phase: "available"; version: string }
  | { phase: "downloading"; version: string; percent: number | null }
  /** Скачано и проверено: установится при выходе */
  | { phase: "ready"; version: string }
  /** Отсюда не установить: образ диска, папка без права записи; page — страница выпуска */
  | { phase: "manual"; version: string; page: string | null }
  | { phase: "check_failed" }
  | { phase: "download_failed"; version: string };

export interface EngineStatus {
  /** Номер снимка: ответ команды и событие идут разными путями, и более старый может прийти последним */
  rev: number;
  /** null — ещё не стоит */
  ytdlp_version: string | null;
  channel: Channel;
  update: UpdatePhase;
  /** ffmpeg и deno — всегда оба, в этом порядке */
  components: ComponentStatus[];
  app_update: AppUpdate;
}

/** Имя события, которым бэкенд сообщает о каждой смене EngineStatus */
export const ENGINE_STATUS_EVENT = "engine://status";

/** Пункт меню macOS открывает лист настроек (menu.rs) */
export const MENU_EVENT = "menu://open";
export type MenuTarget = "settings" | "about" | "check";
