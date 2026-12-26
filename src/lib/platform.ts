import { createContext, useContext } from "react";

export type Os = "mac" | "windows" | "linux";

/** То, что зависит от системы: подписи клавиш, файловый менеджер, единицы. */
export interface Platform {
  os: Os;
  /** «⌘V» на Mac, «Ctrl+V» на Windows (так пишет сама Windows) — подпись для кнопки вставки */
  pasteKey: string;
  /**
   * Основание для размеров. Finder считает в 1000, проводник — в 1024
   * (и пишет «МБ»). Число в окне совпадает с тем, что человек увидит в системе.
   */
  unitBase: 1000 | 1024;
  /** Путь показываем с «~» только там, где так делает сама система */
  tildeHome: boolean;
  /** Своя полоса заголовка (macOS, titleBarStyle Overlay): кофе, шестерёнка и строка движка — в ней */
  ownTitleBar: boolean;
}

export function platformFor(os: Os): Platform {
  switch (os) {
    case "mac":
      return { os, pasteKey: "⌘V", unitBase: 1000, tildeHome: true, ownTitleBar: true };
    case "windows":
      return { os, pasteKey: "Ctrl+V", unitBase: 1024, tildeHome: false, ownTitleBar: false };
    case "linux":
      return { os, pasteKey: "Ctrl+V", unitBase: 1000, tildeHome: true, ownTitleBar: false };
  }
}

/** Система по строке агента: нужна до первого кадра (main.tsx, applyOs). */
export function detectOs(userAgent: string): Os {
  if (userAgent.includes("Macintosh")) return "mac";
  return userAgent.includes("Windows") ? "windows" : "linux";
}

/** ?os= мока */
export function parseOs(value: string | null): Os | null {
  return value === "mac" || value === "windows" || value === "linux" ? value : null;
}

export const PlatformContext = createContext<Platform>(platformFor("mac"));

export function usePlatform(): Platform {
  return useContext(PlatformContext);
}
