// Типизированные обёртки над командами бэкенда (lib.rs). Аргументы верхнего уровня — camelCase
// (Tauri переводит сам), вложенные поля — snake_case, как их пишет serde.
//
// Вне Tauri (обычный браузер, скриншоты) main.tsx ставит сюда mock.ts —
// тот же интерфейс, движимый настоящими фикстурами.
import { getVersion } from "@tauri-apps/api/app";
import { Channel as IpcChannel, invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { downloadDir, homeDir } from "@tauri-apps/api/path";
import { getCurrentWindow, ProgressBarStatus } from "@tauri-apps/api/window";
import { readText } from "@tauri-apps/plugin-clipboard-manager";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  ENGINE_STATUS_EVENT,
  MENU_EVENT,
  type MenuTarget,
  type Channel,
  type DownloadEvent,
  type DownloadRequest,
  type DownloadResponse,
  type EngineStatus,
  type LicenseInfo,
  type ProbeEvent,
  type ProbeResponse,
} from "./contract";
import type { Settings, SettingsStorage } from "./settings";

export interface Backend {
  engineStatus(): Promise<EngineStatus>;
  /** Подписка на engine://status. Подписываться ДО engineStatus(): события до listen теряются. */
  onEngineStatus(cb: (status: EngineStatus) => void): Promise<UnlistenFn>;
  /** Разовая проверка/обновление; канал не запоминается («Попробовать ночную сборку») */
  engineUpdate(channel?: Channel): Promise<EngineStatus>;
  /** Проверить манифест сейчас и поставить/обновить ffmpeg и Deno («Проверить сейчас», «Повторить») */
  toolsSync(): Promise<EngineStatus>;
  /** Есть ли новая версия приложения; скачивание ответа не держит */
  appUpdateCheck(): Promise<EngineStatus>;
  /** Тексты лицензий для листа «О программе и лицензии» */
  licenses(): Promise<LicenseInfo[]>;
  /** Значок сайта, объявленный им самим (siteicon.rs), data: URL; null — у сайта его нет */
  siteIcon(domain: string): Promise<string | null>;
  /** Версия FairSave; null — не узнали */
  appVersion(): Promise<string | null>;
  /** «macOS 27.2.0 aarch64» */
  systemVersion(): Promise<string>;
  probe(url: string, probeId: string, sponsorblock: boolean, onEvent: (e: ProbeEvent) => void): Promise<ProbeResponse>;
  download(req: DownloadRequest, onEvent: (e: DownloadEvent) => void): Promise<DownloadResponse>;
  pickFolder(defaultPath: string | null): Promise<string | null>;
  /** Текст из буфера; null — пусто, не текст или нет доступа (не отказывает) */
  readClipboard(): Promise<string | null>;
  downloadDir(): Promise<string>;
  homeDir(): Promise<string | null>;
  onMenu(cb: (target: MenuTarget) => void): Promise<UnlistenFn>;
  /** Язык меню и автообновление бэкенд берёт из сохранённого */
  settings: SettingsStorage;

  // Без ответа: об отказе сказать нечего, а о ходе скажет engine://status или ответ задания
  /** id задания или пробы */
  cancel(id: string): void;
  /** Скачать найденную версию приложения: установится при выходе */
  appUpdateInstall(): void;
  /** Выйти, установить и открыть снова */
  appUpdateRestart(): void;
  /** В браузере; куда можно — список сайтов в capabilities/default.json */
  openUrl(url: string): void;
  /** Открыть и показать в папке — только то, что скачал сам бэкенд */
  openFile(path: string): void;
  revealFile(path: string): void;
  /** Прогресс на значке в Dock и в панели задач; null — убрать */
  setDockProgress(percent: number | null): void;
}

/** Команда без ответа: отказ молчит. */
const quiet = (command: Promise<void>) => void command.catch(() => undefined);

export function createTauriBackend(): Backend {
  return {
    engineStatus: () => invoke<EngineStatus>("engine_status"),
    onEngineStatus: (cb) => listen<EngineStatus>(ENGINE_STATUS_EVENT, (e) => cb(e.payload)),
    engineUpdate: (channel) => invoke<EngineStatus>("engine_update", { channel: channel ?? null }),
    toolsSync: () => invoke<EngineStatus>("tools_sync"),
    appUpdateCheck: () => invoke<EngineStatus>("app_update_check"),
    licenses: () => invoke<LicenseInfo[]>("licenses"),
    siteIcon: (domain) => invoke<string | null>("site_icon", { domain }),
    appVersion: () => getVersion().catch(() => null),
    systemVersion: () => invoke<string>("system_version"),
    probe(url, probeId, sponsorblock, onEvent) {
      const onEventChannel = new IpcChannel<ProbeEvent>();
      onEventChannel.onmessage = onEvent;
      return invoke<ProbeResponse>("probe", { url, probeId, sponsorblock, onEvent: onEventChannel });
    },
    download(req, onEvent) {
      // Итог — только из ответа команды: крупное сообщение канала может прийти позже
      const onEventChannel = new IpcChannel<DownloadEvent>();
      onEventChannel.onmessage = onEvent;
      return invoke<DownloadResponse>("download", { req, onEvent: onEventChannel });
    },
    async pickFolder(defaultPath) {
      const dir = await openDialog({
        directory: true,
        defaultPath: defaultPath ?? undefined,
        canCreateDirectories: true,
      });
      return typeof dir === "string" ? dir : null;
    },
    async readClipboard() {
      try {
        const text = await readText();
        return text || null;
      } catch {
        // arboard: «The clipboard contents were not available…» — это данные, не текст окна
        return null;
      }
    },
    downloadDir: () => downloadDir(),
    homeDir: () => homeDir().catch(() => null),
    onMenu: (cb) => listen<MenuTarget>(MENU_EVENT, (e) => cb(e.payload)),
    settings: {
      load: () => invoke<Partial<Settings>>("settings_load"),
      save: (values) => invoke<void>("settings_save", { values }),
    },
    cancel: (id) => quiet(invoke("cancel", { id })),
    appUpdateInstall: () => quiet(invoke("app_update_install")),
    appUpdateRestart: () => quiet(invoke("app_update_restart")),
    openUrl: (url) => quiet(openUrl(url)),
    openFile: (path) => quiet(invoke("open_file", { path })),
    revealFile: (path) => quiet(invoke("reveal_file", { path })),
    setDockProgress: (percent) =>
      quiet(
        getCurrentWindow().setProgressBar(
          percent === null
            ? { status: ProgressBarStatus.None }
            : { status: ProgressBarStatus.Normal, progress: percent },
        ),
      ),
    // Отладочный прогон (e2e_script / e2e_log) сюда намеренно не входит: он живёт
    // в e2e.ts, который грузится только под __FAIRSAVE_E2E__ и вырезается из релиза.
  };
}

let current: Backend | null = null;

export function installBackend(b: Backend) {
  current = b;
}

/** Текущий бэкенд. До installBackend (в main.tsx) вызывать нельзя. */
export function api(): Backend {
  if (!current) throw new Error("backend is not installed");
  return current;
}

export { isTauri };
