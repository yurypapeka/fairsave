/// <reference types="vite/client" />

/**
 * Отладочный прогон окна (lib/e2e.ts) включён: dev-сервер или `tauri build --debug`.
 * Подставляется литералом в vite.config.ts, чтобы релиз выбрасывал модуль целиком.
 */
declare const __FAIRSAVE_E2E__: boolean;
