// Значок сайта в шапке ролика: тот, что объявляет сам сайт (siteicon.rs), а не /favicon.ico
// (у YouTube он 16×16 и на Retina мылится). Запрос уходит вместе с чтением ссылки
// (prefetchSiteIcon); один сайт — один запрос за запуск, дальше — кэш бэкенда на диске.
import { useEffect, useState } from "react";
import { api } from "./api";
import { faviconHost } from "./url";

const cache = new Map<string, Promise<string | null>>();

function request(host: string): Promise<string | null> {
  let p = cache.get(host);
  if (!p) {
    p = api()
      .siteIcon(host)
      .catch(() => null);
    cache.set(host, p);
  }
  return p;
}

/** С началом чтения ссылки: хост — из самой ссылки, до ответа yt-dlp. */
export function prefetchSiteIcon(url: string): void {
  try {
    const host = faviconHost(new URL(url).hostname);
    if (host) void request(host);
  } catch {
    // не ссылка — нечего спрашивать
  }
}

/** data: URL значка; null — у сайта его нет, undefined — ещё не ответил. */
export function useSiteIcon(domain: string | null): string | null | undefined {
  const host = faviconHost(domain);
  const [icon, setIcon] = useState<{ host: string | null; src: string | null } | null>(null);
  useEffect(() => {
    if (!host) return;
    let live = true;
    void request(host).then((src) => {
      if (live) setIcon({ host, src });
    });
    return () => {
      live = false;
    };
  }, [host]);
  if (!host) return null;
  return icon?.host === host ? icon.src : undefined;
}
