import { useCallback, useRef, useState } from "react";

/**
 * Действие по щелчку, которое идёт какое-то время: флаг «идёт» — для кнопки. Второй щелчок,
 * пока идёт первое, ничего не делает; флаг снимается и при сбое.
 */
export function useRunning(): [boolean, (op: () => Promise<unknown>) => Promise<void>] {
  const [running, setRunning] = useState(false);
  const busy = useRef(false);
  const run = useCallback(async (op: () => Promise<unknown>) => {
    if (busy.current) return;
    busy.current = true;
    setRunning(true);
    try {
      await op();
    } finally {
      busy.current = false;
      setRunning(false);
    }
  }, []);
  return [running, run];
}
