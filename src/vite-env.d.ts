/// <reference types="vite/client" />

/**
 * Отладочный прогон окна (lib/e2e.ts) включён: dev-сервер или `tauri build --debug`.
 * Подставляется литералом в vite.config.ts, чтобы релиз выбрасывал модуль целиком.
 */
declare const __FAIRSAVE_E2E__: boolean;

/** Лицензии самого приложения и библиотек внутри него: scripts/licenses.mjs */
declare module "virtual:licenses" {
  const bundled: import("../scripts/licenses.mjs").BundledLicenses;
  export default bundled;
}
