import type { MessageKey, PluralForms, PluralKey } from "./en";

// Record<MessageKey, string>: забытый перевод — ошибка сборки, а не английская
// строка посреди русского окна.
export const ru: Record<MessageKey, string> = {
  // URL
  "url.placeholder": "Вставьте или перетащите ссылку",
  "url.moreSites": "и более тысячи других сайтов",
  "url.paste": "Вставить",
  "url.clear": "Очистить",
  "url.busy": "Сначала дождитесь конца загрузки или отмените её",
  "url.clipboardEmpty": "В буфере обмена нет ссылки",
  "url.dropNoLink": "В перетащенном нет ссылки",

  // чтение ссылки
  "probe.slow": "Всё ещё читаю — некоторые сайты отвечают долго",
  "repair.update_extractor": "{site} изменился — обновляю yt-dlp…",
  "repair.update_extractorProgress": "{site} изменился — обновляю yt-dlp · {percent}",
  "repair.install_po_token": "Ставлю провайдер токенов (≈150 МБ, один раз)…",
  "repair.updated": "yt-dlp обновлён: {from}\u00a0→\u00a0{to}",
  "repair.installed": "Провайдер токенов {version} установлен",
  "repair.installedTool": "{tool} {version} установлен",
  "repair.retrying": "Пробую ещё раз",

  // шапка
  "media.live": "Эфир",
  // Одной строкой и на 360 px: «…скачивание может / не получиться.» переносилось
  "media.drm": "Часть форматов защищена DRM — может не скачаться.",

  // триммер
  "trim.whole": "Целиком",
  "trim.selected": "Выбрано {length}",
  "trim.reset": "Взять целиком",
  "trim.start": "Начало",
  "trim.end": "Конец",

  // группы
  "group.video": "Видео",
  "group.audio": "Звук",
  "group.needOne": "Нужно хотя бы что-то одно: видео или звук",
  "group.more": "Показать ещё {n}",
  "group.less": "Свернуть",
  "quality.label": "Качество видео",
  "bitrate.peak": "до {rate}",
  "info.h264": "Откроется в любом редакторе и плеере.",
  "info.vp9": "Final Cut не откроет VP9, DaVinci Resolve — откроет.",
  "info.av1": "Final Cut не откроет AV1, DaVinci Resolve — откроет.",
  "info.hevc": "Откроется в Final Cut и QuickTime.",
  "info.aac": "Откроется в любом редакторе и плеере.",
  "info.opus": "Final Cut не откроет Opus.",
  "hint.upscaled": "AI-апскейл YouTube — детали дорисованы, а не взяты из исходника",
  "hint.convert": "Скачается {codec} и перекодируется в HEVC",
  "badge.drm": "Защищён DRM — этот формат не скачался",
  "audio.channels51": "5.1",
  "audio.channels71": "7.1",
  "audio.channels": "{n} кан.",
  "audio.original": "оригинал",
  "audio.languageUnknown": "Язык не указан",
  "best.available": "Лучшее доступное",
  "best.available.hint": "Сайт отдаёт один файл",

  // опции
  "opt.subtitles": "Субтитры",
  "opt.subtitlesAuto": "{name} (авто)",
  "opt.subtitlesClear": "Убрать субтитры",
  "opt.subtitlesNeedVideo": "Только с видео",
  "opt.wholeOnly": "Только без обрезки",
  "opt.sponsorRemove": "Вырезать спонсорские вставки",
  "opt.sponsorMark": "Отметить спонсорские вставки главами",

  // куда сохранить
  "save.change": "Выбрать папку",

  // кнопка и подвал
  "dl.button": "Скачать",
  "footer.upToDate": "Актуальная версия",
  "footer.checking": "Проверяю обновления…",
  "footer.updating": "Обновляю · {percent}",
  // Подпись к этому моменту уже сверена (до загрузки): здесь — суммы, распаковка и пробный запуск
  "footer.verifying": "Проверяю…",
  "footer.updated": "Обновлено",
  "footer.offline": "Не удалось проверить обновления",
  "footer.failed": "Не удалось обновить yt-dlp",
  "footer.failedUpdate": "Не удалось обновить",
  "footer.nightly": "ночная",

  // установка инструмента
  "tool.installing": "Ставлю {tool}…",
  "tool.installingProgress": "Ставлю {tool} · {progress}",
  "tool.verifying": "Проверяю {tool}…",

  // прогресс
  "progress.of": "{done} / {total}",
  "progress.speed": "{speed}/с",
  "progress.left": "осталось {time}",
  "progress.cancel": "Отменить",
  "progress.cancelled": "Загрузка отменена",

  // готово
  "done.saved": "Сохранено",
  "done.reveal.mac": "Показать в Finder",
  "done.reveal.win": "Показать в проводнике",
  "done.open": "Открыть",
  "done.new": "Скачать ещё",
  "note.subsMissing": "Субтитров на этом языке не оказалось",
  "note.subsUnsupported": "В файл .{ext} субтитры не встроить",
  "note.sponsorUnavailable": "SponsorBlock не ответил — вставки не отмечены",
  "note.sponsorUnavailableCut": "SponsorBlock не ответил — вставки не вырезаны",

  // настройка
  "setup.title": "Настройка",
  "setup.failed": "Не удалось установить {tool}",
  "setup.line.offline": "Проверьте подключение к интернету и {retry}.",
  "setup.line.network": "Сервер загрузки не отвечает — подождите и {retry}.",
  "setup.line.disk": "Освободите место на диске и {retry}.",
  "setup.line.verification": "Скачанный файл не прошёл проверку — {retry}.",
  "setup.line.blocked": "Скачанный файл не запускается на этом компьютере — {retry}.",
  "setup.retryInline": "повторите попытку",
  "setup.retry": "Повторить попытку",

  // отказы
  "p.not_found.h": "Не найдено",
  "p.invalid_url.h": "Это не ссылка",
  "p.truncated_url.h": "Ссылка обрезана",
  "p.http_error.h5xx": "У сайта сбой (ошибка {status})",
  "p.http_error.h4xx": "Сайт отказал в доступе (ошибка {status})",
  "p.private.h": "Автор закрыл доступ",
  "p.members_only.h": "Только для участников канала",
  "p.age_restricted.h": "Возрастное ограничение: вход пока не поддерживается",
  "p.geo_blocked.h": "Недоступно в вашей стране",
  "p.login_required.h": "Нужен вход в аккаунт, а он пока не поддерживается",
  "p.captcha.h": "{site} просит пройти проверку",
  "p.rate_limited.h": "{site} ограничил частоту запросов",
  "p.bot_check.h": "YouTube принял запрос за бота",
  "p.sabr_only.h": "YouTube не отдаёт прямые ссылки",
  "p.po_token_required.h": "Без токена YouTube режет качество",
  "p.pot.hFailed": "YouTube нужен токен, а провайдер токенов не запустился",
  "p.pot.hInstalled": "YouTube отказал даже с провайдером токенов",
  "p.drm.h": "Защищено DRM",
  "p.drm.hFormat": "Этот формат защищён DRM — выберите другой",
  "p.drm.hFormatSelected": "Этот формат защищён DRM — выбран {format}",
  "p.live_not_started.h": "Эфир ещё не начался",
  "p.live_no_recording.h": "Эфир закончился без записи",
  "p.network.h": "Нет связи",
  "p.site_not_found.h": "Сайт не найден",
  "p.unsupported_site.h": "Не поддерживается",
  "p.extractor_outdated.h": "{site} что-то поменял",
  "p.extractor_outdated.hNightly": "{site} что-то поменял, а исправления пока нет",
  "p.extractor_outdated.hUpdateFailed": "{site} что-то поменял, а yt-dlp не обновился",
  "p.no_disk_space.h": "На диске не хватает места",
  "p.no_disk_space.hSystem": "На системном диске не хватает места",
  "p.unrecognized.h": "yt-dlp остановился с неизвестной ошибкой",
  // Неразрывные дефис и пробел: на 360 px «одно» оставалось на второй строке одно
  "p.playlist.h": "Это плейлист — вставьте ссылку на что\u2011то\u00a0одно",
  "p.channel.h": "Это канал — вставьте ссылку на что\u2011то\u00a0одно",
  "p.missing_tool.h": "{tool} уже установлен",
  "p.format_unavailable.h": "Этот формат больше не отдаётся",
  "p.folder_not_writable.h": "Система не разрешила сохранить в эту папку",
  "p.folder_not_writable.hMac": "macOS не разрешила сохранить в эту папку",
  "p.folder_not_writable.hWin": "Windows не разрешила сохранить в эту папку",
  "p.timeout.h": "Сайт не отвечает",
  "p.subtitles_failed.h": "Не удалось скачать субтитры",
  "p.clip_empty.h": "Отрезок вышел пустым",
  "p.conversion_failed.h": "Не удалось перекодировать в HEVC",
  "p.no_formats.h": "По этой ссылке нечего скачать",
  "p.folder_missing.h": "Этой папки больше нет",
  "p.local_error.h": "Сбой на этом компьютере",
  "site.generic": "Сайт",

  // действия
  "action.retry": "Повторить",
  "action.retryIn": "Через {time}",
  "action.nightly": "Попробовать ночную сборку",
  "action.checkAgain": "Проверить ещё раз",
  "action.chooseFolder": "Выбрать другую папку",
  "action.chooseDisk": "Выбрать другой диск",
  "action.reload": "Прочитать ссылку заново",
  "action.noSubs": "Скачать без субтитров",
  "details.show": "Журнал ошибок",
  "details.copy": "Скопировать",
  "details.copied": "Скопировано",
  "report.problem": "Сообщить о проблеме",

  // настройки
  "settings.title": "Настройки",
  "settings.back": "Назад",
  "coffee.title": "Угостить кофе",
  "settings.preset": "Что выбирать по умолчанию",
  "preset.max": "Лучшее качество",
  "preset.small": "Небольшой файл",
  "preset.last": "Как в прошлый раз",
  "settings.mkv": "Менять .webm на .mkv для монтажа",
  "settings.mkv.hint": "Без потерь, за доли секунды. DaVinci Resolve не открывает .webm.",
  "settings.sponsor.mark": "Отмечать главами",
  "settings.sponsor.remove": "Вырезать",
  "settings.sponsor.remove.hint": "Для просмотра: режет по ключевым кадрам, не для монтажа.",
  "settings.sponsor.lookup": "Искать спонсорские вставки",
  "settings.sponsor.lookup.hint":
    "Спрашивает SponsorBlock о каждой ссылке YouTube по короткому хешу, а не по самой ссылке. Ваш IP-адрес SponsorBlock видит.",
  "settings.checkUpdates": "Проверить обновления",
  "settings.check.failed": "Не удалось проверить",
  "settings.language": "Язык",
  "update.auto": "Обновлять приложение автоматически",
  "update.auto.hint": "Новая версия скачивается в фоне и устанавливается при выходе.",
  "update.available": "Доступна версия {version}",
  "update.install": "Установить",
  "update.download": "Скачать",
  "update.downloading": "Скачиваю версию {version} · {percent}",
  "update.ready": "Версия {version} установится при выходе",
  "update.restart": "Перезапустить",
  "update.failed": "Не удалось скачать версию {version}",
  "settings.about": "О программе и лицензии",

  // о программе и лицензии
  "about.ffmpeg": "Это приложение использует библиотеки проекта FFmpeg под лицензией {license}.",
  "about.app": "FairSave {version}",
  "about.source": "Исходный код",
  "about.licenses": "Лицензии",
  "about.libraries": "Библиотеки приложения",
  "about.loading": "Читаю тексты лицензий…",
  "about.failed": "Не удалось прочитать тексты лицензий",
  "about.note.license": "Лицензия",
  "about.otherLibraries": "Другие библиотеки этой сборки",
  "about.otherLibraries.note": "Перечислены в рецепте сборки BtbN — у каждой ссылка на исходники",
  "about.note.licenseNotes": "Примечания к лицензии",
  "about.note.buildNotice": "Сведения о сборке и исходниках",
  "about.note.patentGrant": "Патентный грант",
  "about.note.bundled": "Лицензии компонентов сборки",

  // единицы
  "unit.B": "Б",
  "unit.KB": "КБ",
  "unit.MB": "МБ",
  "unit.GB": "ГБ",
  "unit.TB": "ТБ",
  "unit.kbps": "кбит/с",
  "unit.Mbps": "Мбит/с",
};

// «1 файл», «2 файла», «5 файлов», «21 файл» — Intl.PluralRules("ru") различает именно
// эти формы; форма выбирается правилом — одно место на все числа.
export const ruPlural: Record<PluralKey, PluralForms> = {
  // «21 файл», «2 файла», «5 файлов»
  "best.available.hintMany": {
    one: "Сайт отдаёт {n} файл — скачается лучший",
    few: "Сайт отдаёт {n} файла — скачается лучший",
    many: "Сайт отдаёт {n} файлов — скачается лучший",
    other: "Сайт отдаёт {n} файла — скачается лучший",
  },
};
