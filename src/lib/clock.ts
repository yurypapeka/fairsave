import { useEffect, useState } from "react";

/** Часы окна: идут раз в секунду, пока не настанет until; null — стоят. */
function useClock(until: number | null): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (until === null) return;
    const tick = () => {
      const time = Date.now();
      setNow(time);
      if (time >= until) clearInterval(id);
    };
    const id = setInterval(tick, 1000);
    tick();
    return () => clearInterval(id);
  }, [until]);
  return now;
}

/** Время, которое тикает раз в секунду: «всё ещё читаю». */
export const useNow = () => useClock(Infinity);

/** Сколько секунд осталось до повтора (retry_after); 0 — можно, или отсчёта нет. */
export function useCountdown(retryAt: number | null): number {
  const now = useClock(retryAt);
  return retryAt === null ? 0 : Math.max(0, Math.ceil((retryAt - now) / 1000));
}
