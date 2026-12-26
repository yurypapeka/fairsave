import { useSyncExternalStore } from "react";
import { useSettings } from "../lib/settings";
import { fileNameOf } from "./selectors";
import type { Store } from "./store";

/** Состояние окна и то, что из него и настроек выводится. */
export function useFairSave(store: Store) {
  const { state, notice, downloadsDir, home } = useSyncExternalStore(store.subscribe, store.getSnapshot);
  const settings = useSettings();
  return {
    state,
    notice,
    home,
    outDir: settings.outDir ?? downloadsDir,
    fileName: fileNameOf(state.screen, settings.editorReady),
  };
}
