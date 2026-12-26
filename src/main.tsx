// Точка входа: бэкенд (Tauri или браузерный мок), настройки, провайдеры темы, языка и платформы.
// На dev-сервере вне Tauri — мок на настоящих данных (lib/fixtures); параметры адреса:
//   ?state=<экран>         заморозить экран (имена — SEED_NAMES в lib/mock.ts)
//   ?state=first-run       живой мок первого запуска (скачивание yt-dlp)
//   ?scheme=light|dark     тема (иначе — как в системе)
//   ?lang=en|ru            язык (иначе — из настроек / системы)
//   ?os=mac|windows        платформа: подписи клавиш, единицы, пути, заголовок
//   ?clip=<текст>          буфер обмена мока (без параметра — ссылка BBB, пусто — буфер пуст)
//   ?scroll=end            прокрутить содержимое до конца (опции под формой)
//   ?frame=400x680         рамка окна: headless Chrome не делает окно уже 500 px
import "@mantine/core/styles.css";
import "./styles.css";
import { MantineProvider } from "@mantine/core";
import { StrictMode, useEffect } from "react";
import { createRoot } from "react-dom/client";
import App, { type InitialSheet } from "./App";
import { CrashGuard } from "./components/CrashGuard";
import { createTauriBackend, installBackend, api, isTauri } from "./lib/api";
import { watchCsp } from "./lib/cspWatch";
import { type Os, PlatformContext, detectOs, parseOs, platformFor } from "./lib/platform";
import { type Settings, initSettings, useSettings } from "./lib/settings";
import { hidePageMenu } from "./lib/windowInput";
import { type Store, createStore } from "./state/store";
import { I18nProvider } from "./i18n";
import { cssVariablesResolver, theme, typeScaleCss } from "./theme";

// Отладочный прогон: нарушения CSP копим до первого <style> — заблокированный стиль молчит
// (lib/cspWatch.ts); в релизе __FAIRSAVE_E2E__ = false, и вызов выпадает из сборки
if (__FAIRSAVE_E2E__) watchCsp();

document.addEventListener("contextmenu", hidePageMenu);

interface Boot {
  store: Store;
  os: Os;
  /** Дальше — только мок: тема, открытый лист настроек */
  mock?: { scheme: "light" | "dark" | null; sheet: InitialSheet | null };
}

function Root({ store, os, mock }: Boot) {
  const lang = useSettings().language;
  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);
  return (
    <MantineProvider
      theme={theme}
      cssVariablesResolver={cssVariablesResolver}
      defaultColorScheme="auto"
      forceColorScheme={mock?.scheme ?? undefined}
    >
      <PlatformContext.Provider value={platformFor(os)}>
        <I18nProvider lang={lang}>
          <CrashGuard onCrash={store.actions.crashed}>
            <App store={store} sheet={mock?.sheet} mock={!!mock} />
          </CrashGuard>
        </I18nProvider>
      </PlatformContext.Provider>
    </MantineProvider>
  );
}

/**
 * Рамка окна (?frame=): body с размером окна и transform — position: fixed (Drawer, подсказки)
 * считается от него, а не от 500-пиксельного вьюпорта headless Chrome.
 */
function applyFrame(spec: string | null) {
  const m = spec?.match(/^(\d{3,4})x(\d{3,4})$/);
  if (!m) return;
  addStyle(`html{width:${m[1]}px;height:${m[2]}px;overflow:hidden}
body{width:${m[1]}px;height:${m[2]}px;transform:translateZ(0);overflow:hidden}`);
}

function addStyle(css: string) {
  const style = document.createElement("style");
  style.textContent = css;
  document.head.append(style);
}

/**
 * Кегли системы (typeScaleCss) и html[data-os] — до первого кадра: fitTitle меряет текст
 * в layout-эффектах, и мерка кеглем macOS на Windows обрезала бы неверно.
 */
function applyOs(os: Os) {
  document.documentElement.dataset.os = os;
  addStyle(typeScaleCss());
}

async function boot(): Promise<Boot> {
  // Мок — только на dev-сервере: в релизной сборке этой ветки нет, и кусок мока не собирается
  if (import.meta.env.DEV && !isTauri()) return mockBoot();
  const os = detectOs(navigator.userAgent);
  applyOs(os);
  installBackend(createTauriBackend());
  await initSettings(api().settings);
  const store = createStore(api());
  // Отладочный прогон (отладочная сборка): в релизе __FAIRSAVE_E2E__ = false (vite.config.ts), и
  // импорт вместе с модулем выпадает из сборки
  if (__FAIRSAVE_E2E__) void import("./lib/e2e").then((m) => m.runE2E(store));
  return { store, os };
}

async function mockBoot(): Promise<Boot> {
  const params = new URLSearchParams(window.location.search);
  applyFrame(params.get("frame"));
  const mock = await import("./lib/mock");
  // Без ?os= — Windows на Windows, иначе Mac
  const os = parseOs(params.get("os")) ?? (detectOs(navigator.userAgent) === "windows" ? "windows" : "mac");
  applyOs(os);
  // Мок Windows — шрифт с ширинами Segoe UI (lib/mockFonts.ts)
  if (os === "windows") await (await import("./lib/mockFonts")).loadWindowsMockFont();
  const name = params.get("state");
  installBackend(mock.createMockBackend({ os, firstRun: name === "first-run", clipboard: params.get("clip") }));

  const seed = name && name !== "first-run" ? mock.seedState(name, os) : null;
  if (name && name !== "first-run" && !seed) {
    console.warn(`FairSave mock: неизвестное состояние «${name}». Есть: ${mock.SEED_NAMES.join(", ")}`);
  }
  // Застывший мок — без CSS-переходов: headless Chrome снимает первый кадр перехода
  if (seed) addStyle("*,*::before,*::after{transition:none!important}");
  const overrides: Partial<Settings> = { ...seed?.settings };
  const lang = params.get("lang");
  if (lang === "en" || lang === "ru") overrides.language = lang;
  await initSettings(api().settings, overrides);
  if (params.get("scroll") === "end") setTimeout(scrollToEnd, 300);
  const scheme = params.get("scheme");
  return {
    store: createStore(api(), seed?.state),
    os,
    mock: { scheme: scheme === "light" || scheme === "dark" ? scheme : null, sheet: seed?.sheet ?? null },
  };
}

function scrollToEnd() {
  const main = document.querySelector("main");
  main?.scrollTo({ top: 1e6 });
  // scroll браузер шлёт только со следующим кадром — шлём сразу, чтобы черта прокрутки встала в том же кадре
  main?.dispatchEvent(new Event("scroll"));
}

void boot().then((b) => {
  b.store.start();
  createRoot(document.getElementById("root") as HTMLElement).render(
    <StrictMode>
      <Root {...b} />
    </StrictMode>,
  );
});
