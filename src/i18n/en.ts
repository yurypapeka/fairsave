// Все строки окна: заголовок — одно предложение, без извинений и жаргона; yt-dlp и ffmpeg называем
// только там, где пользователю нужно действовать.
export const en = {
  // URL
  "url.placeholder": "Paste or drop a link",
  "url.moreSites": "and over a thousand other sites",
  "url.paste": "Paste",
  "url.clear": "Clear",
  "url.busy": "Finish or cancel the current download first",
  "url.clipboardEmpty": "There's no link in the clipboard",
  // Поле и ⌘V уже говорят «вставьте» — здесь только то, чего они не говорят
  "url.dropNoLink": "There's no link in what you dropped",

  // чтение ссылки
  "probe.slow": "Still reading — some sites take a while",
  "repair.update_extractor": "{site} changed — updating yt-dlp…",
  "repair.update_extractorProgress": "{site} changed — updating yt-dlp · {percent}",
  "repair.install_po_token": "Installing the token provider (≈150 MB, once)…",
  // Пара версий — неразрывными пробелами: на 360 px строка рвалась на стрелке «(2026.07.04 →» / «2026.08.19)»
  "repair.updated": "Updated yt-dlp {from}\u00a0→\u00a0{to}",
  "repair.installed": "Token provider {version} installed",
  "repair.installedTool": "{tool} {version} installed",
  "repair.retrying": "Trying again",

  // шапка
  "media.live": "Live",
  // Одной строкой и на 360 px: «…the download may / fail.» — одно слово на второй строке
  "media.drm": "Some formats are DRM-protected and may fail.",

  // триммер
  "trim.whole": "Full length",
  "trim.selected": "{length} selected",
  "trim.reset": "Use the full length",
  "trim.start": "Start",
  "trim.end": "End",

  // группы
  "group.video": "Video",
  "group.audio": "Audio",
  "group.needOne": "At least one of video or audio is needed",
  "group.more": "Show {n} more",
  "group.less": "Show fewer",
  "quality.label": "Video quality",
  "bitrate.peak": "up to {rate}", // битрейт в строке видео, когда сайт дал только пиковый (HLS)
  "info.h264": "Opens in any editor and player.",
  "info.vp9": "Final Cut won't open VP9; DaVinci Resolve will.",
  "info.av1": "Final Cut won't open AV1; DaVinci Resolve will.",
  "info.hevc": "Opens in Final Cut and QuickTime.",
  "info.aac": "Opens in any editor and player.",
  "info.opus": "Final Cut won't open Opus.",
  "hint.upscaled": "YouTube's AI upscale — the detail is generated, not from the source",
  "hint.convert": "Downloads {codec}, then converts it to HEVC",
  "badge.drm": "DRM-protected — this format didn't download",
  "audio.channels51": "5.1",
  "audio.channels71": "7.1",
  "audio.channels": "{n} ch",
  "audio.original": "original",
  // Дорожка без языка рядом с названными
  "audio.languageUnknown": "Unknown language",
  "best.available": "Best available",
  "best.available.hint": "The site offers a single file",

  // опции
  "opt.subtitles": "Subtitles",
  "opt.subtitlesAuto": "{name} (auto)",
  "opt.subtitlesClear": "Remove subtitles",
  // Первый пункт списка субтитров: по умолчанию их нет
  // Только звук: субтитры встраиваются в видео
  "opt.subtitlesNeedVideo": "Only with video",
  // Вырезать вставки из отрезка — до smart-cut нельзя (метки и субтитры отрезку — можно)
  "opt.wholeOnly": "Only without trimming",
  "opt.sponsorRemove": "Cut out sponsor segments",
  "opt.sponsorMark": "Mark sponsor segments as chapters",

  // куда сохранить
  "save.change": "Choose folder",

  // кнопка и подвал
  "dl.button": "Download",
  "footer.upToDate": "Up to date",
  "footer.checking": "Checking for updates…",
  "footer.updating": "Updating · {percent}",
  "footer.verifying": "Verifying…",
  // Версия уже слева («yt-dlp 2026.08.19 · Updated»): «Updated to 2026.08.19» повторяло её в одной строке
  "footer.updated": "Updated",
  "footer.offline": "Couldn't check for updates",
  "footer.failed": "Couldn't update yt-dlp", // отказ не сети
  "footer.failedUpdate": "Couldn't update", // компонент: имя уже слева
  "footer.nightly": "nightly",

  // установка инструмента
  "tool.installing": "Installing {tool}…",
  "tool.installingProgress": "Installing {tool} · {progress}",
  "tool.verifying": "Verifying {tool}…",

  // прогресс
  "progress.of": "{done} / {total}", // косая вместо «of»
  "progress.speed": "{speed}/s",
  "progress.left": "{time} left",
  "progress.cancel": "Cancel",
  "progress.cancelled": "Download cancelled",

  // готово
  "done.saved": "Saved",
  "done.reveal.mac": "Show in Finder",
  "done.reveal.win": "Show in Explorer",
  "done.open": "Open",
  "done.new": "Download another",
  "note.subsMissing": "Subtitles in this language weren't available",
  "note.subsUnsupported": "Subtitles can't be embedded in a .{ext} file",
  "note.sponsorUnavailable": "SponsorBlock didn't answer — sponsor segments weren't marked",
  "note.sponsorUnavailableCut": "SponsorBlock didn't answer — sponsor segments weren't cut out",

  // настройка
  // Одна полоса на yt-dlp, ffmpeg и Deno, над ней подпись и общий размер. Не «First run»: экран
  // встаёт, когда своей копии какого-то из трёх нет
  "setup.title": "Setup",
  // Отказ — фраза под полосой и строка, что делать; «Нет связи» — общая p.network. {retry} — ссылка «try again»
  "setup.failed": "Couldn't install {tool}",
  "setup.line.offline": "Check your internet connection and {retry}.",
  // Не ответил сервер загрузки FairSave, а не сеть: yt-dlp с GitHub при этом качается
  "setup.line.network": "The download server isn't answering — wait a bit and {retry}.",
  "setup.line.disk": "Free up disk space and {retry}.",
  // Не «подписи»: так же отвечают сумма, размер, распаковка и тег, не совпавший с бинарником
  "setup.line.verification": "The downloaded file failed verification — {retry}.",
  "setup.line.blocked": "The downloaded file doesn't start on this computer — {retry}.",
  "setup.retryInline": "try again",
  // Ссылка одна, без фразы: причина — только в техническом тексте
  "setup.retry": "Try again",

  // отказы
  "p.not_found.h": "Not found",
  // Красная ошибка поля
  "p.invalid_url.h": "That isn't a link",
  // id видео YouTube короче 11 знаков или нет v=. Сам YouTube пишет «This video isn't available
  // anymore» — неправда: видео есть, у ссылки нет конца
  "p.truncated_url.h": "The link is cut off",
  "p.http_error.h5xx": "The site is having trouble (error {status})",
  "p.http_error.h4xx": "The site refused access (error {status})",
  "p.private.h": "The author made this private",
  "p.members_only.h": "For channel members only",
  // Возрастной гейт бывает не только у YouTube (niconico)
  "p.age_restricted.h": "Age-restricted: signing in isn't supported yet",
  "p.geo_blocked.h": "Not available in your country",
  "p.login_required.h": "Needs signing in, which isn't supported yet",
  "p.captcha.h": "{site} asks for a captcha",
  "p.rate_limited.h": "{site} is limiting requests",
  "p.bot_check.h": "YouTube took this for a bot",
  "p.sabr_only.h": "YouTube isn't giving direct links",
  "p.po_token_required.h": "YouTube limits quality without a token",
  // Провайдер токенов движок ставит сам; сюда доходит, только если не помогло
  "p.pot.hFailed": "YouTube needs a token, and the token provider didn't start",
  "p.pot.hInstalled": "YouTube refused even with the token provider",
  "p.drm.h": "DRM-protected",
  // DRM только у части форматов (MediaInfo.has_drm): выбрать другой — и «Скачать» снова
  "p.drm.hFormat": "This format is DRM-protected — choose another",
  // После отказа выбор уже ушёл на следующую годную строку — называем её
  "p.drm.hFormatSelected": "This format is DRM-protected — {format} is selected instead",
  "p.live_not_started.h": "The stream hasn't started",
  // YouTube: «This live stream recording is not available.»
  "p.live_no_recording.h": "The stream has ended without a recording",
  "p.network.h": "No connection",
  "p.site_not_found.h": "Site not found",
  "p.unsupported_site.h": "Not supported",
  "p.extractor_outdated.h": "{site} changed something",
  // На ночной сборке новее ждать неоткуда
  "p.extractor_outdated.hNightly": "{site} changed something, and there's no fix yet",
  // Обновление само не удалось: свежий yt-dlp не пробовали — «у вас последняя» было бы неправдой
  "p.extractor_outdated.hUpdateFailed": "{site} changed something, and yt-dlp couldn't update",
  "p.no_disk_space.h": "Not enough disk space",
  // Временная папка задания — на системном диске: другая папка сохранения не поможет
  "p.no_disk_space.hSystem": "Not enough space on the system disk",
  // Исключение Python в теле — жаргон; оно первым стоит в журнале
  "p.unrecognized.h": "yt-dlp stopped with an unknown error",
  "p.playlist.h": "This is a playlist — paste a link to one item",
  // Канал или его вкладка
  "p.channel.h": "This is a channel — paste a link to one item",
  // Свой инструмент пропадал посреди работы, и окно показывало «Настройку»: отказ виден, когда он уже встал
  "p.missing_tool.h": "{tool} is installed now",
  "p.format_unavailable.h": "This format is no longer offered",
  // Окно знает свою систему: «macOS or Windows» читалось отпиской
  "p.folder_not_writable.h": "The system didn't allow saving to this folder",
  "p.folder_not_writable.hMac": "macOS didn't allow saving to this folder",
  "p.folder_not_writable.hWin": "Windows didn't allow saving to this folder",
  "p.timeout.h": "The site isn't answering",
  "p.subtitles_failed.h": "Couldn't download the subtitles",
  "p.clip_empty.h": "The clip came out empty",
  "p.conversion_failed.h": "Couldn't convert to HEVC",
  // Код 0 и ни одного формата (прямая ссылка не на медиа), пустой плейлист
  "p.no_formats.h": "Nothing to download at this link",
  // Папки сохранения нет (диск отключён) — не запрет системы
  "p.folder_missing.h": "This folder isn't there anymore",
  // Не «yt-dlp остановился»: он мог и не запуститься
  "p.local_error.h": "Something went wrong on this computer",
  // Сайт по адресу, когда имени нет (ссылка не разобрана)
  "site.generic": "The site",

  // действия
  "action.retry": "Try again",
  "action.retryIn": "In {time}",
  "action.nightly": "Try the nightly build",
  "action.checkAgain": "Check again",
  "action.chooseFolder": "Choose another folder",
  // Полон диск папки: другая папка на нём не поможет
  "action.chooseDisk": "Choose another disk",
  "action.reload": "Read the link again",
  "action.noSubs": "Download without subtitles",
  // Сворачиваемый вывод yt-dlp под отказом
  "details.show": "Error log",
  "details.copy": "Copy",
  "details.copied": "Copied",
  "report.problem": "Report a problem",

  // настройки
  "settings.title": "Settings",
  "settings.back": "Back",
  "coffee.title": "Buy me a coffee",
  "settings.preset": "Default choice",
  "preset.max": "Best quality",
  // Подсказка называет пользу, ради которой она есть (copy.md): «откроется в любом редакторе»
  // Не «up to 1080p»: пресет берёт самый высокий H.264 — у Vimeo это 2160p
  "preset.small": "Small file",
  "preset.last": "Last choice",
  "settings.mkv": "Convert .webm to .mkv for editors",
  "settings.mkv.hint": "Lossless, takes a fraction of a second. DaVinci Resolve doesn't open .webm.",
  "settings.sponsor.mark": "Mark as chapters",
  "settings.sponsor.remove": "Cut out",
  "settings.sponsor.remove.hint": "For watching: cuts at keyframes, not for editing.",
  // Выключатель запроса к SponsorBlock при чтении ссылки: что уходит наружу
  "settings.sponsor.lookup": "Look up sponsor segments",
  "settings.sponsor.lookup.hint":
    "Asks SponsorBlock about each YouTube link by a short hash, not the link itself. SponsorBlock sees your IP address.",
  "settings.checkUpdates": "Check for updates",
  // Итог проверки справа в строке «Проверить обновления»: отказ сети или сборки
  "settings.check.failed": "Couldn't check",
  "settings.language": "Language",
  "update.auto": "Update the app automatically",
  "update.auto.hint": "New versions download in the background and install when you quit.",
  "update.available": "Version {version} is available",
  "update.install": "Install",
  // Отсюда не установить (образ диска): открывает страницу выпуска
  "update.download": "Download",
  "update.downloading": "Downloading version {version} · {percent}",
  "update.ready": "Version {version} will install when you quit",
  "update.restart": "Restart",
  "update.failed": "Couldn't download version {version}",
  "settings.about": "About and licenses",

  // о программе и лицензии
  // Фраза — дословно из ffmpeg.org/legal.html; {license}: LGPLv2.1 (macOS) или LGPLv3 (BtbN)
  "about.ffmpeg": "This software uses libraries from the FFmpeg project under the {license}.",
  "about.app": "FairSave {version}",
  "about.source": "Source code",
  "about.licenses": "Licenses",
  "about.libraries": "Libraries in this app",
  "about.loading": "Reading the license texts…",
  "about.failed": "Couldn't read the license texts",
  // Вид документа под именем библиотеки (имена строк — от бэкенда, по-английски)
  "about.note.license": "License",
  // Windows (BtbN): библиотеки сборки без своих текстов — где сборка их перечисляет
  "about.otherLibraries": "Other libraries in this build",
  "about.otherLibraries.note": "Listed in the BtbN build recipe, each with its source",
  "about.note.licenseNotes": "License notes",
  "about.note.buildNotice": "Build notice and source offer",
  "about.note.patentGrant": "Patent grant",
  "about.note.bundled": "Licenses of the bundled components",

  // единицы
  "unit.B": "B",
  "unit.KB": "KB",
  "unit.MB": "MB",
  "unit.GB": "GB",
  "unit.TB": "TB",
  "unit.kbps": "kb/s",
  "unit.Mbps": "Mb/s",
} as const;

export type MessageKey = keyof typeof en;

/**
 * Строки с числом: формы выбираются по Intl.PluralRules (copy.md). У английского
 * две формы, у русского — one/few/many (+ other для дробей). Ключи формы — LDML.
 */
export const enPlural = {
  // «Лучшее доступное», когда файлов несколько (source_count > 1)
  "best.available.hintMany": {
    one: "The site offers {n} file — the best one is downloaded",
    other: "The site offers {n} files — the best one is downloaded",
  },
} as const;

export type PluralKey = keyof typeof enPlural;
export type PluralForms = Partial<Record<Intl.LDMLPluralRule, string>> & { other: string };
