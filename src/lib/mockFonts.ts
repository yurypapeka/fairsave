// Шрифт для снимков Windows в браузерном моке (?os=windows): headless Chrome на macOS не
// знает Segoe UI. Selawik — открытый шрифт Microsoft (OFL 1.1, fixtures/selawik/OFL.txt)
// с метриками Segoe UI: те же ширины латиницы. Версия 1.01 без кириллицы: русский текст
// падает на следующий шрифт стека (SF, он шире), так что проверка обрезки идёт с запасом.
// Только для мока на dev-сервере: main.tsx грузит модуль под import.meta.env.DEV.
import regular from "./fixtures/selawik/selawk.woff2?url";
import semibold from "./fixtures/selawik/selawksb.woff2?url";
import bold from "./fixtures/selawik/selawkb.woff2?url";
import { fonts } from "../theme";

/** Многоточие (U+2026) у Selawik 1.01 в woff2 рисуется одной точкой — берём его у следующего шрифта стека. */
const RANGE = "U+0000-2025, U+2027-FFFF";

export async function loadWindowsMockFont(): Promise<void> {
  const faces = [
    new FontFace("Selawik", `url(${regular})`, { weight: "400", unicodeRange: RANGE }),
    new FontFace("Selawik", `url(${semibold})`, { weight: "600", unicodeRange: RANGE }),
    new FontFace("Selawik", `url(${bold})`, { weight: "700", unicodeRange: RANGE }),
  ];
  try {
    for (const face of await Promise.all(faces.map((f) => f.load()))) document.fonts.add(face);
  } catch {
    // Шрифт не загрузился — снимки останутся в SF
    return;
  }
  // Стек Windows без -apple-system: латиница — Selawik, остальное — дальше по стеку
  const stack = `"Selawik", ${fonts.sans.replace("-apple-system, BlinkMacSystemFont, ", "")}`;
  const style = document.createElement("style");
  style.textContent = `html[data-os="windows"]{--mantine-font-family:${stack};--mantine-font-family-headings:${stack};}`;
  document.head.appendChild(style);
}
