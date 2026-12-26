// Страж вставленного текста. yt-dlp принимает почти что угодно: любое слово из 11 символов
// он считает id на YouTube («helloworld1»), «ytsearch:…» — поиском, file:// — локальным
// файлом. Пропускаем только http(s) с хостом, в котором есть точка; остальное — invalid_url
// без вызова бэкенда.

const URL_IN_TEXT = /https?:\/\/[^\s<>"'`]+/i;
// «youtube.com/watch?v=…», «www.youtube.com/…», «m.youtube.com/…» — без схемы
const BARE_HOST = /^(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z]{2,}(?::\d+)?(?:[/?#]\S*)?$/i;
// Хвост, который прилипает к ссылке из текста: «(см. https://youtu.be/x).»
const TRAILING_PUNCT = ")]}>.,;:!?»”’'\"";

function trimPunct(text: string): string {
  let end = text.length;
  while (end > 0 && TRAILING_PUNCT.includes(text[end - 1])) end -= 1;
  return text.slice(0, end);
}

/** Нормализованная ссылка или null, если это не ссылка на страницу. */
export function normalizeUrl(text: string): string | null {
  const trimmed = text.trim();
  if (!trimmed) return null;

  let candidate: string;
  const inText = trimmed.match(URL_IN_TEXT);
  if (inText) {
    candidate = inText[0];
    if (candidate !== trimmed) candidate = trimPunct(candidate);
  } else if (!/\s/.test(trimmed) && BARE_HOST.test(trimmed)) {
    candidate = "https://" + trimmed;
  } else {
    return null;
  }

  let url: URL;
  try {
    url = new URL(candidate);
  } catch {
    return null;
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") return null;
  const host = url.hostname;
  if (!host.includes(".") || host.startsWith(".") || host.endsWith(".")) return null;
  return url.toString();
}

/** Текст из перетаскивания: сначала text/uri-list (без строк-комментариев), потом text/plain. */
export function textFromDrop(data: DataTransfer | null): string {
  if (!data) return "";
  const uriList = data.getData("text/uri-list");
  if (uriList) {
    const first = uriList
      .split(/\r?\n/)
      .map((l) => l.trim())
      .find((l) => l && !l.startsWith("#"));
    if (first) return first;
  }
  return data.getData("text/plain") || "";
}

/**
 * Имя сайта для текста отказа: «YouTube» для его адресов, иначе хост без «www.».
 * Отказы вроде 429 или «извлекатель отстал» бывают у любого сайта. null — адрес не разобран.
 */
export function siteName(url: string | null | undefined): string | null {
  if (!url) return null;
  let host: string;
  try {
    host = new URL(url).hostname.toLowerCase();
  } catch {
    return null;
  }
  if (/(^|\.)(youtube\.com|youtu\.be|youtube-nocookie\.com)$/.test(host)) return "YouTube";
  return host.replace(/^www\./, "") || null;
}

/**
 * Ссылка в поле, пока оно не в фокусе: без схемы и «www.», как адресная строка Safari —
 * «youtube.com/watch?v=aqz-KE-bpKQ»: «https://www.» съедало ~85 px из 280. В фокусе и
 * при копировании — полный адрес (UrlBar).
 */
export function displayUrl(url: string): string {
  return url
    .replace(/^https?:\/\//i, "")
    .replace(/^www\./i, "")
    .replace(/^([^/?#]+)\/$/, "$1");
}

/**
 * Хост для favicon шапки: адрес сайта без «www.», ничего не выдумывая. Два последних
 * ярлыка дали бы «bbc.co.uk» → «co.uk», а «192.168.1.20:8096» → «1.20:8096», который
 * WebKit читает как 1.0.0.20, — запрос ушёл бы на чужой публичный адрес. Адрес-литерал
 * (IPv4, IPv6) и хост с портом — сервер в сети человека: null, в шапке общий значок.
 */
export function faviconHost(domain: string | null | undefined): string | null {
  if (!domain) return null;
  const host = domain
    .trim()
    .toLowerCase()
    .replace(/^www\./, "");
  // Порт, IPv6 («:»), учётные данные, путь — не просто имя сайта
  if (!host || /[:@/\\[\]]/.test(host)) return null;
  // Только буквы, цифры, дефисы и точки (IDN приходит punycode), точка внутри
  if (!/^[a-z0-9-]+(\.[a-z0-9-]+)+$/.test(host)) return null;
  // Последний ярлык — число: URL-парсер (WHATWG «ends in a number») читает такой хост
  // как IPv4 в любой записи — «1.20», «0x7f.1». Настоящих числовых TLD не бывает.
  const last = host.slice(host.lastIndexOf(".") + 1);
  if (/^[0-9]+$/.test(last) || /^0x[0-9a-f]*$/.test(last)) return null;
  return host;
}
